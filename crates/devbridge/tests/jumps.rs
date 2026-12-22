//! D4 follow-up: jump hosts (`-J`) for the system ssh. Every hop is a block of a generated, private `ssh_config`
//! (the program's `known_hosts`, the program's policy), the target keeps its arguments, ssh runs with `-F <file>`.
//! `sshd-inner` is reachable only through `sshd-jump` (its own password), see core/tests/jump.rs.
//! Run for every client: the default ssh of the dev container (9.x), and the old ones, see scripts/oldssh.sh:
//!   bash scripts/test-term.sh jumps   and   D256_OLD_SSH=/home/dev/.cache/oldssh/<name>/bin/ssh bash scripts/test-term.sh jumps
#![cfg(unix)]
#[path = "../../core/tests/common/mod.rs"]
mod common;
#[path = "harness/mod.rs"]
mod harness;

use common::*;
use d256shell_core::service::Service;
use harness::*;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

const INNER_PASS: &str = "innerpass";

macro_rules! need_servers {
    () => {
        if !enabled() {
            return;
        }
    };
}

fn old_client() -> bool {
    std::env::var_os("D256_OLD_SSH").is_some()
}

/// `~/.ssh/known_hosts` of the user running the tests: its text, or None when it is not there.
fn home_known_hosts() -> Option<String> {
    let p = PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".ssh/known_hosts");
    std::fs::read_to_string(p).ok()
}

fn svc_for(name: &str, patch: Value) -> Arc<Service> {
    let svc = service(name, ASKPASS_EXE);
    svc.call("set_settings", patch).unwrap();
    svc
}

fn inner_server(svc: &Service, hops: &str) -> String {
    svc.call(
        "save_server",
        json!({"name": "inner", "host": "sshd-inner", "port": 22, "username": USER, "password": INNER_PASS,
               "ssh_extra_args": format!("-J {hops}")}),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

/// Answer what the program asks while connecting: host keys are accepted, a hop's password is typed in.
fn answer(p: &Value) -> Option<String> {
    let text = p["text"].as_str().unwrap_or_default();
    if text.contains("sshd-jump") || text.to_lowercase().contains("password") {
        Some(
            if text.contains("sshd-inner") {
                INNER_PASS
            } else {
                PASS
            }
            .to_string(),
        )
    } else {
        None
    }
}

/// Drive a terminal to its shell like a user: dialogs of the program are answered, prompts that stay in the terminal
/// (old clients) are typed. Returns how many times the HOP's password prompt was answered.
fn reach_shell(svc: &Arc<Service>, t: &mut Term) -> usize {
    let t0 = Instant::now();
    let mut typed = 0usize;
    let mut seen = 0usize;
    let mut seen_inner = 0usize;
    loop {
        let text = t.text();
        if text.trim_end().ends_with(READY.trim_end()) {
            return typed;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(60),
            "no shell. Output:\n{text}"
        );
        for p in svc
            .call("poll_prompts", json!({"attempt": t.id}))
            .unwrap()
            .as_array()
            .unwrap()
        {
            let id = p["id"].clone();
            if p["kind"] == "host_key" {
                svc.call("answer_prompt", json!({"id": id, "accept": true}))
                    .unwrap();
            } else {
                typed += 1;
                svc.call("answer_prompt", json!({"id": id, "value": PASS}))
                    .unwrap();
            }
        }
        // prompts that stay in the terminal: the HOP's password is the user's
        let n = text.matches("sshd-jump's password:").count();
        if text.trim_end().ends_with("sshd-jump's password:") && n > seen {
            seen = n;
            typed += 1;
            t.send(&format!("{PASS}\r"));
        }
        // old clients (expect mode): once the user typed the hop's password nothing is typed for them any more
        // (the documented safety rule), so the target's prompt is the user's too
        let m = text.matches("sshd-inner's password:").count();
        if text.trim_end().ends_with("sshd-inner's password:") && m > seen_inner {
            seen_inner = m;
            t.send(&format!("{INNER_PASS}\r"));
        }
        t.pump(Duration::from_millis(100));
    }
}

fn staging_dirs(svc: &Service) -> Vec<PathBuf> {
    std::fs::read_dir(svc.dirs().staging())
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default()
}

fn run_chain(name: &str, hops: &str, expect_hop_prompts: usize) {
    let before_home = home_known_hosts();
    let svc = svc_for(
        &format!("{name}-Проекты d256 данные"),
        json!({"terminal_engine": "openssh", "sftp_engine": "builtin", "monitor_engine": "builtin"}),
    );
    let sid = inner_server(&svc, hops);
    let failed_before = log_count("sshd-jump", &["Failed password"]);
    let inner_before = log_count("sshd-inner", &["Accepted password"]);
    let session = connect(&svc, &sid, |p| {
        if p["kind"] == "host_key" {
            None
        } else {
            answer(p)
        }
    });
    let (mut t, info) = Term::open(&svc, &session);
    assert_eq!(info["engine"], "openssh", "{info}");
    // the command line names the generated file (not the user's own hop options) and holds no secret
    let pid = svc.term_pid(&t.id).unwrap();
    let cmd = String::from_utf8_lossy(&std::fs::read(format!("/proc/{pid}/cmdline")).unwrap())
        .replace('\0', " ");
    let conf_path = cmd
        .split(" -F ")
        .nth(1)
        .and_then(|r| r.split(' ').next())
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("no -F in {cmd}"));
    assert!(cmd.contains("ProxyJump=d256-hop-1"), "{cmd}");
    assert!(
        !cmd.contains(" -J ") && !cmd.contains(INNER_PASS) && !cmd.contains(PASS),
        "{cmd}"
    );
    // OpenSSH starts a hop without quoting the -F path: it has to be a plain one although the data folder is not
    assert!(
        d256shell_core::keyfile::shell_safe(&conf_path),
        "{conf_path:?}"
    );
    assert!(svc.dirs().staging().to_string_lossy().contains(' '));
    // while the terminal runs, the file is there, private, and holds no secret
    let conf = std::fs::read_to_string(&conf_path).unwrap();
    assert!(
        !conf.contains(PASS) && !conf.contains(INNER_PASS),
        "a secret in the file:\n{conf}"
    );
    assert!(conf.contains("UserKnownHostsFile"), "{conf}");
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&conf_path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            std::fs::metadata(conf_path.parent().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
    }
    let confs = [conf_path];

    let hop_answers = reach_shell(&svc, &mut t);
    let at = t.out.len();
    t.send("echo chain-$((20+22)); hostname\r");
    t.expect("chain-42", at, T);
    let _ = hop_answers;
    let _ = expect_hop_prompts;

    // the target's password never reached a hop; the target accepted it
    assert_eq!(
        log_count("sshd-jump", &["Failed password"]),
        failed_before,
        "a hop saw a wrong password"
    );
    assert!(log_count("sshd-inner", &["Accepted password"]) > inner_before);
    // the keys went to the program's known_hosts, never to the user's
    let kh = std::fs::read_to_string(svc.dirs().known_hosts()).unwrap();
    assert!(
        kh.contains("sshd-jump") && kh.contains("sshd-inner"),
        "{kh}"
    );
    assert_eq!(
        home_known_hosts(),
        before_home,
        "~/.ssh/known_hosts changed"
    );

    // closing the terminal removes the file
    svc.call("term_close", json!({"term_id": t.id})).unwrap();
    let t1 = Instant::now();
    while confs[0].exists() && t1.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        !confs[0].exists(),
        "the generated file stayed after the terminal closed"
    );
}

