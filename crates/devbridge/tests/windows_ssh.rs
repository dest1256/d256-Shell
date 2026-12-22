//! Windows (the `windows-d4` job of GitHub Actions): the real `ssh.exe` of Windows on ConPTY with this package's binary as the
//! askpass helper, the built-in client, files and monitor on BOTH engines, the staged key file and its ACL, `data\OpenSSH`,
//! folders with a space and Cyrillic letters, and no console windows of our own.
//! The server is the OpenSSH Server of the runner itself (127.0.0.1, a throw-away user `d256test`, see scripts/ci/setup-win-sshd.ps1);
//! nothing else is ever contacted. Without the variables below the tests skip themselves.
//!   D256_WIN_SSH_USER, D256_WIN_SSH_PASS, D256_WIN_SSH_KEY (path of a private key that the user accepts)
#![cfg(windows)]
#[path = "../../core/tests/common/mod.rs"]
mod common;
#[path = "harness/mod.rs"]
mod harness;

use harness::*;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use d256shell_core::service::Service;

struct Env {
    user: String,
    pass: String,
    key: String,
}

fn env() -> Option<Env> {
    let g = |n: &str| std::env::var(n).ok().filter(|v| !v.is_empty());
    let e = (|| {
        Some(Env {
            user: g("D256_WIN_SSH_USER")?,
            pass: g("D256_WIN_SSH_PASS")?,
            key: g("D256_WIN_SSH_KEY")?,
        })
    })();
    if e.is_none() {
        eprintln!("SKIPPED: D256_WIN_SSH_USER / _PASS / _KEY are not set");
    }
    e
}

macro_rules! need_env {
    () => {
        match env() {
            Some(e) => e,
            None => return,
        }
    };
}

