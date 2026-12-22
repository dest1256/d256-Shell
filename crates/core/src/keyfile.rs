//! Private key files for key login: path handling and early, readable diagnostics.
use std::path::PathBuf;
use std::sync::Mutex;

/// `~/key` -> `<home>/key` (HOME, or USERPROFILE on Windows). Other paths are returned unchanged.
pub fn expand_home(p: &str) -> PathBuf {
    let home = std::env::var("HOME")
        .ok()
        .filter(|h| !h.is_empty())
        .or_else(|| std::env::var("USERPROFILE").ok().filter(|h| !h.is_empty()));
    expand_with(p, home.as_deref())
}

fn expand_with(p: &str, home: Option<&str>) -> PathBuf {
    let p = p.trim();
    if let Some(rest) = p.strip_prefix("~/").or_else(|| p.strip_prefix("~\\")) {
        if let Some(h) = home {
            return PathBuf::from(h).join(rest);
        }
    }
    PathBuf::from(p)
}

/// PuTTY's own format (`.ppk`): neither OpenSSH nor this program can use it directly.
pub fn looks_like_ppk(head: &str) -> bool {
    head.trim_start().starts_with("PuTTY-User-Key-File")
}

/// Check the file before any connection is made. `Err` is a message for the user.
pub fn check(path: &str) -> Result<PathBuf, String> {
    let p = expand_home(path);
    if path.trim().is_empty() {
        return Err("No private key file specified.".into());
    }
    if !p.is_file() {
        return Err(format!("Private key file not found: {}", p.display()));
    }
    let mut head = String::new();
    {
        use std::io::Read;
        let mut f = std::fs::File::open(&p)
            .map_err(|e| format!("Could not read the key {}: {e}", p.display()))?;
        let mut buf = [0u8; 64];
        let n = f.read(&mut buf).unwrap_or(0);
        head.push_str(&String::from_utf8_lossy(&buf[..n]));
    }
    if looks_like_ppk(&head) {
        return Err(format!(
            "File {} is in PuTTY format (.ppk): it is not supported. Convert it to OpenSSH format (PuTTYgen: Conversions → Export OpenSSH key, or `puttygen key.ppk -O private-openssh -o key`).",
            p.display()
        ));
    }
    if head.contains("PUBLIC KEY") || head.starts_with("ssh-") || head.starts_with("ecdsa-") {
        return Err(format!(
            "{} is a public key (.pub). A PRIVATE key file is needed.",
            p.display()
        ));
    }
    Ok(p)
}

/// Largest private key text that is accepted (real keys are a few KiB; 16 KiB is an RSA 16384 key).
pub const MAX_KEY_TEXT: usize = 64 * 1024;

/// Check the text of a private key that the user pasted or loaded from a file, before it is stored in the vault.
/// Returns the text in the form OpenSSH wants (`\n` line ends, one final newline); `Err` is a message for the user.
pub fn check_text(text: &str) -> Result<String, String> {
    let t = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let t = t.trim();
    if t.is_empty() {
        return Err("The private key is empty.".into());
    }
    if t.len() > MAX_KEY_TEXT {
        return Err("This is not a private key file: it is too large.".into());
    }
    if looks_like_ppk(t) {
        return Err("This key is in PuTTY format (.ppk): it is not supported. Convert it to OpenSSH format (PuTTYgen: Conversions → Export OpenSSH key).".into());
    }
    if t.contains("PUBLIC KEY") || t.starts_with("ssh-") || t.starts_with("ecdsa-") {
        return Err("This is a public key (.pub). A PRIVATE key is needed.".into());
    }
    if !(t.starts_with("-----BEGIN ") && t.contains("PRIVATE KEY-----")) {
        return Err(
            "This is not a private key: it must start with “-----BEGIN … PRIVATE KEY-----”.".into(),
        );
    }
    Ok(format!("{t}\n"))
}

/// Name prefix of the folders that hold a key copy inside the staging folder of the program.
const KEY_DIR_PREFIX: &str = "keys-";

/// Can the path be put into a command line unquoted? OpenSSH starts the process of a jump hop through a command string
/// WITHOUT quoting the `-F` file, so the generated configuration has to be at a path of plain characters.
pub fn shell_safe(p: &std::path::Path) -> bool {
    p.to_string_lossy()
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "/\\:._-~+@%,=".contains(c))
}

fn tag_of(p: &std::path::Path) -> String {
    // FNV-1a: stable between runs, so that the next start can find what a crash left (see `sweep_safe_bases`)
    let mut h: u64 = 0xcbf29ce484222325;
    for b in p.to_string_lossy().bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x100000001b3);
    }
    format!("{:08x}", h >> 32)
}

