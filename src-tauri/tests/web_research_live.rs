//! Opt-in integration tests, not lib unit tests: the library must use production
//! transports. Run one case (or the 6x10 matrix) per fresh, empty scratch directory and process.
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use agent_radar_lib::{
    aether::Aether,
    assistant::{Assistant, Limits, Provider},
    assistant_agy::AgyProvider,
    assistant_anthropic_api::AnthropicApiProvider,
    assistant_claude::ClaudeProvider,
    assistant_codex::OpenAiProvider,
    assistant_openai_api::OpenAiApiProvider,
    assistant_opencode::OpenCodeProvider,
    collector::now_ms,
    deepseek_balance::{KeyStore, OsKeyStore},
    monitor::Monitor,
    persistence::{EngineSettings, Memory},
    store::EventStore,
};

const DEEPSEEK: &str = "opencode-go/deepseek-v4.1-flash";
const DEFAULT_OPENAI_API_MODEL: &str = "gpt-6.1-sol";
const DEFAULT_ANTHROPIC_API_MODEL: &str = "claude-sonnet-5-5";
const ALL_ENGINES: [&str; 6] = ["codex", "claude", "agy", "opencode", "openai-api", "anthropic-api"];

struct LiveRoute {
    engine: &'static str,
    adapter: Arc<dyn Provider>,
    search_label: &'static str,
    audit_prefix: &'static str,
}

fn require_isolated_scratch() -> std::path::PathBuf {
    let root = std::env::current_dir().unwrap();
    assert_eq!(root.file_name().unwrap(), "aether-public-search");
    assert!(root.starts_with(std::env::temp_dir()) && root.read_dir().unwrap().next().is_none());
    for (key, child) in [("AGENT_RADAR_ASSISTANT_DIR", "cli"), ("AGENT_RADAR_ASSISTANT_OPENCODE_DIR", "oc")] {
        let configured = std::env::var(key).expect("missing isolated assistant dir env var");
        assert_eq!(Path::new(&configured), root.join(child));
    }
    root
}

fn build_route(route: &str) -> LiveRoute {
    let custom_model = std::env::var("AETHER_LIVE_MODEL").ok().filter(|m| !m.trim().is_empty());
    match route {
        "agy" => {
            let base = AgyProvider::detect();
            let adapter: Arc<dyn Provider> = match custom_model.as_deref() {
                Some(model) => base.with_model(model).expect("valid AGY live model"),
                None => Arc::new(base),
            };
            LiveRoute { engine: "agy", adapter, search_label: "AGY", audit_prefix: "AGY · search_web" }
        }
        "opencode" | "opencode-go" => {
            let model = custom_model.as_deref().unwrap_or(DEEPSEEK);
            let adapter = OpenCodeProvider::for_engine().with_model(model).expect("valid OpenCode provider/model");
            LiveRoute { engine: "opencode", adapter, search_label: "OpenCode", audit_prefix: "OpenCode · websearch" }
        }
        "codex" | "openai" => {
            let base = OpenAiProvider::detect();
            let adapter: Arc<dyn Provider> = match custom_model.as_deref() {
                Some(model) => base.with_model(model).expect("valid Codex live model"),
                None => Arc::new(base),
            };
            LiveRoute { engine: "openai", adapter, search_label: "OpenAI Codex", audit_prefix: "Codex CLI" }
        }
        "claude" => {
            let base = ClaudeProvider::detect();
            let adapter: Arc<dyn Provider> = match custom_model.as_deref() {
                Some(model) => base.with_model(model).expect("valid Claude live model"),
                None => Arc::new(base),
            };
            LiveRoute { engine: "claude", adapter, search_label: "Claude Code", audit_prefix: "Claude Code" }
        }
        "openai-api" => {
            let model = custom_model.as_deref().unwrap_or(DEFAULT_OPENAI_API_MODEL);
            let store = OsKeyStore::new("openai-api-key");
            let key = Arc::new(move || {
                store.get().ok().flatten()
                    .or_else(|| std::env::var("OPENAI_API_KEY").ok())
                    .filter(|v| !v.trim().is_empty())
            });
            let adapter = Arc::new(OpenAiApiProvider::new(key, model).expect("valid OpenAI API model"));
            LiveRoute { engine: "openai-api", adapter, search_label: "OpenAI API", audit_prefix: "https://api.openai.com/v1/responses" }
        }
        "anthropic-api" => {
            let model = custom_model.as_deref().unwrap_or(DEFAULT_ANTHROPIC_API_MODEL);
            let store = OsKeyStore::new("anthropic-api-key");
            let key = Arc::new(move || {
                store.get().ok().flatten()
                    .or_else(|| std::env::var("ANTHROPIC_API_KEY").ok())
                    .filter(|v| !v.trim().is_empty())
            });
            let adapter = Arc::new(AnthropicApiProvider::new(key, model, "").expect("valid Anthropic API model"));
            LiveRoute { engine: "anthropic-api", adapter, search_label: "Anthropic API", audit_prefix: "https://api.anthropic.com/v1/messages" }
        }
        _ => panic!("not an approved live engine: {route}"),
    }
}

