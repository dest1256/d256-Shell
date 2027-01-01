//! Ready answers of `smartctl`, `nvme` and `udisks2`. The figures of the disks are those of real ones.
use super::*;

const GIB: f64 = (1u64 << 30) as f64;
const TIB: f64 = GIB * 1024.0;

/// An answer of `smartctl -j` about a SATA disk; `attributes`: (id, name, raw); `statistics`: (name, value).
fn sata(
    model: &str,
    attributes: &[(u8, &str, u64)],
    hours: Option<u64>,
    statistics: &[(&str, u64)],
) -> String {
    let mut v = serde_json::json!({
        "json_format_version": [1, 0],
        "smartctl": { "version": [7, 3], "exit_status": 0 },
        "model_name": model,
        "serial_number": "SECRET-SERIAL",
        "logical_block_size": 512,
        "physical_block_size": 4096,
        "in_smartctl_database": true,
        "ata_smart_attributes": { "table": attributes.iter().map(|(id, name, raw)| serde_json::json!(
            { "id": id, "name": name, "value": 99, "raw": { "value": raw, "string": raw.to_string() } })).collect::<Vec<_>>() },
    });
    if let Some(h) = hours {
        v["power_on_time"] = serde_json::json!({ "hours": h });
    }
    if !statistics.is_empty() {
        v["ata_device_statistics"] = serde_json::json!({ "pages": [ { "number": 1, "name": "General Statistics",
            "table": statistics.iter().map(|(name, value)| serde_json::json!(
                { "name": name, "size": 6, "value": value, "flags": { "valid": true } })).collect::<Vec<_>>() } ] });
    }
    serde_json::to_string_pretty(&v).unwrap()
}

fn nvme_smartctl(read: u64, written: u64, hours: u64) -> String {
    serde_json::to_string_pretty(&serde_json::json!({
        "smartctl": { "exit_status": 0 },
        "model_name": "KINGSTON OM3PGP4128P-A0",
        "serial_number": "SECRET-SERIAL",
        "logical_block_size": 512,
        "nvme_smart_health_information_log": { "data_units_read": read, "data_units_written": written, "power_on_hours": hours },
        "power_on_time": { "hours": hours },
    }))
    .unwrap()
}

/// `smartctl -j` that could not: its message, as it writes it.
fn trouble(message: &str) -> String {
    serde_json::to_string_pretty(&serde_json::json!({
        "smartctl": { "messages": [ { "string": message, "severity": "error" } ], "exit_status": 2 },
    }))
    .unwrap()
}

/// What the script writes: the user's number, the package manager and the parts of the sources.
fn script_out(uid: u32, parts: &[(&str, &str)]) -> String {
    let mut out = format!("@@uid\n{uid}\n@@sector\n512\n@@pm\napt-get\n");
    for (name, text) in parts {
        out.push_str(&format!("@@{name}\n{text}\n"));
    }
    out + "@@end\n"
}

fn with_smartctl(uid: u32, answer: &str) -> Report {
    parse_script("sda", &script_out(uid, &[("smartctl", answer)])).unwrap()
}

#[test]
fn an_nvme_disk_counts_in_units_of_512000_bytes() {
    let r = with_smartctl(0, &nvme_smartctl(366_276, 407_513, 5));
    assert_eq!(
        (r.read, r.written, r.hours),
        (Some(187_533_312_000), Some(208_646_656_000), Some(5))
    );
    assert_eq!(format!("{:.1}", r.read.unwrap() as f64 / GIB), "174.7");
    assert_eq!(format!("{:.1}", r.written.unwrap() as f64 / GIB), "194.3");
    assert_eq!((r.why, r.bad_hours, r.install), ("", false, None));
    // the serial number does not get into the answer
    assert!(!serde_json::to_string(&r).unwrap().contains("SECRET"));
}

#[test]
fn samsung_sata_disks_count_attribute_241_in_sectors_and_have_no_242() {
    for (hours, raw) in [(24_792, 17_084_721_800), (9_428, 5_781_731_068)] {
        let r = with_smartctl(
            0,
            &sata(
                "Samsung SSD 870 EVO 1TB",
                &[
                    (9, "Power_On_Hours", hours),
                    (241, "Total_LBAs_Written", raw),
                ],
                Some(hours),
                &[],
            ),
        );
        assert_eq!(
            (r.read, r.written, r.hours),
            (None, Some(raw * 512), Some(hours))
        );
        // one figure is missing: why, and the one there is shown
        assert_eq!(r.why, "silent");
    }
}

