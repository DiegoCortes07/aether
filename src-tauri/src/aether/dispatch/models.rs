//! Which model (or Gentle Shell profile) fits a task, once the program is chosen. Pure: the program, the kind of
//! work and the saved profiles go in, a suggestion comes out. The user's explicit model always wins (ADR-02).
//!
//! The table follows the recommendations the user settled (docs/aether-providers.md, docs/aether-gentle-shell-profiles.md,
//! docs/aether-dispatch.md): Opus designs and orchestrates, Sonnet writes code, Haiku explores cheaply; Astra is the
//! rigorous backend and Terra the cheap coder, Luna explores; Hydrogen (Gemini through agy) is for fast docs and
//! searches. A model is only ever suggested when the static catalog (`assistant::models`) lists it.
//!
//! Gentle Shell profiles follow docs/aether-agent-routing-decisions.md: `opus-sonnet-deepseek` by default,
//! `claude-gemini` for high risk and diff review, `opus-deepseek-fleet` for long sessions and documentation, each with
//! the derivation by remaining quota the document lists.
use super::router::{fold, Kind};
use crate::aether::quota::QuotaRemaining;
use crate::assistant::models;
use crate::model::Agent;
use crate::terminal::gentle_profiles::ProfileInfo;

/// What the work asks of the model, beyond the kind of task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role { Design, Explore, Docs, Review, HighRisk, LongSession, Code(Kind) }

const DESIGN: &[&str] = &["arquitectura", "arquitecto", "architecture", "orquesta", "orquestar", "orquestacion", "planifica", "planificar", "estrategia", "especificacion", "spec"];
const EXPLORE: &[&str] = &["explora", "explorar", "exploracion", "explore", "inspecciona", "inspeccionar", "reconocimiento", "mapea", "mapear"];

/// Words that make backend work high risk: concurrency, persisted data, security (docs/aether-agent-routing-decisions.md).
const HIGH_RISK: &[&str] = &[
    "concurrencia", "concurrency", "concurrente", "deadlock", "mutex", "seguridad", "security", "permisos", "permissions",
    "credenciales", "credentials", "secretos", "secrets", "autenticacion", "auth", "migracion", "migraciones", "migration",
    "persistencia", "persistidos",
];

/// The role of a task: design and exploration words first, then what its kind says. A review is a review; backend work
/// and refactors that name concurrency, persisted data or security are high risk; a refactor is a long session.
pub fn role(task: &str, kind: Kind) -> Role {
    let text = fold(task);
    let has = |list: &[&str]| text.split(|c: char| !c.is_alphanumeric()).any(|w| list.contains(&w));
    if has(DESIGN) { return Role::Design; }
    if has(EXPLORE) { return Role::Explore; }
    match kind {
        Kind::Review => Role::Review,
        Kind::Backend | Kind::Refactor if has(HIGH_RISK) => Role::HighRisk,
        Kind::Refactor => Role::LongSession,
        Kind::Docs => Role::Docs,
        Kind::Search => Role::Explore,
        other => Role::Code(other),
    }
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
    /// What the recommendation is for, in two or three words («para interfaz», «para revisión de un diff»), and the
    /// providers whose quota changed the pick: what the launch choice writes beside the recommended row. It says the
    /// kind of work the task is and names no model, so it is true of whatever was picked. Empty when nothing is
    /// recommended.
    pub brief: String,
}

impl Advice {
    /// Nothing to recommend, and why.
    fn none(reason: String) -> Self {
        Advice { model: None, profile: None, reason, why: String::new(), brief: String::new() }
    }
}

fn model(engine: &str, name: &str, why: &str) -> Advice {
    let shown = models::display_name(engine, name).unwrap_or(name);
    Advice { model: Some(name.to_owned()), profile: None, reason: format!("modelo {shown} ({name}): {why}"), why: why.to_owned(), brief: String::new() }
}

/// An AGY id split into its family and its level suffix, when it ends in `-low|-medium|-high|-xhigh` (the same split
/// `assistant::models` uses on its own AGY ids).
fn agy_family_level(id: &str) -> Option<(&str, &'static str)> {
    ["low", "medium", "high", "xhigh"].into_iter().find_map(|level| {
        Some((id.strip_suffix(level)?.strip_suffix('-')?, level))
    })
}

/// A canonical comparison key for an AGY family, whether it came from the display («Gemini 4 Neon») or from an id
/// without its level suffix (`gemini-4-neon`).
fn agy_family_key(family: &str) -> String {
    family.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_lowercase()).collect()
}

