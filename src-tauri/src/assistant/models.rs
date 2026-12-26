//! The models each engine accepts for `/model` (T3, T9; S10, S17): one table, read by the validation of what is typed, by the
//! stored choice (`persistence::Memory::engine_models`), by the `/` hint row, by the model step of the `/model` picker and by the
//! AETHER header.
//!
//! Each model also records its reasoning efforts (lowest first) and the default one (T1; S3, S4). AGY has no such field: its effort is
//! part of the model id, so its levels are derived from the level its display declares and the sibling ids of its family.
//!
//! The arrays below are the SEED and the fallback, not the whole truth: `models_for` projects what the provider's own
//! catalogue lists now (`discovery`, read without a window, cached with a TTL and never at rest), so a model the provider adds
//! appears without editing code. That holds for Claude, Codex and AGY, and for the direct API engines (`deepseek`, `openai-api`
//! and the compat rows, plus the keyless `local`), whose lists come from each provider's `GET /models` (https, or loopback for
//! `local`). The seed was last checked by hand on 2026-12-06 (docs/aether-providers.md). `verified` says
//! the name came from a real catalogue; `source` says which (the seed's note with its date, or what discovered it). A wrong name
//! still fails that provider's turn with the provider's own fixed error, never silently. `auto` has no models: it resolves to an
//! engine first.
//!
//! A successful list offers only source rows, in the source's own order: every provider lists its newest and best model first, and
//! AETHER's rows never go before it. Codex's virtual `default` stays on top of a nonempty list. A successful empty response offers
//! no rows. Unlisted seed names stay ACCEPTED, so stored rows keep loading and configured
//! defaults do not depend on listing order. A new model gets only the efforts its source states; AGY's levels are read from its
//! display and sibling ids, where the effort is part of each id.
//! A fallback seed is offered only when no usable list exists, and `selection` returns its provenance/status with the same snapshot.
//!
//! Claude's old aliases (`sonnet`, `opus`, `fable`, T3) are not listed (the picker offers the full names), but they stay ACCEPTED: a
//! stored row that holds one keeps loading and `/model sonnet` still works (`ALIASES`).

use super::discovery::{self, Found, Source};
use super::registry;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// One selectable model.
#[derive(Debug, PartialEq, Eq)]
pub struct Model {
    /// The id passed to the provider (`--model`, `-m`, the API field).
    pub name: &'static str,
    /// What the picker shows next to the id.
    pub display: &'static str,
    /// The name appears in a catalogue (see `source`); this does not prove access or runtime capabilities.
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
const CLAUDE: [Model; 14] = [
    efforts(model("claude-sonnet-5-5", "Claude Sonnet 5.5", CLAUDE_SRC), LOW_TO_MAX, Some("high")),
    efforts(model("claude-opus-5-6", "Claude Opus 5.6", CLAUDE_SRC), LOW_TO_MAX, Some("medium")),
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

const OPENAI_API: [Model; 11] = [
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
    model("gpt-6.3-astra", "GPT-6.3-Astra", "https://developers.openai.com/api/docs/models/gpt-6.3-astra"),
];

/// Which table of models an engine reads (`registry::EngineInfo::models`): the tables stay private to this file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Catalogue { None, Claude, Codex, OpenAiApi, Deepseek, Agy, Free }

/// Names accepted besides the listed ones (typed, or read from a stored row) but never offered: Claude Code's `--model` aliases
/// that T3 stored before the full names were listed. Every engine with that catalogue accepts them.
const ALIASES: [(Catalogue, &str, &str); 3] = [
    (Catalogue::Claude, "sonnet", "claude-sonnet-5-5"),
    (Catalogue::Claude, "opus", "claude-opus-5-6"),
    (Catalogue::Claude, "fable", "claude-fable-5-2"),
];

fn catalogue(engine: &str) -> Catalogue {
    registry::get(engine).map_or(Catalogue::None, |e| e.models)
}

/// Whether `engine` takes any model name (`valid_model`) instead of a listed one: the local server's models are whatever the user pulled.
pub fn is_free(engine: &str) -> bool {
    catalogue(engine) == Catalogue::Free
}

/// Whether `engine` exposes model selection, even when its latest list is empty. False for `auto` and anything unknown.
pub fn has_models(engine: &str) -> bool {
    catalogue(engine) != Catalogue::None
}

/// The seed table of a catalogue.
fn seed(catalogue: Catalogue) -> &'static [Model] {
    match catalogue {
        Catalogue::Deepseek => &DEEPSEEK,
        Catalogue::Agy => &AGY,
        Catalogue::Claude => &CLAUDE,
        Catalogue::Codex => &OPENAI,
        Catalogue::OpenAiApi => &OPENAI_API,
        Catalogue::Free | Catalogue::None => &[],
    }
}

/// The efforts and default a source states for a model, if it states any.
fn stated(f: &Found) -> Option<(&'static [&'static str], Option<&'static str>)> {
    let levels: Vec<&str> = f.efforts.as_ref()?.iter().map(String::as_str).collect();
    let default = f.default_effort.as_deref().and_then(|d| levels.iter().find(|e| e.eq_ignore_ascii_case(d)).copied());
    Some((discovery::intern_list(&levels), default.map(discovery::intern)))
}

