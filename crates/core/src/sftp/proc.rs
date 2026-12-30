//! SFTP through the system OpenSSH: `ssh -s … host sftp` as a child process whose stdin/stdout carry the SFTP
//! protocol. The process is bridged to an in-memory duplex stream by two plain threads (std::process: no extra tokio
//! feature needed). Nothing secret is on the command line; a password reaches ssh only through askpass.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

use crate::proctree::ProcessTree;
use crate::terminal::askpass::AskpassServer;

pub struct ProcSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

/// Owner of the child process: ends it (and removes a staged key) when dropped.
pub struct ProcGuard {
    child: Arc<Mutex<Child>>,
    dead: Arc<AtomicBool>,
    stderr: Arc<Mutex<String>>,
    _askpass: Option<AskpassServer>,
    cleanup: Option<PathBuf>,
    /// The `ssh` and what it starts (the `ssh -W` of a jump host).
    tree: Mutex<Option<ProcessTree>>,
}

/// Lets the askpass server end the process when the user refuses to answer.
#[derive(Clone)]
pub struct Killer(
    Arc<Mutex<Option<Arc<Mutex<Child>>>>>,
    Arc<AtomicBool>,
    Arc<AtomicBool>,
    Arc<AtomicBool>,
);

impl Killer {
    pub fn new() -> Killer {
        Killer(
            Arc::new(Mutex::new(None)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        )
    }
    /// Set by the askpass handler when ssh asked again after the saved password was refused.
    pub fn rejected_flag(&self) -> Arc<AtomicBool> {
        self.2.clone()
    }
    /// Set when ssh fell back to a password prompt after the key of a server without a saved password was refused.
    pub fn key_refused_flag(&self) -> Arc<AtomicBool> {
        self.3.clone()
    }
    pub fn key_refused(&self) -> bool {
        self.3.load(Ordering::SeqCst)
    }
    pub fn saved_password_rejected(&self) -> bool {
        self.2.load(Ordering::SeqCst)
    }
    /// Was the process ended by [`Killer::kill`] (the user refused a question)?
    pub fn was_killed(&self) -> bool {
        self.1.load(Ordering::SeqCst)
    }
    pub fn kill(&self) {
        self.1.store(true, Ordering::SeqCst);
        if let Some(c) = self.0.lock().expect("lock").as_ref() {
            let _ = c.lock().expect("lock").kill();
        }
    }
}

impl Default for Killer {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcGuard {
    pub fn is_dead(&self) -> bool {
        self.dead.load(Ordering::SeqCst)
    }
    /// The last words of ssh on its error output (host key refused, permission denied …).
    pub fn stderr_tail(&self) -> String {
        self.stderr.lock().expect("lock").trim().to_owned()
    }
    pub fn attach(&mut self, askpass: Option<AskpassServer>, cleanup: Option<PathBuf>) {
        self._askpass = askpass;
        self.cleanup = cleanup;
    }
    pub fn kill(&self) {
        let mut c = self.child.lock().expect("lock");
        let _ = c.kill();
        let _ = c.wait();
        self.tree.lock().expect("lock").take();
        self.dead.store(true, Ordering::SeqCst);
    }
}

impl Drop for ProcGuard {
    fn drop(&mut self) {
        self.kill();
        if let Some(d) = self.cleanup.take() {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}

/// The system `ssh` of a connection that shares its login: how to run a command over that login and no other one.
#[derive(Clone)]
pub struct Shared {
    program: std::path::PathBuf,
    /// Up to and including the host.
    args: Vec<String>,
}

impl Shared {
    /// From the arguments of the SFTP process (`… -s -- host sftp`). The command only rides on the shared connection:
    /// without it `ssh` would connect by itself, and the proxy command that fails at once keeps it from that.
    pub fn from_sftp(program: &std::path::Path, args: &[String]) -> Option<Shared> {
        let n = args.len();
        if n < 4 || args[n - 4] != "-s" || args[n - 3] != "--" {
            return None;
        }
        let mut out = args[..n - 4].to_vec();
        crate::terminal::args::set_options(
            &mut out,
            &[
                ("ControlMaster", "no"),
                ("ProxyCommand", "false"),
                ("BatchMode", "yes"),
            ],
        );
        out.extend(["--".to_string(), args[n - 2].clone()]);
        Some(Shared {
            program: program.to_path_buf(),
            args: out,
        })
    }

    /// The process that runs `command` on the server, its input and output piped.
    pub fn command(&self, command: &str) -> Command {
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.args)
            .arg(command)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        cmd
    }
}

pub fn spawn(
    rt: &tokio::runtime::Handle,
    spec: ProcSpec,
    killer: &Killer,
) -> Result<(DuplexStream, ProcGuard), String> {
    let mut cmd = Command::new(&spec.program);
    cmd.args(&spec.args)
        .envs(spec.env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", spec.program.display()))?;
    let tree = ProcessTree::of(child.id()); // at once: before it can start a child of its own
    let mut stdin = child.stdin.take().ok_or("no stdin")?;
    let mut stdout = child.stdout.take().ok_or("no stdout")?;
    let mut stderr = child.stderr.take().ok_or("no stderr")?;
    let child = Arc::new(Mutex::new(child));
    *killer.0.lock().expect("lock") = Some(child.clone());
    let dead = Arc::new(AtomicBool::new(false));
    let err_text = Arc::new(Mutex::new(String::new()));

    let (a, b) = tokio::io::duplex(256 * 1024);
    let (mut br, mut bw) = tokio::io::split(b);

    // ssh -> sftp client
    {
        let (h, dead) = (rt.clone(), dead.clone());
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                match stdout.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if h.block_on(bw.write_all(&buf[..n])).is_err() {
                            break;
                        }
                    }
                }
            }
            dead.store(true, Ordering::SeqCst);
            let _ = h.block_on(bw.shutdown());
        });
    }
    // sftp client -> ssh
    {
        let h = rt.clone();
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                match h.block_on(br.read(&mut buf)) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if stdin
                            .write_all(&buf[..n])
                            .and_then(|_| stdin.flush())
                            .is_err()
                        {
                            break;
                        }
                    }
                }
            }
            // dropping stdin lets ssh end
        });
    }
    // ssh's own messages (the last 2 KB)
    {
        let t = err_text.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 1024];
            while let Ok(n) = stderr.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let mut g = t.lock().expect("lock");
                g.push_str(&String::from_utf8_lossy(&buf[..n]));
                if g.len() > 2048 {
                    let cut = g.len() - 2048;
                    let cut = (cut..g.len()).find(|i| g.is_char_boundary(*i)).unwrap_or(0);
                    g.drain(..cut);
                }
            }
        });
    }
    Ok((
        a,
        ProcGuard {
            child,
            dead,
            stderr: err_text,
            _askpass: None,
            cleanup: None,
            tree: Mutex::new(tree),
        },
    ))
}
