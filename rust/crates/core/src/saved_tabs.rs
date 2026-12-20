//! The tabs of the last run (`saved_tabs` of `settings.json`, `restore_tabs`): written down while the program works and
//! brought back after the vault is unlocked. Same records as the old UI (`SavedTab` of shell.ts): nothing secret, a server
//! id, a title, folders and file names. Pure logic: the window and the connections are in the app crate.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Kind of the records this version brings back. Others (`sftp`, `note`, `script`, `run`) are kept in the file untouched
/// until the stages that have those tabs (7 and 8).
pub const KIND_SSH: &str = "ssh";

/// One remembered tab.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTab {
    /// `ssh`, `sftp`, `note`, `script` or `run`.
    pub kind: String,
    /// Server id (ssh, sftp), note id or script id.
    #[serde(default)]
    pub id: String,
    /// Title of the tab (the user may have renamed it).
    #[serde(default)]
    pub title: String,
    /// Folder on the server the shell was started in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
    /// Local folder of the SFTP manager.
    #[serde(default, rename = "localDir", skip_serializing_if = "Option::is_none")]
    pub local_dir: Option<String>,
    /// Open files (editor tabs): names, or `{side, path}` of the manager.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Value>,
    /// The tab that was shown.
    #[serde(default)]
    pub active: bool,
}

impl SavedTab {
    /// A record of a terminal tab.
    pub fn ssh(server_id: &str, title: &str, active: bool) -> Self {
        Self {
            kind: KIND_SSH.into(),
            id: server_id.into(),
            title: title.into(),
            active,
            ..Self::default()
        }
    }
}

/// The records of `saved_tabs` that can be read (broken ones are skipped).
pub fn parse(list: &[Value]) -> Vec<SavedTab> {
    list.iter()
        .filter_map(|v| serde_json::from_value::<SavedTab>(v.clone()).ok())
        .collect()
}

/// What to write: our tabs in order, then the records of the kinds this version does not have yet, as they were.
pub fn merge(ours: &[SavedTab], previous: &[Value]) -> Vec<Value> {
    let mut out: Vec<Value> = ours.iter().filter_map(|t| serde_json::to_value(t).ok()).collect();
    out.extend(
        previous
            .iter()
            .filter(|v| v.get("kind").and_then(Value::as_str).is_some_and(|k| k != KIND_SSH))
            .cloned(),
    );
    out
}

/// The terminal records to bring back: only for servers that still exist, at most one is `active`.
pub fn plan(list: &[Value], server_exists: impl Fn(&str) -> bool) -> Vec<SavedTab> {
    let mut seen_active = false;
    parse(list)
        .into_iter()
        .filter(|t| t.kind == KIND_SSH && server_exists(&t.id))
        .map(|mut t| {
            if t.active {
                if seen_active {
                    t.active = false;
                }
                seen_active = true;
            }
            t
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn records_of_the_old_program_are_read() {
        let list = vec![
            json!({"kind":"ssh","id":"a","title":"Web","dir":"/srv","files":["x.txt"],"active":true}),
            json!({"kind":"sftp","id":"b","title":"Files","dir":"/","localDir":"C:/x","files":[]}),
            json!(5),
            json!({"id":"no kind"}),
        ];
        let p = parse(&list);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].dir.as_deref(), Some("/srv"));
        assert!(p[0].active);
        assert_eq!(p[1].local_dir.as_deref(), Some("C:/x"));
    }

    #[test]
    fn the_written_record_has_the_keys_of_the_old_one() {
        let mut t = SavedTab::ssh("a", "Web", true);
        t.dir = Some("/srv".into());
        let v = serde_json::to_value(&t).unwrap();
        assert_eq!(
            v,
            json!({"kind":"ssh","id":"a","title":"Web","dir":"/srv","active":true})
        );
    }

    #[test]
    fn other_kinds_survive_a_save_and_old_terminals_are_replaced() {
        let prev = vec![
            json!({"kind":"ssh","id":"old","title":"Gone"}),
            json!({"kind":"note","id":"n1","title":"N"}),
            json!({"kind":"run","id":"s1","title":"R"}),
        ];
        let out = merge(&[SavedTab::ssh("a", "Web", false)], &prev);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0]["id"], "a");
        assert_eq!(out[1]["kind"], "note");
        assert_eq!(out[2]["kind"], "run");
    }

    #[test]
    fn the_plan_skips_unknown_servers_other_kinds_and_a_second_active_tab() {
        let list = vec![
            json!({"kind":"ssh","id":"a","title":"A","active":true}),
            json!({"kind":"ssh","id":"gone","title":"G"}),
            json!({"kind":"note","id":"n"}),
            json!({"kind":"ssh","id":"b","title":"B","active":true}),
        ];
        let p = plan(&list, |id| id != "gone");
        assert_eq!(p.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert!(p[0].active && !p[1].active);
    }
}
