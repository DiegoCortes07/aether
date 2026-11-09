// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // The terminal host is the same executable; it must never reach Tauri, windows or watchers.
    if std::env::args_os().nth(1).map_or(false, |a| a == agent_radar_lib::terminal::HOST_FLAG) {
        std::process::exit(agent_radar_lib::terminal::host::main());
    }
    // So is the headless observer: `--observer --data-root <root>`, arguments passed unconverted.
    if std::env::args_os().nth(1).map_or(false, |a| a == agent_radar_lib::OBSERVER_FLAG) {
        #[cfg(windows)]
        {
            let args: Vec<_> = std::env::args_os().skip(2).collect();
            std::process::exit(agent_radar_lib::run_observer(&args));
        }
        #[cfg(not(windows))]
        {
            eprintln!("aether-observer: unsupported platform (Windows only)");
            std::process::exit(1);
        }
    }
    agent_radar_lib::run()
}
