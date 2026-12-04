//! odd/tasks/aether-c4-mission-pipelines.md T3 (S4, S5, S6, S8): the tools `dispatch_pipeline`, `pipeline_status`,
//! `pipeline_resume` and `pipeline_cancel`. An invalid graph is refused before any card or audit row; a valid one always
//! asks one confirmation that shows the whole graph, whatever the autonomy switches say; the pause, the gate, the
//! cancel and a restart all keep the "nothing is launched without the user" promise.
use super::*;
use crate::aether::pipeline::{self as pl, MissionPipeline, PauseCause, PipelineStatus, StepStatus};
use dispatch::worktree_tests::{git, temp_repo, TempRepo};
use serde_json::json;

const NO_PUSH: &str = "el pipeline nunca hace push ni merge";

struct World { r: Rig, repo: TempRepo }

impl Drop for World { fn drop(&mut self) { self.r.aether.mission_epoch.fetch_add(1, Ordering::SeqCst); } }

fn everything_on() -> AutonomySettings {
    AutonomySettings { enabled: true, investigate: true, proactive: true, auto_message: true, auto_spawn: true, auto_kill: true, auto_create: true, edits: true, auto_verify: true }
}

fn world_with(settings: AutonomySettings) -> World {
    let repo = temp_repo();
    let seq = Arc::new(Seq { replies: Mutex::new(VecDeque::from([r#"{"say":"Listo."}"#.to_owned()])), prompts: Mutex::new(vec![]) });
    let r = rig_events_runner(seq.clone() as Arc<dyn Provider>, seq, settings, Arc::new(workspace::SystemRunner), |_, _| {});
    save_root(&r, &repo.root);
    r.aether.mock_mission_spawn.store(true, Ordering::SeqCst);
    r.host.extra.lock().unwrap().push(SessionInfo { id: "n".into(), program: "claude".into(), title: "t".into(), cwd: String::new(), linked_session_id: None, started_ms: 1, alive: true, exit_code: None, idle_ms: None, agents: vec![] });
    r.aether.pipelines.set_verify(Arc::new(|_| Ok(())));
    World { r, repo }
}

fn world() -> World { world_with(none()) }

fn step(id: &str, deps: &[&str], gate: &str) -> serde_json::Value {
    json!({ "step_id": id, "depends_on": deps, "program": "claude", "model": "opus", "objective": format!("Objetivo del paso {id}"), "gate": gate })
}
fn plain(id: &str, deps: &[&str]) -> serde_json::Value { step(id, deps, "on_clean_commit") }

fn args(w: &World, steps: Vec<serde_json::Value>) -> serde_json::Value { json!({ "repo": w.repo.repo, "base_branch": "main", "steps": steps }) }

fn tool(w: &World, name: &str, args: serde_json::Value) -> ToolOutcome { w.r.aether.run_tool(&Call { tool: name.into(), args }, 12_000) }

fn refused(outcome: ToolOutcome) -> String {
    match outcome {
        ToolOutcome::Result(text) => { assert!(text.starts_with("refused: "), "{text}"); text }
        ToolOutcome::Ask(q) => panic!("must not ask: {q}"),
    }
}
fn asked(outcome: ToolOutcome) -> String {
    match outcome { ToolOutcome::Ask(q) => q, ToolOutcome::Result(text) => panic!("must ask, got: {text}") }
}

fn confirms(w: &World) -> Vec<String> {
    w.r.events.lock().unwrap().iter().filter_map(|e| if let AetherEvent::Confirm { what, .. } = e { Some(what.clone()) } else { None }).collect()
}
fn audit_kinds(w: &World, kind: &str) -> usize { w.r.memory.audit_list(500).iter().filter(|a| a.action_kind == kind).count() }
fn spawns(w: &World) -> usize { w.r.host.log.lock().unwrap().iter().filter(|l| l.starts_with("spawn ")).count() }
fn only_pipeline(w: &World) -> MissionPipeline {
    let all = w.r.memory.pipelines_active().unwrap();
    assert_eq!(all.len(), 1, "{all:?}");
    all.into_iter().next().unwrap()
}
fn status_of(p: &MissionPipeline, step: &str) -> StepStatus { p.step(step).unwrap().status }
fn yes(w: &World) -> String { w.r.aether.say("sí").unwrap().reply }

/// Asks for a pipeline and answers yes: the root steps launch.
fn started(w: &World, steps: Vec<serde_json::Value>) -> MissionPipeline {
    asked(tool(w, "dispatch_pipeline", args(w, steps)));
    yes(w);
    only_pipeline(w)
}

fn mission_id(p: &MissionPipeline, step: &str) -> String { p.step(step).unwrap().mission_id.clone().unwrap_or_else(|| panic!("el paso {step} no tiene misión")) }

fn worktree_of(w: &World, p: &MissionPipeline, step: &str) -> std::path::PathBuf {
    let id = mission_id(p, step);
    let path = w.r.aether.missions.lock().unwrap().iter().find(|m| m.request.id == id).map(|m| m.request.plan.path.clone());
    path.expect("mission registered")
}

fn settle(w: &World, p: &MissionPipeline, step: &str) {
    let id = mission_id(p, step);
    let mut missions = w.r.aether.missions.lock().unwrap();
    let m = missions.iter_mut().find(|m| m.request.id == id).unwrap();
    m.settled = Some("el agente terminó (código 0)".to_owned());
    m.settled_ms = Some(crate::collector::now_ms());
}

fn finish_clean(w: &World, p: &MissionPipeline, step: &str) {
    let wt = worktree_of(w, p, step);
    std::fs::write(wt.join(format!("{step}.txt")), "trabajo\n").unwrap();
    git(&wt, &["add", "-A"]);
    git(&wt, &["commit", "-q", "-m", &format!("trabajo de {step}")]);
    settle(w, p, step);
}

// ---- S6: an invalid graph is refused before any card ---------------------------------------------------------

#[test]
fn an_invalid_graph_is_answered_with_the_validation_message_and_leaves_no_card_no_audit_no_pipeline() {
    let w = world();
    let audits = w.r.memory.audit_list(500).len();
    let seven: Vec<_> = (1..=7).map(|n| plain(&format!("s{n}"), &[])).collect();
    let mut stray = args(&w, vec![plain("a", &[])]);
    stray["extra"] = json!(true);
    let mut stray_step = plain("a", &[]);
    stray_step["yolo"] = json!(true);
    let cases = [
        ("cycle", args(&w, vec![plain("a", &["b"]), plain("b", &["a"])]), "ciclo"),
        ("more than six", args(&w, seven), "el máximo es 6"),
        ("orphan", args(&w, vec![plain("a", &[]), plain("b", &["ghost"])]), "«ghost»"),
        ("unknown key", stray, "«extra»"),
        ("unknown step key", args(&w, vec![stray_step]), "«yolo»"),
        ("no steps", args(&w, vec![]), "no tiene pasos"),
    ];
    for (name, bad, message) in cases {
        let text = refused(tool(&w, "dispatch_pipeline", bad));
        assert!(text.contains(message), "{name}: {text}");
    }
    assert!(confirms(&w).is_empty(), "no card");
    assert_eq!(w.r.memory.audit_list(500).len(), audits, "no audit row");
    assert!(w.r.memory.pipelines_active().unwrap().is_empty());
    assert!(w.r.aether.pending.lock().unwrap().is_none(), "nothing waits for a yes");
    assert_eq!(spawns(&w), 0);
}

#[test]
fn a_repo_outside_the_working_roots_is_refused_before_the_card() {
    let w = world();
    let mut bad = args(&w, vec![plain("a", &[])]);
    bad["repo"] = json!(std::env::temp_dir().join("fuera-de-las-raices").to_string_lossy());
    let text = refused(tool(&w, "dispatch_pipeline", bad));
    assert!(text.contains("raíces"), "{text}");
    assert!(confirms(&w).is_empty());
    assert_eq!(audit_kinds(&w, "aether_pipeline"), 0);
}

// ---- S4: one card with the whole graph, always ---------------------------------------------------------------

#[test]
fn a_valid_pipeline_asks_exactly_one_card_with_the_whole_graph_and_starts_nothing() {
    let w = world();
    let question = asked(tool(&w, "dispatch_pipeline", args(&w, vec![plain("a", &[]), step("b", &["a"], "require_user_approval")])));
    assert!(question.contains("Para esto necesito tu OK"), "{question}");
    let cards = confirms(&w);
    assert_eq!(cards.len(), 1, "{cards:?}");
    for needle in ["a ·", "b ·", "claude", "opus", "on_clean_commit", "require_user_approval", "tras a", "Objetivo del paso a", "Objetivo del paso b", NO_PUSH] {
        assert!(cards[0].contains(needle), "«{needle}» missing from the card:\n{}", cards[0]);
    }
    assert_eq!(spawns(&w), 0);
    assert!(w.r.memory.pipelines_active().unwrap().is_empty(), "nothing stored before the yes");
    assert_eq!(audit_kinds(&w, "aether_pipeline"), 0);
}

#[test]
fn with_every_autonomy_switch_on_it_still_asks_and_never_runs_alone() {
    let w = world_with(everything_on());
    asked(tool(&w, "dispatch_pipeline", args(&w, vec![plain("a", &[]), plain("b", &["a"])])));
    assert_eq!((confirms(&w).len(), spawns(&w), audit_kinds(&w, "aether_pipeline")), (1, 0, 0));
    assert!(w.r.memory.pipelines_active().unwrap().is_empty());
    // A voice yes is not enough either: nothing starts.
    let by_voice = w.r.aether.say_with("sí", true).unwrap().reply;
    assert_eq!(spawns(&w), 0, "{by_voice}");
}

#[test]
fn the_yes_audits_stores_the_pipeline_and_launches_only_the_root_step() {
    let w = world();
    let p = started(&w, vec![plain("a", &[]), plain("b", &["a"])]);
    assert_eq!(p.status, PipelineStatus::Running);
    assert_eq!((status_of(&p, "a"), status_of(&p, "b")), (StepStatus::Running, StepStatus::Pending));
    assert_eq!(spawns(&w), 1, "B waits for A");
    assert_eq!((audit_kinds(&w, "aether_pipeline"), audit_kinds(&w, "pipeline_create"), audit_kinds(&w, "pipeline_step_launch")), (1, 1, 1));
    assert!(!w.r.memory.audit_list(500).iter().any(|a| a.action_kind.contains("push") || a.action_kind.contains("merge")));
}

#[test]
fn a_no_answer_stores_and_launches_nothing() {
    let w = world();
    asked(tool(&w, "dispatch_pipeline", args(&w, vec![plain("a", &[])])));
    w.r.aether.say("no").unwrap();
    assert_eq!((spawns(&w), audit_kinds(&w, "aether_pipeline")), (0, 0));
    assert!(w.r.memory.pipelines_active().unwrap().is_empty());
}

// ---- S5: status, resume, cancel ------------------------------------------------------------------------------

#[test]
fn pipeline_status_is_read_only_bounded_json_and_lists_every_active_pipeline() {
    assert!(READ_ONLY_TOOLS.contains(&"pipeline_status"));
    for mutating in ["dispatch_pipeline", "pipeline_resume", "pipeline_cancel"] { assert!(!READ_ONLY_TOOLS.contains(&mutating), "{mutating}"); }
    let w = world();
    let p = started(&w, vec![plain("a", &[]), step("b", &["a"], "require_user_approval")]);
    let audits = w.r.memory.audit_list(500).len();
    let ToolOutcome::Result(text) = tool(&w, "pipeline_status", json!({})) else { panic!("read-only: never asks") };
    let all: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"));
    let first = &all["pipelines"][0];
    assert_eq!((first["id"].as_str(), first["status"].as_str()), (Some(p.id.as_str()), Some("running")));
    assert_eq!((first["steps"][0]["stepId"].as_str(), first["steps"][0]["status"].as_str()), (Some("a"), Some("running")));
    assert_eq!(first["steps"][0]["missionId"].as_str(), Some(mission_id(&p, "a").as_str()));
    assert_eq!((first["steps"][1]["status"].as_str(), first["steps"][1]["gate"].as_str()), (Some("pending"), Some("require_user_approval")));
    let ToolOutcome::Result(one) = tool(&w, "pipeline_status", json!({ "id": p.id })) else { panic!("read-only") };
    assert_eq!(serde_json::from_str::<serde_json::Value>(&one).unwrap()["pipelines"].as_array().unwrap().len(), 1);
    let missing = refused(tool(&w, "pipeline_status", json!({ "id": "nope" })));
    assert!(missing.contains("no existe"), "{missing}");
    assert!(text.len() <= 6000, "bounded: {}", text.len());
    assert_eq!(w.r.memory.audit_list(500).len(), audits, "reading writes nothing");
    assert_eq!(confirms(&w).len(), 1, "only the original card");
}

#[test]
fn resuming_after_a_require_user_approval_gate_marks_it_confirmed_and_launches_the_dependent() {
    let w = world();
    let p = started(&w, vec![step("a", &[], "require_user_approval"), plain("b", &["a"])]);
    finish_clean(&w, &p, "a");
    w.r.aether.scheduled_tick();
    let paused = only_pipeline(&w);
    assert_eq!((paused.status, paused.pause_cause.clone()), (PipelineStatus::Paused, Some(PauseCause::Gate("a".into()))));
    assert_eq!((status_of(&paused, "a"), status_of(&paused, "b"), spawns(&w)), (StepStatus::WaitingGate, StepStatus::Pending, 1));
    let before = confirms(&w).len();
    asked(tool(&w, "pipeline_resume", json!({ "id": p.id })));
    assert_eq!((confirms(&w).len(), spawns(&w)), (before + 1, 1), "asks first, launches nothing yet");
    yes(&w);
    let running = only_pipeline(&w);
    assert_eq!(running.status, PipelineStatus::Running);
    assert_eq!((status_of(&running, "a"), status_of(&running, "b"), spawns(&w)), (StepStatus::Done, StepStatus::Running, 2));
    assert_eq!(audit_kinds(&w, "aether_pipeline_resume"), 1);
}

#[test]
fn resume_refuses_while_a_step_is_failed_and_says_what_to_fix() {
    let w = world();
    let p = started(&w, vec![plain("a", &[]), plain("b", &["a"])]);
    std::fs::write(worktree_of(&w, &p, "a").join("suelto.txt"), "sin commitear\n").unwrap();
    settle(&w, &p, "a");
    w.r.aether.scheduled_tick();
    assert_eq!(only_pipeline(&w).pause_cause, Some(PauseCause::Failure));
    let before = (confirms(&w).len(), audit_kinds(&w, "aether_pipeline_resume"));
    let text = refused(tool(&w, "pipeline_resume", json!({ "id": p.id })));
    assert!(text.contains("«a»") && text.contains("falló") && text.contains("pipeline_cancel"), "{text}");
    assert_eq!((confirms(&w).len(), audit_kinds(&w, "aether_pipeline_resume")), before, "no card, no audit");
    assert_eq!(spawns(&w), 1);
}

#[test]
fn resume_of_a_pipeline_that_is_not_paused_or_does_not_exist_is_refused() {
    let w = world();
    let p = started(&w, vec![plain("a", &[])]);
    let text = refused(tool(&w, "pipeline_resume", json!({ "id": p.id })));
    assert!(text.contains("pausado"), "{text}");
    let missing = refused(tool(&w, "pipeline_resume", json!({ "id": "nope" })));
    assert!(missing.contains("no existe"), "{missing}");
}

#[test]
fn cancel_asks_then_skips_pending_steps_and_leaves_the_running_mission_alone() {
    let w = world();
    let p = started(&w, vec![plain("a", &[]), plain("b", &["a"])]);
    let before = confirms(&w).len();
    asked(tool(&w, "pipeline_cancel", json!({ "id": p.id })));
    assert_eq!(confirms(&w).len(), before + 1);
    assert_eq!(only_pipeline(&w).status, PipelineStatus::Running, "nothing changed before the yes");
    let reply = yes(&w);
    assert!(reply.contains("stop_agent") && reply.contains("no detuve"), "{reply}");
    let stored = w.r.memory.pipeline_load(&p.id).unwrap().unwrap();
    assert_eq!(stored.status, PipelineStatus::Cancelled);
    assert_eq!((status_of(&stored, "a"), status_of(&stored, "b")), (StepStatus::Running, StepStatus::Skipped));
    assert!(!w.r.host.log.lock().unwrap().iter().any(|l| l.starts_with("kill") || l.starts_with("stop")), "{:?}", w.r.host.log.lock().unwrap());
    assert_eq!(audit_kinds(&w, "pipeline_cancel"), 1);
    let again = refused(tool(&w, "pipeline_cancel", json!({ "id": p.id })));
    assert!(again.contains("terminó"), "{again}");
}

// ---- S8: a restart pauses and launches nothing ---------------------------------------------------------------

fn rebuilt(w: &World) -> Arc<Aether> {
    Aether::with(w.r.aether.assistant.clone(), Arc::new(Monitor::new(Arc::new(|_| {}))), Arc::new(|_: &AetherEvent| {}), Arc::new(workspace::SystemRunner), Duration::from_secs(60))
}

#[test]
fn a_restarted_engine_pauses_the_running_pipeline_launches_nothing_and_resume_asks_the_user_about_the_stuck_step() {
    let w = world();
    let p = started(&w, vec![plain("a", &[]), plain("b", &["a"])]);
    assert_eq!(spawns(&w), 1);
    // The engine is built again over the same memory, as aether-tui does when it starts.
    let again = rebuilt(&w);
    let stored = w.r.memory.pipeline_load(&p.id).unwrap().unwrap();
    assert_eq!((stored.status, stored.pause_cause.clone()), (PipelineStatus::Paused, Some(PauseCause::Restart)), "{stored:?}");
    again.scheduled_tick();
    again.scheduled_tick();
    assert_eq!(spawns(&w), 1, "a restart launches nothing");
    assert_eq!((status_of(&stored, "a"), status_of(&stored, "b")), (StepStatus::Running, StepStatus::Pending));
    let ToolOutcome::Result(text) = again.run_tool(&Call { tool: "pipeline_resume".into(), args: json!({ "id": p.id }) }, 12_000) else { panic!("a stuck step is not resumed behind the user's back") };
    assert!(text.starts_with("refused: ") && text.contains("«a»") && text.contains("pipeline_cancel"), "{text}");
    assert_eq!(spawns(&w), 1);
    assert!(again.pending.lock().unwrap().is_none());
}

#[test]
fn a_pipeline_with_nothing_in_flight_is_left_as_it_was_by_the_restart() {
    let w = world();
    let raw = args(&w, vec![plain("a", &[])]);
    let mut p = pl::parse_pipeline(&raw, "idle1", 1).unwrap();
    pl::approve(&mut p).unwrap();
    w.r.memory.pipeline_create(&p, "test", 2).unwrap();
    let _again = rebuilt(&w);
    assert_eq!(w.r.memory.pipeline_load("idle1").unwrap().unwrap().status, PipelineStatus::Running);
    assert_eq!(spawns(&w), 0, "loading never launches by itself");
}

// ---- the tools reach the model without taking a byte of the rules --------------------------------------------

#[test]
fn the_tool_schema_is_in_the_prompt_only_for_a_chain_of_missions_or_while_a_pipeline_is_open() {
    let w = world();
    w.r.aether.say("¿Qué hora es en Madrid?").unwrap();
    assert!(!w.r.prompts().iter().any(|p| p.contains("dispatch_pipeline")), "an unrelated turn pays nothing");
    w.r.aether.say("Quiero un pipeline: primero un agente que escriba el parser y luego otro que lo revise").unwrap();
    let asked_for = w.r.prompts().pop().unwrap();
    for needle in ["dispatch_pipeline", "pipeline_status", "pipeline_resume", "pipeline_cancel", "require_user_approval", "shared_branch", "never pushes or merges"] {
        assert!(asked_for.contains(needle), "{needle}");
    }
    let quiet = world();
    started(&quiet, vec![plain("a", &[])]);
    quiet.r.aether.say("¿Cómo va todo?").unwrap();
    assert!(quiet.r.prompts().pop().unwrap().contains("pipeline_resume"), "an open pipeline can be managed from any turn");
}

#[test]
fn a_second_approval_gate_reached_while_paused_is_still_confirmable() {
    let w = world();
    let p = started(&w, vec![step("a", &[], "require_user_approval"), step("b", &[], "require_user_approval"), plain("c", &["a", "b"])]);
    finish_clean(&w, &p, "a");
    w.r.aether.scheduled_tick();
    finish_clean(&w, &p, "b");
    w.r.aether.scheduled_tick();
    asked(tool(&w, "pipeline_resume", json!({ "id": p.id })));
    yes(&w);
    let after = only_pipeline(&w);
    assert_eq!(after.status, PipelineStatus::Paused, "B still waits for its own confirmation: {after:?}");
    assert_eq!(after.pause_cause, Some(PauseCause::Gate("b".into())));
    asked(tool(&w, "pipeline_resume", json!({ "id": p.id })));
    yes(&w);
    let done = only_pipeline(&w);
    assert_eq!((status_of(&done, "b"), status_of(&done, "c")), (StepStatus::Done, StepStatus::Running));
}

#[test]
fn resuming_a_budget_pause_with_a_gate_pending_pauses_on_that_gate_instead_of_claiming_a_restart() {
    let w = world();
    let p = started(&w, vec![step("a", &[], "require_user_approval"), plain("b", &["a"])]);
    let mut paused = only_pipeline(&w);
    pl::pause(&mut paused, "Presupuesto agotado").unwrap();
    w.r.memory.pipeline_update(&paused, "test", 5).unwrap();
    finish_clean(&w, &p, "a");
    w.r.aether.scheduled_tick();
    assert_eq!(status_of(&only_pipeline(&w), "a"), StepStatus::WaitingGate);
    let q = asked(tool(&w, "pipeline_resume", json!({ "id": p.id })));
    assert!(!q.contains("reinici"), "{q}");
    yes(&w);
    let after = only_pipeline(&w);
    assert_eq!((after.status, after.pause_cause), (PipelineStatus::Paused, Some(PauseCause::Gate("a".into()))));
    assert_eq!(spawns(&w), 1);
}

#[test]
fn the_card_shows_each_full_objective_and_its_constraints() {
    let w = world();
    let tail = "FIN-DEL-OBJETIVO-LARGO";
    let mut a = plain("a", &[]);
    a["objective"] = json!(format!("{} {tail}", "detalle ".repeat(40)));
    a["constraints"] = json!(["no tocar src/db", "sin dependencias nuevas"]);
    asked(tool(&w, "dispatch_pipeline", args(&w, vec![a, plain("b", &["a"])])));
    let card = confirms(&w).remove(0);
    for needle in [tail, "no tocar src/db", "sin dependencias nuevas", "Objetivo del paso b"] {
        assert!(card.contains(needle), "«{needle}» missing from the card:\n{card}");
    }
}

#[test]
fn a_tag_or_remote_ref_is_not_a_base_branch() {
    let w = world();
    git(&w.repo.repo, &["tag", "v1"]);
    let mut bad = args(&w, vec![plain("a", &[])]);
    bad["base_branch"] = json!("v1");
    let why = refused(tool(&w, "dispatch_pipeline", bad));
    assert!(why.contains("rama base «v1»"), "{why}");
    assert!(confirms(&w).is_empty() && audit_kinds(&w, "aether_pipeline") == 0);
    asked(tool(&w, "dispatch_pipeline", args(&w, vec![plain("a", &[])])));
}

#[test]
fn an_unapproved_pipeline_op_is_refused_and_writes_no_audit_row() {
    let w = world();
    let mut p = pl::parse_pipeline(&args(&w, vec![plain("a", &[])]), "pipeU", 1).unwrap();
    pl::approve(&mut p).unwrap();
    let err = w.r.aether.run_op(&Op::Pipeline(Box::new(pl::PipelineOp::Start(p))), false).unwrap_err();
    assert!(err.contains("confirmación"), "{err}");
    assert_eq!(audit_kinds(&w, "aether_pipeline"), 0);
    assert!(w.r.memory.pipelines_active().unwrap().is_empty());
}
