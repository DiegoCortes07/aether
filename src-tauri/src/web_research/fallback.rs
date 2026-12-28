//! A search-only fallback for selected chat engines without an independent web capability.
use super::{active, citation_url, native_evidence, source_text, validate_query, NativeAnswer, NativeSearch};
use serde_json::{json, Value};
use std::{io::Read, path::PathBuf, sync::atomic::AtomicBool, time::{Duration, Instant}};

const TAVILY_URL: &str = "https://api.tavily.com/search";
// The advanced tool supplies structured result records. Never parse citations out of free-form text.
const EXA_TOOL: &str = "web_search_advanced_exa";
const EXA_URL: &str = "https://mcp.exa.ai/mcp?tools=web_search_advanced_exa";
const RPC_ID: &str = "aether-web-search";
const FAILURE: &str = "La búsqueda web alternativa no se pudo completar.";
pub(crate) const TRANSIENT: &str = "aether-web-search:transient";
const MAX_BYTES: usize = 1024 * 1024;
const ATTEMPTS: usize = 3;
const PROVIDER_BUDGET: Duration = Duration::from_secs(20);
const EXA_FORMAT: &str = "exa:unsupported-response";
const EXA_REJECTED: &str = "exa:tool-failed";
const EXA_LIMIT: &str = "exa:limit";
const EXA_EMPTY: &str = "exa:no-sources";

/// Project only fixed local reasons, never an upstream message or quota payload.
pub(crate) fn exa_hint(error: &str) -> Option<&'static str> {
    match error {
        EXA_FORMAT => Some("Exa devolvió una respuesta que no se pudo verificar."),
        EXA_REJECTED => Some("Exa no pudo procesar esta consulta. Intenta reformularla."),
        EXA_LIMIT => Some("Se alcanzó el límite de consultas de Exa. Espera antes de volver a intentarlo."),
        EXA_EMPTY => Some("Exa no devolvió enlaces verificables. Prueba con otros términos."),
        _ => None,
    }
}

#[derive(Clone)]
enum Route { TavilyFile(PathBuf), TavilyEnv, Exa }

/// Read configuration presence only; credential material is read only when a search is actually run.
fn route(choice: super::settings::Provider, file: Option<PathBuf>, env_present: bool) -> Route {
    match choice {
        super::settings::Provider::Exa => Route::Exa,
        super::settings::Provider::Tavily => file.map(Route::TavilyFile).or_else(|| env_present.then_some(Route::TavilyEnv)).unwrap_or_else(|| Route::TavilyFile(PathBuf::new())),
        super::settings::Provider::Auto => file.map(Route::TavilyFile)
            .or_else(|| env_present.then_some(Route::TavilyEnv)).unwrap_or(Route::Exa),
    }
}

pub(crate) fn capability() -> NativeSearch {
    configured(super::settings::Provider::Auto)
}

pub(crate) fn configured(choice: super::settings::Provider) -> NativeSearch {
    let settings = super::settings::load();
    let local_only = settings.mode == super::settings::Mode::Local;
    let legacy_file = std::env::var_os("TAVILY_API_KEY_FILE").map(PathBuf::from);
    let file = settings.key_file.or(legacy_file);
    let route = route(choice, file, std::env::var_os("TAVILY_API_KEY").is_some_and(|v| !v.is_empty()));
    let (label, destination) = match &route {
        Route::Exa => ("Exa", "Exa MCP web_search_advanced_exa"),
        _ => ("Tavily", "Tavily Search"),
    };
    NativeSearch::new(label, destination, move |query, stop| {
        if local_only { return Err("búsqueda desactivada por modo local".into()); }
        search(&route, query, stop)
    })
}

pub(crate) fn tavily_available() -> bool {
    super::settings::load().key_file.is_some() || std::env::var_os("TAVILY_API_KEY_FILE").is_some()
        || std::env::var_os("TAVILY_API_KEY").is_some_and(|v| !v.is_empty())
}

/// Only this private sentinel is eligible for automatic provider switching.
pub(crate) fn transient(error: &str) -> bool { error == TRANSIENT }

/// Preserve first-party search whenever the selected provider has it.
pub(crate) fn select(native: Option<NativeSearch>, fallback: impl FnOnce() -> NativeSearch) -> NativeSearch {
    native.unwrap_or_else(fallback)
}

