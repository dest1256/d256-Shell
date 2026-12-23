//! Video cards of a server. NVIDIA: one long-lived `nvidia-smi -q -x -l` per connection, on a channel of the login the
//! monitor already has (never a new one), with a watcher that ends it when its input is closed (the connection closed
//! or lost). AMD and Intel: what `/sys` lets read, nothing is run.
use crate::dirsize::quote;
use crate::localmon::Gpu;
use serde::Serialize;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Seconds between two answers of `nvidia-smi`.
const EVERY: u64 = 2;
/// Older than this: the program does not answer (it hangs, or the server is stuck).
const STALE: Duration = Duration::from_secs(12);
/// A program that ended is started again after this long.
const RETRY: Duration = Duration::from_secs(60);
/// The largest answer kept.
const MOST: usize = 4 << 20;

/// A process that holds video memory.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct GpuProc {
    pub pid: u32,
    pub name: String,
    pub vram: Option<u64>,
    /// The id of the card.
    pub gpu: String,
}

/// The inside of the first `<tag>…</tag>` (the tag may have attributes).
fn inner<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut from = 0;
    loop {
        let start = from + text[from..].find(&open)?;
        let after = start + open.len();
        // "<pid" must not match "<pid_extra"
        match text[after..].chars().next()? {
            '>' | ' ' => {
                let body = after + text[after..].find('>')? + 1;
                let end = body + text[body..].find(&close)?;
                return Some(&text[body..end]);
            }
            _ => from = after,
        }
    }
}

/// Every `<tag>…</tag>` (not nested in themselves).
fn every<'a>(text: &'a str, tag: &str) -> Vec<&'a str> {
    let close = format!("</{tag}>");
    text.split_inclusive(&close)
        .filter_map(|part| inner(part, tag))
        .collect()
}

fn unescape(s: &str) -> String {
    s.trim()
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// The number in front of a value like "29.94 W" or "0 %"; `None` for "N/A" and other words.
fn number(text: Option<&str>) -> Option<f64> {
    text?.split_whitespace().next()?.parse().ok()
}

fn first_number(section: Option<&str>, tags: &[&str]) -> Option<f64> {
    let s = section?;
    tags.iter().find_map(|t| number(inner(s, t)))
}

/// One document of `nvidia-smi -q -x`.
pub fn parse_smi(doc: &str) -> (Vec<Gpu>, Vec<GpuProc>) {
    const MIB: f64 = 1024.0 * 1024.0;
    let (mut cards, mut procs) = (Vec::new(), Vec::new());
    for (i, g) in every(doc, "gpu")
        .into_iter()
        // "<gpu_temp>" and the like are other tags: a card has a name
        .filter(|g| g.contains("<product_name>"))
        .enumerate()
    {
        let id = i.to_string();
        let memory = inner(g, "fb_memory_usage");
        let bytes = |t: &str| first_number(memory, &[t]).map(|m| (m * MIB) as u64);
        // newer drivers call it "gpu_power_readings", older ones "power_readings"
        let power = inner(g, "gpu_power_readings").or_else(|| inner(g, "power_readings"));
        cards.push(Gpu {
            id: id.clone(),
            name: inner(g, "product_name").map(unescape).unwrap_or_default(),
            util: first_number(inner(g, "utilization"), &["gpu_util"]),
            vram_used: bytes("used"),
            vram_total: bytes("total"),
            temp: first_number(inner(g, "temperature"), &["gpu_temp"]),
            power: first_number(
                power,
                &["power_draw", "instant_power_draw", "average_power_draw"],
            ),
            power_limit: first_number(
                power,
                &["current_power_limit", "enforced_power_limit", "power_limit"],
            ),
            fan: number(inner(g, "fan_speed")),
            clock: first_number(inner(g, "clocks"), &["graphics_clock"]),
            ..Default::default()
        });
        for p in every(inner(g, "processes").unwrap_or_default(), "process_info") {
            let Some(pid) = inner(p, "pid").and_then(|v| v.trim().parse().ok()) else {
                continue;
            };
            let path = inner(p, "process_name").map(unescape).unwrap_or_default();
            // the program, without its folder and arguments
            let name = path
                .split(" -")
                .next()
                .unwrap_or_default()
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or_default()
                .to_string();
            procs.push(GpuProc {
                pid,
                name,
                vram: number(inner(p, "used_memory")).map(|m| (m * MIB) as u64),
                gpu: id.clone(),
            });
        }
    }
    (cards, procs)
}

/// Why there are no figures of NVIDIA cards.
#[derive(Debug, Clone, PartialEq)]
pub enum Trouble {
    /// No command can be run over this login (system ssh, a server that only gives SFTP).
    NoCommand,
    NoProgram,
    Failed,
    Silent,
}

impl Trouble {
    pub fn code(&self) -> &'static str {
        match self {
            Trouble::NoCommand => "no_command",
            Trouble::NoProgram => "no_program",
            Trouble::Failed => "failed",
            Trouble::Silent => "silent",
        }
    }
}

