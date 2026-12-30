//! "Who uses it" against the docker test servers: the search by command (bash and BusyBox), the reason of a refusal and
//! the search over SFTP.
mod common;
use common::*;
use d256shell_core::holders::{Found, Holder};
use d256shell_core::sftp::conn::SftpConnection;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

async fn connect(host: &str, user: &str) -> SftpConnection {
    let dir = tmp(&format!("holders-{host}-{user}"));
    let mut p = params(host, Some(PASS), &dir.join("known_hosts"));
    p.username = user.to_string();
    let (i, _) = interaction(true, |_| None);
    SftpConnection::connect(p, i).await.expect("connect")
}

async fn run(c: &SftpConnection, command: &str) {
    let mut ch = c.link().unwrap().open_shell(80, 24, None).await.unwrap();
    ch.data(format!("{command}; exit\n").as_bytes())
        .await
        .unwrap();
    while ch.wait().await.is_some() {}
}

fn kinds(h: &Holder) -> Vec<(&str, &str)> {
    h.how.iter().map(|w| (w.kind, w.path.as_str())).collect()
}

/// Searches until a holder of this kind is there (a program takes a moment to start).
async fn wait_for(c: &SftpConnection, path: &str, kind: &str) -> (Found, usize) {
    let never = AtomicBool::new(false);
    for _ in 0..50 {
        let found = c.holders(&[path.to_string()], &never).await;
        if let Some(i) = found
            .holders
            .iter()
            .position(|h| h.how.iter().any(|w| w.kind == kind))
        {
            return (found, i);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("nothing with '{kind}' on {path}");
}

async fn whole_round(host: &str, user: &str) {
    let c = connect(host, user).await;
    let dir = format!("/tmp/d256-who-{user} dir");
    let file = format!("{dir}/held file.txt");
    run(
        &c,
        &format!("rm -rf '{dir}' '/tmp/d256-who-{user}.link'; mkdir -p '{dir}/inner'; : > '{file}'; ln '{file}' '/tmp/d256-who-{user}.link'"),
    )
    .await;
    // one holds the file under its other name, one stands in the folder
    let shell = c.link().unwrap().open_shell(80, 24, None).await.unwrap();
    shell
        .data(format!("cd '{dir}/inner'; sleep 7801 7< '/tmp/d256-who-{user}.link'\n").as_bytes())
        .await
        .unwrap();

    // a file: by device and inode, so the other name counts
    let (found, i) = wait_for(&c, &file, "open").await;
    let h = &found.holders[i];
    // BusyBox runs its `sleep` in itself
    let program = if h.name == "busybox" {
        "busybox"
    } else {
        "sleep"
    };
    assert_eq!((h.name.as_str(), h.user.as_str()), (program, user), "{h:?}");
    assert!(kinds(h).contains(&("open", file.as_str())), "{h:?}");
    assert!(found.reason.is_none() && found.incomplete, "{found:?}");
    // the folder and all inside
    let (found, _) = wait_for(&c, &dir, "cwd").await;
    assert!(
        found
            .holders
            .iter()
            .any(|h| h.name == program && kinds(h).contains(&("cwd", &*format!("{dir}/inner")))),
        "{:?}",
        found.holders
    );
    // the search does not list itself
    assert!(found
        .holders
        .iter()
        .all(|h| h.name != "grep" && h.name != "ls"));
    // a program that runs from the place
    let never = AtomicBool::new(false);
    let paths: &[&str] = if program == "busybox" {
        &["/usr/bin/busybox", "/bin/busybox"]
    } else {
        &["/usr/bin/sleep", "/bin/sleep"]
    };
    let mut found = Found::default();
    for p in paths {
        found = c.holders(&[p.to_string()], &never).await;
        if !found.holders.is_empty() {
            break;
        }
    }
    assert!(
        found
            .holders
            .iter()
            .any(|h| h.how.iter().any(|w| w.kind == "run")),
        "{found:?}"
    );
    // why it cannot be removed: /etc is not of this user
    let found = c.holders(&["/etc/passwd".into()], &never).await;
    assert_eq!(found.reason.as_ref().map(|r| r.code), Some("permission"));

    drop(shell);
    run(
        &c,
        &format!("pkill -f 'sleep 7801' 2>/dev/null || killall sleep 2>/dev/null; rm -rf '{dir}' '/tmp/d256-who-{user}.link'"),
    )
    .await;
}

#[tokio::test]
async fn a_server_with_a_usual_shell() {
    whole_round("sshd-password", USER).await;
}

#[tokio::test]
async fn a_server_with_busybox() {
    whole_round("sshd-password", "busybox").await;
}

#[tokio::test]
async fn a_server_that_runs_no_commands_is_searched_over_sftp() {
    let c = connect("sshd-sftponly", USER).await;
    let never = AtomicBool::new(false);
    // the sftp server of this login holds nothing of ours yet
    let found = c.holders(&["/nonexistent".into()], &never).await;
    assert!(found.holders.is_empty() && found.incomplete && !found.cancelled);
    // and the search can be given up
    let gone = AtomicBool::new(true);
    assert!(c.holders(&["/".into()], &gone).await.cancelled);
}

/// A measurement, not a check: a search on a server with a thousand processes.
#[tokio::test]
#[ignore]
async fn measure_a_search_among_a_thousand_processes() {
    let c = connect("sshd-password", USER).await;
    run(
        &c,
        "mkdir -p /tmp/d256-many; (i=0; while [ $i -lt 1000 ]; do sleep 7802 < /dev/null & i=$((i+1)); done) > /dev/null 2>&1",
    )
    .await;
    let never = AtomicBool::new(false);
    for path in ["/tmp/d256-many", "/etc/passwd", "/usr/bin/sleep"] {
        let began = std::time::Instant::now();
        let found = c.holders(&[path.to_string()], &never).await;
        println!(
            "{path}: {:?}, {} holders, timed out {}",
            began.elapsed(),
            found.holders.len(),
            found.timed_out
        );
    }
    run(&c, "pkill -f 'sleep 7802'; rm -rf /tmp/d256-many").await;
}
