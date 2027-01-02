//! Settings of folders and hosts (stage C): the layers default → global → folder chain → host.
//!
//! The global values stay in `settings.json` and are written only by `Service::set_settings` (one writer, so the old
//! version and this one never fight). The overrides of folders and hosts live in `settings.v2.json`, which the old
//! version never opens, so 1.9.x cannot lose them. Everything else — which key may be overridden where, the ranges —
//! comes from the table in `registry`.
use super::{ApiError, Service};
use crate::registry::{
    Apply, Ctx, Def, ImportError, ImportMode, Kind, Layer, Registry, SetError, SettingsStore,
    Source, Store, Widget,
};
use serde_json::{json, Map, Value};
use std::sync::Mutex;

const MAX_CHAIN: usize = 14;

fn invalid(m: impl Into<String>) -> ApiError {
    ApiError::new("invalid", m)
}

fn set_err(e: SetError) -> ApiError {
    invalid(e.to_string())
}

fn kind_json(k: Kind) -> Value {
    match k {
        Kind::Bool => json!({ "type": "bool" }),
        Kind::Int { min, max } => json!({ "type": "int", "min": min, "max": max }),
        Kind::Enum(v) => json!({ "type": "enum", "values": v }),
        Kind::Str { max_len, nonempty } => {
            json!({ "type": "str", "max_len": max_len, "nonempty": nonempty })
        }
        Kind::StrList { max_items } => json!({ "type": "list", "max_items": max_items }),
        Kind::ObjList { max_items, .. } => json!({ "type": "objects", "max_items": max_items }),
        Kind::StrMap { max_items, .. } => json!({ "type": "map", "max_items": max_items }),
        Kind::StrListMap { max_items, .. } => json!({ "type": "listmap", "max_items": max_items }),
    }
}

fn def_json(d: &Def) -> Value {
    json!({
        "key": d.key,
        "kind": kind_json(d.kind),
        "default": d.default_value(),
        "label": d.label,
        "hint": d.hint,
        "section": d.section.title(),
        "folder": d.scopes.allows(&Layer::Folder(String::new())),
        "host": d.scopes.allows(&Layer::Host(String::new())),
        "apply": match d.apply { Apply::Live => "live", Apply::NewSessions => "new_sessions", Apply::Restart => "restart" },
        "widget": match d.widget {
            Widget::Auto => "auto", Widget::SchemeCards => "scheme_cards", Widget::ThemeCards => "theme_cards",
            Widget::Path => "path", Widget::ProfilePicker => "profile_picker",
        },
        "visible": d.visible,
        "keywords": d.keywords,
    })
}

/// A layer asked for by the screen: `kind` is `"folder"` or `"host"`.
fn layer_of(params: &Value) -> Result<Layer, ApiError> {
    let id = params
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    match params.get("kind").and_then(Value::as_str) {
        Some("folder") => Ok(Layer::Folder(id)),
        Some("host") => Ok(Layer::Host(id)),
        _ => Err(invalid("Unknown setting.")),
    }
}

/// Names of the folders and hosts for the screen ("inherited from X").
struct Names {
    folders: Vec<(String, String, Option<String>)>,
    hosts: Vec<(String, String)>,
    placement: std::collections::BTreeMap<String, String>,
}

impl Names {
    fn folder(&self, id: &str) -> String {
        self.folders
            .iter()
            .find(|f| f.0 == id)
            .map_or_else(|| id.to_owned(), |f| f.1.clone())
    }
    fn host(&self, id: &str) -> String {
        self.hosts
            .iter()
            .find(|h| h.0 == id)
            .map_or_else(|| id.to_owned(), |h| h.1.clone())
    }
    /// Folders from the outermost to the innermost that contain `start` (a folder id), `start` included when `with_self`.
    fn chain_from(&self, start: Option<String>, with_self: bool) -> Vec<String> {
        let mut out = Vec::new();
        let mut cur = start;
        if let (Some(c), false) = (&cur, with_self) {
            cur = self
                .folders
                .iter()
                .find(|f| &f.0 == c)
                .and_then(|f| f.2.clone());
        }
        while let Some(c) = cur {
            if out.len() >= MAX_CHAIN || out.contains(&c) {
                break;
            }
            cur = self
                .folders
                .iter()
                .find(|f| f.0 == c)
                .and_then(|f| f.2.clone());
            out.push(c);
        }
        out.reverse();
        out
    }
    fn source_json(&self, s: &Source) -> Value {
        match s {
            Source::Default => json!({ "type": "default" }),
            Source::Global => json!({ "type": "global" }),
            Source::Folder(i) => json!({ "type": "folder", "id": i, "name": self.folder(i) }),
            Source::Host(i) => json!({ "type": "host", "id": i, "name": self.host(i) }),
        }
    }
    fn layer_json(&self, l: &Layer) -> Value {
        match l {
            Layer::Global => json!({ "kind": "global" }),
            Layer::Folder(i) => json!({ "kind": "folder", "id": i, "name": self.folder(i) }),
            Layer::Host(i) => json!({ "kind": "host", "id": i, "name": self.host(i) }),
        }
    }
}

