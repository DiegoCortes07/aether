//! The critical events that are not monitor alerts: a finished turn worth looking at and a quota nearly spent.
//! Pure: the clock is passed in as `now_ms`, nothing here touches a window or the OS.
use std::collections::HashMap;

use super::{Notice, NoticeKind};
use crate::model::{Agent, AgentEvent, Kind};
use crate::usage::PlanUsage;

/// An event older than this when it arrives is replayed history, never news.
pub const FRESH_MS: u64 = 60_000;
/// A turn this long deserves a toast even without file changes.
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

/// An open turn: when it started, how many file changes it has seen, when it last moved and whether its last answer,
/// since its last tool, asked the user something.
struct Turn { started: u64, changes: u32, last: u64, asks: bool }

#[derive(Default)]
pub struct TurnTracker {
    turns: HashMap<String, Turn>,
}

impl TurnTracker {
    /// Follows the root turn of each session. A root turn that ends having changed files, or having run for
    /// `RELEVANT_MS`, gives a notice: `Finished`, or `Blocked` (it waits for your answer) when it ended asking the user.
    /// A turn the user interrupted finished nothing and gives none; replayed history and sub-agent or child-session turn
    /// ends give nothing either.
    pub fn observe(&mut self, e: &AgentEvent, now_ms: u64) -> Option<Notice> {
        if now_ms.saturating_sub(e.ts) > FRESH_MS {
            return None;
        }
        let from_root = e.actor.is_none() && e.actor_id.is_none() && e.parent_session_id.is_none();
        match e.kind {
            Kind::Prompt if from_root => {
                self.turns.insert(e.session_id.clone(), Turn { started: e.ts, changes: 0, last: e.ts, asks: false });
                self.evict_oldest();
                None
            }
            Kind::ToolStart if e.parent_session_id.is_none() => {
                let modifies = e.tool.as_deref().is_some_and(|t| crate::assistant::classify_file_tool(t) == Some("modified"));
                if let Some(turn) = self.turns.get_mut(&e.session_id) {
                    if modifies {
                        turn.changes += 1;
                        turn.last = e.ts;
                    }
                    if from_root { turn.asks = false; }
                }
                None
            }
            Kind::Message if from_root => {
                if let Some(turn) = self.turns.get_mut(&e.session_id) { turn.asks = e.asks; }
                None
            }
            Kind::TurnEnd if from_root => {
                let turn = self.turns.remove(&e.session_id)?;
                if e.detail.as_deref() == Some(crate::model::TURN_ABORTED) {
                    return None;
                }
                let relevant = turn.changes >= 1 || e.ts.saturating_sub(turn.started) >= RELEVANT_MS;
                let (tag, kind) = if e.asks || turn.asks { ("asks", NoticeKind::Blocked) } else { ("finished", NoticeKind::Finished) };
                relevant.then(|| Notice::new(&format!("{tag}:{}:{}", e.session_id, e.ts), kind, agent_key(e.agent), e.project.as_deref()))
            }
            _ => None,
        }
    }

    fn evict_oldest(&mut self) {
        while self.turns.len() > MAX_TURNS {
            let Some(oldest) = self.turns.iter().min_by_key(|(_, t)| t.last).map(|(k, _)| k.clone()) else { return };
            self.turns.remove(&oldest);
        }
    }

    /// Open turns being tracked.
    pub fn len(&self) -> usize { self.turns.len() }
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
