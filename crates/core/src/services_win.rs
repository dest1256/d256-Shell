//! Services and startup entries on Windows (see [`crate::services`]): the service manager and the registry, as Task
//! Manager uses them. An entry that starts with Windows is switched off the way Task Manager does it, by a mark under
//! `StartupApproved`: the entry itself stays as it is, and both show the same.
use crate::services::{
    command_program, expand_vars, family_name, package_publisher, startup_tasks, Done, Op, Service,
    Services, Startup,
};
use crate::tasks_win::{version_text, wide};
use std::collections::HashMap;
use std::sync::Mutex;
use windows_sys::Win32::Foundation::{GetLastError, ERROR_ACCESS_DENIED, ERROR_MORE_DATA};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegEnumValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_READ, KEY_SET_VALUE,
    KEY_WOW64_32KEY, KEY_WOW64_64KEY, REG_BINARY, REG_EXPAND_SZ, REG_SZ,
};
use windows_sys::Win32::System::Registry::{RegEnumKeyExW, REG_DWORD};
use windows_sys::Win32::System::Services::{
    ChangeServiceConfigW, CloseServiceHandle, ControlService, EnumServicesStatusExW,
    OpenSCManagerW, OpenServiceW, QueryServiceConfigW, QueryServiceStatus, StartServiceW,
    ENUM_SERVICE_STATUS_PROCESSW, QUERY_SERVICE_CONFIGW, SC_ENUM_PROCESS_INFO, SC_HANDLE,
    SC_MANAGER_CONNECT, SC_MANAGER_ENUMERATE_SERVICE, SERVICE_AUTO_START, SERVICE_CHANGE_CONFIG,
    SERVICE_CONTROL_STOP, SERVICE_DEMAND_START, SERVICE_DISABLED, SERVICE_NO_CHANGE,
    SERVICE_QUERY_CONFIG, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START, SERVICE_STATE_ALL,
    SERVICE_STATUS, SERVICE_STOP, SERVICE_STOPPED, SERVICE_WIN32,
};
use windows_sys::Win32::UI::Shell::SHLoadIndirectString;

/// Without these the computer is lost to the user who is away from it, or does not work.
const CRITICAL: [&str; 19] = [
    "sshd",
    "Dhcp",
    "Dnscache",
    "NlaSvc",
    "netprofm",
    "nsi",
    "mpssvc",
    "BFE",
    "RpcSs",
    "RpcEptMapper",
    "DcomLaunch",
    "LSM",
    "SamSs",
    "Winmgmt",
    "EventLog",
    "PlugPlay",
    "Power",
    "ProfSvc",
    "TermService",
];

fn critical(name: &str) -> bool {
    CRITICAL.iter().any(|c| c.eq_ignore_ascii_case(name))
}

struct Sc(SC_HANDLE);

impl Drop for Sc {
    fn drop(&mut self) {
        // SAFETY: a handle this value owns.
        unsafe { CloseServiceHandle(self.0) };
    }
}

fn last() -> u32 {
    // SAFETY: no arguments.
    unsafe { GetLastError() }
}

fn manager(access: u32) -> Result<Sc, u32> {
    // SAFETY: the local computer and its active database.
    let h = unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), access) };
    if h.is_null() {
        return Err(last());
    }
    Ok(Sc(h))
}

fn open(manager: &Sc, name: &str, access: u32) -> Result<Sc, u32> {
    let name = wide(name);
    // SAFETY: an open manager and a terminated name.
    let h = unsafe { OpenServiceW(manager.0, name.as_ptr(), access) };
    if h.is_null() {
        return Err(last());
    }
    Ok(Sc(h))
}

/// A terminated string inside a buffer of the system.
fn text(at: *const u16) -> String {
    if at.is_null() {
        return String::new();
    }
    // SAFETY: a string that ends with zero.
    unsafe {
        let mut n = 0;
        while *at.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(at, n))
    }
}

fn start_type(manager: &Sc, name: &str) -> &'static str {
    let Ok(service) = open(manager, name, SERVICE_QUERY_CONFIG) else {
        return "";
    };
    let mut buf = vec![0u64; 1024];
    let mut need = 0u32;
    // SAFETY: a buffer and its size in bytes.
    let ok = unsafe {
        QueryServiceConfigW(
            service.0,
            buf.as_mut_ptr().cast(),
            (buf.len() * 8) as u32,
            &mut need,
        )
    };
    if ok == 0 {
        return "";
    }
    // SAFETY: on success the buffer starts with the configuration.
    match unsafe { (*buf.as_ptr().cast::<QUERY_SERVICE_CONFIGW>()).dwStartType } {
        SERVICE_AUTO_START => "auto",
        SERVICE_DEMAND_START => "manual",
        SERVICE_DISABLED => "disabled",
        _ => "",
    }
}

