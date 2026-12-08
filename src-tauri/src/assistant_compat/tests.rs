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

// ---- the real OpenRouter row (odd/tasks/compat-provider.md D8) ----

const OR_NO_KEY: &str = "Sin API key de OpenRouter. Usa /key openrouter o /setup.";
const OR_MODEL: &str = "openai/gpt-oss-20b:free";

fn openrouter() -> &'static EngineInfo { crate::assistant::registry::get("openrouter").expect("the openrouter row") }

fn or_provider(mock: &Mock, source: Option<KeySource>, model: Option<&str>) -> CompatProvider { CompatProvider::for_row(openrouter(), source, model).with_url(&mock.url()) }

#[test]
fn the_openrouter_row_is_a_keyed_fixed_https_row_with_its_own_account_and_variables() {
    let row = openrouter();
    assert_eq!((row.id, row.label, row.key_env, row.key_aliases), ("openrouter", "OpenRouter", Some("OPENROUTER_API_KEY"), &["openrouter"][..]));
    let compat = row.compat.as_ref().unwrap();
    assert!(matches!(compat.endpoint, Endpoint::Fixed("https://openrouter.ai/api/v1/chat/completions")));
    assert_eq!(compat.key, CompatKey::Store { account: "openrouter-api-key", missing: OR_NO_KEY, audit: "openrouter_key" });
    assert_eq!((compat.model_env, row.native, row.api), ("AETHER_OPENROUTER_MODEL", true, Some(crate::assistant::api::Engine::Compat("openrouter"))));
    let p = CompatProvider::for_row(row, key(Some(KEY)), Some(OR_MODEL));
    assert_eq!(p.endpoint.as_deref(), Ok("https://openrouter.ai/api/v1/chat/completions"));
}

#[test]
fn openrouter_sends_the_bearer_and_the_plain_body_with_no_attribution_headers() {
    let mock = Mock::sse("Hola.");
    let reply = run(&or_provider(&mock, key(Some(KEY)), Some(OR_MODEL))).unwrap();
    assert_eq!((reply.response.as_str(), reply.model.as_str()), ("Hola.", OR_MODEL));
    assert_eq!(mock.header("Authorization"), [Some(format!("Bearer {KEY}"))]);
    assert_eq!((mock.header("HTTP-Referer"), mock.header("X-OpenRouter-Title")), (vec![None], vec![None]));
    let seen = mock.seen.lock().unwrap();
    let body = &seen[0].3;
    assert_eq!(*body, json!({"model": OR_MODEL, "messages": [{"role":"user","content":PROMPT}], "stream": true, "stream_options": {"include_usage": true}}));
    let mut keys: Vec<&str> = body.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["messages", "model", "stream", "stream_options"], "no max_completion_tokens, no reasoning fields");
}

#[test]
fn openrouter_without_a_key_sends_nothing_and_says_how_to_set_one() {
    let mock = Mock::sse("no");
    for source in [None, key(None), key(Some(" "))] {
        let error = run(&or_provider(&mock, source, Some(OR_MODEL))).unwrap_err();
        assert_eq!((error.code, error.message.as_str()), ("no_key", OR_NO_KEY));
    }
    assert_eq!(mock.calls(), 0);
}

#[test]
fn openrouter_402_is_the_no_credit_text_and_401_the_rejected_key_text_without_the_server_words() {
    for (status, code, text) in [
        (402, "no_balance", "La cuenta de esta clave de OpenRouter no tiene saldo."),
        (401, "unauthorized", "OpenRouter rechazó la clave. Cámbiala con /key openrouter."),
    ] {
        let mock = Mock::status(status);
        let error = run(&or_provider(&mock, key(Some(KEY)), Some(OR_MODEL))).unwrap_err();
        assert_eq!((error.code, error.message.as_str()), (code, text), "{status}");
        assert!(![SECRET, KEY, OR_MODEL].iter().any(|s| error.message.contains(s)), "{status}");
    }
}

#[test]
fn openrouter_streamed_usage_with_an_extra_cost_field_is_read_and_the_cost_ignored() {
    let body = event(json!({"choices":[{"index":0,"delta":{"role":"assistant","content":"Hola."},"finish_reason":null}]}))
        + &event(json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}))
        + &event(json!({"choices":[],"usage":{"prompt_tokens":3,"completion_tokens":2,"total_tokens":5,"cost":0.00042,"is_byok":false,"cost_details":{"upstream_inference_cost":0.0004}}}))
        + "data: [DONE]\r\n\r\n";
    let mock = Mock::new(vec![(200, None, body)]);
    let reply = run(&or_provider(&mock, key(Some(KEY)), Some(OR_MODEL))).unwrap();
    assert_eq!(reply.response, "Hola.");
    let usage = reply.usage.expect("usage");
    assert_eq!((usage.input, usage.output), (Some(3), Some(2)));
    assert!(crate::assistant::pricing::cost_micro_usd("openrouter", OR_MODEL, &usage).is_none(), "not priced: the reported cost is not used");
}

