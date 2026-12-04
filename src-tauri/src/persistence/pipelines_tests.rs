use super::pipelines::{KEEP_FINISHED, NOT_FOUND};
use super::*;
use crate::aether::pipeline::{self as pl, MissionPipeline, PipelineStatus, StepStatus};
use serde_json::json;

const NOW: u64 = 1_794_744_000_000;

fn sample(id: &str, created: u64) -> MissionPipeline {
    let args = json!({ "repo": "C:/repos/app", "base_branch": "main", "steps": [
        { "step_id": "a", "program": "claude", "model": "opus", "effort": "high", "objective": "primero", "constraints": ["sin tocar CI"], "gate": "on_verify_pass" },
        { "step_id": "b", "program": "codex", "objective": "segundo", "depends_on": ["a"], "worktree_mode": "shared_branch" },
        { "step_id": "c", "program": "agy", "objective": "tercero", "profile": "rapido", "depends_on": ["a", "b"], "gate": "require_user_approval" },
    ] });
    pl::parse_pipeline(&args, id, created).unwrap()
}

fn audits(m: &Memory) -> usize { m.audit_list(1000).len() }

fn count(m: &Memory, table: &str) -> i64 { m.conn.lock().unwrap().query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap() }

fn kinds(m: &Memory) -> Vec<String> { m.audit_list(1000).into_iter().map(|a| a.action_kind).collect() }

#[test]
fn a_saved_pipeline_loads_equal_and_the_create_is_audited() {
    let m = Memory::open_in_memory().unwrap();
    let p = sample("p1", NOW);
    m.pipeline_create(&p, "test", NOW).unwrap();
    assert_eq!(m.pipeline_load("p1").unwrap(), Some(p));
    assert_eq!((count(&m, "pipelines"), count(&m, "pipeline_steps")), (1, 3));
    assert_eq!(kinds(&m), ["pipeline_create"]);
    assert_eq!(m.pipeline_load("nope").unwrap(), None);
}

#[test]
fn an_invalid_or_duplicate_pipeline_changes_nothing() {
    let m = Memory::open_in_memory().unwrap();
    let mut bad = sample("p1", NOW);
    bad.steps[0].depends_on = vec!["c".into()];
    assert_eq!(m.pipeline_create(&bad, "test", NOW).unwrap_err(), "el grafo tiene un ciclo entre los pasos «a», «b», «c»");
    assert_eq!((count(&m, "pipelines"), count(&m, "pipeline_steps"), audits(&m)), (0, 0, 0));
    let p = sample("p1", NOW);
    m.pipeline_create(&p, "test", NOW).unwrap();
    assert_eq!(m.pipeline_create(&p, "test", NOW).unwrap_err(), "ya existe un pipeline con ese id");
    assert_eq!((count(&m, "pipelines"), count(&m, "pipeline_steps"), audits(&m)), (1, 3, 1));
}

#[test]
fn update_persists_status_steps_and_mission_ids_with_an_audit() {
    let m = Memory::open_in_memory().unwrap();
    let mut p = sample("p1", NOW);
    m.pipeline_create(&p, "test", NOW).unwrap();
    pl::approve(&mut p).unwrap();
    pl::mark_running(&mut p, "a", "mission-1").unwrap();
    m.pipeline_update(&p, "test", NOW + 5).unwrap();
    let back = m.pipeline_load("p1").unwrap().unwrap();
    assert_eq!(back, p);
    assert_eq!((back.status, back.steps[0].status, back.steps[0].mission_id.as_deref()), (PipelineStatus::Running, StepStatus::Running, Some("mission-1")));
    assert_eq!(kinds(&m), ["pipeline_update", "pipeline_create"]);
}