/// The source's rows in the source's order (newest and best first), each completed with what the seed knows of it, under the
/// optional virtual Codex default. Pure: the caller owns caching.
fn merge(seed: &'static [Model], listed: &[Found], label: &'static str, codex_default: bool) -> Vec<Model> {
    let known = |m: &'static Model, found: Option<&Found>| {
        let (efforts, default_effort) = match found.and_then(stated) {
            // A source that states the levels but no default keeps the seed's default only while it is still one of them.
            Some((levels, None)) => (levels, m.default_effort.filter(|d| levels.contains(d))),
            Some((levels, default)) => (levels, default),
            None => (m.efforts, m.default_effort),
        };
        let display = found.and_then(|f| f.display.as_deref()).map_or(m.display, discovery::intern);
        Model { name: m.name, display, verified: m.verified, source: label, efforts, default_effort }
    };
    let new = |f: &Found| {
        let (efforts, default_effort) = stated(f).unwrap_or((&[], None));
        let display = f.display.clone().unwrap_or_else(|| discovery::display_from_id(&f.id));
        Model { name: discovery::intern(&f.id), display: discovery::intern(&display), verified: true, source: label, efforts, default_effort }
    };
    let on_top = seed.first().filter(|_| codex_default);
    let rows = listed.iter().filter(|f| on_top.is_none_or(|m| m.name != f.id));
    on_top.map(|m| known(m, listed.iter().find(|f| f.id == m.name))).into_iter()
        .chain(rows.map(|f| seed.iter().find(|m| m.name == f.id).map_or_else(|| new(f), |m| known(m, Some(f)))))
        .collect()
}

/// Merged tables already built, per catalogue and per discovered list (compared by `Arc` pointer: discovery keeps the same `Arc`
/// for an equal list). A built table is leaked, so a new one is built only when the list changed; the list is kept alive here so its
/// address is never reused.
type Built = Vec<(Arc<[Found]>, &'static [Model])>;
const KEPT_PER_CATALOGUE: usize = 32;

fn listed(catalogue: Catalogue, source: Option<Source>, snapshot: &discovery::Snapshot) -> &'static [Model] {
    let seed = seed(catalogue);
    let Some(source) = source else { return seed };
    let Some(found) = snapshot.list.as_ref() else { return seed };
    if found.is_empty() { return &[]; }
    static BUILT: OnceLock<Mutex<HashMap<(Source, Catalogue), Built>>> = OnceLock::new();
    let mut built = BUILT.get_or_init(Default::default).lock().unwrap();
    let entries = built.entry((source, catalogue)).or_default();
    if let Some((_, table)) = entries.iter().find(|(f, _)| Arc::ptr_eq(f, found)) {
        return table;
    }
    let mut rows = merge(seed, found, source.label(), catalogue == Catalogue::Codex);
    // `opencode models` is in alphabetical order.
    if source == Source::OpenCode { super::benchmarks::sort_best_first(&mut rows, |m| m.name); }
    let table: &'static [Model] = Box::leak(rows.into_boxed_slice());
    if entries.len() >= KEPT_PER_CATALOGUE {
        entries.remove(0);
    }
    entries.push((found.clone(), table));
    table
}

/// The rows and provenance/status of one observation. The seed never fills gaps in a successful list.
pub(crate) fn selection(engine: &str) -> (&'static [Model], String) {
    selection_with(engine, discovery::snapshot)
}

/// A watched picker and a one-shot query project the same source, rows and status.
pub(crate) fn selection_with(engine: &str, read: impl FnOnce(Source) -> discovery::Snapshot) -> (&'static [Model], String) {
    let catalogue = catalogue(engine);
    let source = registry::get(engine).and_then(|row| row.model_source);
    let snapshot = source.map_or_else(
        || discovery::Snapshot { issue: Some(discovery::Issue::NotEnumerable), ..Default::default() },
        read,
    );
    (listed(catalogue, source, &snapshot), catalog_note(source, &snapshot, !seed(catalogue).is_empty()))
}

