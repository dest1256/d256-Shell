//! A PTY session running one process (system `ssh`). Output is queued with a byte limit so a runaway
//! `cat` back-pressures the PTY instead of exhausting memory; the UI drains it with [`TermSession::read`].
use super::expect::Expect;
use crate::proctree::ProcessTree;
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Maximum queued, not yet delivered output.
const MAX_QUEUED: usize = 4 * 1024 * 1024;
/// Output delivered per `read` call.
const MAX_CHUNK: usize = 256 * 1024;
/// After the process exited, how long to wait for the PTY reader to drain before reporting the exit.
const EXIT_GRACE: Duration = Duration::from_millis(400);

pub struct TermOptions {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cols: u16,
    pub rows: u16,
    /// Password for the expect fallback (typed once, only when it is safe).
    pub expect_password: Option<String>,
    /// Jump hosts are used: the expect password is typed only at a prompt that names this host (the target).
    pub expect_target: Option<String>,
    /// Start folder (local shells); None = the default.
    pub cwd: Option<PathBuf>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ReadResult {
    Data(Vec<u8>),
    /// Nothing arrived within the timeout.
    Timeout,
    /// The process ended and all output was delivered.
    Exited(i32),
}

#[derive(Default)]
pub(crate) struct Queue {
    chunks: VecDeque<Vec<u8>>,
    bytes: usize,
    reader_done: bool,
    exit: Option<(i32, Instant)>,
    closed: bool,
}

pub(crate) struct Shared {
    q: Mutex<Queue>,
    data_cv: Condvar,
    space_cv: Condvar,
}

/// What [`Shared::try_push`] did.
pub(crate) enum Push {
    Done,
    /// The queue is full: try again a little later.
    Full,
    /// The terminal was closed.
    Closed,
}

impl Shared {
    pub(crate) fn new() -> Arc<Shared> {
        Arc::new(Shared {
            q: Mutex::new(Queue::default()),
            data_cv: Condvar::new(),
            space_cv: Condvar::new(),
        })
    }

    /// Queue output without blocking (for the built-in terminal, which runs on the async runtime).
    pub(crate) fn try_push(&self, data: &[u8]) -> Push {
        let mut q = self.q.lock().expect("lock");
        if q.closed {
            return Push::Closed;
        }
        if q.bytes > MAX_QUEUED {
            return Push::Full;
        }
        q.bytes += data.len();
        q.chunks.push_back(data.to_vec());
        self.data_cv.notify_all();
        Push::Done
    }

    /// The remote side ended: all output is queued and the exit code is known.
    pub(crate) fn finish(&self, code: i32) {
        let mut q = self.q.lock().expect("lock");
        q.reader_done = true;
        q.exit = Some((code, Instant::now()));
        self.data_cv.notify_all();
    }

    pub(crate) fn close(&self) {
        let mut q = self.q.lock().expect("lock");
        q.closed = true;
        self.space_cv.notify_all();
        self.data_cv.notify_all();
    }

