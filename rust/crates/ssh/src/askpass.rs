//! The askpass bridge (Stage 5 d): how the OpenSSH `ssh` program gets a password or a code from the user interface.
//!
//! `ssh` is started with `SSH_ASKPASS=<our exe>` and `SSH_ASKPASS_REQUIRE=force`; for every question it runs that program
//! with the prompt text as the only argument and reads the answer from its stdout. Our exe sees the environment variable
//! [`ENV_ENDPOINT`] (its "key": an ordinary start never has it), connects to the bridge and asks. The secret travels only
//! over a local socket (a Unix socket `0600` in a `0700` folder; a named pipe on Windows) and the stdout of the helper:
//! never through the environment, the command line or a file. The environment holds the address of the socket and a
//! random token, which are useless without the socket and the same user.
//!
//! The token is one per `ssh` process (a login can ask several times: password, then code), the bridge is closed when
//! the process ends. A request with a wrong token gets no answer.

use crate::connect::BoxFut;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use zeroize::Zeroizing;

/// Environment variable with the address of the socket; its presence turns our exe into the askpass helper.
pub const ENV_ENDPOINT: &str = "D256_ASKPASS_ENDPOINT";
/// Environment variable with the random token of the session.
pub const ENV_TOKEN: &str = "D256_ASKPASS_TOKEN";
const MAGIC: &str = "D256ASK1";
const IO_TIMEOUT: Duration = Duration::from_secs(5);
/// A prompt is text from a server: bounded, so a hostile server cannot make the helper or the bridge allocate a lot.
const MAX_PROMPT: usize = 4096;
/// Nobody types a password this long.
const MAX_SECRET: usize = 4096;

/// Answers a question of `ssh` (the prompt text); `None` = the user cancelled.
pub type AskHandler = Arc<dyn Fn(String) -> BoxFut<Option<Zeroizing<String>>> + Send + Sync>;

fn same(a: &[u8], b: &[u8]) -> bool {
    // constant time for equal lengths
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

fn random_hex(n: usize) -> io::Result<String> {
    let mut b = vec![0u8; n];
    getrandom::fill(&mut b).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// The path to give to `SSH_ASKPASS`. On Windows the 8.3 short path (OpenSSH starts the program through a command line that
/// does not survive spaces; this is what the old version did). With `ascii_only` a path that is still not ASCII (short
/// names are often off on drives other than `C:`) gets a copy of the exe in a private temporary folder, which is returned
/// to be kept until `ssh` has ended.
pub fn program_path(exe: &Path, ascii_only: bool) -> io::Result<(String, Option<d256_core::sshconf::PrivateTemp>)> {
    #[cfg(windows)]
    let shown = short_path(exe).unwrap_or_else(|| exe.to_string_lossy().into_owned());
    #[cfg(not(windows))]
    let shown = exe.to_string_lossy().into_owned();
    if !ascii_only || shown.is_ascii() {
        return Ok((shown, None));
    }
    let tmp = d256_core::sshconf::PrivateTemp::new()?;
    let name = if cfg!(windows) {
        "d256shell-askpass.exe"
    } else {
        "d256shell-askpass"
    };
    let to = tmp.copy_in(exe, name)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok((to.to_string_lossy().into_owned(), Some(tmp)))
}

#[cfg(windows)]
fn short_path(p: &Path) -> Option<String> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;
    let wide: Vec<u16> = p.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut buf = vec![0u16; 1024];
    // SAFETY: `wide` is NUL-terminated and `buf` is a writable buffer of the length given.
    #[allow(unsafe_code)]
    let n = unsafe { GetShortPathNameW(wide.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return None;
    }
    Some(std::ffi::OsString::from_wide(&buf[..n]).to_string_lossy().into_owned())
}

/// Server side: lives as long as the `ssh` process it serves.
pub struct AskpassBridge {
    endpoint: String,
    token: String,
    task: tokio::task::JoinHandle<()>,
    cleanup: Option<std::path::PathBuf>,
}

impl AskpassBridge {
    /// Start listening. `run_dir` is `data\run`.
    pub fn start(run_dir: &Path, handler: AskHandler) -> io::Result<Self> {
        let token = random_hex(24)?;
        let id = random_hex(8)?;
        #[cfg(unix)]
        let (endpoint, task, cleanup) = unix::serve(run_dir, &id, token.clone(), handler)?;
        #[cfg(windows)]
        let (endpoint, task, cleanup) = windows::serve(run_dir, &id, token.clone(), handler)?;
        Ok(Self {
            endpoint,
            token,
            task,
            cleanup,
        })
    }

    /// The environment for `ssh`: our exe as the askpass program and what it needs to find the bridge.
    pub fn env(&self, program: &str) -> Vec<(String, String)> {
        vec![
            ("SSH_ASKPASS".into(), program.to_owned()),
            ("SSH_ASKPASS_REQUIRE".into(), "force".into()),
            (ENV_ENDPOINT.into(), self.endpoint.clone()),
            (ENV_TOKEN.into(), self.token.clone()),
            // old OpenSSH versions use the program only when DISPLAY is set
            (
                "DISPLAY".into(),
                std::env::var("DISPLAY").unwrap_or_else(|_| ":0".into()),
            ),
        ]
    }
}

impl Drop for AskpassBridge {
    fn drop(&mut self) {
        self.task.abort();
        if let Some(p) = &self.cleanup {
            let _ = std::fs::remove_file(p);
            if let Some(d) = p.parent().filter(|d| {
                d.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("d256shell-"))
            }) {
                let _ = std::fs::remove_dir(d);
            }
        }
    }
}

/// Read the request of a helper: `MAGIC \n token \n prompt \n`; the prompt has its newlines replaced by `\u{1}`.
async fn serve_one<S>(mut s: S, token: &str, handler: &AskHandler)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    let work = async {
        let mut r = BufReader::new((&mut s).take((MAX_PROMPT + 256) as u64));
        let mut line = String::new();
        let mut get = async |line: &mut String| -> io::Result<()> {
            line.clear();
            r.read_line(line).await?;
            Ok(())
        };
        get(&mut line).await.ok()?;
        if line.trim_end() != MAGIC {
            return None;
        }
        get(&mut line).await.ok()?;
        if !same(line.trim_end().as_bytes(), token.as_bytes()) {
            return None; // wrong token: no answer at all
        }
        get(&mut line).await.ok()?;
        let prompt = line.trim_end_matches(['\r', '\n']).replace('\u{1}', "\n");
        Some(prompt)
    };
    let Some(prompt) = tokio::time::timeout(IO_TIMEOUT, work).await.ok().flatten() else {
        return;
    };
    let answer = handler(prompt).await;
    let _ = match answer {
        Some(a) if a.len() <= MAX_SECRET && !a.contains(['\n', '\r']) => {
            let mut out = Zeroizing::new(Vec::with_capacity(a.len() + 4));
            out.extend_from_slice(b"OK\n");
            out.extend_from_slice(a.as_bytes());
            out.push(b'\n');
            s.write_all(&out).await
        }
        _ => s.write_all(b"NO\n").await,
    };
    let _ = s.shutdown().await;
}

