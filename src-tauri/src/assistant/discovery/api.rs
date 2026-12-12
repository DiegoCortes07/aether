//! The direct-API engines' `GET /models`: the URL built from each engine's constants or registry row, the key read
//! exactly like a turn (the OS credential store first, then the environment variable), and one capped, redirect-free
//! request. `local` is the only keyless one and the only one allowed to use a non-https (loopback) address; the
//! https/loopback restriction lives here in `models_url`, not in `fetch_models`, which a test points at a loopback mock.
//!
//! Nothing is logged, written to disk or echoed: the key is a local variable, sent only as `Authorization: Bearer`,
//! and a failed read is a `None` with no provider text in it.

use super::{unique, found, safe_id, Found, MAX_BYTES, Issue, Outcome, Report};
use crate::deepseek_balance::KeyStore;
use std::io::Read;
use std::time::Duration;

/// How long one `GET /models` may take; the same value for connect and read.
pub(crate) const API_TIMEOUT: Duration = Duration::from_secs(15);

/// The `GET /models` URL of the API engine `id`, built only from constants of the code and the engine's registry row.
/// `None` for an unknown engine, a refused local address, or a fixed endpoint that is not `https`.
pub(crate) fn models_url(id: &str) -> Option<String> {
    match id {
        "deepseek" => Some(format!("{}/models", crate::deepseek_balance::BASE)),
        "openai-api" => Some("https://api.openai.com/v1/models".to_owned()),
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
    let models = fetch_models(url.ok_or(Issue::Failed)?, key, API_TIMEOUT).ok_or(Issue::Failed)?;
    Ok(Report { models, source_updated_at: None })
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
/// malformed body or empty list is `None`. `key` is sent only as `Authorization: Bearer <key>` and never otherwise.
pub(crate) fn fetch_models(url: &str, key: Option<&str>, timeout: Duration) -> Option<Vec<Found>> {
    let agent = ureq::AgentBuilder::new().redirects(0).timeout_connect(timeout).timeout(timeout).build();
    let mut request = agent.get(url);
    if let Some(key) = key {
        request = request.set("Authorization", &format!("Bearer {key}"));
    }
    let response = request.call().ok()?;
    if response.status() != 200 {
        return None;
    }
    let mut body = Vec::new();
    if response.into_reader().take(MAX_BYTES + 1).read_to_end(&mut body).is_err() {
        return None;
    }
    if body.len() as u64 > MAX_BYTES {
        return None;
    }
    parse_openai_models(&String::from_utf8(body).ok()?)
}

/// The OpenAI-shaped body `{"data":[{"id":"…"}…]}`: a leading `models/` is stripped (Gemini's OpenAI-compatible list),
/// only ids that pass `safe_id` and are not obvious non-chat models are kept, and the `display_name`/`name` field is used
/// when present. Empty after all of that is `None`.
pub(crate) fn parse_openai_models(text: &str) -> Option<Vec<Found>> {
    let doc: serde_json::Value = serde_json::from_str(text).ok()?;
    let data = doc.get("data")?.as_array()?;
    let mut out = Vec::new();
    for model in data {
        let Some(id) = model.get("id").and_then(|v| v.as_str()) else { continue };
        let id = id.strip_prefix("models/").unwrap_or(id);
        if !safe_id(id) || non_chat(id) {
            continue;
        }
        let display = model.get("display_name").and_then(|v| v.as_str())
            .or_else(|| model.get("name").and_then(|v| v.as_str()));
        out.push(found(id, display));
    }
    (!out.is_empty()).then(|| unique(out))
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
    fn an_empty_or_non_openai_body_is_no_catalog() {
        for text in ["", "garbage", "{}", "[]", r#"{"data":[]}"#, r#"{"data":[{"id":"embed"}]}"#] {
            assert!(parse_openai_models(text).is_none(), "{text:?}");
        }
    }

    // ---- url builder -------------------------------------------------------------------------

    #[test]
    fn the_urls_are_the_fixed_https_endpoints_of_each_engine() {
        assert_eq!(models_url("deepseek"), Some("https://api.deepseek.com/models".to_owned()));
        assert_eq!(models_url("openai-api"), Some("https://api.openai.com/v1/models".to_owned()));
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
        assert_eq!(models_url("anthropic-api"), None, "anthropic-api shares Claude's catalog, not an API source");
        assert!(needs_key("deepseek") && needs_key("openrouter") && !needs_key("local"));
    }
}
