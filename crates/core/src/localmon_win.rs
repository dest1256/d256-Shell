//! Windows side of the local monitor. Processor, frequency, disks, network and processes are asked from Windows
//! itself, so they work when the performance counters of the computer are damaged: there PDH answers
//! `0xC0000BB8` (PDH_CSTATUS_NO_OBJECT) for "Processor", "PhysicalDisk", "Network Interface" and "Process".
//! Only the video card and the thermal zones still come from the performance counters (PDH, the data of the Task
//! Manager), with English counter names, so every Windows language works. None of it needs an administrator.
//! What cannot be read is left out or sent as "no value": never as zero.
use crate::localmon::{disk_name, gpu_engines, parse_luid, shown_adapter, Adapter, GpuProcs, Proc};
use crate::windisk;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use windows_sys::Wdk::Graphics::Direct3D::{
    D3DKMTCloseAdapter, D3DKMTEnumAdapters2, D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo,
    D3DKMT_ADAPTERINFO, D3DKMT_ADAPTERREGISTRYINFO, D3DKMT_ADAPTERTYPE, D3DKMT_CLOSEADAPTER,
    D3DKMT_ENUMADAPTERS2, D3DKMT_OPENADAPTERFROMLUID, D3DKMT_QUERYADAPTERINFO,
    KMTQAITYPE_ADAPTERREGISTRYINFO, KMTQAITYPE_ADAPTERTYPE,
};
use windows_sys::Wdk::System::SystemInformation::NtQuerySystemInformation;
use windows_sys::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows_sys::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE,
};
use windows_sys::Win32::System::Power::{
    CallNtPowerInformation, ProcessorInformation, PROCESSOR_POWER_INFORMATION,
};
use windows_sys::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows_sys::Win32::System::SystemInformation::{
    GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};

const PDH_MORE_DATA: u32 = 0x800007D2;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

type Inst = Vec<(String, f64)>;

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

/// A network adapter that is real hardware and connected.
struct Iface {
    name: String,
    rx: u64,
    tx: u64,
    speed_mbit: Option<i64>,
    mac: Option<String>,
}

fn interfaces() -> Vec<Iface> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: a valid out pointer; the table is freed below.
    if unsafe { GetIfTable2(&mut table) } != 0 || table.is_null() {
        return Vec::new();
    }
    // SAFETY: the table holds NumEntries rows.
    let rows = unsafe {
        std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize)
    };
    let out = rows
        .iter()
        .filter(|r| {
            shown_adapter(
                r.InterfaceAndOperStatusFlags._bitfield,
                r.OperStatus,
                r.Type,
            )
        })
        .map(|r| {
            // the name of the adapter itself, not of the connection ("Ethernet 2")
            let text = &r.Description;
            let len = text.iter().position(|c| *c == 0).unwrap_or(text.len());
            let mac = &r.PhysicalAddress[..(r.PhysicalAddressLength as usize).min(8)];
            Iface {
                name: String::from_utf16_lossy(&r.Description[..len]),
                rx: r.InOctets,
                tx: r.OutOctets,
                speed_mbit: (r.ReceiveLinkSpeed > 0 && r.ReceiveLinkSpeed != u64::MAX)
                    .then_some((r.ReceiveLinkSpeed / 1_000_000) as i64),
                mac: (!mac.is_empty()).then(|| {
                    mac.iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<Vec<_>>()
                        .join(":")
                }),
            }
        })
        .collect();
    // SAFETY: the table from GetIfTable2, freed once.
    unsafe { FreeMibTable(table.cast()) };
    out
}

#[derive(Default)]
struct Handles {
    gpu_eng: Option<usize>,
    gpu_mem: Option<usize>,
    gpu_proc_mem: Option<usize>,
    thermal: Option<usize>,
}

pub struct WinCounters {
    /// PDH handles are pointers; they are kept as numbers so that the monitor can live inside the (Send + Sync) service.
    query: usize,
    h: Handles,
    /// What a disk is does not change while it stays connected: asked once (and again with the next description).
    disks: HashMap<u32, Option<windisk::Props>>,
    /// pid -> (start time, processor time) and the time of all processors at the previous sample.
    proc_prev: HashMap<u32, (i64, u64)>,
    total_prev: Option<u64>,
    adapters: Vec<Adapter>,
    names: std::sync::Mutex<HashMap<String, Option<String>>>,
    gpu_procs: GpuProcs,
    procs: Vec<Proc>,
    temp: Option<f64>,
}

impl WinCounters {
    pub fn new() -> Self {
        Self::with_counters(true)
    }

