//! Windows side of the local monitor. Two sources, chosen in the settings: Windows itself (processor, frequency,
//! disks, network, processes; this works when the performance counters of the computer are damaged) and the
//! performance counters in `winpdh.rs` (the only source of the video load). "Automatic" asks Windows first and the
//! counters only for what Windows did not give. None of it needs an administrator, and nothing is changed.
//! What cannot be read is sent as "no value" with the reason, never as zero.
use crate::localmon::{disk_name, parse_luid, pick, Adapter, GpuProcs, Picked, Proc, WinSource};
use crate::netinfo::{self, counter_key};
use crate::windisk;
use crate::winpdh::{self, Counters, Wanted};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use windows_sys::Wdk::Graphics::Direct3D::{
    D3DKMTCloseAdapter, D3DKMTEnumAdapters2, D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo,
    D3DKMT_ADAPTERINFO, D3DKMT_ADAPTERREGISTRYINFO, D3DKMT_ADAPTERTYPE, D3DKMT_CLOSEADAPTER,
    D3DKMT_ENUMADAPTERS2, D3DKMT_OPENADAPTERFROMLUID, D3DKMT_QUERYADAPTERINFO,
    KMTQAITYPE_ADAPTERREGISTRYINFO, KMTQAITYPE_ADAPTERTYPE,
};
use windows_sys::Wdk::System::SystemInformation::NtQuerySystemInformation;
use windows_sys::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetAdaptersAddresses, GetIfTable2, GetIpForwardTable2, GAA_FLAG_SKIP_ANYCAST,
    GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH, MIB_IF_TABLE2,
    MIB_IPFORWARD_TABLE2,
};
use windows_sys::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6,
};
use windows_sys::Win32::System::Power::{
    CallNtPowerInformation, ProcessorInformation, PROCESSOR_POWER_INFORMATION,
};
use windows_sys::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows_sys::Win32::System::SystemInformation::{
    GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};

/// `SystemProcessorPerformanceInformation`: times of one logical processor in 100 ns; the kernel time includes idle.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CpuTimes {
    idle: i64,
    kernel: i64,
    user: i64,
    dpc: i64,
    interrupt: i64,
    interrupts: u32,
}

/// The beginning of `SYSTEM_PROCESS_INFORMATION` (the layout Task Manager relies on).
#[repr(C)]
#[derive(Clone, Copy)]
struct ProcessEntry {
    next: u32,
    threads: u32,
    private_working_set: i64,
    hard_faults: u32,
    threads_high: u32,
    cycles: u64,
    created: i64,
    user: i64,
    kernel: i64,
    name_len: u16,
    name_max: u16,
    name: *const u16,
    priority: i32,
    pid: usize,
}

const PROCESSOR_TIMES: i32 = 8;
const PROCESS_LIST: i32 = 5;
const LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;

fn cpu_times() -> Vec<CpuTimes> {
    let mut v = vec![CpuTimes::default(); 256];
    let mut got = 0u32;
    // SAFETY: a buffer of plain structures and its size in bytes.
    let r = unsafe {
        NtQuerySystemInformation(
            PROCESSOR_TIMES,
            v.as_mut_ptr().cast(),
            std::mem::size_of_val(v.as_slice()) as u32,
            &mut got,
        )
    };
    if r != 0 {
        return Vec::new();
    }
    v.truncate(got as usize / std::mem::size_of::<CpuTimes>());
    v
}

/// Average current frequency of the logical processors, MHz.
fn cpu_mhz() -> Option<f64> {
    // SAFETY: zeroed plain structures.
    let mut v: Vec<PROCESSOR_POWER_INFORMATION> = vec![unsafe { std::mem::zeroed() }; 256];
    // SAFETY: an output buffer and its size in bytes; no input.
    let r = unsafe {
        CallNtPowerInformation(
            ProcessorInformation,
            std::ptr::null(),
            0,
            v.as_mut_ptr().cast(),
            std::mem::size_of_val(v.as_slice()) as u32,
        )
    };
    if r != 0 {
        return None;
    }
    let f: Vec<f64> = v
        .iter()
        .map(|p| f64::from(p.CurrentMhz))
        .filter(|m| *m > 0.0)
        .collect();
    (!f.is_empty()).then(|| f.iter().sum::<f64>() / f.len() as f64)
}

/// One process: pid, start time, name, processor time used so far (100 ns), private working set.
struct RawProc {
    pid: u32,
    created: i64,
    name: String,
    time: u64,
    mem: u64,
    threads: u32,
}