/// Name prefix of the folders that stand in for the staging folder when its path has spaces or non-ASCII letters.
const SAFE_BASE_PREFIX: &str = "d256cj-";

/// The folders that may stand in for the staging folder, in the order they are tried.
fn safe_roots() -> Vec<PathBuf> {
    #[allow(unused_mut)]
    let mut roots = vec![std::env::temp_dir()];
    #[cfg(windows)]
    if let Some(pd) = std::env::var_os("ProgramData") {
        roots.push(PathBuf::from(pd));
    }
    roots
}

/// Creates ONE new folder that only the current user can use, in one step: the rights are a part of the creation and
/// are not set afterwards. A folder that is already there is an error (somebody else may have made it).
fn create_private_dir(dir: &std::path::Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(dir)
    }
    #[cfg(windows)]
    {
        win::create_private_dir(dir)
    }
}

/// The folder in which a key copy and the generated jump-host file are kept while a connection through jump hosts runs:
/// the staging folder, when its path is made of plain characters; otherwise a new private folder with a random name in
/// the temporary folder (on Windows also `%ProgramData%`) whose path is. One per run and staging folder, removed by
/// `sweep_safe_bases`. If the folder cannot be created with its rights (or is already there), nothing is written.
pub fn safe_base(staging: &std::path::Path) -> Result<PathBuf, String> {
    static MADE: Mutex<Vec<(PathBuf, PathBuf)>> = Mutex::new(Vec::new());
    let probe =
        |b: &std::path::Path| shell_safe(&b.join("keys-0123456789abcdef").join("ssh_config"));
    if probe(staging) {
        return Ok(staging.to_path_buf());
    }
    let mut made = MADE.lock().expect("lock");
    made.retain(|(_, b)| b.is_dir());
    if let Some((_, b)) = made.iter().find(|(s, _)| s == staging) {
        return Ok(b.clone());
    }
    let mut r = [0u8; 8];
    getrandom::fill(&mut r).map_err(|e| format!("Could not get random numbers: {e}"))?;
    let name = format!(
        "{SAFE_BASE_PREFIX}{}-{:016x}",
        tag_of(staging),
        u64::from_le_bytes(r)
    );
    for root in safe_roots() {
        let base = root.join(&name);
        if !probe(&base) {
            continue;
        }
        create_private_dir(&base)
            .map_err(|e| format!("Could not create a private folder for the key: {e}"))?;
        made.push((staging.to_path_buf(), base.clone()));
        return Ok(base);
    }
    Err("Jump hosts need a folder whose path has no spaces and only English letters, and neither the data folder nor the temporary folder is one (OpenSSH does not quote the configuration path for a hop).".into())
}

/// Remove the folders `safe_base` made for this staging folder (at the program start and exit).
pub fn sweep_safe_bases(staging: &std::path::Path) {
    let name = format!("{SAFE_BASE_PREFIX}{}", tag_of(staging));
    for root in safe_roots() {
        let Ok(rd) = std::fs::read_dir(&root) else {
            continue;
        };
        for e in rd.flatten() {
            // only real folders: a link with this name is not followed
            if e.file_name().to_string_lossy().starts_with(&name)
                && e.file_type().is_ok_and(|t| t.is_dir())
            {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
}

#[cfg(windows)]
mod win {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, HANDLE};
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenUser, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::Storage::FileSystem::CreateDirectoryW;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    /// The SID of the user of this process as text (`S-1-5-21-…`).
    pub(super) fn current_user_sid() -> std::io::Result<String> {
        let last = std::io::Error::last_os_error;
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: plain Win32 calls; every pointer is valid for the call, what is allocated is freed here
        unsafe {
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return Err(last());
            }
            let mut buf = [0u64; 64]; // aligned room for TOKEN_USER and its SID
            let mut len = 0u32;
            let ok = GetTokenInformation(
                token,
                TokenUser,
                buf.as_mut_ptr().cast(),
                std::mem::size_of_val(&buf) as u32,
                &mut len,
            );
            let err = last();
            CloseHandle(token);
            if ok == 0 {
                return Err(err);
            }
            let user = &*buf.as_ptr().cast::<TOKEN_USER>();
            let mut text: *mut u16 = std::ptr::null_mut();
            if ConvertSidToStringSidW(user.User.Sid, &mut text) == 0 {
                return Err(last());
            }
            let n = (0..).take_while(|&i| *text.add(i) != 0).count();
            let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, n));
            LocalFree(text.cast());
            Ok(sid)
        }
    }

    /// `CreateDirectoryW` with a protected list of rights (no inheritance) that names the current user only.
    pub(super) fn create_private_dir(dir: &Path) -> std::io::Result<()> {
        let sid = current_user_sid()?;
        let sddl = wide(std::ffi::OsStr::new(&format!(
            "O:{sid}D:P(A;OICI;FA;;;{sid})"
        )));
        let path = wide(dir.as_os_str());
        let mut sd = std::ptr::null_mut();
        // SAFETY: the strings end with 0, the descriptor is freed after the folder is made
        unsafe {
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut sd,
                std::ptr::null_mut(),
            ) == 0
            {
                return Err(std::io::Error::last_os_error());
            }
            let sa = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: sd,
                bInheritHandle: 0,
            };
            let made = CreateDirectoryW(path.as_ptr(), &sa);
            let err = std::io::Error::last_os_error(); // ERROR_ALREADY_EXISTS included
            LocalFree(sd);
            if made == 0 {
                return Err(err);
            }
        }
        Ok(())
    }
}

