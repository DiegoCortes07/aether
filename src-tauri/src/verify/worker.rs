//! The verification pipeline for one job: the baseline after the turn, what the turn touched, a snapshot, the confirmed check
//! run on the snapshot and the receipt of it. Every collaborator comes in through `Env`, so the pipeline runs on fakes.
use std::collections::hash_map::DefaultHasher;
use std::collections::BTreeSet;
use std::hash::{Hash, Hasher};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::baseline::{self, Baseline};
use super::exec;
use super::git::{self, GitReader};
use super::integrity::{self, Evidence, Report};
use super::snapshot;
use crate::model::{Agent, AgentEvent};
use crate::persistence::verify_receipts::{ReceiptInput, ReceiptSource};

/// One verification to do.
pub struct Job {
    pub session_id: String,
    pub agent: Agent,
    /// The raw absolute project folder.
    pub project: String,
    /// The confirmed canonical command.
    pub command: String,
    /// "Ejecutar de todos modos": run even when nothing changed or a verification input was touched.
    pub force: bool,
}

/// Where the pipeline keeps its files.
pub struct Dirs {
    pub snapshots: PathBuf,
    pub scratch: PathBuf,
    pub target: PathBuf,
}

/// The project's last receipt, to tell an unchanged tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Previous {
    pub head: Option<String>,
    pub fingerprint: String,
    /// The command text stored in that receipt (capped like `Frame::receipt` caps it).
    pub command: String,
    /// The test count of that receipt, when it had one.
    pub tests: Option<u64>,
}

pub struct Env<'a> {
    pub git: &'a dyn GitReader,
    /// The events of a session.
    pub events: &'a dyn Fn(&str) -> Vec<AgentEvent>,
    /// The baseline fixed at the start of the turn.
    pub before: Option<Baseline>,
    pub previous: Option<Previous>,
    pub dirs: &'a Dirs,
    pub host_env: &'a [(String, String)],
    pub timeout: Duration,
    /// Production: `snapshot::take`.
    pub snapshot: &'a dyn Fn(&dyn GitReader, &Path, &Path, &AtomicBool) -> snapshot::Outcome,
    /// Production: `exec::execute` with `exec::job_containment`.
    pub execute: &'a dyn Fn(&str, &exec::Context, &AtomicBool) -> exec::Run,
    pub now_ms: u64,
}

pub enum Done {
    /// Nothing to record.
    Skipped(String),
    Receipt(ReceiptInput),
}

const EXCERPT_CHARS: usize = 300;
const COMMAND_CHARS: usize = 120;
const LISTED_INPUTS: usize = 5;

/// What every receipt of one job shares; the verdict and what came with it are filled in by each step.
struct Frame<'a> {
    job: &'a Job,
    head: Option<String>,
    fingerprint: String,
    integrity: String,
    /// How many tests the previous judged receipt of the project counted, to show a suite that shrank.
    tests_before: Option<u64>,
}

impl Frame<'_> {
    fn receipt(&self, verdict: &str, excerpt: &str) -> ReceiptInput {
        ReceiptInput {
            session_id: self.job.session_id.clone(),
            agent: format!("{:?}", self.job.agent).to_lowercase(),
            project: self.job.project.clone(),
            head: self.head.clone().filter(|h| git::is_commit_id(h)),
            fingerprint: self.fingerprint.clone(),
            command: self.job.command.chars().take(COMMAND_CHARS).collect(),
            verdict: verdict.to_string(),
            exit_code: None,
            duration_ms: 0,
            test_count: None,
            integrity: self.integrity.clone(),
            excerpt: head_of(excerpt),
            source: ReceiptSource { kind: "verify_run".into(), reference: uuid::Uuid::new_v4().to_string() },
        }
    }

    fn done(&self, verdict: &str, excerpt: &str) -> Done { Done::Receipt(self.receipt(verdict, excerpt)) }
}

fn flatten(text: &str) -> String { text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect() }

/// The first characters of a text, flattened to one line.
fn head_of(text: &str) -> String { flatten(text).chars().take(EXCERPT_CHARS).collect() }

/// The last characters of a text, flattened to one line.
fn tail_of(text: &str) -> String {
    let flat = flatten(text);
    let skip = flat.chars().count().saturating_sub(EXCERPT_CHARS);
    flat.chars().skip(skip).collect()
}

