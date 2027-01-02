//! The processes of this computer on Windows (see [`crate::tasks`]): direct calls only, no driver, nothing injected
//! and no memory of another process read. What the rights of the user do not give is shown as not given.
//!
//! An action Windows refuses can be repeated with administrator rights: the program starts ITSELF through the UAC
//! question with one described action ([`helper`]), which does that and ends. The program is not restarted, and no
//! password passes through it.
use crate::services::{Done, Op};
use crate::services_win;
use crate::tasks::{Action, Facts, Outcome, Raw, Row, Snapshot, Target, Tracker};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::time::Instant;
use windows_sys::core::BOOL;
use windows_sys::Wdk::System::SystemInformation::NtQuerySystemInformation;
use windows_sys::Wdk::System::Threading::NtQueryInformationProcess;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_CANCELLED, ERROR_INVALID_PARAMETER,
    FILETIME, HANDLE, HWND, LPARAM, POINT, UNICODE_STRING, WAIT_OBJECT_0,
};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows_sys::Win32::Security::{
    GetSidIdentifierAuthority, GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation,
    LookupAccountSidW, TokenUser, TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, GetLongPathNameW, VerQueryValueW,
};
use windows_sys::Win32::System::RemoteDesktop::{
    ProcessIdToSessionId, WTSActive, WTSDisconnectSession, WTSDomainName, WTSEnumerateSessionsW,
    WTSFreeMemory, WTSQuerySessionInformationW, WTSUserName, WTS_CURRENT_SERVER_HANDLE,
};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::{
    GetActiveProcessorCount, GetExitCodeProcess, GetProcessAffinityMask, GetProcessTimes,
    IsProcessCritical, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW, SetPriorityClass,
    SetProcessAffinityMask, TerminateProcess, WaitForSingleObject, ABOVE_NORMAL_PRIORITY_CLASS,
    BELOW_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS, IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, PROCESS_SUSPEND_RESUME,
    PROCESS_TERMINATE, REALTIME_PRIORITY_CLASS,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GetAncestor, GetCursorPos, GetSystemMetrics, GetWindow,
    GetWindowLongW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, PostMessageW,
    WindowFromPoint, GA_ROOT, GWL_EXSTYLE, GW_OWNER, SM_SWAPBUTTON, WM_CLOSE, WS_EX_TOOLWINDOW,
};

#[link(name = "ntdll")]
extern "system" {
    fn NtSuspendProcess(process: HANDLE) -> i32;
    fn NtResumeProcess(process: HANDLE) -> i32;
}

/// `SYSTEM_PROCESS_INFORMATION`: the layout Task Manager relies on; its threads follow it.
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
    parent: usize,
    handles: u32,
    session: u32,
    unique_key: usize,
    virtual_peak: usize,
    virtual_size: usize,
    page_faults: u32,
    working_peak: usize,
    working: usize,
    quota: [usize; 4],
    pagefile: usize,
    pagefile_peak: usize,
    private_pages: usize,
    operations: [i64; 3],
    read_bytes: i64,
    write_bytes: i64,
    other_bytes: i64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ThreadEntry {
    kernel: i64,
    user: i64,
    created: i64,
    wait_time: u32,
    start: usize,
    ids: [usize; 2],
    priority: i32,
    base_priority: i32,
    switches: u32,
    state: u32,
    wait_reason: u32,
}

const PROCESS_LIST: i32 = 5;
const LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;
const COMMAND_LINE: i32 = 60;
/// Thread state "waiting" and the wait reason "suspended".
const WAITING: u32 = 5;
const SUSPENDED: u32 = 5;

/// One process of the system list.
struct Listed {
    raw: Raw,
    session: u32,
    handles: u32,
    virtual_size: u64,
    /// Where its entry starts in the buffer.
    at: usize,
}

fn list() -> Vec<Listed> {
    list_into(&mut Vec::new())
}

/// The list and the buffer it was read into, where the threads of each entry are.
fn list_into(buf: &mut Vec<u64>) -> Vec<Listed> {
    // u64 elements keep the buffer aligned for the entries
    *buf = vec![0; 128 * 1024];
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
        *buf = vec![0; (got as usize) / 8 + 16 * 1024];
    }
    let mut out = Vec::new();
    let mut at = 0usize;
    let bytes = buf.len() * 8;
    let head = std::mem::size_of::<ProcessEntry>();
    while at + head <= bytes {
        let base = buf.as_ptr().cast::<u8>();
        // SAFETY: the entry lies inside the buffer and starts where the previous one said.
        let e = unsafe { base.add(at).cast::<ProcessEntry>().read_unaligned() };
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
            let size = std::mem::size_of::<ThreadEntry>();
            let threads = (e.threads as usize).min((bytes - at - head) / size);
            let suspended = threads > 0
                && (0..threads).all(|i| {
                    // SAFETY: inside the buffer (the count is limited to what fits).
                    let t = unsafe {
                        base.add(at + head + i * size)
                            .cast::<ThreadEntry>()
                            .read_unaligned()
                    };
                    t.state == WAITING && t.wait_reason == SUSPENDED
                });
            out.push(Listed {
                raw: Raw {
                    pid: e.pid as u32,
                    ppid: e.parent as u32,
                    start: e.created.max(0) as u64,
                    state: if suspended { 'T' } else { 'R' },
                    flags: 0,
                    time: (e.user.max(0) + e.kernel.max(0)) as u64,
                    mem: e.private_working_set.max(0) as u64,
                    threads: e.threads,
                    prio: e.priority,
                    nice: 0,
                    read: Some(e.read_bytes.max(0) as u64),
                    write: Some(e.write_bytes.max(0) as u64),
                    name,
                },
                session: e.session,
                handles: e.handles,
                virtual_size: e.virtual_size as u64,
                at,
            });
        }
        if e.next == 0 {
            break;
        }
        at += e.next as usize;
    }
    out
}

