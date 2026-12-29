//! The load monitor against a real Linux sshd: numbers come from /proc over SFTP, nothing is executed.
mod common;
use common::*;
use d256shell_core::sftp::SftpConnection;
use std::time::{Duration, Instant};

/// Does the kernel here tell the frequency of the processor? The test server shares it. x86 writes it into cpuinfo;
/// an ARM machine may have it in `cpufreq`, and a virtual one nowhere.
fn tells_mhz() -> bool {
    std::fs::read_to_string("/proc/cpuinfo").is_ok_and(|t| t.contains("cpu MHz"))
        || std::path::Path::new("/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq").exists()
}

#[tokio::test(flavor = "multi_thread")]
async fn samples_proc_files_over_sftp() {
    if !enabled() {
        return;
    }
    let d = tmp("mon1");
    let (i, _) = interaction(true, |_| None);
    let c = SftpConnection::connect(params("sshd-password", Some(PASS), &d.join("kh")), i)
        .await
        .expect("connect");
    let a = c.monitor_sample(true).await.expect("sample");
    assert!(a["cpu"][1].as_u64().unwrap() > 0, "{a}");
    assert!(!a["cores"].as_array().unwrap().is_empty());
    assert!(a["mem"]["total"].as_u64().unwrap() > 0);
    assert!(a["mem"]["available"].as_u64().unwrap() <= a["mem"]["total"].as_u64().unwrap());
    assert!(a["uptime"].as_f64().unwrap() > 0.0);
    assert!(a["load"]["procs"].as_u64().unwrap() > 0);
    assert!(a["net"]["rx"].is_u64());
    assert!(
        a["ifaces"].is_array()
            && a["cpu_mhz"].is_number() == tells_mhz()
            && a["mem"]["free"].is_u64(),
        "{a}"
    );
    assert!(a["info"]["devices"]["disks"].is_object(), "{a}");
    assert!(a["disks"].is_array(), "{a}"); // /proc/diskstats is read (the list may be empty on idle hosts)
    for d in a["disks"].as_array().unwrap() {
        assert_eq!(d["c"].as_array().unwrap().len(), 8);
    }
    assert!(a["info"]["hostname"].is_string(), "{a}");
    // the adapters, read from /sys and /proc: the only card of a container carries the default route
    let eth = a["nets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == "eth0")
        .unwrap_or_else(|| panic!("{a}"));
    assert_eq!(a["net_by"], "route", "{a}");
    assert_eq!(eth["counted"], true, "{eth}");
    assert_eq!(eth["auto_hidden"], false, "{eth}");
    assert_eq!(eth["kind"], "veth", "{eth}");
    assert!(!eth["ips"].as_array().unwrap().is_empty(), "{eth}");
    // counters grow between two samples
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let b = c.monitor_sample(false).await.unwrap();
    assert!(b["cpu"][1].as_u64().unwrap() >= a["cpu"][1].as_u64().unwrap());
    assert!(b.get("info").is_none() || b["info"].is_null());
    // a missing file is not an error
    assert!(c
        .read_small("/proc/definitely-not-there", 100)
        .await
        .is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn samples_reuse_open_files_and_read_only_what_is_wanted() {
    use d256shell_core::monitor::Want;
    if !enabled() {
        return;
    }
    let d = tmp("mon2");
    let (i, _) = interaction(true, |_| None);
    let c = SftpConnection::connect(params("sshd-password", Some(PASS), &d.join("kh")), i)
        .await
        .expect("connect");
    let all = c.monitor_sample(false).await.expect("first sample");
    let opened = c.monitor_opens().await;
    assert!((1..=7).contains(&opened), "{opened}");
    // later samples re-read the same open files: nothing is opened again, and the numbers still move
    let mut last = all["cpu"][1].as_u64().unwrap();
    for _ in 0..3 {
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        let s = c.monitor_sample(false).await.expect("sample");
        let now = s["cpu"][1].as_u64().unwrap();
        assert!(now > last, "the counters must grow: {last} -> {now}");
        last = now;
        assert!(s["mem"]["total"].as_u64().unwrap() > 0);
        assert_eq!(s["cpu_mhz"].is_number(), tells_mhz(), "{s}");
    }
    assert_eq!(
        c.monitor_opens().await,
        opened,
        "files must not be reopened"
    );
    // only the memory: the other parts are absent (their files are not read at all)
    let only_mem = Want::from_names(&["mem"]);
    let s = c
        .monitor_sample_for(false, only_mem)
        .await
        .expect("mem only");
    assert!(s["mem"]["total"].as_u64().unwrap() > 0);
    assert!(
        s["cpu"].is_null() && s["load"].is_null() && s["net"].is_null() && s["disks"].is_null()
    );
    assert!(s["uptime"].is_null());
    // only the network: the answer is not "unavailable"
    let s = c
        .monitor_sample_for(false, Want::from_names(&["net"]))
        .await
        .expect("net only");
    assert!(s["net"]["rx"].is_u64() && s["mem"].is_null());
}

// ------------------------------------------------------------------ video cards, with a made-up nvidia-smi and /sys

async fn put(c: &SftpConnection, path: &str, text: &str, mode: u32) {
    use tokio::io::AsyncWriteExt;
    let mut f = c.sftp.create(path.to_string()).await.expect("create");
    f.write_all(text.as_bytes()).await.expect("write");
    f.shutdown().await.expect("close");
    let attrs = russh_sftp::protocol::FileAttributes {
        permissions: Some(mode),
        ..russh_sftp::protocol::FileAttributes::empty()
    };
    c.sftp
        .set_metadata(path.to_string(), attrs)
        .await
        .expect("chmod");
}

async fn folder(c: &SftpConnection, path: &str) {
    let mut at = String::new();
    for part in path.split('/').filter(|p| !p.is_empty()) {
        at = format!("{at}/{part}");
        let _ = c.sftp.create_dir(at.clone()).await;
    }
}

async fn connect(dir: &str) -> SftpConnection {
    let d = tmp(dir);
    let (i, _) = interaction(true, |_| None);
    SftpConnection::connect(params("sshd-password", Some(PASS), &d.join("kh")), i)
        .await
        .expect("connect")
}

/// Is the process of this number still there (what `ps` would list)?
async fn alive(c: &SftpConnection, pid: &str) -> bool {
    c.read_small(&format!("/proc/{pid}/status"), 4096)
        .await
        .is_some_and(|s| !s.lines().any(|l| l.starts_with("State:\tZ")))
}

async fn gone(c: &SftpConnection, pid: &str) -> bool {
    for _ in 0..50 {
        if !alive(c, pid).await {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    false
}

/// A made-up machine under `base`: one NVIDIA and one AMD card, and programs that stand for nvidia-smi.
async fn made_up(c: &SftpConnection, base: &str) {
    let dev0 = format!("{base}/sys/class/drm/card0/device");
    let dev1 = format!("{base}/sys/class/drm/card1/device");
    let nv = format!("{base}/proc/driver/nvidia/gpus/0000:01:00.0");
    for d in [&dev0, &nv, &format!("{dev1}/hwmon/hwmon3")] {
        folder(c, d).await;
    }
    put(c, &format!("{dev0}/vendor"), "0x10de\n", 0o644).await;
    put(
        c,
        &format!("{nv}/information"),
        "Model: \t NVIDIA Test 24G\n",
        0o644,
    )
    .await;
    put(c, &format!("{dev1}/vendor"), "0x1002\n", 0o644).await;
    put(c, &format!("{dev1}/gpu_busy_percent"), "33\n", 0o644).await;
    put(
        c,
        &format!("{dev1}/hwmon/hwmon3/temp1_input"),
        "47000\n",
        0o644,
    )
    .await;
    let doc = "<nvidia_smi_log>\n<gpu id=\"0\">\n<product_name>NVIDIA Test 24G</product_name>\n<fb_memory_usage><total>24576 MiB</total><used>1024 MiB</used></fb_memory_usage>\n<utilization><gpu_util>55 %</gpu_util></utilization>\n<temperature><gpu_temp>61 C</gpu_temp></temperature>\n<processes><process_info><pid>77</pid><process_name>/usr/bin/ffmpeg</process_name><used_memory>512 MiB</used_memory></process_info></processes>\n</gpu>\n</nvidia_smi_log>\n";
    put(c, &format!("{base}/doc.xml"), doc, 0o644).await;
    let head = "#!/bin/sh\nd=$(dirname \"$0\")\necho $$ >> \"$0.pids\"\n";
    put(
        c,
        &format!("{base}/smi"),
        &format!("{head}while :; do cat \"$d/doc.xml\"; sleep 1; done\n"),
        0o755,
    )
    .await;
    put(
        c,
        &format!("{base}/smi-hangs"),
        &format!("{head}exec sleep 600\n"),
        0o755,
    )
    .await;
}

async fn pids(c: &SftpConnection, program: &str) -> Vec<String> {
    c.read_small(&format!("{program}.pids"), 4096)
        .await
        .unwrap_or_default()
        .split_whitespace()
        .map(str::to_string)
        .collect()
}

/// Samples until `ok`, at most for `secs`; every sample has to come quickly.
async fn until(
    c: &SftpConnection,
    secs: u64,
    ok: impl Fn(&serde_json::Value) -> bool,
) -> serde_json::Value {
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        let started = Instant::now();
        let v = c.monitor_sample(false).await.expect("sample");
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "a sample waited"
        );
        assert!(v["cpu"].is_array(), "{v}");
        if ok(&v) {
            return v;
        }
        assert!(Instant::now() < end, "{v}");
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn one_nvidia_smi_per_connection_and_it_ends_with_the_connection() {
    if !enabled() {
        return;
    }
    let c = connect("gpu1").await;
    let base = format!("{}/fake-gpu-one", c.home);
    made_up(&c, &base).await;
    let smi = format!("{base}/smi");
    let _ = c.sftp.remove_file(format!("{smi}.pids")).await;
    c.monitor_gpu_paths(&base, &smi).await;
    let v = until(&c, 15, |v| v["gpus"][0]["util"] == 55.0).await;
    assert_eq!(v["gpus"][0]["name"], "NVIDIA Test 24G");
    assert_eq!(v["gpus"][0]["vram_used"], 1024u64 << 20);
    assert_eq!(v["gpu_procs"][0]["name"], "ffmpeg");
    // the AMD card is read from /sys, with what can be read and nothing else
    assert_eq!(v["gpus"][1]["util"], 33.0, "{v}");
    assert_eq!(v["gpus"][1]["temp"], 47.0);
    assert!(v["gpus"][1]["power"].is_null() && v["gpus"][1]["vram_used"].is_null());
    for _ in 0..5 {
        c.monitor_sample(false).await.expect("sample");
    }
    let looking = connect("gpu1b").await;
    let started = pids(&looking, &smi).await;
    assert_eq!(started.len(), 1, "one process however many samples");
    assert!(alive(&looking, &started[0]).await);

    // the video cards are on no screen: a sample without them ends the program; the cards are still counted
    let without = d256shell_core::monitor::Want::from_names(&["cpu", "mem"]);
    let v = c.monitor_sample_for(false, without).await.expect("sample");
    assert!(v["gpus"].is_null() && v["gpu_cards"] == 2, "{v}");
    assert!(
        gone(&looking, &started[0]).await,
        "running with nobody looking"
    );
    // looked at again: another one; told that the screen is gone: that one ends as well
    until(&c, 15, |v| v["gpus"][0]["util"] == 55.0).await;
    let again = pids(&looking, &smi).await.pop().expect("started again");
    assert_ne!(again, started[0]);
    c.monitor_gpu_stop().await;
    assert!(gone(&looking, &again).await, "running after the stop");
    until(&c, 15, |v| v["gpus"][0]["util"] == 55.0).await;
    let last = pids(&looking, &smi).await.pop().expect("started again");

    c.close().await; // the tab is closed
    assert!(gone(&looking, &last).await, "still running after the close");

    // the connection is lost without a goodbye
    let c = connect("gpu1c").await;
    c.monitor_gpu_paths(&base, &smi).await;
    until(&c, 15, |v| v["gpus"][0]["util"] == 55.0).await;
    let second = pids(&looking, &smi).await.pop().expect("started");
    drop(c);
    assert!(
        gone(&looking, &second).await,
        "still running after the loss"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_nvidia_smi_that_hangs_or_is_missing_holds_nothing_up() {
    if !enabled() {
        return;
    }
    let c = connect("gpu2").await;
    let base = format!("{}/fake-gpu-two", c.home);
    made_up(&c, &base).await;
    let smi = format!("{base}/smi-hangs");
    let _ = c.sftp.remove_file(format!("{smi}.pids")).await;
    c.monitor_gpu_paths(&base, &smi).await;
    // listed at once, without figures; after a while the reason is said
    let v = until(&c, 5, |v| {
        v["gpus"].as_array().is_some_and(|g| g.len() == 2)
    })
    .await;
    assert!(
        v["gpus"][0]["util"].is_null() && v["why"]["gpu"].is_null(),
        "{v}"
    );
    let v = until(&c, 25, |v| v["why"]["gpu"] == "silent").await;
    assert_eq!(v["gpus"][0]["name"], "NVIDIA Test 24G");
    let started = pids(&c, &smi).await;
    assert_eq!(started.len(), 1, "a hung program is not started again");
    // hidden and shown again: the hung one is ended, and another one is not started at once
    c.monitor_gpu_stop().await;
    let v = c.monitor_sample(false).await.expect("sample");
    assert_eq!(v["why"]["gpu"], "silent", "{v}");
    assert_eq!(pids(&c, &smi).await.len(), 1);

    let other = connect("gpu2b").await;
    other.monitor_gpu_paths(&base, "/nowhere/nvidia-smi").await;
    until(&other, 10, |v| v["why"]["gpu"] == "no_program").await;
    assert!(gone(&other, &started[0]).await);
    c.close().await;
}

// ------------------------------------------------------------------ disk counters

/// Bytes written by the physical disks since the server started, as the monitor counts them.
fn written(io: &serde_json::Value) -> u64 {
    io["disks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["p"].as_bool().unwrap())
        .map(|d| d["w"].as_u64().unwrap() * io["unit"].as_u64().unwrap())
        .sum()
}

#[tokio::test(flavor = "multi_thread")]
async fn disk_counters_follow_a_known_write_and_go_on_after_a_reconnect() {
    use tokio::io::AsyncWriteExt;
    if !enabled() {
        return;
    }
    const MIB: u64 = 1024 * 1024;
    const SIZE: u64 = 256 * MIB;
    let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").expect("boot_id");
    let c = connect("mon-io").await;
    let path = "/home/tester/d256-io-test.bin";
    let chunk = vec![0x5au8; MIB as usize];
    // the disks of the test machine also write what others left behind: a try disturbed by that is repeated
    let mut seen = Vec::new();
    for _ in 0..4 {
        // what is still waiting to be written goes out first
        let _ = std::process::Command::new("sync").status();
        tokio::time::sleep(Duration::from_secs(2)).await;
        let before = c.disk_io().await.expect("counters");
        assert_eq!(before["boot"].as_str(), Some(boot.trim()), "{before}");
        assert_eq!(before["unit"], 512);
        let mut f = c.sftp.create(path.to_string()).await.expect("create");
        for _ in 0..SIZE / MIB {
            f.write_all(&chunk).await.expect("write");
        }
        f.sync_all().await.expect("fsync");
        f.shutdown().await.expect("close");
        let after = c.disk_io().await.expect("counters");
        let delta = written(&after) - written(&before);
        c.sftp.remove_file(path.to_string()).await.expect("remove");
        seen.push(delta / MIB);
        // all of it, and not much more (the journal of the file system)
        if (SIZE..=SIZE * 3 / 2).contains(&delta) {
            break;
        }
    }
    let last = *seen.last().unwrap();
    assert!(
        (SIZE / MIB..=SIZE * 3 / 2 / MIB).contains(&last),
        "written by the disks, MiB, try by try: {seen:?} (asked: {})",
        SIZE / MIB
    );
    eprintln!(
        "written by the disks, MiB, try by try: {seen:?} (asked: {})",
        SIZE / MIB
    );
    // a new connection reads the same counters of the same start of the server
    let a = c.disk_io().await.expect("counters");
    c.close().await;
    let b = connect("mon-io2").await.disk_io().await.expect("counters");
    assert_eq!(a["boot"], b["boot"]);
    assert!(written(&b) >= written(&a), "{a} {b}");
}
