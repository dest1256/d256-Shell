//! D4: REAL old OpenSSH clients (Ubuntu 20.04: 8.2p1, Debian buster: 7.9p1; scripts/oldssh.sh puts them into the dev container)
//! against the docker test servers. Old clients do not know `SSH_ASKPASS_REQUIRE` (8.4+): the terminal logs in in the
//! "expect" mode (the saved password is typed once, everything else stays in the terminal), and files and monitor are carried
//! by the built-in client. Run once for each client:
//!   D256_OLD_SSH=/home/dev/.cache/oldssh/ubuntu2004/bin/ssh bash scripts/test-term.sh old_   (and .../buster/bin/ssh)
//! Without `D256_OLD_SSH` the tests skip themselves (scripts/check-all.sh runs both clients).
#![cfg(unix)]
#[path = "../../core/tests/common/mod.rs"]
mod common;
#[path = "harness/mod.rs"]
mod harness;

use common::*;
use harness::*;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

macro_rules! need_old {
    () => {
        if !enabled() || std::env::var_os("D256_OLD_SSH").is_none() {
            eprintln!("SKIPPED: D256_OLD_SSH is not set (scripts/oldssh.sh, then see the head of this file)");
            return;
        }
    };
}

/// The service of `harness::service` already uses D256_OLD_SSH as the ssh program; the engines the scenarios are about
/// are set explicitly (terminal on the system ssh; files and monitor: Automatic, like a user who changed nothing).
fn old_service(name: &str) -> std::sync::Arc<d256shell_core::service::Service> {
    let svc = service(name, ASKPASS_EXE);
    svc.call(
        "set_settings",
        json!({"terminal_engine": "openssh", "sftp_engine": "auto", "monitor_engine": "auto"}),
    )
    .unwrap();
    svc
}

