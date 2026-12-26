//! Launch catalogs, not assistant providers. Claude, Codex and Antigravity read `assistant::models`, which already merges
//! what the programs list; Gentle Shell and OpenCode read `assistant::discovery` here. No credentials or profile fallback.
use crate::assistant::discovery::{self, Found, Source};
use crate::assistant::{actions::launch, benchmarks, models};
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
    "claude-bridge/claude-opus-5-6",
    "claude-bridge/claude-sonnet-5-5",
    "claude-bridge/claude-haiku-5-5",
    "openai-codex/gpt-6.2-astra",
    "openai-codex/gpt-6.2-sol",
    "openai-codex/gpt-6-astra",
    "openai-codex/gpt-6.1-terra",
    "openai-codex/gpt-6-luna",
    "deepseek/deepseek-flash",
    "deepseek/deepseek-v4-pro",
    "opencode-go/deepseek-v4.1-flash",
];

/// What Gentle Shell offers now: the model ids and, for each, the thinking levels it accepts.
type Offer = (&'static [&'static str], &'static [&'static [&'static str]]);

/// The seed, until Gentle Shell has listed its models.
fn seed_offer() -> Offer {
    static SEED: OnceLock<Offer> = OnceLock::new();
    *SEED.get_or_init(|| (GENTLE_SHELL_MODELS, Box::leak(vec![GENTLE_THINKING; GENTLE_SHELL_MODELS.len()].into_boxed_slice())))
}

/// What the source lists, the best models on top: Pi lists them in alphabetical order, where a new one ends up anywhere. A
/// model served twice comes first from a provider of the seed (a subscription AETHER knows). A seed id the source no longer
/// lists is unavailable in Gentle Shell itself, so it is not offered. A model that says it has no thinking takes only `off`;
/// one that says it has thinking takes the levels Pi accepts on `--thinking` (`GENTLE_THINKING`), seed or new.
fn merge_offer(found: &[Found]) -> Offer {
    let levels = |f: &Found| match f.efforts.as_deref() {
        Some(levels) => discovery::intern_list(&levels.iter().map(String::as_str).collect::<Vec<_>>()),
        None => GENTLE_THINKING,
    };
    let provider = |id: &str| id.split('/').next().unwrap_or_default().to_owned();
    let known = |id: &str| GENTLE_SHELL_MODELS.iter().any(|seed| provider(seed) == provider(id));
    let mut rows: Vec<(&str, &'static [&'static str])> = found.iter().map(|f| (f.id.as_str(), levels(f))).collect();
    rows.sort_by_key(|(id, _)| !known(id));
    benchmarks::sort_best_first(&mut rows, |(id, _)| id);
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

/// The model ids Gentle Shell accepts in the launch selector, best first.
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
        let choices = snapshot.list.map(|found| {
            let mut choices: Vec<Choice> = found.iter().map(|f| Choice { id: f.id.clone(), efforts: None }).collect();
            benchmarks::sort_best_first(&mut choices, |c| &c.id);
            choices
        });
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
