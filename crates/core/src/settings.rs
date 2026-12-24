//! Unencrypted user settings (`settings.json`). Unknown/missing fields fall back to defaults, so older
//! and newer files both load.
use crate::localshell::CustomProfile;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AutoPasswordMode {
    /// askpass when ssh >= 8.4, expect otherwise.
    Auto,
    Askpass,
    Expect,
    /// Never type or supply the password automatically.
    Off,
}

/// Interface languages the UI has catalogs for.
pub const LANGUAGES: [&str; 8] = ["en", "ru", "es", "de", "fr", "pt-BR", "zh-CN", "ja"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Explicit path to ssh.exe; empty = auto-detect.
    pub ssh_path: String,
    pub auto_password: AutoPasswordMode,
    pub font_family: String,
    pub font_size: u32,
    pub scheme: String,
    pub cursor_style: String,
    pub scrollback: u32,
    /// "menu" | "copy-paste"
    pub right_click: String,
    /// Mouse wheel in full-screen programs that track the mouse (btop, htop, mc): arrows or mouse.
    pub wheel_mode: String,
    pub paste_warn_lines: u32,
    pub paste_warn_bytes: u32,
    /// Simultaneous transfers (1..8).
    pub parallel_transfers: u32,
    /// Keep the modification time of transferred files.
    pub keep_mtime: bool,
    /// Largest drag-out (panel to Explorer) in megabytes.
    pub drag_out_limit_mb: u32,
    /// Largest file the editor opens, in megabytes.
    pub editor_limit_mb: u32,
    /// Lock the vault after this many idle minutes (0 = never).
    pub auto_lock_minutes: u32,
    /// Show the server load bar under the terminal.
    /// Duplicating a terminal: "ask" (show what will be typed into the copy first), "auto" (just do it), "view" (output only).
    pub clone_mode: String,
    pub monitor_enabled: bool,
    /// Milliseconds between load samples (100..60000).
    pub monitor_interval_ms: u32,
    /// Interface language: "auto" (follow the system) or a code from `LANGUAGES`.
    pub language: String,
    /// Profiles of local shells defined by the user.
    pub shell_profiles: Vec<CustomProfile>,
    /// Tab opened at start: "home" or a shell profile id.
    pub startup_profile: String,
    /// Script files added by link (the files stay where they are).
    pub script_links: Vec<String>,
    /// Names the user gave to scripts (script id -> shown name); the file keeps its own name.
    pub script_names: std::collections::BTreeMap<String, String>,
    /// Icons: "<kind>:<id>" -> built-in icon name or the file name of an imported icon.
    pub icons: std::collections::BTreeMap<String, String>,
    /// Where the tabs are shown: "top" or "left".
    pub tabs_position: String,
    /// Ask GitHub for a newer release at start (one HTTPS request made by the UI; never installs anything).
    pub check_updates: bool,
    /// Monitor column: the indicators shown for every target ("this" computer or "server:<id>"); empty = the default set.
    pub monitor_cols: std::collections::BTreeMap<String, Vec<String>>,
    /// Monitor column: which target it shows, "auto" = the one the tab is connected to, or a target key.
    pub monitor_col_target: String,
    /// The order the user gave the indicators of a target (its monitor column); empty = the default order. It knows
    /// more than is ticked and keeps the places of devices that are not there now.
    pub monitor_order: std::collections::BTreeMap<String, Vec<String>>,
    /// The same for the list on the left of the "Monitor" tab.
    pub monitor_side_order: std::collections::BTreeMap<String, Vec<String>>,
    /// Ask before a running tab is restarted (the programs in it are stopped).
    pub confirm_restart: bool,
    /// The SFTP manager tab: the status log, the folder trees and the function key bar are shown.
    pub sftp_log: bool,
    pub sftp_trees: bool,
    pub sftp_keys: bool,
    /// The program theme (an id of the UI); "dark" is the one of every earlier version.
    pub app_theme: String,
    /// Light by day, dark by night: follow the system instead of `app_theme`.
    pub app_theme_auto: bool,
    /// The program takes its colours from the terminal scheme.
    pub app_theme_match: bool,
    /// Open the tabs of the last run again at start (false: start with a clean slate).
    pub restore_tabs: bool,
    /// With the remembered tabs: start again the scripts that were running when the program was closed.
    pub restore_scripts: bool,
    /// The tabs to restore (written by the UI; opaque to the core, no secrets).
    pub saved_tabs: Vec<serde_json::Value>,
    /// Offer to pack folders and many files into one tar.gz before sending them to a server.
    pub compress_uploads: bool,
    /// The items of the bar under the terminal (`id`, `on`, `view`); empty = the default set and order.
    pub monitor_bar: Vec<serde_json::Value>,
    /// Windows only: where the figures of "This computer" come from: "auto" | "native" | "pdh".
    pub monitor_windows_source: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            ssh_path: String::new(),
            auto_password: AutoPasswordMode::Auto,
            font_family: "'Cascadia Mono', Consolas, 'Courier New', monospace".into(),
            font_size: 14,
            scheme: "campbell".into(),
            cursor_style: "bar".into(),
            scrollback: 5_000,
            right_click: "copy-paste".into(),
            wheel_mode: "arrows".into(),
            paste_warn_lines: 2,
            paste_warn_bytes: 5 * 1024,
            parallel_transfers: 2,
            keep_mtime: true,
            drag_out_limit_mb: 200,
            editor_limit_mb: 5,
            auto_lock_minutes: 0,
            clone_mode: "ask".into(),
            monitor_enabled: true,
            monitor_interval_ms: 2000,
            language: "auto".into(),
            shell_profiles: Vec::new(),
            startup_profile: "home".into(),
            script_links: Vec::new(),
            script_names: Default::default(),
            icons: Default::default(),
            tabs_position: "top".into(),
            check_updates: true,
            monitor_cols: Default::default(),
            monitor_col_target: "auto".into(),
            monitor_order: Default::default(),
            monitor_side_order: Default::default(),
            confirm_restart: true,
            sftp_log: true,
            sftp_trees: true,
            sftp_keys: true,
            app_theme: "dark".into(),
            app_theme_auto: false,
            app_theme_match: false,
            restore_tabs: false,
            restore_scripts: false,
            saved_tabs: Vec::new(),
            compress_uploads: true,
            monitor_bar: Vec::new(),
            monitor_windows_source: "auto".into(),
        }
    }
}

