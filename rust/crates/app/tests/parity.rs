//! Parity snapshots of Stage 3: render the empty main window with egui_kittest at the size of the reference screenshots (1280x800)
//! and write it to rust/parity/actual/<theme>/<name>.png; `rust/parity/compare.sh` then compares it with the old UI's reference.
//! A regression baseline is kept in tests/snapshots (egui_kittest `snapshot`).

#![allow(clippy::expect_used, clippy::unwrap_used)] // test helpers: a failure should stop the test

#[path = "common/pixels.rs"]
mod pixels;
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
    if !pixels::on() {
        return;
    }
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
    if crate::pixels::on() {
        h.snapshot("home_empty_dark");
    }
}

// ---------------------------------------------------------------------------------------------- 6(a): start screens

mod start_screens {
    use super::out_dir;
    use d256_app::data::{Data, Job};
    use d256_app::lock_screen::{ChangeMaster, LockScreen};
    use d256_app::{AppState, WINDOW_SIZE, setup, show_auth};
    use d256_core::vault::KdfParams;
    use d256_theme::{ThemeChoice, Tokens};
    use egui_kittest::{Harness, kittest::Queryable};
    use std::time::{Duration, Instant};
    use zeroize::Zeroizing;

    type Rig = (LockScreen, AppState, Data, Instant);
    const MASTER: &str = "master-pass-1";

