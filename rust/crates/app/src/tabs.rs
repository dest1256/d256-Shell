//! The tabs of the window (6(b)): the model, no drawing. Tab 0 is Home and cannot be closed; a terminal tab owns its
//! connection and everything that has to end with it (the start task, the PTY, the OpenSSH process, the built-in
//! connection): dropping the tab ends all of it, see [`TerminalTab`]'s `Drop`.

use crate::connect::{Ask, Event, Failure, Request, Started};
use crate::terminal_view::TermView;
use d256_core::paths::DataDirs;
use d256_core::saved_tabs::SavedTab;
use d256_core::settings::Settings;
use d256_core::vault::Server;
use d256_ssh::SshConnection;
use d256_ssh::openssh::EnginePref;
use d256_term::{SessionState, Size, TermSession};
use std::collections::VecDeque;
use std::sync::Arc;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use zeroize::Zeroizing;

/// Id of a tab (never reused in a run).
pub type TabId = u64;

/// What a terminal tab is doing (the dot of the tab: `busy` / `ok` / `off`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkState {
    /// Connecting (the tab shows the progress).
    Connecting,
    /// The shell is running.
    Live,
    /// The shell ended (exit code, if the server told it).
    Ended(Option<u32>),
    /// The connection was lost.
    Lost(String),
    /// The start failed or was cancelled; the failure is in `TerminalTab::failure`.
    Failed,
}

impl LinkState {
    /// `busy`, `ok` or `off`.
    pub fn dot(&self) -> &'static str {
        match self {
            LinkState::Connecting => "busy",
            LinkState::Live => "ok",
            _ => "off",
        }
    }
}

/// What the program needs to start things.
#[derive(Clone)]
pub struct Env {
    /// The runtime of connections.
    pub rt: tokio::runtime::Handle,
    /// Data folder.
    pub dirs: DataDirs,
    /// Our exe (askpass helper).
    pub exe: std::path::PathBuf,
    /// Wake the window up.
    pub repaint: Arc<dyn Fn() + Send + Sync>,
}

/// The state of the dialog for the question on top.
#[derive(Default)]
pub struct AskState {
    /// What is typed.
    pub input: Zeroizing<String>,
    /// The check box ("Update the saved server password" / "Save this password ...").
    pub check: bool,
    /// The dialog wants the focus once.
    pub fresh: bool,
}

/// A terminal tab.
pub struct TerminalTab {
    /// The host.
    pub server: Server,
    /// Settings of the host at the time of the start.
    pub settings: Settings,
    /// Engine setting of the host.
    pub pref: EnginePref,
    /// Badge: the engine in use ("OpenSSH 8.1 - expect mode").
    pub engine: String,
    /// State.
    pub link: LinkState,
    /// Why the start failed.
    pub failure: Option<Failure>,
    /// The terminal.
    pub session: Option<Arc<TermSession>>,
    /// The built-in connection.
    pub conn: Option<Arc<SshConnection>>,
    /// Pointer, search and paste state of the view.
    pub view: TermView,
    /// Questions waiting for the user (the first is shown).
    pub asks: VecDeque<Ask>,
    /// State of the dialog of the first question.
    pub ask_state: AskState,
    /// A password typed after a refusal: used by the next start; written to the vault only when `save_typed` is set and the
    /// login worked.
    pub typed: Option<Zeroizing<String>>,
    /// Save `typed` into the host entry after a successful login.
    pub save_typed: bool,
    /// The last size in cells (for a restart).
    pub size: Size,
    env: Env,
    rx: Option<UnboundedReceiver<Event>>,
    abort: Option<tokio::task::AbortHandle>,
    /// Output to show above the next shell, and lines to type (a copy of a terminal).
    pub prefill: Vec<u8>,
    /// See `prefill`.
    pub env_commands: Vec<String>,
    /// See `prefill`.
    pub startup: Vec<String>,
    /// "Session ended" was printed into the terminal.
    pub ended_noted: bool,
    /// The folder the tab was remembered with (written down again with the tab).
    pub saved_dir: Option<String>,
    /// The password was written to the host entry (the window should save the vault).
    pub password_to_save: Option<Zeroizing<String>>,
}

impl TerminalTab {
    /// Start connecting.
    pub fn new(env: Env, server: Server, settings: Settings, pref: EnginePref) -> Self {
        Self::with_copy(env, server, settings, pref, Vec::new(), Vec::new(), Vec::new())
    }

    /// Start connecting a copy of another terminal: `prefill` is shown above the new shell, `env_commands` are the
    /// activation commands of its environment, `startup` the lines typed once the shell is ready.
    pub fn with_copy(
        env: Env,
        server: Server,
        settings: Settings,
        pref: EnginePref,
        prefill: Vec<u8>,
        env_commands: Vec<String>,
        startup: Vec<String>,
    ) -> Self {
        let mut t = Self::build(env, server, settings, pref, prefill, env_commands, startup);
        t.connect();
        t
    }

