//! Mission pipelines (C4): the graph of steps and where each stands, kept in SQLite so a restart keeps it.
//!
//! Every create, update and cancel is audited in the same transaction as the write: no log, no change. The graph is
//! validated before it is stored. Nothing is resumed by loading: `pipelines_recover_after_restart` pauses a pipeline
//! that had a step in flight and a coordinator re-checks it; only the newest `KEEP_FINISHED` finished pipelines are kept.
// No production caller until the coordinator (T2) and the tools (T3); the tests exercise every item.
#![allow(dead_code)]
use rusqlite::{params, OptionalExtension, Transaction};

use super::Memory;
use crate::aether::pipeline::{self as pl, Gate, MissionPipeline, PauseCause, PipelineStatus, PipelineStep, StepStatus, WorktreeMode};

const UNAVAILABLE: &str = "los pipelines no están disponibles";
pub const NOT_FOUND: &str = "el pipeline no existe";
const EXISTS: &str = "ya existe un pipeline con ese id";
const FINISHED: &str = "el pipeline ya terminó";
const RESHAPED: &str = "los pasos del pipeline no coinciden con los guardados";
const STEP_REGRESSION: &str = "un paso terminado no puede volver atrás";
const COMPLETED_EARLY: &str = "un pipeline completado necesita todos sus pasos terminados";
const MAX_ID_CHARS: usize = 64;
/// Finished (completed, failed or cancelled) pipelines kept; the oldest beyond this are deleted.
pub const KEEP_FINISHED: usize = 50;

