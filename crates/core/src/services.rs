//! Services and what starts with the system. Windows: [`crate::services_win`]. Linux: one script that reads what
//! systemd, or the `/etc/init.d` scripts (OpenWrt: procd), say; the same on a server and on this computer. Nothing is
//! changed without the user's word, no `sudo` is used and no password asked, and nothing is ever removed: what starts
//! by itself is only switched off and on again.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Service {
    pub name: String,
    pub desc: String,
    /// "running", "stopped", "failed"; empty: the system does not tell.
    pub state: &'static str,
    pub pid: Option<u32>,
    /// "auto", "manual", "disabled"; empty: not something to switch.
    pub startup: &'static str,
    /// Stopping it may cut the user off.
    pub critical: bool,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Startup {
    /// What the change is asked for by.
    pub id: String,
    pub name: String,
    /// Where it is written: "systemd", "init.d", "crontab", "user", "machine", "folder", "commonFolder".
    pub source: &'static str,
    pub command: String,
    pub enabled: bool,
    pub changeable: bool,
    pub critical: bool,
    /// Who made what is started, as the system says it; empty: it does not.
    pub publisher: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Services {
    /// "systemd", "initd", "windows"; empty: neither is here.
    pub system: &'static str,
    pub services: Vec<Service>,
    pub startup: Vec<Startup>,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Op {
    Start,
    Stop,
    Restart,
    /// Start with the system (Windows: automatically; Linux: enable).
    Auto,
    /// Windows only.
    Manual,
    /// Do not start with the system (Windows: "disabled"; Linux: disable).
    Disabled,
}

impl Op {
    pub fn word(self) -> &'static str {
        match self {
            Op::Start => "start",
            Op::Stop => "stop",
            Op::Restart => "restart",
            Op::Auto => "auto",
            Op::Manual => "manual",
            Op::Disabled => "disabled",
        }
    }

    pub fn parse(word: &str) -> Option<Op> {
        [
            Op::Start,
            Op::Stop,
            Op::Restart,
            Op::Auto,
            Op::Manual,
            Op::Disabled,
        ]
        .into_iter()
        .find(|o| o.word() == word)
    }
}

/// How a change went.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Done {
    /// "ok", "denied", "failed", "cancelled".
    pub code: &'static str,
    pub message: String,
}

impl Done {
    pub fn new(code: &'static str, message: impl Into<String>) -> Done {
        Done {
            code,
            message: message.into(),
        }
    }
}

/// The login, the network and the firewall of Linux: the way to the server itself.
const CRITICAL: [&str; 17] = [
    "ssh",
    "sshd",
    "dropbear",
    "network",
    "networking",
    "NetworkManager",
    "systemd-networkd",
    "systemd-resolved",
    "netifd",
    "wpa_supplicant",
    "dnsmasq",
    "firewall",
    "firewalld",
    "ufw",
    "nftables",
    "iptables",
    "netfilter-persistent",
];

pub fn critical(name: &str) -> bool {
    let name = name.strip_suffix(".service").unwrap_or(name);
    let name = name.split('@').next().unwrap_or(name);
    CRITICAL.contains(&name)
}

/// What may be put into a command: the letters unit and script names are made of.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && !name.starts_with(['-', '.'])
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_@:.-\\".contains(&b))
}

/// The script that lists. `root` is empty; a test puts a tree of its own in front of the paths.
pub fn list_script(root: &str) -> String {
    format!(
        "echo d256-svc; \
if [ -d {root}/run/systemd/system ] && command -v systemctl >/dev/null 2>&1; then echo @@S systemd; \
systemctl list-units --type=service --all --plain --no-legend --no-pager; echo @@F; \
systemctl list-unit-files --type=service --plain --no-legend --no-pager; echo @@P; \
systemctl show -p Id -p MainPID --no-pager \"*.service\"; \
elif [ -d {root}/etc/init.d ]; then echo @@S initd; \
for f in {root}/etc/init.d/*; do [ -f \"$f\" ] && [ -x \"$f\" ] && echo \"${{f##*/}}\"; done; echo @@F; \
ls {root}/etc/rc.d {root}/etc/rc[2-5].d 2>/dev/null; echo @@P; ubus call service list 2>/dev/null; fi; \
echo; echo @@C; crontab -l 2>/dev/null | grep \"^@reboot\"; true"
    )
}

