//! "Who uses it": the processes that hold a file, or anything inside a folder, open, run from it or stand in it, and on
//! Linux why a file cannot be removed. Nothing is changed by looking: no handle of another process is closed and no
//! file is opened for writing.
//!
//! Linux, a server or this computer, is read by the same two shell commands: a search over `/proc/<pid>` (descriptors,
//! working folder, program file, mapped files; a file is compared by device and inode) and a description of what was
//! found. A login that cannot run commands is searched over SFTP, by path. Windows is `holders_win`.
use crate::dirsize::quote;
use crate::tasks::{self, Raw};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};

/// The most processes and paths of one process that are reported.
const MOST: usize = 200;
const PATHS: usize = 6;

/// One way a process holds something.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct How {
    /// "open", "cwd", "run", "map" (a mapped file or a loaded module).
    pub kind: &'static str,
    pub path: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Holder {
    pub pid: u32,
    /// Together with the number this names the process for an action.
    pub start: String,
    pub name: String,
    pub user: String,
    pub how: Vec<How>,
    /// Further paths of this process that are not listed.
    pub more: usize,
    /// Ending it needs the second consent.
    pub critical: bool,
    /// It has a window that can be asked to close.
    pub window: bool,
    /// d256 Shell itself: "app" (the program), "tab" (a terminal tab), "session" (file operations of this login).
    pub own: &'static str,
    /// The terminal of the tab.
    pub term: Option<String>,
}

/// Why the system does not let a file be removed or renamed.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Reason {
    /// "readonly", "mount", "immutable", "append", "permission", "sticky".
    pub code: &'static str,
    pub path: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Found {
    /// "linux" or "windows".
    pub os: &'static str,
    pub holders: Vec<Holder>,
    pub reason: Option<Reason>,
    /// Not every process could be looked at.
    pub incomplete: bool,
    /// The search was ended by its time limit.
    pub timed_out: bool,
    /// The path is on a network drive: it may be held on another computer.
    pub remote: bool,
    pub cancelled: bool,
    /// Commands are turned off for this server: only what its files tell was looked at.
    pub commands_off: bool,
    /// Parent of every process, for finding the tab a holder belongs to.
    #[serde(skip)]
    pub parents: HashMap<u32, u32>,
}

impl Found {
    /// `pid` is `root` or was started under it.
    pub fn under(&self, pid: u32, root: u32) -> bool {
        let mut at = pid;
        for _ in 0..64 {
            if at == root {
                return true;
            }
            match self.parents.get(&at) {
                Some(&up) if up > 1 => at = up,
                _ => return false,
            }
        }
        false
    }
}