pub(super) const TABLE: &str = "
CREATE TABLE IF NOT EXISTS pipelines (
  id TEXT PRIMARY KEY,
  repo TEXT NOT NULL,
  base_branch TEXT NOT NULL,
  status TEXT NOT NULL CHECK(status IN ('pending_approval','running','paused','completed','failed','cancelled')),
  created_ms INTEGER NOT NULL,
  updated_ms INTEGER NOT NULL,
  pause_reason TEXT
);
CREATE TABLE IF NOT EXISTS pipeline_steps (
  pipeline_id TEXT NOT NULL REFERENCES pipelines(id) ON DELETE CASCADE,
  position INTEGER NOT NULL,
  step_id TEXT NOT NULL,
  depends_on TEXT NOT NULL,
  program TEXT NOT NULL,
  model TEXT,
  effort TEXT,
  profile TEXT,
  objective TEXT NOT NULL,
  constraints TEXT NOT NULL,
  worktree_mode TEXT NOT NULL CHECK(worktree_mode IN ('shared_branch','fresh_worktree')),
  gate TEXT NOT NULL CHECK(gate IN ('on_clean_commit','on_verify_pass','require_user_approval')),
  status TEXT NOT NULL CHECK(status IN ('pending','running','waiting_gate','done','failed','skipped')),
  mission_id TEXT,
  PRIMARY KEY (pipeline_id, step_id)
);
CREATE TABLE IF NOT EXISTS pipeline_pause_causes (
  pipeline_id TEXT PRIMARY KEY REFERENCES pipelines(id) ON DELETE CASCADE,
  cause TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS pipelines_by_status ON pipelines(status, created_ms);
";

fn unavailable<E>(_: E) -> String { UNAVAILABLE.to_owned() }

fn audit(tx: &Transaction, kind: &str, p: &MissionPipeline, origin: &str, before: Option<PipelineStatus>, now_ms: u64) -> Result<(), String> {
    let steps: Vec<serde_json::Value> = p.steps.iter().map(|s| serde_json::json!({ "step": s.step_id, "status": s.status.as_str(), "mission": s.mission_id })).collect();
    let payload = serde_json::json!({
        "pipeline": p.id, "origin": origin, "before": before.map(PipelineStatus::as_str), "after": p.status.as_str(), "reason": p.pause_reason, "steps": steps,
    });
    tx.execute(
        "INSERT INTO action_audit_log (id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status) VALUES (?1,?2,?3,NULL,?4,1,'ok')",
        params![uuid::Uuid::new_v4().to_string(), now_ms as i64, kind, super::agent_digest::store_redact(&payload.to_string())],
    ).map(|_| ()).map_err(unavailable)
}

fn load_in(conn: &rusqlite::Connection, id: &str) -> Result<Option<MissionPipeline>, String> {
    let head = conn.query_row("SELECT repo, base_branch, status, created_ms, pause_reason FROM pipelines WHERE id = ?1", [id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?, r.get::<_, Option<String>>(4)?))
    }).optional().map_err(unavailable)?;
    let Some((repo, base_branch, status, created, pause_reason)) = head else { return Ok(None) };
    let status = PipelineStatus::parse(&status).ok_or_else(|| UNAVAILABLE.to_owned())?;
    let cause: Option<String> = conn.query_row("SELECT cause FROM pipeline_pause_causes WHERE pipeline_id = ?1", [id], |r| r.get(0)).optional().map_err(unavailable)?;
    // A paused pipeline stored without a cause (an older build) reads as not caused by a gate: it fails closed.
    let pause_cause = match (status, cause) {
        (PipelineStatus::Paused, Some(word)) => Some(PauseCause::decode(&word)),
        (PipelineStatus::Paused, None) => Some(PauseCause::Unknown),
        _ => None,
    };
    let mut stmt = conn.prepare(
        "SELECT step_id, depends_on, program, model, effort, profile, objective, constraints, worktree_mode, gate, status, mission_id \
         FROM pipeline_steps WHERE pipeline_id = ?1 ORDER BY position",
    ).map_err(unavailable)?;
    let rows = stmt.query_map([id], |r| Ok((
        r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<String>>(3)?, r.get::<_, Option<String>>(4)?,
        r.get::<_, Option<String>>(5)?, r.get::<_, String>(6)?, r.get::<_, String>(7)?, r.get::<_, String>(8)?, r.get::<_, String>(9)?,
        r.get::<_, String>(10)?, r.get::<_, Option<String>>(11)?,
    ))).map_err(unavailable)?;
    let mut steps = Vec::new();
    for row in rows {
        let (step_id, deps, program, model, effort, profile, objective, constraints, mode, gate, status, mission_id) = row.map_err(unavailable)?;
        steps.push(PipelineStep {
            step_id, depends_on: serde_json::from_str(&deps).map_err(unavailable)?, program, model, effort, profile, objective,
            constraints: serde_json::from_str(&constraints).map_err(unavailable)?,
            worktree_mode: WorktreeMode::parse(&mode).ok_or_else(|| UNAVAILABLE.to_owned())?, gate: Gate::parse(&gate).ok_or_else(|| UNAVAILABLE.to_owned())?,
            status: StepStatus::parse(&status).ok_or_else(|| UNAVAILABLE.to_owned())?, mission_id,
        });
    }
    Ok(Some(MissionPipeline {
        id: id.to_owned(), repo, base_branch, status,
        created_ms: created as u64, pause_reason, pause_cause, steps,
    }))
}

fn insert_steps(tx: &Transaction, p: &MissionPipeline) -> Result<(), String> {
    for (position, s) in p.steps.iter().enumerate() {
        tx.execute(
            "INSERT INTO pipeline_steps (pipeline_id, position, step_id, depends_on, program, model, effort, profile, objective, constraints, worktree_mode, gate, status, mission_id) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
            params![
                p.id, position as i64, s.step_id, serde_json::to_string(&s.depends_on).map_err(unavailable)?, s.program, s.model, s.effort, s.profile, s.objective,
                serde_json::to_string(&s.constraints).map_err(unavailable)?, s.worktree_mode.as_str(), s.gate.as_str(), s.status.as_str(), s.mission_id,
            ],
        ).map_err(unavailable)?;
    }
    Ok(())
}

/// The cause of a pause is kept beside the pipeline; none is kept for a pipeline that is not paused.
fn store_cause(tx: &Transaction, p: &MissionPipeline) -> Result<(), String> {
    match (&p.pause_cause, p.status) {
        (Some(cause), PipelineStatus::Paused) => tx.execute(
            "INSERT INTO pipeline_pause_causes (pipeline_id, cause) VALUES (?1, ?2) ON CONFLICT(pipeline_id) DO UPDATE SET cause = excluded.cause",
            params![p.id, cause.encode()],
        ),
        _ => tx.execute("DELETE FROM pipeline_pause_causes WHERE pipeline_id = ?1", [&p.id]),
    }.map(|_| ()).map_err(unavailable)
}

