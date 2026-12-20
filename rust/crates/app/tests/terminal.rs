//! Stage 5 (a): the terminal widget with egui_kittest: colours, attributes, Cyrillic, wide characters, cursor, basic input,
//! size -> cells, and the cost of drawing a flood of output (frames per second of the egui side, without GPU rasterising).

#![allow(clippy::expect_used, clippy::unwrap_used)] // test helpers: a failure should stop the test

#[path = "common/pixels.rs"]
mod pixels;
use d256_app::setup;
use d256_app::terminal_view::{CursorKind, TermStyle, TermView, show as show_term};
use d256_term::{Proxy, Screen, Shared, Size};
use d256_theme::{ThemeChoice, Tokens, scheme_by_id};
use egui::Key;
use egui_kittest::{Harness, kittest::Queryable};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

struct State {
    view: TermView,
    tokens: Tokens,
    opened: Vec<String>,
    screen: Arc<Mutex<Screen>>,
    sent: Vec<u8>,
    resized: Option<Size>,
    scheme: &'static str,
}

fn screen(cols: usize, rows: usize) -> Arc<Mutex<Screen>> {
    let proxy = Proxy::new(Shared::new(|| {}), |_| {});
    Arc::new(Mutex::new(Screen::new(
        Size { cols, rows },
        10_000,
        CursorKind::Bar.shape(),
        proxy,
    )))
}

fn harness(w: f32, h: f32, st: State) -> Harness<'static, State> {
    let tokens = Tokens::effective(&ThemeChoice::default());
    let mut hn = Harness::builder()
        .with_size(egui::vec2(w, h))
        .with_context_setup(move |ctx| setup(ctx, &tokens))
        .build_ui_state(
            |ui, st: &mut State| {
                let style = TermStyle::new(scheme_by_id(st.scheme), &st.tokens, 14.0, CursorKind::Bar);
                let out = show_term(ui, &st.screen, &style, &mut st.view);
                st.opened.extend(out.open_url);
                st.sent.extend(out.input);
                if let Some(sz) = out.size {
                    st.screen.lock().unwrap().resize(sz);
                    st.resized = Some(sz);
                }
            },
            st,
        );
    hn.run();
    hn
}

fn sample() -> String {
    let mut s = String::new();
    s.push_str("\x1b[1;32mtester@sshd\x1b[0m:\x1b[1;34m~\x1b[0m$ ls --color\r\n");
    s.push_str("\x1b[1;34mzone\x1b[0m  \x1b[0;32mrun.sh\x1b[0m  \x1b[0;36mlink\x1b[0m  file.txt\r\n");
    for i in 0..8 {
        s.push_str(&format!("\x1b[4{i}m  \x1b[0m"));
    }
    for i in 0..8 {
        s.push_str(&format!("\x1b[10{i}m  \x1b[0m"));
    }
    s.push_str("\r\n");
    for i in 16..52 {
        s.push_str(&format!("\x1b[48;5;{i}m \x1b[0m"));
    }
    s.push_str("\r\n");
    for i in 0..64 {
        s.push_str(&format!("\x1b[48;2;{};{};{}m \x1b[0m", i * 4, 255 - i * 4, 128));
    }
    s.push_str("\r\n\x1b[1mbold\x1b[0m \x1b[2mdim\x1b[0m \x1b[4munderline\x1b[0m \x1b[7minverse\x1b[0m \x1b[9mstrike\x1b[0m \x1b[31;1mred bold\x1b[0m\r\n");
    s.push_str("Привет, мир! Съешь ещё этих мягких французских булок.\r\n");
    s.push_str("wide: 😀😎 ok | box: ┌─┬─┐ │ │ │ └─┴─┘ | arrows: ←↑→↓ ✓\r\n");
    s.push_str("tester@sshd:~$ ");
    s
}

fn out_dir() -> PathBuf {
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../parity/actual/dark");
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn ansi_sample_renders_and_matches_the_baseline() {
    let scr = screen(100, 30);
    scr.lock().unwrap().feed(sample().as_bytes());
    let st = State {
        view: TermView::default(),
        tokens: Tokens::effective(&ThemeChoice::default()),
        opened: vec![],
        screen: scr,
        sent: vec![],
        resized: None,
        scheme: "campbell",
    };
    let mut h = harness(840.0, 520.0, st);
    if pixels::on() {
        let img = h.render().expect("render");
        img.save(out_dir().join("E01-terminal-ansi.png")).unwrap();
    }
    if pixels::on() {
        h.snapshot("terminal_ansi");
    }
}

#[test]
fn typing_gives_bytes_and_application_cursor_mode_changes_arrows() {
    let scr = screen(80, 24);
    let st = state_with(scr.clone());
    let mut h = harness(640.0, 400.0, st);
    // focus by a click
    h.get_by_role(egui::accesskit::Role::Unknown).click();
    h.run();
    h.event(egui::Event::Text("ls -la".into()));
    h.key_press(Key::Enter);
    h.key_press(Key::ArrowUp);
    h.key_press(Key::Backspace);
    h.run();
    assert_eq!(h.state().sent, b"ls -la\r\x1b[A\x7f");
    scr.lock().unwrap().feed(b"\x1b[?1h"); // DECCKM: application cursor keys
    h.state_mut().sent.clear();
    h.key_press(Key::ArrowUp);
    h.run();
    assert_eq!(h.state().sent, b"\x1bOA");
}

fn state_with(scr: Arc<Mutex<Screen>>) -> State {
    State {
        view: TermView::default(),
        tokens: Tokens::effective(&ThemeChoice::default()),
        opened: vec![],
        screen: scr,
        sent: vec![],
        resized: None,
        scheme: "campbell",
    }
}

fn key(h: &mut Harness<'static, State>, key: Key, modifiers: egui::Modifiers) {
    h.event(egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    });
    h.run();
}

