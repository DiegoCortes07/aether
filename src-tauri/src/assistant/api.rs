//! Explicit direct-API engine IDs, OS credential storage, and configuration.
use super::{models, registry, AssistantError, Provider};
use crate::assistant_deepseek::KeySource;
use crate::deepseek_balance::{KeyStore, OsKeyStore};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Engine { Anthropic, OpenAi }

pub(crate) const ENGINES: [Engine; 2] = [Engine::Anthropic, Engine::OpenAi];

impl Engine {
    pub(crate) fn from_id(id: &str) -> Option<Self> {
        registry::get(id)?.api
    }

    pub(crate) fn from_key_target(target: &str) -> Option<Self> {
        registry::ENGINES.iter().find(|e| e.key_aliases.iter().any(|a| target.eq_ignore_ascii_case(a)))?.api
    }

    pub(crate) fn id(self) -> &'static str {
        registry::ENGINES.iter().find(|e| e.api == Some(self)).expect("every API engine has a registry row").id
    }

    pub(crate) fn key_account(self) -> &'static str {
        match self { Self::Anthropic => "anthropic-api-key", Self::OpenAi => "openai-api-key" }
    }

    pub(crate) fn key_env(self) -> &'static str {
        match self { Self::Anthropic => "ANTHROPIC_API_KEY", Self::OpenAi => "OPENAI_API_KEY" }
    }

    pub(crate) fn model_env(self) -> &'static str {
        match self { Self::Anthropic => "AETHER_ANTHROPIC_MODEL", Self::OpenAi => "AETHER_OPENAI_MODEL" }
    }

    pub(crate) fn audit_kind(self) -> &'static str {
        match self { Self::Anthropic => "anthropic_key", Self::OpenAi => "openai_key" }
    }

    pub(crate) fn default_model(self) -> &'static str {
        models::default_model(self.id()).unwrap_or(match self {
            Self::Anthropic => "claude-sonnet-5-5",
            Self::OpenAi => "gpt-6.1-sol",
        })
    }

    pub(crate) fn os_key_store(self) -> OsKeyStore {
        OsKeyStore::new(self.key_account())
    }

    pub(crate) fn model_required(self) -> &'static str {
        match self {
            Self::Anthropic => "Configura AETHER_ANTHROPIC_MODEL.",
            Self::OpenAi => "Configura AETHER_OPENAI_MODEL.",
        }
    }

    pub(crate) fn key_required(self) -> &'static str {
        match self {
            Self::Anthropic => "Sin API key de Anthropic. Usa /key anthropic o /setup.",
            Self::OpenAi => "Sin API key de OpenAI. Usa /key openai o /setup.",
        }
    }

    /// Configures a direct API engine using the given reader (tests or env-only assembly).
    pub(crate) fn configure(self, read: impl Fn(&str) -> Option<String> + Send + Sync + 'static) -> Result<Arc<dyn Provider>, AssistantError> {
        let model_env = self.model_env();
        let key_env = self.key_env();
        let model = read(model_env).unwrap_or_else(|| self.default_model().to_owned());
        let key: KeySource = Arc::new(move || read(key_env));
        match self {
            Self::Anthropic => Ok(Arc::new(crate::assistant_anthropic_api::AnthropicApiProvider::new(key, &model, crate::aether::stable_prompt_prefix())?)),
            Self::OpenAi => Ok(Arc::new(crate::assistant_openai_api::OpenAiApiProvider::new(key, &model)?)),
        }
    }

    /// Configures a direct API engine for production: reads the API key live from Windows Credential Manager
    /// first, falling back to the process environment variable if no OS credential is saved.
    pub(crate) fn configure_system(self) -> Result<Arc<dyn Provider>, AssistantError> {
        let model = std::env::var(self.model_env())
            .ok()
            .filter(|m| super::valid_model(m))
            .unwrap_or_else(|| self.default_model().to_owned());
        let key_env = self.key_env();
        let store = self.os_key_store();
        let key: KeySource = Arc::new(move || {
            store.get().ok().flatten().or_else(|| std::env::var(key_env).ok())
        });
        match self {
            Self::Anthropic => Ok(Arc::new(crate::assistant_anthropic_api::AnthropicApiProvider::new(key, &model, crate::aether::stable_prompt_prefix())?)),
            Self::OpenAi => Ok(Arc::new(crate::assistant_openai_api::OpenAiApiProvider::new(key, &model)?)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_api_engines_are_the_registry_api_rows_in_order() {
        let rows: Vec<Engine> = registry::ENGINES.iter().filter_map(|e| e.api).collect();
        assert_eq!(rows, ENGINES);
        assert!(registry::ENGINES.iter().all(|e| e.api.is_none() || e.kind == registry::Kind::Api));
    }

    #[test]
    fn a_missing_key_points_to_key_or_setup_and_not_to_settings() {
        assert_eq!(Engine::Anthropic.key_required(), "Sin API key de Anthropic. Usa /key anthropic o /setup.");
        assert_eq!(Engine::OpenAi.key_required(), "Sin API key de OpenAI. Usa /key openai o /setup.");
    }
}
