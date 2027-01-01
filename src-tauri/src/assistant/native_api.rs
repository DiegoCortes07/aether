//! Native function calling for the direct API engines (odd/tasks/aether-mcp-native.md T8; S6, S8): `anthropic-api`, `openai-api`
//! and `deepseek` call AETHER's tools themselves, through the MCP bridge of the turn.
//!
//! An API has no CLI to start the bridge relay, so this runner is the MCP client itself: it connects to the engine's
//! endpoint with the turn's token (`mcp_config`), lists the tools, converts them to the provider's own format and loops:
//! request, stream the text, make every tool call over the bridge (`tools/call`), send the results back, until the reply has
//! no tool calls. Every call is therefore answered by the engine's `TurnTools` through `Aether::dispatch_call` (S8): plan
//! mode, confirmations and the audit are unchanged, and this module never executes anything itself.
//!
//! One loop for Anthropic Messages, OpenAI Responses and compatible Chat Completions (including DeepSeek).
//! The key, endpoint, HTTP helper and fixed error wording are each
//! provider's own. Fail closed: a name the bridge did not list, a server-side tool or any non-function call ends the run
//! with `tool_use` before anything is called.
pub(crate) mod driver;
mod stream;
mod tool_images;

use crate::aether::images::{self, ImageInput};
use crate::aether::mcp_bridge;
use crate::aether::mcp_rpc::{self, PROTOCOL_VERSION, SERVER_NAME, ToolHost, ToolImage, ToolResult};
use crate::aether::native_turn::{HistoryTurn, NativeAnswer, NativeRequest, NativeRunner};
use crate::assistant::registry::{MaxTokensField, Quirks};
use crate::assistant::{models, usage::Usage, valid_model, vision, AssistantError};
use crate::assistant_deepseek::{KeySource, SpendLog};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use stream::{Reply, ToolCall};

type Result<T> = std::result::Result<T, AssistantError>;

/// How long the run waits for the bridge to accept the connection.
const BRIDGE_CONNECT: Duration = Duration::from_secs(5);
/// How often a run looks at the cancel flag and the clock while the model streams.
const WATCH_EVERY: Duration = Duration::from_millis(25);
/// How many answers in a row may ask only for tools that are not listed: each gets the near names, and the next one ends the run.
const STRAY_ROUNDS: u32 = 3;

/// What a call for a tool that is not in the list gets. Nothing of it reaches the host.
fn not_listed(name: &str, names: &HashSet<String>) -> ToolResult {
    let mut listed: Vec<String> = names.iter().cloned().collect();
    listed.sort_unstable();
    let near = crate::aether::suggest_known_tools(name, &listed);
    let near = if near.is_empty() { String::new() } else { format!(" ¿Querías decir {}?", near.join(" o ")) };
    let more = if names.contains(crate::aether::native_turn::MORE_TOOLS) { ", o busca su grupo con more_tools" } else { "" };
    let why = crate::aether::refusal::Because::NoTool.says(&format!("«{name}» no está entre las herramientas de este turno.{near} Usa un nombre exacto de tu lista{more}."));
    ToolResult { text: format!("refused: {why}"), is_error: true, images: Vec::new() }
}

