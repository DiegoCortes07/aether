use super::*;
use crate::model::{Agent, AgentEvent, Kind};
use crate::store::CursorGap;

fn event(ts: u64, detail_len: usize) -> AgentEvent {
    let mut e = AgentEvent::new(Agent::Claude, "s", ts, Kind::ToolStart);
    e.detail = Some("d".repeat(detail_len));
    e
}

fn usage(updated_ms: u64) -> PlanUsage {
    PlanUsage { agent: Agent::Codex, plan: Some("synthetic".into()), windows: vec![], updated_ms, source: "fixture".into() }
}

fn run(request: &Request, events: &EventStore, usage: &UsageStore, capture_enabled: bool) -> Response {
    dispatch(request, &Inputs { events, usage, status: HostStatus { capture_enabled } })
}

fn after(cursor: Option<EventCursor>, limit: u32) -> Request { Request::EventsAfter { cursor, limit } }

fn page(response: Response) -> EventPage {
    match response { Response::Events { page, omitted: 0 } => page, other => panic!("not a page: {other:?}") }
}

#[test]
fn status_reports_epoch_highwater_and_capture_flag() {
    let (events, usages) = (EventStore::new(4), UsageStore::new());
    events.push(event(1, 1));
    let expected = events.read_page(None, 1).unwrap().highwater;
    for flag in [true, false] {
        assert_eq!(run(&Request::Status {}, &events, &usages, flag),
            Response::Status { epoch: expected.epoch.clone(), highwater: 1, capture_enabled: flag });
    }
}

#[test]
fn usage_returns_the_store_snapshot() {
    let (events, usages) = (EventStore::new(1), UsageStore::new());
    usages.set(usage(7));
    assert_eq!(run(&Request::Usage {}, &events, &usages, true), Response::Usage { usage: vec![usage(7)] });
}

#[test]
fn pages_continue_from_next_and_report_gaps() {
    let (events, usages) = (EventStore::new(2), UsageStore::new());
    let origin = events.read_page(None, 1).unwrap().next;
    for n in 1..=3 { events.push(event(n, 1)); }
    let first = page(run(&after(None, 1), &events, &usages, true));
    assert_eq!((first.gap, first.events[0].sequence), (None, 2));
    let second = page(run(&after(Some(first.next.clone()), 1), &events, &usages, true));
    assert_eq!(second.events[0].sequence, 3);
    let lost = page(run(&after(Some(origin.clone()), 1), &events, &usages, true));
    assert_eq!((lost.gap, lost.events[0].sequence), (Some(CursorGap::RetentionLoss), 2));
    let future = EventCursor { sequence: 99, ..first.next.clone() };
    assert_eq!(page(run(&after(Some(future), 1), &events, &usages, true)).gap, Some(CursorGap::FutureCursor));
    events.clear();
    let cleared = page(run(&after(Some(first.next), 1), &events, &usages, true));
    assert_eq!((cleared.gap, cleared.events.len()), (Some(CursorGap::EpochMismatch), 0));
}

#[test]
fn invalid_limits_return_a_fixed_error_and_leave_the_store_unchanged() {
    let (events, usages) = (EventStore::new(2), UsageStore::new());
    events.push(event(1, 1));
    let before = events.read_page(None, 256).unwrap();
    for limit in [0, 257, u32::MAX] {
        assert_eq!(run(&after(None, limit), &events, &usages, true), Response::Error { code: ErrorCode::InvalidLimit });
    }
    assert_eq!(events.read_page(None, 256).unwrap(), before);
}

#[test]
fn byte_budget_halves_the_limit_without_skipping() {
    let (events, usages) = (EventStore::new(256), UsageStore::new());
    for n in 1..=256 { events.push(event(n, 20_000)); }
    let response = run(&after(None, 256), &events, &usages, true);
    assert!(serde_json::to_vec(&response).unwrap().len() <= RESPONSE_BUDGET_BYTES);
    let first = page(response);
    assert_eq!(first.events.len(), 32);
    assert_eq!(first.next.sequence, 32);
    assert_eq!(page(run(&after(Some(first.next), 256), &events, &usages, true)).events[0].sequence, 33);
}

