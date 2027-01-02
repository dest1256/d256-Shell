//! d256 Shell core: all logic lives here, independent of Tauri.
pub mod archive;
mod commands;
pub mod cpuid;
pub mod dirsize;
pub mod diskio;
pub mod exchange;
pub mod filelock;
pub mod holders;
mod holders_run;
#[cfg(windows)]
mod holders_win;
pub mod hub;
pub mod keyfile;
pub mod known_hosts;
pub mod localfs;
pub mod localmon;
#[cfg(windows)]
mod localmon_win;
pub mod localshell;
pub mod logging;
pub mod monitor;
pub mod netinfo;
pub mod paths;
pub mod procinfo;
#[cfg(windows)]
mod procinfo_win;
pub mod proctree;
pub mod prompt;
pub mod registry;
pub mod remote_path;
pub mod servergpu;
pub mod service;
pub mod services;
#[cfg(windows)]
mod services_win;
pub mod settings;
pub mod sftp;
pub mod smart;
pub mod space;
pub mod tasks;
mod tasks_local;
mod tasks_remote;
#[cfg(windows)]
mod tasks_win;
/// The program started to do one action of the task manager with administrator rights.
#[cfg(windows)]
pub use tasks_win::{helper as task_helper, HELPER_ARG as TASK_HELPER_ARG};
pub mod terminal;
pub mod transfers;
pub mod vault;
#[cfg(test)]
mod webview_args;
#[cfg(windows)]
mod windisk;
#[cfg(windows)]
mod winpdh;
