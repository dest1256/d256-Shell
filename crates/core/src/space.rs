//! Space on disks (the monitor): the cards of the "Disk space" page. A card is a disk (the file systems on its
//! partitions added up), a volume that lies on several disks (LVM, RAID, btrfs), a ZFS pool, a network share or, on
//! Windows, a drive letter. Everything is read from `/proc` and `/sys` (no command is run) and no figure is guessed:
//! what cannot be known is left out. A network disk that does not answer must not hold anything up: every local
//! question is asked from a thread of its own and waited for only a moment.
use serde::Serialize;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::time::Duration;

/// One file system of a card. `size` is absent when the disk did not answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Part {
    pub mount: String,
    pub fs: String,
    /// "boot" or "recovery": left out of the bottom bar unless the user asks for it.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub role: &'static str,
    #[serde(flatten)]
    pub size: Option<Size>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Card {
    pub id: String,
    /// "disk" | "volume" | "btrfs" | "zfs" | "network" | "other"
    #[serde(rename = "type")]
    pub ty: &'static str,
    /// The badge: SSD, HDD, LVM, RAID1, NFS ...
    pub kind: String,
    /// The model of a disk, the source of a network share.
    pub model: String,
    /// Bytes of the device itself (shown when nothing on it is mounted).
    pub capacity: Option<u64>,
    /// The disks a volume lies on.
    pub members: Vec<String>,
    /// The devices whose counters are what this card read and wrote, named as `diskio` names them; empty: unknown.
    pub devices: Vec<String>,
    /// A disk that only holds a piece of a volume: the name of that volume.
    pub part_of: String,
    /// A disk with nothing mounted that may belong to a ZFS pool: without udev nothing tells.
    pub unknown: bool,
    /// Degrees Celsius, when the kernel gives it to an ordinary user.
    pub temp: Option<i32>,
    /// The mounted file systems added up (`None` for a ZFS pool: its total cannot be known).
    #[serde(flatten)]
    pub size: Option<Size>,
    pub parts: Vec<Part>,
}

/// Bytes, as `df` counts them: `free` is what an ordinary user may still use (the reserve of root is in neither).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Size {
    pub total: u64,
    pub used: u64,
    pub free: u64,
}