    fn rig(theme: &str, name: &str, with_vault: bool) -> Harness<'static, Rig> {
        let tokens = Tokens::effective(&ThemeChoice {
            app_theme: theme,
            ..ThemeChoice::default()
        });
        let dir = std::env::temp_dir().join(format!("d256-parity-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dirs = d256_core::paths::prepare(dir).expect("data folder");
        let now = Instant::now();
        let kdf = KdfParams {
            m_cost_kib: 64,
            t_cost: 1,
            p_cost: 1,
        };
        let mut data = Data::open(dirs, kdf, now).expect("open");
        if with_vault {
            data.begin(Job::Create, Zeroizing::new(MASTER.to_owned()));
            while data.poll(now).is_none() {
                std::thread::sleep(Duration::from_millis(5));
            }
            data.lock();
        }
        let state = AppState {
            tokens,
            ..AppState::default()
        };
        let mut h = Harness::builder()
            .with_size(egui::vec2(WINDOW_SIZE.0, WINDOW_SIZE.1))
            .with_context_setup(move |ctx| setup(ctx, &tokens))
            .build_ui_state(
                |ui, (lock, st, data, now): &mut Rig| show_auth(ui, st, |ui, st| lock.show(ui, st, data, *now)),
                (LockScreen::new(), state, data, now),
            );
        h.run();
        h
    }

    fn shoot(h: &mut Harness<'static, Rig>, theme: &str, name: &str) {
        h.run();
        if !crate::pixels::on() {
            return;
        }
        h.render()
            .expect("render the frame")
            .save(out_dir(theme).join(format!("{name}.png")))
            .expect("save the snapshot");
    }

    fn type_into(h: &mut Harness<'static, Rig>, label: &str, text: &str) {
        h.get_by_label(label).focus();
        h.run();
        h.get_by_label(label).type_text(text);
        h.run();
    }

    fn settle(h: &mut Harness<'static, Rig>) {
        for _ in 0..2000 {
            h.step();
            if h.state().2.busy().is_none() {
                h.step();
                h.step();
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// A07 / A08: the "Change master password" dialog over the main window.
    pub fn change_master(theme: &str) {
        let _g = crate::LANG.lock().unwrap_or_else(|e| e.into_inner());
        d256_core::i18n::set_language("en");
        let h = rig(theme, "change", true);
        let (lock, mut st, mut data, now) = h.into_state();
        drop(lock);
        data.begin(Job::Unlock, Zeroizing::new(MASTER.to_owned()));
        while data.poll(now).is_none() {
            std::thread::sleep(Duration::from_millis(5));
        }
        st.locked = false;
        let tokens = st.tokens;
        type Cm = (AppState, Data, ChangeMaster, Instant);
        let mut h: Harness<'static, Cm> = Harness::builder()
            .with_size(egui::vec2(WINDOW_SIZE.0, WINDOW_SIZE.1))
            .with_context_setup(move |ctx| setup(ctx, &tokens))
            .build_ui_state(
                |ui, (st, data, cm, now): &mut Cm| {
                    d256_app::show(ui, st);
                    cm.show(ui.ctx(), st, data, *now);
                },
                (st, data, ChangeMaster::default(), now),
            );
        h.run();
        let shot = |h: &mut Harness<'static, Cm>, name: &str| {
            h.run();
            if !crate::pixels::on() {
                return;
            }
            h.render()
                .expect("render the frame")
                .save(out_dir(theme).join(format!("{name}.png")))
                .expect("save the snapshot");
        };
        shot(&mut h, "A07-change-master");
        for (label, text) in [
            ("Current master password", "short"),
            ("New master password", "abcdefghijklmnopqrst"),
            ("Repeat the new password", "abcdefghijklmnopqrst"),
        ] {
            h.get_by_label(label).focus();
            h.run();
            h.get_by_label(label).type_text(text);
            h.run();
        }
        h.get_by_label("Edit").click();
        h.run();
        shot(&mut h, "A08-change-master-error");
    }

    pub fn all(theme: &str) {
        let _g = crate::LANG.lock().unwrap_or_else(|e| e.into_inner());
        d256_core::i18n::set_language("en");
        // A01 / A02 / A03: first run
        let mut h = rig(theme, "setup", false);
        shoot(&mut h, theme, "A01-setup");
        type_into(&mut h, "Master password (at least 8 characters)", "short");
        type_into(&mut h, "Repeat the master password", "short");
        h.get_by_label("Create vault").click();
        h.run();
        shoot(&mut h, theme, "A02-setup-too-short");
        h.state_mut().0 = LockScreen::new();
        h.run();
        type_into(&mut h, "Master password (at least 8 characters)", "abcdefgh");
        type_into(&mut h, "Repeat the master password", "abcdefgx");
        h.get_by_label("Create vault").click();
        h.run();
        shoot(&mut h, theme, "A03-setup-mismatch");
        // A05 / A06: unlock
        let mut h = rig(theme, "unlock", true);
        shoot(&mut h, theme, "A05-unlock");
        type_into(&mut h, "Master password", "wrong-master");
        h.get_by_label("Unlock").click();
        settle(&mut h);
        shoot(&mut h, theme, "A06-unlock-wrong");
        // A201: damaged file with a backup
        let mut h = rig(theme, "damaged", true);
        std::fs::copy(h.state().2.dirs.vault(), h.state().2.dirs.vault_bak()).expect("backup");
        std::fs::write(
            h.state().2.dirs.vault(),
            b"damaged damaged damaged damaged damaged damaged damaged damaged",
        )
        .expect("damage");
        type_into(&mut h, "Master password", MASTER);
        h.get_by_label("Unlock").click();
        settle(&mut h);
        shoot(&mut h, theme, "A201-vault-damaged");
        let _ = ChangeMaster::default();
    }
}

#[test]
fn start_screens_dark() {
    start_screens::all("dark");
}

#[test]
fn change_master_dark() {
    start_screens::change_master("dark");
}

#[test]
fn change_master_light() {
    start_screens::change_master("light");
}

#[test]
fn start_screens_light() {
    start_screens::all("light");
}

static LANG: std::sync::Mutex<()> = std::sync::Mutex::new(());

// ---------------------------------------------------------------------------------------------- 6(b): tabs and dialogs

mod tab_shots {
    use super::out_dir;
    use d256_app::connect::{Ask, Failure};
    use d256_app::tabs::{Env, LinkState, TerminalTab};
    use d256_app::{Action, Confirm};
    use d256_app::{AppState, WINDOW_SIZE, setup, show};
    use d256_core::paths::prepare;
    use d256_core::settings::Settings;
    use d256_core::vault::Server;
    use d256_ssh::openssh::EnginePref;
    use d256_ssh::{AuthPrompt, HostKeyInfo};
    use d256_theme::{ThemeChoice, Tokens};
    use egui_kittest::{Harness, kittest::Queryable};
    use std::sync::Arc;

    fn server(name: &str) -> Server {
        Server {
            id: name.into(),
            name: name.into(),
            host: "sshd-password".into(),
            port: 22,
            username: "tester".into(),
            password: "x".into(),
            kind: "ssh".into(),
            initial_dir: None,
            ssh_extra_args: None,
            key_path: None,
            key_passphrase: String::new(),
            key_data: String::new(),
            created: 0,
            updated: 0,
        }
    }

    fn info() -> HostKeyInfo {
        HostKeyInfo {
            host: "sshd-password".into(),
            port: 22,
            key_type: "ssh-ed25519".into(),
            fingerprint: "SHA256:0123456789abcdefghijklmnopqrstuvwxyzABCDEFG".into(),
            key_b64: "AAAA".into(),
            known_types: vec!["ssh-rsa".into()],
        }
    }

    fn rt() -> &'static tokio::runtime::Runtime {
        static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
        RT.get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .build()
                .expect("runtime")
        })
    }

