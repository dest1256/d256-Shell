//! The table of the settings the old version had (40 keys of `settings.json`): same names, defaults and ranges.
//! Captions are the texts of the old settings dialog (so they are in all 8 catalogs); keys the old dialog does not
//! show are `visible: false`. Where a folder or a host may override a key is decided here (`scopes`); the new
//! customisation beyond the old version comes after the parity stages (Stage 12, version 2.1).

use super::{Apply, Def, Dv, Kind, Scopes, Section, Store, Widget};

const fn row(
    key: &'static str,
    kind: Kind,
    default: Dv,
    label: &'static str,
    section: Section,
) -> Def {
    Def {
        key,
        kind,
        default,
        label,
        hint: "",
        section,
        scopes: Scopes::GLOBAL,
        store: Store::Legacy,
        apply: Apply::Live,
        widget: Widget::Auto,
        visible: true,
        export: true,
        keywords: &[],
    }
}

const fn int(min: i64, max: i64) -> Kind {
    Kind::Int { min, max }
}

const fn text(max_len: usize) -> Kind {
    Kind::Str {
        max_len,
        nonempty: false,
    }
}

const fn word(max_len: usize) -> Kind {
    Kind::Str {
        max_len,
        nonempty: true,
    }
}

const LANGUAGES: &[&str] = &["auto", "en", "ru", "es", "de", "fr", "pt-BR", "zh-CN", "ja"];

