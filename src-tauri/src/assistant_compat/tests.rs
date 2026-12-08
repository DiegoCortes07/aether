//! The generic compat provider on a synthetic keyed row (defined here, never in the registry) against a local mock server, and
//! on the real keyless `local` row.
use super::*;
use crate::assistant::registry::{compat_engine, CompatKey, Endpoint};
use serde_json::{json, Value};
use std::io::Read;
use std::sync::Mutex;
use std::time::Duration;
use tiny_http::{Header, Method, Response, Server};

static ROW: EngineInfo = compat_engine!("testcompat", "TestCloud", "https://api.testcloud.example/v1/chat/completions", "testcompat-api-key", "TESTCOMPAT_API_KEY", "AETHER_TESTCOMPAT_MODEL");

const KEY: &str = "synthetic-key-do-not-echo";
const MODEL: &str = "vendor/free-model:free";
const PROMPT: &str = "hola";
const SECRET: &str = "SERVER-SECRET-WORDS";
const NO_KEY: &str = "Sin API key de TestCloud. Usa /key testcompat o /setup.";
const NO_MODEL: &str = "Configura el modelo de TestCloud con /model <nombre> o AETHER_TESTCOMPAT_MODEL.";

fn limits() -> Limits { Limits { input_bytes: 256, output_bytes: 256, timeout: Duration::from_secs(5) } }
fn key(value: Option<&'static str>) -> Option<KeySource> { Some(Arc::new(move || value.map(str::to_owned))) }
fn event(value: Value) -> String { format!("data: {value}\r\n\r\n") }
fn answer(text: &str) -> String {
    event(json!({"choices":[{"index":0,"delta":{"role":"assistant","content":text},"finish_reason":null}]}))
        + &event(json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}))
        + &event(json!({"choices":[],"usage":{"prompt_tokens":3,"completion_tokens":2}}))
        + "data: [DONE]\r\n\r\n"
}

