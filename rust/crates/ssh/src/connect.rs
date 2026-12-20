//! SSH connection: TCP -> handshake (host key checked against `known_hosts`) -> authentication.
//! Port of the connection part of the old core (`sftp/conn.rs`) without the SFTP subsystem: the same authentication
//! order, texts and limits.
//!
//! Authentication policy (production safety): at most ONE automatic attempt with the saved password.
//! A wrong password is never retried automatically (fail2ban / account lockout); any further or unusual
//! prompt (2FA, second password request) goes to the user through [`Interaction::prompt`].
use d256_core::known_hosts::{self, Verdict};
use d256_core::prompt::{PromptKind, classify};
use d256_core::sshargs::JumpSpec;
use russh::MethodKind;
use russh::client::{self, Handle, Handler, KeyboardInteractiveAuthResponse};
use russh::keys::{HashAlg, PublicKey};
use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zeroize::Zeroizing;

/// Keepalive of the old core: a request every 30 s, the connection is dropped after 4 unanswered ones.
pub const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(30);
/// See [`KEEPALIVE_INTERVAL`].
pub const KEEPALIVE_MAX: usize = 4;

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
    /// `-J` chain, first hop first (empty = a direct connection). Jump hosts are logged in with the key of the target
    /// (public-key login sends no secret) and with prompts; the saved password of the target is NEVER sent to them.
    pub jumps: Vec<JumpSpec>,
}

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
    /// The connection was established but is gone now (the keepalive got no answers, the server closed it).
    ConnectionLost,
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
    /// The connection to a jump host failed (host `host:port`, the reason).
    Jump(String, Box<ConnectError>),
}

impl ConnectError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Timeout => "timeout",
            Self::ConnectionLost => "connection_lost",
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
            Self::Jump(_, e) => e.code(),
        }
    }
}

impl std::fmt::Display for ConnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Timeout => write!(f, "The server does not respond (timeout exceeded)."),
            Self::ConnectionLost => write!(f, "Connection to the server lost."),
            Self::Network(e) => write!(f, "Could not connect: {e}"),
            Self::HostKeyChanged(i) => write!(
                f,
                "WARNING: the server key {} changed! A man-in-the-middle attack is possible. The connection was not made.",
                i.host
            ),
            Self::HostKeyRevoked(i) => write!(
                f,
                "Server key {} revoked (@revoked). The connection was not made.",
                i.host
            ),
            Self::HostKeyRejected => write!(f, "The server key was not accepted. The connection was cancelled."),
            Self::AuthFailed {
                saved_password_used: true,
            } => write!(f, "Wrong password (or login is not allowed for this user)."),
            Self::AuthFailed { .. } => write!(f, "Login failed: the credentials were rejected."),
            Self::AuthCancelled => write!(f, "Login cancelled."),
            Self::KeyError(m) => f.write_str(m),
            Self::KeyRejected => write!(
                f,
                "The server did not accept the private key. Check that the matching public key is added to ~/.ssh/authorized_keys of this user on the server."
            ),
            Self::NoAuthMethod(m) => write!(
                f,
                "The server does not support password login (available: {}).",
                m.join(", ")
            ),
            Self::Protocol(e) => write!(f, "SSH protocol error: {e}"),
            Self::Jump(h, e) => write!(f, "Jump host {h}: {e}"),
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

pub struct Client {
    host: String,
    port: u16,
    known_hosts: PathBuf,
    interaction: Arc<Interaction>,
    failure: Arc<Mutex<Option<HostKeyFailure>>>,
    waiting_for_user: Arc<AtomicUsize>,
    remote_forwards: RemoteForwards,
}

