//! The title bar with many tabs (the fix of the old version 1.9.1): the tabs narrow to 104 px, then the strip scrolls (wheel,
//! arrows), "+" follows the strip, the caption buttons and a free area to drag the window are never covered. The frames are
//! compared with the old version's (parity/reference/titlebar: Home + 3, 15 and 40 tabs; 1920, 1280 and 800 px; both themes).
#![allow(clippy::unwrap_used, clippy::expect_used)] // tests: a failure should stop the test

#[path = "common/pixels.rs"]
mod pixels;
use d256_app::{AppState, StripGeometry, TAB_MIN_W, WINDOW_SIZE, setup, show, strip_geometry, tab_widths};
use d256_core::saved_tabs::SavedTab;
use d256_theme::{ThemeChoice, Tokens};
use egui_kittest::Harness;
use image::RgbaImage;
use std::path::PathBuf;

const CAPTION_W: f32 = 3.0 * 46.0;
const SIZES: [u32; 3] = [1920, 1280, 800];
/// Tabs besides Home, like the old spec (`COUNTS`).
const COUNTS: [usize; 3] = [3, 15, 40];

fn parity_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../parity")
}

fn lang() -> std::sync::MutexGuard<'static, ()> {
    static L: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let g = L.lock().unwrap_or_else(|e| e.into_inner());
    d256_core::i18n::set_language("en");
    g
}

fn bar(theme: &str, width: u32, n: usize, active: usize) -> Harness<'static, AppState> {
    let tokens = Tokens::effective(&ThemeChoice {
        app_theme: theme,
        ..ThemeChoice::default()
    });
    let mut st = AppState {
        tokens,
        show_caption: true,
        ..AppState::default()
    };
    let mut ids = Vec::new();
    for i in 0..n {
        let title = format!("Server number {} with a long name", i + 1);
        ids.push(st.tabs.open_lazy(SavedTab::ssh(&format!("h{i}"), &title, false)));
    }
    st.tabs.activate(ids[active]);
    let mut h = Harness::builder()
        .with_size(egui::vec2(width as f32, 600.0))
        .with_context_setup(move |ctx| setup(ctx, &tokens))
        .build_ui_state(|ui, st: &mut AppState| show(ui, st), st);
    settle(&mut h);
    h
}

fn settle(h: &mut Harness<'static, AppState>) {
    for _ in 0..30 {
        h.step(); // the scroll glides: a few frames
    }
}

fn geo(h: &Harness<'static, AppState>) -> StripGeometry {
    strip_geometry(&h.ctx)
}

/// The window is `width` wide; the strip, "+" (4 + 34) and the drag area (48) stay before the caption buttons.
fn assert_fits(g: &StripGeometry, width: u32, what: &str) {
    let caption_left = width as f32 - CAPTION_W;
    assert!(
        g.right + 4.0 + 34.0 + 48.0 <= caption_left + 0.5,
        "{what}: {g:?} leaves less than 48 px to drag by"
    );
}

#[test]
fn tabs_narrow_to_the_minimum_then_the_strip_scrolls() {
    // all fit: every tab keeps its width (the Home tab is never narrower than the minimum)
    let w = tab_widths(&[74.0, 220.0, 220.0], 900.0);
    assert_eq!(w, vec![TAB_MIN_W, 220.0, 220.0]);
    // too many: they shrink in proportion, none below the minimum
    let w = tab_widths(&[74.0, 220.0, 150.0, 220.0], 500.0);
    assert!(w.iter().all(|x| *x >= TAB_MIN_W - 0.01), "{w:?}");
    assert!((w.iter().sum::<f32>() + 3.0 - 500.0).abs() < 0.5, "{w:?}");
    assert!(w[1] > w[2], "proportional: {w:?}");
    // far too many: all at the minimum, the strip is wider than the room (it scrolls)
    let w = tab_widths(&[220.0; 16], 900.0);
    assert!(w.iter().all(|x| (*x - TAB_MIN_W).abs() < 0.01), "{w:?}");
}

#[test]
fn the_title_bar_keeps_its_parts_for_every_size_and_count() {
    let _g = lang();
    for theme in ["dark", "light"] {
        for width in SIZES {
            for n in COUNTS {
                let h = bar(theme, width, n, n - 1); // the last tab is the active one
                let g = geo(&h);
                let what = format!("{theme} {width}px {} tabs", n + 1);
                assert_fits(&g, width, &what);
                if g.max_scroll > 0.0 {
                    assert!(g.arrow_left, "{what}: an overflowing strip shows the left arrow");
                    assert!(
                        g.scroll >= g.max_scroll - 1.0,
                        "{what}: the active (last) tab is in view: {g:?}"
                    );
                    assert!(!g.arrow_right, "{what}: nothing to the right of the last tab");
                } else {
                    assert!(!g.arrow_left && !g.arrow_right, "{what}: no arrows when all fit");
                }
                // the logo stays before the strip and keeps its width: the strip starts after "d256 Shell"
                assert!(g.left > 110.0, "{what}: {g:?}");
            }
        }
    }
}

