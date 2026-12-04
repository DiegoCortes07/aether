use super::*;
use serde_json::json;

fn step(id: &str, deps: &[&str]) -> Value {
    json!({ "step_id": id, "depends_on": deps, "program": "claude", "objective": format!("hacer {id}") })
}

fn args(steps: Vec<Value>) -> Value { json!({ "repo": "C:/repos/app", "base_branch": "main", "steps": steps }) }

fn parse(steps: Vec<Value>) -> Result<MissionPipeline, String> { parse_pipeline(&args(steps), "p1", 1000) }

fn running(steps: Vec<Value>) -> MissionPipeline {
    let mut p = parse(steps).unwrap();
    approve(&mut p).unwrap();
    p
}

fn ids(steps: Vec<&PipelineStep>) -> Vec<&str> { steps.into_iter().map(|s| s.step_id.as_str()).collect() }

#[test]
fn linear_chain_is_accepted_with_defaults() {
    let p = parse(vec![step("a", &[]), step("b", &["a"])]).unwrap();
    assert_eq!((p.id.as_str(), p.repo.as_str(), p.base_branch.as_str(), p.created_ms), ("p1", "C:/repos/app", "main", 1000));
    assert_eq!(p.status, PipelineStatus::PendingApproval);
    assert_eq!(p.steps[1].depends_on, ["a"]);
    assert_eq!(p.steps[0].worktree_mode, WorktreeMode::FreshWorktree);
    assert_eq!(p.steps[0].gate, Gate::OnCleanCommit);
    assert_eq!((p.steps[0].status, p.steps[0].mission_id.clone()), (StepStatus::Pending, None));
    assert_eq!(topological_order(&p).unwrap(), ["a", "b"]);
}

#[test]
fn fan_in_is_accepted_and_orders_parents_first() {
    let p = parse(vec![step("c", &["a", "b"]), step("a", &[]), step("b", &[])]).unwrap();
    assert_eq!(topological_order(&p).unwrap(), ["a", "b", "c"]);
}

#[test]
fn optional_fields_and_enums_are_parsed() {
    let mut s = step("a", &[]);
    s["model"] = json!("opus"); s["effort"] = json!(" high "); s["profile"] = json!(""); s["constraints"] = json!(["no tocar CI"]);
    s["gate"] = json!("on_verify_pass"); s["program"] = json!("codex");
    let p = parse(vec![s]).unwrap();
    let a = &p.steps[0];
    assert_eq!((a.model.as_deref(), a.effort.as_deref(), a.profile.as_deref()), (Some("opus"), Some("high"), None));
    assert_eq!((a.gate, a.constraints.clone(), a.program.as_str()), (Gate::OnVerifyPass, vec!["no tocar CI".to_owned()], "codex"));
    let mut single = step("a", &[]);
    single["constraints"] = json!("solo esto");
    assert_eq!(parse(vec![single]).unwrap().steps[0].constraints, ["solo esto"]);
}

#[test]
fn shared_branch_needs_exactly_one_parent() {
    let mut child = step("b", &["a"]);
    child["worktree_mode"] = json!("shared_branch");
    assert_eq!(parse(vec![step("a", &[]), child]).unwrap().steps[1].worktree_mode, WorktreeMode::SharedBranch);
    let mut root = step("a", &[]);
    root["worktree_mode"] = json!("shared_branch");
    assert_eq!(parse(vec![root]).unwrap_err(), "el paso «a» usa shared_branch pero tiene 0 padres; continúa la rama de un único padre (usa fresh_worktree si no)");
    let mut join = step("c", &["a", "b"]);
    join["worktree_mode"] = json!("shared_branch");
    assert_eq!(parse(vec![step("a", &[]), step("b", &[]), join]).unwrap_err(), "el paso «c» usa shared_branch pero tiene 2 padres; continúa la rama de un único padre (usa fresh_worktree si no)");
}

#[test]
fn cycles_are_rejected_naming_the_steps() {
    let err = parse(vec![step("a", &["b"]), step("b", &["a"]), step("c", &[])]).unwrap_err();
    assert_eq!(err, "el grafo tiene un ciclo entre los pasos «a», «b»");
    let err = parse(vec![step("a", &[]), step("b", &["c"]), step("c", &["b"])]).unwrap_err();
    assert_eq!(err, "el grafo tiene un ciclo entre los pasos «b», «c»");
}

