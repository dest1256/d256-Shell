//! The data of the running program (6(a)): the data folder, the settings store, the vault (locked or open), the auto-lock
//! timer. No drawing here, so it is tested without a window. The slow key derivation (Argon2id, 64 MiB) runs on a thread:
//! the window keeps drawing while a master password is checked.

use d256_core::auth::{IdleLock, StartState, start_state};
use d256_core::model::{Tree, ctx_for_server};
use d256_core::paths::DataDirs;
use d256_core::registry::{Ctx, Registry, SettingsStore};
use d256_core::settings::Settings;
use d256_core::vault::{KdfParams, Vault, VaultError};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Instant;
use zeroize::Zeroizing;

/// What a master password is used for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    /// First run: create the vault.
    Create,
    /// Open the vault.
    Unlock,
    /// Replace a damaged `vault.bin` by `vault.bin.bak`.
    Restore,
}

type Outcome = Result<Vault, VaultError>;

/// Everything the program keeps between frames.
pub struct Data {
    /// The data folder.
    pub dirs: DataDirs,
    /// All settings (global, folder, host).
    pub settings: SettingsStore,
    kdf: KdfParams,
    vault: Option<Vault>,
    pending: Option<(Job, Receiver<Outcome>)>,
    idle: IdleLock,
    /// Warnings of opening the settings (a damaged file was replaced by defaults ...), shown once.
    pub warnings: Vec<String>,
}

impl Data {
    /// Open the data folder: clear what the last run left in `run/`, read the settings. The vault stays locked.
    pub fn open(dirs: DataDirs, kdf: KdfParams, now: Instant) -> std::io::Result<Data> {
        d256_core::paths::clear_run(&dirs)?;
        let settings = SettingsStore::open(Registry::standard(), &dirs.settings(), &dirs.settings_v2());
        let warnings = settings.warnings().to_vec();
        Ok(Data {
            dirs,
            settings,
            kdf,
            vault: None,
            pending: None,
            idle: IdleLock::new(now),
            warnings,
        })
    }

    /// What the start screen shows: create, or unlock (with restoring from the backup when there is one).
    pub fn start_state(&self) -> StartState {
        start_state(&self.dirs)
    }

    /// Is the vault open?
    pub fn is_unlocked(&self) -> bool {
        self.vault.is_some()
    }

    /// Is a master password being checked right now?
    pub fn busy(&self) -> Option<Job> {
        self.pending.as_ref().map(|(j, _)| *j)
    }

    /// Start `job` with `master` on a thread (the password is wiped when the thread is done with it). Does nothing while
    /// another job runs.
    pub fn begin(&mut self, job: Job, master: Zeroizing<String>) {
        if self.pending.is_some() || self.vault.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let (path, kdf) = (self.dirs.vault(), self.kdf);
        // the thread is detached: if the window closes meanwhile the process ends anyway
        std::thread::spawn(move || {
            let out = match job {
                Job::Create => Vault::create(&path, &master, kdf),
                Job::Unlock => Vault::unlock(&path, &master),
                Job::Restore => Vault::restore_from_backup(&path, &master),
            };
            let _ = tx.send(out);
        });
        self.pending = Some((job, rx));
    }

    /// Collect the result of the running job. `Some((job, result))` once, when it is finished; an opened vault is kept.
    pub fn poll(&mut self, now: Instant) -> Option<(Job, Result<(), VaultError>)> {
        let (job, rx) = self.pending.as_ref()?;
        let job = *job;
        let got = match rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(VaultError::Crypto("the check was interrupted".into())),
        };
        self.pending = None;
        Some((
            job,
            got.map(|v| {
                self.vault = Some(v);
                self.idle.bump(now);
            }),
        ))
    }

    /// Close the vault: the key and everything decrypted are wiped (`Drop` of `Vault` / `Server`).
    pub fn lock(&mut self) {
        self.vault = None;
    }

    /// The open vault.
    pub fn vault(&self) -> Option<&Vault> {
        self.vault.as_ref()
    }

    /// The open vault, for changes (the caller saves).
    pub fn vault_mut(&mut self) -> Option<&mut Vault> {
        self.vault.as_mut()
    }

    /// The tree of folders and items (empty while locked). Local shell profiles come from the settings.
    pub fn tree(&self) -> Tree {
        let Some(v) = &self.vault else { return Tree::default() };
        let profiles: Vec<(String, String)> = self
            .settings
            .settings()
            .shell_profiles
            .into_iter()
            .map(|p| (p.id.clone(), if p.name.is_empty() { p.id } else { p.name }))
            .collect();
        Tree::build(&v.data, &profiles)
    }

    /// The settings that apply to server `id` (its own and its folders' values over the global ones).
    pub fn settings_for_server(&self, id: &str) -> Settings {
        match &self.vault {
            Some(v) => self.settings.settings_for(&ctx_for_server(&v.data, id)),
            None => self.settings.settings(),
        }
    }

    /// The global settings.
    pub fn global(&self) -> Settings {
        self.settings.settings()
    }

    /// The window got focus: pick up what another running copy saved. Returns the changed keys.
    pub fn on_focus(&mut self) -> Vec<String> {
        self.settings.reload()
    }

    /// The system OpenSSH client: the path of the `ssh_path` setting first, then the usual places and `data\\OpenSSH`.
    /// Slow (it starts `ssh -V`): call it off the UI thread, or when a connection is started.
    pub fn probe_ssh(&self) -> Result<d256_ssh::openssh::OpenSsh, d256_ssh::openssh::ProbeError> {
        let path = self.global().ssh_path;
        d256_ssh::openssh::probe(Some(path.as_str()), &self.dirs.openssh())
    }

    /// `ctx` of the root (global values).
    pub fn root_ctx() -> Ctx {
        Ctx::default()
    }

    /// The user did something.
    pub fn activity(&mut self, now: Instant) {
        self.idle.bump(now);
    }

    /// Time to wake up for the auto-lock (`None` when it is off or the vault is locked).
    pub fn lock_in(&self, now: Instant) -> Option<std::time::Duration> {
        self.vault.as_ref()?;
        self.idle.remaining(self.global().auto_lock_minutes, now)
    }

    /// Lock when the user has been idle longer than `auto_lock_minutes`, unless `blocked` (unsaved changes in an open file).
    /// Returns whether it locked.
    pub fn auto_lock(&mut self, now: Instant, blocked: bool) -> bool {
        if self.vault.is_some() && self.idle.should_lock(self.global().auto_lock_minutes, now, blocked) {
            self.lock();
            return true;
        }
        false
    }

    /// Change the master password (the old one is checked against the file first, like the old version).
    pub fn change_master(&mut self, old: &str, new: &str) -> Result<(), VaultError> {
        Vault::unlock(&self.dirs.vault(), old)?;
        match self.vault.as_mut() {
            Some(v) => v.change_master(new),
            None => Err(VaultError::Crypto("the vault is locked".into())),
        }
    }
}