/// The script that changes one service. `None`: not a name or not something this system does.
pub fn act_script(system: &str, root: &str, op: Op, name: &str) -> Option<String> {
    if !valid_name(name) {
        return None;
    }
    let word = match op {
        Op::Start | Op::Stop | Op::Restart => op.word(),
        Op::Auto => "enable",
        Op::Disabled => "disable",
        Op::Manual => return None,
    };
    let run = match system {
        "systemd" => format!("systemctl --no-ask-password {word} -- '{name}'"),
        "initd" => format!("'{root}/etc/init.d/{name}' {word}"),
        _ => return None,
    };
    Some(format!("echo d256-svc; {run} 2>&1; echo \"@@R $?\""))
}

pub fn parse_done(text: &str) -> Done {
    let Some((said, code)) = text.rsplit_once("@@R ") else {
        return Done::new("failed", "");
    };
    let said = said.trim_start_matches("d256-svc\n").trim();
    let message: String = said.chars().take(600).collect();
    if code.trim() == "0" {
        return Done::new("ok", message);
    }
    let low = said.to_lowercase();
    let denied = [
        "denied",
        "authentication required",
        "not permitted",
        "must be root",
    ]
    .iter()
    .any(|w| low.contains(w));
    Done::new(if denied { "denied" } else { "failed" }, message)
}

/// The parts of the script's answer, by the letter of their mark.
fn parts(text: &str) -> HashMap<char, Vec<&str>> {
    let mut out: HashMap<char, Vec<&str>> = HashMap::new();
    let mut at = ' ';
    for line in text.lines() {
        if let Some(mark) = line.strip_prefix("@@") {
            at = mark.chars().next().unwrap_or(' ');
            out.entry(at).or_default();
            if let Some(word) = mark.get(2..) {
                out.entry(at).or_default().push(word);
            }
        } else if let Some(part) = out.get_mut(&at) {
            part.push(line);
        }
    }
    out
}

fn startup_of(s: &Service, source: &'static str) -> Option<Startup> {
    (!s.startup.is_empty()).then(|| Startup {
        id: s.name.clone(),
        name: s.name.clone(),
        source,
        command: s.desc.clone(),
        enabled: s.startup == "auto",
        changeable: true,
        critical: s.critical,
        publisher: String::new(),
    })
}

fn systemd(parts: &HashMap<char, Vec<&str>>) -> Vec<Service> {
    let lines = |c| parts.get(&c).map(Vec::as_slice).unwrap_or_default();
    let mut all: BTreeMap<&str, Service> = BTreeMap::new();
    let new = |name: &str| Service {
        name: name.to_string(),
        state: "stopped",
        critical: critical(name),
        ..Default::default()
    };
    // "UNIT LOAD ACTIVE SUB DESCRIPTION…"
    for line in lines('S').iter().skip(1) {
        let mut f = line.split_whitespace();
        let (Some(name), Some(load), Some(active), Some(_)) =
            (f.next(), f.next(), f.next(), f.next())
        else {
            continue;
        };
        if !name.ends_with(".service") || load == "not-found" {
            continue;
        }
        let s = all.entry(name).or_insert_with(|| new(name));
        s.desc = f.collect::<Vec<_>>().join(" ");
        s.state = match active {
            "active" | "reloading" => "running",
            "failed" => "failed",
            _ => "stopped",
        };
    }
    // "UNIT STATE …": also what is not loaded now
    for line in lines('F') {
        let mut f = line.split_whitespace();
        let (Some(name), Some(state)) = (f.next(), f.next()) else {
            continue;
        };
        if !name.ends_with(".service") || name.ends_with("@.service") {
            continue;
        }
        let startup = match state {
            "enabled" | "enabled-runtime" => "auto",
            "disabled" => "disabled",
            _ => "",
        };
        all.entry(name).or_insert_with(|| new(name)).startup = startup;
    }
    let mut id = "";
    let mut pids: HashMap<&str, u32> = HashMap::new();
    let mut pid = 0;
    // blocks of "Key=value" with an empty line between them, the keys in any order
    for line in lines('P').iter().chain([&""]) {
        if let Some(v) = line.strip_prefix("Id=") {
            id = v;
        } else if let Some(v) = line.strip_prefix("MainPID=") {
            pid = v.parse().unwrap_or(0);
        } else if line.is_empty() {
            if pid > 0 {
                pids.insert(id, pid);
            }
            (id, pid) = ("", 0);
        }
    }
    all.into_iter()
        .map(|(name, mut s)| {
            s.pid = pids.get(name).copied();
            s
        })
        .collect()
}

