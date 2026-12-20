//! d256 Shell (Rust): the application window. Stage 3 draws the empty main window with the layout of the old UI:
//! title bar with tabs, toolbar, rail + sidebar + work area, status bar (see rust/DESIGN.md section 8).

mod box_glyphs;
mod box_table;
pub mod links;
mod state;
pub mod terminal_ui;
pub mod terminal_view;
mod ui;
mod widgets;

pub use state::{AppState, Section};
pub use ui::show;

use d256_theme::{Tokens, fonts};

/// Initial window size of the application (the size of the reference screenshots).
pub const WINDOW_SIZE: (f32, f32) = (1280.0, 800.0);

/// Fonts and the egui style for the theme in `tokens`.
pub fn setup(ctx: &egui::Context, tokens: &Tokens) {
    // `reduced motion` of the system is read at Stage 10 (Windows); until then animations are on
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("d256-reduced-motion"), false));
    fonts::install(ctx, true);
    d256_theme::apply(ctx, tokens);
}

/// The eframe application.
pub struct App {
    state: AppState,
}

impl App {
    /// Create the application and install fonts and theme.
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        d256_core::i18n::set_language("auto"); // the `language` setting is read at Stage 4/6
        let state = AppState::default();
        setup(&cc.egui_ctx, &state.tokens);
        Self { state }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        show(ui, &mut self.state);
    }
}