/// All keys of `settings.json`.
pub static DEFS: &[Def] = &[
    // ---- General
    Def {
        keywords: &["locale", "translation"],
        ..row(
            "language",
            Kind::Enum(LANGUAGES),
            Dv::Str("auto"),
            "Language",
            Section::General,
        )
    },
    Def {
        keywords: &["vertical", "horizontal"],
        ..row(
            "tabs_position",
            Kind::Enum(&["top", "left"]),
            Dv::Str("top"),
            "Tabs",
            Section::General,
        )
    },
    Def {
        export: false,
        widget: Widget::ProfilePicker,
        ..row(
            "startup_profile",
            text(200),
            Dv::Str("home"),
            "Open at start",
            Section::General,
        )
    },
    Def {
        hint: "Remembered: SSH sessions and SFTP managers (the folder and the open files), notes and scripts. A server is connected to when you open its tab, not all at once. Local terminals are never started by themselves.",
        keywords: &["session", "reopen", "clean slate"],
        ..row(
            "restore_tabs",
            Kind::Bool,
            Dv::Bool(false),
            "Remember the tabs, like a browser",
            Section::General,
        )
    },
    Def {
        hint: "The scripts (.bat, .ps1, .sh …) that were running when the program was closed are started again at the next start, in the order of their tabs. A script that had finished is not started. Only your own scripts are run, never anything else.",
        ..row(
            "restore_scripts",
            Kind::Bool,
            Dv::Bool(false),
            "Start again the scripts that were running",
            Section::General,
        )
    },
    Def {
        ..row(
            "confirm_restart",
            Kind::Bool,
            Dv::Bool(true),
            "Ask before restarting a running tab",
            Section::General,
        )
    },
    Def {
        hint: "One request to GitHub (api.github.com) when the program starts; nothing about you is sent. Updates are never installed by themselves.",
        keywords: &["update", "version", "github"],
        ..row(
            "check_updates",
            Kind::Bool,
            Dv::Bool(true),
            "Check for updates at start",
            Section::General,
        )
    },
    // ---- Appearance
    Def {
        widget: Widget::ThemeCards,
        keywords: &["dark", "light", "colour", "color"],
        ..row(
            "app_theme",
            word(64),
            Dv::Str("dark"),
            "Program theme",
            Section::Appearance,
        )
    },
    Def {
        ..row(
            "app_theme_auto",
            Kind::Bool,
            Dv::Bool(false),
            "Follow the system (light by day, dark by night)",
            Section::Appearance,
        )
    },
    Def {
        hint: "The tabs, the panels and the accent follow the colours of the chosen scheme.",
        ..row(
            "app_theme_match",
            Kind::Bool,
            Dv::Bool(false),
            "Take the program theme from the terminal scheme",
            Section::Appearance,
        )
    },
    Def {
        scopes: Scopes::ALL,
        widget: Widget::SchemeCards,
        keywords: &["dark", "light", "nord", "solarized", "colour", "color"],
        ..row(
            "scheme",
            word(64),
            Dv::Str("campbell"),
            "Terminal colour scheme",
            Section::Appearance,
        )
    },
    // ---- Terminal
    Def {
        scopes: Scopes::ALL,
        keywords: &["caret"],
        ..row(
            "cursor_style",
            Kind::Enum(&["bar", "block", "underline"]),
            Dv::Str("bar"),
            "Cursor",
            Section::Terminal,
        )
    },
    Def {
        scopes: Scopes::ALL,
        ..row("font_size", int(6, 48), Dv::Int(14), "Font size", Section::Terminal)
    },
    Def {
        scopes: Scopes::ALL,
        apply: Apply::NewSessions,
        keywords: &["history", "buffer"],
        ..row(
            "scrollback",
            int(100, 1_000_000),
            Dv::Int(5_000),
            "Scrollback lines",
            Section::Terminal,
        )
    },
    Def {
        scopes: Scopes::ALL,
        keywords: &["typeface", "monospace"],
        ..row(
            "font_family",
            text(500),
            Dv::Str("'Cascadia Mono', Consolas, 'Courier New', monospace"),
            "Font",
            Section::Terminal,
        )
    },
    Def {
        scopes: Scopes::GLOBAL,
        keywords: &["mouse", "paste", "context menu"],
        ..row(
            "right_click",
            Kind::Enum(&["copy-paste", "menu"]),
            Dv::Str("copy-paste"),
            "Right mouse button",
            Section::Terminal,
        )
    },
    Def {
        scopes: Scopes::GLOBAL,
        keywords: &["mouse", "btop", "htop", "tmux", "scroll"],
        ..row(
            "wheel_mode",
            Kind::Enum(&["arrows", "mouse"]),
            Dv::Str("arrows"),
            "Wheel in full-screen programs",
            Section::Terminal,
        )
    },
    Def {
        scopes: Scopes::GLOBAL,
        keywords: &["clone", "copy", "tab"],
        ..row(
            "clone_mode",
            Kind::Enum(&["ask", "auto", "view"]),
            Dv::Str("ask"),
            "Duplicate terminal (Ctrl+Shift+D)",
            Section::Terminal,
        )
    },
    Def {
        scopes: Scopes::GLOBAL,
        visible: false,
        ..row(
            "paste_warn_lines",
            int(0, u32::MAX as i64),
            Dv::Int(2),
            "Warn before pasting more lines than",
            Section::Terminal,
        )
    },
    Def {
        scopes: Scopes::GLOBAL,
        visible: false,
        ..row(
            "paste_warn_bytes",
            int(0, u32::MAX as i64),
            Dv::Int(5 * 1024),
            "Warn before pasting more bytes than",
            Section::Terminal,
        )
    },
    // ---- Connection
    Def {
        apply: Apply::NewSessions,
        widget: Widget::Path,
        export: false,
        keywords: &["openssh", "ssh.exe", "client"],
        ..row(
            "ssh_path",
            text(4096),
            Dv::Str(""),
            "Path to ssh (ssh.exe on Windows)",
            Section::Connection,
        )
    },
    Def {
        scopes: Scopes::GLOBAL,
        apply: Apply::NewSessions,
        keywords: &["password", "askpass", "expect", "ssh"],
        ..row(
            "auto_password",
            Kind::Enum(&["auto", "askpass", "expect", "off"]),
            Dv::Str("auto"),
            "Fill in the password automatically",
            Section::Connection,
        )
    },
    // Which client runs the terminal. The typed `Settings` of 1.9.x has no such key (it would drop it), so it lives in
    // settings.v2.json.
    Def {
        scopes: Scopes::ALL,
        store: Store::V2,
        apply: Apply::NewSessions,
        keywords: &["ssh", "openssh", "russh", "built-in", "engine", "client"],
        hint: "Automatic: the system OpenSSH when it is found, otherwise the built-in client.",
        ..row(
            "terminal_engine",
            Kind::Enum(&["auto", "openssh", "builtin"]),
            Dv::Str("auto"),
            "Terminal engine",
            Section::Connection,
        )
    },
    // Which client carries SFTP of the file panel and the monitor (also in settings.v2.json).
    Def {
        scopes: Scopes::ALL,
        store: Store::V2,
        apply: Apply::NewSessions,
        keywords: &["sftp", "files", "openssh", "russh", "built-in", "engine", "client"],
        hint: if cfg!(unix) {
            "Automatic: the system OpenSSH 8.4 or newer when it is found, otherwise the built-in client. OpenSSH starts its own ssh process for the files."
        } else {
            "Automatic: the built-in client. System OpenSSH starts its own ssh process for the files."
        },
        ..row(
            "sftp_engine",
            Kind::Enum(&["auto", "openssh", "builtin"]),
            Dv::Str("auto"),
            "Files engine",
            Section::Connection,
        )
    },
    Def {
        scopes: Scopes::ALL,
        store: Store::V2,
        apply: Apply::NewSessions,
        keywords: &["monitor", "openssh", "russh", "built-in", "engine", "client"],
        hint: if cfg!(unix) {
            "Automatic: the system OpenSSH 8.4 or newer when it is found, otherwise the built-in client. OpenSSH keeps one long-lived ssh process for Task Manager; it never asks questions."
        } else {
            "Automatic: the built-in client. System OpenSSH keeps one long-lived ssh process for Task Manager; it never asks questions."
        },
        ..row(
            "monitor_engine",
            Kind::Enum(&["auto", "openssh", "builtin"]),
            Dv::Str("auto"),
            "Task Manager engine",
            Section::Connection,
        )
    },
    // Where the system ssh is used: one login for all of a session's processes, and arguments for all of them.
    Def {
        scopes: Scopes::GLOBAL,
        store: Store::V2,
        apply: Apply::NewSessions,
        // OpenSSH for Windows has no ControlMaster: the setting does nothing there
        visible: cfg!(unix),
        keywords: &["ssh", "openssh", "controlmaster", "multiplex", "login", "share"],
        hint: "Linux and macOS: the files and Task Manager of a session share one login of the system ssh (ControlMaster), so a password or a code is asked once. The terminal always logs in by itself.",
        ..row(
            "ssh_multiplex",
            Kind::Bool,
            Dv::Bool(true),
            "One login for the system ssh of a session",
            Section::Connection,
        )
    },
    Def {
        scopes: Scopes::GLOBAL,
        store: Store::V2,
        apply: Apply::NewSessions,
        export: false,
        keywords: &["ssh", "openssh", "arguments", "options", "-o"],
        hint: "Added to every ssh process of the program, in front of the arguments of the server (the same checks: -o, -J, -i, -L … are allowed; -F, -E, -S … are not).",
        ..row(
            "ssh_args",
            text(1000),
            Dv::Str(""),
            "Additional OpenSSH arguments (for all servers)",
            Section::Connection,
        )
    },
    // ---- Files and SFTP
    Def {
        ..row(
            "sftp_log",
            Kind::Bool,
            Dv::Bool(true),
            "Show the status log",
            Section::Files,
        )
    },
    Def {
        ..row(
            "sftp_trees",
            Kind::Bool,
            Dv::Bool(true),
            "Show the folder trees",
            Section::Files,
        )
    },
    Def {
        ..row(
            "sftp_keys",
            Kind::Bool,
            Dv::Bool(true),
            "Show the function key bar (F2 … F9)",
            Section::Files,
        )
    },
    Def {
        scopes: Scopes::GLOBAL,
        apply: Apply::NewSessions,
        ..row(
            "parallel_transfers",
            int(1, 8),
            Dv::Int(2),
            "Parallel transfers",
            Section::Files,
        )
    },
    Def {
        scopes: Scopes::ALL,
        keywords: &["drag", "explorer"],
        ..row(
            "drag_out_limit_mb",
            int(1, 4096),
            Dv::Int(200),
            "Drag-out limit, MB",
            Section::Files,
        )
    },
    Def {
        scopes: Scopes::GLOBAL,
        keywords: &["editor", "size"],
        ..row(
            "editor_limit_mb",
            int(1, 100),
            Dv::Int(5),
            "File size limit in the editor, MB",
            Section::Files,
        )
    },
    Def {
        scopes: Scopes::ALL,
        keywords: &["mtime", "timestamp", "date"],
        ..row(
            "keep_mtime",
            Kind::Bool,
            Dv::Bool(true),
            "Keep the modification time of files on transfer",
            Section::Files,
        )
    },
    Def {
        scopes: Scopes::ALL,
        keywords: &["tar", "gzip", "archive"],
        ..row(
            "compress_uploads",
            Kind::Bool,
            Dv::Bool(true),
            "Offer to compress folders and many files into one tar.gz before sending",
            Section::Files,
        )
    },
    // ---- Monitor
    Def {
        scopes: Scopes::GLOBAL,
        keywords: &["load", "cpu", "memory"],
        ..row(
            "monitor_enabled",
            Kind::Bool,
            Dv::Bool(true),
            "Show server load under the terminal (reads /proc over SFTP, no commands are run)",
            Section::Monitor,
        )
    },
    Def {
        scopes: Scopes::ALL,
        ..row(
            "monitor_interval_ms",
            int(100, 60_000),
            Dv::Int(2000),
            "Refresh interval, ms (from 100)",
            Section::Monitor,
        )
    },
    Def {
        export: false,
        visible: false,
        ..row(
            "monitor_col_target",
            word(200),
            Dv::Str("auto"),
            "Graph column: target",
            Section::Monitor,
        )
    },
    Def {
        export: false,
        visible: false,
        ..row(
            "monitor_cols",
            Kind::StrListMap {
                max_items: 200,
                max_list: 60,
                max_len: 100,
            },
            Dv::Empty,
            "Graph column: indicators",
            Section::Monitor,
        )
    },
    Def {
        export: false,
        visible: false,
        ..row(
            "monitor_order",
            Kind::StrListMap {
                max_items: 200,
                max_list: 500,
                max_len: 300,
            },
            Dv::Empty,
            "Graph column: order",
            Section::Monitor,
        )
    },
    Def {
        export: false,
        visible: false,
        ..row(
            "monitor_side_order",
            Kind::StrListMap {
                max_items: 200,
                max_list: 500,
                max_len: 300,
            },
            Dv::Empty,
            "Performance list: order",
            Section::Monitor,
        )
    },
    Def {
        export: false,
        visible: false,
        ..row(
            "monitor_bar",
            Kind::ObjList {
                max_items: 300,
                required: &["id"],
            },
            Dv::Empty,
            "Bottom bar",
            Section::Monitor,
        )
    },
    // shown by the settings form on Windows only
    Def {
        export: false,
        visible: false,
        ..row(
            "monitor_windows_source",
            Kind::Enum(&["auto", "native", "pdh"]),
            Dv::Str("auto"),
            "Windows data source",
            Section::Monitor,
        )
    },
    // ---- Security
    Def {
        scopes: Scopes::HOST,
        store: Store::V2,
        keywords: &["command", "exec", "ssh", "server", "sftp"],
        hint: "Off: the program runs no command on the server, neither by itself nor on a click. The terminal you open yourself is not affected.",
        ..row(
            "server_commands",
            Kind::Bool,
            Dv::Bool(true),
            "Allow running commands on servers",
            Section::Security,
        )
    },
    Def {
        keywords: &["vault", "lock", "idle"],
        ..row(
            "auto_lock_minutes",
            int(0, 1440),
            Dv::Int(0),
            "Auto-lock, minutes (0 = off)",
            Section::Security,
        )
    },
    // ---- data kept in settings.json (not shown on the screen)
    Def {
        export: false,
        visible: false,
        ..row(
            "shell_profiles",
            Kind::ObjList {
                max_items: 100,
                required: &["id", "program"],
            },
            Dv::Empty,
            "Shell profiles",
            Section::General,
        )
    },
    Def {
        visible: false,
        export: false,
        ..row(
            "script_links",
            Kind::StrList { max_items: 10_000 },
            Dv::Empty,
            "Script files",
            Section::General,
        )
    },
    Def {
        export: false,
        visible: false,
        ..row(
            "script_names",
            Kind::StrMap {
                max_items: 10_000,
                max_len: 100,
                drop_empty: true,
                trim: true,
            },
            Dv::Empty,
            "Script names",
            Section::General,
        )
    },
    Def {
        visible: false,
        export: false,
        ..row(
            "icons",
            Kind::StrMap {
                max_items: 10_000,
                max_len: 500,
                drop_empty: false,
                trim: false,
            },
            Dv::Empty,
            "Icons",
            Section::General,
        )
    },
    Def {
        visible: false,
        export: false,
        ..row(
            "saved_tabs",
            Kind::ObjList {
                max_items: 100,
                required: &[],
            },
            Dv::Empty,
            "Tabs of the last run",
            Section::General,
        )
    },
];
