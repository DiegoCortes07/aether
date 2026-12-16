use super::*;
use serde_json::{json, Value};
use std::io::{Cursor, Read};
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::time::Duration;
use tiny_http::{Header, Method, Response, Server};

const KEY: &str = "synthetic-test-key";
const MODEL: &str = "explicit-model:test";
const PROMPT: &str = "JSON only\r\nUser: ¿sí?  ";
const ANSWER: &str = " {\"say\":\"sí 🙂\",\"calls\":[]} ";
const DONE: &str = "data: [DONE]\r\n\r\n";

fn limits() -> Limits {
    Limits { input_bytes: 256, output_bytes: 256, timeout: Duration::from_secs(5) }
}

fn event(value: Value) -> String { format!("data: {value}\r\n\r\n") }
fn chunk(delta: Value, finish: Value, usage: Value) -> String {
    event(json!({"choices":[{"index":0,"delta":delta,"finish_reason":finish}],"usage":usage}))
}
fn answer() -> String { chunk(json!({"content":ANSWER}), json!("stop"), Value::Null) }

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
                let mut response = if let Some(at) = body.find('🙂') {
                    // Unknown length uses HTTP chunks; the first Read ends mid-codepoint.
                    let (head, tail) = body.as_bytes().split_at(at + 1);
                    let split = Cursor::new(head.to_vec()).chain(Cursor::new(tail.to_vec()));
                    Response::new(status.into(), vec![], split, None, None).boxed()
                } else {
                    Response::from_string(body).with_status_code(status).boxed()
                };
                response.add_header(Header::from_bytes("Content-Type", "text/event-stream").unwrap());
                if status == 302 {
                    response.add_header(Header::from_bytes("Location", "/unexpected").unwrap());
                }
                let _ = req.respond(response);
            }
        });
        Self { server, seen, worker: Some(worker) }
    }

    fn sse(wire: String) -> Self { Self::new(vec![(200, wire)]) }
    fn provider(&self) -> OpenAiApiProvider {
        let mut p = OpenAiApiProvider::new(Arc::new(|| Some(KEY.into())), MODEL).unwrap();
        p.endpoint = format!("http://{}/v1/chat/completions", self.server.server_addr().to_ip().unwrap());
        p
    }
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

