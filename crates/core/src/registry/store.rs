//! The values: layers (default → global → folders → host), the two files, change notification, reset, migration, import
//! and export. The rules (which key lives in which file, what the old version may see) are in `rust/DESIGN.md`,
//! "Система настроек".
//!
//! * `settings.json` — the global value of every [`Store::Legacy`] key, written through a JSON object so that keys this
//!   program does not know (an older or newer version, hand edits) are kept.
//! * `settings.v2.json` — `schema_version`, the global values of [`Store::V2`] keys and ALL overrides of folders and
//!   hosts. The old version never opens it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use super::{t, tf};
use super::{Registry, Section, Store};
use crate::settings::Settings;

/// Version of the layout of `settings.v2.json` (and of export files).
pub const SCHEMA_VERSION: u32 = 1;
/// How long a save waits for another running copy that holds the lock.
const LOCK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
/// The `format` of an export file.
pub const EXPORT_FORMAT: &str = "d256-shell-settings";

/// A layer a value can be set in.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layer {
    /// The global value.
    Global,
    /// A folder of the session tree (by id).
    Folder(String),
    /// A host (by id).
    Host(String),
}

/// What a value is asked for: the chain of folders the host is in (outermost first) and the host.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ctx {
    /// Folder ids from the outermost to the innermost.
    pub folders: Vec<String>,
    /// Host id.
    pub host: Option<String>,
}

/// Where a resolved value comes from (the screen shows "from folder X").
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// Nothing is set: the default of the table.
    Default,
    /// The global value.
    Global,
    /// A folder.
    Folder(String),
    /// The host.
    Host(String),
}

/// A value and its source.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    /// The value (always valid for the key).
    pub value: Value,
    /// Where it is set.
    pub source: Source,
}

/// Why a value was not stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetError {
    /// No such key in the table.
    UnknownKey,
    /// The key may not be overridden in this layer.
    Scope,
    /// The folder or host id is empty or too long.
    BadId,
    /// The value is not valid for the key (text for the field).
    Invalid(String),
    /// `settings.v2.json` was written by a newer version: it is not changed.
    ReadOnly,
}

impl std::fmt::Display for SetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SetError::UnknownKey => f.write_str(&t("Unknown setting.")),
            SetError::Scope => {
                f.write_str(&t("This setting cannot be set for a folder or a host."))
            }
            SetError::BadId => f.write_str(&t("The folder or host is not valid.")),
            SetError::Invalid(m) => f.write_str(m),
            SetError::ReadOnly => f.write_str(&t(
                "The settings file was written by a newer version and is not changed.",
            )),
        }
    }
}

/// How an import treats what is already there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportMode {
    /// Take the values of the file, keep everything else.
    Merge,
    /// The exported settings become exactly those of the file (the rest goes back to the defaults).
    Replace,
}

/// One change an import would make.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportChange {
    /// Where.
    pub layer: Layer,
    /// Which key.
    pub key: String,
    /// The value now (`None`: not set there).
    pub old: Option<Value>,
    /// The value after the import (`None`: the override is removed / the key goes back to the default).
    pub new: Option<Value>,
}

/// Something in the file the import refuses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejected {
    /// Layer text for the preview ("global", "folder X", "host Y").
    pub place: String,
    /// The key as written in the file.
    pub key: String,
    /// Why.
    pub reason: String,
}

/// What an import would do (shown before it is applied).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ImportPreview {
    /// Changes that will be made.
    pub changes: Vec<ImportChange>,
    /// Refused entries.
    pub rejected: Vec<Rejected>,
    /// Entries that already have the value.
    pub unchanged: usize,
}

/// Why a file cannot be imported at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportError {
    /// Not an export file of this program.
    NotSettings,
    /// Written by a newer version (its `schema_version`).
    Newer(u64),
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImportError::NotSettings => {
                f.write_str(&t("This is not a settings file of d256 Shell."))
            }
            ImportError::Newer(v) => f.write_str(&tf(
                "This file was made by a newer version (format {0}).",
                &[v],
            )),
        }
    }
}

type Listener = Box<dyn Fn(&[String]) + Send + Sync>;

