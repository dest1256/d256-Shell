//! Export / import of servers (see `crate::exchange`).
use super::{new_id, now, ApiError, Service};
use crate::exchange::{self, Choice};
use crate::vault::{Vault, VaultData};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// An export is small; anything bigger is some other file.
const MAX_FILE: u64 = 16 * 1024 * 1024;

fn invalid(m: &str) -> ApiError {
    ApiError::new("invalid", m)
}

/// A new file in `dir`: an existing one is never written over.
fn create_new(dir: &Path, stem: &str) -> std::io::Result<(PathBuf, std::fs::File)> {
    for n in 1..1000 {
        let name = if n == 1 {
            format!("{stem}.{}", exchange::EXTENSION)
        } else {
            format!("{stem}-{n}.{}", exchange::EXTENSION)
        };
        let path = dir.join(name);
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        match o.open(&path) {
            Ok(f) => return Ok((path, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

fn preview(mine: &VaultData, file: &VaultData) -> Value {
    let servers: Vec<Value> = file
        .servers
        .iter()
        .map(|s| {
            let existing = mine.servers.iter().find(|x| exchange::same(x, s));
            json!({
                "id": s.id, "name": s.name, "host": s.host, "port": s.port, "username": s.username,
                "has_password": !s.password.is_empty(),
                "has_key": !s.key_data.is_empty() || s.key_path.is_some(),
                "existing": existing.map(|x| json!({ "name": x.name, "updated": x.updated })),
                "updated": s.updated,
            })
        })
        .collect();
    json!({ "servers": servers })
}

impl Service {
    pub(super) fn forget_import(&self) {
        if let Ok(mut g) = self.importing.lock() {
            *g = None;
        }
    }

    pub(super) fn exchange_call(&self, method: &str, p: &Value) -> Result<Value, ApiError> {
        let text = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        match method {
            "exchange_export" => {
                let password = Zeroizing::new(text("password"));
                if password.chars().count() < 8 {
                    return Err(invalid(
                        "The password of the file must be at least 8 characters long.",
                    ));
                }
                let ids: Vec<String> = p
                    .get("ids")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                let keys = p
                    .get("include_keys")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let data = self.with_vault(|v| Ok(exchange::select(&v.data, &ids, keys)))?;
                if data.servers.is_empty() {
                    return Err(invalid("Choose at least one server."));
                }
                let bytes = Vault::seal(exchange::MAGIC, &data, &password, self.kdf)?;
                let dir = PathBuf::from(text("dir"));
                let (path, mut f) = create_new(&dir, "d256shell-servers")
                    .map_err(|e| ApiError::new("io", format!("Could not write the file: {e}")))?;
                f.write_all(&bytes)
                    .and_then(|()| f.sync_all())
                    .map_err(|e| ApiError::new("io", format!("Could not write the file: {e}")))?;
                Ok(json!({ "path": path.to_string_lossy(), "count": data.servers.len() }))
            }
            "exchange_open" => {
                self.forget_import();
                let path = PathBuf::from(text("path"));
                let read = std::fs::metadata(&path).and_then(|m| {
                    if !m.is_file() || m.len() > MAX_FILE {
                        return Err(std::io::ErrorKind::InvalidData.into());
                    }
                    std::fs::read(&path)
                });
                let bytes =
                    read.map_err(|e| ApiError::new("io", format!("Could not read the file: {e}")))?;
                let password = Zeroizing::new(text("password"));
                let file = Vault::unseal(exchange::MAGIC, &bytes, &password)?;
                let view = self.with_vault(|v| Ok(preview(&v.data, &file)))?;
                *self
                    .importing
                    .lock()
                    .map_err(|_| ApiError::new("internal", "Internal error (mutex)."))? =
                    Some(file);
                Ok(view)
            }
            "exchange_apply" => {
                let mut choices = BTreeMap::new();
                for (id, c) in p
                    .get("choices")
                    .and_then(Value::as_object)
                    .into_iter()
                    .flatten()
                {
                    let c = match c.as_str() {
                        Some("skip") => Choice::Skip,
                        Some("replace") => Choice::Replace,
                        Some("both") => Choice::Both,
                        _ => return Err(invalid("Unknown choice.")),
                    };
                    choices.insert(id.clone(), c);
                }
                let mark = text("copy_mark");
                let file = self
                    .importing
                    .lock()
                    .map_err(|_| ApiError::new("internal", "Internal error (mutex)."))?
                    .take()
                    .ok_or_else(|| invalid("Open the file again."))?;
                let done = self.with_vault(|v| {
                    let done =
                        exchange::apply(&mut v.data, &file, &choices, &mark, now(), &mut || {
                            new_id().expect("rng")
                        });
                    v.save().map(|()| done)
                })?;
                Ok(
                    json!({ "added": done.added, "replaced": done.replaced, "skipped": done.skipped }),
                )
            }
            "exchange_cancel" => {
                self.forget_import();
                Ok(json!({}))
            }
            _ => Err(ApiError::new(
                "unknown_method",
                format!("Unknown method: {method}"),
            )),
        }
    }
}
