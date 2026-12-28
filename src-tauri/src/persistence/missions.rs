//! What each mission AETHER launched was asked and why, recorded at the launch (handoff dc46ac).
//!
//! A mission launched with a handoff is typed only «Lee primero el handoff: <ruta>»; the handoff file lies outside the
//! working roots and is never read back. So the objective and its reason are kept here, with the worktree and branch
//! that tie a session to the mission, for as long as the row lasts (the newest `MAX_MISSIONS`), across restarts of
//! AETHER. The caller passes text that is already redacted and bounded; no handoff path is stored.
use super::*;
use crate::aether::mission_card::Phase;

/// Missions kept: the newest ones, more than any view names at once.
pub(crate) const MAX_MISSIONS: usize = 64;
/// Comparison groups kept: bounded independently from the mission summaries that make them visible.
pub(crate) const MAX_MISSION_COMPARISONS: usize = 64;
const MAX_COMPARISON_ID_CHARS: usize = 128;
const MAX_COMPARISON_MODEL_CHARS: usize = 256;
const MAX_COMPARISON_ACCEPTANCE_CHARS: usize = 16_384;
const MAX_COMPARISON_BASE_CHARS: usize = 128;

/// One launched mission, as AETHER recorded it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissionBrief {
    /// Six hex digits: the mission id, which also names its handoff file.
    pub id: String,
    pub created_ms: u64,
    pub slug: String,
    pub branch: String,
    /// The mission's own folder, where its agent works.
    pub worktree: String,
    /// What it was asked: the handoff's objective, else the task typed to the agent. Empty: launched without a task.
    pub objective: String,
    /// Why: the handoff's context. `None` for a task typed straight to the agent, which carries no reason of its own.
    pub why: Option<String>,
}

#[derive(Debug)]
pub(crate) enum MissionReserveError {
    DuplicateId,
    Store(String),
}

/// Last observed stage, solely for the roster. This is not a delivery track,
/// permission, verification receipt or authority to act on a terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MissionStage {
    pub id: String,
    pub created_ms: u64,
    pub hosted: String,
    pub program: String,
    pub host_started_ms: Option<u64>,
    pub phase: Phase,
    pub observed_ms: u64,
}

/// Coalesce the latest transition per recovered launch. The roster only
/// queues metadata; the existing discovery thread owns the disk writes.
#[derive(Clone, Default)]
pub(crate) struct StageUpdates(std::sync::Arc<std::sync::Mutex<Vec<MissionStage>>>, std::sync::Arc<std::sync::atomic::AtomicU64>);

impl StageUpdates {
    pub(crate) fn revision(&self) -> u64 { self.1.load(std::sync::atomic::Ordering::Acquire) }
    pub(crate) fn observe(&self, saved: &MissionStage, start: u64, phase: Phase, at: u64) {
        if start == 0 || saved.host_started_ms.is_some_and(|known| known != start) || at <= saved.observed_ms { return; }
        let mut pending = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prev) = pending.iter_mut().find(|p| p.id == saved.id && p.created_ms == saved.created_ms
            && p.hosted == saved.hosted && p.host_started_ms == Some(start)) {
            // A short check can both start and finish between two flushes.
            if at >= prev.observed_ms { prev.phase = phase; prev.observed_ms = at; }
        } else if phase != saved.phase || saved.host_started_ms.is_none() {
            if pending.len() == MAX_MISSIONS { pending.remove(0); }
            pending.push(MissionStage { host_started_ms: Some(start), phase, observed_ms: at, ..saved.clone() });
        }
    }

    pub(crate) fn flush(&self, memory: &Memory) {
        // Never hold the queue lock across SQLite. Leave failed or superseded
        // observations in the bounded queue for the next discovery pass.
        let batch = self.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
        for stage in batch {
            if memory.mission_stage_save(&stage).is_ok() {
                self.0.lock().unwrap_or_else(|e| e.into_inner()).retain(|p| p != &stage);
                self.1.fetch_add(1, std::sync::atomic::Ordering::Release);
            }
        }
    }
}