/// What the system list says of one process, for its properties.
pub(crate) struct One {
    pub start: u64,
    /// Private working set.
    pub private: u64,
    pub virtual_size: u64,
    pub threads: Vec<OneThread>,
}

pub(crate) struct OneThread {
    pub tid: u32,
    /// 100 ns.
    pub time: u64,
    pub state: &'static str,
    pub start: usize,
}

pub(crate) fn one(pid: u32) -> Option<One> {
    let mut buf = Vec::new();
    let p = list_into(&mut buf).into_iter().find(|p| p.raw.pid == pid)?;
    let base = buf.as_ptr().cast::<u8>();
    let (head, size) = (
        std::mem::size_of::<ProcessEntry>(),
        std::mem::size_of::<ThreadEntry>(),
    );
    let room = (buf.len() * 8 - p.at - head) / size;
    let threads = (0..(p.raw.threads as usize).min(room))
        .map(|i| {
            // SAFETY: inside the buffer (the count is limited to what fits).
            let t = unsafe {
                base.add(p.at + head + i * size)
                    .cast::<ThreadEntry>()
                    .read_unaligned()
            };
            OneThread {
                tid: t.ids[1] as u32,
                time: (t.user.max(0) + t.kernel.max(0)) as u64,
                state: match (t.state, t.wait_reason) {
                    (1 | 2 | 3 | 7, _) => "run",
                    (4, _) => "zombie",
                    (WAITING, SUSPENDED) => "stop",
                    _ => "sleep",
                },
                start: t.start,
            }
        })
        .collect();
    Some(One {
        start: p.raw.start,
        private: p.raw.mem,
        virtual_size: p.virtual_size,
        threads,
    })
}

pub(crate) struct Handle(pub(crate) HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: a handle this value owns.
        unsafe { CloseHandle(self.0) };
    }
}

pub(crate) fn open(pid: u32, access: u32) -> Result<Handle, u32> {
    // SAFETY: plain values.
    let h = unsafe { OpenProcess(access, 0, pid) };
    if h.is_null() {
        // SAFETY: no arguments.
        return Err(unsafe { GetLastError() });
    }
    Ok(Handle(h))
}

fn created(h: &Handle) -> Option<u64> {
    // SAFETY: zeroed plain structures.
    let mut t: [FILETIME; 4] = unsafe { std::mem::zeroed() };
    let [c, e, k, u] = &mut t;
    // SAFETY: an open handle and four places to write to.
    let ok = unsafe { GetProcessTimes(h.0, c, e, k, u) };
    (ok != 0).then(|| (u64::from(t[0].dwHighDateTime) << 32) | u64::from(t[0].dwLowDateTime))
}

pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// The path with its long names. Windows names one folder `RUNNER~1` or `runneradmin`, by how it was given to whoever
/// is asked, and only the long form can be compared. What no longer exists keeps its last parts as they are.
pub(crate) fn long_path(path: &str) -> String {
    // a short name always has a "~": nothing is asked about the rest
    if !path.contains('~') {
        return path.to_string();
    }
    // past the old limit of length only the `\\?\` form is taken
    let deep = path.len() >= 248 && path.get(1..3) == Some(":\\");
    let asked = wide(&if deep {
        format!("\\\\?\\{path}")
    } else {
        path.to_string()
    });
    let mut buf = vec![0u16; 32768];
    // SAFETY: a terminated string, and a buffer with its length in characters.
    let n =
        unsafe { GetLongPathNameW(asked.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n > 0 && n < buf.len() {
        let long = String::from_utf16_lossy(&buf[..n]);
        return match long.strip_prefix("\\\\?\\") {
            Some(rest) if deep => rest.to_string(),
            _ => long,
        };
    }
    match path.rsplit_once('\\') {
        Some((above, name)) if above.contains('~') => format!("{}\\{name}", long_path(above)),
        _ => path.to_string(),
    }
}

pub(crate) fn image_path(h: &Handle) -> Option<String> {
    let mut buf = vec![0u16; 4096];
    let mut len = buf.len() as u32;
    // SAFETY: a buffer and its length in characters.
    let ok = unsafe { QueryFullProcessImageNameW(h.0, 0, buf.as_mut_ptr(), &mut len) };
    (ok != 0).then(|| long_path(&String::from_utf16_lossy(&buf[..len as usize])))
}

/// The command line as Windows itself keeps it for this question (no memory of the process is read).
fn command_line(h: &Handle) -> Option<String> {
    let mut buf = vec![0u64; 4200];
    let mut got = 0u32;
    // SAFETY: a buffer and its size in bytes.
    let r = unsafe {
        NtQueryInformationProcess(
            h.0,
            COMMAND_LINE,
            buf.as_mut_ptr().cast(),
            (buf.len() * 8) as u32,
            &mut got,
        )
    };
    if r != 0 {
        return None;
    }
    // SAFETY: on success the buffer starts with a UNICODE_STRING pointing into itself.
    let s = unsafe { &*buf.as_ptr().cast::<UNICODE_STRING>() };
    if s.Buffer.is_null() || s.Length == 0 {
        return None;
    }
    // SAFETY: as above, `Length` bytes of UTF-16.
    let text = String::from_utf16_lossy(unsafe {
        std::slice::from_raw_parts(s.Buffer, usize::from(s.Length) / 2)
    });
    Some(text.chars().take(2048).collect())
}

/// "DOMAIN\name" of the account a process runs as.
pub(crate) fn account(h: &Handle) -> Option<String> {
    account_of(h).map(|a| a.0)
}

/// Whether an account belongs to this computer: a built-in one (SYSTEM, services, window manager), or one whose
/// domain is the computer itself. `numbers` are the authority of its SID and the first part after it.
fn local_account(numbers: (u8, u32), domain: &str, computer: &str) -> bool {
    match numbers {
        // Entra ID (Azure AD)
        (12, _) => false,
        // accounts of a computer or of a domain
        (5, 21) => domain.eq_ignore_ascii_case(computer),
        _ => true,
    }
}

/// The name of the account and whether it is of this computer.
fn account_of(h: &Handle) -> Option<(String, bool)> {
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: an open handle and a place for the token.
    if unsafe { OpenProcessToken(h.0, TOKEN_QUERY, &mut token) } == 0 {
        return None;
    }
    let token = Handle(token);
    let mut buf = vec![0u64; 64];
    let mut got = 0u32;
    // SAFETY: a buffer and its size in bytes.
    let ok = unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            buf.as_mut_ptr().cast(),
            (buf.len() * 8) as u32,
            &mut got,
        )
    };
    if ok == 0 {
        return None;
    }
    // SAFETY: on success the buffer holds a TOKEN_USER whose SID points into it.
    let user = unsafe { &*buf.as_ptr().cast::<TOKEN_USER>() };
    let (mut name, mut domain) = ([0u16; 256], [0u16; 256]);
    let (mut n, mut d, mut kind) = (256u32, 256u32, 0);
    // SAFETY: two buffers with their lengths.
    let ok = unsafe {
        LookupAccountSidW(
            std::ptr::null(),
            user.User.Sid,
            name.as_mut_ptr(),
            &mut n,
            domain.as_mut_ptr(),
            &mut d,
            &mut kind,
        )
    };
    if ok == 0 {
        return None;
    }
    let name = String::from_utf16_lossy(&name[..n as usize]);
    let domain = String::from_utf16_lossy(&domain[..d as usize]);
    // SAFETY: the SID of the token data, which is valid; its authority and first part are read.
    let numbers = unsafe {
        let authority = (*GetSidIdentifierAuthority(user.User.Sid)).Value[5];
        let parts = *GetSidSubAuthorityCount(user.User.Sid);
        let first = if parts > 0 {
            *GetSidSubAuthority(user.User.Sid, 0)
        } else {
            0
        };
        (authority, first)
    };
    let computer = std::env::var("COMPUTERNAME").unwrap_or_default();
    let local = local_account(numbers, &domain, &computer);
    Some(if domain.is_empty() {
        (name, local)
    } else {
        (format!("{domain}\\{name}"), local)
    })
}

