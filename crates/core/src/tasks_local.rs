//! The task manager of this computer (see [`crate::tasks`]).
use crate::tasks::Snapshot;

#[cfg(windows)]
#[derive(Default)]
pub struct LocalTasks {
    win: crate::tasks_win::WinTasks,
}

#[cfg(windows)]
impl LocalTasks {
    pub fn sample(&mut self, full: bool) -> Snapshot {
        self.win.sample(full)
    }
}

#[cfg(windows)]
pub use crate::tasks_win::{act, affinity, elevated};

#[cfg(not(windows))]
pub use linux::{act, affinity, elevated, LocalTasks};

#[cfg(not(windows))]
mod linux {
    use super::*;
    use crate::tasks::{self, Action, Linux, Outcome, Read, Target, Tick};
    use std::fs;

    fn text(path: &str) -> Option<String> {
        fs::read(path)
            .ok()
            .map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    fn page() -> u64 {
        // SAFETY: a constant of the system.
        u64::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).unwrap_or(4096)
    }

    fn uid_of(pid: u32) -> Option<u32> {
        let status = text(&format!("/proc/{pid}/status"))?;
        let line = status.lines().find_map(|l| l.strip_prefix("Uid:"))?;
        line.split_whitespace().next()?.parse().ok()
    }

    #[derive(Default)]
    pub struct LocalTasks {
        linux: Linux,
        started: bool,
    }

    impl LocalTasks {
        pub fn sample(&mut self, full: bool) -> Snapshot {
            let fresh = full || !self.started;
            self.started = true;
            if full {
                self.linux.tracker.forget_sent();
            }
            if self.linux.viewer.own_root == 0 {
                let me = std::process::id();
                self.linux.viewer = tasks::Viewer {
                    ticks: ticks(),
                    boot: 0,
                    uid: uid_of(me),
                    users: tasks::parse_passwd(&text("/etc/passwd").unwrap_or_default()),
                    own_root: me,
                    ancestors: Default::default(),
                };
            }
            let page = page();
            let mut list: Vec<_> = fs::read_dir("/proc")
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
                .filter_map(|pid| {
                    let mut p =
                        tasks::parse_stat(text(&format!("/proc/{pid}/stat"))?.trim_end(), page)?;
                    if let Some(io) = text(&format!("/proc/{pid}/io")) {
                        let of = |key: &str| {
                            io.lines()
                                .find_map(|l| l.strip_prefix(key)?.trim().parse().ok())
                        };
                        (p.read, p.write) = (of("read_bytes:"), of("write_bytes:"));
                    }
                    Some(p)
                })
                .collect();
            list.sort_unstable_by_key(|p| p.pid);
            let stat = text("/proc/stat").unwrap_or_default();
            let (total, cores) = tasks::parse_cpu_lines(stat.lines());
            let tick = Tick {
                boot: tasks::boot_time(&stat),
                uptime: text("/proc/uptime")
                    .and_then(|u| u.split_whitespace().next()?.parse().ok())
                    .unwrap_or(0.0),
                total,
                cores,
                ram: text("/proc/meminfo")
                    .and_then(|m| {
                        let v = m.lines().find_map(|l| l.strip_prefix("MemTotal:"))?;
                        v.split_whitespace().next()?.parse::<u64>().ok()
                    })
                    .unwrap_or(0)
                    * 1024,
                list,
            };
            let mut read = Read::default();
            for pid in self.linux.missing(&tick) {
                if let Some(u) = uid_of(pid) {
                    read.uid.insert(pid, u);
                }
                if let Some(g) = text(&format!("/proc/{pid}/cgroup")) {
                    read.cgroup.insert(pid, g);
                }
                if let Ok(e) = fs::read_link(format!("/proc/{pid}/exe")) {
                    read.exe.insert(pid, e.to_string_lossy().into_owned());
                }
                if let Some(c) =
                    text(&format!("/proc/{pid}/cmdline")).and_then(|c| tasks::command_line(&c))
                {
                    read.cmd.insert(pid, c.chars().take(2048).collect());
                }
            }
            let mut snapshot = self.linux.snapshot(tick, &read, true);
            for f in &mut snapshot.facts {
                f.critical |= f.pid == std::process::id();
            }
            snapshot.full = fresh;
            snapshot
        }
    }