/// `-R` forwards of this connection: the port the server listens on -> where to connect on this side.
pub type RemoteForwards = Arc<Mutex<HashMap<u32, (String, u16)>>>;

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
        let set = |f: HostKeyFailure| *self.failure.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
        let russh::keys::PublicKeyOrCertificate::PublicKey { key, .. } = server_public_key else {
            set(HostKeyFailure::Io("host certificates are not supported".into()));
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
        let verdict = match known_hosts::check_file(&self.known_hosts, &self.host, self.port, &key_type, &key_b64) {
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
                if let Err(e) = known_hosts::add(&self.known_hosts, &self.host, self.port, &key_type, &key_b64) {
                    set(HostKeyFailure::Io(format!("could not write known_hosts: {e}")));
                    return Ok(false);
                }
                Ok(true)
            }
        }
    }

    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: russh::Channel<client::Msg>,
        _connected_address: &str,
        connected_port: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: client::ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        let dest = self
            .remote_forwards
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&connected_port)
            .cloned();
        match dest {
            Some((host, port)) => {
                reply.accept().await;
                crate::forward::serve_remote(channel, host, port);
            }
            None => {
                reply
                    .reject(russh::ChannelOpenFailure::AdministrativelyProhibited)
                    .await
            }
        }
        Ok(())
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

pub struct SshConnection {
    /// The russh handle (channels of the terminal, SFTP and monitor are opened from it).
    pub handle: Arc<Handle<Client>>,
    /// Handles of the jump hosts the connection runs through (kept alive as long as this connection).
    pub(crate) _jumps: Vec<Arc<Handle<Client>>>,
    /// `-R` forwards of this connection (see [`crate::forward`]).
    pub(crate) remote_forwards: RemoteForwards,
    /// Our end of the TCP connection (the server shows it to the shell as the client port in `SSH_CONNECTION`); `None`
    /// through jump hosts, where the target sees the port of the last hop instead.
    pub local_port: Option<u16>,
    /// Login name.
    pub user: String,
    /// Host and port as given.
    pub host: String,
    /// See `host`.
    pub port: u16,
}

impl SshConnection {
    /// Connect and log in (through the jump hosts of `p.jumps`, if any).
    pub async fn connect(p: ConnectParams, interaction: Arc<Interaction>) -> Result<SshConnection, ConnectError> {
        let (prev, held) = connect_hops(&p, &interaction, &Arc::new(HopSecrets::default())).await?;
        let (handle, remote_forwards, local_port) = connect_one(prev.as_deref(), &p, &interaction, true).await?;
        let mut held = held;
        if let Some(pv) = prev {
            held.push(pv);
        }
        Ok(SshConnection {
            handle: Arc::new(handle),
            _jumps: held,
            remote_forwards,
            local_port,
            user: p.username,
            host: p.host,
            port: p.port,
        })
    }

    /// Only check the host keys (unknown key: the same dialog; changed key: the same error) of the hops and of the
    /// target without logging in to the target, then close. The OpenSSH engine runs this before it starts `ssh`, so the
    /// questions and the `known_hosts` file are the same for both engines (`ssh` itself is told never to ask).
    /// The hops have to log in (the next host key is read through them), the target does not.
    pub async fn check_host_keys(
        p: ConnectParams,
        interaction: Arc<Interaction>,
    ) -> Result<Arc<HopSecrets>, ConnectError> {
        let secrets = Arc::new(HopSecrets::default());
        let (prev, _held) = connect_hops(&p, &interaction, &secrets).await?;
        let (handle, _, _) = connect_one(prev.as_deref(), &p, &interaction, false).await?;
        let _ = handle.disconnect(russh::Disconnect::ByApplication, "", "en").await;
        Ok(secrets)
    }

    /// Whether the connection is gone (keepalive failed, the server closed it). Reconnecting is a new `connect`.
    pub fn is_closed(&self) -> bool {
        self.handle.is_closed()
    }

    /// Open a session channel (shell, exec or subsystem is requested on it by the caller).
    pub async fn open_session(&self) -> Result<russh::Channel<client::Msg>, ConnectError> {
        self.handle.channel_open_session().await.map_err(|e| {
            if self.handle.is_closed() {
                ConnectError::ConnectionLost
            } else {
                ConnectError::Protocol(e.to_string())
            }
        })
    }

