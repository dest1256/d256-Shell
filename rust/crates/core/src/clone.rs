//! Duplicating a terminal (part 5(e)): what is known about the shell of a terminal on the server, and how it turns into
//! the lines typed into the copy. Everything here is pure (no I/O): the `/proc` of the server is read in
//! `d256-ssh::context`, the dialog lives in the application.
//!
//! Ported 1:1 from the old version (`terminal/context.rs` and `ui/src/clone.ts`).

use std::collections::{BTreeMap, HashMap};

use crate::i18n::tf;

/// Variables worth carrying into a copy (virtual environments).
pub const ENV_KEYS: [&str; 5] = [
    "VIRTUAL_ENV",
    "VIRTUAL_ENV_PROMPT",
    "CONDA_DEFAULT_ENV",
    "CONDA_PREFIX",
    "PYENV_VERSION",
];

/// Interactive shells as `/proc/<pid>/stat` names them (used to find the innermost shell of a chain).
const PROC_SHELLS: [&str; 9] = ["sh", "ash", "bash", "dash", "zsh", "fish", "ksh", "tcsh", "csh"];

/// Shells whose command line is not "a program to repeat" (`busybox` is in this list only, as in the old version).
const PLAN_SHELLS: [&str; 10] = [
    "sh", "ash", "bash", "dash", "zsh", "fish", "ksh", "tcsh", "csh", "busybox",
];

/// Full-screen programs: their screen is a picture of one moment, useless (and ugly) as scrollback of a copy.
const FULLSCREEN: [&str; 23] = [
    "btop", "bpytop", "htop", "top", "atop", "glances", "nmon", "iotop", "iftop", "nvtop", "ncdu", "mc", "vim", "vi",
    "nvim", "nano", "less", "more", "man", "tmux", "screen", "watch", "emacs",
];

/// What to do on "Duplicate" (`clone_mode` in `settings.json`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloneMode {
    /// Show the commands first (default).
    Ask,
    /// Type them at once.
    Auto,
    /// Only the earlier output, no commands.
    View,
}

impl CloneMode {
    /// The value of the setting; anything unknown is `Ask` (as `Settings::validate` does).
    pub fn parse(s: &str) -> Self {
        match s {
            "auto" => Self::Auto,
            "view" => Self::View,
            _ => Self::Ask,
        }
    }

    /// The value written to `settings.json`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Auto => "auto",
            Self::View => "view",
        }
    }
}

/// Client port the server saw for this login (`SSH_CONNECTION="ip port ip port"` or `SSH_CLIENT="ip port port"`).
pub fn ssh_client_port(environ: &str) -> Option<u16> {
    for v in environ.split('\0') {
        let rest = v
            .strip_prefix("SSH_CONNECTION=")
            .or_else(|| v.strip_prefix("SSH_CLIENT="));
        if let Some(r) = rest {
            return r.split_whitespace().nth(1).and_then(|p| p.parse().ok());
        }
    }
    None
}

/// The interesting fields of `/proc/<pid>/stat`.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Stat {
    /// Command name (without the parentheses).
    pub comm: String,
    /// Parent process.
    pub ppid: i64,
    /// Process group.
    pub pgrp: i64,
    /// Session id.
    pub session: i64,
    /// Controlling terminal (0: none).
    pub tty_nr: i64,
    /// Foreground process group of that terminal.
    pub tpgid: i64,
}

/// `/proc/<pid>/stat`: the command name is in parentheses and may itself contain spaces and `)`.
pub fn parse_stat(text: &str) -> Option<Stat> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    let comm = text.get(open + 1..close)?.to_string();
    let f: Vec<&str> = text.get(close + 1..)?.split_whitespace().collect();
    // state ppid pgrp session tty_nr tpgid ...
    let n = |i: usize| f.get(i).and_then(|v| v.parse::<i64>().ok());
    Some(Stat {
        comm,
        ppid: n(1)?,
        pgrp: n(2)?,
        session: n(3)?,
        tty_nr: n(4)?,
        tpgid: n(5)?,
    })
}

/// Real user id from `/proc/<pid>/status`.
pub fn parse_uid(status: &str) -> Option<u32> {
    status
        .lines()
        .find_map(|l| l.strip_prefix("Uid:"))
        .and_then(|r| r.split_whitespace().next())
        .and_then(|v| v.parse().ok())
}

