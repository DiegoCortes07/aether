//! One-shot launch failure bookkeeping. Only failures that prove Codex was not
//! spawned can end a running attempt here; post-spawn uncertainty stays intact.

#[cfg(test)]
mod tests;

use super::{write_status, AgentNode, AgentPolicy};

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
    if status.state == "running" {
        status.state = "ended".into();
        status.reason = Some("agent_failed".into());
        status.exit_code = None;
        status.quota_until_ms = None;
        write_status(&node.run_dir(run, attempt), &status)
            .map_err(|_| "agent failure state unavailable")?;
    }
    drop(guard);
    Err("agent failed before Codex process creation".into())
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