    fn env() -> Env {
        let dir = std::env::temp_dir().join(format!("d256-tabshots-{}", std::process::id()));
        Env {
            rt: rt().handle().clone(),
            dirs: prepare(dir).expect("data folder"),
            exe: std::path::PathBuf::from("d256shell"),
            repaint: Arc::new(|| {}),
        }
    }

    /// A window with Home and one terminal tab in the given state; `f` sets the state up.
    fn shot(theme: &str, name: &str, left: bool, f: impl FnOnce(&mut AppState, &mut TerminalTab)) {
        shot_with(theme, name, left, Some(f), |_| {});
    }

    /// A terminal that shows `text` (a `cat` on a local PTY: the text is fed to its screen directly).
    fn fake_session(text: &str) -> Arc<d256_term::TermSession> {
        let spec = d256_term::ProcessSpec {
            program: "cat".into(),
            args: Vec::new(),
            env: Vec::new(),
            cwd: None,
            keep: Vec::new(),
            expect: None,
        };
        let s = d256_term::TermSession::start_process(
            spec,
            d256_term::TermOptions {
                size: d256_term::Size { cols: 100, rows: 30 },
                ..d256_term::TermOptions::default()
            },
            || {},
        )
        .expect("a local pty");
        s.screen.lock().unwrap_or_else(|e| e.into_inner()).feed(text.as_bytes());
        Arc::new(s)
    }

