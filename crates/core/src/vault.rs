//! Encrypted vault: Argon2id -> XChaCha20-Poly1305. File layout:
//!
//! `magic "SHPV"(4) | version(1) | m_cost KiB (u32 LE) | t_cost (u32 LE) | p_cost (u32 LE) | salt(16) | nonce(24) | ciphertext+tag`
//!
//! The whole header (everything before the ciphertext) is the AEAD associated data, so any change
//! to it (or to the ciphertext) fails authentication.
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{Key, KeyInit, XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use zeroize::{Zeroize, Zeroizing};

const MAGIC: &[u8; 4] = b"SHPV";
const FORMAT_VERSION: u8 = 1;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const HEADER_LEN: usize = 4 + 1 + 4 + 4 + 4 + SALT_LEN + NONCE_LEN;
const TAG_LEN: usize = 16;

// Sanity limits for parameters read from an (untrusted) file header.
const MAX_M_COST_KIB: u32 = 1 << 20; // 1 GiB
const MAX_T_COST: u32 = 20;
const MAX_P_COST: u32 = 16;

#[derive(Debug)]
pub enum VaultError {
    /// No vault file. `backup_exists` tells the UI whether recovery from `.bak` is possible.
    Missing {
        backup_exists: bool,
    },
    /// File is structurally broken (bad magic, truncated, absurd parameters).
    Corrupt(String),
    UnsupportedVersion(u8),
    /// AEAD authentication failed: wrong master password OR the file was modified.
    AuthFailed,
    Io(std::io::Error),
    Crypto(String),
    /// Another copy of the program re-encrypted the vault under a different master password: nothing can be merged.
    ChangedElsewhere,
}

impl std::fmt::Display for VaultError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing {
                backup_exists: true,
            } => {
                write!(
                    f,
                    "The vault file was not found, but there is a backup (vault.bin.bak)."
                )
            }
            Self::Missing { .. } => write!(f, "The vault was not found."),
            Self::Corrupt(d) => write!(f, "The vault file is damaged ({d})."),
            Self::UnsupportedVersion(v) => {
                write!(f, "Unsupported vault format version: {v}.")
            }
            Self::AuthFailed => write!(
                f,
                "Wrong master password, or the vault file was changed or damaged."
            ),
            Self::Io(e) => write!(f, "Error accessing the vault file: {e}"),
            Self::Crypto(e) => write!(f, "Encryption error: {e}"),
            Self::ChangedElsewhere => write!(
                f,
                "The vault was re-encrypted by another copy of the program with a different master password. Lock it and unlock it with the current password."
            ),
        }
    }
}

impl std::error::Error for VaultError {}

impl From<std::io::Error> for VaultError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KdfParams {
    pub m_cost_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl Default for KdfParams {
    fn default() -> Self {
        Self {
            m_cost_kib: 64 * 1024,
            t_cost: 3,
            p_cost: 1,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
    /// "ssh" (terminal + files, the default) or "sftp" (files only: no terminal is ever started for it).
    #[serde(default = "default_kind", skip_serializing_if = "is_ssh")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh_extra_args: Option<String>,
    /// Private key file for key login (the path only: the key itself stays where it is).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_path: Option<String>,
    /// Passphrase of that key, if the user chose to save it (encrypted with the rest of the vault).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key_passphrase: String,
    /// The private key itself (the text of the key file), when the user chose to keep it in the vault: it is then
    /// encrypted with everything else and `key_path` is empty. Programs older than 1.8 ignore this field.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key_data: String,
    pub created: u64,
    pub updated: u64,
}

fn default_kind() -> String {
    "ssh".into()
}

fn is_ssh(k: &String) -> bool {
    k == "ssh"
}

impl Drop for Server {
    fn drop(&mut self) {
        self.password.zeroize();
        self.key_passphrase.zeroize();
        self.key_data.zeroize();
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct VaultData {
    pub servers: Vec<Server>,
    /// Free-form notes, encrypted with everything else. Programs older than 1.1 ignore this field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,
    /// Scripts written in the built-in editor: the file bytes (base64), encrypted with everything else.
    /// Programs older than 1.2 ignore this field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scripts: Vec<VaultScript>,
    /// Folders to organise anything (servers, SFTP connections, terminals, scripts, notes). Programs older than 1.9
    /// ignore this field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<Folder>,
    /// Which folder an item is in: `kind:id` (`server:<id>`, `profile:<id>`, `script:<id>`, `note:<id>`) -> folder id.
    /// An item that is in no folder has no entry.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub placement: std::collections::BTreeMap<String, String>,
}

/// A folder of the user (they nest).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Folder {
    pub id: String,
    pub name: String,
    /// `None` = at the top.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
}

/// A script of the user, kept as exact file bytes (encoding, BOM and line endings stay as they are).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VaultScript {
    pub name: String,
    /// base64 of the file bytes
    pub data: String,
    pub created: u64,
    pub updated: u64,
}

impl VaultScript {
    pub fn new(name: String, bytes: &[u8], now: u64) -> Self {
        use base64ct::{Base64, Encoding};
        Self {
            name,
            data: Base64::encode_string(bytes),
            created: now,
            updated: now,
        }
    }

    pub fn bytes(&self) -> Vec<u8> {
        use base64ct::{Base64, Encoding};
        Base64::decode_vec(&self.data).unwrap_or_default()
    }

    pub fn set_bytes(&mut self, bytes: &[u8], now: u64) {
        use base64ct::{Base64, Encoding};
        self.data = Base64::encode_string(bytes);
        self.updated = now;
    }
}

impl Drop for VaultScript {
    fn drop(&mut self) {
        self.data.zeroize();
    }
}

/// A note the user keeps in the vault (any title, any text).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Note {
    pub id: String,
    pub title: String,
    pub text: String,
    pub created: u64,
    pub updated: u64,
}

impl Drop for Note {
    fn drop(&mut self) {
        self.text.zeroize();
        self.title.zeroize();
    }
}

pub struct Vault {
    path: PathBuf,
    key: Zeroizing<[u8; 32]>,
    params: KdfParams,
    salt: [u8; SALT_LEN],
    pub data: VaultData,
    /// What the file held when this copy last read or wrote it: the common ancestor of the three-way merge on save.
    base: VaultData,
    /// What the last merges say to the user (conflicts of one item changed by two copies); taken by [`Vault::take_notices`].
    notices: Vec<Notice>,
}

/// A message for the user with its arguments (the UI translates `msg` and fills `{0}`, `{1}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Notice {
    pub msg: String,
    pub args: Vec<String>,
}

fn random<const N: usize>() -> Result<[u8; N], VaultError> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).map_err(|e| VaultError::Crypto(format!("RNG: {e}")))?;
    Ok(b)
}

