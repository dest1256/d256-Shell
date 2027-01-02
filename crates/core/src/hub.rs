//! Session hub: owns the tokio runtime, open sessions (SFTP + connection data for terminals),
//! terminals and pending user prompts.
//!
//! The UI talks to it through plain request/response calls (works for Tauri and devbridge alike):
//! `connect` blocks while the connection is being established; meanwhile the UI polls `poll_prompts`
//! for questions (unknown host key, password, verification code) and answers with `answer_prompt`.
use crate::known_hosts;
use crate::prompt::PromptKind;
use crate::remote_path;
use crate::service::ApiError;
use crate::sftp::conn::BoxFut;
use crate::sftp::{
    AuthPrompt, ConnectError, ConnectParams, HostKeyInfo, Interaction, SftpConnection,
};
use crate::terminal::args::{build_args, build_sftp_args, SshTarget};
use crate::terminal::askpass::{self, AskInfo, AskpassServer, SavedPasswordPolicy};
use crate::terminal::session::{ReadResult, TermOptions, TermSession};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{oneshot, Notify};
use zeroize::Zeroize;

const PROMPT_TIMEOUT: Duration = Duration::from_secs(300);
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

enum Answer {
    Accept(bool),
    Text(Option<String>),
}

struct Pending {
    id: u64,
    attempt: String,
    view: Value,
    tx: oneshot::Sender<Answer>,
}

#[derive(Default)]
struct Prompts {
    next: AtomicU64,
    list: Mutex<Vec<Pending>>,
}

impl Prompts {
    /// Register a question and wait for the answer (cancel on timeout).
    async fn ask(&self, attempt: &str, mut view: Value) -> Answer {
        let id = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        view["id"] = json!(id);
        let (tx, rx) = oneshot::channel();
        self.list.lock().expect("lock").push(Pending {
            id,
            attempt: attempt.to_string(),
            view,
            tx,
        });
        let a = tokio::time::timeout(PROMPT_TIMEOUT, rx).await;
        self.list.lock().expect("lock").retain(|p| p.id != id);
        match a {
            Ok(Ok(a)) => a,
            _ => Answer::Text(None),
        }
    }

    fn cancel_attempt(&self, attempt: &str) {
        let mut l = self.list.lock().expect("lock");
        let mut i = 0;
        while i < l.len() {
            if l[i].attempt == attempt {
                let p = l.remove(i);
                let _ = p.tx.send(Answer::Text(None));
            } else {
                i += 1;
            }
        }
    }
}

/// What a terminal needs to know about an open connection.
pub struct SessionInfo {
    pub server_id: Option<String>,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub extra_args: String,
    /// Private key file of this session (key login), and its saved passphrase.
    pub key_path: Option<String>,
    key_passphrase: Option<String>,
    /// The key itself when it is kept in the vault (the text of the key file).
    key_data: Option<String>,
    password: Mutex<Option<String>>,
}

impl SessionInfo {
    /// Does this session log in with a private key (a file or one kept in the vault)?
    pub fn has_key(&self) -> bool {
        self.key_path.is_some() || self.key_data.is_some()
    }
}

impl SessionInfo {
    fn password(&self) -> Option<String> {
        self.password.lock().expect("lock").clone()
    }
}

impl Drop for SessionInfo {
    fn drop(&mut self) {
        if let Some(p) = self.password.lock().expect("lock").as_mut() {
            p.zeroize();
        }
    }
}

/// A new connection: SFTP (if the server has it), why not, and the shell-capable link.
type Connected = (
    Option<Arc<SftpConnection>>,
    Option<String>,
    Option<crate::sftp::Link>,
);

/// What a system `ssh` process needs to carry SFTP (file panel or monitor).
#[derive(Clone)]
pub struct OpenSshCtx {
    pub program: PathBuf,
    pub known_hosts: PathBuf,
    pub askpass_exe: PathBuf,
    pub staging: PathBuf,
    /// ssh understands SSH_ASKPASS_REQUIRE (8.4+); older clients are refused for SFTP in this version.
    pub askpass_ok: bool,
    /// Folder for the control sockets of connection sharing (Unix); `None`: every process logs in by itself.
    pub multiplex: Option<PathBuf>,
    /// Part of the socket name, one per session: two sessions (two servers of the vault with different credentials
    /// for the same host) never ride on each other's login.
    pub mux_token: String,
    /// Arguments of the setting “arbitrary OpenSSH arguments”, added to every ssh process (validated like the
    /// per-server ones).
    pub global_extra: String,
}

impl OpenSshCtx {
    /// `extra` of the server and the general arguments together.
    fn extra_with_global(&self, extra: &str) -> String {
        format!("{} {}", self.global_extra.trim(), extra.trim())
            .trim()
            .to_owned()
    }

    /// Options common to all ssh processes of the program.
    fn apply(&self, args: &mut Vec<String>) {
        apply_multiplex(args, &self.multiplex, &self.mux_token);
    }
}

/// Connection sharing: the first ssh process of a server becomes the master that stays 10 seconds after the last
/// user, the others of the same user, host and port ride on it without a login of their own.
fn apply_multiplex(args: &mut Vec<String>, dir: &Option<PathBuf>, token: &str) {
    if let Some(dir) = dir {
        let path = format!("{}/{token}-%C", dir.to_string_lossy());
        crate::terminal::args::set_options(
            args,
            &[
                ("ControlPersist", "10"),
                ("ControlPath", &path),
                ("ControlMaster", "auto"),
            ],
        );
    }
}

/// How the monitor of a session gets its data: over the file connection (built-in) or a process of its own.
type MonitorVia = Option<Result<OpenSshCtx, String>>;

/// The monitor runs its own `ssh` that asks nothing; with a jump host that wants a password it cannot log in.
const MONITOR_HOP_PASSWORD: &str = "A jump host asks for a password, and Task Manager cannot ask for it: it starts its own ssh process without questions. Choose the built-in client for Task Manager (Settings → Security, or the “Settings” tab of the server).";

/// The processes that carry the files and the monitor of a new session (`None`: the built-in client).
pub type ComponentEngines = (Option<OpenSshCtx>, MonitorVia);

struct Session {
    monitor_via: MonitorVia,
    mon_slot: Arc<Mutex<Option<Arc<SftpConnection>>>>,
    sftp_engine: &'static str,
    sftp: Option<Arc<SftpConnection>>,
    /// The connection as a source of shells (the built-in terminal); present even when the server has no SFTP.
    link: Option<crate::sftp::Link>,
    sftp_error: Option<String>,
    info: Arc<SessionInfo>,
    /// May commands be run on the server (the setting, general or of this server).
    commands: bool,
}

pub struct ConnectArgs {
    pub commands: bool,
    pub attempt: String,
    pub server_id: Option<String>,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: Option<String>,
    pub extra_args: String,
    /// Private key file and its saved passphrase (key login).
    pub key_path: Option<String>,
    pub key_passphrase: Option<String>,
    /// The key kept in the vault (used instead of `key_path`).
    pub key_data: Option<String>,
    /// What the vault saved for the jump hosts of `extra_args` that are servers of its own (the hop is then logged in
    /// with ITS credentials).
    pub jump_creds: Vec<JumpCred>,
    /// `Some`: SFTP of the file panel runs through the system `ssh` (engine OpenSSH).
    pub sftp_ssh: Option<OpenSshCtx>,
    /// `Some(Ok)`: the monitor runs through a process of its own; `Some(Err)`: it was asked for but ssh is unusable.
    pub monitor_via: MonitorVia,
    /// A component needs the built-in client (terminal, files or monitor): only then a login with it is made at
    /// all. When every component runs through the system ssh, the session has no built-in connection.
    pub builtin_needed: bool,
    /// Automatic chose the built-in client for the files and the monitor, and nothing else needs it: when it cannot
    /// agree with the server, this system ssh (8.4+) carries both instead.
    pub fallback: Option<OpenSshCtx>,
    /// Set when that happened.
    pub fallback_used: Arc<std::sync::atomic::AtomicBool>,
    /// Set when the login asked the user for something that is not a password (a 2FA code…).
    pub interactive: Arc<std::sync::atomic::AtomicBool>,
}

/// The login data of a session as `ssh` needs it.
struct ProcTarget<'a> {
    host: &'a str,
    port: u16,
    username: &'a str,
    extra: &'a str,
    key_path: Option<&'a str>,
    key_data: Option<&'a str>,
    password: Option<String>,
    passphrase: Option<String>,
}

/// What ssh writes when it stops (stderr) → the error the user should see when ssh IS the login.
fn classify_ssh_failure(text: &str, saved_password: bool, has_key: bool) -> ConnectError {
    let l = text.to_lowercase();
    if l.contains("permission denied") && has_key && !saved_password {
        ConnectError::KeyRejected
    } else if l.contains("permission denied") {
        ConnectError::AuthFailed {
            saved_password_used: saved_password,
        }
    } else if l.contains("host key verification failed") {
        ConnectError::HostKeyRejected
    } else if l.contains("remote host identification has changed") {
        ConnectError::Protocol(text.to_owned())
    } else if [
        "could not resolve",
        "connection refused",
        "timed out",
        "no route",
        "network is unreachable",
        "connection reset",
    ]
    .iter()
    .any(|k| l.contains(k))
    {
        ConnectError::Network(text.to_owned())
    } else if l.contains("subsystem") || l.contains("sftp") {
        ConnectError::SftpUnavailable(text.to_owned())
    } else if text.trim().is_empty() {
        ConnectError::Protocol("ssh ended without a message.".into())
    } else {
        ConnectError::Protocol(text.to_owned())
    }
}

/// Key type and fingerprint out of ssh's “The authenticity of host … ECDSA key fingerprint is SHA256:…”.
fn parse_host_key_question(text: &str) -> (String, String) {
    let fp = text
        .split_whitespace()
        .find(|w| w.starts_with("SHA256:") || w.starts_with("MD5:"))
        .map(|w| w.trim_end_matches(['.', ',', ')', '?']).to_owned())
        .unwrap_or_default();
    let kt = text
        .split_whitespace()
        .zip(text.split_whitespace().skip(1))
        .find(|(_, b)| b.eq_ignore_ascii_case("key"))
        .map(|(a, _)| a.to_lowercase())
        .unwrap_or_default();
    (kt, fp)
}

