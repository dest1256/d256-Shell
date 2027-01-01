//! The facts of one process (the lower panel and the properties of the task manager), the network connections of all
//! and the files that are written to. All of it is read only when it is on screen.
//!
//! Linux gives the same text from three sources (the command on a server, SFTP, this computer) and one parser reads it:
//! for a section of one process its `stat` line, `@@B` and what that section reads; `@@DENIED` as the first line of it
//! says that the rights of the user do not give it.
use crate::tasks::parse_stat;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

/// The most entries of one list.
const MOST: usize = 2000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Section {
    General,
    Threads,
    Modules,
    Files,
    Memory,
    Environment,
    Permissions,
}

impl Section {
    pub fn parse(name: &str) -> Option<Section> {
        Some(match name {
            "gen" => Section::General,
            "thr" => Section::Threads,
            "mod" => Section::Modules,
            "files" => Section::Files,
            "mem" => Section::Memory,
            "env" => Section::Environment,
            "perm" => Section::Permissions,
            _ => return None,
        })
    }

    /// The word the script on a server knows it by.
    pub fn word(self) -> &'static str {
        match self {
            Section::General => "gen",
            Section::Threads => "thr",
            Section::Modules => "mod",
            Section::Files => "files",
            Section::Memory => "mem",
            Section::Environment => "env",
            Section::Permissions => "perm",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Thread {
    pub tid: u32,
    /// Processor time used so far; the window makes shares of it.
    pub time_ms: u64,
    /// As the process states: "run", "sleep", "disk", "stop", "zombie", "idle".
    pub state: &'static str,
    /// Its name (Linux) or where it started (Windows).
    pub name: String,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Module {
    pub name: String,
    pub size: u64,
    pub path: String,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct OpenFile {
    pub fd: String,
    /// "file", "socket", "pipe", "device", "other".
    pub kind: &'static str,
    pub path: String,
}

/// A name of the program (a code the window translates) and its value.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Field {
    pub code: String,
    pub value: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Details {
    /// The process has ended (or its number is another one now).
    pub gone: bool,
    /// The rights of this user do not give this section.
    pub denied: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// The service the process belongs to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
    pub threads: Vec<Thread>,
    pub modules: Vec<Module>,
    pub files: Vec<OpenFile>,
    /// Bytes.
    pub memory: Vec<(&'static str, u64)>,
    pub env: Vec<(String, String)>,
    pub perm: Vec<Field>,
}

/// A network connection or a listening port.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Conn {
    /// "TCP" or "UDP".
    pub proto: &'static str,
    pub local: String,
    pub port: u16,
    /// Empty: none.
    pub remote: String,
    /// "LISTEN", "ESTABLISHED", … ; empty for UDP.
    pub state: &'static str,
    /// `None`: the rights of this user do not tell whose it is.
    pub pid: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Connections {
    pub list: Vec<Conn>,
    /// Not every process could be asked for its sockets.
    pub incomplete: bool,
}

pub fn state_word(state: char) -> &'static str {
    match state {
        'R' => "run",
        'D' => "disk",
        'T' | 't' => "stop",
        'Z' | 'X' => "zombie",
        'I' => "idle",
        _ => "sleep",
    }
}

/// What the parser needs besides the text.
#[derive(Default, Clone)]
pub struct Context {
    /// Clock ticks in a second (0: taken for 100).
    pub ticks: u64,
    pub users: HashMap<u32, String>,
}

/// The path after `-> ` of a line of `ls -l`, with the first word (the mode) and the name of the link.
fn link_line(line: &str) -> Option<(&str, &str, &str)> {
    let (left, target) = line.split_once(" -> ")?;
    let mode = left.split(' ').next()?;
    let name = left.rsplit([' ', '/']).next()?;
    Some((mode, name, target))
}

fn file_kind(target: &str) -> &'static str {
    if target.starts_with("socket:") {
        "socket"
    } else if target.starts_with("pipe:") {
        "pipe"
    } else if target.starts_with("/dev/") {
        "device"
    } else if target.starts_with('/') {
        "file"
    } else {
        "other"
    }
}

/// `start`: the process the user chose.
pub fn parse_details(section: Section, text: &str, start: &str, ctx: &Context) -> Details {
    let mut out = Details::default();
    let Some((head, body)) = text.split_once("@@B\n") else {
        out.gone = true;
        return out;
    };
    let same = head
        .lines()
        .find_map(|l| parse_stat(l, 1))
        .is_some_and(|p| p.start.to_string() == start);
    if !same {
        out.gone = true;
        return out;
    }
    let body = match body.strip_prefix("@@DENIED\n") {
        Some(rest) => {
            out.denied = true;
            rest
        }
        None => body,
    };
    match section {
        Section::General => {
            for line in body.lines() {
                if let Some((_, _, target)) = link_line(line) {
                    out.cwd = Some(target.to_string());
                } else if out.service.is_none() {
                    out.service = line
                        .split(['/', ':'])
                        .find(|p| p.ends_with(".service"))
                        .map(str::to_string);
                }
            }
        }
        Section::Threads => {
            let ticks = if ctx.ticks == 0 { 100 } else { ctx.ticks };
            out.threads = body
                .lines()
                .filter_map(|l| parse_stat(l, 1))
                .take(MOST)
                .map(|p| Thread {
                    tid: p.pid,
                    time_ms: p.time.saturating_mul(1000) / ticks,
                    state: state_word(p.state),
                    name: p.name,
                })
                .collect();
        }
        Section::Modules => out.modules = modules(body),
        Section::Files => {
            out.files = body
                .lines()
                .filter_map(link_line)
                .take(MOST)
                .map(|(_, fd, target)| OpenFile {
                    fd: fd.to_string(),
                    kind: file_kind(target),
                    path: target.to_string(),
                })
                .collect();
            out.files
                .sort_by_key(|f| f.fd.parse::<u32>().unwrap_or(u32::MAX));
        }
        Section::Memory => {
            let kb = |key: &str| {
                body.lines().find_map(|l| {
                    let v = l.strip_prefix(key)?.strip_prefix(':')?;
                    Some(v.split_whitespace().next()?.parse::<u64>().ok()? * 1024)
                })
            };
            let resident = kb("VmRSS");
            let shared = kb("RssFile").map(|f| f + kb("RssShmem").unwrap_or(0));
            for (code, value) in [
                ("resident", resident),
                ("private", kb("RssAnon")),
                ("shared", shared),
                ("virtual", kb("VmSize")),
                ("swapped", kb("VmSwap")),
                ("peak", kb("VmHWM")),
            ] {
                if let Some(v) = value {
                    out.memory.push((code, v));
                }
            }
        }
        Section::Environment => {
            out.env = body
                .lines()
                .filter_map(|l| l.split_once('='))
                .filter(|(k, _)| !k.is_empty())
                .take(MOST)
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            out.env.sort();
        }
        Section::Permissions => out.perm = permissions(body, ctx),
    }
    out
}

/// The files mapped to be executed, with the room all their mappings take.
fn modules(maps: &str) -> Vec<Module> {
    let mut all: BTreeMap<&str, (u64, bool)> = BTreeMap::new();
    for line in maps.lines() {
        // "addr-addr perms offset dev inode   /path"
        let mut f = line.split(' ');
        let (Some(range), Some(perms)) = (f.next(), f.next()) else {
            continue;
        };
        let Some(path) = line.find('/').map(|i| &line[i..]) else {
            continue;
        };
        let size = range
            .split_once('-')
            .and_then(|(a, b)| {
                Some(u64::from_str_radix(b, 16).ok()? - u64::from_str_radix(a, 16).ok()?)
            })
            .unwrap_or(0);
        let e = all.entry(path).or_default();
        e.0 += size;
        e.1 |= perms.contains('x');
    }
    all.into_iter()
        .filter(|(_, (_, run))| *run)
        .take(MOST)
        .map(|(path, (size, _))| Module {
            name: path.rsplit('/').next().unwrap_or(path).to_string(),
            size,
            path: path.to_string(),
        })
        .collect()
}

/// Names of the capability bits of Linux, in their order.
const CAPS: [&str; 41] = [
    "chown",
    "dac_override",
    "dac_read_search",
    "fowner",
    "fsetid",
    "kill",
    "setgid",
    "setuid",
    "setpcap",
    "linux_immutable",
    "net_bind_service",
    "net_broadcast",
    "net_admin",
    "net_raw",
    "ipc_lock",
    "ipc_owner",
    "sys_module",
    "sys_rawio",
    "sys_chroot",
    "sys_ptrace",
    "sys_pacct",
    "sys_admin",
    "sys_boot",
    "sys_nice",
    "sys_resource",
    "sys_time",
    "sys_tty_config",
    "mknod",
    "lease",
    "audit_write",
    "audit_control",
    "setfcap",
    "mac_override",
    "mac_admin",
    "syslog",
    "wake_alarm",
    "block_suspend",
    "audit_read",
    "perfmon",
    "bpf",
    "checkpoint_restore",
];

fn permissions(body: &str, ctx: &Context) -> Vec<Field> {
    let (status, rest) = body.split_once("@@N\n").unwrap_or((body, ""));
    let (spaces, groups) = rest.split_once("@@R\n").unwrap_or((rest, ""));
    let of = |key: &str| {
        status
            .lines()
            .find_map(|l| Some(l.strip_prefix(key)?.strip_prefix(':')?.trim()))
    };
    let group_name: HashMap<u32, &str> = groups
        .lines()
        .filter_map(|l| {
            let mut f = l.split(':');
            let name = f.next()?;
            Some((f.nth(1)?.parse().ok()?, name))
        })
        .collect();
    let named = |id: &str, names: &dyn Fn(u32) -> Option<String>| -> String {
        match id.parse().ok().and_then(names) {
            Some(n) => format!("{n} ({id})"),
            None => id.to_string(),
        }
    };
    let user = |u: u32| ctx.users.get(&u).cloned();
    let group = |g: u32| group_name.get(&g).map(|s| s.to_string());
    let mut out = Vec::new();
    let mut add = |code: &str, value: String| {
        out.push(Field {
            code: code.to_string(),
            value,
        });
    };
    let first = |v: &str| v.split_whitespace().next().unwrap_or_default().to_string();
    if let Some(v) = of("Uid") {
        add("user", named(&first(v), &user));
    }
    if let Some(v) = of("Gid") {
        add("group", named(&first(v), &group));
    }
    if let Some(v) = of("Groups") {
        let list: Vec<String> = v.split_whitespace().map(|g| named(g, &group)).collect();
        add("groups", list.join(", "));
    }
    if let Some(bits) = of("CapEff").and_then(|v| u64::from_str_radix(v, 16).ok()) {
        let list: Vec<&str> = CAPS
            .iter()
            .enumerate()
            .filter(|(i, _)| bits & (1 << i) != 0)
            .map(|(_, c)| *c)
            .collect();
        add("capabilities", list.join(", "));
    }
    if let Some(v) = of("Umask") {
        add("umask", v.to_string());
    }
    if let Some(v) = of("NoNewPrivs") {
        add("nnp", v.to_string());
    }
    if let Some(v) = of("Seccomp") {
        add("seccomp", v.to_string());
    }
    // "ls -l" of the two folders: namespaces of the process that are not those of the one who looks
    let (mut lists, mut at) = ([BTreeMap::new(), BTreeMap::new()], 0usize);
    for line in spaces.lines() {
        if line.ends_with("/ns:") {
            at = usize::from(line.contains("/self/"));
        } else if let Some((_, name, target)) = link_line(line) {
            lists[at].insert(name, target);
        }
    }
    let other: Vec<&str> = lists[0]
        .iter()
        .filter(|(n, t)| lists[1].get(*n).is_some_and(|mine| mine != *t))
        .map(|(n, _)| *n)
        .collect();
    if !lists[0].is_empty() {
        add("namespaces", other.join(", "));
    }
    out
}

// ------------------------------------------------------------------ connections

/// An address as `/proc/net` writes it: groups of four bytes, each as a number of the machine (little end first).
fn address(hex: &str) -> Option<(String, u16)> {
    let (ip, port) = hex.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    let mut bytes = Vec::new();
    for word in ip.as_bytes().chunks(8) {
        let v = u32::from_str_radix(std::str::from_utf8(word).ok()?, 16).ok()?;
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    let text = match bytes.len() {
        4 => std::net::Ipv4Addr::from(<[u8; 4]>::try_from(bytes).ok()?).to_string(),
        16 => {
            let v6 = std::net::Ipv6Addr::from(<[u8; 16]>::try_from(bytes).ok()?);
            v6.to_ipv4_mapped()
                .map_or_else(|| v6.to_string(), |v4| v4.to_string())
        }
        _ => return None,
    };
    Some((text, port))
}

pub(crate) fn endpoint(ip: &str, port: u16) -> String {
    if ip.contains(':') {
        format!("[{ip}]:{port}")
    } else {
        format!("{ip}:{port}")
    }
}

const TCP_STATES: [&str; 11] = [
    "ESTABLISHED",
    "SYN_SENT",
    "SYN_RECV",
    "FIN_WAIT1",
    "FIN_WAIT2",
    "TIME_WAIT",
    "CLOSE",
    "CLOSE_WAIT",
    "LAST_ACK",
    "LISTEN",
    "CLOSING",
];

/// `@@P <table>` and the lines of `/proc/net/<table>`, then `@@F` and the `ls -l` of the descriptor folders.
pub fn parse_connections(text: &str, root: bool) -> Connections {
    let (tables, links) = text.split_once("@@F\n").unwrap_or((text, ""));
    let mut owner: HashMap<&str, u32> = HashMap::new();
    let mut pid = None;
    for line in links.lines() {
        if let Some(rest) = line.strip_prefix("/proc/") {
            pid = rest.strip_suffix("/fd:").and_then(|p| p.parse().ok());
        } else if let (Some((_, _, target)), Some(pid)) = (link_line(line), pid) {
            if let Some(inode) = target.strip_prefix("socket:[") {
                owner.entry(inode.trim_end_matches(']')).or_insert(pid);
            }
        }
    }
    let mut list = Vec::new();
    let mut proto = None;
    for line in tables.lines() {
        if let Some(table) = line.strip_prefix("@@P ") {
            proto = Some(if table.starts_with("tcp") {
                "TCP"
            } else {
                "UDP"
            });
            continue;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        let Some(proto) = proto else { continue };
        if f.len() < 10 || list.len() >= MOST {
            continue;
        }
        let (Some((ip, port)), Some((rip, rport))) = (address(f[1]), address(f[2])) else {
            continue;
        };
        let state = match (proto, u8::from_str_radix(f[3], 16)) {
            ("TCP", Ok(s @ 1..=11)) => TCP_STATES[usize::from(s) - 1],
            _ => "",
        };
        list.push(Conn {
            proto,
            local: endpoint(&ip, port),
            port,
            remote: if rport == 0 {
                String::new()
            } else {
                endpoint(&rip, rport)
            },
            state,
            pid: owner.get(f[9]).copied(),
        });
    }
    Connections {
        incomplete: !root && list.iter().any(|c| c.pid.is_none()),
        list,
    }
}

// ------------------------------------------------------------------ files being written

/// For every process of the `ls -l` of its descriptors (`/proc/<pid>/fd:` before each): the file it writes to, or
/// where it writes none the one it reads.
pub fn parse_writing(text: &str) -> BTreeMap<u32, String> {
    let mut best: BTreeMap<u32, (bool, String)> = BTreeMap::new();
    let mut pid = None;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("/proc/") {
            pid = rest
                .strip_suffix("/fd:")
                .and_then(|p| p.parse::<u32>().ok());
        } else if let (Some((mode, _, target)), Some(pid)) = (link_line(line), pid) {
            if file_kind(target) != "file" {
                continue;
            }
            // the mode of the link shows how the file was opened
            let writes = mode.as_bytes().get(2) == Some(&b'w');
            let e = best.entry(pid).or_insert((writes, target.to_string()));
            if writes && !e.0 {
                *e = (writes, target.to_string());
            }
        }
    }
    best.into_iter().map(|(p, (_, f))| (p, f)).collect()
}

// ------------------------------------------------------------------ this computer (Linux)

// Android too: it is not offered there (no "this computer"), but the core has one shape for every system.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod local {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    fn read(path: &str, most: u64) -> std::io::Result<String> {
        use std::io::Read;
        let mut out = Vec::new();
        fs::File::open(path)?.take(most).read_to_end(&mut out)?;
        Ok(String::from_utf8_lossy(&out).into_owned())
    }

    /// A line as `ls -l` would write it.
    fn link(path: &str) -> Option<String> {
        let target = fs::read_link(path).ok()?;
        let writes = fs::symlink_metadata(path).is_ok_and(|m| m.permissions().mode() & 0o200 != 0);
        let mode = if writes { "l-wx" } else { "lr-x" };
        Some(format!("{mode} {path} -> {}\n", target.to_string_lossy()))
    }

    fn fd_lines(pid: u32) -> Option<String> {
        let dir = fs::read_dir(format!("/proc/{pid}/fd")).ok()?;
        Some(
            dir.flatten()
                .take(MOST)
                .filter_map(|e| link(&e.path().to_string_lossy()))
                .collect(),
        )
    }

    pub fn section(pid: u32, section: Section) -> String {
        let p = format!("/proc/{pid}");
        let mut out = read(&format!("{p}/stat"), 4096).unwrap_or_default();
        out.push_str("\n@@B\n");
        let body = match section {
            Section::General => Some(
                link(&format!("{p}/cwd")).unwrap_or_else(|| "@@DENIED\n".into())
                    + &read(&format!("{p}/cgroup"), 8192).unwrap_or_default(),
            ),
            Section::Threads => fs::read_dir(format!("{p}/task")).ok().map(|d| {
                d.flatten()
                    .take(MOST)
                    .filter_map(|e| read(&e.path().join("stat").to_string_lossy(), 4096).ok())
                    .collect()
            }),
            Section::Modules => read(&format!("{p}/maps"), 8 << 20).ok(),
            Section::Files => fd_lines(pid),
            Section::Memory => read(&format!("{p}/status"), 16384).ok(),
            Section::Environment => read(&format!("{p}/environ"), 65536)
                .ok()
                .map(|e| e.replace('\n', " ").replace('\0', "\n")),
            Section::Permissions => {
                let spaces = |dir: &str| -> String {
                    let lines: String = fs::read_dir(dir)
                        .map(|d| {
                            d.flatten()
                                .filter_map(|e| link(&e.path().to_string_lossy()))
                                .collect()
                        })
                        .unwrap_or_default();
                    format!("{dir}:\n{lines}")
                };
                read(&format!("{p}/status"), 16384).ok().map(|s| {
                    format!(
                        "{s}@@N\n{}{}@@R\n{}",
                        spaces(&format!("{p}/ns")),
                        spaces("/proc/self/ns"),
                        read("/etc/group", 1 << 20).unwrap_or_default()
                    )
                })
            }
        };
        out.push_str(&body.unwrap_or_else(|| "@@DENIED\n".into()));
        out
    }

    pub fn context() -> Context {
        // SAFETY: sysconf only reads a setting of the system.
        let ticks = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).unwrap_or(0);
        Context {
            ticks,
            users: crate::tasks::parse_passwd(&read("/etc/passwd", 1 << 20).unwrap_or_default()),
        }
    }

    pub fn details(pid: u32, start: &str, what: Section) -> Details {
        parse_details(what, &section(pid, what), start, &context())
    }

    fn pids() -> impl Iterator<Item = u32> {
        fs::read_dir("/proc")
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.parse().ok())
    }

