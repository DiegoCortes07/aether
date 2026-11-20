use super::*;
use crate::assistant::{AssistantError, ProviderReply};
use crate::agent_feed::{Coverage, schedule::{Source, StreamKey}};
use std::sync::{Mutex, atomic::AtomicBool};

#[derive(Default)]
struct FakeProvider(Mutex<Vec<String>>);
impl assistant::Provider for FakeProvider {
    fn name(&self) -> &'static str { "fake" }
    fn model(&self) -> String { "fake-model".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, prompt: &str, _: &AtomicBool, _: &assistant::Limits) -> Result<ProviderReply, AssistantError> {
        self.0.lock().unwrap().push(prompt.into());
        Ok(ProviderReply { response: r#"{"say":"fixture answer"}"#.into(), model: self.model(), usage: None })
    }
}

fn inputs(provider: Arc<FakeProvider>) -> Inputs {
    Inputs {
        store: Arc::new(EventStore::new(8)), primary: provider, fallback: None,
        limits: assistant::Limits::default(), memory: None,
        monitor: Arc::new(monitor::Monitor::new(Arc::new(|_| {}))),
        key_reader: Arc::new(|| None), spend: Arc::new(SpendLog::new()),
        jarvis_slot: Arc::new(std::sync::OnceLock::new()), feed: None,
    }
}

fn callbacks() -> Callbacks {
    Callbacks { note: Arc::new(|_| {}), event: Arc::new(|_| {}), quota: Arc::new(|| "fixture quota".into()) }
}

#[test]
fn shared_memory_engine_quota_and_event_delivery_use_existing_aether_path() {
    let provider = Arc::new(FakeProvider::default());
    let mut input = inputs(provider.clone());
    let memory = Arc::new(crate::persistence::Memory::open_in_memory().unwrap());
    memory.aether_add_root("X:/synthetic-backend", 1).unwrap();
    input.memory = Some(memory.clone());
    let slot = input.jarvis_slot.clone();
    let events = Arc::new(Mutex::new(Vec::new()));
    let emitted = events.clone();
    let quota = Arc::new(Mutex::new(String::from("quota-before")));
    let quota_read = quota.clone();
    let backend = Backend::new(input, Callbacks {
        event: Arc::new(move |event| emitted.lock().unwrap().push(event.clone())),
        quota: Arc::new(move || quota_read.lock().unwrap().clone()), ..callbacks()
    });
    assert!(Arc::ptr_eq(slot.get().unwrap(), &backend.jarvis));
    assert!(Arc::ptr_eq(&backend.assistant.memory().unwrap(), &memory));
    backend.assistant.set_engine("agy", false, 2).unwrap();
    assert_eq!(backend.aether.roots(), vec!["X:/synthetic-backend"]);
    assert_eq!(backend.aether.say("fixture question").unwrap().reply, "fixture answer");
    *quota.lock().unwrap() = "quota-after".into();
    backend.aether.say("another fixture question").unwrap();
    let prompts = provider.0.lock().unwrap();
    assert_eq!(prompts.len(), 2);
    assert!(prompts[0].contains("quota-before"));
    assert!(prompts[1].contains("quota-after"));
    assert!(prompts[1].contains("fixture question"));
    assert_eq!(memory.aether_turns(10).len(), 4);
    let events = events.lock().unwrap();
    assert!(events.iter().any(|e| matches!(e, aether::AetherEvent::Say { text, is_final: true } if text == "fixture answer")));
    assert!(matches!(events.last(), Some(aether::AetherEvent::State { state: "reposo" })));
}

#[test]
fn optional_memory_feed_and_jarvis_sink_do_not_start_proactive_work() {
    let provider = Arc::new(FakeProvider::default());
    let notes = Arc::new(Mutex::new(Vec::new()));
    let emitted = notes.clone();
    let backend = Backend::new(inputs(provider.clone()), Callbacks {
        note: Arc::new(move |note| emitted.lock().unwrap().push(note.alert_id.clone())), ..callbacks()
    });
    assert!(backend.assistant.memory().is_none());
    assert!(backend.assistant.terminals().is_none());
    assert!(provider.0.lock().unwrap().is_empty());
    assert!(notes.lock().unwrap().is_empty());
    assert!(backend.aether.digest_coverage()["sources"].as_array().unwrap().iter().all(|s| s["status"].is_null()));
    let alert = monitor::Alert {
        id: "fixture-alert".into(), kind: monitor::AlertKind::ExecutionLoop,
        state: monitor::AlertState::Open, ts: 1, agent: "claude".into(),
        sessions: vec!["fixture-session".into()], project: None, subject: "fixture".into(), count: Some(3),
    };
    let note = backend.jarvis.analyze(&alert);
    assert!(note.error.is_some()); // No observed context; no provider or tool execution.
    assert_eq!(*notes.lock().unwrap(), vec!["fixture-alert"]);
    assert_eq!(backend.jarvis.notes().len(), 1);
    assert!(provider.0.lock().unwrap().is_empty());

    let mut input = inputs(provider);
    let coverage = Arc::new(Mutex::new(vec![]));
    input.feed = Some(coverage.clone());
    let backend = Backend::new(input, callbacks());
    coverage.lock().unwrap().push((StreamKey {
        source: Source::Pi, session_id: "fixture-session".into(), actor_id: None,
    }, Coverage::Limited));
    let summary = backend.aether.digest_coverage();
    let pi = summary["sources"].as_array().unwrap().iter().find(|s| s["source"] == "pi").unwrap();
    assert_eq!(pi["status"], "limited");
    assert_eq!(pi["observedStreams"], 1);
}

struct FakeTerminals;
impl Terminals for FakeTerminals {
    fn list(&self) -> Result<Vec<crate::terminal::protocol::SessionInfo>, crate::terminal::protocol::TermError> { Ok(vec![]) }
    fn programs(&self) -> Result<Vec<crate::terminal::protocol::ProgramInfo>, crate::terminal::protocol::TermError> { Ok(vec![]) }
    fn write_guarded(&self, _: &str, _: &[u8], _: &crate::terminal::protocol::ExpectedOwner) -> Result<(), crate::terminal::protocol::TermError> { panic!("no tool execution") }
    fn kill(&self, _: &str) -> Result<(), crate::terminal::protocol::TermError> { panic!("no tool execution") }
    fn tail(&self, _: &str, _: usize) -> Result<Vec<String>, crate::terminal::protocol::TermError> { panic!("use injected tail") }
    fn spawn(&self, _: &str, _: &str, _: &str) -> Result<String, crate::terminal::protocol::TermError> { panic!("no tool execution") }
}

#[test]
fn tail_and_actions_are_independent_late_dependencies_on_the_shared_assistant() {
    let input = inputs(Arc::new(FakeProvider::default()));
    let store = input.store.clone();
    store.push(crate::model::AgentEvent::new(crate::model::Agent::Claude, "fixture-session", 1, crate::model::Kind::SessionStart));
    let backend = Backend::new(input, callbacks());
    let request: assistant::Request = serde_json::from_value(serde_json::json!({
        "project":"", "kind":"summary", "session":"fixture-session", "includeTerminal":true,
    })).unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let delivered = calls.clone();
    backend.wire_terminal(Some(Arc::new(move |sid| {
        delivered.lock().unwrap().push(sid.to_owned());
        Some("fixture terminal tail".into())
    })), None);
    assert!(backend.assistant.terminals().is_none());
    assert!(backend.assistant.preview(&request).unwrap().text.contains("fixture terminal tail"));
    let terminals: Arc<dyn Terminals> = Arc::new(FakeTerminals);
    backend.wire_terminal(None, Some(terminals.clone()));
    assert!(Arc::ptr_eq(&backend.assistant.terminals().unwrap(), &terminals));
    backend.wire_terminal(None, None);
    assert!(backend.assistant.preview(&request).unwrap().text.contains("fixture terminal tail"));
    assert_eq!(*calls.lock().unwrap(), vec!["fixture-session", "fixture-session"]);
    assert_eq!(backend.assistant.events(), store.snapshot());
}