#[test]
fn update_refuses_unknown_final_or_reshaped_pipelines_and_leaves_everything_unchanged() {
    let m = Memory::open_in_memory().unwrap();
    let mut p = sample("p1", NOW);
    assert_eq!(m.pipeline_update(&p, "test", NOW).unwrap_err(), NOT_FOUND);
    m.pipeline_create(&p, "test", NOW).unwrap();
    let before = m.pipeline_load("p1").unwrap();
    let mut reshaped = p.clone();
    reshaped.steps.pop();
    assert_eq!(m.pipeline_update(&reshaped, "test", NOW).unwrap_err(), "los pasos del pipeline no coinciden con los guardados");
    assert_eq!((m.pipeline_load("p1").unwrap(), audits(&m)), (before, 1));
    pl::cancel(&mut p).unwrap();
    m.pipeline_update(&p, "test", NOW).unwrap();
    pl::approve(&mut p).ok();
    p.status = PipelineStatus::Running;
    assert_eq!(m.pipeline_update(&p, "test", NOW).unwrap_err(), "el pipeline ya terminó");
    assert_eq!(m.pipeline_load("p1").unwrap().unwrap().status, PipelineStatus::Cancelled);
}

#[test]
fn cancel_skips_pending_steps_is_audited_and_is_not_repeatable() {
    let m = Memory::open_in_memory().unwrap();
    m.pipeline_create(&sample("p1", NOW), "test", NOW).unwrap();
    let cancelled = m.pipeline_cancel("p1", "test", NOW + 1).unwrap();
    assert_eq!(cancelled.status, PipelineStatus::Cancelled);
    assert!(cancelled.steps.iter().all(|s| s.status == StepStatus::Skipped));
    assert_eq!(m.pipeline_load("p1").unwrap(), Some(cancelled));
    assert_eq!(kinds(&m), ["pipeline_cancel", "pipeline_create"]);
    assert_eq!(m.pipeline_cancel("p1", "test", NOW + 2).unwrap_err(), "el pipeline ya terminó");
    assert_eq!(m.pipeline_cancel("nope", "test", NOW + 2).unwrap_err(), NOT_FOUND);
    assert_eq!(audits(&m), 2);
}

#[test]
fn active_lists_only_non_final_pipelines_oldest_first() {
    let m = Memory::open_in_memory().unwrap();
    for (id, created) in [("p2", NOW + 2), ("p1", NOW + 1), ("p3", NOW + 3)] { m.pipeline_create(&sample(id, created), "test", created).unwrap(); }
    m.pipeline_cancel("p3", "test", NOW + 9).unwrap();
    let ids: Vec<String> = m.pipelines_active().unwrap().into_iter().map(|p| p.id).collect();
    assert_eq!(ids, ["p1", "p2"]);
}

#[test]
fn restart_pauses_a_pipeline_that_had_a_running_step_and_launches_nothing() {
    let m = Memory::open_in_memory().unwrap();
    let mut p = sample("p1", NOW);
    m.pipeline_create(&p, "test", NOW).unwrap();
    pl::approve(&mut p).unwrap();
    pl::mark_running(&mut p, "a", "mission-1").unwrap();
    m.pipeline_update(&p, "test", NOW + 1).unwrap();
    let mut idle = sample("p2", NOW + 2);
    pl::approve(&mut idle).unwrap();
    m.pipeline_create(&idle, "test", NOW + 2).unwrap();
    let audited = audits(&m);

    let recovered = m.pipelines_recover_after_restart("restart", NOW + 10).unwrap();
    let (p1, p2) = (&recovered[0], &recovered[1]);
    assert_eq!((p1.id.as_str(), p1.status, p1.steps[0].status), ("p1", PipelineStatus::Paused, StepStatus::Running));
    assert!(p1.pause_reason.as_deref().unwrap().contains("«a»"));
    assert_eq!(pl::needs_recheck(p1), ["a"]);
    assert!(pl::ready_steps(p1).is_empty());
    assert_eq!((p2.id.as_str(), p2.status), ("p2", PipelineStatus::Running));
    assert_eq!(m.pipeline_load("p1").unwrap().as_ref(), Some(p1));
    assert_eq!(audits(&m), audited + 1);
    // A second restart finds nothing more to change.
    m.pipelines_recover_after_restart("restart", NOW + 11).unwrap();
    assert_eq!(audits(&m), audited + 1);
}

