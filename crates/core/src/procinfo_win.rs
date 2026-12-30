//! The facts of one process and the network connections on Windows (see [`crate::procinfo`]): direct calls only.
//! What the rights of the user do not give is said to be not given.
use crate::procinfo::{Conn, Connections, Details, Field, Module, OpenFile, Section, Thread};
use crate::tasks_win::{self, Handle};
use crate::{holders_win, procinfo};
use std::ffi::c_void;
use windows_sys::Wdk::System::Threading::NtQueryInformationThread;
use windows_sys::Win32::Foundation::{HANDLE, HMODULE, LUID};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, GetExtendedUdpTable, TCP_TABLE_OWNER_PID_ALL, UDP_TABLE_OWNER_PID,
};
use windows_sys::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, LookupAccountSidW,
    LookupPrivilegeNameW, TokenElevation, TokenGroups, TokenIntegrityLevel, TokenPrivileges, PSID,
    SID_AND_ATTRIBUTES, TOKEN_INFORMATION_CLASS, TOKEN_QUERY,
};
use windows_sys::Win32::System::ProcessStatus::{
    K32EnumProcessModulesEx, K32GetModuleFileNameExW, K32GetModuleInformation,
    K32GetProcessMemoryInfo, MODULEINFO, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows_sys::Win32::System::Threading::{
    OpenProcessToken, OpenThread, PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_VM_READ, THREAD_QUERY_LIMITED_INFORMATION,
};

/// "Where the thread started", as its program says it.
const START_ADDRESS: i32 = 9;
const INET: u32 = 2;
const INET6: u32 = 23;

struct Loaded {
    base: usize,
    size: u64,
    path: String,
}

fn loaded(pid: u32) -> Option<Vec<Loaded>> {
    let process = tasks_win::open(pid, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ).ok()?;
    let mut list: Vec<HMODULE> = vec![std::ptr::null_mut(); 1024];
    let mut need = 0u32;
    let size = (list.len() * std::mem::size_of::<HMODULE>()) as u32;
    // SAFETY: room of `size` bytes.
    if unsafe { K32EnumProcessModulesEx(process.0, list.as_mut_ptr(), size, &mut need, 3) } == 0 {
        return None;
    }
    list.truncate((need as usize / std::mem::size_of::<HMODULE>()).min(1024));
    let mut buf = vec![0u16; 2048];
    Some(
        list.iter()
            .filter_map(|&m| {
                let mut info = MODULEINFO {
                    lpBaseOfDll: std::ptr::null_mut(),
                    SizeOfImage: 0,
                    EntryPoint: std::ptr::null_mut(),
                };
                let room = std::mem::size_of::<MODULEINFO>() as u32;
                // SAFETY: a module of this process and a structure of the size passed.
                unsafe { K32GetModuleInformation(process.0, m, &mut info, room) };
                // SAFETY: as above, a buffer with its length.
                let n = unsafe {
                    K32GetModuleFileNameExW(process.0, m, buf.as_mut_ptr(), buf.len() as u32)
                };
                (n > 0).then(|| Loaded {
                    base: m as usize,
                    size: u64::from(info.SizeOfImage),
                    path: String::from_utf16_lossy(&buf[..n as usize]),
                })
            })
            .collect(),
    )
}

fn file_name(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

fn start_address(tid: u32) -> Option<usize> {
    // SAFETY: plain values.
    let h = unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, tid) };
    if h.is_null() {
        return None;
    }
    let h = Handle(h);
    let mut at = 0usize;
    // SAFETY: an open handle and a place of the size passed.
    let r = unsafe {
        NtQueryInformationThread(
            h.0,
            START_ADDRESS,
            (&raw mut at).cast(),
            std::mem::size_of::<usize>() as u32,
            std::ptr::null_mut(),
        )
    };
    (r == 0 && at != 0).then_some(at)
}

fn threads(pid: u32, one: &tasks_win::One) -> Vec<Thread> {
    let modules = loaded(pid).unwrap_or_default();
    one.threads
        .iter()
        .map(|t| {
            let at = start_address(t.tid).unwrap_or(t.start);
            let name = modules
                .iter()
                .find(|m| at >= m.base && ((at - m.base) as u64) < m.size)
                .map_or_else(
                    || format!("0x{at:x}"),
                    |m| format!("{}+0x{:x}", file_name(&m.path), at - m.base),
                );
            Thread {
                tid: t.tid,
                time_ms: t.time / 10_000,
                state: t.state,
                name,
            }
        })
        .collect()
}