fn integrity_text(report: Option<&Report>, snapshot_partial: bool) -> String {
    let (tests, inputs, outside, partial, changed) = match report {
        Some(r) => (r.tests.len(), r.inputs.len(), r.outside.len(), r.evidence_partial || snapshot_partial, r.changed),
        None => (0, 0, 0, snapshot_partial, 0),
    };
    format!("tests_touched={tests};inputs={inputs};outside={outside};partial={partial};changed={changed}")
}

/// A receipt for a job that never got to look at the tree after the turn.
fn blind(job: &Job, why: &str) -> Done {
    let frame = Frame { job, head: None, fingerprint: tree_fingerprint(&job.project, &Baseline::default()), integrity: integrity_text(None, false), tests_before: None };
    frame.done("unavailable", why)
}

/// The baseline fixed at the start of the turn, or the receipt that says there is none.
fn start_of_turn<'a>(job: &Job, env: &'a Env) -> Result<&'a Baseline, Done> {
    match &env.before {
        None => Err(blind(job, "sin línea base del turno")),
        Some(b) => match &b.unavailable {
            Some(why) => Err(blind(job, &format!("sin línea base del turno: {why}"))),
            None => Ok(b),
        },
    }
}

fn evidence_of(job: &Job, env: &Env, dir: &Path, stop: &AtomicBool) -> Evidence {
    let root = env.git.toplevel(dir, stop).map(|p| p.to_string_lossy().into_owned());
    let prefix = env.git.prefix(dir, stop);
    match (root, prefix) {
        (Ok(root), Ok(prefix)) => integrity::evidence_from_events(&(env.events)(&job.session_id), job.agent, &root, &prefix),
        _ => Evidence { writes: BTreeSet::new(), partial: true },
    }
}

fn blocked_by_inputs(report: &Report) -> String {
    let paths: Vec<&str> = report.inputs.iter().take(LISTED_INPUTS).map(|i| i.path.as_str()).collect();
    format!("entradas de verificación modificadas: {}", paths.join(", "))
}

pub fn run_job(job: &Job, env: &Env, stop: &AtomicBool) -> Done {
    if stop.load(Ordering::SeqCst) {
        return Done::Skipped("la sesión se reanudó".into());
    }
    let before = match start_of_turn(job, env) {
        Ok(b) => b,
        Err(done) => return done,
    };
    let dir = Path::new(&job.project);
    let after = baseline::capture(env.git, dir, stop);
    if let Some(why) = &after.unavailable {
        return blind(job, why);
    }
    let committed = integrity::committed_changes(env.git, dir, before, &after, stop);
    let fingerprint = tree_fingerprint(&job.project, &after);
    let Some(changes) = integrity::turn_changes(before, &after, committed.as_deref()) else {
        let frame = Frame { job, head: after.head.clone(), fingerprint, integrity: integrity_text(None, false), tests_before: None };
        return frame.done("unavailable", "no se pudo saber qué cambió el turno");
    };
    // Same tree AND the same check: another command on an unchanged tree is a new question, not a repeat.
    let stored_command: String = job.command.chars().take(COMMAND_CHARS).collect();
    if !job.force && env.previous.as_ref().is_some_and(|p| p.head == after.head && p.fingerprint == fingerprint && p.command == stored_command) {
        return Done::Skipped("el árbol no cambió desde el último recibo".into());
    }
    let evidence = evidence_of(job, env, dir, stop);
    let report = integrity::analyse(&changes, &evidence, None, None);
    let tests_before = env.previous.as_ref().and_then(|p| p.tests);
    let mut frame = Frame { job, head: after.head.clone(), fingerprint, integrity: integrity_text(Some(&report), false), tests_before };
    if report.blocks_auto_run() && !job.force {
        return frame.done("not_run", &blocked_by_inputs(&report));
    }
    check_on_snapshot(&mut frame, &report, env, stop)
}

