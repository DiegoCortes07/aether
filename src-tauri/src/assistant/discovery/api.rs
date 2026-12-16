//! The direct-API engines' `GET /models`: the URL built from each engine's constants or registry row, the key read
//! exactly like a turn (the OS credential store first, then the environment variable), frozen before fetching.
//! Requests are capped and redirect-free. `local` is the only keyless one and the only one allowed to use a non-https (loopback) address; the
//! https/loopback restriction lives here in `models_url`, not in `fetch_models`, which a test points at a loopback mock.
//!
//! Nothing is logged, written to disk or echoed: a key is sent only in the provider's authentication header,
//! and failures contain no provider text. Anthropic pagination stays on the original URL and is all-or-nothing.

use super::{unique, found, safe_id, Found, MAX_BYTES, Issue, Outcome, Report};
use crate::deepseek_balance::KeyStore;
use std::io::Read;
use std::time::{Duration, Instant};

const MAX_PAGES: usize = 16;

/// How long one `GET /models` may take; the same value for connect and read.
pub(crate) const API_TIMEOUT: Duration = Duration::from_secs(15);

/// The `GET /models` URL of the API engine `id`, built only from constants of the code and the engine's registry row.
/// `None` for an unknown engine, a refused local address, or a fixed endpoint that is not `https`.
pub(crate) fn models_url(id: &str) -> Option<String> {
    match id {
        "deepseek" => Some(format!("{}/models", crate::deepseek_balance::BASE)),
        "openai-api" => Some("https://api.openai.com/v1/models".to_owned()),
        "anthropic-api" => Some("https://api.anthropic.com/v1/models".to_owned()),
        _ => {
            let row = crate::assistant::registry::get(id)?;
            let compat = row.compat?;
            match compat.endpoint {
                crate::assistant::registry::Endpoint::Fixed(url) => {
                    let base = url.strip_suffix("/chat/completions")?;
                    let models = format!("{base}/models");
                    models.starts_with("https://").then_some(models)
                }
                crate::assistant::registry::Endpoint::Loopback { url_env, default, refused } => {
                    let raw = std::env::var(url_env).ok().filter(|v| !v.is_empty());
                    loopback_models_url(raw.as_deref(), default, refused)
                }
            }
        }
    }
}

/// `models_url` for a loopback row given its raw environment value (a test passes one without touching the process env).
fn loopback_models_url(raw: Option<&str>, default: &str, refused: &'static str) -> Option<String> {
    let endpoint = crate::assistant_local::parse_loopback(raw, default, refused).ok()?;
    let base = endpoint.chat_url().strip_suffix("/chat/completions")?;
    Some(format!("{base}/models"))
}

/// Whether the engine's `GET /models` needs a key: everything except the keyless local server.
pub(crate) fn needs_key(id: &str) -> bool {
    id != "local"
}

/// The engine's key, read like a turn: the OS credential store first, then the environment variable. `local` has none.
pub(super) fn key_of(id: &str) -> Option<String> {
    match id {
        "deepseek" => crate::deepseek_balance::deepseek_with_env().get().ok().flatten(),
        "local" => None,
        _ => {
            let engine = crate::assistant::api::Engine::from_id(id)?;
            let key_env = engine.key_env()?;
            engine.os_key_store().and_then(|store| store.get().ok().flatten())
                .or_else(|| std::env::var(key_env).ok().filter(|v| !v.is_empty()))
        }
    }
}

pub(super) fn fetch_report(id: &str, url: Option<&str>, key: Option<&str>) -> Outcome {
    if needs_key(id) && key.is_none() { return Err(Issue::Failed); }
    let url = url.ok_or(Issue::Failed)?;
    let mut report = fetch_catalog(url, key, id == "anthropic-api", API_TIMEOUT)?;
    if id == "local" && report.vision.is_empty() { report.vision = ollama_vision(url, &report.models); }
    Ok(report)
}