#[test]
fn a_single_oversize_event_is_skipped_and_counted_without_stalling() {
    let (events, usages) = (EventStore::new(4), UsageStore::new());
    events.push(event(1, RESPONSE_BUDGET_BYTES));
    events.push(event(2, 1));
    let Response::Events { page: skipped, omitted } = run(&after(None, 256), &events, &usages, true) else { panic!("not events") };
    assert_eq!((omitted, skipped.events.len(), skipped.next.sequence, skipped.highwater.sequence, skipped.gap), (1, 0, 1, 2, None));
    let next = page(run(&after(Some(skipped.next), 256), &events, &usages, true));
    assert_eq!(next.events.iter().map(|e| e.sequence).collect::<Vec<_>>(), vec![2]);
    assert_eq!(next.next, next.highwater);
}

#[test]
fn an_over_budget_usage_list_is_a_fixed_error() {
    let (events, usages) = (EventStore::new(1), UsageStore::new());
    let mut big = usage(1);
    big.source = "x".repeat(RESPONSE_BUDGET_BYTES);
    usages.set(big);
    assert_eq!(run(&Request::Usage {}, &events, &usages, true), Response::Error { code: ErrorCode::ResponseTooLarge });
}

#[test]
fn events_stored_without_text_are_returned_without_text() {
    let (events, usages) = (EventStore::new(2), UsageStore::new());
    events.push(event(1, 1));
    let page = page(run(&after(None, 1), &events, &usages, false));
    assert_eq!(page.events[0].event.text, None);
    assert!(!serde_json::to_string(&page).unwrap().contains("\"text\""));
}

#[test]
fn wire_json_round_trips_and_rejects_unknown_fields() {
    let cursor = EventCursor { epoch: "e".into(), sequence: 3 };
    for request in [Request::Status {}, Request::Usage {}, Request::Stop {}, after(Some(cursor), 5), after(None, 1)] {
        assert_eq!(serde_json::from_str::<Request>(&serde_json::to_string(&request).unwrap()).unwrap(), request);
    }
    let responses = [Response::Status { epoch: "e".into(), highwater: 0, capture_enabled: false },
        Response::Usage { usage: vec![usage(1)] }, Response::Stopping {}, Response::Error { code: ErrorCode::InvalidLimit }];
    for response in responses {
        assert_eq!(serde_json::from_str::<Response>(&serde_json::to_string(&response).unwrap()).unwrap(), response);
    }
    for bad in [r#"{"type":"status","extra":1}"#, r#"{"type":"events_after","limit":1,"cursor":null,"x":1}"#, r#"{"type":"halt"}"#, r#"{"type":"stop","x":1}"#] {
        assert!(serde_json::from_str::<Request>(bad).is_err(), "{bad}");
    }
}

// The tests below were designed by the independent verifier of U10.

fn events_of(response: Response) -> (EventPage, u32) {
    match response { Response::Events { page, omitted } => (page, omitted), other => panic!("not events: {other:?}") }
}

#[test]
fn drain_mixed_sizes_no_skip_or_duplicate() {
    let (events, usages) = (EventStore::new(300), UsageStore::new());
    let mut state = 12345u64;
    for n in 1..=300u64 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        // 30 KB max keeps a 256-event page over budget (forces halving) without slowing the suite.
        let size = if n == 77 || n == 200 { RESPONSE_BUDGET_BYTES + 5 } else { 10 + (state >> 33) as usize % 30_000 };
        events.push(event(n, size));
    }
    let (mut cursor, mut seen, mut omitted_at) = (None, Vec::new(), Vec::new());
    for _ in 0..2000 {
        let response = run(&after(cursor.clone(), 256), &events, &usages, true);
        assert!(serde_json::to_vec(&response).unwrap().len() <= RESPONSE_BUDGET_BYTES);
        let (page, omitted) = events_of(response);
        assert_eq!(page.gap, None);
        seen.extend(page.events.iter().map(|e| e.sequence));
        if omitted > 0 { assert_eq!((omitted, page.events.len()), (1, 0)); omitted_at.push(page.next.sequence); }
        let done = page.next == page.highwater;
        cursor = Some(page.next);
        if done { break; }
    }
    assert_eq!(cursor.as_ref().map(|c| c.sequence), Some(300));
    assert_eq!(omitted_at, vec![77, 200]);
    assert!(seen.windows(2).all(|w| w[0] < w[1]), "strictly increasing, no duplicates");
    let mut all: Vec<u64> = seen.into_iter().chain(omitted_at).collect();
    all.sort_unstable();
    assert_eq!(all, (1..=300).collect::<Vec<u64>>());
}

