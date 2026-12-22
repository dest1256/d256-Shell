//! The size of folders, counted on request in the background. On a server `du -skx` is run over the connection that
//! is already logged in (the built-in client); where no command can be run (SFTP only, the system `ssh`, no `du`)
//! the folder is walked over SFTP. Folders of this computer are walked directly. Symbolic links are not followed.
use serde::Serialize;
use std::collections::HashMap;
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
}

/// One request: the folders are counted one after the other.
#[derive(Debug)]
pub struct Job {
    pub paths: Vec<String>,
    cancelled: AtomicBool,
    pub stop: tokio::sync::Notify,
    folders: Mutex<Vec<Folder>>,
}

impl Job {
    fn new(paths: Vec<String>) -> Self {
        Self {
            folders: Mutex::new(vec![Folder::default(); paths.len()]),
            paths,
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
    pub fn add(&self, paths: Vec<String>) -> (u64, Arc<Job>) {
        let id = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        let job = Arc::new(Job::new(paths));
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

/// The command for one folder.
pub fn du_command(path: &str) -> String {
    format!("du -skx -- {}", quote(path))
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
        assert_eq!(du_command("/a b"), "du -skx -- '/a b'");
        assert_eq!(du_command("/it's"), "du -skx -- '/it'\\''s'");
        assert_eq!(du_command("-x\n$(id)"), "du -skx -- '-x\n$(id)'");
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
                .output()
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
            let (id, job) = jobs.add(vec![path.clone()]);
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
        let (id, job) = jobs.add(vec!["/".into()]);
        jobs.cancel(id);
        assert!(job.cancelled() && jobs.poll(id).is_none());
        walk_local(&job, 0);
        assert!(!job.folders()[0].done);
    }
}
