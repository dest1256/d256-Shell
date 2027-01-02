//! "Who uses it" on Windows (see [`crate::holders`]). A file is asked of the Restart Manager. For a folder the open
//! handles of all processes, their working folders, programs and loaded modules are looked through. Nothing of another
//! process is changed: a handle is looked at through a duplicate of our own, which is closed again, and the working
//! folder is read from the memory the system keeps it in. What the rights of the user do not give is left out and said.
use crate::holders::{Found, Holder, How};
use crate::tasks_win::{self, Handle};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use windows_sys::Wdk::System::SystemInformation::NtQuerySystemInformation;
use windows_sys::Wdk::System::Threading::NtQueryInformationProcess;
use windows_sys::Win32::Foundation::{
    DuplicateHandle, DUPLICATE_SAME_ACCESS, ERROR_MORE_DATA, HANDLE, HMODULE,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetDriveTypeW, GetFileType, GetFinalPathNameByHandleW, FILE_TYPE_DISK,
};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::ProcessStatus::{K32EnumProcessModulesEx, K32GetModuleFileNameExW};
use windows_sys::Win32::System::RestartManager::{
    RmEndSession, RmGetList, RmRegisterResources, RmStartSession, RM_PROCESS_INFO,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, PROCESS_DUP_HANDLE, PROCESS_QUERY_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};

/// The whole search is given up after this long.
const LIMIT: Duration = Duration::from_secs(20);
/// One handle that takes longer than this is left behind: asking the system about some of them never returns.
const STUCK: Duration = Duration::from_millis(400);
const PATHS: usize = 6;
const DRIVE_REMOTE: u32 = 4;

/// What is asked about, compared without regard to case.
struct Aim {
    low: String,
    dir: bool,
}

struct Aims(Vec<Aim>);

/// A path as it is compared: long names, no `\\?\`, no trailing backslash, small letters.
fn plain(path: &str) -> String {
    shown(&path.replace('/', "\\"))
        .trim_end_matches('\\')
        .to_lowercase()
}

impl Aims {
    /// Is `path` one of the files, or inside one of the folders.
    fn holds(&self, path: &str) -> bool {
        // nothing asked about: everything (the open files of one process)
        if self.0.is_empty() {
            return true;
        }
        let p = plain(path);
        self.0.iter().any(|a| {
            p.strip_prefix(&a.low)
                .is_some_and(|rest| rest.is_empty() || (a.dir && rest.starts_with('\\')))
        })
    }
}

/// The path without the `\\?\` in front and with long names, for showing.
fn shown(path: &str) -> String {
    tasks_win::long_path(&match path.strip_prefix("\\\\?\\UNC\\") {
        Some(rest) => format!("\\\\{rest}"),
        None => path.strip_prefix("\\\\?\\").unwrap_or(path).to_string(),
    })
}

#[derive(Default)]
struct Hits(BTreeMap<u32, Vec<How>>);

impl Hits {
    fn add(&mut self, pid: u32, kind: &'static str, path: &str) {
        let path = shown(path);
        let path = path.trim_end_matches('\\').to_string();
        let list = self.0.entry(pid).or_default();
        // a program and a working folder are open handles too: the word that says more is kept
        let same = plain(&path);
        if let Some(h) = list.iter_mut().find(|h| plain(&h.path) == same) {
            if h.kind == "open" {
                h.kind = kind;
            }
            return;
        }
        list.push(How { kind, path });
    }
}

// ------------------------------------------------------------------ files: the Restart Manager

