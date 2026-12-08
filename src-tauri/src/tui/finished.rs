//! A closed turn is observed activity, not a task outcome. Only a fresh root declaration can mark the radar and
//! notify the chat. Closing a turn with live work still produces a pause; resolving the wait never declares finish.

use super::radar::RadarRow;
use crate::assistant::LIVE_WINDOW_MS;
use crate::model::{normalize_agent_id, AgentEvent, Kind};
use std::collections::{HashMap, HashSet};

#[cfg(test)]
mod tests;

/// How long a finished session keeps its mark on the radar.
pub(super) const MARK_MS: u64 = 120_000;

/// Observed background work that can outlive the root's turn.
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outcome {
    Declared,
    Paused(Waits),
}

/// A task declaration or an observed pause, as the chat says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct News {
    pub(super) agent: String,
    pub(super) source: Option<String>,
    pub(super) project: Option<String>,
    pub(super) outcome: Outcome,
}

#[derive(Default)]
pub(super) struct Tracker {
    seen: HashMap<String, Seen>,
    marks: HashMap<String, u64>,
    fresh: Vec<News>,
}

struct Seen {
    state: &'static str,
    initial_ts: Option<u64>,
    activity: Option<Stamp>,
    latest: Option<Stamp>,
    /// A declaration (including one rejected during a wait) was seen in this activity interval.
    claimed: bool,
}

#[derive(PartialEq, Eq)]
struct Stamp(u64, String);

impl From<&AgentEvent> for Stamp {
    fn from(event: &AgentEvent) -> Self { Self(event.ts, event.id.clone()) }
}

type Rank = (u64, usize);
type Timed<'a> = (Rank, &'a AgentEvent);

#[derive(Default)]
struct Signals<'a> {
    last_ts: Option<u64>,
    activity: Option<Timed<'a>>,
    declaration: Option<Timed<'a>>,
    question: Option<Rank>,
    answer: Option<Rank>,
    approval: Option<Timed<'a>>,
    resolution: Option<Rank>,
}

impl Signals<'_> {
    fn blocked(&self) -> bool {
        self.question > self.answer || self.approval.is_some_and(|(rank, _)| Some(rank) > self.resolution)
    }
}

fn root_signals(events: &[AgentEvent]) -> HashMap<&str, Signals<'_>> {
    let mut by_root: HashMap<&str, Signals<'_>> = HashMap::new();
    for (i, e) in events.iter().enumerate() {
        if e.source.as_deref() == Some(crate::pi_session::SOURCE)
            && (crate::pi_session::is_lineage_revocation(e) || e.id.starts_with("pi-lineage:") || e.id.starts_with("pi-retained:")) { continue; }
        let rank = (e.ts, i);
        let signals = by_root.entry(e.session_id.as_str()).or_default();
        signals.last_ts = signals.last_ts.max(Some(e.ts));
        let own = e.actor_id.is_none() && e.actor.is_none() && e.parent_session_id.is_none();
        let question_tool = e.tool.as_deref().is_some_and(crate::model::asks_with_tool);
        let asks = own && (e.asks || (e.kind == Kind::ToolStart && question_tool));
        let aborted = e.kind == Kind::TurnEnd && e.detail.as_deref() == Some(crate::model::TURN_ABORTED);
        if asks { signals.question = signals.question.max(Some(rank)); }
        if own && (e.kind == Kind::Prompt || (e.kind == Kind::ToolEnd && question_tool) || aborted) {
            signals.answer = signals.answer.max(Some(rank));
        }
        match e.kind {
            Kind::PermissionRequest if signals.approval.is_none_or(|(previous, _)| rank > previous) => {
                signals.approval = Some((rank, e));
            }
            Kind::PermissionResolved => signals.resolution = signals.resolution.max(Some(rank)),
            Kind::Prompt if own => signals.resolution = signals.resolution.max(Some(rank)),
            _ => {}
        }
        let slot = if own && !asks && !aborted && e.declares_task_done() {
            &mut signals.declaration
        } else if !matches!(e.kind, Kind::Observation | Kind::SessionStart)
            && (e.kind != Kind::TurnEnd || asks || aborted) {
            &mut signals.activity
        } else {
            continue;
        };
        if slot.is_none_or(|(previous, _)| rank > previous) { *slot = Some((rank, e)); }
    }
    // Some hooks report the approved tool's result rather than a permission-resolved event.
    if by_root.values().any(|s| s.approval.is_some_and(|(rank, _)| Some(rank) > s.resolution)) {
        for (i, e) in events.iter().enumerate().filter(|(_, e)| e.kind == Kind::ToolEnd && e.call_id.is_some()) {
            let Some(signals) = by_root.get_mut(e.session_id.as_str()) else { continue };
            if signals.approval.is_some_and(|(_, approval)| approval.call_id == e.call_id && approval.actor_id == e.actor_id) {
                signals.resolution = signals.resolution.max(Some((e.ts, i)));
            }
        }
    }
    by_root
}

fn working(state: &str) -> bool {
    matches!(state, "working" | "running-tool" | "waiting-permission")
}

