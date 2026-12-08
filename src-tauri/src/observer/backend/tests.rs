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
fn direct_api_selection_is_explicit_and_an_unconfigured_engine_cannot_dispatch() {
    let legacy = Arc::new(FakeProvider::default());
    let mut input = inputs(legacy.clone());
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    input.memory = Some(memory.clone());
    let backend = Backend::new(input, callbacks());
    let a = &backend.assistant;
    assert_eq!(a.engine_order(None), ["agy"]);
    for (engine, default_model, default_effort) in [
        ("anthropic-api", "claude-sonnet-5-5", Some("high")),
        ("openai-api", "gpt-6.1-sol", Some("low")),
    ] {
        assert_eq!(a.set_engine(engine, false, 1).unwrap().effective, engine);
        let (reply, used) = a.complete_engine("synthetic prompt", &AtomicBool::new(false), None);
        assert_eq!(used.engine, engine);
        assert_eq!(reply.unwrap_err().code, "api_config");
        assert_eq!(a.engine_model(engine), default_model);
        assert_eq!(a.engine_effort(engine).as_deref(), default_effort);
        let before = (memory.engine_models(), memory.engine_efforts(), memory.audit_list(100));
        for model in ["", "--unsafe", "some-other-model"] {
            assert!(a.set_model(engine, model, 2).is_err());
            assert!(a.set_engine_and_model(engine, model, 2).is_err());
        }
        assert!(a.set_effort(engine, "not-an-effort", 2).is_err());
        assert_eq!((memory.engine_models(), memory.engine_efforts(), memory.audit_list(100)), before);
        // Valid catalog model and effort can be saved and cleared.
        assert_eq!(a.set_model(engine, default_model, 3).unwrap(), default_model);
        assert!(a.set_effort(engine, "high", 4).is_ok());
        assert_eq!(a.engine_effort(engine).as_deref(), Some("high"));
        assert!(a.clear_effort(engine, 5).is_ok());
        assert!(a.clear_model(engine, 6).is_ok());
    }
    assert!(legacy.0.lock().unwrap().is_empty());
}

#[test]
fn direct_api_fallback_uses_only_the_legacy_auto_target_and_does_not_save_a_transcript() {
    let agy = Arc::new(FakeProvider::default());
    let cli = Arc::new(FakeProvider::default());
    let mut input = inputs(agy.clone());
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    input.memory = Some(memory.clone());
    let events = Arc::new(Mutex::new(Vec::new()));
    let delivered = events.clone();
    let b = Backend::new(input, Callbacks { event: Arc::new(move |e| delivered.lock().unwrap().push(e.clone())), ..callbacks() });
    b.assistant.set_claude(cli.clone());
    b.assistant.set_openai(cli.clone());
    for id in ["anthropic-api", "openai-api"] {
        b.assistant.set_engine(id, true, 1).unwrap();
        assert_eq!(b.assistant.engine_order(None), [id, "agy"]);
        assert_eq!(b.aether.say("synthetic private fallback question").unwrap().reply, "fixture answer");
        assert!(events.lock().unwrap().iter().any(|event| matches!(event, aether::AetherEvent::Engine {
            engine: "agy", fell_back_from: Some(from), reason: Some(_),
        } if *from == id)));
    }
    assert_eq!(agy.0.lock().unwrap().len(), 2);
    assert!(cli.0.lock().unwrap().is_empty());
    assert!(memory.aether_turns(100).is_empty());
}

