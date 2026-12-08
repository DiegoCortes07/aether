//! The critical events that are not monitor alerts: an explicit task completion and a quota nearly spent.
//! Pure: the clock is passed in as `now_ms`, nothing here touches a window or the OS.
use std::collections::{HashMap, HashSet};

use super::{Notice, NoticeKind};
use crate::model::{Agent, AgentEvent, Kind};
use crate::usage::PlanUsage;

/// An event older than this when it arrives is replayed history, never news.
pub const FRESH_MS: u64 = 60_000;
/// An unanswered question is relevant after this duration, even without file changes.
pub const RELEVANT_MS: u64 = 60_000;
pub const QUOTA_RED_PERCENT: f64 = 90.0;
/// A quota reading older than this is not acted on.
pub const QUOTA_FRESH_MS: u64 = 15 * 60_000;
const MAX_TURNS: usize = 500;

pub fn agent_key(a: Agent) -> &'static str {
    match a {
        Agent::Claude => "claude",
        Agent::Codex => "codex",
        Agent::Opencode => "opencode",
        Agent::Agy => "agy",
        Agent::Deepseek => "deepseek",
    }
}

#[derive(Default)]
struct Turn {
    open: bool,
    prompted_at: Option<u64>,
    modified_files: bool,
    last: u64,
    activity: u64,
    last_declaration: Option<u64>,
    completed_at: Option<u64>,
    asks: bool,
    background: bool,
    permissions: HashSet<String>,
    subagents: HashSet<String>,
    children: HashSet<String>,
}

#[derive(Default)]
pub struct TurnTracker {
    turns: HashMap<String, Turn>,
}

fn resumes(e: &AgentEvent) -> bool {
    matches!(e.kind, Kind::Prompt | Kind::ModelCall | Kind::Reasoning | Kind::Message | Kind::ToolStart | Kind::SubagentStart | Kind::PermissionRequest)
        && !e.declares_task_done()
}

fn child_work(e: &AgentEvent) -> bool {
    matches!(e.kind, Kind::SessionStart | Kind::Prompt | Kind::ModelCall | Kind::ToolStart | Kind::PermissionRequest)
}

pub(super) fn interrupted(e: &AgentEvent) -> bool {
    e.kind == Kind::TurnEnd && (e.asks || e.detail.as_deref() == Some(crate::model::TURN_ABORTED))
}

pub(super) fn resumed_session(e: &AgentEvent, now_ms: u64) -> Option<&str> {
    if now_ms.saturating_sub(e.ts) > FRESH_MS || e.actor.is_some() || e.actor_id.is_some() {
        return None;
    }
    if let Some(parent) = &e.parent_session_id {
        return child_work(e).then_some(parent.as_str());
    }
    (resumes(e) || interrupted(e)).then_some(e.session_id.as_str())
}

impl Turn {
    fn resume(&mut self, at: u64, interrupted: bool) {
        if self.completed_at.is_none_or(|ts| at > ts || interrupted && at == ts) {
            self.activity = self.activity.max(at);
            self.completed_at = None;
        }
    }
}

