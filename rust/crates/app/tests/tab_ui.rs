//! The tab strip, the dialogs of a tab and the host list of Home, driven like a user (no server needed).
#![allow(clippy::unwrap_used, clippy::expect_used)] // tests: a failure should stop the test

use d256_app::connect::Ask;
use d256_app::tabs::{Env, LinkState, TerminalTab};
use d256_app::{Action, AppState, Confirm, HomeEntry, WINDOW_SIZE, setup, show};
use d256_core::paths::prepare;
use d256_core::settings::Settings;
use d256_core::vault::Server;
use d256_ssh::HostKeyInfo;
use d256_ssh::openssh::EnginePref;
use d256_theme::{ThemeChoice, Tokens};
use egui_kittest::{Harness, kittest::Queryable};
use std::sync::Arc;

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
    let dir = std::env::temp_dir().join(format!("d256-tabui-{}", std::process::id()));
    Env {
        rt: rt().handle().clone(),
        dirs: prepare(dir).expect("data folder"),
        exe: std::path::PathBuf::from("d256shell"),
        repaint: Arc::new(|| {}),
    }
}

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

fn harness(st: AppState) -> Harness<'static, AppState> {
    let tokens = st.tokens;
    let mut h = Harness::builder()
        .with_size(egui::vec2(WINDOW_SIZE.0, WINDOW_SIZE.1))
        .with_context_setup(move |ctx| setup(ctx, &tokens))
        .build_ui_state(|ui, st: &mut AppState| show(ui, st), st);
    steps(&mut h);
    h
}

/// A spinner keeps repainting, so `run` would never settle.
fn steps(h: &mut Harness<'static, AppState>) {
    for _ in 0..5 {
        h.step();
    }
}

fn state() -> AppState {
    AppState {
        tokens: Tokens::effective(&ThemeChoice::default()),
        ..AppState::default()
    }
}

fn tab(name: &str) -> TerminalTab {
    TerminalTab::detached(env(), server(name), Settings::default(), EnginePref::Builtin)
}

#[test]
fn a_click_on_a_host_of_home_asks_to_open_it() {
    let _g = lang();
    let mut st = state();
    st.servers.push(HomeEntry {
        id: "h1".into(),
        name: "Alpha".into(),
        detail: "tester@sshd-password:22".into(),
        sftp_only: false,
    });
    let mut h = harness(st);
    h.get_all_by_label("Alpha").next().expect("a row").click();
    steps(&mut h);
    assert_eq!(h.state().actions, vec![Action::Open("h1".into())]);
}

#[test]
fn the_confirmation_runs_its_action_on_ok_and_drops_on_cancel() {
    let _g = lang();
    let mut st = state();
    st.confirm = Some(Confirm {
        action: Action::CloseNow(vec![3]),
        title: "Close the tab?".into(),
        body: "It is connected.".into(),
        ok: "Close".into(),
        never: None,
    });
    let mut h = harness(st);
    h.get_all_by_label("Cancel").last().expect("a button").click();
    steps(&mut h);
    assert!(h.state().confirm.is_none());
    assert!(h.state().actions.is_empty());

    h.state_mut().confirm = Some(Confirm {
        action: Action::CloseNow(vec![3]),
        title: "Close the tab?".into(),
        body: "It is connected.".into(),
        ok: "Close".into(),
        never: None,
    });
    steps(&mut h);
    h.get_by_label("Close").click();
    steps(&mut h);
    assert!(h.state().confirm.is_none());
    assert_eq!(h.state().actions, vec![Action::CloseNow(vec![3])]);
}

#[test]
fn the_host_key_question_is_answered_from_its_buttons() {
    let _g = lang();
    for (button, want) in [("Trust and connect", true), ("Cancel", false)] {
        let mut st = state();
        let mut t = tab("web-01");
        let (tx, mut rx) = tokio::sync::oneshot::channel();
        t.asks.push_back(Ask::HostKey(
            HostKeyInfo {
                host: "sshd-password".into(),
                port: 22,
                key_type: "ssh-ed25519".into(),
                fingerprint: "SHA256:abc".into(),
                key_b64: "AAAA".into(),
                known_types: vec![],
            },
            tx,
        ));
        t.link = LinkState::Connecting;
        st.tabs.open("web-01".into(), t);
        let mut h = harness(st);
        h.get_all_by_label(button).last().expect("a button").click();
        steps(&mut h);
        assert_eq!(rx.try_recv(), Ok(want), "button {button}");
    }
}

