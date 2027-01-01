//! What a disk has read and written over its whole life, and for how long it has been powered on (SMART). Only read.
//!
//! On Linux (a server over SSH or this computer) one small script asks what is installed: `smartctl`, then `nvme`
//! (NVMe only), then the daemon of `udisks2` for what it already knows. A figure one of them does not give is taken
//! from the next. Nothing is installed, no `sudo`, no command is sent to the disk by the program itself, a sleeping
//! disk is not woken (`-n standby`; `udisks2` is not asked to update). Windows is asked directly (`windisk`).
//! A figure whose unit is not surely known is left out. Serial numbers are dropped here and never written anywhere.
use serde::Serialize;
use serde_json::Value;

/// A data unit of the NVMe log.
const NVME_UNIT: u64 = 512_000;

/// The figures; bytes and hours.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Life {
    pub read: Option<u64>,
    pub written: Option<u64>,
    pub hours: Option<u64>,
}

impl Life {
    fn complete(&self) -> bool {
        self.read.is_some() && self.written.is_some() && self.hours.is_some_and(|h| h > 0)
    }

    /// Take from a further source what is still missing. An hour counter that says 0 may be broken: another one counts.
    fn fill(&mut self, more: Life) {
        self.read = self.read.or(more.read);
        self.written = self.written.or(more.written);
        self.hours = match (self.hours, more.hours) {
            (Some(h), _) if h > 0 => Some(h),
            (a, b) => b.or(a),
        };
    }
}

/// What the window is told about one disk.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Report {
    pub read: Option<u64>,
    pub written: Option<u64>,
    pub hours: Option<u64>,
    /// 0 hours beside written data: the counter of hours is not to be believed.
    pub bad_hours: bool,
    /// Why a figure is missing: "root", "tools" (no smartmontools), "silent" (the disk does not tell), "asleep",
    /// "commands" (none can be run over this login); empty when nothing is missing.
    pub why: &'static str,
    /// The command that installs smartmontools there.
    pub install: Option<&'static str>,
}

pub fn report(mut life: Life, why: &'static str, install: Option<&'static str>) -> Report {
    let bad_hours = life.hours == Some(0) && life.written.is_some_and(|w| w > 0);
    let missing = life.read.is_none() || life.written.is_none() || life.hours.is_none();
    if bad_hours {
        life.hours = None;
    }
    let why = if missing { why } else { "" };
    Report {
        read: life.read,
        written: life.written,
        hours: life.hours,
        bad_hours,
        why,
        install: (why == "tools").then_some(install).flatten(),
    }
}

/// The unit of a SATA attribute 241 / 242, when it is surely known: said by the name `smartctl` gives it, or a count
/// of logical sectors on a disk of a maker that is known to count so.
fn attribute_unit(name: &str, model: &str, sector: u64) -> Option<u64> {
    let last = name.rsplit('_').next().unwrap_or_default();
    for (suffix, unit) in [("MiB", 1u64 << 20), ("GiB", 1 << 30)] {
        if let Some(n) = last.strip_suffix(suffix) {
            let times = if n.is_empty() {
                Some(1)
            } else {
                n.parse::<u64>().ok()
            };
            return times.and_then(|t| t.checked_mul(unit));
        }
    }
    // "ST500DM002", "ST12000NM0127": Seagate hard disks; their SSDs are named otherwise
    let seagate = model.strip_prefix("ST").is_some_and(|rest| {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        digits >= 3
            && rest[digits..]
                .bytes()
                .take(2)
                .all(|b| b.is_ascii_uppercase())
    });
    (name.starts_with("Total_LBAs_") && (model.starts_with("Samsung SSD ") || seagate))
        .then_some(sector)
}

/// The answer of `smartctl -j` about one disk.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Smartctl {
    pub life: Life,
    pub asleep: bool,
    pub denied: bool,
}

