use super::*;
use crate::model::{Agent, AgentEvent, Kind};
use crate::persistence::verify_receipts::{ReceiptInput, ReceiptPolicy};
use std::sync::Mutex;
use crate::usage::{PlanUsage, UsageWindow};

#[derive(Default)]
struct Screen(Mutex<Vec<notify::Toast>>);
impl notify::Surface for Screen {
    fn in_view(&self) -> bool { false }
    fn muted_until_ms(&self) -> u64 { 0 }
    fn show(&self, toast: &notify::Toast) -> Result<(), String> { self.0.lock().unwrap().push(toast.clone()); Ok(()) }
    fn record(&self, _: &notify::Toast, _: bool) {}
}

struct NoGit;
impl verify::git::GitReader for NoGit {
    fn status(&self, _: &std::path::Path, _: &std::sync::atomic::AtomicBool) -> Result<verify::git::GitOutput, String> {
        Err("synthetic reader: no project data".into())
    }
}

#[test]
fn shared_state_delivers_after_storage_and_preserves_optional_memory() {
    for persisted in [false, true] {
        let memory = persisted.then(|| Arc::new(persistence::Memory::open_in_memory().unwrap()));
        let store = Arc::new(EventStore::new(2));
        let screen = Arc::new(Screen::default());
        let notifier = Arc::new(notify::Notifier::new(Default::default(), screen.clone()));
        let away = Arc::new(away::AwayLog::new(0));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let events = seen.clone();
        let stored = store.clone();
        let saved = memory.clone();
        let receipts = Arc::new(Mutex::new(Vec::new()));
        let receipt_rows = receipts.clone();
        let receipt_hook = Arc::new(Mutex::new(None));
        let hook = receipt_hook.clone();
        let state = State::new(Inputs {
            store: store.clone(), memory: memory.clone(), notifier: notifier.clone(), away: away.clone(),
        }, Callbacks {
            event: Arc::new(move |event| {
                assert_eq!(stored.snapshot().last(), Some(&event));
                if let Some(memory) = &saved { assert!(memory.session(&event.session_id).is_some()); }
                events.lock().unwrap().push(event);
            }),
            alert: Arc::new(|_| {}),
            receipt: Arc::new(move |row| receipt_rows.lock().unwrap().push(row)),
            verification: Arc::new(|_| {}),
        }, move |events, on_receipt| {
            assert!(events("session").is_empty());
            *hook.lock().unwrap() = Some(on_receipt);
            let config = Arc::new(verify::config::Config::new());
            verify::runtime::Started {
                verify: Arc::new(verify::Verify::new(config.predicate(), Arc::new(NoGit))),
                config, scheduler: None,
            }
        });
        assert!(state.verification.scheduler.is_none());
        assert!(state.jarvis_slot.get().is_none());
        let mut event = AgentEvent::new(Agent::Claude, "session", 100, Kind::TurnEnd);
        event.project = Some("/synthetic/project".into());
        event.source = Some(crate::pi_session::SOURCE.into());
        (state.sink)(event.clone());
        assert_eq!(*seen.lock().unwrap(), vec![event]);
        assert!(state.gentle_sessions.is_live("/synthetic/project", 100));
        assert!(state.verification.verify.due(u64::MAX).is_empty());
        let receipt = ReceiptInput {
            session_id: "session".into(), agent: "claude".into(), project: "/synthetic/project".into(),
            fingerprint: "ab".into(), command: "cargo test".into(), verdict: "passed".into(),
            integrity: "partial=false".into(), excerpt: "Authorization: Bearer synthetic-secret".into(),
            source: persistence::verify_receipts::ReceiptSource { kind: "fixture".into(), reference: "fixture-1".into() },
            ..Default::default()
        };
        if let Some(memory) = &memory { memory.verify_receipt_insert(&receipt, 101, ReceiptPolicy::default()).unwrap(); }
        receipt_hook.lock().unwrap().as_ref().unwrap()(1, &receipt);
        let rows = receipts.lock().unwrap();
        assert_eq!(rows.len(), usize::from(persisted));
        if persisted {
            assert!(!rows[0].excerpt.contains("synthetic-secret"));
            assert_eq!(rows[0].session_id, "session");
        }
        let usage = Arc::new(UsageStore::new());
        let usage_read = usage.clone();
        let away_read = away.clone();
        let updates = Arc::new(Mutex::new(Vec::new()));
        let updated = updates.clone();
        let usage_sink = State::usage_sink(usage, notifier.clone(), away, Arc::new(move |u| {
            assert_eq!(usage_read.all(), vec![u.clone()]);
            assert!(!away_read.entries().is_empty());
            updated.lock().unwrap().push(u);
        }));
        let u = PlanUsage {
            agent: Agent::Claude, plan: None, updated_ms: collector::now_ms(), source: "fixture".into(),
            windows: vec![UsageWindow { label: "fixture".into(), used_percent: 99.0, window_mins: Some(300), resets_at: None }],
        };
        usage_sink(u.clone());
        assert_eq!(*updates.lock().unwrap(), vec![u]);
        notifier.tick(collector::now_ms() + notify::GRACE_MS + 1);
        assert!(!screen.0.lock().unwrap().is_empty());
        state.verification.verify.stop();
    }
}