fn memory(pid: u32, one: &tasks_win::One) -> Vec<(&'static str, u64)> {
    let mut out = Vec::new();
    if let Ok(h) = tasks_win::open(pid, PROCESS_QUERY_LIMITED_INFORMATION) {
        // SAFETY: a zeroed plain structure and its size.
        let mut c: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        // SAFETY: the larger structure begins with the smaller one, and its size is passed.
        let ok = unsafe {
            K32GetProcessMemoryInfo(h.0, (&raw mut c).cast::<PROCESS_MEMORY_COUNTERS>(), size)
        };
        if ok != 0 {
            let working = c.WorkingSetSize as u64;
            out.push(("resident", working));
            out.push(("private", one.private));
            out.push(("shared", working.saturating_sub(one.private)));
            out.push(("committed", c.PrivateUsage as u64));
            out.push(("virtual", one.virtual_size));
            out.push(("peak", c.PeakWorkingSetSize as u64));
            return out;
        }
    }
    out.push(("private", one.private));
    out.push(("virtual", one.virtual_size));
    out
}

fn token_data(token: &Handle, class: TOKEN_INFORMATION_CLASS) -> Option<Vec<u64>> {
    let mut got = 0u32;
    // SAFETY: asking only how much room is needed.
    unsafe { GetTokenInformation(token.0, class, std::ptr::null_mut(), 0, &mut got) };
    if got == 0 || got > 1 << 20 {
        return None;
    }
    let mut buf = vec![0u64; got as usize / 8 + 1];
    // SAFETY: a buffer of at least `got` bytes.
    let ok = unsafe {
        GetTokenInformation(
            token.0,
            class,
            buf.as_mut_ptr().cast::<c_void>(),
            got,
            &mut got,
        )
    };
    (ok != 0).then_some(buf)
}

fn sid_name(sid: PSID) -> Option<String> {
    let (mut name, mut domain) = ([0u16; 256], [0u16; 256]);
    let (mut n, mut d, mut kind) = (256u32, 256u32, 0);
    // SAFETY: a SID of the token data and two buffers with their lengths.
    let ok = unsafe {
        LookupAccountSidW(
            std::ptr::null(),
            sid,
            name.as_mut_ptr(),
            &mut n,
            domain.as_mut_ptr(),
            &mut d,
            &mut kind,
        )
    };
    if ok == 0 || n == 0 {
        return None;
    }
    let name = String::from_utf16_lossy(&name[..n as usize]);
    let domain = String::from_utf16_lossy(&domain[..d as usize]);
    Some(if domain.is_empty() {
        name
    } else {
        format!("{domain}\\{name}")
    })
}

fn integrity(token: &Handle) -> Option<&'static str> {
    let data = token_data(token, TokenIntegrityLevel)?;
    // SAFETY: the data starts with a SID_AND_ATTRIBUTES whose SID points into it.
    let sid = unsafe { (*data.as_ptr().cast::<SID_AND_ATTRIBUTES>()).Sid };
    // SAFETY: a valid SID of the data; its last part is the level.
    let level = unsafe {
        let count = *GetSidSubAuthorityCount(sid);
        *GetSidSubAuthority(sid, u32::from(count.saturating_sub(1)))
    };
    Some(match level {
        0..0x1000 => "untrusted",
        0x1000..0x2000 => "low",
        0x2000..0x3000 => "medium",
        0x3000..0x4000 => "high",
        _ => "system",
    })
}

fn permissions(pid: u32) -> Option<Vec<Field>> {
    let process = tasks_win::open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: an open handle and a place for the token.
    if unsafe { OpenProcessToken(process.0, TOKEN_QUERY, &mut token) } == 0 {
        return None;
    }
    let token = Handle(token);
    let mut out = Vec::new();
    let mut add = |code: String, value: String| out.push(Field { code, value });
    if let Some(user) = tasks_win::account(&process) {
        add("user".into(), user);
    }
    if let Some(level) = integrity(&token) {
        add("integrity".into(), level.into());
    }
    if let Some(data) = token_data(&token, TokenElevation) {
        add("elevated".into(), u8::from(data[0] as u32 != 0).to_string());
    }
    if let Some(data) = token_data(&token, TokenGroups) {
        // the count, padded, and then the entries
        let count = data[0] as u32 as usize;
        // SAFETY: that many entries follow, inside the buffer of the system.
        let list = unsafe {
            std::slice::from_raw_parts(data.as_ptr().add(1).cast::<SID_AND_ATTRIBUTES>(), count)
        };
        let names: Vec<String> = list.iter().filter_map(|g| sid_name(g.Sid)).collect();
        add("groups".into(), names.join(", "));
    }
    if let Some(data) = token_data(&token, TokenPrivileges) {
        let words = data.as_ptr().cast::<u32>();
        // SAFETY: the count and then that many entries of three words each.
        let count = unsafe { *words } as usize;
        for i in 0..count.min(64) {
            // SAFETY: inside the data of the system.
            let (luid, attributes) = unsafe {
                let at = words.add(1 + i * 3);
                (
                    LUID {
                        LowPart: *at,
                        HighPart: *at.add(1) as i32,
                    },
                    *at.add(2),
                )
            };
            let mut name = [0u16; 128];
            let mut len = 128u32;
            // SAFETY: a buffer with its length.
            let ok = unsafe {
                LookupPrivilegeNameW(std::ptr::null(), &luid, name.as_mut_ptr(), &mut len)
            };
            if ok != 0 {
                let name = String::from_utf16_lossy(&name[..len as usize]);
                // "enabled" is the second bit
                add(
                    format!("privilege:{name}"),
                    u8::from(attributes & 2 != 0).to_string(),
                );
            }
        }
    }
    Some(out)
}

