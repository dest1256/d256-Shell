#![allow(clippy::unwrap_used, clippy::expect_used)] // tests: a failure should stop the test
//! Part 5(e), the whole way of "Duplicate" with the built-in engine against the TEST container sshd-password
//! (D256_SSH_TESTS=1): context from the server's /proc, the plan, the earlier output on top of the copy and the lines
//! typed into the new shell.

use d256_core::clone::{CloneAction, CloneMode, build_plan, decide};
use d256_ssh::context::term_context;
use d256_ssh::{BoxFut, ConnectParams, Interaction, SshConnection};
use d256_term::{TermOptions, TermSession};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn enabled() -> bool {
    let on = std::env::var("D256SHELL_TEST_SSH").is_ok();
    if !on {
        eprintln!("SKIPPED: D256SHELL_TEST_SSH is not set");
    }
    on
}

async fn connect() -> SshConnection {
    let kh = std::env::temp_dir().join(format!("d256-dup-kh-{}", std::process::id()));
    let i = Interaction {
        confirm_host_key: Box::new(|_| -> BoxFut<bool> { Box::pin(async { true }) }),
        prompt: Box::new(|_| -> BoxFut<Option<String>> { Box::pin(async { None }) }),
    };
    let p = ConnectParams {
        host: "sshd-password".into(),
        port: 22,
        username: "tester".into(),
        password: Some("testpass".into()),
        known_hosts: kh,
        connect_timeout: Duration::from_secs(10),
        key: None,
        jumps: vec![],
    };
    SshConnection::connect(p, Arc::new(i)).await.unwrap()
}

fn text(t: &TermSession) -> String {
    t.screen.lock().unwrap().screen_text()
}

async fn wait_for(t: &TermSession, what: &str) -> String {
    let start = Instant::now();
    loop {
        let s = text(t);
        if s.contains(what) {
            return s;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "timeout waiting for {what:?}; screen:\n{s}"
        );
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
}

fn type_line(t: &TermSession, l: &str) {
    t.send(format!("{l}\n").into_bytes());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_gets_the_output_the_folder_the_environment_and_the_program() {
    if !enabled() {
        return;
    }
    let ca = connect().await;
    let a = Arc::new(TermSession::start(&ca, TermOptions::default(), || {}).await.unwrap());
    wait_for(&a, "$").await;
    type_line(
        &a,
        "mkdir -p '/tmp/my dir' /tmp/v1/bin && echo 'export VIRTUAL_ENV=/tmp/v1' > /tmp/v1/bin/activate",
    );
    type_line(
        &a,
        "cd '/tmp/my dir' && . /tmp/v1/bin/activate && printf '\\033[31mRED-OUTPUT\\033[0m\\n'",
    );
    wait_for(&a, "RED-OUTPUT").await;
    type_line(&a, "sleep 307");
    tokio::time::sleep(Duration::from_millis(800)).await;

    // what the terminal does, from the server's /proc
    let ctx = term_context(&ca, None).await;
    assert!(ctx.found, "{ctx:?}");
    let plan = build_plan(&ctx, &a.env_commands());
    assert_eq!(
        plan.lines,
        vec!["cd '/tmp/my dir'", ". /tmp/v1/bin/activate", "sleep 307"],
        "{plan:?}"
    );
    assert!(plan.prefill);
    // typed in one line with the `cd` before it: both are kept (the path of the script may be relative to it)
    assert_eq!(a.env_commands(), vec!["cd '/tmp/my dir'", ". /tmp/v1/bin/activate"]);
    assert_eq!(decide(CloneMode::Ask, &ctx, &plan), CloneAction::Confirm);

    // the snapshot keeps the colour and the text
    let snap = a.snapshot();
    let snap_text = String::from_utf8_lossy(&snap).into_owned();
    assert!(
        snap_text.contains("RED-OUTPUT") && snap_text.contains("\x1b[0;31m"),
        "{snap_text:?}"
    );

    // the copy: its own connection, the earlier output on top, the lines typed after the prompt
    let cb = connect().await;
    let opts = TermOptions {
        prefill: [snap, b"\r\n----\r\n".to_vec()].concat(),
        env_commands: plan.env.clone(),
        ..TermOptions::default()
    };
    let b = Arc::new(TermSession::start(&cb, opts, || {}).await.unwrap());
    b.type_startup(plan.lines.clone());
    wait_for(&b, "RED-OUTPUT").await;
    let start = Instant::now();
    let cx = loop {
        let c = term_context(&cb, None).await;
        if c.fg.is_some() || start.elapsed() > Duration::from_secs(25) {
            break c;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    };
    assert_eq!(cx.cwd.as_deref(), Some("/tmp/my dir"), "{cx:?}");
    assert_eq!(cx.fg, Some(vec!["sleep".into(), "307".into()]), "{cx:?}");
    assert_eq!(cx.env.get("VIRTUAL_ENV").map(String::as_str), Some("/tmp/v1"));
    assert_eq!(
        b.env_commands(),
        vec![". /tmp/v1/bin/activate"],
        "a copy of a copy keeps the environment"
    );
    // the original is untouched
    let again = term_context(&ca, None).await;
    assert_eq!(again.fg, Some(vec!["sleep".into(), "307".into()]));
    a.send(b"\x03".to_vec());
    b.send(b"\x03".to_vec());
    ca.disconnect().await;
    cb.disconnect().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_startup_lines_give_way_to_the_user() {
    if !enabled() {
        return;
    }
    let c = connect().await;
    let t = Arc::new(TermSession::start(&c, TermOptions::default(), || {}).await.unwrap());
    t.type_startup(vec!["cd /etc".into()]);
    wait_for(&t, "$").await;
    t.send(b"\x15".to_vec()); // the user types (Ctrl+U) before the 500 ms of quiet are over
    tokio::time::sleep(Duration::from_secs(3)).await;
    let ctx = term_context(&c, None).await;
    assert!(ctx.found, "{ctx:?}");
    assert_ne!(
        ctx.cwd.as_deref(),
        Some("/etc"),
        "the startup line was typed over the user"
    );
    c.disconnect().await;
}
