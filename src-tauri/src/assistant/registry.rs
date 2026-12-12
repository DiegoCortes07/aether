//! The one table of engines: a new engine is a new row here, not an edit in every file that used to list the engines by name.
//!
//! A row holds every fact about an engine that more than one site needs (what it is called, its models and prices, the key
//! it reads, how the usage card and the pickers show it). What an engine DOES (how a turn is built, its fallback topology)
//! stays in `engine.rs` and the providers.

use super::api;
use super::discovery::Source;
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
    /// The discovery transport of this connection, independent of its seed catalogue. None means not enumerable.
    pub model_source: Option<Source>,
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
    /// Whether its native turn sends the images attached to a message as image blocks (aether-documents-and-images S4); without it
    /// the model reads that it cannot see them (`images::unseen_note`). A compat row sends them: whether its model sees them is the model's.
    pub vision: bool,
    /// Set for an OpenAI-compatible Chat Completions API (`assistant_compat`): everything its provider needs beyond the fields above.
    pub compat: Option<Compat>,
}

/// Where a compat engine sends its requests.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Endpoint {
    /// The full `https://…/chat/completions` URL, a constant of the row: the only host its key is ever sent to.
    Fixed(&'static str),
    /// A server on the user's own machine, chosen by `url_env` (`default` when unset) and refused unless it is loopback (`refused` says so).
    Loopback { url_env: &'static str, default: &'static str, refused: &'static str },
}

/// How a compat engine is authorised.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CompatKey {
    /// Keyless: no `Authorization` header is ever sent, there is no key store and no `/key` target.
    None,
    /// A key in the credential store `account` (then the row's `key_env`); `missing` is what its absence says and `audit` the `action_kind` of `/key`.
    Store { account: &'static str, missing: &'static str, audit: &'static str },
}

/// What a compat engine needs besides its row: the endpoint, the key, the model variable and its fixed wording.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Compat {
    pub endpoint: Endpoint,
    pub key: CompatKey,
    /// The environment variable that names its model (free text, also set with `/model`).
    pub model_env: &'static str,
    /// What a missing model says.
    pub no_model: &'static str,
    /// The fixed Spanish sentence of each failure code; never carries the server's words.
    pub fail: crate::assistant_openai_api::Fail,
    /// How the row differs from the plain request; `Quirks::DEFAULT` is what every row did before quirks existed.
    pub quirks: Quirks,
}

/// Which token-cap field a compat row sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MaxTokensField {
    /// No cap: the server decides.
    None,
    /// `max_tokens` with this value.
    MaxTokens(u32),
    /// `max_completion_tokens` with this value.
    MaxCompletionTokens(u32),
}

/// The few ways OpenAI-compatible APIs differ in a request (the idea, and the names, come from pi-ai's `compat`). The default is
/// the plain request; set only what a provider's documentation requires. The stream parser already ignores any
/// `reasoning`/`reasoning_content` delta, so no thinking quirk exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Quirks {
    pub max_tokens_field: MaxTokensField,
    /// Whether the API accepts `stream_options.include_usage`; when false the field is omitted and the reply carries no usage.
    pub usage_in_streaming: bool,
    /// Whether the system prompt goes in role `developer` instead of `system` (native turns only: a plain turn has no system message).
    pub developer_role: bool,
}

impl Quirks {
    pub(crate) const DEFAULT: Quirks = Quirks { max_tokens_field: MaxTokensField::None, usage_in_streaming: true, developer_role: false };
}

const CLI_SESSION: &str = "sesión CLI · ";
const API_BILLED: &str = "cobro por clave API · ";
const LOCAL_SERVER: &str = "servidor local · sin clave · ";

const fn row(id: &'static str, kind: Kind, label: &'static str, models: Catalogue, model_source: Option<Source>) -> EngineInfo {
    EngineInfo { id, kind, label, models, model_source, prices: PriceList::None, key_env: None, key_aliases: &[], api: None, identity: id, spend_brand: id, transport: "", native: false, counts_calls: false, large_context: false, vision: false, compat: None }
}

