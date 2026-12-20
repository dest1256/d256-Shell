//! `-J` (jump host) for the built-in client (SFTP and the monitor, which reads `/proc` over SFTP).
//! Two networks: `sshd-jump` is reachable from the test container, `sshd-inner` only through it
//! (it is on the internal docker network `jumpnet`). The inner server has its own password.
mod common;
use common::*;
use d256shell_core::known_hosts;
use d256shell_core::sftp::{ConnectError, JumpHop, SftpConnection};

const INNER_PASS: &str = "innerpass";

fn hop(host: &str) -> JumpHop {
    JumpHop {
        host: host.into(),
        port: 22,
        username: USER.into(),
    }
}

macro_rules! need_servers {
    () => {
        if !enabled() {
            return;
        }
    };
}

#[tokio::test(flavor = "multi_thread")]
async fn the_closed_target_is_unreachable_without_the_jump_host() {
    need_servers!();
    let d = tmp("jump-direct");
    let (i, _) = interaction(true, |_| None);
    let r = SftpConnection::connect(
        params("sshd-inner", Some(INNER_PASS), &d.join("known_hosts")),
        i,
    )
    .await;
    assert!(
        matches!(r, Err(ConnectError::Network(_) | ConnectError::Timeout)),
        "the inner server must not be reachable directly"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sftp_and_monitor_go_through_the_jump_host() {
    need_servers!();
    let d = tmp("jump-ok");
    let kh = d.join("known_hosts");
    // the sshd logs are shared by all tests: count only what this test adds
    let failed = || log_count("sshd-jump", &["Failed password", "authentication failure"]);
    let failed_before = failed();
    // the jump host asks for ITS password (typed by the user), the target gets its saved one silently
    let (i, calls) = interaction(true, |p| {
        assert!(
            p.text.contains("sshd-jump"),
            "only the jump host may ask here: {}",
            p.text
        );
        Some(PASS.to_string())
    });
    let mut p = params("sshd-inner", Some(INNER_PASS), &kh);
    p.jumps = vec![hop("sshd-jump")];
    let c = SftpConnection::connect(p, i)
        .await
        .expect("through the jump host");

    // both hops asked about their host key, each under its own name, and both are on file now
    let keys = calls.host_keys.lock().unwrap().clone();
    let hosts: Vec<_> = keys.iter().map(|k| k.host.as_str()).collect();
    assert_eq!(hosts, ["sshd-jump", "sshd-inner"], "{hosts:?}");
    assert!(!known_hosts::known_key_types(&kh, "sshd-jump", 22).is_empty());
    assert!(!known_hosts::known_key_types(&kh, "sshd-inner", 22).is_empty());

    // the saved target password was never sent to the jump host: it saw exactly one prompt and no failed login
    let n_prompts = calls.prompts.lock().unwrap().len();
    assert_eq!(n_prompts, 1, "the jump host asks once, the target never");
    assert_eq!(
        failed(),
        failed_before,
        "the jump host saw a wrong password"
    );
    assert!(log_count("sshd-jump", &["Accepted password for tester"]) >= 1);
    assert!(log_count("sshd-inner", &["Accepted password for tester"]) >= 1);

    // SFTP works on the target ...
    assert_eq!(c.home, "/home/tester");
    let names: Vec<_> = c
        .list_dir(&c.home)
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.name)
        .collect();
    assert!(names.contains(&"zone".to_string()), "{names:?}");
    // ... and so does the monitor
    let s = c
        .monitor_sample(true)
        .await
        .expect("monitor sample through the jump host");
    assert!(s.get("mem").is_some() || s.get("cpu").is_some(), "{s}");
    c.close().await;

    // remembered: the second connection asks about nothing but the jump host's password
    let (i, calls) = interaction(false, |_| Some(PASS.to_string()));
    let mut p = params("sshd-inner", Some(INNER_PASS), &kh);
    p.jumps = vec![hop("sshd-jump")];
    let c = SftpConnection::connect(p, i).await.unwrap();
    assert!(calls.host_keys.lock().unwrap().is_empty());
    c.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_jump_password_stops_before_the_target_and_never_sends_the_target_password() {
    need_servers!();
    let d = tmp("jump-wrong");
    let (i, calls) = interaction(true, |_| Some("wrong-jump-password".into()));
    let mut p = params("sshd-inner", Some(INNER_PASS), &d.join("known_hosts"));
    p.jumps = vec![hop("sshd-jump")];
    let r = SftpConnection::connect(p, i).await;
    let Err(ConnectError::Protocol(m)) = r else {
        panic!("expected a refusal by the jump host");
    };
    assert!(m.starts_with("Jump host sshd-jump:22"), "{m}");
    let keys = calls.host_keys.lock().unwrap();
    assert_eq!(keys.len(), 1, "the target is never contacted: {keys:?}");
    assert_eq!(keys[0].host, "sshd-jump");
    assert!(!m.contains(INNER_PASS) && !m.contains("wrong-jump-password"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_host_key_of_the_target_behind_the_jump_host_is_refused() {
    need_servers!();
    let d = tmp("jump-changed");
    let kh = d.join("known_hosts");
    // a key on file for the inner host that does not match the real one
    std::fs::write(
        &kh,
        "sshd-inner ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl\n",
    )
    .unwrap();
    let (i, _) = interaction(true, |_| Some(PASS.into()));
    let mut p = params("sshd-inner", Some(INNER_PASS), &kh);
    p.jumps = vec![hop("sshd-jump")];
    let r = SftpConnection::connect(p, i).await;
    assert!(
        matches!(r, Err(ConnectError::HostKeyChanged(ref k)) if k.host == "sshd-inner"),
        "{:?}",
        r.err()
    );
}
