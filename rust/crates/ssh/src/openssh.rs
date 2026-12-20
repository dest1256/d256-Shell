//! Finding the system OpenSSH client and checking that it is new enough (Stage 5 d).
//!
//! There is no minimum version (as in the old version). From 8.4 on, `SSH_ASKPASS_REQUIRE=force` is available and the
//! questions of `ssh` go through the askpass bridge; an older client (the 8.1 of Windows 10) gets the "expect" mode:
//! the saved password is typed once into the PTY when it is safe ([`d256_core::expect`]); codes and passphrases are typed
//! by the user in the terminal.

use crate::askpass::{AskHandler, AskpassBridge};
use crate::connect::HopSecrets;
use d256_core::sshargs::SshArgs;
use d256_core::sshconf::{ConfFile, OpenSshTarget, PrivateTemp, openssh_command};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// `SSH_ASKPASS_REQUIRE=force` exists since this version.
pub const ASKPASS_FORCE_VERSION: (u32, u32) = (8, 4);

/// A usable client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenSsh {
    /// The program.
    pub path: PathBuf,
    /// Major and minor version.
    pub version: (u32, u32),
    /// First line of `ssh -V`.
    pub banner: String,
    /// Which build it is.
    pub flavor: Flavor,
}

/// The build of the client. On Windows there are two very different ones: the native Win32-OpenSSH (`ssh -V` says
/// `OpenSSH_for_Windows_...`; System32\OpenSSH, the optional Windows feature) and the MSYS/Cygwin build inside Git for
/// Windows (`C:\\Program Files\\Git\\usr\\bin\\ssh.exe`), which has POSIX paths, its own pty and no ConPTY/named pipe
/// behaviour of the native one. The old version did not tell them apart (its order: path from the settings, data\OpenSSH,
/// System32\OpenSSH, PATH); here the MSYS build is used **only when its path is set in the settings**.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavor {
    /// Win32-OpenSSH on Windows, any OpenSSH elsewhere.
    Native,
    /// A Git/MSYS (or Cygwin) build on Windows.
    Msys,
}

/// Judge the build from the first line of `ssh -V`.
pub fn flavor_of(banner: &str, windows: bool) -> Flavor {
    if windows && !banner.contains("OpenSSH_for_Windows") {
        Flavor::Msys
    } else {
        Flavor::Native
    }
}

impl OpenSsh {
    /// Does this client honour `SSH_ASKPASS_REQUIRE=force` (8.4+)?
    pub fn supports_askpass_force(&self) -> bool {
        self.version >= ASKPASS_FORCE_VERSION
    }
}

/// How the saved password and other answers reach `ssh` (the setting `auto_password` of the old version).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordMode {
    /// Every question of `ssh` goes through the askpass bridge (the saved password is offered once for a password question).
    Askpass,
    /// `ssh` asks in the terminal; the saved password is typed once when it is safe. Old clients.
    Expect,
    /// Nothing is answered automatically.
    Off,
}

impl PasswordMode {
    /// Choose like the old version: `Auto` and `Askpass` mean askpass when the client can do it and expect otherwise.
    pub fn choose(setting: d256_core::settings::AutoPasswordMode, client: &OpenSsh) -> Self {
        use d256_core::settings::AutoPasswordMode as S;
        match setting {
            S::Off => Self::Off,
            S::Expect => Self::Expect,
            S::Auto | S::Askpass if client.supports_askpass_force() => Self::Askpass,
            S::Auto | S::Askpass => Self::Expect,
        }
    }

    /// Short name for the log and the interface.
    pub fn name(self) -> &'static str {
        match self {
            Self::Askpass => "askpass",
            Self::Expect => "expect",
            Self::Off => "off",
        }
    }
}

/// What the user chose for a component (global / folder / host; the `engine.*` setting of `settings.v2.json`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnginePref {
    /// OpenSSH when it is found, Built-in otherwise.
    Auto,
    /// OpenSSH only: an error when it is not found.
    OpenSsh,
    /// The built-in russh engine.
    Builtin,
}

