//! One-shot launch failure bookkeeping. Only failures that prove the agent was not
//! spawned can end a running attempt here; post-spawn uncertainty stays intact.

#[cfg(test)]
mod tests;

use super::{write_status, AgentNode, AgentPolicy};

/// A summary of 4096 bytes in the JSON message of Antigravity.
const MAX_INPUT_BYTES: usize = 6 * aether_run::agent::MAX_SUMMARY_BYTES + 128;

/// The Linux child receives its input in one write to a fresh, empty pipe, which
/// holds 64 KiB: an approved summary fits even when every character is escaped.
/// Never block the worker (or hold the cancellation fence) waiting for the agent
/// to consume input. A short write cannot be replayed safely.
pub(super) fn deliver(
    mut sink: impl std::io::Write + std::os::unix::io::AsRawFd,
    summary: &[u8],
) -> Result<(), ()> {
    if summary.is_empty() || summary.len() > MAX_INPUT_BYTES {
        return Err(());
    }
    crate::control::nonblocking(&sink)?;
    if sink.write(summary).map_err(|_| ())? != summary.len() { return Err(()); }
    sink.flush().map_err(|_| ())
}

/// Deadline-first polling keeps the process wait interruptible by the sealed
/// clock. The poll closure must be nonblocking; tests inject all three steps.
pub(super) fn supervise<T>(
    mut in_time: impl FnMut() -> bool,
    mut poll: impl FnMut() -> Result<Option<T>, ()>,
    mut pause: impl FnMut(),
) -> Result<T, ()> {
    loop {
        if !in_time() { return Err(()); }
        if let Some(value) = poll()? {
            return if in_time() { Ok(value) } else { Err(()) };
        }
        pause();
    }
}

pub(super) fn policy_matches(approved: &AgentPolicy, current: &AgentPolicy) -> bool {
    approved == current
}

pub(super) fn fail_before_spawn(
    node: &AgentNode,
    run: &str,
    attempt: u32,
    epoch: u64,
    digest: &str,
) -> Result<i32, String> {
    if !super::valid_identity(run, attempt, epoch, digest) {
        return Err("invalid agent attempt identity".into());
    }
    let guard = node.guard().map_err(|_| "agent state busy before launch")?;
    let (mut status, _) = node.checked(run, Some(digest), false)
        .map_err(|_| "agent identity changed before launch")?;
    if status.state == "running" || status.state == "accepted" {
        status.state = "ended".into();
        status.reason = Some("agent_failed".into());
        status.exit_code = None;
        status.quota_until_ms = None;
        write_status(&node.run_dir(run, attempt), &status)
            .map_err(|_| "agent failure state unavailable")?;
    }
    drop(guard);
    Err("agent failed before process creation".into())
}

/// A child exists or may have exited, but no authoritative completion was
/// observed. Validate identity while leaving state untouched.
pub(super) fn post_spawn_uncertain(
    node: &AgentNode,
    run: &str,
    attempt: u32,
    epoch: u64,
    digest: &str,
) -> Result<i32, String> {
    if !super::valid_identity(run, attempt, epoch, digest) {
        return Err("invalid agent attempt identity".into());
    }
    let _guard = node.guard().map_err(|_| "agent state busy after launch")?;
    let _ = node.checked(run, Some(digest), false)
        .map_err(|_| "agent identity changed after launch")?;
    Err("agent process outcome uncertain".into())
}
