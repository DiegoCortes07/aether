//! Optional direct OpenAI transport: Responses for the native runner, Chat Completions for the text envelope.
use crate::aether::images::ImageInput;
use crate::assistant::{usage::Usage, valid_model, AssistantError, Limits, Provider, ProviderReply};
use crate::assistant_deepseek::KeySource;
use serde_json::{json, Value};
use std::io::{self, BufRead, BufReader, Read};
use std::sync::{atomic::{AtomicBool, Ordering}, mpsc, Arc};
use std::time::{Duration, Instant};

const ENDPOINT: &str = "https://api.openai.com/v1/chat/completions";
mod web_search;
pub(crate) mod responses;
/// Room for the reply and for the reasoning these models do before it, which counts against the same limit: 8192 cut
/// turns short (`finish_reason: "length"`).
pub(crate) const MAX_COMPLETION_TOKENS: u32 = 32_000;

#[derive(Clone)]
pub struct OpenAiApiProvider {
    key: KeySource,
    model: String,
    effort: Option<String>,
    #[cfg(test)]
    endpoint: String,
}

impl OpenAiApiProvider {
    pub fn new(key: KeySource, model: &str) -> Result<Self, AssistantError> {
        if !valid_model(model) { return Err(AssistantError::new("invalid", "Configura un modelo válido para la API de OpenAI")); }
        Ok(Self { key, model: model.into(), effort: None, #[cfg(test)] endpoint: ENDPOINT.into() })
    }

    fn key(&self) -> Option<String> {
        let key = (self.key)()?;
        let key = key.trim();
        (!key.is_empty() && key.bytes().all(|b| b.is_ascii_graphic())).then(|| key.to_owned())
    }

    /// One request; the message's `content` is the plain prompt, or the prompt then the turn's images (`images::openai_content`).
    fn complete(&self, prompt: &str, images: &[ImageInput], stop: &AtomicBool, limits: &Limits, delta: Option<&mut dyn FnMut(&str)>) -> Result<ProviderReply, AssistantError> {
        #[cfg(not(test))]
        let endpoint = ENDPOINT.to_owned();
        #[cfg(test)]
        let endpoint = self.endpoint.clone();
        stream_complete(fail, endpoint, &self.model, prompt, stop, limits, delta, || {
            let key = self.key().ok_or_else(|| fail("no_key"))?;
            let mut body = json!({"model":self.model,"messages":[{"role":"user","content":crate::aether::images::openai_content(prompt, images)}],
                "stream":true,"stream_options":{"include_usage":true},"max_completion_tokens":MAX_COMPLETION_TOKENS});
            if let Some(effort) = self.effort.as_deref() {
                body["reasoning_effort"] = json!(effort);
            }
            Ok((Some(key), body.to_string()))
        })
    }
}

/// One streamed Chat Completions request on a worker thread, shared by every OpenAI-compatible provider. `prepare` runs after the
/// cancel/deadline/size checks and returns the key to send (none: no `Authorization` header) and the request body; `fail` is the
/// provider's own fixed wording.
pub(crate) fn stream_complete(fail: Fail, endpoint: String, model: &str, prompt: &str, stop: &AtomicBool, limits: &Limits,
    mut delta: Option<&mut dyn FnMut(&str)>, prepare: impl FnOnce() -> Result<(Option<String>, String), AssistantError>) -> Result<ProviderReply, AssistantError> {
    let started = Instant::now();
    let idle = crate::aether::turn_progress::IdleClock::envelope();
    let check = || {
        if stop.load(Ordering::SeqCst) { return Err(fail("cancelled")); }
        let left = idle.as_ref().map_or_else(|| limits.timeout.saturating_sub(started.elapsed()), |clock| clock.remaining());
        if left.is_zero() { Err(fail("timeout")) } else { Ok(left) }
    };
    check()?;
    if prompt.len() > limits.input_bytes { return Err(fail("oversize")); }
    let (key, body) = prepare()?;
    let (cap, timeout, streaming) = (limits.output_bytes, limits.timeout, delta.is_some());
    let (tx, rx) = mpsc::sync_channel(4);
    check()?;
    let abandoned = Arc::new(AtomicBool::new(false));
    let _abandon_on_exit = AbandonOnExit(abandoned.clone());
    let socket_idle = idle.as_ref().map(|clock| clock.limit());
    std::thread::Builder::new().spawn(move || {
        let result = (|| {
            let left = timeout.saturating_sub(started.elapsed());
            if left.is_zero() { return Err(fail("timeout")); }
            let resp = if let Some(limit) = socket_idle {
                use crate::assistant::native_api::{stream_request, Wire};
                post_request(stream_request(Wire::OpenAi, &endpoint, limit), key.as_deref(), &body, &abandoned, fail)?
            } else {
                post_with(endpoint.as_ref(), key.as_deref(), &body, left, &abandoned, fail)?
            };
            consume_with(resp.into_reader(), cap, &abandoned, fail, |text| {
                if streaming { tx.send(Update::Delta(text.to_owned())).map_err(|_| fail("cancelled"))?; }
                Ok(())
            })
        })();
        let _ = tx.send(Update::Done(result)); // Receiver may have gone away on cancellation or deadline.
    }).map_err(|_| fail("network"))?;
    // Exiting marks this call abandoned and drops its receiver, but does not interrupt blocked I/O.
    loop {
        let wait = check()?.min(Duration::from_millis(50));
        match rx.recv_timeout(wait) {
            Ok(update) => {
                check()?;
                match update {
                    Update::Delta(text) => if let Some(callback) = &mut delta { callback(&text); },
                    Update::Done(result) => {
                        let (response, usage) = result?;
                        return Ok(ProviderReply { response, model: model.to_owned(),
                            usage: Some(usage.with_elapsed(started.elapsed().as_millis() as u64)) });
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(fail("network")),
        }
    }
}

impl Provider for OpenAiApiProvider {
    fn native_search(&self) -> Option<crate::web_research::NativeSearch> { Some(web_search::capability(self)) }
    fn name(&self) -> &'static str { "openai-api" }
    fn model(&self) -> String { self.model.clone() }
    fn effort(&self) -> Option<String> { self.effort.clone() }
    fn native_runner(&self) -> Option<crate::assistant::native_api::ApiNativeRunner> {
        #[cfg(not(test))]
        let url = ENDPOINT;
        #[cfg(test)]
        let url = self.endpoint.as_str();
        let me = self.clone();
        Some(crate::assistant::native_api::ApiNativeRunner::new(crate::assistant::native_api::Wire::OpenAi, Arc::new(move || me.key()),
            url, &self.model, self.effort.as_deref()))
    }
    fn readiness(&self) -> Result<(), String> { self.key().map(|_| ()).ok_or_else(|| fail("no_key").message) }
    fn with_model(&self, model: &str) -> Option<Arc<dyn Provider>> {
        if !valid_model(model) { return None; }
        let effort = self.effort.as_deref()
            .and_then(|e| crate::assistant::models::find_effort("openai-api", model, e))
            .map(str::to_owned);
        Some(Arc::new(Self { model: model.into(), effort, ..self.clone() }) as Arc<dyn Provider>)
    }
    fn with_effort(&self, effort: &str) -> Option<Arc<dyn Provider>> {
        let level = crate::assistant::models::find_effort("openai-api", &self.model, effort)?;
        Some(Arc::new(Self { effort: Some(level.to_owned()), ..self.clone() }) as Arc<dyn Provider>)
    }
    fn run(&self, prompt: &str, stop: &AtomicBool, limits: &Limits) -> Result<ProviderReply, AssistantError> {
        self.complete(prompt, &[], stop, limits, None)
    }
    fn run_streaming(&self, prompt: &str, stop: &AtomicBool, limits: &Limits, delta: &mut dyn FnMut(&str)) -> Result<ProviderReply, AssistantError> {
        self.complete(prompt, &[], stop, limits, Some(delta))
    }
    fn takes_images(&self) -> bool { true }

    fn run_streaming_with_images(&self, prompt: &str, images: &[ImageInput], stop: &AtomicBool, limits: &Limits, delta: &mut dyn FnMut(&str)) -> Result<ProviderReply, AssistantError> {
        self.complete(prompt, images, stop, limits, Some(delta))
    }
}

struct AbandonOnExit(Arc<AtomicBool>);
impl Drop for AbandonOnExit {
    fn drop(&mut self) { self.0.store(true, Ordering::SeqCst); }
}

/// A provider's fixed wording for a failure code.
pub(crate) type Fail = fn(&'static str) -> AssistantError;
type Answer = (String, Usage);
enum Update { Delta(String), Done(Result<Answer, AssistantError>) }

pub(crate) fn fail(code: &'static str) -> AssistantError {
    // OpenAI itself answers a missing credit with 429; a 402 keeps reading as the unusable answer it always was.
    let code = if code == "payment_required" { "invalid" } else { code };
    AssistantError::new(code, match code {
        "cancelled" => "Cancelado",
        "no_key" => "No hay una clave para la API de OpenAI",
        "unauthorized" => "OpenAI rechazó la clave",
        "rate_limited" => "OpenAI pidió esperar: hay demasiadas peticiones",
        "server" => "OpenAI no está disponible ahora",
        "network" => "No se pudo conectar con OpenAI",
        "timeout" => "OpenAI no respondió dentro del límite de tiempo",
        "oversize" => "La petición o respuesta de OpenAI supera el límite de tamaño",
        "tool_use" => "OpenAI intentó usar una herramienta nativa; se descartó la respuesta",
        "truncated" => "OpenAI no completó la respuesta",
        "no_balance" => "La cuenta de esta clave de OpenAI no tiene saldo",
        "no_model" => "OpenAI no reconoce el modelo elegido para esta clave; cámbialo con /model",
        "rejected" => "OpenAI rechazó la petición: el modelo o una de sus opciones no se admite",
        _ => "OpenAI devolvió una respuesta que no se pudo usar",
    })
}

fn io_code(err: &io::Error) -> &'static str {
    match err.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => "timeout",
        io::ErrorKind::UnexpectedEof => "truncated",
        _ => "network",
    }
}

fn check_abandoned(abandoned: &AtomicBool, fail: Fail) -> Result<(), AssistantError> {
    if abandoned.load(Ordering::SeqCst) { Err(fail("cancelled")) } else { Ok(()) }
}

pub(crate) fn post(endpoint: &str, key: &str, body: &str, timeout: Duration, abandoned: &AtomicBool) -> Result<ureq::Response, AssistantError> {
    post_with(endpoint, Some(key), body, timeout, abandoned, fail)
}

fn http_agent() -> &'static ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| ureq::AgentBuilder::new().redirects(0).max_idle_connections_per_host(4).build())
}

/// `post` for any OpenAI-compatible server: no `key` sends no `Authorization` header at all, and `fail` words the errors.
pub(crate) fn post_with(endpoint: &str, key: Option<&str>, body: &str, timeout: Duration, abandoned: &AtomicBool, fail: Fail) -> Result<ureq::Response, AssistantError> {
    post_request(http_agent().post(endpoint).timeout(timeout), key, body, abandoned, fail)
}

pub(crate) fn post_request(mut request: ureq::Request, key: Option<&str>, body: &str, abandoned: &AtomicBool, fail: Fail) -> Result<ureq::Response, AssistantError> {
    if let Some(key) = key { request = request.set("Authorization", &format!("Bearer {key}")); }
    let request = request.set("Content-Type", "application/json").set("Accept", "text/event-stream");
    check_abandoned(abandoned, fail)?;
    let sent = request.send_string(body);
    let (status, refused) = match sent {
        Ok(resp) if resp.status() == 200 => return Ok(resp),
        Ok(resp) => (resp.status(), None),
        Err(ureq::Error::Status(status, resp)) => (status, Some(resp)),
        Err(ureq::Error::Transport(err)) => {
            let mut cause = std::error::Error::source(&err);
            while let Some(e) = cause {
                if let Some(io) = e.downcast_ref::<io::Error>() { return Err(fail(io_code(io))); }
                cause = e.source();
            }
            return Err(fail("network"));
        }
    };
    // The body is read only for OpenAI's own error code, to tell an account without credit from a rate limit (both 429)
    // and an unknown model from any other bad request; its words are never kept or shown.
    let mut body = String::new();
    if let (400 | 429, Some(resp)) = (status, refused) {
        let _ = resp.into_reader().take(16 * 1024).read_to_string(&mut body);
    }
    let error = serde_json::from_str::<Value>(&body).map(|v| v["error"].clone()).unwrap_or(Value::Null);
    let reason = ["code", "type"].iter().find_map(|field| error[*field].as_str()).unwrap_or_default();
    Err(fail(match status {
        401 | 403 => "unauthorized",
        429 if reason == "insufficient_quota" => "no_balance",
        429 => "rate_limited",
        402 => "payment_required",
        404 => "no_model",
        400 if reason == "model_not_found" => "no_model",
        400 if crate::assistant::overflow::is_error(&error) => return Err(crate::assistant::overflow::error()),
        400 => "rejected",
        500..=599 => "server",
        _ => "invalid",
    }))
}

fn read_line(reader: &mut impl BufRead, line: &mut Vec<u8>, bound: usize, abandoned: &AtomicBool, fail: Fail) -> Result<(), AssistantError> {
    line.clear();
    loop {
        check_abandoned(abandoned, fail)?;
        let available = reader.fill_buf();
        check_abandoned(abandoned, fail)?;
        let available = available.map_err(|e| fail(io_code(&e)))?;
        if available.is_empty() { return Ok(()); }
        let end = available.iter().position(|&b| b == b'\n');
        let n = end.map_or(available.len(), |i| i + 1);
        if n > bound.saturating_sub(line.len()) { return Err(fail("oversize")); }
        line.extend_from_slice(&available[..n]);
        reader.consume(n);
        if end.is_some() { return Ok(()); }
    }
}

#[cfg(test)]
fn consume(reader: impl Read, cap: usize, abandoned: &AtomicBool, emit: impl FnMut(&str) -> Result<(), AssistantError>) -> Result<Answer, AssistantError> {
    consume_with(reader, cap, abandoned, fail, emit)
}

fn consume_with(reader: impl Read, cap: usize, abandoned: &AtomicBool, fail: Fail, mut emit: impl FnMut(&str) -> Result<(), AssistantError>) -> Result<Answer, AssistantError> {
    // Include SSE/JSON overhead without letting comments, long lines or multi-line frames bypass the budget.
    let mut wire_left = cap.saturating_mul(32).saturating_add(64 * 1024);
    let frame_cap = cap.saturating_mul(8).saturating_add(64 * 1024);
    let mut reader = BufReader::new(reader);
    let (mut line, mut frame, mut text) = (Vec::new(), String::new(), String::new());
    let (mut stopped, mut terminal, mut usage) = (false, false, Usage::default());
    let invalid = || fail("invalid");
    loop {
        read_line(&mut reader, &mut line, wire_left.min(frame_cap), abandoned, fail)?;
        if line.is_empty() {
            // This is the end of the HTTP response body, not necessarily the end of the connection.
            return if terminal { Ok((text, usage)) } else { Err(fail("truncated")) };
        }
        if line.last() != Some(&b'\n') { return Err(if terminal { invalid() } else { fail("truncated") }); }
        wire_left -= line.len();
        let line = std::str::from_utf8(&line).map_err(|_| invalid())?.trim_end_matches('\n');
        let line = line.strip_suffix('\r').unwrap_or(line);
        if !line.is_empty() {
            let (field, value) = line.split_once(':').unwrap_or((line, ""));
            let value = value.strip_prefix(' ').unwrap_or(value);
            if field == "event" && value == "error" { return Err(invalid()); }
            if field == "data" {
                if terminal { return Err(invalid()); } // Includes duplicate DONE and native tool suffixes.
                if frame.len().saturating_add(value.len()).saturating_add(1) > frame_cap { return Err(fail("oversize")); }
                frame.push_str(value);
                frame.push('\n');
            }
            continue;
        }
        if frame.is_empty() { continue; }
        if frame.trim() == "[DONE]" {
            if !stopped || text.trim().is_empty() { return Err(invalid()); }
            terminal = true;
            frame.clear();
            continue;
        }
        let event: Value = serde_json::from_str(&frame).map_err(|_| invalid())?;
        frame.clear();
        if !event["error"].is_null() || event["type"] == "error" {
            if text.is_empty() && crate::assistant::overflow::is_error(&event["error"]) { return Err(crate::assistant::overflow::error()); }
            return Err(invalid());
        }
        let counts = &event["usage"];
        if counts.is_object() {
            usage = Usage {
                input: counts["prompt_tokens"].as_u64(),
                output: counts["completion_tokens"].as_u64(),
                cache_read: counts["prompt_tokens_details"]["cached_tokens"].as_u64(),
                ..Usage::default()
            }.with_derived_miss();
        } else if !counts.is_null() { return Err(invalid()); }
        let choices = event["choices"].as_array().ok_or_else(invalid)?;
        if choices.is_empty() && stopped && counts.is_object() { continue; }
        let [choice] = choices.as_slice() else { return Err(invalid()); };
        let delta = &choice["delta"];
        let finish = choice.get("finish_reason").ok_or_else(invalid)?;
        // Check native attempts even after a stop, before DONE.
        if matches!(finish.as_str(), Some("tool_calls" | "function_call")) || !delta["function_call"].is_null()
            || (!delta["tool_calls"].is_null() && !delta["tool_calls"].as_array().is_some_and(Vec::is_empty)) {
            return Err(fail("tool_use"));
        }
        if !delta["refusal"].is_null() && delta["refusal"].as_str() != Some("") { return Err(invalid()); }
        if stopped || choice["index"].as_u64() != Some(0) || !delta.is_object() { return Err(invalid()); }
        match finish.as_str() {
            Some("stop") => stopped = true,
            Some("length") => return Err(fail("truncated")),
            None if finish.is_null() => {},
            _ => return Err(invalid()),
        }
        if !delta["content"].is_null() {
            let content = delta["content"].as_str().ok_or_else(invalid)?;
            if content.len() > cap.saturating_sub(text.len()) { return Err(fail("oversize")); }
            if !content.is_empty() {
                check_abandoned(abandoned, fail)?;
                text.push_str(content);
                emit(content)?;
            }
        }
    }
}

#[cfg(test)]
mod tests;
