//! Parity snapshots of Stage 3: render the empty main window with egui_kittest at the size of the reference screenshots (1280x800)
//! and write it to rust/parity/actual/<theme>/<name>.png; `rust/parity/compare.sh` then compares it with the old UI's reference.
//! A regression baseline is kept in tests/snapshots (egui_kittest `snapshot`).

#![allow(clippy::expect_used, clippy::unwrap_used)] // test helpers: a failure should stop the test

use d256_app::{AppState, WINDOW_SIZE, setup, show};
use d256_theme::{ThemeChoice, Tokens};
use egui_kittest::Harness;
use std::path::PathBuf;

fn out_dir(theme: &str) -> PathBuf {
    // CARGO_MANIFEST_DIR = rust/crates/app -> rust/parity/actual/<theme>
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../parity/actual")
        .join(theme);
    std::fs::create_dir_all(&d).expect("create the output folder");
    d
}

fn harness(app_theme: &str) -> Harness<'static, AppState> {
    let tokens = Tokens::effective(&ThemeChoice {
        app_theme,
        ..ThemeChoice::default()
    });
    let state = AppState {
        tokens,
        ..AppState::default()
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(WINDOW_SIZE.0, WINDOW_SIZE.1))
        .with_context_setup(move |ctx| setup(ctx, &tokens))
        .build_ui_state(|ui, st: &mut AppState| show(ui, st), state);
    h.run();
    h
}

fn shoot(app_theme: &str, ref_theme: &str, name: &str) {
    let mut h = harness(app_theme);
    let img = h.render().expect("render the frame");
    img.save(out_dir(ref_theme).join(format!("{name}.png")))
        .expect("save the snapshot");
}

#[test]
fn home_empty_dark() {
    shoot("dark", "dark", "A04-home-empty");
}

#[test]
fn home_empty_light() {
    shoot("light", "light", "A04-home-empty");
}

#[test]
fn home_empty_dark_regression_baseline() {
    let mut h = harness("dark");
    h.snapshot("home_empty_dark");
}