/// A line of the version information of a program file: "FileDescription", "CompanyName".
pub(crate) fn version_text(path: &str, line: &str) -> Option<String> {
    let path = wide(path);
    // SAFETY: a terminated string.
    let size = unsafe { GetFileVersionInfoSizeW(path.as_ptr(), std::ptr::null_mut()) };
    if size == 0 || size > 1 << 20 {
        return None;
    }
    let mut data = vec![0u64; size as usize / 8 + 1];
    // SAFETY: a buffer of at least `size` bytes.
    if unsafe { GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr().cast()) } == 0 {
        return None;
    }
    let query = |sub: &str| -> Option<(*const u8, u32)> {
        let sub = wide(sub);
        let mut at: *mut c_void = std::ptr::null_mut();
        let mut len = 0u32;
        // SAFETY: the data of GetFileVersionInfoW and two places to write to.
        let ok = unsafe { VerQueryValueW(data.as_ptr().cast(), sub.as_ptr(), &mut at, &mut len) };
        (ok != 0 && len > 0).then_some((at.cast_const().cast(), len))
    };
    let (langs, len) = query("\\VarFileInfo\\Translation")?;
    if len < 4 {
        return None;
    }
    // SAFETY: at least one pair of language and code page.
    let (lang, page) = unsafe {
        (
            langs.cast::<u16>().read_unaligned(),
            langs.cast::<u16>().add(1).read_unaligned(),
        )
    };
    let (text, len) = query(&format!("\\StringFileInfo\\{lang:04x}{page:04x}\\{line}"))?;
    // SAFETY: `len` characters inside the version data.
    let s = String::from_utf16_lossy(unsafe {
        std::slice::from_raw_parts(text.cast::<u16>(), len as usize)
    });
    let s = s.trim_end_matches('\0').trim();
    (!s.is_empty()).then(|| s.to_string())
}

/// The main window of each process that has one: visible, its own, not a tool window, not hidden by the system.
fn windows() -> HashMap<u32, String> {
    unsafe extern "system" fn each(window: HWND, data: LPARAM) -> i32 {
        // SAFETY: `data` is the map given below; the calls take any window.
        unsafe {
            if IsWindowVisible(window) == 0
                || !GetWindow(window, GW_OWNER).is_null()
                || GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0
            {
                return 1;
            }
            let mut cloaked = 0u32;
            DwmGetWindowAttribute(window, DWMWA_CLOAKED as u32, (&raw mut cloaked).cast(), 4);
            let mut title = [0u16; 256];
            let n = GetWindowTextW(window, title.as_mut_ptr(), 256);
            let mut pid = 0u32;
            GetWindowThreadProcessId(window, &mut pid);
            if cloaked == 0 && n > 0 && pid != 0 {
                let map = &mut *(data as *mut HashMap<u32, String>);
                map.entry(pid)
                    .or_insert_with(|| String::from_utf16_lossy(&title[..n as usize]));
            }
        }
        1
    }
    let mut out: HashMap<u32, String> = HashMap::new();
    // SAFETY: the callback gets the address of `out`, which outlives the call.
    unsafe { EnumWindows(Some(each), (&raw mut out) as LPARAM) };
    out
}

