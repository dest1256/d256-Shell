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
    closing: tokio::sync::watch::Sender<bool>,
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
        let ch = link.open_shell(cols, rows, Some(&marker)).await?;
        let shared = Shared::new();
        let (tx, mut rx) = mpsc::unbounded_channel::<Cmd>();
        // Writing and reading are two tasks: a write waits for the server's window, and the server opens it only while
        // what it sends is taken off the channel (a large paste with echo would otherwise stop both for good).
        let (mut from_server, to_server) = ch.split();
        let (closing, closed) = tokio::sync::watch::channel(false);
        let mut closed_reader = closed.clone();
        let mut closed_writer = closed;
        rt.spawn(async move {
            loop {
                let cmd = tokio::select! {
                    c = rx.recv() => c,
                    _ = closed_writer.wait_for(|c| *c) => None,
                };
                match cmd {
                    Some(Cmd::Write(b)) => {
                        let sent = tokio::select! {
                            r = to_server.data_bytes(b) => r.is_ok(),
                            _ = closed_writer.wait_for(|c| *c) => false,
                        };
                        if !sent {
                            break;
                        }
                    }
                    Some(Cmd::Resize(c, r)) => {
                        let _ = to_server
                            .window_change(u32::from(c.max(1)), u32::from(r.max(1)), 0, 0)
                            .await;
                    }
                    Some(Cmd::Close) | None => break,
                }
            }
            // closed by the user (or the terminal is gone); a channel that ended by itself is closed already
            if *closed_writer.borrow() {
                let _ = to_server.close().await;
            }
        });
        let sh = shared.clone();
        rt.spawn(async move {
            let mut code: Option<i32> = None;
            loop {
                let msg = tokio::select! {
                    m = from_server.wait() => m,
                    _ = closed_reader.wait_for(|c| *c) => break,
                };
                match msg {
                    Some(ChannelMsg::Data { data }) => {
                        if !push(&sh, &data).await {
                            break;
                        }
                    }
                    // stderr of a PTY shell is merged into the terminal as well
                    Some(ChannelMsg::ExtendedData { data, .. }) => {
                        if !push(&sh, &data).await {
                            break;
                        }
                    }
                    Some(ChannelMsg::ExitStatus { exit_status }) => code = Some(exit_status as i32),
                    Some(ChannelMsg::ExitSignal { .. }) => code = code.or(Some(255)),
                    Some(ChannelMsg::Close) | None => break,
                    Some(_) => {}
                }
            }
            // no exit status (the connection was lost): 255, as ssh says it, not a normal end
            sh.finish(code.unwrap_or(255));
        });
        Ok(Arc::new(BuiltinTerm {
            shared,
            tx,
            closing,
            marker,
        }))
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
        let _ = self.closing.send(true);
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