/// The engine that will be used and why; `label()` is shown on the tab and written to the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineChoice {
    /// The system OpenSSH.
    OpenSsh {
        /// Which client.
        client: OpenSsh,
        /// How answers reach it.
        mode: PasswordMode,
    },
    /// The built-in engine; `reason` says why ("OpenSSH not found", "chosen in the settings").
    Builtin { reason: String },
}

/// Decide the engine of the terminal. `probe` is the result of [`probe`]. An explicit `OpenSsh` that cannot be used is an
/// error (no silent replacement); `Auto` falls back to Built-in and says why.
pub fn choose_engine(
    pref: EnginePref,
    probe: Result<OpenSsh, ProbeError>,
    password: d256_core::settings::AutoPasswordMode,
) -> Result<EngineChoice, ProbeError> {
    match (pref, probe) {
        (EnginePref::Builtin, _) => Ok(EngineChoice::Builtin {
            reason: "chosen in the settings".into(),
        }),
        (_, Ok(client)) => {
            let mode = PasswordMode::choose(password, &client);
            Ok(EngineChoice::OpenSsh { client, mode })
        }
        (EnginePref::OpenSsh, Err(e)) => Err(e),
        (EnginePref::Auto, Err(e)) => Ok(EngineChoice::Builtin {
            reason: match e {
                ProbeError::NotFound => "OpenSSH not found".into(),
                ProbeError::Unusable { why, .. } => format!("OpenSSH cannot be used ({why})"),
            },
        }),
    }
}

impl EngineChoice {
    /// The text of the tab badge and of the log line: "OpenSSH 8.1 - expect mode", "OpenSSH 9.2 - askpass",
    /// "Built-in - OpenSSH not found".
    pub fn label(&self) -> String {
        match self {
            Self::OpenSsh { client, mode } => format!(
                "OpenSSH {}.{}{} \u{2014} {}",
                client.version.0,
                client.version.1,
                if client.flavor == Flavor::Msys {
                    " (Git/MSYS)"
                } else {
                    ""
                },
                match mode {
                    PasswordMode::Askpass => "askpass",
                    PasswordMode::Expect => "expect mode",
                    PasswordMode::Off => "no automatic password",
                }
            ),
            Self::Builtin { reason } => format!("Built-in \u{2014} {reason}"),
        }
    }
}

/// Why there is no usable client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeError {
    /// Nothing named `ssh` in the places we look.
    NotFound,
    /// Found but `ssh -V` failed, timed out or printed something else.
    Unusable { path: PathBuf, why: String },
}

impl std::fmt::Display for ProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => write!(f, "OpenSSH (ssh) was not found."),
            Self::Unusable { path, why } => write!(f, "OpenSSH at {} cannot be used: {why}", path.display()),
        }
    }
}

impl std::error::Error for ProbeError {}

/// `OpenSSH_9.2p1 Debian-2, OpenSSL ...` or `OpenSSH_for_Windows_9.5p2, LibreSSL ...` -> (9, 2) / (9, 5).
pub fn parse_version(banner: &str) -> Option<(u32, u32)> {
    let rest = banner.trim_start().strip_prefix("OpenSSH_")?;
    let rest = rest.strip_prefix("for_Windows_").unwrap_or(rest);
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(rest.len());
    let mut it = rest[..end].split('.');
    let major = it.next()?.parse().ok()?;
    let minor = it.next().and_then(|m| m.parse().ok()).unwrap_or(0);
    Some((major, minor))
}