/// Is `path` the thing `target` or something inside it.
fn within(path: &str, target: &str) -> bool {
    path.strip_prefix(target.trim_end_matches('/'))
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

fn live(path: &str) -> &str {
    path.strip_suffix(" (deleted)").unwrap_or(path)
}

// ------------------------------------------------------------------ Linux: the search

/// The first line of the answer: the command was really run.
pub const MARK: &str = "d256-who";

/// Arguments: the paths. `@T` a path as the system resolves it, `F` whether it is a folder and its device and inode,
/// `NW`/`SK` the folder above does not let it be removed, `A` the attributes; `@@E` a descriptor, working folder or
/// program that is the file itself, `@@L` the links of all processes that name a folder, `@@G` the mapped files.
const SEARCH: &str = ": d256 Shell who uses; echo d256-who; echo \"I $(id -u)\"; \
k=$#; inos=; dirs=; \
for T in \"$@\"; do \
R=; [ -L \"$T\" ] || R=$(readlink -f -- \"$T\" 2>/dev/null); [ -n \"$R\" ] || R=$T; \
P=${R%/*}; [ -n \"$P\" ] || P=/; \
if [ -L \"$T\" ]; then d=l; elif [ -d \"$R\" ]; then d=d; dirs=1; else d=f; fi; \
echo \"@T $d $R\"; \
s=$(stat -c '%d %i' -- \"$R\" 2>/dev/null); echo \"F $s\"; \
[ -w \"$P\" ] && [ -x \"$P\" ] || echo \"NW $P\"; \
[ -k \"$P\" ] && [ ! -O \"$R\" ] && [ ! -O \"$P\" ] && echo \"SK $P\"; \
echo \"A $(lsattr -d -- \"$R\" 2>/dev/null)\"; echo \"A $(lsattr -d -- \"$P\" 2>/dev/null)\"; \
if [ $d = f ]; then \
for f in /proc/[0-9]*/fd/* /proc/[0-9]*/cwd /proc/[0-9]*/exe; do [ \"$f\" -ef \"$R\" ] && echo \"E $f\"; done; \
set -- \"$@\" -e \"$R\"; [ -n \"$s\" ] && set -- \"$@\" -e \" ${s#* } \"; \
elif [ $d = d ]; then set -- \"$@\" -e \"$R\"; fi; \
done; \
shift $k; \
echo @@M; cat /proc/mounts 2>/dev/null; \
[ $# -gt 0 ] || exit 0; \
if [ -n \"$dirs\" ]; then echo @@L; { ls -l /proc/[0-9]*/fd; ls -ld /proc/[0-9]*/cwd /proc/[0-9]*/exe; } 2>/dev/null | grep -F -e /fd: \"$@\"; fi; \
echo @@G; grep -F \"$@\" /proc/[0-9]*/maps /dev/null 2>/dev/null; echo @@Z";

pub fn search_command(paths: &[String]) -> String {
    let mut out = format!("sh -c {} {MARK}", quote(SEARCH));
    for p in paths {
        out.push(' ');
        out.push_str(&quote(p));
    }
    out
}

/// The script and its `$0`, for running it on this computer.
pub fn search_script() -> (&'static str, &'static str) {
    (SEARCH, MARK)
}

/// One of the things asked about.
#[derive(Debug, Clone, Default)]
pub struct Aim {
    pub path: String,
    pub dir: bool,
    pub link: bool,
    pub dev: Option<u64>,
    pub ino: Option<u64>,
    not_writable: bool,
    sticky: bool,
    flags: Vec<String>,
}

/// What the search found.
#[derive(Debug, Default)]
pub struct Search {
    pub uid: Option<u32>,
    pub aims: Vec<Aim>,
    pub how: BTreeMap<u32, Vec<How>>,
    mounts: Vec<(String, String, bool)>,
}

impl Search {
    fn add(&mut self, pid: u32, kind: &'static str, path: &str) {
        let list = self.how.entry(pid).or_default();
        // a program is mapped too: it is named once
        if !list
            .iter()
            .any(|h| h.path == path && (h.kind == kind || (kind == "map" && h.kind == "run")))
        {
            list.push(How {
                kind,
                path: path.to_string(),
            });
        }
    }

    fn wanted(&self, path: &str) -> bool {
        self.aims
            .iter()
            .any(|a| !a.link && (path == a.path || (a.dir && within(path, &a.path))))
    }
}

/// `/proc/<pid>/<rest>`
fn proc_path(text: &str) -> Option<(u32, &str)> {
    let (pid, rest) = text.split_once("/proc/")?.1.split_once('/')?;
    Some((pid.parse().ok()?, rest))
}

fn kind_of(file: &str) -> &'static str {
    match file {
        "cwd" => "cwd",
        "exe" => "run",
        _ => "open",
    }
}

/// The device of `stat` as `maps` writes it.
fn dev_text(dev: u64) -> String {
    let major = ((dev >> 8) & 0xfff) | ((dev >> 32) & !0xfff);
    let minor = (dev & 0xff) | ((dev >> 12) & !0xff);
    format!("{major:02x}:{minor:02x}")
}

fn unescape(mount: &str) -> String {
    mount
        .replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\134", "\\")
}

