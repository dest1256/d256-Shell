//! "Extra ssh arguments" of a host (Stage 5 g): one model for both connection engines.
//!
//! The string is split like a shell would split it (quotes and backslashes only: nothing is expanded and nothing is
//! executed), then parsed into [`SshArgs`]. What is not understood is an error with the option named, never silently
//! skipped. Options that could run local programs or change the trust policy (`ProxyCommand`, `LocalCommand`,
//! `UserKnownHostsFile`, `StrictHostKeyChecking` ...) are refused for both engines: the application owns the host key
//! policy (one `known_hosts`) and a host entry must not be able to start programs on this computer.

use std::fmt;

/// Why the arguments were not accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgError {
    /// Quotes are not closed.
    Quote,
    /// An option that needs a value has none.
    Missing(String),
    /// A value that cannot be used.
    Invalid(String, String),
    /// Refused on purpose (runs programs / changes the trust policy).
    Forbidden(String),
    /// Not known to this application.
    Unsupported(String),
}

impl fmt::Display for ArgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Quote => write!(f, "Extra ssh arguments: a quote is not closed."),
            Self::Missing(o) => write!(f, "Extra ssh arguments: {o} needs a value."),
            Self::Invalid(o, v) => write!(f, "Extra ssh arguments: {o}: cannot use \"{v}\"."),
            Self::Forbidden(o) => write!(
                f,
                "Extra ssh arguments: {o} is not allowed (it can run programs or change the host key policy)."
            ),
            Self::Unsupported(o) => write!(f, "Extra ssh arguments: {o} is not supported."),
        }
    }
}

impl std::error::Error for ArgError {}

/// A jump host of `-J` / `ProxyJump`: `[user@]host[:port]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JumpSpec {
    /// Login on the jump host (`None` = the login of the target).
    pub user: Option<String>,
    /// Host name or address.
    pub host: String,
    /// Port.
    pub port: u16,
}

impl fmt::Display for JumpSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(u) = &self.user {
            write!(f, "{u}@")?;
        }
        write!(f, "{}", host_text(&self.host))?;
        if self.port != 22 {
            write!(f, ":{}", self.port)?;
        }
        Ok(())
    }
}

/// `-L` / `-R`: `[bind:]port:host:hostport`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForwardSpec {
    /// Address to listen on (`None` = the default: localhost).
    pub bind: Option<String>,
    /// Port to listen on (`-R`: on the server; 0 = the server chooses).
    pub port: u16,
    /// Where connections are sent.
    pub dest_host: String,
    /// See `dest_host`.
    pub dest_port: u16,
}

impl fmt::Display for ForwardSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(b) = &self.bind {
            write!(f, "{}:", host_text(b))?;
        }
        write!(f, "{}:{}:{}", self.port, host_text(&self.dest_host), self.dest_port)
    }
}

/// `-D`: `[bind:]port`, a SOCKS proxy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DynamicSpec {
    /// Address to listen on (`None` = localhost).
    pub bind: Option<String>,
    /// Port to listen on.
    pub port: u16,
}

impl fmt::Display for DynamicSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(b) = &self.bind {
            write!(f, "{}:", host_text(b))?;
        }
        write!(f, "{}", self.port)
    }
}

/// IPv6 literals go into brackets in ssh syntax.
fn host_text(h: &str) -> String {
    if h.contains(':') && !h.starts_with('[') {
        format!("[{h}]")
    } else {
        h.to_owned()
    }
}

/// The parsed arguments.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SshArgs {
    /// `-p` (overrides the port of the host entry).
    pub port: Option<u16>,
    /// `-i` files (private keys), in order.
    pub identity: Vec<String>,
    /// `-J` chain, first hop first.
    pub jumps: Vec<JumpSpec>,
    /// `-L`.
    pub local: Vec<ForwardSpec>,
    /// `-R`.
    pub remote: Vec<ForwardSpec>,
    /// `-D`.
    pub dynamic: Vec<DynamicSpec>,
    /// `-o` options that are passed on as they are (normalised name, value), in order.
    pub options: Vec<(String, String)>,
    /// `-N`: no remote command (only forwards).
    pub no_command: bool,
    /// `-C`.
    pub compression: bool,
    /// `-4` / `-6`.
    pub family: Option<u8>,
    /// `-A` (agent forwarding).
    pub agent: bool,
}