/// The family a model id names, grouped the way the catalog does (`assistant::models::family`, which needs the model
/// listed; a retired preferred one is derived from its id the same way): Claude's word after `claude-`
/// (`claude-opus-5-5` is `opus`), Codex's last word after `gpt-` (`gpt-6.2-astra` is `astra`) and AGY's family without its
/// level suffix (`gemini-4-neon-high` is `gemini-4-neon`; a listed model takes the family and level the catalog derived
/// from its display and id), which also carries that level back. `None` when the id names none (Codex's `default`).
fn model_family(engine: &str, id: &str) -> Option<(String, Option<&'static str>)> {
    match engine {
        "claude" => Some((id.strip_prefix("claude-")?.split('-').next()?.to_owned(), None)),
        "openai" => Some((id.strip_prefix("gpt-")?.rsplit('-').next()?.to_owned(), None)),
        "agy" => {
            if let Some(family) = models::family("agy", id) {
                return Some((agy_family_key(family), models::default_effort("agy", id)));
            }
            agy_family_level(id).map(|(family, level)| (agy_family_key(family), Some(level)))
        }
        _ => None,
    }
}

/// The listed model that replaces a retired `preferred`, in catalog order: the first listed model of its family (for
/// AGY, the same level suffix first, then any level of the family), else the catalog's default (its first listed name).
/// `None` only when the catalog is empty.
pub(super) fn replacement<'a>(engine: &str, preferred: &str, listed: &[&'a str]) -> Option<&'a str> {
    let family = model_family(engine, preferred).map(|(f, _)| f);
    // AGY's level rides in the id: the same family at the same level first, then any level of the family.
    if let Some((family, level)) = model_family(engine, preferred) {
        if let Some(level) = level {
            if let Some(id) = listed.iter().copied().find(|id| model_family(engine, id) == Some((family.clone(), Some(level)))) {
                return Some(id);
            }
        }
    }
    if let Some(family) = &family {
        if let Some(id) = listed.iter().copied().find(|id| model_family(engine, id).map(|(f, _)| f).as_deref() == Some(family.as_str())) {
            return Some(id);
        }
    }
    listed.first().copied()
}

/// The curated preference for `engine` (`name`), replaced when the discovered catalog no longer lists it: the first
/// listed model of the same family, else the catalog's default. Unchanged — byte for byte — while the id is listed, and
/// the user's explicit model is never touched here: the launch keeps whatever it validated.
fn curated(engine: &str, name: &str, why: &str) -> Advice {
    let listed = models::names(engine);
    if listed.iter().any(|m| *m == name) {
        return model(engine, name, why);
    }
    let Some(picked) = replacement(engine, name, &listed) else {
        return Advice::none(format!("el catálogo de {engine} está vacío: {name} ya no aparece y no hay modelo que recomendar"));
    };
    let same_family = match (model_family(engine, picked), model_family(engine, name)) {
        (Some((pf, _)), Some((nf, _))) => pf == nf,
        _ => false,
    };
    let note = if same_family {
        format!("{name} ya no aparece en el catálogo; se recomienda {picked} de la misma familia")
    } else {
        format!("{name} ya no aparece en el catálogo; se recomienda el modelo por defecto del catálogo")
    };
    let shown = models::display_name(engine, picked).unwrap_or(picked);
    Advice {
        model: Some(picked.to_owned()),
        profile: None,
        reason: format!("modelo {shown} ({picked}): {why} ({note})"),
        why: format!("{why}; {note}"),
        brief: String::new(),
    }
}

/// The kind of work a role is, in two or three words: what a recommendation is said to be for.
fn work(role: Role) -> &'static str {
    match role {
        Role::Design => "diseño y arquitectura",
        Role::Explore => "exploración",
        Role::Docs => "documentación",
        Role::Review => "revisión de un diff",
        Role::HighRisk => "alto riesgo",
        Role::LongSession => "sesión larga",
        Role::Code(Kind::Frontend) => "interfaz",
        Role::Code(Kind::Backend) => "backend",
        Role::Code(_) => "código",
    }
}

