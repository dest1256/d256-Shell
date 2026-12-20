//! Application constants and (from Stage 4) the readers/writers of the existing `data\` formats.

pub mod auth;
pub mod clone;
pub mod expect;
pub mod i18n;
pub mod keyfile;
pub mod known_hosts;
pub mod model;
pub mod paths;
pub mod prompt;
pub mod registry;
pub mod saved_tabs;
pub mod settings;
pub mod sshargs;
pub mod sshconf;
pub mod vault;

/// Product name shown in the title bar, the About dialog and the status bar.
pub const APP_NAME: &str = "d256 Shell";
/// Author (Cargo.toml, README, About).
pub const APP_AUTHOR: &str = "dest1256";
/// Version of the Rust rewrite (the old Tauri application is 1.9.x).
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    #[test]
    fn version_is_2_0_0() {
        assert_eq!(super::APP_VERSION, "2.0.0");
        assert_eq!(super::APP_AUTHOR, "dest1256");
    }
}
