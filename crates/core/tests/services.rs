//! Services of a server against the docker test servers. They have no systemd and no procd: a tree and commands of
//! our own stand for them, in front of the real paths.
mod common;
use common::*;
use d256shell_core::services::{Op, Services};
use d256shell_core::sftp::conn::SftpConnection;
use std::time::Duration;

async fn connect(host: &str, user: &str) -> SftpConnection {
    let dir = tmp(&format!("services-{host}-{user}"));
    let mut p = params(host, Some(PASS), &dir.join("known_hosts"));
    p.username = user.to_string();
    let (i, _) = interaction(true, |_| None);
    SftpConnection::connect(p, i).await.expect("connect")
}

/// Run a script on the server and wait for it.
async fn run(c: &SftpConnection, script: &str) {
    let ch = c.link().unwrap().open_shell(80, 24, None).await.unwrap();
    let (mut answers, channel) = ch.split();
    channel
        .data(format!("{script}\nexit\n").as_bytes())
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        while answers.wait().await.is_some() {}
    })
    .await
    .expect("the script");
}

fn of<'a>(s: &'a Services, name: &str) -> (&'a str, &'a str, Option<u32>, bool) {
    let x = s
        .services
        .iter()
        .find(|x| x.name == name)
        .unwrap_or_else(|| panic!("{name}: {s:?}"));
    (x.state, x.startup, x.pid, x.critical)
}

/// OpenWrt: init.d scripts, links of rc.d and `ubus`.
#[tokio::test(flavor = "multi_thread")]
async fn init_scripts_are_listed_and_switched() {
    if !enabled() {
        return;
    }
    let c = connect("sshd-password", "busybox").await;
    let root = "/tmp/d256-initd";
    run(
        &c,
        &format!(
            "rm -rf {root}; mkdir -p {root}/etc/init.d {root}/etc/rc.d {root}/bin
for n in dropbear uhttpd; do printf '#!/bin/sh\\necho \"$1 {root}\" >> {root}/did; [ \"$1\" != stop ] || {{ echo Permission denied; exit 1; }}\\n' > {root}/etc/init.d/$n; chmod +x {root}/etc/init.d/$n; done
ln -s ../init.d/dropbear {root}/etc/rc.d/S19dropbear
printf '#!/bin/sh\\necho {{\\\\\"dropbear\\\\\":{{\\\\\"instances\\\\\":{{\\\\\"i\\\\\":{{\\\\\"running\\\\\":true,\\\\\"pid\\\\\":77}}}}}}}}\\n' > {root}/bin/ubus; chmod +x {root}/bin/ubus"
        ),
    )
    .await;
    let before = format!("PATH={root}/bin:$PATH; ");
    let s = c.tasks_services_in(root, &before).await.expect("list");
    assert_eq!(s.system, "initd");
    assert_eq!(of(&s, "dropbear"), ("running", "auto", Some(77), true));
    assert_eq!(of(&s, "uhttpd"), ("", "disabled", None, false));
    assert!(s
        .startup
        .iter()
        .any(|x| x.name == "uhttpd" && !x.enabled && x.source == "init.d"));

    let act = |op, name: &'static str| {
        let (c, before) = (&c, &before);
        async move {
            c.tasks_service_act_in(root, before, op, name)
                .await
                .expect("commands")
        }
    };
    assert_eq!(act(Op::Auto, "uhttpd").await.code, "ok");
    assert_eq!(act(Op::Restart, "uhttpd").await.code, "ok");
    let no = act(Op::Stop, "uhttpd").await;
    assert_eq!(
        (no.code, no.message.as_str()),
        ("denied", "Permission denied")
    );
    // nothing that is not a name reaches a command
    assert_eq!(act(Op::Stop, "x'; id; '").await.code, "failed");
    let did = c
        .read_small(&format!("{root}/did"), 4096)
        .await
        .unwrap_or_default();
    assert_eq!(did, format!("enable {root}\nrestart {root}\nstop {root}\n"));
    run(&c, &format!("rm -rf {root}")).await;
}

/// systemd: a `systemctl` of our own that answers as systemd does.
#[tokio::test(flavor = "multi_thread")]
async fn systemd_units_are_listed_and_acted_on() {
    if !enabled() {
        return;
    }
    let c = connect("sshd-password", USER).await;
    let root = "/tmp/d256-systemd";
    run(
        &c,
        &format!(
            "rm -rf {root}; mkdir -p {root}/run/systemd/system {root}/bin
cat > {root}/bin/systemctl <<'END'
#!/bin/sh
case \"$1\" in
list-units) echo 'ssh.service loaded active running OpenBSD Secure Shell server';;
list-unit-files) echo 'ssh.service enabled enabled'; echo 'web.service disabled enabled';;
show) printf 'Id=ssh.service\\nMainPID=41\\n';;
*) echo \"$*\" >> {root}/did;;
esac
END
chmod +x {root}/bin/systemctl"
        ),
    )
    .await;
    let before = format!("PATH={root}/bin:$PATH; ");
    let s = c.tasks_services_in(root, &before).await.expect("list");
    assert_eq!(s.system, "systemd");
    assert_eq!(of(&s, "ssh.service"), ("running", "auto", Some(41), true));
    assert_eq!(of(&s, "web.service"), ("stopped", "disabled", None, false));
    let done = c
        .tasks_service_act_in(root, &before, Op::Start, "web.service")
        .await
        .unwrap();
    assert_eq!(done.code, "ok", "{done:?}");
    assert_eq!(
        c.read_small(&format!("{root}/did"), 4096).await.unwrap(),
        "--no-ask-password start -- web.service\n"
    );
    run(&c, &format!("rm -rf {root}")).await;
}

/// Where no commands can be run there is nothing to list and nothing to act with.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_runs_no_commands_has_no_services() {
    if !enabled() {
        return;
    }
    let c = connect("sshd-sftponly", USER).await;
    assert!(c.tasks_services().await.is_none());
    assert!(c.tasks_service_act(Op::Stop, "ssh").await.is_none());
}