    /// Wait up to `timeout` for output or process exit.
    pub(crate) fn read(&self, timeout: Duration) -> ReadResult {
        let deadline = Instant::now() + timeout;
        let mut q = self.q.lock().expect("lock");
        loop {
            if !q.chunks.is_empty() {
                let mut out = Vec::new();
                while let Some(c) = q.chunks.front() {
                    if !out.is_empty() && out.len() + c.len() > MAX_CHUNK {
                        break;
                    }
                    let c = q.chunks.pop_front().expect("front");
                    q.bytes -= c.len();
                    out.extend_from_slice(&c);
                }
                self.space_cv.notify_all();
                return ReadResult::Data(out);
            }
            if let Some((code, at)) = q.exit {
                if q.reader_done || at.elapsed() >= EXIT_GRACE {
                    return ReadResult::Exited(code);
                }
            }
            let now = Instant::now();
            if now >= deadline {
                return ReadResult::Timeout;
            }
            let mut wait = deadline - now;
            if let Some((_, at)) = q.exit {
                wait = wait.min(
                    EXIT_GRACE
                        .saturating_sub(at.elapsed())
                        .max(Duration::from_millis(5)),
                );
            }
            q = self.data_cv.wait_timeout(q, wait).expect("wait").0;
        }
    }
}

/// Is this nothing but the terminal's own answers to questions of the program: the cursor position
/// (`ESC [ row ; col R`), the device attributes (`ESC [ ? … c`) and the focus reports (`ESC [ I`, `ESC [ O`)?
/// ConPTY asks for the cursor position as soon as a terminal starts, before ssh shows its password prompt.
fn is_terminal_report(data: &[u8]) -> bool {
    let mut rest = data;
    while !rest.is_empty() {
        let Some(body) = rest.strip_prefix(b"\x1b[") else {
            return false;
        };
        let Some(end) = body.iter().position(|b| (0x40..=0x7e).contains(b)) else {
            return false;
        };
        let (params, fin) = (&body[..end], body[end]);
        let numbers = |p: &[u8]| p.iter().all(|b| b.is_ascii_digit() || *b == b';');
        let report = match fin {
            b'R' => params.contains(&b';') && numbers(params),
            b'c' => matches!(params.first(), Some(b'?' | b'>')) && numbers(&params[1..]),
            b'I' | b'O' => params.is_empty(),
            _ => false,
        };
        if !report {
            return false;
        }
        rest = &body[end + 1..];
    }
    !data.is_empty()
}

pub struct TermSession {
    shared: Arc<Shared>,
    writer: Mutex<Box<dyn Write + Send>>,
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    killer: Mutex<Box<dyn portable_pty::ChildKiller + Send + Sync>>,
    expect: Arc<Mutex<Option<Expect>>>,
    pid: Option<u32>,
    /// See [`TermSession::own_tree`].
    tree: Mutex<Option<ProcessTree>>,
}

impl TermSession {
    pub fn spawn(o: TermOptions) -> Result<Arc<TermSession>, String> {
        let pty = native_pty_system();
        let pair = pty
            .openpty(PtySize {
                rows: o.rows.max(1),
                cols: o.cols.max(1),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("could not create the pseudo-terminal: {e}"))?;
        let mut cmd = CommandBuilder::new(&o.program);
        for a in &o.args {
            cmd.arg(a);
        }
        if let Some(dir) = &o.cwd {
            cmd.cwd(dir);
        }
        cmd.env("TERM", "xterm-256color");
        for (k, v) in &o.env {
            cmd.env(k, v);
        }
        let mut child: Box<dyn Child + Send + Sync> = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| format!("could not start {}: {e}", o.program.display()))?;
        drop(pair.slave);
        let pid = child.process_id();
        let killer = child.clone_killer();
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| format!("PTY: {e}"))?;
        let writer = pair.master.take_writer().map_err(|e| format!("PTY: {e}"))?;

        let shared = Shared::new();
        let expect = Arc::new(Mutex::new(o.expect_password.as_ref().map(
            |_| match &o.expect_target {
                Some(t) => Expect::new(Instant::now()).for_target_behind_jumps(t),
                None => Expect::new(Instant::now()),
            },
        )));

        let sess = Arc::new(TermSession {
            shared: shared.clone(),
            writer: Mutex::new(writer),
            master: Mutex::new(Some(pair.master)),
            killer: Mutex::new(killer),
            expect: expect.clone(),
            pid,
            tree: Mutex::new(None),
        });

