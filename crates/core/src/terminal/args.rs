//! Building the `ssh` argument vector. Every argument is a separate element (no string concatenation),
//! the security-relevant options come FIRST (OpenSSH keeps the first value of an option, so later
//! user-supplied duplicates cannot override them), and user extras are validated against an allowlist.
use std::path::Path;

#[derive(Debug, PartialEq, Eq)]
pub struct ArgsError(pub String);

impl std::fmt::Display for ArgsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for ArgsError {}

fn err<T>(m: impl Into<String>) -> Result<T, ArgsError> {
    Err(ArgsError(m.into()))
}

pub struct SshTarget<'a> {
    pub host: &'a str,
    pub port: u16,
    pub username: &'a str,
    /// Free-form extra ssh arguments from the server settings.
    pub extra: &'a str,
    /// Private key file for key login (`-i`); None = no key, password / keyboard-interactive only.
    pub identity: Option<&'a Path>,
}

/// Value of `-o UserKnownHostsFile=...`: forward slashes (safe on Windows too) and double quotes
/// when the path contains whitespace, because OpenSSH splits option values on whitespace.
fn known_hosts_value(p: &Path) -> Result<String, ArgsError> {
    let s = p.to_string_lossy().replace('\\', "/");
    if s.contains(['"', '\n', '\r', '\0']) {
        return err("The path to known_hosts contains invalid characters.");
    }
    Ok(if s.contains(char::is_whitespace) {
        format!("\"{s}\"")
    } else {
        s
    })
}

/// Split on whitespace, honouring single and double quotes (no escapes).
pub fn split_extra(s: &str) -> Result<Vec<String>, ArgsError> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut has = false;
    let mut quote: Option<char> = None;
    for c in s.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => cur.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                has = true;
            }
            (None, c) if c.is_whitespace() => {
                if has {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            (None, c) => {
                cur.push(c);
                has = true;
            }
        }
    }
    if quote.is_some() {
        return err("Unclosed quote in the extra ssh arguments.");
    }
    if has {
        out.push(cur);
    }
    Ok(out)
}

/// `-o` option names that would weaken host key verification or run local commands without being an
/// explicit proxy. Compared case-insensitively.
const FORBIDDEN_OPTIONS: [&str; 16] = [
    "stricthostkeychecking",
    "userknownhostsfile",
    "globalknownhostsfile",
    "updatehostkeys",
    "hostkeyalias",
    "verifyhostkeydns",
    "checkhostip",
    "knownhostscommand",
    "include",
    "localcommand",
    "permitlocalcommand",
    "remotecommand",
    "requesttty",
    "batchmode",
    "preferredauthentications",
    "pubkeyauthentication",
];

/// Flags without an argument that are safe for an interactive terminal session.
const FLAGS: [char; 13] = [
    '4', '6', 'A', 'a', 'C', 'g', 'K', 'k', 'q', 'v', 'X', 'x', 'Y',
];
/// Flags that take an argument.
const ARG_FLAGS: [char; 7] = ['L', 'R', 'D', 'J', 'i', 'c', 'm'];

fn check_option(spec: &str) -> Result<(), ArgsError> {
    let key = spec
        .split(|c: char| c == '=' || c.is_whitespace())
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if key.is_empty() {
        return err("Empty -o option.");
    }
    if FORBIDDEN_OPTIONS.contains(&key.as_str()) {
        return err(format!(
            "Option “{key}” is forbidden: it weakens the server key check or changes the behaviour of the terminal."
        ));
    }
    Ok(())
}

/// One hop of a `-J` / `ProxyJump` chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JumpSpec {
    pub user: Option<String>,
    pub host: String,
    pub port: u16,
}

fn parse_hop(s: &str) -> Result<JumpSpec, ArgsError> {
    let bad = || ArgsError(format!("Invalid jump host “{s}”."));
    let (user, rest) = match s.rfind('@') {
        Some(i) => (Some(s[..i].to_string()), &s[i + 1..]),
        None => (None, s),
    };
    if user.as_deref() == Some("") {
        return Err(bad());
    }
    let (host, port) = if let Some(r) = rest.strip_prefix('[') {
        let (h, after) = r.split_once(']').ok_or_else(bad)?;
        let port = match after.strip_prefix(':') {
            Some(p) => p.parse::<u16>().map_err(|_| bad())?,
            None if after.is_empty() => 22,
            None => return Err(bad()),
        };
        (h.to_string(), port)
    } else {
        match rest.rsplit_once(':') {
            Some((h, p)) if !h.contains(':') => {
                (h.to_string(), p.parse::<u16>().map_err(|_| bad())?)
            }
            _ => (rest.to_string(), 22),
        }
    };
    if host.is_empty()
        || port == 0
        || host.contains(|c: char| c.is_whitespace() || c == '/' || c == '\\' || c == '\0')
        || host.starts_with('-')
    {
        return Err(bad());
    }
    Ok(JumpSpec { user, host, port })
}