fn key(route: &Route) -> Result<String, String> {
    let raw = match route {
        Route::TavilyFile(path) => {
            // Never interpret a relative path against a project or read a device/pipe as a key.
            if !path.is_absolute() || path.to_string_lossy().starts_with(r"\\")
                || std::fs::symlink_metadata(path).map_or(true, |m| m.file_type().is_symlink() || !m.is_file()) {
                return Err(FAILURE.into());
            }
            let file = std::fs::File::open(path).map_err(|_| FAILURE)?;
            let metadata = file.metadata().map_err(|_| FAILURE)?;
            if !metadata.is_file() { return Err(FAILURE.into()); }
            #[cfg(unix)]
            if std::os::unix::fs::PermissionsExt::mode(&metadata.permissions()) & 0o077 != 0 {
                return Err(FAILURE.into());
            }
            let mut raw = String::new();
            file.take(515).read_to_string(&mut raw).map_err(|_| FAILURE)?;
            raw
        }
        Route::TavilyEnv => std::env::var("TAVILY_API_KEY").map_err(|_| FAILURE)?,
        Route::Exa => return Err(FAILURE.into()),
    };
    valid_key(&raw)
}

fn valid_key(raw: &str) -> Result<String, String> {
    let secret = raw.strip_suffix("\r\n").or_else(|| raw.strip_suffix('\n')).unwrap_or(raw);
    if !secret.starts_with("tvly-") || secret.len() <= 5 || secret.len() > 512
        || !secret.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(FAILURE.into());
    }
    Ok(secret.to_owned())
}

fn search(route: &Route, query: &str, stop: &AtomicBool) -> Result<NativeAnswer, String> {
    validate_query(query)?;
    // Unit tests inject the transport. Never touch a developer's credential or network in a test.
    if cfg!(test) || !active(stop) { return Err("cancelled".into()); }
    match route {
        Route::TavilyFile(_) | Route::TavilyEnv => {
            let secret = key(route)?;
            if query.contains(&secret) { return Err(FAILURE.into()); }
            search_with(query, Some(&secret), stop, post)
        }
        Route::Exa => search_with(query, None, stop, post),
    }
}