    /// `setup` fills the tab (`None`: only Home is open); `act` works on the window before the frame is taken.
    fn shot_with(
        theme: &str,
        name: &str,
        left: bool,
        setup_tab: Option<impl FnOnce(&mut AppState, &mut TerminalTab)>,
        act: impl FnOnce(&mut Harness<'static, AppState>),
    ) {
        let _g = crate::LANG.lock().unwrap_or_else(|e| e.into_inner());
        d256_core::i18n::set_language("en");
        let tokens = Tokens::effective(&ThemeChoice {
            app_theme: theme,
            ..ThemeChoice::default()
        });
        let mut st = AppState {
            tokens,
            tabs_left: left,
            ..AppState::default()
        };
        if let Some(f) = setup_tab {
            let mut tab = TerminalTab::detached(env(), server("prod-web-01"), Settings::default(), EnginePref::Builtin);
            tab.engine = "Built-in \u{2014} chosen in the settings".into();
            f(&mut st, &mut tab);
            st.tabs.open("prod-web-01".into(), tab);
        }
        let mut h = Harness::builder()
            .with_size(egui::vec2(WINDOW_SIZE.0, WINDOW_SIZE.1))
            .with_context_setup(move |ctx| setup(ctx, &tokens))
            .build_ui_state(|ui, st: &mut AppState| show(ui, st), st);
        for _ in 0..6 {
            h.step(); // a spinner keeps repainting: `run` would never settle
        }
        act(&mut h);
        for _ in 0..4 {
            h.step();
        }
        if !crate::pixels::on() {
            return;
        }
        h.render()
            .expect("render the frame")
            .save(out_dir(theme).join(format!("{name}.png")))
            .expect("save the snapshot");
    }

    pub fn all(theme: &str) {
        // G01: a new host key
        shot(theme, "G01-hostkey-dialog", false, |_, t| {
            let (tx, _rx) = tokio::sync::oneshot::channel();
            t.asks.push_back(Ask::HostKey(info(), tx));
        });
        // G06: a code is asked
        shot(theme, "G06-prompt-2fa", false, |_, t| {
            let (tx, _rx) = tokio::sync::oneshot::channel();
            t.asks.push_back(Ask::Prompt(
                AuthPrompt {
                    text: "Verification code: ".into(),
                    echo: false,
                    kind: d256_core::prompt::classify("Verification code: "),
                    saved_password_rejected: false,
                },
                tx,
            ));
        });
        // G02: the saved password was refused
        shot(theme, "G02-wrong-password", false, |_, t| {
            t.link = LinkState::Failed;
            t.failure = Some(Failure::WrongPassword {
                saved_password_used: true,
            });
            t.ask_state.check = true;
        });
        // H01 / H02: the host key changed
        shot(theme, "H01-hostkey-changed", false, |_, t| {
            t.link = LinkState::Failed;
            t.failure = Some(Failure::HostKeyChanged(Box::new(info())));
        });
        shot(theme, "H02-hostkey-changed-replace-confirm", false, |_, t| {
            t.link = LinkState::Failed;
            t.failure = Some(Failure::HostKeyChanged(Box::new(info())));
            t.ask_state.check = true;
        });
        // C24 / E09: questions
        shot(theme, "C24-restart-dialog", false, |st, _| {
            st.confirm = Some(Confirm {
                action: Action::RestartNow(1),
                title: "Restart \u{201c}web-01\u{201d}?".into(),
                body: d256_core::i18n::t("The terminal will be opened again: the programs running in it are interrupted. The files and the explorer stay.").into_owned(),
                ok: "Restart".into(),
                never: Some(false),
            });
        });
        // G03 (differs: the progress is on the page of the tab, not over Home) and F20: the tabs on the left
        shot(theme, "G03-connecting", false, |_, _| {});
        // F20 of the old UI has Home only: the list of tabs at the bottom of the sidebar
        shot_with(
            theme,
            "F20-tabs-left",
            true,
            None::<fn(&mut AppState, &mut TerminalTab)>,
            |_| {},
        );
        shot(theme, "F20b-tabs-left-with-a-tab", true, |_, _| {});
        // C23: the menu of a tab
        shot_with(
            theme,
            "C23-tab-menu-ssh",
            false,
            Some(|st: &mut AppState, t: &mut TerminalTab| {
                t.link = LinkState::Live;
                t.session = Some(fake_session(
                    "prod-web-01  Linux 6.1.0-ref\r\ntester@sshd:~/ref-demo$ ls\r\n",
                ));
                st.tabs.activate(0);
            }),
            |h| {
                // the old frame was taken with the pointer at x = 302 in the strip (the menu opens at the pointer)
                let at = egui::pos2(302.0, 24.0);
                h.hover_at(at);
                h.step();
                for pressed in [true, false] {
                    h.event(egui::Event::PointerButton {
                        pos: at,
                        button: egui::PointerButton::Secondary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
            },
        );
        // C35: the session ended
        shot(theme, "C35-terminal-session-ended", false, |_, t| {
            t.link = LinkState::Ended(Some(3));
            t.session = Some(fake_session(
                "tester@sshd:/tmp$ exit 3\r\nlogout\r\nConnection to sshd-password closed.\r\n\r\n\x1b[90m[Session ended, code 3. Enter reconnects, Esc closes the tab]\x1b[0m\r\n",
            ));
            t.ended_noted = true;
        });
        // a grey tab of the last run
        shot_with(
            theme,
            "Z01-grey-tab",
            false,
            Some(|st: &mut AppState, _: &mut TerminalTab| {
                st.tabs
                    .open_lazy(d256_core::saved_tabs::SavedTab::ssh("web-02", "web-02", false));
            }),
            |h| {
                let id = h.state().tabs.list()[1].id; // the grey tab came first
                h.state_mut().tabs.activate(id);
            },
        );
    }
}

#[test]
fn tab_shots_dark() {
    tab_shots::all("dark");
}

#[test]
fn tab_shots_light() {
    tab_shots::all("light");
}
