//! The performance counters of Windows (PDH), the source of the Task Manager, with English names so that every
//! Windows language works. Rate counters (bytes/s, % busy) are added up into cumulative counters, so the samples look
//! the same whichever source they come from. A counter that cannot be used answers with its PDH code.
use crate::localmon::{gpu_engines, Adapter, GpuProcs, Proc};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::Instant;
use windows_sys::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE,
};

const PDH_MORE_DATA: u32 = 0x800007D2;
const PDH_NO_DATA: u32 = 0x800007D5;

type Inst = Vec<(String, f64)>;

/// A counter that was asked for: its handle, or the code PDH refused it with.
type Counter = Result<usize, u32>;

/// Which counters to open.
#[derive(Clone, Copy, Default)]
pub struct Wanted {
    pub cpu: bool,
    pub mhz: bool,
    pub disks: bool,
    pub net: bool,
    pub procs: bool,
    pub gpu: bool,
}

/// Cumulative [busy, total] milliseconds of every logical processor.
pub type Cores = Vec<[u64; 2]>;

#[derive(Default)]
pub struct Counters {
    /// PDH handles are pointers; kept as numbers so that the monitor can live inside the (Send + Sync) service.
    query: usize,
    /// Refuse every counter (a test of a computer whose counters are damaged).
    broken: bool,
    handles: HashMap<&'static str, Counter>,
    /// How often the data was collected: a rate needs two.
    collected: u32,
    last: Option<Instant>,
    dt: f64,
    cores: Vec<[f64; 2]>,
    disks: BTreeMap<String, [f64; 8]>,
    ifaces: BTreeMap<String, [f64; 2]>,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// The code a failure is shown with.
pub fn code(r: u32) -> String {
    format!("counters:0x{r:08X}")
}

impl Counters {
    pub fn new(broken: bool) -> Self {
        let mut qp: *mut core::ffi::c_void = std::ptr::null_mut();
        // SAFETY: plain PDH call with a valid out pointer.
        unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut qp) };
        Self {
            query: qp as usize,
            broken,
            ..Self::default()
        }
    }

    fn add(&mut self, path: &'static str) {
        if self.handles.contains_key(path) {
            return;
        }
        let mut h: *mut core::ffi::c_void = std::ptr::null_mut();
        let p = wide(path);
        // SAFETY: the path is a NUL-terminated UTF-16 string, h is a valid out pointer.
        let r = unsafe {
            PdhAddEnglishCounterW(self.query as *mut core::ffi::c_void, p.as_ptr(), 0, &mut h)
        };
        let answer = if self.broken {
            Err(0xC000_0BB8) // PDH_CSTATUS_NO_OBJECT, what a damaged computer says
        } else if r != 0 || h.is_null() {
            Err(r)
        } else {
            Ok(h as usize)
        };
        self.handles.insert(path, answer);
        // a counter opened now has nothing to compare with yet
        self.collected = 0;
    }

    /// Open what is wanted (once) and take the next values.
    pub fn collect(&mut self, w: Wanted) {
        let groups: [(bool, &[&'static str]); 6] = [
            (w.cpu, &[CPU]),
            (w.mhz, &[MHZ]),
            (w.disks, &DISKS),
            (w.net, &NET),
            (w.procs, &PROCS),
            (w.gpu, &[GPU_ENG, GPU_MEM, GPU_PROC_MEM]),
        ];
        for (wanted, paths) in groups {
            if wanted {
                for p in paths {
                    self.add(p);
                }
            }
        }
        self.add(THERMAL);
        // SAFETY: valid query handle.
        unsafe { PdhCollectQueryData(self.query as *mut core::ffi::c_void) };
        self.collected += 1;
        let now = Instant::now();
        self.dt = self
            .last
            .map_or(0.0, |l| now.duration_since(l).as_secs_f64())
            .clamp(0.0, 60.0);
        self.last = Some(now);
    }

    /// All instances of a wildcard counter with their current values; invalid ones are skipped.
    fn read(&self, path: &'static str) -> Result<Inst, u32> {
        let mut all = self.read_all(path)?;
        all.retain(|(_, v)| !v.is_nan());
        Ok(all)
    }

    /// Every instance, in the order of PDH; an invalid value is NaN.
    fn read_all(&self, path: &'static str) -> Result<Inst, u32> {
        let h = match self.handles.get(path) {
            Some(Ok(h)) => *h as *mut core::ffi::c_void,
            Some(Err(r)) => return Err(*r),
            None => return Err(PDH_NO_DATA),
        };
        let (mut size, mut count) = (0u32, 0u32);
        // SAFETY: the first call only asks for the size.
        let r = unsafe {
            PdhGetFormattedCounterArrayW(
                h,
                PDH_FMT_DOUBLE,
                &mut size,
                &mut count,
                std::ptr::null_mut(),
            )
        };
        if r != PDH_MORE_DATA || size == 0 {
            // the first values of a rate are simply not there yet
            return if self.collected < 2 {
                Ok(Vec::new())
            } else if r == 0 {
                Err(PDH_NO_DATA)
            } else {
                Err(r)
            };
        }
        // u64 elements keep the buffer aligned for the items
        let mut buf = vec![0u64; (size as usize).div_ceil(8) + 1];
        let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        // SAFETY: the buffer is at least `size` bytes.
        let r = unsafe {
            PdhGetFormattedCounterArrayW(h, PDH_FMT_DOUBLE, &mut size, &mut count, items)
        };
        if r != 0 {
            return if self.collected < 2 {
                Ok(Vec::new())
            } else {
                Err(r)
            };
        }
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count as usize {
            // SAFETY: PDH filled `count` items; the names point into the same buffer and are NUL-terminated.
            let it = unsafe { &*items.add(i) };
            if it.szName.is_null() {
                continue;
            }
            let valid = it.FmtValue.CStatus <= 1;
            let mut len = 0usize;
            // SAFETY: see above.
            unsafe {
                while *it.szName.add(len) != 0 {
                    len += 1;
                }
                let name = String::from_utf16_lossy(std::slice::from_raw_parts(it.szName, len));
                let value = if valid {
                    it.FmtValue.Anonymous.doubleValue
                } else {
                    f64::NAN
                };
                out.push((name, value));
            }
        }
        Ok(out)
    }

    pub fn cores(&mut self) -> Result<Cores, u32> {
        let mut per: Vec<(usize, f64)> = self
            .read(CPU)?
            .into_iter()
            .filter_map(|(n, v)| Some((n.parse::<usize>().ok()?, v)))
            .collect();
        per.sort_by_key(|p| p.0);
        if !per.is_empty() {
            self.cores.resize(per.len(), [0.0; 2]);
        }
        let ms = self.dt * 1000.0;
        for (i, (_, v)) in per.iter().enumerate() {
            self.cores[i][0] += v.clamp(0.0, 100.0) / 100.0 * ms;
            self.cores[i][1] += ms;
        }
        Ok(self
            .cores
            .iter()
            .map(|c| [c[0] as u64, c[1] as u64])
            .collect())
    }

    pub fn mhz(&self) -> Result<Option<f64>, u32> {
        Ok(self.read(MHZ)?.first().map(|p| p.1))
    }

    /// Instance name ("0 C: D:") and the cumulative counters of each physical disk.
    pub fn disks(&mut self) -> Result<Vec<(String, [u64; 8])>, u32> {
        let mut all = Vec::with_capacity(DISKS.len());
        for p in DISKS {
            all.push(self.read(p)?.into_iter().collect::<HashMap<_, _>>());
        }
        let names: BTreeSet<String> = all[0]
            .keys()
            .chain(all[1].keys())
            .filter(|n| *n != "_Total")
            .cloned()
            .collect();
        self.disks.retain(|n, _| names.contains(n));
        let dt = self.dt;
        for n in names {
            let busy = all[0]
                .get(&n)
                .map_or(0.0, |idle| (100.0 - idle).clamp(0.0, 100.0));
            let g = |i: usize| all[i].get(&n).copied().unwrap_or(0.0).max(0.0);
            let [rb, wb, r, w, sr, sw, q] = [g(1), g(2), g(3), g(4), g(5), g(6), g(7)];
            let c = self.disks.entry(n.clone()).or_insert([0.0; 8]);
            c[0] += r * dt;
            c[1] += rb * dt / 512.0;
            c[2] += sr * 1000.0 * r * dt;
            c[3] += w * dt;
            c[4] += wb * dt / 512.0;
            c[5] += sw * 1000.0 * w * dt;
            c[6] += busy / 100.0 * dt * 1000.0;
            c[7] = q;
        }
        Ok(self
            .disks
            .iter()
            .map(|(n, c)| (n.clone(), c.map(|x| x as u64)))
            .collect())
    }

    /// Adapter name and cumulative bytes received / sent.
    pub fn ifaces(&mut self) -> Result<Vec<(String, u64, u64)>, u32> {
        let (rx, tx) = (self.read(NET[0])?, self.read(NET[1])?);
        // a disconnected adapter has no bandwidth
        let unplugged: BTreeSet<String> = self
            .read(NET[2])
            .unwrap_or_default()
            .into_iter()
            .filter(|(_, v)| *v <= 0.0)
            .map(|(n, _)| n)
            .collect();
        let skip = |n: &str| {
            let n = n.to_lowercase();
            ["loopback", "isatap", "teredo"]
                .iter()
                .any(|x| n.contains(x))
        };
        // PDH writes brackets for parentheses in instance names
        let name = |n: &str| n.replace('[', "(").replace(']', ")");
        for (i, list) in [rx, tx].into_iter().enumerate() {
            for (n, v) in list
                .into_iter()
                .filter(|(n, _)| !skip(n) && !unplugged.contains(n))
            {
                self.ifaces.entry(name(&n)).or_insert([0.0; 2])[i] += v.max(0.0) * self.dt;
            }
        }
        self.ifaces
            .retain(|n, _| !unplugged.iter().any(|u| name(u) == *n));
        Ok(self
            .ifaces
            .iter()
            .map(|(n, c)| (n.clone(), c[0] as u64, c[1] as u64))
            .collect())
    }

    /// The processes; their processor share needs two collections (none at the first one).
    pub fn processes(&self, ncores: usize) -> Result<Vec<Proc>, u32> {
        // several processes of one name may carry the same instance name: the lists of one collection are
        // matched by position, not by name
        let cpu = self.read_all(PROCS[0])?;
        let ids = self.read_all(PROCS[1])?;
        let ws = self.read_all(PROCS[2])?;
        let ncores = ncores.max(1) as f64;
        Ok(cpu
            .into_iter()
            .zip(ids)
            .zip(ws)
            .filter(|(((n, v), (m, pid)), _)| {
                n == m && n != "_Total" && n != "Idle" && !v.is_nan() && !pid.is_nan()
            })
            .map(|(((n, v), (_, pid)), (_, mem))| Proc {
                pid: pid as u32,
                name: n.rsplit_once('#').map_or(n.clone(), |(a, _)| a.to_string()),
                cpu: (v / ncores).clamp(0.0, 100.0),
                mem: if mem.is_nan() { 0 } else { mem as u64 },
                gpu: None,
                vram: None,
            })
            .collect())
    }

    /// (adapters with engine loads and used memory, per-process video load and memory)
    pub fn gpu(&self) -> Result<(Vec<Adapter>, GpuProcs), u32> {
        let eng = self.read(GPU_ENG);
        let mem = self.read(GPU_MEM);
        if let (Err(r), Err(_)) = (&eng, &mem) {
            return Err(*r);
        }
        let (eng, gmem) = (eng.unwrap_or_default(), mem.unwrap_or_default());
        let adapter_key = |n: &str| n.split("_phys_").next().unwrap_or(n).to_string();
        let mut adapters: BTreeMap<String, (BTreeMap<String, f64>, Option<u64>)> = BTreeMap::new();
        for (a, e) in gpu_engines(&eng) {
            adapters.entry(a).or_default().0 = e;
        }
        for (n, v) in &gmem {
            adapters.entry(adapter_key(n)).or_default().1 = Some(*v as u64);
        }
        // per process: the busiest engine, and the dedicated memory
        let pid_of = |n: &str| {
            n.strip_prefix("pid_")
                .and_then(|r| r.split('_').next())
                .and_then(|p| p.parse::<u32>().ok())
        };
        let mut per_pid: HashMap<u32, HashMap<String, f64>> = HashMap::new();
        for (n, v) in &eng {
            if let Some(pid) = pid_of(n) {
                let key = n.split("_luid_").nth(1).unwrap_or("").to_string();
                *per_pid.entry(pid).or_default().entry(key).or_insert(0.0) += v;
            }
        }
        let mut procs: GpuProcs = per_pid
            .into_iter()
            .map(|(pid, m)| (pid, (m.values().copied().fold(0.0, f64::max).min(100.0), 0)))
            .collect();
        for (n, v) in self.read(GPU_PROC_MEM).unwrap_or_default() {
            if let Some(pid) = pid_of(&n) {
                procs.entry(pid).or_insert((0.0, 0)).1 += v as u64;
            }
        }
        Ok((
            adapters.into_iter().map(|(a, (e, m))| (a, e, m)).collect(),
            procs,
        ))
    }

    /// Processor temperature (ACPI thermal zones, Kelvin) when Windows reports it.
    pub fn temp(&self) -> Option<f64> {
        self.read(THERMAL)
            .ok()?
            .into_iter()
            .map(|(_, k)| k - 273.15)
            .filter(|c| *c > 10.0 && *c < 120.0)
            .fold(None, |m: Option<f64>, c| Some(m.map_or(c, |x| x.max(c))))
    }
}

const CPU: &str = "\\Processor(*)\\% Processor Time";
const MHZ: &str = "\\Processor Information(_Total)\\Processor Frequency";
const DISKS: [&str; 8] = [
    "\\PhysicalDisk(*)\\% Idle Time",
    "\\PhysicalDisk(*)\\Disk Read Bytes/sec",
    "\\PhysicalDisk(*)\\Disk Write Bytes/sec",
    "\\PhysicalDisk(*)\\Disk Reads/sec",
    "\\PhysicalDisk(*)\\Disk Writes/sec",
    "\\PhysicalDisk(*)\\Avg. Disk sec/Read",
    "\\PhysicalDisk(*)\\Avg. Disk sec/Write",
    "\\PhysicalDisk(*)\\Current Disk Queue Length",
];
const NET: [&str; 3] = [
    "\\Network Interface(*)\\Bytes Received/sec",
    "\\Network Interface(*)\\Bytes Sent/sec",
    "\\Network Interface(*)\\Current Bandwidth",
];
const PROCS: [&str; 3] = [
    "\\Process(*)\\% Processor Time",
    "\\Process(*)\\ID Process",
    "\\Process(*)\\Working Set - Private",
];
const GPU_ENG: &str = "\\GPU Engine(*)\\Utilization Percentage";
const GPU_MEM: &str = "\\GPU Adapter Memory(*)\\Dedicated Usage";
const GPU_PROC_MEM: &str = "\\GPU Process Memory(*)\\Dedicated Usage";
const THERMAL: &str = "\\Thermal Zone Information(*)\\Temperature";
