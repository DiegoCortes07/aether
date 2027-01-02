//! Separate, trusted-user agent supervisor and v1 SSH protocol.
//!
//! This module has its own policy and state roots. It never imports the build
//! policy or reads login files. Only an approved terminal may resume this attempt.

mod answer;
mod auth;
mod view;
mod terminal;
pub(super) use terminal::attach;
mod result;
mod snapshot;
mod checkpoint;
mod events;
mod launch;
mod overflow;
mod preflight;
mod programs;
mod quota;
mod state;
#[cfg(test)]
mod tests;
use programs::{installed_version, AgentProgram, Verdict};
use state::{StatusRecord, valid_identity, write_status};
use crate::{
    budget::{Budget, Origin},
    private_state::read_private,
};
use aether_run::{agent::{AgentSpec, PROFILE_CODEX}, sha256, Approval};
use super::{control, Backend, SystemdBackend};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Read, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Stdio,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const MAX_AGENT_BYTES: usize = 128 * 1024;
// LimitFSIZE applies to the worker's staging writes as well as the CLI log.
pub(crate) const MAX_LOG_BYTES: u64 = 64 * 1024 * 1024;
/// The error output of the agent, next to its log. One that falls before its first event says why only here (`answer`).
const ERRORS: &str = "agent.err";
/// Keep only the private diagnostic suffix the answer reader can return.
const STDERR_TAIL_BYTES: usize = 4 * 1024;
// Only the supervisor writes this file. The child can print any bytes it likes on stderr.
const SIGNAL: &str = "agent.signal";
const FILE_SIZE_SIGNAL: &[u8] = b"SIGXFSZ";
const SIGXFSZ_NOTE: &str = "\nAether: el proceso terminó por SIGXFSZ (señal de límite de tamaño por archivo).";
const VERSION: u8 = 1;

/// Older attempts have no separate evidence. Never infer a signal from 153 or provider text.
fn observed_file_limit(dir: &Path, status: &StatusRecord) -> bool {
    status.state == "ended" && status.reason.as_deref() == Some("agent_failed") && status.exit_code.is_none()
        && read_private(&dir.join(SIGNAL), FILE_SIZE_SIGNAL.len()).is_ok_and(|bytes| bytes == FILE_SIZE_SIGNAL)
}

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
    /// Codex, in the fields of the first policy format. They are all given or all absent.
    /// The alias is an operator-chosen display label only; it is not a Codex session id.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub session_alias: String,
    /// Exact version text approved by the operator during manual provisioning.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub codex_version: String,
    #[serde(default, skip_serializing_if = "no_path")]
    pub codex_path: PathBuf,
    #[serde(default)]
    pub codex_home: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// The other agents of this account, by the id Aether gives them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub agents: BTreeMap<String, AgentProgram>,
    /// Explicitly required: an agent needs its approved model service network.
    pub network: bool,
    /// Only a forced agent key may attach to a bound, already approved run.
    #[serde(default, skip_serializing_if = "super::disabled")]
    pub terminal: bool,
    /// Always false in this role; API-key billing is not permitted.
    pub spending: bool,
    pub projects: BTreeMap<String, ProjectPolicy>,
}

