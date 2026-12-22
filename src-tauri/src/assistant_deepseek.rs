//! DeepSeek API provider: the engine AETHER can think with instead of (or before) AGY.
//!
//! One `POST /chat/completions` per call (SSE for Aether chat, buffered for `run`), with the user's key (the one the balance
//! client already keeps in the Windows Credential Manager). The request never carries `tools`, and a native
//! tool attempt invalidates the completion even if it carries text. Errors are short fixed
//! Spanish sentences; nothing the server sends back is shown, and the key never appears in any of them.

use crate::assistant::{valid_model, AssistantError, Limits, Provider, ProviderReply};
use crate::assistant::usage::Usage as Reported;
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod sse;

pub const MODEL: &str = "deepseek-flash";
/// Non-thinking completions can include long explanations inside their JSON envelope.
const MAX_TOKENS: u32 = 8192;
const SPEND_ROWS: usize = 4000;

/// Where the key comes from (the credential store in the app, a closure in tests).
pub type KeySource = Arc<dyn Fn() -> Option<String> + Send + Sync>;

/// Tokens of one answer, split the way DeepSeek bills them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage { pub cache_hit: u64, pub cache_miss: u64, pub output: u64 }

/// What AETHER's own calls have used since a given instant.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AetherSpend { pub calls: u64, pub input: u64, pub output: u64, pub cache_hit: u64, pub est_usd: f64 }

/// The spend payload. The cumulative view stays flat, the serialized shape it always had.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpendSnapshot {
    #[serde(flatten)]
    totals: AetherSpend,
    last_request: Option<RequestDiagnostics>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct RequestDiagnostics {
    request_body_bytes: usize,
    prompt_bytes: usize,
    elapsed_ms: u64,
    ttft_ms: Option<u64>,
    /// Only the provider's reported counts (the unified `Usage`), without the legacy spend fallbacks.
    usage: Reported,
}

struct SpendRow {
    ts: u64,
    model: String,
    usage: Usage,
    diagnostics: Option<RequestDiagnostics>,
}

/// Every answer's usage with its time (bounded). Kept apart from the Gentle Shell sessions' spend.
#[derive(Default)]
pub struct SpendLog { rows: Mutex<Vec<SpendRow>>, usage: Arc<crate::assistant::usage::UsageLog> }

/// Peak-hour prices of DeepSeek's pricing page (https://api-docs.deepseek.com/quick_start/pricing, checked 2026-11-13), USD per
/// million tokens: (cache hit, cache miss, output). Off-peak is half of that, so these are an upper bound. A model the table
/// does not know is priced at the dearest known rates, never below a real price.
fn peak_rates(model: &str) -> (f64, f64, f64) {
    match model {
        "deepseek-flash" => (0.006, 0.30, 1.20),
        _ => (0.044, 1.32, 3.96),
    }
}

/// The most one call of `model` can cost, in micro-dollars (`peak_rates`). `None` without both token counts.
pub(crate) fn cost_micro_usd(model: &str, usage: &crate::assistant::usage::Usage) -> Option<u64> {
    let (hit, miss, out) = peak_rates(model);
    let (input, output) = (usage.input?, usage.output?);
    let read = usage.cache_read.unwrap_or(0).min(input);
    Some((read as f64 * hit + (input - read) as f64 * miss + output as f64 * out).round() as u64)
}

impl SpendLog {
    pub fn new() -> Self { Self::default() }

    /// Unified provider usage, including DeepSeek, shared by every client that uses this spend log.
    pub fn usage_log(&self) -> Arc<crate::assistant::usage::UsageLog> { self.usage.clone() }

    /// One answer of the default model (`MODEL`).
    pub fn add(&self, ts: u64, usage: Usage) { self.add_for(MODEL, ts, usage); }

    /// One answer of `model`, priced later with that model's own rates.
    pub fn add_for(&self, model: &str, ts: u64, usage: Usage) {
        self.record(model, ts, usage, None);
    }

    fn record(&self, model: &str, ts: u64, usage: Usage, diagnostics: Option<RequestDiagnostics>) {
        let mut rows = self.rows.lock().unwrap();
        rows.push(SpendRow { ts, model: model.to_owned(), usage, diagnostics });
        if rows.len() > SPEND_ROWS {
            let extra = rows.len() - SPEND_ROWS;
            rows.drain(..extra);
        }
    }

    pub fn since(&self, since_ms: u64) -> AetherSpend {
        let rows = self.rows.lock().unwrap();
        let mut spend = AetherSpend::default();
        for row in rows.iter().filter(|row| row.ts >= since_ms) { count_call(&mut spend, &row.model, &row.usage); }
        spend
    }

    /// Same time window and totals as `since`, plus the latest measured, accepted request in it.
    pub fn snapshot(&self, since_ms: u64) -> SpendSnapshot {
        let rows = self.rows.lock().unwrap();
        let mut totals = AetherSpend::default();
        let mut latest: Option<(u64, RequestDiagnostics)> = None;
        for row in rows.iter().filter(|row| row.ts >= since_ms) {
            count_call(&mut totals, &row.model, &row.usage);
            if let Some(diagnostics) = row.diagnostics {
                if latest.is_none_or(|(ts, _)| row.ts >= ts) {
                    latest = Some((row.ts, diagnostics));
                }
            }
        }
        SpendSnapshot { totals, last_request: latest.map(|(_, diagnostics)| diagnostics) }
    }

    /// `since`, one row per model that answered since then, by model name (read only). A model without calls has no
    /// row: nothing is ever shown as zero.
    pub fn by_model(&self, since_ms: u64) -> Vec<(String, AetherSpend)> {
        let rows = self.rows.lock().unwrap();
        let mut per: std::collections::BTreeMap<&str, AetherSpend> = std::collections::BTreeMap::new();
        for row in rows.iter().filter(|row| row.ts >= since_ms) { count_call(per.entry(&row.model).or_default(), &row.model, &row.usage); }
        per.into_iter().map(|(model, spend)| (model.to_owned(), spend)).collect()
    }
}

/// One call of `model` added to `spend`; its cost is an upper bound: the model's own peak-hour prices (`peak_rates`).
fn count_call(spend: &mut AetherSpend, model: &str, u: &Usage) {
    let (r_hit, r_miss, r_out) = peak_rates(model);
    spend.calls += 1;
    spend.input += u.cache_hit + u.cache_miss;
    spend.cache_hit += u.cache_hit;
    spend.output += u.output;
    spend.est_usd += (u.cache_hit as f64 * r_hit + u.cache_miss as f64 * r_miss + u.output as f64 * r_out) / 1e6;
}

#[derive(Clone)]
pub struct DeepseekProvider { base: String, key: KeySource, spend: Arc<SpendLog>, model: String, effort: Option<String> }

impl DeepseekProvider {
    pub fn new(key: KeySource, spend: Arc<SpendLog>) -> Self { Self { base: crate::deepseek_balance::BASE.to_owned(), key, spend, model: MODEL.to_owned(), effort: None } }
    #[cfg(test)]
    fn with_base(base: &str, key: KeySource, spend: Arc<SpendLog>) -> Self { Self { base: base.to_owned(), key, spend, model: MODEL.to_owned(), effort: None } }
    fn stored_key(&self) -> Option<String> { (self.key)().map(|k| k.trim().to_owned()).filter(|k| !k.is_empty()) }
}

