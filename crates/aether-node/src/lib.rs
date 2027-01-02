//! Per-user Linux node protocol and durable attempt coordinator.
//!
//! The build role runs only fixed `node scripts/verify.mjs` recipes.
//! A separate account and policy supervise single-turn Codex tasks.

pub mod agent;
pub mod checkout;
pub mod incoming;
mod artifacts;
mod budget;
pub(crate) mod control;
mod isolation;
mod gate;
mod idle;
mod readiness;
mod power;
mod preflight;
mod progress;
mod queue;
mod storage;
mod usage;
mod plain;
mod private_state;
mod redact;
pub use progress::Snapshot as BuildProgress;

use aether_run::{sha256, Approval, ApprovalBinding, Effects, RecipeSource, Run, RunState, Desired};
use private_state::safe_directory_chain;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::{fs::{MetadataExt, OpenOptionsExt, PermissionsExt}, io::AsRawFd},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub const VERSION: u8 = 1;
pub const MAX_REQUEST_BYTES: usize = 1024 * 1024;
const MAX_GRACE_SECS: u32 = 300;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub version: u8,
    pub machine: String,
    pub projects: BTreeMap<String, ProjectPolicy>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProjectPolicy {
    /// Pre-provisioned local bare repository. The node never fetches or contacts a remote.
    pub source_bare: PathBuf,
    /// Uploaded objects are isolated per role and project; opt in separately.
    #[serde(default, skip_serializing_if = "disabled")]
    pub allow_import: bool,
    pub full: bool,
    pub release: bool,
    #[serde(default, skip_serializing_if = "disabled")]
    pub release_windows: bool,
}

fn disabled(flag: &bool) -> bool { !*flag }