/// Where a client may be, best first: the path set by the user, the folder `OpenSSH` of the data folder, `PATH`, the
/// places of Windows.
pub fn candidates(configured: Option<&str>, data_openssh: &Path) -> Vec<PathBuf> {
    let exe = if cfg!(windows) { "ssh.exe" } else { "ssh" };
    let mut v: Vec<PathBuf> = Vec::new();
    if let Some(c) = configured.map(str::trim).filter(|c| !c.is_empty()) {
        v.push(PathBuf::from(c));
    }
    v.push(data_openssh.join(exe));
    if cfg!(windows) {
        // as in the old version: System32\OpenSSH before PATH (PATH may hold the one of Git)
        for var in ["SystemRoot", "windir"] {
            if let Some(r) = std::env::var_os(var) {
                v.push(Path::new(&r).join("System32").join("OpenSSH").join(exe));
            }
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        v.extend(std::env::split_paths(&path).map(|d| d.join(exe)));
    }
    if cfg!(windows)
        && let Some(r) = std::env::var_os("ProgramFiles")
    {
        v.push(Path::new(&r).join("OpenSSH").join(exe));
    }
    let mut seen = Vec::new();
    v.retain(|p| {
        let new = !seen.contains(p);
        seen.push(p.clone());
        new
    });
    v
}

/// Run `ssh -V` (5 s at most, no console window) and judge the version.
pub fn check(path: &Path) -> Result<OpenSsh, ProbeError> {
    let unusable = |why: String| ProbeError::Unusable {
        path: path.to_path_buf(),
        why,
    };
    let mut cmd = Command::new(path);
    cmd.arg("-V")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().map_err(|e| unusable(e.to_string()))?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() > Duration::from_secs(5) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(unusable("no answer to -V".into()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(e) => return Err(unusable(e.to_string())),
        }
    }
    let out = child.wait_with_output().map_err(|e| unusable(e.to_string()))?;
    // `ssh -V` prints to stderr
    let text = String::from_utf8_lossy(if out.stderr.is_empty() {
        &out.stdout
    } else {
        &out.stderr
    })
    .into_owned();
    let banner = text.lines().next().unwrap_or("").trim().to_owned();
    let version = parse_version(&banner).ok_or_else(|| unusable(format!("not OpenSSH: \"{banner}\"")))?;
    Ok(OpenSsh {
        path: path.to_path_buf(),
        version,
        flavor: flavor_of(&banner, cfg!(windows)),
        banner,
    })
}

/// May a client of this build be used? The MSYS build only when the user named it explicitly.
pub fn acceptable(flavor: Flavor, explicit: bool) -> bool {
    flavor == Flavor::Native || explicit
}

/// The first usable client of [`candidates`] (the path from the settings first). A Git/MSYS build found by searching is
/// skipped; one named in the settings is used. A client that exists but is broken is reported only when no other works.
pub fn probe(configured: Option<&str>, data_openssh: &Path) -> Result<OpenSsh, ProbeError> {
    let mut worst: Option<ProbeError> = None;
    let explicit_path = configured.map(str::trim).filter(|c| !c.is_empty()).map(PathBuf::from);
    for c in candidates(configured, data_openssh) {
        if !c.is_file() {
            continue;
        }
        match check(&c) {
            Ok(o) if acceptable(o.flavor, explicit_path.as_deref() == Some(c.as_path())) => return Ok(o),
            Ok(o) => {
                worst.get_or_insert(ProbeError::Unusable {
                    path: o.path,
                    why: "this is the Git/MSYS build of ssh; it is used only when its path is set in the settings"
                        .into(),
                });
            }
            Err(e) => {
                worst.get_or_insert(e);
            }
        }
    }
    Err(worst.unwrap_or(ProbeError::NotFound))
}

/// The answers of the expect mode for [`d256_term`'s `ProcessSpec::expect`]: for a prompt `user@host's password:` the
/// password typed for that jump host during the host key check (once); for the prompt of the target (`target` = `user@host`,
/// or a bare `Password:`) the saved password, once; for anything else nothing. The saved password of the target is never
/// typed at a prompt of a jump host.
pub fn expect_source(
    saved: Option<Zeroizing<String>>,
    target: String,
    hops: Option<Arc<HopSecrets>>,
) -> impl FnMut(&str) -> Option<Zeroizing<String>> + Send + 'static {
    let mut saved = saved;
    move |line: &str| {
        let subject = d256_core::expect::prompt_subject(line);
        if let (Some(h), Some(who)) = (&hops, &subject)
            && let Some(s) = h.take_for_prompt(&format!("{who}'s password:"))
        {
            return Some(s);
        }
        match subject {
            Some(s) if s != target => None,
            _ => saved.take(),
        }
    }
}

