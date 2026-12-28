//! Deterministic, identity-bound evidence for a saved purpose. This module
//! reads only already-observed events and bounded local records; it never
//! starts work, asks an agent, or treats an agent's claim as verification.

use crate::aether::{agents, attention::{goals::origin, root, usable_id}, context, read_progress, Aether};
use crate::assistant::{self, SessionRow};
use crate::model::{AgentEvent, Kind};
use crate::persistence::verify_receipts::ReceiptFilter;
use crate::persistence::MissionBrief;
use crate::monitor::AlertKind;

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) enum Link {
    Session { source: String, id: String, project: Option<String> },
    Mission { id: String },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Resolution { Bound(Link), Missing, Ambiguous }

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum SignalKind {
    Reported,
    NeedsInput,
    Permission,
    RepeatedFailure,
    Stalled,
    Collision,
    VerificationPassed,
    VerificationFailed,
    Integrated,
    Reopened,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Signal {
    pub kind: SignalKind,
    pub at: u64,
    pub key: String,
    pub detail: String,
}

/// A short-lived view; callers retain only the exact `Link`, never a roster or
/// inferred identity. Event and mission reads are bounded by the host's current
/// in-memory snapshot and the mission brief store's existing cap.
pub(super) struct Probe<'a> {
    aether: &'a Aether,
    rows: Vec<SessionRow>,
    missions: Vec<MissionBrief>,
    by_session: std::collections::HashMap<String, Vec<&'a AgentEvent>>,
    hidden: std::collections::HashSet<String>,
    candidates: Vec<Candidate>,
    now: u64,
}

#[derive(Clone)]
struct Candidate {
    link: Link,
    aliases: Vec<String>,
    live: bool,
    mission: Option<String>,
}

impl<'a> Probe<'a> {
    pub(super) fn new(aether: &'a Aether, events: &'a [AgentEvent], now: u64) -> Self {
        let missions = aether.assistant.memory().map(|memory| memory.mission_briefs()).unwrap_or_default();
        let rows = assistant::session_rows(events);
        let hidden = aether.hidden_session_ids();
        let mut by_session = std::collections::HashMap::<String, Vec<&AgentEvent>>::new();
        for event in events { by_session.entry(event.session_id.clone()).or_default().push(event); }
        let mut probe = Self { aether, rows, missions, by_session, hidden, candidates: Vec::new(), now };
        probe.candidates = probe.build_candidates();
        probe
    }

    /// Resolve a concrete tag/mission or a confident name mention. Selection
    /// is considered only for an explicitly deictic phrase; it never fills in
    /// a missing named id and never rescues an ambiguous name.
    pub(super) fn resolve(&self, text: &str, selected: Option<&str>) -> Resolution {
        let folded = context::work_state::fold(text);
        if folded.is_empty() || folded.len() > 220 || text.contains(['\n', '\r']) { return Resolution::Missing; }
        resolve_candidates(&self.candidates, text, selected)
    }

    /// Returns only post-cursor evidence. A root report is a reported claim,
    /// not a verified result; ambiguous sources, hidden sessions and private
    /// folders are excluded before aggregation.
    pub(super) fn signals(&self, link: &Link, after: u64) -> Vec<Signal> {
        let mut scoped = self.sessions_for(link);
        // A bounded event window may be empty after a restart. An already bound
        // identity can still match a local receipt. Never rebind by name, or fall
        // back this way when the current roster actually contradicts the link.
        if let Link::Session { id, source, project: Some(project) } = link {
            if scoped.is_empty() && !self.by_session.contains_key(id) && usable_id(id)
                && !self.hidden.contains(read_progress::bare_session_id(id))
                && !self.aether.assistant.internal_folder(project) {
                scoped.push((source.clone(), id.clone(), Some(project.clone())));
            }
        }
        if scoped.is_empty() { return Vec::new(); }
        let mut out = Vec::new();
        for (source, id, project) in &scoped {
            let own: Vec<_> = self.by_session.get(id).into_iter().flatten().filter(|event| root(event) && !assistant::pi_metadata(event) && !event.id.starts_with("bf-")).copied().filter(|event|
                origin(event) == Some(source.as_str()) && event.ts > after && event.ts <= self.now
                && event.project.as_deref().is_none_or(|event_project| project.as_deref().is_none_or(|p| assistant::norm(event_project) == assistant::norm(p))))
                .collect();
            for event in &own {
                if event.kind == Kind::Message && event.declares_roster_work_done() {
                    out.push(signal(SignalKind::Reported, event.ts, source, id, &event.id,
                        "El agente informó que terminó; esto no demuestra que el resultado ni las pruebas estén verificados."));
                }
                if event.kind == Kind::PermissionRequest && !own.iter().any(|later| later.ts >= event.ts
                    && matches!(later.kind, Kind::PermissionResolved | Kind::Prompt | Kind::Message | Kind::SessionEnd)) {
                    out.push(signal(SignalKind::NeedsInput, event.ts, source, id, &event.id,
                        "El evento observado registra una solicitud de permiso. Revisa la terminal; no la aprobé ni ejecuté acciones."));
                }
                if event.kind == Kind::Message && event.asks && !own.iter().any(|later| later.ts > event.ts
                    && matches!(later.kind, Kind::Prompt | Kind::Message | Kind::SessionStart | Kind::SessionEnd)) {
                    out.push(signal(SignalKind::NeedsInput, event.ts, source, id, &event.id,
                        "El agente terminó un mensaje con una pregunta. Revisa la conversación antes de responder."));
                }
                if event.kind == Kind::SessionStart && event.ts > after {
                    out.push(signal(SignalKind::Reopened, event.ts, source, id, &event.id,
                        "La sesión volvió a iniciar; el aviso anterior no debe tomarse como cierre final."));
                }
            }
            if let Some(last_report) = own.iter().filter(|event| event.kind == Kind::Message && event.declares_roster_work_done())
                .max_by_key(|event| event.ts) {
                if let Some(reopened) = own.iter().filter(|event| event.ts > last_report.ts && matches!(event.kind, Kind::Prompt | Kind::ModelCall))
                    .min_by_key(|event| event.ts) {
                    out.push(signal(SignalKind::Reopened, reopened.ts, source, id, &reopened.id,
                        "Hubo actividad posterior al informe; el cierre anterior ya no describe la sesión actual."));
                }
            }
        }

        // Stored receipts are historical facts only. Join on the complete
        // session + project, require a concrete revision, a stored timestamp,
        // and the native verify-run provenance; never call that revision live.
        if let Some(memory) = self.aether.assistant.memory() {
            for (source, id, project) in scoped.iter().take(8) {
                let Some(project) = project.as_deref() else { continue; };
                let Ok(receipts) = memory.verify_receipts(ReceiptFilter { session_id: Some(id.as_str()), project: Some(project) }, 4) else { continue; };
                for receipt in receipts.into_iter().filter(|receipt| receipt.created_ms > after && receipt.created_ms <= self.now
                    && receipt.session_id.as_str() == id.as_str() && assistant::norm(&receipt.project) == assistant::norm(project)
                    && receipt.agent.eq_ignore_ascii_case(source) && receipt.source.kind == "verify_run"
                    && receipt.head.as_deref().is_some_and(concrete_head)) {
                    let (kind, verdict) = match (receipt.verdict.as_str(), receipt.exit_code) {
                        ("passed", Some(0)) => (SignalKind::VerificationPassed, "aprobado"),
                        ("failed", Some(code)) if code != 0 => (SignalKind::VerificationFailed, "falló"),
                        _ => continue,
                    };
                    let head = receipt.head.as_deref().unwrap_or_default();
                    let short_head: String = head.chars().take(8).collect();
                    let command = assistant::clean(&receipt.command, 80);
                    out.push(Signal {
                        kind,
                        at: receipt.created_ms,
                        key: format!("receipt:{}:{}:{}:{}", source, id, receipt.id, receipt.source.kind),
                        detail: format!("El recibo local {} de «{command}» para {short_head} indica: {verdict}. Solo acredita esa ejecución; no el estado actual, integración ni instalación.", receipt.id),
                    });
                }
            }
        }

        // Monitor alerts are already bounded, live observations and are linked
        // only by their exact session id. They do not create a second watcher.
        if !self.sessions_for(link).is_empty()
            && self.aether.assistant.memory().is_some_and(|memory| memory.settings().effective().proactive) {
            for alert in self.aether.monitor.open_alerts().into_iter().filter(|alert| alert.ts > after && alert.ts <= self.now
            && !alert.project.as_deref().is_some_and(|project| self.aether.assistant.internal_folder(project))) {
            for (source, id, project) in &scoped {
                if !alert.sessions.contains(id) || project.as_deref().is_some_and(|expected| alert.project.as_deref()
                    .is_none_or(|observed| assistant::norm(expected) != assistant::norm(observed))) { continue; }
                let (kind, detail) = match alert.kind {
                    AlertKind::UnattendedBlock => (SignalKind::Permission,
                        "El monitor observó un bloqueo que puede requerir intervención. Compruébalo; no resolví el permiso."),
                    AlertKind::ExecutionLoop => (SignalKind::RepeatedFailure,
                        "El monitor observó fallos repetidos. Revisa el último intento antes de decidir qué hacer."),
                    AlertKind::FileCollision => (SignalKind::Collision,
                        "El monitor observó una posible colisión de archivos. Revisa los cambios antes de integrarlos."),
                    AlertKind::StalledSession => (SignalKind::Stalled,
                        "El monitor observó una pausa prolongada. Comprueba si la sesión necesita tu intervención."),
                };
                    out.push(signal(kind, alert.ts, source, id, &alert.id, detail));
            }
        }
        }

        // One newest item per kind, stable on timestamp ties. A later reopen
        // suppresses a prior report so a stale completion cannot be replayed.
        out.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| b.at.cmp(&a.at)).then_with(|| a.key.cmp(&b.key)));
        out.dedup_by(|later, earlier| later.kind == earlier.kind);
        if let Some(reopened_at) = out.iter().filter(|s| matches!(s.kind, SignalKind::Reported | SignalKind::Reopened))
            .map(|s| s.at).max() {
            out.retain(|s| !matches!(s.kind, SignalKind::Reported | SignalKind::Reopened | SignalKind::NeedsInput
                | SignalKind::Stalled | SignalKind::Permission | SignalKind::RepeatedFailure | SignalKind::Collision) || s.at >= reopened_at);
        }
        out.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.key.cmp(&b.key)));
        out
    }

    /// A mission has a focused ambient session only when the existing handoff
    /// or worktree evidence identifies exactly one visible root session.
    pub(super) fn session(&self, link: &Link) -> Option<String> {
        let sessions = self.sessions_for(link);
        (sessions.len() == 1).then(|| sessions[0].1.clone())
    }

    fn build_candidates(&self) -> Vec<Candidate> {
        let mut out = Vec::new();
        for row in &self.rows {
            if row.spawned || row.parent.is_some() || !usable_id(&row.id) || row.state == "interrupted"
                || self.hidden.contains(read_progress::bare_session_id(&row.id))
                || row.project.as_deref().is_some_and(|p| self.aether.assistant.internal_folder(p)) { continue; }
            let own: Vec<_> = self.by_session.get(&row.id).into_iter().flatten()
                .filter(|event| root(event) && !assistant::pi_metadata(event) && event.ts <= self.now).copied().collect();
            let sources: std::collections::HashSet<_> = own.iter().filter_map(|e| origin(e)).collect();
            if sources.len() != 1 { continue; }
            let source = sources.into_iter().next().unwrap().to_owned();
            let project = row.project.clone();
            if own.iter().any(|event| origin(event) != Some(source.as_str()) ||
                event.project.as_deref().is_some_and(|p| project.as_deref().is_none_or(|r| assistant::norm(p) != assistant::norm(r)))) {
                continue;
            }
            let link = Link::Session { source, id: row.id.clone(), project: project.clone() };
            let aliases = vec![row.agent.clone(), source.clone()];
            let mission = agents::evidence_mission_id(&own, project.as_deref(), &self.missions);
            out.push(Candidate { link, aliases, live: row.live_at(self.now), mission });
        }
        for mission in &self.missions {
            if !usable_id(&mission.id) || mission.slug.is_empty() || self.aether.assistant.internal_folder(&mission.worktree) { continue; }
            out.push(Candidate { link: Link::Mission { id: mission.id.clone() }, aliases: vec![mission.slug.clone()], live: true, mission: Some(mission.id.clone()) });
        }
        out
    }

    fn sessions_for(&self, link: &Link) -> Vec<(String, String, Option<String>)> {
        match link {
            Link::Session { source, id, project } => self.candidates.iter().filter_map(|candidate| match &candidate.link {
                Link::Session { source: candidate_source, id: candidate_id, project: candidate_project }
                    if candidate_source == source && candidate_id == id && candidate_project == project
                    => Some((source.clone(), id.clone(), project.clone())),
                _ => None,
            }).collect(),
            Link::Mission { id } => self.candidates.iter().filter_map(|candidate| match &candidate.link {
                Link::Session { source, id: session, project } => {
                    (candidate.mission.as_deref() == Some(id.as_str())).then_some((source.clone(), session.clone(), project.clone()))
                }
                _ => None,
            }).collect(),
        }
    }
}

