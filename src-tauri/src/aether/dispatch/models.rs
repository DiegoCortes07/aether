//! Which model (or Gentle Shell profile) fits a task, once the program is chosen. Pure: the program, the kind of
//! work and the saved profiles go in, a suggestion comes out. The user's explicit model always wins (ADR-02).
//!
//! The table follows the recommendations the user settled (docs/aether-providers.md, docs/aether-gentle-shell-profiles.md,
//! docs/aether-dispatch.md): Opus designs and orchestrates, Sonnet writes code, Haiku explores cheaply; Astra is the
//! rigorous backend and Terra the cheap coder, Luna explores; Hydrogen (Gemini through agy) is for fast docs and
//! searches. A model is only ever suggested when the static catalog (`assistant::models`) lists it.
use super::router::{fold, Kind};
use crate::aether::quota::QuotaRemaining;
use crate::assistant::models;
use crate::model::Agent;
use crate::terminal::gentle_profiles::ProfileInfo;

/// What the work asks of the model, beyond the kind of task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role { Design, Explore, Docs, Code(Kind) }

const DESIGN: &[&str] = &["arquitectura", "arquitecto", "architecture", "orquesta", "orquestar", "orquestacion", "planifica", "planificar", "estrategia", "especificacion", "spec"];
const EXPLORE: &[&str] = &["explora", "explorar", "exploracion", "explore", "inspecciona", "inspeccionar", "reconocimiento", "mapea", "mapear"];

/// The role of a task: design and exploration words first, otherwise what its kind says.
pub fn role(task: &str, kind: Kind) -> Role {
    let text = fold(task);
    let has = |list: &[&str]| text.split(|c: char| !c.is_alphanumeric()).any(|w| list.contains(&w));
    if has(DESIGN) { Role::Design } else if has(EXPLORE) { Role::Explore } else if kind == Kind::Docs { Role::Docs } else { Role::Code(kind) }
}

/// A suggestion for the launch: a model, or a Gentle Shell profile, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Advice {
    pub model: Option<String>,
    pub profile: Option<String>,
    pub reason: String,
    /// The same reason in a few words, without the name it is about: what marks the recommended choice in a list.
    /// Empty when nothing is recommended.
    pub why: String,
}

impl Advice {
    /// Nothing to recommend, and why.
    fn none(reason: String) -> Self {
        Advice { model: None, profile: None, reason, why: String::new() }
    }
}

fn model(engine: &str, name: &str, why: &str) -> Advice {
    let shown = models::display_name(engine, name).unwrap_or(name);
    Advice { model: Some(name.to_owned()), profile: None, reason: format!("modelo {shown} ({name}): {why}"), why: why.to_owned() }
}

/// Every model the launch accepts by name for `program`, in the catalog's order, each with the efforts that may be
/// passed beside it. Antigravity carries its effort in the model id, so none is offered apart; a program without a
/// catalog (OpenCode takes any plain model name) lists nothing.
pub fn choices(program: &str) -> Vec<(&'static str, Vec<&'static str>)> {
    use crate::terminal::{launch_models, protocol};
    if program == protocol::PROGRAM_GENTLE_SHELL {
        // Only the levels the launch itself accepts: an offered choice must be startable.
        let efforts: Vec<&str> = launch_models::gentle_shell_efforts().iter().copied().filter(|e| protocol::validate_effort(e).is_ok()).collect();
        return launch_models::gentle_shell_names().iter().map(|m| (*m, efforts.clone())).collect();
    }
    let Some(engine) = crate::assistant::actions::launch::engine_for(program) else { return Vec::new() };
    models::names(engine).into_iter()
        .map(|m| (m, if models::effort_is_in_model(engine) { Vec::new() } else { models::efforts_for(engine, m) }))
        .collect()
}

