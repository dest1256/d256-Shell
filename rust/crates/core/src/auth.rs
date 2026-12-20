//! Master password and locking (6(a)): what the start screen shows, the checks of a new master password, the idle timer of
//! the auto-lock. The vault itself is [`crate::vault`]; nothing here keeps a secret.

use crate::paths::DataDirs;
use std::time::{Duration, Instant};

/// A master password is at least this many characters (as in the old version).
pub const MIN_MASTER_CHARS: usize = 8;

/// What the program finds at start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartState {
    /// No vault: the first run, "Create a master password".
    NoVault,
    /// A vault (or only its backup: `vault.bin` lost in the middle of a write) that must be unlocked.
    Locked {
        /// `vault.bin.bak` exists: offer to restore from it.
        backup_exists: bool,
    },
}

/// Look at the data folder.
pub fn start_state(dirs: &DataDirs) -> StartState {
    let bak = dirs.vault_bak().exists();
    if dirs.vault().exists() || bak {
        StartState::Locked { backup_exists: bak }
    } else {
        StartState::NoVault
    }
}

/// Why a new master password was not accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MasterError {
    /// The two entries differ.
    Mismatch,
    /// Shorter than [`MIN_MASTER_CHARS`].
    TooShort,
}

impl MasterError {
    /// The English message (the key of the translation catalogs).
    pub fn message(self) -> &'static str {
        match self {
            MasterError::Mismatch => "The passwords do not match.",
            MasterError::TooShort => "The master password must be at least 8 characters long.",
        }
    }
}

/// The check of the create screen: the entries must agree (checked first, as in the old screen), then the length.
pub fn check_new_master(first: &str, second: &str) -> Result<(), MasterError> {
    if first != second {
        return Err(MasterError::Mismatch);
    }
    if first.chars().count() < MIN_MASTER_CHARS {
        return Err(MasterError::TooShort);
    }
    Ok(())
}

/// The idle timer of the auto-lock (`auto_lock_minutes`; 0 = off). Time is passed in, so tests need no waiting.
#[derive(Debug, Clone, Copy)]
pub struct IdleLock {
    last: Instant,
}

impl IdleLock {
    /// Start counting at `now`.
    pub fn new(now: Instant) -> Self {
        Self { last: now }
    }

    /// The user did something (key, click, wheel, pointer move).
    pub fn bump(&mut self, now: Instant) {
        self.last = now;
    }

    /// Time since the last activity.
    pub fn idle(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.last)
    }

    /// Time left before the lock, or `None` when the auto-lock is off. Used to wake the UI (nothing is redrawn before).
    pub fn remaining(&self, minutes: u32, now: Instant) -> Option<Duration> {
        if minutes == 0 {
            return None;
        }
        Some((Duration::from_secs(u64::from(minutes) * 60)).saturating_sub(self.idle(now)))
    }

    /// Lock now? Never while `blocked` (unsaved changes in an open file: the old version did not lock then either).
    pub fn should_lock(&self, minutes: u32, now: Instant, blocked: bool) -> bool {
        !blocked && self.remaining(minutes, now) == Some(Duration::ZERO)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_master_checks() {
        assert_eq!(check_new_master("abcdefgh", "abcdefgx"), Err(MasterError::Mismatch));
        assert_eq!(check_new_master("short", "short"), Err(MasterError::TooShort));
        assert_eq!(check_new_master("short", "other"), Err(MasterError::Mismatch));
        assert_eq!(check_new_master("абвгдежз", "абвгдежз"), Ok(())); // characters, not bytes
        assert_eq!(check_new_master("абвгде", "абвгде"), Err(MasterError::TooShort));
    }

    #[test]
    fn idle_lock() {
        let t0 = Instant::now();
        let mut l = IdleLock::new(t0);
        let m = |s| t0 + Duration::from_secs(s);
        assert_eq!(l.remaining(0, m(10_000)), None);
        assert!(!l.should_lock(0, m(10_000), false));
        assert!(!l.should_lock(1, m(59), false));
        assert!(l.should_lock(1, m(60), false));
        assert!(!l.should_lock(1, m(600), true)); // unsaved changes
        l.bump(m(50));
        assert!(!l.should_lock(1, m(100), false));
        assert_eq!(l.remaining(1, m(100)), Some(Duration::from_secs(10)));
        assert!(l.should_lock(1, m(110), false));
        // a clock that went back must not lock or panic
        assert!(!l.should_lock(1, t0, false));
    }

    #[test]
    fn start_states() {
        let dir = std::env::temp_dir().join(format!("d256-auth-{}", std::process::id()));
        let dirs = crate::paths::prepare(dir.clone()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(start_state(&dirs), StartState::NoVault);
        std::fs::write(dirs.vault_bak(), b"x").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(start_state(&dirs), StartState::Locked { backup_exists: true });
        std::fs::write(dirs.vault(), b"x").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(start_state(&dirs), StartState::Locked { backup_exists: true });
        std::fs::remove_file(dirs.vault_bak()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(start_state(&dirs), StartState::Locked { backup_exists: false });
        let _ = std::fs::remove_dir_all(dir);
    }
}
