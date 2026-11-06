//! The production adapters of the verification pipeline: the receipt store on `Memory`, the pipeline with the real
//! collaborators (snapshot, executor, clock) and the folders it works in.
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use super::baseline::Baseline;
use super::exec;
use super::git::GitReader;
use super::scheduler::{Pipeline, Store};
use super::snapshot;
use super::worker::{self, Dirs, Done, Env, Job, Previous};
use crate::model::AgentEvent;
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
        matches!(row.verdict.as_str(), "passed" | "failed").then(|| Previous { head: row.head, fingerprint: row.fingerprint })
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
    let value = local_app_data.filter(|v| !v.is_empty())?;
    let path = PathBuf::from(value);
    path.is_absolute().then(|| path.join("agent-radar"))
}

#[allow(dead_code)] // No production caller until the wiring in lib.rs.
pub fn default_base() -> Option<PathBuf> { base_from(std::env::var_os("LOCALAPPDATA")) }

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