/// Without these Windows stops working.
const SYSTEM: [&str; 12] = [
    "System",
    "Registry",
    "Memory Compression",
    "Secure System",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "dwm.exe",
    "fontdrvhost.exe",
];

pub struct WinTasks {
    tracker: Tracker,
    began: Instant,
    cores: usize,
    me: Option<String>,
    /// Descriptions by program file.
    descriptions: HashMap<String, Option<String>>,
}

impl Default for WinTasks {
    fn default() -> Self {
        // SAFETY: all processor groups.
        let cores = unsafe { GetActiveProcessorCount(0xffff) }.max(1) as usize;
        Self {
            tracker: Tracker::default(),
            began: Instant::now(),
            cores,
            me: open(std::process::id(), PROCESS_QUERY_LIMITED_INFORMATION)
                .ok()
                .and_then(|h| account(&h)),
            descriptions: HashMap::new(),
        }
    }
}

impl WinTasks {
    fn facts(&mut self, p: &Listed, d256: bool) -> Facts {
        let pid = p.raw.pid;
        let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok();
        let exe = h.as_ref().and_then(image_path);
        let account = h.as_ref().and_then(account_of);
        let local = account.as_ref().is_some_and(|a| a.1);
        let user = account.map(|a| a.0);
        let cmd = h.as_ref().and_then(command_line);
        let mut critical = 0;
        if let Some(h) = &h {
            // SAFETY: an open handle and a place for the answer.
            unsafe { IsProcessCritical(h.0, &mut critical) };
        }
        let name = p.raw.name.clone();
        let system = critical != 0 || SYSTEM.iter().any(|s| s.eq_ignore_ascii_case(&name));
        let kind = if d256 {
            "d256"
        } else if system {
            "sys"
        } else if p.session == 0 {
            "svc"
        } else if user.is_some() && user == self.me {
            "own"
        } else {
            ""
        };
        let desc = exe.as_ref().and_then(|path| {
            self.descriptions
                .entry(path.clone())
                .or_insert_with(|| version_text(path, "FileDescription"))
                .clone()
        });
        Facts {
            pid,
            start: p.raw.start.to_string(),
            // the system counts 100 ns from 1601
            began: (p.raw.start / 10_000).checked_sub(11_644_473_600_000),
            name,
            user: user.unwrap_or_default(),
            noaccess: cmd.is_none() || exe.is_none(),
            local,
            cmd,
            exe,
            ctr: None,
            kind,
            desc,
            critical: system || pid == std::process::id(),
        }
    }

    pub fn sample(&mut self, full: bool) -> Snapshot {
        if full {
            self.tracker.forget_sent();
        }
        let listed = list();
        let clock = self.began.elapsed().as_secs_f64();
        // the time all processors had: in the units of the process times (100 ns)
        let total = (clock * 1e7) as u64 * self.cores as u64;
        let mine = {
            let mut set = HashSet::from([std::process::id()]);
            loop {
                let more: Vec<u32> = listed
                    .iter()
                    .filter(|p| set.contains(&p.raw.ppid) && !set.contains(&p.raw.pid))
                    .map(|p| p.raw.pid)
                    .collect();
                if more.is_empty() {
                    break set;
                }
                set.extend(more);
            }
        };
        let raw: Vec<Raw> = listed.iter().map(|p| p.raw.clone()).collect();
        let unknown: Vec<&Listed> = listed
            .iter()
            .filter(|p| !self.tracker.sent.contains(&(p.raw.pid, p.raw.start)))
            .collect();
        let facts: Vec<Facts> = unknown
            .into_iter()
            .map(|p| self.facts(p, mine.contains(&p.raw.pid)))
            .collect();
        let mut procs: Vec<Row> = self.tracker.rows(&raw, total, clock);
        self.tracker
            .sent
            .extend(raw.iter().map(|p| (p.pid, p.start)));
        let mut titles = windows();
        for (row, p) in procs.iter_mut().zip(&listed) {
            row.handles = Some(p.handles);
            row.window = titles.remove(&row.pid);
        }
        // SAFETY: a zeroed structure with its size set.
        let mut memory: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        memory.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        // SAFETY: as above.
        unsafe { GlobalMemoryStatusEx(&mut memory) };
        Snapshot {
            os: "windows",
            actions: true,
            off: false,
            cores: self.cores,
            ram: memory.ullTotalPhys,
            full,
            procs,
            facts,
        }
    }
}

/// The processors a process is allowed on, as a hexadecimal mask.
pub fn affinity(pid: u32) -> Option<String> {
    let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    let (mut own, mut system) = (0usize, 0usize);
    // SAFETY: an open handle and two places to write to.
    let ok = unsafe { GetProcessAffinityMask(h.0, &mut own, &mut system) };
    (ok != 0).then(|| format!("{own:x}"))
}

fn failed(pid: u32, error: u32) -> Outcome {
    let code = match error {
        ERROR_ACCESS_DENIED => "denied",
        // no process has this number
        ERROR_INVALID_PARAMETER => "gone",
        _ => "failed",
    };
    Outcome::new(
        pid,
        code,
        std::io::Error::from_raw_os_error(error as i32).to_string(),
    )
}

