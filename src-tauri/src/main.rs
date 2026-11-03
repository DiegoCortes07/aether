// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // The terminal host is the same executable; it must never reach Tauri, windows or watchers.
    if std::env::args_os().nth(1).map_or(false, |a| a == agent_radar_lib::terminal::HOST_FLAG) {
        std::process::exit(agent_radar_lib::terminal::host::main());
    }
    agent_radar_lib::run()
}