/// From the numbers of `statvfs` (`unit`: the fragment size). `None` for a file system without blocks.
pub fn size_of(unit: u64, blocks: u64, blocks_free: u64, blocks_avail: u64) -> Option<Size> {
    (unit > 0 && blocks > 0).then(|| Size {
        total: blocks.saturating_mul(unit),
        used: blocks.saturating_sub(blocks_free).saturating_mul(unit),
        free: blocks_avail.saturating_mul(unit),
    })
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mount {
    pub path: String,
    pub fstype: String,
    /// Device or share as the kernel names it (`/dev/sda1`, `pool/data`, `nas:/export`).
    pub source: String,
    /// `major:minor` from `mountinfo`.
    pub dev: String,
}

impl Mount {
    /// A file system that lives on another machine (or behind a program that may): asking it can block for long.
    pub fn is_network(&self) -> bool {
        let t = self.fstype.as_str();
        t.starts_with("nfs")
            || (t.starts_with("fuse") && t != "fuseblk")
            || matches!(
                t,
                "cifs"
                    | "smb3"
                    | "smbfs"
                    | "ceph"
                    | "glusterfs"
                    | "lustre"
                    | "9p"
                    | "afs"
                    | "ncpfs"
            )
    }
}

/// Kernel and memory file systems, and read-only images: not disks that can fill up.
const PSEUDO: [&str; 30] = [
    "autofs",
    "binfmt_misc",
    "bpf",
    "cgroup",
    "cgroup2",
    "configfs",
    "debugfs",
    "devpts",
    "devtmpfs",
    "efivarfs",
    "fuse.gvfsd-fuse",
    "fuse.lxcfs",
    "fuse.portal",
    "fuse.snapfuse",
    "fusectl",
    "hugetlbfs",
    "iso9660",
    "mqueue",
    "nsfs",
    "overlay",
    "proc",
    "pstore",
    "ramfs",
    "rpc_pipefs",
    "securityfs",
    "selinuxfs",
    "squashfs",
    "sysfs",
    "tmpfs",
    "tracefs",
];
/// More mount points than this are not asked.
const MAX_VOLUMES: usize = 64;

/// `\040` and the like in `/proc/mounts`.
pub(crate) fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 3 < b.len() {
            let oct = &b[i + 1..i + 4];
            if oct.iter().all(|c| (b'0'..=b'7').contains(c)) {
                let v = oct.iter().fold(0u32, |v, c| v * 8 + u32::from(c - b'0'));
                if let Ok(v) = u8::try_from(v) {
                    out.push(v);
                    i += 4;
                    continue;
                }
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Folders where container engines mount their own layers and volumes.
const CONTAINER_DIRS: [&str; 3] = [
    "/var/lib/docker/",
    "/var/lib/containerd/",
    "/var/lib/containers/storage/",
];

fn in_container_dir(path: &str) -> bool {
    CONTAINER_DIRS.iter().any(|d| path.starts_with(d))
}

/// The file systems of `/proc/self/mountinfo` that can fill up, each once: bind mounts and btrfs subvolumes are one
/// (the mount of the whole file system stands for them), service file systems are left out. `/` is kept whatever it is
/// (the root of a container is an overlay, and it is the disk the user has there).
pub fn parse_mountinfo(text: &str) -> Vec<Mount> {
    // (mount, whole file system?) in the order of mounting; a later mount on the same point covers the earlier one
    let mut lines: Vec<(Mount, bool)> = Vec::new();
    for line in text.lines() {
        let Some((left, right)) = line.split_once(" - ") else {
            continue;
        };
        let l: Vec<&str> = left.split_ascii_whitespace().collect();
        let mut r = right.split_ascii_whitespace();
        let (Some(fstype), Some(source)) = (r.next(), r.next()) else {
            continue;
        };
        if l.len() < 5 {
            continue;
        }
        let m = Mount {
            path: unescape(l[4]),
            fstype: fstype.to_owned(),
            source: unescape(source),
            dev: l[2].to_owned(),
        };
        let entry = (m, l[3] == "/");
        match lines.iter_mut().find(|x| x.0.path == entry.0.path) {
            Some(x) => *x = entry,
            None => lines.push(entry),
        }
    }
    // the root first, then whole file systems, then parts of them: the first of each device stands for it
    lines.sort_by_key(|(m, whole)| (m.path != "/", !whole));
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (m, _) in lines {
        let pseudo = PSEUDO.contains(&m.fstype.as_str()) || m.fstype == "rootfs";
        if pseudo && m.path != "/" {
            continue;
        }
        // btrfs gives every subvolume a number of its own: the device is the same
        let key = if m.fstype == "btrfs" || m.is_network() || m.dev.starts_with("0:") {
            m.source.clone()
        } else {
            m.dev.clone()
        };
        if seen.insert(key) {
            out.push(m);
        }
    }
    // datasets and device-mapper layers the container engine made are not disks of the user
    let pools: HashSet<String> = out
        .iter()
        .filter(|m| m.fstype == "zfs" && !in_container_dir(&m.path))
        .map(|m| pool_of(&m.source).to_owned())
        .collect();
    out.retain(|m| {
        !in_container_dir(&m.path)
            || !(m.source.starts_with("/dev/mapper/docker-")
                || (m.fstype == "zfs" && pools.contains(pool_of(&m.source))))
    });
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out.truncate(MAX_VOLUMES);
    out
}

fn pool_of(dataset: &str) -> &str {
    dataset.split('/').next().unwrap_or(dataset)
}

/// What `/proc/partitions` and `/sys` say about the block devices.
#[derive(Debug, Clone, Default)]
pub struct Devices {
    /// name -> (major:minor, bytes)
    pub blocks: HashMap<String, (String, u64)>,
    /// What a `dm-N` / `mdN` is made of (`/sys/class/block/<name>/slaves`).
    pub slaves: HashMap<String, Vec<String>>,
    /// `dm-N` -> (name, uuid)
    pub dm: HashMap<String, (String, String)>,
    /// `mdN` -> level (`raid1`)
    pub md_level: HashMap<String, String>,
    /// The udev record of a device (`/run/udev/data/b<major>:<minor>`): file system type, label, partition type.
    pub udev: HashMap<String, String>,
    /// Physical disk -> ("SSD" | "HDD" | "", model, temperature)
    pub disks: HashMap<String, (String, String, Option<i32>)>,
    /// The devices of every mounted btrfs (`/sys/fs/btrfs/<uuid>/devices`).
    pub btrfs: Vec<Vec<String>>,
}

/// `/proc/partitions` -> name -> (major:minor, bytes).
pub fn parse_partitions(text: &str) -> HashMap<String, (String, u64)> {
    text.lines()
        .filter_map(|l| {
            let mut f = l.split_ascii_whitespace();
            let major: u32 = f.next()?.parse().ok()?;
            let minor: u32 = f.next()?.parse().ok()?;
            let kib: u64 = f.next()?.parse().ok()?;
            let name = f.next()?;
            // the name goes into paths under /sys
            let plain = name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
            plain.then(|| {
                (
                    name.to_owned(),
                    (format!("{major}:{minor}"), kib.saturating_mul(1024)),
                )
            })
        })
        .collect()
}

impl Devices {
    /// A whole disk (not a partition, not a volume, not a loop or memory device).
    pub fn is_disk(&self, name: &str) -> bool {
        crate::monitor::is_physical_disk(name)
            && !name.starts_with("dm-")
            && !name.starts_with("md")
            && self.blocks.get(name).is_some_and(|b| b.1 > 1024)
    }

    /// The disk a partition is on.
    fn parent(&self, name: &str) -> Option<String> {
        let base = name.trim_end_matches(|c: char| c.is_ascii_digit());
        if base.len() == name.len() {
            return None;
        }
        let base = if ["nvme", "mmcblk", "md"].iter().any(|p| name.starts_with(p)) {
            base.strip_suffix('p')?
        } else {
            base
        };
        (base != name && self.blocks.contains_key(base)).then(|| base.to_owned())
    }

    /// The physical disks under a device.
    fn disks_under(&self, name: &str, depth: u8, out: &mut BTreeSet<String>) {
        if depth > 8 {
            return;
        }
        if let Some(s) = self.slaves.get(name).filter(|s| !s.is_empty()) {
            for x in s {
                self.disks_under(x, depth + 1, out);
            }
        } else if let Some(p) = self.parent(name) {
            self.disks_under(&p, depth + 1, out);
        } else if self.is_disk(name) {
            out.insert(name.to_owned());
        }
    }

    fn under(&self, name: &str) -> Vec<String> {
        let mut out = BTreeSet::new();
        self.disks_under(name, 0, &mut out);
        out.into_iter().collect()
    }

    /// The device a mount is on: by its number, else by the name of its source.
    fn block_of(&self, m: &Mount) -> Option<String> {
        if let Some((n, _)) = self.blocks.iter().find(|(_, b)| b.0 == m.dev) {
            return Some(n.clone());
        }
        let name = m.source.strip_prefix("/dev/")?;
        let name = name.strip_prefix("mapper/").unwrap_or(name);
        if let Some((n, _)) = self.dm.iter().find(|(_, d)| d.0 == name) {
            return Some(n.clone());
        }
        self.blocks.contains_key(name).then(|| name.to_owned())
    }

    fn udev_value(&self, name: &str, key: &str) -> Option<&str> {
        self.udev
            .get(name)?
            .lines()
            .find_map(|l| l.strip_prefix("E:")?.strip_prefix(key)?.strip_prefix('='))
    }

    /// The name and the badge of a volume.
    fn volume_name(&self, name: &str) -> (String, String) {
        if let Some((n, uuid)) = self.dm.get(name) {
            let kind = if uuid.starts_with("LVM-") {
                "LVM"
            } else if uuid.starts_with("CRYPT-") {
                "LUKS"
            } else {
                "DM"
            };
            return (n.clone(), kind.to_owned());
        }
        let kind = self
            .md_level
            .get(name)
            .map_or_else(|| "RAID".to_owned(), |l| l.to_ascii_uppercase());
        (name.to_owned(), kind)
    }
}

/// Which part of a system a file system is, when it is not one the user fills.
fn role_of(path: &str, block: Option<&str>, d: &Devices) -> &'static str {
    const WINDOWS_RECOVERY: &str = "de94bba4-06d1-4d40-a16a-bfd50179d6ac";
    if path == "/boot" || path.starts_with("/boot/") || path == "/efi" {
        return "boot";
    }
    let recovery = block.is_some_and(|b| {
        d.udev_value(b, "ID_PART_ENTRY_TYPE") == Some(WINDOWS_RECOVERY)
            || ["ID_FS_LABEL", "ID_PART_ENTRY_NAME"].iter().any(|k| {
                d.udev_value(b, k)
                    .is_some_and(|v| v.to_ascii_lowercase().contains("recovery"))
            })
    });
    if recovery || path.to_ascii_lowercase().contains("/recovery") {
        "recovery"
    } else {
        ""
    }
}

/// The short name of a share: its host, else the folder it is mounted on.
fn share_name(source: &str, path: &str) -> String {
    let host = if let Some(rest) = source.strip_prefix("//") {
        rest.split('/').next()
    } else {
        source
            .split_once(':')
            .map(|(h, _)| h.rsplit('@').next().unwrap_or(h))
    };
    match host.filter(|h| !h.is_empty()) {
        Some(h) if h.parse::<std::net::IpAddr>().is_ok() => h.to_owned(),
        Some(h) => h.split('.').next().unwrap_or(h).to_owned(),
        None => path
            .rsplit('/')
            .find(|s| !s.is_empty())
            .unwrap_or("/")
            .to_owned(),
    }
}

fn add(sum: &mut Option<Size>, s: Size) {
    let t = sum.get_or_insert(Size {
        total: 0,
        used: 0,
        free: 0,
    });
    t.total = t.total.saturating_add(s.total);
    t.used = t.used.saturating_add(s.used);
    t.free = t.free.saturating_add(s.free);
}

/// The cards: `mounts` with their sizes (`None`: no answer) and what is known about the devices.
pub fn cards(mounts: &[(Mount, Option<Size>)], d: &Devices) -> Vec<Card> {
    let mut out: Vec<Card> = Vec::new();
    // disk -> the volume it holds a piece of
    let mut member: HashMap<String, String> = HashMap::new();
    let card = |out: &mut Vec<Card>, new: Card| -> usize {
        match out.iter().position(|c| c.ty == new.ty && c.id == new.id) {
            Some(i) if new.ty != "network" => i,
            _ => {
                out.push(new);
                out.len() - 1
            }
        }
    };
    for (m, size) in mounts {
        let block = d.block_of(m);
        let part = Part {
            mount: m.path.clone(),
            fs: m.fstype.clone(),
            role: role_of(&m.path, block.as_deref(), d),
            size: *size,
        };
        let btrfs = block
            .as_ref()
            .filter(|_| m.fstype == "btrfs")
            .and_then(|b| {
                d.btrfs.iter().find(|devs| devs.contains(b)).map(|devs| {
                    let disks: BTreeSet<String> = devs.iter().flat_map(|x| d.under(x)).collect();
                    disks.into_iter().collect::<Vec<_>>()
                })
            });
        let new = if m.is_network() {
            Card {
                id: share_name(&m.source, &m.path),
                ty: "network",
                kind: m
                    .fstype
                    .trim_start_matches("fuse.")
                    .trim_end_matches('4')
                    .to_ascii_uppercase(),
                model: m.source.clone(),
                ..Card::default()
            }
        } else if m.fstype == "zfs" {
            Card {
                id: pool_of(&m.source).to_owned(),
                ty: "zfs",
                kind: "ZFS".into(),
                ..Card::default()
            }
        } else if let Some(disks) = btrfs.filter(|x| x.len() > 1) {
            let b = block.as_deref().unwrap_or_default();
            let id = d
                .udev_value(b, "ID_FS_LABEL")
                .map_or_else(|| b.to_owned(), str::to_owned);
            for x in &disks {
                member.insert(x.clone(), id.clone());
            }
            Card {
                id,
                ty: "btrfs",
                kind: "btrfs".into(),
                // the partitions (or disks) of this file system, not everything else on the same disks
                devices: d
                    .btrfs
                    .iter()
                    .find(|devs| devs.iter().any(|x| x == b))
                    .cloned()
                    .unwrap_or_default(),
                members: disks,
                ..Card::default()
            }
        } else {
            let under = block.as_deref().map(|b| d.under(b)).unwrap_or_default();
            match (under.len(), block.as_deref()) {
                (1, _) => disk_card(&under[0], d),
                (0, _) | (_, None) => Card {
                    id: m.path.clone(),
                    ty: "other",
                    kind: m.fstype.clone(),
                    ..Card::default()
                },
                (_, Some(b)) => {
                    let (id, kind) = d.volume_name(b);
                    for x in &under {
                        member.insert(x.clone(), id.clone());
                    }
                    Card {
                        id,
                        ty: "volume",
                        kind,
                        capacity: d.blocks.get(b).map(|x| x.1),
                        devices: vec![b.to_owned()],
                        members: under,
                        ..Card::default()
                    }
                }
            }
        };
        let i = card(&mut out, new);
        // the total of a ZFS pool is not the sum of its datasets, and cannot be asked
        if let (Some(s), false) = (size, out[i].ty == "zfs") {
            add(&mut out[i].size, *s);
        }
        out[i].parts.push(part);
    }
    // assembled volumes with nothing mounted
    let mut names: Vec<&String> = d.slaves.keys().collect();
    names.sort();
    for name in names {
        let under = d.under(name);
        let held = d.slaves.values().any(|s| s.contains(name));
        if under.len() < 2 || held {
            continue;
        }
        let (id, kind) = d.volume_name(name);
        if out.iter().any(|c| c.id == id) {
            continue;
        }
        for x in &under {
            member.entry(x.clone()).or_insert_with(|| id.clone());
        }
        out.push(Card {
            id,
            ty: "volume",
            kind,
            capacity: d.blocks.get(name).map(|x| x.1),
            devices: vec![name.clone()],
            members: under,
            ..Card::default()
        });
    }
    let mut disks: Vec<&String> = d.blocks.keys().filter(|n| d.is_disk(n)).collect();
    disks.sort();
    for name in disks {
        if out.iter().any(|c| c.ty == "disk" && &c.id == name) {
            continue;
        }
        let mut c = disk_card(name, d);
        // a ZFS member says so only in the udev record of the disk or of one of its partitions
        let pool = d.blocks.keys().find_map(|b| {
            let mine = b == name || d.parent(b).as_ref() == Some(name);
            (mine && d.udev_value(b, "ID_FS_TYPE") == Some("zfs_member"))
                .then(|| d.udev_value(b, "ID_FS_LABEL"))
                .flatten()
        });
        c.part_of = member
            .get(name)
            .cloned()
            .or_else(|| pool.map(str::to_owned))
            .unwrap_or_default();
        // "Not mounted" would be a guess: the disks of a pool are only known from udev
        let recorded =
            d.udev.contains_key(name) || d.udev.keys().any(|b| d.parent(b).as_ref() == Some(name));
        c.unknown = c.part_of.is_empty() && !recorded && out.iter().any(|x| x.ty == "zfs");
        out.push(c);
    }
    out.sort_by(|a, b| (a.ty == "network", &a.id).cmp(&(b.ty == "network", &b.id)));
    out
}

fn disk_card(name: &str, d: &Devices) -> Card {
    let (kind, model, temp) = d.disks.get(name).cloned().unwrap_or_default();
    Card {
        id: name.to_owned(),
        ty: "disk",
        kind,
        model,
        temp,
        capacity: d.blocks.get(name).map(|x| x.1),
        devices: vec![name.to_owned()],
        ..Card::default()
    }
}

/// `temp1_input` (thousandths of a degree) -> degrees.
pub fn parse_temp(text: &str) -> Option<i32> {
    let v: i32 = text.trim().parse().ok()?;
    (v > 0 && v < 200_000).then_some((v + 500) / 1000)
}

/// How long a local disk may take to answer.
const LOCAL_WAIT: Duration = Duration::from_secs(2);

/// The answer about one mount point.
type Answer = Option<Option<Size>>;

/// The disks of this computer. A question that got no answer in time stays with its thread: the disk is not asked
/// again until that thread is back.
#[derive(Default)]
pub struct LocalSpace {
    waiting: HashMap<String, Receiver<Option<Size>>>,
}

impl LocalSpace {
    #[cfg(unix)]
    pub fn sample(&mut self) -> Vec<Card> {
        let text = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
        let mounts = parse_mountinfo(&text);
        let paths = mounts.iter().map(|m| m.path.clone()).collect();
        let answers = self.ask_all(paths, LOCAL_WAIT, |p| local_size(&p));
        let sized: Vec<(Mount, Option<Size>)> = mounts
            .into_iter()
            .zip(answers)
            .filter_map(|(m, a)| a.map(|a| (m, a)))
            .collect();
        cards(&sized, &local_devices())
    }

    /// A card for every drive letter, with the type and model of the disks under it.
    #[cfg(windows)]
    pub fn sample(&mut self) -> Vec<Card> {
        let drives = local_drives();
        let paths = drives.iter().map(|d| d.0.clone()).collect();
        let answers = self.ask_all(paths, LOCAL_WAIT, |p| local_size(&p));
        let mut known: HashMap<u32, Option<crate::windisk::Props>> = HashMap::new();
        drives
            .into_iter()
            .zip(answers)
            .filter_map(|((root, remote), a)| a.map(|size| (root, remote, size)))
            .map(|(root, remote, size)| {
                let id = root.trim_end_matches('\\').to_owned();
                let numbers = if remote {
                    Vec::new()
                } else {
                    crate::windisk::volume_disks(&id)
                };
                let devices: Vec<String> = numbers.iter().map(u32::to_string).collect();
                let disks: Vec<crate::windisk::Props> = numbers
                    .into_iter()
                    .filter_map(|n| {
                        known
                            .entry(n)
                            .or_insert_with(|| crate::windisk::props(n))
                            .clone()
                    })
                    .collect();
                let mut kinds: Vec<&str> = disks.iter().map(|d| d.kind).collect();
                kinds.retain(|k| !k.is_empty());
                kinds.dedup();
                let models: Vec<&str> = disks
                    .iter()
                    .map(|d| d.model.as_str())
                    .filter(|m| !m.is_empty())
                    .collect();
                Card {
                    id,
                    ty: if remote { "network" } else { "disk" },
                    kind: kinds.join(", "),
                    model: models.join(" + "),
                    temp: disks.iter().filter_map(|d| d.temp).max(),
                    devices,
                    size,
                    parts: vec![Part {
                        mount: root,
                        fs: String::new(),
                        role: "",
                        size,
                    }],
                    ..Card::default()
                }
            })
            .collect()
    }

    /// One answer per mount, in order: `None` = leave it out, `Some(None)` = no answer yet.
    fn ask_all<F>(&mut self, mounts: Vec<String>, wait: Duration, ask: F) -> Vec<Answer>
    where
        F: Fn(String) -> Option<Size> + Clone + Send + 'static,
    {
        let mut out: Vec<Answer> = vec![None; mounts.len()];
        let mut started = Vec::new();
        for (i, mount) in mounts.into_iter().enumerate() {
            if let Some(rx) = self.waiting.get(&mount) {
                match rx.try_recv() {
                    Err(TryRecvError::Empty) => {
                        out[i] = Some(None);
                        continue;
                    }
                    _ => {
                        self.waiting.remove(&mount);
                    }
                }
            }
            let (tx, rx) = std::sync::mpsc::channel();
            let (f, p) = (ask.clone(), mount.clone());
            std::thread::spawn(move || {
                let _ = tx.send(f(p));
            });
            started.push((i, mount, rx));
        }
        // all are waited for together: several dead disks do not add up
        let until = std::time::Instant::now() + wait;
        for (i, mount, rx) in started {
            match rx.recv_timeout(until.saturating_duration_since(std::time::Instant::now())) {
                Ok(Some(size)) => out[i] = Some(Some(size)),
                // an empty card reader, no access: nothing to show
                Ok(None) | Err(RecvTimeoutError::Disconnected) => {}
                Err(RecvTimeoutError::Timeout) => {
                    self.waiting.insert(mount, rx);
                    out[i] = Some(None);
                }
            }
        }
        out
    }
}

#[cfg(unix)]
fn local_devices() -> Devices {
    let read = |p: String| std::fs::read_to_string(p).ok();
    let list = |p: String| -> Vec<String> {
        std::fs::read_dir(p)
            .map(|r| {
                r.filter_map(|e| Some(e.ok()?.file_name().to_string_lossy().into_owned()))
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut d = Devices {
        blocks: parse_partitions(&read("/proc/partitions".into()).unwrap_or_default()),
        ..Devices::default()
    };
    let names: Vec<String> = d.blocks.keys().cloned().collect();
    for n in names {
        if n.starts_with("dm-") || n.starts_with("md") {
            d.slaves
                .insert(n.clone(), list(format!("/sys/class/block/{n}/slaves")));
        }
        if n.starts_with("dm-") {
            let f = |x: &str| {
                read(format!("/sys/class/block/{n}/dm/{x}"))
                    .unwrap_or_default()
                    .trim()
                    .to_owned()
            };
            d.dm.insert(n.clone(), (f("name"), f("uuid")));
        } else if let Some(level) = read(format!("/sys/class/block/{n}/md/level")) {
            d.md_level.insert(n.clone(), level.trim().to_owned());
        }
        if let Some(u) = read(format!("/run/udev/data/b{}", d.blocks[&n].0)) {
            d.udev.insert(n.clone(), u);
        }
        if d.is_disk(&n) {
            let kind = match read(format!("/sys/block/{n}/queue/rotational")) {
                Some(x) if x.trim() == "1" => "HDD",
                Some(x) if x.trim() == "0" => "SSD",
                _ => "",
            };
            let model = read(format!("/sys/block/{n}/device/model")).unwrap_or_default();
            let base = format!("/sys/block/{n}/device");
            let temp = list(base.clone())
                .iter()
                .find(|e| e.starts_with("hwmon"))
                .and_then(|e| {
                    let dir = if e == "hwmon" {
                        let sub = list(format!("{base}/hwmon")).into_iter().next()?;
                        format!("{base}/hwmon/{sub}")
                    } else {
                        format!("{base}/{e}")
                    };
                    parse_temp(&read(format!("{dir}/temp1_input"))?)
                });
            d.disks
                .insert(n.clone(), (kind.to_owned(), model.trim().to_owned(), temp));
        }
    }
    for uuid in list("/sys/fs/btrfs".into()) {
        d.btrfs.push(list(format!("/sys/fs/btrfs/{uuid}/devices")));
    }
    d
}

#[cfg(unix)]
fn local_size(path: &str) -> Option<Size> {
    let c = std::ffi::CString::new(path).ok()?;
    // SAFETY: `c` is a NUL-terminated path and `s` is a plain structure the call fills in.
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    #[allow(clippy::unnecessary_cast)] // the types differ between the Unix systems
    let unit = if s.f_frsize > 0 {
        s.f_frsize
    } else {
        s.f_bsize
    } as u64;
    #[allow(clippy::unnecessary_cast)]
    size_of(unit, s.f_blocks as u64, s.f_bfree as u64, s.f_bavail as u64)
}

/// The drive letters without optical drives, and whether each is a network drive.
#[cfg(windows)]
pub(crate) fn local_drives() -> Vec<(String, bool)> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    const NO_ROOT: u32 = 1;
    const REMOTE: u32 = 4;
    const CDROM: u32 = 5;
    // SAFETY: takes nothing and returns a bit mask.
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| format!("{}:\\", char::from(b'A' + i)))
        .filter_map(|root| {
            let w: Vec<u16> = root.encode_utf16().chain(Some(0)).collect();
            // SAFETY: a NUL-terminated root path.
            let kind = unsafe { GetDriveTypeW(w.as_ptr()) };
            (kind != NO_ROOT && kind != CDROM).then_some((root, kind == REMOTE))
        })
        .collect()
}

#[cfg(windows)]
fn local_size(root: &str) -> Option<Size> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let w: Vec<u16> = root.encode_utf16().chain(Some(0)).collect();
    let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
    // SAFETY: a NUL-terminated root path and three numbers to be filled in.
    if unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut avail, &mut total, &mut free) } == 0 {
        return None;
    }
    (total > 0).then(|| Size {
        total,
        used: total.saturating_sub(free),
        free: avail,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sz(total: u64, used: u64) -> Option<Size> {
        Some(Size {
            total,
            used,
            free: total - used,
        })
    }

    /// (mount, fstype, source, major:minor) with a size.
    fn mounts(list: &[(&str, &str, &str, &str, u64, u64)]) -> Vec<(Mount, Option<Size>)> {
        list.iter()
            .map(|&(path, fstype, source, dev, total, used)| {
                let m = Mount {
                    path: path.into(),
                    fstype: fstype.into(),
                    source: source.into(),
                    dev: dev.into(),
                };
                (m, sz(total, used))
            })
            .collect()
    }

    fn devices(partitions: &str) -> Devices {
        Devices {
            blocks: parse_partitions(partitions),
            ..Devices::default()
        }
    }

    fn by<'a>(cards: &'a [Card], id: &str) -> &'a Card {
        cards
            .iter()
            .find(|c| c.id == id)
            .unwrap_or_else(|| panic!("{id}: {cards:?}"))
    }

    const PARTS: &str = "major minor  #blocks  name

   8        0  244198584 sda
   8        1     524288 sda1
   8        2  243672000 sda2
   8       16  488386584 sdb
   8       32  976762584 sdc
   7        0      65536 loop0
";

    #[test]
    fn mountinfo_without_service_file_systems_bind_mounts_and_engine_folders() {
        let text = "\
21 1 8:2 / / rw - ext4 /dev/sda2 rw
22 21 0:20 / /proc rw - proc proc rw
23 21 0:21 / /run rw - tmpfs tmpfs rw
24 21 8:2 /var/lib/docker /srv/bind rw - ext4 /dev/sda2 rw
25 21 8:17 / /mnt/My\\040Disk rw - ext4 /dev/sdb1 rw
26 21 8:17 /sub /mnt/again rw - ext4 /dev/sdb1 rw
27 21 8:2 /var/lib/containerd /var/lib/containerd rw - ext4 /dev/sda2 rw
28 21 0:44 / /var/lib/docker/overlay2/x/merged rw - overlay overlay rw
29 21 0:45 /@ /data rw - btrfs /dev/sdc rw
30 21 0:46 /@docker /var/lib/docker/btrfs rw - btrfs /dev/sdc rw
31 21 253:9 / /var/lib/docker/devicemapper/mnt/a rw - xfs /dev/mapper/docker-8:2-a rw
32 21 0:50 / /tank rw - zfs tank rw
33 21 0:51 / /var/lib/docker/zfs/graph/abc rw - zfs tank/abc rw
34 21 0:52 / /mnt/nas rw - nfs4 nas.lan:/export rw
";
        let paths: Vec<String> = parse_mountinfo(text).into_iter().map(|m| m.path).collect();
        assert_eq!(paths, ["/", "/data", "/mnt/My Disk", "/mnt/nas", "/tank"]);
    }

    #[test]
    fn partitions_of_one_disk_are_added_up_and_empty_disks_are_shown() {
        let mut d = devices(PARTS);
        d.disks
            .insert("sda".into(), ("SSD".into(), "Model A".into(), Some(31)));
        let c = cards(
            &mounts(&[
                ("/", "ext4", "/dev/root", "8:2", 1000, 40),
                ("/boot/efi", "vfat", "/dev/sda1", "8:1", 10, 2),
                // a file system made on the whole disk, without partitions
                ("/home", "ext4", "/dev/sdb", "8:16", 500, 300),
            ]),
            &d,
        );
        assert_eq!(c.len(), 3, "{c:?}");
        let a = by(&c, "sda");
        assert_eq!((a.ty, a.kind.as_str(), a.temp), ("disk", "SSD", Some(31)));
        assert_eq!(
            a.size,
            Some(Size {
                total: 1010,
                used: 42,
                free: 968
            })
        );
        assert_eq!(
            a.parts.iter().map(|p| p.role).collect::<Vec<_>>(),
            ["", "boot"]
        );
        assert_eq!(by(&c, "sdb").size, sz(500, 300));
        let empty = by(&c, "sdc");
        assert!(empty.size.is_none() && empty.parts.is_empty() && empty.part_of.is_empty());
        assert_eq!(empty.capacity, Some(976_762_584 * 1024));
    }

    #[test]
    fn a_volume_on_one_disk_is_in_its_card_and_on_several_has_its_own() {
        let mut d = devices(&format!(
            "{PARTS} 253 0 1000 dm-0\n 253 1 2000 dm-1\n 9 0 3000 md0\n"
        ));
        d.slaves.insert("dm-0".into(), vec!["sda2".into()]);
        d.dm.insert("dm-0".into(), ("vg-root".into(), "LVM-x".into()));
        d.slaves
            .insert("dm-1".into(), vec!["sdb".into(), "sdc".into()]);
        d.dm.insert("dm-1".into(), ("vg-data".into(), "LVM-y".into()));
        let c = cards(
            &mounts(&[
                ("/", "ext4", "/dev/mapper/vg-root", "253:0", 100, 10),
                ("/data", "xfs", "/dev/mapper/vg-data", "253:1", 900, 90),
            ]),
            &d,
        );
        assert_eq!(by(&c, "sda").size, sz(100, 10));
        let v = by(&c, "vg-data");
        assert_eq!((v.ty, v.kind.as_str()), ("volume", "LVM"));
        assert_eq!(v.members, ["sdb", "sdc"]);
        // whose counters a card is about: a volume has its own, a disk those of the whole disk
        assert_eq!(v.devices, ["dm-1"]);
        assert_eq!(by(&c, "sda").devices, ["sda"]);
        assert_eq!(by(&c, "sdb").devices, ["sdb"]);
        for n in ["sdb", "sdc"] {
            let m = by(&c, n);
            assert!(m.size.is_none() && m.parts.is_empty(), "no figures: {m:?}");
            assert_eq!(m.part_of, "vg-data");
        }
        // a RAID with nothing mounted
        let mut d = devices(&format!("{PARTS} 9 0 3000 md0\n"));
        d.slaves
            .insert("md0".into(), vec!["sdb".into(), "sdc".into()]);
        d.md_level.insert("md0".into(), "raid1".into());
        let c = cards(&[], &d);
        let md = by(&c, "md0");
        assert_eq!(
            (md.kind.as_str(), md.size, md.capacity),
            ("RAID1", None, Some(3000 * 1024))
        );
        assert_eq!(by(&c, "sdc").part_of, "md0");
        assert_eq!(md.devices, ["md0"]);
    }

    #[test]
    fn btrfs_on_two_disks_and_a_zfs_pool() {
        let mut d = devices(PARTS);
        d.btrfs.push(vec!["sdb".into(), "sdc".into()]);
        d.udev.insert(
            "sdb".into(),
            "E:ID_FS_TYPE=btrfs\nE:ID_FS_LABEL=store\n".into(),
        );
        d.udev.insert(
            "sda2".into(),
            "E:ID_FS_TYPE=zfs_member\nE:ID_FS_LABEL=tank\n".into(),
        );
        let c = cards(
            &mounts(&[
                ("/s", "btrfs", "/dev/sdb", "0:45", 800, 100),
                ("/tank", "zfs", "tank", "0:50", 500, 100),
                ("/tank/a", "zfs", "tank/a", "0:51", 450, 50),
            ]),
            &d,
        );
        let b = by(&c, "store");
        assert_eq!((b.ty, b.size), ("btrfs", sz(800, 100)));
        assert_eq!(b.members, ["sdb", "sdc"]);
        assert_eq!(b.devices, ["sdb", "sdc"]);
        assert_eq!(by(&c, "sdc").part_of, "store");
        let z = by(&c, "tank");
        assert_eq!((z.ty, z.size, z.parts.len()), ("zfs", None, 2));
        // which devices a pool reads and writes is not known
        assert!(z.devices.is_empty());
        assert_eq!(by(&c, "sda").part_of, "tank");
    }

    #[test]
    fn without_udev_the_disks_of_a_zfs_pool_are_not_called_unused() {
        let tank = [("/tank", "zfs", "tank", "0:50", 500, 100)];
        let c = cards(&mounts(&tank), &devices(PARTS));
        let sdb = by(&c, "sdb");
        assert!(sdb.unknown && sdb.part_of.is_empty() && sdb.size.is_none());
        // a udev record that names no file system: the disk really is unused
        let mut d = devices(PARTS);
        d.udev.insert("sdb".into(), "E:ID_TYPE=disk\n".into());
        assert!(!by(&cards(&mounts(&tank), &d), "sdb").unknown);
        // and without any pool there is nothing to wonder about
        assert!(!by(&cards(&[], &devices(PARTS)), "sdb").unknown);
    }

    #[test]
    fn network_shares_come_last_and_recovery_partitions_are_marked() {
        let mut d = devices(PARTS);
        d.udev.insert(
            "sda1".into(),
            "E:ID_PART_ENTRY_TYPE=de94bba4-06d1-4d40-a16a-bfd50179d6ac\n".into(),
        );
        let mut m = mounts(&[
            ("/mnt/win", "ntfs3", "/dev/sda1", "8:1", 10, 2),
            ("/mnt/share", "cifs", "//10.0.0.5/share", "0:60", 10, 2),
        ]);
        m.push((
            Mount {
                path: "/mnt/media".into(),
                fstype: "nfs4".into(),
                source: "nas.lan:/volume1/media".into(),
                dev: "0:61".into(),
            },
            None,
        ));
        let c = cards(&m, &d);
        let ids: Vec<&str> = c.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["sda", "sdb", "sdc", "10.0.0.5", "nas"]);
        assert_eq!(by(&c, "sda").parts[0].role, "recovery");
        let nas = by(&c, "nas");
        assert_eq!(
            (nas.kind.as_str(), nas.size, nas.parts.len()),
            ("NFS", None, 1)
        );
    }

    #[test]
    fn the_overlay_root_of_a_container_is_a_disk() {
        let m = parse_mountinfo(
            "1 0 0:30 / / rw - overlay overlay rw\n2 1 0:31 / /dev/shm rw - tmpfs shm rw\n",
        );
        assert_eq!(m.len(), 1);
        let c = cards(&[(m[0].clone(), sz(10, 1))], &Devices::default());
        assert_eq!((c[0].id.as_str(), c[0].ty), ("/", "other"));
    }

    #[test]
    fn sizes_are_counted_like_df() {
        let s = size_of(4096, 1000, 400, 300).unwrap();
        assert_eq!((s.total, s.used, s.free), (4_096_000, 2_457_600, 1_228_800));
        assert!(size_of(4096, 0, 0, 0).is_none());
        assert!(size_of(0, 10, 1, 1).is_none());
    }

    #[test]
    fn a_disk_that_does_not_answer_holds_nothing_up_and_is_not_asked_twice() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        let ask = move |p: String| {
            count.fetch_add(1, Ordering::SeqCst);
            if p.starts_with("dead") {
                std::thread::sleep(Duration::from_secs(5));
            }
            size_of(1, 10, 5, 5)
        };
        let mut s = LocalSpace::default();
        let mounts = || vec!["dead1".to_owned(), "dead2".to_owned(), "ok".to_owned()];
        let t = std::time::Instant::now();
        let v = s.ask_all(mounts(), Duration::from_millis(200), ask.clone());
        assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
        assert_eq!(v.iter().filter(|v| matches!(v, Some(Some(_)))).count(), 1);
        assert_eq!(v.iter().filter(|v| matches!(v, Some(None))).count(), 2);
        let v = s.ask_all(mounts(), Duration::from_millis(200), ask);
        assert_eq!(v.len(), 3);
        assert_eq!(asked.load(Ordering::SeqCst), 4, "only the live disk again");
    }

    #[cfg(unix)]
    #[test]
    fn this_computer_has_a_root_disk() {
        let c = LocalSpace::default().sample();
        let root = c
            .iter()
            .flat_map(|c| &c.parts)
            .find(|p| p.mount == "/")
            .expect("root");
        let s = root.size.expect("size");
        assert!(s.total > 0 && s.used <= s.total && s.free <= s.total);
    }
}
