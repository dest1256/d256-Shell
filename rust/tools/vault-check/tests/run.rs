//! Runs the real binary on a vault created for the test: the report has names/addresses/auth kinds and no secrets,
//! the vault file is not modified, a wrong password is refused.
#![allow(clippy::unwrap_used, clippy::expect_used)] // tests: a failure should stop the test

use d256_core::vault::{KdfParams, Server, Vault};
use std::io::Write;
use std::process::{Command, Stdio};

fn server(name: &str, password: &str, key_data: &str) -> Server {
    Server {
        id: name.into(),
        name: name.into(),
        host: format!("{name}.example"),
        port: 2222,
        username: "alice".into(),
        password: password.into(),
        kind: "ssh".into(),
        initial_dir: None,
        ssh_extra_args: None,
        key_path: None,
        key_passphrase: "PASSPHRASE-SECRET".into(),
        key_data: key_data.into(),
        created: 1,
        updated: 1,
    }
}

fn run(path: &std::path::Path, password: &str) -> (bool, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_vault-check"))
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(format!("{password}\n").as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn report_has_no_secrets_and_the_file_is_untouched() {
    let dir = std::env::temp_dir().join(format!("vault-check-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("vault.bin");
    let params = KdfParams {
        m_cost_kib: 8,
        t_cost: 1,
        p_cost: 1,
    };
    let mut v = Vault::create(&path, "master-pw", params).unwrap();
    v.data.servers.push(server("alpha", "PASSWORD-SECRET", ""));
    v.data.servers.push(server("beta", "", "-----BEGIN KEY-SECRET-----"));
    v.save().unwrap();
    let before = std::fs::read(&path).unwrap();
    let mtime = std::fs::metadata(&path).unwrap().modified().unwrap();

    let (ok, out, err) = run(&path, "master-pw");
    assert!(ok, "{err}");
    assert!(out.contains("Hosts: 2"), "{out}");
    assert!(out.contains("alpha | alice@alpha.example:2222 | password"), "{out}");
    assert!(out.contains("beta | alice@beta.example:2222 | key"), "{out}");
    for secret in ["PASSWORD-SECRET", "PASSPHRASE-SECRET", "KEY-SECRET", "master-pw"] {
        assert!(!out.contains(secret) && !err.contains(secret), "{secret} leaked");
    }
    assert_eq!(std::fs::read(&path).unwrap(), before, "the vault file changed");
    assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), mtime);
    assert!(!dir.join("vault.bin.bak").exists() || std::fs::read_dir(&dir).unwrap().count() <= 2);

    let (ok, out, err) = run(&path, "wrong-pw");
    assert!(!ok && out.is_empty());
    assert!(err.contains("Wrong master password"), "{err}");
    assert!(!err.contains("wrong-pw"));
    let _ = std::fs::remove_dir_all(&dir);
}
