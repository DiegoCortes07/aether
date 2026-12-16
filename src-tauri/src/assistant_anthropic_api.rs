//! Optional direct Anthropic Messages provider.
use crate::aether::images::ImageInput;
use crate::assistant::{usage::Usage, valid_model, AssistantError, Limits, Provider, ProviderReply};
use crate::assistant_deepseek::KeySource;
use serde_json::{json, Value};
use std::io::{self, ErrorKind};
use std::sync::{atomic::{AtomicBool, Ordering}, mpsc, Arc};
use std::time::{Duration, Instant};

mod sse;
mod web_search;
const ENDPOINT: &str = "https://api.anthropic.com/v1/messages";
/// Room for the reply and for the thinking Claude 5.x does before it, which counts against the same limit: 8192 cut
/// turns short. Every model of the table accepts this much.
pub(crate) const MAX_TOKENS: u32 = 32_000;

#[derive(Clone)]
pub struct AnthropicApiProvider {
    key: KeySource,
    model: String,
    effort: Option<String>,
    rules_prefix: Arc<str>,
    #[cfg(test)]
    test_endpoint: Option<String>,
}

impl AnthropicApiProvider {
    pub fn new(key: KeySource, model: &str, rules_prefix: &str) -> Result<Self, AssistantError> {
        if !valid_model(model) { return Err(AssistantError::new("invalid", "Se requiere un modelo válido para la API de Anthropic")); }
        Ok(Self { key, model: model.to_owned(), effort: None, rules_prefix: rules_prefix.into(), #[cfg(test)] test_endpoint: None })
    }

    #[cfg(test)]
    fn loopback(mut self, addr: std::net::SocketAddr) -> Self {
        assert!(addr.ip().is_loopback());
        self.test_endpoint = Some(format!("http://{addr}/v1/messages"));
        self
    }

    fn endpoint(&self) -> &str {
        #[cfg(test)]
        if let Some(url) = &self.test_endpoint { return url; }
        ENDPOINT
    }

    fn stored_key(&self) -> Option<String> {
        (self.key)().map(|k| k.trim().to_owned()).filter(|k| !k.is_empty() && k.bytes().all(|b| b.is_ascii_graphic()))
    }

    /// The request: the message's `content` is the plain prompt, or the turn's images then the prompt (`images::anthropic_content`).
    fn body(&self, prompt: &str, images: &[ImageInput]) -> Value {
        let prefix = self.rules_prefix.as_ref();
        let rest = (!prefix.is_empty()).then(|| prompt.strip_prefix(prefix)).flatten();
        let mut body = json!({"model": self.model, "max_tokens": MAX_TOKENS, "stream": true,
            "messages": [{"role": "user", "content": crate::aether::images::anthropic_content(rest.unwrap_or(prompt), images)}]});
        if rest.is_some() {
            body["system"] = json!([{"type": "text", "text": prefix, "cache_control": {"type": "ephemeral"}}]);
        }
        if let Some(effort) = self.effort.as_deref() {
            body["output_config"] = json!({"effort": effort});
        }
        body
    }
}

pub(crate) fn fail(code: &'static str) -> AssistantError {
    AssistantError::new(code, match code {
        "cancelled" => "Cancelado",
        "no_key" => "No hay una clave de Anthropic válida configurada",
        "unauthorized" => "Anthropic rechazó la clave",
        "rate_limited" => "Anthropic pidió esperar: hay demasiadas peticiones",
        "server" => "Anthropic no está disponible ahora",
        "network" => "Se interrumpió la conexión con Anthropic",
        "timeout" => "Anthropic no respondió dentro del límite de tiempo",
        "oversize" => "La petición o respuesta supera el límite de Anthropic",
        "tool_use" => "Anthropic intentó usar una herramienta nativa; se descartó la respuesta",
        "truncated" => "Anthropic no completó la respuesta",
        "no_balance" => "La cuenta de esta clave de Anthropic no tiene saldo",
        "no_model" => "Anthropic no reconoce el modelo elegido; cámbialo con /model",
        "rejected" => "Anthropic rechazó la petición: el modelo o una de sus opciones no se admite",
        _ => "Anthropic no devolvió una respuesta válida",
    })
}

/// Why Anthropic refused the request, as one of the fixed codes above. The body is read only to tell an account without
/// credit from any other bad request (both arrive as 400); its words are never kept or shown.
fn refused(status: u16, response: Option<ureq::Response>) -> AssistantError {
    let error = response.filter(|_| status == 400).map(crate::assistant::overflow::bad_request).unwrap_or(Value::Null);
    fail(match status {
        402 => "no_balance",
        400 if error["type"] == "billing_error" || error["message"].as_str().is_some_and(|m| m.contains("credit balance")) => "no_balance",
        400 if crate::assistant::overflow::is_error(&error) => return crate::assistant::overflow::error(),
        400 => "rejected",
        401 | 403 => "unauthorized",
        404 => "no_model",
        429 => "rate_limited",
        500..=599 => "server",
        _ => "invalid",
    })
}

fn io_error(err: io::Error) -> AssistantError {
    fail(match err.kind() {
        ErrorKind::TimedOut | ErrorKind::WouldBlock => "timeout",
        ErrorKind::UnexpectedEof => "truncated",
        _ => "network",
    })
}

fn http_agent() -> &'static ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| ureq::AgentBuilder::new().redirects(0).max_idle_connections_per_host(4).user_agent("aether-radar").build())
}

pub(crate) fn send(url: &str, key: &str, body: &str, timeout: Duration) -> Result<ureq::Response, AssistantError> {
    send_request(http_agent().post(url).timeout(timeout), key, body)
}

pub(crate) fn send_request(request: ureq::Request, key: &str, body: &str) -> Result<ureq::Response, AssistantError> {
    match request.set("x-api-key", key).set("anthropic-version", "2023-06-01")
        .set("content-type", "application/json").set("accept", "text/event-stream").send_string(body) {
        Ok(r) if r.status() == 200 => Ok(r),
        Ok(r) => Err(refused(r.status(), None)),
        Err(ureq::Error::Status(code, r)) => Err(refused(code, Some(r))),
        Err(ureq::Error::Transport(t)) => {
            let mut cause = std::error::Error::source(&t);
            while let Some(e) = cause {
                if e.downcast_ref::<io::Error>().is_some_and(|e| matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock)) {
                    return Err(fail("timeout"));
                }
                cause = e.source();
            }
            Err(fail("network"))
        }
    }
}

