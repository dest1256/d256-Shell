//! Stage 5 (g/d): the command built for the OpenSSH `ssh` program (generated `ssh_config`, `-F`) really works with the
//! `ssh` of the dev image against the docker TEST server `sshd-key` (key login, no prompts). Skipped without `ssh`.
//! All paths contain a space on purpose.
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;

use common::*;
use d256_core::known_hosts;
use d256_core::sshargs::SshArgs;
use d256_core::sshconf::{ConfFile, OpenSshTarget, openssh_command};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

const KEY: &str = "/testkeys/id_ed25519";

fn have_ssh() -> bool {
    Command::new("ssh")
        .arg("-V")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Put the host key of `host` into our known_hosts file (what the preflight of Stage 5 d does for real).
fn trust(host: &str, file: &Path) {
    let out = Command::new("ssh-keyscan")
        .args(["-t", "ed25519", host])
        .output()
        .expect("ssh-keyscan");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let line = text.lines().find(|l| !l.starts_with('#')).expect("a host key");
    let mut it = line.split_whitespace().skip(1);
    let (kt, kb) = (it.next().unwrap(), it.next().unwrap());
    known_hosts::add(file, host, 22, kt, kb).unwrap();
}

fn ip_of(host: &str) -> String {
    std::net::ToSocketAddrs::to_socket_addrs(&(host, 22))
        .unwrap()
        .next()
        .unwrap()
        .ip()
        .to_string()
}

/// A work folder with a space in its name, a private copy of the test key in it and an empty `run` folder.
struct Work {
    dir: PathBuf,
    key: PathBuf,
    kh: PathBuf,
}

fn work(name: &str) -> Work {
    let dir = tmp(name).join("dir with space");
    std::fs::create_dir_all(dir.join("run")).unwrap();
    let key = dir.join("id key");
    std::fs::copy(KEY, &key).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let kh = dir.join("known hosts");
    Work { dir, key, kh }
}

impl Work {
    fn target(&self, host: &str) -> OpenSshTarget {
        OpenSshTarget {
            user: USER.into(),
            host: host.into(),
            port: 22,
            key_path: Some(self.key.to_string_lossy().into_owned()),
            known_hosts: self.kh.to_string_lossy().into_owned(),
            control: None,
        }
    }

    /// Spawn `ssh -F <generated> <args> <command>`; the file lives as long as the returned guard.
    fn spawn(&self, extra: &str, host: &str, command: &str) -> (Child, ConfFile) {
        let c = openssh_command(&SshArgs::parse(extra).unwrap(), &self.target(host)).unwrap();
        let conf = ConfFile::create(&self.dir.join("run"), &c.config, c.has_jumps, false).unwrap();
        let mut cmd = Command::new("ssh");
        cmd.arg("-F")
            .arg(conf.path())
            .args(["-o", "BatchMode=yes"])
            .args(&c.args)
            .arg(command);
        let child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        (child, conf)
    }

    fn run(&self, extra: &str, host: &str, command: &str) -> Output {
        let (child, _conf) = self.spawn(extra, host, command);
        child.wait_with_output().unwrap()
    }
}

#[test]
fn two_jump_hosts_and_paths_with_spaces() {
    if !enabled() || !have_ssh() {
        return;
    }
    let w = work("osshj");
    // ssh refuses a jump host equal to the target ("jumphost loop"): three spellings of the same test server
    let ip = ip_of("sshd-key");
    let fqdn = "sshd-key.".to_owned();
    for h in ["sshd-key", ip.as_str(), fqdn.as_str()] {
        trust(h, &w.kh);
    }
    let out = w.run(
        &format!("-J {USER}@sshd-key,{USER}@{ip}"),
        &fqdn,
        "echo VIA-TWO-HOPS-$((40+2))",
    );
    let (so, se) = (
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    assert!(so.contains("VIA-TWO-HOPS-42"), "stdout {so:?} stderr {se:?}");
}

#[test]
fn the_policy_refuses_an_unknown_host_key_instead_of_asking() {
    if !enabled() || !have_ssh() {
        return;
    }
    let w = work("osshk"); // known_hosts is empty: the key is unknown
    let out = w.run("", "sshd-key", "true");
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("Host key verification failed"));
    assert!(
        !w.kh.exists() || std::fs::read_to_string(&w.kh).unwrap().is_empty(),
        "ssh must not write known_hosts itself"
    );
}

#[test]
fn a_hop_with_an_unknown_host_key_is_refused_too() {
    if !enabled() || !have_ssh() {
        return;
    }
    let w = work("osshh");
    let ip = ip_of("sshd-key");
    trust(&ip, &w.kh); // the target is known, the hop (by name) is not
    let out = w.run(&format!("-J {USER}@sshd-key"), &ip, "true");
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("Host key verification failed"));
}