impl TurnTracker {
    /// Waits veto a declaration when it arrives. Clearing a wait never manufactures a completion.
    pub fn observe(&mut self, e: &AgentEvent, now_ms: u64) -> Option<Notice> {
        if now_ms.saturating_sub(e.ts) > FRESH_MS { return None; }
        let modifies_files = e.kind == Kind::ToolStart
            && e.tool.as_deref().is_some_and(|tool| crate::assistant::classify_file_tool(tool) == Some("modified"));
        if e.actor.is_some() || e.actor_id.is_some() {
            if modifies_files && e.parent_session_id.is_none() {
                if let Some(turn) = self.turns.get_mut(&e.session_id) {
                    if turn.prompted_at.is_some_and(|ts| e.ts >= ts) {
                        turn.modified_files = true;
                        turn.last = turn.last.max(e.ts);
                    }
                }
            }
            return None;
        }
        if let Some(parent) = &e.parent_session_id {
            if child_work(e) {
                let turn = self.turns.entry(parent.clone()).or_default();
                turn.resume(e.ts, false);
                turn.children.insert(e.session_id.clone());
                turn.last = turn.last.max(e.ts);
                self.evict_oldest();
            // A child can end a turn while waiting or paused. Only a session end proves it stopped.
            } else if e.kind == Kind::SessionEnd {
                if let Some(turn) = self.turns.get_mut(parent) { turn.children.remove(&e.session_id); }
            }
            return None;
        }
        let declares = e.declares_task_done();
        if !declares && !matches!(e.kind, Kind::Prompt | Kind::ModelCall | Kind::Reasoning | Kind::Message | Kind::TurnEnd | Kind::ToolStart | Kind::ToolEnd
            | Kind::SubagentStart | Kind::SubagentEnd | Kind::PermissionRequest | Kind::PermissionResolved | Kind::SessionEnd) {
            return None;
        }
        let turn = self.turns.entry(e.session_id.clone()).or_default();
        if e.ts < turn.activity || turn.completed_at.is_some_and(|ts| e.ts < ts) {
            return None;
        }
        turn.last = turn.last.max(e.ts);
        if resumes(e) || interrupted(e) { turn.resume(e.ts, interrupted(e)); }
        let id = e.call_id.as_deref().unwrap_or_default();
        let mut notice = None;
        match e.kind {
            Kind::Prompt => {
                turn.open = true;
                turn.prompted_at = Some(e.ts);
                turn.modified_files = false;
                turn.asks = false;
                turn.background = false;
                turn.permissions.clear();
            }
            Kind::ModelCall if !turn.open => {
                turn.open = true;
                turn.background = false;
            }
            Kind::Message if !declares => turn.asks = e.asks,
            Kind::ToolStart => {
                turn.modified_files |= modifies_files;
                turn.asks = e.tool.as_deref().is_some_and(crate::model::asks_with_tool);
                turn.background |= e.launches_background_process();
            }
            Kind::ToolEnd => {
                if e.call_id.is_some() { turn.permissions.remove(id); }
                if e.tool.as_deref().is_some_and(crate::model::asks_with_tool) { turn.asks = false; }
            }
            Kind::PermissionRequest => { turn.permissions.insert(id.to_owned()); }
            Kind::PermissionResolved => { turn.permissions.remove(id); }
            Kind::SubagentStart => { turn.subagents.insert(crate::model::normalize_agent_id(id)); }
            Kind::SubagentEnd => { turn.subagents.remove(&crate::model::normalize_agent_id(id)); }
            Kind::TurnEnd => {
                turn.open = false;
                turn.asks |= e.asks;
                let relevant = turn.prompted_at.take().is_some_and(|started| {
                    turn.modified_files || e.ts.saturating_sub(started) >= RELEVANT_MS
                });
                if relevant && turn.asks && e.detail.as_deref() != Some(crate::model::TURN_ABORTED) {
                    notice = Some(Notice::new(&format!("asks:{}:{}", e.session_id, e.ts), NoticeKind::Blocked, agent_key(e.agent), e.project.as_deref()));
                }
            }
            Kind::SessionEnd => {
                turn.open = false;
                turn.prompted_at = None;
                turn.asks = false;
                turn.background = false;
                turn.permissions.clear();
                turn.subagents.clear();
                turn.children.clear();
            }
            _ => {}
        }
        if declares && turn.last_declaration.map_or(true, |ts| e.ts > ts) {
            turn.last_declaration = Some(e.ts);
            if turn.completed_at.is_none() && !e.asks && !turn.asks && !turn.background && turn.permissions.is_empty()
                && turn.subagents.is_empty() && turn.children.is_empty() && e.detail.as_deref() != Some(crate::model::TURN_ABORTED) {
                turn.completed_at = Some(e.ts);
                notice = Some(Notice::new(&format!("finished:{}:{}", e.session_id, e.ts), NoticeKind::Finished, agent_key(e.agent), e.project.as_deref()));
            }
        }
        self.evict_oldest();
        notice
    }

    fn evict_oldest(&mut self) {
        while self.turns.len() > MAX_TURNS {
            let Some(oldest) = self.turns.iter().min_by_key(|(_, t)| t.last).map(|(k, _)| k.clone()) else { return };
            self.turns.remove(&oldest);
        }
    }

    /// Open turns being tracked.
    pub fn len(&self) -> usize { self.turns.values().filter(|turn| turn.open).count() }
}

/// Red notices for a quota snapshot: one per window at or over `QUOTA_RED_PERCENT`, only if the snapshot is fresh.
pub fn quota_notices(usage: &PlanUsage, now_ms: u64) -> Vec<Notice> {
    if now_ms.saturating_sub(usage.updated_ms) > QUOTA_FRESH_MS {
        return Vec::new();
    }
    let key = agent_key(usage.agent);
    usage
        .windows
        .iter()
        .filter(|w| w.used_percent.is_finite() && w.used_percent >= QUOTA_RED_PERCENT)
        // `updated_ms` is the arrival time, so it proves nothing about the window: one that has already reset is not nearly spent.
        .filter(|w| w.resets_at.map_or(true, |reset| reset > now_ms))
        .map(|w| Notice::new(&format!("quota:{key}:{}:{}", w.label, w.resets_at.unwrap_or(0)), NoticeKind::Red, key, None))
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Support { Yes, No, Unmeasured }

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Coverage {
    pub agent: &'static str,
    pub label: &'static str,
    pub blocked: bool,
    pub finished: bool,
    pub loops: Support,
    pub quota: bool,
}

pub fn coverage() -> Vec<Coverage> {
    vec![
        Coverage { agent: "claude", label: "Claude Code", blocked: true, finished: true, loops: Support::Yes, quota: true },
        Coverage { agent: "codex", label: "Codex", blocked: false, finished: true, loops: Support::Unmeasured, quota: true },
        Coverage { agent: "opencode", label: "OpenCode", blocked: false, finished: true, loops: Support::Unmeasured, quota: false },
        Coverage { agent: "agy", label: "Antigravity", blocked: false, finished: true, loops: Support::Unmeasured, quota: crate::agy_usage::ENABLED },
    ]
}

#[cfg(test)]
mod tests;
