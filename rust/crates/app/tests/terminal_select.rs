//! Stage 5 (c): selection, copy / paste, scrolling, scrollback, search, links and combining characters of the widget
//! (egui_kittest, no server). The rules are those of the old version (xterm.js); see the probes in parity/bench/old-behaviour.spec.ts.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test helpers: a failure should stop the test

#[path = "common/pixels.rs"]
mod pixels;
use d256_app::setup;
use d256_app::terminal_view::{CursorKind, TermStyle, TermView, show as show_term};
use d256_term::{Proxy, Screen, Shared, Size};
use d256_theme::{ThemeChoice, Tokens, scheme_by_id};
use egui::{Event, Key, Modifiers, PointerButton, Pos2};
use egui_kittest::{Harness, kittest::Queryable};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const ORIGIN: (f32, f32) = (12.0, 12.0);
const CELL: (f32, f32) = (8.4, 18.0);

struct State {
    screen: Arc<Mutex<Screen>>,
    view: TermView,
    tokens: Tokens,
    sent: Vec<u8>,
    opened: Vec<String>,
    right_click_copy_paste: bool,
}

fn screen(cols: usize, rows: usize) -> Arc<Mutex<Screen>> {
    let proxy = Proxy::new(Shared::new(|| {}), |_| {});
    Arc::new(Mutex::new(Screen::new(
        Size { cols, rows },
        1000,
        CursorKind::Bar.shape(),
        proxy,
    )))
}

fn harness(scr: &Arc<Mutex<Screen>>, w: f32, h: f32) -> Harness<'static, State> {
    let tokens = Tokens::effective(&ThemeChoice::default());
    let st = State {
        screen: scr.clone(),
        view: TermView::default(),
        tokens,
        sent: vec![],
        opened: vec![],
        right_click_copy_paste: true,
    };
    let mut hn = Harness::builder()
        .with_size(egui::vec2(w, h))
        .with_step_dt(0.02)
        .with_context_setup(move |ctx| setup(ctx, &tokens))
        .build_ui_state(
            |ui, st: &mut State| {
                let mut style = TermStyle::new(scheme_by_id("campbell"), &st.tokens, 14.0, CursorKind::Bar);
                style.right_click_copy_paste = st.right_click_copy_paste;
                let out = show_term(ui, &st.screen, &style, &mut st.view);
                st.sent.extend(out.input);
                st.opened.extend(out.open_url);
                if let Some(sz) = out.size {
                    st.screen.lock().unwrap().resize(sz);
                }
            },
            st,
        );
    hn.run();
    // focus by a click (the scrollbar is a second node of the same role, so no query)
    hn.event(Event::PointerMoved(pos(1, 1)));
    hn.step();
    press(&mut hn, pos(1, 1), PointerButton::Primary, true, Modifiers::NONE);
    hn.step();
    press(&mut hn, pos(1, 1), PointerButton::Primary, false, Modifiers::NONE);
    hn.run();
    hn.state_mut().sent.clear();
    hn
}

/// A point inside a cell: `f` of its width from the left edge.
fn pos_f(col: usize, row: usize, f: f32) -> Pos2 {
    Pos2::new(
        ORIGIN.0 + CELL.0 * (col as f32 + f),
        ORIGIN.1 + CELL.1 * (row as f32 + 0.5),
    )
}

fn pos(col: usize, row: usize) -> Pos2 {
    pos_f(col, row, 0.5)
}

fn press(h: &mut Harness<'static, State>, p: Pos2, button: PointerButton, pressed: bool, m: Modifiers) {
    h.event(Event::PointerButton {
        pos: p,
        button,
        pressed,
        modifiers: m,
    });
}

/// Press in the left part of the first cell, move to the right part of the second, release: both cells are selected.
fn drag(h: &mut Harness<'static, State>, from: (usize, usize), to: (usize, usize)) {
    let (a, b) = (pos_f(from.0, from.1, 0.2), pos_f(to.0, to.1, 0.8));
    h.event(Event::PointerMoved(a));
    h.step();
    press(h, a, PointerButton::Primary, true, Modifiers::NONE);
    h.step();
    h.event(Event::PointerMoved(b));
    h.step();
    press(h, b, PointerButton::Primary, false, Modifiers::NONE);
    h.step();
}

fn click(h: &mut Harness<'static, State>, at: (usize, usize)) {
    h.event(Event::PointerMoved(pos(at.0, at.1)));
    h.step();
    press(h, pos(at.0, at.1), PointerButton::Primary, true, Modifiers::NONE);
    h.step();
    press(h, pos(at.0, at.1), PointerButton::Primary, false, Modifiers::NONE);
    h.step();
}

