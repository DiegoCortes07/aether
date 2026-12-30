use super::*;
use crate::assistant::{AssistantError, Limits, Provider, ProviderReply};
use crate::assistant::native_api::Wire;
use serde_json::{json, Value};
use std::sync::{atomic::AtomicBool, Arc};
use std::time::Duration;
use std::sync::Mutex;
use tiny_http::{Header, Method, Response, Server};

const MODEL: &str = "qwen3:4b";
const PROMPT: &str = "hola";
const SECRET: &str = "SERVER-SECRET-WORDS";
const DONE: &str = "data: [DONE]\r\n\r\n";

fn limits() -> Limits { Limits { input_bytes: 256, output_bytes: 256, timeout: Duration::from_secs(5) } }
fn event(value: Value) -> String { format!("data: {value}\r\n\r\n") }
fn chunk(delta: Value, finish: Value) -> String {
    event(json!({"choices":[{"index":0,"delta":delta,"finish_reason":finish}]}))
}
fn usage_chunk(counts: Value) -> String { event(json!({"choices":[],"usage":counts})) }

struct Mock {
    server: Arc<Server>,
    seen: Arc<Mutex<Vec<(Method, String, Vec<Header>, Value)>>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Mock {
    fn new(replies: Vec<(u16, String)>) -> Self {
        let server = Arc::new(Server::http("127.0.0.1:0").unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (http, log) = (server.clone(), seen.clone());
        let worker = std::thread::spawn(move || {
            let mut replies = replies.into_iter();
            for mut req in http.incoming_requests() {
                let mut body = String::new();
                req.as_reader().read_to_string(&mut body).unwrap();
                log.lock().unwrap().push((req.method().clone(), req.url().into(), req.headers().to_vec(),
                    serde_json::from_str(&body).unwrap_or(Value::Null)));
                let (status, body) = replies.next().unwrap_or((500, String::new()));
                let mut response = Response::from_string(body).with_status_code(status);
                response.add_header(Header::from_bytes("Content-Type", "text/event-stream").unwrap());
                let _ = req.respond(response);
            }
        });
        Self { server, seen, worker: Some(worker) }
    }
    fn sse(wire: String) -> Self { Self::new(vec![(200, wire)]) }
    fn base(&self) -> String { format!("http://{}/v1", self.server.server_addr().to_ip().unwrap()) }
    fn provider(&self) -> LocalProvider { LocalProvider::new(Some(&self.base()), Some(MODEL)) }
    fn run(&self) -> Result<ProviderReply, AssistantError> {
        self.provider().run(PROMPT, &AtomicBool::new(false), &limits())
    }
    fn calls(&self) -> usize { self.seen.lock().unwrap().len() }
}

impl Drop for Mock {
    fn drop(&mut self) {
        self.server.unblock();
        self.worker.take().unwrap().join().unwrap();
    }
}

fn url(raw: Option<&str>) -> Result<String, &'static str> { parse_base(raw).map(|e| e.chat_url().to_owned()) }

#[test]
fn the_default_endpoint_is_ollama_on_loopback() {
    for raw in [None, Some("")] {
        assert_eq!(url(raw).as_deref(), Ok("http://127.0.0.1:11434/v1/chat/completions"), "{raw:?}");
    }
}

#[test]
fn only_loopback_http_addresses_are_accepted() {
    for (raw, want) in [
        ("http://127.0.0.1:11434/v1", "http://127.0.0.1:11434/v1/chat/completions"),
        ("http://127.0.0.1:8080", "http://127.0.0.1:8080/v1/chat/completions"),
        ("http://127.0.0.1:8080/", "http://127.0.0.1:8080/v1/chat/completions"),
        ("http://127.0.0.1", "http://127.0.0.1/v1/chat/completions"),
        ("http://localhost:1234/v1/", "http://127.0.0.1:1234/v1/chat/completions"),
        ("http://LOCALHOST:1234/v1", "http://127.0.0.1:1234/v1/chat/completions"),
        ("http://[::1]:11434/v1", "http://[::1]:11434/v1/chat/completions"),
        ("http://[::1]/v1", "http://[::1]/v1/chat/completions"),
        ("http://127.0.0.1:65535/api/v1/", "http://127.0.0.1:65535/api/v1/chat/completions"),
        ("http://127.0.0.1:1/openai", "http://127.0.0.1:1/openai/chat/completions"),
    ] {
        assert_eq!(url(Some(raw)).as_deref(), Ok(want), "{raw}");
    }
}

#[test]
fn every_other_address_is_rejected_with_the_fixed_reason() {
    for raw in [
        "https://127.0.0.1:11434/v1", "ftp://127.0.0.1/v1", "127.0.0.1:11434/v1", "//127.0.0.1/v1", "http:127.0.0.1",
        "http://0.0.0.0:11434/v1", "http://127.0.0.2:11434/v1", "http://127.1:11434/v1", "http://2130706433/v1",
        "http://[::ffff:127.0.0.1]:11434/v1", "http://[::]:11434/v1", "http://[::2]/v1",
        "http://example.com/v1", "http://localhost.evil.com/v1", "http://127.0.0.1.nip.io:11434/v1", "http://evil.localhost/v1",
        "http://user@127.0.0.1:11434/v1", "http://user:pw@127.0.0.1/v1", "http://localhost@evil.com/v1", "http://127.0.0.1@evil.com/v1",
        "http://127.0.0.1:11434/v1?x=1", "http://127.0.0.1:11434/v1#frag", "http://127.0.0.1:11434?x", "http://127.0.0.1:11434#",
        " http://127.0.0.1:11434/v1", "http://127.0.0.1:11434/v1 ", "http://127.0.0.1:11434/v 1", "http://127.0.0.1:11434/v1\n", "   ",
        "http://127.0.0.1:abc/v1", "http://127.0.0.1:/v1", "http://127.0.0.1:0/v1", "http://127.0.0.1:65536/v1", "http://127.0.0.1:-1/v1",
        "http://127.0.0.1:+80/v1", "http://127.0.0.1:99999999999999999999/v1",
        "http://127.0.0.1:11434/../v1", "http://127.0.0.1:11434//v1", "http://127.0.0.1:11434/v1/%2e%2e", concat!("http://127.0.0.1:11434\\", "@evil.com/v1"),
        "http://[::1/v1", "http://::1/v1", "http://127.0.0.1:11434:80/v1", "http://",
    ] {
        assert_eq!(url(Some(raw)), Err(BAD_URL), "{raw:?}");
    }
    assert_eq!(BAD_URL, "AETHER_LOCAL_URL debe ser una dirección local (http://127.0.0.1:<puerto>/v1).");
}

#[test]
fn identity_and_readiness_are_passive_and_fixed() {
    let p = LocalProvider::new(None, None);
    assert_eq!((p.name(), p.effort()), ("local", None));
    assert_eq!(p.readiness(), Err("Configura el modelo local con /model <nombre> o AETHER_LOCAL_MODEL.".to_owned()));
    let bad = LocalProvider::new(Some("https://example.com/v1"), Some(MODEL));
    assert_eq!(bad.readiness(), Err(BAD_URL.to_owned()));
    assert_eq!(LocalProvider::new(None, Some(MODEL)).readiness(), Ok(()));
    // An unusable model name is the same as none.
    assert!(LocalProvider::new(None, Some("bad name")).readiness().is_err());
    assert_eq!(p.model(), "");
}

#[test]
fn model_names_of_local_servers_are_accepted_and_unsafe_ones_refused() {
    let p = LocalProvider::new(None, None);
    for name in ["qwen3:4b", "llama3.2:latest", "hf.co/org/model:Q4_K_M"] {
        let with = p.with_model(name).unwrap_or_else(|| panic!("{name}"));
        assert_eq!((with.model().as_str(), with.readiness()), (name, Ok(())));
    }
    for name in ["", " x", "x y", "-flag", "a\nb", "a\u{0}b", "é", &"x".repeat(65)] {
        assert!(p.with_model(name).is_none(), "{name:?}");
    }
    assert!(p.with_effort("high").is_none());
    assert!(p.with_effort("none").is_none());
}

#[test]
fn the_request_is_keyless_streaming_and_has_no_token_limit_or_reasoning_fields() {
    let mock = Mock::sse(chunk(json!({"role":"assistant","content":"hola"}), Value::Null) + &chunk(json!({}), json!("stop")) + DONE);
    let reply = mock.run().unwrap();
    assert_eq!((reply.response.as_str(), reply.model.as_str()), ("hola", MODEL));
    let seen = mock.seen.lock().unwrap();
    let [(method, path, headers, body)] = seen.as_slice() else { panic!("{} requests", seen.len()) };
    assert_eq!((method, path.as_str()), (&Method::Post, "/v1/chat/completions"));
    assert!(headers.iter().all(|h| !h.field.equiv("Authorization") && !h.field.equiv("x-api-key")), "{headers:?}");
    for (field, expected) in [("Content-Type", "application/json"), ("Accept", "text/event-stream")] {
        let values: Vec<_> = headers.iter().filter(|h| h.field.equiv(field)).map(|h| h.value.as_str()).collect();
        assert_eq!(values, [expected]);
    }
    assert_eq!(*body, json!({"model":MODEL,"messages":[{"role":"user","content":PROMPT}],"stream":true,"stream_options":{"include_usage":true}}));
    let keys: Vec<_> = body.as_object().unwrap().keys().cloned().collect();
    for banned in ["max_completion_tokens", "max_tokens", "reasoning_effort", "reasoning", "think"] {
        assert!(!keys.iter().any(|k| k == banned), "{banned}");
    }
}

#[test]
fn reasoning_deltas_are_never_shown_or_part_of_the_answer() {
    let wire = chunk(json!({"role":"assistant","content":"","reasoning":"pensando mucho"}), Value::Null)
        + &chunk(json!({"content":"ho","reasoning":"más"}), Value::Null)
        + &chunk(json!({"content":"la","reasoning_content":"aún más"}), Value::Null)
        + &chunk(json!({}), json!("stop"))
        + &usage_chunk(json!({"prompt_tokens":7,"completion_tokens":3,"prompt_tokens_details":{"cached_tokens":2},"x":1}))
        + DONE;
    let mock = Mock::new(vec![(200, wire.clone()), (200, wire)]);
    let p = mock.provider();
    let stop = AtomicBool::new(false);
    let mut live = String::new();
    let reply = p.run_streaming(PROMPT, &stop, &limits(), &mut |s| live.push_str(s)).unwrap();
    assert_eq!((reply.response.as_str(), live.as_str()), ("hola", "hola"));
    let usage = reply.usage.unwrap();
    assert_eq!((usage.input, usage.output, usage.cache_read), (Some(7), Some(3), Some(2)));
    assert_eq!(p.run(PROMPT, &stop, &limits()).unwrap().response, "hola");
}

#[test]
fn a_reply_without_usage_leaves_the_counts_unknown_never_zero() {
    let mock = Mock::sse(chunk(json!({"content":"hola"}), Value::Null) + &chunk(json!({}), json!("stop")) + DONE);
    let usage = mock.run().unwrap().usage.unwrap();
    assert_eq!((usage.input, usage.output, usage.cache_read), (None, None, None));
}

#[test]
fn failures_have_fixed_spanish_texts_that_never_carry_the_servers_words() {
    let refused = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        drop(listener);
        LocalProvider::new(Some(&base), Some(MODEL)).run(PROMPT, &AtomicBool::new(false), &limits()).unwrap_err()
    };
    assert_eq!((refused.code, refused.message.as_str()), ("network", "No se pudo conectar con el servidor local (¿está abierto Ollama?)."));
    let body = json!({"error":{"message":SECRET,"code":"x","type":"y"}}).to_string();
    for (status, code, text) in [
        (404, "no_model", "El servidor local no tiene ese modelo: descárgalo (por ejemplo, ollama pull <modelo>) o elige otro con /model."),
        (500, "server", "El servidor local falló al responder."),
        (503, "server", "El servidor local falló al responder."),
        (401, "unauthorized", "El servidor local pidió una clave, que AETHER no envía a servidores locales."),
    ] {
        let mock = Mock::new(vec![(status, body.clone())]);
        let err = mock.run().unwrap_err();
        assert_eq!((err.code, err.message.as_str()), (code, text), "{status}");
        assert!(!err.message.contains(SECRET) && !err.message.contains(MODEL), "{}", err.message);
    }
    let missing = Mock::new(vec![(400, json!({"error":{"code":"model_not_found","message":SECRET}}).to_string())]).run().unwrap_err();
    assert_eq!(missing.code, "no_model");
    assert_eq!(fail("timeout").message, "El servidor local no respondió dentro del límite de tiempo.");
    assert_eq!(fail("truncated").message, "El servidor local no completó la respuesta.");
    assert_eq!(fail("invalid").message, "El servidor local devolvió una respuesta que no se pudo usar.");
    for code in ["cancelled", "no_key", "unauthorized", "rate_limited", "server", "network", "timeout", "oversize", "tool_use", "truncated", "no_balance", "no_model", "rejected", "invalid"] {
        assert!(!fail(code).message.contains("OpenAI"), "{code}");
    }
}

#[test]
fn a_stream_that_ends_early_or_is_garbage_is_a_fixed_failure() {
    let cut = Mock::sse(chunk(json!({"content":"ho"}), Value::Null)).run().unwrap_err();
    assert_eq!((cut.code, cut.message.as_str()), ("truncated", "El servidor local no completó la respuesta."));
    let junk = Mock::sse(format!("data: {SECRET}\r\n\r\n")).run().unwrap_err();
    assert_eq!((junk.code, junk.message.as_str()), ("invalid", "El servidor local devolvió una respuesta que no se pudo usar."));
}

#[test]
fn a_provider_that_is_not_ready_sends_nothing() {
    let mock = Mock::sse(String::new());
    let no_model = LocalProvider::new(Some(&mock.base()), None);
    let err = no_model.run(PROMPT, &AtomicBool::new(false), &limits()).unwrap_err();
    assert_eq!(err.message, "Configura el modelo local con /model <nombre> o AETHER_LOCAL_MODEL.");
    let bad = LocalProvider::new(Some("http://example.com/v1"), Some(MODEL));
    assert_eq!(bad.run(PROMPT, &AtomicBool::new(false), &limits()).unwrap_err().message, BAD_URL);
    assert!(bad.native_runner().is_none() && no_model.native_runner().is_none());
    assert_eq!(mock.calls(), 0);
}

#[test]
fn the_native_runner_is_keyless_local_and_uses_the_validated_endpoint() {
    let p = LocalProvider::new(Some("http://localhost:1234/v1/"), Some(MODEL));
    let runner = p.native_runner().expect("native");
    assert_eq!(runner.parts(), (Wire::Local, "http://127.0.0.1:1234/v1/chat/completions".to_owned(), MODEL.to_owned(), None));
    assert_eq!(Wire::Local.engine(), "local");
}

// ---- LIVE: the user's own server (Ollama), by hand: `-- --ignored --nocapture` ----

fn live_provider() -> LocalProvider {
    let model = std::env::var(MODEL_ENV).ok().filter(|m| !m.trim().is_empty()).unwrap_or_else(|| MODEL.to_owned());
    LocalProvider::new(std::env::var(URL_ENV).ok().as_deref(), Some(model.trim()))
}

#[test]
#[ignore = "live: one turn against the user's local server (AETHER_LOCAL_URL, AETHER_LOCAL_MODEL)"]
fn local_answers_a_synthetic_prompt_against_the_users_server() {
    let provider = live_provider();
    let limits = Limits { input_bytes: 4096, output_bytes: 64 * 1024, timeout: Duration::from_secs(600) };
    let started = std::time::Instant::now();
    let reply = provider.run("Responde únicamente con la palabra LISTO.", &AtomicBool::new(false), &limits)
        .unwrap_or_else(|e| panic!("{} {}", e.code, e.message));
    println!("model = {}, took {:?}, answer = {:?}, usage = {:?}", reply.model, started.elapsed(), reply.response, reply.usage);
    assert!(reply.response.contains("LISTO"), "{:?}", reply.response);
    let answer = reply.response.trim_start();
    assert!(!answer.starts_with("Okay") && !answer.starts_with("<think>") && !reply.response.contains("</think>"), "chain of thought in the answer: {:?}", reply.response);
}

#[test]
fn hex_octal_and_padded_forms_never_widen_the_host() {
    for raw in ["http://0x7f.0.0.1/v1", "http://0177.0.0.1/v1", "http://127.000.000.001/v1", "http://localhost./v1", "http://[0:0:0:0:0:0:0:1]/v1"] {
        assert_eq!(url(Some(raw)), Err(BAD_URL), "{raw:?}");
    }
    assert_eq!(url(Some("http://127.0.0.1:00080/v1")).as_deref(), Ok("http://127.0.0.1:00080/v1/chat/completions"));
}

#[test]
fn a_402_from_a_local_server_is_an_unusable_answer() {
    assert_eq!(fail("payment_required").code, "invalid");
    assert_eq!(fail("payment_required").message, fail("invalid").message);
}
