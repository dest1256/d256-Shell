//! Part 6(a): the data of the running program (vault open / lock / auto-lock, settings of a host) and the start screens.
#![allow(clippy::unwrap_used, clippy::expect_used)] // tests: a failure should stop the test

use d256_app::data::{Data, Job};
use d256_app::lock_screen::LockScreen;
use d256_app::{AppState, setup};
use d256_core::auth::StartState;
use d256_core::i18n;
use d256_core::paths::{DataDirs, prepare};
use d256_core::registry::Layer;
use d256_core::vault::{Folder, KdfParams, Server, VaultError};
use egui_kittest::{Harness, kittest::Queryable};
use serde_json::json;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

static LANG: std::sync::Mutex<()> = std::sync::Mutex::new(());
const FAST: KdfParams = KdfParams {
    m_cost_kib: 64,
    t_cost: 1,
    p_cost: 1,
};
const MASTER: &str = "master-pass-1";

fn dirs(name: &str) -> DataDirs {
    let dir = std::env::temp_dir().join(format!("d256-auth-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    prepare(dir).unwrap()
}

fn data(name: &str) -> (Data, Instant) {
    let now = Instant::now();
    (Data::open(dirs(name), FAST, now).unwrap(), now)
}

/// Run a job and wait for its result.
fn run(d: &mut Data, job: Job, pw: &str, now: Instant) -> Result<(), VaultError> {
    d.begin(job, Zeroizing::new(pw.to_owned()));
    for _ in 0..2000 {
        if let Some((j, r)) = d.poll(now) {
            assert_eq!(j, job);
            return r;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("the job did not finish");
}

fn server(id: &str, name: &str) -> Server {
    Server {
        id: id.into(),
        name: name.into(),
        host: "h".into(),
        port: 22,
        username: "u".into(),
        password: String::new(),
        kind: "ssh".into(),
        initial_dir: None,
        ssh_extra_args: None,
        key_path: None,
        key_passphrase: String::new(),
        key_data: String::new(),
        created: 0,
        updated: 0,
    }
}

#[test]
fn create_lock_and_unlock() {
    let (mut d, now) = data("flow");
    assert_eq!(d.start_state(), StartState::NoVault);
    assert!(!d.is_unlocked());
    run(&mut d, Job::Create, MASTER, now).unwrap();
    assert!(d.is_unlocked());
    assert_eq!(d.start_state(), StartState::Locked { backup_exists: false });
    d.vault_mut().unwrap().data.servers.push(server("s1", "one"));
    d.vault().unwrap().save().unwrap();
    d.lock();
    assert!(!d.is_unlocked() && d.vault().is_none());
    assert!(d.tree().items.is_empty(), "nothing is shown while locked");
    let wrong = run(&mut d, Job::Unlock, "not-the-master", now).unwrap_err();
    assert!(matches!(wrong, VaultError::AuthFailed));
    assert!(!d.is_unlocked());
    run(&mut d, Job::Unlock, MASTER, now).unwrap();
    assert_eq!(d.tree().items[0].name, "one");
}

#[test]
fn a_job_is_ignored_while_another_runs_or_the_vault_is_open() {
    let (mut d, now) = data("busy");
    d.begin(Job::Create, Zeroizing::new(MASTER.to_owned()));
    assert_eq!(d.busy(), Some(Job::Create));
    d.begin(Job::Unlock, Zeroizing::new("other-pass-1".to_owned()));
    assert_eq!(d.busy(), Some(Job::Create));
    for _ in 0..2000 {
        if d.poll(now).is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(d.is_unlocked() && d.busy().is_none());
    d.begin(Job::Unlock, Zeroizing::new("x".to_owned()));
    assert!(d.busy().is_none(), "an open vault is not opened again");
}

#[test]
fn restore_from_the_backup() {
    let (mut d, now) = data("restore");
    run(&mut d, Job::Create, MASTER, now).unwrap();
    d.vault_mut().unwrap().data.servers.push(server("s1", "kept"));
    d.vault().unwrap().save().unwrap(); // the empty vault becomes vault.bin.bak
    d.vault_mut().unwrap().data.servers.push(server("s2", "second"));
    d.vault().unwrap().save().unwrap(); // the one-server vault is vault.bin.bak now
    d.lock();
    std::fs::write(
        d.dirs.vault(),
        b"garbage garbage garbage garbage garbage garbage garbage garbage garbage",
    )
    .unwrap();
    assert_eq!(d.start_state(), StartState::Locked { backup_exists: true });
    let e = run(&mut d, Job::Unlock, MASTER, now).unwrap_err();
    assert!(matches!(e, VaultError::Corrupt(_)));
    run(&mut d, Job::Restore, MASTER, now).unwrap();
    assert_eq!(d.tree().items.len(), 1);
    assert!(
        d.dirs.root.join("vault.bin.corrupt").exists(),
        "the broken file is kept"
    );
}

#[test]
fn auto_lock_follows_the_setting_and_the_activity() {
    let (mut d, t0) = data("idle");
    run(&mut d, Job::Create, MASTER, t0).unwrap();
    let at = |s: u64| t0 + Duration::from_secs(s);
    // off by default
    assert!(!d.auto_lock(at(100_000), false));
    assert_eq!(d.lock_in(at(5)), None);
    d.settings.set(&Layer::Global, "auto_lock_minutes", json!(2)).unwrap();
    assert_eq!(d.lock_in(at(20)), Some(Duration::from_secs(100)));
    assert!(!d.auto_lock(at(119), false));
    d.activity(at(100));
    assert!(!d.auto_lock(at(219), false), "the activity restarted the count");
    assert!(!d.auto_lock(at(300), true), "unsaved changes block the lock");
    assert!(d.is_unlocked());
    assert!(d.auto_lock(at(300), false));
    assert!(!d.is_unlocked());
    assert_eq!(d.lock_in(at(301)), None, "nothing to wait for while locked");
    // the vault was locked by the timer, so the same master password opens it again
    run(&mut d, Job::Unlock, MASTER, at(400)).unwrap();
    assert!(!d.auto_lock(at(401), false));
}

#[test]
fn a_host_gets_the_settings_of_its_folders() {
    let (mut d, now) = data("ctx");
    run(&mut d, Job::Create, MASTER, now).unwrap();
    {
        let v = d.vault_mut().unwrap();
        v.data.servers = vec![server("s1", "in a folder"), server("s2", "alone")];
        v.data.folders = vec![
            Folder {
                id: "f1".into(),
                name: "Prod".into(),
                parent: None,
            },
            Folder {
                id: "f2".into(),
                name: "eu".into(),
                parent: Some("f1".into()),
            },
        ];
        v.data.placement.insert("server:s1".into(), "f2".into());
    }
    d.settings.set(&Layer::Global, "font_size", json!(14)).unwrap();
    d.settings
        .set(&Layer::Folder("f1".into()), "font_size", json!(18))
        .unwrap();
    assert_eq!(d.settings_for_server("s1").font_size, 18);
    assert_eq!(d.settings_for_server("s2").font_size, 14);
    d.settings
        .set(&Layer::Host("s1".into()), "font_size", json!(22))
        .unwrap();
    assert_eq!(d.settings_for_server("s1").font_size, 22);
    assert_eq!(d.global().font_size, 14);
}

#[test]
fn start_clears_the_run_folder_and_reads_the_settings() {
    let dirs = dirs("start");
    std::fs::write(dirs.run().join("old.sock"), b"x").unwrap();
    std::fs::write(dirs.settings(), r#"{"auto_lock_minutes":7,"language":"de"}"#).unwrap();
    let d = Data::open(dirs, FAST, Instant::now()).unwrap();
    assert!(!d.dirs.run().join("old.sock").exists());
    assert!(d.dirs.run().is_dir());
    assert_eq!(d.global().auto_lock_minutes, 7);
    assert_eq!(d.global().language, "de");
}

#[test]
fn another_copys_settings_are_picked_up_on_focus() {
    let (mut a, now) = data("focus");
    let mut b = Data::open(a.dirs.clone(), FAST, now).unwrap();
    b.settings.set(&Layer::Global, "auto_lock_minutes", json!(9)).unwrap();
    b.settings.save().unwrap();
    assert_eq!(a.global().auto_lock_minutes, 0);
    assert_eq!(a.on_focus(), ["auto_lock_minutes"]);
    assert_eq!(a.global().auto_lock_minutes, 9);
}

#[test]
fn the_ssh_path_setting_is_what_the_probe_looks_at() {
    let (mut d, _) = data("sshpath");
    // a path in the settings that is no file: the search goes on to the usual places (the answer depends on the machine,
    // but it must not be the configured path)
    let missing = d.dirs.root.join("no-such-ssh").to_string_lossy().into_owned();
    d.settings.set(&Layer::Global, "ssh_path", json!(missing)).unwrap();
    assert_eq!(d.global().ssh_path, missing);
    if let Ok(found) = d.probe_ssh() {
        assert_ne!(found.path.to_string_lossy(), missing);
    }
    // a file that is not an ssh client is reported, not used
    let fake = d.dirs.root.join("fake-ssh");
    std::fs::write(&fake, b"#!/bin/sh\necho not ssh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    d.settings
        .set(&Layer::Global, "ssh_path", json!(fake.to_string_lossy()))
        .unwrap();
    if let Ok(found) = d.probe_ssh() {
        assert_ne!(
            found.path, fake,
            "a client that does not answer like ssh is not accepted"
        );
    }
}

// ------------------------------------------------------------------------------------------ the screens

type Rig = (LockScreen, AppState, Data, Instant);

fn harness(name: &str) -> Harness<'static, Rig> {
    let (d, now) = data(name);
    let tokens = AppState::default().tokens;
    Harness::builder()
        .with_size(egui::vec2(900.0, 600.0))
        .with_context_setup(move |ctx| setup(ctx, &tokens))
        .build_ui_state(
            |ui, (lock, st, data, now): &mut Rig| {
                d256_app::show_auth(ui, st, |ui, st| lock.show(ui, st, data, *now));
            },
            (LockScreen::new(), AppState::default(), d, now),
        )
}

fn type_into(h: &mut Harness<'static, Rig>, label: &str, text: &str) {
    h.get_by_label(label).focus();
    h.run();
    h.get_by_label(label).type_text(text);
    h.run();
}

fn wait_job(h: &mut Harness<'static, Rig>) {
    for _ in 0..2000 {
        h.step(); // a spinner keeps the ui repainting: `run` would refuse to settle
        if h.state().2.busy().is_none() {
            h.step();
            h.step();
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("the job did not finish");
}

#[test]
fn the_create_screen_checks_both_entries() {
    let _g = LANG.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_language("en");
    let mut h = harness("create-ui");
    h.run();
    h.get_by_label("Create a master password");
    type_into(&mut h, "Master password (at least 8 characters)", "abcdefgh");
    type_into(&mut h, "Repeat the master password", "abcdefgx");
    h.get_by_label("Create vault").click();
    h.run();
    h.get_by_label("The passwords do not match.");
    assert!(!h.state().2.is_unlocked());
    // too short
    h.state_mut().0 = LockScreen::new();
    h.run();
    type_into(&mut h, "Master password (at least 8 characters)", "short");
    type_into(&mut h, "Repeat the master password", "short");
    h.get_by_label("Create vault").click();
    h.run();
    h.get_by_label("The master password must be at least 8 characters long.");
    // right
    h.state_mut().0 = LockScreen::new();
    h.run();
    type_into(&mut h, "Master password (at least 8 characters)", MASTER);
    type_into(&mut h, "Repeat the master password", MASTER);
    h.get_by_label("Create vault").click();
    wait_job(&mut h);
    assert!(h.state().2.is_unlocked());
    assert!(h.state().2.dirs.vault().exists());
}

#[test]
fn the_unlock_screen_shows_the_error_and_opens_with_the_right_password() {
    let _g = LANG.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_language("en");
    let mut h = harness("unlock-ui");
    {
        let (_, _, d, now) = h.state_mut();
        let now = *now;
        run(d, Job::Create, MASTER, now).unwrap();
        d.lock();
    }
    h.run();
    h.get_by_label("Enter the master password to open the vault.");
    type_into(&mut h, "Master password", "wrong-master");
    h.get_by_label("Unlock").click();
    wait_job(&mut h);
    h.get_by_label("Wrong master password, or the vault file was changed or damaged.");
    assert!(!h.state().2.is_unlocked());
    h.state_mut().0 = LockScreen::new();
    h.run();
    type_into(&mut h, "Master password", MASTER);
    h.get_by_label("Unlock").click();
    wait_job(&mut h);
    assert!(h.state().2.is_unlocked());
}

#[test]
fn the_restore_button_appears_for_a_damaged_vault_with_a_backup() {
    let _g = LANG.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_language("en");
    let mut h = harness("restore-ui");
    {
        let (_, _, d, now) = h.state_mut();
        let now = *now;
        run(d, Job::Create, MASTER, now).unwrap();
        d.vault().unwrap().save().unwrap(); // makes vault.bin.bak
        d.lock();
        std::fs::write(
            d.dirs.vault(),
            b"damaged damaged damaged damaged damaged damaged damaged damaged",
        )
        .unwrap();
    }
    h.run();
    type_into(&mut h, "Master password", MASTER);
    h.get_by_label("Unlock").click();
    wait_job(&mut h);
    h.get_by_label("The vault file is damaged (invalid header).");
    h.get_by_label("Restore from the backup (vault.bin.bak)").click();
    wait_job(&mut h);
    assert!(h.state().2.is_unlocked());
}

#[test]
fn the_texts_are_in_every_language() {
    let _g = LANG.lock().unwrap_or_else(|e| e.into_inner());
    for (code, _) in i18n::LANGUAGES.iter().filter(|(c, _)| *c != "en") {
        for k in [
            "Create a master password",
            "It encrypts the passwords of your servers. The data folder can be moved to another computer.",
            "The master password cannot be recovered: if you forget it, the saved passwords will be lost.",
            "Master password (at least 8 characters)",
            "Repeat the master password",
            "Create vault",
            "Master password",
            "Enter the master password to open the vault.",
            "Unlock",
            "Restore from the backup (vault.bin.bak)",
            "The vault was restored from the backup.",
            "The passwords do not match.",
            "The master password must be at least 8 characters long.",
            "Wrong master password, or the vault file was changed or damaged.",
            "The vault file is damaged ({0}).",
            "Current master password",
            "New master password",
            "Repeat the new password",
            "Master password changed.",
            "Change master password",
        ] {
            assert!(i18n::has_entry(code, k), "{code}: no catalog entry for {k:?}");
        }
    }
}
