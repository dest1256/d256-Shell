//! The switch "Allow running commands on servers", seen from the server: its sshd writes a line for every command it
//! starts.
mod common;
use common::*;
use d256shell_core::paths;
use d256shell_core::service::Service;
use d256shell_core::sftp::SftpConnection;
use d256shell_core::vault::KdfParams;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

const SERVER: &str = "sshd-password";

fn commands_run() -> usize {
    log_count(SERVER, &["Starting session: command for"])
}

/// A service that knows the host already, and a session on it.
fn session(name: &str) -> (Arc<Service>, String, String) {
    let root = tmp(name);
    let svc = Arc::new(Service::with_kdf(
        paths::prepare(root).unwrap(),
        KdfParams {
            m_cost_kib: 64,
            t_cost: 1,
            p_cost: 1,
        },
    ));
    let call = |m: &str, p: Value| svc.call(m, p).unwrap();
    call("create_vault", json!({"master": "long-enough-pw"}));
    call(
        "set_settings",
        json!({"sftp_engine": "builtin", "monitor_engine": "builtin", "terminal_engine": "builtin"}),
    );
    let server = call(
        "save_server",
        json!({"name": SERVER, "host": SERVER, "port": 22, "username": USER, "password": PASS}),
    )["id"]
        .as_str()
        .unwrap()
        .to_string();
    let connecting = {
        let (svc, server) = (svc.clone(), server.clone());
        std::thread::spawn(move || {
            svc.call("connect", json!({"server_id": server, "attempt": "c"}))
        })
    };
    let started = Instant::now();
    let prompt = loop {
        let l = svc.call("poll_prompts", json!({"attempt": "c"})).unwrap();
        if let Some(p) = l.as_array().and_then(|a| a.first()) {
            break p.clone();
        }
        assert!(started.elapsed() < Duration::from_secs(20), "no prompt");
        std::thread::sleep(Duration::from_millis(100));
    };
    svc.call("answer_prompt", json!({"id": prompt["id"], "accept": true}))
        .unwrap();
    let sid = connecting.join().unwrap().unwrap()["session_id"]
        .as_str()
        .unwrap()
        .to_string();
    (svc, server, sid)
}