    pub fn connections() -> Connections {
        let mut text = String::new();
        for table in ["tcp", "tcp6", "udp", "udp6"] {
            text.push_str(&format!("@@P {table}\n"));
            text.push_str(&read(&format!("/proc/net/{table}"), 4 << 20).unwrap_or_default());
        }
        text.push_str("@@F\n");
        for pid in pids() {
            if let Some(lines) = fd_lines(pid) {
                text.push_str(&format!("/proc/{pid}/fd:\n{lines}"));
            }
        }
        // SAFETY: no arguments.
        parse_connections(&text, unsafe { libc::geteuid() } == 0)
    }

    pub fn writing(pids: &[u32]) -> BTreeMap<u32, String> {
        let text: String = pids
            .iter()
            .filter_map(|&p| Some(format!("/proc/{p}/fd:\n{}", fd_lines(p)?)))
            .collect();
        parse_writing(&text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAT: &str = "12 (a b) S 1 12 12 0 -1 0 0 0 0 0 150 50 0 0 20 0 2 0 777 1000 10\n";

    fn details(section: Section, body: &str) -> Details {
        let ctx = Context {
            ticks: 100,
            users: HashMap::from([(1000, "ann".to_string())]),
        };
        parse_details(section, &format!("{STAT}\n@@B\n{body}"), "777", &ctx)
    }

    #[test]
    fn the_sections_of_a_process() {
        assert!(details(Section::Memory, "").memory.is_empty());
        let other = parse_details(
            Section::Memory,
            &format!("{STAT}@@B\n"),
            "1",
            &Context::default(),
        );
        assert!(other.gone);
        assert!(parse_details(Section::Memory, "\n@@B\n", "777", &Context::default()).gone);

        let gen = details(
            Section::General,
            "lrwxrwxrwx 1 a a 0 Jan 1 00:00 /proc/12/cwd -> /srv/my dir\n0::/system.slice/nginx.service\n",
        );
        assert_eq!(
            (gen.cwd.as_deref(), gen.service.as_deref()),
            (Some("/srv/my dir"), Some("nginx.service"))
        );
        assert!(details(Section::Environment, "@@DENIED\n").denied);
        let env = details(Section::Environment, "B=2=3\nA=x y\n=bad\nnoise\n");
        assert_eq!(
            env.env,
            [("A".into(), "x y".into()), ("B".into(), "2=3".into())]
        );
        let thr = details(Section::Threads, STAT);
        assert_eq!((thr.threads[0].tid, thr.threads[0].time_ms), (12, 2000));

        let maps = "1000-3000 r-xp 0 08:01 5 /usr/lib/libc.so.6\n3000-4000 r--p 0 08:01 5 /usr/lib/libc.so.6\n\
5000-6000 r--p 0 08:01 6 /usr/share/data\n7000-8000 rw-p 0 00:00 0 [heap]\n";
        assert_eq!(
            details(Section::Modules, maps).modules,
            [Module {
                name: "libc.so.6".into(),
                size: 0x3000,
                path: "/usr/lib/libc.so.6".into()
            }]
        );

        let files = details(
            Section::Files,
            "total 0\nlrwx 1 a a 64 J 1 00:00 10 -> socket:[5]\nl-wx 1 a a 64 J 1 00:00 2 -> /var/log/x\n",
        );
        let list: Vec<_> = files
            .files
            .iter()
            .map(|f| (f.fd.as_str(), f.kind))
            .collect();
        assert_eq!(list, [("2", "file"), ("10", "socket")]);

        let mem = details(
            Section::Memory,
            "VmRSS:\t 10 kB\nRssAnon:\t6 kB\nRssFile:\t3 kB\nRssShmem:\t1 kB\n",
        );
        assert_eq!(
            mem.memory,
            [("resident", 10240), ("private", 6144), ("shared", 4096)]
        );

        let perm = details(
            Section::Permissions,
            "Uid:\t1000\t1000\nGid:\t5\t5\nGroups:\t5 27\nCapEff:\t0000000000003000\nSeccomp:\t2\n@@N\n\
/proc/12/ns:\nlrwx 1 a a 0 J 1 00:00 net -> net:[2]\nlrwx 1 a a 0 J 1 00:00 pid -> pid:[1]\n\
/proc/self/ns:\nlrwx 1 a a 0 J 1 00:00 net -> net:[1]\nlrwx 1 a a 0 J 1 00:00 pid -> pid:[1]\n@@R\nstaff:x:5:\n",
        );
        let of = |code: &str| {
            perm.perm
                .iter()
                .find(|f| f.code == code)
                .map(|f| f.value.as_str())
        };
        assert_eq!(of("user"), Some("ann (1000)"));
        assert_eq!(of("groups"), Some("staff (5), 27"));
        assert_eq!(of("capabilities"), Some("net_admin, net_raw"));
        assert_eq!(of("namespaces"), Some("net"));
    }

    #[test]
    fn connections_and_written_files() {
        let text = "@@P tcp\n  sl  local_address rem_address   st\n\
   0: 0100007F:0016 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 111 1\n\
   1: 0100A8C0:C350 08080808:01BB 01 00000000:00000000 00:00000000 00000000  1000        0 222 1\n\
@@P tcp6\n   0: 00000000000000000000000001000000:0050 00000000000000000000000000000000:0000 0A 0:0 0:0 0 0 0 333 1\n\
@@P udp\n   5: 00000000:0035 00000000:0000 07 00000000:00000000 00:00000000 00000000     0        0 444 2\n\
@@F\n/proc/7/fd:\nlrwx 1 r r 64 J 1 00:00 3 -> socket:[111]\n/proc/9/fd:\nlrwx 1 r r 64 J 1 00:00 4 -> socket:[222]\n";
        let c = parse_connections(text, false);
        let list: Vec<_> = c
            .list
            .iter()
            .map(|c| (c.proto, c.local.as_str(), c.remote.as_str(), c.state, c.pid))
            .collect();
        assert_eq!(
            list,
            [
                ("TCP", "127.0.0.1:22", "", "LISTEN", Some(7)),
                (
                    "TCP",
                    "192.168.0.1:50000",
                    "8.8.8.8:443",
                    "ESTABLISHED",
                    Some(9)
                ),
                ("TCP", "[::1]:80", "", "LISTEN", None),
                ("UDP", "0.0.0.0:53", "", "", None),
            ]
        );
        assert!(c.incomplete && !parse_connections(text, true).incomplete);

        let files = "/proc/5/fd:\nlr-x 1 a a 64 J 1 00:00 0 -> /etc/conf\nl-wx 1 a a 64 J 1 00:00 1 -> /dev/null\n\
l-wx 1 a a 64 J 1 00:00 2 -> /var/log/a b.log\n/proc/6/fd:\nlrwx 1 a a 64 J 1 00:00 0 -> pipe:[1]\n";
        assert_eq!(
            parse_writing(files),
            BTreeMap::from([(5, "/var/log/a b.log".to_string())])
        );
    }
}