#[derive(Debug, Default, Clone)]
struct V2Doc {
    global: Map<String, Value>,
    folders: BTreeMap<String, Map<String, Value>>,
    hosts: BTreeMap<String, Map<String, Value>>,
    /// The page "Networks" of the monitor, per target ("local", "server:<id>"). 1.10.1 does not know the field and
    /// keeps it as it is, like every unknown one.
    networks: Map<String, Value>,
    /// Top-level fields this version does not know (kept when saving).
    extra: Map<String, Value>,
}

/// The settings of the program: both files, the layers, the listeners.
pub struct SettingsStore {
    reg: Registry,
    legacy_path: PathBuf,
    v2_path: PathBuf,
    legacy: Map<String, Value>,
    v2: V2Doc,
    newer_schema: bool,
    legacy_broken: bool,
    v2_broken: bool,
    /// A file that is there and cannot be read: it is not written (that would replace it with what little is known).
    legacy_unreadable: Option<std::io::ErrorKind>,
    v2_unreadable: Option<std::io::ErrorKind>,
    dirty_legacy: bool,
    dirty_v2: bool,
    warnings: Vec<String>,
    listeners: Vec<Listener>,
    /// Changes made here and not written yet: at `save` they are applied to what is on disk NOW (another running copy of
    /// the program may have written meanwhile), key by key.
    ops: Vec<Op>,
    lock_timeout: std::time::Duration,
}

/// One change, kept until it is saved.
#[derive(Debug, Clone)]
enum Op {
    Put(Layer, String, Option<Value>),
    Forget(Layer),
    Networks(String, Option<Value>),
}

impl std::fmt::Debug for SettingsStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettingsStore")
            .field("legacy_path", &self.legacy_path)
            .field("v2_path", &self.v2_path)
            .finish_non_exhaustive()
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.chars().count() <= 200
}

/// `Err(Some(kind))`: the file is there and cannot be read; `Err(None)`: it was read and is not JSON.
fn read_json(path: &Path) -> Result<Option<Value>, Option<std::io::ErrorKind>> {
    match std::fs::read(path) {
        Ok(b) => serde_json::from_slice(&b).map(Some).map_err(|_| None),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Some(e.kind())),
    }
}

/// Atomic write (unique temporary name, fsync, rename).
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    crate::settings::write_file_atomic(path, bytes)
}

/// The chain of migrations of `settings.v2.json` / export files: `doc` has the layout of version `from`; returns the
/// current one. Version 0 is a file written before `schema_version` existed, with the interval in seconds.
pub fn migrate(doc: &mut Value, from: u32) -> u32 {
    let mut v = from;
    if v == 0 {
        for_each_layer_map(doc, |m| {
            if !m.contains_key("monitor_interval_ms") {
                if let Some(sec) = m.get("monitor_interval_sec").and_then(Value::as_u64) {
                    m.insert(
                        "monitor_interval_ms".into(),
                        Value::from(sec.saturating_mul(1000)),
                    );
                }
            }
            m.remove("monitor_interval_sec");
        });
        v = 1;
    }
    v
}

fn for_each_layer_map(doc: &mut Value, mut f: impl FnMut(&mut Map<String, Value>)) {
    if let Some(g) = doc.get_mut("global").and_then(Value::as_object_mut) {
        f(g);
    }
    for part in ["folders", "hosts"] {
        if let Some(o) = doc.get_mut(part).and_then(Value::as_object_mut) {
            for m in o.values_mut().filter_map(Value::as_object_mut) {
                f(m);
            }
        }
    }
}

fn layer_text(l: &Layer) -> String {
    match l {
        Layer::Global => t("global").into_owned(),
        Layer::Folder(i) => tf("folder {0}", &[i]),
        Layer::Host(i) => tf("host {0}", &[i]),
    }
}

impl SettingsStore {
    /// Read both files. Never fails: a missing file is empty, a broken one is replaced by defaults (the broken
    /// `settings.json` is copied to `settings.json.bad` before it is overwritten) and said in [`warnings`](Self::warnings).
    pub fn open(reg: Registry, legacy_path: &Path, v2_path: &Path) -> SettingsStore {
        let mut s = SettingsStore {
            reg,
            legacy_path: legacy_path.to_path_buf(),
            v2_path: v2_path.to_path_buf(),
            legacy: Map::new(),
            v2: V2Doc::default(),
            newer_schema: false,
            legacy_broken: false,
            v2_broken: false,
            legacy_unreadable: None,
            v2_unreadable: None,
            dirty_legacy: false,
            dirty_v2: false,
            warnings: Vec::new(),
            listeners: Vec::new(),
            ops: Vec::new(),
            lock_timeout: LOCK_TIMEOUT,
        };
        let _lock = s.lock().ok(); // (Windows cannot rename a file over one that is being read)
        s.load_files();
        drop(_lock);
        s
    }