#[test]
fn exact_budget_boundary() {
    let size_of = |n: usize| {
        let store = EventStore::new(1);
        store.push(event(1, n));
        let response = Response::Events { page: store.read_page(None, 1).unwrap(), omitted: 0 };
        serde_json::to_vec(&response).unwrap().len()
    };
    let fit = RESPONSE_BUDGET_BYTES - (size_of(1) - 1);
    assert_eq!(size_of(fit), RESPONSE_BUDGET_BYTES);
    let (events, usages) = (EventStore::new(1), UsageStore::new());
    events.push(event(1, fit));
    let (page, omitted) = events_of(run(&after(None, 1), &events, &usages, true));
    assert_eq!((omitted, page.events.len()), (0, 1));
    let (events, usages) = (EventStore::new(1), UsageStore::new());
    events.push(event(1, fit + 1));
    let (page, omitted) = events_of(run(&after(None, 1), &events, &usages, true));
    assert_eq!((omitted, page.events.len(), page.next.sequence), (1, 0, 1));
}

#[test]
fn gap_and_oversize_together() {
    let (events, usages) = (EventStore::new(2), UsageStore::new());
    let origin = events.read_page(None, 1).unwrap().next;
    events.push(event(1, 1));
    events.push(event(2, RESPONSE_BUDGET_BYTES + 5));
    events.push(event(3, 1));
    let (page, omitted) = events_of(run(&after(Some(origin), 256), &events, &usages, true));
    assert_eq!((omitted, page.events.len(), page.next.sequence, page.gap), (1, 0, 2, Some(CursorGap::RetentionLoss)));
}

#[test]
fn request_parsing_matrix() {
    // Unknown fields inside the nested EventCursor are accepted (pre-existing store type, not U10).
    let rejected = [
        r#"{"type":"usage","extra":1}"#,
        r#"{"type":"events_after","cursor":null}"#,
        r#"{"type":"events_after","limit":-1}"#,
        r#"{"type":"events_after","limit":4294967296}"#,
        r#"{"type":"events_after","limit":1.5}"#,
        r#"{"type":"events_after","limit":"1"}"#,
        r#"{"type":"events_after","limit":1,"cursor":{"epoch":"e","sequence":-1}}"#,
        r#"{"type":"Status"}"#,
        r#"{"type":"status","type":"usage"}"#,
        "{}",
        "[]",
    ];
    for bad in rejected { assert!(serde_json::from_str::<Request>(bad).is_err(), "{bad}"); }
    let accepted = [
        (r#"{"type":"status"}"#, Request::Status {}),
        (r#"{"type":"usage"}"#, Request::Usage {}),
        (r#"{"type":"events_after","limit":3}"#, after(None, 3)),
        (r#"{"type":"events_after","limit":3,"cursor":null}"#, after(None, 3)),
    ];
    for (good, expected) in accepted { assert_eq!(serde_json::from_str::<Request>(good).unwrap(), expected, "{good}"); }
}

#[test]
fn empty_store_responses() {
    let (events, usages) = (EventStore::new(2), UsageStore::new());
    let (page, omitted) = events_of(run(&after(None, 256), &events, &usages, true));
    assert_eq!((omitted, page.events.len(), page.next.sequence, page.gap), (0, 0, 0, None));
    assert!(matches!(run(&Request::Status {}, &events, &usages, true), Response::Status { highwater: 0, .. }));
    assert_eq!(run(&Request::Usage {}, &events, &usages, true), Response::Usage { usage: vec![] });
}

#[test]
fn stop_is_acknowledged_without_touching_the_stores() {
    let (events, usages) = (EventStore::new(2), UsageStore::new());
    events.push(event(1, 1));
    let before = events.read_page(None, 10).unwrap();
    assert_eq!(run(&Request::Stop {}, &events, &usages, true), Response::Stopping {});
    assert_eq!(events.read_page(None, 10).unwrap(), before);
}
