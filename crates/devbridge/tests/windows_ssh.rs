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
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use d256shell_core::service::Service;
use d256shell_core::terminal::expect::strip_ansi;
use d256shell_core::terminal::session::{ReadResult, TermOptions, TermSession};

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
    static MADE: AtomicUsize = AtomicUsize::new(0); // a test that is run again gets a new folder
    let n = MADE.fetch_add(1, Ordering::Relaxed);
    let base = std::env::temp_dir().join(format!("d256 Проекты {name} {} {n}", std::process::id()));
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

/// The shell of the Windows sshd is cmd.exe; `%USERNAME%` is expanded by the shell, so the typed text (which contains the
/// percent signs) and the output (which does not) are told apart.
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

/// `ssh.exe -W` (the process of a jump host) whose parent is gone: left behind by a connection that was closed. Those of
/// the tests that run at the same time have their parents, so they are not counted.
fn orphaned_hops() -> Vec<String> {
    let out = Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "$all = Get-CimInstance Win32_Process; $ids = @{}; foreach ($p in $all) { $ids[[int]$p.ProcessId] = 1 }; \
             $all | Where-Object { $_.Name -eq 'ssh.exe' -and $_.CommandLine -match ' -W ' \
             -and -not $ids.ContainsKey([int]$_.ParentProcessId) } | ForEach-Object { $_.CommandLine }",
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

fn assert_no_orphaned_hops(what: &str) {
    let t = std::time::Instant::now();
    loop {
        let left = orphaned_hops();
        if left.is_empty() {
            return;
        }
        assert!(
            t.elapsed() < Duration::from_secs(10),
            "{what}: ssh.exe of the jump host was left running: {left:?}"
        );
        std::thread::sleep(Duration::from_millis(500));
    }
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

// ------------------------------------------------------------------------------------------------ ssh.exe alone

#[derive(Clone, Copy, PartialEq)]
enum PlainLogin {
    Key,
    Password,
}

/// The system `ssh.exe` on ConPTY with nothing of the program around it, to compare with. Questions are answered by
/// typing, as a user would.
struct Plain {
    s: Arc<TermSession>,
    out: Vec<u8>,
    exit: Option<i32>,
    answered_cursor: usize,
    answered_password: usize,
    pass: String,
    /// Where the server stood before this `ssh` was started.
    watch: Watch,
    /// 1, or 2 through a jump host: the logins and the processes of `ssh.exe` there are then.
    needed: usize,
}

/// The options go into a file given with `-F`: the process of a jump host reads it too (options of the command line are
/// not handed on to it).
fn plain_ssh(e: &Env, label: &str, login: PlainLogin, more: &[&str]) -> Plain {
    let dir = std::env::temp_dir().join(format!("d256-plain-{label}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut config = String::from("Host *\n  StrictHostKeyChecking no\n  UserKnownHostsFile NUL\n");
    match login {
        PlainLogin::Key => config.push_str(&format!(
            "  IdentityFile \"{}\"\n  IdentitiesOnly yes\n  PreferredAuthentications publickey\n",
            e.key.replace('\\', "/")
        )),
        PlainLogin::Password => {
            config.push_str("  PubkeyAuthentication no\n  PreferredAuthentications password\n")
        }
    }
    let file = dir.join("ssh_config");
    std::fs::write(&file, config).unwrap();
    let mut args = vec![
        "-F".to_string(),
        file.to_string_lossy().into_owned(),
        "-tt".to_string(),
    ];
    args.extend(more.iter().map(|a| a.to_string()));
    args.push(format!("{}@localhost", e.user));
    let watch = Watch::now(&e.user);
    let s = TermSession::spawn(TermOptions {
        program: windows_ssh_exe(),
        args,
        env: vec![],
        cols: 100,
        rows: 30,
        expect_password: None,
        expect_target: None,
        cwd: None,
    })
    .unwrap();
    s.own_tree(); // like the program: the process of the jump host ends with this one
    Plain {
        s,
        out: Vec::new(),
        exit: None,
        answered_cursor: 0,
        answered_password: 0,
        pass: e.pass.clone(),
        watch,
        needed: if more.contains(&"-J") { 2 } else { 1 },
    }
}

impl Plain {
    fn pump(&mut self) {
        match self.s.read(Duration::from_millis(100)) {
            ReadResult::Data(d) => self.out.extend(d),
            ReadResult::Exited(c) => self.exit = Some(c),
            ReadResult::Timeout => {}
        }
        let count =
            |out: &[u8], what: &[u8]| out.windows(what.len()).filter(|w| *w == what).count();
        while self.answered_cursor < count(&self.out, b"\x1b[6n") {
            self.s.write(b"\x1b[1;1R").unwrap();
            self.answered_cursor += 1;
        }
        while self.answered_password < count(&self.out, b"password:") {
            self.s.write(format!("{}\r", self.pass).as_bytes()).unwrap();
            self.answered_password += 1;
        }
    }

    /// `false`: not within the time of a test.
    fn try_wait(&mut self, done: impl Fn(&Plain) -> bool) -> bool {
        let t = std::time::Instant::now();
        while !done(self) {
            if t.elapsed() >= T {
                return false;
            }
            self.pump();
        }
        true
    }

    fn wait(&mut self, what: &str, done: impl Fn(&Plain) -> bool) {
        assert!(
            self.try_wait(done),
            "ssh.exe alone: timeout waiting for {what}. Output:\n{}{}",
            escaped(&self.out),
            process_tree()
        );
    }

    /// The prompt, then a command and its output.
    fn shell(&mut self, e: &Env, mark: &str) {
        if !self.try_wait(|p| p.exit.is_some() || has_windows_prompt(&p.out)) {
            let processes = command_lines("ssh.exe").len();
            self.watch.if_known_hang(
                &format!("ssh.exe alone ({mark})"),
                self.exit,
                &self.out,
                &e.user,
                self.needed,
                processes,
                || (),
            );
            panic!(
                "ssh.exe alone: no prompt (ssh.exe: {processes}). Output:\n{}{}",
                escaped(&self.out),
                process_tree()
            );
        }
        assert!(
            self.exit.is_none(),
            "ssh.exe alone ended ({:?}). Output:\n{}",
            self.exit,
            escaped(&self.out)
        );
        self.s
            .write(format!("echo {mark}-%USERNAME%\r").as_bytes())
            .unwrap();
        let wanted = format!("{mark}-{}", e.user);
        self.wait("the output of the command", |p| {
            String::from_utf8_lossy(&p.out).contains(&wanted)
        });
        eprintln!(
            "ssh.exe alone ({mark}): shell, output: {}",
            escaped(&self.out)
        );
    }

    fn exit_with(&mut self, command: &str) -> i32 {
        self.s.write(format!("{command}\r").as_bytes()).unwrap();
        self.wait("the end of ssh", |p| p.exit.is_some());
        self.exit.unwrap()
    }
}

// ------------------------------------------------------------------------------------------------ the known hang
// A terminal through Windows' `ssh.exe` to the sshd of Windows sometimes stops: the server accepts the login and then
// nothing comes, with `ssh.exe` alive. Seen with and without a jump host, in another test every time, with `ssh.exe` run
// by itself too (README, known limitations). A test that meets exactly that is run again, at most twice, and says so
// with a warning; three times in a row, or anything else, fails it. The built-in client has no such rule, and neither has
// `ssh.exe` against a Linux server (terminal.rs).

/// The file log of the test server (scripts/ci/setup-win-sshd.ps1). Unreadable: nothing is taken for the known hang.
const SSHD_LOG: &str = r"C:\ProgramData\ssh\logs\sshd.log";

/// Thrown (not as a panic: nothing is printed) by the wait that met the known hang.
struct KnownHang;

/// Run `test`; again when it met the known hang, at most twice.
fn again_after_a_known_hang(test: impl Fn()) {
    for attempt in 1..=3 {
        match std::panic::catch_unwind(AssertUnwindSafe(&test)) {
            Ok(()) => return,
            Err(e) if e.is::<KnownHang>() => {
                assert!(
                    attempt < 3,
                    "the known hang of ssh.exe three times in a row in this test"
                );
                eprintln!("running the test again (attempt {} of 3)", attempt + 1);
            }
            Err(e) => std::panic::resume_unwind(e),
        }
    }
}

fn sshd_log() -> Vec<u8> {
    std::fs::read(SSHD_LOG).unwrap_or_default()
}

fn accepted_logins(log: &str, user: &str) -> usize {
    let from = format!(" for {user} from ");
    log.lines()
        .filter(|l| l.contains("Accepted ") && l.contains(&from))
        .count()
}

/// What the log of the server says the client asked for and got: a PTY, a shell, the start of the session.
fn session_facts(log: &str) -> (bool, bool, bool) {
    let any = |what: &str| log.lines().any(|l| l.contains(what));
    (
        any("request pty-req"),
        any("request shell"),
        any("Starting session: "),
    )
}

/// The processes of the server, for the hang: everything under an `sshd`, every console host and every shell. The first
/// line counts the shells under an `sshd`.
fn server_processes() -> String {
    let script = "$all = @(Get-CimInstance Win32_Process); \
        $ids = @($all | Where-Object { $_.Name -like 'sshd*' } | ForEach-Object { $_.ProcessId }); \
        do { $new = @($all | Where-Object { $ids -contains $_.ParentProcessId -and $ids -notcontains $_.ProcessId }); \
        $ids += @($new | ForEach-Object { $_.ProcessId }) } while ($new.Count); \
        'shells under sshd: ' + @($all | Where-Object { $ids -contains $_.ProcessId -and $_.Name -in 'cmd.exe','powershell.exe' }).Count; \
        $all | Where-Object { $ids -contains $_.ProcessId -or $_.Name -in 'conhost.exe','OpenConsole.exe','ssh-shellhost.exe','cmd.exe' } | \
        ForEach-Object { '{0} <- {1}  {2}  started {3:HH:mm:ss}  {4}' -f $_.ProcessId,$_.ParentProcessId,$_.Name,$_.CreationDate,$_.CommandLine }";
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output();
    match out {
        Ok(o) => String::from_utf8_lossy(&o.stdout).into_owned(),
        Err(e) => format!("(no process list: {e})"),
    }
}

/// Where the server stood before an `ssh.exe` was started.
#[derive(Clone, Copy)]
struct Watch {
    log_at: usize,
    logins: usize,
}

impl Watch {
    fn now(user: &str) -> Watch {
        let log = sshd_log();
        Watch {
            log_at: log.len(),
            logins: accepted_logins(&String::from_utf8_lossy(&log), user),
        }
    }

    /// The known hang: what both sides say is printed, `close` ends what was started and the test is left to be run
    /// again. Anything else: returns. `needed`: logins and processes of `ssh.exe` (2 through a jump host).
    #[allow(clippy::too_many_arguments)]
    fn if_known_hang(
        &self,
        what: &str,
        exit: Option<i32>,
        out: &[u8],
        user: &str,
        needed: usize,
        processes: usize,
        close: impl FnOnce(),
    ) {
        static HANGS: AtomicUsize = AtomicUsize::new(0);
        let log = sshd_log();
        let logins =
            accepted_logins(&String::from_utf8_lossy(&log), user).saturating_sub(self.logins);
        if !is_known_hang(exit, out, user, logins, processes, needed) {
            return;
        }
        // the lines written since the start of this `ssh`: the tests run one after another
        let new = String::from_utf8_lossy(log.get(self.log_at..).unwrap_or_default()).into_owned();
        let lines: Vec<&str> = new.lines().collect();
        let (pty, shell, started) = session_facts(&new);
        let server = server_processes();
        let yes = |v: bool| if v { "yes" } else { "no" };
        // one line with the answers: the summary of the CI run makes a warning of it
        eprintln!(
            "KNOWN-HANG {what}: ssh.exe accepted by the server showed nothing for {} s (hang {} of this run). PTY asked: {}, shell asked: {}, session started: {}, {}",
            T.as_secs(),
            HANGS.fetch_add(1, Ordering::Relaxed) + 1,
            yes(pty),
            yes(shell),
            yes(started),
            server.lines().next().unwrap_or("no process list"),
        );
        eprintln!(
            "--- sshd.log of this session, the last {} of {} lines:\n{}\n--- processes of the server:\n{server}--- the client:{}",
            lines.len().min(400),
            lines.len(),
            lines[lines.len().saturating_sub(400)..].join("\n"),
            process_tree()
        );
        close();
        std::panic::resume_unwind(Box::new(KnownHang));
    }
}

/// The terminal of the program on `ssh.exe`, without a jump host: opened and at the prompt.
fn open_at_the_prompt(svc: &Arc<Service>, e: &Env, session: &str, what: &str) -> (Term, Value) {
    let watch = Watch::now(&e.user);
    let (mut t, info) = Term::open(svc, session);
    let start = std::time::Instant::now();
    while info["engine"] == "openssh"
        && !has_windows_prompt(&t.out)
        && t.exit.is_none()
        && start.elapsed() < T
    {
        t.pump(Duration::from_millis(100));
    }
    if info["engine"] == "openssh" && !has_windows_prompt(&t.out) {
        let processes = command_lines("ssh.exe").len();
        watch.if_known_hang(what, t.exit, &t.out, &e.user, 1, processes, || {
            let _ = t.svc.call("disconnect", json!({"session_id": session}));
        });
    }
    t.expect_prompt(T); // fails as ever on anything else
    (t, info)
}

/// Is there nothing on the terminal but what `ssh` itself says on the way in: the notes about new host keys and the
/// password questions?
fn nothing_shown(out: &[u8], user: &str) -> bool {
    let mut text = strip_ansi(out);
    while let Some(a) = text.find("Warning: Permanently added") {
        let end = "known hosts.";
        let Some(n) = text[a..].find(end) else { break };
        text.replace_range(a..a + n + end.len(), "");
    }
    for host in ["127.0.0.1", "localhost"] {
        text = text.replace(&format!("{user}@{host}'s password:"), "");
    }
    text.trim().is_empty()
}

/// `logins`: accepted by the test server since the terminal was started; `processes`: of `ssh.exe`, still running;
/// `needed`: of each, 1 without a jump host and 2 through one.
fn is_known_hang(
    exit: Option<i32>,
    out: &[u8],
    user: &str,
    logins: usize,
    processes: usize,
    needed: usize,
) -> bool {
    exit.is_none() && logins >= needed && processes >= needed && nothing_shown(out, user)
}

#[test]
fn only_the_silent_hang_after_the_logins_is_the_known_one() {
    let note =
        "\x1b[2JWarning: Permanently added 'localhost' (ED25519) to the list of known hosts.\r\n";
    let quiet = format!("\x1b]0;ssh.exe\x07{note}{note}u@127.0.0.1's password:\r\n");
    let hang = |exit, out: &str, logins, processes| {
        is_known_hang(exit, out.as_bytes(), "u", logins, processes, 2)
    };
    // without a jump host one login and one process are enough, the silence is asked all the same
    assert!(is_known_hang(None, quiet.as_bytes(), "u", 1, 1, 1));
    assert!(
        !is_known_hang(None, b"C:\\Users\\u>", "u", 1, 1, 1),
        "a prompt"
    );
    assert!(!is_known_hang(None, b"", "u", 0, 1, 1), "no login");
    assert!(!is_known_hang(Some(0), b"", "u", 1, 1, 1), "ssh ended");
    assert!(hang(None, "", 2, 2));
    assert!(hang(None, &quiet, 2, 2));
    assert!(!hang(Some(255), &quiet, 2, 2), "ssh ended");
    assert!(!hang(None, &quiet, 1, 2), "a login is missing");
    assert!(!hang(None, &quiet, 2, 1), "a process is gone");
    for said in [
        "ssh: connect to host localhost port 22: Connection refused",
        "Permission denied (publickey).",
        "C:\\Users\\u>",
        "Enter passphrase for key 'k':",
    ] {
        assert!(!hang(None, &format!("{quiet}{said}"), 2, 2), "{said}");
    }
    assert_eq!(
        accepted_logins(
            "1 Accepted publickey for u from 127.0.0.1 port 5 ssh2\n2 Failed password for u from ::1\n3 Accepted password for u from ::1 port 6\n4 Accepted password for other from ::1",
            "u"
        ),
        2
    );
    let log = "7 debug1: server_input_channel_req: channel 0 request pty-req reply 1\n\
               7 debug1: server_input_channel_req: channel 0 request shell reply 1\n";
    assert_eq!(session_facts(log), (true, true, false));
    assert_eq!(
        session_facts("7 Starting session: shell on windows-pty for u"),
        (false, false, true)
    );
}

#[test]
fn a_test_that_meets_the_known_hang_is_run_again_twice_at_most() {
    let runs = AtomicUsize::new(0);
    let hang_for = |n: usize| {
        runs.store(0, Ordering::Relaxed);
        std::panic::catch_unwind(AssertUnwindSafe(|| {
            again_after_a_known_hang(|| {
                if runs.fetch_add(1, Ordering::Relaxed) < n {
                    std::panic::resume_unwind(Box::new(KnownHang));
                }
            })
        }))
        .is_ok()
    };
    assert!(hang_for(0) && runs.load(Ordering::Relaxed) == 1);
    assert!(hang_for(2) && runs.load(Ordering::Relaxed) == 3);
    assert!(!hang_for(3) && runs.load(Ordering::Relaxed) == 3);
    runs.store(0, Ordering::Relaxed);
    let other = std::panic::catch_unwind(AssertUnwindSafe(|| {
        again_after_a_known_hang(|| {
            runs.fetch_add(1, Ordering::Relaxed);
            panic!("another failure");
        })
    }));
    assert!(other.is_err() && runs.load(Ordering::Relaxed) == 1);
}

#[test]
fn the_processes_of_the_server_can_be_listed() {
    let list = server_processes();
    assert!(list.starts_with("shells under sshd: "), "{list}");
}

// ------------------------------------------------------------------------------------------------ the terminal

#[test]
fn the_system_ssh_runs_on_conpty_with_the_askpass_helper_and_no_password_on_the_command_line() {
    let e = need_env!();
    again_after_a_known_hang(|| {
        let svc = svc_in("w-openssh", json!({}));
        let sid = password_server(&svc, &e);
        let session = connect(&svc, &sid, |p| panic!("unexpected question: {p}"));
        let (mut t, info) = open_at_the_prompt(&svc, &e, &session, "the terminal of the program");
        assert_eq!(info["engine"], "openssh", "{info}");
        assert_eq!(info["mode"], "askpass", "{info}");
        run_marker(&mut t, "w1");
        // The exit code is the one the system ssh alone gets from this server: the sshd of Windows does not pass on the code of
        // the shell (it answers with that of its console host). That a Linux server's code 7 arrives is checked by the
        // terminal tests (terminal.rs).
        let mut alone = plain_ssh(&e, "plain-exit", PlainLogin::Key, &[]);
        alone.shell(&e, "p0");
        let expected = alone.exit_with("exit 7");
        eprintln!("ssh.exe alone: exit 7 -> code {expected}");
        t.send("exit 7\r");
        assert_eq!(t.wait_exit(T), expected, "not the code of ssh.exe itself");
        // no password in any ssh command line of this machine
        for l in command_lines("ssh.exe") {
            assert!(
                !l.contains(&e.pass),
                "the password is on a command line: {l}"
            );
        }
    });
}

#[test]
fn the_built_in_terminal_works_on_windows_too() {
    let e = need_env!();
    let svc = svc_in("w-builtin", json!({"terminal_engine": "builtin"}));
    let sid = password_server(&svc, &e);
    let session = connect(&svc, &sid, |p| panic!("unexpected question: {p}"));
    let (mut t, info) = Term::open(&svc, &session);
    assert_eq!(info["engine"], "builtin", "{info}");
    t.expect_prompt(T);
    run_marker(&mut t, "w2");
    // no local ssh process for this terminal
    assert_eq!(svc.term_pid(&t.id), None);
}

#[test]
fn key_login_with_a_key_file_and_with_the_key_of_the_vault_on_both_engines() {
    let e = need_env!();
    again_after_a_known_hang(|| {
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
                let what = format!("the terminal of the program, key {label}");
                let (mut t, info) = open_at_the_prompt(&svc, &e, &session, &what);
                assert_eq!(info["engine"], engine, "{info}");
                run_marker(&mut t, &format!("k{engine}{label}"));
                svc.call("disconnect", json!({"session_id": session}))
                    .unwrap();
            }
        }
    });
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
/// `Err` says where it stopped.
fn shell_behind_the_hop(
    svc: &Arc<Service>,
    t: &mut Term,
    e: &Env,
    wait: Duration,
) -> Result<(), String> {
    let start = std::time::Instant::now();
    let mut seen = std::collections::HashSet::new();
    let mut asked = Vec::new();
    while !has_windows_prompt(&t.out) || !t.text().contains(&e.user) {
        if t.exit.is_some() || start.elapsed() >= wait {
            return Err(format!(
                "no shell (ssh ended: {:?}). Questions answered: {asked:?}. {}",
                t.exit,
                t.report()
            ));
        }
        for p in svc
            .call("poll_prompts", json!({"attempt": t.id}))
            .unwrap()
            .as_array()
            .unwrap()
        {
            if !seen.insert(p["id"].to_string()) {
                continue;
            }
            asked.push(format!("{} {}", p["kind"], p["text"]));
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
    Ok(())
}

/// The same way once more with `-vvv`, which the process of the jump host is given too: what both `ssh` say up to the
/// place where they stop.
fn verbose_run(svc: &Arc<Service>, e: &Env, password: &str, key: &str) -> String {
    let server = svc
        .call(
            "save_server",
            json!({"name": "verbose", "host": "localhost", "port": 22, "username": e.user, "password": password,
                   "key_path": key, "ssh_extra_args": format!("-vvv -J {}@127.0.0.1", e.user)}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let session = connect(svc, &server, |_| Some(e.pass.clone()));
    let (mut t, _) = Term::open(svc, &session);
    let r = shell_behind_the_hop(svc, &mut t, e, Duration::from_secs(20));
    format!(
        "with -vvv (shell reached: {}): {}",
        r.is_ok(),
        r.err().unwrap_or_else(|| t.report())
    )
}

fn jump_host(auth: &str) {
    let e = need_env!();
    again_after_a_known_hang(|| {
        let svc = svc_in(&format!("w-jump-{auth}"), json!({}));
        let (password, key) = match auth {
            "password" => (e.pass.as_str(), ""),
            _ => ("", e.key.as_str()),
        };
        let sid = jump_server(&svc, &e, password, key);
        let session = connect(&svc, &sid, |_| Some(e.pass.clone()));
        let watch = Watch::now(&e.user);
        let (mut t, info) = Term::open(&svc, &session);
        assert_eq!(info["engine"], "openssh", "{auth}: {info}");
        if let Err(stopped) = shell_behind_the_hop(&svc, &mut t, &e, T) {
            let lines = command_lines("ssh.exe");
            assert!(
                !lines.iter().any(|l| l.contains(&e.pass)),
                "the password is on a command line"
            );
            let what = format!("System OpenSSH of the program through a hop, {auth}");
            watch.if_known_hang(&what, t.exit, &t.out, &e.user, 2, lines.len(), || {
                svc.call("disconnect", json!({"session_id": session}))
                    .unwrap();
                assert_no_orphaned_hops(auth);
            });
            let more = verbose_run(&svc, &e, password, key);
            panic!("{auth}: {stopped}\n\n{more}");
        }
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
        assert!(
            lines.iter().any(|l| l.contains(" -W ")),
            "{auth}: no process of the jump host to end: {lines:?}"
        );
        svc.call("disconnect", json!({"session_id": session}))
            .unwrap();
        assert_no_orphaned_hops(auth);
    });
}

#[test]
fn a_jump_host_127_0_0_1_to_localhost_with_a_password() {
    jump_host("password");
}

#[test]
fn a_jump_host_127_0_0_1_to_localhost_with_a_key() {
    jump_host("key");
}

/// What a user gets who changes nothing: through a jump host “Automatic” takes the built-in terminal on Windows.
#[test]
fn automatic_opens_the_terminal_through_a_jump_host_with_the_built_in_client() {
    let e = need_env!();
    for (password, key) in [(e.pass.as_str(), ""), ("", e.key.as_str())] {
        let svc = svc_in(
            &format!("w-jump-auto-{}", password.is_empty()),
            json!({"terminal_engine": "auto", "sftp_engine": "auto", "monitor_engine": "auto"}),
        );
        let sid = jump_server(&svc, &e, password, key);
        let r = connect_full(&svc, &sid, |_| Some(e.pass.clone()));
        assert!(
            r["engine_notes"].to_string().contains("jump host"),
            "the reason is not told: {r}"
        );
        let session = r["session_id"].as_str().unwrap().to_string();
        let (mut t, info) = Term::open(&svc, &session);
        assert_eq!(info["engine"], "builtin", "{info}");
        t.expect_prompt(T);
        run_marker(&mut t, "ja");
        assert_eq!(svc.term_pid(&t.id), None);
        svc.call("disconnect", json!({"session_id": session}))
            .unwrap();
    }
}

// The same way with the system ssh alone (`ssh -J`, no program, no askpass): when these pass and the two above fail, the
// fault is ours; when these fail too, it is that of Windows' OpenSSH.

fn plain_jump(login: PlainLogin) {
    let e = need_env!();
    again_after_a_known_hang(|| {
        let jump = format!("{}@127.0.0.1", e.user);
        let label = match login {
            PlainLogin::Key => "plain-jump-key",
            PlainLogin::Password => "plain-jump-password",
        };
        let mut alone = plain_ssh(&e, label, login, &["-J", &jump]);
        alone.shell(&e, label);
    });
}

#[test]
fn ssh_exe_alone_goes_through_a_jump_host_with_a_password() {
    plain_jump(PlainLogin::Password);
}

#[test]
fn ssh_exe_alone_goes_through_a_jump_host_with_a_key() {
    plain_jump(PlainLogin::Key);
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
    assert_no_orphaned_hops("files and monitor");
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
    again_after_a_known_hang(|| {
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
        let (mut t, _) = open_at_the_prompt(&svc, &e, &session, "the terminal of the program");
        run_marker(&mut t, "w9");
        // the process that carries the terminal runs this very file
        let paths = image_paths("ssh.exe");
        assert!(
            paths
                .iter()
                .any(|p| p.to_lowercase() == dest.join("ssh.exe").to_string_lossy().to_lowercase()),
            "the terminal does not run the ssh.exe of data\\OpenSSH: {paths:?}"
        );
    });
}

#[test]
fn no_console_window_of_our_own_appears_while_everything_runs_through_ssh_exe() {
    let e = need_env!();
    again_after_a_known_hang(|| {
        let svc = svc_in(
            "w-windows",
            json!({"terminal_engine": "openssh", "sftp_engine": "openssh", "monitor_engine": "openssh", "ssh_multiplex": false}),
        );
        let sid = key_text_server(&svc, &e); // the key is staged through icacls: that spawn has no window either
        let session = connect(&svc, &sid, |p| panic!("unexpected question: {p}"));
        let (mut t, _) = open_at_the_prompt(&svc, &e, &session, "the terminal of the program");
        run_marker(&mut t, "w10");
        let _ = svc.call(
            "monitor_sample",
            json!({"session_id": session, "info": true}),
        );
        let _ = svc.call("list_dir", json!({"session_id": session, "path": "/"}));
        std::thread::sleep(Duration::from_millis(1500));
        let w = own_windows();
        assert!(w.is_empty(), "windows of our own process tree: {w:#?}");
    });
}
