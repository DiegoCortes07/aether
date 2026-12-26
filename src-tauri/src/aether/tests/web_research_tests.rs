//! Exercise the same provider capability used in production; ordinary model calls
//! and native public requests have separate recorders.
use super::*;
use crate::assistant::api::Engine;
use crate::web_research::{native_evidence, NativeAnswer};

pub(super) const REQUEST: &str = "Investiga el calendario de eclipses";

pub(super) fn sample() -> NativeAnswer {
    native_evidence("El próximo eclipse será visible en Chile.", vec![
        ("NASA Eclipse Calendar".into(), "https://science.nasa.gov/eclipses/".into()),
    ], None).unwrap()
}

struct SearchProvider {
    calls: Arc<Mutex<Vec<String>>>,
    result: Result<NativeAnswer, String>,
    ordinary: Arc<Seq>,
}

impl Provider for SearchProvider {
    fn name(&self) -> &'static str { "claude" }
    fn model(&self) -> String { "search-model".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn native_search(&self) -> Option<crate::web_research::NativeSearch> {
        let (calls, result) = (self.calls.clone(), self.result.clone());
        Some(crate::web_research::NativeSearch::telling("Claude Code", "Claude Code · WebSearch", move |query, _, found| {
            calls.lock().unwrap().push(query.to_owned());
            if let Ok(answer) = &result { found(answer.sources.len()); }
            result.clone()
        }))
    }
    fn run(&self, prompt: &str, stop: &AtomicBool, limits: &Limits) -> Result<ProviderReply, AssistantError> {
        self.ordinary.run(prompt, stop, limits)
    }
}

fn provider(r: &Rig, result: Result<NativeAnswer, &str>) -> Arc<SearchProvider> {
    Arc::new(SearchProvider {
        calls: Arc::new(Mutex::new(Vec::new())),
        result: result.map_err(str::to_owned),
        ordinary: r.seq.clone(),
    })
}

pub(super) fn fake(r: &Rig, result: Result<NativeAnswer, &str>) -> Arc<Mutex<Vec<String>>> {
    let selected = provider(r, result);
    r.aether.assistant.set_claude(selected.clone());
    r.aether.assistant.set_engine("claude", true, 1).unwrap();
    selected.calls.clone()
}

#[test]
fn native_search_answers_in_one_turn_without_a_card_or_another_model() {
    let r = rig(&[], none());
    let calls = fake(&r, Ok(sample()));
    let reply = r.aether.say(REQUEST).unwrap().reply;
    assert!(reply.contains("El próximo eclipse") && reply.contains("Claude Code"), "{reply}");
    assert!(reply.contains("NASA Eclipse Calendar") && reply.contains("https://science.nasa.gov/eclipses/"), "{reply}");
    assert_eq!(*calls.lock().unwrap(), [REQUEST]);
    assert!(r.aether.question_expires().is_none() && r.prompts().is_empty());
    assert!(!r.events().iter().any(|e| matches!(e, AetherEvent::Confirm { .. })));
    assert_eq!(r.says().last(), Some(&reply));
    let audit = r.memory.audit_list(100);
    let web = audit.iter().filter(|a| a.action_kind == "web_search").collect::<Vec<_>>();
    assert_eq!(web.len(), 1);
    assert!(!web[0].approved_by_user && web[0].execution_status == "auto_ok");
    assert_eq!(web[0].target_session.as_deref(), Some("Claude Code · WebSearch"));
    assert!(!serde_json::to_string(web[0]).unwrap().contains("eclipses"));
}

#[test]
fn a_search_tells_what_it_looks_for_and_with_whom_and_then_how_much_was_found() {
    use super::stages::Stage;
    let r = rig(&[], none());
    fake(&r, Ok(sample()));
    let console = r.aether.console_events();
    r.aether.say(REQUEST).unwrap();
    let (mut told, mut ended) = (Vec::new(), Vec::new());
    for message in console.try_iter() {
        match message {
            ConsoleMessage::Stage { stage, .. } => told.push(stage),
            ConsoleMessage::Event(ConsoleEvent { event: AetherEvent::Tool { tool, .. }, argument, .. }) => ended.push((tool, argument)),
            _ => {}
        }
    }
    let provider = || "Claude Code".to_owned();
    assert_eq!(told, [Stage::Web { query: REQUEST.into(), provider: provider() }, Stage::Results { provider: provider(), count: 1 }]);
    assert_eq!(ended, [("web_search".to_owned(), Some(REQUEST.to_owned()))]);
}

#[test]
fn native_search_respects_the_selected_direct_api_even_when_another_provider_is_named() {
    for api in [Engine::Anthropic, Engine::OpenAi] {
        let r = rig(&[], none());
        let other = fake(&r, Ok(sample()));
        let selected = provider(&r, Ok(sample()));
        r.aether.assistant.set_api(api, selected.clone());
        r.aether.assistant.set_engine(api.id(), false, 1).unwrap();
        let request = "Investiga con Claude Code sobre el calendario de eclipses";
        let reply = r.aether.say(request).unwrap().reply;
        assert!(reply.contains("El próximo eclipse"), "{reply}");
        assert_eq!(*selected.calls.lock().unwrap(), [request]);
        assert_eq!(r.aether.assistant.engine_settings().engine, api.id());
        assert!(other.lock().unwrap().is_empty() && r.prompts().is_empty());
    }
}

#[test]
fn an_unsupported_engine_uses_the_search_only_transport_not_a_named_chat_provider() {
    for engine in ["opencode", "deepseek", "agy"] {
        let r = rig(&[], none());
        let other = provider(&r, Ok(sample()));
        r.aether.assistant.set_api(Engine::OpenAi, other.clone());
        r.aether.assistant.set_opencode(r.seq.clone());
        r.aether.assistant.set_deepseek(r.seq.clone());
        r.aether.assistant.set_engine(engine, false, 1).unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let sent = calls.clone();
        *r.aether.test_web_fallback.lock().unwrap() = Some(crate::web_research::NativeSearch::new(
            "Exa", "Exa MCP", move |query, _| {
                sent.lock().unwrap().push(query.to_owned());
                Ok(sample())
            },
        ));
        let query = "Investiga con OpenAI API sobre eclipses";
        let reply = r.aether.say(query).unwrap().reply;
        assert!(reply.contains("Fuentes de Exa") && reply.contains("science.nasa.gov"), "{reply}");
        assert_eq!(*calls.lock().unwrap(), [query]);
        assert_eq!(r.aether.assistant.engine_settings().engine, engine);
        assert!(other.calls.lock().unwrap().is_empty() && r.prompts().is_empty());
        assert!(r.aether.question_expires().is_none());
        let audit = r.memory.audit_list(100);
        let web = audit.iter().filter(|a| a.action_kind == "web_search").collect::<Vec<_>>();
        assert_eq!(web.len(), 1);
        assert_eq!(web[0].target_session.as_deref(), Some("Exa MCP"));
        assert!(!serde_json::to_string(web[0]).unwrap().contains("eclipses"));
    }
}

#[test]
fn a_failed_independent_search_gives_a_safe_next_step_without_another_attempt() {
    for (name, next) in [("Tavily", "revisa la clave"), ("Exa", "configura Tavily")] {
        let r = rig(&[], none());
        r.aether.assistant.set_engine("agy", false, 1).unwrap();
        *r.aether.test_web_fallback.lock().unwrap() = Some(crate::web_research::NativeSearch::new(
            name, name, |_, _| Err("sensitive-marker".into()),
        ));
        let reply = r.aether.say(REQUEST).unwrap().reply;
        assert!(reply.contains(name) && reply.contains(next) && !reply.contains("sensitive-marker"), "{reply}");
        assert!(r.prompts().is_empty());
        let audit = r.memory.audit_list(100);
        assert_eq!(audit.iter().filter(|a| a.action_kind == "web_search").count(), 1);
    }
}

#[test]
fn a_failed_native_search_does_not_retry_expose_diagnostics_or_fall_back() {
    for failure in [Err("sensitive-marker"), Ok(native_evidence("", Vec::new(), None).unwrap())] {
        let r = rig(&[], none());
        let calls = fake(&r, failure);
        let reply = r.aether.say(REQUEST).unwrap().reply;
        assert_eq!(*calls.lock().unwrap(), [REQUEST]);
        assert!(reply.contains("Claude Code") && !reply.contains("sensitive-marker"), "{reply}");
        assert!(r.aether.question_expires().is_none() && r.prompts().is_empty());
        assert!(!format!("{:?}", r.events()).contains("sensitive-marker"));
        assert!(r.memory.audit_list(100).iter().any(|a| a.action_kind == "web_search" && a.execution_status == "failed"));
    }
}

#[test]
fn web_research_offline_never_opens_a_card_or_sends_a_query() {
    // Isolate this process-wide switch from every other test in the suite.
    if std::env::var_os("RADAR_OFFLINE_SEARCH_TEST").is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["web_research_offline_never_opens_a_card_or_sends_a_query", "--nocapture"])
            .env("RADAR_OFFLINE_SEARCH_TEST", "1").env("AETHER_OFFLINE", "1").status().unwrap();
        assert!(status.success());
        return;
    }
    let r = rig(&[], none());
    let calls = fake(&r, Ok(sample()));
    let reply = r.aether.say(REQUEST).unwrap().reply;
    assert!(reply.contains("sin conexión"), "{reply}");
    let task = "Busca en internet el calendario de eclipses";
    let prompt = crate::aether::edit::handoff::with_task_done_instruction(task.into());
    assert_eq!(prompt, format!("{task} {}", crate::aether::edit::handoff::TASK_DONE_INSTRUCTION));
    assert!(r.aether.say("Investiga con Claude Code volcanes").unwrap().reply.contains("sin conexión"));
    assert!(r.aether.question_expires().is_none());
    assert!(calls.lock().unwrap().is_empty() && r.prompts().is_empty());
}