#[test]
fn the_wheel_scrolls_the_strip_and_the_active_tab_is_brought_into_view() {
    let _g = lang();
    let mut h = bar("dark", 800, 30, 29);
    let g0 = geo(&h);
    assert!(g0.max_scroll > 0.0 && g0.scroll >= g0.max_scroll - 1.0, "{g0:?}");
    // the wheel up scrolls back (to the left)
    let over = egui::pos2(g0.left + 100.0, 20.0);
    h.hover_at(over);
    h.step();
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, 300.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: egui::Modifiers::NONE,
    });
    settle(&mut h);
    let g1 = geo(&h);
    assert!(g1.scroll < g0.scroll - 100.0, "{g0:?} -> {g1:?}");
    assert!(
        g1.arrow_left && g1.arrow_right,
        "scrolled to the middle: both arrows: {g1:?}"
    );
    // a click on the right arrow moves the strip right
    let right_arrow = egui::pos2(g1.right - 11.0, 40.0 - 3.0 - 15.0);
    h.hover_at(right_arrow);
    h.step();
    h.event(egui::Event::PointerButton {
        pos: right_arrow,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.event(egui::Event::PointerButton {
        pos: right_arrow,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    settle(&mut h);
    let g2 = geo(&h);
    assert!(g2.scroll > g1.scroll + 100.0, "{g1:?} -> {g2:?}");
    // another tab becomes the active one: it is scrolled into view
    let first = h.state().tabs.list()[1].id;
    h.state_mut().tabs.activate(first);
    settle(&mut h);
    // the old strip leaves 10 px before the tab: Home (104 px + gap) is scrolled out, the first tab is in view
    assert!(
        (geo(&h).scroll - 103.0).abs() <= 1.0,
        "the first tab is in view: {:?}",
        geo(&h)
    );
    // a tab opened now is the last one and the active one
    let id = h.state_mut().tabs.open_lazy(SavedTab::ssh("new", "Brand new", false));
    h.state_mut().tabs.activate(id);
    settle(&mut h);
    let g = geo(&h);
    assert!(g.scroll >= g.max_scroll - 1.0, "the new tab is in view: {g:?}");
    assert_fits(&g, 800, "after a new tab");
}

// -------------------------------------------------------------------------------------------- the old version's frames
fn near(a: [u8; 4], b: [u8; 4], tol: i32) -> bool {
    (0..3).all(|i| (a[i] as i32 - b[i] as i32).abs() <= tol)
}

/// Longest run of the page colour on `row` before the caption buttons = the active tab; the left and right edge.
fn active_edges(img: &RgbaImage, row: u32, bg: [u8; 4]) -> Option<(u32, u32)> {
    let limit = img.width().saturating_sub(CAPTION_W as u32);
    let (mut best, mut start): (Option<(u32, u32)>, Option<u32>) = (None, None);
    for x in 0..=limit {
        let hit = x < limit && near(img.get_pixel(x, row).0, bg, 3);
        match (hit, start) {
            (true, None) => start = Some(x),
            (false, Some(s)) => {
                if best.is_none_or(|(a, b)| x - s > b - a) {
                    best = Some((s, x));
                }
                start = None;
            }
            _ => {}
        }
    }
    best
}

/// The "+" glyph: where the pixels that differ from the bar's colour start after the active tab (rows 18..26).
fn plus_left(img: &RgbaImage, from: u32, chrome: [u8; 4]) -> Option<u32> {
    let limit = img.width().saturating_sub(CAPTION_W as u32);
    (from..limit).find(|&x| (18..26).any(|y| !near(img.get_pixel(x, y).0, chrome, 12)))
}

#[test]
fn frames_match_the_old_title_bar() {
    let _g = lang();
    if !pixels::on() {
        return;
    }
    let mut report = Vec::new();
    for theme in ["dark", "light"] {
        let tokens = Tokens::effective(&ThemeChoice {
            app_theme: theme,
            ..ThemeChoice::default()
        });
        let bg = tokens.term_bg.to_array();
        let chrome = tokens.chrome.to_array();
        for width in SIZES {
            for n in COUNTS {
                let name = format!("{theme}-{width}-{}tabs.png", n + 1);
                let mut h = bar(theme, width, n, n - 1);
                let full = h.render().expect("render the frame");
                let ours = image::imageops::crop_imm(&full, 0, 0, width, 40).to_image();
                let out = parity_dir().join("actual/titlebar");
                std::fs::create_dir_all(&out).unwrap();
                ours.save(out.join(&name)).unwrap();
                // the reference frames are not kept in git (bash rust/parity/rebuild-reference.sh makes them)
                let Ok(reference) = image::open(parity_dir().join("reference/titlebar").join(&name)) else {
                    report.push(format!("{name}: no reference (skipped)"));
                    continue;
                };
                let reference = reference.to_rgba8();
                assert_eq!(reference.width(), width, "{name}: width of the reference");
                let (a, b) = (active_edges(&ours, 30, bg), active_edges(&reference, 30, bg));
                let (pa, pb) = (
                    plus_left(&ours, a.map_or(0, |e| e.1) + 2, chrome),
                    plus_left(&reference, b.map_or(0, |e| e.1) + 2, chrome),
                );
                let ok = match (a, b, pa, pb) {
                    (Some(a), Some(b), Some(pa), Some(pb)) => {
                        (a.0 as i32 - b.0 as i32).abs() <= 1
                            && (a.1 as i32 - b.1 as i32).abs() <= 1
                            && (pa as i32 - pb as i32).abs() <= 1
                    }
                    _ => false,
                };
                report.push(format!(
                    "{name}: active tab {a:?} vs {b:?}, '+' at {pa:?} vs {pb:?} -> {}",
                    if ok { "ok" } else { "DIFFERS" }
                ));
            }
        }
    }
    let text = report.join("\n");
    std::fs::write(parity_dir().join("actual/titlebar/report.txt"), &text).unwrap();
    assert!(!text.contains("DIFFERS"), "\n{text}");
    let _ = WINDOW_SIZE;
}
