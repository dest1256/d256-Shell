//! Connection: TCP -> SSH handshake (host key check against `known_hosts`) -> authentication -> SFTP subsystem.
//!
//! Authentication policy (production safety): at most ONE automatic attempt with the saved password.
//! A wrong password is never retried automatically (fail2ban / account lockout); any further or unusual
//! prompt (2FA, second password request) goes to the user through [`Interaction::prompt`].
use super::model::{DirEntry, EntryKind};
use crate::dirsize::Job;
use crate::known_hosts::{self, Verdict};
use crate::prompt::{classify, PromptKind};
use crate::remote_path;
use crate::servergpu::SmiWatch;
use crate::space::{self, Card};
use russh::client::{self, Handle, Handler, KeyboardInteractiveAuthResponse};
use russh::keys::{HashAlg, PublicKey};
use russh::MethodKind;
use russh_sftp::client::SftpSession;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub type BoxFut<T> = Pin<Box<dyn Future<Output = T> + Send>>;

#[derive(Debug, Clone)]
pub struct HostKeyInfo {
    pub host: String,
    pub port: u16,
    pub key_type: String,
    /// `SHA256:...` as printed by OpenSSH.
    pub fingerprint: String,
    pub key_b64: String,
    /// Key types already on file for this host (non-empty only for a changed key).
    pub known_types: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct AuthPrompt {
    pub text: String,
    pub echo: bool,
    pub kind: PromptKind,
    /// A password was already sent automatically in this attempt, so this request means it was wrong.
    pub saved_password_rejected: bool,
}

/// Callbacks into the user interface.
pub struct Interaction {
    /// Unknown host: show the fingerprint, return `true` to trust and remember.
    pub confirm_host_key: Box<dyn Fn(HostKeyInfo) -> BoxFut<bool> + Send + Sync>,
    /// Any prompt that must not be answered with the saved password. `None` = user cancelled.
    pub prompt: Box<dyn Fn(AuthPrompt) -> BoxFut<Option<String>> + Send + Sync>,
}

pub struct ConnectParams {
    pub host: String,
    pub port: u16,
    pub username: String,
    /// Saved (or user-supplied) password for the single automatic attempt.
    pub password: Option<String>,
    pub known_hosts: PathBuf,
    pub connect_timeout: Duration,
    /// Private key login (tried first; the password policy below applies to what comes after it).
    pub key: Option<KeyAuth>,
    /// Jump hosts (`-J`), first to last. Empty = a direct connection.
    pub jumps: Vec<JumpHop>,
    /// The key above may be refused without ending the attempt: the next methods (password, keyboard-interactive) follow.
    /// Used for a jump host with the key of the target, which that host may not know.
    pub key_optional: bool,
}

/// One jump host. Login order: none, a key, a password, keyboard-interactive. The key and the password are the ones
/// saved for this very host in the vault, else the key of the target (a hop that does not accept it asks the user for a
/// password); the saved password of the TARGET is never sent to a hop.
#[derive(Clone)]
pub struct JumpHop {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: Option<String>,
    pub key: Option<KeyAuth>,
}

impl std::fmt::Debug for JumpHop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "JumpHop({}@{}:{})", self.username, self.host, self.port)
    }
}

trait Io: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send> Io for T {}

/// A private key file and, when the user saved it, its passphrase.
#[derive(Clone)]
pub struct KeyAuth {
    pub path: String,
    pub passphrase: Option<String>,
    /// The text of the key, when it is kept in the vault (then `path` is empty).
    pub data: Option<String>,
}

impl std::fmt::Debug for KeyAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // never print the passphrase or the key
        write!(f, "KeyAuth({})", self.path)
    }
}

#[derive(Debug)]
pub enum ConnectError {
    Timeout,
    Network(String),
    /// Presented key differs from the one on file. The connection is NOT made.
    HostKeyChanged(Box<HostKeyInfo>),
    HostKeyRevoked(Box<HostKeyInfo>),
    /// The user declined to trust an unknown host key.
    HostKeyRejected,
    /// Wrong credentials. `saved_password_used`: the automatic attempt was made (and must not be repeated).
    AuthFailed {
        saved_password_used: bool,
    },
    AuthCancelled,
    /// The key file cannot be used (missing, wrong format, wrong passphrase ...): a message for the user.
    KeyError(String),
    /// The server did not accept the private key.
    KeyRejected,
    NoAuthMethod(Vec<String>),
    Protocol(String),
    /// Login succeeded but the SFTP subsystem is not available (disabled or forbidden on the server).
    SftpUnavailable(String),
}

impl ConnectError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Timeout => "timeout",
            Self::Network(_) => "network",
            Self::HostKeyChanged(_) => "host_key_changed",
            Self::HostKeyRevoked(_) => "host_key_revoked",
            Self::HostKeyRejected => "host_key_rejected",
            Self::AuthFailed { .. } => "auth_failed",
            Self::AuthCancelled => "auth_cancelled",
            Self::KeyError(_) => "key_error",
            Self::KeyRejected => "key_rejected",
            Self::NoAuthMethod(_) => "no_auth_method",
            Self::Protocol(_) => "protocol",
            Self::SftpUnavailable(_) => "sftp_unavailable",
        }
    }
}