fn services() -> Vec<Service> {
    let Ok(manager) = manager(SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut resume = 0u32;
    let mut buf = vec![0u64; 32 * 1024];
    loop {
        let (mut need, mut count) = (0u32, 0u32);
        // SAFETY: a buffer with its size and places for the numbers.
        let ok = unsafe {
            EnumServicesStatusExW(
                manager.0,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                buf.as_mut_ptr().cast(),
                (buf.len() * 8) as u32,
                &mut need,
                &mut count,
                &mut resume,
                std::ptr::null(),
            )
        };
        let more = ok == 0 && last() == ERROR_MORE_DATA;
        if ok == 0 && !more {
            break;
        }
        // SAFETY: that many entries at the start of the buffer.
        let list = unsafe {
            std::slice::from_raw_parts(
                buf.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(),
                count as usize,
            )
        };
        for e in list {
            let name = text(e.lpServiceName);
            let status = e.ServiceStatusProcess;
            out.push(Service {
                desc: text(e.lpDisplayName),
                state: match status.dwCurrentState {
                    SERVICE_STOPPED => "stopped",
                    _ => "running",
                },
                pid: (status.dwProcessId != 0).then_some(status.dwProcessId),
                startup: start_type(&manager, &name),
                critical: critical(&name),
                name,
            });
        }
        if !more {
            break;
        }
    }
    out.sort_by_key(|s| s.name.to_lowercase());
    out
}

fn failed(error: u32) -> Done {
    let code = if error == ERROR_ACCESS_DENIED {
        "denied"
    } else {
        "failed"
    };
    Done::new(
        code,
        std::io::Error::from_raw_os_error(error as i32).to_string(),
    )
}

/// Wait up to twenty seconds for the state.
fn reached(service: &Sc, state: u32) -> bool {
    for _ in 0..200 {
        // SAFETY: a zeroed plain structure.
        let mut now: SERVICE_STATUS = unsafe { std::mem::zeroed() };
        // SAFETY: an open service and a place for its state.
        if unsafe { QueryServiceStatus(service.0, &mut now) } == 0 {
            return false;
        }
        if now.dwCurrentState == state {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    false
}

fn start(service: &Sc) -> Result<(), u32> {
    // SAFETY: an open service, no arguments for it.
    if unsafe { StartServiceW(service.0, 0, std::ptr::null()) } == 0 {
        return Err(last());
    }
    reached(service, SERVICE_RUNNING).then_some(()).ok_or(1053) // ERROR_SERVICE_REQUEST_TIMEOUT
}

fn stop(service: &Sc) -> Result<(), u32> {
    // SAFETY: a zeroed plain structure.
    let mut now: SERVICE_STATUS = unsafe { std::mem::zeroed() };
    // SAFETY: an open service and a place for its state.
    if unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut now) } == 0 {
        return Err(last());
    }
    reached(service, SERVICE_STOPPED).then_some(()).ok_or(1053)
}

pub fn act(op: Op, name: &str) -> Done {
    let access = match op {
        Op::Start => SERVICE_START | SERVICE_QUERY_STATUS,
        Op::Stop => SERVICE_STOP | SERVICE_QUERY_STATUS,
        Op::Restart => SERVICE_START | SERVICE_STOP | SERVICE_QUERY_STATUS,
        Op::Auto | Op::Manual | Op::Disabled => SERVICE_CHANGE_CONFIG,
    };
    let service = match manager(SC_MANAGER_CONNECT).and_then(|m| open(&m, name, access)) {
        Ok(s) => s,
        Err(e) => return failed(e),
    };
    let kind = |kind| {
        let none = std::ptr::null();
        // SAFETY: only the start type is changed; everything else is left as it is.
        let ok = unsafe {
            ChangeServiceConfigW(
                service.0,
                SERVICE_NO_CHANGE,
                kind,
                SERVICE_NO_CHANGE,
                none,
                none,
                std::ptr::null_mut(),
                none,
                none,
                none,
                none,
            )
        };
        (ok != 0).then_some(()).ok_or_else(last)
    };
    let done = match op {
        Op::Start => start(&service),
        Op::Stop => stop(&service),
        Op::Restart => stop(&service).and_then(|()| start(&service)),
        Op::Auto => kind(SERVICE_AUTO_START),
        Op::Manual => kind(SERVICE_DEMAND_START),
        Op::Disabled => kind(SERVICE_DISABLED),
    };
    match done {
        Ok(()) => Done::new("ok", ""),
        Err(e) => failed(e),
    }
}

// ------------------------------------------------------------------ what starts with Windows

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: a key this value opened.
        unsafe { RegCloseKey(self.0) };
    }
}