#[derive(Default)]
struct Latest {
    cards: Vec<Gpu>,
    procs: Vec<GpuProc>,
    at: Option<Instant>,
    ended: Option<(Instant, Trouble)>,
}

/// The running `nvidia-smi` of a connection. Dropped: the input of the command is closed, which ends it.
pub struct SmiWatch {
    latest: Arc<Mutex<Latest>>,
    started: Instant,
    _input: Option<Input>,
}

struct Input(Option<russh::ChannelWriteHalf<russh::client::Msg>>);

impl Drop for Input {
    fn drop(&mut self) {
        if let (Some(channel), Ok(rt)) = (self.0.take(), tokio::runtime::Handle::try_current()) {
            rt.spawn(async move {
                let _ = channel.eof().await;
                let _ = channel.close().await;
            });
        }
    }
}

/// First line of the answer: the command is really run (and not swallowed by a server that only speaks SFTP).
const MARK: &str = "d256-smi";

/// `$1` is the program, `$2` the seconds between answers. The watcher reads the input of the command: its end means
/// the channel or the connection ended, and the program is killed (a server may not pass signals on).
const SCRIPT: &str = "echo d256-smi; command -v \"$1\" >/dev/null 2>&1 || exit 127; exec 3<&0; \
                      \"$1\" -q -x -l \"$2\" 3<&- </dev/null 2>/dev/null & s=$!; \
                      { cat <&3 >/dev/null; kill $s; sleep 3; kill -9 $s; } >/dev/null 2>&1 & w=$!; \
                      wait $s; r=$?; kill $w 2>/dev/null; exit $r";

pub fn command(program: &str) -> String {
    format!("sh -c '{SCRIPT}' {MARK} {} {EVERY}", quote(program))
}

impl SmiWatch {
    /// A watch that never started.
    pub fn unavailable() -> SmiWatch {
        let latest = Latest {
            ended: Some((Instant::now(), Trouble::NoCommand)),
            ..Default::default()
        };
        SmiWatch {
            latest: Arc::new(Mutex::new(latest)),
            started: Instant::now(),
            _input: None,
        }
    }

    /// Start `program` over a channel of `handle`. The answers are read in the background: a program that hangs
    /// holds nothing up.
    pub async fn start<H: russh::client::Handler>(
        handle: &russh::client::Handle<H>,
        program: &str,
    ) -> Option<SmiWatch> {
        let ch = handle.channel_open_session().await.ok()?;
        let (mut answers, channel) = ch.split();
        channel.exec(true, command(program)).await.ok()?;
        // a server that answers every command with SFTP takes these for a broken packet and ends
        channel.data(&b"\n\n\n\n\n\n\n\n"[..]).await.ok()?;
        let latest = Arc::new(Mutex::new(Latest::default()));
        let shared = latest.clone();
        tokio::spawn(async move {
            let mut text: Vec<u8> = Vec::new();
            let (mut marked, mut code) = (false, None);
            while let Some(message) = answers.wait().await {
                match message {
                    russh::ChannelMsg::Failure => break,
                    russh::ChannelMsg::Data { data } => {
                        text.extend_from_slice(&data);
                        marked = marked || text.windows(MARK.len()).any(|w| w == MARK.as_bytes());
                        const END: &[u8] = b"</nvidia_smi_log>";
                        // whole documents only; the last one counts
                        if let Some(at) = text.windows(END.len()).rposition(|w| w == END) {
                            let done: Vec<u8> = text.drain(..at + END.len()).collect();
                            let done = String::from_utf8_lossy(&done);
                            let doc = done.rfind("<nvidia_smi_log").map_or(&*done, |i| &done[i..]);
                            let (cards, procs) = parse_smi(doc);
                            let mut l = shared.lock().expect("lock");
                            (l.cards, l.procs, l.at) = (cards, procs, Some(Instant::now()));
                        }
                        if text.len() > MOST {
                            text.clear();
                        }
                    }
                    russh::ChannelMsg::ExitStatus { exit_status } => code = Some(exit_status),
                    _ => {}
                }
            }
            let trouble = match code {
                _ if !marked => Trouble::NoCommand,
                Some(126 | 127) => Trouble::NoProgram,
                _ => Trouble::Failed,
            };
            shared.lock().expect("lock").ended = Some((Instant::now(), trouble));
        });
        Some(SmiWatch {
            latest,
            started: Instant::now(),
            _input: Some(Input(Some(channel))),
        })
    }

