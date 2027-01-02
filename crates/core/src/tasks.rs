//! The task manager: the processes of this computer or of the server of a session, and what can be done to them.
//!
//! A server is read by ONE long-lived command over a channel of the login the monitor already has (never a new one).
//! The command does nothing until it is asked: each request is a line on its input, and it ends when its input is
//! closed (the manager is not on screen any more, or the connection is gone). It only reads `/proc` and
//! `/etc/passwd`. A login that cannot run commands is read over SFTP, every few seconds, and offers no actions.
//! An action is a command of its own, run only when the user has confirmed it; it compares the start time of the
//! process with the one the user saw, so that a number that was given to another process meanwhile is left alone.
use crate::dirsize::quote;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// A process as the user saw it: its number and when it started (a string: the value of Windows does not fit into a
/// number of JavaScript).
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Target {
    pub pid: u32,
    pub start: String,
}

/// What does not change while a process lives.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Facts {
    pub pid: u32,
    pub start: String,
    /// When it was started, milliseconds since 1970 by the clock of its computer.
    pub began: Option<u64>,
    pub name: String,
    pub user: String,
    /// `None`: not readable with the rights of this user.
    pub cmd: Option<String>,
    pub exe: Option<String>,
    /// The container, as far as `/proc/<pid>/cgroup` names it.
    pub ctr: Option<String>,
    /// "own", "svc", "sys", "ctr", "d256" or "" (another user's).
    pub kind: &'static str,
    /// The description of the program file (Windows).
    pub desc: Option<String>,
    /// Ending it needs the second consent: the system or the connection may depend on it.
    pub critical: bool,
    /// Part of the facts are not given to this user.
    pub noaccess: bool,
    /// The user is an account of this computer (Windows): its name is shown without the computer's.
    pub local: bool,
}

/// What changes from sample to sample.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Row {
    pub pid: u32,
    pub ppid: u32,
    pub start: String,
    /// "run", "sleep", "disk", "stop", "zombie", "idle".
    pub state: &'static str,
    /// Share of all processors since the previous sample; `None` in the first one.
    pub cpu: Option<f64>,
    pub mem: u64,
    pub threads: u32,
    /// Priority as the system gives it, and nice (Linux).
    pub prio: i32,
    pub nice: i32,
    /// Bytes read and written per second; `None`: not readable, or the first sample.
    pub r: Option<f64>,
    pub w: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handles: Option<u32>,
    /// The title of the main window (Windows): such a process is an application.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vram: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Snapshot {
    /// "linux" or "windows".
    pub os: &'static str,
    /// False: only looking (no command can be run over this login).
    pub actions: bool,
    /// Commands are turned off for this server: the reason `actions` is false.
    pub off: bool,
    pub cores: usize,
    pub ram: u64,
    /// True: the facts of every process are given anew, what the window holds is to be forgotten.
    pub full: bool,
    pub procs: Vec<Row>,
    /// Of the processes not described yet.
    pub facts: Vec<Facts>,
}

/// What a sample knows of one process before shares and rates are counted.
#[derive(Debug, Clone, Default)]
pub struct Raw {
    pub pid: u32,
    pub ppid: u32,
    pub start: u64,
    pub state: char,
    pub flags: u64,
    /// Processor time used so far, in the unit of `Tick::total`.
    pub time: u64,
    pub mem: u64,
    pub threads: u32,
    pub prio: i32,
    pub nice: i32,
    pub read: Option<u64>,
    pub write: Option<u64>,
    pub name: String,
}

/// Processor time, bytes read and written of a process in the previous sample.
type Before = (u64, Option<u64>, Option<u64>);

/// The previous sample: shares and rates are differences.
#[derive(Default)]
pub struct Tracker {
    prev: HashMap<(u32, u64), Before>,
    total: Option<u64>,
    clock: Option<f64>,
    /// Processes whose facts were sent.
    pub sent: HashSet<(u32, u64)>,
}

impl Tracker {
    /// The window asks to be told everything again.
    pub fn forget_sent(&mut self) {
        self.sent.clear();
    }

