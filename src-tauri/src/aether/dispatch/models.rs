//! Which model (or Gentle Shell profile) fits a task, once the program is chosen. Pure: the program, the kind of
//! work and the saved profiles go in, a suggestion comes out. The user's explicit model always wins (ADR-02).
//!
//! The model is the one with the best public results for that work (`assistant::benchmarks`) among the ones the program
//! lists now, so it changes with the task, with the catalogue and with the boards; no model is named here. What each kind
//! of work is judged by is `weights` (docs/aether-agent-routing-decisions.md).
//!
//! Gentle Shell profiles follow docs/aether-agent-routing-decisions.md: `opus-sonnet-deepseek` by default,
//! `claude-gemini` for high risk and diff review, `opus-deepseek-fleet` for long sessions and documentation, each with
//! the derivation by remaining quota the document lists.
use super::intent;
use super::router::{fold, Kind};
use crate::aether::quota::QuotaRemaining;
use crate::assistant::benchmarks::{self, Board, Measure, Score, Weights};
use crate::assistant::{model_name, models};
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

/// The role of a task: design and exploration words first, where the task asks for them («implementa docs/arquitectura.md»
/// is no design work), then what its kind says. A review is a review; backend work and refactors that name concurrency,
/// persisted data or security are high risk, wherever they name it; a refactor is a long session.
pub fn role(task: &str, kind: Kind) -> Role {
    let text = fold(task);
    let words = intent::read(&text).words;
    let asks = |list: &[&str]| words.iter().any(|w| w.asks() && list.contains(&w.text));
    let names = |list: &[&str]| words.iter().any(|w| list.contains(&w.text));
    if asks(DESIGN) { return Role::Design; }
    if asks(EXPLORE) { return Role::Explore; }
    match kind {
        Kind::Review => Role::Review,
        Kind::Backend | Kind::Refactor if names(HIGH_RISK) => Role::HighRisk,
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

/// What each kind of work is judged by, in shares of 100. A board that comes closest to the work weighs most; `Thrift` is
/// what keeps the dearest model from doing the work a cheaper one does as well.
pub(super) fn weights(role: Role) -> Weights {
    use Board::{Agent as Agentic, Coding, Epoch, Expert, Web, Writing};
    use Measure::{On, Thrift};
    match role {
        Role::Code(Kind::Frontend) => &[(On(Web), 60.0), (On(Agentic), 30.0), (Thrift, 10.0)],
        Role::Code(Kind::Backend) => &[(On(Agentic), 50.0), (On(Epoch), 20.0), (On(Coding), 15.0), (Thrift, 15.0)],
        Role::Code(_) => &[(On(Agentic), 40.0), (On(Web), 20.0), (On(Coding), 20.0), (Thrift, 20.0)],
        Role::Design => &[(On(Epoch), 50.0), (On(Expert), 30.0), (On(Agentic), 20.0)],
        Role::HighRisk => &[(On(Epoch), 45.0), (On(Agentic), 35.0), (On(Expert), 20.0)],
        Role::Review => &[(On(Epoch), 40.0), (On(Expert), 30.0), (On(Coding), 30.0)],
        Role::LongSession => &[(On(Agentic), 70.0), (Thrift, 30.0)],
        Role::Docs => &[(On(Writing), 60.0), (Thrift, 25.0), (On(Agentic), 15.0)],
        Role::Explore => &[(Thrift, 65.0), (On(Agentic), 35.0)],
    }
}

/// The level of a model whose effort is part of its id (Antigravity): high judgement for what is hard to undo, little for
/// looking around.
fn level(role: Role) -> &'static str {
    match role {
        Role::Design | Role::Review | Role::HighRisk => "xhigh",
        Role::LongSession | Role::Code(_) => "high",
        Role::Docs => "medium",
        Role::Explore => "low",
    }
}

/// A model a program lists and what the boards say of it for a kind of work.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Judged {
    pub model: &'static str,
    pub score: Score,
}

/// The models `program` lists now that the boards know, best first for `role`; equal ones keep the order of the catalogue,
/// the newest first. One whose effort is part of its id is listed once, at the level that suits the work.
pub(super) fn judged(program: &str, role: Role) -> Vec<Judged> {
    let Some(engine) = crate::assistant::actions::launch::engine_for(program) else { return Vec::new() };
    let boards = benchmarks::current();
    let mut out: Vec<(model_name::Name, usize, Judged)> = Vec::new();
    for model in models::names(engine) {
        let Some((name, own)) = model_name::parse(model) else { continue };
        let rank = |level| model_name::level_rank(level).unwrap_or_default();
        let distance = own.map_or(0, |own| rank(own).abs_diff(rank(level(role))));
        if let Some((_, near, seen)) = out.iter_mut().find(|(n, ..)| *n == name) {
            if distance < *near { (*near, seen.model) = (distance, model); }
            continue;
        }
        let Some(score) = boards.score(model, weights(role)) else { continue };
        out.push((name, distance, Judged { model, score }));
    }
    // Antigravity also lists Claude's models: they have an agent of their own, and what it is asked for is Gemini.
    if program == "agy" && out.iter().any(|(name, ..)| name.maker() == "gemini") { out.retain(|(name, ..)| name.maker() == "gemini"); }
    let mut out: Vec<Judged> = out.into_iter().map(|(.., judged)| judged).collect();
    out.sort_by(|a, b| b.score.points.total_cmp(&a.score.points));
    out
}