fn act_one(action: &Action, t: &Target) -> Outcome {
    let access = match action {
        Action::End => PROCESS_TERMINATE,
        Action::Suspend | Action::Resume => PROCESS_SUSPEND_RESUME,
        Action::Priority(_) | Action::Affinity(_) => PROCESS_SET_INFORMATION,
        Action::Close => PROCESS_QUERY_LIMITED_INFORMATION,
        _ => return Outcome::new(t.pid, "failed", ""),
    };
    // the handle holds on to the process: its number cannot go to another one while it is open
    let h = match open(t.pid, access | PROCESS_QUERY_LIMITED_INFORMATION) {
        Ok(h) => h,
        Err(e) => return failed(t.pid, e),
    };
    if created(&h).map(|c| c.to_string()).as_deref() != Some(t.start.as_str()) {
        return Outcome::new(t.pid, "changed", "");
    }
    if *action == Action::Close {
        return close_windows(t.pid);
    }
    // SAFETY: an open handle with the rights asked for; plain values.
    let ok = unsafe {
        match action {
            Action::End => TerminateProcess(h.0, 1) != 0,
            Action::Suspend => NtSuspendProcess(h.0) >= 0,
            Action::Resume => NtResumeProcess(h.0) >= 0,
            Action::Priority(n) => {
                let class = [
                    IDLE_PRIORITY_CLASS,
                    BELOW_NORMAL_PRIORITY_CLASS,
                    NORMAL_PRIORITY_CLASS,
                    ABOVE_NORMAL_PRIORITY_CLASS,
                    HIGH_PRIORITY_CLASS,
                    REALTIME_PRIORITY_CLASS,
                ][usize::from(*n).min(5)];
                SetPriorityClass(h.0, class) != 0
            }
            Action::Affinity(mask) => SetProcessAffinityMask(h.0, *mask as usize) != 0,
            _ => false,
        }
    };
    if ok {
        Outcome::new(t.pid, "ok", "")
    } else {
        // SAFETY: no arguments.
        failed(t.pid, unsafe { GetLastError() })
    }
}

/// Ask a program to close, as a click on the cross of its windows does; it may ask to save first.
fn close_windows(pid: u32) -> Outcome {
    unsafe extern "system" fn each(window: HWND, data: LPARAM) -> i32 {
        // SAFETY: `data` is the address of the pair below, which lives while the windows are listed.
        unsafe {
            let want = &mut *(data as *mut (u32, Vec<HWND>));
            let mut pid = 0u32;
            GetWindowThreadProcessId(window, &mut pid);
            if pid == want.0 && IsWindowVisible(window) != 0 {
                want.1.push(window);
            }
        }
        1
    }
    let mut want: (u32, Vec<HWND>) = (pid, Vec::new());
    // SAFETY: the callback gets the address of `want`, which outlives the call.
    unsafe { EnumWindows(Some(each), (&raw mut want) as LPARAM) };
    if want.1.is_empty() {
        return Outcome::new(pid, "nowindow", "");
    }
    for window in want.1 {
        // SAFETY: a message without parameters; a window that is gone by now is refused by the system.
        if unsafe { PostMessageW(window, WM_CLOSE, 0, 0) } == 0 {
            // SAFETY: no arguments.
            return failed(pid, unsafe { GetLastError() });
        }
    }
    Outcome::new(pid, "ok", "")
}

/// The parent of every process.
pub(crate) fn parents() -> HashMap<u32, u32> {
    list().iter().map(|p| (p.raw.pid, p.raw.ppid)).collect()
}

/// What "who uses it" shows of a process.
pub(crate) struct Known {
    pub pid: u32,
    pub start: u64,
    pub name: String,
    pub user: String,
    pub critical: bool,
    pub window: bool,
}

pub(crate) fn describe(pids: &HashSet<u32>) -> Vec<Known> {
    let titles = windows();
    let mut tasks = WinTasks::default();
    list()
        .iter()
        .filter(|p| pids.contains(&p.raw.pid))
        .map(|p| {
            let f = tasks.facts(p, false);
            Known {
                pid: p.raw.pid,
                start: p.raw.start,
                name: f.name,
                user: f.user,
                critical: f.critical,
                window: titles.contains_key(&p.raw.pid),
            }
        })
        .collect()
}

pub fn act(action: &Action, targets: &[Target]) -> Vec<Outcome> {
    targets.iter().map(|t| act_one(action, t)).collect()
}

// ------------------------------------------------------------------ with administrator rights

/// The first argument of the program that makes it do one action and end.
pub const HELPER_ARG: &str = "--task-helper";

/// Exit codes of the helper.
const DONE: u32 = 0;
const CHANGED: u32 = 2;
const GONE: u32 = 3;
const DENIED: u32 = 4;
const FAILED: u32 = 5;
const REFUSED: u32 = 6;

/// The arguments the helper is given: `--task-helper <parent> <action> <value or -> <pid:start>…`.
fn helper_arguments(parent: u32, action: &Action, targets: &[Target]) -> String {
    let (name, value) = action.words();
    let value = if value.is_empty() { "-".into() } else { value };
    let mut out = format!("{HELPER_ARG} {parent} {name} {value}");
    for t in targets {
        let start: u64 = t.start.parse().unwrap_or(0);
        out.push_str(&format!(" {}:{start}", t.pid));
    }
    out
}

fn helper_words(args: &[String]) -> Option<(u32, Action, Vec<Target>)> {
    let [parent, name, value, targets @ ..] = args else {
        return None;
    };
    let value = if value == "-" { "" } else { value };
    let targets: Vec<Target> = targets
        .iter()
        .map(|t| {
            let (pid, start) = t.split_once(':')?;
            start.parse::<u64>().ok()?;
            Some(Target {
                pid: pid.parse().ok()?,
                start: start.to_string(),
            })
        })
        .collect::<Option<_>>()?;
    (!targets.is_empty()).then_some(())?;
    Some((parent.parse().ok()?, Action::parse(name, value)?, targets))
}