/// Everything needed to start one `ssh` for a host (Stage 5 d).
pub struct LaunchInput<'a> {
    /// The client (from [`probe`]).
    pub client: &'a OpenSsh,
    /// Host, login, key, `known_hosts`, connection sharing.
    pub target: &'a OpenSshTarget,
    /// Extra ssh arguments of the host.
    pub args: &'a SshArgs,
    /// `data\run`.
    pub run_dir: &'a Path,
    /// Our own exe: it is the askpass helper of `ssh`.
    pub exe: &'a Path,
    /// How answers reach `ssh`.
    pub mode: PasswordMode,
    /// Answers the questions of `ssh` (password, code, key passphrase); used in the askpass mode.
    pub ask: AskHandler,
    /// Passwords of jump hosts typed during the host key check ([`crate::SshConnection::check_host_keys`]).
    pub hop_secrets: Option<Arc<HopSecrets>>,
    /// Give `ssh` only paths with ASCII letters (copies in a private temporary folder for the others). On Windows
    /// `ssh.exe` of older builds reads paths in the ANSI code page, so this is on there.
    pub ascii_paths: bool,
}

/// A ready `ssh` command: the program, its arguments and environment, and what must stay alive while it runs.
pub struct Launch {
    /// The program.
    pub program: PathBuf,
    /// Arguments (`-F <config> ... d256-target`); the remote command, if any, is appended by the caller.
    pub args: Vec<String>,
    /// Environment for the process (askpass; never a secret).
    pub env: Vec<(String, String)>,
    /// The generated config, copies and the askpass bridge: drop them when the process has ended.
    pub keep: Vec<Box<dyn std::any::Any + Send>>,
    /// The mode that was prepared (for the expect mode the caller gives the saved password to the terminal).
    pub mode: PasswordMode,
}

