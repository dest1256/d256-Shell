//! Export and import of saved servers through one encrypted file. The file has the layout and the cryptography of the
//! vault with a signature of its own and a password of its own; the vault format does not change. Private keys (and
//! their passphrases) go into the file only when the user asked for that.
use crate::vault::{Folder, Server, VaultData};
use std::collections::BTreeMap;

pub const MAGIC: &[u8; 4] = b"SHPX";
/// File name extension of an export.
pub const EXTENSION: &str = "d256x";

/// What to do with a server of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Skip,
    /// Take the entry of the file in place of the matching one.
    Replace,
    /// Add it as a second entry.
    Both,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Done {
    pub added: usize,
    pub replaced: usize,
    pub skipped: usize,
}

/// The same account on the same server.
pub fn same(a: &Server, b: &Server) -> bool {
    a.kind == b.kind
        && a.port == b.port
        && a.username == b.username
        && a.host.eq_ignore_ascii_case(&b.host)
}

/// The chosen servers, with the folders they are in.
pub fn select(data: &VaultData, ids: &[String], with_keys: bool) -> VaultData {
    let mut out = VaultData::default();
    for s in data.servers.iter().filter(|s| ids.contains(&s.id)) {
        let mut s = s.clone();
        if !with_keys {
            zeroize::Zeroize::zeroize(&mut s.key_data);
            zeroize::Zeroize::zeroize(&mut s.key_passphrase);
        }
        let key = format!("server:{}", s.id);
        if let Some(folder) = data.placement.get(&key) {
            let mut at = Some(folder.clone());
            while let Some(id) = at {
                let Some(f) = data.folders.iter().find(|f| f.id == id) else {
                    break;
                };
                if out.folders.iter().any(|x| x.id == f.id) {
                    break;
                }
                out.folders.push(f.clone());
                at = f.parent.clone();
            }
            out.placement.insert(key, folder.clone());
        }
        out.servers.push(s);
    }
    out
}

/// The folder of `data` that stands for folder `id` of the file: same name in the same place, made when missing.
fn folder_here(
    data: &mut VaultData,
    from: &VaultData,
    id: &str,
    made: &mut BTreeMap<String, String>,
    new_id: &mut dyn FnMut() -> String,
    depth: usize,
) -> Option<String> {
    if let Some(x) = made.get(id) {
        return Some(x.clone());
    }
    let f = from.folders.iter().find(|f| f.id == id)?;
    let parent = match &f.parent {
        Some(p) if depth < 32 => folder_here(data, from, p, made, new_id, depth + 1),
        _ => None,
    };
    let here = match data
        .folders
        .iter()
        .find(|x| x.name == f.name && x.parent == parent)
    {
        Some(x) => x.id.clone(),
        None => {
            let id = new_id();
            data.folders.push(Folder {
                id: id.clone(),
                name: f.name.clone(),
                parent,
            });
            id
        }
    };
    made.insert(id.to_string(), here.clone());
    Some(here)
}