    /// `total`: processor time all processors have given so far; `clock`: seconds, from any beginning.
    pub fn rows(&mut self, list: &[Raw], total: u64, clock: f64) -> Vec<Row> {
        let spent = self
            .total
            .map(|t| total.saturating_sub(t))
            .filter(|d| *d > 0);
        let secs = self.clock.map(|c| clock - c).filter(|d| *d > 0.05);
        let rows = list
            .iter()
            .map(|p| {
                let before = self.prev.get(&(p.pid, p.start));
                let rate = |now: Option<u64>, was: Option<u64>| {
                    Some(now?.saturating_sub(was?) as f64 / secs?)
                };
                Row {
                    pid: p.pid,
                    ppid: p.ppid,
                    start: p.start.to_string(),
                    state: match p.state {
                        'R' => "run",
                        'D' => "disk",
                        'T' | 't' => "stop",
                        'Z' | 'X' => "zombie",
                        'I' => "idle",
                        _ => "sleep",
                    },
                    cpu: before.zip(spent).map(|(b, spent)| {
                        (p.time.saturating_sub(b.0) as f64 / spent as f64 * 100.0).clamp(0.0, 100.0)
                    }),
                    mem: p.mem,
                    threads: p.threads,
                    prio: p.prio,
                    nice: p.nice,
                    r: before.and_then(|b| rate(p.read, b.1)),
                    w: before.and_then(|b| rate(p.write, b.2)),
                    ..Default::default()
                }
            })
            .collect();
        self.prev = list
            .iter()
            .map(|p| ((p.pid, p.start), (p.time, p.read, p.write)))
            .collect();
        (self.total, self.clock) = (Some(total), Some(clock));
        let prev = &self.prev;
        self.sent.retain(|k| prev.contains_key(k));
        rows
    }
}

// ------------------------------------------------------------------ /proc

/// One `/proc/<pid>/stat` line. The name may hold spaces and parentheses.
pub fn parse_stat(line: &str, page: u64) -> Option<Raw> {
    let open = line.find(" (")?;
    let close = line.rfind(") ")?;
    let pid = line[..open].trim().parse().ok()?;
    let name = line.get(open + 2..close)?.to_string();
    let f: Vec<&str> = line[close + 2..].split_ascii_whitespace().collect();
    let num = |i: usize| f.get(i).and_then(|v| v.parse::<i64>().ok());
    let big = |i: usize| f.get(i).and_then(|v| v.parse::<u64>().ok());
    Some(Raw {
        pid,
        ppid: big(1)? as u32,
        state: f.first()?.chars().next()?,
        flags: big(6)?,
        time: big(11)? + big(12)?,
        prio: num(15)? as i32,
        nice: num(16)? as i32,
        threads: big(17)? as u32,
        start: big(19)?,
        mem: big(21)?.saturating_mul(page),
        name,
        ..Default::default()
    })
}

/// The user names of `/etc/passwd`.
pub fn parse_passwd(text: &str) -> HashMap<u32, String> {
    let mut out = HashMap::new();
    for line in text.lines() {
        let mut f = line.split(':');
        if let (Some(name), Some(uid)) = (f.next(), f.nth(1).and_then(|v| v.parse().ok())) {
            out.entry(uid).or_insert_with(|| name.to_string());
        }
    }
    out
}

/// The container a `cgroup` line names: the first twelve digits of a 64-digit id (Docker, containerd, Podman).
pub fn container_of(cgroup: &str) -> Option<String> {
    if let Some(name) = cgroup.split("/lxc/").nth(1) {
        return Some(name.split(['/', '\n']).next()?.chars().take(40).collect());
    }
    cgroup
        .split(|c: char| !c.is_ascii_hexdigit())
        .find(|p| p.len() == 64)
        .map(|p| p[..12].to_string())
}

/// The command line of `/proc/<pid>/cmdline`, its arguments separated by NUL or by `\x01`.
pub fn command_line(raw: &str) -> Option<String> {
    let out: Vec<&str> = raw
        .trim_end_matches(['\0', '\u{1}', '\n'])
        .split(['\0', '\u{1}'])
        .collect();
    let out = out.join(" ");
    (!out.trim().is_empty()).then_some(out)
}

/// The kernel thread flag of `stat`.
const PF_KTHREAD: u64 = 0x0020_0000;

/// Without these a Linux server may stop answering, or the connection to it break.
fn vital(name: &str) -> bool {
    const NAMES: [&str; 12] = [
        "init",
        "systemd",
        "systemd-journal",
        "systemd-logind",
        "systemd-udevd",
        "dbus-daemon",
        "procd",
        "ubusd",
        "netifd",
        "dockerd",
        "containerd",
        "NetworkManager",
    ];
    NAMES.contains(&name) || name.starts_with("sshd") || name == "dropbear"
}

/// What a `/proc` sample needs to know about who is looking.
#[derive(Default, Clone)]
pub struct Viewer {
    pub uid: Option<u32>,
    pub users: HashMap<u32, String>,
    /// Clock ticks in a second (0: not asked, taken for 100) and the second the computer started (`btime`).
    pub ticks: u64,
    pub boot: u64,
    /// The program's own processes here: the reading command (server) or d256 Shell itself (this computer).
    pub own_root: u32,
    /// The processes above it: the connection this command came over.
    pub ancestors: HashSet<u32>,
}

