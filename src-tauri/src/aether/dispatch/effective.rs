//! What a launched session really runs on, against what the user approved.
//!
//! A launch says which model, effort and profile it asked for; that is not what the session ends up on (Gentle Shell
//! switches a new session to its default profile's orchestrator at start). The evidence comes from the session itself:
//! the model its own events name (what answered), or, before it has answered, what AETHER's Gentle Shell extension read
//! from the live session and acknowledged. Neither is proof of what a provider served; both are the agent's own word.
use crate::assistant::clean;
use crate::terminal::gentle_extension::OrchestratorAck;
use crate::terminal::gentle_profiles::{canonical_model, canonical_name, ProfileInfo};
use crate::terminal::protocol::{LaunchOptions, SessionInfo};

/// Reads the orchestrator a launched terminal acknowledged. A seam so tests answer without a Gentle Shell on disk.
pub(crate) type AckSource = std::sync::Arc<dyn Fn(&SessionInfo) -> Option<OrchestratorAck> + Send + Sync>;

/// The acknowledgement AETHER's extension left for the terminal's Gentle Shell session, read from this machine.
pub(crate) fn system_ack(session: &SessionInfo) -> Option<OrchestratorAck> {
    let linked = session.linked_session_id.as_deref()?;
    crate::terminal::gentle_extension::orchestrator_ack(&|key: &str| std::env::var(key).ok(), linked)
}

/// What the user approved, with the profile's orchestrator filled in where the launch chose no model or effort.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Approved {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub profile: Option<String>,
}

impl Approved {
    pub(crate) fn of(launch: &LaunchOptions, profiles: &[ProfileInfo]) -> Self {
        let profile = launch.profile.as_deref().map(|name| canonical_name(name).to_owned());
        let saved = profile.as_deref().and_then(|name| profiles.iter().find(|p| p.name == name));
        Self {
            model: launch.model.clone().or_else(|| saved.and_then(|p| p.orchestrator_model.clone())),
            effort: launch.effort.clone().or_else(|| saved.and_then(|p| p.orchestrator_thinking.clone())),
            profile,
        }
    }

    fn is_empty(&self) -> bool { self.model.is_none() && self.effort.is_none() && self.profile.is_none() }
}

/// What the session says it runs on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Observed {
    pub model: Option<String>,
    pub effort: Option<String>,
    /// The profile the extension bound, when it bound one.
    pub profile: Option<String>,
    /// The model comes from the session's own events (it answered), not only from the acknowledgement.
    pub answered: bool,
    /// Why the extension could not apply the approved orchestrator (its fixed code), when it said so.
    pub reason: Option<String>,
}

impl Observed {
    /// The session's own events win (a model that answered); the acknowledgement fills what they do not say yet.
    pub(crate) fn from(feed_model: Option<String>, feed_effort: Option<String>, ack: Option<OrchestratorAck>) -> Option<Self> {
        let ack = ack.unwrap_or(OrchestratorAck { applied: true, reason: None, model: None, thinking: None, profile: None });
        let out = Self {
            answered: feed_model.is_some(),
            effort: if feed_model.is_some() { feed_effort.or(ack.thinking) } else { ack.thinking },
            model: feed_model.or(ack.model),
            profile: ack.profile,
            reason: if ack.applied { None } else { ack.reason },
        };
        (out.model.is_some() || out.reason.is_some()).then_some(out)
    }
}

/// The same model whatever the spelling: with or without its provider, `antigravity-bridge/x` as `antigravity/x`, and a
/// family alias with no version (`opus`, as Claude Code takes it) as any model of that family.
fn same_model(approved: &str, observed: &str) -> bool {
    let (a, o) = (canonical_model(approved).to_lowercase(), canonical_model(observed).to_lowercase());
    let bare = |s: &str| s.rsplit('/').next().unwrap_or(s).to_owned();
    let alias = !a.contains('/') && !a.chars().any(|c| c.is_ascii_digit());
    a == o || ((!a.contains('/') || !o.contains('/')) && bare(&a) == bare(&o)) || (alias && bare(&o).split(['-', '.']).any(|part| part == a))
}

