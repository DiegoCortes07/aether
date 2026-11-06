use super::baseline::{self, Baseline, Entry};
use super::exec;
use super::git::{GitOutput, GitReader};
use super::snapshot::{self, Snapshot};
use super::worker::*;
use crate::model::{Agent, AgentEvent, Kind};
use crate::persistence::verify_receipts::ReceiptInput;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

const H1: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const H2: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const NOW: u64 = 1_700_000_000_000;
const SESSION: &str = "session-1";

// ---- fakes -----------------------------------------------------------------------------------------------------

/// A git whose answers are set by the test; it counts the status reads.
struct TestGit {
    status: Mutex<Result<GitOutput, String>>,
    head: Mutex<Result<Option<String>, String>>,
    between: Mutex<Result<GitOutput, String>>,
    status_calls: AtomicUsize,
}

impl GitReader for TestGit {
    fn status(&self, _dir: &Path, _stop: &AtomicBool) -> Result<GitOutput, String> {
        self.status_calls.fetch_add(1, Ordering::SeqCst);
        self.status.lock().unwrap().clone()
    }
    fn head(&self, _dir: &Path, _stop: &AtomicBool) -> Result<Option<String>, String> { self.head.lock().unwrap().clone() }
    fn changed_between(&self, _dir: &Path, _from: &str, _to: &str, _stop: &AtomicBool) -> Result<GitOutput, String> { self.between.lock().unwrap().clone() }
}

fn nul(records: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    for r in records { out.extend_from_slice(r.as_bytes()); out.push(0); }
    out
}

fn output(bytes: Vec<u8>) -> GitOutput { GitOutput { bytes, truncated: false } }

#[derive(Clone)]
enum Snap {
    Ready,
    Partial,
    Unstable,
    Unavailable(String),
    /// Ready, with the project at this folder inside the copy.
    ReadyIn(String),
    Never,
}

#[derive(Clone)]
enum Exec {
    Returns(exec::Run),
    /// Sets the stop flag, as a session that resumed during the check, then returns.
    SetsStop(exec::Run),
    Panics,
    Never,
}

fn run_with(outcome: exec::Outcome) -> exec::Run {
    exec::Run { outcome, duration_ms: 1234, output: String::new(), total_bytes: 0, truncated: false, summary: String::new(), summary_truncated: false }
}

fn passing() -> exec::Run {
    exec::Run {
        summary: "running 2 tests\ntest result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n".into(),
        ..run_with(exec::Outcome::Exited(0))
    }
}

fn edit(path: &str) -> AgentEvent {
    let mut e = AgentEvent::new(Agent::Claude, SESSION, 1, Kind::ToolStart);
    e.tool = Some("Edit".into());
    e.detail = Some(path.into());
    e
}

fn start_of_turn() -> Baseline { Baseline { entries: vec![], truncated: false, unavailable: None, head: Some(H1.into()) } }

/// A project folder on disk plus every collaborator of `run_job`, recording what was called.
struct Rig {
    root: PathBuf,
    project: PathBuf,
    dirs: Dirs,
    git: TestGit,
    before: Option<Baseline>,
    previous: Option<Previous>,
    events: Vec<AgentEvent>,
    host_env: Vec<(String, String)>,
    timeout: Duration,
    snapshot: Mutex<Snap>,
    exec: Mutex<Exec>,
    snapshot_dests: Mutex<Vec<PathBuf>>,
    exec_calls: Mutex<Vec<(String, exec::Context)>>,
    snapshot_projects: Mutex<Vec<PathBuf>>,
    scratch_seen: Mutex<Vec<bool>>,
}

impl Rig {
    /// A turn that added `src/a.rs` (the session wrote it) and `tests/t.rs` (nobody wrote it), on an unmoved branch.
    fn new(tag: &str) -> Rig {
        let root = std::env::temp_dir().join(format!("agent-radar-worker-{tag}-{}", uuid::Uuid::new_v4()));
        let project = root.join("project");
        std::fs::create_dir_all(project.join("src")).unwrap();
        std::fs::create_dir_all(project.join("tests")).unwrap();
        std::fs::write(project.join("src").join("a.rs"), "fn a() {}").unwrap();
        std::fs::write(project.join("tests").join("t.rs"), "#[test] fn t() {}").unwrap();
        let dirs = Dirs { snapshots: root.join("snapshots"), scratch: root.join("scratch"), target: root.join("target") };
        std::fs::create_dir_all(&dirs.snapshots).unwrap();
        Rig {
            root,
            project,
            dirs,
            git: TestGit {
                status: Mutex::new(Ok(output(nul(&["? src/a.rs", "? tests/t.rs"])))),
                head: Mutex::new(Ok(Some(H1.into()))),
                between: Mutex::new(Err("no se puede comparar commits".into())),
                status_calls: AtomicUsize::new(0),
            },
            before: Some(start_of_turn()),
            previous: None,
            events: vec![edit("src/a.rs")],
            host_env: vec![("PATH".into(), "C:/tools".into())],
            timeout: Duration::from_secs(77),
            snapshot: Mutex::new(Snap::Ready),
            exec: Mutex::new(Exec::Returns(passing())),
            snapshot_dests: Mutex::new(vec![]),
            exec_calls: Mutex::new(vec![]),
            snapshot_projects: Mutex::new(vec![]),
            scratch_seen: Mutex::new(vec![]),
        }
    }

    fn job(&self, force: bool) -> Job {
        Job { session_id: SESSION.into(), agent: Agent::Claude, project: self.project.to_string_lossy().into_owned(), command: "cargo test".into(), force }
    }

    fn set_status(&self, records: &[&str]) { *self.git.status.lock().unwrap() = Ok(output(nul(records))); }
    fn set_head(&self, head: &str) { *self.git.head.lock().unwrap() = Ok(Some(head.into())); }
    fn set_exec(&self, e: Exec) { *self.exec.lock().unwrap() = e; }
    fn set_snapshot(&self, s: Snap) { *self.snapshot.lock().unwrap() = s; }
    fn forbid_running(&self) {
        self.set_exec(Exec::Never);
        self.set_snapshot(Snap::Never);
    }

