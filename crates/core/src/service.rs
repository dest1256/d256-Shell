//! Transport-independent application API. Tauri and devbridge both just forward
//! `call(method, params)` here, so the UI can be tested against the real core.
use crate::hub::{ConnectArgs, Engine, Hub, PasswordMode, TermContext};
use crate::paths::DataDirs;
use crate::settings::{AutoPasswordMode, Settings};
use crate::terminal::session::ReadResult;
use crate::terminal::ssh;
use crate::vault::{KdfParams, Server, Vault, VaultError};
use base64ct::{Base64, Encoding};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Mutex;

mod engines;
mod exchange;
mod folders;
mod holders;
mod layers;
mod local;
mod tasks;

#[derive(Debug, Serialize)]
pub struct ApiError {
    pub code: &'static str,
    pub message: String,
    /// Machine readable extras (e.g. host key fingerprint for a "key changed" refusal).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

impl ApiError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            details: None,
        }
    }
}

impl From<VaultError> for ApiError {
    fn from(e: VaultError) -> Self {
        let code = match &e {
            VaultError::Missing { .. } => "vault_missing",
            VaultError::Corrupt(_) => "vault_corrupt",
            VaultError::UnsupportedVersion(_) => "vault_version",
            VaultError::AuthFailed => "auth_failed",
            VaultError::Io(_) => "io",
            VaultError::Crypto(_) => "crypto",
            VaultError::ChangedElsewhere => "vault_changed",
        };
        Self::new(code, e.to_string())
    }
}

/// What the UI is allowed to see about a server: never the password.
#[derive(Debug, Serialize)]
pub struct ServerView {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    /// "ssh" or "sftp" (files only).
    pub kind: String,
    pub initial_dir: Option<String>,
    pub ssh_extra_args: Option<String>,
    pub has_password: bool,
    pub key_path: Option<String>,
    pub has_key_passphrase: bool,
    /// The private key is kept in the vault (never sent to the UI).
    pub has_key_data: bool,
}

impl From<&Server> for ServerView {
    fn from(s: &Server) -> Self {
        Self {
            id: s.id.clone(),
            name: s.name.clone(),
            host: s.host.clone(),
            port: s.port,
            username: s.username.clone(),
            kind: s.kind.clone(),
            initial_dir: s.initial_dir.clone(),
            ssh_extra_args: s.ssh_extra_args.clone(),
            has_password: !s.password.is_empty(),
            key_path: s.key_path.clone(),
            has_key_passphrase: !s.key_passphrase.is_empty(),
            has_key_data: !s.key_data.is_empty(),
        }
    }
}

#[derive(Debug, Deserialize)]
struct ServerInput {
    id: Option<String>,
    name: String,
    host: String,
    port: u16,
    username: String,
    /// `None` keeps the stored password (edit), `Some("")` clears it.
    password: Option<String>,
    /// "ssh" or "sftp"; only used for a new server (a saved one keeps its kind).
    kind: Option<String>,
    initial_dir: Option<String>,
    ssh_extra_args: Option<String>,
    /// Private key file for key login; empty / None = no key (and the saved passphrase is dropped).
    key_path: Option<String>,
    /// `None` keeps the stored passphrase (edit), `Some("")` clears it.
    key_passphrase: Option<String>,
    /// The text of a private key to keep in the vault (encrypted). `None` keeps the stored one (edit),
    /// `Some("")` removes it. Setting a `key_path` replaces a stored key.
    key_data: Option<String>,
}

pub struct Service {
    dirs: DataDirs,
    kdf: KdfParams,
    vault: Mutex<Option<Vault>>,
    hub: Hub,
    settings: Mutex<Settings>,
    /// What settings.json held when this copy last read or wrote it (the ancestor of the merge on save).
    settings_base: Mutex<Settings>,
    /// Overrides of folders and hosts (`settings.v2.json`).
    layers: layers::Layers,
    /// Program that ssh starts as SSH_ASKPASS: this executable (it switches to helper mode by env var).
    askpass_exe: std::path::PathBuf,
    /// Counters of this computer (the local monitor keeps state between samples).
    localmon: Mutex<crate::localmon::LocalMonitor>,
    /// The task manager of this computer.
    localtasks: Mutex<crate::tasks_local::LocalTasks>,
    /// The "who uses it" searches that are running, by the token the window gave them.
    searches:
        Mutex<std::collections::HashMap<String, std::sync::Arc<std::sync::atomic::AtomicBool>>>,
    dirsizes: crate::dirsize::Jobs,
    localspace: Mutex<crate::space::LocalSpace>,
    /// An export file that was opened and waits for the choices of the user.
    importing: Mutex<Option<crate::vault::VaultData>>,
    /// What the page has open (see `page_state_set`); in memory only.
    page_state: Mutex<Option<Value>>,
}

/// The state of the page may hold the unsaved text of open files.
const PAGE_STATE_MAX: usize = 8 * 1024 * 1024;

