//! Launch catalogs, not assistant providers. Claude, Codex and Antigravity read `assistant::models`, which already merges
//! what the programs list; Gentle Shell and OpenCode read `assistant::discovery` here. No credentials or profile fallback.
use crate::assistant::discovery::{self, Found, Source};
use crate::assistant::{actions::launch, models};
use std::sync::{Arc, Mutex, OnceLock};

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

/// What Gentle Shell offers now: the model ids and, for each, the thinking levels it accepts.
type Offer = (&'static [&'static str], &'static [&'static [&'static str]]);

/// The seed, until Gentle Shell has listed its models.
fn seed_offer() -> Offer {
    static SEED: OnceLock<Offer> = OnceLock::new();
    *SEED.get_or_init(|| (GENTLE_SHELL_MODELS, Box::leak(vec![GENTLE_THINKING; GENTLE_SHELL_MODELS.len()].into_boxed_slice())))
}

/// The seed ids the source still lists (seed order), then the ones it adds (source order). A seed id the source no longer
/// lists is unavailable in Gentle Shell itself, so it is not offered. A model that says it has no thinking takes only `off`;
/// only known seed models inherit the configured thinking levels.
fn merge_offer(found: &[Found]) -> Offer {
    let levels = |f: &Found| match f.efforts.as_deref() {
        Some(levels) => discovery::intern_list(&levels.iter().map(String::as_str).collect::<Vec<_>>()),
        None if GENTLE_SHELL_MODELS.contains(&f.id.as_str()) => GENTLE_THINKING,
        None => &[],
    };
    let mut rows: Vec<(&str, &'static [&'static str])> = Vec::new();
    for seed in GENTLE_SHELL_MODELS {
        if let Some(f) = found.iter().find(|f| f.id == *seed) { rows.push((seed, levels(f))); }
    }
    for f in found {
        if !rows.iter().any(|(id, _)| *id == f.id) { rows.push((&f.id, levels(f))); }
    }
    let ids: Vec<&str> = rows.iter().map(|(id, _)| *id).collect();
    (discovery::intern_list(&ids), Box::leak(rows.iter().map(|(_, e)| *e).collect::<Vec<_>>().into_boxed_slice()))
}

const KEPT_OFFERS: usize = 8;

/// The current offer, built once per list the source gave (it is the same `Arc` until the source is read again).
fn offer() -> Offer {
    offer_for(discovery::snapshot(Source::GentleShell).list)
}

fn offer_for(list: Option<Arc<[Found]>>) -> Offer {
    let Some(found) = list else { return seed_offer() };
    static BUILT: OnceLock<Mutex<Vec<(Arc<[Found]>, Offer)>>> = OnceLock::new();
    let mut built = BUILT.get_or_init(Default::default).lock().unwrap();
    if let Some((_, offer)) = built.iter().find(|(f, _)| Arc::ptr_eq(f, &found)) { return *offer; }
    let made = merge_offer(&found);
    if built.len() >= KEPT_OFFERS { built.remove(0); }
    built.push((found, made));
    made
}

/// The model ids Gentle Shell accepts in the launch selector: the seed it still lists plus what it newly lists.
pub(crate) fn gentle_shell_names() -> &'static [&'static str] {
    offer().0
}

/// The thinking levels Gentle Shell accepts for `model`, lowest first: every level, or only `off` for a model without thinking.
pub(crate) fn gentle_shell_efforts_for(model: &str) -> &'static [&'static str] {
    let (names, efforts) = offer();
    names.iter().position(|n| *n == model).map_or(&[], |i| efforts[i])
}

#[cfg(test)]
pub(crate) fn for_program(program: &str) -> Option<Vec<Choice>> {
    selection(program).0
}

/// Keep the note with the frozen launch choices. A missing catalog differs from a successful empty one.
pub(crate) fn selection(program: &str) -> (Option<Vec<Choice>>, Option<String>) {
    if program == super::protocol::PROGRAM_GENTLE_SHELL {
        let snapshot = discovery::snapshot(Source::GentleShell);
        let note = models::catalog_note(Some(Source::GentleShell), &snapshot, true);
        let (names, efforts) = offer_for(snapshot.list);
        let choices = names.iter().zip(efforts).map(|(m, e)| Choice {
            id: (*m).into(), efforts: (!e.is_empty()).then(|| e.to_vec()),
        }).collect();
        return (Some(choices), Some(note));
    }
    if program == super::protocol::PROGRAM_OPENCODE {
        let snapshot = discovery::snapshot(Source::OpenCode);
        let note = models::catalog_note(Some(Source::OpenCode), &snapshot, false);
        let choices = snapshot.list.map(|found| found.iter().map(|f| Choice { id: f.id.clone(), efforts: None }).collect());
        return (choices, Some(note));
    }
    let Some(engine) = launch::engine_for(program) else { return (None, None) };
    let (rows, note) = models::selection(engine);
    let choices = rows.iter().filter(|m| m.name != "default").map(|m| {
        let levels = models::efforts_for(engine, m.name);
        Choice { id: m.name.into(), efforts: Some(levels) }
    }).collect();
    (Some(choices), Some(note))
}

#[cfg(test)]
mod tests;
