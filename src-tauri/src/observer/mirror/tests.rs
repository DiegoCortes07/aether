use super::*;
use crate::model::{Agent, AgentEvent, Kind};
use crate::observer::api::{dispatch, HostStatus, Inputs};
use crate::store::{EventStore, SequencedEvent};
use crate::usage::UsageStore;

fn push(store: &EventStore, ts: u64) { store.push(AgentEvent::new(Agent::Claude, "s", ts, Kind::ToolStart)); }

fn serve(mirror: &Mirror, store: &EventStore) -> Response {
    let usage = UsageStore::new();
    dispatch(&mirror.next_request(), &Inputs { events: store, usage: &usage, status: HostStatus { capture_enabled: true } })
}

fn poll(mirror: &mut Mirror, store: &EventStore, now: u64) -> Outcome { mirror.apply(serve(mirror, store), now) }

fn seqs(events: &[SequencedEvent]) -> Vec<u64> { events.iter().map(|e| e.sequence).collect() }

fn seq(mirror: &Mirror) -> Option<u64> { mirror.cursor().map(|c| c.sequence) }

#[test]
fn first_page_then_continuation() {
    let (store, mut m) = (EventStore::new(10), Mirror::new());
    assert_eq!(m.status(), Status::NotConnected);
    assert_eq!(m.next_request(), Request::EventsAfter { cursor: None, limit: PAGE_LIMIT });
    assert!(PAGE_LIMIT as usize <= MAX_EVENT_PAGE_SIZE);
    for n in 1..=5 { push(&store, n); }
    let out = poll(&mut m, &store, 100);
    assert_eq!((seqs(&out.events), out.clear_store, seq(&m)), (vec![1, 2, 3, 4, 5], false, Some(5)));
    assert_eq!(m.status(), Status::Live { at_ms: 100 });
    assert_eq!(m.epoch(), Some(m.cursor().unwrap().epoch.as_str()));
    for n in 6..=7 { push(&store, n); }
    let out = poll(&mut m, &store, 200);
    assert_eq!((seqs(&out.events), seq(&m), m.status()), (vec![6, 7], Some(7), Status::Live { at_ms: 200 }));
    assert_eq!(out.counters.events_applied, 7);
    assert!(poll(&mut m, &store, 300).events.is_empty());
}

#[test]
fn short_pages_and_omitted_events_drain_to_the_highwater_not_the_requested_count() {
    let (store, mut mirror) = (EventStore::new(8), Mirror::new());
    for n in 1..=4 { push(&store, n); }
    // The server can shrink a page to fit its byte budget.
    let page = store.read_page(None, 2).unwrap();
    let out = mirror.apply(Response::Events { page, omitted: 0 }, 1);
    assert_eq!((seqs(&out.events), out.counters.behind, out.drain), (vec![1, 2], 2, true));
    let mut page = store.read_page(mirror.cursor(), 1).unwrap();
    page.events.clear();
    let out = mirror.apply(Response::Events { page, omitted: 1 }, 2);
    assert_eq!((out.counters.behind, out.drain, seq(&mirror)), (1, true, Some(3)));
    let out = poll(&mut mirror, &store, 3);
    assert_eq!((seqs(&out.events), out.counters.behind, out.drain), (vec![4], 0, false));
    let mut page = store.read_page(mirror.cursor(), 1).unwrap();
    page.highwater.sequence += 10;
    let out = mirror.apply(Response::Events { page, omitted: 0 }, 4);
    assert!(!out.drain, "a non-advancing peer cannot spin the client");
}

#[test]
fn a_broken_exchange_retries_smaller_at_the_same_cursor_and_recovers() {
    let (store, mut mirror) = (EventStore::new(8), Mirror::new());
    push(&store, 1);
    poll(&mut mirror, &store, 1);
    let before = mirror.cursor().cloned();
    for _ in 0..12 { mirror.on_transport_error(TransportError::Broken, 2); }
    assert_eq!(mirror.next_request(), Request::EventsAfter { cursor: before, limit: 1 });
    for n in 2..=4 { push(&store, n); }
    let out = poll(&mut mirror, &store, 3);
    assert_eq!((seqs(&out.events), out.drain), (vec![2], true));
    assert_eq!(seqs(&poll(&mut mirror, &store, 4).events), vec![3, 4]);
    assert_eq!(mirror.next_request(), Request::EventsAfter { cursor: mirror.cursor().cloned(), limit: PAGE_LIMIT });
}