fn ctrl() -> egui::Modifiers {
    egui::Modifiers {
        ctrl: true,
        ..Default::default()
    }
}
fn alt() -> egui::Modifiers {
    egui::Modifiers {
        alt: true,
        ..Default::default()
    }
}

#[test]
fn ctrl_alt_function_keys_and_copy_cut_events() {
    let scr = screen(80, 24);
    let mut h = harness(640.0, 400.0, state_with(scr));
    h.get_by_role(egui::accesskit::Role::Unknown).click();
    h.run();
    h.state_mut().sent.clear();
    key(&mut h, Key::D, ctrl()); // EOF
    key(&mut h, Key::A, ctrl());
    key(&mut h, Key::OpenBracket, ctrl());
    key(&mut h, Key::X, alt());
    key(&mut h, Key::F1, Default::default());
    key(&mut h, Key::F5, Default::default());
    key(&mut h, Key::F10, Default::default());
    key(&mut h, Key::ArrowLeft, ctrl());
    key(
        &mut h,
        Key::Delete,
        egui::Modifiers {
            shift: true,
            ..Default::default()
        },
    );
    key(
        &mut h,
        Key::Tab,
        egui::Modifiers {
            shift: true,
            ..Default::default()
        },
    );
    // egui-winit turns Ctrl+C / Ctrl+X into Copy / Cut events
    h.event(egui::Event::Copy);
    h.event(egui::Event::Cut);
    h.run();
    assert_eq!(
        h.state().sent,
        b"\x04\x01\x1b\x1bx\x1bOP\x1b[15~\x1b[21~\x1b[1;5D\x1b[3;2~\x1b[Z\x03\x18"
    );
}

fn move_to(h: &mut Harness<'static, State>, x: f32, y: f32) {
    h.event(egui::Event::PointerMoved(egui::pos2(x, y)));
    h.run();
}

fn click_at(h: &mut Harness<'static, State>, x: f32, y: f32, button: egui::PointerButton) {
    let pos = egui::pos2(x, y);
    move_to(h, x, y);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Default::default(),
        });
        h.run();
    }
}

#[test]
fn mouse_reports_follow_the_modes_and_the_wheel_moves_the_cursor_in_the_alternate_screen() {
    let scr = screen(80, 24);
    let mut h = harness(640.0, 400.0, state_with(scr.clone()));
    // no mouse mode: nothing is sent
    click_at(&mut h, 20.0, 20.0, egui::PointerButton::Primary);
    assert!(h.state().sent.is_empty(), "{:?}", h.state().sent);
    // SGR mouse: the first cell is at (4,4) px padding; a click at the first cell -> 1;1
    scr.lock().unwrap().feed(b"\x1b[?1000h\x1b[?1006h");
    h.run();
    h.state_mut().sent.clear();
    click_at(&mut h, 16.0, 16.0, egui::PointerButton::Primary);
    assert_eq!(String::from_utf8_lossy(&h.state().sent), "\x1b[<0;1;1M\x1b[<0;1;1m");
    h.state_mut().sent.clear();
    click_at(
        &mut h,
        12.0 + 8.4 * 10.0 + 2.0,
        12.0 + 18.0 * 3.0 + 2.0,
        egui::PointerButton::Secondary,
    );
    let got = String::from_utf8_lossy(&h.state().sent).to_string();
    assert!(got.starts_with("\x1b[<2;11;4M"), "{got:?}");
    // wheel with a mouse mode: wheel report
    h.state_mut().sent.clear();
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0.0, 1.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: Default::default(),
    });
    h.run();
    assert!(
        String::from_utf8_lossy(&h.state().sent).starts_with("\x1b[<64;"),
        "{:?}",
        h.state().sent
    );
    // alternate screen without mouse mode (less, man): the wheel sends arrows
    scr.lock().unwrap().feed(b"\x1b[?1000l\x1b[?1049h");
    h.run();
    h.state_mut().sent.clear();
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0.0, -1.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: Default::default(),
    });
    h.run();
    assert_eq!(h.state().sent, b"\x1b[B\x1b[B\x1b[B");
}

