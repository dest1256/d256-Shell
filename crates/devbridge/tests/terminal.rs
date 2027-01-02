//! Terminal integration tests: the real system `ssh` in a PTY against the docker test servers, with this
//! package's binary acting as the SSH_ASKPASS helper (exactly like the shipped exe).
#![cfg(unix)]
#[path = "../../core/tests/common/mod.rs"]
mod common;
#[path = "harness/mod.rs"]
mod harness;

use base64ct::{Base64, Encoding};
use common::*;
use d256shell_core::service::Service;
use d256shell_core::terminal::args::{build_args, SshTarget};
use d256shell_core::terminal::askpass::{self, AskInfo, AskpassServer, SavedPasswordPolicy};
use d256shell_core::terminal::session::{ReadResult, TermOptions, TermSession};
use harness::*;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

macro_rules! need_servers {
    () => {
        if !enabled() {
            return;
        }
    };
}

#[test]
fn askpass_login_runs_a_command_without_typing_a_password() {
    need_servers!();
    let svc = service("tl1", ASKPASS_EXE);
    let sid = add_server(&svc, "sshd-password", PASS);
    let session = connect(&svc, &sid, |_| None);
    let (mut t, info) = Term::open(&svc, &session);
    assert_eq!(info["mode"], "askpass", "{info}");
    let at = t.expect(READY, 0, T);
    t.send("echo marker-$((1000+234))\r");
    t.expect("marker-1234", at, T);
    let text = t.text();
    assert!(
        !text.to_lowercase().contains("password:"),
        "askpass must be invisible in the terminal:\n{text}"
    );
    // no question was shown to the user for a plain saved password
    assert_eq!(
        svc.call("poll_prompts", json!({"attempt": t.id})).unwrap(),
        json!([])
    );
    t.send("exit\r");
    assert_eq!(t.wait_exit(T), 0);
}

#[test]
fn askpass_helper_path_with_spaces_works() {
    need_servers!();
    let dir = tmp("spaces").join("Test Folder").join("Shell port");
    std::fs::create_dir_all(&dir).unwrap();
    let exe = dir.join("d256 Shell askpass");
    std::fs::copy(ASKPASS_EXE, &exe).unwrap();
    let svc = service("tl2", exe.to_str().unwrap());
    let mut t = login(&svc, "sshd-password", PASS);
    t.send("echo spaces-ok\r");
    t.expect("spaces-ok", 0, T);
}

#[test]
fn two_factor_code_in_the_terminal_goes_to_the_user() {
    need_servers!();
    let svc = service("tl3", ASKPASS_EXE);
    let sid = add_server(&svc, "sshd-2fa", PASS);
    // SFTP login needs the code as well
    let session = connect(&svc, &sid, |_| Some(totp_now()));
    let (mut t, _) = Term::open(&svc, &session);
    // the terminal's ssh asks again: password (saved, automatic) then the verification code (user)
    let t0 = Instant::now();
    let prompt = loop {
        let ps = svc.call("poll_prompts", json!({"attempt": t.id})).unwrap();
        if let Some(p) = ps.as_array().and_then(|a| a.first()) {
            break p.clone();
        }
        t.pump(Duration::from_millis(50));
        assert!(t0.elapsed() < T, "no 2FA prompt. Output:\n{}", t.text());
    };
    assert!(
        prompt["text"]
            .as_str()
            .unwrap()
            .to_lowercase()
            .contains("verification code"),
        "{prompt}"
    );
    assert_eq!(prompt["is_password"], false);
    svc.call(
        "answer_prompt",
        json!({"id": prompt["id"], "value": totp_now()}),
    )
    .unwrap();
    t.expect(READY, 0, T);
}

/// Wrong saved password: ssh asks askpass again after the failure; the second request must go to the
/// user (here: cancelled) and the server must see exactly one failed password.
#[test]
fn wrong_saved_password_means_one_failed_attempt_and_a_question_for_the_user() {
    need_servers!();
    let d = tmp("tl4");
    let kh = d.join("known_hosts");
    let scan = std::process::Command::new("ssh-keyscan")
        .args(["-t", "ed25519", "sshd-password"])
        .output()
        .unwrap();
    let line = String::from_utf8_lossy(&scan.stdout)
        .lines()
        .find(|l| !l.starts_with('#'))
        .unwrap()
        .to_string();
    std::fs::write(&kh, format!("{line}\n")).unwrap();

    let asked: Arc<Mutex<Vec<(String, bool, bool)>>> = Arc::default();
    let (a2, policy) = (
        asked.clone(),
        SavedPasswordPolicy::new(Some("definitely-wrong".into())),
    );
    // like Hub: when the user refuses to answer, ssh is killed BEFORE the helper is told, otherwise
    // OpenSSH sends an empty password for its next attempt
    let victim: Arc<Mutex<Option<std::sync::Weak<TermSession>>>> = Arc::default();
    let v2 = victim.clone();
    let server = AskpassServer::start(
        Arc::new(move |prompt: &str| {
            policy.decide(prompt, &|i: AskInfo<'_>| {
                a2.lock().unwrap().push((
                    i.prompt.to_string(),
                    i.is_password,
                    i.saved_password_rejected,
                ));
                None // the user cancels the dialog
            })
        }),
        Some(Arc::new(move || {
            if let Some(s) = v2
                .lock()
                .unwrap()
                .as_ref()
                .and_then(std::sync::Weak::upgrade)
            {
                s.close();
            }
        })),
    )
    .unwrap();

    let args = build_args(
        &SshTarget {
            host: "sshd-password",
            port: 22,
            username: USER,
            extra: "",
            identity: None,
        },
        &kh,
    )
    .unwrap();
    let env = vec![
        (
            "SSH_ASKPASS".to_string(),
            askpass::askpass_program_path(std::path::Path::new(ASKPASS_EXE)),
        ),
        ("SSH_ASKPASS_REQUIRE".to_string(), "force".to_string()),
        (askpass::ENV_FLAG.to_string(), "1".to_string()),
        (askpass::ENV_ADDR.to_string(), server.addr.to_string()),
        (askpass::ENV_TOKEN.to_string(), server.token.clone()),
    ];
    let before = log_count("sshd-password", &["Failed password"]);
    let s = TermSession::spawn(TermOptions {
        program: "ssh".into(),
        args,
        env,
        cols: 80,
        rows: 24,
        expect_password: None,
        expect_target: None,
        cwd: None,
    })
    .unwrap();
    *victim.lock().unwrap() = Some(Arc::downgrade(&s));
    let t0 = Instant::now();
    let mut out = Vec::new();
    let code = loop {
        match s.read(Duration::from_millis(200)) {
            ReadResult::Data(d) => out.extend(d),
            ReadResult::Exited(c) => break c,
            ReadResult::Timeout => {}
        }
        assert!(t0.elapsed() < T, "ssh did not end");
    };
    assert_ne!(
        code,
        0,
        "login must fail, output: {}",
        String::from_utf8_lossy(&out)
    );
    let asked = asked.lock().unwrap().clone();
    let failed = log_count("sshd-password", &["Failed password"]) - before;
    eprintln!(
        "questions for the user: {}, failed attempts seen by sshd: {failed}, ssh output: {:?}",
        asked.len(),
        String::from_utf8_lossy(&out)
    );
    assert_eq!(
        failed, 1,
        "server must see exactly one failed attempt (a cancelled dialog must not send anything)"
    );
    assert_eq!(
        asked.len(),
        1,
        "exactly one question reached the user: {asked:?}"
    );
    assert!(
        asked[0].1 && asked[0].2,
        "it is a password request flagged as 'saved password rejected': {asked:?}"
    );
}

#[test]
fn expect_fallback_logs_in_with_the_saved_password() {
    need_servers!();
    let svc = service("tl5", ASKPASS_EXE);
    svc.call("set_settings", json!({"auto_password": "expect"}))
        .unwrap();
    let sid = add_server(&svc, "sshd-password", PASS);
    let session = connect(&svc, &sid, |_| None);
    let (mut t, info) = Term::open(&svc, &session);
    assert_eq!(info["mode"], "expect");
    let at = t.expect(READY, 0, T);
    // the fallback typed the password (visible only as a successful login, ssh does not echo it)
    assert!(!t.text().contains(PASS));
    // after login the user prints a password-looking prompt: nothing may be typed for it
    t.send("printf 'password: '\r");
    let at2 = t.expect("password: ", at, T);
    thread::sleep(Duration::from_millis(1200));
    for _ in 0..10 {
        t.pump(Duration::from_millis(50));
    }
    let tail = String::from_utf8_lossy(&t.out[at2..]).into_owned();
    assert!(
        !tail.contains(PASS),
        "the saved password was typed into the shell: {tail:?}"
    );
}

#[test]
fn resize_is_visible_to_the_remote_side() {
    need_servers!();
    let svc = service("tl6", ASKPASS_EXE);
    let mut t = login(&svc, "sshd-password", PASS);
    svc.call(
        "term_resize",
        json!({"term_id": t.id, "cols": 132, "rows": 43}),
    )
    .unwrap();
    thread::sleep(Duration::from_millis(300));
    let at = t.out.len();
    t.send("stty size\r");
    t.expect("43 132", at, T);
}

#[test]
fn remote_exit_code_is_reported() {
    need_servers!();
    let svc = service("tl7", ASKPASS_EXE);
    let mut t = login(&svc, "sshd-password", PASS);
    t.send("exit 3\r");
    assert_eq!(t.wait_exit(T), 3);
}

#[test]
fn closing_the_terminal_kills_ssh() {
    need_servers!();
    let svc = service("tl8", ASKPASS_EXE);
    let sid = add_server(&svc, "sshd-password", PASS);
    let session = connect(&svc, &sid, |_| None);
    let (mut t, _) = Term::open(&svc, &session);
    t.expect(READY, 0, T);
    let pid = svc_pid(&svc, &t.id);
    assert!(PathBuf::from(format!("/proc/{pid}")).exists());
    svc.call("term_close", json!({"term_id": t.id})).unwrap();
    for _ in 0..50 {
        if !PathBuf::from(format!("/proc/{pid}")).exists() {
            return;
        }
        thread::sleep(Duration::from_millis(100));
    }
    panic!("ssh process {pid} is still running after term_close");
}