/// Every model the launch accepts by name for `program`, in the catalog's order, each with the efforts that may be
/// passed beside it. Antigravity carries its effort in the model id, so none is offered apart; a program without a
/// catalog (OpenCode takes any plain model name) lists nothing.
pub fn choices(program: &str) -> Vec<(&'static str, Vec<&'static str>)> {
    use crate::terminal::{launch_models, protocol};
    if program == protocol::PROGRAM_GENTLE_SHELL {
        // Only the levels the launch itself accepts: an offered choice must be startable.
        return launch_models::gentle_shell_names().iter()
            .map(|m| (*m, launch_models::gentle_shell_efforts_for(m).iter().copied().filter(|e| protocol::validate_effort(e).is_ok()).collect()))
            .collect();
    }
    let Some(engine) = crate::assistant::actions::launch::engine_for(program) else { return Vec::new() };
    models::names(engine).into_iter()
        .map(|m| (m, if models::effort_is_in_model(engine) { Vec::new() } else { models::efforts_for(engine, m) }))
        .collect()
}

/// The profiles to try for a role, best first. The lists are the "Gentle Shell profile by available quota" tables of
/// docs/aether-agent-routing-decisions.md (the catalog is docs/aether-gentle-shell-profiles.md); the first one whose
/// providers all have quota left wins, so each list is also the derivation order.
fn preferred_profiles(role: Role) -> (&'static [&'static str], &'static str) {
    match role {
        Role::Design => (
            &["opus-sonnet-deepseek", "gemini-anthropic-mix", "gemini-openai-mix", "gemini-deepseek-mix", "gemini-only"],
            "Opus diseña y Sonnet o Gemini programan, con subagentes multi-proveedor",
        ),
        Role::Explore => (
            &["opus-deepseek-fleet", "deepseek-only", "gemini-deepseek-mix", "gemini-only", "gemini-anthropic-mix", "gemini-openai-mix"],
            "consulta o exploración larga al coste mínimo",
        ),
        // Two judges of different families: Gemini 4 Neon and Opus 5.5. The two Anthropic + OpenAI rows of the
        // document cannot be told apart by quota alone, so the first one saved wins.
        Role::Review | Role::HighRisk => (
            &["gemini-anthropic-mix", "openai-anthropic-latest", "opus-sol-cross", "gemini-openai-mix", "gemini-deepseek-mix", "gemini-only"],
            if role == Role::Review { "revisión de un diff: dos jueces de familias distintas (Neon y Opus)" } else { "alto riesgo (concurrencia, datos persistidos o seguridad): verificación con dos familias de modelos" },
        ),
        Role::LongSession | Role::Docs => (
            &[
                "opus-deepseek-fleet", "astra-deepseek-hybrid", "sol-deepseek-economy", "opus-sonnet-balanced", "opus-terra-economy",
                "astra-terra-balanced", "deepseek-only", "gemini-only",
            ],
            if role == Role::Docs { "documentación o presentaciones: sesión larga de un hilo al coste mínimo" } else { "sesión larga de un solo hilo: Opus orquesta y DeepSeek absorbe el trabajo" },
        ),
        Role::Code(_) => (
            &[
                "opus-sonnet-deepseek", "opus-terra-deepseek", "astra-deepseek-hybrid", "sol-deepseek-economy", "opus-sonnet-balanced",
                "opus-terra-economy", "astra-terra-balanced", "deepseek-only", "gemini-only",
            ],
            "trabajo normal: Opus diseña, Sonnet, Terra o DeepSeek programan",
        ),
    }
}

/// Profiles that are the cheap version of their family and keep working while a provider is only low (under 15 %):
/// `opus-terra-*` only needs Opus to talk, and `sol-deepseek-economy` is what the document picks when OpenAI is low.
/// They are skipped only when that provider is out. The rest need every provider above the low threshold.
const LOW_QUOTA_OK: &[(&str, Agent)] = &[
    ("opus-terra-deepseek", Agent::Claude),
    ("opus-terra-economy", Agent::Claude),
    ("sol-deepseek-economy", Agent::Codex),
];

/// Whether `agent` rules `profile` out: low or out, or only out for the profiles of [`LOW_QUOTA_OK`].
fn blocks(profile: &ProfileInfo, agent: Agent, quota: &QuotaRemaining) -> bool {
    let name = crate::terminal::gentle_profiles::canonical_name(&profile.name);
    if LOW_QUOTA_OK.contains(&(name, agent)) {
        return quota.remaining(agent).is_some_and(|pct| pct <= 0.0);
    }
    quota.is_exhausted(agent)
}