    fn fake_snapshot(&self, dest: &Path) -> snapshot::Outcome {
        self.snapshot_dests.lock().unwrap().push(dest.to_path_buf());
        let mode = self.snapshot.lock().unwrap().clone();
        let made = || {
            std::fs::create_dir_all(dest.join("copied")).unwrap();
            Snapshot { root: dest.to_path_buf(), project_rel: String::new(), files: 2, bytes: 10, deleted: 0, notes: vec![], errors: vec![] }
        };
        match mode {
            Snap::Never => panic!("the snapshot must not be taken"),
            Snap::Ready => snapshot::Outcome::Ready(made()),
            Snap::Partial => {
                let mut s = made();
                s.errors.push("src/a.rs: PermissionDenied".into());
                snapshot::Outcome::Partial(s)
            }
            Snap::ReadyIn(rel) => {
                std::fs::create_dir_all(dest.join(&rel)).unwrap();
                snapshot::Outcome::Ready(Snapshot { project_rel: rel, ..made() })
            }
            // A copy that failed half way leaves what it had copied, as the real one can.
            Snap::Unstable => {
                std::fs::create_dir_all(dest.join("half")).unwrap();
                snapshot::Outcome::Unstable
            }
            Snap::Unavailable(why) => {
                std::fs::create_dir_all(dest.join("half")).unwrap();
                snapshot::Outcome::Unavailable(why)
            }
        }
    }

    fn fake_exec(&self, command: &str, ctx: &exec::Context, stop: &AtomicBool) -> exec::Run {
        self.exec_calls.lock().unwrap().push((command.to_string(), ctx.clone()));
        self.scratch_seen.lock().unwrap().push(ctx.scratch.is_dir());
        let mode = self.exec.lock().unwrap().clone();
        match mode {
            Exec::Never => panic!("the check must not be executed"),
            Exec::Panics => panic!("the executor blew up"),
            Exec::Returns(run) => run,
            Exec::SetsStop(run) => {
                stop.store(true, Ordering::SeqCst);
                run
            }
        }
    }

    fn run_with_stop(&self, job: &Job, stop: &AtomicBool) -> Done {
        let events = |session: &str| if session == SESSION { self.events.clone() } else { Vec::new() };
        let snapshot = |_git: &dyn GitReader, project: &Path, dest: &Path, _stop: &AtomicBool| {
            self.snapshot_projects.lock().unwrap().push(project.to_path_buf());
            self.fake_snapshot(dest)
        };
        let execute = |command: &str, ctx: &exec::Context, stop: &AtomicBool| self.fake_exec(command, ctx, stop);
        let env = Env {
            git: &self.git,
            events: &events,
            before: self.before.clone(),
            previous: self.previous.clone(),
            dirs: &self.dirs,
            host_env: &self.host_env,
            timeout: self.timeout,
            snapshot: &snapshot,
            execute: &execute,
            now_ms: NOW,
        };
        run_job(job, &env, stop)
    }

    fn run(&self, job: &Job) -> Done { self.run_with_stop(job, &AtomicBool::new(false)) }

    fn executed(&self) -> usize { self.exec_calls.lock().unwrap().len() }
    fn snapshots_taken(&self) -> usize { self.snapshot_dests.lock().unwrap().len() }
    fn scratch_leftovers(&self) -> usize { std::fs::read_dir(&self.dirs.scratch).map(|d| d.count()).unwrap_or(0) }
    fn leftovers(&self) -> usize { std::fs::read_dir(&self.dirs.snapshots).map(|d| d.count()).unwrap_or(0) }
}

impl Drop for Rig {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.root); }
}

fn after_of(rig: &Rig) -> Baseline { baseline::capture(&rig.git, &rig.project, &AtomicBool::new(false)) }

