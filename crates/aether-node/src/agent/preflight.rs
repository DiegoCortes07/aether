//! Closed, non-launching readiness observations for a proposed agent task.

#[cfg(test)]
mod tests;

use super::{AgentNode, ProjectPolicy};
use crate::Backend;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Query {
    pub run: String,
    pub attempt: u32,
    pub epoch: u64,
    pub project: String,
    pub source_sha: String,
    pub session_alias: String,
    pub codex_version: String,
    pub model: String,
    pub profile: String,
}

impl Query {
    pub(super) fn validate(&self, machine: &str, alias: &str, version: &str, model: &str, allowed: bool) -> Result<(), &'static str> {
        if !super::valid_run(&self.run) || self.attempt != 1 || self.epoch != 1
            || !super::lower_hex(&self.project, 64) || !super::lower_hex(&self.source_sha, 40)
        { return Err("invalid_identity"); }
        if !allowed { return Err("project_not_allowed"); }
        if !super::machine_id(machine) || self.session_alias != alias || self.codex_version != version || self.model != model {
            return Err("agent_profile_changed");
        }
        Ok(())
    }
}

#[derive(Serialize)]
struct ResultBody<'a> {
    run: &'a str,
    attempt: u32,
    epoch: u64,
    machine: &'a str,
    project: &'a str,
    source_sha: &'a str,
    session_alias: &'a str,
    codex_version: &'a str,
    model: &'a str,
    #[serde(skip_serializing_if = "is_codex")]
    profile: &'a str,
    systemd: bool,
    /// Whether the proposed agent, whichever it is, answers with the approved version.
    codex: bool,
    source: bool,
    busy: bool,
}

pub(super) fn inspect(node: &AgentNode, query: &Query) -> Result<Value, &'static str> {
    let project = node.policy.projects.get(&query.project);
    let program = node.policy.program(&query.profile).ok_or("agent_preflight_rejected")?;
    // Without a version approved in the policy, the one proposed is compared with the installed one below.
    query.validate(&node.policy.machine, &program.session_alias, program.version.as_deref().unwrap_or(&query.codex_version),
        &program.model, project.is_some()).map_err(|_| "agent_preflight_rejected")?;
    let Some(project) = project else { return Err("agent_preflight_rejected"); };

    // Each check is read-only. Internal diagnostics are deliberately collapsed
    // to booleans so paths and provider output never become protocol data.
    let systemd = super::agent_systemd_persistent();
    let codex = super::installed_version(&query.profile, &program).is_some_and(|version| version == query.codex_version);
    let source = source_ready(node, project, query);
    let busy = match node.guard() {
        Ok(_guard) => node.unresolved_exists(),
        Err(_) => true,
    };
    let body = ResultBody {
        run: &query.run, attempt: query.attempt, epoch: query.epoch,
        machine: &node.policy.machine, project: &query.project, source_sha: &query.source_sha,
        session_alias: &query.session_alias, codex_version: &query.codex_version, model: &query.model, profile: &query.profile,
        systemd, codex, source, busy,
    };
    serde_json::to_value(body).map_err(|_| "agent_preflight_unavailable")
}

fn is_codex(profile: &&str) -> bool { *profile == aether_run::agent::PROFILE_CODEX }

fn source_ready(node: &AgentNode, project: &ProjectPolicy, query: &Query) -> bool {
    let Ok(source) = super::super::incoming::source_for(&node.root, &project.source_bare,
        &query.project, &query.source_sha, &node.policy.machine, "agent", project.allow_import) else { return false; };
    super::SystemdBackend.validate_source(&source, &query.source_sha).is_ok()
        && super::super::checkout::inspect_object_files(&source, super::MAX_LOG_BYTES).is_ok()
}
