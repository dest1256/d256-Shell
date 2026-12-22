//! Part 5(g): the registry against the old `Settings` (names, defaults, ranges, what the old version does with odd
//! files), the layers, the two files, migration, import and export.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::store::ImportMode;
use super::*;
use crate::settings::Settings;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("d256shell-reg-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn open(d: &std::path::Path) -> SettingsStore {
    SettingsStore::open(
        Registry::standard(),
        &d.join("settings.json"),
        &d.join("settings.v2.json"),
    )
}

fn write(d: &std::path::Path, name: &str, v: &Value) {
    std::fs::write(d.join(name), serde_json::to_vec_pretty(v).unwrap()).unwrap();
}

fn read(d: &std::path::Path, name: &str) -> Value {
    serde_json::from_slice(&std::fs::read(d.join(name)).unwrap()).unwrap()
}

fn host(id: &str, folders: &[&str]) -> Ctx {
    Ctx {
        folders: folders.iter().map(|s| s.to_string()).collect(),
        host: Some(id.into()),
    }
}

// ------------------------------------------------------------------------------------------------ the table

#[test]
fn the_table_is_the_old_settings_struct_key_for_key() {
    let old = serde_json::to_value(Settings::default()).unwrap();
    let old = old.as_object().unwrap();
    // the keys of the old file; keys that exist only in this version (`Store::V2`) are not in it
    let mut keys: Vec<&str> = DEFS
        .iter()
        .filter(|d| d.store == Store::Legacy)
        .map(|d| d.key)
        .collect();
    keys.sort_unstable();
    let before = keys.len();
    keys.dedup();
    assert_eq!(before, keys.len(), "a key twice");
    let mut want: Vec<&str> = old.keys().map(String::as_str).collect();
    want.sort_unstable();
    assert_eq!(
        keys, want,
        "the registry has exactly the keys of settings.json"
    );
    for d in DEFS.iter().filter(|d| d.store == Store::Legacy) {
        assert_eq!(d.default_value(), old[d.key], "{}: default", d.key);
        assert_eq!(
            d.coerce(&d.default_value()),
            Some(d.default_value()),
            "{}: default is valid",
            d.key
        );
        assert!(d.validate(&d.default_value()).is_ok(), "{}", d.key);
        assert!(d.scopes.allows(&Layer::Global), "{}", d.key);
    }
}

#[test]
fn validation_is_strict_for_input_and_tolerant_for_files() {
    let d = DEFS.iter().find(|d| d.key == "font_size").unwrap();
    assert_eq!(
        d.coerce(&json!(9999)),
        Some(json!(48)),
        "a file is clamped, as the old version did"
    );
    assert_eq!(d.coerce(&json!("big")), None, "a wrong type is not usable");
    assert!(d.validate(&json!(9999)).is_err() && d.validate(&json!(5)).is_err());
    assert_eq!(d.validate(&json!(18)), Ok(json!(18)));
    assert!(d.validate(&json!("18")).is_err() && d.validate(&json!(1.5)).is_err());
    let e = DEFS.iter().find(|d| d.key == "cursor_style").unwrap();
    assert_eq!(e.coerce(&json!("x")), None);
    assert!(e.validate(&json!("x")).unwrap_err().contains("bar"));
    let b = DEFS.iter().find(|d| d.key == "keep_mtime").unwrap();
    assert!(b.validate(&json!(1)).is_err());
    let s = DEFS.iter().find(|d| d.key == "app_theme").unwrap();
    assert_eq!(
        s.coerce(&json!("")),
        Some(json!("dark")),
        "empty = the default"
    );
    assert!(s.validate(&json!("")).is_err());
    assert!(s.validate(&json!("x".repeat(65))).is_err());
}

// ------------------------------------------------------------------------------------------------ the old file

/// What the old version makes of a file (typed values are the same as in the new one) and what the registry makes.
fn same_as_old(d: &std::path::Path, doc: &Value) {
    write(d, "settings.json", doc);
    let old = Settings::load(&d.join("settings.json"));
    assert_eq!(open(d).settings(), old, "for {doc}");
}

