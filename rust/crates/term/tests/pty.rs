#![allow(clippy::unwrap_used, clippy::expect_used)] // tests: a failure should stop the test
//! A real PTY session against the TEST container sshd-password (D256_SSH_TESTS=1): output, input, Cyrillic, resize and the
//! cost of heavy output (`yes`, `cat` of a big file): wall time and CPU time of the whole process (SSH decryption + parsing).

use d256_ssh::{BoxFut, ConnectParams, Interaction, SshConnection};
use d256_term::{SessionState, Size, TermOptions, TermSession};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn enabled() -> bool {
    let on = std::env::var("D256SHELL_TEST_SSH").is_ok();
    if !on {
        eprintln!("SKIPPED: D256SHELL_TEST_SSH is not set");
    }
    on
}

async fn open(cols: usize, rows: usize) -> (SshConnection, TermSession) {
    let kh = std::env::temp_dir().join(format!("d256-term-kh-{}", std::process::id()));
    let i = Interaction {
        confirm_host_key: Box::new(|_| -> BoxFut<bool> { Box::pin(async { true }) }),
        prompt: Box::new(|_| -> BoxFut<Option<String>> { Box::pin(async { None }) }),
    };
    let p = ConnectParams {
        host: "sshd-password".into(),
        port: 22,
        username: "tester".into(),
        password: Some("testpass".into()),
        known_hosts: kh,
        connect_timeout: Duration::from_secs(10),
        key: None,
        jumps: vec![],
    };
    let conn = SshConnection::connect(p, Arc::new(i)).await.unwrap();
    let opts = TermOptions {
        size: Size { cols, rows },
        ..TermOptions::default()
    };
    let t = TermSession::start(&conn, opts, || {}).await.unwrap();
    (conn, t)
}

fn text(t: &TermSession) -> String {
    t.screen.lock().unwrap().screen_text()
}

