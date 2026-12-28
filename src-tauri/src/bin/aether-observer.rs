//! Standalone observer process. Usage and exit codes: `observer::cli`.

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() == 1 && args[0] == "--compute-smoke" {
        println!("aether-compute-smoke/v1 aether-observer");
        return;
    }
    std::process::exit(agent_radar_lib::run_observer(&args));
}
