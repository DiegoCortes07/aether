//! Standalone AETHER terminal client. Behavior and guarantees: `tui`.

fn main() {
    // The TUI launcher copies this executable as the observer / terminal host, so it must dispatch
    // the helper flags exactly like `agent-radar` does, before any terminal work.
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() == 2 && args[1] == "--compute-smoke" {
        println!("aether-compute-smoke/v1 aether-tui");
        return;
    }
    if args.get(1).is_some_and(|arg| arg == "--live-test-target") {
        if args.len() != 2 {
            eprintln!("usage: aether-tui --live-test-target");
            std::process::exit(2);
        }
        std::process::exit(agent_radar_lib::run_live_test_target());
    }
    if let Some(code) = agent_radar_lib::dispatch_helper(&args) {
        std::process::exit(code);
    }
    std::process::exit(agent_radar_lib::run_tui());
}
