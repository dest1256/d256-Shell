//! A terminal session: a PTY + shell channel of an SSH connection, pumped into a [`Screen`] by a tokio task.

use crate::screen::{Proxy, Screen, Shared, Size};
use alacritty_terminal::event_loop::{EventLoopSender, Msg as Msg2};
use alacritty_terminal::vte::ansi::CursorShape;
use d256_core::clone::EnvTracker;
use d256_ssh::{ConnectError, SshConnection};
use russh::ChannelMsg;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

/// What the terminal is doing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionState {
    /// The shell is running.
    Running,
    /// The shell ended (exit code when the server told it).
    Exited(Option<u32>),
    /// The connection was lost; the text is the message for the user.
    Lost(String),
}

/// Parameters of a new terminal.
#[derive(Debug, Clone)]
pub struct TermOptions {
    /// Initial size in cells.
    pub size: Size,
    /// Lines of scrollback (`scrollback` setting).
    pub scrollback: usize,
    /// Cursor shape the screen starts with (`cursor_style`).
    pub cursor: CursorShape,
    /// `TERM` sent with the pty request.
    pub term: String,
    /// Output shown above the new shell (a copy of a terminal: see [`TermSession::snapshot`]).
    pub prefill: Vec<u8>,
    /// Activation commands of an environment that the terminal this one was copied from had (see [`TermSession::env_commands`]).
    pub env_commands: Vec<String>,
}

impl Default for TermOptions {
    fn default() -> Self {
        Self {
            size: Size { cols: 80, rows: 24 },
            scrollback: 10_000,
            cursor: CursorShape::Beam,
            term: "xterm-256color".into(),
            prefill: Vec::new(),
            env_commands: Vec::new(),
        }
    }
}

/// How much output is fed to the screen under one lock.
const BATCH: usize = 64 * 1024;

/// Where the password of the expect mode is written.
enum Typer {
    /// Straight into the master side of the PTY (Unix).
    #[cfg(unix)]
    Direct(std::fs::File),
    /// Through the write queue of the event loop.
    Loop(EventLoopSender),
}

impl Typer {
    /// Write `bytes` (which are wiped by the caller afterwards).
    fn type_in(&self, bytes: &[u8]) {
        match self {
            #[cfg(unix)]
            Typer::Direct(f) => {
                use std::io::Write;
                let (mut f, mut left) = (f, bytes);
                let start = std::time::Instant::now();
                // the master is non-blocking: a few bytes go in at once, but be patient with a full queue
                while !left.is_empty() && start.elapsed() < std::time::Duration::from_secs(2) {
                    match f.write(left) {
                        Ok(0) => break,
                        Ok(n) => left = &left[n..],
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(std::time::Duration::from_millis(5));
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(_) => break,
                    }
                }
            }
            Typer::Loop(tx) => {
                let _ = tx.send(Msg2::Input(std::borrow::Cow::Owned(bytes.to_vec())));
            }
        }
    }
}

/// Jump hosts and the target: at most this many answers per session.
const MAX_ANSWERS: usize = 8;

/// The watcher of the "expect" mode: types the saved password once, only when [`d256_core::expect::Expect`] says it is safe.
fn spawn_expect(
    mut source: ExpectSource,
    screen: Arc<Mutex<Screen>>,
    shared: Arc<Shared>,
    typer: Typer,
    typed: Arc<std::sync::atomic::AtomicBool>,
) {
    use d256_core::expect::Expect;
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};
    std::thread::spawn(move || {
        let mut e = Expect::new(Instant::now());
        let mut injected = 0;
        loop {
            std::thread::sleep(Duration::from_millis(40));
            let now = Instant::now();
            if typed.load(Ordering::Relaxed) {
                e.on_user_input();
            }
            if e.is_finished(now) || shared.exit.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
                return;
            }
            let line = screen.lock().unwrap_or_else(|e| e.into_inner()).cursor_line_text();
            e.observe(&line, shared.wakeups.load(Ordering::Relaxed), now);
            if e.should_inject(now) {
                // a prompt that may not be answered (not the target, not a known hop) is left to the user for good
                let Some(pw) = source(&line) else {
                    return;
                };
                e.mark_injected();
                let mut b = zeroize::Zeroizing::new(Vec::with_capacity(pw.len() + 1));
                b.extend_from_slice(pw.as_bytes());
                b.push(b'\r');
                typer.type_in(&b);
                injected += 1;
                if injected >= MAX_ANSWERS {
                    return;
                }
                e.rearm(Instant::now());
            }
        }
    });
}