fn explicit_tag(text: &str) -> Option<&str> {
    let (_, rest) = text.split_once('#')?;
    let tag = rest.split_whitespace().next()?.trim_end_matches([',', '.', ';', '!', '?']);
    usable_id(tag).then_some(tag)
}

fn is_deictic(text: &str) -> bool {
    let words: Vec<_> = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    words.windows(2).any(|w| {
        matches!(w[0], "este" | "esta" | "ese" | "esa" | "this" | "that" | "selected") &&
            matches!(w[1], "agente" | "sesion" | "agent" | "session")
        || matches!(w[0], "agente" | "sesion") && matches!(w[1], "seleccionado" | "seleccionada")
    })
}

fn contains_name(text: &str, alias: &str) -> bool {
    let alias = context::work_state::fold(alias);
    if alias.trim().is_empty() { return false; }
    let delimiter = |c: char| !c.is_alphanumeric() && !matches!(c, '-' | '_');
    text.match_indices(alias.as_str()).any(|(start, _)|
        text[..start].chars().next_back().is_none_or(delimiter)
        && text[start + alias.len()..].chars().next().is_none_or(delimiter))
}

fn tag_matches(link: &Link, tag: &str) -> bool {
    match link {
        Link::Session { id, .. } => tag == id.as_str() || tag == assistant::short_session(id).as_str(),
        Link::Mission { id } => tag == id.as_str(),
    }
}