/// The host a “The authenticity of host 'name (ip)' can't be established.” question is about.
fn host_of_key_question(text: &str) -> Option<String> {
    let r = text.split_once("authenticity of host '")?.1;
    let name = r.split(['\'', ' ']).next()?;
    (!name.is_empty()).then(|| name.to_owned())
}

fn engine_name(openssh: bool) -> &'static str {
    if openssh {
        "openssh"
    } else {
        "builtin"
    }
}

/// Saved credentials of a server that is also used as a jump host.
#[derive(Clone)]
pub struct JumpCred {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: Option<String>,
    pub key_path: Option<String>,
    pub key_data: Option<String>,
    pub key_passphrase: Option<String>,
}

pub struct ConnectOk {
    pub sftp_engine: &'static str,
    pub monitor_engine: &'static str,
    pub session_id: String,
    pub home: Option<String>,
    pub sftp_error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordMode {
    Askpass,
    Expect,
    Off,
}

impl PasswordMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Askpass => "askpass",
            Self::Expect => "expect",
            Self::Off => "off",
        }
    }
}

/// Which client runs a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    /// The system `ssh` in a PTY.
    OpenSsh,
    /// The built-in client (russh): a shell channel on the connection that is already open.
    Builtin,
}

impl Engine {
    pub fn name(self) -> &'static str {
        match self {
            Engine::OpenSsh => "openssh",
            Engine::Builtin => "builtin",
        }
    }
}

pub struct TermContext {
    pub engine: Engine,
    pub ssh_program: PathBuf,
    pub mode: PasswordMode,
    pub known_hosts: PathBuf,
    /// Executable started by ssh as SSH_ASKPASS (this program in helper mode).
    pub askpass_exe: PathBuf,
    /// The staging folder of the program: a key kept in the vault gets its private copy there while the terminal is open.
    pub staging: PathBuf,
    /// The general ssh arguments (setting “Arbitrary OpenSSH arguments”).
    pub global_extra: String,
}

/// Removes the folder with a staged copy of a key unless it was handed over to the terminal entry.
struct KeyDirGuard(Option<PathBuf>);