    /// Say goodbye to the server.
    pub async fn disconnect(&self) {
        let _ = self.handle.disconnect(russh::Disconnect::ByApplication, "", "en").await;
    }
}

/// Passwords typed for jump hosts during the host key check, kept only in memory (zeroized when dropped) so that the
/// OpenSSH started right after it does not ask for them a second time. Each password is handed out once, and only to a
/// question of the form `user@host's password:` for the same `user@host`. Codes and passphrases are never kept.
#[derive(Default)]
pub struct HopSecrets {
    map: Mutex<HashMap<String, Zeroizing<String>>>,
}

impl std::fmt::Debug for HopSecrets {
    // never prints the secrets
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let n = self.map.lock().unwrap_or_else(|e| e.into_inner()).len();
        write!(f, "HopSecrets({n} kept)")
    }
}

impl HopSecrets {
    pub(crate) fn put(&self, user: &str, host: &str, secret: &str) {
        let mut m = self.map.lock().unwrap_or_else(|e| e.into_inner());
        m.insert(format!("{user}@{host}"), Zeroizing::new(secret.to_owned()));
    }

    /// The saved answer for a question of `ssh` ("tester@hop's password: "), if there is one; it is removed.
    pub fn take_for_prompt(&self, prompt: &str) -> Option<Zeroizing<String>> {
        let who = prompt
            .trim()
            .trim_end_matches(':')
            .trim_end()
            .strip_suffix("'s password")?;
        self.map.lock().unwrap_or_else(|e| e.into_inner()).remove(who.trim())
    }

    /// Is there nothing kept?
    pub fn is_empty(&self) -> bool {
        self.map.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
    }
}

/// An interaction that passes everything on and keeps the passwords typed for `user@host`.
fn recording(inner: &Arc<Interaction>, secrets: &Arc<HopSecrets>, user: &str, host: &str) -> Arc<Interaction> {
    let (i1, i2) = (inner.clone(), inner.clone());
    let (secrets, user, host) = (secrets.clone(), user.to_owned(), host.to_owned());
    Arc::new(Interaction {
        confirm_host_key: Box::new(move |info| (i1.confirm_host_key)(info)),
        prompt: Box::new(move |p| {
            let (kind, fut) = (p.kind, (i2.prompt)(p));
            let (secrets, user, host) = (secrets.clone(), user.clone(), host.clone());
            Box::pin(async move {
                let a = fut.await;
                if let (PromptKind::Password, Some(a)) = (kind, &a) {
                    secrets.put(&user, &host, a);
                }
                a
            })
        }),
    })
}

/// Log in to every jump host of `p.jumps`; returns the last hop (the way to the target) and all earlier ones to keep alive.
async fn connect_hops(
    p: &ConnectParams,
    interaction: &Arc<Interaction>,
    secrets: &Arc<HopSecrets>,
) -> Result<(Option<Arc<Handle<Client>>>, Vec<Arc<Handle<Client>>>), ConnectError> {
    let mut held: Vec<Arc<Handle<Client>>> = Vec::new();
    let mut prev: Option<Arc<Handle<Client>>> = None;
    for j in &p.jumps {
        let mut hop = ConnectParams {
            host: j.host.clone(),
            port: j.port,
            username: j.user.clone().unwrap_or_else(|| p.username.clone()),
            password: None,
            known_hosts: p.known_hosts.clone(),
            connect_timeout: p.connect_timeout,
            key: p.key.clone(),
            jumps: Vec::new(),
        };
        let rec = recording(interaction, secrets, &hop.username, &j.host);
        let mut res = connect_one(prev.as_deref(), &hop, &rec, true).await;
        if matches!(res, Err(ConnectError::KeyRejected | ConnectError::KeyError(_))) && hop.key.is_some() {
            // the key of the target does not work on this hop: ask the user instead
            hop.key = None;
            res = connect_one(prev.as_deref(), &hop, &rec, true).await;
        }
        let (h, _, _) = res.map_err(|e| match e {
            ConnectError::HostKeyChanged(_) | ConnectError::HostKeyRevoked(_) | ConnectError::HostKeyRejected => e,
            e => ConnectError::Jump(format!("{}:{}", j.host, j.port), Box::new(e)),
        })?;
        let h = Arc::new(h);
        if let Some(pv) = prev.replace(h) {
            held.push(pv);
        }
    }
    Ok((prev, held))
}