#[test]
fn odd_values_give_what_the_old_version_gives() {
    let d = dir("parity");
    for doc in [
        json!({}),
        json!({"font_size": 9999, "scrollback": 1, "cursor_style": "x", "right_click": "y", "wheel_mode": "z"}),
        json!({"font_size": 1, "parallel_transfers": 99, "drag_out_limit_mb": 0, "editor_limit_mb": 1000, "auto_lock_minutes": 5000}),
        json!({"monitor_interval_ms": 5}),
        json!({"monitor_interval_ms": 10_000_000}),
        json!({"monitor_interval_sec": 5}),
        json!({"monitor_interval_sec": 5, "monitor_interval_ms": 250}),
        json!({"clone_mode": "never", "tabs_position": "bottom", "language": "klingon"}),
        json!({"clone_mode": "view", "tabs_position": "left", "language": "ru", "scheme": "nord", "app_theme": ""}),
        json!({"monitor_col_target": "", "monitor_cols": {"": ["cpu"], "local": ["a", "", "b"]}}),
        json!({"script_names": {"a": "  Name  ", "b": "   ", "c": "x".repeat(300)}, "script_links": ["a", " ", "a", "a", "b"]}),
        json!({"shell_profiles": [{"id": "p", "program": "sh"}, {"id": "", "program": "x"}, {"id": "q", "program": "  "}]}),
        json!({"saved_tabs": [{"kind": "ssh"}, 5, "x", {"kind": "sftp"}]}),
        json!({"future_option": true, "font_size": 20, "auto_password": "expect", "check_updates": false}),
        json!({"paste_warn_lines": 10, "paste_warn_bytes": 100, "sftp_log": false, "icons": {"k": "v"}}),
    ] {
        same_as_old(&d, &doc);
    }
    // 100 monitor columns, only 60 indicators each
    let many: Value =
        json!({"monitor_cols": {"local": (0..100).map(|i| format!("k{i}")).collect::<Vec<_>>()}});
    same_as_old(&d, &many);
}

#[test]
fn a_wrong_type_costs_only_that_key_not_the_whole_file() {
    // the old version drops EVERY setting when one has the wrong type (serde fails, defaults are used); here only that key
    let d = dir("wrongtype");
    write(
        &d,
        "settings.json",
        &json!({"font_size": "big", "scheme": "nord", "scrollback": 500}),
    );
    let s = open(&d).settings();
    assert_eq!(
        (s.font_size, s.scheme.as_str(), s.scrollback),
        (14, "nord", 500)
    );
}

#[test]
fn a_broken_file_gives_defaults_a_warning_and_a_backup_when_overwritten() {
    let d = dir("broken");
    std::fs::write(d.join("settings.json"), "{not json").unwrap();
    let mut s = open(&d);
    assert_eq!(s.settings(), Settings::default());
    assert_eq!(s.warnings().len(), 1);
    s.set(&Layer::Global, "font_size", json!(16)).unwrap();
    s.save().unwrap();
    assert_eq!(
        std::fs::read_to_string(d.join("settings.json.bad")).unwrap(),
        "{not json"
    );
    assert_eq!(Settings::load(&d.join("settings.json")).font_size, 16);
}

// ------------------------------------------------------------------------------------------------ layers

#[test]
fn host_beats_the_nearest_folder_beats_the_outer_one_beats_global() {
    let d = dir("layers");
    let mut s = open(&d);
    let ctx = host("h1", &["outer", "inner"]);
    let get = |s: &SettingsStore| s.get("font_size", &ctx).unwrap();
    assert_eq!(
        get(&s),
        Resolved {
            value: json!(14),
            source: Source::Default
        }
    );
    s.set(&Layer::Global, "font_size", json!(16)).unwrap();
    assert_eq!(
        get(&s),
        Resolved {
            value: json!(16),
            source: Source::Global
        }
    );
    s.set(&Layer::Folder("outer".into()), "font_size", json!(18))
        .unwrap();
    assert_eq!(
        get(&s),
        Resolved {
            value: json!(18),
            source: Source::Folder("outer".into())
        }
    );
    s.set(&Layer::Folder("inner".into()), "font_size", json!(20))
        .unwrap();
    assert_eq!(
        get(&s),
        Resolved {
            value: json!(20),
            source: Source::Folder("inner".into())
        }
    );
    s.set(&Layer::Host("h1".into()), "font_size", json!(22))
        .unwrap();
    assert_eq!(
        get(&s),
        Resolved {
            value: json!(22),
            source: Source::Host("h1".into())
        }
    );
    // other hosts and the global view are not affected
    assert_eq!(
        s.get("font_size", &host("h2", &["outer"])).unwrap().value,
        json!(18)
    );
    assert_eq!(s.global("font_size"), Some(json!(16)));
    assert_eq!(s.settings_for(&ctx).font_size, 22);
    assert_eq!(s.settings().font_size, 16);
    // taking the override away shows the next layer again
    s.reset(&Layer::Host("h1".into()), "font_size").unwrap();
    assert_eq!(get(&s).source, Source::Folder("inner".into()));
    assert_eq!(
        s.overridden(&Layer::Folder("inner".into())),
        vec!["font_size"]
    );
}

