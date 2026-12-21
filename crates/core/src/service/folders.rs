//! Folders that organise anything the user keeps: servers, SFTP connections, terminal profiles, scripts and notes.
//! Only the structure is stored (in the vault, encrypted with everything else); the items stay where they are.
use super::{new_id, ApiError, Service};
use crate::vault::{Folder, VaultData};
use serde_json::{json, Value};

const MAX_FOLDERS: usize = 500;
const MAX_PLACED: usize = 20_000;
const MAX_DEPTH: usize = 12;
const KINDS: [&str; 4] = ["server", "profile", "script", "note"];

fn invalid(m: &str) -> ApiError {
    ApiError::new("invalid", m)
}

/// Number of folders from `id` up to the top (a top folder is 1).
fn depth_of(data: &VaultData, id: &str) -> usize {
    let mut n = 0;
    let mut cur = Some(id.to_string());
    while let Some(c) = cur {
        n += 1;
        if n > MAX_DEPTH + 2 {
            break; // a loop that should never exist
        }
        cur = data
            .folders
            .iter()
            .find(|f| f.id == c)
            .and_then(|f| f.parent.clone());
    }
    n
}

/// How deep the folders below `id` go (0 = no folders inside).
fn height_below(data: &VaultData, id: &str, guard: usize) -> usize {
    if guard > MAX_DEPTH + 2 {
        return 0;
    }
    data.folders
        .iter()
        .filter(|f| f.parent.as_deref() == Some(id))
        .map(|f| 1 + height_below(data, &f.id, guard + 1))
        .max()
        .unwrap_or(0)
}

fn is_inside(data: &VaultData, id: &str, maybe_ancestor: &str) -> bool {
    let mut cur = Some(id.to_string());
    let mut n = 0;
    while let Some(c) = cur {
        if c == maybe_ancestor {
            return true;
        }
        n += 1;
        if n > MAX_DEPTH + 2 {
            return true; // treat a loop as "inside": nothing is moved
        }
        cur = data
            .folders
            .iter()
            .find(|f| f.id == c)
            .and_then(|f| f.parent.clone());
    }
    false
}

fn clean_name(v: &Value) -> Result<String, ApiError> {
    let name = v.as_str().unwrap_or("").trim().to_string();
    if name.is_empty() {
        return Err(invalid("The folder needs a name."));
    }
    if name.chars().count() > 100 {
        return Err(invalid("The folder name is too long."));
    }
    Ok(name)
}

fn valid_key(key: &str) -> bool {
    key.len() <= 600
        && key
            .split_once(':')
            .is_some_and(|(k, id)| KINDS.contains(&k) && !id.is_empty())
}

impl Service {
    /// All folders and the placement of items. Entries of folders that no longer exist are dropped.
    pub(super) fn folders_get(&self) -> Result<Value, ApiError> {
        self.with_vault(|v| {
            let d = &v.data;
            let placement: serde_json::Map<String, Value> = d
                .placement
                .iter()
                .filter(|(_, f)| d.folders.iter().any(|x| &x.id == *f))
                .map(|(k, f)| (k.clone(), json!(f)))
                .collect();
            Ok(json!({ "folders": d.folders.iter().map(|f| json!({
                "id": f.id, "name": f.name, "parent": f.parent,
            })).collect::<Vec<_>>(), "placement": placement }))
        })
    }

    /// Create a folder (no `id`) or rename one (`id`); `parent` is only used for a new folder.
    pub(super) fn folder_save(&self, params: &Value) -> Result<Value, ApiError> {
        let name = clean_name(params.get("name").unwrap_or(&Value::Null))?;
        let id = params.get("id").and_then(Value::as_str).map(str::to_owned);
        let parent = params
            .get("parent")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .filter(|p| !p.is_empty());
        let fresh = new_id()?;
        self.with_vault(|v| {
            let d = &mut v.data;
            if let Some(id) = &id {
                match d.folders.iter_mut().find(|f| &f.id == id) {
                    Some(f) => f.name = name,
                    None => return Ok(json!({ "error": "not_found" })),
                }
                return v.save().map(|_| json!({ "id": id }));
            }
            if d.folders.len() >= MAX_FOLDERS {
                return Ok(json!({ "error": "limit" }));
            }
            if let Some(p) = &parent {
                if !d.folders.iter().any(|f| &f.id == p) {
                    return Ok(json!({ "error": "not_found" }));
                }
                if depth_of(d, p) >= MAX_DEPTH {
                    return Ok(json!({ "error": "deep" }));
                }
            }
            d.folders.push(Folder {
                id: fresh.clone(),
                name,
                parent,
            });
            v.save().map(|_| json!({ "id": fresh }))
        })
        .and_then(folder_result)
    }

