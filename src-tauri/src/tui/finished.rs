//! Which root sessions just finished a task, and which only paused. A session on the radar is a root when it has no
//! parent; its turn ended when its state goes from working (a turn, a tool, a permission wait) to «idle», which
//! `assistant::session_rows` reads only from a `turn.end` event. Sub-agents never count, and a session seen for the first
//! time only seeds the tracker, so what was already finished when the TUI opened is not news.
//!
//! A turn that ends is not always a task that ended (chat-prompts-y-estado S4). An agent that launched a sub-agent or a
//! background process closes its turn to wait for it and is woken when it ends: that root is paused (`Waits`), and
//! saying it finished would be said again after every wake-up. So a root whose turn ended is asked what it still waits
//! for: the child sessions under it that work (`children`), and what its own events say (`pending`). With something
//! pending the news is that it paused, said once, and it gets no mark; it finishes when it ends a turn with nothing
//! pending, or when the sub-agents it waited for rest while it stays idle.
//!
//! The mark (a check beside the name on the radar) stays for `MARK_MS` or until the session works again; the news
//! (`take`) is said once, in the chat.

use super::radar::RadarRow;
use crate::assistant::LIVE_WINDOW_MS;
use crate::model::{normalize_agent_id, AgentEvent, Kind};
use std::collections::{HashMap, HashSet};

#[cfg(test)]
mod tests;

/// How long a finished session keeps its mark on the radar.
pub(super) const MARK_MS: u64 = 120_000;

/// What a root that closed its turn still waits for: nothing (`Waits::default()`) when its task is finished.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Waits {
    /// Sub-agents it launched that still work: child sessions, and the ones that live inside its own session.
    pub(super) subagents: usize,
    /// Background processes it launched in the turn that just ended.
    pub(super) processes: usize,
}

impl Waits {
    pub(super) fn any(&self) -> bool {
        self.subagents + self.processes > 0
    }

    /// What it waits for, as the chat says it: «espera 2 subagentes y 1 proceso en segundo plano». Empty for nothing.
    pub(super) fn words(&self) -> String {
        let count = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        let parts: Vec<String> = [
            (self.subagents > 0).then(|| count(self.subagents, "subagente", "subagentes")),
            (self.processes > 0).then(|| count(self.processes, "proceso en segundo plano", "procesos en segundo plano")),
        ].into_iter().flatten().collect();
        if parts.is_empty() { String::new() } else { format!("espera {}", parts.join(" y ")) }
    }
}

/// A root session whose turn ended, as the chat says it: finished when `waits` is nothing, paused otherwise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct News {
    pub(super) agent: String,
    pub(super) source: Option<String>,
    pub(super) project: Option<String>,
    pub(super) waits: Waits,
}

#[derive(Default)]
pub(super) struct Tracker {
    /// The state of every root session the last time it was seen.
    seen: HashMap<String, &'static str>,
    /// When each session still marked finished did.
    marks: HashMap<String, u64>,
    /// The roots that paused and have not worked since, with what each waited for when it was last asked.
    paused: HashMap<String, Waits>,
    fresh: Vec<News>,
}

fn working(state: &str) -> bool {
    matches!(state, "working" | "running-tool" | "waiting-permission")
}

/// The sessions under the root at `at` that still work: its rows follow it, deeper, up to the next root.
/// A sub-agent that lives inside its parent's session (`assistant::actor_row_id`) is not counted here: its start and
/// end marks in the parent's own stream already count it (`pending`).
fn children(rows: &[RadarRow], at: usize) -> usize {
    rows[at + 1..].iter().take_while(|r| r.depth > 0)
        .filter(|r| working(r.state) && crate::assistant::actor_of_row_id(&r.id).is_none())
        .count()
}