async fn wait_for(t: &TermSession, what: &str, max: Duration) -> String {
    let start = Instant::now();
    loop {
        let s = text(t);
        if s.contains(what) {
            return s;
        }
        assert!(start.elapsed() < max, "timeout waiting for {what:?}; screen:\n{s}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// utime + stime of this process in seconds (Linux).
fn cpu_seconds() -> f64 {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let rest = stat.rsplit(')').next().unwrap_or("");
    let f: Vec<&str> = rest.split_whitespace().collect();
    let tick = 100.0; // USER_HZ
    let n = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    (n(11) + n(12)) / tick
}

#[tokio::test(flavor = "multi_thread")]
async fn shell_output_input_cyrillic_and_resize() {
    if !enabled() {
        return;
    }
    let (conn, t) = open(80, 24).await;
    wait_for(&t, "$", Duration::from_secs(10)).await;
    t.send(b"echo sum-$((20+22))\r".to_vec());
    wait_for(&t, "sum-42", Duration::from_secs(5)).await;
    t.send("echo Привет-мир\r".as_bytes().to_vec());
    wait_for(&t, "Привет-мир", Duration::from_secs(5)).await;
    t.resize(Size { cols: 100, rows: 30 });
    t.send(b"stty size\r".to_vec());
    wait_for(&t, "30 100", Duration::from_secs(5)).await;
    t.send(b"exit\r".to_vec());
    let start = Instant::now();
    while t.state() == SessionState::Running {
        assert!(start.elapsed() < Duration::from_secs(5), "the shell did not end");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(t.state(), SessionState::Exited(Some(0)));
    conn.disconnect().await;
}

async fn measure(t: &TermSession, name: &str, command: &str, marker: &str) {
    let (c0, w0) = (cpu_seconds(), Instant::now());
    t.send(format!("{command}; echo {marker}\r").into_bytes());
    // the marker is printed after the command's output; the typed command line also contains it, so look for it at line start
    loop {
        let s = text(t);
        if s.lines().any(|l| l.trim() == marker) {
            break;
        }
        assert!(w0.elapsed() < Duration::from_secs(120), "{name}: timeout");
        tokio::time::sleep(Duration::from_millis(100)).await; // not too often: every look locks the screen
    }
    let (wall, cpu) = (w0.elapsed().as_secs_f64(), cpu_seconds() - c0);
    eprintln!(
        "MEASURE {name}: wall {wall:.2} s, cpu {cpu:.2} s ({:.0} % of one core)",
        100.0 * cpu / wall
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn heavy_output_yes_and_cat_of_a_big_file() {
    if !enabled() {
        return;
    }
    let (conn, t) = open(160, 45).await;
    wait_for(&t, "$", Duration::from_secs(10)).await;
    // 50 MB of `y` lines, and a 50 MB text file in the test container's /tmp
    measure(&t, "yes | head -c 50M", "yes | head -c 50000000", "DONE-YES").await;
    measure(
        &t,
        "make big file",
        "head -c 37000000 /dev/urandom | base64 > /tmp/d256-big.txt; ls -l /tmp/d256-big.txt | wc -l",
        "DONE-MK",
    )
    .await;
    measure(&t, "cat 50 MB text file", "cat /tmp/d256-big.txt", "DONE-CAT").await;
    // the terminal stays usable and the grid size is intact after the flood
    t.send(b"rm -f /tmp/d256-big.txt; echo still-alive\r".to_vec());
    wait_for(&t, "still-alive", Duration::from_secs(10)).await;
    assert_eq!(t.screen.lock().unwrap().size(), Size { cols: 160, rows: 45 });
    t.close();
    conn.disconnect().await;
}

/// The emulator alone, without SSH and without the window: how fast does the grid take `yes` output and a text file.
#[test]
fn emulator_throughput_without_ssh() {
    use d256_term::{Proxy, Screen, Shared};
    let proxy = Proxy::new(Shared::new(|| {}), |_| {});
    let mut screen = Screen::new(
        Size { cols: 160, rows: 45 },
        10_000,
        d256_term::alacritty::vte::ansi::CursorShape::Beam,
        proxy,
    );
    let yes: Vec<u8> = b"y\r\n".repeat(21_845); // ~64 KB
    let t = Instant::now();
    let mut total = 0usize;
    while total < 50_000_000 {
        screen.feed(&yes);
        total += yes.len();
    }
    eprintln!(
        "MEASURE emulator only, yes-like 50 MB: {:.2} s ({:.0} MB/s)",
        t.elapsed().as_secs_f64(),
        total as f64 / 1e6 / t.elapsed().as_secs_f64()
    );
    let line = format!("{:0>158}\r\n", 12345678);
    let text: Vec<u8> = line.as_bytes().repeat(400); // ~64 KB of long lines
    let t = Instant::now();
    let mut total = 0usize;
    while total < 50_000_000 {
        screen.feed(&text);
        total += text.len();
    }
    eprintln!(
        "MEASURE emulator only, long lines 50 MB: {:.2} s ({:.0} MB/s)",
        t.elapsed().as_secs_f64(),
        total as f64 / 1e6 / t.elapsed().as_secs_f64()
    );
}

#[test]
fn emulator_chunk_size_and_attribute_sensitivity() {
    use d256_term::{Proxy, Screen, Shared};
    for (label, prefix, chunk_lines) in [
        ("default attrs, 64 KB chunks", "", 21_845usize),
        ("default attrs, 1 KB chunks", "", 341),
        ("default attrs, 100 B chunks", "", 33),
        ("default attrs, 42 B chunks", "", 14),
        ("default attrs, 3 B chunks", "", 1),
        ("bold green set, 64 KB chunks", "\x1b[1;32m", 21_845),
        ("bg colour set, 64 KB chunks", "\x1b[44m", 21_845),
    ] {
        let proxy = Proxy::new(Shared::new(|| {}), |_| {});
        let mut screen = Screen::new(
            Size { cols: 160, rows: 45 },
            10_000,
            d256_term::alacritty::vte::ansi::CursorShape::Beam,
            proxy,
        );
        screen.feed(prefix.as_bytes());
        let chunk: Vec<u8> = b"y\r\n".repeat(chunk_lines);
        let t = Instant::now();
        let mut total = 0usize;
        while total < 10_000_000 {
            screen.feed(&chunk);
            total += chunk.len();
        }
        eprintln!("MEASURE emulator 10 MB, {label}: {:.2} s", t.elapsed().as_secs_f64());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn full_screen_program_and_application_modes_on_a_real_pty() {
    use d256_term::alacritty::term::TermMode;
    use d256_term::{Mods, TermKey, encode_key};
    if !enabled() {
        return;
    }
    let (conn, t) = open(100, 30).await;
    wait_for(&t, "$", Duration::from_secs(10)).await;

    // `top` is the only full-screen program of the test container (it does not use the alternate screen): cursor addressing,
    // colours and the periodic redraw must work, and `q` must give the shell back
    t.send(b"top\r".to_vec());
    wait_for(&t, "PID", Duration::from_secs(10)).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    t.send(b"q".to_vec());
    tokio::time::sleep(Duration::from_millis(1500)).await;
    t.send(b"echo TOP-OVER\r".to_vec());
    wait_for(&t, "TOP-OVER", Duration::from_secs(10)).await;

    // the alternate screen (less, vim, mc, htop): the main screen comes back untouched
    t.send(
        b"clear; echo MAIN-SCREEN; printf '\\033[?1049h\\033[2J\\033[HALT-SCREEN'; sleep 1; printf '\\033[?1049l'\r"
            .to_vec(),
    );
    let start = Instant::now();
    while !t.screen.lock().unwrap().term().mode().contains(TermMode::ALT_SCREEN) {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "the alternate screen was not entered"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let s = text(&t);
    assert!(s.contains("ALT-SCREEN") && !s.contains("MAIN-SCREEN"), "{s}");
    while t.screen.lock().unwrap().term().mode().contains(TermMode::ALT_SCREEN) {
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "the alternate screen was not left"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let s = text(&t);
    assert!(s.contains("MAIN-SCREEN") && !s.contains("ALT-SCREEN"), "{s}");

    // application cursor keys: the server switches the mode on, the window encodes arrows accordingly, the server sees them
    t.send(
        b"stty -echo -icanon; printf '\\033[?1h'; od -An -tx1 -N6; printf '\\033[?1l'; stty sane; echo MODES-$((40+2))\r"
            .to_vec(),
    );
    let start = Instant::now();
    while !t.screen.lock().unwrap().term().mode().contains(TermMode::APP_CURSOR) {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "application cursor mode was not switched on"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let app = true;
    let none = Mods::default();
    t.send(encode_key(TermKey::Up, none, app)); // ESC O A
    t.send(encode_key(TermKey::Down, none, app)); // ESC O B
    let s = wait_for(&t, "MODES-42", Duration::from_secs(10)).await;
    assert!(
        s.contains("1b 4f 41 1b 4f 42"),
        "the server must see ESC O A ESC O B:\n{s}"
    );
    assert!(!t.screen.lock().unwrap().term().mode().contains(TermMode::APP_CURSOR));

    // Ctrl+C interrupts a running command, Ctrl+D ends the shell
    t.send(b"sleep 100\r".to_vec());
    tokio::time::sleep(Duration::from_millis(300)).await;
    t.send(vec![0x03]);
    t.send(b"echo after-ctrl-c\r".to_vec());
    wait_for(&t, "after-ctrl-c", Duration::from_secs(5)).await;
    t.send(vec![0x04]);
    let start = Instant::now();
    while t.state() == SessionState::Running {
        assert!(start.elapsed() < Duration::from_secs(5), "Ctrl+D did not end the shell");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    conn.disconnect().await;
}
