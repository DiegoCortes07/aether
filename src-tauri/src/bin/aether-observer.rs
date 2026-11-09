//! Standalone observer process. Usage and exit codes: `observer::cli`.

#[cfg(windows)]
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    std::process::exit(agent_radar_lib::run_observer(&args));
}

#[cfg(not(windows))]
fn main() {
    eprintln!("aether-observer: unsupported platform (Windows only)");
    std::process::exit(1);
}
