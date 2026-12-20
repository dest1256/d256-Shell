//! Part 6(b): the tab model and the real connections of a tab (Built-in and OpenSSH) against the test servers; clean close.
//! The connection tests need the test sshd containers (`D256_SSH_TESTS=1`) and skip themselves without them.
#![allow(clippy::unwrap_used, clippy::expect_used)] // tests: a failure should stop the test

mod common;

use d256_app::connect::{Ask, Failure};
use d256_app::tabs::{Env, LinkState, Page, TabId, Tabs, TerminalTab};
use d256_core::paths::prepare;
use d256_core::settings::Settings;
use d256_core::vault::Server;
use d256_ssh::openssh::EnginePref;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn server(host: &str, password: &str) -> Server {
    Server {
        id: "s1".into(),
        name: host.into(),
        host: host.into(),
        port: 22,
        username: "tester".into(),
        password: password.into(),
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

struct Rig {
    rt: tokio::runtime::Runtime,
    env: Env,
}

fn rig(name: &str) -> Rig {
    let dir = common::tmp(name);
    let dirs = prepare(dir.join("data")).unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let env = Env {
        rt: rt.handle().clone(),
        dirs,
        exe: std::path::PathBuf::from(common::EXE),
        repaint: Arc::new(|| {}),
    };
    Rig { rt, env }
}

impl Rig {
    fn tasks(&self) -> usize {
        self.rt.metrics().num_alive_tasks()
    }

    /// Wait until the runtime has no task left.
    fn quiet(&self) {
        let t = Instant::now();
        while self.tasks() != 0 {
            assert!(
                t.elapsed() < Duration::from_secs(10),
                "{} tasks are still alive",
                self.tasks()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Poll the tab until `done`, answering the questions: trust new host keys, `typed` for any prompt.
fn drive(tab: &mut TerminalTab, typed: Option<&str>, what: &str, done: impl Fn(&TerminalTab) -> bool) {
    let t = Instant::now();
    loop {
        tab.poll();
        while let Some(a) = tab.asks.pop_front() {
            match a {
                Ask::HostKey(_, r) => {
                    let _ = r.send(true);
                }
                Ask::Prompt(_, r) => {
                    let _ = r.send(typed.map(str::to_owned));
                }
            }
        }
        if done(tab) {
            return;
        }
        assert!(
            t.elapsed() < Duration::from_secs(30),
            "timeout waiting for {what}; link {:?}",
            tab.link
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn screen(tab: &TerminalTab) -> String {
    tab.session
        .as_ref()
        .map(|s| s.screen.lock().unwrap().screen_text())
        .unwrap_or_default()
}

fn live(t: &TerminalTab) -> bool {
    t.link == LinkState::Live
}

// ------------------------------------------------------------------------------------------------- the model

fn fake_tab(r: &Rig) -> TerminalTab {
    // a tab that cannot connect (no such host): only the model is looked at
    TerminalTab::new(
        r.env.clone(),
        server("127.0.0.1", ""),
        Settings::default(),
        EnginePref::Builtin,
    )
}

#[test]
fn home_stays_and_closing_picks_the_left_neighbour() {
    let r = rig("model");
    let mut tabs = Tabs::default();
    assert_eq!(tabs.list().len(), 1);
    assert_eq!(tabs.active(), 0);
    tabs.close(0);
    assert_eq!(tabs.list().len(), 1, "Home cannot be closed");
    let a = tabs.open("a".into(), fake_tab(&r));
    let b = tabs.open("b".into(), fake_tab(&r));
    let c = tabs.open("c".into(), fake_tab(&r));
    assert_eq!(tabs.active(), c, "a new tab is shown");
    tabs.activate(b);
    tabs.close(b);
    assert_eq!(tabs.active(), a, "the tab to the left");
    tabs.close(a);
    assert_eq!(tabs.active(), 0);
    tabs.activate(c);
    tabs.switch(1);
    assert_eq!(tabs.active(), 0, "wraps around");
    tabs.switch(-1);
    assert_eq!(tabs.active(), c);
    let d = tabs.open("d".into(), fake_tab(&r));
    assert_eq!(tabs.right_of(c), vec![d]);
    assert_eq!(tabs.others(c), vec![d]);
    tabs.close_all();
    assert_eq!(tabs.list().len(), 1);
    assert!(matches!(tabs.list()[0].page, Page::Home));
    drop(tabs);
    r.quiet();
}

// ---------------------------------------------------------------------------------------- real connections

fn builtin_flow(name: &str, pref: EnginePref, engine_prefix: &str) {
    if !common::enabled() {
        return;
    }
    let r = rig(name);
    let mut tab = TerminalTab::new(
        r.env.clone(),
        server("sshd-password", common::PASS),
        Settings::default(),
        pref,
    );
    drive(&mut tab, None, "the shell", live);
    assert!(tab.engine.starts_with(engine_prefix), "engine badge {:?}", tab.engine);
    let s = tab.session.clone().unwrap();
    s.send(b"echo tab-$((20+22))\n".to_vec());
    let t = Instant::now();
    while !screen(&tab).contains("tab-42") {
        assert!(
            t.elapsed() < Duration::from_secs(20),
            "no output; screen:\n{}",
            screen(&tab)
        );
        std::thread::sleep(Duration::from_millis(30));
    }
    // the host key was asked once and is now in known_hosts
    let kh = std::fs::read_to_string(r.env.dirs.known_hosts()).unwrap();
    assert!(kh.contains("sshd-password"));
    // closing the tab ends the terminal and every task
    let conn = tab.conn.clone();
    drop(s);
    drop(tab);
    if let Some(c) = conn {
        let t = Instant::now();
        while !c.is_closed() {
            assert!(
                t.elapsed() < Duration::from_secs(10),
                "the connection stays open after the tab was closed"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    r.quiet();
}

#[test]
fn a_builtin_tab_connects_runs_and_closes_cleanly() {
    builtin_flow("tab-builtin", EnginePref::Builtin, "Built-in");
}

#[test]
fn an_openssh_tab_connects_runs_and_closes_cleanly() {
    builtin_flow("tab-openssh", EnginePref::OpenSsh, "OpenSSH");
}

#[test]
fn cancelling_while_the_host_key_is_asked_leaves_nothing_behind() {
    if !common::enabled() {
        return;
    }
    let r = rig("tab-cancel");
    let mut tab = TerminalTab::new(
        r.env.clone(),
        server("sshd-password", common::PASS),
        Settings::default(),
        EnginePref::Builtin,
    );
    // wait for the question, do not answer it
    let t = Instant::now();
    while tab.asks.is_empty() {
        tab.poll();
        assert!(t.elapsed() < Duration::from_secs(20), "no question");
        std::thread::sleep(Duration::from_millis(20));
    }
    tab.cancel();
    assert!(matches!(tab.failure, Some(Failure::Cancelled)));
    assert_eq!(tab.link, LinkState::Failed);
    drop(tab);
    r.quiet();
}

#[test]
fn a_wrong_saved_password_is_not_repeated_and_a_typed_one_works_and_can_be_saved() {
    if !common::enabled() {
        return;
    }
    let r = rig("tab-wrong");
    let mut tab = TerminalTab::new(
        r.env.clone(),
        server("sshd-password", "not-the-password"),
        Settings::default(),
        EnginePref::Builtin,
    );
    // the keyboard-interactive / password prompt after the refusal gets no answer: the start fails
    drive(&mut tab, None, "the failure", |t| t.link == LinkState::Failed);
    assert!(
        matches!(tab.failure, Some(Failure::Cancelled | Failure::WrongPassword { .. })),
        "failure {:?}",
        tab.failure
    );
    // the user types the right one and asks to keep it
    tab.typed = Some(zeroize::Zeroizing::new(common::PASS.to_owned()));
    tab.save_typed = true;
    tab.connect();
    drive(&mut tab, None, "the shell", live);
    assert_eq!(tab.password_to_save.as_deref().map(String::as_str), Some(common::PASS));
    assert!(tab.typed.is_none(), "the typed password is not kept after the login");
    drop(tab);
    r.quiet();
}

#[test]
fn restart_gives_a_new_terminal_and_closes_the_old_one() {
    if !common::enabled() {
        return;
    }
    let r = rig("tab-restart");
    let mut tab = TerminalTab::new(
        r.env.clone(),
        server("sshd-password", common::PASS),
        Settings::default(),
        EnginePref::Builtin,
    );
    drive(&mut tab, None, "the shell", live);
    let old = tab.session.clone().unwrap();
    let old_conn = tab.conn.clone().unwrap();
    tab.connect();
    assert_eq!(tab.link, LinkState::Connecting);
    drive(&mut tab, None, "the new shell", live);
    let new = tab.session.clone().unwrap();
    assert!(!Arc::ptr_eq(&old, &new));
    let t = Instant::now();
    while !old_conn.is_closed() {
        assert!(t.elapsed() < Duration::from_secs(10), "the old connection stays open");
        std::thread::sleep(Duration::from_millis(20));
    }
    drop((old, old_conn, new));
    drop(tab);
    r.quiet();
}

#[test]
fn a_shell_that_ends_shows_as_ended() {
    if !common::enabled() {
        return;
    }
    let r = rig("tab-exit");
    let mut tab = TerminalTab::new(
        r.env.clone(),
        server("sshd-password", common::PASS),
        Settings::default(),
        EnginePref::Builtin,
    );
    drive(&mut tab, None, "the shell", live);
    tab.session.as_ref().unwrap().send(b"exit 3\n".to_vec());
    drive(&mut tab, None, "the end", |t| matches!(t.link, LinkState::Ended(_)));
    assert_eq!(tab.link, LinkState::Ended(Some(3)));
    let _: TabId = 0;
    drop(tab);
    r.quiet();
}