/// Copies the tree, runs the check on the copy and gives the copy and its scratch folder back whatever happens.
fn check_on_snapshot(frame: &mut Frame, report: &Report, env: &Env, stop: &AtomicBool) -> Done {
    let job = frame.job;
    let id = uuid::Uuid::new_v4().to_string();
    let dest = env.dirs.snapshots.join(&id);
    let (taken, partial) = match (env.snapshot)(env.git, Path::new(&job.project), &dest, stop) {
        snapshot::Outcome::Ready(s) => (s, false),
        snapshot::Outcome::Partial(s) => (s, true),
        snapshot::Outcome::Unstable => {
            let _ = std::fs::remove_dir_all(&dest);
            return frame.done("unavailable", "los archivos cambiaban mientras se hacía la copia");
        }
        snapshot::Outcome::Unavailable(why) => {
            let _ = std::fs::remove_dir_all(&dest);
            return frame.done("unavailable", &why);
        }
    };
    frame.integrity = integrity_text(Some(report), partial);
    let scratch = env.dirs.scratch.join(&id);
    let ran = run_in(job, env, &taken, &scratch, stop);
    taken.discard();
    let _ = std::fs::remove_dir_all(&scratch);
    match ran {
        Err(why) => frame.done("unavailable", &why),
        Ok(_) if stop.load(Ordering::SeqCst) => Done::Skipped("la sesión se reanudó durante la verificación".into()),
        Ok(run) => verdict_of(frame, &run, partial),
    }
}

fn run_in(job: &Job, env: &Env, taken: &snapshot::Snapshot, scratch: &Path, stop: &AtomicBool) -> Result<exec::Run, String> {
    std::fs::create_dir_all(scratch).map_err(|e| format!("no se pudo preparar la carpeta temporal: {e}"))?;
    let ctx = exec::Context {
        cwd: taken.root.join(&taken.project_rel),
        scratch: scratch.to_path_buf(),
        target_dir: Some(env.dirs.target.clone()),
        host_env: env.host_env.to_vec(),
        timeout: env.timeout,
        forbidden: vec![PathBuf::from(&job.project), taken.root.clone()],
    };
    catch_unwind(AssertUnwindSafe(|| (env.execute)(&job.command, &ctx, stop))).map_err(|_| "el ejecutor falló".to_string())
}

fn verdict_of(frame: &Frame, run: &exec::Run, partial: bool) -> Done {
    let count = || integrity::count_tests(&run.summary, run.summary_truncated);
    let (verdict, exit_code, excerpt, test_count) = match &run.outcome {
        exec::Outcome::Exited(0) => {
            let last = run.summary.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("");
            if partial {
                // A pass on a copy that lacks files proves nothing: never green. A failure or a timeout stays what it was.
                ("unavailable", Some(0), "copia parcial: el check pasó, pero no se copiaron todos los archivos".to_string(), count())
            } else {
                ("passed", Some(0), tail_of(last), count())
            }
        }
        exec::Outcome::Exited(n) => ("failed", Some(i64::from(*n)), tail_of(&run.output), count()),
        exec::Outcome::TimedOut => ("timeout", None, tail_of(&run.output), count()),
        exec::Outcome::Stopped => return Done::Skipped("la verificación se detuvo".into()),
        exec::Outcome::NotRun(why) => ("not_run", None, head_of(why), None),
        exec::Outcome::Failed(why) => ("unavailable", None, head_of(why), None),
    };
    let mut receipt = frame.receipt(verdict, &excerpt);
    receipt.exit_code = exit_code;
    receipt.duration_ms = run.duration_ms;
    receipt.test_count = test_count;
    // A verdict about the code (not a refusal to run it) says how many tests the last verdict counted: a suite that
    // shrank between two green runs is something the user should see.
    if let (Some(before), true) = (frame.tests_before, matches!(verdict, "passed" | "failed" | "timeout")) {
        receipt.integrity.push_str(&format!(";tests_before={before}"));
    }
    Done::Receipt(receipt)
}

/// A hash of the state of the tree after the turn: lowercase hexadecimal, the same for the same tree whatever the order of the entries.
pub fn tree_fingerprint(project: &str, after: &Baseline) -> String {
    let mut entries: Vec<_> = after.entries.iter().collect();
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    let pass = |salt: u64| {
        let mut h = DefaultHasher::new();
        salt.hash(&mut h);
        project.hash(&mut h);
        after.head.hash(&mut h);
        entries.len().hash(&mut h);
        for e in &entries {
            (&e.path, &e.status, e.size, e.mtime_ms).hash(&mut h);
        }
        h.finish()
    };
    format!("{:016x}{:016x}", pass(0x9e37_79b9_7f4a_7c15), pass(0xc2b2_ae3d_27d4_eb4f))
}

/// At startup: removes every folder left in `root` by a run that did not finish. Files and `root` itself stay. Returns how many.
pub fn sweep_snapshots(root: &Path) -> usize {
    let Ok(children) = std::fs::read_dir(root) else { return 0 };
    children
        .flatten()
        .filter(|c| c.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|c| std::fs::remove_dir_all(c.path()).is_ok())
        .count()
}
