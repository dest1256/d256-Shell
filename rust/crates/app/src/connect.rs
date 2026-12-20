//! Starting a terminal for a host (6(b)): engine choice, host key check, login, PTY. Everything runs in one task on the
//! tokio runtime; the questions for the user (new host key, password, code) go to the window as [`Event::Ask`] and the
//! answer comes back through a oneshot channel, so no thread of the runtime waits for the UI thread.
//!
//! Secrets: the saved password is cloned into this task only (zeroized when dropped) and handed once to the first password
//! request of the TARGET; a password typed by the user is kept only when the user asks to save it.

use d256_core::clone::shq;
use d256_core::paths::DataDirs;
use d256_core::prompt::{PromptKind, classify};
use d256_core::settings::{AutoPasswordMode, Settings};
use d256_core::sshargs::SshArgs;
use d256_core::sshconf::OpenSshTarget;
use d256_core::vault::Server;
use d256_ssh::askpass::AskHandler;
use d256_ssh::openssh::{self, EngineChoice, EnginePref, LaunchInput, PasswordMode};
use d256_ssh::{AuthPrompt, BoxFut, ConnectError, ConnectParams, HostKeyInfo, Interaction, KeyAuth, SshConnection};
use d256_term::{ProcessSpec, Size, TermOptions, TermSession};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc::UnboundedSender, oneshot};

/// Sends events to the window and wakes it up.
#[derive(Clone)]
pub struct Notifier {
    tx: UnboundedSender<Event>,
    repaint: Arc<dyn Fn() + Send + Sync>,
}

impl Notifier {
    /// Events go to `tx`; `repaint` is called after each of them.
    pub fn new(tx: UnboundedSender<Event>, repaint: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self { tx, repaint }
    }

    /// Send an event; `false` when the window no longer listens.
    pub fn send(&self, e: Event) -> bool {
        let sent = self.tx.send(e).is_ok();
        if sent {
            (self.repaint)();
        }
        sent
    }
}
use zeroize::Zeroizing;

/// How long a TCP connect + handshake may take.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

/// What the user is asked.
pub enum Ask {
    /// A host seen for the first time: trust it?
    HostKey(HostKeyInfo, oneshot::Sender<bool>),
    /// Password, code, passphrase ... `None` = the user cancelled.
    Prompt(AuthPrompt, oneshot::Sender<Option<String>>),
}

/// Why a start failed (what the window shows).
#[derive(Debug, Clone)]
pub enum Failure {
    /// Any error with a message for the user.
    Message(String),
    /// The key of the host changed (nothing was sent to it).
    HostKeyChanged(Box<HostKeyInfo>),
    /// The saved password was refused (and was not tried again).
    WrongPassword {
        /// The automatic attempt was made.
        saved_password_used: bool,
    },
    /// The user cancelled a question.
    Cancelled,
}

/// A started terminal.
pub struct Started {
    /// The terminal.
    pub session: Arc<TermSession>,
    /// The built-in engine's connection (kept for the Duplicate question and closed with the tab); `None` for OpenSSH.
    pub conn: Option<Arc<SshConnection>>,
    /// The badge of the tab.
    pub engine: String,
}

/// What a start task reports.
pub enum Event {
    /// A question.
    Ask(Ask),
    /// The engine that is going to be used (known before the login ends).
    Engine(String),
    /// Done.
    Ready(Box<Started>),
    /// Failed.
    Failed(Failure),
}

/// What a start needs. No secret except `password` (zeroized with the request).
pub struct Request {
    /// Host entry.
    pub server: Server,
    /// Settings of the host (folder and host overrides applied).
    pub settings: Settings,
    /// `terminal_engine` of the host.
    pub pref: EnginePref,
    /// Password to use instead of the saved one (typed after "Wrong password").
    pub password: Option<Zeroizing<String>>,
    /// Data folder (known_hosts, run).
    pub dirs: DataDirs,
    /// Our own program (the askpass helper of `ssh`).
    pub exe: PathBuf,
    /// Initial size in cells.
    pub size: Size,
    /// Output to show above the new shell (a copy of a terminal).
    pub prefill: Vec<u8>,
    /// Activation commands of an environment (see `TermSession::env_commands`).
    pub env_commands: Vec<String>,
    /// Lines to type once the shell is ready (a copy of a terminal).
    pub startup: Vec<String>,
}