/// The jump hosts from `-J a,b` / `-o ProxyJump=a,b` in the extra arguments (the first one wins, like in OpenSSH;
/// `none` switches jumping off). Used by the built-in client (SFTP, monitor): the terminal passes the same
/// arguments to the system `ssh`.
pub fn jump_hops(extra: &str) -> Result<Vec<JumpSpec>, ArgsError> {
    let toks = split_extra(extra)?;
    let mut value: Option<String> = None;
    let mut i = 0;
    while i < toks.len() && value.is_none() {
        let t = &toks[i];
        let opt = if t == "-o" {
            i += 1;
            toks.get(i).cloned()
        } else {
            t.strip_prefix("-o").map(str::to_string)
        };
        if let Some(o) = opt {
            let (k, v) = o
                .split_once(|c: char| c == '=' || c.is_whitespace())
                .unwrap_or((&o, ""));
            if k.eq_ignore_ascii_case("proxyjump") {
                value = Some(v.trim().to_string());
            }
        } else if t == "-J" {
            i += 1;
            value = Some(toks.get(i).cloned().unwrap_or_default());
        } else if let Some(v) = t.strip_prefix("-J") {
            value = Some(v.to_string());
        }
        i += 1;
    }
    match value {
        None => Ok(Vec::new()),
        Some(v) if v.eq_ignore_ascii_case("none") => Ok(Vec::new()),
        Some(v) => v.split(',').map(|h| parse_hop(h.trim())).collect(),
    }
}

/// The options of the extra arguments as (flag, value); flags without a value have an empty one. `None`: not allowed.
fn options(extra: &str) -> Option<Vec<(String, String)>> {
    let mut argv = validate_extra(extra).ok()?.into_iter();
    let mut out = Vec::new();
    while let Some(flag) = argv.next() {
        let takes = flag == "-o" || ARG_FLAGS.iter().any(|c| flag == format!("-{c}"));
        let value = if takes { argv.next()? } else { String::new() };
        out.push((flag, value));
    }
    Some(out)
}

fn option_name(spec: &str) -> String {
    spec.split(|c: char| c == '=' || c.is_whitespace())
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// Do the arguments hold nothing but jump hosts (`-J`, `-o ProxyJump=`)? Those are all the built-in client takes from
/// them.
pub fn only_jump_args(extra: &str) -> bool {
    options(extra).is_some_and(|o| {
        o.iter()
            .all(|(f, v)| f == "-J" || (f == "-o" && option_name(v) == "proxyjump"))
    })
}

/// Do the arguments ask for port forwarding (`-L`, `-R`, `-D` or the options of the same)?
pub fn has_port_forwarding(extra: &str) -> bool {
    options(extra).is_some_and(|o| {
        o.iter().any(|(f, v)| {
            matches!(f.as_str(), "-L" | "-R" | "-D")
                || (f == "-o"
                    && matches!(
                        option_name(v).as_str(),
                        "localforward" | "remoteforward" | "dynamicforward"
                    ))
        })
    })
}

/// Validate user extras and return them as argv elements.
pub fn validate_extra(extra: &str) -> Result<Vec<String>, ArgsError> {
    let toks = split_extra(extra)?;
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        if t.contains(['\0', '\n', '\r']) {
            return err("Invalid characters in the extra ssh arguments.");
        }
        let Some(flag) = t.strip_prefix('-') else {
            return err(format!(
                "Invalid argument “{t}”: only ssh options are allowed (commands and addresses cannot be set)."
            ));
        };
        let mut chars = flag.chars();
        let Some(c) = chars.next() else {
            return err("A single “-” is not allowed.");
        };
        let rest: String = chars.collect();
        if c == 'o' {
            let spec = if rest.is_empty() {
                i += 1;
                match toks.get(i) {
                    Some(v) => v.clone(),
                    None => return err("An option must follow -o."),
                }
            } else {
                rest
            };
            check_option(&spec)?;
            out.push("-o".to_string());
            out.push(spec);
        } else if ARG_FLAGS.contains(&c) {
            let val = if rest.is_empty() {
                i += 1;
                match toks.get(i) {
                    Some(v) => v.clone(),
                    None => return err(format!("After -{c} a value is required.")),
                }
            } else {
                rest
            };
            out.push(format!("-{c}"));
            out.push(val);
        } else if FLAGS.contains(&c) && flag.chars().all(|x| x == c) {
            // -v, -vv, -vvv, -4 ... (repeated letters allowed, mixed bundles are not)
            out.push(t.clone());
        } else {
            return err(format!(
                "Option -{c} is not supported in extra arguments (the terminal allows -o, -L, -R, -D, -J, -i, -c, -m and -4 -6 -A -a -C -g -K -k -q -v -X -x -Y)."
            ));
        }
        i += 1;
    }
    Ok(out)
}

