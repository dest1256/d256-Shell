//! "What is the terminal doing right now?" (part 5(e)). Found without running anything on the server: the login shell
//! of this terminal is recognised by the client port in its `SSH_CONNECTION` / `SSH_CLIENT`, then `/proc` is read over
//! SFTP: working folder, foreground program and its environment, and — when the user went deeper with `su - user`,
//! `sudo -i`, `bash` … — the nested shell and the command that started it.
//!
//! The reading goes through [`ProcSource`] so that the analysis can be tested without a server; [`SftpProc`] is the
//! real source (the same SFTP subsystem the file manager uses).

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use d256_core::clone::{
    Nested, Stat, TermContext, analyze, env_subset, parse_stat, parse_uid, split_nul, ssh_client_port,
};
use russh_sftp::client::SftpSession;
use tokio::io::AsyncReadExt;
use tokio::task::JoinSet;

use crate::{ConnectError, SshConnection};

/// Read access to the files of the server (a `/proc` entry reports size 0, so files are read until EOF).
pub trait ProcSource: Clone + Send + Sync + 'static {
    /// Names of the entries of a folder (`None`: cannot be listed).
    fn list(&self, path: &str) -> impl Future<Output = Option<Vec<String>>> + Send;
    /// The text of a small file, at most `max` bytes (`None`: unreadable).
    fn read(&self, path: &str, max: u64) -> impl Future<Output = Option<String>> + Send;
    /// Target of a symbolic link.
    fn link(&self, path: &str) -> impl Future<Output = Option<String>> + Send;
}

/// [`ProcSource`] over an SFTP session.
#[derive(Clone)]
pub struct SftpProc {
    sftp: Arc<SftpSession>,
}

impl SftpProc {
    /// Open the SFTP subsystem on a new channel of `conn`.
    pub async fn open(conn: &SshConnection) -> Result<Self, ConnectError> {
        let ch = conn.open_session().await?;
        ch.request_subsystem(true, "sftp")
            .await
            .map_err(|e| ConnectError::Protocol(e.to_string()))?;
        let sftp = SftpSession::new(ch.into_stream())
            .await
            .map_err(|e| ConnectError::Protocol(e.to_string()))?;
        Ok(Self { sftp: Arc::new(sftp) })
    }
}

impl ProcSource for SftpProc {
    async fn list(&self, path: &str) -> Option<Vec<String>> {
        let rd = self.sftp.read_dir(path).await.ok()?;
        Some(rd.map(|e| e.file_name()).collect())
    }

    async fn read(&self, path: &str, max: u64) -> Option<String> {
        let mut f = self.sftp.open(path).await.ok()?;
        let mut buf = Vec::new();
        let ok = (&mut f).take(max).read_to_end(&mut buf).await.is_ok();
        let _ = tokio::io::AsyncWriteExt::shutdown(&mut f).await; // closes the handle
        ok.then(|| String::from_utf8_lossy(&buf).into_owned())
    }

    async fn link(&self, path: &str) -> Option<String> {
        let l = self.sftp.read_link(path).await.ok()?;
        Some(l)
    }
}

async fn read_chunked<T, F, Fut>(items: &[String], width: usize, f: F) -> Vec<T>
where
    T: Send + 'static,
    F: Fn(String) -> Fut,
    Fut: Future<Output = Option<T>> + Send + 'static,
{
    let mut out = Vec::new();
    for chunk in items.chunks(width) {
        let mut set = JoinSet::new();
        for n in chunk {
            set.spawn(f(n.clone()));
        }
        while let Some(r) = set.join_next().await {
            if let Ok(Some(v)) = r {
                out.push(v);
            }
        }
    }
    out
}

