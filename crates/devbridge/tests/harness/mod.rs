//! Helpers shared by the terminal tests (docker servers, unix) and the Windows tests: a service on a throw-away data
//! folder, connect like the UI does (host key accepted, further prompts answered), and a terminal that collects output.
#![allow(dead_code)]
use super::common::*;
use base64ct::{Base64, Encoding};
use d256shell_core::paths;
use d256shell_core::service::Service;
use d256shell_core::terminal::expect::strip_ansi;
use d256shell_core::terminal::session::ReadResult;
use d256shell_core::vault::KdfParams;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

pub const ASKPASS_EXE: &str = env!("CARGO_BIN_EXE_d256shell-devbridge");

pub fn service(name: &str, exe: &str) -> Arc<Service> {
    let dirs = paths::prepare(tmp(name)).unwrap();
    let svc = Service::with_kdf(
        dirs,
        KdfParams {
            m_cost_kib: 64,
            t_cost: 1,
            p_cost: 1,
        },
    )
    .with_askpass_exe(PathBuf::from(exe));
    svc.call("create_vault", json!({"master": "long-enough-pw"}))
        .unwrap();
    // D256_OLD_SSH=<path of an old OpenSSH client>: every terminal of the run uses it (scripts/oldssh.sh builds 8.2 and 7.9)
    if let Some(old) = std::env::var_os("D256_OLD_SSH") {
        svc.call("set_settings", json!({"ssh_path": old.to_string_lossy()}))
            .unwrap();
    }
    // The scenarios below are about the terminal: files and monitor stay on the built-in client and processes do not
    // share a login, unless a test says otherwise (stage D2/D3 tests do).
    svc.call(
        "set_settings",
        json!({"sftp_engine": "builtin", "monitor_engine": "builtin", "ssh_multiplex": false}),
    )
    .unwrap();
    Arc::new(svc)
}