/// The results behind a score, in a few words: «1.º en Arena WebDev y 3.º en Arena Agent».
pub(super) fn evidence(role: Role, score: &Score) -> String {
    if let Some(older) = &score.estimated_from { return format!("aún sin resultados públicos: se estima por {older}"); }
    let mut said = score.places.iter().take(2).map(|(board, place)| format!("{place}.º en {}", board.label())).collect::<Vec<_>>().join(" y ");
    // What a task costs is said where it decides.
    let thrifty = weights(role).iter().any(|(measure, weight)| *measure == Measure::Thrift && *weight >= 25.0);
    if let Some(cost) = score.cost.filter(|_| thrifty) {
        let dollars = if cost < 0.1 { format!("{cost:.2}") } else { format!("{cost:.1}") }.replace('.', ",");
        said.push_str(&format!(", {dollars} US$ por tarea"));
    }
    said
}

/// Where the results for `role` come from and of what day: «Arena y Epoch AI, 2026-12-15». Empty when there are none.
pub(super) fn sources(role: Role) -> String {
    benchmarks::current().provenance(weights(role)).map(|(date, names)| format!("{names}, {date}")).unwrap_or_default()
}

/// The suggestion for a program with a catalogue: its best model for the work, or the first it lists (the newest) when the
/// boards know none of them.
fn best(engine: &str, program: &str, role: Role) -> Advice {
    let (name, why, said) = match judged(program, role).into_iter().next() {
        Some(Judged { model, score }) => {
            let why = evidence(role, &score);
            let said = format!("{why} ({})", sources(role));
            (model, why, said)
        }
        None => {
            let Some(first) = models::names(engine).into_iter().find(|m| *m != "default") else {
                return Advice::none(format!("el catálogo de {engine} está vacío: no hay modelo que recomendar"));
            };
            let why = "el más nuevo de su catálogo; aún sin resultados públicos".to_owned();
            (first, why.clone(), why)
        }
    };
    let shown = models::display_name(engine, name).unwrap_or(name);
    Advice { model: Some(name.to_owned()), profile: None, reason: format!("modelo {shown} ({name}): {said}"), why, brief: String::new() }
}

/// The kind of work a role is, in two or three words: what a recommendation is said to be for.
pub(super) fn work(role: Role) -> &'static str {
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
    use crate::assistant::actions::launch;
    let Some(engine) = launch::engine_for(program) else { return Vec::new() };
    models::names(engine).into_iter()
        .map(|m| (m, if models::effort_is_in_model(engine) { Vec::new() } else { launch::efforts_for(engine, m) }))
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
pub(super) fn blocks(profile: &ProfileInfo, agent: Agent, quota: &QuotaRemaining) -> bool {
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

/// The saved profiles that suit a role, best first, and the providers whose quota ruled out the ones before the first.
/// Never empty while one of the role's profiles is saved.
pub(super) fn suitable_profiles<'a>(role: Role, profiles: &'a [ProfileInfo], quota: &QuotaRemaining) -> (Vec<&'a ProfileInfo>, Vec<Agent>) {
    let saved: Vec<&ProfileInfo> = preferred_profiles(role).0.iter().filter_map(|name| profiles.iter().find(|p| p.name == *name)).collect();
    let (mut fit, mut skipped): (Vec<&ProfileInfo>, Vec<Agent>) = (Vec::new(), Vec::new());
    for profile in &saved {
        let low: Vec<Agent> = profile_providers(profile).into_iter().filter(|a| blocks(profile, *a, quota)).collect();
        if low.is_empty() { fit.push(profile); }
        if fit.is_empty() {
            for a in low { if !skipped.contains(&a) { skipped.push(a); } }
        }
    }
    // None of them passed: any other saved profile whose providers are not exhausted.
    if fit.is_empty() && !skipped.is_empty() {
        fit.extend(profiles.iter().find(|p| {
            let providers = profile_providers(p);
            !providers.is_empty() && providers.iter().all(|a| !quota.is_exhausted(*a))
        }));
    }
    // Every provider is low: the first one of the role, as if none were.
    if fit.is_empty() { fit.extend(saved.first()); }
    (fit, skipped)
}

/// The pick of [`advise_with_quota`], with `brief` holding only the providers whose quota changed it.
fn pick(program: &str, role: Role, profiles: &[ProfileInfo], quota: &QuotaRemaining) -> Advice {
    match program {
        "claude" | "codex" | "agy" => best(crate::assistant::actions::launch::engine_for(program).unwrap_or(program), program, role),
        "gentle-shell" => {
            if profiles.is_empty() {
                return Advice::none("no hay perfiles de Gentle Shell guardados: arranca con el suyo por defecto".into());
            }
            let (wanted, why) = preferred_profiles(role);
            let (suitable, skipped_providers) = suitable_profiles(role, profiles, quota);
            let chosen = suitable.first().copied();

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