/// One connection: over TCP, or (a jump) through a `direct-tcpip` channel of the previous hop.
async fn connect_one(
    via: Option<&Handle<Client>>,
    p: &ConnectParams,
    interaction: &Arc<Interaction>,
    login: bool,
) -> Result<(Handle<Client>, RemoteForwards, Option<u16>), ConnectError> {
    match via {
        None => {
            let tcp = tokio::time::timeout(
                p.connect_timeout,
                tokio::net::TcpStream::connect((p.host.as_str(), p.port)),
            )
            .await
            .map_err(|_| ConnectError::Timeout)?
            .map_err(|e| ConnectError::Network(e.to_string()))?;
            let _ = tcp.set_nodelay(true);
            let local = tcp.local_addr().ok().map(|a| a.port());
            let (h, rf) = establish(tcp, p, interaction, login).await?;
            Ok((h, rf, local))
        }
        Some(h) => {
            let ch = tokio::time::timeout(
                p.connect_timeout,
                h.channel_open_direct_tcpip(p.host.clone(), u32::from(p.port), "127.0.0.1", 0),
            )
            .await
            .map_err(|_| ConnectError::Timeout)?
            .map_err(|e| {
                ConnectError::Network(format!(
                    "the jump host could not open a connection to {}:{} ({e})",
                    p.host, p.port
                ))
            })?;
            let (h, rf) = establish(ch.into_stream(), p, interaction, login).await?;
            Ok((h, rf, None))
        }
    }
}

/// Handshake (host key checked against `known_hosts`) and login over any byte stream.
async fn establish<S>(
    stream: S,
    p: &ConnectParams,
    interaction: &Arc<Interaction>,
    login: bool,
) -> Result<(Handle<Client>, RemoteForwards), ConnectError>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let known = known_hosts::known_key_types(&p.known_hosts, &p.host, p.port);
    let config = Arc::new(client::Config {
        keepalive_interval: Some(KEEPALIVE_INTERVAL),
        keepalive_max: KEEPALIVE_MAX,
        preferred: preferred_for(&known),
        ..Default::default()
    });
    let failure = Arc::new(Mutex::new(None));
    let waiting = Arc::new(AtomicUsize::new(0));
    let remote_forwards: RemoteForwards = Arc::new(Mutex::new(HashMap::new()));
    let handler = Client {
        host: p.host.clone(),
        port: p.port,
        known_hosts: p.known_hosts.clone(),
        interaction: interaction.clone(),
        failure: failure.clone(),
        waiting_for_user: waiting.clone(),
        remote_forwards: remote_forwards.clone(),
    };

    // Handshake with a watchdog that does not count time spent waiting for the user.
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
    let mut handle = match res {
        Ok(h) => h,
        Err(e) => {
            let f = failure.lock().unwrap_or_else(|e| e.into_inner()).take();
            return Err(match f {
                Some(HostKeyFailure::Changed(i)) => ConnectError::HostKeyChanged(Box::new(i)),
                Some(HostKeyFailure::Revoked(i)) => ConnectError::HostKeyRevoked(Box::new(i)),
                Some(HostKeyFailure::Rejected) => ConnectError::HostKeyRejected,
                Some(HostKeyFailure::Io(m)) => ConnectError::Protocol(m),
                None => ConnectError::Protocol(e.to_string()),
            });
        }
    };
    if login {
        authenticate(&mut handle, p, interaction, &waiting).await?;
    }
    Ok((handle, remote_forwards))
}

