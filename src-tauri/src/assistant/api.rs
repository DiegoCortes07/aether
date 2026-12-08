//! Explicit direct-API engine IDs, OS credential storage, and configuration.
use super::{models, registry, AssistantError, Provider};
use crate::assistant_deepseek::KeySource;
use crate::deepseek_balance::{KeyStore, OsKeyStore};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Engine { Anthropic, OpenAi, Local }

pub(crate) const ENGINES: [Engine; 3] = [Engine::Anthropic, Engine::OpenAi, Engine::Local];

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

    /// Whether a key opens it and a failed turn may hop to a cloud engine: false only for the local server.
    pub(crate) fn keyed(self) -> bool { self != Self::Local }

    /// `local` is keyless: it has no key store, no key variable and no `/key` target.
    pub(crate) fn key_account(self) -> Option<&'static str> {
        match self { Self::Anthropic => Some("anthropic-api-key"), Self::OpenAi => Some("openai-api-key"), Self::Local => None }
    }

    pub(crate) fn key_env(self) -> Option<&'static str> {
        match self { Self::Anthropic => Some("ANTHROPIC_API_KEY"), Self::OpenAi => Some("OPENAI_API_KEY"), Self::Local => None }
    }

    pub(crate) fn model_env(self) -> &'static str {
        match self { Self::Anthropic => "AETHER_ANTHROPIC_MODEL", Self::OpenAi => "AETHER_OPENAI_MODEL", Self::Local => crate::assistant_local::MODEL_ENV }
    }

    pub(crate) fn audit_kind(self) -> Option<&'static str> {
        match self { Self::Anthropic => Some("anthropic_key"), Self::OpenAi => Some("openai_key"), Self::Local => None }
    }

    /// The model used when none is chosen. `local` has none: its model is free text (`/model` or `AETHER_LOCAL_MODEL`).
    pub(crate) fn default_model(self) -> &'static str {
        models::default_model(self.id()).unwrap_or(match self {
            Self::Anthropic => "claude-sonnet-5-5",
            Self::OpenAi => "gpt-6.1-sol",
            Self::Local => "",
        })
    }

    pub(crate) fn os_key_store(self) -> Option<OsKeyStore> {
        self.key_account().map(OsKeyStore::new)
    }

    pub(crate) fn model_required(self) -> &'static str {
        match self {
            Self::Anthropic => "Configura AETHER_ANTHROPIC_MODEL.",
            Self::OpenAi => "Configura AETHER_OPENAI_MODEL.",
            Self::Local => crate::assistant_local::NO_MODEL,
        }
    }

    /// What a missing key says; `None` for the keyless `local`, whose reason is its own readiness text.
    pub(crate) fn key_required(self) -> Option<&'static str> {
        match self {
            Self::Anthropic => Some("Sin API key de Anthropic. Usa /key anthropic o /setup."),
            Self::OpenAi => Some("Sin API key de OpenAI. Usa /key openai o /setup."),
            Self::Local => None,
        }
    }

    /// Configures a direct API engine using the given reader (tests or env-only assembly).
    pub(crate) fn configure(self, read: impl Fn(&str) -> Option<String> + Send + Sync + 'static) -> Result<Arc<dyn Provider>, AssistantError> {
        let Some(key_env) = self.key_env() else {
            let var = |name: &str| read(name);
            return Ok(Arc::new(crate::assistant_local::LocalProvider::new(var(crate::assistant_local::URL_ENV).as_deref(), var(self.model_env()).as_deref().map(str::trim))));
        };
        let model = read(self.model_env()).unwrap_or_else(|| self.default_model().to_owned());
        let key: KeySource = Arc::new(move || read(key_env));
        self.keyed_provider(key, &model)
    }

    /// Configures a direct API engine for production: reads the API key live from Windows Credential Manager
    /// first, falling back to the process environment variable if no OS credential is saved.
    pub(crate) fn configure_system(self) -> Result<Arc<dyn Provider>, AssistantError> {
        let (Some(key_env), Some(store)) = (self.key_env(), self.os_key_store()) else {
            return Ok(Arc::new(crate::assistant_local::LocalProvider::from_env()));
        };
        let model = std::env::var(self.model_env())
            .ok()
            .filter(|m| super::valid_model(m))
            .unwrap_or_else(|| self.default_model().to_owned());
        let key: KeySource = Arc::new(move || {
            store.get().ok().flatten().or_else(|| std::env::var(key_env).ok())
        });
        self.keyed_provider(key, &model)
    }

    fn keyed_provider(self, key: KeySource, model: &str) -> Result<Arc<dyn Provider>, AssistantError> {
        match self {
            Self::Anthropic => Ok(Arc::new(crate::assistant_anthropic_api::AnthropicApiProvider::new(key, model, crate::aether::stable_prompt_prefix())?)),
            Self::OpenAi => Ok(Arc::new(crate::assistant_openai_api::OpenAiApiProvider::new(key, model)?)),
            Self::Local => unreachable!("the keyless engine takes no key"),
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
        assert_eq!(Engine::Anthropic.key_required(), Some("Sin API key de Anthropic. Usa /key anthropic o /setup."));
        assert_eq!(Engine::OpenAi.key_required(), Some("Sin API key de OpenAI. Usa /key openai o /setup."));
        assert_eq!(Engine::Local.key_required(), None);
    }
}