pub fn details(pid: u32, start: &str, what: Section) -> Details {
    let mut out = Details::default();
    let Some(one) = tasks_win::one(pid).filter(|o| o.start.to_string() == start) else {
        out.gone = true;
        return out;
    };
    let read = || tasks_win::open(pid, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ).ok();
    match what {
        Section::General => {
            out.cwd = read().and_then(|p| holders_win::working_folder(&p));
        }
        Section::Threads => out.threads = threads(pid, &one),
        Section::Modules => match loaded(pid) {
            Some(list) => {
                out.modules = list
                    .into_iter()
                    .map(|m| Module {
                        name: file_name(&m.path).to_string(),
                        size: m.size,
                        path: m.path,
                    })
                    .collect();
                out.modules.sort_by_key(|m| m.name.to_lowercase());
            }
            None => out.denied = true,
        },
        Section::Files => match holders_win::open_files(pid) {
            Some(list) => {
                out.files = list
                    .into_iter()
                    .map(|path| OpenFile {
                        fd: String::new(),
                        kind: if std::path::Path::new(&path).is_dir() {
                            "folder"
                        } else {
                            "file"
                        },
                        path,
                    })
                    .collect();
                out.files.sort_by_key(|f| f.path.to_lowercase());
            }
            None => out.denied = true,
        },
        Section::Memory => out.memory = memory(pid, &one),
        Section::Environment => match read().and_then(|p| holders_win::environment(&p)) {
            Some(list) => {
                // names that start with "=" are the current folders of the drives
                out.env = list
                    .iter()
                    .filter_map(|v| v.split_once('='))
                    .filter(|(k, _)| !k.is_empty())
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect();
                out.env.sort_by_key(|(k, _)| k.to_lowercase());
            }
            None => out.denied = true,
        },
        Section::Permissions => match permissions(pid) {
            Some(list) => out.perm = list,
            None => out.denied = true,
        },
    }
    out
}

// ------------------------------------------------------------------ connections

/// A table of the system: its count and its rows of `width` words.
fn table(tcp: bool, family: u32, width: usize, mut each: impl FnMut(&[u32])) {
    let mut size = 0u32;
    let mut buf: Vec<u32> = Vec::new();
    for _ in 0..5 {
        let at = if buf.is_empty() {
            std::ptr::null_mut()
        } else {
            buf.as_mut_ptr().cast::<c_void>()
        };
        // SAFETY: a buffer of `size` bytes (none on the first call, which tells the size).
        let r = unsafe {
            if tcp {
                GetExtendedTcpTable(at, &mut size, 0, family, TCP_TABLE_OWNER_PID_ALL, 0)
            } else {
                GetExtendedUdpTable(at, &mut size, 0, family, UDP_TABLE_OWNER_PID, 0)
            }
        };
        if r == 0 && !buf.is_empty() {
            let count = buf[0] as usize;
            for row in buf[1..].chunks_exact(width).take(count) {
                each(row);
            }
            return;
        }
        // connections may appear meanwhile: some room to spare
        size += 4096;
        buf = vec![0; size as usize / 4 + 1];
        size = (buf.len() * 4) as u32;
    }
}

fn v4(word: u32) -> String {
    std::net::Ipv4Addr::from(word.to_le_bytes()).to_string()
}

