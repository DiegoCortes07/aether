//! Local engine: any OpenAI-compatible Chat Completions server on the user's own machine (Ollama by default). It is the
//! keyless, loopback row of the generic compat provider (`assistant_compat`, registry row `local`) and keeps what is its own: the
//! address is validated to be loopback before anything is sent (`parse_base`), no key is ever sent, the model is free text, and
//! neither a token limit nor a reasoning effort goes in the request (some models then put their whole chain of thought inside
//! `content`). A `delta.reasoning` the server streams is ignored by the shared parser: never shown, never part of the answer.
//! Every failure is a fixed Spanish sentence; the server's own words are never passed through.
use crate::assistant::native_api::ApiNativeRunner;
use crate::assistant::{registry, AssistantError, Limits, Provider, ProviderReply};
use crate::assistant_compat::CompatProvider;
use std::sync::{atomic::AtomicBool, Arc};

/// The environment variables that choose the server and the model.
pub const URL_ENV: &str = "AETHER_LOCAL_URL";
pub const MODEL_ENV: &str = "AETHER_LOCAL_MODEL";
pub(crate) const DEFAULT_BASE: &str = "http://127.0.0.1:11434/v1";
/// Why an `AETHER_LOCAL_URL` was refused.
pub const BAD_URL: &str = "AETHER_LOCAL_URL debe ser una dirección local (http://127.0.0.1:<puerto>/v1).";
/// Why there is nothing to ask.
pub const NO_MODEL: &str = "Configura el modelo local con /model <nombre> o AETHER_LOCAL_MODEL.";

/// A validated loopback server: the only kind of address a request is ever sent to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint { chat_url: String }

impl Endpoint {
    /// `http://<loopback>[:port]<base path>/chat/completions`.
    pub fn chat_url(&self) -> &str { &self.chat_url }
}

/// Validates the value of `AETHER_LOCAL_URL` (`None` or empty: Ollama's default). Accepts only `http` and a host that is exactly
/// `127.0.0.1`, `[::1]` or `localhost` (written as `127.0.0.1`, never resolved), an optional port of 1-65535 and an optional plain
/// path (default `/v1`). Anything else, including userinfo, a query, a fragment, whitespace or any other host, is refused.
pub fn parse_base(raw: Option<&str>) -> Result<Endpoint, &'static str> { parse_loopback(raw, DEFAULT_BASE, BAD_URL) }

/// `parse_base` for any loopback row: `default` stands for an unset value and `refused` is what a refusal says.
pub(crate) fn parse_loopback(raw: Option<&str>, default: &str, refused: &'static str) -> Result<Endpoint, &'static str> {
    let raw = raw.filter(|r| !r.is_empty()).unwrap_or(default);
    if !raw.bytes().all(|b| b.is_ascii_graphic()) || raw.contains(['\u{5c}', '%', '?', '#', '@']) { return Err(refused); }
    let (scheme, rest) = raw.split_once("://").ok_or(refused)?;
    if !scheme.eq_ignore_ascii_case("http") { return Err(refused); }
    let (authority, path) = rest.find('/').map_or((rest, ""), |i| rest.split_at(i));
    let authority = authority.to_ascii_lowercase();
    let (host, port) = if let Some(after) = authority.strip_prefix("[::1]") {
        ("[::1]", after)
    } else {
        let (host, port) = authority.find(':').map_or((authority.as_str(), ""), |i| authority.split_at(i));
        (match host { "127.0.0.1" | "localhost" => "127.0.0.1", _ => return Err(refused) }, port)
    };
    let port = match port.strip_prefix(':') {
        None if port.is_empty() => String::new(),
        Some(digits) if (1..=5).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit())
            && matches!(digits.parse::<u32>(), Ok(1..=65535)) => format!(":{digits}"),
        _ => return Err(refused),
    };
    let path = path.strip_suffix('/').unwrap_or(path);
    let path = if path.is_empty() { "/v1" } else { path };
    let plain = |segment: &str| !matches!(segment, "" | "." | "..") && segment.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'-'));
    if !path[1..].split('/').all(plain) { return Err(refused); }
    Ok(Endpoint { chat_url: format!("http://{host}{port}{path}/chat/completions") })
}