    /// (Re)read both files into memory; the changes not saved yet are put on top again by the caller.
    fn load_files(&mut self) {
        self.legacy = Map::new();
        self.v2 = V2Doc::default();
        self.newer_schema = false;
        self.legacy_broken = false;
        self.v2_broken = false;
        self.legacy_unreadable = None;
        self.v2_unreadable = None;
        self.dirty_legacy = false;
        self.dirty_v2 = false;
        self.warnings.clear();
        match read_json(&self.legacy_path) {
            Ok(Some(Value::Object(m))) => self.legacy = m,
            Ok(None) => {}
            other => {
                match other {
                    Err(Some(kind)) => self.legacy_unreadable = Some(kind),
                    _ => self.legacy_broken = true,
                }
                self.warnings.push(
                    t("settings.json could not be read: the defaults are used.").into_owned(),
                );
            }
        }
        // files written before the interval was given in milliseconds keep their value (seconds -> ms)
        if !self.legacy.contains_key("monitor_interval_ms") {
            if let Some(sec) = self
                .legacy
                .get("monitor_interval_sec")
                .and_then(Value::as_u64)
            {
                self.legacy.insert(
                    "monitor_interval_ms".into(),
                    Value::from(sec.saturating_mul(1000)),
                );
            }
        }
        self.legacy.remove("monitor_interval_sec");
        match read_json(&self.v2_path) {
            Ok(Some(mut doc)) if doc.is_object() => {
                let ver = doc
                    .get("schema_version")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                if ver > u64::from(SCHEMA_VERSION) {
                    self.newer_schema = true;
                    self.warnings.push(tf(
                        "settings.v2.json was written by a newer version (format {0}): it is used as is and not changed.",
                        &[&ver],
                    ));
                } else {
                    let to = migrate(&mut doc, u32::try_from(ver).unwrap_or(0));
                    self.dirty_v2 = to != u32::try_from(ver).unwrap_or(0);
                }
                self.v2 = Self::parse_v2(doc);
            }
            Ok(None) => {}
            other => {
                match other {
                    Err(Some(kind)) => self.v2_unreadable = Some(kind),
                    _ => self.v2_broken = true,
                }
                self.warnings.push(
                    t("settings.v2.json could not be read: the defaults are used.").into_owned(),
                );
            }
        }
    }

    fn parse_v2(doc: Value) -> V2Doc {
        let Value::Object(mut top) = doc else {
            return V2Doc::default();
        };
        let take_map = |v: Option<Value>| -> Map<String, Value> {
            match v {
                Some(Value::Object(m)) => m,
                _ => Map::new(),
            }
        };
        let by_id = |v: Option<Value>| -> BTreeMap<String, Map<String, Value>> {
            take_map(v)
                .into_iter()
                .filter(|(id, _)| valid_id(id))
                .filter_map(|(id, m)| match m {
                    Value::Object(m) => Some((id, m)),
                    _ => None,
                })
                .collect()
        };
        top.remove("schema_version");
        let global = take_map(top.remove("global"));
        let folders = by_id(top.remove("folders"));
        let hosts = by_id(top.remove("hosts"));
        let networks = take_map(top.remove("networks"));
        V2Doc {
            networks,
            global,
            folders,
            hosts,
            extra: top,
        }
    }

    /// Problems found while reading (shown once at start).
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// The table this store works with.
    pub fn registry(&self) -> Registry {
        self.reg
    }

    /// Call `f` with the keys that changed after every change (from any thread).
    pub fn subscribe(&mut self, f: impl Fn(&[String]) + Send + Sync + 'static) {
        self.listeners.push(Box::new(f));
    }

    fn notify(&self, keys: &[String]) {
        if !keys.is_empty() {
            for l in &self.listeners {
                l(keys);
            }
        }
    }

    // ------------------------------------------------------------------------------------------ reading