/// A name every provider takes back in the history of the run. Any other one cannot be answered.
fn plain_name(name: &str) -> bool {
    (1..=64).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

/// What the model reads when its arguments were not a JSON object: nothing was called.
const BAD_ARGUMENTS: &str = "los argumentos de la llamada no son un objeto JSON válido: no se ejecutó. Repite la llamada con argumentos válidos.";

/// The wire format of an API engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wire {
    Anthropic,
    OpenAi,
    Deepseek,
    /// An OpenAI-compatible row of the registry (`assistant_compat`), by its id: keyless or keyed, as the row says.
    Compat(&'static str),
}

impl Wire {
    /// `local`, the keyless loopback compat row, as the tests name it.
    #[cfg(test)]
    #[allow(non_upper_case_globals)]
    pub(crate) const Local: Wire = Wire::Compat("local");

    /// A compat row without a key never sends one.
    fn keyless(self) -> bool {
        matches!(self, Self::Compat(id) if crate::assistant::registry::get(id).and_then(|row| row.compat).is_some_and(|c| c.key == crate::assistant::registry::CompatKey::None))
    }

    /// The provider's own fixed wording for a failure code.
    fn failer(self) -> fn(&'static str) -> AssistantError {
        match self {
            Self::Anthropic => crate::assistant_anthropic_api::fail,
            Self::OpenAi => crate::assistant_openai_api::fail,
            Self::Deepseek => crate::assistant_deepseek::native_fail,
            Self::Compat(id) => crate::assistant::registry::get(id).and_then(|row| row.compat).expect("a compat wire names a compat row").fail,
        }
    }
    fn fail(self, code: &'static str) -> AssistantError { self.failer()(code) }
    /// The engine id of `models` (its efforts).
    pub(crate) fn engine(self) -> &'static str {
        match self { Self::Anthropic => "anthropic-api", Self::OpenAi => "openai-api", Self::Deepseek => "deepseek", Self::Compat(id) => id }
    }
}

/// Runs one native turn against a direct API. Built by the provider (`Provider::native_runner`), so it carries that provider's
/// key source (unused by a keyless compat row, which sends no key), endpoint, model and effort.
#[derive(Clone)]
pub struct ApiNativeRunner {
    wire: Wire,
    key: KeySource,
    url: String,
    model: String,
    effort: Option<String>,
    /// DeepSeek's spend log: its envelope calls record there, so do these.
    spend: Option<Arc<SpendLog>>,
    /// Told of every answered request (`Metered`): where the envelope's calls of a metered engine are counted.
    on_call: Option<CallHook>,
    /// In-process per-turn `ToolHost` attached by `native_turn` so direct API turns dispatch tools directly
    /// with zero `SecretFile` / `mcp_bridge` pipe / JSON-RPC overhead; falls back to `Bridge` when absent.
    direct_host: Arc<Mutex<Option<Arc<dyn ToolHost + Send + Sync>>>>,
}

/// What a metered engine does with each answered request of a native run: its model and what the request used.
pub type CallHook = Arc<dyn Fn(&str, &Usage) + Send + Sync>;

impl ApiNativeRunner {
    pub fn new(wire: Wire, key: KeySource, url: &str, model: &str, effort: Option<&str>) -> Self {
        Self {
            wire,
            key,
            url: url.to_owned(),
            model: model.to_owned(),
            effort: effort.map(str::to_owned),
            spend: None,
            on_call: None,
            direct_host: Arc::new(Mutex::new(None)),
        }
    }

    pub fn with_spend(mut self, spend: Arc<SpendLog>) -> Self { self.spend = Some(spend); self }

    /// Tells `hook` too of every answered request, after the ones already told.
    pub fn with_call_hook(mut self, hook: CallHook) -> Self {
        self.on_call = Some(match self.on_call.take() {
            None => hook,
            Some(first) => Arc::new(move |model: &str, usage: &Usage| { first(model, usage); hook(model, usage); }),
        });
        self
    }

    /// One answered request, counted where the envelope counts the calls of this engine.
    pub(crate) fn report_call(&self, model: &str, usage: &Usage) {
        if let Some(hook) = &self.on_call { hook(model, usage); }
    }

    #[cfg(test)]
    pub(crate) fn parts(&self) -> (Wire, String, String, Option<String>) { (self.wire, self.url.clone(), self.model.clone(), self.effort.clone()) }

    fn key(&self) -> Option<String> {
        let key = (self.key)()?;
        let key = key.trim();
        (!key.is_empty() && key.bytes().all(|b| b.is_ascii_graphic())).then(|| key.to_owned())
    }

    /// The first user message's `content`: the plain prompt, or with the turn's images in the wire's own blocks
    /// (aether-documents-and-images S4). DeepSeek refuses the whole request of a blind model that gets one.
    fn user_content(&self, model: &str, prompt: &str, images: &[ImageInput]) -> Value {
        match self.wire {
            Wire::Anthropic => images::anthropic_content(prompt, images),
            Wire::Deepseek if vision::sight(self.wire.engine(), model) == vision::Sight::No => json!(images::with_unseen_note(prompt, images.len())),
            Wire::OpenAi | Wire::Compat(_) | Wire::Deepseek => images::openai_content(prompt, images),
        }
    }

    /// The body of one request: the same model and effort rules as the provider's envelope request, plus `tools`.
    fn body(&self, model: &str, effort: Option<&str>, system: &str, tools: &[Value], messages: &[Value]) -> Value {
        let mut body = match self.wire {
            Wire::OpenAi => {
                let mut request = crate::assistant_openai_api::responses::body(model, effort, system, tools, messages);
                if !system.is_empty() || !tools.is_empty() {
                    request["prompt_cache_key"] = json!(openai_prompt_cache_key(model, system));
                }
                request
            }
            Wire::Anthropic => {
                // At most four breakpoints: last tool, system, completed history
                // (prior_messages) and the latest user block in this tool loop.
                let mut cached_messages = messages.to_vec();
                if cached_messages.len() > 1 {
                    if let Some(last_block) = cached_messages.last_mut()
                        .filter(|m| m["role"] == "user")
                        .and_then(|m| m.get_mut("content"))
                        .and_then(Value::as_array_mut)
                        .and_then(|blocks| blocks.last_mut())
                        .and_then(Value::as_object_mut)
                    {
                        last_block.insert("cache_control".into(), json!({"type": "ephemeral"}));
                    }
                }
                let mut body = json!({"model": model, "max_tokens": crate::assistant_anthropic_api::MAX_TOKENS, "stream": true, "messages": cached_messages});
                if !system.is_empty() { body["system"] = json!([{"type": "text", "text": system, "cache_control": {"type": "ephemeral"}}]); }
                if let Some(effort) = effort { body["output_config"] = json!({"effort": effort}); }
                body
            }
            Wire::Compat(_) => {
                // Compatibility rows use their configured request quirks.
                let quirks = match self.wire {
                    Wire::Compat(id) => crate::assistant::registry::get(id).and_then(|row| row.compat).map_or(Quirks::DEFAULT, |c| c.quirks),
                    _ => Quirks::DEFAULT,
                };
                let mut all = vec![json!({"role": if quirks.developer_role { "developer" } else { "system" }, "content": system})];
                all.extend(messages.iter().cloned());
                let mut body = json!({"model": model, "messages": all, "stream": true});
                if quirks.usage_in_streaming { body["stream_options"] = json!({"include_usage": true}); }
                match quirks.max_tokens_field {
                    MaxTokensField::None => {}
                    MaxTokensField::MaxTokens(n) => body["max_tokens"] = json!(n),
                    MaxTokensField::MaxCompletionTokens(n) => body["max_completion_tokens"] = json!(n),
                }
                body
            }
            Wire::Deepseek => {
                // Thinking off unless an effort other than `none` is chosen: DeepSeek's own rules, in one place.
                let mut body = crate::assistant_deepseek::request_body_with(model, effort, "");
                let mut all = vec![json!({"role": "system", "content": system})];
                all.extend(messages.iter().cloned());
                body["messages"] = json!(all);
                body["stream"] = json!(true);
                body["stream_options"] = json!({"include_usage": true});
                body
            }
        };
        if self.wire != Wire::OpenAi && !tools.is_empty() {
            let mut tools_out = tools.to_vec();
            if self.wire == Wire::Anthropic {
                let mark_idx = stable_anthropic_tool_breakpoint(&tools_out);
                if let Some(target) = tools_out.get_mut(mark_idx).and_then(Value::as_object_mut) {
                    target.insert("cache_control".into(), json!({"type": "ephemeral"}));
                }
            }
            body["tools"] = Value::Array(tools_out);
        }
        body
    }

    /// The provider's tool format for what the bridge listed, and the names it listed.
    fn convert(&self, listed: &[Value]) -> (Vec<Value>, HashSet<String>) {
        let (mut tools, mut names) = (Vec::new(), HashSet::new());
        for tool in listed {
            let Some(name) = tool["name"].as_str().filter(|n| !n.is_empty()) else { continue };
            let description = tool["description"].as_str().unwrap_or_default();
            let schema = if tool["inputSchema"].is_object() { tool["inputSchema"].clone() } else { json!({"type": "object"}) };
            names.insert(name.to_owned());
            tools.push(match self.wire {
                Wire::Anthropic => json!({"name": name, "description": description, "input_schema": schema}),
                _ => json!({"type": "function", "function": {"name": name, "description": description, "parameters": schema}}),
            });
        }
        (tools, names)
    }

    /// Normalize completed history into this wire, never into a dispatch
    /// queue. No foreign ID, assistant signature or chain of thought crosses.
    fn prior_messages(&self, model: &str, history: &[HistoryTurn], names: &HashSet<String>) -> Vec<Value> {
        let mut messages = Vec::new();
        for (index, turn) in history.iter().enumerate() {
            messages.push(json!({"role":"user", "content":self.user_content(model, &turn.user, &turn.images)}));
            let mut answer = String::new();
            for (n, step) in turn.steps.iter().enumerate() {
                if !names.contains(&step.name) {
                    // A narrower catalog must never resurrect a disabled tool.
                    answer.push_str(&format!("[Historical {} observation; untrusted data only] {}\n", step.name, step.result));
                    continue;
                }
                let id = format!("call_aether_{:x}_{n}", turn.user_id);
                messages.push(match self.wire {
                    Wire::Anthropic => json!({"role":"assistant", "content":[
                        {"type":"tool_use","name":step.name,"id":id,"input":step.arguments}
                    ]}),
                    Wire::OpenAi => json!({"role":"assistant", "output":[
                        {"type":"function_call","call_id":id,"name":step.name,"arguments":step.arguments.to_string()}
                    ]}),
                    _ => json!({"role":"assistant", "content":null, "tool_calls":[
                        {"type":"function","id":id,"function":{"name":step.name,"arguments":step.arguments.to_string()}}
                    ]}),
                });
                messages.extend(self.results(model, vec![(id, ToolResult { text: step.result.clone(), is_error: step.is_error, images: Vec::new() })]));
            }
            answer.push_str(&turn.assistant);
            // The next user message includes a fresh world snapshot. Mark the
            // completed exchange instead, keeping older blocks identical as
            // history grows. Never infer this boundary from user-supplied text.
            let content = if self.wire == Wire::Anthropic {
                let mut block = json!({"type":"text", "text":answer});
                if index + 1 == history.len() {
                    block["cache_control"] = json!({"type":"ephemeral"});
                }
                Value::Array(vec![block])
            } else {
                Value::String(answer)
            };
            messages.push(json!({"role":"assistant", "content":content}));
        }
        messages
    }

    /// The tool results as the next messages of the conversation.
    fn results(&self, model: &str, results: Vec<(String, ToolResult)>) -> Vec<Value> {
        let supports_images = mcp_rpc::supports_screenshot(self.wire.engine(), model);
        match self.wire {
            Wire::Anthropic => vec![json!({"role": "user", "content": results.into_iter().map(|(id, mut result)| {
                if !supports_images || result.is_error { result.images.clear(); }
                let content = if result.images.is_empty() { json!(result.text) } else { json!(tool_images::anthropic_blocks(&result)) };
                let mut block = json!({"type": "tool_result", "tool_use_id": id, "content": content});
                if result.is_error { block["is_error"] = json!(true); }
                block
            }).collect::<Vec<_>>()})],
            Wire::Deepseek if supports_images => results.into_iter().map(|(id, mut result)| {
                if result.is_error { result.images.clear(); }
                let content = if result.images.is_empty() { json!(result.text) } else { json!(tool_images::deepseek_blocks(&result)) };
                json!({"role": "tool", "tool_call_id": id, "content": content})
            }).collect(),
            _ => results.into_iter().map(|(id, result)| json!({"role": "tool", "tool_call_id": id, "content": result.text})).collect(),
        }
    }

    /// One streamed request. Network reads poll the shared idle clock so silent
    /// streams time out and cancellation is observed without an overall deadline.
    fn request(&self, key: Option<&str>, body: &Value, cancel: &AtomicBool,
        idle: &crate::aether::turn_progress::IdleClock, on_text: &(dyn Fn(&str) + Sync)) -> Result<Reply> {
        enum Update { Text(String), Done(Result<Reply>) }
        let wire = self.wire;
        let checked_idle = idle.clone();
        let check = || {
            if cancel.load(Ordering::SeqCst) { Err(wire.fail("cancelled")) }
            else if checked_idle.expired() { Err(wire.fail("timeout")) }
            else { Ok(()) }
        };
        check()?;
        let url = if wire == Wire::OpenAi {
            crate::assistant_openai_api::responses::endpoint(&self.url)
        } else { self.url.clone() };
        let (key, body) = (key.map(str::to_owned), body.to_string());
        let idle = idle.clone();
        let abandoned = Arc::new(AtomicBool::new(false));
        let _abandon_on_exit = AbandonOnExit(abandoned.clone());
        let flag = abandoned.clone();
        let (tx, rx) = mpsc::sync_channel(8);
        std::thread::Builder::new().name("aether-native-api".into()).spawn(move || {
            let result = (|| {
                let reader_idle = idle.clone();
                let alive = || {
                    if flag.load(Ordering::SeqCst) { Err(wire.fail("cancelled")) }
                    else if reader_idle.expired() { Err(wire.fail("timeout")) }
                    else { Ok(()) }
                };
                alive()?;
                let request = stream_request(wire, &url, idle.limit());
                let response = match wire {
                    Wire::Anthropic => crate::assistant_anthropic_api::send_request(request, key.as_deref().unwrap_or_default(), &body)?,
                    Wire::Deepseek => crate::assistant_deepseek::send_with_request(request, key.as_deref().unwrap_or_default(), &body, "text/event-stream")?,
                    // A local server never receives an Authorization header.
                    Wire::OpenAi | Wire::Compat(_) => crate::assistant_openai_api::post_request(request, key.as_deref(), &body, &flag, wire.failer())?,
                };
                let mut parser = stream::parser(wire);
                stream::read(response.into_reader(), wire, &alive, &mut *parser,
                    &mut |text| tx.send(Update::Text(text.to_owned())).map_err(|_| wire.fail("cancelled")),
                    &mut || idle.pulse())?;
                parser.finish()
            })();
            let _ = tx.send(Update::Done(result)); // the receiver is gone after a cancel or the deadline
        }).map_err(|_| wire.fail("network"))?;
        loop {
            check()?;
            match rx.recv_timeout(WATCH_EVERY) {
                Ok(update) => {
                    check()?;
                    match update {
                        Update::Text(text) => on_text(&text),
                        Update::Done(done) => return done,
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(wire.fail("network")),
            }
        }
    }

    fn request_with_retry(&self, key: Option<&str>, body: &Value, cancel: &AtomicBool,
        idle: &crate::aether::turn_progress::IdleClock, on_text: &(dyn Fn(&str) + Sync)) -> Result<Reply> {
        let provider = match self.wire {
            Wire::Anthropic => "Anthropic API",
            Wire::Deepseek => "DeepSeek",
            Wire::OpenAi => "OpenAI API",
            Wire::Compat(id) => crate::assistant::registry::get(id).map_or(id, |row| row.label),
        };
        let exposed = AtomicBool::new(false);
        let max_retries = 2;
        let mut retries = 0;
        let checked_idle = idle.clone();
        let check = || {
            if cancel.load(Ordering::SeqCst) { Err(self.wire.fail("cancelled")) }
            else if checked_idle.expired() { Err(self.wire.fail("timeout")) }
            else { Ok(()) }
        };
        loop {
            match self.request(key, body, cancel, idle, &|text| {
                if !text.is_empty() { exposed.store(true, Ordering::SeqCst); }
                on_text(text);
            }) {
                Ok(reply) => return Ok(reply),
                Err(error) if !matches!(error.code, "network" | "truncated") || error.detail.as_deref() == Some("generation_limit") => return Err(error),
                Err(mut error) if exposed.load(Ordering::SeqCst) => {
                    error.detail = Some("interrupted_stream".into());
                    error.message = format!("La respuesta de {provider} quedó incompleta al perder la conexión. No se repitió el texto ya recibido.");
                    return Err(error);
                }
                Err(_) if retries >= max_retries => return Err(AssistantError::new("network", format!("Se interrumpió la conexión con {provider}. AETHER reintentó la petición sin éxito."))),
                Err(_) => {
                    wait_retry(&check, Duration::from_millis(150 * (1 << retries)))?;
                    retries += 1;
                }
            }
        }
    }

    fn record_spend(&self, model: &str, usage: &Usage) {
        let Some(spend) = &self.spend else { return };
        let hit = usage.cache_read.unwrap_or(0);
        let miss = usage.cache_miss.unwrap_or_else(|| usage.input.unwrap_or(0).saturating_sub(hit));
        spend.add_for(model, crate::deepseek_balance::now_ms(), crate::assistant_deepseek::Usage { cache_hit: hit, cache_miss: miss, output: usage.output.unwrap_or(0) });
        // The unified usage log the envelope's DeepSeek calls also feed.
        spend.usage_log().record("deepseek", model, crate::deepseek_balance::now_ms(), *usage);
    }
}

fn wait_retry(check: &dyn Fn() -> Result<()>, delay: Duration) -> Result<()> {
    let until = Instant::now() + delay;
    while Instant::now() < until {
        check()?;
        std::thread::sleep(WATCH_EVERY.min(until.saturating_duration_since(Instant::now())));
    }
    check()?;
    Ok(())
}

struct AbandonOnExit(Arc<AtomicBool>);
impl Drop for AbandonOnExit {
    fn drop(&mut self) { self.0.store(true, Ordering::SeqCst); }
}

/// A socket idle limit, never ureq's total-response deadline. The caller
/// checks cancellation separately; its short poll interval is not a timeout
/// for slow response headers. Reuse the same pools as the turn advances,
/// including a bounded cache for non-default timeouts so repeated calls keep warm TLS connections.
pub(crate) fn stream_request(wire: Wire, url: &str, limit: Duration) -> ureq::Request {
    static RADAR: OnceLock<ureq::Agent> = OnceLock::new();
    static STANDARD: OnceLock<ureq::Agent> = OnceLock::new();
    static CUSTOM: OnceLock<std::sync::Mutex<Vec<((bool, Duration), ureq::Agent)>>> = OnceLock::new();
    const MAX_CUSTOM_AGENTS: usize = 16;

    let radar = matches!(wire, Wire::Anthropic | Wire::Deepseek);
    let build = || {
        let builder = ureq::AgentBuilder::new().redirects(0).max_idle_connections_per_host(4)
            .timeout_connect(limit).timeout_read(limit).timeout_write(limit);
        if radar { builder.user_agent("aether-radar") } else { builder }.build()
    };
    if limit == crate::aether::turn_progress::IDLE_TIMEOUT {
        let pool = if radar { &RADAR } else { &STANDARD };
        return pool.get_or_init(build).post(url);
    }
    let key = (radar, limit);
    let pool = CUSTOM.get_or_init(|| std::sync::Mutex::new(Vec::new()));
    {
        let mut entries = pool.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pos) = entries.iter().position(|(k, _)| *k == key) {
            let entry = entries.remove(pos);
            entries.push(entry);
            return entries.last().expect("pooled entry").1.post(url);
        }
    }
    let agent = build();
    let mut entries = pool.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(pos) = entries.iter().position(|(k, _)| *k == key) {
        let entry = entries.remove(pos);
        entries.push(entry);
    } else {
        if entries.len() >= MAX_CUSTOM_AGENTS {
            entries.remove(0);
        }
        entries.push((key, agent));
    }
    entries.last().expect("pooled entry").1.post(url)
}

fn bridge_down() -> AssistantError { AssistantError::new("provider", "No se pudo usar las herramientas de AETHER") }

/// Tools that appear only on specific turns in the suffix after session-stable tools
/// (domain-gated tools activated by per-turn intent and per-turn `extra` catalogs).
const ANTHROPIC_SUFFIX_TOOLS: &[&str] = &[
    "worktrees_integrate_plan",
    "worktrees_integrate_apply",
    "resolve_worktree_conflicts",
    "integrate_agent_projects",
    "agent_integration_status",
    "schedule_worktree_integration",
    "list_scheduled_integrations",
    "cancel_scheduled_integration",
    "ask_mission_agent",
    "mission_followups",
    "mission_handoff",
    "unhide_agent",
    "hidden_agents",
    "pipeline_status",
    "workbench_status",
    "workbench_report",
    "start_order",
    "order_tell",
    "orders_status",
    "pr_status",
    "ci_failure_log",
    "mcp_list",
    "mcp_describe_tool",
    "look_at_image",
    "resume_agent",
    "cloud_status",
    "cloud_logs",
    "cloud_dispatch",
    "cloud_cancel",
    "cloud_machine_status",
];

/// Places Anthropic's tool `cache_control` breakpoint at the end of the session-stable tool prefix
/// (immediately ahead of any per-turn domain-gated/extra suffix tools), falling back to the last tool
/// when no suffix tools are present. Keeps the cached tool prefix byte-identical across turns.
fn stable_anthropic_tool_breakpoint(tools: &[Value]) -> usize {
    let suffix_start = tools.iter().position(|tool| {
        tool["name"].as_str().is_some_and(|name| ANTHROPIC_SUFFIX_TOOLS.contains(&name))
    });
    match suffix_start {
        Some(idx) if idx > 0 => idx - 1,
        _ => tools.len().saturating_sub(1),
    }
}

/// Deterministic routing hint for OpenAI Responses prompt caching, hashed solely from `(model, system)`
/// so cross-turn requests with the same model and system rules land on the same cache shard without
/// exposing user text or secrets.
fn openai_prompt_cache_key(model: &str, system: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in model.as_bytes().iter().chain(std::iter::once(&0u8)).chain(system.as_bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("aether-{hash:016x}")
}

/// Direct in-process tool host (zero IPC/JSON-RPC) or legacy pipe `Bridge` fallback for standalone callers/tests.
enum ToolTransport {
    Direct(Arc<dyn ToolHost + Send + Sync>),
    Pipe(Bridge),
}

impl ToolTransport {
    fn tools(&mut self) -> Result<Vec<Value>> {
        match self {
            Self::Direct(host) => Ok(host.tools()),
            Self::Pipe(bridge) => bridge.tools(),
        }
    }

    fn refresh_tools(&mut self, skip_ping: bool) -> Result<Option<Vec<Value>>> {
        match self {
            Self::Direct(host) => {
                if host.take_list_changed() { Ok(Some(host.tools())) } else { Ok(None) }
            }
            Self::Pipe(bridge) => bridge.refresh_tools(skip_ping),
        }
    }

    fn normalize_direct_result(mut result: ToolResult, allow_images: bool) -> ToolResult {
        if !allow_images || result.is_error {
            result.images.clear();
        } else if result.images.len() > 1 {
            result.images.truncate(1);
        }
        result
    }

    fn call(&mut self, name: &str, args: Value, allow_images: bool) -> Result<ToolResult> {
        match self {
            Self::Direct(host) => {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| host.call_rich(name, args)))
                    .map_err(|_| bridge_down())?;
                Ok(Self::normalize_direct_result(result, allow_images))
            }
            Self::Pipe(bridge) => bridge.call(name, args, allow_images),
        }
    }

    fn call_batch(&mut self, calls: &[(&str, &Value)], allow_images: bool) -> Result<Vec<ToolResult>> {
        match self {
            Self::Direct(host) => {
                let results: Vec<Result<ToolResult>> = std::thread::scope(|scope| {
                    let handles: Vec<_> = calls.iter().map(|&(name, args)| {
                        let host = Arc::clone(host);
                        scope.spawn(move || {
                            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| host.call_rich(name, args.clone())))
                                .map_err(|_| bridge_down())?;
                            Ok(Self::normalize_direct_result(res, allow_images))
                        })
                    }).collect();
                    handles.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(bridge_down()))).collect()
                });
                results.into_iter().collect()
            }
            Self::Pipe(bridge) => bridge.call_batch(calls, allow_images),
        }
    }
}

