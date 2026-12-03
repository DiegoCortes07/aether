//! Persistent embedded terminals.
//!
//! Interactive CLIs (Gentle Shell first) run inside ConPTYs owned by a separate
//! *terminal host* process (`agent-radar.exe --terminal-host`). The host survives
//! closing Radar, so sessions keep running; Radar only connects to it as a client.
//! See `docs/terminal-host.md` for the protocol, security model and lifetime rules.

pub mod base64;
pub mod client;
pub mod console;
pub mod gentle_extension;
pub mod gentle_profiles;
pub mod host;
pub mod mirror;
pub mod protocol;
pub(crate) mod sys;
pub(crate) mod worktree_target;
pub(crate) mod launch_models;

use std::path::PathBuf;

/// Command-line switch that turns the executable into the terminal host.
pub const HOST_FLAG: &str = "--terminal-host";
/// Overrides the base directory (`host.json`, host copies). Used by tests.
pub const ENV_DIR: &str = "AGENT_RADAR_TERMINAL_DIR";
/// `1` enables the test-only `test-shell` program inside the host.
pub const ENV_ALLOW_TEST_SHELL: &str = "AGENT_RADAR_TERMINAL_ALLOW_TEST_SHELL";
/// `1` starts the console without the user's own startup files: the PowerShell profile on Windows, `~/.bashrc` or the
/// `.zshenv`/`.zshrc` of the user's `ZDOTDIR` on Linux. Used by tests, so a profile cannot change `PATH`.
pub const ENV_SHELL_NO_PROFILE: &str = "AGENT_RADAR_TERMINAL_SHELL_NO_PROFILE";
/// Idle timeout of the host in milliseconds (default 60 000). Used by tests.
pub const ENV_IDLE_MS: &str = "AGENT_RADAR_TERMINAL_IDLE_MS";
/// Digest of `src/terminal` (`build.rs`): the host's behaviour. The host reports it in `hello`; a client from another
/// build replaces an idle host before a launch, so a profile and a model never go through an older extension.
pub const HOST_BUILD_ID: &str = env!("AETHER_TERMINAL_BUILD_ID");

/// `%LOCALAPPDATA%\agent-radar\terminal-host`, or the `AGENT_RADAR_TERMINAL_DIR` override. On Linux the state folder is
/// `$XDG_STATE_HOME/aether` (`platform_paths::local_state_dir`).
pub fn base_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os(ENV_DIR).filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    crate::platform_paths::local_state_dir_or_temp().join("terminal-host")
}

/// Path of the state file that tells clients where the running host listens.
pub fn host_file(base: &std::path::Path) -> PathBuf {
    base.join("host.json")
}