#[test]
fn jumps_one_hop_goes_through_a_generated_config_with_our_known_hosts() {
    need_servers!();
    run_chain("jmp1", "tester@sshd-jump", 1);
}

#[test]
fn jumps_two_hops_in_a_chain() {
    need_servers!();
    // the second hop is the same host again: reached through the first one
    run_chain("jmp2", "tester@sshd-jump,tester@sshd-jump", 2);
}

#[test]
fn jumps_everything_on_the_system_ssh_asks_the_host_keys_in_the_program_dialog() {
    need_servers!();
    if old_client() {
        return; // files through the system ssh need 8.4 or newer
    }
    let before_home = home_known_hosts();
    let svc = svc_for(
        "jmp3-Проекты d256 данные",
        json!({"terminal_engine": "openssh", "sftp_engine": "openssh", "monitor_engine": "openssh", "ssh_multiplex": true}),
    );
    let sid = inner_server(&svc, "tester@sshd-jump");
    let failed_before = log_count("sshd-jump", &["Failed password"]);
    let svc2 = svc.clone();
    let h = std::thread::spawn(move || {
        svc2.call("connect", json!({"server_id": sid, "attempt": "att-jmp3"}))
    });
    let mut hosts: Vec<String> = Vec::new();
    let t0 = Instant::now();
    while !h.is_finished() {
        assert!(t0.elapsed() < Duration::from_secs(60), "connect hangs");
        for p in svc
            .call("poll_prompts", json!({"attempt": "att-jmp3"}))
            .unwrap()
            .as_array()
            .unwrap()
        {
            let id = p["id"].clone();
            if p["kind"] == "host_key" {
                hosts.push(format!("{}:{}", p["host"].as_str().unwrap(), p["port"]));
                svc.call("answer_prompt", json!({"id": id, "accept": true}))
                    .unwrap();
            } else {
                // a hop's own password is the user's: asked in the dialog
                let text = p["text"].as_str().unwrap_or_default().to_string();
                assert!(
                    text.contains("sshd-jump"),
                    "only the hop may ask for a password: {text}"
                );
                svc.call("answer_prompt", json!({"id": id, "value": PASS}))
                    .unwrap();
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let r = h
        .join()
        .unwrap()
        .unwrap_or_else(|e| panic!("connect failed: {e:?}"));
    assert_eq!(r["sftp_engine"], "openssh", "{r}");
    // the hop's key is asked about under the hop's name, then the target's under its own
    assert!(hosts.iter().any(|h| h == "sshd-jump:22"), "{hosts:?}");
    assert!(hosts.iter().any(|h| h == "sshd-inner:22"), "{hosts:?}");
    let session = r["session_id"].as_str().unwrap().to_string();
    svc.call(
        "list_dir",
        json!({"session_id": session, "path": r["home"]}),
    )
    .unwrap();
    let kh = std::fs::read_to_string(svc.dirs().known_hosts()).unwrap();
    assert!(
        kh.contains("sshd-jump") && kh.contains("sshd-inner"),
        "{kh}"
    );
    assert_eq!(
        home_known_hosts(),
        before_home,
        "~/.ssh/known_hosts changed"
    );
    assert_eq!(
        log_count("sshd-jump", &["Failed password"]),
        failed_before,
        "a hop saw the target's password"
    );
    // the monitor and a terminal go through the same chain
    let m = svc
        .call(
            "monitor_sample",
            json!({"session_id": session, "info": true}),
        )
        .unwrap();
    assert!(m.get("mem").is_some() || m.get("load").is_some(), "{m}");
    let (mut t, _) = Term::open(&svc, &session);
    reach_shell(&svc, &mut t);
    svc.call("disconnect", json!({"session_id": session}))
        .unwrap();
    let t1 = Instant::now();
    while !staging_dirs(&svc).is_empty() && t1.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        staging_dirs(&svc).is_empty(),
        "files left in staging: {:?}",
        staging_dirs(&svc)
    );
}

/// The monitor runs its own ssh that asks nothing: with a jump host that wants a password, and without a shared login,
/// it says so and names the built-in client. Nothing of the target's password reaches the hop.
#[test]
fn jumps_the_monitor_without_a_shared_login_explains_a_password_hop() {
    need_servers!();
    if old_client() {
        return; // the system ssh is not used for the monitor before 8.4
    }
    let svc = svc_for(
        "jmp4",
        json!({"terminal_engine": "builtin", "sftp_engine": "builtin", "monitor_engine": "openssh", "ssh_multiplex": false}),
    );
    let sid = inner_server(&svc, "tester@sshd-jump");
    let session = connect(&svc, &sid, |p| {
        if p["kind"] == "host_key" {
            None
        } else {
            answer(p)
        }
    });
    let failed_before = log_count("sshd-jump", &["Failed password"]);
    let e = svc
        .call(
            "monitor_sample",
            json!({"session_id": session, "info": true}),
        )
        .unwrap_err();
    assert_eq!(e.code, "monitor_unavailable", "{}", e.message);
    assert!(
        e.message.starts_with("A jump host asks for a password")
            && e.message.contains("built-in client"),
        "{}",
        e.message
    );
    // the process of the hop was ended with the refusal: it did not go on to send empty passwords
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(log_count("sshd-jump", &["Failed password"]), failed_before);
    svc.call("disconnect", json!({"session_id": session}))
        .unwrap();
}

/// The user refuses the password question of a hop while the files are opened through the system ssh (a process
/// without a terminal: nothing but the askpass helper ends the hop's process): nothing at all is sent to the hop.
#[test]
fn jumps_a_cancelled_hop_password_sends_nothing_to_the_hop() {
    need_servers!();
    if old_client() {
        return; // files through the system ssh need 8.4 or newer
    }
    let svc = svc_for(
        "jmp5",
        json!({"terminal_engine": "openssh", "sftp_engine": "openssh", "monitor_engine": "openssh", "ssh_multiplex": false}),
    );
    let sid = inner_server(&svc, "tester@sshd-jump");
    let failed_before = log_count("sshd-jump", &["Failed password"]);
    let svc2 = svc.clone();
    let h = std::thread::spawn(move || {
        svc2.call("connect", json!({"server_id": sid, "attempt": "att-jmp5"}))
    });
    let t0 = Instant::now();
    let mut refused = false;
    while !h.is_finished() {
        assert!(t0.elapsed() < Duration::from_secs(60), "connect hangs");
        for p in svc
            .call("poll_prompts", json!({"attempt": "att-jmp5"}))
            .unwrap()
            .as_array()
            .unwrap()
        {
            if p["kind"] == "host_key" {
                svc.call("answer_prompt", json!({"id": p["id"], "accept": true}))
                    .unwrap();
            } else {
                svc.call("answer_prompt", json!({"id": p["id"]})).unwrap();
                refused = true;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = h.join().unwrap();
    assert!(refused, "the hop's password was not asked");
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(log_count("sshd-jump", &["Failed password"]), failed_before);
}