pub fn parse_search(text: &str) -> Option<Search> {
    let at = text.find(MARK)?;
    let mut out = Search::default();
    let (mut section, mut header) = ("", None::<u32>);
    for line in text[at..].lines().skip(1) {
        if let Some(name) = line.strip_prefix("@@") {
            section = name;
            continue;
        }
        match section {
            "" => {
                if let Some(u) = line.strip_prefix("I ") {
                    out.uid = u.trim().parse().ok();
                } else if let Some(rest) = line.strip_prefix("@T ") {
                    let Some((kind, path)) = rest.split_once(' ') else {
                        continue;
                    };
                    out.aims.push(Aim {
                        path: path.to_string(),
                        dir: kind == "d",
                        link: kind == "l",
                        ..Default::default()
                    });
                } else if let Some((pid, file)) = line.strip_prefix("E ").and_then(proc_path) {
                    let path = out.aims.last().map(|a| a.path.clone()).unwrap_or_default();
                    out.add(pid, kind_of(file), &path);
                } else if let Some(aim) = out.aims.last_mut() {
                    if let Some(f) = line.strip_prefix("F ") {
                        let mut f = f.split_whitespace().map(|v| v.parse().ok());
                        (aim.dev, aim.ino) = (f.next().flatten(), f.next().flatten());
                    } else if line.starts_with("NW ") {
                        aim.not_writable = true;
                    } else if line.starts_with("SK ") {
                        aim.sticky = true;
                    } else if let Some(a) = line.strip_prefix("A ") {
                        aim.flags
                            .push(a.split_whitespace().next().unwrap_or_default().to_string());
                    }
                }
            }
            "M" => {
                let f: Vec<&str> = line.split(' ').collect();
                if f.len() > 3 {
                    let ro = f[3].split(',').any(|o| o == "ro");
                    out.mounts.push((unescape(f[1]), f[2].to_string(), ro));
                }
            }
            "L" => {
                if let Some((pid, "fd:")) = proc_path(line).filter(|_| line.starts_with("/proc/")) {
                    header = Some(pid);
                } else if let Some((left, target)) = line.split_once(" -> ") {
                    let (pid, kind) = match proc_path(left) {
                        Some((pid, file)) => (Some(pid), kind_of(file)),
                        None => (header, "open"),
                    };
                    let target = live(target);
                    if let Some(pid) = pid.filter(|_| out.wanted(target)) {
                        out.add(pid, kind, target);
                    }
                }
            }
            "G" => {
                // "/proc/12/maps:addr perms offset dev inode   path"
                let Some((pid, rest)) = proc_path(line) else {
                    continue;
                };
                let Some(rest) = rest.strip_prefix("maps:") else {
                    continue;
                };
                let mut f = rest.splitn(6, ' ').skip(3);
                let (Some(dev), Some(ino)) = (f.next(), f.next().and_then(|v| v.parse().ok()))
                else {
                    continue;
                };
                let Some(path) = rest.find('/').map(|i| live(&rest[i..])) else {
                    continue;
                };
                let same = out.aims.iter().any(|a| {
                    !a.dir && a.ino == Some(ino) && a.dev.is_some_and(|d| dev_text(d) == dev)
                });
                if same || out.wanted(path) {
                    out.add(pid, "map", path);
                }
            }
            _ => {}
        }
    }
    Some(out)
}

/// The mount a path lies on: the longest mount point above it.
fn mount_of<'a>(
    mounts: &'a [(String, String, bool)],
    path: &str,
) -> Option<&'a (String, String, bool)> {
    mounts
        .iter()
        .filter(|(at, _, _)| within(path, at))
        .max_by_key(|(at, _, _)| at.len())
}

impl Search {
    /// Why removing or renaming is refused, the first reason that holds.
    pub fn reason(&self) -> Option<Reason> {
        let why = |code, path: &str| {
            Some(Reason {
                code,
                path: path.to_string(),
            })
        };
        for a in &self.aims {
            let parent = match a.path.rfind('/') {
                Some(0) | None => "/",
                Some(i) => &a.path[..i],
            };
            if let Some((at, _, true)) = mount_of(&self.mounts, parent) {
                return why("readonly", at);
            }
            if !a.link {
                if let Some((at, _, _)) = self
                    .mounts
                    .iter()
                    .find(|(at, _, _)| *at == a.path || (a.dir && within(at, &a.path)))
                {
                    return why("mount", at);
                }
            }
            // the attributes of the thing itself, then of the folder above
            for (flags, path) in a.flags.iter().zip([a.path.as_str(), parent]) {
                if flags.contains('i') {
                    return why("immutable", path);
                }
                if flags.contains('a') {
                    return why("append", path);
                }
            }
            if a.not_writable {
                return why("permission", parent);
            }
            if a.sticky {
                return why("sticky", parent);
            }
        }
        None
    }

    pub fn network(&self) -> bool {
        const FAR: [&str; 6] = ["nfs", "nfs4", "cifs", "smb3", "fuse.sshfs", "9p"];
        self.aims.iter().any(|a| {
            mount_of(&self.mounts, &a.path).is_some_and(|(_, kind, _)| FAR.contains(&kind.as_str()))
        })
    }
}

// ------------------------------------------------------------------ Linux: who they are

const DESCRIBE: &str = ": d256 Shell who uses; echo d256-who; \
echo \"I $(id -u) $$\"; cat /proc/[0-9]*/stat 2>/dev/null; echo; echo @@U; \
for p in \"$@\"; do grep -H '^Uid:' /proc/$p/status 2>/dev/null; done; echo @@C; \
for p in \"$@\"; do printf '\\002%s ' \"$p\"; head -c 2048 /proc/$p/cmdline 2>/dev/null | tr '\\000\\n\\002' '\\001  '; done; echo; echo @@P; \
cat /etc/passwd 2>/dev/null";