fn search_with(query: &str, key: Option<&str>, stop: &AtomicBool,
    mut send: impl FnMut(&str, Option<&str>, &AtomicBool) -> Result<(u16, Vec<u8>), String>) -> Result<NativeAnswer, String> {
    if !active(stop) { return Err("cancelled".into()); }
    let deadline = Instant::now() + PROVIDER_BUDGET;
    for attempt in 0..ATTEMPTS {
        if !active(stop) || super::settings::load().mode == super::settings::Mode::Local {
            return Err("cancelled".into());
        }
        if Instant::now() >= deadline { return Err(TRANSIENT.into()); }
        let response = send(query, key, stop).and_then(|(status, bytes)| {
            if !active(stop) { return Err("cancelled".into()); }
            if is_transient_status(status) { return Err(TRANSIENT.into()); }
            if status != 200 || bytes.len() > MAX_BYTES { return Err(FAILURE.into()); }
            let (summary, sources) = match key {
                Some(secret) => tavily(&serde_json::from_slice(&bytes).map_err(|_| FAILURE)?, secret)?,
                None => exa(&response_value(&bytes).ok_or(EXA_FORMAT)?)?,
            };
            let answer = native_evidence(&summary, sources, key).map_err(|_| FAILURE)?;
            if answer.sources.is_empty() {
                return Err((if key.is_some() { FAILURE } else { EXA_EMPTY }).into());
            }
            Ok(answer)
        });
        if !response.as_ref().is_err_and(|err| transient(err)) { return response; }
        if attempt + 1 < ATTEMPTS {
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    Err(TRANSIENT.into())
}

pub(crate) fn is_transient_status(status: u16) -> bool { status == 408 || status == 429 || (500..=599).contains(&status) }

fn payload(query: &str, tavily: bool) -> (&'static str, Value, &'static str) {
    if tavily {
        (TAVILY_URL, json!({"query":query,"search_depth":"basic","max_results":6,"include_answer":true,"include_raw_content":false}), "application/json")
    } else {
        // Exa's dynamic highlights reject a per-result highlight cap. Bound bytes and snippets here instead.
        (EXA_URL, json!({
            "jsonrpc":"2.0", "id":RPC_ID, "method":"tools/call",
            "params":{"name":EXA_TOOL, "arguments":{
                "query":query, "numResults":6, "textMaxCharacters":1800, "enableHighlights":true
            }}
        }), "application/json, text/event-stream")
    }
}

fn post(query: &str, key: Option<&str>, stop: &AtomicBool) -> Result<(u16, Vec<u8>), String> {
    let agent = ureq::AgentBuilder::new().redirects(0).try_proxy_from_env(false)
        .timeout_connect(Duration::from_secs(3)).timeout(Duration::from_secs(6)).build();
    let (url, body, accept) = payload(query, key.is_some());
    let mut request = agent.post(url).set("Content-Type", "application/json").set("Accept", accept);
    if let Some(key) = key { request = request.set("Authorization", &format!("Bearer {key}")); }
    if !active(stop) { return Err("cancelled".into()); }
    // Fixed-host request; redirects, proxies and page fetching stay disabled.
    let response = match request.send_string(&body.to_string()) {
        Ok(response) => response,
        Err(ureq::Error::Status(status, _)) if is_transient_status(status) => return Err(TRANSIENT.into()),
        Err(ureq::Error::Transport(_)) => return Err(TRANSIENT.into()),
        Err(_) => return Err(FAILURE.into()),
    };
    let status = response.status();
    let mut bytes = Vec::new();
    response.into_reader().take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes).map_err(|_| TRANSIENT)?;
    if !active(stop) || bytes.len() > MAX_BYTES { return Err("cancelled".into()); }
    Ok((status, bytes))
}

fn response_value(bytes: &[u8]) -> Option<Value> {
    if let Ok(value) = serde_json::from_slice(bytes) { return Some(value); }
    let text = std::str::from_utf8(bytes).ok()?;
    let mut frames = text.lines().filter_map(|line| line.strip_prefix("data:"));
    let response = serde_json::from_str(frames.next()?.trim()).ok()?;
    frames.next().is_none().then_some(response)
}

fn rows(value: &Value, secret: &str) -> Vec<(String, String, String)> {
    value.as_array().into_iter().flatten().filter_map(|row| {
        let url = row.get("url")?.as_str()?;
        if !citation_url(url, secret) { return None; }
        let title = row.get("title").and_then(Value::as_str).unwrap_or_default();
        let text = row["highlights"].as_array().into_iter().flatten().filter_map(Value::as_str)
            .find(|s| !s.trim().is_empty())
            .or_else(|| row["content"].as_str()).or_else(|| row["text"].as_str()).unwrap_or_default();
        if title.contains(secret) || text.contains(secret) { return None; }
        Some((source_text(title, super::MAX_TITLE_CHARS), url.to_owned(), source_text(text, 900)))
    }).take(super::MAX_RESULTS).collect()
}

fn summary_from_rows(rows: &[(String, String, String)]) -> String {
    rows.iter().filter(|(_, _, text)| !text.trim().is_empty()).take(5)
        .map(|(title, _, text)| if title.is_empty() { text.clone() } else { format!("{title}: {text}") })
        .collect::<Vec<_>>().join("\n")
}

fn tavily(value: &Value, key: &str) -> Result<(String, Vec<(String, String)>), String> {
    if value.get("error").is_some() { return Err(FAILURE.into()); }
    let found = rows(value.get("results").ok_or(FAILURE)?, key);
    let sources = found.iter().map(|(title, url, _)| (title.clone(), url.clone())).collect();
    // The service's overview is not a substitute for independent passages from the sources.
    let passages = summary_from_rows(&found);
    let summary = match value.get("answer").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
        Some(overview) => format!("{overview}\n{passages}"),
        None => passages,
    };
    if summary.contains(key) { return Err(FAILURE.into()); }
    Ok((summary, sources))
}

fn exa_rejection(message: &str) -> String {
    // Only an error envelope is inspected, never the search snippets.
    let text = message.to_ascii_lowercase();
    if text.contains("rate limit") || text.contains("rate_limit") {
        EXA_LIMIT.into()
    } else {
        EXA_REJECTED.into()
    }
}

