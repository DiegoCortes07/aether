//! Launch catalogs, not assistant providers. No discovery, credentials, or profile fallback.
use crate::assistant::{actions::launch, models};

#[derive(Clone)]
pub(crate) struct Choice {
    pub id: String,
    /// Exact compatible levels; `None` means compatibility is unknown.
    pub efforts: Option<Vec<&'static str>>,
}

/// Thinking levels Gentle Shell (`pi`) accepts on `--thinking` (mirrored in `gentle_profiles::routing` and `aether-profile.ts`).
const GENTLE_THINKING: &[&str] = &["off", "minimal", "low", "medium", "high", "xhigh", "max"];

/// Verified Gentle Shell provider/model ids: Antigravity Gemini models served by `@estebanforge/pi-antigravity-bridge`
/// (`antigravity/*`), plus the Claude (`claude-bridge/*`), OpenAI Codex (`openai-codex/*`), and DeepSeek (`deepseek/*`)
/// models used across Gentle Shell profiles.
const GENTLE_SHELL_MODELS: &[&str] = &[
    "antigravity/gemini-4-neon",
    "antigravity/gemini-4-neon-xhigh",
    "antigravity/gemini-4-argon",
    "antigravity/gemini-4-hydrogen",
    "antigravity/gemini-4-hydrogen-xhigh",
    "antigravity/gemini-3-8-flash",
    "antigravity/gemini-pro-orchestrator-neon",
    "antigravity/gemini-pro-orchestrator-g1-pro",
    "claude-bridge/claude-opus-5-5",
    "claude-bridge/claude-sonnet-5-5",
    "claude-bridge/claude-haiku-5-5",
    "openai-codex/gpt-6.2-astra",
    "openai-codex/gpt-6.2-sol",
    "openai-codex/gpt-6-astra",
    "openai-codex/gpt-6.1-terra",
    "openai-codex/gpt-6-luna",
    "deepseek/deepseek-flash",
    "deepseek/deepseek-v4-pro",
];

/// The static model ids Gentle Shell accepts in the launch selector.
pub(crate) fn gentle_shell_names() -> &'static [&'static str] {
    GENTLE_SHELL_MODELS
}

/// The thinking levels Gentle Shell accepts for any of its models, lowest first.
pub(crate) fn gentle_shell_efforts() -> &'static [&'static str] {
    GENTLE_THINKING
}

/// Called only after the host says the program can run. `None` is an unavailable catalog.
pub(crate) fn for_program(program: &str) -> Option<Vec<Choice>> {
    if program == super::protocol::PROGRAM_GENTLE_SHELL {
        return Some(
            GENTLE_SHELL_MODELS
                .iter()
                .map(|m| Choice { id: (*m).into(), efforts: Some(GENTLE_THINKING.to_vec()) })
                .collect(),
        );
    }
    let engine = launch::engine_for(program)?;
    Some(models::names(engine).into_iter()
        .filter(|m| *m != "default") // Codex's default is not an exact model.
        .map(|m| Choice { id: m.into(), efforts: Some(models::efforts_for(engine, m)) }).collect())
}

#[cfg(test)]
mod tests;