    /// The value set in exactly this layer (not validated), if any.
    pub fn explicit(&self, layer: &Layer, key: &str) -> Option<&Value> {
        let def = self.reg.get(key)?;
        match layer {
            Layer::Global => match def.store {
                Store::Legacy => self.legacy.get(key),
                Store::V2 => self.v2.global.get(key),
            },
            Layer::Folder(id) => self.v2.folders.get(id)?.get(key),
            Layer::Host(id) => self.v2.hosts.get(id)?.get(key),
        }
    }

    /// The value of `key` for `ctx` and where it comes from: host → folders (the nearest first) → global → default.
    /// A value that is not valid for the key is skipped (the next layer decides); `None` for an unknown key.
    pub fn get(&self, key: &str, ctx: &Ctx) -> Option<Resolved> {
        let def = self.reg.get(key)?;
        let mut layers: Vec<(Layer, Source)> = Vec::new();
        if let Some(h) = &ctx.host {
            layers.push((Layer::Host(h.clone()), Source::Host(h.clone())));
        }
        for f in ctx.folders.iter().rev() {
            layers.push((Layer::Folder(f.clone()), Source::Folder(f.clone())));
        }
        layers.push((Layer::Global, Source::Global));
        for (layer, source) in layers {
            if !def.scopes.allows(&layer) {
                continue;
            }
            if let Some(v) = self.explicit(&layer, key).and_then(|v| def.coerce(v)) {
                return Some(Resolved { value: v, source });
            }
        }
        Some(Resolved {
            value: def.default_value(),
            source: Source::Default,
        })
    }

    /// The global value of `key` (see [`get`](Self::get)).
    pub fn global(&self, key: &str) -> Option<Value> {
        self.get(key, &Ctx::default()).map(|r| r.value)
    }

    /// All keys of the old `settings.json` for `ctx` as the typed struct the rest of the program uses (the host's own
    /// font, scheme ... when it has them).
    pub fn settings_for(&self, ctx: &Ctx) -> Settings {
        let mut m = Map::new();
        for d in self.reg.defs().iter().filter(|d| d.store == Store::Legacy) {
            if let Some(r) = self.get(d.key, ctx) {
                m.insert(d.key.to_owned(), r.value);
            }
        }
        serde_json::from_value::<Settings>(Value::Object(m))
            .unwrap_or_default()
            .sanitized()
    }

    /// [`settings_for`](Self::settings_for) with the global values only.
    pub fn settings(&self) -> Settings {
        self.settings_for(&Ctx::default())
    }

    // ------------------------------------------------------------------------------------------ writing

    fn slot(&mut self, layer: &Layer, key: &str) -> Result<&mut Map<String, Value>, SetError> {
        let def = self.reg.get(key).ok_or(SetError::UnknownKey)?;
        if !def.scopes.allows(layer) {
            return Err(SetError::Scope);
        }
        let v2_write = !matches!((layer, def.store), (Layer::Global, Store::Legacy));
        if v2_write && self.newer_schema {
            return Err(SetError::ReadOnly);
        }
        match layer {
            Layer::Global => Ok(match def.store {
                Store::Legacy => &mut self.legacy,
                Store::V2 => &mut self.v2.global,
            }),
            Layer::Folder(id) if valid_id(id) => Ok(self.v2.folders.entry(id.clone()).or_default()),
            Layer::Host(id) if valid_id(id) => Ok(self.v2.hosts.entry(id.clone()).or_default()),
            _ => Err(SetError::BadId),
        }
    }

    /// Store `value` for `key` in `layer` after the strict check. Returns the keys that changed (none when the layer
    /// already had this value); the listeners have been told.
    pub fn set(&mut self, layer: &Layer, key: &str, value: Value) -> Result<Vec<String>, SetError> {
        let def = self.reg.get(key).ok_or(SetError::UnknownKey)?;
        let value = def.validate(&value).map_err(SetError::Invalid)?;
        let changed = self.put(layer, key, Some(value))?;
        self.notify(&changed);
        Ok(changed)
    }

    /// Remove the value of `key` in `layer` (global: back to the default; folder/host: the override is gone).
    pub fn reset(&mut self, layer: &Layer, key: &str) -> Result<Vec<String>, SetError> {
        let changed = self.put(layer, key, None)?;
        self.notify(&changed);
        Ok(changed)
    }

