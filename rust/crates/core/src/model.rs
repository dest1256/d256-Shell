//! The tree of the user's items (6(a)): folders that nest, and in them servers, local shell profiles, scripts and notes.
//! Built from the existing `vault.bin` content ([`VaultData`]) without changing it: the data format is the one of the old
//! version (`DATA_FORMATS.md` section 3). Ordering follows `ui/src/folders.ts`: folders by name (case-insensitive, digits as
//! numbers), items by kind and then by name.

use crate::registry::Ctx;
use crate::vault::VaultData;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashSet};

/// What an item of the tree is (the prefix of a `placement` key).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ItemKind {
    /// A note.
    Note,
    /// A local shell profile (kept in `settings.json`, `shell_profiles`).
    Profile,
    /// A script.
    Script,
    /// A server (SSH or SFTP-only).
    Server,
}

impl ItemKind {
    /// The prefix in `placement` keys.
    pub fn prefix(self) -> &'static str {
        match self {
            ItemKind::Note => "note",
            ItemKind::Profile => "profile",
            ItemKind::Script => "script",
            ItemKind::Server => "server",
        }
    }

    /// The `placement` key of item `id`.
    pub fn key(self, id: &str) -> String {
        format!("{}:{id}", self.prefix())
    }
}

/// One item (no secrets: names and ids only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// Kind.
    pub kind: ItemKind,
    /// Id (for scripts: the name, they have no other id).
    pub id: String,
    /// Shown name.
    pub name: String,
    /// A server of the SFTP kind (files only).
    pub sftp_only: bool,
}

/// A folder with what it holds.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FolderNode {
    /// Id.
    pub id: String,
    /// Name.
    pub name: String,
    /// Subfolders.
    pub folders: Vec<FolderNode>,
    /// Items directly in it.
    pub items: Vec<Item>,
}

/// The whole tree: the top level is a folder without id.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Tree {
    /// Top-level folders.
    pub folders: Vec<FolderNode>,
    /// Items that are in no folder.
    pub items: Vec<Item>,
}

/// Compare names like `localeCompare(b, undefined, {numeric: true, sensitivity: 'base'})`: case-insensitive, runs of
/// digits compare as numbers.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let (mut n, mut m) = (String::new(), String::new());
                while let Some(&c) = x.peek().filter(|c| c.is_ascii_digit()) {
                    n.push(c);
                    x.next();
                }
                while let Some(&c) = y.peek().filter(|c| c.is_ascii_digit()) {
                    m.push(c);
                    y.next();
                }
                let (n, m) = (n.trim_start_matches('0'), m.trim_start_matches('0'));
                let o = n.len().cmp(&m.len()).then_with(|| n.cmp(m));
                if o != Ordering::Equal {
                    return o;
                }
            }
            (Some(c), Some(d)) => {
                let (c, d) = (
                    c.to_lowercase().next().unwrap_or(c),
                    d.to_lowercase().next().unwrap_or(d),
                );
                if c != d {
                    return c.cmp(&d);
                }
                x.next();
                y.next();
            }
        }
    }
}

/// Folder ids that really are folders and whose chain of parents ends at the top (a folder whose parent is missing or that
/// is part of a cycle is shown at the top: a damaged file must still open). Returns id -> effective parent.
fn effective_parents(data: &VaultData) -> BTreeMap<&str, Option<&str>> {
    let by_id: BTreeMap<&str, Option<&str>> = data
        .folders
        .iter()
        .map(|f| (f.id.as_str(), f.parent.as_deref()))
        .collect();
    let mut out = BTreeMap::new();
    for (&id, &parent) in &by_id {
        // walk up: reaching the top is fine, a missing parent or a repeat is not
        let mut seen = HashSet::from([id]);
        let mut cur = parent;
        let mut ok = true;
        while let Some(p) = cur {
            if !by_id.contains_key(p) || !seen.insert(p) {
                ok = false;
                break;
            }
            cur = by_id.get(p).copied().flatten();
        }
        out.insert(id, if ok { parent } else { None });
    }
    out
}

/// Folder ids from the outermost to the innermost folder that contains `folder` (including it). Empty for an unknown id.
/// Safe against loops in a damaged file.
pub fn folder_chain(data: &VaultData, folder: &str) -> Vec<String> {
    let parents = effective_parents(data);
    let mut chain = Vec::new();
    let mut cur = parents.get_key_value(folder).map(|(k, _)| *k);
    while let Some(id) = cur {
        chain.push(id.to_owned());
        cur = parents.get(id).copied().flatten();
    }
    chain.reverse();
    chain
}