/// The facts of a Linux process from what could be read of it.
pub fn linux_facts(
    p: &Raw,
    viewer: &Viewer,
    uid: Option<u32>,
    cgroup: &str,
    exe: Option<String>,
    cmd: Option<String>,
    d256: bool,
) -> Facts {
    let kernel = p.flags & PF_KTHREAD != 0;
    // the name of `stat` is cut at fifteen letters: the program or its first argument gives it whole
    let whole = |path: &str| {
        let base = path.rsplit('/').next().unwrap_or(path);
        (p.name.len() == 15 && base.starts_with(&p.name)).then(|| base.to_string())
    };
    let name = exe
        .as_deref()
        .and_then(whole)
        .or_else(|| cmd.as_deref().and_then(|c| whole(c.split(' ').next()?)))
        .unwrap_or_else(|| p.name.clone());
    let ctr = container_of(cgroup);
    let session = viewer.ancestors.contains(&p.pid);
    let critical = kernel || p.pid == 1 || vital(&name) || session;
    let kind = if d256 {
        "d256"
    } else if ctr.is_some() {
        "ctr"
    } else if kernel || p.pid == 1 || vital(&name) {
        "sys"
    } else if cgroup.contains(".service") || uid.is_some_and(|u| u != 0 && u < 1000) {
        "svc"
    } else if uid == viewer.uid {
        "own"
    } else if uid == Some(0) {
        "sys"
    } else {
        ""
    };
    Facts {
        pid: p.pid,
        start: p.start.to_string(),
        began: began(viewer.boot, viewer.ticks, p.start),
        user: uid.map_or_else(String::new, |u| {
            viewer
                .users
                .get(&u)
                .cloned()
                .unwrap_or_else(|| u.to_string())
        }),
        noaccess: !kernel && exe.is_none(),
        local: false,
        name,
        cmd,
        exe: exe.map(|e| e.trim_end_matches(" (deleted)").to_string()),
        ctr,
        kind,
        desc: None,
        critical,
    }
}

/// `start` of `stat` counts the ticks since the computer started.
fn began(boot: u64, ticks: u64, start: u64) -> Option<u64> {
    let ticks = if ticks == 0 { 100 } else { ticks };
    (boot > 0).then(|| boot * 1000 + start.saturating_mul(1000) / ticks)
}

/// `btime` of `/proc/stat`.
pub fn boot_time(stat: &str) -> u64 {
    stat.lines()
        .find_map(|l| l.strip_prefix("btime ")?.trim().parse().ok())
        .unwrap_or(0)
}

/// `pid` and everything above it.
fn upwards(list: &[Raw], pid: u32) -> HashSet<u32> {
    let parent: HashMap<u32, u32> = list.iter().map(|p| (p.pid, p.ppid)).collect();
    let mut out = HashSet::new();
    let mut at = pid;
    while at > 1 && out.insert(at) {
        at = parent.get(&at).copied().unwrap_or(0);
    }
    out
}

/// `root` and everything under it.
fn downwards(list: &[Raw], root: u32) -> HashSet<u32> {
    let mut out = HashSet::from([root]);
    loop {
        let more: Vec<u32> = list
            .iter()
            .filter(|p| out.contains(&p.ppid) && !out.contains(&p.pid))
            .map(|p| p.pid)
            .collect();
        if more.is_empty() {
            return out;
        }
        out.extend(more);
    }
}

// ------------------------------------------------------------------ the command on a server

/// First line of the answer: the command is really run (and not swallowed by a server that only speaks SFTP).
pub const MARK: &str = "d256-ps";

