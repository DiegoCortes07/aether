//! The version label from git's commit count. Shared by `build.rs` (which exports it as `AETHER_VERSION`) and the
//! tests, so the two can never disagree. Standard library only: `build.rs` includes this file by path.

/// `git rev-list --count HEAD` at the commit that started the current major.minor counter: that commit reads `.0`.
pub const BASE_COMMITS: u64 = 1959;

/// `major.minor.patch`, the patch being the commits made after the base one (never below 0).
pub fn label(major: &str, minor: &str, commits: u64) -> String {
    format!("{major}.{minor}.{}", commits.saturating_sub(BASE_COMMITS))
}

/// The count in the output of `git rev-list --count`; `None` for anything else.
pub fn parse_count(stdout: &str) -> Option<u64> {
    stdout.trim().parse().ok()
}