/// Whether the process that started this one is d256 Shell itself (the same program file).
fn from_ourselves(parent: u32) -> bool {
    let Ok(own) = std::env::current_exe() else {
        return false;
    };
    let real = list()
        .iter()
        .find(|p| p.raw.pid == std::process::id())
        .map(|p| p.raw.ppid);
    let image = open(parent, PROCESS_QUERY_LIMITED_INFORMATION)
        .ok()
        .and_then(|h| image_path(&h));
    real == Some(parent)
        && image
            .is_some_and(|p| p.to_lowercase() == long_path(&own.to_string_lossy()).to_lowercase())
}

/// A session of a person on this computer.
#[derive(Debug, Clone, serde::Serialize)]
pub struct UserSession {
    pub id: u32,
    /// `DOMAIN\name`.
    pub user: String,
    /// The one this program runs in.
    pub current: bool,
    /// Somebody is looking at it now (on the screen or over remote desktop).
    pub connected: bool,
}

/// What `WTSQuerySessionInformationW` says of a session, as text.
fn session_text(id: u32, what: i32) -> String {
    let mut at = std::ptr::null_mut();
    let mut bytes = 0u32;
    // SAFETY: on success `at` is a terminated string the caller frees.
    unsafe {
        if WTSQuerySessionInformationW(WTS_CURRENT_SERVER_HANDLE, id, what, &mut at, &mut bytes)
            == 0
        {
            return String::new();
        }
        let mut len = 0;
        while *at.add(len) != 0 {
            len += 1;
        }
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(at, len));
        WTSFreeMemory(at.cast());
        text
    }
}

pub fn user_sessions() -> Vec<UserSession> {
    let mut list = std::ptr::null_mut();
    let mut count = 0u32;
    // SAFETY: on success `list` holds `count` entries and is freed below.
    if unsafe { WTSEnumerateSessionsW(WTS_CURRENT_SERVER_HANDLE, 0, 1, &mut list, &mut count) } == 0
    {
        return Vec::new();
    }
    let mut own = 0u32;
    // SAFETY: our own process number.
    unsafe { ProcessIdToSessionId(std::process::id(), &mut own) };
    // SAFETY: as the call said.
    let found = unsafe { std::slice::from_raw_parts(list, count as usize) }
        .iter()
        .filter_map(|s| {
            let name = session_text(s.SessionId, WTSUserName);
            if name.is_empty() {
                return None;
            }
            let domain = session_text(s.SessionId, WTSDomainName);
            Some(UserSession {
                id: s.SessionId,
                user: format!("{domain}\\{name}"),
                current: s.SessionId == own,
                connected: s.State == WTSActive,
            })
        })
        .collect();
    // SAFETY: the memory of the call above.
    unsafe { WTSFreeMemory(list.cast()) };
    found
}

/// The screen of the session is taken away; its programs go on.
pub fn disconnect_session(id: u32) -> Done {
    if !user_sessions().iter().any(|s| s.id == id) {
        return Done::new("failed", "");
    }
    // SAFETY: plain values.
    if unsafe { WTSDisconnectSession(WTS_CURRENT_SERVER_HANDLE, id, 0) } != 0 {
        return Done::new("ok", "");
    }
    // SAFETY: no arguments.
    match unsafe { GetLastError() } {
        ERROR_ACCESS_DENIED => Done::new("denied", ""),
        e => Done::new(
            "failed",
            std::io::Error::from_raw_os_error(e as i32).to_string(),
        ),
    }
}

pub fn elevated_disconnect(id: u32) -> Done {
    helper_done(&format!(
        "{HELPER_ARG} {} session disconnect {}",
        std::process::id(),
        hex(&id.to_string())
    ))
}