/// `/proc/<pid>/cmdline`: words separated by NUL.
pub fn split_nul(text: &str) -> Vec<String> {
    let mut v: Vec<String> = text.split('\0').map(str::to_owned).collect();
    while v.last().is_some_and(String::is_empty) {
        v.pop();
    }
    v
}

/// The virtual-environment variables of `/proc/<pid>/environ`.
pub fn env_subset(environ: &str) -> BTreeMap<String, String> {
    environ
        .split('\0')
        .filter_map(|e| e.split_once('='))
        .filter(|(k, v)| ENV_KEYS.contains(k) && !v.is_empty())
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn is_shell(comm: &str) -> bool {
    PROC_SHELLS.contains(&comm.trim_start_matches('-'))
}

/// Where the user really is: the chain of processes from the login shell down to the foreground program.
#[derive(Debug, PartialEq, Eq)]
pub struct Chain {
    /// The innermost interactive shell (the login shell itself when nothing is nested).
    pub inner: i64,
    /// The first process the login shell started on the way down (`su`, `sudo`, `bash` …), when nested.
    pub launcher: Option<i64>,
    /// The foreground program running in the innermost shell (None at its prompt).
    pub fg: Option<i64>,
}

/// Walk from the foreground process group leader `leader` up to the login shell `shell`.
pub fn analyze(stats: &HashMap<i64, Stat>, shell: i64, leader: i64) -> Chain {
    let mut path = vec![leader];
    let mut cur = leader;
    while cur != shell {
        match stats.get(&cur) {
            Some(s) if path.len() < 32 && s.ppid > 0 => {
                cur = s.ppid;
                path.push(cur);
            }
            _ => {
                // the foreground program is not a descendant of the shell (daemonised, sudo'd away ...)
                return Chain {
                    inner: shell,
                    launcher: None,
                    fg: (leader != shell).then_some(leader),
                };
            }
        }
    }
    path.reverse(); // shell, child, ..., leader
    let inner = path
        .iter()
        .skip(1)
        .rev()
        .find(|p| stats.get(p).is_some_and(|s| is_shell(&s.comm)))
        .copied()
        .unwrap_or(shell);
    let launcher = (inner != shell).then(|| path[1]);
    let fg = (leader != inner).then_some(leader);
    Chain { inner, launcher, fg }
}

/// A shell nested in the login shell (`su - user`, `sudo -i`, `bash` …).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nested {
    /// Command line that started it.
    pub launcher: Vec<String>,
    /// Name of the nested shell.
    pub shell: String,
}

/// What was found out about the shell of a terminal (the answer of the old `term_context`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TermContext {
    /// Whether the shell was found.
    pub found: bool,
    /// Why not (when `!found`).
    pub reason: Option<String>,
    /// Name of the login shell.
    pub shell: String,
    /// The login shell runs as root.
    pub root: bool,
    /// Working folder of the innermost shell.
    pub cwd: Option<String>,
    /// Command line of the foreground program (None at a prompt).
    pub fg: Option<Vec<String>>,
    /// Its name as `/proc` shows it.
    pub fg_comm: Option<String>,
    /// Virtual-environment variables.
    pub env: BTreeMap<String, String>,
    /// Nested shell, when the user went deeper.
    pub nested: Option<Nested>,
}

impl TermContext {
    /// "Not found" with a reason.
    pub fn not_found(reason: impl Into<String>) -> Self {
        Self {
            found: false,
            reason: Some(reason.into()),
            ..Self::default()
        }
    }
}

/// Quote one word for a POSIX shell (ash, bash, zsh).
pub fn shq(s: &str) -> String {
    let plain = !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&b));
    if plain {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

/// Lines to type into the copy, and what the user is told about them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClonePlan {
    /// Show the old output above the new shell (off when a full-screen program runs).
    pub prefill: bool,
    /// Lines typed into the new shell.
    pub lines: Vec<String>,
    /// Commands of an environment (venv) that stay "active" in the copy, for duplicating the copy again.
    pub env: Vec<String>,
    /// "folder …", "venv …" ... (already translated), shown as "Found on the server: …".
    pub summary: Vec<String>,
}