fn derive_key(
    password: &str,
    salt: &[u8],
    p: KdfParams,
) -> Result<Zeroizing<[u8; 32]>, VaultError> {
    let params = Params::new(p.m_cost_kib, p.t_cost, p.p_cost, Some(32))
        .map_err(|e| VaultError::Crypto(format!("KDF params: {e}")))?;
    let mut key = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, key.as_mut())
        .map_err(|e| VaultError::Crypto(format!("KDF: {e}")))?;
    Ok(key)
}

fn bak_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".bak");
    PathBuf::from(s)
}

fn tmp_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".tmp");
    PathBuf::from(s)
}

/// Points at which `write_atomic` can be made to fail, for crash simulation in tests.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CrashAt {
    Never,
    AfterTmpWritten,
    AfterBackupRename,
}

/// `vault.bin.tmp` -> fsync -> current becomes `.bak` -> tmp becomes `vault.bin`.
fn write_atomic(path: &Path, bytes: &[u8], crash: CrashAt) -> std::io::Result<()> {
    let tmp = tmp_path(path);
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    if crash == CrashAt::AfterTmpWritten {
        return Err(std::io::Error::other("simulated crash after tmp written"));
    }
    if path.exists() {
        fs::rename(path, bak_path(path))?;
    }
    if crash == CrashAt::AfterBackupRename {
        return Err(std::io::Error::other("simulated crash after backup rename"));
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

impl Vault {
    pub fn exists(path: &Path) -> bool {
        path.exists()
    }

    /// Create a new vault file (fails if one already exists).
    pub fn create(path: &Path, master: &str, params: KdfParams) -> Result<Vault, VaultError> {
        if path.exists() {
            return Err(VaultError::Corrupt("the file already exists".into()));
        }
        let salt = random::<SALT_LEN>()?;
        let key = derive_key(master, &salt, params)?;
        let mut v = Vault {
            path: path.to_path_buf(),
            key,
            params,
            salt,
            data: VaultData::default(),
            base: VaultData::default(),
            notices: Vec::new(),
        };
        v.write_locked(false)?;
        Ok(v)
    }

    /// Unlock the vault at `path`. If it is missing but `.bak` exists, returns `Missing{backup_exists:true}`.
    pub fn unlock(path: &Path, master: &str) -> Result<Vault, VaultError> {
        let bytes = match fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(VaultError::Missing {
                    backup_exists: bak_path(path).exists(),
                })
            }
            Err(e) => return Err(e.into()),
        };
        Self::open_bytes(path, &bytes, master)
    }

    /// Replace a broken `vault.bin` with `vault.bin.bak` after verifying that the backup unlocks
    /// with `master`. The broken file is kept as `vault.bin.corrupt`.
    pub fn restore_from_backup(path: &Path, master: &str) -> Result<Vault, VaultError> {
        let bak = bak_path(path);
        let bytes = fs::read(&bak).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                VaultError::Missing {
                    backup_exists: false,
                }
            } else {
                e.into()
            }
        })?;
        let v = Self::open_bytes(path, &bytes, master)?;
        if path.exists() {
            let mut c = path.as_os_str().to_owned();
            c.push(".corrupt");
            fs::rename(path, PathBuf::from(c))?;
        }
        fs::copy(&bak, path)?;
        Ok(v)
    }

    /// The key of this vault (Argon2id of the master password and the salt of the file), for unlocking without typing
    /// the password: Android keeps it encrypted by a fingerprint-bound key of the system. A new master password means a
    /// new salt and key, so an old copy opens nothing.
    pub fn quick_unlock_key(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(*self.key)
    }

    /// Open the vault with [`Vault::quick_unlock_key`].
    pub fn unlock_with_key(path: &Path, key: &[u8; 32]) -> Result<Vault, VaultError> {
        let bytes = fs::read(path)?;
        Self::decrypt(path, &bytes, |_, _| Ok(Zeroizing::new(*key)))
    }

    fn open_bytes(path: &Path, bytes: &[u8], master: &str) -> Result<Vault, VaultError> {
        Self::decrypt(path, bytes, |salt, params| derive_key(master, salt, params))
    }

    fn decrypt(
        path: &Path,
        bytes: &[u8],
        key: impl FnOnce(&[u8], KdfParams) -> Result<Zeroizing<[u8; 32]>, VaultError>,
    ) -> Result<Vault, VaultError> {
        Self::decrypt_as(MAGIC, path, bytes, key)
    }

    fn decrypt_as(
        magic: &[u8],
        path: &Path,
        bytes: &[u8],
        key: impl FnOnce(&[u8], KdfParams) -> Result<Zeroizing<[u8; 32]>, VaultError>,
    ) -> Result<Vault, VaultError> {
        if bytes.len() < HEADER_LEN + TAG_LEN || &bytes[..4] != magic {
            return Err(VaultError::Corrupt("invalid header".into()));
        }
        if bytes[4] != FORMAT_VERSION {
            return Err(VaultError::UnsupportedVersion(bytes[4]));
        }
        let u32_at = |o: usize| u32::from_le_bytes(bytes[o..o + 4].try_into().expect("4 bytes"));
        let params = KdfParams {
            m_cost_kib: u32_at(5),
            t_cost: u32_at(9),
            p_cost: u32_at(13),
        };
        if params.m_cost_kib > MAX_M_COST_KIB
            || params.t_cost == 0
            || params.t_cost > MAX_T_COST
            || params.p_cost == 0
            || params.p_cost > MAX_P_COST
        {
            return Err(VaultError::Corrupt("invalid KDF parameters".into()));
        }
        let salt: [u8; SALT_LEN] = bytes[17..17 + SALT_LEN].try_into().expect("salt");
        let nonce = &bytes[17 + SALT_LEN..HEADER_LEN];
        let key = key(&salt, params)?;
        let cipher = XChaCha20Poly1305::new(&Key::from(*key));
        let nonce = XNonce::try_from(nonce).map_err(|_| VaultError::Corrupt("nonce".into()))?;
        let plain = Zeroizing::new(
            cipher
                .decrypt(
                    &nonce,
                    Payload {
                        msg: &bytes[HEADER_LEN..],
                        aad: &bytes[..HEADER_LEN],
                    },
                )
                .map_err(|_| VaultError::AuthFailed)?,
        );
        let data: VaultData = serde_json::from_slice(&plain)
            .map_err(|e| VaultError::Corrupt(format!("content: {e}")))?;
        Ok(Vault {
            path: path.to_path_buf(),
            key,
            params,
            salt,
            base: data.clone(),
            data,
            notices: Vec::new(),
        })
    }

    /// `data` encrypted under `password` in the layout of the vault, with a signature of its own (the export of
    /// servers, see `exchange`).
    pub(crate) fn seal(
        magic: &[u8; 4],
        data: &VaultData,
        password: &str,
        params: KdfParams,
    ) -> Result<Vec<u8>, VaultError> {
        let salt = random::<SALT_LEN>()?;
        let v = Vault {
            path: PathBuf::new(),
            key: derive_key(password, &salt, params)?,
            params,
            salt,
            data: data.clone(),
            base: VaultData::default(),
            notices: Vec::new(),
        };
        let mut out = v.encode_as(magic)?;
        out.shrink_to_fit();
        Ok(out)
    }

    /// Open what [`Vault::seal`] made, or a vault file itself (`vault.bin` of another computer).
    pub(crate) fn unseal(
        magic: &[u8; 4],
        bytes: &[u8],
        password: &str,
    ) -> Result<VaultData, VaultError> {
        let expect: &[u8] = if bytes.starts_with(magic) {
            magic
        } else {
            MAGIC
        };
        let v = Self::decrypt_as(expect, Path::new(""), bytes, |salt, params| {
            derive_key(password, salt, params)
        })?;
        Ok(v.data)
    }

    fn encode(&self) -> Result<Vec<u8>, VaultError> {
        self.encode_as(MAGIC)
    }

    fn encode_as(&self, magic: &[u8; 4]) -> Result<Vec<u8>, VaultError> {
        let nonce = random::<NONCE_LEN>()?; // fresh nonce for every write
        let mut out = Vec::with_capacity(HEADER_LEN + 256);
        out.extend_from_slice(magic);
        out.push(FORMAT_VERSION);
        out.extend_from_slice(&self.params.m_cost_kib.to_le_bytes());
        out.extend_from_slice(&self.params.t_cost.to_le_bytes());
        out.extend_from_slice(&self.params.p_cost.to_le_bytes());
        out.extend_from_slice(&self.salt);
        out.extend_from_slice(&nonce);
        let plain = Zeroizing::new(
            serde_json::to_vec(&self.data).map_err(|e| VaultError::Crypto(e.to_string()))?,
        );
        let cipher = XChaCha20Poly1305::new(&Key::from(*self.key));
        let ct = cipher
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: &plain,
                    aad: &out,
                },
            )
            .map_err(|_| VaultError::Crypto("encrypt".into()))?;
        out.extend_from_slice(&ct);
        Ok(out)
    }

    /// Save for several copies of the program: under the lock of the file, what the file holds now is merged with this copy's
    /// changes (item by item, by id; see [`merge_data`]) and written; this copy goes on with the merged data. When both copies
    /// changed the same item the last save (this one) wins and a notice says so.
    pub fn save(&mut self) -> Result<(), VaultError> {
        self.write_locked(true)
    }

    fn write_locked(&mut self, merge: bool) -> Result<(), VaultError> {
        let _lock = crate::filelock::FileLock::acquire(&self.path, crate::filelock::WAIT)?;
        if merge {
            if let Some(theirs) = self.read_current()? {
                if theirs != self.base {
                    let (merged, notes) = merge_data(&self.base, &self.data, &theirs);
                    self.data = merged;
                    self.notices.extend(notes);
                }
            }
        }
        write_atomic(&self.path, &self.encode()?, CrashAt::Never)?;
        self.base = self.data.clone();
        Ok(())
    }

    /// The data of the file as it is now, read with this copy's key; `None` when there is no file. A file under another salt or
    /// key was re-encrypted by someone else.
    fn read_current(&self) -> Result<Option<VaultData>, VaultError> {
        let bytes = match fs::read(&self.path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        if bytes.len() < HEADER_LEN + TAG_LEN || &bytes[..4] != MAGIC {
            return Err(VaultError::Corrupt("invalid header".into()));
        }
        if bytes[17..17 + SALT_LEN] != self.salt {
            return Err(VaultError::ChangedElsewhere);
        }
        let nonce = XNonce::try_from(&bytes[17 + SALT_LEN..HEADER_LEN])
            .map_err(|_| VaultError::Corrupt("nonce".into()))?;
        let cipher = XChaCha20Poly1305::new(&Key::from(*self.key));
        let plain = Zeroizing::new(
            cipher
                .decrypt(
                    &nonce,
                    Payload {
                        msg: &bytes[HEADER_LEN..],
                        aad: &bytes[..HEADER_LEN],
                    },
                )
                .map_err(|_| VaultError::ChangedElsewhere)?,
        );
        serde_json::from_slice(&plain)
            .map(Some)
            .map_err(|e| VaultError::Corrupt(format!("content: {e}")))
    }

    /// Pick up what another copy of the program wrote (called when the window gets the focus). Returns whether anything changed.
    pub fn refresh(&mut self) -> Result<bool, VaultError> {
        let Some(theirs) = self.read_current()? else {
            return Ok(false);
        };
        if theirs == self.base {
            return Ok(false);
        }
        let (merged, notes) = merge_data(&self.base, &self.data, &theirs);
        let changed = merged != self.data;
        self.data = merged;
        self.base = theirs;
        self.notices.extend(notes);
        Ok(changed)
    }

    /// The notices the merges left since the last call.
    pub fn take_notices(&mut self) -> Vec<Notice> {
        std::mem::take(&mut self.notices)
    }

    /// Re-encrypt under a new master password (new salt and key).
    pub fn change_master(&mut self, new_master: &str) -> Result<(), VaultError> {
        let salt = random::<SALT_LEN>()?;
        let key = derive_key(new_master, &salt, self.params)?;
        let (old_salt, old_key) = (self.salt, std::mem::replace(&mut self.key, key));
        self.salt = salt;
        if let Err(e) = self.write_locked(false) {
            self.salt = old_salt;
            self.key = old_key;
            return Err(e);
        }
        Ok(())
    }
}

