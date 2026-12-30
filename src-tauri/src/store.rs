//! In-memory ring buffer holding the most recent events for the live view.

use crate::model::AgentEvent;
use crate::persistence::Hidden;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

/// Maximum number of event records returned in one page (not a byte limit).
pub const MAX_EVENT_PAGE_SIZE: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventCursor {
    pub epoch: String,
    pub sequence: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CursorGap {
    RetentionLoss,
    EpochMismatch,
    FutureCursor,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SequencedEvent {
    pub sequence: u64,
    pub event: AgentEvent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventPage {
    pub events: Vec<SequencedEvent>,
    pub next: EventCursor,
    pub highwater: EventCursor,
    pub gap: Option<CursorGap>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageLimitError;

struct State {
    events: VecDeque<AgentEvent>,
    mirror: Option<MirrorProgress>,
    epoch: String,
    sequence: u64,
    // Identity outlives the event ring and live-window refresh, but is bounded.
    projects: HashMap<(crate::model::Agent, String), (String, u64)>,
    /// Monotonic generation bumped on `clear()` and epoch rebase.
    epoch_gen: u64,
    /// Cached visible snapshot keyed by `(epoch_gen, sequence, hidden_version)`.
    snapshot: Option<(u64, u64, u64, Arc<Vec<AgentEvent>>)>,
}

/// Transport health of a mirrored ring only. An empty poll does not advance agent clocks.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MirrorProgress {
    pub last_ok_ms: Option<u64>,
    pub live: bool,
    pub behind: u64,
}

pub(crate) const MIRROR_STALE_MS: u64 = 15_000;

impl State {
    fn cursor(&self, sequence: u64) -> EventCursor {
        EventCursor { epoch: self.epoch.clone(), sequence }
    }
}

/// Who a session is (`EventStore::identities`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Identity {
    pub(crate) agent: crate::model::Agent,
    pub(crate) source: Option<String>,
    pub(crate) project: Option<String>,
    pub(crate) last_ts: u64,
}

pub struct EventStore {
    cap: usize,
    state: Mutex<State>,
    /// Sessions the user hid or deleted: kept in the ring, never listed (`snapshot`).
    hidden: Hidden,
}

impl EventStore {
    pub fn new(cap: usize) -> Self {
        Self {
            cap,
            hidden: Hidden::default(),
            state: Mutex::new(State {
                events: VecDeque::with_capacity(cap),
                mirror: None,
                epoch: uuid::Uuid::new_v4().to_string(),
                sequence: 0,
                projects: HashMap::new(),
                epoch_gen: 0,
                snapshot: None,
            }),
        }
    }

    pub(crate) fn note_mirror(&self, progress: MirrorProgress) {
        self.state.lock().unwrap().mirror = Some(progress);
    }

    pub(crate) fn mirror_progress(&self) -> Option<MirrorProgress> {
        self.state.lock().unwrap().mirror
    }

    pub fn push(&self, mut event: AgentEvent) {
        let mut state = self.state.lock().unwrap();
        let key = (event.agent, event.session_id.clone());
        let project = event.project.as_ref().filter(|p| !p.trim().is_empty()).cloned()
            .or_else(|| state.projects.get(&key).map(|(p, _)| p.clone()));
        if let Some(project) = project {
            if !state.projects.contains_key(&key) && state.projects.len() >= self.cap.max(1) {
                if let Some(oldest) = state.projects.iter().min_by_key(|(_, (_, ts))| ts).map(|(k, _)| k.clone()) {
                    state.projects.remove(&oldest);
                }
            }
            event.project = Some(project.clone());
            state.projects.insert(key, (project, event.ts));
        }
        if state.events.len() == self.cap {
            state.events.pop_front();
        }
        if state.sequence == u64::MAX {
            // Rebase retained records in a new epoch without discarding events.
            // VecDeque length is <= isize::MAX on supported 32/64-bit targets,
            // leaving room for this push. Old cursors report epoch mismatch.
            state.epoch = uuid::Uuid::new_v4().to_string();
            state.sequence = state.events.len() as u64;
            state.epoch_gen = state.epoch_gen.wrapping_add(1);
        }
        state.sequence += 1;
        state.events.push_back(event);
        state.snapshot = None;
    }

    /// Timestamp of the oldest event kept for a Claude session, or None when it has none.
    pub fn earliest_ts(&self, session_id: &str) -> Option<u64> {
        let state = self.state.lock().unwrap();
        state.events.iter()
            .filter(|e| e.agent == crate::model::Agent::Claude && e.session_id == session_id)
            .map(|e| e.ts)
            .min()
    }

    /// The hidden set every reader of this store goes through; hand it to `Memory::attach_hidden`.
    pub fn hidden(&self) -> Hidden { self.hidden.clone() }

    /// Cheap monotonic `(epoch_gen, sequence)` version covering every push, clear and epoch rebase
    /// (including direct local pushes such as cloud live feeds that bypass the observer pipe).
    pub fn version(&self) -> (u64, u64) {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        (state.epoch_gen, state.sequence)
    }

    /// Shared oldest-first snapshot of visible events, rebuilt only when events or hidden flags change.
    pub fn snapshot_arc(&self) -> Arc<Vec<AgentEvent>> {
        let mut state = self.state.lock().unwrap();
        let hidden_ver = self.hidden.version();
        if let Some((epoch_gen, seq, ver, ref cached)) = state.snapshot {
            if epoch_gen == state.epoch_gen && seq == state.sequence && ver == hidden_ver {
                return Arc::clone(cached);
            }
        }
        let (ver, events) = self.hidden.snapshot_visible_versioned(&state.events);
        let arc = Arc::new(events);
        state.snapshot = Some((state.epoch_gen, state.sequence, ver, Arc::clone(&arc)));
        arc
    }

    /// Oldest-first snapshot of what is listed: events of hidden sessions are left out (they stay in the ring, so
    /// showing the agent again restores them). `read_page` is the raw transport and is not filtered.
    pub fn snapshot(&self) -> Vec<AgentEvent> {
        let state = self.state.lock().unwrap();
        let hidden_ver = self.hidden.version();
        if let Some((epoch_gen, seq, ver, ref cached)) = state.snapshot {
            if epoch_gen == state.epoch_gen && seq == state.sequence && ver == hidden_ver {
                return cached.as_ref().clone();
            }
        }
        self.hidden.snapshot_visible(&state.events)
    }

    /// Current high-water cursor without cloning any event records.
    pub fn highwater(&self) -> EventCursor {
        let state = self.state.lock().unwrap();
        state.cursor(state.sequence)
    }

    #[cfg(test)]
    pub(crate) fn has_cached_snapshot(&self) -> bool {
        self.state.lock().unwrap().snapshot.is_some()
    }

    /// Who each session of `ids` is, hidden ones included: what its newest event says, for the lists that name what the
    /// user hid. No message, tool or path of its work: only the agent, its source, its project and when.
    pub(crate) fn identities(&self, ids: &HashSet<&str>) -> HashMap<String, Identity> {
        let state = self.state.lock().unwrap();
        let mut found = HashMap::new();
        for event in state.events.iter().rev() {
            if found.len() == ids.len() { break; }
            if ids.contains(event.session_id.as_str()) && !found.contains_key(&event.session_id) {
                found.insert(event.session_id.clone(), Identity {
                    agent: event.agent, source: event.source.clone(), project: event.project.clone(), last_ts: event.ts,
                });
            }
        }
        found
    }

    pub(crate) fn recent_visible_projects(&self, limit: usize) -> std::collections::BTreeSet<String> {
        let state = self.state.lock().unwrap();
        self.hidden.recent_visible_projects(&state.events, limit)
    }

    pub fn clear(&self) {
        let mut state = self.state.lock().unwrap();
        state.events.clear();
        state.mirror = None;
        state.projects.clear();
        state.epoch = uuid::Uuid::new_v4().to_string();
        state.sequence = 0;
        state.epoch_gen = state.epoch_gen.wrapping_add(1);
        state.snapshot = None;
    }

    /// Read retained insertion order atomically with cursor metadata.
    /// None starts at the oldest retained record, not the beginning of history.
    /// A gap restarts at the oldest retained record, with the reason preserved
    /// even in an empty page. Continue using `next`, never `highwater`.
    pub fn read_page(
        &self,
        cursor: Option<&EventCursor>,
        limit: usize,
    ) -> Result<EventPage, PageLimitError> {
        if !(1..=MAX_EVENT_PAGE_SIZE).contains(&limit) {
            return Err(PageLimitError);
        }
        let state = self.state.lock().unwrap();
        // Sequence just before the oldest retained event; avoids highwater + 1
        // overflow and makes a cursor at this exact boundary valid.
        let before_oldest = state.sequence - state.events.len() as u64;
        let gap = cursor.and_then(|c| {
            if c.epoch != state.epoch {
                Some(CursorGap::EpochMismatch)
            } else if c.sequence > state.sequence {
                Some(CursorGap::FutureCursor)
            } else if c.sequence < before_oldest {
                Some(CursorGap::RetentionLoss)
            } else {
                None
            }
        });
        let after = cursor.filter(|_| gap.is_none())
            .map_or(before_oldest, |c| c.sequence);
        let events: Vec<_> = state.events.iter().enumerate()
            .skip((after - before_oldest) as usize).take(limit)
            .map(|(i, event)| SequencedEvent {
                sequence: before_oldest + i as u64 + 1,
                event: event.clone(),
            }).collect();
        let next = state.cursor(events.last().map_or(after, |e| e.sequence));
        Ok(EventPage {
            events,
            next,
            highwater: state.cursor(state.sequence),
            gap,
        })
    }
}

#[cfg(test)]
#[path = "store/tests.rs"]
mod cursor_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Agent, Kind};

    fn ev(n: u64) -> AgentEvent {
        AgentEvent::new(Agent::Claude, "s", n, Kind::ToolStart)
    }

    #[test]
    fn mission_latency_project_window_matches_the_visible_snapshot_before_deduplication() {
        let store = EventStore::new(10);
        store.hidden().replace_ids(["hidden".to_owned()].into_iter().collect());
        for (n, (id, project)) in [
            ("old", Some("old")), ("a", Some("a")), ("b", Some("b")), ("b", None),
            ("hidden", Some("private")), ("child", Some("child")), ("unknown", None),
        ].into_iter().enumerate() {
            let mut event = AgentEvent::new(Agent::Claude, id, n as u64, Kind::ToolStart);
            event.project = project.map(str::to_owned);
            if id == "child" { event.parent_session_id = Some("hidden".into()); }
            store.push(event);
        }
        let expected: std::collections::BTreeSet<_> =
            store.snapshot().into_iter().rev().filter_map(|e| e.project).take(3).collect();
        assert_eq!(expected.iter().map(String::as_str).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(store.recent_visible_projects(3), expected);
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
    fn claude_retention_keeps_project_after_ten_minutes_and_ring_eviction() {
        let store = EventStore::new(2);
        let mut first = ev(1);
        first.project = Some("C:/work/project".into());
        store.push(first);
        for ts in [600_002, 660_002, 720_002] { store.push(ev(ts)); }
        let mut blank = ev(780_002);
        blank.project = Some("   ".into());
        store.push(blank);
        let events = store.snapshot();
        assert_eq!(events.len(), 2);
        assert!(events.iter().all(|e| e.project.as_deref() == Some("C:/work/project")));
        let rows = crate::assistant::session_rows(&events);
        assert_eq!(rows.len(), 1);
        // The row's key ignores the letter case on Windows only.
        assert_eq!(rows[0].project.as_deref(), Some(if cfg!(windows) { "c:/work/project" } else { "C:/work/project" }));
        assert_eq!(store.read_page(None, 2).unwrap().events[0].event.project, events[0].project);
        store.clear();
        store.push(ev(800_000));
        assert_eq!(store.snapshot()[0].project, None, "clear resets retained identity");
    }

    #[test]
    fn project_retention_preserves_explicit_updates_and_isolates_sessions() {
        let store = EventStore::new(4);
        for (ts, project) in [(1, "C:/first"), (2, "C:/second")] {
            let mut event = ev(ts);
            event.project = Some(project.into());
            store.push(event);
        }
        store.push(AgentEvent::new(Agent::Claude, "other", 3, Kind::SessionStart));
        store.push(AgentEvent::new(Agent::Codex, "s", 4, Kind::SessionStart));
        let events = store.snapshot();
        assert_eq!(events[0].project.as_deref(), Some("C:/first"));
        assert_eq!(events[1].project.as_deref(), Some("C:/second"));
        assert_eq!(events[2].project, None);
        assert_eq!(events[3].project, None);
    }

    #[test]
    fn clear_empties_the_store() {
        let store = EventStore::new(3);
        store.push(ev(1));
        store.clear();
        assert!(store.snapshot().is_empty());
    }

    #[test]
    fn snapshot_arc_reuses_arc_until_push_clear_or_hidden_mutation() {
        let store = EventStore::new(8);
        store.push(AgentEvent::new(Agent::Claude, "s1", 1, Kind::ToolStart));
        store.push(AgentEvent::new(Agent::Claude, "s2", 2, Kind::ToolStart));

        let a = store.snapshot_arc();
        let b = store.snapshot_arc();
        assert!(Arc::ptr_eq(&a, &b), "repeated reads with no mutation must reuse the cached Arc");
        assert_eq!(a.len(), 2);

        // Replacing with an identical hidden set must not invalidate the cached Arc.
        store.hidden().replace_ids(HashSet::new());
        let same = store.snapshot_arc();
        assert!(Arc::ptr_eq(&a, &same), "no-op hidden update must keep cached snapshot");

        // Hiding a session must invalidate immediately.
        store.hidden().replace_ids(["s1".to_owned()].into_iter().collect());
        let hidden = store.snapshot_arc();
        assert!(!Arc::ptr_eq(&a, &hidden));
        assert_eq!(hidden.iter().map(|e| e.session_id.as_str()).collect::<Vec<_>>(), vec!["s2"]);
        let hidden2 = store.snapshot_arc();
        assert!(Arc::ptr_eq(&hidden, &hidden2), "filtered snapshot must also be cached");

        // Pushing a new event must invalidate immediately.
        store.push(AgentEvent::new(Agent::Claude, "s3", 3, Kind::ToolStart));
        let pushed = store.snapshot_arc();
        assert!(!Arc::ptr_eq(&hidden, &pushed));
        assert_eq!(pushed.iter().map(|e| e.session_id.as_str()).collect::<Vec<_>>(), vec!["s2", "s3"]);

        // Clearing must invalidate immediately.
        store.clear();
        let cleared = store.snapshot_arc();
        assert!(!Arc::ptr_eq(&pushed, &cleared));
        assert!(cleared.is_empty());
    }

    #[test]
    fn highwater_matches_read_page_without_copying_events() {
        let store = EventStore::new(3);
        assert_eq!(store.highwater(), store.read_page(None, 1).unwrap().highwater);
        assert_eq!(store.highwater().sequence, 0);

        for n in 1..=5 {
            store.push(ev(n));
            assert_eq!(store.highwater(), store.read_page(None, 1).unwrap().highwater);
            assert_eq!(store.highwater().sequence, n);
        }

        let before_clear = store.highwater();
        store.clear();
        let after_clear = store.highwater();
        assert_eq!(after_clear, store.read_page(None, 1).unwrap().highwater);
        assert_ne!(after_clear.epoch, before_clear.epoch);
        assert_eq!(after_clear.sequence, 0);
    }
}