struct Mock {
    server: Arc<Server>,
    seen: Arc<Mutex<Vec<(Method, String, Vec<Header>, Value)>>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Mock {
    /// Answers each request with the next of `replies`: (status, extra header, body).
    fn new(replies: Vec<(u16, Option<Header>, String)>) -> Self {
        let server = Arc::new(Server::http("127.0.0.1:0").unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (http, log) = (server.clone(), seen.clone());
        let worker = std::thread::spawn(move || {
            let mut replies = replies.into_iter();
            for mut req in http.incoming_requests() {
                let mut body = String::new();
                req.as_reader().read_to_string(&mut body).unwrap();
                log.lock().unwrap().push((req.method().clone(), req.url().into(), req.headers().to_vec(), serde_json::from_str(&body).unwrap_or(Value::Null)));
                let (status, header, body) = replies.next().unwrap_or((500, None, String::new()));
                let mut response = Response::from_string(body).with_status_code(status);
                response.add_header(Header::from_bytes("Content-Type", "text/event-stream").unwrap());
                if let Some(header) = header { response.add_header(header); }
                let _ = req.respond(response);
            }
        });
        Self { server, seen, worker: Some(worker) }
    }
    fn sse(text: &str) -> Self { Self::new(vec![(200, None, answer(text))]) }
    fn status(status: u16) -> Self { Self::new(vec![(status, None, json!({"error":{"message":SECRET}}).to_string())]) }
    fn url(&self) -> String { format!("http://{}/v1/chat/completions", self.server.server_addr().to_ip().unwrap()) }
    fn provider(&self, key: Option<KeySource>, model: Option<&str>) -> CompatProvider { CompatProvider::for_row(&ROW, key, model).with_url(&self.url()) }
    fn calls(&self) -> usize { self.seen.lock().unwrap().len() }
    fn header(&self, name: &'static str) -> Vec<Option<String>> {
        self.seen.lock().unwrap().iter().map(|r| r.2.iter().find(|h| h.field.equiv(name)).map(|h| h.value.as_str().to_owned())).collect()
    }
}

impl Drop for Mock {
    fn drop(&mut self) {
        self.server.unblock();
        self.worker.take().unwrap().join().unwrap();
    }
}

fn run(p: &CompatProvider) -> Result<ProviderReply, AssistantError> { p.run(PROMPT, &AtomicBool::new(false), &limits()) }

// ---- the row ----

#[test]
fn the_macro_row_carries_what_a_keyed_compat_engine_needs() {
    assert_eq!((ROW.id, ROW.label, ROW.key_env, ROW.key_aliases), ("testcompat", "TestCloud", Some("TESTCOMPAT_API_KEY"), &["testcompat"][..]));
    let compat = ROW.compat.as_ref().unwrap();
    assert!(matches!(compat.endpoint, Endpoint::Fixed("https://api.testcloud.example/v1/chat/completions")));
    assert_eq!(compat.key, CompatKey::Store { account: "testcompat-api-key", missing: NO_KEY, audit: "testcompat_key" });
    assert_eq!((compat.model_env, compat.no_model), ("AETHER_TESTCOMPAT_MODEL", NO_MODEL));
    assert_eq!((compat.fail)("no_key").message, NO_KEY);
}

// ---- readiness is passive ----

#[test]
fn readiness_asks_for_the_key_then_the_model_and_never_touches_the_network() {
    let p = CompatProvider::for_row(&ROW, key(None), None);
    assert_eq!(p.readiness(), Err(NO_KEY.to_owned()), "no key, no model: the key first");
    assert_eq!(CompatProvider::for_row(&ROW, None, Some(MODEL)).readiness(), Err(NO_KEY.to_owned()), "no key source at all");
    assert_eq!(CompatProvider::for_row(&ROW, key(Some("  ")), Some(MODEL)).readiness(), Err(NO_KEY.to_owned()), "a blank key is no key");
    assert_eq!(CompatProvider::for_row(&ROW, key(Some("has space")), Some(MODEL)).readiness(), Err(NO_KEY.to_owned()), "a key that cannot be a header is no key");
    assert_eq!(CompatProvider::for_row(&ROW, key(Some(KEY)), None).readiness(), Err(NO_MODEL.to_owned()));
    assert_eq!(CompatProvider::for_row(&ROW, key(Some(KEY)), Some("bad name")).readiness(), Err(NO_MODEL.to_owned()), "valid_model decides");
    let ready = CompatProvider::for_row(&ROW, key(Some(KEY)), Some(MODEL));
    assert_eq!((ready.readiness(), ready.name(), ready.model()), (Ok(()), "testcompat", MODEL.to_owned()));
}

#[test]
fn the_model_is_free_text_and_there_are_no_efforts() {
    let p = CompatProvider::for_row(&ROW, key(Some(KEY)), None);
    assert_eq!(p.with_model(MODEL).unwrap().model(), MODEL);
    assert_eq!(p.with_model("Llama3.2:3b-Instruct").unwrap().model(), "Llama3.2:3b-Instruct", "the name is kept as typed");
    for bad in ["", "bad name", "ñandú"] { assert!(p.with_model(bad).is_none(), "{bad:?}"); }
    assert!(p.with_effort("high").is_none());
    assert_eq!(p.effort(), None);
}

// ---- the request ----

#[test]
fn the_key_goes_to_the_endpoint_as_a_bearer_and_the_body_is_the_plain_one() {
    let mock = Mock::sse("Hola.");
    let reply = run(&mock.provider(key(Some(KEY)), Some(MODEL))).unwrap();
    assert_eq!((reply.response.as_str(), reply.model.as_str()), ("Hola.", MODEL));
    assert_eq!(mock.header("Authorization"), [Some(format!("Bearer {KEY}"))]);
    let seen = mock.seen.lock().unwrap();
    let (method, path, _, body) = &seen[0];
    assert_eq!((method, path.as_str()), (&Method::Post, "/v1/chat/completions"));
    assert_eq!(*body, json!({"model": MODEL, "messages": [{"role":"user","content":PROMPT}], "stream": true, "stream_options": {"include_usage": true}}));
}

#[test]
fn a_row_with_a_fixed_endpoint_sends_only_there_and_a_redirect_is_not_followed() {
    // The real endpoint is the row's constant: https, and nothing the caller sets moves it.
    let p = CompatProvider::for_row(&ROW, key(Some(KEY)), Some(MODEL));
    assert_eq!(p.endpoint.as_deref(), Ok("https://api.testcloud.example/v1/chat/completions"));
    let p = CompatProvider::new(&ROW, key(Some(KEY)), Some("http://127.0.0.1:9/v1"), Some(MODEL));
    assert_eq!(p.endpoint.as_deref(), Ok("https://api.testcloud.example/v1/chat/completions"), "an address variable is not read by a fixed row");
    // A server that redirects elsewhere never gets the key to the other host: the request is not repeated.
    let elsewhere = Mock::sse("no");
    let location = Header::from_bytes("Location", elsewhere.url()).unwrap();
    let mock = Mock::new(vec![(307, Some(location), String::new())]);
    let error = run(&mock.provider(key(Some(KEY)), Some(MODEL))).unwrap_err();
    assert_eq!(error.code, "invalid");
    assert_eq!((mock.calls(), elsewhere.calls()), (1, 0));
}

#[test]
fn without_a_key_nothing_is_sent_and_the_fixed_sentence_says_so() {
    let mock = Mock::sse("no");
    for source in [None, key(None), key(Some(" "))] {
        let error = run(&mock.provider(source, Some(MODEL))).unwrap_err();
        assert_eq!((error.code, error.message.as_str()), ("no_key", NO_KEY));
    }
    assert_eq!(mock.calls(), 0);
}

#[test]
fn a_missing_model_is_a_config_error_and_nothing_is_sent() {
    let mock = Mock::sse("no");
    let error = run(&mock.provider(key(Some(KEY)), None)).unwrap_err();
    assert_eq!((error.code, error.message.as_str()), ("config", NO_MODEL));
    assert_eq!(mock.calls(), 0);
}

#[test]
fn every_failure_names_the_label_and_never_echoes_the_server() {
    for (status, code, text) in [
        (401, "unauthorized", "TestCloud rechazó la clave. Cámbiala con /key testcompat."),
        (403, "unauthorized", "TestCloud rechazó la clave. Cámbiala con /key testcompat."),
        (402, "no_balance", "La cuenta de esta clave de TestCloud no tiene saldo."),
        (429, "rate_limited", "TestCloud pidió esperar: hay demasiadas peticiones."),
        (404, "no_model", "TestCloud no reconoce el modelo elegido; cámbialo con /model."),
        (400, "rejected", "TestCloud rechazó la petición: el modelo o una de sus opciones no se admite."),
        (503, "server", "TestCloud no está disponible ahora."),
    ] {
        let mock = Mock::status(status);
        let error = run(&mock.provider(key(Some(KEY)), Some(MODEL))).unwrap_err();
        assert_eq!((error.code, error.message.as_str()), (code, text), "{status}");
        assert!(![SECRET, KEY, MODEL].iter().any(|s| error.message.contains(s)), "{status}");
    }
    for code in ["cancelled", "no_key", "unauthorized", "rate_limited", "no_balance", "server", "network", "timeout", "oversize", "tool_use", "truncated", "no_model", "rejected", "invalid"] {
        let message = (ROW.compat.as_ref().unwrap().fail)(code).message;
        assert!(code == "cancelled" || message.contains("TestCloud"), "{code}: {message}");
    }
}

#[test]
fn a_connection_that_cannot_be_made_is_the_fixed_network_sentence() {
    let free = Server::http("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1/chat/completions", free.server_addr().to_ip().unwrap());
    drop(free);
    let error = run(&CompatProvider::for_row(&ROW, key(Some(KEY)), Some(MODEL)).with_url(&url)).unwrap_err();
    assert_eq!((error.code, error.message.as_str()), ("network", "No se pudo conectar con TestCloud."));
}

// ---- the native runner ----

#[test]
fn the_native_runner_of_a_keyed_row_carries_the_wire_the_key_and_the_endpoint() {
    let mock = Mock::sse("x");
    let runner = mock.provider(key(Some(KEY)), Some(MODEL)).native_runner().unwrap();
    assert_eq!(runner.parts(), (Wire::Compat("testcompat"), mock.url(), MODEL.to_owned(), None));
    assert_eq!(Wire::Compat("testcompat").engine(), "testcompat");
    assert!(mock.provider(key(Some(KEY)), None).native_runner().is_none(), "no model, no runner");
}

// ---- the real keyless row ----

#[test]
fn the_local_row_is_keyless_loopback_and_unchanged_by_a_key_source() {
    let row = crate::assistant::registry::get("local").unwrap();
    let source: Option<KeySource> = key(Some(KEY));
    let mock = Mock::sse("Hola.");
    let base = mock.url().trim_end_matches("/chat/completions").to_owned();
    let p = CompatProvider::new(row, source, Some(&base), Some("qwen3:4b"));
    assert_eq!(p.readiness(), Ok(()));
    assert_eq!(run(&p).unwrap().response, "Hola.");
    assert_eq!(mock.header("Authorization"), [None], "a keyless row never sends a credential, even when handed a key source");
    let refused = CompatProvider::new(row, None, Some("https://example.com/v1"), Some("qwen3:4b"));
    assert_eq!(refused.readiness(), Err(crate::assistant_local::BAD_URL.to_owned()));
}