fn fail(code: &'static str, message: &str) -> AssistantError { AssistantError::new(code, message) }
fn invalid() -> AssistantError { fail("invalid", "DeepSeek devolvió una respuesta que no se pudo usar") }

/// The fixed sentence of a failure the native runner finds while reading a reply (HTTP statuses go through `status_error`).
pub(crate) fn native_fail(code: &'static str) -> AssistantError {
    match code {
        "cancelled" => fail(code, "Cancelado"),
        "no_key" => fail(code, "No hay una clave de DeepSeek guardada"),
        "timeout" => fail(code, "DeepSeek no respondió dentro del límite de tiempo"),
        "network" => fail(code, "No se pudo conectar con DeepSeek"),
        "oversize" => fail(code, "La respuesta de DeepSeek supera el límite de tamaño"),
        "truncated" => fail(code, "DeepSeek alcanzó su límite de generación antes de completar la respuesta"),
        "tool_use" => fail(code, "DeepSeek intentó usar una herramienta nativa; se descartó la respuesta"),
        _ => invalid(),
    }
}

/// The body of one request. `thinking` is off (a chat answer does not need the chain of thought, which is slower and
/// dearer), JSON mode is on only when the prompt says "json" (the API requires it), and there is no `tools`.
pub fn request_body(prompt: &str) -> Value { request_body_for(MODEL, prompt) }

/// `request_body` for the chosen `model`.
pub fn request_body_for(model: &str, prompt: &str) -> Value { request_body_with(model, None, prompt) }

/// `request_body_for` with the reasoning `effort` chosen with `/effort`. No effort, or `none`, is the body above: thinking off and no
/// `reasoning_effort`. `low`, `high` and `max` turn thinking on and send the level (the API takes only `reasoning_effort` with it).
/// The reasoning counts toward `max_tokens`, so with thinking on the cap is left out and the API default applies (64K, 128K for `max`,
/// https://api-docs.deepseek.com/api/create-chat-completion, read 2026-11-14).
pub fn request_body_with(model: &str, effort: Option<&str>, prompt: &str) -> Value {
    let mut body = json!({
        "model": model,
        "messages": [{ "role": "user", "content": prompt }],
        "stream": false,
        "thinking": { "type": "disabled" },
        "max_tokens": MAX_TOKENS,
    });
    if let Some(level) = effort.filter(|e| *e != "none") {
        body["thinking"] = json!({ "type": "enabled" });
        body["reasoning_effort"] = json!(level);
        body.as_object_mut().expect("the body is an object").remove("max_tokens");
    }
    if prompt.len() <= JSON_MODE_MAX_PROMPT && prompt.to_ascii_lowercase().contains("json") {
        body["response_format"] = json!({ "type": "json_object" });
    }
    body
}

/// The largest prompt sent in JSON mode. On AETHER's turns (80-110 KB) DeepSeek's JSON mode answered blank space and then
/// the tail of a sentence in 8 of 8 tries, while the same prompt without it got the whole answer each time
/// (odd/tasks/aether-haiku-latency-live-detection.md L19): each such miss cost a call of 3-7 s. Without JSON mode the
/// rules still ask for the envelope and AETHER reads either.
const JSON_MODE_MAX_PROMPT: usize = 32 * 1024;

/// JSON mode content opens as an object (after an optional code fence); anything else is not what JSON mode promised.
fn starts_as_object(content: &str) -> bool {
    let t = content.trim();
    let t = t.strip_prefix("```json").or_else(|| t.strip_prefix("```")).unwrap_or(t);
    t.trim_start().starts_with('{')
}

/// Internal error distinguishing DeepSeek JSON-mode empty content (retryable once per DeepSeek docs) from fatal errors.
enum EmptyContent { Empty, Err(AssistantError) }

/// Reads an answer: the content, never the reasoning; blank content (JSON mode's way of saying "that was not
/// JSON") is an error. Returns the text and the usage.
pub fn parse_answer(body: &str) -> Result<(String, Usage), AssistantError> {
    parse_answer_with_usage(body)
        .map(|(content, usage, _)| (content, usage))
        .map_err(|e| match e { EmptyContent::Empty => invalid(), EmptyContent::Err(err) => err })
}

fn parse_answer_with_usage(body: &str) -> Result<(String, Usage, Reported), EmptyContent> {
    let v: Value = serde_json::from_str(body).map_err(|_| EmptyContent::Err(invalid()))?;
    let choice = &v["choices"][0];
    let message = &choice["message"];
    let finish = choice["finish_reason"].as_str();
    let tool_calls = &message["tool_calls"];
    if matches!(finish, Some("tool_calls" | "function_call"))
        || (!tool_calls.is_null() && !tool_calls.as_array().is_some_and(Vec::is_empty))
        || !message["function_call"].is_null()
    {
        return Err(EmptyContent::Err(fail("tool_use", "DeepSeek intentó usar una herramienta nativa; se descartó la respuesta")));
    }
    match finish {
        Some("stop") => {}
        Some("length") => return Err(EmptyContent::Err(fail("truncated", "DeepSeek alcanzó su límite de generación antes de completar la respuesta"))),
        _ => return Err(EmptyContent::Err(invalid())),
    }
    let Some(content) = message["content"].as_str().map(str::trim).filter(|c| !c.is_empty()) else {
        return Err(EmptyContent::Empty);
    };
    let (usage, reported) = parse_usage(&v["usage"]);
    Ok((content.to_owned(), usage, reported))
}

/// The provider's own counts as the unified `Reported` (what it did not say stays `None`) next to the billing split `Usage` the spend
/// log prices, which falls back to zeros and to the whole prompt as a miss.
fn parse_usage(value: &Value) -> (Usage, Reported) {
    let n = |k: &str| value[k].as_u64();
    let reported = Reported {
        input: n("prompt_tokens"),
        output: n("completion_tokens"),
        cache_read: n("prompt_cache_hit_tokens"),
        cache_miss: n("prompt_cache_miss_tokens"),
        cache_write: None, // DeepSeek reports misses, not cache writes.
        elapsed_ms: None,
    };
    let output = reported.output.unwrap_or(0);
    let usage = match (reported.cache_read, reported.cache_miss) {
        (None, None) => Usage { cache_hit: 0, cache_miss: reported.input.unwrap_or(0), output },
        (hit, miss) => Usage { cache_hit: hit.unwrap_or(0), cache_miss: miss.unwrap_or(0), output },
    };
    (usage, reported)
}

/// A fixed sentence per failure; the server's own text is never passed on.
pub fn status_error(status: u16) -> AssistantError {
    match status {
        401 | 403 => fail("unauthorized", "DeepSeek rechazó la clave; revísala con /key deepseek o /setup"),
        402 => fail("no_balance", "A tu cuenta de DeepSeek no le queda saldo"),
        429 => fail("rate_limited", "DeepSeek pidió esperar: hay demasiadas peticiones"),
        500..=599 => fail("server", "DeepSeek no está disponible ahora"),
        _ => invalid(),
    }
}

fn http_agent() -> &'static ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| ureq::AgentBuilder::new().redirects(0).max_idle_connections_per_host(4).user_agent("aether-radar").build())
}

/// One blocking request. Redirects are not followed, so the key can only ever reach the host it was sent to.
pub(crate) fn send_request(url: &str, key: &str, body: &str, timeout: Duration, accept: &str) -> Result<ureq::Response, AssistantError> {
    send_with_request(http_agent().post(url).timeout(timeout), key, body, accept)
}