    /// The program ended long enough ago to be worth starting again.
    pub fn retry(&self) -> bool {
        let l = self.latest.lock().expect("lock");
        l.ended
            .as_ref()
            .is_some_and(|(at, t)| *t != Trouble::NoCommand && at.elapsed() > RETRY)
    }

    /// The last answer. `Ok((empty, …))`: nothing yet, it is too early to say why.
    pub fn read(&self) -> Result<(Vec<Gpu>, Vec<GpuProc>), Trouble> {
        let l = self.latest.lock().expect("lock");
        if let Some((_, t)) = &l.ended {
            return Err(t.clone());
        }
        match l.at {
            Some(at) if at.elapsed() < STALE => Ok((l.cards.clone(), l.procs.clone())),
            None if self.started.elapsed() < STALE => Ok((Vec::new(), Vec::new())),
            _ => Err(Trouble::Silent),
        }
    }
}

// ------------------------------------------------------------------ /sys

/// The vendor of a PCI video card (`/sys/class/drm/cardN/device/vendor`).
pub const NVIDIA: &str = "0x10de";
pub const AMD: &str = "0x1002";
pub const INTEL: &str = "0x8086";

/// "card0" of "card0", "card0-DP-1", "renderD128", "version".
pub fn is_card(name: &str) -> bool {
    name.strip_prefix("card")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The files of one AMD or Intel card (each may be missing or unreadable).
#[derive(Debug, Clone, Default)]
pub struct SysCard {
    pub vendor: String,
    pub product_name: Option<String>,
    pub busy: Option<String>,
    pub vram_used: Option<String>,
    pub vram_total: Option<String>,
    /// `hwmon/*/temp1_input`, millidegrees.
    pub temp: Option<String>,
    /// `hwmon/*/power1_average` or `power1_input`, microwatts.
    pub power: Option<String>,
    pub power_cap: Option<String>,
    pub pwm: Option<String>,
    pub pwm_max: Option<String>,
    /// `hwmon/*/freq1_input`, Hz.
    pub freq_hz: Option<String>,
    /// Intel: `gt_cur_freq_mhz`.
    pub freq_mhz: Option<String>,
}

/// A card from what could be read; `None` when nothing could.
pub fn sys_gpu(c: &SysCard, id: String) -> Option<Gpu> {
    let n = |v: &Option<String>| v.as_deref().and_then(|s| s.trim().parse::<f64>().ok());
    let pwm_max = n(&c.pwm_max).filter(|m| *m > 0.0).unwrap_or(255.0);
    let g = Gpu {
        name: c
            .product_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                let maker = if c.vendor == AMD { "AMD" } else { "Intel" };
                format!("{maker} GPU {id}")
            }),
        id,
        util: n(&c.busy),
        vram_used: n(&c.vram_used).map(|v| v as u64),
        vram_total: n(&c.vram_total).map(|v| v as u64),
        temp: n(&c.temp).map(|v| v / 1000.0),
        power: n(&c.power).map(|v| v / 1_000_000.0),
        power_limit: n(&c.power_cap).map(|v| v / 1_000_000.0),
        fan: n(&c.pwm).map(|v| (v / pwm_max * 100.0).min(100.0)),
        clock: n(&c.freq_hz)
            .map(|v| v / 1_000_000.0)
            .or_else(|| n(&c.freq_mhz)),
        ..Default::default()
    };
    let read = [g.util, g.temp, g.power, g.clock, g.fan]
        .iter()
        .any(Option::is_some)
        || g.vram_used.is_some();
    read.then_some(g)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = r#"<?xml version="1.0" ?>
