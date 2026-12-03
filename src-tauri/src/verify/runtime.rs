//! The production adapters of the verification pipeline: the receipt store on `Memory`, the pipeline with the real
//! collaborators (snapshot, executor, clock) and the folders it works in.
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use super::baseline::Baseline;
use super::config::Config;
use super::exec;
use super::git::{GitReader, SystemGit};
use super::scheduler::{OnReceipt, Pipeline, Scheduler, Store};
use super::snapshot;
use super::worker::{self, Dirs, Done, Env, Job, Previous};
use super::Verify;
use crate::model::{Agent, AgentEvent};
use crate::persistence::verify_config::VerifyConfig;
use crate::persistence::verify_receipts::{ReceiptInput, ReceiptPolicy};
use crate::persistence::Memory;

/// How long one check may run when the user did not ask for another limit.
#[allow(dead_code)] // No production caller until the wiring in lib.rs.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(600);

/// The receipt store on the app's `Memory`.
#[allow(dead_code)] // No production caller until the wiring in lib.rs.
pub struct MemoryStore(pub Arc<Memory>);

impl Store for MemoryStore {
    fn previous(&self, project: &str) -> Option<Previous> {
        let row = self.0.verify_receipt_last_for_project(project).ok()??;
        // Only a receipt that judged the tree can make an identical tree be skipped.
        matches!(row.verdict.as_str(), "passed" | "failed").then(|| Previous { head: row.head, fingerprint: row.fingerprint, command: row.command, tests: row.test_count })
    }

    fn insert(&self, receipt: &ReceiptInput, now_ms: u64) -> Result<i64, String> {
        self.0.verify_receipt_insert(receipt, now_ms, ReceiptPolicy::default())
    }
}

/// The pipeline with the real collaborators.
#[allow(dead_code)] // No production caller until the wiring in lib.rs.
pub struct ProdPipeline {
    pub git: Arc<dyn GitReader>,
    pub events: Arc<dyn Fn(&str) -> Vec<AgentEvent> + Send + Sync>,
    pub dirs: Dirs,
    pub host_env: Vec<(String, String)>,
    pub timeout: Duration,
}

impl Pipeline for ProdPipeline {
    fn run(&self, job: &Job, before: Option<Baseline>, previous: Option<Previous>, stop: &AtomicBool) -> Done {
        let env = Env {
            git: &*self.git,
            events: &*self.events,
            before,
            previous,
            dirs: &self.dirs,
            host_env: &self.host_env,
            timeout: self.timeout,
            snapshot: &|git, project, dest, stop| snapshot::take(git, project, dest, stop),
            execute: &|command, ctx, stop| exec::execute(command, ctx, &exec::job_containment, stop),
            now_ms: crate::collector::now_ms(),
        };
        worker::run_job(job, &env, stop)
    }
}

/// `%LOCALAPPDATA%\agent-radar`, only when the variable holds an absolute path.
#[allow(dead_code)] // No production caller until the wiring in lib.rs.
pub fn base_from(local_app_data: Option<OsString>) -> Option<PathBuf> {
    crate::platform_paths::windows_state_dir(local_app_data)
}

#[allow(dead_code)] // No production caller until the wiring in lib.rs.
/// The state folder of this platform (`platform_paths::local_state_dir`): `agent-radar` under `%LOCALAPPDATA%` on
/// Windows, `$XDG_STATE_HOME/aether` on Linux.
pub fn default_base() -> Option<PathBuf> { crate::platform_paths::local_state_dir() }

/// Where the pipeline keeps its files under `base`; creates nothing.
#[allow(dead_code)] // No production caller until the wiring in lib.rs.
pub fn data_dirs(base: &Path) -> Dirs {
    let root = base.join("verify");
    Dirs { snapshots: root.join("snapshots"), scratch: root.join("scratch"), target: root.join("target") }
}

/// Creates the folders and removes what an earlier run left in `snapshots` and `scratch`; returns how many folders went.
#[allow(dead_code)] // No production caller until the wiring in lib.rs.
pub fn prepare(dirs: &Dirs) -> usize {
    for dir in [&dirs.snapshots, &dirs.scratch, &dirs.target] {
        let _ = std::fs::create_dir_all(dir);
    }
    worker::sweep_snapshots(&dirs.snapshots) + worker::sweep_snapshots(&dirs.scratch)
}

/// The environment of this process, for the executor to filter.
#[allow(dead_code)] // No production caller until the wiring in lib.rs.
pub fn host_env_now() -> Vec<(String, String)> { std::env::vars().collect() }

/// Everything the app keeps running for the verifier. `scheduler` is `None` when nothing can ever run.
#[allow(dead_code)] // No production caller until the wiring in lib.rs.
pub struct Started {
    pub verify: Arc<Verify>,
    pub config: Arc<Config>,
    pub scheduler: Option<Arc<Scheduler>>,
}