/// The reading command. It waits for requests (`t <nonce>` a sample, `f <nonce> pid…` the facts of new processes)
/// and ends with its input. Every answer ends with a line `@@E <nonce>`, which the names of processes cannot know.
const SCRIPT: &str = ": d256 Shell task manager; echo d256-ps; \
echo \"I $(getconf CLK_TCK 2>/dev/null || echo 100) $(getconf PAGESIZE 2>/dev/null || echo 4096) $(id -u) $$\"; \
cat /etc/passwd 2>/dev/null; echo '@@E 0'; \
while read -r op n a; do case $op in \
t) read -r u < /proc/uptime; echo \"U $u\"; grep -E '^cpu |^cpu[0-9]|^btime' /proc/stat; grep -E '^(MemTotal|MemAvailable):' /proc/meminfo; \
echo @@S; cat /proc/[0-9]*/stat 2>/dev/null; echo; echo @@I; grep -E '^(read|write)_bytes:' /proc/[0-9]*/io 2>/dev/null; echo \"@@E $n\";; \
f) s=; g=; x=; for p in $a; do s=\"$s /proc/$p/status\"; g=\"$g /proc/$p/cgroup\"; x=\"$x /proc/$p/exe\"; done; \
grep '^Uid:' $s /dev/null 2>/dev/null; echo @@G; grep . $g /dev/null 2>/dev/null; echo @@X; ls -ld $x 2>/dev/null; echo @@C; \
for p in $a; do printf '\\002%s ' \"$p\"; head -c 2048 /proc/$p/cmdline 2>/dev/null | tr '\\000\\n\\002' '\\001  '; done; echo; echo \"@@E $n\";; \
d) set -- $a; p=$1; cat /proc/$p/stat 2>/dev/null; echo; echo @@B; case $2 in \
gen) ls -ld /proc/$p/cwd || echo @@DENIED; cat /proc/$p/cgroup;; \
thr) cat /proc/$p/task/[0-9]*/stat;; \
mod) head -c 1 /proc/$p/maps >/dev/null || echo @@DENIED; cat /proc/$p/maps;; \
files) ls -l /proc/$p/fd || echo @@DENIED;; \
mem) cat /proc/$p/status;; \
env) head -c 1 /proc/$p/environ >/dev/null || echo @@DENIED; head -c 65536 /proc/$p/environ | tr '\\000\\n' '\\n ';; \
perm) cat /proc/$p/status; echo @@N; ls -l /proc/$p/ns /proc/self/ns; echo @@R; cat /etc/group;; \
esac 2>/dev/null; echo; echo \"@@E $n\";; \
c) for f in tcp tcp6 udp udp6; do echo \"@@P $f\"; cat /proc/net/$f 2>/dev/null; done; echo @@F; ls -l /proc/[0-9]*/fd 2>/dev/null | grep -E '/fd:|socket:'; echo \"@@E $n\";; \
w) d=/dev/null; for p in $a; do d=\"$d /proc/$p/fd\"; done; ls -l $d 2>/dev/null; echo \"@@E $n\";; \
esac; done";

pub fn command() -> String {
    format!("sh -c {} {MARK}", quote(SCRIPT))
}

/// What the first answer says.
#[derive(Debug, Clone, Default)]
pub struct Hello {
    pub ticks: u64,
    pub page: u64,
    pub uid: Option<u32>,
    pub shell: u32,
    pub users: HashMap<u32, String>,
}

pub fn parse_hello(text: &str) -> Option<Hello> {
    let at = text.find(MARK)?;
    let mut lines = text[at..].lines().skip(1);
    let mut f = lines.next()?.strip_prefix("I ")?.split_whitespace();
    let ticks = f.next()?.parse().ok()?;
    let page = f.next()?.parse().ok()?;
    let uid = f.next()?.parse().ok();
    let shell = f.next()?.parse().ok()?;
    let rest: Vec<&str> = lines.collect();
    Some(Hello {
        ticks,
        page,
        uid,
        shell,
        users: parse_passwd(&rest.join("\n")),
    })
}

/// A sample as the command or SFTP gave it.
#[derive(Default)]
pub struct Tick {
    pub uptime: f64,
    /// Processor time of all processors.
    pub total: u64,
    pub cores: usize,
    pub ram: u64,
    pub boot: u64,
    pub list: Vec<Raw>,
}

/// `/proc/stat`: the time of all processors together and how many there are.
pub fn parse_cpu_lines<'a>(lines: impl Iterator<Item = &'a str>) -> (u64, usize) {
    let (mut total, mut cores) = (0, 0);
    for line in lines {
        if let Some(rest) = line.strip_prefix("cpu ") {
            // guest time is inside user time already
            total = rest
                .split_whitespace()
                .take(8)
                .filter_map(|v| v.parse::<u64>().ok())
                .sum();
        } else if line.starts_with("cpu") {
            cores += 1;
        }
    }
    (total, cores.max(1))
}

