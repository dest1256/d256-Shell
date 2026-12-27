//! The name of a processor from `/proc/cpuinfo`. x86 kernels write it there; ARM kernels give only the numbers of the
//! maker and of the core, and the name of the board is in the device tree. MIPS has its own lines.

/// Names of ARM cores by maker ("CPU implementer") and "CPU part" (the kernel's `asm/cputype.h`).
fn core_name(implementer: u32, part: u32) -> Option<&'static str> {
    Some(match (implementer, part) {
        (0x41, 0xb76) => "ARM1176",
        (0x41, 0xc05) => "Cortex-A5",
        (0x41, 0xc07) => "Cortex-A7",
        (0x41, 0xc08) => "Cortex-A8",
        (0x41, 0xc09) => "Cortex-A9",
        (0x41, 0xc0e) => "Cortex-A17",
        (0x41, 0xc0f) => "Cortex-A15",
        (0x41, 0xd03) => "Cortex-A53",
        (0x41, 0xd04) => "Cortex-A35",
        (0x41, 0xd05) => "Cortex-A55",
        (0x41, 0xd07) => "Cortex-A57",
        (0x41, 0xd08) => "Cortex-A72",
        (0x41, 0xd09) => "Cortex-A73",
        (0x41, 0xd0a) => "Cortex-A75",
        (0x41, 0xd0b) => "Cortex-A76",
        (0x41, 0xd0c) => "Neoverse-N1",
        (0x41, 0xd0d) => "Cortex-A77",
        (0x41, 0xd0e) => "Cortex-A76AE",
        (0x41, 0xd40) => "Neoverse-V1",
        (0x41, 0xd41) => "Cortex-A78",
        (0x41, 0xd42) => "Cortex-A78AE",
        (0x41, 0xd44) => "Cortex-X1",
        (0x41, 0xd46) => "Cortex-A510",
        (0x41, 0xd47) => "Cortex-A710",
        (0x41, 0xd48) => "Cortex-X2",
        (0x41, 0xd49) => "Neoverse-N2",
        (0x41, 0xd4b) => "Cortex-A78C",
        (0x41, 0xd4c) => "Cortex-X1C",
        (0x41, 0xd4d) => "Cortex-A715",
        (0x41, 0xd4e) => "Cortex-X3",
        (0x41, 0xd4f) => "Neoverse-V2",
        (0x41, 0xd80) => "Cortex-A520",
        (0x41, 0xd81) => "Cortex-A720",
        (0x41, 0xd82) => "Cortex-X4",
        (0x41, 0xd84) => "Neoverse-V3",
        (0x41, 0xd85) => "Cortex-X925",
        (0x41, 0xd87) => "Cortex-A725",
        (0x41, 0xd8e) => "Neoverse-N3",
        (0x43, 0x0a1) => "ThunderX",
        (0x43, 0x0af) => "ThunderX2",
        (0x46, 0x001) => "A64FX",
        (0x48, 0xd01) => "TaiShan v110",
        (0x4e, 0x004) => "Carmel",
        (0x50, 0x000) => "X-Gene",
        (0x51, 0x001) => "Oryon",
        (0x51, 0x800..=0x805) => "Kryo",
        (0x51, 0xc00) => "Falkor",
        (0x61, 0x022) => "Icestorm",
        (0x61, 0x023) => "Firestorm",
        (0x61, 0x032) => "Blizzard",
        (0x61, 0x033) => "Avalanche",
        (0xc0, 0xac3) => "Ampere-1",
        (0xc0, 0xac4) => "Ampere-1A",
        _ => return None,
    })
}

fn maker(implementer: u32) -> Option<&'static str> {
    Some(match implementer {
        0x41 => "ARM",
        0x42 => "Broadcom",
        0x43 => "Cavium",
        0x46 => "Fujitsu",
        0x48 => "HiSilicon",
        0x4e => "NVIDIA",
        0x50 => "APM",
        0x51 => "Qualcomm",
        0x61 => "Apple",
        0x6d => "Microsoft",
        0xc0 => "Ampere",
        _ => return None,
    })
}

/// The value of the first line `name: value` with exactly this name.
fn field<'a>(cpuinfo: &'a str, name: &str) -> Option<&'a str> {
    cpuinfo.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        (k.trim() == name)
            .then(|| v.trim())
            .filter(|v| !v.is_empty())
    })
}