pub fn describe_command(pids: &[u32]) -> String {
    let mut out = format!("sh -c {} {MARK}", quote(DESCRIBE));
    for p in pids {
        out.push_str(&format!(" {p}"));
    }
    out
}

pub fn describe_script() -> (&'static str, &'static str) {
    (DESCRIBE, MARK)
}

/// What is known of the processes that were found.
#[derive(Default)]
pub struct Who {
    /// The shell that answered.
    pub shell: u32,
    pub stats: HashMap<u32, Raw>,
    pub uid: HashMap<u32, u32>,
    pub cmd: HashMap<u32, String>,
    pub users: HashMap<u32, String>,
}

pub fn parse_describe(text: &str) -> Option<Who> {
    let at = text.find(MARK)?;
    let text = &text[at..];
    let (head, rest) = text.split_once("@@U\n")?;
    let (uids, rest) = rest.split_once("@@C\n")?;
    let (cmds, passwd) = rest.split_once("@@P\n").unwrap_or((rest, ""));
    let mut out = Who {
        users: tasks::parse_passwd(passwd),
        ..Default::default()
    };
    for line in head.lines().skip(1) {
        if let Some(rest) = line.strip_prefix("I ") {
            out.shell = rest.split_whitespace().nth(1)?.parse().ok()?;
        } else if let Some(raw) = tasks::parse_stat(line, 4096) {
            out.stats.insert(raw.pid, raw);
        }
    }
    for line in uids.lines() {
        if let Some((pid, rest)) = proc_path(line) {
            if let Some(uid) = rest
                .strip_prefix("status:Uid:")
                .and_then(|v| v.split_whitespace().next()?.parse().ok())
            {
                out.uid.insert(pid, uid);
            }
        }
    }
    for part in cmds.split('\u{2}').skip(1) {
        if let Some((pid, line)) = part.split_once(' ') {
            if let (Ok(pid), Some(cmd)) = (pid.parse(), tasks::command_line(line)) {
                out.cmd.insert(pid, cmd);
            }
        }
    }
    Some(out)
}

