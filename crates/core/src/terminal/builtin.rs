//! The built-in terminal: a shell channel with a PTY on the connection that is already open (russh), no `ssh` process.
//! It shows the same way as a system `ssh` terminal: the UI drains it with [`BuiltinTerm::read`], the output is queued
//! with a byte limit (a runaway `cat` back-pressures the channel instead of exhausting memory).
use super::session::{Push, ReadResult, Shared};
use crate::sftp::Link;
use russh::ChannelMsg;
use std::io;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

enum Cmd {
    Write(Vec<u8>),
    Resize(u16, u16),
    Close,
}

pub struct BuiltinTerm {
    shared: Arc<Shared>,
    tx: mpsc::UnboundedSender<Cmd>,
    marker: String,
}

impl BuiltinTerm {
    /// Open a shell on `link` and start pumping it on `rt`.
    pub async fn open(
        rt: &tokio::runtime::Handle,
        link: &Link,
        cols: u16,
        rows: u16,
        marker: String,
    ) -> Result<Arc<BuiltinTerm>, String> {
        let mut ch = link.open_shell(cols, rows, Some(&marker)).await?;
        let shared = Shared::new();
        let (tx, mut rx) = mpsc::unbounded_channel::<Cmd>();
        let sh = shared.clone();
        rt.spawn(async move {
            let mut code: Option<i32> = None;
            loop {
                tokio::select! {
                    msg = ch.wait() => match msg {
                        Some(ChannelMsg::Data { data }) => {
                            if !push(&sh, &data).await { break; }
                        }
                        // stderr of a PTY shell is merged into the terminal as well
                        Some(ChannelMsg::ExtendedData { data, .. }) => {
                            if !push(&sh, &data).await { break; }
                        }
                        Some(ChannelMsg::ExitStatus { exit_status }) => code = Some(exit_status as i32),
                        Some(ChannelMsg::ExitSignal { .. }) => code = code.or(Some(255)),
                        Some(ChannelMsg::Close) | None => break,
                        Some(_) => {}
                    },
                    cmd = rx.recv() => match cmd {
                        Some(Cmd::Write(b)) => {
                            if ch.data_bytes(b).await.is_err() { break; }
                        }
                        Some(Cmd::Resize(c, r)) => {
                            let _ = ch.window_change(u32::from(c.max(1)), u32::from(r.max(1)), 0, 0).await;
                        }
                        Some(Cmd::Close) | None => {
                            let _ = ch.close().await;
                            break;
                        }
                    },
                }
            }
            sh.finish(code.unwrap_or(0));
        });
        Ok(Arc::new(BuiltinTerm { shared, tx, marker }))
    }

    /// The value of `LC_D256_TERM` that the shell of this terminal was started with.
    pub fn marker(&self) -> &str {
        &self.marker
    }

    pub fn write(&self, data: &[u8]) -> io::Result<()> {
        self.tx
            .send(Cmd::Write(data.to_vec()))
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "the terminal is closed"))
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<(), String> {
        self.tx
            .send(Cmd::Resize(cols, rows))
            .map_err(|_| "session closed".to_string())
    }

    pub fn read(&self, timeout: Duration) -> ReadResult {
        self.shared.read(timeout)
    }

    pub fn close(&self) {
        let _ = self.tx.send(Cmd::Close);
        self.shared.close();
    }
}

impl Drop for BuiltinTerm {
    fn drop(&mut self) {
        self.close();
    }
}

/// Queue output; waits while the queue is full. `false`: the terminal was closed.
async fn push(sh: &Shared, data: &[u8]) -> bool {
    loop {
        match sh.try_push(data) {
            Push::Done => return true,
            Push::Closed => return false,
            Push::Full => tokio::time::sleep(Duration::from_millis(5)).await,
        }
    }
}