/// `-o` options that both engines understand (name in canonical case).
const PORTABLE: &[&str] = &[
    "ServerAliveInterval",
    "ServerAliveCountMax",
    "ConnectTimeout",
    "ExitOnForwardFailure",
    "TCPKeepAlive",
    "IdentitiesOnly",
    "ConnectionAttempts",
];
/// `-o` options only OpenSSH honours.
const OPENSSH_ONLY: &[&str] = &[
    "Ciphers",
    "MACs",
    "KexAlgorithms",
    "HostKeyAlgorithms",
    "PubkeyAcceptedAlgorithms",
    "PreferredAuthentications",
    "Compression",
    "ForwardAgent",
    "AddressFamily",
    "RekeyLimit",
];
/// Options that are mapped to the fields above.
const MAPPED: &[&str] = &[
    "ProxyJump",
    "Port",
    "IdentityFile",
    "LocalForward",
    "RemoteForward",
    "DynamicForward",
];
/// Refused for both engines.
const FORBIDDEN: &[&str] = &[
    "ProxyCommand",
    "LocalCommand",
    "PermitLocalCommand",
    "KnownHostsCommand",
    "Include",
    "Match",
    "SecurityKeyProvider",
    "PKCS11Provider",
    "UserKnownHostsFile",
    "GlobalKnownHostsFile",
    "StrictHostKeyChecking",
    "UpdateHostKeys",
    "VerifyHostKeyDNS",
    "CheckHostIP",
    "HostKeyAlias",
    "ControlMaster",
    "ControlPath",
    "ControlPersist",
    "User",
    "Hostname",
    "RemoteCommand",
    "SendEnv",
    "SetEnv",
    "BatchMode",
    "NumberOfPasswordPrompts",
    "LogLevel",
    "PasswordAuthentication",
    "KbdInteractiveAuthentication",
];

fn canonical(list: &[&'static str], name: &str) -> Option<&'static str> {
    list.iter().copied().find(|c| c.eq_ignore_ascii_case(name))
}

/// Split like a POSIX shell without expansion: whitespace separates, `'...'`, `"..."` and `\x` quote.
pub fn split_words(s: &str) -> Result<Vec<String>, ArgError> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(x) => cur.push(x),
                        None => return Err(ArgError::Quote),
                    }
                }
            }
            '"' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.peek() {
                            Some(&n) if n == '"' || n == '\\' => {
                                cur.push(n);
                                chars.next();
                            }
                            _ => cur.push('\\'),
                        },
                        Some(x) => cur.push(x),
                        None => return Err(ArgError::Quote),
                    }
                }
            }
            '\\' => {
                in_word = true;
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            c if c.is_whitespace() => {
                if in_word {
                    out.push(std::mem::take(&mut cur));
                    in_word = false;
                }
            }
            c => {
                in_word = true;
                cur.push(c);
            }
        }
    }
    if in_word {
        out.push(cur);
    }
    Ok(out)
}

/// Split `host:port...` parts where an IPv6 literal is in brackets: `[::1]:8080:[fe80::1]:80`.
fn split_colon(s: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut depth = 0;
    for c in s.chars() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            ':' if depth == 0 => {
                parts.push(std::mem::take(&mut cur));
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    parts.push(cur);
    parts
        .into_iter()
        .map(|p| p.trim_matches(['[', ']']).to_owned())
        .collect()
}

fn port_of(opt: &str, v: &str) -> Result<u16, ArgError> {
    v.parse::<u16>()
        .map_err(|_| ArgError::Invalid(opt.to_owned(), v.to_owned()))
}

fn host_of(opt: &str, v: &str) -> Result<String, ArgError> {
    if v.is_empty() || v.starts_with('-') || v.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(ArgError::Invalid(opt.to_owned(), v.to_owned()));
    }
    Ok(v.to_owned())
}

/// `[bind:]port:host:hostport`.
pub fn parse_forward(opt: &str, v: &str) -> Result<ForwardSpec, ArgError> {
    let p = split_colon(v);
    let bad = || ArgError::Invalid(opt.to_owned(), v.to_owned());
    match p.len() {
        3 => Ok(ForwardSpec {
            bind: None,
            port: port_of(opt, &p[0])?,
            dest_host: host_of(opt, &p[1])?,
            dest_port: port_of(opt, &p[2])?,
        }),
        4 => Ok(ForwardSpec {
            bind: Some(host_of(opt, &p[0])?),
            port: port_of(opt, &p[1])?,
            dest_host: host_of(opt, &p[2])?,
            dest_port: port_of(opt, &p[3])?,
        }),
        _ => Err(bad()),
    }
}

/// `[bind:]port`.
pub fn parse_dynamic(opt: &str, v: &str) -> Result<DynamicSpec, ArgError> {
    let p = split_colon(v);
    match p.len() {
        1 => Ok(DynamicSpec {
            bind: None,
            port: port_of(opt, &p[0])?,
        }),
        2 => Ok(DynamicSpec {
            bind: Some(host_of(opt, &p[0])?),
            port: port_of(opt, &p[1])?,
        }),
        _ => Err(ArgError::Invalid(opt.to_owned(), v.to_owned())),
    }
}

