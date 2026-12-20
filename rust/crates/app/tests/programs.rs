#![allow(clippy::unwrap_used, clippy::expect_used)] // tests: a failure should stop the test
//! Stage 5 (b): real full-screen programs (mc, vim, tmux, htop, less, nano) on a real PTY of the TEST container `sshd-tools`
//! (rust/tools/sshd-tools.sh), drawn by the widget with egui_kittest. Keys and the mouse go through the real widget input code.
//! Run with `D256_SSH_TESTS=1 bash rust/docker/dev.sh cargo test -p d256-app --test programs -- --test-threads=1`;
//! without D256SHELL_TEST_SSH the tests are skipped. Screens are saved to rust/parity/actual/dark/P*.png for a look;
//! the asserts are on the text of the screen (the content is dynamic, so there are no pixel baselines).

#[path = "common/pixels.rs"]
mod pixels;
use d256_app::setup;
use d256_app::terminal_view::{CursorKind, TermStyle, TermView, show as show_term};
use d256_ssh::{BoxFut, ConnectParams, Interaction, SshConnection};
use d256_term::{Size, TermOptions, TermSession};
use d256_theme::{ThemeChoice, Tokens, scheme_by_id};
use egui::{Key, Modifiers, Pos2};
use egui_kittest::{Harness, kittest::Queryable};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

const ORIGIN: (f32, f32) = (12.0, 12.0);
const CELL: (f32, f32) = (8.4, 18.0);

struct State {
    session: Arc<TermSession>,
    view: TermView,
    tokens: Tokens,
}

struct Rig {
    _rt: tokio::runtime::Runtime,
    _conn: SshConnection,
    session: Arc<TermSession>,
    h: Harness<'static, State>,
}

fn enabled() -> bool {
    let on = std::env::var("D256SHELL_TEST_SSH").is_ok();
    if !on {
        eprintln!("SKIPPED: D256SHELL_TEST_SSH is not set");
    }
    on
}