/// A page that is loaded again: the terminal runs on, its last output is given again, the reader before it is over.
#[test]
fn a_new_page_takes_the_terminal_over_and_close_all_ends_everything() {
    need_servers!();
    let svc = builtin_service("tr1");
    let sid = add_server(&svc, "sshd-password", PASS);
    let session = connect(&svc, &sid, |_| None);
    let (mut t, _) = Term::open(&svc, &session);
    t.expect(READY, 0, T);
    let at = t.out.len();
    t.send("echo before-$((20+1))\r");
    t.expect("before-21", at, T);
    svc.call("page_state_set", json!({"state": {"tabs": 1}}))
        .unwrap();

    let state = svc.call("page_state_get", json!({})).unwrap();
    assert_eq!(state["state"]["tabs"], 1);
    assert_eq!(state["sessions"], json!([session]));
    assert_eq!(state["terms"], json!([{"id": t.id, "session": session}]));

    let attached = svc.call("term_attach", json!({"term_id": t.id})).unwrap();
    let old = Base64::decode_vec(attached["data"].as_str().unwrap()).unwrap();
    assert!(String::from_utf8_lossy(&old).contains("before-21"));
    let reader = attached["reader"].as_u64().unwrap();
    assert!(reader > 0);
    // the page before this one gets nothing more
    assert!(svc.term_read_raw(&t.id, Duration::from_millis(50)).is_err());
    t.send("echo after-$((20+2))\r");
    let mut out = Vec::new();
    let t0 = Instant::now();
    while !String::from_utf8_lossy(&out).contains("after-22") {
        assert!(t0.elapsed() < T, "nothing for the new reader");
        if let ReadResult::Data(d) = svc
            .term_read_as(&t.id, reader, Duration::from_millis(100))
            .unwrap()
        {
            out.extend(d);
        }
    }

    svc.call("close_all", json!({})).unwrap();
    let state = svc.call("page_state_get", json!({})).unwrap();
    assert_eq!(state, json!({"state": null, "sessions": [], "terms": []}));
}

fn svc_pid(svc: &Service, term_id: &str) -> u32 {
    svc.term_pid(term_id).expect("pid")
}

fn rss_kib() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find(|l| l.starts_with("VmRSS:"))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

#[test]
fn fifty_megabytes_of_output_neither_hang_nor_balloon_memory() {
    need_servers!();
    let svc = service("tl9", ASKPASS_EXE);
    let mut t = login(&svc, "sshd-password", PASS);
    let rss0 = rss_kib();
    let at = t.out.len();
    t.send("head -c 50M /dev/urandom | base64; echo DONE-$((7*6))\r");
    // consume without storing everything: only a sliding tail is kept
    let t0 = Instant::now();
    let mut total = 0usize;
    let mut tail: Vec<u8> = Vec::new();
    let mut peak = rss0;
    t.out.drain(..at);
    loop {
        match svc
            .term_read_raw(&t.id, Duration::from_millis(200))
            .unwrap()
        {
            ReadResult::Data(d) => {
                total += d.len();
                tail.extend_from_slice(&d);
                if tail.len() > 4096 {
                    tail.drain(..tail.len() - 4096);
                }
            }
            ReadResult::Exited(c) => panic!("terminal exited ({c})"),
            ReadResult::Timeout => {}
        }
        peak = peak.max(rss_kib());
        if String::from_utf8_lossy(&tail).contains("DONE-42") {
            break;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(180),
            "stalled after {total} bytes"
        );
    }
    assert!(total > 66_000_000, "got only {total} bytes");
    let growth_mib = (peak.saturating_sub(rss0)) / 1024;
    assert!(growth_mib < 150, "memory grew by {growth_mib} MiB");
    eprintln!(
        "50 MB output: {total} bytes in {:?}, RSS growth {growth_mib} MiB",
        t0.elapsed()
    );
}

#[test]
fn terminal_works_on_a_server_without_sftp() {
    need_servers!();
    let svc = service("tl11", ASKPASS_EXE);
    let mut t = login(&svc, "sshd-nosftp", PASS);
    let at = t.out.len();
    t.send("echo no-sftp-shell-$((20+22))\r");
    t.expect("no-sftp-shell-42", at, T);
}

#[test]
fn utf8_output_arrives_byte_exact_even_when_chunks_split_characters() {
    need_servers!();
    let svc = service("tl10", ASKPASS_EXE);
    let mut t = login(&svc, "sshd-password", PASS);
    let at = t.out.len();
    t.send("yes 'ёжик-✓-🙂' | head -n 100000; echo END-$((6*7))\r");
    t.expect("END-42", at, Duration::from_secs(60));
    let bytes = &t.out[at..];
    let text =
        String::from_utf8(bytes.to_vec()).expect("the byte stream must be valid UTF-8 as a whole");
    assert_eq!(text.matches("ёжик-✓-🙂").count(), 100_000);
    assert!(!text.contains('\u{FFFD}'));
}

/// "Duplicate terminal": the shell of a terminal is found on the server (no command is run for that) and its
/// folder, foreground program and virtualenv are reported, so that a copy can reproduce them.
#[test]
fn terminal_context_reports_folder_foreground_program_and_virtualenv() {
    need_servers!();
    let svc = service("tl-ctx", ASKPASS_EXE);
    let mut t = login(&svc, "sshd-password", PASS);
    let ctx = |t: &Term| svc.call("term_context", json!({"term_id": t.id})).unwrap();

    // idle prompt in /tmp: a folder, no foreground program
    t.send("cd /tmp\r");
    let at = t.expect("/tmp[00m$ ", 0, T);
    let c = ctx(&t);
    assert_eq!(c["found"], true, "{c}");
    assert_eq!(c["cwd"], "/tmp");
    assert!(c["fg"].is_null(), "{c}");

    // a virtualenv (exported variable) and a long running program in the foreground
    t.send("export VIRTUAL_ENV=/opt/venv-test; cd /var/log; tail -f /etc/hostname\r");
    let at = t.expect("\n", at + 40, T);
    thread::sleep(Duration::from_millis(600));
    let c = ctx(&t);
    assert_eq!(c["found"], true, "{c}");
    assert_eq!(c["cwd"], "/var/log", "{c}");
    assert_eq!(c["fg"], json!(["tail", "-f", "/etc/hostname"]), "{c}");
    assert_eq!(c["env"]["VIRTUAL_ENV"], "/opt/venv-test", "{c}");
    assert!(c["shell"].as_str().unwrap().contains("bash"), "{c}");

    // a second terminal of the same server is a different shell: contexts do not mix
    let (mut t2, _) = Term::open(&svc, &svc_session_of(&svc, &t));
    t2.expect(READY, 0, T);
    t2.send("cd /usr\r");
    t2.expect("/usr[00m$ ", 0, T);
    let c2 = ctx(&t2);
    assert_eq!(c2["cwd"], "/usr", "{c2}");
    assert!(c2["fg"].is_null());
    assert_eq!(ctx(&t)["cwd"], "/var/log");

    // Ctrl+C returns the first one to the prompt
    t.send("\x03");
    t.expect(READY, at, T);
    thread::sleep(Duration::from_millis(300));
    assert!(ctx(&t)["fg"].is_null());
}

fn svc_session_of(svc: &Service, t: &Term) -> String {
    svc.term_session_id(&t.id).expect("session of terminal")
}