/// The store of the overrides plus the reading of it by `Service`.
pub(super) struct Layers {
    pub store: Mutex<SettingsStore>,
}

impl Layers {
    pub fn open(dirs: &crate::paths::DataDirs) -> Layers {
        Layers {
            store: Mutex::new(SettingsStore::open(
                Registry::standard(),
                &dirs.settings(),
                &dirs.settings_v2(),
            )),
        }
    }
}

impl Service {
    fn names(&self) -> Result<Names, ApiError> {
        self.with_vault(|v| {
            let d = &v.data;
            Ok(Names {
                folders: d
                    .folders
                    .iter()
                    .map(|f| (f.id.clone(), f.name.clone(), f.parent.clone()))
                    .collect(),
                hosts: d
                    .servers
                    .iter()
                    .map(|s| (s.id.clone(), s.name.clone()))
                    .collect(),
                placement: d.placement.clone(),
            })
        })
    }

    pub(super) fn layers(&self) -> std::sync::MutexGuard<'_, SettingsStore> {
        self.layers.store.lock().expect("lock")
    }

    /// The folders a host sits in, outermost first (empty when the vault is locked or the host is at the top).
    fn host_chain(&self, names: &Names, host: &str) -> Vec<String> {
        names.chain_from(
            names.placement.get(&format!("server:{host}")).cloned(),
            true,
        )
    }

    /// The table for the screens.
    pub(super) fn registry_list(&self) -> Value {
        json!({ "defs": Registry::standard().defs().iter().map(def_json).collect::<Vec<_>>() })
    }

    pub(super) fn nets_get(&self, target: &str) -> Result<Value, ApiError> {
        let mut st = self.layers();
        st.reload();
        Ok(json!({ "prefs": st.networks(target) }))
    }

    /// `prefs`: the whole arrangement of one target; `null` or nothing: back to the default.
    pub(super) fn nets_set(&self, target: &str, prefs: Option<&Value>) -> Result<Value, ApiError> {
        const MOST: usize = 64 * 1024;
        if target.is_empty() || target.len() > 220 {
            return Err(invalid("Invalid value."));
        }
        let value = prefs.filter(|v| !v.is_null());
        if value.is_some_and(|v| !v.is_object() || v.to_string().len() > MOST) {
            return Err(invalid("Invalid value."));
        }
        let mut st = self.layers();
        st.reload();
        st.set_networks(target, value.cloned());
        st.save()
            .map_err(|e| ApiError::new("io", format!("Could not save the settings: {e}")))?;
        Ok(json!({}))
    }

    /// The settings of one folder or host: what it sets itself and what it inherits (and from where).
    pub(super) fn layer_get(&self, params: &Value) -> Result<Value, ApiError> {
        let layer = layer_of(params)?;
        let names = self.names()?;
        let (parents, chain_ids) = match &layer {
            Layer::Folder(id) => (
                names.chain_from(Some(id.clone()), false),
                names.chain_from(Some(id.clone()), true),
            ),
            Layer::Host(id) => {
                let c = self.host_chain(&names, id);
                (c.clone(), c)
            }
            Layer::Global => return Err(invalid("Unknown setting.")),
        };
        let mut st = self.layers();
        st.reload();
        let inherit = Ctx {
            folders: parents,
            host: None,
        };
        let items: Vec<Value> = Registry::standard()
            .defs()
            .iter()
            .filter(|d| d.visible && d.scopes.allows(&layer))
            .map(|d| {
                let inh = st.get(d.key, &inherit);
                let own = st.explicit(&layer, d.key).and_then(|v| d.coerce(v));
                let (value, source) = match (&own, &inh) {
                    (Some(v), _) => (v.clone(), names.layer_json(&layer)),
                    (None, Some(r)) => (r.value.clone(), names.source_json(&r.source)),
                    _ => (d.default_value(), json!({ "type": "default" })),
                };
                json!({
                    "key": d.key,
                    "own": own.is_some(),
                    "value": value,
                    "source": source,
                    "inherited": inh.as_ref().map(|r| json!({ "value": r.value, "source": names.source_json(&r.source) })),
                })
            })
            .collect();
        Ok(json!({
            "layer": names.layer_json(&layer),
            "chain": chain_ids.iter().map(|i| json!({ "id": i, "name": names.folder(i) })).collect::<Vec<_>>(),
            "items": items,
            "warnings": st.warnings(),
        }))
    }

    pub(super) fn layer_set(&self, params: &Value) -> Result<Value, ApiError> {
        let layer = layer_of(params)?;
        let key = params.get("key").and_then(Value::as_str).unwrap_or("");
        let value = params.get("value").cloned().unwrap_or(Value::Null);
        let mut st = self.layers();
        st.reload();
        st.set(&layer, key, value).map_err(set_err)?;
        st.save()
            .map_err(|e| ApiError::new("io", format!("Could not save the settings: {e}")))?;
        Ok(json!({}))
    }

    /// Remove one override, all overrides of a section (`section` = its title), or all (`all`) of a folder/host.
    pub(super) fn layer_reset(&self, params: &Value) -> Result<Value, ApiError> {
        let layer = layer_of(params)?;
        let mut st = self.layers();
        st.reload();
        if let Some(key) = params.get("key").and_then(Value::as_str) {
            st.reset(&layer, key).map_err(set_err)?;
        } else if let Some(sec) = params.get("section").and_then(Value::as_str) {
            let s = crate::registry::Section::ALL
                .into_iter()
                .find(|s| s.title() == sec)
                .ok_or_else(|| invalid("Unknown setting."))?;
            st.reset_section(&layer, s);
        } else {
            st.reset_all(&layer);
        }
        st.save()
            .map_err(|e| ApiError::new("io", format!("Could not save the settings: {e}")))?;
        Ok(json!({}))
    }

    /// The values a server's folders and the server itself override (key → value); nothing for an unknown server or a
    /// locked vault.
    pub(super) fn overrides_for(&self, host: &str) -> Map<String, Value> {
        let mut out = Map::new();
        let Ok(names) = self.names() else { return out };
        let ctx = Ctx {
            folders: self.host_chain(&names, host),
            host: Some(host.to_owned()),
        };
        let mut st = self.layers();
        st.reload();
        for d in Registry::standard().defs() {
            if let Some(r) = st.get(d.key, &ctx) {
                if matches!(r.source, Source::Folder(_) | Source::Host(_)) {
                    out.insert(d.key.to_owned(), r.value);
                }
            }
        }
        out
    }

    /// The settings of a connection to a saved server: the global ones with the overrides of its folders and itself.
    pub(super) fn effective_settings(&self, server_id: Option<&str>) -> crate::settings::Settings {
        let mut cur = serde_json::to_value(self.settings_snapshot()).expect("serialize");
        if let (Some(id), Some(o)) = (server_id.filter(|s| !s.is_empty()), cur.as_object_mut()) {
            o.extend(self.overrides_for(id));
        }
        serde_json::from_value::<crate::settings::Settings>(cur)
            .unwrap_or_else(|_| self.settings_snapshot())
            .sanitized()
    }

    /// `settings_for`: the complete effective settings; `overrides`: only what the folders/host set (the screen keeps
    /// following the global values for everything else).
    pub(super) fn settings_for(&self, params: &Value) -> Result<Value, ApiError> {
        let id = params
            .get("server_id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());
        let over = id.map(|i| self.overrides_for(i)).unwrap_or_default();
        Ok(json!({ "settings": self.effective_settings(id), "overrides": over }))
    }

    /// The general settings with the values of the keys that live in `settings.v2.json` (unknown to 1.9.x).
    pub(super) fn get_settings_all(&self) -> Value {
        let mut v = serde_json::to_value(self.settings_snapshot()).expect("serialize");
        let mut st = self.layers();
        st.reload();
        if let Some(o) = v.as_object_mut() {
            for d in Registry::standard()
                .defs()
                .iter()
                .filter(|d| d.store == Store::V2)
            {
                if let Some(x) = st.global(d.key) {
                    o.insert(d.key.to_owned(), x);
                }
            }
        }
        v
    }

    /// `set_settings` for all keys: those of `settings.v2.json` go to the store, the rest to `settings.json`.
    pub(super) fn set_settings_all(&self, patch: &Value) -> Result<Value, ApiError> {
        let reg = Registry::standard();
        let mut rest = Map::new();
        let mut v2: Vec<(&str, Value)> = Vec::new();
        // the arguments for every ssh process are checked at once and refused with the reason, never dropped silently
        if let Some(v) = patch.get("ssh_args").and_then(Value::as_str) {
            if let Some(m) = super::engines::check_ssh_args(v) {
                return Err(ApiError::new("invalid", m));
            }
        }
        for (k, val) in patch.as_object().into_iter().flatten() {
            match reg.get(k) {
                Some(d) if d.store == Store::V2 => v2.push((d.key, val.clone())),
                _ => {
                    rest.insert(k.clone(), val.clone());
                }
            }
        }
        if !v2.is_empty() {
            let mut st = self.layers();
            st.reload();
            for (k, val) in v2 {
                st.set(&Layer::Global, k, val).map_err(set_err)?;
            }
            st.save()
                .map_err(|e| ApiError::new("io", format!("Could not save the settings: {e}")))?;
        }
        self.set_settings(&Value::Object(rest))?;
        Ok(self.get_settings_all())
    }

    /// May the program run commands on the server of this id (`None`: a quick connection, the general setting)?
    pub(super) fn commands_allowed(&self, server_id: Option<&str>) -> bool {
        let ctx = match (server_id, self.names()) {
            (Some(id), Ok(n)) => Ctx {
                folders: self.host_chain(&n, id),
                host: Some(id.to_owned()),
            },
            _ => Ctx::default(),
        };
        let mut st = self.layers();
        st.reload();
        st.get("server_commands", &ctx)
            .and_then(|r| r.value.as_bool())
            .unwrap_or(true)
    }

    /// Open sessions follow the setting as it is now.
    pub(super) fn apply_commands(&self) {
        self.hub.apply_commands(|id| self.commands_allowed(id));
    }

    /// The engine of one component (`terminal_engine`, `sftp_engine`, `monitor_engine`).
    pub(super) fn engine_for(&self, key: &str, server_id: Option<&str>) -> String {
        let ctx = match (server_id, self.names()) {
            (Some(id), Ok(n)) => Ctx {
                folders: self.host_chain(&n, id),
                host: Some(id.to_owned()),
            },
            _ => Ctx::default(),
        };
        let mut st = self.layers();
        st.reload();
        st.get(key, &ctx)
            .and_then(|r| r.value.as_str().map(str::to_owned))
            .unwrap_or_else(|| "auto".into())
    }

    /// Called when a server or folder is deleted: its overrides go with it (they would be orphans).
    pub(super) fn forget_layer(&self, layer: &Layer) {
        let mut st = self.layers();
        st.reload();
        if !st.forget(layer).is_empty() {
            let _ = st.save();
        }
    }

    /// Back to the default: one global key, all keys of a section (`section` = its title) or all visible ones.
    pub(super) fn settings_reset(&self, params: &Value) -> Result<Value, ApiError> {
        let reg = Registry::standard();
        let keys: Vec<&Def> = if let Some(k) = params.get("key").and_then(Value::as_str) {
            vec![reg.get(k).ok_or_else(|| invalid("Unknown setting."))?]
        } else if let Some(sec) = params.get("section").and_then(Value::as_str) {
            reg.defs()
                .iter()
                .filter(|d| d.visible && d.section.title() == sec)
                .collect()
        } else {
            reg.defs().iter().filter(|d| d.visible).collect()
        };
        let patch: Map<String, Value> = keys
            .iter()
            .map(|d| (d.key.to_owned(), d.default_value()))
            .collect();
        self.set_settings_all(&Value::Object(patch))
    }

    /// The export document; with `folder` it is also written there as `d256-shell-settings.json` (the answer has `path`).
    pub(super) fn settings_export(&self, params: &Value) -> Result<Value, ApiError> {
        let doc = {
            let mut st = self.layers();
            st.reload();
            st.export()
        };
        let Some(dir) = params
            .get("folder")
            .and_then(Value::as_str)
            .filter(|d| !d.is_empty())
        else {
            return Ok(json!({ "doc": doc }));
        };
        let path = std::path::Path::new(dir).join("d256-shell-settings.json");
        let bytes = serde_json::to_vec_pretty(&doc).expect("serialize");
        crate::settings::write_file_atomic(&path, &bytes)
            .map_err(|e| ApiError::new("io", format!("Could not write the file: {e}")))?;
        Ok(json!({ "doc": doc, "path": path.to_string_lossy() }))
    }

    /// Read a settings file chosen by the user (at most 1 MB of JSON) for the import preview.
    pub(super) fn settings_file_read(&self, params: &Value) -> Result<Value, ApiError> {
        let path = params.get("path").and_then(Value::as_str).unwrap_or("");
        let meta = std::fs::metadata(path)
            .map_err(|e| ApiError::new("io", format!("Could not read the file: {e}")))?;
        if meta.len() > 1_000_000 {
            return Err(invalid("This is not a settings file of d256 Shell."));
        }
        let bytes = std::fs::read(path)
            .map_err(|e| ApiError::new("io", format!("Could not read the file: {e}")))?;
        let doc: Value = serde_json::from_slice(&bytes)
            .map_err(|_| invalid("This is not a settings file of d256 Shell."))?;
        Ok(json!({ "doc": doc }))
    }

    fn import_parts(
        &self,
        params: &Value,
    ) -> Result<(crate::registry::ImportPreview, Option<Names>), ApiError> {
        let doc = params.get("doc").cloned().unwrap_or(Value::Null);
        let mode = if params.get("mode").and_then(Value::as_str) == Some("replace") {
            ImportMode::Replace
        } else {
            ImportMode::Merge
        };
        let mut st = self.layers();
        st.reload();
        let p = st
            .import_preview(&doc, mode)
            .map_err(|e: ImportError| invalid(e.to_string()))?;
        Ok((p, self.names().ok()))
    }

    pub(super) fn settings_import_preview(&self, params: &Value) -> Result<Value, ApiError> {
        let (p, names) = self.import_parts(params)?;
        let no = Names {
            folders: vec![],
            hosts: vec![],
            placement: Default::default(),
        };
        let names = names.as_ref().unwrap_or(&no);
        Ok(json!({
            "changes": p.changes.iter().map(|c| json!({
                "layer": names.layer_json(&c.layer), "key": c.key,
                "label": Registry::standard().get(&c.key).map(|d| d.label),
                "old": c.old, "new": c.new,
            })).collect::<Vec<_>>(),
            "rejected": p.rejected.iter().map(|r| json!({ "place": r.place, "key": r.key, "reason": r.reason })).collect::<Vec<_>>(),
            "unchanged": p.unchanged,
        }))
    }

    pub(super) fn settings_import_apply(&self, params: &Value) -> Result<Value, ApiError> {
        let (mut p, _) = self.import_parts(params)?;
        let (global, rest): (Vec<_>, Vec<_>) =
            p.changes.drain(..).partition(|c| c.layer == Layer::Global);
        let count = global.len() + rest.len();
        if !rest.is_empty() {
            p.changes = rest;
            let mut st = self.layers();
            st.apply_import(&p).map_err(set_err)?;
            st.save()
                .map_err(|e| ApiError::new("io", format!("Could not save the settings: {e}")))?;
        }
        if !global.is_empty() {
            let patch: Map<String, Value> = global
                .into_iter()
                .filter_map(|c| {
                    let d = Registry::standard().get(&c.key)?;
                    Some((c.key, c.new.unwrap_or_else(|| d.default_value())))
                })
                .collect();
            self.set_settings_all(&Value::Object(patch))?;
        }
        Ok(json!({ "applied": count }))
    }
}
