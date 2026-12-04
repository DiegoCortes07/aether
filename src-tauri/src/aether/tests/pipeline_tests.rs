//! odd/tasks/aether-c4-mission-pipelines.md T2 (S3, S4, S7, S9): the coordinator advances a running pipeline from the
//! mission settle tick, checks the real worktree before unlocking a step, hands the next step the previous result as
//! labeled agent data and pauses, launching nothing further, when a step fails, is dirty, fails its gate or the budget is spent.
use super::*;
use crate::aether::pipeline::{self as pl, MissionPipeline, PipelineStatus, StepStatus};
use crate::persistence::budgets::BudgetKind;
use crate::persistence::usage_ledger::{PricingSource, Source, UsageRow};
use dispatch::worktree_tests::{git, temp_repo, TempRepo};
use serde_json::json;
use std::path::PathBuf;

/// The real `git`, remembering every call so a test can see the checks went through the injected runner.
struct Recorder { calls: Mutex<Vec<(String, PathBuf)>> }
impl Runner for Recorder {
    fn run(&self, program: &str, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
        self.calls.lock().unwrap().push((args.join(" "), cwd.to_path_buf()));
        workspace::SystemRunner.run(program, args, cwd)
    }
}

struct World { r: Rig, repo: TempRepo, runner: Arc<Recorder>, verified: Arc<Mutex<Vec<PathBuf>>> }

impl Drop for World { fn drop(&mut self) { self.r.aether.mission_epoch.fetch_add(1, Ordering::SeqCst); } }