/// Whatever the verdict, the receipt must be storable as it is.
fn assert_storable(r: &ReceiptInput) {
    assert!(!r.fingerprint.is_empty() && r.fingerprint.len() <= 128 && r.fingerprint.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')), "fingerprint {:?}", r.fingerprint);
    if let Some(head) = &r.head {
        assert!(matches!(head.len(), 40 | 64) && head.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')), "head {head:?}");
    }
    assert!(["passed", "failed", "not_run", "unavailable", "timeout"].contains(&r.verdict.as_str()), "verdict {:?}", r.verdict);
    assert!(r.command.chars().count() <= 120 && r.excerpt.chars().count() <= 300 && r.integrity.chars().count() <= 400);
    assert!(!r.excerpt.chars().any(char::is_control), "excerpt {:?}", r.excerpt);
    for id in [&r.session_id, &r.agent, &r.project, &r.source.kind, &r.source.reference] {
        assert!(!id.is_empty() && !id.contains('\n') && !id.contains('\r'), "id {id:?}");
    }
}

fn receipt(done: Done) -> ReceiptInput {
    match done {
        Done::Receipt(r) => {
            assert_storable(&r);
            r
        }
        Done::Skipped(why) => panic!("expected a receipt, got Skipped({why})"),
    }
}

fn assert_skipped(done: Done) {
    match done {
        Done::Skipped(_) => {}
        Done::Receipt(r) => panic!("expected Skipped, got a {} receipt: {:?}", r.verdict, r.excerpt),
    }
}

fn assert_unavailable(r: &ReceiptInput, cause: &str) {
    assert_eq!(r.verdict, "unavailable");
    assert_eq!(r.exit_code, None);
    assert_eq!(r.test_count, None);
    assert!(r.excerpt.contains(cause), "excerpt {:?} should mention {cause:?}", r.excerpt);
}

// ---- 1. no baseline ----------------------------------------------------------------------------------------------

#[test]
fn a_turn_with_no_baseline_is_unavailable_and_nothing_runs() {
    let mut rig = Rig::new("nobase");
    rig.before = None;
    rig.forbid_running();
    let r = receipt(rig.run(&rig.job(false)));
    assert_unavailable(&r, "línea base");
    assert_eq!((rig.executed(), rig.snapshots_taken()), (0, 0));
    assert_eq!(rig.leftovers(), 0);
}

#[test]
fn an_unavailable_baseline_is_unavailable_and_nothing_runs() {
    let mut rig = Rig::new("badbase");
    rig.before = Some(Baseline { unavailable: Some("la carpeta no es un repositorio git".into()), ..Baseline::default() });
    rig.forbid_running();
    let r = receipt(rig.run(&rig.job(false)));
    assert_unavailable(&r, "línea base");
    assert_eq!((rig.executed(), rig.snapshots_taken()), (0, 0));
}

#[test]
fn a_tree_that_cannot_be_read_after_the_turn_is_unavailable_with_git_s_reason() {
    let rig = Rig::new("nostatus");
    *rig.git.status.lock().unwrap() = Err("git no está disponible".into());
    rig.forbid_running();
    let r = receipt(rig.run(&rig.job(false)));
    assert_unavailable(&r, "git no está disponible");
    assert_eq!((rig.executed(), rig.snapshots_taken()), (0, 0));
}

// ---- 2. the branch moved -----------------------------------------------------------------------------------------

#[test]
fn a_moved_branch_whose_commits_cannot_be_listed_is_unavailable() {
    let rig = Rig::new("moved-err");
    rig.set_head(H2);
    rig.forbid_running(); // the default `between` is an error
    let r = receipt(rig.run(&rig.job(false)));
    assert_unavailable(&r, "qué cambió");
    assert_eq!((rig.executed(), rig.snapshots_taken()), (0, 0));
}

#[test]
fn a_moved_branch_whose_commit_list_was_cut_is_unavailable() {
    let rig = Rig::new("moved-cut");
    rig.set_head(H2);
    *rig.git.between.lock().unwrap() = Ok(GitOutput { bytes: nul(&["M", "src/x.rs"]), truncated: true });
    rig.forbid_running();
    let r = receipt(rig.run(&rig.job(false)));
    assert_unavailable(&r, "qué cambió");
    assert_eq!((rig.executed(), rig.snapshots_taken()), (0, 0));
}

#[test]
fn the_files_of_the_commits_of_a_moved_branch_count_as_changes() {
    let mut rig = Rig::new("moved-ok");
    rig.set_head(H2);
    rig.set_status(&[]);
    *rig.git.between.lock().unwrap() = Ok(output(nul(&["M", "src/x.rs"])));
    rig.events = vec![edit("src/x.rs")];
    let r = receipt(rig.run(&rig.job(false)));
    assert_eq!(r.verdict, "passed");
    assert_eq!(r.head.as_deref(), Some(H2));
    assert_eq!(r.integrity, "tests_touched=0;inputs=0;outside=0;partial=false;changed=1");
    assert_eq!(rig.executed(), 1);
}

#[test]
fn a_verification_input_committed_during_the_turn_stops_the_run() {
    let rig = Rig::new("moved-input");
    rig.set_head(H2);
    rig.set_status(&[]);
    *rig.git.between.lock().unwrap() = Ok(output(nul(&["M", "build.rs"])));
    rig.forbid_running();
    let r = receipt(rig.run(&rig.job(false)));
    assert_eq!(r.verdict, "not_run");
    assert!(r.excerpt.contains("entradas de verificación modificadas") && r.excerpt.contains("build.rs"), "{:?}", r.excerpt);
}

// ---- 3. unchanged since the last receipt -------------------------------------------------------------------------

fn previous_of(rig: &Rig, job: &Job) -> Previous {
    let after = after_of(rig);
    Previous { head: after.head.clone(), fingerprint: tree_fingerprint(&job.project, &after), command: job.command.chars().take(120).collect(), tests: None }
}

#[test]
fn a_tree_unchanged_since_the_last_receipt_is_skipped() {
    let mut rig = Rig::new("same");
    let job = rig.job(false);
    rig.previous = Some(previous_of(&rig, &job));
    rig.forbid_running();
    assert_skipped(rig.run(&job));
    assert_eq!((rig.executed(), rig.snapshots_taken()), (0, 0));
}

#[test]
fn force_runs_even_when_the_tree_is_unchanged() {
    let mut rig = Rig::new("same-force");
    let job = rig.job(true);
    rig.previous = Some(previous_of(&rig, &job));
    let r = receipt(rig.run(&job));
    assert_eq!(r.verdict, "passed");
    assert_eq!(rig.executed(), 1);
}

#[test]
fn a_different_fingerprint_since_the_last_receipt_runs() {
    let mut rig = Rig::new("other-fp");
    let job = rig.job(false);
    let mut previous = previous_of(&rig, &job);
    previous.fingerprint = "0".repeat(previous.fingerprint.len().max(32));
    rig.previous = Some(previous);
    let r = receipt(rig.run(&job));
    assert_eq!(r.verdict, "passed");
    assert_eq!(rig.executed(), 1);
}

#[test]
fn the_same_tree_checked_by_another_command_runs() {
    let mut rig = Rig::new("other-command");
    let job = rig.job(false);
    let mut previous = previous_of(&rig, &job);
    previous.command = "cargo clippy".into();
    rig.previous = Some(previous);
    let r = receipt(rig.run(&job));
    assert_eq!(r.verdict, "passed");
    assert_eq!(rig.executed(), 1, "a changed command is not 'unchanged'");
}

#[test]
fn the_same_tree_and_a_long_command_whose_stored_form_is_capped_is_skipped() {
    let mut rig = Rig::new("long-command");
    let mut job = rig.job(false);
    job.command = format!("cargo test {}", "x".repeat(200));
    let previous = previous_of(&rig, &job);
    assert_eq!(previous.command.chars().count(), 120, "the stored command is capped");
    rig.previous = Some(previous);
    rig.forbid_running();
    assert_skipped(rig.run(&job));
    assert_eq!((rig.executed(), rig.snapshots_taken()), (0, 0));
}

#[test]
fn a_different_head_since_the_last_receipt_runs() {
    let mut rig = Rig::new("other-head");
    let job = rig.job(false);
    let mut previous = previous_of(&rig, &job);
    previous.head = Some(H2.into());
    rig.previous = Some(previous);
    let r = receipt(rig.run(&job));
    assert_eq!(r.verdict, "passed");
    assert_eq!(rig.executed(), 1);
}

// ---- 4. the agent is not its own judge ---------------------------------------------------------------------------

fn assert_input_blocks(rig: &Rig, file: &str) {
    let r = receipt(rig.run(&rig.job(false)));
    assert_eq!(r.verdict, "not_run");
    assert_eq!(r.exit_code, None);
    assert!(r.excerpt.contains("entradas de verificación modificadas"), "{:?}", r.excerpt);
    assert!(r.excerpt.contains(file), "{:?} should name {file}", r.excerpt);
    assert_eq!((rig.executed(), rig.snapshots_taken()), (0, 0));
    assert_eq!(rig.leftovers(), 0);
}

#[test]
fn a_touched_build_script_is_not_run_without_force() {
    let rig = Rig::new("input-build");
    rig.set_status(&["? src/a.rs", "? build.rs"]);
    rig.forbid_running();
    assert_input_blocks(&rig, "build.rs");
}

#[test]
fn a_touched_cargo_config_is_not_run_without_force() {
    let rig = Rig::new("input-cargo");
    rig.set_status(&["? .cargo/config.toml"]);
    rig.forbid_running();
    assert_input_blocks(&rig, ".cargo/config.toml");
}

#[test]
fn an_input_the_session_wrote_is_found_even_when_the_tree_diff_is_empty() {
    let mut rig = Rig::new("input-events");
    rig.set_status(&[]);
    rig.events = vec![edit("build.rs")];
    rig.forbid_running();
    assert_input_blocks(&rig, "build.rs");
}

#[test]
fn force_runs_a_touched_input_and_the_receipt_still_counts_it() {
    let rig = Rig::new("input-force");
    rig.set_status(&["? src/a.rs", "? build.rs"]);
    let r = receipt(rig.run(&rig.job(true)));
    assert_eq!(r.verdict, "passed");
    assert!(r.integrity.contains("inputs=1"), "{:?}", r.integrity);
    assert_eq!(rig.executed(), 1);
}

// ---- 5. the happy path -------------------------------------------------------------------------------------------

#[test]
fn a_changed_tree_is_checked_on_a_snapshot_and_the_receipt_says_what_happened() {
    let rig = Rig::new("happy");
    let job = rig.job(false);
    let after = after_of(&rig);
    let r = receipt(rig.run(&job));

    let calls = rig.exec_calls.lock().unwrap();
    assert_eq!(calls.len(), 1, "the check runs exactly once");
    let (command, ctx) = &calls[0];
    assert_eq!(command, "cargo test");
    let dests = rig.snapshot_dests.lock().unwrap();
    assert_eq!(dests.len(), 1);
    let snapshot_root = &dests[0];
    assert!(snapshot_root.starts_with(&rig.dirs.snapshots) && snapshot_root != &rig.dirs.snapshots, "{snapshot_root:?}");
    assert!(ctx.cwd.starts_with(snapshot_root), "cwd {:?} must be inside the snapshot", ctx.cwd);
    assert!(!ctx.cwd.starts_with(&rig.project), "the check never runs in the project");
    assert!(ctx.forbidden.iter().any(|p| p == &rig.project), "{:?}", ctx.forbidden);
    assert!(ctx.forbidden.iter().any(|p| p == snapshot_root), "{:?}", ctx.forbidden);
    assert_eq!(ctx.target_dir.as_deref(), Some(rig.dirs.target.as_path()));
    assert!(ctx.scratch.starts_with(&rig.dirs.scratch), "{:?}", ctx.scratch);
    assert_eq!(ctx.host_env, rig.host_env);
    assert_eq!(ctx.timeout, rig.timeout);

    assert_eq!(r.verdict, "passed");
    assert_eq!(r.exit_code, Some(0));
    assert_eq!(r.duration_ms, 1234);
    assert_eq!(r.test_count, Some(2));
    assert_eq!(r.head.as_deref(), Some(H1));
    assert_eq!(r.fingerprint, tree_fingerprint(&job.project, &after));
    assert_eq!(r.command, "cargo test");
    assert_eq!(r.integrity, "tests_touched=1;inputs=0;outside=1;partial=false;changed=2");
    assert_eq!(r.source.kind, "verify_run");
    assert!(!r.source.reference.is_empty() && !r.source.reference.contains('\n'));
    assert_eq!((r.session_id.as_str(), r.agent.as_str()), (SESSION, "claude"));
    assert_eq!(r.project, job.project);
    assert!(!snapshot_root.exists(), "the snapshot is gone");
    assert_eq!(rig.leftovers(), 0);
}

#[test]
fn a_run_that_does_not_report_a_count_has_no_test_count() {
    let rig = Rig::new("nocount");
    rig.set_exec(Exec::Returns(exec::Run { summary: "everything looks fine".into(), ..run_with(exec::Outcome::Exited(0)) }));
    let r = receipt(rig.run(&rig.job(false)));
    assert_eq!(r.verdict, "passed");
    assert_eq!(r.test_count, None);
}

#[test]
fn the_receipt_names_the_agent_of_the_job_and_codex_evidence_is_partial() {
    let rig = Rig::new("codex");
    let mut job = rig.job(false);
    job.agent = Agent::Codex;
    let r = receipt(rig.run(&job));
    assert_eq!(r.agent, "codex");
    assert!(r.integrity.contains("partial=true"), "{:?}", r.integrity);
}

// ---- 6. outcomes -------------------------------------------------------------------------------------------------

#[test]
fn a_failing_run_gives_failed_with_its_exit_code_and_the_tail_of_the_output() {
    let rig = Rig::new("failed");
    let noisy = format!("HEAD-MARKER {}\n\t{} FINAL-LINE\u{7}", "x".repeat(600), "y".repeat(50));
    rig.set_exec(Exec::Returns(exec::Run { output: noisy, ..run_with(exec::Outcome::Exited(3)) }));
    let r = receipt(rig.run(&rig.job(false)));
    assert_eq!(r.verdict, "failed");
    assert_eq!(r.exit_code, Some(3));
    assert!(r.excerpt.chars().count() <= 300);
    assert!(r.excerpt.contains("FINAL-LINE") && !r.excerpt.contains("HEAD-MARKER"), "{:?}", r.excerpt);
    assert!(!r.excerpt.chars().any(char::is_control));
}

#[test]
fn a_run_that_timed_out_gives_timeout() {
    let rig = Rig::new("timeout");
    rig.set_exec(Exec::Returns(run_with(exec::Outcome::TimedOut)));
    let r = receipt(rig.run(&rig.job(false)));
    assert_eq!(r.verdict, "timeout");
    assert_eq!(r.exit_code, None);
    assert_eq!(rig.leftovers(), 0);
}

#[test]
fn a_run_that_was_stopped_leaves_no_receipt() {
    let rig = Rig::new("stopped");
    rig.set_exec(Exec::Returns(run_with(exec::Outcome::Stopped)));
    assert_skipped(rig.run(&rig.job(false)));
    assert_eq!(rig.executed(), 1);
    assert_eq!(rig.leftovers(), 0);
}

#[test]
fn a_run_that_was_refused_gives_not_run_with_the_reason() {
    let rig = Rig::new("refused");
    rig.set_exec(Exec::Returns(run_with(exec::Outcome::NotRun("el comando no está permitido".into()))));
    let r = receipt(rig.run(&rig.job(false)));
    assert_eq!(r.verdict, "not_run");
    assert_eq!(r.exit_code, None);
    assert!(r.excerpt.contains("el comando no está permitido"), "{:?}", r.excerpt);
}

#[test]
fn a_run_that_could_not_be_completed_gives_unavailable_with_the_reason() {
    let rig = Rig::new("run-failed");
    rig.set_exec(Exec::Returns(run_with(exec::Outcome::Failed("no se pudo iniciar el proceso".into()))));
    let r = receipt(rig.run(&rig.job(false)));
    assert_unavailable(&r, "no se pudo iniciar el proceso");
}

#[test]
fn an_excerpt_is_bounded_and_flattened_whatever_the_reason() {
    let rig = Rig::new("flatten");
    rig.set_exec(Exec::Returns(run_with(exec::Outcome::NotRun(format!("line1\nline2\t\r{}", "é".repeat(900))))));
    let r = receipt(rig.run(&rig.job(false)));
    assert_eq!(r.verdict, "not_run");
    assert!(r.excerpt.chars().count() <= 300);
    assert!(!r.excerpt.chars().any(char::is_control));
    assert!(r.excerpt.contains("line1") && r.excerpt.contains("line2"), "{:?}", r.excerpt);
}

// ---- 7. snapshot problems ----------------------------------------------------------------------------------------

#[test]
fn an_unstable_snapshot_is_unavailable_and_says_why() {
    let rig = Rig::new("unstable");
    rig.set_snapshot(Snap::Unstable);
    rig.set_exec(Exec::Never);
    let r = receipt(rig.run(&rig.job(false)));
    assert_unavailable(&r, "copi");
    assert_eq!(rig.executed(), 0);
    assert_eq!(rig.leftovers(), 0);
}

#[test]
fn an_unavailable_snapshot_is_unavailable_with_its_reason() {
    let rig = Rig::new("snap-unavailable");
    rig.set_snapshot(Snap::Unavailable("demasiado grande".into()));
    rig.set_exec(Exec::Never);
    let r = receipt(rig.run(&rig.job(false)));
    assert_unavailable(&r, "demasiado grande");
    assert_eq!(rig.executed(), 0);
}

#[test]
fn a_partial_snapshot_still_runs_but_a_pass_on_it_is_never_green() {
    let rig = Rig::new("partial");
    rig.set_snapshot(Snap::Partial);
    let r = receipt(rig.run(&rig.job(false)));
    assert_eq!(r.verdict, "unavailable", "a pass on a partial copy proves nothing");
    assert!(r.excerpt.contains("copia parcial"), "{:?}", r.excerpt);
    assert_eq!(r.exit_code, Some(0), "what the check returned is kept");
    assert_eq!(r.test_count, Some(2), "and so is the test count");
    assert_eq!(r.integrity, "tests_touched=1;inputs=0;outside=1;partial=true;changed=2");
    assert_eq!(rig.executed(), 1);
    assert_eq!(rig.leftovers(), 0, "a partial snapshot is discarded too");
}

#[test]
fn a_failure_on_a_partial_snapshot_stays_failed() {
    let rig = Rig::new("partial-failed");
    rig.set_snapshot(Snap::Partial);
    rig.set_exec(Exec::Returns(exec::Run { output: "boom".into(), ..run_with(exec::Outcome::Exited(2)) }));
    let r = receipt(rig.run(&rig.job(false)));
    assert_eq!(r.verdict, "failed", "a red result is never hidden");
    assert_eq!(r.exit_code, Some(2));
    assert!(r.excerpt.contains("boom"), "{:?}", r.excerpt);
    assert!(r.integrity.contains("partial=true"), "{:?}", r.integrity);
}

#[test]
fn a_timeout_on_a_partial_snapshot_stays_timeout() {
    let rig = Rig::new("partial-timeout");
    rig.set_snapshot(Snap::Partial);
    rig.set_exec(Exec::Returns(run_with(exec::Outcome::TimedOut)));
    let r = receipt(rig.run(&rig.job(false)));
    assert_eq!(r.verdict, "timeout");
    assert!(r.integrity.contains("partial=true"), "{:?}", r.integrity);
}

// ---- 8. cleanup --------------------------------------------------------------------------------------------------

#[test]
fn the_snapshot_is_discarded_whatever_the_run_did() {
    use exec::Outcome::*;
    let runs = [
        Exec::Returns(run_with(Exited(0))),
        Exec::Returns(run_with(Exited(1))),
        Exec::Returns(run_with(TimedOut)),
        Exec::Returns(run_with(Stopped)),
        Exec::Returns(run_with(NotRun("no".into()))),
        Exec::Returns(run_with(Failed("no".into()))),
        Exec::SetsStop(run_with(Exited(0))),
        Exec::Panics,
    ];
    for (i, mode) in runs.into_iter().enumerate() {
        let rig = Rig::new(&format!("cleanup-{i}"));
        rig.set_exec(mode);
        let _ = rig.run(&rig.job(false));
        assert_eq!(rig.snapshots_taken(), 1, "case {i}");
        assert_eq!(rig.leftovers(), 0, "case {i}: the snapshot must be gone");
    }
}

#[test]
fn a_panicking_executor_gives_unavailable_and_no_panic_escapes() {
    let rig = Rig::new("panic");
    rig.set_exec(Exec::Panics);
    let r = receipt(rig.run(&rig.job(false)));
    assert_unavailable(&r, "el ejecutor falló");
    assert_eq!(rig.executed(), 1);
    assert_eq!(rig.leftovers(), 0);
}

// ---- 9. the session resumed --------------------------------------------------------------------------------------

#[test]
fn a_stop_requested_before_the_job_starts_skips_it_and_calls_nothing() {
    let rig = Rig::new("stop-early");
    rig.forbid_running();
    assert_skipped(rig.run_with_stop(&rig.job(false), &AtomicBool::new(true)));
    assert_eq!((rig.executed(), rig.snapshots_taken()), (0, 0));
    assert_eq!(rig.git.status_calls.load(Ordering::SeqCst), 0, "git is not even read");
}

#[test]
fn a_stop_requested_during_the_check_leaves_no_receipt_even_if_it_passed() {
    let rig = Rig::new("stop-during");
    rig.set_exec(Exec::SetsStop(passing()));
    let stop = AtomicBool::new(false);
    assert_skipped(rig.run_with_stop(&rig.job(false), &stop));
    assert!(stop.load(Ordering::SeqCst));
    assert_eq!(rig.executed(), 1);
    assert_eq!(rig.leftovers(), 0);
}

// ---- 10. the fingerprint -----------------------------------------------------------------------------------------

fn entry(path: &str, status: &str, size: u64, mtime: u64) -> Entry {
    Entry { path: path.into(), status: status.into(), size: Some(size), mtime_ms: Some(mtime) }
}

fn tree(entries: Vec<Entry>) -> Baseline { Baseline { entries, truncated: false, unavailable: None, head: Some(H1.into()) } }

fn two() -> Baseline { tree(vec![entry("a.rs", ".M", 10, 100), entry("b.rs", "?", 20, 200)]) }

#[test]
fn a_fingerprint_is_lowercase_hex_of_a_storable_length() {
    let f = tree_fingerprint("C:/p", &two());
    assert!((32..=128).contains(&f.len()), "{f:?}");
    assert!(f.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')), "{f:?}");
    assert!((32..=128).contains(&tree_fingerprint("C:/p", &tree(vec![])).len()), "an empty tree has one too");
}

#[test]
fn a_fingerprint_is_deterministic_and_ignores_the_order_of_the_entries() {
    let a = two();
    let mut b = two();
    b.entries.reverse();
    assert_eq!(tree_fingerprint("C:/p", &a), tree_fingerprint("C:/p", &a));
    assert_eq!(tree_fingerprint("C:/p", &a), tree_fingerprint("C:/p", &b));
}

#[test]
fn a_fingerprint_changes_with_the_project_the_head_and_every_field_of_every_entry() {
    let base = tree_fingerprint("C:/p", &two());
    let mut seen = vec![base.clone()];
    let mut differs = |label: &str, f: String| {
        assert!(!seen.contains(&f), "{label} must change the fingerprint");
        seen.push(f);
    };
    differs("project", tree_fingerprint("C:/q", &two()));
    differs("head", tree_fingerprint("C:/p", &Baseline { head: Some(H2.into()), ..two() }));
    differs("no head", tree_fingerprint("C:/p", &Baseline { head: None, ..two() }));
    differs("path", tree_fingerprint("C:/p", &tree(vec![entry("c.rs", ".M", 10, 100), entry("b.rs", "?", 20, 200)])));
    differs("status", tree_fingerprint("C:/p", &tree(vec![entry("a.rs", "M.", 10, 100), entry("b.rs", "?", 20, 200)])));
    differs("size", tree_fingerprint("C:/p", &tree(vec![entry("a.rs", ".M", 11, 100), entry("b.rs", "?", 20, 200)])));
    differs("mtime", tree_fingerprint("C:/p", &tree(vec![entry("a.rs", ".M", 10, 101), entry("b.rs", "?", 20, 200)])));
    differs("an entry less", tree_fingerprint("C:/p", &tree(vec![entry("a.rs", ".M", 10, 100)])));
    differs("a missing file", tree_fingerprint("C:/p", &tree(vec![Entry { size: None, mtime_ms: None, ..entry("a.rs", ".M", 10, 100) }, entry("b.rs", "?", 20, 200)])));
}

// ---- 11. the startup sweep ---------------------------------------------------------------------------------------

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("agent-radar-sweep-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_sweep_removes_the_folders_left_behind_and_keeps_files_the_root_and_its_neighbours() {
    let parent = temp("sweep");
    let root = parent.join("snapshots");
    std::fs::create_dir_all(root.join("one").join("deep").join("er")).unwrap();
    std::fs::write(root.join("one").join("deep").join("file.txt"), "x").unwrap();
    std::fs::create_dir_all(root.join("two")).unwrap();
    std::fs::write(root.join("stray.txt"), "keep me").unwrap();
    let neighbour = parent.join("neighbour");
    std::fs::create_dir_all(&neighbour).unwrap();
    std::fs::write(neighbour.join("keep.txt"), "keep me").unwrap();

    assert_eq!(sweep_snapshots(&root), 2);

    assert!(!root.join("one").exists() && !root.join("two").exists());
    assert!(root.is_dir(), "the root itself stays");
    assert_eq!(std::fs::read_to_string(root.join("stray.txt")).unwrap(), "keep me");
    assert_eq!(std::fs::read_to_string(neighbour.join("keep.txt")).unwrap(), "keep me");
    assert_eq!(sweep_snapshots(&root), 0, "a second sweep finds nothing");
    let _ = std::fs::remove_dir_all(&parent);
}

#[test]
fn sweeping_a_missing_root_removes_nothing_and_creates_nothing() {
    let parent = temp("sweep-missing");
    let root = parent.join("never-made");
    assert_eq!(sweep_snapshots(&root), 0);
    assert!(!root.exists());
    let _ = std::fs::remove_dir_all(&parent);
}

// ---- Gaps found by mutation ------------------------------------------------------------------------------

#[test]
fn a_copy_that_failed_half_way_leaves_nothing_behind() {
    for snap in [Snap::Unstable, Snap::Unavailable("sin espacio".into())] {
        let rig = Rig::new("half");
        rig.set_snapshot(snap);
        rig.set_exec(Exec::Never);
        assert_eq!(receipt(rig.run(&rig.job(false))).verdict, "unavailable");
        assert_eq!(rig.snapshots_taken(), 1);
        assert_eq!(rig.leftovers(), 0, "what the failed copy had copied is removed");
    }
}

#[test]
fn the_copy_is_made_of_the_project_folder_of_the_job() {
    let rig = Rig::new("copyof");
    receipt(rig.run(&rig.job(false)));
    assert_eq!(*rig.snapshot_projects.lock().unwrap(), vec![rig.project.clone()]);
}

#[test]
fn the_scratch_folder_exists_while_the_check_runs_and_is_gone_afterwards() {
    let rig = Rig::new("scratch");
    receipt(rig.run(&rig.job(false)));
    assert_eq!(*rig.scratch_seen.lock().unwrap(), vec![true]);
    assert_eq!(rig.scratch_leftovers(), 0);
    assert_eq!(rig.leftovers(), 0);
}

#[test]
fn the_check_runs_in_the_project_folder_inside_the_copy() {
    let rig = Rig::new("rel");
    rig.set_snapshot(Snap::ReadyIn("packages/app".into()));
    receipt(rig.run(&rig.job(false)));
    let calls = rig.exec_calls.lock().unwrap();
    let ctx = &calls[0].1;
    let dest = rig.snapshot_dests.lock().unwrap()[0].clone();
    assert_eq!(ctx.cwd, dest.join("packages/app"));
}

#[test]
fn the_receipt_and_the_run_carry_the_command_of_the_job_and_a_long_one_is_cut_in_the_receipt_only() {
    let rig = Rig::new("command");
    let mut job = rig.job(false);
    job.command = "node --test".into();
    assert_eq!(receipt(rig.run(&job)).command, "node --test");
    assert_eq!(rig.exec_calls.lock().unwrap()[0].0, "node --test");
    let long = format!("cargo test {}", "a".repeat(200));
    job.command = long.clone();
    let r = receipt(rig.run(&job));
    assert_eq!(r.command.chars().count(), 120);
    assert_eq!(rig.exec_calls.lock().unwrap()[1].0, long, "the run gets the whole command");
}

#[test]
fn a_passing_run_shows_its_last_summary_line() {
    let rig = Rig::new("last");
    let r = receipt(rig.run(&rig.job(false)));
    assert!(r.excerpt.starts_with("test result: ok. 2 passed"), "{:?}", r.excerpt);
}

#[test]
fn a_timeout_shows_the_tail_of_what_it_printed_and_the_tail_is_exactly_three_hundred_characters() {
    let rig = Rig::new("tail");
    rig.set_exec(Exec::Returns(exec::Run { output: format!("{}END", "a".repeat(400)), ..run_with(exec::Outcome::TimedOut) }));
    let r = receipt(rig.run(&rig.job(false)));
    assert_eq!(r.verdict, "timeout");
    assert!(r.excerpt.ends_with("END") && r.excerpt.chars().count() == 300, "{:?}", r.excerpt);
    rig.set_exec(Exec::Returns(exec::Run { output: format!("A{}", "B".repeat(300)), ..run_with(exec::Outcome::Exited(1)) }));
    assert_eq!(receipt(rig.run(&rig.job(false))).excerpt, "B".repeat(300), "the last 300, not the last 299");
}

#[test]
fn a_summary_that_was_cut_gives_no_count() {
    let rig = Rig::new("cutsummary");
    rig.set_exec(Exec::Returns(exec::Run { summary_truncated: true, ..passing() }));
    assert_eq!(receipt(rig.run(&rig.job(false))).test_count, None);
}

#[test]
fn a_head_that_is_not_a_commit_id_never_reaches_the_receipt() {
    let mut rig = Rig::new("badhead");
    rig.before = Some(Baseline { head: Some("not-a-commit".into()), ..start_of_turn() });
    *rig.git.head.lock().unwrap() = Ok(Some("not-a-commit".into()));
    assert_eq!(receipt(rig.run(&rig.job(false))).head, None);
}

#[test]
fn a_reason_from_git_is_bounded_and_flattened_in_the_receipt() {
    let rig = Rig::new("longreason");
    *rig.git.status.lock().unwrap() = Err(format!("primera\nsegunda\t{}", "x".repeat(500)));
    let r = receipt(rig.run(&rig.job(false)));
    assert_eq!(r.verdict, "unavailable");
    assert!(r.excerpt.chars().count() <= 300 && !r.excerpt.chars().any(|c| c.is_control()), "{:?}", r.excerpt);
}

#[test]
fn the_two_halves_of_a_fingerprint_are_different_hashes() {
    let fp = tree_fingerprint("C:/x", &Baseline::default());
    assert_eq!(fp.len(), 32);
    assert_ne!(&fp[..16], &fp[16..]);
}

#[cfg(windows)]
#[test]
fn the_sweep_counts_only_the_folders_it_really_removed() {
    use std::os::windows::fs::OpenOptionsExt;
    let root = std::env::temp_dir().join(format!("agent-radar-sweep-count-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(root.join("free")).unwrap();
    std::fs::create_dir_all(root.join("locked")).unwrap();
    std::fs::write(root.join("locked").join("held.txt"), "x").unwrap();
    let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(root.join("locked").join("held.txt")).unwrap();
    assert_eq!(sweep_snapshots(&root), 1, "the folder in use stays and is not counted");
    assert!(root.join("locked").exists() && !root.join("free").exists());
    drop(held);
    assert_eq!(sweep_snapshots(&root), 1);
    let _ = std::fs::remove_dir_all(&root);
}

// ---- the previous test count ---------------------------------------------------------------------------------------

const PLAIN_INTEGRITY: &str = "tests_touched=1;inputs=0;outside=1;partial=false;changed=2";

/// A previous receipt of another tree (so the job runs) that counted `tests`.
fn previous_counting(tests: Option<u64>) -> Previous { Previous { head: Some(H2.into()), fingerprint: "0".repeat(32), command: "cargo test".into(), tests } }

fn counting(n: u64) -> exec::Run {
    exec::Run { summary: format!("running {n} tests\ntest result: ok. {n} passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n"), ..run_with(exec::Outcome::Exited(0)) }
}

#[test]
fn a_pass_after_a_receipt_that_counted_ten_tests_records_tests_before() {
    let mut rig = Rig::new("tests-before-pass");
    rig.previous = Some(previous_counting(Some(10)));
    rig.set_exec(Exec::Returns(counting(7)));
    let r = receipt(rig.run(&rig.job(false)));
    assert_eq!((r.verdict.as_str(), r.test_count), ("passed", Some(7)));
    assert_eq!(r.integrity, format!("{PLAIN_INTEGRITY};tests_before=10"));
}

#[test]
fn a_previous_without_a_count_adds_nothing_to_the_integrity() {
    let mut rig = Rig::new("tests-before-none");
    rig.previous = Some(previous_counting(None));
    let r = receipt(rig.run(&rig.job(false)));
    assert_eq!(r.verdict, "passed");
    assert_eq!(r.integrity, PLAIN_INTEGRITY);
}

#[test]
fn no_previous_at_all_adds_nothing_to_the_integrity() {
    let rig = Rig::new("tests-before-no-previous");
    let r = receipt(rig.run(&rig.job(false)));
    assert_eq!(r.verdict, "passed");
    assert_eq!(r.integrity, PLAIN_INTEGRITY);
}

#[test]
fn a_failed_run_after_a_counted_receipt_records_tests_before() {
    let mut rig = Rig::new("tests-before-failed");
    rig.previous = Some(previous_counting(Some(3)));
    rig.set_exec(Exec::Returns(run_with(exec::Outcome::Exited(1))));
    let r = receipt(rig.run(&rig.job(false)));
    assert_eq!(r.verdict, "failed");
    assert_eq!(r.integrity, format!("{PLAIN_INTEGRITY};tests_before=3"));
}

#[test]
fn a_timeout_after_a_counted_receipt_records_tests_before() {
    let mut rig = Rig::new("tests-before-timeout");
    rig.previous = Some(previous_counting(Some(3)));
    rig.set_exec(Exec::Returns(run_with(exec::Outcome::TimedOut)));
    let r = receipt(rig.run(&rig.job(false)));
    assert_eq!(r.verdict, "timeout");
    assert_eq!(r.integrity, format!("{PLAIN_INTEGRITY};tests_before=3"));
}

#[test]
fn a_not_run_receipt_never_records_tests_before() {
    let mut rig = Rig::new("tests-before-not-run");
    rig.previous = Some(previous_counting(Some(3)));
    rig.set_status(&["? src/a.rs", "? build.rs"]);
    rig.forbid_running();
    let r = receipt(rig.run(&rig.job(false)));
    assert_eq!(r.verdict, "not_run");
    assert!(!r.integrity.contains("tests_before"), "{:?}", r.integrity);
}

#[test]
fn an_unavailable_receipt_never_records_tests_before() {
    let mut rig = Rig::new("tests-before-unavailable");
    rig.previous = Some(previous_counting(Some(3)));
    rig.set_snapshot(Snap::Unstable);
    rig.set_exec(Exec::Never);
    let r = receipt(rig.run(&rig.job(false)));
    assert_eq!(r.verdict, "unavailable");
    assert!(!r.integrity.contains("tests_before"), "{:?}", r.integrity);
}

#[test]
fn an_executor_that_refused_or_failed_never_records_tests_before() {
    for (tag, outcome, verdict) in [
        ("refused", exec::Outcome::NotRun("el comando no está permitido".into()), "not_run"),
        ("broke", exec::Outcome::Failed("no arrancó".into()), "unavailable"),
    ] {
        let mut rig = Rig::new(&format!("tests-before-{tag}"));
        rig.previous = Some(previous_counting(Some(3)));
        rig.set_exec(Exec::Returns(run_with(outcome)));
        let r = receipt(rig.run(&rig.job(false)));
        assert_eq!(r.verdict, verdict);
        assert!(!r.integrity.contains("tests_before"), "{tag}: {}", r.integrity);
    }
}