fn v6(words: &[u32]) -> String {
    let mut bytes = [0u8; 16];
    for (i, w) in words.iter().enumerate() {
        bytes[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
    }
    let a = std::net::Ipv6Addr::from(bytes);
    a.to_ipv4_mapped()
        .map_or_else(|| a.to_string(), |a| a.to_string())
}

/// The port is kept with its bytes in the order of the network.
fn port(word: u32) -> u16 {
    u16::from_be(word as u16)
}

fn state(n: u32) -> &'static str {
    const STATES: [&str; 11] = [
        "CLOSE",
        "LISTEN",
        "SYN_SENT",
        "SYN_RECV",
        "ESTABLISHED",
        "FIN_WAIT1",
        "FIN_WAIT2",
        "CLOSE_WAIT",
        "CLOSING",
        "LAST_ACK",
        "TIME_WAIT",
    ];
    (n as usize)
        .checked_sub(1)
        .and_then(|i| STATES.get(i))
        .copied()
        .unwrap_or("")
}

pub fn connections() -> Connections {
    let mut list = Vec::new();
    let mut add = |proto, ip: String, p: u16, remote: Option<(String, u16)>, st, pid: u32| {
        list.push(Conn {
            proto,
            local: procinfo::endpoint(&ip, p),
            port: p,
            remote: remote
                .filter(|(_, p)| *p != 0)
                .map_or_else(String::new, |(ip, p)| procinfo::endpoint(&ip, p)),
            state: st,
            pid: (pid != 0).then_some(pid),
        });
    };
    table(true, INET, 6, |r| {
        let remote = Some((v4(r[3]), port(r[4])));
        add("TCP", v4(r[1]), port(r[2]), remote, state(r[0]), r[5]);
    });
    table(true, INET6, 14, |r| {
        let remote = Some((v6(&r[6..10]), port(r[11])));
        add("TCP", v6(&r[0..4]), port(r[5]), remote, state(r[12]), r[13]);
    });
    table(false, INET, 3, |r| {
        add("UDP", v4(r[0]), port(r[1]), None, "", r[2]);
    });
    table(false, INET6, 7, |r| {
        add("UDP", v6(&r[0..4]), port(r[5]), None, "", r[6]);
    });
    Connections {
        list,
        incomplete: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks_win::WinTasks;

    fn own_start() -> String {
        let me = std::process::id();
        WinTasks::default()
            .sample(true)
            .procs
            .iter()
            .find(|p| p.pid == me)
            .unwrap()
            .start
            .clone()
    }

    /// Our own process: every section has what is known to be there.
    #[test]
    fn the_sections_of_our_own_process() {
        let (me, start) = (std::process::id(), own_start());
        let of = |what| details(me, &start, what);
        std::env::set_var("D256_PROCINFO_TEST", "a=b c");
        let gen = of(Section::General);
        let cwd = std::env::current_dir().unwrap();
        assert_eq!(
            gen.cwd.unwrap().trim_end_matches('\\').to_lowercase(),
            crate::tasks_win::long_path(&cwd.to_string_lossy()).to_lowercase()
        );
        assert!(of(Section::Threads)
            .threads
            .iter()
            .any(|t| t.name.contains("+0x")));
        assert!(of(Section::Modules)
            .modules
            .iter()
            .any(|m| m.name.eq_ignore_ascii_case("ntdll.dll") && m.size > 0));
        let held = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
        assert!(of(Section::Files)
            .files
            .iter()
            .any(|f| f.path.ends_with(".exe")));
        drop(held);
        assert!(of(Section::Memory)
            .memory
            .iter()
            .any(|(c, v)| *c == "resident" && *v > 0));
        // the block of the start: a variable set later is not in it
        let env = of(Section::Environment).env;
        assert!(env
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("SystemRoot")));
        let perm = of(Section::Permissions).perm;
        assert!(perm.iter().any(|f| f.code == "integrity"));
        assert!(perm.iter().any(|f| f.code.starts_with("privilege:")));
        assert!(details(me, "1", Section::Memory).gone);
    }

    #[test]
    fn a_listening_port_and_a_connection_are_found() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap().port();
        let client = std::net::TcpStream::connect(("127.0.0.1", at)).unwrap();
        let udp = std::net::UdpSocket::bind("[::1]:0").unwrap();
        let u = udp.local_addr().unwrap().port();
        let me = Some(std::process::id());
        let all = connections().list;
        assert!(all
            .iter()
            .any(|c| c.port == at && c.state == "LISTEN" && c.pid == me && c.remote.is_empty()));
        assert!(all
            .iter()
            .any(|c| c.state == "ESTABLISHED" && c.remote == format!("127.0.0.1:{at}")));
        assert!(all
            .iter()
            .any(|c| c.proto == "UDP" && c.local == format!("[::1]:{u}") && c.pid == me));
        drop(client);
    }
}
