use super::*;
use crate::model::{Agent, Kind};

fn event(ts: u64) -> AgentEvent {
    let mut e = AgentEvent::new(Agent::Claude, "s", ts, Kind::ToolStart);
    e.source = Some("fixture".into());
    e
}

#[test]
fn pagination_preserves_legacy_order_duplicates_and_provenance() {
    let store = EventStore::new(4);
    let duplicate = event(9);
    for e in [duplicate.clone(), event(1), duplicate.clone()] { store.push(e); }
    let expected = store.snapshot();
    assert_eq!(expected, vec![duplicate.clone(), expected[1].clone(), duplicate]);
    assert_eq!(store.earliest_ts("s"), Some(1));
    let first = store.read_page(None, 2).unwrap();
    assert_eq!(first.gap, None);
    assert_eq!(first.events.iter().map(|r| r.event.clone()).collect::<Vec<_>>(), expected[..2]);
    assert_eq!(first.events.iter().map(|r| r.sequence).collect::<Vec<_>>(), vec![1, 2]);
    assert_eq!(first.next.sequence, 2);
    assert_eq!(first.highwater.sequence, 3);
    let second = store.read_page(Some(&first.next), 2).unwrap();
    assert_eq!(second.gap, None);
    assert_eq!(second.events.len(), 1);
    assert_eq!(second.events[0].event, expected[2]);
    assert_eq!(second.next, second.highwater);
    assert!(store.read_page(Some(&second.next), 1).unwrap().events.is_empty());
    assert_eq!(store.snapshot(), expected);
}

#[test]
fn retention_gap_resumes_at_oldest_without_skipping() {
    let store = EventStore::new(2);
    let origin = store.read_page(None, 1).unwrap().next;
    for n in 1..=4 { store.push(event(n)); }
    assert_eq!(store.snapshot().iter().map(|e| e.ts).collect::<Vec<_>>(), vec![3, 4]);
    let page = store.read_page(Some(&origin), 1).unwrap();
    assert_eq!(page.gap, Some(CursorGap::RetentionLoss));
    assert_eq!(page.events[0].sequence, 3);
    assert_eq!(page.next.sequence, 3);
    let rest = store.read_page(Some(&page.next), 1).unwrap();
    assert_eq!(rest.gap, None);
    assert_eq!(rest.events[0].sequence, 4);
    let boundary = EventCursor { sequence: 2, ..origin };
    assert_eq!(store.read_page(Some(&boundary), 1).unwrap().gap, None);
    assert_eq!(store.read_page(None, 1).unwrap().gap, None);
}

#[test]
fn empty_clear_restart_and_future_cursors_are_explicit() {
    let store = EventStore::new(2);
    let empty = store.read_page(None, 1).unwrap();
    assert!(empty.events.is_empty());
    assert_eq!(empty.gap, None);
    assert_eq!(empty.next, empty.highwater);
    assert_eq!(empty.next.sequence, 0);
    let future = EventCursor { sequence: 1, ..empty.next.clone() };
    let page = store.read_page(Some(&future), 1).unwrap();
    assert_eq!(page.gap, Some(CursorGap::FutureCursor));
    assert!(page.events.is_empty());
    assert_eq!(page.next, empty.next);
    store.push(event(1));
    let old = store.read_page(None, 1).unwrap().next;
    store.clear();
    assert!(store.snapshot().is_empty());
    let cleared = store.read_page(Some(&old), 1).unwrap();
    assert_eq!(cleared.gap, Some(CursorGap::EpochMismatch));
    assert!(cleared.events.is_empty());
    assert_ne!(cleared.next.epoch, old.epoch);
    assert_eq!(cleared.next.sequence, 0);
    store.clear();
    assert_ne!(store.read_page(None, 1).unwrap().next.epoch, cleared.next.epoch);
    let restarted = EventStore::new(2);
    let page = restarted.read_page(Some(&old), 1).unwrap();
    assert_eq!(page.gap, Some(CursorGap::EpochMismatch));
    assert_ne!(page.next.epoch, cleared.next.epoch);
    store.push(event(7));
    let page = store.read_page(Some(&old), 1).unwrap();
    assert_eq!(page.gap, Some(CursorGap::EpochMismatch));
    assert_eq!(page.events[0].sequence, 1);
    let future = EventCursor { sequence: 9, ..page.next };
    let page = store.read_page(Some(&future), 1).unwrap();
    assert_eq!(page.gap, Some(CursorGap::FutureCursor));
    assert_eq!(page.events[0].event.ts, 7);
    assert_eq!(page.next.sequence, 1);
}

#[test]
fn limit_boundaries_reject_without_mutation_and_zero_capacity_stays_legacy() {
    let store = EventStore::new(0);
    for n in 0..3 { store.push(event(n)); }
    let before = store.read_page(None, MAX_EVENT_PAGE_SIZE).unwrap();
    assert_eq!(before.events.len(), 3); // Legacy zero capacity grows, it does not discard.
    let snapshot = store.snapshot();
    for limit in [0, MAX_EVENT_PAGE_SIZE + 1, usize::MAX] {
        assert_eq!(store.read_page(None, limit).unwrap_err(), PageLimitError);
        assert_eq!(store.snapshot(), snapshot);
        assert_eq!(store.read_page(None, MAX_EVENT_PAGE_SIZE).unwrap(), before);
    }
    assert_eq!(store.read_page(None, 1).unwrap().events.len(), 1);
    store.push(event(3));
    assert_eq!(store.read_page(Some(&before.next), 1).unwrap().events[0].sequence, 4);
}

#[test]
fn maximum_page_does_not_skip_the_remainder() {
    let store = EventStore::new(MAX_EVENT_PAGE_SIZE + 1);
    for n in 0..=MAX_EVENT_PAGE_SIZE { store.push(event(n as u64)); }
    let page = store.read_page(None, MAX_EVENT_PAGE_SIZE).unwrap();
    assert_eq!(page.events.len(), MAX_EVENT_PAGE_SIZE);
    assert_eq!(page.next.sequence, MAX_EVENT_PAGE_SIZE as u64);
    let rest = store.read_page(Some(&page.next), MAX_EVENT_PAGE_SIZE).unwrap();
    assert_eq!(rest.events.len(), 1);
    assert_eq!(rest.next, page.highwater);
}

#[test]
fn push_and_read_share_an_atomic_boundary() {
    use std::sync::{mpsc, Arc};
    let store = Arc::new(EventStore::new(2));
    let initial = store.read_page(None, 1).unwrap().next;
    let (push, wait) = mpsc::channel();
    let (done, pushed) = mpsc::channel();
    let writer = Arc::clone(&store);
    let thread = std::thread::spawn(move || {
        for n in 1..=3 {
            wait.recv().unwrap();
            writer.push(event(n));
            done.send(()).unwrap();
        }
    });
    for n in 1..=3 {
        push.send(()).unwrap();
        let during = store.read_page(Some(&initial), 1).unwrap();
        assert!([n - 1, n].contains(&during.highwater.sequence));
        assert_eq!(during.gap, if during.highwater.sequence > 2 { Some(CursorGap::RetentionLoss) } else { None });
        if let Some(record) = during.events.first() {
            assert_eq!(record.sequence, during.highwater.sequence.saturating_sub(1).max(1));
            assert_eq!(during.next.sequence, record.sequence);
            assert_eq!(record.event.ts, record.sequence);
        }
        pushed.recv().unwrap();
        assert_eq!(store.read_page(None, 1).unwrap().highwater.sequence, n);
    }
    thread.join().unwrap();
}
