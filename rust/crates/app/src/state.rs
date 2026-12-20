use crate::tabs::{TabId, Tabs};
use d256_theme::{ThemeChoice, Tokens};

/// A section of the rail / sidebar (`SectionName` of the old shell.ts).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    /// Servers.
    Sessions,
    /// Local shells.
    Terminals,
    /// Scripts.
    Scripts,
    /// Notes.
    Notes,
    /// SFTP connections.
    Sftp,
    /// Folders.
    Folders,
}

impl Section {
    /// All sections in rail order.
    pub const ALL: [Section; 6] = [
        Section::Sessions,
        Section::Terminals,
        Section::Scripts,
        Section::Notes,
        Section::Sftp,
        Section::Folders,
    ];

    /// Rail tooltip / sidebar heading (English text, the translation key).
    pub fn title(self) -> &'static str {
        match self {
            Section::Sessions => "Sessions",
            Section::Terminals => "Terminals",
            Section::Scripts => "Scripts",
            Section::Notes => "Notes",
            Section::Sftp => "SFTP",
            Section::Folders => "Folders",
        }
    }

    /// Rail glyph.
    pub fn glyph(self) -> &'static str {
        match self {
            Section::Sessions => "server",
            Section::Terminals => "terminal",
            Section::Scripts => "script",
            Section::Notes => "note",
            Section::Sftp => "upload",
            Section::Folders => "folders",
        }
    }
}

/// A host in the list of the Home page / sidebar (no secrets).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HomeEntry {
    /// Id of the host in the vault.
    pub id: String,
    /// Shown name.
    pub name: String,
    /// `user@host:port`.
    pub detail: String,
    /// Files only (no terminal is opened for it).
    pub sftp_only: bool,
}

/// What the panels ask the application to do (it has the data and the runtime).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Open a terminal for the host.
    Open(String),
    /// Close tabs: asks first when a connection is running.
    Close(Vec<TabId>),
    /// Close tabs (already confirmed).
    CloseNow(Vec<TabId>),
    /// Restart the terminal of a tab: asks first when it is running (`confirm_restart`).
    Restart(TabId),
    /// Restart the terminal of a tab (already confirmed).
    RestartNow(TabId),
    /// Duplicate the terminal of a tab.
    Duplicate(TabId),
    /// "Don't ask again" of the restart question.
    NeverAskRestart,
    /// Replace the known host key of a tab's host and connect again.
    ReplaceHostKey(TabId),
    /// The Lock button: asks first when connections are open.
    Lock,
    /// Lock the vault (already confirmed).
    LockNow,
    /// Ask for a new name of a tab.
    Rename(TabId),
    /// Connect a grey tab of the last run ("Connect now", or it was shown).
    Wake(TabId),
}

/// The "Rename tab" window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rename {
    /// The tab.
    pub id: TabId,
    /// The name being typed.
    pub text: String,
    /// The field still has to get the focus.
    pub fresh: bool,
}

/// A question before something is closed or restarted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirm {
    /// What is confirmed.
    pub action: Action,
    /// Title.
    pub title: String,
    /// Text.
    pub body: String,
    /// Label of the red button.
    pub ok: String,
    /// "Don't ask again" box (restart only), and its state.
    pub never: Option<bool>,
}

/// Everything the main window shows. No data is read yet (Stage 4+): this is the empty first-run state.
pub struct AppState {
    /// Colours in effect.
    pub tokens: Tokens,
    /// Active rail section.
    pub section: Section,
    /// Sidebar shown?
    pub sidebar_visible: bool,
    /// Sidebar width in logical pixels (200-560).
    pub sidebar_w: f32,
    /// Draw our own minimise / maximise / close buttons (a window without OS decorations).
    pub show_caption: bool,
    /// Text of the quick-connect field.
    pub quick: String,
    /// Text of the search field.
    pub search: String,
    /// Number of sessions in the vault.
    pub sessions: usize,
    /// The hosts (Home page and sidebar).
    pub servers: Vec<HomeEntry>,
    /// The tabs.
    pub tabs: Tabs,
    /// Tabs on the left (`tabs_position` = `left`).
    pub tabs_left: bool,
    /// Asks of the panels, taken by the application after the frame.
    pub actions: Vec<Action>,
    /// A question waiting for the user.
    pub confirm: Option<Confirm>,
    /// A tab got the "Duplicate" request: the application looks at it.
    pub dup_busy: bool,
    /// The Lock button was pressed (the application locks the vault after the frame).
    pub lock_requested: bool,
    /// The vault is locked: the title bar shows the single "d256 Shell" tab of the start screens.
    pub locked: bool,
    /// The Master password button was pressed.
    pub master_requested: bool,
    /// A short message at the bottom (`toast` of the old UI) and when it was shown.
    pub toast: Option<(String, std::time::Instant)>,
    /// "Rename tab" is open.
    pub rename: Option<Rename>,
    /// The tab the sidebar was last arranged for (`onActivate` of the old UI).
    pub last_active: TabId,
    /// The sidebar is hidden on Home (`sidebar-hidden`): other tabs always start with it hidden.
    pub sidebar_hidden_home: bool,
    /// `tabs_left` of the last frame.
    pub prev_tabs_left: bool,
}

impl AppState {
    /// The sidebar for the shown tab, as the old `onActivate`: tabs on the left keep it open, Home uses the remembered
    /// choice, a terminal gets all the room.
    pub fn arrange_sidebar(&mut self) {
        let active = self.tabs.active();
        self.last_active = active;
        self.sidebar_visible = if self.tabs_left {
            true
        } else if active == 0 {
            !self.sidebar_hidden_home
        } else {
            false
        };
    }

    /// Call every frame: the sidebar follows the shown tab and the position of the tabs.
    pub fn follow_tab(&mut self) {
        let left_changed = self.prev_tabs_left != self.tabs_left;
        self.prev_tabs_left = self.tabs_left;
        if self.last_active != self.tabs.active() || (left_changed && self.tabs_left) {
            self.arrange_sidebar();
        }
    }

    /// The Panel button and Ctrl+Shift+B (`toggleSidebar`): the choice is remembered for Home only.
    pub fn toggle_sidebar(&mut self) {
        self.sidebar_visible = !self.sidebar_visible;
        if self.tabs.active() == 0 {
            self.sidebar_hidden_home = !self.sidebar_visible;
        }
    }

    /// A button of the rail (`showSection`): the same section toggles the panel, another one is shown on Home.
    pub fn rail_click(&mut self, s: Section) {
        if self.section == s {
            self.toggle_sidebar();
            return;
        }
        self.section = s;
        if self.tabs.active() != 0 {
            self.tabs.activate(0);
            self.arrange_sidebar();
        }
        if !self.sidebar_visible {
            self.toggle_sidebar();
        }
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            tokens: Tokens::effective(&ThemeChoice::default()),
            section: Section::Sessions,
            sidebar_visible: true,
            sidebar_w: d256_theme::sizes::SIDEBAR_W,
            show_caption: false,
            quick: String::new(),
            search: String::new(),
            sessions: 0,
            servers: Vec::new(),
            tabs: Tabs::default(),
            tabs_left: false,
            actions: Vec::new(),
            confirm: None,
            dup_busy: false,
            lock_requested: false,
            locked: false,
            master_requested: false,
            toast: None,
            rename: None,
            last_active: 0,
            sidebar_hidden_home: false,
            prev_tabs_left: false,
        }
    }
}