        // Reader: PTY -> queue (blocks while the queue is full: back-pressure).
        {
            let (shared, expect) = (shared.clone(), expect.clone());
            std::thread::spawn(move || {
                let mut buf = vec![0u8; 16 * 1024];
                loop {
                    let n = match reader.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    if let Some(e) = expect.lock().expect("lock").as_mut() {
                        e.on_output(&buf[..n], Instant::now());
                    }
                    let mut q = shared.q.lock().expect("lock");
                    while q.bytes > MAX_QUEUED && !q.closed {
                        q = shared.space_cv.wait(q).expect("wait");
                    }
                    if q.closed {
                        break;
                    }
                    q.bytes += n;
                    q.chunks.push_back(buf[..n].to_vec());
                    shared.data_cv.notify_all();
                }
                let mut q = shared.q.lock().expect("lock");
                q.reader_done = true;
                shared.data_cv.notify_all();
            });
        }
        // Waiter: process exit code.
        {
            let shared = shared.clone();
            std::thread::spawn(move || {
                let code = match child.wait() {
                    Ok(st) => st.exit_code() as i32,
                    Err(_) => -1,
                };
                let mut q = shared.q.lock().expect("lock");
                q.exit = Some((code, Instant::now()));
                shared.data_cv.notify_all();
            });
        }
        // Expect watcher (only for the fallback mode): types the password once when it is safe.
        if let Some(pw) = o.expect_password {
            let weak = Arc::downgrade(&sess);
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_millis(40));
                let Some(s) = weak.upgrade() else { return };
                let mut g = s.expect.lock().expect("lock");
                let Some(e) = g.as_mut() else { return };
                let now = Instant::now();
                if e.is_finished(now) {
                    return;
                }
                if e.should_inject(now) {
                    e.mark_injected();
                    drop(g);
                    let _ = s.write_raw(format!("{pw}\r").as_bytes());
                    return;
                }
            });
        }
        Ok(sess)
    }

    /// End with the session whatever its process starts too (the `ssh -W` of a jump host). For `ssh` only, and to be
    /// called right after the start; a local shell is left alone, what the user starts from it outlives the tab.
    pub fn own_tree(&self) {
        *self.tree.lock().expect("lock") = self.pid.and_then(ProcessTree::of);
    }

    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    fn write_raw(&self, data: &[u8]) -> std::io::Result<()> {
        let mut w = self.writer.lock().expect("lock");
        w.write_all(data)?;
        w.flush()
    }

    /// Input from the terminal window, forwarded unchanged. What the user types disables the expect fallback for
    /// good; the answers the terminal gives by itself (see [`is_terminal_report`]) do not.
    pub fn write(&self, data: &[u8]) -> std::io::Result<()> {
        if !is_terminal_report(data) {
            if let Some(e) = self.expect.lock().expect("lock").as_mut() {
                e.on_user_input();
            }
        }
        self.write_raw(data)
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<(), String> {
        match self.master.lock().expect("lock").as_ref() {
            Some(m) => m
                .resize(PtySize {
                    rows: rows.max(1),
                    cols: cols.max(1),
                    pixel_width: 0,
                    pixel_height: 0,
                })
                .map_err(|e| e.to_string()),
            None => Err("session closed".into()),
        }
    }

    /// Wait up to `timeout` for output or process exit.
    pub fn read(&self, timeout: Duration) -> ReadResult {
        self.shared.read(timeout)
    }

    /// Kill the process and close the PTY (ConPTY closing also ends the console process tree).
    pub fn close(&self) {
        let _ = self.killer.lock().expect("lock").kill();
        self.tree.lock().expect("lock").take(); // what it started goes with it
        self.master.lock().expect("lock").take();
        let mut q = self.shared.q.lock().expect("lock");
        q.closed = true;
        self.shared.space_cv.notify_all();
        self.shared.data_cv.notify_all();
    }
}

impl Drop for TermSession {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod report_tests {
    use super::is_terminal_report;

    #[test]
    fn answers_of_the_terminal_are_not_typing() {
        for a in [
            &b"\x1b[1;1R"[..],
            b"\x1b[24;80R",
            b"\x1b[?1;2c",
            b"\x1b[>0;276;0c",
            b"\x1b[I",
            b"\x1b[O",
            b"\x1b[1;1R\x1b[?1;2c",
        ] {
            assert!(is_terminal_report(a), "{a:?}");
        }
        // keys, text, and an answer followed by typed text
        for t in [
            &b""[..],
            b"a",
            b"\r",
            b"\x1b",
            b"\x1b[A",
            b"\x1b[R",
            b"\x1bOR",
            b"\x1b[3~",
            b"\x1b[1;1Ra",
            b"x\x1b[1;1R",
        ] {
            assert!(!is_terminal_report(t), "{t:?}");
        }
    }
}

/// ConPTY is created with `PSEUDOCONSOLE_INHERIT_CURSOR` (portable-pty): it asks the terminal where the cursor is and
/// shows the output of the process only after the answer. Whoever reads a session has to answer, as xterm.js does.
#[cfg(all(test, windows))]
mod conpty_tests {
    use super::*;

