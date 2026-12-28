//! One streamed model reply WITH tool calls, for each API wire format. The providers' own readers refuse tool calls (the
//! envelope path must never see one); this one reads them, and refuses everything that is not a plain function call:
//! server-side tools, MCP tool blocks, custom tools, the legacy `function_call`. Each reader is a state machine fed one SSE
//! frame at a time (`Parser`), so the HTTP code only moves bytes.
use super::Wire;
use crate::assistant::{usage::Usage, AssistantError};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::io::{self, BufRead, BufReader, Read};

type Fail = fn(&'static str) -> AssistantError;
type Result<T> = std::result::Result<T, AssistantError>;

/// The most text plus tool arguments one reply may carry.
const OUTPUT_CAP: usize = 4 << 20;
/// The longest SSE line or assembled event.
const FRAME_CAP: usize = 2 << 20;
/// Everything one reply may put on the wire, framing included.
const WIRE_CAP: usize = 64 << 20;
/// More parallel calls than this in one reply is not a model, it is a fault.
const MAX_CALLS: u64 = 64;

/// One call the model made. `args` is `None` when the arguments were not a JSON object: the model is told so, nothing is called.
#[derive(Debug)]
pub(super) struct ToolCall { pub id: String, pub name: String, pub args: Option<Value> }

/// One reply, read to its end.
pub(super) struct Reply {
    pub text: String,
    pub calls: Vec<ToolCall>,
    /// The assistant turn as the wire wants it back in the next request (reasoning included where the API requires it).
    pub assistant: Value,
    pub usage: Usage,
    pub model: Option<String>,
}

pub(super) trait Parser {
    fn frame(&mut self, data: &str, emit: &mut dyn FnMut(&str) -> Result<()>) -> Result<bool>;
    fn finish(self: Box<Self>) -> Result<Reply>;
}

pub(super) fn parser(wire: Wire) -> Box<dyn Parser> {
    match wire {
        Wire::Anthropic => Box::new(Messages::new(Wire::Anthropic.failer())),
        Wire::OpenAi => Box::new(Responses::new(Wire::OpenAi.failer())),
        wire => Box::new(Chat::new(wire)),
    }
}

fn io_failure(fail: Fail, err: &io::Error) -> AssistantError {
    fail(match err.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => "timeout",
        io::ErrorKind::UnexpectedEof => "truncated",
        _ => "network",
    })
}

fn generation_limit(fail: Fail) -> AssistantError {
    let mut error = fail("truncated");
    error.detail = Some("generation_limit".into());
    error
}

/// Report only valid, meaningful response frames, never an SSE comment or a
/// partial line. The body must end on a blank line; a cut frame is truncated.
pub(super) fn read(reader: impl Read, wire: Wire, check: &dyn Fn() -> Result<()>, parser: &mut dyn Parser,
    emit: &mut dyn FnMut(&str) -> Result<()>, progress: &mut dyn FnMut()) -> Result<()> {
    let fail = wire.failer();
    let mut reader = BufReader::new(reader);
    let (mut line, mut data) = (Vec::new(), String::new());
    let mut left = WIRE_CAP;
    loop {
        check()?;
        line.clear();
        let allowance = left.min(FRAME_CAP);
        let n = (&mut reader).take(allowance as u64 + 1).read_until(b'\n', &mut line).map_err(|e| io_failure(fail, &e))?;
        if n > allowance { return Err(fail("oversize")); }
        if n == 0 {
            check()?;
            return if data.is_empty() { Ok(()) } else { Err(fail("truncated")) };
        }
        if !line.ends_with(b"\n") { return Err(fail("truncated")); }
        left -= n;
        let text = std::str::from_utf8(&line[..n - 1]).map_err(|_| fail("invalid"))?;
        let text = text.strip_suffix('\r').unwrap_or(text);
        if text.is_empty() {
            if !data.is_empty() {
                let frame = std::mem::take(&mut data);
                if parser.frame(frame.strip_suffix('\n').unwrap_or(&frame), emit)? { progress(); }
            }
        } else if let Some(field) = text.strip_prefix("data:") {
            let field = field.strip_prefix(' ').unwrap_or(field);
            if data.len() + field.len() + 1 > FRAME_CAP { return Err(fail("oversize")); }
            data.push_str(field);
            data.push('\n');
        }
        // `event:`, `id:`, `retry:` and comments carry nothing the data does not already say.
    }
}

/// `text` appended to `into` and shown, within the reply's budget.
fn append(into: &mut String, bytes: &mut usize, text: &str, fail: Fail, emit: &mut dyn FnMut(&str) -> Result<()>) -> Result<()> {
    if text.is_empty() { return Ok(()); }
    *bytes += text.len();
    if *bytes > OUTPUT_CAP { return Err(fail("oversize")); }
    into.push_str(text);
    emit(text)
}

