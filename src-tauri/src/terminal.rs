//! Persistent embedded terminals.
//!
//! Interactive CLIs (Gentle Shell first) run inside ConPTYs owned by a separate
//! *terminal host* process (`agent-radar.exe --terminal-host`). The host survives
//! closing Radar, so sessions keep running; Radar only connects to it as a client.
//! See `docs/terminal-host.md` for the protocol, security model and lifetime rules.

pub mod base64;
pub mod client;
pub mod commands;
pub mod host;
pub mod protocol;
mod win;

use std::path::PathBuf;

/// Command-line switch that turns the executable into the terminal host.
pub const HOST_FLAG: &str = "--terminal-host";
/// Overrides the base directory (`host.json`, host copies). Used by tests.
pub const ENV_DIR: &str = "AGENT_RADAR_TERMINAL_DIR";
/// `1` enables the test-only `test-shell` program inside the host.
pub const ENV_ALLOW_TEST_SHELL: &str = "AGENT_RADAR_TERMINAL_ALLOW_TEST_SHELL";
/// Idle timeout of the host in milliseconds (default 60 000). Used by tests.
pub const ENV_IDLE_MS: &str = "AGENT_RADAR_TERMINAL_IDLE_MS";

/// `%LOCALAPPDATA%\agent-radar\terminal-host`, or the `AGENT_RADAR_TERMINAL_DIR` override.
pub fn base_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os(ENV_DIR).filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    local.join("agent-radar").join("terminal-host")
}

/// Path of the state file that tells clients where the running host listens.
pub fn host_file(base: &std::path::Path) -> PathBuf {
    base.join("host.json")
}
