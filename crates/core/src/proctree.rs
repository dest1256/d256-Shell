//! A started process together with everything it starts, ended as one. The `ssh` of Windows leaves the `ssh -W` of a
//! jump host running when it is killed; a job object takes the whole tree, and Windows ends it by itself when the last
//! handle of the job goes, so also when the program is ended from outside or crashes.
//!
//! Only for the `ssh` processes of the program: what a user starts from a local terminal outlives its tab.
//! Elsewhere than on Windows there is nothing to do (the child of `ssh` ends when its pipe does).

#[cfg(windows)]
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
#[cfg(windows)]
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE};

/// Dropping it ends the processes.
pub struct ProcessTree {
    #[cfg(windows)]
    job: HANDLE,
}

// a job handle may be used and closed from any thread
#[cfg(windows)]
unsafe impl Send for ProcessTree {}
#[cfg(windows)]
unsafe impl Sync for ProcessTree {}

impl ProcessTree {
    /// Take the process `pid`, just started, and whatever it starts from now on. To be called at once: a child it has
    /// started before is not taken. `None` where it cannot be done (the process is then ended alone, as before).
    pub fn of(pid: u32) -> Option<ProcessTree> {
        #[cfg(windows)]
        // SAFETY: plain Win32 calls; every handle is checked and closed, the structure lives through the call.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return None;
            }
            let tree = ProcessTree { job };
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&limits).cast(),
                std::mem::size_of_val(&limits) as u32,
            ) == 0
            {
                return None;
            }
            let process = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid);
            if process.is_null() {
                return None;
            }
            let ok = AssignProcessToJobObject(job, process) != 0;
            CloseHandle(process);
            ok.then_some(tree)
        }
        #[cfg(not(windows))]
        {
            let _ = pid;
            None
        }
    }
}

#[cfg(windows)]
impl Drop for ProcessTree {
    fn drop(&mut self) {
        // SAFETY: the handle is ours and is closed once; closing the last one ends the processes of the job.
        unsafe {
            CloseHandle(self.job);
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::io::BufRead;
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    /// The processes whose parent is `pid`.
    fn children(pid: u32) -> Vec<u32> {
        let mut out = Vec::new();
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            let mut e: PROCESSENTRY32W = std::mem::zeroed();
            e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut more = Process32FirstW(snap, &mut e);
            while more != 0 {
                if e.th32ParentProcessID == pid {
                    out.push(e.th32ProcessID);
                }
                more = Process32NextW(snap, &mut e);
            }
            CloseHandle(snap);
        }
        out
    }

    fn running(pid: u32) -> bool {
        use windows_sys::Win32::System::Threading::{
            GetExitCodeProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        unsafe {
            let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if p.is_null() {
                return false;
            }
            let mut code = 0;
            let ok = GetExitCodeProcess(p, &mut code) != 0;
            CloseHandle(p);
            ok && code == 259 // STILL_ACTIVE
        }
    }

    fn wait(what: &str, done: impl Fn() -> bool) {
        let t = Instant::now();
        while !done() {
            assert!(t.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// A process that starts a long-living child of its own, like `ssh` with its `ssh -W`.
    fn parent_of_a_child() -> Child {
        Command::new("cmd")
            .args(["/d", "/c", "ping -n 120 127.0.0.1 > nul"])
            .stdin(Stdio::null())
            .spawn()
            .unwrap()
    }

    /// The `ping` among the children of `cmd` (a console host may be one too).
    fn grandchild(of: u32) -> u32 {
        wait("no child appeared", || !children(of).is_empty());
        std::thread::sleep(Duration::from_millis(200));
        *children(of).iter().max().unwrap()
    }

    #[test]
    fn the_child_of_a_killed_process_ends_with_its_tree() {
        let mut parent = parent_of_a_child();
        let tree = ProcessTree::of(parent.id()).expect("a job");
        let child = grandchild(parent.id());
        parent.kill().unwrap();
        parent.wait().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            running(child),
            "killing the parent alone is what leaves the child"
        );
        drop(tree);
        wait("the child outlived its tree", || !running(child));
    }

    /// Not a test by itself: the program that is ended from outside in the test below.
    #[test]
    fn helper_that_holds_a_tree() {
        if std::env::var_os("D256_TREE_HELPER").is_none() {
            return;
        }
        let mut parent = parent_of_a_child();
        let _tree = ProcessTree::of(parent.id()).expect("a job");
        println!("TREE {} {}", parent.id(), grandchild(parent.id()));
        let _ = parent.wait(); // ended from outside long before this returns
    }

    #[test]
    fn the_tree_ends_when_the_program_is_ended_from_outside() {
        let mut program = Command::new(std::env::current_exe().unwrap())
            .args([
                "proctree::tests::helper_that_holds_a_tree",
                "--exact",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("D256_TREE_HELPER", "1")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = std::io::BufReader::new(program.stdout.take().unwrap()).lines();
        let line = lines
            .find_map(|l| {
                l.ok()
                    .and_then(|l| l.find("TREE ").map(|i| l[i..].to_string()))
            })
            .expect("the helper told nothing");
        let pids: Vec<u32> = line
            .split(' ')
            .skip(1)
            .map(|p| p.parse().unwrap())
            .collect();
        assert!(running(pids[0]) && running(pids[1]));
        program.kill().unwrap(); // TerminateProcess: no destructor of the program runs
        program.wait().unwrap();
        wait("the processes outlived the program", || {
            !running(pids[0]) && !running(pids[1])
        });
    }
}
