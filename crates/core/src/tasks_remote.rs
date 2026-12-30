//! The task manager of a server (see [`crate::tasks`]): the reading command, the SFTP fallback and the actions.
use crate::sftp::conn::SftpConnection;
use crate::tasks::{self, Action, Linux, Outcome, Read, Snapshot, Target, Tick};
use russh::client::Msg;
use russh::{ChannelMsg, ChannelReadHalf, ChannelWriteHalf};
use std::collections::HashMap;
use std::future::Future;
use std::hash::{BuildHasher, Hasher};
use std::io::{Read as _, Write as _};
use std::pin::Pin;
use std::process::ChildStdin;
use std::task::Poll;
use std::time::Duration;

/// How long a server may take to answer one request.
const WAIT: Duration = Duration::from_secs(15);
/// The largest answer kept.
const MOST: usize = 16 << 20;
/// Facts asked at once.
const BATCH: usize = 200;
/// Files read at once over SFTP.
const READS: usize = 32;

/// The running reading command: a channel of the built-in client, or a system `ssh` riding on the shared login.
/// Dropped: its input is closed, which ends it.
enum Watch {
    Channel(ChannelReadHalf, Option<ChannelWriteHalf<Msg>>),
    Process(tokio::sync::mpsc::Receiver<Vec<u8>>, Option<ChildStdin>),
}

impl Drop for Watch {
    fn drop(&mut self) {
        match self {
            Watch::Channel(_, input) => {
                if let (Some(channel), Ok(rt)) =
                    (input.take(), tokio::runtime::Handle::try_current())
                {
                    rt.spawn(async move {
                        let _ = channel.eof().await;
                        let _ = channel.close().await;
                    });
                }
            }
            Watch::Process(_, input) => drop(input.take()),
        }
    }
}

/// Start the process and hand its output over; it is collected when it ends.
fn start_process(mut command: std::process::Command) -> Option<Watch> {
    let mut child = command.spawn().ok()?;
    let input = child.stdin.take()?;
    let mut output = child.stdout.take()?;
    let (tx, rx) = tokio::sync::mpsc::channel(64);
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 64 * 1024];
        while let Ok(n @ 1..) = output.read(&mut buf) {
            if tx.blocking_send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
        // nobody listens any more: the process must not linger
        let _ = child.kill();
        let _ = child.wait();
    });
    Some(Watch::Process(rx, Some(input)))
}

impl Watch {
    /// The next part of the output; `None`: the command has ended.
    async fn chunk(&mut self) -> Option<Vec<u8>> {
        match self {
            Watch::Process(output, _) => output.recv().await,
            Watch::Channel(answers, _) => loop {
                match answers.wait().await? {
                    ChannelMsg::Data { data } => return Some(data.to_vec()),
                    ChannelMsg::Failure | ChannelMsg::Eof | ChannelMsg::ExitStatus { .. } => {
                        return None
                    }
                    _ => {}
                }
            },
        }
    }

    async fn send(&mut self, line: &[u8]) -> Option<()> {
        match self {
            Watch::Channel(_, input) => input.as_ref()?.data(line).await.ok(),
            // a short line into an empty pipe
            Watch::Process(_, input) => {
                let input = input.as_mut()?;
                input.write_all(line).and_then(|_| input.flush()).ok()
            }
        }
    }

    /// The answer up to its end line `@@E <nonce>`; `None`: the command ended or did not answer in time.
    async fn answer(&mut self, nonce: &str) -> Option<String> {
        let end = format!("@@E {nonce}\n").into_bytes();
        let mut got: Vec<u8> = Vec::new();
        let mut looked = 0;
        let read = async {
            loop {
                got.extend_from_slice(&self.chunk().await?);
                let from = looked;
                looked = got.len().saturating_sub(end.len());
                if let Some(at) = got[from..].windows(end.len()).position(|w| w == end) {
                    got.truncate(from + at);
                    return Some(String::from_utf8_lossy(&got).into_owned());
                }
                if got.len() > MOST {
                    return None;
                }
            }
        };
        tokio::time::timeout(WAIT, read).await.ok().flatten()
    }

    async fn ask(&mut self, op: &str, words: &str) -> Option<String> {
        // the names of processes are chosen by others: they cannot know the end line of this answer
        let nonce = std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish()
            .to_string();
        let line = format!("{op} {nonce} {words}\n");
        self.send(line.as_bytes()).await?;
        self.answer(&nonce).await
    }
}

#[derive(Default)]
pub struct State {
    linux: Linux,
    watch: Option<Watch>,
    page: u64,
    /// No command can be run over this login: it is read over SFTP.
    view_only: bool,
    /// Something was sampled since the state was made.
    started: bool,
}

