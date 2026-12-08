//! The models each engine accepts for `/model` (T3, T9; S10, S17): one table, read by the validation of what is typed, by the
//! stored choice (`persistence::Memory::engine_models`), by the `/` hint row, by the model step of the `/model` picker and by the
//! AETHER header.
//!
//! Each model also records its reasoning efforts (lowest first) and the default one (T1; S3, S4). AGY has no such field: its effort is
//! part of the model id, so its levels are derived from the `-low|-medium|-high|-xhigh` suffixes of its ids.
//!
//! The table is STATIC: opening the picker never spawns a CLI (S9). It was refreshed on 2026-11-14 (AGY re-verified, the rest updated) from
//! the real catalogues (`agy models`, `codex debug models` with visibility "list", `claude --help`, the Anthropic models-overview and
//! effort pages, DeepSeek's pricing and thinking_mode pages); to refresh it again run those
//! commands and edit the arrays below (docs/aether-providers.md says how). `verified` says the name came from such a catalogue;
//! `source` says which, with the date. A wrong name still fails that provider's turn with the provider's own fixed error, never silently.
//! `auto` has no models: it resolves to an engine first.
//!
//! Claude's old aliases (`sonnet`, `opus`, `fable`, T3) are not listed (the picker offers the full names), but they stay ACCEPTED: a
//! stored row that holds one keeps loading and `/model sonnet` still works (`ALIASES`).

use super::registry;

/// One selectable model.
#[derive(Debug, PartialEq, Eq)]
pub struct Model {
    /// The id passed to the provider (`--model`, `-m`, the API field).
    pub name: &'static str,
    /// What the picker shows next to the id.
    pub display: &'static str,
    /// Confirmed by a real catalogue (see `source`), as opposed to named only in the task that asked for it.
    pub verified: bool,
    /// Where the name comes from, with the date it was read.
    pub source: &'static str,
    /// The reasoning efforts the model accepts, lowest first. Empty for AGY, whose efforts are derived from its ids (see
    /// `efforts_for`), and for a model without any.
    pub efforts: &'static [&'static str],
    /// The effort the provider uses when none is chosen; `None` when no effort is passed by default.
    pub default_effort: Option<&'static str>,
}