fn arguments(raw: &str) -> Option<Value> {
    let raw = if raw.trim().is_empty() { "{}" } else { raw };
    serde_json::from_str::<Value>(raw).ok().filter(Value::is_object)
}

// ---- OpenAI Responses ----

struct Responses {
    fail: Fail,
    created: bool,
    completed: bool,
    text: String,
    bytes: usize,
    output: Option<Vec<Value>>,
    model: Option<String>,
    usage: Usage,
}

impl Responses {
    fn new(fail: Fail) -> Self {
        Self { fail, created: false, completed: false, text: String::new(), bytes: 0, output: None,
            model: None, usage: Usage::default() }
    }

    fn completed(&mut self, response: &Value, emit: &mut dyn FnMut(&str) -> Result<()>) -> Result<bool> {
        let fail = self.fail;
        if self.completed || !response["error"].is_null() || response["status"] != "completed" {
            return Err(fail("invalid"));
        }
        let output = response["output"].as_array().ok_or_else(|| fail("invalid"))?.clone();
        if response.to_string().len() > OUTPUT_CAP { return Err(fail("oversize")); }
        let mut text = String::new();
        for item in &output {
            match item["type"].as_str() {
                Some("reasoning" | "function_call") => {}
                Some("message") if item["role"] == "assistant" => {
                    let content = item["content"].as_array().ok_or_else(|| fail("invalid"))?;
                    for part in content {
                        if part["type"] == "output_text" {
                            text.push_str(part["text"].as_str().ok_or_else(|| fail("invalid"))?);
                        } else {
                            return Err(fail("invalid"));
                        }
                    }
                }
                _ => return Err(fail("tool_use")),
            }
        }
        if self.text.is_empty() {
            append(&mut self.text, &mut self.bytes, &text, fail, emit)?;
        } else if self.text != text {
            return Err(fail("invalid"));
        }
        if let Some(model) = response["model"].as_str().filter(|s| !s.is_empty()) {
            self.model = Some(model.to_owned());
        }
        let usage = &response["usage"];
        if !usage.is_null() {
            if !usage.is_object() { return Err(fail("invalid")); }
            let input = usage["input_tokens"].as_u64();
            let cache_read = usage["input_tokens_details"]["cached_tokens"].as_u64();
            self.usage = Usage {
                input,
                output: usage["output_tokens"].as_u64(),
                cache_read,
                cache_miss: input.map(|n| n.saturating_sub(cache_read.unwrap_or(0))),
                ..Usage::default()
            };
        }
        self.output = Some(output);
        self.completed = true;
        Ok(true)
    }
}

/// Whether a Responses SSE event type names a server-side built-in tool or MCP event (never plain `function_call_arguments`).
fn is_responses_server_tool_event(kind: &str) -> bool {
    let Some(rest) = kind.strip_prefix("response.") else { return false };
    let head = rest.split('.').next().unwrap_or_default();
    if head == "function_call_arguments" {
        return false;
    }
    head.ends_with("_call")
        || head.contains("_call_")
        || head == "mcp_list_tools"
        || head.starts_with("mcp_approval_")
}

/// Whether a content part type in a Responses `content_part` event looks like a server-side tool block.
fn is_responses_server_tool_part(part_type: &str) -> bool {
    ["tool", "call", "mcp", "search", "computer", "shell", "code_interpreter"]
        .iter()
        .any(|word| part_type.contains(word))
}