struct Skip;
impl verify::scheduler::Pipeline for Skip {
    fn run(&self, _: &verify::worker::Job, _: Option<verify::Baseline>, _: Option<verify::worker::Previous>, _: &std::sync::atomic::AtomicBool) -> verify::worker::Done {
        verify::worker::Done::Skipped("fixture".into())
    }
}

#[test]
fn injected_scheduler_emits_states_and_releases_held_toast_as_unverified() {
    let memory = Arc::new(persistence::Memory::open_in_memory().unwrap());
    let screen = Arc::new(Screen::default());
    let notifier = Arc::new(notify::Notifier::new(Default::default(), screen.clone()));
    let states = Arc::new(Mutex::new(Vec::new()));
    let recorded = states.clone();
    let state = State::new(Inputs {
        store: Arc::new(EventStore::new(10)), memory: Some(memory.clone()), notifier: notifier.clone(),
        away: Arc::new(away::AwayLog::new(0)),
    }, Callbacks {
        event: Arc::new(|_| {}), alert: Arc::new(|_| {}), receipt: Arc::new(|_| panic!("skipped job cannot emit a receipt")),
        verification: Arc::new(move |e| recorded.lock().unwrap().push(e.clone())),
    }, move |_, on_receipt| {
        memory.verify_config_set("/synthetic/project", "cargo test", true, 1).unwrap();
        let config = Arc::new(verify::config::Config::new());
        config.load(&memory);
        let verify = Arc::new(verify::Verify::new(config.predicate(), Arc::new(NoGit)));
        let scheduler = verify::scheduler::Scheduler::new(verify.clone(), config.clone(), Arc::new(Skip), Arc::new(verify::runtime::MemoryStore(memory)), on_receipt);
        verify::runtime::Started { verify, config, scheduler: Some(scheduler) }
    });
    let now = collector::now_ms();
    // The root declares completion after the edit; all verification work is fake.
    for (kind, tool) in [(Kind::Prompt, None), (Kind::ToolStart, Some("Edit")), (Kind::Message, None), (Kind::TurnEnd, None)] {
        let mut event = AgentEvent::new(Agent::Claude, "session", now, kind);
        event.project = Some("/synthetic/project".into());
        if kind == Kind::Message { event.text = Some("AETHER:TASK_DONE".into()); }
        event.tool = tool.map(str::to_owned);
        (state.sink)(event);
    }
    assert_eq!(notifier.tick(now + notify::GRACE_MS + 1), 0, "verifier holds the finished toast");
    let scheduler = state.verification.scheduler.as_ref().unwrap();
    scheduler.request("session", Agent::Claude, "/synthetic/project", false).unwrap();
    assert_eq!(scheduler.step(now), 1);
    assert_eq!(states.lock().unwrap().iter().map(|e| e.phase.clone()).collect::<Vec<_>>(), vec![
        verify::scheduler::Phase::Started,
        verify::scheduler::Phase::Finished(verify::scheduler::Finish::Skipped),
    ]);
    notifier.tick(collector::now_ms() + notify::GRACE_MS + 1);
    assert!(screen.0.lock().unwrap().iter().any(|t| t.body == "Terminó · sin verificar."));
    scheduler.stop();
    state.verification.verify.stop();
}

fn mirror_rig() -> (State, Arc<persistence::Memory>, Arc<EventStore>, Arc<Mutex<Vec<AgentEvent>>>) {
    let memory = Arc::new(persistence::Memory::open_in_memory().unwrap());
    let store = Arc::new(EventStore::new(16));
    let notifier = Arc::new(notify::Notifier::new(Default::default(), Arc::new(Screen::default())));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (events, stored) = (seen.clone(), store.clone());
    let state = State::new(Inputs {
        store: store.clone(), memory: Some(memory.clone()), notifier, away: Arc::new(away::AwayLog::new(0)),
    }, Callbacks {
        event: Arc::new(move |event| {
            assert_eq!(stored.snapshot().last(), Some(&event));
            events.lock().unwrap().push(event);
        }),
        alert: Arc::new(|_| {}),
        receipt: Arc::new(|_| {}),
        verification: Arc::new(|_| {}),
    }, |_, _| {
        let config = Arc::new(verify::config::Config::new());
        verify::runtime::Started { verify: Arc::new(verify::Verify::new(config.predicate(), Arc::new(NoGit))), config, scheduler: None }
    });
    (state, memory, store, seen)
}