#[test]
fn only_keys_with_the_scope_can_be_overridden_and_values_are_checked() {
    let d = dir("scope");
    let mut s = open(&d);
    assert_eq!(
        s.set(&Layer::Host("h".into()), "language", json!("ru")),
        Err(SetError::Scope)
    );
    assert_eq!(
        s.set(&Layer::Folder("f".into()), "app_theme", json!("dark")),
        Err(SetError::Scope)
    );
    assert_eq!(
        s.set(&Layer::Global, "nope", json!(1)),
        Err(SetError::UnknownKey)
    );
    assert_eq!(
        s.set(&Layer::Host(String::new()), "font_size", json!(10)),
        Err(SetError::BadId)
    );
    assert!(matches!(
        s.set(&Layer::Global, "font_size", json!(500)),
        Err(SetError::Invalid(_))
    ));
    assert!(matches!(
        s.set(&Layer::Host("h".into()), "scheme", json!(5)),
        Err(SetError::Invalid(_))
    ));
    assert_eq!(s.global("font_size"), Some(json!(14)), "nothing was stored");
    // a hand-edited file with an override in a layer that is not allowed, or an invalid one, is ignored
    write(
        &d,
        "settings.v2.json",
        &json!({"schema_version": 1, "hosts": {"h": {"language": "ru", "font_size": "huge", "scrollback": 777}}}),
    );
    let s = open(&d);
    let c = host("h", &[]);
    assert_eq!(s.get("language", &c).unwrap().source, Source::Default);
    assert_eq!(s.get("font_size", &c).unwrap().source, Source::Default);
    assert_eq!(
        s.get("scrollback", &c).unwrap(),
        Resolved {
            value: json!(777),
            source: Source::Host("h".into())
        }
    );
}

#[test]
fn resetting_a_section_or_everything_leaves_the_data_keys_alone() {
    let d = dir("reset");
    let mut s = open(&d);
    s.set(&Layer::Global, "font_size", json!(20)).unwrap();
    s.set(&Layer::Global, "scheme", json!("nord")).unwrap();
    s.set(&Layer::Global, "language", json!("de")).unwrap();
    s.set(&Layer::Global, "saved_tabs", json!([{"kind": "ssh"}]))
        .unwrap();
    let c = s.reset_section(&Layer::Global, Section::Terminal);
    assert_eq!(c, vec!["font_size"]);
    assert_eq!(
        s.global("scheme"),
        Some(json!("nord")),
        "Appearance was not reset"
    );
    let c = s.reset_all(&Layer::Global);
    assert!(c.contains(&"scheme".to_string()) && c.contains(&"language".to_string()));
    assert_eq!(
        s.global("saved_tabs"),
        Some(json!([{"kind": "ssh"}])),
        "the tabs of the last run are data"
    );
    assert_eq!(
        s.reset(&Layer::Global, "font_size"),
        Ok(vec![]),
        "already at the default: no change"
    );
}

#[test]
fn listeners_hear_the_changed_keys_once_and_nothing_for_no_change() {
    let d = dir("listen");
    let mut s = open(&d);
    let heard: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let h = heard.clone();
    s.subscribe(move |keys| h.lock().unwrap().push(keys.to_vec()));
    s.set(&Layer::Global, "font_size", json!(16)).unwrap();
    s.set(&Layer::Global, "font_size", json!(16)).unwrap();
    s.set(&Layer::Host("h".into()), "font_size", json!(12))
        .unwrap();
    s.forget(&Layer::Host("h".into()));
    assert_eq!(
        *heard.lock().unwrap(),
        vec![
            vec!["font_size".to_string()],
            vec!["font_size".to_string()],
            vec!["font_size".to_string()]
        ]
    );
    assert!(s.overridden(&Layer::Host("h".into())).is_empty());
}

// ------------------------------------------------------------------------------------------------ the files

#[test]
fn settings_json_keeps_unknown_keys_and_is_read_by_the_old_version() {
    let d = dir("files");
    write(
        &d,
        "settings.json",
        &json!({"font_size": 20, "from_a_newer_version": {"x": [1, 2]}}),
    );
    let mut s = open(&d);
    s.set(&Layer::Global, "scheme", json!("nord")).unwrap();
    s.set(&Layer::Host("h1".into()), "scheme", json!("campbell"))
        .unwrap();
    s.save().unwrap();
    let j = read(&d, "settings.json");
    assert_eq!(
        j["from_a_newer_version"],
        json!({"x": [1, 2]}),
        "unknown keys survive"
    );
    assert_eq!(j["scheme"], "nord");
    assert!(
        j.get("hosts").is_none(),
        "overrides are NOT in settings.json"
    );
    let old = Settings::load(&d.join("settings.json"));
    assert_eq!((old.font_size, old.scheme.as_str()), (20, "nord"));
    let v2 = read(&d, "settings.v2.json");
    assert_eq!(v2["schema_version"], 1);
    assert_eq!(v2["hosts"]["h1"]["scheme"], "campbell");
    assert!(
        v2["global"].as_object().unwrap().is_empty(),
        "legacy keys are not copied to the v2 file"
    );
    // nothing changed -> nothing written
    let before = std::fs::metadata(d.join("settings.v2.json"))
        .unwrap()
        .modified()
        .unwrap();
    let mut s2 = open(&d);
    s2.save().unwrap();
    assert_eq!(
        std::fs::metadata(d.join("settings.v2.json"))
            .unwrap()
            .modified()
            .unwrap(),
        before
    );
    assert_eq!(
        s2.get("scheme", &host("h1", &[])).unwrap().value,
        json!("campbell")
    );
}