#[test]
fn envelope_idle_budget_renews_within_one_http_response() {
    use std::io::Write;
    let http = Server::http("127.0.0.1:0").unwrap();
    let mut provider = OpenAiApiProvider::new(Arc::new(|| Some(KEY.into())), MODEL).unwrap();
    provider.endpoint = format!("http://{}/v1/chat", http.server_addr());
    let server = std::thread::spawn(move || {
        let request = http.recv_timeout(Duration::from_secs(4)).unwrap().unwrap();
        let mut writer = request.into_writer();
        let part = chunk(json!({"content":"tick "}), Value::Null, Value::Null);
        let end = chunk(json!({}), json!("stop"), Value::Null) + DONE;
        write!(writer, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\n\r\n", part.len() * 5 + end.len()).unwrap();
        for _ in 0..5 {
            if writer.write_all(part.as_bytes()).and_then(|_| writer.flush()).is_err() { return; }
            std::thread::sleep(Duration::from_millis(300));
        }
        let _ = writer.write_all(end.as_bytes()).and_then(|_| writer.flush());
    });
    let mut budget = limits();
    budget.timeout = Duration::from_secs(1);
    let assistant = crate::assistant::Assistant::new(Arc::new(crate::store::EventStore::new(10)), Arc::new(provider), None, budget);
    let mut visible = String::new();
    let (result, _) = assistant.engine_snapshot().complete_streaming(|_, _| std::borrow::Cow::Borrowed(PROMPT),
        &AtomicBool::new(false), Some("agy"), &mut |text| visible.push_str(text));
    server.join().unwrap();
    assert_eq!(result.unwrap().response.trim(), "tick tick tick tick tick");
    assert_eq!(visible.trim(), "tick tick tick tick tick");
}

#[test]
fn model_is_explicit_and_immutable_without_key_discovery() {
    let key: KeySource = Arc::new(|| panic!("constructor must not retrieve keys"));
    for bad in ["", " bad", "-flag", "bad\nmodel", &"x".repeat(65)] {
        assert!(OpenAiApiProvider::new(key.clone(), bad).is_err(), "{bad:?}");
    }
    let p = OpenAiApiProvider::new(key, MODEL).unwrap();
    assert_eq!((p.name(), p.model(), p.endpoint.as_str()), ("openai-api", MODEL.into(), ENDPOINT));
    assert_eq!(p.with_model("other/model").unwrap().model(), "other/model");
    assert_eq!(p.model(), MODEL);
    assert!(p.with_model("").is_none());
    assert!(p.effort().is_none());
    assert!(p.with_effort("high").is_none());
}

#[test]
fn both_modes_send_exactly_one_plain_streaming_request_and_keep_exact_text() {
    let wire = format!(": keepalive\r\n\r\ndata: {{\"choices\":\r\ndata: [{{\"index\":0,\"delta\":{{\"role\":\"assistant\"}},\"finish_reason\":null}}],\"usage\":null}}\r\n\r\n{}{}{DONE}",
        chunk(json!({"content":" {\"say\":\"sí", "reasoning_content":"private"}), Value::Null, Value::Null),
        chunk(json!({"content":" 🙂\",\"calls\":[]} "}), json!("stop"), Value::Null));
    let mock = Mock::new(vec![(200, wire.clone()), (200, wire)]);
    let p = mock.provider();
    let stop = AtomicBool::new(false);
    let result = p.run(PROMPT, &stop, &limits()).unwrap();
    assert_eq!((result.response.as_str(), result.model.as_str()), (ANSWER, MODEL));
    assert_eq!(mock.calls(), 1);
    let mut live = String::new();
    let streamed = p.run_streaming(PROMPT, &stop, &limits(), &mut |s| live.push_str(s)).unwrap();
    assert_eq!((live.as_str(), streamed.response.as_str(), streamed.model.as_str()), (ANSWER, ANSWER, MODEL));
    let seen = mock.seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    for (method, path, headers, body) in seen.iter() {
        assert_eq!((method, path.as_str()), (&Method::Post, "/v1/chat/completions"));
        for (field, expected) in [("Authorization", "Bearer synthetic-test-key"),
            ("Content-Type", "application/json"), ("Accept", "text/event-stream")] {
            let values: Vec<_> = headers.iter().filter(|h| h.field.equiv(field)).map(|h| h.value.as_str()).collect();
            assert_eq!(values, [expected]);
        }
        assert_eq!(*body, json!({"model":MODEL,"messages":[{"role":"user","content":PROMPT}],
            "stream":true,"stream_options":{"include_usage":true},"max_completion_tokens":32000}));
    }
}

#[test]
fn a_turn_with_images_sends_the_text_then_one_data_url_part_per_image() {
    let mock = Mock::new(vec![(200, format!("{}{DONE}", answer()))]);
    let images = [ImageInput { media_type: "image/webp", bytes: b"RIFF".to_vec() }];
    let reply = mock.provider().run_streaming_with_images(PROMPT, &images, &AtomicBool::new(false), &limits(), &mut |_| {}).unwrap();
    assert_eq!(reply.response, ANSWER);
    let seen = mock.seen.lock().unwrap();
    assert_eq!(seen[0].3["messages"], json!([{"role": "user", "content": [
        {"type": "text", "text": PROMPT},
        {"type": "image_url", "image_url": {"url": "data:image/webp;base64,UklGRg=="}},
    ]}]));
}

#[test]
fn only_the_latest_reported_usage_snapshot_counts() {
    let previous = chunk(json!({}), Value::Null, json!({"prompt_tokens":999,"completion_tokens":999}));
    for (usage, expected) in [
        (json!({"prompt_tokens":100,"completion_tokens":5,"prompt_tokens_details":{"cached_tokens":80}}), (Some(100), Some(5), Some(80), Some(20))),
        (json!({"prompt_tokens":0,"completion_tokens":0,"prompt_tokens_details":{"cached_tokens":0}}), (Some(0), Some(0), Some(0), Some(0))),
        (json!({"prompt_tokens":7}), (Some(7), None, None, None)),
        (json!({"prompt_tokens_details":{"cached_tokens":0}}), (None, None, Some(0), None)),
        (json!({"prompt_tokens":7,"prompt_tokens_details":{"cached_tokens":8}}), (Some(7), None, Some(8), None)),
        (json!({}), (None, None, None, None)),
    ] {
        let final_usage = event(json!({"choices":[],"usage":usage}));
        let report = Mock::sse(format!("{previous}{}{final_usage}{DONE}", answer())).run().unwrap().usage.unwrap();
        assert_eq!((report.input, report.output, report.cache_read, report.cache_miss), expected);
        assert_eq!(report.cache_write, None);
        assert!(report.elapsed_ms.is_some());
    }
    let no_counts = Mock::sse(answer() + DONE).run().unwrap().usage.unwrap();
    assert!(!no_counts.reports_tokens());
}

#[test]
fn tool_attempts_before_or_after_text_invalidate_the_answer() {
    for (delta, finish) in [(json!({"tool_calls":[{}],"content":ANSWER}), Value::Null),
        (json!({"function_call":{"name":"private"}}), Value::Null),
        (json!({"content":ANSWER}), json!("function_call")), (json!({}), json!("tool_calls"))] {
        let native = chunk(delta, finish, Value::Null);
        for wire in [format!("{native}{}{DONE}", answer()), format!("{}{native}{DONE}", answer())] {
            let mut live = String::new();
            let mock = Mock::sse(wire);
            let err = mock.provider().run_streaming(PROMPT, &AtomicBool::new(false), &limits(), &mut |s| live.push_str(s)).unwrap_err();
            assert_eq!(err.code, "tool_use");
            assert!(!err.message.contains("private"));
            assert!(live.is_empty() || live == ANSWER);
        }
    }
}

#[test]
fn malformed_incomplete_and_filtered_streams_never_accept_a_reply() {
    for (wire, code) in [
        (answer(), "truncated"),
        (chunk(json!({"content":ANSWER}), json!("length"), Value::Null) + DONE, "truncated"),
        (chunk(json!({"content":ANSWER}), json!("content_filter"), Value::Null) + DONE, "invalid"),
        (chunk(json!({"content":ANSWER,"refusal":"private"}), json!("stop"), Value::Null) + DONE, "invalid"),
        (chunk(json!({"content":ANSWER}), Value::Null, Value::Null) + DONE, "invalid"),
        (chunk(json!({}), json!("stop"), Value::Null) + DONE, "invalid"),
        (answer() + "data: [DONE]\n", "truncated"),
        (answer() + "event: error\r\n\r\n" + DONE, "invalid"),
        (answer() + &event(json!({"error":{"message":"private"}})) + DONE, "invalid"),
        ("data: {broken}\n\n".to_owned() + DONE, "invalid"),
        (event(json!({"choices":[{"index":0,"delta":{"content":ANSWER}}]})) + DONE, "invalid"),
        (event(json!({"choices":[{"index":1,"delta":{},"finish_reason":"stop"}]})) + DONE, "invalid"),
        (event(json!({"choices":[{"index":0,"delta":{},"finish_reason":"future"}]})) + DONE, "invalid"),
    ] {
        let err = Mock::sse(wire).run().unwrap_err();
        assert_eq!(err.code, code);
        assert!(!err.message.contains("private"));
    }
}

#[test]
fn duplicate_done_invalidates_an_otherwise_complete_reply() {
    let usage = event(json!({"choices":[],"usage":{"prompt_tokens":42}}));
    let err = Mock::sse(answer() + &usage + DONE + DONE).run().unwrap_err();
    assert_eq!(err, fail("invalid"));
}

#[test]
fn done_does_not_hide_native_suffix_text_or_allow_it_to_stream() {
    for field in ["function_call", "tool_calls"] {
        let mut delta = json!({"content":"PRIVATE SUFFIX"});
        delta[field] = json!([{"name":"private_tool"}]);
        let suffix = chunk(delta, Value::Null, Value::Null);
        let mock = Mock::sse(answer() + DONE + &suffix + DONE);
        let mut live = String::new();
        let err = mock.provider().run_streaming(PROMPT, &AtomicBool::new(false), &limits(), &mut |s| live.push_str(s)).unwrap_err();
        assert_eq!(err, fail("invalid"));
        assert_eq!(live, ANSWER);
        assert_eq!(mock.calls(), 1);
    }
}

#[test]
fn terminal_trailers_are_still_bounded() {
    let prefix = answer() + DONE;
    assert_eq!(Mock::sse(prefix.clone() + ": keepalive\r\n\r\n").run().unwrap().response, ANSWER);
    assert_eq!(Mock::sse(prefix + &": x\n\n".repeat(50_000)).run().unwrap_err().code, "oversize");
}

#[test]
fn abandoned_consumer_stops_between_reads_before_emitting() {
    let abandoned = AtomicBool::new(false);
    let wire = answer() + DONE;
    let mut reads = 0;
    let reader = ReadWith(|buf: &mut [u8]| {
        reads += 1;
        match reads {
            1 => Cursor::new(": comment\n").read(buf),
            2 => {
                abandoned.store(true, Ordering::SeqCst);
                Cursor::new(wire.as_bytes()).read(buf)
            }
            _ => Ok(0),
        }
    });
    let mut live = String::new();
    let result = consume(reader, limits().output_bytes, &abandoned, |text| { live.push_str(text); Ok(()) });
    assert_eq!(result.unwrap_err(), fail("cancelled"));
    assert!(live.is_empty());
    assert_eq!(reads, 2);
}

struct ReadWith<F>(F);
impl<F: FnMut(&mut [u8]) -> io::Result<usize>> Read for ReadWith<F> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> { (self.0)(buf) }
}

