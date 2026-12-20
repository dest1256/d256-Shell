#![allow(clippy::unwrap_used, clippy::expect_used)] // tests: a failure should stop the test
//! Part 5(e), second round, against the TEST container `sshd-tools` (rust/tools/sshd-tools.sh; D256_SSH_TESTS=1):
//! 1. a duplicate made while vim / htop is open (alternate screen) gets the MAIN buffer of the terminal;
//! 2. the chains shell -> `sudo -i` / `su - other1` -> program (accounts of that container: `tester` may sudo with its
//!    password `testpass`, `other1` has the password `otherpass`).

use d256_core::clone::{TermContext, build_plan};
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
    let kh = std::env::temp_dir().join(format!("d256-dupt-kh-{}", std::process::id()));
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

async fn open(c: &SshConnection) -> TermSession {
    let t = TermSession::start(c, TermOptions::default(), || {}).await.unwrap();
    wait_for(&t, "$").await;
    t
}

/// Ask until the context satisfies `ok` (a program takes a moment to show up in /proc).
async fn context_until(c: &SshConnection, ok: impl Fn(&TermContext) -> bool) -> TermContext {
    let start = Instant::now();
    loop {
        let x = term_context(c, None).await;
        if ok(&x) || start.elapsed() > Duration::from_secs(20) {
            return x;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
}

async fn a_full_screen_program_keeps_the_main_buffer_for_the_copy(start_cmd: &str, ui_text: &str, quit: &[u8]) {
    let c = connect().await;
    let a = open(&c).await;
    type_line(
        &a,
        "printf 'VIM-ONLY-%s\\n' TEXT > /tmp/vt.txt; echo MAIN-MARK-$((6*7))",
    );
    wait_for(&a, "MAIN-MARK-42\n").await;
    type_line(&a, start_cmd);
    wait_for(&a, ui_text).await;
    tokio::time::sleep(Duration::from_millis(500)).await;

    let snap = a.snapshot();
    let s = String::from_utf8_lossy(&snap).into_owned();
    assert!(s.contains("MAIN-MARK-42"), "{s:?}");
    assert!(
        !s.contains(ui_text),
        "the full-screen program leaked into the snapshot: {s:?}"
    );

    // the copy shows the earlier main output, and the original program is still running and drawn
    let c2 = connect().await;
    let opts = TermOptions {
        prefill: snap,
        ..TermOptions::default()
    };
    let b = TermSession::start(&c2, opts, || {}).await.unwrap();
    let on_b = wait_for(&b, "MAIN-MARK-42").await;
    assert!(!on_b.contains(ui_text), "{on_b}");
    assert!(text(&a).contains(ui_text), "taking the snapshot disturbed the program");
    let ctx = term_context(&c, None).await;
    assert!(ctx.found && ctx.fg.is_some(), "{ctx:?}");

    // leaving the program brings the main buffer back
    a.send(quit.to_vec());
    wait_for(&a, "MAIN-MARK-42").await;
    assert!(!text(&a).contains(ui_text) || quit.is_empty());
    c.disconnect().await;
    c2.disconnect().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_made_while_vim_is_open_gets_the_main_buffer() {
    if !enabled() {
        return;
    }
    a_full_screen_program_keeps_the_main_buffer_for_the_copy("vim -u NONE /tmp/vt.txt", "VIM-ONLY-TEXT", b"\x1b:q!\r")
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_made_while_htop_is_open_gets_the_main_buffer() {
    if !enabled() {
        return;
    }
    a_full_screen_program_keeps_the_main_buffer_for_the_copy("htop", "PID", b"q").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sudo_i_is_the_foreground_program_and_the_copy_runs_it_again() {
    if !enabled() {
        return;
    }
    let c = connect().await;
    let t = open(&c).await;
    type_line(&t, "sudo -i");
    wait_for(&t, "[sudo] password for tester:").await;
    type_line(&t, "testpass"); // typed by the "user" at the prompt of sudo
    wait_for(&t, "root@").await;
    type_line(&t, "cd /etc && sleep 311");
    // sudo (use_pty, the default) gives the root shell a pty of its own: for OUR terminal the foreground program is
    // `sudo -i` itself, whatever runs inside it is not a process of this terminal
    let ctx = context_until(&c, |x| {
        x.fg.as_ref()
            .is_some_and(|f| f.first().map(String::as_str) == Some("sudo"))
    })
    .await;
    assert!(ctx.found, "{ctx:?}");
    assert_eq!(ctx.fg, Some(vec!["sudo".into(), "-i".into()]), "{ctx:?}");
    assert_eq!(
        ctx.cwd.as_deref(),
        Some("/home/tester"),
        "the folder of the login shell"
    );
    assert!(!ctx.root);
    let plan = build_plan(&ctx, &[]);
    assert_eq!(plan.lines, vec!["cd /home/tester", "sudo -i"], "{plan:?}");
    assert!(plan.summary.iter().any(|l| l.contains("running: sudo -i")));
    t.send(b"\x03exit\n".to_vec());
    wait_for(&t, "tester@").await;
    let ctx = context_until(&c, |x| x.fg.is_none()).await;
    assert!(ctx.found && ctx.fg.is_none(), "back at the prompt: {ctx:?}");
    c.disconnect().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn su_to_the_second_user_and_back_to_the_prompt() {
    if !enabled() {
        return;
    }
    let c = connect().await;
    let t = open(&c).await;
    type_line(&t, "su - other1");
    wait_for(&t, "Password:").await;
    type_line(&t, "otherpass");
    wait_for(&t, "other1@").await;
    // at the prompt of the nested shell
    let ctx = context_until(&c, |x| x.nested.is_some()).await;
    let n = ctx.nested.clone().expect("a nested shell");
    assert_eq!(
        n.launcher,
        vec!["su".to_string(), "-".to_string(), "other1".to_string()],
        "{ctx:?}"
    );
    assert_eq!(ctx.fg, None, "at the prompt of the inner shell: {ctx:?}");
    assert_eq!(n.shell, "bash");
    assert_eq!(
        ctx.cwd, None,
        "the folder of another user's process cannot be read: {ctx:?}"
    );
    // and a program inside it
    type_line(&t, "sleep 312");
    let ctx = context_until(&c, |x| x.fg.is_some()).await;
    assert_eq!(ctx.fg, Some(vec!["sleep".into(), "312".into()]), "{ctx:?}");
    assert_eq!(ctx.nested.as_ref().unwrap().launcher[0], "su");
    let plan = build_plan(&ctx, &[]);
    assert_eq!(plan.lines, vec!["su - other1"]);
    // leaving su returns to the plain login shell
    t.send(b"\x03exit\n".to_vec());
    wait_for(&t, "tester@").await;
    let ctx = context_until(&c, |x| x.nested.is_none()).await;
    assert!(ctx.found && ctx.nested.is_none() && ctx.fg.is_none(), "{ctx:?}");
    c.disconnect().await;
}

/// The local-process path (the OpenSSH engine parses the output in its own thread): the sequence `ESC [ ? 1049 h` is cut
/// between two writes of the program, and the snapshot is still the main buffer.
#[cfg(unix)]
#[test]
fn a_local_process_on_the_alternate_screen_gives_the_main_buffer_too() {
    use d256_term::ProcessSpec;
    let rt_free = TermSession::start_process(
        ProcessSpec {
            program: "sh".into(),
            args: vec![
                "-c".into(),
                "printf 'MAIN-LOCAL\\r\\n\\033[?10'; sleep 0.4; printf '49h\\033[2J\\033[HALT-LOCAL'; sleep 8".into(),
            ],
            env: vec![],
            cwd: None,
            keep: vec![],
            expect: None,
        },
        TermOptions::default(),
        || {},
    )
    .unwrap();
    let start = Instant::now();
    while !text(&rt_free).contains("ALT-LOCAL") {
        assert!(start.elapsed() < Duration::from_secs(10), "{}", text(&rt_free));
        std::thread::sleep(Duration::from_millis(50));
    }
    let snap = String::from_utf8(rt_free.snapshot()).unwrap();
    assert!(snap.contains("MAIN-LOCAL") && !snap.contains("ALT-LOCAL"), "{snap:?}");
    assert!(text(&rt_free).contains("ALT-LOCAL"), "the program is untouched");
    rt_free.close();
}
