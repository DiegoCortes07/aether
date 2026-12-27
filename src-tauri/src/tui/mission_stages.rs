//! Display-only roster projection. Reopening the UI can refresh a checkpoint
//! but never deliver a prompt, announce completion or act on a worktree.
use super::{radar::host_row_id, roster::Stage};
use crate::aether::{agents::handoff_mission, mission_card::Phase};
use crate::assistant::{self, norm, SessionRow};
use crate::model::{AgentEvent, Kind};
use crate::persistence::{missions::{MissionStage, StageUpdates}, MissionBrief};
use crate::terminal::protocol::SessionInfo;
use std::collections::HashMap;

#[derive(Default, PartialEq, Eq)]
pub(super) struct Sources {
    pub(super) live: Vec<(String, Option<Stage>)>,
    pub(super) saved: Vec<MissionStage>,
}

fn just_launched(s: &SessionInfo, brief: &MissionBrief) -> bool {
    // The launch returns the host id before AETHER records the brief.
    s.started_ms != 0 && brief.created_ms.checked_sub(s.started_ms).is_some_and(|age| age <= 30_000)
}

impl Sources {
    /// Called on a board rebuild, not on every paint. Index linked streams
    /// once for both live and recovered cards.
    pub(super) fn project(&self, hosted: &[SessionInfo], briefs: &[MissionBrief],
        events: &[AgentEvent], rows: &[SessionRow], recorder: Option<(&StageUpdates, u64)>) -> Vec<(String, Stage)> {
        if hosted.is_empty() || (briefs.is_empty() && self.live.is_empty()) { return vec![]; }
        let mut streams: HashMap<&str, Vec<&AgentEvent>> = hosted.iter()
            .filter_map(|s| s.linked_session_id.as_deref().map(|id| (id, Vec::new()))).collect();
        if !streams.is_empty() {
            for e in events {
                if let Some(stream) = streams.get_mut(e.session_id.as_str()) {
                    if assistant::in_session_actor_ref(e).is_none() && !assistant::pi_metadata(e) {
                        stream.push(e);
                    }
                }
            }
        }
        let mut targets = HashMap::new();
        let mut terminals = HashMap::new();
        for s in hosted {
            let (total, live) = targets.entry(host_row_id(s)).or_insert((0usize, 0usize));
            *total += 1;
            if s.alive { *live += 1; }
            *terminals.entry(s.id.as_str()).or_insert(0usize) += 1;
        }
        hosted.iter().filter_map(|s| {
            let target = host_row_id(s);
            // A resumed session can leave an exited terminal in the host list.
            // Never choose between two live owners, or duplicate terminal IDs.
            let (total, live) = targets[&target];
            if s.id.is_empty() || (total != 1 && !(s.alive && live == 1)) || terminals[s.id.as_str()] != 1 {
                return None;
            }
            let row = rows.iter().find(|r| r.id == target);
            if row.is_some_and(|r| r.parent.is_some() || r.spawned) { return None; }
            let mut stream = streams.remove(target.as_str()).unwrap_or_default();
            stream.retain(|e| e.ts >= s.started_ms);
            stream.sort_by_key(|e| e.ts);
            let handoff = stream.iter().rev().filter(|e| e.kind == Kind::Prompt)
                .find_map(|e| e.text.as_deref().or(e.detail.as_deref()).and_then(handoff_mission));
            let bound = self.bound(s, hosted, briefs, handoff);
            let completed = |brief: &MissionBrief| {
                !s.exit_code.is_some_and(|code| code != 0) && finished(row, rows, brief.created_ms, &stream)
            };
            // Prefer the actual watcher in this chat, including its refusal
            // to choose between two cards for the same terminal.
            if let Some((_, stage)) = self.live.iter().find(|(id, _)| id == &s.id) {
                // A live ambiguity is deliberate, and an actually-ready mission
                // remains ready for integration rather than becoming a work-only completion.
                let Some(stage) = *stage else { return None };
                if self.saved.iter().any(|p| p.hosted == s.id) && bound.is_none() { return None; }
                if stage.reached < stage.all && bound.is_some_and(|(brief, _)| completed(brief)) {
                    return Some((target, Stage::finished(false)));
                }
                return Some((target, stage));
            }
            let (brief, saved) = bound?;
            if completed(brief) { return Some((target, Stage::finished(true))); }
            if !s.alive || s.exit_code.is_some() { return None; }
            let (phase, at) = saved.map_or((Phase::Started, brief.created_ms), |p| (p.phase, p.observed_ms));
            // A closed transcript cannot advance a stage, nor does it prove
            // the hosting process exited. Keep the last known checkpoint.
            let (current, evidence) = phase.recovered(at, row.filter(|r| !r.ended), &stream);
            if let (Some((updates, now)), Some(ts)) = (recorder, evidence) {
                // An older launch can earn its first durable checkpoint only
                // from the exact handoff in the linked post-launch stream.
                // A title match alone remains a transient display hint.
                let legacy = (saved.is_none() && handoff == Some(brief.id.as_str())).then(|| MissionStage {
                    id: brief.id.clone(), created_ms: brief.created_ms, hosted: s.id.clone(),
                    program: s.program.clone(), host_started_ms: None, phase, observed_ms: at,
                });
                if let Some(prev) = saved.or(legacy.as_ref()).filter(|_| ts <= now) {
                    updates.observe(prev, s.started_ms, current, ts);
                }
            }
            Some((target, Stage::from_phase(current, true)))
        }).collect()
    }

