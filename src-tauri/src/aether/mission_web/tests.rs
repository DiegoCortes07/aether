use super::*;
use crate::web_research::settings::Mode;

#[test]
fn mission_web_policy_uses_the_global_choice_and_only_trusted_explicit_intent() {
    assert_eq!(policy(Mode::Local, Intent::ExplicitYes), Policy::No);
    assert_eq!(policy(Mode::Always, Intent::Unspecified), Policy::Yes);
    assert_eq!(policy(Mode::Auto, Intent::ExplicitYes), Policy::Yes);
    assert_eq!(policy(Mode::Auto, Intent::Unspecified), Policy::Ask);
    assert_eq!(policy(Mode::Auto, Intent::ExplicitNo), Policy::No);
    assert_eq!(policy(Mode::Ask, Intent::ExplicitYes), Policy::Yes);
    assert_eq!(policy(Mode::Ask, Intent::Unspecified), Policy::Ask);
    assert_eq!(policy(Mode::Always, Intent::ExplicitNo), Policy::No);
    assert_eq!(policy(Mode::Ask, Intent::ExplicitNo), Policy::No);
}

#[test]
fn mission_web_intent_recognizes_public_research_but_not_local_work_or_unrelated_negation() {
    for request in [
        "Busca en internet fuentes públicas sobre volcanes",
        "Investiga fuentes externas sobre el tema",
        "Sin usar el escritorio, investiga en internet el clima de hoy",
        "Investiga sobre la Hackmas de fly.io",
        "Search online for public sources about volcanoes",
        "What are the latest public findings?",
    ] { assert_eq!(intent(request), Intent::ExplicitYes, "{request:?}"); }
    for request in [
        "Investiga este módulo",
        "Hazlo sin usar el escritorio",
        "No busques en internet, trabaja solo local",
        "Do not search online; use the checked-in docs",
    ] { assert_ne!(intent(request), Intent::ExplicitYes, "{request:?}"); }
    assert_eq!(intent("No busques en internet; usa solo fuentes locales"), Intent::ExplicitNo);
    assert_eq!(intent("Hazlo sin usar el escritorio"), Intent::Unspecified);
}