/// Client side (the helper, run by `ssh`): ask the bridge, print the answer to stdout. Returns the process exit code
/// (0 = answered; 1 = no answer: `ssh` then treats the attempt as cancelled).
pub fn run_helper(prompt: &str) -> i32 {
    let (Ok(ep), Ok(token)) = (std::env::var(ENV_ENDPOINT), std::env::var(ENV_TOKEN)) else {
        return 2;
    };
    match ask(&ep, &token, prompt) {
        Some(secret) => {
            let mut out = io::stdout().lock();
            if out.write_all(secret.as_bytes()).is_err() || out.write_all(b"\n").is_err() || out.flush().is_err() {
                return 1;
            }
            0
        }
        None => 1,
    }
}

/// One request; `None` = refused, cancelled or not reachable.
pub fn ask(endpoint: &str, token: &str, prompt: &str) -> Option<Zeroizing<String>> {
    let mut s = connect_client(endpoint).ok()?;
    let mut p: String = prompt.replace(['\r', '\n'], "\u{1}");
    p.truncate(p.floor_char_boundary(MAX_PROMPT));
    s.write_all(format!("{MAGIC}\n{token}\n{p}\n").as_bytes()).ok()?;
    let mut r = BufReader::new((&mut s).take((MAX_SECRET + 16) as u64));
    let mut status = String::new();
    r.read_line(&mut status).ok()?;
    if status.trim_end() != "OK" {
        return None;
    }
    let mut secret = Zeroizing::new(String::new());
    r.read_line(&mut secret).ok()?;
    while secret.ends_with(['\n', '\r']) {
        secret.pop();
    }
    Some(secret)
}

#[cfg(unix)]
fn connect_client(endpoint: &str) -> io::Result<std::os::unix::net::UnixStream> {
    let s = std::os::unix::net::UnixStream::connect(endpoint)?;
    s.set_read_timeout(Some(Duration::from_secs(600)))?; // the user may think for a while
    s.set_write_timeout(Some(IO_TIMEOUT))?;
    Ok(s)
}