#[test]
fn the_tab_strip_switches_and_closes_tabs() {
    let _g = lang();
    let mut st = state();
    let a = st.tabs.open("alpha".into(), tab("alpha"));
    let b = st.tabs.open("beta".into(), tab("beta"));
    assert_eq!(st.tabs.active(), b);
    let mut h = harness(st);
    h.get_all_by_label("alpha").next().expect("a tab").click();
    steps(&mut h);
    assert_eq!(h.state().tabs.active(), a);
    // the close button of the tab strip asks (Close) for a tab that is not connected: it goes at once or by question
    h.get_by_label("Close tab alpha").click();
    steps(&mut h);
    let s = h.state();
    assert!(
        s.actions.contains(&Action::Close(vec![a])) || s.tabs.get(a).is_none(),
        "{:?}",
        s.actions
    );
}

#[test]
fn tabs_on_the_left_still_list_every_tab() {
    let _g = lang();
    let mut st = state();
    st.tabs_left = true;
    st.tabs.open("alpha".into(), tab("alpha"));
    st.tabs.open("beta".into(), tab("beta"));
    let h = harness(st);
    assert!(h.query_all_by_label("alpha").next().is_some());
    assert!(h.query_all_by_label("beta").next().is_some());
}

fn lang() -> std::sync::MutexGuard<'static, ()> {
    static L: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let g = L.lock().unwrap_or_else(|e| e.into_inner());
    d256_core::i18n::set_language("en");
    g
}

#[test]
fn the_sidebar_follows_the_shown_tab_like_the_old_ui() {
    let mut st = state();
    st.follow_tab();
    assert!(st.sidebar_visible, "Home shows the sidebar");
    // a terminal takes the room
    let t = st.tabs.open("alpha".into(), tab("alpha"));
    st.follow_tab();
    assert!(!st.sidebar_visible);
    // the Panel button on a terminal does not change what Home remembers
    st.toggle_sidebar();
    assert!(st.sidebar_visible && !st.sidebar_hidden_home);
    st.tabs.activate(0);
    st.follow_tab();
    assert!(st.sidebar_visible);
    // hidden on Home is remembered, and a terminal still starts hidden
    st.toggle_sidebar();
    assert!(!st.sidebar_visible && st.sidebar_hidden_home);
    st.tabs.activate(t);
    st.follow_tab();
    assert!(!st.sidebar_visible);
    // tabs on the left: always shown (the list of tabs lives in it)
    st.tabs_left = true;
    st.follow_tab();
    assert!(st.sidebar_visible);
    // a rail button of another section goes to Home and shows the panel
    st.tabs_left = false;
    st.follow_tab();
    st.rail_click(d256_app::Section::Scripts);
    assert_eq!(st.tabs.active(), 0);
    assert!(st.sidebar_visible);
}

#[test]
fn rename_changes_the_title_and_an_empty_name_keeps_it() {
    let _g = lang();
    let mut st = state();
    let id = st.tabs.open("alpha".into(), tab("alpha"));
    st.rename = Some(d256_app::Rename {
        id,
        text: "alpha".into(),
        fresh: true,
    });
    let mut h = harness(st);
    h.get_by_label("Name").focus();
    steps(&mut h);
    h.get_by_label("Name").type_text("2");
    steps(&mut h);
    h.get_all_by_label("OK").last().expect("OK").click();
    steps(&mut h);
    assert_eq!(h.state().tabs.get(id).unwrap().title, "alpha2");
    assert!(h.state().rename.is_none());
    h.state_mut().rename = Some(d256_app::Rename {
        id,
        text: "   ".into(),
        fresh: true,
    });
    steps(&mut h);
    h.get_all_by_label("OK").last().expect("OK").click();
    steps(&mut h);
    assert_eq!(
        h.state().tabs.get(id).unwrap().title,
        "alpha2",
        "an empty name changes nothing"
    );
}

#[test]
fn a_grey_tab_offers_connect_now() {
    let _g = lang();
    let mut st = state();
    let id = st
        .tabs
        .open_lazy(d256_core::saved_tabs::SavedTab::ssh("h1", "Grey host", true));
    st.tabs.activate(id);
    let mut h = harness(st);
    assert!(h.query_all_by_label("Grey host is not connected yet").next().is_some());
    h.get_by_label("Connect now").click();
    steps(&mut h);
    assert_eq!(h.state().actions, vec![Action::Wake(id)]);
}