impl Settings {
    /// Clamp values to sane ranges (settings.json can be edited by hand).
    pub fn sanitized(mut self) -> Self {
        self.font_size = self.font_size.clamp(6, 48);
        self.parallel_transfers = self.parallel_transfers.clamp(1, 8);
        self.drag_out_limit_mb = self.drag_out_limit_mb.clamp(1, 4096);
        self.editor_limit_mb = self.editor_limit_mb.clamp(1, 100);
        self.auto_lock_minutes = self.auto_lock_minutes.min(1440);
        self.monitor_interval_ms = self.monitor_interval_ms.clamp(100, 60_000);
        if !["ask", "auto", "view"].contains(&self.clone_mode.as_str()) {
            self.clone_mode = "ask".into();
        }
        if !["top", "left"].contains(&self.tabs_position.as_str()) {
            self.tabs_position = "top".into();
        }
        self.shell_profiles
            .retain(|p| !p.id.is_empty() && !p.program.trim().is_empty());
        self.shell_profiles.truncate(100);
        self.script_names = std::mem::take(&mut self.script_names)
            .into_iter()
            .map(|(k, v)| (k, v.trim().chars().take(100).collect::<String>()))
            .filter(|(_, v)| !v.is_empty())
            .collect();
        self.monitor_cols
            .retain(|k, _| !k.is_empty() && k.len() <= 200);
        let keys: Vec<String> = self.monitor_cols.keys().skip(200).cloned().collect();
        for k in keys {
            self.monitor_cols.remove(&k);
        }
        for v in self.monitor_cols.values_mut() {
            v.retain(|x| !x.is_empty() && x.len() <= 100);
            v.truncate(60);
        }
        for map in [&mut self.monitor_order, &mut self.monitor_side_order] {
            map.retain(|k, _| !k.is_empty() && k.len() <= 200);
            let extra: Vec<String> = map.keys().skip(200).cloned().collect();
            for k in extra {
                map.remove(&k);
            }
            for v in map.values_mut() {
                v.retain(|x| !x.is_empty() && x.len() <= 300);
                v.truncate(500);
            }
        }
        self.monitor_col_target = self.monitor_col_target.chars().take(200).collect();
        self.app_theme = self.app_theme.chars().take(64).collect();
        if self.app_theme.is_empty() {
            self.app_theme = "dark".into();
        }
        self.saved_tabs.retain(serde_json::Value::is_object);
        self.saved_tabs.truncate(100);
        self.monitor_bar
            .retain(|x| x.get("id").and_then(serde_json::Value::as_str).is_some());
        self.monitor_bar.truncate(300);
        if !["auto", "native", "pdh"].contains(&self.monitor_windows_source.as_str()) {
            self.monitor_windows_source = "auto".into();
        }
        if self.monitor_col_target.is_empty() {
            self.monitor_col_target = "auto".into();
        }
        self.script_links.retain(|p| !p.trim().is_empty());
        self.script_links.dedup();
        if self.language != "auto" && !LANGUAGES.contains(&self.language.as_str()) {
            self.language = "auto".into();
        }
        self.scrollback = self.scrollback.clamp(100, 1_000_000);
        if !["bar", "block", "underline"].contains(&self.cursor_style.as_str()) {
            self.cursor_style = "bar".into();
        }
        if !["menu", "copy-paste"].contains(&self.right_click.as_str()) {
            self.right_click = "copy-paste".into();
        }
        if !["arrows", "mouse"].contains(&self.wheel_mode.as_str()) {
            self.wheel_mode = "arrows".into();
        }
        self
    }