    fn escaped(b: &[u8]) -> String {
        b.escape_ascii().to_string()
    }

    fn run(program: &str, args: &[&str], needle: &str) {
        let s = TermSession::spawn(TermOptions {
            program: program.into(),
            args: args.iter().map(|a| a.to_string()).collect(),
            env: vec![],
            cols: 100,
            rows: 30,
            expect_password: None,
            expect_target: None,
            cwd: None,
        })
        .unwrap();
        let mut out = Vec::new();
        let gather = |out: &mut Vec<u8>, time: Duration, needle: &str| {
            let t = Instant::now();
            while t.elapsed() < time && !String::from_utf8_lossy(out).contains(needle) {
                match s.read(Duration::from_millis(100)) {
                    ReadResult::Data(d) => out.extend(d),
                    ReadResult::Timeout => {}
                    ReadResult::Exited(_) => break,
                }
            }
        };
        gather(&mut out, Duration::from_secs(2), needle);
        eprintln!("{program}: without an answer: {}", escaped(&out));
        assert!(
            out.windows(4).any(|w| w == b"\x1b[6n"),
            "{program}: no question about the cursor: {}",
            escaped(&out)
        );
        s.write(b"\x1b[1;1R").unwrap();
        gather(&mut out, Duration::from_secs(20), needle);
        eprintln!("{program}: after the answer: {}", escaped(&out));
        assert!(
            String::from_utf8_lossy(&out).contains(needle),
            "{program}: no output after the answer: {}",
            escaped(&out)
        );
    }