impl Parser for Responses {
    fn frame(&mut self, data: &str, emit: &mut dyn FnMut(&str) -> Result<()>) -> Result<bool> {
        let fail = self.fail;
        if data.trim() == "[DONE]" {
            return if self.completed { Ok(false) } else { Err(fail("truncated")) };
        }
        if self.completed { return Err(fail("invalid")); }
        let event: Value = serde_json::from_str(data).map_err(|_| fail("invalid"))?;
        let kind = event["type"].as_str().unwrap_or_default();
        match kind {
            "response.output_text.delta" => {
                let delta = event["delta"].as_str().ok_or_else(|| fail("invalid"))?;
                append(&mut self.text, &mut self.bytes, delta, fail, emit)?;
                Ok(!delta.is_empty())
            }
            "response.completed" => self.completed(&event["response"], emit),
            "response.incomplete" if event["response"]["incomplete_details"]["reason"] == "max_output_tokens" => Err(generation_limit(fail)),
            "response.incomplete" => Err(fail("invalid")),
            "response.failed" | "error" => {
                let error = if kind == "error" { &event } else { &event["response"]["error"] };
                if crate::assistant::overflow::is_error(error) { Err(crate::assistant::overflow::error()) }
                else { Err(fail("invalid")) }
            }
            "response.output_item.added" | "response.output_item.done" => {
                let item = event["item"].as_object().ok_or_else(|| fail("invalid"))?;
                match item.get("type").and_then(Value::as_str) {
                    Some("reasoning" | "function_call") => Ok(false),
                    Some("message") if item.get("role").is_none_or(|r| r.is_null() || r.as_str() == Some("assistant")) => Ok(false),
                    Some("message") => Err(fail("invalid")),
                    Some(_) => Err(fail("tool_use")),
                    None => Err(fail("invalid")),
                }
            }
            "response.content_part.added" | "response.content_part.done" => {
                let part = event["part"].as_object().ok_or_else(|| fail("invalid"))?;
                match part.get("type").and_then(Value::as_str) {
                    Some("output_text" | "summary_text" | "reasoning_text") => Ok(false),
                    Some(other) if is_responses_server_tool_part(other) => Err(fail("tool_use")),
                    _ => Err(fail("invalid")),
                }
            }
            // Genuine streaming progress deltas (not user-facing text) keep the idle window alive
            // while the model thinks or streams function call arguments.
            "response.function_call_arguments.delta"
            | "response.reasoning_text.delta"
            | "response.reasoning_summary_text.delta" => {
                let delta = event["delta"].as_str().ok_or_else(|| fail("invalid"))?;
                Ok(!delta.is_empty())
            }
            "response.created" => Ok(!std::mem::replace(&mut self.created, true)),
            // Pure lifecycle metadata, annotations and keepalives are accepted without advancing
            // the idle clock so no-op frames cannot mask a stalled stream.
            "response.queued"
            | "response.in_progress"
            | "response.function_call_arguments.done"
            | "response.reasoning_text.done"
            | "response.reasoning_summary_part.added"
            | "response.reasoning_summary_part.done"
            | "response.reasoning_summary_text.done"
            | "response.output_text.done"
            | "response.output_text.annotation.added"
            | "keepalive" => Ok(false),
            other if is_responses_server_tool_event(other) => Err(fail("tool_use")),
            _ => Err(fail("invalid")),
        }
    }

    fn finish(self: Box<Self>) -> Result<Reply> {
        let fail = self.fail;
        let Some(mut output) = self.output else { return Err(fail("truncated")); };
        let mut calls = Vec::new();
        let mut ids = HashSet::new();
        for item in &mut output {
            if item["type"] != "function_call" { continue; }
            if calls.len() >= MAX_CALLS as usize { return Err(fail("oversize")); }
            let id = item["call_id"].as_str().filter(|s| !s.is_empty()).ok_or_else(|| fail("tool_use"))?;
            if !ids.insert(id.to_owned()) { return Err(fail("tool_use")); }
            let name = item["name"].as_str().filter(|s| !s.is_empty()).ok_or_else(|| fail("tool_use"))?;
            let raw = item["arguments"].as_str().ok_or_else(|| fail("tool_use"))?;
            let args = arguments(raw);
            let repair = args.is_none() || raw.trim().is_empty();
            calls.push(ToolCall { id: id.to_owned(), name: name.to_owned(), args });
            // The bridge reports malformed arguments as a tool error. Do not replay broken JSON.
            if repair { item["arguments"] = json!("{}"); }
        }
        let assistant = json!({"role":"assistant","output":output});
        Ok(Reply { text: self.text, calls, assistant, usage: self.usage, model: self.model })
    }
}

// ---- Anthropic Messages ----

enum Block {
    Text(String),
    Thinking { text: String, signature: String },
    Redacted(String),
    Tool { id: String, name: String, json: String },
}

#[derive(PartialEq)]
enum Stop { Tools, EndTurn, StopSequence }

struct Messages {
    fail: Fail,
    started: bool,
    ended: bool,
    open: bool,
    blocks: Vec<Block>,
    stop: Option<Stop>,
    bytes: usize,
    model: Option<String>,
    uncached: Option<u64>,
    usage: Usage,
}

impl Messages {
    fn new(fail: Fail) -> Self {
        Self { fail, started: false, ended: false, open: false, blocks: Vec::new(), stop: None, bytes: 0, model: None, uncached: None, usage: Usage::default() }
    }

    fn usage(&mut self, usage: &Value) -> Result<()> {
        let fail = self.fail;
        if usage.is_null() { return Ok(()); }
        if !usage.is_object() { return Err(fail("invalid")); }
        for (name, slot) in [("input_tokens", &mut self.uncached), ("output_tokens", &mut self.usage.output),
            ("cache_read_input_tokens", &mut self.usage.cache_read), ("cache_creation_input_tokens", &mut self.usage.cache_write)] {
            match usage.get(name) {
                None | Some(Value::Null) => {}
                Some(n) => *slot = Some(n.as_u64().ok_or_else(|| fail("invalid"))?),
            }
        }
        Ok(())
    }

    /// A block type that is not text, reasoning or a plain tool call: anything server-side or foreign is a tool attempt.
    fn foreign(&self, kind: &str) -> AssistantError {
        let native = ["tool", "mcp", "search", "fetch", "execution", "computer"].iter().any(|word| kind.contains(word));
        (self.fail)(if native { "tool_use" } else { "invalid" })
    }
}