fn initd(parts: &HashMap<char, Vec<&str>>) -> Vec<Service> {
    let lines = |c| parts.get(&c).map(Vec::as_slice).unwrap_or_default();
    // links that start at boot: S<two digits><name>
    let enabled: HashSet<&str> = lines('F')
        .iter()
        .flat_map(|l| l.split_whitespace())
        .filter_map(|w| {
            let rest = w.strip_prefix('S')?;
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            (digits > 0).then(|| &rest[digits..])
        })
        .collect();
    // what procd of OpenWrt knows: {"name": {"instances": {"…": {"running": true, "pid": 1}}}}
    let procd: serde_json::Value = serde_json::from_str(&lines('P').join("\n")).unwrap_or_default();
    lines('S')
        .iter()
        .skip(1)
        .filter(|n| valid_name(n) && !matches!(**n, "rc" | "rcS" | "boot" | "done" | "README"))
        .map(|&name| {
            let instances = procd[name]["instances"].as_object();
            let running = instances.and_then(|i| i.values().find(|v| v["running"] == true));
            Service {
                name: name.to_string(),
                desc: String::new(),
                // without instances procd says nothing: a firewall is "on" with no process
                state: match (instances, running) {
                    (Some(_), Some(_)) => "running",
                    (Some(_), None) => "stopped",
                    (None, _) => "",
                },
                pid: running.and_then(|v| v["pid"].as_u64()?.try_into().ok()),
                startup: if enabled.contains(name) {
                    "auto"
                } else {
                    "disabled"
                },
                critical: critical(name),
            }
        })
        .collect()
}

/// `None`: the script did not run.
pub fn parse_list(text: &str) -> Option<Services> {
    text.strip_prefix("d256-svc")?;
    // the first line of a part is the word after its mark: keep "@@S systemd" as its own line
    let parts = parts(text);
    let system = parts.get(&'S').and_then(|p| p.first()).copied();
    let (system, services, source) = match system {
        Some("systemd") => ("systemd", systemd(&parts), "systemd"),
        Some("initd") => ("initd", initd(&parts), "init.d"),
        _ => ("", Vec::new(), ""),
    };
    let mut startup: Vec<Startup> = services
        .iter()
        .filter_map(|s| startup_of(s, source))
        .collect();
    // lines of the user's crontab are only shown: the file is not rewritten
    let cron = parts.get(&'C').map(Vec::as_slice).unwrap_or_default();
    startup.extend(
        cron.iter()
            .filter_map(|l| l.strip_prefix("@reboot"))
            .enumerate()
            .map(|(i, command)| Startup {
                id: format!("cron:{i}"),
                name: command.trim().chars().take(200).collect(),
                source: "crontab",
                command: command.trim().to_string(),
                enabled: true,
                changeable: false,
                critical: false,
                publisher: String::new(),
            }),
    );
    Some(Services {
        system,
        services,
        startup,
    })
}

// ------------------------------------------------------------------ what Windows writes (read in services_win)