/// The window the cursor is over once the mouse button, held down now, is let go. `None`: let go over this program, over
/// nothing, or the button was never let go.
pub fn window_pick() -> Option<u32> {
    // SAFETY: no pointers; a swapped mouse has its main button on the right.
    let button = if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 {
        VK_RBUTTON
    } else {
        VK_LBUTTON
    };
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    // SAFETY: a key number.
    while unsafe { GetAsyncKeyState(i32::from(button)) } < 0 {
        if std::time::Instant::now() > until {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    let mut point = POINT { x: 0, y: 0 };
    // SAFETY: a structure to fill.
    if unsafe { GetCursorPos(&mut point) } == 0 {
        return None;
    }
    // SAFETY: plain values; a null window is answered with zero.
    let window = unsafe { GetAncestor(WindowFromPoint(point), GA_ROOT) };
    let mut pid = window_process(window);
    // the window of a Store app is a frame of another program around it
    let frame = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)
        .ok()
        .and_then(|h| image_path(&h))
        .is_some_and(|p| {
            p.to_ascii_lowercase()
                .ends_with("\\applicationframehost.exe")
        });
    if frame {
        let mut inner = (pid, pid);
        // SAFETY: the callback gets the pointer to `inner`, which outlives the call.
        unsafe { EnumChildWindows(window, Some(other_process), &mut inner as *mut _ as LPARAM) };
        pid = inner.1;
    }
    (pid != 0 && pid != std::process::id()).then_some(pid)
}

fn window_process(window: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: a window handle, possibly gone, and a number to fill.
    unsafe { GetWindowThreadProcessId(window, &mut pid) };
    pid
}

/// Stops at the first child window of another process than the frame's (`.0`) and notes it (`.1`).
unsafe extern "system" fn other_process(window: HWND, found: LPARAM) -> BOOL {
    // SAFETY: `found` is the pointer given to EnumChildWindows.
    let found = unsafe { &mut *(found as *mut (u32, u32)) };
    let pid = window_process(window);
    if pid != 0 && pid != found.0 {
        found.1 = pid;
        return 0;
    }
    1
}

/// The program started with [`HELPER_ARG`]: `args` are what follows it. Returns the exit code.
pub fn helper(args: &[String]) -> i32 {
    if let Some((parent, job)) = helper_job(args) {
        if !from_ourselves(parent) {
            return REFUSED as i32;
        }
        let done = match job {
            Job::Service(op, name) => services_win::act(op, &name),
            Job::Startup(on, id) => services_win::set_startup(&id, on),
            Job::Disconnect(id) => disconnect_session(id),
        };
        return match done.code {
            "ok" => DONE,
            "denied" => DENIED,
            _ => FAILED,
        } as i32;
    }
    let Some((parent, action, targets)) = helper_words(args) else {
        return REFUSED as i32;
    };
    if !from_ourselves(parent) {
        return REFUSED as i32;
    }
    let done = act(&action, &targets);
    let has = |code| done.iter().any(|o| o.code == code);
    (if has("denied") {
        DENIED
    } else if has("failed") {
        FAILED
    } else if has("changed") {
        CHANGED
    } else if done.iter().all(|o| o.code == "gone") {
        GONE
    } else {
        DONE
    }) as i32
}

/// The other actions of the helper: one service or one startup entry.
#[derive(Debug, PartialEq)]
enum Job {
    Service(Op, String),
    Startup(bool, String),
    Disconnect(u32),
}

/// Names may hold spaces: they cross the command line as hexadecimal digits.
fn hex(text: &str) -> String {
    text.bytes().map(|b| format!("{b:02x}")).collect()
}

fn unhex(digits: &str) -> Option<String> {
    let bytes = (0..digits.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(digits.get(i..i + 2)?, 16).ok())
        .collect::<Option<Vec<_>>>()?;
    String::from_utf8(bytes).ok().filter(|s| !s.is_empty())
}

/// `--task-helper <parent> service <start|stop|restart|auto|manual|disabled> <name>`, or
/// `--task-helper <parent> startup <on|off> <id>`; name and id as [`hex`].
fn helper_job(args: &[String]) -> Option<(u32, Job)> {
    let [parent, what, how, name] = args else {
        return None;
    };
    let name = unhex(name)?;
    let job = match (what.as_str(), how.as_str()) {
        ("service", op) => Job::Service(Op::parse(op)?, name),
        ("startup", "on") => Job::Startup(true, name),
        ("startup", "off") => Job::Startup(false, name),
        ("session", "disconnect") => Job::Disconnect(name.parse().ok()?),
        _ => return None,
    };
    Some((parent.parse().ok()?, job))
}

fn helper_done(parameters: &str) -> Done {
    match run_helper(parameters) {
        Ok(DONE) => Done::new("ok", ""),
        Ok(DENIED) => Done::new("denied", ""),
        Ok(_) => Done::new("failed", ""),
        Err(code) => Done::new(code, ""),
    }
}

pub fn elevated_service(op: Op, name: &str) -> Done {
    helper_done(&format!(
        "{HELPER_ARG} {} service {} {}",
        std::process::id(),
        op.word(),
        hex(name)
    ))
}

pub fn elevated_startup(id: &str, on: bool) -> Done {
    helper_done(&format!(
        "{HELPER_ARG} {} startup {} {}",
        std::process::id(),
        if on { "on" } else { "off" },
        hex(id)
    ))
}

/// Ask Windows for administrator rights for this one action. "cancelled": the user said no.
pub fn elevated(action: &Action, targets: &[Target]) -> Vec<Outcome> {
    let all = |code: &'static str| {
        targets
            .iter()
            .map(|t| Outcome::new(t.pid, code, ""))
            .collect::<Vec<_>>()
    };
    let code = match run_helper(&helper_arguments(std::process::id(), action, targets)) {
        Ok(code) => code,
        Err(word) => return all(word),
    };
    all(match code {
        DONE => "ok",
        CHANGED => "changed",
        GONE => "gone",
        DENIED => "denied",
        _ => "failed",
    })
}