#[test]
fn omitted_is_counted_and_cursor_still_advances() {
    let (store, mut m) = (EventStore::new(10), Mirror::new());
    push(&store, 1);
    let Response::Events { mut page, .. } = serve(&m, &store) else { panic!() };
    page.events.clear();
    page.next.sequence = 1;
    let out = m.apply(Response::Events { page, omitted: 2 }, 5);
    assert_eq!((out.omitted, out.counters.omitted, seq(&m)), (2, 2, Some(1)));
    assert_eq!(m.status(), Status::Live { at_ms: 5 });
}

#[test]
fn retention_loss_is_accepted_recorded_and_cleared_by_a_clean_page() {
    let (store, mut m) = (EventStore::new(3), Mirror::new());
    for n in 1..=2 { push(&store, n); }
    poll(&mut m, &store, 1);
    for n in 3..=7 { push(&store, n); }
    let out = poll(&mut m, &store, 2);
    assert_eq!((seqs(&out.events), out.clear_store, seq(&m)), (vec![5, 6, 7], false, Some(7)));
    assert_eq!(out.counters.retention_losses, 1);
    assert_eq!(m.status(), Status::Gap { at_ms: 2, cause: CursorGap::RetentionLoss });
    poll(&mut m, &store, 3);
    assert_eq!(m.status(), Status::Live { at_ms: 3 });
    assert_eq!(m.counters().retention_losses, 1);
}

#[test]
fn epoch_mismatch_clears_discards_the_page_and_refetches_from_none() {
    let (store, mut m) = (EventStore::new(10), Mirror::new());
    push(&store, 1);
    poll(&mut m, &store, 1);
    store.clear();
    push(&store, 2);
    let out = poll(&mut m, &store, 2);
    assert!(out.clear_store && out.events.is_empty());
    assert_eq!((m.cursor(), m.epoch(), m.counters().epoch_resets), (None, None, 1));
    assert_eq!(m.counters().events_applied, 1, "discarded events are not counted");
    assert_eq!(m.status(), Status::Gap { at_ms: 2, cause: CursorGap::EpochMismatch });
    let out = poll(&mut m, &store, 3);
    assert_eq!((seqs(&out.events), out.clear_store, m.status()), (vec![1], false, Status::Live { at_ms: 3 }));
}

#[test]
fn future_cursor_clears_and_resets() {
    let (store, mut m) = (EventStore::new(10), Mirror::new());
    push(&store, 1);
    let Response::Events { mut page, omitted } = serve(&m, &store) else { panic!() };
    page.next.sequence = 9;
    m.apply(Response::Events { page, omitted }, 1);
    let out = poll(&mut m, &store, 2);
    assert!(out.clear_store && out.events.is_empty());
    assert_eq!((m.cursor(), m.counters().epoch_resets), (None, 1));
    assert_eq!(m.status(), Status::Gap { at_ms: 2, cause: CursorGap::FutureCursor });
}

#[test]
fn inconsistent_epoch_without_a_gap_is_treated_as_a_reset() {
    let (store, mut m) = (EventStore::new(10), Mirror::new());
    push(&store, 1);
    poll(&mut m, &store, 1);
    let Response::Events { mut page, omitted } = serve(&m, &store) else { panic!() };
    page.next.epoch = "other".into();
    let out = m.apply(Response::Events { page, omitted }, 2);
    assert!(out.clear_store && m.cursor().is_none());
    assert_eq!(m.status(), Status::Gap { at_ms: 2, cause: CursorGap::EpochMismatch });
}

#[test]
fn error_and_unexpected_responses_leave_state_alone() {
    let (store, mut m) = (EventStore::new(10), Mirror::new());
    push(&store, 1);
    poll(&mut m, &store, 1);
    let before = m.cursor().cloned();
    let out = m.apply(Response::Error { code: ErrorCode::Internal }, 2);
    assert!(out.events.is_empty() && !out.clear_store);
    assert_eq!((m.cursor().cloned(), m.status()), (before.clone(), Status::ObserverError));
    assert_eq!((m.last_error(), m.consecutive_failures(), m.counters().errors), (Some(ErrorKind::Observer(ErrorCode::Internal)), 1, 1));
    m.apply(Response::Stopping {}, 3);
    assert_eq!((m.cursor().cloned(), m.status(), m.last_error()), (before, Status::Rejected, Some(ErrorKind::Unexpected)));
    assert_eq!((m.consecutive_failures(), m.counters().errors), (2, 2));
}