const fn model(name: &'static str, display: &'static str, source: &'static str) -> Model { Model { name, display, verified: true, source, efforts: &[], default_effort: None } }

/// `m` with its efforts and the default one.
const fn efforts(m: Model, efforts: &'static [&'static str], default: Option<&'static str>) -> Model { Model { efforts, default_effort: default, ..m } }

const LOW_TO_MAX: &[&str] = &["low", "medium", "high", "xhigh", "max"];
const LOW_TO_ULTRA: &[&str] = &["low", "medium", "high", "xhigh", "max", "ultra"];
const NO_XHIGH: &[&str] = &["low", "medium", "high", "max"];
const LOW_TO_HIGH: &[&str] = &["low", "medium", "high"];
/// `none` is no thinking at all, what AETHER has always sent to DeepSeek.
const DEEPSEEK_EFFORTS: &[&str] = &["none", "low", "high", "max"];

const AGY_SRC: &str = "`agy models`, read 2026-12-06 from the CLI 1.5.25 `session/new` model list (Gemini 4 Hydrogen, Neon and Carbon, one orchestrator and the Claude 5.5 rows)";
const CODEX_SRC: &str = "`codex debug models` (Codex 0.169.0, visibility \"list\", supported_reasoning_levels), read 2026-11-17";
const CLAUDE_SRC: &str = "`claude --help` (2.1.325): --model takes a full name, --effort low|medium|high|xhigh|max; Anthropic models-overview and effort pages, read 2026-11-14";
const DEEPSEEK_SRC: &str = "https://api-docs.deepseek.com/quick_start/pricing and the thinking_mode page, read 2026-11-14; also assistant_deepseek::MODEL, the model every DeepSeek request has used so far";

const DEEPSEEK: [Model; 2] = [
    efforts(model("deepseek-flash", "DeepSeek V4.1 Flash", DEEPSEEK_SRC), DEEPSEEK_EFFORTS, Some("none")),
    efforts(model("deepseek-v4-pro", "DeepSeek V4 Pro", DEEPSEEK_SRC), DEEPSEEK_EFFORTS, Some("none")),
];
const AGY: [Model; 18] = [
    model("gemini-4-hydrogen-medium", "Gemini 4 Hydrogen (Medium)", AGY_SRC),
    model("gemini-4-hydrogen-low", "Gemini 4 Hydrogen (Low)", AGY_SRC),
    model("gemini-4-hydrogen-high", "Gemini 4 Hydrogen (High)", AGY_SRC),
    model("gemini-4-hydrogen-xhigh", "Gemini 4 Hydrogen (XHigh)", AGY_SRC),
    model("gemini-4-neon-low", "Gemini 4 Neon (Low)", AGY_SRC),
    model("gemini-4-neon-medium", "Gemini 4 Neon (Medium)", AGY_SRC),
    model("gemini-4-neon-high", "Gemini 4 Neon (High)", AGY_SRC),
    model("gemini-4-neon-xhigh", "Gemini 4 Neon (XHigh)", AGY_SRC),
    model("gemini-4-carbon-low", "Gemini 4 Carbon (Low)", AGY_SRC),
    model("gemini-4-carbon-medium", "Gemini 4 Carbon (Medium)", AGY_SRC),
    model("gemini-4-carbon-high", "Gemini 4 Carbon (High)", AGY_SRC),
    model("gemini-pro-orchestrator-neon", "Orchestrator (Neon)", AGY_SRC),
    model("claude-opus-5-5-low", "Claude Opus 5.5 (Low)", AGY_SRC),
    model("claude-opus-5-5-medium", "Claude Opus 5.5 (Medium)", AGY_SRC),
    model("claude-opus-5-5-high", "Claude Opus 5.5 (High)", AGY_SRC),
    model("claude-sonnet-5-5-low", "Claude Sonnet 5.5 (Low)", AGY_SRC),
    model("claude-sonnet-5-5-medium", "Claude Sonnet 5.5 (Medium)", AGY_SRC),
    model("claude-sonnet-5-5-high", "Claude Sonnet 5.5 (High)", AGY_SRC),
];
/// Claude's table leaves out the Mythos models on purpose: they are limited-availability, not something every account can select.
const CLAUDE: [Model; 13] = [
    efforts(model("claude-sonnet-5-5", "Claude Sonnet 5.5", CLAUDE_SRC), LOW_TO_MAX, Some("high")),
    efforts(model("claude-opus-5-5", "Claude Opus 5.5", CLAUDE_SRC), LOW_TO_MAX, Some("medium")),
    efforts(model("claude-fable-5-2", "Claude Fable 5.2", CLAUDE_SRC), LOW_TO_MAX, Some("high")),
    efforts(model("claude-haiku-5-5", "Claude Haiku 5.5", CLAUDE_SRC), LOW_TO_MAX, Some("medium")),
    efforts(model("claude-fable-5-1", "Claude Fable 5.1", CLAUDE_SRC), LOW_TO_MAX, Some("high")),
    efforts(model("claude-fable-5", "Claude Fable 5", CLAUDE_SRC), LOW_TO_MAX, Some("high")),
    efforts(model("claude-opus-5", "Claude Opus 5", CLAUDE_SRC), LOW_TO_MAX, Some("high")),
    efforts(model("claude-sonnet-5", "Claude Sonnet 5", CLAUDE_SRC), LOW_TO_MAX, Some("high")),
    efforts(model("claude-opus-4-8", "Claude Opus 4.8", CLAUDE_SRC), LOW_TO_MAX, Some("high")),
    efforts(model("claude-opus-4-7", "Claude Opus 4.7", CLAUDE_SRC), LOW_TO_MAX, Some("high")),
    efforts(model("claude-opus-4-6", "Claude Opus 4.6", CLAUDE_SRC), NO_XHIGH, Some("high")),
    efforts(model("claude-sonnet-4-6", "Claude Sonnet 4.6", CLAUDE_SRC), NO_XHIGH, Some("high")),
    efforts(model("claude-opus-4-5-20251101", "Claude Opus 4.5", CLAUDE_SRC), LOW_TO_HIGH, Some("high")),
];
const OPENAI: [Model; 11] = [
    efforts(model("default", "Predeterminado de Codex", "no `-m`: the model Codex itself picks (`codex exec --help` has `-m, --model <MODEL>` as optional), read 2026-11-14; efforts: the levels every listed model has"), LOW_TO_MAX, None),
    efforts(model("gpt-6.2-sol", "GPT-6.2-Sol", CODEX_SRC), LOW_TO_ULTRA, Some("low")),
    efforts(model("gpt-6.2-astra", "GPT-6.2-Astra", CODEX_SRC), LOW_TO_ULTRA, Some("low")),
    efforts(model("gpt-6.1-sol", "GPT-6.1-Sol", CODEX_SRC), LOW_TO_ULTRA, Some("low")),
    efforts(model("gpt-6-astra", "GPT-6-Astra", CODEX_SRC), LOW_TO_ULTRA, Some("medium")),
    efforts(model("gpt-6.1-terra", "GPT-6.1 Terra", CODEX_SRC), LOW_TO_ULTRA, Some("low")),
    efforts(model("gpt-6-sol", "GPT-6-Sol", CODEX_SRC), LOW_TO_ULTRA, Some("medium")),
    efforts(model("gpt-6-luna", "GPT-6-Luna", CODEX_SRC), LOW_TO_MAX, Some("medium")),
    efforts(model("gpt-5.6-sol", "GPT-5.6-Sol", CODEX_SRC), LOW_TO_ULTRA, Some("low")),
    efforts(model("gpt-5.6-terra", "GPT-5.6-Terra", CODEX_SRC), LOW_TO_ULTRA, Some("medium")),
    efforts(model("gpt-5.6-luna", "GPT-5.6-Luna", CODEX_SRC), LOW_TO_MAX, Some("medium")),
];

const OPENAI_API: [Model; 10] = [
    efforts(model("gpt-6.1-sol", "GPT-6.1-Sol", CODEX_SRC), LOW_TO_ULTRA, Some("low")),
    efforts(model("gpt-6.2-sol", "GPT-6.2-Sol", CODEX_SRC), LOW_TO_ULTRA, Some("low")),
    efforts(model("gpt-6.2-astra", "GPT-6.2-Astra", CODEX_SRC), LOW_TO_ULTRA, Some("low")),
    efforts(model("gpt-6-astra", "GPT-6-Astra", CODEX_SRC), LOW_TO_ULTRA, Some("medium")),
    efforts(model("gpt-6.1-terra", "GPT-6.1 Terra", CODEX_SRC), LOW_TO_ULTRA, Some("low")),
    efforts(model("gpt-6-sol", "GPT-6-Sol", CODEX_SRC), LOW_TO_ULTRA, Some("medium")),
    efforts(model("gpt-6-luna", "GPT-6-Luna", CODEX_SRC), LOW_TO_MAX, Some("medium")),
    efforts(model("gpt-5.6-sol", "GPT-5.6-Sol", CODEX_SRC), LOW_TO_ULTRA, Some("low")),
    efforts(model("gpt-5.6-terra", "GPT-5.6-Terra", CODEX_SRC), LOW_TO_ULTRA, Some("medium")),
    efforts(model("gpt-5.6-luna", "GPT-5.6-Luna", CODEX_SRC), LOW_TO_MAX, Some("medium")),
];

/// Which table of models an engine reads (`registry::EngineInfo::models`): the tables stay private to this file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Catalogue { None, Claude, Codex, OpenAiApi, Deepseek, Agy, Free }

/// Names accepted besides the listed ones (typed, or read from a stored row) but never offered: Claude Code's `--model` aliases
/// that T3 stored before the full names were listed. Every engine with that catalogue accepts them.
const ALIASES: [(Catalogue, &str, &str); 3] = [
    (Catalogue::Claude, "sonnet", "claude-sonnet-5-5"),
    (Catalogue::Claude, "opus", "claude-opus-5-5"),
    (Catalogue::Claude, "fable", "claude-fable-5-2"),
];

fn catalogue(engine: &str) -> Catalogue {
    registry::get(engine).map_or(Catalogue::None, |e| e.models)
}

/// Whether `engine` takes any model name (`valid_model`) instead of a listed one: the local server's models are whatever the user pulled.
pub fn is_free(engine: &str) -> bool {
    catalogue(engine) == Catalogue::Free
}

/// Whether `engine` has a model to choose: a listed one or, for the free-text engine, any valid name. False for `auto` and anything unknown.
pub fn has_models(engine: &str) -> bool {
    is_free(engine) || !models_for(engine).is_empty()
}

/// The models of `engine` as the picker lists them, the default first. Empty for `auto` and for anything unknown.
pub fn models_for(engine: &str) -> &'static [Model] {
    match catalogue(engine) {
        Catalogue::Deepseek => &DEEPSEEK,
        Catalogue::Agy => &AGY,
        Catalogue::Claude => &CLAUDE,
        Catalogue::Codex => &OPENAI,
        Catalogue::OpenAiApi => &OPENAI_API,
        Catalogue::Free | Catalogue::None => &[],
    }
}