/// What SFTP gave about one new process: pid, `status`, `cgroup`, `cmdline`, the target of `exe`.
type Seen = (
    u32,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// All of the futures at once, their results in order.
async fn together<T>(mut jobs: Vec<Pin<Box<dyn Future<Output = T> + Send + '_>>>) -> Vec<T> {
    let mut done: Vec<Option<T>> = jobs.iter().map(|_| None).collect();
    std::future::poll_fn(|cx| {
        let mut waiting = false;
        for (slot, job) in done.iter_mut().zip(jobs.iter_mut()) {
            if slot.is_none() {
                match job.as_mut().poll(cx) {
                    Poll::Ready(v) => *slot = Some(v),
                    Poll::Pending => waiting = true,
                }
            }
        }
        if waiting {
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    })
    .await;
    done.into_iter().flatten().collect()
}

impl SftpConnection {
    /// Start the reading command. `Err(())`: no command can be run over this login.
    async fn start_watch(&self) -> Result<Option<(Watch, tasks::Hello)>, ()> {
        let mut watch = if let Some(handle) = self.handle() {
            let Ok(Ok(ch)) = tokio::time::timeout(WAIT, handle.channel_open_session()).await else {
                // the connection may be gone or busy: try again next time
                return Ok(None);
            };
            let (answers, channel) = ch.split();
            if channel.exec(true, tasks::command()).await.is_err() {
                return Ok(None);
            }
            Watch::Channel(answers, Some(channel))
        } else {
            let shared = self.shared.as_ref().ok_or(())?;
            start_process(shared.command(&tasks::command())).ok_or(())?
        };
        // a server that answers every command with SFTP takes these for a broken packet and ends
        if watch.send(b"\n\n\n\n\n\n\n\n").await.is_none() {
            return Ok(None);
        }
        match watch
            .answer("0")
            .await
            .as_deref()
            .and_then(tasks::parse_hello)
        {
            Some(hello) => Ok(Some((watch, hello))),
            None if self.is_closed() => Ok(None),
            None => Err(()),
        }
    }

    /// One sample of the processes of the server. `full`: the window holds nothing yet.
    pub async fn tasks_sample(&self, full: bool) -> Option<Snapshot> {
        let mut st = self.tasks.lock().await;
        let fresh = full || !st.started;
        if full {
            st.linux.tracker.forget_sent();
        }
        if st.watch.is_none() && !st.view_only {
            match self.start_watch().await {
                Ok(Some((watch, hello))) => {
                    st.page = hello.page;
                    st.linux.viewer = tasks::Viewer {
                        ticks: hello.ticks,
                        boot: 0,
                        uid: hello.uid,
                        users: hello.users,
                        own_root: hello.shell,
                        ancestors: Default::default(),
                    };
                    st.watch = Some(watch);
                }
                Ok(None) => return None,
                Err(()) => st.view_only = true,
            }
        }
        let mut snapshot = if st.view_only {
            self.tasks_over_sftp(&mut st).await?
        } else {
            let answered = self.tasks_over_command(&mut st).await;
            if answered.is_none() {
                st.watch = None;
            }
            answered?
        };
        st.started = true;
        snapshot.full = fresh;
        Some(snapshot)
    }

    async fn tasks_over_command(&self, st: &mut State) -> Option<Snapshot> {
        let page = st.page;
        let watch = st.watch.as_mut()?;
        let text = watch.ask("t", "").await?;
        let tick = tasks::parse_tick(&text, page)?;
        let mut read = Read::default();
        for part in st.linux.missing(&tick).chunks(BATCH) {
            let words: Vec<String> = part.iter().map(u32::to_string).collect();
            let answer = st.watch.as_mut()?.ask("f", &words.join(" ")).await?;
            let more = tasks::parse_facts(&answer);
            read.uid.extend(more.uid);
            read.cgroup.extend(more.cgroup);
            read.exe.extend(more.exe);
            read.cmd.extend(more.cmd);
        }
        Some(st.linux.snapshot(tick, &read, true))
    }

    /// Without commands: one `stat` file per process over SFTP.
    async fn tasks_over_sftp(&self, st: &mut State) -> Option<Snapshot> {
        let sftp = self.light().await;
        let mut pids: Vec<u32> = sftp
            .read_dir("/proc")
            .await
            .ok()?
            .filter_map(|e| e.file_name().parse().ok())
            .collect();
        pids.sort_unstable();
        let uptime = self.read_small("/proc/uptime", 4096).await?;
        let stat = self.read_small("/proc/stat", 256 * 1024).await?;
        let meminfo = self.read_small("/proc/meminfo", 64 * 1024).await?;
        let (total, cores) = tasks::parse_cpu_lines(stat.lines());
        let mut list = Vec::new();
        for part in pids.chunks(READS) {
            let jobs = part
                .iter()
                .map(|pid| {
                    let path = format!("/proc/{pid}/stat");
                    Box::pin(async move { self.read_small(&path, 8192).await })
                        as Pin<Box<dyn Future<Output = Option<String>> + Send>>
                })
                .collect();
            // the page size cannot be asked: 4096 is what nearly every server has
            list.extend(
                together(jobs)
                    .await
                    .iter()
                    .flatten()
                    .filter_map(|t| tasks::parse_stat(t.trim_end(), 4096)),
            );
        }
        let tick = Tick {
            boot: tasks::boot_time(&stat),
            uptime: uptime.split_whitespace().next()?.parse().ok()?,
            total,
            cores,
            ram: meminfo
                .lines()
                .find_map(|l| l.strip_prefix("MemTotal:"))
                .and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok())
                .unwrap_or(0)
                * 1024,
            list,
        };
        if st.linux.viewer.users.is_empty() {
            let passwd = self.read_small("/etc/passwd", 1 << 20).await;
            st.linux.viewer.users = tasks::parse_passwd(passwd.as_deref().unwrap_or_default());
            st.linux.viewer.uid = self.home_uid;
        }
        let mut read = Read::default();
        let missing = st.linux.missing(&tick);
        for part in missing.chunks(READS / 4) {
            let jobs = part
                .iter()
                .map(|&pid| {
                    Box::pin(async move {
                        let status = self.read_small(&format!("/proc/{pid}/status"), 8192).await;
                        let cgroup = self.read_small(&format!("/proc/{pid}/cgroup"), 8192).await;
                        let cmd = self.read_small(&format!("/proc/{pid}/cmdline"), 2048).await;
                        let exe = self
                            .light()
                            .await
                            .read_link(format!("/proc/{pid}/exe"))
                            .await
                            .ok();
                        (pid, status, cgroup, cmd, exe)
                    }) as Pin<Box<dyn Future<Output = Seen> + Send>>
                })
                .collect();
            for (pid, status, cgroup, cmd, exe) in together(jobs).await {
                let uid = status.as_deref().and_then(|s| {
                    let line = s.lines().find_map(|l| l.strip_prefix("Uid:"))?;
                    line.split_whitespace().next()?.parse().ok()
                });
                if let Some(uid) = uid {
                    read.uid.insert(pid, uid);
                }
                if let Some(g) = cgroup {
                    read.cgroup.insert(pid, g);
                }
                if let Some(c) = cmd.as_deref().and_then(tasks::command_line) {
                    read.cmd.insert(pid, c);
                }
                if let Some(e) = exe {
                    read.exe.insert(pid, e);
                }
            }
        }
        Some(st.linux.snapshot(tick, &read, false))
    }

    /// The manager is on no screen any more: the reading command ends.
    pub async fn tasks_stop(&self) {
        *self.tasks.lock().await = State::default();
    }

    /// Run one command to its end and give what it wrote. `None`: no command can be run over this login.
    pub(crate) async fn run_one(&self, command: String, limit: Duration) -> Option<String> {
        let mut watch = if let Some(handle) = self.handle() {
            let ch = tokio::time::timeout(WAIT, handle.channel_open_session())
                .await
                .ok()?
                .ok()?;
            let (answers, channel) = ch.split();
            channel.exec(true, command).await.ok()?;
            Watch::Channel(answers, Some(channel))
        } else {
            start_process(self.shared.as_ref()?.command(&command))?
        };
        let mut out = Vec::new();
        let read = async {
            while let Some(data) = watch.chunk().await {
                out.extend_from_slice(&data);
                if out.len() > MOST {
                    break;
                }
            }
        };
        let _ = tokio::time::timeout(limit, read).await;
        Some(String::from_utf8_lossy(&out).into_owned())
    }

    /// Do what the user confirmed. `None`: no command can be run over this login.
    pub async fn tasks_act(&self, action: &Action, targets: &[Target]) -> Option<Vec<Outcome>> {
        let command = tasks::action_command(action, targets)?;
        let text = self.run_one(command, WAIT).await?;
        // without the first line the command was never run
        text.contains("d256-act")
            .then(|| tasks::parse_outcomes(&text, targets))
    }

    /// The processors a process is allowed on (`Cpus_allowed_list`, as "0-3,8").
    pub async fn tasks_affinity(&self, pid: u32) -> Option<String> {
        let status = self
            .read_small(&format!("/proc/{pid}/status"), 16 * 1024)
            .await?;
        status
            .lines()
            .find_map(|l| l.strip_prefix("Cpus_allowed_list:"))
            .map(|v| v.trim().to_string())
    }

    /// Names and uids of the server's users, for the window.
    pub async fn tasks_users(&self) -> HashMap<u32, String> {
        self.tasks.lock().await.linux.viewer.users.clone()
    }
}