#[test]
fn transport_errors_map_to_distinct_statuses() {
    let table = [
        (TransportError::Busy, Status::ObserverBusy),
        (TransportError::Unavailable, Status::ObserverUnavailable),
        (TransportError::Rejected, Status::Rejected),
        (TransportError::Broken, Status::Disconnected),
    ];
    for (kind, status) in table {
        let (store, mut m) = (EventStore::new(4), Mirror::new());
        push(&store, 1);
        poll(&mut m, &store, 1);
        m.on_transport_error(kind, 9);
        assert_eq!((m.status(), m.consecutive_failures(), m.last_error()), (status, 1, Some(ErrorKind::Transport(kind))));
        assert_eq!(seq(&m), Some(1), "cursor survives a transport failure");
        assert!(!matches!(m.status(), Status::Live { .. }));
    }
}

#[test]
fn backoff_grows_caps_and_resets_after_success() {
    let (store, mut m) = (EventStore::new(4), Mirror::new());
    assert_eq!(m.retry_delay_ms(), 0);
    let mut delays = vec![];
    for i in 0..9 {
        m.on_transport_error(TransportError::Busy, i);
        delays.push(m.retry_delay_ms());
    }
    assert_eq!(delays, [500, 1000, 2000, 4000, 8000, 16000, 30000, 30000, 30000]);
    for _ in 0..200 { m.on_transport_error(TransportError::Unavailable, 0); }
    assert_eq!(m.retry_delay_ms(), BACKOFF_CAP_MS);
    poll(&mut m, &store, 50);
    assert_eq!((m.retry_delay_ms(), m.consecutive_failures()), (0, 0));
    assert_eq!(m.status(), Status::Live { at_ms: 50 });
}

#[test]
fn long_mixed_run_stays_monotonic_and_converges() {
    let (mut store, mut m) = (EventStore::new(4), Mirror::new());
    let (mut local, mut ts, mut rng) = (Vec::<u64>::new(), 0u64, 7u64);
    for step in 0..600u64 {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        match (rng >> 33) % 8 {
            0 => store.clear(),
            1 => store = EventStore::new(4),
            2 => m.on_transport_error(TransportError::Broken, step),
            3 => { m.apply(Response::Error { code: ErrorCode::Internal }, step); }
            n => for _ in 0..n - 3 { ts += 1; push(&store, ts); },
        }
        let before = m.cursor().cloned();
        let out = poll(&mut m, &store, step);
        if out.clear_store { local.clear(); }
        local.extend(out.events.iter().map(|e| e.event.ts));
        if let (Some(a), Some(b)) = (before, m.cursor()) {
            if a.epoch == b.epoch { assert!(b.sequence >= a.sequence, "step {step}"); }
        }
        assert!(matches!(m.status(), Status::Live { .. } | Status::Gap { .. }));
    }
    while !poll(&mut m, &store, 999).events.is_empty() {}
    let retained: Vec<u64> = store.snapshot().iter().map(|e| e.ts).collect();
    assert!(local.ends_with(&retained), "{local:?} vs {retained:?}");
}

fn expected_delay(n: u32) -> u64 { if n == 0 { 0 } else { ((BACKOFF_BASE_MS as u128) << (n - 1).min(100)).min(BACKOFF_CAP_MS as u128) as u64 } }

// Designed by the independent verifier (F1).
#[test]
fn backoff_matches_formula_for_every_failure_count() {
    let mut m = Mirror::new();
    for n in 1..=130u32 {
        m.on_transport_error(TransportError::Unavailable, 0);
        assert_eq!(m.retry_delay_ms(), expected_delay(n), "failures={n}");
    }
}