/// Just the listed names, default first.
pub fn names(engine: &str) -> Vec<&'static str> {
    models_for(engine).iter().map(|m| m.name).collect()
}

/// The model the engine uses when none was chosen.
pub fn default_model(engine: &str) -> Option<&'static str> {
    models_for(engine).first().map(|m| m.name)
}

/// The display name of a LISTED model (an alias has none).
pub fn display_name(engine: &str, name: &str) -> Option<&'static str> {
    models_for(engine).iter().find(|m| m.name == name).map(|m| m.display)
}

/// The family a LISTED model belongs to, what the launch choice groups a catalogue by: Claude's line (`claude-opus-5-5` is
/// `opus`), Codex's (`gpt-6.2-astra` is `astra`) and, for AGY, the model without its level («Gemini 4 Neon»: its display
/// name, whose parenthesis is the level). It is read from the table's own names, never from a list written apart, so a
/// model joins its family by being added to the table. `None` for a model that names no family (Codex's `default`), for
/// one that is not listed and for an engine whose catalogue has none (DeepSeek, `auto`).
pub fn family(engine: &str, name: &str) -> Option<&'static str> {
    let m = models_for(engine).iter().find(|m| m.name == name)?;
    let word = |w: &'static str| (!w.is_empty() && w.chars().all(|c| c.is_ascii_alphabetic())).then_some(w);
    match catalogue(engine) {
        Catalogue::Claude => m.name.strip_prefix("claude-")?.split('-').next().and_then(word),
        Catalogue::Codex | Catalogue::OpenAiApi => m.name.strip_prefix("gpt-")?.rsplit('-').next().and_then(word),
        Catalogue::Agy => m.display.split(" (").next().map(str::trim).filter(|family| !family.is_empty()),
        Catalogue::Deepseek | Catalogue::Free | Catalogue::None => None,
    }
}

