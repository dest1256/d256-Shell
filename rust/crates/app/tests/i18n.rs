//! Language change on the fly (Stage 3 correction 5). This file is its own test process because the language is process-wide.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test helpers: a failure should stop the test

#[path = "common/pixels.rs"]
mod pixels;
use d256_app::{AppState, WINDOW_SIZE, setup, show};
use d256_core::i18n;
use egui_kittest::{Harness, kittest::Queryable};

static LANG: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Every English literal the window draws (they are the catalog keys).
const KEYS: [&str; 20] = [
    "Home",
    "Session",
    "Connect",
    "Panel",
    "Duplicate",
    "SFTP",
    "Master password",
    "Settings",
    "Lock",
    "Sessions",
    "Search sessions",
    "user@host:port: quick connect",
    "No sessions yet. Click Session on the toolbar.",
    "Welcome to d256 Shell",
    "Portable SSH client: terminal, file explorer and editor in one window.",
    "New session",
    "Your servers will appear here. Add the first one: its password will be kept in the encrypted vault.",
    "Vault unlocked",
    "Sessions: {0}",
    "Terminals",
];

#[test]
fn every_literal_of_the_window_is_in_all_catalogs() {
    let _g = LANG.lock().unwrap_or_else(|e| e.into_inner());
    for (code, _) in i18n::LANGUAGES.iter().filter(|(c, _)| *c != "en") {
        for k in KEYS.iter().chain(&["Scripts", "Notes", "Folders"]) {
            assert!(i18n::has_entry(code, k), "{code}: no catalog entry for {k:?}");
        }
    }
    i18n::set_language("en");
}

#[test]
fn language_changes_while_the_window_is_running() {
    let _g = LANG.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_language("en");
    let tokens = AppState::default().tokens;
    let mut h = Harness::builder()
        .with_size(egui::vec2(WINDOW_SIZE.0, WINDOW_SIZE.1))
        .with_context_setup(move |ctx| setup(ctx, &tokens))
        .build_ui_state(|ui, st: &mut AppState| show(ui, st), AppState::default());
    h.run();
    let en = pixels::on().then(|| h.render().expect("render en"));
    assert!(h.query_by_label("Welcome to d256 Shell").is_some());
    assert!(i18n::set_language("ru"), "the language changed");
    h.run();
    h.get_by_label("Добро пожаловать в d256 Shell");
    if let Some(en) = en {
        let ru = h.render().expect("render ru");
        assert_ne!(en.as_raw(), ru.as_raw(), "the window was redrawn in Russian");
    }
    if pixels::on() {
        h.snapshot("home_empty_ru");
    }
    i18n::set_language("en");
    h.run();
    assert!(
        h.query_by_label("Welcome to d256 Shell").is_some(),
        "and back to English"
    );
}