static V2_DEFS: &[Def] = &[
    Def {
        key: "new_option",
        kind: Kind::Int { min: 0, max: 10 },
        default: Dv::Int(3),
        label: "New option",
        hint: "",
        section: Section::General,
        scopes: Scopes::ALL,
        store: Store::V2,
        apply: Apply::Live,
        widget: Widget::Auto,
        visible: true,
        export: true,
        keywords: &[],
    },
    DEFS[0],
    DEFS[13],
];

#[test]
fn a_v2_key_lives_in_the_v2_file_only() {
    let d = dir("v2key");
    let mut s = SettingsStore::open(
        Registry::new(V2_DEFS),
        &d.join("settings.json"),
        &d.join("settings.v2.json"),
    );
    s.set(&Layer::Global, "new_option", json!(7)).unwrap();
    s.set(&Layer::Global, "language", json!("de")).unwrap();
    s.save().unwrap();
    assert_eq!(
        read(&d, "settings.v2.json")["global"],
        json!({"new_option": 7})
    );
    assert_eq!(read(&d, "settings.json")["language"], "de");
    assert!(read(&d, "settings.json").get("new_option").is_none());
    let s = SettingsStore::open(
        Registry::new(V2_DEFS),
        &d.join("settings.json"),
        &d.join("settings.v2.json"),
    );
    assert_eq!(s.global("new_option"), Some(json!(7)));
}

#[test]
fn a_v2_file_of_a_newer_version_is_read_but_never_overwritten() {
    let d = dir("newer");
    let doc = json!({"schema_version": 9, "global": {"new_option": 5}, "hosts": {"h": {"new_option": 8}}, "future": 1});
    write(&d, "settings.v2.json", &doc);
    let mut s = SettingsStore::open(
        Registry::new(V2_DEFS),
        &d.join("settings.json"),
        &d.join("settings.v2.json"),
    );
    assert_eq!(s.warnings().len(), 1);
    assert_eq!(s.global("new_option"), Some(json!(5)));
    assert_eq!(
        s.get("new_option", &host("h", &[])).unwrap().value,
        json!(8)
    );
    assert_eq!(
        s.set(&Layer::Global, "new_option", json!(6)),
        Err(SetError::ReadOnly)
    );
    assert_eq!(
        s.set(&Layer::Host("h".into()), "new_option", json!(2)),
        Err(SetError::ReadOnly)
    );
    // the legacy file still works
    s.set(&Layer::Global, "language", json!("fr")).unwrap();
    s.save().unwrap();
    assert_eq!(read(&d, "settings.v2.json"), doc, "untouched");
}

#[test]
fn old_layouts_are_migrated_and_unknown_top_level_fields_are_kept() {
    let d = dir("migrate");
    // version 0: no schema_version, the interval in seconds, in the global part, a folder and a host
    write(
        &d,
        "settings.v2.json",
        &json!({"global": {"monitor_interval_sec": 4}, "folders": {"f": {"monitor_interval_sec": 3}}, "hosts": {"h": {"monitor_interval_sec": 2, "monitor_interval_ms": 900}}, "note": "x"}),
    );
    let mut s = open(&d);
    assert_eq!(
        s.get("monitor_interval_ms", &host("h", &["f"]))
            .unwrap()
            .value,
        json!(900),
        "the new field wins"
    );
    assert_eq!(
        s.get("monitor_interval_ms", &host("h2", &["f"]))
            .unwrap()
            .value,
        json!(3000)
    );
    s.set(&Layer::Global, "font_size", json!(15)).unwrap();
    s.save().unwrap();
    let v2 = read(&d, "settings.v2.json");
    assert_eq!(v2["schema_version"], 1);
    assert_eq!(v2["folders"]["f"], json!({"monitor_interval_ms": 3000}));
    assert_eq!(v2["note"], "x");
    // the same in the old file: seconds -> ms, the old key is gone after a save
    write(&d, "settings.json", &json!({"monitor_interval_sec": 5}));
    let mut s = open(&d);
    assert_eq!(s.global("monitor_interval_ms"), Some(json!(5000)));
    s.set(&Layer::Global, "font_size", json!(16)).unwrap();
    s.save().unwrap();
    assert!(read(&d, "settings.json")
        .get("monitor_interval_sec")
        .is_none());
    assert_eq!(read(&d, "settings.json")["monitor_interval_ms"], 5000);
}

