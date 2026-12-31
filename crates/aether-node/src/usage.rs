//! What this machine has and how much of it is in use now. It only reads, and it never asks the agents, so it answers
//! in well under a second even while they work.
use super::{budget, clock_ms, power, readiness};
use aether_run::usage::Usage;
use serde_json::{json, Value};
use std::{fs, path::Path, thread, time::Duration};

#[cfg(test)]
mod tests;

/// Between the two readings that tell how busy the processors are.
const WINDOW: Duration = Duration::from_millis(300);
const MIB: u64 = 1024 * 1024;
const OS_CHARS: usize = 60;

pub(crate) fn reply(rid: u64, machine: &str, root: &Path) -> Value {
    let mut result = json!(measure(root));
    result["machine"] = json!(machine);
    json!({"rid":rid,"ok":true,"result":result})
}

/// `root` is where the account keeps its work: that volume is the one that fills up.
fn measure(root: &Path) -> Usage {
    let read = |path: &str| fs::read_to_string(path).unwrap_or_default();
    let before = ticks(&read("/proc/stat"));
    thread::sleep(WINDOW);
    let stat = read("/proc/stat");
    let memory = read("/proc/meminfo");
    let volume = readiness::volume(root);
    Usage {
        os: os_name(&read("/etc/os-release")),
        cpus: cpus(&stat),
        cpu_percent: before.zip(ticks(&stat)).and_then(|(before, after)| busy(before, after)),
        memory_mib: mib(&memory, "MemTotal"),
        memory_free_mib: mib(&memory, "MemAvailable"),
        disk_mib: volume.map(|(size, _)| size / MIB),
        disk_free_mib: volume.map(|(_, free)| free / MIB),
        up_ms: budget::boot_ms().ok(),
        stops_ms: clock_ms().and_then(power::stops_ms),
    }.checked()
}

/// Busy time and whole time of all the processors since the start.
fn ticks(stat: &str) -> Option<(u64, u64)> {
    // user, nice, system, idle, iowait, irq, softirq and steal. What follows is already counted in the first two.
    let times = stat.lines().find_map(|line| line.strip_prefix("cpu "))?
        .split_whitespace().take(8).map(|n| n.parse().ok()).collect::<Option<Vec<u64>>>()?;
    let resting = times.get(3)?.checked_add(*times.get(4)?)?;
    let whole = times.iter().try_fold(0u64, |sum, n| sum.checked_add(*n))?;
    Some((whole.checked_sub(resting)?, whole))
}

fn busy(before: (u64, u64), after: (u64, u64)) -> Option<u64> {
    let (busy, whole) = (after.0.checked_sub(before.0)?, after.1.checked_sub(before.1)?);
    busy.checked_mul(100)?.checked_add(whole / 2)?.checked_div(whole)
}

fn cpus(stat: &str) -> Option<u64> {
    let found = stat.lines().filter(|line| line.strip_prefix("cpu").is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))).count();
    u64::try_from(found).ok()
}

fn mib(meminfo: &str, name: &str) -> Option<u64> {
    let kib: u64 = meminfo.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))?.split_whitespace().next()?.parse().ok()?;
    Some(kib / 1024)
}

fn os_name(release: &str) -> Option<String> {
    let name = release.lines().find_map(|line| line.strip_prefix("PRETTY_NAME="))?.trim().trim_matches(['"', '\'']);
    let name: String = name.chars().filter(|c| !c.is_control()).take(OS_CHARS).collect();
    (!name.is_empty()).then_some(name)
}
