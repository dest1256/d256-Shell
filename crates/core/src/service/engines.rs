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
            (Engine::OpenSsh, None)
        }
    }
}

impl Service {
    pub(super) fn plan_engines(&self, server_id: Option<&str>) -> Plan {
        let ssh = self.resolve_ssh();
        let hinted = server_id.is_some_and(|id| self.asks_for_code(id));
        let want = |k: &str| self.engine_for(k, server_id);
        let (w_files, w_mon) = (want("sftp_engine"), want("monitor_engine"));
        let (terminal, n1) = resolve(&want("terminal_engine"), true, &ssh, false);
        let (mut files, n2) = resolve(&w_files, false, &ssh, hinted);
        let (mut monitor, n3) = resolve(&w_mon, false, &ssh, hinted);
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
        let mut notes: Vec<String> = [n1, n2, n3].into_iter().flatten().collect();
        notes.sort();
        notes.dedup();
        Plan {
            terminal,
            files,
            monitor,
            notes,
            ssh,
            extra: self.global_ssh_args(),
        }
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
    pub(super) fn global_ssh_args(&self) -> String {
        let mut st = self.layers();
        st.reload();
        let v = st
            .get("ssh_args", &Ctx::default())
            .and_then(|r| r.value.as_str().map(str::to_owned))
            .unwrap_or_default();
        match crate::terminal::args::validate_extra(&v) {
            Ok(_) => v,
            Err(_) => String::new(),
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

    /// For tests and the Settings screen: what Automatic decides for a server.
    pub(super) fn engines_json(&self, server_id: Option<&str>) -> Value {
        let p = self.plan_engines(server_id);
        json!({
            "terminal": p.terminal.name(), "files": p.files.name(), "monitor": p.monitor.name(),
            "notes": p.notes,
        })
    }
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
    fn automatic_takes_openssh_only_where_it_can_do_the_job() {
        let new = v("OpenSSH_9.6", 9, 6);
        assert_eq!(resolve("auto", false, &new, false).0, Engine::OpenSsh);
        assert_eq!(resolve("auto", true, &new, false).0, Engine::OpenSsh);
        // older than 8.4: files and monitor use the built-in client, with a reason; the terminal still works
        let old = v("OpenSSH_for_Windows_8.1p1", 8, 1);
        let (e, note) = resolve("auto", false, &old, false);
        assert_eq!(e, Engine::Builtin);
        assert!(note.unwrap().contains("older than 8.4"));
        assert_eq!(resolve("auto", true, &old, false).0, Engine::OpenSsh);
        // a server that asks for a code
        let (e, note) = resolve("auto", false, &new, true);
        assert_eq!(e, Engine::Builtin);
        assert!(note.is_some());
        assert_eq!(resolve("auto", true, &new, true).0, Engine::OpenSsh);
        // no ssh at all
        let none: Result<(PathBuf, ssh::SshVersion), ApiError> =
            Err(ApiError::new("ssh_not_found", "x"));
        assert_eq!(resolve("auto", true, &none, false).0, Engine::Builtin);
        assert_eq!(
            resolve("auto", false, &none, false),
            (Engine::Builtin, None)
        );
        // what the user names is used as it is
        assert_eq!(resolve("openssh", false, &old, true).0, Engine::OpenSsh);
        assert_eq!(resolve("builtin", true, &new, false).0, Engine::Builtin);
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
            let (e, note) = resolve("auto", terminal, &git, false);
            assert_eq!(e, Engine::Builtin);
            assert!(note.unwrap().contains("Git"));
        }
        assert_eq!(resolve("openssh", true, &git, false).0, Engine::OpenSsh);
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
}
