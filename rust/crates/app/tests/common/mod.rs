//! Shared by the OpenSSH tests of the app crate: a rig that runs the real `ssh` on a PTY the way the application does.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use d256_core::sshargs::SshArgs;
use d256_core::sshconf::OpenSshTarget;
use d256_ssh::askpass::AskHandler;
use d256_ssh::openssh::{self, LaunchInput, PasswordMode};
use d256_ssh::{AuthPrompt, BoxFut, ConnectParams, Interaction, PromptKind, SshConnection};
use d256_term::{ProcessSpec, Size, TermOptions, TermSession};
use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

pub const PASS: &str = "testpass";
pub const EXE: &str = env!("CARGO_BIN_EXE_d256shell");

pub fn enabled() -> bool {
    let on = std::env::var("D256SHELL_TEST_SSH").is_ok();
    if !on {
        eprintln!("SKIPPED: D256SHELL_TEST_SSH is not set");
    }
    on
}

pub fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("d256-ossh-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

pub fn totp_now() -> String {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        / 30;
    let key = [0x48u8, 0x65, 0x6c, 0x6c, 0x6f, 0x21, 0xde, 0xad, 0xbe, 0xef]; // base32 JBSWY3DPEHPK3PXP
    let mut mac = <Hmac<Sha1> as KeyInit>::new_from_slice(&key).unwrap();
    mac.update(&t.to_be_bytes());
    let h = mac.finalize().into_bytes();
    let o = (h[19] & 0xf) as usize;
    let code = ((h[o] as u32 & 0x7f) << 24) | ((h[o + 1] as u32) << 16) | ((h[o + 2] as u32) << 8) | h[o + 3] as u32;
    format!("{:06}", code % 1_000_000)
}

/// What the "user interface" saw and answers: password for password prompts, the TOTP for code prompts.
pub struct Ui {
    pub asked: Mutex<Vec<String>>,
    pub code: bool,
    pub cancel: bool,
}

pub fn handler(ui: Arc<Ui>) -> AskHandler {
    Arc::new(move |p: String| {
        let ui = ui.clone();
        Box::pin(async move {
            ui.asked.lock().unwrap().push(p.clone());
            if ui.cancel {
                return None;
            }
            match d256_core::prompt::classify(&p) {
                PromptKind::Password => Some(Zeroizing::new(PASS.to_owned())),
                _ if ui.code && p.to_lowercase().contains("verification") => Some(Zeroizing::new(totp_now())),
                _ => None,
            }
        })
    })
}

pub fn wait_for(s: &TermSession, what: &str, f: impl Fn(&str) -> bool) -> String {
    let t = Instant::now();
    loop {
        let text = s.screen.lock().unwrap().screen_text();
        if f(&text) {
            return text;
        }
        assert!(
            t.elapsed() < Duration::from_secs(25),
            "timeout waiting for {what}; screen:\n{text}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub struct Rig {
    pub rt: tokio::runtime::Runtime,
    pub dir: PathBuf,
    pub kh: PathBuf,
    pub client: openssh::OpenSsh,
}

pub fn rig(name: &str) -> Option<Rig> {
    make_rig(name, None)
}

/// The rig with an OLD OpenSSH client (`D256_OLD_SSH_DIR/bin/ssh`, see tools/oldssh.sh); `None` (skipped) without it.
pub fn rig_old(name: &str) -> Option<Rig> {
    let dir = std::env::var("D256_OLD_SSH_DIR").ok().filter(|d| !d.is_empty());
    if dir.is_none() {
        eprintln!("SKIPPED: D256_OLD_SSH_DIR is not set (tools/oldssh.sh)");
    }
    make_rig(name, Some(format!("{}/bin/ssh", dir?)))
}

fn make_rig(name: &str, ssh: Option<String>) -> Option<Rig> {
    if !enabled() {
        return None;
    }
    let client = match openssh::probe(ssh.as_deref(), Path::new("/nonexistent")) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("SKIPPED: {e}");
            return None;
        }
    };
    let dir = tmp(name);
    let kh = dir.join("known hosts");
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    Some(Rig { rt, dir, kh, client })
}

/// What a test wants from [`Rig::start_with`].
pub struct Opts<'a> {
    pub host: &'a str,
    pub mode: PasswordMode,
    /// Extra ssh arguments (`-J ...`).
    pub args: &'a str,
    /// Private key file of the host entry.
    pub key: Option<String>,
    pub ascii_paths: bool,
}

