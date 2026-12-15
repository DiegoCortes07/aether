//! Generic OpenAI-compatible Chat Completions provider: one `CompatProvider` serves every registry row that has a `compat`
//! field (`registry::Compat`), the keyless loopback `local` and any keyed API on a fixed https endpoint (OpenRouter, Groq…).
//! It reuses the shared OpenAI streaming transport (`assistant_openai_api`): a keyed row sends `Authorization: Bearer <key>`
//! only to its own fixed endpoint (redirects are off), a keyless row sends no header at all. The request carries the model, the
//! messages, `stream` and `stream_options.include_usage` and nothing else: no token limit and no reasoning effort, unless the row's
//! `Quirks` say otherwise (a token-cap field, no `stream_options`). The model is
//! free text. Every failure is a fixed Spanish sentence that names the row's label; the server's own words are never passed through.
use crate::aether::images::ImageInput;
use crate::assistant::native_api::{ApiNativeRunner, Wire};
use crate::assistant::registry::{Compat, CompatKey, Endpoint, EngineInfo, MaxTokensField};
use crate::assistant::{valid_model, AssistantError, Limits, Provider, ProviderReply};
use crate::assistant_deepseek::KeySource;
use crate::assistant_openai_api::stream_complete;
use serde_json::json;
use std::sync::{atomic::AtomicBool, Arc};

/// The provider of one compat row. Whatever is wrong with the address, the key or the model only ever shows as "not ready".
#[derive(Clone)]
pub struct CompatProvider {
    row: &'static EngineInfo,
    key: Option<KeySource>,
    endpoint: Result<String, &'static str>,
    model: Option<String>,
}