/// `sector`: the logical sector of the disk, when `smartctl` does not say it.
pub fn parse_smartctl(text: &str, sector: Option<u64>) -> Option<Smartctl> {
    let v: Value = serde_json::from_str(json_in(text)?).ok()?;
    let messages: Vec<&str> = v["smartctl"]["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["string"].as_str())
        .collect();
    let says = |what: &str| messages.iter().any(|m| m.contains(what));
    let mut out = Smartctl {
        asleep: says("STANDBY mode") || says("SLEEP mode"),
        denied: says("Permission denied") || says("Operation not permitted"),
        ..Smartctl::default()
    };
    let sector = v["logical_block_size"].as_u64().or(sector);
    let model = v["model_name"].as_str().unwrap_or_default();
    let nvme = &v["nvme_smart_health_information_log"];
    let units = |x: &Value| x.as_u64().and_then(|n| n.checked_mul(NVME_UNIT));
    out.life.fill(Life {
        read: units(&nvme["data_units_read"]),
        written: units(&nvme["data_units_written"]),
        hours: nvme["power_on_hours"].as_u64(),
    });
    // Device Statistics first: its units are those of the standard
    let mut stats = Life::default();
    for page in v["ata_device_statistics"]["pages"]
        .as_array()
        .into_iter()
        .flatten()
    {
        for e in page["table"].as_array().into_iter().flatten() {
            if e["flags"]["valid"] == false {
                continue;
            }
            let Some(n) = e["value"].as_u64() else {
                continue;
            };
            let bytes = || sector.and_then(|s| n.checked_mul(s));
            match e["name"].as_str() {
                Some("Logical Sectors Written") => stats.written = bytes(),
                Some("Logical Sectors Read") => stats.read = bytes(),
                Some("Power-on Hours") => stats.hours = Some(n),
                _ => {}
            }
        }
    }
    out.life.fill(stats);
    out.life.fill(Life {
        hours: v["power_on_time"]["hours"].as_u64(),
        ..Life::default()
    });
    let mut attrs = Life::default();
    for a in v["ata_smart_attributes"]["table"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let Some(raw) = a["raw"]["value"].as_u64() else {
            continue;
        };
        let bytes = || {
            attribute_unit(
                a["name"].as_str().unwrap_or_default(),
                model,
                sector.unwrap_or(0),
            )
            .filter(|u| *u > 0)
            .and_then(|u| raw.checked_mul(u))
        };
        match a["id"].as_u64() {
            // the higher bytes of some disks hold other things
            Some(9) if a["name"] == "Power_On_Hours" => attrs.hours = Some(raw & 0xFFFF_FFFF),
            Some(241) => attrs.written = bytes(),
            Some(242) => attrs.read = bytes(),
            _ => {}
        }
    }
    out.life.fill(attrs);
    Some(out)
}

/// From the first `{` to the last `}`.
fn json_in(text: &str) -> Option<&str> {
    let (a, b) = (text.find('{')?, text.rfind('}')?);
    text.get(a..=b)
}

/// `nvme smart-log -o json`; its versions write the large numbers as numbers or as text.
pub fn parse_nvme(text: &str) -> Life {
    let Some(v) = json_in(text).and_then(|t| serde_json::from_str::<Value>(t).ok()) else {
        return Life::default();
    };
    let n = |key: &str| {
        let x = &v[key];
        x.as_u64()
            .or_else(|| x.as_str()?.replace(',', "").parse().ok())
    };
    let units = |key: &str| n(key).and_then(|n| n.checked_mul(NVME_UNIT));
    Life {
        read: units("data_units_read"),
        written: units("data_units_written"),
        hours: n("power_on_hours"),
    }
}

/// The number after `"key" t` (or `t` on a line of its own) in the plain output of `busctl`.
fn bus_number(text: &str, key: &str) -> Option<u64> {
    let after = text.split_once(&format!("\"{key}\""))?.1;
    after.split_ascii_whitespace().nth(1)?.parse().ok()
}

/// What `udisks2` has: the properties `SmartUpdated` and the hours, and for NVMe the attributes. The bytes of a SATA
/// disk are not taken: it gives only a value computed on an assumed unit of 32 MiB, which is not that of every disk.
pub fn parse_udisks(properties: &str, attributes: &str, nvme: bool) -> Life {
    let mut values = properties
        .lines()
        .filter_map(|l| l.strip_prefix("t ")?.trim().parse::<u64>().ok());
    let (updated, on) = (values.next(), values.next());
    // never read since the daemon runs: nothing is known
    if updated.is_none_or(|u| u == 0) {
        return Life::default();
    }
    let hours = on.filter(|h| *h > 0);
    if nvme {
        Life {
            read: bus_number(attributes, "total_data_read"),
            written: bus_number(attributes, "total_data_written"),
            hours,
        }
    } else {
        Life {
            hours: hours.map(|s| s / 3600),
            ..Life::default()
        }
    }
}

/// A name of a disk as `/proc/diskstats` has it, and nothing a shell could read more into.
pub fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && crate::monitor::is_physical_disk(name)
}