    pub(super) fn bound<'a>(&'a self, s: &SessionInfo, hosted: &[SessionInfo], briefs: &'a [MissionBrief],
        handoff: Option<&str>) -> Option<(&'a MissionBrief, Option<&'a MissionStage>)> {
        let cwd = norm(&s.cwd);
        if cwd.is_empty() { return None; }
        let mut saved = self.saved.iter().filter(|stage| stage.hosted == s.id);
        if let Some(stage) = saved.next() {
            if saved.next().is_some() || stage.program != s.program || handoff.is_some_and(|id| id != stage.id) {
                return None;
            }
            let brief = briefs.iter().find(|b| b.id == stage.id && b.created_ms == stage.created_ms)?;
            let same_start = stage.host_started_ms.map_or_else(|| just_launched(s, brief), |ts| ts == s.started_ms);
            return (same_start && norm(&brief.worktree) == cwd).then_some((brief, Some(stage)));
        }
        // Pre-checkpoint builds: a linked handoff identifies a mission. If
        // capture was off, require the assistant's spawn title, its actual
        // launch interval and a dedicated worktree, never just a shared cwd.
        let mut legacy = briefs.iter().filter(|b| just_launched(s, b) && norm(&b.worktree) == cwd
            && !self.saved.iter().any(|p| p.id == b.id)
            && match handoff {
                Some(id) => id == b.id,
                None => s.title == "Asistente" && !b.branch.is_empty() && b.branch.ends_with(&format!("-{}", b.id)),
            });
        let brief = legacy.next()?;
        if hosted.iter().any(|other| other.id != s.id && other.alive && just_launched(other, brief)
            && norm(&other.cwd) == cwd) { return None; }
        legacy.next().is_none().then_some((brief, None))
    }
}

/// A row is complete only when its latest mission activity is a valid task declaration.
/// Questions and interrupted turns have their own signals; a later prompt invalidates the declaration.
fn finished(row: Option<&SessionRow>, rows: &[SessionRow], after: u64, stream: &[&AgentEvent]) -> bool {
    let Some(row) = row.filter(|row| row.open_tools.is_empty()
        && !matches!(row.state, "waiting-permission" | "waiting-answer" | "interrupted")) else { return false };
    // Older failures can be recovered. Only a *later* interruption or new work revokes a report.
    let Some(latest) = stream.iter().rev().take_while(|e| e.ts >= after).find(|e| {
        match e.kind {
            Kind::Observation | Kind::SessionStart => false,
            Kind::SessionEnd | Kind::TurnEnd => e.asks || e.detail.as_deref() == Some(crate::model::TURN_ABORTED)
                || e.status.is_some_and(|status| status != crate::model::Status::Ok),
            _ => true,
        }
    }) else { return false };
    if latest.ts > row.last_ts || !latest.declares_roster_work_done()
        || assistant::waits::pending_sorted(stream, row.last_ts).any() {
        return false;
    }
    !rows.iter().any(|child| child.parent.as_deref() == Some(row.id.as_str()) && !child.ended
        && matches!(child.state, "working" | "running-tool" | "waiting-permission" | "waiting-answer" | "interrupted"))
}

#[cfg(test)]
mod tests;