#[test]
fn worker_started_after_caller_exit_does_not_send() {
    let mock = Mock::sse(answer() + DONE);
    let p = mock.provider();
    let abandoned = Arc::new(AtomicBool::new(false));
    let guard = AbandonOnExit(abandoned.clone());
    let (ready, wait) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        wait.recv().unwrap();
        post(&p.endpoint, KEY, "{}", limits().timeout, &abandoned).map(|_| ())
    });
    drop(guard);
    ready.send(()).unwrap();
    let result = worker.join().unwrap();
    assert_eq!(mock.calls(), 0);
    assert_eq!(result.unwrap_err(), fail("cancelled"));
}

#[test]
fn content_and_wire_budgets_are_independent() {
    let fragment = chunk(json!({"content":"é"}), Value::Null, Value::Null);
    let finish = chunk(json!({}), json!("stop"), Value::Null);
    assert_eq!(Mock::sse(fragment.repeat(128) + &finish + DONE).run().unwrap().response, "é".repeat(128));
    for wire in [fragment.repeat(129) + &finish + DONE, ":".repeat(256 * 1024), ": x\n\n".repeat(50_000)] {
        assert_eq!(Mock::sse(wire).run().unwrap_err().code, "oversize");
    }
}

#[test]
fn pre_cancel_and_oversize_do_not_resolve_a_key_or_send() {
    let mock = Mock::new(vec![]);
    let mut p = mock.provider();
    p.key = Arc::new(|| panic!("preflight must not resolve key"));
    assert_eq!(p.run(PROMPT, &AtomicBool::new(true), &limits()).unwrap_err().code, "cancelled");
    assert_eq!(p.run(&"x".repeat(257), &AtomicBool::new(false), &limits()).unwrap_err().code, "oversize");
    p.key = Arc::new(|| Some("  ".into()));
    assert!(p.readiness().is_err());
    assert_eq!(p.run(PROMPT, &AtomicBool::new(false), &limits()).unwrap_err().code, "no_key");
    assert_eq!(mock.calls(), 0);
}