fn msg(e: &ConnectError) -> Failure {
    match e {
        ConnectError::HostKeyChanged(i) => Failure::HostKeyChanged(i.clone()),
        ConnectError::AuthFailed { saved_password_used } => Failure::WrongPassword {
            saved_password_used: *saved_password_used,
        },
        ConnectError::AuthCancelled | ConnectError::HostKeyRejected => Failure::Cancelled,
        ConnectError::Jump(_, inner) if matches!(**inner, ConnectError::HostKeyChanged(_)) => msg(inner),
        other => Failure::Message(describe(other)),
    }
}

/// A sentence for the user: the message of the error in the interface language (the catalogs of the old version).
pub fn describe(e: &ConnectError) -> String {
    d256_core::i18n::tm(&e.to_string())
}

fn interaction(tx: Notifier) -> Arc<Interaction> {
    let tx2 = tx.clone();
    Arc::new(Interaction {
        confirm_host_key: Box::new(move |info| -> BoxFut<bool> {
            let tx = tx.clone();
            Box::pin(async move {
                let (a, b) = oneshot::channel();
                if !tx.send(Event::Ask(Ask::HostKey(info, a))) {
                    return false;
                }
                b.await.unwrap_or(false)
            })
        }),
        prompt: Box::new(move |p| -> BoxFut<Option<String>> {
            let tx = tx2.clone();
            Box::pin(async move {
                let (a, b) = oneshot::channel();
                if !tx.send(Event::Ask(Ask::Prompt(p, a))) {
                    return None;
                }
                b.await.unwrap_or(None)
            })
        }),
    })
}

/// Start the connection in the background. The returned handle aborts it (the window closed the tab or the user pressed
/// Cancel); dropping the events' receiver ends it as well.
pub fn start(
    rt: &tokio::runtime::Handle,
    req: Request,
    tx: Notifier,
    repaint: Arc<dyn Fn() + Send + Sync>,
) -> tokio::task::AbortHandle {
    rt.spawn(async move {
        let out = run(req, tx.clone(), repaint).await;
        let _ = tx.send(match out {
            Ok(s) => Event::Ready(Box::new(s)),
            Err(f) => Event::Failed(f),
        });
    })
    .abort_handle()
}

