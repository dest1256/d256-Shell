#![allow(clippy::unwrap_used, clippy::expect_used)] // tests: a failure should stop the test
#![cfg(windows)]
//! Stage 5 (d), Windows: the real `ssh.exe` of Windows on ConPTY with our askpass pipe, the expect mode, `ssh -F` with jump
//! hosts, paths with spaces and Cyrillic, and no password in the command line or in the environment we give to `ssh`.
//! Runs in the `windows` job of GitHub Actions against the sshd of the runner (127.0.0.1, a throw-away user); without the
//! variables `D256_WIN_SSH_USER`, `D256_WIN_SSH_PASS`, `D256_WIN_SSH_KEY` the tests skip themselves.

use d256_core::settings::AutoPasswordMode;
use d256_core::sshargs::SshArgs;
use d256_core::sshconf::OpenSshTarget;
use d256_ssh::askpass::AskHandler;
use d256_ssh::openssh::{self, EngineChoice, EnginePref, LaunchInput, PasswordMode};
use d256_ssh::{AuthPrompt, BoxFut, ConnectParams, Interaction, PromptKind, SshConnection};
use d256_term::{ProcessSpec, SessionState, Size, TermOptions, TermSession};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const EXE: &str = env!("CARGO_BIN_EXE_d256shell");

struct Env {
    user: String,
    pass: String,
    key: String,
}

fn env() -> Option<Env> {
    let g = |n: &str| std::env::var(n).ok().filter(|v| !v.is_empty());
    let e = Env {
        user: g("D256_WIN_SSH_USER")?,
        pass: g("D256_WIN_SSH_PASS")?,
        key: g("D256_WIN_SSH_KEY")?,
    };
    Some(e)
}

/// A work folder with a space and Cyrillic letters in its name, holding the data layout of the application.
struct Work {
    dir: PathBuf,
    kh: PathBuf,
    key: PathBuf,
}