#[test]
fn last_ok_time_survives_failures_and_resets_pages_count() {
    let (store, mut m) = (EventStore::new(4), Mirror::new());
    assert_eq!(m.last_ok_at_ms(), None);
    m.on_transport_error(TransportError::Busy, 5);
    assert_eq!(m.last_ok_at_ms(), None);
    push(&store, 1);
    poll(&mut m, &store, 10);
    m.on_transport_error(TransportError::Broken, 20);
    m.apply(Response::Error { code: ErrorCode::Internal }, 30);
    assert_eq!(m.last_ok_at_ms(), Some(10));
    store.clear();
    poll(&mut m, &store, 40); // reset page is a successful Events response
    assert_eq!(m.last_ok_at_ms(), Some(40));
}

// P2–P7 below were designed by the independent verifier.
#[test]
fn p2_refetch_after_observer_restart_converges_to_snapshot() {
    let (mut store, mut m) = (EventStore::new(10), Mirror::new());
    let mut local = vec![];
    for n in 1..=3 { push(&store, n); }
    local.extend(poll(&mut m, &store, 1).events.iter().map(|e| e.event.ts));
    store = EventStore::new(10);
    for n in 10..=12 { push(&store, n); }
    for now in 2..5 {
        let out = poll(&mut m, &store, now);
        if out.clear_store { local.clear(); }
        local.extend(out.events.iter().map(|e| e.event.ts));
    }
    assert_eq!(local, store.snapshot().iter().map(|e| e.ts).collect::<Vec<_>>());
}

#[test]
fn p3_empty_pages_cause_no_spurious_reset() {
    let (store, mut m) = (EventStore::new(10), Mirror::new());
    let out = poll(&mut m, &store, 1);
    assert!(!out.clear_store && out.events.is_empty());
    assert_eq!((m.counters().epoch_resets, m.status()), (0, Status::Live { at_ms: 1 }));
    push(&store, 1);
    poll(&mut m, &store, 2);
    store.clear();
    assert!(poll(&mut m, &store, 3).clear_store); // reset
    let out = poll(&mut m, &store, 4); // empty refetch from None
    assert!(!out.clear_store);
    assert_eq!((m.counters().epoch_resets, m.status()), (1, Status::Live { at_ms: 4 }));
    assert!(!poll(&mut m, &store, 5).clear_store);
    assert_eq!(m.counters().epoch_resets, 1);
}

#[test]
fn p4_p5_one_retention_loss_per_gap_page_and_gap_clears() {
    let (store, mut m) = (EventStore::new(2), Mirror::new());
    push(&store, 1);
    poll(&mut m, &store, 1);
    for round in 1..=3u64 {
        for n in 0..5 { push(&store, round * 10 + n); }
        poll(&mut m, &store, round * 100);
        assert_eq!(m.counters().retention_losses, round);
        assert!(matches!(m.status(), Status::Gap { cause: CursorGap::RetentionLoss, .. }));
        poll(&mut m, &store, round * 100 + 1);
        assert_eq!(m.status(), Status::Live { at_ms: round * 100 + 1 });
        assert_eq!(m.counters().retention_losses, round);
    }
}

#[test]
fn p6_omitted_on_a_reset_page_adds_nothing_and_refetch_recounts_once() {
    let (store, mut m) = (EventStore::new(10), Mirror::new());
    push(&store, 1);
    poll(&mut m, &store, 1);
    store.clear();
    let Response::Events { page, .. } = serve(&m, &store) else { panic!() };
    let out = m.apply(Response::Events { page, omitted: 3 }, 2);
    assert!(out.clear_store);
    assert_eq!((out.omitted, m.counters().omitted), (0, 0));
    let Response::Events { page, .. } = serve(&m, &store) else { panic!() };
    m.apply(Response::Events { page, omitted: 3 }, 3);
    assert_eq!(m.counters().omitted, 3);
}

#[test]
fn p7_persistent_errors_keep_counting_and_good_page_resets_backoff() {
    let (store, mut m) = (EventStore::new(4), Mirror::new());
    let mut delays = vec![];
    for i in 0..5 {
        m.apply(Response::Error { code: ErrorCode::Internal }, i);
        delays.push(m.retry_delay_ms());
    }
    assert_eq!(delays, [500, 1000, 2000, 4000, 8000]);
    assert_eq!(m.consecutive_failures(), 5);
    poll(&mut m, &store, 9);
    assert_eq!((m.retry_delay_ms(), m.consecutive_failures()), (0, 0));
}