#[test]
fn a_v2_file_that_is_only_migrated_is_rewritten_on_save() {
    let d = dir("migrate2");
    write(&d, "settings.v2.json", &json!({"global": {}}));
    let mut s = open(&d);
    s.save().unwrap();
    assert_eq!(read(&d, "settings.v2.json")["schema_version"], 1);
}

// ------------------------------------------------------------------------------------------------ export / import

#[test]
fn export_leaves_out_machine_specific_keys_and_roundtrips() {
    let d = dir("export");
    let mut a = open(&d);
    a.set(&Layer::Global, "font_size", json!(19)).unwrap();
    a.set(&Layer::Global, "ssh_path", json!("C:\\ssh.exe"))
        .unwrap();
    a.set(&Layer::Global, "saved_tabs", json!([{"k": 1}]))
        .unwrap();
    a.set(&Layer::Global, "script_links", json!(["/x.sh"]))
        .unwrap();
    a.set(&Layer::Folder("f".into()), "scheme", json!("nord"))
        .unwrap();
    a.set(&Layer::Host("h".into()), "scrollback", json!(5000))
        .unwrap();
    let doc = a.export();
    assert_eq!(doc["format"], EXPORT_FORMAT_FOR_TESTS);
    let g = doc["global"].as_object().unwrap();
    for k in ["ssh_path", "saved_tabs", "script_links", "icons"] {
        assert!(!g.contains_key(k), "{k} is not exported");
    }
    assert_eq!(g["font_size"], 19);
    assert!(!doc.to_string().contains("ssh.exe"));
    // into an empty store
    let d2 = dir("export2");
    let mut b = open(&d2);
    let p = b.import_preview(&doc, ImportMode::Merge).unwrap();
    assert!(p.rejected.is_empty(), "{p:?}");
    assert!(p.unchanged > 20, "most values are the defaults already");
    let keys = b.apply_import(&p).unwrap();
    assert!(keys.contains(&"font_size".to_string()) && keys.contains(&"scheme".to_string()));
    assert_eq!(b.global("font_size"), Some(json!(19)));
    assert_eq!(
        b.get("scheme", &host("x", &["f"])).unwrap().value,
        json!("nord")
    );
    assert_eq!(
        b.get("scrollback", &host("h", &[])).unwrap().value,
        json!(5000)
    );
    assert_eq!(b.global("ssh_path"), Some(json!("")));
    assert_eq!(b.export(), doc, "export(import(export)) is the same");
    // importing it again changes nothing
    let again = b.import_preview(&doc, ImportMode::Replace).unwrap();
    assert!(
        again.changes.is_empty() && again.rejected.is_empty(),
        "{again:?}"
    );
}

const EXPORT_FORMAT_FOR_TESTS: &str = "d256-shell-settings";

#[test]
fn the_preview_says_what_changes_and_what_is_refused() {
    let d = dir("preview");
    let mut s = open(&d);
    s.set(&Layer::Global, "font_size", json!(16)).unwrap();
    let doc = json!({
        "format": EXPORT_FORMAT_FOR_TESTS, "schema_version": 1,
        "global": {"font_size": 18, "scrollback": 99, "bogus": 1, "ssh_path": "x", "cursor_style": "block", "keep_mtime": true},
        "folders": {"f": {"language": "ru", "scheme": "nord"}},
        "hosts": {"": {"scheme": "nord"}, "h": {"font_size": "big"}}
    });
    let p = s.import_preview(&doc, ImportMode::Merge).unwrap();
    let changed: Vec<(&Layer, &str)> = p
        .changes
        .iter()
        .map(|c| (&c.layer, c.key.as_str()))
        .collect();
    assert!(
        changed.contains(&(&Layer::Global, "font_size"))
            && changed.contains(&(&Layer::Global, "cursor_style"))
    );
    assert!(changed.contains(&(&Layer::Folder("f".into()), "scheme")));
    let fs = p
        .changes
        .iter()
        .find(|c| c.key == "font_size" && c.layer == Layer::Global)
        .unwrap();
    assert_eq!(
        (fs.old.clone(), fs.new.clone()),
        (Some(json!(16)), Some(json!(18)))
    );
    assert_eq!(p.unchanged, 1, "keep_mtime is already true");
    let why = |k: &str| {
        p.rejected
            .iter()
            .find(|r| r.key == k)
            .map(|r| r.reason.clone())
            .unwrap_or_default()
    };
    assert!(
        !why("scrollback").is_empty(),
        "99 is below the range: {p:?}"
    );
    assert!(!why("bogus").is_empty() && !why("ssh_path").is_empty() && !why("language").is_empty());
    assert_eq!(p.rejected.len(), 6, "{:#?}", p.rejected); // scrollback, bogus, ssh_path, language, bad id, font_size "big"
                                                          // the preview changed nothing
    assert_eq!(s.global("font_size"), Some(json!(16)));
    assert!(s.overridden(&Layer::Folder("f".into())).is_empty());
    s.apply_import(&p).unwrap();
    assert_eq!(s.global("font_size"), Some(json!(18)));
}