/// Write the config, start the askpass bridge (askpass mode) and assemble the command line. Must run inside the tokio
/// runtime (the bridge is a task). The host keys must have been checked before.
pub fn launch(i: &LaunchInput<'_>) -> std::io::Result<Launch> {
    let mut keep: Vec<Box<dyn std::any::Any + Send>> = Vec::new();
    let mut target = i.target.clone();
    if i.ascii_paths {
        let mut tmp: Option<PrivateTemp> = None;
        let mut ascii = |p: &str, name: &str| -> std::io::Result<String> {
            if p.is_empty() || p.is_ascii() {
                return Ok(p.to_owned());
            }
            if tmp.is_none() {
                tmp = Some(PrivateTemp::new()?);
            }
            let t = tmp
                .as_ref()
                .ok_or_else(|| std::io::Error::other("no temporary folder"))?;
            Ok(t.copy_in(Path::new(p), name)?.to_string_lossy().into_owned())
        };
        // ssh only reads `known_hosts` (it is told never to write it), so a copy of the current state is enough
        target.known_hosts = ascii(&i.target.known_hosts, "known_hosts")?;
        if let Some(k) = &i.target.key_path {
            target.key_path = Some(ascii(k, "key")?);
        }
        keep.extend(tmp.map(|t| Box::new(t) as Box<dyn std::any::Any + Send>));
    }
    let cmd = openssh_command(i.args, &target).map_err(|e| std::io::Error::other(e.to_string()))?;
    let conf = ConfFile::create(i.run_dir, &cmd.config, cmd.has_jumps, i.ascii_paths)?;
    let mut args = vec!["-F".to_owned(), conf.path().to_string_lossy().into_owned()];
    args.extend(cmd.args);
    let mut env = Vec::new();
    keep.push(Box::new(conf));
    if i.mode == PasswordMode::Askpass {
        let (program, copy) = crate::askpass::program_path(i.exe, i.ascii_paths)?;
        keep.extend(copy.map(|c| Box::new(c) as Box<dyn std::any::Any + Send>));
        let ask: AskHandler = match &i.hop_secrets {
            Some(h) => {
                let (h, inner) = (h.clone(), i.ask.clone());
                Arc::new(move |p: String| match h.take_for_prompt(&p) {
                    Some(s) => Box::pin(async move { Some(s) }),
                    None => inner(p),
                })
            }
            None => i.ask.clone(),
        };
        let bridge = AskpassBridge::start(i.run_dir, ask)?;
        env = bridge.env(&program);
        keep.push(Box::new(bridge));
    }
    Ok(Launch {
        program: i.client.path.clone(),
        args,
        env,
        keep,
        mode: i.mode,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(major: u32, minor: u32) -> OpenSsh {
        OpenSsh {
            path: "/usr/bin/ssh".into(),
            version: (major, minor),
            banner: String::new(),
            flavor: Flavor::Native,
        }
    }

    #[test]
    fn expect_answers_the_target_once_and_never_types_its_password_at_another_host() {
        let secrets = Arc::new(HopSecrets::default());
        secrets.put("a", "hop1", "hop-secret");
        let saved = Some(Zeroizing::new("target-secret".to_owned()));
        let mut src = expect_source(saved, "u@target".into(), Some(secrets));
        assert_eq!(
            src("a@hop1's password: ").as_deref().map(String::as_str),
            Some("hop-secret")
        );
        assert!(src("a@hop1's password: ").is_none(), "a hop secret is handed out once");
        assert!(
            src("b@hop2's password: ").is_none(),
            "an unknown host gets nothing, not the saved password"
        );
        assert_eq!(
            src("u@target's password: ").as_deref().map(String::as_str),
            Some("target-secret")
        );
        assert!(
            src("u@target's password: ").is_none(),
            "the saved password is typed once"
        );
    }

    #[test]
    fn a_bare_password_prompt_is_the_targets() {
        let mut src = expect_source(Some(Zeroizing::new("s".to_owned())), "u@t".into(), None);
        assert!(src("Password: ").is_some());
        assert!(src("Password: ").is_none());
    }

    #[test]
    fn the_mode_follows_the_old_version() {
        use d256_core::settings::AutoPasswordMode as S;
        let (old, new) = (client(8, 1), client(8, 4));
        assert_eq!(PasswordMode::choose(S::Auto, &old), PasswordMode::Expect);
        assert_eq!(PasswordMode::choose(S::Askpass, &old), PasswordMode::Expect); // old ssh ignores the variable
        assert_eq!(PasswordMode::choose(S::Auto, &new), PasswordMode::Askpass);
        assert_eq!(PasswordMode::choose(S::Expect, &new), PasswordMode::Expect);
        assert_eq!(PasswordMode::choose(S::Off, &new), PasswordMode::Off);
        assert_eq!(PasswordMode::choose(S::Auto, &client(10, 0)), PasswordMode::Askpass);
    }

    #[test]
    fn the_engine_and_the_reason_are_stated() {
        use d256_core::settings::AutoPasswordMode as S;
        let c = choose_engine(EnginePref::Auto, Ok(client(8, 1)), S::Auto).unwrap();
        assert_eq!(c.label(), "OpenSSH 8.1 \u{2014} expect mode");
        let c = choose_engine(EnginePref::Auto, Ok(client(9, 2)), S::Auto).unwrap();
        assert_eq!(c.label(), "OpenSSH 9.2 \u{2014} askpass");
        let c = choose_engine(EnginePref::Auto, Err(ProbeError::NotFound), S::Auto).unwrap();
        assert_eq!(c.label(), "Built-in \u{2014} OpenSSH not found");
        let c = choose_engine(EnginePref::Builtin, Ok(client(9, 2)), S::Auto).unwrap();
        assert_eq!(c.label(), "Built-in \u{2014} chosen in the settings");
        // an explicit choice is not silently replaced
        assert!(choose_engine(EnginePref::OpenSsh, Err(ProbeError::NotFound), S::Auto).is_err());
    }

    #[test]
    fn the_git_build_is_told_from_the_native_one() {
        assert_eq!(
            flavor_of("OpenSSH_for_Windows_8.1p1, LibreSSL 3.0.2", true),
            Flavor::Native
        );
        assert_eq!(
            flavor_of("OpenSSH_for_Windows_9.5p1, LibreSSL 3.8.2", true),
            Flavor::Native
        );
        assert_eq!(flavor_of("OpenSSH_9.9p1, OpenSSL 3.2.3 3 Sep 2024", true), Flavor::Msys); // Git for Windows
        assert_eq!(
            flavor_of("OpenSSH_9.2p1 Debian-2, OpenSSL 3.0.22", false),
            Flavor::Native
        ); // Linux
        assert!(acceptable(Flavor::Native, false));
        assert!(!acceptable(Flavor::Msys, false), "found by searching: not used");
        assert!(acceptable(Flavor::Msys, true), "named in the settings: used");
        let mut c = client(9, 9);
        c.flavor = Flavor::Msys;
        let e = EngineChoice::OpenSsh {
            client: c,
            mode: PasswordMode::Askpass,
        };
        assert_eq!(e.label(), "OpenSSH 9.9 (Git/MSYS) \u{2014} askpass");
    }

    #[test]
    fn versions() {
        assert_eq!(
            parse_version("OpenSSH_9.2p1 Debian-2+deb12u10, OpenSSL 3.0.22"),
            Some((9, 2))
        );
        assert_eq!(parse_version("OpenSSH_for_Windows_9.5p2, LibreSSL 3.8.2"), Some((9, 5)));
        assert_eq!(parse_version("OpenSSH_8.4p1, OpenSSL"), Some((8, 4)));
        assert_eq!(parse_version("OpenSSH_10.0p2"), Some((10, 0)));
        assert_eq!(parse_version("OpenSSH_7"), Some((7, 0)));
        assert_eq!(parse_version("dropbear v2022.83"), None);
        assert_eq!(parse_version(""), None);
        assert!(parse_version("OpenSSH_8.3p1") < Some(ASKPASS_FORCE_VERSION));
        assert!(parse_version("OpenSSH_10.0") >= Some(ASKPASS_FORCE_VERSION)); // numeric, not text, comparison
    }

    #[test]
    fn candidates_start_with_the_configured_path_without_duplicates() {
        let v = candidates(Some(" /opt/ssh "), Path::new("/d/OpenSSH"));
        assert_eq!(v[0], PathBuf::from("/opt/ssh"));
        assert_eq!(
            v[1],
            Path::new("/d/OpenSSH").join(if cfg!(windows) { "ssh.exe" } else { "ssh" })
        );
        let mut u = v.clone();
        u.dedup();
        assert_eq!(u.len(), v.len());
    }

    #[test]
    fn a_missing_or_foreign_program_is_reported() {
        assert!(matches!(
            check(Path::new("/no/such/ssh")),
            Err(ProbeError::Unusable { .. })
        ));
        let t = Path::new("/bin/true");
        if t.is_file() {
            // exits at once and prints nothing: not OpenSSH
            assert!(matches!(check(t), Err(ProbeError::Unusable { .. })));
        }
    }

    #[test]
    fn the_real_client_of_the_dev_image_passes() {
        if let Ok(o) = probe(None, Path::new("/nonexistent")) {
            assert!(o.supports_askpass_force(), "{o:?}");
            assert!(o.banner.starts_with("OpenSSH_"));
        }
    }
}
