//! Explicit direct-API engine IDs, OS credential storage, and configuration.
use super::registry::{Compat, CompatKey, Endpoint};
use super::{models, registry, AssistantError, Provider};
use crate::assistant_deepseek::KeySource;
use crate::deepseek_balance::{KeyStore, OsKeyStore};
use std::sync::Arc;

/// A direct API engine. Anthropic and OpenAI have a provider of their own; every OpenAI-compatible engine (`local`, OpenRouter…)
/// is `Compat` with the id of its registry row, so a new one needs a row and no variant.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Engine { Anthropic, OpenAi, Compat(&'static str) }

/// Every direct API engine, in registry order.
pub(crate) const ENGINES: [Engine; registry::API_COUNT] = registry::API_ENGINES;

impl Engine {
    /// `local`, the keyless loopback compat engine, as the tests name it.
    #[cfg(test)]
    #[allow(non_upper_case_globals)]
    pub(crate) const Local: Engine = Engine::Compat("local");

    pub(crate) fn from_id(id: &str) -> Option<Self> {
        registry::get(id)?.api
    }

    pub(crate) fn from_key_target(target: &str) -> Option<Self> {
        registry::ENGINES.iter().find(|e| e.key_aliases.iter().any(|a| target.eq_ignore_ascii_case(a)))?.api
    }

