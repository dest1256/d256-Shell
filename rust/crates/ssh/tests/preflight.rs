//! Stage 5 (d): the host key check done before the OpenSSH `ssh` is started (same dialogs and `known_hosts` as the
//! built-in engine). Docker TEST servers only; run with `D256_SSH_TESTS=1`.
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;

use common::*;
use d256_core::sshargs::JumpSpec;
use d256_ssh::{ConnectError, SshConnection};

#[tokio::test]
async fn unknown_key_is_asked_once_and_remembered_without_logging_in() {
    if !enabled() {
        return;
    }
    let kh = tmp("pf1").join("known_hosts");
    let (i, calls) = interaction(true, |_| Some("never".into()));
    SshConnection::check_host_keys(params("sshd-kbdint", None, &kh), i)
        .await
        .unwrap();
    assert_eq!(calls.host_keys.lock().unwrap().len(), 1);
    assert!(
        calls.prompts.lock().unwrap().is_empty(),
        "no login, so no password or code is asked"
    );
    assert!(std::fs::read_to_string(&kh).unwrap().contains("sshd-kbdint"));
    // the second time nothing is asked
    let (i, calls) = interaction(true, |_| None);
    SshConnection::check_host_keys(params("sshd-kbdint", None, &kh), i)
        .await
        .unwrap();
    assert!(calls.host_keys.lock().unwrap().is_empty());
    // and the log of the server shows no login attempt of the preflight
}

#[tokio::test]
async fn refusing_the_key_and_a_changed_key_are_the_same_errors_as_for_a_connection() {
    if !enabled() {
        return;
    }
    let kh = tmp("pf2").join("known_hosts");
    let (i, _) = interaction(false, |_| None);
    let e = SshConnection::check_host_keys(params("sshd-password", None, &kh), i)
        .await
        .unwrap_err();
    assert!(matches!(e, ConnectError::HostKeyRejected), "{e}");
    // a wrong key on file for this host
    let (i, _) = interaction(true, |_| None);
    SshConnection::check_host_keys(params("sshd-otherkey", None, &kh), i.clone())
        .await
        .unwrap();
    let text = std::fs::read_to_string(&kh).unwrap();
    let other = text
        .lines()
        .find(|l| l.starts_with("sshd-otherkey"))
        .unwrap()
        .replace("sshd-otherkey", "sshd-password");
    std::fs::write(&kh, format!("{other}\n")).unwrap();
    let e = SshConnection::check_host_keys(params("sshd-password", None, &kh), i)
        .await
        .unwrap_err();
    assert!(matches!(e, ConnectError::HostKeyChanged(_)), "{e}");
}

#[tokio::test]
async fn the_hop_logs_in_and_the_target_only_shows_its_key() {
    if !enabled() {
        return;
    }
    let kh = tmp("pf3").join("known_hosts");
    let (i, calls) = interaction(true, |p| {
        (p.kind == d256_ssh::PromptKind::Password).then(|| PASS.to_owned())
    });
    let mut p = params("sshd-kbdint", None, &kh);
    p.jumps = vec![JumpSpec {
        user: None,
        host: "sshd-password".into(),
        port: 22,
    }];
    SshConnection::check_host_keys(p, i).await.unwrap();
    let hosts: Vec<String> = calls.host_keys.lock().unwrap().iter().map(|h| h.host.clone()).collect();
    assert_eq!(hosts, ["sshd-password", "sshd-kbdint"]);
    // only the hop asked for a password; the target was not logged in to
    assert_eq!(calls.prompts.lock().unwrap().len(), 1);
}
