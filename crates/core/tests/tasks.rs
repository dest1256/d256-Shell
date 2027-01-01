//! The task manager against the docker test servers: the reading command, the SFTP fallback and the actions.
mod common;
use common::*;
use d256shell_core::procinfo::Section;
use d256shell_core::sftp::conn::SftpConnection;
use d256shell_core::tasks::{Action, Snapshot, Target};
use std::time::Duration;

async fn connect(host: &str, user: &str) -> SftpConnection {
    let dir = tmp(&format!("tasks-{host}"));
    let mut p = params(host, Some(PASS), &dir.join("known_hosts"));
    p.username = user.to_string();
    let (i, _) = interaction(true, |_| None);
    SftpConnection::connect(p, i).await.expect("connect")
}

/// A `sleep` of our own on the server, told apart by its argument; it lives as long as the returned terminal.
async fn start_sleep(c: &SftpConnection, seconds: u32) -> russh::Channel<russh::client::Msg> {
    let shell = c.link().unwrap().open_shell(80, 24, None).await.unwrap();
    shell
        .data(format!("sleep {seconds}\n").as_bytes())
        .await
        .unwrap();
    shell
}

/// Samples until the `sleep` of `seconds` is there; its number and start time.
async fn find_sleep(c: &SftpConnection, seconds: u32) -> (Snapshot, Target) {
    let cmd = format!("sleep {seconds}");
    for _ in 0..50 {
        let s = c.tasks_sample(true).await.expect("sample");
        if let Some(f) = s
            .facts
            .iter()
            .find(|f| f.cmd.as_deref() == Some(cmd.as_str()))
        {
            let t = Target {
                pid: f.pid,
                start: f.start.clone(),
            };
            return (s, t);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("no '{cmd}' in the list");
}

async fn state_of(c: &SftpConnection, t: &Target) -> Option<&'static str> {
    tokio::time::sleep(Duration::from_millis(200)).await;
    let s = c.tasks_sample(false).await.expect("sample");
    s.procs.iter().find(|p| p.pid == t.pid).map(|p| p.state)
}

async fn whole_round(host: &str, user: &str, seconds: u32) {
    let c = connect(host, user).await;
    let _shell = start_sleep(&c, seconds).await;
    let (first, t) = find_sleep(&c, seconds).await;
    assert!(first.actions && first.full && first.os == "linux");
    assert!(first.cores > 0 && first.ram > 0 && first.procs.len() > 3);
    let mine = first.facts.iter().find(|f| f.pid == t.pid).unwrap();
    assert_eq!(
        (mine.name.as_str(), mine.user.as_str(), mine.kind),
        ("sleep", user, "own")
    );
    assert!(mine.exe.is_some() && !mine.critical && !mine.noaccess);
    // started a moment ago (the containers share the clock of this one)
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis() as u64;
    let began = mine.began.expect("start time");
    assert!(now.abs_diff(began) < 60_000, "{now} {began}");
    // the reading command says in `ps` whose it is
    let named = |f: &d256shell_core::tasks::Facts| {
        f.cmd
            .as_deref()
            .is_some_and(|c| c.contains(": d256 Shell task manager;"))
    };
    assert!(first.facts.iter().any(|f| f.kind == "d256" && named(f)));
    // the connection this list comes over asks twice before it is ended
    assert!(
        first
            .facts
            .iter()
            .any(|f| f.critical && f.name.starts_with("sshd")),
        "{:?}",
        first.facts
    );
    // the second sample counts shares and describes nothing again
    tokio::time::sleep(Duration::from_millis(300)).await;
    let next = c.tasks_sample(false).await.unwrap();
    assert!(!next.full && !next.facts.iter().any(|f| f.pid == t.pid));
    let row = next.procs.iter().find(|p| p.pid == t.pid).unwrap();
    assert!(
        row.cpu.is_some() && row.mem > 0 && row.threads == 1,
        "{row:?}"
    );
    // Input and output: what this very server lets this login read about this very process. A kernel may be built
    // without the accounting, then there are no rates, not zeros. (The "io" of `/proc/self` is no measure: the SFTP
    // server shuts its own files off from reading.)
    let told = c
        .read_small(&format!("/proc/{}/io", t.pid), 4096)
        .await
        .is_some_and(|io| io.contains("read_bytes:") && io.contains("write_bytes:"));
    assert_eq!((row.r.is_some(), row.w.is_some()), (told, told), "{row:?}");
    // another user's process tells nothing, whatever the kernel counts
    let foreign = first
        .facts
        .iter()
        .filter(|f| f.user == "root")
        .find_map(|f| next.procs.iter().find(|p| p.pid == f.pid))
        .expect("a process of root");
    assert_eq!((foreign.r, foreign.w), (None, None), "{foreign:?}");

    let targets = std::slice::from_ref(&t);
    let older = vec![Target {
        pid: t.pid,
        start: "1".into(),
    }];
    assert_eq!(
        c.tasks_act(&Action::End, &older).await.unwrap()[0].code,
        "changed"
    );
    let ok = |out: Option<Vec<d256shell_core::tasks::Outcome>>| {
        let out = out.expect("commands");
        assert_eq!(out[0].code, "ok", "{out:?}");
    };
    ok(c.tasks_act(&Action::Suspend, targets).await);
    assert_eq!(state_of(&c, &t).await, Some("stop"));
    ok(c.tasks_act(&Action::Resume, targets).await);
    assert_eq!(state_of(&c, &t).await, Some("sleep"));
    ok(c.tasks_act(&Action::Nice(7), targets).await);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let s = c.tasks_sample(false).await.unwrap();
    assert_eq!(s.procs.iter().find(|p| p.pid == t.pid).unwrap().nice, 7);
    // one of the processors it may run on: the first of the computer need not be one of them
    let allowed = c.tasks_affinity(t.pid).await.expect("processors");
    let one: u32 = allowed.split([',', '-']).next().unwrap().parse().unwrap();
    ok(c.tasks_act(&Action::Affinity(1 << one), targets).await);
    assert_eq!(c.tasks_affinity(t.pid).await, Some(one.to_string()));
    ok(c.tasks_act(&Action::Signal("KILL"), targets).await);
    // a shell that collects its jobs only at the next prompt (BusyBox) keeps it as a zombie until then
    let left = state_of(&c, &t).await;
    assert!(matches!(left, None | Some("zombie")), "{left:?}");
    let code = c.tasks_act(&Action::End, targets).await.unwrap()[0].code;
    assert_eq!(code, if left.is_none() { "gone" } else { "ok" });
    // a process of root is not this user's to end
    let s = c.tasks_sample(true).await.unwrap();
    let root = s
        .facts
        .iter()
        .find(|f| f.user == "root" && f.pid > 1)
        .or_else(|| s.facts.iter().find(|f| f.pid == 1))
        .unwrap();
    let out = c
        .tasks_act(
            &Action::Suspend,
            &[Target {
                pid: root.pid,
                start: root.start.clone(),
            }],
        )
        .await
        .unwrap();
    assert_eq!(out[0].code, "denied", "{out:?}");
    // stopped and asked again: everything is told anew
    c.tasks_stop().await;
    let again = c.tasks_sample(false).await.unwrap();
    assert!(again.full && again.facts.len() == again.procs.len());
}

#[tokio::test(flavor = "multi_thread")]
async fn processes_of_a_server_are_listed_and_acted_on() {
    if !enabled() {
        return;
    }
    whole_round("sshd-password", USER, 5101).await;
}

/// The shell, `ps`, `grep`, `cat` and `kill` of this user are those of BusyBox.
#[tokio::test(flavor = "multi_thread")]
async fn the_command_works_with_busybox() {
    if !enabled() {
        return;
    }
    whole_round("sshd-password", "busybox", 5102).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_runs_no_commands_is_only_looked_at() {
    if !enabled() {
        return;
    }
    let c = connect("sshd-sftponly", USER).await;
    let s = c.tasks_sample(true).await.expect("sample over SFTP");
    assert!(!s.actions && s.full && s.os == "linux" && !s.procs.is_empty());
    // the SFTP server itself is in the list, with what could be read of it
    assert!(
        s.facts.iter().any(|f| f.user == USER && f.cmd.is_some()),
        "{:?}",
        s.facts
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    let next = c.tasks_sample(false).await.unwrap();
    assert!(next.procs.iter().any(|p| p.cpu.is_some()));
    let t = Target {
        pid: s.procs[0].pid,
        start: s.procs[0].start.clone(),
    };
    assert!(c.tasks_act(&Action::End, &[t]).await.is_none());
}

/// Everything the lower panel and the properties ask of one process, and the connections.
async fn one_process(host: &str, user: &str, seconds: u32) {
    let c = connect(host, user).await;
    let out = format!("/tmp/d256-out-{seconds}");
    let shell = c.link().unwrap().open_shell(80, 24, None).await.unwrap();
    shell
        .data(format!("cd /tmp; D256_SECRET=xy sleep {seconds} > {out}\n").as_bytes())
        .await
        .unwrap();
    let (_, t) = find_sleep(&c, seconds).await;
    let of = |what: &'static str| {
        let (c, t) = (&c, &t);
        async move {
            c.tasks_details(t.pid, &t.start, Section::parse(what).unwrap())
                .await
                .expect("an answer")
        }
    };
    let gen = of("gen").await;
    assert_eq!(gen.cwd.as_deref(), Some("/tmp"), "{gen:?}");
    let thr = of("thr").await;
    assert_eq!(thr.threads.len(), 1, "{thr:?}");
    assert_eq!(thr.threads[0].tid, t.pid);
    let modules = of("mod").await;
    assert!(
        modules.modules.iter().any(|m| m.size > 0),
        "{:?}",
        modules.denied
    );
    let files = of("files").await;
    assert!(
        files
            .files
            .iter()
            .any(|f| f.fd == "1" && f.path == out && f.kind == "file"),
        "{files:?}"
    );
    let mem = of("mem").await;
    assert!(
        mem.memory.iter().any(|(k, v)| *k == "resident" && *v > 0),
        "{mem:?}"
    );
    let env = of("env").await;
    assert!(
        env.env.contains(&("D256_SECRET".into(), "xy".into())),
        "{env:?}"
    );
    let perm = of("perm").await;
    assert!(
        perm.perm
            .iter()
            .any(|f| f.code == "user" && f.value.starts_with(user)),
        "{perm:?}"
    );
    assert!(
        c.tasks_details(t.pid, "1", Section::Memory)
            .await
            .unwrap()
            .gone
    );
    // a process of root does not tell its environment
    let s = c.tasks_sample(true).await.unwrap();
    let root = s.facts.iter().find(|f| f.pid == 1).unwrap();
    let denied = c
        .tasks_details(1, &root.start, Section::Environment)
        .await
        .unwrap();
    assert!(denied.denied && denied.env.is_empty(), "{denied:?}");

    let net = c.tasks_connections().await.expect("connections");
    assert!(
        net.list
            .iter()
            .any(|x| x.port == 22 && x.state == "LISTEN" && x.proto == "TCP"),
        "{net:?}"
    );
    let writing = c.tasks_writing(&[t.pid]).await.expect("files");
    assert_eq!(writing.get(&t.pid).map(String::as_str), Some(out.as_str()));
    // the list goes on over the same command
    assert!(!c.tasks_sample(false).await.unwrap().full);
    c.tasks_act(&Action::End, std::slice::from_ref(&t))
        .await
        .unwrap();
    assert!(of("files").await.gone);
}

#[tokio::test(flavor = "multi_thread")]
async fn one_process_and_the_connections_are_read() {
    if !enabled() {
        return;
    }
    one_process("sshd-password", USER, 5111).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_process_is_read_with_busybox() {
    if !enabled() {
        return;
    }
    one_process("sshd-password", "busybox", 5112).await;
}

/// The same from files over SFTP: no environment of others, the same parsers.
#[tokio::test(flavor = "multi_thread")]
async fn one_process_is_read_over_sftp() {
    if !enabled() {
        return;
    }
    let c = connect("sshd-sftponly", USER).await;
    let s = c.tasks_sample(true).await.expect("sample over SFTP");
    let own = s
        .facts
        .iter()
        .find(|f| f.user == USER && f.cmd.is_some())
        .unwrap();
    let mem = c
        .tasks_details(own.pid, &own.start, Section::Memory)
        .await
        .unwrap();
    assert!(!mem.gone && !mem.memory.is_empty(), "{mem:?}");
    let net = c.tasks_connections().await.unwrap();
    assert!(net.list.iter().any(|x| x.port == 22 && x.state == "LISTEN"));
}

/// Processor time of a process and of its collected children, seconds (a tick is 1/100 s here).
async fn cpu_of(c: &SftpConnection, pid: u32) -> f64 {
    let stat = c
        .read_small(&format!("/proc/{pid}/stat"), 4096)
        .await
        .unwrap_or_default();
    let fields: Vec<&str> = stat
        .rsplit_once(") ")
        .map_or("", |x| x.1)
        .split(' ')
        .collect();
    (11..15)
        .filter_map(|i| fields.get(i)?.parse::<f64>().ok())
        .sum::<f64>()
        / 100.0
}

/// The cost of a list of a thousand processes, once a second. Run by hand:
/// `cargo test -p d256shell-core --release --test tasks -- --ignored --nocapture`
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement, not a check"]
async fn measure_a_thousand_processes() {
    if !enabled() {
        return;
    }
    const SECONDS: u64 = 30;
    let c = connect("sshd-password", USER).await;
    let shell = c.link().unwrap().open_shell(80, 24, None).await.unwrap();
    shell
        .data(
            &b"(i=0; while [ $i -lt 1000 ]; do sleep 900 & i=$((i+1)); done) >/dev/null 2>&1\n"[..],
        )
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(5)).await;
    let first = std::time::Instant::now();
    let s = c.tasks_sample(true).await.unwrap();
    println!(
        "first list: {} processes, {:?}, {} KB as JSON",
        s.procs.len(),
        first.elapsed(),
        serde_json::to_vec(&s).unwrap().len() / 1024
    );
    let script = s
        .facts
        .iter()
        .find(|f| {
            f.cmd
                .as_deref()
                .is_some_and(|c| c.contains("while read -r op"))
        })
        .expect("the reading command in its own list")
        .pid;
    // the sshd that carries the list: the parent of the reading command
    let sshd = s.procs.iter().find(|p| p.pid == script).unwrap().ppid;
    let me = std::fs::read_to_string("/proc/self/stat").unwrap();
    let ticks = |t: &str| -> f64 {
        let f: Vec<&str> = t.rsplit_once(") ").unwrap().1.split(' ').collect();
        (f[11].parse::<f64>().unwrap() + f[12].parse::<f64>().unwrap()) / 100.0
    };
    let (script0, sshd0, me0) = (cpu_of(&c, script).await, cpu_of(&c, sshd).await, ticks(&me));
    let mut spent = Duration::ZERO;
    let mut every = tokio::time::interval(Duration::from_secs(1));
    let began = std::time::Instant::now();
    for _ in 0..SECONDS {
        every.tick().await;
        let at = std::time::Instant::now();
        let s = c.tasks_sample(false).await.unwrap();
        std::hint::black_box(serde_json::to_vec(&s).unwrap());
        spent += at.elapsed();
    }
    let secs = began.elapsed().as_secs_f64();
    let me1 = ticks(&std::fs::read_to_string("/proc/self/stat").unwrap());
    let share = |d: f64| 100.0 * d / secs;
    println!(
        "server: command {:.1} % of one core, sshd {:.1} % of one core ({} cores there); program: {:.1} % of one core; a sample takes {:?}",
        share(cpu_of(&c, script).await - script0),
        share(cpu_of(&c, sshd).await - sshd0),
        s.cores,
        share(me1 - me0),
        spent / SECONDS as u32
    );
    // the pages that ask more, each every two seconds beside the list: the connections of all, the files written
    for page in ["network", "disk", "panel"] {
        let (script0, sshd0) = (cpu_of(&c, script).await, cpu_of(&c, sshd).await);
        let pids: Vec<u32> = s.procs.iter().rev().take(100).map(|p| p.pid).collect();
        let began = std::time::Instant::now();
        let mut spent = Duration::ZERO;
        for i in 0..SECONDS {
            every.tick().await;
            c.tasks_sample(false).await.unwrap();
            if i % 2 == 0 {
                let at = std::time::Instant::now();
                match page {
                    "network" => drop(c.tasks_connections().await.unwrap()),
                    "disk" => drop(c.tasks_writing(&pids).await.unwrap()),
                    _ => {
                        let f = s.facts.iter().find(|f| f.pid == script).unwrap();
                        c.tasks_details(script, &f.start, Section::Files)
                            .await
                            .unwrap();
                    }
                }
                spent += at.elapsed();
            }
        }
        let secs = began.elapsed().as_secs_f64();
        println!(
            "{page}: command {:.1} %, sshd {:.1} % of one core; a question takes {:?}",
            100.0 * (cpu_of(&c, script).await - script0) / secs,
            100.0 * (cpu_of(&c, sshd).await - sshd0) / secs,
            spent / (SECONDS as u32 / 2)
        );
    }
    shell.data(&b"for p in /proc/[0-9]*; do [ \"$(tr '\\0' ' ' <$p/cmdline)\" = 'sleep 900 ' ] && kill ${p#/proc/}; done 2>/dev/null\n"[..]).await.unwrap();
    tokio::time::sleep(Duration::from_secs(2)).await;
}

/// The script that asks about the health of a disk, by a real shell of a server (`dash` and BusyBox): the test servers
/// have no smartmontools and no `udisks2`, so there is nothing but the command that installs the first.
#[tokio::test(flavor = "multi_thread")]
async fn the_health_of_a_disk_of_a_server_without_any_source() {
    if !enabled() {
        return;
    }
    for user in ["tester", "busybox"] {
        let c = connect("sshd-password", user).await;
        let r = c.disk_smart("sda").await;
        assert_eq!(
            (r.why, r.install),
            ("tools", Some("apt install smartmontools")),
            "{user}: {r:?}"
        );
        assert_eq!((r.read, r.written, r.hours), (None, None, None));
    }
    // and where no commands run
    let r = connect("sshd-sftponly", "tester")
        .await
        .disk_smart("sda")
        .await;
    assert_eq!(r.why, "commands", "{r:?}");
}