/// The profiles to try for a role, best first (docs/aether-gentle-shell-profiles.md, "Catálogo detallado").
fn preferred_profiles(role: Role) -> (&'static [&'static str], &'static str) {
    match role {
        Role::Design => (
            &["opus-sonnet-deepseek", "claude-gemini", "openai-gemini", "deepseek-gemini", "solo-gemini"],
            "Opus diseña y Sonnet o Gemini programan, con subagentes multi-proveedor",
        ),
        Role::Explore | Role::Docs => (
            &["opus-deepseek-fleet", "deepseek-only", "deepseek-gemini", "solo-gemini", "claude-gemini", "openai-gemini"],
            "consulta o exploración larga al coste mínimo",
        ),
        Role::Code(Kind::Backend) => (
            &["opus-sonnet-deepseek", "astra-deepseek-hybrid", "claude-gemini", "openai-gemini", "deepseek-gemini", "solo-gemini"],
            "backend riguroso: Opus o Astra al mando con subagentes multi-proveedor",
        ),
        Role::Code(_) => (
            &["opus-sonnet-deepseek", "opus-terra-deepseek", "claude-gemini", "openai-gemini", "deepseek-gemini", "solo-gemini"],
            "feature nueva: Opus diseña, Sonnet, Terra o Gemini programan",
        ),
    }
}

/// Providers a Gentle Shell profile relies on, from its canonical name and orchestrator/worker models.
pub fn profile_providers(profile: &ProfileInfo) -> Vec<Agent> {
    let mut out: Vec<Agent> = match crate::terminal::gentle_profiles::canonical_name(&profile.name) {
        "claude-gemini" => vec![Agent::Claude, Agent::Agy],
        "openai-gemini" => vec![Agent::Codex, Agent::Agy],
        "deepseek-gemini" => vec![Agent::Agy, Agent::Deepseek],
        "solo-gemini" => vec![Agent::Agy],
        "opus-sonnet-deepseek" | "opus-deepseek-fleet" => vec![Agent::Claude, Agent::Deepseek],
        "opus-terra-deepseek" => vec![Agent::Claude, Agent::Codex, Agent::Deepseek],
        "astra-deepseek-hybrid" | "sol-deepseek-economy" | "codex-deepseek-mix" => vec![Agent::Codex, Agent::Deepseek],
        "opus-sonnet-balanced" | "claude-only" | "claude-only-balanced" => vec![Agent::Claude],
        "astra-terra-balanced" | "codex-only" | "codex-only-balanced" | "ApiKey-OpenAi-balanced" => vec![Agent::Codex],
        "deepseek-only" => vec![Agent::Deepseek],
        "claude-codex-mix" | "claude-codex-mix-balanced" | "opus-terra-economy" | "opus-sol-cross" | "openai-anthropic-latest" | "latest-openai-anthropic" => {
            vec![Agent::Claude, Agent::Codex]
        }
        "ApiKey-OpenAi-Deepseek" => vec![Agent::Codex, Agent::Deepseek],
        _ => Vec::new(),
    };
    for m in [profile.orchestrator_model.as_deref(), profile.worker_model.as_deref()].into_iter().flatten() {
        if let Some(agent) = crate::pi_session::agent_for_model(m) {
            if !out.contains(&agent) {
                out.push(agent);
            }
        }
    }
    out
}

fn provider_label(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "Claude",
        Agent::Codex => "OpenAI",
        Agent::Agy => "Gemini",
        Agent::Deepseek => "DeepSeek",
        Agent::Opencode => "OpenCode",
    }
}

fn quota_note(providers: &[Agent], skipped: &[Agent], quota: &QuotaRemaining) -> Option<String> {
    if !quota.has_any() {
        return None;
    }
    let active: Vec<String> = providers
        .iter()
        .filter_map(|a| quota.remaining(*a).map(|pct| format!("{} {:.0}% restante", provider_label(*a), pct)))
        .collect();
    if !skipped.is_empty() {
        let exhausted: Vec<String> = skipped
            .iter()
            .map(|a| match quota.remaining(*a) {
                Some(pct) => format!("{} ({:.0}% restante)", provider_label(*a), pct),
                None => provider_label(*a).to_owned(),
            })
            .collect();
        let active_tail = if active.is_empty() { String::new() } else { format!("; disponible: {}", active.join(", ")) };
        return Some(format!("derivado por falta de cuota en {}{active_tail}", exhausted.join(", ")));
    }
    (!active.is_empty()).then(|| format!("cuota disponible: {}", active.join(", ")))
}