    /// A tab in the "connecting" state that has not started anything (the window is drawn from it in tests).
    #[doc(hidden)]
    pub fn detached(env: Env, server: Server, settings: Settings, pref: EnginePref) -> Self {
        Self::build(env, server, settings, pref, Vec::new(), Vec::new(), Vec::new())
    }

    fn build(
        env: Env,
        server: Server,
        settings: Settings,
        pref: EnginePref,
        prefill: Vec<u8>,
        env_commands: Vec<String>,
        startup: Vec<String>,
    ) -> Self {
        Self {
            server,
            settings,
            pref,
            engine: String::new(),
            link: LinkState::Connecting,
            failure: None,
            session: None,
            conn: None,
            view: TermView::default(),
            asks: VecDeque::new(),
            ask_state: AskState::default(),
            typed: None,
            save_typed: false,
            size: Size { cols: 100, rows: 30 },
            env,
            rx: None,
            abort: None,
            prefill,
            env_commands,
            startup,
            password_to_save: None,
            ended_noted: false,
            saved_dir: None,
        }
    }

    /// (Re)start the connection: the old one, if any, is closed first.
    pub fn connect(&mut self) {
        self.teardown();
        self.link = LinkState::Connecting;
        self.ended_noted = false;
        self.failure = None;
        self.asks.clear();
        let (tx, rx) = unbounded_channel();
        let tx = crate::connect::Notifier::new(tx, self.env.repaint.clone());
        let req = Request {
            server: self.server.clone(),
            settings: self.settings.clone(),
            pref: self.pref,
            password: self.typed.clone(),
            dirs: self.env.dirs.clone(),
            exe: self.env.exe.clone(),
            size: self.size,
            prefill: self.prefill.clone(),
            env_commands: self.env_commands.clone(),
            startup: self.startup.clone(),
        };
        self.abort = Some(crate::connect::start(&self.env.rt, req, tx, self.env.repaint.clone()));
        self.rx = Some(rx);
    }

    /// Stop everything of the current connection: the start task, the terminal, the connection.
    pub fn teardown(&mut self) {
        if let Some(a) = self.abort.take() {
            a.abort();
        }
        self.rx = None; // pending questions get "cancelled" (their senders are dropped with the task)
        self.asks.clear();
        if let Some(s) = self.session.take() {
            s.close();
        }
        if let Some(c) = self.conn.take() {
            self.env.rt.spawn(async move { c.disconnect().await });
        }
    }

    /// Take what the start task and the terminal have to say. Returns `true` when something changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        let mut events = Vec::new();
        if let Some(rx) = &mut self.rx {
            while let Ok(e) = rx.try_recv() {
                events.push(e);
            }
        }
        for e in events {
            changed = true;
            match e {
                Event::Engine(l) => self.engine = l,
                Event::Ask(a) => {
                    if self.asks.is_empty() {
                        self.ask_state = AskState {
                            fresh: true,
                            check: matches!(&a, Ask::Prompt(p, _) if p.saved_password_rejected),
                            ..AskState::default()
                        };
                    }
                    self.asks.push_back(a);
                }
                Event::Ready(s) => {
                    let Started { session, conn, engine } = *s;
                    self.engine = engine;
                    self.session = Some(session);
                    self.conn = conn;
                    self.link = LinkState::Live;
                    self.rx = None;
                    self.abort = None;
                    // the password typed after a refusal worked: it may be saved now
                    if let Some(p) = self.typed.take()
                        && self.save_typed
                    {
                        self.password_to_save = Some(p);
                    }
                    self.save_typed = false;
                    self.prefill.clear();
                    self.startup.clear();
                }
                Event::Failed(f) => {
                    self.link = LinkState::Failed;
                    self.failure = Some(f);
                    self.rx = None;
                    self.abort = None;
                    self.asks.clear();
                }
            }
        }
        if let (LinkState::Live, Some(s)) = (&self.link, &self.session) {
            match s.state() {
                SessionState::Running => {}
                SessionState::Exited(c) => {
                    self.link = LinkState::Ended(c);
                    changed = true;
                }
                SessionState::Lost(m) => {
                    self.link = LinkState::Lost(m);
                    changed = true;
                }
            }
        }
        changed
    }

    /// Cancel the start (Cancel in the progress dialog).
    pub fn cancel(&mut self) {
        self.teardown();
        self.link = LinkState::Failed;
        self.failure = Some(Failure::Cancelled);
    }
}

impl Drop for TerminalTab {
    fn drop(&mut self) {
        self.teardown();
    }
}

/// What a tab shows.
pub enum Page {
    /// The start page.
    Home,
    /// A terminal.
    Terminal(Box<TerminalTab>),
    /// A terminal of the last run that is not connected yet (a "grey" tab): it connects when it is shown.
    Lazy(Box<SavedTab>),
}