/// `%NAME%` replaced by what `var` says; an unknown name stays.
pub fn expand_vars(text: &str, var: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after
            .find('%')
            .and_then(|end| var(&after[..end]).map(|v| (v, end)))
        {
            Some((value, end)) => {
                out.push_str(&value);
                rest = &after[end + 1..];
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The program a Windows command line starts: quoted, or up to the first ".exe", or the first word.
pub fn command_program(command: &str) -> Option<&str> {
    let command = command.trim();
    let program = if let Some(quoted) = command.strip_prefix('"') {
        &quoted[..quoted.find('"')?]
    } else {
        let lower = command.to_ascii_lowercase();
        let exe = lower
            .match_indices(".exe")
            .map(|(at, m)| at + m.len())
            .find(|&end| {
                command[end..]
                    .chars()
                    .next()
                    .is_none_or(char::is_whitespace)
            });
        match exe {
            Some(end) => &command[..end],
            None => command.split_whitespace().next()?,
        }
    };
    (!program.is_empty()).then_some(program)
}

/// The value of an attribute inside one XML tag.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let at = tag
        .match_indices(name)
        .map(|(i, m)| (i, i + m.len()))
        .find(|&(i, end)| {
            tag[..i].ends_with(char::is_whitespace) && tag[end..].trim_start().starts_with('=')
        })?
        .1;
    let value = tag[at..].trim_start().strip_prefix('=')?.trim_start();
    let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    value[1..].split(quote).next()
}

/// The startup tasks a Store package declares in its manifest.
pub fn startup_tasks(manifest: &str) -> Vec<String> {
    manifest
        .split('<')
        .filter_map(|tag| {
            let name = tag.split(char::is_whitespace).next()?;
            (name == "StartupTask" || name.ends_with(":StartupTask"))
                .then(|| attribute(tag.split('>').next()?, "TaskId"))
                .flatten()
                .map(str::to_string)
        })
        .collect()
}

/// The publisher of a package, when the manifest names it in plain words (not as a reference to its resources).
pub fn package_publisher(manifest: &str) -> String {
    let name = manifest
        .split_once("<PublisherDisplayName>")
        .and_then(|(_, rest)| rest.split_once('<'))
        .map_or("", |(name, _)| name.trim());
    if name.starts_with("ms-resource:") {
        return String::new();
    }
    name.replace("&amp;", "&")
}

/// `Name_Version_Arch_Resource_Publisher` of an installed package → the `Name_Publisher` its data is kept under.
pub fn family_name(full: &str) -> Option<String> {
    let parts: Vec<&str> = full.split('_').collect();
    let [name, _, _, _, publisher] = parts[..] else {
        return None;
    };
    Some(format!("{name}_{publisher}"))
}

// ------------------------------------------------------------------ the desktop of Linux (XDG autostart)

/// The value of a key in the `[Desktop Entry]` group.
fn desktop_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let mut inside = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            inside = line == "[Desktop Entry]";
        } else if inside {
            if let Some((k, v)) = line.split_once('=') {
                if k.trim_end() == key {
                    return Some(v.trim_start());
                }
            }
        }
    }
    None
}

/// An autostart entry: its name, its command and whether it starts. `None`: not an application.
pub fn desktop_entry(text: &str) -> Option<(String, String, bool)> {
    if desktop_value(text, "Type").is_some_and(|t| t != "Application") {
        return None;
    }
    let command = desktop_value(text, "Exec")?;
    let name = desktop_value(text, "Name").unwrap_or(command);
    let off = desktop_value(text, "Hidden") == Some("true")
        || desktop_value(text, "X-GNOME-Autostart-enabled") == Some("false");
    Some((name.to_string(), command.to_string(), !off))
}