impl std::fmt::Display for ConnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Timeout => write!(f, "The server does not respond (timeout exceeded)."),
            Self::Network(e) => write!(f, "Could not connect: {e}"),
            Self::HostKeyChanged(i) => write!(
                f,
                "WARNING: the server key {} changed! A man-in-the-middle attack is possible. The connection was not made.",
                i.host
            ),
            Self::HostKeyRevoked(i) => write!(f, "Server key {} revoked (@revoked). The connection was not made.", i.host),
            Self::HostKeyRejected => write!(f, "The server key was not accepted. The connection was cancelled."),
            Self::AuthFailed { saved_password_used: true } => write!(f, "Wrong password (or login is not allowed for this user)."),
            Self::AuthFailed { .. } => write!(f, "Login failed: the credentials were rejected."),
            Self::AuthCancelled => write!(f, "Login cancelled."),
            Self::KeyError(m) => f.write_str(m),
            Self::KeyRejected => write!(f, "The server did not accept the private key. Check that the matching public key is added to ~/.ssh/authorized_keys of this user on the server."),
            Self::NoAuthMethod(m) => write!(f, "The server does not support password login (available: {}).", m.join(", ")),
            Self::Protocol(e) => write!(f, "SSH protocol error: {e}"),
            Self::SftpUnavailable(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for ConnectError {}

enum HostKeyFailure {
    Changed(HostKeyInfo),
    Revoked(HostKeyInfo),
    Rejected,
    Io(String),
}

pub(crate) struct Client {
    host: String,
    port: u16,
    known_hosts: PathBuf,
    interaction: Arc<Interaction>,
    failure: Arc<Mutex<Option<HostKeyFailure>>>,
    waiting_for_user: Arc<AtomicUsize>,
}

struct WaitGuard(Arc<AtomicUsize>);
impl WaitGuard {
    fn new(c: &Arc<AtomicUsize>) -> Self {
        c.fetch_add(1, Ordering::SeqCst);
        Self(c.clone())
    }
}
impl Drop for WaitGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn key_parts(key: &PublicKey) -> Option<(String, String)> {
    let line = key.to_openssh().ok()?;
    let mut it = line.split_whitespace();
    Some((it.next()?.to_string(), it.next()?.to_string()))
}

impl Handler for Client {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &russh::keys::PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let set = |f: HostKeyFailure| *self.failure.lock().expect("lock") = Some(f);
        let russh::keys::PublicKeyOrCertificate::PublicKey { key, .. } = server_public_key else {
            set(HostKeyFailure::Io(
                "host certificates are not supported".into(),
            ));
            return Ok(false);
        };
        let Some((key_type, key_b64)) = key_parts(key) else {
            set(HostKeyFailure::Io("cannot encode host key".into()));
            return Ok(false);
        };
        let mut info = HostKeyInfo {
            host: self.host.clone(),
            port: self.port,
            key_type: key_type.clone(),
            fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
            key_b64: key_b64.clone(),
            known_types: Vec::new(),
        };
        let verdict = match known_hosts::check_file(
            &self.known_hosts,
            &self.host,
            self.port,
            &key_type,
            &key_b64,
        ) {
            Ok(v) => v,
            Err(e) => {
                set(HostKeyFailure::Io(format!("known_hosts: {e}")));
                return Ok(false);
            }
        };
        match verdict {
            Verdict::Match => Ok(true),
            Verdict::Revoked => {
                set(HostKeyFailure::Revoked(info));
                Ok(false)
            }
            Verdict::Changed { known_types } => {
                info.known_types = known_types;
                set(HostKeyFailure::Changed(info));
                Ok(false)
            }
            Verdict::Unknown => {
                let _g = WaitGuard::new(&self.waiting_for_user);
                if !(self.interaction.confirm_host_key)(info).await {
                    set(HostKeyFailure::Rejected);
                    return Ok(false);
                }
                if let Err(e) = known_hosts::add(
                    &self.known_hosts,
                    &self.host,
                    self.port,
                    &key_type,
                    &key_b64,
                ) {
                    set(HostKeyFailure::Io(format!(
                        "could not write known_hosts: {e}"
                    )));
                    return Ok(false);
                }
                Ok(true)
            }
        }
    }
}

/// SSH handshake over `stream` with a host key check against `known_hosts`; the watchdog does not count the time
/// the user spends answering a question.
async fn handshake(
    stream: Box<dyn Io>,
    host: &str,
    port: u16,
    p: &ConnectParams,
    interaction: &Arc<Interaction>,
) -> Result<(Handle<Client>, Arc<AtomicUsize>), ConnectError> {
    let known = known_hosts::known_key_types(&p.known_hosts, host, port);
    let config = Arc::new(client::Config {
        keepalive_interval: Some(Duration::from_secs(30)),
        keepalive_max: 4,
        preferred: preferred_for(&known),
        ..Default::default()
    });
    let failure = Arc::new(Mutex::new(None));
    let waiting = Arc::new(AtomicUsize::new(0));
    let handler = Client {
        host: host.to_string(),
        port,
        known_hosts: p.known_hosts.clone(),
        interaction: interaction.clone(),
        failure: failure.clone(),
        waiting_for_user: waiting.clone(),
    };
    let fut = client::connect_stream(config, stream, handler);
    tokio::pin!(fut);
    let res = loop {
        tokio::select! {
            r = &mut fut => break r,
            _ = tokio::time::sleep(p.connect_timeout) => {
                if waiting.load(Ordering::SeqCst) == 0 {
                    return Err(ConnectError::Timeout);
                }
            }
        }
    };
    match res {
        Ok(h) => Ok((h, waiting)),
        Err(e) => Err(match failure.lock().expect("lock").take() {
            Some(HostKeyFailure::Changed(i)) => ConnectError::HostKeyChanged(Box::new(i)),
            Some(HostKeyFailure::Revoked(i)) => ConnectError::HostKeyRevoked(Box::new(i)),
            Some(HostKeyFailure::Rejected) => ConnectError::HostKeyRejected,
            Some(HostKeyFailure::Io(m)) => ConnectError::Protocol(m),
            None => ConnectError::Protocol(e.to_string()),
        }),
    }
}

/// Say which hop failed (the host key dialogs already name the host themselves).
fn in_hop(e: ConnectError, hop: &JumpHop) -> ConnectError {
    let at = format!("{}:{}", hop.host, hop.port);
    match e {
        ConnectError::Network(m) => ConnectError::Network(format!("Jump host {at}: {m}")),
        ConnectError::Protocol(m) => ConnectError::Protocol(format!("Jump host {at}: {m}")),
        ConnectError::AuthFailed { .. } => {
            ConnectError::Protocol(format!("Jump host {at}: authentication failed."))
        }
        ConnectError::NoAuthMethod(m) => ConnectError::Protocol(format!(
            "Jump host {at} accepts only: {}. A password or a keyboard-interactive answer is needed.",
            m.join(", ")
        )),
        other => other,
    }
}

/// Order the host key algorithms so that those already on file for this host come first
/// (like OpenSSH does), otherwise a server offering several key types could be negotiated to a
/// different one than we know and be reported as "changed".
fn preferred_for(known_types: &[String]) -> russh::Preferred {
    use russh::keys::Algorithm;
    fn family(a: &Algorithm) -> String {
        match a {
            Algorithm::Ed25519 => "ssh-ed25519".into(),
            Algorithm::Rsa { .. } => "ssh-rsa".into(),
            Algorithm::Ecdsa { curve } => format!("ecdsa-sha2-{}", curve.as_str()),
            other => other.to_string(),
        }
    }
    let mut p = russh::Preferred::default();
    let mut keys: Vec<Algorithm> = p.key.iter().cloned().collect();
    keys.sort_by_key(|a| !known_types.contains(&family(a))); // stable: known first
    p.key = std::borrow::Cow::Owned(keys);
    p
}

/// The logged-in connection without SFTP: opens shell channels (the built-in terminal). It shares the connection with
/// [`SftpConnection`]; the link ends when the last user of the connection lets go.
#[derive(Clone)]
pub struct Link {
    handle: Arc<Handle<Client>>,
}

impl Link {
    /// A shell with a pseudo-terminal of the given size.
    pub async fn open_shell(
        &self,
        cols: u16,
        rows: u16,
        marker: Option<&str>,
    ) -> Result<russh::Channel<russh::client::Msg>, String> {
        let ch = self
            .handle
            .channel_open_session()
            .await
            .map_err(|e| e.to_string())?;
        // Sent before the shell, without waiting for an answer: a server that does not accept it just ignores it.
        if let Some(m) = marker {
            let _ = ch
                .set_env(false, crate::terminal::context::MARKER_VAR, m)
                .await;
        }
        ch.request_pty(
            true,
            "xterm-256color",
            u32::from(cols.max(1)),
            u32::from(rows.max(1)),
            0,
            0,
            &[],
        )
        .await
        .map_err(|e| e.to_string())?;
        ch.request_shell(true).await.map_err(|e| e.to_string())?;
        Ok(ch)
    }