fn turn_end(session: &str, ts: u64) -> AgentEvent {
    let mut event = AgentEvent::new(Agent::Claude, session, ts, Kind::TurnEnd);
    event.project = Some("/synthetic/project".into());
    event.source = Some(crate::pi_session::SOURCE.into());
    event
}

#[test]
fn mirrored_events_reach_every_stage_but_are_never_written_to_memory() {
    let (state, memory, store, seen) = mirror_rig();
    let ts = collector::now_ms(); // fresh: a stale mirrored event skips the stages
    let event = turn_end("mirrored", ts);
    (state.mirrored)(event.clone());
    assert_eq!(*seen.lock().unwrap(), vec![event.clone()]);
    assert_eq!(store.snapshot(), vec![event]);
    assert!(state.gentle_sessions.is_live("/synthetic/project", ts));
    assert!(memory.session("mirrored").is_none(), "the observer already persisted it");
    state.verification.verify.stop();
}

#[test]
fn owner_and_mirrored_deliveries_interleave_in_order_and_only_owner_events_are_written() {
    let (state, memory, store, seen) = mirror_rig();
    let sequence = [(true, turn_end("owned-a", 100)), (false, turn_end("mirrored", 101)), (true, turn_end("owned-b", 102))];
    for (owned, event) in &sequence {
        if *owned { (state.sink)(event.clone()) } else { (state.mirrored)(event.clone()) }
    }
    let events: Vec<AgentEvent> = sequence.iter().map(|(_, e)| e.clone()).collect();
    assert_eq!(*seen.lock().unwrap(), events);
    assert_eq!(store.snapshot(), events);
    assert!(memory.session("owned-a").is_some() && memory.session("owned-b").is_some());
    assert!(memory.session("mirrored").is_none());
    state.verification.verify.stop();
}

const HOUR_MS: u64 = 3_600_000;

#[test]
fn a_stale_mirrored_event_is_stored_and_emitted_but_skips_every_stage() {
    let (state, memory, store, seen) = mirror_rig();
    let ts = collector::now_ms() - HOUR_MS;
    let event = turn_end("backlog", ts);
    (state.mirrored)(event.clone());
    assert_eq!(store.snapshot(), vec![event.clone()]);
    assert_eq!(*seen.lock().unwrap(), vec![event]);
    assert!(!state.gentle_sessions.is_live("/synthetic/project", ts), "stages must not see backlog");
    assert!(memory.session("backlog").is_none());
    state.verification.verify.stop();
}

#[test]
fn a_fresh_mirrored_event_reaches_the_stages() {
    let (state, _, _, seen) = mirror_rig();
    let ts = collector::now_ms();
    (state.mirrored)(turn_end("live", ts));
    assert_eq!(seen.lock().unwrap().len(), 1);
    assert!(state.gentle_sessions.is_live("/synthetic/project", ts));
    state.verification.verify.stop();
}

#[test]
fn an_old_owner_event_still_reaches_the_stages() {
    let (state, memory, _, seen) = mirror_rig();
    let ts = collector::now_ms() - HOUR_MS;
    (state.sink)(turn_end("owned", ts));
    assert_eq!(seen.lock().unwrap().len(), 1);
    assert!(state.gentle_sessions.is_live("/synthetic/project", ts));
    assert!(memory.session("owned").is_some());
    state.verification.verify.stop();
}

// Probes designed by the independent verifier of U14a-4a.
#[test]
fn probe_s1_stale_guard_boundary_and_future_events() {
    for (name, offset, runs) in [
        ("just inside the window", -(notify::FRESH_MS as i64) + 200, true),
        ("just outside the window", -(notify::FRESH_MS as i64) - 200, false),
        ("an hour in the future", 3_600_000, true),
        ("a day in the future", 86_400_000, true),
        ("ts 0", i64::MIN, false),
    ] {
        let (state, memory, store, seen) = mirror_rig();
        let now = collector::now_ms();
        let ts = if offset == i64::MIN { 0 } else { (now as i64 + offset) as u64 };
        let event = turn_end(name, ts);
        (state.mirrored)(event.clone());
        assert_eq!(store.snapshot(), vec![event.clone()], "{name}: stored");
        assert_eq!(*seen.lock().unwrap(), vec![event], "{name}: emitted exactly once");
        assert_eq!(state.gentle_sessions.is_live("/synthetic/project", ts), runs, "{name}: stages");
        assert!(memory.session(name).is_none(), "{name}: mirrored is never persisted");
        state.verification.verify.stop();
    }
}

#[test]
fn probe_s1_owner_path_ignores_age_even_for_ts_zero() {
    let (state, memory, _, seen) = mirror_rig();
    (state.sink)(turn_end("owned-zero", 0));
    assert_eq!(seen.lock().unwrap().len(), 1);
    assert!(state.gentle_sessions.is_live("/synthetic/project", 0));
    assert!(memory.session("owned-zero").is_some());
    state.verification.verify.stop();
}
