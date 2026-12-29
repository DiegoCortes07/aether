//! Closed, non-launching observations for a proposed fixed build recipe.

#[cfg(test)]
mod tests;

/// Collapse internal probe diagnostics into the public, deliberately lossy status vocabulary.
/// Diagnostics can contain machine-specific paths and must never become protocol data.
pub(super) fn environment_status(recipe: &str, result: Result<(), String>) -> &'static str {
    let Err(reason) = result else { return "ok" };
    if matches!(recipe, "full" | aether_run::deliver::RECIPE) && reason.contains("protected /usr/local/bin/aether-node") {
        return "isolation_unavailable";
    }
    if reason.contains("missing fixed tool") || reason.contains("tool version unavailable") {
        return "tool_missing";
    }
    if reason.contains("toolchain fingerprint is missing") {
        return "cache_unavailable";
    }
    if reason.contains("toolchain fingerprint") || reason.contains("observed toolchain changed") {
        return "toolchain_changed";
    }
    if reason.contains("offline") || reason.contains("cache") {
        return "cache_unavailable";
    }
    "unknown"
}

/// Common admission checks: neither a probe nor a launch can ask the backend
/// to inspect a project or a recipe outside the account's closed policy.
pub(super) fn inspect<'a>(
    config: &'a super::Config, run_id: &str, attempt: u32, epoch: u64, spec_sha: &str, spec: &str,
) -> Result<(super::Run, &'a super::ProjectPolicy, &'static str), String> {
    let run = validate_spec(&config.machine, run_id, attempt, epoch, spec_sha, spec)?;
    let project = config.projects.get(&run.project).ok_or("project_not_allowed")?;
    let recipe = super::fixed_recipe(&run, project)?;
    Ok((run, project, recipe))
}

// Recheck the admitted contract without consulting mutable project grants.
// This alone never authorizes a launch or access to an existing attempt.
pub(super) fn validate_spec(
    machine: &str, run_id: &str, attempt: u32, epoch: u64, spec_sha: &str, spec: &str,
) -> Result<super::Run, String> {
    use super::{Desired, Effects, Run, RunState};
    if !super::valid_run_id(run_id) || attempt == 0 || epoch == 0 || !super::lower_hex(spec_sha, 64) {
        return Err("invalid_identity".into());
    }
    if super::sha256(spec.as_bytes()) != spec_sha { return Err("spec_digest_mismatch".into()); }
    let run: Run = serde_json::from_str(spec).map_err(|_| "invalid_spec")?;
    if run.validate().is_err() || run.id != run_id || run.epoch != epoch
        || run.state != RunState::Waiting || run.desired != Desired::Run
        || attempt != 1 || !run.attempts.is_empty() || run.destination != machine {
        return Err("invalid_run_state".into());
    }
    if run.permit.effects != Effects::None || run.recipe.effects != Effects::None
        || run.permit.retries.infrastructure != 0 || run.permit.retries.code != 0
        || run.recipe.retry.infrastructure != 0 || run.recipe.retry.code != 0
        || run.recipe.recheck.is_some() || !run.recipe.outputs.is_empty()
        || !super::idle_limit_allowed(&run.recipe, &run.permit)
        || run.recipe.limits.recheck_secs.is_some() || run.permit.limits.recheck_secs.is_some() {
        return Err("node_disallows_retries_effects_and_unsupported_limits".into());
    }
    Ok(run)
}