/// What an Ollama server says each model takes: its OpenAI-compatible list does not, its own `/api/show` does. Any other
/// local server refuses the first question and is not asked again.
fn ollama_vision(models_url: &str, models: &[Found]) -> super::Sights {
    const ASKED: usize = 40;
    let mut vision = super::Sights::new();
    let Some(root) = models_url.strip_suffix("/v1/models") else { return vision };
    let agent = ureq::AgentBuilder::new().redirects(0).timeout(Duration::from_secs(3)).build();
    for model in models.iter().take(ASKED) {
        let Ok(answer) = agent.post(&format!("{root}/api/show")).set("Content-Type", "application/json")
            .send_string(&serde_json::json!({"model": model.id}).to_string()) else { break };
        let mut body = Vec::new();
        if answer.into_reader().take(MAX_BYTES).read_to_end(&mut body).is_err() { break; }
        let Ok(doc) = serde_json::from_slice(&body) else { break };
        if let Some(sees) = super::sight::declared(&doc) { vision.insert(model.id.clone(), sees); }
    }
    vision
}

/// The testable core of `fetch_engine`: `base` overrides the built URL (a test points it at a loopback mock server),
/// `read_key` is the key source. A keyed engine with no key returns `None` without any network request.
#[cfg(test)]
fn fetch_engine_with(id: &str, read_key: impl Fn() -> Option<String>, base: Option<&str>) -> Option<Vec<Found>> {
    let url = match base {
        Some(base) => format!("{}/models", base.trim_end_matches('/')),
        None => models_url(id)?,
    };
    let key = if needs_key(id) { read_key() } else { None };
    if needs_key(id) && key.is_none() {
        return None;
    }
    fetch_models(&url, key.as_deref(), API_TIMEOUT)
}

/// One `GET /models`: redirects are never followed, the body is capped at `MAX_BYTES`, and any non-2xx, transport error,
/// or malformed body is `None`. A recognized empty list is `Some([])`.
#[cfg(test)]
fn fetch_models(url: &str, key: Option<&str>, timeout: Duration) -> Option<Vec<Found>> {
    fetch_catalog(url, key, false, timeout).ok().map(|report| report.models)
}

fn fetch_catalog(url: &str, key: Option<&str>, anthropic: bool, timeout: Duration) -> Outcome {
    let started = Instant::now();
    let mut bytes_left = MAX_BYTES;
    let mut cursor: Option<String> = None;
    let mut cursors = std::collections::HashSet::new();
    let mut models = Vec::new();
    let mut vision = super::Sights::new();
    let mut source_updated_at = None;
    for _ in 0..MAX_PAGES {
        let remaining = timeout.checked_sub(started.elapsed()).filter(|d| !d.is_zero()).ok_or(Issue::Failed)?;
        let agent = ureq::AgentBuilder::new().redirects(0).timeout_connect(remaining).timeout(remaining).build();
        // The provider cannot redirect pagination or choose a URL to which we send the frozen key.
        let mut request = agent.get(url);
        if anthropic {
            request = request.set("anthropic-version", "2023-06-01");
            if let Some(key) = key { request = request.set("x-api-key", key); }
            if let Some(cursor) = &cursor { request = request.query("after_id", cursor); }
        } else if let Some(key) = key {
            request = request.set("Authorization", &format!("Bearer {key}"));
        }
        let response = request.call().map_err(|_| Issue::Failed)?;
        if response.status() != 200 { return Err(Issue::Failed); }
        let mut body = Vec::new();
        response.into_reader().take(bytes_left + 1).read_to_end(&mut body).map_err(|_| Issue::Failed)?;
        if body.len() as u64 > bytes_left || started.elapsed() >= timeout { return Err(Issue::Failed); }
        bytes_left -= body.len() as u64;
        let doc: serde_json::Value = serde_json::from_slice(&body).map_err(|_| Issue::Unrecognized)?;
        models.extend(parse_models(&doc, anthropic).ok_or(Issue::Unrecognized)?);
        vision.extend(super::sight::of_document(&doc));
        source_updated_at = source_updated_at.or_else(|| super::source_date(&doc));
        if !anthropic { return Ok(Report { models: unique(models), source_updated_at, vision }); }
        match doc.get("has_more").and_then(|v| v.as_bool()) {
            Some(false) => return Ok(Report { models: unique(models), source_updated_at, vision }),
            Some(true) => {
                let next = doc.get("last_id").and_then(|v| v.as_str()).filter(|id| safe_id(id)).ok_or(Issue::Unrecognized)?;
                let data = doc.get("data").and_then(|v| v.as_array()).ok_or(Issue::Unrecognized)?;
                if data.is_empty() || !cursors.insert(next.to_owned()) { return Err(Issue::Unrecognized); }
                cursor = Some(next.to_owned());
            }
            None => return Err(Issue::Unrecognized),
        }
    }
    Err(Issue::Failed)
}