/// `hop1,hop2` with `[user@]host[:port]` hops.
pub fn parse_jumps(opt: &str, v: &str) -> Result<Vec<JumpSpec>, ArgError> {
    let mut out = Vec::new();
    for hop in v.split(',') {
        let hop = hop.trim();
        if hop.is_empty() || hop.contains("://") {
            return Err(ArgError::Invalid(opt.to_owned(), v.to_owned()));
        }
        let (user, rest) = match hop.rsplit_once('@') {
            Some((u, r)) if !u.is_empty() => (Some(u.to_owned()), r),
            _ => (None, hop),
        };
        let (host, port) = if let Some(r) = rest.strip_prefix('[') {
            // [v6]:port
            let (h, after) = r
                .split_once(']')
                .ok_or_else(|| ArgError::Invalid(opt.to_owned(), v.to_owned()))?;
            let port = match after.strip_prefix(':') {
                Some(p) => port_of(opt, p)?,
                None if after.is_empty() => 22,
                None => return Err(ArgError::Invalid(opt.to_owned(), v.to_owned())),
            };
            (h.to_owned(), port)
        } else {
            match rest.rsplit_once(':') {
                Some((h, p)) if !h.contains(':') => (h.to_owned(), port_of(opt, p)?),
                _ => (rest.to_owned(), 22),
            }
        };
        out.push(JumpSpec {
            user,
            host: host_of(opt, &host)?,
            port,
        });
    }
    Ok(out)
}

fn number(opt: &str, v: &str, max: u64) -> Result<(), ArgError> {
    match v.parse::<u64>() {
        Ok(n) if n <= max => Ok(()),
        _ => Err(ArgError::Invalid(opt.to_owned(), v.to_owned())),
    }
}

fn yes_no(opt: &str, v: &str) -> Result<(), ArgError> {
    match v.to_ascii_lowercase().as_str() {
        "yes" | "no" | "true" | "false" => Ok(()),
        _ => Err(ArgError::Invalid(opt.to_owned(), v.to_owned())),
    }
}

impl SshArgs {
    /// Parse the "Extra ssh arguments" text. Empty text gives the default (nothing).
    pub fn parse(text: &str) -> Result<SshArgs, ArgError> {
        let words = split_words(text)?;
        let mut a = SshArgs::default();
        let mut i = 0;
        while i < words.len() {
            let w = &words[i];
            i += 1;
            // a flag that takes a value: `-p 22` or `-p22`
            let mut value = |flag: &str| -> Result<String, ArgError> {
                if w.len() > 2 {
                    return Ok(w[2..].to_owned());
                }
                let v = words
                    .get(i)
                    .cloned()
                    .ok_or_else(|| ArgError::Missing(flag.to_owned()))?;
                i += 1;
                Ok(v)
            };
            match w.as_str() {
                "-N" => a.no_command = true,
                "-C" => a.compression = true,
                "-4" => a.family = Some(4),
                "-6" => a.family = Some(6),
                "-A" => a.agent = true,
                _ if w.starts_with("-p") => a.port = Some(port_of("-p", &value("-p")?)?),
                _ if w.starts_with("-i") => {
                    let v = value("-i")?;
                    if v.is_empty() || v.chars().any(char::is_control) {
                        return Err(ArgError::Invalid("-i".into(), v));
                    }
                    a.identity.push(v);
                }
                _ if w.starts_with("-J") => a.jumps.extend(parse_jumps("-J", &value("-J")?)?),
                _ if w.starts_with("-L") => a.local.push(parse_forward("-L", &value("-L")?)?),
                _ if w.starts_with("-R") => a.remote.push(parse_forward("-R", &value("-R")?)?),
                _ if w.starts_with("-D") => a.dynamic.push(parse_dynamic("-D", &value("-D")?)?),
                _ if w.starts_with("-o") => {
                    let v = value("-o")?;
                    a.add_option(&v)?;
                }
                "-F" | "-S" | "-E" | "-I" | "-b" | "-B" | "-c" | "-m" | "-w" => {
                    return Err(ArgError::Forbidden(w.clone()));
                }
                _ => return Err(ArgError::Unsupported(w.clone())),
            }
        }
        Ok(a)
    }