    pub(crate) fn id(self) -> &'static str {
        if let Self::Compat(id) = self { return id; }
        registry::ENGINES.iter().find(|e| e.api == Some(self)).expect("every API engine has a registry row").id
    }

    /// The registry row of a compat engine.
    pub(crate) fn compat_row(self) -> Option<&'static registry::EngineInfo> {
        match self { Self::Compat(id) => registry::get(id).filter(|row| row.compat.is_some()), _ => None }
    }

    fn compat(self) -> Option<&'static Compat> { self.compat_row()?.compat.as_ref() }

    /// The credential-store account and the missing-key text of a keyed compat engine.
    fn store(self) -> Option<(&'static str, &'static str, &'static str)> {
        match self.compat()?.key { CompatKey::Store { account, missing, audit } => Some((account, missing, audit)), CompatKey::None => None }
    }

    /// Whether a key opens it and a failed turn may hop to a cloud engine: false only for a keyless engine (the local server).
    pub(crate) fn keyed(self) -> bool { self.compat().map_or(true, |c| c.key != CompatKey::None) }

    /// A keyless engine has no key store, no key variable and no `/key` target.
    pub(crate) fn key_account(self) -> Option<&'static str> {
        match self { Self::Anthropic => Some("anthropic-api-key"), Self::OpenAi => Some("openai-api-key"), Self::Compat(_) => self.store().map(|s| s.0) }
    }

    pub(crate) fn key_env(self) -> Option<&'static str> {
        match self { Self::Anthropic => Some("ANTHROPIC_API_KEY"), Self::OpenAi => Some("OPENAI_API_KEY"), Self::Compat(_) => self.store().and(self.compat_row()?.key_env) }
    }

    pub(crate) fn model_env(self) -> &'static str {
        match self { Self::Anthropic => "AETHER_ANTHROPIC_MODEL", Self::OpenAi => "AETHER_OPENAI_MODEL", Self::Compat(_) => self.compat().expect("a compat row").model_env }
    }

    pub(crate) fn audit_kind(self) -> Option<&'static str> {
        match self { Self::Anthropic => Some("anthropic_key"), Self::OpenAi => Some("openai_key"), Self::Compat(_) => self.store().map(|s| s.2) }
    }

    /// The model used when none is chosen. A compat engine has none: its model is free text (`/model` or its variable).
    pub(crate) fn default_model(self) -> &'static str {
        models::default_model(self.id()).unwrap_or(match self {
            Self::Anthropic => "claude-sonnet-5-5",
            Self::OpenAi => "gpt-6.1-sol",
            Self::Compat(_) => "",
        })
    }

    pub(crate) fn os_key_store(self) -> Option<OsKeyStore> {
        self.key_account().map(OsKeyStore::new)
    }

    pub(crate) fn model_required(self) -> &'static str {
        match self {
            Self::Anthropic => "Configura AETHER_ANTHROPIC_MODEL.",
            Self::OpenAi => "Configura AETHER_OPENAI_MODEL.",
            Self::Compat(_) => self.compat().expect("a compat row").no_model,
        }
    }

    /// What a refused loopback address says (a keyless compat engine); `None` for the others.
    pub(crate) fn refusal(self) -> Option<&'static str> {
        match self.compat()?.endpoint { Endpoint::Loopback { refused, .. } => Some(refused), Endpoint::Fixed(_) => None }
    }

    /// What a missing key says; `None` for a keyless compat engine, whose reason is its own readiness text.
    pub(crate) fn key_required(self) -> Option<&'static str> {
        match self {
            Self::Anthropic => Some("Sin API key de Anthropic. Usa /key anthropic o /setup."),
            Self::OpenAi => Some("Sin API key de OpenAI. Usa /key openai o /setup."),
            Self::Compat(_) => self.store().map(|s| s.1),
        }
    }

    /// Configures a direct API engine using the given reader (tests or env-only assembly).
    pub(crate) fn configure(self, read: impl Fn(&str) -> Option<String> + Send + Sync + 'static) -> Result<Arc<dyn Provider>, AssistantError> {
        if let (Some(row), Some(compat)) = (self.compat_row(), self.compat()) {
            let base = match compat.endpoint { Endpoint::Loopback { url_env, .. } => read(url_env), Endpoint::Fixed(_) => None };
            let model = read(compat.model_env);
            let key = self.key_env().map(|env| Arc::new(move || read(env)) as KeySource);
            return Ok(Arc::new(crate::assistant_compat::CompatProvider::new(row, key, base.as_deref(), model.as_deref().map(str::trim))));
        }
        let key_env = self.key_env().expect("Anthropic and OpenAI have a key");
        let model = read(self.model_env()).unwrap_or_else(|| self.default_model().to_owned());
        let key: KeySource = Arc::new(move || read(key_env));
        self.keyed_provider(key, &model)
    }

    /// Configures a direct API engine for production: reads the API key live from Windows Credential Manager
    /// first, falling back to the process environment variable if no OS credential is saved.
    pub(crate) fn configure_system(self) -> Result<Arc<dyn Provider>, AssistantError> {
        let var = |name: &str| std::env::var(name).ok();
        let key: Option<KeySource> = match (self.key_env(), self.os_key_store()) {
            (Some(key_env), Some(store)) => Some(Arc::new(move || store.get().ok().flatten().or_else(|| std::env::var(key_env).ok()))),
            _ => None,
        };
        if let (Some(row), Some(compat)) = (self.compat_row(), self.compat()) {
            let base = match compat.endpoint { Endpoint::Loopback { url_env, .. } => var(url_env), Endpoint::Fixed(_) => None };
            let model = var(compat.model_env);
            return Ok(Arc::new(crate::assistant_compat::CompatProvider::new(row, key, base.as_deref(), model.as_deref().map(str::trim))));
        }
        let model = var(self.model_env())
            .filter(|m| super::valid_model(m))
            .unwrap_or_else(|| self.default_model().to_owned());
        self.keyed_provider(key.expect("Anthropic and OpenAI have a key"), &model)
    }

    fn keyed_provider(self, key: KeySource, model: &str) -> Result<Arc<dyn Provider>, AssistantError> {
        match self {
            Self::Anthropic => Ok(Arc::new(crate::assistant_anthropic_api::AnthropicApiProvider::new(key, model, crate::aether::stable_prompt_prefix())?)),
            Self::OpenAi => Ok(Arc::new(crate::assistant_openai_api::OpenAiApiProvider::new(key, model)?)),
            Self::Compat(_) => unreachable!("a compat engine is built from its row"),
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
