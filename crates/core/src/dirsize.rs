//! The size of folders, counted on request in the background. On a server `du -skx` is run over the connection that
//! is already logged in (the built-in client); where no command can be run (SFTP only, the system `ssh`, no `du`)
//! the folder is walked over SFTP. Folders of this computer are walked directly. Symbolic links are not followed.
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// What is known about one folder.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Folder {
    pub bytes: u64,
    /// Something inside could not be read: the folder holds at least this much.
    pub partial: bool,
    pub done: bool,
    /// Nothing at all could be read.
    pub failed: bool,
    /// `bytes` is the space used on the disk (`du`); else the sizes of the files added up.
    pub disk: bool,
}

/// One request: the folders are counted one after the other.
#[derive(Debug)]
pub struct Job {
    pub paths: Vec<String>,
    /// The connected server; `None`: this computer.
    session: Option<String>,
    cancelled: AtomicBool,
    pub stop: tokio::sync::Notify,
    folders: Mutex<Vec<Folder>>,
}

impl Job {
    fn new(paths: Vec<String>, session: Option<&str>) -> Self {
        Self {
            folders: Mutex::new(vec![Folder::default(); paths.len()]),
            paths,
            session: session.map(str::to_owned),
            cancelled: AtomicBool::new(false),
            stop: tokio::sync::Notify::new(),
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.stop.notify_one();
    }

    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    pub fn update(&self, i: usize, change: impl FnOnce(&mut Folder)) {
        if let Some(f) = self.folders.lock().expect("lock").get_mut(i) {
            change(f);
        }
    }

    pub fn folders(&self) -> Vec<Folder> {
        self.folders.lock().expect("lock").clone()
    }
}

/// The requests that are being counted or wait to be asked about.
#[derive(Default)]
pub struct Jobs {
    next: AtomicU64,
    jobs: Mutex<HashMap<u64, Arc<Job>>>,
}

/// More unfinished requests than a person would make: the oldest are given up.
const MAX_JOBS: usize = 32;

impl Jobs {
    pub fn add(&self, paths: Vec<String>, session: Option<&str>) -> (u64, Arc<Job>) {
        let id = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        let job = Arc::new(Job::new(paths, session));
        let mut jobs = self.jobs.lock().expect("lock");
        while jobs.len() >= MAX_JOBS {
            let Some(old) = jobs.keys().min().copied() else {
                break;
            };
            if let Some(j) = jobs.remove(&old) {
                j.cancel();
            }
        }
        jobs.insert(id, job.clone());
        (id, job)
    }

    /// The figures so far; a finished request is forgotten after this answer. `None`: no such request.
    pub fn poll(&self, id: u64) -> Option<(Vec<Folder>, bool)> {
        let mut jobs = self.jobs.lock().expect("lock");
        let folders = jobs.get(&id)?.folders();
        let finished = folders.iter().all(|f| f.done);
        if finished {
            jobs.remove(&id);
        }
        Some((folders, finished))
    }

    /// The server is being disconnected: nothing goes on counting on it.
    pub fn cancel_session(&self, session: &str) {
        self.jobs.lock().expect("lock").retain(|_, j| {
            let its = j.session.as_deref() == Some(session);
            if its {
                j.cancel();
            }
            !its
        });
    }