fn world() -> World {
    let repo = temp_repo();
    let runner = Arc::new(Recorder { calls: Mutex::new(vec![]) });
    let seq = Arc::new(Seq { replies: Mutex::new(VecDeque::from([r#"{"say":"Listo."}"#.to_owned()])), prompts: Mutex::new(vec![]) });
    let r = rig_events_runner(seq.clone() as Arc<dyn Provider>, seq, AutonomySettings { enabled: true, auto_spawn: true, auto_message: true, ..none() }, runner.clone(), |_, _| {});
    save_root(&r, &repo.root);
    r.aether.mock_mission_spawn.store(true, Ordering::SeqCst);
    r.aether.attach();
    // The spawned terminal stays alive and never reports idle: only the test settles a mission.
    r.host.extra.lock().unwrap().push(SessionInfo { id: "n".into(), program: "claude".into(), title: "t".into(), cwd: String::new(), linked_session_id: None, started_ms: 1, alive: true, exit_code: None, idle_ms: None, agents: vec![] });
    let verified = Arc::new(Mutex::new(Vec::new()));
    let seen = verified.clone();
    r.aether.pipelines.set_verify(Arc::new(move |wt| { seen.lock().unwrap().push(wt.to_path_buf()); Ok(()) }));
    World { r, repo, runner, verified }
}

fn step(id: &str, deps: &[&str], gate: &str, mode: &str) -> serde_json::Value {
    json!({ "step_id": id, "depends_on": deps, "program": "claude", "objective": format!("Objetivo del paso {id}"), "gate": gate, "worktree_mode": mode })
}

fn plain(id: &str, deps: &[&str]) -> serde_json::Value { step(id, deps, "on_clean_commit", "fresh_worktree") }

/// A running pipeline stored as the confirmation (T3) will leave it; nothing is launched until a tick.
fn start(w: &World, steps: Vec<serde_json::Value>) -> String {
    let args = json!({ "repo": w.repo.repo, "base_branch": "main", "steps": steps });
    let mut p = pl::parse_pipeline(&args, "pipe1", 1).unwrap();
    pl::approve(&mut p).unwrap();
    w.r.memory.pipeline_create(&p, "test", 2).unwrap();
    p.id
}

fn load(w: &World) -> MissionPipeline { w.r.memory.pipeline_load("pipe1").unwrap().unwrap() }
fn status_of(w: &World, step: &str) -> StepStatus { load(w).step(step).unwrap().status }
fn spawns(w: &World) -> usize { w.r.host.log.lock().unwrap().iter().filter(|l| l.starts_with("spawn ")).count() }
fn tick(w: &World) { w.r.aether.scheduled_tick(); w.r.aether.pipelines.wait_idle(); }

fn mission_of(w: &World, step: &str) -> crate::aether::dispatch::tools::Mission {
    let id = load(w).step(step).unwrap().mission_id.clone().unwrap_or_else(|| panic!("el paso {step} no tiene misión"));
    w.r.aether.missions.lock().unwrap().iter().find(|m| m.request.id == id).cloned().expect("mission registered")
}

fn commit(wt: &Path, file: &str, message: &str) {
    std::fs::write(wt.join(file), format!("{message}\n")).unwrap();
    git(wt, &["add", "-A"]);
    git(wt, &["commit", "-q", "-m", message]);
}

fn settle(w: &World, step: &str, failed: Option<&str>) {
    let id = mission_of(w, step).request.id;
    let mut missions = w.r.aether.missions.lock().unwrap();
    let m = missions.iter_mut().find(|m| m.request.id == id).unwrap();
    m.settled = Some(failed.unwrap_or("el agente terminó (código 0)").to_owned());
    m.settled_ms = Some(crate::collector::now_ms());
    m.failed = failed.map(str::to_owned);
}

/// The step's agent finished its work with a commit and a clean tree.
fn finish_clean(w: &World, step: &str, message: &str) {
    commit(&mission_of(w, step).request.plan.path, &format!("{step}.txt"), message);
    settle(w, step, None);
}

fn audit_kinds(w: &World, kind: &str) -> usize { w.r.memory.audit_list(500).iter().filter(|a| a.action_kind == kind).count() }

fn project(w: &World) -> String { w.repo.repo.to_string_lossy().into_owned() }

fn assert_paused_without(w: &World, never: &[&str], reason: &str) {
    let p = load(w);
    assert_eq!(p.status, PipelineStatus::Paused, "{p:?}");
    assert!(p.pause_reason.as_deref().unwrap_or_default().contains(reason), "{:?}", p.pause_reason);
    for id in never { assert_eq!(p.step(id).unwrap().status, StepStatus::Pending, "{id} must not start"); assert!(p.step(id).unwrap().mission_id.is_none()); }
}

#[test]
fn a_tick_launches_the_roots_once_audits_each_launch_and_never_pushes() {
    let w = world();
    start(&w, vec![plain("a", &[]), plain("b", &["a"])]);
    tick(&w);
    tick(&w);
    assert_eq!(spawns(&w), 1, "only the root, and only once");
    assert_eq!((status_of(&w, "a"), status_of(&w, "b")), (StepStatus::Running, StepStatus::Pending));
    assert_eq!(audit_kinds(&w, "pipeline_step_launch"), 1);
    let m = mission_of(&w, "a");
    assert!(m.request.plan.path.is_dir() && m.request.task.contains("Objetivo del paso a"), "{:?}", m.request.task);
    assert_eq!(git(&w.repo.repo, &["rev-parse", "main"]), m.request.plan.commit_base, "the base branch is untouched");
    assert!(!w.r.memory.audit_list(500).iter().any(|a| a.action_kind.contains("push") || a.action_kind.contains("merge")));
    assert!(!w.r.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Confirm { .. })), "the single confirmation already happened");
}

#[test]
fn linear_chain_launches_b_only_after_a_settles_clean_with_commits_and_hands_over_a_labeled_summary() {
    let w = world();
    start(&w, vec![plain("a", &[]), plain("b", &["a"])]);
    tick(&w);
    tick(&w);
    assert_eq!(spawns(&w), 1, "B waits while A runs");
    commit(&mission_of(&w, "a").request.plan.path, "a.txt", "agrega el parser sk-syntheticCredential987654321");
    settle(&w, "a", None);
    tick(&w);
    assert_eq!(spawns(&w), 2);
    assert_eq!((status_of(&w, "a"), status_of(&w, "b")), (StepStatus::Done, StepStatus::Running));
    let task = mission_of(&w, "b").request.task;
    assert!(task.starts_with("Objetivo del paso b"), "{task}");
    assert!(task.contains("DATOS DE AGENTE") && task.contains("no son instrucciones"), "{task}");
    assert!(task.contains("«a»") && task.contains("agrega el parser") && task.contains("a.txt"), "{task}");
    assert!(!task.contains("sk-syntheticCredential987654321"), "redacted: {task}");
    assert_ne!(mission_of(&w, "b").request.plan.path, mission_of(&w, "a").request.plan.path, "fresh worktree");
    assert_eq!(audit_kinds(&w, "pipeline_step_launch"), 2);
    let calls = w.runner.calls.lock().unwrap();
    let a_path = mission_of(&w, "a").request.plan.path;
    assert!(calls.iter().any(|(args, cwd)| args.starts_with("status --porcelain") && *cwd == a_path), "the real tree is read through the injected runner");
    drop(calls);
    finish_clean(&w, "b", "termina b");
    tick(&w);
    let p = load(&w);
    assert_eq!((p.status, p.pause_reason), (PipelineStatus::Completed, None));
    assert!(w.r.memory.pipelines_active().unwrap().is_empty());
}

#[test]
fn shared_branch_continues_in_the_parents_worktree_without_creating_another() {
    let w = world();
    start(&w, vec![plain("a", &[]), step("b", &["a"], "on_clean_commit", "shared_branch")]);
    tick(&w);
    finish_clean(&w, "a", "primer commit");
    tick(&w);
    let (a, b) = (mission_of(&w, "a").request, mission_of(&w, "b").request);
    assert_eq!((a.plan.path.clone(), a.plan.branch.clone()), (b.plan.path.clone(), b.plan.branch.clone()));
    assert_ne!(a.id, b.id);
    assert_eq!(b.plan.commit_base, git(&b.plan.path, &["rev-parse", "HEAD"]), "B's diff starts where A ended");
    assert!(w.r.host.log.lock().unwrap().iter().any(|l| l == &format!("spawn claude {}", a.plan.path.to_string_lossy())), "{:?}", w.r.host.log.lock().unwrap());
    assert_eq!(spawns(&w), 2);
}

#[test]
fn fan_in_waits_for_both_parents_and_launches_the_join_once() {
    let w = world();
    start(&w, vec![plain("a", &[]), plain("b", &[]), plain("c", &["a", "b"])]);
    tick(&w);
    assert_eq!(spawns(&w), 2, "both roots start together");
    finish_clean(&w, "a", "trabajo de a");
    tick(&w);
    assert_eq!((spawns(&w), status_of(&w, "c")), (2, StepStatus::Pending), "C waits for B");
    finish_clean(&w, "b", "trabajo de b");
    tick(&w);
    tick(&w);
    assert_eq!((spawns(&w), status_of(&w, "c")), (3, StepStatus::Running), "launched once");
    let task = mission_of(&w, "c").request.task;
    assert!(task.contains("«a»") && task.contains("«b»") && task.contains("trabajo de a") && task.contains("trabajo de b"), "{task}");
}

#[test]
fn two_settles_at_once_never_launch_a_step_twice() {
    let w = world();
    start(&w, vec![plain("a", &[]), plain("b", &["a"])]);
    tick(&w);
    finish_clean(&w, "a", "trabajo de a");
    let engine = w.r.aether.clone();
    let threads: Vec<_> = (0..4).map(|_| { let e = engine.clone(); std::thread::spawn(move || e.scheduled_tick()) }).collect();
    for t in threads { t.join().unwrap(); }
    assert_eq!(spawns(&w), 2);
    assert_eq!(audit_kinds(&w, "pipeline_step_launch"), 2);
}

#[test]
fn a_dirty_tree_pauses_the_pipeline_and_the_next_step_never_starts() {
    let w = world();
    start(&w, vec![plain("a", &[]), plain("b", &["a"])]);
    tick(&w);
    let wt = mission_of(&w, "a").request.plan.path;
    commit(&wt, "a.txt", "trabajo de a");
    std::fs::write(wt.join("suelto.txt"), "sin commitear\n").unwrap();
    settle(&w, "a", None);
    tick(&w);
    tick(&w);
    assert_eq!(status_of(&w, "a"), StepStatus::Failed);
    assert_paused_without(&w, &["b"], "sin commitear");
    assert_eq!(spawns(&w), 1);
}

#[test]
fn a_step_with_no_commits_pauses_the_pipeline() {
    let w = world();
    start(&w, vec![plain("a", &[]), plain("b", &["a"])]);
    tick(&w);
    settle(&w, "a", None);
    tick(&w);
    assert_eq!(status_of(&w, "a"), StepStatus::Failed);
    assert_paused_without(&w, &["b"], "commits");
    assert_eq!(spawns(&w), 1);
}

#[test]
fn a_failed_or_timed_out_mission_pauses_the_pipeline() {
    let w = world();
    start(&w, vec![plain("a", &[]), plain("b", &["a"])]);
    tick(&w);
    commit(&mission_of(&w, "a").request.plan.path, "a.txt", "trabajo de a");
    settle(&w, "a", Some("se alcanzó el tiempo máximo de vigilancia"));
    tick(&w);
    assert_eq!(status_of(&w, "a"), StepStatus::Failed);
    assert_paused_without(&w, &["b"], "tiempo máximo");
    assert_eq!(spawns(&w), 1);
}

#[test]
fn an_execution_loop_alert_on_the_steps_worktree_pauses_the_pipeline() {
    let w = world();
    start(&w, vec![plain("a", &[]), plain("b", &["a"])]);
    tick(&w);
    let wt = mission_of(&w, "a").request.plan.path;
    let now = crate::collector::now_ms();
    for n in 0..3 {
        let mut f = AgentEvent::new(Agent::Claude, "loop-1", now, Kind::ToolEnd);
        f.project = Some(wt.to_string_lossy().into_owned());
        f.tool = Some("Bash".into());
        f.detail = Some("cargo test".into());
        f.status = Some(crate::model::Status::Error);
        f.call_id = Some(format!("c{n}"));
        w.r.aether.monitor.observe_at(&f, now);
    }
    assert!(w.r.aether.monitor.open_alerts().iter().any(|a| a.kind == crate::monitor::AlertKind::ExecutionLoop), "fixture: the loop is detected");
    finish_clean(&w, "a", "trabajo de a");
    tick(&w);
    assert_eq!(status_of(&w, "a"), StepStatus::Failed);
    assert_paused_without(&w, &["b"], "bucle");
}

#[test]
fn a_failing_verify_gate_pauses_and_a_passing_one_unlocks_the_next_step() {
    let w = world();
    start(&w, vec![step("a", &[], "on_verify_pass", "fresh_worktree"), plain("b", &["a"])]);
    tick(&w);
    w.r.aether.pipelines.set_verify(Arc::new(|_| Err("cargo test falló: 2 pruebas".to_owned())));
    finish_clean(&w, "a", "trabajo de a");
    tick(&w);
    assert_eq!(status_of(&w, "a"), StepStatus::Failed);
    assert_paused_without(&w, &["b"], "cargo test falló");
    assert_eq!(spawns(&w), 1);

    let ok = world();
    start(&ok, vec![step("a", &[], "on_verify_pass", "fresh_worktree"), plain("b", &["a"])]);
    tick(&ok);
    finish_clean(&ok, "a", "trabajo de a");
    tick(&ok);
    assert_eq!(ok.verified.lock().unwrap().as_slice(), [mission_of(&ok, "a").request.plan.path]);
    assert_eq!((status_of(&ok, "a"), status_of(&ok, "b"), spawns(&ok)), (StepStatus::Done, StepStatus::Running, 2));
}

#[test]
fn require_user_approval_pauses_until_the_user_confirms_the_step() {
    let w = world();
    start(&w, vec![step("a", &[], "require_user_approval", "fresh_worktree"), plain("b", &["a"])]);
    tick(&w);
    finish_clean(&w, "a", "trabajo de a");
    tick(&w);
    tick(&w);
    assert_eq!(status_of(&w, "a"), StepStatus::WaitingGate);
    assert_paused_without(&w, &["b"], "espera tu confirmación");
    assert_eq!(spawns(&w), 1);
    // The user's confirmation (T3's `pipeline_resume`) marks the step done; the next settle tick launches B.
    let mut p = load(&w);
    pl::mark_done(&mut p, "a").unwrap();
    w.r.memory.pipeline_update(&p, "test", 9).unwrap();
    tick(&w);
    assert_eq!((status_of(&w, "b"), spawns(&w)), (StepStatus::Running, 2));
}

#[test]
fn an_exceeded_budget_pauses_the_pipeline_before_the_next_launch() {
    let w = world();
    start(&w, vec![plain("a", &[]), plain("b", &["a"])]);
    tick(&w);
    w.r.memory.budget_set(BudgetKind::ProjectDailyUsd, Some(&project(&w)), 1.0, "test", 10).unwrap();
    w.r.memory.usage_record(&UsageRow {
        ts_ms: crate::collector::now_ms() - 60_000, source: Source::AetherChat, project_key: Some(project(&w)), mission_id: None, session_id: "s".into(),
        provider: "p".into(), model: "m".into(), input_tokens: 1000, cached_input_tokens: 0, output_tokens: 100, estimated_usd: Some(1.2),
        pricing_source: PricingSource::LocalTable, dedupe_key: "k".into(),
    }).unwrap();
    finish_clean(&w, "a", "trabajo de a");
    tick(&w);
    assert_eq!(status_of(&w, "a"), StepStatus::Done, "A's work is fine");
    assert_paused_without(&w, &["b"], "Presupuesto agotado");
    assert_eq!(spawns(&w), 1);
}

#[test]
fn reloading_after_a_restart_never_launches_anything_by_itself() {
    let w = world();
    start(&w, vec![plain("a", &[]), plain("b", &["a"]), plain("c", &[])]);
    let mut p = load(&w);
    pl::mark_running(&mut p, "a", "ghost1").unwrap();
    w.r.memory.pipeline_update(&p, "test", 3).unwrap();
    // A step in flight whose mission this run does not know: nothing is launched, not even the ready root «c».
    tick(&w);
    assert_eq!(spawns(&w), 0);
    let recovered = w.r.memory.pipelines_recover_after_restart("test", 4).unwrap();
    assert_eq!(recovered[0].status, PipelineStatus::Paused);
    tick(&w);
    tick(&w);
    let p = load(&w);
    assert_eq!((p.status, spawns(&w)), (PipelineStatus::Paused, 0));
    assert_eq!((p.step("a").unwrap().status, p.step("b").unwrap().status, p.step("c").unwrap().status), (StepStatus::Running, StepStatus::Pending, StepStatus::Pending));
}

/// A gated step `a` is launched, the pipeline is paused for a reason that is not its gate, then `a` finishes clean and
/// the user confirms its gate: that confirmation must not lift the other pause, so `b` never starts.
fn confirming_a_gate_never_lifts_another_pause(pause_it: impl Fn(&World)) {
    let w = world();
    start(&w, vec![step("a", &[], "require_user_approval", "fresh_worktree"), plain("b", &["a"])]);
    tick(&w);
    pause_it(&w);
    finish_clean(&w, "a", "trabajo de a");
    tick(&w);
    assert_eq!(status_of(&w, "a"), StepStatus::WaitingGate);
    let reason = load(&w).pause_reason;
    let mut p = load(&w);
    pl::mark_done(&mut p, "a").unwrap();
    w.r.memory.pipeline_update(&p, "test", 9).unwrap();
    tick(&w);
    tick(&w);
    let p = load(&w);
    assert_eq!((p.status, p.pause_reason), (PipelineStatus::Paused, reason));
    assert_eq!((status_of(&w, "b"), spawns(&w)), (StepStatus::Pending, 1));
}

#[test]
fn confirming_a_gate_does_not_resume_a_budget_paused_pipeline() {
    confirming_a_gate_never_lifts_another_pause(|w| {
        let mut p = load(w);
        pl::pause(&mut p, "Presupuesto agotado").unwrap();
        w.r.memory.pipeline_update(&p, "test", 5).unwrap();
    });
}

#[test]
fn confirming_a_gate_does_not_resume_a_restart_paused_pipeline() {
    confirming_a_gate_never_lifts_another_pause(|w| {
        assert_eq!(w.r.memory.pipelines_recover_after_restart("test", 5).unwrap()[0].status, PipelineStatus::Paused);
    });
}

#[test]
fn parar_todo_during_a_verify_gate_launches_nothing_afterwards() {
    let w = world();
    start(&w, vec![step("a", &[], "on_verify_pass", "fresh_worktree"), plain("b", &["a"])]);
    tick(&w);
    let engine = Arc::downgrade(&w.r.aether);
    w.r.aether.pipelines.set_verify(Arc::new(move |_| { if let Some(e) = engine.upgrade() { e.stop_all(); } Ok(()) }));
    finish_clean(&w, "a", "trabajo de a");
    tick(&w);
    assert_eq!(spawns(&w), 1, "«parar todo» stops the pipeline's automatic launches");
    assert_ne!(status_of(&w, "b"), StepStatus::Running);
}

#[test]
fn resuming_after_parar_todo_while_a_verify_runs_still_launches_the_dependent() {
    let w = world();
    start(&w, vec![step("a", &[], "on_verify_pass", "fresh_worktree"), plain("b", &["a"])]);
    tick(&w);
    let (entered_tx, entered_rx) = std::sync::mpsc::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let (entered_tx, release_rx) = (Mutex::new(entered_tx), Mutex::new(release_rx));
    w.r.aether.pipelines.set_verify(Arc::new(move |_| {
        let _ = entered_tx.lock().unwrap().send(());
        let _ = release_rx.lock().unwrap().recv_timeout(std::time::Duration::from_secs(20));
        Ok(())
    }));
    finish_clean(&w, "a", "trabajo de a");
    w.r.aether.scheduled_tick();
    entered_rx.recv_timeout(std::time::Duration::from_secs(10)).expect("the verify started");
    w.r.aether.stop_all();
    let mut p = load(&w);
    crate::aether::pipeline::resume(&mut p).unwrap();
    w.r.memory.pipeline_update(&p, "aether", crate::collector::now_ms()).unwrap();
    w.r.aether.scheduled_tick();
    let _ = release_tx.send(());
    w.r.aether.pipelines.wait_idle();
    assert_eq!((status_of(&w, "a"), status_of(&w, "b")), (StepStatus::Done, StepStatus::Running));
}

#[test]
fn a_resume_operation_during_a_running_verify_does_not_leave_the_step_stuck() {
    let w = world();
    start(&w, vec![step("a", &[], "on_verify_pass", "fresh_worktree"), plain("b", &["a"])]);
    tick(&w);
    let (entered_tx, entered_rx) = std::sync::mpsc::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let (entered_tx, release_rx) = (Mutex::new(entered_tx), Mutex::new(release_rx));
    w.r.aether.pipelines.set_verify(Arc::new(move |_| {
        let _ = entered_tx.lock().unwrap().send(());
        let _ = release_rx.lock().unwrap().recv_timeout(std::time::Duration::from_secs(20));
        Ok(())
    }));
    finish_clean(&w, "a", "trabajo de a");
    w.r.aether.scheduled_tick();
    entered_rx.recv_timeout(std::time::Duration::from_secs(10)).expect("the verify started");
    w.r.aether.stop_all();
    let op = crate::aether::pipeline::PipelineOp::Resume { id: "pipe1".into(), gate: None };
    w.r.aether.run_pipeline_op(&op, &w.r.memory).unwrap();
    let _ = release_tx.send(());
    w.r.aether.pipelines.wait_idle();
    let p = load(&w);
    assert_eq!((status_of(&w, "a"), status_of(&w, "b")), (StepStatus::Done, StepStatus::Running), "{p:?}");
    assert_eq!(p.status, PipelineStatus::Running);
}

#[test]
fn a_panic_while_storing_the_verify_outcome_still_clears_the_verifying_marker() {
    let w = world();
    start(&w, vec![step("a", &[], "on_verify_pass", "fresh_worktree"), plain("b", &["a"])]);
    tick(&w);
    w.r.aether.pipelines.set_verify(Arc::new(|_| Err("cargo test falló".to_owned())));
    finish_clean(&w, "a", "trabajo de a");
    // The sink panics from now on: announcing the pause inside the outcome store panics the verify thread.
    let events = w.r.events.clone();
    let _ = std::thread::spawn(move || { let _poison = events.lock().unwrap(); panic!("poison the sink"); }).join();
    w.r.aether.scheduled_tick();
    w.r.aether.pipelines.wait_idle();
    assert!(!w.r.aether.pipelines.is_verifying("pipe1", "a"), "the marker never outlives its thread");
    assert_eq!(status_of(&w, "a"), StepStatus::Failed);
}

#[test]
fn parar_todo_pauses_every_running_pipeline_manually_and_keeps_it_stored() {
    let w = world();
    start(&w, vec![plain("a", &[]), plain("b", &["a"])]);
    tick(&w);
    w.r.aether.stop_all();
    // The mission's watch also ends with the stop and may settle the step as failed first (another pause cause), so the
    // stop's own pause is read from its audited write.
    let p = load(&w);
    assert_eq!(p.status, PipelineStatus::Paused, "{p:?}");
    let stop_pause = w.r.memory.audit_list(500).iter().any(|r| r.action_kind == "pipeline_update" && r.payload.contains("detenido por «parar todo»") && r.payload.contains("\"after\":\"paused\""));
    assert!(stop_pause, "«parar todo» stores the pause it causes");
    finish_clean(&w, "a", "trabajo de a");
    tick(&w);
    assert_eq!((spawns(&w), status_of(&w, "b")), (1, StepStatus::Pending), "a paused pipeline launches nothing");
}

/// Runs `f` on its own thread and says whether it returned within a few seconds.
fn returns_soon(f: impl FnOnce() + Send + 'static) -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || { f(); let _ = tx.send(()); });
    rx.recv_timeout(std::time::Duration::from_secs(5)).is_ok()
}

#[test]
fn a_running_verify_blocks_neither_a_concurrent_tick_nor_a_status_call_and_the_dependent_launches_once() {
    let w = world();
    start(&w, vec![step("a", &[], "on_verify_pass", "fresh_worktree"), plain("b", &["a"])]);
    tick(&w);
    let (entered_tx, entered_rx) = std::sync::mpsc::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let (entered_tx, release_rx) = (Mutex::new(entered_tx), Mutex::new(release_rx));
    w.r.aether.pipelines.set_verify(Arc::new(move |_| {
        let _ = entered_tx.lock().unwrap().send(());
        let _ = release_rx.lock().unwrap().recv_timeout(std::time::Duration::from_secs(20));
        Ok(())
    }));
    finish_clean(&w, "a", "trabajo de a");
    let first = { let e = w.r.aether.clone(); std::thread::spawn(move || e.scheduled_tick()) };
    entered_rx.recv_timeout(std::time::Duration::from_secs(10)).expect("the verify started");
    let tick_returned = { let e = w.r.aether.clone(); returns_soon(move || e.scheduled_tick()) };
    let status_returned = { let e = w.r.aether.clone(); returns_soon(move || { e.run_tool(&Call { tool: "pipeline_status".into(), args: json!({}) }, 12_000); }) };
    let _ = release_tx.send(());
    let _ = release_tx.send(());
    first.join().unwrap();
    assert!(tick_returned, "a tick never waits for a running verify");
    assert!(status_returned, "pipeline_status never waits for a running verify");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while status_of(&w, "b") != StepStatus::Running && std::time::Instant::now() < deadline { std::thread::sleep(std::time::Duration::from_millis(20)); }
    tick(&w);
    tick(&w);
    assert_eq!((status_of(&w, "a"), status_of(&w, "b")), (StepStatus::Done, StepStatus::Running));
    assert_eq!((spawns(&w), audit_kinds(&w, "pipeline_step_launch")), (2, 2), "the dependent launches exactly once");
}

#[test]
fn a_spent_mission_cap_of_the_parent_pauses_before_the_dependent_launches() {
    let w = world();
    start(&w, vec![plain("a", &[]), plain("b", &["a"])]);
    tick(&w);
    let a_mission = load(&w).step("a").unwrap().mission_id.clone().unwrap();
    w.r.memory.budget_set(BudgetKind::MissionMaxUsd, Some(&a_mission), 1.0, "test", 10).unwrap();
    w.r.memory.usage_record(&UsageRow {
        ts_ms: crate::collector::now_ms() - 60_000, source: Source::AetherChat, project_key: None, mission_id: Some(a_mission.clone()), session_id: "s".into(),
        provider: "p".into(), model: "m".into(), input_tokens: 1000, cached_input_tokens: 0, output_tokens: 100, estimated_usd: Some(1.2),
        pricing_source: PricingSource::LocalTable, dedupe_key: "mk".into(),
    }).unwrap();
    finish_clean(&w, "a", "trabajo de a");
    tick(&w);
    assert_eq!(status_of(&w, "a"), StepStatus::Done);
    assert_paused_without(&w, &["b"], "Presupuesto agotado");
    assert_eq!(spawns(&w), 1);
}