/// Let more than the double-click time pass (frames of 20 ms).
fn wait_a_while(h: &mut Harness<'static, State>) {
    for _ in 0..30 {
        h.step();
    }
}

fn key(h: &mut Harness<'static, State>, key: Key, modifiers: Modifiers) {
    h.event(Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    });
    h.step();
}

fn ctrl_shift() -> Modifiers {
    Modifiers {
        ctrl: true,
        shift: true,
        ..Modifiers::NONE
    }
}

fn copied(h: &Harness<'static, State>) -> Vec<String> {
    h.output()
        .platform_output
        .commands
        .iter()
        .filter_map(|c| match c {
            egui::OutputCommand::CopyText(t) => Some(t.clone()),
            _ => None,
        })
        .collect()
}

fn selection(h: &Harness<'static, State>) -> Option<String> {
    h.state().screen.lock().unwrap().selection_text()
}

fn out_dir() -> PathBuf {
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../parity/actual/dark");
    std::fs::create_dir_all(&d).unwrap();
    d
}

const TEXT: &str =
    "alpha-beta gamma_delta (in parens) /usr/lib/x.so\r\nsecond line here\r\nthird: https://example.com/a?b=1, end\r\n";

#[test]
fn drag_selects_and_ctrl_shift_c_copies_and_keeps_the_selection() {
    let scr = screen(80, 10);
    scr.lock().unwrap().feed(TEXT.as_bytes());
    let mut h = harness(&scr, 700.0, 260.0);
    drag(&mut h, (0, 0), (9, 0));
    assert_eq!(selection(&h).as_deref(), Some("alpha-beta"));
    // across lines
    drag(&mut h, (6, 0), (5, 1));
    assert_eq!(
        selection(&h).as_deref(),
        Some("beta gamma_delta (in parens) /usr/lib/x.so\nsecond")
    );
    key(&mut h, Key::C, ctrl_shift());
    assert_eq!(copied(&h), ["beta gamma_delta (in parens) /usr/lib/x.so\nsecond"]);
    assert!(h.state().sent.is_empty(), "Ctrl+Shift+C sends nothing to the server");
    assert!(selection(&h).is_some(), "the selection stays (old version)");
    // a single click clears it
    click(&mut h, (3, 4));
    assert!(selection(&h).is_none());
    h.run();
    h.get_by_role(egui::accesskit::Role::Unknown); // still alive
    if pixels::on() {
        let img = h.render().expect("render");
        img.save(out_dir().join("E10-terminal-selection.png")).unwrap();
    }
}

#[test]
fn ctrl_c_is_the_interrupt_even_with_a_selection_and_input_clears_the_selection() {
    let scr = screen(80, 10);
    scr.lock().unwrap().feed(TEXT.as_bytes());
    let mut h = harness(&scr, 700.0, 260.0);
    drag(&mut h, (0, 0), (9, 0));
    assert!(selection(&h).is_some());
    h.event(Event::Copy); // egui-winit: Ctrl+C
    h.step();
    assert_eq!(
        h.state().sent,
        [0x03],
        "Ctrl+C goes to the server as ^C, also with a selection"
    );
    assert!(copied(&h).is_empty());
    assert!(selection(&h).is_none(), "xterm.js drops the selection on input");
}

#[test]
fn double_click_selects_a_word_triple_click_the_line() {
    let scr = screen(80, 10);
    scr.lock().unwrap().feed(TEXT.as_bytes());
    let mut h = harness(&scr, 700.0, 260.0);
    let dbl = |h: &mut Harness<'static, State>, at: (usize, usize)| {
        click(h, at);
        click(h, at);
    };
    dbl(&mut h, (8, 0));
    assert_eq!(selection(&h).as_deref(), Some("alpha-beta"), "- is part of a word");
    h.state_mut().view = TermView::default();
    wait_a_while(&mut h);
    dbl(&mut h, (14, 0));
    assert_eq!(selection(&h).as_deref(), Some("gamma_delta"));
    wait_a_while(&mut h);
    dbl(&mut h, (42, 0));
    assert_eq!(
        selection(&h).as_deref(),
        Some("/usr/lib/x.so"),
        "/ and . are part of a word"
    );
    wait_a_while(&mut h);
    dbl(&mut h, (24, 0));
    assert_eq!(selection(&h).as_deref(), Some("in"), "parentheses separate words");
    wait_a_while(&mut h);
    click(&mut h, (3, 1));
    click(&mut h, (3, 1));
    click(&mut h, (3, 1));
    assert_eq!(selection(&h).as_deref(), Some("second line here\n"));
}

