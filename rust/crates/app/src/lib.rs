//! d256 Shell (Rust): the application window. Stage 3 draws the empty main window with the layout of the old UI:
//! title bar with tabs, toolbar, rail + sidebar + work area, status bar (see rust/DESIGN.md section 8).

pub mod actions;
mod box_glyphs;
mod box_table;
pub mod clone_dialog;
pub mod connect;
pub mod data;
pub mod links;
pub mod lock_screen;
pub mod modal;
mod state;
pub mod tabs;
mod tabs_ui;
pub mod terminal_ui;
pub mod terminal_view;
mod toast;
mod ui;
mod widgets;

pub use data::Data;
pub use state::{Action, AppState, Confirm, HomeEntry, Rename, Section};
pub use tabs_ui::{StripGeometry, TAB_MIN_W, strip_geometry, tab_widths};
pub use ui::{show, show_auth};

use d256_theme::{ThemeChoice, Tokens, fonts};
use lock_screen::{ChangeMaster, LockScreen};
use std::sync::{Arc, Mutex};
use std::time::Instant;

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
    data: Data,
    lock: LockScreen,
    change_master: Option<ChangeMaster>,
    /// The runtime of the connections and what needs it (`None` only if the runtime could not be built).
    runner: Option<actions::Runner>,
    /// Keys changed in the settings by another copy / the screen (filled by the listener of the store, any thread).
    changed: Arc<Mutex<Vec<String>>>,
    was_focused: bool,
    system_light: bool,
    /// The tabs of the last run were brought back after this unlock.
    restored: bool,
}

impl App {
    /// Create the application and install fonts and theme. `data` is the opened data folder.
    pub fn new(cc: &eframe::CreationContext<'_>, mut data: Data) -> Self {
        let changed = Arc::new(Mutex::new(Vec::new()));
        {
            let (sink, ctx) = (changed.clone(), cc.egui_ctx.clone());
            data.settings.subscribe(move |keys| {
                if let Ok(mut v) = sink.lock() {
                    v.extend_from_slice(keys);
                }
                ctx.request_repaint();
            });
        }
        let repaint_ctx = cc.egui_ctx.clone();
        let runner = actions::Runner::new(&data, std::sync::Arc::new(move || repaint_ctx.request_repaint())).ok();
        let mut app = Self {
            state: AppState::default(),
            runner,
            data,
            lock: LockScreen::new(),
            change_master: None,
            changed,
            was_focused: true,
            system_light: false,
            restored: false,
        };
        app.apply_settings(&cc.egui_ctx);
        app
    }

    /// Language and colours from the settings (at start and when they change).
    fn apply_settings(&mut self, ctx: &egui::Context) {
        let s = self.data.global();
        d256_core::i18n::set_language(&s.language);
        self.state.tokens = Tokens::effective(&ThemeChoice {
            app_theme: &s.app_theme,
            auto: s.app_theme_auto,
            match_scheme: s.app_theme_match,
            scheme: &s.scheme,
            system_light: self.system_light,
        });
        setup(ctx, &self.state.tokens);
    }

    fn drain_changed(&mut self, ctx: &egui::Context) {
        let keys: Vec<String> = match self.changed.lock() {
            Ok(mut v) => std::mem::take(&mut *v),
            Err(_) => Vec::new(),
        };
        let look = ["language", "app_theme", "app_theme_auto", "app_theme_match", "scheme"];
        if keys.iter().any(|k| look.contains(&k.as_str())) {
            self.apply_settings(ctx);
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = Instant::now();
        // another running copy may have saved settings: look when the window gets focus
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        if focused && !self.was_focused {
            let _ = self.data.on_focus();
        }
        self.was_focused = focused;
        self.drain_changed(&ctx);
        // any input counts as activity for the auto-lock (key, click, wheel, pointer move)
        if ctx.input(|i| !i.events.is_empty() || i.pointer.delta() != egui::Vec2::ZERO) {
            self.data.activity(now);
        }
        // Ctrl+Tab / Ctrl+Shift+Tab switch tabs, Ctrl+Shift+W closes, Ctrl+Shift+R restarts, Ctrl+Shift+D duplicates; taken
        // before the terminal sees the keys (Ctrl+T/W/B alone belong to the shell)
        if self.data.is_unlocked() {
            shortcuts(&ctx, &mut self.state);
        }
        if self.data.auto_lock(now, false) {
            if let Some(r) = &mut self.runner {
                r.flush_saved(&self.state, &mut self.data);
            }
            self.state.tabs.close_all();
            self.change_master = None;
            self.lock = LockScreen::new();
            self.restored = false;
        }
        if self.data.is_unlocked() {
            self.state.locked = false;
            if !self.restored {
                self.restored = true;
                if let Some(r) = &mut self.runner {
                    r.restore(&mut self.state, &mut self.data);
                }
            }
            self.state.tabs_left = self.data.global().tabs_position == "left";
            if let Some(r) = &mut self.runner {
                actions::Runner::refresh_hosts(&mut self.state, &self.data);
                r.tick(&mut self.state, &mut self.data);
            }
            show(ui, &mut self.state);
            if let Some(r) = &mut self.runner {
                r.dup_ui(&ctx, &mut self.state, &mut self.data);
                r.process(&mut self.state, &mut self.data);
            }
            if std::mem::take(&mut self.state.master_requested) {
                self.change_master = Some(ChangeMaster::default());
            }
            if let Some(w) = &mut self.change_master
                && w.show(&ctx, &mut self.state, &mut self.data, now)
            {
                self.change_master = None;
            }
            if std::mem::take(&mut self.state.lock_requested) {
                if let Some(r) = &mut self.runner {
                    r.flush_saved(&self.state, &mut self.data);
                }
                self.state.tabs.close_all();
                self.data.lock();
                self.change_master = None;
                self.lock = LockScreen::new();
                self.restored = false;
            }
            if let Some(left) = self.runner.as_ref().and_then(|r| r.save_pending(now)) {
                ctx.request_repaint_after(left);
            }
            // wake up for the auto-lock: nothing is redrawn before
            if let Some(left) = self.data.lock_in(now) {
                ctx.request_repaint_after(left + std::time::Duration::from_millis(50));
            }
        } else {
            let (lock, data) = (&mut self.lock, &mut self.data);
            ui::show_auth(ui, &mut self.state, |ui, st| lock.show(ui, st, data, now));
        }
        toast::show(&ctx, &mut self.state, now);
    }
}

/// The keyboard shortcuts of the tabs.
fn shortcuts(ctx: &egui::Context, st: &mut AppState) {
    use egui::{Key, Modifiers};
    let cs = Modifiers::CTRL | Modifiers::SHIFT;
    let (next, prev, close, restart, dup, panel) = ctx.input_mut(|i| {
        (
            i.consume_key(Modifiers::CTRL, Key::Tab),
            i.consume_key(cs, Key::Tab),
            i.consume_key(cs, Key::W),
            i.consume_key(cs, Key::R),
            i.consume_key(cs, Key::D),
            i.consume_key(cs, Key::B),
        )
    });
    // Ctrl+Shift+Tab is matched by the first test too on some platforms: the exact modifiers win
    if prev {
        st.tabs.switch(-1);
    } else if next {
        st.tabs.switch(1);
    }
    if panel {
        st.toggle_sidebar();
    }
    let id = st.tabs.active();
    if id != 0 {
        if close {
            st.actions.push(state::Action::Close(vec![id]));
        }
        if restart {
            st.actions.push(state::Action::Restart(id));
        }
        if dup {
            st.actions.push(state::Action::Duplicate(id));
        }
    }
}