impl Config {
    pub fn parse(text: &str) -> Result<Self, String> {
        let config: Self = serde_json::from_str(text).map_err(|e| format!("invalid node policy: {e}"))?;
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != VERSION { return Err("unsupported policy version".into()); }
        if !valid_machine_id(&self.machine) { return Err("machine id is invalid".into()); }
        if self.projects.is_empty() || self.projects.len() > 128 { return Err("policy must allow 1 to 128 projects".into()); }
        for (id, project) in &self.projects {
            if !lower_hex(id, 64) { return Err("project ids must be 64 lowercase hexadecimal characters".into()); }
            if !project.source_bare.is_absolute() { return Err("sourceBare must be an absolute path".into()); }
            if !project.full && !project.release && !project.release_windows { return Err("each allowed project must permit at least one fixed recipe".into()); }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CancelMode { Stop }

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
pub enum Request {
    Hello { v: u8, rid: u64 },
    Probe { v: u8, rid: u64 },
    Put { v: u8, rid: u64, upload: incoming::Upload },
    Preflight { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String, spec: String },
    Start { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String, spec: String, approval: Approval, #[serde(default)] queue: bool },
    Recv { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String, file: String, offset: u64 },
    Status { v: u8, rid: u64, run: String, attempt: u32, epoch: u64 },
    Storage { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String },
    Log { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String },
    Cancel { v: u8, rid: u64, run: String, attempt: u32, epoch: u64, mode: CancelMode, grace_s: u32 },
    Sources { v: u8, rid: u64, project: String, commits: Vec<String> },
    Usage { v: u8, rid: u64 },
}

impl Request {
    fn rid(&self) -> u64 { match self { Self::Hello { rid, .. } | Self::Probe { rid, .. } | Self::Preflight { rid, .. } | Self::Start { rid, .. } | Self::Status { rid, .. } | Self::Storage { rid, .. } | Self::Log { rid, .. } | Self::Put { rid, .. } | Self::Recv { rid, .. } | Self::Cancel { rid, .. } | Self::Sources { rid, .. } | Self::Usage { rid, .. } => *rid } }
    fn version(&self) -> u8 { match self { Self::Hello { v, .. } | Self::Probe { v, .. } | Self::Preflight { v, .. } | Self::Start { v, .. } | Self::Status { v, .. } | Self::Storage { v, .. } | Self::Log { v, .. } | Self::Put { v, .. } | Self::Recv { v, .. } | Self::Cancel { v, .. } | Self::Sources { v, .. } | Self::Usage { v, .. } => *v } }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Response {
    Artifact(Value),
    Progress { rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String, state: String, progress: BuildProgress },
    Uploaded { rid: u64, result: Value },
    Preflight { rid: u64, result: Value },
    Hello { rid: u64, machine: String, state_id: String, boot_id: String, now_ms: u64, deliver_dual: bool },
    Probe { rid: u64, projects: Vec<String>, systemd_persistent: bool, memory_mib: u64, tools: Vec<String>, machine: String, state_id: String, boot_id: String, now_ms: u64, stops_ms: Option<u64> },
    Accepted { rid: u64, run: String, attempt: u32, state: String, duplicate: bool },
    Queued { rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String, duplicate: bool, queue_position: usize, active_builds: usize, max_builds: usize },
    QueuedStatus { rid: u64, run: String, attempt: u32, epoch: u64, spec_sha: String, queue_position: usize, active_builds: usize, max_builds: usize },
    Status { rid: u64, run: String, attempt: u32, epoch: Option<u64>, spec_sha: Option<String>, state: String, outcome: Option<String>, exit_code: Option<i32>, active_secs: Option<u64> },
    Cancelled { rid: u64, state: String },
    Refused { rid: u64, reason: String },
    Conflict { rid: u64, reason: String },
    Denied { rid: u64, reason: String },
    Error { rid: u64, reason: String },
}

impl Response {
    pub fn to_value(&self) -> Value {
        match self {
            Self::Artifact(reply) => reply.clone(),
            Self::Progress { rid, run, attempt, epoch, spec_sha, state, progress } => json!({
                "rid":rid,"ok":true,"result":{"run":run,"attempt":attempt,"epoch":epoch,
                    "spec_sha":spec_sha,"state":state,"outcome":null,"exit_code":null,"progress":progress}
            }),
            Self::Uploaded { rid, result } => json!({"rid":rid,"ok":true,"result":result}),
            Self::Preflight { rid, result } => json!({"rid":rid,"ok":true,"result":result}),
            Self::Hello { rid, machine, state_id, boot_id, now_ms, deliver_dual } => {
                let mut caps = vec![
                    "hello", "probe", "preflight", "start", "status", "cancel", "recv", "storage",
                    "log", "sources", "put", aether_run::windows_release::CAPABILITY,
                    aether_run::BUILD_QUEUE_CAPABILITY, aether_run::usage::CAPABILITY,
                ];
                if *deliver_dual {
                    caps.push(aether_run::deliver::CAPABILITY);
                }
                json!({"rid":rid,"ok":true,"result":{"use":1,"min":1,"max":1,"machine":machine,"state_id":state_id,"boot_id":boot_id,"now_ms":now_ms,"caps":caps}})
            }
            Self::Probe { rid, projects, systemd_persistent, memory_mib, tools, machine, state_id, boot_id, now_ms, stops_ms } => {
                let mut reply = json!({"rid":rid,"ok":true,"result":{"role":"build","machine":machine,"projects":projects,"linux":cfg!(target_os="linux"),"arch":if cfg!(target_arch="x86_64") {"x64"} else {std::env::consts::ARCH},"systemd_persistent":systemd_persistent,"memory_mib":memory_mib,"tools":tools,"network":false,"spending":false,"state_id":state_id,"boot_id":boot_id,"now_ms":now_ms}});
                add_machine_facts(&mut reply["result"], *stops_ms);
                reply
            }
            Self::Accepted { rid, run, attempt, state, duplicate } => json!({"rid":rid,"ok":true,"result":{"state":state,"run":run,"attempt":attempt,"duplicate":duplicate}}),
            Self::Queued { rid, run, attempt, epoch, spec_sha, duplicate, queue_position, active_builds, max_builds } => json!({
                "rid": rid, "ok": true, "result": {
                    "run": run, "attempt": attempt, "epoch": epoch, "spec_sha": spec_sha,
                    "state": "queued", "duplicate": duplicate,
                    "queue_position": queue_position, "active_builds": active_builds, "max_builds": max_builds
                }
            }),
            Self::QueuedStatus { rid, run, attempt, epoch, spec_sha, queue_position, active_builds, max_builds } => json!({
                "rid": rid, "ok": true, "result": {
                    "run": run, "attempt": attempt, "epoch": epoch, "spec_sha": spec_sha,
                    "state": "queued", "outcome": null, "exit_code": null,
                    "queue_position": queue_position, "active_builds": active_builds, "max_builds": max_builds
                }
            }),
            Self::Status { rid, run, attempt, epoch, spec_sha, state, outcome, exit_code, active_secs } => {
                let mut response = json!({"rid":rid,"ok":true,"result":{"run":run,"attempt":attempt,
                    "epoch":epoch,"spec_sha":spec_sha,"state":state,"outcome":outcome,"exit_code":exit_code}});
                if let Some(seconds) = active_secs { response["result"]["active_secs"] = json!(seconds); }
                response
            }
            Self::Cancelled { rid, state } => json!({"rid":rid,"ok":true,"result":{"state":state}}),
            Self::Refused { rid, reason } => failure(*rid,"refused",reason),
            Self::Conflict { rid, reason } => failure(*rid,"conflict",reason),
            Self::Denied { rid, reason } => failure(*rid,"denied",reason),
            Self::Error { rid, reason } => failure(*rid,"error",reason),
        }
    }
}

/// What only a machine prepared by the installer of Aether can say. An older Aether does not read it.
fn add_machine_facts(result: &mut Value, stops_ms: Option<u64>) {
    if let Some(at) = stops_ms { result["stops_ms"] = json!(at); }
    if let Some(source) = option_env!("AETHER_NODE_SOURCE") { result["source"] = json!(source); }
}

fn memory_mib() -> u64 {
    fs::read_to_string("/proc/meminfo").ok().and_then(|s| s.lines().find_map(|l| l.strip_prefix("MemTotal:").and_then(|v| v.split_whitespace().next()).and_then(|n| n.parse::<u64>().ok()))).unwrap_or(0) / 1024
}

fn available_tools() -> Vec<String> {
    let mut tools = Vec::new();
    if std::env::current_exe().is_ok() { tools.push("aether-node".to_owned()); }
    for name in ["node", "npm", "git", "cargo", "rustc", "x86_64-w64-mingw32-gcc", "env", "timeout", "loginctl", "systemctl", "systemd-run", "true"] {
        if executable(Path::new("/usr/bin").join(name).as_path()) { tools.push(name.to_owned()); }
    }
    tools
}

fn executable(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.mode() & 0o111 != 0)
}

fn failure(rid: u64, code: &str, reason: &str) -> Value { json!({"rid":rid,"ok":false,"error":{"code":code,"reason":reason}}) }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnitState { Active, Inactive }

/// Narrow OS seam; implementations may only materialize an approved local commit and run the fixed recipe.
pub trait Backend {
    /// The production gate uses the kernel UUID; test backends need no host /proc access.
    fn boot_identity(&self) -> Result<String, String> { kernel_boot_identity() }
    fn systemd_persistent(&self) -> bool { false }
    fn has_mingw(&self) -> bool { executable(Path::new("/usr/bin/x86_64-w64-mingw32-gcc")) }
    fn validate_environment(&self, _: &str) -> Result<(), String> { Ok(()) }
    fn validate_recipe_environment(&self, run: &Run) -> Result<(), String> {
        self.validate_environment(&run.project)
    }
    fn validate_worker_environment(&self, run: &Run) -> Result<(), String> {
        self.validate_recipe_environment(run)
    }
    fn validate_target_space(&self, _: &Path) -> Result<(), String> { Ok(()) }
    fn validate_source(&self, repo: &Path, commit: &str) -> Result<(), String>;
    fn materialize(&self, repo: &Path, commit: &str, checkout: &Path) -> Result<(), String>;
    fn unit_state(&self, unit: &str) -> Result<UnitState, String>;
    fn start(&self, unit: &str, seconds: u64, exe: &Path, run: &str, attempt: u32, workdir: &Path) -> Result<(), String>;
    fn cancel(&self, unit: &str, grace_s: u32) -> Result<(), String>;
    fn run_recipe(&self, _: &Run, _: u32, _: &Path, _: u64, _: File) -> Result<RecipeOutcome, String> {
        Err("recipe execution unavailable".into())
    }
}

/// Terminal result of a fixed recipe. Inactivity is distinct from an exit
/// code so it cannot be mistaken for a failed test or successful build.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecipeOutcome {
    Exited(std::process::ExitStatus),
    IdleTimedOut,
    PermitTimedOut,
}

impl RecipeOutcome {
    fn at_finish(self, live: Result<bool, String>) -> Result<Self, String> {
        if live? { Ok(self) } else { Ok(Self::PermitTimedOut) }
    }

    fn invalid_evidence() -> Self {
        use std::os::unix::process::ExitStatusExt;
        // A clean exit is insufficient if the locks or release outputs changed.
        Self::Exited(std::process::ExitStatus::from_raw(1 << 8))
    }
}

fn idle_limit_allowed(recipe: &aether_run::Recipe, permit: &aether_run::Permit) -> bool {
    matches!((recipe.limits.idle_secs, permit.limits.idle_secs), (None, None) | (Some(900), Some(900)))
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Identity { version: u8, run: String, attempt: u32, epoch: u64, spec_sha: String, project: String,
    commit: String, destination: String, recipe: String, permit_deadline_ms: u64, max_active_secs: u64, max_log_mb: u32 }

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct State { version: u8, state: String, desired: String, at_ms: u64 }

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Launch { version: u8, unit: String, at_ms: u64 }

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Receipt { version: u8, run: String, attempt: u32, epoch: u64, outcome: String, exit_code: Option<i32>, at_ms: u64, spec_sha: String, #[serde(default)] active_secs: Option<u64> }

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Tombstone { version: u8, run: String, attempt: u32, epoch: u64, desired: String, at_ms: u64 }

pub struct Node<B: Backend> { config: Config, state_dir: PathBuf, backend: B, gated_start_origin: Option<budget::Origin> }

impl<B: Backend> Node<B> {
    pub fn new(config: Config, state_dir: PathBuf, backend: B) -> Result<Self, String> {
        config.validate()?;
        ensure_private_dir(&state_dir).map_err(|_| "state directory unavailable".to_owned())?;
        let node = Self { config, state_dir, backend, gated_start_origin: None };
        ensure_private_dir(&node.state_dir.join("runs")).map_err(|_| "state directory unavailable".to_owned())?;
        Ok(node)
    }

    pub fn backend(&self) -> &B { &self.backend }

    pub fn handle(&self, request: Request) -> Response {
        let rid = request.rid();
        if request.version() != VERSION { return Response::Denied { rid, reason: "unsupported_version".into() }; }
        match request {
            Request::Hello { .. } => match remote_facts(&self.state_dir, true, self.backend.boot_identity()) {
                Ok((state_id, boot_id, now_ms)) => Response::Hello {
                    rid, machine: self.config.machine.clone(), state_id, boot_id, now_ms,
                    deliver_dual: self.backend.has_mingw(),
                },
                Err(_) => Response::Denied { rid, reason: "state_changed".into() },
            },
            Request::Probe { .. } => match remote_facts(&self.state_dir, false, self.backend.boot_identity()) {
                Ok((state_id, boot_id, now_ms)) => Response::Probe { rid, projects: self.config.projects.keys().cloned().collect(), systemd_persistent: self.backend.systemd_persistent(), memory_mib: memory_mib(), tools: available_tools(), machine: self.config.machine.clone(), state_id, boot_id, now_ms, stops_ms: power::stops_ms(now_ms) },
                Err(_) => Response::Denied { rid, reason: "state_changed".into() },
            },
            Request::Usage { .. } => Response::Artifact(usage::reply(rid, &self.config.machine, &self.state_dir)),
            Request::Put { upload, .. } => {
                let Some(policy) = self.config.projects.get(&upload.project).filter(|p| p.allow_import) else {
                    return Response::Denied { rid, reason: "import_not_allowed".into() };
                };
                match incoming::accept(&self.state_dir, &policy.source_bare, &self.config.machine, "build", &upload, now_ms()) {
                    Ok(result) => Response::Uploaded { rid, result },
                    Err(_) => Response::Denied { rid, reason: "import_rejected".into() },
                }
            }
            Request::Preflight { run, attempt, epoch, spec_sha, spec, .. } => self.preflight(rid, run, attempt, epoch, spec_sha, spec),
            Request::Start { run, attempt, epoch, spec_sha, spec, approval, queue, .. } => self.start(rid, run, attempt, epoch, spec_sha, spec, approval, queue),
            Request::Recv { run,attempt,epoch,spec_sha,file,offset,.. } =>
                Response::Artifact(artifacts::receive(self,rid,&run,attempt,epoch,&spec_sha,&file,offset)),
            Request::Storage { run, attempt, epoch, spec_sha, .. } =>
                Response::Artifact(storage::inspect(self, rid, &run, attempt, epoch, &spec_sha)),
            Request::Log { run, attempt, epoch, spec_sha, .. } =>
                Response::Artifact(storage::log(self, rid, &run, attempt, epoch, &spec_sha)),
            Request::Sources { project, commits, .. } => {
                let Some(policy) = self.config.projects.get(&project) else {
                    return Response::Denied { rid, reason: "project_not_allowed".into() };
                };
                match incoming::known(&self.state_dir, &policy.source_bare, &project, &commits, policy.allow_import) {
                    Ok(result) => Response::Artifact(json!({"rid":rid,"ok":true,"result":result})),
                    Err(_) => Response::Denied { rid, reason: "source_unavailable".into() },
                }
            }
            Request::Status { run, attempt, epoch, .. } => self.status(rid, run, attempt, epoch),
            Request::Cancel { run, attempt, epoch, mode, grace_s, .. } => self.cancel(rid, run, attempt, epoch, mode, grace_s),
        }
    }

    fn preflight(&self, rid: u64, run_id: String, attempt: u32, epoch: u64, spec_sha: String, spec: String) -> Response {
        let (run, project, recipe) = match preflight::inspect(&self.config, &run_id, attempt, epoch, &spec_sha, &spec) {
            Ok(checked) => checked,
            Err(reason) => return Response::Denied { rid, reason },
        };
        if clock_ms().is_none_or(|now| run.permit.deadline_ms.saturating_sub(now) < 1000) {
            return Response::Denied { rid, reason: "permit_expired".into() };
        }
        // Advisory only. Start repeats admission and holds its own lock when reserving.
        let environment = preflight::environment_status(recipe, self.backend.validate_recipe_environment(&run));
        let systemd = self.backend.systemd_persistent();
        let space = self.backend.validate_target_space(&self.state_dir).is_ok();
        let source = incoming::source_for(&self.state_dir, &project.source_bare, &run.project,
            &run.source_sha, &self.config.machine, "build", project.allow_import)
            .is_ok_and(|repo| self.backend.validate_source(&repo, &run.source_sha).is_ok());
        let capacity = self.inspect_capacity();
        Response::Preflight { rid, result: json!({
            "run": run.id, "attempt": 1, "epoch": run.epoch, "spec_sha": spec_sha,
            "machine": self.config.machine, "project": run.project, "commit": run.source_sha,
            "recipe": recipe, "environment": environment, "systemd": systemd,
            "space": space, "source": source, "busy": capacity.busy(),
            "active_builds": capacity.active,
            "queued_builds": capacity.queued,
            "max_builds": queue::MAX_ACTIVE_BUILDS
        }) }
    }

    #[allow(clippy::too_many_arguments)]
    fn start(&self, rid: u64, run_id: String, attempt: u32, epoch: u64, spec_sha: String, spec: String, approval: Approval, allow_queue: bool) -> Response {
        let (run, project, recipe) = match preflight::inspect(&self.config, &run_id, attempt, epoch, &spec_sha, &spec) {
            Ok(checked) => checked,
            Err(reason) => return Response::Denied { rid, reason },
        };
        let origin = self.gated_start_origin;
        let boot = match self.backend.boot_identity() {
            Ok(value) if lower_hex(&value, 32) => value,
            _ => return Response::Denied { rid, reason: "clock_doubtful".into() },
        };
        let permit = match budget::Budget::issue(origin, &run, attempt, &spec_sha, &boot) {
            Ok(value) => value,
            Err(reason) => return Response::Denied { rid, reason: budget::denial(&reason).into() },
        };
        if let Err(reason) = self.backend.validate_recipe_environment(&run) { return Response::Denied { rid, reason: format!("build_environment_unavailable: {reason}") }; }
        if !self.backend.systemd_persistent() { return Response::Denied { rid, reason: "worker_not_viable".into() }; }
        let recipe_sha = sha256(&serde_json::to_vec(&run.recipe).unwrap_or_default());
        let binding = ApprovalBinding { project: run.project.clone(), source_sha: run.source_sha.clone(), destination: run.destination.clone(),
            recipe_sha, limits: run.permit.limits.clone() };
        let effective_ms = match permit.effective_ms() {
            Ok(value) => value,
            Err(reason) => return Response::Denied { rid, reason: budget::denial(&reason).into() },
        };
        if !approval.matches(spec.as_bytes(), &binding, effective_ms) { return Response::Denied { rid, reason: "approval_missing_mismatched_or_expired".into() }; }
        let remaining = match permit.remaining_secs() { Ok(value) => value, Err(reason) => return Response::Denied { rid, reason: budget::denial(&reason).into() } };
        let Ok(source) = incoming::source_for(&self.state_dir, &project.source_bare, &run.project,
            &run.source_sha, &self.config.machine, "build", project.allow_import) else {
            return Response::Denied { rid, reason: "commit_not_available_locally".into() };
        };
        if self.backend.validate_source(&source, &run.source_sha).is_err() { return Response::Denied { rid, reason: "commit_not_available_locally".into() }; }
        let lock_guard = match worker_lock(&self.state_dir.join("serve.lock")) { Ok(v) => v, Err(_) => return Response::Error { rid, reason: "state_busy".into() } };
        if !safe_directory_chain(&self.state_dir, &self.state_dir.join("runs")) {
            return Response::Error { rid, reason: "state_unavailable".into() };
        }
        let run_dir = self.state_dir.join("runs").join(&run_id);
        if ensure_private_dir(&run_dir).is_err() { return Response::Error { rid, reason: "state_unavailable".into() }; }
        let attempt_dir = run_dir.join(attempt.to_string());
        let tombstone = run_dir.join(format!("cancelled-{attempt}.json"));
        if path_present_or_unavailable(&tombstone) {
            let record: Tombstone = match read_json(&tombstone) { Ok(record) => record, Err(_) => return Response::Conflict { rid, reason: "tombstone_unreadable".into() } };
            if record.version != 1 || record.run != run_id || record.attempt != attempt || record.desired != "stop" { return Response::Conflict { rid, reason: "tombstone_identity_mismatch".into() }; }
            return if record.epoch == epoch { Response::Refused { rid, reason: "cancelled_before_start".into() } } else { Response::Denied { rid, reason: "old_epoch".into() } };
        }
        let unit = unit_name(&run_id, attempt);
        if path_present_or_unavailable(&attempt_dir) {
            return self.existing_start(rid, &attempt_dir, &unit, &run, attempt, &spec_sha);
        }
        let capacity = self.inspect_capacity();
        if capacity.corrupt { return Response::Refused { rid, reason: "worker_busy".into() }; }
        let immediate = capacity.active < queue::MAX_ACTIVE_BUILDS && capacity.queued == 0;
        if !immediate && !allow_queue { return Response::Refused { rid, reason: "worker_busy".into() }; }
        if immediate && self.backend.validate_target_space(&run_dir).is_err() && (!allow_queue || capacity.active == 0) {
            return Response::Denied { rid, reason: "target_volume_below_safe_free_space".into() };
        }
        if !immediate {
            let q = match queue::BuildQueue::load(&self.state_dir) {
                Ok(q) => q,
                Err(_) => return Response::Error { rid, reason: "queue_state_unreadable".into() },
            };
            if q.is_full() { return Response::Refused { rid, reason: "build_queue_full".into() }; }
        }
        let staging = run_dir.join(format!(".{attempt}.pending"));
        if path_present_or_unavailable(&staging) { return Response::Conflict { rid, reason: "incomplete_creation_requires_reconciliation".into() }; }
        if fs::create_dir(&staging).is_err() || fs::set_permissions(&staging, fs::Permissions::from_mode(0o700)).is_err() {
            return Response::Conflict { rid, reason: "attempt_already_exists".into() };
        }
        // Release serve.lock while materializing the checkout so concurrent builds and polls stay responsive.
        drop(lock_guard);
        let identity = Identity { version: 1, run: run_id.clone(), attempt, epoch, spec_sha: spec_sha.clone(), project: run.project.clone(),
            commit: run.source_sha.clone(), destination: run.destination.clone(), recipe: recipe.into(),
            permit_deadline_ms: run.permit.deadline_ms, max_active_secs: run.permit.limits.time_secs.min(run.recipe.limits.time_secs),
            max_log_mb: run.permit.limits.log_mb.min(run.recipe.limits.log_mb) };
        let checkout = staging.join("checkout");
        let evidence = staging.join("evidence");
        if fs::create_dir(&checkout).is_err() || fs::set_permissions(&checkout, fs::Permissions::from_mode(0o700)).is_err()
            || fs::create_dir(&evidence).is_err() || fs::set_permissions(&evidence, fs::Permissions::from_mode(0o700)).is_err()
            || self.backend.materialize(&source, &run.source_sha, &checkout).is_err()
            || write_json_atomic(&staging, "owner.json", &identity).is_err()
            || write_json_atomic(&staging, "approval.json", &approval).is_err()
            || write_bytes_atomic(&staging, "spec.json", spec.as_bytes()).is_err()
            || path_present_or_unavailable(&staging.join("budget.json"))
            || permit.publish(&staging).is_err()
            || sync_dir(&staging).is_err()
        { return Response::Error { rid, reason: "attempt_preparation_failed".into() }; }

        let lock_guard = match worker_lock(&self.state_dir.join("serve.lock")) { Ok(v) => v, Err(_) => return Response::Error { rid, reason: "state_busy".into() } };
        if path_present_or_unavailable(&tombstone) {
            let _ = fs::remove_dir_all(&staging);
            let record: Tombstone = match read_json(&tombstone) { Ok(record) => record, Err(_) => return Response::Conflict { rid, reason: "tombstone_unreadable".into() } };
            if record.version != 1 || record.run != run_id || record.attempt != attempt || record.desired != "stop" { return Response::Conflict { rid, reason: "tombstone_identity_mismatch".into() }; }
            return if record.epoch == epoch { Response::Refused { rid, reason: "cancelled_before_start".into() } } else { Response::Denied { rid, reason: "old_epoch".into() } };
        }
        if path_present_or_unavailable(&attempt_dir) {
            let _ = fs::remove_dir_all(&staging);
            return self.existing_start(rid, &attempt_dir, &unit, &run, attempt, &spec_sha);
        }
        let capacity = self.inspect_capacity();
        if capacity.corrupt {
            let _ = fs::remove_dir_all(&staging);
            return Response::Refused { rid, reason: "worker_busy".into() };
        }
        let want_immediate = capacity.active < queue::MAX_ACTIVE_BUILDS && capacity.queued == 0;
        let has_space = !want_immediate || self.backend.validate_target_space(&run_dir).is_ok();
        if want_immediate && has_space {
            if fs::rename(&staging, &attempt_dir).is_err() || sync_dir(&run_dir).is_err() {
                return Response::Conflict { rid, reason: "attempt_publish_uncertain".into() };
            }
            if write_json_atomic(&attempt_dir, "launch.json", &json!({"version":1,"unit":unit,"atMs":now_ms()})).is_err() {
                return Response::Conflict { rid, reason: "launch_reservation_uncertain".into() };
            }
            let exe = match std::env::current_exe() { Ok(p) => p, Err(_) => return Response::Error { rid, reason: "node_executable_unavailable".into() } };
            let remaining = match permit.remaining_secs() {
                Ok(value) if permit.effective_ms().is_ok_and(|now| approval.matches(spec.as_bytes(), &binding, now)) =>
                    value.min(remaining),
                _ => {
                    // The reservation is durable but we have not contacted the manager.
                    if self.mark_outcome(&attempt_dir, &identity, "refused").is_err() {
                        return Response::Conflict { rid, reason: "launch_reservation_uncertain".into() };
                    }
                    return Response::Denied { rid, reason: "permit_expired".into() };
                }
            };
            drop(lock_guard);
            return match self.backend.start(&unit, remaining, &exe, &run_id, attempt, &attempt_dir.join("checkout")) {
                Ok(()) => Response::Accepted { rid, run: run_id, attempt, state: "accepted".into(), duplicate: false },
                Err(_) => match self.backend.unit_state(&unit) {
                    Ok(UnitState::Active) => Response::Accepted { rid, run: run_id, attempt, state: "accepted".into(), duplicate: true },
                    _ => Response::Status { rid, run: run_id, attempt, epoch: Some(epoch), spec_sha: Some(spec_sha), state: "uncertain".into(), outcome: None, exit_code: None, active_secs: None },
                },
            };
        }
        if !allow_queue {
            let _ = fs::remove_dir_all(&staging);
            return if want_immediate && !has_space {
                Response::Denied { rid, reason: "target_volume_below_safe_free_space".into() }
            } else {
                Response::Refused { rid, reason: "worker_busy".into() }
            };
        }
        if want_immediate && !has_space && capacity.active == 0 {
            let _ = fs::remove_dir_all(&staging);
            return Response::Denied { rid, reason: "target_volume_below_safe_free_space".into() };
        }
        let origin_wall = permit.origin_wall_ms();
        let origin_boot = permit.origin_boot_ms();
        let mut q_deadline = origin_wall
            .saturating_add(queue::MAX_QUEUE_WAIT_SECS.saturating_mul(1000))
            .min(run.permit.deadline_ms);
        if let Some(stops_ms) = power::stops_ms(origin_wall) {
            q_deadline = q_deadline.min(stops_ms.saturating_sub(queue::STOP_MARGIN_MS));
        }
        if q_deadline <= origin_wall {
            let _ = fs::remove_dir_all(&staging);
            return Response::Denied { rid, reason: "permit_expired".into() };
        }
        let mut q = match queue::BuildQueue::load(&self.state_dir) {
            Ok(q) => q,
            Err(_) => {
                let _ = fs::remove_dir_all(&staging);
                return Response::Error { rid, reason: "queue_state_unreadable".into() };
            }
        };
        if q.is_full() {
            let _ = fs::remove_dir_all(&staging);
            return Response::Refused { rid, reason: "build_queue_full".into() };
        }
        let queued_state = State { version: 1, state: "queued".into(), desired: "run".into(), at_ms: now_ms() };
        if write_json_atomic(&staging, "state.json", &queued_state).is_err() || sync_dir(&staging).is_err() {
            let _ = fs::remove_dir_all(&staging);
            return Response::Error { rid, reason: "attempt_preparation_failed".into() };
        }
        if fs::rename(&staging, &attempt_dir).is_err() || sync_dir(&run_dir).is_err() {
            return Response::Conflict { rid, reason: "attempt_publish_uncertain".into() };
        }
        let entry = queue::QueueEntry {
            run: run_id.clone(),
            attempt,
            epoch,
            spec_sha: spec_sha.clone(),
            enqueued_ms: origin_wall,
            enqueued_boot_ms: origin_boot,
            queue_deadline_ms: q_deadline,
        };
        let pos = match q.push(entry).and_then(|pos| q.save(&self.state_dir).map(|()| pos)) {
            Ok(pos) => pos,
            Err(_) => {
                let _ = self.mark_outcome(&attempt_dir, &identity, "refused");
                let _ = replace_json_atomic(&attempt_dir, "state.json", &State { version: 1, state: "ended".into(), desired: "stop".into(), at_ms: now_ms() });
                return Response::Error { rid, reason: "queue_state_write_failed".into() };
            }
        };
        Response::Queued {
            rid,
            run: run_id,
            attempt,
            epoch,
            spec_sha,
            duplicate: false,
            queue_position: pos,
            active_builds: capacity.active,
            max_builds: queue::MAX_ACTIVE_BUILDS,
        }
    }

    fn existing_start(&self, rid: u64, dir: &Path, unit: &str, run: &Run, attempt: u32, digest: &str) -> Response {
        if !safe_directory_chain(&self.state_dir, dir) {
            return Response::Conflict { rid, reason: "attempt_identity_unreadable".into() };
        }
        let identity: Identity = match read_json(&dir.join("owner.json")) { Ok(v) => v, Err(_) => return Response::Conflict { rid, reason: "attempt_identity_unreadable".into() } };
        if identity.version != 1 || identity.spec_sha != digest || identity.run != run.id || identity.attempt != attempt || identity.epoch != run.epoch
            || identity.project != run.project || identity.commit != run.source_sha || identity.destination != run.destination || !owner_matches_policy(dir, &identity, &self.config) {
            return Response::Conflict { rid, reason: "attempt_identity_mismatch".into() };
        }
        if path_present_or_unavailable(&dir.join("receipt.json")) {
            let receipt: Receipt = match read_json(&dir.join("receipt.json")) { Ok(receipt) => receipt, Err(_) => return Response::Conflict { rid, reason: "receipt_unreadable".into() } };
            if !receipt_matches(&receipt, &identity) { return Response::Conflict { rid, reason: "receipt_identity_mismatch".into() }; }
            return Response::Status { rid, run: run.id.clone(), attempt, epoch: Some(identity.epoch), spec_sha: Some(identity.spec_sha.clone()), state: "ended".into(), outcome: Some(receipt.outcome), exit_code: receipt.exit_code, active_secs: receipt.active_secs };
        }
        if path_present_or_unavailable(&dir.join("state.json")) {
            let current: State = match read_json(&dir.join("state.json")) { Ok(state) => state, Err(_) => return Response::Conflict { rid, reason: "attempt_state_unreadable".into() } };
            if current.version != 1 || !matches!(current.desired.as_str(), "run" | "stop") { return Response::Conflict { rid, reason: "attempt_state_invalid".into() }; }
            if current.state == "queued" && !path_present_or_unavailable(&dir.join("launch.json")) {
                let q = match queue::BuildQueue::load(&self.state_dir) {
                    Ok(q) => q,
                    Err(_) => return Response::Conflict { rid, reason: "queue_state_unreadable".into() },
                };
                let Some(pos) = q.position(&run.id, attempt) else {
                    return Response::Conflict { rid, reason: "queue_state_mismatch".into() };
                };
                let capacity = self.inspect_capacity();
                return Response::Queued {
                    rid,
                    run: run.id.clone(),
                    attempt,
                    epoch: identity.epoch,
                    spec_sha: identity.spec_sha,
                    duplicate: true,
                    queue_position: pos,
                    active_builds: capacity.active,
                    max_builds: queue::MAX_ACTIVE_BUILDS,
                };
            }
            if current.state == "accepted" && path_present_or_unavailable(&dir.join("launch.json")) {
                return match self.backend.unit_state(unit) {
                    Ok(UnitState::Active) => Response::Accepted { rid, run: run.id.clone(), attempt, state: "accepted".into(), duplicate: true },
                    Ok(UnitState::Inactive) | Err(_) => Response::Status { rid, run: run.id.clone(), attempt, epoch: Some(identity.epoch), spec_sha: Some(identity.spec_sha.clone()), state: "uncertain".into(), outcome: None, exit_code: None, active_secs: None },
                };
            }
            return match self.backend.unit_state(unit) {
                Ok(UnitState::Active) => Response::Accepted { rid, run: run.id.clone(), attempt, state: "running".into(), duplicate: true },
                Ok(UnitState::Inactive) => {
                    let outcome = if current.desired == "stop" { "refused" } else { "lost" };
                    if self.mark_outcome(dir, &identity, outcome).is_err() {
                        return Response::Error { rid, reason: "terminal_receipt_write_failed".into() };
                    }
                    Response::Status { rid, run: run.id.clone(), attempt, epoch: Some(identity.epoch), spec_sha: Some(identity.spec_sha.clone()), state: "ended".into(), outcome: Some(outcome.into()), exit_code: None, active_secs: None }
                }
                Err(_) => Response::Status { rid, run: run.id.clone(), attempt, epoch: Some(identity.epoch), spec_sha: Some(identity.spec_sha.clone()), state: "uncertain".into(), outcome: None, exit_code: None, active_secs: None },
            };
        }
        match self.backend.unit_state(unit) {
            Ok(UnitState::Active) => Response::Accepted { rid, run: run.id.clone(), attempt, state: "accepted".into(), duplicate: true },
            Err(_) => Response::Status { rid, run: run.id.clone(), attempt, epoch: Some(identity.epoch), spec_sha: Some(identity.spec_sha.clone()), state: "uncertain".into(), outcome: None, exit_code: None, active_secs: None },
            Ok(UnitState::Inactive) if path_present_or_unavailable(&dir.join("launch.json")) => Response::Status { rid, run: run.id.clone(), attempt, epoch: Some(identity.epoch), spec_sha: Some(identity.spec_sha.clone()), state: "uncertain".into(), outcome: None, exit_code: None, active_secs: None },
            Ok(UnitState::Inactive) => Response::Status { rid, run: run.id.clone(), attempt, epoch: Some(identity.epoch), spec_sha: Some(identity.spec_sha), state: "offered".into(), outcome: None, exit_code: None, active_secs: None },
        }
    }

    fn status(&self, rid: u64, run: String, attempt: u32, epoch: u64) -> Response {
        if !valid_run_id(&run) || attempt == 0 || epoch == 0 { return Response::Denied { rid, reason: "invalid_identity".into() }; }
        let mut lock_guard = match worker_lock(&self.state_dir.join("serve.lock")) { Ok(v) => v, Err(_) => return Response::Error { rid, reason: "state_busy".into() } };
        let run_dir = self.state_dir.join("runs").join(&run);
        let dir = run_dir.join(attempt.to_string());
        if !safe_directory_chain(&self.state_dir, &self.state_dir.join("runs"))
            || (path_present_or_unavailable(&run_dir) && !safe_directory_chain(&self.state_dir, &run_dir))
            || (path_present_or_unavailable(&dir) && !safe_directory_chain(&self.state_dir, &dir)) {
            return Response::Conflict { rid, reason: "attempt_identity_unreadable".into() };
        }
        if !path_present_or_unavailable(&dir) {
            let tombstone_path = run_dir.join(format!("cancelled-{attempt}.json"));
            if path_present_or_unavailable(&tombstone_path) {
                let tombstone: Tombstone = match read_json(&tombstone_path) { Ok(value) => value, Err(_) => return Response::Conflict { rid, reason: "tombstone_unreadable".into() } };
                if tombstone.version != 1 || tombstone.run != run || tombstone.attempt != attempt || tombstone.desired != "stop" { return Response::Conflict { rid, reason: "tombstone_identity_mismatch".into() }; }
                if tombstone.epoch != epoch { return Response::Denied { rid, reason: "old_epoch".into() }; }
                return Response::Status { rid, run, attempt, epoch: Some(tombstone.epoch), spec_sha: None, state: "ended".into(), outcome: Some("refused".into()), exit_code: None, active_secs: None };
            }
            return Response::Status { rid, run, attempt, epoch: None, spec_sha: None, state: "not_found".into(), outcome: None, exit_code: None, active_secs: None };
        }
        let identity: Identity = match read_json(&dir.join("owner.json")) { Ok(v) => v, Err(_) => return Response::Conflict { rid, reason: "attempt_identity_unreadable".into() } };
        if identity.version != 1 || identity.run != run || identity.attempt != attempt { return Response::Conflict { rid, reason: "attempt_identity_mismatch".into() }; }
        if !owner_matches_policy(&dir, &identity, &self.config) { return Response::Conflict { rid, reason: "attempt_identity_mismatch".into() }; }
        if epoch != identity.epoch { return Response::Denied { rid, reason: "old_epoch".into() }; }
        if path_present_or_unavailable(&dir.join("receipt.json")) {
            let receipt: Receipt = match read_json(&dir.join("receipt.json")) { Ok(receipt) => receipt, Err(_) => return Response::Conflict { rid, reason: "receipt_unreadable".into() } };
            if !receipt_matches(&receipt, &identity) { return Response::Conflict { rid, reason: "receipt_identity_mismatch".into() }; }
            return Response::Status { rid, run, attempt, epoch: Some(identity.epoch), spec_sha: Some(identity.spec_sha.clone()), state: "ended".into(), outcome: Some(receipt.outcome), exit_code: receipt.exit_code, active_secs: receipt.active_secs };
        }
        let proof_epoch = Some(identity.epoch);
        let proof_sha = Some(identity.spec_sha.clone());
        if !path_present_or_unavailable(&dir.join("state.json")) {
            return match self.backend.unit_state(&unit_name(&run, attempt)) {
                Ok(UnitState::Active) => Response::Status { rid, run, attempt, epoch: proof_epoch, spec_sha: proof_sha, state: "accepted".into(), outcome: None, exit_code: None, active_secs: None },
                Ok(UnitState::Inactive) if path_present_or_unavailable(&dir.join("launch.json")) => Response::Status { rid, run, attempt, epoch: proof_epoch, spec_sha: proof_sha, state: "uncertain".into(), outcome: None, exit_code: None, active_secs: None },
                Ok(UnitState::Inactive) => Response::Status { rid, run, attempt, epoch: proof_epoch, spec_sha: proof_sha, state: "offered".into(), outcome: None, exit_code: None, active_secs: None },
                Err(_) => Response::Status { rid, run, attempt, epoch: proof_epoch, spec_sha: proof_sha, state: "uncertain".into(), outcome: None, exit_code: None, active_secs: None },
            };
        }
        let mut current: State = match read_json(&dir.join("state.json")) { Ok(state) => state, Err(_) => return Response::Conflict { rid, reason: "attempt_state_unreadable".into() } };
        if current.version != 1 || !matches!(current.desired.as_str(), "run" | "stop") { return Response::Conflict { rid, reason: "attempt_state_invalid".into() }; }
        if current.state == "queued" && !path_present_or_unavailable(&dir.join("launch.json")) {
            // Reconcile any dead active units and promote FIFO heads before reporting queue position.
            drop(lock_guard);
            let _ = self.reconcile_and_promote();
            lock_guard = match worker_lock(&self.state_dir.join("serve.lock")) { Ok(v) => v, Err(_) => return Response::Error { rid, reason: "state_busy".into() } };
            if path_present_or_unavailable(&dir.join("receipt.json")) {
                let receipt: Receipt = match read_json(&dir.join("receipt.json")) { Ok(receipt) => receipt, Err(_) => return Response::Conflict { rid, reason: "receipt_unreadable".into() } };
                if !receipt_matches(&receipt, &identity) { return Response::Conflict { rid, reason: "receipt_identity_mismatch".into() }; }
                return Response::Status { rid, run, attempt, epoch: proof_epoch, spec_sha: proof_sha, state: "ended".into(), outcome: Some(receipt.outcome), exit_code: receipt.exit_code, active_secs: receipt.active_secs };
            }
            current = match read_json(&dir.join("state.json")) { Ok(state) => state, Err(_) => return Response::Conflict { rid, reason: "attempt_state_unreadable".into() } };
            if current.version != 1 || !matches!(current.desired.as_str(), "run" | "stop") { return Response::Conflict { rid, reason: "attempt_state_invalid".into() }; }
            if current.state == "queued" && !path_present_or_unavailable(&dir.join("launch.json")) {
                let q = match queue::BuildQueue::load(&self.state_dir) {
                    Ok(q) => q,
                    Err(_) => return Response::Conflict { rid, reason: "queue_state_unreadable".into() },
                };
                let Some(pos) = q.position(&run, attempt) else {
                    return Response::Conflict { rid, reason: "queue_state_mismatch".into() };
                };
                let capacity = self.inspect_capacity();
                return Response::QueuedStatus {
                    rid,
                    run,
                    attempt,
                    epoch: identity.epoch,
                    spec_sha: identity.spec_sha,
                    queue_position: pos,
                    active_builds: capacity.active,
                    max_builds: queue::MAX_ACTIVE_BUILDS,
                };
            }
        }
        if current.state == "accepted" && path_present_or_unavailable(&dir.join("launch.json")) {
            return match self.backend.unit_state(&unit_name(&run, attempt)) {
                Ok(UnitState::Active) => Response::Status { rid, run, attempt, epoch: proof_epoch, spec_sha: proof_sha, state: "accepted".into(), outcome: None, exit_code: None, active_secs: None },
                Ok(UnitState::Inactive) | Err(_) => Response::Status { rid, run, attempt, epoch: proof_epoch, spec_sha: proof_sha, state: "uncertain".into(), outcome: None, exit_code: None, active_secs: None },
            };
        }
        match self.backend.unit_state(&unit_name(&run, attempt)) {
            Ok(UnitState::Active) => {
                let state = if current.desired == "stop" { "stopping" } else { "running" };
                let progress = progress::read(&dir,&run,attempt,identity.epoch,&identity.spec_sha, &identity.recipe,
                    u64::from(identity.max_log_mb) * 1024 * 1024,now_ms());
                if let Some(progress) = progress {
                    Response::Progress { rid, run, attempt, epoch: identity.epoch, spec_sha: identity.spec_sha,
                        state: state.into(), progress }
                } else {
                    Response::Status { rid, run, attempt, epoch: proof_epoch, spec_sha: proof_sha, state: state.into(), outcome: None, exit_code: None, active_secs: None }
                }
            }
            Ok(UnitState::Inactive) => {
                let outcome = if current.desired == "stop" { "refused" } else { "lost" };
                if self.mark_outcome(&dir, &identity, outcome).is_err() {
                    return Response::Error { rid, reason: "terminal_receipt_write_failed".into() };
                }
                let _ = replace_json_atomic(&dir, "state.json", &State { version: 1, state: "ended".into(), desired: current.desired, at_ms: now_ms() });
                drop(lock_guard);
                let _ = self.promote_queued();
                Response::Status { rid, run, attempt, epoch: proof_epoch, spec_sha: proof_sha, state: "ended".into(), outcome: Some(outcome.into()), exit_code: None, active_secs: None }
            }
            Err(_) => Response::Status { rid, run, attempt, epoch: proof_epoch, spec_sha: proof_sha, state: "uncertain".into(), outcome: None, exit_code: None, active_secs: None },
        }
    }

    fn cancel(&self, rid: u64, run: String, attempt: u32, epoch: u64, _mode: CancelMode, grace_s: u32) -> Response {
        if !valid_run_id(&run) || attempt == 0 || epoch == 0 || grace_s == 0 || grace_s > MAX_GRACE_SECS {
            return Response::Denied { rid, reason: "invalid_cancel".into() };
        }
        let lock_guard = match worker_lock(&self.state_dir.join("serve.lock")) { Ok(v) => v, Err(_) => return Response::Error { rid, reason: "state_busy".into() } };
        let run_dir = self.state_dir.join("runs").join(&run);
        if !safe_directory_chain(&self.state_dir, &self.state_dir.join("runs")) || ensure_private_dir(&run_dir).is_err() {
            return Response::Error { rid, reason: "state_unavailable".into() };
        }
        let dir = run_dir.join(attempt.to_string());
        if !path_present_or_unavailable(&dir) {
            let tombstone = run_dir.join(format!("cancelled-{attempt}.json"));
            if path_present_or_unavailable(&tombstone) {
                let record: Tombstone = match read_json(&tombstone) { Ok(record) => record, Err(_) => return Response::Conflict { rid, reason: "tombstone_unreadable".into() } };
                if record.version != 1 || record.run != run || record.attempt != attempt || record.desired != "stop" { return Response::Conflict { rid, reason: "tombstone_identity_mismatch".into() }; }
                return if record.epoch == epoch { Response::Cancelled { rid, state: "refused".into() } } else { Response::Denied { rid, reason: "old_epoch".into() } };
            }
            let record = Tombstone { version: 1, run: run.clone(), attempt, epoch, desired: "stop".into(), at_ms: now_ms() };
            return match write_json_atomic(&run_dir, &format!("cancelled-{attempt}.json"), &record) {
                Ok(()) => Response::Cancelled { rid, state: "refused".into() },
                Err(_) => Response::Error { rid, reason: "tombstone_write_failed".into() },
            };
        }
        if !safe_directory_chain(&self.state_dir, &dir) {
            return Response::Conflict { rid, reason: "attempt_identity_unreadable".into() };
        }
        let identity: Identity = match read_json(&dir.join("owner.json")) { Ok(v) => v, Err(_) => return Response::Conflict { rid, reason: "attempt_identity_unreadable".into() } };
        if identity.version != 1 || identity.run != run || identity.attempt != attempt { return Response::Conflict { rid, reason: "attempt_identity_mismatch".into() }; }
        if !owner_matches_policy(&dir, &identity, &self.config) { return Response::Conflict { rid, reason: "attempt_identity_mismatch".into() }; }
        if epoch != identity.epoch { return Response::Denied { rid, reason: "old_epoch".into() }; }
        if path_present_or_unavailable(&dir.join("receipt.json")) {
            let receipt: Receipt = match read_json(&dir.join("receipt.json")) { Ok(receipt) => receipt, Err(_) => return Response::Conflict { rid, reason: "receipt_unreadable".into() } };
            return if receipt_matches(&receipt, &identity) { Response::Cancelled { rid, state: "ended".into() } } else { Response::Conflict { rid, reason: "receipt_identity_mismatch".into() } };
        }
        if !path_present_or_unavailable(&dir.join("launch.json")) && path_present_or_unavailable(&dir.join("state.json")) {
            if let Ok(current) = read_json::<State>(&dir.join("state.json")) {
                if current.version == 1 && current.state == "queued" {
                    let mut q = match queue::BuildQueue::load(&self.state_dir) {
                        Ok(q) => q,
                        Err(_) => return Response::Conflict { rid, reason: "queue_state_unreadable".into() },
                    };
                    q.remove(&run, attempt);
                    if q.save(&self.state_dir).is_err() {
                        return Response::Error { rid, reason: "queue_state_write_failed".into() };
                    }
                    if self.mark_outcome(&dir, &identity, "refused").is_err() {
                        return Response::Error { rid, reason: "terminal_receipt_write_failed".into() };
                    }
                    let ended = State { version: 1, state: "ended".into(), desired: "stop".into(), at_ms: now_ms() };
                    if replace_json_atomic(&dir, "state.json", &ended).is_err() {
                        return Response::Error { rid, reason: "cancel_state_write_failed".into() };
                    }
                    drop(lock_guard);
                    let _ = self.promote_queued();
                    return Response::Cancelled { rid, state: "ended".into() };
                }
            }
        }
        let state = State { version: 1, state: "stopping".into(), desired: "stop".into(), at_ms: now_ms() };
        let saved = if path_present_or_unavailable(&dir.join("state.json")) { replace_json_atomic(&dir, "state.json", &state) } else { write_json_atomic(&dir, "state.json", &state) };
        if saved.is_err() { return Response::Error { rid, reason: "cancel_state_write_failed".into() }; }
        drop(lock_guard);
        match self.backend.cancel(&unit_name(&run, attempt), grace_s) {
            Ok(()) => Response::Cancelled { rid, state: "stopping".into() },
            Err(_) => Response::Status { rid, run, attempt, epoch: Some(identity.epoch), spec_sha: Some(identity.spec_sha), state: "uncertain".into(), outcome: None, exit_code: None, active_secs: None },
        }
    }

    fn mark_outcome(&self, dir: &Path, identity: &Identity, outcome: &str) -> Result<(), String> {
        let receipt = Receipt { version: 1, run: identity.run.clone(), attempt: identity.attempt, epoch: identity.epoch,
            outcome: outcome.into(), exit_code: None, active_secs: None, at_ms: now_ms(), spec_sha: identity.spec_sha.clone() };
        write_json_atomic(dir, "receipt.json", &receipt)
    }

    fn inspect_capacity(&self) -> queue::CapacitySnapshot {
        let mut active = 0usize;
        let mut queued = 0usize;
        let mut corrupt = false;
        let runs = self.state_dir.join("runs");
        if !safe_directory_chain(&self.state_dir, &runs) {
            return queue::CapacitySnapshot { active: 0, queued: 0, corrupt: true };
        }
        let entries = match fs::read_dir(runs) {
            Ok(entries) => entries,
            Err(_) => return queue::CapacitySnapshot { active: 0, queued: 0, corrupt: true },
        };
        for run_entry in entries {
            let run_dir = match run_entry {
                Ok(entry) if entry.file_type().is_ok_and(|kind| kind.is_dir()) => entry.path(),
                _ => { corrupt = true; continue; }
            };
            let attempts = match fs::read_dir(&run_dir) {
                Ok(entries) => entries,
                Err(_) => { corrupt = true; continue; }
            };
            for attempt_entry in attempts {
                let entry = match attempt_entry {
                    Ok(entry) => entry,
                    Err(_) => { corrupt = true; continue; }
                };
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.starts_with('.') || name.starts_with("cancelled-") { continue; }
                let dir = match entry.file_type() {
                    Ok(kind) if kind.is_dir() => entry.path(),
                    Ok(_) if name.parse::<u32>().is_ok() => { corrupt = true; continue; }
                    Ok(_) => continue,
                    Err(_) => { corrupt = true; continue; }
                };
                if !safe_directory_chain(&self.state_dir, &dir) { corrupt = true; continue; }
                let identity: Identity = match read_json(&dir.join("owner.json")) {
                    Ok(identity) => identity,
                    Err(_) => { corrupt = true; continue; }
                };
                let run_name = match run_dir.file_name().and_then(|name| name.to_str()) {
                    Some(name) => name,
                    None => { corrupt = true; continue; }
                };
                let attempt_name = match dir.file_name().and_then(|name| name.to_str()).and_then(|name| name.parse::<u32>().ok()) {
                    Some(number) => number,
                    None => { corrupt = true; continue; }
                };
                if identity.run.as_str() != run_name || identity.attempt != attempt_name { corrupt = true; continue; }
                let Some((run, recipe)) = frozen_attempt(&dir, &identity, &self.config.machine) else {
                    corrupt = true;
                    continue;
                };
                let receipt_path = dir.join("receipt.json");
                match fs::symlink_metadata(&receipt_path) {
                    Ok(metadata) if metadata.file_type().is_file() => {
                        let receipt: Receipt = match read_json(&receipt_path) {
                            Ok(receipt) => receipt,
                            Err(_) => { corrupt = true; continue; }
                        };
                        if !receipt_matches(&receipt, &identity) { corrupt = true; continue; }
                        // A sealed terminal receipt frees capacity even after its project grant is retired.
                        continue;
                    }
                    Ok(_) => { corrupt = true; continue; }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(_) => { corrupt = true; continue; }
                }
                if !run_matches_policy(&run, recipe, &self.config) {
                    corrupt = true;
                    continue;
                }
                if path_present_or_unavailable(&dir.join("launch.json")) {
                    active += 1;
                    continue;
                }
                if path_present_or_unavailable(&dir.join("state.json")) {
                    match read_json::<State>(&dir.join("state.json")) {
                        Ok(state) if state.version == 1 && state.state == "queued" && state.desired == "run" => {
                            queued += 1;
                        }
                        _ => { corrupt = true; }
                    }
                }
            }
        }
        if queue::BuildQueue::load(&self.state_dir).is_err() {
            corrupt = true;
        }
        queue::CapacitySnapshot { active, queued, corrupt }
    }

    /// Reconciles inactive running/stopping units and promotes FIFO queued builds up to `MAX_ACTIVE_BUILDS`.
    pub fn reconcile_and_promote(&self) -> Result<(), String> {
        self.reconcile_inactive_active()?;
        self.promote_queued()
    }

    fn reconcile_inactive_active(&self) -> Result<(), String> {
        let candidates = {
            let _guard = worker_lock(&self.state_dir.join("serve.lock"))?;
            let runs = self.state_dir.join("runs");
            if !safe_directory_chain(&self.state_dir, &runs) {
                return Err("state directory unavailable".into());
            }
            let mut found = Vec::new();
            let Ok(run_entries) = fs::read_dir(runs) else { return Ok(()); };
            for run_entry in run_entries.flatten() {
                if !run_entry.file_type().is_ok_and(|k| k.is_dir()) { continue; }
                let run_dir = run_entry.path();
                let Ok(attempt_entries) = fs::read_dir(&run_dir) else { continue; };
                for attempt_entry in attempt_entries.flatten() {
                    let name = attempt_entry.file_name();
                    let name = name.to_string_lossy();
                    if name.starts_with('.') || name.starts_with("cancelled-") { continue; }
                    if !attempt_entry.file_type().is_ok_and(|k| k.is_dir()) { continue; }
                    let dir = attempt_entry.path();
                    if !safe_directory_chain(&self.state_dir, &dir) { continue; }
                    if path_present_or_unavailable(&dir.join("receipt.json"))
                        || !path_present_or_unavailable(&dir.join("launch.json"))
                        || !path_present_or_unavailable(&dir.join("state.json")) {
                        continue;
                    }
                    let Ok(identity) = read_json::<Identity>(&dir.join("owner.json")) else { continue; };
                    let Ok(state) = read_json::<State>(&dir.join("state.json")) else { continue; };
                    if state.version == 1 && matches!(state.state.as_str(), "running" | "stopping")
                        && matches!(state.desired.as_str(), "run" | "stop")
                        && owner_matches_policy(&dir, &identity, &self.config) {
                        let unit = unit_name(&identity.run, identity.attempt);
                        found.push((dir, identity, unit));
                    }
                }
            }
            found
        };
        for (dir, identity, unit) in candidates {
            if matches!(self.backend.unit_state(&unit), Ok(UnitState::Inactive)) {
                let _guard = worker_lock(&self.state_dir.join("serve.lock"))?;
                if path_present_or_unavailable(&dir.join("receipt.json")) { continue; }
                let Ok(state) = read_json::<State>(&dir.join("state.json")) else { continue; };
                if state.version == 1 && matches!(state.state.as_str(), "running" | "stopping") {
                    let outcome = if state.desired == "stop" { "refused" } else { "lost" };
                    if self.mark_outcome(&dir, &identity, outcome).is_ok() {
                        let _ = replace_json_atomic(&dir, "state.json", &State {
                            version: 1,
                            state: "ended".into(),
                            desired: state.desired,
                            at_ms: now_ms(),
                        });
                    }
                }
            }
        }
        Ok(())
    }

    fn promote_queued(&self) -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|_| "node_executable_unavailable".to_owned())?;
        for _ in 0..queue::MAX_ACTIVE_BUILDS {
            let stops_ms = clock_ms().and_then(power::stops_ms);
            let Some(pending) = self.claim_next_queued(stops_ms)? else { break; };
            let _ = self.backend.start(&pending.unit, pending.seconds, &exe, &pending.run, pending.attempt, &pending.checkout);
        }
        Ok(())
    }

    fn claim_next_queued(&self, stops_ms: Option<u64>) -> Result<Option<PendingLaunch>, String> {
        let _guard = worker_lock(&self.state_dir.join("serve.lock"))?;
        let mut q = queue::BuildQueue::load(&self.state_dir)?;
        loop {
            let capacity = self.inspect_capacity();
            if capacity.slots_available() == 0 || q.entries.is_empty() {
                return Ok(None);
            }
            let entry = q.entries[0].clone();
            let dir = self.state_dir.join("runs").join(&entry.run).join(entry.attempt.to_string());
            let drop_and_fail = |q: &mut queue::BuildQueue, identity: Option<&Identity>, outcome: &str| -> Result<(), String> {
                q.entries.remove(0);
                q.save(&self.state_dir)?;
                if let Some(id) = identity {
                    if !path_present_or_unavailable(&dir.join("receipt.json")) {
                        let _ = self.mark_outcome(&dir, id, outcome);
                    }
                    if path_present_or_unavailable(&dir.join("state.json")) {
                        let _ = replace_json_atomic(&dir, "state.json", &State {
                            version: 1,
                            state: "ended".into(),
                            desired: if outcome == "refused" { "stop" } else { "run" }.into(),
                            at_ms: now_ms(),
                        });
                    }
                }
                Ok(())
            };
            if !safe_directory_chain(&self.state_dir, &dir)
                || path_present_or_unavailable(&dir.join("receipt.json"))
                || path_present_or_unavailable(&dir.join("launch.json")) {
                q.entries.remove(0);
                q.save(&self.state_dir)?;
                continue;
            }
            let Ok(identity) = read_json::<Identity>(&dir.join("owner.json")) else {
                q.entries.remove(0);
                q.save(&self.state_dir)?;
                continue;
            };
            let Ok(state) = read_json::<State>(&dir.join("state.json")) else {
                drop_and_fail(&mut q, Some(&identity), "refused")?;
                continue;
            };
            if identity.version != 1 || identity.run != entry.run || identity.attempt != entry.attempt
                || identity.epoch != entry.epoch || identity.spec_sha != entry.spec_sha
                || state.version != 1 || state.state != "queued" || state.desired != "run" {
                drop_and_fail(&mut q, Some(&identity), "refused")?;
                continue;
            }
            let Some((run_spec, recipe)) = frozen_attempt(&dir, &identity, &self.config.machine) else {
                drop_and_fail(&mut q, Some(&identity), "refused")?;
                continue;
            };
            if !run_matches_policy(&run_spec, recipe, &self.config) {
                drop_and_fail(&mut q, Some(&identity), "refused")?;
                continue;
            }
            let Ok(spec_bytes) = private_state::read_private(&dir.join("spec.json"), MAX_REQUEST_BYTES) else {
                drop_and_fail(&mut q, Some(&identity), "refused")?;
                continue;
            };
            let Ok(approval) = read_json::<Approval>(&dir.join("approval.json")) else {
                drop_and_fail(&mut q, Some(&identity), "refused")?;
                continue;
            };
            let Ok(boot) = self.backend.boot_identity() else {
                drop_and_fail(&mut q, Some(&identity), "lost")?;
                continue;
            };
            if !lower_hex(&boot, 32) {
                drop_and_fail(&mut q, Some(&identity), "lost")?;
                continue;
            }
            let Ok(admission_origin) = budget::Budget::load_admission(&dir, &run_spec, entry.attempt, &entry.spec_sha, &boot) else {
                // Kernel reboot or corrupt admission seal invalidates queued runs fail-closed.
                drop_and_fail(&mut q, Some(&identity), "lost")?;
                continue;
            };
            if admission_origin.boot_ms() != entry.enqueued_boot_ms {
                drop_and_fail(&mut q, Some(&identity), "lost")?;
                continue;
            }
            let Ok(recipe_bytes) = serde_json::to_vec(&run_spec.recipe) else {
                drop_and_fail(&mut q, Some(&identity), "refused")?;
                continue;
            };
            let binding = ApprovalBinding {
                project: run_spec.project.clone(),
                source_sha: run_spec.source_sha.clone(),
                destination: run_spec.destination.clone(),
                recipe_sha: sha256(&recipe_bytes),
                limits: run_spec.permit.limits.clone(),
            };
            if !approval.matches_binding(&spec_bytes, &binding) {
                drop_and_fail(&mut q, Some(&identity), "refused")?;
                continue;
            }
            let Ok(now_effective) = budget::Budget::current_ms(admission_origin) else {
                drop_and_fail(&mut q, Some(&identity), "lost")?;
                continue;
            };
            let stops_cap = stops_ms.map(|at| at.saturating_sub(queue::STOP_MARGIN_MS));
            let wait_ceiling = stops_cap.map_or(
                entry.queue_deadline_ms.min(run_spec.permit.deadline_ms),
                |cap| entry.queue_deadline_ms.min(run_spec.permit.deadline_ms).min(cap),
            );
            if now_effective >= wait_ceiling {
                drop_and_fail(&mut q, Some(&identity), "permit_elapsed")?;
                continue;
            }
            let Some(project) = self.config.projects.get(&run_spec.project) else {
                drop_and_fail(&mut q, Some(&identity), "refused")?;
                continue;
            };
            let source_ok = incoming::source_for(
                &self.state_dir, &project.source_bare, &run_spec.project,
                &run_spec.source_sha, &self.config.machine, "build", project.allow_import,
            ).is_ok_and(|source| self.backend.validate_source(&source, &run_spec.source_sha).is_ok());
            if !self.backend.systemd_persistent()
                || self.backend.validate_recipe_environment(&run_spec).is_err()
                || !source_ok {
                drop_and_fail(&mut q, Some(&identity), "refused")?;
                continue;
            }
            if self.backend.validate_target_space(&dir).is_err() {
                if capacity.active > 0 {
                    // Keep at queue head until an active build finishes and frees disk space.
                    return Ok(None);
                }
                drop_and_fail(&mut q, Some(&identity), "refused")?;
                continue;
            }
            let exec_deadline = stops_cap.map_or(run_spec.permit.deadline_ms, |cap| run_spec.permit.deadline_ms.min(cap));
            let Ok(exec_origin) = budget::Origin::capture(Some(now_effective)) else {
                drop_and_fail(&mut q, Some(&identity), "lost")?;
                continue;
            };
            let Ok(exec_budget) = budget::Budget::issue_with_deadline(Some(exec_origin), &run_spec, entry.attempt, &entry.spec_sha, &boot, exec_deadline) else {
                drop_and_fail(&mut q, Some(&identity), "permit_elapsed")?;
                continue;
            };
            let Ok(remaining) = exec_budget.remaining_secs() else {
                drop_and_fail(&mut q, Some(&identity), "permit_elapsed")?;
                continue;
            };
            let unit = unit_name(&entry.run, entry.attempt);
            if exec_budget.publish_execution(&dir).is_err()
                || write_json_atomic(&dir, "launch.json", &json!({"version":1,"unit":unit,"atMs":now_ms()})).is_err()
                || replace_json_atomic(&dir, "state.json", &State { version: 1, state: "accepted".into(), desired: "run".into(), at_ms: now_ms() }).is_err() {
                return Err("queue promotion publish failed".into());
            }
            q.entries.remove(0);
            q.save(&self.state_dir)?;
            return Ok(Some(PendingLaunch {
                run: entry.run,
                attempt: entry.attempt,
                unit,
                seconds: remaining,
                checkout: dir.join("checkout"),
            }));
        }
    }
}

struct PendingLaunch {
    run: String,
    attempt: u32,
    unit: String,
    seconds: u64,
    checkout: PathBuf,
}

fn receipt_matches(receipt: &Receipt, owner: &Identity) -> bool {
    receipt.version == 1 && receipt.run == owner.run && receipt.attempt == owner.attempt
        && receipt.epoch == owner.epoch && receipt.spec_sha == owner.spec_sha
        && match receipt.outcome.as_str() {
            "ok" => receipt.exit_code == Some(0),
            "failed" => receipt.exit_code != Some(0), // A signal has no exit code.
            "refused" => true, // A stop can race the child's exit.
            "lost" | "timed_out" | "permit_elapsed" => receipt.exit_code.is_none(),
            _ => false,
        }
}

fn owner_matches_policy(dir: &Path, owner: &Identity, config: &Config) -> bool {
    frozen_attempt(dir, owner, &config.machine).is_some_and(|(run, recipe)| run_matches_policy(&run, recipe, config))
}

fn frozen_attempt(dir: &Path, owner: &Identity, machine: &str) -> Option<(Run, &'static str)> {
    if owner.version != 1 || !lower_hex(&owner.commit, 40) || !lower_hex(&owner.project, 64)
        || owner.destination.is_empty() { return None; }
    let bytes = private_state::read_private(&dir.join("spec.json"), MAX_REQUEST_BYTES).ok()?;
    let run = preflight::validate_spec(machine, &owner.run, owner.attempt, owner.epoch, &owner.spec_sha,
        std::str::from_utf8(&bytes).ok()?).ok()?;
    let recipe = fixed_recipe_shape(&run).ok()?;
    (run.project == owner.project && run.source_sha == owner.commit && run.destination == owner.destination
        && owner.recipe == recipe && owner.permit_deadline_ms == run.permit.deadline_ms
        && owner.max_active_secs == run.permit.limits.time_secs.min(run.recipe.limits.time_secs)
        && owner.max_log_mb == run.permit.limits.log_mb.min(run.recipe.limits.log_mb))
        .then_some((run, recipe))
}

fn run_matches_policy(run: &Run, recipe: &str, config: &Config) -> bool {
    config.projects.get(&run.project).is_some_and(|project| {
        fixed_recipe(run, project).is_ok_and(|allowed| allowed == recipe)
    })
}

fn path_present_or_unavailable(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Ok(_) => true,
        Err(error) => error.kind() != std::io::ErrorKind::NotFound,
    }
}

impl<B: Backend> Node<B> {
    /// Entry point used only by the fixed systemd unit created by `start`.
    pub fn exec_attempt(&self, run: &str, attempt: u32) -> Result<i32, String> {
        if !valid_run_id(run) || attempt == 0 { return Err("invalid internal attempt identity".into()); }
        let guard = worker_lock(&self.state_dir.join("serve.lock"))?;
        let dir = self.state_dir.join("runs").join(run).join(attempt.to_string());
        if !safe_directory_chain(&self.state_dir, &dir) { return Err("unsafe attempt directory".into()); }
        let identity: Identity = read_json(&dir.join("owner.json"))?;
        if identity.run != run || identity.attempt != attempt || identity.version != 1 || !owner_matches_policy(&dir, &identity, &self.config) || path_present_or_unavailable(&dir.join("receipt.json")) {
            return Err("attempt identity is not executable".into());
        }
        let had_state = path_present_or_unavailable(&dir.join("state.json"));
        if had_state {
            let current: State = read_json(&dir.join("state.json"))?;
            if current.version != 1 || current.state != "accepted" || current.desired != "run" {
                return Err("attempt already started".into());
            }
        }
        let spec_bytes = private_state::read_private(&dir.join("spec.json"), MAX_REQUEST_BYTES)
            .map_err(|_| "saved spec unavailable")?;
        if sha256(&spec_bytes) != identity.spec_sha { return Err("saved spec digest mismatch".into()); }
        let launch: Launch = read_json(&dir.join("launch.json"))?;
        if launch.version != 1 || launch.unit != unit_name(run, attempt) || launch.at_ms == 0 {
            return Err("attempt was not reserved for launch".into());
        }
        let run_spec: Run = serde_json::from_slice(&spec_bytes).map_err(|_| "saved spec invalid".to_owned())?;
        let project = self.config.projects.get(&identity.project).ok_or_else(|| "project no longer allowed".to_owned())?;
        fixed_recipe(&run_spec, project)?;
        if !idle_limit_allowed(&run_spec.recipe, &run_spec.permit) { return Err("saved idle limit is unsupported".into()); }
        if run_spec.id != run || run_spec.epoch != identity.epoch || run_spec.source_sha != identity.commit || run_spec.destination != identity.destination
            || identity.destination != self.config.machine || run_spec.project != identity.project {
            return Err("saved spec no longer matches attempt identity".into());
        }
        let source = incoming::source_for(&self.state_dir, &project.source_bare, &identity.project,
            &identity.commit, &self.config.machine, "build", project.allow_import)?;
        if self.backend.validate_source(&source, &identity.commit).is_err() { return Err("approved commit no longer available".into()); }
        let approval: Approval = read_json(&dir.join("approval.json"))?;
        let boot = self.backend.boot_identity()?;
        if !lower_hex(&boot, 32) { return Err("permit clock unavailable or inconsistent".into()); }
        let promoted = path_present_or_unavailable(&dir.join(budget::EXECUTION_FILE));
        let stop_cap = clock_ms().and_then(power::stops_ms).map(|at| at.saturating_sub(queue::STOP_MARGIN_MS));
        let permit = budget::Budget::load_active(&dir, &run_spec, attempt, &identity.spec_sha, &boot, stop_cap)?;
        let effective_ms = permit.effective_ms()?;
        let binding = ApprovalBinding { project: run_spec.project.clone(), source_sha: run_spec.source_sha.clone(), destination: run_spec.destination.clone(),
            recipe_sha: sha256(&serde_json::to_vec(&run_spec.recipe).map_err(|_| "saved recipe invalid")?), limits: run_spec.permit.limits.clone() };
        let approval_ok = if promoted {
            approval.matches_binding(&spec_bytes, &binding)
        } else {
            approval.matches(&spec_bytes, &binding, effective_ms)
        };
        if !approval_ok {
            self.mark_outcome(&dir, &identity, "refused")?;
            if had_state {
                let _ = replace_json_atomic(&dir, "state.json", &State { version: 1, state: "ended".into(), desired: "stop".into(), at_ms: now_ms() });
            }
            drop(guard);
            let _ = self.promote_queued();
            return Err("approved request expired or changed before execution".into());
        }
        // Reserve the sink under the same lock as the worker admission. Never
        // truncate or reuse an old file, even after an interrupted launch.
        let output = OpenOptions::new().create_new(true).write(true).mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(dir.join("output.log"))
            .map_err(|_| "attempt log unavailable".to_owned())?;
        let state = State { version: 1, state: "running".into(), desired: "run".into(), at_ms: now_ms() };
        if had_state {
            replace_json_atomic(&dir, "state.json", &state)?;
        } else {
            write_json_atomic(&dir, "state.json", &state)?;
        }
        drop(guard);
        self.backend.validate_worker_environment(&run_spec)?;
        let remaining = permit.remaining_secs()?;
        // Measure only the worker's recipe. Offer, queue and later polling
        // latency are not evidence of time spent compiling.
        let started_ms = budget::boot_ms()?;
        let started = std::time::Instant::now();
        let result = self.backend.run_recipe(&run_spec, attempt, &dir.join("checkout"), remaining, output)?;
        let result = result.at_finish(permit.live())?;
        // Instant has sub-millisecond precision; the boot clock also charges
        // suspension. A wall-clock change is never evidence of CPU time.
        let elapsed_ms = budget::boot_ms()?.checked_sub(started_ms).ok_or("boot clock regressed")?;
        let elapsed = started.elapsed().max(Duration::from_millis(elapsed_ms));
        let active_secs = u64::try_from(elapsed.as_nanos().div_ceil(1_000_000_000)).ok()
            .filter(|s| *s > 0 && *s <= remaining);
        let code = match result {
            RecipeOutcome::Exited(status) => status.code(),
            RecipeOutcome::IdleTimedOut | RecipeOutcome::PermitTimedOut => None,
        };
        let _guard = worker_lock(&self.state_dir.join("serve.lock"))?;
        let desired_stop = match read_json::<State>(&dir.join("state.json")) {
            Ok(state) if state.version == 1 && state.desired == "stop" => true,
            Ok(state) if state.version == 1 && state.desired == "run" => false,
            _ => return Err("attempt state became unreadable".into()),
        };
        let receipt = Receipt { version: 1, run: identity.run.clone(), attempt: identity.attempt, epoch: identity.epoch,
            outcome: (if desired_stop { "refused" } else { match result {
                RecipeOutcome::IdleTimedOut => "timed_out",
                RecipeOutcome::PermitTimedOut => "permit_elapsed",
                RecipeOutcome::Exited(status) if status.success() => "ok",
                RecipeOutcome::Exited(_) => "failed",
            }}).into(), exit_code: code, active_secs,
            at_ms: now_ms(), spec_sha: identity.spec_sha.clone() };
        write_json_atomic(&dir, "receipt.json", &receipt)?;
        let state = State { version: 1, state: "ended".into(), desired: if desired_stop { "stop" } else { "run" }.into(), at_ms: now_ms() };
        replace_json_atomic(&dir, "state.json", &state)?;
        drop(_guard);
        let _ = self.promote_queued();
        Ok(code.unwrap_or(1))
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SystemdBackend;

impl Backend for SystemdBackend {
    fn validate_target_space(&self, path: &Path) -> Result<(), String> {
        readiness::ensure_target_space(path)
    }

    fn systemd_persistent(&self) -> bool {
        if !cfg!(target_os = "linux") || !cfg!(target_arch = "x86_64") { return false; }
        if !["/usr/bin/env", "/usr/bin/timeout", "/usr/bin/loginctl", "/usr/bin/systemctl", "/usr/bin/systemd-run"].iter().all(|path| executable(Path::new(path))) { return false; }
        let uid = unsafe { libc::geteuid() };
        let home = home_dir();
        let runtime = runtime_dir();
        let base_env = [("PATH", "/usr/bin:/bin")];
        let manager_env = [("PATH", "/usr/bin:/bin"), ("HOME", home.as_str()), ("XDG_RUNTIME_DIR", runtime.as_str())];
        let uid_text = uid.to_string();
        let linger = control::run(Path::new("/usr/bin/loginctl"), &["show-user", uid_text.as_str(), "--property=Linger", "--value"],
            &base_env, Duration::from_secs(5), 128);
        let manager = control::run(Path::new("/usr/bin/systemctl"), &["--user", "is-system-running"],
            &manager_env, Duration::from_secs(5), 256);
        let inaccessible_arg = format!("--property=InaccessiblePaths={}", isolation::hidden_paths(uid));
        let transient = control::run(Path::new("/usr/bin/systemd-run"), &["--user", "--quiet", "--wait", "--collect",
            "--property=RuntimeMaxSec=2s", "--property=PrivateNetwork=yes", "--property=IPAddressDeny=any", "--property=ProtectHome=tmpfs",
            "--property=ProtectSystem=strict", "--property=NoNewPrivileges=yes", "--property=PrivateTmp=yes", "--property=PrivateDevices=yes",
            "--property=KillMode=control-group", "--property=Restart=no", "--property=RestrictAddressFamilies=AF_UNIX",
            "--property=ProtectProc=invisible", "--property=ProcSubset=pid", "--property=ReadWritePaths=/tmp",
            "--property=BindReadOnlyPaths=/usr/bin:/usr/bin", inaccessible_arg.as_str(), "/usr/bin/true"],
            &manager_env, Duration::from_secs(5), 256);
        matches!(linger, Ok(o) if o.status.success() && o.stdout == b"yes\n")
            && matches!(manager, Ok(o) if o.status.success())
            && matches!(transient, Ok(o) if o.status.success())
    }
    fn validate_recipe_environment(&self, run: &Run) -> Result<(), String> {
        if matches!(run.recipe.name.as_str(), "full" | aether_run::deliver::RECIPE) {
            isolation::trusted_installation()?;
        }
        if matches!(run.recipe.name.as_str(), aether_run::windows_release::RECIPE | aether_run::deliver::RECIPE)
            && !executable(Path::new("/usr/bin/x86_64-w64-mingw32-gcc")) {
            return Err("missing fixed tool: x86_64-w64-mingw32-gcc".into());
        }
        self.validate_environment(&run.project)
    }
    fn validate_worker_environment(&self, run: &Run) -> Result<(), String> {
        if matches!(run.recipe.name.as_str(), "full" | aether_run::deliver::RECIPE) {
            isolation::supervisor_installation()?;
        }
        if matches!(run.recipe.name.as_str(), aether_run::windows_release::RECIPE | aether_run::deliver::RECIPE)
            && !executable(Path::new("/usr/bin/x86_64-w64-mingw32-gcc")) {
            return Err("missing fixed tool: x86_64-w64-mingw32-gcc".into());
        }
        self.validate_environment(&run.project)
    }
    fn validate_environment(&self, project: &str) -> Result<(), String> {
        let mut observed = BTreeMap::new();
        for name in ["git", "node", "npm", "cargo", "rustc"] {
            let path = format!("/usr/bin/{name}");
            if !executable(Path::new(&path)) { return Err(format!("missing fixed tool: {name}")); }
            let output = control::run(Path::new("/usr/bin/timeout"), &["5s", path.as_str(), "--version"],
                &[("PATH", "/usr/bin:/bin"), ("HOME", "/nonexistent"), ("NPM_CONFIG_USERCONFIG", "/dev/null"),
                    ("NPM_CONFIG_GLOBALCONFIG", "/nonexistent/aether-global-npmrc"), ("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_CONFIG_GLOBAL", "/dev/null")],
                Duration::from_secs(6), 4096)
                .map_err(|_| format!("tool version unavailable: {name}"))?;
            if !output.status.success() { return Err(format!("tool version unavailable: {name}")); }
            let version = String::from_utf8(output.stdout).map_err(|_| format!("tool version invalid: {name}"))?
                .lines().next().unwrap_or("").trim().to_owned();
            if version.is_empty() || version.len() > 256 || !version.bytes().all(|byte| byte.is_ascii_graphic() || byte == b' ') {
                return Err(format!("tool version invalid: {name}"));
            }
            observed.insert(name.to_owned(), version);
        }
        checkout::offline_cache(Path::new("/var/cache/aether-node"), project)?;
        checkout::validate_toolchain(Path::new("/var/cache/aether-node"), project, &observed)
    }
    fn validate_source(&self, repo: &Path, commit: &str) -> Result<(), String> {
        if !lower_hex(commit, 40) { return Err("commit must be a full SHA".into()); }
        checkout::validate_source_path(repo)?;
        let git_dir = format!("--git-dir={}", repo.display());
        let safe_env = [("PATH", "/usr/bin:/bin"), ("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_CONFIG_GLOBAL", "/dev/null")];
        let bare = control::run(Path::new("/usr/bin/git"), &[git_dir.as_str(), "rev-parse", "--is-bare-repository"],
            &safe_env, Duration::from_secs(5), 128).map_err(|_| "local git unavailable")?;
        if !bare.status.success() || bare.stdout != b"true\n" { return Err("source is not a bare repository".into()); }
        let shallow = control::run(Path::new("/usr/bin/git"), &[git_dir.as_str(), "rev-parse", "--is-shallow-repository"],
            &safe_env, Duration::from_secs(5), 128).map_err(|_| "local git status unavailable")?;
        if !shallow.status.success() || shallow.stdout != b"false\n" { return Err("shallow source repository is not allowed".into()); }
        let object_name = format!("{commit}^{{commit}}");
        let object = control::run(Path::new("/usr/bin/git"), &[git_dir.as_str(), "cat-file", "-e", object_name.as_str()],
            &[("PATH", "/usr/bin:/bin"), ("GIT_NO_LAZY_FETCH", "1"), ("GIT_ALLOW_PROTOCOL", ""), ("GIT_NO_REPLACE_OBJECTS", "1"),
                ("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_CONFIG_GLOBAL", "/dev/null")], Duration::from_secs(5), 128)
            .map_err(|_| "local commit lookup failed")?;
        if object.status.success() { Ok(()) } else { Err("commit unavailable locally".into()) }
    }

    fn materialize(&self, repo: &Path, commit: &str, checkout: &Path) -> Result<(), String> {
        checkout::materialize(repo, commit, checkout)
    }

    fn unit_state(&self, unit: &str) -> Result<UnitState, String> {
        build_unit_state(unit, systemd_state)
    }

    fn start(&self, unit: &str, seconds: u64, exe: &Path, run: &str, attempt: u32, workdir: &Path) -> Result<(), String> {
        if !valid_unit(unit) || !valid_run_id(run) || attempt == 0 || seconds == 0 || !exe.is_absolute() || !workdir.is_absolute() {
            return Err("invalid unit launch".into());
        }
        let state_dir = workdir.ancestors().nth(4).ok_or("state directory unavailable")?;
        let home = home_dir();
        let runtime = runtime_dir();
        let unit_arg = format!("--unit={unit}");
        let runtime_arg = format!("--property=RuntimeMaxSec={seconds}s");
        let workdir_arg = format!("--property=WorkingDirectory={}", workdir.display());
        // Only the trusted supervisor wrapper can update queue.json and promote queued runs.
        // Untrusted candidate units (`aether-node-job-*`) still enforce ProtectHome=tmpfs and per-attempt BindPaths.
        let writable_arg = format!("--property=ReadWritePaths={}", state_dir.display());
        let exe_text = exe.to_str().ok_or("node executable path invalid")?;
        let post_arg = format!("--property=ExecStopPost=-{exe_text} reconcile-queue");
        let attempt_text = attempt.to_string();
        let status = control::run(Path::new("/usr/bin/systemd-run"), &["--user", "--quiet", "--collect", unit_arg.as_str(),
            "--property=KillMode=control-group", "--property=Restart=no", "--property=NoNewPrivileges=yes",
            "--property=ProtectSystem=strict", "--property=ProtectHome=read-only", "--property=PrivateTmp=yes",
            "--property=PrivateDevices=yes", "--property=IPAddressDeny=any", "--property=TimeoutStopSec=300s",
            isolation::SUPERVISOR_UMASK, runtime_arg.as_str(), workdir_arg.as_str(), writable_arg.as_str(), post_arg.as_str(), exe_text, "exec", "--run", run, "--attempt", attempt_text.as_str()],
            &[("PATH", "/usr/bin:/bin"), ("HOME", home.as_str()), ("XDG_RUNTIME_DIR", runtime.as_str())], Duration::from_secs(10), 256)
            .map_err(|_| "systemd-run unavailable")?;
        if status.status.success() { Ok(()) } else { Err("systemd refused the bounded unit".into()) }
    }

    fn cancel(&self, unit: &str, grace_s: u32) -> Result<(), String> {
        if !valid_unit(unit) { return Err("invalid unit name".into()); }
        let timeout = format!("TimeoutStopSec={grace_s}s");
        let home = home_dir();
        let runtime = runtime_dir();
        let env = [("PATH", "/usr/bin:/bin"), ("HOME", home.as_str()), ("XDG_RUNTIME_DIR", runtime.as_str())];
        let property = control::run(Path::new("/usr/bin/systemctl"), &["--user", "set-property", "--runtime", unit, timeout.as_str()],
            &env, Duration::from_secs(5), 256);
        // Some managers disallow runtime TimeoutStopSec changes. Still
        // request a stop, then reconcile the whole tree before closing.
        let status = control::run(Path::new("/usr/bin/systemctl"), &["--user", "--no-block", "stop", unit],
            &env, Duration::from_secs(5), 256).map_err(|_| "systemd stop unavailable")?;
        if !status.status.success() || !matches!(property, Ok(output) if output.status.success()) {
            return Err("systemd stop uncertain".into());
        }
        Ok(())
    }

    fn run_recipe(&self, run: &Run, attempt: u32, checkout: &Path, seconds: u64, output: File) -> Result<RecipeOutcome, String> {
        use std::time::{Duration, Instant};
        if !matches!(
            run.recipe.name.as_str(),
            "full" | "release" | aether_run::windows_release::RECIPE | aether_run::deliver::RECIPE
        ) || !idle_limit_allowed(&run.recipe, &run.permit) {
            return Err("unsupported fixed recipe or idle limit".into());
        }
        let attempt_dir = checkout.parent().ok_or("attempt parent unavailable")?;
        let saved_spec = private_state::read_private(&attempt_dir.join("spec.json"), MAX_REQUEST_BYTES)
            .map_err(|_| "saved spec unavailable")?;
        let digest = sha256(&saved_spec);
        let boot = kernel_boot_identity()?;
        let stop_cap = clock_ms().and_then(power::stops_ms).map(|at| at.saturating_sub(queue::STOP_MARGIN_MS));
        let permit = budget::Budget::load_active(attempt_dir, run, attempt, &digest, &boot, stop_cap)?;
        let seconds = seconds.min(permit.remaining_secs()?);
        let home = attempt_dir.join("home");
        fs::create_dir(&home).map_err(|_| "attempt home must be fresh")?;
        fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).map_err(|_| "attempt home unavailable")?;
        let cargo_home = home.join(".cargo");
        fs::create_dir(&cargo_home).map_err(|_| "private cargo home unavailable")?;
        for directory in [cargo_home.join("registry"), cargo_home.join("git"), home.join(".npm-cache"), home.join("npm-logs")] {
            fs::create_dir(&directory).map_err(|_| "private cache mount point unavailable")?;
            fs::set_permissions(&directory, fs::Permissions::from_mode(0o700)).map_err(|_| "private cache mount point unavailable")?;
        }
        let temp_root = attempt_dir.join(".aether-test-temp");
        fs::create_dir(&temp_root).map_err(|_| "test temp directory must be fresh")?;
        fs::set_permissions(&temp_root, fs::Permissions::from_mode(0o700)).map_err(|_| "test temp directory unavailable")?;
        let evidence = attempt_dir.join("evidence");
        let cache = checkout::offline_cache(Path::new("/var/cache/aether-node"), &run.project)?;
        for path in [attempt_dir, checkout, &home, &temp_root, &evidence, &cache.cargo_registry, &cache.cargo_git, &cache.npm] {
            let display = path.to_string_lossy();
            if !display.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"/_.-".contains(&byte)) { return Err("unsupported path for systemd isolation".into()); }
        }
        let unit = format!("aether-node-job-{}-{}", run.id, attempt);
        let wrapper = unit_name(&run.id, attempt);
        let budget = Arc::new(Mutex::new(BoundedLog { file: output, remaining: run.permit.limits.log_mb.min(run.recipe.limits.log_mb) as u64 * 1024 * 1024, total: 0 }));
        let idle_enabled = run.recipe.limits.idle_secs == Some(900) && run.permit.limits.idle_secs == Some(900);
        let spec_sha = digest.clone();
        let deadline = Instant::now() + Duration::from_secs(seconds);
        let deliver = run.recipe.name == aether_run::deliver::RECIPE;
        let full_verify = run.recipe.name == "full" || deliver;
        let supervisor_netns = if full_verify { Some(isolation::namespace_id()?) } else { None };
        let run_step = |step: &str, child_unit: &str, program: &str, args: &[&str]| -> Result<RecipeOutcome, String> {
            let left = permit.remaining_secs()?.min(deadline.saturating_duration_since(Instant::now()).as_secs());
            if left == 0 { return Err("build permit expired during offline preparation".into()); }
            let _ = progress::begin(attempt_dir, &run.id, attempt, run.epoch, &spec_sha, &run.recipe.name, step);
            let inaccessible = format!("{} /etc/ssh", isolation::hidden_paths(unsafe { libc::geteuid() }));
            let loopback_full = isolation::is_loopback_full_step(&run.recipe.name, step);
            let step_runtime = if step == "full_loopback_probe" { left.min(5) } else { left };
            let family_property = if loopback_full { "--property=RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6" } else { "--property=RestrictAddressFamilies=AF_UNIX" };
            let allow_property = loopback_full.then_some("--property=IPAddressAllow=localhost");
            let mut child = Command::new("/usr/bin/systemd-run")
                .args(["--user", "--quiet", "--wait", "--pipe", "--collect"])
                .arg(format!("--unit={child_unit}"))
                .args(["--property=KillMode=control-group", "--property=Restart=no", "--property=NoNewPrivileges=yes",
                    "--property=ProtectSystem=strict", "--property=ProtectHome=tmpfs",
                    "--property=TemporaryFileSystem=/tmp:rw,nosuid,nodev,mode=0700 /var/tmp:rw,nosuid,nodev,mode=0700",
                    "--property=PrivateDevices=yes", "--property=PrivateNetwork=yes", "--property=IPAddressDeny=any"])
                .args([isolation::STEP_UMASK, family_property])
                .args(["--property=ProtectProc=invisible", "--property=ProcSubset=pid", "--property=TimeoutStopSec=300s"])
                .args(allow_property)
                .arg(format!("--property=BindsTo={wrapper}"))
                .arg(format!("--property=After={wrapper}"))
                .arg(format!("--property=RuntimeMaxSec={step_runtime}s"))
                .args(idle_enabled.then_some("--property=CPUAccounting=yes"))
                .arg(format!("--property=WorkingDirectory={}", checkout.display()))
                // ProtectHome=tmpfs hides the supervisor and its queue. Only
                // these fresh directories are rebound into the child namespace.
                .arg(format!("--property=BindPaths={} {} {}", checkout.display(), home.display(), temp_root.display()))
                .arg(format!("--property=ReadWritePaths={} {} {}", checkout.display(), home.display(), temp_root.display()))
                .arg(format!("--property=BindReadOnlyPaths={}:{} {}:{} {}:{}", cache.cargo_registry.display(), cargo_home.join("registry").display(),
                    cache.cargo_git.display(), cargo_home.join("git").display(), cache.npm.display(), home.join(".npm-cache").display()))
                .arg(format!("--property=InaccessiblePaths={inaccessible}"))
                .args(["/usr/bin/env", "-i"])
                .arg(format!("HOME={}", home.display())).arg("PATH=/usr/bin:/bin")
                .arg(format!("EXPECTED_COMMIT={}", run.source_sha))
                .arg(format!("INPUT_COMMIT={}", run.source_sha)).arg(format!("RUN_ID={}", run.id))
                .arg(format!("ATTEMPT={attempt}")).arg(format!("SPEC_SHA={spec_sha}"))
                .arg(format!("CONTROL_SHA={}", run.source_sha)).arg("PLATFORM_ID=linux-x64")
                .arg(format!("CARGO_HOME={}", cargo_home.display())).arg("CARGO_NET_OFFLINE=true")
                .arg("GIT_CONFIG_NOSYSTEM=1").arg("GIT_CONFIG_GLOBAL=/dev/null").arg("GIT_TERMINAL_PROMPT=0").arg("GIT_NO_REPLACE_OBJECTS=1")
                .arg("NPM_CONFIG_USERCONFIG=/dev/null").arg("NPM_CONFIG_GLOBALCONFIG=/nonexistent/aether-global-npmrc").arg(format!("NPM_CONFIG_CACHE={}", home.join(".npm-cache").display()))
                .arg(format!("NPM_CONFIG_LOGS_DIR={}", home.join("npm-logs").display()))
                .arg("NPM_CONFIG_OFFLINE=true").arg("NPM_CONFIG_AUDIT=false").arg("NPM_CONFIG_FUND=false")
                .args(isolation::release_profile(&run.recipe.name, step))
                .args((run.recipe.name == aether_run::windows_release::RECIPE
                    || (deliver && step == "verify_release_windows")).then_some([
                    "CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=/usr/bin/x86_64-w64-mingw32-gcc",
                    "CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS=-C target-feature=+crt-static -C link-arg=-static",
                ]).into_iter().flatten())
                .arg(program).args(args).env_clear().env("PATH", "/usr/bin:/bin").env("HOME", home_dir()).env("XDG_RUNTIME_DIR", runtime_dir())
                .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())
                .spawn().map_err(|_| "systemd build service unavailable")?;
            let stdout = child.stdout.take().ok_or("systemd output unavailable")?;
            let stderr = child.stderr.take().ok_or("systemd error output unavailable")?;
            let out_reader = std::thread::spawn({ let sink = Arc::clone(&budget); move || drain_log(stdout, sink) });
            let err_reader = std::thread::spawn({ let sink = Arc::clone(&budget); move || drain_log(stderr, sink) });
            let mut tracker = idle::IdleTracker::new(900);
            let mut stop = idle::Stop::NotSent;
            let mut sampled_at = Instant::now();
            let step_started = Instant::now();
            let status = loop {
                let live = permit.live();
                if live != Ok(true) {
                    let stopped = stop_and_confirm_child(child_unit);
                    if stopped != idle::Stop::Confirmed {
                        // Never block behind a live --wait client or its pipes.
                        // Returning ends the wrapper to which the service is bound.
                        let _ = child.kill();
                        let _ = child.try_wait();
                        return Err("permit check failed and exact child stop was not confirmed".into());
                    }
                    let _ = child.wait();
                    let _ = out_reader.join(); let _ = err_reader.join();
                    return RecipeOutcome::PermitTimedOut.at_finish(live);
                }
                match child.try_wait() {
                    Ok(Some(status)) => break status,
                    Ok(None) => {}
                    Err(_) => {
                        let _ = stop_and_confirm_child(child_unit);
                        let _ = child.wait();
                        let _ = out_reader.join(); let _ = err_reader.join();
                        return Err("systemd build service failed".into());
                    }
                }
                if idle_enabled && stop == idle::Stop::NotSent && sampled_at.elapsed() >= Duration::from_secs(30) {
                    sampled_at = Instant::now();
                    let total = budget.lock().ok().map(|log| log.total);
                    let cpu = idle::cpu_sample(child_unit);
                    let now = step_started.elapsed().as_secs();
                    if tracker.sample(now, total, cpu) == idle::Decision::TimedOut {
                        // Recheck after a short quiet interval before asking systemd to stop this exact child unit.
                        std::thread::sleep(Duration::from_secs(2));
                        let total_again = budget.lock().ok().map(|log| log.total);
                        let cpu_again = idle::cpu_sample(child_unit);
                        if tracker.sample(step_started.elapsed().as_secs(), total_again, cpu_again) == idle::Decision::TimedOut
                        {
                            // Final check before requesting a stop. After a stop is issued
                            // --wait may return zero, which is not proof of recipe success.
                            if let Ok(Some(status)) = child.try_wait() { break status; }
                            stop = stop_and_confirm_child(child_unit);
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(250));
            };
            let _ = out_reader.join(); let _ = err_reader.join();
            stop.conclude(status)?.at_finish(permit.live())
        };
        // Bind the fresh materialized source before the first sandboxed child.
        // Later generated outputs and the Git index are deliberately excluded.
        let lockfiles = ["src-tauri/Cargo.lock", "crates/aether-desktop/Cargo.lock", "crates/aether-run/Cargo.lock",
            "crates/aether-worktrees/Cargo.lock", "crates/aether-node/Cargo.lock"];
        let source_snapshot = match checkout::source_guard::SourceSnapshot::capture(checkout, &run.source_sha) {
            Ok(snapshot) if snapshot.includes_all(&lockfiles) => snapshot,
            _ => return Ok(RecipeOutcome::invalid_evidence()),
        };
        if full_verify {
            let netns = supervisor_netns.as_deref().ok_or("network namespace unavailable")?;
            let outcome = run_step("full_loopback_probe", &format!("{unit}-{FULL_PROBE}.service"),
                isolation::HELPER,
                &["__internal-loopback-probe", "--supervisor-netns", netns])?;
            let RecipeOutcome::Exited(status) = outcome else { return Ok(outcome); };
            if !status.success() { return Ok(RecipeOutcome::Exited(status)); }
            let outcome = run_step("npm_install", &format!("{unit}-{NPM_INSTALL}.service"), "/usr/bin/npm", &["ci", "--ignore-scripts", "--offline", "--no-audit", "--no-fund"])?;
            let RecipeOutcome::Exited(status) = outcome else { return Ok(outcome); };
            if !status.success() { return Ok(RecipeOutcome::Exited(status)); }
        }
        for (index, manifest) in FETCH_MANIFESTS.iter().enumerate() {
            let step = format!("cargo_fetch_{index}");
            let outcome = run_step(&step, &format!("{unit}-cargo-{index}.service"), "/usr/bin/cargo", &["fetch", "--locked", "--offline", "--manifest-path", manifest])?;
            let RecipeOutcome::Exited(status) = outcome else { return Ok(outcome); };
            if !status.success() { return Ok(RecipeOutcome::Exited(status)); }
        }
        if source_snapshot.validate(checkout).is_err()
            || (checkout::release_outputs(&run.recipe.name).is_some()
                && checkout::source_guard::release_outputs_absent(checkout, &run.recipe.name).is_err())
        {
            return Ok(RecipeOutcome::invalid_evidence());
        }
        let terminal_unit = job_unit(&wrapper)?;
        let status = if deliver {
            let netns = supervisor_netns.as_deref().ok_or("network namespace unavailable")?;
            let outcome = run_step("verify_full", &format!("{unit}-{VERIFY_FULL}.service"),
                isolation::HELPER, &["__internal-full-verify", "--supervisor-netns", netns])?;
            let RecipeOutcome::Exited(status) = outcome else { return Ok(outcome); };
            if !status.success() {
                if let Ok(log) = budget.lock() { let _ = log.file.sync_all(); }
                return RecipeOutcome::Exited(status).at_finish(permit.live());
            }
            if source_snapshot.validate(checkout).is_err()
                || checkout::clean_debug_targets(checkout).is_err()
                || checkout::source_guard::release_outputs_absent(checkout, aether_run::deliver::RECIPE).is_err()
            {
                return Ok(RecipeOutcome::invalid_evidence());
            }
            let outcome = run_step("verify_release", &format!("{unit}-{VERIFY_RELEASE}.service"),
                "/usr/bin/node", &["scripts/verify.mjs", "release"])?;
            let RecipeOutcome::Exited(status) = outcome else { return Ok(outcome); };
            if !status.success() {
                if let Ok(log) = budget.lock() { let _ = log.file.sync_all(); }
                return RecipeOutcome::Exited(status).at_finish(permit.live());
            }
            if source_snapshot.validate(checkout).is_err()
                || checkout::source_guard::release_outputs_absent(checkout, aether_run::windows_release::RECIPE).is_err()
            {
                return Ok(RecipeOutcome::invalid_evidence());
            }
            let outcome = run_step("verify_release_windows", &terminal_unit,
                "/usr/bin/node", &["scripts/verify.mjs", aether_run::windows_release::RECIPE])?;
            let RecipeOutcome::Exited(status) = outcome else { return Ok(outcome); };
            status
        } else {
            let verify_step = if full_verify { "verify_full" } else if run.recipe.name == aether_run::windows_release::RECIPE { "verify_release_windows" } else { "verify_release" };
            let outcome = if full_verify {
                let netns = supervisor_netns.as_deref().ok_or("network namespace unavailable")?;
                run_step(verify_step, &terminal_unit, isolation::HELPER, &["__internal-full-verify", "--supervisor-netns", netns])?
            } else {
                run_step(verify_step, &terminal_unit, "/usr/bin/node", &["scripts/verify.mjs", &run.recipe.name])?
            };
            let RecipeOutcome::Exited(status) = outcome else { return Ok(outcome); };
            status
        };
        if status.success() && source_snapshot.validate(checkout).is_err() {
            return Ok(RecipeOutcome::invalid_evidence());
        }
        if status.success() && checkout::release_outputs(&run.recipe.name).is_some() {
            if checkout::collect_recipe_outputs(checkout, &evidence, &run.recipe.name).is_err()
                || source_snapshot.validate(checkout).is_err()
            {
                return Ok(RecipeOutcome::invalid_evidence());
            }
        }
        if let Ok(log) = budget.lock() { let _ = log.file.sync_all(); }
        RecipeOutcome::Exited(status).at_finish(permit.live())
    }
}

struct BoundedLog { file: File, remaining: u64, total: u64 }
fn drain_log(mut input: impl Read, budget: Arc<Mutex<BoundedLog>>) {
    let mut buffer = [0u8; 8192];
    loop {
        let size = match input.read(&mut buffer) { Ok(0) | Err(_) => break, Ok(n) => n };
        if let Ok(mut sink) = budget.lock() {
            let sink = &mut *sink;
            let write_size = idle::account_output(&mut sink.total, &mut sink.remaining, size);
            if write_size > 0 { let _ = sink.file.write_all(&buffer[..write_size]); }
        }
    }
}

fn fixed_recipe(run: &Run, project: &ProjectPolicy) -> Result<&'static str, String> {
    let enabled = match run.recipe.name.as_str() {
        "full" => project.full,
        "release" => project.release,
        aether_run::windows_release::RECIPE => project.release_windows,
        aether_run::deliver::RECIPE => project.full && project.release && project.release_windows,
        _ => false,
    };
    if !enabled { return Err("recipe_not_allowed".into()); }
    fixed_recipe_shape(run)
}

fn fixed_recipe_shape(run: &Run) -> Result<&'static str, String> {
    let name = match run.recipe.name.as_str() {
        "full" => "full",
        "release" => "release",
        aether_run::windows_release::RECIPE => aether_run::windows_release::RECIPE,
        aether_run::deliver::RECIPE => aether_run::deliver::RECIPE,
        _ => return Err("recipe_not_allowed".into()),
    };
    if run.recipe.source != Some(RecipeSource::Project) || !run.recipe.outputs.is_empty() || run.recipe.steps.len() != 1 || run.recipe.steps[0].cwd != "."
        || !run.recipe.steps[0].run.iter().map(String::as_str).eq(["node", "scripts/verify.mjs", name]) {
        return Err("recipe_argv_not_allowed".into());
    }
    Ok(name)
}

fn unit_name(run: &str, attempt: u32) -> String { format!("aether-node-{run}-{attempt}.service") }
fn valid_unit(unit: &str) -> bool { unit.starts_with("aether-node-") && unit.ends_with(".service") && unit.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.') }
fn job_unit(unit: &str) -> Result<String, String> {
    if !valid_unit(unit) { return Err("invalid unit name".into()); }
    Ok(unit.strip_prefix("aether-node-").map(|tail| format!("aether-node-job-{tail}")).ok_or("invalid unit name")?)
}
const FULL_PROBE: &str = "full-probe";
const NPM_INSTALL: &str = "npm";
const VERIFY_FULL: &str = "full";
const VERIFY_RELEASE: &str = "release";
const FETCH_MANIFESTS: &[&str] = &[
    "src-tauri/Cargo.toml",
    "crates/aether-desktop/Cargo.toml",
    "crates/aether-run/Cargo.toml",
    "crates/aether-worktrees/Cargo.toml",
    "crates/aether-node/Cargo.toml",
];

fn build_unit_state(
    unit: &str,
    mut inspect: impl FnMut(&str) -> Result<UnitState, String>,
) -> Result<UnitState, String> {
    let job = job_unit(unit)?;
    if inspect(unit)? == UnitState::Active || inspect(&job)? == UnitState::Active {
        return Ok(UnitState::Active);
    }
    // BindsTo is asynchronous. A stopped supervisor is not proof that a
    // bounded preflight or preparation service has finished deactivating.
    let prefix = job.strip_suffix(".service").ok_or("invalid job name")?;
    for suffix in [FULL_PROBE, NPM_INSTALL, VERIFY_FULL, VERIFY_RELEASE] {
        if inspect(&format!("{prefix}-{suffix}.service"))? == UnitState::Active {
            return Ok(UnitState::Active);
        }
    }
    for index in 0..FETCH_MANIFESTS.len() {
        if inspect(&format!("{prefix}-cargo-{index}.service"))? == UnitState::Active {
            return Ok(UnitState::Active);
        }
    }
    Ok(UnitState::Inactive)
}

fn systemd_state(unit: &str) -> Result<UnitState, String> {
    let home = home_dir();
    let runtime = runtime_dir();
    let output = control::run(Path::new("/usr/bin/systemctl"), &["--user", "show", "--property=ActiveState", "--value", unit],
        &[("PATH", "/usr/bin:/bin"), ("HOME", home.as_str()), ("XDG_RUNTIME_DIR", runtime.as_str())], Duration::from_secs(5), 256)
        .map_err(|_| "systemd status unavailable")?;
    control::parse_unit_state(output.status.success(), &output.stdout).map_err(|_| "systemd state unknown".into())
}

/// Stops only the exact generated child service and requires positive inactive
/// confirmation before the caller may persist an inactivity timeout.
fn stop_and_confirm_child(unit: &str) -> idle::Stop {
    if !unit.starts_with("aether-node-job-") || !unit.ends_with(".service")
        || !unit.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.')) { return idle::Stop::NotSent; }
    let home = home_dir();
    let runtime = runtime_dir();
    let env = [("PATH", "/usr/bin:/bin"), ("HOME", home.as_str()), ("XDG_RUNTIME_DIR", runtime.as_str())];
    if !matches!(systemd_state(unit), Ok(UnitState::Active)) { return idle::Stop::NotSent; }
    let stopped = control::run(Path::new("/usr/bin/systemctl"), &["--user", "stop", "--no-block", unit], &env,
        Duration::from_secs(5), 256).is_ok_and(|output| output.status.success());
    if !stopped { return idle::Stop::Unknown; }
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        if matches!(systemd_state(unit), Ok(UnitState::Inactive)) { return idle::Stop::Confirmed; }
        std::thread::sleep(Duration::from_millis(250));
    }
    idle::Stop::Unknown
}

fn valid_run_id(value: &str) -> bool { lower_hex(value, 32) }
fn lower_hex(value: &str, len: usize) -> bool { value.len() == len && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) }
fn valid_machine_id(value: &str) -> bool { !value.is_empty() && value.len() <= 128 && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') }
fn clock_ms() -> Option<u64> {
    SystemTime::now().duration_since(UNIX_EPOCH).ok()
        .and_then(|d| u64::try_from(d.as_millis()).ok()).filter(|&ms| ms != 0)
}
fn now_ms() -> u64 { clock_ms().unwrap_or(0) }
fn home_dir() -> String { std::env::var("HOME").unwrap_or_else(|_| "/".into()) }
fn runtime_dir() -> String { format!("/run/user/{}", unsafe { libc::geteuid() }) }

fn ensure_private_dir(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if !meta.is_dir() || meta.file_type().is_symlink() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, "unsafe directory"));
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            fs::create_dir_all(path)?;
            fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
        }
        Err(e) => return Err(e),
    }
    Ok(())
}