#[test]
fn cancellation_does_not_deliver_queued_deltas_or_leak_into_the_next_turn() {
    let first = chunk(json!({"content":"first"}), Value::Null, Value::Null);
    let mock = Mock::new(vec![(200, first + &answer() + DONE), (200, answer() + DONE)]);
    let p = mock.provider();
    let stop = AtomicBool::new(false);
    let mut live = String::new();
    let err = p.run_streaming(PROMPT, &stop, &limits(), &mut |s| {
        live.push_str(s);
        stop.store(true, Ordering::SeqCst);
    }).unwrap_err();
    assert_eq!((err.code, live.as_str()), ("cancelled", "first"));
    stop.store(false, Ordering::SeqCst);
    assert_eq!(p.run(PROMPT, &stop, &limits()).unwrap().response, ANSWER);
    assert_eq!(mock.calls(), 2);
}

#[test]
fn http_errors_are_redacted_and_redirects_not_followed() {
    for (status, expected) in [(302, "invalid"), (400, "rejected"), (401, "unauthorized"),
        (403, "unauthorized"), (429, "rate_limited"), (503, "server")] {
        let mock = Mock::new(vec![(status, format!("raw-body {KEY}"))]);
        let err = mock.run().unwrap_err();
        assert_eq!(err.code, expected);
        assert!(!err.message.contains("raw-body") && !err.message.contains(KEY));
        assert_eq!(mock.calls(), 1);
    }
}