#[test]
fn self_dependency_is_rejected() {
    assert_eq!(parse(vec![step("a", &["a"])]).unwrap_err(), "el paso «a» depende de sí mismo");
}

#[test]
fn orphan_references_are_rejected() {
    assert_eq!(parse(vec![step("a", &[]), step("b", &["z"])]).unwrap_err(), "el paso «b» depende de «z» que no existe(n) en el pipeline");
}

#[test]
fn duplicate_ids_and_repeated_parents_are_rejected() {
    assert_eq!(parse(vec![step("a", &[]), step("a", &[])]).unwrap_err(), "el step_id «a» está duplicado");
    assert_eq!(parse(vec![step("a", &[]), step("b", &["a", "a"])]).unwrap_err(), "el paso «b» repite una dependencia en depends_on");
}

#[test]
fn empty_and_oversized_graphs_are_rejected() {
    assert_eq!(parse(vec![]).unwrap_err(), "el pipeline no tiene pasos");
    let seven: Vec<Value> = (0..7).map(|i| step(&format!("s{i}"), &[])).collect();
    assert_eq!(parse(seven).unwrap_err(), "el pipeline tiene 7 pasos; el máximo es 6");
    let six: Vec<Value> = (0..6).map(|i| step(&format!("s{i}"), &[])).collect();
    assert_eq!(parse(six).unwrap().steps.len(), 6);
    assert_eq!(parse_pipeline(&json!({ "repo": "r", "base_branch": "main" }), "p", 1).unwrap_err(), "steps debe ser una lista de pasos");
}

#[test]
fn bad_ids_programs_enums_and_lengths_are_rejected() {
    for bad in ["", "A", "con espacio", "a/b", &"x".repeat(33)] {
        let err = parse(vec![step(bad, &[])]).unwrap_err();
        assert_eq!(err, "el paso 1: step_id debe tener de 1 a 32 caracteres entre a-z, 0-9, «_» y «-»", "{bad:?}");
    }
    assert!(parse(vec![step(&"x".repeat(32), &[]), step("a_b-1", &[])]).is_ok());
    let mut s = step("a", &[]);
    s["program"] = json!("emacs");
    assert_eq!(parse(vec![s]).unwrap_err(), "paso «a»: program «emacs» no es un programa conocido; usa claude | codex | opencode | agy | gentle-shell");
    let mut s = step("a", &[]);
    s["gate"] = json!("siempre");
    assert_eq!(parse(vec![s]).unwrap_err(), "paso «a»: «gate» «siempre» no es válido; usa on_clean_commit | on_verify_pass | require_user_approval");
    let mut s = step("a", &[]);
    s["worktree_mode"] = json!("otro");
    assert_eq!(parse(vec![s]).unwrap_err(), "paso «a»: «worktree_mode» «otro» no es válido; usa shared_branch | fresh_worktree");
    let mut s = step("a", &[]);
    s["objective"] = json!("x".repeat(4001));
    assert_eq!(parse(vec![s]).unwrap_err(), "paso «a»: objective es obligatorio y admite hasta 4000 caracteres");
    let mut s = step("a", &[]);
    s["model"] = json!("m".repeat(81));
    assert!(parse(vec![s]).unwrap_err().starts_with("paso «a»: «model» debe ser un texto de hasta 80"));
    assert_eq!(parse_pipeline(&json!({ "base_branch": "main", "steps": [step("a", &[])] }), "p", 1).unwrap_err(), "repo es obligatorio y admite hasta 512 caracteres");
}