    pub fn cancel(&self, id: u64) {
        if let Some(j) = self.jobs.lock().expect("lock").remove(&id) {
            j.cancel();
        }
    }
}

/// A word for the remote shell, whatever bytes the name holds (quotes, spaces, new lines, `$`, a leading `-`).
pub fn quote(path: &str) -> String {
    format!("'{}'", path.replace('\'', "'\\''"))
}

/// First line of the answer: the command is really run (and not swallowed by a server that only speaks SFTP).
const DU_MARK: &str = "d256-du";

/// `du` with a watcher that kills it when the input of the command is closed. A server may not support signals,
/// but it closes the input when the channel or the connection ends.
const DU_SCRIPT: &str = "exec 3<&0; echo d256-du; du -skx -- \"$1\" 3<&- & d=$!; \
                         { cat <&3 >/dev/null; kill $d; } >/dev/null 2>&1 & wait $d";

/// The command for one folder.
pub fn du_command(path: &str) -> String {
    format!("sh -c '{DU_SCRIPT}' {DU_MARK} {}", quote(path))
}

pub fn du_started(out: &[u8]) -> bool {
    out.windows(DU_MARK.len()).any(|w| w == DU_MARK.as_bytes())
}

/// The folders a walk over SFTP stays out of, from `/proc/mounts`; without it at least the ones that are no disk.
pub fn skip_points(mounts: Option<&str>) -> HashSet<String> {
    let found: HashSet<String> = mounts
        .into_iter()
        .flat_map(str::lines)
        .filter_map(|l| l.split(' ').nth(1))
        .filter(|p| *p != "/")
        .map(crate::space::unescape)
        .collect();
    if mounts.is_some_and(|m| !m.trim().is_empty()) {
        return found;
    }
    ["/proc", "/sys", "/dev", "/run"].map(str::to_owned).into()
}

/// The total of `du -sk` ("<KiB>\t<path>"), in bytes. Lines before it (a greeting of the shell) are passed over.
pub fn parse_du(out: &str) -> Option<u64> {
    out.lines().find_map(|l| {
        let (n, _) = l.split_once('\t')?;
        n.parse::<u64>().ok()?.checked_mul(1024)
    })
}

/// Walk a folder of this computer. Links (and junctions) are not followed; on Unix other file systems are not
/// entered, as `du -x`.
pub fn walk_local(job: &Job, i: usize) {
    let root = PathBuf::from(&job.paths[i]);
    #[cfg(unix)]
    let device = {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(&root).map(|m| m.dev()).ok()
    };
    let mut todo = vec![root];
    let (mut bytes, mut partial, mut first) = (0u64, false, true);
    while let Some(dir) = todo.pop() {
        if job.cancelled() {
            return;
        }
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) if first => {
                job.update(i, |f| (f.failed, f.done) = (true, true));
                return;
            }
            Err(_) => {
                partial = true;
                continue;
            }
        };
        first = false;
        for entry in entries {
            // `DirEntry::metadata` does not follow a link
            let Ok(meta) = entry.and_then(|e| e.metadata().map(|m| (e, m))) else {
                partial = true;
                continue;
            };
            let (entry, meta) = meta;
            if meta.is_dir() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::MetadataExt;
                    if Some(meta.dev()) != device {
                        continue;
                    }
                }
                todo.push(entry.path());
            } else if !meta.file_type().is_symlink() {
                bytes = bytes.saturating_add(meta.len());
            }
        }
        job.update(i, |f| (f.bytes, f.partial) = (bytes, partial));
    }
    job.update(i, |f| (f.bytes, f.partial, f.done) = (bytes, partial, true));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    /// A folder of its own for one test, removed afterwards.
    struct Temp(PathBuf);
    #[cfg(unix)]
    impl Temp {
        fn new(name: &str) -> Self {
            let p =
                std::env::temp_dir().join(format!("d256-dirsize-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }
    #[cfg(unix)]
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_name_is_one_word_of_the_shell() {
        assert_eq!(quote("/a b"), "'/a b'");
        assert_eq!(quote("/it's"), "'/it'\\''s'");
        assert_eq!(quote("-x\n$(id)"), "'-x\n$(id)'");
    }

    #[test]
    fn a_walk_stays_out_of_other_file_systems() {
        let mounts = "overlay / overlay rw 0 0\nproc /proc proc rw 0 0\n\
                      //nas/x /mnt/a\\040share cifs rw 0 0\n";
        let skip = skip_points(Some(mounts));
        assert_eq!(skip.len(), 2);
        assert!(skip.contains("/proc") && skip.contains("/mnt/a share"));
        // the list cannot be read: at least what is no disk
        for none in [None, Some("")] {
            let skip = skip_points(none);
            assert!(["/proc", "/sys", "/dev", "/run"]
                .iter()
                .all(|p| skip.contains(*p)));
        }
    }

    /// The command through a real shell and `du`, with names made to break it.
    #[cfg(unix)]
    #[test]
    fn the_command_counts_folders_with_awkward_names() {
        let base = Temp::new("du");
        for name in [
            "with space",
            "it's \"quoted\"",
            "new\nline",
            "-dash",
            "$(touch pwned);`x`",
            "кириллица",
        ] {
            let d = base.path().join(name);
            std::fs::create_dir(&d).unwrap();
            std::fs::write(d.join("f"), vec![1u8; 8192]).unwrap();
            let out = std::process::Command::new("sh")
                .arg("-c")
                .arg(du_command(d.to_str().unwrap()))
                .current_dir(base.path())
                // the input stays open, as that of a channel: closed, it ends the command
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .and_then(|mut c| {
                    let input = c.stdin.take();
                    let out = c.wait_with_output();
                    drop(input);
                    out
                })
                .unwrap();
            let bytes = parse_du(&String::from_utf8_lossy(&out.stdout));
            assert!(
                out.status.success() && bytes >= Some(8192),
                "{name:?}: {out:?}"
            );
        }
        assert!(!base.path().join("pwned").exists());
    }

    #[test]
    fn the_total_of_du_is_read_past_a_greeting() {
        assert_eq!(parse_du("Welcome!\n12\t/x\n"), Some(12 * 1024));
        assert_eq!(parse_du("This account is limited to SFTP\n"), None);
        assert_eq!(parse_du(""), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_local_folder_is_walked_without_following_links() {
        use std::os::unix::fs::PermissionsExt;
        let base = Temp::new("walk");
        let d = base.path().join("d");
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(d.join("a"), vec![0u8; 100]).unwrap();
        std::fs::write(d.join("sub/b"), vec![0u8; 20]).unwrap();
        std::fs::write(base.path().join("outside"), vec![0u8; 5000]).unwrap();
        std::os::unix::fs::symlink(base.path(), d.join("up")).unwrap();
        std::os::unix::fs::symlink(base.path().join("outside"), d.join("link")).unwrap();
        let jobs = Jobs::default();
        let path = d.to_str().unwrap().to_string();
        let count = || {
            let (id, job) = jobs.add(vec![path.clone()], None);
            walk_local(&job, 0);
            let (f, finished) = jobs.poll(id).unwrap();
            assert!(finished && jobs.poll(id).is_none());
            f[0].clone()
        };
        let f = count();
        assert_eq!((f.bytes, f.partial, f.failed), (120, false, false));
        // no right to read a part of it: at least the rest
        std::fs::set_permissions(d.join("sub"), std::fs::Permissions::from_mode(0o000)).unwrap();
        let f = count();
        std::fs::set_permissions(d.join("sub"), std::fs::Permissions::from_mode(0o755)).unwrap();
        // root reads everything: nothing to check then
        if f.partial {
            assert_eq!((f.bytes, f.failed), (100, false));
        }
    }

    #[test]
    fn a_cancelled_request_is_forgotten() {
        let jobs = Jobs::default();
        let (id, job) = jobs.add(vec!["/".into()], None);
        let (other, kept) = jobs.add(vec!["/".into()], Some("s2"));
        let (gone, dropped) = jobs.add(vec!["/".into()], Some("s1"));
        jobs.cancel_session("s1");
        assert!(dropped.cancelled() && jobs.poll(gone).is_none());
        assert!(!kept.cancelled() && jobs.poll(other).is_some());
        jobs.cancel(id);
        assert!(job.cancelled() && jobs.poll(id).is_none());
        walk_local(&job, 0);
        assert!(!job.folders()[0].done);
    }
}