impl Parser for Messages {
    fn frame(&mut self, data: &str, emit: &mut dyn FnMut(&str) -> Result<()>) -> Result<bool> {
        let fail = self.fail;
        let invalid = || fail("invalid");
        let v: Value = serde_json::from_str(data).map_err(|_| invalid())?;
        let kind = v["type"].as_str().ok_or_else(invalid)?;
        if self.ended && kind != "ping" { return Err(invalid()); }
        let index = v["index"].as_u64();
        let current = self.blocks.len().checked_sub(1);
        let mut meaningful = false;
        match kind {
            "ping" => {}
            "error" if crate::assistant::overflow::is_error(&v["error"]) => return Err(crate::assistant::overflow::error()),
            "error" => return Err(fail(match v["error"]["type"].as_str() {
                Some("authentication_error" | "permission_error") => "unauthorized",
                Some("rate_limit_error") => "rate_limited",
                Some("api_error" | "overloaded_error") => "server",
                _ => "invalid",
            })),
            "message_start" if !self.started => {
                let message = &v["message"];
                if message["role"].as_str() != Some("assistant") || !message["content"].as_array().is_some_and(Vec::is_empty) { return Err(invalid()); }
                self.model = message["model"].as_str().filter(|m| !m.is_empty()).map(str::to_owned);
                self.usage(&message["usage"])?;
                self.started = true;
                meaningful = true;
            }
            "content_block_start" if self.started && !self.open && index == Some(self.blocks.len() as u64) && self.stop.is_none() => {
                let block = &v["content_block"];
                let block_type = block["type"].as_str().ok_or_else(invalid)?;
                self.open = true;
                let made = match block_type {
                    "text" => {
                        let mut text = String::new();
                        append(&mut text, &mut self.bytes, block["text"].as_str().unwrap_or_default(), fail, emit)?;
                        Block::Text(text)
                    }
                    "thinking" => Block::Thinking { text: block["thinking"].as_str().unwrap_or_default().to_owned(), signature: block["signature"].as_str().unwrap_or_default().to_owned() },
                    "redacted_thinking" => Block::Redacted(block["data"].as_str().ok_or_else(invalid)?.to_owned()),
                    "tool_use" => {
                        // A call made by server-side code (programmatic tool calling) is not the model asking this host.
                        if block.get("caller").is_some_and(|c| c["type"].as_str().is_some_and(|t| t != "direct")) { return Err(fail("tool_use")); }
                        let (id, name) = (block["id"].as_str().unwrap_or_default(), block["name"].as_str().unwrap_or_default());
                        if id.is_empty() || name.is_empty() { return Err(invalid()); }
                        Block::Tool { id: id.to_owned(), name: name.to_owned(), json: String::new() }
                    }
                    other => return Err(self.foreign(other)),
                };
                self.blocks.push(made);
                meaningful = true;
            }
            "content_block_delta" if self.open && index == current.map(|i| i as u64) => {
                let delta = &v["delta"];
                let kind = delta["type"].as_str().ok_or_else(invalid)?;
                let bytes = &mut self.bytes;
                match (self.blocks.last_mut(), kind) {
                    (Some(Block::Text(text)), "text_delta") => {
                        let piece = delta["text"].as_str().ok_or_else(invalid)?;
                        meaningful = !piece.is_empty();
                        append(text, bytes, piece, fail, emit)?;
                    }
                    (Some(Block::Thinking { text, .. }), "thinking_delta") => {
                        let piece = delta["thinking"].as_str().ok_or_else(invalid)?;
                        *bytes += piece.len();
                        if *bytes > OUTPUT_CAP { return Err(fail("oversize")); }
                        text.push_str(piece);
                        meaningful = !piece.is_empty();
                    }
                    (Some(Block::Thinking { signature, .. }), "signature_delta") => {
                        let piece = delta["signature"].as_str().ok_or_else(invalid)?;
                        signature.push_str(piece);
                        meaningful = !piece.is_empty();
                    }
                    (Some(Block::Tool { json, .. }), "input_json_delta") => {
                        let piece = delta["partial_json"].as_str().ok_or_else(invalid)?;
                        *bytes += piece.len();
                        if *bytes > OUTPUT_CAP { return Err(fail("oversize")); }
                        json.push_str(piece);
                        meaningful = !piece.is_empty();
                    }
                    (Some(Block::Text(_)), "citations_delta") => {}
                    _ => return Err(invalid()),
                }
            }
            "content_block_stop" if self.open && index == current.map(|i| i as u64) => { self.open = false; meaningful = true; }
            "message_delta" if self.started && !self.open => {
                let reason = v["delta"]["stop_reason"].as_str();
                // An empty message is only meaningful as an end_turn, and still needs message_stop.
                if self.blocks.is_empty() && (reason != Some("end_turn") || self.stop.is_some()) { return Err(invalid()); }
                match reason {
                    Some("end_turn") => self.stop = Some(Stop::EndTurn),
                    Some("stop_sequence") => self.stop = Some(Stop::StopSequence),
                    Some("tool_use") => self.stop = Some(Stop::Tools),
                    Some("max_tokens" | "model_context_window_exceeded") => return Err(generation_limit(fail)),
                    Some("pause_turn") => return Err(fail("tool_use")),
                    None if v["delta"]["stop_reason"].is_null() => {}
                    _ => return Err(invalid()),
                }
                self.usage(&v["usage"])?;
                meaningful = reason.is_some();
            }
            "message_stop" if self.stop.is_some() && !self.open => { self.ended = true; meaningful = true; }
            _ => return Err(invalid()),
        }
        Ok(meaningful)
    }