/// Providers a Gentle Shell profile relies on, from its canonical name and orchestrator/worker models.
pub fn profile_providers(profile: &ProfileInfo) -> Vec<Agent> {
    let mut out: Vec<Agent> = match crate::terminal::gentle_profiles::canonical_name(&profile.name) {
        "gemini-anthropic-mix" => vec![Agent::Claude, Agent::Agy],
        "gemini-openai-mix" => vec![Agent::Codex, Agent::Agy],
        "gemini-deepseek-mix" => vec![Agent::Agy, Agent::Deepseek],
        "gemini-only" => vec![Agent::Agy],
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

/// What stands for the provider that serves `model` in the launch choice's provider step: the agent family of a known
/// provider (`claude`, `codex`, `agy`, `deepseek`), else the id's own `provider/` prefix, in lower case. `None` for an id
/// that names no provider.
fn provider_key(model: &str) -> Option<String> {
    let key = |agent: Agent| match agent {
        Agent::Claude => "claude",
        Agent::Codex => "codex",
        Agent::Agy => "agy",
        Agent::Deepseek => "deepseek",
        Agent::Opencode => "opencode",
    };
    match model.trim().split_once('/') {
        Some((prefix, _)) => {
            let prefix = prefix.trim();
            if prefix.is_empty() { return None; }
            Some(crate::pi_session::agent_for_provider(prefix).map_or_else(|| prefix.to_ascii_lowercase(), |agent| key(agent).to_owned()))
        }
        None => crate::pi_session::agent_for_model(model).map(|agent| key(agent).to_owned()),
    }
}

/// The providers a profile OBSERVABLY uses, each once and the orchestrator's first: read from the models it gives its
/// roles (`roles`: `gentle_profiles::role_models`, empty when its file could not be read) and from its orchestrator and
/// worker. Never from its name, unlike [`profile_providers`], which the quota routing keeps: a profile whose models say
/// nothing has no provider here, whatever it is called.
pub fn observed_providers(profile: &ProfileInfo, roles: &[String]) -> Vec<String> {
    let own = [profile.orchestrator_model.as_deref(), profile.worker_model.as_deref()].into_iter().flatten();
    let mut out: Vec<String> = Vec::new();
    for key in own.chain(roles.iter().map(String::as_str)).filter_map(provider_key) {
        if !out.contains(&key) {
            out.push(key);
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
    let mut advice = pick(program, role, profiles, quota);
    if advice.model.is_some() || advice.profile.is_some() {
        // `pick` leaves in `brief` only the providers the quota ruled out, when it ruled any out.
        advice.brief = match advice.brief.as_str() {
            "" => format!("para {}", work(role)),
            skipped => format!("para {} · cuota baja en {skipped}", work(role)),
        };
    }
    advice
}

/// The pick of [`advise_with_quota`], with `brief` holding only the providers whose quota changed it.
fn pick(program: &str, role: Role, profiles: &[ProfileInfo], quota: &QuotaRemaining) -> Advice {
    match program {
        "claude" => match role {
            Role::Explore => curated("claude", "claude-haiku-5-5", "exploración y búsquedas rápidas baratas"),
            Role::Design | Role::Review | Role::HighRisk | Role::LongSession | Role::Docs | Role::Code(_) => {
                curated("claude", "claude-opus-5-5", "diseño, código, revisión y documentación: Opus 5.5 siempre (decisión del usuario, 2026-11-23)")
            }
        },
        "codex" => match role {
            Role::Design | Role::Review | Role::HighRisk | Role::LongSession | Role::Code(Kind::Backend) => curated("openai", "gpt-6-astra", "backend riguroso, revisión y diseño"),
            Role::Explore | Role::Docs => curated("openai", "gpt-6-luna", "exploración barata"),
            Role::Code(_) => curated("openai", "gpt-6.1-terra", "escribir código barato"),
        },
        "agy" => match role {
            Role::Docs => curated("agy", "gemini-4-hydrogen-medium", "documentación y búsquedas rápidas"),
            Role::Explore => curated("agy", "gemini-4-hydrogen-low", "exploración rápida"),
            Role::Review => curated("agy", "gemini-4-neon-xhigh", "revisión de un diff con Gemini 4 Neon al máximo"),
            Role::Design | Role::HighRisk | Role::LongSession | Role::Code(_) => curated("agy", "gemini-4-neon-high", "trabajo de código con Gemini 4 Neon"),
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
                let exhausted: Vec<Agent> = providers.iter().copied().filter(|a| blocks(profile, *a, quota)).collect();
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
                    let skipped = skipped_providers.iter().map(|a| provider_label(*a)).collect::<Vec<_>>().join(", ");
                    let short = if skipped.is_empty() { why.to_owned() } else { format!("{why}; evita {skipped} por cuota baja") };
                    Advice {
                        model: None,
                        profile: Some(profile.name.clone()),
                        reason: format!("perfil {}: {detail}", profile.name),
                        why: short,
                        brief: skipped,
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