/// `su - otheruser` as root (no password prompt): the copy has to know about the nested shell, the command that
/// started it, and the folder / program inside it.
#[test]
fn terminal_context_sees_a_nested_shell_started_with_su() {
    need_servers!();
    let svc = service("tl-su", ASKPASS_EXE);
    let sid = svc
        .call(
            "save_server",
            json!({"name": "root", "host": "sshd-password", "port": 22, "username": "root", "password": "rootpass"}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let session = connect(&svc, &sid, |_| None);
    let (mut t, _) = Term::open(&svc, &session);
    t.expect("# ", 0, T);
    let ctx = |t: &Term| svc.call("term_context", json!({"term_id": t.id})).unwrap();

    // plain root shell first
    let c = ctx(&t);
    assert_eq!(c["found"], true, "{c}");
    assert_eq!(c["root"], true, "{c}");
    assert!(c["nested"].is_null(), "{c}");

    // su - otheruser, then a folder in the nested shell
    t.send("su - otheruser\r");
    let at = t.expect("otheruser@", 0, T);
    t.send("cd /tmp\r");
    t.expect("/tmp", at, T);
    thread::sleep(Duration::from_millis(500));
    let c = ctx(&t);
    assert_eq!(
        c["nested"]["launcher"],
        json!(["su", "-", "otheruser"]),
        "{c}"
    );
    // reading another user's cwd needs CAP_SYS_PTRACE, which docker drops even for root: unknown here, "/tmp" on a real host
    assert!(c["cwd"].is_null() || c["cwd"] == "/tmp", "{c}");
    assert!(c["fg"].is_null(), "{c}");
    assert_eq!(c["root"], true);

    // a program in the nested shell
    t.send("sleep 300\r");
    thread::sleep(Duration::from_millis(600));
    let c = ctx(&t);
    assert_eq!(
        c["nested"]["launcher"],
        json!(["su", "-", "otheruser"]),
        "{c}"
    );
    assert_eq!(c["fg"], json!(["sleep", "300"]), "{c}");
    t.send("\x03exit\r");
    thread::sleep(Duration::from_millis(500));
    let c = ctx(&t);
    assert!(c["nested"].is_null(), "back in the root shell: {c}");
}

/// A server saved with a private key (and optionally its passphrase), like the server form does.
fn add_key_server(svc: &Service, key: &str, passphrase: Option<&str>, password: &str) -> String {
    let mut p = json!({
        "name": "key", "host": "sshd-key", "port": 22, "username": USER,
        "password": password, "key_path": format!("/testkeys/{key}"),
    });
    if let Some(pp) = passphrase {
        p["key_passphrase"] = json!(pp);
    }
    svc.call("save_server", p).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn key_login_in_the_terminal_needs_neither_password_nor_questions() {
    need_servers!();
    let svc = service("tl-key1", ASKPASS_EXE);
    let sid = add_key_server(&svc, "id_ed25519", None, "");
    let before = log_count("sshd-key", &["Accepted publickey"]);
    let before_pw = log_count("sshd-key", &["Accepted password"]);
    let session = connect(&svc, &sid, |p| panic!("unexpected question: {p}"));
    let (mut t, info) = Term::open(&svc, &session);
    assert_eq!(info["mode"], "askpass", "{info}");
    let at = t.expect(READY, 0, T);
    t.send("echo key-login-$((20+22))\r");
    t.expect("key-login-42", at, T);
    // both the SFTP login and the terminal's own ssh used the key
    assert_eq!(log_count("sshd-key", &["Accepted publickey"]) - before, 2);
    assert_eq!(log_count("sshd-key", &["Accepted password"]), before_pw);
    // no password and no key path ever appears on the command line of ssh
    let cmd = ssh_cmdline(svc.term_pid(&t.id).unwrap());
    assert!(
        cmd.contains("-i /testkeys/id_ed25519") && cmd.contains("IdentitiesOnly=yes"),
        "{cmd}"
    );
    assert!(!cmd.contains(PASS), "{cmd}");
}

#[test]
fn a_key_kept_in_the_vault_works_in_the_terminal_is_encrypted_and_leaves_no_file_behind() {
    need_servers!();
    let svc = service("tl-key-vault", ASKPASS_EXE);
    let text = std::fs::read_to_string("/testkeys/id_ed25519").unwrap();
    // the server form pastes the text with Windows line ends: it is normalised when it is saved
    let pasted = text.replace('\n', "\r\n");
    let sid = svc
        .call(
            "save_server",
            json!({"name": "vk", "host": "sshd-key", "port": 22, "username": USER,
                   "password": "", "key_data": pasted}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    // the UI never gets the key back, only the fact that there is one; no path is involved
    let list = svc.call("list_servers", json!({})).unwrap();
    let s = &list.as_array().unwrap()[0];
    assert_eq!(s["has_key_data"], json!(true), "{s}");
    assert!(s["key_path"].is_null(), "{s}");
    assert!(
        !s.to_string().contains("PRIVATE KEY"),
        "the key leaked: {s}"
    );
    // the vault file holds it only encrypted
    let prefix = format!("d256shell-it-tl-key-vault-{}-", std::process::id());
    let root = std::fs::read_dir(std::env::temp_dir())
        .unwrap()
        .flatten()
        .find(|e| e.file_name().to_string_lossy().starts_with(&prefix))
        .expect("the data folder of this test")
        .path();
    let vault = std::fs::read(root.join("vault.bin")).unwrap();
    assert!(
        !String::from_utf8_lossy(&vault).contains("OPENSSH PRIVATE KEY")
            && !String::from_utf8_lossy(&vault).contains("b3BlbnNzaC1rZXk"),
        "the key is in the vault in plain text"
    );
    // login: SFTP and the terminal use the key, no password
    let before = log_count("sshd-key", &["Accepted publickey"]);
    let session = connect(&svc, &sid, |p| panic!("unexpected question: {p}"));
    let (mut t, _) = Term::open(&svc, &session);
    let at = t.expect(READY, 0, T);
    t.send("echo vault-key-$((20+22))\r");
    t.expect("vault-key-42", at, T);
    assert_eq!(log_count("sshd-key", &["Accepted publickey"]) - before, 2);
    // ssh got a private file (mode 600) that is in the staging folder of the program, and it is gone when the terminal closes
    let cmd = ssh_cmdline(svc.term_pid(&t.id).unwrap());
    let file = cmd
        .split(" -i ")
        .nth(1)
        .and_then(|r| r.split(' ').next())
        .unwrap_or_default()
        .to_string();
    assert!(
        file.starts_with(&format!("{}/staging/keys-", root.display())),
        "in the staging folder of the program, not in the system temp: {file}"
    );
    assert!(std::path::Path::new(&file).is_file(), "{file}");
    svc.call("term_close", json!({"term_id": t.id})).unwrap();
    assert!(
        !std::path::Path::new(&file).exists(),
        "{file} is still there"
    );
    // a pasted text that is not a private key is refused when saving
    let e = svc
        .call(
            "save_server",
            json!({"name": "bad", "host": "h", "port": 22, "username": "u", "key_data": "hello"}),
        )
        .unwrap_err();
    assert_eq!(e.code, "key_error", "{e:?}");
}

#[test]
fn encrypted_key_in_the_terminal_uses_the_saved_passphrase_once_otherwise_asks() {
    need_servers!();
    // saved passphrase: the user is not bothered (SFTP and terminal)
    let svc = service("tl-key2", ASKPASS_EXE);
    let sid = add_key_server(&svc, "id_enc", Some("keypass"), "");
    let session = connect(&svc, &sid, |p| panic!("unexpected question: {p}"));
    let (mut t, _) = Term::open(&svc, &session);
    t.expect(READY, 0, T);

    // not saved: the passphrase prompt of ssh goes to the user as a masked question
    let svc = service("tl-key3", ASKPASS_EXE);
    let sid = add_key_server(&svc, "id_enc", None, "");
    let session = connect(&svc, &sid, |_| Some("keypass".into())); // SFTP asks once
    let (mut t, _) = Term::open(&svc, &session);
    let t0 = Instant::now();
    let prompt = loop {
        let ps = svc.call("poll_prompts", json!({"attempt": t.id})).unwrap();
        if let Some(p) = ps.as_array().and_then(|a| a.first()) {
            break p.clone();
        }
        t.pump(Duration::from_millis(50));
        assert!(
            t0.elapsed() < T,
            "no passphrase prompt. Output:\n{}",
            t.text()
        );
    };
    assert!(
        prompt["text"]
            .as_str()
            .unwrap()
            .to_lowercase()
            .contains("passphrase"),
        "{prompt}"
    );
    assert_eq!(prompt["is_password"], true, "masked input");
    svc.call(
        "answer_prompt",
        json!({"id": prompt["id"], "value": "keypass"}),
    )
    .unwrap();
    t.expect(READY, 0, T);
}

#[test]
fn rejected_key_in_the_terminal_falls_back_to_the_saved_password() {
    need_servers!();
    let svc = service("tl-key4", ASKPASS_EXE);
    let sid = add_key_server(&svc, "id_other", None, PASS);
    let before = log_count("sshd-key", &["Accepted password"]);
    let session = connect(&svc, &sid, |p| panic!("unexpected question: {p}"));
    let (mut t, _) = Term::open(&svc, &session);
    t.expect(READY, 0, T);
    assert_eq!(
        log_count("sshd-key", &["Accepted password"]) - before,
        2,
        "SFTP and terminal both used the password after the key was refused"
    );
}

#[test]
fn unusable_key_path_is_explained_before_ssh_is_started() {
    need_servers!();
    let svc = service("tl-key5", ASKPASS_EXE);
    // the SFTP login would already fail: open the terminal of a session whose key file vanished afterwards
    let dir = tmp("tl-key5-keys");
    std::fs::create_dir_all(&dir).unwrap();
    let k = dir.join("id");
    std::fs::copy("/testkeys/id_ed25519", &k).unwrap();
    let sid = svc
        .call(
            "save_server",
            json!({"name": "k", "host": "sshd-key", "port": 22, "username": USER, "password": "", "key_path": k.to_string_lossy()}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let session = connect(&svc, &sid, |_| None);
    std::fs::remove_file(&k).unwrap();
    let e = svc
        .call(
            "term_open",
            json!({"session_id": session, "cols": 80, "rows": 24}),
        )
        .unwrap_err();
    assert_eq!(e.code, "key_error", "{e:?}");
    assert!(e.message.contains("not found"), "{}", e.message);
}

// ------------------------------------------------------------------------------------------------ built-in engine (D1)
// The same scenarios as above with `terminal_engine = builtin`: no ssh process, the shell is a channel of the connection that
// the session already has (so the login, host key and 2FA questions are the ones of `connect`).

fn builtin_service(name: &str) -> Arc<Service> {
    let svc = service(name, ASKPASS_EXE);
    svc.call("set_settings", json!({"terminal_engine": "builtin"}))
        .unwrap();
    svc
}

fn builtin_login(svc: &Arc<Service>, host: &str, pw: &str) -> Term {
    let sid = add_server(svc, host, pw);
    let session = connect(svc, &sid, |_| None);
    let (mut t, info) = Term::open(svc, &session);
    assert_eq!(info["engine"], "builtin", "{info}");
    t.expect(READY, 0, T);
    t
}

#[test]
fn builtin_runs_commands_without_a_process_a_password_or_a_question() {
    need_servers!();
    let svc = builtin_service("tb1");
    let before = log_count("sshd-password", &["Accepted password"]);
    let mut t = builtin_login(&svc, "sshd-password", PASS);
    assert_eq!(svc.term_pid(&t.id), None, "no local process");
    let at = t.out.len();
    t.send("echo marker-$((1000+234))\r");
    t.expect("marker-1234", at, T);
    assert!(!t.text().to_lowercase().contains("password:"));
    // one login for the session and its terminal together (the shell is a channel of the same connection)
    assert_eq!(
        log_count("sshd-password", &["Accepted password"]) - before,
        1
    );
    assert_eq!(
        svc.call("poll_prompts", json!({"attempt": t.id})).unwrap(),
        json!([])
    );
    t.send("exit\r");
    assert_eq!(t.wait_exit(T), 0);
}

#[test]
fn builtin_two_factor_is_asked_once_by_connect() {
    need_servers!();
    let svc = builtin_service("tb2");
    let sid = add_server(&svc, "sshd-2fa", PASS);
    let session = connect(&svc, &sid, |_| Some(totp_now()));
    let (mut t, info) = Term::open(&svc, &session);
    assert_eq!(info["engine"], "builtin");
    // no second code is asked: the terminal rides on the connection that is logged in
    t.expect(READY, 0, T);
    assert_eq!(
        svc.call("poll_prompts", json!({"attempt": t.id})).unwrap(),
        json!([])
    );
}

#[test]
fn builtin_resize_exit_code_and_utf8() {
    need_servers!();
    let svc = builtin_service("tb3");
    let mut t = builtin_login(&svc, "sshd-password", PASS);
    svc.call(
        "term_resize",
        json!({"term_id": t.id, "cols": 132, "rows": 43}),
    )
    .unwrap();
    thread::sleep(Duration::from_millis(300));
    let at = t.out.len();
    t.send("stty size\r");
    let at = t.expect("43 132", at, T);
    t.send("yes 'ёжик-✓-🙂' | head -n 50000; echo END-$((6*7))\r");
    t.expect("END-42", at, Duration::from_secs(60));
    let text = String::from_utf8(t.out[at..].to_vec()).expect("valid UTF-8 as a whole");
    assert_eq!(text.matches("ёжик-✓-🙂").count(), 50_000);
    t.send("exit 3\r");
    assert_eq!(t.wait_exit(T), 3);
}

#[test]
fn builtin_works_without_sftp_and_reports_no_shell_context() {
    need_servers!();
    let svc = builtin_service("tb4");
    let mut t = builtin_login(&svc, "sshd-nosftp", PASS);
    let at = t.out.len();
    t.send("echo no-sftp-shell-$((20+22))\r");
    t.expect("no-sftp-shell-42", at, T);
    let ctx = svc.call("term_context", json!({"term_id": t.id})).unwrap();
    assert_eq!(ctx["found"], false, "{ctx}");
}

#[test]
fn builtin_key_login_needs_no_password_and_no_questions() {
    need_servers!();
    let svc = builtin_service("tb5");
    let sid = add_key_server(&svc, "id_ed25519", None, "");
    let before = log_count("sshd-key", &["Accepted publickey"]);
    let session = connect(&svc, &sid, |p| panic!("unexpected question: {p}"));
    let (mut t, info) = Term::open(&svc, &session);
    assert_eq!(info["engine"], "builtin");
    let at = t.expect(READY, 0, T);
    t.send("echo key-login-$((20+22))\r");
    t.expect("key-login-42", at, T);
    assert_eq!(log_count("sshd-key", &["Accepted publickey"]) - before, 1);
}

#[test]
fn builtin_closing_the_terminal_ends_the_channel_and_a_second_terminal_shares_the_login() {
    need_servers!();
    let svc = builtin_service("tb6");
    let sid = add_server(&svc, "sshd-password", PASS);
    let session = connect(&svc, &sid, |_| None);
    let (mut a, _) = Term::open(&svc, &session);
    a.expect(READY, 0, T);
    let before = log_count("sshd-password", &["Accepted password"]);
    let (mut b, _) = Term::open(&svc, &session);
    b.expect(READY, 0, T);
    assert_eq!(
        log_count("sshd-password", &["Accepted password"]),
        before,
        "no new login"
    );
    svc.call("term_close", json!({"term_id": a.id})).unwrap();
    // the other terminal keeps working
    let at = b.out.len();
    b.send("echo still-here\r");
    b.expect("still-here", at, T);
    // a closed terminal answers with an error, not a hang
    assert!(svc.term_read_raw(&a.id, Duration::from_millis(50)).is_err());
}

#[test]
fn builtin_fifty_megabytes_of_output_do_not_balloon_memory() {
    need_servers!();
    let svc = builtin_service("tb7");
    let mut t = builtin_login(&svc, "sshd-password", PASS);
    let rss0 = rss_kib();
    let at = t.out.len();
    t.send("head -c 50M /dev/urandom | base64; echo DONE-$((7*6))\r");
    let t0 = Instant::now();
    let (mut total, mut peak) = (0usize, rss0);
    let mut tail: Vec<u8> = Vec::new();
    t.out.drain(..at);
    loop {
        match svc
            .term_read_raw(&t.id, Duration::from_millis(200))
            .unwrap()
        {
            ReadResult::Data(d) => {
                total += d.len();
                tail.extend_from_slice(&d);
                if tail.len() > 4096 {
                    tail.drain(..tail.len() - 4096);
                }
            }
            ReadResult::Exited(c) => panic!("terminal exited ({c})"),
            ReadResult::Timeout => {}
        }
        peak = peak.max(rss_kib());
        if String::from_utf8_lossy(&tail).contains("DONE-42") {
            break;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(180),
            "stalled after {total} bytes"
        );
    }
    assert!(total > 66_000_000, "got only {total} bytes");
    assert!(
        peak.saturating_sub(rss0) / 1024 < 150,
        "memory grew too much"
    );
}

#[test]
fn engine_can_be_set_per_server_and_auto_falls_back_to_builtin_without_openssh() {
    need_servers!();
    let svc = service("tb8", ASKPASS_EXE);
    let sid = add_server(&svc, "sshd-password", PASS);
    // a server of its own setting: the built-in client, whatever the general setting says
    svc.call(
        "layer_set",
        json!({"kind": "host", "id": sid, "key": "terminal_engine", "value": "builtin"}),
    )
    .unwrap();
    let session = connect(&svc, &sid, |_| None);
    let (_, info) = Term::open(&svc, &session);
    assert_eq!(info["engine"], "builtin");
    svc.call(
        "layer_reset",
        json!({"kind": "host", "id": sid, "key": "terminal_engine"}),
    )
    .unwrap();
    let (_, info) = Term::open(&svc, &session);
    assert_eq!(info["engine"], "openssh"); // Automatic: OpenSSH is installed here
}

#[test]
fn builtin_duplicate_finds_its_own_shell_among_several_of_one_session() {
    need_servers!();
    let svc = builtin_service("tb-ctx");
    let mut t = builtin_login(&svc, "sshd-password", PASS);
    let ctx = |t: &Term| svc.call("term_context", json!({"term_id": t.id})).unwrap();

    t.send("cd /tmp\r");
    t.expect("/tmp\x1b[00m$ ", 0, T);
    let c = ctx(&t);
    assert_eq!(c["found"], true, "{c}");
    assert_eq!(c["cwd"], "/tmp");
    assert!(c["fg"].is_null(), "{c}");

    // a program in the foreground and a virtualenv
    let at = t.out.len();
    t.send("export VIRTUAL_ENV=/opt/venv-test; cd /var/log; tail -f /etc/hostname\r");
    t.expect("\n", at + 40, T);
    thread::sleep(Duration::from_millis(600));
    let c = ctx(&t);
    assert_eq!(c["cwd"], "/var/log", "{c}");
    assert_eq!(c["fg"], json!(["tail", "-f", "/etc/hostname"]), "{c}");
    assert_eq!(c["env"]["VIRTUAL_ENV"], "/opt/venv-test", "{c}");

    // two more built-in terminals of the SAME session: every one finds exactly its own shell
    let session = svc_session_of(&svc, &t);
    let (mut t2, _) = Term::open(&svc, &session);
    t2.expect(READY, 0, T);
    let (mut t3, _) = Term::open(&svc, &session);
    t3.expect(READY, 0, T);
    t2.send("cd /usr\r");
    t2.expect("/usr\x1b[00m$ ", 0, T);
    t3.send("cd /etc\r");
    t3.expect("/etc\x1b[00m$ ", 0, T);
    assert_eq!(ctx(&t2)["cwd"], "/usr");
    assert_eq!(ctx(&t3)["cwd"], "/etc");
    assert!(ctx(&t2)["fg"].is_null() && ctx(&t3)["fg"].is_null());
    assert_eq!(ctx(&t)["cwd"], "/var/log");
}

#[test]
fn builtin_duplicate_without_accepted_variable_gives_the_output_only_and_no_error() {
    need_servers!();
    let svc = builtin_service("tb-noenv");
    let mut t = builtin_login(&svc, "sshd-noenv", PASS);
    // the terminal itself works
    let at = t.out.len();
    t.send("echo works-$((20+22)); echo \"[${LC_D256_TERM:-unset}]\"\r");
    t.expect("[unset]", at, T);
    // but there is no way to find its shell: no context, no error
    let c = svc.call("term_context", json!({"term_id": t.id})).unwrap();
    assert_eq!(c["found"], false, "{c}");
    assert!(c["reason"].as_str().is_some_and(|r| !r.is_empty()));
}

// ------------------------------------------------------------------------------------------------ SFTP and monitor through OpenSSH (D2)

fn osh_service(name: &str, patch: Value) -> Arc<Service> {
    let svc = service(name, ASKPASS_EXE);
    svc.call("set_settings", patch).unwrap();
    svc
}

fn connect_info(svc: &Arc<Service>, sid: &str) -> (String, Value) {
    let r = connect_full(svc, sid, |_| None);
    let session = r["session_id"].as_str().unwrap().to_string();
    let info = svc
        .call(
            "list_dir",
            json!({"session_id": session, "path": r["home"]}),
        )
        .unwrap();
    (session, info)
}

fn ssh_sftp_pids() -> usize {
    std::process::Command::new("pgrep")
        .args(["-f", "-c", "ssh .*-s .*sftp"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok())
        .unwrap_or(0)
}

#[test]
fn openssh_sftp_lists_files_with_a_saved_password_and_no_question() {
    need_servers!();
    let svc = osh_service("to1", json!({"sftp_engine": "openssh"}));
    let sid = add_server(&svc, "sshd-password", PASS);
    let r = connect_full(&svc, &sid, |p| panic!("unexpected question: {p}"));
    let session = r["session_id"].as_str().unwrap().to_string();
    let home = r["home"].as_str().unwrap().to_string();
    let name = format!("d2-dir-{}", std::process::id());
    let made = svc
        .call(
            "fs",
            json!({"session_id": session, "op": "mkdir", "parent": home, "name": name}),
        )
        .unwrap();
    let path = made["path"].as_str().unwrap().to_string();
    let listed = svc
        .call("list_dir", json!({"session_id": session, "path": home}))
        .unwrap()
        .to_string();
    assert!(listed.contains(&name), "{listed}");
    svc.call(
        "fs",
        json!({"session_id": session, "op": "delete", "paths": [path]}),
    )
    .unwrap();
    svc.call("disconnect", json!({"session_id": session}))
        .unwrap();
}

#[test]
fn openssh_sftp_connect_reports_the_engine_and_the_process_dies_with_the_session() {
    need_servers!();
    let svc = osh_service("to2", json!({"sftp_engine": "openssh"}));
    let sid = add_server(&svc, "sshd-password", PASS);
    let before = ssh_sftp_pids();
    let r = connect_full(&svc, &sid, |_| None);
    assert_eq!(r["sftp_engine"], "openssh", "{r}");
    assert_eq!(r["monitor_engine"], "builtin", "{r}");
    let session = r["session_id"].as_str().unwrap().to_string();
    assert_eq!(ssh_sftp_pids(), before + 1, "one ssh -s sftp process");
    svc.call("disconnect", json!({"session_id": session}))
        .unwrap();
    let t = Instant::now();
    while ssh_sftp_pids() > before && t.elapsed() < Duration::from_secs(10) {
        thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        ssh_sftp_pids(),
        before,
        "the process ended with the session"
    );
}

#[test]
fn openssh_sftp_key_login_uses_the_key_and_asks_nothing() {
    need_servers!();
    let svc = osh_service("to3", json!({"sftp_engine": "openssh"}));
    let sid = add_key_server(&svc, "id_ed25519", None, "");
    let before = log_count("sshd-key", &["Accepted publickey"]);
    let (session, r) = connect_info(&svc, &sid);
    assert!(!r.to_string().is_empty());
    // the built-in login of the connect and the ssh process of the files: two key logins, no password
    assert_eq!(log_count("sshd-key", &["Accepted publickey"]) - before, 2);
    svc.call("disconnect", json!({"session_id": session}))
        .unwrap();
}

#[test]
fn openssh_sftp_on_a_server_without_sftp_is_an_error_and_the_terminal_still_works() {
    need_servers!();
    let svc = osh_service(
        "to4",
        json!({"sftp_engine": "openssh", "terminal_engine": "builtin"}),
    );
    let sid = add_server(&svc, "sshd-nosftp", PASS);
    let session = connect(&svc, &sid, |_| None);
    assert!(svc
        .call("list_dir", json!({"session_id": session, "path": "/"}))
        .is_err());
    let (mut t, _) = Term::open(&svc, &session);
    t.expect(READY, 0, T);
}

#[test]
fn openssh_monitor_uses_one_long_lived_process_and_never_asks() {
    need_servers!();
    let svc = osh_service(
        "to5",
        json!({"monitor_engine": "openssh", "terminal_engine": "builtin"}),
    );
    let sid = add_server(&svc, "sshd-password", PASS);
    let session = connect(&svc, &sid, |_| None);
    let before = log_count("sshd-password", &["Accepted password"]);
    let first = svc
        .call(
            "monitor_sample",
            json!({"session_id": session, "info": true}),
        )
        .unwrap();
    assert!(
        first.get("mem").is_some() || first.get("load").is_some(),
        "{first}"
    );
    let after_first = log_count("sshd-password", &["Accepted password"]);
    assert_eq!(after_first - before, 1, "the monitor logs in once");
    for _ in 0..4 {
        svc.call("monitor_sample", json!({"session_id": session}))
            .unwrap();
    }
    assert_eq!(
        log_count("sshd-password", &["Accepted password"]),
        after_first,
        "later samples reuse the process"
    );
    let _ = ssh_sftp_pids();
    svc.call("disconnect", json!({"session_id": session}))
        .unwrap();
}

#[test]
fn openssh_monitor_on_a_two_factor_host_fails_without_asking() {
    need_servers!();
    let svc = osh_service(
        "to6",
        json!({"monitor_engine": "openssh", "terminal_engine": "builtin"}),
    );
    let sid = add_server(&svc, "sshd-2fa", PASS);
    let session = connect(&svc, &sid, |_| Some(totp_now()));
    let e = svc
        .call("monitor_sample", json!({"session_id": session}))
        .unwrap_err();
    assert_eq!(e.code, "monitor_unavailable", "{e:?}");
    assert_eq!(
        svc.call("poll_prompts", json!({"attempt": session}))
            .unwrap(),
        json!([])
    );
}

#[test]
fn a_server_can_choose_its_own_engine_for_each_component() {
    need_servers!();
    let svc = osh_service("to7", json!({}));
    let sid = add_server(&svc, "sshd-password", PASS);
    svc.call(
        "layer_set",
        json!({"kind": "host", "id": sid, "key": "sftp_engine", "value": "openssh"}),
    )
    .unwrap();
    svc.call(
        "layer_set",
        json!({"kind": "host", "id": sid, "key": "monitor_engine", "value": "openssh"}),
    )
    .unwrap();
    let r = connect_full(&svc, &sid, |_| None);
    assert_eq!(r["sftp_engine"], "openssh", "{r}");
    assert_eq!(r["monitor_engine"], "openssh", "{r}");
    // another server keeps the global default
    let other = add_server(&svc, "sshd-nosftp", PASS);
    let r2 = connect_full(&svc, &other, |_| None);
    assert_eq!(r2["sftp_engine"], "builtin", "{r2}");
}

// ------------------------------------------------------------------------------------------------ stage D3: no built-in login, transfers, shared login

fn svc_known_hosts(svc: &Service) -> PathBuf {
    svc.dirs().known_hosts()
}

fn svc_data_dir(svc: &Service) -> PathBuf {
    svc.dirs().root().to_path_buf()
}

fn all_openssh(name: &str) -> Arc<Service> {
    osh_service(
        name,
        json!({"sftp_engine": "openssh", "monitor_engine": "openssh", "terminal_engine": "openssh"}),
    )
}

#[test]
fn when_everything_runs_through_openssh_the_built_in_client_never_logs_in() {
    need_servers!();
    let svc = all_openssh("td1");
    let sid = add_server(&svc, "sshd-password", PASS);
    let before = log_count("sshd-password", &["Accepted password"]);
    let r = connect_full(&svc, &sid, |p| panic!("unexpected question: {p}"));
    let session = r["session_id"].as_str().unwrap().to_string();
    // one login (the ssh process of the files): the host key was checked by the built-in client WITHOUT logging in
    assert_eq!(
        log_count("sshd-password", &["Accepted password"]) - before,
        1
    );
    let (mut t, info) = Term::open(&svc, &session);
    assert_eq!(info["engine"], "openssh");
    t.expect(READY, 0, T);
    svc.call("monitor_sample", json!({"session_id": session}))
        .unwrap();
    // three ssh processes, three logins, nothing else
    assert_eq!(
        log_count("sshd-password", &["Accepted password"]) - before,
        3
    );
    // a session without a built-in connection says so instead of opening a shell of it
    svc.call("set_settings", json!({"terminal_engine": "builtin"}))
        .unwrap();
    let e = svc
        .call(
            "term_open",
            json!({"session_id": session, "cols": 80, "rows": 24}),
        )
        .map(|_| ())
        .unwrap_err();
    assert!(e.message.contains("built-in connection"), "{e:?}");
}

#[test]
fn an_unknown_host_key_is_asked_once_by_the_built_in_client_and_ssh_trusts_it() {
    need_servers!();
    let svc = all_openssh("td2");
    let sid = add_server(&svc, "sshd-password", PASS);
    // `connect` answers host key questions itself: count them through the known_hosts file instead
    let kh = svc_known_hosts(&svc);
    assert!(!kh.exists() || std::fs::read_to_string(&kh).unwrap().is_empty());
    let session = connect(&svc, &sid, |_| None);
    let text = std::fs::read_to_string(&kh).unwrap();
    assert_eq!(
        text.lines().filter(|l| !l.trim().is_empty()).count(),
        1,
        "{text}"
    );
    // the second session: no question, same file
    let session2 = connect(&svc, &sid, |p| panic!("unexpected question: {p}"));
    assert_ne!(session, session2);
    assert_eq!(
        std::fs::read_to_string(&kh)
            .unwrap()
            .lines()
            .filter(|l| !l.trim().is_empty())
            .count(),
        1
    );
}

#[test]
fn when_the_built_in_client_cannot_check_the_key_ssh_asks_the_same_question() {
    need_servers!();
    std::env::set_var("D256_TEST_SKIP_PREFLIGHT", "1");
    let svc = all_openssh("td3");
    let sid = add_server(&svc, "sshd-password", PASS);
    let kh = svc_known_hosts(&svc);
    let asked = std::sync::atomic::AtomicUsize::new(0);
    let attempt = "att-td3".to_string();
    let s2 = svc.clone();
    let (id, at) = (sid.clone(), attempt.clone());
    let h = thread::spawn(move || s2.call("connect", json!({"server_id": id, "attempt": at})));
    let t = Instant::now();
    while !h.is_finished() {
        assert!(t.elapsed() < Duration::from_secs(30), "connect hangs");
        for p in svc
            .call("poll_prompts", json!({"attempt": attempt}))
            .unwrap()
            .as_array()
            .unwrap()
        {
            assert_eq!(p["kind"], "host_key", "{p}");
            assert_eq!(p["host"], "sshd-password");
            assert!(
                p["fingerprint"].as_str().unwrap().starts_with("SHA256:"),
                "{p}"
            );
            asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            svc.call("answer_prompt", json!({"id": p["id"], "accept": true}))
                .unwrap();
        }
        thread::sleep(Duration::from_millis(50));
    }
    std::env::remove_var("D256_TEST_SKIP_PREFLIGHT");
    let r = h.join().unwrap().unwrap();
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert!(std::fs::read_to_string(&kh)
        .unwrap()
        .contains("sshd-password"));
    // ssh wrote the key into OUR known_hosts: the built-in client now knows the host without asking
    let svc_b = osh_service("td3b", json!({}));
    std::fs::copy(&kh, svc_known_hosts(&svc_b)).unwrap();
    let sid_b = add_server(&svc_b, "sshd-password", PASS);
    let session_b = connect(&svc_b, &sid_b, |p| panic!("unexpected question: {p}"));
    assert!(!session_b.is_empty());
    let _ = r;
}

#[test]
fn declining_the_host_key_of_ssh_ends_the_connection_cleanly() {
    need_servers!();
    std::env::set_var("D256_TEST_SKIP_PREFLIGHT", "1");
    let svc = all_openssh("td4");
    let sid = add_server(&svc, "sshd-password", PASS);
    let attempt = "att-td4".to_string();
    let s2 = svc.clone();
    let (id, at) = (sid.clone(), attempt.clone());
    let h = thread::spawn(move || s2.call("connect", json!({"server_id": id, "attempt": at})));
    let t = Instant::now();
    while !h.is_finished() {
        assert!(t.elapsed() < Duration::from_secs(30), "connect hangs");
        for p in svc
            .call("poll_prompts", json!({"attempt": attempt}))
            .unwrap()
            .as_array()
            .unwrap()
        {
            svc.call("answer_prompt", json!({"id": p["id"], "accept": false}))
                .unwrap();
        }
        thread::sleep(Duration::from_millis(50));
    }
    std::env::remove_var("D256_TEST_SKIP_PREFLIGHT");
    let e = h.join().unwrap().unwrap_err();
    assert!(
        ["auth_cancelled", "host_key_rejected"].contains(&e.code),
        "{e:?}"
    );
    assert!(!std::fs::read_to_string(svc_known_hosts(&svc))
        .unwrap_or_default()
        .contains("sshd-password"));
}

#[test]
fn a_wrong_password_with_everything_on_openssh_is_an_error_not_a_half_open_session() {
    need_servers!();
    let svc = all_openssh("td5");
    let sid = add_server(&svc, "sshd-password", "wrong-password");
    let attempt = "att-td5".to_string();
    let s2 = svc.clone();
    let (id, at) = (sid.clone(), attempt.clone());
    let h = thread::spawn(move || s2.call("connect", json!({"server_id": id, "attempt": at})));
    let t = Instant::now();
    let mut asked = 0;
    while !h.is_finished() {
        assert!(t.elapsed() < Duration::from_secs(30), "connect hangs");
        for p in svc
            .call("poll_prompts", json!({"attempt": attempt}))
            .unwrap()
            .as_array()
            .unwrap()
        {
            if p["kind"] == "host_key" {
                svc.call("answer_prompt", json!({"id": p["id"], "accept": true}))
                    .unwrap();
            } else {
                // the refused saved password is the program's own “wrong password” error, not a question of ssh
                asked += 1;
                svc.call("answer_prompt", json!({"id": p["id"]})).unwrap();
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    let e = h.join().unwrap().unwrap_err();
    assert_eq!(
        asked, 0,
        "no question: the UI shows its wrong-password dialog"
    );
    assert_eq!(e.code, "auth_failed", "{e:?}");
    assert_eq!(
        e.details.as_ref().unwrap()["saved_password_used"],
        true,
        "{e:?}"
    );
}

#[test]
fn transfers_run_over_openssh_with_progress_cancel_and_exact_bytes() {
    need_servers!();
    let svc = osh_service("td6", json!({"sftp_engine": "openssh"}));
    let sid = add_server(&svc, "sshd-password", PASS);
    let r = connect_full(&svc, &sid, |_| None);
    assert_eq!(r["sftp_engine"], "openssh");
    let session = r["session_id"].as_str().unwrap().to_string();
    let home = r["home"].as_str().unwrap().to_string();
    let work = tmp("td6-files");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let big: Vec<u8> = (0..24 * 1024 * 1024u32)
        .map(|i| (i.wrapping_mul(31) >> 3) as u8)
        .collect();
    let src = work.join("d3-big.bin");
    std::fs::write(&src, &big).unwrap();
    let wait = |id: &str, want: &[&str]| -> Value {
        let t = Instant::now();
        loop {
            let list = svc.call("transfer_list", json!({})).unwrap();
            let j = list
                .as_array()
                .unwrap()
                .iter()
                .find(|j| j["id"] == id)
                .cloned()
                .unwrap();
            if want.contains(&j["state"].as_str().unwrap()) {
                return j;
            }
            assert!(
                t.elapsed() < Duration::from_secs(120),
                "transfer hangs: {j}"
            );
            thread::sleep(Duration::from_millis(30));
        }
    };
    // upload with progress
    let up = svc
        .call(
            "transfer_start",
            json!({"session_id": session, "kind": "upload",
            "items": [{"path": src.to_string_lossy(), "action": "replace"}], "dest": home}),
        )
        .unwrap();
    let id = up["id"].as_str().unwrap().to_string();
    let mut saw_progress = false;
    let t = Instant::now();
    loop {
        let j = wait(&id, &["queued", "running", "done", "error"]);
        let done = j["done"].as_u64().unwrap();
        if done > 0 && done < j["total"].as_u64().unwrap() {
            saw_progress = true;
        }
        if j["state"] == "done" || j["state"] == "error" {
            assert_eq!(j["state"], "done", "{j}");
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(120));
        thread::sleep(Duration::from_millis(5));
    }
    assert!(saw_progress, "the progress was visible while the file went");
    // download it back: the same bytes
    let dl_dir = work.join("down");
    std::fs::create_dir_all(&dl_dir).unwrap();
    let remote = format!("{home}/d3-big.bin");
    let dl = svc
        .call(
            "transfer_start",
            json!({"session_id": session, "kind": "download",
            "items": [{"path": remote, "action": "replace"}], "dest": dl_dir.to_string_lossy()}),
        )
        .unwrap();
    wait(dl["id"].as_str().unwrap(), &["done"]);
    assert!(
        std::fs::read(dl_dir.join("d3-big.bin")).unwrap() == big,
        "bytes differ"
    );
    // a cancelled download leaves neither the part file nor a damaged copy
    let dl2_dir = work.join("down2");
    std::fs::create_dir_all(&dl2_dir).unwrap();
    let dl2 = svc
        .call(
            "transfer_start",
            json!({"session_id": session, "kind": "download",
            "items": [{"path": remote, "action": "replace"}], "dest": dl2_dir.to_string_lossy()}),
        )
        .unwrap();
    let id2 = dl2["id"].as_str().unwrap().to_string();
    let _ = wait(&id2, &["running", "done"]);
    svc.call("transfer_cancel", json!({"id": id2})).unwrap();
    let j = wait(&id2, &["cancelled", "done"]);
    if j["state"] == "cancelled" {
        let left: Vec<_> = std::fs::read_dir(&dl2_dir).unwrap().flatten().collect();
        assert!(
            left.is_empty(),
            "nothing is left of a cancelled download: {left:?}"
        );
    }
    svc.call(
        "fs",
        json!({"session_id": session, "op": "delete", "paths": [remote]}),
    )
    .unwrap();
}

#[test]
fn the_ssh_processes_of_a_session_share_one_login_when_asked_to() {
    need_servers!();
    let svc = osh_service(
        "td7",
        json!({"sftp_engine": "openssh", "monitor_engine": "openssh", "ssh_multiplex": true}),
    );
    let sid = add_server(&svc, "sshd-password", PASS);
    let before = log_count("sshd-password", &["Accepted password"]);
    let session = connect(&svc, &sid, |_| None);
    // the terminal does NOT share (the shell of a terminal is found by the TCP connection of its own ssh)
    svc.call("monitor_sample", json!({"session_id": session}))
        .unwrap();
    assert_eq!(
        log_count("sshd-password", &["Accepted password"]) - before,
        1,
        "files and monitor ride on one login"
    );
    svc.call("disconnect", json!({"session_id": session}))
        .unwrap();
    // the master goes away by itself a few seconds after the last user
    let t = Instant::now();
    let masters = || {
        std::process::Command::new("pgrep")
            .args(["-f", "-c", "ssh: .*d256cm-.*\\[mux\\]"])
            .output()
            .ok()
            .and_then(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .trim()
                    .parse::<usize>()
                    .ok()
            })
            .unwrap_or(0)
    };
    while masters() > 0 && t.elapsed() < Duration::from_secs(40) {
        thread::sleep(Duration::from_millis(500));
    }
    assert_eq!(masters(), 0, "no master process is left behind");
}

#[test]
fn a_server_that_asked_for_a_code_gets_the_built_in_client_for_files_and_monitor() {
    need_servers!();
    let svc = osh_service("td8", json!({"terminal_engine": "auto"}));
    // Automatic everywhere
    svc.call(
        "set_settings",
        json!({"sftp_engine": "auto", "monitor_engine": "auto", "ssh_multiplex": true}),
    )
    .unwrap();
    let sid = add_server(&svc, "sshd-2fa", PASS);
    let e = svc.call("engines_for", json!({"server_id": sid})).unwrap();
    assert_eq!(e["files"], "openssh", "{e}");
    // the first login learns that it asks for a code (the built-in client is not needed, ssh asks it)
    let session = connect(&svc, &sid, |_| Some(totp_now()));
    svc.call("disconnect", json!({"session_id": session}))
        .unwrap();
    let e = svc.call("engines_for", json!({"server_id": sid})).unwrap();
    assert_eq!(e["files"], "builtin", "{e}");
    assert_eq!(e["monitor"], "builtin", "{e}");
    assert_eq!(e["terminal"], "openssh", "{e}");
    assert!(e["notes"].to_string().contains("code"), "{e}");
    // and the next connect asks for the code ONCE
    let asked = std::sync::atomic::AtomicUsize::new(0);
    let session = connect(&svc, &sid, |_| {
        asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Some(totp_now())
    });
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1);
    svc.call("list_dir", json!({"session_id": session, "path": "/"}))
        .unwrap();
    // a file of hints is separate from the settings of 1.9.x
    let hints = std::fs::read_to_string(svc_data_dir(&svc).join("connection-hints.json")).unwrap();
    assert!(hints.contains(&sid));
}

#[test]
fn the_general_ssh_arguments_reach_every_process_and_bad_ones_are_ignored() {
    need_servers!();
    let svc = all_openssh("td9");
    svc.call(
        "set_settings",
        json!({"ssh_args": "-o Compression=yes -o ServerAliveInterval=7"}),
    )
    .unwrap();
    let sid = add_server(&svc, "sshd-password", PASS);
    let session = connect(&svc, &sid, |_| None);
    let out = std::process::Command::new("sh")
        .args(["-c", "ps -eo args | grep 'ssh .*-s .*sftp' | grep -v grep"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(
        text.contains("Compression=yes") && text.contains("ServerAliveInterval=7"),
        "{text}"
    );
    svc.call("disconnect", json!({"session_id": session}))
        .unwrap();
    // an option the per-server check refuses (-F: another config file) is refused here too, with the reason: not
    // saved, not dropped silently
    let e = svc
        .call(
            "set_settings",
            json!({"ssh_args": "-F /etc/d256-test-config"}),
        )
        .unwrap_err();
    assert_eq!(e.code, "invalid", "{e:?}");
    assert!(
        e.message
            .starts_with("Additional OpenSSH arguments (for all servers): "),
        "{e:?}"
    );
    let chk = svc
        .call("ssh_args_check", json!({"value": "-F /etc/x"}))
        .unwrap();
    assert!(
        chk["error"]
            .as_str()
            .unwrap()
            .contains("Additional OpenSSH arguments"),
        "{chk}"
    );
    assert!(svc
        .call("ssh_args_check", json!({"value": "-o Compression=yes"}))
        .unwrap()["error"]
        .is_null());
    // what was saved before stays
    assert_eq!(
        svc.call("get_settings", json!({})).unwrap()["ssh_args"],
        "-o Compression=yes -o ServerAliveInterval=7"
    );
}

#[test]
fn the_key_file_of_the_sftp_process_is_private_exists_only_while_it_runs_and_orphans_are_cleared() {
    need_servers!();
    use std::os::unix::fs::PermissionsExt;
    let svc = osh_service(
        "td10",
        json!({"sftp_engine": "openssh", "terminal_engine": "builtin"}),
    );
    let text = std::fs::read_to_string("/testkeys/id_ed25519").unwrap();
    let sid = svc
        .call(
            "save_server",
            json!({"name": "vk", "host": "sshd-key", "port": 22, "username": USER,
                   "password": "", "key_data": text}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let staging = svc.dirs().staging();
    // an orphan of an earlier run (crash): cleared when the program starts
    let orphan = staging.join("keys-orphan");
    std::fs::create_dir_all(&orphan).unwrap();
    std::fs::write(orphan.join("key"), "old").unwrap();
    d256shell_core::paths::clear_staging(svc.dirs()).unwrap();
    assert!(
        !orphan.exists(),
        "the orphan is gone after the start-up clean"
    );

    let session = connect(&svc, &sid, |p| panic!("unexpected question: {p}"));
    let dirs: Vec<_> = std::fs::read_dir(&staging)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("keys-"))
        .collect();
    assert_eq!(dirs.len(), 1, "one staged key while the process lives");
    let d = dirs[0].path();
    assert_eq!(
        std::fs::metadata(&d).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        std::fs::metadata(d.join("key"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    // the key is never in the arguments of ssh, only its path
    let ps = std::process::Command::new("sh")
        .args(["-c", "ps -eo args | grep 'ssh .*-s .*sftp' | grep -v grep"])
        .output()
        .unwrap();
    let ps = String::from_utf8_lossy(&ps.stdout).to_string();
    assert!(ps.contains("keys-") && !ps.contains("PRIVATE KEY"), "{ps}");
    svc.call("disconnect", json!({"session_id": session}))
        .unwrap();
    let t = Instant::now();
    while staging.join(d.file_name().unwrap()).exists() && t.elapsed() < Duration::from_secs(10) {
        thread::sleep(Duration::from_millis(100));
    }
    assert!(!d.exists(), "the key file goes away with the session");
}

#[test]
fn an_unsaved_key_passphrase_is_asked_through_the_dialog_when_everything_runs_on_openssh() {
    need_servers!();
    let svc = all_openssh("td11");
    let sid = add_key_server(&svc, "id_enc", None, "");
    let asked = std::sync::Mutex::new(Vec::<String>::new());
    let session = connect(&svc, &sid, |p| {
        asked
            .lock()
            .unwrap()
            .push(p["text"].as_str().unwrap_or("").to_string());
        Some("keypass".into())
    });
    let asked = asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].to_lowercase().contains("passphrase"), "{asked:?}");
    svc.call("disconnect", json!({"session_id": session}))
        .unwrap();
}

#[test]
fn someone_elses_key_is_a_key_rejected_error_when_everything_runs_on_openssh() {
    need_servers!();
    let svc = all_openssh("td12");
    let sid = add_key_server(&svc, "id_other", None, "");
    let s2 = svc.clone();
    let id = sid.clone();
    let h =
        thread::spawn(move || s2.call("connect", json!({"server_id": id, "attempt": "att-td12"})));
    let t = Instant::now();
    while !h.is_finished() {
        assert!(t.elapsed() < Duration::from_secs(30), "connect hangs");
        for p in svc
            .call("poll_prompts", json!({"attempt": "att-td12"}))
            .unwrap()
            .as_array()
            .unwrap()
        {
            if p["kind"] == "host_key" {
                svc.call("answer_prompt", json!({"id": p["id"], "accept": true}))
                    .unwrap();
            } else {
                panic!("unexpected question: {p}");
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    let e = h.join().unwrap().unwrap_err();
    assert_eq!(e.code, "key_rejected", "{e:?}");
}

#[test]
fn automatic_gives_files_and_monitor_to_openssh_only_with_a_shared_login() {
    need_servers!();
    let svc = osh_service(
        "td13",
        json!({"sftp_engine": "auto", "monitor_engine": "auto"}),
    );
    let sid = add_server(&svc, "sshd-password", PASS);
    // “One login” off (the case of Windows, where connection sharing does not exist): the built-in client
    svc.call("set_settings", json!({"ssh_multiplex": false}))
        .unwrap();
    let e = svc.call("engines_for", json!({"server_id": sid})).unwrap();
    assert_eq!(
        (
            e["terminal"].as_str(),
            e["files"].as_str(),
            e["monitor"].as_str()
        ),
        (Some("openssh"), Some("builtin"), Some("builtin")),
        "{e}"
    );
    let r = connect_full(&svc, &sid, |_| None);
    assert_eq!(
        (r["sftp_engine"].as_str(), r["monitor_engine"].as_str()),
        (Some("builtin"), Some("builtin")),
        "{r}"
    );
    // on (Linux, macOS): the system ssh
    svc.call("set_settings", json!({"ssh_multiplex": true}))
        .unwrap();
    let e = svc.call("engines_for", json!({"server_id": sid})).unwrap();
    assert_eq!(
        (e["files"].as_str(), e["monitor"].as_str()),
        (Some("openssh"), Some("openssh")),
        "{e}"
    );
}

#[test]
fn the_system_ssh_takes_over_when_the_built_in_client_cannot_agree_with_the_server() {
    need_servers!();
    std::env::set_var("D256_TEST_FAIL_BUILTIN", "1");
    // Automatic everywhere, no shared login: the built-in client is tried first (and “fails” by the test switch)
    let svc = osh_service(
        "td14",
        json!({"sftp_engine": "auto", "monitor_engine": "auto", "terminal_engine": "auto", "ssh_multiplex": false}),
    );
    let sid = add_server(&svc, "sshd-password", PASS);
    let r = connect_full(&svc, &sid, |p| panic!("unexpected question: {p}"));
    let session = r["session_id"].as_str().unwrap().to_string();
    assert_eq!(
        (r["sftp_engine"].as_str(), r["monitor_engine"].as_str()),
        (Some("openssh"), Some("openssh")),
        "{r}"
    );
    svc.call(
        "list_dir",
        json!({"session_id": session, "path": r["home"]}),
    )
    .unwrap();
    svc.call("monitor_sample", json!({"session_id": session}))
        .unwrap();
    // a terminal the user named built-in needs the connection that failed: no fallback, the first error is reported
    let svc2 = osh_service(
        "td14b",
        json!({"sftp_engine": "auto", "monitor_engine": "auto", "terminal_engine": "builtin"}),
    );
    let sid2 = add_server(&svc2, "sshd-password", PASS);
    let e = svc2
        .call(
            "connect",
            json!({"server_id": sid2, "attempt": "att-td14b"}),
        )
        .unwrap_err();
    assert_eq!(e.code, "protocol", "{e:?}");
    std::env::remove_var("D256_TEST_FAIL_BUILTIN");
}

#[test]
fn the_wait_for_the_context_ends_at_once_when_the_copy_is_closed_or_the_source_terminal_is_gone() {
    need_servers!();
    std::env::set_var("D256_TEST_CONTEXT_NEVER", "1");
    let svc = builtin_service("tb-wait");
    let t = builtin_login(&svc, "sshd-password", PASS);
    // nobody cancels: the lookup waits (here: the whole 10 s of the limit are not needed to see that it does wait)
    let (svc2, id) = (svc.clone(), t.id.clone());
    let start = std::time::Instant::now();
    let h = std::thread::spawn(move || {
        svc2.call("term_context", json!({"term_id": id, "token": "tok-1"}))
    });
    std::thread::sleep(Duration::from_millis(1500));
    assert!(
        !h.is_finished(),
        "the lookup must wait while the shell is not found"
    );
    // the copy was closed: the wait ends promptly and quietly
    svc.call("term_context_cancel", json!({"token": "tok-1"}))
        .unwrap();
    let r = h.join().unwrap().unwrap();
    assert_eq!(r["found"], false, "{r}");
    assert!(
        start.elapsed() < Duration::from_secs(4),
        "ended in {:?}",
        start.elapsed()
    );
    // the source terminal is closed: an error, not a long wait
    let (svc3, id3) = (svc.clone(), t.id.clone());
    let h = std::thread::spawn(move || {
        svc3.call("term_context", json!({"term_id": id3, "token": "tok-2"}))
    });
    std::thread::sleep(Duration::from_millis(500));
    svc.call("term_close", json!({"term_id": t.id})).unwrap();
    let t1 = std::time::Instant::now();
    assert!(h.join().unwrap().is_err());
    assert!(t1.elapsed() < Duration::from_secs(3));
    std::env::remove_var("D256_TEST_CONTEXT_NEVER");
}

// ------------------------------------------------------------------------------------------------ D4: the same scenarios on the built-in engine
// The matrix of terminal scenarios (O = system ssh, B = built-in; a test per cell, the name says which):
//   login with a saved password and a command ........ O askpass_login_runs…   B builtin_runs_commands…
//   two-factor code ................................... O two_factor_code_in_the_terminal…   B builtin_two_factor…
//   resize, exit code, UTF-8 .......................... O resize_/remote_exit_/utf8_…   B builtin_resize_exit_code_and_utf8
//   server without SFTP ............................... O terminal_works_on_a_server_without_sftp   B builtin_works_without_sftp…
//   key from a file ................................... O key_login_in_the_terminal…   B builtin_key_login…
//   key kept in the vault (no file left behind) ....... O a_key_kept_in_the_vault…   B builtin_vault_key…
//   key with a passphrase (saved / asked once) ........ O encrypted_key_in_the_terminal…   B builtin_encrypted_key…
//   key refused, saved password takes over ............ O rejected_key_in_the_terminal…   B builtin_rejected_key…
//   key file that is not usable ....................... O unusable_key_path…   B builtin_unusable_key_path…
//   wrong saved password .............................. O wrong_saved_password…   B builtin_wrong_saved_password…
//   closing the terminal .............................. O closing_the_terminal_kills_ssh   B builtin_closing_the_terminal…
//   50 MB of output ................................... O fifty_megabytes…   B builtin_fifty_megabytes…
//   Duplicate: folder, program, venv .................. O terminal_context_reports…   B builtin_duplicate_finds_its_own_shell…
//   Duplicate after `su -` ............................ O terminal_context_sees_a_nested_shell…   B (not possible: `su -` drops the marker variable)

fn key_server_with(svc: &Service, key: &str, passphrase: Option<&str>, password: &str) -> String {
    add_key_server(svc, key, passphrase, password)
}

#[test]
fn builtin_vault_key_works_and_leaves_no_file_behind() {
    need_servers!();
    let svc = builtin_service("tb-vkey");
    let text = std::fs::read_to_string("/testkeys/id_ed25519").unwrap();
    let sid = svc
        .call(
            "save_server",
            json!({"name": "vk", "host": "sshd-key", "port": 22, "username": USER,
                   "password": "", "key_data": text.replace('\n', "\r\n")}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let session = connect(&svc, &sid, |p| panic!("unexpected question: {p}"));
    let (mut t, info) = Term::open(&svc, &session);
    assert_eq!(info["engine"], "builtin", "{info}");
    t.expect(READY, 0, T);
    let at = t.out.len();
    t.send("echo vault-key-$((20+22))\r");
    t.expect("vault-key-42", at, T);
    let left: Vec<_> = std::fs::read_dir(svc.dirs().staging())
        .map(|d| d.flatten().collect())
        .unwrap_or_default();
    assert!(
        left.is_empty(),
        "the built-in client needs no key file: {left:?}"
    );
}

#[test]
fn builtin_encrypted_key_uses_the_saved_passphrase_or_asks_once() {
    need_servers!();
    let svc = builtin_service("tb-key2");
    let sid = key_server_with(&svc, "id_enc", Some("keypass"), "");
    let session = connect(&svc, &sid, |p| panic!("unexpected question: {p}"));
    let (mut t, _) = Term::open(&svc, &session);
    t.expect(READY, 0, T);
    // not saved: the login asks once (masked), the terminal and the next terminals ask nothing
    let svc = builtin_service("tb-key3");
    let sid = key_server_with(&svc, "id_enc", None, "");
    let asked = Arc::new(Mutex::new(0usize));
    let a2 = asked.clone();
    let session = connect(&svc, &sid, move |p| {
        *a2.lock().unwrap() += 1;
        assert!(
            p["text"]
                .as_str()
                .unwrap()
                .to_lowercase()
                .contains("passphrase"),
            "{p}"
        );
        Some("keypass".into())
    });
    assert_eq!(*asked.lock().unwrap(), 1);
    let (mut t, _) = Term::open(&svc, &session);
    t.expect(READY, 0, T);
    let (mut t2, _) = Term::open(&svc, &session);
    t2.expect(READY, 0, T);
    assert!(svc
        .call("poll_prompts", json!({"attempt": t.id}))
        .unwrap()
        .as_array()
        .unwrap()
        .is_empty());
}

#[test]
fn builtin_rejected_key_falls_back_to_the_saved_password_with_one_login() {
    need_servers!();
    let svc = builtin_service("tb-key4");
    let sid = key_server_with(&svc, "id_other", None, PASS);
    let before = log_count("sshd-key", &["Accepted password"]);
    let session = connect(&svc, &sid, |p| panic!("unexpected question: {p}"));
    let (mut t, _) = Term::open(&svc, &session);
    t.expect(READY, 0, T);
    assert_eq!(
        log_count("sshd-key", &["Accepted password"]) - before,
        1,
        "one login carries the files and the terminal"
    );
}

#[test]
fn builtin_unusable_key_path_is_an_explained_error() {
    need_servers!();
    let svc = builtin_service("tb-key5");
    let sid = svc
        .call(
            "save_server",
            json!({"name": "k", "host": "sshd-key", "port": 22, "username": USER, "password": "",
                   "key_path": "/nonexistent/folder/id"}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    // the host key is accepted like the UI does; no other question may come before the error
    let svc2 = svc.clone();
    let h = thread::spawn(move || {
        svc2.call(
            "connect",
            json!({"server_id": sid, "attempt": "att-b-key5"}),
        )
    });
    let t = Instant::now();
    while !h.is_finished() {
        assert!(t.elapsed() < Duration::from_secs(20), "connect hangs");
        for p in svc
            .call("poll_prompts", json!({"attempt": "att-b-key5"}))
            .unwrap()
            .as_array()
            .unwrap()
        {
            assert_eq!(p["kind"], "host_key", "unexpected question: {p}");
            svc.call("answer_prompt", json!({"id": p["id"], "accept": true}))
                .unwrap();
        }
        thread::sleep(Duration::from_millis(50));
    }
    let e = h.join().unwrap().unwrap_err();
    assert!(
        e.message.to_lowercase().contains("key"),
        "the error must name the key: {e:?}"
    );
}

#[test]
fn builtin_wrong_saved_password_is_one_failed_attempt_and_no_session() {
    need_servers!();
    let svc = builtin_service("tb-wrong");
    let before = log_count("sshd-password", &["Failed password"]);
    let sid = add_server(&svc, "sshd-password", "definitely-wrong");
    let svc2 = svc.clone();
    let h = thread::spawn(move || {
        svc2.call(
            "connect",
            json!({"server_id": sid, "attempt": "att-b-wrong"}),
        )
    });
    let t = Instant::now();
    while !h.is_finished() {
        assert!(t.elapsed() < Duration::from_secs(30), "connect hangs");
        for p in svc
            .call("poll_prompts", json!({"attempt": "att-b-wrong"}))
            .unwrap()
            .as_array()
            .unwrap()
        {
            let id = p["id"].clone();
            if p["kind"] == "host_key" {
                svc.call("answer_prompt", json!({"id": id, "accept": true}))
                    .unwrap();
            } else {
                svc.call("answer_prompt", json!({"id": id})).unwrap(); // the user cancels the question
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    let e = h.join().unwrap().unwrap_err();
    assert_eq!(e.code, "auth_failed", "{e:?}");
    assert_eq!(
        log_count("sshd-password", &["Failed password"]) - before,
        1,
        "the server must see exactly one failed password"
    );
}

/// A large paste while the server echoes it: writing must not stop the reading (they share one channel).
#[test]
fn builtin_large_paste_with_echo_arrives_and_the_terminal_stays_alive() {
    need_servers!();
    let svc = builtin_service("tb-paste");
    let mut t = builtin_login(&svc, "sshd-password", PASS);
    t.send("cat | wc -c\r");
    t.expect("wc -c", 0, T);
    std::thread::sleep(Duration::from_millis(500));
    let line = format!("{}\r", "x".repeat(99));
    t.send(&line.repeat(40_000)); // 4 MB
    t.send("\x04");
    t.expect("4000000", 0, Duration::from_secs(90));
}

/// The connection is cut under the shell: that is not a normal end (code 0).
#[test]
fn builtin_a_lost_connection_is_not_a_normal_exit() {
    need_servers!();
    let svc = builtin_service("tb-lost");
    let mut t = builtin_login(&svc, "sshd-password", PASS);
    // ends the sshd process of this session: no exit status is sent
    t.send("kill -9 $PPID\r");
    assert_eq!(t.wait_exit(T), 255, "{}", t.text());
}

// ---------------------------------------------------------------- the monitor: space on the disks

fn volumes(svc: &Arc<Service>, session: &str) -> Value {
    svc.call("disk_space", json!({"session_id": session}))
        .unwrap()["disks"]
        .clone()
}

/// The file systems of all the cards.
fn parts(v: &Value) -> Vec<Value> {
    let cards = v.as_array().expect("disks");
    cards
        .iter()
        .flat_map(|c| c["parts"].as_array().expect("parts").clone())
        .collect()
}

fn assert_disks(v: &Value) {
    let list = parts(v);
    let root = list.iter().find(|d| d["mount"] == "/").expect("root");
    let n = |k: &str| root[k].as_u64().unwrap_or_else(|| panic!("{k}: {root}"));
    assert!(n("total") > 0 && n("used") <= n("total") && n("free") <= n("total"));
    for d in &list {
        let m = d["mount"].as_str().unwrap();
        assert!(
            !["/proc", "/sys", "/dev"].contains(&m) && !m.starts_with("/proc/"),
            "a service file system: {v}"
        );
    }
}

#[test]
fn the_disks_of_a_server_are_read_over_sftp_without_a_new_login() {
    need_servers!();
    let svc = builtin_service("tb-space");
    let sid = add_server(&svc, "sshd-password", PASS);
    let session = connect(&svc, &sid, |_| None);
    let before = log_count("sshd-password", &["Accepted password"]);
    assert_disks(&volumes(&svc, &session));
    assert_disks(&volumes(&svc, &session));
    assert_eq!(log_count("sshd-password", &["Accepted password"]), before);
}

#[test]
fn the_disks_are_read_through_the_system_ssh_monitor_too() {
    need_servers!();
    let svc = osh_service(
        "to-space",
        json!({"monitor_engine": "openssh", "terminal_engine": "builtin"}),
    );
    let sid = add_server(&svc, "sshd-password", PASS);
    let session = connect(&svc, &sid, |_| None);
    let before = log_count("sshd-password", &["Accepted password"]);
    svc.call("monitor_sample", json!({"session_id": session}))
        .unwrap();
    assert_disks(&volumes(&svc, &session));
    assert_eq!(
        log_count("sshd-password", &["Accepted password"]),
        before + 1,
        "the process of the monitor asks for the disks too"
    );
    svc.call("disconnect", json!({"session_id": session}))
        .unwrap();
}

#[test]
fn a_server_without_statvfs_has_no_disks_and_no_error() {
    need_servers!();
    let svc = builtin_service("tb-nospace");
    let sid = add_server(&svc, "sshd-sftponly", PASS);
    let session = connect(&svc, &sid, |_| None);
    assert_eq!(volumes(&svc, &session), Value::Null);
    // the rest of the monitor works
    svc.call("monitor_sample", json!({"session_id": session}))
        .unwrap();
}

#[test]
fn a_disk_that_hangs_on_the_server_does_not_hang_the_monitor() {
    need_servers!();
    let svc = builtin_service("tb-hung");
    // the user whose sftp never answers for any mount point but "/" (see the test server)
    let sid = svc
        .call(
            "save_server",
            json!({"name": "hung", "host": "sshd-sftponly", "port": 22, "username": "otheruser", "password": "otherpass"}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let session = connect(&svc, &sid, |_| None);
    let asked = std::time::Instant::now();
    let v = volumes(&svc, &session);
    assert!(
        asked.elapsed() < Duration::from_secs(20),
        "{:?}",
        asked.elapsed()
    );
    let list = parts(&v);
    assert!(
        list.iter()
            .any(|d| d["mount"] == "/" && d["total"].is_u64()),
        "{v}"
    );
    assert!(
        list.iter()
            .any(|d| d["mount"] != "/" && d.get("total").is_none()),
        "{v}"
    );
    // the graphs and the files go on, and the silent disk is not asked again
    svc.call("monitor_sample", json!({"session_id": session}))
        .unwrap();
    svc.call("list_dir", json!({"session_id": session, "path": "/"}))
        .unwrap();
    let again = std::time::Instant::now();
    // free space moves between two looks: compare which disks answered
    let answered = |v: &Value| -> Vec<(Value, bool)> {
        parts(v)
            .iter()
            .map(|d| (d["mount"].clone(), d.get("total").is_some()))
            .collect()
    };
    assert_eq!(answered(&volumes(&svc, &session)), answered(&v));
    assert!(
        again.elapsed() < Duration::from_secs(2),
        "{:?}",
        again.elapsed()
    );
}
