//! When this machine stops by itself, if its installer left that timer on.
//! Nothing here starts, stops or changes the timer.
use super::{budget, control};
use std::{fs, os::unix::fs::MetadataExt, path::Path, time::Duration};

#[cfg(test)]
mod tests;

const FILE: &str = "/etc/aether-node/stop-after-seconds";
const TIMER: &str = "aether-stop.timer";

/// Milliseconds since the epoch. `None` when nothing stops the machine, or when it cannot be proven.
pub(crate) fn stops_ms(now_ms: u64) -> Option<u64> {
    let after = seconds(Path::new(FILE), 0)?;
    let active = control::run(Path::new("/usr/bin/systemctl"), &["is-active", "--quiet", TIMER],
        &[("PATH", "/usr/bin:/bin")], Duration::from_secs(5), 64);
    if !matches!(active, Ok(output) if output.status.success()) { return None; }
    at(now_ms, budget::boot_ms().ok()?, after)
}

/// How long after its start the machine stops. Only the administrator may have written it.
fn seconds(path: &Path, owner: u32) -> Option<u64> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.uid() != owner || meta.mode() & 0o022 != 0 || meta.len() > 16 { return None; }
    fs::read_to_string(path).ok()?.trim().parse().ok().filter(|s| (600..=7 * 24 * 3600).contains(s))
}

/// The timer counts from the start of the machine, and so does `up_ms`.
fn at(now_ms: u64, up_ms: u64, after_secs: u64) -> Option<u64> {
    now_ms.checked_sub(up_ms)?.checked_add(after_secs.checked_mul(1000)?)
}