pub fn parse_tick(text: &str, page: u64) -> Option<Tick> {
    let (head, rest) = text.split_once("@@S\n")?;
    let (stats, io) = rest.split_once("@@I\n")?;
    let uptime = head
        .lines()
        .find_map(|l| l.strip_prefix("U "))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    let (total, cores) = parse_cpu_lines(head.lines());
    let ram = head
        .lines()
        .find_map(|l| l.strip_prefix("MemTotal:"))
        .and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok())
        .unwrap_or(0)
        * 1024;
    let mut list: Vec<Raw> = stats.lines().filter_map(|l| parse_stat(l, page)).collect();
    let at: HashMap<u32, usize> = list.iter().enumerate().map(|(i, p)| (p.pid, i)).collect();
    // "/proc/12/io:read_bytes: 4096"
    for line in io.lines() {
        let Some((pid, rest)) = line
            .strip_prefix("/proc/")
            .and_then(|l| l.split_once("/io:"))
        else {
            continue;
        };
        let Some(&i) = pid.parse().ok().and_then(|p: u32| at.get(&p)) else {
            continue;
        };
        if let Some(v) = rest.strip_prefix("read_bytes:") {
            list[i].read = v.trim().parse().ok();
        } else if let Some(v) = rest.strip_prefix("write_bytes:") {
            list[i].write = v.trim().parse().ok();
        }
    }
    Some(Tick {
        boot: boot_time(head),
        uptime,
        total,
        cores,
        ram,
        list,
    })
}

/// What could be read about some processes.
#[derive(Default)]
pub struct Read {
    pub uid: HashMap<u32, u32>,
    pub cgroup: HashMap<u32, String>,
    pub exe: HashMap<u32, String>,
    pub cmd: HashMap<u32, String>,
}

pub fn parse_facts(text: &str) -> Read {
    let mut out = Read::default();
    let (uids, rest) = text.split_once("@@G\n").unwrap_or((text, ""));
    let (groups, rest) = rest.split_once("@@X\n").unwrap_or((rest, ""));
    let (links, cmds) = rest.split_once("@@C\n").unwrap_or((rest, ""));
    let of = |line: &str, file: &str| -> Option<(u32, String)> {
        let (pid, rest) = line.strip_prefix("/proc/")?.split_once(file)?;
        Some((pid.parse().ok()?, rest.to_string()))
    };
    for line in uids.lines() {
        if let Some((pid, v)) = of(line, "/status:Uid:") {
            if let Some(uid) = v.split_whitespace().next().and_then(|u| u.parse().ok()) {
                out.uid.insert(pid, uid);
            }
        }
    }
    for line in groups.lines() {
        if let Some((pid, v)) = of(line, "/cgroup:") {
            let g: &mut String = out.cgroup.entry(pid).or_default();
            g.push_str(&v);
            g.push('\n');
        }
    }
    // "lrwxrwxrwx 1 me me 0 Jan 1 00:00 /proc/12/exe -> /usr/bin/x"
    for line in links.lines() {
        let Some((left, target)) = line.split_once(" -> ") else {
            continue;
        };
        if let Some(pid) = left
            .rsplit_once("/proc/")
            .and_then(|(_, p)| p.strip_suffix("/exe")?.parse().ok())
        {
            out.exe.insert(pid, target.to_string());
        }
    }
    for part in cmds.split('\u{2}').skip(1) {
        if let Some((pid, line)) = part.split_once(' ') {
            if let (Ok(pid), Some(cmd)) = (pid.parse(), command_line(line)) {
                out.cmd.insert(pid, cmd);
            }
        }
    }
    out
}

/// Turns samples of a `/proc` system into what the window shows.
#[derive(Default)]
pub struct Linux {
    pub tracker: Tracker,
    pub viewer: Viewer,
}

impl Linux {
    /// The processes of a tick whose facts are still to be read.
    pub fn missing(&self, tick: &Tick) -> Vec<u32> {
        tick.list
            .iter()
            .filter(|p| !self.tracker.sent.contains(&(p.pid, p.start)))
            .map(|p| p.pid)
            .collect()
    }

    pub fn snapshot(&mut self, tick: Tick, read: &Read, actions: bool) -> Snapshot {
        self.viewer.boot = tick.boot;
        if self.viewer.own_root > 0 {
            self.viewer.ancestors = upwards(&tick.list, self.viewer.own_root);
            self.viewer.ancestors.remove(&self.viewer.own_root);
        }
        let mine = if self.viewer.own_root > 0 {
            downwards(&tick.list, self.viewer.own_root)
        } else {
            HashSet::new()
        };
        let facts: Vec<Facts> = tick
            .list
            .iter()
            .filter(|p| !self.tracker.sent.contains(&(p.pid, p.start)))
            .map(|p| {
                linux_facts(
                    p,
                    &self.viewer,
                    read.uid.get(&p.pid).copied(),
                    read.cgroup.get(&p.pid).map_or("", String::as_str),
                    read.exe.get(&p.pid).cloned(),
                    read.cmd.get(&p.pid).cloned(),
                    mine.contains(&p.pid),
                )
            })
            .collect();
        let procs = self.tracker.rows(&tick.list, tick.total, tick.uptime);
        self.tracker
            .sent
            .extend(tick.list.iter().map(|p| (p.pid, p.start)));
        Snapshot {
            os: "linux",
            actions,
            off: false,
            cores: tick.cores,
            ram: tick.ram,
            full: false,
            procs,
            facts,
        }
    }
}