/// The row of a compat engine: `compat` and what follows from it (its key variable, label and billing text).
pub(crate) const fn compat_row(id: &'static str, label: &'static str, key_env: &'static str, compat: Compat) -> EngineInfo {
    EngineInfo { key_env: Some(key_env), api: Some(api::Engine::Compat(id)), transport: API_BILLED, native: true, vision: true, compat: Some(compat), ..row(id, Kind::Api, label, Catalogue::Free, Some(Source::Api(id))) }
}

/// A keyed OpenAI-compatible API on a fixed https endpoint: one row is one call of this macro (id, label, full chat-completions
/// URL, credential-store account, key variable, model variable), plus an optional `; quirks = Quirks { … }`. `/key <id>` stores the key; the texts name the label.
macro_rules! compat_engine {
    ($id:literal, $label:literal, $endpoint:literal, $account:literal, $env:literal, $model_env:literal) => {
        $crate::assistant::registry::compat_engine!($id, $label, $endpoint, $account, $env, $model_env; quirks = $crate::assistant::registry::Quirks::DEFAULT)
    };
    ($id:literal, $label:literal, $endpoint:literal, $account:literal, $env:literal, $model_env:literal; quirks = $quirks:expr) => {
        $crate::assistant::registry::EngineInfo {
            key_aliases: &[$id],
            ..$crate::assistant::registry::compat_row($id, $label, $env, $crate::assistant::registry::Compat {
                endpoint: $crate::assistant::registry::Endpoint::Fixed($endpoint),
                key: $crate::assistant::registry::CompatKey::Store {
                    account: $account,
                    missing: concat!("Sin API key de ", $label, ". Usa /key ", $id, " o /setup."),
                    audit: concat!($id, "_key"),
                },
                model_env: $model_env,
                no_model: concat!("Configura el modelo de ", $label, " con /model <nombre> o ", $model_env, "."),
                fail: |code| $crate::assistant_compat::fail($label, $id, code),
                quirks: $quirks,
            })
        }
    };
}
#[cfg_attr(not(test), allow(unused_imports))]
pub(crate) use compat_engine;