/// A line in the log of the data folder (never put secrets in `msg`).
fn log_note(dirs: &DataDirs, msg: &str) {
    let _ = std::fs::create_dir_all(dirs.logs());
    if let Ok(l) = crate::logging::Logger::open(&dirs.logs()) {
        l.error(msg);
    }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn new_id() -> Result<String, ApiError> {
    let mut b = [0u8; 8];
    getrandom::fill(&mut b).map_err(|e| ApiError::new("crypto", e.to_string()))?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

fn norm(s: Option<String>) -> Option<String> {
    s.map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// Validate user-supplied connection fields. Host and user end up in ssh argv, so a leading `-`
/// (option injection) and whitespace/control characters are rejected.
fn validate_target(host: &str, username: &str, port: u16) -> Result<(), ApiError> {
    let bad = |c: char| c.is_whitespace() || c.is_control();
    if host.is_empty() || host.starts_with('-') || host.contains(bad) || host.contains('@') {
        return Err(ApiError::new("invalid", "Invalid server address."));
    }
    if username.is_empty() || username.starts_with('-') || username.contains(bad) {
        return Err(ApiError::new("invalid", "Invalid user name."));
    }
    if port == 0 {
        return Err(ApiError::new(
            "invalid",
            "The port must be from 1 to 65535.",
        ));
    }
    Ok(())
}

fn validate(i: &ServerInput) -> Result<(), ApiError> {
    if i.name.trim().is_empty() {
        return Err(ApiError::new("invalid", "Specify the server name."));
    }
    validate_target(&i.host, &i.username, i.port)
}

impl Service {
    pub fn new(dirs: DataDirs) -> Self {
        Self::with_kdf(dirs, KdfParams::default())
    }

    /// Cheaper KDF parameters are for tests only.
    pub fn with_kdf(dirs: DataDirs, kdf: KdfParams) -> Self {
        let hub = Hub::new(dirs.known_hosts());
        let (settings, problems) = Settings::load_report(&dirs.settings());
        for p in &problems {
            log_note(&dirs, p);
        }
        hub.transfers
            .set_parallel(settings.parallel_transfers as usize);
        let layers = layers::Layers::open(&dirs);
        let log: crate::dirsize::Note = {
            let dirs = dirs.clone();
            std::sync::Arc::new(move |m: &str| log_note(&dirs, m))
        };
        Self {
            layers,
            dirs,
            kdf,
            vault: Mutex::new(None),
            hub,
            settings_base: Mutex::new(settings.clone()),
            settings: Mutex::new(settings),
            askpass_exe: std::env::current_exe().unwrap_or_default(),
            localmon: Mutex::new(crate::localmon::LocalMonitor::new()),
            localtasks: Default::default(),
            searches: Default::default(),
            dirsizes: crate::dirsize::Jobs::with_log(log),
            localspace: Default::default(),
            importing: Default::default(),
            page_state: Mutex::new(None),
        }
    }

    /// Use another executable as the askpass helper (tests: the test binary itself has no helper mode).
    pub fn with_askpass_exe(mut self, exe: std::path::PathBuf) -> Self {
        self.askpass_exe = exe;
        self
    }

    /// The folders of the program's data.
    pub fn dirs(&self) -> &DataDirs {
        &self.dirs
    }

    fn settings_snapshot(&self) -> Settings {
        self.settings.lock().expect("lock").clone()
    }

    /// Locate ssh and read its version.
    fn resolve_ssh(&self) -> Result<(std::path::PathBuf, ssh::SshVersion), ApiError> {
        let s = self.settings_snapshot();
        let path = ssh::find_ssh(&s.ssh_path, &self.dirs.openssh()).ok_or_else(|| {
            ApiError::new(
                "ssh_not_found",
                if cfg!(windows) {
                    "ssh.exe not found. Install the Windows OpenSSH client or set the path in Settings (or put a portable OpenSSH in the data folder\\OpenSSH)."
                } else {
                    "ssh not found. Install the OpenSSH client (Ubuntu: sudo apt install openssh-client; Arch: sudo pacman -S openssh) or set the path in Settings."
                },
            )
        })?;
        let v = ssh::detect(&path).map_err(|m| ApiError::new("ssh_failed", m))?;
        Ok((path, v))
    }

    /// Effective automatic password mode for this ssh version.
    fn effective_mode(&self, v: &ssh::SshVersion) -> PasswordMode {
        match self.settings_snapshot().auto_password {
            AutoPasswordMode::Off => PasswordMode::Off,
            AutoPasswordMode::Expect => PasswordMode::Expect,
            // Old ssh ignores SSH_ASKPASS_REQUIRE: fall back to the guarded expect mode.
            AutoPasswordMode::Askpass | AutoPasswordMode::Auto => {
                if v.supports_askpass_force() {
                    PasswordMode::Askpass
                } else {
                    PasswordMode::Expect
                }
            }
        }
    }

    /// Process id of the terminal's ssh (diagnostics and tests).
    pub fn term_session_id(&self, term_id: &str) -> Option<String> {
        self.hub.term_session(term_id)
    }

    pub fn term_pid(&self, term_id: &str) -> Option<u32> {
        self.hub.term_pid(term_id)
    }

    /// Raw terminal output for the reader that opened the terminal.
    pub fn term_read_raw(
        &self,
        term_id: &str,
        timeout: std::time::Duration,
    ) -> Result<ReadResult, ApiError> {
        self.hub.term_read(term_id, 0, timeout)
    }

    /// Raw terminal output for streaming transports (Tauri channel); `reader` from `term_attach`.
    pub fn term_read_as(
        &self,
        term_id: &str,
        reader: u64,
        timeout: std::time::Duration,
    ) -> Result<ReadResult, ApiError> {
        self.hub.term_read(term_id, reader, timeout)
    }

    fn term_open(&self, params: &Value) -> Result<Value, ApiError> {
        let sid = params
            .get("session_id")
            .and_then(Value::as_str)
            .ok_or_else(|| ApiError::new("invalid", "Missing parameter session_id"))?;
        let dim = |k: &str, d: u64| {
            params
                .get(k)
                .and_then(Value::as_u64)
                .unwrap_or(d)
                .clamp(1, 1000) as u16
        };
        let plan = self.plan_engines(
            self.hub.session_server_id(sid).as_deref(),
            &self.hub.session_extra_args(sid),
        );
        self.ensure_args_valid(&plan)?;
        // the session of a jump host that the system ssh had to take over has no built-in connection for the terminal
        let terminal = if plan.jump_rule && !self.hub.has_builtin_link(sid) {
            Engine::OpenSsh
        } else {
            plan.terminal
        };
        // `ssh.exe` through a jump host may show nothing: the window says what to do when it stays silent
        let forwarding_ignored = plan.forwarding_ignored;
        let silence_hint = cfg!(windows) && plan.jumps && terminal == Engine::OpenSsh;
        let (engine, program, mode, version_raw) = match (terminal, plan.ssh) {
            (Engine::Builtin, _) => (
                Engine::Builtin,
                std::path::PathBuf::new(),
                PasswordMode::Off,
                String::new(),
            ),
            (Engine::OpenSsh, Err(e)) => return Err(e),
            (Engine::OpenSsh, Ok((program, version))) => {
                let mode = self.effective_mode(&version);
                (Engine::OpenSsh, program, mode, version.raw.clone())
            }
        };
        let ctx = TermContext {
            engine,
            ssh_program: program,
            mode,
            known_hosts: self.dirs.known_hosts(),
            askpass_exe: self.askpass_exe.clone(),
            staging: self.dirs.staging(),
            global_extra: plan.extra.clone(),
        };
        let term_id = self
            .hub
            .term_open(sid, dim("cols", 80), dim("rows", 24), &ctx)?;
        Ok(
            json!({ "term_id": term_id, "engine": engine.name(), "mode": mode.name(), "ssh_version": version_raw, "silence_hint": silence_hint, "forwarding_ignored": forwarding_ignored }),
        )
    }

    fn ssh_info(&self) -> Value {
        let mut info = self.found_ssh();
        // Windows has no ControlMaster: the system ssh cannot share a login, and Automatic does not take it for that
        info["login_sharing"] = Value::from(cfg!(unix));
        info
    }

    fn found_ssh(&self) -> Value {
        match self.resolve_ssh() {
            Ok((path, v)) => json!({
                "found": true, "path": path.to_string_lossy(), "version": v.raw,
                "askpass_supported": v.supports_askpass_force(),
                "mode": self.effective_mode(&v).name(),
            }),
            Err(e) => json!({ "found": false, "error": e.message }),
        }
    }

    fn set_settings(&self, patch: &Value) -> Result<Value, ApiError> {
        let mut cur = serde_json::to_value(self.settings_snapshot()).expect("serialize");
        if let (Some(c), Some(p)) = (cur.as_object_mut(), patch.as_object()) {
            for (k, v) in p {
                c.insert(k.clone(), v.clone());
            }
        }
        let new: Settings = serde_json::from_value(cur)
            .map_err(|e| ApiError::new("invalid", format!("Invalid settings: {e}")))?;
        let new = new.sanitized();
        let base = self.settings_base.lock().expect("lock").clone();
        let new = new
            .save_merged(&self.dirs.settings(), &base)
            .map_err(|e| ApiError::new("io", format!("Could not save the settings: {e}")))?;
        *self.settings_base.lock().expect("lock") = new.clone();
        self.hub
            .transfers
            .set_parallel(new.parallel_transfers as usize);
        *self.settings.lock().expect("lock") = new.clone();
        Ok(serde_json::to_value(new).expect("serialize"))
    }

    /// Path of the `known_hosts` file in use (shown in diagnostics and used by tests).
    pub fn staging_dir(&self) -> std::path::PathBuf {
        self.dirs.staging()
    }

    pub fn known_hosts_path(&self) -> std::path::PathBuf {
        self.dirs.known_hosts()
    }

    fn status(&self) -> Value {
        let unlocked = self.vault.lock().map(|g| g.is_some()).unwrap_or(false);
        let state = if unlocked {
            "unlocked"
        } else if self.dirs.vault().exists() || self.dirs.vault_bak().exists() {
            // A lone .bak means vault.bin was lost mid-write: unlock will report Missing{backup_exists}.
            "locked"
        } else {
            "no_vault"
        };
        json!({ "state": state, "backup_exists": self.dirs.vault_bak().exists() })
    }

    /// The key of the unlocked vault (see [`Vault::quick_unlock_key`]). Not part of `call`: the window never gets it.
    pub fn quick_unlock_key(&self) -> Result<zeroize::Zeroizing<[u8; 32]>, ApiError> {
        self.with_vault(|v| Ok(v.quick_unlock_key()))
    }

    /// Unlock with that key instead of the master password.
    pub fn unlock_with_key(&self, key: &[u8; 32]) -> Result<Value, ApiError> {
        let v = Vault::unlock_with_key(&self.dirs.vault(), key)?;
        *self.lock()? = Some(v);
        Ok(self.status())
    }

    /// One call of the API. Notices left by merging the vault with another copy's changes travel with the answer of the next call
    /// that returns an object (`"notices": [{msg, args}]`).
    pub fn call(&self, method: &str, params: Value) -> Result<Value, ApiError> {
        let mut r = self.call_inner(method, params);
        // whatever may have changed "Allow running commands on servers": open sessions follow at once
        if matches!(
            method,
            "set_settings"
                | "settings_reset"
                | "settings_import_apply"
                | "layer_set"
                | "layer_reset"
                | "sync_external"
        ) {
            self.apply_commands();
        }
        if let (Ok(Value::Object(o)), false) = (
            &mut r,
            matches!(
                method,
                "get_settings" | "set_settings" | "sync_external" | "settings_for" | "registry"
            ),
        ) {
            if let Ok(mut g) = self.vault.lock() {
                if let Some(v) = g.as_mut() {
                    let n = v.take_notices();
                    if !n.is_empty() {
                        o.insert(
                            "notices".into(),
                            serde_json::to_value(n).unwrap_or_default(),
                        );
                    }
                }
            }
        }
        r
    }

    /// Pick up what another copy of the program wrote to settings.json and vault.bin (the UI calls it when the window gets the focus).
    fn sync_external(&self) -> Result<Value, ApiError> {
        let mut settings_changed = false;
        // a file that cannot be read just now changes nothing here: the next focus tries again
        if let Ok((disk, problems)) = Settings::read_report(&self.dirs.settings()) {
            for p in &problems {
                log_note(&self.dirs, p);
            }
            let mut base = self.settings_base.lock().expect("lock");
            if disk != *base {
                self.hub
                    .transfers
                    .set_parallel(disk.parallel_transfers as usize);
                *self.settings.lock().expect("lock") = disk.clone();
                *base = disk;
                settings_changed = true;
            }
        }
        let (mut vault_changed, mut notices) = (false, Vec::new());
        if let Some(v) = self.lock()?.as_mut() {
            vault_changed = v.refresh().map_err(ApiError::from)?;
            notices = v.take_notices();
        }
        Ok(json!({ "settings": settings_changed, "vault": vault_changed, "notices": notices }))
    }

    fn call_inner(&self, method: &str, params: Value) -> Result<Value, ApiError> {
        let p = |k: &str| params.get(k).and_then(Value::as_str).map(str::to_owned);
        let need = |k: &str| {
            p(k).ok_or_else(|| ApiError::new("invalid", format!("Missing parameter {k}")))
        };
        match method {
            "status" => Ok(self.status()),
            "create_vault" => {
                let master = need("master")?;
                if master.chars().count() < 8 {
                    return Err(ApiError::new(
                        "invalid",
                        "The master password must be at least 8 characters long.",
                    ));
                }
                let v = Vault::create(&self.dirs.vault(), &master, self.kdf)?;
                *self.lock()? = Some(v);
                Ok(self.status())
            }
            "unlock" => {
                let v = Vault::unlock(&self.dirs.vault(), &need("master")?)?;
                *self.lock()? = Some(v);
                Ok(self.status())
            }
            "restore_backup" => {
                let v = Vault::restore_from_backup(&self.dirs.vault(), &need("master")?)?;
                *self.lock()? = Some(v);
                Ok(self.status())
            }
            "lock" => {
                self.forget_import();
                *self.lock()? = None;
                Ok(self.status())
            }
            "change_master" => {
                let (old, new) = (need("old")?, need("new")?);
                if new.chars().count() < 8 {
                    return Err(ApiError::new(
                        "invalid",
                        "The master password must be at least 8 characters long.",
                    ));
                }
                Vault::unlock(&self.dirs.vault(), &old)?; // verify the old password against the file
                self.with_vault(|v| v.change_master(&new).map(|_| json!({})))
            }
            "list_servers" => self.with_vault(|v| {
                let list: Vec<ServerView> = v.data.servers.iter().map(ServerView::from).collect();
                Ok(json!(list))
            }),
            "get_password" => {
                let id = need("id")?;
                self.with_vault(|v| {
                    Ok(json!(v
                        .data
                        .servers
                        .iter()
                        .find(|s| s.id == id)
                        .map(|s| s.password.clone())))
                })
            }
            "key_read" => {
                // the text of a private key file, for the server form (it is stored only when the form is saved)
                let path = need("path")?;
                let p = crate::keyfile::check(&path).map_err(|m| ApiError::new("key_error", m))?;
                let len = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                if len > crate::keyfile::MAX_KEY_TEXT as u64 {
                    return Err(ApiError::new(
                        "key_error",
                        "This is not a private key file: it is too large.",
                    ));
                }
                let text = std::fs::read_to_string(&p).map_err(|e| {
                    ApiError::new("key_error", format!("Could not read the key: {e}"))
                })?;
                let text =
                    crate::keyfile::check_text(&text).map_err(|m| ApiError::new("key_error", m))?;
                Ok(json!(text))
            }
            "save_server" => {
                let input: ServerInput = serde_json::from_value(params.clone())
                    .map_err(|e| ApiError::new("invalid", e.to_string()))?;
                validate(&input)?;
                let id_new = new_id()?;
                // a pasted key is checked (and its line ends fixed) before the vault is touched
                let mut input = input;
                let new_key = match input.key_data.take() {
                    Some(d) if !d.trim().is_empty() => Some(
                        crate::keyfile::check_text(&d)
                            .map_err(|m| ApiError::new("key_error", m))?,
                    ),
                    other => other.map(|_| String::new()),
                };
                self.with_vault(|v| {
                    let t = now();
                    let idx = input
                        .id
                        .as_ref()
                        .and_then(|id| v.data.servers.iter().position(|s| &s.id == id));
                    let key_path = norm(input.key_path.take());
                    let (id, created, password) = match idx {
                        Some(i) => {
                            let old = &v.data.servers[i];
                            (
                                old.id.clone(),
                                old.created,
                                input
                                    .password
                                    .take()
                                    .unwrap_or_else(|| old.password.clone()),
                            )
                        }
                        None => (id_new, t, input.password.take().unwrap_or_default()),
                    };
                    let old_pp = idx
                        .map(|i| v.data.servers[i].key_passphrase.clone())
                        .unwrap_or_default();
                    // the key: a file (path only) or the text kept in the vault, never both
                    let old_data = idx
                        .map(|i| v.data.servers[i].key_data.clone())
                        .unwrap_or_default();
                    let key_data = match new_key {
                        _ if key_path.is_some() => String::new(),
                        Some(d) => d,
                        None => old_data,
                    };
                    let has_key = key_path.is_some() || !key_data.is_empty();
                    let key_passphrase = match (has_key, input.key_passphrase.take()) {
                        (false, _) => String::new(),
                        (true, Some(p)) => p,
                        (true, None) => old_pp,
                    };
                    let s = Server {
                        id: id.clone(),
                        name: input.name.trim().to_string(),
                        host: input.host,
                        port: input.port,
                        username: input.username,
                        password,
                        kind: match idx {
                            Some(i) => v.data.servers[i].kind.clone(),
                            None if input.kind.as_deref() == Some("sftp") => "sftp".into(),
                            None => "ssh".into(),
                        },
                        initial_dir: norm(input.initial_dir),
                        ssh_extra_args: norm(input.ssh_extra_args),
                        key_path,
                        key_passphrase,
                        key_data,
                        created,
                        updated: t,
                    };
                    match idx {
                        Some(i) => v.data.servers[i] = s,
                        None => v.data.servers.push(s),
                    }
                    v.save().map(|_| json!({ "id": id }))
                })
            }
            "duplicate_server" => {
                let id = need("id")?;
                let id_new = new_id()?;
                self.with_vault(|v| {
                    let Some(src) = v.data.servers.iter().find(|s| s.id == id).cloned() else {
                        return Ok(json!(null));
                    };
                    let mut copy = src.clone();
                    copy.id = id_new.clone();
                    copy.name = format!("{} (copy)", src.name);
                    copy.created = now();
                    copy.updated = copy.created;
                    v.data.servers.push(copy);
                    v.save().map(|_| json!({ "id": id_new }))
                })
            }
            "connect" => self.connect(&params),
            "get_settings" => Ok(self.get_settings_all()),
            "set_settings" => self.set_settings_all(&params),
            "sync_external" => self.sync_external(),
            "registry" => Ok(self.registry_list()),
            "nets_get" => self.nets_get(&need("target")?),
            "nets_set" => self.nets_set(&need("target")?, params.get("prefs")),
            "layer_get" => self.layer_get(&params),
            "layer_set" => self.layer_set(&params),
            "layer_reset" => self.layer_reset(&params),
            "settings_for" => self.settings_for(&params),
            "settings_reset" => self.settings_reset(&params),
            "settings_export" => self.settings_export(&params),
            "settings_file_read" => self.settings_file_read(&params),
            "settings_import_preview" => self.settings_import_preview(&params),
            "settings_import_apply" => self.settings_import_apply(&params),
            // which setting turned commands off for this session: its server's own or the general one
            "commands_state" => {
                let server = self.hub.session_server_id(&need("session_id")?);
                let own = server.as_deref().is_some_and(|id| {
                    self.layer_get(&json!({"kind": "host", "id": id}))
                        .ok()
                        .and_then(|v| v["items"].as_array().cloned())
                        .is_some_and(|items| {
                            items
                                .iter()
                                .any(|i| i["key"] == "server_commands" && i["own"] == true)
                        })
                });
                Ok(json!({
                    "allowed": self.commands_allowed(server.as_deref()),
                    "own": own,
                    "server_id": server,
                }))
            }
            "ssh_info" => Ok(self.ssh_info()),
            "ssh_args_check" => {
                Ok(json!({ "error": engines::check_ssh_args(&p("value").unwrap_or_default()) }))
            }
            "engines_for" => Ok(self.engines_json(params.get("server_id").and_then(Value::as_str))),
            "shell_profiles" => Ok(self.shell_profiles()),
            "archive_create" => self.archive_create(&params),
            "build_target" => Ok(build_target()),
            "local_monitor_sample" => Ok(self.local_monitor_sample(&params)),
            "local_disk_space" => {
                let v = self.localspace.lock().expect("lock").sample();
                Ok(json!({ "disks": v }))
            }
            "disk_space" => self.hub.disk_space(&need("session_id")?),
            "disk_io" => self.hub.disk_io(&need("session_id")?),
            "disk_smart" => self.hub.disk_smart(&need("session_id")?, &need("disk")?),
            "local_disk_smart" => Ok(json!(crate::smart::local(&need("disk")?))),
            "local_disk_io" => Ok(crate::diskio::local().unwrap_or(Value::Null)),
            "dirsize_start" => self.dirsize_start(&params),
            "dirsize_poll" => {
                let id = params.get("id").and_then(Value::as_u64).unwrap_or(0);
                Ok(match self.dirsizes.poll(id) {
                    Some((folders, finished)) => {
                        json!({ "folders": folders, "finished": finished })
                    }
                    None => json!({ "folders": [], "finished": true }),
                })
            }
            "dirsize_cancel" => {
                let id = params.get("id").and_then(Value::as_u64).unwrap_or(0);
                self.dirsizes.cancel(id);
                Ok(json!({}))
            }
            "lfs_list" => self.lfs_list(&params),
            "lfs" => self.lfs(&params),
            "local_term_open" => self.local_term_open(&params),
            "scripts_list" => self.scripts_list(),
            "script_read" => self.script_read(&params),
            "script_write" => self.script_write(&params),
            "script_create" => self.script_create(&params),
            "script_delete" => self.script_delete(&need("id")?),
            "script_link_add" => self.script_link_add(&params),
            "script_link_move" => self.script_link_move(&params),
            "script_run" => self.script_run(&params),
            "folders_get" => self.folders_get(),
            "folder_save" => self.folder_save(&params),
            "folder_delete" => self.folder_delete(&need("id")?),
            "folder_move" => self.folder_move(&params),
            "folder_place" => self.folder_place(&params),
            "note_list" => self.note_list(),
            "note_get" => self.note_get(&need("id")?),
            "note_save" => self.note_save(&params),
            "note_delete" => self.note_delete(&need("id")?),
            "icon_import" => self.icon_import(&need("path")?),
            "icon_get" => self.icon_get(&need("name")?),
            "term_open" => self.term_open(&params),
            "term_read" => {
                let wait = params
                    .get("wait_ms")
                    .and_then(Value::as_u64)
                    .unwrap_or(200)
                    .min(5000);
                let reader = params.get("reader").and_then(Value::as_u64).unwrap_or(0);
                let r = self.hub.term_read(
                    &need("term_id")?,
                    reader,
                    std::time::Duration::from_millis(wait),
                )?;
                Ok(match r {
                    ReadResult::Data(d) => {
                        json!({ "data": Base64::encode_string(&d), "exit": null })
                    }
                    ReadResult::Timeout => json!({ "data": null, "exit": null }),
                    ReadResult::Exited(c) => json!({ "data": null, "exit": c }),
                })
            }
            "term_attach" => {
                let (reader, log) = self.hub.term_attach(&need("term_id")?)?;
                Ok(json!({ "reader": reader, "data": Base64::encode_string(&log) }))
            }
            // What the page has open, kept while the program runs: a page that is loaded again takes it over.
            "page_state_set" => {
                let state = params.get("state").cloned().unwrap_or(Value::Null);
                if state.to_string().len() > PAGE_STATE_MAX {
                    return Err(ApiError::new("invalid", "Invalid input data."));
                }
                *self.page_state.lock().expect("lock") = Some(state);
                Ok(json!({}))
            }
            "page_state_get" => {
                // the page that watched the questions is gone
                self.hub.cancel_all_attempts();
                let (sessions, terms) = self.hub.live();
                let terms: Vec<Value> = terms
                    .into_iter()
                    .map(|(id, session)| json!({ "id": id, "session": session }))
                    .collect();
                let state = self.page_state.lock().expect("lock").clone();
                Ok(json!({ "state": state, "sessions": sessions, "terms": terms }))
            }
            "close_all" => {
                *self.page_state.lock().expect("lock") = None;
                self.hub.close_all();
                Ok(json!({}))
            }
            "term_write" => {
                let data = Base64::decode_vec(&need("data_b64")?)
                    .map_err(|_| ApiError::new("invalid", "Invalid input data."))?;
                self.hub.term_write(&need("term_id")?, &data)?;
                Ok(json!({}))
            }
            "term_resize" => {
                let g = |k: &str| {
                    params
                        .get(k)
                        .and_then(Value::as_u64)
                        .unwrap_or(0)
                        .clamp(1, 1000) as u16
                };
                self.hub
                    .term_resize(&need("term_id")?, g("cols"), g("rows"))?;
                Ok(json!({}))
            }
            "term_close" => {
                self.hub.term_close(&need("term_id")?);
                Ok(json!({}))
            }
            "set_server_password" => {
                let (id, pw) = (need("id")?, need("password")?);
                self.hub.update_server_password(&id, &pw);
                self.with_vault(|v| {
                    if let Some(x) = v.data.servers.iter_mut().find(|x| x.id == id) {
                        x.password = pw.clone();
                        x.updated = now();
                    }
                    v.save().map(|_| json!({}))
                })
            }
            "poll_prompts" => Ok(self.hub.poll_prompts(&need("attempt")?)),
            "answer_prompt" => {
                let id = params
                    .get("id")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| ApiError::new("invalid", "Missing parameter id"))?;
                self.hub.answer_prompt(
                    id,
                    params.get("accept").and_then(Value::as_bool),
                    p("value"),
                )?;
                Ok(json!({}))
            }
            "cancel_connect" => {
                self.hub.cancel(&need("attempt")?);
                Ok(json!({}))
            }
            "replace_host_key" => {
                self.hub.replace_host_key(&need("attempt")?)?;
                Ok(json!({}))
            }
            "list_dir" => self.hub.list_dir(&need("session_id")?, p("path")),
            "fs" => self.hub.fs_op(&need("session_id")?, &need("op")?, &params),
            "term_context" => self
                .hub
                .term_context(&need("term_id")?, p("token").as_deref()),
            "term_context_cancel" => {
                self.hub.term_context_cancel(&need("token")?);
                Ok(json!({}))
            }
            m if m.starts_with("exchange_") => self.exchange_call(m, &params),
            m if m.starts_with("tasks_") => self.tasks_call(m, &params),
            m if m.starts_with("holders_") => self.holders_call(m, &params),
            "monitor_gpu_stop" => {
                self.hub.monitor_gpu_stop(&need("session_id")?);
                Ok(json!({}))
            }
            "monitor_sample" => {
                let info = params.get("info").and_then(Value::as_bool).unwrap_or(false);
                // the parts on screen (cpu, mem, load, uptime, net, disks); without the list: everything
                let want = params
                    .get("want")
                    .and_then(Value::as_array)
                    .map(|a| {
                        let names: Vec<&str> = a.iter().filter_map(Value::as_str).collect();
                        crate::monitor::Want::from_names(&names)
                    })
                    .unwrap_or_else(crate::monitor::Want::all);
                self.hub.monitor_sample(&need("session_id")?, info, want)
            }
            m if m.starts_with("transfer_") || m == "stage_clear" => self.transfer_call(m, &params),
            m if m.starts_with("edit_") => self.edit_call(m, &params),
            "disconnect" => {
                self.dirsizes.cancel_session(&need("session_id")?);
                self.hub.disconnect(&need("session_id")?);
                Ok(json!({}))
            }
            "delete_server" => {
                let id = need("id")?;
                self.with_vault(|v| {
                    v.data.servers.retain(|s| s.id != id);
                    v.save().map(|_| json!({}))
                })
                .inspect(|_| {
                    self.forget_layer(&crate::registry::Layer::Host(id.clone()));
                    let _ = self.nets_set(&format!("server:{id}"), None);
                })
            }
            _ => Err(ApiError::new(
                "unknown_method",
                format!("Unknown method: {method}"),
            )),
        }
    }

    /// Editor API (`edit_open`, `edit_save`).
    fn edit_call(&self, method: &str, p: &Value) -> Result<Value, ApiError> {
        use crate::sftp::edit::{Base, Eol};
        let s = |k: &str| p.get(k).and_then(Value::as_str).map(str::to_owned);
        let need = |k: &str| {
            s(k).ok_or_else(|| ApiError::new("invalid", format!("Missing parameter {k}")))
        };
        let flag = |k: &str| p.get(k).and_then(Value::as_bool).unwrap_or(false);
        let limit = u64::from(self.settings_snapshot().editor_limit_mb);
        match method {
            "edit_open" => self.hub.edit_open(
                &need("session_id")?,
                &need("path")?,
                limit,
                flag("new"),
                s("encoding").as_deref(),
            ),
            "edit_save" => {
                let eol = match s("eol").as_deref() {
                    Some("crlf") => Eol::Crlf,
                    _ => Eol::Lf,
                };
                let base = p.get("base").and_then(Base::from_json);
                self.hub.edit_save(
                    &need("session_id")?,
                    &need("path")?,
                    &need("text")?,
                    flag("bom"),
                    eol,
                    &s("encoding").unwrap_or_else(|| "UTF-8".into()),
                    base,
                    limit,
                    flag("force"),
                    flag("allow_foreign"),
                    flag("in_place"),
                )
            }
            _ => Err(ApiError::new(
                "unknown_method",
                format!("Unknown method: {method}"),
            )),
        }
    }
    /// Transfer queue API (`transfer_*`, `stage_clear`).
    fn transfer_call(&self, method: &str, p: &Value) -> Result<Value, ApiError> {
        use crate::sftp::xfer::Action;
        use crate::transfers::{Item, JobParams, Kind};
        let s = |k: &str| p.get(k).and_then(Value::as_str).map(str::to_owned);
        let need = |k: &str| {
            s(k).ok_or_else(|| ApiError::new("invalid", format!("Missing parameter {k}")))
        };
        let kind = |v: &str| match v {
            "upload" => Ok(Kind::Upload),
            "download" => Ok(Kind::Download),
            _ => Err(ApiError::new("invalid", "Unknown transfer kind.")),
        };
        match method {
            "transfer_plan" => {
                let paths: Vec<String> = p
                    .get("paths")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                self.hub
                    .transfer_plan(&need("session_id")?, &need("kind")?, &paths, &need("dest")?)
            }
            "transfer_start" => {
                // transfer options may be set for a folder or host (stage C)
                let st = self.effective_settings(
                    self.hub
                        .session_server_id(
                            p.get("session_id").and_then(Value::as_str).unwrap_or(""),
                        )
                        .as_deref(),
                );
                let kind = kind(&need("kind")?)?;
                let items = p
                    .get("items")
                    .and_then(Value::as_array)
                    .ok_or_else(|| ApiError::new("invalid", "Missing parameter items"))?
                    .iter()
                    .map(|i| {
                        let path = i
                            .get("path")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let action = match i.get("action").and_then(Value::as_str).unwrap_or("skip")
                        {
                            "replace" => Action::Replace,
                            "rename" => Action::Rename,
                            _ => Action::Skip,
                        };
                        Item { path, action }
                    })
                    .collect::<Vec<_>>();
                if items.is_empty() || items.iter().any(|i| i.path.is_empty()) {
                    return Err(ApiError::new("invalid", "Nothing to transfer."));
                }
                let stage = p.get("stage").and_then(Value::as_bool).unwrap_or(false);
                let (dest, max_bytes) = if stage {
                    let mut b = [0u8; 6];
                    getrandom::fill(&mut b).expect("rng");
                    let name: String = b.iter().map(|x| format!("{x:02x}")).collect();
                    let d = self.dirs.staging().join(name);
                    (
                        d.to_string_lossy().into_owned(),
                        Some(u64::from(st.drag_out_limit_mb) * 1024 * 1024),
                    )
                } else {
                    (need("dest")?, None)
                };
                let params = JobParams {
                    session_id: need("session_id")?,
                    kind,
                    items,
                    dest: dest.clone(),
                    keep_mtime: st.keep_mtime,
                    max_bytes,
                    risk: (
                        p.get("allow_foreign")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                        p.get("in_place").and_then(Value::as_bool).unwrap_or(false),
                    ),
                };
                let sid = params.session_id.clone();
                let id = self.hub.transfer_start(&sid, params)?;
                Ok(json!({ "id": id, "dest": dest }))
            }
            "transfer_list" => Ok(self.hub.transfers.list()),
            "transfer_cancel" => {
                self.hub.transfers.cancel(&need("id")?);
                Ok(json!({}))
            }
            "transfer_retry" => {
                let risk = match (
                    p.get("allow_foreign").and_then(Value::as_bool),
                    p.get("in_place").and_then(Value::as_bool),
                ) {
                    (None, None) => None,
                    (a, b) => Some((a.unwrap_or(false), b.unwrap_or(false))),
                };
                let mut params = self
                    .hub
                    .transfers
                    .retry_params(&need("id")?, risk)
                    .ok_or_else(|| ApiError::new("invalid", "This transfer cannot be retried."))?;
                // after a reconnect the transfer must go through the live session
                if let Some(s) = p.get("session_id").and_then(Value::as_str) {
                    params.session_id = s.to_string();
                }
                let sid = params.session_id.clone();
                let dest = params.dest.clone();
                let id = self.hub.transfer_start(&sid, params)?;
                Ok(json!({ "id": id, "dest": dest }))
            }
            "transfer_clear" => {
                self.hub.transfers.clear_finished();
                Ok(json!({}))
            }
            "stage_clear" => {
                // only ever inside <data>/staging
                let path = std::path::PathBuf::from(need("path")?);
                let root = self.dirs.staging();
                if path.starts_with(&root)
                    && path != root
                    && !path.components().any(|c| c.as_os_str() == "..")
                {
                    let _ = std::fs::remove_dir_all(&path);
                }
                Ok(json!({}))
            }
            _ => Err(ApiError::new(
                "unknown_method",
                format!("Unknown method: {method}"),
            )),
        }
    }
    /// `connect`: either `server_id` (saved server) or `host`/`port`/`username` (quick connect).
    /// Optional `password` overrides the saved one (and `save_password` stores it after a successful login);
    /// `test_only` closes the session right after a successful login ("check connection").
    fn connect(&self, params: &Value) -> Result<Value, ApiError> {
        let s = |k: &str| params.get(k).and_then(Value::as_str).map(str::to_owned);
        let flag = |k: &str| params.get(k).and_then(Value::as_bool).unwrap_or(false);
        let attempt =
            s("attempt").ok_or_else(|| ApiError::new("invalid", "Missing parameter attempt"))?;
        let server_id = s("server_id");
        let (name, host, port, user, saved, extra_args, saved_key, saved_key_pp, saved_key_data) =
            match &server_id {
                Some(id) => self
                    .with_vault(|v| {
                        Ok(v.data.servers.iter().find(|x| &x.id == id).map(|x| {
                            (
                                x.name.clone(),
                                x.host.clone(),
                                x.port,
                                x.username.clone(),
                                x.password.clone(),
                                x.ssh_extra_args.clone().unwrap_or_default(),
                                x.key_path.clone(),
                                x.key_passphrase.clone(),
                                x.key_data.clone(),
                            )
                        }))
                    })?
                    .ok_or_else(|| ApiError::new("not_found", "Server not found."))?,
                None => {
                    let host = s("host").unwrap_or_default();
                    let user = s("username").unwrap_or_default();
                    let port = params.get("port").and_then(Value::as_u64).unwrap_or(22) as u16;
                    (
                        format!("{user}@{host}"),
                        host,
                        port,
                        user,
                        String::new(),
                        String::new(),
                        None,
                        String::new(),
                        String::new(),
                    )
                }
            };
        // a key given with the request (quick connect, or testing a key before saving it) wins over the saved one;
        // a path and a pasted key never mix: whichever came with the request replaces the saved one
        let given_path = s("key_path").filter(|k| !k.trim().is_empty());
        let given_data = match s("key_data").filter(|k| !k.trim().is_empty()) {
            Some(d) => {
                Some(crate::keyfile::check_text(&d).map_err(|m| ApiError::new("key_error", m))?)
            }
            None => None,
        };
        let (key_path, key_data) = match (given_path, given_data) {
            (Some(p), _) => (Some(p), None),
            (None, Some(d)) => (None, Some(d)),
            (None, None) => (saved_key, Some(saved_key_data).filter(|d| !d.is_empty())),
        };
        let key_passphrase = s("key_passphrase").or(if saved_key_pp.is_empty() {
            None
        } else {
            Some(saved_key_pp)
        });
        validate_target(&host, &user, port)?;
        let override_pw = s("password");
        let password = override_pw
            .clone()
            .or(if saved.is_empty() { None } else { Some(saved) });
        // jump hosts (-J) that are servers of the vault: their own saved credentials
        let jump_creds: Vec<crate::hub::JumpCred> =
            match crate::terminal::args::jump_hops(&extra_args) {
                Ok(hops) if !hops.is_empty() => self
                    .with_vault(|v| {
                        Ok(v.data
                            .servers
                            .iter()
                            .filter(|x| {
                                hops.iter().any(|h| {
                                    h.host.eq_ignore_ascii_case(&x.host) && h.port == x.port
                                })
                            })
                            .map(|x| crate::hub::JumpCred {
                                host: x.host.clone(),
                                port: x.port,
                                username: x.username.clone(),
                                password: Some(x.password.clone()).filter(|p| !p.is_empty()),
                                key_path: x.key_path.clone().filter(|p| !p.is_empty()),
                                key_data: Some(x.key_data.clone()).filter(|d| !d.is_empty()),
                                key_passphrase: Some(x.key_passphrase.clone())
                                    .filter(|p| !p.is_empty()),
                            })
                            .collect())
                    })
                    .unwrap_or_default(),
                _ => Vec::new(),
            };
        let plan = self.plan_engines(server_id.as_deref(), &extra_args);
        self.ensure_args_valid(&plan)?;
        let (sftp_ssh, monitor_via) = self.component_ctx(&plan)?;
        let interactive = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ok = self.hub.connect(ConnectArgs {
            commands: self.commands_allowed(server_id.as_deref()),
            builtin_needed: plan.builtin_needed(),
            fallback: self.fallback_ctx(&plan),
            fallback_used: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            interactive: interactive.clone(),
            sftp_ssh,
            monitor_via,
            attempt,
            server_id: server_id.clone(),
            name: name.clone(),
            host: host.clone(),
            port,
            username: user.clone(),
            password,
            extra_args,
            key_path,
            key_passphrase,
            key_data,
            jump_creds,
        })?;
        let (session_id, home) = (ok.session_id.clone(), ok.home.clone());
        if flag("save_password") {
            if let (Some(id), Some(pw)) = (&server_id, &override_pw) {
                // The new password worked: remember it (best effort; connection stays usable on failure).
                let _ = self.with_vault(|v| {
                    if let Some(x) = v.data.servers.iter_mut().find(|x| &x.id == id) {
                        x.password = pw.clone();
                        x.updated = now();
                    }
                    v.save()
                });
            }
        }
        if let Some(id) = &server_id {
            // the answer to “does it ask for a code?” is learned from every login and forgotten when it stops
            self.note_asks_for_code(id, interactive.load(std::sync::atomic::Ordering::SeqCst));
        }
        if flag("test_only") {
            self.hub.disconnect(&session_id);
        }
        Ok(json!({
            "session_id": session_id, "home": home, "sftp_error": ok.sftp_error,
            "sftp_engine": ok.sftp_engine, "monitor_engine": ok.monitor_engine,
            "engine_notes": plan.notes,
            "name": name, "host": host, "port": port, "username": user,
        }))
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Option<Vault>>, ApiError> {
        self.vault
            .lock()
            .map_err(|_| ApiError::new("internal", "Internal error (mutex)."))
    }

    fn with_vault<T>(
        &self,
        f: impl FnOnce(&mut Vault) -> Result<T, VaultError>,
    ) -> Result<T, ApiError> {
        let mut g = self.lock()?;
        let v = g
            .as_mut()
            .ok_or_else(|| ApiError::new("locked", "The vault is locked."))?;
        f(v).map_err(ApiError::from)
    }
}

/// What this copy of the program is, so that the update check offers the file for it: the system, the processor of the
/// build and the kind of package ("zip", "deb", "tar.gz", "pkgbuild"; "" when it cannot be told).
fn build_target() -> Value {
    let exe = std::env::current_exe().unwrap_or_default();
    let package = if cfg!(target_os = "android") {
        "apk"
    } else if cfg!(windows) {
        "zip"
    } else if !exe.starts_with("/usr") {
        "tar.gz"
    } else if std::path::Path::new("/etc/debian_version").exists() {
        "deb"
    } else if std::path::Path::new("/etc/arch-release").exists() {
        "pkgbuild"
    } else {
        ""
    };
    json!({ "os": std::env::consts::OS, "arch": std::env::consts::ARCH, "package": package })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths;

    fn svc(name: &str) -> (Service, std::path::PathBuf) {
        let root =
            std::env::temp_dir().join(format!("d256shell-svc-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dirs = paths::prepare(root.clone()).unwrap();
        (
            Service::with_kdf(
                dirs,
                KdfParams {
                    m_cost_kib: 64,
                    t_cost: 1,
                    p_cost: 1,
                },
            ),
            root,
        )
    }

    #[test]
    fn network_arrangements_are_kept_per_target_and_survive_what_does_not_know_them() {
        let (s, root) = svc("nets");
        let prefs = json!({"show":{"docker0":true},"names":{"enp2s0":"LAN"},"grouping":"own"});
        assert!(s.call("nets_get", json!({"target":"local"})).unwrap()["prefs"].is_null());
        s.call("nets_set", json!({"target":"server:a","prefs":prefs}))
            .unwrap();
        s.call(
            "nets_set",
            json!({"target":"local","prefs":{"grouping":"none"}}),
        )
        .unwrap();
        // another setting of the same file leaves them alone
        s.call("set_settings", json!({"monitor_engine":"builtin"}))
            .unwrap();
        let get = |t: &str| s.call("nets_get", json!({"target":t})).unwrap()["prefs"].clone();
        assert_eq!(get("server:a"), prefs);
        let file = std::fs::read_to_string(root.join("settings.v2.json")).unwrap();
        assert!(file.contains("\"networks\""), "{file}");
        // too big or not an object: refused; "reset" removes the entry
        assert!(s
            .call("nets_set", json!({"target":"local","prefs":"x"}))
            .is_err());
        assert!(s
            .call(
                "nets_set",
                json!({"target":"local","prefs":{"names":{"a":"x".repeat(70_000)}}})
            )
            .is_err());
        s.call("nets_set", json!({"target":"server:a","prefs":null}))
            .unwrap();
        assert!(get("server:a").is_null());
        assert_eq!(get("local")["grouping"], "none");
    }

    fn state(s: &Service) -> String {
        s.call("status", json!({})).unwrap()["state"]
            .as_str()
            .unwrap()
            .to_string()
    }

    fn srv(name: &str) -> Value {
        json!({"name": name, "host": "example.org", "port": 22, "username": "root", "password": "pw1"})
    }

    #[test]
    fn two_copies_share_settings_and_vault() {
        let (a, root) = svc("twocopies");
        a.call("create_vault", json!({"master": "long-enough-pw"}))
            .unwrap();
        let kdf = KdfParams {
            m_cost_kib: 64,
            t_cost: 1,
            p_cost: 1,
        };
        let b = Service::with_kdf(paths::prepare(root.clone()).unwrap(), kdf);
        b.call("unlock", json!({"master": "long-enough-pw"}))
            .unwrap();
        // different servers saved by both copies: both survive
        a.call("save_server", srv("from-a")).unwrap();
        b.call("save_server", srv("from-b")).unwrap();
        let names = |s: &Service| -> Vec<String> {
            s.call("list_servers", json!({}))
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .map(|x| x["name"].as_str().unwrap().to_string())
                .collect()
        };
        a.call("sync_external", json!({})).unwrap();
        let mut na = names(&a);
        na.sort();
        assert_eq!(na, ["from-a", "from-b"]);
        // different settings keys: both kept
        a.call("set_settings", json!({"font_size": 17})).unwrap();
        b.call("set_settings", json!({"parallel_transfers": 3}))
            .unwrap();
        let r = a.call("sync_external", json!({})).unwrap();
        assert_eq!(r["settings"], json!(true));
        let sa = a.call("get_settings", json!({})).unwrap();
        assert_eq!(sa["font_size"], json!(17));
        assert_eq!(sa["parallel_transfers"], json!(3));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn full_flow() {
        let (s, root) = svc("flow");
        assert_eq!(state(&s), "no_vault");
        assert!(s.call("create_vault", json!({"master": "short"})).is_err());
        s.call("create_vault", json!({"master": "long-enough-pw"}))
            .unwrap();
        assert_eq!(state(&s), "unlocked");
        let id = s.call("save_server", srv("one")).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        let list = s.call("list_servers", json!({})).unwrap();
        assert_eq!(list[0]["name"], "one");
        assert!(
            list[0].get("password").is_none(),
            "password must not be listed"
        );
        assert_eq!(
            s.call("get_password", json!({"id": id})).unwrap(),
            json!("pw1")
        );

        // edit keeps the password when none is supplied
        let mut edit = srv("one-renamed");
        edit["id"] = json!(id);
        edit.as_object_mut().unwrap().remove("password");
        s.call("save_server", edit).unwrap();
        assert_eq!(
            s.call("get_password", json!({"id": id})).unwrap(),
            json!("pw1")
        );

        s.call("duplicate_server", json!({"id": id})).unwrap();
        assert_eq!(
            s.call("list_servers", json!({}))
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            2
        );

        s.call("lock", json!({})).unwrap();
        assert_eq!(state(&s), "locked");
        assert_eq!(
            s.call("list_servers", json!({})).unwrap_err().code,
            "locked"
        );
        assert_eq!(
            s.call("unlock", json!({"master": "wrong-password"}))
                .unwrap_err()
                .code,
            "auth_failed"
        );
        s.call("unlock", json!({"master": "long-enough-pw"}))
            .unwrap();
        s.call("delete_server", json!({"id": id})).unwrap();
        assert_eq!(
            s.call("list_servers", json!({}))
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            1
        );

        assert_eq!(
            s.call(
                "change_master",
                json!({"old": "bad-old-pass", "new": "new-long-pw1"})
            )
            .unwrap_err()
            .code,
            "auth_failed"
        );
        s.call(
            "change_master",
            json!({"old": "long-enough-pw", "new": "new-long-pw1"}),
        )
        .unwrap();
        s.call("lock", json!({})).unwrap();
        s.call("unlock", json!({"master": "new-long-pw1"})).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_option_injection_in_host_and_user() {
        let (s, root) = svc("inj");
        s.call("create_vault", json!({"master": "long-enough-pw"}))
            .unwrap();
        for (host, user) in [
            ("-oProxyCommand=x", "u"),
            ("a b", "u"),
            ("h", "-l"),
            ("h", "u v"),
            ("u@h", "u"),
            ("", "u"),
        ] {
            let mut v = srv("x");
            v["host"] = json!(host);
            v["username"] = json!(user);
            assert_eq!(
                s.call("save_server", v).unwrap_err().code,
                "invalid",
                "{host:?}/{user:?}"
            );
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn unknown_method_and_locked_access() {
        let (s, root) = svc("unk");
        assert_eq!(
            s.call("nope", json!({})).unwrap_err().code,
            "unknown_method"
        );
        assert_eq!(s.call("save_server", srv("a")).unwrap_err().code, "locked");
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn folders_nest_hold_any_item_and_survive_a_restart() {
        let (s, root) = svc("folders");
        s.call("create_vault", json!({"master": "long-enough-pw"}))
            .unwrap();
        let sid = s.call("save_server", srv("srv")).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        let songs = s.call("folder_save", json!({"name": "  Songs "})).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        let live = s
            .call("folder_save", json!({"name": "Live", "parent": songs}))
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            s.call("folder_save", json!({"name": "  "}))
                .unwrap_err()
                .code,
            "invalid"
        );
        // anything goes in: a server, a script, a note, a terminal profile
        let keys = [
            format!("server:{sid}"),
            "script:own:a.bat".into(),
            "note:n1".into(),
            "profile:pwsh".into(),
        ];
        s.call("folder_place", json!({"keys": keys, "folder": live}))
            .unwrap();
        assert_eq!(
            s.call(
                "folder_place",
                json!({"keys": ["nonsense"], "folder": live})
            )
            .unwrap_err()
            .code,
            "invalid"
        );
        let g = s.call("folders_get", json!({})).unwrap();
        assert_eq!(g["folders"].as_array().unwrap().len(), 2);
        assert_eq!(g["folders"][1]["parent"], json!(songs));
        assert_eq!(g["folders"][0]["name"], "Songs");
        assert_eq!(g["placement"]["script:own:a.bat"], json!(live));
        // a folder cannot go into itself or into its own child
        assert!(s
            .call("folder_move", json!({"id": songs, "parent": songs}))
            .is_err());
        assert!(s
            .call("folder_move", json!({"id": songs, "parent": live}))
            .is_err());
        // the vault is encrypted: a restart (lock, unlock) keeps the structure
        s.call("lock", json!({})).unwrap();
        s.call("unlock", json!({"master": "long-enough-pw"}))
            .unwrap();
        assert_eq!(
            s.call("folders_get", json!({})).unwrap()["placement"]
                .as_object()
                .unwrap()
                .len(),
            4
        );
        // deleting a folder lifts what is inside to the parent; the items themselves stay
        s.call("folder_delete", json!({"id": live})).unwrap();
        let g = s.call("folders_get", json!({})).unwrap();
        assert_eq!(g["folders"].as_array().unwrap().len(), 1);
        assert_eq!(g["placement"]["note:n1"], json!(songs));
        assert_eq!(
            s.call("list_servers", json!({}))
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            1
        );
        // taking an item out, and removing the top folder: nothing is left placed
        s.call("folder_place", json!({"keys": ["note:n1"], "folder": ""}))
            .unwrap();
        s.call("folder_delete", json!({"id": songs})).unwrap();
        let g = s.call("folders_get", json!({})).unwrap();
        assert!(
            g["folders"].as_array().unwrap().is_empty()
                && g["placement"].as_object().unwrap().is_empty(),
            "{g}"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn layers_folder_chain_host_and_forget() {
        let (s, root) = svc("layers");
        s.call("create_vault", json!({"master": "long-enough-pw"}))
            .unwrap();
        let prod = s
            .call("folder_save", json!({"name": "Production"}))
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let eu = s
            .call("folder_save", json!({"name": "EU", "parent": prod}))
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let a = s.call("save_server", srv("a")).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let b = s.call("save_server", srv("b")).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        s.call(
            "folder_place",
            json!({"keys": [format!("server:{a}")], "folder": eu}),
        )
        .unwrap();
        s.call(
            "set_settings",
            json!({"scheme": "dracula", "font_size": 15}),
        )
        .unwrap();
        // the folder sets the scheme, the host the font size
        s.call(
            "layer_set",
            json!({"kind":"folder","id":prod,"key":"scheme","value":"solarized-dark"}),
        )
        .unwrap();
        s.call(
            "layer_set",
            json!({"kind":"host","id":a,"key":"font_size","value":20}),
        )
        .unwrap();
        let fa = s.call("settings_for", json!({"server_id": a})).unwrap()["settings"].clone();
        assert_eq!(fa["scheme"], "solarized-dark");
        assert_eq!(fa["font_size"], 20);
        // another host outside the folder, and the global settings, are untouched
        let fb = s.call("settings_for", json!({"server_id": b})).unwrap()["settings"].clone();
        assert_eq!(
            (fb["scheme"].as_str(), fb["font_size"].as_i64()),
            (Some("dracula"), Some(15))
        );
        assert_eq!(
            s.call("get_settings", json!({})).unwrap()["scheme"],
            "dracula"
        );
        // the screen of the host: where each value comes from
        let l = s.call("layer_get", json!({"kind":"host","id":a})).unwrap();
        let item = |k: &str| {
            l["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["key"] == k)
                .unwrap()
                .clone()
        };
        assert_eq!(item("scheme")["source"]["name"], "Production");
        assert_eq!(item("scheme")["own"], false);
        assert_eq!(item("font_size")["own"], true);
        assert_eq!(item("font_size")["inherited"]["source"]["type"], "global");
        // nested folder: EU inherits from Production
        let le = s
            .call("layer_get", json!({"kind":"folder","id":eu}))
            .unwrap();
        let sch = le["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["key"] == "scheme")
            .unwrap()
            .clone();
        assert_eq!(sch["source"]["id"], json!(prod));
        // keys that are global-only are refused, wrong values too
        assert!(s
            .call(
                "layer_set",
                json!({"kind":"host","id":a,"key":"language","value":"ru"})
            )
            .is_err());
        assert!(s
            .call(
                "layer_set",
                json!({"kind":"host","id":a,"key":"font_size","value":9999})
            )
            .is_err());
        // reset one override: back to the inherited value
        s.call(
            "layer_reset",
            json!({"kind":"host","id":a,"key":"font_size"}),
        )
        .unwrap();
        assert_eq!(
            s.call("settings_for", json!({"server_id": a})).unwrap()["settings"]["font_size"],
            15
        );
        // the old version's file does not hold the overrides and keeps the global values
        let legacy = std::fs::read_to_string(root.join("settings.json")).unwrap();
        assert!(!legacy.contains("solarized-dark"), "{legacy}");
        let v2 = std::fs::read_to_string(root.join("settings.v2.json")).unwrap();
        assert!(v2.contains("solarized-dark"));
        // deleting the folder and the server removes their overrides
        s.call(
            "layer_set",
            json!({"kind":"host","id":a,"key":"font_size","value":18}),
        )
        .unwrap();
        s.call("delete_server", json!({"id": a})).unwrap();
        s.call("folder_delete", json!({"id": prod})).unwrap();
        let v2 = std::fs::read_to_string(root.join("settings.v2.json")).unwrap();
        assert!(
            !v2.contains("solarized-dark") && !v2.contains("\"font_size\": 18"),
            "{v2}"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn global_reset_export_and_import_preview() {
        let (s, root) = svc("exportimp");
        s.call("create_vault", json!({"master": "long-enough-pw"}))
            .unwrap();
        let f = s.call("folder_save", json!({"name": "Prod"})).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        s.call("set_settings", json!({"font_size": 17, "scrollback": 9000}))
            .unwrap();
        s.call(
            "layer_set",
            json!({"kind":"folder","id":f,"key":"cursor_style","value":"bar"}),
        )
        .unwrap();
        let doc = s.call("settings_export", json!({})).unwrap()["doc"].clone();
        assert_eq!(doc["global"]["font_size"], 17);
        assert_eq!(doc["folders"][&f]["cursor_style"], "bar");
        // reset one key to the default, then the whole section
        let r = s
            .call("settings_reset", json!({"key": "font_size"}))
            .unwrap();
        assert_ne!(r["font_size"], 17);
        let r = s
            .call("settings_reset", json!({"section": "Terminal"}))
            .unwrap();
        assert_ne!(r["scrollback"], 9000);
        // the preview shows what the file would change and changes nothing
        let p = s
            .call(
                "settings_import_preview",
                json!({"doc": doc, "mode": "merge"}),
            )
            .unwrap();
        let keys: Vec<_> = p["changes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["key"].as_str().unwrap().to_owned())
            .collect();
        assert!(
            keys.contains(&"font_size".to_owned()) && keys.contains(&"scrollback".to_owned()),
            "{keys:?}"
        );
        assert_ne!(s.call("get_settings", json!({})).unwrap()["font_size"], 17);
        // apply: global through settings.json, folder through the v2 file
        s.call("layer_reset", json!({"kind":"folder","id":f}))
            .unwrap();
        let a = s
            .call(
                "settings_import_apply",
                json!({"doc": doc, "mode": "merge"}),
            )
            .unwrap();
        assert!(a["applied"].as_u64().unwrap() >= 3);
        let g = s.call("get_settings", json!({})).unwrap();
        assert_eq!(
            (g["font_size"].as_i64(), g["scrollback"].as_i64()),
            (Some(17), Some(9000))
        );
        let l = s
            .call("layer_get", json!({"kind":"folder","id":f}))
            .unwrap();
        assert!(l["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["key"] == "cursor_style" && i["own"] == true));
        // something that is not a settings file is refused
        assert!(s
            .call("settings_import_preview", json!({"doc": {"x": 1}}))
            .is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn export_holds_only_settings_by_id_and_nothing_of_the_machine() {
        let (s, root) = svc("exportclean");
        s.call("create_vault", json!({"master": "long-enough-pw"}))
            .unwrap();
        let mut input = srv("secret-name");
        input["host"] = json!("db.internal.corp");
        input["username"] = json!("alice-admin");
        input["key_path"] = json!("C:\\Users\\alice\\.ssh\\id_ed25519");
        input["initial_dir"] = json!("/srv/private-dir");
        let id = s.call("save_server", input).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let f = s
            .call("folder_save", json!({"name": "Folder-Name-X"}))
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        s.call(
            "folder_place",
            json!({"keys": [format!("server:{id}")], "folder": f}),
        )
        .unwrap();
        s.call(
            "set_settings",
            json!({"ssh_path": "C:\\Tools\\ssh.exe", "startup_profile": "my-ps", "font_size": 17,
                   "shell_profiles": [{"id": "my-ps", "name": "My PS", "program": "C:\\x\\pwsh.exe", "args": []}],
                   "script_names": {"abc": "backup"}, "monitor_col_target": "server:1", "monitor_cols": {"server:1": ["cpu"]}}),
        )
        .unwrap();
        s.call(
            "layer_set",
            json!({"kind":"folder","id":f,"key":"scheme","value":"nord"}),
        )
        .unwrap();
        s.call(
            "layer_set",
            json!({"kind":"host","id":id,"key":"font_size","value":19}),
        )
        .unwrap();
        let doc = s.call("settings_export", json!({})).unwrap()["doc"].clone();
        let text = doc.to_string();
        for needle in [
            "db.internal.corp",
            "alice",
            "id_ed25519",
            "private-dir",
            "secret-name",
            "Folder-Name-X",
            "ssh.exe",
            "pwsh",
            "my-ps",
            "backup",
            "server:1",
            "pw1",
        ] {
            assert!(!text.contains(needle), "export leaks {needle}: {text}");
        }
        // the layout: format, version and the three layers; folders and servers are only ids
        let top: Vec<&str> = doc
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            top,
            ["folders", "format", "global", "hosts", "schema_version"]
        );
        assert_eq!(doc["folders"][&f]["scheme"], "nord");
        assert_eq!(doc["hosts"][&id]["font_size"], 19);
        assert_eq!(doc["global"]["font_size"], 17);
        // every exported key is a plain setting from the table (no machine keys)
        let machine = [
            "ssh_path",
            "startup_profile",
            "shell_profiles",
            "script_links",
            "script_names",
            "icons",
            "saved_tabs",
            "monitor_col_target",
            "monitor_cols",
        ];
        for layer in [&doc["global"], &doc["folders"][&f], &doc["hosts"][&id]] {
            for k in layer.as_object().unwrap().keys() {
                assert!(!machine.contains(&k.as_str()), "{k} is machine data");
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
