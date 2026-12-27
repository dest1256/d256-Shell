//! The size of folders, counted on request in the background. On a server `du -skx` is run over the connection that
//! is already logged in (the built-in client); where no command can be run (SFTP only, the system `ssh`, no `du`)
//! the folder is walked over SFTP. Folders of this computer are walked directly. Symbolic links are not followed.
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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
    /// Why nothing could be counted (a message of the program, translated by the interface).
    pub error: Option<String>,
    /// Files and folders inside, where the folder was walked; `du` does not tell them.
    pub files: Option<u64>,
    pub folders: Option<u64>,
}

/// Where the failures are written (the log of the data folder).
pub type Note = Arc<dyn Fn(&str) + Send + Sync>;

/// One request: the folders are counted one after the other.
pub struct Job {
    pub paths: Vec<String>,
    /// The connected server; `None`: this computer.
    session: Option<String>,
    note: Option<Note>,
    cancelled: AtomicBool,
    pub stop: tokio::sync::Notify,
    folders: Mutex<Vec<Folder>>,
}

impl Job {
    fn new(paths: Vec<String>, session: Option<&str>, note: Option<Note>) -> Self {
        Self {
            folders: Mutex::new(vec![Folder::default(); paths.len()]),
            paths,
            note,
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

    /// The figures of a folder; nothing changes a folder that is done (a walk that was given up may still report).
    fn progress(&self, i: usize, bytes: u64, inside: (u64, u64), partial: bool, done: bool) {
        self.update(i, |f| {
            if !f.done {
                (f.bytes, f.partial, f.done) = (bytes, partial, done);
                (f.files, f.folders) = (Some(inside.0), Some(inside.1));
            }
        });
    }

    /// Nothing could be counted: said in the cell, and written to the log.
    pub fn fail(&self, i: usize, reason: impl Into<String>) {
        let reason = reason.into();
        if let (Some(note), Some(path)) = (&self.note, self.paths.get(i)) {
            // a line of the log, not a message of the interface
            note(&["folder size", path, &reason].join(": "));
        }
        self.update(i, |f| {
            (f.failed, f.done, f.error) = (true, true, Some(reason));
        });
    }

    pub fn folders(&self) -> Vec<Folder> {
        self.folders.lock().expect("lock").clone()
    }
}

/// The requests that are being counted or wait to be asked about.
#[derive(Default)]
pub struct Jobs {
    note: Option<Note>,
    next: AtomicU64,
    jobs: Mutex<HashMap<u64, Arc<Job>>>,
}

/// More unfinished requests than a person would make: the oldest are given up.
const MAX_JOBS: usize = 32;

impl Jobs {
    pub fn with_log(note: Note) -> Self {
        Self {
            note: Some(note),
            ..Self::default()
        }
    }

    pub fn add(&self, paths: Vec<String>, session: Option<&str>) -> (u64, Arc<Job>) {
        let id = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        let job = Arc::new(Job::new(paths, session, self.note.clone()));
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

/// A disk that gives nothing for this long is given up (a network drive whose server is gone).
const SILENCE: Duration = Duration::from_secs(20);

/// What a walk tells the one that waits for it.
#[derive(Default)]
struct Beat {
    /// Counts up while the disk answers.
    ticks: AtomicU64,
    given_up: AtomicBool,
}

/// Walk a folder of this computer, its path in the form of the API (`/C:/Users`). Links (and junctions) are not
/// followed; on Unix other file systems are not entered, as `du -x`. No file is opened: the sizes come with the
/// listing, so a file that is only in the cloud (OneDrive) stays there.
pub fn walk_local(job: &Arc<Job>, i: usize) {
    if job.cancelled() {
        return;
    }
    let root = match crate::localfs::real_path(&job.paths[i], cfg!(windows)) {
        Ok(p) => p,
        Err(e) => return job.fail(i, e),
    };
    let walked = job.clone();
    watched(job, i, SILENCE, move |beat| {
        walk_tree(&walked, i, root, beat)
    });
}

/// Run a walk on a thread of its own: a call to a dead network drive may not return for minutes, and neither the
/// answer nor the cancel may wait for it.
fn watched(job: &Job, i: usize, silence: Duration, walk: impl FnOnce(&Beat) + Send + 'static) {
    let beat = Arc::new(Beat::default());
    let (alive, ended) = std::sync::mpsc::channel::<()>();
    let theirs = beat.clone();
    std::thread::spawn(move || {
        walk(&theirs);
        drop(alive);
    });
    let (mut seen, mut since) = (0, Instant::now());
    while ended.recv_timeout(Duration::from_millis(50)) == Err(RecvTimeoutError::Timeout) {
        if job.cancelled() {
            break;
        }
        let ticks = beat.ticks.load(Ordering::Relaxed);
        if ticks != seen {
            (seen, since) = (ticks, Instant::now());
        } else if since.elapsed() >= silence {
            job.fail(i, "The disk does not answer.");
            break;
        }
    }
    beat.given_up.store(true, Ordering::SeqCst);
}

fn walk_tree(job: &Job, i: usize, root: PathBuf, beat: &Beat) {
    #[cfg(unix)]
    let device = {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(&root).map(|m| m.dev()).ok()
    };
    let over = || job.cancelled() || beat.given_up.load(Ordering::SeqCst);
    let mut todo = vec![root];
    let (mut bytes, mut partial, mut first) = (0u64, false, true);
    let (mut files, mut folders) = (0u64, 0u64);
    while let Some(dir) = todo.pop() {
        if over() {
            return;
        }
        let entries = std::fs::read_dir(&dir);
        beat.ticks.fetch_add(1, Ordering::Relaxed);
        let entries = match entries {
            Ok(e) => e,
            Err(e) if first => return job.fail(i, crate::localfs::describe(&e)),
            Err(_) => {
                partial = true;
                continue;
            }
        };
        first = false;
        for entry in entries {
            if over() {
                return;
            }
            beat.ticks.fetch_add(1, Ordering::Relaxed);
            // `DirEntry::metadata` does not follow a link
            let Ok(meta) = entry.and_then(|e| e.metadata().map(|m| (e, m))) else {
                partial = true;
                continue;
            };
            let (entry, meta) = meta;
            // a junction is a link too: neither a folder nor a file here
            if meta.is_dir() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::MetadataExt;
                    if Some(meta.dev()) != device {
                        continue;
                    }
                }
                folders += 1;
                todo.push(entry.path());
            } else if !meta.file_type().is_symlink() {
                files += 1;
                bytes = bytes.saturating_add(meta.len());
            }
        }
        job.progress(i, bytes, (files, folders), partial, false);
    }
    job.progress(i, bytes, (files, folders), partial, true);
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
        // the links are neither files nor folders
        assert_eq!((f.files, f.folders), (Some(2), Some(1)));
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

    #[test]
    fn a_disk_that_does_not_answer_is_given_up_and_the_cancel_does_not_wait_for_it() {
        let said = Arc::new(Mutex::new(Vec::new()));
        let log = said.clone();
        let jobs = Jobs::with_log(Arc::new(move |m: &str| {
            log.lock().unwrap().push(m.to_owned())
        }));
        let (_, job) = jobs.add(vec!["/x".into(), "/y".into()], None);
        let start = Instant::now();
        // as a call that does not return
        watched(&job, 0, Duration::from_millis(200), |_| {
            std::thread::sleep(Duration::from_secs(5))
        });
        let f = job.folders()[0].clone();
        assert!(f.done && f.failed);
        assert_eq!(f.error.as_deref(), Some("The disk does not answer."));
        assert!(said.lock().unwrap()[0].contains("/x"));
        let other = job.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            other.cancel();
        });
        watched(&job, 1, Duration::from_secs(60), |_| {
            std::thread::sleep(Duration::from_secs(5))
        });
        assert!(start.elapsed() < Duration::from_secs(3));
        assert!(!job.folders()[1].done);
    }