    fn put(
        &mut self,
        layer: &Layer,
        key: &str,
        value: Option<Value>,
    ) -> Result<Vec<String>, SetError> {
        if value.is_none() && self.explicit(layer, key).is_none() {
            self.reg.get(key).ok_or(SetError::UnknownKey)?;
            return Ok(Vec::new());
        }
        let same = value
            .as_ref()
            .is_some_and(|v| self.explicit(layer, key) == Some(v));
        if same {
            return Ok(Vec::new());
        }
        self.slot(layer, key)?; // scope, id, read-only checks
        let op = Op::Put(layer.clone(), key.to_owned(), value);
        self.apply_op(&op);
        self.ops.push(op);
        Ok(vec![key.to_owned()])
    }

    /// Make a change in memory (and mark the file dirty). Checked before; never fails.
    fn apply_op(&mut self, op: &Op) {
        match op {
            Op::Put(layer, key, value) => {
                let Some(def) = self.reg.get(key) else { return };
                let legacy = matches!((layer, def.store), (Layer::Global, Store::Legacy));
                let slot = match layer {
                    Layer::Global if legacy => &mut self.legacy,
                    Layer::Global => &mut self.v2.global,
                    Layer::Folder(id) => self.v2.folders.entry(id.clone()).or_default(),
                    Layer::Host(id) => self.v2.hosts.entry(id.clone()).or_default(),
                };
                match value {
                    Some(v) => {
                        slot.insert(key.clone(), v.clone());
                    }
                    None => {
                        slot.remove(key);
                    }
                }
                if legacy {
                    self.dirty_legacy = true;
                } else {
                    self.dirty_v2 = true;
                }
                self.prune(layer);
            }
            Op::Forget(layer) => {
                match layer {
                    Layer::Folder(id) => self.v2.folders.remove(id),
                    Layer::Host(id) => self.v2.hosts.remove(id),
                    Layer::Global => None,
                };
                self.dirty_v2 = true;
            }
            Op::Networks(target, value) => {
                match value {
                    Some(v) => {
                        self.v2.networks.insert(target.clone(), v.clone());
                    }
                    None => {
                        self.v2.networks.remove(target);
                    }
                }
                self.dirty_v2 = true;
            }
        }
    }

    /// What the user arranged on the page "Networks" of this target.
    pub fn networks(&self, target: &str) -> Option<Value> {
        self.v2.networks.get(target).cloned()
    }

    /// Keep (or with `None` forget) it. Nothing is changed in a file of a newer version.
    pub fn set_networks(&mut self, target: &str, value: Option<Value>) {
        if self.newer_schema || (value.is_none() && !self.v2.networks.contains_key(target)) {
            return;
        }
        let op = Op::Networks(target.to_owned(), value);
        self.apply_op(&op);
        self.ops.push(op);
    }

    /// Drop an empty folder / host entry.
    fn prune(&mut self, layer: &Layer) {
        match layer {
            Layer::Folder(id) if self.v2.folders.get(id).is_some_and(Map::is_empty) => {
                self.v2.folders.remove(id);
            }
            Layer::Host(id) if self.v2.hosts.get(id).is_some_and(Map::is_empty) => {
                self.v2.hosts.remove(id);
            }
            _ => {}
        }
    }

    /// Reset every key of `section` the screen shows (data such as saved tabs is never touched).
    pub fn reset_section(&mut self, layer: &Layer, section: Section) -> Vec<String> {
        let keys: Vec<&str> = self.reg.section(section).map(|d| d.key).collect();
        self.reset_keys(layer, &keys)
    }

    /// Reset every key the screen shows in `layer`.
    pub fn reset_all(&mut self, layer: &Layer) -> Vec<String> {
        let keys: Vec<&str> = self
            .reg
            .defs()
            .iter()
            .filter(|d| d.visible)
            .map(|d| d.key)
            .collect();
        self.reset_keys(layer, &keys)
    }

    fn reset_keys(&mut self, layer: &Layer, keys: &[&str]) -> Vec<String> {
        let mut changed = Vec::new();
        for k in keys {
            if let Ok(c) = self.put(layer, k, None) {
                changed.extend(c);
            }
        }
        self.notify(&changed);
        changed
    }

