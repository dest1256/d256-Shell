//! Space on disks (the monitor): which mount points of `/proc/mounts` are real disks, and the sizes of the disks of
//! THIS computer through the system calls. A network disk that does not answer must not hold anything up: every local
//! question is asked from a thread of its own and waited for only a moment.
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::time::Duration;

/// One disk. `size` is absent when the disk was not asked or did not answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Volume {
    pub mount: String,
    #[serde(flatten)]
    pub size: Option<Size>,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
    pub path: String,
    pub fstype: String,
}

impl Mount {
    /// A file system that lives on another machine (or behind a program that may): asking it can block for long.
    pub fn is_network(&self) -> bool {
        let t = self.fstype.as_str();
        t.starts_with("nfs")
            || t.starts_with("fuse")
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
fn unescape(s: &str) -> String {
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

/// The disks of `/proc/mounts`: without the service file systems, and each device once (bind mounts, btrfs
/// subvolumes: the mount made first stands for it). `/` is kept whatever it is (the root of a container is an
/// overlay, and it is the disk the user has there).
pub fn parse_mounts(text: &str) -> Vec<Mount> {
    // (mount point, device, type) in the order of mounting; a later mount on the same point covers the earlier one
    let mut lines: Vec<(String, String, String)> = Vec::new();
    for line in text.lines() {
        let mut f = line.split_ascii_whitespace();
        let (Some(dev), Some(path), Some(fstype)) = (f.next(), f.next(), f.next()) else {
            continue;
        };
        let entry = (unescape(path), unescape(dev), fstype.to_owned());
        match lines.iter_mut().find(|l| l.0 == entry.0) {
            Some(l) => *l = entry,
            None => lines.push(entry),
        }
    }
    // the root first, so that its device mounted a second time is not another disk
    lines.sort_by_key(|l| l.0 != "/");
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (path, dev, fstype) in lines {
        let pseudo = PSEUDO.contains(&fstype.as_str()) || fstype == "rootfs";
        if pseudo && path != "/" {
            continue;
        }
        if seen.insert(dev) {
            out.push(Mount { path, fstype });
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out.truncate(MAX_VOLUMES);
    out
}

/// How long a local disk may take to answer.
const LOCAL_WAIT: Duration = Duration::from_secs(2);

/// The disks of this computer. A question that got no answer in time stays with its thread: the disk is not asked
/// again until that thread is back.
#[derive(Default)]
pub struct LocalSpace {
    waiting: HashMap<String, Receiver<Option<Size>>>,
}

impl LocalSpace {
    pub fn sample(&mut self) -> Vec<Volume> {
        self.ask_all(local_mounts(), LOCAL_WAIT, |p| local_size(&p))
    }

    fn ask_all<F>(&mut self, mounts: Vec<String>, wait: Duration, ask: F) -> Vec<Volume>
    where
        F: Fn(String) -> Option<Size> + Clone + Send + 'static,
    {
        let mut out = Vec::new();
        let mut started = Vec::new();
        for mount in mounts {
            if let Some(rx) = self.waiting.get(&mount) {
                match rx.try_recv() {
                    Err(TryRecvError::Empty) => {
                        out.push(Volume { mount, size: None });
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
            started.push((mount, rx));
        }
        // all are waited for together: several dead disks do not add up
        let until = std::time::Instant::now() + wait;
        for (mount, rx) in started {
            match rx.recv_timeout(until.saturating_duration_since(std::time::Instant::now())) {
                Ok(Some(size)) => out.push(Volume {
                    mount,
                    size: Some(size),
                }),
                // an empty card reader, no access: nothing to show
                Ok(None) | Err(RecvTimeoutError::Disconnected) => {}
                Err(RecvTimeoutError::Timeout) => {
                    self.waiting.insert(mount.clone(), rx);
                    out.push(Volume { mount, size: None });
                }
            }
        }
        out.sort_by(|a, b| a.mount.cmp(&b.mount));
        out
    }
}

#[cfg(unix)]
fn local_mounts() -> Vec<String> {
    std::fs::read_to_string("/proc/mounts")
        .map(|t| parse_mounts(&t).into_iter().map(|m| m.path).collect())
        .unwrap_or_default()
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

/// The drive letters, without optical drives.
#[cfg(windows)]
fn local_mounts() -> Vec<String> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    const NO_ROOT: u32 = 1;
    const CDROM: u32 = 5;
    // SAFETY: takes nothing and returns a bit mask.
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| format!("{}:\\", char::from(b'A' + i)))
        .filter(|root| {
            let w: Vec<u16> = root.encode_utf16().chain(Some(0)).collect();
            // SAFETY: a NUL-terminated root path.
            let kind = unsafe { GetDriveTypeW(w.as_ptr()) };
            kind != NO_ROOT && kind != CDROM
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

    #[test]
    fn mounts_without_service_file_systems_and_repeats() {
        let text = "\
sysfs /sys sysfs rw 0 0
proc /proc proc rw 0 0
udev /dev devtmpfs rw 0 0
/dev/sda2 / ext4 rw 0 0
tmpfs /run tmpfs rw 0 0
/dev/loop1 /snap/core/1 squashfs ro 0 0
/dev/sda2 /var/snap ext4 rw 0 0
/dev/sda1 /boot/efi vfat rw 0 0
/dev/sdb1 /mnt/My\\040Disk ext4 rw 0 0
/dev/sdb1 /srv/bind ext4 rw 0 0
overlay /var/lib/docker/overlay2/x/merged overlay rw 0 0
nas:/export /mnt/nas nfs4 rw 0 0
//srv/share /mnt/share cifs rw 0 0
me@h: /mnt/sshfs fuse.sshfs rw 0 0
";
        let m = parse_mounts(text);
        let paths: Vec<&str> = m.iter().map(|m| m.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "/",
                "/boot/efi",
                "/mnt/My Disk",
                "/mnt/nas",
                "/mnt/share",
                "/mnt/sshfs"
            ]
        );
        let net: Vec<bool> = m.iter().map(Mount::is_network).collect();
        assert_eq!(net, [false, false, false, true, true, true]);
    }

    #[test]
    fn the_overlay_root_of_a_container_is_a_disk() {
        let m = parse_mounts("overlay / overlay rw 0 0\nshm /dev/shm tmpfs rw 0 0\n");
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].path, "/");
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
        assert_eq!(v.iter().filter(|v| v.size.is_some()).count(), 1);
        assert_eq!(v.len(), 3);
        let v = s.ask_all(mounts(), Duration::from_millis(200), ask);
        assert_eq!(v.len(), 3);
        assert_eq!(asked.load(Ordering::SeqCst), 4, "only the live disk again");
    }

    #[cfg(unix)]
    #[test]
    fn this_computer_has_a_root_disk() {
        let v = LocalSpace::default().sample();
        let root = v.iter().find(|v| v.mount == "/").expect("root");
        let s = root.size.expect("size");
        assert!(s.total > 0 && s.used <= s.total && s.free <= s.total);
    }
}
