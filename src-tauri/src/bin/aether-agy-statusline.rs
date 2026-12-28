//! The status line command Aether installs for `agy` (`aether-tui --agy-quota install`): keeps the quota of the
//! payload on stdin and runs the status line command the user had before. See `agent_radar_lib::agy_statusline`.

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() == 1 && args[0] == "--compute-smoke" {
        println!("aether-compute-smoke/v1 aether-agy-statusline");
        return;
    }
    std::process::exit(agent_radar_lib::agy_statusline::hook_main());
}