    /// A folder or a host was deleted: its overrides go with it.
    pub fn forget(&mut self, layer: &Layer) -> Vec<String> {
        let keys: Vec<String> = match layer {
            Layer::Folder(id) => self.v2.folders.get(id),
            Layer::Host(id) => self.v2.hosts.get(id),
            Layer::Global => None,
        }
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
        if !keys.is_empty() && !self.newer_schema {
            let op = Op::Forget(layer.clone());
            self.apply_op(&op);
            self.ops.push(op);
            self.notify(&keys);
            return keys;
        }
        Vec::new()
    }

    /// The keys of the layer that hold an explicit value (the screen marks them as changed).
    pub fn overridden(&self, layer: &Layer) -> Vec<&str> {
        self.reg
            .defs()
            .iter()
            .filter(|d| self.explicit(layer, d.key).is_some())
            .map(|d| d.key)
            .collect()
    }

    // ------------------------------------------------------------------------------------------ files

    /// How long [`save`](Self::save) waits for another running copy of the program that is writing (default 10 s).
    pub fn set_lock_timeout(&mut self, d: std::time::Duration) {
        self.lock_timeout = d;
    }

    /// The lock file next to `settings.json`: held (exclusively, by the operating system, so it also disappears with a
    /// crashed process) while the files are read and written.
    fn lock(&self) -> std::io::Result<std::fs::File> {
        let path = self.legacy_path.with_file_name("settings.lock");
        let f = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)?;
        let start = std::time::Instant::now();
        loop {
            match f.try_lock() {
                Ok(()) => return Ok(f),
                Err(std::fs::TryLockError::WouldBlock) if start.elapsed() < self.lock_timeout => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                Err(std::fs::TryLockError::WouldBlock) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        "the settings files are being written by another copy of the program",
                    ));
                }
                Err(std::fs::TryLockError::Error(e)) => return Err(e),
            }
        }
    }

    /// Several copies of the program may run at once (the old version had no single-instance check either), so a save
    /// never writes the picture this copy loaded at start. Under the lock the files are read AGAIN, the changes made
    /// here (and only those: key by key) are put on top, and the result is written; this copy then continues with the
    /// merged state. Two copies changing different keys lose nothing; on the same key the last save wins. Only the
    /// files that changed are written.
    pub fn save(&mut self) -> std::io::Result<()> {
        if self.ops.is_empty() && !self.dirty_legacy && !self.dirty_v2 {
            return Ok(());
        }
        let _lock = self.lock()?;
        let ops = std::mem::take(&mut self.ops);
        let before = self.snapshot();
        self.load_files();
        for op in &ops {
            // a v2 file that turned out to be newer meanwhile is not changed
            if self.newer_schema
                && !matches!(op, Op::Put(Layer::Global, k, _) if self.reg.get(k).is_some_and(|d| d.store == Store::Legacy))
            {
                continue;
            }
            self.apply_op(op);
        }
        let result = self.write_files();
        if result.is_err() {
            self.ops = ops; // try again at the next save
        }
        let changed = self.diff(&before);
        self.notify(&changed);
        result
    }

    fn write_files(&mut self) -> std::io::Result<()> {
        if let (true, Some(kind)) = (self.dirty_legacy, self.legacy_unreadable) {
            return Err(kind.into());
        }
        if let (true, Some(kind)) = (self.dirty_v2, self.v2_unreadable) {
            return Err(kind.into());
        }
        if self.dirty_legacy {
            if self.legacy_broken && self.legacy_path.exists() {
                let mut bad = self.legacy_path.as_os_str().to_owned();
                bad.push(".bad");
                let _ = std::fs::copy(&self.legacy_path, PathBuf::from(bad));
                self.legacy_broken = false;
            }
            let json = serde_json::to_vec_pretty(&Value::Object(self.legacy.clone()))
                .map_err(std::io::Error::other)?;
            write_atomic(&self.legacy_path, &json)?;
            self.dirty_legacy = false;
        }
        if self.dirty_v2 {
            if self.newer_schema {
                return Err(std::io::Error::other(
                    "settings.v2.json was written by a newer version",
                ));
            }
            if self.v2_broken && self.v2_path.exists() {
                let mut bad = self.v2_path.as_os_str().to_owned();
                bad.push(".bad");
                std::fs::copy(&self.v2_path, PathBuf::from(bad))?;
                self.v2_broken = false;
            }
            let mut top = Map::new();
            top.insert("schema_version".into(), Value::from(SCHEMA_VERSION));
            top.insert("global".into(), Value::Object(self.v2.global.clone()));
            let ids = |m: &BTreeMap<String, Map<String, Value>>| -> Value {
                Value::Object(
                    m.iter()
                        .map(|(k, v)| (k.clone(), Value::Object(v.clone())))
                        .collect(),
                )
            };
            top.insert("folders".into(), ids(&self.v2.folders));
            top.insert("hosts".into(), ids(&self.v2.hosts));
            if !self.v2.networks.is_empty() {
                top.insert("networks".into(), Value::Object(self.v2.networks.clone()));
            }
            for (k, v) in &self.v2.extra {
                top.entry(k.clone()).or_insert_with(|| v.clone());
            }
            let json =
                serde_json::to_vec_pretty(&Value::Object(top)).map_err(std::io::Error::other)?;
            write_atomic(&self.v2_path, &json)?;
            self.dirty_v2 = false;
        }
        Ok(())
    }

    /// Pick up what another running copy has saved (call now and then, or when the window gets focus): the files are read
    /// again, the changes made here and not saved yet stay on top. Returns the keys whose value changed (the listeners
    /// have been told).
    pub fn reload(&mut self) -> Vec<String> {
        let before = self.snapshot();
        let ops = std::mem::take(&mut self.ops);
        let lock = self.lock().ok(); // reading a file that is just being renamed is fine, but wait if we can
        self.load_files();
        drop(lock);
        for op in &ops {
            self.apply_op(op);
        }
        self.ops = ops;
        let changed = self.diff(&before);
        self.notify(&changed);
        changed
    }

    /// Every explicitly set value of the keys in the table.
    fn snapshot(&self) -> BTreeMap<(Layer, String), Value> {
        let mut m = BTreeMap::new();
        for d in self.reg.defs() {
            let mut layers = vec![Layer::Global];
            layers.extend(self.v2.folders.keys().map(|i| Layer::Folder(i.clone())));
            layers.extend(self.v2.hosts.keys().map(|i| Layer::Host(i.clone())));
            for l in layers {
                if let Some(v) = self.explicit(&l, d.key) {
                    m.insert((l, d.key.to_owned()), v.clone());
                }
            }
        }
        m
    }

    /// Keys whose explicit values differ from `before`.
    fn diff(&self, before: &BTreeMap<(Layer, String), Value>) -> Vec<String> {
        let now = self.snapshot();
        let mut keys: Vec<String> = now
            .iter()
            .filter(|(k, v)| before.get(*k) != Some(v))
            .map(|(k, _)| k.1.clone())
            .chain(
                before
                    .keys()
                    .filter(|k| !now.contains_key(*k))
                    .map(|k| k.1.clone()),
            )
            .collect();
        keys.sort();
        keys.dedup();
        keys
    }

    // ------------------------------------------------------------------------------------------ export / import

    /// Everything that may be shared: the effective global value of every exportable key and all overrides of
    /// folders and hosts. No secrets exist among the settings (passwords and keys are in the vault, which is never
    /// part of it); machine-specific keys (paths, the tabs of the last run) are left out.
    pub fn export(&self) -> Value {
        let mut global = Map::new();
        for d in self.reg.defs().iter().filter(|d| d.export) {
            if let Some(v) = self.global(d.key) {
                global.insert(d.key.to_owned(), v);
            }
        }
        let layer_map = |m: &BTreeMap<String, Map<String, Value>>| -> Value {
            let mut out = Map::new();
            for (id, vals) in m {
                let mut o = Map::new();
                for (k, v) in vals {
                    if let Some(c) = self
                        .reg
                        .get(k)
                        .filter(|d| d.export)
                        .and_then(|d| d.coerce(v))
                    {
                        o.insert(k.clone(), c);
                    }
                }
                if !o.is_empty() {
                    out.insert(id.clone(), Value::Object(o));
                }
            }
            Value::Object(out)
        };
        let mut top = Map::new();
        top.insert("format".into(), Value::from(EXPORT_FORMAT));
        top.insert("schema_version".into(), Value::from(SCHEMA_VERSION));
        top.insert("global".into(), Value::Object(global));
        top.insert("folders".into(), layer_map(&self.v2.folders));
        top.insert("hosts".into(), layer_map(&self.v2.hosts));
        Value::Object(top)
    }

    /// What importing `doc` would change and refuse. Nothing is changed yet ([`apply_import`](Self::apply_import)).
    pub fn import_preview(
        &self,
        doc: &Value,
        mode: ImportMode,
    ) -> Result<ImportPreview, ImportError> {
        if doc.get("format").and_then(Value::as_str) != Some(EXPORT_FORMAT) {
            return Err(ImportError::NotSettings);
        }
        let ver = doc
            .get("schema_version")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if ver > u64::from(SCHEMA_VERSION) {
            return Err(ImportError::Newer(ver));
        }
        let mut doc = doc.clone();
        migrate(&mut doc, u32::try_from(ver).unwrap_or(0));
        let mut p = ImportPreview::default();
        let mut seen: Vec<(Layer, String)> = Vec::new();

        let mut entry = |p: &mut ImportPreview, layer: Layer, key: &str, val: &Value| {
            let place = layer_text(&layer);
            let reject = |p: &mut ImportPreview, reason: String| {
                p.rejected.push(Rejected {
                    place: place.clone(),
                    key: key.to_owned(),
                    reason,
                });
            };
            let Some(def) = self.reg.get(key) else {
                return reject(p, SetError::UnknownKey.to_string());
            };
            if !def.export {
                return reject(p, t("This setting is not exported.").into_owned());
            }
            if !def.scopes.allows(&layer) {
                return reject(p, SetError::Scope.to_string());
            }
            let new = match def.validate(val) {
                Ok(v) => v,
                Err(m) => return reject(p, m),
            };
            seen.push((layer.clone(), key.to_owned()));
            let old = match layer {
                Layer::Global => self.global(key),
                _ => self.explicit(&layer, key).and_then(|v| def.coerce(v)),
            };
            if old.as_ref() == Some(&new) {
                p.unchanged += 1;
            } else {
                p.changes.push(ImportChange {
                    layer,
                    key: key.to_owned(),
                    old,
                    new: Some(new),
                });
            }
        };
        if let Some(g) = doc.get("global").and_then(Value::as_object) {
            for (k, v) in g {
                entry(&mut p, Layer::Global, k, v);
            }
        }
        for (part, mk) in [
            ("folders", Layer::Folder as fn(String) -> Layer),
            ("hosts", Layer::Host),
        ] {
            if let Some(o) = doc.get(part).and_then(Value::as_object) {
                for (id, vals) in o {
                    let layer = mk(id.clone());
                    if !valid_id(id) {
                        p.rejected.push(Rejected {
                            place: layer_text(&layer),
                            key: String::new(),
                            reason: SetError::BadId.to_string(),
                        });
                        continue;
                    }
                    for (k, v) in vals.as_object().into_iter().flatten() {
                        entry(&mut p, layer.clone(), k, v);
                    }
                }
            }
        }
        if mode == ImportMode::Replace {
            // what the file does not mention goes back to the default / loses its override
            for d in self.reg.defs().iter().filter(|d| d.export) {
                let mut layers: Vec<Layer> = vec![Layer::Global];
                layers.extend(self.v2.folders.keys().map(|i| Layer::Folder(i.clone())));
                layers.extend(self.v2.hosts.keys().map(|i| Layer::Host(i.clone())));
                for l in layers {
                    if !d.scopes.allows(&l) || seen.contains(&(l.clone(), d.key.to_owned())) {
                        continue;
                    }
                    let current = match l {
                        Layer::Global => self.global(d.key).filter(|v| *v != d.default_value()),
                        _ => self.explicit(&l, d.key).and_then(|v| d.coerce(v)),
                    };
                    if current.is_some() {
                        p.changes.push(ImportChange {
                            layer: l,
                            key: d.key.to_owned(),
                            old: current,
                            new: None,
                        });
                    }
                }
            }
        }
        Ok(p)
    }

    /// Make the changes of a preview (already validated); the listeners get one call with all keys.
    pub fn apply_import(&mut self, preview: &ImportPreview) -> Result<Vec<String>, SetError> {
        let mut changed: Vec<String> = Vec::new();
        for c in &preview.changes {
            changed.extend(self.put(&c.layer, &c.key, c.new.clone())?);
        }
        changed.sort();
        changed.dedup();
        self.notify(&changed);
        Ok(changed)
    }
}