/// The next message of the channel if it is already there, without waiting (`None` = nothing yet).
fn try_wait(channel: &mut russh::Channel<russh::client::Msg>) -> Option<Option<ChannelMsg>> {
    use std::task::{Context, Poll, Waker};
    let mut fut = std::pin::pin!(channel.wait());
    let mut cx = Context::from_waker(Waker::noop());
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(m) => Some(m),
        Poll::Pending => None,
    }
}

/// A program to run on a local PTY (the OpenSSH `ssh`).
pub struct ProcessSpec {
    /// The program.
    pub program: String,
    /// Its arguments.
    pub args: Vec<String>,
    /// Extra environment variables (secrets never go here).
    pub env: Vec<(String, String)>,
    /// Working folder.
    pub cwd: Option<std::path::PathBuf>,
    /// Kept alive until the process ends (generated config file, askpass bridge).
    pub keep: Vec<Box<dyn std::any::Any + Send>>,
    /// The "expect" mode (OpenSSH older than 8.4): called with the line of the cursor when it looks like an account
    /// password prompt and it is safe to answer (see [`d256_core::expect`]); returns the password to type, if this
    /// prompt may be answered (the saved password once for the target, the password the user typed earlier for a jump
    /// host, nothing for anything else). The answer goes only into the PTY, never into argv or the environment.
    pub expect: Option<ExpectSource>,
}

/// See [`ProcessSpec::expect`].
pub type ExpectSource = Box<dyn FnMut(&str) -> Option<zeroize::Zeroizing<String>> + Send>;

enum Backend {
    /// A shell channel of an SSH connection (russh).
    Channel(UnboundedSender<Msg>),
    /// A local process on a PTY, read and parsed by the thread of `alacritty_terminal`.
    Process(EventLoopSender),
}

enum Msg {
    Data(Vec<u8>),
    Resize(Size),
    Close,
}

/// Handle of a running terminal; cheap to keep in the window state.
pub struct TermSession {
    /// The screen (lock it only for the time of drawing or a short query).
    pub screen: Arc<Mutex<Screen>>,
    /// Title, bell, dirty flag.
    pub shared: Arc<Shared>,
    backend: Backend,
    state: Arc<Mutex<SessionState>>,
    /// The user typed into this session (switches the "expect" mode off for good).
    typed: Arc<std::sync::atomic::AtomicBool>,
    /// What the user typed to activate an environment (for duplicating).
    env: Arc<Mutex<EnvTracker>>,
}

impl TermSession {
    /// Open a PTY with a shell on `conn`. `repaint` is called when the screen changes.
    pub async fn start(
        conn: &SshConnection,
        opts: TermOptions,
        repaint: impl Fn() + Send + Sync + 'static,
    ) -> Result<TermSession, ConnectError> {
        let proto = |e: russh::Error| ConnectError::Protocol(e.to_string());
        let mut channel = conn.open_session().await?;
        channel
            .request_pty(
                false,
                &opts.term,
                opts.size.cols as u32,
                opts.size.rows as u32,
                0,
                0,
                &[],
            )
            .await
            .map_err(proto)?;
        channel.request_shell(true).await.map_err(proto)?;

        let (tx, mut rx) = unbounded_channel::<Msg>();
        let shared = Shared::new(repaint);
        let reply_tx = tx.clone();
        let proxy = Proxy::new(shared.clone(), move |b| {
            let _ = reply_tx.send(Msg::Data(b));
        });
        let mut scr = Screen::new(opts.size, opts.scrollback, opts.cursor, proxy);
        scr.feed(&opts.prefill);
        let screen = Arc::new(Mutex::new(scr));
        let state = Arc::new(Mutex::new(SessionState::Running));

        let (screen2, state2, shared2) = (screen.clone(), state.clone(), shared.clone());
        tokio::spawn(async move {
            let mut exit: Option<u32> = None;
            let end = loop {
                tokio::select! {
                    msg = channel.wait() => {
                        // take everything that is already there (up to BATCH bytes) and feed it under ONE lock
                        let mut cur = msg;
                        let mut batch: Vec<u8> = Vec::new();
                        let mut ended = false;
                        loop {
                            match cur {
                                Some(ChannelMsg::Data { data }) | Some(ChannelMsg::ExtendedData { data, .. }) => {
                                    batch.extend_from_slice(&data);
                                }
                                Some(ChannelMsg::ExitStatus { exit_status }) => exit = Some(exit_status),
                                // Eof alone is not the end: the exit status can still follow it
                                Some(ChannelMsg::Close) | None => {
                                    ended = true;
                                    break;
                                }
                                Some(_) => {}
                            }
                            if batch.len() >= BATCH {
                                break;
                            }
                            match try_wait(&mut channel) {
                                Some(m) => cur = m,
                                None => break,
                            }
                        }
                        if !batch.is_empty() {
                            screen2.lock().unwrap_or_else(|e| e.into_inner()).feed(&batch);
                            shared2.request_repaint();
                        }
                        if ended {
                            break None;
                        }
                    },
                    cmd = rx.recv() => match cmd {
                        Some(Msg::Data(b)) => {
                            if channel.data(&b[..]).await.is_err() {
                                break Some("Connection to the server lost.".to_owned());
                            }
                        }
                        Some(Msg::Resize(s)) => {
                            let _ = channel.window_change(s.cols as u32, s.rows as u32, 0, 0).await;
                        }
                        Some(Msg::Close) | None => {
                            let _ = channel.close().await;
                            break None;
                        }
                    },
                }
            };
            *state2.lock().unwrap_or_else(|e| e.into_inner()) = match end {
                Some(m) => SessionState::Lost(m),
                None => SessionState::Exited(exit),
            };
            shared2.request_repaint();
        });
        Ok(TermSession {
            screen,
            shared,
            backend: Backend::Channel(tx),
            state,
            typed: Arc::default(),
            env: Arc::new(Mutex::new(EnvTracker::with_commands(opts.env_commands))),
        })
    }