pub fn build_args(t: &SshTarget, known_hosts: &Path) -> Result<Vec<String>, ArgsError> {
    if t.host.is_empty() || t.host.starts_with('-') || t.host.contains(char::is_whitespace) {
        return err("Invalid server address.");
    }
    if t.username.is_empty()
        || t.username.starts_with('-')
        || t.username.contains(char::is_whitespace)
    {
        return err("Invalid user name.");
    }
    let extra = validate_extra(t.extra)?;
    let o = |s: String| ["-o".to_string(), s];
    let mut a: Vec<String> = vec!["-F".into(), "none".into()];
    for s in [
        format!("UserKnownHostsFile={}", known_hosts_value(known_hosts)?),
        "GlobalKnownHostsFile=none".into(),
        "StrictHostKeyChecking=yes".into(),
        "UpdateHostKeys=no".into(),
        "NumberOfPasswordPrompts=3".into(),
        "ServerAliveInterval=30".into(),
        "ServerAliveCountMax=4".into(),
    ] {
        a.extend(o(s));
    }
    match t.identity {
        // only the chosen key (never agent / default keys), then whatever else the server offers
        Some(k) => {
            for s in [
                "PubkeyAuthentication=yes".to_string(),
                "PreferredAuthentications=publickey,keyboard-interactive,password".into(),
                "IdentitiesOnly=yes".into(),
                "IdentityAgent=none".into(),
                "AddKeysToAgent=no".into(),
            ] {
                a.extend(o(s));
            }
            a.extend(["-i".to_string(), k.to_string_lossy().into_owned()]);
        }
        None => {
            for s in [
                "PreferredAuthentications=keyboard-interactive,password",
                "PubkeyAuthentication=no",
            ] {
                a.extend(o(s.to_string()));
            }
        }
    }
    a.extend(extra);
    a.extend([
        "-p".to_string(),
        t.port.to_string(),
        "-l".to_string(),
        t.username.to_string(),
        "-t".to_string(),
        "--".to_string(),
        t.host.to_string(),
    ]);
    Ok(a)
}

/// Set `-o Name=value` options of an argument list built by [`build_args`]: an option that is there gets the new
/// value, others are inserted in front (OpenSSH uses the FIRST value it sees).
pub fn set_options(args: &mut Vec<String>, opts: &[(&str, &str)]) {
    for (name, value) in opts {
        let prefix = format!("{}=", name.to_lowercase());
        let pos = args
            .windows(2)
            .position(|w| w[0] == "-o" && w[1].to_lowercase().starts_with(&prefix));
        match pos {
            Some(i) => args[i + 1] = format!("{name}={value}"),
            None => {
                args.insert(2.min(args.len()), "-o".into());
                args.insert(3.min(args.len()), format!("{name}={value}"));
            }
        }
    }
}