/// One tab.
pub struct Tab {
    /// Id.
    pub id: TabId,
    /// Title.
    pub title: String,
    /// Content.
    pub page: Page,
}

/// All tabs and which one is shown.
pub struct Tabs {
    list: Vec<Tab>,
    active: TabId,
    next: TabId,
}

impl Default for Tabs {
    fn default() -> Self {
        Self {
            list: vec![Tab {
                id: 0,
                title: "Home".into(),
                page: Page::Home,
            }],
            active: 0,
            next: 1,
        }
    }
}

impl Tabs {
    /// The tabs in order.
    pub fn list(&self) -> &[Tab] {
        &self.list
    }

    /// The tabs, for changes.
    pub fn list_mut(&mut self) -> &mut [Tab] {
        &mut self.list
    }

    /// The shown tab.
    pub fn active(&self) -> TabId {
        self.active
    }

    /// The tab with `id`.
    pub fn get(&self, id: TabId) -> Option<&Tab> {
        self.list.iter().find(|t| t.id == id)
    }

    /// The tab with `id`, for changes.
    pub fn get_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.list.iter_mut().find(|t| t.id == id)
    }

    /// Show a tab.
    pub fn activate(&mut self, id: TabId) {
        if self.get(id).is_some() {
            self.active = id;
        }
    }

    /// Add a terminal tab and show it.
    pub fn open(&mut self, title: String, tab: TerminalTab) -> TabId {
        let id = self.next;
        self.next += 1;
        self.list.push(Tab {
            id,
            title,
            page: Page::Terminal(Box::new(tab)),
        });
        self.active = id;
        id
    }

    /// Add a grey tab of the last run (not shown, not connected).
    pub fn open_lazy(&mut self, rec: SavedTab) -> TabId {
        let id = self.next;
        self.next += 1;
        self.list.push(Tab {
            id,
            title: rec.title.clone(),
            page: Page::Lazy(Box::new(rec)),
        });
        id
    }

    /// The open tabs as they are written down for the next start (terminals and grey tabs; Home is not).
    pub fn snapshot(&self) -> Vec<SavedTab> {
        self.list
            .iter()
            .filter_map(|t| {
                let active = t.id == self.active;
                match &t.page {
                    Page::Home => None,
                    Page::Terminal(tt) => Some(SavedTab {
                        dir: tt.saved_dir.clone(),
                        ..SavedTab::ssh(&tt.server.id, &t.title, active)
                    }),
                    Page::Lazy(rec) => Some(SavedTab {
                        title: t.title.clone(),
                        active,
                        ..(**rec).clone()
                    }),
                }
            })
            .collect()
    }

    /// Close a tab (Home stays). The tab to the left, or Home, is shown afterwards when the closed one was shown.
    /// Everything of the tab ends with it (see [`TerminalTab`]).
    pub fn close(&mut self, id: TabId) {
        if id == 0 {
            return;
        }
        let Some(i) = self.list.iter().position(|t| t.id == id) else {
            return;
        };
        self.list.remove(i);
        if self.active == id {
            self.active = self.list[i.saturating_sub(1)].id;
        }
    }

    /// Switch to the next (`+1`) or previous (`-1`) tab, wrapping around.
    pub fn switch(&mut self, step: isize) {
        let n = self.list.len() as isize;
        let i = self.list.iter().position(|t| t.id == self.active).unwrap_or(0) as isize;
        self.active = self.list[((i + step).rem_euclid(n)) as usize].id;
    }

    /// Ids of the tabs to the right of `id` (closable ones).
    pub fn right_of(&self, id: TabId) -> Vec<TabId> {
        match self.list.iter().position(|t| t.id == id) {
            Some(i) => self.list[i + 1..].iter().map(|t| t.id).collect(),
            None => Vec::new(),
        }
    }

    /// Ids of all closable tabs except `id`.
    pub fn others(&self, id: TabId) -> Vec<TabId> {
        self.list
            .iter()
            .filter(|t| t.id != 0 && t.id != id)
            .map(|t| t.id)
            .collect()
    }

    /// Close everything (the vault is locked or the program ends).
    pub fn close_all(&mut self) {
        self.list.truncate(1);
        self.active = 0;
    }

    /// Poll every terminal tab. Returns whether anything changed.
    pub fn poll(&mut self) -> bool {
        let mut any = false;
        for t in &mut self.list {
            if let Page::Terminal(tt) = &mut t.page {
                any |= tt.poll();
            }
        }
        any
    }

    /// Is any connection open or being made (asks before locking)?
    pub fn any_connected(&self) -> bool {
        self.list.iter().any(|t| match &t.page {
            Page::Terminal(tt) => matches!(tt.link, LinkState::Live | LinkState::Connecting),
            Page::Home | Page::Lazy(_) => false,
        })
    }
}
