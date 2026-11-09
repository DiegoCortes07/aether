//! Standalone AETHER terminal client. Behavior and guarantees: `tui`.

fn main() {
    // The TUI launcher copies this executable as the observer / terminal host, so it must dispatch
    // the helper flags exactly like `agent-radar` does, before any terminal work.
    let args: Vec<_> = std::env::args_os().collect();
    if let Some(code) = agent_radar_lib::dispatch_helper(&args) {
        std::process::exit(code);
    }
    std::process::exit(agent_radar_lib::run_tui());
}
