//! Explicit direct-API engine IDs and process-only configuration. Not a model catalog.
use super::{AssistantError, Provider};
use crate::assistant_deepseek::KeySource;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Engine { Anthropic, OpenAi }

pub(crate) const ENGINES: [Engine; 2] = [Engine::Anthropic, Engine::OpenAi];
pub(crate) const EFFORT_UNSUPPORTED: &str = "Este proveedor API no admite /effort; no se cambió nada.";

impl Engine {
    pub(crate) fn from_id(id: &str) -> Option<Self> {
        ENGINES.into_iter().find(|e| e.id() == id)
    }

    pub(crate) fn id(self) -> &'static str {
        match self { Self::Anthropic => "anthropic-api", Self::OpenAi => "openai-api" }
    }

    pub(crate) fn model_help(self) -> &'static str {
        match self {
            Self::Anthropic => "Modelo de solo lectura: configura AETHER_ANTHROPIC_MODEL y reinicia AETHER.",
            Self::OpenAi => "Modelo de solo lectura: configura AETHER_OPENAI_MODEL y reinicia AETHER.",
        }
    }

    pub(crate) fn model_required(self) -> &'static str {
        match self {
            Self::Anthropic => "Configura AETHER_ANTHROPIC_MODEL.",
            Self::OpenAi => "Configura AETHER_OPENAI_MODEL.",
        }
    }

    pub(crate) fn key_required(self) -> &'static str {
        match self {
            Self::Anthropic => "Configura ANTHROPIC_API_KEY.",
            Self::OpenAi => "Configura OPENAI_API_KEY.",
        }
    }

    /// The model is frozen at assembly; the key is only read inside the provider's closure.
    pub(crate) fn configure(self, read: impl Fn(&str) -> Option<String> + Send + Sync + 'static) -> Result<Arc<dyn Provider>, AssistantError> {
        let (model_env, key_env) = match self {
            Self::Anthropic => ("AETHER_ANTHROPIC_MODEL", "ANTHROPIC_API_KEY"),
            Self::OpenAi => ("AETHER_OPENAI_MODEL", "OPENAI_API_KEY"),
        };
        let model = read(model_env).ok_or_else(|| AssistantError::new("api_config", self.model_required()))?;
        let key: KeySource = Arc::new(move || read(key_env));
        match self {
            Self::Anthropic => Ok(Arc::new(crate::assistant_anthropic_api::AnthropicApiProvider::new(key, &model, crate::aether::stable_prompt_prefix())?)),
            Self::OpenAi => Ok(Arc::new(crate::assistant_openai_api::OpenAiApiProvider::new(key, &model)?)),
        }
    }
}
