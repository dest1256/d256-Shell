//! Sizes in logical pixels (rust/DESIGN.md section 5; the CSS values of ui/src/style.css).

/// Title bar (brand + tabs) height.
pub const TITLEBAR_H: f32 = 40.0;
/// Tab height.
pub const TAB_H: f32 = 34.0;
/// Maximum tab width.
pub const TAB_MAX_W: f32 = 220.0;
/// Window caption button (minimise / maximise / close).
pub const CAPTION_BTN: (f32, f32) = (46.0, 32.0);
/// Minimum width of a toolbar button.
pub const TOOL_MIN_W: f32 = 64.0;
/// Toolbar glyph size.
pub const TOOL_ICON: f32 = 20.0;
/// Height of a toolbar button (1 + 5 + icon + 3 + caption line + 5 + 1).
pub const TOOL_H: f32 = 50.0;
/// Rail (section switcher) width and button size.
pub const RAIL_W: f32 = 44.0;
/// Rail button edge.
pub const RAIL_BTN: f32 = 36.0;
/// Sidebar width: default, minimum, maximum.
pub const SIDEBAR_W: f32 = 280.0;
/// Minimum sidebar width.
pub const SIDEBAR_MIN: f32 = 200.0;
/// Maximum sidebar width.
pub const SIDEBAR_MAX: f32 = 560.0;
/// Splitter hit width.
pub const SPLITTER_W: f32 = 5.0;
/// Status bar height.
pub const STATUS_H: f32 = 24.0;
/// Minimum window size.
pub const WINDOW_MIN: (f32, f32) = (760.0, 460.0);
/// Radius of buttons, fields, menu items (`--r-s`).
pub const R_S: f32 = 4.0;
/// Radius of dialogs and cards (`--r-m`).
pub const R_M: f32 = 8.0;
/// Modal dialog width.
pub const MODAL_W: f32 = 460.0;

/// Font sizes (px) used by the interface.
pub mod text {
    /// Base text of the page (CSS `font-size: 14px`).
    pub const BASE: f32 = 14.0;
    /// Most of the interface (sidebar rows, labels).
    pub const UI: f32 = 12.0;
    /// Small captions (toolbar button labels).
    pub const SMALL: f32 = 11.0;
    /// Error / hint lines.
    pub const NOTE: f32 = 13.0;
    /// `h2` / `h3`.
    pub const H2: f32 = 16.0;
    /// `h1`.
    pub const H1: f32 = 22.0;
}
