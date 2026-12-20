//! Part 5(e): what the terminal is doing, read from the server's `/proc` over SFTP (docker TEST servers only).
//! Run inside the dev container with `D256_SSH_TESTS=1`.
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;

use common::*;
use d256_core::sshargs::JumpSpec;
use d256_ssh::SshConnection;
use d256_ssh::context::term_context;
use russh::{Channel, ChannelMsg, client::Msg};
use std::time::{Duration, Instant};

async fn connect(host: &str, kh: &std::path::Path) -> SshConnection {
    let (i, _) = interaction(true, |p| {
        (p.kind == d256_ssh::PromptKind::Password).then(|| PASS.to_owned())
    });
    SshConnection::connect(params(host, Some(PASS), kh), i).await.unwrap()
}

/// A terminal: a shell on a PTY, with what it printed so far.
struct Term {
    ch: Channel<Msg>,
    seen: String,
}

impl Term {
    async fn open(c: &SshConnection) -> Term {
        let ch = c.open_session().await.unwrap();
        ch.request_pty(true, "xterm", 100, 30, 0, 0, &[]).await.unwrap();
        ch.request_shell(true).await.unwrap();
        let mut t = Term {
            ch,
            seen: String::new(),
        };
        t.type_and_wait("echo READY$((1+1))\n", "READY2\r\n").await;
        t
    }

    async fn type_and_wait(&mut self, line: &str, until: &str) {
        self.ch.data(line.as_bytes()).await.unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        let from = self.seen.len();
        while !self.seen[from..].contains(until) {
            let left = end.saturating_duration_since(Instant::now());
            match tokio::time::timeout(left, self.ch.wait()).await {
                Ok(Some(ChannelMsg::Data { data })) => self.seen.push_str(&String::from_utf8_lossy(&data)),
                Ok(Some(_)) => {}
                _ => panic!("waiting for {until:?}, saw {:?}", &self.seen[from..]),
            }
        }
    }

    /// Run a line and wait for the marker printed after it.
    async fn run(&mut self, line: &str) {
        self.type_and_wait(&format!("{line}\n"), "").await;
    }

    async fn sync(&mut self, tag: &str) {
        self.type_and_wait(&format!("echo {tag}$((2+3))\n"), &format!("{tag}5\r\n"))
            .await;
    }
}

#[tokio::test]
async fn the_shell_is_found_by_the_client_port_and_its_folder_and_program_are_read() {
    if !enabled() {
        return;
    }
    let kh = tmp("ctx-kh").join("known_hosts");
    let c = connect("sshd-password", &kh).await;
    assert!(c.local_port.is_some());
    let mut t = Term::open(&c).await;

    // at the prompt in a folder
    t.run("mkdir -p '/tmp/my dir' && cd '/tmp/my dir'").await;
    t.sync("A").await;
    let ctx = term_context(&c, None).await;
    assert!(ctx.found, "{ctx:?}");
    assert_eq!(ctx.cwd.as_deref(), Some("/tmp/my dir"));
    assert_eq!(ctx.fg, None);
    assert!(!ctx.root);
    assert!(ctx.nested.is_none());
    assert!(
        ["bash", "sh", "ash", "dash"].contains(&ctx.shell.as_str()),
        "{}",
        ctx.shell
    );

    // a program in the foreground, with a virtual environment in its environment
    t.run("export VIRTUAL_ENV=/opt/venv1; sleep 301").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let ctx = term_context(&c, None).await;
    assert!(ctx.found, "{ctx:?}");
    assert_eq!(ctx.fg, Some(vec!["sleep".into(), "301".into()]));
    assert_eq!(ctx.fg_comm.as_deref(), Some("sleep"));
    assert_eq!(ctx.env.get("VIRTUAL_ENV").map(String::as_str), Some("/opt/venv1"));
    assert_eq!(ctx.cwd.as_deref(), Some("/tmp/my dir"));

    // Ctrl+C: back to the prompt
    t.ch.data(&b"\x03"[..]).await.unwrap();
    t.sync("B").await;
    let ctx = term_context(&c, None).await;
    assert_eq!(ctx.fg, None, "{ctx:?}");
    c.disconnect().await;
}

#[tokio::test]
async fn a_second_terminal_has_its_own_connection_and_its_own_state() {
    if !enabled() {
        return;
    }
    let kh = tmp("ctx-kh2").join("known_hosts");
    let (c1, c2) = (connect("sshd-password", &kh).await, connect("sshd-password", &kh).await);
    assert_ne!(c1.local_port, c2.local_port);
    let (mut t1, mut t2) = (Term::open(&c1).await, Term::open(&c2).await);
    t1.run("cd /etc").await;
    t2.run("cd /var && sleep 302").await;
    t1.sync("C").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let (x1, x2) = (term_context(&c1, None).await, term_context(&c2, None).await);
    assert_eq!(x1.cwd.as_deref(), Some("/etc"));
    assert_eq!(x1.fg, None);
    assert_eq!(x2.cwd.as_deref(), Some("/var"));
    assert_eq!(x2.fg, Some(vec!["sleep".into(), "302".into()]));
    c1.disconnect().await;
    c2.disconnect().await;
}

#[tokio::test]
async fn a_nested_shell_is_reported_with_the_command_that_started_it() {
    if !enabled() {
        return;
    }
    let kh = tmp("ctx-kh3").join("known_hosts");
    let c = connect("sshd-password", &kh).await;
    let mut t = Term::open(&c).await;
    t.run("cd /tmp").await;
    t.run("exec_dir=$(pwd); bash --norc").await; // a shell inside the login shell
    t.run("cd /usr && PS1='# ' ").await;
    t.sync("D").await;
    let ctx = term_context(&c, None).await;
    assert!(ctx.found, "{ctx:?}");
    let n = ctx.nested.expect("a nested shell");
    assert_eq!(n.launcher, vec!["bash".to_string(), "--norc".to_string()]);
    assert_eq!(ctx.cwd.as_deref(), Some("/usr"), "the folder of the INNER shell");
    c.disconnect().await;
}

#[tokio::test]
async fn the_answer_for_a_terminal_that_is_not_there_or_a_server_without_sftp_is_a_reason() {
    if !enabled() {
        return;
    }
    let kh = tmp("ctx-kh4").join("known_hosts");
    let c = connect("sshd-password", &kh).await;
    let ctx = term_context(&c, Some(1)).await; // nobody has client port 1
    assert!(!ctx.found);
    assert!(ctx.reason.unwrap().contains("not found"));
    c.disconnect().await;

    let n = connect("sshd-nosftp", &kh).await;
    let ctx = term_context(&n, None).await;
    assert!(!ctx.found);
    assert!(ctx.reason.is_some());
    n.disconnect().await;

    // through a jump host the client port on the target is unknown
    let (i, _) = interaction(true, |p| {
        (p.kind == d256_ssh::PromptKind::Password).then(|| PASS.to_owned())
    });
    let mut p = params("sshd-key", Some(PASS), &kh);
    p.jumps = vec![JumpSpec {
        user: None,
        host: "sshd-password".into(),
        port: 22,
    }];
    {
        let via = SshConnection::connect(p, i).await.unwrap();
        assert!(via.local_port.is_none());
        let ctx = term_context(&via, None).await;
        assert!(!ctx.found && ctx.reason.unwrap().contains("jump host"));
    }
}