/// A live call to the real OpenRouter API; it costs money, so it only runs when asked for (`--ignored`) with a key and a model set.
#[test]
#[ignore = "calls the real OpenRouter API with OPENROUTER_API_KEY and AETHER_OPENROUTER_MODEL"]
fn openrouter_answers_a_synthetic_prompt() {
    let (Some(api_key), Some(model)) = (std::env::var("OPENROUTER_API_KEY").ok().filter(|v| !v.trim().is_empty()), std::env::var("AETHER_OPENROUTER_MODEL").ok().filter(|v| !v.trim().is_empty())) else {
        eprintln!("skipped: set OPENROUTER_API_KEY and AETHER_OPENROUTER_MODEL (for example a :free model) to run this live test");
        return;
    };
    let source: KeySource = Arc::new(move || Some(api_key.clone()));
    let p = CompatProvider::for_row(openrouter(), Some(source), Some(&model));
    let limits = Limits { input_bytes: 256, output_bytes: 4096, timeout: Duration::from_secs(60) };
    let reply = p.run("Responde solo con la palabra: hola", &AtomicBool::new(false), &limits).expect("OpenRouter answered");
    assert!(!reply.response.trim().is_empty());
}

// ---- quirks: a row's own differences from the plain request ----

use crate::assistant::registry::{register_for_test, MaxTokensField, Quirks};

static CAP_ROW: EngineInfo = compat_engine!("testcap", "CapCloud", "https://api.capcloud.example/v1/chat/completions", "testcap-api-key", "TESTCAP_API_KEY", "AETHER_TESTCAP_MODEL"; quirks = Quirks { max_tokens_field: MaxTokensField::MaxTokens(1234), ..Quirks::DEFAULT });
static CAP_COMPLETION_ROW: EngineInfo = compat_engine!("testcapc", "CapCloud", "https://api.capcloud.example/v1/chat/completions", "testcapc-api-key", "TESTCAPC_API_KEY", "AETHER_TESTCAPC_MODEL"; quirks = Quirks { max_tokens_field: MaxTokensField::MaxCompletionTokens(777), ..Quirks::DEFAULT });
static NO_USAGE_ROW: EngineInfo = compat_engine!("testnousage", "NoUsageCloud", "https://api.nousage.example/v1/chat/completions", "testnousage-api-key", "TESTNOUSAGE_API_KEY", "AETHER_TESTNOUSAGE_MODEL"; quirks = Quirks { usage_in_streaming: false, ..Quirks::DEFAULT });

fn keys_of(body: &Value) -> Vec<&str> { body.as_object().unwrap().keys().map(String::as_str).collect() }

fn sent(row: &'static EngineInfo, reply: String) -> (Result<ProviderReply, AssistantError>, Value) {
    register_for_test(row);
    let mock = Mock::new(vec![(200, None, reply)]);
    let result = run(&CompatProvider::for_row(row, key(Some(KEY)), Some(MODEL)).with_url(&mock.url()));
    let body = mock.seen.lock().unwrap()[0].3.clone();
    (result, body)
}

#[test]
fn the_default_row_sends_exactly_the_plain_key_set() {
    let mock = Mock::sse("Hola.");
    run(&mock.provider(key(Some(KEY)), Some(MODEL))).unwrap();
    let body = mock.seen.lock().unwrap()[0].3.clone();
    let mut keys = keys_of(&body);
    keys.sort_unstable();
    assert_eq!(keys, ["messages", "model", "stream", "stream_options"]);
    assert_eq!(ROW.compat.unwrap().quirks, Quirks::DEFAULT);
}

#[test]
fn a_max_tokens_row_sends_max_tokens_with_its_value_and_no_other_cap() {
    let (result, body) = sent(&CAP_ROW, answer("Hola."));
    assert_eq!(result.unwrap().response, "Hola.");
    assert_eq!(body["max_tokens"], json!(1234));
    assert!(body.get("max_completion_tokens").is_none());
    assert_eq!(body["stream_options"], json!({"include_usage": true}));
}

#[test]
fn a_max_completion_tokens_row_sends_max_completion_tokens_with_its_value_and_no_other_cap() {
    let (result, body) = sent(&CAP_COMPLETION_ROW, answer("Hola."));
    assert_eq!(result.unwrap().response, "Hola.");
    assert_eq!(body["max_completion_tokens"], json!(777));
    assert!(body.get("max_tokens").is_none());
}