#[test]
fn right_button_copies_a_selection_and_clears_it() {
    let scr = screen(80, 10);
    scr.lock().unwrap().feed(TEXT.as_bytes());
    let mut h = harness(&scr, 700.0, 260.0);
    drag(&mut h, (0, 1), (5, 1));
    assert_eq!(selection(&h).as_deref(), Some("second"));
    h.event(Event::PointerMoved(pos(3, 1)));
    h.step();
    press(&mut h, pos(3, 1), PointerButton::Secondary, true, Modifiers::NONE);
    h.step();
    assert_eq!(copied(&h), ["second"]);
    assert!(selection(&h).is_none());
}

#[test]
fn paste_single_line_is_sent_bracketed_when_asked_multi_line_asks_first() {
    let scr = screen(80, 10);
    let mut h = harness(&scr, 700.0, 260.0);
    h.event(Event::Paste("ls -la".into()));
    h.step();
    assert_eq!(h.state().sent, b"ls -la");
    h.state_mut().sent.clear();
    scr.lock().unwrap().feed(b"\x1b[?2004h"); // bracketed paste on
    h.event(Event::Paste("ls".into()));
    h.step();
    assert_eq!(h.state().sent, b"\x1b[200~ls\x1b[201~");
    h.state_mut().sent.clear();
    // two lines: a confirmation, nothing is sent yet
    h.event(Event::Paste("echo one\necho two\r\necho three".into()));
    h.run();
    assert!(h.state().view.paste_pending());
    assert!(h.state().sent.is_empty());
    if pixels::on() {
        let img = h.render().expect("render");
        img.save(out_dir().join("E11-terminal-paste-warning.png")).unwrap();
    }
    // Ctrl+Enter pastes, line breaks become Enter
    key(&mut h, Key::Enter, Modifiers::COMMAND);
    h.run();
    assert!(!h.state().view.paste_pending());
    assert_eq!(h.state().sent, b"\x1b[200~echo one\recho two\recho three\x1b[201~");
    h.state_mut().sent.clear();
    // Esc cancels
    h.event(Event::Paste("a\nb".into()));
    h.run();
    assert!(h.state().view.paste_pending());
    key(&mut h, Key::Escape, Modifiers::NONE);
    h.run();
    assert!(!h.state().view.paste_pending());
    assert!(h.state().sent.is_empty());
    // a big single line (> 5 KB) asks as well
    h.event(Event::Paste("x".repeat(6000)));
    h.run();
    assert!(h.state().view.paste_pending());
}

#[test]
fn wheel_scrolls_three_lines_a_notch_page_keys_scroll_and_typing_returns_to_the_end() {
    let scr = screen(40, 10);
    for i in 0..100 {
        scr.lock().unwrap().feed(format!("line {i}\r\n").as_bytes());
    }
    let mut h = harness(&scr, 400.0, 220.0);
    let offset = |h: &Harness<'static, State>| h.state().screen.lock().unwrap().display_offset();
    h.event(Event::PointerMoved(pos(5, 3)));
    h.step();
    assert_eq!(offset(&h), 0);
    h.event(Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0.0, 1.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    });
    h.step();
    assert_eq!(offset(&h), 3, "one notch = 3 lines like xterm.js");
    h.event(Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0.0, -1.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    });
    h.step();
    assert_eq!(offset(&h), 0);
    let rows = h.state().screen.lock().unwrap().size().rows as i32;
    key(&mut h, Key::PageUp, Modifiers::SHIFT);
    assert_eq!(offset(&h) as i32, rows - 1, "Shift+PageUp = a page minus a line");
    assert!(h.state().sent.is_empty(), "nothing goes to the server");
    if pixels::on() {
        let img = h.render().expect("render");
        img.save(out_dir().join("E12-terminal-scrollback.png")).unwrap();
    }
    // typing goes to the server and the view back to the end
    h.event(Event::Text("x".into()));
    h.step();
    assert_eq!(h.state().sent, b"x");
    assert_eq!(offset(&h), 0);
    // the scrollbar: dragging its thumb scrolls
    let top = Pos2::new(400.0 - 6.0 - 8.0, 20.0);
    h.event(Event::PointerMoved(top));
    h.step();
    press(&mut h, top, PointerButton::Primary, true, Modifiers::NONE);
    h.step();
    h.event(Event::PointerMoved(top + egui::vec2(0.0, 1.0)));
    h.step();
    press(&mut h, top, PointerButton::Primary, false, Modifiers::NONE);
    h.step();
    assert!(
        offset(&h) > 50,
        "the thumb at the top = the oldest lines, offset {}",
        offset(&h)
    );
}