fn named(model: Option<&str>, effort: Option<&str>) -> String {
    match (model, effort) {
        (Some(m), Some(e)) => format!("{} · esfuerzo {}", clean(m, 80), clean(e, 20)),
        (Some(m), None) => clean(m, 80),
        (None, Some(e)) => format!("esfuerzo {}", clean(e, 20)),
        (None, None) => "sin modelo indicado".to_owned(),
    }
}

/// Why the extension said the approved orchestrator was not applied, in words.
fn why(code: &str) -> &'static str {
    match code {
        "unknown_model" => "ese modelo no está en el catálogo de Gentle Shell",
        "no_auth" => "su proveedor no tiene credenciales configuradas en Gentle Shell",
        "registry_unavailable" => "el catálogo de modelos de Gentle Shell no estaba disponible",
        "thinking_failed" => "la sesión no aceptó ese esfuerzo",
        "bad_orchestrator" => "el modelo o el esfuerzo pedidos no tienen una forma válida",
        _ => "la sesión no aceptó el cambio de modelo",
    }
}

/// Whether what runs is what was approved; `None` when nothing comparable is known.
pub(crate) fn differs(approved: &Approved, observed: &Observed) -> Option<bool> {
    let model = match (approved.model.as_deref(), observed.model.as_deref()) { (Some(a), Some(o)) => Some(!same_model(a, o)), _ => None };
    let effort = match (approved.effort.as_deref(), observed.effort.as_deref()) { (Some(a), Some(o)) => Some(!a.eq_ignore_ascii_case(o)), _ => None };
    if observed.reason.is_some() { return Some(true); }
    match (model, effort) { (None, None) => None, (m, e) => Some(m.unwrap_or(false) || e.unwrap_or(false)) }
}