fn process_list() -> Vec<RawProc> {
    // u64 elements keep the buffer aligned for the entries
    let mut buf: Vec<u64> = vec![0; 64 * 1024];
    let mut got = 0u32;
    let mut tries = 0;
    loop {
        // SAFETY: the buffer and its size in bytes.
        let r = unsafe {
            NtQuerySystemInformation(
                PROCESS_LIST,
                buf.as_mut_ptr().cast(),
                (buf.len() * 8) as u32,
                &mut got,
            )
        };
        if r == 0 {
            break;
        }
        tries += 1;
        if r != LENGTH_MISMATCH || tries > 4 {
            return Vec::new();
        }
        // processes may be started meanwhile: some room to spare
        buf = vec![0; (got as usize) / 8 + 16 * 1024];
    }
    let mut out = Vec::new();
    let mut at = 0usize;
    let bytes = buf.len() * 8;
    while at + std::mem::size_of::<ProcessEntry>() <= bytes {
        // SAFETY: the entry lies inside the buffer and starts where the previous one said.
        let e = unsafe {
            buf.as_ptr()
                .cast::<u8>()
                .add(at)
                .cast::<ProcessEntry>()
                .read_unaligned()
        };
        // pid 0 is the idle "process"
        if e.pid != 0 {
            let name = if e.name.is_null() {
                String::new()
            } else {
                // SAFETY: the name points into the same buffer and has this many bytes.
                String::from_utf16_lossy(unsafe {
                    std::slice::from_raw_parts(e.name, usize::from(e.name_len) / 2)
                })
            };
            let name = name.strip_suffix(".exe").unwrap_or(&name).to_string();
            out.push(RawProc {
                pid: e.pid as u32,
                created: e.created,
                name,
                time: (e.user.max(0) + e.kernel.max(0)) as u64,
                mem: e.private_working_set.max(0) as u64,
                threads: e.threads,
            });
        }
        if e.next == 0 {
            break;
        }
        at += e.next as usize;
    }
    out
}

/// The hardware video adapters, named as the counters name them.
fn video_adapters() -> Vec<String> {
    // SAFETY: zeroed plain structures.
    let mut list: [D3DKMT_ADAPTERINFO; 16] = unsafe { std::mem::zeroed() };
    let mut all = D3DKMT_ENUMADAPTERS2 {
        NumAdapters: list.len() as u32,
        pAdapters: list.as_mut_ptr(),
    };
    // SAFETY: room for NumAdapters entries.
    if unsafe { D3DKMTEnumAdapters2(&mut all) } != 0 {
        return Vec::new();
    }
    list.iter()
        .take(all.NumAdapters as usize)
        .filter_map(|a| {
            // SAFETY: a zeroed plain structure.
            let mut kind: D3DKMT_ADAPTERTYPE = unsafe { std::mem::zeroed() };
            let mut q = D3DKMT_QUERYADAPTERINFO {
                hAdapter: a.hAdapter,
                Type: KMTQAITYPE_ADAPTERTYPE,
                pPrivateDriverData: std::ptr::addr_of_mut!(kind).cast(),
                PrivateDriverDataSize: std::mem::size_of::<D3DKMT_ADAPTERTYPE>() as u32,
            };
            // SAFETY: the data pointer and size describe `kind`; the handle came from the list.
            let known = unsafe { D3DKMTQueryAdapterInfo(&mut q) } == 0;
            let close = D3DKMT_CLOSEADAPTER {
                hAdapter: a.hAdapter,
            };
            // SAFETY: each handle of the list is closed once.
            unsafe { D3DKMTCloseAdapter(&close) };
            // bit 2: a software renderer ("Microsoft Basic Render Driver")
            // SAFETY: the union is one 32-bit set of flags.
            let software = known && unsafe { kind.Anonymous.Value } & 0b100 != 0;
            (!software).then(|| {
                format!(
                    "luid_0x{:08x}_0x{:08x}",
                    a.AdapterLuid.HighPart, a.AdapterLuid.LowPart
                )
            })
        })
        .collect()
}