impl<'a> Opts<'a> {
    pub fn new(host: &'a str) -> Self {
        Self {
            host,
            mode: PasswordMode::Askpass,
            args: "",
            key: None,
            ascii_paths: false,
        }
    }
}

impl Rig {
    pub fn start(&self, host: &str, ui: Arc<Ui>) -> TermSession {
        self.start_with(&Opts::new(host), ui).0
    }

    /// Preflight like the application does (the passwords typed for jump hosts are kept), then start `ssh` on a PTY.
    /// Returns the session and how many times the preflight asked the user for a password.
    pub fn start_with(&self, o: &Opts<'_>, ui: Arc<Ui>) -> (TermSession, usize) {
        let (kh, run) = (self.kh.clone(), self.dir.join("run"));
        let pre_asked = Arc::new(Mutex::new(0usize));
        let pa = pre_asked.clone();
        let i = Interaction {
            confirm_host_key: Box::new(|_| -> BoxFut<bool> { Box::pin(async { true }) }),
            prompt: Box::new(move |p: AuthPrompt| -> BoxFut<Option<String>> {
                let a = (p.kind == PromptKind::Password).then(|| {
                    *pa.lock().unwrap() += 1;
                    PASS.to_owned()
                });
                Box::pin(async move { a })
            }),
        };
        let args = SshArgs::parse(o.args).unwrap();
        let p = ConnectParams {
            host: o.host.into(),
            port: 22,
            username: "tester".into(),
            password: None,
            known_hosts: kh.clone(),
            connect_timeout: Duration::from_secs(10),
            key: None,
            jumps: args.jumps.clone(),
        };
        let secrets = self
            .rt
            .block_on(SshConnection::check_host_keys(p, Arc::new(i)))
            .unwrap();
        let target = OpenSshTarget {
            user: "tester".into(),
            host: o.host.into(),
            port: 22,
            key_path: o.key.clone(),
            known_hosts: kh.to_string_lossy().into_owned(),
            control: None,
        };
        let _g = self.rt.enter();
        let l = openssh::launch(&LaunchInput {
            client: &self.client,
            target: &target,
            args: &args,
            run_dir: &run,
            exe: Path::new(EXE),
            mode: o.mode,
            ask: handler(ui),
            hop_secrets: Some(secrets.clone()),
            ascii_paths: o.ascii_paths,
        })
        .unwrap();
        let expect: Option<d256_term::ExpectSource> = (l.mode == PasswordMode::Expect).then(|| {
            Box::new(openssh::expect_source(
                Some(Zeroizing::new(PASS.to_owned())),
                format!("tester@{}", o.host),
                Some(secrets.clone()),
            )) as d256_term::ExpectSource
        });
        let s = TermSession::start_process(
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
        let n = *pre_asked.lock().unwrap();
        (s, n)
    }
}

/// `/proc/<pid>/{cmdline,environ}` of every process whose command line mentions `needle`.
#[cfg(target_os = "linux")]
pub fn proc_texts(needle: &str) -> Vec<(String, String, String)> {
    let mut v = Vec::new();
    for e in std::fs::read_dir("/proc").unwrap().flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else {
            continue;
        };
        let cmd = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        let cmd = String::from_utf8_lossy(&cmd).replace('\0', " ");
        if cmd.contains(needle) {
            let env = std::fs::read(format!("/proc/{pid}/environ")).unwrap_or_default();
            v.push((pid.to_string(), cmd, String::from_utf8_lossy(&env).replace('\0', "\n")));
        }
    }
    v
}