    fn finish(self: Box<Self>) -> Result<Reply> {
        let fail = self.fail;
        let (Some(stop), true) = (self.stop.as_ref(), self.ended) else { return Err(fail("truncated")) };
        let mut usage = self.usage;
        usage.cache_miss = self.uncached.zip(usage.cache_write).and_then(|(a, b)| a.checked_add(b));
        usage.input = usage.cache_miss.zip(usage.cache_read).and_then(|(a, b)| a.checked_add(b));
        let (mut text, mut calls, mut content) = (String::new(), Vec::new(), Vec::new());
        for block in &self.blocks {
            match block {
                Block::Text(t) => if !t.is_empty() { text.push_str(t); content.push(json!({"type":"text","text":t})); },
                Block::Thinking { text, signature } => content.push(json!({"type":"thinking","thinking":text,"signature":signature})),
                Block::Redacted(data) => content.push(json!({"type":"redacted_thinking","data":data})),
                Block::Tool { id, name, json } => {
                    let args = arguments(json);
                    content.push(json!({"type":"tool_use","id":id,"name":name,"input":args.clone().unwrap_or_else(|| Value::Object(Map::new()))}));
                    calls.push(ToolCall { id: id.clone(), name: name.clone(), args });
                }
            }
        }
        match stop {
            Stop::Tools if calls.is_empty() => return Err(fail("invalid")),
            Stop::EndTurn | Stop::StopSequence if !calls.is_empty() => return Err(fail("invalid")),
            // A complete but silent end_turn carries usage. Only the runner knows whether a
            // presentation tool already supplied the answer or a continuation is needed.
            Stop::StopSequence if text.trim().is_empty() => return Err(fail("invalid")),
            _ => {}
        }
        Ok(Reply { text, calls, assistant: json!({"role":"assistant","content":content}), usage, model: self.model })
    }
}

// ---- OpenAI-compatible Chat Completions (OpenAI, DeepSeek) ----

#[derive(Default)]
struct Partial { id: String, name: String, args: String }

struct Chat {
    wire: Wire,
    fail: Fail,
    done: bool,
    finish: Option<String>,
    text: String,
    reasoning: String,
    calls: BTreeMap<u64, Partial>,
    bytes: usize,
    model: Option<String>,
    usage: Usage,
}

impl Chat {
    fn new(wire: Wire) -> Self {
        Self { wire, fail: wire.failer(), done: false, finish: None, text: String::new(), reasoning: String::new(), calls: BTreeMap::new(), bytes: 0, model: None, usage: Usage::default() }
    }
}