fn key(root: HKEY, path: &str, access: u32) -> Result<Key, u32> {
    let path = wide(path);
    let mut out: HKEY = std::ptr::null_mut();
    // SAFETY: a predefined root, a terminated path and a place for the key.
    match unsafe { RegOpenKeyExW(root, path.as_ptr(), 0, access, &mut out) } {
        0 => Ok(Key(out)),
        e => Err(e),
    }
}

/// Names and data of the string values of a key.
fn strings(key: &Key) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for i in 0..1000 {
        let mut name = vec![0u16; 16384];
        let mut len = name.len() as u32;
        let mut data = vec![0u16; 8192];
        let mut size = (data.len() * 2) as u32;
        let mut kind = 0;
        // SAFETY: two buffers with their sizes.
        let r = unsafe {
            RegEnumValueW(
                key.0,
                i,
                name.as_mut_ptr(),
                &mut len,
                std::ptr::null(),
                &mut kind,
                data.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if r == ERROR_MORE_DATA {
            continue;
        }
        if r != 0 {
            break;
        }
        if kind != REG_SZ && kind != REG_EXPAND_SZ {
            continue;
        }
        let data = String::from_utf16_lossy(&data[..size as usize / 2]);
        out.push((
            String::from_utf16_lossy(&name[..len as usize]),
            data.trim_end_matches('\0').to_string(),
        ));
    }
    out
}

const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const APPROVED: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\";

/// One place entries are written in.
struct Place {
    /// "u" of this user, "m" of all.
    whose: &'static str,
    /// "run", "run32", "folder".
    kind: &'static str,
    source: &'static str,
}

const PLACES: [Place; 5] = [
    Place {
        whose: "u",
        kind: "run",
        source: "user",
    },
    Place {
        whose: "m",
        kind: "run",
        source: "machine",
    },
    Place {
        whose: "m",
        kind: "run32",
        source: "machine",
    },
    Place {
        whose: "u",
        kind: "folder",
        source: "folder",
    },
    Place {
        whose: "m",
        kind: "folder",
        source: "commonFolder",
    },
];

impl Place {
    fn root(&self) -> HKEY {
        if self.whose == "u" {
            HKEY_CURRENT_USER
        } else {
            HKEY_LOCAL_MACHINE
        }
    }

    fn approved(&self) -> String {
        let name = match self.kind {
            "run" => "Run",
            "run32" => "Run32",
            _ => "StartupFolder",
        };
        format!("{APPROVED}{name}")
    }

    /// Names and commands of the entries.
    fn entries(&self) -> Vec<(String, String)> {
        if self.kind == "folder" {
            let base = std::env::var(if self.whose == "u" {
                "APPDATA"
            } else {
                "ProgramData"
            });
            let Ok(base) = base else { return Vec::new() };
            let dir = format!("{base}\\Microsoft\\Windows\\Start Menu\\Programs\\Startup");
            return std::fs::read_dir(dir)
                .map(|list| {
                    list.flatten()
                        .map(|e| {
                            (
                                e.file_name().to_string_lossy().into_owned(),
                                e.path().to_string_lossy().into_owned(),
                            )
                        })
                        .filter(|(n, _)| !n.eq_ignore_ascii_case("desktop.ini"))
                        .collect()
                })
                .unwrap_or_default();
        }
        let view = if self.kind == "run32" {
            KEY_WOW64_32KEY
        } else {
            KEY_WOW64_64KEY
        };
        key(self.root(), RUN, KEY_QUERY_VALUE | view)
            .map(|k| strings(&k))
            .unwrap_or_default()
    }

    /// No mark, or a mark whose first byte is even: on. So Task Manager reads it.
    fn enabled(&self, name: &str) -> bool {
        let Ok(k) = key(
            self.root(),
            &self.approved(),
            KEY_QUERY_VALUE | KEY_WOW64_64KEY,
        ) else {
            return true;
        };
        let name = wide(name);
        let mut data = [0u8; 64];
        let mut size = data.len() as u32;
        // SAFETY: a buffer with its size.
        let r = unsafe {
            RegQueryValueExW(
                k.0,
                name.as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
                data.as_mut_ptr(),
                &mut size,
            )
        };
        r != 0 || size == 0 || data[0] & 1 == 0
    }

    fn mark(&self, name: &str, on: bool) -> Result<(), u32> {
        let path = wide(&self.approved());
        let mut out: HKEY = std::ptr::null_mut();
        // SAFETY: a predefined root and a terminated path; the key is made if it is not there yet.
        let r = unsafe {
            RegCreateKeyExW(
                self.root(),
                path.as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_SET_VALUE | KEY_WOW64_64KEY,
                std::ptr::null(),
                &mut out,
                std::ptr::null_mut(),
            )
        };
        if r != 0 {
            return Err(r);
        }
        let k = Key(out);
        // twelve bytes: 02 and nothing for on; 03 and the time it was switched off
        let mut data = [0u8; 12];
        data[0] = 2;
        if !on {
            data[0] = 3;
            let since = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
            // 100 ns since 1601
            let time = (since.as_nanos() / 100) as u64 + 116_444_736_000_000_000;
            data[4..].copy_from_slice(&time.to_le_bytes());
        }
        let name = wide(name);
        // SAFETY: a terminated name and the data with its size.
        match unsafe { RegSetValueExW(k.0, name.as_ptr(), 0, REG_BINARY, data.as_ptr(), 12) } {
            0 => Ok(()),
            e => Err(e),
        }
    }
}

/// The company the program of a command line names itself; empty when it names none.
fn publisher_of(command: &str) -> String {
    let command = expand_vars(command, |name| std::env::var(name).ok());
    command_program(&command)
        .and_then(|program| version_text(program, "CompanyName"))
        .unwrap_or_default()
}

// ------------------------------------------------------------------ startup tasks of Store apps

#[rustfmt::skip]
const APPMODEL: &str = "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel";
const STORE: &str = "store";

fn subkeys(key: &Key) -> Vec<String> {
    let mut out = Vec::new();
    for index in 0.. {
        let mut name = [0u16; 256];
        let mut len = name.len() as u32;
        // SAFETY: a buffer and its length in characters.
        let r = unsafe {
            RegEnumKeyExW(
                key.0,
                index,
                name.as_mut_ptr(),
                &mut len,
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if r != 0 {
            break;
        }
        out.push(String::from_utf16_lossy(&name[..len as usize]));
    }
    out
}

/// "@{package?ms-resource://…}" is a reference the shell resolves.
fn resolved(name: &str) -> Option<String> {
    if !name.starts_with('@') {
        return Some(name.to_string());
    }
    let source = wide(name);
    let mut out = [0u16; 512];
    // SAFETY: a terminated source and a buffer with its length.
    let r = unsafe {
        SHLoadIndirectString(
            source.as_ptr(),
            out.as_mut_ptr(),
            out.len() as u32,
            std::ptr::null_mut(),
        )
    };
    let end = out.iter().position(|&c| c == 0).unwrap_or(0);
    (r == 0 && end > 0).then(|| String::from_utf16_lossy(&out[..end]))
}

#[derive(Clone)]
struct Package {
    family: String,
    name: String,
    publisher: String,
    tasks: Vec<String>,
}

/// What an installed package declares. Kept by the full name: a version of a package does not change.
fn package(full: &str) -> Option<Package> {
    static SEEN: Mutex<Option<HashMap<String, Option<Package>>>> = Mutex::new(None);
    let mut seen = SEEN.lock().expect("lock");
    seen.get_or_insert_with(HashMap::new)
        .entry(full.to_string())
        .or_insert_with(|| {
            let k = key(
                HKEY_CURRENT_USER,
                &format!("{APPMODEL}\\Repository\\Packages\\{full}"),
                KEY_QUERY_VALUE,
            )
            .ok()?;
            let values = strings(&k);
            let value = |name: &str| {
                values
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, v)| v.as_str())
            };
            let root = value("PackageRootFolder")?;
            let manifest = std::fs::read_to_string(format!("{root}\\AppxManifest.xml")).ok()?;
            let tasks = startup_tasks(&manifest);
            if tasks.is_empty() {
                return None;
            }
            let family = family_name(full)?;
            Some(Package {
                name: value("DisplayName")
                    .and_then(resolved)
                    .unwrap_or_else(|| family.split('_').next().unwrap_or_default().to_string()),
                publisher: package_publisher(&manifest),
                family,
                tasks,
            })
        })
        .clone()
}

fn state_path(family: &str, task: &str) -> String {
    format!("{APPMODEL}\\SystemAppData\\{family}\\{task}")
}

/// `State` of a startup task: 0 and 1 off, 2 on, 3 and 4 set by a policy. `None`: Windows has not noted the task.
fn store_state(family: &str, task: &str) -> Option<u32> {
    let k = key(
        HKEY_CURRENT_USER,
        &state_path(family, task),
        KEY_QUERY_VALUE,
    )
    .ok()?;
    let name = wide("State");
    let (mut kind, mut data, mut size) = (0, 0u32, 4u32);
    // SAFETY: a four-byte number with its size.
    let r = unsafe {
        RegQueryValueExW(
            k.0,
            name.as_ptr(),
            std::ptr::null(),
            &mut kind,
            (&mut data as *mut u32).cast(),
            &mut size,
        )
    };
    (r == 0 && kind == REG_DWORD).then_some(data)
}

fn store_startup() -> Vec<Startup> {
    let Ok(all) = key(
        HKEY_CURRENT_USER,
        &format!("{APPMODEL}\\Repository\\Packages"),
        KEY_READ,
    ) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for p in subkeys(&all).iter().filter_map(|full| package(full)) {
        for task in &p.tasks {
            let Some(state) = store_state(&p.family, task) else {
                continue;
            };
            out.push(Startup {
                id: format!("{STORE}:{}:{task}", p.family),
                name: p.name.clone(),
                source: STORE,
                command: format!("{}!{task}", p.family),
                enabled: state == 2 || state == 4,
                changeable: state <= 2,
                critical: false,
                publisher: p.publisher.clone(),
            });
        }
    }
    out
}

/// As Task Manager and the settings of Windows do it: the number of the state.
fn set_store(family: &str, task: &str, on: bool) -> Done {
    if !store_startup()
        .iter()
        .any(|s| s.changeable && s.id == format!("{STORE}:{family}:{task}"))
    {
        return Done::new("failed", "");
    }
    let k = match key(HKEY_CURRENT_USER, &state_path(family, task), KEY_SET_VALUE) {
        Ok(k) => k,
        Err(e) => return failed(e),
    };
    let name = wide("State");
    let data: u32 = if on { 2 } else { 1 };
    // SAFETY: a terminated name and four bytes.
    match unsafe {
        RegSetValueExW(
            k.0,
            name.as_ptr(),
            0,
            REG_DWORD,
            data.to_le_bytes().as_ptr(),
            4,
        )
    } {
        0 => Done::new("ok", ""),
        e => failed(e),
    }
}

fn startup() -> Vec<Startup> {
    let mut out = store_startup();
    for place in &PLACES {
        for (name, command) in place.entries() {
            out.push(Startup {
                id: format!("{}:{}:{name}", place.whose, place.kind),
                enabled: place.enabled(&name),
                source: place.source,
                // a shortcut of a Startup folder is not looked into
                publisher: publisher_of(&if place.kind == "folder" {
                    format!("\"{command}\"")
                } else {
                    command.clone()
                }),
                name,
                command,
                changeable: true,
                critical: false,
            });
        }
    }
    out.sort_by_key(|s| s.name.to_lowercase());
    out
}

/// Switch an entry of the list off or on. Only an entry that is there.
pub fn set_startup(id: &str, on: bool) -> Done {
    let mut words = id.splitn(3, ':');
    let (Some(whose), Some(kind), Some(name)) = (words.next(), words.next(), words.next()) else {
        return Done::new("failed", "");
    };
    if whose == STORE {
        return set_store(kind, name, on);
    }
    let Some(place) = PLACES.iter().find(|p| p.whose == whose && p.kind == kind) else {
        return Done::new("failed", "");
    };
    if !place.entries().iter().any(|(n, _)| n == name) {
        return Done::new("failed", "");
    }
    match place.mark(name, on) {
        Ok(()) => Done::new("ok", ""),
        Err(e) => failed(e),
    }
}

pub fn list() -> Services {
    Services {
        system: "windows",
        services: services(),
        startup: startup(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Registry::{RegDeleteKeyValueW, RegSetKeyValueW};

    #[test]
    fn the_services_of_this_computer_are_listed_and_refused_without_rights() {
        let all = list();
        let rpc = all.services.iter().find(|s| s.name == "RpcSs").unwrap();
        assert!(
            rpc.critical && rpc.state == "running" && rpc.pid.is_some() && rpc.startup == "auto"
        );
        assert!(all.services.len() > 50);
        assert_eq!(act(Op::Start, "d256-no-such-service").code, "failed");
    }

    #[test]
    fn a_program_of_windows_names_its_publisher() {
        assert_eq!(
            publisher_of(r"%SystemRoot%\System32\cmd.exe /c exit"),
            "Microsoft Corporation"
        );
        assert_eq!(publisher_of(r"C:\d256-no-such.exe"), "");
        // the Store apps of this computer, whatever there are: listed without a fall, each with a name
        assert!(store_startup().iter().all(|s| !s.name.is_empty()));
        assert_eq!(
            set_startup("store:No.Such_family:task", false).code,
            "failed"
        );
    }

    /// An entry of our own, under this user: listed, switched off and on as Task Manager does it, then removed.
    #[test]
    fn our_own_startup_entry_is_switched_off_and_on() {
        let name = format!("d256-test-{}", std::process::id());
        let (run, approved) = (wide(RUN), wide(&format!("{APPROVED}Run")));
        let value = wide(&name);
        let command = wide("cmd.exe /c exit");
        // SAFETY: a value of our own name under the current user.
        let r = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                run.as_ptr(),
                value.as_ptr(),
                REG_SZ,
                command.as_ptr().cast(),
                (command.len() * 2) as u32,
            )
        };
        assert_eq!(r, 0);
        let find = || list().startup.into_iter().find(|s| s.name == name);
        let first = find();
        let id = format!("u:run:{name}");
        let off = set_startup(&id, false);
        let then = find();
        let on = set_startup(&id, true);
        let last = find();
        // removed whatever happened: both the entry and its mark are ours
        // SAFETY: as above.
        unsafe {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, run.as_ptr(), value.as_ptr());
            RegDeleteKeyValueW(HKEY_CURRENT_USER, approved.as_ptr(), value.as_ptr());
        }
        let first = first.expect("listed");
        assert!(first.enabled && first.source == "user" && first.command == "cmd.exe /c exit");
        assert_eq!((off.code, on.code), ("ok", "ok"));
        assert!(!then.unwrap().enabled && last.unwrap().enabled);
        assert!(find().is_none());
        assert_eq!(set_startup(&id, false).code, "failed");
    }

    /// Makes a service of our own and removes it: needs administrator rights, so it is run by hand:
    /// `<tests>.exe a_service_of_our_own --ignored` in an administrator console.
    #[test]
    #[ignore = "needs administrator rights"]
    fn a_service_of_our_own_is_started_stopped_and_switched() {
        let name = format!("d256-test-{}", std::process::id());
        let sc = |args: &[&str]| {
            std::process::Command::new("sc.exe")
                .args(args)
                .status()
                .unwrap()
                .success()
        };
        // our own test program, waiting as a service would is not needed: the service of `sc` only has to exist
        let made = sc(&[
            "create",
            &name,
            "binPath=",
            "cmd.exe /c exit",
            "start=",
            "demand",
        ]);
        assert!(made, "run this from an administrator console");
        let find = || list().services.into_iter().find(|s| s.name == name);
        let first = find();
        let auto = act(Op::Auto, &name);
        let then = find();
        let off = act(Op::Disabled, &name);
        let last = find();
        // it is not a real service program: the system says so instead of starting it
        let started = act(Op::Start, &name);
        let removed = sc(&["delete", &name]);
        assert!(removed);
        assert_eq!(
            first.map(|s| (s.startup, s.state)),
            Some(("manual", "stopped"))
        );
        assert_eq!((auto.code, off.code), ("ok", "ok"));
        assert_eq!(then.unwrap().startup, "auto");
        assert_eq!(last.unwrap().startup, "disabled");
        assert_eq!(started.code, "failed");
    }
}
