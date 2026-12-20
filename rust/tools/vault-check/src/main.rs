//! `vault-check <path to vault.bin>`: asks for the master password in the console (no echo), opens the vault READ-ONLY and
//! prints the number of hosts with their names, addresses and kind of login. Passwords, keys and passphrases are never
//! printed, logged or put into an error message. The file is never written (only `Vault::unlock`, which only reads).

use d256_core::vault::{Server, Vault};
use std::io::{BufRead, Write};
use std::path::Path;
use std::process::ExitCode;
use zeroize::Zeroizing;

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let (Some(path), None) = (args.next(), args.next()) else {
        eprintln!("Usage: vault-check <path to vault.bin>");
        return ExitCode::from(2);
    };
    let path = Path::new(&path);
    let Some(master) = read_password("Master password: ") else {
        eprintln!("Could not read the password.");
        return ExitCode::from(2);
    };
    match Vault::unlock(path, &master) {
        Ok(v) => {
            print_report(&v.data.servers);
            ExitCode::SUCCESS
        }
        Err(e) => {
            // the error texts of the vault never contain the password or the content
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}

/// How the host logs in, without revealing anything about the secret itself.
fn auth_kind(s: &Server) -> &'static str {
    let key = !s.key_data.is_empty() || s.key_path.as_deref().is_some_and(|p| !p.is_empty());
    match (key, !s.password.is_empty()) {
        (true, true) => "key + password",
        (true, false) => "key",
        (false, true) => "password",
        (false, false) => "asks at login",
    }
}

fn print_report(servers: &[Server]) {
    println!("Hosts: {}", servers.len());
    for s in servers {
        println!(
            "  {} | {}@{}:{} | {} | {}",
            s.name,
            s.username,
            s.host,
            s.port,
            auth_kind(s),
            s.kind
        );
    }
}

fn read_password(prompt: &str) -> Option<Zeroizing<String>> {
    eprint!("{prompt}");
    let _ = std::io::stderr().flush();
    let echo = EchoOff::new();
    let mut line = Zeroizing::new(String::new());
    let ok = std::io::stdin().lock().read_line(&mut line).ok()?;
    drop(echo);
    eprintln!();
    if ok == 0 {
        return None;
    }
    let trimmed = line.trim_end_matches(['\r', '\n']).to_owned();
    Some(Zeroizing::new(trimmed))
}

/// Switches the echo of the console off while alive. If stdin is not a terminal (a pipe), nothing changes.
struct EchoOff {
    #[cfg(windows)]
    saved: Option<(windows_sys::Win32::Foundation::HANDLE, u32)>,
    #[cfg(not(windows))]
    active: bool,
}

#[cfg(windows)]
impl EchoOff {
    #[allow(unsafe_code)] // Win32 console mode calls; the handle comes from GetStdHandle and the mode is a plain integer
    fn new() -> Self {
        use windows_sys::Win32::System::Console::{
            ENABLE_ECHO_INPUT, GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode,
        };
        // SAFETY: GetStdHandle takes no pointers; `mode` is a valid out-pointer for GetConsoleMode.
        let saved = unsafe {
            let h = GetStdHandle(STD_INPUT_HANDLE);
            let mut mode = 0u32;
            if GetConsoleMode(h, &mut mode) != 0 && SetConsoleMode(h, mode & !ENABLE_ECHO_INPUT) != 0 {
                Some((h, mode))
            } else {
                None
            }
        };
        Self { saved }
    }
}

#[cfg(windows)]
impl Drop for EchoOff {
    #[allow(unsafe_code)] // restores the console mode saved in `new`
    fn drop(&mut self) {
        if let Some((h, mode)) = self.saved {
            // SAFETY: `h` is the console input handle obtained in `new`, `mode` the value it had.
            unsafe {
                windows_sys::Win32::System::Console::SetConsoleMode(h, mode);
            }
        }
    }
}

#[cfg(not(windows))]
impl EchoOff {
    fn new() -> Self {
        // `stty` works on the terminal of stdin (no new dependency, no unsafe); it fails quietly when stdin is a pipe
        let active = std::process::Command::new("stty")
            .arg("-echo")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        Self { active }
    }
}

#[cfg(not(windows))]
impl Drop for EchoOff {
    fn drop(&mut self) {
        if self.active {
            let _ = std::process::Command::new("stty").arg("echo").status();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(password: &str, key_path: Option<&str>, key_data: &str) -> Server {
        Server {
            id: "1".into(),
            name: "n".into(),
            host: "h".into(),
            port: 22,
            username: "u".into(),
            password: password.into(),
            kind: "ssh".into(),
            initial_dir: None,
            ssh_extra_args: None,
            key_path: key_path.map(str::to_owned),
            key_passphrase: String::new(),
            key_data: key_data.into(),
            created: 0,
            updated: 0,
        }
    }

    #[test]
    fn auth_kind_never_exposes_secrets() {
        assert_eq!(auth_kind(&server("x", None, "")), "password");
        assert_eq!(auth_kind(&server("", Some("/k"), "")), "key");
        assert_eq!(auth_kind(&server("x", None, "KEY")), "key + password");
        assert_eq!(auth_kind(&server("", None, "")), "asks at login");
    }
}