fn resolve_candidates(candidates: &[Candidate], text: &str, selected: Option<&str>) -> Resolution {
    if text.len() > 220 || text.contains(['\n', '\r']) { return Resolution::Missing; }
    let folded = context::work_state::fold(text);
    if text.matches('#').count() > 1 { return Resolution::Ambiguous; }
    let explicit = explicit_tag(text);
    if explicit.is_none() && text.contains('#') { return Resolution::Missing; }
    let candidates: Vec<_> = candidates.iter().filter(|c| c.live).collect();
    let mut matched: Vec<Link> = if let Some(tag) = explicit {
        candidates.iter().filter(|candidate| tag_matches(&candidate.link, tag)).map(|candidate| candidate.link.clone()).collect()
    } else {
        candidates.iter().filter(|candidate| candidate.aliases.iter().any(|alias| contains_name(&folded, alias)))
            .map(|candidate| candidate.link.clone()).collect()
    };
    matched.sort_by_key(link_key);
    matched.dedup();
    match matched.as_slice() {
        [link] => return Resolution::Bound(link.clone()),
        [_, ..] => return Resolution::Ambiguous,
        [] => {}
    }
    if explicit.is_some() || !is_deictic(&folded) { return Resolution::Missing; }
    let Some(selected) = selected else { return Resolution::Missing };
    let selected_matches: Vec<_> = candidates.iter().filter(|candidate| match &candidate.link {
        Link::Session { id, .. } => id.as_str() == selected || assistant::short_session(id) == selected,
        Link::Mission { .. } => false,
    }).map(|candidate| candidate.link.clone()).collect();
    match selected_matches.as_slice() {
        [link] => Resolution::Bound(link.clone()),
        [] => Resolution::Missing,
        _ => Resolution::Ambiguous,
    }
}