    /// `counters: false`: as on a computer where none of the performance counters can be used.
    pub(crate) fn with_counters(counters: bool) -> Self {
        let mut qp: *mut core::ffi::c_void = std::ptr::null_mut();
        // SAFETY: plain PDH call with a valid out pointer.
        unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut qp) };
        let query = qp as usize;
        let add = |path: &str| -> Option<usize> {
            let mut h: *mut core::ffi::c_void = std::ptr::null_mut();
            let p = wide(path);
            // SAFETY: the path is a NUL-terminated UTF-16 string, h is a valid out pointer.
            let r = unsafe {
                PdhAddEnglishCounterW(query as *mut core::ffi::c_void, p.as_ptr(), 0, &mut h)
            };
            (counters && r == 0 && !h.is_null()).then_some(h as usize)
        };
        let h = Handles {
            gpu_eng: add("\\GPU Engine(*)\\Utilization Percentage"),
            gpu_mem: add("\\GPU Adapter Memory(*)\\Dedicated Usage"),
            gpu_proc_mem: add("\\GPU Process Memory(*)\\Dedicated Usage"),
            thermal: add("\\Thermal Zone Information(*)\\Temperature"),
        };
        // SAFETY: valid query handle.
        unsafe { PdhCollectQueryData(query as *mut core::ffi::c_void) };
        Self {
            query,
            h,
            disks: HashMap::new(),
            proc_prev: HashMap::new(),
            total_prev: None,
            adapters: Vec::new(),
            names: Default::default(),
            gpu_procs: HashMap::new(),
            procs: Vec::new(),
            temp: None,
        }
    }

    /// All instances of a wildcard counter with their current (formatted) values; invalid ones are skipped.
    fn read(&self, h: Option<usize>) -> Inst {
        let Some(h) = h else { return Vec::new() };
        let (mut size, mut count) = (0u32, 0u32);
        // SAFETY: the first call only asks for the size.
        let r = unsafe {
            PdhGetFormattedCounterArrayW(
                h as *mut core::ffi::c_void,
                PDH_FMT_DOUBLE,
                &mut size,
                &mut count,
                std::ptr::null_mut(),
            )
        };
        if r != PDH_MORE_DATA || size == 0 {
            return Vec::new();
        }
        // u64 elements keep the buffer aligned for the items
        let mut buf = vec![0u64; (size as usize).div_ceil(8) + 1];
        let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        // SAFETY: the buffer is at least `size` bytes.
        let r = unsafe {
            PdhGetFormattedCounterArrayW(
                h as *mut core::ffi::c_void,
                PDH_FMT_DOUBLE,
                &mut size,
                &mut count,
                items,
            )
        };
        if r != 0 {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count as usize {
            // SAFETY: PDH filled `count` items; the names point into the same buffer and are NUL-terminated.
            let it = unsafe { &*items.add(i) };
            if it.FmtValue.CStatus > 1 || it.szName.is_null() {
                continue;
            }
            let mut len = 0usize;
            // SAFETY: see above.
            unsafe {
                while *it.szName.add(len) != 0 {
                    len += 1;
                }
                let name = String::from_utf16_lossy(std::slice::from_raw_parts(it.szName, len));
                out.push((name, it.FmtValue.Anonymous.doubleValue));
            }
        }
        out
    }

    /// The physical disks with their drive letters, and what each of them is.
    fn disks(&mut self, refresh: bool) -> Vec<(u32, String, windisk::Props)> {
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

    pub fn sample(&mut self, with_info: bool) -> Value {
        // SAFETY: valid query handle.
        unsafe { PdhCollectQueryData(self.query as *mut core::ffi::c_void) };

        // processor: cumulative [busy, total] milliseconds of every logical processor
        let times = cpu_times();
        let cores: Vec<[u64; 2]> = times
            .iter()
            .map(|t| {
                let total = (t.kernel + t.user).max(0) as u64;
                [total.saturating_sub(t.idle.max(0) as u64), total]
            })
            .collect();
        let all = cores
            .iter()
            .fold([0u64; 2], |a, c| [a[0] + c[0], a[1] + c[1]]);
        let millis = |c: &[u64; 2]| json!([c[0] / 10_000, c[1] / 10_000]);
        let total = (!cores.is_empty()).then(|| millis(&all));
        let mhz = cpu_mhz();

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

        // network: Windows counts the bytes itself
        let cards = interfaces();
        let ifaces: Vec<Value> = cards
            .iter()
            .map(|i| json!({ "name": i.name, "rx": i.rx, "tx": i.tx }))
            .collect();
        let net = (!cards.is_empty()).then(|| json!({ "rx": cards.iter().map(|i| i.rx).sum::<u64>(), "tx": cards.iter().map(|i| i.tx).sum::<u64>() }));

        // disks: cumulative [reads, sectors read, ms reading, writes, sectors written, ms writing, ms busy, in flight]
        let found = self.disks(with_info);
        let disks: Vec<Value> = found
            .iter()
            .map(|(n, name, _)| match windisk::activity(*n) {
                Some(a) => json!({ "name": name, "c": [a.reads, a.read_bytes / 512, a.read_ms, a.writes, a.write_bytes / 512, a.write_ms, a.busy_ms, a.queue] }),
                None => json!({ "name": name }),
            })
            .collect();

        // video cards and what the processes use of them
        let eng = self.read(self.h.gpu_eng);
        let by_adapter = gpu_engines(&eng);
        let gmem: Inst = self.read(self.h.gpu_mem);
        let adapter_key = |n: &str| n.split("_phys_").next().unwrap_or(n).to_string();
        let mut adapters: BTreeMap<String, (BTreeMap<String, f64>, Option<u64>)> = BTreeMap::new();
        for (a, e) in by_adapter {
            adapters.entry(a).or_default().0 = e;
        }
        for (n, v) in &gmem {
            adapters.entry(adapter_key(n)).or_default().1 = Some(*v as u64);
        }
        self.adapters = adapters.into_iter().map(|(a, (e, m))| (a, e, m)).collect();
        // no counters for the video cards: they are still listed, without any figure
        if self.h.gpu_eng.is_none() && self.h.gpu_mem.is_none() {
            self.adapters = video_adapters()
                .into_iter()
                .map(|id| (id, BTreeMap::new(), None))
                .collect();
        }
        // per process: the busiest engine, and the dedicated memory
        let mut per_pid: HashMap<u32, HashMap<String, f64>> = HashMap::new();
        for (n, v) in &eng {
            let pid = n
                .strip_prefix("pid_")
                .and_then(|r| r.split('_').next())
                .and_then(|p| p.parse::<u32>().ok());
            if let Some(pid) = pid {
                let key = n.split("_luid_").nth(1).unwrap_or("").to_string();
                *per_pid.entry(pid).or_default().entry(key).or_insert(0.0) += v;
            }
        }
        let mut gp: HashMap<u32, (f64, u64)> = HashMap::new();
        for (pid, m) in per_pid {
            gp.insert(pid, (m.values().cloned().fold(0.0, f64::max).min(100.0), 0));
        }
        for (n, v) in self.read(self.h.gpu_proc_mem) {
            if let Some(pid) = n
                .strip_prefix("pid_")
                .and_then(|r| r.split('_').next())
                .and_then(|p| p.parse::<u32>().ok())
            {
                gp.entry(pid).or_insert((0.0, 0)).1 += v as u64;
            }
        }
        self.gpu_procs = gp;

        // processes: their share of the time all processors had since the previous sample (none at the first one)
        let list = process_list();
        let spent = self.total_prev.map(|p| all[1].saturating_sub(p));
        self.procs = match spent {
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
        self.total_prev = (!cores.is_empty()).then_some(all[1]);
        self.proc_prev = list
            .into_iter()
            .map(|p| (p.pid, (p.created, p.time)))
            .collect();

        // processor temperature (ACPI thermal zones, Kelvin) when Windows reports it
        self.temp = self
            .read(self.h.thermal)
            .into_iter()
            .map(|(_, k)| k - 273.15)
            .filter(|c| *c > 10.0 && *c < 120.0)
            .fold(None, |m: Option<f64>, c| Some(m.map_or(c, |x| x.max(c))));

        // SAFETY: plain call.
        let uptime = unsafe { GetTickCount64() } as f64 / 1000.0;
        let mut v = json!({
            "cpu": total,
            "cores": cores.iter().map(millis).collect::<Vec<_>>(),
            "mem": mem, "load": Value::Null, "uptime": uptime, "net": net, "disks": disks, "ifaces": ifaces, "cpu_mhz": mhz,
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
            let ifs: serde_json::Map<String, Value> = cards
                .iter()
                .map(|i| {
                    (
                        i.name.clone(),
                        json!({ "speed_mbit": i.speed_mbit, "state": "up", "mac": i.mac }),
                    )
                })
                .collect();
            let dks: serde_json::Map<String, Value> = found
                .iter()
                .map(|(_, name, p)| {
                    (
                        name.clone(),
                        json!({ "size": p.size, "kind": p.kind, "model": (!p.model.is_empty()).then_some(&p.model) }),
                    )
                })
                .collect();
            info["devices"] = json!({ "disks": dks, "ifaces": ifs });
            v["info"] = info;
        }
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

// runs on Windows only (it reads this computer and changes nothing)
#[cfg(test)]
mod tests {
    use super::*;
    use crate::localmon::merge_gpus;

    #[test]
    fn everything_but_the_video_load_works_without_the_performance_counters() {
        let mut w = WinCounters::with_counters(false);
        let first = w.sample(false);
        std::thread::sleep(std::time::Duration::from_secs(2));
        let v = w.sample(true);
        // processor and frequency
        let total = |v: &Value| v["cpu"][1].as_u64().unwrap();
        assert!(total(&v) > total(&first), "{}", v["cpu"]);
        assert!(!v["cores"].as_array().unwrap().is_empty());
        assert!(v["cpu_mhz"].as_f64().unwrap() > 100.0);
        // disks
        let disks = v["disks"].as_array().unwrap();
        assert!(!disks.is_empty());
        for d in disks {
            assert_eq!(d["c"].as_array().map(Vec::len), Some(8), "{d}");
        }
        // network
        assert!(!v["ifaces"].as_array().unwrap().is_empty());
        assert!(v["net"]["rx"].as_u64().is_some());
        // processes
        assert!(!w.processes().is_empty());
        // the video cards are there, without figures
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
        println!(
            "disks {}, adapters {}, processes {}, video cards {:?}",
            disks.len(),
            v["ifaces"].as_array().unwrap().len(),
            w.processes().len(),
            gpus.iter().map(|g| &g.name).collect::<Vec<_>>()
        );
    }
}