#[test]
fn ready_steps_follow_parents_and_the_pipeline_status() {
    let mut p = parse(vec![step("a", &[]), step("b", &[]), step("c", &["a", "b"])]).unwrap();
    assert!(ready_steps(&p).is_empty(), "unapproved pipelines launch nothing");
    approve(&mut p).unwrap();
    assert_eq!(ids(ready_steps(&p)), ["a", "b"]);
    mark_running(&mut p, "a", "m1").unwrap();
    assert_eq!(ids(ready_steps(&p)), ["b"]);
    mark_done(&mut p, "a").unwrap();
    assert_eq!(ids(ready_steps(&p)), ["b"]);
    mark_running(&mut p, "b", "m2").unwrap();
    mark_done(&mut p, "b").unwrap();
    assert_eq!(ids(ready_steps(&p)), ["c"]);
    assert_eq!(p.step("a").unwrap().mission_id.as_deref(), Some("m1"));
}

#[test]
fn a_step_that_is_not_ready_cannot_start() {
    let mut p = running(vec![step("a", &[]), step("b", &["a"])]);
    assert_eq!(mark_running(&mut p, "b", "m").unwrap_err(), "el paso «b» no está listo: el pipeline debe estar en ejecución y sus padres terminados");
    assert_eq!(p.step("b").unwrap().status, StepStatus::Pending);
    assert_eq!(mark_done(&mut p, "a").unwrap_err(), "el paso «a» no está en ejecución");
    assert_eq!(mark_done(&mut p, "zz").unwrap_err(), "el paso «zz» no existe en el pipeline");
}

#[test]
fn all_steps_done_completes_the_pipeline() {
    let mut p = running(vec![step("a", &[]), step("b", &["a"])]);
    mark_running(&mut p, "a", "m1").unwrap();
    mark_done(&mut p, "a").unwrap();
    assert_eq!(p.status, PipelineStatus::Running);
    mark_running(&mut p, "b", "m2").unwrap();
    mark_done(&mut p, "b").unwrap();
    assert_eq!(p.status, PipelineStatus::Completed);
    assert!(ready_steps(&p).is_empty());
}

#[test]
fn a_failed_step_pauses_and_never_readies_dependents() {
    let mut p = running(vec![step("a", &[]), step("b", &["a"])]);
    mark_running(&mut p, "a", "m1").unwrap();
    mark_failed(&mut p, "a", "el verify falló").unwrap();
    assert_eq!(p.status, PipelineStatus::Paused);
    assert_eq!(p.pause_reason.as_deref(), Some("el paso «a» falló: el verify falló"));
    assert!(ready_steps(&p).is_empty());
    assert_eq!(resume(&mut p).unwrap_err(), "el paso «a» falló; cancela el pipeline o rehaz ese paso antes de reanudar");
    assert!(ready_steps(&p).is_empty());
}

#[test]
fn a_dirty_step_pauses_the_pipeline() {
    let mut p = running(vec![step("a", &[]), step("b", &["a"])]);
    mark_running(&mut p, "a", "m1").unwrap();
    mark_dirty(&mut p, "a").unwrap();
    assert_eq!((p.status, p.step("a").unwrap().status), (PipelineStatus::Paused, StepStatus::Failed));
    assert_eq!(p.pause_reason.as_deref(), Some("el paso «a» falló: terminó con cambios sin commitear"));
    assert!(ready_steps(&p).is_empty());
}

#[test]
fn user_approval_gate_pauses_until_confirmed() {
    let mut a = step("a", &[]);
    a["gate"] = json!("require_user_approval");
    let mut p = running(vec![a, step("b", &["a"])]);
    mark_running(&mut p, "a", "m1").unwrap();
    mark_waiting_gate(&mut p, "a").unwrap();
    assert_eq!((p.status, p.step("a").unwrap().status), (PipelineStatus::Paused, StepStatus::WaitingGate));
    assert!(ready_steps(&p).is_empty());
    mark_done(&mut p, "a").unwrap();
    assert_eq!((p.status, p.pause_reason.clone()), (PipelineStatus::Running, None));
    assert_eq!(ids(ready_steps(&p)), ["b"]);
}

#[test]
fn clean_commit_gate_waits_without_pausing() {
    let mut p = running(vec![step("a", &[]), step("b", &["a"])]);
    mark_running(&mut p, "a", "m1").unwrap();
    mark_waiting_gate(&mut p, "a").unwrap();
    assert_eq!(p.status, PipelineStatus::Running);
    assert!(ready_steps(&p).is_empty());
}