    pub fn is_closed(&self) -> bool {
        self.handle.is_closed()
    }
}

/// How long a server may take to accept a command.
const COMMAND_WAIT: Duration = Duration::from_secs(15);
/// Folders read at once while walking over SFTP.
const WALK_READS: usize = 8;

impl SftpConnection {
    /// Count the folders of a request one after the other: `du` where a command can be run over this login, else by
    /// walking them over SFTP.
    pub async fn dir_sizes(self: Arc<Self>, job: Arc<Job>) {
        let mut commands = true;
        for i in 0..job.paths.len() {
            if job.cancelled() {
                return;
            }
            let counted = if commands {
                tokio::select! {
                    r = self.du(&job.paths[i]) => r,
                    _ = job.stop.notified() => return,
                    _ = self.forbidden() => None,
                }
            } else {
                None
            };
            match counted {
                Some(Some((bytes, partial))) => job.update(i, |f| {
                    (f.bytes, f.partial, f.done, f.disk) = (bytes, partial, true, true)
                }),
                // `du` gave no total for this one (BusyBox prints none for a folder it may not open): walk it
                Some(None) => self.walk(&job, i).await,
                None => {
                    // no commands here: do not ask again for the next folder
                    commands = false;
                    self.walk(&job, i).await;
                }
            }
        }
    }

    /// `du -skx` over a channel of this login (no new one). `None`: no command can be run, or there is no `du`;
    /// `Some(None)`: `du` ran and gave no total for this folder.
    /// The command ends when its input is closed: on cancel, and on a lost connection (see `dirsize::du_command`).
    async fn du(&self, path: &str) -> Option<Option<(u64, bool)>> {
        if !self.commands_allowed() {
            return None;
        }
        let handle = self.handle.as_ref()?;
        let ch = handle.channel_open_session().await.ok()?;
        let (mut answers, channel) = ch.split();
        // however this function is left (the future may be dropped), the input is closed and the channel with it
        let running = Running(Some(channel));
        let channel = running.0.as_ref()?;
        channel
            .exec(true, crate::dirsize::du_command(path))
            .await
            .ok()?;
        // a server that answers every command with SFTP (ForceCommand) takes these for a broken packet and ends;
        // the command of `du` reads and drops them
        channel.data(&b"\n\n\n\n\n\n\n\n"[..]).await.ok()?;
        let (mut out, mut code, mut ended, mut started) = (Vec::new(), None, false, false);
        while !(ended && code.is_some()) {
            let message = if started {
                answers.wait().await
            } else {
                tokio::time::timeout(COMMAND_WAIT, answers.wait())
                    .await
                    .ok()?
            };
            match message {
                Some(russh::ChannelMsg::Failure) => return None,
                Some(russh::ChannelMsg::Data { data }) if out.len() < 64 * 1024 => {
                    out.extend_from_slice(&data);
                    started = started || crate::dirsize::du_started(&out);
                }
                Some(russh::ChannelMsg::Eof) => ended = true,
                Some(russh::ChannelMsg::ExitStatus { exit_status }) => code = Some(exit_status),
                Some(_) => {}
                None => break,
            }
        }
        // 126 and 127: the shell found no `du` it could run
        if !started || matches!(code, Some(126 | 127)) {
            return None;
        }
        let bytes = crate::dirsize::parse_du(&String::from_utf8_lossy(&out));
        Some(bytes.map(|b| (b, code != Some(0))))
    }

    /// `nvidia-smi` for the monitor, over a channel of this login (none through a system `ssh`).
    pub(crate) async fn start_smi(&self, program: &str) -> SmiWatch {
        let started = match self.handle.as_ref().filter(|_| self.commands_allowed()) {
            Some(h) => tokio::time::timeout(COMMAND_WAIT, SmiWatch::start(h, program))
                .await
                .ok()
                .flatten(),
            None => None,
        };
        started.unwrap_or_else(SmiWatch::unavailable)
    }

    /// Where the walk of a folder does not go, as `du -x`: the mount points of the server.
    async fn skipped_points(&self) -> std::collections::HashSet<String> {
        let mounts = self.read_small("/proc/mounts", 1 << 20).await;
        crate::dirsize::skip_points(mounts.as_deref())
    }

    async fn walk(self: &Arc<Self>, job: &Arc<Job>, i: usize) {
        // the real path: the mount points are compared as the server writes them
        let root = &job.paths[i];
        let root = self
            .sftp
            .canonicalize(root.clone())
            .await
            .unwrap_or_else(|_| root.clone());
        let skip = self.skipped_points().await;
        let mut todo = vec![root];
        let mut reads = tokio::task::JoinSet::new();
        let (mut bytes, mut partial, mut first) = (0u64, false, true);
        let (mut files, mut folders) = (0u64, 0u64);
        loop {
            while reads.len() < WALK_READS {
                let Some(dir) = todo.pop() else {
                    break;
                };
                let conn = self.clone();
                reads.spawn(async move {
                    let r = conn.sftp.read_dir(dir.clone()).await.map(|rd| {
                        rd.map(|e| {
                            let m = e.metadata();
                            (e.file_name(), m.file_type(), m.size.unwrap_or(0))
                        })
                        .collect::<Vec<_>>()
                    });
                    (dir, r)
                });
            }
            let next = tokio::select! {
                r = reads.join_next() => r,
                // dropping the set gives up the reads in flight
                _ = job.stop.notified() => return,
            };
            if job.cancelled() {
                return;
            }
            let Some(Ok((dir, entries))) = next else {
                break;
            };
            match entries {
                Ok(entries) => {
                    for (name, kind, size) in entries {
                        if name == "." || name == ".." {
                            continue;
                        }
                        let path = remote_path::join(&dir, &name);
                        if skip.contains(&path) {
                            continue; // another file system
                        }
                        if kind.is_dir() {
                            folders += 1;
                            todo.push(path);
                        } else if kind.is_file() {
                            files += 1;
                            bytes = bytes.saturating_add(size);
                        }
                    }
                }
                Err(e) if first => return job.fail(i, describe(e)),
                Err(_) if self.is_closed() => return job.fail(i, "Connection to the server lost."),
                Err(_) => partial = true,
            }
            first = false;
            job.update(i, |f| {
                (f.bytes, f.partial) = (bytes, partial);
                (f.files, f.folders) = (Some(files), Some(folders));
            });
        }
        job.update(i, |f| {
            (f.bytes, f.partial, f.done) = (bytes, partial, true);
            (f.files, f.folders) = (Some(files), Some(folders));
        });
    }
}

