use super::*;
use crate::model::{Agent, AgentEvent, Kind};
use crate::store::CursorGap;
use crate::observer::build_id::BUILD_ID;
use crate::usage::{OauthState, OauthStatus};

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
            Response::Status { epoch: expected.epoch.clone(), highwater: 1, capture_enabled: flag, write_failures: None, build: Some(BUILD_ID.to_owned()), feed: None });
    }
}

#[test]
fn usage_returns_the_store_snapshot() {
    let (events, usages) = (EventStore::new(1), UsageStore::new());
    usages.set(usage(7));
    assert_eq!(run(&Request::Usage {}, &events, &usages, true), Response::Usage { usage: vec![usage(7)], claude_status: None, agy_status: None });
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
    let responses = [Response::Status { epoch: "e".into(), highwater: 0, capture_enabled: false, write_failures: None, build: None, feed: None },
        Response::Usage { usage: vec![usage(1)], claude_status: None, agy_status: None }, Response::Stopping {}, Response::Error { code: ErrorCode::InvalidLimit }];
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
    assert_eq!(run(&Request::Usage {}, &events, &usages, true), Response::Usage { usage: vec![], claude_status: None, agy_status: None });
}

#[test]
fn stop_is_acknowledged_without_touching_the_stores() {
    let (events, usages) = (EventStore::new(2), UsageStore::new());
    events.push(event(1, 1));
    let before = events.read_page(None, 10).unwrap();
    assert_eq!(run(&Request::Stop {}, &events, &usages, true), Response::Stopping {});
    assert_eq!(events.read_page(None, 10).unwrap(), before);
}

fn claude_status() -> ClaudeUsageStatus {
    ClaudeUsageStatus::default().with_oauth(OauthStatus { state: OauthState::RateLimited, retry_in_mins: Some(3) }, 5)
}

fn run_with(request: &Request, events: &EventStore, usage: &UsageStore, claude: Option<ClaudeUsageStatus>) -> Response {
    dispatch_with(request, &Inputs { events, usage, status: HostStatus { capture_enabled: true } }, claude, None, None, None, None)
}

#[test]
fn usage_carries_the_claude_status_when_the_host_has_one() {
    let (events, usages) = (EventStore::new(1), UsageStore::new());
    usages.set(usage(7));
    assert_eq!(run_with(&Request::Usage {}, &events, &usages, Some(claude_status())),
        Response::Usage { usage: vec![usage(7)], claude_status: Some(claude_status()), agy_status: None });
    assert_eq!(run_with(&Request::Usage {}, &events, &usages, None), Response::Usage { usage: vec![usage(7)], claude_status: None, agy_status: None });
}

#[test]
fn the_status_does_not_change_other_responses() {
    let (events, usages) = (EventStore::new(2), UsageStore::new());
    events.push(event(1, 1));
    for request in [Request::Status {}, after(None, 10), Request::Stop {}] {
        assert_eq!(run_with(&request, &events, &usages, Some(claude_status())), run(&request, &events, &usages, true));
    }
}

#[test]
fn a_usage_frame_without_the_field_still_decodes_and_none_is_not_serialized() {
    let old = r#"{"type":"usage","usage":[]}"#;
    assert_eq!(serde_json::from_str::<Response>(old).unwrap(), Response::Usage { usage: vec![], claude_status: None, agy_status: None });
    assert_eq!(serde_json::to_string(&Response::Usage { usage: vec![], claude_status: None, agy_status: None }).unwrap(), old);
}

