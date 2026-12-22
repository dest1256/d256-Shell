//! Private key files for key login: path handling and early, readable diagnostics.
use std::path::PathBuf;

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

/// The folder in which a key copy and the generated jump-host file are kept while a connection through jump hosts runs:
/// the staging folder, when its path is made of plain characters; otherwise a private folder of the temporary folder
/// (on Windows also `%ProgramData%`) whose path is. Fixed name per staging folder, removed by `sweep_safe_bases` at start.
pub fn safe_base(staging: &std::path::Path) -> Result<PathBuf, String> {
    let probe =
        |b: &std::path::Path| shell_safe(&b.join("keys-0123456789abcdef").join("ssh_config"));
    if probe(staging) {
        return Ok(staging.to_path_buf());
    }
    let name = format!("{SAFE_BASE_PREFIX}{}", tag_of(staging));
    #[allow(unused_mut)]
    let mut roots = vec![std::env::temp_dir()];
    #[cfg(windows)]
    if let Some(pd) = std::env::var_os("ProgramData") {
        roots.push(PathBuf::from(pd));
    }
    for r in roots {
        let base = r.join(&name);
        if !probe(&base) {
            continue;
        }
        let made = {
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                std::fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(&base)
            }
            #[cfg(not(unix))]
            {
                std::fs::create_dir_all(&base)
            }
        };
        if made.is_ok() {
            return Ok(base);
        }
    }
    Err("Jump hosts need a folder whose path has no spaces and only English letters, and neither the data folder nor the temporary folder is one (OpenSSH does not quote the configuration path for a hop).".into())
}

/// Remove the folders `safe_base` made for this staging folder (at the program start and exit).
pub fn sweep_safe_bases(staging: &std::path::Path) {
    let name = format!("{SAFE_BASE_PREFIX}{}", tag_of(staging));
    #[allow(unused_mut)]
    let mut roots = vec![std::env::temp_dir()];
    #[cfg(windows)]
    if let Some(pd) = std::env::var_os("ProgramData") {
        roots.push(PathBuf::from(pd));
    }
    for r in roots {
        let _ = std::fs::remove_dir_all(r.join(&name));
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