/// The channel of a running command: dropped, its input is closed, which ends the command.
struct Running(Option<russh::ChannelWriteHalf<russh::client::Msg>>);

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(channel) = self.0.take() {
            if let Ok(rt) = tokio::runtime::Handle::try_current() {
                rt.spawn(async move {
                    let _ = channel.eof().await;
                    let _ = channel.close().await;
                });
            }
        }
    }
}

/// How long one disk may take to answer.
const SPACE_WAIT: Duration = Duration::from_secs(3);

#[derive(Default)]
struct SpaceState {
    channel: Option<SftpSession>,
    /// Mount points that did not answer in this connection.
    silent: std::collections::HashSet<String>,
    devices: Option<(String, space::Devices)>,
}

pub struct SftpConnection {
    /// The russh connection; `None` when SFTP runs through a system `ssh` process (`proc`).
    handle: Option<Arc<Handle<Client>>>,
    proc: Option<super::proc::ProcGuard>,
    pub sftp: SftpSession,
    /// Server-side canonical home directory (`realpath(".")`).
    pub home: String,
    /// Owner of the home directory: the best available guess of "the current user" over SFTP.
    pub home_uid: Option<u32>,
    /// Login name (for readable permission errors).
    pub user: String,
    /// Temporary files that could not be removed (lost link); retried by `cleanup_stale`.
    pub stale: Mutex<Vec<String>>,
    /// A second SFTP channel for small reads (see `light`).
    light: tokio::sync::OnceCell<Option<SftpSession>>,
    /// User and group names of the server (`/etc/passwd`, `/etc/group`), for the owner column.
    names: tokio::sync::Mutex<Names>,
    /// The disk space questions of the monitor (see `disk_space`).
    space: tokio::sync::Mutex<SpaceState>,
    /// Open `/proc` files of the monitor (kept between samples).
    pub(crate) mon: tokio::sync::Mutex<crate::monitor::MonState>,
    /// The task manager of the server: its reading command and the previous sample.
    pub(crate) tasks: tokio::sync::Mutex<crate::tasks_remote::State>,
    /// May commands be run on the server (see `crate::commands`).
    pub(crate) commands: tokio::sync::watch::Sender<bool>,
    /// A command over the login this system `ssh` shares (`ControlMaster`); `None`: it shares none.
    pub(crate) shared: Option<crate::sftp::proc::Shared>,
}

impl SftpConnection {
    pub async fn connect(
        p: ConnectParams,
        interaction: Arc<Interaction>,
    ) -> Result<SftpConnection, ConnectError> {
        match Self::connect_link(p, interaction).await? {
            (_, Ok(c)) => Ok(c),
            (_, Err(e)) => Err(e),
        }
    }

    /// Log in and open SFTP. The login (host key, authentication, jump hosts) is common to everything; a server
    /// without SFTP still gives a [`Link`] that opens shells, and the SFTP error next to it.
    pub async fn connect_link(
        p: ConnectParams,
        interaction: Arc<Interaction>,
    ) -> Result<(Link, Result<SftpConnection, ConnectError>), ConnectError> {
        Self::connect_link_with(p, interaction, true).await
    }

    /// `want_sftp: false`: only log in (SFTP is run by a system `ssh` process); the SFTP part is then an
    /// `SftpUnavailable` that the caller ignores.
    pub async fn connect_link_with(
        p: ConnectParams,
        interaction: Arc<Interaction>,
        want_sftp: bool,
    ) -> Result<(Link, Result<SftpConnection, ConnectError>), ConnectError> {
        let first = p
            .jumps
            .first()
            .map(|j| (j.host.clone(), j.port))
            .unwrap_or((p.host.clone(), p.port));
        let tcp = tokio::time::timeout(p.connect_timeout, tokio::net::TcpStream::connect(first))
            .await
            .map_err(|_| ConnectError::Timeout)?
            .map_err(|e| ConnectError::Network(e.to_string()))?;
        let _ = tcp.set_nodelay(true);
        let mut stream: Box<dyn Io> = Box::new(tcp);

        // Jump hosts (-J): log in to each one in turn and open a direct-tcpip channel through it to the next node.
        // Every hop is checked against the same known_hosts and asks the same questions; the saved password of the
        // target is NEVER sent to a hop (a hop asks the user for its own password).
        let mut hops: Vec<Handle<Client>> = Vec::new();
        for (n, hop) in p.jumps.iter().enumerate() {
            let (mut h, hop_waiting) = handshake(stream, &hop.host, hop.port, &p, &interaction)
                .await
                .map_err(|e| in_hop(e, hop))?;
            let hop_params = ConnectParams {
                host: hop.host.clone(),
                port: hop.port,
                username: hop.username.clone(),
                password: hop.password.clone(),
                known_hosts: p.known_hosts.clone(),
                connect_timeout: p.connect_timeout,
                key: hop.key.clone(),
                jumps: Vec::new(),
                key_optional: true,
            };
            authenticate(&mut h, &hop_params, &interaction, &hop_waiting)
                .await
                .map_err(|e| in_hop(e, hop))?;
            let (nh, np) = match p.jumps.get(n + 1) {
                Some(next) => (next.host.clone(), next.port),
                None => (p.host.clone(), p.port),
            };
            let ch = tokio::time::timeout(
                p.connect_timeout,
                h.channel_open_direct_tcpip(nh.clone(), u32::from(np), "127.0.0.1", 0),
            )
            .await
            .map_err(|_| ConnectError::Timeout)?
            .map_err(|e| ConnectError::Network(format!("{nh}:{np}: {e}")))?;
            stream = Box::new(ch.into_stream());
            hops.push(h);
        }
        let (mut handle, waiting) = handshake(stream, &p.host, p.port, &p, &interaction).await?;

        authenticate(&mut handle, &p, &interaction, &waiting).await?;
        let handle = Arc::new(handle);
        let link = Link {
            handle: handle.clone(),
        };
        if !want_sftp {
            return Ok((link, Err(ConnectError::SftpUnavailable(String::new()))));
        }
        let sftp = Self::open_sftp(handle, &p.username).await;
        Ok((link, sftp))
    }

    /// Check the host key of the server with the built-in client (the key question, `known_hosts`) WITHOUT logging in.
    /// `Ok(true)`: the key is known and trusted now; `Ok(false)`: this client cannot tell (jump hosts, a server it
    /// cannot negotiate with, the network) and the system ssh has to check the key itself.
    pub async fn preflight_host_key(
        p: &ConnectParams,
        interaction: &Arc<Interaction>,
    ) -> Result<bool, ConnectError> {
        if !p.jumps.is_empty() {
            return Ok(false);
        }
        let Ok(Ok(tcp)) = tokio::time::timeout(
            p.connect_timeout,
            tokio::net::TcpStream::connect((p.host.as_str(), p.port)),
        )
        .await
        else {
            return Ok(false);
        };
        let _ = tcp.set_nodelay(true);
        match handshake(Box::new(tcp), &p.host, p.port, p, interaction).await {
            Ok((h, _)) => {
                let _ = h
                    .disconnect(russh::Disconnect::ByApplication, "", "en")
                    .await;
                Ok(true)
            }
            Err(
                e @ (ConnectError::HostKeyChanged(_)
                | ConnectError::HostKeyRevoked(_)
                | ConnectError::HostKeyRejected),
            ) => Err(e),
            Err(_) => Ok(false),
        }
    }