#[test]
fn cancel_skips_pending_steps_and_is_final() {
    let mut p = running(vec![step("a", &[]), step("b", &["a"])]);
    mark_running(&mut p, "a", "m1").unwrap();
    cancel(&mut p).unwrap();
    assert_eq!(p.status, PipelineStatus::Cancelled);
    assert_eq!((p.step("a").unwrap().status, p.step("b").unwrap().status), (StepStatus::Running, StepStatus::Skipped));
    assert!(ready_steps(&p).is_empty());
    assert_eq!(cancel(&mut p).unwrap_err(), "el pipeline ya terminó");
}

#[test]
fn pause_resume_and_approve_only_from_their_states() {
    let mut p = parse(vec![step("a", &[])]).unwrap();
    assert_eq!(pause(&mut p, "x").unwrap_err(), "solo un pipeline en ejecución puede pausarse");
    approve(&mut p).unwrap();
    assert_eq!(approve(&mut p).unwrap_err(), "el pipeline ya no espera aprobación");
    pause(&mut p, "descanso").unwrap();
    assert_eq!(p.pause_reason.as_deref(), Some("descanso"));
    resume(&mut p).unwrap();
    assert_eq!((p.status, p.pause_reason.clone()), (PipelineStatus::Running, None));
    assert_eq!(resume(&mut p).unwrap_err(), "solo un pipeline pausado puede reanudarse");
}

#[test]
fn restart_pauses_a_pipeline_with_a_running_step_and_lists_what_to_recheck() {
    let mut p = running(vec![step("a", &[]), step("b", &["a"])]);
    assert!(!pause_after_restart(&mut p), "nothing in flight: nothing changes");
    mark_running(&mut p, "a", "m1").unwrap();
    assert_eq!(needs_recheck(&p), ["a"]);
    assert!(pause_after_restart(&mut p));
    assert_eq!(p.status, PipelineStatus::Paused);
    assert!(p.pause_reason.as_deref().unwrap().contains("«a»"));
    assert!(ready_steps(&p).is_empty());
}

#[test]
fn render_shows_steps_agents_models_gates_and_edges_within_bounds() {
    let mut a = step("a", &[]);
    a["model"] = json!("opus"); a["effort"] = json!("high"); a["gate"] = json!("on_verify_pass");
    let mut c = step("c", &["a", "b"]);
    c["program"] = json!("codex");
    let p = parse(vec![c, a, step("b", &[])]).unwrap();
    let text = render_graph(&p);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "Pipeline p1 de 3 pasos sobre C:/repos/app (base main)");
    assert_eq!(lines[1], "1. a · claude (opus/high) · gate on_verify_pass · fresh_worktree · inicio · hacer a");
    assert_eq!(lines[3], "3. c · codex · gate on_clean_commit · fresh_worktree · tras a, b · hacer c");
    let mut long = step("a", &[]);
    long["objective"] = json!("palabra ".repeat(400));
    let many: Vec<Value> = (0..6).map(|i| { let mut s = long.clone(); s["step_id"] = json!(format!("s{i}")); s }).collect();
    assert!(render_graph(&parse(many).unwrap()).chars().count() <= MAX_RENDER_CHARS);
}

#[test]
fn a_gate_passing_never_lifts_a_pause_it_did_not_cause() {
    let mut p = running(vec![step("a", &[]), step("b", &["a"])]);
    mark_running(&mut p, "a", "m1").unwrap();
    mark_waiting_gate(&mut p, "a").unwrap();
    pause(&mut p, "descanso").unwrap();
    mark_done(&mut p, "a").unwrap();
    assert_eq!((p.status, p.pause_reason.as_deref()), (PipelineStatus::Paused, Some("descanso")));
    assert!(ready_steps(&p).is_empty());
}

#[test]
fn a_gate_passing_never_lifts_a_pause_even_for_a_user_approval_step() {
    let mut a = step("a", &[]);
    a["gate"] = json!("require_user_approval");
    let mut p = running(vec![a, step("b", &["a"])]);
    mark_running(&mut p, "a", "m1").unwrap();
    pause(&mut p, "presupuesto").unwrap();
    mark_waiting_gate(&mut p, "a").unwrap();
    mark_done(&mut p, "a").unwrap();
    assert_eq!((p.status, p.pause_reason.as_deref()), (PipelineStatus::Paused, Some("presupuesto")));
    assert!(ready_steps(&p).is_empty());
}