/// Three-way merge of one list of items that have an id: `base` is what both copies started from, `mine` this copy's data now,
/// `theirs` what the other copy wrote. An item changed (or deleted) by one side only takes that change; changed by both in
/// different ways: `mine` wins (it is the last save) and `conflict` is told its id. The order is the other copy's, then my additions.
fn merge_items<T: Clone + PartialEq>(
    base: &[T],
    mine: &[T],
    theirs: &[T],
    id: impl Fn(&T) -> String,
    mut conflict: impl FnMut(&T),
) -> Vec<T> {
    use std::collections::HashMap;
    fn index<'a, T>(l: &'a [T], id: &impl Fn(&T) -> String) -> HashMap<String, &'a T> {
        l.iter().map(|x| (id(x), x)).collect()
    }
    let (b, m, t) = (index(base, &id), index(mine, &id), index(theirs, &id));
    let mut order: Vec<String> = theirs.iter().map(&id).collect();
    for x in mine {
        let k = id(x);
        if !t.contains_key(&k) {
            order.push(k);
        }
    }
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for k in order {
        if !seen.insert(k.clone()) {
            continue;
        }
        let (bb, mm, tt) = (b.get(&k).copied(), m.get(&k).copied(), t.get(&k).copied());
        let pick = if mm == tt || mm == bb {
            tt // the same, or only they changed it
        } else if tt == bb {
            mm // only I changed it
        } else {
            if let Some(x) = mm.or(tt) {
                conflict(x);
            }
            mm // both changed it: the last save wins
        };
        if let Some(x) = pick {
            out.push(x.clone());
        }
    }
    out
}

