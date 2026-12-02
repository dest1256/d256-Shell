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

/// Write a key kept in the vault to a file that only the current user can read, because the `ssh` program of a
/// terminal needs a file. The file lives in the folder of the program (`base` is its staging folder), never in the
/// system temporary folder. `id` makes the folder name unique. The caller removes the folder (the returned parent
/// of the file) when the terminal closes.
pub fn stage(base: &std::path::Path, text: &str, id: &str) -> std::io::Result<PathBuf> {
    use std::io::Write;
    let dir = base.join(format!("{KEY_DIR_PREFIX}{id}"));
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