/// The script, for a name that `is_name` has accepted. The path of a `udisks2` object holds the serial number of the
/// disk: it stays in a variable of the script and is not printed.
pub fn script(disk: &str) -> String {
    let nvme = if disk.starts_with("nvme") {
        "command -v nvme >/dev/null 2>&1 && { echo @@nvme; nvme smart-log -o json /dev/$D 2>&1; echo; }\n"
    } else {
        ""
    };
    let (interface, hours, attributes) = if disk.starts_with("nvme") {
        (
            "org.freedesktop.UDisks2.NVMe.Controller",
            "SmartPowerOnHours",
            "echo @@attrs; $B call org.freedesktop.UDisks2 \"$O\" org.freedesktop.UDisks2.NVMe.Controller SmartGetAttributes 'a{sv}' 0 2>/dev/null\n",
        )
    } else {
        (
            "org.freedesktop.UDisks2.Drive.Ata",
            "SmartPowerOnSeconds",
            "",
        )
    };
    format!(
        ": d256 Shell disk health
PATH=$PATH:/usr/local/sbin:/usr/sbin:/sbin; export PATH; LC_ALL=C; export LC_ALL
D={disk}
echo @@uid; id -u
echo @@sector; cat /sys/class/block/$D/queue/logical_block_size 2>/dev/null
echo @@pm; for m in apt-get dnf yum pacman apk opkg zypper; do command -v $m >/dev/null 2>&1 && {{ echo $m; break; }}; done
command -v smartctl >/dev/null 2>&1 && {{ echo @@smartctl; smartctl -j -n standby -i -A -l devstat /dev/$D 2>/dev/null; echo; }}
{nvme}if command -v busctl >/dev/null 2>&1; then
B='busctl --system --auto-start=no'
O=$($B get-property org.freedesktop.UDisks2 /org/freedesktop/UDisks2/block_devices/$D org.freedesktop.UDisks2.Block Drive 2>/dev/null | sed -n 's/^o \"\\(.*\\)\"$/\\1/p')
if [ -n \"$O\" ] && [ \"$O\" != / ]; then
echo @@udisks; $B get-property org.freedesktop.UDisks2 \"$O\" {interface} SmartUpdated {hours} 2>/dev/null
{attributes}fi
fi
echo @@end"
    )
}

fn install_command(manager: &str) -> Option<&'static str> {
    Some(match manager {
        "apt-get" => "apt install smartmontools",
        "dnf" => "dnf install smartmontools",
        "yum" => "yum install smartmontools",
        "pacman" => "pacman -S smartmontools",
        "apk" => "apk add smartmontools",
        "opkg" => "opkg update && opkg install smartmontools",
        "zypper" => "zypper install smartmontools",
        _ => return None,
    })
}

/// What the script has written -> the answer. `None`: it did not run.
pub fn parse_script(disk: &str, out: &str) -> Option<Report> {
    let mut parts: Vec<(&str, String)> = Vec::new();
    for line in out.lines() {
        match line.strip_prefix("@@") {
            Some(name) => parts.push((name.trim(), String::new())),
            None => {
                if let Some((_, text)) = parts.last_mut() {
                    text.push_str(line);
                    text.push('\n');
                }
            }
        }
    }
    let part = |name: &str| parts.iter().find(|p| p.0 == name).map(|p| p.1.as_str());
    let root = part("uid")?.trim() == "0";
    let sector = part("sector").and_then(|s| s.trim().parse().ok());
    let smartctl = part("smartctl").map(|t| parse_smartctl(t, sector));
    // smartctl before 7.0 writes no JSON: as good as none
    let (installed, smart) = match smartctl {
        Some(Some(s)) => (true, s),
        _ => (false, Smartctl::default()),
    };
    let mut life = smart.life;
    if !life.complete() {
        if let Some(t) = part("nvme") {
            life.fill(parse_nvme(t));
        }
    }
    if !life.complete() {
        if let Some(t) = part("udisks") {
            life.fill(parse_udisks(
                t,
                part("attrs").unwrap_or_default(),
                disk.starts_with("nvme"),
            ));
        }
    }
    let why = if smart.asleep {
        "asleep"
    } else if !installed {
        "tools"
    } else if smart.denied || (!root && smart.life == Life::default()) {
        "root"
    } else {
        "silent"
    };
    Some(report(
        life,
        why,
        part("pm").and_then(|p| install_command(p.trim())),
    ))
}

/// The disk of this computer. `None`: no such disk, or it cannot be asked.
#[cfg(unix)]
pub fn local(disk: &str) -> Option<Report> {
    if !is_name(disk) {
        return None;
    }
    let out = std::process::Command::new("sh")
        .arg("-c")
        .arg(script(disk))
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    parse_script(disk, &String::from_utf8_lossy(&out.stdout))
}

/// `disk`: the number of a physical disk.
#[cfg(windows)]
pub fn local(disk: &str) -> Option<Report> {
    crate::windisk::life(disk.parse().ok()?)
}

#[cfg(test)]
#[path = "smart_tests.rs"]
mod tests;