    /// Run `spec` on a local PTY (Stage 5 d: the system OpenSSH client). `repaint` is called when the screen changes.
    pub fn start_process(
        spec: ProcessSpec,
        opts: TermOptions,
        repaint: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<TermSession> {
        use alacritty_terminal::event::WindowSize;
        use alacritty_terminal::event_loop::EventLoop;
        use alacritty_terminal::tty::{self, Shell};
        use std::sync::OnceLock;

        let shared = Shared::new(repaint);
        *shared.keep.lock().unwrap_or_else(|e| e.into_inner()) = spec.keep;
        // the answers of the emulator to the process (cursor position ...) go through the sender made below
        let sender: Arc<OnceLock<EventLoopSender>> = Arc::new(OnceLock::new());
        let s2 = sender.clone();
        let proxy = Proxy::new(shared.clone(), move |b| {
            if let Some(s) = s2.get() {
                let _ = s.send(Msg2::Input(b.into()));
            }
        });
        let mut screen = Screen::new(opts.size, opts.scrollback, opts.cursor, proxy.clone());
        screen.feed(&opts.prefill);
        let mut env: std::collections::HashMap<String, String> = spec.env.into_iter().collect();
        env.entry("TERM".into()).or_insert_with(|| opts.term.clone());
        env.entry("COLORTERM".into()).or_insert_with(|| "truecolor".into());
        let config = tty::Options {
            shell: Some(Shell::new(spec.program, spec.args)),
            working_directory: spec.cwd,
            drain_on_exit: true,
            env,
            #[cfg(windows)]
            escape_args: true,
        };
        let window = WindowSize {
            num_lines: opts.size.rows as u16,
            num_cols: opts.size.cols as u16,
            cell_width: 0,
            cell_height: 0,
        };
        let pty = tty::new(&config, window, 0)?;
        // The password of the expect mode must not pass through the write queue of the event loop (a buffer that is
        // never wiped): on Unix it is written straight into the master side of the PTY through a second handle.
        #[cfg(unix)]
        let direct = if spec.expect.is_some() {
            Some(pty.file().try_clone()?)
        } else {
            None
        };
        let term = screen.term_arc();
        let event_loop = EventLoop::new(term, proxy, pty, true, false)?;
        let tx = event_loop.channel();
        let _ = sender.set(tx.clone());
        event_loop.spawn();
        let state = Arc::new(Mutex::new(SessionState::Running));
        let screen = Arc::new(Mutex::new(screen));
        let typed: Arc<std::sync::atomic::AtomicBool> = Arc::default();
        if let Some(src) = spec.expect {
            #[cfg(unix)]
            let typer = match direct {
                Some(f) => Typer::Direct(f),
                None => Typer::Loop(tx.clone()),
            };
            // Windows: `alacritty_terminal` gives no handle of the ConPTY input; the password goes through its own pipe
            // (a copy in memory of this program until it is written, not wiped: documented limitation)
            #[cfg(not(unix))]
            let typer = Typer::Loop(tx.clone());
            spawn_expect(src, screen.clone(), shared.clone(), typer, typed.clone());
        }
        Ok(TermSession {
            screen,
            shared,
            backend: Backend::Process(tx),
            state,
            typed,
            env: Arc::new(Mutex::new(EnvTracker::with_commands(opts.env_commands))),
        })
    }

    /// Send bytes typed by the user (or pasted) to the shell.
    pub fn send(&self, bytes: Vec<u8>) {
        self.typed.store(true, std::sync::atomic::Ordering::Relaxed);
        self.env
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .track(&String::from_utf8_lossy(&bytes));
        self.write(bytes);
    }

    /// Like [`send`](Self::send), but not typed by the user: neither the expect mode nor the environment tracking sees it.
    fn write(&self, bytes: Vec<u8>) {
        match &self.backend {
            Backend::Channel(tx) => {
                let _ = tx.send(Msg::Data(bytes));
            }
            Backend::Process(tx) => {
                let _ = tx.send(Msg2::Input(bytes.into()));
            }
        }
    }

    /// Screen and scrollback as escape sequences (colours kept) to pre-fill a copy of this terminal
    /// ([`TermOptions::prefill`]).
    pub fn snapshot(&self) -> Vec<u8> {
        self.screen.lock().unwrap_or_else(|e| e.into_inner()).snapshot_ansi()
    }

    /// Commands that activate the virtual environment this terminal is in, as far as the user typed them here (or
    /// the terminal it was copied from had them).
    pub fn env_commands(&self) -> Vec<String> {
        self.env.lock().unwrap_or_else(|e| e.into_inner()).commands().to_vec()
    }

    /// Type `lines` into the shell once it has finished printing its banner and prompt (quiet for 500 ms, at most 12 s),
    /// each after the output of the previous one settled (400 ms, at most 6 s: after `su -` or a slow profile the shell
    /// needs a moment). Stops at once when the user types, or the session ends. Returns without waiting.
    pub fn type_startup(self: &Arc<Self>, lines: Vec<String>) {
        if lines.is_empty() {
            return;
        }
        let me = Arc::downgrade(self);
        std::thread::spawn(move || {
            let quiet = |me: &Arc<TermSession>, quiet_ms: u64, max_ms: u64| {
                let t0 = std::time::Instant::now();
                let mut gen_ = me.screen.lock().unwrap_or_else(|e| e.into_inner()).generation();
                let mut since = std::time::Instant::now();
                while since.elapsed().as_millis() < u128::from(quiet_ms)
                    && t0.elapsed().as_millis() < u128::from(max_ms)
                {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    let g = me.screen.lock().unwrap_or_else(|e| e.into_inner()).generation();
                    if g != gen_ {
                        gen_ = g;
                        since = std::time::Instant::now();
                    }
                }
            };
            let alive = |me: &Arc<TermSession>| {
                !me.typed.load(std::sync::atomic::Ordering::Relaxed) && me.state() == SessionState::Running
            };
            let Some(first) = me.upgrade() else { return };
            quiet(&first, 500, 12_000);
            drop(first);
            for l in lines {
                let Some(me) = me.upgrade() else { return };
                quiet(&me, 400, 6_000);
                if !alive(&me) {
                    return; // the user took over (do not mix) or the shell ended
                }
                me.write(format!("{l}\r").into_bytes());
                drop(me);
                std::thread::sleep(std::time::Duration::from_millis(150)); // let the echo start
            }
        });
    }

    /// Tell the server and the grid about a new size in cells.
    pub fn resize(&self, size: Size) {
        {
            let mut s = self.screen.lock().unwrap_or_else(|e| e.into_inner());
            if s.size() == size {
                return;
            }
            s.resize(size);
        }
        match &self.backend {
            Backend::Channel(tx) => {
                let _ = tx.send(Msg::Resize(size));
            }
            Backend::Process(tx) => {
                let _ = tx.send(Msg2::Resize(alacritty_terminal::event::WindowSize {
                    num_lines: size.rows as u16,
                    num_cols: size.cols as u16,
                    cell_width: 0,
                    cell_height: 0,
                }));
            }
        }
    }

    /// Close the shell channel.
    pub fn close(&self) {
        match &self.backend {
            Backend::Channel(tx) => {
                let _ = tx.send(Msg::Close);
            }
            Backend::Process(tx) => {
                let _ = tx.send(Msg2::Shutdown);
            }
        }
    }

    /// Current state.
    pub fn state(&self) -> SessionState {
        if let Backend::Process(_) = self.backend
            && let Some(code) = *self.shared.exit.lock().unwrap_or_else(|e| e.into_inner())
        {
            return SessionState::Exited(code.map(|c| c as u32));
        }
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Drop for TermSession {
    fn drop(&mut self) {
        // a local process is ended by closing its PTY (the loop shuts down, the child gets SIGHUP / its console closes)
        if let Backend::Process(tx) = &self.backend {
            let _ = tx.send(Msg2::Shutdown);
        }
    }
}