#[test]
fn direct_api_configuration_checks_only_explicit_model_and_live_key_without_exposing_values() {
    const KEY: &str = "synthetic-billing-key-never-expose";
    for (engine, model_env, key_env) in [
        (api::Engine::Anthropic, "AETHER_ANTHROPIC_MODEL", "ANTHROPIC_API_KEY"),
        (api::Engine::OpenAi, "AETHER_OPENAI_MODEL", "OPENAI_API_KEY"),
    ] {
        // Missing model env falls back to the engine's catalog default; invalid explicit models are rejected.
        let default_provider = engine.configure(|_| None).unwrap();
        assert_eq!(default_provider.model(), engine.default_model());
        for model in ["", "--bad", "unsafe\nvalue"] {
            assert!(engine.configure(move |v| (v == model_env).then(|| model.to_owned())).is_err());
        }
        let key = Arc::new(Mutex::new(None::<String>));
        let read_key = key.clone();
        let provider = engine.configure(move |name| match name {
            _ if name == model_env => Some("explicit-model-1".into()),
            _ if name == key_env => read_key.lock().unwrap().clone(),
            _ => panic!("unexpected environment variable"),
        }).unwrap();
        let mut input = inputs(Arc::new(FakeProvider::default()));
        let memory = Arc::new(Memory::open_in_memory().unwrap());
        input.memory = Some(memory.clone());
        let usage = input.spend.usage_log();
        let b = Backend::new_with_apis(input, callbacks(), [(engine, provider)]);
        let a = &b.assistant;
        assert_eq!(a.engine_model(engine.id()), "explicit-model-1");
        assert_eq!(a.engine_order(None), ["agy"]);
        assert_eq!(a.set_engine(engine.id(), false, 1).unwrap().effective, engine.id());
        for invalid_key in [None, Some(""), Some("synthetic\r\ninjection")] {
            *key.lock().unwrap() = invalid_key.map(str::to_owned);
            let caps = a.engine_capabilities();
            let cap = caps.iter().find(|c| c.engine == engine.id()).unwrap();
            assert_eq!((cap.ready, cap.reason), (Some(false), Some(engine.key_required().unwrap())));
            let error = a.complete_engine("synthetic prompt", &AtomicBool::new(false), None).0.unwrap_err();
            assert_eq!(error.code, "no_key");
            assert!(!serde_json::to_string(&error).unwrap().contains("synthetic"));
            assert!(usage.by_provider(0).is_empty());
        }
        *key.lock().unwrap() = Some(KEY.into());
        let caps = a.engine_capabilities();
        assert_eq!(caps.iter().find(|c| c.engine == engine.id()).unwrap().ready, Some(true));
        let json = serde_json::to_string(&(a.engine_info(), caps, memory.audit_list(100))).unwrap();
        assert!(!json.contains(KEY) && !json.contains("explicit-model-1"));
        a.set_engine("auto", true, 2).unwrap();
        assert_eq!(a.engine_order(None), ["agy"]);
        assert_eq!(a.complete_engine("synthetic prompt", &AtomicBool::new(false), Some(engine.id())).0.unwrap_err().code, "unsupported");
    }
}

#[test]
fn direct_api_routes_only_the_selected_engine_and_meters_only_once_without_transcript() {
    struct Api(api::Engine);
    impl assistant::Provider for Api {
        fn name(&self) -> &'static str { self.0.id() }
        fn model(&self) -> String { format!("{}-fixture", self.name()) }
        fn readiness(&self) -> Result<(), String> { Ok(()) }
        fn run(&self, prompt: &str, _: &AtomicBool, _: &assistant::Limits) -> Result<ProviderReply, AssistantError> {
            assert!(prompt.starts_with(aether::stable_prompt_prefix()));
            assert!(prompt.contains("synthetic private question"));
            Ok(ProviderReply { response: format!("{{\"say\":\"synthetic private reply from {}\"}}", self.name()), model: self.model(),
                usage: Some(assistant::usage::Usage { input: Some(19), output: Some(4), cache_read: Some(0), ..Default::default() }) })
        }
    }
    let legacy = Arc::new(FakeProvider::default());
    let mut input = inputs(legacy.clone());
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    input.memory = Some(memory.clone());
    let usage = input.spend.usage_log();
    let b = Backend::new_with_apis(input, callbacks(), api::ENGINES.map(|e| (e, Arc::new(Api(e)) as Arc<dyn assistant::Provider>)));
    let a = &b.assistant;
    a.set_claude(legacy.clone());
    a.set_openai(legacy.clone());
    a.set_model("claude", "opus", 1).unwrap();
    a.set_model("openai", "default", 1).unwrap();
    a.set_effort("openai", "high", 1).unwrap();
    for id in ["auto", "claude", "openai"] {
        a.set_engine(id, true, 1).unwrap();
        assert_eq!(a.complete_engine("legacy", &AtomicBool::new(false), None).1.engine, if id == "auto" { "agy" } else { id });
    }
    let saved = (memory.engine_models(), memory.engine_efforts());
    for (i, engine) in api::ENGINES.into_iter().enumerate() {
        a.set_engine(engine.id(), true, 2).unwrap();
        let reply = b.aether.say("synthetic private question").unwrap();
        assert!(reply.reply.ends_with(engine.id()));
        assert!(memory.aether_turns(100).is_empty());
        assert_eq!(a.engine_effort(engine.id()), None);
        assert_eq!(a.engine_model(engine.id()), format!("{}-fixture", engine.id()));
        assert_eq!((memory.engine_models(), memory.engine_efforts()), saved);
        let rows = usage.by_provider(0);
        let row = rows.iter().find(|row| row.provider == engine.id()).unwrap();
        assert_eq!((&row.model, row.totals.calls, row.totals.usage.input, row.totals.usage.cache_read), (&a.engine_model(engine.id()), 1, Some(19), Some(0)));
        assert_eq!(rows.iter().filter(|row| api::Engine::from_id(&row.provider).is_some()).count(), i + 1);
        assert!(!serde_json::to_string(&rows).unwrap().contains("synthetic private"));
    }
    assert_eq!(legacy.0.lock().unwrap().len(), 3, "API success never reaches a legacy provider");
}