/// Every spelling `engine` accepts: the listed names, then its aliases.
fn accepted<'a>(engine: &'a str) -> impl Iterator<Item = &'static str> + 'a {
    let catalogue = catalogue(engine);
    models_for(engine).iter().map(|m| m.name).chain(ALIASES.iter().filter(move |(c, ..)| *c == catalogue).map(|(_, a, _)| *a))
}

/// What to show for a stored `model`: an alias becomes its full listed name (the stored row is never rewritten), anything else is
/// returned as it is.
pub fn canonical<'a>(engine: &str, model: &'a str) -> &'a str {
    let catalogue = catalogue(engine);
    ALIASES.iter().find(|(c, a, _)| *c == catalogue && *a == model).map_or(model, |(_, _, full)| full)
}

/// The table's own spelling of `typed` for `engine` (ASCII case-insensitive, no trimming), if it is one of its models or aliases.
pub fn find(engine: &str, typed: &str) -> Option<&'static str> {
    if is_free(engine) { return None; }
    accepted(engine).find(|name| name.eq_ignore_ascii_case(typed))
}

/// Whether `model` is spelled exactly as one of `engine`'s models or aliases (what a stored value must be).
pub fn is_valid(engine: &str, model: &str) -> bool {
    if is_free(engine) { return super::valid_model(model); }
    accepted(engine).any(|name| name == model)
}