/// Deletes the finished pipelines beyond the newest `KEEP_FINISHED`, steps included.
fn prune(tx: &Transaction) -> Result<(), String> {
    let old = "SELECT id FROM pipelines WHERE status IN ('completed','failed','cancelled') ORDER BY created_ms DESC, id DESC LIMIT -1 OFFSET ?1";
    tx.execute(&format!("DELETE FROM pipeline_steps WHERE pipeline_id IN ({old})"), [KEEP_FINISHED as i64]).map_err(unavailable)?;
    tx.execute(&format!("DELETE FROM pipelines WHERE id IN ({old})"), [KEEP_FINISHED as i64]).map_err(unavailable)?;
    Ok(())
}

impl Memory {
    /// Stores a new, validated pipeline, audited in the same step. A refused one changes nothing, audit included.
    pub fn pipeline_create(&self, p: &MissionPipeline, origin: &str, now_ms: u64) -> Result<(), String> {
        pl::validate(p)?;
        if p.id.is_empty() || p.id.chars().count() > MAX_ID_CHARS || p.id.chars().any(char::is_control) { return Err("el id del pipeline no es válido".to_owned()); }
        let mut conn = self.conn.lock().map_err(unavailable)?;
        let tx = conn.transaction().map_err(unavailable)?;
        let exists: Option<i64> = tx.query_row("SELECT 1 FROM pipelines WHERE id = ?1", [&p.id], |r| r.get(0)).optional().map_err(unavailable)?;
        if exists.is_some() { return Err(EXISTS.to_owned()); }
        audit(&tx, "pipeline_create", p, origin, None, now_ms)?;
        tx.execute(
            "INSERT INTO pipelines (id, repo, base_branch, status, created_ms, updated_ms, pause_reason) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![p.id, p.repo, p.base_branch, p.status.as_str(), p.created_ms as i64, now_ms as i64, p.pause_reason],
        ).map_err(unavailable)?;
        insert_steps(&tx, p)?;
        store_cause(&tx, p)?;
        prune(&tx)?;
        tx.commit().map_err(unavailable)
    }

    /// Saves the state of a stored pipeline (its status, pause reason and each step's status and mission), audited in
    /// the same step. The graph itself never changes; a final pipeline never changes again.
    pub fn pipeline_update(&self, p: &MissionPipeline, origin: &str, now_ms: u64) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(unavailable)?;
        let tx = conn.transaction().map_err(unavailable)?;
        save_state(&tx, p, "pipeline_update", origin, now_ms)?;
        prune(&tx)?;
        tx.commit().map_err(unavailable)
    }

    /// Cancels a stored pipeline that is not final (pending steps are skipped), audited in the same step.
    pub fn pipeline_cancel(&self, id: &str, origin: &str, now_ms: u64) -> Result<MissionPipeline, String> {
        let mut conn = self.conn.lock().map_err(unavailable)?;
        let mut p = load_in(&conn, id)?.ok_or_else(|| NOT_FOUND.to_owned())?;
        pl::cancel(&mut p)?;
        let tx = conn.transaction().map_err(unavailable)?;
        save_state(&tx, &p, "pipeline_cancel", origin, now_ms)?;
        prune(&tx)?;
        tx.commit().map_err(unavailable)?;
        Ok(p)
    }

    pub fn pipeline_load(&self, id: &str) -> Result<Option<MissionPipeline>, String> {
        let conn = self.conn.lock().map_err(unavailable)?;
        load_in(&conn, id)
    }

    /// Pipelines that are not final, oldest first.
    pub fn pipelines_active(&self) -> Result<Vec<MissionPipeline>, String> {
        let conn = self.conn.lock().map_err(unavailable)?;
        let ids: Vec<String> = {
            let mut stmt = conn.prepare("SELECT id FROM pipelines WHERE status IN ('pending_approval','running','paused') ORDER BY created_ms, id").map_err(unavailable)?;
            let rows = stmt.query_map([], |r| r.get(0)).map_err(unavailable)?;
            rows.collect::<Result<_, _>>().map_err(unavailable)?
        };
        ids.iter().filter_map(|id| load_in(&conn, id).transpose()).collect()
    }

    /// The newest finished (completed, failed or cancelled) pipelines, newest first, at most `limit`.
    pub fn pipelines_finished(&self, limit: usize) -> Result<Vec<MissionPipeline>, String> {
        let conn = self.conn.lock().map_err(unavailable)?;
        let ids: Vec<String> = {
            let mut stmt = conn.prepare("SELECT id FROM pipelines WHERE status IN ('completed','failed','cancelled') ORDER BY created_ms DESC, id DESC LIMIT ?1").map_err(unavailable)?;
            let rows = stmt.query_map([limit as i64], |r| r.get(0)).map_err(unavailable)?;
            rows.collect::<Result<_, _>>().map_err(unavailable)?
        };
        ids.iter().filter_map(|id| load_in(&conn, id).transpose()).collect()
    }

    /// After a restart: every pipeline that was running with a step in flight becomes `paused` (saved and audited).
    /// Nothing is launched or resumed; the caller gets the active pipelines and re-checks `pl::needs_recheck`.
    pub fn pipelines_recover_after_restart(&self, origin: &str, now_ms: u64) -> Result<Vec<MissionPipeline>, String> {
        let mut active = self.pipelines_active()?;
        for p in active.iter_mut() { if pl::pause_after_restart(p) { self.pipeline_update(p, origin, now_ms)?; } }
        Ok(active)
    }
}