/// Put the two answers together. `me`: the program itself, when the search was of this computer.
pub fn linux_found(search: Search, who: &Who, me: Option<u32>) -> Found {
    let parents: HashMap<u32, u32> = who.stats.values().map(|p| (p.pid, p.ppid)).collect();
    // the processes of the search itself
    let mut mine = HashSet::from([who.shell]);
    let children = |of: u32| {
        parents
            .iter()
            .filter(move |(_, &up)| up == of)
            .map(|(&p, _)| p)
    };
    mine.extend(children(who.shell));
    // on a server: the `sshd` the command came through serves the file operations of this login
    let mut sshd = 0;
    let mut at = who.shell;
    while let (None, Some(&up)) = (me, parents.get(&at)) {
        if up <= 1 {
            break;
        }
        if who
            .stats
            .get(&up)
            .is_some_and(|p| p.name.starts_with("sshd") || p.name == "dropbear")
        {
            sshd = up;
            break;
        }
        at = up;
    }
    let reason = search.reason();
    let remote = search.network();
    let mut holders = Vec::new();
    for (&pid, how) in &search.how {
        let Some(p) = who.stats.get(&pid) else {
            continue;
        };
        if mine.contains(&pid) || holders.len() >= MOST {
            continue;
        }
        let own = if me == Some(pid) {
            "app"
        } else if sshd > 0 && (pid == sshd || (p.ppid == sshd && p.name == "sftp-server")) {
            "session"
        } else {
            ""
        };
        let uid = who.uid.get(&pid);
        let name = who
            .cmd
            .get(&pid)
            .and_then(|c| c.split(' ').next()?.rsplit('/').next())
            .filter(|n| p.name.len() == 15 && n.starts_with(&p.name))
            .map_or_else(|| p.name.clone(), str::to_string);
        holders.push(Holder {
            pid,
            start: p.start.to_string(),
            user: uid.map_or_else(String::new, |u| {
                who.users.get(u).cloned().unwrap_or_else(|| u.to_string())
            }),
            critical: pid == 1
                || me == Some(pid)
                || pid == sshd
                || name.starts_with("sshd")
                || name == "systemd",
            name,
            more: how.len().saturating_sub(PATHS),
            how: how.iter().take(PATHS).cloned().collect(),
            own,
            ..Default::default()
        });
    }
    Found {
        os: "linux",
        holders,
        reason,
        remote,
        incomplete: search.uid != Some(0),
        parents,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = "d256-who\nI 1000\n\
@T d /srv/a b\nF 2049 100\nA --------------e------- /srv/a b\nA ----i---------e------- /srv\n\
@T f /srv/f.txt\nF 2049 77\nNW /srv\nE /proc/10/fd/3\nE /proc/10/fd/4\n\
@@M\n/dev/sda1 / ext4 rw,relatime 0 0\nsrv:/x /srv/a\\040b/nfs nfs4 rw 0 0\n\
@@L\n/proc/11/fd:\nlr-x------ 1 u u 64 Jan 1 00:00 3 -> /srv/a b/in.log\nlr-x------ 1 u u 64 Jan 1 00:00 4 -> /srv/a bc\n\
lrwxrwxrwx 1 u u 0 Jan 1 00:00 /proc/12/cwd -> /srv/a b\nlrwxrwxrwx 1 u u 0 Jan 1 00:00 /proc/13/exe -> /srv/a b/tool (deleted)\n\
@@G\n/proc/13/maps:55a0-55a1 r-xp 00000000 08:01 901 /srv/a b/tool (deleted)\n\
/proc/14/maps:7f00-7f01 r--s 00000000 08:01 77                         /elsewhere/link\n\
/proc/15/maps:7f00-7f01 r--s 00000000 08:02 77 /other\n@@Z\n";

    #[test]
    fn the_answer_of_the_search_is_read() {
        let s = parse_search(ANSWER).unwrap();
        let of = |pid| {
            s.how.get(&pid).map(|l| {
                l.iter()
                    .map(|h| (h.kind, h.path.as_str()))
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(of(10), Some(vec![("open", "/srv/f.txt")]));
        assert_eq!(of(11), Some(vec![("open", "/srv/a b/in.log")]));
        assert_eq!(of(12), Some(vec![("cwd", "/srv/a b")]));
        // a program is not listed a second time as mapped
        assert_eq!(of(13), Some(vec![("run", "/srv/a b/tool")]));
        // the same file under another name, by device and inode; the inode of another device is another file
        assert_eq!(of(14), Some(vec![("map", "/elsewhere/link")]));
        assert_eq!(of(15), None);
        assert_eq!(
            s.reason(),
            Some(Reason {
                code: "mount",
                path: "/srv/a b/nfs".into()
            })
        );
        assert!(!s.network());
        assert_eq!(dev_text(2049), "08:01");
    }

    #[test]
    fn the_reason_of_a_refusal() {
        let aim = |answer: &str| {
            let text = format!(
                "d256-who\nI 0\n@T f /d/f\nF 1 2\n{answer}@@M\n/dev/a / ext4 rw 0 0\n@@Z\n"
            );
            parse_search(&text).unwrap().reason().map(|r| r.code)
        };
        assert_eq!(aim("A ----i----- /d/f\n"), Some("immutable"));
        assert_eq!(aim("A ---------- /d/f\nA -----a---- /d\n"), Some("append"));
        assert_eq!(aim("NW /d\n"), Some("permission"));
        assert_eq!(aim("SK /d\n"), Some("sticky"));
        assert_eq!(aim("A \n"), None);
        let ro = "d256-who\nI 0\n@T f /d/f\n@@M\n/dev/a / ext4 rw 0 0\n/dev/b /d ext4 ro,x 0 0\n";
        assert_eq!(parse_search(ro).unwrap().reason().unwrap().code, "readonly");
    }

    #[test]
    fn the_session_itself_is_told_apart() {
        let text = "d256-who\nI 1000 50\n\
20 (sshd-session) S 2 1 1 0 -1 0 0 0 0 0 1 1 0 0 20 0 1 0 5 1 1\n\
50 (sh) S 20 1 1 0 -1 0 0 0 0 0 1 1 0 0 20 0 1 0 9 1 1\n\
21 (sftp-server) S 20 1 1 0 -1 0 0 0 0 0 1 1 0 0 20 0 1 0 6 1 1\n\
30 (bash) S 20 1 1 0 -1 0 0 0 0 0 1 1 0 0 20 0 1 0 7 1 1\n\
@@U\n/proc/30/status:Uid:\t1000\t1000\n@@C\n\u{2}30 -bash\u{1}\n@@P\nann:x:1000:1000::/home/ann:/bin/sh\n";
        let who = parse_describe(text).unwrap();
        let mut search = Search::default();
        for pid in [21, 30, 50] {
            search.add(pid, "cwd", "/d");
        }
        let found = linux_found(search, &who, None);
        let list: Vec<_> = found
            .holders
            .iter()
            .map(|h| (h.pid, h.own, h.user.as_str()))
            .collect();
        assert_eq!(list, [(21, "session", ""), (30, "", "ann")]);
        assert!(found.under(30, 20) && !found.under(20, 30) && found.incomplete);
    }
}
