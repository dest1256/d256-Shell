//! Helpers shared by the terminal tests (docker servers, unix) and the Windows tests: a service on a throw-away data
//! folder, connect like the UI does (host key accepted, further prompts answered), and a terminal that collects output.
#![allow(dead_code)]
use super::common::*;
use base64ct::{Base64, Encoding};
use d256shell_core::paths;
use d256shell_core::service::Service;
use d256shell_core::terminal::session::ReadResult;
use d256shell_core::vault::KdfParams;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

pub const ASKPASS_EXE: &str = env!("CARGO_BIN_EXE_d256shell-devbridge");

pub fn service(name: &str, exe: &str) -> Arc<Service> {
    let dirs = paths::prepare(tmp(name)).unwrap();
    let svc = Service::with_kdf(
        dirs,
        KdfParams {
            m_cost_kib: 64,
            t_cost: 1,
            p_cost: 1,
        },
    )
    .with_askpass_exe(PathBuf::from(exe));
    svc.call("create_vault", json!({"master": "long-enough-pw"}))
        .unwrap();
    // D256_OLD_SSH=<path of an old OpenSSH client>: every terminal of the run uses it (scripts/oldssh.sh builds 8.2 and 7.9)
    if let Some(old) = std::env::var_os("D256_OLD_SSH") {
        svc.call("set_settings", json!({"ssh_path": old.to_string_lossy()}))
            .unwrap();
    }
    // The scenarios below are about the terminal: files and monitor stay on the built-in client and processes do not
    // share a login, unless a test says otherwise (stage D2/D3 tests do).
    svc.call(
        "set_settings",
        json!({"sftp_engine": "builtin", "monitor_engine": "builtin", "ssh_multiplex": false}),
    )
    .unwrap();
    Arc::new(svc)
}

pub fn add_server(svc: &Service, host: &str, password: &str) -> String {
    svc.call(
        "save_server",
        json!({"name": host, "host": host, "port": 22, "username": USER, "password": password}),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

/// Connect like the UI does: trust the host key, answer further prompts with `answer`.
pub fn connect(
    svc: &Arc<Service>,
    server_id: &str,
    answer: impl Fn(&Value) -> Option<String>,
) -> String {
    connect_full(svc, server_id, answer)["session_id"]
        .as_str()
        .unwrap()
        .to_string()
}

pub fn connect_full(
    svc: &Arc<Service>,
    server_id: &str,
    answer: impl Fn(&Value) -> Option<String>,
) -> Value {
    let attempt = format!("att-{}", server_id);
    let s2 = svc.clone();
    let (id, at) = (server_id.to_string(), attempt.clone());
    let h = thread::spawn(move || s2.call("connect", json!({"server_id": id, "attempt": at})));
    let t = Instant::now();
    while !h.is_finished() {
        assert!(t.elapsed() < Duration::from_secs(30), "connect hangs");
        for p in svc
            .call("poll_prompts", json!({"attempt": attempt}))
            .unwrap()
            .as_array()
            .unwrap()
        {
            let id = p["id"].clone();
            if p["kind"] == "host_key" {
                svc.call("answer_prompt", json!({"id": id, "accept": true}))
                    .unwrap();
            } else {
                match answer(p) {
                    Some(v) => svc
                        .call("answer_prompt", json!({"id": id, "value": v}))
                        .unwrap(),
                    None => svc.call("answer_prompt", json!({"id": id})).unwrap(),
                };
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    let r = h
        .join()
        .unwrap()
        .unwrap_or_else(|e| panic!("connect failed: {e:?}"));
    r
}

pub struct Term {
    pub svc: Arc<Service>,
    pub id: String,
    pub out: Vec<u8>,
    pub exit: Option<i32>,
}

impl Term {
    pub fn open(svc: &Arc<Service>, session: &str) -> (Term, Value) {
        let r = svc
            .call(
                "term_open",
                json!({"session_id": session, "cols": 100, "rows": 30}),
            )
            .unwrap();
        let id = r["term_id"].as_str().unwrap().to_string();
        (
            Term {
                svc: svc.clone(),
                id,
                out: Vec::new(),
                exit: None,
            },
            r,
        )
    }

    pub fn pump(&mut self, wait: Duration) {
        match self.svc.term_read_raw(&self.id, wait) {
            Ok(ReadResult::Data(d)) => self.out.extend(d),
            Ok(ReadResult::Exited(c)) => self.exit = Some(c),
            _ => {}
        }
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.out).into_owned()
    }

    /// Wait until the output contains `needle` (searching only output received after `from`).
    pub fn expect(&mut self, needle: &str, from: usize, timeout: Duration) -> usize {
        let t = Instant::now();
        loop {
            let s = String::from_utf8_lossy(&self.out[from.min(self.out.len())..]).into_owned();
            if let Some(i) = s.find(needle) {
                return from + i + needle.len();
            }
            assert!(
                self.exit.is_none(),
                "terminal exited ({:?}) while waiting for {needle:?}. Output:\n{}",
                self.exit,
                self.text()
            );
            assert!(
                t.elapsed() < timeout,
                "timeout waiting for {needle:?}. Output:\n{}",
                self.text()
            );
            self.pump(Duration::from_millis(100));
        }
    }

    pub fn send(&self, s: &str) {
        self.svc
            .call(
                "term_write",
                json!({"term_id": self.id, "data_b64": Base64::encode_string(s.as_bytes())}),
            )
            .unwrap();
    }

    pub fn wait_exit(&mut self, timeout: Duration) -> i32 {
        let t = Instant::now();
        while self.exit.is_none() {
            assert!(t.elapsed() < timeout, "no exit. Output:\n{}", self.text());
            self.pump(Duration::from_millis(100));
        }
        self.exit.unwrap()
    }
}

pub const READY: &str = "$ ";
pub const T: Duration = Duration::from_secs(30);

pub fn login(svc: &Arc<Service>, host: &str, pw: &str) -> Term {
    let sid = add_server(svc, host, pw);
    let session = connect(svc, &sid, |_| None);
    let (mut t, _) = Term::open(svc, &session);
    t.expect(READY, 0, T);
    t
}
