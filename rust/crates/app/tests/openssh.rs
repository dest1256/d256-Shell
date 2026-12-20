#![allow(clippy::unwrap_used, clippy::expect_used)] // tests: a failure should stop the test
#![cfg(unix)] // the Windows run is tests/windows_ssh.rs
//! Stage 5 (d): the terminal through the system OpenSSH `ssh` on a local PTY, with the askpass bridge (our exe is the
//! helper of `ssh`). Docker TEST servers only. Run with
//! `D256_SSH_TESTS=1 bash rust/docker/dev.sh cargo test -p d256-app --test openssh -- --test-threads=1`.
mod common;

use common::*;
use d256_ssh::openssh::PasswordMode;
use d256_term::{SessionState, Size};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[test]
fn password_login_through_the_bridge_and_the_password_is_nowhere_in_the_process() {
    let Some(r) = rig("pw") else { return };
    let ui = Arc::new(Ui {
        asked: Mutex::new(vec![]),
        code: false,
        cancel: false,
    });
    let s = r.start("sshd-password", ui.clone());
    s.send(b"echo OK-$((6*7))\n".to_vec());
    wait_for(&s, "the command output", |t| t.lines().any(|l| l.trim() == "OK-42"));
    assert_eq!(ui.asked.lock().unwrap().len(), 1, "{:?}", ui.asked.lock().unwrap());
    assert!(ui.asked.lock().unwrap()[0].to_lowercase().contains("password"));
    #[cfg(target_os = "linux")]
    {
        let procs = proc_texts("d256-target");
        assert!(!procs.is_empty(), "the ssh process was not found");
        for (pid, cmd, env) in procs {
            assert!(!cmd.contains(PASS), "password in the command line of {pid}: {cmd}");
            assert!(!env.contains(PASS), "password in the environment of {pid}");
            assert!(
                env.contains("SSH_ASKPASS_REQUIRE=force") && env.contains("D256_ASKPASS_ENDPOINT="),
                "{env}"
            );
            assert!(!env.contains("PASSWORD"), "{env}");
        }
    }
    // no secrets in the generated files either
    for e in std::fs::read_dir(r.dir.join("run")).unwrap().flatten() {
        let t = std::fs::read(e.path()).unwrap_or_default();
        assert!(!String::from_utf8_lossy(&t).contains(PASS));
    }
    s.send(b"exit\n".to_vec());
    let t = Instant::now();
    while !matches!(s.state(), SessionState::Exited(_)) {
        assert!(t.elapsed() < Duration::from_secs(10), "the session did not end");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(s.state(), SessionState::Exited(Some(0)));
    // the generated config and the socket are gone after the process
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(
        std::fs::read_dir(r.dir.join("run")).unwrap().count(),
        0,
        "files left in run"
    );
}

#[test]
fn two_factor_asks_for_the_password_and_then_the_code() {
    let Some(r) = rig("2fa") else { return };
    let ui = Arc::new(Ui {
        asked: Mutex::new(vec![]),
        code: true,
        cancel: false,
    });
    let s = r.start("sshd-2fa", ui.clone());
    s.send(b"echo OK-$((6*7))\n".to_vec());
    wait_for(&s, "the command output", |t| t.lines().any(|l| l.trim() == "OK-42"));
    let asked = ui.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(asked[1].to_lowercase().contains("verification"), "{asked:?}");
}

#[test]
fn cancelling_the_prompt_ends_the_session_with_an_error() {
    let Some(r) = rig("cancel") else { return };
    let ui = Arc::new(Ui {
        asked: Mutex::new(vec![]),
        code: false,
        cancel: true,
    });
    let s = r.start("sshd-password", ui);
    let text = wait_for(&s, "the refusal", |t| t.contains("Permission denied"));
    assert!(text.contains("Permission denied"));
    let t = Instant::now();
    while !matches!(s.state(), SessionState::Exited(_)) {
        assert!(t.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        matches!(s.state(), SessionState::Exited(Some(c)) if c != 0),
        "{:?}",
        s.state()
    );
}

#[cfg(target_os = "linux")]
fn cpu_of(pid: &str) -> f64 {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    let f: Vec<&str> = stat.rsplit(')').next().unwrap_or("").split_whitespace().collect();
    let n = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    (n(11) + n(12)) / 100.0
}

/// Cost of heavy output through the local `ssh` (the numbers go to the report): CPU of this program (PTY thread + parser)
/// and of the `ssh` process separately, wall time. The built-in engine's numbers are in term/tests/pty.rs.
#[cfg(target_os = "linux")]
#[test]
fn heavy_output_yes_and_cat_through_the_local_ssh() {
    let Some(r) = rig("heavy") else { return };
    let ui = Arc::new(Ui {
        asked: Mutex::new(vec![]),
        code: false,
        cancel: false,
    });
    let s = r.start("sshd-password", ui);
    s.resize(Size { cols: 160, rows: 45 });
    wait_for(&s, "the prompt", |t| t.contains('$'));
    let ssh_pid = proc_texts("d256-target").first().map(|p| p.0.clone()).unwrap();
    let me = std::process::id().to_string();
    let measure = |name: &str, cmd: &str, marker: &str| {
        let (c0, k0, w0) = (cpu_of(&me), cpu_of(&ssh_pid), Instant::now());
        s.send(format!("{cmd}; echo {marker}\n").into_bytes());
        loop {
            if s.screen
                .lock()
                .unwrap()
                .screen_text()
                .lines()
                .any(|l| l.trim() == marker)
            {
                break;
            }
            assert!(w0.elapsed() < Duration::from_secs(120), "{name}: timeout");
            std::thread::sleep(Duration::from_millis(100));
        }
        let wall = w0.elapsed().as_secs_f64();
        eprintln!(
            "MEASURE openssh {name}: wall {wall:.2} s, our cpu {:.2} s, ssh cpu {:.2} s",
            cpu_of(&me) - c0,
            cpu_of(&ssh_pid) - k0
        );
    };
    measure("yes | head -c 50M", "yes | head -c 50000000", "DONE-YES");
    measure(
        "make big file",
        "head -c 37000000 /dev/urandom | base64 > /tmp/d256-big2.txt; ls -l /tmp/d256-big2.txt | wc -l",
        "DONE-MK",
    );
    measure("cat 50 MB text file", "cat /tmp/d256-big2.txt", "DONE-CAT");
    s.send(b"rm -f /tmp/d256-big2.txt; echo still-alive\n".to_vec());
    wait_for(&s, "still-alive", |t| t.contains("still-alive"));
    assert_eq!(s.screen.lock().unwrap().size(), Size { cols: 160, rows: 45 });
}

#[test]
fn expect_mode_for_an_old_client_types_the_saved_password_once_and_uses_no_askpass() {
    let Some(r) = rig("expect") else { return };
    let ui = Arc::new(Ui {
        asked: Mutex::new(vec![]),
        code: false,
        cancel: false,
    });
    let o = Opts {
        mode: PasswordMode::Expect,
        ..Opts::new("sshd-password")
    };
    let (s, _) = r.start_with(&o, ui.clone());
    wait_for(&s, "the shell prompt after the automatic password", |t| t.contains('$'));
    s.send(b"echo OK-$((6*7))\n".to_vec());
    wait_for(&s, "the command output", |t| t.lines().any(|l| l.trim() == "OK-42"));
    assert!(ui.asked.lock().unwrap().is_empty(), "no askpass in this mode");
    #[cfg(target_os = "linux")]
    for (pid, cmd, env) in proc_texts("d256-target") {
        assert!(!cmd.contains(PASS) && !env.contains(PASS), "password visible in {pid}");
        assert!(!env.contains("SSH_ASKPASS"), "{env}");
    }
    s.send(b"exit\n".to_vec());
}

#[test]
fn expect_mode_leaves_the_code_prompt_to_the_user() {
    let Some(r) = rig("expect2fa") else { return };
    let ui = Arc::new(Ui {
        asked: Mutex::new(vec![]),
        code: false,
        cancel: false,
    });
    let o = Opts {
        mode: PasswordMode::Expect,
        ..Opts::new("sshd-2fa")
    };
    let (s, _) = r.start_with(&o, ui);
    wait_for(&s, "the verification code prompt", |t| {
        t.to_lowercase().contains("verification")
    });
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        !s.screen.lock().unwrap().screen_text().contains(PASS),
        "the password must not be typed twice"
    );
    s.send(format!("{}\n", totp_now()).into_bytes()); // the user types the code
    wait_for(&s, "the shell prompt", |t| t.contains('$'));
}

#[test]
fn cyrillic_and_space_in_every_path_both_modes_with_and_without_copies() {
    // data folder, key, known_hosts, run folder, the askpass helper: all in a folder with Cyrillic and a space
    for (mode, ascii) in [
        (PasswordMode::Askpass, false),
        (PasswordMode::Askpass, true),
        (PasswordMode::Expect, true),
    ] {
        let Some(mut r) = rig("cyr") else { return };
        r.dir = r.dir.join("Проекты d256 Ключи");
        std::fs::create_dir_all(r.dir.join("run")).unwrap();
        r.kh = r.dir.join("известные хосты");
        // key login to sshd-key from a key file in that folder
        let key = r.dir.join("ключ id");
        std::fs::copy("/testkeys/id_ed25519", &key).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        // and a copy of our exe in a Cyrillic folder as the askpass helper
        let ui = Arc::new(Ui {
            asked: Mutex::new(vec![]),
            code: false,
            cancel: false,
        });
        let o = Opts {
            mode,
            key: Some(key.to_string_lossy().into_owned()),
            ascii_paths: ascii,
            ..Opts::new("sshd-key")
        };
        let (s, _) = r.start_with(&o, ui);
        wait_for(&s, "the shell prompt", |t| t.contains('$'));
        s.send(b"echo OK-$((6*7))\n".to_vec());
        wait_for(&s, "the command output", |t| t.lines().any(|l| l.trim() == "OK-42"));
        s.send(b"exit\n".to_vec());
        let t = Instant::now();
        while !matches!(s.state(), SessionState::Exited(_)) {
            assert!(t.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(50));
        }
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(
            std::fs::read_dir(r.dir.join("run")).unwrap().count(),
            0,
            "files left in run ({mode:?}, ascii {ascii})"
        );
    }
}

#[test]
fn the_password_of_a_jump_host_is_asked_once_not_twice() {
    let Some(r) = rig("hopcache") else { return };
    let ui = Arc::new(Ui {
        asked: Mutex::new(vec![]),
        code: false,
        cancel: false,
    });
    let o = Opts {
        args: "-J tester@sshd-password",
        ..Opts::new("sshd-kbdint")
    };
    let (s, pre) = r.start_with(&o, ui.clone());
    wait_for(&s, "the shell prompt", |t| t.contains('$'));
    s.send(b"echo OK-$((6*7))\n".to_vec());
    wait_for(&s, "the command output", |t| t.lines().any(|l| l.trim() == "OK-42"));
    let asked = ui.asked.lock().unwrap().clone();
    assert_eq!(pre, 1, "the preflight asked for the hop password once");
    assert!(
        !asked.iter().any(|q| q.contains("sshd-password")),
        "the hop password was asked again by ssh: {asked:?}"
    );
    assert!(
        !asked.is_empty(),
        "the target itself still asks (its own password): {asked:?}"
    );
}

/// Duplication with the OpenSSH engine: the client port of the `ssh` process is found in the kernel's socket table, and
/// a second (built-in) connection recognises the shell of that terminal by it.
#[cfg(target_os = "linux")]
#[test]
fn the_shell_of_an_openssh_terminal_is_found_by_the_local_port_of_the_ssh_process() {
    let Some(r) = rig("dupctx") else { return };
    let ui = Arc::new(Ui {
        asked: Mutex::new(vec![]),
        code: false,
        cancel: false,
    });
    let s = r.start("sshd-password", ui);
    s.send(b"cd /etc && sleep 303\n".to_vec());
    std::thread::sleep(Duration::from_millis(1500));
    let procs = proc_texts("d256-target");
    let pid: u32 = procs
        .iter()
        .find(|(_, cmd, _)| cmd.starts_with("ssh ") || cmd.contains("/ssh "))
        .expect("the ssh process")
        .0
        .parse()
        .unwrap();
    let port = d256_ssh::localport::local_port(pid, 22).expect("the local port of the ssh connection");
    let kh = r.kh.clone();
    let ctx = r.rt.block_on(async {
        let i = Arc::new(d256_ssh::Interaction {
            confirm_host_key: Box::new(|_| Box::pin(async { true })),
            prompt: Box::new(|_| Box::pin(async { Some(PASS.to_owned()) })),
        });
        let p = d256_ssh::ConnectParams {
            host: "sshd-password".into(),
            port: 22,
            username: "tester".into(),
            password: Some(PASS.into()),
            known_hosts: kh,
            connect_timeout: Duration::from_secs(10),
            key: None,
            jumps: vec![],
        };
        let c = d256_ssh::SshConnection::connect(p, i).await.unwrap();
        // our own connection has another port: asking with the port of the ssh process finds the OTHER terminal
        assert_ne!(c.local_port, Some(port));
        let ctx = d256_ssh::context::term_context(&c, Some(port)).await;
        c.disconnect().await;
        ctx
    });
    assert!(ctx.found, "{ctx:?}");
    assert_eq!(ctx.cwd.as_deref(), Some("/etc"));
    assert_eq!(ctx.fg, Some(vec!["sleep".into(), "303".into()]));
    s.send(b"\x03exit\n".to_vec());
}