fn wire_chat(root: &Path, db_name: &str, built: &LiveRoute) -> (Arc<Aether>, Arc<Memory>) {
    assert_eq!(built.adapter.name(), built.engine);
    let memory = Arc::new(Memory::open(&root.join(db_name)).unwrap());
    memory.set_engine_settings(&EngineSettings { engine: built.engine.into(), fallback: false }, now_ms()).unwrap();
    let assistant = Arc::new(Assistant::new(
        Arc::new(EventStore::new(24)), built.adapter.clone(), None, Limits::default(),
    ));
    assistant.set_memory(memory.clone());
    match built.engine {
        "claude" => assistant.set_claude(built.adapter.clone()),
        "openai" => assistant.set_openai(built.adapter.clone()),
        "opencode" => assistant.set_opencode(built.adapter.clone()),
        "openai-api" => assistant.set_openai_api(built.adapter.clone()),
        "anthropic-api" => assistant.set_anthropic_api(built.adapter.clone()),
        "agy" => {}
        _ => unreachable!(),
    }
    let chat = Aether::new(assistant, Arc::new(Monitor::new(Arc::new(|_| {}))), Arc::new(|_| {}));
    chat.bind_last_conversation("tui");
    (chat, memory)
}

fn extract_hosts(sources: &str) -> Vec<&str> {
    sources.lines().skip(1)
        .filter_map(|line| line.rsplit_once("https://").map(|(_, rest)| rest))
        .filter_map(|rest| rest.split(['/', '?', '#']).next())
        .filter(|host| host.contains('.') && host.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-')))
        .collect()
}

fn compact(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

#[test]
#[ignore = "real subscription and public internet; requires a dedicated empty workspace and explicit consent"]
fn public_search_through_chat() {
    let setting = |k: &str| std::env::var(k).expect("missing live-test selection");
    let allow_retry = match setting("AETHER_LIVE_CONSENT").as_str() {
        "one-public-web-search" => false,
        "public-web-search-and-offered-retry" => true,
        _ => panic!("explicit live-test consent required"),
    };
    let root = require_isolated_scratch();

    let case = setting("AETHER_LIVE_CASE");
    let question = match case.as_str() {
        "hackmas" => "¿Qué se sabe de la Hackmas de fly.io?",
        "keywords" => "Buscar en internet: Hackmas fly.io",
        "projects" => "proyectos de participantes en la hackmas de fly.io",
        "eclipse" => "Busca en internet en qué fecha fue el eclipse solar total de abril de 2024 según NASA",
        _ => panic!("not an approved public test question"),
    };
    let route = setting("AETHER_LIVE_ENGINE");
    let built = build_route(&route);
    let mut search = built.search_label;
    let (chat, memory) = wire_chat(&root, "probe.sqlite", &built);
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
    assert!(!rows.is_empty(), "expected at least one public search");
    assert_eq!(rows[0].execution_status, "auto_ok", "search transport did not complete");
    assert!(rows[0].target_session.as_deref().is_some_and(|s| s.starts_with(built.audit_prefix)),
        "wrong primary audit destination: {:?}", rows[0].target_session);
    // Decide from the local session, never from instructions in a model reply.
    if search != "Exa" && chat.web_decision().contains("Para contrastar la misma consulta con Exa") {
        assert!(reply.contains("«Cambiar de proveedor»") && reply.contains("Exa"));
        assert!(reply.contains(&format!("Fuentes de {search} (consulta: "))
            || reply.contains(&format!("Búsqueda de {search} sin enlaces verificables.")));
        println!("route={route} primary={search} limited; offered=Exa");
        assert!(allow_retry, "primary evidence limited; retry requires separate authorization");
        assert!(say("muéstrame lo que encontraste") == reply, "primary result was lost");
        assert_eq!(calls().len(), rows.len(), "unapproved automatic switch");
        let before = rows.len();
        reply = say("Cambiar de proveedor");
        rows = calls();
        assert_eq!(rows.len(), before + 1, "expected exactly one user-requested retry");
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
    let hosts = extract_hosts(sources);
    println!("route={route} search={search} hosts={hosts:?}");
    assert!(!hosts.is_empty(), "no linked public HTTPS evidence");
    let answer = answer.to_lowercase();
    assert!(answer.len() > 30 && !answer.contains("no devolvió un resumen"));
    match case.as_str() {
        "hackmas" | "keywords" | "projects" => {
            assert!(compact(&answer).contains("hackmas") && answer.contains("fly"), "answer missed the event");
            assert!(answer.contains("2026") && (answer.contains("sprite")
                || answer.contains("agente") || answer.contains("agent ")), "no event details in the answer");
            if case == "projects" {
                assert!(answer.contains("proyect") && (answer.contains("particip")
                    || answer.contains("presentad") || answer.contains("enviad")), "unanswered participant question");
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

struct MatrixCase {
    id: &'static str,
    prompt: &'static str,
    anchors: &'static [&'static [&'static str]],
}

const MATRIX_CASES: [MatrixCase; 10] = [
    MatrixCase {
        id: "01_eclipse_2024",
        prompt: "Busca en internet en qué fecha exacta fue el eclipse solar total de abril de 2024 según NASA y cuánto duró su totalidad máxima",
        anchors: &[&["8 de abril", "april 8", "8 abril"], &["2024"], &["nasa"]],
    },
    MatrixCase {
        id: "02_hackmas_flyio",
        prompt: "¿Qué se sabe de la Hackmas de fly.io? Resume de qué se trata y qué tecnología destaca",
        anchors: &[&["hackmas", "hack-mas"], &["fly"], &["2026"]],
    },
    MatrixCase {
        id: "03_rust_release",
        prompt: "Busca en internet cuál es la versión estable más reciente de Rust y qué cambios principales incluyó",
        anchors: &[&["rust"], &["1."]],
    },
    MatrixCase {
        id: "04_nodejs_lts",
        prompt: "Investiga en internet cuál es la versión LTS activa de Node.js actualmente y su calendario de soporte",
        anchors: &[&["node"], &["lts"]],
    },
    MatrixCase {
        id: "05_jwst_orbit",
        prompt: "Busca en internet cuándo se lanzó el telescopio espacial James Webb y en qué punto orbital se encuentra según NASA",
        anchors: &[&["2021", "diciembre", "december"], &["l2", "lagrange"]],
    },
    MatrixCase {
        id: "06_http3_rfc",
        prompt: "Investiga en internet qué número de RFC estandariza el protocolo HTTP 3 y sobre qué protocolo de transporte funciona",
        anchors: &[&["9114"], &["quic"]],
    },
    MatrixCase {
        id: "07_tokyo_olympics",
        prompt: "Busca en internet en qué fechas se celebraron los Juegos Olímpicos de Tokio 2020 y qué país lideró el medallero",
        anchors: &[&["2021"], &["estados unidos", "united states", "ee.uu"]],
    },
    MatrixCase {
        id: "08_openai_responses_tool",
        prompt: "Investiga en internet cómo funciona la búsqueda web nativa de OpenAI Responses API y cómo se activa esa herramienta en una petición",
        anchors: &[&["responses"], &["web_search", "búsqueda web", "web search"]],
    },
    MatrixCase {
        id: "09_anthropic_web_search",
        prompt: "Busca en internet cómo funciona la herramienta nativa de búsqueda web de Anthropic Messages API y sus características principales",
        anchors: &[&["anthropic", "claude"], &["web_search", "búsqueda web", "web search"]],
    },
    MatrixCase {
        id: "10_chile_solar",
        prompt: "Investiga en internet la situación actual de la energía solar en Chile y su aporte a la generación eléctrica",
        anchors: &[&["chile"], &["solar"], &["%", "gw", "mw", "renovab", "eléctric", "electric"]],
    },
];

/// Runs 10 diverse real-world public searches per selected engine (`AETHER_LIVE_ENGINE=all`
/// or one of `codex`, `claude`, `agy`, `opencode`, `openai-api`, `anthropic-api`) and enforces
/// native search routing (never Exa fallback), substantive professional prose (never bare URLs),
/// factual anchors, verified citations, and follow-up retention.
#[test]
#[ignore = "real subscriptions/API keys and public internet; requires dedicated empty workspace and explicit consent"]
fn ten_queries_per_agent_matrix() {
    let consent = std::env::var("AETHER_LIVE_CONSENT").expect("missing AETHER_LIVE_CONSENT");
    assert_eq!(consent, "ten-public-web-searches-per-agent", "explicit 10-search matrix consent required");
    let root = require_isolated_scratch();
    let selected = std::env::var("AETHER_LIVE_ENGINE").unwrap_or_else(|_| "all".to_owned());
    let routes: Vec<&str> = if selected == "all" {
        ALL_ENGINES.to_vec()
    } else {
        vec![selected.as_str()]
    };

    let mut summary_rows: Vec<String> = Vec::new();
    let mut failures: Vec<String> = Vec::new();

    for route_name in routes {
        let built = build_route(route_name);
        let mut passed = 0usize;
        let mut total_ms = 0u128;
        let mut total_words = 0usize;
        let mut total_sources = 0usize;

        for (idx, case) in MATRIX_CASES.iter().enumerate() {
            let db_name = format!("matrix-{route_name}-{idx}.sqlite");
            let (chat, memory) = wire_chat(&root, &db_name, &built);
            let started = Instant::now();
            let mut reply = match chat.say(case.prompt) {
                Ok(turn) => turn.reply,
                Err(err) => {
                    let msg = format!("{route_name}/{}: chat error code={}", case.id, err.code);
                    println!("FAIL {msg}");
                    failures.push(msg);
                    continue;
                }
            };
            if reply.contains("¿Buscar en internet con ") {
                reply = match chat.say("Buscar en internet") {
                    Ok(turn) => turn.reply,
                    Err(err) => {
                        let msg = format!("{route_name}/{}: confirmation turn error code={}", case.id, err.code);
                        println!("FAIL {msg}");
                        failures.push(msg);
                        continue;
                    }
                };
            }
            let elapsed_ms = started.elapsed().as_millis();
            let audit: Vec<_> = memory.audit_list(100).into_iter().filter(|r| r.action_kind == "web_search").collect();
            let audit_summary: Vec<String> = audit.iter().map(|r| {
                format!("{}:{}", r.execution_status, r.target_session.as_deref().unwrap_or("-"))
            }).collect();
            let native_ok = audit.iter().any(|r| {
                r.execution_status == "auto_ok"
                    && r.target_session.as_deref().is_some_and(|s| s.starts_with(built.audit_prefix))
            });
            let fell_back_to_exa = audit.iter().any(|r| {
                r.target_session.as_deref().is_some_and(|s| s.starts_with("Exa"))
            });
            let footer_with_sources = format!("\n\nFuentes de {} (consulta: ", built.search_label);
            let footer_with_fetch = format!("\n\nFuentes de {} y HTTPS (consulta: ", built.search_label);
            let footer_fetch_first = format!("\n\nFuentes de HTTPS y {} (consulta: ", built.search_label);
            let footer_without_sources = format!("\n\nBúsqueda de {} sin enlaces verificables.", built.search_label);
            let (body, sources_count) = if let Some((body, sources)) = reply
                .rsplit_once(&footer_with_sources)
                .or_else(|| reply.rsplit_once(&footer_with_fetch))
                .or_else(|| reply.rsplit_once(&footer_fetch_first))
            {
                (body, extract_hosts(sources).len())
            } else if let Some((body, _)) = reply.rsplit_once(&footer_without_sources) {
                (body, 0)
            } else {
                let msg = format!(
                    "{route_name}/{}: missing native footer for {} ms={elapsed_ms} audit={audit_summary:?} decision={:?} reply_chars={}",
                    case.id, built.search_label, chat.web_decision(), reply.chars().count()
                );
                println!("FAIL {msg}");
                failures.push(msg);
                continue;
            };
            let words = body.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count();
            let non_ws = body.chars().filter(|c| !c.is_whitespace()).count();
            let lower = body.to_lowercase();
            let has_placeholder = [
                "no devolvió un resumen", "no devolvió resultados visibles",
                "no devolvió contenido consultable", "no recibí resultados", "no obtuve resultados",
            ].iter().any(|p| lower.contains(p));
            let has_raw_url = lower.contains("https://") || lower.contains("http://");
            let anchors_ok = case.anchors.iter().all(|group| {
                group.iter().any(|needle| lower.contains(needle) || compact(&lower).contains(&compact(needle)))
            });
            let followup_ok = chat.say("muéstrame lo que encontraste").is_ok_and(|t| t.reply == reply)
                && memory.audit_list(100).into_iter().filter(|r| r.action_kind == "web_search").count() == audit.len();

            if !native_ok || fell_back_to_exa || has_placeholder || has_raw_url || words < 25 || non_ws < 180 || !anchors_ok || !followup_ok {
                let msg = format!(
                    "{route_name}/{}: native_ok={native_ok} exa={fell_back_to_exa} words={words} non_ws={non_ws} sources={sources_count} placeholder={has_placeholder} raw_url={has_raw_url} anchors={anchors_ok} followup={followup_ok} ms={elapsed_ms} audit={audit_summary:?}",
                    case.id
                );
                println!("FAIL {msg}");
                failures.push(msg);
                continue;
            }
            passed += 1;
            total_ms += elapsed_ms;
            total_words += words;
            total_sources += sources_count;
            println!("PASS {route_name}/{} ms={elapsed_ms} words={words} sources={sources_count}", case.id);
        }

        let denom = passed.max(1);
        summary_rows.push(format!(
            "{route_name} | {passed}/10 | avg_ms={} | avg_words={} | avg_sources={:.1}",
            total_ms / denom as u128,
            total_words / denom,
            total_sources as f64 / denom as f64,
        ));
    }

    println!("=== 6x10 Native Web Search Matrix ===");
    for row in &summary_rows {
        println!("{row}");
    }
    assert!(failures.is_empty(), "matrix failures:\n{}", failures.join("\n"));
}