    fn ticks() -> u64 {
        // SAFETY: sysconf only reads a setting of the system.
        u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).unwrap_or(0)
    }

    fn start_of(pid: u32) -> Option<String> {
        let stat = text(&format!("/proc/{pid}/stat"))?;
        Some(tasks::parse_stat(stat.trim_end(), 1)?.start.to_string())
    }

    fn last_error(pid: u32) -> Outcome {
        let e = std::io::Error::last_os_error();
        let code = match e.raw_os_error() {
            Some(libc::EPERM | libc::EACCES) => "denied",
            Some(libc::ESRCH) => "gone",
            _ => "failed",
        };
        Outcome::new(pid, code, e.to_string())
    }

    fn signal(name: &str) -> i32 {
        match name {
            "TERM" => libc::SIGTERM,
            "INT" => libc::SIGINT,
            "HUP" => libc::SIGHUP,
            "KILL" => libc::SIGKILL,
            "QUIT" => libc::SIGQUIT,
            "USR1" => libc::SIGUSR1,
            "USR2" => libc::SIGUSR2,
            "STOP" => libc::SIGSTOP,
            _ => libc::SIGCONT,
        }
    }

    /// The affinity of every thread of the process.
    fn pin(pid: u32, mask: u64) -> bool {
        let threads: Vec<i32> = fs::read_dir(format!("/proc/{pid}/task"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.parse().ok())
            .collect();
        !threads.is_empty()
            && threads.iter().all(|&tid| {
                // SAFETY: a zeroed set filled with processor numbers below 64.
                unsafe {
                    let mut set: libc::cpu_set_t = std::mem::zeroed();
                    for i in 0..64 {
                        if mask & (1 << i) != 0 {
                            libc::CPU_SET(i, &mut set);
                        }
                    }
                    libc::sched_setaffinity(tid, std::mem::size_of_val(&set), &set) == 0
                }
            })
    }

    fn act_one(action: &Action, t: &Target) -> Outcome {
        match start_of(t.pid) {
            None => return Outcome::new(t.pid, "gone", ""),
            Some(s) if s != t.start => return Outcome::new(t.pid, "changed", ""),
            Some(_) => {}
        }
        // never 0 or a negative number: those mean whole groups of processes
        let Ok(pid) = i32::try_from(t.pid) else {
            return Outcome::new(t.pid, "failed", "");
        };
        if pid <= 0 {
            return Outcome::new(t.pid, "failed", "");
        }
        // SAFETY: plain values.
        let ok = unsafe {
            match action {
                Action::End | Action::Close => libc::kill(pid, libc::SIGTERM) == 0,
                Action::Suspend => libc::kill(pid, libc::SIGSTOP) == 0,
                Action::Resume => libc::kill(pid, libc::SIGCONT) == 0,
                Action::Signal(s) => libc::kill(pid, signal(s)) == 0,
                Action::Nice(n) => libc::setpriority(libc::PRIO_PROCESS, t.pid, *n) == 0,
                Action::Affinity(m) => pin(t.pid, *m),
                Action::Priority(_) => return Outcome::new(t.pid, "failed", ""),
            }
        };
        if ok {
            Outcome::new(t.pid, "ok", "")
        } else {
            last_error(t.pid)
        }
    }

    pub fn act(action: &Action, targets: &[Target]) -> Vec<Outcome> {
        targets.iter().map(|t| act_one(action, t)).collect()
    }

    /// Administrator rights are asked for on Windows only.
    pub fn elevated(_: &Action, targets: &[Target]) -> Vec<Outcome> {
        targets
            .iter()
            .map(|t| Outcome::new(t.pid, "failed", ""))
            .collect()
    }

    pub fn affinity(pid: u32) -> Option<String> {
        let status = text(&format!("/proc/{pid}/status"))?;
        status
            .lines()
            .find_map(|l| l.strip_prefix("Cpus_allowed_list:"))
            .map(|v| v.trim().to_string())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::process::Command;

        #[test]
        fn our_own_process_is_seen_and_acted_on() {
            let mut child = Command::new("sleep").arg("60").spawn().unwrap();
            let pid = child.id();
            let mut tasks = LocalTasks::default();
            let s = tasks.sample(true);
            assert!(s.full && s.actions && s.cores > 0 && s.ram > 0);
            let f = s.facts.iter().find(|f| f.pid == pid).unwrap();
            assert_eq!((f.name.as_str(), f.kind), ("sleep", "d256"));
            assert_eq!(f.cmd.as_deref(), Some("sleep 60"));
            let row = s.procs.iter().find(|p| p.pid == pid).unwrap();
            let t = [Target {
                pid,
                start: row.start.clone(),
            }];
            let old = [Target {
                pid,
                start: "1".into(),
            }];
            assert_eq!(act(&Action::End, &old)[0].code, "changed");
            assert_eq!(act(&Action::Suspend, &t)[0].code, "ok");
            std::thread::sleep(std::time::Duration::from_millis(100));
            let s = tasks.sample(false);
            assert_eq!(s.procs.iter().find(|p| p.pid == pid).unwrap().state, "stop");
            assert!(!s.full && !s.facts.iter().any(|f| f.pid == pid));
            assert_eq!(act(&Action::Resume, &t)[0].code, "ok");
            assert_eq!(act(&Action::Nice(5), &t)[0].code, "ok");
            // one of the processors it may run on: the first of the computer need not be one of them
            let allowed = affinity(pid).expect("processors");
            let one: u32 = allowed.split([',', '-']).next().unwrap().parse().unwrap();
            assert_eq!(act(&Action::Affinity(1 << one), &t)[0].code, "ok");
            assert_eq!(affinity(pid), Some(one.to_string()));
            assert_eq!(act(&Action::End, &t)[0].code, "ok");
            child.wait().unwrap();
            assert_eq!(act(&Action::End, &t)[0].code, "gone");
        }
    }
}