#[test]
fn with_commands_off_every_page_and_button_runs_nothing_on_the_server() {
    if !enabled() {
        return;
    }
    let (svc, server, sid) = session("cmd-off");
    svc.call("set_settings", json!({"server_commands": false}))
        .unwrap();
    let before = commands_run();
    let ok = |m: &str, mut p: Value| {
        p["session_id"] = json!(sid);
        svc.call(m, p)
            .unwrap_or_else(|e| panic!("{m}: {}", e.message))
    };
    let refused = |m: &str, mut p: Value| {
        p["session_id"] = json!(sid);
        assert_eq!(svc.call(m, p).expect_err(m).code, "commands_off", "{m}");
    };

    ok("list_dir", json!({}));
    // the graphs, the video card among them
    let m = ok("monitor_sample", json!({"info": true}));
    assert!(m["cpu"].is_array(), "{m}");
    ok("disk_space", json!({}));
    ok("disk_io", json!({}));
    // the task manager: processes with their users and command lines, from files
    ok("tasks_sample", json!({"full": true}));
    let t = ok("tasks_sample", json!({"full": false}));
    assert_eq!(
        (&t["actions"], &t["off"]),
        (&json!(false), &json!(true)),
        "{t}"
    );
    let first = &t["procs"][0]["pid"];
    assert!(first.is_u64(), "{t}");
    for section in ["gen", "thr", "mod", "files", "mem", "env", "perm"] {
        ok(
            "tasks_details",
            json!({"pid": first, "start": "0", "section": section}),
        );
    }
    ok("tasks_connections", json!({}));
    ok("tasks_writing", json!({"pids": [first]}));
    ok("tasks_affinity", json!({"pid": first}));
    // services, what starts with the system, ending a process
    refused("tasks_services", json!({}));
    refused("tasks_service", json!({"op": "restart", "name": "ssh"}));
    refused("tasks_startup", json!({"id": "ssh", "on": true}));
    refused(
        "tasks_act",
        json!({"action": "end", "targets": [{"pid": 999_999, "start": "1"}]}),
    );
    let smart = ok("disk_smart", json!({"disk": "sda"}));
    assert_eq!(smart["why"], "off", "{smart}");
    // who uses a file, and the size of folders: both from the files
    let holders = ok(
        "holders_find",
        json!({"paths": ["/home/tester/zone"], "token": "h"}),
    );
    assert_eq!(holders["commands_off"], true, "{holders}");
    let job = ok(
        "dirsize_start",
        json!({"paths": ["/home/tester/zone/empty"]}),
    )["id"]
        .clone();
    let started = Instant::now();
    loop {
        let p = svc.call("dirsize_poll", json!({"id": job})).unwrap();
        if p["finished"] == true {
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(30), "{p}");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(commands_run(), before, "a command was run on the server");

    // the server's own answer is above the general one
    svc.call(
        "layer_set",
        json!({"kind": "host", "id": server, "key": "server_commands", "value": true}),
    )
    .unwrap();
    let state = ok("commands_state", json!({}));
    assert_eq!(
        (&state["allowed"], &state["own"]),
        (&json!(true), &json!(true))
    );
    ok("tasks_services", json!({}));
    assert!(commands_run() > before, "the log does not show commands");
    svc.call("set_settings", json!({"server_commands": true}))
        .unwrap();
    svc.call(
        "layer_set",
        json!({"kind": "host", "id": server, "key": "server_commands", "value": false}),
    )
    .unwrap();
    let before = commands_run();
    refused("tasks_services", json!({}));
    ok("tasks_sample", json!({"full": true}));
    assert_eq!(commands_run(), before);
    svc.call("disconnect", json!({"session_id": sid})).unwrap();
}

async fn connect(dir: &str) -> SftpConnection {
    let d = tmp(dir);
    let (i, _) = interaction(true, |_| None);
    SftpConnection::connect(params(SERVER, Some(PASS), &d.join("kh")), i)
        .await
        .expect("connect")
}

/// Is a process with these words in its command line there (seen from the files alone)?
async fn running(c: &SftpConnection, words: &str) -> bool {
    let pids: Vec<u32> = c
        .sftp
        .read_dir("/proc")
        .await
        .expect("proc")
        .filter_map(|e| e.file_name().parse().ok())
        .collect();
    for pid in pids {
        let line = c
            .read_small(&format!("/proc/{pid}/cmdline"), 4096)
            .await
            .unwrap_or_default();
        if line.replace('\0', " ").contains(words) {
            return true;
        }
    }
    false
}

async fn until(c: &SftpConnection, words: &str, there: bool) {
    let started = Instant::now();
    while running(c, words).await != there {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "{words}: still {}",
            if there { "not there" } else { "running" }
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// What already runs on the server ends the moment commands are turned off.
#[tokio::test(flavor = "multi_thread")]
async fn turning_commands_off_ends_what_runs() {
    if !enabled() {
        return;
    }
    let c = Arc::new(connect("cmd-kill").await);
    let looking = connect("cmd-kill-look").await;
    // a long listing of services (the command in front of it takes the place of a slow system)
    let listing = {
        let c = c.clone();
        tokio::spawn(async move { c.tasks_services_in("", "sleep 271; ").await })
    };
    until(&looking, "sleep 271", true).await;
    c.set_commands(false).await;
    assert!(listing.await.unwrap().is_none());
    until(&looking, "sleep 271", false).await;

    // the reading command of the task manager
    c.set_commands(true).await;
    assert!(c.tasks_sample(true).await.expect("sample").actions);
    until(&looking, "d256-ps", true).await;
    c.set_commands(false).await;
    until(&looking, "d256-ps", false).await;
    assert!(!c.tasks_sample(true).await.expect("sample").actions);
}
