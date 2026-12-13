//! A lease owns one invocation, not an approval. Aether admits only one chat
//! turn at a time. The slot also guards the worker lifetime independently of
//! that outer admission, so a late callback cannot inherit a later turn.
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Key {
    pub chat: String,
    pub provider: String,
    // Hash of model, profile, target, workspace and effective permissions.
    pub scope: i64,
}

#[derive(Clone)]
pub(super) struct Ticket(Arc<AtomicBool>);

impl Ticket {
    pub fn active(&self) -> bool { self.0.load(Ordering::Acquire) }
    pub fn revoke(&self) { self.0.store(false, Ordering::Release); }
}

struct Idle<W> {
    key: Key,
    cursor: String,
    since: Instant,
    worker: W,
}

struct State<W> {
    active: Option<Ticket>,
    idle: Option<Idle<W>>,
    generation: u64,
}

pub(super) struct Slot<W>(Mutex<State<W>>);

impl<W> Default for Slot<W> {
    fn default() -> Self {
        Self(Mutex::new(State { active: None, idle: None, generation: 0 }))
    }
}

#[cfg_attr(not(test), allow(dead_code))] // Only the isolated pilots return a worker.
pub(super) struct Lease<W> {
    slot: Arc<Slot<W>>,
    key: Key,
    pub ticket: Ticket,
    pub generation: u64,
    pub worker: Option<W>,
    returned: bool,
}

impl<W> Slot<W> {
    /// Only a saved, compatible, caught-up conversation can supply a cursor.
    /// A missing cursor evicts the idle entry, even if its key happens to match.
    pub fn checkout(self: &Arc<Self>, key: Key, current: Option<&str>, now: Instant) -> Option<Lease<W>> {
        let mut state = self.0.lock().unwrap();
        if state.active.is_some() { return None; }
        let old = state.idle.take();
        state.generation = state.generation.checked_add(1)?;
        let generation = state.generation;
        let ticket = Ticket(Arc::new(AtomicBool::new(true)));
        state.active = Some(ticket.clone());
        drop(state);
        let worker = old.filter(|w| w.key == key && Some(w.cursor.as_str()) == current
            && now.checked_duration_since(w.since).is_some_and(|d| d < Duration::from_secs(60)))
            .map(|w| w.worker);
        Some(Lease { slot: self.clone(), key, ticket, generation, worker, returned: false })
    }

    pub fn invalidate(&self) {
        let mut state = self.0.lock().unwrap();
        if let Some(ticket) = &state.active { ticket.revoke(); }
        let old = state.idle.take();
        drop(state);
        drop(old);
    }
}

impl<W> Lease<W> {
    /// A worker must have shed *all* prior authority before it can be returned.
    /// Current production CLIs never park a process. Only isolated pilots do.
    #[cfg(test)]
    pub fn park(mut self, cursor: String, worker: W, now: Instant) {
        let mut state = self.slot.0.lock().unwrap();
        if self.ticket.active() && !cursor.is_empty() {
            state.idle = Some(Idle { key: self.key.clone(), cursor, worker, since: now });
        }
        self.ticket.revoke();
        state.active = None;
        self.returned = true;
    }
}

impl<W> Drop for Lease<W> {
    fn drop(&mut self) {
        if !self.returned {
            self.ticket.revoke();
            self.slot.0.lock().unwrap().active = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(scope: i64) -> Key { Key { chat: "one".into(), provider: "fixture".into(), scope } }

    #[test]
    fn lease_serializes_claims_and_rejects_old_authority() {
        let slot = Arc::new(Slot::default());
        let now = Instant::now();
        let first = slot.checkout(key(1), None, now).unwrap();
        let stale = first.ticket.clone();
        let other = slot.clone();
        assert!(std::thread::spawn(move || other.checkout(key(1), None, now).is_none()).join().unwrap());
        first.park("a".into(), 7, now);
        let next = slot.checkout(key(1), Some("a"), now).unwrap();
        assert_eq!(next.worker, Some(7));
        assert!(next.ticket.active() && !stale.active());
        assert_eq!(next.generation, 2);
        slot.invalidate();
        assert!(!next.ticket.active());
        next.park("a".into(), 7, now);
        assert!(slot.checkout(key(1), Some("a"), now).unwrap().worker.is_none());
    }

    #[test]
    fn lease_requires_scope_cursor_and_idle_freshness() {
        let now = Instant::now();
        for (next, cursor, delay) in [
            (key(2), Some("a"), 0), (key(1), None, 0), (key(1), Some("b"), 0),
            (key(1), Some("a"), 60), (Key { chat: "two".into(), ..key(1) }, Some("a"), 0),
            (Key { provider: "different".into(), ..key(1) }, Some("a"), 0),
        ] {
            let slot = Arc::new(Slot::default());
            slot.checkout(key(1), None, now).unwrap().park("a".into(), 7, now);
            assert!(slot.checkout(next, cursor, now + Duration::from_secs(delay)).unwrap().worker.is_none());
            assert!(slot.checkout(key(1), Some("a"), now).unwrap().worker.is_none());
        }
    }
}