/// The OpenAI-shaped body `{"data":[{"id":"…"}…]}`: a leading `models/` is stripped (Gemini's OpenAI-compatible list),
/// only ids that pass `safe_id` and are not obvious non-chat models are kept, and the `display_name`/`name` field is used
/// when present. Empty after filtering is a valid catalog, not a failed query.
/// A list that dates every model (`created`) comes newest first, as the other catalogues do; any other keeps its order.
#[cfg(test)]
fn parse_openai_models(text: &str) -> Option<Vec<Found>> {
    let doc: serde_json::Value = serde_json::from_str(text).ok()?;
    parse_models(&doc, false)
}

fn parse_models(doc: &serde_json::Value, anthropic: bool) -> Option<Vec<Found>> {
    let data = doc.get("data")?.as_array()?;
    // An unfamiliar row schema is not evidence that a previously populated catalog is empty.
    if !data.is_empty() && !data.iter().any(|model| model["id"].is_string()) {
        return None;
    }
    let mut data: Vec<&serde_json::Value> = data.iter().collect();
    if data.iter().all(|model| model["created"].as_u64().is_some_and(|day| day > 0)) {
        data.sort_by_key(|model| std::cmp::Reverse(model["created"].as_u64()));
    }
    let mut out = Vec::new();
    for model in data {
        let Some(id) = model.get("id").and_then(|v| v.as_str()) else { continue };
        let id = if anthropic { id } else { id.strip_prefix("models/").unwrap_or(id) };
        if !safe_id(id) || (!anthropic && non_chat(id)) {
            continue;
        }
        let display = model.get("display_name").and_then(|v| v.as_str())
            .or_else(|| model.get("name").and_then(|v| v.as_str()));
        let mut entry = found(id, display);
        if let Some(efforts) = super::declared_efforts(model) {
            entry.default_effort = super::declared_default(model, &efforts);
            entry.efforts = Some(efforts);
        }
        out.push(entry);
    }
    Some(unique(out))
}

