//! Which client carries each part of a session (stage D): the rules of “Automatic”, the system ssh that is started
//! for the parts that use it, and what the program remembers about a server (it asks for a code).

use super::*;
use crate::hub::OpenSshCtx;
use crate::registry::Ctx;
use std::path::PathBuf;

/// The engines of one new session.
pub(super) struct Plan {
    pub terminal: Engine,
    pub files: Engine,
    pub monitor: Engine,
    /// Why Automatic did not take the system OpenSSH where it exists (shown in the tooltip of the tab badge).
    pub notes: Vec<String>,
    pub ssh: Result<(PathBuf, ssh::SshVersion), ApiError>,
    pub extra: String,
    /// The saved “additional arguments” do not pass the check (a hand-edited file): connecting is refused with this.
    pub extra_error: Option<String>,
    /// The system ssh that takes over the files and the monitor when the built-in client cannot agree with the server.
    pub fallback: Option<(PathBuf, ssh::SshVersion)>,
    /// The connection goes through jump hosts.
    pub jumps: bool,
    /// The terminal is built-in only because of [`jump_terminal_is_builtin`]: the system ssh still takes it when the
    /// built-in client could not agree with the server.
    pub jump_rule: bool,
    /// The user named the built-in terminal and the arguments ask for port forwarding, which it does not do.
    pub forwarding_ignored: bool,
}

impl Plan {
    /// Does any part need a login of the built-in client?
    pub fn builtin_needed(&self) -> bool {
        [self.terminal, self.files, self.monitor].contains(&Engine::Builtin)
    }
}

/// `auto` → the engine, with a reason when the system OpenSSH exists but is not used.
pub(super) fn resolve(
    want: &str,
    is_terminal: bool,
    ssh: &Result<(PathBuf, ssh::SshVersion), ApiError>,
    asks_for_code: bool,
    shared_login: bool,
) -> (Engine, Option<String>) {
    match (want, ssh) {
        ("builtin", _) => (Engine::Builtin, None),
        // named by the user: used as it is (a missing or too old ssh is reported where it is needed)
        ("openssh", _) => (Engine::OpenSsh, None),
        (_, Err(_)) => (Engine::Builtin, None),
        (_, Ok((path, v))) => {
            if ssh::is_msys_ssh(path) {
                return (
                    Engine::Builtin,
                    Some("The ssh of Git for Windows / MSYS is not used automatically.".into()),
                );
            }
            if is_terminal {
                return (Engine::OpenSsh, None);
            }
            if !v.supports_askpass_force() {
                return (
                    Engine::Builtin,
                    Some("The system OpenSSH is older than 8.4.".into()),
                );
            }
            if asks_for_code {
                return (
                    Engine::Builtin,
                    Some("This server asks for a code: one login is enough.".into()),
                );
            }
            // Separate ssh processes for the files and the monitor cost a login each; they are Automatic's choice only
            // when they can share one (Linux and macOS, the setting is on). Otherwise the built-in client does both on
            // the one login it has anyway (and the system ssh still takes over when it cannot agree with the server).
            if !shared_login {
                return (Engine::Builtin, None);
            }
            (Engine::OpenSsh, None)
        }
    }
}

/// Windows, a connection through jump hosts: Automatic takes the built-in terminal, so that the terminal, the files and
/// the monitor use one login instead of two. Only where it does everything that was asked: the arguments of the server
/// hold nothing but the jump host. With forwarding or anything else the system ssh stays. So it does with any global
/// argument: the built-in client does not apply those, a global `-J` neither. A terminal engine named by the user is left
/// alone.
fn jump_terminal_is_builtin(want: &str, windows: bool, global: &str, server: &str) -> bool {
    use crate::terminal::args::{jump_hops, only_jump_args};
    windows
        && want == "auto"
        && global.trim().is_empty()
        && only_jump_args(server)
        && jump_hops(server).is_ok_and(|h| !h.is_empty())
}