    #[test]
    fn a_folder_that_is_not_there_says_why() {
        let jobs = Jobs::default();
        let (_, job) = jobs.add(vec!["/no/such/folder".into(), "relative".into()], None);
        for i in 0..2 {
            walk_local(&job, i);
            let f = job.folders()[i].clone();
            assert!(f.done && f.failed && f.error.is_some(), "{f:?}");
        }
    }

    /// The paths as the panel of a Windows computer sends them.
    #[cfg(windows)]
    #[test]
    fn folders_of_windows_are_counted_by_the_path_of_the_panel() {
        let base = std::env::temp_dir().join(format!("d256-dirsize-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let put = |name: &str, bytes: usize| {
            let p = base.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, vec![1u8; bytes]).unwrap();
        };
        put("outside/f", 5000);
        put("d/Мои игры (2)/файл с пробелом.txt", 100);
        let long = format!("d/{}/{}/f", "a".repeat(150), "б".repeat(150));
        put(&long, 20);
        put("d/closed/f", 7);
        let cmd = |args: &[&str]| {
            let out = std::process::Command::new("cmd")
                .arg("/c")
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}: {out:?}");
        };
        let at = |n: &str| base.join(n).to_string_lossy().into_owned();
        cmd(&["mklink", "/J", &at("d\\junction"), &at("outside")]);
        let ui = |n: &str| crate::localfs::ui_path(&base.join(n), true);
        let jobs = Jobs::default();
        let count = |path: String| {
            let (_, job) = jobs.add(vec![path], None);
            walk_local(&job, 0);
            job.folders()[0].clone()
        };
        let f = count(ui("d"));
        assert_eq!((f.bytes, f.partial, f.failed), (127, false, false), "{f:?}");
        // the junction is not entered and not counted
        assert_eq!((f.files, f.folders), (Some(3), Some(4)), "{f:?}");
        assert_eq!(count(ui("d/Мои игры (2)")).bytes, 100);
        assert_eq!(count(ui(long.trim_end_matches("/f"))).bytes, 20);
        // a folder that cannot be opened: held open so that nobody else may read it. This refuses every account
        let held = {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000; // a folder, not a file
            std::fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
                .open(base.join("d\\closed"))
                .unwrap()
        };
        let (f, closed) = (count(ui("d")), count(ui("d/closed")));
        drop(held);
        assert_eq!((f.bytes, f.partial, f.failed), (120, true, false), "{f:?}");
        assert!(closed.error.is_some(), "{closed:?}");
        // no right to list a folder of it
        let user = std::env::var("USERNAME").unwrap();
        cmd(&["icacls", &at("d\\closed"), "/deny", &format!("{user}:(RD)")]);
        // an elevated administrator with the backup privilege (the ARM runner of GitHub) reads it in spite of that
        let reads_anyway = std::fs::read_dir(base.join("d\\closed")).is_ok();
        let (f, closed) = (count(ui("d")), count(ui("d/closed")));
        cmd(&["icacls", &at("d\\closed"), "/remove:d", &user]);
        cmd(&["rmdir", &at("d\\junction")]);
        std::fs::remove_dir_all(&base).unwrap();
        if reads_anyway {
            let groups = std::process::Command::new("whoami")
                .arg("/groups")
                .output()
                .unwrap();
            let groups = String::from_utf8_lossy(&groups.stdout).into_owned();
            // high or system integrity: only there may the refusal not hold
            assert!(
                groups.contains("S-1-16-12288") || groups.contains("S-1-16-16384"),
                "an account that is not elevated read a folder it was refused"
            );
            assert_eq!((f.bytes, f.partial, f.failed), (127, false, false), "{f:?}");
            return;
        }
        assert_eq!((f.bytes, f.partial, f.failed), (120, true, false), "{f:?}");
        assert_eq!(
            closed.error.as_deref(),
            Some("No access rights."),
            "{closed:?}"
        );
    }
}

/// Reads only, for a check on a real Windows: `D256_DIRSIZE_PATHS=/C:/Users|/I:` (paths as the panel sends them).
#[cfg(all(test, windows))]
#[test]
fn probe_of_local_sizes() {
    let Ok(paths) = std::env::var("D256_DIRSIZE_PATHS") else {
        return;
    };
    for path in paths.split('|') {
        let jobs = Jobs::default();
        let (_, job) = jobs.add(vec![path.to_string()], None);
        let start = Instant::now();
        walk_local(&job, 0);
        println!(
            "PROBE {path}: {:?} in {:?}",
            job.folders()[0],
            start.elapsed()
        );
        match crate::localfs::list(Some(path)) {
            Ok((shown, entries)) => {
                println!("PROBE list {path} -> {shown} ({} entries)", entries.len())
            }
            Err(e) => println!("PROBE list {path}: {e}"),
        }
    }
}