#[test]
fn merge_keeps_what_the_file_does_not_mention_replace_resets_it() {
    let d = dir("replace");
    let mut s = open(&d);
    s.set(&Layer::Global, "font_size", json!(16)).unwrap();
    s.set(&Layer::Global, "scheme", json!("nord")).unwrap();
    s.set(&Layer::Global, "ssh_path", json!("/usr/bin/ssh"))
        .unwrap();
    s.set(&Layer::Host("h".into()), "font_size", json!(10))
        .unwrap();
    let doc = json!({"format": EXPORT_FORMAT_FOR_TESTS, "schema_version": 1, "global": {"scheme": "campbell"}});
    let m = s.import_preview(&doc, ImportMode::Merge).unwrap();
    assert_eq!(m.changes.len(), 1);
    let r = s.import_preview(&doc, ImportMode::Replace).unwrap();
    let keys: Vec<&str> = r.changes.iter().map(|c| c.key.as_str()).collect();
    assert!(
        keys.contains(&"font_size") && keys.contains(&"scheme"),
        "{keys:?}"
    );
    assert!(
        !keys.contains(&"ssh_path"),
        "machine-specific keys are not exported, so not reset"
    );
    assert_eq!(
        r.changes.iter().filter(|c| c.key == "font_size").count(),
        2,
        "global and the host override"
    );
    s.apply_import(&r).unwrap();
    assert_eq!(s.global("font_size"), Some(json!(14)));
    assert_eq!(s.global("scheme"), Some(json!("campbell")));
    assert_eq!(s.global("ssh_path"), Some(json!("/usr/bin/ssh")));
    assert!(s.overridden(&Layer::Host("h".into())).is_empty());
}

#[test]
fn files_that_are_not_ours_or_newer_are_refused_and_old_ones_migrated() {
    let d = dir("refuse");
    let s = open(&d);
    assert_eq!(
        s.import_preview(&json!({"font_size": 3}), ImportMode::Merge),
        Err(ImportError::NotSettings)
    );
    assert_eq!(
        s.import_preview(&json!([1]), ImportMode::Merge),
        Err(ImportError::NotSettings)
    );
    assert_eq!(
        s.import_preview(
            &json!({"format": EXPORT_FORMAT_FOR_TESTS, "schema_version": 7}),
            ImportMode::Merge
        ),
        Err(ImportError::Newer(7))
    );
    let old = json!({"format": EXPORT_FORMAT_FOR_TESTS, "global": {"monitor_interval_sec": 3}});
    let p = s.import_preview(&old, ImportMode::Merge).unwrap();
    assert_eq!(p.changes.len(), 1);
    assert_eq!(
        (p.changes[0].key.as_str(), p.changes[0].new.clone()),
        ("monitor_interval_ms", Some(json!(3000)))
    );
}

// ------------------------------------------------------------------------------------------------ search

#[test]
fn search_finds_by_caption_hint_key_keyword_and_section() {
    let r = Registry::standard();
    let keys = |q: &str| r.search(q).iter().map(|d| d.key).collect::<Vec<_>>();
    assert!(keys("font").contains(&"font_size") && keys("font").contains(&"font_family"));
    assert!(
        keys("FONT SIZE") == vec!["font_size"],
        "{:?}",
        keys("FONT SIZE")
    );
    assert!(keys("nord").contains(&"scheme"), "a keyword");
    assert!(keys("vault").contains(&"auto_lock_minutes"));
    assert!(keys("github").contains(&"check_updates"), "the hint");
    assert!(
        keys("monitor").contains(&"monitor_interval_ms"),
        "the section title"
    );
    assert!(keys("scrollback_x").is_empty());
    assert!(
        !keys("").is_empty() && keys("").len() == r.defs().iter().filter(|d| d.visible).count()
    );
    assert!(
        !keys("saved_tabs").contains(&"saved_tabs"),
        "data keys are not on the screen"
    );
    assert_eq!(r.section(Section::Security).count(), 1);
}