#[test]
fn the_state_survives_reopening_the_database_file() {
    let dir = std::env::temp_dir().join(format!("aether-pipelines-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("radar_memory.db");
    let p = sample("p1", NOW);
    { Memory::open(&path).unwrap().pipeline_create(&p, "test", NOW).unwrap(); }
    assert_eq!(Memory::open(&path).unwrap().pipeline_load("p1").unwrap(), Some(p));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn only_the_newest_finished_pipelines_are_kept_and_active_ones_never_pruned() {
    let m = Memory::open_in_memory().unwrap();
    m.pipeline_create(&sample("live", NOW - 1), "test", NOW).unwrap();
    let total = KEEP_FINISHED as u64 + 3;
    for i in 0..total {
        let id = format!("f{i}");
        m.pipeline_create(&sample(&id, NOW + i), "test", NOW + i).unwrap();
        m.pipeline_cancel(&id, "test", NOW + i).unwrap();
    }
    let finished: i64 = m.conn.lock().unwrap().query_row("SELECT COUNT(*) FROM pipelines WHERE status = 'cancelled'", [], |r| r.get(0)).unwrap();
    assert_eq!(finished, KEEP_FINISHED as i64);
    assert_eq!(count(&m, "pipeline_steps"), 3 * (KEEP_FINISHED as i64 + 1));
    assert!(m.pipeline_load("live").unwrap().is_some());
    assert!(m.pipeline_load("f0").unwrap().is_none());
    assert!(m.pipeline_load(&format!("f{}", total - 1)).unwrap().is_some());
}

#[test]
fn update_refuses_state_regressions_and_leaves_everything_unchanged() {
    let m = Memory::open_in_memory().unwrap();
    let mut p = sample("p1", NOW);
    pl::approve(&mut p).unwrap();
    m.pipeline_create(&p, "test", NOW).unwrap();
    pl::mark_running(&mut p, "a", "m1").unwrap();
    pl::mark_done(&mut p, "a").unwrap();
    m.pipeline_update(&p, "test", NOW + 1).unwrap();
    let stored = m.pipeline_load("p1").unwrap();
    let audited = audits(&m);

    let mut back = p.clone();
    back.steps[0].status = StepStatus::Pending;
    assert_eq!(m.pipeline_update(&back, "test", NOW + 2).unwrap_err(), "un paso terminado no puede volver atrás");
    let mut done_early = p.clone();
    done_early.status = PipelineStatus::Completed;
    assert_eq!(m.pipeline_update(&done_early, "test", NOW + 2).unwrap_err(), "un pipeline completado necesita todos sus pasos terminados");
    assert_eq!((m.pipeline_load("p1").unwrap(), audits(&m)), (stored, audited));
}

#[test]
fn a_pause_not_caused_by_a_gate_survives_reloading_and_a_gate_pass_does_not_lift_it() {
    let m = Memory::open_in_memory().unwrap();
    let mut p = sample("p1", NOW);
    pl::approve(&mut p).unwrap();
    m.pipeline_create(&p, "test", NOW).unwrap();
    pl::mark_running(&mut p, "a", "m1").unwrap();
    pl::pause(&mut p, "presupuesto").unwrap();
    m.pipeline_update(&p, "test", NOW + 1).unwrap();
    let mut back = m.pipeline_load("p1").unwrap().unwrap();
    assert_eq!(back, p);
    pl::mark_waiting_gate(&mut back, "a").unwrap();
    pl::mark_done(&mut back, "a").unwrap();
    assert_eq!((back.status, back.pause_reason.as_deref()), (PipelineStatus::Paused, Some("presupuesto")));
}

#[test]
fn a_gate_pause_stored_by_an_older_build_without_a_cause_fails_closed() {
    let m = Memory::open_in_memory().unwrap();
    let mut p = sample("p1", NOW);
    pl::approve(&mut p).unwrap();
    m.pipeline_create(&p, "test", NOW).unwrap();
    pl::mark_running(&mut p, "a", "m1").unwrap();
    pl::mark_waiting_gate(&mut p, "a").unwrap();
    m.pipeline_update(&p, "test", NOW + 1).unwrap();
    m.conn.lock().unwrap().execute_batch("UPDATE pipelines SET status = 'paused', pause_reason = 'el paso «a» espera tu confirmación'").unwrap();
    m.conn.lock().unwrap().execute_batch("DELETE FROM pipeline_pause_causes").unwrap();
    let mut old = m.pipeline_load("p1").unwrap().unwrap();
    pl::mark_done(&mut old, "a").unwrap();
    assert_eq!(old.status, PipelineStatus::Paused);
}