#[test]
fn a_row_without_usage_in_streaming_omits_stream_options_and_a_reply_without_usage_has_none() {
    let no_usage = event(json!({"choices":[{"index":0,"delta":{"role":"assistant","content":"Hola."},"finish_reason":null}]}))
        + &event(json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]})) + "data: [DONE]\r\n\r\n";
    let (result, body) = sent(&NO_USAGE_ROW, no_usage);
    let reply = result.unwrap();
    let mut keys = keys_of(&body);
    keys.sort_unstable();
    assert_eq!(keys, ["messages", "model", "stream"]);
    assert_eq!(reply.response, "Hola.");
    let usage = reply.usage.expect("usage record");
    assert_eq!((usage.input, usage.output), (None, None), "unreported usage is unknown, never 0");
}

// ---- Groq, Kimi, Z.ai and Gemini rows (odd/tasks/compat-quirks.md T2, D2, D4) ----

/// (id, label, endpoint, account, key variable, model variable): each written out by hand from the provider's documentation, never read back from the row.
const NEW_ROWS: [(&str, &str, &str, &str, &str, &str); 4] = [
    ("groq", "Groq", "https://api.groq.com/openai/v1/chat/completions", "groq-api-key", "GROQ_API_KEY", "AETHER_GROQ_MODEL"),
    ("kimi", "Kimi", "https://api.moonshot.ai/v1/chat/completions", "kimi-api-key", "MOONSHOT_API_KEY", "AETHER_KIMI_MODEL"),
    ("zai", "Z.ai", "https://api.z.ai/api/paas/v4/chat/completions", "zai-api-key", "ZAI_API_KEY", "AETHER_ZAI_MODEL"),
    ("gemini", "Gemini", "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions", "gemini-api-key", "GEMINI_API_KEY", "AETHER_GEMINI_MODEL"),
];

fn new_row(id: &str) -> &'static EngineInfo { crate::assistant::registry::get(id).unwrap_or_else(|| panic!("the {id} row")) }

#[test]
fn the_new_rows_are_keyed_fixed_https_rows_with_default_quirks_after_openrouter() {
    let ids = crate::assistant::registry::IDS;
    let at = ids.iter().position(|id| *id == "openrouter").unwrap();
    assert_eq!(&ids[at + 1..], ["groq", "kimi", "zai", "gemini"]);
    for (id, label, endpoint, account, env, model_env) in NEW_ROWS {
        let row = new_row(id);
        assert_eq!((row.id, row.label, row.key_env, row.native, row.api), (id, label, Some(env), true, Some(crate::assistant::api::Engine::Compat(id))), "{id}");
        assert!(row.key_aliases.contains(&id), "{id}");
        let compat = row.compat.as_ref().unwrap();
        assert!(matches!(compat.endpoint, Endpoint::Fixed(url) if url == endpoint), "{id}");
        let missing = format!("Sin API key de {label}. Usa /key {id} o /setup.");
        let CompatKey::Store { account: got, missing: said, audit } = compat.key else { panic!("{id}: keyed") };
        assert_eq!((got, said, audit), (account, missing.as_str(), format!("{id}_key").as_str()), "{id}");
        assert_eq!((compat.model_env, compat.quirks), (model_env, Quirks::DEFAULT), "{id}");
        assert_eq!(CompatProvider::for_row(row, key(Some(KEY)), Some(MODEL)).endpoint.as_deref(), Ok(endpoint), "{id}");
    }
    assert_eq!(new_row("kimi").key_aliases, ["kimi", "moonshot"]);
}

#[test]
fn each_new_row_sends_the_bearer_and_the_default_body() {
    for (id, label, ..) in NEW_ROWS {
        let mock = Mock::sse("Hola.");
        let reply = run(&CompatProvider::for_row(new_row(id), key(Some(KEY)), Some(MODEL)).with_url(&mock.url())).unwrap();
        assert_eq!((reply.response.as_str(), reply.model.as_str()), ("Hola.", MODEL), "{label}");
        assert_eq!(mock.header("Authorization"), [Some(format!("Bearer {KEY}"))], "{label}");
        let seen = mock.seen.lock().unwrap();
        let body = &seen[0].3;
        assert_eq!(*body, json!({"model": MODEL, "messages": [{"role":"user","content":PROMPT}], "stream": true, "stream_options": {"include_usage": true}}), "{label}");
        let mut keys = keys_of(body);
        keys.sort_unstable();
        assert_eq!(keys, ["messages", "model", "stream", "stream_options"], "{label}");
    }
}

#[test]
fn each_new_row_without_a_key_sends_nothing_and_says_how_to_set_one() {
    for (id, label, ..) in NEW_ROWS {
        let mock = Mock::sse("no");
        for source in [None, key(None), key(Some(" "))] {
            let error = run(&CompatProvider::for_row(new_row(id), source, Some(MODEL)).with_url(&mock.url())).unwrap_err();
            assert_eq!((error.code, error.message.as_str()), ("no_key", format!("Sin API key de {label}. Usa /key {id} o /setup.").as_str()), "{id}");
        }
        assert_eq!(mock.calls(), 0, "{id}");
    }
}