/// The private folder `keys-<id>` of the staging folder (Unix 0700, Windows: the current user only), created if it is
/// not there. It holds a staged key and/or the generated `ssh_config` of a jump chain; the caller removes it.
pub fn stage_dir(base: &std::path::Path, id: &str) -> std::io::Result<PathBuf> {
    let dir = base.join(format!("{KEY_DIR_PREFIX}{id}"));
    if dir.is_dir() {
        return Ok(dir);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)?;
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(&dir)?;
        private_acl(&dir);
    }
    Ok(dir)
}

/// Write a small private file (Unix 0600) into a folder made by [`stage_dir`]; an existing file is an error.
pub fn write_private(dir: &std::path::Path, name: &str, text: &str) -> std::io::Result<PathBuf> {
    use std::io::Write;
    let file = dir.join(name);
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(&file)?.write_all(text.as_bytes())?;
    Ok(file)
}

/// Write a key kept in the vault to a file that only the current user can read, because the `ssh` program of a
/// terminal needs a file. The file lives in the folder of the program (`base` is its staging folder), never in the
/// system temporary folder. `id` makes the folder name unique. The caller removes the folder (the returned parent
/// of the file) when the terminal closes.
pub fn stage(base: &std::path::Path, text: &str, id: &str) -> std::io::Result<PathBuf> {
    use std::io::Write;
    let dir = stage_dir(base, id)?;
    let file = dir.join("key");
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let res = o.open(&file).and_then(|mut f| f.write_all(text.as_bytes()));
    if let Err(e) = res {
        if e.kind() != std::io::ErrorKind::AlreadyExists {
            let _ = std::fs::remove_dir_all(&dir); // a half-written key never stays
        }
        return Err(e);
    }
    Ok(file)
}

/// Windows: the folder of a portable copy can be open to other users, and OpenSSH refuses a key that others can
/// read. Leave access to the current user only (the file inherits it). Best effort; this is a local call of the
/// system tool `icacls`, nothing is run on a server.
#[cfg(not(unix))]
fn private_acl(dir: &std::path::Path) {
    use std::os::windows::process::CommandExt;
    let Some(user) = std::env::var("USERNAME").ok().filter(|u| !u.is_empty()) else {
        return;
    };
    let _ = std::process::Command::new("icacls")
        .arg(dir)
        .args(["/inheritance:r", "/grant:r"])
        .arg(format!("{user}:(OI)(CI)F"))
        .creation_flags(0x0800_0000) // no console window
        .output();
}

