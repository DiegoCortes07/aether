//! The one table of engines: a new engine is a new row here, not an edit in every file that used to list the engines by name.
//!
//! A row holds every fact about an engine that more than one site needs (what it is called, its models and prices, the key
//! it reads, how the usage card and the pickers show it). What an engine DOES (how a turn is built, its fallback topology)
//! stays in `engine.rs` and the providers.

use super::api;
use super::models::Catalogue;
use super::pricing::PriceList;

/// How an engine answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Not an engine of its own: it resolves to one.
    Auto,
    /// A CLI the user has signed in to.
    Cli,
    /// A direct HTTP API read with the user's own key.
    Api,
}

/// What the rest of the code knows about one engine.
#[derive(Debug)]
pub(crate) struct EngineInfo {
    /// The name `/provider` takes and the settings store.
    pub id: &'static str,
    pub kind: Kind,
    /// What the usage card and the quota panel call it.
    pub label: &'static str,
    /// The models `/model` accepts.
    pub models: Catalogue,
    /// The list prices its calls are costed with.
    pub prices: PriceList,
    /// The environment variable its key is read from, when it has a key.
    pub key_env: Option<&'static str>,
    /// What `/key` accepts for it, ASCII case-insensitive.
    pub key_aliases: &'static [&'static str],
    /// The direct-API engine behind it.
    pub api: Option<api::Engine>,
    /// The agent key of `theme::identity` the usage card paints it with.
    pub identity: &'static str,
    /// The agent key of `theme::identity` the quota panel's spend row paints it with.
    pub spend_brand: &'static str,
    /// What the provider picker says before the row's state.
    pub transport: &'static str,
    /// Whether a turn can be answered natively over the MCP bridge (its runner is built in `native_turn.rs`).
    pub native: bool,
    /// Whether the host counts the native turn's tool calls (one per `tools/call`): the runner stops the CLI past a budget of them.
    pub counts_calls: bool,
    /// Whether it serves a large-context model, so its input limit is raised whatever the configured one.
    pub large_context: bool,
}

const CLI_SESSION: &str = "sesión CLI · ";
const API_BILLED: &str = "cobro por clave API · ";
const LOCAL_SERVER: &str = "servidor local · sin clave · ";

const fn row(id: &'static str, kind: Kind, label: &'static str, models: Catalogue) -> EngineInfo {
    EngineInfo { id, kind, label, models, prices: PriceList::None, key_env: None, key_aliases: &[], api: None, identity: id, spend_brand: id, transport: "", native: false, counts_calls: false, large_context: false }
}

/// In the order `/setup` lists them.
const ROWS: [EngineInfo; 8] = [
    row("auto", Kind::Auto, "auto", Catalogue::None),
    EngineInfo { transport: CLI_SESSION, native: true, large_context: true, ..row("claude", Kind::Cli, "Claude", Catalogue::Claude) },
    EngineInfo { transport: CLI_SESSION, native: true, counts_calls: true, large_context: true, ..row("openai", Kind::Cli, "Codex", Catalogue::Codex) },
    EngineInfo { key_env: Some("DEEPSEEK_API_KEY"), key_aliases: &["deepseek"], native: true, large_context: true, ..row("deepseek", Kind::Api, "DeepSeek", Catalogue::Deepseek) },
    EngineInfo { native: true, counts_calls: true, large_context: true, ..row("agy", Kind::Cli, "AGY", Catalogue::Agy) },
    EngineInfo {
        prices: PriceList::Anthropic,
        key_env: Some("ANTHROPIC_API_KEY"),
        key_aliases: &["anthropic", "anthropic-api", "claude"],
        api: Some(api::Engine::Anthropic),
        identity: "claude",
        spend_brand: "claude",
        transport: API_BILLED,
        native: true,
        ..row("anthropic-api", Kind::Api, "Anthropic API", Catalogue::Claude)
    },
    EngineInfo {
        prices: PriceList::OpenAi,
        key_env: Some("OPENAI_API_KEY"),
        key_aliases: &["openai", "openai-api"],
        api: Some(api::Engine::OpenAi),
        identity: "openai",
        spend_brand: "codex",
        transport: API_BILLED,
        native: true,
        ..row("openai-api", Kind::Api, "OpenAI API", Catalogue::OpenAiApi)
    },
    // Keyless and unpriced; small context windows keep the default input budget (`large_context: false`). Never `auto`, never a fallback.
    EngineInfo { api: Some(api::Engine::Local), transport: LOCAL_SERVER, native: true, ..row("local", Kind::Api, "Local", Catalogue::Free) },
];

pub(crate) static ENGINES: [EngineInfo; ROWS.len()] = ROWS;

/// Every engine id, in table order.
pub(crate) const IDS: [&str; ROWS.len()] = {
    let mut ids = [""; ROWS.len()];
    let mut i = 0;
    while i < ROWS.len() {
        ids[i] = ROWS[i].id;
        i += 1;
    }
    ids
};

/// The row of `id` (exact, case-sensitive); `None` for anything that is not an engine.
pub(crate) fn get(id: &str) -> Option<&'static EngineInfo> {
    ENGINES.iter().find(|e| e.id == id)
}

#[cfg(test)]
mod tests;
