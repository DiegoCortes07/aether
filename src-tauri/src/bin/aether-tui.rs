//! Standalone AETHER terminal client. Behavior and guarantees: `tui`.

fn main() {
    std::process::exit(agent_radar_lib::run_tui());
}