fn exa(value: &Value) -> Result<(String, Vec<(String, String)>), String> {
    if value["jsonrpc"] != "2.0" || value["id"] != RPC_ID { return Err(EXA_FORMAT.into()); }
    // A tool service can report a failed request inside HTTP 200. Only a
    // matching internal RPC error is eligible for the transport retry budget.
    if let Some(error) = value.get("error") {
        if value.get("result").is_some() { return Err(EXA_FORMAT.into()); }
        let message = error["message"].as_str().ok_or(EXA_FORMAT)?;
        if error["code"] == -32603 { return Err(TRANSIENT.into()); }
        return Err(exa_rejection(message));
    }
    let result = value.get("result").ok_or(EXA_FORMAT)?;
    match result.get("isError") {
        None | Some(Value::Bool(false)) => {}
        Some(Value::Bool(true)) => return Err(exa_rejection(result["content"][0]["text"].as_str().unwrap_or_default())),
        _ => return Err(EXA_FORMAT.into()),
    }
    let decoded: Value;
    let nested = if let Some(records) = result.get("structuredContent") {
        records
    } else {
        let content = result["content"].as_array().ok_or(EXA_FORMAT)?;
        if content.len() != 1 || content[0]["type"] != "text" { return Err(EXA_FORMAT.into()); }
        decoded = serde_json::from_str(content[0]["text"].as_str().ok_or(EXA_FORMAT)?).map_err(|_| EXA_FORMAT)?;
        &decoded
    };
    let found = rows(nested.get("results").ok_or(EXA_FORMAT)?, "\0");
    let sources = found.iter().map(|(title, url, _)| (title.clone(), url.clone())).collect();
    Ok((summary_from_rows(&found), sources))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn route_respects_explicit_choice_and_auto_prefers_configured_tavily() {
        assert!(matches!(route(super::super::settings::Provider::Auto, Some("keyfile".into()), true), Route::TavilyFile(_)));
        assert!(matches!(route(super::super::settings::Provider::Auto, None, false), Route::Exa));
        assert!(matches!(route(super::super::settings::Provider::Auto, None, true), Route::TavilyEnv));
        assert!(matches!(route(super::super::settings::Provider::Exa, Some("keyfile".into()), true), Route::Exa));
        assert!(matches!(route(super::super::settings::Provider::Tavily, None, false), Route::TavilyFile(_)));
    }

    #[test]
    fn native_capability_is_preserved_instead_of_selecting_the_independent_service() {
        let native = NativeSearch::new("first-party", "Selected Provider WebSearch", |_, _| Err("offline".into()));
        let chosen = select(Some(native), || panic!("must not read fallback configuration"));
        assert_eq!(chosen.label, "first-party");
        assert_eq!(chosen.destination, "Selected Provider WebSearch");
    }

    #[test]
    fn malformed_configured_tavily_key_fails_closed_without_exa_transfer() {
        assert!(valid_key("\n").is_err());
        assert!(valid_key("not-a-tavily-credential").is_err());
        assert!(valid_key("tvly-secret\nextra").is_err());
        assert_eq!(valid_key("tvly-test-only\r\n").unwrap(), "tvly-test-only");
        assert!(valid_key(&"x".repeat(513)).is_err());
        assert!(matches!(route(super::super::settings::Provider::Tavily, None, true), Route::TavilyEnv));
    }

    #[test]
    fn exa_does_not_accept_another_rpc_response_or_error_content_as_evidence() {
        let mut rpc = json!({"jsonrpc":"2.0","id":"aether-web-search","result":{"structuredContent":{
            "results":[{"url":"https://example.org/report","highlights":["A sourced fact."],"text":"Other text"}]
        }}});
        assert!(exa(&rpc).unwrap().0.contains("A sourced fact."));
        rpc["result"]["isError"] = json!(true);
        rpc["result"]["content"] = json!([{"type":"text","text":"rate limit: private diagnostic"}]);
        let error = exa(&rpc).unwrap_err();
        assert_eq!(error, EXA_LIMIT);
        assert!(exa_hint(&error).unwrap().contains("límite"));
        assert!(exa_hint("untrusted rate limit text").is_none());
        rpc["result"]["isError"] = json!(false);
        rpc["id"] = json!("another-request");
        assert!(exa(&rpc).is_err());
        let duplicate = format!("data: {rpc}\n\ndata: {rpc}\n\n");
        assert!(response_value(duplicate.as_bytes()).is_none());
    }

    #[test]
    fn exa_recovers_from_a_reported_backend_failure_without_replaying_bad_requests() {
        let attempts = std::cell::Cell::new(0);
        let search = |code| {
            attempts.set(0);
            search_with("tema", None, &AtomicBool::new(false), |_, _, _| {
                attempts.set(attempts.get() + 1);
                let rpc = if attempts.get() == 1 {
                    json!({"jsonrpc":"2.0","id":RPC_ID,"error":{"code":code,"message":"private diagnostic"}})
                } else {
                    json!({"jsonrpc":"2.0","id":RPC_ID,"result":{"structuredContent":{"results":[
                        {"url":"https://example.org/report","title":"Report","text":"Relevant evidence."}
                    ]}}})
                };
                Ok((200, rpc.to_string().into_bytes()))
            })
        };
        // JSON-RPC can report an internal server failure inside HTTP 200.
        let answer = search(-32603).unwrap();
        assert_eq!(attempts.get(), 2);
        assert_eq!(answer.sources[0].url, "https://example.org/report");
        assert!(!answer.summary.contains("private diagnostic"));
        assert!(!search(-32602).unwrap_err().contains("private diagnostic"));
        assert_eq!(attempts.get(), 1);
    }

    #[test]
    fn stopped_search_never_sends_and_invalid_sources_are_not_an_answer() {
        assert!(search_with("tema", None, &AtomicBool::new(true), |_, _, _| panic!("sent")).is_err());
        let payload = json!({"answer":"Unsafe reply","results":[{"url":"http://localhost/","content":"hidden"}]});
        assert!(search_with("tema", Some("tvly-test"), &AtomicBool::new(false), |_, _, _| {
            Ok((200, payload.to_string().into_bytes()))
        }).is_err());
    }

    #[test]
    fn tavily_results_are_returned_as_sourced_answer_and_transport_is_injectable() {
        let payload = json!({"answer":"Dato verificado.","results":[{"title":"Fuente","url":"https://example.org/report","content":"Detalle relevante."}]});
        let answer = search_with("tema público", Some("synthetic-key"), &AtomicBool::new(false), |query, key, _| {
            assert_eq!(query, "tema público"); assert_eq!(key, Some("synthetic-key"));
            Ok((200, payload.to_string().into_bytes()))
        }).unwrap();
        assert!(answer.summary.contains("Dato verificado.") && answer.summary.contains("Detalle relevante."));
        assert_eq!(answer.sources.len(), 1);
        assert_eq!(answer.sources[0].url, "https://example.org/report");
    }

    #[test]
    fn search_payloads_send_only_the_public_topic_and_service_options() {
        let (url, body, accept) = payload("eclipses", false);
        assert_eq!(url, "https://mcp.exa.ai/mcp?tools=web_search_advanced_exa");
        assert!(accept.contains("text/event-stream"));
        assert_eq!(body, json!({
            "jsonrpc":"2.0", "id":"aether-web-search", "method":"tools/call",
            "params":{"name":"web_search_advanced_exa", "arguments":{
                "query":"eclipses", "numResults":6, "textMaxCharacters":1800, "enableHighlights":true
            }}
        }));
        let (url, body, accept) = payload("eclipses", true);
        assert_eq!((url, accept), ("https://api.tavily.com/search", "application/json"));
        assert_eq!(body, json!({
            "query":"eclipses","search_depth":"basic","max_results":6,"include_answer":true,"include_raw_content":false
        }));
    }

    #[test]
    fn transient_retry_is_bounded_and_does_not_hide_permanent_errors() {
        let attempts = std::cell::Cell::new(0);
        let result = search_with("tema", None, &AtomicBool::new(false), |_, _, _| {
            attempts.set(attempts.get() + 1);
            Err(TRANSIENT.into())
        });
        assert!(result.is_err());
        assert_eq!(attempts.get(), ATTEMPTS);
        assert!(transient(TRANSIENT));
        assert!(!transient("timeout: secret internal diagnostics"));
        assert!(is_transient_status(429) && is_transient_status(503));
        assert!(!is_transient_status(401) && !is_transient_status(404));
    }

    #[test]
    fn query_validation_accepts_natural_fly_io_questions_and_rejects_addresses_or_credentials() {
        assert!(super::super::validate_query("¿Qué se sabe de la Hackmas de fly.io?").is_ok());
        assert!(super::super::validate_query("proyectos de participantes en Hackmas de fly.io").is_ok());
        assert!(super::super::validate_query("investiga api key: tvly-secret").is_err());
        assert!(super::super::validate_query("consulta (2001:db8::1), por favor").is_err());
        assert!(super::super::validate_query("consulta 8.8.8.8,").is_err());
        assert!(super::super::validate_query(r"lee C:\Users\diego\notes.txt").is_err());
        assert!(super::super::validate_query("consulta user:password@example.com").is_err());
    }

    #[test]
    fn exa_mcp_sse_result_is_parsed_without_page_fetching() {
        let text = json!({"results":[{"title":"Fuente","url":"https://example.org/report","text":"Resumen útil."}]}).to_string();
        let wire = format!("event: message\ndata: {}\n\n", json!({"jsonrpc":"2.0","id":"aether-web-search","result":{"content":[{"type":"text","text":text}]}}));
        let value = response_value(wire.as_bytes()).unwrap();
        let (summary, sources) = exa(&value).unwrap();
        assert!(summary.contains("Resumen útil."));
        assert_eq!(sources, [("Fuente".to_owned(), "https://example.org/report".to_owned())]);
    }
}