fn add_key(svc: &d256shell_core::service::Service, path: &str, password: &str) -> String {
    svc.call(
        "save_server",
        json!({"name": "key", "host": "sshd-key", "port": 22, "username": USER, "password": password, "key_path": path}),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn cmdline_and_environ(pid: u32) -> (String, String) {
    let rd = |f: &str| {
        String::from_utf8_lossy(&std::fs::read(format!("/proc/{pid}/{f}")).unwrap_or_default())
            .replace('\0', " ")
    };
    (rd("cmdline"), rd("environ"))
}

#[test]
fn old_the_client_is_old_and_logs_in_with_the_saved_password_once_in_the_expect_mode() {
    need_old!();
    let svc = old_service("old1");
    let sid = add_server(&svc, "sshd-password", PASS);
    let before = log_count("sshd-password", &["Failed password"]);
    let session = connect(&svc, &sid, |p| panic!("unexpected question: {p}"));
    let (mut t, info) = Term::open(&svc, &session);
    let v = info["ssh_version"].as_str().unwrap_or_default().to_string();
    eprintln!("old client: {v}");
    assert!(
        v.contains("OpenSSH_8.2") || v.contains("OpenSSH_7."),
        "not an old client: {info}"
    );
    assert_eq!(info["mode"], "expect", "{info}");
    assert_eq!(info["engine"], "openssh", "{info}");
    let at = t.expect(READY, 0, T);
    t.send("echo old-$((6*7))\r");
    t.expect("old-42", at, T);
    // the password is typed once and is nowhere to be seen: not on the command line, not in the environment of ssh
    let (cmd, env) = cmdline_and_environ(svc.term_pid(&t.id).unwrap());
    assert!(!cmd.contains(PASS) && !env.contains(PASS), "{cmd}");
    assert!(
        !env.contains("SSH_ASKPASS"),
        "askpass must not be used by an old client: {env}"
    );
    assert_eq!(
        log_count("sshd-password", &["Failed password"]),
        before,
        "no failed attempt"
    );
}

#[test]
fn old_two_factor_password_is_automatic_and_the_code_stays_in_the_terminal() {
    need_old!();
    let svc = old_service("old2");
    let sid = add_server(&svc, "sshd-2fa", PASS);
    // the login of the files (built-in client) asks for the code in the dialog
    let session = connect(&svc, &sid, |_| Some(totp_now()));
    let (mut t, _) = Term::open(&svc, &session);
    // ssh typed the password itself and now shows the code prompt in the terminal, where the user types it
    let at = t.expect("Verification code", 0, T);
    assert!(!t.text().contains(PASS), "the password must not be echoed");
    t.send(&format!("{}\r", totp_now()));
    t.expect(READY, at, T);
}

#[test]
fn old_key_login_in_the_terminal_needs_no_password() {
    need_old!();
    let svc = old_service("old3");
    let sid = add_key(&svc, "/testkeys/id_ed25519", "");
    let session = connect(&svc, &sid, |p| panic!("unexpected question: {p}"));
    let before_pw = log_count("sshd-key", &["Accepted password"]);
    let (mut t, _) = Term::open(&svc, &session);
    let at = t.expect(READY, 0, T);
    t.send("echo key-$((20+22))\r");
    t.expect("key-42", at, T);
    assert_eq!(log_count("sshd-key", &["Accepted password"]), before_pw);
    let (cmd, _) = cmdline_and_environ(svc.term_pid(&t.id).unwrap());
    assert!(
        cmd.contains("-i /testkeys/id_ed25519") && !cmd.contains(PASS),
        "{cmd}"
    );
}

#[test]
fn old_without_a_saved_password_nothing_is_typed_and_the_prompt_stays_for_the_user() {
    need_old!();
    let svc = old_service("old4");
    // no saved password: the login of the files asks in the dialog (answered here)
    let sid = add_server(&svc, "sshd-password", "");
    let session = connect(&svc, &sid, |_| Some(PASS.into()));
    let before = log_count("sshd-password", &["Failed password"]);
    let (mut t, _) = Term::open(&svc, &session);
    // the terminal's ssh asks for the password in the terminal itself; the program types nothing on its own
    let at = t.expect("assword:", 0, T);
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_millis(1500) {
        t.pump(Duration::from_millis(100));
    }
    assert!(
        !t.text()[at..].contains(READY),
        "a shell without a typed password?! Output:\n{}",
        t.text()
    );
    t.send(&format!("{PASS}\r"));
    t.expect(READY, at, T);
    assert_eq!(
        log_count("sshd-password", &["Failed password"]),
        before,
        "no failed attempt"
    );
}

#[test]
fn old_files_and_monitor_are_carried_by_the_built_in_client_and_say_why() {
    need_old!();
    let svc = old_service("old5");
    let sid = add_server(&svc, "sshd-password", PASS);
    let e = svc.call("engines_for", json!({"server_id": sid})).unwrap();
    assert_eq!(e["terminal"], "openssh", "{e}");
    assert_eq!(
        (e["files"].as_str(), e["monitor"].as_str()),
        (Some("builtin"), Some("builtin")),
        "{e}"
    );
    assert!(
        e.to_string().contains("older than 8.4"),
        "the reason must be named: {e}"
    );
    let r = connect_full(&svc, &sid, |p| panic!("unexpected question: {p}"));
    assert_eq!(
        (r["sftp_engine"].as_str(), r["monitor_engine"].as_str()),
        (Some("builtin"), Some("builtin")),
        "{r}"
    );
    let session = r["session_id"].as_str().unwrap().to_string();
    svc.call(
        "list_dir",
        json!({"session_id": session, "path": r["home"]}),
    )
    .unwrap();
    let m = svc
        .call(
            "monitor_sample",
            json!({"session_id": session, "info": true}),
        )
        .unwrap();
    assert!(m.get("mem").is_some() || m.get("load").is_some(), "{m}");
    // and the terminal of the same session works
    let (mut t, _) = Term::open(&svc, &session);
    t.expect(READY, 0, T);
}

#[test]
fn old_an_explicit_openssh_for_the_files_is_refused_clearly_and_the_terminal_still_works() {
    need_old!();
    let svc = old_service("old6");
    svc.call("set_settings", json!({"sftp_engine": "openssh"}))
        .unwrap();
    let sid = add_server(&svc, "sshd-password", PASS);
    let r = connect_full(&svc, &sid, |p| panic!("unexpected question: {p}"));
    let session = r["session_id"].as_str().unwrap().to_string();
    let why = r["sftp_error"].as_str().unwrap_or_default().to_string();
    assert!(
        why.contains("8.4"),
        "the refusal must name the version: {r}"
    );
    let (mut t, _) = Term::open(&svc, &session);
    t.expect(READY, 0, T);
}

#[test]
fn old_duplicate_finds_the_folder_and_the_running_program() {
    need_old!();
    let svc = old_service("old7");
    let sid = add_server(&svc, "sshd-password", PASS);
    let session = connect(&svc, &sid, |p| panic!("unexpected question: {p}"));
    let (mut t, _) = Term::open(&svc, &session);
    let at = t.expect(READY, 0, T);
    t.send("cd /usr && tail -f /etc/hostname\r");
    std::thread::sleep(Duration::from_millis(800));
    let _ = at;
    let c: Value = svc.call("term_context", json!({"term_id": t.id})).unwrap();
    assert_eq!(c["found"], true, "{c}");
    assert_eq!(c["cwd"], "/usr", "{c}");
    assert_eq!(c["fg"], json!(["tail", "-f", "/etc/hostname"]), "{c}");
}

#[test]
fn old_folders_with_a_space_and_cyrillic_letters_work() {
    need_old!();
    let svc = old_service("old8");
    let dir = tmp("old8-Проекты d256 ключи");
    let k = dir.join("ключ id");
    std::fs::copy("/testkeys/id_ed25519", &k).unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&k, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let sid = add_key(&svc, &k.to_string_lossy(), "");
    let session = connect(&svc, &sid, |p| panic!("unexpected question: {p}"));
    let (mut t, _) = Term::open(&svc, &session);
    let at = t.expect(READY, 0, T);
    t.send("echo cyr-$((20+22))\r");
    t.expect("cyr-42", at, T);
}

#[test]
fn old_a_jump_host_works_and_each_password_goes_where_it_belongs() {
    need_old!();
    let svc = old_service("old9");
    // sshd-inner is reachable only through sshd-jump (a hop saved in the vault with its own password, the target has another)
    svc.call(
        "save_server",
        json!({"name": "hop", "host": "sshd-jump", "port": 22, "username": USER, "password": PASS}),
    )
    .unwrap();
    let sid = svc
        .call(
            "save_server",
            json!({"name": "inner", "host": "sshd-inner", "port": 22, "username": USER, "password": "innerpass",
                   "ssh_extra_args": "-J tester@sshd-jump"}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let session = connect(&svc, &sid, |p| panic!("unexpected question: {p}"));
    let failed_before = log_count("sshd-jump", &["Failed password"]);
    let (mut t, _) = Term::open(&svc, &session);
    // the program types the saved password once (the old client has the expect mode): whatever else ssh asks (a hop,
    // a host key) is in the terminal. Answer like a user would until the shell is there.
    let t0 = Instant::now();
    let (mut yes, mut jump_pw, mut inner_pw) = (0, 0, 0);
    loop {
        let text = t.text();
        if text.trim_end().ends_with(READY.trim_end()) {
            break;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(40),
            "no shell. Output:\n{text}"
        );
        if text.matches("(yes/no").count() > yes {
            yes += 1;
            t.send("yes\r");
        } else if text.trim_end().ends_with("sshd-jump's password:")
            && text.matches("sshd-jump's password:").count() > jump_pw
        {
            // the hop is somebody else's prompt: the program does not type the target's password there
            jump_pw = text.matches("sshd-jump's password:").count();
            t.send("testpass\r");
        }
        if text.trim_end().ends_with("sshd-inner's password:")
            && text.matches("sshd-inner's password:").count() > inner_pw
        {
            inner_pw = text.matches("sshd-inner's password:").count();
            t.send("innerpass\r");
        }
        t.pump(Duration::from_millis(100));
    }
    // the target's saved password was NOT sent to the hop (the program types only where the prompt names the target);
    // with a jump host the old client's prompts are the user's, which is the documented limit of the expect mode
    assert_eq!(
        (jump_pw, inner_pw),
        (1, 1),
        "hop prompts {jump_pw}, target prompts {inner_pw}"
    );
    assert_eq!(
        log_count("sshd-jump", &["Failed password"]),
        failed_before,
        "the hop must never see the target's password"
    );
    let at = t.out.len();
    t.send("echo hop-$((20+22)); hostname\r");
    t.expect("hop-42", at, T);
}
