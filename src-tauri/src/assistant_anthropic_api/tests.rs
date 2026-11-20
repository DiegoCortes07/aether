use super::*;
use serde_json::{json, Value};
use std::{sync::atomic::Ordering, time::Duration};
use tiny_http::{Header, Response, Server};

const KEY: &str = "synthetic-key-do-not-echo";
const MODEL: &str = "claude-explicit-test";
const RULES: &str = "Rules: JSON only.\r\n</rules> 📌\n";
const ANSWER: &str = " \n{\"say\":\"hola 🌎\",\"calls\":[]}\n";
fn key() -> KeySource { Arc::new(|| Some(KEY.into())) }
fn limits() -> Limits { Limits { input_bytes: 65536, output_bytes: 65536, timeout: Duration::from_secs(3) } }
fn event(value: Value) -> String { format!("event: {}\r\ndata: {value}\r\n\r\n", value["type"].as_str().unwrap()) }
fn start(usage: Value) -> String {
    event(json!({"type":"message_start", "message":{"type":"message", "role":"assistant", "content":[], "model":"server-model", "usage":usage}}))
}
fn content(text: &str) -> String {
    let mut stream = String::from(": keep-alive\r\n\r\n");
    stream += &event(json!({"type":"ping"}));
    stream += "event: content_block_start\r\ndata: {\"type\":\"content_block_start\",\r\ndata: \"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\r\n\r\n";
    stream += &event(json!({"type":"content_block_delta", "index":0, "delta":{"type":"text_delta", "text":text}}));
    stream + &event(json!({"type":"content_block_stop", "index":0}))
}
fn finish(reason: &str, usage: Value) -> String {
    event(json!({"type":"message_delta", "delta":{"stop_reason":reason, "stop_sequence":null}, "usage":usage}))
        + &event(json!({"type":"message_stop"}))
}

fn mock() -> (Server, AnthropicApiProvider) {
    let server = Server::http("127.0.0.1:0").unwrap();
    let provider = AnthropicApiProvider::new(key(), MODEL, RULES).unwrap().loopback(server.server_addr().to_ip().unwrap());
    (server, provider)
}
fn serve(server: &Server, body: String, status: u16, headers: &[(&str, &str)]) -> Value {
    let mut req = server.recv_timeout(Duration::from_secs(1)).unwrap().expect("one POST");
    assert_eq!(req.method().as_str(), "POST");
    assert_eq!(req.url(), "/v1/messages");
    for (name, value) in [("x-api-key", KEY), ("anthropic-version", "2023-06-01"), ("accept", "text/event-stream"), ("content-type", "application/json")] {
        assert!(req.headers().iter().any(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name) && h.value.as_str() == value), "missing {name}");
    }
    assert!(!req.headers().iter().any(|h| h.field.equiv("Authorization")));
    let mut request = String::new();
    req.as_reader().read_to_string(&mut request).unwrap();
    let mut response = Response::from_string(body).with_status_code(status)
        .with_header(Header::from_bytes("Content-Type", "text/event-stream").unwrap());
    for (k, v) in headers { response.add_header(Header::from_bytes(k.as_bytes(), v.as_bytes()).unwrap()); }
    req.respond(response).unwrap();
    serde_json::from_str(&request).unwrap()
}

#[test]
fn explicit_model_key_and_preflight() {
    for bad in ["", "-flag", "contains space"] { assert!(AnthropicApiProvider::new(key(), bad, RULES).is_err()); }
    let absent = AnthropicApiProvider::new(Arc::new(|| Some("  ".into())), MODEL, RULES).unwrap();
    assert!(absent.readiness().is_err());
    assert_eq!(absent.run("x", &AtomicBool::new(false), &limits()).unwrap_err().code, "no_key");
    let (server, provider) = mock();
    assert_eq!(provider.name(), "anthropic-api");
    assert_eq!(provider.with_model("new-model").unwrap().model(), "new-model");
    assert!(provider.with_model("").is_none());
    assert_eq!(provider.model(), MODEL);
    assert!(provider.effort().is_none() && provider.with_effort("high").is_none());
    assert_eq!(provider.run("x", &AtomicBool::new(true), &limits()).unwrap_err().code, "cancelled");
    assert_eq!(provider.run("x", &AtomicBool::new(false), &Limits { input_bytes: 0, ..limits() }).unwrap_err().code, "oversize");
    assert!(server.recv_timeout(Duration::from_millis(100)).unwrap().is_none());
}