/// In the order `/setup` lists them.
const ROWS: [EngineInfo; 14] = [
    row("auto", Kind::Auto, "auto", Catalogue::None, None),
    EngineInfo { transport: CLI_SESSION, native: true, large_context: true, vision: true, ..row("claude", Kind::Cli, "Claude", Catalogue::Claude, Some(Source::Claude)) },
    EngineInfo { transport: CLI_SESSION, native: true, counts_calls: true, large_context: true, vision: true, ..row("openai", Kind::Cli, "Codex", Catalogue::Codex, Some(Source::Codex)) },
    EngineInfo { key_env: Some("DEEPSEEK_API_KEY"), key_aliases: &["deepseek"], native: true, large_context: true, ..row("deepseek", Kind::Api, "DeepSeek", Catalogue::Deepseek, Some(Source::Api("deepseek"))) },
    EngineInfo { native: true, counts_calls: true, large_context: true, vision: true, ..row("agy", Kind::Cli, "AGY", Catalogue::Agy, Some(Source::Agy)) },
    // The OpenCode CLI engine (cerebro): a CLI row, not native (its turns go through the envelope loop), free-text model
    // (`provider/model`), never `auto` and never a fallback except the legacy target like claude/openai.
    EngineInfo { transport: CLI_SESSION, large_context: true, ..row("opencode", Kind::Cli, "OpenCode", Catalogue::Free, Some(Source::OpenCode)) },
    EngineInfo {
        prices: PriceList::Anthropic,
        key_env: Some("ANTHROPIC_API_KEY"),
        key_aliases: &["anthropic", "anthropic-api", "claude"],
        api: Some(api::Engine::Anthropic),
        identity: "claude",
        spend_brand: "claude",
        transport: API_BILLED,
        native: true,
        vision: true,
        ..row("anthropic-api", Kind::Api, "Anthropic API", Catalogue::Claude, Some(Source::Api("anthropic-api")))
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
        vision: true,
        ..row("openai-api", Kind::Api, "OpenAI API", Catalogue::OpenAiApi, Some(Source::Api("openai-api")))
    },
    // Keyless and unpriced; small context windows keep the default input budget (`large_context: false`). Never `auto`, never a fallback.
    EngineInfo {
        api: Some(api::Engine::Compat("local")),
        transport: LOCAL_SERVER,
        native: true,
        vision: true,
        compat: Some(Compat {
            endpoint: Endpoint::Loopback { url_env: crate::assistant_local::URL_ENV, default: crate::assistant_local::DEFAULT_BASE, refused: crate::assistant_local::BAD_URL },
            key: CompatKey::None,
            model_env: crate::assistant_local::MODEL_ENV,
            no_model: crate::assistant_local::NO_MODEL,
            fail: crate::assistant_local::fail,
            quirks: Quirks::DEFAULT,
        }),
        ..row("local", Kind::Api, "Local", Catalogue::Free, Some(Source::Api("local")))
    },
    // OpenAI-compatible, keyed, unpriced, free-text model; explicit only, never `auto`. Adding the next one is one more line like this.
    compat_engine!("openrouter", "OpenRouter", "https://openrouter.ai/api/v1/chat/completions", "openrouter-api-key", "OPENROUTER_API_KEY", "AETHER_OPENROUTER_MODEL"),
    // Groq: https://console.groq.com/docs/openai. Default quirks; NO VERIFICADO: whether it accepts stream_options (the cap is max_completion_tokens, not sent).
    compat_engine!("groq", "Groq", "https://api.groq.com/openai/v1/chat/completions", "groq-api-key", "GROQ_API_KEY", "AETHER_GROQ_MODEL"),
    // Kimi, the Moonshot platform (not Kimi Code, a separate product on api.kimi.com/coding/v1): https://platform.kimi.ai/docs/api/chat. Key variable MOONSHOT_API_KEY.
    EngineInfo { key_aliases: &["kimi", "moonshot"], ..compat_engine!("kimi", "Kimi", "https://api.moonshot.ai/v1/chat/completions", "kimi-api-key", "MOONSHOT_API_KEY", "AETHER_KIMI_MODEL") },
    // Z.ai general API (not the coding plan endpoint /api/coding/paas/v4): https://docs.z.ai/api-reference/llm/chat-completion. NO VERIFICADO: stream_options, and the key variable name (ZAI_API_KEY comes from pi-ai).
    compat_engine!("zai", "Z.ai", "https://api.z.ai/api/paas/v4/chat/completions", "zai-api-key", "ZAI_API_KEY", "AETHER_ZAI_MODEL"),
    // Gemini OpenAI-compatible endpoint: https://ai.google.dev/gemini-api/docs/openai. NO VERIFICADO: the token-cap field and the developer role (neither is sent).
    // Its own identity: the theme paints "gemini" as AGY (Antigravity), which this API row is not.
    EngineInfo { identity: "gemini-api", spend_brand: "gemini-api", ..compat_engine!("gemini", "Gemini", "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions", "gemini-api-key", "GEMINI_API_KEY", "AETHER_GEMINI_MODEL") },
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

/// How many rows are a direct API engine (`api` set).
pub(crate) const API_COUNT: usize = {
    let (mut n, mut i) = (0, 0);
    while i < ROWS.len() {
        if ROWS[i].api.is_some() { n += 1; }
        i += 1;
    }
    n
};

/// The direct API engines, in table order.
pub(crate) const API_ENGINES: [api::Engine; API_COUNT] = {
    let mut engines = [api::Engine::Anthropic; API_COUNT];
    let (mut n, mut i) = (0, 0);
    while i < ROWS.len() {
        if let Some(engine) = ROWS[i].api { engines[n] = engine; n += 1; }
        i += 1;
    }
    engines
};

/// The row of `id` (exact, case-sensitive); `None` for anything that is not an engine.
pub(crate) fn get(id: &str) -> Option<&'static EngineInfo> {
    let row = ENGINES.iter().find(|e| e.id == id);
    #[cfg(test)]
    let row = row.or_else(|| EXTRA.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().find(|e| e.id == id));
    row
}

/// Rows only a test knows (a synthetic keyed compat engine): found by `get`, never part of `ENGINES`.
#[cfg(test)]
static EXTRA: std::sync::Mutex<Vec<&'static EngineInfo>> = std::sync::Mutex::new(Vec::new());

#[cfg(test)]
pub(crate) fn register_for_test(row: &'static EngineInfo) {
    let mut extra = EXTRA.lock().unwrap_or_else(|e| e.into_inner());
    if !extra.iter().any(|e| e.id == row.id) { extra.push(row); }
}

#[cfg(test)]
mod tests;