// ------------------------------------------------------------------ actions

/// What the user may ask to be done.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// SIGTERM on Linux, TerminateProcess on Windows.
    End,
    /// Ask the program to close: its windows on Windows (it may ask to save), SIGTERM on Linux.
    Close,
    Suspend,
    Resume,
    /// Linux.
    Signal(&'static str),
    /// Linux, -20..19.
    Nice(i32),
    /// Windows: 0 idle, 1 below normal, 2 normal, 3 above normal, 4 high, 5 realtime.
    Priority(u8),
    /// The processors allowed, as bits (the first 64).
    Affinity(u64),
}

pub const SIGNALS: [&str; 9] = [
    "TERM", "INT", "HUP", "KILL", "QUIT", "USR1", "USR2", "STOP", "CONT",
];

impl Action {
    /// From the words of the window; nothing else is accepted, so nothing else reaches a command line.
    pub fn parse(name: &str, value: &str) -> Option<Action> {
        Some(match name {
            "end" => Action::End,
            "close" => Action::Close,
            "suspend" => Action::Suspend,
            "resume" => Action::Resume,
            "signal" => Action::Signal(SIGNALS.iter().find(|s| **s == value)?),
            "nice" => Action::Nice(value.parse().ok().filter(|n| (-20..=19).contains(n))?),
            "priority" => Action::Priority(value.parse().ok().filter(|n| *n <= 5)?),
            "affinity" => {
                Action::Affinity(u64::from_str_radix(value, 16).ok().filter(|m| *m != 0)?)
            }
            _ => return None,
        })
    }

    /// The words that give this action back to [`Action::parse`].
    pub fn words(&self) -> (&'static str, String) {
        match self {
            Action::End => ("end", String::new()),
            Action::Close => ("close", String::new()),
            Action::Suspend => ("suspend", String::new()),
            Action::Resume => ("resume", String::new()),
            Action::Signal(s) => ("signal", (*s).to_string()),
            Action::Nice(n) => ("nice", n.to_string()),
            Action::Priority(n) => ("priority", n.to_string()),
            Action::Affinity(m) => ("affinity", format!("{m:x}")),
        }
    }

    /// What the script of a server does for it; `None` for what only Windows has.
    fn script_op(&self) -> Option<(&'static str, String)> {
        Some(match self {
            Action::End | Action::Close => ("sig", "TERM".into()),
            Action::Suspend => ("sig", "STOP".into()),
            Action::Resume => ("sig", "CONT".into()),
            Action::Signal(s) => ("sig", (*s).into()),
            Action::Nice(n) => ("nice", n.to_string()),
            Action::Affinity(m) => ("aff", format!("{m:x}")),
            Action::Priority(_) => return None,
        })
    }
}

/// How one process took an action.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Outcome {
    pub pid: u32,
    /// "ok", "gone" (ended), "changed" (the number is another process now), "denied", "failed".
    pub code: &'static str,
    /// What the system said.
    pub message: String,
}

impl Outcome {
    pub fn new(pid: u32, code: &'static str, message: impl Into<String>) -> Outcome {
        Outcome {
            pid,
            code,
            message: message.into(),
        }
    }
}

/// `$1` what to do, `$2` its value, then `pid:start` pairs. The start time is compared first.
const ACT: &str = ": d256 Shell task action; o=$1; v=$2; shift 2; echo d256-act; for t; do p=${t%:*}; w=${t#*:}; \
s=$(cat /proc/$p/stat 2>/dev/null); if [ -z \"$s\" ]; then echo \"$p gone\"; continue; fi; \
s=${s##*) }; set -- $s; shift 19; if [ \"$1\" != \"$w\" ]; then echo \"$p changed\"; continue; fi; \
case $o in sig) e=$(kill -s $v $p 2>&1);; nice) e=$(renice $v -p $p 2>&1);; \
aff) e=$(taskset -a -p $v $p 2>&1) || e=$(taskset -p $v $p 2>&1);; esac; \
if [ $? = 0 ]; then echo \"$p ok\"; else echo \"$p failed \"$(echo \"$e\" | tail -n 1); fi; done";

pub fn action_command(action: &Action, targets: &[Target]) -> Option<String> {
    let (op, value) = action.script_op()?;
    let mut out = format!("sh -c {} d256-act {op} {value}", quote(ACT));
    for t in targets {
        // digits only: nothing of a process reaches the command line
        let start: u64 = t.start.parse().ok()?;
        out.push_str(&format!(" {}:{start}", t.pid));
    }
    Some(out)
}