/// The same file switched on or off: the two keys that say it are written anew, the rest stays.
pub fn desktop_switched(text: &str, on: bool) -> String {
    let mut out = String::new();
    let mut inside = false;
    for line in text.lines() {
        if line.trim().starts_with('[') {
            inside = line.trim() == "[Desktop Entry]";
        } else if inside {
            let key = line.split('=').next().unwrap_or_default().trim();
            if key == "Hidden" || key == "X-GNOME-Autostart-enabled" {
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
        if line.trim() == "[Desktop Entry]" && !on {
            out.push_str("Hidden=true\n");
        }
    }
    out
}

#[cfg(target_os = "linux")]
pub mod autostart {
    use super::*;
    use std::path::{Path, PathBuf};

    const ID: &str = "desktop:";

    /// The folder of the user and those of the system, the way the XDG rules name them.
    pub fn folders() -> (Option<PathBuf>, Vec<PathBuf>) {
        let set = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let user = set("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| set("HOME").map(|h| Path::new(&h).join(".config")))
            .map(|p| p.join("autostart"));
        let system = set("XDG_CONFIG_DIRS")
            .unwrap_or_else(|| "/etc/xdg".into())
            .split(':')
            .filter(|p| p.starts_with('/'))
            .map(|p| Path::new(p).join("autostart"))
            .collect();
        (user, system)
    }

    fn files(dir: &Path) -> impl Iterator<Item = (String, String)> {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                if !name.ends_with(".desktop") {
                    return None;
                }
                Some((name, std::fs::read_to_string(e.path()).ok()?))
            })
    }

    /// A file of the user hides the one of the same name of the system.
    pub fn list(user: Option<&Path>, system: &[PathBuf]) -> Vec<Startup> {
        let mut all: BTreeMap<String, (&'static str, String)> = BTreeMap::new();
        for dir in system.iter().rev() {
            all.extend(files(dir).map(|(n, t)| (n, ("autostartAll", t))));
        }
        if let Some(dir) = user {
            for (name, text) in files(dir) {
                // an override made to switch a system entry off may hold nothing but "Hidden"
                let (source, text) = match all.remove(&name) {
                    Some((_, below)) if desktop_entry(&text).is_none() => (
                        "autostartAll",
                        desktop_switched(&below, desktop_value(&text, "Hidden") != Some("true")),
                    ),
                    _ => ("autostart", text),
                };
                all.insert(name, (source, text));
            }
        }
        all.into_iter()
            .filter_map(|(file, (source, text))| {
                let (name, command, enabled) = desktop_entry(&text)?;
                Some(Startup {
                    id: format!("{ID}{file}"),
                    name,
                    source,
                    command,
                    enabled,
                    changeable: user.is_some(),
                    critical: false,
                    publisher: String::new(),
                })
            })
            .collect()
    }

    /// `None`: not an entry of the desktop. Only a file in the folder of the user is written; for an entry of the
    /// system a copy is put there, as desktops do it.
    pub fn switch(id: &str, on: bool, user: Option<&Path>, system: &[PathBuf]) -> Option<Done> {
        let file = id.strip_prefix(ID)?;
        let failed = |m: String| Some(Done::new("failed", m));
        if !list(user, system).iter().any(|s| s.id == id) {
            return failed(String::new());
        }
        let Some(user) = user else {
            return failed(String::new());
        };
        let own = user.join(file);
        let text = std::fs::read_to_string(&own)
            .ok()
            .filter(|t| desktop_entry(t).is_some())
            .or_else(|| {
                system
                    .iter()
                    .find_map(|d| std::fs::read_to_string(d.join(file)).ok())
            });
        let Some(text) = text else {
            return failed(String::new());
        };
        let written = std::fs::create_dir_all(user)
            .and_then(|()| std::fs::write(&own, desktop_switched(&text, on)));
        match written {
            Ok(()) => Some(Done::new("ok", "")),
            Err(e) => failed(e.to_string()),
        }
    }
}

// ------------------------------------------------------------------ this computer (Linux)

#[cfg(not(windows))]
pub mod local {
    use super::*;

    fn run(script: &str) -> String {
        std::process::Command::new("sh")
            .args(["-c", script])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default()
    }

    pub fn list() -> Services {
        #[allow(unused_mut)]
        let mut all = parse_list(&run(&list_script(""))).unwrap_or_default();
        #[cfg(target_os = "linux")]
        {
            let (user, system) = autostart::folders();
            all.startup
                .extend(autostart::list(user.as_deref(), &system));
        }
        all
    }

    pub fn act(op: Op, name: &str) -> Done {
        match act_script(list().system, "", op, name) {
            Some(script) => parse_done(&run(&script)),
            None => Done::new("failed", ""),
        }
    }

    pub fn set_startup(id: &str, on: bool) -> Done {
        #[cfg(target_os = "linux")]
        {
            let (user, system) = autostart::folders();
            if let Some(done) = autostart::switch(id, on, user.as_deref(), &system) {
                return done;
            }
        }
        act(if on { Op::Auto } else { Op::Disabled }, id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_of_a_command_line() {
        for (command, program) in [
            (
                r#""C:\Program Files\A B\a.exe" --min"#,
                r"C:\Program Files\A B\a.exe",
            ),
            (
                r"C:\Program Files\A B\a.EXE /x",
                r"C:\Program Files\A B\a.EXE",
            ),
            (r"C:\x.exe.bak\y.exe", r"C:\x.exe.bak\y.exe"),
            ("script.cmd quiet", "script.cmd"),
        ] {
            assert_eq!(command_program(command), Some(program), "{command}");
        }
        assert_eq!(command_program("  "), None);
        let var = |n: &str| (n == "ROOT").then(|| r"C:\r".to_string());
        assert_eq!(expand_vars(r"%ROOT%\a 100% %NO%", var), r"C:\r\a 100% %NO%");
    }

    #[test]
    fn what_a_store_package_says_of_itself() {
        let manifest = r#"<Package><Properties><PublisherDisplayName>Foo &amp; Co</PublisherDisplayName></Properties>
<Extensions><desktop:Extension Category="windows.startupTask"><desktop:StartupTask Enabled="false" TaskId="FooStart" /></desktop:Extension>
<uap5:StartupTask TaskId='Two'/><Other TaskId="no"/></Extensions></Package>"#;
        assert_eq!(startup_tasks(manifest), ["FooStart", "Two"]);
        assert_eq!(package_publisher(manifest), "Foo & Co");
        assert_eq!(
            package_publisher("<PublisherDisplayName>ms-resource:pub</PublisherDisplayName>"),
            ""
        );
        assert_eq!(
            family_name("Foo.App_1.2.0.0_x64__8wekyb3d8bbwe").as_deref(),
            Some("Foo.App_8wekyb3d8bbwe")
        );
        assert_eq!(family_name("nothing"), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_autostart_of_a_desktop_is_listed_and_switched() {
        let root = std::env::temp_dir().join(format!("d256-autostart-{}", std::process::id()));
        let (user, system) = (root.join("user"), root.join("system"));
        std::fs::create_dir_all(&user).unwrap();
        std::fs::create_dir_all(&system).unwrap();
        let entry = |name: &str, extra: &str| {
            format!("[Desktop Entry]\nType=Application\nName={name}\nExec=/bin/{name}\n{extra}\n[Other]\nHidden=keep\n")
        };
        std::fs::write(user.join("mine.desktop"), entry("mine", "")).unwrap();
        std::fs::write(system.join("theirs.desktop"), entry("theirs", "")).unwrap();
        std::fs::write(system.join("note.txt"), "x").unwrap();
        let dirs = [system.clone()];
        let seen = || -> Vec<_> {
            autostart::list(Some(&user), &dirs)
                .into_iter()
                .map(|s| (s.name, s.source, s.enabled))
                .collect()
        };
        assert_eq!(
            seen(),
            [
                ("mine".into(), "autostart", true),
                ("theirs".into(), "autostartAll", true)
            ]
        );
        let flip = |id: &str, on| autostart::switch(id, on, Some(&user), &dirs).map(|d| d.code);
        assert_eq!(flip("desktop:theirs.desktop", false), Some("ok"));
        assert_eq!(flip("desktop:mine.desktop", false), Some("ok"));
        assert!(seen().iter().all(|(_, _, on)| !on));
        // the file of the system is not touched, and what is not ours in a file stays
        assert!(
            desktop_entry(&std::fs::read_to_string(system.join("theirs.desktop")).unwrap())
                .unwrap()
                .2
        );
        assert!(std::fs::read_to_string(user.join("mine.desktop"))
            .unwrap()
            .ends_with("[Other]\nHidden=keep\n"));
        assert_eq!(flip("desktop:theirs.desktop", true), Some("ok"));
        assert_eq!(flip("desktop:mine.desktop", true), Some("ok"));
        assert!(seen().iter().all(|(_, _, on)| *on));
        // the short override another program may have left
        std::fs::write(
            user.join("theirs.desktop"),
            "[Desktop Entry]\nHidden=true\n",
        )
        .unwrap();
        assert_eq!(seen()[1], ("theirs".into(), "autostartAll", false));
        assert_eq!(flip("desktop:../mine.desktop", false), Some("failed"));
        assert_eq!(flip("ssh.service", false), None);
        std::fs::remove_dir_all(root).unwrap();
    }

    const SYSTEMD: &str = "d256-svc\n@@S systemd\n\
  apparmor.service        loaded    active   exited  Load AppArmor profiles\n\
  ssh.service             loaded    active   running OpenBSD Secure Shell server\n\
  broken.service          loaded    failed   failed  Broken thing\n\
  gone.service            not-found inactive dead    gone.service\n\
@@F\nssh.service enabled enabled\ngetty@.service enabled enabled\napache2.service disabled enabled\n\
apparmor.service static -\n\
@@P\nMainPID=812\nId=ssh.service\n\nId=apparmor.service\nMainPID=0\n\n@@C\n@reboot /home/a/start.sh now\n";

    #[test]
    fn what_systemd_says() {
        let s = parse_list(SYSTEMD).unwrap();
        assert_eq!(s.system, "systemd");
        let list: Vec<_> = s
            .services
            .iter()
            .map(|x| (x.name.as_str(), x.state, x.startup, x.pid, x.critical))
            .collect();
        assert_eq!(
            list,
            [
                ("apache2.service", "stopped", "disabled", None, false),
                ("apparmor.service", "running", "", None, false),
                ("broken.service", "failed", "", None, false),
                ("ssh.service", "running", "auto", Some(812), true),
            ]
        );
        assert_eq!(s.services[3].desc, "OpenBSD Secure Shell server");
        let start: Vec<_> = s
            .startup
            .iter()
            .map(|x| (x.name.as_str(), x.source, x.enabled, x.changeable))
            .collect();
        assert_eq!(
            start,
            [
                ("apache2.service", "systemd", false, true),
                ("ssh.service", "systemd", true, true),
                ("/home/a/start.sh now", "crontab", true, false),
            ]
        );
    }

    #[test]
    fn what_openwrt_says() {
        let text = "d256-svc\n@@S initd\ndropbear\nfirewall\nsamba4\nuhttpd\nboot\n@@F\n/etc/rc.d:\n\
S19dropbear\nS19firewall\nK50uhttpd\n@@P\n{\"dropbear\":{\"instances\":{\"instance1\":{\"running\":true,\"pid\":1234}}},\n\
\"uhttpd\":{\"instances\":{\"instance1\":{\"running\":false}}},\"firewall\":{}}\n\n@@C\n";
        let s = parse_list(text).unwrap();
        assert_eq!(s.system, "initd");
        let list: Vec<_> = s
            .services
            .iter()
            .map(|x| (x.name.as_str(), x.state, x.startup, x.pid, x.critical))
            .collect();
        assert_eq!(
            list,
            [
                ("dropbear", "running", "auto", Some(1234), true),
                ("firewall", "", "auto", None, true),
                ("samba4", "", "disabled", None, false),
                ("uhttpd", "stopped", "disabled", None, false),
            ]
        );
        assert!(parse_list("sh: not found").is_none());
        assert_eq!(parse_list("d256-svc\n\n@@C\n").unwrap().system, "");
    }

    #[test]
    fn only_names_go_into_commands_and_refusals_are_told_apart() {
        assert_eq!(
            act_script("systemd", "", Op::Restart, "ssh@1.service").unwrap(),
            "echo d256-svc; systemctl --no-ask-password restart -- 'ssh@1.service' 2>&1; echo \"@@R $?\""
        );
        assert!(act_script("initd", "", Op::Disabled, "uhttpd")
            .unwrap()
            .contains("'/etc/init.d/uhttpd' disable"));
        for bad in ["", "a b", "a';id", "../x", "-h", "a/b", "$(x)"] {
            assert!(act_script("systemd", "", Op::Stop, bad).is_none(), "{bad}");
        }
        assert!(act_script("systemd", "", Op::Manual, "x").is_none());
        assert_eq!(parse_done("d256-svc\n@@R 0\n").code, "ok");
        let no =
            parse_done("d256-svc\nFailed to stop x: Interactive authentication required.\n@@R 1\n");
        assert_eq!(no.code, "denied");
        assert!(no.message.starts_with("Failed to stop"));
        assert_eq!(parse_done("d256-svc\nboom\n@@R 5\n").code, "failed");
        assert_eq!(parse_done("").code, "failed");
    }
}