async fn run(req: Request, tx: Notifier, repaint: Arc<dyn Fn() + Send + Sync>) -> Result<Started, Failure> {
    let known_hosts = req.dirs.known_hosts();
    let s = &req.server;
    // 1. the engine (starting `ssh -V` takes a moment: off the runtime thread)
    let configured = req.settings.ssh_path.clone();
    let openssh_dir = req.dirs.openssh();
    let probe = tokio::task::spawn_blocking(move || openssh::probe(Some(&configured), &openssh_dir))
        .await
        .map_err(|e| Failure::Message(e.to_string()))?;
    let choice = openssh::choose_engine(req.pref, probe, req.settings.auto_password)
        .map_err(|e| Failure::Message(d256_core::i18n::tm(&e.to_string())))?;
    let label = choice.label();
    let _ = tx.send(Event::Engine(label.clone()));

    // 2. what to log in with
    let args =
        SshArgs::parse(s.ssh_extra_args.as_deref().unwrap_or("")).map_err(|e| Failure::Message(e.to_string()))?;
    let saved: Option<Zeroizing<String>> = match (&req.password, s.password.is_empty(), req.settings.auto_password) {
        (Some(p), _, _) => Some(p.clone()),
        (None, false, m) if m != AutoPasswordMode::Off => Some(Zeroizing::new(s.password.clone())),
        _ => None,
    };
    let key = if !s.key_data.is_empty() {
        Some(KeyAuth {
            path: String::new(),
            passphrase: (!s.key_passphrase.is_empty()).then(|| s.key_passphrase.clone()),
            data: Some(s.key_data.clone()),
        })
    } else {
        s.key_path.clone().filter(|p| !p.is_empty()).map(|path| KeyAuth {
            path,
            passphrase: (!s.key_passphrase.is_empty()).then(|| s.key_passphrase.clone()),
            data: None,
        })
    };
    let params = |pw: Option<String>| ConnectParams {
        host: s.host.clone(),
        port: s.port,
        username: s.username.clone(),
        password: pw,
        known_hosts: known_hosts.clone(),
        connect_timeout: CONNECT_TIMEOUT,
        key: key.clone(),
        jumps: args.jumps.clone(),
    };
    let ask = interaction(tx.clone());
    let opts = TermOptions {
        size: req.size,
        scrollback: req.settings.scrollback as usize,
        cursor: crate::terminal_view::CursorKind::from_setting(&req.settings.cursor_style).shape(),
        prefill: req.prefill.clone(),
        env_commands: req.env_commands.clone(),
        ..TermOptions::default()
    };
    let rp = repaint.clone();
    let repaint_fn = move || rp();
    let mut startup = req.startup.clone();
    if let Some(dir) = s.initial_dir.as_deref().filter(|d| !d.is_empty())
        && startup.is_empty()
    {
        startup.push(format!("cd {}", shq(dir)));
    }

    match choice {
        EngineChoice::Builtin { .. } => {
            let conn = SshConnection::connect(params(saved.as_ref().map(|p| p.to_string())), ask)
                .await
                .map_err(|e| msg(&e))?;
            let session = TermSession::start(&conn, opts, repaint_fn).await.map_err(|e| msg(&e))?;
            let session = Arc::new(session);
            if !startup.is_empty() {
                session.type_startup(startup);
            }
            Ok(Started {
                session,
                conn: Some(Arc::new(conn)),
                engine: label,
            })
        }
        EngineChoice::OpenSsh { client, mode } => {
            // the host keys are checked by us (the same questions and the same known_hosts as Built-in); `ssh` never asks
            let secrets = SshConnection::check_host_keys(params(None), ask.clone())
                .await
                .map_err(|e| msg(&e))?;
            let target = OpenSshTarget {
                user: s.username.clone(),
                host: s.host.clone(),
                port: s.port,
                key_path: s.key_path.clone().filter(|p| !p.is_empty()),
                known_hosts: known_hosts.to_string_lossy().into_owned(),
                control: None,
            };
            let who = format!("{}@{}", s.username, s.host);
            let saved_cell = Arc::new(std::sync::Mutex::new(saved.clone()));
            let tx2 = tx.clone();
            let who2 = who.clone();
            let handler: AskHandler = Arc::new(move |prompt: String| {
                let (tx, saved, who) = (tx2.clone(), saved_cell.clone(), who2.clone());
                Box::pin(async move {
                    let kind = classify(&prompt);
                    // the saved password goes (once) to the question of the target only
                    if kind == PromptKind::Password {
                        let subject = d256_core::expect::prompt_subject(&prompt);
                        if subject.as_deref().is_none_or(|x| x == who)
                            && let Some(p) = saved.lock().unwrap_or_else(|e| e.into_inner()).take()
                        {
                            return Some(p);
                        }
                    }
                    let (a, b) = oneshot::channel();
                    let p = AuthPrompt {
                        text: prompt,
                        echo: false,
                        kind,
                        saved_password_rejected: false,
                    };
                    if !tx.send(Event::Ask(Ask::Prompt(p, a))) {
                        return None;
                    }
                    b.await.ok().flatten().map(Zeroizing::new)
                })
            });
            let l = openssh::launch(&LaunchInput {
                client: &client,
                target: &target,
                args: &args,
                run_dir: &req.dirs.run(),
                exe: &req.exe,
                mode,
                ask: handler,
                hop_secrets: Some(secrets.clone()),
                ascii_paths: cfg!(windows),
            })
            .map_err(|e| Failure::Message(e.to_string()))?;
            let expect: Option<d256_term::ExpectSource> = (l.mode == PasswordMode::Expect).then(|| {
                Box::new(openssh::expect_source(saved.clone(), who, Some(secrets.clone()))) as d256_term::ExpectSource
            });
            let session = TermSession::start_process(
                ProcessSpec {
                    program: l.program.to_string_lossy().into_owned(),
                    args: l.args,
                    env: l.env,
                    cwd: None,
                    keep: l.keep,
                    expect,
                },
                opts,
                repaint_fn,
            )
            .map_err(|e| Failure::Message(e.to_string()))?;
            let session = Arc::new(session);
            if !startup.is_empty() {
                session.type_startup(startup);
            }
            Ok(Started {
                session,
                conn: None,
                engine: label,
            })
        }
    }
}

/// The engine setting of a host: `terminal_engine`.
pub fn pref_of(value: &str) -> EnginePref {
    match value {
        "openssh" => EnginePref::OpenSsh,
        "builtin" => EnginePref::Builtin,
        _ => EnginePref::Auto,
    }
}
