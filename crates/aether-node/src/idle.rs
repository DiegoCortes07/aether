//! Conservative inactivity accounting for fixed build child units.
use std::time::Duration;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Decision { Observe, TimedOut }

/// A clean systemd-run exit can also result from a requested stop. Once a
/// stop was sent, an ambiguous acknowledgement is never a successful run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Stop { NotSent, Confirmed, Unknown }

impl Stop {
    pub(super) fn conclude(self, status: std::process::ExitStatus) -> Result<super::RecipeOutcome, String> {
        match self {
            Stop::NotSent => Ok(super::RecipeOutcome::Exited(status)),
            Stop::Confirmed => Ok(super::RecipeOutcome::IdleTimedOut),
            Stop::Unknown => Err("child stop could not be confirmed".into()),
        }
    }
}

/// Uses only positive output and exact-unit CPU samples. Any unknown sample
/// starts a fresh observation window instead of converting uncertainty to idle.
pub(super) struct IdleTracker {
    threshold_secs: u64,
    baseline: Option<(u64, u64)>,
    last_activity: Option<u64>,
}

impl IdleTracker {
    pub(super) fn new(threshold_secs: u64) -> Self {
        Self { threshold_secs, baseline: None, last_activity: None }
    }

    pub(super) fn sample(&mut self, now_secs: u64, output_bytes: Option<u64>, cpu_nanos: Option<u64>) -> Decision {
        let (Some(output_bytes), Some(cpu_nanos)) = (output_bytes, cpu_nanos) else {
            self.baseline = None;
            self.last_activity = Some(now_secs);
            return Decision::Observe;
        };
        let Some((previous_output, previous_cpu)) = self.baseline else {
            self.baseline = Some((output_bytes, cpu_nanos));
            self.last_activity = Some(now_secs);
            return Decision::Observe;
        };
        if output_bytes < previous_output || cpu_nanos < previous_cpu {
            self.baseline = Some((output_bytes, cpu_nanos));
            self.last_activity = Some(now_secs);
            return Decision::Observe;
        }
        self.baseline = Some((output_bytes, cpu_nanos));
        if output_bytes > previous_output || cpu_nanos > previous_cpu {
            self.last_activity = Some(now_secs);
            return Decision::Observe;
        }
        if self.last_activity.is_some_and(|at| now_secs.saturating_sub(at) >= self.threshold_secs) {
            Decision::TimedOut
        } else {
            Decision::Observe
        }
    }
}

/// Count all drained bytes, even when the persisted log has no room left.
pub(super) fn account_output(total: &mut u64, remaining: &mut u64, bytes: usize) -> usize {
    *total = total.saturating_add(bytes as u64);
    let captured = (bytes as u64).min(*remaining) as usize;
    *remaining -= captured as u64;
    captured
}

/// Returns `None` for an incomplete, duplicate, failed, or inactive sample.
pub(super) fn parse_cpu_sample(stdout: &[u8]) -> Option<u64> {
    let text = std::str::from_utf8(stdout).ok()?;
    let mut accounting = None;
    let mut cpu = None;
    let mut active = None;
    for line in text.lines() {
        let (key, value) = line.split_once('=')?;
        match key {
            "CPUAccounting" if accounting.is_none() => accounting = Some(value == "yes"),
            "CPUUsageNSec" if cpu.is_none() => {
                let nanos = value.parse::<u64>().ok()?;
                if nanos == u64::MAX || nanos.to_string() != value { return None; }
                cpu = Some(nanos);
            }
            "ActiveState" if active.is_none() => active = Some(value == "active"),
            _ => return None,
        }
    }
    if accounting == Some(true) && active == Some(true) { cpu } else { None }
}

/// Reads accounting for one fixed unit through the node's bounded control runner.
pub(super) fn cpu_sample(unit: &str) -> Option<u64> {
    if unit.is_empty() || !unit.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b)) { return None; }
    let home = super::home_dir();
    let runtime = super::runtime_dir();
    let output = super::control::run(
        std::path::Path::new("/usr/bin/systemctl"),
        &["--user", "show", "--property=CPUAccounting", "--property=CPUUsageNSec", "--property=ActiveState", unit],
        &[("PATH", "/usr/bin:/bin"), ("HOME", home.as_str()), ("XDG_RUNTIME_DIR", runtime.as_str())],
        Duration::from_secs(5), 512,
    ).ok()?;
    if !output.status.success() { return None; }
    parse_cpu_sample(&output.stdout)
}