pub fn add_server(svc: &Service, host: &str, password: &str) -> String {
    svc.call(
        "save_server",
        json!({"name": host, "host": host, "port": 22, "username": USER, "password": password}),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

/// Connect like the UI does: trust the host key, answer further prompts with `answer`.
pub fn connect(
    svc: &Arc<Service>,
    server_id: &str,
    answer: impl Fn(&Value) -> Option<String>,
) -> String {
    connect_full(svc, server_id, answer)["session_id"]
        .as_str()
        .unwrap()
        .to_string()
}

pub fn connect_full(
    svc: &Arc<Service>,
    server_id: &str,
    answer: impl Fn(&Value) -> Option<String>,
) -> Value {
    let attempt = format!("att-{}", server_id);
    let s2 = svc.clone();
    let (id, at) = (server_id.to_string(), attempt.clone());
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
            let id = p["id"].clone();
            if p["kind"] == "host_key" {
                svc.call("answer_prompt", json!({"id": id, "accept": true}))
                    .unwrap();
            } else {
                match answer(p) {
                    Some(v) => svc
                        .call("answer_prompt", json!({"id": id, "value": v}))
                        .unwrap(),
                    None => svc.call("answer_prompt", json!({"id": id})).unwrap(),
                };
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    let r = h
        .join()
        .unwrap()
        .unwrap_or_else(|e| panic!("connect failed: {e:?}"));
    r
}

pub struct Term {
    pub svc: Arc<Service>,
    pub id: String,
    pub out: Vec<u8>,
    pub exit: Option<i32>,
    /// Questions about the cursor position that have been answered.
    answered: usize,
}

/// The question “where is the cursor?” (`ESC [ 6 n`).
const CURSOR_QUESTION: &[u8] = b"\x1b[6n";

/// The output as text with everything invisible written out (`\x1b`, `\r`), for the messages of failed tests.
pub fn escaped(out: &[u8]) -> String {
    let mut s = String::new();
    for c in String::from_utf8_lossy(out).chars() {
        match c {
            '\n' => s.push_str("\\n\n"),
            '\r' => s.push_str("\\r"),
            '\x1b' => s.push_str("\\x1b"),
            c if c.is_control() => s.push_str(&format!("\\x{:02x}", c as u32)),
            c => s.push(c),
        }
    }
    s
}

/// Is there a shell prompt in the output? Escape sequences are taken out first (`ESC [ > c` is no prompt). cmd.exe shows
/// `user@HOST C:\Users\user>`, PowerShell `PS C:\…>`, a POSIX shell ends with `$` or `#`.
pub fn has_windows_prompt(out: &[u8]) -> bool {
    let text = strip_ansi(out);
    let drive = text.find(":\\").is_some_and(|i| text[i..].contains('>'));
    drive || text.trim_end().ends_with(['$', '#'])
}

/// Every process started by this test (ssh, the console hosts, the askpass helper under whatever name it runs: its short
/// name is like `D256SH~1.EXE`) and every other ssh and console host of the machine, to see where a silent terminal is.
pub fn process_tree() -> String {
    if !cfg!(windows) {
        return String::new();
    }
    let script = format!(
        "$all = @(Get-CimInstance Win32_Process); $ids = @({0}); \
         do {{ $new = @($all | Where-Object {{ $ids -contains $_.ParentProcessId -and $ids -notcontains $_.ProcessId }}); \
         $ids += @($new | ForEach-Object {{ $_.ProcessId }}) }} while ($new.Count); \
         $all | Where-Object {{ $ids -contains $_.ProcessId -or $_.Name -in 'ssh.exe','conhost.exe','OpenConsole.exe' }} | \
         ForEach-Object {{ '{{0}} <- {{1}}  {{2}}  {{3}}' -f $_.ProcessId,$_.ParentProcessId,$_.Name,$_.CommandLine }}",
        std::process::id()
    );
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output();
    match out {
        Ok(o) => format!(
            "\nProcesses (pid <- parent; this test is {}):\n{}",
            std::process::id(),
            String::from_utf8_lossy(&o.stdout)
        ),
        Err(e) => format!("\n(no process list: {e})"),
    }
}

impl Term {
    pub fn open(svc: &Arc<Service>, session: &str) -> (Term, Value) {
        let r = svc
            .call(
                "term_open",
                json!({"session_id": session, "cols": 100, "rows": 30}),
            )
            .unwrap();
        let id = r["term_id"].as_str().unwrap().to_string();
        (
            Term {
                svc: svc.clone(),
                id,
                out: Vec::new(),
                exit: None,
                answered: 0,
            },
            r,
        )
    }

    pub fn pump(&mut self, wait: Duration) {
        match self.svc.term_read_raw(&self.id, wait) {
            Ok(ReadResult::Data(d)) => {
                self.out.extend(d);
                self.answer_questions();
            }
            Ok(ReadResult::Exited(c)) => self.exit = Some(c),
            _ => {}
        }
    }

    /// Answer like a real terminal (xterm.js in the program): ConPTY asks for the cursor position at its start and shows
    /// nothing of the process until it is told.
    fn answer_questions(&mut self) {
        let asked = self
            .out
            .windows(CURSOR_QUESTION.len())
            .filter(|w| *w == CURSOR_QUESTION)
            .count();
        while self.answered < asked {
            eprintln!(
                "asked for the cursor position, answering; output so far: {}",
                escaped(&self.out)
            );
            self.send("\x1b[1;1R");
            self.answered += 1;
        }
    }

    /// What a failed wait prints.
    pub fn report(&self) -> String {
        format!("Output:\n{}{}", escaped(&self.out), process_tree())
    }

    /// Wait for the first prompt of the shell of a Windows server.
    pub fn expect_prompt(&mut self, timeout: Duration) {
        let t = Instant::now();
        while !has_windows_prompt(&self.out) {
            assert!(
                self.exit.is_none(),
                "terminal exited ({:?}) before the prompt. {}",
                self.exit,
                self.report()
            );
            assert!(
                t.elapsed() < timeout,
                "timeout waiting for the prompt. {}",
                self.report()
            );
            self.pump(Duration::from_millis(100));
        }
        eprintln!("prompt: {}", escaped(&self.out));
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.out).into_owned()
    }

    /// Wait until the output contains `needle` (searching only output received after `from`).
    pub fn expect(&mut self, needle: &str, from: usize, timeout: Duration) -> usize {
        let t = Instant::now();
        loop {
            let s = String::from_utf8_lossy(&self.out[from.min(self.out.len())..]).into_owned();
            if let Some(i) = s.find(needle) {
                return from + i + needle.len();
            }
            assert!(
                self.exit.is_none(),
                "terminal exited ({:?}) while waiting for {needle:?}. {}",
                self.exit,
                self.report()
            );
            assert!(
                t.elapsed() < timeout,
                "timeout waiting for {needle:?}. {}",
                self.report()
            );
            self.pump(Duration::from_millis(100));
        }
    }

    pub fn send(&self, s: &str) {
        self.svc
            .call(
                "term_write",
                json!({"term_id": self.id, "data_b64": Base64::encode_string(s.as_bytes())}),
            )
            .unwrap();
    }

    pub fn wait_exit(&mut self, timeout: Duration) -> i32 {
        let t = Instant::now();
        while self.exit.is_none() {
            assert!(t.elapsed() < timeout, "no exit. {}", self.report());
            self.pump(Duration::from_millis(100));
        }
        self.exit.unwrap()
    }
}

/// The command line of the ssh of a terminal, arguments separated by spaces (Linux). The process exists before it is ssh:
/// until `exec` is done `/proc/<pid>/cmdline` is that of this test, or empty. So wait until the program is ssh.
pub fn ssh_cmdline(pid: u32) -> String {
    let t = Instant::now();
    loop {
        let raw = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        let cmd = String::from_utf8_lossy(&raw).replace('\0', " ");
        let program = raw.split(|b| *b == 0).next().unwrap_or_default();
        if program == b"ssh" || program.ends_with(b"/ssh") {
            return cmd;
        }
        assert!(
            t.elapsed() < Duration::from_secs(10),
            "process {pid} did not become ssh, its command line: {cmd:?}"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

pub const READY: &str = "$ ";
pub const T: Duration = Duration::from_secs(30);

pub fn login(svc: &Arc<Service>, host: &str, pw: &str) -> Term {
    let sid = add_server(svc, host, pw);
    let session = connect(svc, &sid, |_| None);
    let (mut t, _) = Term::open(svc, &session);
    t.expect(READY, 0, T);
    t
}
