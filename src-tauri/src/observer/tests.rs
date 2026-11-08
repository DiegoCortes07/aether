use super::{event_sink, usage_sink, ReaderWorker};

#[test]
fn tailer_pi_idle_stop_wakes_and_join_stops_without_explicit_stop() {
    use std::sync::mpsc;
    use std::time::Duration;
    for wait_first in [false, true] {
        let (polled_tx, polled) = mpsc::channel();
        let worker = ReaderWorker::spawn(Duration::from_secs(3600), wait_first, move || {
            polled_tx.send(()).unwrap();
        });
        if !wait_first {
            polled.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        // Covers stop at the check/wait boundary as well as an idle initial wait.
        let (done_tx, done) = mpsc::channel();
        let joiner = std::thread::spawn(move || done_tx.send(worker.join()).unwrap());
        done.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
        joiner.join().unwrap();
        assert!(matches!(polled.try_recv(), Err(mpsc::TryRecvError::Disconnected)));
    }
}

#[test]
fn tailer_pi_drop_signals_without_waiting_for_callback() {
    use std::sync::mpsc;
    use std::time::Duration;
    let (entered_tx, entered) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    let worker = ReaderWorker::spawn(Duration::from_secs(3600), false, move || {
        entered_tx.send(()).unwrap();
        release_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    });
    entered.recv_timeout(Duration::from_secs(10)).unwrap();
    // Drop must return before we release the callback. Channel disconnect below
    // acknowledges closure destruction, so this test leaves no live reader.
    drop(worker);
    release.send(()).unwrap();
    assert!(matches!(entered.recv_timeout(Duration::from_secs(10)), Err(mpsc::RecvTimeoutError::Disconnected)));
}
use crate::model::{Agent, AgentEvent, Kind, Status, Tokens};
use crate::store::EventStore;
use crate::usage::{PlanUsage, UsageStore, UsageWindow};
use std::sync::{Arc, Mutex};

fn event(ts: u64) -> AgentEvent {
    let mut event = AgentEvent::new(Agent::Claude, "session", ts, Kind::ToolEnd);
    event.id = format!("event-{ts}");
    event.parent_session_id = Some("parent".into());
    event.project = Some("fixture".into());
    event.model = Some("reported-model".into());
    event.effort = Some("high".into());
    event.tool = Some("Read".into());
    event.detail = Some("src/example.rs".into());
    event.text = Some("synthetic reply".into());
    event.call_id = Some("call".into());
    event.source = Some("fixture".into());
    event.actor = Some("Explore".into());
    event.actor_id = Some("child".into());
    event.status = Some(Status::Ok);
    event.duration_ms = Some(12);
    event.tokens = Some(Tokens { input: Some(10), output: Some(4), cached: Some(2) });
    event
}

fn usage(agent: Agent, updated_ms: u64) -> PlanUsage {
    PlanUsage {
        agent,
        plan: Some("fixture-plan".into()),
        windows: vec![UsageWindow {
            label: "5 hours".into(),
            used_percent: 42.5,
            window_mins: Some(300),
            resets_at: Some(9000),
        }],
        updated_ms,
        source: "synthetic quota".into(),
    }
}

#[test]
fn events_are_stored_before_each_callback_unchanged_and_bounded() {
    let store = Arc::new(EventStore::new(2));
    let observed = store.clone();
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let recorded = delivered.clone();
    let caller = std::thread::current().id();
    let sink = event_sink(store.clone(), Arc::new(move |event| {
        assert_eq!(std::thread::current().id(), caller, "delivery is synchronous");
        assert_eq!(observed.snapshot().last(), Some(&event));
        recorded.lock().unwrap().push(event);
    }));
    let inputs = vec![event(1), event(2), event(3)];
    for input in &inputs {
        sink(input.clone());
    }
    assert_eq!(*delivered.lock().unwrap(), inputs, "exactly once, in input order");
    assert_eq!(store.snapshot(), inputs[1..], "existing bounded oldest-first retention");
}

#[test]
fn usage_is_stored_before_each_callback_and_last_input_wins_per_agent() {
    let store = Arc::new(UsageStore::new());
    let observed = store.clone();
    let delivered = Arc::new(Mutex::new(Vec::new()));
    let recorded = delivered.clone();
    let caller = std::thread::current().id();
    let sink = usage_sink(store.clone(), Arc::new(move |usage| {
        assert_eq!(std::thread::current().id(), caller, "delivery is synchronous");
        let current = observed.all().into_iter().find(|item| item.agent == usage.agent);
        assert_eq!(current.as_ref(), Some(&usage));
        recorded.lock().unwrap().push(usage);
    }));
    // Arrival order, not timestamp sorting, is the existing overwrite contract.
    let inputs = vec![usage(Agent::Claude, 20), usage(Agent::Codex, 30), usage(Agent::Claude, 10)];
    for input in &inputs {
        sink(input.clone());
    }
    assert_eq!(*delivered.lock().unwrap(), inputs, "exactly once, unchanged and ordered");
    let all = store.all();
    assert_eq!(all.len(), 2);
    assert!(all.contains(&inputs[1]));
    assert!(all.contains(&inputs[2]));
}

#[test]
fn assembly_is_inert_and_reuses_existing_stores() {
    let events = Arc::new(EventStore::new(2));
    let usage_store = Arc::new(UsageStore::new());
    let existing_event = event(1);
    let existing_usage = usage(Agent::Claude, 1);
    events.push(existing_event.clone());
    usage_store.set(existing_usage.clone());
    let event_calls = Arc::new(Mutex::new(Vec::new()));
    let usage_calls = Arc::new(Mutex::new(Vec::new()));
    let recorded_events = event_calls.clone();
    let recorded_usage = usage_calls.clone();
    let _events = event_sink(events.clone(), Arc::new(move |event| {
        recorded_events.lock().unwrap().push(event);
    }));
    let _usage = usage_sink(usage_store.clone(), Arc::new(move |usage| {
        recorded_usage.lock().unwrap().push(usage);
    }));
    assert!(event_calls.lock().unwrap().is_empty());
    assert!(usage_calls.lock().unwrap().is_empty());
    assert_eq!(events.snapshot(), vec![existing_event]);
    assert_eq!(usage_store.all(), vec![existing_usage]);
}