/// The valid names of `engine` for a note: `a, b` (the listed ones; aliases still work but are not advertised).
pub fn listing(engine: &str) -> String {
    names(engine).join(", ")
}

/// The listed model `model` of `engine`, an alias resolved first.
fn lookup(engine: &str, model: &str) -> Option<&'static Model> {
    let model = canonical(engine, model);
    models_for(engine).iter().find(|m| m.name == model)
}

/// An AGY id split into its family and level, when it ends in `-low|-medium|-high|-xhigh`.
fn agy_split(id: &str) -> Option<(&str, &'static str)> {
    ["low", "medium", "high", "xhigh"].into_iter().find_map(|level| id.strip_suffix(level)?.strip_suffix('-').map(|family| (family, level)))
}

/// Whether the effort of `engine` is part of the model id (AGY) rather than a separate setting.
pub fn effort_is_in_model(engine: &str) -> bool {
    engine == "agy"
}

/// The efforts `model` accepts, lowest first. Empty for `auto`, unknown engines and models, and models without any.
pub fn efforts_for(engine: &str, model: &str) -> Vec<&'static str> {
    let Some(m) = lookup(engine, model) else { return Vec::new() };
    if !effort_is_in_model(engine) {
        return m.efforts.to_vec();
    }
    let Some((family, _)) = agy_split(m.name) else { return Vec::new() };
    ["low", "medium", "high", "xhigh"].into_iter().filter(|level| AGY.iter().any(|o| agy_split(o.name) == Some((family, *level)))).collect()
}

/// The effort `model` uses when none is chosen (for AGY, the one its id carries).
pub fn default_effort(engine: &str, model: &str) -> Option<&'static str> {
    let m = lookup(engine, model)?;
    if effort_is_in_model(engine) { agy_split(m.name).map(|(_, level)| level) } else { m.default_effort }
}

/// The table's own spelling of `typed` among the efforts of `model` (ASCII case-insensitive, no trimming).
pub fn find_effort(engine: &str, model: &str, typed: &str) -> Option<&'static str> {
    efforts_for(engine, model).into_iter().find(|e| e.eq_ignore_ascii_case(typed))
}

/// The model id to use for `model` at `effort`: for AGY the id of the same family ending in that effort, for every other engine the
/// same model name (as spelled in the table or as the alias given) when it accepts the effort. `None` when it does not.
pub fn with_effort(engine: &str, model: &str, effort: &str) -> Option<&'static str> {
    let m = lookup(engine, model)?;
    if !efforts_for(engine, model).contains(&effort) {
        return None;
    }
    if effort_is_in_model(engine) {
        let (family, _) = agy_split(m.name)?;
        return AGY.iter().map(|o| o.name).find(|id| agy_split(id) == Some((family, effort)));
    }
    accepted(engine).find(|name| *name == model)
}

#[cfg(test)]
mod tests;