/// The name of a video adapter as its driver gives it.
fn video_adapter_name(high: i32, low: u32) -> Option<String> {
    // SAFETY: zeroed plain structures, filled in below.
    let mut open: D3DKMT_OPENADAPTERFROMLUID = unsafe { std::mem::zeroed() };
    open.AdapterLuid.HighPart = high;
    open.AdapterLuid.LowPart = low;
    // SAFETY: a valid structure with the LUID set.
    if unsafe { D3DKMTOpenAdapterFromLuid(&mut open) } != 0 {
        return None;
    }
    // SAFETY: a zeroed plain structure.
    let mut info: D3DKMT_ADAPTERREGISTRYINFO = unsafe { std::mem::zeroed() };
    let mut q = D3DKMT_QUERYADAPTERINFO {
        hAdapter: open.hAdapter,
        Type: KMTQAITYPE_ADAPTERREGISTRYINFO,
        pPrivateDriverData: std::ptr::addr_of_mut!(info).cast(),
        PrivateDriverDataSize: std::mem::size_of::<D3DKMT_ADAPTERREGISTRYINFO>() as u32,
    };
    // SAFETY: the data pointer and size describe `info`.
    let status = unsafe { D3DKMTQueryAdapterInfo(&mut q) };
    let close = D3DKMT_CLOSEADAPTER {
        hAdapter: open.hAdapter,
    };
    // SAFETY: the handle opened above, closed once.
    unsafe { D3DKMTCloseAdapter(&close) };
    if status != 0 {
        return None;
    }
    let text = info.AdapterString;
    let len = text.iter().position(|c| *c == 0).unwrap_or(text.len());
    let name = String::from_utf16_lossy(&text[..len]).trim().to_string();
    (!name.is_empty()).then_some(name)
}

/// A network adapter with its counters.
pub(crate) struct Iface {
    pub net: netinfo::Adapter,
    pub rx: u64,
    pub tx: u64,
}

fn wide(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: a zero-terminated string of the system.
    unsafe {
        let len = (0..512).take_while(|i| *p.add(*i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
            .trim()
            .to_string()
    }
}

/// Counters and hardware flags by interface index: (flags, media state, received, sent).
fn counters_by_index() -> HashMap<u32, (u8, i32, u64, u64)> {
    let mut out = HashMap::new();
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: a valid out pointer; the table is freed below.
    if unsafe { GetIfTable2(&mut table) } != 0 || table.is_null() {
        return out;
    }
    // SAFETY: the table holds NumEntries rows.
    let rows = unsafe {
        std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize)
    };
    for r in rows {
        out.insert(
            r.InterfaceIndex,
            (
                r.InterfaceAndOperStatusFlags._bitfield,
                r.MediaConnectState,
                r.InOctets,
                r.OutOctets,
            ),
        );
    }
    // SAFETY: the table from GetIfTable2, freed once.
    unsafe { FreeMibTable(table.cast()) };
    out
}

/// The interfaces that carry a default route.
fn default_route_indexes() -> std::collections::HashSet<u32> {
    let mut out = std::collections::HashSet::new();
    let mut table: *mut MIB_IPFORWARD_TABLE2 = std::ptr::null_mut();
    // SAFETY: a valid out pointer; the table is freed below.
    if unsafe { GetIpForwardTable2(AF_UNSPEC, &mut table) } != 0 || table.is_null() {
        return out;
    }
    // SAFETY: the table holds NumEntries rows.
    let rows = unsafe {
        std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize)
    };
    for r in rows {
        if r.DestinationPrefix.PrefixLength == 0 && !r.Loopback {
            out.insert(r.InterfaceIndex);
        }
    }
    // SAFETY: the table from GetIpForwardTable2, freed once.
    unsafe { FreeMibTable(table.cast()) };
    out
}

