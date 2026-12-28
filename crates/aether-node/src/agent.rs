//! Separate, trusted-user Codex agent supervisor and v1 SSH protocol.
//!
//! This module has its own policy and state roots. It never imports the build
//! policy, reads a Codex session file, or resumes an existing conversation.

mod result;
mod checkpoint;
mod events;
mod launch;
mod state;
#[cfg(test)]
mod tests;
use state::{StatusRecord, valid_identity, write_status};
use crate::{
    budget::{Budget, Origin},
    private_state::read_private,
};
use aether_run::{agent::AgentSpec, sha256, Approval};
use super::{control, Backend, SystemdBackend};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const MAX_AGENT_BYTES: usize = 128 * 1024;
const MAX_LOG_BYTES: u64 = 64 * 1024 * 1024;
const VERSION: u8 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProjectPolicy {
    /// A pre-provisioned local bare repository. No remote is fetched by the node.
    pub source_bare: PathBuf,
    /// Uploaded objects are isolated per role and project; opt in separately.
    #[serde(default, skip_serializing_if = "super::disabled")]
    pub allow_import: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentPolicy {
    pub version: u8,
    pub machine: String,
    /// An operator-chosen display label only; it is not a Codex session id.
    pub session_alias: String,
    /// Exact version text approved by the operator during manual provisioning.
    pub codex_version: String,
    pub codex_path: PathBuf,
    pub codex_home: Option<PathBuf>,
    pub model: String,
    /// Explicitly required: Codex needs its approved model service network.
    pub network: bool,
    /// Always false in this role; API-key billing is not permitted.
    pub spending: bool,
    pub projects: BTreeMap<String, ProjectPolicy>,
}

impl AgentPolicy {
    pub fn validate(&self) -> Result<(), String> {
        if self.version != VERSION { return Err("unsupported agent policy version".into()); }
        if !machine_id(&self.machine) { return Err("invalid agent machine id".into()); }
        if !label(&self.session_alias) { return Err("session_alias must be an operator label, not a session path or id".into()); }
        if !safe_text(&self.codex_version, 128) || self.codex_version.is_empty() { return Err("codex_version must be exact nonempty version text".into()); }
        if !self.codex_path.is_absolute() { return Err("codex_path must be absolute".into()); }
        if self.codex_home.as_ref().is_some_and(|p| !p.is_absolute()) { return Err("codex_home must be absolute".into()); }
        if !safe_text(&self.model, 128) || self.model.is_empty() { return Err("model must be explicit".into()); }
        if !self.network || self.spending { return Err("agent policy requires network=true and spending=false".into()); }
        if self.projects.is_empty() || self.projects.len() > 128 { return Err("agent policy must allow 1 to 128 projects".into()); }
        for (id, project) in &self.projects {
            if !lower_hex(id, 64) || !project.source_bare.is_absolute() { return Err("invalid agent project policy".into()); }
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "op", deny_unknown_fields)]
enum Request {
    #[serde(rename = "hello")]
    Hello { v: u8, rid: u64 },
    #[serde(rename = "probe")]
    Probe { v: u8, rid: u64 },
    #[serde(rename = "put")]
    Put { v: u8, rid: u64, upload: super::incoming::Upload },
    #[serde(rename = "agent_start")]
    Start { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String, spec: String, approval: Approval, session_alias: String, codex_version: String, model: String },
    #[serde(rename = "agent_status")]
    Status { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String },
    #[serde(rename = "agent_events")]
    Events { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String, after: u64 },
    #[serde(rename = "agent_result")]
    ResultOffer { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String },
    #[serde(rename = "agent_recv")]
    ResultChunk { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String, sha256: String, offset: u64 },
    #[serde(rename = "agent_suspend")]
    Suspend { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String, exit_code: i32 },
    #[serde(rename = "agent_checkpoint")]
    CheckpointOffer { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String },
    #[serde(rename = "agent_checkpoint_recv")]
    CheckpointChunk { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String, sha256: String, offset: u64 },
    #[serde(rename = "agent_cancel")]
    Cancel { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String },
}

impl Request {
    fn rid(&self) -> u64 { match self { Self::Hello { rid, .. } | Self::Probe { rid, .. } | Self::Start { rid, .. } | Self::Status { rid, .. } | Self::Put { rid, .. } | Self::Cancel { rid, .. }
        | Self::ResultOffer { rid, .. } | Self::ResultChunk { rid, .. } | Self::Events { rid, .. }
        | Self::Suspend { rid, .. } | Self::CheckpointOffer { rid, .. } | Self::CheckpointChunk { rid, .. } => *rid } }
    fn version(&self) -> u8 { match self { Self::Hello { v, .. } | Self::Probe { v, .. } | Self::Start { v, .. } | Self::Status { v, .. } | Self::Put { v, .. } | Self::Cancel { v, .. }
        | Self::ResultOffer { v, .. } | Self::ResultChunk { v, .. } | Self::Events { v, .. }
        | Self::Suspend { v, .. } | Self::CheckpointOffer { v, .. } | Self::CheckpointChunk { v, .. } => *v } }
}

struct AgentNode {
    policy: AgentPolicy,
    root: PathBuf,
    read_boot: fn() -> Result<String, String>,
}

impl AgentNode {
    fn new(policy: AgentPolicy, root: PathBuf) -> Result<Self, String> {
        policy.validate()?;
        if unsafe { libc::geteuid() } == 0 { return Err("the agent role cannot run as root".into()); }
        ensure_private_dir(&root)?;
        ensure_private_dir(&root.join("runs"))?;
        ensure_private_dir(&root.join("cancelled"))?;
        Ok(Self { policy, root, read_boot: super::kernel_boot_identity })
    }

    #[cfg(test)]
    fn fixture(policy: AgentPolicy, root: PathBuf) -> Self {
        Self { policy, root, read_boot: || Ok("d".repeat(32)) }
    }

    #[cfg(test)]
    fn handle(&self, request: Request) -> Value {
        self.handle_with_origin(request, None)
    }

    fn handle_with_origin(&self, request: Request, origin: Option<Origin>) -> Value {
        let rid = request.rid();
        if request.version() != VERSION {
            return failure(rid, "denied", "unsupported_version");
        }
        match request {
            Request::Put { upload, .. } => {
                let Some(policy) = self.policy.projects.get(&upload.project).filter(|p| p.allow_import) else {
                    return failure(rid, "denied", "import_not_allowed");
                };
                match super::incoming::accept(&self.root, &policy.source_bare, &self.policy.machine, "agent", &upload, now_ms()) {
                    Ok(result) => json!({"rid":rid,"ok":true,"result":result}),
                    Err(_) => failure(rid, "denied", "import_rejected"),
                }
            }
            Request::Hello { .. } => match super::remote_facts(&self.root, true, (self.read_boot)()) {
                Ok((state_id, boot_id, now_ms)) => json!({
                    "rid": rid, "ok": true,
                    "result": {
                        "use": 1, "min": 1, "max": 1, "machine": self.policy.machine,
                        "state_id": state_id, "boot_id": boot_id, "now_ms": now_ms,
                        "caps": ["hello", "probe", "agent_start", "agent_status", "agent_cancel", "agent_result", "agent_recv", "agent_suspend", "agent_checkpoint", "agent_checkpoint_recv", "put"]
                    }
                }),
                Err(_) => failure(rid, "denied", "state_changed"),
            },
            Request::Probe { .. } => {
                if !codex_version_matches(&self.policy) {
                    return failure(rid, "denied", "codex_version_mismatch");
                }
                if !Path::new("/usr/bin/git").is_file() || std::env::current_exe().is_err() {
                    return failure(rid, "denied", "required_tool_unavailable");
                }
                let Ok((state_id, boot_id, now_ms)) = super::remote_facts(&self.root, false, (self.read_boot)()) else {
                    return failure(rid, "denied", "state_changed");
                };
                json!({
                    "rid": rid,
                    "ok": true,
                    "result": {
                        "role": "agent",
                        "machine": self.policy.machine,
                        "projects": self.policy.projects.keys().collect::<Vec<_>>(),
                        "linux": cfg!(target_os = "linux"),
                        "arch": if cfg!(target_arch = "x86_64") { "x64" } else { std::env::consts::ARCH },
                        "systemd_persistent": agent_systemd_persistent(),
                        "memory_mib": super::memory_mib(),
                        "tools": ["aether-node", "codex", "git"],
                        "codex_version": self.policy.codex_version,
                        "session_alias": self.policy.session_alias,
                        "model": self.policy.model,
                        "network": self.policy.network,
                        "spending": self.policy.spending,
                        "state_id": state_id, "boot_id": boot_id, "now_ms": now_ms
                    }
                })
            },
            Request::Start {
                run,
                attempt,
                epoch,
                spec_sha,
                spec,
                approval,
                session_alias,
                codex_version,
                model,
                ..
            } => self.start(rid, run, attempt, epoch, spec_sha, spec, approval, session_alias, codex_version, model, origin),
            Request::Status { run, attempt, epoch, spec_sha, .. } => {
                self.status(rid, &run, attempt, epoch, &spec_sha)
            }
            Request::Events { run, attempt, epoch, spec_sha, after, .. } => {
                match events::read(self, &run, attempt, epoch, &spec_sha, after) {
                    Ok(result) => json!({"rid":rid,"ok":true,"result":result}),
                    Err(_) => failure(rid, "conflict", "agent_activity_unavailable"),
                }
            }
            Request::ResultOffer { run, attempt, epoch, spec_sha, .. } => {
                match result::offer(self, &run, attempt, epoch, &spec_sha) {
                    Ok(bundle) => json!({"ok":true,"rid":rid,"result":bundle}),
                    Err(_) => failure(rid, "denied", "agent_result_unavailable"),
                }
            }
            Request::ResultChunk { run, attempt, epoch, spec_sha, sha256, offset, .. } => {
                match result::chunk(self, &run, attempt, epoch, &spec_sha, &sha256, offset) {
                    Ok(chunk) => json!({"ok":true,"rid":rid,"result":chunk}),
                    Err(_) => failure(rid, "denied", "agent_result_unavailable"),
                }
            }
            Request::Suspend { run, attempt, epoch, spec_sha, exit_code, .. } => {
                match checkpoint::suspend(self, &run, attempt, epoch, &spec_sha, exit_code) {
                    Ok(status) => status_response(rid, status),
                    Err(_) => failure(rid, "denied", "agent_checkpoint_unavailable"),
                }
            }
            Request::CheckpointOffer { run, attempt, epoch, spec_sha, .. } => {
                match checkpoint::offer(self, &run, attempt, epoch, &spec_sha) {
                    Ok(bundle) => json!({"ok":true,"rid":rid,"result":bundle}),
                    Err(_) => failure(rid, "denied", "agent_checkpoint_unavailable"),
                }
            }
            Request::CheckpointChunk { run, attempt, epoch, spec_sha, sha256, offset, .. } => {
                match checkpoint::chunk(self, &run, attempt, epoch, &spec_sha, &sha256, offset) {
                    Ok(chunk) => json!({"ok":true,"rid":rid,"result":chunk}),
                    Err(_) => failure(rid, "denied", "agent_checkpoint_unavailable"),
                }
            }
            Request::Cancel { run, attempt, epoch, spec_sha, .. } => {
                self.cancel(rid, &run, attempt, epoch, &spec_sha)
            }
        }
    }

    // Replays return the exact saved attempt, even if the worker is busy or
    // the start acknowledgement was lost. No duplicate can recreate a unit.
    fn existing(&self, rid: u64, run: &str, digest: &str) -> Option<Value> {
        match self.fence(run, digest, false) {
            Ok(Some(status)) => return Some(status_response(rid, status)),
            Err(_) => return Some(failure(rid, "conflict", "cancel_fence_mismatch")),
            Ok(None) => {}
        }
        if matches!(self.root.join("runs").join(run).try_exists(), Ok(false)) { return None; }
        Some(match self.checked(run, Some(digest), false) {
            Ok((status, _)) => status_response(rid, status),
            Err(_) => failure(rid, "conflict", "attempt_identity_mismatch"),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn start(&self, rid: u64, run: String, attempt: u32, epoch: u64, digest: String,
        frozen: String, approval: Approval, session_alias: String, codex_version: String, model: String,
        origin: Option<Origin>) -> Value
    {
        if !valid_identity(&run, attempt, epoch, &digest) || sha256(frozen.as_bytes()) != digest {
            return failure(rid, "denied", "invalid_identity_or_digest");
        }
        if session_alias != self.policy.session_alias || codex_version != self.policy.codex_version
            || model != self.policy.model
        {
            return failure(rid, "denied", "agent_profile_changed");
        }
        let Ok(spec) = AgentSpec::parse(frozen.as_bytes()) else {
            return failure(rid, "denied", "invalid_agent_spec");
        };
        if spec.run.id != run || spec.run.destination != self.policy.machine {
            return failure(rid, "denied", "agent_identity_mismatch");
        }
        let Some(project) = self.policy.projects.get(&spec.run.project) else {
            return failure(rid, "denied", "project_not_allowed");
        };
        {
            let Ok(_guard) = self.guard() else { return failure(rid, "error", "state_busy"); };
            if let Some(result) = self.existing(rid, &run, &digest) { return result; }
        }
        let Ok(binding) = spec.approval_binding() else {
            return failure(rid, "denied", "invalid_approval_binding");
        };
        let boot = match (self.read_boot)() {
            Ok(boot) => boot,
            Err(_) => return failure(rid, "denied", "clock_doubtful"),
        };
        let budget = match Budget::issue(origin, &spec.run, attempt, &digest, &boot) {
            Ok(budget) => budget,
            Err(reason) => return failure(rid, "denied", crate::budget::denial(&reason)),
        };
        let approved_at = match budget.effective_ms() {
            Ok(now) => now,
            Err(reason) => return failure(rid, "denied", crate::budget::denial(&reason)),
        };
        if !approval.matches(frozen.as_bytes(), &binding, approved_at) {
            return failure(rid, "denied", "approval_missing_mismatched_or_expired");
        }
        if !agent_systemd_persistent() || !codex_version_matches(&self.policy) {
            return failure(rid, "denied", "agent_unavailable");
        }
        let Ok(source) = super::incoming::source_for(&self.root, &project.source_bare, &spec.run.project,
            &spec.run.source_sha, &self.policy.machine, "agent", project.allow_import) else {
            return failure(rid, "denied", "commit_not_available_locally");
        };
        if SystemdBackend.validate_source(&source, &spec.run.source_sha).is_err() {
            return failure(rid, "denied", "commit_not_available_locally");
        }
        let Ok(exe) = std::env::current_exe() else {
            return failure(rid, "error", "node_executable_unavailable");
        };
        let Ok(guard) = self.guard() else { return failure(rid, "error", "state_busy"); };
        if let Some(result) = self.existing(rid, &run, &digest) { return result; }
        if self.unresolved_exists() { return failure(rid, "refused", "agent_worker_busy"); }
        let now = match budget.effective_ms() { Ok(now) => now, Err(reason) => return failure(rid, "denied", crate::budget::denial(&reason)) };
        if !approval.matches(frozen.as_bytes(), &binding, now) {
            return failure(rid, "denied", "permit_expired");
        }
        let Ok(status) = self.publish_with_budget(&spec, attempt, &frozen, &approval, &budget) else {
            return failure(rid, "error", "attempt_publish_uncertain");
        };
        drop(guard);
        let seconds = match budget.remaining_secs() {
            Ok(seconds) => seconds,
            Err(_) => {
                let _ = launch::fail_before_spawn(self, &run, attempt, epoch, &digest);
                return failure(rid, "denied", "permit_expired");
            }
        };
        if start_unit(&unit_name(&run, attempt), seconds, &exe, &run, attempt, epoch).is_err() {
            // A timeout can race a successful start. Do not overwrite newer durable state.
            let mut status = status;
            status.state = "uncertain".into();
            status.reason = Some("launch_uncertain".into());
            return status_response(rid, status);
        }
        status_response(rid, status)
    }

    fn status(&self, rid: u64, run: &str, attempt: u32, epoch: u64, digest: &str) -> Value {
        if !valid_identity(run, attempt, epoch, digest) {
            return failure(rid, "denied", "invalid_identity");
        }
        let Ok(guard) = self.guard() else { return failure(rid, "error", "state_busy"); };
        match self.fence(run, digest, false) {
            Ok(Some(saved)) => return status_response(rid, saved),
            Err(_) => return failure(rid, "conflict", "cancel_fence_mismatch"),
            Ok(None) => {}
        }
        let Ok((mut record, _)) = self.checked(run, Some(digest), false) else {
            return failure(rid, "conflict", "attempt_identity_mismatch");
        };
        drop(guard);
        if matches!(record.state.as_str(), "accepted" | "running" | "stopping") {
            match super::systemd_state(&unit_name(run, attempt)) {
                Ok(super::UnitState::Active) => {}
                Ok(super::UnitState::Inactive) if record.state == "stopping" => {
                    let Ok(_guard) = self.guard() else { return failure(rid, "error", "state_busy"); };
                    let Ok((mut latest, _)) = self.checked(run, Some(digest), false) else {
                        return failure(rid, "conflict", "attempt_identity_mismatch");
                    };
                    if latest.state == "stopping" {
                        latest.state = "ended".into();
                        latest.reason = Some("cancelled".into());
                        if write_status(&self.run_dir(run, 1), &latest).is_err() {
                            return failure(rid, "error", "cancel_state_unavailable");
                        }
                    }
                    return status_response(rid, latest);
                }
                Ok(super::UnitState::Inactive) | Err(_) => {
                    record.state = "uncertain".into();
                    record.reason = Some("worker_status_unavailable".into());
                }
            }
        }
        status_response(rid, record)
    }

    fn cancel(&self, rid: u64, run: &str, attempt: u32, epoch: u64, digest: &str) -> Value {
        if !valid_identity(run, attempt, epoch, digest) {
            return failure(rid, "denied", "invalid_identity");
        }
        let Ok(guard) = self.guard() else { return failure(rid, "error", "state_busy"); };
        if !self.run_dir(run, attempt).try_exists().unwrap_or(true) {
            return match self.fence(run, digest, true) {
                Ok(Some(saved)) => status_response(rid, saved),
                _ => failure(rid, "error", "cancel_state_unavailable"),
            };
        }
        let Ok((mut record, _)) = self.checked(run, Some(digest), false) else {
            return failure(rid, "conflict", "attempt_identity_mismatch");
        };
        match record.state.as_str() {
            "ended" | "suspended" => return status_response(rid, record),
            "waiting" => stop_waiting_quota(&mut record),
            "accepted" => {
                // A worker must acquire this lock and persist running before any action.
                record.state = "ended".into();
                record.reason = Some("cancelled".into());
            }
            _ => record.state = "stopping".into(),
        }
        if write_status(&self.run_dir(run, attempt), &record).is_err() {
            return failure(rid, "error", "cancel_state_unavailable");
        }
        drop(guard);
        if record.state == "ended" { return status_response(rid, record); }
        let unit = unit_name(run, attempt);
        let _ = manager_command("/usr/bin/systemctl", &["--user", "stop", &unit], 10);
        // Only observed inactivity of the exact worker can close the attempt.
        self.status(rid, run, attempt, epoch, digest)
    }
}

/// Entrypoint for the trusted account's forced SSH command and fixed systemd worker.
/// `args` includes the first verb (`agent-serve` or `agent-exec`).
pub fn cli(args: &[String], input: impl Read, output: impl Write) -> i32 {
    match args {
        [verb] if verb == "agent-serve" => match load() {
            Ok((policy, root)) => match AgentNode::new(policy, root) {
                Ok(node) => serve(&node, input, output),
                Err(_) => 2,
            },
            Err(_) => serve_unavailable(input, output),
        },
        [verb, run_flag, run, attempt_flag, attempt, epoch_flag, epoch]
            if verb == "agent-exec" && run_flag == "--run" && attempt_flag == "--attempt" && epoch_flag == "--epoch" => {
                let (policy, root) = match load() { Ok(values) => values, Err(_) => return 2 };
                let attempt = match attempt.parse::<u32>() { Ok(value) if value == 1 => value, _ => return 2 };
                let epoch = match epoch.parse::<u64>() { Ok(value) if value > 0 => value, _ => return 2 };
                exec_attempt(policy, root, run, attempt, epoch).unwrap_or(2)
            }
        _ => 2,
    }
}

/// Handle a forced-command request after the v2 envelope and controller
/// registry have been checked by the outer gate. SSH authenticates the user.
pub(super) fn serve_gated<W: Write>(envelope: &super::gate::Envelope, op: &str, body: &[u8], output: &mut W) -> i32 {
    if serde_json::from_slice::<Request>(body).is_err() { return 2; }
    let origin = if op == "agent_start" {
        match Origin::capture(Some(envelope.sent_ms)) {
            Ok(origin) => Some(origin),
            Err(_) => {
                let response = failure(envelope.rid, "denied", "clock_doubtful");
                return if serde_json::to_writer(&mut *output, &response).is_ok()
                    && output.write_all(b"\n").is_ok() && output.flush().is_ok() { 0 } else { 2 };
            }
        }
    } else { None };
    let (policy, root) = match load() { Ok(values) => values, Err(_) => return 2 };
    let node = match AgentNode::new(policy, root) { Ok(node) => node, Err(_) => return 2 };
    if let Err(reason) = super::gate::authorize_state(&node.root, op, envelope.sent_ms, envelope.state_id.as_deref(), super::clock_ms()) {
        let response = failure(envelope.rid, "denied", reason);
        return if serde_json::to_writer(&mut *output, &response).is_ok() && output.write_all(b"\n").is_ok() && output.flush().is_ok() { 0 } else { 2 };
    }
    serve_with_origin(&node, std::io::Cursor::new(body), output, origin)
}

fn serve(node: &AgentNode, input: impl Read, mut output: impl Write) -> i32 {
    serve_with_origin(node, input, &mut output, None)
}

fn serve_with_origin(node: &AgentNode, input: impl Read, mut output: impl Write, mut origin: Option<Origin>) -> i32 {
    // One object per forced-command SSH session; the client closes stdin.
    let mut bytes = Vec::new();
    if input.take(super::MAX_REQUEST_BYTES as u64 + 1).read_to_end(&mut bytes).is_err() { return 2; }
    let response = if bytes.len() > super::MAX_REQUEST_BYTES {
        failure(0, "error", "request_too_large")
    } else {
        match serde_json::from_slice::<Request>(&bytes) {
            Ok(request) if bytes.len() <= MAX_AGENT_BYTES || matches!(&request, Request::Put { .. }) =>
                node.handle_with_origin(request, origin.take()),
            _ if bytes.len() > MAX_AGENT_BYTES => failure(0, "error", "request_too_large"),
            _ => failure(0, "error", "invalid_request"),
        }
    };
    if serde_json::to_writer(&mut output, &response).is_err()
        || output.write_all(b"\n").is_err() || output.flush().is_err()
    {
        return 2;
    }
    0
}

fn serve_unavailable(_input: impl Read, mut output: impl Write) -> i32 {
    let _ = serde_json::to_writer(&mut output, &failure(0, "error", "agent_policy_unavailable"));
    let _ = output.write_all(b"\n");
    let _ = output.flush();
    2
}

fn load() -> Result<(AgentPolicy, PathBuf), String> {
    if unsafe { libc::geteuid() } == 0 { return Err("the agent role cannot run as root".into()); }
    let home = PathBuf::from(std::env::var_os("HOME").ok_or("home unavailable")?);
    if home.parent() != Some(Path::new("/home"))
        || !home.as_os_str().as_encoded_bytes().iter().all(|c| c.is_ascii_alphanumeric() || b"/_.-".contains(c))
    {
        return Err("dedicated agent home required".into());
    }
    for path in [&home, &home.join(".config")] {
        let meta = fs::symlink_metadata(path).map_err(|_| "agent home unavailable")?;
        if !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o022 != 0 {
            return Err("unsafe agent home".into());
        }
    }
    if home.join(".config/aether-node").try_exists().unwrap_or(true)
        || home.join(".local/state/aether-node").try_exists().unwrap_or(true)
    {
        return Err("build and agent roles cannot share an account".into());
    }
    let config_dir = home.join(".config/aether-node-agent");
    let metadata = fs::symlink_metadata(&config_dir).map_err(|_| "agent policy directory unavailable")?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() || metadata.uid() != unsafe { libc::geteuid() } || metadata.mode() & 0o077 != 0 {
        return Err("unsafe agent policy directory".into());
    }
    let config_path = config_dir.join("policy.json");
    let metadata = fs::symlink_metadata(&config_path).map_err(|_| "agent policy unavailable")?;
    if !metadata.is_file() || metadata.file_type().is_symlink() || metadata.uid() != unsafe { libc::geteuid() } || metadata.mode() & 0o077 != 0 || metadata.len() > MAX_AGENT_BYTES as u64 {
        return Err("unsafe agent policy file".into());
    }
    let bytes = read_private(&config_path, MAX_AGENT_BYTES)
        .map_err(|error| match error {
            crate::private_state::ReadError::Unsafe | crate::private_state::ReadError::TooLarge => {
                "unsafe agent policy file"
            }
            crate::private_state::ReadError::Unavailable | crate::private_state::ReadError::Changed => {
                "agent policy unreadable"
            }
        })?;
    let text = String::from_utf8(bytes).map_err(|_| "agent policy unreadable")?;
    let policy: AgentPolicy = serde_json::from_str(&text).map_err(|_| "invalid agent policy")?;
    policy.validate()?;
    let local = home.join(".local");
    super::ensure_owned_dir(&local).map_err(|_| "agent state unavailable")?;
    let state = local.join("state");
    super::ensure_owned_dir(&state).map_err(|_| "agent state unavailable")?;
    let root = state.join("aether-node-agent");
    Ok((policy, root))
}

fn exec_attempt(policy: AgentPolicy, root: PathBuf, run: &str, attempt: u32, epoch: u64)
    -> Result<i32, String>
{
    if !valid_run(run) || attempt != 1 || epoch != 1 {
        return Err("invalid agent attempt identity".into());
    }
    let node = AgentNode::new(policy, root)?;
    let dir = node.run_dir(run, attempt);
    let checkout = dir.join("checkout");
    let guard = node.guard()?;
    let (mut status, spec) = node.checked(run, None, false)?;
    if status.state != "accepted" || checkout.try_exists().unwrap_or(true) {
        return Err("duplicate or stopped agent".into());
    }
    if node.checked(run, Some(&status.spec_sha), true).is_err() {
        drop(guard);
        return launch::fail_before_spawn(&node, run, attempt, epoch, &status.spec_sha);
    }
    let budget = (node.read_boot)().and_then(|boot| {
        Budget::load(&dir, &spec.run, attempt, &status.spec_sha, &boot)
    });
    let budget = match budget {
        Ok(value) if value.effective_ms().is_ok() => value,
        _ => {
            drop(guard);
            return launch::fail_before_spawn(&node, run, attempt, epoch, &status.spec_sha);
        }
    };
    status.state = "running".into();
    write_status(&dir, &status)?;
    drop(guard);
    // Failures in this preparation block all prove that the Codex task process
    // has not been created. The launcher can therefore close only a still-running
    // record, while preserving a concurrent stopping/ended cancellation state.
    let prepared = (|| -> Result<(PathBuf, Command), String> {
        let project = node.policy.projects.get(&spec.run.project).ok_or("agent project no longer allowed")?;
        let source = super::incoming::source_for(&node.root, &project.source_bare, &spec.run.project,
            &spec.run.source_sha, &node.policy.machine, "agent", project.allow_import)?;
        SystemdBackend.validate_source(&source, &spec.run.source_sha)?;
        ensure_private_dir(&checkout)?;
        SystemdBackend.materialize(&source, &spec.run.source_sha, &checkout)?;

        // No shell, resume/session selector, account material, SSH agent or API
        // key inherited from the initiating client. Auth stays on the trusted VM.
        let log_path = dir.join("agent.log");
        let log = OpenOptions::new().create_new(true).write(true).mode(0o600)
            .open(&log_path).map_err(|_| "agent log unavailable")?;
        let mut command = Command::new(&node.policy.codex_path);
        command.args(["exec", "--json", "--sandbox", "workspace-write", "--model", &node.policy.model, "-"])
            .current_dir(&checkout)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", home())
            .env("LANG", "C.UTF-8")
            .stdin(Stdio::piped())
            .stdout(Stdio::from(log))
            .stderr(Stdio::null());
        if let Some(codex_home) = &node.policy.codex_home { command.env("CODEX_HOME", codex_home); }
        if !codex_version_matches(&node.policy) { return Err("Codex version changed".into()); }
        Ok((log_path, command))
    })();
    let (log_path, mut command) = match prepared {
        Ok(values) => values,
        Err(_) => return launch::fail_before_spawn(&node, run, attempt, epoch, &status.spec_sha),
    };

    let guard = match node.guard() {
        Ok(guard) => guard,
        Err(_) => return launch::fail_before_spawn(&node, run, attempt, epoch, &status.spec_sha),
    };
    // Reload the policy and exact permit after checkout. Compare the full policy
    // so codexPath and codexHome cannot drift between approval and child spawn.
    let current = match load() {
        Ok((policy, root)) if root == node.root => AgentNode::new(policy, root),
        _ => Err("agent policy or state root changed".into()),
    };
    let current = match current {
        Ok(current) => current,
        Err(_) => {
            drop(guard);
            return launch::fail_before_spawn(&node, run, attempt, epoch, &status.spec_sha);
        }
    };
    let same_policy = launch::policy_matches(&node.policy, &current.policy);
    if !same_policy {
        drop(guard);
        return launch::fail_before_spawn(&node, run, attempt, epoch, &status.spec_sha);
    }
    match current.checked(run, Some(&status.spec_sha), true) {
        Ok((record, _)) if record.state == "running" && budget.remaining_secs().is_ok() => {}
        _ => {
            drop(guard);
            return launch::fail_before_spawn(&node, run, attempt, epoch, &status.spec_sha);
        }
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(_) => {
            drop(guard);
            return launch::fail_before_spawn(&node, run, attempt, epoch, &status.spec_sha);
        }
    };
    // Keep the cancellation fence through the single nonblocking input write.
    // The child receives EOF before we begin monitoring its exit.
    let delivered = child.stdin.take().is_some_and(|stdin| {
        budget.effective_ms().is_ok() && launch::deliver(stdin, spec.summary.as_bytes()).is_ok()
    });
    drop(guard);
    let outcome = if delivered {
        launch::supervise(
            || budget.effective_ms().is_ok(),
            || child.try_wait().map_err(|_| ()),
            || thread::sleep(Duration::from_millis(200)),
        )
    } else { Err(()) };
    let exit = match outcome {
        Ok(exit) => exit,
        Err(()) => {
            // Do not block waiting for the CLI. Exiting the wrapper lets
            // KillMode=control-group cover descendants. No receipt is claimed.
            let _ = child.kill();
            let _ = child.try_wait();
            return launch::post_spawn_uncertain(&node, run, attempt, epoch, &status.spec_sha);
        }
    };
    let quota = exit.code().is_some_and(|code| code != 0) && has_explicit_quota_signal(&log_path);
    let _guard = node.guard()?;
    let (mut latest, _) = node.checked(run, Some(&status.spec_sha), false)?;
    if latest.state == "running" {
        latest.state = if quota { "waiting" } else { "ended" }.into();
        latest.reason = Some(if quota { "quota" } else if exit.success() { "completed" } else { "agent_failed" }.into());
        latest.exit_code = exit.code();
        write_status(&dir, &latest)?;
    }
    Ok(exit.code().unwrap_or(1))
}

fn has_explicit_quota_signal(path: &Path) -> bool {
    let Ok(mut file) = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path) else { return false; };
    let Ok(metadata) = file.metadata() else { return false; };
    if !metadata.is_file() || metadata.uid() != unsafe { libc::geteuid() } { return false; }
    let size = metadata.len().min(1024 * 1024) as usize;
    if metadata.len() > size as u64 && file.seek(SeekFrom::End(-(size as i64))).is_err() {
        return false;
    }
    let mut tail = vec![0; size];
    if file.read_exact(&mut tail).is_err() { return false; }
    tail.split(|byte| *byte == b'\n').any(|line| {
        let Ok(event) = serde_json::from_slice::<Value>(line) else { return false; };
        let error = match event["type"].as_str() {
            Some("turn.failed") => &event["error"],
            Some("error") if event["error"].is_object() => &event["error"],
            Some("error") => &event,
            None if event["error"].is_object() => &event["error"],
            _ => return false,
        };
        if let Some(code) = error["code"].as_str() {
            return matches!(code, "quota_exceeded" | "rate_limit_exceeded"
                | "usage_limit_reached" | "insufficient_quota");
        }
        // Some CLI releases emit just a provider message instead of a code.
        // Never match arbitrary output, commands or a model's own prose.
        let message = error["message"].as_str().unwrap_or("").trim().to_ascii_lowercase();
        ["you've hit your usage limit","usage limit reached","usage limit exceeded"].iter()
            .any(|prefix| message.strip_prefix(*prefix).is_some_and(|tail| tail.is_empty()
                || tail.starts_with(['.',':',' '])))
    })
}

fn version_line_matches(bytes: &[u8], expected: &str) -> bool {
    let line = bytes.strip_suffix(b"\r\n").or_else(|| bytes.strip_suffix(b"\n")).unwrap_or(bytes);
    !expected.is_empty() && safe_text(expected, 128) && line == expected.as_bytes()
}

fn codex_version_matches(policy: &AgentPolicy) -> bool {
    let Ok(output) = control::run(&policy.codex_path, &["--version"],
        &[("PATH", "/usr/bin:/bin"), ("HOME", &home())], Duration::from_secs(5), 130)
        else { return false; };
    output.status.success() && version_line_matches(&output.stdout, &policy.codex_version)
}

fn manager_command(path: &str, args: &[&str], seconds: u64) -> Result<control::Output, control::Failure> {
    control::run(Path::new(path), args,
        &[("PATH", "/usr/bin:/bin"), ("HOME", &home()), ("XDG_RUNTIME_DIR", &runtime_dir())],
        Duration::from_secs(seconds), 256)
}

fn agent_systemd_persistent() -> bool {
    if !cfg!(target_os = "linux") || !cfg!(target_arch = "x86_64")
        || unsafe { libc::geteuid() } == 0
        || !["/usr/bin/git", "/usr/bin/loginctl", "/usr/bin/systemctl", "/usr/bin/systemd-run", "/usr/bin/timeout"]
            .iter().all(|path| Path::new(path).is_file())
    {
        return false;
    }
    let uid = unsafe { libc::geteuid() }.to_string();
    let linger = control::run(Path::new("/usr/bin/loginctl"), &["show-user", &uid, "--property=Linger", "--value"],
        &[("PATH", "/usr/bin:/bin")], Duration::from_secs(5), 128);
    let manager = manager_command("/usr/bin/systemctl", &["--user", "is-system-running"], 5);
    matches!(linger, Ok(output) if output.status.success() && output.stdout == b"yes\n")
        && matches!(manager, Ok(output) if output.status.success())
}

fn unit_launch_args(unit: &str, seconds: u64, exe: &Path, run: &str, attempt: u32, epoch: u64)
    -> Result<Vec<String>, String>
{
    if !valid_run(run) || attempt != 1 || epoch != 1 || unit != unit_name(run, attempt)
        || seconds == 0 || !exe.is_absolute()
    {
        return Err("invalid agent unit identity".into());
    }
    let exe = exe.to_str().ok_or("invalid agent executable")?;
    Ok(vec![
        "--user".into(), "--quiet".into(), "--collect".into(), format!("--unit={unit}"),
        "--property=KillMode=control-group".into(), "--property=Restart=no".into(),
        "--property=NoNewPrivileges=yes".into(), "--property=UMask=0077".into(),
        "--property=ProtectSystem=full".into(), "--property=PrivateTmp=yes".into(),
        "--property=PrivateDevices=yes".into(), format!("--property=LimitFSIZE={MAX_LOG_BYTES}"),
        format!("--property=RuntimeMaxSec={seconds}s"), exe.into(), "agent-exec".into(),
        "--run".into(), run.into(), "--attempt".into(), "1".into(), "--epoch".into(), "1".into(),
    ])
}

fn start_unit(unit: &str, seconds: u64, exe: &Path, run: &str, attempt: u32, epoch: u64) -> Result<(), String> {
    let args = unit_launch_args(unit, seconds, exe, run, attempt, epoch)?;
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let reply = manager_command("/usr/bin/systemd-run", &args, 10)
        .map_err(|_| "systemd-run unavailable")?;
    if reply.status.success() { Ok(()) } else { Err("systemd refused the bounded agent unit".into()) }
}

fn status_response(rid: u64, record: StatusRecord) -> Value {
    json!({"rid":rid,"ok":true,"result":{
        "run":record.run,"attempt":record.attempt,"epoch":record.epoch,"spec_sha":record.spec_sha,
        "state":record.state,"reason":record.reason,"quota_until_ms":record.quota_until_ms,
        "exit_code":record.exit_code
    }})
}

fn stop_waiting_quota(status: &mut StatusRecord) {
    status.state = "ended".into();
    status.reason = Some("quota_stopped_by_user".into());
}
fn failure(rid: u64, code: &str, reason: &str) -> Value { json!({"rid":rid,"ok":false,"error":{"code":code,"reason":reason}}) }
fn now_ms() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|duration| duration.as_millis().min(u64::MAX as u128) as u64).unwrap_or(0) }
fn unit_name(run: &str, attempt: u32) -> String { format!("aether-agent-{run}-{attempt}.service") }
fn valid_run(run: &str) -> bool { super::valid_run_id(run) }
fn machine_id(id: &str) -> bool { (1..=32).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-') && id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric) && id.as_bytes().last().is_some_and(u8::is_ascii_alphanumeric) }
fn label(value: &str) -> bool { !value.is_empty() && value.len() <= 64 && value.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte)) }
fn safe_text(value: &str, max: usize) -> bool { value.len() <= max && !value.chars().any(char::is_control) }
fn lower_hex(value: &str, len: usize) -> bool { value.len() == len && value.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)) }
fn home() -> String { super::home_dir() }
fn runtime_dir() -> String { super::runtime_dir() }
fn ensure_private_dir(path: &Path) -> Result<(), String> {
    super::ensure_private_dir(path).map_err(|_| "unsafe or unavailable agent state directory".into())
}