/// A tool call of the session that leaves a process running behind the turn: the input says so. A background sub-agent
/// is launched with the same flag, and counts as the sub-agent it is (its start mark), not as a process too.
fn launches_process(event: &AgentEvent) -> bool {
    event.kind == Kind::ToolStart
        && !matches!(event.tool.as_deref(), Some("Agent" | "Task"))
        && event.text.as_deref().is_some_and(|input| input.contains(r#""run_in_background":true"#))
}

/// What the events of `session` say it still waits for, once its turn ended. Its own stream only: what a sub-agent
/// inside the session did carries that sub-agent's id. A sub-agent is pending from its start mark to its end mark (a
/// mark older than `LIVE_WINDOW_MS` is no longer waited for: its end was lost). A background process is pending when
/// the turn that just ended launched it; nothing records its end, the agent's next turn does.
pub(super) fn pending(events: &[AgentEvent], session: &str, now: u64) -> Waits {
    let mut own: Vec<&AgentEvent> = events.iter().filter(|e| e.session_id == session && e.actor_id.is_none()).collect();
    own.sort_by_key(|e| e.ts);
    let mut open: Vec<(String, u64)> = Vec::new();
    let mut ends: Vec<u64> = Vec::new();
    for event in &own {
        let Some(id) = event.call_id.as_deref().map(normalize_agent_id) else { continue };
        match event.kind {
            Kind::SubagentStart if !open.iter().any(|(known, _)| *known == id) => open.push((id, event.ts)),
            Kind::SubagentEnd => {
                open.retain(|(known, _)| *known != id);
                ends.push(event.ts);
            }
            _ => {}
        }
    }
    // The turn that just ended: from its `turn.end` back to the one before it.
    let closing = own.iter().rposition(|e| e.kind == Kind::TurnEnd).unwrap_or(own.len());
    // A background sub-agent that ended after that turn wakes its parent for another turn (Claude Code tells it so):
    // with nothing else open, the root still waits for that wake-up turn, or it would be said finished at the end mark
    // and again when the wake-up turn ends.
    let last_end = own.get(closing).map(|e| e.ts);
    let woken = ends.iter().any(|ended| last_end.is_some_and(|t| *ended > t) && now.saturating_sub(*ended) <= LIVE_WINDOW_MS);
    let running = open.iter().filter(|(_, started)| now.saturating_sub(*started) <= LIVE_WINDOW_MS).count();
    let subagents = if running == 0 && woken { 1 } else { running };
    let processes = own[..closing].iter().rev().take_while(|e| e.kind != Kind::TurnEnd).filter(|e| launches_process(e)).count();
    Waits { subagents, processes }
}

impl Tracker {
    /// Reads the radar as it is now. A hosted terminal (`host-*` states) says nothing about a task, so it is skipped.
    /// `waits` says what a root's own events leave pending (`pending`); it is asked only for a root whose turn just
    /// ended, and again for a paused one while a sub-agent it waited for may still end (a process never says it did).
    pub(super) fn observe(&mut self, rows: &[RadarRow], now: u64, waits: &dyn Fn(&str) -> Waits) {
        let mut present = HashSet::new();
        for (at, row) in rows.iter().enumerate().filter(|(_, r)| r.depth == 0 && !r.state.starts_with("host-")) {
            present.insert(row.id.as_str());
            let before = self.seen.insert(row.id.clone(), row.state);
            if row.state != "idle" {
                self.marks.remove(&row.id);
                self.paused.remove(&row.id);
                continue;
            }
            let turn_ended = before.is_some_and(working);
            let recheck = self.paused.get(&row.id).is_some_and(|w| w.subagents > 0);
            if !turn_ended && !recheck {
                continue;
            }
            let mut left = waits(&row.id);
            left.subagents += children(rows, at);
            let news = News { agent: row.agent.clone(), source: row.source.clone(), project: row.project.clone(), waits: left };
            if left.any() {
                // Paused is said when the turn ends, not each time what it waits for changes.
                self.paused.insert(row.id.clone(), left);
                if turn_ended {
                    self.fresh.push(news);
                }
            } else {
                self.paused.remove(&row.id);
                self.marks.insert(row.id.clone(), now);
                self.fresh.push(news);
            }
        }
        self.seen.retain(|id, _| present.contains(id.as_str()));
        self.paused.retain(|id, _| present.contains(id.as_str()));
        self.marks.retain(|id, at| present.contains(id.as_str()) && now.saturating_sub(*at) < MARK_MS);
    }

    /// Whether `id` finished a task and has not worked since (nor outlived the mark).
    pub(super) fn marked(&self, id: &str) -> bool {
        self.marks.contains_key(id)
    }

    /// The sessions whose turn ended since the last call, oldest first: finished, or paused (`News::waits`).
    pub(super) fn take(&mut self) -> Vec<News> {
        std::mem::take(&mut self.fresh)
    }
}