/// Builds the verifier from its parts. Without a `Memory` or a base folder nothing is ever scheduled (fail closed).
#[allow(dead_code)] // No production caller until the wiring in lib.rs.
pub fn assemble(
    memory: Option<Arc<Memory>>,
    events: Arc<dyn Fn(&str) -> Vec<AgentEvent> + Send + Sync>,
    base: Option<PathBuf>,
    on_receipt: OnReceipt,
    tick: Duration,
) -> Started {
    let config = Arc::new(Config::new());
    if let Some(memory) = &memory {
        config.load(memory);
    }
    let verify = Arc::new(Verify::new(config.predicate(), Arc::new(SystemGit)));
    let scheduler = match (memory, base) {
        (Some(memory), Some(base)) => {
            let dirs = data_dirs(&base);
            prepare(&dirs);
            let pipeline = ProdPipeline { git: Arc::new(SystemGit), events, dirs, host_env: host_env_now(), timeout: DEFAULT_TIMEOUT };
            let scheduler = Scheduler::new(verify.clone(), config.clone(), Arc::new(pipeline), Arc::new(MemoryStore(memory)), on_receipt);
            scheduler.start(tick);
            Some(scheduler)
        }
        _ => None,
    };
    Started { verify, config, scheduler }
}

/// Serializes `set_config` (the store write plus the cache update).
static SET_CONFIG: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Saves the user's choice for a project and makes it effective at once. Enabling needs a real git work tree.
#[allow(dead_code)] // No production caller until the wiring in lib.rs.
pub fn set_config(memory: &Memory, config: &Config, project: &str, command: &str, enabled: bool, now_ms: u64) -> Result<VerifyConfig, String> {
    if enabled {
        let dir = Path::new(project);
        if !dir.is_dir() || SystemGit.toplevel(dir, &AtomicBool::new(false)).is_err() {
            return Err("El proyecto debe ser una carpeta con un repositorio git.".to_string());
        }
    }
    // The store write and the cache update are one step: two calls racing can no longer leave them in different orders.
    let _one_at_a_time = SET_CONFIG.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let row = memory.verify_config_set(project, command, enabled, now_ms)?;
    config.apply(&row);
    Ok(row)
}

/// A check command the UI can offer for a project.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Suggestion {
    pub name: String,
    pub command: String,
}

/// A runner that never starts a program. The suggestions only read the project's manifests, so the card is built without
/// git: a repository can configure git to run programs (filters, fsmonitor...) and merely opening the settings must not.
struct NoPrograms;

impl crate::aether::workspace::Runner for NoPrograms {
    fn run(&self, _program: &str, _args: &[String], _cwd: &Path) -> Result<(i32, String), String> {
        Err("no se ejecuta ningún programa para sugerir comandos".to_string())
    }
}

/// The commands of the project's card that the allowlist accepts, in canonical form, without repeats, at most 8.
/// Reads manifests only; it never starts a program.
pub fn suggest_commands(project: &str) -> Vec<Suggestion> {
    let dir = Path::new(project);
    if !dir.is_absolute() || !dir.is_dir() {
        return Vec::new();
    }
    let Ok(card) = crate::aether::project_card::build_card(&NoPrograms, dir) else { return Vec::new() };
    let mut out: Vec<Suggestion> = Vec::new();
    for (name, line) in card.commands {
        let Ok(checked) = super::allowlist::check(&line) else { continue };
        let command = checked.display();
        if out.iter().any(|s| s.command == command) {
            continue;
        }
        out.push(Suggestion { name, command });
        if out.len() == 8 {
            break;
        }
    }
    out
}

/// The agent a receipt names (the lowercase name `Agent` is written with), or `None`.
#[allow(dead_code)] // No production caller until the wiring in lib.rs.
pub fn parse_agent(text: &str) -> Option<Agent> {
    // The exhaustive match makes a new `Agent` variant a compile error here until it is listed.
    fn listed(agent: Agent) -> Agent {
        match agent {
            Agent::Claude | Agent::Codex | Agent::Opencode | Agent::Agy | Agent::Deepseek => agent,
        }
    }
    [Agent::Claude, Agent::Codex, Agent::Opencode, Agent::Agy, Agent::Deepseek]
        .into_iter()
        .map(listed)
        .find(|agent| format!("{agent:?}").to_lowercase() == text)
}

/// The `verify://state` payload: which job started or finished, and how (the UI shows "verificando…" from it).
#[allow(dead_code)] // Used by the event wiring in lib.rs.
pub fn state_json(event: &super::scheduler::StateEvent) -> serde_json::Value {
    use super::scheduler::{Finish, Phase};
    let mut out = serde_json::json!({ "sessionId": event.session_id, "project": event.project });
    let map = out.as_object_mut().expect("an object");
    match &event.phase {
        Phase::Started => { map.insert("phase".into(), "started".into()); }
        Phase::Finished(finish) => {
            map.insert("phase".into(), "finished".into());
            match finish {
                Finish::Receipt(id) => { map.insert("outcome".into(), "receipt".into()); map.insert("id".into(), (*id).into()); }
                Finish::Skipped => { map.insert("outcome".into(), "skipped".into()); }
                Finish::Aborted => { map.insert("outcome".into(), "aborted".into()); }
                Finish::Failed => { map.insert("outcome".into(), "failed".into()); }
            }
        }
    }
    out
}