/// The suggestion for `program` and `role`. `profiles` are the saved Gentle Shell profiles (empty when none or unknown).
pub fn advise(program: &str, role: Role, profiles: &[ProfileInfo]) -> Advice {
    advise_with_quota(program, role, profiles, &QuotaRemaining::default())
}

/// Like [`advise`], deriving across saved Gentle Shell profiles when a provider's remaining quota is low/exhausted.
pub fn advise_with_quota(program: &str, role: Role, profiles: &[ProfileInfo], quota: &QuotaRemaining) -> Advice {
    match program {
        "claude" => match role {
            Role::Design => model("claude", "claude-opus-5-5", "diseño y orquestación"),
            Role::Explore | Role::Docs => model("claude", "claude-haiku-5-5", "exploración y documentación baratas"),
            Role::Code(_) => model("claude", "claude-sonnet-5-5", "programar"),
        },
        "codex" => match role {
            Role::Design | Role::Code(Kind::Backend) => model("openai", "gpt-6-astra", "backend riguroso y diseño"),
            Role::Explore | Role::Docs => model("openai", "gpt-6-luna", "exploración barata"),
            Role::Code(_) => model("openai", "gpt-6.1-terra", "escribir código barato"),
        },
        "agy" => match role {
            Role::Docs => model("agy", "gemini-4-hydrogen-medium", "documentación y búsquedas rápidas"),
            Role::Explore => model("agy", "gemini-4-hydrogen-low", "exploración rápida"),
            Role::Design | Role::Code(_) => model("agy", "gemini-4-argon-high", "trabajo de código con Gemini"),
        },
        "gentle-shell" => {
            if profiles.is_empty() {
                return Advice::none("no hay perfiles de Gentle Shell guardados: arranca con el suyo por defecto".into());
            }
            let (wanted, why) = preferred_profiles(role);
            let mut skipped_providers: Vec<Agent> = Vec::new();
            let mut chosen: Option<&ProfileInfo> = None;

            for candidate_name in wanted {
                let Some(profile) = profiles.iter().find(|p| p.name == *candidate_name) else { continue };
                let providers = profile_providers(profile);
                let exhausted: Vec<Agent> = providers.iter().copied().filter(|a| quota.is_exhausted(*a)).collect();
                if exhausted.is_empty() {
                    chosen = Some(profile);
                    break;
                }
                for a in exhausted {
                    if !skipped_providers.contains(&a) {
                        skipped_providers.push(a);
                    }
                }
            }

            // If none of `wanted` passed, try any other saved profile whose providers are not exhausted.
            if chosen.is_none() && !skipped_providers.is_empty() {
                chosen = profiles.iter().find(|p| {
                    let provs = profile_providers(p);
                    !provs.is_empty() && provs.iter().all(|a| !quota.is_exhausted(*a))
                });
            }

            // If every saved candidate had an exhausted provider (all providers low), fall back to the first present `wanted` profile.
            if chosen.is_none() {
                chosen = wanted.iter().find_map(|w| profiles.iter().find(|p| p.name == *w));
            }

            match chosen {
                Some(profile) => {
                    let provs = profile_providers(profile);
                    let detail = match quota_note(&provs, &skipped_providers, quota) {
                        Some(note) => format!("{why} ({note})"),
                        None => why.to_owned(),
                    };
                    // The short reason names who ran out, without the percentages the long one gives.
                    let short = if skipped_providers.is_empty() { why.to_owned() } else {
                        format!("{why}; evita {} por cuota baja", skipped_providers.iter().map(|a| provider_label(*a)).collect::<Vec<_>>().join(", "))
                    };
                    Advice {
                        model: None,
                        profile: Some(profile.name.clone()),
                        reason: format!("perfil {}: {detail}", profile.name),
                        why: short,
                    }
                }
                None => Advice::none(format!(
                    "ninguno de los perfiles recomendados ({}) está guardado; guardados: {}",
                    wanted.join(", "),
                    profiles.iter().take(8).map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")
                )),
            }
        }
        _ => Advice::none("usa el modelo que ese agente tenga configurado".into()),
    }
}