#[test]
fn a_disk_without_241_and_242_is_read_from_device_statistics() {
    let r = with_smartctl(
        0,
        &sata(
            "ST500DM002-1BD142",
            &[(9, "Power_On_Hours", 25_120)],
            None,
            &[
                ("Logical Sectors Written", 42_550_932_630),
                ("Logical Sectors Read", 28_463_601_130),
            ],
        ),
    );
    // the hours are not among the statistics here: they are taken from attribute 9
    assert_eq!(r.hours, Some(25_120));
    assert_eq!(format!("{:.1}", r.written.unwrap() as f64 / TIB), "19.8");
    assert_eq!(format!("{:.1}", r.read.unwrap() as f64 / TIB), "13.3");
    assert_eq!(r.why, "");
}

#[test]
fn device_statistics_come_before_the_attributes_and_count_in_the_sector_of_the_disk() {
    let mut text = sata(
        "Samsung SSD 870 EVO 1TB",
        &[(241, "Total_LBAs_Written", 1000)],
        Some(10),
        &[("Logical Sectors Written", 2000)],
    );
    assert_eq!(
        parse_smartctl(&text, None).unwrap().life.written,
        Some(2000 * 512)
    );
    text = text.replace(
        "\"logical_block_size\": 512",
        "\"logical_block_size\": 4096",
    );
    assert_eq!(
        parse_smartctl(&text, Some(512)).unwrap().life.written,
        Some(2000 * 4096)
    );
    // a value the disk marks as not valid is none: the attribute counts
    text = text.replace("\"valid\": true", "\"valid\": false");
    assert_eq!(
        parse_smartctl(&text, None).unwrap().life.written,
        Some(1000 * 4096)
    );
}

#[test]
fn an_hour_counter_of_zero_beside_written_data_is_not_believed() {
    let r = with_smartctl(
        0,
        &sata(
            "ST12000NM0127",
            &[
                (9, "Power_On_Hours", 0),
                (241, "Total_LBAs_Written", 37_225_270_209),
                (242, "Total_LBAs_Read", 29_427_639_293),
            ],
            Some(0),
            &[],
        ),
    );
    assert_eq!(
        (r.read, r.written),
        (Some(29_427_639_293 * 512), Some(37_225_270_209 * 512))
    );
    assert_eq!((r.hours, r.bad_hours, r.why), (None, true, ""));
}

#[test]
fn a_hard_disk_with_all_attributes() {
    let r = with_smartctl(
        0,
        &sata(
            "ST2000VX017-2L9168",
            &[
                (9, "Power_On_Hours", 9_918),
                (241, "Total_LBAs_Written", 7_693_233_056),
                (242, "Total_LBAs_Read", 32_577_367_359),
            ],
            Some(9_918),
            &[],
        ),
    );
    assert_eq!(
        (r.read, r.written, r.hours),
        (
            Some(32_577_367_359 * 512),
            Some(7_693_233_056 * 512),
            Some(9_918)
        )
    );
}

#[test]
fn a_unit_that_is_not_surely_known_gives_no_number() {
    let unit = |name, model| attribute_unit(name, model, 512);
    assert_eq!(unit("Host_Writes_32MiB", "INTEL X"), Some(32 << 20));
    assert_eq!(unit("Lifetime_Writes_GiB", "KINGSTON X"), Some(1 << 30));
    assert_eq!(unit("Total_Writes_GiB", "?"), Some(1 << 30));
    // the same name on a maker that is not known to count so
    assert_eq!(unit("Total_LBAs_Written", "SanDisk SD8SB8U"), None);
    assert_eq!(unit("Total_LBAs_Written", "STORAGE 240"), None);
    assert_eq!(unit("Unknown_Attribute", "Samsung SSD 870"), None);
    assert_eq!(unit("Total_LBAs_Read", "ST12000NM0127"), Some(512));
}

#[test]
fn a_user_without_rights_is_told_that_root_is_needed() {
    let r = with_smartctl(
        1000,
        &trouble("Smartctl open device: /dev/sda failed: Permission denied"),
    );
    assert_eq!(
        (r.read, r.written, r.hours, r.why),
        (None, None, None, "root")
    );
}

#[test]
fn a_sleeping_disk_is_left_asleep() {
    let r = with_smartctl(0, &trouble("Device is in STANDBY mode, exit(2)"));
    assert_eq!((r.written, r.why), (None, "asleep"));
}

#[test]
fn a_usb_bridge_tells_nothing() {
    let r = with_smartctl(
        0,
        &trouble("/dev/sda: Unknown USB bridge [0x0bc2:0x2320 (0x1801)]"),
    );
    assert_eq!((r.written, r.why), (None, "silent"));
}

#[test]
fn without_any_source_smartmontools_is_asked_for_with_the_command_of_the_server() {
    for (manager, command) in [
        ("apt-get", "apt install smartmontools"),
        ("opkg", "opkg update && opkg install smartmontools"),
        ("apk", "apk add smartmontools"),
    ] {
        let out = script_out(0, &[]).replace("apt-get", manager);
        let r = parse_script("sda", &out).unwrap();
        assert_eq!((r.why, r.install), ("tools", Some(command)));
        assert_eq!((r.read, r.written, r.hours), (None, None, None));
    }
    // a smartctl too old to write JSON is as good as none
    let r = with_smartctl(
        0,
        "smartctl 6.6 2017-11-05\n=== START OF INFORMATION SECTION ===",
    );
    assert_eq!(r.why, "tools");
    // a script that did not run says nothing at all
    assert!(parse_script("sda", "").is_none());
}