fn link_key(link: &Link) -> String {
    match link {
        Link::Session { source, id, project } => format!("s:{source}:{id}:{}", project.as_deref().unwrap_or_default()),
        Link::Mission { id } => format!("m:{id}"),
    }
}

fn signal(kind: SignalKind, at: u64, source: &str, id: &str, evidence: &str, detail: &str) -> Signal {
    Signal { kind, at, key: format!("{source}:{id}:{evidence}"), detail: detail.to_owned() }
}

fn concrete_head(head: &str) -> bool {
    matches!(head.len(), 40 | 64) && head.bytes().all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_require_an_exact_word_and_directive_tags_are_not_guessed() {
        assert!(contains_name("avisame cuando termine claude", "claude"));
        assert!(!contains_name("avisame cuando termine claude-sonnet", "claude"));
        assert_eq!(explicit_tag("avísame cuando termine #abcdef12."), Some("abcdef12"));
        assert_eq!(explicit_tag("avísame cuando termine #"), None);
    }

    #[test]
    fn selection_is_deictic_only_and_session_tags_are_exact() {
        assert!(is_deictic("avísame cuando termine ese agente"));
        assert!(!is_deictic("avísame cuando termine Claude"));
        assert!(tag_matches(&Link::Session { source: "claude".into(), id: "agent-abcdef12".into(), project: None }, "abcdef12"));
        assert!(!tag_matches(&Link::Session { source: "claude".into(), id: "agent-abcdef12".into(), project: None }, "abcdef1"));
    }

    #[test]
    fn a_natural_name_binds_only_one_root_and_a_missing_tag_never_uses_selection() {
        let claude = Candidate { link: Link::Session { source: "claude".into(), id: "agent-abcdef12".into(), project: Some("C:/work/a".into()) }, aliases: vec!["claude".into()], live: true, mission: None };
        let request = "Avísame cuando termine Claude";
        assert_eq!(resolve_candidates(std::slice::from_ref(&claude), request, None), Resolution::Bound(claude.link.clone()));
        let other = Candidate { link: Link::Session { source: "claude".into(), id: "agent-12345678".into(), project: Some("C:/work/b".into()) }, aliases: vec!["claude".into()], live: true, mission: None };
        assert_eq!(resolve_candidates(&[claude.clone(), other], request, None), Resolution::Ambiguous);
        assert_eq!(resolve_candidates(&[claude], "Avísame cuando termine #missing01 este agente", Some("abcdef12")), Resolution::Missing);
    }

    #[test]
    fn a_deictic_reference_may_use_only_one_selected_visible_root() {
        let root = Candidate { link: Link::Session { source: "codex".into(), id: "agent-abcdef12".into(), project: None }, aliases: vec!["codex".into()], live: true, mission: None };
        assert_eq!(resolve_candidates(std::slice::from_ref(&root), "avísame cuando termine ese agente", Some("abcdef12")), Resolution::Bound(root.link.clone()));
        assert_eq!(resolve_candidates(std::slice::from_ref(&root), "cuando termine #abcdef12 seguimos", None), Resolution::Bound(root.link.clone()));
        assert_eq!(resolve_candidates(std::slice::from_ref(&root), "cuando termine #abcdef12 o #otro", None), Resolution::Ambiguous);
        assert_eq!(resolve_candidates(std::slice::from_ref(&root), "cuando termine el agente de este proyecto", Some("abcdef12")), Resolution::Missing);
        assert_eq!(resolve_candidates(&[root], "avísame cuando termine", Some("abcdef12")), Resolution::Missing);
    }

    #[test]
    fn verification_join_requires_a_concrete_lowercase_revision() {
        assert!(concrete_head("0123456789abcdef0123456789abcdef01234567"));
        assert!(!concrete_head("0123456789abcdef0123456789abcdef0123456"));
        assert!(!concrete_head("0123456789ABCDEF0123456789abcdef01234567"));
    }
}