impl Service {
    /// `server_extra`: the additional arguments of this connection (its jump hosts are among them).
    pub(super) fn plan_engines(&self, server_id: Option<&str>, server_extra: &str) -> Plan {
        let ssh = self.resolve_ssh();
        let hinted = server_id.is_some_and(|id| self.asks_for_code(id));
        let shared_login = self.multiplex_dir().is_some();
        let want = |k: &str| self.engine_for(k, server_id);
        let (w_files, w_mon) = (want("sftp_engine"), want("monitor_engine"));
        let extra = self.global_ssh_args();
        let global = extra.as_deref().unwrap_or("").trim();
        let all_args = format!("{global} {server_extra}");
        let jumps = crate::terminal::args::jump_hops(all_args.trim()).is_ok_and(|h| !h.is_empty());
        let w_term = want("terminal_engine");
        let (mut terminal, mut n1) = resolve(&w_term, true, &ssh, false, shared_login);
        let jump_rule = terminal == Engine::OpenSsh
            && jump_terminal_is_builtin(&w_term, cfg!(windows), global, server_extra);
        let forwarding_ignored =
            w_term == "builtin" && crate::terminal::args::has_port_forwarding(all_args.trim());
        if jump_rule {
            terminal = Engine::Builtin;
            n1 = Some(
                "Automatic: on Windows the terminal through a jump host uses the built-in client: one login instead of two."
                    .into(),
            );
        }
        let (mut files, n2) = resolve(&w_files, false, &ssh, hinted, shared_login);
        let (mut monitor, n3) = resolve(&w_mon, false, &ssh, hinted, shared_login);
        // Automatic never makes a second login: when a part needs the built-in client anyway, the files and the
        // monitor ride on that connection.
        if [terminal, files, monitor].contains(&Engine::Builtin) {
            if w_files == "auto" {
                files = Engine::Builtin;
            }
            if w_mon == "auto" {
                monitor = Engine::Builtin;
            }
        }
        // the fallback exists only while Automatic alone chose the built-in client and nothing needs it otherwise
        let fallback = match &ssh {
            Ok((p, v))
                if (terminal == Engine::OpenSsh || jump_rule)
                    && w_files == "auto"
                    && w_mon == "auto"
                    && files == Engine::Builtin
                    && v.supports_askpass_force()
                    && !ssh::is_msys_ssh(p) =>
            {
                Some((p.clone(), v.clone()))
            }
            _ => None,
        };
        let mut notes: Vec<String> = [n1, n2, n3].into_iter().flatten().collect();
        notes.sort();
        notes.dedup();
        Plan {
            terminal,
            files,
            monitor,
            notes,
            ssh,
            extra: extra.clone().unwrap_or_default(),
            extra_error: extra.err(),
            fallback,
            jumps,
            jump_rule,
            forwarding_ignored,
        }
    }

    /// The system ssh that takes over when the built-in client cannot agree with a server.
    pub(super) fn fallback_ctx(&self, plan: &Plan) -> Option<OpenSshCtx> {
        plan.fallback
            .as_ref()
            .map(|(p, v)| self.openssh_ctx(p, v, &plan.extra))
    }

    /// The system ssh as the files and the monitor need it.
    pub(super) fn component_ctx(
        &self,
        plan: &Plan,
    ) -> Result<crate::hub::ComponentEngines, ApiError> {
        let c = plan
            .ssh
            .as_ref()
            .map(|(program, v)| self.openssh_ctx(program, v, &plan.extra))
            .map_err(|e| e.message.clone());
        let files = if plan.files == Engine::OpenSsh {
            Some(c.clone().map_err(|m| ApiError::new("ssh_not_found", m))?)
        } else {
            None
        };
        Ok((files, (plan.monitor == Engine::OpenSsh).then_some(c)))
    }

    pub(super) fn openssh_ctx(
        &self,
        program: &std::path::Path,
        v: &ssh::SshVersion,
        extra: &str,
    ) -> OpenSshCtx {
        OpenSshCtx {
            program: program.to_path_buf(),
            known_hosts: self.dirs.known_hosts(),
            askpass_exe: self.askpass_exe.clone(),
            staging: self.dirs.staging(),
            askpass_ok: v.supports_askpass_force(),
            multiplex: self.multiplex_dir(),
            mux_token: {
                let mut b = [0u8; 4];
                getrandom::fill(&mut b).expect("rng");
                b.iter().map(|x| format!("{x:02x}")).collect()
            },
            global_extra: extra.to_owned(),
        }
    }

    /// The setting “arbitrary OpenSSH arguments” (general only); a value that does not pass the same check as the
    /// per-server arguments is ignored.
    pub(super) fn global_ssh_args(&self) -> Result<String, String> {
        let mut st = self.layers();
        st.reload();
        let v = st
            .get("ssh_args", &Ctx::default())
            .and_then(|r| r.value.as_str().map(str::to_owned))
            .unwrap_or_default();
        match check_ssh_args(&v) {
            None => Ok(v),
            Some(m) => Err(m),
        }
    }

    /// Folder of the control sockets when the processes of a session may share one login (Unix, the setting is on).
    pub(super) fn multiplex_dir(&self) -> Option<PathBuf> {
        if !cfg!(unix) {
            return None;
        }
        let on = {
            let mut st = self.layers();
            st.reload();
            st.get("ssh_multiplex", &Ctx::default())
                .and_then(|r| r.value.as_bool())
                .unwrap_or(true)
        };
        if on {
            mux_dir()
        } else {
            None
        }
    }