#[test]
fn mission_web_launch_config_is_typed_and_cannot_accept_a_command_or_file() {
    let token = mcp_bridge::new_token();
    let secret = mcp_bridge::SecretFile::create(&token).unwrap();
    let config = LaunchConfig::Bridge { label: mcp_bridge::new_label(), token_file: secret.path().to_owned() };
    assert!(config.valid());
    assert!(!format!("{config:?}").contains(&token));
    assert!(!serde_json::to_string(&config).unwrap().contains(&token));
    assert!(serde_json::from_str::<LaunchConfig>(r#"{"kind":"bridge","configPath":"../../outside.json"}"#).is_err());
    assert!(!LaunchConfig::Bridge { label: "../command".into(), token_file: secret.path().to_owned() }.valid());
    assert!(!LaunchConfig::Bridge { label: mcp_bridge::new_label(), token_file: std::path::PathBuf::from("\\\\server\\share\\token") }.valid());
    let mut args = Vec::new();
    let none = |_: &str| None;
    let env = config.configure("opencode", &mut args, &none).unwrap();
    assert_eq!(env[0].0, "OPENCODE_CONFIG");
    assert!(args.is_empty());
    let deny = LaunchConfig::Blocked.configure("opencode", &mut args, &none).unwrap();
    assert_eq!(deny[0].0, "OPENCODE_CONFIG_CONTENT");
    let rules: Value = serde_json::from_str(deny[0].1.to_str().unwrap()).unwrap();
    for tool in ["webfetch", "websearch", "codesearch"] {
        assert_eq!(rules["permission"][tool], "deny");
    }
    assert!(LaunchConfig::Blocked.configure("opencode", &mut args, &|_| Some("existing".into())).is_err());
    assert!(config.configure("opencode", &mut args, &|_| Some("existing".into())).is_err());
    config.configure("claude", &mut args, &none).unwrap();
    assert_eq!(args[0], "--mcp-config");
    assert!(config.configure("codex", &mut args, &none).is_err());
    args.clear();
    LaunchConfig::Blocked.configure("codex", &mut args, &none).unwrap();
    assert_eq!(args[1], "web_search=disabled");
    args.clear();
    LaunchConfig::Native.configure("codex", &mut args, &none).unwrap();
    assert_eq!(args[1], "web_search=\"live\"");
    let options: crate::terminal::protocol::LaunchOptions =
        serde_json::from_value(json!({"missionWeb":config})).unwrap();
    assert!(options.mission_web.is_none());
}

#[test]
fn mission_web_host_exposes_only_two_read_only_tools_and_rejects_extra_arguments() {
    let host = MissionHost {
        allowed: Box::new(|| true),
        search: Arc::new(|_, _| Err("must not run".into())),
        fetch: Arc::new(|_, _| Err("must not run".into())),
        stop: Arc::new(AtomicBool::new(false)),
    };
    let tools = host.tools();
    assert_eq!(tools.iter().map(|tool| tool["name"].as_str().unwrap()).collect::<Vec<_>>(), [SEARCH, FETCH]);
    assert!(tools.iter().all(|tool| tool["annotations"]["readOnlyHint"] == true));
    assert!(tools.iter().all(|tool| tool["inputSchema"]["additionalProperties"] == false));
    assert!(host.call(SEARCH, json!({"query":"volcanes", "other":"bad"})).1);
    assert!(host.call(FETCH, json!({"url":"https://example.org/", "other":"bad"})).1);
    assert!(host.call("shell", json!({"command":"whoami"})).1);
}

#[test]
fn mission_web_host_does_not_relay_raw_provider_errors_or_run_when_stopped() {
    let called = Arc::new(AtomicBool::new(false));
    let fetch_called = called.clone();
    let host = MissionHost {
        allowed: Box::new(|| true),
        search: Arc::new(|_, _| Err("TOP-SECRET raw provider failure".into())),
        fetch: Arc::new(move |_, _| { fetch_called.store(true, Ordering::SeqCst); Err("TOP-SECRET raw provider failure".into()) }),
        stop: Arc::new(AtomicBool::new(false)),
    };
    let (text, failed) = host.call(SEARCH, json!({"query":"volcanes"}));
    assert!(failed && text == REFUSED);
    assert!(!text.contains("TOP-SECRET"));

    assert!(host.call(FETCH, json!({"url":"https://localhost/"})).1);
    assert!(!called.load(Ordering::SeqCst));
    let stopped = MissionHost { stop: Arc::new(AtomicBool::new(true)), ..host };
    assert!(stopped.call(FETCH, json!({"url":"https://example.org/"})).1);
    assert!(!called.load(Ordering::SeqCst), "a stopped broker must not reach the provider");
}

#[test]
fn mission_web_configured_search_prefers_active_engines_native_search() {
    use crate::assistant::{Assistant, AssistantError, Limits, Provider, ProviderReply};
    use crate::monitor::Monitor;
    use crate::store::EventStore;
    use crate::web_research::{native_evidence, NativeSearch};
    use std::sync::Mutex;

    struct NativeStub(Arc<Mutex<Vec<String>>>);
    impl Provider for NativeStub {
        fn name(&self) -> &'static str { "agy" }
        fn model(&self) -> String { "stub".into() }
        fn readiness(&self) -> Result<(), String> { Ok(()) }
        fn native_search(&self) -> Option<NativeSearch> {
            let calls = self.0.clone();
            Some(NativeSearch::new("AGY", "AGY · search_web", move |query, _| {
                calls.lock().unwrap().push(query.to_owned());
                native_evidence(
                    "Resultado verificado por búsqueda nativa de AGY sobre volcanes activos.",
                    vec![("USGS".into(), "https://www.usgs.gov/programs/VHP".into())],
                    None,
                )
            }))
        }
        fn run(&self, _: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> {
            unreachable!("mission search must not run chat completion")
        }
    }

    let seen = Arc::new(Mutex::new(Vec::new()));
    let provider: Arc<dyn Provider> = Arc::new(NativeStub(seen.clone()));
    let assistant = Arc::new(Assistant::new(Arc::new(EventStore::new(8)), provider, None, Limits::default()));
    let aether = super::super::Aether::new(assistant, Arc::new(Monitor::new(Arc::new(|_| {}))), Arc::new(|_| {}));
    let search = configured_search_for(Arc::downgrade(&aether));
    let (label, answer) = search("volcanes activos", &AtomicBool::new(false)).unwrap();
    assert_eq!(label, "AGY");
    assert_eq!(*seen.lock().unwrap(), ["volcanes activos"]);
    assert_eq!(answer.sources[0].url, "https://www.usgs.gov/programs/VHP");
}
