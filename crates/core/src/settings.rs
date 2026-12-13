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
            scrollback: 10_000,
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
        self.monitor_col_target = self.monitor_col_target.chars().take(200).collect();
        self.app_theme = self.app_theme.chars().take(64).collect();
        if self.app_theme.is_empty() {
            self.app_theme = "dark".into();
        }
        self.saved_tabs.retain(serde_json::Value::is_object);
        self.saved_tabs.truncate(100);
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

    pub fn load(path: &Path) -> Settings {
        match fs::read(path) {
            Ok(b) => {
                let mut s = serde_json::from_slice::<Settings>(&b).unwrap_or_default();
                // files written before the interval was given in milliseconds keep their value (seconds -> ms)
                if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&b) {
                    if v.get("monitor_interval_ms").is_none() {
                        if let Some(sec) = v
                            .get("monitor_interval_sec")
                            .and_then(serde_json::Value::as_u64)
                        {
                            s.monitor_interval_ms = (sec as u32).saturating_mul(1000);
                        }
                    }
                }
                s.sanitized()
            }
            Err(_) => Settings::default(),
        }
    }

    /// Atomic save (tmp + rename).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = std::path::PathBuf::from(tmp);
        let json = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(&json)?;
            f.sync_all()?;
        }
        fs::rename(&tmp, path)
    }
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
