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
        }
    }
}