// odd/tasks/chat-envelope-direct-apis-spend-prompt.md S3: what a direct API key was charged is kept by day.
#[test]
fn an_answered_direct_api_call_adds_its_price_to_the_spend_of_its_key_and_no_other_engine_does() {
    struct Priced(api::Engine, &'static str);
    impl assistant::Provider for Priced {
        fn name(&self) -> &'static str { self.0.id() }
        fn model(&self) -> String { self.1.into() }
        fn readiness(&self) -> Result<(), String> { Ok(()) }
        fn run(&self, _: &str, _: &AtomicBool, _: &assistant::Limits) -> Result<ProviderReply, AssistantError> {
            Ok(ProviderReply { response: r#"{"say":"fixture answer"}"#.into(), model: self.model(),
                usage: Some(assistant::usage::Usage { input: Some(1000), output: Some(200), cache_read: Some(400), cache_miss: Some(600), ..Default::default() }) })
        }
    }
    let legacy = Arc::new(FakeProvider::default());
    let mut input = inputs(legacy.clone());
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    input.memory = Some(memory.clone());
    let usage = input.spend.usage_log();
    let apis = [(api::Engine::Anthropic, "claude-opus-5-5"), (api::Engine::OpenAi, "gpt-6.1-sol"), (api::Engine::Local, "qwen3:4b")]
        .map(|(engine, model)| (engine, Arc::new(Priced(engine, model)) as Arc<dyn assistant::Provider>));
    let b = Backend::new_with_apis(input, callbacks(), apis);
    let a = &b.assistant;
    a.set_claude(legacy.clone());
    a.set_openai(legacy.clone());
    let now = crate::collector::now_ms;
    for id in ["auto", "claude", "openai"] {
        a.set_engine(id, true, 1).unwrap();
        a.complete_engine("legacy", &AtomicBool::new(false), None).0.unwrap();
    }
    assert!(memory.api_spend(now()).is_empty(), "an engine that is not billed to an API key spends nothing here");
    for engine in api::ENGINES {
        a.set_engine(engine.id(), true, 2).unwrap();
        b.aether.say("synthetic private question").unwrap();
    }
    let spend = memory.api_spend(now());
    // `local` answered too (usage counted below) and costs nothing: no spend row at all, not even a «sin precio» one.
    assert!(spend.iter().all(|s| s.provider != "local"), "{spend:?}");
    let local = usage.by_provider(0).into_iter().find(|row| row.provider == "local").expect("the local call is counted");
    assert_eq!((local.model.as_str(), local.totals.calls, local.totals.usage.input), ("qwen3:4b", 1, Some(1000)));
    // 600 plain + 400 cached + 200 out: Opus 5.5 at 4 / 0.20 / 20, GPT-6.1 Sol at 2 / 0.10 / 10 dollars per million.
    assert_eq!(spend.iter().map(|s| (s.provider.as_str(), s.today_micro_usd, s.month_micro_usd, s.month_unpriced)).collect::<Vec<_>>(),
        [("anthropic-api", 6480, 6480, 0), ("openai-api", 3240, 3240, 0)]);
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