async fn authenticate(
    handle: &mut Handle<Client>,
    p: &ConnectParams,
    interaction: &Arc<Interaction>,
    waiting: &Arc<AtomicUsize>,
) -> Result<(), ConnectError> {
    let proto = |e: russh::Error| ConnectError::Protocol(e.to_string());
    let user = p.username.clone();
    let none = handle.authenticate_none(user.clone()).await.map_err(proto)?;
    let mut methods = match none {
        russh::client::AuthResult::Success => return Ok(()),
        russh::client::AuthResult::Failure { remaining_methods, .. } => remaining_methods,
    };

    // Private key first (when configured). The password policy below is unchanged: it applies only to what the
    // server still offers after the key (a key rejected for good, with no saved password, is reported as such).
    if let Some(k) = &p.key {
        if !methods.contains(&MethodKind::PublicKey) {
            return Err(ConnectError::KeyError(
                "The server does not accept key login (the publickey method is disabled).".into(),
            ));
        }
        let key = load_key(k, interaction, waiting).await?;
        let hash = handle.best_supported_rsa_hash().await.ok().flatten().flatten();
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
                if !(partial_success || p.password.is_some()) {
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
        return match handle.authenticate_password(user, pw).await.map_err(proto)? {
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
                    });
                }
                KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => {
                    let mut answers = Vec::with_capacity(prompts.len());
                    for pr in prompts {
                        let kind = classify(&pr.prompt);
                        if kind == PromptKind::Password && saved.is_some() {
                            answers.push(saved.take().unwrap_or_default());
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
        return Err(ConnectError::Protocol("too many authentication requests".into()));
    }

    Err(ConnectError::NoAuthMethod(
        methods.iter().map(|m| <&str>::from(m).to_string()).collect(),
    ))
}

/// Load the private key. An encrypted key needs its passphrase: the saved one first, then the user is asked
/// (up to three times: decrypting a file is local, no server login attempt is spent).
async fn load_key(
    k: &KeyAuth,
    interaction: &Arc<Interaction>,
    waiting: &Arc<AtomicUsize>,
) -> Result<russh::keys::PrivateKey, ConnectError> {
    use russh::keys::{Error as KeyError, decode_secret_key, load_secret_key};
    // the key is either a file on disk or the text kept in the vault
    let (label, text, path) = match k.data.as_deref().filter(|d| !d.is_empty()) {
        Some(d) => ("stored in the vault".to_string(), Some(d), None),
        None => {
            let p = d256_core::keyfile::check(&k.path).map_err(ConnectError::KeyError)?;
            (p.display().to_string(), None, Some(p))
        }
    };
    let read = |pass: Option<&str>| match (&text, &path) {
        (Some(d), _) => decode_secret_key(d, pass),
        (None, Some(p)) => load_secret_key(p, pass),
        _ => Err(KeyError::KeyIsEncrypted),
    };
    let encrypted =
        |e: &KeyError| matches!(e, KeyError::KeyIsEncrypted) || e.to_string().to_lowercase().contains("encrypt");
    match read(None) {
        Ok(key) => return Ok(key),
        Err(e) if !encrypted(&e) => {
            return Err(ConnectError::KeyError(format!(
                "Could not read the key {label}: {e}. OpenSSH and PEM keys are supported (RSA, ECDSA, Ed25519)."
            )));
        }
        Err(_) => {}
    }
    let mut candidate = k.passphrase.clone().filter(|p| !p.is_empty());
    for round in 0..4 {
        if let Some(pass) = candidate.take()
            && let Ok(key) = read(Some(&pass))
        {
            return Ok(key);
        }
        if round == 3 {
            break;
        }
        let _g = WaitGuard::new(waiting);
        let ans = (interaction.prompt)(AuthPrompt {
            text: format!("Passphrase for the key {label}:"),
            echo: false,
            kind: PromptKind::Passphrase,
            saved_password_rejected: round > 0 || k.passphrase.as_deref().is_some_and(|p| !p.is_empty()),
        })
        .await
        .ok_or(ConnectError::AuthCancelled)?;
        candidate = Some(ans);
    }
    Err(ConnectError::KeyError(format!("Wrong passphrase for the key {label}.")))
}