fn merge_placement(
    base: &std::collections::BTreeMap<String, String>,
    mine: &std::collections::BTreeMap<String, String>,
    theirs: &std::collections::BTreeMap<String, String>,
) -> std::collections::BTreeMap<String, String> {
    let mut keys: std::collections::BTreeSet<&String> = theirs.keys().collect();
    keys.extend(mine.keys());
    let mut out = std::collections::BTreeMap::new();
    for k in keys {
        let (b, m, t) = (base.get(k), mine.get(k), theirs.get(k));
        let pick = if m == t || m == b {
            t
        } else {
            m // changed by me (alone, or by both: the last save wins)
        };
        if let Some(v) = pick {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

/// Two merges of good trees can give a bad one (each copy moved a folder into the other's, or one deleted the parent
/// the other put a folder into). Such folders, and what is in them, would not be shown: they go to the top.
fn mend_tree(mut folders: Vec<Folder>) -> Vec<Folder> {
    for i in 0..folders.len() {
        let mut cur = folders[i].parent.clone();
        let mut seen = std::collections::HashSet::new();
        while let Some(p) = cur {
            match folders.iter().find(|f| f.id == p) {
                None => {
                    // only the folder that names the missing parent is moved; its subfolders stay with it
                    if folders[i].parent.as_deref() == Some(p.as_str()) {
                        folders[i].parent = None;
                    }
                    break;
                }
                Some(_) if p == folders[i].id => {
                    folders[i].parent = None; // a loop through this folder: cut here
                    break;
                }
                Some(f) => {
                    if !seen.insert(p) {
                        break; // a loop further up: cut when its own member is looked at
                    }
                    cur = f.parent.clone();
                }
            }
        }
    }
    folders
}

/// Merge the vault data of two copies of the program that both started from `base` (servers, notes, scripts and folders by
/// id, the placement of items in folders by key). Conflicts are returned as notices; the data keeps `mine` for them.
pub fn merge_data(
    base: &VaultData,
    mine: &VaultData,
    theirs: &VaultData,
) -> (VaultData, Vec<Notice>) {
    let mut notes = Vec::new();
    let mut note = |msg: &str, name: &str| {
        notes.push(Notice {
            msg: msg.to_string(),
            args: vec![name.to_string()],
        })
    };
    let servers = merge_items(
        &base.servers,
        &mine.servers,
        &theirs.servers,
        |x| x.id.clone(),
        |x| {
            note("Server \u{201c}{0}\u{201d} was changed in another copy of the program at the same time: your version was kept.", &x.name)
        },
    );
    let notes_v = merge_items(
        &base.notes,
        &mine.notes,
        &theirs.notes,
        |x| x.id.clone(),
        |x| {
            note("Note \u{201c}{0}\u{201d} was changed in another copy of the program at the same time: your version was kept.", &x.title)
        },
    );
    let scripts = merge_items(
        &base.scripts,
        &mine.scripts,
        &theirs.scripts,
        |x| x.name.clone(),
        |x| {
            note("Script \u{201c}{0}\u{201d} was changed in another copy of the program at the same time: your version was kept.", &x.name)
        },
    );
    let folders = merge_items(
        &base.folders,
        &mine.folders,
        &theirs.folders,
        |x| x.id.clone(),
        |x| {
            note("Folder \u{201c}{0}\u{201d} was changed in another copy of the program at the same time: your version was kept.", &x.name)
        },
    );
    let folders = mend_tree(folders);
    let mut placement = merge_placement(&base.placement, &mine.placement, &theirs.placement);
    // an item cannot sit in a folder that is gone
    let ids: std::collections::HashSet<&str> = folders.iter().map(|f| f.id.as_str()).collect();
    placement.retain(|_, f| ids.contains(f.as_str()));
    (
        VaultData {
            servers,
            notes: notes_v,
            scripts,
            folders,
            placement,
        },
        notes,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // Cheap KDF so tests are fast; production default is KdfParams::default().
    const FAST: KdfParams = KdfParams {
        m_cost_kib: 64,
        t_cost: 1,
        p_cost: 1,
    };

    fn dir(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("d256shell-vault-{}-{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn server(name: &str, pw: &str) -> Server {
        Server {
            id: name.into(),
            name: name.into(),
            host: "h".into(),
            port: 22,
            username: "u".into(),
            password: pw.into(),
            kind: "ssh".into(),
            initial_dir: Some("/srv".into()),
            ssh_extra_args: None,
            key_path: None,
            key_passphrase: String::new(),
            key_data: String::new(),
            created: 1,
            updated: 2,
        }
    }

    #[test]
    fn the_kind_of_a_server_is_stored_only_when_it_is_sftp_and_old_vaults_are_ssh() {
        let ssh = serde_json::to_string(&server("a", "p")).unwrap();
        assert!(
            !ssh.contains("kind"),
            "an ssh server is written as before: {ssh}"
        );
        let mut files = server("b", "p");
        files.kind = "sftp".into();
        let j = serde_json::to_string(&files).unwrap();
        assert!(j.contains(r#""kind":"sftp""#), "{j}");
        let back: Server = serde_json::from_str(&j).unwrap();
        assert_eq!(back.kind, "sftp");
        // a vault written before 1.6.1 has no kind at all
        let old: Server = serde_json::from_str(&ssh).unwrap();
        assert_eq!(old.kind, "ssh");
    }

    #[test]
    fn default_params_match_spec() {
        let p = KdfParams::default();
        assert_eq!((p.m_cost_kib, p.t_cost, p.p_cost), (65536, 3, 1));
    }

    #[test]
    fn roundtrip() {
        let d = dir("rt");
        let p = d.join("vault.bin");
        let mut v = Vault::create(&p, "master", FAST).unwrap();
        v.data.servers.push(server("a", "pa$$ юникод"));
        v.save().unwrap();
        let v2 = Vault::unlock(&p, "master").unwrap();
        assert_eq!(v2.data, v.data);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn wrong_password_is_error_not_panic() {
        let d = dir("wp");
        let p = d.join("vault.bin");
        Vault::create(&p, "master", FAST).unwrap();
        let e = Vault::unlock(&p, "nope").err().unwrap();
        assert!(matches!(e, VaultError::AuthFailed));
        assert!(e.to_string().contains("Wrong master password"));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn tampering_with_any_byte_is_detected() {
        let d = dir("tamper");
        let p = d.join("vault.bin");
        let mut v = Vault::create(&p, "master", FAST).unwrap();
        v.data.servers.push(server("a", "secret"));
        v.save().unwrap();
        let orig = fs::read(&p).unwrap();
        for i in 0..orig.len() {
            let mut b = orig.clone();
            b[i] ^= 0x01;
            fs::write(&p, &b).unwrap();
            assert!(
                Vault::unlock(&p, "master").is_err(),
                "byte {i} modification not detected"
            );
        }
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn nonce_changes_on_every_write() {
        let d = dir("nonce");
        let p = d.join("vault.bin");
        let mut v = Vault::create(&p, "master", FAST).unwrap();
        let n1 = fs::read(&p).unwrap()[17 + SALT_LEN..HEADER_LEN].to_vec();
        v.save().unwrap();
        let n2 = fs::read(&p).unwrap()[17 + SALT_LEN..HEADER_LEN].to_vec();
        assert_ne!(n1, n2);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn file_does_not_contain_plaintext() {
        let d = dir("plain");
        let p = d.join("vault.bin");
        let mut v = Vault::create(&p, "master", FAST).unwrap();
        v.data.servers.push(server("myserver", "TopSecretPassword"));
        v.save().unwrap();
        let raw = fs::read(&p).unwrap();
        let has = |needle: &[u8]| raw.windows(needle.len()).any(|w| w == needle);
        assert!(!has(b"TopSecretPassword") && !has(b"myserver"));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn crash_after_tmp_written_keeps_existing_vault() {
        let d = dir("crash1");
        let p = d.join("vault.bin");
        let mut v = Vault::create(&p, "master", FAST).unwrap();
        v.data.servers.push(server("a", "pa"));
        v.save().unwrap();
        let before = fs::read(&p).unwrap();
        v.data.servers.push(server("b", "pb"));
        assert!(write_atomic(&p, &v.encode().unwrap(), CrashAt::AfterTmpWritten).is_err());
        assert_eq!(fs::read(&p).unwrap(), before);
        assert_eq!(Vault::unlock(&p, "master").unwrap().data.servers.len(), 1);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn crash_between_renames_is_recoverable_from_bak() {
        let d = dir("crash2");
        let p = d.join("vault.bin");
        let mut v = Vault::create(&p, "master", FAST).unwrap();
        v.data.servers.push(server("a", "pa"));
        v.save().unwrap();
        v.data.servers.push(server("b", "pb"));
        assert!(write_atomic(&p, &v.encode().unwrap(), CrashAt::AfterBackupRename).is_err());
        // vault.bin is gone, but the previous version sits in .bak
        match Vault::unlock(&p, "master") {
            Err(VaultError::Missing {
                backup_exists: true,
            }) => {}
            other => panic!("unexpected: {:?}", other.err()),
        }
        let r = Vault::restore_from_backup(&p, "master").unwrap();
        assert_eq!(r.data.servers.len(), 1);
        assert_eq!(Vault::unlock(&p, "master").unwrap().data.servers.len(), 1);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn corrupt_vault_restored_from_bak() {
        let d = dir("bak");
        let p = d.join("vault.bin");
        let mut v = Vault::create(&p, "master", FAST).unwrap();
        v.data.servers.push(server("a", "pa"));
        v.save().unwrap();
        v.data.servers.push(server("b", "pb"));
        v.save().unwrap(); // .bak now holds the 1-server version
        fs::write(&p, b"garbage").unwrap();
        assert!(matches!(
            Vault::unlock(&p, "master"),
            Err(VaultError::Corrupt(_))
        ));
        let r = Vault::restore_from_backup(&p, "master").unwrap();
        assert_eq!(r.data.servers.len(), 1);
        assert!(d.join("vault.bin.corrupt").exists());
        assert!(Vault::unlock(&p, "master").is_ok());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn restore_with_wrong_password_changes_nothing() {
        let d = dir("bakwrong");
        let p = d.join("vault.bin");
        let mut v = Vault::create(&p, "master", FAST).unwrap();
        v.save().unwrap();
        fs::write(&p, b"garbage").unwrap();
        assert!(Vault::restore_from_backup(&p, "wrong").is_err());
        assert_eq!(fs::read(&p).unwrap(), b"garbage");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn change_master_password() {
        let d = dir("chg");
        let p = d.join("vault.bin");
        let mut v = Vault::create(&p, "old", FAST).unwrap();
        v.data.servers.push(server("a", "pa"));
        v.change_master("new").unwrap();
        assert!(matches!(
            Vault::unlock(&p, "old"),
            Err(VaultError::AuthFailed)
        ));
        assert_eq!(Vault::unlock(&p, "new").unwrap().data.servers.len(), 1);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn hostile_header_parameters_are_rejected_without_huge_allocation() {
        let d = dir("hostile");
        let p = d.join("vault.bin");
        Vault::create(&p, "master", FAST).unwrap();
        let mut b = fs::read(&p).unwrap();
        b[5..9].copy_from_slice(&u32::MAX.to_le_bytes()); // m_cost = 4 TiB
        fs::write(&p, &b).unwrap();
        assert!(matches!(
            Vault::unlock(&p, "master"),
            Err(VaultError::Corrupt(_))
        ));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn unsupported_version_and_missing_file() {
        let d = dir("ver");
        let p = d.join("vault.bin");
        assert!(matches!(
            Vault::unlock(&p, "m"),
            Err(VaultError::Missing {
                backup_exists: false
            })
        ));
        Vault::create(&p, "master", FAST).unwrap();
        let mut b = fs::read(&p).unwrap();
        b[4] = 99;
        fs::write(&p, &b).unwrap();
        assert!(matches!(
            Vault::unlock(&p, "master"),
            Err(VaultError::UnsupportedVersion(99))
        ));
        fs::remove_dir_all(d).unwrap();
    }
}

#[cfg(test)]
mod merge_tests {
    use super::*;

    const FAST: KdfParams = KdfParams {
        m_cost_kib: 64,
        t_cost: 1,
        p_cost: 1,
    };

    fn dir(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("d256shell-vmerge-{}-{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn server(id: &str, name: &str) -> Server {
        Server {
            id: id.into(),
            name: name.into(),
            host: "h".into(),
            port: 22,
            username: "u".into(),
            password: "pw".into(),
            kind: "ssh".into(),
            initial_dir: None,
            ssh_extra_args: None,
            key_path: None,
            key_passphrase: String::new(),
            key_data: String::new(),
            created: 1,
            updated: 1,
        }
    }

    fn note(id: &str, text: &str) -> Note {
        Note {
            id: id.into(),
            title: id.into(),
            text: text.into(),
            created: 1,
            updated: 1,
        }
    }

    /// Two copies that have the same vault open.
    fn two(name: &str) -> (PathBuf, Vault, Vault) {
        let d = dir(name);
        let p = d.join("vault.bin");
        let mut a = Vault::create(&p, "master", FAST).unwrap();
        a.data.servers.push(server("s0", "Zero"));
        a.save().unwrap();
        let a = Vault::unlock(&p, "master").unwrap();
        let b = Vault::unlock(&p, "master").unwrap();
        (p, a, b)
    }

    #[test]
    fn different_items_added_by_two_copies_are_both_kept() {
        let (p, mut a, mut b) = two("add");
        a.data.servers.push(server("a1", "From A"));
        a.data.notes.push(note("n-a", "note of A"));
        a.save().unwrap();
        b.data.servers.push(server("b1", "From B"));
        b.save().unwrap();
        // B's save merged A's items in; A picks B's up when it refreshes
        let ids = |v: &Vault| {
            v.data
                .servers
                .iter()
                .map(|s| s.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&b), ["s0", "a1", "b1"]);
        assert_eq!(b.data.notes.len(), 1);
        assert!(a.refresh().unwrap());
        assert_eq!(ids(&a), ["s0", "a1", "b1"]);
        let on_disk = Vault::unlock(&p, "master").unwrap();
        assert_eq!(on_disk.data, a.data);
        assert!(a.take_notices().is_empty() && b.take_notices().is_empty());
    }

    #[test]
    fn the_same_item_changed_by_both_takes_the_last_save_and_says_so() {
        let (p, mut a, mut b) = two("conflict");
        a.data.servers[0].name = "Named by A".into();
        a.save().unwrap();
        b.data.servers[0].host = "host-of-b".into();
        b.save().unwrap();
        // the last save (B) wins for the whole item
        let s = &Vault::unlock(&p, "master").unwrap().data.servers[0];
        assert_eq!((s.name.as_str(), s.host.as_str()), ("Zero", "host-of-b"));
        let n = b.take_notices();
        assert_eq!(n.len(), 1, "{n:?}");
        assert!(n[0].msg.starts_with("Server"), "{n:?}");
        assert_eq!(n[0].args, ["Zero"]);
        // an item only one copy touched is not a conflict
        assert!(a.take_notices().is_empty());
    }

    #[test]
    fn a_delete_by_one_copy_and_an_edit_of_another_item_by_the_other_both_apply() {
        let (_p, mut a, mut b) = two("del");
        a.data.servers.push(server("x", "X"));
        a.save().unwrap();
        b.refresh().unwrap();
        a.data.servers.retain(|s| s.id != "s0");
        a.save().unwrap();
        b.data
            .servers
            .iter_mut()
            .find(|s| s.id == "x")
            .unwrap()
            .name = "X2".into();
        b.save().unwrap();
        assert_eq!(b.data.servers.len(), 1);
        assert_eq!(b.data.servers[0].name, "X2");
        assert!(b.take_notices().is_empty());
    }

    #[test]
    fn folders_and_placement_merge_and_an_item_never_sits_in_a_deleted_folder() {
        let (p, mut a, mut b) = two("folders");
        a.data.folders.push(Folder {
            id: "f1".into(),
            name: "Prod".into(),
            parent: None,
        });
        a.data.placement.insert("server:s0".into(), "f1".into());
        a.save().unwrap();
        b.data.folders.push(Folder {
            id: "f2".into(),
            name: "Test".into(),
            parent: None,
        });
        b.data.notes.push(note("n1", "t"));
        b.data.placement.insert("note:n1".into(), "f2".into());
        b.save().unwrap();
        let d = Vault::unlock(&p, "master").unwrap().data;
        assert_eq!(d.folders.len(), 2);
        assert_eq!(d.placement.get("server:s0").map(String::as_str), Some("f1"));
        assert_eq!(d.placement.get("note:n1").map(String::as_str), Some("f2"));
        // A deletes f1 while B puts a note into it
        a.refresh().unwrap();
        b.refresh().unwrap();
        b.data.notes.push(note("n2", "t"));
        b.data.placement.insert("note:n2".into(), "f1".into());
        a.data.folders.retain(|f| f.id != "f1");
        a.data.placement.retain(|_, f| f != "f1");
        a.save().unwrap();
        b.save().unwrap(); // B still sees f1 and has just put a note into it
        let d = Vault::unlock(&p, "master").unwrap().data;
        assert!(d.folders.iter().all(|f| f.id != "f1"));
        assert!(d.placement.values().all(|f| f != "f1"), "{:?}", d.placement);
    }

    #[test]
    fn a_vault_re_encrypted_by_another_copy_is_not_overwritten() {
        let (p, mut a, mut b) = two("master");
        b.change_master("another master").unwrap();
        a.data.servers.push(server("late", "Late"));
        match a.save() {
            Err(VaultError::ChangedElsewhere) => {}
            other => panic!("expected ChangedElsewhere, got {other:?}"),
        }
        // the file is still B's, and it opens with the new password
        assert!(Vault::unlock(&p, "another master").is_ok());
        assert!(matches!(a.refresh(), Err(VaultError::ChangedElsewhere)));
    }

    /// Two copies move two folders into each other, or one deletes the parent the other adds a subfolder to: the
    /// merged tree has no loop and no folder whose parent is gone (the screen would not show them, nor what is in them).
    #[test]
    fn a_merge_never_leaves_a_folder_loop_or_an_orphan_folder() {
        let folder = |id: &str, parent: Option<&str>| Folder {
            id: id.into(),
            name: id.into(),
            parent: parent.map(str::to_string),
        };
        let reachable = |d: &VaultData| {
            d.folders.iter().all(|f| {
                let mut cur = f.parent.clone();
                for _ in 0..d.folders.len() {
                    match cur {
                        None => return true,
                        Some(p) => match d.folders.iter().find(|x| x.id == p) {
                            Some(x) => cur = x.parent.clone(),
                            None => return false,
                        },
                    }
                }
                cur.is_none()
            })
        };
        let (p, mut a, mut b) = two("loop");
        a.data.folders = vec![folder("x", None), folder("y", None), folder("p", None)];
        a.save().unwrap();
        b.refresh().unwrap();
        a.data.folders[0].parent = Some("y".into()); // x into y
        a.save().unwrap();
        b.data.folders[1].parent = Some("x".into()); // y into x
        b.save().unwrap();
        let d = Vault::unlock(&p, "master").unwrap().data;
        assert_eq!(d.folders.len(), 3);
        assert!(reachable(&d), "{:?}", d.folders);

        a.refresh().unwrap();
        b.refresh().unwrap();
        a.data.folders.retain(|f| f.id != "p");
        a.save().unwrap();
        b.data.folders.push(folder("child", Some("p")));
        b.save().unwrap();
        let d = Vault::unlock(&p, "master").unwrap().data;
        assert!(d.folders.iter().any(|f| f.id == "child"));
        assert!(reachable(&d), "{:?}", d.folders);
    }

    #[test]
    fn eight_copies_in_threads_lose_nothing() {
        let d = dir("threads");
        let p = d.join("vault.bin");
        Vault::create(&p, "master", FAST).unwrap();
        let mut handles = Vec::new();
        for t in 0..8 {
            let p = p.clone();
            handles.push(std::thread::spawn(move || {
                let mut v = Vault::unlock(&p, "master").unwrap();
                for i in 0..5 {
                    v.data
                        .servers
                        .push(server(&format!("t{t}-{i}"), &format!("T{t} {i}")));
                    v.save().unwrap();
                    v.refresh().unwrap();
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        let d = Vault::unlock(&p, "master").unwrap().data;
        assert_eq!(d.servers.len(), 40);
        let mut ids: Vec<_> = d.servers.iter().map(|s| s.id.clone()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 40);
    }

    #[test]
    fn a_save_with_no_other_changes_keeps_the_order_and_writes_what_it_has() {
        let (p, mut a, _b) = two("plain");
        a.data.servers.push(server("a", "A"));
        a.data.servers.push(server("b", "B"));
        a.save().unwrap();
        a.data.servers.swap(0, 2);
        a.save().unwrap();
        let ids: Vec<_> = Vault::unlock(&p, "master")
            .unwrap()
            .data
            .servers
            .iter()
            .map(|s| s.id.clone())
            .collect();
        assert_eq!(ids, ["b", "a", "s0"].map(String::from));
    }

    #[test]
    fn the_key_of_the_vault_opens_it_until_the_master_password_changes() {
        let d = std::env::temp_dir().join(format!("d256shell-quick-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let path = d.join("vault.bin");
        let kdf = KdfParams {
            m_cost_kib: 8,
            t_cost: 1,
            p_cost: 1,
        };
        let mut v = Vault::create(&path, "long-enough-pw", kdf).unwrap();
        let key = v.quick_unlock_key();
        assert!(Vault::unlock_with_key(&path, &key).is_ok());
        assert!(matches!(
            Vault::unlock_with_key(&path, &[0; 32]),
            Err(VaultError::AuthFailed)
        ));
        v.change_master("another-long-pw").unwrap();
        assert!(matches!(
            Vault::unlock_with_key(&path, &key),
            Err(VaultError::AuthFailed)
        ));
        std::fs::remove_dir_all(d).unwrap();
    }
}