    async fn open_sftp(
        handle: Arc<Handle<Client>>,
        user: &str,
    ) -> Result<SftpConnection, ConnectError> {
        let proto = |e: &dyn std::fmt::Display| ConnectError::Protocol(e.to_string());
        let mut ch = handle.channel_open_session().await.map_err(|e| proto(&e))?;
        // From here on the login worked: a missing SFTP subsystem is reported separately so that the
        // terminal (a plain ssh shell) can still be used.
        ch.request_subsystem(true, "sftp")
            .await
            .map_err(|e| sftp_unavailable(&e))?;
        // Wait for the server's verdict: otherwise a server without SFTP is only noticed after the
        // SFTP init timeout (10 s).
        loop {
            match tokio::time::timeout(Duration::from_secs(15), ch.wait()).await {
                Ok(Some(russh::ChannelMsg::Success)) => break,
                Ok(Some(russh::ChannelMsg::Failure)) => {
                    return Err(sftp_unavailable(
                        &"the server rejected the sftp subsystem request",
                    ))
                }
                Ok(Some(_)) => continue, // window adjust, banner data, ...
                Ok(None) => return Err(sftp_unavailable(&"the server closed the channel")),
                Err(_) => return Err(sftp_unavailable(&"no reply to the sftp subsystem request")),
            }
        }
        let sftp = SftpSession::new(ch.into_stream())
            .await
            .map_err(|e| sftp_unavailable(&e))?;
        Self::finish(sftp, Some(handle), None, user).await
    }

    /// SFTP over the stdin/stdout of a system `ssh -s … sftp` process.
    pub async fn from_process(
        stream: tokio::io::DuplexStream,
        proc: super::proc::ProcGuard,
        user: &str,
    ) -> Result<SftpConnection, ConnectError> {
        let sftp =
            match tokio::time::timeout(Duration::from_secs(120), SftpSession::new(stream)).await {
                Ok(Ok(s)) => s,
                Ok(Err(e)) => return Err(Self::proc_error(&proc, &e.to_string())),
                Err(_) => return Err(Self::proc_error(&proc, "no answer from ssh")),
            };
        Self::finish(sftp, None, Some(proc), user).await
    }

    fn proc_error(proc: &super::proc::ProcGuard, fallback: &str) -> ConnectError {
        // give ssh a moment to write its reason
        std::thread::sleep(Duration::from_millis(150));
        let t = proc.stderr_tail();
        sftp_unavailable(&if t.is_empty() { fallback.to_owned() } else { t })
    }

    async fn finish(
        sftp: SftpSession,
        handle: Option<Arc<Handle<Client>>>,
        proc: Option<super::proc::ProcGuard>,
        user: &str,
    ) -> Result<SftpConnection, ConnectError> {
        let home = sftp
            .canonicalize(".")
            .await
            .map_err(|e| sftp_unavailable(&e))?;
        let home_uid = sftp.metadata(home.clone()).await.ok().and_then(|m| m.uid);
        Ok(SftpConnection {
            handle,
            proc,
            sftp,
            home,
            home_uid,
            user: user.to_owned(),
            stale: Mutex::new(Vec::new()),
            light: tokio::sync::OnceCell::new(),
            mon: Default::default(),
            tasks: Default::default(),
            commands: tokio::sync::watch::Sender::new(true),
            shared: None,
            names: Default::default(),
            space: Default::default(),
        })
    }

    /// The russh connection (none through a system `ssh` process).
    pub(crate) fn handle(&self) -> Option<&Handle<Client>> {
        self.handle.as_deref()
    }

    /// The shell-capable view of this connection (none when SFTP runs through a system `ssh` process).
    pub fn link(&self) -> Option<Link> {
        self.handle.clone().map(|handle| Link { handle })
    }

    /// The SFTP channel for small reads (`/proc`, `/sys`, the files read by the terminal duplication): a second channel
    /// of the same connection (no new login) that sends ONE read at a time. The channel of the file panel reads ahead
    /// (16 requests in flight), which is the right thing for a download and pure waste for a file of a few hundred
    /// bytes: every small file used to cost about twenty requests. Falls back to the main channel when the server
    /// refuses a second one.
    pub async fn light(&self) -> &SftpSession {
        let l = self.light.get_or_init(|| self.extra_channel()).await;
        l.as_ref().unwrap_or(&self.sftp)
    }

    /// One more SFTP channel on the same connection (no new login): `None` through a system `ssh` process, and when
    /// the server refuses it.
    async fn extra_channel(&self) -> Option<SftpSession> {
        let handle = self.handle.as_ref()?;
        let mut ch = handle.channel_open_session().await.ok()?;
        ch.request_subsystem(true, "sftp").await.ok()?;
        loop {
            match tokio::time::timeout(Duration::from_secs(5), ch.wait()).await {
                Ok(Some(russh::ChannelMsg::Success)) => break,
                Ok(Some(russh::ChannelMsg::Failure)) | Ok(None) | Err(_) => return None,
                Ok(Some(_)) => continue,
            }
        }
        let cfg = russh_sftp::client::Config {
            max_concurrent_reads: 1,
            ..Default::default()
        };
        SftpSession::new_with_config(ch.into_stream(), cfg)
            .await
            .ok()
    }

    /// The disks of the server as cards (see `space`): `/proc`, `/sys` and `statvfs@openssh.com`. `None` when the
    /// server has no `/proc` or not that extension (the screen then has no such block). No command is run.
    ///
    /// `sftp-server` answers one request after the other, so a hung network disk stops the channel that asked. The
    /// questions therefore go over a channel of their own, which is given up (and the disk never asked again) when
    /// there is no answer. Without such a channel (system `ssh`) network disks are not asked at all.
    pub async fn disk_space(&self) -> Option<Vec<Card>> {
        let text = self.read_small("/proc/self/mountinfo", 1 << 20).await?;
        let mut st = self.space.lock().await;
        let mut sized = Vec::new();
        for m in space::parse_mountinfo(&text) {
            if st.silent.contains(&m.path) {
                sized.push((m, None));
                continue;
            }
            if st.channel.is_none() {
                st.channel = self.extra_channel().await;
            }
            if st.channel.is_none() && m.is_network() {
                sized.push((m, None));
                continue;
            }
            let sftp = st.channel.as_ref().unwrap_or(&self.sftp);
            match tokio::time::timeout(SPACE_WAIT, sftp.fs_info(m.path.clone())).await {
                Ok(Ok(Some(s))) => {
                    let unit = if s.fragment_size > 0 {
                        s.fragment_size
                    } else {
                        s.block_size
                    };
                    if let Some(size) =
                        space::size_of(unit, s.blocks, s.blocks_free, s.blocks_avail)
                    {
                        sized.push((m, Some(size)));
                    }
                }
                Ok(Ok(None)) => return None,
                // not for this user (another user's FUSE mount ...): leave it out
                Ok(Err(_)) => {}
                Err(_) => {
                    if let Some(c) = st.channel.take() {
                        let _ = c.close().await;
                    }
                    st.silent.insert(m.path.clone());
                    sized.push((m, None));
                }
            }
        }
        let partitions = self
            .read_small("/proc/partitions", 1 << 20)
            .await
            .unwrap_or_default();
        // the description of the devices is read again only when the disks or the mounts change
        let key = format!("{partitions}{text}");
        if st.devices.as_ref().is_none_or(|(k, _)| *k != key) {
            let d = self.block_devices(&partitions).await;
            st.devices = Some((key, d));
        }
        let mut devices = st.devices.as_ref().map(|d| d.1.clone()).unwrap_or_default();
        for (name, d) in devices.disks.iter_mut() {
            d.2 = self.disk_temp(name).await;
        }
        Some(space::cards(&sized, &devices))
    }