/// Remove every key copy under `base` (the staging folder): at exit, a terminal that was still open took its copy
/// with it. (The staging folder is also emptied at every start, which clears what a crash left behind.)
pub fn sweep(base: &std::path::Path) {
    if let Ok(rd) = std::fs::read_dir(base) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with(KEY_DIR_PREFIX) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pasted_key_text_is_checked_and_normalised() {
        let ok = "\u{feff}-----BEGIN OPENSSH PRIVATE KEY-----\r\nAAAA\r\n-----END OPENSSH PRIVATE KEY-----\r\n\r\n";
        assert_eq!(
            check_text(ok).unwrap(),
            "-----BEGIN OPENSSH PRIVATE KEY-----\nAAAA\n-----END OPENSSH PRIVATE KEY-----\n"
        );
        assert!(check_text("  ").unwrap_err().contains("empty"));
        assert!(check_text("PuTTY-User-Key-File-3: ssh-ed25519\n")
            .unwrap_err()
            .contains(".ppk"));
        assert!(check_text("ssh-ed25519 AAAA u@h")
            .unwrap_err()
            .contains("public"));
        assert!(check_text("hello world")
            .unwrap_err()
            .contains("not a private key"));
        assert!(check_text(&"x".repeat(MAX_KEY_TEXT + 1))
            .unwrap_err()
            .contains("large"));
    }

    #[cfg(unix)]
    #[test]
    fn a_staged_key_is_private_to_its_user_and_goes_away_with_its_folder() {
        use std::os::unix::fs::PermissionsExt;
        let base = std::env::temp_dir().join(format!("d256shell-ut-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let f = stage(&base, "secret\n", "unit-test").unwrap();
        assert!(f.starts_with(&base), "inside the given (program) folder");
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "secret\n");
        assert_eq!(
            std::fs::metadata(&f).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let d = f.parent().unwrap();
        assert_eq!(
            std::fs::metadata(d).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert!(
            stage(&base, "again\n", "unit-test").is_err(),
            "never overwritten"
        );
        sweep(&base);
        assert!(!d.exists(), "sweep removes the key folders");
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_folder_that_is_already_there_is_refused() {
        let d = std::env::temp_dir().join(format!("d256shell-own-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        create_private_dir(&d).unwrap();
        assert!(create_private_dir(&d).is_err(), "never taken over");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_stand_in_folder_has_a_random_name_and_is_swept() {
        let staging = std::env::temp_dir().join(format!("d256 ut папка {}", std::process::id()));
        let a = safe_base(&staging).unwrap();
        assert!(a.is_dir() && shell_safe(&a), "{a:?}");
        let name = a.file_name().unwrap().to_string_lossy().into_owned();
        let tagged = format!("{SAFE_BASE_PREFIX}{}-", tag_of(&staging));
        assert!(name.starts_with(&tagged) && name.len() == tagged.len() + 16);
        assert_eq!(safe_base(&staging).unwrap(), a, "one folder per run");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&a).unwrap().permissions().mode() & 0o777,
                0o700
            );
        }
        sweep_safe_bases(&staging);
        assert!(!a.exists());
        assert_ne!(safe_base(&staging).unwrap(), a, "a new name");
        sweep_safe_bases(&staging);
    }

    /// Windows: the rights are there from the first moment: one entry, the current user, nothing inherited.
    #[cfg(windows)]
    #[test]
    fn a_private_folder_of_windows_names_the_current_user_only() {
        let d = std::env::temp_dir().join(format!("d256shell-acl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        create_private_dir(&d).unwrap();
        let out = std::process::Command::new("icacls")
            .arg(&d)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        let entries: Vec<&str> = text.lines().filter(|l| l.contains(":(")).collect();
        assert_eq!(entries.len(), 1, "{text}");
        let user = std::env::var("USERNAME").unwrap().to_lowercase();
        assert!(entries[0].to_lowercase().contains(&user), "{text}");
        assert!(!entries[0].contains("(I)"), "inherited: {text}");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn tilde_is_expanded_other_paths_are_kept() {
        let h = Some("/home/u");
        assert_eq!(expand_with("~/k/id", h), PathBuf::from("/home/u/k/id"));
        assert_eq!(expand_with("/abs/id", h), PathBuf::from("/abs/id"));
        assert_eq!(expand_with("rel/id", h), PathBuf::from("rel/id"));
        assert_eq!(expand_with("  /x  ", h), PathBuf::from("/x"));
        assert_eq!(expand_with("~/k", None), PathBuf::from("~/k"));
    }

    #[test]
    fn check_explains_the_usual_mistakes() {
        let d = std::env::temp_dir().join(format!("d256shell-key-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let w = |n: &str, c: &str| {
            let p = d.join(n);
            std::fs::write(&p, c).unwrap();
            p.to_string_lossy().into_owned()
        };
        assert!(check(&d.join("missing").to_string_lossy())
            .unwrap_err()
            .contains("not found"));
        assert!(check("").unwrap_err().contains("specified"));
        assert!(check(&w("a.ppk", "PuTTY-User-Key-File-3: ssh-ed25519\n"))
            .unwrap_err()
            .contains(".ppk"));
        assert!(check(&w("a.pub", "ssh-ed25519 AAAA user@h\n"))
            .unwrap_err()
            .contains("public"));
        assert!(check(&w("ok", "-----BEGIN OPENSSH PRIVATE KEY-----\nx\n")).is_ok());
        std::fs::remove_dir_all(d).unwrap();
    }
}