#[cfg(windows)]
fn connect_client(endpoint: &str) -> io::Result<std::fs::File> {
    std::fs::OpenOptions::new().read(true).write(true).open(endpoint)
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use tokio::net::UnixListener;

    /// `sun_path` is about 104 bytes; longer data folders get a short private folder in the temporary directory.
    const MAX_SOCKET_PATH: usize = 100;

    type Served = (String, tokio::task::JoinHandle<()>, Option<std::path::PathBuf>);

    pub(super) fn serve(run_dir: &Path, id: &str, token: String, handler: AskHandler) -> io::Result<Served> {
        d256_core::paths::create_private_dir(run_dir)?;
        let mut dir = run_dir.to_path_buf();
        if dir.join(format!("ap-{id}.sock")).as_os_str().len() > MAX_SOCKET_PATH {
            dir = std::env::temp_dir().join(format!("d256shell-{}", super::random_hex(8)?));
            std::fs::create_dir(&dir)?; // fails if it exists: nobody can have prepared it
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
        }
        let path = dir.join(format!("ap-{id}.sock"));
        let listener = UnixListener::bind(&path)?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        let task = tokio::spawn(async move {
            loop {
                let Ok((s, _)) = listener.accept().await else { break };
                let (token, handler) = (token.clone(), handler.clone());
                tokio::spawn(async move { serve_one(s, &token, &handler).await });
            }
        });
        Ok((path.to_string_lossy().into_owned(), task, Some(path)))
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use tokio::net::windows::named_pipe::ServerOptions;

    type Served = (String, tokio::task::JoinHandle<()>, Option<std::path::PathBuf>);

    pub(super) fn serve(_run_dir: &Path, id: &str, token: String, handler: AskHandler) -> io::Result<Served> {
        let name = format!(r"\\.\pipe\d256shell-askpass-{id}");
        let mut server = ServerOptions::new()
            .first_pipe_instance(true)
            .reject_remote_clients(true)
            .create(&name)?;
        let n2 = name.clone();
        let task = tokio::spawn(async move {
            loop {
                if server.connect().await.is_err() {
                    break;
                }
                let Ok(next) = ServerOptions::new().reject_remote_clients(true).create(&n2) else {
                    break;
                };
                let s = std::mem::replace(&mut server, next);
                let (token, handler) = (token.clone(), handler.clone());
                tokio::spawn(async move { serve_one(s, &token, &handler).await });
            }
        });
        Ok((name, task, None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn handler(answer: Option<&'static str>, seen: Arc<std::sync::Mutex<Vec<String>>>) -> AskHandler {
        Arc::new(move |p| {
            seen.lock().unwrap().push(p);
            Box::pin(async move { answer.map(|a| Zeroizing::new(a.to_owned())) })
        })
    }

    fn run_dir() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("d256-askpass-{}", std::process::id()))
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn answers_with_the_right_token_and_only_then() {
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let b = AskpassBridge::start(&run_dir(), handler(Some("s3cret"), seen.clone())).unwrap();
        let (ep, tok) = (b.endpoint.clone(), b.token.clone());
        let (ep2, tok2) = (ep.clone(), tok.clone());
        let ok = tokio::task::spawn_blocking(move || ask(&ep2, &tok2, "tester@host's password: "))
            .await
            .unwrap();
        assert_eq!(ok.as_deref().map(String::as_str), Some("s3cret"));
        let ep3 = ep.clone();
        let bad = tokio::task::spawn_blocking(move || ask(&ep3, "0000", "x"))
            .await
            .unwrap();
        assert!(bad.is_none(), "a wrong token gets nothing");
        assert_eq!(
            seen.lock().unwrap().as_slice(),
            ["tester@host's password: "],
            "the handler was not asked for the wrong token"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn cancel_and_odd_secrets() {
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let b = AskpassBridge::start(&run_dir(), handler(None, seen)).unwrap();
        let (ep, tok) = (b.endpoint.clone(), b.token.clone());
        assert!(
            tokio::task::spawn_blocking(move || ask(&ep, &tok, "Password:"))
                .await
                .unwrap()
                .is_none()
        );
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let b = AskpassBridge::start(&run_dir(), handler(Some("two\nlines"), seen)).unwrap();
        let (ep, tok) = (b.endpoint.clone(), b.token.clone());
        assert!(
            tokio::task::spawn_blocking(move || ask(&ep, &tok, "Password:"))
                .await
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn a_non_ascii_helper_path_gets_an_ascii_copy_when_asked() {
        let dir = std::env::temp_dir().join(format!("d256-Проекты-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("программа");
        std::fs::write(&exe, b"x").unwrap();
        let (p, keep) = program_path(&exe, false).unwrap();
        assert!(keep.is_none() && p.contains("Проекты") || cfg!(windows));
        let (p, keep) = program_path(&exe, true).unwrap();
        assert!(p.is_ascii(), "{p}");
        assert!(std::path::Path::new(&p).is_file());
        drop(keep);
        assert!(!std::path::Path::new(&p).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn the_socket_is_private_and_removed() {
        use std::os::unix::fs::PermissionsExt;
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let b = AskpassBridge::start(&run_dir(), handler(None, seen)).unwrap();
        let p = std::path::PathBuf::from(&b.endpoint);
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(
            std::fs::metadata(p.parent().unwrap()).unwrap().permissions().mode() & 0o777,
            0o700
        );
        drop(b);
        assert!(!p.exists());
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_long_data_folder_still_works() {
        let long = std::env::temp_dir().join("d".repeat(120));
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let b = AskpassBridge::start(&long, handler(Some("x"), seen)).unwrap();
        assert!(b.endpoint.len() <= MAX_SOCKET_PATH_FOR_TEST, "{}", b.endpoint);
        let (ep, tok) = (b.endpoint.clone(), b.token.clone());
        assert!(
            tokio::task::spawn_blocking(move || ask(&ep, &tok, "Password:"))
                .await
                .unwrap()
                .is_some()
        );
        drop(b);
        let _ = std::fs::remove_dir_all(&long);
    }
    #[cfg(unix)]
    const MAX_SOCKET_PATH_FOR_TEST: usize = 100;
}