fn compat(row: &'static EngineInfo) -> &'static Compat {
    row.compat.as_ref().expect("a compat provider is built from a row with a `compat`")
}

impl CompatProvider {
    /// For `row` (it must have a `compat`) with the key source of a keyed row (ignored by a keyless one, which never reads a
    /// key) and a model (`None`, or one `valid_model` refuses: no model yet). A loopback row takes its default address.
    pub fn for_row(row: &'static EngineInfo, key: Option<KeySource>, model: Option<&str>) -> Self {
        Self::new(row, key, None, model)
    }

    /// `for_row` with the value of the row's address variable, which only a loopback row reads (`None` or empty: its default).
    pub fn new(row: &'static EngineInfo, key: Option<KeySource>, base: Option<&str>, model: Option<&str>) -> Self {
        let endpoint = match compat(row).endpoint {
            Endpoint::Fixed(url) => Ok(url.to_owned()),
            Endpoint::Loopback { default, refused, .. } => {
                crate::assistant_local::parse_loopback(base, default, refused).map(|e| e.chat_url().to_owned())
            }
        };
        Self { row, key, endpoint, model: model.filter(|m| valid_model(m)).map(str::to_owned) }
    }

    /// Sends to `url` instead of the row's endpoint, so a test can answer from a mock.
    #[cfg(test)]
    pub(crate) fn with_url(mut self, url: &str) -> Self {
        self.endpoint = Ok(url.to_owned());
        self
    }

    fn stored_key(&self) -> Option<String> {
        let key = (self.key.as_ref()?)()?;
        let key = key.trim();
        (!key.is_empty() && key.bytes().all(|b| b.is_ascii_graphic())).then(|| key.to_owned())
    }

    /// The address and the model, or the fixed reason there is nothing to ask. Passive: no network.
    fn target(&self) -> Result<(&str, &str), AssistantError> {
        let url = self.endpoint.as_ref().map_err(|reason| AssistantError::new("config", *reason))?;
        let model = self.model.as_deref().ok_or_else(|| AssistantError::new("config", compat(self.row).no_model))?;
        Ok((url, model))
    }

    /// One request; the message's `content` is the plain prompt, or the prompt then the turn's images (`images::openai_content`).
    fn complete(&self, prompt: &str, images: &[ImageInput], stop: &AtomicBool, limits: &Limits, delta: Option<&mut dyn FnMut(&str)>) -> Result<ProviderReply, AssistantError> {
        let wording = compat(self.row);
        let (url, model) = self.target()?;
        stream_complete(wording.fail, url.to_owned(), model, prompt, stop, limits, delta, || {
            let key = match wording.key {
                CompatKey::None => None,
                CompatKey::Store { .. } => Some(self.stored_key().ok_or_else(|| (wording.fail)("no_key"))?),
            };
            let mut body = json!({"model": model, "messages": [{"role": "user", "content": crate::aether::images::openai_content(prompt, images)}], "stream": true});
            let quirks = wording.quirks;
            if quirks.usage_in_streaming { body["stream_options"] = json!({"include_usage": true}); }
            match quirks.max_tokens_field {
                MaxTokensField::None => {}
                MaxTokensField::MaxTokens(n) => body["max_tokens"] = json!(n),
                MaxTokensField::MaxCompletionTokens(n) => body["max_completion_tokens"] = json!(n),
            }
            Ok((key, body.to_string()))
        })
    }
}

impl Provider for CompatProvider {
    fn name(&self) -> &'static str { self.row.id }
    fn model(&self) -> String { self.model.clone().unwrap_or_default() }
    fn readiness(&self) -> Result<(), String> {
        if let CompatKey::Store { missing, .. } = compat(self.row).key {
            if self.stored_key().is_none() { return Err(missing.to_owned()); }
        }
        self.target().map(|_| ()).map_err(|e| e.message)
    }
    fn with_model(&self, model: &str) -> Option<Arc<dyn Provider>> {
        valid_model(model).then(|| Arc::new(Self { model: Some(model.to_owned()), ..self.clone() }) as Arc<dyn Provider>)
    }
    fn native_runner(&self) -> Option<ApiNativeRunner> {
        let (url, model) = self.target().ok()?;
        let key: KeySource = match compat(self.row).key {
            CompatKey::None => Arc::new(|| None),
            CompatKey::Store { .. } => {
                let me = self.clone();
                Arc::new(move || me.stored_key())
            }
        };
        Some(ApiNativeRunner::new(Wire::Compat(self.row.id), key, url, model, None))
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

/// The fixed sentence of a failure code of the row called `label` (whose `/key` alias is `alias`). Never carries the server's
/// words or the model's name.
pub(crate) fn fail(label: &str, alias: &str, code: &'static str) -> AssistantError {
    // A compatible API without credit answers 402 (OpenRouter does).
    let code = if code == "payment_required" { "no_balance" } else { code };
    AssistantError::new(code, match code {
        "cancelled" => "Cancelado".to_owned(),
        "no_key" => format!("Sin API key de {label}. Usa /key {alias} o /setup."),
        "unauthorized" => format!("{label} rechazó la clave. Cámbiala con /key {alias}."),
        "rate_limited" => format!("{label} pidió esperar: hay demasiadas peticiones."),
        "no_balance" => format!("La cuenta de esta clave de {label} no tiene saldo."),
        "server" => format!("{label} no está disponible ahora."),
        "network" => format!("No se pudo conectar con {label}."),
        "timeout" => format!("{label} no respondió dentro del límite de tiempo."),
        "oversize" => format!("La petición o respuesta de {label} supera el límite de tamaño."),
        "tool_use" => format!("{label} intentó usar una herramienta nativa; se descartó la respuesta."),
        "truncated" => format!("{label} no completó la respuesta."),
        "no_model" => format!("{label} no reconoce el modelo elegido; cámbialo con /model."),
        "rejected" => format!("{label} rechazó la petición: el modelo o una de sus opciones no se admite."),
        _ => format!("{label} devolvió una respuesta que no se pudo usar."),
    })
}

#[cfg(test)]
mod tests;
