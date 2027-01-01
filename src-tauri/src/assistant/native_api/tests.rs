//! The API runner against a local HTTP server that scripts the model and a REAL `mcp_bridge::serve` with a fake host.
use super::*;
use crate::aether::mcp_bridge;
use crate::aether::mcp_rpc::{ToolHost, ToolImage, ToolResult};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tiny_http::{Header, Response, Server};

const KEY: &str = "synthetic-key-do-not-echo";
fn model(wire: Wire) -> &'static str { match wire { Wire::Anthropic => "claude-sonnet-5-5", Wire::OpenAi => "gpt-6.1-sol", Wire::Deepseek => "deepseek-flash", Wire::Compat(_) => "qwen3:4b" } }
const SECRET_BODY: &str = "BODY-SECRET-TEXT";
const WIRES: [Wire; 3] = [Wire::Anthropic, Wire::OpenAi, Wire::Deepseek];

// ---- the model's side: SSE bodies per wire ----

fn sse(value: Value) -> String { format!("event: {}\r\ndata: {value}\r\n\r\n", value["type"].as_str().unwrap_or("message")) }

/// A reply that only says `text`, as the wire writes it.
fn says(wire: Wire, text: &str, input: u64, output: u64) -> String {
    match wire {
        Wire::Anthropic => {
            sse(json!({"type":"message_start","message":{"type":"message","role":"assistant","content":[],"model":"server-model",
                "usage":{"input_tokens":input,"cache_creation_input_tokens":0,"cache_read_input_tokens":0,"output_tokens":1}}}))
            + &sse(json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}))
            + &sse(json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":text}}))
            + &sse(json!({"type":"content_block_stop","index":0}))
            + &sse(json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":output}}))
            + &sse(json!({"type":"message_stop"}))
        }
        Wire::OpenAi => response(text, Vec::new(), input, output),
        _ => chunk(json!({"role":"assistant","content":text}), Value::Null)
            + &chunk(json!({}), json!("stop"))
            + &usage_chunk(input, output) + "data: [DONE]\r\n\r\n",
    }
}

fn response(text: &str, calls: Vec<Value>, input: u64, output: u64) -> String {
    let mut events = String::new();
    if !text.is_empty() { events += &sse(json!({"type":"response.output_text.delta","delta":text})); }
    let mut items = vec![json!({"type":"reasoning","encrypted_content":"opaque"})];
    if !text.is_empty() { items.push(json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":text}]})); }
    items.extend(calls);
    events + &sse(json!({"type":"response.completed","response":{"status":"completed","model":"server-model","output":items,
        "usage":{"input_tokens":input,"output_tokens":output,"input_tokens_details":{"cached_tokens":0}}}}))
}

fn chunk(delta: Value, finish: Value) -> String {
    format!("data: {}\r\n\r\n", json!({"model":"server-model","choices":[{"index":0,"delta":delta,"finish_reason":finish}]}))
}
fn usage_chunk(input: u64, output: u64) -> String {
    format!("data: {}\r\n\r\n", json!({"model":"server-model","choices":[],"usage":{"prompt_tokens":input,"completion_tokens":output}}))
}

/// A reply that says `text` and then calls `name`, its arguments written in `fragments` (streamed as they are).
fn calls(wire: Wire, text: &str, id: &str, name: &str, fragments: &[&str], input: u64, output: u64) -> String {
    match wire {
        Wire::Anthropic => {
            let mut out = sse(json!({"type":"message_start","message":{"type":"message","role":"assistant","content":[],"model":"server-model",
                "usage":{"input_tokens":input,"cache_creation_input_tokens":0,"cache_read_input_tokens":0,"output_tokens":1}}}));
            let mut index = 0;
            if !text.is_empty() {
                out += &sse(json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}));
                out += &sse(json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":text}}));
                out += &sse(json!({"type":"content_block_stop","index":0}));
                index = 1;
            }
            out += &sse(json!({"type":"content_block_start","index":index,"content_block":{"type":"tool_use","id":id,"name":name,"input":{}}}));
            for f in fragments { out += &sse(json!({"type":"content_block_delta","index":index,"delta":{"type":"input_json_delta","partial_json":f}})); }
            out += &sse(json!({"type":"content_block_stop","index":index}));
            out + &sse(json!({"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":output}})) + &sse(json!({"type":"message_stop"}))
        }
        Wire::OpenAi => {
            let arguments = fragments.concat();
            response(text, vec![json!({"type":"function_call","call_id":id,"name":name,"arguments":arguments})], input, output)
        }
        _ => {
            let mut out = String::new();
            if !text.is_empty() { out += &chunk(json!({"role":"assistant","content":text}), Value::Null); }
            let mut first = true;
            for f in fragments {
                let call = if first { json!({"index":0,"id":id,"type":"function","function":{"name":name,"arguments":f}}) } else { json!({"index":0,"function":{"arguments":f}}) };
                out += &chunk(json!({"tool_calls":[call]}), Value::Null);
                first = false;
            }
            out + &chunk(json!({}), json!("tool_calls")) + &usage_chunk(input, output) + "data: [DONE]\r\n\r\n"
        }
    }
}

// ---- the HTTP server ----

struct Step { status: u16, body: String, delay: Duration }
fn ok(body: String) -> Step { Step { status: 200, body, delay: Duration::ZERO } }

