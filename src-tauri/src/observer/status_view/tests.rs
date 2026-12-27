use super::*;
use crate::observer::mirror::{Counters, End, Report, Status};
use crate::store::CursorGap;

fn counters() -> Counters { Counters { events_applied: 12, omitted: 1, retention_losses: 2, epoch_resets: 3, errors: 9, behind: 0 } }

fn report(status: Status, ended: Option<End>) -> Report {
    Report { ended, status, counters: counters(), last_ok_at_ms: Some(4000), consecutive_failures: 0 }
}

fn mirror_json(report: &Report) -> String { serde_json::to_string(&MirrorView::from_report(report)).unwrap() }

const TAIL: &str = r#""lastOkAtMs":4000,"consecutiveFailures":0,"eventsApplied":12,"omitted":1,"retentionLosses":2,"epochResets":3}"#;

#[test]
fn live_reports_when_the_last_poll_succeeded() {
    assert_eq!(mirror_json(&report(Status::Live { at_ms: 5000 }, None)),
        format!(r#"{{"status":"live","atMs":5000,"gapCause":null,"endedReason":null,{TAIL}"#));
}

#[test]
fn a_gap_names_its_cause_with_a_fixed_word() {
    for (cause, word) in [(CursorGap::RetentionLoss, "retentionLoss"), (CursorGap::EpochMismatch, "epochMismatch"), (CursorGap::FutureCursor, "futureCursor")] {
        assert_eq!(mirror_json(&report(Status::Gap { at_ms: 6000, cause }, None)),
            format!(r#"{{"status":"gap","atMs":6000,"gapCause":"{word}","endedReason":null,{TAIL}"#));
    }
}

#[test]
fn every_failure_state_has_its_own_word_and_no_time_or_cause() {
    for (status, word) in [
        (Status::NotConnected, "notConnected"), (Status::ObserverBusy, "busy"), (Status::ObserverUnavailable, "unavailable"),
        (Status::Rejected, "rejected"), (Status::Disconnected, "disconnected"), (Status::ObserverError, "observerError"),
    ] {
        assert_eq!(mirror_json(&report(status, None)),
            format!(r#"{{"status":"{word}","atMs":null,"gapCause":null,"endedReason":null,{TAIL}"#));
    }
}

#[test]
fn a_final_report_says_why_the_loop_ended() {
    assert_eq!(mirror_json(&report(Status::Live { at_ms: 5000 }, Some(End::Stopped))),
        format!(r#"{{"status":"live","atMs":5000,"gapCause":null,"endedReason":"stopped",{TAIL}"#));
    assert_eq!(mirror_json(&report(Status::ObserverBusy, Some(End::Panicked))),
        format!(r#"{{"status":"busy","atMs":null,"gapCause":null,"endedReason":"panicked",{TAIL}"#));
}

#[test]
fn counters_and_failures_are_copied_and_a_missing_last_ok_stays_null() {
    let r = Report { ended: None, status: Status::ObserverUnavailable, counters: Counters::default(), last_ok_at_ms: None, consecutive_failures: 7 };
    assert_eq!(mirror_json(&r),
        r#"{"status":"unavailable","atMs":null,"gapCause":null,"endedReason":null,"lastOkAtMs":null,"consecutiveFailures":7,"eventsApplied":0,"omitted":0,"retentionLosses":0,"epochResets":0}"#);
}

#[test]
fn a_client_view_combines_mirror_merge_and_observer_facts() {
    let view = ObserverView::client(
        Some(&report(Status::Live { at_ms: 5000 }, None)), true, Some(ObserverFacts { capture_enabled: true, write_failures: Some(2), build: None }));
    assert_eq!(serde_json::to_string(&view).unwrap(), format!(
        r#"{{"mode":"client","mirror":{{"status":"live","atMs":5000,"gapCause":null,"endedReason":null,{TAIL},"usageMergeRunning":true,"observer":{{"captureEnabled":true,"writeFailures":2}},"launch":null}}"#));
}

#[test]
fn a_client_before_any_report_or_fetch_has_nulls_and_an_old_observer_has_no_write_failures() {
    assert_eq!(serde_json::to_string(&ObserverView::client(None, false, None)).unwrap(),
        r#"{"mode":"client","mirror":null,"usageMergeRunning":false,"observer":null,"launch":null}"#);
    let old = ObserverView::client(None, true, Some(ObserverFacts { capture_enabled: false, write_failures: None, build: None }));
    assert_eq!(serde_json::to_string(&old).unwrap(),
        r#"{"mode":"client","mirror":null,"usageMergeRunning":true,"observer":{"captureEnabled":false,"writeFailures":null},"launch":null}"#);
}

#[test]
fn the_view_only_ever_contains_fixed_words_and_numbers() {
    let words = ["live", "gap", "busy", "unavailable", "rejected", "disconnected", "observerError", "notConnected",
        "retentionLoss", "epochMismatch", "futureCursor", "stopped", "panicked", "owner", "client", "unguarded"];
    let causes = [CursorGap::RetentionLoss, CursorGap::EpochMismatch, CursorGap::FutureCursor];
    let mut statuses = vec![Status::NotConnected, Status::Live { at_ms: 1 }, Status::ObserverBusy, Status::ObserverUnavailable,
        Status::Rejected, Status::Disconnected, Status::ObserverError];
    statuses.extend(causes.map(|cause| Status::Gap { at_ms: 1, cause }));
    for status in statuses {
        for ended in [None, Some(End::Stopped), Some(End::Panicked)] {
            let value = serde_json::to_value(ObserverView::client(Some(&report(status, ended)), true, None)).unwrap();
            let mut strings = vec![];
            collect_strings(&value, &mut strings);
            for s in strings { assert!(words.contains(&s.as_str()), "unexpected text {s:?} in {value}"); }
        }
    }
}

fn collect_strings(value: &serde_json::Value, out: &mut Vec<String>) {
    match value {
        serde_json::Value::String(s) => out.push(s.clone()),
        serde_json::Value::Array(items) => items.iter().for_each(|v| collect_strings(v, out)),
        serde_json::Value::Object(map) => map.values().for_each(|v| collect_strings(v, out)),
        _ => {}
    }
}

fn view_json(view: &ObserverView) -> String { serde_json::to_string(view).unwrap() }

#[test]
fn launch_serializes_to_fixed_words_for_every_value() {
    let client = || ObserverView::client(None, false, None);
    let cases = [
        (Launch::LAUNCHED, r#"{"outcome":"launched","reason":null}"#),
        (Launch::JOINED, r#"{"outcome":"joined","reason":null}"#),
        (Launch::fallback(LaunchReason::SpawnFailed), r#"{"outcome":"fallback","reason":"spawnFailed"}"#),
        (Launch::fallback(LaunchReason::ExitedEarly), r#"{"outcome":"fallback","reason":"exitedEarly"}"#),
        (Launch::fallback(LaunchReason::NotReady), r#"{"outcome":"fallback","reason":"notReady"}"#),
    ];
    for (launch, json) in cases {
        assert_eq!(view_json(&client().with_launch(Some(launch))),
            format!(r#"{{"mode":"client","mirror":null,"usageMergeRunning":false,"observer":null,"launch":{json}}}"#));
    }
    assert!(view_json(&client().with_launch(None)).ends_with(r#""launch":null}"#));
}

#[test]
fn the_observers_build_stays_out_of_the_view_the_terminal_shows() {
    let facts = ObserverFacts { capture_enabled: true, write_failures: Some(2), build: Some("abc123".into()) };
    let view = ObserverView::client(Some(&report(Status::Live { at_ms: 5000 }, None)), true, Some(facts));
    assert!(!serde_json::to_string(&view).unwrap().contains("abc123"));
}