fn restart_manager(files: &[String], hits: &mut Hits) {
    if files.is_empty() {
        return;
    }
    // one file at a time: the answer then says which file a process holds
    for file in files {
        let wide = tasks_win::wide(&shown(file));
        let names = [wide.as_ptr()];
        let mut one = 0u32;
        let mut k = [0u16; 33];
        // SAFETY: as above.
        if unsafe { RmStartSession(&mut one, 0, k.as_mut_ptr()) } != 0 {
            continue;
        }
        // SAFETY: an open session, one name that outlives the call.
        let ok = unsafe {
            RmRegisterResources(
                one,
                1,
                names.as_ptr(),
                0,
                std::ptr::null(),
                0,
                std::ptr::null(),
            )
        } == 0;
        if ok {
            let mut list: Vec<RM_PROCESS_INFO> = Vec::new();
            for _ in 0..4 {
                let (mut needed, mut count, mut why) = (0u32, list.len() as u32, 0u32);
                // SAFETY: room for `count` entries and places for the numbers.
                let r =
                    unsafe { RmGetList(one, &mut needed, &mut count, list.as_mut_ptr(), &mut why) };
                if r == ERROR_MORE_DATA {
                    // SAFETY: a plain structure of numbers and character arrays.
                    list.resize_with(needed as usize + 4, || unsafe { std::mem::zeroed() });
                    continue;
                }
                if r == 0 {
                    for p in list.iter().take(count as usize) {
                        hits.add(p.Process.dwProcessId, "open", file);
                    }
                }
                break;
            }
        }
        // SAFETY: an open session.
        unsafe { RmEndSession(one) };
    }
}

// ------------------------------------------------------------------ folders: open handles

#[repr(C)]
#[derive(Clone, Copy)]
struct HandleEntry {
    object: usize,
    pid: usize,
    handle: usize,
    access: u32,
    trace: u16,
    kind: u16,
    attributes: u32,
    reserved: u32,
}

const EXTENDED_HANDLES: i32 = 64;
const LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;

fn handles() -> Vec<HandleEntry> {
    let mut buf: Vec<u64> = vec![0; 512 * 1024];
    for _ in 0..8 {
        let mut got = 0u32;
        // SAFETY: the buffer and its size in bytes.
        let r = unsafe {
            NtQuerySystemInformation(
                EXTENDED_HANDLES,
                buf.as_mut_ptr().cast(),
                (buf.len() * 8) as u32,
                &mut got,
            )
        };
        if r == LENGTH_MISMATCH {
            buf.resize((got as usize / 8).max(buf.len()) + 64 * 1024, 0);
            continue;
        }
        if r != 0 {
            return Vec::new();
        }
        // SAFETY: on success the buffer holds the count, a reserved word and that many entries.
        return unsafe {
            let count = *buf.as_ptr().cast::<usize>();
            let first = buf.as_ptr().cast::<usize>().add(2).cast::<HandleEntry>();
            std::slice::from_raw_parts(first, count).to_vec()
        };
    }
    Vec::new()
}

/// The path of the file behind a handle of another process, looked at through a duplicate of our own.
fn path_of(process: &Handle, handle: usize) -> Option<String> {
    let mut copy: HANDLE = std::ptr::null_mut();
    // SAFETY: an open process handle; the duplicate is ours and is closed below. The source is left as it is.
    let ok = unsafe {
        DuplicateHandle(
            process.0,
            handle as HANDLE,
            GetCurrentProcess(),
            &mut copy,
            0,
            0,
            DUPLICATE_SAME_ACCESS,
        )
    };
    if ok == 0 {
        return None;
    }
    let copy = Handle(copy);
    // SAFETY: an open handle of ours.
    if unsafe { GetFileType(copy.0) } != FILE_TYPE_DISK {
        return None;
    }
    let mut buf = vec![0u16; 4096];
    // SAFETY: a buffer and its length in characters.
    let n = unsafe { GetFinalPathNameByHandleW(copy.0, buf.as_mut_ptr(), buf.len() as u32, 0) };
    (n > 0 && (n as usize) < buf.len()).then(|| String::from_utf16_lossy(&buf[..n as usize]))
}

