//! d256 Shell core: all logic lives here, independent of Tauri.
pub mod archive;
pub mod cpuid;
pub mod dirsize;
pub mod diskio;
pub mod filelock;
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
pub mod proctree;
pub mod prompt;
pub mod registry;
pub mod remote_path;
pub mod servergpu;
pub mod service;
pub mod settings;
pub mod sftp;
pub mod space;
pub mod terminal;
pub mod transfers;
pub mod vault;
#[cfg(test)]
mod webview_args;
#[cfg(windows)]
mod windisk;
#[cfg(windows)]
mod winpdh;