    /// Read a settings file. A key with a value of the wrong type does not spoil the others: it gets its default.
    pub fn load(path: &Path) -> Settings {
        Self::load_report(path).0
    }

    /// Like [`Settings::load`], and says what was wrong (key names only: never the values, a settings file may hold paths).
    pub fn load_report(path: &Path) -> (Settings, Vec<String>) {
        Self::read_report(path).unwrap_or_else(|e| {
            (
                Settings::default(),
                vec![format!(
                    "settings.json could not be read ({e}): defaults are used"
                )],
            )
        })
    }

    /// Like [`Settings::load_report`], but a file that is there and cannot be read is an error, not an empty file.
    pub fn read_report(path: &Path) -> std::io::Result<(Settings, Vec<String>)> {
        match fs::read(path) {
            Ok(b) => Ok(Self::parse_lenient(&b)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Ok((Settings::default(), Vec::new()))
            }
            Err(e) => Err(e),
        }
    }

    /// The settings of a file's text, key by key.
    pub fn parse_lenient(bytes: &[u8]) -> (Settings, Vec<String>) {
        let mut problems = Vec::new();
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes); // a BOM from an editor
        let v = match serde_json::from_slice::<serde_json::Value>(bytes) {
            Ok(v) => v,
            Err(e) => {
                problems.push(format!(
                    "settings.json is not valid JSON ({e}): defaults are used"
                ));
                return (Settings::default(), problems);
            }
        };
        let serde_json::Value::Object(obj) = v else {
            problems.push("settings.json is not a JSON object: defaults are used".into());
            return (Settings::default(), problems);
        };
        let mut good = serde_json::Map::new();
        for (k, val) in &obj {
            // does this key alone make a valid file? (unknown keys always do: they are ignored)
            let mut probe = serde_json::Map::new();
            probe.insert(k.clone(), val.clone());
            match serde_json::from_value::<Settings>(serde_json::Value::Object(probe)) {
                Ok(_) => {
                    good.insert(k.clone(), val.clone());
                }
                Err(_) => problems.push(format!(
                    "settings.json: the value of \"{k}\" has a wrong type: the default is used"
                )),
            }
        }
        let mut s =
            serde_json::from_value::<Settings>(serde_json::Value::Object(good)).unwrap_or_default();
        // files written before the interval was given in milliseconds keep their value (seconds -> ms)
        if obj.get("monitor_interval_ms").is_none() {
            if let Some(sec) = obj
                .get("monitor_interval_sec")
                .and_then(serde_json::Value::as_u64)
            {
                s.monitor_interval_ms = u32::try_from(sec).unwrap_or(u32::MAX).saturating_mul(1000);
            }
        }
        (s.sanitized(), problems)
    }

    /// Atomic save (tmp + rename) of exactly these settings, without looking at what the file holds now.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let json = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        if let Ok(old) = fs::read(path) {
            keep_bad_copy(path, &old);
        }
        write_file_atomic(path, &json)
    }

    /// Save for several copies of the program: under the lock of the file, the keys this copy changed since `base` (what it
    /// read or wrote last) go into what the file holds now; the keys it did not touch keep the other copy's values, and keys
    /// this version does not know stay as they are. Returns what the file holds now, for this copy to go on with. A key both
    /// copies changed takes this save's value (the last save wins).
    pub fn save_merged(&self, path: &Path, base: &Settings) -> std::io::Result<Settings> {
        let _lock = crate::filelock::FileLock::acquire(path, crate::filelock::WAIT)?;
        let mine = to_map(self);
        let base = to_map(base);
        let (disk_typed, disk_raw) = match fs::read(path) {
            Ok(b) => {
                keep_bad_copy(path, &b);
                let (s, _) = Self::parse_lenient(&b);
                let raw = match serde_json::from_slice::<serde_json::Value>(&b) {
                    Ok(serde_json::Value::Object(o)) => o,
                    _ => serde_json::Map::new(),
                };
                (s, raw)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                (Settings::default(), serde_json::Map::new())
            }
            // there, but not readable now: writing would replace everything with defaults
            Err(e) => return Err(e),
        };
        let mut out = disk_raw;
        for (k, v) in to_map(&disk_typed) {
            out.insert(k, v);
        }
        for (k, v) in &mine {
            if base.get(k) != Some(v) {
                out.insert(k.clone(), v.clone());
            }
        }
        let merged = serde_json::Value::Object(out);
        let json = serde_json::to_vec_pretty(&merged).map_err(std::io::Error::other)?;
        write_file_atomic(path, &json)?;
        Ok(Self::parse_lenient(&json).0)
    }
}