impl AgentPolicy {
    pub fn validate(&self) -> Result<(), String> {
        if self.version != VERSION { return Err("unsupported agent policy version".into()); }
        if !machine_id(&self.machine) { return Err("invalid agent machine id".into()); }
        if self.agents.keys().any(|profile| aether_run::agent::profile_name(profile).is_none()) { return Err("unknown agent in the policy".into()); }
        self.validate_programs()?;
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
    #[serde(rename = "agent_preflight")]
    Preflight { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, project: String, source_sha: String, session_alias: String, codex_version: String, model: String,
        #[serde(default = "codex_profile")] profile: String },
    #[serde(rename = "agent_status")]
    Status { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String },
    #[serde(rename = "agent_events")]
    Events { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String, after: u64 },
    #[serde(rename = "agent_result")]
    ResultOffer { #[serde(default)] visit: Option<u64>, v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String },
    #[serde(rename = "agent_recv")]
    ResultChunk { #[serde(default)] visit: Option<u64>, v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String, sha256: String, offset: u64 },
    #[serde(rename = "agent_snapshot")]
    SnapshotOffer { #[serde(default)] visit: Option<u64>, v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String, snapshot: String },
    #[serde(rename = "agent_snapshot_recv")]
    SnapshotChunk { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String, snapshot: String, sha256: String, offset: u64 },
    #[serde(rename = "agent_suspend")]
    Suspend { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String, exit_code: i32 },
    #[serde(rename = "agent_checkpoint")]
    CheckpointOffer { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String },
    #[serde(rename = "agent_checkpoint_recv")]
    CheckpointChunk { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String, sha256: String, offset: u64 },
    #[serde(rename = "agent_cancel")]
    Cancel { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String },
    #[serde(rename = "agent_visit")]
    Visit { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String },
    #[serde(rename = "agent_steps")]
    Steps { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String, after: u64 },
    #[serde(rename = "agent_answer")]
    Answer { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String },
    #[serde(rename = "agent_auth_status")]
    AuthStatus { v: u8, rid: u64, #[serde(default)] profile: Option<String> },
    #[serde(rename = "agent_auth_start")]
    AuthStart { v: u8, rid: u64, profile: String, session_id: String, #[serde(default)] provider: Option<String>, #[serde(default)] ttl_s: Option<u64> },
    #[serde(rename = "agent_auth_poll")]
    AuthPoll { v: u8, rid: u64, session_id: String, #[serde(default)] after: u64 },
    #[serde(rename = "agent_auth_input")]
    AuthInput { v: u8, rid: u64, session_id: String, input: String },
    #[serde(rename = "agent_auth_cancel")]
    AuthCancel { v: u8, rid: u64, session_id: String },
    #[serde(rename = "sources")]
    Sources { v: u8, rid: u64, project: String, commits: Vec<String> },
    #[serde(rename = "usage")]
    Usage { v: u8, rid: u64 },
}

impl Request {
    fn rid(&self) -> u64 { match self { Self::Hello { rid, .. } | Self::Probe { rid, .. } | Self::Start { rid, .. } | Self::Status { rid, .. } | Self::Put { rid, .. } | Self::Cancel { rid, .. }
        | Self::ResultOffer { rid, .. } | Self::ResultChunk { rid, .. } | Self::SnapshotOffer { rid, .. } | Self::SnapshotChunk { rid, .. } | Self::Events { rid, .. }
        | Self::Suspend { rid, .. } | Self::CheckpointOffer { rid, .. } | Self::CheckpointChunk { rid, .. }
        | Self::Preflight { rid, .. } | Self::Visit { rid, .. } | Self::Steps { rid, .. } | Self::Answer { rid, .. }
        | Self::AuthStatus { rid, .. } | Self::AuthStart { rid, .. } | Self::AuthPoll { rid, .. } | Self::AuthInput { rid, .. } | Self::AuthCancel { rid, .. }
        | Self::Sources { rid, .. } | Self::Usage { rid, .. } => *rid } }
    fn version(&self) -> u8 { match self { Self::Hello { v, .. } | Self::Probe { v, .. } | Self::Start { v, .. } | Self::Status { v, .. } | Self::Put { v, .. } | Self::Cancel { v, .. }
        | Self::ResultOffer { v, .. } | Self::ResultChunk { v, .. } | Self::SnapshotOffer { v, .. } | Self::SnapshotChunk { v, .. } | Self::Events { v, .. }
        | Self::Suspend { v, .. } | Self::CheckpointOffer { v, .. } | Self::CheckpointChunk { v, .. }
        | Self::Preflight { v, .. } | Self::Visit { v, .. } | Self::Steps { v, .. } | Self::Answer { v, .. }
        | Self::AuthStatus { v, .. } | Self::AuthStart { v, .. } | Self::AuthPoll { v, .. } | Self::AuthInput { v, .. } | Self::AuthCancel { v, .. }
        | Self::Sources { v, .. } | Self::Usage { v, .. } => *v } }
}

struct AgentNode {
    policy: AgentPolicy,
    root: PathBuf,
    read_boot: fn() -> Result<String, String>,
    unit_state: fn(&StatusRecord) -> Result<super::UnitState, String>,
}

impl AgentNode {
    fn new(policy: AgentPolicy, root: PathBuf) -> Result<Self, String> {
        policy.validate()?;
        if unsafe { libc::geteuid() } == 0 { return Err("the agent role cannot run as root".into()); }
        ensure_private_dir(&root)?;
        ensure_private_dir(&root.join("runs"))?;
        ensure_private_dir(&root.join("cancelled"))?;
        ensure_private_dir(&root.join("auth"))?;
        Ok(Self { policy, root, read_boot: super::kernel_boot_identity, unit_state: terminal::unit_state })
    }

    #[cfg(test)]
    fn fixture(policy: AgentPolicy, root: PathBuf) -> Self {
        Self {
            policy,
            root,
            read_boot: || Ok("d".repeat(32)),
            unit_state: |_| Ok(super::UnitState::Active),
        }
    }

    #[cfg(test)]
    fn handle(&self, request: Request) -> Value {
        self.handle_with_origin(request, None)
    }

    fn capabilities(&self) -> Vec<&'static str> {
        let mut caps = vec!["hello", "probe", "agent_preflight", "agent_start", "agent_status", "agent_cancel",
            "agent_events", "agent_result", "agent_recv", "agent_snapshot", "agent_snapshot_recv", "agent_suspend", "agent_checkpoint", "agent_checkpoint_recv",
            "agent_answer", "agent_steps", "sources", "put", "agent_visit",
            aether_run::agent::HANDOFF_CAPABILITY, aether_run::agent::OPTIONS_CAPABILITY,
            aether_run::agent::MODE_CAPABILITY, aether_run::agent::CONCURRENCY_CAPABILITY,
            aether_run::deliver::REPAIR_CAPABILITY, aether_run::usage::CAPABILITY,
            aether_run::auth::AUTH_STATUS_CAPABILITY, aether_run::auth::AUTH_LOGIN_CAPABILITY,
            aether_run::auth::ANSWER_DIAGNOSTICS_CAPABILITY];
        if self.policy.terminal { caps.push("attach"); }
        caps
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
                        "caps": self.capabilities()
                    }
                }),
                Err(_) => failure(rid, "denied", "state_changed"),
            },
            Request::Usage { .. } => super::usage::reply(rid, &self.policy.machine, &self.root),
            Request::Probe { .. } => {
                // An agent that does not answer, or is not the approved version, is not offered.
                // Probe every configured CLI concurrently so a slow tool (e.g. gentle-shell) does not serialize the rest.
                let configured: Vec<(&'static str, AgentProgram)> = self.policy.programs().collect();
                let installed: BTreeMap<&str, (AgentProgram, String)> = thread::scope(|scope| {
                    let handles: Vec<_> = configured.into_iter().map(|(profile, program)| {
                        scope.spawn(move || {
                            let version = installed_version(profile, &program)?;
                            Some((profile, (program, version)))
                        })
                    }).collect();
                    handles.into_iter().filter_map(|handle| handle.join().ok().flatten()).collect()
                });
                if installed.is_empty() {
                    return failure(rid, "denied", "codex_version_mismatch");
                }
                if !Path::new("/usr/bin/git").is_file() || std::env::current_exe().is_err() {
                    return failure(rid, "denied", "required_tool_unavailable");
                }
                let Ok((state_id, boot_id, now_ms)) = super::remote_facts(&self.root, false, (self.read_boot)()) else {
                    return failure(rid, "denied", "state_changed");
                };
                let tools: BTreeSet<&str> = ["aether-node", "git"].into_iter().chain(installed.keys().copied()).collect();
                let mut answer = json!({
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
                        "tools": tools,
                        "network": self.policy.network,
                        "spending": self.policy.spending,
                        "state_id": state_id, "boot_id": boot_id, "now_ms": now_ms
                    }
                });
                super::add_machine_facts(&mut answer["result"], super::power::stops_ms(now_ms));
                // Codex keeps the fields of the first protocol, which an older Aether reads.
                if let Some((codex, version)) = installed.get(PROFILE_CODEX) {
                    answer["result"]["codex_version"] = json!(version);
                    answer["result"]["session_alias"] = json!(codex.session_alias);
                    answer["result"]["model"] = json!(codex.model);
                }
                if installed.keys().any(|profile| *profile != PROFILE_CODEX) {
                    answer["result"]["agents"] = installed.iter().map(|(profile, (program, version))| ((*profile).to_owned(), json!({
                        "session_alias": program.session_alias, "version": version, "model": program.model,
                    }))).collect::<serde_json::Map<_, _>>().into();
                }
                answer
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
            Request::Preflight { run, attempt, epoch, project, source_sha, session_alias, codex_version, model, profile, .. } => {
                if origin.is_none() { return failure(rid, "denied", "gate_required"); }
                let query = preflight::Query { run, attempt, epoch, project, source_sha, session_alias, codex_version, model, profile };
                match preflight::inspect(self, &query) {
                    Ok(result) => json!({"rid":rid,"ok":true,"result":result}),
                    Err(reason) => failure(rid, "denied", reason),
                }
            }
            Request::Status { run, attempt, epoch, spec_sha, .. } => {
                self.status(rid, &run, attempt, epoch, &spec_sha)
            }
            Request::Events { run, attempt, epoch, spec_sha, after, .. } => {
                match events::read(self, &run, attempt, epoch, &spec_sha, after) {
                    Ok(result) => json!({"rid":rid,"ok":true,"result":result}),
                    Err(_) => failure(rid, "conflict", "agent_activity_unavailable"),
                }
            }
            Request::Visit { run, attempt, epoch, spec_sha, .. } => {
                if !valid_identity(&run, attempt, epoch, &spec_sha) { return failure(rid, "denied", "invalid_identity"); }
                match self.checked(&run, Some(&spec_sha), false) {
                    Ok((mut status, _)) => {
                        let inactive = matches!(status.state.as_str(), "attended" | "running" | "accepted")
                            && matches!((self.unit_state)(&status), Ok(super::UnitState::Inactive));
                        if inactive {
                            if let Some(reconciled) = self.reconcile_expired(&run, &spec_sha) {
                                status = reconciled;
                            }
                        }
                        let state = match (status.state.as_str(), status.reason.as_deref()) {
                            ("attended" | "running" | "accepted", _) if !inactive => "running",
                            ("ended", Some("completed")) => "completed",
                            _ => "unavailable",
                        };
                        json!({"rid":rid,"ok":true,"result":{"visit":status.visit,"state":state}})
                    }
                    Err(_) => failure(rid, "conflict", "attempt_identity_mismatch"),
                }
            }
            Request::ResultOffer { run, attempt, epoch, spec_sha, visit, .. } => {
                match result::offer_visit(self, &run, attempt, epoch, &spec_sha, visit) {
                    Ok(bundle) => json!({"ok":true,"rid":rid,"result":bundle}),
                    Err(_) => failure(rid, "denied", "agent_result_unavailable"),
                }
            }
            Request::ResultChunk { run, attempt, epoch, spec_sha, sha256, offset, visit, .. } => {
                match result::chunk_visit(self, &run, attempt, epoch, &spec_sha, &sha256, offset, visit) {
                    Ok(chunk) => json!({"ok":true,"rid":rid,"result":chunk}),
                    Err(_) => failure(rid, "denied", "agent_result_unavailable"),
                }
            }
            Request::SnapshotOffer { run, attempt, epoch, spec_sha, snapshot, visit, .. } => {
                match snapshot::offer(self, &run, attempt, epoch, &spec_sha, &snapshot, visit) {
                    Ok(bundle) => json!({"ok":true,"rid":rid,"result":bundle}),
                    Err(_) => failure(rid, "denied", "agent_snapshot_unavailable"),
                }
            }
            Request::SnapshotChunk { run, attempt, epoch, spec_sha, snapshot, sha256, offset, .. } => {
                match snapshot::chunk(self, &run, attempt, epoch, &spec_sha, &snapshot, &sha256, offset) {
                    Ok(chunk) => json!({"ok":true,"rid":rid,"result":chunk}),
                    Err(_) => failure(rid, "denied", "agent_snapshot_unavailable"),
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
            Request::Steps { run, attempt, epoch, spec_sha, after, .. } => {
                match view::read(self, &run, attempt, epoch, &spec_sha, after) {
                    Ok(result) => json!({"rid":rid,"ok":true,"result":result}),
                    Err(_) => failure(rid, "denied", "agent_steps_unavailable"),
                }
            }
            Request::Answer { run, attempt, epoch, spec_sha, .. } => {
                match answer::read(self, &run, attempt, epoch, &spec_sha) {
                    Ok(result) => json!({"rid":rid,"ok":true,"result":result}),
                    Err(_) => failure(rid, "denied", "agent_answer_unavailable"),
                }
            }
            Request::AuthStatus { profile, .. } => auth::status(self, rid, profile.as_deref()),
            Request::AuthStart { profile, session_id, provider, ttl_s, .. } => {
                auth::start(self, rid, &profile, &session_id, provider.as_deref(), ttl_s)
            }
            Request::AuthPoll { session_id, after, .. } => auth::poll(self, rid, &session_id, after),
            Request::AuthInput { session_id, input, .. } => auth::input(self, rid, &session_id, input),
            Request::AuthCancel { session_id, .. } => auth::cancel(self, rid, &session_id),
            Request::Sources { project, commits, .. } => {
                let Some(policy) = self.policy.projects.get(&project) else { return failure(rid, "denied", "project_not_allowed"); };
                match super::incoming::known(&self.root, &policy.source_bare, &project, &commits, policy.allow_import) {
                    Ok(result) => json!({"rid":rid,"ok":true,"result":result}),
                    Err(_) => failure(rid, "denied", "source_unavailable"),
                }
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
        let Ok(spec) = AgentSpec::parse(frozen.as_bytes()) else {
            return failure(rid, "denied", "invalid_agent_spec");
        };
        let Some(program) = self.policy.program(&spec.profile) else {
            return failure(rid, "denied", "agent_profile_changed");
        };
        if session_alias != program.session_alias || model != program.model
            || program.version.as_ref().is_some_and(|approved| codex_version != *approved)
        {
            return failure(rid, "denied", "agent_profile_changed");
        }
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
        if !agent_systemd_persistent() {
            return failure(rid, "denied", "agent_unavailable");
        }
        match installed_version(&spec.profile, &program) {
            Some(version) if version == codex_version => {}
            // It updated itself after the approval, which names the version the user saw.
            Some(_) => return failure(rid, "denied", "agent_profile_changed"),
            None => return failure(rid, "denied", "agent_unavailable"),
        }
        let Ok(source) = super::incoming::source_for(&self.root, &project.source_bare, &spec.run.project,
            &spec.run.source_sha, &self.policy.machine, "agent", project.allow_import) else {
            return failure(rid, "denied", "commit_not_available_locally");
        };
        if SystemdBackend.validate_source(&source, &spec.run.source_sha).is_err() {
            return failure(rid, "denied", "commit_not_available_locally");
        }
        if super::checkout::inspect_object_files(&source, MAX_LOG_BYTES).is_err() {
            return failure(rid, "denied", "agent_source_limits");
        }
        let Ok(exe) = std::env::current_exe() else {
            return failure(rid, "error", "node_executable_unavailable");
        };
        let Ok(guard) = self.guard() else { return failure(rid, "error", "state_busy"); };
        if let Some(result) = self.existing(rid, &run, &digest) { return result; }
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
                let _ = launch::fail_before_spawn_with_note(self, &run, attempt, epoch, &digest, "permit expired before worker start");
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

    /// When the worker or terminal unit is confirmed inactive and the sealed
    /// execution budget proves the permit has elapsed (same boot, valid clock),
    /// record `ended/permit_elapsed` instead of reporting transient `uncertain`.
    /// Fails closed (returns `None`) if the clock or boot identity is doubtful,
    /// the budget is missing/still live, or the unit is not confirmed inactive.
    fn reconcile_expired(&self, run: &str, digest: &str) -> Option<StatusRecord> {
        let _guard = self.guard().ok()?;
        let (mut latest, spec) = self.checked(run, Some(digest), false).ok()?;
        if matches!(latest.state.as_str(), "ended" | "waiting" | "suspended") {
            return Some(latest);
        }
        if !matches!(latest.state.as_str(), "accepted" | "running" | "attended") {
            return None;
        }
        if !matches!((self.unit_state)(&latest), Ok(super::UnitState::Inactive)) {
            return None;
        }
        let dir = self.run_dir(run, 1);
        let boot = (self.read_boot)().ok()?;
        let budget = Budget::load(&dir, &spec.run, 1, digest, &boot).ok()?;
        if !matches!(budget.live(), Ok(false)) {
            return None;
        }
        latest.state = "ended".into();
        latest.reason = Some("permit_elapsed".into());
        latest.exit_code = None;
        latest.quota_until_ms = None;
        write_status(&dir, &latest).ok()?;
        Some(latest)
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
        if !super::path_present_or_unavailable(&self.run_dir(run, attempt)) {
            return json!({"rid":rid,"ok":true,"result":{
                "run":run,"attempt":attempt,"epoch":epoch,"spec_sha":digest,
                "state":"not_found","exit_code":null,"quota_until_ms":null,"reason":null
            }});
        }
        let Ok((mut record, _)) = self.checked(run, Some(digest), false) else {
            return failure(rid, "conflict", "attempt_identity_mismatch");
        };
        drop(guard);
        if matches!(record.state.as_str(), "accepted" | "running" | "attended" | "stopping") {
            match (self.unit_state)(&record) {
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
                Ok(super::UnitState::Inactive) => {
                    if let Some(reconciled) = self.reconcile_expired(run, digest) {
                        return status_response(rid, reconciled);
                    }
                    record.state = "uncertain".into();
                    record.reason = Some("worker_status_unavailable".into());
                }
                Err(_) => {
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
        if record.visit != 0 {
            let _ = manager_command("/usr/bin/systemctl", &["--user", "stop", &terminal::unit(run)], 10);
        }
        // Only observed inactivity of both workers can close the attempt.
        self.status(rid, run, attempt, epoch, digest)
    }
}

/// Entrypoint for the trusted account's forced SSH command and fixed systemd worker.
/// `args` includes the first verb (`agent-serve` or `agent-exec`).
pub fn cli(args: &[String], input: impl Read, output: impl Write) -> i32 {
    match args {
        [verb, run, digest, visit] if verb == "agent-terminal" => terminal::worker(run, digest, visit).unwrap_or(2),
        [verb, session] if verb == "agent-auth-login" => auth::worker(session).unwrap_or(2),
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
    let origin = if matches!(op, "agent_start" | "agent_preflight") {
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
            // Only code and a task with its brief are longer; the brief has its own limit (`AgentSpec::parse`).
            Ok(request) if bytes.len() <= MAX_AGENT_BYTES || matches!(&request, Request::Put { .. } | Request::Start { .. }) =>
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
    if let Err(err) = node.checked(run, Some(&status.spec_sha), true) {
        drop(guard);
        return launch::fail_before_spawn_with_note(&node, run, attempt, epoch, &status.spec_sha, &err);
    }
    let budget = (node.read_boot)().and_then(|boot| {
        Budget::load(&dir, &spec.run, attempt, &status.spec_sha, &boot)
    });
    let budget = match budget {
        Ok(value) if value.effective_ms().is_ok() => value,
        _ => {
            drop(guard);
            return launch::fail_before_spawn_with_note(&node, run, attempt, epoch, &status.spec_sha, "agent permit clock expired or unavailable");
        }
    };
    status.state = "running".into();
    write_status(&dir, &status)?;
    drop(guard);
    // Failures in this preparation block all prove that the agent process
    // has not been created. The launcher can therefore close only a still-running
    // record, while preserving a concurrent stopping/ended cancellation state.
    let prepared = (|| -> Result<(launch::Logs, AgentProgram), String> {
        let program = node.policy.program(&spec.profile).ok_or("agent no longer allowed")?;
        let project = node.policy.projects.get(&spec.run.project).ok_or("agent project no longer allowed")?;
        let source = super::incoming::source_for(&node.root, &project.source_bare, &spec.run.project,
            &spec.run.source_sha, &node.policy.machine, "agent", project.allow_import)?;
        SystemdBackend.validate_source(&source, &spec.run.source_sha)?;
        ensure_private_dir(&checkout)?;
        super::checkout::materialize_with_file_limit(&source, &spec.run.source_sha, &checkout, MAX_LOG_BYTES)?;

        // No shell, resume/session selector, account material, SSH agent or API
        // key inherited from the initiating client. Auth stays on the trusted VM.
        let logs = launch::Logs::create(&dir).map_err(|_| "agent log unavailable")?;
        // Validate the checkout and all mount paths before running the version probe.
        programs::command(&spec, &program, &node.root, &checkout)?;
        if installed_version(&spec.profile, &program).is_none() { return Err("agent version changed".into()); }
        Ok((logs, program))
    })();
    let (logs, program) = match prepared {
        Ok(values) => values,
        Err(err) => return launch::fail_before_spawn_with_note(&node, run, attempt, epoch, &status.spec_sha, &err),
    };

    let guard = match node.guard() {
        Ok(guard) => guard,
        Err(err) => {
            drop(logs);
            return launch::fail_before_spawn_with_note(&node, run, attempt, epoch, &status.spec_sha, &err);
        }
    };
    // Reload the policy and exact permit after checkout. Compare the full policy
    // so no path or home can drift between approval and child spawn.
    let current = match load() {
        Ok((policy, root)) if root == node.root => AgentNode::new(policy, root),
        _ => Err("agent policy or state root changed".into()),
    };
    let current = match current {
        Ok(current) => current,
        Err(err) => {
            drop(logs);
            drop(guard);
            return launch::fail_before_spawn_with_note(&node, run, attempt, epoch, &status.spec_sha, &err);
        }
    };
    let same_policy = launch::policy_matches(&node.policy, &current.policy);
    if !same_policy {
        drop(logs);
        drop(guard);
        return launch::fail_before_spawn_with_note(&node, run, attempt, epoch, &status.spec_sha, "agent policy changed before launch");
    }
    match current.checked(run, Some(&status.spec_sha), true) {
        Ok((record, _)) if record.state == "running" && budget.remaining_secs().is_ok() => {}
        _ => {
            drop(logs);
            drop(guard);
            return launch::fail_before_spawn_with_note(&node, run, attempt, epoch, &status.spec_sha, "agent authorization expired or cancelled before launch");
        }
    }
    let prepared = programs::prepare_home(Path::new(&home()), &spec.profile, &program, false)
        .and_then(|()| programs::command(&spec, &program, &node.root, &checkout));
    let mut command = match prepared {
        Ok(command) => command,
        Err(err) => {
            drop(logs);
            drop(guard);
            return launch::fail_before_spawn_with_note(&node, run, attempt, epoch, &status.spec_sha, &err);
        }
    };
    // Never let an agent inherit a capped regular file. Both streams are drained
    // concurrently so neither a noisy stderr nor stdout can stall the other pipe.
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => {
            drop(logs);
            drop(guard);
            return launch::fail_before_spawn_with_note(&node, run, attempt, epoch, &status.spec_sha, &format!("agent process failed to start: {err}"));
        }
    };
    let Ok(drains) = launch::Drains::start(&mut child, logs) else {
        let _ = child.kill();
        let _ = child.try_wait();
        drop(guard);
        return launch::post_spawn_uncertain(&node, run, attempt, epoch, &status.spec_sha);
    };
    // Keep the cancellation fence through the single nonblocking input write.
    // The child receives EOF before we begin monitoring its exit.
    let delivered = child.stdin.take().is_some_and(|stdin| {
        budget.effective_ms().is_ok() && launch::deliver(stdin, &programs::input(&spec)).is_ok()
    });
    drop(guard);
    let outcome = if delivered {
        launch::supervise_checked(
            || budget.effective_ms().is_ok(),
            || child.try_wait().map_err(|_| ()),
            || thread::sleep(Duration::from_millis(200)),
        )
    } else if matches!(budget.live(), Ok(false)) {
        launch::Supervision::Expired
    } else {
        launch::Supervision::Failed
    };
    let exit = match outcome {
        launch::Supervision::Exited(exit) => exit,
        launch::Supervision::Expired => {
            let _ = child.kill();
            let _ = child.try_wait();
            if matches!(budget.live(), Ok(false)) {
                return launch::expire_after_spawn(&node, run, attempt, epoch, &status.spec_sha);
            }
            return launch::post_spawn_uncertain(&node, run, attempt, epoch, &status.spec_sha);
        }
        launch::Supervision::Failed => {
            // Do not block waiting for the agent. Exiting the wrapper lets
            // KillMode=control-group cover descendants. No receipt is claimed.
            let _ = child.kill();
            let _ = child.try_wait();
            return launch::post_spawn_uncertain(&node, run, attempt, epoch, &status.spec_sha);
        }
    };
    // Both streams must have reached EOF and flushed before we use the final event as evidence.
    if !drains.finish(Duration::from_secs(10), &exit) {
        return launch::post_spawn_uncertain(&node, run, attempt, epoch, &status.spec_sha);
    }
    let verdict = programs::verdict(&spec.profile, exit.code(), &dir.join("agent.log"));
    let _guard = node.guard()?;
    let (mut latest, _) = node.checked(run, Some(&status.spec_sha), false)?;
    if latest.state == "running" {
        let (state, reason) = match verdict {
            Verdict::Completed => ("ended", "completed"),
            Verdict::Quota => ("waiting", "quota"),
            Verdict::Failed => ("ended", "agent_failed"),
        };
        latest.state = state.into();
        latest.reason = Some(reason.into());
        // A zero beside a failed turn is not evidence of anything.
        latest.exit_code = exit.code().filter(|code| verdict == Verdict::Completed || *code != 0);
        write_status(&dir, &latest)?;
    }
    Ok(exit.code().unwrap_or(1))
}

fn no_path(path: &Path) -> bool { path.as_os_str().is_empty() }
fn codex_profile() -> String { PROFILE_CODEX.into() }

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
    unit_args(unit, seconds, exe, "agent-exec", &["--run", run, "--attempt", "1", "--epoch", "1"])
}

fn unit_args(unit: &str, seconds: u64, exe: &Path, verb: &str, tail: &[&str]) -> Result<Vec<String>, String> {
    if seconds == 0 || !exe.is_absolute() { return Err("invalid agent unit".into()); }
    let exe = exe.to_str().ok_or("invalid agent executable")?;
    let mut args = vec![
        "--user".into(), "--quiet".into(), "--collect".into(), format!("--unit={unit}"),
        "--property=KillMode=control-group".into(), "--property=TimeoutStopSec=5s".into(), "--property=Restart=no".into(),
        "--property=NoNewPrivileges=yes".into(), "--property=UMask=0077".into(),
        "--property=ProtectSystem=full".into(), "--property=PrivateTmp=yes".into(),
        "--property=PrivateDevices=yes".into(), format!("--property=LimitFSIZE={MAX_LOG_BYTES}"),
        format!("--property=RuntimeMaxSec={seconds}s"),
    ];
    if matches!(verb, "agent-terminal" | "agent-auth-login") {
        // In user units PrivateDevices can leave /dev/ptmx detached from
        // devpts. Keep the unit's restrictions and mount a fresh private
        // devpts for the supervisor. The CLI still has its own sandbox.
        args.extend([programs::BWRAP, "--die-with-parent", "--bind", "/", "/", "--dev", "/dev", "--"].map(str::to_owned));
    }
    args.extend([exe.to_owned(), verb.to_owned()]);
    args.extend(tail.iter().map(|s| (*s).to_owned()));
    Ok(args)
}

fn start_unit(unit: &str, seconds: u64, exe: &Path, run: &str, attempt: u32, epoch: u64) -> Result<(), String> {
    run_unit(unit_launch_args(unit, seconds, exe, run, attempt, epoch)?)
}

fn run_unit(args: Vec<String>) -> Result<(), String> {
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let reply = manager_command("/usr/bin/systemd-run", &args, 10)
        .map_err(|_| "systemd-run unavailable")?;
    if reply.status.success() { Ok(()) } else { Err("systemd refused the bounded agent unit".into()) }
}

fn status_response(rid: u64, mut record: StatusRecord) -> Value {
    if record.state == "attended" { record.state = "running".into(); }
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