/// Put the servers of the file into `data`. A server without a choice is added when nothing matches it and left out
/// when something does (nothing is overwritten by silence).
pub fn apply(
    data: &mut VaultData,
    from: &VaultData,
    choices: &BTreeMap<String, Choice>,
    copy_mark: &str,
    now: u64,
    new_id: &mut dyn FnMut() -> String,
) -> Done {
    let mut done = Done::default();
    let mut made = BTreeMap::new();
    // matches are looked for among what was there before this import
    let before = data.servers.len();
    for s in &from.servers {
        let existing = data.servers[..before].iter().position(|x| same(x, s));
        let choice = choices.get(&s.id).copied();
        if choice == Some(Choice::Skip) || (existing.is_some() && choice.is_none()) {
            done.skipped += 1;
            continue;
        }
        let mut n = s.clone();
        n.updated = now;
        let place = from
            .placement
            .get(&format!("server:{}", s.id))
            .and_then(|f| folder_here(data, from, f, &mut made, new_id, 0));
        match existing {
            Some(i) if choice == Some(Choice::Replace) => {
                let old = &data.servers[i];
                n.id = old.id.clone();
                n.created = old.created;
                // a file exported without keys does not take a stored key away
                if n.key_data.is_empty() && n.key_path.is_none() {
                    n.key_data = old.key_data.clone();
                    n.key_passphrase = old.key_passphrase.clone();
                    n.key_path = old.key_path.clone();
                }
                if n.password.is_empty() {
                    n.password = old.password.clone();
                }
                data.servers[i] = n.clone();
                done.replaced += 1;
            }
            _ => {
                if existing.is_some() && !copy_mark.is_empty() {
                    n.name = format!("{} {copy_mark}", n.name);
                }
                if data.servers.iter().any(|x| x.id == n.id) {
                    n.id = new_id();
                }
                data.servers.push(n.clone());
                done.added += 1;
            }
        }
        if let Some(folder) = place {
            data.placement.insert(format!("server:{}", n.id), folder);
        }
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::{KdfParams, Vault};

    fn server(id: &str, name: &str, host: &str, password: &str) -> Server {
        serde_json::from_value(serde_json::json!({
            "id": id, "name": name, "host": host, "port": 22, "username": "u", "password": password,
            "key_data": "PRIVATE-KEY-TEXT", "key_passphrase": "phrase", "created": 1, "updated": 1,
        }))
        .unwrap()
    }

    fn data() -> VaultData {
        let mut d = VaultData {
            servers: vec![
                server("a", "one", "one.example", "p1"),
                server("b", "two", "two.example", "p2"),
            ],
            folders: vec![
                Folder {
                    id: "f1".into(),
                    name: "Work".into(),
                    parent: None,
                },
                Folder {
                    id: "f2".into(),
                    name: "Web".into(),
                    parent: Some("f1".into()),
                },
            ],
            ..Default::default()
        };
        d.placement.insert("server:b".into(), "f2".into());
        d
    }

    fn ids() -> impl FnMut() -> String {
        let mut n = 0;
        move || {
            n += 1;
            format!("new{n}")
        }
    }

    const FAST: KdfParams = KdfParams {
        m_cost_kib: 8,
        t_cost: 1,
        p_cost: 1,
    };

    #[test]
    fn keys_are_left_out_unless_asked_and_only_the_chosen_servers_go() {
        let d = data();
        let x = select(&d, &["b".to_string()], false);
        assert_eq!(x.servers.len(), 1);
        assert_eq!(x.servers[0].password, "p2");
        assert!(x.servers[0].key_data.is_empty() && x.servers[0].key_passphrase.is_empty());
        assert_eq!(x.folders.len(), 2, "the folder and its parent");
        let bytes = Vault::seal(MAGIC, &x, "export-password", FAST).unwrap();
        for secret in [&b"PRIVATE-KEY-TEXT"[..], b"p2", b"two.example"] {
            assert!(!bytes.windows(secret.len()).any(|w| w == secret) || secret.len() < 3);
        }
        assert_eq!(&bytes[..4], MAGIC);
        assert!(Vault::unseal(MAGIC, &bytes, "wrong-password").is_err());
        assert_eq!(Vault::unseal(MAGIC, &bytes, "export-password").unwrap(), x);
        let with = select(&d, &["a".to_string()], true);
        assert_eq!(with.servers[0].key_data, "PRIVATE-KEY-TEXT");
    }

    #[test]
    fn duplicates_are_skipped_replaced_or_kept_twice() {
        let from = select(&data(), &["a".to_string(), "b".to_string()], false);
        // an empty vault: everything is added, the folders are made
        let mut empty = VaultData::default();
        let done = apply(&mut empty, &from, &BTreeMap::new(), "(PC)", 5, &mut ids());
        assert_eq!((done.added, done.replaced, done.skipped), (2, 0, 0));
        assert_eq!(empty.folders.len(), 2);
        assert_eq!(empty.folders[1].parent, Some(empty.folders[0].id.clone()));
        // the same again without choices: nothing changes
        let before = empty.clone();
        let done = apply(&mut empty, &from, &BTreeMap::new(), "(PC)", 6, &mut ids());
        assert_eq!((done.added, done.replaced, done.skipped), (0, 0, 2));
        assert_eq!(empty, before);
        // replace keeps the id and the stored key; both adds a marked copy with an id of its own
        let mut mine = data();
        mine.servers[0].password = "old".into();
        let choices = BTreeMap::from([("a".into(), Choice::Replace), ("b".into(), Choice::Both)]);
        let done = apply(&mut mine, &from, &choices, "(PC)", 7, &mut ids());
        assert_eq!((done.added, done.replaced, done.skipped), (1, 1, 0));
        assert_eq!(mine.servers[0].id, "a");
        assert_eq!(mine.servers[0].password, "p1");
        assert_eq!(mine.servers[0].key_data, "PRIVATE-KEY-TEXT");
        assert_eq!(mine.servers[2].name, "two (PC)");
        assert_ne!(mine.servers[2].id, "b");
        assert_eq!(mine.folders.len(), 2, "existing folders are reused");
    }
}