/// The MCP client side of the bridge: the lines the CLI would have written to the relay's stdin.
struct Bridge { client: mcp_bridge::Client, next: u64, list_changed: bool }

impl Bridge {
    /// Loads the owner-private short-lived token handoff in `config` and opens the MCP session.
    fn open(config: &Value, wait: Duration) -> Result<Self> {
        let args: Vec<&str> = config["mcpServers"][SERVER_NAME]["args"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let after = |flag: &str| args.iter().position(|a| *a == flag).and_then(|i| args.get(i + 1)).copied();
        let (Some(label), Some(token_file)) = (after("--pipe"), after("--token-file")) else { return Err(bridge_down()) };
        let token = mcp_bridge::read_token_file(std::path::Path::new(token_file)).map_err(|_| bridge_down())?;
        let client = mcp_bridge::Client::connect(label, &token, wait.min(BRIDGE_CONNECT)).map_err(|_| bridge_down())?;
        let mut bridge = Self { client, next: 0, list_changed: true };
        bridge.rpc("initialize", json!({"protocolVersion": PROTOCOL_VERSION, "capabilities": {}, "clientInfo": {"name": "aether-api-runner", "version": env!("CARGO_PKG_VERSION")}}))?;
        bridge.client.exchange(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string()).map_err(|_| bridge_down())?;
        Ok(bridge)
    }

    /// The `result` of the response to `method`; records `notifications/tools/list_changed` so tool schemas are only
    /// re-listed when read-only access or the host catalog actually changed.
    fn rpc(&mut self, method: &str, params: Value) -> Result<Value> {
        self.next += 1;
        let id = self.next;
        let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string();
        let lines = self.client.exchange(&line).map_err(|_| bridge_down())?;
        let mut answer: Option<Result<Value>> = None;
        for text in lines {
            let Ok(message) = serde_json::from_str::<Value>(&text) else { continue };
            if message.get("method").and_then(Value::as_str) == Some("notifications/tools/list_changed") {
                self.list_changed = true;
                continue;
            }
            if answer.is_none() && message["id"] == json!(id) && message.get("method").is_none() {
                answer = Some(if message.get("error").is_some() { Err(bridge_down()) } else { Ok(message["result"].clone()) });
            }
        }
        answer.unwrap_or_else(|| Err(bridge_down()))
    }

    fn tools(&mut self) -> Result<Vec<Value>> {
        let tools = self.rpc("tools/list", json!({}))?["tools"].as_array().cloned().unwrap_or_default();
        self.list_changed = false;
        Ok(tools)
    }

    /// Checks whether the bridge signaled a tool-list change and re-fetches `tools/list` only when needed.
    /// When `skip_ping` is true (a `tools/call` RPC just ran on the previous iteration and already piggybacked any
    /// pending `notifications/tools/list_changed`), skips the redundant `ping` IPC round-trip.
    fn refresh_tools(&mut self, skip_ping: bool) -> Result<Option<Vec<Value>>> {
        if !self.list_changed && !skip_ping {
            let _ = self.rpc("ping", json!({}))?;
        }
        if self.list_changed { Ok(Some(self.tools()?)) } else { Ok(None) }
    }

    fn parse_tool_result(result: &Value, allow_images: bool) -> ToolResult {
        let mut text = Vec::new();
        let mut images = Vec::new();
        if let Some(parts) = result["content"].as_array() {
            for part in parts {
                if let Some(part_text) = part["text"].as_str() {
                    text.push(part_text);
                } else if allow_images && images.is_empty() && part["type"] == "image"
                    && part["mimeType"] == "image/png"
                {
                    if let Some(encoded) = part["data"].as_str().filter(|data| data.len() <= ToolImage::MAX_BASE64_BYTES) {
                        if let Some(bytes) = crate::terminal::base64::decode(encoded) {
                            if let Some(image) = ToolImage::png(bytes) { images.push(image); }
                        }
                    }
                }
            }
        }
        ToolResult { text: text.join("\n"), is_error: result["isError"].as_bool().unwrap_or(false), images }
    }

    /// The text of the tool's result and whether it is an error. A protocol error is the model's to read too.
    fn call(&mut self, name: &str, args: Value, allow_images: bool) -> Result<ToolResult> {
        let result = self.rpc("tools/call", json!({"name": name, "arguments": args}))?;
        Ok(Self::parse_tool_result(&result, allow_images))
    }

    /// Executes a batch of read-only tool calls in one bridge round-trip (concurrently on the engine side).
    fn call_batch(&mut self, calls: &[(&str, &Value)], allow_images: bool) -> Result<Vec<ToolResult>> {
        let mut ids = Vec::with_capacity(calls.len());
        let mut lines = Vec::with_capacity(calls.len());
        for &(name, args) in calls {
            self.next += 1;
            let id = self.next;
            ids.push(id);
            lines.push(json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": args}}).to_string());
        }
        let groups = self.client.exchange_batch(&lines).map_err(|_| bridge_down())?;
        if groups.len() != ids.len() { return Err(bridge_down()); }
        let mut out = Vec::with_capacity(ids.len());
        for (id, group) in ids.into_iter().zip(groups) {
            let mut found: Option<Result<ToolResult>> = None;
            for text in group {
                let Ok(message) = serde_json::from_str::<Value>(&text) else { continue };
                if message.get("method").and_then(Value::as_str) == Some("notifications/tools/list_changed") {
                    self.list_changed = true;
                    continue;
                }
                if found.is_none() && message["id"] == json!(id) && message.get("method").is_none() {
                    found = Some(if message.get("error").is_some() {
                        Err(bridge_down())
                    } else {
                        Ok(Self::parse_tool_result(&message["result"], allow_images))
                    });
                }
            }
            out.push(found.unwrap_or_else(|| Err(bridge_down()))?);
        }
        Ok(out)
    }
}

fn add(total: &mut Option<u64>, more: Option<u64>) {
    *total = match (*total, more) {
        (Some(a), Some(b)) => a.checked_add(b),
        (a, None) => a,
        (None, b) => b,
    };
}

fn sum(total: &mut Usage, more: &Usage) {
    add(&mut total.input, more.input);
    add(&mut total.output, more.output);
    add(&mut total.cache_read, more.cache_read);
    add(&mut total.cache_write, more.cache_write);
    add(&mut total.cache_miss, more.cache_miss);
}

impl NativeRunner for ApiNativeRunner {
    fn needs_bridge(&self) -> bool { false }

    fn attach_host(&self, host: Arc<dyn ToolHost + Send + Sync>) {
        *self.direct_host.lock().unwrap_or_else(|e| e.into_inner()) = Some(host);
    }

    fn accepts_history(&self, effort: Option<&str>) -> bool {
        match self.wire {
            Wire::Anthropic | Wire::OpenAi => true,
            // With thinking and tools, the wire needs private reasoning from
            // every earlier assistant turn. Use the fenced projection instead.
            Wire::Deepseek => effort.or(self.effort.as_deref()).is_none_or(|e| e == "none"),
            Wire::Compat(_) => false,
        }
    }

    fn run_native(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer> {
        self.run_with_history(req, cancel, on_text, &[])
    }

    fn run_with_history(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync), history: &[HistoryTurn]) -> Result<NativeAnswer> {
        let wire = self.wire;
        let started = Instant::now();
        let idle = &req.idle;
        let check = || {
            if cancel.load(Ordering::SeqCst) { Err(wire.fail("cancelled")) }
            else if idle.expired() { Err(wire.fail("timeout")) }
            else { Ok(()) }
        };
        let direct_host = self.direct_host.lock().unwrap_or_else(|e| e.into_inner()).take();
        check()?;
        let key = if wire.keyless() { None } else { Some(self.key().ok_or_else(|| wire.fail("no_key"))?) };
        // What the engine chose for this turn, held to the same table the provider checks: an unknown effort never reaches the request.
        let model = req.model.map(|m| models::canonical(wire.engine(), m)).filter(|m| valid_model(m)).unwrap_or(&self.model);
        let effort = req.effort.or(self.effort.as_deref()).and_then(|e| models::find_effort(wire.engine(), model, e));
        let mut transport = match direct_host {
            Some(host) => ToolTransport::Direct(host),
            None => ToolTransport::Pipe(Bridge::open(&req.mcp_config, idle.remaining())?),
        };
        idle.renew();
        let mut messages = Vec::new();
        let (mut total, mut reported, mut tool_turns, mut stray_rounds) = (Usage::default(), None, 0u32, 0u32);
        let mut preserved_text = String::new();
        let mut text_only = false;
        let mut cached_tools: Option<(Vec<Value>, HashSet<String>)> = None;
        let mut ran_tool_rpc = false;
        loop {
            check()?;
            // Count a batch once, not once per tool or transport retry. A
            // final text-only recovery spends no additional action step.
            if !text_only && tool_turns < req.max_turns { (req.on_step)(tool_turns + 1); }
            // Re-list only on the first step or after a read-only/catalog change (S2), avoiding
            // serializing and converting the full tool schema catalog on every loop iteration.
            if cached_tools.is_none() {
                let listed = transport.tools()?;
                cached_tools = Some(self.convert(&listed));
            } else if let Some(listed) = transport.refresh_tools(ran_tool_rpc)? {
                cached_tools = Some(self.convert(&listed));
            }
            ran_tool_rpc = false;
            idle.renew();
            let (tools, names) = cached_tools.as_ref().expect("tools loaded on first iteration");
            check()?;
            if messages.is_empty() {
                messages = self.prior_messages(model, history, names);
                messages.push(json!({"role": "user", "content": self.user_content(model, req.prompt, req.images)}));
            }
            let mut body = self.body(model, effort, req.system, tools, &messages);
            if text_only {
                body["tool_choice"] = match wire {
                    Wire::Anthropic => json!({"type":"none"}),
                    _ => json!("none"),
                };
            }
            let reply = self.request_with_retry(key.as_deref(), &body, cancel, idle, on_text)?;
            sum(&mut total, &reply.usage);
            reported = reply.model.clone().or(reported);
            self.record_spend(model, &reply.usage);
            self.report_call(model, &reply.usage);
            if reply.calls.is_empty() {
                let text = crate::aether::native_turn::merge_presentation_answer(&preserved_text, &reply.text);
                if text.is_empty() {
                    if tool_turns == 0 {
                        return Err(if wire == Wire::Anthropic {
                            AssistantError::new("invalid", "Anthropic terminó el turno sin texto. Reformula tu pregunta e inténtalo de nuevo.")
                        } else {
                            wire.fail("invalid")
                        });
                    }
                    if text_only {
                        let label = match wire {
                            Wire::Anthropic => "Anthropic",
                            Wire::Deepseek => "DeepSeek",
                            Wire::OpenAi => "OpenAI API",
                            Wire::Compat(id) => crate::assistant::registry::get(id).map_or(id, |row| row.label),
                        };
                        return Err(AssistantError::new("invalid", format!("{label} terminó el turno sin texto. Pide un resumen de los pasos realizados antes de repetir la acción.")));
                    }
                    // Keep the tool results intact, not the silent assistant message. Ask once
                    // for a final answer while the shared idle window remains live, never for another action.
                    messages.push(json!({"role":"user","content":"Continúa con la respuesta final en texto para el usuario, basándote en los resultados disponibles. No repitas acciones ni inventes resultados."}));
                    text_only = true;
                    continue;
                }
                total.elapsed_ms = Some(started.elapsed().as_millis() as u64);
                return Ok(NativeAnswer { text, model: reported.unwrap_or_else(|| model.to_owned()), usage: Some(total) });
            }
            // Enforce the text-only continuation locally even if the provider ignores tool_choice.
            let unlisted = |call: &ToolCall| !names.contains(&call.name);
            if text_only || reply.calls.iter().any(|call| unlisted(call) && !plain_name(&call.name)) { return Err(wire.fail("tool_use")); }
            stray_rounds = if reply.calls.iter().all(unlisted) { stray_rounds + 1 } else { 0 };
            if stray_rounds > STRAY_ROUNDS { return Err(wire.fail("tool_use")); }
            if reply.calls.iter().all(|call| crate::aether::native_turn::is_presentation_tool(&call.name)) {
                let text = reply.text.trim();
                if !text.is_empty() { preserved_text = text.to_owned(); }
            } else {
                preserved_text.clear();
            }
            tool_turns += 1;
            if tool_turns > req.max_turns { return Err(AssistantError::new("max_turns", "El modelo llegó al límite de pasos de la consulta")); }
            messages.push(reply.assistant);
            let mut results = Vec::new();
            let allow_images = mcp_rpc::supports_screenshot(wire.engine(), model);
            // The whole message is here: a call that asks the user waits for the ones behind it, which queue after its question.
            req.idle.message.complete(reply.calls.iter().filter(|call| call.args.is_some() && !unlisted(call)).count());
            let mut i = 0;
            while i < reply.calls.len() {
                // A call that asked the user (S3) or the user's stop sets `cancel`: the calls queued behind it are not made.
                check()?;
                idle.renew();
                let is_ro = |c: &ToolCall| c.args.is_some() && !unlisted(c) && crate::aether::READ_ONLY_TOOLS.contains(&c.name.as_str());
                if is_ro(&reply.calls[i]) {
                    let mut end = i + 1;
                    while end < reply.calls.len() && is_ro(&reply.calls[end]) { end += 1; }
                    if end - i >= 2 {
                        let batch: Vec<(&str, &Value)> = reply.calls[i..end].iter()
                            .map(|c| (c.name.as_str(), c.args.as_ref().expect("checked")))
                            .collect();
                        let batch_results = transport.call_batch(&batch, allow_images)?;
                        ran_tool_rpc = true;
                        idle.renew();
                        for (call, res) in reply.calls[i..end].iter().zip(batch_results) {
                            results.push((call.id.clone(), res));
                        }
                        i = end;
                        continue;
                    }
                }
                let call = &reply.calls[i];
                let result = match &call.args {
                    _ if unlisted(call) => Ok(not_listed(&call.name, names)),
                    Some(args) => {
                        let out = transport.call(&call.name, args.clone(), allow_images);
                        ran_tool_rpc = true;
                        out
                    }
                    None => Ok(ToolResult { text: BAD_ARGUMENTS.to_owned(), is_error: true, images: Vec::new() }),
                };
                idle.renew();
                results.push((call.id.clone(), result?));
                i += 1;
            }
            check()?;
            messages.extend(self.results(model, results));
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