pub fn parse_outcomes(text: &str, targets: &[Target]) -> Vec<Outcome> {
    let mut said: HashMap<u32, Outcome> = HashMap::new();
    for line in text.lines() {
        let mut f = line.splitn(3, ' ');
        let (Some(pid), Some(code)) = (f.next().and_then(|p| p.parse().ok()), f.next()) else {
            continue;
        };
        let message = f.next().unwrap_or_default();
        let lower = message.to_ascii_lowercase();
        let code = match code {
            "ok" => "ok",
            "gone" => "gone",
            "changed" => "changed",
            _ if lower.contains("not permitted") || lower.contains("denied") => "denied",
            _ => "failed",
        };
        said.insert(pid, Outcome::new(pid, code, message));
    }
    targets
        .iter()
        .map(|t| {
            said.remove(&t.pid)
                .unwrap_or_else(|| Outcome::new(t.pid, "failed", ""))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAT: &str =
        "1234 (a ) b) S 1 1234 1234 0 -1 4194560 10 0 0 0 250 50 0 0 20 -5 3 0 98765 1000000 200 18446744073709551615";

    #[test]
    fn stat_with_parentheses_in_the_name() {
        let p = parse_stat(STAT, 4096).unwrap();
        assert_eq!((p.pid, p.ppid, p.name.as_str()), (1234, 1, "a ) b"));
        assert_eq!((p.time, p.prio, p.nice, p.threads), (300, 20, -5, 3));
        assert_eq!((p.start, p.mem, p.state), (98765, 200 * 4096, 'S'));
        assert!(parse_stat("", 4096).is_none());
        assert!(parse_stat("12 (x) S", 4096).is_none());
    }

    #[test]
    fn shares_and_rates_are_differences_of_the_same_process() {
        let mut t = Tracker::default();
        let mut p = parse_stat(STAT, 4096).unwrap();
        p.read = Some(1000);
        let first = t.rows(std::slice::from_ref(&p), 10_000, 100.0);
        assert_eq!((first[0].cpu, first[0].r), (None, None));
        p.time += 100;
        p.read = Some(5000);
        let next = t.rows(std::slice::from_ref(&p), 10_400, 102.0);
        assert_eq!(next[0].cpu, Some(25.0));
        assert_eq!((next[0].r, next[0].w), (Some(2000.0), None));
        // the same number, started at another time: another process, nothing to compare with
        p.start += 1;
        assert_eq!(t.rows(&[p], 10_800, 104.0)[0].cpu, None);
    }

    #[test]
    fn a_sample_of_the_command_is_read() {
        let text = format!(
            "U 500.25 900\ncpu  10 0 20 70 0 0 0 0 5 0\ncpu0 1 1 1 1\ncpu1 1 1 1 1\nMemTotal: 2048 kB\n@@S\n{STAT}\n\n@@I\n/proc/1234/io:read_bytes: 4096\n/proc/1234/io:write_bytes: 8\n"
        );
        let t = parse_tick(&text, 4096).unwrap();
        assert_eq!(
            (t.uptime, t.total, t.cores, t.ram),
            (500.25, 100, 2, 2048 * 1024)
        );
        assert_eq!(
            (t.list.len(), t.list[0].read, t.list[0].write),
            (1, Some(4096), Some(8))
        );
    }

    /// Two samples of two processes, ours (1234) and another user's (99), with what the command read of their "io".
    fn two_samples(first: &str, second: &str) -> Vec<Row> {
        let foreign = STAT.replacen("1234", "99", 1);
        let tick = |uptime: u32, io: &str| {
            let text = format!(
                "U {uptime}.00 0\ncpu  {uptime}0 0 0 0 0 0 0 0\ncpu0 1 1 1 1\nMemTotal: 2048 kB\n@@S\n{STAT}\n{foreign}\n\n@@I\n{io}"
            );
            parse_tick(&text, 4096).unwrap()
        };
        let mut tracker = Tracker::default();
        let mut rows = Vec::new();
        for t in [tick(100, first), tick(102, second)] {
            rows = tracker.rows(&t.list, t.total, t.uptime);
        }
        rows.sort_by_key(|r| r.pid);
        rows.reverse();
        rows
    }

    fn io_lines(pid: u32, read: u64, write: u64) -> String {
        format!("/proc/{pid}/io:read_bytes: {read}\n/proc/{pid}/io:write_bytes: {write}\n")
    }

    #[test]
    fn a_system_that_counts_input_and_output_gives_rates_and_zero_is_a_figure() {
        let rows = two_samples(&io_lines(1234, 1000, 50), &io_lines(1234, 5000, 50));
        assert_eq!((rows[0].r, rows[0].w), (Some(2000.0), Some(0.0)));
    }

    #[test]
    fn a_system_that_counts_no_input_and_output_gives_nothing_not_zero() {
        let rows = two_samples("", "");
        assert!(
            rows.iter().all(|r| r.r.is_none() && r.w.is_none()),
            "{rows:?}"
        );
        // and nothing is what the window is told
        let sent = serde_json::to_value(&rows[0]).unwrap();
        assert!(sent["r"].is_null() && sent["w"].is_null(), "{sent}");
    }

    #[test]
    fn a_process_one_has_no_right_to_read_has_nothing_beside_one_that_has() {
        // `grep` over all of them leaves out the file it may not open
        let rows = two_samples(&io_lines(1234, 0, 0), &io_lines(1234, 0, 8192));
        assert_eq!(
            (rows[0].pid, rows[0].r, rows[0].w),
            (1234, Some(0.0), Some(4096.0))
        );
        assert_eq!((rows[1].pid, rows[1].r, rows[1].w), (99, None, None));
        // rights that appear between two samples give nothing to compare with yet
        let rows = two_samples("", &io_lines(1234, 700, 700));
        assert_eq!((rows[0].r, rows[0].w), (None, None));
    }

    #[test]
    fn facts_of_new_processes_are_read() {
        let read = parse_facts(
            "/proc/5/status:Uid:\t1000\t1000\t1000\t1000\n@@G\n/proc/5/cgroup:0::/system.slice/x.service\n@@X\n\
             lrwxrwxrwx 1 a a 0 Jan  1 00:00 /proc/5/exe -> /usr/bin/x y\n@@C\n\u{2}5 x\u{1}--token=1\u{1}\u{2}6 \n",
        );
        assert_eq!(read.uid[&5], 1000);
        assert!(read.cgroup[&5].contains("x.service"));
        assert_eq!(read.exe[&5], "/usr/bin/x y");
        assert_eq!(read.cmd[&5], "x --token=1");
        assert!(!read.cmd.contains_key(&6));
    }

    #[test]
    fn containers_are_named_by_their_cgroup() {
        let id = "0123456789abcdef".repeat(4);
        assert_eq!(
            container_of(&format!("0::/system.slice/docker-{id}.scope")).as_deref(),
            Some("0123456789ab")
        );
        assert_eq!(
            container_of("5:cpu:/lxc/web/init.scope").as_deref(),
            Some("web")
        );
        assert_eq!(
            container_of("0::/user.slice/user-1000.slice/session-3.scope"),
            None
        );
    }

    #[test]
    fn the_connection_and_the_system_ask_twice() {
        let viewer = Viewer {
            uid: Some(1000),
            ancestors: HashSet::from([40]),
            ..Default::default()
        };
        let of = |name: &str, pid: u32, uid: u32| {
            let p = Raw {
                pid,
                name: name.into(),
                ..Default::default()
            };
            linux_facts(&p, &viewer, Some(uid), "", None, None, false)
        };
        assert!(of("sshd-session", 7, 0).critical);
        assert!(of("bash", 40, 1000).critical);
        assert!(of("init", 1, 0).critical);
        let mine = of("sleep", 9, 1000);
        assert!(!mine.critical && mine.kind == "own");
    }

    #[test]
    fn only_known_actions_reach_a_command_line() {
        assert_eq!(Action::parse("signal", "HUP"), Some(Action::Signal("HUP")));
        assert_eq!(Action::parse("signal", "HUP; rm -rf /"), None);
        assert_eq!(Action::parse("nice", "20"), None);
        assert_eq!(Action::parse("affinity", "0"), None);
        assert_eq!(Action::parse("run", ""), None);
        let t = |start: &str| {
            vec![Target {
                pid: 5,
                start: start.into(),
            }]
        };
        assert!(action_command(&Action::End, &t("12"))
            .unwrap()
            .ends_with(" d256-act sig TERM 5:12"));
        assert_eq!(action_command(&Action::End, &t("1; reboot")), None);
        assert_eq!(action_command(&Action::Priority(2), &t("12")), None);
    }

    #[test]
    fn what_the_server_says_of_an_action() {
        let targets: Vec<Target> = (1..=4)
            .map(|pid| Target {
                pid,
                start: "1".into(),
            })
            .collect();
        let got = parse_outcomes(
            "d256-act\n1 ok\n2 changed\n3 failed sh: kill: (3) - Operation not permitted\n",
            &targets,
        );
        assert_eq!(
            got.iter().map(|o| o.code).collect::<Vec<_>>(),
            ["ok", "changed", "denied", "failed"]
        );
    }
}