    /// `-o Name=value` or `-o "Name value"`.
    fn add_option(&mut self, text: &str) -> Result<(), ArgError> {
        let (name, value) = match text.split_once(['=', ' ']) {
            Some((n, v)) => (n.trim(), v.trim().trim_start_matches('=').trim()),
            None => (text.trim(), ""),
        };
        if name.is_empty() {
            return Err(ArgError::Invalid("-o".into(), text.to_owned()));
        }
        if let Some(c) = canonical(FORBIDDEN, name) {
            return Err(ArgError::Forbidden(format!("-o {c}")));
        }
        let need = |v: &str| {
            if v.is_empty() {
                Err(ArgError::Missing(format!("-o {name}")))
            } else {
                Ok(())
            }
        };
        if let Some(c) = canonical(MAPPED, name) {
            need(value)?;
            match c {
                "ProxyJump" => {
                    if !value.eq_ignore_ascii_case("none") {
                        self.jumps.extend(parse_jumps("-o ProxyJump", value)?);
                    }
                }
                "Port" => self.port = Some(port_of("-o Port", value)?),
                "IdentityFile" => self.identity.push(value.to_owned()),
                "LocalForward" => self
                    .local
                    .push(parse_forward("-o LocalForward", &value.replace(' ', ":"))?),
                "RemoteForward" => self
                    .remote
                    .push(parse_forward("-o RemoteForward", &value.replace(' ', ":"))?),
                _ => self.dynamic.push(parse_dynamic("-o DynamicForward", value)?),
            }
            return Ok(());
        }
        if let Some(c) = canonical(PORTABLE, name) {
            need(value)?;
            match c {
                "ServerAliveInterval" | "ServerAliveCountMax" | "ConnectTimeout" | "ConnectionAttempts" => {
                    number(&format!("-o {c}"), value, 86_400)?;
                }
                _ => yes_no(&format!("-o {c}"), value)?,
            }
            self.options.push((c.to_owned(), value.to_owned()));
            return Ok(());
        }
        if let Some(c) = canonical(OPENSSH_ONLY, name) {
            need(value)?;
            if value.chars().any(char::is_control) {
                return Err(ArgError::Invalid(format!("-o {c}"), value.to_owned()));
            }
            self.options.push((c.to_owned(), value.to_owned()));
            return Ok(());
        }
        Err(ArgError::Unsupported(format!("-o {name}")))
    }

    /// Value of a `-o` option (the last one wins, like in ssh... the first one wins in OpenSSH; we keep the first).
    pub fn option(&self, name: &str) -> Option<&str> {
        self.options
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// Things the built-in engine cannot do (empty = all of it works there).
    pub fn builtin_unsupported(&self) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        if self.agent {
            v.push("-A".into());
        }
        if self.compression {
            v.push("-C".into());
        }
        if self.family.is_some() {
            v.push("-4 / -6".into());
        }
        for (n, _) in &self.options {
            if canonical(OPENSSH_ONLY, n).is_some() {
                v.push(format!("-o {n}"));
            }
        }
        v
    }

    /// Does anything here need a forwarding listener (`-L`, `-R`, `-D`)?
    pub fn has_forwards(&self) -> bool {
        !(self.local.is_empty() && self.remote.is_empty() && self.dynamic.is_empty())
    }

    /// Arguments for the OpenSSH `ssh` program (without the policy options and the target): the normalised form of what
    /// was parsed, so that nothing the parser did not check reaches the command line.
    pub fn openssh_args(&self) -> Vec<String> {
        let mut v = Vec::new();
        if let Some(p) = self.port {
            v.push("-p".into());
            v.push(p.to_string());
        }
        for i in &self.identity {
            v.push("-i".into());
            v.push(i.clone());
        }
        if !self.jumps.is_empty() {
            v.push("-J".into());
            v.push(self.jumps.iter().map(ToString::to_string).collect::<Vec<_>>().join(","));
        }
        for f in &self.local {
            v.push("-L".into());
            v.push(f.to_string());
        }
        for f in &self.remote {
            v.push("-R".into());
            v.push(f.to_string());
        }
        for d in &self.dynamic {
            v.push("-D".into());
            v.push(d.to_string());
        }
        for (n, val) in &self.options {
            v.push("-o".into());
            v.push(format!("{n}={val}"));
        }
        if self.no_command {
            v.push("-N".into());
        }
        if self.compression {
            v.push("-C".into());
        }
        match self.family {
            Some(4) => v.push("-4".into()),
            Some(6) => v.push("-6".into()),
            _ => {}
        }
        if self.agent {
            v.push("-A".into());
        }
        v
    }
}