impl Parser for Chat {
    fn frame(&mut self, data: &str, emit: &mut dyn FnMut(&str) -> Result<()>) -> Result<bool> {
        let fail = self.fail;
        let invalid = || fail("invalid");
        if self.done { return Err(invalid()); }
        if data.trim() == "[DONE]" {
            self.done = true;
            return Ok(true);
        }
        let v: Value = serde_json::from_str(data).map_err(|_| invalid())?;
        if !v["error"].is_null() || v["type"] == "error" {
            if crate::assistant::overflow::is_error(&v["error"]) { return Err(crate::assistant::overflow::error()); }
            return Err(invalid());
        }
        if let Some(model) = v["model"].as_str().filter(|m| !m.is_empty()) { self.model = Some(model.to_owned()); }
        let reported = &v["usage"];
        if reported.is_object() {
            let n = |k: &str| reported[k].as_u64();
            self.usage = Usage {
                input: n("prompt_tokens"),
                output: n("completion_tokens"),
                cache_read: reported["prompt_tokens_details"]["cached_tokens"].as_u64().or_else(|| n("prompt_cache_hit_tokens")),
                cache_miss: n("prompt_cache_miss_tokens"),
                ..Usage::default()
            }.with_derived_miss();
        } else if !reported.is_null() { return Err(invalid()); }
        let choices = v["choices"].as_array().ok_or_else(invalid)?;
        let [choice] = choices.as_slice() else { return if choices.is_empty() && reported.is_object() { Ok(false) } else { Err(invalid()) }; };
        if choice["index"].as_u64().unwrap_or(0) != 0 || self.finish.is_some() && !choice["delta"].as_object().is_none_or(Map::is_empty) { return Err(invalid()); }
        let delta = &choice["delta"];
        if !delta.is_object() { return Err(invalid()); }
        let mut meaningful = false;
        if !delta["function_call"].is_null() { return Err(fail("tool_use")); }
        if !delta["refusal"].is_null() && delta["refusal"].as_str() != Some("") { return Err(invalid()); }
        if let Some(text) = delta["content"].as_str() {
            meaningful |= !text.is_empty();
            append(&mut self.text, &mut self.bytes, text, fail, emit)?;
        }
        else if !delta["content"].is_null() { return Err(invalid()); }
        if let Some(thought) = delta["reasoning_content"].as_str() {
            self.bytes += thought.len();
            if self.bytes > OUTPUT_CAP { return Err(fail("oversize")); }
            self.reasoning.push_str(thought);
            meaningful |= !thought.is_empty();
        }
        match &delta["tool_calls"] {
            Value::Null => {}
            Value::Array(items) => for item in items {
                // Only `function` calls exist for this host; a custom or any other tool kind is refused whole.
                if item.get("type").is_some_and(|t| t.as_str() != Some("function")) || item.get("custom").is_some() { return Err(fail("tool_use")); }
                let index = item["index"].as_u64().filter(|i| *i < MAX_CALLS).ok_or_else(invalid)?;
                let call = self.calls.entry(index).or_default();
                if let Some(id) = item["id"].as_str().filter(|s| !s.is_empty()) { call.id = id.to_owned(); meaningful = true; }
                if let Some(name) = item["function"]["name"].as_str().filter(|s| !s.is_empty()) { call.name = name.to_owned(); meaningful = true; }
                if let Some(piece) = item["function"]["arguments"].as_str() {
                    self.bytes += piece.len();
                    if self.bytes > OUTPUT_CAP { return Err(fail("oversize")); }
                    call.args.push_str(piece);
                    meaningful |= !piece.is_empty();
                }
            },
            _ => return Err(invalid()),
        }
        match choice["finish_reason"].as_str() {
            None if choice["finish_reason"].is_null() => {}
            Some("stop" | "tool_calls") => { self.finish = choice["finish_reason"].as_str().map(str::to_owned); meaningful = true; }
            Some("length") => return Err(generation_limit(fail)),
            Some("function_call") => return Err(fail("tool_use")),
            _ => return Err(invalid()),
        }
        Ok(meaningful)
    }

    fn finish(self: Box<Self>) -> Result<Reply> {
        let fail = self.fail;
        if self.finish.is_none() { return Err(fail("truncated")); }
        let mut calls = Vec::new();
        for call in self.calls.values() {
            if call.id.is_empty() || call.name.is_empty() { return Err(fail("invalid")); }
            calls.push(ToolCall { id: call.id.clone(), name: call.name.clone(), args: arguments(&call.args) });
        }
        if calls.is_empty() && self.finish.as_deref() != Some("stop") { return Err(fail("invalid")); }
        let mut assistant = json!({"role":"assistant","content": if self.text.is_empty() { Value::Null } else { json!(self.text) }});
        if !calls.is_empty() {
            // The arguments go back as the object they parsed to; anything else goes back empty.
            assistant["tool_calls"] = calls.iter().map(|c| {
                let arguments = c.args.as_ref().map_or_else(|| "{}".to_owned(), Value::to_string);
                json!({"id":c.id,"type":"function","function":{"name":c.name,"arguments":arguments}})
            }).collect();
            // DeepSeek's thinking mode wants the reasoning of a tool-calling turn back with it; nothing else ever sees it.
            if self.wire == Wire::Deepseek && !self.reasoning.is_empty() { assistant["reasoning_content"] = json!(self.reasoning); }
        }
        Ok(Reply { text: self.text, calls, assistant, usage: self.usage, model: self.model })
    }
}

#[cfg(test)]
mod responses_tests {
    use super::*;
    use crate::assistant::native_api::Wire;