/// Turn what was found on the server (and what the user typed to activate a venv: `typed_env`) into shell lines.
pub fn build_plan(ctx: &TermContext, typed_env: &[String]) -> ClonePlan {
    let mut lines: Vec<String> = Vec::new();
    let mut summary: Vec<String> = Vec::new();
    let mut env: Vec<String> = Vec::new();
    let launcher = ctx
        .nested
        .as_ref()
        .map(|n| n.launcher.iter().map(|w| shq(w)).collect::<Vec<_>>().join(" "))
        .unwrap_or_default();
    if let Some(n) = ctx.nested.as_ref().filter(|_| !launcher.is_empty()) {
        summary.push(tf("login: {0}", &[&n.launcher.join(" ")]));
    }
    if let Some(cwd) = ctx.cwd.as_deref().filter(|c| !c.is_empty()) {
        lines.push(format!("cd {}", shq(cwd)));
        summary.push(tf("folder {0}", &[&cwd]));
    }
    let get = |k: &str| ctx.env.get(k).filter(|v| !v.is_empty());
    if let Some(v) = get("VIRTUAL_ENV") {
        env = vec![format!(". {}", shq(&format!("{v}/bin/activate")))];
        summary.push(tf("venv {0}", &[v]));
    } else if let Some(v) = get("CONDA_DEFAULT_ENV") {
        env = vec![format!("conda activate {}", shq(v))];
        summary.push(tf("conda {0}", &[v]));
    } else if !typed_env.is_empty() {
        env = typed_env.to_vec();
        summary.push(tf("the environment you activated in this terminal", &[]));
    }
    lines.extend(env.iter().cloned());
    let comm = ctx.fg_comm.as_deref().unwrap_or("").trim();
    let base = |s: &str| s.rsplit('/').next().unwrap_or("").to_string();
    if let Some(fg) = ctx.fg.as_ref().filter(|f| !f.is_empty())
        && !fg[0].starts_with('-')
        && !PLAN_SHELLS.contains(&comm)
        && !PLAN_SHELLS.contains(&base(&fg[0]).as_str())
    {
        lines.push(fg.iter().map(|w| shq(w)).collect::<Vec<_>>().join(" "));
        summary.push(tf("running: {0}", &[&fg.join(" ")]));
    }
    let prog = ctx
        .fg
        .as_ref()
        .and_then(|f| f.first())
        .map(|p| base(p))
        .unwrap_or_default();
    if !launcher.is_empty() {
        if ctx.root {
            lines.insert(0, launcher);
        } else {
            // su / sudo / ssh as an ordinary user ask for a password: nothing may be typed after the launcher
            summary.push(tf(
                "next (folder, environment, program) are typed manually after the password",
                &[],
            ));
            lines = vec![launcher];
        }
    }
    let full = |s: &str| !s.is_empty() && FULLSCREEN.contains(&s);
    ClonePlan {
        prefill: !full(&prog) && !full(comm),
        lines,
        env,
        summary,
    }
}

impl ClonePlan {
    /// The sentence of the dialog: what was found (`found`: the shell itself was found).
    pub fn found_text(&self, ctx: &TermContext) -> String {
        if ctx.found {
            if self.summary.is_empty() {
                tf(
                    "The shell was found: it is at the prompt in the home folder, nothing to repeat.",
                    &[],
                )
            } else {
                tf("Found on the server: {0}.", &[&self.summary.join(" · ")])
            }
        } else {
            tf(
                "Could not determine the state of the terminal: {0}",
                &[&ctx.reason.as_deref().unwrap_or("")],
            )
        }
    }
}

/// What the application does after the context is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloneAction {
    /// Open the copy at once with these lines (`auto` mode, or nothing to ask about).
    Open {
        /// Show the earlier output.
        prefill: bool,
        /// Lines to type.
        lines: Vec<String>,
    },
    /// Show the dialog (`ask` mode).
    Confirm,
}

/// `auto` and `view` go straight on; `ask` shows the dialog unless the shell was found and there is nothing to type.
pub fn decide(mode: CloneMode, ctx: &TermContext, plan: &ClonePlan) -> CloneAction {
    match mode {
        CloneMode::View => CloneAction::Open {
            prefill: true,
            lines: Vec::new(),
        },
        CloneMode::Auto => CloneAction::Open {
            prefill: plan.prefill,
            lines: plan.lines.clone(),
        },
        CloneMode::Ask if plan.lines.is_empty() && ctx.found => CloneAction::Open {
            prefill: plan.prefill,
            lines: Vec::new(),
        },
        CloneMode::Ask => CloneAction::Confirm,
    }
}

