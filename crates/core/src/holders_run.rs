//! Running the search of [`crate::holders`]: on the server of a session and on a Linux computer.
use crate::holders::{self, Found, Holder, How};
use crate::sftp::conn::SftpConnection;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// A search is given up after this long.
const LIMIT: Duration = Duration::from_secs(30);

/// Ends when the user gives the search up.
async fn given_up(cancel: &AtomicBool) {
    while !cancel.load(Ordering::Relaxed) {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

impl SftpConnection {
    /// Who holds `paths` on the server.
    pub async fn holders(&self, paths: &[String], cancel: &AtomicBool) -> Found {
        let work = async {
            match self.holders_by_command(paths).await {
                Some(found) => found,
                None => self.holders_by_sftp(paths).await,
            }
        };
        let mut found = tokio::select! {
            found = work => found,
            () = given_up(cancel) => Found { os: "linux", cancelled: true, ..Default::default() },
            () = tokio::time::sleep(LIMIT) => Found { os: "linux", timed_out: true, incomplete: true, ..Default::default() },
        };
        found.commands_off = !self.commands_allowed();
        found
    }

    /// `None`: no command can be run over this login.
    async fn holders_by_command(&self, paths: &[String]) -> Option<Found> {
        let answer = self.run_read(holders::search_command(paths), LIMIT).await?;
        let search = holders::parse_search(&answer)?;
        let pids: Vec<u32> = search.how.keys().copied().collect();
        // also without a find: the reason needs no processes
        let who = if pids.is_empty() {
            Default::default()
        } else {
            let answer = self
                .run_read(holders::describe_command(&pids), LIMIT)
                .await?;
            holders::parse_describe(&answer)?
        };
        Some(holders::linux_found(search, &who, None))
    }

    /// Only links can be read over SFTP: the reason of a refusal and mapped files of other names are not found.
    async fn holders_by_sftp(&self, paths: &[String]) -> Found {
        let mut found = Found {
            os: "linux",
            incomplete: self.home_uid != Some(0),
            ..Default::default()
        };
        let sftp = self.light().await;
        let Ok(list) = sftp.read_dir("/proc").await else {
            return found;
        };
        let under = |p: &str| {
            paths.iter().any(|t| {
                p.strip_prefix(t.trim_end_matches('/'))
                    .is_some_and(|r| r.is_empty() || r.starts_with('/'))
            })
        };
        for pid in list.filter_map(|e| e.file_name().parse::<u32>().ok()) {
            let mut how = Vec::new();
            for (file, kind) in [("cwd", "cwd"), ("exe", "run")] {
                if let Ok(p) = sftp.read_link(format!("/proc/{pid}/{file}")).await {
                    if under(&p) {
                        how.push(How { kind, path: p });
                    }
                }
            }
            if let Ok(fds) = sftp.read_dir(format!("/proc/{pid}/fd")).await {
                for fd in fds {
                    let at = format!("/proc/{pid}/fd/{}", fd.file_name());
                    if let Ok(p) = sftp.read_link(at).await {
                        if under(&p) {
                            how.push(How {
                                kind: "open",
                                path: p,
                            });
                        }
                    }
                }
            }
            if how.is_empty() {
                continue;
            }
            let stat = self.read_small(&format!("/proc/{pid}/stat"), 8192).await;
            if let Some(p) = stat.and_then(|t| crate::tasks::parse_stat(t.trim_end(), 4096)) {
                found.parents.insert(pid, p.ppid);
                how.truncate(6);
                found.holders.push(Holder {
                    pid,
                    start: p.start.to_string(),
                    name: p.name,
                    how,
                    ..Default::default()
                });
            }
        }
        found
    }
}

/// Who holds `paths` on this computer.
#[cfg(not(windows))]
pub fn local(paths: &[String], cancel: &AtomicBool) -> Found {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::Instant;

    let run = |script: (&str, &str), args: &[String]| -> Option<String> {
        let mut child = Command::new("sh")
            .arg("-c")
            .arg(script.0)
            .arg(script.1)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut pipe = child.stdout.take()?;
        let reader = std::thread::spawn(move || {
            let mut out = Vec::new();
            let _ = pipe.read_to_end(&mut out);
            out
        });
        let began = Instant::now();
        while child.try_wait().ok()?.is_none() {
            if cancel.load(Ordering::Relaxed) || began.elapsed() > LIMIT {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Some(String::from_utf8_lossy(&reader.join().ok()?).into_owned())
    };
    let gone = || Found {
        os: "linux",
        cancelled: cancel.load(Ordering::Relaxed),
        timed_out: !cancel.load(Ordering::Relaxed),
        incomplete: true,
        ..Default::default()
    };
    let Some(search) = run(holders::search_script(), paths)
        .as_deref()
        .and_then(holders::parse_search)
    else {
        return gone();
    };
    let pids: Vec<String> = search.how.keys().map(u32::to_string).collect();
    let who = if pids.is_empty() {
        Default::default()
    } else {
        match run(holders::describe_script(), &pids)
            .as_deref()
            .and_then(holders::parse_describe)
        {
            Some(who) => who,
            None => return gone(),
        }
    };
    holders::linux_found(search, &who, Some(std::process::id()))
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn our_own_computer_is_searched() {
        let dir = std::env::temp_dir().join(format!("d256 who {}", std::process::id()));
        std::fs::create_dir_all(dir.join("inner")).unwrap();
        let file = dir.join("held");
        std::fs::write(&file, b"x").unwrap();
        let held = std::fs::File::open(&file).unwrap();
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .current_dir(dir.join("inner"))
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(200));
        let text = |p: &std::path::Path| p.to_string_lossy().into_owned();
        let never = AtomicBool::new(false);
        let found = local(&[text(&dir)], &never);
        let by_file = local(&[text(&file)], &never);
        let _ = child.kill();
        let _ = child.wait();
        drop(held);
        let _ = std::fs::remove_dir_all(&dir);
        let me = std::process::id();
        let sleeper = found.holders.iter().find(|h| h.pid == child.id());
        assert!(
            sleeper.is_some_and(|h| h.how.iter().any(|w| w.kind == "cwd")),
            "{found:?}"
        );
        assert!(found.under(child.id(), me));
        assert!(
            by_file
                .holders
                .iter()
                .any(|h| h.pid == me && h.own == "app" && h.critical),
            "{by_file:?}"
        );
        assert!(local(&[text(&file)], &AtomicBool::new(true)).cancelled);
    }
}
