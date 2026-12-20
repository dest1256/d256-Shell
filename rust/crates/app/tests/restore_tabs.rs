//! Remembered tabs (6(b) corrections): they are written while the program works, survive a lock, come back as grey tabs
//! that connect when shown, and the settings stay in the file for kinds this version does not have yet. No server needed:
//! the host of the test points at a closed port on this machine.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use d256_app::actions::Runner;
use d256_app::data::{Data, Job};
use d256_app::tabs::{LinkState, Page};
use d256_app::{Action, AppState};
use d256_core::registry::Layer;
use d256_core::vault::{KdfParams, Server};
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

fn server(id: &str) -> Server {
    Server {
        id: id.into(),
        name: format!("Host {id}"),
        host: "127.0.0.1".into(),
        port: 1,
        username: "tester".into(),
        password: String::new(),
        kind: "ssh".into(),
        initial_dir: None,
        ssh_extra_args: None,
        key_path: None,
        key_passphrase: String::new(),
        key_data: String::new(),
        created: 0,
        updated: 0,
    }
}

struct Rig {
    data: Data,
    runner: Runner,
    st: AppState,
}

fn rig(name: &str, restore: bool, saved: serde_json::Value) -> Rig {
    let dir = std::env::temp_dir().join(format!("d256-restore-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let dirs = d256_core::paths::prepare(dir).unwrap();
    let now = Instant::now();
    let kdf = KdfParams {
        m_cost_kib: 64,
        t_cost: 1,
        p_cost: 1,
    };
    let mut data = Data::open(dirs, kdf, now).unwrap();
    data.begin(Job::Create, Zeroizing::new("master-pass-1".to_owned()));
    while data.poll(now).is_none() {
        std::thread::sleep(Duration::from_millis(5));
    }
    {
        let v = data.vault_mut().unwrap();
        v.data.servers.push(server("a"));
        v.data.servers.push(server("b"));
        v.save().unwrap();
    }
    data.settings
        .set(&Layer::Global, "restore_tabs", json!(restore))
        .unwrap();
    data.settings.set(&Layer::Global, "saved_tabs", saved).unwrap();
    data.settings.save().unwrap();
    let runner = Runner::new(&data, Arc::new(|| {})).unwrap();
    Rig {
        data,
        runner,
        st: AppState::default(),
    }
}

fn saved(r: &Rig) -> Vec<serde_json::Value> {
    r.data.global().saved_tabs
}

#[test]
fn tabs_come_back_grey_and_the_shown_one_connects() {
    let mut r = rig(
        "back",
        true,
        json!([
            {"kind":"ssh","id":"a","title":"First"},
            {"kind":"ssh","id":"gone","title":"Deleted host"},
            {"kind":"ssh","id":"b","title":"Second","dir":"/srv","active":true},
        ]),
    );
    r.runner.restore(&mut r.st, &mut r.data);
    let titles: Vec<_> = r.st.tabs.list().iter().map(|t| t.title.as_str()).collect();
    assert_eq!(titles, ["Home", "First", "Second"], "the deleted host is skipped");
    assert!(matches!(r.st.tabs.list()[1].page, Page::Lazy(_)));
    let shown = r.st.tabs.active();
    assert_eq!(r.st.tabs.get(shown).unwrap().title, "Second");
    // the shown grey tab connects in the next tick, the other stays grey
    r.runner.tick(&mut r.st, &mut r.data);
    let t = r.st.tabs.get(shown).unwrap();
    let Page::Terminal(tt) = &t.page else {
        panic!("the shown tab should be a terminal now")
    };
    assert_eq!(
        tt.server.initial_dir.as_deref(),
        Some("/srv"),
        "the remembered folder is the start folder"
    );
    assert!(matches!(r.st.tabs.list()[1].page, Page::Lazy(_)));
    assert_eq!(r.st.tabs.list()[2].id, shown, "the place of the tab did not change");
}

#[test]
fn a_grey_tab_connects_by_the_button() {
    let mut r = rig("wake", true, json!([{"kind":"ssh","id":"a","title":"First"}]));
    r.runner.restore(&mut r.st, &mut r.data);
    let id = r.st.tabs.list()[1].id;
    r.st.actions.push(Action::Wake(id));
    r.runner.process(&mut r.st, &mut r.data);
    assert!(matches!(r.st.tabs.get(id).unwrap().page, Page::Terminal(_)));
    // the closed port: the connection fails, the tab stays with its failure page
    for _ in 0..400 {
        r.runner.tick(&mut r.st, &mut r.data);
        if let Page::Terminal(tt) = &r.st.tabs.get(id).unwrap().page
            && tt.link == LinkState::Failed
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the connection to a closed port should fail");
}

#[test]
fn changes_are_written_after_a_delay_and_a_lock_keeps_the_last_state() {
    let mut r = rig(
        "save",
        true,
        json!([
            {"kind":"ssh","id":"a","title":"First"},
            {"kind":"note","id":"n1","title":"A note of the old program"},
        ]),
    );
    r.runner.restore(&mut r.st, &mut r.data);
    r.st.tabs.activate(0);
    let id = r.st.tabs.list()[1].id;
    r.st.tabs.get_mut(id).unwrap().title = "Renamed".into();
    r.runner.tick(&mut r.st, &mut r.data);
    assert_eq!(saved(&r)[0]["title"], "First", "not written at once");
    assert!(r.runner.save_pending(Instant::now()).is_some());
    std::thread::sleep(Duration::from_millis(450));
    r.runner.tick(&mut r.st, &mut r.data);
    let s = saved(&r);
    assert_eq!(s[0]["title"], "Renamed");
    assert_eq!(
        s[1]["kind"], "note",
        "records of kinds not handled yet stay in the file"
    );

    // locking: the state is written at once, closing the tabs afterwards does not erase it
    r.st.tabs.get_mut(id).unwrap().title = "Before lock".into();
    r.runner.flush_saved(&r.st, &mut r.data);
    r.st.tabs.close_all();
    r.runner.tick(&mut r.st, &mut r.data);
    std::thread::sleep(Duration::from_millis(450));
    r.runner.tick(&mut r.st, &mut r.data);
    let s = saved(&r);
    assert_eq!(s[0]["title"], "Before lock");
    assert_eq!(s.len(), 2);
}

#[test]
fn without_restore_tabs_nothing_is_brought_back_and_the_record_is_erased() {
    let mut r = rig("off", false, json!([{"kind":"ssh","id":"a","title":"First"}]));
    r.runner.restore(&mut r.st, &mut r.data);
    assert_eq!(r.st.tabs.list().len(), 1);
    assert!(saved(&r).is_empty());
}