impl Provider for AnthropicApiProvider {
    fn native_search(&self) -> Option<crate::web_research::NativeSearch> { Some(web_search::capability(self)) }
    fn name(&self) -> &'static str { "anthropic-api" }
    fn model(&self) -> String { self.model.clone() }
    fn effort(&self) -> Option<String> { self.effort.clone() }
    fn with_model(&self, model: &str) -> Option<Arc<dyn Provider>> {
        let model = crate::assistant::models::canonical("anthropic-api", model);
        if !valid_model(model) { return None; }
        let effort = self.effort.as_deref()
            .and_then(|e| crate::assistant::models::find_effort("anthropic-api", model, e))
            .map(str::to_owned);
        Some(Arc::new(Self { model: model.into(), effort, ..self.clone() }) as Arc<dyn Provider>)
    }
    fn with_effort(&self, effort: &str) -> Option<Arc<dyn Provider>> {
        let level = crate::assistant::models::find_effort("anthropic-api", &self.model, effort)?;
        Some(Arc::new(Self { effort: Some(level.to_owned()), ..self.clone() }) as Arc<dyn Provider>)
    }
    fn native_runner(&self) -> Option<crate::assistant::native_api::ApiNativeRunner> {
        let me = self.clone();
        Some(crate::assistant::native_api::ApiNativeRunner::new(crate::assistant::native_api::Wire::Anthropic, Arc::new(move || me.stored_key()),
            self.endpoint(), &self.model, self.effort.as_deref()))
    }
    fn readiness(&self) -> Result<(), String> { self.stored_key().map(|_| ()).ok_or_else(|| fail("no_key").message) }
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

struct Abandon(Arc<AtomicBool>);
impl Drop for Abandon {
    fn drop(&mut self) { self.0.store(true, Ordering::SeqCst); }
}
enum Update { Text(String), Done(Result<(String, Usage), AssistantError>) }

impl AnthropicApiProvider {
    fn complete(&self, prompt: &str, images: &[ImageInput], stop: &AtomicBool, limits: &Limits, mut delta: Option<&mut dyn FnMut(&str)>) -> Result<ProviderReply, AssistantError> {
        let started = Instant::now();
        let (timeout, cap) = (limits.timeout, limits.output_bytes);
        let idle = crate::aether::turn_progress::IdleClock::envelope();
        let socket_idle = idle.as_ref().map(|clock| clock.limit());
        let left = move || idle.as_ref().map_or_else(|| timeout.saturating_sub(started.elapsed()), |clock| clock.remaining());
        let remaining = left.clone();
        let check = move |flag: &AtomicBool| {
            if flag.load(Ordering::SeqCst) { Err(fail("cancelled")) }
            else if left().is_zero() { Err(fail("timeout")) }
            else { Ok(()) }
        };
        check(stop)?;
        if prompt.len() > limits.input_bytes { return Err(fail("oversize")); }
        let key = self.stored_key().ok_or_else(|| fail("no_key"))?;
        let body = self.body(prompt, images).to_string();
        let url = self.endpoint().to_owned();
        let preview = delta.is_some();
        let (tx, rx) = mpsc::sync_channel(4);
        let abandon = Abandon(Arc::new(AtomicBool::new(false)));
        let worker_flag = abandon.0.clone();
        check(stop)?;
        let worker_check = check.clone();
        std::thread::Builder::new().spawn(move || {
            let check = || worker_check(&worker_flag);
            let result = (|| {
                check()?;
                let remaining = timeout.saturating_sub(started.elapsed());
                if remaining.is_zero() { return Err(fail("timeout")); }
                let response = if let Some(limit) = socket_idle {
                    use crate::assistant::native_api::{stream_request, Wire};
                    send_request(stream_request(Wire::Anthropic, &url, limit), &key, &body)?
                } else { send(&url, &key, &body, remaining)? };
                let (text, usage) = sse::consume(response.into_reader(), cap, check, |chunk| {
                    if preview { tx.send(Update::Text(chunk.to_owned())).map_err(|_| fail("cancelled"))?; }
                    Ok(())
                })?;
                Ok((text, usage.with_elapsed(started.elapsed().as_millis() as u64)))
            })();
            let _ = tx.send(Update::Done(result));
        }).map_err(|_| fail("network"))?;
        loop {
            check(stop)?;
            let wait = remaining().min(Duration::from_millis(25));
            let update = rx.recv_timeout(wait);
            check(stop)?;
            match update {
                Ok(Update::Text(text)) => if let Some(cb) = &mut delta { cb(&text); },
                Ok(Update::Done(done)) => {
                    let (response, usage) = done?;
                    return Ok(ProviderReply { response, model: self.model.clone(), usage: Some(usage) });
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {},
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(fail("network")),
            }
        }
    }
}

#[cfg(test)]
mod tests;
