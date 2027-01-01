//! Export / import of servers (see `crate::exchange`).
use super::{new_id, now, ApiError, Service};
use crate::exchange::{self, Choice};
use crate::vault::{Vault, VaultData, VaultError};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// An export is small; anything bigger is some other file.
const MAX_FILE: u64 = 16 * 1024 * 1024;

fn invalid(m: &str) -> ApiError {
    ApiError::new("invalid", m)
}

/// A new file in `dir`: an existing one is never written over.
fn create_new(dir: &Path, stem: &str) -> std::io::Result<(PathBuf, std::fs::File)> {
    for n in 1..1000 {
        let name = if n == 1 {
            format!("{stem}.{}", exchange::EXTENSION)
        } else {
            format!("{stem}-{n}.{}", exchange::EXTENSION)
        };
        let path = dir.join(name);
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        match o.open(&path) {
            Ok(f) => return Ok((path, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

/// What is wrong with a file that does not open, in words about the file (the vault's own messages speak of the vault
/// and its master password).
fn unreadable(e: VaultError) -> ApiError {
    let (code, message) = match e {
        VaultError::AuthFailed => (
            "auth_failed",
            "Wrong password, or the file was changed or damaged.",
        ),
        VaultError::Corrupt(_) => (
            "file_damaged",
            "This is not an export of d256 Shell, or the file is damaged or cut off.",
        ),
        VaultError::UnsupportedVersion(_) => (
            "file_version",
            "The file was made by a newer version of d256 Shell.",
        ),
        other => return other.into(),
    };
    ApiError::new(code, message)
}

fn preview(mine: &VaultData, file: &VaultData) -> Value {
    let servers: Vec<Value> = file
        .servers
        .iter()
        .map(|s| {
            let existing = mine.servers.iter().find(|x| exchange::same(x, s));
            json!({
                "id": s.id, "name": s.name, "host": s.host, "port": s.port, "username": s.username,
                "has_password": !s.password.is_empty(),
                "has_key": !s.key_data.is_empty() || s.key_path.is_some(),
                "existing": existing.map(|x| json!({ "name": x.name, "updated": x.updated })),
                "updated": s.updated,
            })
        })
        .collect();
    json!({ "servers": servers })
}

impl Service {
    pub(super) fn forget_import(&self) {
        if let Ok(mut g) = self.importing.lock() {
            *g = None;
        }
    }

    pub(super) fn exchange_call(&self, method: &str, p: &Value) -> Result<Value, ApiError> {
        let text = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        match method {
            "exchange_export" => {
                let password = Zeroizing::new(text("password"));
                if password.chars().count() < 8 {
                    return Err(invalid(
                        "The password of the file must be at least 8 characters long.",
                    ));
                }
                let ids: Vec<String> = p
                    .get("ids")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                let keys = p
                    .get("include_keys")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let data = self.with_vault(|v| Ok(exchange::select(&v.data, &ids, keys)))?;
                if data.servers.is_empty() {
                    return Err(invalid("Choose at least one server."));
                }
                let bytes = Vault::seal(exchange::MAGIC, &data, &password, self.kdf)?;
                let dir = PathBuf::from(text("dir"));
                let (path, mut f) = create_new(&dir, "d256shell-servers")
                    .map_err(|e| ApiError::new("io", format!("Could not write the file: {e}")))?;
                f.write_all(&bytes)
                    .and_then(|()| f.sync_all())
                    .map_err(|e| ApiError::new("io", format!("Could not write the file: {e}")))?;
                Ok(json!({ "path": path.to_string_lossy(), "count": data.servers.len() }))
            }
            "exchange_open" => {
                self.forget_import();
                let path = PathBuf::from(text("path"));
                let read = std::fs::metadata(&path).and_then(|m| {
                    if !m.is_file() || m.len() > MAX_FILE {
                        return Err(std::io::ErrorKind::InvalidData.into());
                    }
                    std::fs::read(&path)
                });
                let bytes =
                    read.map_err(|e| ApiError::new("io", format!("Could not read the file: {e}")))?;
                let password = Zeroizing::new(text("password"));
                let file = Vault::unseal(exchange::MAGIC, &bytes, &password).map_err(unreadable)?;
                let view = self.with_vault(|v| Ok(preview(&v.data, &file)))?;
                *self
                    .importing
                    .lock()
                    .map_err(|_| ApiError::new("internal", "Internal error (mutex)."))? =
                    Some(file);
                Ok(view)
            }
            "exchange_apply" => {
                let mut choices = BTreeMap::new();
                for (id, c) in p
                    .get("choices")
                    .and_then(Value::as_object)
                    .into_iter()
                    .flatten()
                {
                    let c = match c.as_str() {
                        Some("skip") => Choice::Skip,
                        Some("replace") => Choice::Replace,
                        Some("both") => Choice::Both,
                        _ => return Err(invalid("Unknown choice.")),
                    };
                    choices.insert(id.clone(), c);
                }
                let mark = text("copy_mark");
                let file = self
                    .importing
                    .lock()
                    .map_err(|_| ApiError::new("internal", "Internal error (mutex)."))?
                    .take()
                    .ok_or_else(|| invalid("Open the file again."))?;
                let done = self.with_vault(|v| {
                    let done =
                        exchange::apply(&mut v.data, &file, &choices, &mark, now(), &mut || {
                            new_id().expect("rng")
                        });
                    v.save().map(|()| done)
                })?;
                Ok(
                    json!({ "added": done.added, "replaced": done.replaced, "skipped": done.skipped }),
                )
            }
            "exchange_cancel" => {
                self.forget_import();
                Ok(json!({}))
            }
            _ => Err(ApiError::new(
                "unknown_method",
                format!("Unknown method: {method}"),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths;
    use crate::vault::KdfParams;

    /// Of the test files only.
    const PASSWORD: &str = "fixture-password";

    /// The systems whose file is in `tests/fixtures/exchange/`.
    const SYSTEMS: &[&str] = &["linux", "windows", "android"];

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn service(name: &str) -> (Service, Temp) {
        let root = std::env::temp_dir().join(format!("d256-exchange-{name}-{}", new_id().unwrap()));
        let svc = Service::with_kdf(
            paths::prepare(root.clone()).unwrap(),
            KdfParams {
                m_cost_kib: 64,
                t_cost: 1,
                p_cost: 1,
            },
        );
        svc.call("create_vault", json!({"master": "long-enough-pw"}))
            .unwrap();
        (svc, Temp(root))
    }

    fn fill(s: &Service) {
        let web = s.call("folder_save", json!({"name": "Fixtures"})).unwrap()["id"].clone();
        for (name, host, password) in [
            ("Fixture one", "one.example", "password one"),
            ("Фикстура два", "two.example", "пароль два"),
        ] {
            let id = s
                .call(
                    "save_server",
                    json!({"name": name, "host": host, "port": 2222, "username": "tester", "password": password}),
                )
                .unwrap()["id"]
                .as_str()
                .unwrap()
                .to_string();
            s.call(
                "folder_place",
                json!({"keys": [format!("server:{id}")], "folder": web}),
            )
            .unwrap();
        }
    }

    fn export(s: &Service, dir: &Path) -> PathBuf {
        let ids: Vec<Value> = s
            .call("list_servers", json!({}))
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["id"].clone())
            .collect();
        let r = s
            .call(
                "exchange_export",
                json!({"dir": dir.to_string_lossy(), "password": PASSWORD, "ids": ids}),
            )
            .unwrap();
        PathBuf::from(r["path"].as_str().unwrap())
    }

    fn open(s: &Service, path: &Path, password: &str) -> Result<Value, ApiError> {
        s.call(
            "exchange_open",
            json!({"path": path.to_string_lossy(), "password": password}),
        )
    }

    /// Files written by the program on Linux, Windows and Android: each one opens here, whatever this system is.
    #[test]
    fn files_of_every_system_open_here() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/exchange");
        for &system in SYSTEMS {
            let path = dir.join(format!("{system}.d256x"));
            assert!(path.exists(), "no file made on {system}");
            let (s, _t) = service(system);
            let seen = open(&s, &path, PASSWORD).unwrap_or_else(|e| panic!("{system}: {e:?}"));
            assert_eq!(seen["servers"].as_array().unwrap().len(), 2, "{system}");
            let done = s
                .call("exchange_apply", json!({"choices": {}, "copy_mark": ""}))
                .unwrap();
            assert_eq!(done["added"], json!(2), "{system}");
            let mut names: Vec<String> = s
                .call("list_servers", json!({}))
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .map(|x| x["name"].as_str().unwrap().to_string())
                .collect();
            names.sort();
            assert_eq!(names, ["Fixture one", "Фикстура два"], "{system}");
        }
    }

    #[test]
    fn a_wrong_password_or_a_broken_file_says_so_and_changes_nothing() {
        let (s, t) = service("broken");
        fill(&s);
        let good = std::fs::read(export(&s, &t.0)).unwrap();
        let vault = std::fs::read(s.dirs.vault()).unwrap();
        let servers = s.call("list_servers", json!({})).unwrap();
        let refused = |bytes: &[u8], password: &str, what: &str| -> String {
            let path = t.0.join("case.d256x");
            std::fs::write(&path, bytes).unwrap();
            let e = match open(&s, &path, password) {
                Ok(_) => panic!("{what}: opened"),
                Err(e) => e,
            };
            // nothing is left to apply, and neither the list nor the vault changed
            assert!(
                s.call("exchange_apply", json!({"choices": {}})).is_err(),
                "{what}"
            );
            assert_eq!(
                s.call("list_servers", json!({})).unwrap(),
                servers,
                "{what}"
            );
            assert_eq!(std::fs::read(s.dirs.vault()).unwrap(), vault, "{what}");
            e.code.to_string()
        };
        assert_eq!(
            refused(&good, "not-the-password", "password"),
            "auth_failed"
        );
        for len in [0, 3, 50, 80, good.len() / 2, good.len() - 1] {
            let code = refused(&good[..len], PASSWORD, &format!("cut to {len}"));
            assert!(
                code == "file_damaged" || code == "auth_failed",
                "{len}: {code}"
            );
        }
        // one changed byte in the signature, the version, the cost, the salt, the nonce, the content and the tag
        for at in [0, 4, 5, 20, 45, good.len() / 2, good.len() - 1] {
            let mut bad = good.clone();
            bad[at] ^= 0x01;
            let code = refused(&bad, PASSWORD, &format!("byte {at}"));
            assert!(
                ["file_damaged", "file_version", "auth_failed"].contains(&code.as_str()),
                "{at}: {code}"
            );
        }
        assert_eq!(
            refused(b"just a text file, not an export", PASSWORD, "another file"),
            "file_damaged"
        );
        // and the good one still opens
        let path = t.0.join("case.d256x");
        std::fs::write(&path, &good).unwrap();
        assert!(open(&s, &path, PASSWORD).is_ok());
    }

    /// Writes the file of this system into `D256_WRITE_EXPORT` (how `tests/fixtures/exchange/` was made; CI does it on
    /// Windows). Without the variable there is nothing to write and the test only makes an export.
    #[test]
    fn write_the_file_of_this_system() {
        let (s, t) = service("write");
        fill(&s);
        let made = export(&s, &t.0);
        if let Some(to) = std::env::var_os("D256_WRITE_EXPORT") {
            std::fs::create_dir_all(&to).unwrap();
            let system = std::env::consts::OS;
            std::fs::copy(made, Path::new(&to).join(format!("{system}.d256x"))).unwrap();
        }
    }
}
