//! In-memory ring buffer holding the most recent events for the live view.

use crate::model::AgentEvent;
use std::collections::VecDeque;
use std::sync::Mutex;

pub struct EventStore {
    cap: usize,
    events: Mutex<VecDeque<AgentEvent>>,
}

impl EventStore {
    pub fn new(cap: usize) -> Self {
        Self {
            cap,
            events: Mutex::new(VecDeque::with_capacity(cap)),
        }
    }

    pub fn push(&self, event: AgentEvent) {
        let mut q = self.events.lock().unwrap();
        if q.len() == self.cap {
            q.pop_front();
        }
        q.push_back(event);
    }

    /// Timestamp of the oldest event kept for a Claude session, or None when it has none.
    pub fn earliest_ts(&self, session_id: &str) -> Option<u64> {
        let q = self.events.lock().unwrap();
        q.iter()
            .filter(|e| e.agent == crate::model::Agent::Claude && e.session_id == session_id)
            .map(|e| e.ts)
            .min()
    }

    /// Oldest-first snapshot.
    pub fn snapshot(&self) -> Vec<AgentEvent> {
        self.events.lock().unwrap().iter().cloned().collect()
    }

    pub fn clear(&self) {
        self.events.lock().unwrap().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Agent, Kind};

    fn ev(n: u64) -> AgentEvent {
        AgentEvent::new(Agent::Claude, "s", n, Kind::ToolStart)
    }

    #[test]
    fn keeps_only_the_most_recent_events() {
        let store = EventStore::new(3);
        for n in 1..=5 {
            store.push(ev(n));
        }
        let ts: Vec<u64> = store.snapshot().iter().map(|e| e.ts).collect();
        assert_eq!(ts, vec![3, 4, 5]);
    }

    #[test]
    fn clear_empties_the_store() {
        let store = EventStore::new(3);
        store.push(ev(1));
        store.clear();
        assert!(store.snapshot().is_empty());
    }
}
