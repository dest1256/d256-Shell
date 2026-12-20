#![allow(clippy::unwrap_used, clippy::expect_used)] // tests: a failure should stop the test
//! Keepalive: a dead link is detected. Needs the host to `docker pause` the sshd container while the session is open, so it is
//! driven by `rust/tools/keepalive-test.sh` (it sets D256_KEEPALIVE_DIR); without it the test is skipped.
//! Protocol over files in that folder: the test writes `connected`; the host pauses the container and writes `paused`; the test
//! measures the time until the connection is reported lost, writes `result`; the host unpauses and writes `unpaused`;
//! the test connects again.
mod common;
use common::*;
use d256_ssh::{ConnectError, KEEPALIVE_INTERVAL, KEEPALIVE_MAX, SshConnection};
use std::path::Path;
use std::time::{Duration, Instant};

async fn wait_for(file: &Path, max: Duration) {
    let t = Instant::now();
    while !file.exists() {
        assert!(t.elapsed() < max, "timeout waiting for {}", file.display());
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paused_server_is_detected_by_keepalive_and_a_new_login_works_afterwards() {
    if !enabled() {
        return;
    }
    let Ok(dir) = std::env::var("D256_KEEPALIVE_DIR") else {
        eprintln!("SKIPPED: D256_KEEPALIVE_DIR is not set (run rust/tools/keepalive-test.sh)");
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let kh = tmp("keepalive").join("known_hosts");
    let (i, _) = interaction(true, |_| None);
    let c = SshConnection::connect(params("sshd-password", Some(PASS), &kh), i)
        .await
        .unwrap();
    let _channel = c.open_session().await.unwrap();
    assert!(!c.is_closed());
    std::fs::write(dir.join("connected"), "1").unwrap();
    wait_for(&dir.join("paused"), Duration::from_secs(60)).await;

    // ~ interval x (max + 1): the keepalive is sent every 30 s and the link is dropped after 4 unanswered requests
    let started = Instant::now();
    let limit = KEEPALIVE_INTERVAL * (KEEPALIVE_MAX as u32 + 2);
    while !c.is_closed() {
        assert!(
            started.elapsed() < limit,
            "the dead link was not detected within {limit:?}"
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let elapsed = started.elapsed();
    let err = c
        .open_session()
        .await
        .map(|_| ())
        .expect_err("a lost connection cannot open channels");
    assert!(matches!(err, ConnectError::ConnectionLost), "{err:?}");
    assert_eq!(err.to_string(), "Connection to the server lost.");
    let min = KEEPALIVE_INTERVAL * (KEEPALIVE_MAX as u32 - 1);
    assert!(elapsed >= min, "detected suspiciously early: {elapsed:?} < {min:?}");
    std::fs::write(
        dir.join("result"),
        format!("detected after {:.1} s; error: {err}", elapsed.as_secs_f64()),
    )
    .unwrap();

    wait_for(&dir.join("unpaused"), Duration::from_secs(60)).await;
    let (i, _) = interaction(true, |_| None);
    let again = SshConnection::connect(params("sshd-password", Some(PASS), &kh), i)
        .await
        .unwrap();
    assert!(again.open_session().await.is_ok(), "a new login works after unpause");
    again.disconnect().await;
}