    #[test]
    fn conpty_asks_for_the_cursor_and_shows_the_output_after_the_answer() {
        run("cmd.exe", &["/c", "echo d256-conpty"], "d256-conpty");
        let ssh = std::path::PathBuf::from(std::env::var("SystemRoot").unwrap())
            .join("System32\\OpenSSH\\ssh.exe");
        if ssh.exists() {
            run(ssh.to_str().unwrap(), &["-V"], "OpenSSH_");
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn sh(script: &str) -> Arc<TermSession> {
        TermSession::spawn(TermOptions {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
            env: vec![],
            cols: 80,
            rows: 24,
            expect_password: None,
            expect_target: None,
            cwd: None,
        })
        .unwrap()
    }

    fn collect(s: &TermSession, max: Duration) -> (Vec<u8>, Option<i32>) {
        let t = Instant::now();
        let mut out = Vec::new();
        while t.elapsed() < max {
            match s.read(Duration::from_millis(200)) {
                ReadResult::Data(d) => out.extend(d),
                ReadResult::Timeout => {}
                ReadResult::Exited(c) => return (out, Some(c)),
            }
        }
        (out, None)
    }

    #[test]
    fn output_and_exit_code() {
        let s = sh("echo hello; exit 3");
        let (out, code) = collect(&s, Duration::from_secs(5));
        assert!(String::from_utf8_lossy(&out).contains("hello"));
        assert_eq!(code, Some(3));
    }

    #[test]
    fn input_is_forwarded_unchanged() {
        let s = sh("read x; echo got:$x");
        s.write(b"abc\r").unwrap();
        let (out, code) = collect(&s, Duration::from_secs(5));
        assert!(
            String::from_utf8_lossy(&out).contains("got:abc"),
            "{:?}",
            String::from_utf8_lossy(&out)
        );
        assert_eq!(code, Some(0));
    }

    #[test]
    fn resize_reaches_the_process() {
        let s = sh("sleep 0.5; stty size");
        s.resize(100, 30).unwrap();
        let (out, _) = collect(&s, Duration::from_secs(5));
        assert!(
            String::from_utf8_lossy(&out).contains("30 100"),
            "{:?}",
            String::from_utf8_lossy(&out)
        );
    }

    #[test]
    fn close_kills_the_process() {
        let s = sh("sleep 60");
        let pid = s.pid().unwrap() as i32;
        std::thread::sleep(Duration::from_millis(200));
        assert!(std::path::Path::new(&format!("/proc/{pid}")).exists());
        s.close();
        for _ in 0..50 {
            if !std::path::Path::new(&format!("/proc/{pid}")).exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("process {pid} survived close()");
    }

    #[test]
    fn utf8_passes_through_untouched() {
        let s = sh("printf 'ключ-✓-🙂\\n'");
        let (out, _) = collect(&s, Duration::from_secs(5));
        assert!(String::from_utf8_lossy(&out).contains("ключ-✓-🙂"));
    }

    #[test]
    fn large_output_is_back_pressured_and_complete() {
        // 20 MB through a 4 MB queue: nothing may be lost
        let s = sh("head -c 20000000 /dev/zero | tr '\\0' 'a'");
        let t = Instant::now();
        let mut total = 0usize;
        loop {
            match s.read(Duration::from_millis(500)) {
                ReadResult::Data(d) => total += d.iter().filter(|b| **b == b'a').count(),
                ReadResult::Exited(_) => break,
                ReadResult::Timeout => {}
            }
            assert!(t.elapsed() < Duration::from_secs(60), "too slow");
        }
        assert_eq!(total, 20_000_000);
    }

    #[test]
    fn expect_fallback_types_password_only_once_and_only_untouched() {
        // A tiny "server" that asks twice; the fallback must answer the first prompt only.
        let s = TermSession::spawn(TermOptions {
            program: "/bin/sh".into(),
            // echo off (like ssh does for passwords); the second prompt waits 1 s for any input
            args: vec!["-c".into(), "stty -echo; printf \"user@h's password: \"; read -r a; echo \"first:$a\"; printf \"user@h's password: \"; read -t 1 b; echo \"second:[$b]\"".into()],
            env: vec![],
            cols: 80,
            rows: 24,
            expect_password: Some("s3cret".into()),
            expect_target: None,
            cwd: None,
        })
        .unwrap();
        let (out, _) = collect(&s, Duration::from_secs(6));
        let text = String::from_utf8_lossy(&out).to_string();
        assert!(text.contains("first:s3cret"), "{text:?}");
        assert!(
            text.contains("second:[]"),
            "typed again at the second prompt: {text:?}"
        );
        assert_eq!(
            text.matches("s3cret").count(),
            1,
            "typed more than once: {text:?}"
        );
    }

    #[test]
    fn the_answers_of_the_terminal_leave_the_expect_fallback_on() {
        // ConPTY (and BusyBox) ask for the cursor before the password prompt; xterm.js answers by itself
        let s = TermSession::spawn(TermOptions {
            program: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                "stty raw -echo; dd bs=1 count=6 >/dev/null 2>&1; stty -raw -echo; printf \"user@h's password: \"; read -r a; echo \"got:$a\"".into(),
            ],
            env: vec![],
            cols: 80,
            rows: 24,
            expect_password: Some("s3cret".into()),
            expect_target: None,
            cwd: None,
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        s.write(b"\x1b[1;1R").unwrap();
        let (out, _) = collect(&s, Duration::from_secs(6));
        let text = String::from_utf8_lossy(&out).to_string();
        assert!(text.contains("got:s3cret"), "{text:?}");
    }

    #[test]
    fn expect_fallback_is_disabled_after_user_input() {
        let s = TermSession::spawn(TermOptions {
            program: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                "sleep 0.3; printf \"Password: \"; sleep 1.5; echo done".into(),
            ],
            env: vec![],
            cols: 80,
            rows: 24,
            expect_password: Some("s3cret".into()),
            expect_target: None,
            cwd: None,
        })
        .unwrap();
        s.write(b" ").unwrap(); // the user typed something before the prompt
        let (out, _) = collect(&s, Duration::from_secs(6));
        assert!(!String::from_utf8_lossy(&out).contains("s3cret"));
    }
}