#[test]
fn nvme_cli_gives_what_smartctl_does_not() {
    let log = r#"{ "critical_warning" : 0, "data_units_read" : 366276, "data_units_written" : "407513", "power_on_hours" : 5 }"#;
    let out = script_out(0, &[("nvme", log)]);
    let r = parse_script("nvme0n1", &out).unwrap();
    assert_eq!(
        (r.read, r.written, r.hours, r.why),
        (Some(187_533_312_000), Some(208_646_656_000), Some(5), "")
    );
    let denied = script_out(1000, &[("nvme", "/dev/nvme0n1: Permission denied")]);
    assert_eq!(parse_script("nvme0n1", &denied).unwrap().written, None);
}

#[test]
fn udisks_gives_an_nvme_disk_whole_and_a_sata_disk_only_its_hours() {
    let attrs = r#"a{sv} 5 "avail_spare" y 100 "total_data_read" t 187533312000 "total_data_written" t 208646656000 "power_cycles" t 12 "temp_sensors" aq 1 310"#;
    let out = script_out(1000, &[("udisks", "t 1798700000\nt 5"), ("attrs", attrs)]);
    let r = parse_script("nvme0n1", &out).unwrap();
    assert_eq!(
        (r.read, r.written, r.hours, r.why),
        (Some(187_533_312_000), Some(208_646_656_000), Some(5), "")
    );
    // SATA: seconds of power; the bytes it computes assume a unit that need not be the disk's
    let out = script_out(1000, &[("udisks", "t 1798700000\nt 89251200")]);
    let r = parse_script("sda", &out).unwrap();
    assert_eq!(
        (r.read, r.written, r.hours, r.why),
        (None, None, Some(24_792), "tools")
    );
    // never updated since the daemon runs: nothing, whatever it says beside
    assert_eq!(
        parse_udisks("t 0\nt 89251200\n", "", false),
        Life::default()
    );
}

#[test]
fn what_one_source_lacks_comes_from_the_next() {
    // smartctl has the bytes but a broken counter of hours: udisks has hours
    let smart = sata(
        "Samsung SSD 870 EVO 1TB",
        &[(241, "Total_LBAs_Written", 1000)],
        Some(0),
        &[],
    );
    let out = script_out(
        0,
        &[("smartctl", &smart), ("udisks", "t 1798700000\nt 7200")],
    );
    let r = parse_script("sda", &out).unwrap();
    assert_eq!(
        (r.written, r.hours, r.bad_hours),
        (Some(512_000), Some(2), false)
    );
}

#[test]
fn the_script_takes_only_the_name_of_a_disk() {
    for good in ["sda", "sdab", "nvme0n1", "vda", "mmcblk0"] {
        assert!(is_name(good), "{good}");
    }
    for bad in [
        "",
        "sda1;reboot",
        "../sda",
        "sda ",
        "SDA",
        "nvme0n1p2",
        "$(id)",
    ] {
        assert!(!is_name(bad), "{bad}");
    }
    let s = script("sda");
    assert!(s.contains("-n standby") && !s.contains("nvme smart-log") && !s.contains("sudo"));
    assert!(s.contains("--auto-start=no") && !s.contains("SmartUpdate "));
    assert!(script("nvme0n1").contains("nvme smart-log -o json"));
}

/// The script itself, by the shell of this computer, against programs made up for it: what each source is asked and
/// that the path of `udisks2` (with the serial number) is not printed.
#[cfg(unix)]
#[test]
fn the_script_runs_in_a_shell_with_made_up_programs() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("d256-smart-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let put = |name: &str, body: &str| {
        let p = dir.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    put(
        "smartctl",
        "echo \"$@\" >\"$(dirname \"$0\")/asked\"; printf '{\"model_name\":\"X\"}'",
    );
    put(
        "busctl",
        r#"case "$*" in *Block\ Drive) echo 'o "/org/freedesktop/UDisks2/drives/X_SECRET"';; *get-property*) echo 't 5'; echo 't 7200';; esac"#,
    );
    let out = std::process::Command::new("sh")
        .arg("-c")
        .arg(script("sda").replace("PATH=$PATH:", &format!("PATH={}:$PATH:", dir.display())))
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(!text.contains("SECRET"), "{text}");
    let r = parse_script("sda", &text).unwrap();
    assert_eq!(r.hours, Some(2), "{text}");
    let asked = std::fs::read_to_string(dir.join("asked")).unwrap();
    assert_eq!(asked.trim(), "-j -n standby -i -A -l devstat /dev/sda");
    std::fs::remove_dir_all(&dir).unwrap();
}