struct Mock {
    server: Arc<Server>,
    url: String,
    /// (path, body, whether the request carried the key the wire sends it with; for `Local`, whether it carried any credential header)
    seen: Arc<Mutex<Vec<(String, Value, bool)>>>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Mock {
    fn new(wire: Wire, steps: Vec<Step>) -> Self {
        let server = Arc::new(Server::http("127.0.0.1:0").unwrap());
        let url = format!("http://{}/v1/chat/completions", server.server_addr().to_ip().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (http, log) = (server.clone(), seen.clone());
        let worker = std::thread::spawn(move || {
            let mut steps = steps.into_iter();
            for mut req in http.incoming_requests() {
                let mut body = String::new();
                req.as_reader().read_to_string(&mut body).unwrap();
                let carries_key = req.headers().iter().any(|h| match wire {
                    Wire::Anthropic => h.field.equiv("x-api-key") && h.value.as_str() == KEY,
                    Wire::Local => h.field.equiv("Authorization") || h.field.equiv("x-api-key"),
                    _ => h.field.equiv("Authorization") && h.value.as_str() == format!("Bearer {KEY}"),
                });
                log.lock().unwrap().push((req.url().to_owned(), serde_json::from_str(&body).unwrap_or(Value::Null), carries_key));
                let step = steps.next().unwrap_or(Step { status: 500, body: String::new(), delay: Duration::ZERO });
                std::thread::sleep(step.delay);
                let mut response = Response::from_string(step.body).with_status_code(step.status);
                response.add_header(Header::from_bytes("Content-Type", "text/event-stream").unwrap());
                let _ = req.respond(response);
            }
        });
        Self { server, url, seen, worker: Some(worker) }
    }
    fn requests(&self) -> Vec<Value> { self.seen.lock().unwrap().iter().map(|(_, b, _)| b.clone()).collect() }
}
impl Drop for Mock {
    fn drop(&mut self) {
        self.server.unblock();
        let _ = self.worker.take().unwrap().join();
    }
}

// ---- the engine's side: a real bridge and a fake host ----

struct Host { tool: &'static str, calls: Mutex<Vec<(String, Value)>>, cancel: Arc<AtomicBool>, cancel_on_call: bool }
impl ToolHost for Host {
    fn call_rich(&self, name: &str, args: Value) -> ToolResult {
        let (text, is_error) = self.call(name, args);
        let images = if name == "computer_observe" {
            vec![ToolImage::png(b"\x89PNG\r\n\x1a\n".to_vec()).unwrap()]
        } else { Vec::new() };
        ToolResult { text, is_error, images }
    }
    fn tools(&self) -> Vec<Value> {
        vec![json!({"name":self.tool,"description":"Echoes its message","inputSchema":schema()})]
    }
    fn call(&self, name: &str, args: Value) -> (String, bool) {
        self.calls.lock().unwrap().push((name.to_owned(), args.clone()));
        if self.cancel_on_call { self.cancel.store(true, Ordering::SeqCst); }
        (format!("eco: {args}"), false)
    }
}

struct Bridge { label: String, token: String, secret: mcp_bridge::SecretFile, stop: Arc<AtomicBool>, host: Arc<Host>, thread: Option<std::thread::JoinHandle<()>> }
impl Bridge {
    fn start(cancel: Arc<AtomicBool>, cancel_on_call: bool) -> Self {
        Self::with_tool(cancel, cancel_on_call, "echo")
    }
    fn with_tool(cancel: Arc<AtomicBool>, cancel_on_call: bool, tool: &'static str) -> Self {
        let (label, token) = (mcp_bridge::new_label(), mcp_bridge::new_token());
        let host = Arc::new(Host { tool, calls: Mutex::new(Vec::new()), cancel, cancel_on_call });
        let secret = mcp_bridge::SecretFile::create(&token).unwrap();
        let dynamic: Arc<dyn ToolHost + Send + Sync> = host.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let thread = mcp_bridge::serve(&label, &token, dynamic, stop.clone()).expect("bind");
        Self { label, token, secret, stop, host, thread: Some(thread) }
    }
    fn config(&self) -> Value { mcp_bridge::mcp_config(std::path::Path::new("aether-tui"), &self.label, self.secret.path()) }
    fn calls(&self) -> Vec<(String, Value)> { self.host.calls.lock().unwrap().clone() }
}
impl Drop for Bridge {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() { let _ = thread.join(); }
    }
}

struct Run { result: std::result::Result<NativeAnswer, AssistantError>, rounds: Vec<u32>, deltas: Vec<String>, requests: Vec<Value>, tool_calls: Vec<(String, Value)>, paths: Vec<String>, key_ok: bool, elapsed: Duration }

struct Setup { max_turns: u32, wall_clock: Duration, cancel_on_call: bool, effort: Option<&'static str>, images: Vec<ImageInput> }
fn setup() -> Setup { Setup { max_turns: 20, wall_clock: Duration::from_secs(20), cancel_on_call: false, effort: None, images: Vec::new() } }

fn runner(wire: Wire, url: &str, effort: Option<&str>) -> ApiNativeRunner {
    ApiNativeRunner::new(wire, Arc::new(|| Some(KEY.to_owned())), url, model(wire), effort)
}

/// Exercise the production request builder and the real local MCP bridge from
/// Aether::say, without a credential lookup or a connection outside loopback.
pub(crate) fn transcript_probe(id: &str) -> (Arc<dyn NativeRunner>, impl FnOnce() -> Vec<Value>) {
    let wire = match id {
        "anthropic-api" => Wire::Anthropic, "openai-api" => Wire::OpenAi, "deepseek" => Wire::Deepseek,
        _ => panic!("unsupported probe"),
    };
    let mock = Mock::new(wire, vec![ok(says(wire, "Noted.", 10, 4))]);
    (Arc::new(runner(wire, &mock.url, None)), move || mock.requests())
}

/// One reply that makes every call of `calls`, through the production runner and the real local bridge.
pub(crate) fn calls_probe(calls: &[(&str, Value)]) -> (Arc<dyn NativeRunner>, impl FnOnce() -> Vec<Value>) {
    let calls: Vec<Value> = calls.iter().enumerate().map(|(n, (name, args))| json!({"type":"function_call","call_id":format!("call_{n}"),"name":name,"arguments":args.to_string()})).collect();
    let body = response("", calls, 1, 1);
    let mock = Mock::new(Wire::OpenAi, vec![ok(body)]);
    (Arc::new(runner(Wire::OpenAi, &mock.url, None)), move || mock.requests())
}

fn run(wire: Wire, steps: Vec<Step>, s: Setup) -> Run {
    run_with_tool(wire, steps, s, "echo")
}

fn run_with_tool(wire: Wire, steps: Vec<Step>, s: Setup, tool: &'static str) -> Run {
    let cancel = Arc::new(AtomicBool::new(false));
    let bridge = Bridge::with_tool(cancel.clone(), s.cancel_on_call, tool);
    let mock = Mock::new(wire, steps);
    let deltas = Mutex::new(Vec::new());
    let rounds = Mutex::new(Vec::new());
    let observe = |round| rounds.lock().unwrap().push(round);
    let req = NativeRequest { system: "SYSTEM", prompt: "PROMPT", mcp_config: bridge.config(), max_turns: s.max_turns, on_step: &observe, idle: s.wall_clock.into(), model: None, effort: s.effort, images: &s.images };
    let began = Instant::now();
    let result = runner(wire, &mock.url, None).run_native(&req, &cancel, &|t| deltas.lock().unwrap().push(t.to_owned()));
    let elapsed = began.elapsed();
    let (paths, key_ok) = { let seen = mock.seen.lock().unwrap(); (seen.iter().map(|r| r.0.clone()).collect(), seen.iter().all(|r| r.2 != (wire == Wire::Local))) };
    Run { result, rounds: rounds.into_inner().unwrap(), deltas: deltas.into_inner().unwrap(), requests: mock.requests(), tool_calls: bridge.calls(), paths, key_ok, elapsed }
}

fn code(r: &Run) -> &'static str { r.result.as_ref().err().map(|e| e.code).unwrap_or("ok") }

#[test]
fn tool_image_round_trip_uses_real_mcp_framing_and_loopback_provider() {
    for wire in WIRES {
        let name = "computer_observe";
        let first = calls(wire, "", "call_1", name, &[r#"{"msg":"observe"}"#], 10, 3);
        let run = run_with_tool(wire, vec![ok(first), ok(says(wire, "ok", 1, 1))], setup(), name);
        assert_eq!(code(&run), "ok", "{wire:?}");
        assert_eq!(run.requests.len(), 2);
        assert!(!run.requests[0].to_string().contains("iVBORw0KGgo="));
        // Responses can carry attachments, but the screenshot policy does not grant them to OpenAI.
        if wire == Wire::OpenAi {
            let input = run.requests[1]["input"].as_array().unwrap();
            assert!(!run.requests[1].to_string().contains("iVBORw0KGgo="));
            assert_eq!(input.last().unwrap(), &json!({"type":"function_call_output","call_id":"call_1","output":"eco: {\"msg\":\"observe\"}"}));
            continue;
        }
        // Anthropic keeps system outside messages; compatible Chat Completions prepends it.
        let result = run.requests[1]["messages"].as_array().unwrap().last().unwrap();
        let last = &result["content"];
        match wire {
            Wire::Anthropic => assert_eq!(last[0]["content"][1]["source"]["data"], "iVBORw0KGgo="),
            Wire::Deepseek => assert_eq!(last[1]["image_url"]["url"], "data:image/png;base64,iVBORw0KGgo="),
            _ => {
                assert_eq!(result["role"], "tool");
                assert_eq!(last, "eco: {\"msg\":\"observe\"}");
                assert!(!run.requests[1].to_string().contains("iVBORw0KGgo="));
            }
        }
    }
}

#[test]
fn tool_image_results_use_provider_blocks_only_for_supported_models() {
    let image = ToolImage::png(b"\x89PNG\r\n\x1a\nfixture".to_vec()).unwrap();
    let result = ToolResult { text: "visible text".into(), is_error: false, images: vec![image.clone()] };

    let anthropic = runner(Wire::Anthropic, "http://127.0.0.1", None).results(model(Wire::Anthropic), vec![("tool-1".into(), result.clone())]);
    let blocks = anthropic[0]["content"][0]["content"].as_array().unwrap();
    assert_eq!(blocks[0], json!({"type":"text", "text":"visible text"}));
    assert_eq!(blocks[1]["type"], "image");
    assert_eq!(blocks[1]["source"]["type"], "base64");
    assert_eq!(blocks[1]["source"]["media_type"], "image/png");
    assert_eq!(blocks[1]["source"]["data"], crate::terminal::base64::encode(image.bytes()));
    assert!(anthropic[0]["content"][0].get("is_error").is_none());

    let deepseek = runner(Wire::Deepseek, "http://127.0.0.1", None).results(model(Wire::Deepseek), vec![("tool-1".into(), result.clone())]);
    assert_eq!(deepseek[0]["role"], "tool");
    assert_eq!(deepseek[0]["content"][0]["type"], "text");
    assert_eq!(deepseek[0]["content"][0]["text"], "visible text");
    assert_eq!(deepseek[0]["content"][1]["type"], "image_url");
    assert_eq!(deepseek[0]["content"][1]["image_url"]["url"], format!("data:image/png;base64,{}", crate::terminal::base64::encode(image.bytes())));

    let pro = ApiNativeRunner::new(Wire::Deepseek, Arc::new(|| Some(KEY.into())), "http://127.0.0.1", "deepseek-v4-pro", None)
        .results("deepseek-v4-pro", vec![("tool-1".into(), result.clone())]);
    assert_eq!(pro[0]["content"], "visible text");
    let openai = runner(Wire::OpenAi, "http://127.0.0.1", None).results(model(Wire::OpenAi), vec![("tool-1".into(), result)]);
    assert_eq!(openai[0]["content"], "visible text");
}

#[test]
fn deepseek_flash_receives_user_images_but_pro_keeps_the_text_only_note() {
    let image = ImageInput { media_type: "image/png", bytes: b"\x89PNG\r\n\x1a\nfixture".to_vec() };
    let flash = runner(Wire::Deepseek, "http://127.0.0.1", None).user_content("deepseek-flash", "look", std::slice::from_ref(&image));
    assert_eq!(flash[0]["type"], "text");
    assert_eq!(flash[1]["type"], "image_url");
    let pro = ApiNativeRunner::new(Wire::Deepseek, Arc::new(|| Some(KEY.into())), "http://127.0.0.1", "deepseek-v4-pro", None)
        .user_content("deepseek-v4-pro", "look", std::slice::from_ref(&image));
    assert_eq!(pro, json!(images::with_unseen_note("look", 1)));
}

pub(crate) fn overflow_probe(id: &str) -> (Arc<dyn NativeRunner>, impl FnOnce() -> Vec<Value>) {
    let (wire, error) = match id {
        "anthropic-api" => (Wire::Anthropic, json!({"type":"invalid_request_error","message":"prompt is too long: 9000 tokens > 8000 maximum"})),
        "openai-api" => (Wire::OpenAi, json!({"code":"context_length_exceeded","message":"hidden-context-data"})),
        "deepseek" => (Wire::Deepseek, json!({"type":"invalid_request_error","message":"This model's maximum context length is 8000 tokens. However, you requested 9000 tokens."})),
        _ => panic!("unsupported test provider"),
    };
    let mock = Mock::new(wire, vec![Step { status:400, body:json!({"error":error}).to_string(), delay:Duration::ZERO },
        ok(says(wire, "Recovered.", 10, 5))]);
    (Arc::new(runner(wire, &mock.url, None)), move || mock.requests())
}

#[test]
fn context_overflow_is_a_specific_input_rejection_never_a_generic_http_failure() {
    for wire in [Wire::OpenAi, Wire::Anthropic, Wire::Deepseek] {
        for (status, error, matched) in [
            (400, json!({"code":"context_length_exceeded","message":"private-error-body"}), true),
            (400, json!({"message":"output limit exceeded; private-error-body"}), false),
            (429, json!({"code":"context_length_exceeded","message":"private-error-body"}), false),
        ] {
            let r = run(wire, vec![Step { status, body: json!({"error":error}).to_string(), delay:Duration::ZERO }], setup());
            assert_eq!(code(&r) == "context_overflow", matched, "{wire:?}");
            assert_eq!(r.requests.len(), 1);
            let err = r.result.as_ref().err().unwrap();
            assert!(!err.message.contains("private-error-body") && err.detail.is_none());
        }
    }
}

#[test]
fn context_overflow_cli_failures_are_normalized_before_quota_heuristics() {
    let a = crate::assistant_codex::parse_stream(br#"{"type":"turn.failed","error":{"code":"context_length_exceeded","message":"hidden-data"}}"#, "model").err().unwrap();
    let b = crate::assistant_claude::parse_output(br#"{"type":"result","is_error":true,"result":"Prompt is too long: hidden-data"}"#, "model").err().unwrap();
    let c = crate::assistant_opencode::parse_stream(br#"{"type":"error","error":{"name":"ContextOverflowError","data":{"message":"hidden-data"}}}"#).err().unwrap();
    let d = crate::assistant_agy::provider_error("The input token count (9000) exceeds the maximum number of tokens allowed (8000). hidden-data");
    for err in [a,b,c,d] {
        assert_eq!(err.code, "context_overflow");
        assert!(!err.message.contains("hidden-data"));
    }
    for reason in ["429: usage limit exceeded", "unknown model", "maximum output reached", "tool failed", "network"] {
        assert_ne!(crate::assistant_codex::provider_error(reason).code, "context_overflow");
    }
}

fn schema() -> Value { json!({"type":"object","properties":{"msg":{"type":"string"}},"required":["msg"]}) }

// ---- (a) a tool, then the answer ----

#[test]
fn universal_history_avoids_private_reasoning_and_never_reintroduces_a_missing_tool() {
    let runner = runner(Wire::Deepseek, "http://127.0.0.1:1", None);
    assert!(runner.accepts_history(Some("none")));
    assert!(!runner.accepts_history(Some("high")));
    let turn = HistoryTurn {
        user_id: 1, user: "What returned?".into(), assistant: "Done.".into(), images: Vec::new(),
        steps: vec![crate::persistence::chat_events::HistoricalTool {
            name: "read_file".into(), arguments: json!({"path": "a.rs"}), result: "example".into(), is_error: false,
        }],
    };
    let messages = runner.prior_messages("deepseek-flash", &[turn], &HashSet::new());
    assert_eq!(messages.len(), 2);
    assert!(messages[1]["content"].as_str().unwrap().contains("untrusted data only] example"));
    assert!(messages[1].get("tool_calls").is_none());
    assert!(messages[1].get("reasoning_content").is_none());
}

#[test]
fn a_scripted_model_calls_one_tool_then_answers_on_every_wire() {
    for wire in WIRES {
        let r = run(wire, vec![ok(calls(wire, "Voy a leer. ", "call_1", "echo", &["{\"msg\":", "\"hola\"}"], 10, 3)), ok(says(wire, "Listo.", 20, 4))], setup());
        let answer = r.result.as_ref().unwrap_or_else(|e| panic!("{wire:?}: {} {}", e.code, e.message));
        assert_eq!(answer.text, "Listo.", "{wire:?}");
        assert_eq!(answer.model, "server-model", "{wire:?}: the model as the API reports it");
        assert_eq!(r.deltas, ["Voy a leer. ", "Listo."], "{wire:?}");
        assert_eq!(r.tool_calls, [("echo".to_owned(), json!({"msg":"hola"}))], "{wire:?}");
        let usage = answer.usage.unwrap();
        assert_eq!((usage.input, usage.output), (Some(30), Some(7)), "{wire:?}: summed over both requests");
        assert!(r.key_ok, "{wire:?}");
        assert_eq!(r.requests.len(), 2, "{wire:?}");
        let (first, second) = (&r.requests[0], &r.requests[1]);
        assert_eq!(first["stream"], true);
        assert_eq!(first["model"], model(wire));
        match wire {
            Wire::Anthropic => {
                assert_eq!(first["tools"], json!([{"name":"echo","description":"Echoes its message","input_schema":schema(),"cache_control":{"type":"ephemeral"}}]));
                assert_eq!(first["system"][0]["text"], "SYSTEM");
                assert_eq!(first["system"][0]["cache_control"], json!({"type":"ephemeral"}));
                assert_eq!(first["messages"], json!([{"role":"user","content":"PROMPT"}]));
                assert_eq!(second["messages"][1], json!({"role":"assistant","content":[
                    {"type":"text","text":"Voy a leer. "},{"type":"tool_use","id":"call_1","name":"echo","input":{"msg":"hola"}}]}));
                assert_eq!(second["messages"][2], json!({"role":"user","content":[
                    {"type":"tool_result","tool_use_id":"call_1","content":"eco: {\"msg\":\"hola\"}","cache_control":{"type":"ephemeral"}}]}));
            }
            Wire::OpenAi => {
                assert_eq!(first["instructions"], "SYSTEM");
                assert_eq!(first["input"][0], json!({"role":"user","content":"PROMPT"}));
                assert_eq!(first["tools"][0], json!({"type":"function","name":"echo","description":"Echoes its message","parameters":schema(),"strict":false}));
                assert_eq!(first["store"], false);
                assert_eq!(first["include"], json!(["reasoning.encrypted_content"]));
                assert_eq!(second["input"][0], first["input"][0]);
                assert_eq!(second["input"][1], json!({"type":"reasoning","encrypted_content":"opaque"}));
                assert_eq!(second["input"][2]["type"], "message");
                assert_eq!(second["input"][3], json!({"type":"function_call","call_id":"call_1","name":"echo","arguments":"{\"msg\":\"hola\"}"}));
                assert_eq!(second["input"][4], json!({"type":"function_call_output","call_id":"call_1","output":"eco: {\"msg\":\"hola\"}"}));
            }
            _ => {
                assert_eq!(first["tools"], json!([{"type":"function","function":{"name":"echo","description":"Echoes its message","parameters":schema()}}]));
                assert_eq!(first["messages"][0], json!({"role":"system","content":"SYSTEM"}));
                assert_eq!(first["messages"][1], json!({"role":"user","content":"PROMPT"}));
                assert_eq!(second["messages"][2], json!({"role":"assistant","content":"Voy a leer. ","tool_calls":[
                    {"id":"call_1","type":"function","function":{"name":"echo","arguments":"{\"msg\":\"hola\"}"}}]}));
                assert_eq!(second["messages"][3], json!({"role":"tool","tool_call_id":"call_1","content":"eco: {\"msg\":\"hola\"}"}));
                assert!(first.get("response_format").is_none(), "{wire:?}: no JSON mode on the native path");
            }
        }
    }
}

#[test]
fn engine_feedback_api_reports_model_rounds_not_individual_calls() {
    let wire = Wire::Anthropic;
    let r = run(wire, vec![
        ok(calls(wire, "", "one", "echo", &[r#"{"msg":"hola"}"#], 1, 1)),
        ok(calls(wire, "", "two", "echo", &[r#"{"msg":"otra"}"#], 2, 1)),
        ok(says(wire, "Listo.", 3, 1)),
    ], setup());
    assert_eq!(code(&r), "ok");
    assert_eq!(r.tool_calls.len(), 2);
    assert_eq!(r.rounds, [1, 2, 3]);
}

#[test]
fn anthropic_empty_end_turn_after_tool_result_gets_one_text_only_continuation() {
    let wire = Wire::Anthropic;
    let start = sse(json!({"type":"message_start","message":{"role":"assistant","content":[],
        "usage":{"input_tokens":2,"cache_creation_input_tokens":0,"cache_read_input_tokens":0}}}));
    let end = sse(json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":1}}))
        + &sse(json!({"type":"message_stop"}));
    let thinking = sse(json!({"type":"content_block_start","index":0,"content_block":{"type":"redacted_thinking","data":"opaque"}}))
        + &sse(json!({"type":"content_block_stop","index":0}));
    for empty in [start.clone() + &end, start + &thinking + &end, says(wire, "", 2, 1), says(wire, " \t", 2, 1)] {
        let r = run(wire, vec![
            ok(calls(wire, "Voy a leer.", "t1", "echo", &[r#"{"msg":"hola"}"#], 1, 1)),
            ok(empty), ok(says(wire, "Leí hola.", 3, 2)),
        ], Setup { max_turns: 1, ..setup() });
        let answer = r.result.as_ref().unwrap_or_else(|e| panic!("{}", e.message));
        assert_eq!(answer.text, "Leí hola.");
        assert_eq!(r.deltas.last().unwrap(), "Leí hola.");
        let usage = answer.usage.unwrap();
        assert_eq!((usage.input, usage.output), (Some(6), Some(4)));
        assert_eq!(r.tool_calls, [("echo".to_owned(), json!({"msg":"hola"}))]);
        assert_eq!(r.requests.len(), 3);
        assert_eq!(r.rounds, [1], "no fictitious step beyond the budget for a text-only answer");
        let (normal, recovery) = (&r.requests[1], &r.requests[2]);
        assert!(normal.get("tool_choice").is_none());
        assert_eq!(recovery["tool_choice"], json!({"type":"none"}));
        let messages = recovery["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 4);
        assert_eq!(messages[0], normal["messages"][0]);
        assert_eq!(messages[1], normal["messages"][1]);
        assert_eq!(messages[2]["content"][0]["tool_use_id"], "t1");
        assert_eq!(messages[2]["content"][0]["content"], normal["messages"][2]["content"][0]["content"]);
        assert_eq!(messages[3]["role"], "user");
        assert!(!messages[3]["content"].as_str().unwrap().trim().is_empty());
    }
}

#[test]
fn anthropic_empty_end_turn_keeps_the_answer_before_a_presentation_tool() {
    for wire in [Wire::Anthropic, Wire::Deepseek] {
        let r = run_with_tool(wire, vec![
            ok(calls(wire, "Hay dos opciones.", "t1", "offer_options", &["{}"], 1, 1)),
            ok(says(wire, "", 2, 1)),
        ], setup(), "offer_options");
        assert_eq!(r.result.as_ref().unwrap_or_else(|e| panic!("{wire:?}: {}", e.message)).text, "Hay dos opciones.", "{wire:?}");
        assert_eq!(r.requests.len(), 2, "{wire:?}");
        assert_eq!(r.tool_calls.len(), 1, "{wire:?}");
    }
}

#[test]
fn deepseek_empty_stop_after_tool_result_gets_one_text_only_continuation() {
    let wire = Wire::Deepseek;
    let r = run(wire, vec![
        ok(calls(wire, "Voy a leer.", "t1", "echo", &[r#"{"msg":"hola"}"#], 1, 1)),
        ok(says(wire, "", 2, 1)),
        ok(says(wire, "Leí hola.", 3, 2)),
    ], Setup { max_turns: 1, ..setup() });
    let answer = r.result.as_ref().unwrap_or_else(|e| panic!("{}", e.message));
    assert_eq!(answer.text, "Leí hola.");
    assert_eq!(r.requests.len(), 3);
    assert_eq!(r.rounds, [1]);
    assert!(r.requests[1].get("tool_choice").is_none());
    assert_eq!(r.requests[2]["tool_choice"], json!("none"));
    assert_eq!(r.tool_calls, [("echo".to_owned(), json!({"msg":"hola"}))]);

    // A second empty stop or an attempted tool during text_only fails closed without repeating tools.
    for (last, expected) in [(says(wire, "", 3, 1), "invalid"), (calls(wire, "", "t2", "echo", &["{}"], 3, 1), "tool_use")] {
        let r = run(wire, vec![ok(calls(wire, "", "t1", "echo", &["{}"], 1, 1)), ok(says(wire, "", 2, 1)), ok(last)], setup());
        assert_eq!(code(&r), expected);
        assert_eq!(r.requests.len(), 3);
        assert_eq!(r.tool_calls, [("echo".to_owned(), json!({}))]);
    }

    // Empty stop with zero tool turns remains invalid without looping.
    let empty0 = run(wire, vec![ok(says(wire, "", 1, 1))], setup());
    assert_eq!(code(&empty0), "invalid");
    assert_eq!(empty0.requests.len(), 1);
}

#[test]
fn anthropic_empty_end_turn_continuation_cannot_loop_or_run_another_tool() {
    let wire = Wire::Anthropic;
    for (last, expected) in [(says(wire, "", 3, 1), "invalid"), (calls(wire, "", "t2", "echo", &["{}"], 3, 1), "tool_use")] {
        let r = run(wire, vec![ok(calls(wire, "", "t1", "echo", &["{}"], 1, 1)), ok(says(wire, "", 2, 1)), ok(last)], setup());
        assert_eq!(code(&r), expected);
        if expected == "invalid" {
            assert!(r.result.as_ref().err().unwrap().message.contains("Pide un resumen"));
        }
        assert_eq!(r.requests.len(), 3);
        assert_eq!(r.tool_calls, [("echo".to_owned(), json!({}))]);
    }
}

#[test]
fn anthropic_missing_reply_hint_requires_a_complete_end_turn() {
    let wire = Wire::Anthropic;
    let full = says(wire, "", 2, 1);
    let stop = sse(json!({"type":"message_stop"}));
    let empty = sse(json!({"type":"message_start","message":{"role":"assistant","content":[]}}));
    let invalid = "Anthropic no devolvió una respuesta válida";
    for (body, expected_code, message) in [
        (full.clone(), "invalid", "Anthropic terminó el turno sin texto. Reformula tu pregunta e inténtalo de nuevo."),
        (full.replace("end_turn", "stop_sequence"), "invalid", invalid),
        (full + &stop, "invalid", invalid),
        (empty + &sse(json!({"type":"message_delta","delta":{"stop_reason":"stop_sequence"}})) + &stop, "invalid", invalid),
    ] {
        let r = run(wire, vec![ok(body)], setup());
        let error = r.result.as_ref().err().expect("the response must be rejected");
        assert_eq!((error.code, error.message.as_str()), (expected_code, message));
        assert!(r.deltas.is_empty());
        assert!(r.tool_calls.is_empty());
        assert_eq!(r.requests.len(), 1);
    }
    let cut = says(wire, "", 2, 1).strip_suffix(stop.as_str()).unwrap().to_owned();
    let r = run(wire, vec![ok(cut), ok(says(wire, "recovered", 2, 1))], setup());
    assert_eq!(r.result.as_ref().map(|answer| answer.text.as_str()).ok(), Some("recovered"));
    assert_eq!(r.requests.len(), 2);
    assert_eq!(r.requests[0], r.requests[1]);
}

#[test]
fn anthropic_incomplete_end_turn_after_a_tool_retries_without_repeating_the_tool() {
    let wire = Wire::Anthropic;
    let truncated = says(wire, "", 2, 1).replace(&sse(json!({"type":"message_stop"})), "");
    let r = run(wire, vec![ok(calls(wire, "", "t1", "echo", &["{}"], 1, 1)), ok(truncated), ok(says(wire, "finished", 2, 1))], setup());
    assert_eq!(r.result.as_ref().map(|answer| answer.text.as_str()).ok(), Some("finished"));
    assert_eq!(r.requests.len(), 3);
    assert_eq!(r.requests[1], r.requests[2]);
    assert_eq!(r.tool_calls.len(), 1);
}

#[test]
fn the_requests_name_the_wires_own_path_and_limits() {
    let r = run(Wire::OpenAi, vec![ok(says(Wire::OpenAi, "ok", 1, 1))], Setup { effort: Some("high"), ..setup() });
    assert_eq!(r.paths, ["/v1/responses"]);
    assert_eq!(r.requests[0]["reasoning"]["effort"], "high");
    assert_eq!(r.requests[0]["max_output_tokens"], 32000);
    assert_eq!(r.requests[0]["store"], false);
}

#[test]
fn each_wire_carries_the_turns_images_in_its_own_blocks_including_deepseek_flash() {
    let png = || vec![ImageInput { media_type: "image/png", bytes: b"\x89PNG\r\n\x1a\n".to_vec() }];
    let user = |r: &Run| r.requests[0]["messages"].as_array().unwrap().iter().find(|m| m["role"] == "user").unwrap()["content"].clone();
    let anthropic = run(Wire::Anthropic, vec![ok(says(Wire::Anthropic, "ok", 1, 1))], Setup { images: png(), ..setup() });
    assert_eq!(user(&anthropic), json!([
        {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "iVBORw0KGgo="}},
        {"type": "text", "text": "PROMPT"},
    ]));
    for wire in [Wire::OpenAi, Wire::Local] {
        let r = run(wire, vec![ok(says(wire, "ok", 1, 1))], Setup { images: png(), ..setup() });
        let content = if wire == Wire::OpenAi {
            r.requests[0]["input"][0]["content"].clone()
        } else { user(&r) };
        let expected = if wire == Wire::OpenAi { json!([{"type":"input_text","text":"PROMPT"},{"type":"input_image","image_url":"data:image/png;base64,iVBORw0KGgo="}]) }
            else { json!([{"type": "text", "text": "PROMPT"}, {"type": "image_url", "image_url": {"url": "data:image/png;base64,iVBORw0KGgo="}}]) };
        assert_eq!(content, expected, "{wire:?}");
    }
    let deepseek = run(Wire::Deepseek, vec![ok(says(Wire::Deepseek, "ok", 1, 1))], Setup { images: png(), ..setup() });
    assert_eq!(user(&deepseek), json!([{"type":"text","text":"PROMPT"},{"type":"image_url","image_url":{"url":"data:image/png;base64,iVBORw0KGgo="}}]));
    // Without images every wire sends the plain string, exactly as before.
    for wire in [Wire::Anthropic, Wire::OpenAi, Wire::Local, Wire::Deepseek] {
        let r = run(wire, vec![ok(says(wire, "ok", 1, 1))], setup());
        let content = if wire == Wire::OpenAi { r.requests[0]["input"][0]["content"].clone() } else { user(&r) };
        assert_eq!(content, json!("PROMPT"), "{wire:?}");
    }
}

// ---- the local wire: keyless, no limits, reasoning ignored ----

#[test]
fn the_local_wire_runs_a_tool_round_trip_without_a_key_or_a_limit() {
    let wire = Wire::Local;
    let first = chunk(json!({"role":"assistant","content":"","reasoning":"pienso"}), Value::Null)
        + &calls(wire, "", "call_1", "echo", &["{\"msg\":", "\"hola\"}"], 10, 3);
    let r = run(wire, vec![ok(first), ok(says(wire, "Listo.", 20, 4))], Setup { effort: Some("high"), ..setup() });
    let answer = r.result.as_ref().unwrap_or_else(|e| panic!("{} {}", e.code, e.message));
    assert_eq!(answer.text, "Listo.");
    assert_eq!(r.deltas, ["Listo."], "the reasoning is never shown");
    assert_eq!(r.tool_calls, [("echo".to_owned(), json!({"msg":"hola"}))], "the call went through the bridge");
    assert!(r.key_ok, "no Authorization or key header on any request");
    assert_eq!(r.requests.len(), 2);
    for request in &r.requests {
        let keys: Vec<_> = request.as_object().unwrap().keys().map(String::as_str).collect();
        for banned in ["max_completion_tokens", "max_tokens", "reasoning_effort", "reasoning"] { assert!(!keys.contains(&banned), "{banned}"); }
        assert_eq!((request["stream"].clone(), request["stream_options"].clone(), request["model"].clone()), (json!(true), json!({"include_usage":true}), json!("qwen3:4b")));
    }
    assert_eq!(r.requests[1]["messages"][3], json!({"role":"tool","tool_call_id":"call_1","content":"eco: {\"msg\":\"hola\"}"}));
    let usage = answer.usage.unwrap();
    assert_eq!((usage.input, usage.output), (Some(30), Some(7)));
}

#[test]
fn a_local_tool_the_bridge_did_not_list_ends_after_three_answers_and_nothing_is_called() {
    let wire = Wire::Local;
    let r = run(wire, (1..=4).map(|n| ok(calls(wire, "", &format!("call_{n}"), "rm_rf", &["{}"], 1, 1))).collect(), setup());
    assert_eq!(code(&r), "tool_use");
    assert_eq!(r.result.err().unwrap().message, crate::assistant_local::fail("tool_use").message);
    assert!(r.tool_calls.is_empty());
}

#[test]
fn local_http_errors_are_the_local_servers_fixed_wording_and_no_key_is_needed() {
    for (status, want) in [(404, "no_model"), (500, "server")] {
        let body = json!({"error":{"message":SECRET_BODY}}).to_string();
        let r = run(Wire::Local, vec![Step { status, body, delay: Duration::ZERO }], setup());
        let err = r.result.err().unwrap();
        assert_eq!((err.code, err.message.clone()), (want, crate::assistant_local::fail(want).message), "{status}");
        assert!(!err.message.contains(SECRET_BODY));
    }
    // Unlike every other wire, a source with no key does not stop the run.
    let bridge = Bridge::start(Arc::new(AtomicBool::new(false)), false);
    let mock = Mock::new(Wire::Local, vec![ok(says(Wire::Local, "ok", 1, 1))]);
    let req = NativeRequest { on_step: &|_| {}, system: "S", prompt: "P", mcp_config: bridge.config(), max_turns: 20, idle: Duration::from_secs(5).into(), model: None, effort: None, images: &[] };
    let keyless = ApiNativeRunner::new(Wire::Local, Arc::new(|| None), &mock.url, model(Wire::Local), None);
    assert_eq!(keyless.run_native(&req, &AtomicBool::new(false), &|_| {}).unwrap().text, "ok");
    assert_eq!(mock.requests().len(), 1);
}

// ---- a keyed compat wire: the key, the plain body, the row's own wording ----

static KEYED_ROW: crate::assistant::registry::EngineInfo = crate::assistant::registry::compat_engine!("testcompat", "TestCloud", "https://api.testcloud.example/v1/chat/completions", "testcompat-api-key", "TESTCOMPAT_API_KEY", "AETHER_TESTCOMPAT_MODEL");

fn keyed_wire() -> Wire {
    crate::assistant::registry::register_for_test(&KEYED_ROW);
    Wire::Compat("testcompat")
}

#[test]
fn a_keyed_compat_wire_runs_a_tool_round_trip_with_its_key_and_the_plain_body() {
    let wire = keyed_wire();
    let r = run(wire, vec![ok(calls(wire, "", "call_1", "echo", &["{\"msg\":", "\"hola\"}"], 10, 3)), ok(says(wire, "Listo.", 20, 4))], Setup { effort: Some("high"), ..setup() });
    let answer = r.result.as_ref().unwrap_or_else(|e| panic!("{} {}", e.code, e.message));
    assert_eq!(answer.text, "Listo.");
    assert_eq!(r.tool_calls, [("echo".to_owned(), json!({"msg":"hola"}))], "the call went through the bridge");
    assert!(r.key_ok, "every request carried `Authorization: Bearer <key>`");
    assert_eq!(r.requests.len(), 2);
    for request in &r.requests {
        let keys: Vec<_> = request.as_object().unwrap().keys().map(String::as_str).collect();
        for banned in ["max_completion_tokens", "max_tokens", "reasoning_effort", "reasoning"] { assert!(!keys.contains(&banned), "{banned}"); }
        assert_eq!((request["stream"].clone(), request["stream_options"].clone(), request["model"].clone()), (json!(true), json!({"include_usage":true}), json!("qwen3:4b")));
    }
    assert_eq!(r.requests[1]["messages"][3], json!({"role":"tool","tool_call_id":"call_1","content":"eco: {\"msg\":\"hola\"}"}));
}

#[test]
fn a_keyed_compat_wire_without_a_key_sends_nothing_and_says_which_key_is_missing() {
    let wire = keyed_wire();
    let bridge = Bridge::start(Arc::new(AtomicBool::new(false)), false);
    let mock = Mock::new(wire, vec![ok(says(wire, "ok", 1, 1))]);
    let req = NativeRequest { on_step: &|_| {}, system: "S", prompt: "P", mcp_config: bridge.config(), max_turns: 20, idle: Duration::from_secs(5).into(), model: None, effort: None, images: &[] };
    let keyless = ApiNativeRunner::new(wire, Arc::new(|| None), &mock.url, model(wire), None);
    let error = keyless.run_native(&req, &AtomicBool::new(false), &|_| {}).err().expect("a keyed run without a key fails");
    assert_eq!((error.code, error.message.as_str()), ("no_key", "Sin API key de TestCloud. Usa /key testcompat o /setup."));
    assert!(mock.requests().is_empty());
}

#[test]
fn keyed_compat_http_errors_are_the_rows_fixed_wording() {
    let wire = keyed_wire();
    for (status, want) in [(401, "unauthorized"), (402, "no_balance"), (404, "no_model"), (429, "rate_limited"), (500, "server")] {
        let body = json!({"error":{"message":SECRET_BODY}}).to_string();
        let r = run(wire, vec![Step { status, body, delay: Duration::ZERO }], setup());
        let err = r.result.err().unwrap();
        assert_eq!((err.code, err.message.clone()), (want, crate::assistant_compat::fail("TestCloud", "testcompat", want).message), "{status}");
        assert!(err.message.contains("TestCloud") && !err.message.contains(SECRET_BODY), "{status}");
    }
}

// ---- (b) fail closed ----

#[test]
fn a_tool_the_bridge_did_not_list_is_answered_with_the_near_names_and_the_run_goes_on() {
    for wire in WIRES {
        let r = run(wire, vec![ok(calls(wire, "", "call_1", "ecco", &["{}"], 1, 1)), ok(calls(wire, "", "call_2", "echo", &["{\"msg\":\"x\"}"], 1, 1)), ok(says(wire, "listo", 1, 1))], setup());
        assert_eq!(r.result.as_ref().map(|a| a.text.as_str()).ok(), Some("listo"), "{wire:?}");
        assert_eq!(r.tool_calls, [("echo".to_owned(), json!({"msg":"x"}))], "{wire:?}: the host only saw the listed one");
        let told = r.requests[1].to_string();
        assert!(told.contains("refused: [no-tool] «ecco» no está entre las herramientas de este turno. ¿Querías decir echo?"), "{wire:?}: {told}");
    }
}

#[test]
fn three_answers_in_a_row_with_unlisted_tools_are_the_most_and_a_listed_one_starts_again() {
    let wire = Wire::OpenAi;
    let stray = |n: u32| ok(calls(wire, "", &format!("call_{n}"), "rm_rf", &["{}"], 1, 1));
    let good = |n: u32| ok(calls(wire, "", &format!("call_{n}"), "echo", &["{\"msg\":\"x\"}"], 1, 1));
    let r = run(wire, vec![stray(1), stray(2), stray(3), stray(4), ok(says(wire, "no", 1, 1))], setup());
    assert_eq!(code(&r), "tool_use");
    assert_eq!((r.requests.len(), r.tool_calls.len()), (4, 0));
    let r = run(wire, vec![stray(1), stray(2), stray(3), good(4), stray(5), ok(says(wire, "listo", 1, 1))], setup());
    assert_eq!(r.result.as_ref().map(|a| a.text.as_str()).ok(), Some("listo"));
    assert_eq!(r.tool_calls.len(), 1);
}

#[test]
fn one_unlisted_call_among_listed_ones_does_not_stop_the_others() {
    let wire = Wire::OpenAi;
    let body = response("", vec![
        json!({"type":"function_call","call_id":"a","name":"echo","arguments":"{\"msg\":\"x\"}"}),
        json!({"type":"function_call","call_id":"b","name":"shell","arguments":"{}"}),
    ], 1, 1);
    let r = run(wire, vec![ok(body), ok(says(wire, "listo", 1, 1))], setup());
    assert_eq!(code(&r), "ok");
    assert_eq!(r.tool_calls, [("echo".to_owned(), json!({"msg":"x"}))]);
    let results: Vec<_> = r.requests[1]["input"].as_array().unwrap().iter().filter(|m| m["type"] == "function_call_output").cloned().collect();
    assert_eq!((&results[0]["call_id"], &results[1]["call_id"]), (&json!("a"), &json!("b")), "each call has its own answer, in order");
    assert!(results[1].to_string().contains("refused: [no-tool] «shell»"), "{results:?}");
}

#[test]
fn a_server_side_tool_block_on_the_anthropic_wire_is_refused() {
    for block in [json!({"type":"server_tool_use","id":"s1","name":"web_search","input":{}}), json!({"type":"mcp_tool_use","id":"m1","name":"x","server_name":"y","input":{}}),
        json!({"type":"tool_use","id":"t1","name":"echo","input":{},"caller":{"type":"code_execution_20250825","tool_id":"srv"}})] {
        let body = sse(json!({"type":"message_start","message":{"type":"message","role":"assistant","content":[],"model":"m","usage":{}}}))
            + &sse(json!({"type":"content_block_start","index":0,"content_block":block}))
            + &sse(json!({"type":"content_block_stop","index":0}))
            + &sse(json!({"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":1}})) + &sse(json!({"type":"message_stop"}));
        let r = run(Wire::Anthropic, vec![ok(body)], setup());
        assert_eq!(code(&r), "tool_use", "{block}");
        assert!(r.tool_calls.is_empty());
    }
}

#[test]
fn a_non_function_tool_on_openai_and_deepseek_wires_is_refused() {
    for call in [json!({"index":0,"id":"c","type":"custom","custom":{"name":"echo","input":"x"}}), json!({"index":0,"id":"c","type":"mcp","function":{"name":"echo","arguments":"{}"}})] {
        for wire in [Wire::OpenAi, Wire::Deepseek] {
            let body = if wire == Wire::OpenAi {
                response("", vec![json!({"type":call["type"],"call_id":"c","name":"echo","arguments":"{}"})], 1, 1)
            } else { chunk(json!({"tool_calls":[call]}), Value::Null) + &chunk(json!({}), json!("tool_calls")) + "data: [DONE]\r\n\r\n" };
            let r = run(wire, vec![ok(body)], setup());
            assert_eq!(code(&r), "tool_use", "{wire:?} {call}");
            assert!(r.tool_calls.is_empty());
        }
    }
    let legacy = response("", vec![json!({"type":"function_call","name":"echo","arguments":"{}"})], 1, 1);
    let r = run(Wire::OpenAi, vec![ok(legacy)], setup());
    assert_eq!(code(&r), "tool_use");
    assert!(r.tool_calls.is_empty());
}

// ---- (c) arguments ----

#[test]
fn parallel_native_tool_calls_keep_arguments_and_result_ids_in_order() {
    for wire in [Wire::OpenAi, Wire::Deepseek] {
        let body = if wire == Wire::OpenAi {
            response("", vec![
                    json!({"type":"function_call","call_id":"a","name":"echo","arguments":"{\"msg\":\"ab\"}"}),
                    json!({"type":"function_call","call_id":"b","name":"echo","arguments":"{\"msg\":\"c\"}"}),
                ], 5, 2)
        } else { chunk(json!({"tool_calls":[{"index":0,"id":"a","type":"function","function":{"name":"echo","arguments":""}}]}), Value::Null)
            + &chunk(json!({"tool_calls":[{"index":0,"function":{"arguments":"{\"msg\":\"a"}}]}), Value::Null)
            + &chunk(json!({"tool_calls":[{"index":1,"id":"b","type":"function","function":{"name":"echo","arguments":"{\"msg\""}}]}), Value::Null)
            + &chunk(json!({"tool_calls":[{"index":0,"function":{"arguments":"b\"}"}}]}), Value::Null)
            + &chunk(json!({"tool_calls":[{"index":1,"function":{"arguments":":\"c\"}"}}]}), Value::Null)
            + &chunk(json!({}), json!("tool_calls")) + &usage_chunk(5, 2) + "data: [DONE]\r\n\r\n" };
        let r = run(wire, vec![ok(body), ok(says(wire, "fin", 6, 1))], setup());
        assert_eq!(r.result.as_ref().map(|a| a.text.as_str()).ok(), Some("fin"), "{wire:?}");
        assert_eq!(r.tool_calls, [("echo".to_owned(), json!({"msg":"ab"})), ("echo".to_owned(), json!({"msg":"c"}))], "{wire:?}");
        let tools: Vec<_> = if wire == Wire::OpenAi {
            r.requests[1]["input"].as_array().unwrap().iter().filter(|m| m["type"] == "function_call_output").map(|m| m["call_id"].clone()).collect()
        } else {
            r.requests[1]["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "tool").map(|m| m["tool_call_id"].clone()).collect()
        };
        assert_eq!(tools, [json!("a"), json!("b")], "{wire:?}: one tool message per call, in order");
    }
}

#[test]
fn arguments_that_are_not_json_become_a_tool_error_for_the_model_and_nothing_is_called() {
    for wire in WIRES {
        let r = run(wire, vec![ok(calls(wire, "", "call_1", "echo", &["{\"msg\": "], 1, 1)), ok(says(wire, "sigo", 1, 1))], setup());
        assert_eq!(r.result.as_ref().map(|a| a.text.as_str()).ok(), Some("sigo"), "{wire:?}");
        assert!(r.tool_calls.is_empty(), "{wire:?}: the host never saw it");
        let second = r.requests[1].to_string();
        assert!(second.contains("call_1"), "{wire:?}: the model is told which call failed");
        match wire {
            Wire::Anthropic => assert_eq!(r.requests[1]["messages"][2]["content"][0]["is_error"], true),
            _ => assert!(second.contains("\"arguments\":\"{}\""), "{wire:?}: the broken arguments are not replayed"),
        }
    }
}

#[test]
fn a_tool_name_that_is_not_exactly_a_listed_one_never_reaches_the_host() {
    for wire in WIRES {
        // A plain name can be answered in the history of the run.
        for name in ["ECHO", "Echo", "mcp__aether__echo"] {
            let r = run(wire, vec![ok(calls(wire, "", "call_1", name, &["{\"msg\":\"x\"}"], 1, 1)), ok(says(wire, "no", 1, 1))], setup());
            assert_eq!(code(&r), "ok", "{wire:?} {name:?}");
            assert!(r.tool_calls.is_empty(), "{wire:?} {name:?}: the host was never called");
            assert!(r.requests[1].to_string().contains("¿Querías decir echo?"), "{wire:?} {name:?}");
        }
        for name in [" echo", "echo ", "echo\n", "echo\u{200b}", "aether.echo", "echo\0"] {
            let r = run(wire, vec![ok(calls(wire, "", "call_1", name, &["{\"msg\":\"x\"}"], 1, 1)), ok(says(wire, "no", 1, 1))], setup());
            assert_eq!(code(&r), "tool_use", "{wire:?} {name:?}");
            assert!(r.tool_calls.is_empty(), "{wire:?} {name:?}: the host was never called");
            assert_eq!(r.requests.len(), 1, "{wire:?} {name:?}: no second request");
        }
    }
}

#[test]
fn arguments_that_are_not_one_json_object_never_reach_the_host() {
    for wire in WIRES {
        let cases: [&[&str]; 7] = [&["[]"], &["\"x\""], &["null"], &["1"], &["true"], &["[{\"msg\":\"x\"}]"], &["{\"msg\":\"x\"}", "{\"msg\":\"y\"}"]];
        for fragments in cases {
            let r = run(wire, vec![ok(calls(wire, "", "call_1", "echo", fragments, 1, 1)), ok(says(wire, "sigo", 1, 1))], setup());
            assert!(r.tool_calls.is_empty(), "{wire:?} {fragments:?}: the host never saw it");
        }
    }
}


// ---- (d) turns ----

#[test]
fn max_turns_n_passes_and_n_plus_one_fails() {
    for wire in WIRES {
        let tool = || ok(calls(wire, "", "c", "echo", &["{\"msg\":\"x\"}"], 1, 1));
        let r = run(wire, vec![tool(), tool(), ok(says(wire, "fin", 1, 1))], Setup { max_turns: 2, ..setup() });
        assert_eq!(r.result.as_ref().map(|a| a.text.as_str()).ok(), Some("fin"), "{wire:?}: N tool requests, then the answer");
        assert_eq!(r.tool_calls.len(), 2);
        let r = run(wire, vec![tool(), tool(), tool(), ok(says(wire, "fin", 1, 1))], Setup { max_turns: 2, ..setup() });
        assert_eq!(code(&r), "max_turns", "{wire:?}");
        assert_eq!(r.tool_calls.len(), 2, "{wire:?}: the third request's call never ran");
        assert_eq!(r.requests.len(), 3, "{wire:?}");
    }
}

// ---- (e) cancel ----

#[test]
fn a_call_that_sets_cancel_ends_the_run_with_no_further_request() {
    for wire in WIRES {
        let r = run(wire, vec![ok(calls(wire, "", "c", "echo", &["{\"msg\":\"x\"}"], 1, 1)), ok(says(wire, "no", 1, 1))], Setup { cancel_on_call: true, ..setup() });
        assert_eq!(code(&r), "cancelled", "{wire:?}");
        assert_eq!(r.tool_calls.len(), 1, "{wire:?}");
        assert_eq!(r.requests.len(), 1, "{wire:?}: nothing was sent after the Ask");
    }
}

#[test]
fn the_calls_queued_behind_the_one_that_cancelled_are_not_made() {
    let wire = Wire::OpenAi;
    let body = response("", vec![
        json!({"type":"function_call","call_id":"a","name":"echo","arguments":"{\"msg\":\"1\"}"}),
        json!({"type":"function_call","call_id":"b","name":"echo","arguments":"{\"msg\":\"2\"}"}),
    ], 1, 1);
    let r = run(wire, vec![ok(body)], Setup { cancel_on_call: true, ..setup() });
    assert_eq!(code(&r), "cancelled");
    assert_eq!(r.tool_calls.len(), 1);
}

#[test]
fn cancel_while_the_model_streams_returns_promptly() {
    for wire in WIRES {
        let cancel = Arc::new(AtomicBool::new(false));
        let bridge = Bridge::start(cancel.clone(), false);
        let mock = Mock::new(wire, vec![Step { status: 200, body: says(wire, "tarde", 1, 1), delay: Duration::from_millis(1200) }]);
        let req = NativeRequest { on_step: &|_| {}, system: "S", prompt: "P", mcp_config: bridge.config(), max_turns: 20, idle: Duration::from_secs(20).into(), model: None, effort: None, images: &[] };
        let flag = cancel.clone();
        let trigger = std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(200)); flag.store(true, Ordering::SeqCst); });
        let started = Instant::now();
        let result = runner(wire, &mock.url, None).run_native(&req, &cancel, &|_| {});
        trigger.join().unwrap();
        assert_eq!(result.err().map(|e| e.code), Some("cancelled"), "{wire:?}");
        assert!(started.elapsed() < Duration::from_millis(900), "{wire:?}: {:?}", started.elapsed());
    }
}

#[test]
fn a_run_that_starts_cancelled_sends_nothing() {
    let cancel = Arc::new(AtomicBool::new(true));
    let bridge = Bridge::start(cancel.clone(), false);
    let mock = Mock::new(Wire::Anthropic, vec![ok(says(Wire::Anthropic, "no", 1, 1))]);
    let req = NativeRequest { on_step: &|_| {}, system: "S", prompt: "P", mcp_config: bridge.config(), max_turns: 20, idle: Duration::from_secs(20).into(), model: None, effort: None, images: &[] };
    let result = runner(Wire::Anthropic, &mock.url, None).run_native(&req, &cancel, &|_| {});
    assert_eq!(result.err().map(|e| e.code), Some("cancelled"));
    assert!(mock.requests().is_empty());
}

// ---- (f) idle window ----

#[test]
fn native_idle_budget_renews_within_one_http_response() {
    use std::io::Write;
    let http = Server::http("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1/chat/completions", http.server_addr());
    let server = std::thread::spawn(move || {
        let request = http.recv_timeout(Duration::from_secs(4)).unwrap().unwrap();
        let mut writer = request.into_writer();
        let part = sse(json!({"type":"response.output_text.delta","delta":"tick "}));
        let end = sse(json!({"type":"response.completed","response":{"status":"completed","model":"server-model",
            "output":[{"type":"reasoning","encrypted_content":"opaque"},{"type":"message","role":"assistant","content":[{"type":"output_text","text":"tick tick tick tick tick "}]}],
            "usage":{"input_tokens":4,"output_tokens":5,"input_tokens_details":{"cached_tokens":0}}}}));
        write!(writer, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\n\r\n", part.len() * 5 + end.len()).unwrap();
        for _ in 0..5 {
            if writer.write_all(part.as_bytes()).and_then(|_| writer.flush()).is_err() { return; }
            std::thread::sleep(Duration::from_millis(300));
        }
        let _ = writer.write_all(end.as_bytes()).and_then(|_| writer.flush());
    });
    let cancel = Arc::new(AtomicBool::new(false));
    let bridge = Bridge::start(cancel.clone(), false);
    let req = NativeRequest { on_step: &|_| {}, system: "S", prompt: "P", mcp_config: bridge.config(), max_turns: 2,
        idle: Duration::from_secs(1).into(), model: None, effort: None, images: &[] };
    let result = runner(Wire::OpenAi, &url, None).run_native(&req, &cancel, &|_| {});
    server.join().unwrap();
    assert_eq!(result.unwrap().text.trim(), "tick tick tick tick tick");
}

#[test]
fn native_idle_budget_renews_after_each_tool_exchange() {
    let wire = Wire::OpenAi;
    let step = |body| Step { status: 200, body, delay: Duration::from_millis(400) };
    let r = run(wire, vec![
        step(calls(wire, "", "first", "echo", &[r#"{"msg":"first"}"#], 1, 1)),
        step(calls(wire, "", "next", "echo", &[r#"{"msg":"next"}"#], 1, 1)),
        step(says(wire, "complete", 1, 1)),
    ], Setup { wall_clock: Duration::from_secs(1), ..setup() });
    assert_eq!(code(&r), "ok");
    assert_eq!(r.result.unwrap().text, "complete");
    assert_eq!(r.tool_calls.len(), 2);
}

#[test]
fn the_wall_clock_ends_the_run_with_a_timeout() {
    for wire in WIRES {
        let r = run(wire, vec![Step { status: 200, body: says(wire, "tarde", 1, 1), delay: Duration::from_millis(1500) }], Setup { wall_clock: Duration::from_millis(400), ..setup() });
        assert_eq!(code(&r), "timeout", "{wire:?}");
        assert!(r.elapsed < Duration::from_millis(1000), "{wire:?}: {:?}", r.elapsed);
    }
}

// ---- (g) HTTP errors ----

fn expected(wire: Wire, status: u16, code: &'static str) -> AssistantError {
    match wire {
        Wire::Anthropic => crate::assistant_anthropic_api::fail(code),
        Wire::OpenAi => crate::assistant_openai_api::fail(code),
        Wire::Deepseek => crate::assistant_deepseek::status_error(status),
        Wire::Compat(_) => crate::assistant_local::fail(code),
    }
}

#[test]
fn http_errors_carry_the_providers_fixed_wording_and_nothing_else() {
    for wire in WIRES {
        for (status, code) in [(401, "unauthorized"), (429, "rate_limited"), (500, "server")] {
            let body = json!({"error":{"message":SECRET_BODY,"type":"x"}}).to_string();
            let r = run(wire, vec![Step { status, body, delay: Duration::ZERO }], setup());
            let err = r.result.err().unwrap_or_else(|| panic!("{wire:?} {status}"));
            let want = expected(wire, status, code);
            assert_eq!((err.code, err.message.as_str()), (want.code, want.message.as_str()), "{wire:?} {status}");
            assert_eq!(err.code, code);
            assert!(!err.message.contains(KEY) && !err.message.contains(SECRET_BODY), "{wire:?} {status}: {}", err.message);
            assert!(r.tool_calls.is_empty());
        }
    }
}

#[test]
fn a_missing_key_is_the_providers_no_key_and_nothing_is_sent() {
    for wire in WIRES {
        let cancel = AtomicBool::new(false);
        let bridge = Bridge::start(Arc::new(AtomicBool::new(false)), false);
        let mock = Mock::new(wire, vec![]);
        let req = NativeRequest { on_step: &|_| {}, system: "S", prompt: "P", mcp_config: bridge.config(), max_turns: 20, idle: Duration::from_secs(5).into(), model: None, effort: None, images: &[] };
        let none = ApiNativeRunner::new(wire, Arc::new(|| Some("  ".to_owned())), &mock.url, model(wire), None);
        let err = none.run_native(&req, &cancel, &|_| {}).err().unwrap();
        assert_eq!(err.code, "no_key", "{wire:?}");
        assert!(mock.requests().is_empty());
    }
}

#[test]
fn a_bridge_that_cannot_be_reached_is_a_provider_error_and_nothing_is_sent() {
    let mock = Mock::new(Wire::OpenAi, vec![ok(says(Wire::OpenAi, "no", 1, 1))]);
    let config = mcp_bridge::mcp_config(std::path::Path::new("aether-tui"), "aether-mcp-nonexistent0", std::path::Path::new("/missing/private-token-file"));
    let req = NativeRequest { on_step: &|_| {}, system: "S", prompt: "P", mcp_config: config, max_turns: 20, idle: Duration::from_secs(5).into(), model: None, effort: None, images: &[] };
    let err = runner(Wire::OpenAi, &mock.url, None).run_native(&req, &AtomicBool::new(false), &|_| {}).err().unwrap();
    assert_eq!(err.code, "provider");
    assert!(mock.requests().is_empty());
    let req = NativeRequest { mcp_config: json!({}), ..req };
    assert_eq!(runner(Wire::OpenAi, &mock.url, None).run_native(&req, &AtomicBool::new(false), &|_| {}).err().map(|e| e.code), Some("provider"));
}

// ---- wire details ----

#[test]
fn deepseek_keeps_its_model_and_effort_rules_and_returns_its_reasoning_with_the_calls() {
    let wire = Wire::Deepseek;
    let first = chunk(json!({"reasoning_content":"pienso "}), Value::Null) + &chunk(json!({"reasoning_content":"un poco"}), Value::Null)
        + &chunk(json!({"tool_calls":[{"index":0,"id":"c","type":"function","function":{"name":"echo","arguments":"{\"msg\":\"x\"}"}}]}), Value::Null)
        + &chunk(json!({}), json!("tool_calls")) + "data: [DONE]\r\n\r\n";
    let r = run(wire, vec![ok(first), ok(says(wire, "fin", 1, 1))], Setup { effort: Some("high"), ..setup() });
    assert_eq!(code(&r), "ok");
    // The setup's effort goes in the request, validated against the engine's table: `high` is DeepSeek's.
    let (one, two) = (&r.requests[0], &r.requests[1]);
    assert_eq!((one["thinking"].clone(), one["reasoning_effort"].clone()), (json!({"type":"enabled"}), json!("high")));
    assert!(one.get("max_tokens").is_none() && one.get("response_format").is_none());
    assert_eq!(two["messages"][2]["reasoning_content"], "pienso un poco");
    assert_eq!(r.deltas, ["fin"], "the reasoning is never shown");
    let plain = run(wire, vec![ok(says(wire, "ok", 1, 1))], setup());
    assert_eq!((plain.requests[0]["thinking"].clone(), plain.requests[0]["max_tokens"].clone()), (json!({"type":"disabled"}), json!(8192)));
    assert!(plain.requests[0].get("reasoning_effort").is_none());
    let unknown = run(wire, vec![ok(says(wire, "ok", 1, 1))], Setup { effort: Some("ultra"), ..setup() });
    assert!(unknown.requests[0].get("reasoning_effort").is_none(), "an effort the model lacks never reaches the request");
}

#[test]
fn anthropic_thinking_blocks_go_back_unchanged_with_the_tool_call() {
    let wire = Wire::Anthropic;
    let first = sse(json!({"type":"message_start","message":{"type":"message","role":"assistant","content":[],"model":"m","usage":{}}}))
        + &sse(json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}))
        + &sse(json!({"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hmm"}}))
        + &sse(json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig=="}}))
        + &sse(json!({"type":"content_block_stop","index":0}))
        + &sse(json!({"type":"content_block_start","index":1,"content_block":{"type":"redacted_thinking","data":"opaque"}}))
        + &sse(json!({"type":"content_block_stop","index":1}))
        + &sse(json!({"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"t","name":"echo","input":{}}}))
        + &sse(json!({"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":""}}))
        + &sse(json!({"type":"content_block_stop","index":2}))
        + &sse(json!({"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":1}})) + &sse(json!({"type":"message_stop"}));
    let r = run(wire, vec![ok(first), ok(says(wire, "fin", 1, 1))], setup());
    assert_eq!(code(&r), "ok");
    assert_eq!(r.tool_calls, [("echo".to_owned(), json!({}))], "no arguments is an empty object");
    assert_eq!(r.requests[1]["messages"][1]["content"], json!([
        {"type":"thinking","thinking":"hmm","signature":"sig=="}, {"type":"redacted_thinking","data":"opaque"},
        {"type":"tool_use","id":"t","name":"echo","input":{}}]));
    assert_eq!(r.deltas, ["fin"]);
}

#[test]
fn anthropic_effort_and_a_model_override_come_from_the_request_only_when_valid() {
    let cancel = AtomicBool::new(false);
    let bridge = Bridge::start(Arc::new(AtomicBool::new(false)), false);
    let mock = Mock::new(Wire::Anthropic, vec![ok(says(Wire::Anthropic, "ok", 1, 1))]);
    let req = NativeRequest { on_step: &|_| {}, system: "S", prompt: "P", mcp_config: bridge.config(), max_turns: 5, idle: Duration::from_secs(5).into(), model: Some("claude-other"), effort: Some("not-an-effort"), images: &[] };
    runner(Wire::Anthropic, &mock.url, None).run_native(&req, &cancel, &|_| {}).unwrap();
    let body = &mock.requests()[0];
    assert_eq!(body["model"], "claude-other");
    assert!(body.get("output_config").is_none());
}

#[test]
fn a_reply_that_ends_without_its_terminator_is_truncated_not_an_answer() {
    for wire in WIRES {
        let full = says(wire, "corta", 1, 1);
        let cut = full[..full.len() - if wire == Wire::Anthropic { 40 } else { 80 }].to_owned();
        let r = run(wire, vec![ok(cut)], setup());
        assert!(matches!(code(&r), "truncated" | "invalid"), "{wire:?}: {}", code(&r));
    }
}

#[test]
fn anthropic_and_deepseek_retry_a_silent_cut_request_once() {
    for wire in [Wire::Anthropic, Wire::Deepseek] {
        let r = run(wire, vec![ok(String::new()), ok(says(wire, "recovered", 2, 1))], setup());
        assert_eq!(r.result.as_ref().map(|a| a.text.as_str()).ok(), Some("recovered"), "{wire:?}");
        assert_eq!(r.requests.len(), 2, "{wire:?}");
        assert_eq!(r.requests[0], r.requests[1], "retry must preserve the original request body");
        assert_eq!(r.deltas, ["recovered"], "failed attempts must not expose text");
    }
}

#[test]
fn anthropic_and_deepseek_recover_after_two_consecutive_silent_cuts() {
    for wire in [Wire::Anthropic, Wire::Deepseek] {
        let r = run(wire, vec![ok(String::new()), ok(String::new()), ok(says(wire, "recovered", 2, 1))], setup());
        assert_eq!(r.result.as_ref().map(|a| a.text.as_str()).ok(), Some("recovered"), "{wire:?}");
        assert_eq!(r.requests.len(), 3, "{wire:?}");
        assert_eq!(r.requests[0], r.requests[1], "{wire:?}");
        assert_eq!(r.requests[1], r.requests[2], "{wire:?}");
        assert_eq!(r.deltas, ["recovered"], "{wire:?}");
    }
}

#[test]
fn a_silent_cut_after_a_tool_retries_only_that_request_with_its_results() {
    for wire in [Wire::Anthropic, Wire::Deepseek] {
        let r = run(wire, vec![
            ok(calls(wire, "", "t1", "echo", &["{}"], 1, 1)),
            ok(String::new()),
            ok(says(wire, "finished", 2, 1)),
        ], setup());
        assert_eq!(r.result.as_ref().map(|a| a.text.as_str()).ok(), Some("finished"), "{wire:?}");
        assert_eq!(r.requests.len(), 3, "{wire:?}");
        assert_eq!(r.requests[1], r.requests[2], "retry must preserve the tool result request body");
        assert_eq!(r.tool_calls, [("echo".to_owned(), json!({}))], "{wire:?}");
    }
}

#[test]
fn anthropic_recovers_two_silent_cuts_after_a_tool_without_replaying_it() {
    let r = run(Wire::Anthropic, vec![
        ok(calls(Wire::Anthropic, "", "t1", "echo", &["{}"], 1, 1)),
        ok(String::new()), ok(String::new()), ok(says(Wire::Anthropic, "finished", 2, 1)),
    ], setup());
    assert_eq!(r.result.as_ref().map(|a| a.text.as_str()).ok(), Some("finished"));
    assert_eq!(r.requests.len(), 4);
    assert_eq!(r.requests[1], r.requests[2]);
    assert_eq!(r.requests[2], r.requests[3]);
    assert_eq!(r.tool_calls, [("echo".to_owned(), json!({}))]);
}

#[test]
fn a_cut_after_visible_text_is_not_retried() {
    for wire in [Wire::Anthropic, Wire::Deepseek] {
        let full = says(wire, "visible", 1, 1);
        let cut = full[..full.len() - if wire == Wire::Anthropic { 40 } else { 80 }].to_owned();
        let r = run(wire, vec![ok(cut), ok(says(wire, "must not repeat", 1, 1))], setup());
        assert_eq!(code(&r), "truncated", "{wire:?}");
        assert!(r.result.as_ref().err().unwrap().message.contains("quedó incompleta"), "{wire:?}");
        assert_eq!(r.requests.len(), 1, "{wire:?}");
        assert_eq!(r.deltas.concat(), "visible", "{wire:?}");
    }
}

#[test]
fn exhausted_transport_retry_has_a_fixed_provider_message_for_every_api_wire() {
    let keyed = keyed_wire();
    for (wire, provider, attempts) in [
        (Wire::Anthropic, "Anthropic API", 3),
        (Wire::Deepseek, "DeepSeek", 3),
        (Wire::OpenAi, "OpenAI API", 3),
        (Wire::Local, "Local", 3),
        (keyed, "TestCloud", 3),
    ] {
        let r = run(wire, vec![ok(String::new()), ok(String::new()), ok(String::new())], setup());
        let error = match r.result { Err(error) => error, Ok(_) => panic!("transport failure unexpectedly succeeded") };
        assert_eq!(error.code, "network", "{wire:?}");
        assert!(error.message.contains(provider) && error.message.contains("reintentó"), "{wire:?}: {}", error.message);
        assert_eq!(r.requests.len(), attempts, "{wire:?}");
    }
}

#[test]
fn openai_and_compat_recover_from_silent_cuts_only_before_visible_text() {
    let keyed = keyed_wire();
    for wire in [Wire::OpenAi, Wire::Local, keyed] {
        let recovered = run(wire, vec![ok(String::new()), ok(says(wire, "recovered", 2, 1))], setup());
        assert_eq!(recovered.result.as_ref().map(|a| a.text.as_str()).ok(), Some("recovered"), "{wire:?}");
        assert_eq!(recovered.requests.len(), 2, "{wire:?}");
        assert_eq!(recovered.requests[0], recovered.requests[1], "{wire:?}");
        assert_eq!(recovered.deltas, ["recovered"], "{wire:?}");

        let after_tool = run(wire, vec![
            ok(calls(wire, "", "t1", "echo", &["{}"], 1, 1)),
            ok(String::new()),
            ok(says(wire, "finished", 2, 1)),
        ], setup());
        assert_eq!(after_tool.result.as_ref().map(|a| a.text.as_str()).ok(), Some("finished"), "{wire:?}");
        assert_eq!(after_tool.requests.len(), 3, "{wire:?}");
        assert_eq!(after_tool.requests[1], after_tool.requests[2], "{wire:?}");
        assert_eq!(after_tool.tool_calls, [("echo".to_owned(), json!({}))], "{wire:?}");

        let full = says(wire, "visible", 1, 1);
        let cut = full[..full.len() - 80].to_owned();
        let partial = run(wire, vec![ok(cut), ok(says(wire, "must not repeat", 1, 1))], setup());
        assert_eq!(code(&partial), "truncated", "{wire:?}");
        let err = partial.result.as_ref().err().unwrap();
        assert_eq!(err.detail.as_deref(), Some("interrupted_stream"), "{wire:?}");
        assert!(err.message.contains("quedó incompleta"), "{wire:?}: {}", err.message);
        assert_eq!(partial.requests.len(), 1, "{wire:?}");
        assert_eq!(partial.deltas.concat(), "visible", "{wire:?}");
    }
}

#[test]
fn openai_and_compat_empty_stop_after_tool_result_gets_one_text_only_continuation() {
    let keyed = keyed_wire();
    for wire in [Wire::OpenAi, Wire::Local, keyed] {
        let r = run(wire, vec![
            ok(calls(wire, "Voy a leer.", "t1", "echo", &[r#"{"msg":"hola"}"#], 1, 1)),
            ok(says(wire, "", 2, 1)),
            ok(says(wire, "Leí hola.", 3, 2)),
        ], Setup { max_turns: 1, ..setup() });
        let answer = r.result.as_ref().unwrap_or_else(|e| panic!("{wire:?}: {}", e.message));
        assert_eq!(answer.text, "Leí hola.", "{wire:?}");
        assert_eq!(r.requests.len(), 3, "{wire:?}");
        assert_eq!(r.rounds, [1], "{wire:?}");
        if wire == Wire::OpenAi {
            assert_eq!(r.requests[1]["tool_choice"], json!("auto"));
        } else {
            assert!(r.requests[1].get("tool_choice").is_none(), "{wire:?}");
        }
        assert_eq!(r.requests[2]["tool_choice"], json!("none"), "{wire:?}");
        assert_eq!(r.tool_calls, [("echo".to_owned(), json!({"msg":"hola"}))], "{wire:?}");

        // A second empty stop or an attempted tool call during text_only fails closed without repeating tools.
        for (last, expected) in [(says(wire, "", 3, 1), "invalid"), (calls(wire, "", "t2", "echo", &["{}"], 3, 1), "tool_use")] {
            let r = run(wire, vec![ok(calls(wire, "", "t1", "echo", &["{}"], 1, 1)), ok(says(wire, "", 2, 1)), ok(last)], setup());
            assert_eq!(code(&r), expected, "{wire:?}");
            if expected == "invalid" {
                assert!(r.result.as_ref().err().unwrap().message.contains("Pide un resumen"), "{wire:?}");
            }
            assert_eq!(r.requests.len(), 3, "{wire:?}");
            assert_eq!(r.tool_calls, [("echo".to_owned(), json!({}))], "{wire:?}");
        }

        // Empty stop with zero tool turns fails immediately without continuation.
        let empty0 = run(wire, vec![ok(says(wire, "", 1, 1))], setup());
        assert_eq!(code(&empty0), "invalid", "{wire:?}");
        assert_eq!(empty0.requests.len(), 1, "{wire:?}");
    }
}

#[test]
fn runner_effort_is_validated_and_stripped_for_models_without_efforts() {
    let cancel = AtomicBool::new(false);
    let bridge = Bridge::start(Arc::new(AtomicBool::new(false)), false);

    // Direct model with empty efforts (`gpt-6.3-astra`) strips unvalidated self.effort and req.effort.
    for req_effort in [None, Some("high")] {
        let mock = Mock::new(Wire::OpenAi, vec![ok(says(Wire::OpenAi, "ok", 1, 1))]);
        let req = NativeRequest {
            on_step: &|_| {},
            system: "S",
            prompt: "P",
            mcp_config: bridge.config(),
            max_turns: 5,
            idle: Duration::from_secs(5).into(),
            model: None,
            effort: req_effort,
            images: &[],
        };
        let astra = ApiNativeRunner::new(Wire::OpenAi, Arc::new(|| Some(KEY.to_owned())), &mock.url, "gpt-6.3-astra", Some("high"));
        assert_eq!(astra.run_native(&req, &cancel, &|_| {}).unwrap().text, "ok");
        let body = &mock.requests()[0];
        assert_eq!(body["model"], "gpt-6.3-astra");
        assert!(body.get("reasoning").is_none(), "req_effort={req_effort:?}: gpt-6.3-astra must not receive reasoning.effort");
    }

    // Request model override to `gpt-6.3-astra` also strips self.effort from a runner configured for `gpt-6.1-sol`.
    let mock = Mock::new(Wire::OpenAi, vec![ok(says(Wire::OpenAi, "ok", 1, 1))]);
    let req = NativeRequest {
        on_step: &|_| {},
        system: "S",
        prompt: "P",
        mcp_config: bridge.config(),
        max_turns: 5,
        idle: Duration::from_secs(5).into(),
        model: Some("gpt-6.3-astra"),
        effort: None,
        images: &[],
    };
    runner(Wire::OpenAi, &mock.url, Some("high")).run_native(&req, &cancel, &|_| {}).unwrap();
    let body = &mock.requests()[0];
    assert_eq!(body["model"], "gpt-6.3-astra");
    assert!(body.get("reasoning").is_none());

    // Valid self.effort is preserved when the model supports it, and an explicit invalid req.effort does not fall back to it.
    let mock_valid = Mock::new(Wire::OpenAi, vec![ok(says(Wire::OpenAi, "ok", 1, 1))]);
    let req_valid = NativeRequest {
        on_step: &|_| {},
        system: "S",
        prompt: "P",
        mcp_config: bridge.config(),
        max_turns: 5,
        idle: Duration::from_secs(5).into(),
        model: None,
        effort: None,
        images: &[],
    };
    runner(Wire::OpenAi, &mock_valid.url, Some("high")).run_native(&req_valid, &cancel, &|_| {}).unwrap();
    assert_eq!(mock_valid.requests()[0]["reasoning"]["effort"], "high");

    let mock_invalid = Mock::new(Wire::OpenAi, vec![ok(says(Wire::OpenAi, "ok", 1, 1))]);
    let req_invalid = NativeRequest { effort: Some("not-an-effort"), idle: Duration::from_secs(5).into(), ..req_valid };
    runner(Wire::OpenAi, &mock_invalid.url, Some("high")).run_native(&req_invalid, &cancel, &|_| {}).unwrap();
    assert!(mock_invalid.requests()[0].get("reasoning").is_none());
}

#[test]
fn openai_responses_stream_enforces_server_tool_and_refusal_guards_end_to_end() {
    let wire = Wire::OpenAi;
    for item_type in ["web_search_call", "mcp_call"] {
        let body = sse(json!({"type":"response.created"}))
            + &sse(json!({"type":"response.output_item.added","item":{"type":item_type}}))
            + &says(wire, "late", 1, 1);
        let r = run(wire, vec![ok(body)], setup());
        assert_eq!(code(&r), "tool_use", "{item_type}");
        assert!(r.deltas.is_empty(), "{item_type}");
        assert!(r.tool_calls.is_empty(), "{item_type}");
        assert_eq!(r.requests.len(), 1, "{item_type}");
    }
    let refusal = sse(json!({"type":"response.created"}))
        + &sse(json!({"type":"response.content_part.added","part":{"type":"refusal","refusal":"no"}}));
    let r = run(wire, vec![ok(refusal)], setup());
    assert_eq!(code(&r), "invalid");
    assert_eq!(r.requests.len(), 1);

    let benign = sse(json!({"type":"response.created"}))
        + &sse(json!({"type":"response.queued"}))
        + &sse(json!({"type":"response.output_item.added","item":{"type":"reasoning"}}))
        + &sse(json!({"type":"response.reasoning_summary_text.delta","delta":"thinking"}))
        + &sse(json!({"type":"response.output_text.annotation.added","annotation":{}}))
        + &says(wire, "ok", 2, 1);
    let r = run(wire, vec![ok(benign)], setup());
    assert_eq!(r.result.as_ref().map(|a| a.text.as_str()).ok(), Some("ok"));
    assert_eq!(r.deltas, ["ok"]);
}

#[test]
fn explicit_generation_limits_are_not_retried() {
    let anthropic = sse(json!({"type":"message_start","message":{"type":"message","role":"assistant","content":[],"model":"server-model","usage":{}}}))
        + &sse(json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}))
        + &sse(json!({"type":"content_block_stop","index":0}))
        + &sse(json!({"type":"message_delta","delta":{"stop_reason":"max_tokens"},"usage":{"output_tokens":1}}));
    let openai = sse(json!({"type":"response.incomplete","response":{"status":"incomplete","incomplete_details":{"reason":"max_output_tokens"}}}));
    let deepseek = chunk(json!({"role":"assistant","content":""}), json!("length"));
    for (wire, limited) in [(Wire::Anthropic, anthropic), (Wire::OpenAi, openai), (Wire::Deepseek, deepseek)] {
        let r = run(wire, vec![ok(limited), ok(says(wire, "ignored", 1, 1))], setup());
        assert_eq!(code(&r), "truncated", "{wire:?}");
        assert_eq!(r.requests.len(), 1, "{wire:?}");
    }
}

// ---- the envelope is unchanged (h) ----

#[test]
fn the_deepseek_envelope_body_still_never_carries_tools() {
    for effort in [None, Some("none"), Some("high")] {
        let body = crate::assistant_deepseek::request_body_with("deepseek-flash", effort, "Reply JSON");
        assert!(body.get("tools").is_none() && body.get("tool_choice").is_none(), "{effort:?}");
        assert_eq!(body["messages"], json!([{"role":"user","content":"Reply JSON"}]));
    }
}

#[test]
fn the_providers_build_their_runners_from_their_own_endpoint_model_and_effort() {
    use crate::assistant::Provider;
    let key: crate::assistant_deepseek::KeySource = Arc::new(|| Some(KEY.to_owned()));
    let anthropic = crate::assistant_anthropic_api::AnthropicApiProvider::new(key.clone(), "claude-sonnet-5-5", "").unwrap();
    let openai = crate::assistant_openai_api::OpenAiApiProvider::new(key.clone(), "gpt-6.1-sol").unwrap();
    let deepseek = crate::assistant_deepseek::DeepseekProvider::new(key, Arc::new(crate::assistant_deepseek::SpendLog::new()));
    let parts = |p: &dyn Provider| p.native_runner().expect("native").parts();
    assert_eq!(parts(&anthropic), (Wire::Anthropic, "https://api.anthropic.com/v1/messages".to_owned(), "claude-sonnet-5-5".to_owned(), None));
    assert_eq!(parts(&openai), (Wire::OpenAi, "https://api.openai.com/v1/chat/completions".to_owned(), "gpt-6.1-sol".to_owned(), None));
    assert_eq!(parts(&deepseek), (Wire::Deepseek, "https://api.deepseek.com/chat/completions".to_owned(), "deepseek-flash".to_owned(), None));
    let high = deepseek.with_effort("high").unwrap();
    assert_eq!(parts(&*high).3.as_deref(), Some("high"));
    assert!(crate::assistant_deepseek::DeepseekProvider::new(Arc::new(|| None), Arc::new(crate::assistant_deepseek::SpendLog::new())).native_runner().is_some());
}

// ---- LIVE: one tiny call per provider, only where a key is already stored ----

fn live(provider: Option<std::sync::Arc<dyn crate::assistant::Provider>>, label: &str) {
    let Some(provider) = provider.filter(|p| p.readiness().is_ok()) else { println!("{label}: not run: no key"); return; };
    let runner = provider.native_runner().expect("the provider has a native runner");
    let cancel = Arc::new(AtomicBool::new(false));
    let bridge = Bridge::start(cancel.clone(), false);
    let req = NativeRequest {
        on_step: &|_| {},
        system: "Eres una prueba. Usa la herramienta `echo` exactamente una vez con msg=\"ping\" y luego responde solo con la palabra que devolvió.",
        prompt: "Llama a echo con msg ping.", mcp_config: bridge.config(), max_turns: 4, idle: Duration::from_secs(90).into(), model: None, effort: None, images: &[],
    };
    let answer = runner.run_native(&req, &cancel, &|_| {}).unwrap_or_else(|e| panic!("{label}: {} {}", e.code, e.message));
    assert_eq!(bridge.calls().first().map(|c| c.0.as_str()), Some("echo"), "{label}");
    println!("{label}: ok, model={}, answer_len={}, usage={:?}", answer.model, answer.text.len(), answer.usage.map(|u| (u.input, u.output)));
}

#[test]
#[ignore = "live: one tiny call with the stored Anthropic key"]
fn live_anthropic() { live(crate::assistant::api::Engine::Anthropic.configure_system().ok(), "anthropic-api"); }

#[test]
#[ignore = "live: one tiny call with the stored OpenAI key"]
fn live_openai() { live(crate::assistant::api::Engine::OpenAi.configure_system().ok(), "openai-api"); }

#[test]
#[ignore = "live: one tiny call with the stored DeepSeek key"]
fn live_deepseek() {
    let service = Arc::new(crate::deepseek_balance::Service::system());
    let key: crate::assistant_deepseek::KeySource = Arc::new(move || service.stored_key());
    let provider: Arc<dyn crate::assistant::Provider> = Arc::new(crate::assistant_deepseek::DeepseekProvider::new(key, Arc::new(crate::assistant_deepseek::SpendLog::new())));
    live(Some(provider), "deepseek");
}

// ---- accounting: each answered request lands where the envelope's calls of the same engine land ----

#[test]
fn every_answered_request_goes_to_the_call_hook_once_and_a_failed_one_to_none() {
    for wire in WIRES {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        let hook: CallHook = Arc::new(move |model: &str, usage: &Usage| sink.lock().unwrap().push((model.to_owned(), usage.input, usage.output)));
        let cancel = Arc::new(AtomicBool::new(false));
        let bridge = Bridge::start(cancel.clone(), false);
        let mock = Mock::new(wire, vec![ok(calls(wire, "", "call_1", "echo", &["{\"msg\":\"hola\"}"], 10, 3)), ok(says(wire, "Listo.", 20, 4))]);
        let req = NativeRequest { on_step: &|_| {}, system: "S", prompt: "P", mcp_config: bridge.config(), max_turns: 20, idle: Duration::from_secs(20).into(), model: None, effort: None, images: &[] };
        runner(wire, &mock.url, None).with_call_hook(hook.clone()).run_native(&req, &cancel, &|_| {}).unwrap();
        assert_eq!(*seen.lock().unwrap(), [(model(wire).to_owned(), Some(10), Some(3)), (model(wire).to_owned(), Some(20), Some(4))], "{wire:?}: one call per request, as the envelope counts calls");
        seen.lock().unwrap().clear();
        let failing = Mock::new(wire, vec![Step { status: 500, body: String::new(), delay: Duration::ZERO }]);
        assert!(runner(wire, &failing.url, None).with_call_hook(hook).run_native(&req, &cancel, &|_| {}).is_err());
        assert!(seen.lock().unwrap().is_empty(), "{wire:?}: a failed request is not counted");
    }
}

#[test]
fn deepseek_requests_land_in_its_spend_log_and_in_the_unified_usage_log_once_each() {
    let spend = Arc::new(crate::assistant_deepseek::SpendLog::new());
    let cancel = Arc::new(AtomicBool::new(false));
    let bridge = Bridge::start(cancel.clone(), false);
    let wire = Wire::Deepseek;
    let mock = Mock::new(wire, vec![ok(calls(wire, "", "call_1", "echo", &["{\"msg\":\"hola\"}"], 10, 3)), ok(says(wire, "Listo.", 20, 4))]);
    let req = NativeRequest { on_step: &|_| {}, system: "S", prompt: "P", mcp_config: bridge.config(), max_turns: 20, idle: Duration::from_secs(20).into(), model: None, effort: None, images: &[] };
    runner(wire, &mock.url, None).with_spend(spend.clone()).run_native(&req, &cancel, &|_| {}).unwrap();
    assert_eq!(spend.since(0).calls, 2, "the legacy spend log, as the envelope's calls");
    let rows = spend.usage_log().by_provider(0);
    assert_eq!(rows.iter().map(|r| (r.provider.as_str(), r.model.as_str(), r.totals.calls)).collect::<Vec<_>>(), [("deepseek", "deepseek-flash", 2)], "the usage log the envelope also feeds");
}

// ---- LIVE: the local wire against the user's own server (Ollama), by hand: `-- --ignored --nocapture` ----

/// A fake host with the given MCP tools; every call is recorded and answered with `reply`.
struct LiveHost { tools: Vec<Value>, reply: &'static str, calls: Mutex<Vec<(String, Value)>> }
impl ToolHost for LiveHost {
    fn tools(&self) -> Vec<Value> { self.tools.clone() }
    fn call(&self, name: &str, args: Value) -> (String, bool) {
        self.calls.lock().unwrap().push((name.to_owned(), args));
        (self.reply.to_owned(), false)
    }
}

fn live_local_runner() -> ApiNativeRunner {
    use crate::assistant::Provider;
    let model = std::env::var(crate::assistant_local::MODEL_ENV).ok().filter(|m| !m.trim().is_empty()).unwrap_or_else(|| "qwen3:4b".to_owned());
    let provider = crate::assistant_local::LocalProvider::new(std::env::var(crate::assistant_local::URL_ENV).ok().as_deref(), Some(model.trim()));
    provider.native_runner().expect("the local provider has a native runner")
}

/// Serves `host` over a real bridge and runs `runner` once. Returns the result, the elapsed time and the usage of each request.
fn live_local_run(runner: ApiNativeRunner, host: &Arc<LiveHost>, system: &str, prompt: &str, max_turns: u32) -> (Result<NativeAnswer>, Duration, Vec<Usage>) {
    let (label, token) = (mcp_bridge::new_label(), mcp_bridge::new_token());
    let secret = mcp_bridge::SecretFile::create(&token).unwrap();
    let dynamic: Arc<dyn ToolHost + Send + Sync> = host.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let thread = mcp_bridge::serve(&label, &token, dynamic, stop.clone()).expect("bind");
    let per_request = Arc::new(Mutex::new(Vec::new()));
    let log = per_request.clone();
    let runner = runner.with_call_hook(Arc::new(move |_, usage| log.lock().unwrap().push(usage.clone())));
    let req = NativeRequest {
        on_step: &|_| {},
        system, prompt, mcp_config: mcp_bridge::mcp_config(std::path::Path::new("aether-tui"), &label, secret.path()),
        max_turns, idle: Duration::from_secs(900).into(), model: None, effort: None, images: &[],
    };
    let cancel = AtomicBool::new(false);
    let began = Instant::now();
    let result = runner.run_native(&req, &cancel, &|_| {});
    let elapsed = began.elapsed();
    stop.store(true, Ordering::SeqCst);
    let _ = thread.join();
    let usages = per_request.lock().unwrap().clone();
    (result, elapsed, usages)
}

#[test]
#[ignore = "live: one native tool call against the user's local server (AETHER_LOCAL_URL, AETHER_LOCAL_MODEL)"]
fn local_native_runner_calls_one_tool_over_the_bridge() {
    let tools = vec![json!({"name":"get_secret_word","description":"Returns the secret word. Takes no arguments.","inputSchema":{"type":"object","properties":{}}})];
    let host = Arc::new(LiveHost { tools, reply: "MANZANA", calls: Mutex::new(Vec::new()) });
    let (result, elapsed, usages) = live_local_run(live_local_runner(), &host,
        "Eres una prueba. Usa las herramientas cuando te lo pidan.", "Llama a la herramienta get_secret_word y responde solo con la palabra que devuelve.", 6);
    let calls = host.calls.lock().unwrap().clone();
    println!("took {elapsed:?}, requests = {}, per-request usage = {:?}", usages.len(), usages.iter().map(|u| (u.input, u.output)).collect::<Vec<_>>());
    println!("tool calls through the bridge = {calls:?}");
    let answer = result.unwrap_or_else(|e| panic!("{} {}", e.code, e.message));
    println!("model = {}, answer = {:?}, total usage = {:?}", answer.model, answer.text, answer.usage.as_ref().map(|u| (u.input, u.output)));
    assert_eq!(calls.len(), 1, "exactly one call: {calls:?}");
    assert_eq!(calls[0].0, "get_secret_word");
    assert!(answer.text.contains("MANZANA"), "{:?}", answer.text);
}

#[test]
#[ignore = "live: measures AETHER's native prompt on the user's local server (AETHER_LOCAL_URL, AETHER_LOCAL_MODEL)"]
fn local_reports_how_many_prompt_tokens_aethers_native_rules_take() {
    let system = format!("{}\n{}", crate::assistant::INFERENCE_MARKER, crate::aether::native_tools::turn_rules());
    let tools = crate::aether::native_tools::tools_for(false, "");
    let host = Arc::new(LiveHost { tools: tools.clone(), reply: "(sin datos)", calls: Mutex::new(Vec::new()) });
    let runner = live_local_runner();
    let prompt = "Responde únicamente con la palabra LISTO.";
    let (converted, _) = runner.convert(&tools);
    let sent = runner.body("measure", None, &system, &converted, &[json!({"role":"user","content":prompt})]).to_string();
    let (result, elapsed, usages) = live_local_run(runner, &host, &system, prompt, 4);
    let first = usages.first().and_then(|u| u.input);
    println!("system bytes = {}, tools = {} ({} bytes as sent), first request body bytes = {}", system.len(), tools.len(), serde_json::to_string(&converted).unwrap().len(), sent.len());
    println!("took {elapsed:?}, per-request usage = {:?}", usages.iter().map(|u| (u.input, u.output)).collect::<Vec<_>>());
    match first {
        Some(tokens) => println!("prompt_tokens (first request) = {tokens}; near or below the 4096 default (truncation suspected) = {}", tokens <= 4096 + 64),
        None => println!("the server reported no prompt_tokens"),
    }
    match result {
        Ok(answer) => println!("model = {}, answer = {:?}, tool calls = {:?}", answer.model, answer.text, host.calls.lock().unwrap()),
        Err(e) => println!("run ended with {} {} (measurement above still stands)", e.code, e.message),
    }
}

// ---- quirks on the native body ----

use crate::assistant::registry::{register_for_test, MaxTokensField, Quirks};

static CAP_ROW: crate::assistant::registry::EngineInfo = crate::assistant::registry::compat_engine!("testnativecap", "CapCloud", "https://api.capcloud.example/v1/chat/completions", "testnativecap-api-key", "TESTNATIVECAP_API_KEY", "AETHER_TESTNATIVECAP_MODEL"; quirks = Quirks { max_tokens_field: MaxTokensField::MaxTokens(1234), ..Quirks::DEFAULT });
static CAP_COMPLETION_ROW: crate::assistant::registry::EngineInfo = crate::assistant::registry::compat_engine!("testnativecapc", "CapCloud", "https://api.capcloud.example/v1/chat/completions", "testnativecapc-api-key", "TESTNATIVECAPC_API_KEY", "AETHER_TESTNATIVECAPC_MODEL"; quirks = Quirks { max_tokens_field: MaxTokensField::MaxCompletionTokens(777), ..Quirks::DEFAULT });
static NO_USAGE_ROW: crate::assistant::registry::EngineInfo = crate::assistant::registry::compat_engine!("testnativenousage", "NoUsageCloud", "https://api.nousage.example/v1/chat/completions", "testnativenousage-api-key", "TESTNATIVENOUSAGE_API_KEY", "AETHER_TESTNATIVENOUSAGE_MODEL"; quirks = Quirks { usage_in_streaming: false, ..Quirks::DEFAULT });
static DEVELOPER_ROW: crate::assistant::registry::EngineInfo = crate::assistant::registry::compat_engine!("testnativedev", "DevCloud", "https://api.devcloud.example/v1/chat/completions", "testnativedev-api-key", "TESTNATIVEDEV_API_KEY", "AETHER_TESTNATIVEDEV_MODEL"; quirks = Quirks { developer_role: true, ..Quirks::DEFAULT });

fn quirky(row: &'static crate::assistant::registry::EngineInfo, body: String) -> Run {
    register_for_test(row);
    run(Wire::Compat(row.id), vec![ok(body)], setup())
}

fn sorted_keys(body: &Value) -> Vec<&str> {
    let mut keys: Vec<_> = body.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    keys
}

#[test]
fn the_default_compat_row_sends_exactly_the_plain_native_key_set_and_the_system_role() {
    let wire = keyed_wire();
    let r = run(wire, vec![ok(says(wire, "Listo.", 1, 1))], setup());
    assert_eq!(sorted_keys(&r.requests[0]), ["messages", "model", "stream", "stream_options", "tools"]);
    assert_eq!(r.requests[0]["messages"][0], json!({"role":"system","content":"SYSTEM"}));
}

#[test]
fn a_max_tokens_row_sends_max_tokens_with_its_value_on_the_native_path() {
    let r = quirky(&CAP_ROW, says(Wire::Compat("testnativecap"), "Listo.", 1, 1));
    assert_eq!(r.result.as_ref().unwrap().text, "Listo.");
    assert_eq!(r.requests[0]["max_tokens"], json!(1234));
    assert!(r.requests[0].get("max_completion_tokens").is_none());
}

#[test]
fn a_max_completion_tokens_row_sends_max_completion_tokens_with_its_value_on_the_native_path() {
    let r = quirky(&CAP_COMPLETION_ROW, says(Wire::Compat("testnativecapc"), "Listo.", 1, 1));
    assert_eq!(r.result.as_ref().unwrap().text, "Listo.");
    assert_eq!(r.requests[0]["max_completion_tokens"], json!(777));
    assert!(r.requests[0].get("max_tokens").is_none());
}

#[test]
fn a_row_without_usage_in_streaming_omits_stream_options_and_answers_with_no_usage_natively() {
    let reply = chunk(json!({"role":"assistant","content":"Listo."}), Value::Null) + &chunk(json!({}), json!("stop")) + "data: [DONE]\r\n\r\n";
    let r = quirky(&NO_USAGE_ROW, reply);
    let answer = r.result.as_ref().unwrap_or_else(|e| panic!("{} {}", e.code, e.message));
    assert_eq!(sorted_keys(&r.requests[0]), ["messages", "model", "stream", "tools"]);
    assert_eq!(answer.text, "Listo.");
    let usage = answer.usage.expect("usage record");
    assert_eq!((usage.input, usage.output), (None, None), "unreported usage is unknown, never 0");
}

#[test]
fn a_developer_role_row_sends_the_system_prompt_as_developer() {
    let r = quirky(&DEVELOPER_ROW, says(Wire::Compat("testnativedev"), "Listo.", 1, 1));
    assert_eq!(r.result.as_ref().unwrap().text, "Listo.");
    assert_eq!(r.requests[0]["messages"][0], json!({"role":"developer","content":"SYSTEM"}));
    assert_eq!(r.requests[0]["messages"][1], json!({"role":"user","content":"PROMPT"}));
}

#[test]
fn cache_prefix_ends_at_completed_anthropic_history_before_the_live_prompt() {
    let runner = runner(Wire::Anthropic, "http://127.0.0.1:1", None);
    let tools = [json!({"name":"echo", "description":"Echo", "input_schema":schema()})];
    let turns = [1, 2].map(|id| HistoryTurn {
        user_id: id, user: format!("Question {id}"), assistant: format!("Answer {id}"),
        images: vec![], steps: vec![],
    });
    let request = |n: usize, current: &str| {
        let mut messages = runner.prior_messages("claude-sonnet-4-6", &turns[..n], &HashSet::new());
        messages.push(json!({"role":"user", "content":current}));
        runner.body("claude-sonnet-4-6", None, "SYSTEM", &tools, &messages)
    };
    let first = request(1, "world at 10");
    let next = request(2, "world at 20");
    let a = &first["messages"];
    let b = &next["messages"];
    let marker = json!({"type":"ephemeral"});
    eprintln!("completed history markers: {} -> {}", a.to_string().matches("cache_control").count(),
        b.to_string().matches("cache_control").count());
    assert_eq!(a[1]["content"][0]["cache_control"], marker);
    assert_eq!(a[0], b[0]);
    let mut previous = a[1].clone();
    previous["content"][0].as_object_mut().unwrap().remove("cache_control");
    assert_eq!(previous, b[1], "appending a turn preserves the previous content blocks");
    assert_eq!(b[3]["content"][0]["text"], "Answer 2");
    assert_eq!(b[3]["content"][0]["cache_control"], marker);
    assert_eq!(b[4], json!({"role":"user", "content":"world at 20"}));
    assert_eq!(b.to_string().matches("cache_control").count(), 1);

    let mut messages = b.as_array().unwrap().clone();
    messages.push(json!({"role":"assistant", "content":[{"type":"tool_use","id":"1","name":"echo","input":{}}]}));
    messages.extend(runner.results("claude-sonnet-4-6", vec![("1".into(), ToolResult { text: "ok".into(), is_error: false, images: vec![] })]));
    let step = runner.body("claude-sonnet-4-6", None, "SYSTEM", &tools, &messages);
    assert_eq!(step["messages"][3], b[3]);
    assert_eq!(step["messages"][6]["content"][0]["cache_control"], marker);
    assert_eq!(step.to_string().matches("cache_control").count(), 4);
}

#[test]
fn anthropic_multiturn_cache_control_marks_only_last_tool_system_and_latest_user_turn() {
    let runner = ApiNativeRunner::new(Wire::Anthropic, Arc::new(|| Some("k".into())), "http://127.0.0.1:1", "claude-sonnet-4-6", None);
    let tools = vec![
        json!({"name": "a", "description": "first", "input_schema": {"type": "object"}}),
        json!({"name": "b", "description": "last", "input_schema": {"type": "object"}}),
    ];
    let messages = vec![
        json!({"role": "user", "content": "PROMPT"}),
        json!({"role": "assistant", "content": [{"type": "tool_use", "id": "1", "name": "a", "input": {}}]}),
        json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": "1", "content": "r1"}]}),
        json!({"role": "assistant", "content": [{"type": "tool_use", "id": "2", "name": "b", "input": {}}]}),
        json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": "2", "content": "r2"}]}),
    ];
    let body = runner.body("claude-sonnet-4-6", None, "SYSTEM", &tools, &messages);
    assert!(body["tools"][0].get("cache_control").is_none());
    assert_eq!(body["tools"][1]["cache_control"], json!({"type": "ephemeral"}));
    assert_eq!(body["system"][0]["cache_control"], json!({"type": "ephemeral"}));
    assert!(body["messages"][2]["content"][0].get("cache_control").is_none(), "earlier tool_result must not accumulate breakpoints");
    assert_eq!(body["messages"][4]["content"][0]["cache_control"], json!({"type": "ephemeral"}));
}

#[test]
fn native_api_caches_tool_list_until_list_changed_and_batches_read_only_calls() {
    use std::sync::atomic::AtomicUsize;

    struct CountingHost {
        list_calls: AtomicUsize,
        read_only_host: AtomicBool,
        changed: AtomicBool,
        in_flight: AtomicUsize,
        peak: AtomicUsize,
    }
    impl ToolHost for CountingHost {
        fn tools(&self) -> Vec<Value> {
            self.list_calls.fetch_add(1, Ordering::SeqCst);
            let mut list = vec![json!({"name": "read_file", "description": "Read", "inputSchema": schema()})];
            if !self.read_only_host.load(Ordering::SeqCst) {
                list.push(json!({"name": "dispatch_mission", "description": "Act", "inputSchema": schema()}));
            }
            list
        }
        fn call(&self, name: &str, args: Value) -> (String, bool) {
            let active = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            self.peak.fetch_max(active, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(70));
            if args.get("flip").and_then(Value::as_bool) == Some(true) {
                self.read_only_host.store(true, Ordering::SeqCst);
                self.changed.store(true, Ordering::SeqCst);
            }
            self.in_flight.fetch_sub(1, Ordering::SeqCst);
            (format!("{name}:{args}"), false)
        }
        fn take_list_changed(&self) -> bool { self.changed.swap(false, Ordering::SeqCst) }
    }

    let (label, token) = (mcp_bridge::new_label(), mcp_bridge::new_token());
    let secret = mcp_bridge::SecretFile::create(&token).unwrap();
    let host = Arc::new(CountingHost {
        list_calls: AtomicUsize::new(0),
        read_only_host: AtomicBool::new(false),
        changed: AtomicBool::new(false),
        in_flight: AtomicUsize::new(0),
        peak: AtomicUsize::new(0),
    });
    let dynamic: Arc<dyn ToolHost + Send + Sync> = host.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let thread = mcp_bridge::serve(&label, &token, dynamic, stop.clone()).expect("bind");

    let wire = Wire::OpenAi;
    let step1 = response("", vec![
        json!({"type":"function_call","call_id":"r1","name":"read_file","arguments":"{\"msg\":\"a\"}"}),
        json!({"type":"function_call","call_id":"r2","name":"read_file","arguments":"{\"msg\":\"b\"}"}),
    ], 1, 1);
    let step2 = calls(wire, "", "r3", "read_file", &[r#"{"msg":"c","flip":true}"#], 10, 2);
    let step3 = says(wire, "Listo.", 10, 2);
    let mock = Mock::new(wire, vec![ok(step1), ok(step2), ok(step3)]);

    let cancel = AtomicBool::new(false);
    let config = mcp_bridge::mcp_config(std::path::Path::new("aether-tui"), &label, secret.path());
    let req = NativeRequest {
        on_step: &|_| {},
        system: "SYSTEM",
        prompt: "PROMPT",
        mcp_config: config,
        max_turns: 6,
        idle: Duration::from_secs(20).into(),
        model: None,
        effort: None,
        images: &[],
    };
    let answer = runner(wire, &mock.url, None).run_native(&req, &cancel, &|_| {}).unwrap();
    assert_eq!(answer.text, "Listo.");
    assert!(host.peak.load(Ordering::SeqCst) >= 2, "contiguous read-only calls should execute concurrently");
    assert_eq!(host.list_calls.load(Ordering::SeqCst), 2, "tools/list must run only on step 1 and after list_changed");

    let requests = mock.requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0]["tools"].as_array().unwrap().len(), 2);
    assert_eq!(requests[1]["tools"].as_array().unwrap().len(), 2);
    assert_eq!(requests[2]["tools"].as_array().unwrap().len(), 1);

    stop.store(true, Ordering::SeqCst);
    mcp_bridge::wake(&label);
    thread.join().unwrap();
}

#[test]
fn refresh_tools_skips_redundant_ping_after_tools_call_and_still_catches_list_changed() {
    use std::sync::atomic::AtomicUsize;

    struct PingProbeHost {
        list_calls: AtomicUsize,
        read_only_host: AtomicBool,
        changed: AtomicBool,
    }
    impl ToolHost for PingProbeHost {
        fn tools(&self) -> Vec<Value> {
            self.list_calls.fetch_add(1, Ordering::SeqCst);
            let mut list = vec![json!({"name": "read_file", "description": "Read", "inputSchema": schema()})];
            if !self.read_only_host.load(Ordering::SeqCst) {
                list.push(json!({"name": "dispatch_mission", "description": "Act", "inputSchema": schema()}));
            }
            list
        }
        fn call(&self, name: &str, args: Value) -> (String, bool) {
            if args.get("flip").and_then(Value::as_bool) == Some(true) {
                self.read_only_host.store(true, Ordering::SeqCst);
                self.changed.store(true, Ordering::SeqCst);
            }
            (format!("{name}:{args}"), false)
        }
        fn take_list_changed(&self) -> bool { self.changed.swap(false, Ordering::SeqCst) }
    }

    let (label, token) = (mcp_bridge::new_label(), mcp_bridge::new_token());
    let secret = mcp_bridge::SecretFile::create(&token).unwrap();
    let host = Arc::new(PingProbeHost {
        list_calls: AtomicUsize::new(0),
        read_only_host: AtomicBool::new(false),
        changed: AtomicBool::new(false),
    });
    let dynamic: Arc<dyn ToolHost + Send + Sync> = host.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let thread = mcp_bridge::serve(&label, &token, dynamic, stop.clone()).expect("bind");
    let config = mcp_bridge::mcp_config(std::path::Path::new("aether-tui"), &label, secret.path());

    let mut client_bridge = super::Bridge::open(&config, Duration::from_secs(5)).unwrap();
    assert_eq!(client_bridge.next, 1, "initialize used id 1");
    assert_eq!(client_bridge.tools().unwrap().len(), 2);
    assert_eq!(client_bridge.next, 2, "tools/list used id 2");

    // Normal tools/call with no catalog change: refresh_tools(skip_ping = true) sends zero extra RPCs.
    client_bridge.call("read_file", json!({"msg": "a"}), false).unwrap();
    assert_eq!(client_bridge.next, 3);
    assert!(client_bridge.refresh_tools(true).unwrap().is_none());
    assert_eq!(client_bridge.next, 3, "must skip redundant ping immediately after tools/call");
    assert_eq!(host.list_calls.load(Ordering::SeqCst), 1);

    // tools/call that flips read_only_host during execution: piggybacked list_changed triggers re-list without ping.
    client_bridge.call("read_file", json!({"msg": "b", "flip": true}), false).unwrap();
    assert_eq!(client_bridge.next, 4);
    let updated = client_bridge.refresh_tools(true).unwrap().expect("list_changed must trigger tools/list");
    assert_eq!(updated.len(), 1);
    assert_eq!(client_bridge.next, 5, "re-listed directly without an intermediate ping");
    assert_eq!(host.list_calls.load(Ordering::SeqCst), 2);

    // Async plan toggle with no intervening tools/call: refresh_tools(skip_ping = false) pings and catches it.
    host.read_only_host.store(false, Ordering::SeqCst);
    host.changed.store(true, Ordering::SeqCst);
    let restored = client_bridge.refresh_tools(false).unwrap().expect("async toggle caught via ping");
    assert_eq!(restored.len(), 2);
    assert_eq!(client_bridge.next, 7, "ping (id 6) followed by tools/list (id 7)");
    assert_eq!(host.list_calls.load(Ordering::SeqCst), 3);

    drop(client_bridge);
    stop.store(true, Ordering::SeqCst);
    mcp_bridge::wake(&label);
    thread.join().unwrap();
}

#[test]
fn stream_request_pools_custom_timeout_agents_and_stays_bounded() {
    for wire in [Wire::Anthropic, Wire::OpenAi] {
        // Default IDLE_TIMEOUT fast path and repeated custom timeouts + eviction past the 16-entry cap.
        let _ = stream_request(wire, "http://127.0.0.1:1/v1", crate::aether::turn_progress::IDLE_TIMEOUT);
        for ms in 1..=20u64 {
            let d = Duration::from_millis(500 + ms * 10);
            let _ = stream_request(wire, "http://127.0.0.1:1/v1", d);
            let _ = stream_request(wire, "http://127.0.0.1:1/v1", d);
        }
    }
}

#[test]
fn direct_tool_transport_dispatches_parallel_read_only_calls_and_tracks_list_changed_without_bridge() {
    use std::sync::atomic::AtomicUsize;

    struct DirectHost {
        list_calls: AtomicUsize,
        changed: AtomicBool,
        read_only_host: AtomicBool,
        in_flight: AtomicUsize,
        max_in_flight: AtomicUsize,
        calls: Mutex<Vec<(String, Value)>>,
    }

    impl mcp_rpc::ToolHost for DirectHost {
        fn tools(&self) -> Vec<Value> {
            self.list_calls.fetch_add(1, Ordering::SeqCst);
            let mut out = vec![json!({"name": "read_file", "description": "Read", "inputSchema": schema()})];
            if !self.read_only_host.load(Ordering::SeqCst) {
                out.push(json!({"name": "start_agent", "description": "Start", "inputSchema": schema()}));
            }
            out
        }

        fn call(&self, name: &str, args: Value) -> (String, bool) {
            let active = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            self.max_in_flight.fetch_max(active, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(25));
            self.in_flight.fetch_sub(1, Ordering::SeqCst);
            if args.get("flip").and_then(Value::as_bool) == Some(true) {
                self.read_only_host.store(true, Ordering::SeqCst);
                self.changed.store(true, Ordering::SeqCst);
            }
            self.calls.lock().unwrap().push((name.to_owned(), args.clone()));
            (format!("direct:{name}:{}", args["msg"].as_str().unwrap_or("")), false)
        }

        fn take_list_changed(&self) -> bool { self.changed.swap(false, Ordering::SeqCst) }
    }

    let wire = Wire::OpenAi;
    let first_reply = response("", vec![
        json!({"type":"function_call","call_id":"d1","name":"read_file","arguments":r#"{"msg":"one"}"#}),
        json!({"type":"function_call","call_id":"d2","name":"read_file","arguments":r#"{"msg":"two","flip":true}"#}),
    ], 10, 5);
    let second_reply = says(wire, "Direct done.", 12, 4);
    let mock = Mock::new(wire, vec![ok(first_reply), ok(second_reply)]);
    let host = Arc::new(DirectHost {
        list_calls: AtomicUsize::new(0),
        changed: AtomicBool::new(false),
        read_only_host: AtomicBool::new(false),
        in_flight: AtomicUsize::new(0),
        max_in_flight: AtomicUsize::new(0),
        calls: Mutex::new(Vec::new()),
    });
    let api = runner(wire, &mock.url, None);
    assert!(!api.needs_bridge(), "direct API runner bypasses mcp_bridge");
    api.attach_host(host.clone());
    let req = NativeRequest {
        system: "SYSTEM",
        prompt: "PROMPT",
        mcp_config: Value::Null, // no bridge config at all!
        max_turns: 8,
        on_step: &|_| {},
        idle: Duration::from_secs(10).into(),
        model: None,
        effort: None,
        images: &[],
    };
    let ans = api.run_native(&req, &AtomicBool::new(false), &|_| {}).expect("direct transport succeeds without bridge");
    assert_eq!(ans.text, "Direct done.");
    assert!(host.max_in_flight.load(Ordering::SeqCst) >= 2, "read-only batch must run concurrently on Direct transport");
    assert_eq!(host.list_calls.load(Ordering::SeqCst), 2, "initial list + re-list after take_list_changed");
    let requests = mock.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0]["tools"].as_array().unwrap().len(), 2);
    assert_eq!(requests[1]["tools"].as_array().unwrap().len(), 1, "start_agent removed after read_only flip");
}

#[test]
fn openai_responses_body_sets_stable_prompt_cache_key_per_model_and_system() {
    let api = runner(Wire::OpenAi, "http://127.0.0.1:1", None);
    let tools = vec![json!({"type":"function","function":{"name":"read_file","description":"Read","parameters":schema()}})];
    let msg1 = vec![json!({"role":"user","content":"turn one"})];
    let msg2 = vec![json!({"role":"user","content":"turn two"})];
    let body1 = api.body("gpt-6.1-sol", Some("low"), "STABLE_SYSTEM", &tools, &msg1);
    let body2 = api.body("gpt-6.1-sol", Some("low"), "STABLE_SYSTEM", &tools, &msg2);
    let body_other_sys = api.body("gpt-6.1-sol", Some("low"), "DIFFERENT_SYSTEM", &tools, &msg1);
    let body_other_model = api.body("gpt-6.2-sol", Some("low"), "STABLE_SYSTEM", &tools, &msg1);
    let key1 = body1["prompt_cache_key"].as_str().expect("prompt_cache_key set");
    assert!(key1.starts_with("aether-") && key1.len() <= 64, "{key1}");
    assert_eq!(body2["prompt_cache_key"].as_str(), Some(key1), "same (model, system) pins same shard across turns");
    assert_ne!(body_other_sys["prompt_cache_key"].as_str(), Some(key1));
    assert_ne!(body_other_model["prompt_cache_key"].as_str(), Some(key1));
}

#[test]
fn anthropic_cache_control_anchors_to_last_stable_tool_before_volatile_suffix() {
    let api = runner(Wire::Anthropic, "http://127.0.0.1:1", None);
    let stable_tools = vec![
        json!({"name": "read_file", "description": "Read", "input_schema": schema()}),
        json!({"name": "web_fetch", "description": "Fetch", "input_schema": schema()}),
        json!({"name": "conversation_recall", "description": "Recall", "input_schema": schema()}),
    ];
    let mut with_suffix = stable_tools.clone();
    with_suffix.push(json!({"name": "worktrees_integrate_plan", "description": "Plan", "input_schema": schema()}));
    with_suffix.push(json!({"name": "pr_status", "description": "PR", "input_schema": schema()}));
    let messages = vec![json!({"role": "user", "content": "turn"})];

    let base_body = api.body("claude-haiku-5-5", Some("low"), "SYSTEM", &stable_tools, &messages);
    let suffix_body = api.body("claude-haiku-5-5", Some("low"), "SYSTEM", &with_suffix, &messages);

    assert_eq!(base_body["tools"][2]["cache_control"], json!({"type": "ephemeral"}));
    assert_eq!(suffix_body["tools"][2]["cache_control"], json!({"type": "ephemeral"}),
        "cache_control must stay anchored on last session-stable tool ahead of suffix tools");
    assert!(suffix_body["tools"][3].get("cache_control").is_none());
    assert!(suffix_body["tools"][4].get("cache_control").is_none());
    assert_eq!(
        &base_body["tools"].as_array().unwrap()[0..=2],
        &suffix_body["tools"].as_array().unwrap()[0..=2],
        "cached tool prefix must remain byte-identical when suffix tools append",
    );
}