fn ensure_owned_dir(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) => if !meta.is_dir() || meta.file_type().is_symlink() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o022 != 0 {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "unsafe directory"));
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => { fs::create_dir(path)?; fs::set_permissions(path, fs::Permissions::from_mode(0o700))?; }
        Err(e) => return Err(e),
    }
    Ok(())
}

/// A status poll may momentarily hold the nonblocking service lock.
fn worker_lock(path: &Path) -> Result<File,String> {
    for _ in 0..80 {
        match lock(path) {
            Err(reason) if reason == "state lock busy" => std::thread::sleep(std::time::Duration::from_millis(25)),
            result => return result,
        }
    }
    Err("state lock busy".into())
}

fn lock(path: &Path) -> Result<File, String> {
    const UNAVAILABLE: &str = "state lock unavailable";
    let file = OpenOptions::new().read(true).write(true).create(true).truncate(false).mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path).map_err(|_| UNAVAILABLE)?;
    let before = file.metadata().map_err(|_| UNAVAILABLE)?;
    if !private_state::private_regular(&before) {
        return Err(UNAVAILABLE.into());
    }
    let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if result != 0 {
        let code = io::Error::last_os_error().raw_os_error();
        if code == Some(libc::EWOULDBLOCK) || code == Some(libc::EAGAIN) {
            return Err("state lock busy".into());
        }
        return Err(UNAVAILABLE.into());
    }
    // A lock on a replaced inode cannot serialize the next caller.
    let current = fs::symlink_metadata(path).map_err(|_| UNAVAILABLE)?;
    if !private_state::same_file_state(&before, &current) { return Err(UNAVAILABLE.into()); }
    Ok(file)
}

