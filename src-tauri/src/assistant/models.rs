//! The models each engine accepts for `/model` (T3, T9; S10, S17): one table, read by the validation of what is typed, by the
//! stored choice (`persistence::Memory::engine_models`), by the `/` hint row, by the model step of the `/model` picker and by the
//! AETHER header.
//!
//! The table is STATIC: opening the picker never spawns a CLI (S9). It was refreshed on 2026-11-13 from the real catalogues
//! (`agy models`, `codex debug models` with visibility "list", `claude --help`, DeepSeek's pricing page); to refresh it again run those
//! commands and edit the arrays below (docs/aether-providers.md says how). `verified` says the name came from such a catalogue;
//! `source` says which, with the date. A wrong name still fails that provider's turn with the provider's own fixed error, never silently.
//! `auto` has no models: it resolves to an engine first.
//!
//! Claude's old aliases (`sonnet`, `opus`, `fable`, T3) are not listed (the picker offers the full names), but they stay ACCEPTED: a
//! stored row that holds one keeps loading and `/model sonnet` still works (`ALIASES`).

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
}

const fn model(name: &'static str, display: &'static str, source: &'static str) -> Model { Model { name, display, verified: true, source } }

const AGY_SRC: &str = "`agy models`, read 2026-11-13";
const CODEX_SRC: &str = "`codex debug models` (Codex 0.167.0, visibility \"list\"), read 2026-11-13";
const CLAUDE_SRC: &str = "`claude --help` (2.1.323): --model takes a full name; current family full names, read 2026-11-13";

const DEEPSEEK: [Model; 2] = [
    model("deepseek-flash", "DeepSeek V4.1 Flash", "https://api-docs.deepseek.com/quick_start/pricing, read 2026-11-13; also assistant_deepseek::MODEL, the model every DeepSeek request has used so far"),
    model("deepseek-v4-pro", "DeepSeek V4 Pro", "https://api-docs.deepseek.com/quick_start/pricing, read 2026-11-13: DeepSeek-V4-Pro-0813, dearer than flash"),
];
const AGY: [Model; 18] = [
    model("gemini-3.8-flash-low", "Gemini 3.8 Flash (Low)", AGY_SRC),
    model("gemini-3.8-flash-medium", "Gemini 3.8 Flash (Medium)", AGY_SRC),
    model("gemini-3.8-flash-high", "Gemini 3.8 Flash (High)", AGY_SRC),
    model("gemini-4-argon-low", "Gemini 4 Argon (Low)", AGY_SRC),
    model("gemini-4-argon-medium", "Gemini 4 Argon (Medium)", AGY_SRC),
    model("gemini-4-argon-high", "Gemini 4 Argon (High)", AGY_SRC),
    model("gemini-4-hydrogen-low", "Gemini 4 Hydrogen (Low)", AGY_SRC),
    model("gemini-4-hydrogen-medium", "Gemini 4 Hydrogen (Medium)", AGY_SRC),
    model("gemini-4-hydrogen-high", "Gemini 4 Hydrogen (High)", AGY_SRC),
    model("gemini-4-hydrogen-xhigh", "Gemini 4 Hydrogen (XHigh)", AGY_SRC),
    model("gemini-pro-orchestrator-g1-pro", "Orchestrator (Argon)", AGY_SRC),
    model("claude-opus-5-5-low", "Claude Opus 5.5 (Low)", AGY_SRC),
    model("claude-opus-5-5-medium", "Claude Opus 5.5 (Medium)", AGY_SRC),
    model("claude-opus-5-5-high", "Claude Opus 5.5 (High)", AGY_SRC),
    model("claude-sonnet-5-5-low", "Claude Sonnet 5.5 (Low)", AGY_SRC),
    model("claude-sonnet-5-5-medium", "Claude Sonnet 5.5 (Medium)", AGY_SRC),
    model("claude-sonnet-5-5-high", "Claude Sonnet 5.5 (High)", AGY_SRC),
    model("gpt-oss-120b-medium", "GPT-OSS 120B (Medium)", AGY_SRC),
];
const CLAUDE: [Model; 4] = [
    model("claude-sonnet-5-5", "Claude Sonnet 5.5", CLAUDE_SRC),
    model("claude-opus-5-5", "Claude Opus 5.5", CLAUDE_SRC),
    model("claude-fable-5-1", "Claude Fable 5.1", CLAUDE_SRC),
    model("claude-haiku-5-5", "Claude Haiku 5.5", CLAUDE_SRC),
];
const OPENAI: [Model; 9] = [
    model("default", "Predeterminado de Codex", "no `-m`: the model Codex itself picks (`codex exec --help` 0.167.0 has `-m, --model <MODEL>` as optional), read 2026-11-13"),
    model("gpt-6.1-sol", "GPT-6.1-Sol", CODEX_SRC),
    model("gpt-6-astra", "GPT-6-Astra", CODEX_SRC),
    model("gpt-6.1-terra", "GPT-6.1 Terra", CODEX_SRC),
    model("gpt-6-sol", "GPT-6-Sol", CODEX_SRC),
    model("gpt-6-luna", "GPT-6-Luna", CODEX_SRC),
    model("gpt-5.6-sol", "GPT-5.6-Sol", CODEX_SRC),
    model("gpt-5.6-terra", "GPT-5.6-Terra", CODEX_SRC),
    model("gpt-5.6-luna", "GPT-5.6-Luna", CODEX_SRC),
];

/// Names accepted besides the listed ones (typed, or read from a stored row) but never offered: Claude Code's `--model` aliases
/// that T3 stored before the full names were listed.
const ALIASES: [(&str, &str, &str); 3] = [("claude", "sonnet", "claude-sonnet-5-5"), ("claude", "opus", "claude-opus-5-5"), ("claude", "fable", "claude-fable-5-1")];

/// The models of `engine` as the picker lists them, the default first. Empty for `auto` and for anything unknown.
pub fn models_for(engine: &str) -> &'static [Model] {
    match engine {
        "deepseek" => &DEEPSEEK,
        "agy" => &AGY,
        "claude" => &CLAUDE,
        "openai" => &OPENAI,
        _ => &[],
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

/// Every spelling `engine` accepts: the listed names, then its aliases.
fn accepted<'a>(engine: &'a str) -> impl Iterator<Item = &'static str> + 'a {
    models_for(engine).iter().map(|m| m.name).chain(ALIASES.iter().filter(move |(e, ..)| *e == engine).map(|(_, a, _)| *a))
}

/// What to show for a stored `model`: an alias becomes its full listed name (the stored row is never rewritten), anything else is
/// returned as it is.
pub fn canonical<'a>(engine: &str, model: &'a str) -> &'a str {
    ALIASES.iter().find(|(e, a, _)| *e == engine && *a == model).map_or(model, |(_, _, full)| full)
}

/// The table's own spelling of `typed` for `engine` (ASCII case-insensitive, no trimming), if it is one of its models or aliases.
pub fn find(engine: &str, typed: &str) -> Option<&'static str> {
    accepted(engine).find(|name| name.eq_ignore_ascii_case(typed))
}

/// Whether `model` is spelled exactly as one of `engine`'s models or aliases (what a stored value must be).
pub fn is_valid(engine: &str, model: &str) -> bool {
    accepted(engine).any(|name| name == model)
}

/// The valid names of `engine` for a note: `a, b` (the listed ones; aliases still work but are not advertised).
pub fn listing(engine: &str) -> String {
    names(engine).join(", ")
}

#[cfg(test)]
mod tests;
