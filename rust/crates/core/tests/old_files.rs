//! 6(a): files written by the OLD version are read. The vault is built here byte by byte from the format description
//! (DATA_FORMATS.md section 3) with its own small encoder, not with `Vault::create`, so a mistake shared by our writer and our
//! reader could not hide. The plain text is JSON in the shapes of old versions (1.0 ... 1.9).
#![allow(clippy::unwrap_used, clippy::expect_used)] // tests: a failure should stop the test

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{Key, KeyInit, XChaCha20Poly1305, XNonce};
use d256_core::auth::{StartState, start_state};
use d256_core::model::{ItemKind, Tree, ctx_for_server};
use d256_core::paths::prepare;
use d256_core::registry::{Registry, SettingsStore};
use d256_core::vault::{Vault, VaultError};
use serde_json::{Value, json};
use std::path::PathBuf;

const SALT: [u8; 16] = *b"0123456789abcdef";
const NONCE: [u8; 24] = *b"nonce-nonce-nonce-nonce-";

/// `vault.bin` of the format description: cheap Argon2 parameters (m = 64 KiB, t = 1, p = 1) to keep the test fast.
fn old_vault_bytes(master: &str, plain: &Value) -> Vec<u8> {
    let (m, t, p) = (64u32, 1u32, 1u32);
    let mut header = b"SHPV".to_vec();
    header.push(1);
    for n in [m, t, p] {
        header.extend_from_slice(&n.to_le_bytes());
    }
    header.extend_from_slice(&SALT);
    header.extend_from_slice(&NONCE);
    let mut key = [0u8; 32];
    Argon2::new(
        Algorithm::Argon2id,
        Version::V0x13,
        Params::new(m, t, p, Some(32)).unwrap(),
    )
    .hash_password_into(master.as_bytes(), &SALT, &mut key)
    .unwrap();
    let ct = XChaCha20Poly1305::new(&Key::from(key))
        .encrypt(
            &XNonce::from(NONCE),
            Payload {
                msg: &serde_json::to_vec(plain).unwrap(),
                aad: &header,
            },
        )
        .unwrap();
    header.extend_from_slice(&ct);
    header
}