#[test]
fn request_and_reply_are_stateless_and_byte_preserving() {
    let (server, provider) = mock();
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        let changed = "\n<history>new\r\n</rules>\n";
        let prompts = [format!("{RULES}  first\n"), format!("{RULES}{changed}"), format!("untrusted:{RULES}{changed}")];
        let server = &server;
        let requests = s.spawn(move || {
            let wire = start(json!({"input_tokens":3,"cache_creation_input_tokens":5,"cache_read_input_tokens":7,"output_tokens":1}))
                + &content(ANSWER) + &finish("end_turn", json!({"output_tokens":11}));
            let bodies = (0..3).map(|_| serve(server, wire.clone(), 200, &[])).collect::<Vec<_>>();
            assert!(server.recv_timeout(Duration::from_millis(100)).unwrap().is_none());
            bodies
        });
        for prompt in &prompts {
            let mut seen = String::new();
            let reply = provider.run_streaming(prompt, &stop, &limits(), &mut |c| seen.push_str(c)).unwrap();
            assert_eq!((seen.as_str(), reply.response.as_str(), reply.model.as_str()), (ANSWER, ANSWER, MODEL));
            let usage = reply.usage.unwrap();
            assert_eq!((usage.input, usage.cache_read, usage.cache_write, usage.cache_miss, usage.output), (Some(15), Some(7), Some(5), Some(8), Some(11)));
            assert!(usage.elapsed_ms.is_some());
        }
        for (i, body) in requests.join().unwrap().into_iter().enumerate() {
            let dynamic = prompts[i].strip_prefix(RULES);
            let mut expected = json!({"model":MODEL, "max_tokens":8192, "stream":true,
                "messages":[{"role":"user", "content":dynamic.unwrap_or(&prompts[i])}]});
            if dynamic.is_some() { expected["system"] = json!([{"type":"text", "text":RULES, "cache_control":{"type":"ephemeral"}}]); }
            assert_eq!(body, expected); // exact object also excludes native tools and effort overrides
        }
    });
}

fn turn(wire: String, status: u16, cap: usize, cancel_on_text: bool) -> Result<ProviderReply, AssistantError> {
    let (server, provider) = mock();
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| { serve(&server, wire, status, &[("location", "/redirect-must-not-be-followed")]);
            assert!(server.recv_timeout(Duration::from_millis(75)).unwrap().is_none()); });
        provider.run_streaming("local mock", &stop, &Limits { output_bytes: cap, ..limits() }, &mut |_| {
            if cancel_on_text { stop.store(true, Ordering::SeqCst); }
        })
    })
}

#[test]
fn missing_partial_zero_and_cumulative_usage() {
    for (initial, deltas, expected) in [
        (Value::Null, Value::Null, (None, None, None, None, None)),
        (json!({"input_tokens":8,"cache_read_input_tokens":null,"output_tokens":2}), json!({"cache_creation_input_tokens":0}), (None, None, Some(0), Some(8), Some(2))),
        (json!({"input_tokens":9,"cache_read_input_tokens":0,"cache_creation_input_tokens":0,"output_tokens":5}), json!({"input_tokens":0,"output_tokens":0}), (Some(0), Some(0), Some(0), Some(0), Some(0))),
        (json!({"input_tokens":u64::MAX,"cache_creation_input_tokens":1,"cache_read_input_tokens":0}), Value::Null, (None, Some(0), Some(1), None, None)),
    ] {
        let usage = turn(start(initial) + &content(ANSWER) + &finish("end_turn", deltas), 200, 65536, false).unwrap().usage.unwrap();
        assert_eq!((usage.input, usage.cache_read, usage.cache_write, usage.cache_miss, usage.output), expected);
    }
}

#[test]
fn null_usage_preserves_known_counts_but_zero_replaces_them() {
    let wire = start(json!({"input_tokens":3, "cache_creation_input_tokens":5, "cache_read_input_tokens":7, "output_tokens":1}))
        + &content(ANSWER)
        + &finish("end_turn", json!({"input_tokens":null, "cache_creation_input_tokens":null, "cache_read_input_tokens":0, "output_tokens":2}));
    let usage = turn(wire, 200, 65536, false).unwrap().usage.unwrap();
    assert_eq!((usage.input, usage.cache_miss, usage.cache_write, usage.cache_read, usage.output),
        (Some(8), Some(8), Some(5), Some(0), Some(2)));
}