/// The settings context of a server: the folders it is in and the server itself.
pub fn ctx_for_server(data: &VaultData, server_id: &str) -> Ctx {
    let folders = data
        .placement
        .get(&ItemKind::Server.key(server_id))
        .map(|f| folder_chain(data, f))
        .unwrap_or_default();
    Ctx {
        folders,
        host: Some(server_id.to_owned()),
    }
}

/// The settings context of a folder (for the settings screen of a folder).
pub fn ctx_for_folder(data: &VaultData, folder_id: &str) -> Ctx {
    Ctx {
        folders: folder_chain(data, folder_id),
        host: None,
    }
}

impl Tree {
    /// Build the tree. `profiles` are `(id, name)` of the local shell profiles (they are not in the vault).
    pub fn build(data: &VaultData, profiles: &[(String, String)]) -> Tree {
        let parents = effective_parents(data);
        let mut items: Vec<Item> = Vec::new();
        items.extend(data.servers.iter().map(|s| Item {
            kind: ItemKind::Server,
            id: s.id.clone(),
            name: s.name.clone(),
            sftp_only: s.kind == "sftp",
        }));
        items.extend(profiles.iter().map(|(id, name)| Item {
            kind: ItemKind::Profile,
            id: id.clone(),
            name: name.clone(),
            sftp_only: false,
        }));
        items.extend(data.scripts.iter().map(|s| Item {
            kind: ItemKind::Script,
            id: s.name.clone(),
            name: s.name.clone(),
            sftp_only: false,
        }));
        items.extend(data.notes.iter().map(|n| Item {
            kind: ItemKind::Note,
            id: n.id.clone(),
            name: n.title.clone(),
            sftp_only: false,
        }));
        items.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| natural_cmp(&a.name, &b.name)));

        let mut in_folder: BTreeMap<&str, Vec<Item>> = BTreeMap::new();
        let mut top = Vec::new();
        for it in items {
            match data.placement.get(&it.kind.key(&it.id)) {
                Some(f) if parents.contains_key(f.as_str()) => {
                    // keys of a BTreeMap borrow from `parents`: look the folder up by its stored id
                    if let Some((k, _)) = parents.get_key_value(f.as_str()) {
                        in_folder.entry(k).or_default().push(it);
                    }
                }
                _ => top.push(it),
            }
        }
        fn node(
            id: &str,
            data: &VaultData,
            parents: &BTreeMap<&str, Option<&str>>,
            in_folder: &mut BTreeMap<&str, Vec<Item>>,
        ) -> FolderNode {
            let name = data
                .folders
                .iter()
                .find(|f| f.id == id)
                .map(|f| f.name.clone())
                .unwrap_or_default();
            FolderNode {
                id: id.to_owned(),
                name,
                folders: kids(Some(id), data, parents, in_folder),
                items: in_folder.remove(id).unwrap_or_default(),
            }
        }
        fn kids(
            parent: Option<&str>,
            data: &VaultData,
            parents: &BTreeMap<&str, Option<&str>>,
            in_folder: &mut BTreeMap<&str, Vec<Item>>,
        ) -> Vec<FolderNode> {
            let mut ids: Vec<&str> = data
                .folders
                .iter()
                .map(|f| f.id.as_str())
                .filter(|id| parents.get(id).copied().flatten() == parent)
                .collect();
            ids.sort_by(|a, b| {
                let name = |id: &str| data.folders.iter().find(|f| f.id == id).map_or("", |f| f.name.as_str());
                natural_cmp(name(a), name(b)).then_with(|| a.cmp(b))
            });
            ids.dedup();
            ids.into_iter().map(|id| node(id, data, parents, in_folder)).collect()
        }
        let folders = kids(None, data, &parents, &mut in_folder);
        Tree { folders, items: top }
    }

    /// Number of items of one kind in the whole tree.
    pub fn count(&self, kind: ItemKind) -> usize {
        fn walk(f: &FolderNode, kind: ItemKind) -> usize {
            f.items.iter().filter(|i| i.kind == kind).count() + f.folders.iter().map(|c| walk(c, kind)).sum::<usize>()
        }
        self.items.iter().filter(|i| i.kind == kind).count() + self.folders.iter().map(|f| walk(f, kind)).sum::<usize>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::{Folder, Note, Server, VaultScript};

    fn server(id: &str, name: &str, kind: &str) -> Server {
        Server {
            id: id.into(),
            name: name.into(),
            host: "h".into(),
            port: 22,
            username: "u".into(),
            password: String::new(),
            kind: kind.into(),
            initial_dir: None,
            ssh_extra_args: None,
            key_path: None,
            key_passphrase: String::new(),
            key_data: String::new(),
            created: 0,
            updated: 0,
        }
    }

    fn folder(id: &str, name: &str, parent: Option<&str>) -> Folder {
        Folder {
            id: id.into(),
            name: name.into(),
            parent: parent.map(str::to_owned),
        }
    }

    fn data() -> VaultData {
        let mut d = VaultData {
            servers: vec![
                server("s1", "web 10", "ssh"),
                server("s2", "Web 2", "ssh"),
                server("s3", "files", "sftp"),
            ],
            folders: vec![
                folder("f1", "Prod", None),
                folder("f2", "eu", Some("f1")),
                folder("f3", "Archive", None),
            ],
            ..VaultData::default()
        };
        d.placement.insert("server:s1".into(), "f2".into());
        d.placement.insert("server:s3".into(), "f1".into());
        d.notes = vec![Note {
            id: "n1".into(),
            title: "todo".into(),
            text: "x".into(),
            created: 0,
            updated: 0,
        }];
        d.scripts = vec![VaultScript::new("deploy.sh".into(), b"#!/bin/sh\n", 0)];
        d.placement.insert("script:deploy.sh".into(), "f3".into());
        d
    }

    #[test]
    fn natural_order() {
        assert_eq!(natural_cmp("web 2", "web 10"), Ordering::Less);
        assert_eq!(natural_cmp("Web", "web"), Ordering::Equal);
        assert_eq!(natural_cmp("a", "B"), Ordering::Less);
        assert_eq!(natural_cmp("a01", "a1"), Ordering::Equal);
        assert_eq!(natural_cmp("", "a"), Ordering::Less);
    }

    #[test]
    fn tree_shape() {
        let t = Tree::build(&data(), &[("p1".into(), "bash".into())]);
        let names: Vec<_> = t.folders.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["Archive", "Prod"]);
        assert_eq!(t.folders[0].items[0].name, "deploy.sh");
        let prod = &t.folders[1];
        assert_eq!(prod.items.len(), 1);
        assert!(prod.items[0].sftp_only);
        assert_eq!(prod.folders[0].name, "eu");
        assert_eq!(prod.folders[0].items[0].id, "s1");
        // not placed: the profile (kind order: profile < server) and the second server, then the note comes first by kind
        let top: Vec<_> = t.items.iter().map(|i| (i.kind, i.name.as_str())).collect();
        assert_eq!(
            top,
            [
                (ItemKind::Note, "todo"),
                (ItemKind::Profile, "bash"),
                (ItemKind::Server, "Web 2")
            ]
        );
        assert_eq!(t.count(ItemKind::Server), 3);
        assert_eq!(t.count(ItemKind::Script), 1);
    }

    #[test]
    fn damaged_files_still_open() {
        let mut d = data();
        // a cycle, a missing parent, a placement into a folder that does not exist
        d.folders.push(folder("c1", "loop1", Some("c2")));
        d.folders.push(folder("c2", "loop2", Some("c1")));
        d.folders.push(folder("o1", "orphan", Some("gone")));
        d.placement.insert("server:s2".into(), "nowhere".into());
        let t = Tree::build(&d, &[]);
        let names: Vec<_> = t.folders.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["Archive", "loop1", "loop2", "orphan", "Prod"]);
        assert!(t.items.iter().any(|i| i.id == "s2"));
        assert_eq!(t.count(ItemKind::Server), 3);
    }

    #[test]
    fn chain_and_ctx() {
        let d = data();
        assert_eq!(folder_chain(&d, "f2"), ["f1", "f2"]);
        assert!(folder_chain(&d, "nope").is_empty());
        let c = ctx_for_server(&d, "s1");
        assert_eq!(c.folders, ["f1", "f2"]);
        assert_eq!(c.host.as_deref(), Some("s1"));
        assert!(ctx_for_server(&d, "s2").folders.is_empty());
        assert_eq!(ctx_for_folder(&d, "f1").folders, ["f1"]);
        let mut cyc = d.clone();
        cyc.folders.push(folder("c1", "a", Some("c2")));
        cyc.folders.push(folder("c2", "b", Some("c1")));
        assert_eq!(folder_chain(&cyc, "c1"), ["c1"]);
    }
}
