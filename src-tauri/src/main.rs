// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Helper modes (`--terminal-host`, `--observer`) never reach Tauri; shared with aether-tui.
    let args: Vec<_> = std::env::args_os().collect();
    if let Some(code) = agent_radar_lib::dispatch_helper(&args) {
        std::process::exit(code);
    }
    agent_radar_lib::run()
}