fn work(name: &str, e: &Env) -> Work {
    let dir = std::env::temp_dir().join(format!("d256 Проекты {name} {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("run")).unwrap();
    let key = dir.join("ключ id");
    std::fs::copy(&e.key, &key).unwrap();
    Work {
        kh: dir.join("известные хосты"),
        key,
        dir,
    }
}

fn wait_for(s: &TermSession, what: &str, f: impl Fn(&str) -> bool) -> String {
    let t = Instant::now();
    loop {
        let text = s.screen.lock().unwrap().screen_text();
        if f(&text) {
            return text;
        }
        assert!(
            t.elapsed() < Duration::from_secs(40),
            "timeout waiting for {what}; screen:\n{text}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn ask(pass: String, asked: Arc<Mutex<Vec<String>>>) -> AskHandler {
    Arc::new(move |p: String| {
        let (pass, asked) = (pass.clone(), asked.clone());
        Box::pin(async move {
            asked.lock().unwrap().push(p.clone());
            (d256_core::prompt::classify(&p) == PromptKind::Password).then(|| Zeroizing::new(pass))
        })
    })
}

struct Started {
    session: TermSession,
    env: Vec<(String, String)>,
    args: Vec<String>,
    asked: Arc<Mutex<Vec<String>>>,
}

#[allow(clippy::too_many_arguments)]
fn start(
    rt: &tokio::runtime::Runtime,
    w: &Work,
    e: &Env,
    host: &str,
    extra: &str,
    mode: Option<PasswordMode>,
    use_key: bool,
) -> Started {
    let client = openssh::probe(None, &w.dir.join("OpenSSH")).expect("ssh.exe of Windows");
    eprintln!("ssh: {} ({})", client.banner, client.path.display());
    // the job has Git for Windows too (C:\Program Files\Git\usr\bin\ssh.exe): the native Win32-OpenSSH must win
    assert_eq!(
        client.flavor,
        openssh::Flavor::Native,
        "an MSYS ssh was chosen: {}",
        client.path.display()
    );
    let mode = mode.unwrap_or_else(|| PasswordMode::choose(AutoPasswordMode::Auto, &client));
    eprintln!(
        "engine: {}",
        openssh::choose_engine(EnginePref::Auto, Ok(client.clone()), AutoPasswordMode::Auto)
            .map(|c: EngineChoice| c.label())
            .unwrap()
    );
    let args = SshArgs::parse(extra).unwrap();
    let pw = e.pass.clone();
    let i = Interaction {
        confirm_host_key: Box::new(|_| -> BoxFut<bool> { Box::pin(async { true }) }),
        prompt: Box::new(move |p: AuthPrompt| -> BoxFut<Option<String>> {
            let a = (p.kind == PromptKind::Password).then(|| pw.clone());
            Box::pin(async move { a })
        }),
    };
    let p = ConnectParams {
        host: host.into(),
        port: 22,
        username: e.user.clone(),
        password: None,
        known_hosts: w.kh.clone(),
        connect_timeout: Duration::from_secs(15),
        key: None,
        jumps: args.jumps.clone(),
    };
    let secrets = rt.block_on(SshConnection::check_host_keys(p, Arc::new(i))).unwrap();
    let target = OpenSshTarget {
        user: e.user.clone(),
        host: host.into(),
        port: 22,
        key_path: use_key.then(|| w.key.to_string_lossy().into_owned()),
        known_hosts: w.kh.to_string_lossy().into_owned(),
        control: None,
    };
    let asked = Arc::new(Mutex::new(Vec::new()));
    let _g = rt.enter();
    let l = openssh::launch(&LaunchInput {
        client: &client,
        target: &target,
        args: &args,
        run_dir: &w.dir.join("run"),
        exe: Path::new(EXE),
        mode,
        ask: ask(e.pass.clone(), asked.clone()),
        hop_secrets: Some(secrets.clone()),
        ascii_paths: true,
    })
    .unwrap();
    let expect: Option<d256_term::ExpectSource> = (l.mode == PasswordMode::Expect).then(|| {
        Box::new(openssh::expect_source(
            Some(Zeroizing::new(e.pass.clone())),
            format!("{}@{host}", e.user),
            Some(secrets.clone()),
        )) as d256_term::ExpectSource
    });
    let (env, args_out) = (l.env.clone(), l.args.clone());
    let session = TermSession::start_process(
        ProcessSpec {
            program: l.program.to_string_lossy().into_owned(),
            args: l.args,
            env: l.env,
            cwd: None,
            keep: l.keep,
            expect,
        },
        TermOptions {
            size: Size { cols: 100, rows: 30 },
            ..TermOptions::default()
        },
        || {},
    )
    .unwrap();
    Started {
        session,
        env,
        args: args_out,
        asked,
    }
}

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap()
}

fn finish(s: &TermSession) {
    s.send(b"exit\r".to_vec());
    let t = Instant::now();
    while !matches!(s.state(), SessionState::Exited(_)) {
        assert!(t.elapsed() < Duration::from_secs(20), "the session did not end");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Command lines of every `ssh.exe` process (WMI), to prove that no password is in them.
fn ssh_command_lines() -> String {
    let out = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "Get-CimInstance Win32_Process -Filter \"Name='ssh.exe'\" | ForEach-Object { $_.CommandLine }",
        ])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn run_and_check(name: &str, mode: PasswordMode) {
    let Some(e) = env() else { return };
    let (rt, w) = (rt(), work(name, &e));
    let st = start(&rt, &w, &e, "127.0.0.1", "", Some(mode), false);
    wait_for(&st.session, "the shell prompt", |t| t.contains('>'));
    st.session.send(b"echo OK-42\r".to_vec());
    wait_for(&st.session, "the command output", |t| {
        t.lines().any(|l| l.trim() == "OK-42")
    });
    // no password in the command line of ssh.exe, in our arguments or in the environment we gave it
    assert!(!ssh_command_lines().contains(&e.pass), "password in a command line");
    assert!(!st.args.join(" ").contains(&e.pass));
    assert!(
        st.env
            .iter()
            .all(|(k, v)| !v.contains(&e.pass) && !k.to_uppercase().contains("PASS")
                || k == "SSH_ASKPASS"
                || k == "SSH_ASKPASS_REQUIRE")
    );
    match mode {
        PasswordMode::Askpass => assert_eq!(st.asked.lock().unwrap().len(), 1, "{:?}", st.asked.lock().unwrap()),
        _ => assert!(st.asked.lock().unwrap().is_empty()),
    }
    finish(&st.session);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        std::fs::read_dir(w.dir.join("run")).unwrap().count(),
        0,
        "files left in run"
    );
}

#[test]
fn conpty_and_the_askpass_named_pipe() {
    run_and_check("askpass", PasswordMode::Askpass);
}

#[test]
fn the_expect_mode_of_an_old_client() {
    run_and_check("expect", PasswordMode::Expect);
}

#[test]
fn key_login_with_a_cyrillic_key_path() {
    let Some(e) = env() else { return };
    let (rt, w) = (rt(), work("key", &e));
    let st = start(&rt, &w, &e, "127.0.0.1", "", Some(PasswordMode::Askpass), true);
    wait_for(&st.session, "the shell prompt", |t| t.contains('>'));
    assert!(
        st.asked.lock().unwrap().is_empty(),
        "key login must not ask: {:?}",
        st.asked.lock().unwrap()
    );
    finish(&st.session);
}

#[test]
fn two_jump_hosts_with_a_generated_config_in_a_cyrillic_folder() {
    let Some(e) = env() else { return };
    let (rt, w) = (rt(), work("hops", &e));
    // three spellings of the same server (ssh refuses a jump host equal to the target)
    let extra = format!("-J {u}@127.0.0.1,{u}@localhost", u = e.user);
    let st = start(&rt, &w, &e, "[::1]", &extra, Some(PasswordMode::Askpass), true);
    wait_for(&st.session, "the shell prompt", |t| t.contains('>'));
    st.session.send(b"echo OK-HOPS\r".to_vec());
    wait_for(&st.session, "the command output", |t| {
        t.lines().any(|l| l.trim() == "OK-HOPS")
    });
    finish(&st.session);
}
