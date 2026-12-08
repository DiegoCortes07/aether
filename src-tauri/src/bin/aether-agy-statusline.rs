//! The status line command Aether installs for `agy` (`aether-tui --agy-quota install`): keeps the quota of the
//! payload on stdin and runs the status line command the user had before. See `agent_radar_lib::agy_statusline`.

fn main() {
    std::process::exit(agent_radar_lib::agy_statusline::hook_main());
}