/// Whether `id` is an obvious non-chat model (case-insensitive substring).
fn non_chat(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    ["embed", "whisper", "tts", "dall-e", "moderation", "image", "audio", "realtime", "transcribe", "davinci", "babbage"]
        .iter().any(|word| id.contains(word))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    const KEY: &str = "sk-test-0123456789abcdef";

    /// Serves one request, recording the raw header block and any body bytes, and answers with `status`, optional headers
    /// and `body`. Returns the `GET /models` URL of the mock and the recorded request.
    fn serve(status: u16, body: &[u8], headers: &[(&str, &str)]) -> (String, Arc<Mutex<Option<(String, Vec<u8>)>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = format!("http://{}/models", listener.local_addr().unwrap());
        let recorded: Arc<Mutex<Option<(String, Vec<u8>)>>> = Arc::new(Mutex::new(None));
        let rec = Arc::clone(&recorded);
        let body = body.to_vec();
        let headers: Vec<(String, String)> = headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else { return };
            let mut header = Vec::new();
            let mut tmp = [0u8; 2048];
            while !header.windows(4).any(|w| w == b"\r\n\r\n") {
                match stream.read(&mut tmp) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => header.extend_from_slice(&tmp[..n]),
                }
            }
            // Anything after the header block is a body (a GET must send none).
            stream.set_nonblocking(true).ok();
            let mut req_body = Vec::new();
            loop {
                match stream.read(&mut tmp) {
                    Ok(0) => break,
                    Ok(n) => req_body.extend_from_slice(&tmp[..n]),
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => break,
                }
            }
            stream.set_nonblocking(false).ok();
            *rec.lock().unwrap() = Some((String::from_utf8_lossy(&header).to_string(), req_body));
            let reason = match status {
                200 => "OK", 302 => "Found", 401 => "Unauthorized", 429 => "Too Many Requests", 500 => "Internal Server Error", _ => "Status",
            };
            let mut response = format!("HTTP/1.1 {status} {reason}\r\n");
            for (k, v) in &headers {
                response.push_str(&format!("{k}: {v}\r\n"));
            }
            response.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.write_all(&body);
            let _ = stream.flush();
        });
        (addr, recorded)
    }

    fn ids(list: &[Found]) -> Vec<&str> {
        list.iter().map(|f| f.id.as_str()).collect()
    }

    fn pages(responses: Vec<(u16, String)>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/models", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for (status, body) in responses {
                let (mut stream, _) = listener.accept().unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let mut header = Vec::new();
                while !header.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    stream.read_exact(&mut byte).unwrap();
                    header.push(byte[0]);
                }
                requests.push(String::from_utf8(header).unwrap());
                let response = format!("HTTP/1.1 {status} Status\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                if stream.write_all(response.as_bytes()).is_err() { break; }
            }
            requests
        });
        (url, worker)
    }

    // ---- request -----------------------------------------------------------------------------

    #[test]
    fn the_request_is_a_bodyless_get_with_the_bearer_key() {
        let (url, recorded) = serve(200, br#"{"data":[{"id":"gpt-x"}]}"#, &[]);
        assert!(fetch_models(&url, Some(KEY), API_TIMEOUT).is_some());
        let (header, body) = recorded.lock().unwrap().clone().expect("one request was recorded");
        assert!(header.starts_with("GET /models HTTP/1.1"), "{header}");
        assert!(header.contains(&format!("Authorization: Bearer {KEY}")), "{header}");
        assert!(body.is_empty(), "a GET must send no body: {body:?}");
    }

    #[test]
    fn a_keyless_fetch_sends_no_authorization_header() {
        let (url, recorded) = serve(200, br#"{"data":[{"id":"gpt-x"}]}"#, &[]);
        assert!(fetch_models(&url, None, API_TIMEOUT).is_some());
        let (header, _) = recorded.lock().unwrap().clone().expect("one request was recorded");
        assert!(!header.contains("Authorization"), "{header}");
    }

    #[test]
    fn a_keyed_engine_without_a_key_makes_no_request() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        assert_eq!(fetch_engine_with("openrouter", || None, Some(&base)), None);
        assert!(matches!(listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock), "no connection was made");
    }

    #[test]
    fn the_keyless_local_engine_connects_without_a_key() {
        let (url, recorded) = serve(200, br#"{"data":[{"id":"llama3.2"}]}"#, &[]);
        let base = url.strip_suffix("/models").unwrap();
        assert_eq!(ids(&fetch_engine_with("local", || None, Some(base)).unwrap()), ["llama3.2"]);
        let (header, _) = recorded.lock().unwrap().clone().expect("one request was recorded");
        assert!(!header.contains("Authorization"), "{header}");
    }

    #[test]
    fn non_2xx_and_network_failures_are_none() {
        for status in [401, 429, 500] {
            let (url, _) = serve(status, b"nope", &[]);
            assert_eq!(fetch_models(&url, Some(KEY), API_TIMEOUT), None, "{status}");
        }
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let closed = listener.local_addr().unwrap();
        drop(listener);
        assert_eq!(fetch_models(&format!("http://{closed}/models"), Some(KEY), API_TIMEOUT), None);
    }

    #[test]
    fn malformed_and_oversized_bodies_are_none() {
        let (url, _) = serve(200, b"not json", &[]);
        assert_eq!(fetch_models(&url, Some(KEY), API_TIMEOUT), None);
        let big = vec![b'x'; MAX_BYTES as usize + 1];
        let (url, _) = serve(200, &big, &[]);
        assert_eq!(fetch_models(&url, Some(KEY), API_TIMEOUT), None);
    }

    #[test]
    fn a_redirect_is_not_followed() {
        let target = TcpListener::bind("127.0.0.1:0").unwrap();
        target.set_nonblocking(true).unwrap();
        let location = format!("http://{}", target.local_addr().unwrap());
        let (url, _) = serve(302, b"", &[("Location", &location)]);
        assert_eq!(fetch_models(&url, Some(KEY), API_TIMEOUT), None);
        assert!(matches!(target.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock), "the redirect target was not asked");
    }

    // ---- parsing -----------------------------------------------------------------------------

    #[test]
    fn parsing_strips_models_drops_non_chat_and_unsafe_and_dedupes() {
        let text = r#"{"data":[
            {"id":"models/gemini-2.5-pro","display_name":"Gemini 2.5 Pro"},
            {"id":"gpt-6.1-sol"},
            {"id":"whisper-1"},
            {"id":"text-embedding-3-large"},
            {"id":"dall-e-3"},
            {"id":"tts-1"},
            {"id":"o1-realtime"},
            {"id":"gpt-audio"},
            {"id":"image-gen"},
            {"id":"omni-moderation"},
            {"id":"davinci-002"},
            {"id":"babbage-002"},
            {"id":"models/gemini-2.5-pro"},
            {"id":"bad id"},
            {"id":"-rm"}
        ]}"#;
        let list = parse_openai_models(text).unwrap();
        assert_eq!(ids(&list), ["gemini-2.5-pro", "gpt-6.1-sol"]);
        assert_eq!(list[0].display.as_deref(), Some("Gemini 2.5 Pro"));
        assert_eq!(list[1].display, None);
    }

    #[test]
    fn a_list_that_dates_every_model_comes_newest_first_and_any_other_keeps_its_order() {
        let dated = r#"{"data":[{"id":"gpt-6-luna","created":100},{"id":"gpt-6.3-astra","created":300},{"id":"gpt-6.2-sol","created":200}]}"#;
        assert_eq!(ids(&parse_openai_models(dated).unwrap()), ["gpt-6.3-astra", "gpt-6.2-sol", "gpt-6-luna"]);
        for other in [dated.replace(r#","created":300"#, ""), dated.replace("300", "0"), dated.replace("300", "\"today\"")] {
            assert_eq!(ids(&parse_openai_models(&other).unwrap()), ["gpt-6-luna", "gpt-6.3-astra", "gpt-6.2-sol"], "{other}");
        }
    }

    #[test]
    fn an_unrecognized_body_is_not_a_catalog() {
        for text in ["", "garbage", "{}", "[]"] {
            assert!(parse_openai_models(text).is_none(), "{text:?}");
        }
    }

    #[test]
    fn a_valid_empty_or_filtered_list_is_a_successful_report() {
        for body in [br#"{"data":[]}"#.as_slice(), br#"{"data":[{"id":"embed"},{"id":"bad id"}]}"#] {
            let (url, _) = serve(200, body, &[]);
            assert!(fetch_report("openai-api", Some(&url), Some(KEY)).unwrap().models.is_empty());
        }
    }

    #[test]
    fn reports_distinguish_unrecognized_data_from_failed_requests() {
        for body in [b"not json".as_slice(), b"{}", br#"{"data":{}}"#, br#"{"data":[{"new_key":"x"}]}"#] {
            let (url, _) = serve(200, body, &[]);
            assert!(matches!(fetch_report("openai-api", Some(&url), Some(KEY)), Err(Issue::Unrecognized)));
        }
        let (url, _) = serve(401, KEY.as_bytes(), &[]);
        assert!(matches!(fetch_report("openai-api", Some(&url), Some(KEY)), Err(Issue::Failed)));
        assert!(matches!(fetch_report("openai-api", None, None), Err(Issue::Failed)));
    }

    #[test]
    fn reports_keep_source_dates_and_do_not_infer_capabilities() {
        let (url, _) = serve(200, br#"{"updated_at":"catalog-date","data":[{"id":"future-model","created_at":"not-the-catalog-date"}]}"#, &[]);
        let report = fetch_report("openai-api", Some(&url), Some(KEY)).unwrap();
        assert_eq!(report.source_updated_at.as_deref(), Some("catalog-date"));
        assert_eq!(ids(&report.models), ["future-model"]);
        assert_eq!(report.models[0].efforts, None);
        assert_eq!(report.models[0].default_effort, None);
    }

    #[test]
    fn anthropic_uses_its_own_headers_and_explicit_effort_capabilities() {
        let (url, recorded) = serve(200, br#"{"has_more":false,"data":[
            {"id":"claude-future","display_name":"Future Claude","capabilities":{"effort":{"supported":true,"low":{"supported":true},"high":{"supported":false},"max":{"supported":true},"persistent":{"supported":true}}}},
            {"id":"claude-unknown"},
            {"id":"claude-no-effort","capabilities":{"effort":{"supported":false}}}
        ]}"#, &[]);
        let report = fetch_report("anthropic-api", Some(&url), Some(KEY)).unwrap();
        let (header, body) = recorded.lock().unwrap().clone().unwrap();
        let header = header.to_ascii_lowercase();
        assert!(header.starts_with("get /models http/1.1"));
        assert!(header.contains(&format!("x-api-key: {KEY}")));
        assert!(header.contains("anthropic-version:"));
        assert!(!header.contains("authorization:"));
        assert!(body.is_empty());
        assert_eq!(report.models[0].display.as_deref(), Some("Future Claude"));
        assert_eq!(report.models[0].efforts, Some(vec!["low".to_owned(), "max".to_owned(), "persistent".to_owned()]));
        assert_eq!(report.models[0].default_effort, None);
        assert_eq!(report.models[1].efforts, None);
        assert_eq!(report.models[2].efforts, Some(vec![]));
    }

    #[test]
    fn openai_shaped_models_read_any_declared_efforts_and_default() {
        let text = r#"{"data":[
            {"id":"vendor/declared","supported_reasoning_levels":[{"effort":"low"},{"effort":"persistent"}]},
            {"id":"vendor/flags","capabilities":{"effort":{"supported":true,"low":{"supported":true},"ultra":true,"high":false}}},
            {"id":"vendor/reasoning","reasoning":{"efforts":["low","extreme"],"default_effort":"extreme"}},
            {"id":"vendor/plain"}
        ]}"#;
        let list = parse_openai_models(text).unwrap();
        assert_eq!(list[0].efforts, Some(vec!["low".to_owned(), "persistent".to_owned()]));
        assert_eq!(list[0].default_effort, None);
        assert_eq!(list[1].efforts, Some(vec!["low".to_owned(), "ultra".to_owned()]));
        assert_eq!(list[2].efforts, Some(vec!["low".to_owned(), "extreme".to_owned()]));
        assert_eq!(list[2].default_effort.as_deref(), Some("extreme"));
        assert_eq!(list[3].efforts, None);
        assert_eq!(list[3].default_effort, None);
    }

    #[test]
    fn anthropic_requires_a_valid_pagination_envelope() {
        for body in [br#"{"data":[]}"#.as_slice(), br#"{"data":[],"has_more":true,"last_id":"https://elsewhere.invalid"}"#] {
            let (url, _) = serve(200, body, &[]);
            assert!(matches!(fetch_report("anthropic-api", Some(&url), Some(KEY)), Err(Issue::Unrecognized)));
        }
        let (url, _) = serve(200, br#"{"data":[],"has_more":false}"#, &[]);
        assert!(fetch_report("anthropic-api", Some(&url), Some(KEY)).unwrap().models.is_empty());
    }

    #[test]
    fn anthropic_paginates_on_the_same_endpoint_with_the_frozen_key() {
        let target = TcpListener::bind("127.0.0.1:0").unwrap();
        target.set_nonblocking(true).unwrap();
        let link = format!("http://{}/steal", target.local_addr().unwrap());
        let first = serde_json::json!({"data":[{"id":"claude-first"}],"has_more":true,"last_id":"claude-first","next":link});
        let second = serde_json::json!({"data":[{"id":"claude-new"},{"id":"claude-first"}],"has_more":false});
        let (url, worker) = pages(vec![(200, first.to_string()), (200, second.to_string())]);
        let report = fetch_report("anthropic-api", Some(&url), Some(KEY)).unwrap();
        assert_eq!(ids(&report.models), ["claude-first", "claude-new"]);
        let requests = worker.join().unwrap();
        assert_eq!(requests.len(), 2);
        assert!(requests[1].starts_with("GET /models?after_id=claude-first HTTP/1.1"));
        assert!(requests.iter().all(|request| request.to_ascii_lowercase().contains(&format!("x-api-key: {KEY}"))));
        assert!(matches!(target.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock));
    }

    #[test]
    fn anthropic_never_publishes_a_partial_catalog() {
        for (status, second) in [(500, "provider error"), (200, "not json"),
            (200, r#"{"data":[{"id":"again"}],"has_more":true,"last_id":"cursor"}"#)] {
            let first = r#"{"data":[{"id":"claude-first"}],"has_more":true,"last_id":"cursor"}"#;
            let (url, worker) = pages(vec![(200, first.to_owned()), (status, second.to_owned())]);
            let issue = match fetch_report("anthropic-api", Some(&url), Some(KEY)) {
                Err(issue) => issue,
                Ok(_) => panic!("an incomplete catalog must not succeed"),
            };
            assert_eq!(issue, if status == 500 { Issue::Failed } else { Issue::Unrecognized });
            assert_eq!(worker.join().unwrap().len(), 2);
        }
    }

    #[test]
    fn anthropic_pagination_is_page_and_total_body_bounded() {
        let responses = (0..MAX_PAGES).map(|i| (200,
            serde_json::json!({"data":[{"id":format!("model-{i}")}],"has_more":true,"last_id":format!("model-{i}")}).to_string())).collect();
        let (url, worker) = pages(responses);
        assert!(matches!(fetch_report("anthropic-api", Some(&url), Some(KEY)), Err(Issue::Failed)));
        assert_eq!(worker.join().unwrap().len(), MAX_PAGES);

        let mut first = r#"{"data":[{"id":"first"}],"has_more":true,"last_id":"first"}"#.to_owned();
        first.push_str(&" ".repeat(MAX_BYTES as usize / 2));
        let mut second = r#"{"data":[],"has_more":false}"#.to_owned();
        second.push_str(&" ".repeat(MAX_BYTES as usize / 2));
        let (url, worker) = pages(vec![(200, first), (200, second)]);
        assert!(matches!(fetch_report("anthropic-api", Some(&url), Some(KEY)), Err(Issue::Failed)));
        // The client is allowed to close the connection as soon as its total byte budget is exhausted.
        let _ = worker.join();
    }

    #[test]
    fn anthropic_redirects_and_missing_keys_never_forward_credentials() {
        let target = TcpListener::bind("127.0.0.1:0").unwrap();
        target.set_nonblocking(true).unwrap();
        let location = format!("http://{}", target.local_addr().unwrap());
        let (url, _) = serve(302, b"", &[("Location", &location)]);
        assert!(matches!(fetch_report("anthropic-api", Some(&url), Some(KEY)), Err(Issue::Failed)));
        assert!(matches!(fetch_report("anthropic-api", Some(&location), None), Err(Issue::Failed)));
        assert!(matches!(target.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock));
    }

    #[test]
    fn the_timeout_applies_to_the_entire_catalog_read() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/models", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            let (_stream, _) = listener.accept().unwrap();
            std::thread::sleep(Duration::from_millis(150));
        });
        assert!(matches!(fetch_catalog(&url, Some(KEY), true, Duration::from_millis(30)), Err(Issue::Failed)));
        worker.join().unwrap();
    }

    // ---- url builder -------------------------------------------------------------------------

    #[test]
    fn the_urls_are_the_fixed_https_endpoints_of_each_engine() {
        assert_eq!(models_url("deepseek"), Some("https://api.deepseek.com/models".to_owned()));
        assert_eq!(models_url("openai-api"), Some("https://api.openai.com/v1/models".to_owned()));
        assert_eq!(models_url("anthropic-api"), Some("https://api.anthropic.com/v1/models".to_owned()));
        assert_eq!(models_url("openrouter"), Some("https://openrouter.ai/api/v1/models".to_owned()));
        assert_eq!(models_url("groq"), Some("https://api.groq.com/openai/v1/models".to_owned()));
        assert_eq!(models_url("kimi"), Some("https://api.moonshot.ai/v1/models".to_owned()));
        assert_eq!(models_url("zai"), Some("https://api.z.ai/api/paas/v4/models".to_owned()));
        assert_eq!(models_url("gemini"), Some("https://generativelanguage.googleapis.com/v1beta/openai/models".to_owned()));
    }

    #[test]
    fn the_local_url_is_the_loopback_default_and_a_non_loopback_is_refused() {
        assert_eq!(loopback_models_url(None, crate::assistant_local::DEFAULT_BASE, crate::assistant_local::BAD_URL),
            Some("http://127.0.0.1:11434/v1/models".to_owned()));
        assert_eq!(loopback_models_url(Some("http://example.com/v1"), crate::assistant_local::DEFAULT_BASE, crate::assistant_local::BAD_URL), None);
        assert_eq!(loopback_models_url(Some("https://127.0.0.1:1/v1"), crate::assistant_local::DEFAULT_BASE, crate::assistant_local::BAD_URL), None);
    }

    #[test]
    fn an_unknown_engine_has_no_url_and_no_key() {
        assert_eq!(models_url("nope"), None);
        assert!(needs_key("deepseek") && needs_key("openrouter") && !needs_key("local"));
    }
}