fn data_dir(name: &str) -> d256_core::paths::DataDirs {
    let dir: PathBuf = std::env::temp_dir().join(format!("d256-old-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    prepare(dir).unwrap()
}

/// What version 1.0 wrote: servers only, no `kind`, no folders.
fn v1_0() -> Value {
    json!({"servers":[{"id":"a1","name":"Old box","host":"10.0.0.5","port":22,"username":"root","password":"pw-1",
                       "created":1700000000,"updated":1700000001}]})
}

/// What version 1.9 wrote: everything, including a field this program does not know (kept out, never an error).
fn v1_9() -> Value {
    json!({
      "servers":[
        {"id":"s1","name":"web 10","host":"web10","port":2222,"username":"u","password":"","key_data":"-----BEGIN-----","created":1,"updated":2,
         "initial_dir":"/srv","ssh_extra_args":"-o Compression=yes","future_field":{"x":1}},
        {"id":"s2","name":"Web 2","host":"web2","port":22,"username":"u","password":"p","created":1,"updated":2},
        {"id":"s3","name":"files","host":"nas","port":22,"username":"u","password":"p","kind":"sftp","key_path":"C:\\keys\\id","created":1,"updated":2}
      ],
      "notes":[{"id":"n1","title":"todo","text":"remember","created":1,"updated":2}],
      "scripts":[{"name":"deploy.sh","data":"IyEvYmluL3NoCg==","created":1,"updated":2}],
      "folders":[{"id":"f1","name":"Prod"},{"id":"f2","name":"eu","parent":"f1"},{"id":"f3","name":"Archive"}],
      "placement":{"server:s1":"f2","server:s3":"f1","script:deploy.sh":"f3","profile:p1":"f3"}
    })
}

#[test]
fn a_1_0_vault_opens_and_has_the_old_defaults() {
    let dirs = data_dir("v10");
    std::fs::write(dirs.vault(), old_vault_bytes("old-master-1", &v1_0())).unwrap();
    assert_eq!(start_state(&dirs), StartState::Locked { backup_exists: false });
    let v = Vault::unlock(&dirs.vault(), "old-master-1").unwrap();
    let s = &v.data.servers[0];
    assert_eq!(
        (s.name.as_str(), s.host.as_str(), s.port, s.kind.as_str()),
        ("Old box", "10.0.0.5", 22, "ssh")
    );
    assert_eq!(s.password, "pw-1");
    assert!(v.data.folders.is_empty() && v.data.notes.is_empty() && v.data.scripts.is_empty());
    let t = Tree::build(&v.data, &[]);
    assert_eq!(t.items.len(), 1);
    assert_eq!(t.items[0].kind, ItemKind::Server);
}

#[test]
fn a_wrong_password_and_a_changed_file_are_refused() {
    let dirs = data_dir("auth");
    let mut bytes = old_vault_bytes("old-master-1", &v1_0());
    std::fs::write(dirs.vault(), &bytes).unwrap();
    assert!(matches!(
        Vault::unlock(&dirs.vault(), "wrong-master"),
        Err(VaultError::AuthFailed)
    ));
    // one byte of the header (the salt) is part of the authenticated data
    bytes[20] ^= 1;
    std::fs::write(dirs.vault(), &bytes).unwrap();
    assert!(matches!(
        Vault::unlock(&dirs.vault(), "old-master-1"),
        Err(VaultError::AuthFailed)
    ));
}

#[test]
fn a_1_9_vault_gives_the_tree_and_the_settings_context() {
    let dirs = data_dir("v19");
    std::fs::write(dirs.vault(), old_vault_bytes("пароль-мастер", &v1_9())).unwrap();
    let v = Vault::unlock(&dirs.vault(), "пароль-мастер").unwrap();
    let tree = Tree::build(&v.data, &[("p1".into(), "bash".into())]);
    let top: Vec<_> = tree.folders.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(top, ["Archive", "Prod"]);
    // Archive holds the script and the profile (the profile is not in the vault: the id only)
    let archive: Vec<_> = tree.folders[0].items.iter().map(|i| (i.kind, i.id.as_str())).collect();
    assert_eq!(archive, [(ItemKind::Profile, "p1"), (ItemKind::Script, "deploy.sh")]);
    let prod = &tree.folders[1];
    assert!(prod.items[0].sftp_only && prod.items[0].id == "s3");
    assert_eq!(prod.folders[0].items[0].id, "s1");
    assert_eq!(
        tree.items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
        ["n1", "s2"]
    );
    assert_eq!(ctx_for_server(&v.data, "s1").folders, ["f1", "f2"]);
    let s1 = &v.data.servers[0];
    assert_eq!(s1.initial_dir.as_deref(), Some("/srv"));
    assert_eq!(s1.ssh_extra_args.as_deref(), Some("-o Compression=yes"));
    assert_eq!(v.data.servers[2].key_path.as_deref(), Some("C:\\keys\\id"));
    assert_eq!(v.data.scripts[0].bytes(), b"#!/bin/sh\n");
}

#[test]
fn saving_writes_a_file_the_old_format_reader_accepts() {
    let dirs = data_dir("save");
    std::fs::write(dirs.vault(), old_vault_bytes("old-master-1", &v1_9())).unwrap();
    let mut v = Vault::unlock(&dirs.vault(), "old-master-1").unwrap();
    v.data.notes[0].text = "changed".into();
    v.save().unwrap();
    // the previous file is kept as .bak (the old behaviour), and the new one opens with the same password
    assert!(dirs.vault_bak().exists());
    let again = Vault::unlock(&dirs.vault(), "old-master-1").unwrap();
    assert_eq!(again.data.notes[0].text, "changed");
    // the header is still version 1 with the same layout
    let b = std::fs::read(dirs.vault()).unwrap();
    assert_eq!((&b[..4], b[4]), (&b"SHPV"[..], 1));
    assert!(b.len() > 57 + 16);
}

#[test]
fn a_lost_vault_with_a_backup_is_offered_for_restoring() {
    let dirs = data_dir("lost");
    std::fs::write(dirs.vault_bak(), old_vault_bytes("old-master-1", &v1_0())).unwrap();
    assert_eq!(start_state(&dirs), StartState::Locked { backup_exists: true });
    assert!(matches!(
        Vault::unlock(&dirs.vault(), "old-master-1"),
        Err(VaultError::Missing { backup_exists: true })
    ));
    let v = Vault::restore_from_backup(&dirs.vault(), "old-master-1").unwrap();
    assert_eq!(v.data.servers.len(), 1);
    assert!(dirs.vault().exists());
}

#[test]
fn an_old_settings_file_is_read_and_its_unknown_keys_survive() {
    let dirs = data_dir("settings");
    // an old file knows fewer keys than today's; one key is of a version this program does not have
    std::fs::write(
        dirs.settings(),
        r#"{"language":"ru","auto_lock_minutes":15,"font_size":17,"ssh_path":"C:\\OpenSSH\\ssh.exe","some_new_key":[1,2]}"#,
    )
    .unwrap();
    let mut s = SettingsStore::open(Registry::standard(), &dirs.settings(), &dirs.settings_v2());
    let g = s.settings();
    assert_eq!(
        (g.language.as_str(), g.auto_lock_minutes, g.ssh_path.as_str()),
        ("ru", 15, "C:\\OpenSSH\\ssh.exe")
    );
    assert_eq!(g.font_size, 17);
    assert!(!g.restore_tabs, "a key the old file lacks has its default");
    s.set(&d256_core::registry::Layer::Global, "auto_lock_minutes", json!(5))
        .unwrap();
    s.save().unwrap();
    let doc: Value = serde_json::from_slice(&std::fs::read(dirs.settings()).unwrap()).unwrap();
    assert_eq!(doc["auto_lock_minutes"], 5);
    assert_eq!(doc["some_new_key"], json!([1, 2]));
    assert_eq!(doc["language"], "ru");
}

// ------------------------------------------------------------------------------ a data folder made by the old program

/// The folder with files written by the old program (see `tests/fixtures/README.md`), if it was put there.
fn fixture() -> Option<(PathBuf, String)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/old_data");
    if !dir.join("vault.bin").is_file() {
        eprintln!("SKIPPED: no tests/fixtures/old_data/vault.bin");
        return None;
    }
    let master = std::env::var("D256_FIXTURE_MASTER")
        .ok()
        .or_else(|| std::fs::read_to_string(dir.join("MASTER.txt")).ok())
        .map(|s| s.trim_end_matches(['\r', '\n']).to_owned())
        .filter(|s| !s.is_empty());
    if master.is_none() {
        eprintln!("SKIPPED: set D256_FIXTURE_MASTER (or put MASTER.txt next to the fixture)");
    }
    master.map(|m| (dir, m))
}

/// Copy the fixture files into a fresh data folder.
fn copy_fixture(src: &std::path::Path, name: &str) -> d256_core::paths::DataDirs {
    let dirs = data_dir(name);
    for f in ["vault.bin", "vault.bin.bak", "settings.json", "known_hosts"] {
        if src.join(f).is_file() {
            std::fs::copy(src.join(f), dirs.root.join(f)).unwrap();
        }
    }
    dirs
}

#[test]
fn the_old_programs_vault_opens_and_makes_a_tree() {
    let Some((src, master)) = fixture() else { return };
    let dirs = copy_fixture(&src, "fx-vault");
    let before = std::fs::read(dirs.vault()).unwrap();
    let v = Vault::unlock(&dirs.vault(), &master).unwrap_or_else(|e| panic!("the fixture does not open: {e}"));
    assert_eq!(std::fs::read(dirs.vault()).unwrap(), before, "opening must not write");
    assert!(
        matches!(
            Vault::unlock(&dirs.vault(), "definitely-not-it"),
            Err(VaultError::AuthFailed)
        ),
        "a wrong password is refused"
    );
    let servers = v.data.servers.len();
    assert!(servers > 0, "the fixture should have hosts");
    for s in &v.data.servers {
        assert!(
            !s.id.is_empty() && !s.name.is_empty() && s.port != 0,
            "a host of the fixture is incomplete"
        );
    }
    let tree = Tree::build(&v.data, &[]);
    assert_eq!(
        tree.count(ItemKind::Server),
        servers,
        "every host is in the tree exactly once"
    );
    assert_eq!(tree.count(ItemKind::Note), v.data.notes.len());
    assert_eq!(tree.count(ItemKind::Script), v.data.scripts.len());
    for s in &v.data.servers {
        // the context of every host resolves without loops
        let c = ctx_for_server(&v.data, &s.id);
        assert_eq!(c.host.as_deref(), Some(s.id.as_str()));
    }
    eprintln!(
        "fixture: {servers} hosts, {} folders, {} notes, {} scripts",
        v.data.folders.len(),
        v.data.notes.len(),
        v.data.scripts.len()
    );
    // saving and opening again gives the same content (on the copy)
    let first = v.data.clone();
    v.save().unwrap();
    let again = Vault::unlock(&dirs.vault(), &master).unwrap();
    assert_eq!(again.data, first);
}

#[test]
fn the_old_programs_settings_are_read_and_survive_a_save() {
    let Some((src, _)) = fixture() else { return };
    if !src.join("settings.json").is_file() {
        eprintln!("SKIPPED: the fixture has no settings.json");
        return;
    }
    let dirs = copy_fixture(&src, "fx-settings");
    let original: Value = serde_json::from_slice(&std::fs::read(dirs.settings()).unwrap()).unwrap();
    let mut s = SettingsStore::open(Registry::standard(), &dirs.settings(), &dirs.settings_v2());
    assert!(
        s.warnings().is_empty(),
        "a file of the old program gives no warnings: {:?}",
        s.warnings()
    );
    // every known key has the value of the file (after the old clamping), every unknown key is kept
    let g = s.settings();
    if let Some(l) = original.get("language").and_then(Value::as_str) {
        assert_eq!(g.language, l);
    }
    s.set(&d256_core::registry::Layer::Global, "auto_lock_minutes", json!(3))
        .unwrap();
    s.save().unwrap();
    let saved: Value = serde_json::from_slice(&std::fs::read(dirs.settings()).unwrap()).unwrap();
    for (k, v) in original.as_object().unwrap() {
        if k != "auto_lock_minutes" {
            assert_eq!(&saved[k], v, "key {k} changed by a save");
        }
    }
    assert_eq!(saved["auto_lock_minutes"], 3);
}