#[test]
fn box_drawing_sheet_and_a_double_frame_like_mc() {
    let scr = screen(100, 36);
    {
        let mut s = scr.lock().unwrap();
        // every box-drawing character, 16 per row
        for row in 0..8u32 {
            for col in 0..16u32 {
                let c = char::from_u32(0x2500 + row * 16 + col).unwrap();
                s.feed(format!("{c} ").as_bytes());
            }
            s.feed(b"\r\n");
        }
        s.feed("\r\n▀▁▂▃▄▅▆▇█ ▉▊▋▌▍▎▏▐ ░▒▓ ▔▕ ▖▗▘▙▚▛▜▝▞▟\r\n\r\n".as_bytes());
        // a Midnight Commander style window: double frame, single separators
        s.feed("\x1b[44;37m╔═══════ Left ═══════╗╔═══════ Right ══════╗\r\n".as_bytes());
        s.feed("║ Name     │ Size  │ Date ║║ Name     │ Size  │ Date║\r\n".as_bytes());
        s.feed("╟──────────┼───────┼──────╢╟──────────┼───────┼─────╢\r\n".as_bytes());
        s.feed("║ file.txt │ 1234  │ Jan  ║║ ..       │ UP--  │ Jan ║\r\n".as_bytes());
        s.feed("╠══════════╧═══════╧══════╣╠══════════╧═══════╧═════╣\r\n".as_bytes());
        s.feed("╚═════════════════════════╝╚════════════════════════╝\x1b[0m\r\n".as_bytes());
        s.feed("╒═╤═╕ ╓─╥─╖ ╭──╮ ╰──╯ ┏━┳━┓ ┗━┻━┛\r\n".as_bytes());
    }
    let mut h = harness(900.0, 700.0, state_with(scr));
    if pixels::on() {
        let img = h.render().expect("render");
        img.save(out_dir().join("E02-terminal-box.png")).unwrap();
    }
    if pixels::on() {
        h.snapshot("terminal_box");
    }
}

#[test]
fn widget_size_gives_columns_and_rows() {
    let scr = screen(80, 24);
    let st = state_with(scr.clone());
    let h = harness(800.0, 480.0, st);
    let sz = h.state().resized.expect("a different size was reported");
    // 800 px wide minus 8 px padding / cell width of 14 px JetBrains Mono (~8.4 px): about 94 columns; 480 -> about 24-26 rows
    assert!((85..=100).contains(&sz.cols) && (20..=30).contains(&sz.rows), "{sz:?}");
    assert_eq!(scr.lock().unwrap().size(), sz);
}

#[test]
fn flood_of_output_frame_cost() {
    // `yes` / `cat` of a big file: every frame brings a new screenful; measure what the egui side costs per frame:
    // layout of the grid + tessellation into triangles (the GPU part is not measured here)
    let scr = screen(160, 45);
    let ctx = egui::Context::default();
    let tokens = Tokens::effective(&ThemeChoice::default());
    setup(&ctx, &tokens);
    let frame = |ctx: &egui::Context| {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 800.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            let style = TermStyle::new(scheme_by_id("campbell"), &tokens, 14.0, CursorKind::Bar);
            show_term(ui, &scr, &style, &mut TermView::default());
        });
        out.textures_delta.clear(); // not uploaded anywhere in this measurement
        ctx.tessellate(out.shapes, out.pixels_per_point)
            .iter()
            .map(|c| match &c.primitive {
                egui::epaint::Primitive::Mesh(m) => m.vertices.len(),
                _ => 0,
            })
            .sum::<usize>()
    };
    frame(&ctx); // fonts and glyph atlas warm-up
    let line_yes = "y\r\n".repeat(60);
    // different text every frame (like real output): the galley cache of egui cannot help
    let cat = |n: usize| -> String {
        (0..45)
            .map(|i| {
                format!(
                    "\x1b[3{}m{:0>160}\x1b[0m\r\n",
                    i % 8,
                    (n * 45 + i) * 7919 % 1_000_000_007
                )
            })
            .collect()
    };
    for name in ["yes (short lines, scrolling)", "cat (full 160x45 coloured screens)"] {
        let frames = 200;
        let mut feed = std::time::Duration::ZERO;
        let (mut verts, t0) = (0, Instant::now());
        for n in 0..frames {
            let chunk = if name.starts_with("yes") {
                line_yes.clone()
            } else {
                cat(n)
            };
            let f = Instant::now();
            scr.lock().unwrap().feed(chunk.as_bytes());
            feed += f.elapsed();
            verts += frame(&ctx);
        }
        let total = t0.elapsed().as_secs_f64();
        let sz = scr.lock().unwrap().size();
        eprintln!(
            "MEASURE {name}: {frames} frames in {total:.2} s = {:.0} frames/s ({:.2} ms/frame, of it parsing {:.2} ms; {} vertices per frame; grid {}x{})",
            frames as f64 / total,
            total * 1000.0 / frames as f64,
            feed.as_secs_f64() * 1000.0 / frames as f64,
            verts / frames,
            sz.cols,
            sz.rows
        );
    }
}
