//! One admission, one clock domain. Neither re-exec nor suspend grants new time.
//!
//! The epoch ceiling belongs to the frozen spec. Count time from admission with
//! CLOCK_BOOTTIME, which unlike Instant also covers time suspended on Linux.
//! A reboot cannot safely reconstruct monotonic time, so it invalidates launch.
//! Reading history and cancelling do not require a live budget.

use super::{clock_ms, lower_hex, read_json, sha256, valid_run_id, write_json_atomic};
use aether_run::Run;
use serde::{Deserialize, Serialize};
use std::path::Path;

const FILE: &str = "budget.json";
pub(crate) const EXECUTION_FILE: &str = "execution-budget.json";
const CLOCK: &str = "permit clock unavailable or inconsistent";
const EXPIRED: &str = "attempt permit expired";

/// Expose only a fixed, pre-admission denial understood by both clients.
/// Uncertain post-launch failures never pass through this function.
pub(crate) fn denial(reason: &str) -> &'static str {
    if reason == EXPIRED { "permit_expired" } else { "clock_doubtful" }
}

#[cfg(target_os = "linux")]
pub(crate) fn boot_ms() -> Result<u64, String> {
    let mut value = std::mem::MaybeUninit::<libc::timespec>::uninit();
    // SAFETY: the pointer targets a writable timespec; read it only on success.
    if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, value.as_mut_ptr()) } != 0 {
        return Err(CLOCK.into());
    }
    // SAFETY: successful clock_gettime initialized both fields.
    let value = unsafe { value.assume_init() };
    let secs = u64::try_from(value.tv_sec).map_err(|_| CLOCK)?;
    let nanos = u64::try_from(value.tv_nsec).map_err(|_| CLOCK)?;
    if nanos >= 1_000_000_000 { return Err(CLOCK.into()); }
    secs.checked_mul(1000).and_then(|v| v.checked_add(nanos / 1_000_000))
        .ok_or_else(|| CLOCK.into())
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn boot_ms() -> Result<u64, String> { Err(CLOCK.into()) }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Origin {
    boot_ms: u64,
    wall_ms: u64,
}

impl Origin {
    pub(crate) fn boot_ms(self) -> u64 { self.boot_ms }

    /// The caller already verified the gate's skew threshold. The timestamp
    /// from the controller can shorten the lease, never extend it.
    pub(crate) fn capture(sent_ms: Option<u64>) -> Result<Self, String> {
        Self::from_reading(boot_ms()?, clock_ms().ok_or(CLOCK)?, sent_ms)
    }

    fn from_reading(boot_ms: u64, wall_ms: u64, sent_ms: Option<u64>) -> Result<Self, String> {
        if wall_ms == 0 || sent_ms == Some(0) { return Err(CLOCK.into()); }
        Ok(Self { boot_ms, wall_ms: wall_ms.max(sent_ms.unwrap_or(wall_ms)) })
    }

    fn current(&self, boot_ms: u64, wall_ms: u64) -> Result<u64, String> {
        if wall_ms == 0 || self.wall_ms == 0 { return Err(CLOCK.into()); }
        let elapsed = boot_ms.checked_sub(self.boot_ms).ok_or(CLOCK)?;
        let floor = self.wall_ms.checked_add(elapsed).ok_or(CLOCK)?;
        Ok(floor.max(wall_ms))
    }
}

struct Window {
    origin: Origin,
    end_ms: u64,
}

impl Window {
    fn new(origin: Origin, deadline_ms: u64, max_secs: u64) -> Result<Self, String> {
        let allowance = max_secs.checked_mul(1000).ok_or(CLOCK)?;
        let end_ms = origin.wall_ms.checked_add(allowance).ok_or(CLOCK)?.min(deadline_ms);
        if end_ms <= origin.wall_ms { return Err(EXPIRED.into()); }
        Ok(Self { origin, end_ms })
    }

    fn live(&self, boot_ms: u64, wall_ms: u64) -> Result<bool, String> {
        Ok(self.origin.current(boot_ms, wall_ms)? < self.end_ms)
    }

    fn at(&self, boot_ms: u64, wall_ms: u64) -> Result<u64, String> {
        let now = self.origin.current(boot_ms, wall_ms)?;
        if now >= self.end_ms { return Err(EXPIRED.into()); }
        Ok(now)
    }
}

/// Local corruption/replay check, not a signature. The private record is
/// published once under the existing attempt lock and never refreshed.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Seal {
    version: u8,
    origin: Origin,
    binding: String,
}

impl Seal {
    fn bind(origin: Origin, run: &str, attempt: u32, digest: &str, boot: &str) -> Result<Self, String> {
        if !valid_run_id(run) || attempt == 0 || !lower_hex(digest, 64) || !lower_hex(boot, 32) {
            return Err(CLOCK.into());
        }
        let bytes = format!(
            "aether-permit-clock-v1:{run}:{attempt}:{digest}:{boot}:{}:{}",
            origin.boot_ms, origin.wall_ms
        );
        Ok(Self { version: 1, origin, binding: sha256(bytes.as_bytes()) })
    }