/// One sentence for the user: the effective model, effort and profile of the session, and a warning when they are
/// not the approved ones. Empty when the launch chose nothing and nothing is known.
pub(crate) fn sentence(approved: &Approved, observed: Option<&Observed>) -> String {
    let Some(observed) = observed else {
        return if approved.is_empty() { String::new() }
            else { format!("Aún no pude comprobar en qué modelo corre la sesión (aprobado: {}).", named(approved.model.as_deref(), approved.effort.as_deref())) };
    };
    let running = named(observed.model.as_deref(), observed.effort.as_deref());
    let profile = match (approved.profile.as_deref(), observed.profile.as_deref()) {
        (Some(a), Some(o)) if a == o => format!(" Perfil enlazado: {}.", clean(o, 60)),
        (Some(a), _) => format!(" El perfil {} no consta como enlazado en la sesión.", clean(a, 60)),
        (None, _) => String::new(),
    };
    match differs(approved, observed) {
        Some(true) => {
            let reason = observed.reason.as_deref().map(|code| format!(" Motivo: {}.", why(code))).unwrap_or_default();
            format!("⚠ La sesión NO corre en lo aprobado: aprobaste {} y corre en {}.{reason}{profile}", named(approved.model.as_deref(), approved.effort.as_deref()), running)
        }
        Some(false) => format!("Modelo efectivo de la sesión: {running}; es lo aprobado.{profile}"),
        None => format!("Modelo efectivo de la sesión: {running}.{profile}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch(model: Option<&str>, effort: Option<&str>, profile: Option<&str>) -> LaunchOptions {
        LaunchOptions { model: model.map(Into::into), effort: effort.map(Into::into), profile: profile.map(Into::into), ..LaunchOptions::default() }
    }
    fn profiles() -> Vec<ProfileInfo> {
        vec![ProfileInfo { name: "opus-sonnet-deepseek".into(), orchestrator_model: Some("claude-bridge/claude-opus-5-5".into()),
            orchestrator_thinking: Some("medium".into()), worker_model: None, active: false }]
    }
    fn ack(applied: bool, reason: Option<&str>, model: &str, thinking: &str, profile: Option<&str>) -> OrchestratorAck {
        OrchestratorAck { applied, reason: reason.map(Into::into), model: Some(model.into()), thinking: Some(thinking.into()), profile: profile.map(Into::into) }
    }

    #[test]
    fn the_session_of_the_real_incident_is_reported_as_not_running_what_was_approved() {
        // Approved antigravity/gemini-4-neon; the session's own events name claude-sonnet-5-5 (no provider), effort high.
        let approved = Approved::of(&launch(Some("antigravity/gemini-4-neon"), None, None), &profiles());
        let observed = Observed::from(Some("claude-sonnet-5-5".into()), Some("high".into()), None).unwrap();
        assert_eq!(differs(&approved, &observed), Some(true));
        assert_eq!(sentence(&approved, Some(&observed)),
            "⚠ La sesión NO corre en lo aprobado: aprobaste antigravity/gemini-4-neon y corre en claude-sonnet-5-5 · esfuerzo high.");
    }

    #[test]
    fn a_profile_launch_is_compared_with_the_profiles_orchestrator_and_names_the_bound_profile() {
        let approved = Approved::of(&launch(None, None, Some("opus-sonnet-deepseek")), &profiles());
        assert_eq!(approved, Approved { model: Some("claude-bridge/claude-opus-5-5".into()), effort: Some("medium".into()), profile: Some("opus-sonnet-deepseek".into()) });
        let same = Observed::from(None, None, Some(ack(true, None, "claude-bridge/claude-opus-5-5", "medium", Some("opus-sonnet-deepseek")))).unwrap();
        assert_eq!(sentence(&approved, Some(&same)),
            "Modelo efectivo de la sesión: claude-bridge/claude-opus-5-5 · esfuerzo medium; es lo aprobado. Perfil enlazado: opus-sonnet-deepseek.");
        // The same model on another effort is still a difference, and an unbound profile is said.
        let other = Observed::from(None, None, Some(ack(true, None, "claude-bridge/claude-opus-5-5", "high", None))).unwrap();
        assert_eq!(sentence(&approved, Some(&other)),
            "⚠ La sesión NO corre en lo aprobado: aprobaste claude-bridge/claude-opus-5-5 · esfuerzo medium y corre en claude-bridge/claude-opus-5-5 · esfuerzo high. El perfil opus-sonnet-deepseek no consta como enlazado en la sesión.");
    }

    #[test]
    fn the_extensions_reason_is_put_in_words_and_the_feed_wins_over_the_acknowledgement() {
        let approved = Approved::of(&launch(Some("antigravity-bridge/gemini-4-neon"), Some("medium"), None), &[]);
        let failed = Observed::from(None, None, Some(ack(false, Some("no_auth"), "claude-bridge/claude-sonnet-5-5", "high", None))).unwrap();
        assert_eq!(sentence(&approved, Some(&failed)),
            "⚠ La sesión NO corre en lo aprobado: aprobaste antigravity-bridge/gemini-4-neon · esfuerzo medium y corre en claude-bridge/claude-sonnet-5-5 · esfuerzo high. Motivo: su proveedor no tiene credenciales configuradas en Gentle Shell.");
        // The extension applied it, but the model that then answered is another one: what answered is what counts.
        let drifted = Observed::from(Some("claude-sonnet-5-5".into()), None, Some(ack(true, None, "antigravity/gemini-4-neon", "medium", None))).unwrap();
        assert_eq!(differs(&approved, &drifted), Some(true));
        // Spelling is not a difference: the bridge prefix and a missing provider name the same model.
        let fine = Observed::from(Some("gemini-4-neon".into()), Some("medium".into()), None).unwrap();
        assert_eq!(sentence(&approved, Some(&fine)), "Modelo efectivo de la sesión: gemini-4-neon · esfuerzo medium; es lo aprobado.");
    }

    #[test]
    fn nothing_known_is_said_as_unknown_and_a_launch_with_no_choice_only_names_what_runs() {
        let approved = Approved::of(&launch(Some("opus"), None, None), &[]);
        assert_eq!(sentence(&approved, None), "Aún no pude comprobar en qué modelo corre la sesión (aprobado: opus).");
        assert_eq!(Observed::from(None, None, None), None);
        let plain = Approved::of(&LaunchOptions::default(), &[]);
        assert_eq!(sentence(&plain, None), "");
        let observed = Observed::from(Some("claude-sonnet-5-5".into()), None, None).unwrap();
        assert_eq!(sentence(&plain, Some(&observed)), "Modelo efectivo de la sesión: claude-sonnet-5-5.");
    }
}