/// Start ourselves through the permission question of Windows and wait for the exit code.
fn run_helper(arguments: &str) -> Result<u32, &'static str> {
    let Ok(own) = std::env::current_exe() else {
        return Err("failed");
    };
    let file = wide(&own.to_string_lossy());
    let verb = wide("runas");
    let parameters = wide(arguments);
    // SAFETY: a zeroed structure, filled below; the strings outlive the call.
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = parameters.as_ptr();
    // SAFETY: as above.
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        // SAFETY: no arguments.
        return Err(if unsafe { GetLastError() } == ERROR_CANCELLED {
            "cancelled"
        } else {
            "failed"
        });
    }
    if info.hProcess.is_null() {
        return Err("failed");
    }
    let process = Handle(info.hProcess);
    let mut code = FAILED;
    // SAFETY: the handle of the started helper.
    unsafe {
        if WaitForSingleObject(process.0, 30_000) == WAIT_OBJECT_0 {
            GetExitCodeProcess(process.0, &mut code);
        }
    }
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    /// A process of our own that only waits.
    fn waiting() -> std::process::Child {
        Command::new("ping.exe")
            .args(["-n", "60", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .creation_flags(0x0800_0000)
            .spawn()
            .unwrap()
    }

    fn found(tasks: &mut WinTasks, pid: u32) -> (Facts, Row) {
        let s = tasks.sample(true);
        (
            s.facts.into_iter().find(|f| f.pid == pid).unwrap(),
            s.procs.into_iter().find(|p| p.pid == pid).unwrap(),
        )
    }

    /// The cost of the list of this computer once a second. Run by hand with `--ignored --nocapture`.
    #[test]
    #[ignore = "a measurement, not a check"]
    fn measure_the_list() {
        let me = open(std::process::id(), PROCESS_QUERY_LIMITED_INFORMATION).unwrap();
        let used = || {
            // SAFETY: zeroed plain structures.
            let mut t: [FILETIME; 4] = unsafe { std::mem::zeroed() };
            let [c, e, k, u] = &mut t;
            // SAFETY: an open handle and four places to write to.
            unsafe { GetProcessTimes(me.0, c, e, k, u) };
            let of =
                |f: &FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
            (of(&t[2]) + of(&t[3])) as f64 / 1e7
        };
        let mut tasks = WinTasks::default();
        let began = Instant::now();
        let first = tasks.sample(true);
        let described = began.elapsed();
        let (cpu, began) = (used(), Instant::now());
        for _ in 0..20 {
            std::thread::sleep(std::time::Duration::from_secs(1));
            std::hint::black_box(serde_json::to_vec(&tasks.sample(false)).unwrap());
        }
        println!(
            "{} processes; first list {described:?}; once a second: {:.2} % of one core, {} processors",
            first.procs.len(),
            100.0 * (used() - cpu) / began.elapsed().as_secs_f64(),
            tasks.cores
        );
    }

    #[test]
    fn accounts_of_this_computer_are_told_from_those_of_a_domain() {
        assert!(local_account((5, 18), "NT AUTHORITY", "PC"));
        assert!(local_account((5, 90), "Window Manager", "PC"));
        assert!(local_account((5, 21), "pc", "PC"));
        assert!(!local_account((5, 21), "CORP", "PC"));
        assert!(!local_account((12, 1), "AzureAD", "PC"));
    }

    #[test]
    fn the_processes_of_this_computer_are_described() {
        let mut tasks = WinTasks::default();
        let (facts, row) = found(&mut tasks, std::process::id());
        assert!(
            facts.exe.as_deref().is_some_and(|e| e.ends_with(".exe")),
            "{facts:?}"
        );
        assert!(facts.cmd.is_some() && !facts.user.is_empty(), "{facts:?}");
        assert_eq!(facts.kind, "d256");
        // our own account: of this computer unless the machine is in a domain
        let computer = std::env::var("COMPUTERNAME").unwrap();
        let ours = facts
            .user
            .to_lowercase()
            .starts_with(&format!("{}\\", computer.to_lowercase()));
        assert_eq!(facts.local, ours, "{}", facts.user);
        assert!(facts.critical && !facts.noaccess && row.mem > 0 && row.threads > 0);
        std::thread::sleep(std::time::Duration::from_millis(200));
        let next = tasks.sample(false);
        assert!(!next.facts.iter().any(|f| f.pid == std::process::id()));
        let me = next
            .procs
            .iter()
            .find(|p| p.pid == std::process::id())
            .unwrap();
        assert!(me.cpu.is_some() && me.r.is_some());
        assert!(next.procs.len() > 10 && next.ram > 0 && next.cores > 0);
    }

    #[test]
    fn our_own_process_is_suspended_lowered_and_ended() {
        let mut tasks = WinTasks::default();
        let mut child = waiting();
        let pid = child.id();
        let (_, row) = found(&mut tasks, pid);
        let t = [Target {
            pid,
            start: row.start.clone(),
        }];
        let other = [Target {
            pid,
            start: "1".into(),
        }];
        assert_eq!(act(&Action::End, &other)[0].code, "changed");
        // it has no window: it cannot be asked to close, and it stays
        assert_eq!(act(&Action::Close, &t)[0].code, "nowindow");
        assert_eq!(act(&Action::Suspend, &t)[0].code, "ok");
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert_eq!(found(&mut tasks, pid).1.state, "stop");
        assert_eq!(act(&Action::Resume, &t)[0].code, "ok");
        assert_eq!(act(&Action::Priority(1), &t)[0].code, "ok");
        assert_eq!(act(&Action::Affinity(1), &t)[0].code, "ok");
        assert_eq!(affinity(pid).as_deref(), Some("1"));
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert_eq!(found(&mut tasks, pid).1.prio, 6);
        assert_eq!(act(&Action::End, &t)[0].code, "ok");
        assert_eq!(child.wait().unwrap().code(), Some(1));
    }

    #[test]
    fn the_helper_knows_one_service_and_one_startup_entry() {
        let words =
            |line: &str| -> Vec<String> { line.split(' ').map(String::from).collect::<Vec<_>>() };
        let line = format!("42 startup off {}", hex("u:run:My Программа"));
        assert_eq!(
            helper_job(&words(&line)),
            Some((42, Job::Startup(false, "u:run:My Программа".into())))
        );
        let line = format!("42 service restart {}", hex("Spooler"));
        assert_eq!(
            helper_job(&words(&line)),
            Some((42, Job::Service(Op::Restart, "Spooler".into())))
        );
        for bad in ["42 service delete 41", "42 service stop zz", "42 run on 41"] {
            assert!(helper_job(&words(bad)).is_none(), "{bad}");
        }
        // not started by the program itself
        assert_eq!(helper(&words("4 service stop 41")), REFUSED as i32);
    }

    #[test]
    fn the_helper_takes_one_described_action_and_only_from_us() {
        let t = vec![Target {
            pid: 7,
            start: "133000000000000000".into(),
        }];
        let line = helper_arguments(42, &Action::Priority(4), &t);
        assert_eq!(line, "--task-helper 42 priority 4 7:133000000000000000");
        let words: Vec<String> = line.split(' ').skip(1).map(String::from).collect();
        assert_eq!(helper_words(&words), Some((42, Action::Priority(4), t)));
        let bad = |line: &str| {
            helper_words(&line.split(' ').map(String::from).collect::<Vec<_>>()).is_none()
        };
        assert!(bad("42 end -"));
        assert!(bad("42 run cmd 7:1"));
        assert!(bad("42 end - 7:x"));
        // started by something else than the program itself: nothing is done
        assert_eq!(
            helper(&["4".into(), "end".into(), "-".into(), "7:1".into()]),
            REFUSED as i32
        );
    }
}