    fn matches(&self, run: &str, attempt: u32, digest: &str, boot: &str) -> bool {
        Self::bind(self.origin, run, attempt, digest, boot).is_ok_and(|value| &value == self)
    }
}

pub(crate) struct Budget {
    seal: Seal,
    window: Window,
}

impl Budget {
    pub(crate) fn issue(
        origin: Option<Origin>, run: &Run, attempt: u32, digest: &str, boot: &str,
    ) -> Result<Self, String> {
        Self::issue_with_deadline(origin, run, attempt, digest, boot, run.permit.deadline_ms)
    }

    pub(crate) fn issue_with_deadline(
        origin: Option<Origin>, run: &Run, attempt: u32, digest: &str, boot: &str, deadline_ms: u64,
    ) -> Result<Self, String> {
        let origin = match origin { Some(start) => start, None => Origin::capture(None)? };
        let seal = Seal::bind(origin, &run.id, attempt, digest, boot)?;
        Self::from_seal_with_deadline(seal, run, deadline_ms)
    }

    fn from_seal(seal: Seal, run: &Run) -> Result<Self, String> {
        Self::from_seal_with_deadline(seal, run, run.permit.deadline_ms)
    }

    fn from_seal_with_deadline(seal: Seal, run: &Run, deadline_ms: u64) -> Result<Self, String> {
        let ceiling = run.recipe.limits.time_secs.min(run.permit.limits.time_secs);
        let window = Window::new(seal.origin, run.permit.deadline_ms.min(deadline_ms), ceiling)?;
        Ok(Self { seal, window })
    }

    pub(crate) fn origin_wall_ms(&self) -> u64 { self.seal.origin.wall_ms }
    pub(crate) fn origin_boot_ms(&self) -> u64 { self.seal.origin.boot_ms }

    pub(crate) fn publish(&self, dir: &Path) -> Result<(), String> {
        write_json_atomic(dir, FILE, &self.seal)
    }

    pub(crate) fn publish_execution(&self, dir: &Path) -> Result<(), String> {
        write_json_atomic(dir, EXECUTION_FILE, &self.seal)
    }

    pub(crate) fn load(
        dir: &Path, run: &Run, attempt: u32, digest: &str, boot: &str,
    ) -> Result<Self, String> {
        let seal: Seal = read_json(&dir.join(FILE))?;
        if !seal.matches(&run.id, attempt, digest, boot) { return Err(CLOCK.into()); }
        Self::from_seal(seal, run)
    }

    /// Validates the admission boot seal without enforcing execution-window expiry
    /// so queued builds can verify kernel boot continuity across queue waits.
    pub(crate) fn load_admission(
        dir: &Path, run: &Run, attempt: u32, digest: &str, boot: &str,
    ) -> Result<Origin, String> {
        let seal: Seal = read_json(&dir.join(FILE))?;
        if !seal.matches(&run.id, attempt, digest, boot) { return Err(CLOCK.into()); }
        Ok(seal.origin)
    }

    /// Loads the active execution budget: verifies the admission boot seal and,
    /// when a promoted build has an immutable `execution-budget.json`, uses its
    /// promotion clock domain clamped to any optional VM stop ceiling.
    pub(crate) fn load_active(
        dir: &Path, run: &Run, attempt: u32, digest: &str, boot: &str, stop_cap_ms: Option<u64>,
    ) -> Result<Self, String> {
        let admission_seal: Seal = read_json(&dir.join(FILE))?;
        if !admission_seal.matches(&run.id, attempt, digest, boot) { return Err(CLOCK.into()); }
        let exec_path = dir.join(EXECUTION_FILE);
        let seal = if super::path_present_or_unavailable(&exec_path) {
            let exec_seal: Seal = read_json(&exec_path)?;
            if !exec_seal.matches(&run.id, attempt, digest, boot) { return Err(CLOCK.into()); }
            exec_seal
        } else {
            admission_seal
        };
        let deadline = stop_cap_ms.map_or(run.permit.deadline_ms, |cap| run.permit.deadline_ms.min(cap));
        Self::from_seal_with_deadline(seal, run, deadline)
    }

    /// Monotonic-backed current timestamp derived from a sealed admission origin.
    pub(crate) fn current_ms(origin: Origin) -> Result<u64, String> {
        origin.current(boot_ms()?, clock_ms().ok_or(CLOCK)?)
    }

    /// Use for admission, approval rechecks and supervision even when silent.
    pub(crate) fn effective_ms(&self) -> Result<u64, String> {
        self.window.at(boot_ms()?, clock_ms().ok_or(CLOCK)?)
    }

    /// Distinguish a known cutoff from missing clock evidence. A stopped
    /// worker can still attest to expiry without obtaining a new permit.
    pub(crate) fn live(&self) -> Result<bool, String> {
        self.window.live(boot_ms()?, clock_ms().ok_or(CLOCK)?)
    }

    /// Never round up a systemd grant, even by a fraction of a second.
    pub(crate) fn remaining_secs(&self) -> Result<u64, String> {
        let left = (self.window.end_ms - self.effective_ms()?) / 1000;
        if left == 0 { return Err(EXPIRED.into()); }
        Ok(left)
    }
}

#[cfg(test)]
mod tests;
