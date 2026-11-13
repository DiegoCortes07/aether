//! The models each engine accepts for `/model` (T3; S10): one table, read by the validation of what is typed, by the
//! stored choice (`persistence::Memory::engine_models`), by the `/` hint row and by the AETHER header.
//!
//! `verified` says whether the name is confirmed by the repository's own code or docs, or by the provider CLI's `--help`
//! (never by running a turn); `source` says where. A name that is not verified is still offered (it was asked for), and a
//! wrong one fails that provider's turn with the provider's own fixed error, never silently. `auto` has no models: it
//! resolves to an engine first. `claude` and `openai` are listed so the stored preference exists before T4 enables them.

/// One selectable model.
#[derive(Debug, PartialEq, Eq)]
pub struct Model {
    pub name: &'static str,
    /// Confirmed by the repo or the CLI help (see `source`), as opposed to named only in the task that asked for it.
    pub verified: bool,
    /// Where the name comes from.
    pub source: &'static str,
}

const fn model(name: &'static str, verified: bool, source: &'static str) -> Model { Model { name, verified, source } }

const DEEPSEEK: [Model; 2] = [
    model("deepseek-flash", true, "assistant_deepseek::MODEL, the model every DeepSeek request has used so far"),
    model("deepseek-v4-pro", true, "https://api-docs.deepseek.com/quick_start/pricing, checked 2026-11-13: DeepSeek-V4-Pro-0813, dearer than flash"),
];
const AGY: [Model; 1] = [
    model("gemini-3.8-flash-low", true, "assistant_agy::DEFAULT_MODEL and docs/assistant.md; no other AGY model id is documented in the repo (`agy models` lists the account's own)"),
];
const CLAUDE: [Model; 3] = [
    model("sonnet", true, "`claude --help` (2.1.323), line of --model: aliases 'fable', 'opus', 'sonnet'"),
    model("opus", true, "`claude --help` (2.1.323), line of --model"),
    model("fable", true, "`claude --help` (2.1.323), line of --model"),
];
const OPENAI: [Model; 2] = [
    model("default", true, "no `-m`: the model Codex itself picks (`codex exec --help` 0.167.0 has `-m, --model <MODEL>` as optional)"),
    model("o3", false, "only the example `-c model=\"o3\"` of `codex exec --help` 0.167.0"),
];

/// The models of `engine`, the default first. Empty for `auto` and for anything unknown.
pub fn models_for(engine: &str) -> &'static [Model] {
    match engine {
        "deepseek" => &DEEPSEEK,
        "agy" => &AGY,
        "claude" => &CLAUDE,
        "openai" => &OPENAI,
        _ => &[],
    }
}

/// Just the names, default first.
pub fn names(engine: &str) -> Vec<&'static str> {
    models_for(engine).iter().map(|m| m.name).collect()
}

/// The model the engine uses when none was chosen.
pub fn default_model(engine: &str) -> Option<&'static str> {
    models_for(engine).first().map(|m| m.name)
}

/// The table's own spelling of `typed` for `engine` (ASCII case-insensitive, no trimming), if it is one of its models.
pub fn find(engine: &str, typed: &str) -> Option<&'static str> {
    models_for(engine).iter().map(|m| m.name).find(|name| name.eq_ignore_ascii_case(typed))
}

/// Whether `model` is spelled exactly as one of `engine`'s models (what a stored value must be).
pub fn is_valid(engine: &str, model: &str) -> bool {
    models_for(engine).iter().any(|m| m.name == model)
}

/// The valid names of `engine` for a note: `a, b`.
pub fn listing(engine: &str) -> String {
    names(engine).join(", ")
}

#[cfg(test)]
mod tests;