/// The local provider: the generic compat provider on the `local` row. The address is checked when it is built, so a refused
/// one only ever shows as "not ready".
#[derive(Clone)]
pub struct LocalProvider(CompatProvider);

fn row() -> &'static registry::EngineInfo { registry::get("local").expect("the local row") }

impl LocalProvider {
    /// From a base URL (`None`: the default) and a model name (`None`, or one `valid_model` refuses: no model yet).
    pub fn new(base: Option<&str>, model: Option<&str>) -> Self {
        Self(CompatProvider::new(row(), None, base, model))
    }

    /// From `AETHER_LOCAL_URL` and `AETHER_LOCAL_MODEL`.
    pub fn from_env() -> Self {
        let var = |name: &str| std::env::var(name).ok();
        Self::new(var(URL_ENV).as_deref(), var(MODEL_ENV).as_deref().map(str::trim))
    }
}

impl Provider for LocalProvider {
    fn name(&self) -> &'static str { self.0.name() }
    fn model(&self) -> String { self.0.model() }
    fn readiness(&self) -> Result<(), String> { self.0.readiness() }
    fn with_model(&self, model: &str) -> Option<Arc<dyn Provider>> { self.0.with_model(model) }
    fn native_runner(&self) -> Option<ApiNativeRunner> { self.0.native_runner() }
    fn run(&self, prompt: &str, stop: &AtomicBool, limits: &Limits) -> Result<ProviderReply, AssistantError> { self.0.run(prompt, stop, limits) }
    fn run_streaming(&self, prompt: &str, stop: &AtomicBool, limits: &Limits, delta: &mut dyn FnMut(&str)) -> Result<ProviderReply, AssistantError> {
        self.0.run_streaming(prompt, stop, limits, delta)
    }
    fn takes_images(&self) -> bool { true }

    fn run_streaming_with_images(&self, prompt: &str, images: &[crate::aether::images::ImageInput], stop: &AtomicBool, limits: &Limits, delta: &mut dyn FnMut(&str)) -> Result<ProviderReply, AssistantError> {
        self.0.run_streaming_with_images(prompt, images, stop, limits, delta)
    }
}

/// The fixed sentence of a failure code. Never carries the server's words or the model's name.
pub(crate) fn fail(code: &'static str) -> AssistantError {
    // A local server has no credit to run out of: a 402 stays an unusable answer.
    let code = if code == "payment_required" { "invalid" } else { code };
    AssistantError::new(code, match code {
        "cancelled" => "Cancelado",
        "no_key" => NO_MODEL,
        "unauthorized" => "El servidor local pidió una clave, que AETHER no envía a servidores locales.",
        "rate_limited" => "El servidor local está ocupado: hay demasiadas peticiones.",
        "server" => "El servidor local falló al responder.",
        "network" => "No se pudo conectar con el servidor local (¿está abierto Ollama?).",
        "timeout" => "El servidor local no respondió dentro del límite de tiempo.",
        "oversize" => "La petición o respuesta del servidor local supera el límite de tamaño.",
        "tool_use" => "El servidor local intentó usar una herramienta nativa; se descartó la respuesta.",
        "truncated" => "El servidor local no completó la respuesta.",
        "no_model" => "El servidor local no tiene ese modelo: descárgalo (por ejemplo, ollama pull <modelo>) o elige otro con /model.",
        "rejected" => "El servidor local rechazó la petición: el modelo o una de sus opciones no se admite.",
        _ => "El servidor local devolvió una respuesta que no se pudo usar.",
    })
}

#[cfg(test)]
mod tests;