    #[test]
    fn responses_only_finishes_on_completed_and_keeps_tool_call_and_encrypted_history() {
        let mut parser = parser(Wire::OpenAi);
        let mut visible = String::new();
        let mut emit = |text: &str| -> Result<()> { visible.push_str(text); Ok(()) };
        assert!(parser.frame(r#"{"type":"response.output_text.delta","delta":"Checking "}"#, &mut emit).unwrap());
        assert!(parser.frame(r#"{"type":"response.function_call_arguments.delta","delta":"{\"x\":1}"}"#, &mut emit).unwrap());
        let done = json!({"type":"response.completed","response":{
            "status":"completed","model":"gpt-6.1-sol",
            "output":[
                {"type":"reasoning","encrypted_content":"opaque"},
                {"type":"message","role":"assistant","content":[{"type":"output_text","text":"Checking "}]},
                {"type":"function_call","call_id":"call_1","name":"echo","arguments":"{\"x\":1}"}
            ],
            "usage":{"input_tokens":7,"output_tokens":3,"input_tokens_details":{"cached_tokens":2}}
        }}).to_string();
        assert!(parser.frame(&done, &mut emit).unwrap());
        let reply = parser.finish().unwrap();
        assert_eq!(visible, "Checking ");
        assert_eq!(reply.text, "Checking ");
        assert_eq!(reply.model.as_deref(), Some("gpt-6.1-sol"));
        assert_eq!(reply.calls.len(), 1);
        assert_eq!(reply.calls[0].id, "call_1");
        assert_eq!(reply.calls[0].args, Some(json!({"x":1})));
        assert_eq!(reply.assistant["output"][0]["encrypted_content"], "opaque");
        assert_eq!(reply.usage.input, Some(7));
        assert_eq!(reply.usage.cache_read, Some(2));
        assert_eq!(reply.usage.cache_miss, Some(5));
    }

    #[test]
    fn responses_does_not_accept_done_or_an_incomplete_response_as_a_final_answer() {
        let mut first = parser(Wire::OpenAi);
        let mut emit = |_text: &str| -> Result<()> { Ok(()) };
        assert_eq!(first.frame("[DONE]", &mut emit).unwrap_err().code, "truncated");

        let mut second = parser(Wire::OpenAi);
        assert_eq!(second.frame(r#"{"type":"response.incomplete","response":{"status":"incomplete","incomplete_details":{"reason":"max_output_tokens"}}}"#, &mut emit).unwrap_err().code, "truncated");

        let mut third = parser(Wire::OpenAi);
        let refusal = json!({"type":"response.completed","response":{"status":"completed","output":[
            {"type":"message","role":"assistant","content":[{"type":"refusal","refusal":"private refusal text"}]}
        ]}}).to_string();
        assert_eq!(third.frame(&refusal, &mut emit).unwrap_err().code, "invalid");
    }

    #[test]
    fn responses_bounds_private_output_even_when_it_is_not_user_visible() {
        let mut parser = parser(Wire::OpenAi);
        let mut emit = |_text: &str| -> Result<()> { Ok(()) };
        assert_eq!(parser.frame(r#"{"type":"response.created"}"#, &mut emit).unwrap(), true);
        let response = json!({"type":"response.completed","response":{"status":"completed","output":[
            {"type":"reasoning","encrypted_content":"x".repeat(OUTPUT_CAP + 1)}
        ]}}).to_string();
        assert_eq!(parser.frame(&response, &mut emit).unwrap_err().code, "oversize");
    }

    #[test]
    fn duplicate_response_call_ids_fail_before_any_call_can_be_dispatched() {
        let mut parser = parser(Wire::OpenAi);
        let mut emit = |_text: &str| -> Result<()> { Ok(()) };
        let response = json!({"type":"response.completed","response":{"status":"completed","output":[
            {"type":"function_call","call_id":"same","name":"echo","arguments":"{}"},
            {"type":"function_call","call_id":"same","name":"echo","arguments":"{}"}
        ]}}).to_string();
        assert_eq!(parser.frame(&response, &mut emit).unwrap(), true);
        assert_eq!(parser.finish().err().unwrap().code, "tool_use");
    }

    #[test]
    fn responses_fails_fast_on_server_side_tool_items_and_events() {
        let mut emit = |_text: &str| -> Result<()> { Ok(()) };
        for item_type in [
            "web_search_call",
            "code_interpreter_call",
            "file_search_call",
            "mcp_call",
            "computer_call",
            "local_shell_call",
            "shell_call",
            "custom_tool_call",
            "apply_patch_call",
            "image_generation_call",
        ] {
            for event_type in ["response.output_item.added", "response.output_item.done"] {
                let mut parser = parser(Wire::OpenAi);
                let frame = json!({"type": event_type, "item": {"type": item_type}}).to_string();
                assert_eq!(parser.frame(&frame, &mut emit).unwrap_err().code, "tool_use", "{event_type} {item_type}");
            }
        }
        for event_type in [
            "response.web_search_call.in_progress",
            "response.file_search_call.searching",
            "response.code_interpreter_call_code.delta",
            "response.mcp_call.in_progress",
            "response.mcp_call_arguments.delta",
            "response.mcp_list_tools.in_progress",
            "response.mcp_approval_request",
            "response.custom_tool_call_input.delta",
            "response.image_generation_call.generating",
        ] {
            let mut parser = parser(Wire::OpenAi);
            let frame = json!({"type": event_type}).to_string();
            assert_eq!(parser.frame(&frame, &mut emit).unwrap_err().code, "tool_use", "{event_type}");
        }
    }

    #[test]
    fn responses_fails_fast_on_refusal_and_disallowed_content_parts_and_roles() {
        let mut emit = |_text: &str| -> Result<()> { Ok(()) };
        for event_type in ["response.content_part.added", "response.content_part.done"] {
            let mut refusal_parser = parser(Wire::OpenAi);
            let refusal = json!({"type": event_type, "part": {"type": "refusal", "refusal": "no"}}).to_string();
            assert_eq!(refusal_parser.frame(&refusal, &mut emit).unwrap_err().code, "invalid", "{event_type}");

            let mut tool_part = parser(Wire::OpenAi);
            let mcp = json!({"type": event_type, "part": {"type": "mcp_call"}}).to_string();
            assert_eq!(tool_part.frame(&mcp, &mut emit).unwrap_err().code, "tool_use", "{event_type}");
        }
        let mut bad_role = parser(Wire::OpenAi);
        let frame = json!({"type": "response.output_item.added", "item": {"type": "message", "role": "user"}}).to_string();
        assert_eq!(bad_role.frame(&frame, &mut emit).unwrap_err().code, "invalid");
    }

    #[test]
    fn responses_allowlist_distinguishes_progress_deltas_noops_and_unknown_events() {
        let mut parser = parser(Wire::OpenAi);
        let mut visible = String::new();
        let mut emit = |text: &str| -> Result<()> { visible.push_str(text); Ok(()) };

        assert_eq!(parser.frame(r#"{"type":"response.created"}"#, &mut emit).unwrap(), true);
        assert_eq!(parser.frame(r#"{"type":"response.created"}"#, &mut emit).unwrap(), false);
        assert_eq!(parser.frame(r#"{"type":"response.queued"}"#, &mut emit).unwrap(), false);
        assert_eq!(parser.frame(r#"{"type":"response.in_progress"}"#, &mut emit).unwrap(), false);
        assert_eq!(parser.frame(r#"{"type":"keepalive"}"#, &mut emit).unwrap(), false);
        assert_eq!(parser.frame(r#"{"type":"response.output_item.added","item":{"type":"reasoning"}}"#, &mut emit).unwrap(), false);
        assert_eq!(parser.frame(r#"{"type":"response.output_item.added","item":{"type":"function_call","call_id":"c1","name":"echo"}}"#, &mut emit).unwrap(), false);
        assert_eq!(parser.frame(r#"{"type":"response.output_item.added","item":{"type":"message","role":"assistant"}}"#, &mut emit).unwrap(), false);
        assert_eq!(parser.frame(r#"{"type":"response.output_item.added","item":{"type":"message"}}"#, &mut emit).unwrap(), false);
        assert_eq!(parser.frame(r#"{"type":"response.content_part.added","part":{"type":"output_text","text":""}}"#, &mut emit).unwrap(), false);
        assert_eq!(parser.frame(r#"{"type":"response.content_part.added","part":{"type":"summary_text","text":""}}"#, &mut emit).unwrap(), false);
        assert_eq!(parser.frame(r#"{"type":"response.content_part.added","part":{"type":"reasoning_text","text":""}}"#, &mut emit).unwrap(), false);
        assert_eq!(parser.frame(r#"{"type":"response.reasoning_summary_part.added"}"#, &mut emit).unwrap(), false);
        assert_eq!(parser.frame(r#"{"type":"response.reasoning_summary_text.delta","delta":"thinking"}"#, &mut emit).unwrap(), true);
        assert_eq!(parser.frame(r#"{"type":"response.reasoning_summary_text.delta","delta":""}"#, &mut emit).unwrap(), false);
        assert_eq!(parser.frame(r#"{"type":"response.reasoning_text.delta","delta":"more"}"#, &mut emit).unwrap(), true);
        assert_eq!(parser.frame(r#"{"type":"response.reasoning_summary_text.done"}"#, &mut emit).unwrap(), false);
        assert_eq!(parser.frame(r#"{"type":"response.reasoning_summary_part.done"}"#, &mut emit).unwrap(), false);
        assert_eq!(parser.frame(r#"{"type":"response.reasoning_text.done"}"#, &mut emit).unwrap(), false);
        assert_eq!(parser.frame(r#"{"type":"response.output_text.annotation.added","annotation":{}}"#, &mut emit).unwrap(), false);
        assert_eq!(parser.frame(r#"{"type":"response.output_text.done"}"#, &mut emit).unwrap(), false);
        assert_eq!(parser.frame(r#"{"type":"response.function_call_arguments.done"}"#, &mut emit).unwrap(), false);
        assert!(visible.is_empty());

        assert_eq!(parser.frame(r#"{"type":"response.unknown_event"}"#, &mut emit).unwrap_err().code, "invalid");
    }
}