/// The same options for `ssh -s … host sftp`: the SFTP subsystem on stdin/stdout, no terminal.
pub fn build_sftp_args(t: &SshTarget, known_hosts: &Path) -> Result<Vec<String>, ArgsError> {
    let mut a = build_args(t, known_hosts)?;
    let n = a.len();
    // tail is `-t -- host`
    a[n - 3] = "-s".into();
    a.push("sftp".into());
    Ok(a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn target<'a>(extra: &'a str) -> SshTarget<'a> {
        SshTarget {
            host: "example.org",
            port: 2222,
            username: "deploy",
            extra,
            identity: None,
        }
    }

    fn args(extra: &str) -> Result<Vec<String>, ArgsError> {
        build_args(&target(extra), &PathBuf::from("/data/known_hosts"))
    }

    #[test]
    fn base_arguments_are_separate_elements_in_order() {
        let a = args("").unwrap();
        assert_eq!(&a[..2], ["-F", "none"]);
        let joined = a.join(" ");
        for must in [
            "-o UserKnownHostsFile=/data/known_hosts",
            "-o GlobalKnownHostsFile=none",
            "-o StrictHostKeyChecking=yes",
            "-o UpdateHostKeys=no",
            "-o PreferredAuthentications=keyboard-interactive,password",
            "-o PubkeyAuthentication=no",
            "-o NumberOfPasswordPrompts=3",
            "-o ServerAliveInterval=30",
            "-o ServerAliveCountMax=4",
        ] {
            assert!(joined.contains(must), "missing {must}");
        }
        assert_eq!(
            &a[a.len() - 7..],
            ["-p", "2222", "-l", "deploy", "-t", "--", "example.org"]
        );
    }

    #[test]
    fn known_hosts_path_with_spaces_and_windows_separators() {
        let p = PathBuf::from(r"C:\Test Folder\Shell port\data\known_hosts");
        let a = build_args(&target(""), &p).unwrap();
        let v = a
            .iter()
            .find(|s| s.starts_with("UserKnownHostsFile="))
            .unwrap();
        assert_eq!(
            v,
            "UserKnownHostsFile=\"C:/Test Folder/Shell port/data/known_hosts\""
        );
        // each element stays one element
        assert!(a.iter().all(|s| !s.is_empty()));
        // a path with a quote is refused instead of being mangled
        assert!(build_args(&target(""), &PathBuf::from("/a\"b/kh")).is_err());
    }

    #[test]
    fn key_login_uses_only_the_chosen_key_and_keeps_the_path_as_one_argument() {
        let key = PathBuf::from("/home/me/my keys/id ed25519");
        let mut t = target("");
        t.identity = Some(&key);
        let a = build_args(&t, &PathBuf::from("/data/known_hosts")).unwrap();
        let joined = a.join(" ");
        for must in [
            "-o PubkeyAuthentication=yes",
            "-o PreferredAuthentications=publickey,keyboard-interactive,password",
            "-o IdentitiesOnly=yes",
            "-o IdentityAgent=none",
        ] {
            assert!(joined.contains(must), "{must}: {joined}");
        }
        assert!(!joined.contains("PubkeyAuthentication=no"), "{joined}");
        let i = a.iter().position(|x| x == "-i").expect("-i");
        assert_eq!(a[i + 1], "/home/me/my keys/id ed25519"); // one element: spaces need no quoting
                                                             // without a key nothing about keys is offered
        let plain = args("").unwrap().join(" ");
        assert!(plain.contains("PubkeyAuthentication=no") && !plain.contains(" -i "));
    }

    #[test]
    fn builder_has_no_parameter_for_a_password() {
        // build_args() receives only host, port, user, extras and the known_hosts path: the password
        // reaches ssh exclusively through askpass or the PTY, never through argv.
        let a = args("").unwrap();
        assert!(a.iter().all(|s| !s.contains("testpass")));
        assert_eq!(a.iter().filter(|s| s.as_str() == "-o").count(), 9);
    }

    #[test]
    fn extras_come_after_security_options_and_before_destination() {
        let a = args("-o Compression=yes -L 8080:localhost:80 -vv").unwrap();
        let pos = |s: &str| a.iter().position(|x| x == s).unwrap();
        assert!(pos("StrictHostKeyChecking=yes") < pos("Compression=yes"));
        assert!(pos("-L") < pos("-p"));
        assert_eq!(a[pos("-L") + 1], "8080:localhost:80");
        assert!(a.contains(&"-vv".to_string()));
        // the destination is always last
        assert_eq!(a.last().unwrap(), "example.org");
    }

    #[test]
    fn option_forms_are_normalised() {
        let a = args("-oServerAliveInterval=5 -o 'TCPKeepAlive yes'").unwrap();
        assert!(a.windows(2).any(|w| w == ["-o", "ServerAliveInterval=5"]));
        assert!(a.windows(2).any(|w| w == ["-o", "TCPKeepAlive yes"]));
    }

    #[test]
    fn dangerous_extras_are_rejected() {
        for bad in [
            "-o StrictHostKeyChecking=no",
            "-oStrictHostKeyChecking=no",
            "-o stricthostkeychecking no",
            "-o 'UserKnownHostsFile /dev/null'",
            "-oUserKnownHostsFile=/dev/null",
            "-o GlobalKnownHostsFile=/x",
            "-o UpdateHostKeys=yes",
            "-o HostKeyAlias=other",
            "-o PermitLocalCommand=yes",
            "-o LocalCommand=calc",
            "-o RemoteCommand=ls",
            "-o RequestTTY=no",
            "-o BatchMode=yes",
            "-o PubkeyAuthentication=yes",
            "-o Include=/etc/ssh/x",
            "-F /tmp/config",
            "-N",
            "-T",
            "-W host:22",
            "-E /tmp/log",
            "-S /tmp/ctl",
            "-s sftp",
            "-t",
            "rm -rf /",
            "ls",
            "otherhost",
            "-",
            "-o",
            "-L",
            "-vA", // mixed bundles are not accepted
            "-o 'unterminated",
            "--",
        ] {
            assert!(args(bad).is_err(), "should be rejected: {bad:?}");
        }
    }

    #[test]
    fn explicit_proxy_options_are_allowed_when_the_user_asks_for_them() {
        let a = args("-J jump.example.org -o ProxyCommand='ssh -W %h:%p gw'").unwrap();
        assert!(a.contains(&"-J".to_string()));
        assert!(a.iter().any(|s| s.starts_with("ProxyCommand=")));
    }

    #[test]
    fn host_and_user_injection_is_rejected_here_too() {
        let mut t = target("");
        t.host = "-oProxyCommand=x";
        assert!(build_args(&t, Path::new("/k")).is_err());
        let mut t = target("");
        t.username = "-l";
        assert!(build_args(&t, Path::new("/k")).is_err());
        let mut t = target("");
        t.host = "a b";
        assert!(build_args(&t, Path::new("/k")).is_err());
    }

    #[test]
    fn split_handles_quotes() {
        assert_eq!(
            split_extra("a  'b c' \"d e\" f").unwrap(),
            ["a", "b c", "d e", "f"]
        );
        assert_eq!(split_extra("").unwrap(), Vec::<String>::new());
        assert_eq!(split_extra("''").unwrap(), [""]);
    }

    #[test]
    fn what_the_built_in_client_takes_from_the_arguments() {
        for only in [
            "",
            "-J gw",
            "-Jbob@gw:2222,gw2",
            "-o ProxyJump=gw",
            "-oProxyJump=gw",
            "-J a -o \"ProxyJump b\"",
        ] {
            assert!(only_jump_args(only), "{only}");
        }
        for more in [
            "-J gw -L 8080:localhost:80",
            "-J gw -R9000:localhost:9000",
            "-D 1080 -J gw",
            "-J gw -A",
            "-J gw -v",
            "-J gw -i key",
            "-J gw -o Compression=yes",
            "-oServerAliveInterval=5",
            "-J gw --", // not allowed at all: the system ssh path reports it
        ] {
            assert!(!only_jump_args(more), "{more}");
        }
        for fwd in [
            "-L 8080:localhost:80",
            "-R9000:localhost:9000",
            "-J gw -D 1080",
            "-o \"LocalForward=8080 localhost:80\"",
            "-o \"RemoteForward 9000 localhost:9000\"",
            "-oDynamicForward=1080",
        ] {
            assert!(has_port_forwarding(fwd), "{fwd}");
        }
        for none in ["", "-J gw", "-A -C", "-o Compression=yes"] {
            assert!(!has_port_forwarding(none), "{none}");
        }
    }

    #[test]
    fn jump_hops_are_parsed() {
        assert!(jump_hops("").unwrap().is_empty());
        assert!(jump_hops("-C -4").unwrap().is_empty());
        let h = jump_hops("-J bob@gw.example.org:2222,[::1]").unwrap();
        assert_eq!(
            h,
            vec![
                JumpSpec {
                    user: Some("bob".into()),
                    host: "gw.example.org".into(),
                    port: 2222
                },
                JumpSpec {
                    user: None,
                    host: "::1".into(),
                    port: 22
                },
            ]
        );
        assert_eq!(jump_hops("-Jgw").unwrap()[0].host, "gw");
        assert_eq!(jump_hops("-o ProxyJump=a:1").unwrap()[0].port, 1);
        assert_eq!(jump_hops("-oProxyJump=a").unwrap()[0].host, "a");
        assert!(jump_hops("-J none").unwrap().is_empty());
        assert_eq!(jump_hops("-J a -J b").unwrap().len(), 1);
        assert!(jump_hops("-J a@").is_err());
        assert!(jump_hops("-J @a").is_err());
        assert!(jump_hops("-J a:x").is_err());
        assert!(jump_hops("-J -oProxyCommand=x").is_err());
        assert!(jump_hops("-J ").is_err());
    }

    #[test]
    fn sftp_args_are_the_terminal_ones_with_the_subsystem_and_no_pty() {
        let t = target("-o Compression=yes");
        let a = build_sftp_args(&t, &PathBuf::from("/tmp/kh")).unwrap();
        let tail: Vec<&str> = a[a.len() - 4..].iter().map(String::as_str).collect();
        assert_eq!(tail, ["-s", "--", "example.org", "sftp"]);
        assert!(!a.contains(&"-t".to_string()));
        assert!(a.contains(&"StrictHostKeyChecking=yes".to_string()));
        assert!(a.contains(&"Compression=yes".to_string()));
    }
}