    /// Delete a folder: what is inside (folders and items) goes up to the parent folder; nothing else is deleted.
    pub(super) fn folder_delete(&self, id: &str) -> Result<Value, ApiError> {
        self.with_vault(|v| {
            let d = &mut v.data;
            let Some(parent) = d
                .folders
                .iter()
                .find(|f| f.id == id)
                .map(|f| f.parent.clone())
            else {
                return Ok(json!({ "ok": true }));
            };
            for f in d
                .folders
                .iter_mut()
                .filter(|f| f.parent.as_deref() == Some(id))
            {
                f.parent = parent.clone();
            }
            d.folders.retain(|f| f.id != id);
            let inside: Vec<String> = d
                .placement
                .iter()
                .filter(|(_, f)| f.as_str() == id)
                .map(|(k, _)| k.clone())
                .collect();
            for k in inside {
                match &parent {
                    Some(p) => d.placement.insert(k, p.clone()),
                    None => d.placement.remove(&k),
                };
            }
            v.save().map(|_| json!({ "ok": true }))
        })
        .inspect(|_| self.forget_layer(&crate::registry::Layer::Folder(id.to_owned())))
    }

    /// Move a folder into another one (`parent` empty = to the top).
    pub(super) fn folder_move(&self, params: &Value) -> Result<Value, ApiError> {
        let id = params
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let parent = params
            .get("parent")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .filter(|p| !p.is_empty());
        self.with_vault(|v| {
            let d = &mut v.data;
            if !d.folders.iter().any(|f| f.id == id) {
                return Ok(json!({ "error": "not_found" }));
            }
            if let Some(p) = &parent {
                if !d.folders.iter().any(|f| &f.id == p) {
                    return Ok(json!({ "error": "not_found" }));
                }
                // not into itself or into something inside it
                if is_inside(d, p, &id) {
                    return Ok(json!({ "error": "loop" }));
                }
                if depth_of(d, p) + 1 + height_below(d, &id, 0) > MAX_DEPTH {
                    return Ok(json!({ "error": "deep" }));
                }
            }
            if let Some(f) = d.folders.iter_mut().find(|f| f.id == id) {
                f.parent = parent;
            }
            v.save().map(|_| json!({ "id": id }))
        })
        .and_then(folder_result)
    }

    /// Put items into a folder (`folder` empty = take them out of any folder). `keys` are `kind:id`.
    pub(super) fn folder_place(&self, params: &Value) -> Result<Value, ApiError> {
        let keys: Vec<String> = params
            .get("keys")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        if keys.iter().any(|k| !valid_key(k)) {
            return Err(invalid("Unknown item."));
        }
        let folder = params
            .get("folder")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .filter(|f| !f.is_empty());
        self.with_vault(|v| {
            let d = &mut v.data;
            if let Some(f) = &folder {
                if !d.folders.iter().any(|x| &x.id == f) {
                    return Ok(json!({ "error": "not_found" }));
                }
            }
            for k in keys {
                match &folder {
                    Some(f) => {
                        if d.placement.len() >= MAX_PLACED && !d.placement.contains_key(&k) {
                            return Ok(json!({ "error": "limit" }));
                        }
                        d.placement.insert(k, f.clone());
                    }
                    None => {
                        d.placement.remove(&k);
                    }
                }
            }
            v.save().map(|_| json!({ "ok": true }))
        })
        .and_then(folder_result)
    }
}

/// `{ "error": code }` from the closures above becomes an API error with a message.
fn folder_result(v: Value) -> Result<Value, ApiError> {
    match v.get("error").and_then(Value::as_str) {
        None => Ok(v),
        Some("not_found") => Err(ApiError::new("not_found", "The folder was not found.")),
        Some("loop") => Err(invalid("A folder cannot be moved into itself.")),
        Some("deep") => Err(invalid("The folders are nested too deep.")),
        Some(_) => Err(invalid("There are too many folders or items in folders.")),
    }
}
