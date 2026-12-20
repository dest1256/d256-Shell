#![allow(clippy::unwrap_used, clippy::expect_used)] // tests: a failure should stop the test
#![cfg(unix)] // the Windows run is tests/windows_ssh.rs
//! Stage 5 (d): REAL old OpenSSH clients (Ubuntu 20.04: 8.2p1, Debian buster: 7.9p1; built by tools/oldssh.sh into a docker
//! volume, TEST only) against the docker test servers: the expect mode, the refusal of askpass below 8.4 and the generated
//! `ssh_config` with jump hosts. Run for each client:
//! `D256_SSH_TESTS=1 D256_OLD_SSH=ubuntu2004 bash rust/docker/dev.sh cargo test -p d256-app --test old_clients -- --test-threads=1`
//! (and `D256_OLD_SSH=buster`). Without `D256_OLD_SSH_DIR` the tests skip themselves.
mod common;

use common::*;
use d256_core::settings::AutoPasswordMode;
use d256_ssh::openssh::{EngineChoice, EnginePref, PasswordMode, choose_engine};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn ui() -> Arc<Ui> {
    Arc::new(Ui {
        asked: Mutex::new(vec![]),
        code: false,
        cancel: false,
    })
}

#[test]
fn the_old_client_gets_the_expect_mode_not_askpass() {
    let Some(r) = rig_old("old-mode") else { return };
    let v = r.client.version;
    eprintln!("old client: {}", r.client.banner);
    assert!(v < (8, 4), "this test is for clients older than 8.4, got {v:?}");
    assert!(!r.client.supports_askpass_force());
    for s in [
        AutoPasswordMode::Auto,
        AutoPasswordMode::Askpass,
        AutoPasswordMode::Expect,
    ] {
        assert_eq!(PasswordMode::choose(s, &r.client), PasswordMode::Expect, "{s:?}");
    }
    assert_eq!(
        PasswordMode::choose(AutoPasswordMode::Off, &r.client),
        PasswordMode::Off
    );
    let c = choose_engine(EnginePref::Auto, Ok(r.client.clone()), AutoPasswordMode::Auto).unwrap();
    assert!(matches!(c, EngineChoice::OpenSsh { .. }));
    assert_eq!(c.label(), format!("OpenSSH {}.{} \u{2014} expect mode", v.0, v.1));
}

#[test]
fn expect_logs_in_with_the_saved_password_once() {
    let Some(r) = rig_old("old-expect") else { return };
    let ui = ui();
    let o = Opts {
        mode: PasswordMode::Expect,
        ..Opts::new("sshd-password")
    };
    let (s, _) = r.start_with(&o, ui.clone());
    wait_for(&s, "the shell prompt after the automatic password", |t| t.contains('$'));
    s.send(b"echo OK-$((6*7))\n".to_vec());
    wait_for(&s, "the command output", |t| t.lines().any(|l| l.trim() == "OK-42"));
    assert!(ui.asked.lock().unwrap().is_empty(), "no askpass in this mode");
    for (pid, cmd, env) in proc_texts("d256-target") {
        assert!(!cmd.contains(PASS) && !env.contains(PASS), "password visible in {pid}");
        assert!(!env.contains("SSH_ASKPASS"), "{env}");
    }
    s.send(b"exit\n".to_vec());
}

#[test]
fn forced_askpass_is_ignored_by_an_old_client_and_the_prompt_stays_in_the_terminal() {
    // what would happen if askpass were used with a client that does not know SSH_ASKPASS_REQUIRE (the reason for the refusal)
    let Some(r) = rig_old("old-askpass") else { return };
    let ui = ui();
    let o = Opts {
        mode: PasswordMode::Askpass, // forced on purpose: PasswordMode::choose never does this
        ..Opts::new("sshd-password")
    };
    let (s, _) = r.start_with(&o, ui.clone());
    wait_for(&s, "the password prompt in the terminal", |t| t.contains("password:"));
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        ui.asked.lock().unwrap().is_empty(),
        "an old ssh must not have used the askpass program"
    );
    // the user would have to type it themselves
    s.send(format!("{PASS}\n").into_bytes());
    wait_for(&s, "the shell prompt", |t| t.contains('$'));
}

#[test]
fn expect_through_jump_hosts_in_a_generated_ssh_config() {
    let Some(r) = rig_old("old-hops") else { return };
    let ui = ui();
    let o = Opts {
        mode: PasswordMode::Expect,
        args: "-J tester@sshd-password",
        ..Opts::new("sshd-kbdint")
    };
    let (s, pre) = r.start_with(&o, ui.clone());
    wait_for(&s, "the shell prompt after both automatic answers", |t| t.contains('$'));
    s.send(b"echo OK-$((6*7))\n".to_vec());
    wait_for(&s, "the command output", |t| t.lines().any(|l| l.trim() == "OK-42"));
    assert_eq!(pre, 1, "the hop password was typed once by the user (host key check)");
    assert!(ui.asked.lock().unwrap().is_empty());
    s.send(b"exit\n".to_vec());
}

#[test]
fn cyrillic_and_space_paths_with_the_old_client() {
    let Some(mut r) = rig_old("old-cyr") else { return };
    r.dir = r.dir.join("Проекты d256 Ключи");
    std::fs::create_dir_all(r.dir.join("run")).unwrap();
    r.kh = r.dir.join("известные хосты");
    let key = r.dir.join("ключ id");
    std::fs::copy("/testkeys/id_ed25519", &key).unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    for ascii in [false, true] {
        let o = Opts {
            mode: PasswordMode::Expect,
            key: Some(key.to_string_lossy().into_owned()),
            ascii_paths: ascii,
            ..Opts::new("sshd-key")
        };
        let (s, _) = r.start_with(&o, ui());
        wait_for(&s, "the shell prompt", |t| t.contains('$'));
        s.send(b"exit\n".to_vec());
    }
}