pub(crate) fn send_with_request(request: ureq::Request, key: &str, body: &str, accept: &str) -> Result<ureq::Response, AssistantError> {
    let sent = request
        .set("Authorization", &format!("Bearer {key}"))
        .set("Content-Type", "application/json")
        .set("Accept", accept)
        .send_string(body);
    match sent {
        Ok(resp) if resp.status() == 200 => Ok(resp),
        Ok(resp) => Err(status_error(resp.status())),
        Err(ureq::Error::Status(400, resp)) => {
            let error = crate::assistant::overflow::bad_request(resp);
            if crate::assistant::overflow::is_error(&error) { return Err(crate::assistant::overflow::error()); }
            Err(status_error(400))
        }
        Err(ureq::Error::Status(code, _)) => Err(status_error(code)),
        Err(ureq::Error::Transport(t)) => {
            // The system's own wording is translated, so the kind of the I/O error in the chain decides, not its text.
            let mut timed_out = false;
            let mut cause: Option<&(dyn std::error::Error + 'static)> = std::error::Error::source(&t);
            while let Some(e) = cause {
                if e.downcast_ref::<std::io::Error>().is_some_and(|io| matches!(io.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock)) { timed_out = true; }
                cause = e.source();
            }
            if timed_out {
                Err(fail("timeout", "DeepSeek no respondió dentro del límite de tiempo"))
            } else {
                Err(fail("network", "No se pudo conectar con DeepSeek"))
            }
        }
    }
}

fn post(url: &str, key: &str, body: &str, timeout: Duration, cap: u64) -> Result<String, AssistantError> {
    use std::io::Read;
    let resp = send_request(url, key, body, timeout, "application/json")?;
    let mut text = String::new();
    resp.into_reader().take(cap.saturating_add(1)).read_to_string(&mut text).map_err(|_| invalid())?;
    if text.len() as u64 > cap { Err(invalid()) } else { Ok(text) }
}

impl Provider for DeepseekProvider {
    fn name(&self) -> &'static str { "deepseek" }
    fn model(&self) -> String { self.model.clone() }

    fn with_model(&self, model: &str) -> Option<Arc<dyn Provider>> {
        if !valid_model(model) { return None; }
        // The effort stays only while the new model accepts it: an unvalidated token never reaches the request.
        let effort = self.effort.as_deref().and_then(|e| crate::assistant::models::find_effort("deepseek", model, e)).map(str::to_owned);
        Some(Arc::new(Self { base: self.base.clone(), key: self.key.clone(), spend: self.spend.clone(), model: model.to_owned(), effort }))
    }

    fn effort(&self) -> Option<String> { self.effort.clone() }

    /// `None` when `effort` is not one of this model's (the table's spelling is what is kept and sent).
    fn with_effort(&self, effort: &str) -> Option<Arc<dyn Provider>> {
        let effort = crate::assistant::models::find_effort("deepseek", &self.model, effort)?;
        Some(Arc::new(Self { base: self.base.clone(), key: self.key.clone(), spend: self.spend.clone(), model: self.model.clone(), effort: Some(effort.to_owned()) }))
    }

    /// Native tool calls: the same base, key, model and effort rules (`request_body_with`), over `/chat/completions` with `tools`.
    /// The envelope path never sends `tools`; only this runner does.
    fn native_runner(&self) -> Option<crate::assistant::native_api::ApiNativeRunner> {
        if !crate::deepseek_balance::allowed(&self.base) { return None; }
        let me = self.clone();
        let url = format!("{}/chat/completions", self.base.trim_end_matches('/'));
        Some(crate::assistant::native_api::ApiNativeRunner::new(crate::assistant::native_api::Wire::Deepseek, Arc::new(move || me.stored_key()),
            &url, &self.model, self.effort.as_deref()).with_spend(self.spend.clone()))
    }

    fn readiness(&self) -> Result<(), String> {
        if self.stored_key().is_some() { Ok(()) } else { Err("No hay una clave de DeepSeek guardada".into()) }
    }

    fn run(&self, prompt: &str, stop: &AtomicBool, limits: &Limits) -> Result<ProviderReply, AssistantError> {
        self.complete(prompt, stop, limits, None)
    }

    fn run_streaming(&self, prompt: &str, stop: &AtomicBool, limits: &Limits, delta: &mut dyn FnMut(&str)) -> Result<ProviderReply, AssistantError> {
        self.complete(prompt, stop, limits, Some(delta))
    }
}

type Answer = (String, Usage, Reported);
enum Update { Content(String), Finished(Result<(Answer, u64), AssistantError>) }

impl DeepseekProvider {
    fn complete(&self, prompt: &str, stop: &AtomicBool, limits: &Limits, mut delta: Option<&mut dyn FnMut(&str)>) -> Result<ProviderReply, AssistantError> {
        let cancelled = || fail("cancelled", "Cancelado");
        if stop.load(Ordering::SeqCst) { return Err(cancelled()); }
        let Some(key) = self.stored_key() else { return Err(fail("no_key", "No hay una clave de DeepSeek guardada")) };
        if prompt.len() > limits.input_bytes { return Err(fail("oversize", "El contexto supera el límite de entrada de DeepSeek")); }
        if !crate::deepseek_balance::allowed(&self.base) { return Err(invalid()); }

        let url = format!("{}/chat/completions", self.base.trim_end_matches('/'));
        let streaming = delta.is_some();
        let mut body = request_body_with(&self.model, self.effort.as_deref(), prompt);
        if streaming {
            body["stream"] = true.into();
            body["stream_options"] = json!({"include_usage":true});
        }
        // JSON mode promises an object: content that does not even start as one is no answer (S6: a fragment from mid-sentence).
        let json_mode = body.get("response_format").is_some();
        // The same request without JSON mode: what the retry after an empty JSON-mode answer sends (S6: empty content came
        // back two or three times a battery and cost 4-7 s each; the rules still ask for the envelope, and AETHER reads both).
        let plain = { let mut b = body.clone(); if let Some(o) = b.as_object_mut() { o.remove("response_format"); } b.to_string() };
        let body = body.to_string();
        let plain_used = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let plain_flag = plain_used.clone();
        let request_body_bytes = body.len();
        let (timeout, cap) = (limits.timeout, limits.output_bytes as u64);
        let idle = crate::aether::turn_progress::IdleClock::envelope();
        let socket_idle = idle.as_ref().map(|clock| clock.limit());
        let (tx, rx) = std::sync::mpsc::sync_channel(4);
        std::thread::spawn(move || {
            let started = Instant::now();
            // DeepSeek JSON mode occasionally returns empty content with finish_reason="stop"; retry once automatically
            // (only before any content delta was emitted and while time remains).
            let attempt = |body: &str| -> Result<Answer, EmptyContent> {
                if streaming {
                    let resp = if let Some(limit) = socket_idle {
                        use crate::assistant::native_api::{stream_request, Wire};
                        send_with_request(stream_request(Wire::Deepseek, &url, limit), &key, body, "text/event-stream")
                    } else { send_request(&url, &key, body, timeout, "text/event-stream") }.map_err(EmptyContent::Err)?;
                    return sse::consume(resp.into_reader(), cap, |chunk| tx.send(Update::Content(chunk)).map_err(|_| cancelled()));
                }
                let raw = post(&url, &key, body, timeout, cap).map_err(EmptyContent::Err)?;
                parse_answer_with_usage(&raw)
            };
            let result = match attempt(&body) {
                Ok(ans) => Ok(ans),
                Err(EmptyContent::Empty) if started.elapsed() < timeout => {
                    // The retry leaves JSON mode out: its empty answers were what made it fail.
                    plain_flag.store(json_mode, Ordering::SeqCst);
                    match attempt(if json_mode { &plain } else { &body }) {
                        Ok(ans) => Ok(ans),
                        Err(EmptyContent::Empty) => Err(invalid()),
                        Err(EmptyContent::Err(e)) => Err(e),
                    }
                }
                Err(EmptyContent::Empty) => Err(invalid()),
                Err(EmptyContent::Err(e)) => Err(e),
            };
            let _ = tx.send(Update::Finished(result.map(|answer| (answer, started.elapsed().as_millis() as u64))));
        });
        // Wait in short slices so a cancel is noticed at once; the request thread ends by itself at the timeout.
        let started = Instant::now();
        let ((response, usage, reported_usage), elapsed_ms) = loop {
            if stop.load(Ordering::SeqCst) { return Err(cancelled()); }
            let remaining = idle.as_ref().map_or_else(|| (timeout + Duration::from_secs(2)).saturating_sub(started.elapsed()), |clock| clock.remaining());
            if remaining.is_zero() { return Err(fail("timeout", "DeepSeek no respondió dentro del límite de tiempo")); }
            match rx.recv_timeout(remaining.min(Duration::from_millis(50))) {
                Ok(update) => {
                    if stop.load(Ordering::SeqCst) { return Err(cancelled()); }
                    if idle.as_ref().is_some_and(|clock| clock.expired()) {
                        return Err(fail("timeout", "DeepSeek no respondió dentro del límite de tiempo"));
                    }
                    match update {
                        Update::Content(text) => if let Some(callback) = &mut delta { callback(&text); },
                        Update::Finished(done) => break done?,
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Err(fail("network", "No se pudo conectar con DeepSeek")),
            }
        };
        let diagnostics = RequestDiagnostics {
            request_body_bytes,
            prompt_bytes: prompt.len(),
            elapsed_ms,
            ttft_ms: None, // Content fragments are not provider token timestamps; see Aether::latency.
            usage: reported_usage.with_elapsed(elapsed_ms),
        };
        let ts = crate::deepseek_balance::now_ms();
        self.spend.record(&self.model, ts, usage, Some(diagnostics));
        self.spend.usage.record(self.name(), &self.model, ts, diagnostics.usage);
        if json_mode && !plain_used.load(Ordering::SeqCst) && !starts_as_object(&response) { return Err(invalid()); }
        Ok(ProviderReply { response, model: self.model.clone(), usage: Some(diagnostics.usage) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    mod sse { include!("assistant_deepseek/sse_tests.rs"); }

    const KEY: &str = "sk-test-0123456789abcdef";
    const PROMPT: &str = "Reply with ONE JSON object: {\"say\":\"hola\"}\nUser: ¿cómo vamos?";

    fn limits() -> Limits { Limits { input_bytes: 64 * 1024, output_bytes: 64 * 1024, timeout: Duration::from_secs(5) } }
    fn key() -> KeySource { Arc::new(|| Some(KEY.to_owned())) }
    fn answer(content: &str) -> String {
        json!({"id":"x","model":"deepseek-flash","choices":[{"index":0,"finish_reason":"stop","message":{"role":"assistant","content":content,"reasoning_content":"PENSANDO EN SECRETO"}}],
               "usage":{"prompt_tokens":1000,"prompt_cache_hit_tokens":800,"prompt_cache_miss_tokens":200,"completion_tokens":50}}).to_string()
    }

    /// A one-route local server. Records (url, authorization, content-type, body) of every request.
    struct Server { base: String, seen: Arc<Mutex<Vec<(String, Option<String>, Option<String>, String)>>>, hits: Arc<AtomicUsize> }
    fn serve(status: u16, headers: Vec<(&'static str, String)>, body: String, delay_ms: u64) -> Server {
        let http = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", http.server_addr().to_ip().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let hits = Arc::new(AtomicUsize::new(0));
        let (log, count) = (seen.clone(), hits.clone());
        std::thread::spawn(move || {
            for mut rq in http.incoming_requests() {
                fn header(rq: &tiny_http::Request, name: &'static str) -> Option<String> {
                    rq.headers().iter().find(|h| h.field.equiv(name)).map(|h| h.value.to_string())
                }
                let (auth, ctype) = (header(&rq, "Authorization"), header(&rq, "Content-Type"));
                let mut text = String::new();
                let _ = std::io::Read::read_to_string(rq.as_reader(), &mut text);
                log.lock().unwrap().push((rq.url().to_owned(), auth, ctype, text));
                count.fetch_add(1, Ordering::SeqCst);
                if delay_ms > 0 { std::thread::sleep(Duration::from_millis(delay_ms)); }
                let mut resp = tiny_http::Response::from_string(body.clone()).with_status_code(status);
                for (k, v) in &headers { resp.add_header(tiny_http::Header::from_bytes(k.as_bytes(), v.as_bytes()).unwrap()); }
                let _ = rq.respond(resp);
            }
        });
        Server { base, seen, hits }
    }
    fn provider(s: &Server) -> (DeepseekProvider, Arc<SpendLog>) {
        let spend = Arc::new(SpendLog::new());
        (DeepseekProvider::with_base(&s.base, key(), spend.clone()), spend)
    }
    fn run(p: &DeepseekProvider, prompt: &str) -> Result<ProviderReply, AssistantError> { p.run(prompt, &AtomicBool::new(false), &limits()) }

    // ---- the request -------------------------------------------------------------------------------------------
    #[test]
    fn the_request_is_a_plain_json_completion_with_the_users_key_and_no_tools() {
        let s = serve(200, vec![], answer(r#"{"say":"hola"}"#), 0);
        let (p, _) = provider(&s);
        run(&p, PROMPT).unwrap();
        let seen = s.seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        let (url, auth, ctype, body) = &seen[0];
        assert_eq!(url, "/chat/completions");
        assert_eq!(auth.as_deref(), Some(format!("Bearer {KEY}").as_str()));
        assert_eq!(ctype.as_deref(), Some("application/json"));
        let v: Value = serde_json::from_str(body).unwrap();
        assert_eq!(v["model"], "deepseek-flash");
        assert_eq!(v["messages"], json!([{"role": "user", "content": PROMPT}]));
        assert_eq!(v["stream"], false);
        assert_eq!(v["response_format"], json!({"type": "json_object"}));
        assert_eq!(v["thinking"], json!({"type": "disabled"}));
        assert!(v["max_tokens"].as_u64().is_some_and(|n| (256..=8192).contains(&n)));
        for forbidden in ["tools", "tool_choice", "functions", "function_call"] {
            assert!(v.get(forbidden).is_none() && !body.contains(&format!("\"{forbidden}\"")), "{forbidden} must never be sent");
        }
    }

    #[test]
    fn json_mode_is_asked_for_only_when_the_prompt_mentions_json() {
        assert!(request_body("answer in JSON please").get("response_format").is_some());
        assert!(request_body("Return a json object").get("response_format").is_some());
        assert!(request_body("¿cómo vamos?").get("response_format").is_none(), "the API rejects JSON mode without the word");
        assert!(request_body("¿cómo vamos?").get("tools").is_none());
    }

    /// S7 (L19): an AETHER turn's prompt (80-110 KB) goes without JSON mode, which answered it with blank space and the tail
    /// of a sentence; a short prompt keeps it.
    #[test]
    fn a_prompt_past_32_kib_goes_without_json_mode_and_a_short_one_keeps_it() {
        let long = format!("Reply with ONE JSON object.\n{}", "x".repeat(32 * 1024));
        assert!(request_body(&long).get("response_format").is_none());
        let edge = format!("json{}", "x".repeat(32 * 1024 - 4));
        assert!(request_body(&edge).get("response_format").is_some(), "32 KiB exactly still gets it");
        let s = serve(200, vec![], answer("Está en la fase de plan: escribió PLAN.md y todavía no game.js."), 0);
        let (p, _) = provider(&s);
        assert_eq!(run(&p, &long).unwrap().response, "Está en la fase de plan: escribió PLAN.md y todavía no game.js.", "prose is the answer");
        let sent: Value = serde_json::from_str(&s.seen.lock().unwrap()[0].3).unwrap();
        assert!(sent.get("response_format").is_none(), "one request, without JSON mode: {sent}");
    }


    #[test]
    fn diagnostics_count_the_exact_unchanged_wire_body_and_measure_the_full_response() {
        // Frozen pre-diagnostics body: includes non-ASCII UTF-8, escaped quotes and a newline.
        let expected = concat!(
            r#"{"max_tokens":8192,"messages":[{"content":"Reply with ONE JSON object: {\"say\":\"hola\"}\nUser: ¿cómo vamos?","role":"user"}],"#,
            r#""model":"deepseek-flash","response_format":{"type":"json_object"},"stream":false,"thinking":{"type":"disabled"}}"#,
        );
        assert_eq!(request_body(PROMPT).to_string(), expected);
        let server = serve(200, vec![], answer(r#"  {"say":"hola"}  "#), 25);
        let (p, spend) = provider(&server);
        for _ in 0..2 {
            assert_eq!(run(&p, PROMPT).unwrap().response, r#"{"say":"hola"}"#);
        }
        let seen = server.seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        for (_, _, _, body) in seen.iter() {
            assert_eq!(body.as_bytes(), expected.as_bytes());
        }
        let snapshot = serde_json::to_value(spend.snapshot(0)).unwrap();
        assert_eq!(snapshot["calls"], 2);
        let last = snapshot.get("lastRequest").expect("accepted request diagnostics");
        assert_eq!(last["requestBodyBytes"], seen[1].3.len());
        assert_eq!(last["promptBytes"], PROMPT.len());
        assert!(last["elapsedMs"].as_u64().is_some_and(|ms| ms >= 25));
        assert_eq!(last.get("ttftMs"), Some(&Value::Null));
        assert_eq!(last["usage"], json!({
            "inputTokens": 1000, "outputTokens": 50, "cacheReadTokens": 800,
            "cacheMissTokens": 200, "cacheCreationTokens": null, "elapsedMs": last["elapsedMs"],
        }));
        let empty_window = serde_json::to_value(spend.snapshot(u64::MAX)).unwrap();
        assert_eq!(empty_window.get("lastRequest"), Some(&Value::Null));
    }

    #[test]
    fn diagnostics_do_not_confuse_omitted_usage_with_explicit_zeros_or_legacy_fallbacks() {
        for (usage, expected, legacy) in [
            (None, [None, None, None, None], (0, 0, 0)),
            (Some(json!({"prompt_tokens": 0, "completion_tokens": 0,
                "prompt_cache_hit_tokens": 0, "prompt_cache_miss_tokens": 0})),
             [Some(0), Some(0), Some(0), Some(0)], (0, 0, 0)),
            (Some(json!({"prompt_tokens": 500, "completion_tokens": 7})),
             [Some(500), Some(7), None, None], (500, 7, 0)),
        ] {
            let mut reply = json!({"choices": [{"finish_reason": "stop", "message": {"content": "ok"}}]});
            if let Some(usage) = usage { reply["usage"] = usage; }
            let server = serve(200, vec![], reply.to_string(), 0);
            let (p, spend) = provider(&server);
            assert_eq!(run(&p, "hi").unwrap().response, "ok");
            let totals = spend.since(0);
            assert_eq!(totals.calls, 1);
            assert_eq!((totals.input, totals.output, totals.cache_hit), legacy);
            let snapshot = serde_json::to_value(spend.snapshot(0)).unwrap();
            assert_eq!(snapshot["lastRequest"]["usage"], json!({
                "inputTokens": expected[0], "outputTokens": expected[1],
                "cacheReadTokens": expected[2], "cacheMissTokens": expected[3],
                "cacheCreationTokens": null, "elapsedMs": snapshot["lastRequest"]["elapsedMs"],
            }));
        }
    }

    #[test]
    fn rejected_or_malformed_responses_never_replace_diagnostics_or_change_spend() {
        let server = serve(200, vec![], answer(r#"{"say":"ok"}"#), 0);
        let (p, spend) = provider(&server);
        run(&p, PROMPT).unwrap();
        let before = serde_json::to_value(spend.snapshot(0)).unwrap();
        assert!(before["lastRequest"].is_object());
        for (status, response, code) in [(429, answer("no"), "rate_limited"),
                                        (200, "not json".to_owned(), "invalid"),
                                        (200, answer("   "), "invalid")] {
            let rejected = serve(status, vec![], response, 0);
            let p = DeepseekProvider::with_base(&rejected.base, key(), spend.clone());
            assert_eq!(run(&p, "different prompt").unwrap_err().code, code);
            assert_eq!(serde_json::to_value(spend.snapshot(0)).unwrap(), before);
        }
    }

    // ---- the model ---------------------------------------------------------------------------------------------
    #[test]
    fn a_chosen_model_is_sent_and_reported_and_the_default_stays_deepseek_flash() {
        let s = serve(200, vec![], answer(r#"{"say":"hola"}"#), 0);
        let (p, _) = provider(&s);
        assert_eq!(p.model(), "deepseek-flash");
        let pro = p.with_model("deepseek-v4-pro").expect("deepseek can be rebuilt for a model");
        assert_eq!(pro.model(), "deepseek-v4-pro");
        assert_eq!(p.model(), "deepseek-flash", "the provider a turn already holds is never changed");
        let reply = pro.run(PROMPT, &AtomicBool::new(false), &limits()).unwrap();
        assert_eq!(reply.model, "deepseek-v4-pro");
        let sent: Value = serde_json::from_str(&s.seen.lock().unwrap()[0].3).unwrap();
        assert_eq!(sent["model"], "deepseek-v4-pro");
        assert!(p.with_model("-bad").is_none(), "an unsafe name is never rebuilt into a provider");
        assert_eq!(request_body_for("deepseek-v4-pro", "x")["model"], "deepseek-v4-pro");
        assert_eq!(request_body("x")["model"], "deepseek-flash");
    }

    // ---- the spend per model (D2) ------------------------------------------------------------------------------
    #[test]
    fn each_call_is_priced_with_its_own_models_peak_rates_as_an_upper_bound() {
        let usage = || Usage { cache_hit: 800, cache_miss: 200, output: 50 };
        let flash = SpendLog::new();
        flash.add_for("deepseek-flash", 1, usage());
        let pro = SpendLog::new();
        pro.add_for("deepseek-v4-pro", 1, usage());
        let (f, p) = (flash.since(0).est_usd, pro.since(0).est_usd);
        assert!((f - (800.0 * 0.006 + 200.0 * 0.30 + 50.0 * 1.20) / 1e6).abs() < 1e-12, "{f}");
        assert!((p - (800.0 * 0.044 + 200.0 * 1.32 + 50.0 * 3.96) / 1e6).abs() < 1e-12, "{p}");
        assert!(p > f);
        let one = crate::assistant::usage::Usage { input: Some(1000), output: Some(50), cache_read: Some(800), ..Default::default() };
        assert_eq!(cost_micro_usd("deepseek-flash", &one), Some((f * 1e6).round() as u64));
        assert_eq!(cost_micro_usd("deepseek-flash", &Default::default()), None);
        let mixed = SpendLog::new();
        mixed.add_for("deepseek-flash", 1, usage());
        mixed.add_for("deepseek-v4-pro", 2, usage());
        assert!((mixed.since(0).est_usd - (f + p)).abs() < 1e-12);
        let unknown = SpendLog::new();
        unknown.add_for("something-new", 1, usage());
        assert!(unknown.since(0).est_usd >= p, "an unknown model is priced at the highest known rates, never below a real price");
    }

    #[test]
    fn the_spend_is_read_per_model_by_name_with_each_models_own_rates_and_sums_to_the_total() {
        let log = SpendLog::new();
        assert!(log.by_model(0).is_empty(), "no calls, no rows: never a model with zeros");
        log.add_for("deepseek-v4-pro", 5, Usage { cache_hit: 800, cache_miss: 200, output: 50 });
        log.add_for("deepseek-flash", 1, Usage { cache_hit: 1_000, cache_miss: 2_000, output: 500 });
        log.add_for("deepseek-flash", 9, Usage { cache_hit: 0, cache_miss: 1_000, output: 100 });
        let rows = log.by_model(0);
        let names: Vec<&str> = rows.iter().map(|(m, _)| m.as_str()).collect();
        assert_eq!(names, ["deepseek-flash", "deepseek-v4-pro"], "by model name");
        let (flash, pro) = (&rows[0].1, &rows[1].1);
        assert_eq!((flash.calls, flash.input, flash.cache_hit, flash.output), (2, 4_000, 1_000, 600));
        assert!((flash.est_usd - (1_000.0 * 0.006 + 3_000.0 * 0.30 + 600.0 * 1.20) / 1e6).abs() < 1e-12, "{}", flash.est_usd);
        assert_eq!((pro.calls, pro.input, pro.cache_hit, pro.output), (1, 1_000, 800, 50));
        assert!((pro.est_usd - (800.0 * 0.044 + 200.0 * 1.32 + 50.0 * 3.96) / 1e6).abs() < 1e-12, "{}", pro.est_usd);
        let all = log.since(0);
        assert_eq!((flash.calls + pro.calls, flash.input + pro.input, flash.cache_hit + pro.cache_hit, flash.output + pro.output), (all.calls, all.input, all.cache_hit, all.output));
        assert!((flash.est_usd + pro.est_usd - all.est_usd).abs() < 1e-12);
        // The same time filter as `since`: a model whose calls are all older is not listed.
        let recent = log.by_model(5);
        assert_eq!(recent.iter().map(|(m, s)| (m.as_str(), s.calls)).collect::<Vec<_>>(), [("deepseek-flash", 1), ("deepseek-v4-pro", 1)]);
        assert_eq!(log.by_model(6).iter().map(|(m, _)| m.as_str()).collect::<Vec<_>>(), ["deepseek-flash"]);
        assert!(log.by_model(u64::MAX).is_empty());
    }

    #[test]
    fn a_real_v4_pro_call_is_recorded_with_its_model() {
        let s = serve(200, vec![], answer(r#"{"say":"hola"}"#), 0);
        let (p, spend) = provider(&s);
        let pro = p.with_model("deepseek-v4-pro").unwrap();
        pro.run(PROMPT, &AtomicBool::new(false), &limits()).unwrap();
        p.run(PROMPT, &AtomicBool::new(false), &limits()).unwrap();
        let all = spend.since(0);
        assert_eq!(all.calls, 2);
        assert!(all.est_usd > 2.0 * (800.0 * 0.006 + 200.0 * 0.30 + 50.0 * 1.20) / 1e6);
    }

    // ---- the answer --------------------------------------------------------------------------------------------
    #[test]
    fn the_content_is_the_answer_and_the_reasoning_never_is() {
        let s = serve(200, vec![], answer(r#"  {"say":"hola"}  "#), 0);
        let (p, _) = provider(&s);
        let reply = run(&p, PROMPT).unwrap();
        assert_eq!(reply.response, r#"{"say":"hola"}"#);
        assert_eq!(reply.model, "deepseek-flash");
        assert!(!reply.response.contains("SECRETO"));
    }

    #[test]
    fn native_calls_are_refused_even_alongside_a_valid_aether_envelope() {
        let envelope = r#"{"say":"","calls":[{"tool":"session_read","args":{"sessionId":"fixture"}}]}"#;
        for (field, value, finish) in [
            ("tool_calls", json!([{"type":"function","function":{"name":"nonexistent","arguments":"{}"}}]), "stop"),
            ("function_call", json!({"name":"nonexistent","arguments":"{}"}), "stop"),
            ("tool_calls", json!([]), "tool_calls"),
        ] {
            let mut raw: Value = serde_json::from_str(&answer(envelope)).unwrap();
            raw["choices"][0]["message"][field] = value;
            raw["choices"][0]["finish_reason"] = json!(finish);
            let s = serve(200, vec![], raw.to_string(), 0);
            let (p, spend) = provider(&s);
            assert_eq!(run(&p, PROMPT).unwrap_err().code, "tool_use");
            assert_eq!(s.hits.load(Ordering::SeqCst), 1);
            assert_eq!(spend.since(0).calls, 0);
        }
        let s = serve(200, vec![], answer(envelope), 0);
        let (p, _) = provider(&s);
        assert_eq!(run(&p, PROMPT).unwrap().response, envelope);
    }

    #[test]
    fn long_completion_fits_the_larger_token_budget_but_length_is_not_success() {
        let complete = json!({"say": format!("{}Final sentence.", "word ".repeat(6000)), "calls": []}).to_string();
        let mut raw: Value = serde_json::from_str(&answer(&complete)).unwrap();
        raw["usage"]["completion_tokens"] = json!(6010);
        let s = serve(200, vec![], raw.to_string(), 0);
        let (p, spend) = provider(&s);
        assert_eq!(run(&p, PROMPT).unwrap().response, complete);
        assert_eq!(spend.since(0).output, 6010);
        let sent: Value = serde_json::from_str(&s.seen.lock().unwrap()[0].3).unwrap();
        assert_eq!(sent["max_tokens"], 8192);

        raw["choices"][0]["finish_reason"] = json!("length");
        let s = serve(200, vec![], raw.to_string(), 0);
        let (p, spend) = provider(&s);
        assert_eq!(run(&p, PROMPT).unwrap_err().code, "truncated");
        assert_eq!(spend.since(0).calls, 0);
    }

    #[test]
    fn blank_or_missing_content_is_an_error_not_an_empty_answer() {
        for body in [answer("   "), answer(""), r#"{"choices":[]}"#.to_owned(), r#"{"choices":[{"message":{}}]}"#.to_owned(), "not json".to_owned(), "{}".to_owned()] {
            let e = parse_answer(&body).unwrap_err();
            assert_eq!(e.code, "invalid", "{body}");
        }
    }

    #[test]
    fn usage_is_recorded_with_the_cache_split_and_summed_since_a_time() {
        let s = serve(200, vec![], answer(r#"{"say":"hola"}"#), 0);
        let (p, spend) = provider(&s);
        run(&p, PROMPT).unwrap();
        run(&p, PROMPT).unwrap();
        let all = spend.since(0);
        assert_eq!((all.calls, all.input, all.output, all.cache_hit), (2, 2000, 100, 1600));
        // an upper bound at peak prices: 400 miss * 0.30 + 1600 hit * 0.006 + 100 out * 1.20, per million tokens
        assert!((all.est_usd - (400.0 * 0.30 + 1600.0 * 0.006 + 100.0 * 1.20) / 1e6).abs() < 1e-9, "{}", all.est_usd);
        assert_eq!(spend.since(u64::MAX).calls, 0, "nothing is newer than the end of time");
    }

    #[test]
    fn usage_without_the_cache_split_counts_the_whole_prompt_as_a_miss() {
        let (_, u) = parse_answer(&json!({"choices":[{"finish_reason":"stop","message":{"content":"{}"}}],"usage":{"prompt_tokens":500,"completion_tokens":7}}).to_string()).unwrap();
        assert_eq!(u, Usage { cache_hit: 0, cache_miss: 500, output: 7 });
        let (_, none) = parse_answer(&json!({"choices":[{"finish_reason":"stop","message":{"content":"{}"}}]}).to_string()).unwrap();
        assert_eq!(none, Usage::default());
    }

    #[test]
    fn the_spend_log_is_bounded() {
        let log = SpendLog::new();
        for i in 0..(SPEND_ROWS as u64 + 500) { log.add(i, Usage { cache_hit: 0, cache_miss: 1, output: 1 }); }
        let all = log.since(0);
        assert_eq!(all.calls, SPEND_ROWS as u64, "the oldest rows are dropped");
    }

    // ---- failures ----------------------------------------------------------------------------------------------
    #[test]
    fn every_failure_has_its_own_fixed_sentence_and_never_the_servers_text_or_the_key() {
        let cases = [(401, "unauthorized"), (403, "unauthorized"), (402, "no_balance"), (429, "rate_limited"), (500, "server"), (502, "server"), (503, "server"), (400, "invalid"), (422, "invalid"), (404, "invalid")];
        for (status, code) in cases {
            let s = serve(status, vec![], format!("{{\"error\":{{\"message\":\"echo {KEY} and secrets\"}}}}"), 0);
            let (p, _) = provider(&s);
            let e = run(&p, PROMPT).unwrap_err();
            assert_eq!(e.code, code, "status {status}");
            assert!(!e.message.contains(KEY) && !e.message.contains("echo") && !e.message.contains("secrets"), "{}", e.message);
            assert_eq!(e.message, status_error(status).message);
        }
        let messages: std::collections::HashSet<String> = cases.iter().map(|(st, _)| status_error(*st).message).collect();
        assert!(messages.len() >= 5, "401/402/429/5xx/invalid are told apart");
        assert!(status_error(402).message.contains("saldo"));
        assert_eq!(status_error(401).message, "DeepSeek rechazó la clave; revísala con /key deepseek o /setup");
    }

    #[test]
    fn no_key_means_no_request() {
        let s = serve(200, vec![], answer("{}"), 0);
        let p = DeepseekProvider::with_base(&s.base, Arc::new(|| None), Arc::new(SpendLog::new()));
        assert!(p.readiness().is_err());
        let e = run(&p, PROMPT).unwrap_err();
        assert_eq!(e.code, "no_key");
        assert_eq!(s.hits.load(Ordering::SeqCst), 0);
        let ready = DeepseekProvider::with_base(&s.base, key(), Arc::new(SpendLog::new()));
        assert!(ready.readiness().is_ok());
    }

    #[test]
    fn an_oversize_prompt_is_refused_before_anything_is_sent() {
        let s = serve(200, vec![], answer("{}"), 0);
        let (p, _) = provider(&s);
        let big = format!("json {}", "x".repeat(70 * 1024));
        assert_eq!(run(&p, &big).unwrap_err().code, "oversize");
        assert_eq!(s.hits.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_redirect_is_not_followed_so_the_key_never_goes_elsewhere() {
        let other = serve(200, vec![], answer("{}"), 0);
        let first = serve(302, vec![("Location", format!("{}/chat/completions", other.base))], String::new(), 0);
        let (p, _) = provider(&first);
        assert_eq!(run(&p, PROMPT).unwrap_err().code, "invalid");
        assert_eq!(other.hits.load(Ordering::SeqCst), 0, "the second server saw a request");
    }

    #[test]
    fn only_the_real_host_is_ever_used() {
        for base in ["http://api.deepseek.com", "https://api.deepseek.com.evil.example", "https://api.deepseek.com@evil.example", "ftp://api.deepseek.com", ""] {
            let p = DeepseekProvider::with_base(base, key(), Arc::new(SpendLog::new()));
            assert_eq!(run(&p, PROMPT).unwrap_err().code, "invalid", "{base}");
        }
        assert!(crate::deepseek_balance::BASE.starts_with("https://api.deepseek.com"));
    }

    #[test]
    fn a_slow_server_times_out_and_a_closed_port_is_a_network_error() {
        let slow = serve(200, vec![], answer("{}"), 1500);
        let (p, _) = provider(&slow);
        let l = Limits { timeout: Duration::from_millis(300), ..limits() };
        let t = std::time::Instant::now();
        assert_eq!(p.run(PROMPT, &AtomicBool::new(false), &l).unwrap_err().code, "timeout");
        assert!(t.elapsed() < Duration::from_millis(1400), "it did not wait for the slow answer");
        let dead = { let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); format!("http://{}", l.local_addr().unwrap()) };
        let p = DeepseekProvider::with_base(&dead, key(), Arc::new(SpendLog::new()));
        assert_eq!(run(&p, PROMPT).unwrap_err().code, "network");
    }

    #[test]
    fn cancelling_returns_at_once_even_while_the_server_is_still_thinking() {
        let slow = serve(200, vec![], answer("{}"), 3000);
        let (p, _) = provider(&slow);
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(150)); flag.store(true, Ordering::SeqCst); });
        let t = std::time::Instant::now();
        let e = p.run(PROMPT, &stop, &limits()).unwrap_err();
        assert_eq!(e.code, "cancelled");
        assert!(t.elapsed() < Duration::from_millis(1500));
    }

    #[test]
    fn an_answer_bigger_than_the_output_limit_is_not_accepted() {
        let s = serve(200, vec![], answer(&"x".repeat(100 * 1024)), 0);
        let (p, spend) = provider(&s);
        assert_eq!(run(&p, PROMPT).unwrap_err().code, "invalid");
        assert_eq!(spend.since(0).calls, 0, "a rejected answer is not counted as spend");
    }

    #[test]
    fn the_key_is_read_for_each_request_so_changing_it_takes_effect() {
        let s = serve(200, vec![], answer(r#"{"say":"x"}"#), 0);
        let current = Arc::new(Mutex::new("sk-first-0123456789".to_owned()));
        let source = current.clone();
        let p = DeepseekProvider::with_base(&s.base, Arc::new(move || Some(source.lock().unwrap().clone())), Arc::new(SpendLog::new()));
        run(&p, PROMPT).unwrap();
        *current.lock().unwrap() = "sk-second-9876543210".to_owned();
        run(&p, PROMPT).unwrap();
        let seen = s.seen.lock().unwrap();
        assert_eq!(seen[0].1.as_deref(), Some("Bearer sk-first-0123456789"));
        assert_eq!(seen[1].1.as_deref(), Some("Bearer sk-second-9876543210"));
    }

    // ---- the reasoning effort (T3; S3, S4) ---------------------------------------------------------------------
    #[test]
    fn no_effort_or_none_is_the_body_deepseek_has_always_got_and_the_old_helpers_do_not_change() {
        let plain = request_body_for("deepseek-flash", PROMPT);
        assert_eq!(plain["thinking"], json!({"type": "disabled"}));
        assert!(plain.get("reasoning_effort").is_none());
        assert_eq!(request_body_with("deepseek-flash", None, PROMPT), plain);
        assert_eq!(request_body_with("deepseek-flash", Some("none"), PROMPT), plain, "none is no thinking, not a value for the API");
        assert_eq!(request_body(PROMPT), request_body_for(MODEL, PROMPT));
        assert_eq!(plain["stream"], false);
    }

    #[test]
    fn low_high_and_max_turn_thinking_on_and_send_the_level_and_nothing_else_changes() {
        let plain = request_body_for("deepseek-v4-pro", PROMPT);
        for level in ["low", "high", "max"] {
            let body = request_body_with("deepseek-v4-pro", Some(level), PROMPT);
            assert_eq!(body["thinking"], json!({"type": "enabled"}), "{level}");
            assert_eq!(body["reasoning_effort"], level);
            assert!(body.get("max_tokens").is_none(), "{level}: the reasoning counts toward max_tokens, so the API default (64K, 128K for max) applies");
            let mut rest = body.clone();
            rest["thinking"] = plain["thinking"].clone();
            rest.as_object_mut().unwrap().remove("reasoning_effort");
            rest["max_tokens"] = plain["max_tokens"].clone();
            assert_eq!(rest, plain, "{level}: model, messages, stream and JSON mode are untouched");
        }
    }

    #[test]
    fn a_chosen_effort_is_sent_and_the_answer_is_the_content_never_the_reasoning() {
        let s = serve(200, vec![], answer(r#"{"say":"hola"}"#), 0);
        let (p, _) = provider(&s);
        let high = p.with_effort("HIGH").expect("deepseek-flash accepts high");
        assert_eq!((high.name(), high.model(), high.effort()), ("deepseek", "deepseek-flash".to_owned(), Some("high".to_owned())), "the table's spelling");
        assert_eq!(p.effort(), None, "the provider a turn already holds is never changed");
        let reply = high.run(PROMPT, &AtomicBool::new(false), &limits()).unwrap();
        assert_eq!(reply.response, r#"{"say":"hola"}"#, "reasoning_content is present in the response and ignored");
        assert!(!reply.response.contains("SECRETO"));
        let sent: Value = serde_json::from_str(&s.seen.lock().unwrap()[0].3).unwrap();
        assert_eq!((sent["thinking"].clone(), sent["reasoning_effort"].clone()), (json!({"type": "enabled"}), json!("high")));
        // the provider with no effort still sends today's body
        run(&p, PROMPT).unwrap();
        let plain = &s.seen.lock().unwrap()[1].3;
        assert!(!plain.contains("reasoning_effort"));
        assert_eq!(serde_json::from_str::<Value>(plain).unwrap()["thinking"], json!({"type": "disabled"}));
    }

    #[test]
    fn the_none_effort_is_kept_and_sends_the_old_body() {
        let s = serve(200, vec![], answer(r#"{"say":"hola"}"#), 0);
        let (p, _) = provider(&s);
        let none = p.with_effort("none").expect("none is one of DeepSeek's levels");
        assert_eq!(none.effort(), Some("none".to_owned()));
        none.run(PROMPT, &AtomicBool::new(false), &limits()).unwrap();
        let sent = &s.seen.lock().unwrap()[0].3;
        assert!(!sent.contains("reasoning_effort"));
        assert_eq!(serde_json::from_str::<Value>(sent).unwrap()["thinking"], json!({"type": "disabled"}));
    }

    #[test]
    fn an_unknown_effort_is_refused_and_a_model_change_keeps_only_a_valid_one() {
        let (p, _) = provider(&serve(200, vec![], answer("x"), 0));
        for bad in ["xhigh", "ultra", "medium", "", " high", "--evil", "high\""] {
            assert!(p.with_effort(bad).is_none(), "{bad:?}");
        }
        let high = p.with_effort("high").unwrap();
        assert_eq!(high.with_model("deepseek-v4-pro").unwrap().effort(), Some("high".to_owned()), "v4-pro accepts it too");
        assert_eq!(high.with_model("not-in-the-table").unwrap().effort(), None, "a model without a table entry has no efforts: dropped, never sent");
        assert_eq!(high.with_model("deepseek-v4-pro").unwrap().model(), "deepseek-v4-pro");
    }

    #[test]
    fn empty_json_mode_content_retries_once_and_succeeds() {
        let http = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", http.server_addr().to_ip().unwrap());
        let hits = Arc::new(AtomicUsize::new(0));
        let bodies: Arc<std::sync::Mutex<Vec<Value>>> = Arc::default();
        let (hits_bg, bodies_bg) = (hits.clone(), bodies.clone());
        std::thread::spawn(move || {
            for mut rq in http.incoming_requests() {
                let mut text = String::new();
                let _ = std::io::Read::read_to_string(rq.as_reader(), &mut text);
                bodies_bg.lock().unwrap().push(serde_json::from_str(&text).unwrap_or(Value::Null));
                let n = hits_bg.fetch_add(1, Ordering::SeqCst);
                let body = if n == 0 {
                    r#"{"choices":[{"finish_reason":"stop","message":{"content":""}}],"usage":{"prompt_tokens":10,"completion_tokens":0}}"#
                } else {
                    r#"{"choices":[{"finish_reason":"stop","message":{"content":"Prosa, sin sobre: {\"say\":\"ok\"}"}}],"usage":{"prompt_tokens":10,"completion_tokens":5}}"#
                };
                let mut resp = tiny_http::Response::from_string(body).with_status_code(200);
                resp.add_header(tiny_http::Header::from_bytes("Content-Type", "application/json").unwrap());
                let _ = rq.respond(resp);
            }
        });
        let p = DeepseekProvider::with_base(&base, key(), Arc::new(SpendLog::new()));
        let reply = run(&p, PROMPT).unwrap();
        assert_eq!(reply.response, r#"Prosa, sin sobre: {"say":"ok"}"#, "the answer of the retry stands, JSON mode or not");
        assert_eq!(hits.load(Ordering::SeqCst), 2, "must retry once after empty JSON-mode content");
        // S6: the retry leaves JSON mode out; everything else is the same request.
        let bodies = bodies.lock().unwrap();
        assert_eq!(bodies[0]["response_format"], json!({"type": "json_object"}));
        assert!(bodies[1].get("response_format").is_none(), "{}", bodies[1]);
        assert_eq!(bodies[0]["messages"], bodies[1]["messages"]);
    }

    /// odd/tasks/aether-haiku-latency-live-detection.md S6: JSON mode content that does not open as an object (a fragment
    /// from mid-sentence) is not an answer: the turn asks again. Outside JSON mode prose stays an answer.
    #[test]
    fn json_mode_content_that_is_not_an_object_is_invalid_and_prose_outside_it_is_kept() {
        let serve = |content: &'static str| {
            let http = tiny_http::Server::http("127.0.0.1:0").unwrap();
            let base = format!("http://{}", http.server_addr().to_ip().unwrap());
            std::thread::spawn(move || {
                for mut rq in http.incoming_requests() {
                    let mut text = String::new();
                    let _ = std::io::Read::read_to_string(rq.as_reader(), &mut text);
                    let body = serde_json::json!({"choices":[{"finish_reason":"stop","message":{"content":content}}],"usage":{"prompt_tokens":10,"completion_tokens":5}}).to_string();
                    let mut resp = tiny_http::Response::from_string(body).with_status_code(200);
                    resp.add_header(tiny_http::Header::from_bytes("Content-Type", "application/json").unwrap());
                    let _ = rq.respond(resp);
                }
            });
            DeepseekProvider::with_base(&base, key(), Arc::new(SpendLog::new()))
        };
        let fragment = "[[bin]]` deben estar en la parte de `src-tauri` que no entra en el fragmento leído.";
        assert_eq!(run(&serve(fragment), PROMPT).unwrap_err().code, "invalid");
        assert_eq!(run(&serve("```json\n{\"say\":\"ok\"}\n```"), PROMPT).unwrap().response, "```json\n{\"say\":\"ok\"}\n```", "a fenced object is one");
        assert_eq!(run(&serve(fragment), "¿cómo vamos?").unwrap().response, fragment, "no JSON mode: prose is an answer");
    }

    #[test]
    fn sse_done_without_trailing_blank_line_still_completes() {
        let sse_body = concat!(
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"{\\\"say\\\":\\\"ok\\\"}\"},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":4}}\n\n",
            "data: [DONE]\n"
        );
        let mut chunks = Vec::new();
        let (text, _, _) = super::sse::consume(sse_body.as_bytes(), 16 * 1024, |c| { chunks.push(c); Ok(()) }).ok().expect("DONE at EOF without trailing blank line should succeed");
        assert_eq!(text, r#"{"say":"ok"}"#);
        assert_eq!(chunks.concat(), r#"{"say":"ok"}"#);
    }
}

#[cfg(test)] mod live_tests;