fn write_bytes_atomic(dir: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
    if name.contains('/') || name == "." || name == ".." { return Err("invalid state filename".into()); }
    let temp = dir.join(format!(".{name}.new"));
    let final_path = dir.join(name);
    if path_present_or_unavailable(&final_path) { return Err("state already exists".into()); }
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temp).map_err(|_| "state staging file unavailable")?;
    file.write_all(bytes).map_err(|_| "state write failed")?;
    file.sync_all().map_err(|_| "state sync failed")?;
    if path_present_or_unavailable(&final_path) { return Err("state already exists".into()); }
    fs::rename(&temp, &final_path).map_err(|_| "state publish failed")?;
    sync_dir(dir)
}

fn replace_json_atomic<T: Serialize>(dir: &Path, name: &str, value: &T) -> Result<(), String> {
    if name.contains('/') || name == "." || name == ".." { return Err("invalid state filename".into()); }
    let bytes = serde_json::to_vec(value).map_err(|_| "state encoding failed")?;
    let temp = dir.join(format!(".{name}.update"));
    let final_path = dir.join(name);
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temp).map_err(|_| "state staging file unavailable")?;
    file.write_all(&bytes).map_err(|_| "state write failed")?;
    file.sync_all().map_err(|_| "state sync failed")?;
    let meta = fs::symlink_metadata(&final_path).map_err(|_| "state file disappeared")?;
    if !private_state::private_regular(&meta) {
        return Err("unsafe state file".into());
    }
    fs::rename(&temp, &final_path).map_err(|_| "state replace failed")?;
    sync_dir(dir)
}