/// Find the shell of the terminal whose `ssh` uses local port `local_port` and describe its state.
pub async fn shell_context<S: ProcSource>(src: &S, local_port: u16) -> TermContext {
    let Some(names) = src.list("/proc").await else {
        return TermContext::not_found("The server does not provide /proc (Linux is required).");
    };
    let names: Vec<String> = names
        .into_iter()
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .collect();

    // pass 1: `stat` of every process (tiny files, 48 at a time)
    let s = src.clone();
    let stats: HashMap<i64, Stat> = read_chunked(&names, 48, move |n| {
        let s = s.clone();
        async move {
            let st = s
                .read(&format!("/proc/{n}/stat"), 4096)
                .await
                .as_deref()
                .and_then(parse_stat)?;
            Some((n.parse::<i64>().ok()?, st))
        }
    })
    .await
    .into_iter()
    .collect();

    // pass 2: only session leaders with a terminal can be a login shell: read their environment
    let leaders: Vec<String> = stats
        .iter()
        .filter(|(p, s)| s.session == **p && s.tty_nr != 0)
        .map(|(p, _)| p.to_string())
        .collect();
    let s = src.clone();
    let hits: Vec<i64> = read_chunked(&leaders, 32, move |pid| {
        let s = s.clone();
        async move {
            let env = s.read(&format!("/proc/{pid}/environ"), 256 * 1024).await?;
            (ssh_client_port(&env) == Some(local_port))
                .then(|| pid.parse::<i64>().ok())
                .flatten()
        }
    })
    .await;
    let Some(shell_pid) = hits.into_iter().min() else {
        return TermContext::not_found(
            "The shell of this terminal was not found on the server (no SSH_CONNECTION/SSH_CLIENT in the process environment).",
        );
    };
    let st = stats[&shell_pid].clone();

    // the foreground process group of the terminal (the shell's own group at an idle prompt)
    let leader = if st.tpgid > 0 { st.tpgid } else { shell_pid };
    let chain = analyze(&stats, shell_pid, leader);

    let argv = |pid: i64| async move {
        src.read(&format!("/proc/{pid}/cmdline"), 64 * 1024)
            .await
            .map(|t| split_nul(&t))
            .filter(|a| !a.is_empty())
    };
    let cwd = src
        .link(&format!("/proc/{}/cwd", chain.inner))
        .await
        .map(|c| c.trim_end_matches(" (deleted)").to_string())
        .filter(|c| c.starts_with('/'));

    let mut fg = None;
    let mut env = Default::default();
    if let Some(f) = chain.fg {
        fg = argv(f).await;
        if let Some(e) = src.read(&format!("/proc/{f}/environ"), 256 * 1024).await {
            env = env_subset(&e);
        }
    }
    if env.is_empty()
        && let Some(e) = src.read(&format!("/proc/{}/environ", chain.inner), 256 * 1024).await
    {
        env = env_subset(&e);
    }
    let root = src
        .read(&format!("/proc/{shell_pid}/status"), 8192)
        .await
        .as_deref()
        .and_then(parse_uid)
        == Some(0);
    let nested = match chain.launcher {
        Some(l) => argv(l).await.map(|launcher| Nested {
            launcher,
            shell: stats[&chain.inner].comm.clone(),
        }),
        None => None,
    };
    TermContext {
        found: true,
        reason: None,
        shell: st.comm,
        root,
        cwd,
        fg,
        fg_comm: chain.fg.and_then(|f| stats.get(&f).map(|s| s.comm.clone())),
        env,
        nested,
    }
}

/// [`shell_context`] over a fresh SFTP session of `conn`, with the 25 s limit of the old version. `port` is the client
/// port the server saw (for the OpenSSH engine: [`crate::localport::local_port`] of the `ssh` process); `None` takes
/// the port of the built-in connection itself.
pub async fn term_context(conn: &SshConnection, port: Option<u16>) -> TermContext {
    let Some(port) = port.or(conn.local_port) else {
        return TermContext::not_found(
            "The terminal goes through a jump host: its client port on the target cannot be known.",
        );
    };
    let run = async {
        match SftpProc::open(conn).await {
            Ok(src) => shell_context(&src, port).await,
            Err(e) => TermContext::not_found(e.to_string()),
        }
    };
    match tokio::time::timeout(
        std::time::Duration::from_secs(d256_core::clone::CONTEXT_TIMEOUT_SECS),
        run,
    )
    .await
    {
        Ok(c) => c,
        Err(_) => TermContext::not_found("the server takes too long to respond"),
    }
}