fn to_map(s: &Settings) -> serde_json::Map<String, serde_json::Value> {
    match serde_json::to_value(s) {
        Ok(serde_json::Value::Object(o)) => o,
        _ => serde_json::Map::new(),
    }
}

/// A settings file that is not a JSON object is about to be overwritten: keep what it held as `<file>.bad`, so that
/// a hand-edit gone wrong is not lost for good.
fn keep_bad_copy(path: &Path, old: &[u8]) {
    let bytes = old.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(old);
    if old.is_empty()
        || matches!(
            serde_json::from_slice::<serde_json::Value>(bytes),
            Ok(serde_json::Value::Object(_))
        )
    {
        return;
    }
    let mut bad = path.as_os_str().to_owned();
    bad.push(".bad");
    let _ = fs::write(std::path::PathBuf::from(bad), old);
}

/// tmp + fsync + rename. The temporary name is unique to this process and thread: two writers never share it.
pub(crate) fn write_file_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(
        ".{}.{}.tmp",
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let tmp = std::path::PathBuf::from(tmp);
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("d256shell-set-{}-{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d.join("settings.json")
    }

    #[test]
    fn missing_file_gives_defaults() {
        assert_eq!(Settings::load(&tmp("missing")), Settings::default());
    }

    #[test]
    fn roundtrip_and_partial_files() {
        let p = tmp("rt");
        let s = Settings {
            font_size: 18,
            scheme: "onehalfdark".into(),
            ..Settings::default()
        };
        s.save(&p).unwrap();
        assert_eq!(Settings::load(&p), s);
        // unknown and missing fields are tolerated
        fs::write(&p, r#"{"font_size": 20, "future_option": true}"#).unwrap();
        let l = Settings::load(&p);
        assert_eq!(l.font_size, 20);
        assert_eq!(l.scheme, "campbell");
    }

    #[test]
    fn broken_json_and_absurd_values_are_sanitized() {
        let p = tmp("bad");
        fs::write(&p, "{not json").unwrap();
        assert_eq!(Settings::load(&p), Settings::default());
        fs::write(
            &p,
            r#"{"font_size": 9999, "scrollback": 1, "cursor_style": "x", "right_click": "y"}"#,
        )
        .unwrap();
        let l = Settings::load(&p);
        assert_eq!((l.font_size, l.scrollback), (48, 100));
        assert_eq!(
            (l.cursor_style.as_str(), l.right_click.as_str()),
            ("bar", "copy-paste")
        );
    }
}

#[cfg(test)]
mod interval_tests {
    use super::*;

    #[test]
    fn interval_is_in_milliseconds_clamped_and_old_seconds_are_migrated() {
        let mut s = Settings {
            monitor_interval_ms: 5,
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(s.monitor_interval_ms, 100, "never faster than 100 ms");
        s.monitor_interval_ms = 10_000_000;
        assert_eq!(s.sanitized().monitor_interval_ms, 60_000);
        let dir = std::env::temp_dir().join(format!("d256shell-set-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("settings.json");
        std::fs::write(&p, br#"{"monitor_interval_sec": 5}"#).unwrap();
        assert_eq!(Settings::load(&p).monitor_interval_ms, 5000);
        std::fs::write(
            &p,
            br#"{"monitor_interval_sec": 5, "monitor_interval_ms": 250}"#,
        )
        .unwrap();
        assert_eq!(
            Settings::load(&p).monitor_interval_ms,
            250,
            "the new field wins"
        );
        std::fs::write(&p, b"{}").unwrap();
        assert_eq!(Settings::load(&p).monitor_interval_ms, 2000);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod language_tests {
    use super::*;

    #[test]
    fn language_is_auto_by_default_and_unknown_codes_fall_back_to_auto() {
        assert_eq!(Settings::default().language, "auto");
        assert!(
            Settings::default().check_updates,
            "the update check is on by default (one request a day)"
        );
        for code in LANGUAGES {
            let s = Settings {
                language: code.to_string(),
                ..Settings::default()
            }
            .sanitized();
            assert_eq!(s.language, code);
        }
        let s = Settings {
            language: "klingon".into(),
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(s.language, "auto");
    }

    fn tempfile_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("d256-settings-{name}-{}.json", std::process::id()))
    }

    #[test]
    fn the_order_of_the_monitor_is_kept_per_target_and_limited() {
        let dir = tempfile_path("order");
        let mut s = Settings::default();
        assert!(s.monitor_order.is_empty() && s.monitor_side_order.is_empty());
        s.monitor_order
            .insert("local".into(), vec!["net".into(), "cpu".into()]);
        s.monitor_side_order
            .insert("server:1".into(), vec!["mem".into(), String::new()]);
        s.monitor_side_order
            .insert(String::new(), vec!["cpu".into()]);
        let s = s.sanitized();
        assert!(!s.monitor_side_order.contains_key(""));
        assert_eq!(s.monitor_side_order["server:1"], vec!["mem"]);
        s.save(&dir).unwrap();
        let back = Settings::load(&dir);
        assert_eq!(back.monitor_order["local"], vec!["net", "cpu"]);
        let _ = std::fs::remove_file(&dir);
    }

    #[test]
    fn monitor_column_choices_are_limited_and_default_to_auto() {
        let mut s = Settings::default();
        assert_eq!(s.monitor_col_target, "auto");
        s.monitor_col_target = String::new();
        s.monitor_cols.insert(String::new(), vec!["cpu".into()]);
        s.monitor_cols.insert(
            "local".into(),
            (0..100)
                .map(|i| format!("k{i}"))
                .chain([String::new()])
                .collect(),
        );
        let s = s.sanitized();
        assert_eq!(s.monitor_col_target, "auto");
        assert!(!s.monitor_cols.contains_key(""));
        assert_eq!(s.monitor_cols["local"].len(), 60);
    }
}

#[cfg(test)]
mod lenient_tests {
    use super::*;

    /// Odd files: a key with the wrong type gets its default, every other key is kept.
    #[test]
    fn odd_files_never_spoil_the_good_keys() {
        // (file, the key that falls back to its default)
        let cases: [(&str, &str); 12] = [
            (r#"{"font_size": "big", "scheme": "nord"}"#, "font_size"),
            (r#"{"scrollback": -5, "scheme": "nord"}"#, "scrollback"),
            (r#"{"keep_mtime": "yes", "scheme": "nord"}"#, "keep_mtime"),
            (
                r#"{"shell_profiles": {}, "scheme": "nord"}"#,
                "shell_profiles",
            ),
            (r#"{"script_names": [], "scheme": "nord"}"#, "script_names"),
            (r#"{"saved_tabs": "x", "scheme": "nord"}"#, "saved_tabs"),
            (
                r#"{"monitor_cols": {"a": "b"}, "scheme": "nord"}"#,
                "monitor_cols",
            ),
            (r#"{"app_theme": 5, "scheme": "nord"}"#, "app_theme"),
            (r#"{"language": null, "scheme": "nord"}"#, "language"),
            (
                r#"{"auto_password": "bogus", "scheme": "nord"}"#,
                "auto_password",
            ),
            (
                r#"{"parallel_transfers": 1e99, "scheme": "nord"}"#,
                "parallel_transfers",
            ),
            (r#"{"icons": ["a"], "scheme": "nord"}"#, "icons"),
        ];
        let d = serde_json::to_value(Settings::default()).unwrap();
        for (text, bad) in cases {
            let (s, problems) = Settings::parse_lenient(text.as_bytes());
            assert_eq!(s.scheme, "nord", "{text}");
            assert_eq!(problems.len(), 1, "{text}: {problems:?}");
            assert!(problems[0].contains(&format!("\"{bad}\"")), "{problems:?}");
            assert!(!problems[0].contains("nord"), "values are not logged");
            assert_eq!(serde_json::to_value(&s).unwrap()[bad], d[bad], "{text}");
        }
        // a file that is not an object, an empty file, a cut-off file: all defaults, and a line for the log
        for text in ["[1, 2]", "", "{\"font_size\": 20,", "\"text\"", "null"] {
            let (s, problems) = Settings::parse_lenient(text.as_bytes());
            assert_eq!(s, Settings::default(), "{text}");
            assert_eq!(problems.len(), 1, "{text}");
        }
        // a byte-order mark from an editor does not matter; unknown keys are not a problem; the last duplicate key wins
        let (s, problems) = Settings::parse_lenient(
            b"\xEF\xBB\xBF{\"font_size\": 20, \"future\": {\"a\": [1]}, \"font_size\": 22}",
        );
        assert_eq!(s.font_size, 22);
        assert!(problems.is_empty(), "{problems:?}");
        // a wrong value does not stop a later good one from the same file
        let (s, _) = Settings::parse_lenient(
            br#"{"font_size": "x", "restore_tabs": true, "scrollback": 4000}"#,
        );
        assert!(s.restore_tabs && s.scrollback == 4000);
    }

    /// The odd files of the old version's tests (the Rust rewrite's registry carried the same list): what is read from them
    /// is always a valid, clamped, stable set of settings.
    #[test]
    fn fifteen_odd_files_give_valid_clamped_settings() {
        use serde_json::json;
        let many: Vec<String> = (0..100).map(|i| format!("k{i}")).collect();
        let docs = [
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
            json!({"monitor_cols": {"local": many}, "paste_warn_lines": 10, "paste_warn_bytes": 100, "sftp_log": false, "icons": {"k": "v"}}),
        ];
        let mut all = Vec::new();
        for doc in &docs {
            let (s, _) = Settings::parse_lenient(doc.to_string().as_bytes());
            assert_eq!(s.clone().sanitized(), s, "already sanitized: {doc}");
            // writing it and reading it again changes nothing
            let again = Settings::parse_lenient(&serde_json::to_vec(&s).unwrap()).0;
            assert_eq!(again, s, "stable: {doc}");
            all.push(s);
        }
        let get = |i: usize| &all[i];
        assert_eq!(get(0), &Settings::default());
        assert_eq!((get(1).font_size, get(1).scrollback), (48, 100));
        assert_eq!(
            (
                get(1).cursor_style.as_str(),
                get(1).right_click.as_str(),
                get(1).wheel_mode.as_str()
            ),
            ("bar", "copy-paste", "arrows")
        );
        assert_eq!(
            (
                get(2).font_size,
                get(2).parallel_transfers,
                get(2).drag_out_limit_mb
            ),
            (6, 8, 1)
        );
        assert_eq!(
            (get(2).editor_limit_mb, get(2).auto_lock_minutes),
            (100, 1440)
        );
        assert_eq!(
            (get(3).monitor_interval_ms, get(4).monitor_interval_ms),
            (100, 60_000)
        );
        assert_eq!(get(5).monitor_interval_ms, 5000, "old seconds are migrated");
        assert_eq!(
            get(6).monitor_interval_ms,
            250,
            "milliseconds win over seconds"
        );
        assert_eq!(
            (
                get(7).clone_mode.as_str(),
                get(7).tabs_position.as_str(),
                get(7).language.as_str()
            ),
            ("ask", "top", "auto")
        );
        assert_eq!(
            (
                get(8).clone_mode.as_str(),
                get(8).tabs_position.as_str(),
                get(8).language.as_str(),
                get(8).app_theme.as_str()
            ),
            ("view", "left", "ru", "dark")
        );
        assert_eq!(get(9).monitor_col_target, "auto");
        assert_eq!(
            get(9).monitor_cols.get("local").unwrap(),
            &["a".to_string(), "b".to_string()]
        );
        assert!(!get(9).monitor_cols.contains_key(""));
        assert_eq!(get(10).script_names.len(), 2, "a blank name is dropped");
        assert_eq!(get(10).script_names["a"], "Name");
        assert_eq!(get(10).script_names["c"].chars().count(), 100);
        assert_eq!(get(11).shell_profiles.len(), 1);
        assert_eq!(get(12).saved_tabs.len(), 2, "only objects are tabs");
        assert_eq!((get(13).font_size, get(13).check_updates), (20, false));
        assert_eq!(get(14).monitor_cols["local"].len(), 60);
        assert_eq!(get(14).paste_warn_lines, 10);
    }

    /// A settings.json that is not valid JSON is kept as settings.json.bad when the next save overwrites it.
    #[test]
    fn a_broken_file_is_kept_as_bad_when_overwritten() {
        for merged in [false, true] {
            let d = tmp_dir(if merged { "keepbad-m" } else { "keepbad" });
            let p = d.join("settings.json");
            fs::write(&p, "{not json").unwrap();
            let (s, problems) = Settings::load_report(&p);
            assert_eq!((s.clone(), problems.len()), (Settings::default(), 1));
            let mut mine = s.clone();
            mine.font_size = 16;
            if merged {
                mine.save_merged(&p, &s).unwrap();
            } else {
                mine.save(&p).unwrap();
            }
            assert_eq!(
                fs::read_to_string(d.join("settings.json.bad")).unwrap(),
                "{not json"
            );
            assert_eq!(Settings::load(&p).font_size, 16);
            // a good file is never copied
            let _ = fs::remove_file(d.join("settings.json.bad"));
            mine.font_size = 17;
            mine.save_merged(&p, &mine.clone()).unwrap();
            assert!(!d.join("settings.json.bad").exists());
        }
    }

    /// A file that is there but cannot be read (another program holds it, the rights) is not an empty file: a save
    /// gives an error and changes nothing.
    #[cfg(unix)]
    #[test]
    fn an_unreadable_file_is_never_replaced_by_defaults() {
        use std::os::unix::fs::PermissionsExt;
        let p = tmp_dir("unreadable").join("settings.json");
        let text = r#"{"scheme": "nord", "font_size": 20}"#;
        fs::write(&p, text).unwrap();
        let (base, _) = Settings::load_report(&p);
        fs::set_permissions(&p, fs::Permissions::from_mode(0o000)).unwrap();
        let mine = Settings {
            scrollback: 4000,
            ..base.clone()
        };
        let saved = mine.save_merged(&p, &base);
        let (_, problems) = Settings::load_report(&p);
        fs::set_permissions(&p, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(saved.is_err(), "{saved:?}");
        assert_eq!(fs::read_to_string(&p).unwrap(), text);
        assert_eq!(problems.len(), 1, "and it is said in the log");
    }

    /// A save waits for the lock another copy holds and gives up after the timeout, writing nothing.
    #[test]
    fn the_lock_is_waited_for_and_given_up_after_the_timeout() {
        use std::time::{Duration, Instant};
        let d = tmp_dir("lock");
        let p = d.join("settings.json");
        let held = crate::filelock::FileLock::acquire(&p, Duration::from_secs(1)).unwrap();
        let e = crate::filelock::FileLock::acquire(&p, Duration::from_millis(300))
            .err()
            .unwrap();
        assert_eq!(e.kind(), std::io::ErrorKind::TimedOut);
        assert!(!p.exists(), "nothing was written without the lock");
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(held);
        });
        let start = Instant::now();
        let _again = crate::filelock::FileLock::acquire(&p, Duration::from_secs(5)).unwrap();
        assert!(start.elapsed() >= Duration::from_millis(200), "it waited");
        t.join().unwrap();
    }

    fn tmp_dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("d256shell-set-{}-{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_wrong_key_is_written_back_as_the_default_and_keys_of_a_newer_version_stay() {
        let p = tmp_dir("lenient-save").join("settings.json");
        fs::write(
            &p,
            r#"{"font_size": "big", "scheme": "nord", "future_key": 7}"#,
        )
        .unwrap();
        let (s, problems) = Settings::load_report(&p);
        assert_eq!((s.scheme.as_str(), problems.len()), ("nord", 1));
        let mine = Settings {
            scrollback: 4000,
            ..s.clone()
        };
        let merged = mine.save_merged(&p, &s).unwrap();
        assert_eq!(
            (merged.scrollback, merged.scheme.as_str(), merged.font_size),
            (4000, "nord", 14)
        );
        let raw: serde_json::Value = serde_json::from_slice(&fs::read(&p).unwrap()).unwrap();
        assert_eq!(raw["future_key"], 7, "a key of a newer version is kept");
        assert_eq!(raw["font_size"], 14);
    }

    /// Two copies of the program: what one changes and the other does not touch is not lost.
    #[test]
    fn two_copies_keep_each_others_keys_and_the_last_save_wins_on_the_same_key() {
        let p = tmp_dir("two").join("settings.json");
        Settings::default().save(&p).unwrap();
        let (a0, _) = Settings::load_report(&p);
        let (b0, _) = Settings::load_report(&p);
        let a1 = Settings {
            font_size: 20,
            ..a0.clone()
        }
        .save_merged(&p, &a0)
        .unwrap();
        // the second copy changes other keys; the font size it did not touch stays at the first copy's 20
        let b1 = Settings {
            scrollback: 5000,
            scheme: "nord".into(),
            ..b0.clone()
        }
        .save_merged(&p, &b0)
        .unwrap();
        assert_eq!(b1.font_size, 20);
        assert_eq!((b1.scrollback, b1.scheme.as_str()), (5000, "nord"));
        assert_eq!(Settings::load(&p), b1);
        // the same key changed by both: the later save wins
        let a2 = Settings {
            font_size: 30,
            ..a1.clone()
        }
        .save_merged(&p, &a1)
        .unwrap();
        let b2 = Settings {
            font_size: 31,
            ..b1.clone()
        }
        .save_merged(&p, &b1)
        .unwrap();
        assert_eq!((a2.font_size, b2.font_size), (30, 31));
        assert_eq!(Settings::load(&p).font_size, 31);
        assert_eq!(Settings::load(&p).scheme, "nord");
    }

    /// Eight threads, each its own copy with its own key: every one of 8 x 25 changes is in the end result.
    #[test]
    fn eight_threads_never_lose_a_key() {
        let p = tmp_dir("threads").join("settings.json");
        Settings::default().save(&p).unwrap();
        let mut handles = Vec::new();
        for i in 0..8u32 {
            let p = p.clone();
            handles.push(std::thread::spawn(move || {
                let (mut base, _) = Settings::load_report(&p);
                for round in 1..=25u32 {
                    let mut mine = base.clone();
                    match i {
                        0 => mine.font_size = 10 + round,
                        1 => mine.scrollback = 1000 + round,
                        2 => mine.parallel_transfers = 1 + round % 8,
                        3 => mine.drag_out_limit_mb = 100 + round,
                        4 => mine.editor_limit_mb = 1 + round,
                        5 => mine.auto_lock_minutes = round,
                        6 => mine.monitor_interval_ms = 1000 + round,
                        _ => mine.paste_warn_lines = 2 + round,
                    }
                    base = mine.save_merged(&p, &base).expect("save");
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        let names: Vec<String> = fs::read_dir(p.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(!names.iter().any(|n| n.ends_with(".tmp")), "{names:?}");
        let s = Settings::load(&p);
        assert_eq!(
            (
                s.font_size,
                s.scrollback,
                s.parallel_transfers,
                s.drag_out_limit_mb
            ),
            (35, 1025, 1 + 25 % 8, 125)
        );
        assert_eq!(
            (
                s.editor_limit_mb,
                s.auto_lock_minutes,
                s.monitor_interval_ms,
                s.paste_warn_lines
            ),
            (26, 25, 1025, 27)
        );
    }
}