/// Look through the handles of files. A thread that the system does not answer is left behind and another one goes
/// on after that handle. False: the time was over before the end of the list.
fn scan(
    aims: &Arc<Aims>,
    only: Option<u32>,
    hits: &mut Hits,
    cancel: &AtomicBool,
    until: Instant,
    denied: &mut HashSet<u32>,
) -> bool {
    // which number the type "file" has here: that of a file we open ourselves
    let Ok(own) = std::env::current_exe().and_then(std::fs::File::open) else {
        return false;
    };
    let list = handles();
    let me = std::process::id() as usize;
    let mine = std::os::windows::io::AsRawHandle::as_raw_handle(&own) as usize;
    let Some(file) = list
        .iter()
        .find(|h| h.pid == me && h.handle == mine)
        .map(|h| h.kind)
    else {
        return false;
    };
    drop(own);
    let list: Arc<Vec<HandleEntry>> = Arc::new(
        list.into_iter()
            .filter(|h| h.kind == file && h.pid > 4 && only.is_none_or(|p| h.pid == p as usize))
            .collect(),
    );
    let mut from = 0;
    while from < list.len() {
        let (tx, rx) = mpsc::channel::<(u32, Option<String>)>();
        let at = Arc::new(AtomicUsize::new(from));
        let left = Arc::new(AtomicBool::new(false));
        let worker = {
            let (list, aims, at, left) = (list.clone(), aims.clone(), at.clone(), left.clone());
            std::thread::spawn(move || {
                let mut open: HashMap<u32, Option<Handle>> = HashMap::new();
                for (i, h) in list.iter().enumerate().skip(from) {
                    if left.load(Ordering::Relaxed) {
                        return;
                    }
                    at.store(i, Ordering::Relaxed);
                    let pid = h.pid as u32;
                    let process = open.entry(pid).or_insert_with(|| {
                        let p = tasks_win::open(pid, PROCESS_DUP_HANDLE).ok();
                        if p.is_none() {
                            let _ = tx.send((pid, None));
                        }
                        p
                    });
                    if let Some(path) = process.as_ref().and_then(|p| path_of(p, h.handle)) {
                        if aims.holds(&path) {
                            let _ = tx.send((pid, Some(path)));
                        }
                    }
                }
                at.store(list.len(), Ordering::Relaxed);
            })
        };
        let (mut last, mut since) = (from, Instant::now());
        loop {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok((pid, Some(path))) => hits.add(pid, "open", &path),
                Ok((pid, None)) => {
                    denied.insert(pid);
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    let _ = worker.join();
                    return true;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if cancel.load(Ordering::Relaxed) || Instant::now() > until {
                left.store(true, Ordering::Relaxed);
                return false;
            }
            let now = at.load(Ordering::Relaxed);
            if now != last {
                (last, since) = (now, Instant::now());
            } else if since.elapsed() > STUCK {
                left.store(true, Ordering::Relaxed);
                from = now + 1;
                break;
            }
        }
    }
    true
}

// ------------------------------------------------------------------ working folders, programs, modules

#[repr(C)]
struct Basic {
    status: isize,
    peb: usize,
    rest: [usize; 4],
}

const BASIC_INFORMATION: i32 = 0;
const WOW64_INFORMATION: i32 = 26;

fn query<T>(process: &Handle, class: i32, out: &mut T) -> bool {
    let mut got = 0u32;
    // SAFETY: a place of the size that is passed.
    unsafe {
        NtQueryInformationProcess(
            process.0,
            class,
            std::ptr::from_mut(out).cast(),
            std::mem::size_of::<T>() as u32,
            &mut got,
        ) == 0
    }
}

fn read<T: Copy + Default>(process: &Handle, at: usize) -> Option<T> {
    let mut out = T::default();
    let mut got = 0usize;
    // SAFETY: reading only; the place has the size that is passed.
    let ok = unsafe {
        ReadProcessMemory(
            process.0,
            at as *const c_void,
            std::ptr::from_mut(&mut out).cast(),
            std::mem::size_of::<T>(),
            &mut got,
        )
    };
    (ok != 0 && got == std::mem::size_of::<T>()).then_some(out)
}

/// A `UNICODE_STRING` of another process: its length in bytes and where its letters are.
fn text_at(process: &Handle, len: u16, at: usize) -> Option<String> {
    let mut buf = vec![0u16; usize::from(len) / 2];
    let mut got = 0usize;
    if buf.is_empty() || at == 0 {
        return None;
    }
    // SAFETY: reading only; `buf` has the size that is passed.
    let ok = unsafe {
        ReadProcessMemory(
            process.0,
            at as *const c_void,
            buf.as_mut_ptr().cast(),
            buf.len() * 2,
            &mut got,
        )
    };
    (ok != 0).then(|| String::from_utf16_lossy(&buf))
}

/// The working folder, from the parameters the system keeps in the process.
pub(crate) fn working_folder(process: &Handle) -> Option<String> {
    given_folder(process).map(|d| tasks_win::long_path(&d))
}

fn given_folder(process: &Handle) -> Option<String> {
    // a 32-bit process on a 64-bit system keeps its own copy, and that is the current one
    let mut wow = 0usize;
    if cfg!(target_pointer_width = "64") && query(process, WOW64_INFORMATION, &mut wow) && wow != 0
    {
        let parameters = read::<u32>(process, wow + 0x10)? as usize;
        let len = read::<u16>(process, parameters + 0x24)?;
        let at = read::<u32>(process, parameters + 0x28)? as usize;
        return text_at(process, len, at);
    }
    let mut basic = Basic {
        status: 0,
        peb: 0,
        rest: [0; 4],
    };
    if !query(process, BASIC_INFORMATION, &mut basic) || basic.peb == 0 {
        return None;
    }
    let parameters = read::<usize>(process, basic.peb + 0x20)?;
    let len = read::<u16>(process, parameters + 0x38)?;
    let at = read::<usize>(process, parameters + 0x40)?;
    text_at(process, len, at)
}

/// The variables a process was started with, "name=value" each.
pub(crate) fn environment(process: &Handle) -> Option<Vec<String>> {
    let mut wow = 0usize;
    let (at, size) = if cfg!(target_pointer_width = "64")
        && query(process, WOW64_INFORMATION, &mut wow)
        && wow != 0
    {
        let parameters = read::<u32>(process, wow + 0x10)? as usize;
        (
            read::<u32>(process, parameters + 0x48)? as usize,
            read::<u32>(process, parameters + 0x290)? as usize,
        )
    } else {
        let mut basic = Basic {
            status: 0,
            peb: 0,
            rest: [0; 4],
        };
        if !query(process, BASIC_INFORMATION, &mut basic) || basic.peb == 0 {
            return None;
        }
        let parameters = read::<usize>(process, basic.peb + 0x20)?;
        (
            read::<usize>(process, parameters + 0x80)?,
            read::<usize>(process, parameters + 0x3f0)?,
        )
    };
    let mut buf = vec![0u16; size.min(128 * 1024) / 2];
    let mut got = 0usize;
    if buf.is_empty() || at == 0 {
        return None;
    }
    // SAFETY: reading only; `buf` has the size that is passed.
    let ok = unsafe {
        ReadProcessMemory(
            process.0,
            at as *const c_void,
            buf.as_mut_ptr().cast(),
            buf.len() * 2,
            &mut got,
        )
    };
    (ok != 0).then(|| {
        buf.split(|&c| c == 0)
            .take_while(|v| !v.is_empty())
            .map(String::from_utf16_lossy)
            .collect()
    })
}

/// The files and folders a process holds open. `None`: the rights of this user do not give them.
pub(crate) fn open_files(pid: u32) -> Option<Vec<String>> {
    tasks_win::open(pid, PROCESS_DUP_HANDLE).ok()?;
    let mut hits = Hits::default();
    let mut denied = HashSet::new();
    scan(
        &Arc::new(Aims(Vec::new())),
        Some(pid),
        &mut hits,
        &AtomicBool::new(false),
        Instant::now() + LIMIT,
        &mut denied,
    );
    let list = hits.0.remove(&pid).unwrap_or_default();
    Some(list.into_iter().map(|h| h.path).collect())
}

fn modules(process: &Handle) -> Vec<String> {
    let mut list: Vec<HMODULE> = vec![std::ptr::null_mut(); 1024];
    let mut need = 0u32;
    let size = (list.len() * std::mem::size_of::<HMODULE>()) as u32;
    // SAFETY: room of `size` bytes.
    if unsafe { K32EnumProcessModulesEx(process.0, list.as_mut_ptr(), size, &mut need, 3) } == 0 {
        return Vec::new();
    }
    list.truncate((need as usize / std::mem::size_of::<HMODULE>()).min(1024));
    let mut buf = vec![0u16; 2048];
    list.iter()
        .filter_map(|&m| {
            // SAFETY: a module of this process and a buffer with its length.
            let n = unsafe {
                K32GetModuleFileNameExW(process.0, m, buf.as_mut_ptr(), buf.len() as u32)
            };
            (n > 0).then(|| tasks_win::long_path(&String::from_utf16_lossy(&buf[..n as usize])))
        })
        .collect()
}

fn processes(
    aims: &Aims,
    pids: &[u32],
    hits: &mut Hits,
    cancel: &AtomicBool,
    until: Instant,
    denied: &mut HashSet<u32>,
) -> bool {
    for &pid in pids {
        if cancel.load(Ordering::Relaxed) || Instant::now() > until {
            return false;
        }
        if pid <= 4 {
            continue;
        }
        match tasks_win::open(pid, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ) {
            Ok(p) => {
                if let Some(dir) = working_folder(&p).filter(|d| aims.holds(d)) {
                    hits.add(pid, "cwd", &dir);
                }
                if let Some(exe) = tasks_win::image_path(&p).filter(|e| aims.holds(e)) {
                    hits.add(pid, "run", &exe);
                }
                for m in modules(&p).iter().filter(|m| aims.holds(m)) {
                    hits.add(pid, "map", m);
                }
            }
            Err(_) => {
                denied.insert(pid);
                // the program file is told even where nothing else is
                if let Some(exe) = tasks_win::open(pid, PROCESS_QUERY_LIMITED_INFORMATION)
                    .ok()
                    .and_then(|p| tasks_win::image_path(&p))
                    .filter(|e| aims.holds(e))
                {
                    hits.add(pid, "run", &exe);
                }
            }
        }
    }
    true
}

fn on_network(path: &str) -> bool {
    let p = shown(path);
    if p.starts_with("\\\\") {
        return true;
    }
    let mut drive: String = p.chars().take(2).collect();
    drive.push('\\');
    let wide = tasks_win::wide(&drive);
    // SAFETY: a string that ends with zero.
    unsafe { GetDriveTypeW(wide.as_ptr()) == DRIVE_REMOTE }
}

/// Who holds `paths` (paths of Windows).
pub fn find(paths: &[String], cancel: &AtomicBool) -> Found {
    let until = Instant::now() + LIMIT;
    let (mut files, mut aims) = (Vec::new(), Vec::new());
    let mut folders = false;
    let mut remote = false;
    for p in paths {
        let meta = std::fs::symlink_metadata(p);
        // a link is removed itself: what it points to is not asked about
        let link = meta.as_ref().is_ok_and(|m| m.file_type().is_symlink());
        let dir = meta.as_ref().is_ok_and(|m| m.is_dir());
        // the long name of the thing, as handles name it
        let real = (!link)
            .then(|| std::fs::canonicalize(p).ok())
            .flatten()
            .map_or_else(|| p.clone(), |r| r.to_string_lossy().into_owned());
        remote |= on_network(&real);
        if dir {
            folders = true;
        } else {
            files.push(real.clone());
        }
        aims.push(Aim {
            low: plain(&real),
            dir,
        });
    }
    let aims = Arc::new(Aims(aims));
    let mut hits = Hits::default();
    let mut denied = HashSet::new();
    restart_manager(&files, &mut hits);
    let all = tasks_win::parents();
    let pids: Vec<u32> = all.keys().copied().collect();
    let mut whole = processes(&aims, &pids, &mut hits, cancel, until, &mut denied);
    if whole && folders {
        whole = scan(&aims, None, &mut hits, cancel, until, &mut denied);
    }
    let cancelled = cancel.load(Ordering::Relaxed);
    let found_pids: HashSet<u32> = hits.0.keys().copied().collect();
    let known = tasks_win::describe(&found_pids);
    let me = std::process::id();
    let holders = known
        .into_iter()
        .filter_map(|k| {
            let how = hits.0.remove(&k.pid)?;
            Some(Holder {
                pid: k.pid,
                start: k.start.to_string(),
                name: k.name,
                user: k.user,
                more: how.len().saturating_sub(PATHS),
                how: how.into_iter().take(PATHS).collect(),
                critical: k.critical,
                window: k.window,
                own: if k.pid == me { "app" } else { "" },
                term: None,
            })
        })
        .collect();
    Found {
        os: "windows",
        commands_off: false,
        holders,
        reason: None,
        incomplete: !denied.is_empty(),
        timed_out: !whole && !cancelled,
        remote,
        cancelled,
        parents: all,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;

    fn of(found: &Found, pid: u32) -> Vec<(&'static str, String)> {
        found
            .holders
            .iter()
            .filter(|h| h.pid == pid)
            .flat_map(|h| h.how.iter().map(|w| (w.kind, plain(&w.path))))
            .collect()
    }

    #[test]
    fn an_open_file_a_working_folder_and_a_program_are_found() {
        let dir = std::env::temp_dir().join(format!("d256-who-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("inner")).unwrap();
        let file = dir.join("inner").join("held.txt");
        std::fs::write(&file, b"x").unwrap();
        let text = |p: &std::path::Path| p.to_string_lossy().into_owned();
        let real = |p: &std::path::Path| plain(&text(&std::fs::canonicalize(p).unwrap()));
        let me = std::process::id();
        let never = AtomicBool::new(false);
        // nobody
        let quiet = find(&[text(&file)], &never);
        assert!(of(&quiet, me).is_empty(), "{:?}", quiet.holders);
        // a file of our own: by the Restart Manager for the file, by the handles for the folder
        let held = std::fs::File::open(&file).unwrap();
        let by_file = find(&[text(&file)], &never);
        assert!(
            of(&by_file, me).iter().any(|w| w.1 == real(&file)),
            "{:?}",
            by_file.holders
        );
        let by_dir = find(&[text(&dir)], &never);
        assert!(
            of(&by_dir, me).contains(&("open", real(&file))),
            "{:?}",
            by_dir.holders
        );
        assert_eq!(
            by_dir.holders.iter().find(|h| h.pid == me).unwrap().own,
            "app"
        );
        drop(held);
        // another program standing in the folder
        let mut child = std::process::Command::new("ping.exe")
            .args(["-n", "30", "127.0.0.1"])
            .current_dir(dir.join("inner"))
            .stdout(std::process::Stdio::null())
            .creation_flags(0x0800_0000) // no window
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let found = find(&[text(&dir)], &never);
        let how = of(&found, child.id());
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            how.iter().any(|w| w.0 == "cwd"),
            "{how:?} {:?}",
            found.holders
        );
        assert!(found.under(child.id(), me) && !found.timed_out);
    }

    fn short_name(path: &std::path::Path) -> String {
        let long = tasks_win::wide(&path.to_string_lossy());
        let mut buf = vec![0u16; 1024];
        // SAFETY: a terminated string, and a buffer with its length in characters.
        let n = unsafe { GetShortPathNameW(long.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) };
        assert!(n > 0 && (n as usize) < buf.len(), "{path:?}");
        String::from_utf16_lossy(&buf[..n as usize])
    }

    #[test]
    fn a_short_name_and_a_long_one_are_the_same_thing() {
        let dir = std::env::temp_dir().join(format!("d256 who long name {}", std::process::id()));
        let inner = dir.join("inner folder");
        std::fs::create_dir_all(&inner).unwrap();
        let file = inner.join("held file.txt");
        std::fs::write(&file, b"x").unwrap();
        // a program of our own in the folder, to be run from there
        let program = inner.join("d256 test ping.exe");
        let windows = std::env::var("SystemRoot").unwrap();
        std::fs::copy(format!("{windows}\\System32\\PING.EXE"), &program).unwrap();
        let text = |p: &std::path::Path| p.to_string_lossy().into_owned();
        let long = |p: &std::path::Path| plain(&text(&std::fs::canonicalize(p).unwrap()));
        let has_short = short_name(&program).contains('~');
        if !has_short {
            println!("short names are off on the disk of {dir:?}: that part is not checked");
        }
        // the folder, the file and the program, each as it may be written
        let forms = |p: &std::path::Path| {
            let whole = text(&std::fs::canonicalize(p).unwrap());
            let mut out = vec![
                shown(&whole),
                whole.clone(),
                shown(&whole).to_uppercase(),
                shown(&whole).replace('\\', "/"),
            ];
            if has_short {
                out.push(short_name(p));
                out.push(format!("\\\\?\\{}", short_name(p)));
                assert_eq!(plain(&short_name(p)), long(p));
            }
            out
        };
        let given = |p: &std::path::Path| {
            if has_short {
                short_name(p)
            } else {
                text(p)
            }
        };
        let held = std::fs::File::open(&file).unwrap();
        // the other program is started by the short names and stands in a folder named by them
        let mut child = std::process::Command::new(given(&program))
            .args(["-n", "30", "127.0.0.1"])
            .current_dir(format!("{}\\", given(&inner)))
            .stdout(std::process::Stdio::null())
            .creation_flags(0x0800_0000) // no window
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let never = AtomicBool::new(false);
        let me = std::process::id();
        let search = |p: String| find(&[p], &never);
        let by_dir: Vec<(String, Found)> = forms(&dir)
            .into_iter()
            .map(|p| (p.clone(), search(p)))
            .collect();
        let by_file: Vec<(String, Found)> = forms(&file)
            .into_iter()
            .map(|p| (p.clone(), search(p)))
            .collect();
        let by_program: Vec<(String, Found)> = forms(&program)
            .into_iter()
            .map(|p| (p.clone(), search(p)))
            .collect();
        let one = tasks_win::open(child.id(), PROCESS_QUERY_INFORMATION | PROCESS_VM_READ).unwrap();
        let (cwd, image) = (working_folder(&one), tasks_win::image_path(&one));
        drop(one);
        drop(held);
        let _ = child.kill();
        let _ = child.wait();
        // the program file is let go a moment after its process has ended
        for _ in 0..50 {
            if std::fs::remove_dir_all(&dir).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        for (asked, found) in &by_dir {
            let how = of(found, child.id());
            assert!(how.iter().any(|w| w.0 == "cwd"), "{asked}: {how:?}");
            assert!(how.iter().any(|w| w.0 == "run"), "{asked}: {how:?}");
            assert!(
                of(found, me).iter().any(|w| w.1.ends_with("held file.txt")),
                "{asked}: {:?}",
                found.holders
            );
        }
        for (asked, found) in &by_file {
            assert!(
                of(found, me).iter().any(|w| w.1.ends_with("held file.txt")),
                "{asked}: {:?}",
                found.holders
            );
        }
        for (asked, found) in &by_program {
            let how = of(found, child.id());
            assert!(how.iter().any(|w| w.0 == "run"), "{asked}: {how:?}");
        }
        // one path, one line: whatever it was asked as, and always with the long names
        for (asked, found) in by_dir.iter().chain(&by_file).chain(&by_program) {
            for h in &found.holders {
                let mut seen = HashSet::new();
                for w in &h.how {
                    assert!(seen.insert(plain(&w.path)), "{asked}: twice {:?}", h.how);
                    assert!(!w.path.contains('~'), "{asked}: {}", w.path);
                }
            }
        }
        // what the task manager shows of a process has long names too
        assert!(!cwd.clone().unwrap().contains('~'), "{cwd:?}");
        assert!(!image.clone().unwrap().contains('~'), "{image:?}");
    }

    #[test]
    fn long_names_of_what_is_gone_are_those_of_what_is_left() {
        let dir = std::env::temp_dir().join(format!("d256 gone long name {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let short = short_name(&dir);
        let real = plain(&std::fs::canonicalize(&dir).unwrap().to_string_lossy());
        let asked = format!("{short}\\no such file");
        let got = plain(&asked);
        std::fs::remove_dir(&dir).unwrap();
        assert_eq!(got, format!("{real}\\no such file"));
        // nothing with a "~" that is no short name is touched
        assert_eq!(tasks_win::long_path(r"Q:\no~1\thing"), r"Q:\no~1\thing");
    }

    /// A measurement, not a check.
    #[test]
    #[ignore]
    fn measure_a_search() {
        let never = AtomicBool::new(false);
        let file = std::env::current_exe().unwrap();
        for path in [std::env::temp_dir(), file] {
            let began = Instant::now();
            let found = find(&[path.to_string_lossy().into_owned()], &never);
            println!(
                "{}: {:?}, {} holders, incomplete {}, timed out {}",
                path.display(),
                began.elapsed(),
                found.holders.len(),
                found.incomplete,
                found.timed_out
            );
        }
    }
}