/// Shared presentation for assistant and launch catalogues. The note never exposes connection URLs or credentials.
pub(crate) fn catalog_note(source: Option<Source>, snapshot: &discovery::Snapshot, has_seed: bool) -> String {
    use discovery::Issue;
    let provenance = match source {
        Some(Source::Codex) => "Codex CLI · models_cache.json".to_owned(),
        Some(Source::Claude) => "Claude Code · catálogo local".to_owned(),
        Some(Source::Agy) => "AGY · agy models".to_owned(),
        Some(Source::GentleShell) => "Gentle Shell · listado de modelos".to_owned(),
        Some(Source::OpenCode) => "OpenCode · opencode models".to_owned(),
        Some(Source::Api(id)) => format!("{} · API de modelos", registry::get(id).map_or(id, |row| row.label)),
        None => "Sin fuente enumerable".to_owned(),
    };
    let state = match snapshot.issue {
        Some(Issue::NotEnumerable) => "La fuente no permite enumerar modelos",
        Some(Issue::Unrecognized) if snapshot.list.is_some() => "Última lista conocida · no se pudo actualizar · formato no reconocido",
        Some(Issue::Failed) if snapshot.list.is_some() => "Última lista conocida · no se pudo actualizar",
        Some(Issue::Unrecognized) => "Formato no reconocido",
        Some(Issue::Failed) => "No se pudo actualizar",
        None if snapshot.list.as_ref().is_some_and(|list| list.is_empty()) => "La fuente no informa de modelos disponibles",
        None if snapshot.list.is_some() => "Lista de la fuente",
        None => "Consulta pendiente",
    };
    let mut note = format!("{provenance} · {state}");
    if snapshot.list.is_none() && has_seed { note.push_str(" · Semilla de respaldo"); }
    if snapshot.refreshing && (snapshot.list.is_some() || snapshot.issue.is_some()) { note.push_str(" · Actualización pendiente"); }
    note
}

/// The models of `engine` as the picker lists them. Empty for `auto`, unknown engines and successful empty observations.
pub fn models_for(engine: &str) -> &'static [Model] {
    selection(engine).0
}

/// Every model `engine` accepts: the listed ones, then the seed ones the source no longer lists (kept so stored rows still load).
fn known(engine: &str) -> impl Iterator<Item = &'static Model> {
    let listed = models_for(engine);
    listed.iter().chain(seed(catalogue(engine)).iter().filter(move |s| !listed.iter().any(|m| m.name == s.name)))
}

/// Whether `model` is one of the names AETHER ships for `engine`, listed now or not.
pub(crate) fn is_seeded(engine: &str, model: &str) -> bool {
    seed(catalogue(engine)).iter().any(|m| m.name == model)
}

/// Only currently listed names, in picker order.
pub fn names(engine: &str) -> Vec<&'static str> {
    models_for(engine).iter().map(|m| m.name).collect()
}

/// The model the engine uses when none was chosen.
pub fn default_model(engine: &str) -> Option<&'static str> {
    // A free-text engine (`local`, the compat rows) has no model AETHER picks for it: discovery only fills the picker.
    if is_free(engine) { return None; }
    seed(catalogue(engine)).first().map(|m| m.name)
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
    known(engine).map(|m| m.name).chain(ALIASES.iter().filter(move |(c, ..)| *c == catalogue).map(|(_, a, _)| *a))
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
    // OpenCode is free-text but always `provider/model`: an id without a slash cannot name a model it can run.
    if engine == "opencode" { return super::valid_model(model) && model.contains('/'); }
    if is_free(engine) { return super::valid_model(model); }
    accepted(engine).any(|name| name == model)
}

/// The valid names of `engine` for a note: `a, b` (the listed ones; aliases still work but are not advertised).
pub fn listing(engine: &str) -> String {
    names(engine).join(", ")
}

/// The model `model` of `engine` (listed, or seed-only), an alias resolved first.
fn lookup(engine: &str, model: &str) -> Option<&'static Model> {
    let model = canonical(engine, model);
    known(engine).find(|m| m.name == model)
}

/// The AGY models a family's levels are read from: the listed ones, or every accepted one when `m` is no longer listed.
fn agy_pool(engine: &str, m: &Model) -> Vec<&'static Model> {
    let on_list = models_for(engine).iter().any(|o| o.name == m.name);
    if on_list { models_for(engine).iter().collect() } else { known(engine).collect() }
}

/// Legacy split for AGY entries without a display parenthesis (tests and old rows): `-low|-medium|-high|-xhigh`.
fn agy_split(id: &str) -> Option<(&str, &'static str)> {
    ["low", "medium", "high", "xhigh"].into_iter().find_map(|level| id.strip_suffix(level)?.strip_suffix('-').map(|family| (family, level)))
}