#[test]
fn rejects_duplicate_terminal_even_with_an_otherwise_valid_reply() {
    let wire = start(Value::Null) + &content(ANSWER) + &finish("end_turn", Value::Null);
    let err = turn(wire + &event(json!({"type":"message_stop"})), 200, 65536, false).unwrap_err();
    assert_eq!(err.code, "invalid");
}

#[test]
fn rejects_native_tool_suffix_after_terminal() {
    let wire = start(Value::Null) + &content(ANSWER) + &finish("end_turn", Value::Null)
        + &event(json!({"type":"content_block_start", "index":1, "content_block":{"type":"tool_result", "tool_use_id":"synthetic"}}))
        + &event(json!({"type":"message_stop"}));
    assert_eq!(turn(wire, 200, 65536, false).unwrap_err().code, "tool_use");
}

#[test]
fn bounds_terminal_suffix_but_allows_blank_lines_and_comments() {
    let wire = start(Value::Null) + &content(ANSWER) + &finish("end_turn", Value::Null) + ": keep-alive\r\n\r\n";
    assert_eq!(turn(wire.clone(), 200, 64, false).unwrap().response, ANSWER);
    let err = turn(wire + &": padding\r\n".repeat(6000), 200, 64, false).unwrap_err();
    assert_eq!(err.code, "oversize");
}

#[test]
fn rejects_incomplete_native_and_excess_streams() {
    let prefix = start(Value::Null) + &content(ANSWER);
    for (suffix, code) in [(String::new(), "truncated"), (finish("max_tokens", Value::Null), "truncated"),
        (finish("refusal", Value::Null), "invalid"), (finish("tool_use", Value::Null), "tool_use"),
        (event(json!({"type":"content_block_start","index":1,"content_block":{"type":"server_tool_use"}})), "tool_use"),
        (event(json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{}"}})), "tool_use"),
        (event(json!({"type":"unexpected_mandatory_shape"})), "invalid"),
        (event(json!({"type":"error","error":{"type":"overloaded_error","message":KEY}})), "server")]
    {
        let err = turn(prefix.clone() + &suffix, 200, 65536, false).unwrap_err();
        assert_eq!(err.code, code);
        assert!(!err.message.contains(KEY));
    }
    let wire = prefix + &finish("end_turn", Value::Null);
    let before_terminal = wire.split("event: message_stop").next().unwrap();
    assert_eq!(turn(before_terminal.into(), 200, 65536, false).unwrap_err().code, "truncated");
    assert_eq!(turn(wire.clone(), 200, ANSWER.len() - 1, false).unwrap_err().code, "oversize");
    assert_eq!(turn(wire, 200, 65536, true).unwrap_err().code, "cancelled");
    assert_eq!(turn(format!(": {}\n\n", "x".repeat(8000)), 200, 1024, false).unwrap_err().code, "oversize");
}

#[test]
fn byte_split_utf8_long_reply_and_total_wire_cap() {
    struct OneByte<'a>(&'a [u8]);
    impl std::io::Read for OneByte<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = buf.len().min(1);
            std::io::Read::read(&mut self.0, &mut buf[..n])
        }
    }
    let text = format!("{{\"say\":\"{}\",\"calls\":[]}}", "🌎".repeat(6000));
    let wire = start(Value::Null) + &content(&text) + &finish("end_turn", Value::Null);
    let (reply, _) = sse::consume(OneByte(wire.as_bytes()), text.len(), || Ok(()), |_| Ok(())).unwrap();
    assert_eq!(reply, text);
    let padding = ": keep-alive\r\n".repeat(6000);
    let err = sse::consume(padding.as_bytes(), 64, || Ok(()), |_| Ok(())).unwrap_err();
    assert_eq!(err.code, "oversize");
}

#[test]
fn errors_are_fixed_and_redirects_never_followed() {
    for (status, code) in [(302, "invalid"), (401, "unauthorized"), (429, "rate_limited"), (503, "server")] {
        let err = turn(format!("server private text: {KEY}"), status, 65536, false).unwrap_err();
        assert_eq!(err.code, code);
        assert!(!err.message.contains("server private text") && !err.message.contains(KEY));
    }
}