fn stage_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Launched => "launched", Phase::Started => "started", Phase::Working => "working",
        Phase::Verifying => "verifying", Phase::Ready => "ready",
    }
}

fn stage_from(name: &str) -> Option<Phase> {
    [Phase::Launched, Phase::Started, Phase::Working, Phase::Verifying, Phase::Ready]
        .into_iter().find(|phase| stage_name(*phase) == name)
}

/// Explicitly reserved pair of missions comparing the same assignment. `ids[0]` is the stable group key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MissionComparison {
    pub ids: [String; 2],
    pub models: [String; 2],
    pub acceptance: String,
    /// The shared base commit hash captured before either mission was dispatched.
    pub base: String,
}

impl Memory {
    /// Reserves a comparison before dispatch. Mission ids are globally unique across retained briefs and pairs.
    pub(crate) fn reserve_comparison(&self, pair: &MissionComparison) -> Result<(), String> {
        for id in &pair.ids {
            if id.trim().is_empty() || id.chars().count() > MAX_COMPARISON_ID_CHARS {
                return Err("invalid comparison mission id".into());
            }
        }
        if pair.ids[0] == pair.ids[1] { return Err("comparison needs two distinct mission ids".into()); }
        if pair.models.iter().any(|model| model.trim().is_empty() || model.chars().count() > MAX_COMPARISON_MODEL_CHARS) {
            return Err("invalid comparison model".into());
        }
        if pair.acceptance.chars().count() > MAX_COMPARISON_ACCEPTANCE_CHARS {
            return Err("invalid comparison acceptance criteria".into());
        }
        if pair.base.trim().is_empty() || pair.base.chars().count() > MAX_COMPARISON_BASE_CHARS {
            return Err("invalid comparison base commit".into());
        }

        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let used: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM aether_mission_briefs WHERE mission_id IN (?1, ?2))
             OR EXISTS(SELECT 1 FROM aether_mission_comparisons WHERE mission_a IN (?1, ?2) OR mission_b IN (?1, ?2))",
            params![pair.ids[0], pair.ids[1]], |r| r.get(0),
        ).map_err(|e| e.to_string())?;
        if used { return Err("comparison mission id is already reserved".into()); }
        let created = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?.as_millis().min(i64::MAX as u128) as i64;
        tx.execute(
            "INSERT INTO aether_mission_comparisons (comparison_id, mission_a, mission_b, model_a, model_b, acceptance, base, created_at)
             VALUES (?1, ?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![pair.ids[0], pair.ids[1], pair.models[0], pair.models[1], pair.acceptance, pair.base, created],
        ).map_err(|e| e.to_string())?;
        tx.execute(
            "DELETE FROM aether_mission_comparisons WHERE comparison_id NOT IN
             (SELECT comparison_id FROM aether_mission_comparisons ORDER BY created_at DESC, comparison_id DESC LIMIT ?1)",
            params![MAX_MISSION_COMPARISONS as i64],
        ).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// Explicit comparison reservations with at least one corresponding retained successful mission brief.
    pub(crate) fn mission_comparisons(&self) -> Vec<MissionComparison> {
        let conn = self.conn.lock().unwrap();
        let Ok(mut stmt) = conn.prepare(
            "SELECT c.mission_a, c.mission_b, c.model_a, c.model_b, c.acceptance, c.base
             FROM aether_mission_comparisons c
             WHERE EXISTS (SELECT 1 FROM aether_mission_briefs b WHERE b.mission_id IN (c.mission_a, c.mission_b))
             ORDER BY c.created_at DESC, c.comparison_id DESC LIMIT ?1",
        ) else { return Vec::new() };
        stmt.query_map(params![MAX_MISSION_COMPARISONS as i64], |r| Ok(MissionComparison {
            ids: [r.get(0)?, r.get(1)?], models: [r.get(2)?, r.get(3)?], acceptance: r.get(4)?, base: r.get(5)?,
        })).map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// Reserves a mission intent before launch. An id already recorded keeps its first row; the oldest rows past
    /// `MAX_MISSIONS` go in the same step.
    pub fn mission_brief_save(&self, brief: &MissionBrief) -> Result<(), String> {
        self.save_mission(brief, None, false).map(|_| ())
    }

    /// Reserves a fresh mission id before launch. Unlike the legacy idempotent
    /// brief save, a collision refuses launch instead of reusing an old intent.
    pub(crate) fn mission_reserve(&self, brief: &MissionBrief) -> Result<(), MissionReserveError> {
        if self.save_mission(brief, None, true).map_err(MissionReserveError::Store)? {
            Ok(())
        } else {
            Err(MissionReserveError::DuplicateId)
        }
    }

    pub(crate) fn mission_launch_save(&self, brief: &MissionBrief, hosted: &str, program: &str) -> Result<(), String> {
        self.save_mission(brief, Some((hosted, program)), false).map(|_| ())
    }

    fn save_mission(&self, brief: &MissionBrief, launch: Option<(&str, &str)>, exclusive: bool) -> Result<bool, String> {
        let mut conn = self.conn.lock().map_err(|_| "registro de misiones no disponible")?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let inserted = tx.execute(
            "INSERT INTO aether_mission_briefs (mission_id, created_at, slug, branch, worktree, objective, why)
                VALUES (?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(mission_id) DO NOTHING",
            params![brief.id, brief.created_ms as i64, brief.slug, brief.branch, brief.worktree, brief.objective, brief.why],
        ).map_err(|e| e.to_string())?;
        if exclusive && inserted != 1 { return Ok(false); }
        // The brief can have been reserved before spawn. A launch is not an
        // observation of host_started_at: only the PTY watcher can supply it.
        if let Some((hosted, program)) = launch.filter(|(id, _)| !id.is_empty()) {
            tx.execute(
                "INSERT INTO aether_mission_stages (mission_id, created_at, hosted_id, program, phase, observed_at)
                 SELECT mission_id, created_at, ?3, ?4, ?5, ?2 FROM aether_mission_briefs
                 WHERE mission_id=?1 AND created_at=?2 ON CONFLICT(mission_id) DO NOTHING",
                params![brief.id, brief.created_ms as i64, hosted, program, stage_name(Phase::Launched)],
            ).map_err(|e| e.to_string())?;
        }
        tx.execute(
            "DELETE FROM aether_mission_briefs WHERE mission_id NOT IN (SELECT mission_id FROM aether_mission_briefs ORDER BY created_at DESC, mission_id DESC LIMIT ?1)",
            params![MAX_MISSIONS as i64],
        ).map_err(|e| e.to_string())?;
        if exclusive && !tx.query_row("SELECT EXISTS(SELECT 1 FROM aether_mission_briefs WHERE mission_id=?1)",
            [&brief.id], |row| row.get::<_, bool>(0)).map_err(|e| e.to_string())? {
            return Err("no se pudo conservar la reserva; revisa el reloj del equipo".into());
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(true)
    }

    /// Only an existing brief can acquire a checkpoint (including a live
    /// pre-checkpoint handoff). Recheck identity and age in the same write:
    /// a delayed sample must not resurrect a cleared or rebound launch.
    pub(crate) fn mission_stage_save(&self, stage: &MissionStage) -> Result<(), String> {
        let Some(start) = stage.host_started_ms.filter(|&ts| ts != 0) else { return Ok(()) };
        self.conn.lock().unwrap().execute(
            "INSERT INTO aether_mission_stages (mission_id, created_at, hosted_id, program, host_started_at, phase, observed_at)
             SELECT mission_id, created_at, ?3, ?4, ?5, ?6, ?7 FROM aether_mission_briefs
             WHERE mission_id=?1 AND created_at=?2 AND created_at<=?7
             ON CONFLICT(mission_id) DO UPDATE SET
               host_started_at=excluded.host_started_at, phase=excluded.phase, observed_at=excluded.observed_at
             WHERE created_at=excluded.created_at AND hosted_id=excluded.hosted_id AND program=excluded.program
               AND (host_started_at IS NULL OR host_started_at=excluded.host_started_at) AND observed_at<=excluded.observed_at",
            params![stage.id, stage.created_ms as i64, stage.hosted, stage.program,
                start as i64, stage_name(stage.phase), stage.observed_ms as i64],
        ).map(|_| ()).map_err(|e| e.to_string())
    }

    /// A confirmed resume changes the host, not the mission. Only the old launch can
    /// hand off its display checkpoint; never insert a missing row or transfer readiness.
    pub(crate) fn mission_stage_rebind(&self, old: &str, old_start: u64, stage: &MissionStage) -> Result<bool, String> {
        let Some(start) = stage.host_started_ms else { return Ok(false) };
        if old.is_empty() || stage.hosted.is_empty() || stage.hosted == old || old_start == 0
            || start <= old_start || start < stage.created_ms || start > stage.observed_ms {
            return Ok(false);
        }
        self.conn.lock().unwrap().execute(
            "UPDATE aether_mission_stages SET hosted_id=?5, host_started_at=?6, phase=?7, observed_at=?8
             WHERE mission_id=?1 AND created_at=?2 AND hosted_id=?3 AND program=?4
               AND (host_started_at=?9 OR (host_started_at IS NULL AND created_at BETWEEN ?9 AND ?9+30000))
               AND observed_at<=?8
               AND NOT EXISTS (SELECT 1 FROM aether_mission_stages WHERE hosted_id=?5)",
            params![stage.id, stage.created_ms as i64, old, stage.program, stage.hosted, start as i64,
                stage_name(Phase::Started), stage.observed_ms as i64, old_start as i64],
        ).map(|changed| changed == 1).map_err(|e| e.to_string())
    }

    /// Confirmed exchanges for this mission only. Other activity must not crowd them out.
    pub(crate) fn confirmed_questions(&self, mission: &str) -> Vec<(u64, String)> {
        let conn = self.conn.lock().unwrap();
        let Ok(mut stmt) = conn.prepare("SELECT timestamp, payload FROM action_audit_log
            WHERE action_kind = 'ask_mission_agent' AND approved_by_user = 1 AND execution_status = 'ok'
            AND CASE WHEN json_valid(payload) THEN json_extract(payload, '$.mission') END = ?1
            ORDER BY timestamp DESC, id LIMIT 6") else { return Vec::new() };
        stmt.query_map([mission], |r| Ok((r.get::<_, i64>(0)?.max(0) as u64, r.get(1)?)))
            .map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// Every recorded mission, newest first. An unreadable store is no rows, which the views say as «sin datos».
    pub fn mission_briefs(&self) -> Vec<MissionBrief> {
        let conn = self.conn.lock().unwrap();
        let Ok(mut stmt) = conn.prepare(
            "SELECT mission_id, created_at, slug, branch, worktree, objective, why FROM aether_mission_briefs ORDER BY created_at DESC, mission_id DESC LIMIT ?1",
        ) else { return Vec::new() };
        stmt.query_map(params![MAX_MISSIONS as i64], read_brief)
            .map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// Identity-only read for callers which must distinguish a failed read
    /// from an empty roster. Missing checkpoints stay visible as bare briefs.
    /// This evidence never grants permission to write to a terminal.
    pub(crate) fn mission_owners(&self) -> rusqlite::Result<(Vec<MissionBrief>, Vec<MissionStage>)> {
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let mut stmt = conn.prepare(
            "SELECT b.mission_id, b.created_at, b.slug, b.branch, b.worktree, '', NULL,
                    s.hosted_id, s.program, s.host_started_at, s.phase, s.observed_at
             FROM aether_mission_briefs b LEFT JOIN aether_mission_stages s
             ON s.mission_id=b.mission_id AND s.created_at=b.created_at
             ORDER BY b.created_at DESC, b.mission_id DESC LIMIT ?1",
        )?;
        let mut rows = stmt.query(params![MAX_MISSIONS as i64 + 1])?;
        let mut briefs = Vec::new();
        let mut stages = Vec::new();
        while let Some(row) = rows.next()? {
            if briefs.len() == MAX_MISSIONS { return Err(rusqlite::Error::InvalidQuery); }
            let brief = read_brief(row)?;
            if row.get::<_, Option<String>>(7)?.is_some() {
                stages.push(read_stage(row, &brief).ok_or(rusqlite::Error::InvalidQuery)?);
            }
            briefs.push(brief);
        }
        Ok((briefs, stages))
    }

    /// One snapshot, including pre-checkpoint briefs, instead of a second
    /// round trip per UI refresh or a read per agent.
    pub(crate) fn mission_roster(&self) -> (Vec<MissionBrief>, Vec<MissionStage>) {
        let conn = self.conn.lock().unwrap();
        let Ok(mut stmt) = conn.prepare(
            "SELECT b.mission_id, b.created_at, b.slug, b.branch, b.worktree, b.objective, b.why,
                    s.hosted_id, s.program, s.host_started_at, s.phase, s.observed_at
             FROM aether_mission_briefs b LEFT JOIN aether_mission_stages s
             ON s.mission_id=b.mission_id AND s.created_at=b.created_at
             ORDER BY b.created_at DESC, b.mission_id DESC LIMIT ?1",
        ) else { return Default::default() };
        let Ok(mut rows) = stmt.query(params![MAX_MISSIONS as i64]) else { return Default::default() };
        let mut briefs = Vec::new();
        let mut stages = Vec::new();
        while let Ok(Some(r)) = rows.next() {
            let Ok(brief) = read_brief(r) else { continue };
            if let Some(stage) = read_stage(r, &brief) { stages.push(stage); }
            briefs.push(brief);
        }
        (briefs, stages)
    }
}

fn read_brief(r: &rusqlite::Row<'_>) -> rusqlite::Result<MissionBrief> {
    Ok(MissionBrief {
        id: r.get(0)?, created_ms: r.get::<_, i64>(1)?.max(0) as u64, slug: r.get(2)?, branch: r.get(3)?,
        worktree: r.get(4)?, objective: r.get(5)?, why: r.get(6)?,
    })
}

fn read_stage(r: &rusqlite::Row<'_>, brief: &MissionBrief) -> Option<MissionStage> {
    let name: String = r.get(10).ok()?;
    Some(MissionStage {
        id: brief.id.clone(), created_ms: brief.created_ms, hosted: r.get(7).ok()?, program: r.get(8).ok()?,
        host_started_ms: r.get::<_, Option<i64>>(9).ok()?.map(|ts| ts.max(0) as u64),
        phase: stage_from(&name)?, observed_ms: r.get::<_, i64>(11).ok()?.max(0) as u64,
    })
}

/// `(mission_id, worktree)` of every recorded mission, newest first: the cheap read for resolving a folder to a mission
/// (no objective or why text). An unreadable store is no rows.
pub(super) fn mission_trees(conn: &Connection) -> Vec<(String, String)> {
    let Ok(mut stmt) = conn.prepare("SELECT mission_id, worktree FROM aether_mission_briefs ORDER BY created_at DESC, mission_id DESC LIMIT ?1") else { return Vec::new() };
    stmt.query_map(params![MAX_MISSIONS as i64], |r| Ok((r.get(0)?, r.get(1)?))).map(|rows| rows.flatten().collect()).unwrap_or_default()
}