// ------------------------------------------------------------------------------------------------ scopes

#[test]
fn what_may_be_overridden_for_a_folder_or_a_host() {
    let reg = Registry::standard();
    let can = |k: &str, l: Layer| reg.get(k).unwrap().scopes.allows(&l);
    for k in ["scheme", "font_family", "font_size"] {
        assert!(
            can(k, Layer::Folder("f".into())) && can(k, Layer::Host("h".into())),
            "{k}"
        );
    }
    for k in [
        "language",
        "app_theme",
        "app_theme_auto",
        "app_theme_match",
        "ssh_path",
    ] {
        assert!(can(k, Layer::Global), "{k}");
        assert!(
            !can(k, Layer::Folder("f".into())) && !can(k, Layer::Host("h".into())),
            "{k} is global only"
        );
    }
}

// ------------------------------------------------------------------------------------------------ several copies of the program

#[test]
fn two_copies_changing_different_keys_lose_nothing() {
    let d = dir("multi1");
    write(&d, "settings.json", &json!({"from_a_newer_version": 1}));
    let mut a = open(&d);
    let mut b = open(&d); // both started before either saved
    a.set(&Layer::Global, "font_size", json!(20)).unwrap();
    a.set(&Layer::Host("h1".into()), "scheme", json!("nord"))
        .unwrap();
    b.set(&Layer::Global, "scrollback", json!(777)).unwrap();
    b.set(&Layer::Host("h2".into()), "scheme", json!("campbell"))
        .unwrap();
    b.set(&Layer::Folder("f".into()), "font_size", json!(11))
        .unwrap();
    a.save().unwrap();
    b.save().unwrap();
    let j = read(&d, "settings.json");
    assert_eq!(
        (j["font_size"].clone(), j["scrollback"].clone()),
        (json!(20), json!(777))
    );
    assert_eq!(j["from_a_newer_version"], 1);
    let v2 = read(&d, "settings.v2.json");
    assert_eq!(
        v2["hosts"]["h1"]["scheme"], "nord",
        "A's override survived B's save"
    );
    assert_eq!(v2["hosts"]["h2"]["scheme"], "campbell");
    assert_eq!(v2["folders"]["f"]["font_size"], 11);
    // B continues with the merged state
    assert_eq!(b.global("font_size"), Some(json!(20)));
    assert_eq!(
        b.get("scheme", &host("h1", &[])).unwrap().value,
        json!("nord")
    );
}

#[test]
fn on_the_same_key_the_last_save_wins_and_a_reset_is_not_undone() {
    let d = dir("multi2");
    let mut a = open(&d);
    let mut b = open(&d);
    a.set(&Layer::Global, "font_size", json!(20)).unwrap();
    a.set(&Layer::Global, "scheme", json!("nord")).unwrap();
    a.save().unwrap();
    b.set(&Layer::Global, "font_size", json!(30)).unwrap();
    b.save().unwrap();
    assert_eq!(read(&d, "settings.json")["font_size"], 30);
    assert_eq!(
        read(&d, "settings.json")["scheme"],
        "nord",
        "B never touched it"
    );
    // B had loaded before A saved `scheme`, then resets it: gone from the file
    let mut c = open(&d);
    c.reset(&Layer::Global, "scheme").unwrap();
    a.set(&Layer::Global, "scrollback", json!(500)).unwrap();
    c.save().unwrap();
    a.save().unwrap();
    let j = read(&d, "settings.json");
    assert!(j.get("scheme").is_none(), "{j}");
    assert_eq!(j["scrollback"], 500);
    // forgetting a host while another copy added an override for another host
    let mut a = open(&d);
    a.set(&Layer::Host("old".into()), "font_size", json!(9))
        .unwrap();
    a.save().unwrap();
    let mut b = open(&d);
    let mut c = open(&d);
    b.forget(&Layer::Host("old".into()));
    c.set(&Layer::Host("new".into()), "font_size", json!(10))
        .unwrap();
    b.save().unwrap();
    c.save().unwrap();
    let v2 = read(&d, "settings.v2.json");
    assert!(
        v2["hosts"].get("old").is_none() && v2["hosts"]["new"]["font_size"] == 10,
        "{v2}"
    );
}

