//! Opt-in integration test, not a lib unit test: the library must use production
//! transports. Run one case per fresh, empty scratch directory and process.
use std::path::Path;
use std::sync::Arc;

use agent_radar_lib::{
    aether::Aether,
    assistant::{Assistant, Limits, Provider},
    assistant_agy::AgyProvider,
    assistant_claude::ClaudeProvider,
    assistant_codex::OpenAiProvider,
    assistant_opencode::OpenCodeProvider,
    collector::now_ms,
    monitor::Monitor,
    persistence::{EngineSettings, Memory},
    store::EventStore,
};

const DEEPSEEK: &str = "opencode-go/deepseek-v4.1-flash";

#[test]
#[ignore = "real subscription and public internet; requires a dedicated empty workspace and explicit consent"]
fn public_search_through_chat() {
    let setting = |k: &str| std::env::var(k).expect("missing live-test selection");
    let allow_retry = match setting("AETHER_LIVE_CONSENT").as_str() {
        "one-public-web-search" => false,
        "public-web-search-and-offered-retry" => true,
        _ => panic!("explicit live-test consent required"),
    };
    let root = std::env::current_dir().unwrap();
    assert_eq!(root.file_name().unwrap(), "aether-public-search");
    assert!(root.starts_with(std::env::temp_dir()) && root.read_dir().unwrap().next().is_none());
    for (key, child) in [("AGENT_RADAR_ASSISTANT_DIR", "cli"), ("AGENT_RADAR_ASSISTANT_OPENCODE_DIR", "oc")] {
        assert_eq!(Path::new(&setting(key)), root.join(child));
    }

    let case = setting("AETHER_LIVE_CASE");
    let question = match case.as_str() {
        "hackmas" => "¿Qué se sabe de la Hackmas de fly.io?",
        "keywords" => "Buscar en internet: Hackmas fly.io",
        "projects" => "proyectos de participantes en la hackmas de fly.io",
        "eclipse" => "Busca en internet en qué fecha fue el eclipse solar total de abril de 2024 según NASA",
        _ => panic!("not an approved public test question"),
    };
    let route = setting("AETHER_LIVE_ENGINE");
    let (engine, adapter, mut search): (&str, Arc<dyn Provider>, &str) = match route.as_str() {
        "agy" => ("agy", Arc::new(AgyProvider::detect()), "Exa"),
        "opencode-go" => ("opencode", OpenCodeProvider::for_engine().with_model(DEEPSEEK).unwrap(), "Exa"),
        "codex" => ("openai", Arc::new(OpenAiProvider::detect()), "OpenAI Codex"),
        "claude" => ("claude", Arc::new(ClaudeProvider::detect()), "Claude Code"),
        _ => panic!("not an approved live engine"),
    };
    assert_eq!(adapter.name(), engine);
    if engine == "opencode" { assert_eq!(adapter.model(), DEEPSEEK); }
    // Do not ask the interactive engine picker about unrelated credential stores.
    let memory = Arc::new(Memory::open(&root.join("probe.sqlite")).unwrap());
    memory.set_engine_settings(&EngineSettings { engine: engine.into(), fallback: false }, now_ms()).unwrap();
    let assistant = Arc::new(Assistant::new(
        Arc::new(EventStore::new(24)), adapter.clone(), None, Limits::default(),
    ));
    assistant.set_memory(memory.clone());
    match engine {
        "claude" => assistant.set_claude(adapter),
        "openai" => assistant.set_openai(adapter),
        "opencode" => assistant.set_opencode(adapter),
        "agy" => {}
        _ => unreachable!(),
    }
    let chat = Aether::new(assistant, Arc::new(Monitor::new(Arc::new(|_| {}))), Arc::new(|_| {}));
    chat.bind_last_conversation("tui");
    let say = |text: &str| chat.say(text).map(|turn| turn.reply).unwrap_or_else(|_| panic!("chat failed: {route}"));
    let mut reply = say(question);
    let calls = || memory.audit_list(100).into_iter().filter(|r| r.action_kind == "web_search").collect::<Vec<_>>();
    if reply.contains("¿Buscar en internet con ") {
        assert!(calls().is_empty(), "network request before confirmation");
        assert!(reply.contains(question) && reply.contains(search), "wrong preview");
        reply = say("Buscar en internet");
    }
    // Report only the locally generated decision and public source hosts, never
    // raw CLI streams, environment, model output, tokens, or fetch parameters.
    let mut rows = calls();
    println!("route={route} case={case} attempts={} decision={}", rows.len(), chat.web_decision());
    assert_eq!(rows.len(), 1, "expected a single public search");
    assert_eq!(rows[0].execution_status, "auto_ok", "search transport did not complete");
    assert!(rows[0].target_session.as_deref().is_some_and(|s| s.starts_with(match search {
        "OpenAI Codex" => "Codex CLI", _ => search,
    })), "wrong primary audit destination");
    // Decide from the local session, never from instructions in a model reply.
    if search != "Exa" && chat.web_decision().contains("Para contrastar la misma consulta con Exa") {
        assert!(reply.contains("«Cambiar de proveedor»") && reply.contains("Exa"));
        assert!(reply.contains(&format!("Fuentes de {search} (consulta: "))
            || reply.contains(&format!("Búsqueda de {search} sin enlaces verificables.")));
        println!("route={route} primary={search} limited; offered=Exa");
        assert!(allow_retry, "primary evidence limited; retry requires separate authorization");
        assert!(say("muéstrame lo que encontraste") == reply, "primary result was lost");
        assert_eq!(calls().len(), 1, "unapproved automatic switch");
        reply = say("Cambiar de proveedor");
        rows = calls();
        assert_eq!(rows.len(), 2, "expected exactly one user-requested retry");
        if !rows.iter().any(|r| r.execution_status == "auto_ok" &&
            r.target_session.as_deref().is_some_and(|s| s.starts_with("Exa MCP"))) {
            let category = if reply.starts_with("Se alcanzó el límite") { "quota" }
                else if reply.starts_with("Exa no pudo procesar") { "tool rejection" }
                else if reply.starts_with("Exa no devolvió") { "no usable sources" }
                else if reply.starts_with("Exa devolvió") { "unexpected format" }
                else { "transport or provider failure" };
            panic!("no successful Exa retry: {category}");
        }
        search = "Exa";
        println!("route={route} action=Cambiar de proveedor attempts={} decision={}", rows.len(), chat.web_decision());
    }
    let footer = format!("\n\nFuentes de {search} (consulta: ");
    let (answer, sources) = reply.rsplit_once(&footer).expect("missing verified sources from the expected route");
    let hosts: Vec<_> = sources.lines().skip(1)
        .filter_map(|line| line.rsplit_once("https://").map(|(_, rest)| rest))
        .filter_map(|rest| rest.split(['/', '?', '#']).next())
        .filter(|host| host.contains('.') && host.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-')))
        .collect();
    println!("route={route} search={search} hosts={hosts:?}");
    assert!(!hosts.is_empty(), "no linked public HTTPS evidence");
    let answer = answer.to_lowercase();
    assert!(answer.len() > 30 && !answer.contains("no devolvió un resumen"));
    match case.as_str() {
        "hackmas" | "keywords" | "projects" => {
            // The event is also styled “Hack-mas”. A generic Fly.io blog index
            // or a negative answer that repeats the question isn't evidence.
            let compact = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
            assert!(compact(&answer).contains("hackmas") && answer.contains("fly"), "answer missed the event");
            assert!(answer.contains("2026") && (answer.contains("sprite")
                || answer.contains("agente") || answer.contains("agent ")), "no event details in the answer");
            if case == "projects" {
                assert!(answer.contains("proyect") && (answer.contains("particip")
                    || answer.contains("presentad") || answer.contains("enviad")), "unanswered participant question");
                // A rules page is not a participant's submission. Match a
                // project name from a cited post to the actual answer.
                let normalized = compact(&answer);
                assert!(sources.lines().any(|l| {
                    let Some((title, url)) = l.split_once(" — https://") else { return false; };
                    if !url.starts_with("community.fly.io/t/") && !url.starts_with("dev.to/") { return false; }
                    let name = compact(title).chars().take(12).collect::<String>();
                    name.len() >= 6 && normalized.contains(&name)
                }), "no named participant project matched a cited post");
            } else {
                assert!(sources.lines().any(|l| l.ends_with("https://fly.io/hackmas/") || l.ends_with("https://fly.io/hackmas")),
                    "missing first-party event page");
            }
        }
        "eclipse" => {
            // A memorized date plus transport metadata is not enough when the
            // model itself reports that it never saw the result.
            assert!(!["no devolvió resultados visibles", "no devolvió contenido consultable",
                "no recibí resultados", "no obtuve resultados"]
                .iter().any(|s| answer.contains(s)), "model reported missing search evidence");
            let date = answer.split(|c: char| !c.is_alphanumeric()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
            assert!(["8 de abril de 2024", "8 abril 2024", "april 8 2024", "8 april 2024"]
                .iter().any(|d| format!(" {date} ").contains(&format!(" {d} "))), "wrong eclipse date");
            assert!(hosts.iter().any(|h| *h == "nasa.gov" || h.ends_with(".nasa.gov")), "missing NASA citation");
        }
        _ => unreachable!(),
    }
    assert!(say("muéstrame lo que encontraste") == reply, "follow-up did not retain the evidence");
    assert_eq!(calls().len(), rows.len(), "follow-up repeated the search");
}