/// The sessions under the root at `at` that still work: its rows follow it, deeper, up to the next root.
/// A sub-agent that lives inside its parent's session (`assistant::actor_row_id`) is not counted here: its start and
/// end marks in the parent's own stream already count it (`pending`).
fn children(rows: &[RadarRow], at: usize) -> usize {
    rows[at + 1..].iter().take_while(|r| r.depth > 0)
        .filter(|r| (working(r.state) || r.state == "waiting-answer") && crate::assistant::actor_of_row_id(&r.id).is_none())
        .count()
}

/// What the events of `session` say it still waits for, around the end of its turn. Its own stream only: what a sub-agent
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
    // If the final answer arrived before its turn end, look at launches in the open turn instead of the preceding one.
    let last_end = own.iter().rposition(|e| e.kind == Kind::TurnEnd);
    let closing = last_end.filter(|&end| !own[end + 1..].iter().any(|e| matches!(e.kind, Kind::Prompt | Kind::ModelCall | Kind::ToolStart)))
        .unwrap_or(own.len());
    // A background sub-agent that ended after the last close wakes its parent for another turn. Keep the pause
    // until the wake-up turn starts; its end mark is not a completion declaration.
    let last_end = own.get(closing).map(|e| e.ts);
    let woken = ends.iter().any(|ended| last_end.is_some_and(|t| *ended > t) && now.saturating_sub(*ended) <= LIVE_WINDOW_MS);
    let running = open.iter().filter(|(_, started)| now.saturating_sub(*started) <= LIVE_WINDOW_MS).count();
    let subagents = if running == 0 && woken { 1 } else { running };
    let processes = own[..closing].iter().rev().take_while(|e| e.kind != Kind::TurnEnd).filter(|e| e.launches_background_process()).count();
    Waits { subagents, processes }
}

impl Tracker {
    /// Seed first sight without news. A declaration needs no `turn.end`, but one seen during a wait is discarded,
    /// not banked until that wait clears.
    pub(super) fn observe(&mut self, rows: &[RadarRow], now: u64, events: &[AgentEvent], waits: &dyn Fn(&str) -> Waits) {
        let mut signals = root_signals(events);
        let mut present = HashSet::new();
        for (at, row) in rows.iter().enumerate().filter(|(_, r)| r.depth == 0 && !r.state.starts_with("host-")) {
            present.insert(row.id.as_str());
            let signals = signals.remove(row.id.as_str()).unwrap_or_default();
            let declaration = signals.declaration.filter(|(rank, _)| signals.activity.is_none_or(|(work, _)| *rank > work));
            let activity = signals.activity.map(|(_, e)| Stamp::from(e));
            let latest = declaration.map(|(_, e)| Stamp::from(e));
            let Some(seen) = self.seen.get_mut(&row.id) else {
                self.seen.insert(row.id.clone(), Seen { state: row.state, initial_ts: signals.last_ts,
                    activity, latest, claimed: declaration.is_some() });
                continue;
            };
            let turn_ended = working(seen.state) && row.state == "idle";
            let worked = activity.as_ref().is_some_and(|a| seen.activity.as_ref().is_none_or(|old| a != old && a.0 >= old.0));
            let resumed = worked || (seen.state == "idle" && working(row.state));
            if resumed { seen.claimed = false; }
            let fresh = latest.as_ref().is_some_and(|d| now.saturating_sub(d.0) <= crate::notify::FRESH_MS
                && seen.latest.as_ref().is_none_or(|old| d != old && d.0 >= old.0)
                && seen.activity.as_ref().is_none_or(|old| d.0 >= old.0)
                && seen.initial_ts.is_none_or(|first| d.0 >= first));
            if worked { seen.activity = activity; }
            let ready = fresh && !seen.claimed;
            if fresh {
                seen.latest = latest;
                seen.claimed = true;
            }
            seen.state = row.state;
            let can_finish = matches!(row.state, "idle" | "working") && !signals.blocked();
            let mut left = Waits::default();
            if ready || turn_ended || self.marks.contains_key(&row.id) {
                left = waits(&row.id);
                left.subagents += children(rows, at);
            }
            if resumed || !can_finish || left.any() { self.marks.remove(&row.id); }
            let outcome = if turn_ended && left.any() {
                Outcome::Paused(left)
            } else if ready && can_finish && !left.any() {
                self.marks.insert(row.id.clone(), now);
                Outcome::Declared
            } else {
                continue;
            };
            self.fresh.push(News { agent: row.agent.clone(), source: row.source.clone(), project: row.project.clone(), outcome });
        }
        self.seen.retain(|id, _| present.contains(id.as_str()));
        self.marks.retain(|id, at| present.contains(id.as_str()) && now.saturating_sub(*at) < MARK_MS);
    }

    /// Whether `id` finished a task and has not worked since (nor outlived the mark).
    pub(super) fn marked(&self, id: &str) -> bool {
        self.marks.contains_key(id)
    }

    /// Declarations and observed pauses since the last call.
    pub(super) fn take(&mut self) -> Vec<News> {
        std::mem::take(&mut self.fresh)
    }
}