#[test]
fn a_usage_frame_with_the_status_round_trips() {
    let response = Response::Usage { usage: vec![usage(1)], claude_status: Some(claude_status()), agy_status: None };
    let json = serde_json::to_string(&response).unwrap();
    assert!(json.contains(r#""claude_status":{"state":"waitingForStatusline","lastReceivedMs":null,"oauth":{"state":"rateLimited","retryInMins":3}}"#), "{json}");
    assert_eq!(serde_json::from_str::<Response>(&json).unwrap(), response);
}

/// The serialized `ClaudeUsageStatus`: literals captured from the Serialize output
/// that existed before `Deserialize` was added.
#[test]
fn the_status_json_is_pinned() {
    let full = ClaudeUsageStatus::received(true, 5).with_oauth(OauthStatus { state: OauthState::RateLimited, retry_in_mins: Some(3) }, 9);
    assert_eq!(serde_json::to_string(&full).unwrap(), r#"{"state":"available","lastReceivedMs":5,"oauth":{"state":"rateLimited","retryInMins":3}}"#);
    assert_eq!(serde_json::to_string(&ClaudeUsageStatus::default()).unwrap(), r#"{"state":"waitingForStatusline","lastReceivedMs":null}"#);
    assert_eq!(serde_json::to_string(&ClaudeUsageStatus::received(false, 8)).unwrap(), r#"{"state":"connectedWithoutLimits","lastReceivedMs":8}"#);
    for status in [full, ClaudeUsageStatus::default(), ClaudeUsageStatus::received(false, 8)] {
        assert_eq!(serde_json::from_str::<ClaudeUsageStatus>(&serde_json::to_string(&status).unwrap()).unwrap(), status);
    }
}

#[test]
fn the_budget_is_unchanged_and_counts_the_status() {
    assert_eq!(RESPONSE_BUDGET_BYTES, MAX_FRAME_BYTES - 64 * 1024);
    let small = serde_json::to_vec(&Response::Usage { usage: vec![], claude_status: Some(claude_status()), agy_status: None }).unwrap();
    assert!(small.len() < 256);
    let (events, usages) = (EventStore::new(1), UsageStore::new());
    let mut big = usage(1);
    big.plan = Some("x".repeat(RESPONSE_BUDGET_BYTES));
    usages.set(big);
    assert_eq!(run_with(&Request::Usage {}, &events, &usages, Some(claude_status())), Response::Error { code: ErrorCode::ResponseTooLarge });
}

// Designed by the independent verifier.
#[test]
fn a_baseline_frame_decodes_and_a_status_frame_is_tolerated_by_an_old_reader() {
    let baseline = r#"{"type":"usage","usage":[{"agent":"claude","plan":"ppp","windows":[],"updatedMs":77,"source":"probe"}]}"#;
    let r: Response = serde_json::from_str(baseline).unwrap();
    assert_eq!(serde_json::to_string(&r).unwrap(), baseline, "None re-encodes byte-identically");
    #[derive(Deserialize)] #[serde(tag = "type", rename_all = "snake_case")]
    enum Old { Usage { usage: Vec<PlanUsage> }, #[allow(dead_code)] Status {} }
    let with = serde_json::to_string(&Response::Usage { usage: vec![usage(1)], claude_status: Some(claude_status()), agy_status: None }).unwrap();
    assert!(matches!(serde_json::from_str::<Old>(&with).unwrap(), Old::Usage { usage } if usage.len() == 1));
}

// Designed by the independent verifier.
#[test]
fn the_status_is_counted_in_the_budget_boundary() {
    let (events, usages) = (EventStore::new(1), UsageStore::new());
    let len0 = |c: Option<ClaudeUsageStatus>| serde_json::to_vec(&Response::Usage { usage: vec![{ let mut u = usage(1); u.plan = Some(String::new()); u }], claude_status: c, agy_status: None }).unwrap().len();
    let max = RESPONSE_BUDGET_BYTES - len0(Some(claude_status()));
    for (n, fits) in [(max, true), (max + 1, false)] {
        let mut u = usage(1); u.plan = Some("p".repeat(n)); usages.set(u);
        assert_eq!(matches!(run_with(&Request::Usage {}, &events, &usages, Some(claude_status())), Response::Usage { .. }), fits, "n={n}");
    }
}

fn status_with(write_failures: Option<u64>) -> Response {
    let events = EventStore::new(1);
    dispatch_with(&Request::Status {}, &Inputs { events: &events, usage: &UsageStore::new(), status: HostStatus { capture_enabled: true } }, None, None, write_failures, None, None)
}


#[test]
fn status_carries_the_hosts_write_failures_only_when_it_has_them() {
    let with = status_with(Some(3));
    assert!(matches!(&with, Response::Status { write_failures: Some(3), capture_enabled: true, highwater: 0, .. }));
    assert!(matches!(status_with(Some(0)), Response::Status { write_failures: Some(0), .. }), "zero is a value, not absence");
    assert!(matches!(status_with(None), Response::Status { write_failures: None, .. }));
}

#[test]
fn the_write_failures_field_is_additive_on_the_wire() {
    let with = Response::Status { epoch: "e".into(), highwater: 4, capture_enabled: true, write_failures: Some(2), build: None, feed: None };
    let json = serde_json::to_string(&with).unwrap();
    assert_eq!(json, r#"{"type":"status","epoch":"e","highwater":4,"capture_enabled":true,"write_failures":2}"#);
    assert_eq!(serde_json::from_str::<Response>(&json).unwrap(), with);
    let none = Response::Status { epoch: "e".into(), highwater: 4, capture_enabled: true, write_failures: None, build: None, feed: None };
    let old = r#"{"type":"status","epoch":"e","highwater":4,"capture_enabled":true}"#;
    assert_eq!(serde_json::to_string(&none).unwrap(), old, "None is never serialized");
    assert_eq!(serde_json::from_str::<Response>(old).unwrap(), none, "a frame from an older observer still decodes");
}

#[test]
fn an_older_reader_tolerates_the_new_field() {
    #[derive(Deserialize, Debug, PartialEq)] #[serde(tag = "type", rename_all = "snake_case")]
    enum Old { Status { epoch: String, highwater: u64, capture_enabled: bool }, #[allow(dead_code)] Usage {} }
    let json = serde_json::to_string(&status_with(Some(5))).unwrap();
    let Old::Status { epoch, highwater, capture_enabled } = serde_json::from_str(&json).unwrap() else { panic!("not status") };
    assert!(!epoch.is_empty());
    assert_eq!((highwater, capture_enabled), (0, true));
}

// Designed by the independent verifier.
#[test]
fn status_frame_is_additive_in_bytes() {
    let none = Response::Status { epoch: "e".into(), highwater: 5, capture_enabled: true, write_failures: None, build: None, feed: None };
    let some = Response::Status { epoch: "e".into(), highwater: 5, capture_enabled: true, write_failures: Some(7), build: None, feed: None };
    const OLD: &str = r#"{"type":"status","epoch":"e","highwater":5,"capture_enabled":true}"#;
    assert_eq!(serde_json::to_string(&none).unwrap(), OLD);
    assert_eq!(serde_json::to_string(&some).unwrap(), r#"{"type":"status","epoch":"e","highwater":5,"capture_enabled":true,"write_failures":7}"#);
    assert_eq!(serde_json::from_str::<Response>(OLD).unwrap(), none);
    assert_eq!(serde_json::from_str::<Response>(r#"{"type":"status","epoch":"e","highwater":5,"capture_enabled":true,"write_failures":null}"#).unwrap(), none);
    for hostile in ["-1", "\"x\"", "1.5", "18446744073709551616", "[]"] {
        let frame = format!(r#"{{"type":"status","epoch":"e","highwater":5,"capture_enabled":true,"write_failures":{hostile}}}"#);
        assert!(serde_json::from_str::<Response>(&frame).is_err(), "{hostile}");
    }
    assert_eq!(serde_json::to_string(&Request::Status {}).unwrap(), r#"{"type":"status"}"#);
    assert!(serde_json::from_str::<Request>(r#"{"type":"status","write_failures":1}"#).is_err());
}

#[test]
fn status_carries_the_build_of_the_serving_binary() {
    assert!(matches!(status_with(None), Response::Status { build: Some(ref b), .. } if b == BUILD_ID));
}

#[test]
fn the_build_field_is_additive_on_the_wire() {
    let with = Response::Status { epoch: "e".into(), highwater: 1, capture_enabled: true, write_failures: None, build: Some("abc123".into()), feed: None };
    let json = serde_json::to_string(&with).unwrap();
    assert_eq!(json, r#"{"type":"status","epoch":"e","highwater":1,"capture_enabled":true,"build":"abc123"}"#);
    assert_eq!(serde_json::from_str::<Response>(&json).unwrap(), with);
    let none = Response::Status { epoch: "e".into(), highwater: 1, capture_enabled: true, write_failures: None, build: None, feed: None };
    let old = r#"{"type":"status","epoch":"e","highwater":1,"capture_enabled":true}"#;
    assert_eq!(serde_json::to_string(&none).unwrap(), old, "None is never serialized");
    assert_eq!(serde_json::from_str::<Response>(old).unwrap(), none, "an older observer's frame has no build");
}

fn status_feed(feed: Option<&CoverageSnapshot>) -> Response {
    let events = EventStore::new(1);
    dispatch_with(&Request::Status {}, &Inputs { events: &events, usage: &UsageStore::new(), status: HostStatus { capture_enabled: true } }, None, None, None, feed, None)
}

fn snapshot_of(n: usize) -> CoverageSnapshot {
    use crate::agent_feed::{schedule::{Source, StreamKey}, Coverage};
    std::sync::Arc::new(std::sync::Mutex::new((0..n).map(|i| (StreamKey { source: Source::Claude, session_id: format!("s{i}"), actor_id: None }, Coverage::Complete)).collect()))
}

#[test]
fn status_carries_the_feed_coverage_only_when_the_host_has_a_feed() {
    assert!(matches!(status_feed(None), Response::Status { feed: None, .. }), "no feed worker: the field is absent, not empty");
    let snapshot = snapshot_of(2);
    let Response::Status { feed: Some(streams), .. } = status_feed(Some(&snapshot)) else { panic!("no feed") };
    assert_eq!(streams.iter().map(|s| (s.source.as_str(), s.session.as_str(), s.status.as_str())).collect::<Vec<_>>(), [("claude", "s0", "complete"), ("claude", "s1", "complete")]);
    assert!(matches!(status_feed(Some(&snapshot_of(0))), Response::Status { feed: Some(ref f), .. } if f.is_empty()), "a worker without a pass yet is empty, not absent");
}

#[test]
fn the_feed_never_exceeds_its_bound_nor_the_frame_budget() {
    let response = status_feed(Some(&snapshot_of(10_000)));
    let Response::Status { feed: Some(ref streams), .. } = response else { panic!("no feed") };
    assert_eq!(streams.len(), crate::observer::feed_wire::MAX_STREAMS);
    assert!(serde_json::to_vec(&response).unwrap().len() <= RESPONSE_BUDGET_BYTES);
}

#[test]
fn the_feed_field_is_additive_on_the_wire_both_ways() {
    use crate::observer::feed_wire::FeedStream;
    let with = Response::Status { epoch: "e".into(), highwater: 1, capture_enabled: true, write_failures: None, build: None,
        feed: Some(vec![FeedStream { source: "codex".into(), session: "s".into(), actor: Some("a".into()), status: "stalled".into() }]) };
    let json = serde_json::to_string(&with).unwrap();
    assert_eq!(json, r#"{"type":"status","epoch":"e","highwater":1,"capture_enabled":true,"feed":[{"source":"codex","session":"s","actor":"a","status":"stalled"}]}"#);
    assert_eq!(serde_json::from_str::<Response>(&json).unwrap(), with, "a new peer reads a new frame");
    let none = Response::Status { epoch: "e".into(), highwater: 1, capture_enabled: true, write_failures: None, build: None, feed: None };
    let old = r#"{"type":"status","epoch":"e","highwater":1,"capture_enabled":true}"#;
    assert_eq!(serde_json::to_string(&none).unwrap(), old, "a new observer without a feed sends exactly the old frame");
    assert_eq!(serde_json::from_str::<Response>(old).unwrap(), none, "a new client reads an old observer's frame as absent");
    // An older client has the same enum without the field and no `deny_unknown_fields` on responses: it ignores it.
    #[derive(Debug, Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    enum OldResponse { Status { epoch: String, highwater: u64, capture_enabled: bool } }
    let OldResponse::Status { epoch, highwater, capture_enabled } = serde_json::from_str(&json).unwrap();
    assert_eq!((epoch.as_str(), highwater, capture_enabled), ("e", 1, true));
}