/// Splits a combined AGY model id (`gemini-4-neon-high`, `claude-opus-5-5-medium`) into its base model id and effort
/// level, using the AGY catalogue first and falling back to known Gemini/Claude suffixed ids when not listed.
/// Models whose family does not encode effort (such as `gemini-pro-orchestrator-neon`) return `None`.
pub(crate) fn split_agy_model_effort(id: &str) -> Option<(String, String)> {
    let trimmed = id.trim();
    if trimmed.is_empty() || trimmed.contains('/') {
        return None;
    }
    if let Some(m) = known("agy").find(|m| m.name.eq_ignore_ascii_case(trimmed)) {
        let (_, level) = agy_member(m)?;
        if agy_levels("agy", m).contains(&level) {
            let suffix_len = level.len() + 1;
            if m.name.len() > suffix_len {
                return Some((m.name[..m.name.len() - suffix_len].to_ascii_lowercase(), level.to_owned()));
            }
        }
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let (base, level) = ["low", "medium", "high", "xhigh", "max"]
        .into_iter()
        .find_map(|level| lower.strip_suffix(level)?.strip_suffix('-').map(|base| (base, level)))?;
    let known_family = (base.starts_with("gemini-") && !base.contains("orchestrator")) || base.starts_with("claude-");
    known_family.then(|| (base.to_owned(), level.to_owned()))
}

/// The family a model belongs to in AGY's display naming («Gemini 4 Neon (High)» -> «Gemini 4 Neon»), even when its id
/// cannot be split as a level.
fn agy_display_family(m: &Model) -> Option<&'static str> {
    let display = m.display.trim();
    let (family, rest) = display.split_once(" (")?;
    rest.strip_suffix(')')?;
    let family = family.trim();
    (!family.is_empty()).then_some(family)
}

/// A model's AGY family and level. With a display parenthesis the level is whatever the provider wrote there, as long as
/// the id ends in that same suffix; no fixed list of levels takes part. Without a parenthesis the legacy suffix shape is
/// read as before.
fn agy_member(m: &Model) -> Option<(&'static str, &'static str)> {
    if agy_display_family(m).is_some() {
        let (family, rest) = m.display.trim().split_once(" (")?;
        let parenthetical = rest.strip_suffix(')')?.trim();
        let normalized = parenthetical.to_ascii_lowercase().replace(' ', "-");
        if normalized.is_empty() || normalized.len() > m.name.len() || !m.name.to_ascii_lowercase().ends_with(&format!("-{normalized}")) {
            return None;
        }
        let start = m.name.len() - normalized.len();
        return Some((family.trim(), discovery::intern(&m.name[start..].to_ascii_lowercase())));
    }
    let (family, level) = agy_split(m.name)?;
    Some((family, level))
}

fn agy_family_hint(m: &Model) -> Option<&'static str> {
    agy_display_family(m).or_else(|| agy_split(m.name).map(|(family, _)| family))
}

fn effort_rank(level: &str) -> u8 {
    match level {
        "off" => 0,
        "none" => 1,
        "minimal" => 2,
        "low" => 3,
        "medium" => 4,
        "high" => 5,
        "xhigh" => 6,
        "max" => 7,
        "ultra" => 8,
        "persistent" => 9,
        _ => u8::MAX,
    }
}

/// The levels of `m`'s AGY family, read from the family's ids and their display levels: every family member must carry a
/// matching suffix and the family must offer at least two distinct levels (so «Orchestrator (Carbon)/(Neon)/(Argon)» is
/// not mistaken for a leveled family).
fn agy_levels(engine: &str, m: &Model) -> Vec<&'static str> {
    let Some((family, _)) = agy_member(m) else { return Vec::new() };
    let pool = agy_pool(engine, m);
    let mut levels: Vec<&'static str> = Vec::new();
    for other in &pool {
        if agy_family_hint(other) != Some(family) {
            continue;
        }
        let Some((other_family, level)) = agy_member(other) else { return Vec::new() };
        if other_family != family {
            return Vec::new();
        }
        if !levels.contains(&level) {
            levels.push(level);
        }
    }
    if levels.len() < 2 {
        return Vec::new();
    }
    levels.sort_by_key(|level| effort_rank(level));
    levels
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
    agy_levels(engine, m)
}

/// The effort `model` uses when none is chosen (for AGY, the one its id carries).
pub fn default_effort(engine: &str, model: &str) -> Option<&'static str> {
    let m = lookup(engine, model)?;
    if effort_is_in_model(engine) {
        let (_, level) = agy_member(m)?;
        return agy_levels(engine, m).contains(&level).then_some(level);
    }
    m.default_effort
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
        let (family, _) = agy_member(m)?;
        return agy_pool(engine, m).into_iter().find_map(|other| {
            let (other_family, level) = agy_member(other)?;
            (other_family == family && level == effort).then_some(other.name)
        });
    }
    accepted(engine).find(|name| *name == model)
}

#[cfg(test)]
mod tests;