/// What the "Do not ask again" checkbox stores: the lines were kept → `auto`, none → `view`.
pub fn remembered_mode(lines: &[String]) -> CloneMode {
    if lines.is_empty() {
        CloneMode::View
    } else {
        CloneMode::Auto
    }
}

/// Lines of the dialog's text box → lines to type (trimmed, empty ones dropped).
pub fn parse_lines(text: &str) -> Vec<String> {
    text.split('\n')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// How long the application waits for the context (a busy server with hundreds of processes takes a moment).
pub const CONTEXT_TIMEOUT_SECS: u64 = 25;

/// Follows what the user types, line by line, only to notice virtualenv activation (an idle shell keeps no trace of it on
/// the server). Anything that makes the real line uncertain (Tab completion, arrows, paste) is ignored. Ported from
/// `track` / `noteEnvCommands` of the old `terminal.ts`.
#[derive(Debug, Default, Clone)]
pub struct EnvTracker {
    line: String,
    dirty: bool,
    commands: Vec<String>,
}

impl EnvTracker {
    /// The commands that activate the environment of this terminal (empty: none), for [`build_plan`].
    pub fn commands(&self) -> &[String] {
        &self.commands
    }

    /// Start with the environment of the terminal this one was copied from.
    pub fn with_commands(commands: Vec<String>) -> Self {
        Self {
            commands,
            ..Self::default()
        }
    }

    /// Bytes the user typed (one `send` of the keyboard).
    pub fn track(&mut self, input: &str) {
        if input.chars().count() > 1 && input.starts_with('\x1b') {
            self.dirty = true;
            return;
        }
        for ch in input.chars() {
            match ch {
                '\r' | '\n' => {
                    if !self.dirty {
                        let line = self.line.trim().to_string();
                        self.note(&line);
                    }
                    self.line.clear();
                    self.dirty = false;
                }
                '\x7f' | '\x08' => {
                    self.line.pop();
                }
                '\x15' | '\x03' | '\x04' => {
                    self.line.clear();
                    self.dirty = false;
                }
                c if c < ' ' => self.dirty = true,
                c => self.line.push(c),
            }
        }
    }

    /// `cd ~/App && source .venv/bin/activate` in one line is common: look at every command of the line. A `cd` just
    /// before the activation is kept with it, because the path of the activation script is usually relative to it.
    fn note(&mut self, line: &str) {
        let mut last_cd: Option<String> = None;
        for seg in line.replace("&&", ";").split(';').map(str::trim) {
            if seg == "cd" || seg.starts_with("cd ") || seg.starts_with("cd\t") {
                last_cd = Some(seg.to_string());
            } else if is_activate_script(seg) || is_conda(seg, "activate") {
                self.commands = match &last_cd {
                    Some(cd) if !seg.starts_with("conda") => vec![cd.clone(), seg.to_string()],
                    _ => vec![seg.to_string()],
                };
            } else if seg == "deactivate" || is_conda(seg, "deactivate") && seg.trim_end() == seg {
                self.commands.clear();
            }
        }
    }
}

/// `source <path with "activate">` or `. <path with "activate">`.
fn is_activate_script(seg: &str) -> bool {
    let rest = seg
        .strip_prefix("source")
        .or_else(|| seg.strip_prefix('.'))
        .filter(|r| r.starts_with(char::is_whitespace));
    rest.map(str::trim)
        .is_some_and(|r| !r.is_empty() && !r.contains(char::is_whitespace) && r.contains("activate"))
}

/// `conda|mamba|micromamba <word>` (`word` must end there).
fn is_conda(seg: &str, word: &str) -> bool {
    ["conda", "mamba", "micromamba"].iter().any(|n| {
        seg.strip_prefix(n)
            .filter(|r| r.starts_with(char::is_whitespace))
            .map(str::trim_start)
            .and_then(|r| r.strip_prefix(word))
            .is_some_and(|after| {
                if word == "activate" {
                    !after.starts_with(|c: char| c.is_alphanumeric() || c == '_')
                } else {
                    after.trim().is_empty()
                }
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(comm: &str, ppid: i64, pgrp: i64) -> Stat {
        Stat {
            comm: comm.into(),
            ppid,
            pgrp,
            session: 100,
            tty_nr: 1,
            tpgid: 0,
        }
    }

    fn words(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn found(cwd: &str) -> TermContext {
        TermContext {
            found: true,
            shell: "bash".into(),
            cwd: Some(cwd.into()),
            ..TermContext::default()
        }
    }

    #[test]
    fn client_port_from_ssh_variables() {
        assert_eq!(
            ssh_client_port("A=1\0SSH_CONNECTION=10.0.0.5 51234 10.0.0.1 22\0B=2\0"),
            Some(51234)
        );
        assert_eq!(ssh_client_port("SSH_CLIENT=10.0.0.5 4444 22\0"), Some(4444));
        assert_eq!(ssh_client_port("HOME=/root\0"), None);
        assert_eq!(ssh_client_port("SSH_CONNECTION=bad\0"), None);
    }

    #[test]
    fn stat_with_spaces_and_parentheses_in_the_name() {
        let s = parse_stat("1234 (my (weird) cmd) S 1 1234 1234 34816 1234 4194560 100 0").unwrap();
        assert_eq!(
            s,
            Stat {
                comm: "my (weird) cmd".into(),
                ppid: 1,
                pgrp: 1234,
                session: 1234,
                tty_nr: 34816,
                tpgid: 1234
            }
        );
        assert!(parse_stat("garbage").is_none());
        assert!(parse_stat("1 (x) S").is_none());
    }

    #[test]
    fn cmdline_environment_and_uid_helpers() {
        assert_eq!(split_nul("btop\0-p\0\0"), vec!["btop", "-p"]);
        assert!(split_nul("").is_empty());
        let e = env_subset("PATH=/bin\0VIRTUAL_ENV=/opt/venv\0CONDA_DEFAULT_ENV=\0HOME=/root\0");
        assert_eq!(e.len(), 1);
        assert_eq!(e["VIRTUAL_ENV"], "/opt/venv");
        assert_eq!(parse_uid("Name:\tbash\nUid:\t0\t0\t0\t0\nGid:\t0\t0\t0\t0\n"), Some(0));
        assert_eq!(parse_uid("Uid:\t1000\t1000\t1000\t1000"), Some(1000));
        assert_eq!(parse_uid("nothing"), None);
        assert!(is_shell("bash") && is_shell("-bash") && !is_shell("su") && !is_shell("python3"));
    }

    #[test]
    fn idle_prompt_and_plain_foreground_program() {
        let m: HashMap<i64, Stat> = [(100, st("bash", 1, 100)), (200, st("btop", 100, 200))].into();
        assert_eq!(
            analyze(&m, 100, 100),
            Chain {
                inner: 100,
                launcher: None,
                fg: None
            }
        );
        assert_eq!(
            analyze(&m, 100, 200),
            Chain {
                inner: 100,
                launcher: None,
                fg: Some(200)
            }
        );
    }

    #[test]
    fn su_to_another_user_is_a_nested_shell_with_its_launcher() {
        // root bash (100) -> su (200) -> comfyui bash (300) [foreground at its prompt]
        let m: HashMap<i64, Stat> = [
            (100, st("bash", 1, 100)),
            (200, st("su", 100, 200)),
            (300, st("bash", 200, 300)),
        ]
        .into();
        assert_eq!(
            analyze(&m, 100, 300),
            Chain {
                inner: 300,
                launcher: Some(200),
                fg: None
            }
        );
        // ... and a program started inside that shell
        let mut m2 = m.clone();
        m2.insert(400, st("python3", 300, 400));
        assert_eq!(
            analyze(&m2, 100, 400),
            Chain {
                inner: 300,
                launcher: Some(200),
                fg: Some(400)
            }
        );
        let mut m3 = m.clone();
        m3.insert(200, st("sudo", 100, 200));
        assert_eq!(analyze(&m3, 100, 300).launcher, Some(200));
    }

    #[test]
    fn a_program_outside_the_shell_tree_is_just_a_foreground_program() {
        let m: HashMap<i64, Stat> = [(100, st("bash", 1, 100)), (900, st("weird", 1, 900))].into();
        assert_eq!(
            analyze(&m, 100, 900),
            Chain {
                inner: 100,
                launcher: None,
                fg: Some(900)
            }
        );
    }

    #[test]
    fn quoting_is_posix() {
        assert_eq!(shq("/opt/venv/bin/activate"), "/opt/venv/bin/activate");
        assert_eq!(shq("my dir"), "'my dir'");
        assert_eq!(shq("it's"), "'it'\\''s'");
        assert_eq!(shq(""), "''");
        assert_eq!(shq("a;b"), "'a;b'");
        assert_eq!(shq("$HOME"), "'$HOME'");
    }

    #[test]
    fn plan_folder_only_and_prompt_at_home() {
        let p = build_plan(&found("/srv/my app"), &[]);
        assert_eq!(p.lines, vec!["cd '/srv/my app'"]);
        assert!(p.prefill && p.env.is_empty());
        let none = build_plan(
            &TermContext {
                found: true,
                ..TermContext::default()
            },
            &[],
        );
        assert!(none.lines.is_empty() && none.summary.is_empty());
    }

    #[test]
    fn plan_venv_conda_and_typed_environment() {
        let mut c = found("/w");
        c.env.insert("VIRTUAL_ENV".into(), "/opt/my venv".into());
        let p = build_plan(&c, &words(&["source x"]));
        assert_eq!(p.lines, vec!["cd /w", ". '/opt/my venv/bin/activate'"]);
        assert_eq!(p.env, vec![". '/opt/my venv/bin/activate'"]);
        let mut c = found("/w");
        c.env.insert("CONDA_DEFAULT_ENV".into(), "ml".into());
        assert_eq!(build_plan(&c, &[]).lines, vec!["cd /w", "conda activate ml"]);
        // what the user typed counts only when the server shows no environment
        let p = build_plan(&found("/w"), &words(&["workon x"]));
        assert_eq!(p.lines, vec!["cd /w", "workon x"]);
        assert_eq!(p.env, vec!["workon x"]);
    }

    #[test]
    fn plan_foreground_program_but_not_a_shell() {
        let mut c = found("/w");
        c.fg = Some(words(&["tail", "-f", "/var/log/my log"]));
        c.fg_comm = Some("tail".into());
        assert_eq!(build_plan(&c, &[]).lines, vec!["cd /w", "tail -f '/var/log/my log'"]);
        for fg in [["-bash"], ["/bin/bash"], ["busybox"]] {
            let mut c = found("/w");
            c.fg = Some(words(&fg));
            c.fg_comm = Some("x".into());
            assert_eq!(build_plan(&c, &[]).lines, vec!["cd /w"], "{fg:?}");
        }
        let mut c = found("/w");
        c.fg = Some(words(&["python3", "a.py"]));
        c.fg_comm = Some("bash".into());
        assert_eq!(build_plan(&c, &[]).lines, vec!["cd /w"], "comm is a shell");
    }

    #[test]
    fn full_screen_programs_do_not_prefill() {
        let mut c = found("/w");
        c.fg = Some(words(&["/usr/bin/btop"]));
        c.fg_comm = Some("btop".into());
        assert!(!build_plan(&c, &[]).prefill);
        c.fg = Some(words(&["python3", "x.py"]));
        c.fg_comm = Some("python3".into());
        assert!(build_plan(&c, &[]).prefill);
        c.fg = None;
        c.fg_comm = Some("vim".into());
        assert!(!build_plan(&c, &[]).prefill);
    }

    #[test]
    fn nested_shell_as_root_keeps_everything_after_the_launcher() {
        let mut c = found("/home/u");
        c.root = true;
        c.nested = Some(Nested {
            launcher: words(&["su", "-", "comfy ui"]),
            shell: "bash".into(),
        });
        let p = build_plan(&c, &[]);
        assert_eq!(p.lines, vec!["su - 'comfy ui'", "cd /home/u"]);
        assert!(p.summary[0].contains("su - comfy ui"));
    }

    #[test]
    fn nested_shell_as_an_ordinary_user_types_only_the_launcher() {
        let mut c = found("/home/u");
        c.nested = Some(Nested {
            launcher: words(&["sudo", "-i"]),
            shell: "bash".into(),
        });
        c.fg = Some(words(&["python3", "x.py"]));
        c.fg_comm = Some("python3".into());
        let p = build_plan(&c, &[]);
        assert_eq!(p.lines, vec!["sudo -i"]);
        assert_eq!(p.summary.len(), 4, "login, folder, running, 'typed manually'");
    }

    #[test]
    fn modes_decide_what_happens() {
        let c = found("/w");
        let p = build_plan(&c, &[]);
        assert_eq!(decide(CloneMode::Ask, &c, &p), CloneAction::Confirm);
        assert_eq!(
            decide(CloneMode::Auto, &c, &p),
            CloneAction::Open {
                prefill: true,
                lines: p.lines.clone()
            }
        );
        assert_eq!(
            decide(CloneMode::View, &c, &p),
            CloneAction::Open {
                prefill: true,
                lines: vec![]
            }
        );
        // nothing to repeat: no question even in ask mode
        let at_home = TermContext {
            found: true,
            ..TermContext::default()
        };
        let p0 = build_plan(&at_home, &[]);
        assert!(matches!(
            decide(CloneMode::Ask, &at_home, &p0),
            CloneAction::Open { .. }
        ));
        // shell not found: ask mode asks (so that the user sees why)
        let nf = TermContext::not_found("x");
        assert_eq!(decide(CloneMode::Ask, &nf, &build_plan(&nf, &[])), CloneAction::Confirm);
    }

    #[test]
    fn mode_values_and_remembering() {
        assert_eq!(CloneMode::parse("auto"), CloneMode::Auto);
        assert_eq!(CloneMode::parse("view"), CloneMode::View);
        assert_eq!(CloneMode::parse("junk"), CloneMode::Ask);
        assert_eq!(CloneMode::Auto.as_str(), "auto");
        assert_eq!(remembered_mode(&[]), CloneMode::View);
        assert_eq!(remembered_mode(&words(&["cd /"])), CloneMode::Auto);
        assert_eq!(parse_lines(" cd /a \n\n  ls\n"), vec!["cd /a", "ls"]);
    }

    #[test]
    fn found_text_variants() {
        let c = found("/w");
        let p = build_plan(&c, &[]);
        assert_eq!(p.found_text(&c), "Found on the server: folder /w.");
        let h = TermContext {
            found: true,
            ..TermContext::default()
        };
        assert!(build_plan(&h, &[]).found_text(&h).starts_with("The shell was found"));
        let nf = TermContext::not_found("no /proc");
        assert_eq!(
            build_plan(&nf, &[]).found_text(&nf),
            "Could not determine the state of the terminal: no /proc"
        );
    }

    fn typed(t: &mut EnvTracker, lines: &[&str]) {
        for l in lines {
            t.track(&format!("{l}\r"));
        }
    }

    #[test]
    fn the_typed_activation_is_remembered_with_the_cd_before_it() {
        let mut t = EnvTracker::default();
        typed(&mut t, &["ls", "cd ~/App && source .venv/bin/activate"]);
        assert_eq!(t.commands(), ["cd ~/App", "source .venv/bin/activate"]);
        typed(&mut t, &["deactivate"]);
        assert!(t.commands().is_empty());
        typed(&mut t, &["cd /x; . venv/bin/activate"]);
        assert_eq!(t.commands(), ["cd /x", ". venv/bin/activate"]);
        typed(&mut t, &["conda activate ml"]);
        assert_eq!(t.commands(), ["conda activate ml"], "conda has no relative path: no cd");
        typed(&mut t, &["mamba deactivate"]);
        assert!(t.commands().is_empty());
        typed(&mut t, &["micromamba activate base", "conda activate2 x"]);
        assert_eq!(t.commands(), ["micromamba activate base"], "activate2 is another word");
    }

    #[test]
    fn an_uncertain_line_is_not_trusted() {
        let mut t = EnvTracker::default();
        t.track("source venv/bin/activ");
        t.track("\t"); // Tab completion: the real line is not what was typed
        t.track("\r");
        assert!(t.commands().is_empty());
        t.track("source venv/bin/activate");
        t.track("\x1b[D"); // an arrow key
        t.track("\r");
        assert!(t.commands().is_empty());
        // Ctrl+C / Ctrl+U clear the line, Backspace edits it
        t.track("source venv/bin/activatex\x7f\r");
        assert_eq!(t.commands(), ["source venv/bin/activate"]);
        let mut t = EnvTracker::default();
        t.track("source a/activate\x03");
        t.track("\r");
        assert!(t.commands().is_empty());
        // `source script.sh` without "activate" and a copy's inherited environment
        typed(&mut t, &["source env.sh"]);
        assert!(t.commands().is_empty());
        assert_eq!(EnvTracker::with_commands(vec!["x".into()]).commands(), ["x"]);
    }
}