/// Where the OpenSSH `ssh` connects and the policy the application imposes (one `known_hosts`, no prompts inside ssh).
#[derive(Debug, Clone)]
pub struct OpenSshTarget {
    /// Login.
    pub user: String,
    /// Host.
    pub host: String,
    /// Port of the host entry (`-p` of the arguments wins).
    pub port: u16,
    /// Private key file of the host entry.
    pub key_path: Option<String>,
    /// The single `known_hosts` of the application.
    pub known_hosts: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_like_a_shell_without_expanding() {
        assert_eq!(
            split_words(r#"-L 8080:localhost:80 -o "ServerAliveInterval 30" 'a b' c\ d"#).unwrap(),
            ["-L", "8080:localhost:80", "-o", "ServerAliveInterval 30", "a b", "c d"]
        );
        assert_eq!(split_words("$HOME `id` $(x)").unwrap(), ["$HOME", "`id`", "$(x)"]);
        assert_eq!(split_words("  ").unwrap(), Vec::<String>::new());
        assert_eq!(split_words("'unclosed"), Err(ArgError::Quote));
    }

    #[test]
    fn parses_ports_keys_jumps_and_forwards() {
        let a = SshArgs::parse(
            "-p 2222 -i ~/.ssh/k -J bob@jump1:2200,jump2 -L 8080:db:5432 -L 127.0.0.1:9000:[::1]:80 -R 0:localhost:22 -D 1080 -D 0.0.0.0:1081 -N",
        )
        .unwrap();
        assert_eq!(a.port, Some(2222));
        assert_eq!(a.identity, ["~/.ssh/k"]);
        assert_eq!(
            a.jumps,
            [
                JumpSpec {
                    user: Some("bob".into()),
                    host: "jump1".into(),
                    port: 2200
                },
                JumpSpec {
                    user: None,
                    host: "jump2".into(),
                    port: 22
                }
            ]
        );
        assert_eq!(a.local[0].to_string(), "8080:db:5432");
        assert_eq!(a.local[1].bind.as_deref(), Some("127.0.0.1"));
        assert_eq!(a.local[1].dest_host, "::1");
        assert_eq!(a.local[1].to_string(), "127.0.0.1:9000:[::1]:80");
        assert_eq!((a.remote[0].port, a.remote[0].dest_port), (0, 22));
        assert_eq!(a.dynamic[1].bind.as_deref(), Some("0.0.0.0"));
        assert!(a.no_command && a.has_forwards());
        // attached values
        let b = SshArgs::parse("-p22 -L8080:h:80 -Jj").unwrap();
        assert_eq!((b.port, b.local.len(), b.jumps.len()), (Some(22), 1, 1));
    }

    #[test]
    fn options_are_mapped_checked_or_refused() {
        let a = SshArgs::parse("-o ServerAliveInterval=15 -o ProxyJump=j:2200 -o LocalForward=\"1 h 2\" -oPort=2200")
            .unwrap();
        assert_eq!(a.option("serveraliveinterval"), Some("15"));
        assert_eq!(a.jumps[0].port, 2200);
        assert_eq!(a.local[0].to_string(), "1:h:2");
        assert_eq!(a.port, Some(2200));
        for bad in [
            "-o ProxyCommand=nc%20h%20p",
            "-o LocalCommand=x",
            "-o StrictHostKeyChecking=no",
            "-o UserKnownHostsFile=/dev/null",
            "-F /tmp/c",
            "-o User=root",
        ] {
            assert!(matches!(SshArgs::parse(bad), Err(ArgError::Forbidden(_))), "{bad}");
        }
        assert!(matches!(SshArgs::parse("-X"), Err(ArgError::Unsupported(_))));
        assert!(matches!(
            SshArgs::parse("-o Frobnicate=1"),
            Err(ArgError::Unsupported(_))
        ));
        assert!(matches!(SshArgs::parse("-p"), Err(ArgError::Missing(_))));
        assert!(matches!(SshArgs::parse("-p 99999"), Err(ArgError::Invalid(..))));
        assert!(matches!(SshArgs::parse("-L 1:2"), Err(ArgError::Invalid(..))));
        assert!(matches!(
            SshArgs::parse("-o ServerAliveInterval=x"),
            Err(ArgError::Invalid(..))
        ));
        assert!(matches!(SshArgs::parse("-J ssh://h"), Err(ArgError::Invalid(..))));
    }

    #[test]
    fn builtin_engine_reports_what_it_cannot_do() {
        let a = SshArgs::parse("-J j -L 1:h:2 -o ServerAliveInterval=5").unwrap();
        assert!(a.builtin_unsupported().is_empty());
        let b = SshArgs::parse("-A -C -o Ciphers=aes256-ctr").unwrap();
        assert_eq!(b.builtin_unsupported(), ["-A", "-C", "-o Ciphers"]);
    }
}