#[test]
fn a_local_forward_of_the_arguments_works() {
    if !enabled() || !have_ssh() {
        return;
    }
    let w = work("osshl");
    trust("sshd-key", &w.kh);
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let (mut child, _conf) = w.spawn(
        &format!("-L {port}:sshd-key:22 -o ExitOnForwardFailure=yes"),
        "sshd-key",
        "sleep 6",
    );
    let start = Instant::now();
    let mut banner = String::new();
    while start.elapsed() < Duration::from_secs(5) {
        if let Ok(mut s) = std::net::TcpStream::connect(("127.0.0.1", port)) {
            let mut b = [0u8; 8];
            s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            if s.read_exact(&mut b).is_ok() {
                banner = String::from_utf8_lossy(&b).into_owned();
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(banner, "SSH-2.0-");
}

#[test]
fn the_generated_file_is_gone_after_the_process() {
    if !enabled() || !have_ssh() {
        return;
    }
    let w = work("osshr");
    trust("sshd-key", &w.kh);
    {
        let (child, conf) = w.spawn("", "sshd-key", "true");
        let p = conf.path().to_path_buf();
        assert!(p.exists());
        let _ = child.wait_with_output();
        drop(conf);
        assert!(!p.exists());
    }
    assert_eq!(std::fs::read_dir(w.dir.join("run")).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn control_master_shares_one_connection_between_components() {
    use d256_core::sshconf::{Control, control_path};
    if !enabled() || !have_ssh() {
        return;
    }
    let w = work("osshc");
    trust("sshd-key", &w.kh);
    let cm = std::env::temp_dir().join(format!("d256-cm-{}", std::process::id()));
    d256_core::paths::create_private_dir(&cm).unwrap();
    let path = control_path(&cm, USER, "sshd-key", 22).expect("a short path");
    let mut t = w.target("sshd-key");
    t.control = Some(Control {
        path: path.clone(),
        persist_secs: 30,
    });
    let c = openssh_command(&SshArgs::default(), &t).unwrap();
    assert!(c.config.contains("ControlMaster auto") && c.config.contains("ControlPersist 30"));
    let conf = ConfFile::create(&w.dir.join("run"), &c.config, false, false).unwrap();
    let ssh = |extra: &[&str], cmd: Option<&str>| {
        let mut x = Command::new("ssh");
        x.arg("-F")
            .arg(conf.path())
            .args(["-o", "BatchMode=yes"])
            .args(extra)
            .arg(TARGET);
        if let Some(c) = cmd {
            x.arg(c);
        }
        x.output().unwrap()
    };
    const TARGET: &str = d256_core::sshconf::TARGET_ALIAS;
    let before = log_count("sshd-key", &["Accepted publickey"]);
    let a = ssh(&[], Some("echo FIRST"));
    assert!(
        String::from_utf8_lossy(&a.stdout).contains("FIRST"),
        "{:?}",
        String::from_utf8_lossy(&a.stderr)
    );
    let check = ssh(&["-O", "check"], None);
    assert!(
        check.status.success(),
        "no master: {:?}",
        String::from_utf8_lossy(&check.stderr)
    );
    let b = ssh(&[], Some("echo SECOND"));
    assert!(String::from_utf8_lossy(&b.stdout).contains("SECOND"));
    let after = log_count("sshd-key", &["Accepted publickey"]);
    assert_eq!(after - before, 1, "the second ssh opened its own connection");
    assert!(ssh(&["-O", "exit"], None).status.success());
    assert!(!std::path::Path::new(&path).exists());
    let _ = std::fs::remove_dir_all(&cm);
    // a data folder with a space or a long path: no sharing instead of a broken socket
    assert!(control_path(Path::new("/a b"), USER, "h", 22).is_none());
    assert!(control_path(&PathBuf::from("/".to_owned() + &"d".repeat(90)), USER, "h", 22).is_none());
}
