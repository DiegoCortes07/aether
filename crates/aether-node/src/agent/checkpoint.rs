//! Explicit, non-success quota checkpoint. It never resumes or replaces a Codex session.
use super::{result, state::write_status, AgentNode, StatusRecord};
use crate::UnitState;
use aether_run::bundle::Bundle;
use serde_json::Value;

const FAILURE: &str = "agent checkpoint unavailable or unsafe";

pub(super) fn suspend(
    node: &AgentNode, run: &str, attempt: u32, epoch: u64, spec_sha: &str, exit_code: i32,
) -> Result<StatusRecord, String> {
    suspend_with_probe(node, run, attempt, epoch, spec_sha, exit_code, crate::systemd_state)
}

pub(super) fn suspend_with_probe(
    node: &AgentNode, run: &str, attempt: u32, epoch: u64, spec_sha: &str, exit_code: i32,
    probe: impl FnOnce(&str) -> Result<UnitState, String>,
) -> Result<StatusRecord, String> {
    if !super::valid_identity(run, attempt, epoch, spec_sha) || !(1..=255).contains(&exit_code) {
        return Err(FAILURE.into());
    }
    // Serialize seals without holding the service lock over systemd, Git or pack reads.
    let _seal = crate::worker_lock(&node.root.join("agent-seal.lock"))?;
    let (status, spec) = {
        let _guard = node.guard()?;
        node.checked(run, Some(spec_sha), false)?
    };
    let run_dir = node.run_dir(run, attempt);
    if is_suspended(&status, run, attempt, epoch, spec_sha, exit_code) {
        result::load_frozen(&run_dir.join("checkpoint"), &spec, spec_sha)?;
        return Ok(status);
    }
    ensure_waiting(&status, run, attempt, epoch, spec_sha, exit_code)?;
    let unit = super::unit_name(run, attempt);
    if !matches!(probe(&unit), Ok(UnitState::Inactive)) { return Err(FAILURE.into()); }
    {
        let _guard = node.guard()?;
        let (latest, _) = node.checked(run, Some(spec_sha), false)?;
        ensure_waiting(&latest, run, attempt, epoch, spec_sha, exit_code)?;
    }
    result::freeze(node, &spec, spec_sha, result::Seal::Quota)?;

    // Cancellation or any changed state while sealing wins; a sealed but unoffered
    // orphan is deliberately not eligible for transfer.
    let _guard = node.guard()?;
    let (mut latest, latest_spec) = node.checked(run, Some(spec_sha), false)?;
    if latest_spec != spec { return Err(FAILURE.into()); }
    ensure_waiting(&latest, run, attempt, epoch, spec_sha, exit_code)?;
    latest.state = "suspended".into();
    latest.reason = Some("quota_checkpoint".into());
    write_status(&run_dir, &latest)?;
    Ok(latest)
}

fn ensure_waiting(status: &StatusRecord, run: &str, attempt: u32, epoch: u64, spec_sha: &str, exit_code: i32) -> Result<(), String> {
    if status.run != run || status.attempt != attempt || status.epoch != epoch || status.spec_sha != spec_sha
        || status.state != "waiting" || status.reason.as_deref() != Some("quota") || status.exit_code != Some(exit_code) {
        return Err(FAILURE.into());
    }
    Ok(())
}

fn is_suspended(status: &StatusRecord, run: &str, attempt: u32, epoch: u64, spec_sha: &str, exit_code: i32) -> bool {
    status.run == run && status.attempt == attempt && status.epoch == epoch && status.spec_sha == spec_sha
        && status.state == "suspended" && status.reason.as_deref() == Some("quota_checkpoint")
        && status.exit_code == Some(exit_code)
}

pub(super) fn offer(node: &AgentNode, run: &str, attempt: u32, epoch: u64, spec_sha: &str) -> Result<Bundle, String> {
    if !super::valid_identity(run, attempt, epoch, spec_sha) { return Err(FAILURE.into()); }
    let spec = suspended_spec(node, run, spec_sha)?;
    result::load_frozen(&node.run_dir(run, attempt).join("checkpoint"), &spec, spec_sha).map(|(bundle, _)| bundle)
}

pub(super) fn chunk(
    node: &AgentNode, run: &str, attempt: u32, epoch: u64, spec_sha: &str, digest: &str, offset: u64,
) -> Result<Value, String> {
    if !super::valid_identity(run, attempt, epoch, spec_sha) { return Err(FAILURE.into()); }
    let spec = suspended_spec(node, run, spec_sha)?;
    result::frozen_chunk(&node.run_dir(run, attempt).join("checkpoint"), &spec, spec_sha, digest, offset)
}

fn suspended_spec(node: &AgentNode, run: &str, spec_sha: &str) -> Result<aether_run::agent::AgentSpec, String> {
    let _guard = node.guard()?;
    let (status, spec) = node.checked(run, Some(spec_sha), false)?;
    if status.state != "suspended" || status.reason.as_deref() != Some("quota_checkpoint")
        || !matches!(status.exit_code, Some(1..=255)) {
        return Err(FAILURE.into());
    }
    Ok(spec)
}

#[cfg(test)]
mod tests;