/// "4 × Cortex-A55 + 4 × Cortex-A76": every kind of core with how many there are, in the order of the file.
/// `None`: not an ARM cpuinfo.
fn arm_cores(cpuinfo: &str) -> Option<String> {
    let hex = |v: &str| u32::from_str_radix(v.trim().trim_start_matches("0x"), 16).ok();
    let mut kinds: Vec<((u32, u32), usize)> = Vec::new();
    let (mut implementer, mut processors, mut seen) = (None, 0usize, 0usize);
    for l in cpuinfo.lines() {
        let Some((k, v)) = l.split_once(':') else {
            continue;
        };
        match k.trim() {
            "processor" => processors += 1,
            "CPU implementer" => implementer = hex(v),
            "CPU part" => {
                if let (Some(i), Some(p)) = (implementer, hex(v)) {
                    seen += 1;
                    match kinds.iter_mut().find(|(k, _)| *k == (i, p)) {
                        Some((_, n)) => *n += 1,
                        None => kinds.push(((i, p), 1)),
                    }
                }
            }
            _ => {}
        }
    }
    // some 32-bit kernels describe the core once, after the list of the processors
    if seen == 1 {
        kinds[0].1 = processors.max(1);
    }
    let names: Vec<String> = kinds
        .iter()
        .map(|&((i, p), n)| {
            let name = core_name(i, p).map(str::to_string).unwrap_or_else(|| {
                let m = maker(i).map(str::to_string);
                format!(
                    "{} 0x{p:03x}",
                    m.unwrap_or_else(|| format!("CPU 0x{i:02x}"))
                )
            });
            if n > 1 {
                format!("{n} × {name}")
            } else {
                name
            }
        })
        .collect();
    (!names.is_empty()).then(|| names.join(" + "))
}

/// What to show as the processor. `board`: `/proc/device-tree/model` (ARM and MIPS boards have one).
/// `None`: nothing is known, and nothing is shown.
pub fn model(cpuinfo: &str, board: Option<&str>) -> Option<String> {
    let board = board
        .map(|b| b.trim_matches(|c: char| c == '\0' || c.is_whitespace()))
        .filter(|b| !b.is_empty());
    let cores = arm_cores(cpuinfo);
    if cores.is_none() {
        // x86
        if let Some(name) = field(cpuinfo, "model name") {
            return Some(name.to_string());
        }
    }
    let cores = cores.or_else(|| field(cpuinfo, "cpu model").map(str::to_string));
    let board = board.map(str::to_string).or_else(|| {
        ["Model", "machine", "Hardware", "system type"]
            .iter()
            .find_map(|k| field(cpuinfo, k))
            .map(str::to_string)
    });
    let parts: Vec<String> = [cores, board].into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// The average of the `cpufreq` readings (kHz, one per core) in MHz.
pub fn mhz_of_khz<'a>(readings: impl Iterator<Item = &'a str>) -> Option<f64> {
    let v: Vec<f64> = readings
        .filter_map(|r| r.trim().parse().ok())
        .filter(|k: &f64| *k > 0.0)
        .collect();
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64 / 1000.0)
}

/// Where a core tells its frequency; the second file is readable only by root on most systems.
pub const CUR_FREQ: [&str; 2] = ["scaling_cur_freq", "cpuinfo_cur_freq"];

/// The cores to ask out of `count`: all of them up to 64, else 64 spread over the whole.
pub fn asked_cores(count: usize) -> impl Iterator<Item = usize> {
    (0..count).step_by(count.div_ceil(64).max(1))
}

pub fn freq_path(core: usize, file: &str) -> String {
    format!("/sys/devices/system/cpu/cpu{core}/cpufreq/{file}")
}

#[cfg(test)]
mod tests {
    // The cpuinfo texts are written after the format of these systems; they are not captured from real devices.
    use super::*;

    fn blocks(n: usize, from: usize, implementer: &str, part: &str) -> String {
        (from..from + n)
            .map(|i| format!("processor\t: {i}\nBogoMIPS\t: 108.00\nFeatures\t: fp asimd\nCPU implementer\t: {implementer}\nCPU architecture: 8\nCPU variant\t: 0x0\nCPU part\t: {part}\nCPU revision\t: 3\n\n"))
            .collect()
    }

