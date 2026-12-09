//! What each mission AETHER launched was asked and why, recorded at the launch (handoff dc46ac).
//!
//! A mission launched with a handoff is typed only «Lee primero el handoff: <ruta>»; the handoff file lies outside the
//! working roots and is never read back. So the objective and its reason are kept here, with the worktree and branch
//! that tie a session to the mission, for as long as the row lasts (the newest `MAX_MISSIONS`), across restarts of
//! AETHER. The caller passes text that is already redacted and bounded; no handoff path is stored.
use super::*;

/// Missions kept: the newest ones, more than any view names at once.
pub(crate) const MAX_MISSIONS: usize = 64;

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

impl Memory {
    /// Records a launched mission. A mission id already recorded keeps its first row; the oldest rows past
    /// `MAX_MISSIONS` go in the same step.
    pub fn mission_brief_save(&self, brief: &MissionBrief) -> Result<(), String> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT OR IGNORE INTO aether_mission_briefs (mission_id, created_at, slug, branch, worktree, objective, why) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![brief.id, brief.created_ms as i64, brief.slug, brief.branch, brief.worktree, brief.objective, brief.why],
        ).map_err(|e| e.to_string())?;
        tx.execute(
            "DELETE FROM aether_mission_briefs WHERE mission_id NOT IN (SELECT mission_id FROM aether_mission_briefs ORDER BY created_at DESC, mission_id DESC LIMIT ?1)",
            params![MAX_MISSIONS as i64],
        ).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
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
        stmt.query_map(params![MAX_MISSIONS as i64], |r| Ok(MissionBrief {
            id: r.get(0)?, created_ms: r.get::<_, i64>(1)?.max(0) as u64, slug: r.get(2)?, branch: r.get(3)?,
            worktree: r.get(4)?, objective: r.get(5)?, why: r.get(6)?,
        })).map(|rows| rows.flatten().collect()).unwrap_or_default()
    }
}

/// `(mission_id, worktree)` of every recorded mission, newest first: the cheap read for resolving a folder to a mission
/// (no objective or why text). An unreadable store is no rows.
pub(super) fn mission_trees(conn: &Connection) -> Vec<(String, String)> {
    let Ok(mut stmt) = conn.prepare("SELECT mission_id, worktree FROM aether_mission_briefs ORDER BY created_at DESC, mission_id DESC LIMIT ?1") else { return Vec::new() };
    stmt.query_map(params![MAX_MISSIONS as i64], |r| Ok((r.get(0)?, r.get(1)?))).map(|rows| rows.flatten().collect()).unwrap_or_default()
}