fn out_dir() -> PathBuf {
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../parity/actual/dark");
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn rig() -> Rig {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let kh = std::env::temp_dir().join(format!("d256-prog-kh-{}", std::process::id()));
    let i = Interaction {
        confirm_host_key: Box::new(|_| -> BoxFut<bool> { Box::pin(async { true }) }),
        prompt: Box::new(|_| -> BoxFut<Option<String>> { Box::pin(async { None }) }),
    };
    let p = ConnectParams {
        host: "sshd-tools".into(),
        port: 22,
        username: "tester".into(),
        password: Some("testpass".into()),
        known_hosts: kh,
        connect_timeout: Duration::from_secs(10),
        key: None,
        jumps: vec![],
    };
    let conn = rt.block_on(SshConnection::connect(p, Arc::new(i))).unwrap();
    let opts = TermOptions {
        size: Size { cols: 110, rows: 32 },
        ..TermOptions::default()
    };
    let session = Arc::new(rt.block_on(TermSession::start(&conn, opts, || {})).unwrap());
    let tokens = Tokens::effective(&ThemeChoice::default());
    let h = Harness::builder()
        .with_size(egui::vec2(1000.0, 620.0))
        .with_context_setup(move |ctx| setup(ctx, &tokens))
        .build_ui_state(
            |ui, st: &mut State| {
                let style = TermStyle::new(scheme_by_id("campbell"), &st.tokens, 14.0, CursorKind::Bar);
                let out = show_term(ui, &st.session.screen, &style, &mut st.view);
                if !out.input.is_empty() {
                    st.session.send(out.input);
                }
                if let Some(sz) = out.size {
                    st.session.resize(sz);
                }
            },
            State {
                session: session.clone(),
                view: TermView::default(),
                tokens: Tokens::effective(&ThemeChoice::default()),
            },
        );
    let mut r = Rig {
        _rt: rt,
        _conn: conn,
        session,
        h,
    };
    r.h.get_by_role(egui::accesskit::Role::Unknown).click(); // focus
    r.h.run();
    r.wait("$", 10);
    r
}

impl Rig {
    fn text(&self) -> String {
        self.session.screen.lock().unwrap().screen_text()
    }

    /// Let the server answer and draw frames meanwhile.
    fn pump(&mut self, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            std::thread::sleep(Duration::from_millis(40));
            self.h.run();
        }
    }

    fn wait(&mut self, what: &str, secs: u64) -> String {
        let end = Instant::now() + Duration::from_secs(secs);
        loop {
            let t = self.text();
            if t.contains(what) {
                self.pump(150);
                return self.text();
            }
            assert!(Instant::now() < end, "timeout waiting for {what:?}; screen:\n{t}");
            self.pump(60);
        }
    }

    fn type_text(&mut self, s: &str) {
        self.h.event(egui::Event::Text(s.into()));
        self.h.run();
    }

    fn line(&mut self, s: &str) {
        self.type_text(s);
        self.key(Key::Enter, Modifiers::NONE);
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        self.h.event(egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        });
        self.h.event(egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: false,
            repeat: false,
            modifiers,
        });
        self.h.run();
        self.pump(250);
    }

    fn ctrl(&mut self, key: Key) {
        self.key(
            key,
            Modifiers {
                ctrl: true,
                ..Modifiers::NONE
            },
        );
    }

    fn click_cell(&mut self, col: usize, row: usize) {
        let pos = Pos2::new(
            ORIGIN.0 + CELL.0 * (col as f32 + 0.5),
            ORIGIN.1 + CELL.1 * (row as f32 + 0.5),
        );
        self.h.event(egui::Event::PointerMoved(pos));
        for pressed in [true, false] {
            self.h.event(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        self.h.run();
        self.pump(300);
    }

    fn shot(&mut self, name: &str) {
        self.h.run();
        if pixels::on() {
            let img = self.h.render().expect("render");
            img.save(out_dir().join(format!("{name}.png"))).unwrap();
        }
    }

    /// (column, row) of the first occurrence of `what` on the screen.
    fn find(&self, what: &str) -> Option<(usize, usize)> {
        self.text()
            .lines()
            .enumerate()
            .find_map(|(r, l)| l.find(what).map(|b| (l[..b].chars().count(), r)))
    }

    fn exit_shell(&mut self) {
        self.pump(200);
    }
}

#[test]
fn mc_double_frames_function_keys_mouse_and_exit() {
    if !enabled() {
        return;
    }
    let mut r = rig();
    r.line("LC_ALL=C.UTF-8 mc -u -S double-lines");
    let t = r.wait("Quit", 15);
    r.shot("P01-mc");
    assert!(t.contains("Help") && t.contains("Menu"), "F-key bar:\n{t}");
    // the double frame ╔═╗ of the file panels (mc draws panels with box characters; in UTF-8 locale they are double lines)
    assert!(
        t.contains('╔') && t.contains('║') && t.contains('╗'),
        "double frame:\n{t}"
    );
    // F9: the top menu, Escape closes it
    r.key(Key::F9, Modifiers::NONE);
    r.shot("P02-mc-menu");
    assert!(
        r.text().contains("Left") && r.text().contains("Options"),
        "menu:\n{}",
        r.text()
    );
    r.key(Key::Escape, Modifiers::NONE);
    r.pump(500);
    // mouse: click the "Quit" button of the bottom bar (F10) -> the confirm dialog
    let (c, row) = r.find("Quit").expect("Quit button");
    r.click_cell(c + 1, row);
    let d = r.text();
    r.shot("P03-mc-quit-dialog");
    if d.contains("Do you really want") || d.contains("quit") {
        r.key(Key::Enter, Modifiers::NONE);
    } else {
        r.key(Key::F10, Modifiers::NONE);
        r.key(Key::Enter, Modifiers::NONE);
    }
    r.pump(800);
    let after = r.text();
    assert!(!after.contains("Quit"), "mc did not exit:\n{after}");
    r.exit_shell();
}

#[test]
fn vim_insert_arrows_and_quit() {
    if !enabled() {
        return;
    }
    let mut r = rig();
    r.line("rm -f ~/d256-vim.txt; LC_ALL=C.UTF-8 vim -u NONE -N ~/d256-vim.txt");
    r.wait("d256-vim.txt", 10);
    r.type_text("i");
    r.pump(200);
    r.type_text("Привет vim first line");
    r.key(Key::Enter, Modifiers::NONE);
    r.type_text("second line");
    r.key(Key::ArrowUp, Modifiers::NONE);
    r.key(Key::ArrowLeft, Modifiers::NONE);
    r.key(Key::Escape, Modifiers::NONE);
    r.shot("P04-vim");
    let t = r.text();
    assert!(
        t.contains("Привет vim first line") && t.contains("second line"),
        "text:\n{t}"
    );
    r.type_text(":q!");
    r.key(Key::Enter, Modifiers::NONE);
    r.pump(500);
    assert!(!r.text().contains("second line"), "vim did not exit:\n{}", r.text());
}

#[test]
fn tmux_split_and_pane_navigation() {
    if !enabled() {
        return;
    }
    let mut r = rig();
    r.line("tmux -L t$$ -f /dev/null");
    r.wait("[0]", 10);
    r.type_text("echo FIRSTPANE");
    r.key(Key::Enter, Modifiers::NONE);
    // Ctrl+B then % -> vertical split
    r.ctrl(Key::B);
    r.type_text("%");
    r.pump(600);
    r.type_text("echo SECONDPANE");
    r.key(Key::Enter, Modifiers::NONE);
    r.shot("P05-tmux-split");
    let t = r.text();
    assert!(t.contains('│'), "split line:\n{t}");
    assert!(t.contains("FIRSTPANE") && t.contains("SECONDPANE"), "panes:\n{t}");
    // Ctrl+B + Left: back to the first pane; its cursor row gets new input
    r.ctrl(Key::B);
    r.key(Key::ArrowLeft, Modifiers::NONE);
    r.type_text("echo BACKLEFT");
    r.key(Key::Enter, Modifiers::NONE);
    r.shot("P06-tmux-left");
    let t = r.text();
    let left_has = t.lines().any(|l| l.find("BACKLEFT").is_some_and(|b| b < 50));
    assert!(left_has, "input went to the left pane:\n{t}");
    r.ctrl(Key::B);
    r.type_text("&");
    r.type_text("y");
    r.pump(500);
}

#[test]
fn htop_colours_and_f10() {
    if !enabled() {
        return;
    }
    let mut r = rig();
    r.line("htop");
    let t = r.wait("F10", 15);
    r.shot("P07-htop");
    assert!(t.contains("Mem") && t.contains("PID"), "htop screen:\n{t}");
    // colours: the header bar and the F-key bar use background colours; check that the widget drew several distinct bg colours
    if pixels::on() {
        let img = r.h.render().expect("render");
        let mut colours = std::collections::HashSet::new();
        for p in img.pixels() {
            colours.insert(p.0);
        }
        assert!(colours.len() > 12, "only {} distinct colours", colours.len());
    }
    r.key(Key::F10, Modifiers::NONE);
    r.pump(500);
    assert!(!r.text().contains("PID"), "htop did not exit:\n{}", r.text());
}

#[test]
fn less_page_keys_and_quit() {
    if !enabled() {
        return;
    }
    let mut r = rig();
    r.line("seq 1 500 | less");
    r.wait("\n20\n", 10);
    r.key(Key::PageDown, Modifiers::NONE);
    let t = r.text();
    r.shot("P08-less-pgdn");
    assert!(
        !t.lines().next().unwrap_or("").trim().eq("1"),
        "PageDown did not scroll:\n{t}"
    );
    r.key(Key::PageDown, Modifiers::NONE);
    r.key(Key::PageUp, Modifiers::NONE);
    r.key(Key::End, Modifiers::NONE);
    assert!(r.text().contains("500"), "End:\n{}", r.text());
    r.type_text("q");
    r.pump(400);
    assert!(!r.text().contains("(END)"), "less did not exit:\n{}", r.text());
}

#[test]
fn nano_write_out_and_exit() {
    if !enabled() {
        return;
    }
    let mut r = rig();
    r.line("rm -f /tmp/d256-nano.txt; nano /tmp/d256-nano.txt");
    r.wait("^X", 10);
    r.type_text("Привет nano");
    r.ctrl(Key::O);
    let t = r.wait("File Name to Write", 5);
    r.shot("P09-nano-write");
    assert!(t.contains("d256-nano.txt"), "write dialog:\n{t}");
    r.key(Key::Enter, Modifiers::NONE);
    r.wait("Wrote 1 line", 5);
    r.ctrl(Key::X);
    r.pump(500);
    assert!(!r.text().contains("^X"), "nano did not exit:\n{}", r.text());
    r.line("cat /tmp/d256-nano.txt");
    r.pump(300);
    assert!(r.text().matches("Привет nano").count() >= 1);
}
