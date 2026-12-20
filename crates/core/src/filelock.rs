//! An exclusive lock on a sidecar file (`vault.bin.lock`, `settings.json.lock`) held while a data file is read-merged-written, so that
//! several copies of the program (and several threads) never interleave. It is an operating-system lock: it goes away with the
//! process, so a crashed copy never leaves the data folder locked.
use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub struct FileLock {
    file: File,
}

/// `<path>.lock`
pub fn lock_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".lock");
    PathBuf::from(s)
}

impl FileLock {
    /// Wait up to `timeout` for the lock of `path` (the data file's own name; the lock file is `<path>.lock`).
    pub fn acquire(path: &Path, timeout: Duration) -> io::Result<FileLock> {
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(lock_path(path))?;
        let start = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(FileLock { file }),
                Err(TryLockError::WouldBlock) => {
                    if start.elapsed() >= timeout {
                        return Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "another copy of the program is writing the same file",
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(15));
                }
                Err(TryLockError::Error(e)) => return Err(e),
            }
        }
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

/// How long a save waits for another copy to finish its own.
pub const WAIT: Duration = Duration::from_secs(10);