    #[test]
    fn raspberry_pi() {
        let pi4 = blocks(4, 0, "0x41", "0xd08")
            + "Hardware\t: BCM2835\nRevision\t: c03114\nModel\t\t: Raspberry Pi 4 Model B Rev 1.4\n";
        assert_eq!(
            model(&pi4, None).unwrap(),
            "4 × Cortex-A72 · Raspberry Pi 4 Model B Rev 1.4"
        );
        assert_eq!(
            model(&pi4, Some("Raspberry Pi 4 Model B Rev 1.4\0")).unwrap(),
            "4 × Cortex-A72 · Raspberry Pi 4 Model B Rev 1.4"
        );
        // 32-bit: "model name" is only the architecture
        let pi4_32: String = (0..4)
            .map(|i| format!("processor\t: {i}\nmodel name\t: ARMv7 Processor rev 3 (v7l)\nCPU implementer\t: 0x41\nCPU part\t: 0xd08\n\n"))
            .collect::<String>()
            + "Hardware\t: BCM2711\n";
        assert_eq!(model(&pi4_32, None).unwrap(), "4 × Cortex-A72 · BCM2711");
        let zero = "processor\t: 0\nmodel name\t: ARMv6-compatible processor rev 7 (v6l)\nCPU implementer\t: 0x41\nCPU part\t: 0xb76\n\nHardware\t: BCM2835\nModel\t\t: Raspberry Pi Zero W Rev 1.1\n";
        assert_eq!(
            model(zero, None).unwrap(),
            "ARM1176 · Raspberry Pi Zero W Rev 1.1"
        );
    }

    #[test]
    fn openwrt() {
        assert_eq!(
            model(&blocks(4, 0, "0x41", "0xd03"), Some("Bananapi BPI-R3\n\0")).unwrap(),
            "4 × Cortex-A53 · Bananapi BPI-R3"
        );
        let mips = "system type\t\t: MediaTek MT7621 ver:1 eco:3\nmachine\t\t\t: Xiaomi Mi Router 3G\nprocessor\t\t: 0\ncpu model\t\t: MIPS 1004Kc V2.15\nBogoMIPS\t\t: 586.13\n";
        assert_eq!(
            model(mips, None).unwrap(),
            "MIPS 1004Kc V2.15 · Xiaomi Mi Router 3G"
        );
    }

    #[test]
    fn ampere_and_mixed_cores() {
        assert_eq!(
            model(&blocks(80, 0, "0x41", "0xd0c"), None).unwrap(),
            "80 × Neoverse-N1"
        );
        assert_eq!(
            model(&blocks(2, 0, "0xc0", "0xac3"), None).unwrap(),
            "2 × Ampere-1"
        );
        let big_little = blocks(4, 0, "0x41", "0xd05") + &blocks(4, 4, "0x41", "0xd0b");
        assert_eq!(
            model(&big_little, Some("Radxa ROCK 5B")).unwrap(),
            "4 × Cortex-A55 + 4 × Cortex-A76 · Radxa ROCK 5B"
        );
        assert_eq!(
            model(&blocks(1, 0, "0x41", "0xfff"), None).unwrap(),
            "ARM 0xfff"
        );
    }

    #[test]
    fn x86_and_nothing_known() {
        let x86 =
            "processor\t: 0\nmodel\t\t: 85\nmodel name\t: Intel(R) Xeon(R) CPU\ncpu MHz\t: 2100\n";
        assert_eq!(model(x86, None).unwrap(), "Intel(R) Xeon(R) CPU");
        assert_eq!(model("processor\t: 0\n", None), None);
        assert_eq!(
            model("", Some("Some board\0")).as_deref(),
            Some("Some board")
        );
    }

    #[test]
    fn frequency_from_cpufreq() {
        assert_eq!(
            mhz_of_khz(["1500000\n", "600000\n", "junk"].into_iter()),
            Some(1050.0)
        );
        assert_eq!(mhz_of_khz(std::iter::empty()), None);
        assert_eq!(asked_cores(8).count(), 8);
        assert_eq!(asked_cores(96).count(), 48);
        assert_eq!(asked_cores(0).count(), 0);
    }
}