#[test]
fn a_step_settling_after_a_restart_keeps_the_pipeline_paused() {
    let mut p = running(vec![step("a", &[]), step("b", &["a"])]);
    mark_running(&mut p, "a", "m1").unwrap();
    assert!(pause_after_restart(&mut p));
    mark_waiting_gate(&mut p, "a").unwrap();
    mark_done(&mut p, "a").unwrap();
    assert_eq!(p.status, PipelineStatus::Paused);
    assert!(ready_steps(&p).is_empty());
}

#[test]
fn a_cancelled_pipeline_never_becomes_completed() {
    let mut p = running(vec![step("a", &[])]);
    mark_running(&mut p, "a", "m1").unwrap();
    cancel(&mut p).unwrap();
    let _ = mark_done(&mut p, "a");
    assert_eq!(p.status, PipelineStatus::Cancelled);
}

#[test]
fn a_final_pipeline_does_not_move_when_a_step_settles_or_fails() {
    let mut p = running(vec![step("a", &[]), step("b", &[])]);
    mark_running(&mut p, "a", "m1").unwrap();
    mark_running(&mut p, "b", "m2").unwrap();
    cancel(&mut p).unwrap();
    mark_done(&mut p, "a").unwrap();
    mark_failed(&mut p, "b", "x").unwrap();
    assert_eq!((p.status, p.pause_reason.clone()), (PipelineStatus::Cancelled, None));
    assert_eq!((p.step("a").unwrap().status, p.step("b").unwrap().status), (StepStatus::Done, StepStatus::Failed));
}

#[test]
fn restart_pauses_a_pipeline_whose_step_was_at_its_gate() {
    let mut p = running(vec![step("a", &[]), step("b", &[]), step("c", &["a"])]);
    mark_running(&mut p, "a", "m1").unwrap();
    mark_waiting_gate(&mut p, "a").unwrap();
    assert!(pause_after_restart(&mut p));
    assert!(ready_steps(&p).is_empty());
}

#[test]
fn unknown_keys_are_rejected_naming_them() {
    for key in ["dependsOn", "depend_on", "gates"] {
        let mut s = step("b", &["a"]);
        s[key] = json!(["a"]);
        let err = parse(vec![step("a", &[]), s]).unwrap_err();
        assert_eq!(err, format!("paso «b»: la clave «{key}» no existe; usa step_id | depends_on | program | model | effort | profile | objective | constraints | worktree_mode | gate"));
    }
    let mut a = args(vec![step("a", &[])]);
    a["steps_extra"] = json!(1);
    assert_eq!(parse_pipeline(&a, "p", 1).unwrap_err(), "el pipeline no admite la clave «steps_extra»; usa repo | base_branch | steps");
}

#[test]
fn base_branch_must_be_a_safe_git_branch_name_and_repo_a_single_line() {
    for bad in ["-x", "--upload-pack=x", "a..b", "a b", "a\nb", "a~1", "a^", "a:b", "a?", "a*", "a[b", "a\\b", "feat/", "x.lock", "a.lock", "/a", "a//b", "@{u}", ".hidden", "a/.b", "a."] {
        let mut a = args(vec![step("a", &[])]);
        a["base_branch"] = json!(bad);
        let err = parse_pipeline(&a, "p", 1).unwrap_err();
        assert!(err.starts_with("base_branch «") && err.contains("no es un nombre de rama git válido"), "{bad:?}: {err}");
    }
    for good in ["main", "feat/c4-pipelines", "release_1.2", "v1.0.0"] {
        let mut a = args(vec![step("a", &[])]);
        a["base_branch"] = json!(good);
        assert!(parse_pipeline(&a, "p", 1).is_ok(), "{good}");
    }
    let mut a = args(vec![step("a", &[])]);
    a["repo"] = json!("C:/repos/app\nx");
    assert_eq!(parse_pipeline(&a, "p", 1).unwrap_err(), "repo no puede contener saltos de línea");
}