    fn asks_for_code(&self, server_id: &str) -> bool {
        read_hints(&self.dirs.hints())
            .iter()
            .any(|i| i == server_id)
    }

    /// Remember (or forget) that connecting to this server needed an answer that is not a password.
    pub(super) fn note_asks_for_code(&self, server_id: &str, asked: bool) {
        let path = self.dirs.hints();
        let mut ids = read_hints(&path);
        let has = ids.iter().any(|i| i == server_id);
        if asked == has {
            return;
        }
        if asked {
            ids.push(server_id.to_owned());
        } else {
            ids.retain(|i| i != server_id);
        }
        let _ = std::fs::write(
            &path,
            serde_json::to_vec_pretty(&json!({ "asks_for_code": ids })).unwrap_or_default(),
        );
    }

    /// The connection is refused while the saved general arguments are invalid.
    pub(super) fn ensure_args_valid(&self, plan: &Plan) -> Result<(), ApiError> {
        match &plan.extra_error {
            Some(m) => Err(ApiError::new("invalid_args", m.clone())),
            None => Ok(()),
        }
    }

    /// For tests and the Settings screen: what Automatic decides for a server.
    pub(super) fn engines_json(&self, server_id: Option<&str>) -> Value {
        let server_extra = server_id
            .and_then(|id| {
                self.with_vault(|v| {
                    Ok(v.data
                        .servers
                        .iter()
                        .find(|s| s.id == id)
                        .and_then(|s| s.ssh_extra_args.clone()))
                })
                .ok()
                .flatten()
            })
            .unwrap_or_default();
        let p = self.plan_engines(server_id, &server_extra);
        json!({
            "terminal": p.terminal.name(), "files": p.files.name(), "monitor": p.monitor.name(),
            "notes": p.notes,
        })
    }
}

/// `None`: the arguments are allowed; otherwise what is wrong (the text of the field's error).
pub(super) fn check_ssh_args(value: &str) -> Option<String> {
    crate::terminal::args::validate_extra(value)
        .err()
        .map(|e| format!("Additional OpenSSH arguments (for all servers): {}", e.0))
}

fn read_hints(path: &std::path::Path) -> Vec<String> {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| {
            v.get("asks_for_code").and_then(Value::as_array).map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_owned))
                    .collect()
            })
        })
        .unwrap_or_default()
}

#[cfg(unix)]
fn mux_dir() -> Option<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    let user = std::env::var("USER").unwrap_or_else(|_| "user".into());
    let dir = std::env::temp_dir().join(format!("d256cm-{user}"));
    // the socket path (folder + 40 characters of the hash) must stay under the limit of the system
    if dir.to_string_lossy().len() > 60 {
        return None;
    }
    let _ = std::fs::DirBuilder::new().mode(0o700).create(&dir);
    let m = std::fs::metadata(&dir).ok()?;
    let mine = std::env::var_os("HOME")
        .and_then(|h| std::fs::metadata(h).ok())
        .map(|h| h.uid());
    // somebody else's folder, or one others can enter, is never used for sockets
    if !m.is_dir() || m.permissions().mode() & 0o077 != 0 || mine.is_some_and(|u| u != m.uid()) {
        return None;
    }
    Some(dir)
}

