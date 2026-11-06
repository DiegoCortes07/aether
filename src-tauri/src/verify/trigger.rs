//! When to verify: the end of a turn of a root session, once the session has stayed quiet for `DEBOUNCE_MS`.
//! Pure: the clock is passed in, nothing here touches git or the file system.
use std::collections::HashMap;

use super::Enabled;
use crate::model::{Agent, AgentEvent, Kind};

/// A session that resumes within this long after its turn ended is not verified for that turn.
pub const DEBOUNCE_MS: u64 = 10_000;
/// An event older than this when it arrives is replayed history, never news (same rule as the notifier).
pub const FRESH_MS: u64 = 60_000;
/// Turn ends waiting at once; the oldest is dropped beyond this.
pub const MAX_PENDING: usize = 64;

/// A turn that ended and stayed quiet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fire {
    pub session_id: String,
    pub agent: Agent,
    pub project: String,
    pub turn_end_ts: u64,
}

/// A turn started in an enabled project: the caller should fix the baseline of its work tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub session_id: String,
    pub project: String,
}

struct Waiting {
    fire: Fire,
    due_at: u64,
}

pub struct Trigger {
    enabled: Enabled,
    pending: HashMap<String, Waiting>,
}

impl Trigger {
    pub fn new(enabled: Enabled) -> Trigger { Trigger { enabled, pending: HashMap::new() } }

    fn project_of(e: &AgentEvent) -> Option<&str> {
        e.project.as_deref().filter(|p| !p.trim().is_empty())
    }

    /// Follows one event. A root turn end in an enabled project starts a debounce; work by the same session after it
    /// (a prompt, a tool, a sub-agent, a permission request) cancels it. A root prompt asks for the turn's baseline.
    pub fn on_event(&mut self, e: &AgentEvent, now_ms: u64) -> Option<Request> {
        if now_ms.saturating_sub(e.ts) > FRESH_MS {
            return None;
        }
        let root = e.actor.is_none() && e.actor_id.is_none() && e.parent_session_id.is_none();
        match e.kind {
            Kind::TurnEnd if root => {
                let project = Self::project_of(e).filter(|p| (self.enabled)(p));
                let Some(project) = project else {
                    self.pending.remove(&e.session_id);
                    return None;
                };
                let fire = Fire { session_id: e.session_id.clone(), agent: e.agent, project: project.to_string(), turn_end_ts: e.ts };
                self.pending.insert(e.session_id.clone(), Waiting { fire, due_at: now_ms.saturating_add(DEBOUNCE_MS) });
                self.evict_oldest();
                None
            }
            Kind::Prompt | Kind::ToolStart | Kind::SubagentStart | Kind::PermissionRequest => {
                if self.pending.get(&e.session_id).is_some_and(|w| e.ts > w.fire.turn_end_ts) {
                    self.pending.remove(&e.session_id);
                }
                if e.kind != Kind::Prompt || !root {
                    return None;
                }
                let project = Self::project_of(e).filter(|p| (self.enabled)(p))?;
                Some(Request { session_id: e.session_id.clone(), project: project.to_string() })
            }
            _ => None,
        }
    }

    fn evict_oldest(&mut self) {
        while self.pending.len() > MAX_PENDING {
            let Some(oldest) = self.pending.iter().min_by_key(|(_, w)| w.fire.turn_end_ts).map(|(k, _)| k.clone()) else { return };
            self.pending.remove(&oldest);
        }
    }

    /// The turn ends whose debounce has passed, oldest first. A project that was disabled meanwhile is forgotten.
    pub fn due(&mut self, now_ms: u64) -> Vec<Fire> {
        let ready: Vec<String> = self.pending.iter().filter(|(_, w)| now_ms >= w.due_at).map(|(k, _)| k.clone()).collect();
        let mut fires: Vec<Fire> = ready
            .into_iter()
            .filter_map(|k| self.pending.remove(&k))
            .map(|w| w.fire)
            .filter(|f| (self.enabled)(&f.project))
            .collect();
        fires.sort_by(|a, b| a.turn_end_ts.cmp(&b.turn_end_ts).then_with(|| a.session_id.cmp(&b.session_id)));
        fires
    }

    /// Turn ends waiting for their debounce.
    pub fn len(&self) -> usize { self.pending.len() }
}