impl Drop for KeyDirGuard {
    fn drop(&mut self) {
        if let Some(d) = self.0.take() {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}

/// What runs a terminal: the system `ssh` in a PTY, a shell channel of the built-in client, or a local program.
enum Backend {
    Pty(Arc<TermSession>),
    Builtin(Arc<crate::terminal::builtin::BuiltinTerm>),
}

impl Backend {
    fn read(&self, t: Duration) -> ReadResult {
        match self {
            Backend::Pty(s) => s.read(t),
            Backend::Builtin(s) => s.read(t),
        }
    }
    fn write(&self, d: &[u8]) -> std::io::Result<()> {
        match self {
            Backend::Pty(s) => s.write(d),
            Backend::Builtin(s) => s.write(d),
        }
    }
    fn resize(&self, c: u16, r: u16) -> Result<(), String> {
        match self {
            Backend::Pty(s) => s.resize(c, r),
            Backend::Builtin(s) => s.resize(c, r),
        }
    }
    fn close(&self) {
        match self {
            Backend::Pty(s) => s.close(),
            Backend::Builtin(s) => s.close(),
        }
    }
    fn pid(&self) -> Option<u32> {
        match self {
            Backend::Pty(s) => s.pid(),
            Backend::Builtin(_) => None,
        }
    }
}

/// How much of a terminal's output is kept for a page that was loaded again.
const REPLAY_BYTES: usize = 256 * 1024;

/// The last output of a terminal, in memory only, and which reader of it is the current one. The page of the program can
/// be loaded again while its terminals run (Android replaces the window; the renderer of the web view dies): the new
/// page shows what was there and reads on, and the reader of the old page ends.
#[derive(Default)]
struct Replay {
    reader: AtomicU64,
    log: Mutex<std::collections::VecDeque<u8>>,
}

impl Drop for Replay {
    fn drop(&mut self) {
        // a server can print anything, secrets among it
        if let Ok(log) = self.log.get_mut() {
            log.make_contiguous().zeroize();
        }
    }
}

struct TermEntry {
    replay: Replay,
    session: Backend,
    ssh_session: String,
    _askpass: Option<AskpassServer>,
    /// A folder with a decrypted copy of a script: removed when the terminal closes.
    cleanup: Option<PathBuf>,
    /// When the terminal was opened: a shell that is not on the server yet is still being logged in.
    started: std::time::Instant,
}

pub struct Hub {
    rt: tokio::runtime::Runtime,
    known_hosts: PathBuf,
    prompts: Arc<Prompts>,
    attempts: Mutex<HashMap<String, Arc<Notify>>>,
    /// Host key info of the last "key changed" refusal per attempt (for the explicit replace action).
    changed: Mutex<HashMap<String, HostKeyInfo>>,
    /// Tokens of context lookups that were given up (the copy was closed): see `term_context`.
    ctx_cancelled: Mutex<std::collections::HashSet<String>>,
    sessions: Mutex<HashMap<String, Session>>,
    terms: Mutex<HashMap<String, Arc<TermEntry>>>,
    pub transfers: Arc<crate::transfers::Transfers>,
}

/// Holders at or under the shell of a terminal belong to its tab.
fn mark_tab(found: &mut crate::holders::Found, term: &str, shell: u32) {
    let mine: Vec<u32> = found
        .holders
        .iter()
        .map(|h| h.pid)
        .filter(|&pid| found.under(pid, shell))
        .collect();
    for h in &mut found.holders {
        if mine.contains(&h.pid) {
            h.own = "tab";
            h.term = Some(term.to_string());
        }
    }
}

fn new_id() -> String {
    let mut b = [0u8; 8];
    getrandom::fill(&mut b).expect("rng");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn api_err(code: &'static str, message: impl Into<String>) -> ApiError {
    ApiError {
        code,
        message: message.into(),
        details: None,
    }
}

impl Hub {
    pub fn new(known_hosts: PathBuf) -> Hub {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio runtime");
        let handle = rt.handle().clone();
        Hub {
            rt,
            known_hosts,
            prompts: Arc::new(Prompts::default()),
            attempts: Mutex::new(HashMap::new()),
            changed: Mutex::new(HashMap::new()),
            ctx_cancelled: Mutex::new(Default::default()),
            sessions: Mutex::new(HashMap::new()),
            terms: Mutex::new(HashMap::new()),
            transfers: Arc::new(crate::transfers::Transfers::new(handle)),
        }
    }

    fn interaction(
        &self,
        attempt: &str,
        interactive: Arc<std::sync::atomic::AtomicBool>,
    ) -> Arc<Interaction> {
        let (p1, a1) = (self.prompts.clone(), attempt.to_string());
        let (p2, a2) = (self.prompts.clone(), attempt.to_string());
        Arc::new(Interaction {
            confirm_host_key: Box::new(move |info| -> BoxFut<bool> {
                let (p, a) = (p1.clone(), a1.clone());
                Box::pin(async move {
                    let view = json!({
                        "kind": "host_key", "host": info.host, "port": info.port,
                        "key_type": info.key_type, "fingerprint": info.fingerprint,
                    });
                    matches!(p.ask(&a, view).await, Answer::Accept(true))
                })
            }),
            prompt: Box::new(move |pr: AuthPrompt| -> BoxFut<Option<String>> {
                let (p, a) = (p2.clone(), a2.clone());
                let flag = interactive.clone();
                Box::pin(async move {
                    if pr.kind == PromptKind::Other {
                        flag.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                    let view = json!({
                        "kind": "input", "text": pr.text, "echo": pr.echo,
                        "is_password": matches!(pr.kind, PromptKind::Password | PromptKind::Passphrase),
                        "saved_password_rejected": pr.saved_password_rejected,
                    });
                    match p.ask(&a, view).await {
                        Answer::Text(t) => t,
                        Answer::Accept(_) => None,
                    }
                })
            }),
        })
    }

    /// A live connection of the same saved server with the same login: a second tab shares it instead of logging in
    /// again (no second password, key or 2FA code, no second SFTP session to the server).
    fn shared_connection(
        &self,
        a: &ConnectArgs,
    ) -> Option<(Arc<SftpConnection>, Option<crate::sftp::Link>)> {
        let id = a.server_id.as_deref()?;
        let password = a.password.clone().filter(|p| !p.is_empty());
        self.sessions
            .lock()
            .expect("lock")
            .values()
            .find(|s| {
                s.info.server_id.as_deref() == Some(id)
                    && s.info.host == a.host
                    && s.info.port == a.port
                    && s.info.username == a.username
                    && s.info.extra_args == a.extra_args
                    && s.info.key_path == a.key_path
                    && s.info.key_data == a.key_data
                    && s.info.password() == password
                    && s.sftp_engine == engine_name(a.sftp_ssh.is_some())
                    && s.sftp.as_ref().is_some_and(|c| !c.is_closed())
            })
            .and_then(|s| s.sftp.clone().map(|c| (c, s.link.clone())))
    }

    pub fn connect(&self, a: ConnectArgs) -> Result<ConnectOk, ApiError> {
        let (sftp, sftp_error, link) = match self.shared_connection(&a) {
            Some((conn, link)) => (Some(conn), None, link),
            None => self.connect_new(&a)?,
        };
        self.register_session(a, sftp, sftp_error, link)
    }

    fn connect_new(&self, a: &ConnectArgs) -> Result<Connected, ApiError> {
        let notify = Arc::new(Notify::new());
        self.attempts
            .lock()
            .expect("lock")
            .insert(a.attempt.clone(), notify.clone());
        let target_key = match (&a.key_data, &a.key_path) {
            (Some(d), _) => Some(crate::sftp::KeyAuth {
                path: String::new(),
                passphrase: a.key_passphrase.clone().filter(|p| !p.is_empty()),
                data: Some(d.clone()),
            }),
            (None, Some(path)) => Some(crate::sftp::KeyAuth {
                path: path.clone(),
                passphrase: a.key_passphrase.clone().filter(|p| !p.is_empty()),
                data: None,
            }),
            _ => None,
        };
        let jumps = crate::terminal::args::jump_hops(&a.extra_args)
            .map_err(|e| api_err("invalid", &e.0))?
            .into_iter()
            .map(|j| {
                // a hop that is a server of the vault is logged in with its own credentials; any other hop with the
                // key of the target (then it asks the user for a password): never with the target's password
                let own = a.jump_creds.iter().find(|c| {
                    c.host.eq_ignore_ascii_case(&j.host)
                        && c.port == j.port
                        && j.user.as_ref().is_none_or(|u| *u == c.username)
                });
                match own {
                    Some(c) => crate::sftp::JumpHop {
                        username: c.username.clone(),
                        host: j.host,
                        port: j.port,
                        password: c.password.clone().filter(|p| !p.is_empty()),
                        key: match (&c.key_data, &c.key_path) {
                            (Some(d), _) => Some(crate::sftp::KeyAuth {
                                path: String::new(),
                                passphrase: c.key_passphrase.clone().filter(|p| !p.is_empty()),
                                data: Some(d.clone()),
                            }),
                            (None, Some(path)) => Some(crate::sftp::KeyAuth {
                                path: path.clone(),
                                passphrase: c.key_passphrase.clone().filter(|p| !p.is_empty()),
                                data: None,
                            }),
                            _ => None,
                        },
                    },
                    None => crate::sftp::JumpHop {
                        username: j.user.unwrap_or_else(|| default_user(&a.username)),
                        host: j.host,
                        port: j.port,
                        password: None,
                        key: target_key.clone(),
                    },
                }
            })
            .collect();
        let params = ConnectParams {
            key_optional: false,
            jumps,
            host: a.host.clone(),
            port: a.port,
            username: a.username.clone(),
            password: a.password.clone(),
            known_hosts: self.known_hosts.clone(),
            connect_timeout: CONNECT_TIMEOUT,
            key: match (&a.key_data, &a.key_path) {
                (Some(d), _) => Some(crate::sftp::KeyAuth {
                    path: String::new(),
                    passphrase: a.key_passphrase.clone().filter(|p| !p.is_empty()),
                    data: Some(d.clone()),
                }),
                (None, Some(path)) => Some(crate::sftp::KeyAuth {
                    path: path.clone(),
                    passphrase: a.key_passphrase.clone().filter(|p| !p.is_empty()),
                    data: None,
                }),
                _ => None,
            },
        };
        let interaction = self.interaction(&a.attempt, a.interactive.clone());
        let res = self.rt.block_on(async {
            tokio::select! {
                r = self.login_and_sftp(params, interaction, a) => Some(r),
                _ = notify.notified() => None,
            }
        });
        self.attempts.lock().expect("lock").remove(&a.attempt);
        self.prompts.cancel_attempt(&a.attempt);

        Ok(match res {
            None => return Err(api_err("cancelled", "Connection cancelled.")),
            Some(Ok((link, Ok(conn)))) => (Some(Arc::new(conn)), None, link),
            // Logged in, but no SFTP: the terminal can still work.
            Some(Ok((link, Err(ConnectError::SftpUnavailable(m))))) => (None, Some(m), link),
            Some(Ok((_, Err(e)))) => return Err(self.map_connect_error(&a.attempt, e)),
            Some(Err(e)) => return Err(self.map_connect_error(&a.attempt, e)),
        })
    }

    /// The login (always the built-in client: host key, dialogs, the link of the built-in terminal) and, when the
    /// engine is OpenSSH, the `ssh -s sftp` process for the file panel.
    async fn login_and_sftp(
        &self,
        params: ConnectParams,
        interaction: Arc<Interaction>,
        a: &ConnectArgs,
    ) -> Result<
        (
            Option<crate::sftp::Link>,
            Result<SftpConnection, ConnectError>,
        ),
        ConnectError,
    > {
        let Some(ctx) = &a.sftp_ssh else {
            let tried = if std::env::var_os("D256_TEST_FAIL_BUILTIN").is_some() {
                Err(ConnectError::Protocol(
                    "no matching key exchange method (test)".into(),
                ))
            } else {
                SftpConnection::connect_link(params, interaction).await
            };
            return match (tried, &a.fallback) {
                (Ok((l, r)), _) => Ok((Some(l), r)),
                // The built-in client could not agree with this server (algorithms, protocol): the system OpenSSH
                // (8.4+, found) takes over the files and the monitor. A wrong password or key is not that.
                (Err(ConnectError::Protocol(m)), Some(fb)) => {
                    match self.ssh_login(a, fb, true).await {
                        Ok(c) => {
                            a.fallback_used
                                .store(true, std::sync::atomic::Ordering::SeqCst);
                            Ok((None, Ok(c)))
                        }
                        // the reason that mattered is the first one
                        Err(_) => Err(ConnectError::Protocol(m)),
                    }
                }
                (Err(e), _) => Err(e),
            };
        };
        let mut ask_host_key = false;
        let link = if a.builtin_needed {
            let (l, _) = SftpConnection::connect_link_with(params, interaction, false).await?;
            Some(l)
        } else {
            // No built-in login at all: only the host key is checked with the built-in client (the dialog and our
            // known_hosts); when it cannot, the system ssh asks the same question itself.
            let skip = std::env::var_os("D256_TEST_SKIP_PREFLIGHT").is_some();
            ask_host_key =
                skip || !SftpConnection::preflight_host_key(&params, &interaction).await?;
            None
        };
        let sftp = if link.is_none() {
            // Without a built-in login the process IS the login: what it reports is a connection error.
            self.ssh_login(a, ctx, ask_host_key).await
        } else {
            self.open_ssh_sftp(
                Self::target(a),
                ctx,
                &a.attempt,
                Some(&a.interactive),
                ask_host_key,
            )
            .await
        };
        match (link, sftp) {
            (None, Err(e)) if !matches!(e, ConnectError::SftpUnavailable(_)) => Err(e),
            (l, r) => Ok((l, r)),
        }
    }

    fn target(a: &ConnectArgs) -> ProcTarget<'_> {
        ProcTarget {
            host: &a.host,
            port: a.port,
            username: &a.username,
            extra: &a.extra_args,
            key_path: a.key_path.as_deref(),
            key_data: a.key_data.as_deref(),
            password: a.password.clone().filter(|p| !p.is_empty()),
            passphrase: a.key_passphrase.clone().filter(|p| !p.is_empty()),
        }
    }

    /// The login of a new session done by the system ssh alone (the file process): its failures are connection errors.
    async fn ssh_login(
        &self,
        a: &ConnectArgs,
        ctx: &OpenSshCtx,
        ask_host_key: bool,
    ) -> Result<SftpConnection, ConnectError> {
        match self
            .open_ssh_sftp(
                Self::target(a),
                ctx,
                &a.attempt,
                Some(&a.interactive),
                ask_host_key,
            )
            .await
        {
            Err(ConnectError::SftpUnavailable(m)) => Err(classify_ssh_failure(
                &m,
                a.password.is_some(),
                a.key_path.is_some() || a.key_data.is_some(),
            )),
            r => r,
        }
    }

    /// `ssh -s … host sftp` as a connection. `ask`: questions (2FA, a wrong password) may be put to the user under
    /// the `prompt_key`; without it only the saved secrets are used and anything else ends the process.
    async fn open_ssh_sftp(
        &self,
        t: ProcTarget<'_>,
        ctx: &OpenSshCtx,
        prompt_key: &str,
        ask: Option<&Arc<std::sync::atomic::AtomicBool>>,
        ask_host_key: bool,
    ) -> Result<SftpConnection, ConnectError> {
        let un = |m: String| ConnectError::SftpUnavailable(m);
        if !ctx.askpass_ok {
            return Err(un("This OpenSSH is older than 8.4: it cannot take the password from the program. Use the built-in client for files and monitoring (Settings → Security).".into()));
        }
        let id = new_id();
        let mut key_dir = KeyDirGuard(None);
        let extra = ctx.extra_with_global(t.extra);
        // with jump hosts the key copy and the generated file go where a plain path is possible
        let staging = if crate::terminal::args::jump_hops(&extra).is_ok_and(|h| !h.is_empty()) {
            crate::keyfile::safe_base(&ctx.staging).map_err(un)?
        } else {
            ctx.staging.clone()
        };
        let identity = match (t.key_data, t.key_path) {
            (Some(d), _) if !d.is_empty() => {
                let f = crate::keyfile::stage(&staging, d, &id)
                    .map_err(|e| un(format!("Could not prepare the key: {e}")))?;
                key_dir.0 = f.parent().map(PathBuf::from);
                Some(f)
            }
            (_, Some(p)) => Some(crate::keyfile::check(p).map_err(un)?),
            _ => None,
        };
        let mut args = build_sftp_args(
            &SshTarget {
                host: t.host,
                port: t.port,
                username: t.username,
                extra: &extra,
                identity: identity.as_deref(),
            },
            &ctx.known_hosts,
        )
        .map_err(|e| un(e.0))?;
        ctx.apply(&mut args);
        if ask_host_key {
            crate::terminal::args::set_options(&mut args, &[("StrictHostKeyChecking", "ask")]);
        }
        // jump hosts: a generated ssh_config with our known_hosts and policy for every hop (next to the staged key)
        let hop_list = {
            let hops = crate::terminal::args::jump_hops(&extra).map_err(|e| un(e.0))?;
            if !hops.is_empty() {
                if key_dir.0.is_none() {
                    let d = crate::keyfile::stage_dir(&staging, &id)
                        .map_err(|e| un(format!("Could not prepare the jump host file: {e}")))?;
                    key_dir.0 = Some(d);
                }
                crate::terminal::jumpconf::apply(
                    &mut args,
                    &extra,
                    &crate::terminal::jumpconf::HopStyle {
                        known_hosts: &ctx.known_hosts,
                        identity: identity.as_deref(),
                        ask_host_key,
                        default_user: t.username,
                    },
                    key_dir.0.as_deref().expect("dir"),
                )
                .map_err(|e| un(e.0))?;
            }
            hops.into_iter()
                .map(|h| (h.host, h.port))
                .collect::<Vec<_>>()
        };
        let killer = crate::sftp::proc::Killer::new();
        let k = killer.clone();
        let on_refuse: askpass::OnRefuse = Arc::new(move || k.kill());
        let mut handler = self.askpass_handler(
            prompt_key,
            t.password,
            t.passphrase,
            ask.is_some(),
            ask.cloned(),
            (t.host.to_owned(), t.port),
            hop_list.clone(),
            ask.is_some().then(|| {
                (
                    killer.rejected_flag(),
                    killer.key_refused_flag(),
                    identity.is_some(),
                )
            }),
        );
        // the process that asks nothing (the monitor): remember that it was a jump host that wanted a password
        let hop_asked = Arc::new(std::sync::atomic::AtomicBool::new(false));
        if ask.is_none() && !hop_list.is_empty() {
            let (inner, asked, target) = (handler, hop_asked.clone(), t.host.to_owned());
            handler = Arc::new(move |prompt: &str| -> Option<String> {
                if askpass::asks_for_hop_password(prompt, &target) {
                    asked.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                inner(prompt)
            });
        }
        let server = AskpassServer::start(handler, Some(on_refuse))
            .map_err(|e| un(format!("Could not start askpass: {e}")))?;
        let mut env = askpass::askpass_env(&ctx.askpass_exe);
        env.extend([
            ("SSH_ASKPASS_REQUIRE".to_string(), "force".to_string()),
            (askpass::ENV_FLAG.into(), "1".into()),
            (askpass::ENV_ADDR.into(), server.addr.to_string()),
            (askpass::ENV_TOKEN.into(), server.token.clone()),
        ]);
        if !hop_list.is_empty() {
            env.push((askpass::ENV_END_PARENT.into(), "1".into()));
        }
        // commands can be run only over a shared login: nothing else starts another one
        let shared = ctx
            .multiplex
            .is_some()
            .then(|| crate::sftp::proc::Shared::from_sftp(&ctx.program, &args))
            .flatten();
        let (stream, mut guard) = crate::sftp::proc::spawn(
            self.rt.handle(),
            crate::sftp::proc::ProcSpec {
                program: ctx.program.clone(),
                args,
                env,
            },
            &killer,
        )
        .map_err(un)?;
        guard.attach(Some(server), key_dir.0.take());
        match SftpConnection::from_process(stream, guard, t.username).await {
            Err(_) if hop_asked.load(std::sync::atomic::Ordering::SeqCst) => {
                Err(un(MONITOR_HOP_PASSWORD.into()))
            }
            Err(_) if killer.key_refused() => Err(ConnectError::KeyRejected),
            Err(_) if killer.saved_password_rejected() => Err(ConnectError::AuthFailed {
                saved_password_used: true,
            }),
            Err(_) if killer.was_killed() => Err(ConnectError::AuthCancelled),
            r => r.map(|mut c| {
                c.shared = shared;
                c
            }),
        }
    }

    fn register_session(
        &self,
        a: ConnectArgs,
        sftp: Option<Arc<SftpConnection>>,
        sftp_error: Option<String>,
        link: Option<crate::sftp::Link>,
    ) -> Result<ConnectOk, ApiError> {
        let home = sftp.as_ref().map(|c| c.home.clone());
        let fell_back = a.fallback_used.load(std::sync::atomic::Ordering::SeqCst);
        let sftp_engine = engine_name(a.sftp_ssh.is_some() || fell_back);
        let monitor_via = if fell_back {
            a.fallback.clone().map(Ok)
        } else {
            a.monitor_via.clone()
        };
        let monitor_ssh = monitor_via.is_some();
        let id = new_id();
        if let Some(c) = &sftp {
            // before anything can ask it; a shared connection follows the newest answer
            self.rt.block_on(c.set_commands(a.commands));
        }
        let commands = a.commands;
        let info = Arc::new(SessionInfo {
            server_id: a.server_id,
            name: a.name,
            host: a.host,
            port: a.port,
            username: a.username,
            extra_args: a.extra_args,
            password: Mutex::new(a.password.filter(|p| !p.is_empty())),
            key_path: a.key_path,
            key_passphrase: a.key_passphrase.filter(|p| !p.is_empty()),
            key_data: a.key_data.filter(|d| !d.is_empty()),
        });
        // Leftover temporary files of an earlier, dead session of the same server are cleaned by this one.
        if let Some(new_conn) = &sftp {
            for s in self.sessions.lock().expect("lock").values() {
                if s.info.host == info.host
                    && s.info.port == info.port
                    && s.info.username == info.username
                {
                    if let Some(old) = &s.sftp {
                        let stale: Vec<String> =
                            std::mem::take(&mut *old.stale.lock().expect("lock"));
                        new_conn.stale.lock().expect("lock").extend(stale);
                    }
                }
            }
        }
        self.sessions.lock().expect("lock").insert(
            id.clone(),
            Session {
                monitor_via,
                mon_slot: Arc::new(Mutex::new(None)),
                sftp_engine,
                sftp,
                link,
                sftp_error: sftp_error.clone(),
                info,
                commands,
            },
        );
        Ok(ConnectOk {
            sftp_engine,
            monitor_engine: if monitor_ssh { "openssh" } else { "builtin" },
            session_id: id,
            home,
            sftp_error,
        })
    }

    fn map_connect_error(&self, attempt: &str, e: ConnectError) -> ApiError {
        let details = match &e {
            ConnectError::HostKeyChanged(i) | ConnectError::HostKeyRevoked(i) => {
                self.changed
                    .lock()
                    .expect("lock")
                    .insert(attempt.to_string(), (**i).clone());
                Some(json!({
                    "host": i.host, "port": i.port, "key_type": i.key_type,
                    "fingerprint": i.fingerprint, "known_types": i.known_types,
                }))
            }
            ConnectError::AuthFailed {
                saved_password_used,
            } => Some(json!({ "saved_password_used": saved_password_used })),
            _ => None,
        };
        ApiError {
            code: e.code(),
            message: e.to_string(),
            details,
        }
    }

    pub fn poll_prompts(&self, attempt: &str) -> Value {
        let l = self.prompts.list.lock().expect("lock");
        json!(l
            .iter()
            .filter(|p| p.attempt == attempt)
            .map(|p| p.view.clone())
            .collect::<Vec<_>>())
    }

    pub fn answer_prompt(
        &self,
        id: u64,
        accept: Option<bool>,
        value: Option<String>,
    ) -> Result<(), ApiError> {
        let mut l = self.prompts.list.lock().expect("lock");
        let Some(pos) = l.iter().position(|p| p.id == id) else {
            return Err(api_err("no_prompt", "The request is already closed."));
        };
        let p = l.remove(pos);
        let ans = match accept {
            Some(a) => Answer::Accept(a),
            None => Answer::Text(value),
        };
        let _ = p.tx.send(ans);
        Ok(())
    }

    pub fn cancel(&self, attempt: &str) {
        if let Some(n) = self.attempts.lock().expect("lock").get(attempt) {
            n.notify_one();
        }
        self.prompts.cancel_attempt(attempt);
    }

    /// Explicit replacement of a changed host key (UI asks for confirmation twice before calling this).
    pub fn replace_host_key(&self, attempt: &str) -> Result<(), ApiError> {
        let Some(i) = self.changed.lock().expect("lock").remove(attempt) else {
            return Err(api_err(
                "no_pending_key",
                "There is no key to replace. Connect again.",
            ));
        };
        known_hosts::replace(&self.known_hosts, &i.host, i.port, &i.key_type, &i.key_b64)
            .map_err(|e| api_err("io", format!("Could not update known_hosts: {e}")))
    }

    fn sftp(&self, id: &str) -> Result<Arc<SftpConnection>, ApiError> {
        let g = self.sessions.lock().expect("lock");
        let s = g
            .get(id)
            .ok_or_else(|| api_err("no_session", "The session is closed."))?;
        s.sftp.clone().ok_or_else(|| {
            api_err(
                "sftp_unavailable",
                s.sftp_error
                    .clone()
                    .unwrap_or_else(|| "SFTP is unavailable.".into()),
            )
        })
    }

    pub fn list_dir(&self, session_id: &str, path: Option<String>) -> Result<Value, ApiError> {
        let conn = self.sftp(session_id)?;
        self.rt.block_on(async {
            let lost = |c: &SftpConnection| c.is_closed();
            let target = match path.as_deref() {
                None | Some("") => conn.home.clone(),
                Some(p) => p.to_string(),
            };
            let canon = conn.canonicalize(&target).await.map_err(|m| {
                if lost(&conn) {
                    api_err("connection_lost", "Connection to the server lost.")
                } else {
                    api_err("sftp", m)
                }
            })?;
            match conn.list_dir(&canon).await {
                Ok(entries) => Ok(json!({ "path": canon, "entries": entries })),
                Err(_) if lost(&conn) => {
                    Err(api_err("connection_lost", "Connection to the server lost."))
                }
                Err(m) => Err(ApiError {
                    code: "sftp",
                    message: m,
                    details: Some(json!({ "path": canon })),
                }),
            }
        })
    }

    /// Explorer write operations. `paths` operations continue past failures and report them per item.
    pub fn fs_op(&self, session_id: &str, op: &str, p: &Value) -> Result<Value, ApiError> {
        let conn = self.sftp(session_id)?;
        let s = |k: &str| p.get(k).and_then(Value::as_str).map(str::to_owned);
        let need = |k: &str| {
            s(k).ok_or_else(|| api_err("invalid", format!("A parameter is missing {k}.")))
        };
        let paths: Vec<String> = p
            .get("paths")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        let fail = |m: String| {
            if conn.is_closed() {
                api_err("connection_lost", "Connection to the server lost.")
            } else {
                api_err("sftp", m)
            }
        };
        self.rt.block_on(async {
            match op {
                "mkdir" => conn
                    .mkdir(&need("parent")?, &need("name")?)
                    .await
                    .map(|p| json!({ "path": p }))
                    .map_err(fail),
                "touch" => conn
                    .create_file(&need("parent")?, &need("name")?)
                    .await
                    .map(|p| json!({ "path": p }))
                    .map_err(fail),
                "rename" => conn
                    .rename_entry(&need("path")?, &need("name")?)
                    .await
                    .map(|p| json!({ "path": p }))
                    .map_err(fail),
                "chmod" => {
                    let mode = p.get("mode").and_then(Value::as_u64).unwrap_or(u64::MAX);
                    let mode = u32::try_from(mode)
                        .map_err(|_| api_err("invalid", "Invalid permissions."))?;
                    let flag = |k: &str, d: bool| p.get(k).and_then(Value::as_bool).unwrap_or(d);
                    conn.chmod_tree(
                        &need("path")?,
                        mode,
                        flag("recursive", false),
                        flag("files", true),
                        flag("dirs", true),
                    )
                    .await
                    .map(|n| json!({ "changed": n }))
                    .map_err(fail)
                }
                "owners" => {
                    // names of the users and groups of the server, for the suggestions of the owner dialog
                    let (users, groups) = conn.id_lists().await;
                    let list = |v: Vec<(String, u32)>| {
                        v.into_iter()
                            .map(|(n, i)| json!({ "name": n, "id": i }))
                            .collect::<Vec<_>>()
                    };
                    Ok(json!({ "users": list(users), "groups": list(groups) }))
                }
                "chown" => {
                    let text = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                    let (uid, gid) = conn
                        .resolve_ids(&text("user"), &text("group"))
                        .await
                        .map_err(|m| api_err("invalid", m))?;
                    let recursive = p.get("recursive").and_then(Value::as_bool).unwrap_or(false);
                    let mut changed = 0;
                    for path in &paths {
                        changed += conn
                            .chown_tree(path, uid, gid, recursive)
                            .await
                            .map_err(fail)?;
                    }
                    Ok(json!({ "changed": changed }))
                }
                "count" => {
                    let mut files = 0;
                    let mut dirs = 0;
                    for path in &paths {
                        let (f, d) = conn.count_tree(path).await.map_err(fail)?;
                        files += f;
                        dirs += d;
                    }
                    Ok(json!({ "files": files, "dirs": dirs }))
                }
                "move" | "copy" | "delete" => {
                    let dest = if op == "delete" {
                        String::new()
                    } else {
                        need("dest")?
                    };
                    let mut done = Vec::new();
                    let mut errors = Vec::new();
                    for path in &paths {
                        let r = match op {
                            "move" => conn.move_entry(path, &dest).await,
                            "copy" => conn.copy_entry(path, &dest).await,
                            _ => conn.delete_entry(path).await.map(|_| path.clone()),
                        };
                        match r {
                            Ok(n) => done.push(n),
                            Err(m) => {
                                if conn.is_closed() {
                                    return Err(api_err(
                                        "connection_lost",
                                        "Connection to the server lost.",
                                    ));
                                }
                                errors.push(json!({ "path": path, "message": m }));
                            }
                        }
                    }
                    Ok(json!({ "done": done, "errors": errors }))
                }
                _ => Err(api_err(
                    "unknown_method",
                    format!("Unknown operation: {op}"),
                )),
            }
        })
    }

    /// Which of `paths` would clash with something at the destination (upload: remote, download: local).
    pub fn transfer_plan(
        &self,
        session_id: &str,
        kind: &str,
        paths: &[String],
        dest: &str,
    ) -> Result<Value, ApiError> {
        let conn = self.sftp(session_id)?;
        self.rt.block_on(async {
            let mut out = Vec::new();
            for p in paths {
                let name = if kind == "upload" {
                    std::path::Path::new(p)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("")
                        .to_string()
                } else {
                    remote_path::file_name(p).to_string()
                };
                let (exists, is_dir) = if kind == "upload" {
                    let is_dir = std::fs::metadata(p).map(|m| m.is_dir()).unwrap_or(false);
                    let ex = conn
                        .exists_lstat(&remote_path::join(dest, &name))
                        .await
                        .map_err(|e| api_err("sftp", e.to_string()))?;
                    (ex.is_some(), is_dir)
                } else {
                    let is_dir = conn
                        .sftp
                        .metadata(p.clone())
                        .await
                        .map(|m| m.file_type().is_dir())
                        .unwrap_or(false);
                    (
                        std::path::Path::new(dest)
                            .join(&name)
                            .symlink_metadata()
                            .is_ok(),
                        is_dir,
                    )
                };
                out.push(json!({ "path": p, "name": name, "exists": exists, "is_dir": is_dir }));
            }
            Ok(Value::Array(out))
        })
    }

    pub fn transfer_start(
        &self,
        session_id: &str,
        params: crate::transfers::JobParams,
    ) -> Result<String, ApiError> {
        let conn = self.sftp(session_id)?;
        Ok(self.transfers.start(conn, params))
    }

    /// Editor: open a file (`new` = not yet existing, created on the first save).
    pub fn edit_open(
        &self,
        session_id: &str,
        path: &str,
        limit_mb: u64,
        new: bool,
        encoding: Option<&str>,
    ) -> Result<Value, ApiError> {
        let conn = self.sftp(session_id)?;
        self.rt
            .block_on(conn.edit_open_enc(path, limit_mb * 1024 * 1024, new, encoding))
            .map_err(edit_err)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn edit_save(
        &self,
        session_id: &str,
        path: &str,
        text: &str,
        bom: bool,
        eol: crate::sftp::edit::Eol,
        encoding: &str,
        base: Option<crate::sftp::edit::Base>,
        limit_mb: u64,
        force: bool,
        allow_foreign: bool,
        in_place: bool,
    ) -> Result<Value, ApiError> {
        let conn = self.sftp(session_id)?;
        self.rt
            .block_on(conn.edit_save_enc(path, text, bom, eol, encoding, base.as_ref(), limit_mb * 1024 * 1024, force, allow_foreign, in_place))
            .map_err(|e| {
                if conn.is_closed() && e.code == "sftp" {
                    api_err("connection_lost", "Connection to the server lost. The editor content is kept in the window; reconnect and press Ctrl+S again.")
                } else {
                    edit_err(e)
                }
            })
    }

    /// The connection the monitor reads `/proc` through: the file connection, or (engine OpenSSH) a long-lived
    /// `ssh -s sftp` process of its own that is started on first use and again after it died.
    fn monitor_conn(&self, session_id: &str) -> Result<Arc<SftpConnection>, ApiError> {
        let (via, slot, info, commands) = {
            let g = self.sessions.lock().expect("lock");
            let s = g
                .get(session_id)
                .ok_or_else(|| api_err("no_session", "The session is closed."))?;
            (
                s.monitor_via.clone(),
                s.mon_slot.clone(),
                s.info.clone(),
                s.commands,
            )
        };
        let Some(via) = via else {
            return self.sftp(session_id);
        };
        let ctx = via.map_err(|m| api_err("monitor_unavailable", m))?;
        let mut g = slot.lock().expect("lock");
        if let Some(c) = g.as_ref().filter(|c| !c.is_closed()) {
            return Ok(c.clone());
        }
        *g = None;
        let t = ProcTarget {
            host: &info.host,
            port: info.port,
            username: &info.username,
            extra: &info.extra_args,
            key_path: info.key_path.as_deref(),
            key_data: info.key_data.as_deref(),
            password: info.password(),
            passphrase: info.key_passphrase.clone(),
        };
        let c = self
            .rt
            .block_on(self.open_ssh_sftp(t, &ctx, session_id, None, false))
            .map_err(|e| {
                let text = match &e {
                    ConnectError::SftpUnavailable(m) if m == MONITOR_HOP_PASSWORD => m.clone(),
                    _ => format!("Task Manager could not start ssh: {e}. Choose the built-in client for Task Manager if the server asks for a code."),
                };
                api_err("monitor_unavailable", text)
            })?;
        let c = Arc::new(c);
        self.rt.block_on(c.set_commands(commands));
        *g = Some(c.clone());
        Ok(c)
    }

    /// The setting or a server's own answer changed: every open session follows, and what runs there ends.
    pub fn apply_commands(&self, allowed: impl Fn(Option<&str>) -> bool) {
        let mut conns = Vec::new();
        for s in self.sessions.lock().expect("lock").values_mut() {
            s.commands = allowed(s.info.server_id.as_deref());
            conns.extend(s.sftp.clone().map(|c| (c, s.commands)));
            // a monitor being connected just now takes `commands` when it is done (`monitor_conn`)
            if let Ok(slot) = s.mon_slot.try_lock() {
                conns.extend(slot.clone().map(|c| (c, s.commands)));
            }
        }
        self.rt.block_on(async {
            for (c, on) in conns {
                c.set_commands(on).await;
            }
        });
    }

    /// `commands_off` when commands may not be run for this session.
    fn may_command(conn: &SftpConnection) -> Result<(), ApiError> {
        if conn.commands_allowed() {
            Ok(())
        } else {
            Err(api_err(
                "commands_off",
                "Running commands on this server is turned off.",
            ))
        }
    }

    /// The disks of the server; `volumes: null` when it cannot say (no `/proc` or no `statvfs` over SFTP).
    /// Count folders of the server in the background (see `dirsize`).
    pub fn dir_sizes(
        &self,
        session_id: &str,
        job: Arc<crate::dirsize::Job>,
    ) -> Result<(), ApiError> {
        let conn = self.sftp(session_id)?;
        self.rt.spawn(conn.dir_sizes(job));
        Ok(())
    }

    pub fn disk_space(&self, session_id: &str) -> Result<Value, ApiError> {
        let conn = self.monitor_conn(session_id)?;
        Ok(json!({ "disks": self.rt.block_on(conn.disk_space()) }))
    }

    /// What a disk of the server says about its whole life (see `smart`).
    pub fn disk_smart(&self, session_id: &str, disk: &str) -> Result<Value, ApiError> {
        if !crate::smart::is_name(disk) {
            return Err(api_err("invalid", "No disk counters."));
        }
        let conn = self.monitor_conn(session_id)?;
        Ok(json!(self.rt.block_on(conn.disk_smart(disk))))
    }

    /// The disk counters of the server, over the connection the monitor already has: nothing is opened or started for
    /// them (with the engine OpenSSH: only once its monitor process runs).
    pub fn disk_io(&self, session_id: &str) -> Result<Value, ApiError> {
        let found = {
            let g = self.sessions.lock().expect("lock");
            g.get(session_id)
                .map(|s| (s.monitor_via.is_some(), s.mon_slot.clone()))
        };
        let conn = match found {
            None => return Err(api_err("no_session", "The session is closed.")),
            Some((false, _)) => Some(self.sftp(session_id)?),
            Some((true, slot)) => slot.lock().expect("lock").clone(),
        };
        conn.and_then(|c| self.rt.block_on(c.disk_io()))
            .ok_or_else(|| api_err("monitor_no_answer", "No disk counters."))
    }

    /// The connection the monitor of a session has, without opening one.
    fn open_monitor_conn(&self, session_id: &str) -> Option<Arc<SftpConnection>> {
        let found = {
            let g = self.sessions.lock().expect("lock");
            g.get(session_id)
                .map(|s| (s.monitor_via.is_some(), s.mon_slot.clone()))
        };
        match found {
            Some((false, _)) => self.sftp(session_id).ok(),
            Some((true, slot)) => slot.lock().expect("lock").clone(),
            None => None,
        }
    }

    /// One sample of the processes of a session's server.
    pub fn tasks_sample(&self, session_id: &str, full: bool) -> Result<Value, ApiError> {
        let conn = self.monitor_conn(session_id)?;
        match self.rt.block_on(conn.tasks_sample(full)) {
            Some(s) => Ok(json!(s)),
            None if conn.is_closed() => {
                Err(api_err("connection_lost", "Connection to the server lost."))
            }
            None => Err(api_err(
                "monitor_no_answer",
                "Monitoring is unavailable: the server does not provide /proc (Linux is required).",
            )),
        }
    }

    /// Who holds files of the server of a session. A holder that runs under the shell of one of this server's terminal
    /// tabs is marked with that terminal.
    pub fn holders(
        &self,
        session_id: &str,
        paths: &[String],
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<crate::holders::Found, ApiError> {
        let conn = self.sftp(session_id)?;
        let mut found = self.rt.block_on(conn.holders(paths, cancel));
        if found.holders.is_empty() {
            return Ok(found);
        }
        let terms: Vec<String> = {
            let sessions = self.sessions.lock().expect("lock");
            let server = |id: &str| {
                sessions
                    .get(id)
                    .map(|s| (s.info.host.clone(), s.info.port, s.info.username.clone()))
            };
            let this = server(session_id);
            self.terms
                .lock()
                .expect("lock")
                .iter()
                .filter(|(_, t)| !t.ssh_session.is_empty() && server(&t.ssh_session) == this)
                .map(|(id, _)| id.clone())
                .collect()
        };
        for term in terms {
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            let Some(shell) = self
                .term_context_once(&term)
                .ok()
                .and_then(|v| v["pid"].as_u64())
            else {
                continue;
            };
            mark_tab(&mut found, &term, shell as u32);
        }
        Ok(found)
    }

    /// The same for this computer: the holders that a local terminal tab started are marked.
    pub fn mark_local_tabs(&self, found: &mut crate::holders::Found) {
        let terms = self.terms.lock().expect("lock");
        for (id, t) in terms.iter().filter(|(_, t)| t.ssh_session.is_empty()) {
            if let Some(shell) = t.session.pid() {
                mark_tab(found, id, shell);
            }
        }
    }

    /// One section of a process of a session's server, over the login of the monitor. `None`: the list is not being
    /// read just now.
    pub fn tasks_details(
        &self,
        session_id: &str,
        pid: u32,
        start: &str,
        what: crate::procinfo::Section,
    ) -> Result<Option<crate::procinfo::Details>, ApiError> {
        let conn = self.monitor_conn(session_id)?;
        Ok(self.rt.block_on(conn.tasks_details(pid, start, what)))
    }

    pub fn tasks_connections(
        &self,
        session_id: &str,
    ) -> Result<Option<crate::procinfo::Connections>, ApiError> {
        let conn = self.monitor_conn(session_id)?;
        Ok(self.rt.block_on(conn.tasks_connections()))
    }

    pub fn tasks_writing(
        &self,
        session_id: &str,
        pids: &[u32],
    ) -> Result<Option<std::collections::BTreeMap<u32, String>>, ApiError> {
        let conn = self.monitor_conn(session_id)?;
        Ok(self.rt.block_on(conn.tasks_writing(pids)))
    }

    pub fn tasks_services(
        &self,
        session_id: &str,
    ) -> Result<Option<crate::services::Services>, ApiError> {
        let conn = self.monitor_conn(session_id)?;
        Self::may_command(&conn)?;
        Ok(self.rt.block_on(conn.tasks_services()))
    }

    pub fn tasks_service_act(
        &self,
        session_id: &str,
        op: crate::services::Op,
        name: &str,
    ) -> Result<Option<crate::services::Done>, ApiError> {
        let conn = self.monitor_conn(session_id)?;
        Self::may_command(&conn)?;
        Ok(self.rt.block_on(conn.tasks_service_act(op, name)))
    }

    /// The task manager of a session is on no screen any more: its reading command ends. Opens nothing.
    pub fn tasks_stop(&self, session_id: &str) {
        if let Some(c) = self.open_monitor_conn(session_id) {
            self.rt.spawn(async move { c.tasks_stop().await });
        }
    }

    /// An action the user confirmed, over the login of the monitor.
    pub fn tasks_act(
        &self,
        session_id: &str,
        action: &crate::tasks::Action,
        targets: &[crate::tasks::Target],
    ) -> Result<Vec<crate::tasks::Outcome>, ApiError> {
        let conn = self.monitor_conn(session_id)?;
        Self::may_command(&conn)?;
        self.rt
            .block_on(conn.tasks_act(action, targets))
            .ok_or_else(|| {
                api_err(
                    "tasks_view_only",
                    "No command can be run over this login: processes can only be looked at.",
                )
            })
    }

    pub fn tasks_affinity(&self, session_id: &str, pid: u32) -> Result<Option<String>, ApiError> {
        let conn = self.monitor_conn(session_id)?;
        Ok(self.rt.block_on(conn.tasks_affinity(pid)))
    }

    /// The video cards of the server are on no screen any more: its `nvidia-smi` ends. Opens nothing.
    pub fn monitor_gpu_stop(&self, session_id: &str) {
        let found = {
            let g = self.sessions.lock().expect("lock");
            g.get(session_id)
                .map(|s| (s.monitor_via.is_some(), s.mon_slot.clone()))
        };
        let conn = match found {
            Some((false, _)) => self.sftp(session_id).ok(),
            Some((true, slot)) => slot.lock().expect("lock").clone(),
            None => None,
        };
        if let Some(conn) = conn {
            self.rt.spawn(async move { conn.monitor_gpu_stop().await });
        }
    }

    /// Server load sample, read from `/proc` over SFTP (no command is run on the server).
    pub fn monitor_sample(
        &self,
        session_id: &str,
        with_info: bool,
        want: crate::monitor::Want,
    ) -> Result<Value, ApiError> {
        let conn = self.monitor_conn(session_id)?;
        let started = std::time::Instant::now();
        match self.rt.block_on(conn.monitor_sample_for(with_info, want)) {
            Some(mut v) => {
                v["ms"] = json!(started.elapsed().as_millis() as u64);
                Ok(v)
            }
            None if conn.is_closed() => {
                Err(api_err("connection_lost", "Connection to the server lost."))
            }
            // not a Linux server, or one that has stopped answering: the window knows whether it answered before
            None => Err(api_err(
                "monitor_no_answer",
                "Monitoring is unavailable: the server does not provide /proc (Linux is required).",
            )),
        }
    }
    /// Close a session together with its terminals.
    pub fn disconnect(&self, session_id: &str) {
        self.transfers.cancel_session(session_id);
        let ids: Vec<String> = self
            .terms
            .lock()
            .expect("lock")
            .iter()
            .filter(|(_, t)| t.ssh_session == session_id)
            .map(|(k, _)| k.clone())
            .collect();
        for t in ids {
            self.term_close(&t);
        }
        let s = self.sessions.lock().expect("lock").remove(session_id);
        if let Some(Session { sftp: Some(c), .. }) = s {
            if let Ok(c) = Arc::try_unwrap(c) {
                self.rt.block_on(c.close());
            }
        }
    }

    /// The user entered a new password for a saved server: open sessions of that server (terminal
    /// reconnects) must use it from now on.
    pub fn update_server_password(&self, server_id: &str, password: &str) {
        for s in self.sessions.lock().expect("lock").values() {
            if s.info.server_id.as_deref() == Some(server_id) {
                *s.info.password.lock().expect("lock") = Some(password.to_string());
            }
        }
    }

    // ---------------------------------------------------------------- terminals

    /// Start `ssh` in a PTY for an open session. Returns the terminal id.
    pub fn term_open(
        &self,
        session_id: &str,
        cols: u16,
        rows: u16,
        ctx: &TermContext,
    ) -> Result<String, ApiError> {
        if ctx.engine == Engine::Builtin {
            return self.term_open_builtin(session_id, cols, rows);
        }
        let info = self
            .sessions
            .lock()
            .expect("lock")
            .get(session_id)
            .map(|s| s.info.clone())
            .ok_or_else(|| api_err("no_session", "The session is closed."))?;
        let term_id = new_id();
        // key login: check the file first, so that a wrong path is explained here and not as an ssh error in the terminal.
        // A key kept in the vault is written to a private file for this terminal only; the guard removes it when
        // this function fails, the terminal entry removes it when the terminal closes.
        let mut key_dir = KeyDirGuard(None);
        let extra = format!("{} {}", ctx.global_extra.trim(), info.extra_args.trim());
        // with jump hosts the key copy and the generated file go where a plain path is possible
        let staging = if crate::terminal::args::jump_hops(extra.trim()).is_ok_and(|h| !h.is_empty())
        {
            crate::keyfile::safe_base(&ctx.staging).map_err(|m| api_err("io", m))?
        } else {
            ctx.staging.clone()
        };
        let identity = match (&info.key_data, &info.key_path) {
            (Some(d), _) => {
                let f = crate::keyfile::stage(&staging, d, &term_id)
                    .map_err(|e| api_err("key_error", format!("Could not prepare the key: {e}")))?;
                key_dir.0 = f.parent().map(PathBuf::from);
                Some(f)
            }
            (None, Some(p)) => Some(crate::keyfile::check(p).map_err(|m| api_err("key_error", m))?),
            _ => None,
        };
        let mut args = build_args(
            &SshTarget {
                host: &info.host,
                port: info.port,
                username: &info.username,
                extra: extra.trim(),
                identity: identity.as_deref(),
            },
            &ctx.known_hosts,
        )
        .map_err(|e| api_err("invalid_args", e.0))?;
        // The terminal never shares a login: the program finds the shell of a terminal (duplicate) by the TCP
        // connection of its own ssh.
        crate::terminal::args::set_options(
            &mut args,
            &[("ControlMaster", "no"), ("ControlPath", "none")],
        );
        // jump hosts: a generated ssh_config with our known_hosts and policy for every hop (next to the staged key)
        let hop_list = {
            let hops = crate::terminal::args::jump_hops(extra.trim())
                .map_err(|e| api_err("invalid_args", e.0))?;
            if !hops.is_empty() {
                if key_dir.0.is_none() {
                    key_dir.0 =
                        Some(crate::keyfile::stage_dir(&staging, &term_id).map_err(|e| {
                            api_err("io", format!("Could not prepare the jump host file: {e}"))
                        })?);
                }
                crate::terminal::jumpconf::apply(
                    &mut args,
                    extra.trim(),
                    &crate::terminal::jumpconf::HopStyle {
                        known_hosts: &ctx.known_hosts,
                        identity: identity.as_deref(),
                        ask_host_key: false,
                        default_user: &info.username,
                    },
                    key_dir.0.as_deref().expect("dir"),
                )
                .map_err(|e| api_err("invalid_args", e.0))?;
            }
            hops.into_iter()
                .map(|h| (h.host, h.port))
                .collect::<Vec<_>>()
        };

        let mut env: Vec<(String, String)> = Vec::new();
        let mut expect_password = None;
        let mut expect_target = None;
        let mut server = None;
        // Filled after spawn; lets the askpass server kill ssh when the user refuses to answer.
        let victim: Arc<Mutex<Option<std::sync::Weak<TermSession>>>> = Arc::new(Mutex::new(None));
        match ctx.mode {
            PasswordMode::Askpass => {
                let v = victim.clone();
                let on_refuse: askpass::OnRefuse = Arc::new(move || {
                    let s = v
                        .lock()
                        .expect("lock")
                        .as_ref()
                        .and_then(std::sync::Weak::upgrade);
                    if let Some(s) = s {
                        s.close();
                    }
                });
                let s = AskpassServer::start(
                    self.askpass_handler(
                        &term_id,
                        info.password(),
                        info.key_passphrase.clone(),
                        true,
                        None,
                        (info.host.clone(), info.port),
                        hop_list.clone(),
                        None,
                    ),
                    Some(on_refuse),
                )
                .map_err(|e| api_err("io", format!("Could not start askpass: {e}")))?;
                env.extend(askpass::askpass_env(&ctx.askpass_exe));
                env.push(("SSH_ASKPASS_REQUIRE".into(), "force".into()));
                env.push((askpass::ENV_FLAG.into(), "1".into()));
                env.push((askpass::ENV_ADDR.into(), s.addr.to_string()));
                env.push((askpass::ENV_TOKEN.into(), s.token.clone()));
                if !hop_list.is_empty() {
                    env.push((askpass::ENV_END_PARENT.into(), "1".into()));
                }
                server = Some(s);
            }
            PasswordMode::Expect => {
                expect_password = info.password();
                // behind jump hosts the password is typed only where the prompt names the target
                expect_target = (!hop_list.is_empty()).then(|| info.host.clone());
            }
            PasswordMode::Off => {}
        }
        let session = TermSession::spawn(TermOptions {
            program: ctx.ssh_program.clone(),
            args,
            env,
            cols,
            rows,
            expect_password,
            expect_target,
            cwd: None,
        })
        .map_err(|m| api_err("spawn", m))?;
        session.own_tree();
        *victim.lock().expect("lock") = Some(Arc::downgrade(&session));
        self.terms.lock().expect("lock").insert(
            term_id.clone(),
            Arc::new(TermEntry {
                replay: Replay::default(),
                session: Backend::Pty(session),
                ssh_session: session_id.to_string(),
                _askpass: server,
                cleanup: key_dir.0.take(),
                started: std::time::Instant::now(),
            }),
        );
        Ok(term_id)
    }

    /// A shell on the connection of this session (no `ssh` process; the login, host key and 2FA dialogs were already
    /// answered when the session was opened).
    fn term_open_builtin(
        &self,
        session_id: &str,
        cols: u16,
        rows: u16,
    ) -> Result<String, ApiError> {
        let link = self
            .sessions
            .lock()
            .expect("lock")
            .get(session_id)
            .ok_or_else(|| api_err("no_session", "The session is closed."))?
            .link
            .clone()
            .filter(|l| !l.is_closed())
            .ok_or_else(|| {
                api_err(
                    "no_session",
                    "This session has no built-in connection (it was opened with the system ssh for everything). Open it again.",
                )
            })?;
        let marker = new_id();
        let term = self
            .rt
            .block_on(crate::terminal::builtin::BuiltinTerm::open(
                self.rt.handle(),
                &link,
                cols,
                rows,
                marker,
            ))
            .map_err(|m| api_err("terminal", format!("Could not open a shell: {m}")))?;
        let term_id = new_id();
        self.terms.lock().expect("lock").insert(
            term_id.clone(),
            Arc::new(TermEntry {
                replay: Replay::default(),
                session: Backend::Builtin(term),
                ssh_session: session_id.to_string(),
                _askpass: None,
                cleanup: None,
                started: std::time::Instant::now(),
            }),
        );
        Ok(term_id)
    }

    /// Start a local program (a shell, a script) in a PTY; no SSH session is involved.
    pub fn local_open(
        &self,
        program: PathBuf,
        args: Vec<String>,
        cwd: Option<PathBuf>,
        cols: u16,
        rows: u16,
        cleanup: Option<PathBuf>,
    ) -> Result<String, ApiError> {
        let session = TermSession::spawn(TermOptions {
            program,
            args,
            env: Vec::new(),
            cols,
            rows,
            expect_password: None,
            expect_target: None,
            cwd,
        })
        .map_err(|m| api_err("spawn", m))?;
        let term_id = new_id();
        self.terms.lock().expect("lock").insert(
            term_id.clone(),
            Arc::new(TermEntry {
                replay: Replay::default(),
                session: Backend::Pty(session),
                ssh_session: String::new(),
                _askpass: None,
                cleanup,
                started: std::time::Instant::now(),
            }),
        );
        Ok(term_id)
    }

    /// Answers ssh's askpass requests: the saved password exactly once for an ordinary password prompt,
    /// everything else (2FA codes, a second password request after a wrong one) goes to the user.
    #[allow(clippy::too_many_arguments)]
    fn askpass_handler(
        &self,
        term_id: &str,
        saved: Option<String>,
        passphrase: Option<String>,
        interactive: bool,
        flag: Option<Arc<std::sync::atomic::AtomicBool>>,
        host: (String, u16),
        hops: Vec<(String, u16)>,
        rejected: Option<(
            Arc<std::sync::atomic::AtomicBool>,
            Arc<std::sync::atomic::AtomicBool>,
            bool,
        )>,
    ) -> askpass::Handler {
        let prompts = self.prompts.clone();
        let handle = self.rt.handle().clone();
        let tid = term_id.to_string();
        let has_saved = saved.is_some();
        let mut policy = SavedPasswordPolicy::new(saved).with_passphrase(passphrase);
        if !hops.is_empty() {
            // the saved password is the target's: a prompt of a hop never gets it
            policy = policy.for_target_behind_jumps(&host.0);
        }
        Arc::new(move |prompt: &str| -> Option<String> {
            // ssh asks about an unknown host key itself (only when the built-in client could not check it first)
            if prompt.contains("continue connecting") {
                if !interactive {
                    return None;
                }
                let (key_type, fingerprint) = parse_host_key_question(prompt);
                // the key of a hop is asked about under the hop's own name and port
                let (qhost, qport) = match host_of_key_question(prompt) {
                    Some(n) if !n.eq_ignore_ascii_case(&host.0) => {
                        let port = hops
                            .iter()
                            .find(|(h, _)| h.eq_ignore_ascii_case(&n))
                            .map_or(22, |(_, p)| *p);
                        (n, port)
                    }
                    _ => host.clone(),
                };
                let view = json!({
                    "kind": "host_key", "host": qhost, "port": qport,
                    "key_type": key_type, "fingerprint": fingerprint,
                });
                return match handle.block_on(prompts.ask(&tid, view)) {
                    Answer::Accept(true) => Some("yes".into()),
                    _ => None,
                };
            }
            policy.decide(prompt, &|i: AskInfo<'_>| {
                if !interactive {
                    return None;
                }
                // ssh as the login of a new session: a refused saved password is the usual “wrong password”
                // dialog of the program (not an input prompt of ssh); ssh is ended
                // a password prompt after a key that was refused, with no saved password: the key is wrong
                if let Some((_, k, true)) = &rejected {
                    if i.is_password
                        && !prompt.to_lowercase().contains("passphrase")
                        && !i.saved_password_rejected
                        && !has_saved
                    {
                        k.store(true, std::sync::atomic::Ordering::SeqCst);
                        return None;
                    }
                }
                if let (Some((r, _, _)), true) = (
                    &rejected,
                    i.is_password
                        && i.saved_password_rejected
                        && !prompt.to_lowercase().contains("passphrase"),
                ) {
                    r.store(true, std::sync::atomic::Ordering::SeqCst);
                    return None;
                }
                if !i.is_password {
                    if let Some(f) = &flag {
                        f.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                }
                let view = json!({
                    "kind": "input", "text": i.prompt, "echo": false,
                    "is_password": i.is_password,
                    "saved_password_rejected": i.saved_password_rejected,
                });
                match handle.block_on(prompts.ask(&tid, view)) {
                    Answer::Text(t) => t,
                    Answer::Accept(_) => None,
                }
            })
        })
    }

    fn term(&self, id: &str) -> Result<Arc<TermEntry>, ApiError> {
        self.terms
            .lock()
            .expect("lock")
            .get(id)
            .cloned()
            .ok_or_else(|| api_err("no_terminal", "The terminal is closed."))
    }

    /// Output for `reader` (0: the one that opened the terminal; after `term_attach`: the number it gave).
    pub fn term_read(
        &self,
        id: &str,
        reader: u64,
        timeout: Duration,
    ) -> Result<ReadResult, ApiError> {
        let t = self.term(id)?;
        // held over the read: `term_attach` sees every byte either in the log or still unread
        let mut log = t.replay.log.lock().expect("lock");
        if t.replay.reader.load(Ordering::SeqCst) != reader {
            return Err(api_err("no_terminal", "The terminal is closed."));
        }
        let r = t.session.read(timeout);
        if let ReadResult::Data(d) = &r {
            log.extend(d.iter().copied());
            let extra = log.len().saturating_sub(REPLAY_BYTES);
            log.drain(..extra);
        }
        Ok(r)
    }

    /// Take a terminal over: the number to read on with, and the output so far.
    pub fn term_attach(&self, id: &str) -> Result<(u64, Vec<u8>), ApiError> {
        let t = self.term(id)?;
        let reader = t.replay.reader.fetch_add(1, Ordering::SeqCst) + 1;
        let log = t.replay.log.lock().expect("lock");
        Ok((reader, log.iter().copied().collect()))
    }

    /// The open connections and terminals (id, session): what a page that was loaded again can take over.
    pub fn live(&self) -> (Vec<String>, Vec<(String, String)>) {
        let sessions = self
            .sessions
            .lock()
            .expect("lock")
            .keys()
            .cloned()
            .collect();
        let terms = self
            .terms
            .lock()
            .expect("lock")
            .iter()
            .map(|(k, t)| (k.clone(), t.ssh_session.clone()))
            .collect();
        (sessions, terms)
    }

    /// Give up every connection attempt and question: the page that watched them is gone.
    pub fn cancel_all_attempts(&self) {
        let attempts: Vec<String> = self
            .attempts
            .lock()
            .expect("lock")
            .keys()
            .cloned()
            .collect();
        for a in attempts {
            self.cancel(&a);
        }
    }

    /// Close every terminal and connection.
    pub fn close_all(&self) {
        self.cancel_all_attempts();
        let (sessions, terms) = self.live();
        for (t, _) in terms {
            self.term_close(&t);
        }
        for s in sessions {
            self.disconnect(&s);
        }
    }

    pub fn term_write(&self, id: &str, data: &[u8]) -> Result<(), ApiError> {
        self.term(id)?
            .session
            .write(data)
            .map_err(|e| api_err("io", format!("Could not write to the terminal: {e}")))
    }

    pub fn term_resize(&self, id: &str, cols: u16, rows: u16) -> Result<(), ApiError> {
        self.term(id)?
            .session
            .resize(cols, rows)
            .map_err(|e| api_err("io", e))
    }

    /// The saved server a connection belongs to (`None`: quick connect or unknown session).
    pub fn session_server_id(&self, session_id: &str) -> Option<String> {
        self.sessions
            .lock()
            .expect("lock")
            .get(session_id)
            .and_then(|s| s.info.server_id.clone())
    }

    /// The additional ssh arguments the session was opened with.
    pub fn session_extra_args(&self, session_id: &str) -> String {
        self.sessions
            .lock()
            .expect("lock")
            .get(session_id)
            .map(|s| s.info.extra_args.clone())
            .unwrap_or_default()
    }

    /// Has the session a connection of the built-in client that is still open?
    pub fn has_builtin_link(&self, session_id: &str) -> bool {
        self.sessions
            .lock()
            .expect("lock")
            .get(session_id)
            .is_some_and(|s| s.link.as_ref().is_some_and(|l| !l.is_closed()))
    }

    pub fn term_session(&self, id: &str) -> Option<String> {
        self.term(id).ok().map(|t| t.ssh_session.clone())
    }

    pub fn term_pid(&self, id: &str) -> Option<u32> {
        self.term(id).ok().and_then(|t| t.session.pid())
    }

    /// What the terminal's shell is doing (folder, foreground program, virtualenv), read from `/proc` over SFTP.
    /// What the shell of a terminal is doing. A terminal that was opened a moment ago may still be logging in (the
    /// shell is not on the server yet, or its port is not known yet): that is waited for, for a few seconds, instead
    /// of answering “not found” to a user who pressed Duplicate right after opening the tab.
    ///
    /// `token` names the lookup: [`Hub::term_context_cancel`] with it ends the wait at once (the copy that asked for it
    /// was closed). A source terminal that is closed ends it too (the terminal is gone: an error).
    pub fn term_context(&self, term_id: &str, token: Option<&str>) -> Result<Value, ApiError> {
        let t = self.term(term_id)?;
        let begin = std::time::Instant::now();
        loop {
            if let Some(tok) = token {
                if self.ctx_cancelled.lock().expect("lock").remove(tok) {
                    return Ok(json!({ "found": false, "reason": "cancelled", "cancelled": true }));
                }
            }
            let v = if std::env::var_os("D256_TEST_CONTEXT_NEVER").is_some() {
                self.term(term_id)?; // a closed terminal ends the wait

                json!({ "found": false, "reason": "The shell of this terminal was not found on the server (no SSH_CONNECTION/SSH_CLIENT or LC_D256_TERM in the process environment)." })
            } else {
                self.term_context_once(term_id)?
            };
            let waiting = v["found"] == false
                && v["reason"].as_str().is_some_and(|r| {
                    r.contains("was not found on the server") || r.contains("connection port")
                });
            if !waiting
                || t.started.elapsed() > Duration::from_secs(30)
                || begin.elapsed() > Duration::from_secs(10)
            {
                return Ok(v);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Give up a lookup that is waiting (see `term_context`).
    pub fn term_context_cancel(&self, token: &str) {
        let mut g = self.ctx_cancelled.lock().expect("lock");
        if g.len() > 64 {
            g.clear();
        }
        g.insert(token.to_owned());
    }

    fn term_context_once(&self, term_id: &str) -> Result<Value, ApiError> {
        let t = self.term(term_id)?;
        if let Backend::Builtin(b) = &t.session {
            // the shell runs on the server: it is found by the variable that was sent before it started. Without SFTP,
            // /proc or the variable (the server did not accept it) there is just no context: the copy shows the output only.
            let none = |why: &str| Ok(json!({ "found": false, "reason": why }));
            let Ok(conn) = self.sftp(&t.ssh_session) else {
                return none(
                    "The built-in terminal does not report the folder and the running program.",
                );
            };
            return match self.rt.block_on(conn.shell_context(
                crate::terminal::context::ShellMatch::Marker(b.marker().to_owned()),
            )) {
                Ok(v) => Ok(v),
                Err(m) => none(&m),
            };
        }
        let conn = self.sftp(&t.ssh_session)?;
        let (port, pid) = {
            let g = self.sessions.lock().expect("lock");
            let port = g.get(&t.ssh_session).map(|s| s.info.port).unwrap_or(22);
            (port, t.session.pid())
        };
        let pid = pid.ok_or_else(|| api_err("no_terminal", "The terminal is not running."))?;
        let Some(local) = crate::terminal::localport::local_port(pid, port) else {
            return Ok(
                json!({ "found": false, "reason": "Could not determine the connection port of the terminal." }),
            );
        };
        self.rt
            .block_on(conn.shell_context(crate::terminal::context::ShellMatch::Port(local)))
            .map_err(|m| api_err("sftp", m))
    }
    /// Kill ssh, close the PTY and forget the terminal.
    pub fn term_close(&self, id: &str) {
        let t = self.terms.lock().expect("lock").remove(id);
        self.prompts.cancel_attempt(id);
        if let Some(t) = t {
            t.session.close();
            if let Some(dir) = &t.cleanup {
                // the decrypted copy of a script goes away with its terminal
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }
}

fn edit_err(e: crate::sftp::edit::EditError) -> ApiError {
    ApiError {
        code: e.code,
        message: e.message,
        details: e.details,
    }
}

/// The login name for a jump host written without `user@`: like ssh, the name of the user running the program
/// (the target's user when the system does not tell).
fn default_user(fallback: &str) -> String {
    ["USERNAME", "USER", "LOGNAME"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
        .unwrap_or_else(|| fallback.to_string())
}