#[test]
fn reload_picks_up_the_other_copy_and_keeps_unsaved_changes() {
    let d = dir("reload");
    let mut a = open(&d);
    let mut b = open(&d);
    let heard: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let h = heard.clone();
    b.subscribe(move |k| h.lock().unwrap().push(k.to_vec()));
    a.set(&Layer::Global, "font_size", json!(22)).unwrap();
    a.set(&Layer::Host("h".into()), "scheme", json!("nord"))
        .unwrap();
    a.save().unwrap();
    b.set(&Layer::Global, "scrollback", json!(900)).unwrap(); // not saved yet
    heard.lock().unwrap().clear();
    let changed = b.reload();
    assert_eq!(changed, vec!["font_size".to_string(), "scheme".to_string()]);
    assert_eq!(*heard.lock().unwrap(), vec![changed]);
    assert_eq!(b.global("font_size"), Some(json!(22)));
    assert_eq!(
        b.global("scrollback"),
        Some(json!(900)),
        "the unsaved change is still there"
    );
    assert!(b.reload().is_empty(), "nothing new");
    b.save().unwrap();
    assert_eq!(read(&d, "settings.json")["scrollback"], 900);
}

#[test]
fn the_save_waits_for_the_lock_and_gives_up_after_the_timeout() {
    let d = dir("lock");
    let mut s = open(&d);
    s.set(&Layer::Global, "font_size", json!(17)).unwrap();
    let held = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(d.join("settings.lock"))
        .unwrap();
    held.lock().unwrap(); // "another copy is writing"
    s.set_lock_timeout(std::time::Duration::from_millis(300));
    let e = s.save().unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::TimedOut);
    assert!(
        !d.join("settings.json").exists(),
        "nothing was written without the lock"
    );
    // the change is not lost: it is saved once the lock is free
    s.set_lock_timeout(std::time::Duration::from_secs(10));
    let t = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        drop(held); // released
    });
    let start = std::time::Instant::now();
    s.save().unwrap();
    assert!(
        start.elapsed() >= std::time::Duration::from_millis(200),
        "it waited"
    );
    t.join().unwrap();
    assert_eq!(read(&d, "settings.json")["font_size"], 17);
}

#[test]
fn many_copies_saving_at_once_lose_nothing() {
    let d = dir("race");
    let handles: Vec<_> = (0..8)
        .map(|i| {
            let d = d.clone();
            std::thread::spawn(move || {
                let mut s = open(&d);
                for round in 0..5 {
                    s.set(
                        &Layer::Host(format!("h{i}")),
                        "font_size",
                        json!(10 + round),
                    )
                    .unwrap();
                    s.set(&Layer::Host(format!("h{i}")), "scrollback", json!(1000 + i))
                        .unwrap();
                    s.save().unwrap();
                }
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
    let v2 = read(&d, "settings.v2.json");
    for i in 0..8 {
        assert_eq!(
            v2["hosts"][format!("h{i}")]["font_size"],
            14,
            "host h{i}: {v2}"
        );
        assert_eq!(v2["hosts"][format!("h{i}")]["scrollback"], 1000 + i);
    }
    // no half-written or leftover temporary files
    let names: Vec<String> = std::fs::read_dir(&d)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(!names.iter().any(|n| n.ends_with(".tmp")), "{names:?}");
}

/// A damaged `settings.v2.json` is kept aside before it is written again; one that cannot be read is not written.
#[test]
fn a_damaged_or_unreadable_v2_file_is_not_silently_lost() {
    use super::{Layer, Registry, SettingsStore};
    let d = std::env::temp_dir().join(format!("d256reg-damaged-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let (legacy, v2) = (d.join("settings.json"), d.join("settings.v2.json"));
    let host = Layer::Host("h1".into());

    std::fs::write(&v2, "{ \"hosts\": { cut off").unwrap();
    let mut st = SettingsStore::open(Registry::standard(), &legacy, &v2);
    st.set(&host, "font_size", serde_json::json!(19)).unwrap();
    st.save().unwrap();
    assert_eq!(
        std::fs::read_to_string(d.join("settings.v2.json.bad")).unwrap(),
        "{ \"hosts\": { cut off"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let before = std::fs::read_to_string(&v2).unwrap();
        std::fs::set_permissions(&v2, std::fs::Permissions::from_mode(0o000)).unwrap();
        let mut st = SettingsStore::open(Registry::standard(), &legacy, &v2);
        st.set(
            &Layer::Host("h2".into()),
            "font_size",
            serde_json::json!(12),
        )
        .unwrap();
        let saved = st.save();
        std::fs::set_permissions(&v2, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(saved.is_err());
        assert_eq!(std::fs::read_to_string(&v2).unwrap(), before);
        // once it can be read again, the change that waited is written on top of what is there
        st.save().unwrap();
        let now = std::fs::read_to_string(&v2).unwrap();
        assert!(now.contains("h1") && now.contains("h2"), "{now}");
    }
    std::fs::remove_dir_all(d).unwrap();
}
