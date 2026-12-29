//! How much every disk has read and written since its computer started: the raw counters behind "since the
//! connection" of the monitor. The window does the subtracting (see `ui/src/diskio.ts`), so nothing is kept here.
use serde_json::{json, Value};

/// Memory and loop devices and the like: not disks.
const NOT_DISKS: [&str; 6] = ["loop", "ram", "fd", "sr", "zram", "nbd"];

/// Devices built of other devices: what they read and write is read and written by the disks under them.
const BUILT_ON_DISKS: [&str; 5] = ["dm-", "md", "zd", "bcache", "drbd"];

/// Whether the traffic of this device belongs into a total over the disks: a whole disk, not a partition and not
/// a volume on other disks (LVM, RAID, dm-crypt, a ZFS volume), so that nothing is counted twice.
pub fn counts_in_total(name: &str) -> bool {
    crate::monitor::is_physical_disk(name) && !BUILT_ON_DISKS.iter().any(|p| name.starts_with(p))
}

/// `/proc/diskstats` -> `{boot, unit: 512, disks: [{n, r, w, p}]}`: sectors read and written (a sector is 512 bytes
/// there, whatever the disk says), `p`: counts into the total. Partitions and volumes are listed too (a card may be
/// about them), and so are disks that have not been used yet: their first bytes must not be lost.
pub fn parse(text: &str, boot: Option<&str>) -> Value {
    let disks: Vec<Value> = text
        .lines()
        .filter_map(|l| {
            let t: Vec<&str> = l.split_whitespace().collect();
            let name = *t.get(2)?;
            if NOT_DISKS.iter().any(|p| name.starts_with(p)) {
                return None;
            }
            // a line that cannot be read is left out: a counter that is not known is not zero
            let r: u64 = t.get(5)?.parse().ok()?;
            let w: u64 = t.get(9)?.parse().ok()?;
            Some(json!({ "n": name, "r": r, "w": w, "p": counts_in_total(name) }))
        })
        .collect();
    answer(boot, 512, disks)
}

fn answer(boot: Option<&str>, unit: u32, disks: Vec<Value>) -> Value {
    let boot = boot.map(str::trim).filter(|b| !b.is_empty());
    json!({ "boot": boot, "unit": unit, "disks": disks })
}

/// The disks of this computer; `None` when it does not say.
#[cfg(unix)]
pub fn local() -> Option<Value> {
    let text = std::fs::read_to_string("/proc/diskstats").ok()?;
    let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok();
    Some(parse(&text, boot.as_deref()))
}

/// Windows counts bytes per physical disk (`IOCTL_DISK_PERFORMANCE`); the disks are named by their numbers.
#[cfg(windows)]
pub fn local() -> Option<Value> {
    let disks: Vec<Value> = crate::windisk::numbers()
        .filter_map(|n| {
            let a = crate::windisk::activity(n)?;
            Some(json!({ "n": n.to_string(), "r": a.read_bytes, "w": a.write_bytes, "p": true }))
        })
        .collect();
    (!disks.is_empty()).then(|| answer(None, 1, disks))
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATS: &str = "\
   7       0 loop0 10 0 80 0 0 0 0 0 0 0 0
   8       0 sda 100 0 2000 50 30 0 600 20 0 40 70
   8       1 sda1 90 0 1800 45 30 0 600 20 0 40 65
   8      16 sdb 0 0 0 0 0 0 0 0 0 0 0
 259       0 nvme0n1 5 0 40 1 1 0 8 1 0 1 2
 259       1 nvme0n1p2 5 0 40 1 1 0 8 1 0 1 2
   9       0 md0 1 0 8 0 1 0 8 0 0 0 0
 253       0 dm-0 80 0 1600 40 30 0 600 20 0 40 60
 230       0 zd0 1 0 8 0 1 0 8 0 0 0 0
 179       0 mmcblk0 1 0 8 0 1 0 16 0 0 0 0
   8      32 sdc 1 0
";

    /// Reads only: the counters of the computer the tests run on.
    #[test]
    fn this_computer_gives_its_counters_and_they_do_not_go_back() {
        let a = local().expect("counters");
        std::thread::sleep(std::time::Duration::from_millis(200));
        let b = local().expect("counters");
        eprintln!("{b}");
        assert_eq!(a["unit"], if cfg!(windows) { 1 } else { 512 });
        let disks = a["disks"].as_array().unwrap();
        assert!(
            disks
                .iter()
                .any(|d| d["p"] == true && d["r"].as_u64() > Some(0)),
            "{a}"
        );
        for d in disks {
            let later = b["disks"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["n"] == d["n"])
                .expect("the disk");
            assert!(
                later["r"].as_u64() >= d["r"].as_u64() && later["w"].as_u64() >= d["w"].as_u64(),
                "{a} {b}"
            );
        }
    }

    #[test]
    fn lists_disks_partitions_and_volumes_but_totals_only_whole_disks() {
        let v = parse(STATS, Some("abc\n"));
        assert_eq!(v["boot"], "abc");
        assert_eq!(v["unit"], 512);
        let all: Vec<(&str, bool)> = v["disks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| (d["n"].as_str().unwrap(), d["p"].as_bool().unwrap()))
            .collect();
        assert_eq!(
            all,
            [
                ("sda", true),
                ("sda1", false),
                // never used: listed all the same
                ("sdb", true),
                ("nvme0n1", true),
                ("nvme0n1p2", false),
                // LVM, RAID and a ZFS volume lie on the disks above
                ("md0", false),
                ("dm-0", false),
                ("zd0", false),
                ("mmcblk0", true),
            ]
        );
        assert_eq!(
            (v["disks"][1]["r"].as_u64(), v["disks"][1]["w"].as_u64()),
            (Some(1800), Some(600))
        );
        assert!(parse(STATS, None)["boot"].is_null());
        assert!(parse(STATS, Some(""))["boot"].is_null());
    }
}
