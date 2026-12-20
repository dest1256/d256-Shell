//! d256 Shell (Rust) - entry point. A Windows release build has no console window.
#![cfg_attr(windows, windows_subsystem = "windows")]

use d256_app::{App, Data, WINDOW_SIZE};
use d256_theme::sizes;

fn main() -> eframe::Result {
    // `ssh` started by us asks for a password through this very program (see d256_ssh::askpass)
    if std::env::var_os(d256_ssh::askpass::ENV_ENDPOINT).is_some() {
        let prompt = std::env::args().nth(1).unwrap_or_default();
        std::process::exit(d256_ssh::askpass::run_helper(&prompt));
    }
    // the data folder: `D256SHELL_DATA_DIR`, else `data` next to the program (see DATA_FORMATS.md section 1)
    let data = match d256_core::paths::init().map_err(|e| e.to_string()).and_then(|d| {
        Data::open(d, d256_core::vault::KdfParams::default(), std::time::Instant::now()).map_err(|e| e.to_string())
    }) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{}: {e}", d256_core::APP_NAME);
            std::process::exit(2);
        }
    };
    let viewport = egui::ViewportBuilder::default()
        .with_title(d256_core::APP_NAME)
        .with_inner_size([WINDOW_SIZE.0, WINDOW_SIZE.1])
        .with_min_inner_size([sizes::WINDOW_MIN.0, sizes::WINDOW_MIN.1]);
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        d256_core::APP_NAME,
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc, data)))),
    )
}