fn write_json_atomic<T: Serialize>(dir: &Path, name: &str, value: &T) -> Result<(), String> {
    let bytes = serde_json::to_vec(value).map_err(|_| "state encoding failed")?;
    write_bytes_atomic(dir, name, &bytes)
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, String> {
    let bytes = private_state::read_private(path, MAX_REQUEST_BYTES).map_err(|error| match error {
        private_state::ReadError::Unsafe => "unsafe state file",
        private_state::ReadError::TooLarge => "state file exceeds limit",
        private_state::ReadError::Unavailable | private_state::ReadError::Changed => "state file unavailable",
    })?;
    serde_json::from_slice(&bytes).map_err(|_| "state file invalid".into())
}

fn sync_dir(path: &Path) -> Result<(), String> { File::open(path).and_then(|f| f.sync_all()).map_err(|_| "directory sync failed".into()) }

fn state_dir() -> Result<PathBuf, String> {
    let home = PathBuf::from(std::env::var_os("HOME").ok_or("home unavailable")?);
    if !home.is_absolute() { return Err("home path is not absolute".into()); }
    let meta = fs::symlink_metadata(&home).map_err(|_| "home unavailable")?;
    if !meta.is_dir() || meta.file_type().is_symlink() || meta.uid() != unsafe { libc::geteuid() } { return Err("unsafe home directory".into()); }
    let local = home.join(".local");
    ensure_owned_dir(&local).map_err(|_| "state directory unavailable")?;
    let state = local.join("state");
    ensure_owned_dir(&state).map_err(|_| "state directory unavailable")?;
    Ok(state.join("aether-node"))
}

const STATE_ID_FILE: &str = ".aether-state-id";

/// Read an opaque ID owned by this role's already-validated state directory.
/// A missing file is initialized only on hello; malformed existing state is
/// never repaired because it could be a different or restored state disk.
fn state_id(root: &Path, create: bool) -> Result<String, String> {
    fn read_id(path: &Path) -> Result<String, io::Error> {
        let bytes = private_state::read_private(path, 64)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid state id file"))?;
        let text = String::from_utf8(bytes).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid state id text"))?;
        if !lower_hex(&text, 64) { return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid state id")); }
        Ok(text)
    }

    let dir = fs::symlink_metadata(root).map_err(|_| String::from("state directory unavailable"))?;
    if !dir.is_dir() || dir.file_type().is_symlink() || dir.uid() != unsafe { libc::geteuid() } || dir.mode() & 0o077 != 0 {
        return Err("state directory unavailable".into());
    }
    let path = root.join(STATE_ID_FILE);
    if !create { return read_id(&path).map_err(|_| "state identity unavailable".into()); }

    // Concurrent first hellos serialize around create_new. A loser waits only
    // briefly for the winner's durable publish, then fails closed.
    let lock_path = root.join(".aether-state-id.lock");
    let mut locked = None;
    for _ in 0..40 {
        match lock(&lock_path) {
            Ok(guard) => { locked = Some(guard); break; }
            Err(reason) if reason == "state lock busy" => std::thread::sleep(Duration::from_millis(5)),
            Err(_) => return Err("state identity unavailable".into()),
        }
    }
    let _guard = locked.ok_or("state identity unavailable")?;
    if let Ok(id) = read_id(&path) { return Ok(id); }
    let mut random = [0u8; 32];
    File::open("/dev/urandom").and_then(|mut file| file.read_exact(&mut random))
        .map_err(|_| String::from("state identity unavailable"))?;
    let value: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC).open(&path)
        .map_err(|_| String::from("state identity unavailable"))?;
    file.write_all(value.as_bytes()).and_then(|()| file.sync_all()).map_err(|_| "state identity unavailable")?;
    sync_dir(root)?;
    read_id(&path).map_err(|_| "state identity unavailable".into())
}

fn kernel_boot_identity() -> Result<String, String> {
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id").map_err(|_| "boot identity unavailable")?;
    let normalized: String = boot.trim().bytes().filter(|byte| *byte != b'-').map(char::from).collect();
    if !lower_hex(&normalized, 32) { return Err("boot identity unavailable".into()); }
    Ok(normalized)
}

fn remote_facts(root: &Path, create: bool, boot: Result<String, String>) -> Result<(String, String, u64), String> {
    let normalized = boot?;
    if !lower_hex(&normalized, 32) { return Err("boot identity unavailable".into()); }
    let id = state_id(root, create)?;
    let now = clock_ms().ok_or("clock unavailable")?;
    let boot_id = aether_run::sha256(format!("aether-node-boot-v1:{normalized}:{id}").as_bytes());
    Ok((id, boot_id, now))
}

fn load_config() -> Result<Config, String> {
    if unsafe { libc::geteuid() } == 0 { return Err("refusing a build under root".into()); }
    let home = PathBuf::from(std::env::var_os("HOME").ok_or("home unavailable")?);
    if !home.starts_with("/home") || home.parent() != Some(Path::new("/home"))
        || !home.as_os_str().as_encoded_bytes().iter().all(|c| c.is_ascii_alphanumeric() || b"/_.-".contains(c))
        || home.join(".config/aether-node-agent").try_exists().unwrap_or(true)
        || home.join(".local/state/aether-node-agent").try_exists().unwrap_or(true) {
        return Err("a dedicated build account under /home is required".into());
    }
    let config_root = home.join(".config");
    let config_meta = fs::symlink_metadata(&config_root).map_err(|_| "node policy directory unavailable")?;
    if !config_meta.is_dir() || config_meta.file_type().is_symlink() || config_meta.uid() != unsafe { libc::geteuid() } || config_meta.mode() & 0o022 != 0 {
        return Err("unsafe config directory".into());
    }
    let dir = config_root.join("aether-node");
    let dir_meta = fs::symlink_metadata(&dir).map_err(|_| "node policy directory unavailable")?;
    if !dir_meta.is_dir() || dir_meta.file_type().is_symlink() || dir_meta.uid() != unsafe { libc::geteuid() } || dir_meta.mode() & 0o077 != 0 {
        return Err("unsafe node policy directory".into());
    }
    let path = dir.join("policy.json");
    let meta = fs::symlink_metadata(&path).map_err(|_| "node policy unavailable")?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 || meta.len() > MAX_REQUEST_BYTES as u64 {
        return Err("unsafe node policy file".into());
    }
    let bytes = private_state::read_private(&path, MAX_REQUEST_BYTES)
        .map_err(|_| "node policy unreadable")?;
    let text = String::from_utf8(bytes).map_err(|_| "node policy unreadable")?;
    Config::parse(&text)
}

/// Reads one bounded JSON request and emits one JSON response, with no diagnostics on stdout.
pub fn serve_stdio<B: Backend>(node: &Node<B>, input: impl Read, mut output: impl Write) -> io::Result<()> {
    let mut bytes = Vec::new();
    let read = input.take((MAX_REQUEST_BYTES + 1) as u64).read_to_end(&mut bytes);
    let response = match read {
        Err(_) => Response::Error { rid: 0, reason: "request_read_failed".into() },
        Ok(n) if n == 0 => Response::Error { rid: 0, reason: "empty_request".into() },
        Ok(n) if n > MAX_REQUEST_BYTES => Response::Error { rid: 0, reason: "request_too_large".into() },
        Ok(_) => match serde_json::from_slice::<Request>(&bytes) {
            Ok(request) => node.handle(request),
            Err(_) => Response::Error { rid: 0, reason: "invalid_request".into() },
        },
    };
    serde_json::to_writer(&mut output, &response.to_value())?;
    output.write_all(b"\n")?;
    output.flush()
}

/// CLI entry. Public only so the tiny binary wrapper stays testable and does no argument interpretation.
pub fn cli(args: &[String], input: impl Read, output: impl Write) -> i32 {
    match args {
        [command, ..] if command == "gate" => {
            let original = std::env::var_os("SSH_ORIGINAL_COMMAND").and_then(|value| value.into_string().ok());
            gate::cli(args, original.as_deref(), input, output)
        }
        [command, ..] if command == "__internal-loopback-probe" => isolation::internal_loopback_probe(args),
        [command, ..] if command == "__internal-full-verify" => isolation::internal_full_verify(args),
        [command] if command == "agent-serve" => {
            if !gate::local_only() { 2 } else { agent::cli(args, input, output) }
        }
        [command, ..] if command == "agent-terminal" && gate::local_only() => agent::cli(args, input, output),
        [command, ..] if command == "agent-auth-login" && gate::local_only() => agent::cli(args, input, output),
        [command, ..] if command == "agent-exec" => {
            agent::cli(args, input, output)
        }
        [command] if command == "serve" => {
            if !gate::local_only() { return 2; }
            let node = load_config().and_then(|config| state_dir().and_then(|state| Node::new(config, state, SystemdBackend).map_err(|_| String::from("state unavailable"))));
            match node {
                Ok(node) => if serve_stdio(&node, input, output).is_ok() { 0 } else { 2 },
                Err(_) => serve_unavailable(input, output),
            }
        }
        [command, flag_run, run, flag_attempt, attempt] if command == "exec" && flag_run == "--run" && flag_attempt == "--attempt" => {
            let config = match load_config() { Ok(c) => c, Err(_) => return 2 };
            let state = match state_dir() { Ok(p) => p, Err(_) => return 2 };
            let node = match Node::new(config, state, SystemdBackend) { Ok(n) => n, Err(_) => return 2 };
            let attempt = match attempt.parse::<u32>() { Ok(n) => n, Err(_) => return 2 };
            match node.exec_attempt(run, attempt) { Ok(code) => code, Err(_) => 2 }
        }
        [command] if command == "reconcile-queue" => {
            if !gate::local_only() { return 2; }
            let config = match load_config() { Ok(c) => c, Err(_) => return 2 };
            let state = match state_dir() { Ok(p) => p, Err(_) => return 2 };
            let node = match Node::new(config, state, SystemdBackend) { Ok(n) => n, Err(_) => return 2 };
            if node.reconcile_and_promote().is_ok() { 0 } else { 2 }
        }
        _ => 2,
    }
}

fn serve_unavailable(input: impl Read, mut output: impl Write) -> i32 {
    let mut limited = Vec::new();
    let _ = input.take((MAX_REQUEST_BYTES + 1) as u64).read_to_end(&mut limited);
    let _ = serde_json::to_writer(&mut output, &failure(0, "error", "node_policy_unavailable"));
    let _ = output.write_all(b"\n");
    let _ = output.flush();
    2
}

#[cfg(test)]
mod build_unit_tests {
    use super::*;

    #[test]
    fn confirmed_expiry_is_not_lost_to_the_final_clock_check() {
        use std::os::unix::process::ExitStatusExt;
        let success = RecipeOutcome::Exited(std::process::ExitStatus::from_raw(0));
        assert_eq!(success.at_finish(Ok(true)), Ok(success));
        assert_eq!(success.at_finish(Ok(false)), Ok(RecipeOutcome::PermitTimedOut));
        assert_eq!(RecipeOutcome::PermitTimedOut.at_finish(Ok(false)), Ok(RecipeOutcome::PermitTimedOut));
        assert!(success.at_finish(Err("clock".into())).is_err());
    }

    #[test]
    fn invalid_evidence_is_a_failed_recipe_not_a_timeout() {
        let RecipeOutcome::Exited(status) = RecipeOutcome::invalid_evidence() else { panic!("exit required"); };
        assert_eq!(status.code(), Some(1));
        assert!(!status.success());
    }

    #[test]
    fn stopped_wrapper_is_not_idle_until_all_bound_services_are_idle() {
        use UnitState::{Active, Inactive};

        let wrapper = unit_name(&"a".repeat(32), 8);
        let prefix = format!("aether-node-job-{}-8", "a".repeat(32));
        for service in ["full-probe", "npm", "full", "release", "cargo-0", "cargo-1", "cargo-2", "cargo-3", "cargo-4"] {
            let still_running = format!("{prefix}-{service}.service");
            let state = build_unit_state(&wrapper, |name| {
                Ok(if name == still_running { Active } else { Inactive })
            });
            assert_eq!(state, Ok(Active), "{service}");
        }

        let failed_probe = build_unit_state(&wrapper, |name| {
            if name.ends_with("-full-probe.service") { Err("unknown".into()) } else { Ok(Inactive) }
        });
        assert_eq!(failed_probe, Err("unknown".into()));
        assert_eq!(build_unit_state(&wrapper, |_| Ok(Inactive)), Ok(Inactive));
        assert_eq!(build_unit_state(&wrapper, |name| {
            assert_eq!(name, wrapper);
            Ok(Active)
        }), Ok(Active));
    }

    #[test]
    fn windows_release_policy_is_opt_in_and_advertises_its_capability() {
        let old: ProjectPolicy = serde_json::from_value(json!({"sourceBare":"/srv/repo.git","full":true,"release":false})).unwrap();
        assert!(!old.release_windows);
        let enabled: ProjectPolicy = serde_json::from_value(json!({"sourceBare":"/srv/repo.git","full":false,"release":false,"releaseWindows":true})).unwrap();
        assert!(enabled.release_windows);
        let hello = Response::Hello { rid: 1, machine: "build".into(), state_id: "a".repeat(64), boot_id: "b".repeat(32), now_ms: 1, deliver_dual: false }.to_value();
        assert!(hello["result"]["caps"].as_array().unwrap().iter().any(|cap| cap == aether_run::windows_release::CAPABILITY));
        assert!(hello["result"]["caps"].as_array().unwrap().iter().any(|cap| cap == aether_run::BUILD_QUEUE_CAPABILITY));
        assert!(!hello["result"]["caps"].as_array().unwrap().iter().any(|cap| cap == aether_run::deliver::CAPABILITY));
        let dual_hello = Response::Hello { rid: 1, machine: "build".into(), state_id: "a".repeat(64), boot_id: "b".repeat(32), now_ms: 1, deliver_dual: true }.to_value();
        assert!(dual_hello["result"]["caps"].as_array().unwrap().iter().any(|cap| cap == aether_run::deliver::CAPABILITY));
    }

    #[test]
    fn deliver_recipe_requires_full_release_and_windows_release_opt_ins() {
        let id = "a".repeat(32);
        let limits = aether_run::Limits { time_secs: 60, idle_secs: None, log_mb: 1, recheck_secs: None };
        let recipe = aether_run::Recipe { recipe: 1, name: aether_run::deliver::RECIPE.into(), title: "Dual deliver".into(),
            kind: aether_run::RecipeKind::Task, source: Some(aether_run::RecipeSource::Project),
            steps: vec![aether_run::Step { run: vec!["node".into(), "scripts/verify.mjs".into(), aether_run::deliver::RECIPE.into()], cwd: ".".into(), name: None, tests: false }],
            limits: limits.clone(), retry: Default::default(), effects: aether_run::Effects::None, recheck: None, outputs: vec![] };
        let permit = aether_run::Permit { version: 1, run: id.clone(), limits: limits.clone(), retries: Default::default(), effects: aether_run::Effects::None, deadline_ms: u64::MAX };
        let run = aether_run::Run::new(id, "b".repeat(64), "c".repeat(40), "machine", "owner", recipe, permit).unwrap();
        let policy = |full, release, release_windows| ProjectPolicy { source_bare: PathBuf::from("/srv/repo.git"), allow_import: false, full, release, release_windows };
        for (full, release, release_windows) in [(true, true, false), (true, false, true), (false, true, true), (false, false, false)] {
            assert_eq!(fixed_recipe(&run, &policy(full, release, release_windows)), Err("recipe_not_allowed".into()));
        }
        assert_eq!(fixed_recipe(&run, &policy(true, true, true)), Ok(aether_run::deliver::RECIPE));

        let mut wrong_argv = run.clone();
        wrong_argv.recipe.steps[0].run[2] = "full".into();
        assert_eq!(fixed_recipe(&wrong_argv, &policy(true, true, true)), Err("recipe_argv_not_allowed".into()));
    }

    #[test]
    fn windows_release_requires_the_project_specific_opt_in() {
        let id = "a".repeat(32);
        let limits = aether_run::Limits { time_secs: 60, idle_secs: None, log_mb: 1, recheck_secs: None };
        let recipe = aether_run::Recipe { recipe: 1, name: aether_run::windows_release::RECIPE.into(), title: "Windows release".into(),
            kind: aether_run::RecipeKind::Task, source: Some(aether_run::RecipeSource::Project),
            steps: vec![aether_run::Step { run: vec!["node".into(), "scripts/verify.mjs".into(), aether_run::windows_release::RECIPE.into()], cwd: ".".into(), name: None, tests: false }],
            limits: limits.clone(), retry: Default::default(), effects: aether_run::Effects::None, recheck: None, outputs: vec![] };
        let permit = aether_run::Permit { version: 1, run: id.clone(), limits: limits.clone(), retries: Default::default(), effects: aether_run::Effects::None, deadline_ms: u64::MAX };
        let run = aether_run::Run::new(id, "b".repeat(64), "c".repeat(40), "machine", "owner", recipe, permit).unwrap();
        let project = |release_windows| ProjectPolicy { source_bare: PathBuf::from("/srv/repo.git"), allow_import: false, full: false, release: false, release_windows };
        assert_eq!(fixed_recipe(&run, &project(false)), Err("recipe_not_allowed".into()));
        assert_eq!(fixed_recipe(&run, &project(true)), Ok(aether_run::windows_release::RECIPE));
    }
}