/// Every adapter Windows has bound to the network stack (loopback left out), and those with a default route.
pub(crate) fn interfaces() -> Option<(Vec<Iface>, std::collections::BTreeSet<String>)> {
    const FLAGS: u32 = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size: u32 = 32 * 1024;
    // 8-byte aligned room for the list
    let mut buf: Vec<u64> = Vec::new();
    let mut code = 111; // ERROR_BUFFER_OVERFLOW
    for _ in 0..3 {
        buf.resize((size as usize).div_ceil(8), 0);
        // SAFETY: the buffer holds `size` bytes.
        code = unsafe {
            GetAdaptersAddresses(
                u32::from(AF_UNSPEC),
                FLAGS,
                std::ptr::null(),
                buf.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if code != 111 {
            break;
        }
    }
    if code != 0 {
        return None;
    }
    let counters = counters_by_index();
    let default = default_route_indexes();
    let mut routes = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    let mut p = buf.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
    while !p.is_null() {
        // SAFETY: an entry of the list in `buf`.
        let a = unsafe { &*p };
        p = a.Next;
        if a.IfType == 24 {
            continue;
        }
        // SAFETY: the union holds the index in this structure.
        let mut index = unsafe { a.Anonymous1.Anonymous.IfIndex };
        if index == 0 {
            index = a.Ipv6IfIndex;
        }
        let (flags, media, rx, tx) = counters.get(&index).copied().unwrap_or((0, 0, 0, 0));
        let name = wide(a.Description);
        let up = a.OperStatus == 1;
        let (group, kind, state) = netinfo::windows(&netinfo::WinFacts {
            name: name.clone(),
            if_type: a.IfType,
            hardware: flags & 1 != 0,
            up,
            disconnected: media == 2 || a.OperStatus == 2,
        });
        let mut v4 = Vec::new();
        let mut v6 = Vec::new();
        let mut u = a.FirstUnicastAddress;
        while !u.is_null() {
            // SAFETY: an entry of the address list in `buf`.
            let one = unsafe { &*u };
            u = one.Next;
            let sa = one.Address.lpSockaddr;
            if sa.is_null() {
                continue;
            }
            // SAFETY: the family says which structure it is.
            unsafe {
                if (*sa).sa_family == AF_INET {
                    let s = (*sa.cast::<SOCKADDR_IN>()).sin_addr.S_un.S_addr;
                    let ip = std::net::Ipv4Addr::from(s.to_ne_bytes());
                    if !ip.is_link_local() {
                        v4.push(ip.to_string());
                    }
                } else if (*sa).sa_family == AF_INET6 {
                    let ip =
                        std::net::Ipv6Addr::from((*sa.cast::<SOCKADDR_IN6>()).sin6_addr.u.Byte);
                    if ip.segments()[0] & 0xffc0 != 0xfe80 {
                        v6.push(ip.to_string());
                    }
                }
            }
        }
        v4.append(&mut v6);
        let mac = &a.PhysicalAddress[..(a.PhysicalAddressLength as usize).min(8)];
        if up && default.contains(&index) && !netinfo::transition_tunnel(&name) {
            routes.insert(name.clone());
        }
        out.push(Iface {
            net: netinfo::Adapter {
                label: Some(wide(a.FriendlyName)).filter(|l| !l.is_empty()),
                name,
                group,
                kind,
                state,
                speed_mbit: (up && a.ReceiveLinkSpeed > 0 && a.ReceiveLinkSpeed != u64::MAX)
                    .then_some((a.ReceiveLinkSpeed / 1_000_000) as i64),
                ips: v4,
                mac: (!mac.is_empty()).then(|| {
                    mac.iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<Vec<_>>()
                        .join(":")
                }),
                ..Default::default()
            },
            rx,
            tx,
        });
    }
    Some((out, routes))
}

pub struct WinCounters {
    source: WinSource,
    pdh: Counters,
    /// The counters that are opened: those of the chosen source, and whatever Windows itself failed to give.
    wanted: Wanted,
    /// What a disk is does not change while it stays connected: asked once (and again with the next description).
    disks: HashMap<u32, Option<windisk::Props>>,
    /// pid -> (start time, processor time) and the time of all processors at the previous sample.
    proc_prev: HashMap<u32, (i64, u64)>,
    /// Threads of all processes in the last sample that listed them.
    threads: Option<u64>,
    total_prev: Option<u64>,
    adapters: Vec<Adapter>,
    names: std::sync::Mutex<HashMap<String, Option<String>>>,
    gpu_procs: GpuProcs,
    procs: Vec<Proc>,
    temp: Option<f64>,
}

impl WinCounters {
    pub fn new(source: WinSource) -> Self {
        Self::with_counters(source, true)
    }

    /// `counters: false`: as on a computer where none of the performance counters can be used.
    pub(crate) fn with_counters(source: WinSource, counters: bool) -> Self {
        let pdh_only = source == WinSource::Counters;
        let wanted = Wanted {
            cpu: pdh_only,
            mhz: pdh_only,
            disks: pdh_only,
            net: pdh_only,
            procs: pdh_only,
            // Windows gives no video load by a plain call
            gpu: source != WinSource::Direct,
        };
        let mut pdh = Counters::new(!counters);
        pdh.collect(wanted);
        Self {
            source,
            pdh,
            wanted,
            disks: HashMap::new(),
            proc_prev: HashMap::new(),
            threads: None,
            total_prev: None,
            adapters: Vec::new(),
            names: Default::default(),
            gpu_procs: HashMap::new(),
            procs: Vec::new(),
            temp: None,
        }
    }

    pub fn source(&self) -> WinSource {
        self.source
    }

    /// The physical disks with their drive letters, and what each of them is.
    fn found_disks(&mut self, refresh: bool) -> Vec<(u32, String, windisk::Props)> {
        if refresh {
            self.disks.clear();
        }
        let mut letters: BTreeMap<u32, Vec<String>> = BTreeMap::new();
        for (root, remote) in crate::space::local_drives() {
            let letter = root.trim_end_matches('\\').to_string();
            if !remote {
                for n in windisk::volume_disks(&letter) {
                    letters.entry(n).or_default().push(letter.clone());
                }
            }
        }
        let present: Vec<u32> = windisk::numbers().collect();
        self.disks.retain(|n, _| present.contains(n));
        present
            .into_iter()
            .filter_map(|n| {
                let p = self
                    .disks
                    .entry(n)
                    .or_insert_with(|| windisk::props(n))
                    .clone()?;
                let name = disk_name(n, letters.get(&n).map_or(&[][..], Vec::as_slice));
                Some((n, name, p))
            })
            .collect()
    }

    /// The processes with their share of the time all processors had since the previous sample.
    fn direct_processes(&mut self, total: u64) -> Option<Vec<Proc>> {
        let list = process_list();
        self.threads = (!list.is_empty()).then(|| list.iter().map(|p| u64::from(p.threads)).sum());
        if list.is_empty() || total == 0 {
            return None;
        }
        let spent = self.total_prev.map(|p| total.saturating_sub(p));
        let out = match spent {
            Some(spent) if spent > 0 => list
                .iter()
                .filter_map(|p| {
                    let (created, before) = *self.proc_prev.get(&p.pid)?;
                    (created == p.created).then(|| Proc {
                        pid: p.pid,
                        name: p.name.clone(),
                        cpu: (p.time.saturating_sub(before) as f64 / spent as f64 * 100.0)
                            .clamp(0.0, 100.0),
                        mem: p.mem,
                        gpu: None,
                        vram: None,
                    })
                })
                .collect(),
            _ => Vec::new(),
        };
        self.total_prev = Some(total);
        self.proc_prev = list
            .into_iter()
            .map(|p| (p.pid, (p.created, p.time)))
            .collect();
        Some(out)
    }

    pub fn sample(&mut self, with_info: bool) -> Value {
        self.pdh.collect(self.wanted);
        let source = self.source;
        // in "Automatic" a counter is only opened once Windows itself has failed to give the figure
        let mut wanted = self.wanted;
        let pdh = &mut self.pdh;
        let fail = winpdh::code;

        // processor: cumulative [busy, total] milliseconds of every logical processor
        let times = cpu_times();
        let all_total: u64 = times
            .iter()
            .map(|t| (t.kernel + t.user).max(0) as u64)
            .sum();
        let cpu: Picked<winpdh::Cores> = pick(
            source,
            || {
                (!times.is_empty()).then(|| {
                    times
                        .iter()
                        .map(|t| {
                            let total = (t.kernel + t.user).max(0) as u64;
                            let busy = total.saturating_sub(t.idle.max(0) as u64);
                            [busy / 10_000, total / 10_000]
                        })
                        .collect()
                })
            },
            || {
                wanted.cpu = true;
                pdh.cores().map_err(fail)
            },
        );
        let mhz = pick(source, cpu_mhz, || {
            wanted.mhz = true;
            pdh.mhz()
                .map_err(fail)?
                .ok_or_else(|| "counters:no data".to_string())
        });
        // what the adapters are comes from Windows itself with either source; the source gives the traffic
        let (mut facts, routes) =
            interfaces().map_or_else(|| (None, Default::default()), |(l, r)| (Some(l), r));
        let ifaces = pick(
            source,
            || {
                facts
                    .as_ref()
                    .map(|l| l.iter().map(|i| (i.net.name.clone(), i.rx, i.tx)).collect())
            },
            || {
                wanted.net = true;
                pdh.ifaces().map_err(fail)
            },
        );
        let found = if source == WinSource::Counters {
            Vec::new()
        } else {
            self.found_disks(with_info)
        };
        let pdh = &mut self.pdh;
        let disks: Picked<Vec<(String, Option<[u64; 8]>)>> = pick(
            source,
            || {
                (!found.is_empty()).then(|| {
                    found
                        .iter()
                        .map(|(n, name, _)| {
                            let c = windisk::activity(*n).map(|a| {
                                [
                                    a.reads,
                                    a.read_bytes / 512,
                                    a.read_ms,
                                    a.writes,
                                    a.write_bytes / 512,
                                    a.write_ms,
                                    a.busy_ms,
                                    a.queue,
                                ]
                            });
                            (name.clone(), c)
                        })
                        .collect()
                })
            },
            || {
                wanted.disks = true;
                Ok(pdh
                    .disks()
                    .map_err(fail)?
                    .into_iter()
                    .map(|(n, c)| (n, Some(c)))
                    .collect())
            },
        );

        // processes
        let procs = if source == WinSource::Counters {
            self.threads = None;
            None
        } else {
            self.direct_processes(all_total)
        };
        let pdh = &mut self.pdh;
        let ncores = cpu.value.as_ref().map_or(times.len(), Vec::len);
        let procs = pick(
            source,
            || procs,
            || {
                wanted.procs = true;
                pdh.processes(ncores).map_err(fail)
            },
        );

        // video cards: only the counters give their load
        let gpu = if source == WinSource::Direct {
            Picked {
                value: None,
                used: None,
                why: Some("direct:video".to_string()),
            }
        } else {
            match pdh.gpu() {
                Ok(v) => Picked {
                    value: Some(v),
                    used: Some("counters"),
                    why: None,
                },
                Err(r) => Picked {
                    value: None,
                    used: None,
                    why: Some(fail(r)),
                },
            }
        };
        self.temp = pdh.temp();
        self.wanted = wanted;
        (self.adapters, self.gpu_procs) = gpu.value.unwrap_or_default();
        // no figures for the video cards: they are still listed
        if self.adapters.is_empty() {
            self.adapters = video_adapters()
                .into_iter()
                .map(|id| (id, BTreeMap::new(), None))
                .collect();
        }
        self.procs = procs.value.unwrap_or_default();

        // memory
        // SAFETY: zeroed plain structs with their size field set.
        let mut ms: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        ms.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        let mut pi: PERFORMANCE_INFORMATION = unsafe { std::mem::zeroed() };
        pi.cb = std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32;
        // SAFETY: valid pointers to initialised structs.
        let (ok_m, ok_p) = unsafe {
            (
                GlobalMemoryStatusEx(&mut ms) != 0,
                GetPerformanceInfo(&mut pi, pi.cb) != 0,
            )
        };
        let mem = ok_m.then(|| {
            let cache = if ok_p { pi.SystemCache as u64 * pi.PageSize as u64 } else { 0 };
            json!({
                "total": ms.ullTotalPhys, "available": ms.ullAvailPhys, "free": ms.ullAvailPhys.saturating_sub(cache.min(ms.ullAvailPhys)),
                "cached": cache.min(ms.ullTotalPhys),
                "swap_total": ms.ullTotalPageFile.saturating_sub(ms.ullTotalPhys),
                "swap_free": ms.ullAvailPageFile.saturating_sub(ms.ullAvailPhys),
            })
        });

        let cores = cpu.value.unwrap_or_default();
        let total = (!cores.is_empty()).then(|| {
            cores
                .iter()
                .fold([0u64; 2], |a, c| [a[0] + c[0], a[1] + c[1]])
        });
        // every adapter Windows knows, and what the source counts for it
        let cards: Vec<(String, u64, u64)> = ifaces.value.unwrap_or_default();
        let mut known: HashMap<String, (u64, u64)> = cards
            .iter()
            .map(|(n, rx, tx)| (counter_key(n), (*rx, *tx)))
            .collect();
        let mut nets: Vec<netinfo::Adapter> = Vec::new();
        let mut traffic: Vec<(String, u64, u64)> = Vec::new();
        for i in facts.take().unwrap_or_default() {
            let (rx, tx) = known.remove(&counter_key(&i.net.name)).unwrap_or((0, 0));
            if !cards.is_empty() {
                traffic.push((i.net.name.clone(), rx, tx));
                nets.push(i.net);
            }
        }
        for (name, rx, tx) in cards {
            if known.remove(&counter_key(&name)).is_some() {
                nets.push(netinfo::Adapter {
                    name: name.clone(),
                    ..Default::default()
                });
                traffic.push((name, rx, tx));
            }
        }
        let net_by = netinfo::finish(&mut nets, &routes);
        let net = (!traffic.is_empty()).then(|| json!({ "rx": 0, "tx": 0 }));
        let disk_list: Vec<Value> = disks
            .value
            .unwrap_or_default()
            .iter()
            .map(|(name, c)| match c {
                Some(c) => json!({ "name": name, "c": c }),
                None => json!({ "name": name }),
            })
            .collect();
        let used = json!({ "cpu": cpu.used, "mhz": mhz.used, "disks": disks.used, "net": ifaces.used, "procs": procs.used, "gpu": gpu.used });
        let mut why = serde_json::Map::new();
        for (key, reason) in [
            ("cpu", cpu.why),
            ("mhz", mhz.why),
            ("disks", disks.why),
            ("net", ifaces.why),
            ("procs", procs.why),
            ("gpu", gpu.why),
        ] {
            if let Some(r) = reason {
                why.insert(key.to_string(), json!(r));
            }
        }
        // SAFETY: plain call.
        let uptime = unsafe { GetTickCount64() } as f64 / 1000.0;
        let mut v = json!({
            "cpu": total,
            "cores": cores,
            "mem": mem, "load": Value::Null, "uptime": uptime, "net": net, "disks": disk_list,
            "ifaces": traffic.iter().map(|i| json!({ "name": i.0, "rx": i.1, "tx": i.2 })).collect::<Vec<_>>(),
            "cpu_mhz": mhz.value, "source": used, "why": why, "windows_source": source.key(),
            "threads": self.threads,
        });
        if with_info {
            let mut info = crate::localmon::windows_info(
                &reg_query(
                    "HKLM\\HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0",
                    "ProcessorNameString",
                ),
                &reg_query(
                    "HKLM\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion",
                    "ProductName",
                ),
                std::env::var("COMPUTERNAME").ok().as_deref(),
            );
            // the counters say nothing about what a disk is
            let mut dks: serde_json::Map<String, Value> = disk_list
                .iter()
                .filter_map(|d| d["name"].as_str())
                .map(|n| {
                    (
                        n.to_string(),
                        json!({ "size": Value::Null, "kind": "", "model": Value::Null }),
                    )
                })
                .collect();
            for (_, name, p) in &found {
                dks.insert(name.clone(), json!({ "size": p.size, "kind": p.kind, "model": (!p.model.is_empty()).then_some(&p.model) }));
            }
            info["devices"] = json!({ "disks": dks });
            v["info"] = info;
        }
        crate::monitor::attach_nets(&mut v, &nets, net_by);
        v
    }

    /// (adapters with engine loads and used memory, per-process video load and memory)
    pub fn gpu_state(&self) -> (Vec<Adapter>, GpuProcs) {
        (self.adapters.clone(), self.gpu_procs.clone())
    }

    /// The name of an adapter of the counters, asked once.
    pub fn adapter_name(&self, key: &str) -> Option<String> {
        let mut known = self.names.lock().ok()?;
        known
            .entry(key.to_string())
            .or_insert_with(|| {
                let (high, low) = parse_luid(key)?;
                video_adapter_name(high, low)
            })
            .clone()
    }

    pub fn processes(&self) -> Vec<Proc> {
        self.procs.clone()
    }

    pub fn cpu_temp(&self) -> Option<f64> {
        self.temp
    }
}

/// `reg query <key> /v <value>` -> the data of the value ("" when missing). A local, read-only registry query.
fn reg_query(key: &str, value: &str) -> String {
    let mut cmd = std::process::Command::new("reg");
    cmd.args(["query", key, "/v", value])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000);
    cmd.output()
        .ok()
        .map(|o| crate::localmon::parse_reg_value(&String::from_utf8_lossy(&o.stdout), value))
        .unwrap_or_default()
}

// run on Windows only (they read this computer and change nothing)
#[cfg(test)]
mod tests {
    use super::*;
    use crate::localmon::merge_gpus;

    /// These tests ask for the disks, the video card and the counters of a real computer: a virtual machine of CI
    /// has not all of them, so there they are not run.
    fn on_ci() -> bool {
        let ci = std::env::var_os("CI").is_some();
        if ci {
            println!("SKIPPED on CI: needs the hardware of a real computer");
        }
        ci
    }

    /// Two samples two seconds apart.
    fn two(source: WinSource, counters: bool) -> (WinCounters, Value, Value) {
        let mut w = WinCounters::with_counters(source, counters);
        let first = w.sample(false);
        std::thread::sleep(std::time::Duration::from_secs(2));
        let v = w.sample(true);
        (w, first, v)
    }

    fn all_direct(w: &WinCounters, first: &Value, v: &Value) {
        let total = |v: &Value| v["cpu"][1].as_u64().unwrap();
        assert!(total(v) > total(first), "{}", v["cpu"]);
        assert!(!v["cores"].as_array().unwrap().is_empty());
        assert!(v["cpu_mhz"].as_f64().unwrap() > 100.0);
        let disks = v["disks"].as_array().unwrap();
        assert!(!disks.is_empty());
        for d in disks {
            assert_eq!(d["c"].as_array().map(Vec::len), Some(8), "{d}");
        }
        assert!(!v["ifaces"].as_array().unwrap().is_empty());
        assert!(v["net"]["rx"].as_u64().is_some());
        assert!(!w.processes().is_empty());
        for k in ["cpu", "mhz", "disks", "net", "procs"] {
            assert_eq!(v["source"][k], "direct", "{k}");
        }
    }

    fn cards_without_figures(w: &WinCounters) {
        let (adapters, procs) = w.gpu_state();
        assert!(procs.is_empty());
        let gpus = merge_gpus(&adapters, Vec::new(), |a| w.adapter_name(a));
        assert!(!gpus.is_empty());
        for g in &gpus {
            assert!(
                g.engines.is_empty() && g.util.is_none() && g.vram_used.is_none(),
                "{g:?}"
            );
        }
    }

    #[test]
    fn automatic_and_direct_work_without_the_performance_counters() {
        if on_ci() {
            return;
        }
        for source in [WinSource::Auto, WinSource::Direct] {
            let (w, first, v) = two(source, false);
            all_direct(&w, &first, &v);
            cards_without_figures(&w);
            assert_eq!(
                v["why"].as_object().unwrap().keys().collect::<Vec<_>>(),
                ["gpu"],
                "{}",
                v["why"]
            );
        }
    }

    #[test]
    fn counters_that_do_not_answer_give_a_reason_and_no_zeros() {
        if on_ci() {
            return;
        }
        let (w, _, v) = two(WinSource::Counters, false);
        assert!(v["cpu"].is_null() && v["cpu_mhz"].is_null() && v["net"].is_null());
        assert!(v["disks"].as_array().unwrap().is_empty());
        assert!(w.processes().is_empty());
        for k in ["cpu", "mhz", "disks", "net", "procs", "gpu"] {
            assert_eq!(v["why"][k], "counters:0xC0000BB8", "{k}");
        }
        cards_without_figures(&w);
    }

    /// Reads only: what the monitor says about every adapter of this computer.
    #[test]
    fn probe_of_the_adapters() {
        if on_ci() {
            return;
        }
        for source in [WinSource::Auto, WinSource::Counters] {
            let mut w = WinCounters::new(source);
            w.sample(false);
            std::thread::sleep(std::time::Duration::from_secs(1));
            let v = w.sample(false);
            println!(
                "== {}: net_by {}, total {}",
                source.key(),
                v["net_by"],
                v["net"]
            );
            for a in v["nets"].as_array().unwrap() {
                println!("PROBE {a}");
            }
            assert_eq!(
                v["nets"].as_array().unwrap().len(),
                v["ifaces"].as_array().unwrap().len()
            );
        }
    }

    /// Prints what the two sources say about this computer, side by side.
    #[test]
    fn compare_the_two_sources() {
        if on_ci() {
            return;
        }
        let mut a = WinCounters::new(WinSource::Direct);
        let mut b = WinCounters::new(WinSource::Counters);
        let mut both = Vec::new();
        for _ in 0..2 {
            both.clear();
            for w in [&mut a, &mut b] {
                both.push(w.sample(false));
            }
            std::thread::sleep(std::time::Duration::from_secs(5));
        }
        let prev = (a.sample(false), b.sample(false));
        std::thread::sleep(std::time::Duration::from_secs(10));
        let next = (a.sample(false), b.sample(false));
        for (label, w, x, y) in [
            ("direct", &a, &prev.0, &next.0),
            ("counters", &b, &prev.1, &next.1),
        ] {
            let d = |k: &str, i: usize| {
                y[k][i].as_f64().unwrap_or(f64::NAN) - x[k][i].as_f64().unwrap_or(f64::NAN)
            };
            println!("== {label}: why {}", y["why"]);
            println!(
                "cpu % {:.1}, MHz {}, cores {}",
                d("cpu", 0) / d("cpu", 1) * 100.0,
                y["cpu_mhz"],
                y["cores"].as_array().map_or(0, Vec::len)
            );
            for disk in y["disks"].as_array().unwrap() {
                let old = x["disks"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|o| o["name"] == disk["name"]);
                let d = |i: usize| {
                    disk["c"][i].as_f64().unwrap_or(0.0)
                        - old.map_or(0.0, |o| o["c"][i].as_f64().unwrap_or(0.0))
                };
                println!(
                    "disk {}: read {:.0} KB, written {:.0} KB, busy {:.1}%",
                    disk["name"],
                    d(1) / 2.0,
                    d(4) / 2.0,
                    d(6) / 100.0
                );
            }
            for i in y["ifaces"].as_array().unwrap() {
                let old = x["ifaces"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|o| o["name"] == i["name"]);
                let d = |k: &str| {
                    i[k].as_f64().unwrap_or(0.0) - old.map_or(0.0, |o| o[k].as_f64().unwrap_or(0.0))
                };
                println!(
                    "net {}: rx {:.0} KB, tx {:.0} KB",
                    i["name"],
                    d("rx") / 1024.0,
                    d("tx") / 1024.0
                );
            }
            let mut p = w.processes();
            p.sort_by_key(|p| std::cmp::Reverse(p.mem));
            println!(
                "processes {}, biggest {:?}",
                p.len(),
                p.iter()
                    .take(3)
                    .map(|p| (&p.name, p.mem / 1_000_000))
                    .collect::<Vec<_>>()
            );
        }
    }
}