    /// Names in a folder of `/sys` (empty when there is none).
    async fn sys_list(&self, path: &str) -> Vec<String> {
        match self.light().await.read_dir(path.to_string()).await {
            Ok(rd) => rd
                .map(|e| e.file_name())
                .filter(|n| n != "." && n != ".." && !n.contains('/'))
                .collect(),
            Err(_) => Vec::new(),
        }
    }

    async fn block_devices(&self, partitions: &str) -> space::Devices {
        let mut d = space::Devices {
            blocks: space::parse_partitions(partitions),
            ..Default::default()
        };
        // loop and memory devices are never part of a disk
        let names: Vec<String> = d
            .blocks
            .keys()
            .filter(|n| !["loop", "ram", "zram"].iter().any(|p| n.starts_with(p)))
            .take(256)
            .cloned()
            .collect();
        for n in names {
            if n.starts_with("dm-") || n.starts_with("md") {
                let list = self.sys_list(&format!("/sys/class/block/{n}/slaves")).await;
                d.slaves.insert(n.clone(), list);
            }
            if n.starts_with("dm-") {
                let p = format!("/sys/class/block/{n}/dm/name");
                let u = format!("/sys/class/block/{n}/dm/uuid");
                let (name, uuid) = tokio::join!(self.read_small(&p, 512), self.read_small(&u, 512));
                let trim = |x: Option<String>| x.unwrap_or_default().trim().to_owned();
                d.dm.insert(n.clone(), (trim(name), trim(uuid)));
            } else if n.starts_with("md") {
                if let Some(l) = self
                    .read_small(&format!("/sys/class/block/{n}/md/level"), 64)
                    .await
                {
                    d.md_level.insert(n.clone(), l.trim().to_owned());
                }
            }
            let udev = format!("/run/udev/data/b{}", d.blocks[&n].0);
            if let Some(u) = self.read_small(&udev, 16 * 1024).await {
                d.udev.insert(n.clone(), u);
            }
            if d.is_disk(&n) {
                let rot = format!("/sys/block/{n}/queue/rotational");
                let model = format!("/sys/block/{n}/device/model");
                let (rot, model) =
                    tokio::join!(self.read_small(&rot, 64), self.read_small(&model, 256));
                let kind = match rot.as_deref().map(str::trim) {
                    Some("1") => "HDD",
                    Some("0") => "SSD",
                    _ => "",
                };
                let model = model.unwrap_or_default().trim().to_owned();
                d.disks.insert(n.clone(), (kind.to_owned(), model, None));
            }
        }
        for uuid in self.sys_list("/sys/fs/btrfs").await {
            let list = self
                .sys_list(&format!("/sys/fs/btrfs/{uuid}/devices"))
                .await;
            d.btrfs.push(list);
        }
        d
    }

    /// The temperature the kernel shows to everybody (NVMe; SATA with the `drivetemp` module). SMART needs root.
    async fn disk_temp(&self, name: &str) -> Option<i32> {
        let base = format!("/sys/block/{name}/device");
        let entry = self
            .sys_list(&base)
            .await
            .into_iter()
            .find(|e| e.starts_with("hwmon"))?;
        let dir = if entry == "hwmon" {
            let sub = self
                .sys_list(&format!("{base}/hwmon"))
                .await
                .into_iter()
                .next()?;
            format!("{base}/hwmon/{sub}")
        } else {
            format!("{base}/{entry}")
        };
        space::parse_temp(&self.read_small(&format!("{dir}/temp1_input"), 64).await?)
    }

    /// Drop the link without consuming the connection (used when the user cancels everything, and in tests).
    pub async fn disconnect(&self) {
        if let Some(h) = &self.handle {
            let _ = h
                .disconnect(russh::Disconnect::ByApplication, "", "en")
                .await;
        }
        if let Some(p) = &self.proc {
            p.kill();
        }
    }

    pub fn is_closed(&self) -> bool {
        match (&self.handle, &self.proc) {
            (Some(h), _) => h.is_closed(),
            (None, Some(p)) => p.is_dead(),
            (None, None) => true,
        }
    }

    /// Server-side `realpath` (resolves symlinks and `..`).
    pub async fn canonicalize(&self, path: &str) -> Result<String, String> {
        self.sftp.canonicalize(path).await.map_err(describe)
    }

    /// List a directory. Entry types come from `lstat` data; for symlinks the target type is resolved with `stat`.
    pub async fn list_dir(&self, path: &str) -> Result<Vec<DirEntry>, String> {
        let rd = self.sftp.read_dir(path).await.map_err(describe)?;
        let mut out: Vec<DirEntry> = Vec::new();
        for e in rd {
            let m = e.metadata();
            let ft = m.file_type();
            let kind = if ft.is_symlink() {
                EntryKind::Symlink
            } else if ft.is_dir() {
                EntryKind::Dir
            } else if ft.is_file() {
                EntryKind::File
            } else {
                EntryKind::Other
            };
            let name = e.file_name();
            let target_is_dir = if kind == EntryKind::Symlink {
                self.sftp
                    .metadata(remote_path::join(path, &name))
                    .await
                    .ok()
                    .map(|t| t.file_type().is_dir())
            } else {
                None
            };
            out.push(DirEntry {
                name_lossy: name.contains('\u{FFFD}'),
                name,
                kind,
                target_is_dir,
                size: m.size.unwrap_or(0),
                mtime: m.mtime,
                mode: m.permissions,
                uid: m.uid,
                gid: m.gid,
                owner: m.user.clone(),
                group: m.group.clone(),
            });
        }
        self.name_owners(&mut out).await;
        Ok(out)
    }

