use super::*;
use crate::observer::mirror::{Counters, End, Report, Status};
use crate::store::CursorGap;

fn counters() -> Counters { Counters { events_applied: 12, omitted: 1, retention_losses: 2, epoch_resets: 3, errors: 9 } }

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
fn owner_and_unguarded_have_no_mirror_merge_or_observer_facts() {
    assert_eq!(serde_json::to_string(&ObserverView::local(Mode::Owner)).unwrap(),
        r#"{"mode":"owner","mirror":null,"usageMergeRunning":null,"observer":null,"launch":null}"#);
    assert_eq!(serde_json::to_string(&ObserverView::local(Mode::Unguarded)).unwrap(),
        r#"{"mode":"unguarded","mirror":null,"usageMergeRunning":null,"observer":null,"launch":null}"#);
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

#[test]
fn the_same_view_twice_emits_once_and_a_changed_counter_emits_again() {
    let dedupe = Dedupe::default();
    let mut r = report(Status::Live { at_ms: 5000 }, None);
    let view = |r: &Report| ObserverView::client(Some(r), true, None);
    assert!(dedupe.changed(&view(&r)), "the first view is always new");
    assert!(!dedupe.changed(&view(&r)));
    r.counters.events_applied += 1;
    assert!(dedupe.changed(&view(&r)));
    assert!(!dedupe.changed(&view(&r)));
}

#[test]
fn a_heartbeat_that_only_moves_the_clock_does_not_emit_but_a_state_change_does() {
    let dedupe = Dedupe::default();
    let mut r = report(Status::Live { at_ms: 5000 }, None);
    assert!(dedupe.changed(&ObserverView::client(Some(&r), true, None)));
    r.status = Status::Live { at_ms: 6000 };
    r.last_ok_at_ms = Some(6000);
    assert!(!dedupe.changed(&ObserverView::client(Some(&r), true, None)));
    r.status = Status::Gap { at_ms: 7000, cause: CursorGap::RetentionLoss };
    assert!(dedupe.changed(&ObserverView::client(Some(&r), true, None)));
    r.status = Status::ObserverBusy;
    assert!(dedupe.changed(&ObserverView::client(Some(&r), true, None)));
}

#[test]
fn each_part_of_the_view_counts_as_a_change() {
    let dedupe = Dedupe::default();
    let base = report(Status::Live { at_ms: 1 }, None);
    let facts = |w| Some(ObserverFacts { capture_enabled: true, write_failures: Some(w), build: None });
    assert!(dedupe.changed(&ObserverView::client(Some(&base), true, facts(0))));
    assert!(!dedupe.changed(&ObserverView::client(Some(&base), true, facts(0))));
    assert!(dedupe.changed(&ObserverView::client(Some(&base), true, facts(1))), "write failures");
    assert!(dedupe.changed(&ObserverView::client(Some(&base), false, facts(1))), "the usage merge ended");
    assert!(dedupe.changed(&ObserverView::client(Some(&report(Status::Live { at_ms: 1 }, Some(End::Stopped))), false, facts(1))), "ended");
}

#[test]
fn the_dedupe_survives_a_poisoned_lock() {
    let dedupe = std::sync::Arc::new(Dedupe::default());
    let poisoner = dedupe.clone();
    let _ = std::thread::spawn(move || { let _guard = poisoner.last.lock().unwrap(); panic!("synthetic"); }).join();
    let view = ObserverView::local(Mode::Owner);
    assert!(dedupe.changed(&view));
    assert!(!dedupe.changed(&view));
}

#[test]
fn the_reset_payload_is_one_fixed_word() {
    assert_eq!(serde_json::to_string(&EventsReset::observer_restarted()).unwrap(), r#"{"reason":"observerRestarted"}"#);
    assert_eq!(EVENTS_RESET_EVENT, "radar://events-reset");
    assert_eq!(STATUS_EVENT, "observer://status");
}


// Designed by the independent verifier.
fn client(r: &Report, merging: bool, facts: Option<ObserverFacts>) -> ObserverView { ObserverView::client(Some(r), merging, facts) }

#[test]
fn every_state_field_is_a_dedupe_transition() {
    let base = report(Status::Live { at_ms: 1 }, None);
    let facts = Some(ObserverFacts { capture_enabled: true, write_failures: Some(0), build: None });
    type Edit = fn(&mut Report);
    let edits: [(&str, Edit); 10] = [
        ("events_applied", |r| r.counters.events_applied += 1), ("omitted", |r| r.counters.omitted += 1),
        ("retention_losses", |r| r.counters.retention_losses += 1), ("epoch_resets", |r| r.counters.epoch_resets += 1),
        ("consecutive_failures", |r| r.consecutive_failures += 1), ("ended stopped", |r| r.ended = Some(End::Stopped)),
        ("ended panicked", |r| r.ended = Some(End::Panicked)), ("status unavailable", |r| r.status = Status::ObserverUnavailable),
        ("status gap", |r| r.status = Status::Gap { at_ms: 1, cause: CursorGap::FutureCursor }), ("last_ok None", |r| r.last_ok_at_ms = None),
    ];
    for (name, edit) in edits {
        let d = Dedupe::default();
        assert!(d.changed(&client(&base, true, facts.clone())));
        let mut r = base; edit(&mut r);
        assert_eq!(d.changed(&client(&r, true, facts.clone())), name != "last_ok None", "{name}");
    }
    let d = Dedupe::default();
    assert!(d.changed(&client(&base, true, facts.clone())));
    assert!(d.changed(&client(&base, true, Some(ObserverFacts { capture_enabled: false, write_failures: Some(0), build: None }))));
    assert!(d.changed(&client(&base, true, Some(ObserverFacts { capture_enabled: false, write_failures: None, build: None }))));
    assert!(d.changed(&client(&base, true, None)));
    assert!(d.changed(&client(&base, false, None)));
    assert!(d.changed(&ObserverView::client(None, false, None)));
    assert!(d.changed(&ObserverView::local(Mode::Owner)));
}

// Designed by the independent verifier.
#[test]
fn gap_cause_change_with_the_same_status_word_is_a_transition() {
    let d = Dedupe::default();
    assert!(d.changed(&client(&report(Status::Gap { at_ms: 1, cause: CursorGap::RetentionLoss }, None), true, None)));
    assert!(!d.changed(&client(&report(Status::Gap { at_ms: 9, cause: CursorGap::RetentionLoss }, None), true, None)));
    assert!(d.changed(&client(&report(Status::Gap { at_ms: 9, cause: CursorGap::EpochMismatch }, None), true, None)));
}

mod publish {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    fn view_of(n: u64) -> ObserverView {
        let mut r = report(Status::Live { at_ms: 1 }, None);
        r.counters.events_applied = n;
        client(&r, true, None)
    }

    fn applied(view: &ObserverView) -> u64 { view.mirror.as_ref().unwrap().events_applied }

    #[test]
    fn a_publisher_that_computed_an_older_view_cannot_emit_after_a_newer_one() {
        let (dedupe, state, emitted) = (Arc::new(Dedupe::default()), Arc::new(AtomicU64::new(1)), Arc::new(Mutex::new(Vec::<u64>::new())));
        let (computed, second_done) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let slow = {
            let (dedupe, state, emitted, computed, second_done) = (dedupe.clone(), state.clone(), emitted.clone(), computed.clone(), second_done.clone());
            std::thread::spawn(move || dedupe.publish(
                || {
                    let view = view_of(state.load(Ordering::SeqCst));
                    computed.store(true, Ordering::SeqCst);
                    // Bounded: an atomic publisher keeps the other one out, so this times out instead of deadlocking.
                    let until = Instant::now() + Duration::from_millis(300);
                    while !second_done.load(Ordering::SeqCst) && Instant::now() < until { std::thread::yield_now(); }
                    view
                },
                |v| emitted.lock().unwrap().push(applied(v)),
            ))
        };
        while !computed.load(Ordering::SeqCst) { std::thread::yield_now(); }
        state.store(2, Ordering::SeqCst); // the state moves on after the slow publisher read it
        dedupe.publish(|| view_of(state.load(Ordering::SeqCst)), |v| emitted.lock().unwrap().push(applied(v)));
        second_done.store(true, Ordering::SeqCst);
        slow.join().unwrap();
        let emitted = emitted.lock().unwrap().clone();
        assert_eq!(emitted.last(), Some(&2), "the UI must end on the current state: {emitted:?}");
    }

    #[test]
    fn racing_publishers_always_leave_the_last_emit_equal_to_the_final_state() {
        for _ in 0..20 {
            let (dedupe, state, emitted) = (Arc::new(Dedupe::default()), Arc::new(AtomicU64::new(0)), Arc::new(Mutex::new(Vec::<u64>::new())));
            let workers: Vec<_> = (0..2).map(|_| {
                let (dedupe, state, emitted) = (dedupe.clone(), state.clone(), emitted.clone());
                std::thread::spawn(move || for _ in 0..200 {
                    state.fetch_add(1, Ordering::SeqCst);
                    dedupe.publish(|| view_of(state.load(Ordering::SeqCst)), |v| emitted.lock().unwrap().push(applied(v)));
                })
            }).collect();
            for w in workers { w.join().unwrap(); }
            let emitted = emitted.lock().unwrap();
            assert_eq!(emitted.last(), Some(&state.load(Ordering::SeqCst)));
            assert!(emitted.windows(2).all(|w| w[0] < w[1]), "emits never go backwards");
        }
    }

    #[test]
    fn an_unchanged_view_is_not_emitted_and_compute_runs_once_per_publish() {
        let dedupe = Dedupe::default();
        let (mut computes, mut emits) = (0, 0);
        for _ in 0..3 { dedupe.publish(|| { computes += 1; view_of(1) }, |_| emits += 1); }
        assert_eq!((computes, emits), (3, 1));
    }
}

fn view_json(view: &ObserverView) -> String { serde_json::to_string(view).unwrap() }

#[test]
fn launch_serializes_to_fixed_words_for_every_value() {
    let owner = || ObserverView::local(Mode::Owner);
    let cases = [
        (Launch::LAUNCHED, r#"{"outcome":"launched","reason":null}"#),
        (Launch::JOINED, r#"{"outcome":"joined","reason":null}"#),
        (Launch::DISABLED, r#"{"outcome":"disabled","reason":null}"#),
        (Launch::fallback(LaunchReason::SpawnFailed), r#"{"outcome":"fallback","reason":"spawnFailed"}"#),
        (Launch::fallback(LaunchReason::ExitedEarly), r#"{"outcome":"fallback","reason":"exitedEarly"}"#),
        (Launch::fallback(LaunchReason::NotReady), r#"{"outcome":"fallback","reason":"notReady"}"#),
    ];
    for (launch, json) in cases {
        assert_eq!(view_json(&owner().with_launch(Some(launch))),
            format!(r#"{{"mode":"owner","mirror":null,"usageMergeRunning":null,"observer":null,"launch":{json}}}"#));
    }
    assert!(view_json(&owner().with_launch(None)).ends_with(r#""launch":null}"#));
}

#[test]
fn an_owner_fallback_keeps_mode_owner_and_adds_no_mode_word() {
    let view = ObserverView::local(Mode::Owner).with_launch(Some(Launch::fallback(LaunchReason::NotReady)));
    assert_eq!(view_json(&view),
        r#"{"mode":"owner","mirror":null,"usageMergeRunning":null,"observer":null,"launch":{"outcome":"fallback","reason":"notReady"}}"#);
}

#[test]
fn a_launch_change_is_a_dedupe_transition() {
    let d = Dedupe::default();
    let base = ObserverView::local(Mode::Owner);
    assert!(d.changed(&base));
    assert!(!d.changed(&base));
    assert!(d.changed(&base.clone().with_launch(Some(Launch::DISABLED))));
    assert!(!d.changed(&base.clone().with_launch(Some(Launch::DISABLED))));
    assert!(d.changed(&base.clone().with_launch(Some(Launch::fallback(LaunchReason::SpawnFailed)))));
    assert!(d.changed(&base.clone().with_launch(Some(Launch::fallback(LaunchReason::NotReady)))));
    assert!(d.changed(&base));
}

#[test]
fn the_observers_build_stays_out_of_the_view_the_desktop_reads() {
    let facts = ObserverFacts { capture_enabled: true, write_failures: Some(2), build: Some("abc123".into()) };
    let view = ObserverView::client(Some(&report(Status::Live { at_ms: 5000 }, None)), true, Some(facts));
    assert!(!serde_json::to_string(&view).unwrap().contains("abc123"));
}