<nvidia_smi_log>
	<driver_version>550.00</driver_version>
	<gpu id="00000000:01:00.0">
		<product_name>NVIDIA GeForce RTX 3090</product_name>
		<fan_speed>41 %</fan_speed>
		<fb_memory_usage><total>24576 MiB</total><reserved>300 MiB</reserved><used>15000 MiB</used></fb_memory_usage>
		<bar1_memory_usage><total>256 MiB</total><used>5 MiB</used></bar1_memory_usage>
		<utilization><gpu_util>72 %</gpu_util><memory_util>31 %</memory_util></utilization>
		<temperature><gpu_temp>66 C</gpu_temp></temperature>
		<gpu_power_readings><average_power_draw>N/A</average_power_draw><instant_power_draw>262.50 W</instant_power_draw><current_power_limit>350.00 W</current_power_limit></gpu_power_readings>
		<clocks><graphics_clock>1695 MHz</graphics_clock></clocks>
		<max_clocks><graphics_clock>2100 MHz</graphics_clock></max_clocks>
		<processes>
			<process_info><pid>2211</pid><type>C</type><process_name>/usr/bin/ffmpeg -i a</process_name><used_memory>1100 MiB</used_memory></process_info>
			<process_info><pid>3180</pid><type>C</type><process_name>python3</process_name><used_memory>N/A</used_memory></process_info>
		</processes>
	</gpu>
	<gpu id="00000000:02:00.0">
		<product_name>Tesla &amp; T4</product_name>
		<fan_speed>N/A</fan_speed>
		<power_readings><power_draw>28.00 W</power_draw><enforced_power_limit>70.00 W</enforced_power_limit></power_readings>
		<processes>
		</processes>
	</gpu>
</nvidia_smi_log>"#;

    #[test]
    fn the_answer_of_nvidia_smi() {
        let (c, p) = parse_smi(DOC);
        assert_eq!(c.len(), 2);
        let a = &c[0];
        assert_eq!(
            (a.name.as_str(), a.util, a.temp, a.fan),
            (
                "NVIDIA GeForce RTX 3090",
                Some(72.0),
                Some(66.0),
                Some(41.0)
            )
        );
        assert_eq!(
            (a.vram_used, a.vram_total),
            (Some(15000 << 20), Some(24576 << 20))
        );
        assert_eq!(
            (a.power, a.power_limit, a.clock),
            (Some(262.5), Some(350.0), Some(1695.0))
        );
        assert_eq!(c[1].name, "Tesla & T4");
        assert_eq!(
            (c[1].id.as_str(), c[1].fan, c[1].util, c[1].power),
            ("1", None, None, Some(28.0))
        );
        assert_eq!(c[1].power_limit, Some(70.0));
        assert_eq!(
            p,
            [
                GpuProc {
                    pid: 2211,
                    name: "ffmpeg".into(),
                    vram: Some(1100 << 20),
                    gpu: "0".into()
                },
                GpuProc {
                    pid: 3180,
                    name: "python3".into(),
                    vram: None,
                    gpu: "0".into()
                },
            ]
        );
        assert_eq!(parse_smi("garbage <gpu> <pid>").0.len(), 0);
    }

    #[test]
    fn a_card_is_listed_with_what_can_be_read_only() {
        assert!(is_card("card0") && !is_card("card0-DP-1") && !is_card("renderD128"));
        let mut c = SysCard {
            vendor: INTEL.into(),
            ..Default::default()
        };
        assert_eq!(sys_gpu(&c, "0".into()), None);
        c.freq_mhz = Some("350\n".into());
        let g = sys_gpu(&c, "0".into()).unwrap();
        assert_eq!(
            (g.name.as_str(), g.clock, g.util, g.temp),
            ("Intel GPU 0", Some(350.0), None, None)
        );
        let a = SysCard {
            vendor: AMD.into(),
            product_name: Some("AMD Radeon RX 7900\n".into()),
            busy: Some("17\n".into()),
            vram_used: Some("1048576\n".into()),
            vram_total: Some("2097152\n".into()),
            temp: Some("51000\n".into()),
            power: Some("42000000\n".into()),
            pwm: Some("51\n".into()),
            freq_hz: Some("2400000000\n".into()),
            ..Default::default()
        };
        let g = sys_gpu(&a, "1".into()).unwrap();
        assert_eq!(
            (g.util, g.temp, g.power, g.fan, g.clock),
            (Some(17.0), Some(51.0), Some(42.0), Some(20.0), Some(2400.0))
        );
    }

    #[test]
    fn the_program_is_given_as_one_word() {
        let c = command("/tmp/a b/smi");
        assert!(
            c.starts_with("sh -c '") && c.ends_with(" d256-smi '/tmp/a b/smi' 2"),
            "{c}"
        );
    }
}