fn save_state(tx: &Transaction, p: &MissionPipeline, kind: &str, origin: &str, now_ms: u64) -> Result<(), String> {
    let before: Option<String> = tx.query_row("SELECT status FROM pipelines WHERE id = ?1", [&p.id], |r| r.get(0)).optional().map_err(unavailable)?;
    let before = PipelineStatus::parse(&before.ok_or_else(|| NOT_FOUND.to_owned())?).ok_or_else(|| UNAVAILABLE.to_owned())?;
    if before.is_final() { return Err(FINISHED.to_owned()); }
    let stored: Vec<(String, String)> = {
        let mut stmt = tx.prepare("SELECT step_id, depends_on FROM pipeline_steps WHERE pipeline_id = ?1 ORDER BY position").map_err(unavailable)?;
        let rows = stmt.query_map([&p.id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(unavailable)?;
        rows.collect::<Result<_, _>>().map_err(unavailable)?
    };
    let given: Vec<(String, String)> = p.steps.iter().map(|s| Ok((s.step_id.clone(), serde_json::to_string(&s.depends_on).map_err(unavailable)?))).collect::<Result<_, String>>()?;
    if stored != given { return Err(RESHAPED.to_owned()); }
    let before_steps: Vec<(String, String)> = {
        let mut stmt = tx.prepare("SELECT step_id, status FROM pipeline_steps WHERE pipeline_id = ?1").map_err(unavailable)?;
        let rows = stmt.query_map([&p.id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(unavailable)?;
        rows.collect::<Result<_, _>>().map_err(unavailable)?
    };
    for s in &p.steps {
        let was = before_steps.iter().find(|(id, _)| *id == s.step_id).and_then(|(_, st)| StepStatus::parse(st)).ok_or_else(|| UNAVAILABLE.to_owned())?;
        let regressed = match was {
            StepStatus::Done | StepStatus::Skipped => s.status != was,
            StepStatus::Running | StepStatus::WaitingGate => s.status == StepStatus::Pending,
            StepStatus::Pending | StepStatus::Failed => false,
        };
        if regressed { return Err(STEP_REGRESSION.to_owned()); }
    }
    if p.status == PipelineStatus::Completed && p.steps.iter().any(|s| s.status != StepStatus::Done) { return Err(COMPLETED_EARLY.to_owned()); }
    audit(tx, kind, p, origin, Some(before), now_ms)?;
    tx.execute("UPDATE pipelines SET status = ?2, pause_reason = ?3, updated_ms = ?4 WHERE id = ?1", params![p.id, p.status.as_str(), p.pause_reason, now_ms as i64]).map_err(unavailable)?;
    store_cause(tx, p)?;
    for s in &p.steps {
        tx.execute("UPDATE pipeline_steps SET status = ?3, mission_id = ?4 WHERE pipeline_id = ?1 AND step_id = ?2", params![p.id, s.step_id, s.status.as_str(), s.mission_id]).map_err(unavailable)?;
    }
    Ok(())
}