#[test]
fn search_selects_matches_scrolls_and_closes_with_escape() {
    let scr = screen(40, 8);
    for i in 0..60 {
        scr.lock().unwrap().feed(format!("row {i} needle {i}\r\n").as_bytes());
    }
    let mut h = harness(&scr, 400.0, 190.0);
    key(&mut h, Key::F, ctrl_shift());
    h.run();
    assert!(h.state().view.search_open());
    assert!(h.state().sent.is_empty());
    h.event(Event::Text("row 7 ".into()));
    h.run();
    assert_eq!(selection(&h).as_deref(), Some("row 7 "));
    let off = h.state().screen.lock().unwrap().display_offset();
    assert!(off > 0, "the match is in the history and was scrolled into view");
    if pixels::on() {
        let img = h.render().expect("render");
        img.save(out_dir().join("E13-terminal-search.png")).unwrap();
    }
    key(&mut h, Key::Enter, Modifiers::NONE);
    h.run();
    assert_eq!(
        selection(&h).as_deref(),
        Some("row 7 "),
        "the next one is the same text on another line"
    );
    key(&mut h, Key::Escape, Modifiers::NONE);
    h.run();
    assert!(!h.state().view.search_open());
}

#[test]
fn a_link_is_underlined_under_the_pointer_and_opens_on_click() {
    let scr = screen(80, 10);
    scr.lock().unwrap().feed(TEXT.as_bytes());
    let mut h = harness(&scr, 700.0, 260.0);
    h.event(Event::PointerMoved(pos(20, 2)));
    h.step();
    h.run();
    if pixels::on() {
        let img = h.render().expect("render");
        img.save(out_dir().join("E14-terminal-link-hover.png")).unwrap();
    }
    click(&mut h, (20, 2));
    assert_eq!(h.state().opened, ["https://example.com/a?b=1"]);
    click(&mut h, (3, 1));
    assert_eq!(h.state().opened.len(), 1, "no link there");
}

#[test]
fn combining_characters_are_drawn_on_their_base() {
    let scr = screen(40, 4);
    // NFC and NFD of the same words, one under the other
    scr.lock().unwrap().feed(
        "caf\u{e9} \u{438}\u{306} \u{435}\u{308} x\r\ncafe\u{301} \u{438}\u{306}\u{0306}x"
            .replace("\u{438}\u{306}\u{0306}x", "\u{438}\u{306} \u{435}\u{308} x")
            .as_bytes(),
    );
    let mut h = harness(&scr, 400.0, 120.0);
    h.run();
    if pixels::on() {
        let img = h.render().expect("render");
        img.save(out_dir().join("E15-terminal-combining.png")).unwrap();
    }
    let s = scr.lock().unwrap();
    // the combining marks sit in the same cell as their base: the second row has the same columns as the first
    assert_eq!(
        s.line_text(1)
            .chars()
            .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
            .count(),
        10
    );
}

#[test]
fn alt_drag_selects_a_block_and_dragging_above_the_text_scrolls_the_history() {
    let scr = screen(40, 8);
    for i in 0..60 {
        scr.lock()
            .unwrap()
            .feed(format!("row {i:02} abcdefghij\r\n").as_bytes());
    }
    let mut h = harness(&scr, 400.0, 190.0);
    // Alt + drag: a rectangle
    let (a, b) = (pos_f(8, 2, 0.2), pos_f(10, 4, 0.8));
    h.event(Event::PointerMoved(a));
    h.step();
    let alt = Modifiers {
        alt: true,
        ..Modifiers::NONE
    };
    press(&mut h, a, PointerButton::Primary, true, alt);
    h.step();
    h.event(Event::PointerMoved(b));
    h.step();
    press(&mut h, b, PointerButton::Primary, false, alt);
    h.step();
    let text = selection(&h).expect("a selection");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3, "{text:?}");
    assert!(lines.iter().all(|l| l.chars().count() == 3), "{text:?}");
    // drag up out of the text: the history scrolls while the button is held
    let start = pos_f(2, 5, 0.2);
    h.event(Event::PointerMoved(start));
    h.step();
    press(&mut h, start, PointerButton::Primary, true, Modifiers::NONE);
    h.step();
    let above = Pos2::new(60.0, 9.0);
    h.event(Event::PointerMoved(above));
    for _ in 0..6 {
        h.step();
    }
    let off = h.state().screen.lock().unwrap().display_offset();
    assert!(off >= 3, "the view scrolled up while dragging above the text: {off}");
    press(&mut h, above, PointerButton::Primary, false, Modifiers::NONE);
    h.step();
}
