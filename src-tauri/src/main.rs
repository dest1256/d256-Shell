#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // This same executable is the SSH_ASKPASS helper: it must act before anything else is initialised
    // (no data directory, no webview, no window).
    d256shell_core::terminal::askpass::run_helper_if_requested();
    // and the helper of the task manager: one described action with administrator rights, only from the program itself
    #[cfg(windows)]
    {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if args.first().map(String::as_str) == Some(d256shell_core::TASK_HELPER_ARG) {
            std::process::exit(d256shell_core::task_helper(&args[1..]));
        }
    }

    d256shell_lib::run();
}