#[cfg(not(unix))]
fn mux_dir() -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(raw: &str, major: u32, minor: u32) -> Result<(PathBuf, ssh::SshVersion), ApiError> {
        Ok((
            PathBuf::from("/usr/bin/ssh"),
            ssh::SshVersion {
                major,
                minor,
                raw: raw.into(),
            },
        ))
    }

    #[test]
    fn automatic_takes_the_built_in_terminal_through_a_jump_host_on_windows_only() {
        let takes = jump_terminal_is_builtin;
        assert!(takes("auto", true, "", "-J gw"));
        assert!(takes("auto", true, "  ", "-o ProxyJump=gw"));
        // elsewhere, without a jump host, or with an engine the user named: nothing changes
        assert!(!takes("auto", false, "", "-J gw"));
        assert!(!takes("auto", true, "", ""));
        assert!(!takes("auto", true, "", "-J none"));
        assert!(!takes("openssh", true, "", "-J gw"));
        assert!(!takes("builtin", true, "", "-J gw"));
        // anything the built-in terminal would not do keeps the system ssh, from either field
        for server in ["-J gw -L 1:h:2", "-J gw -R 1:h:2", "-J gw -D 1", "-J gw -A"] {
            assert!(!takes("auto", true, "", server), "{server}");
        }
        for global in ["-L 1:h:2", "-D 1", "-C", "-J gw"] {
            assert!(!takes("auto", true, global, "-J gw"), "{global}");
            assert!(!takes("auto", true, global, ""), "{global}");
        }
    }

    #[test]
    fn automatic_takes_openssh_only_where_it_can_do_the_job() {
        let new = v("OpenSSH_9.6", 9, 6);
        assert_eq!(resolve("auto", false, &new, false, true).0, Engine::OpenSsh);
        assert_eq!(resolve("auto", true, &new, false, true).0, Engine::OpenSsh);
        // older than 8.4: files and monitor use the built-in client, with a reason; the terminal still works
        let old = v("OpenSSH_for_Windows_8.1p1", 8, 1);
        let (e, note) = resolve("auto", false, &old, false, true);
        assert_eq!(e, Engine::Builtin);
        assert!(note.unwrap().contains("older than 8.4"));
        assert_eq!(resolve("auto", true, &old, false, true).0, Engine::OpenSsh);
        // a server that asks for a code
        let (e, note) = resolve("auto", false, &new, true, true);
        assert_eq!(e, Engine::Builtin);
        assert!(note.is_some());
        assert_eq!(resolve("auto", true, &new, true, true).0, Engine::OpenSsh);
        // no ssh at all
        let none: Result<(PathBuf, ssh::SshVersion), ApiError> =
            Err(ApiError::new("ssh_not_found", "x"));
        assert_eq!(resolve("auto", true, &none, false, true).0, Engine::Builtin);
        assert_eq!(
            resolve("auto", false, &none, false, true),
            (Engine::Builtin, None)
        );
        // what the user names is used as it is
        assert_eq!(
            resolve("openssh", false, &old, true, true).0,
            Engine::OpenSsh
        );
        assert_eq!(
            resolve("builtin", true, &new, false, true).0,
            Engine::Builtin
        );
    }

    #[test]
    fn the_ssh_of_git_for_windows_is_never_chosen_by_automatic() {
        let git: Result<(PathBuf, ssh::SshVersion), ApiError> = Ok((
            PathBuf::from("C:\\Program Files\\Git\\usr\\bin\\ssh.exe"),
            ssh::SshVersion {
                major: 9,
                minor: 9,
                raw: "OpenSSH_9.9".into(),
            },
        ));
        for terminal in [true, false] {
            let (e, note) = resolve("auto", terminal, &git, false, true);
            assert_eq!(e, Engine::Builtin);
            assert!(note.unwrap().contains("Git"));
        }
        assert_eq!(
            resolve("openssh", true, &git, false, true).0,
            Engine::OpenSsh
        );
        assert!(ssh::is_msys_ssh(std::path::Path::new(
            "C:\\msys64\\usr\\bin\\ssh.exe"
        )));
        assert!(!ssh::is_msys_ssh(std::path::Path::new(
            "C:\\Windows\\System32\\OpenSSH\\ssh.exe"
        )));
        assert!(!ssh::is_msys_ssh(std::path::Path::new(
            "D:\\app\\data\\OpenSSH\\ssh.exe"
        )));
    }

    #[test]
    fn files_and_monitor_use_openssh_only_when_the_processes_can_share_one_login() {
        let new = v("OpenSSH_9.6", 9, 6);
        // Linux / macOS with “One login” on: the system ssh (shared login)
        assert_eq!(resolve("auto", false, &new, false, true).0, Engine::OpenSsh);
        // Windows (no connection sharing) or the setting off: the built-in client, one login, no note needed
        assert_eq!(
            resolve("auto", false, &new, false, false),
            (Engine::Builtin, None)
        );
        // the terminal is not affected: it has its own login either way
        assert_eq!(resolve("auto", true, &new, false, false).0, Engine::OpenSsh);
        // what the user names is used as it is
        assert_eq!(
            resolve("openssh", false, &new, false, false).0,
            Engine::OpenSsh
        );
    }

    #[test]
    fn the_general_arguments_are_checked_like_the_ones_of_a_server_and_the_reason_is_named() {
        assert_eq!(check_ssh_args(""), None);
        assert_eq!(check_ssh_args("-o Compression=yes -J jump.example"), None);
        for bad in ["-F /etc/x", "-E log", "-o", "-o ProxyCommand=x -F y"] {
            let m = check_ssh_args(bad).unwrap_or_else(|| panic!("{bad} must be refused"));
            assert!(
                m.starts_with("Additional OpenSSH arguments (for all servers): "),
                "{m}"
            );
        }
    }
}