    /// SFTP (version 3) lists only numeric ids: the names are looked up in `/etc/passwd` and `/etc/group` of the server
    /// (two plain file reads, no command). The tables are read once and again only when an id is not in them (at most
    /// once a minute); a user that only the server's directory service knows (LDAP ...) stays a number.
    async fn name_owners(&self, entries: &mut [DirEntry]) {
        let missing = |n: &Names, entries: &[DirEntry]| {
            entries.iter().any(|e| {
                e.uid.is_some_and(|u| !n.users.contains_key(&u))
                    || e.gid.is_some_and(|g| !n.groups.contains_key(&g))
            })
        };
        let mut n = self.names.lock().await;
        let stale = n
            .loaded
            .is_none_or(|t| t.elapsed() > Duration::from_secs(60));
        if stale && missing(&n, entries) {
            let (p, g) = tokio::join!(
                self.read_small("/etc/passwd", 1 << 20),
                self.read_small("/etc/group", 1 << 20)
            );
            if let Some(p) = p {
                n.users = parse_ids(&p);
            }
            if let Some(g) = g {
                n.groups = parse_ids(&g);
            }
            n.loaded = Some(std::time::Instant::now());
        }
        for e in entries.iter_mut() {
            if e.owner.is_none() {
                e.owner = e.uid.and_then(|u| n.users.get(&u).cloned());
            }
            if e.group.is_none() {
                e.group = e.gid.and_then(|g| n.groups.get(&g).cloned());
            }
        }
    }

    /// Read `/etc/passwd` and `/etc/group` (plain file reads, no command) when they are not loaded yet, are older than a
    /// minute, or `force` says a name was not found in them.
    async fn load_names(&self, force: bool) {
        let mut n = self.names.lock().await;
        let stale = n
            .loaded
            .is_none_or(|t| t.elapsed() > Duration::from_secs(60));
        let forced = force
            && n.loaded
                .is_none_or(|t| t.elapsed() > Duration::from_secs(2));
        if !(stale || forced) {
            return;
        }
        let (p, g) = tokio::join!(
            self.read_small("/etc/passwd", 1 << 20),
            self.read_small("/etc/group", 1 << 20)
        );
        if let Some(p) = p {
            n.users = parse_ids(&p);
        }
        if let Some(g) = g {
            n.groups = parse_ids(&g);
        }
        n.loaded = Some(std::time::Instant::now());
    }

    /// The names of the users and groups of the server (for suggestions in the owner dialog), sorted by name.
    pub async fn id_lists(&self) -> (Vec<(String, u32)>, Vec<(String, u32)>) {
        self.load_names(false).await;
        let n = self.names.lock().await;
        let sorted = |m: &std::collections::HashMap<u32, String>| {
            let mut v: Vec<(String, u32)> = m.iter().map(|(i, n)| (n.clone(), *i)).collect();
            v.sort();
            v
        };
        (sorted(&n.users), sorted(&n.groups))
    }

    /// A user and a group typed by the user (a name or a number; empty = leave as it is) -> ids.
    pub async fn resolve_ids(
        &self,
        user: &str,
        group: &str,
    ) -> Result<(Option<u32>, Option<u32>), String> {
        let find = |m: &std::collections::HashMap<u32, String>, name: &str| {
            m.iter().find(|(_, n)| n.as_str() == name).map(|(i, _)| *i)
        };
        let mut out = [None, None];
        for (slot, (text, is_user)) in [(user, true), (group, false)].into_iter().enumerate() {
            let text = text.trim();
            if text.is_empty() {
                continue;
            }
            if text.chars().all(|c| c.is_ascii_digit()) {
                out[slot] = Some(
                    text.parse::<u32>()
                        .map_err(|_| format!("“{text}” is not a valid number."))?,
                );
                continue;
            }
            let mut id = None;
            for force in [false, true] {
                self.load_names(force).await;
                let n = self.names.lock().await;
                id = find(if is_user { &n.users } else { &n.groups }, text);
                if id.is_some() {
                    break;
                }
            }
            out[slot] = Some(id.ok_or_else(|| {
                format!(
                    "This server has no {} “{text}”. Type another name or a number.",
                    if is_user { "user" } else { "group" }
                )
            })?);
        }
        Ok((out[0], out[1]))
    }

    pub async fn close(self) {
        let _ = self.sftp.close().await;
        if let Some(h) = &self.handle {
            let _ = h
                .disconnect(russh::Disconnect::ByApplication, "", "en")
                .await;
        }
        if let Some(p) = &self.proc {
            p.kill();
        }
    }
}

/// Names of the users / groups of a server, by id.
#[derive(Default)]
pub(crate) struct Names {
    loaded: Option<std::time::Instant>,
    users: std::collections::HashMap<u32, String>,
    groups: std::collections::HashMap<u32, String>,
}

/// `name:x:id:...` lines of `/etc/passwd` or `/etc/group` -> id -> name (the first name of an id wins).
pub(crate) fn parse_ids(text: &str) -> std::collections::HashMap<u32, String> {
    let mut m = std::collections::HashMap::new();
    for l in text.lines() {
        let mut f = l.split(':');
        let (Some(name), Some(_), Some(id)) = (f.next(), f.next(), f.next()) else {
            continue;
        };
        if let (false, Ok(id)) = (
            name.is_empty() || name.starts_with('#'),
            id.trim().parse::<u32>(),
        ) {
            m.entry(id).or_insert_with(|| name.to_string());
        }
    }
    m
}

fn sftp_unavailable(e: &dyn std::fmt::Display) -> ConnectError {
    ConnectError::SftpUnavailable(format!(
        "The server did not provide SFTP: the subsystem is disabled or forbidden for this user ({e}). The terminal works, the file panel is unavailable. SFTP is not available on OpenWrt (dropbear) by default: run “opkg update && opkg install openssh-sftp-server” in the terminal and reconnect."
    ))
}

/// Human readable SFTP error.
pub fn describe(e: russh_sftp::client::error::Error) -> String {
    use russh_sftp::client::error::Error;
    use russh_sftp::protocol::StatusCode;
    match &e {
        Error::Status(s) => match s.status_code {
            StatusCode::NoSuchFile => "No such file or folder.".to_string(),
            StatusCode::PermissionDenied => "No access rights.".to_string(),
            StatusCode::ConnectionLost | StatusCode::NoConnection => {
                "Connection to the server lost.".to_string()
            }
            _ => format!("Server error: {}", s.error_message),
        },
        other => format!("SFTP error: {other}"),
    }
}

