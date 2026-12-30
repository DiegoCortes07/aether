//! What an agent left running when it closed its turn. The radar shows it as a pause, not an end, and a deferred
//! integration keeps waiting for it.
use super::LIVE_WINDOW_MS;
use crate::model::{normalize_agent_id, AgentEvent, Kind};

/// Observed background work that can outlive the root's turn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Waits {
    /// Sub-agents it launched that still work: child sessions, and the ones that live inside its own session.
    pub(crate) subagents: usize,
    /// Background processes it launched in the turn that just ended.
    pub(crate) processes: usize,
}

impl Waits {
    pub(crate) fn any(&self) -> bool {
        self.subagents + self.processes > 0
    }

    /// What it waits for, as the chat says it: «espera 2 subagentes y 1 proceso en segundo plano». Empty for nothing.
    pub(crate) fn words(&self) -> String {
        let count = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        let parts: Vec<String> = [
            (self.subagents > 0).then(|| count(self.subagents, "subagente", "subagentes")),
            (self.processes > 0).then(|| count(self.processes, "proceso en segundo plano", "procesos en segundo plano")),
        ].into_iter().flatten().collect();
        if parts.is_empty() { String::new() } else { format!("espera {}", parts.join(" y ")) }
    }
}

/// What the events of `session` say it still waits for, around the end of its turn. Its own stream only: what a sub-agent
/// inside the session did carries that sub-agent's id. A sub-agent is pending from its start mark to its end mark (a
/// mark older than `LIVE_WINDOW_MS` is no longer waited for: its end was lost). A background process is pending when
/// the turn that just ended launched it; nothing records its end, the agent's next turn does.
pub(crate) fn pending(events: &[AgentEvent], session: &str, now: u64) -> Waits {
    let mut own: Vec<&AgentEvent> = events.iter().filter(|e| e.session_id == session && e.actor_id.is_none()).collect();
    own.sort_by_key(|e| e.ts);
    pending_sorted(&own, now)
}

/// `pending` for an agent whose turn closed: what may still give it work. `last_ts`: when its session last did something.
/// Nothing records the end of a background process, so it stops counting once its agent declares the work done, or a good
/// while later.
pub(crate) fn unfinished(events: &[AgentEvent], session: &str, last_ts: u64, now: u64) -> Waits {
    let mut left = pending(events, session, now);
    let recent = now.saturating_sub(last_ts) <= LIVE_WINDOW_MS;
    if !recent || closing(events, session).is_some_and(AgentEvent::declares_task_done) { left.processes = 0; }
    left
}

/// The last thing the agent of `session` said.
pub(crate) fn closing<'a>(events: &'a [AgentEvent], session: &str) -> Option<&'a AgentEvent> {
    events.iter().filter(|e| e.session_id == session && e.kind == Kind::Message && e.actor_id.is_none()).max_by_key(|e| e.ts)
}

/// The mission roster already groups and sorts root events; avoid rescanning the whole board per row.
pub(crate) fn pending_sorted(own: &[&AgentEvent], now: u64) -> Waits {
    let mut open: Vec<(String, u64)> = Vec::new();
    let mut ends: Vec<u64> = Vec::new();
    for event in own {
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