// odd/tasks/chat-envelope-direct-apis-spend-prompt.md S2: why the request was refused, as a fixed sentence.
#[test]
fn a_refused_request_says_why_with_a_fixed_sentence_and_never_the_providers_words() {
    let body = |kind: &str, code: Value| json!({"error":{"message":format!("private {KEY}"),"type":kind,"param":null,"code":code}}).to_string();
    for (status, wire, expected) in [
        (429, body("insufficient_quota", json!("insufficient_quota")), "no_balance"),
        (429, body("requests", json!("rate_limit_exceeded")), "rate_limited"),
        (404, body("invalid_request_error", json!("model_not_found")), "no_model"),
        (400, body("invalid_request_error", json!("model_not_found")), "no_model"),
        (400, body("invalid_request_error", json!("unsupported_value")), "rejected"),
        (400, body("invalid_request_error", Value::Null), "rejected"),
        // Any other status keeps the code it always had, and with it the hop to the fallback engine.
        (413, body("invalid_request_error", Value::Null), "invalid"),
    ] {
        let mock = Mock::new(vec![(status, wire)]);
        let err = mock.run().unwrap_err();
        assert_eq!(err.code, expected, "{status}");
        assert!(!err.message.contains("private") && !err.message.contains(KEY), "{}", err.message);
        assert_eq!(mock.calls(), 1, "a refused request is never sent again");
    }
}

#[test]
fn stalled_request_obeys_the_deadline() {
    let server = Server::http("127.0.0.1:0").unwrap();
    let mut p = OpenAiApiProvider::new(Arc::new(|| Some(KEY.into())), MODEL).unwrap();
    p.endpoint = format!("http://{}/v1/chat/completions", server.server_addr().to_ip().unwrap());
    let limits = Limits { timeout: Duration::from_millis(150), ..limits() };
    let err = p.run(PROMPT, &AtomicBool::new(false), &limits).unwrap_err();
    assert_eq!(err.code, "timeout");
    let request = server.recv_timeout(Duration::from_secs(1)).unwrap().unwrap();
    assert_eq!(request.url(), "/v1/chat/completions");
    drop(request); // The caller has already returned, without waiting for a response.
}

#[test]
fn a_402_still_reads_as_the_unusable_answer() {
    assert_eq!(fail("payment_required").code, "invalid");
    assert_eq!(fail("payment_required").message, fail("invalid").message);
}