async fn authenticate(
    handle: &mut Handle<Client>,
    p: &ConnectParams,
    interaction: &Arc<Interaction>,
    waiting: &Arc<AtomicUsize>,
) -> Result<(), ConnectError> {
    let proto = |e: russh::Error| ConnectError::Protocol(e.to_string());
    let user = p.username.clone();
    let none = handle
        .authenticate_none(user.clone())
        .await
        .map_err(proto)?;
    let mut methods = match none {
        russh::client::AuthResult::Success => return Ok(()),
        russh::client::AuthResult::Failure {
            remaining_methods, ..
        } => remaining_methods,
    };

    // Private key first (when configured). The password policy below is unchanged: it applies only to what the
    // server still offers after the key (a key rejected for good, with no saved password, is reported as such).
    let key_usable = methods.contains(&MethodKind::PublicKey);
    if let Some(k) = p.key.as_ref().filter(|_| key_usable || !p.key_optional) {
        if !key_usable {
            return Err(ConnectError::KeyError(
                "The server does not accept key login (the publickey method is disabled).".into(),
            ));
        }
        let key = load_key(k, interaction, waiting).await?;
        let hash = handle
            .best_supported_rsa_hash()
            .await
            .ok()
            .flatten()
            .flatten();
        let res = handle
            .authenticate_publickey(
                user.clone(),
                russh::keys::PrivateKeyWithHashAlg::new(Arc::new(key), hash),
            )
            .await
            .map_err(proto)?;
        match res {
            russh::client::AuthResult::Success => return Ok(()),
            russh::client::AuthResult::Failure {
                remaining_methods,
                partial_success,
            } => {
                // key + second factor ("partial success") or a saved password as fallback: go on, otherwise stop here
                if !(partial_success || p.password.is_some() || p.key_optional) {
                    return Err(ConnectError::KeyRejected);
                }
                methods = remaining_methods;
            }
        }
    }
    let has = |k: MethodKind| methods.contains(&k);

    if has(MethodKind::Password) {
        let pw = match &p.password {
            Some(pw) => pw.clone(),
            None => {
                let _g = WaitGuard::new(waiting);
                (interaction.prompt)(AuthPrompt {
                    text: format!("Password for {user}@{}:", p.host),
                    echo: false,
                    kind: PromptKind::Password,
                    saved_password_rejected: false,
                })
                .await
                .ok_or(ConnectError::AuthCancelled)?
            }
        };
        // Exactly one attempt. No retry, no fallback to keyboard-interactive with the same password.
        return match handle
            .authenticate_password(user, pw)
            .await
            .map_err(proto)?
        {
            russh::client::AuthResult::Success => Ok(()),
            russh::client::AuthResult::Failure { .. } => Err(ConnectError::AuthFailed {
                saved_password_used: p.password.is_some(),
            }),
        };
    }

    if has(MethodKind::KeyboardInteractive) {
        let mut saved = p.password.clone();
        let mut used_saved = false;
        let mut resp = handle
            .authenticate_keyboard_interactive_start(user.clone(), None)
            .await
            .map_err(proto)?;
        for _round in 0..8 {
            match resp {
                KeyboardInteractiveAuthResponse::Success => return Ok(()),
                KeyboardInteractiveAuthResponse::Failure { .. } => {
                    return Err(ConnectError::AuthFailed {
                        saved_password_used: used_saved,
                    })
                }
                KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => {
                    let mut answers = Vec::with_capacity(prompts.len());
                    for pr in prompts {
                        let kind = classify(&pr.prompt);
                        if kind == PromptKind::Password && saved.is_some() {
                            answers.push(saved.take().expect("checked"));
                            used_saved = true;
                        } else {
                            let _g = WaitGuard::new(waiting);
                            let a = (interaction.prompt)(AuthPrompt {
                                text: pr.prompt.clone(),
                                echo: pr.echo,
                                kind,
                                saved_password_rejected: kind == PromptKind::Password && used_saved,
                            })
                            .await
                            .ok_or(ConnectError::AuthCancelled)?;
                            answers.push(a);
                        }
                    }
                    resp = handle
                        .authenticate_keyboard_interactive_respond(answers)
                        .await
                        .map_err(proto)?;
                }
            }
        }
        return Err(ConnectError::Protocol(
            "too many authentication requests".into(),
        ));
    }

    Err(ConnectError::NoAuthMethod(
        methods
            .iter()
            .map(|m| <&str>::from(m).to_string())
            .collect(),
    ))
}

/// Load the private key. An encrypted key needs its passphrase: the saved one first, then the user is asked
/// (up to three times: decrypting a file is local, no server login attempt is spent).
async fn load_key(
    k: &KeyAuth,
    interaction: &Arc<Interaction>,
    waiting: &Arc<AtomicUsize>,
) -> Result<russh::keys::PrivateKey, ConnectError> {
    use russh::keys::{decode_secret_key, load_secret_key, Error as KeyError};
    // the key is either a file on disk or the text kept in the vault
    let (label, text, path) = match k.data.as_deref().filter(|d| !d.is_empty()) {
        Some(d) => ("stored in the vault".to_string(), Some(d), None),
        None => {
            let p = crate::keyfile::check(&k.path).map_err(ConnectError::KeyError)?;
            (p.display().to_string(), None, Some(p))
        }
    };
    let read = |pass: Option<&str>| match (&text, &path) {
        (Some(d), _) => decode_secret_key(d, pass),
        (None, Some(p)) => load_secret_key(p, pass),
        _ => Err(KeyError::KeyIsEncrypted),
    };
    let encrypted = |e: &KeyError| {
        matches!(e, KeyError::KeyIsEncrypted) || e.to_string().to_lowercase().contains("encrypt")
    };
    match read(None) {
        Ok(key) => return Ok(key),
        Err(e) if !encrypted(&e) => {
            return Err(ConnectError::KeyError(format!(
                "Could not read the key {label}: {e}. OpenSSH and PEM keys are supported (RSA, ECDSA, Ed25519)."
            )))
        }
        Err(_) => {}
    }
    let mut candidate = k.passphrase.clone().filter(|p| !p.is_empty());
    for round in 0..4 {
        if let Some(pass) = candidate.take() {
            if let Ok(key) = read(Some(&pass)) {
                return Ok(key);
            }
        }
        if round == 3 {
            break;
        }
        let _g = WaitGuard::new(waiting);
        let ans = (interaction.prompt)(AuthPrompt {
            text: format!("Passphrase for the key {label}:"),
            echo: false,
            kind: PromptKind::Passphrase,
            saved_password_rejected: round > 0
                || k.passphrase.as_deref().is_some_and(|p| !p.is_empty()),
        })
        .await
        .ok_or(ConnectError::AuthCancelled)?;
        candidate = Some(ans);
    }
    Err(ConnectError::KeyError(format!(
        "Wrong passphrase for the key {label}."
    )))
}

#[cfg(test)]
mod name_tests {
    use super::parse_ids;

    #[test]
    fn passwd_and_group_lines_give_names_by_id() {
        let m = parse_ids(
            "root:x:0:0:root:/root:/bin/bash
# comment
daemon:x:1:1::/usr/sbin:/usr/sbin/nologin
bad line
tester:x:1000:1000:,,,:/home/tester:/bin/bash
root2:x:0:0::/:/bin/sh
:x:5:5
",
        );
        assert_eq!(m[&0], "root", "the first name of an id wins");
        assert_eq!(m[&1], "daemon");
        assert_eq!(m[&1000], "tester");
        assert_eq!(m.len(), 3);
        let g = parse_ids(
            "staff:x:50:tester,root
users:x:100:
",
        );
        assert_eq!((g[&50].as_str(), g[&100].as_str()), ("staff", "users"));
    }
}