/// A service whose data folder has a space and Cyrillic letters in its name, and whose askpass helper is a copy of the
/// test binary in such a folder too (what a user who keeps the program in `D:\Мои программы\d256 Shell` gets).
fn svc_in(name: &str, patch: Value) -> Arc<Service> {
    let base = std::env::temp_dir().join(format!("d256 Проекты {name} {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let helper_dir = base.join("программа d256");
    std::fs::create_dir_all(&helper_dir).unwrap();
    let helper = helper_dir.join("d256Shell.exe");
    std::fs::copy(ASKPASS_EXE, &helper).unwrap();
    let dirs = d256shell_core::paths::prepare(base.join("данные d256")).unwrap();
    let svc = Service::with_kdf(
        dirs,
        d256shell_core::vault::KdfParams {
            m_cost_kib: 64,
            t_cost: 1,
            p_cost: 1,
        },
    )
    .with_askpass_exe(helper);
    svc.call("create_vault", json!({"master": "long-enough-pw"}))
        .unwrap();
    // everything is explicit: a test names the engine of every part it checks
    let mut base_patch = json!({"terminal_engine": "openssh", "sftp_engine": "builtin", "monitor_engine": "builtin", "ssh_multiplex": false});
    for (k, v) in patch.as_object().unwrap() {
        base_patch[k] = v.clone();
    }
    svc.call("set_settings", base_patch).unwrap();
    Arc::new(svc)
}

fn password_server(svc: &Service, e: &Env) -> String {
    svc.call(
        "save_server",
        json!({"name": "win", "host": "127.0.0.1", "port": 22, "username": e.user, "password": e.pass}),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn key_server(svc: &Service, e: &Env) -> String {
    svc.call(
        "save_server",
        json!({"name": "winkey", "host": "127.0.0.1", "port": 22, "username": e.user, "password": "", "key_path": e.key}),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn key_text_server(svc: &Service, e: &Env) -> String {
    let text = std::fs::read_to_string(&e.key).unwrap();
    svc.call(
        "save_server",
        json!({"name": "winvault", "host": "127.0.0.1", "port": 22, "username": e.user, "password": "", "key_data": text}),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

/// The shell of the Windows sshd is cmd.exe: the prompt ends with `>`; `%USERNAME%` is expanded by the shell, so the typed
/// text (which contains the percent signs) and the output (which does not) are told apart.
const PROMPT: &str = ">";

fn run_marker(t: &mut Term, mark: &str) {
    let at = t.out.len();
    t.send(&format!("echo {mark}-%USERNAME%\r"));
    t.expect(&format!("{mark}-d256test"), at, T);
}

fn windows_ssh_exe() -> PathBuf {
    PathBuf::from(std::env::var("SystemRoot").unwrap_or("C:\\Windows".into()))
        .join("System32\\OpenSSH\\ssh.exe")
}

/// Command lines of every process with this image name (PowerShell + CIM; Windows PowerShell 5.1 is on every runner).
fn command_lines(image: &str) -> Vec<String> {
    let out = Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &format!("Get-CimInstance Win32_Process -Filter \"Name='{image}'\" | ForEach-Object {{ $_.CommandLine }}"),
        ])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

/// Full paths of the running processes with this image name.
fn image_paths(image: &str) -> Vec<String> {
    let out = Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &format!("Get-CimInstance Win32_Process -Filter \"Name='{image}'\" | ForEach-Object {{ $_.ExecutablePath }}"),
        ])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

/// Windows (top-level, any class) that belong to a process of the test's own process tree and are visible or are console
/// windows. Runs scripts/ci/list-own-windows.ps1 (checked out next to the sources).
fn own_windows() -> Vec<String> {
    let script =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/ci/list-own-windows.ps1");
    let out = Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(script)
        .arg("-RootPid")
        .arg(std::process::id().to_string())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "list-own-windows failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

// ------------------------------------------------------------------------------------------------ the terminal

#[test]
fn the_system_ssh_runs_on_conpty_with_the_askpass_helper_and_no_password_on_the_command_line() {
    let e = need_env!();
    let svc = svc_in("w-openssh", json!({}));
    let sid = password_server(&svc, &e);
    let session = connect(&svc, &sid, |p| panic!("unexpected question: {p}"));
    let (mut t, info) = Term::open(&svc, &session);
    assert_eq!(info["engine"], "openssh", "{info}");
    assert_eq!(info["mode"], "askpass", "{info}");
    t.expect(PROMPT, 0, T);
    run_marker(&mut t, "w1");
    // the exit code of the remote shell is reported
    t.send("exit 7\r");
    assert_eq!(t.wait_exit(T), 7);
    // no password in any ssh command line of this machine
    for l in command_lines("ssh.exe") {
        assert!(
            !l.contains(&e.pass),
            "the password is on a command line: {l}"
        );
    }
}

#[test]
fn the_built_in_terminal_works_on_windows_too() {
    let e = need_env!();
    let svc = svc_in("w-builtin", json!({"terminal_engine": "builtin"}));
    let sid = password_server(&svc, &e);
    let session = connect(&svc, &sid, |p| panic!("unexpected question: {p}"));
    let (mut t, info) = Term::open(&svc, &session);
    assert_eq!(info["engine"], "builtin", "{info}");
    t.expect(PROMPT, 0, T);
    run_marker(&mut t, "w2");
    // no local ssh process for this terminal
    assert_eq!(svc.term_pid(&t.id), None);
}

#[test]
fn key_login_with_a_key_file_and_with_the_key_of_the_vault_on_both_engines() {
    let e = need_env!();
    for engine in ["openssh", "builtin"] {
        let svc = svc_in(
            &format!("w-key-{engine}"),
            json!({"terminal_engine": engine}),
        );
        for (label, sid) in [
            ("path", key_server(&svc, &e)),
            ("vault", key_text_server(&svc, &e)),
        ] {
            let session = connect(&svc, &sid, |p| {
                panic!("{engine}/{label}: unexpected question: {p}")
            });
            let (mut t, info) = Term::open(&svc, &session);
            assert_eq!(info["engine"], engine, "{info}");
            t.expect(PROMPT, 0, T);
            run_marker(&mut t, &format!("k{engine}{label}"));
            svc.call("disconnect", json!({"session_id": session}))
                .unwrap();
        }
    }
}

#[test]
fn a_wrong_saved_password_is_an_error_not_a_hang_on_both_engines() {
    let e = need_env!();
    for engine in ["openssh", "builtin"] {
        let svc = svc_in(
            &format!("w-wrong-{engine}"),
            json!({"terminal_engine": engine}),
        );
        // first the RIGHT password must work, otherwise a failure below proves nothing (a broken test server also
        // answers "authentication failed")
        let good = password_server(&svc, &e);
        let session = connect(&svc, &good, |p| {
            panic!("{engine}: unexpected question with the right password: {p}")
        });
        svc.call("disconnect", json!({"session_id": session}))
            .unwrap();
        let sid = svc
            .call(
                "save_server",
                json!({"name": "bad", "host": "127.0.0.1", "port": 22, "username": e.user, "password": "not-the-password"}),
            )
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        // the built-in login of the connect fails (or asks); either way it ends in a bounded time and not with a session
        let svc2 = svc.clone();
        let h = std::thread::spawn(move || {
            svc2.call("connect", json!({"server_id": sid, "attempt": "att-bad"}))
        });
        let t = std::time::Instant::now();
        while !h.is_finished() {
            assert!(
                t.elapsed() < Duration::from_secs(40),
                "{engine}: connect hangs"
            );
            for p in svc
                .call("poll_prompts", json!({"attempt": "att-bad"}))
                .unwrap()
                .as_array()
                .unwrap()
            {
                let id = p["id"].clone();
                if p["kind"] == "host_key" {
                    svc.call("answer_prompt", json!({"id": id, "accept": true}))
                        .unwrap();
                } else {
                    svc.call("answer_prompt", json!({"id": id})).unwrap(); // cancel any other question
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(
            h.join().unwrap().is_err(),
            "{engine}: a wrong password must not give a session"
        );
    }
}

// ------------------------------------------------------------------------------------------------ a jump host

/// Through the hop `127.0.0.1` to the target `localhost`: the same sshd, but two names, so two keys in `known_hosts`, two
/// processes of ssh and a generated `ssh_config`. The data folder has a space and Cyrillic letters, so the file and the
/// staged key are in the stand-in folder with a plain path.
fn jump_server(svc: &Service, e: &Env, password: &str, key: &str) -> String {
    svc.call(
        "save_server",
        json!({"name": "behind", "host": "localhost", "port": 22, "username": e.user, "password": password,
               "key_path": key, "ssh_extra_args": format!("-J {}@127.0.0.1", e.user)}),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

/// Drive the terminal to the shell prompt like a user: host keys are accepted, asked passwords are typed into the dialog.
fn shell_behind_the_hop(svc: &Arc<Service>, t: &mut Term, e: &Env) {
    let start = std::time::Instant::now();
    let mut seen = std::collections::HashSet::new();
    while !t.text().contains(PROMPT) || !t.text().contains(&e.user) {
        assert!(start.elapsed() < T, "no shell. Output:\n{}", t.text());
        for p in svc
            .call("poll_prompts", json!({"attempt": t.id}))
            .unwrap()
            .as_array()
            .unwrap()
        {
            if !seen.insert(p["id"].to_string()) {
                continue;
            }
            if p["kind"] == "host_key" {
                svc.call("answer_prompt", json!({"id": p["id"], "accept": true}))
                    .unwrap();
            } else {
                svc.call("answer_prompt", json!({"id": p["id"], "value": e.pass}))
                    .unwrap();
            }
        }
        t.pump(Duration::from_millis(100));
    }
}

#[test]
fn a_jump_host_127_0_0_1_to_localhost_with_a_password_and_with_a_key() {
    let e = need_env!();
    for auth in ["password", "key"] {
        let svc = svc_in(&format!("w-jump-{auth}"), json!({}));
        let sid = match auth {
            "password" => jump_server(&svc, &e, &e.pass, ""),
            _ => jump_server(&svc, &e, "", &e.key),
        };
        let session = connect(&svc, &sid, |_| Some(e.pass.clone()));
        let (mut t, info) = Term::open(&svc, &session);
        assert_eq!(info["engine"], "openssh", "{auth}: {info}");
        shell_behind_the_hop(&svc, &mut t, &e);
        run_marker(&mut t, &format!("j{auth}"));
        let lines = command_lines("ssh.exe");
        assert!(
            lines.iter().any(|l| l.contains("ProxyJump=d256-hop-1")),
            "{auth}: {lines:?}"
        );
        for l in &lines {
            assert!(
                !l.contains(&e.pass),
                "the password is on a command line: {l}"
            );
        }
        let kh = std::fs::read_to_string(svc.dirs().known_hosts()).unwrap();
        assert!(
            kh.contains("127.0.0.1") && kh.contains("localhost"),
            "{auth}: {kh}"
        );
        svc.call("disconnect", json!({"session_id": session}))
            .unwrap();
    }
}

/// Files and monitor through the system ssh behind a hop, with a key (nothing is asked by the process of the monitor).
#[test]
fn files_and_monitor_of_the_system_ssh_go_through_a_jump_host() {
    let e = need_env!();
    let svc = svc_in(
        "w-jump-files",
        json!({"sftp_engine": "openssh", "monitor_engine": "openssh"}),
    );
    let sid = jump_server(&svc, &e, "", &e.key);
    let r = connect_full(&svc, &sid, |p| panic!("unexpected question: {p}"));
    assert_eq!(r["sftp_engine"], "openssh", "{r}");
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
    svc.call("disconnect", json!({"session_id": session}))
        .unwrap();
}

// ------------------------------------------------------------------------------------------------ files and monitor

fn files_check(svc: &Arc<Service>, e: &Env, sftp_engine: &str) {
    let sid = password_server(svc, e);
    let r = connect_full(svc, &sid, |p| {
        panic!("{sftp_engine}: unexpected question: {p}")
    });
    assert_eq!(r["sftp_engine"], sftp_engine, "{r}");
    let session = r["session_id"].as_str().unwrap().to_string();
    let home = r["home"].as_str().unwrap().to_string();
    let name = format!("папка d256 {sftp_engine} {}", std::process::id());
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
    assert!(listed.contains(&name), "{sftp_engine}: {listed}");
    // a file with Cyrillic and a space in the name: write, read back, delete
    let file = format!("{path}/файл d256.txt");
    svc.call(
        "fs",
        json!({"session_id": session, "op": "touch", "parent": path, "name": "файл d256.txt"}),
    )
    .unwrap();
    let o = svc
        .call("edit_open", json!({"session_id": session, "path": file}))
        .unwrap();
    svc.call(
        "edit_save",
        json!({"session_id": session, "path": file, "text": "привет, мир\n", "bom": o["bom"], "eol": "lf", "base": o["base"], "force": true}),
    )
    .unwrap();
    let back = svc
        .call("edit_open", json!({"session_id": session, "path": file}))
        .unwrap();
    assert!(
        back["text"].as_str().unwrap().contains("привет, мир"),
        "{back}"
    );
    svc.call(
        "fs",
        json!({"session_id": session, "op": "delete", "paths": [path]}),
    )
    .unwrap();
    svc.call("disconnect", json!({"session_id": session}))
        .unwrap();
}

#[test]
fn files_work_on_both_engines_with_cyrillic_and_space_in_the_names() {
    let e = need_env!();
    files_check(
        &svc_in("w-files-b", json!({"sftp_engine": "builtin"})),
        &e,
        "builtin",
    );
    files_check(
        &svc_in("w-files-o", json!({"sftp_engine": "openssh"})),
        &e,
        "openssh",
    );
}

#[test]
fn the_monitor_reads_the_proc_files_on_both_engines() {
    // the remote is Windows: scripts/ci/setup-win-sshd.ps1 puts copies of Linux /proc files (from a real server) into C:\proc,
    // where the SFTP of the Windows sshd finds them as /proc/...: the whole path (login, sftp, parse) is the real one
    let e = need_env!();
    for engine in ["builtin", "openssh"] {
        let svc = svc_in(
            &format!("w-mon-{engine}"),
            json!({"monitor_engine": engine}),
        );
        let sid = password_server(&svc, &e);
        let r = connect_full(&svc, &sid, |p| panic!("{engine}: unexpected question: {p}"));
        assert_eq!(r["monitor_engine"], engine, "{r}");
        let session = r["session_id"].as_str().unwrap().to_string();
        let s = svc
            .call(
                "monitor_sample",
                json!({"session_id": session, "info": true}),
            )
            .unwrap();
        assert!(
            s.get("mem").is_some() || s.get("load").is_some(),
            "{engine}: {s}"
        );
        svc.call("disconnect", json!({"session_id": session}))
            .unwrap();
    }
}

// ------------------------------------------------------------------------------------------------ the key file, data\OpenSSH, windows

#[test]
fn the_staged_key_file_belongs_to_the_current_user_only() {
    let e = need_env!();
    let svc = svc_in(
        "w-acl",
        json!({"sftp_engine": "openssh", "terminal_engine": "builtin"}),
    );
    let sid = key_text_server(&svc, &e);
    let session = connect(&svc, &sid, |p| panic!("unexpected question: {p}"));
    // while the ssh process of the file panel runs, its key copy exists in the staging folder
    let staging = svc.dirs().staging();
    let dirs: Vec<_> = std::fs::read_dir(&staging)
        .unwrap()
        .flatten()
        .filter(|d| d.file_name().to_string_lossy().starts_with("keys-"))
        .collect();
    assert_eq!(dirs.len(), 1, "one staged key while the process lives");
    let file = dirs[0].path().join("key");
    assert!(file.exists());
    let acl = Command::new("icacls").arg(&file).output().unwrap();
    let acl = String::from_utf8_lossy(&acl.stdout).to_string();
    eprintln!("ACL of the staged key:\n{acl}");
    let me = std::env::var("USERNAME").unwrap();
    assert!(
        acl.to_lowercase().contains(&me.to_lowercase()),
        "the current user is not in the ACL: {acl}"
    );
    for other in [
        "Everyone",
        "BUILTIN\\Users",
        "Authenticated Users",
        "NT AUTHORITY\\INTERACTIVE",
    ] {
        assert!(
            !acl.contains(other),
            "{other} can access the staged key: {acl}"
        );
    }
    svc.call("disconnect", json!({"session_id": session}))
        .unwrap();
    // the copy goes away with the session
    let t = std::time::Instant::now();
    while file.exists() && t.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!file.exists(), "the staged key stayed after the session");
}

#[test]
fn the_ssh_in_the_data_openssh_folder_is_found_first_and_works() {
    let e = need_env!();
    let svc = svc_in("w-data-openssh", json!({}));
    let dest = svc.dirs().openssh();
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::copy(windows_ssh_exe(), dest.join("ssh.exe")).unwrap();
    let info = svc.call("ssh_info", json!({})).unwrap();
    assert_eq!(info["found"], true, "{info}");
    let found = PathBuf::from(info["path"].as_str().unwrap());
    assert_eq!(
        found.to_string_lossy().to_lowercase(),
        dest.join("ssh.exe").to_string_lossy().to_lowercase(),
        "data\\OpenSSH must come before System32: {info}"
    );
    // and it is the program that carries the terminal
    let sid = password_server(&svc, &e);
    let session = connect(&svc, &sid, |p| panic!("unexpected question: {p}"));
    let (mut t, _) = Term::open(&svc, &session);
    t.expect(PROMPT, 0, T);
    run_marker(&mut t, "w9");
    // the process that carries the terminal runs this very file
    let paths = image_paths("ssh.exe");
    assert!(
        paths
            .iter()
            .any(|p| p.to_lowercase() == dest.join("ssh.exe").to_string_lossy().to_lowercase()),
        "the terminal does not run the ssh.exe of data\\OpenSSH: {paths:?}"
    );
}

#[test]
fn no_console_window_of_our_own_appears_while_everything_runs_through_ssh_exe() {
    let e = need_env!();
    let svc = svc_in(
        "w-windows",
        json!({"terminal_engine": "openssh", "sftp_engine": "openssh", "monitor_engine": "openssh", "ssh_multiplex": false}),
    );
    let sid = key_text_server(&svc, &e); // the key is staged through icacls: that spawn has no window either
    let session = connect(&svc, &sid, |p| panic!("unexpected question: {p}"));
    let (mut t, _) = Term::open(&svc, &session);
    t.expect(PROMPT, 0, T);
    run_marker(&mut t, "w10");
    let _ = svc.call(
        "monitor_sample",
        json!({"session_id": session, "info": true}),
    );
    let _ = svc.call("list_dir", json!({"session_id": session, "path": "/"}));
    std::thread::sleep(Duration::from_millis(1500));
    let w = own_windows();
    assert!(w.is_empty(), "windows of our own process tree: {w:#?}");
}
