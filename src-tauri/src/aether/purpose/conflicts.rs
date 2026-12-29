//! Cross-agent conflict detection and decision-invalidation warnings.
//!
//! Strictly advisory and read-only on agents: joins `AlertKind::FileCollision` and
//! active overlapping missions against open purposes, and warns (`Tier::Blocking`)
//! when a new decision, constraint, superseded entry, or cancellation invalidates
//! an active session/mission that started earlier. Never stops agents automatically.
use super::evidence::Link;
use super::followup::NON_ACTION_LINE;
use super::{select, Aether};
use crate::aether::attention::proactivity::Tier;
use crate::aether::attention::{root, usable_id};
use crate::aether::read_progress;
use crate::assistant::{self, clean, short_session};
use crate::monitor::AlertKind;
use crate::persistence::goal_watches::FollowupClaim;
use crate::persistence::purposes::{Book, Purpose};
use crate::persistence::Memory;
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::aether) struct ConflictNotice {
    pub claim_key: String,
    pub purpose_root: Option<i64>,
    pub tier: Tier,
    pub event_ts: u64,
    pub title: String,
    pub what: String,
    pub why: String,
    pub changed: String,
    pub next_step: String,
    pub summary: String,
}

impl ConflictNotice {
    pub(in crate::aether) fn notice_text(&self) -> String {
        format!(
            "Seguimiento · «{}»: {}\nPor qué importa: {}\nQué cambió: {}\nSiguiente paso sugerido: {}\n{}",
            self.title, self.what, self.why, self.changed, self.next_step, NON_ACTION_LINE
        )
    }

    pub(in crate::aether) fn into_claim(self, family: &str, chat: &str, now: u64) -> FollowupClaim {
        FollowupClaim {
            claim_key: self.claim_key,
            family: family.to_owned(),
            purpose_root: self.purpose_root,
            watch_turn: None,
            tier: self.tier.as_str().into(),
            state: "delivered".into(),
            event_ts: self.event_ts,
            claimed_ms: now,
            chat: Some(chat.to_owned()),
            summary: self.summary,
        }
    }
}

/// Joins open `AlertKind::FileCollision` monitor alerts and active overlapping missions
/// against open visible purposes -> `Tier::Blocking` coordination warnings.
pub(in crate::aether) fn scan_collisions(
    aether: &Aether,
    book: &Book,
    current_chat: &str,
    current_project: Option<&str>,
    now: u64,
) -> Vec<ConflictNotice> {
    let mut out = Vec::new();
    let open_purposes: Vec<&Purpose> = book.items.iter()
        .filter(|p| !p.forget && !select::closed(p) && !p.title.is_empty() && p.get("mute").is_none())
        .filter(|p| restricted_allowed(p, current_chat, current_project))
        .collect();
    if open_purposes.is_empty() {
        return out;
    }

    // 1. Monitor `AlertKind::FileCollision` joined against open purposes.
    for alert in aether.monitor.open_alerts() {
        if alert.kind != AlertKind::FileCollision {
            continue;
        }
        if alert.project.as_deref().is_some_and(|p| aether.assistant.internal_folder(p)) {
            continue;
        }
        for item in &open_purposes {
            let link_hit = item.get("wait")
                .and_then(|body| serde_json::from_str::<Link>(body).ok())
                .is_some_and(|link| match link {
                    Link::Session { id, .. } => alert.sessions.contains(&id),
                    Link::Mission { .. } => false,
                });
            let project_hit = match (item.project.as_deref(), alert.project.as_deref()) {
                (Some(pp), Some(ap)) => assistant::norm(pp) == assistant::norm(ap),
                _ => false,
            };
            if !link_hit && !project_hit {
                continue;
            }
            let title = clean(&item.title, 100);
            let sessions: Vec<String> = alert.sessions.iter().take(3).map(|s| format!("#{}", short_session(s))).collect();
            let who = if sessions.is_empty() { "varios agentes".into() } else { sessions.join(" y ") };
            out.push(ConflictNotice {
                claim_key: format!("conflict:collision:{}:{}", item.id, alert.id),
                purpose_root: Some(item.id),
                tier: Tier::Blocking,
                event_ts: alert.ts,
                title: title.clone(),
                what: format!("El monitor detectó una posible colisión de archivos entre {who} en el trabajo vinculado a «{title}»."),
                why: "Dos agentes editando la misma superficie pueden sobrescribir cambios o generar conflictos al integrar.".into(),
                changed: "Se abrió una alerta de colisión de archivos (`FileCollision`) en sesiones concurrentes.".into(),
                next_step: "Revisa `/changes` o `/diff` y coordina qué agente debe continuar; no detuve ningún agente.".into(),
                summary: clean(&format!("«{title}»: posible colisión de archivos ({who})"), 180),
            });
        }
    }

    // 2. Active overlapping missions in the same repo linked to an open purpose.
    let active_missions: Vec<(String, String, String)> = {
        let guard = aether.missions.lock().unwrap();
        guard.iter()
            .filter(|m| m.settled.is_none() && !m.discarded && m.merged.is_none())
            .filter(|m| !aether.assistant.internal_folder(&m.request.plan.repo.to_string_lossy()))
            .map(|m| (
                m.request.id.clone(),
                m.request.plan.slug.clone(),
                assistant::norm(&m.request.plan.repo.to_string_lossy()),
            ))
            .collect()
    };
    if active_missions.len() >= 2 {
        for item in &open_purposes {
            let Some(proj) = item.project.as_deref().map(assistant::norm) else { continue };
            let mut matching: Vec<&(String, String, String)> = active_missions.iter()
                .filter(|(_, _, repo)| *repo == proj)
                .collect();
            if matching.len() < 2 {
                continue;
            }
            matching.sort_by(|a, b| a.0.cmp(&b.0));
            let pair_key = matching.iter().take(3).map(|(id, _, _)| id.as_str()).collect::<Vec<_>>().join("+");
            let names = matching.iter().take(3)
                .map(|(id, slug, _)| format!("«{}» (#{})", clean(slug, 32), id))
                .collect::<Vec<_>>().join(", ");
            let title = clean(&item.title, 100);
            out.push(ConflictNotice {
                claim_key: format!("conflict:missions:{}:{pair_key}", item.id),
                purpose_root: Some(item.id),
                tier: Tier::Blocking,
                event_ts: now,
                title: title.clone(),
                what: format!("Hay {} misiones activas en paralelo sobre el mismo proyecto para «{title}»: {names}.", matching.len()),
                why: "El trabajo concurrente en el mismo repositorio puede solaparse y requerir coordinación antes de integrar.".into(),
                changed: "Se observaron múltiples misiones abiertas simultáneamente en el proyecto del objetivo.".into(),
                next_step: "Revisa `/missions` y `/diff` para confirmar que no tocan los mismos archivos; no detuve ningún agente.".into(),
                summary: clean(&format!("«{title}»: {} misiones activas solapadas", matching.len()), 180),
            });
        }
    }
    out
}

/// Checks whether a recent decision, constraint, superseded entry, or cancellation on a purpose
/// may invalidate an active session or mission that started *before* `changed_at`.
#[allow(clippy::too_many_arguments)]
pub(super) fn find_decision_invalidations(
    aether: &Aether,
    purpose_id: i64,
    purpose_title: &str,
    purpose_project: Option<&str>,
    change_summary: &str,
    changed_at: u64,
    canceled_wait: Option<&Link>,
    now: u64,
) -> Vec<ConflictNotice> {
    let mut out = Vec::new();
    let title = clean(if purpose_title.is_empty() { "decisión guardada" } else { purpose_title }, 100);
    let safe_change = clean(change_summary, 160);
    let mut query_terms = select::terms(purpose_title);
    query_terms.extend(select::terms(change_summary));
    let norm_proj = purpose_project.map(assistant::norm);
    let hidden = aether.hidden_session_ids();

    let events = aether.assistant.events();
    let rows = assistant::session_rows(&events);
    let mut first_ts_by_session = std::collections::HashMap::<&str, u64>::new();
    let mut text_by_session = std::collections::HashMap::<&str, String>::new();
    for ev in events.iter().filter(|e| root(e) && !assistant::pi_metadata(e)) {
        first_ts_by_session.entry(ev.session_id.as_str())
            .and_modify(|ts| *ts = (*ts).min(ev.ts))
            .or_insert(ev.ts);
        if let Some(txt) = ev.text.as_deref() {
            let entry = text_by_session.entry(ev.session_id.as_str()).or_default();
            if entry.len() < 400 {
                entry.push(' ');
                entry.push_str(txt);
            }
        }
    }

    let mut flagged_sessions = HashSet::new();
    for row in &rows {
        if row.spawned || row.parent.is_some() || !usable_id(&row.id) || !row.live_at(now)
            || row.state == "interrupted" || row.ended
            || hidden.contains(read_progress::bare_session_id(&row.id))
            || row.project.as_deref().is_some_and(|p| aether.assistant.internal_folder(p))
        {
            continue;
        }
        let started_ms = first_ts_by_session.get(row.id.as_str()).copied().unwrap_or(row.last_ts);
        if started_ms >= changed_at {
            continue;
        }
        let matches_canceled_wait = matches!(canceled_wait, Some(Link::Session { id, .. }) if id == &row.id);
        let session_text = text_by_session.get(row.id.as_str()).map(String::as_str).unwrap_or("");
        let session_terms = select::terms(session_text);
        let topic_overlap = !query_terms.is_empty() && !query_terms.is_disjoint(&session_terms);
        let project_ok = match (norm_proj.as_deref(), row.project.as_deref()) {
            (Some(pp), Some(sp)) => assistant::norm(sp) == pp,
            _ => true,
        };
        if !matches_canceled_wait && !(topic_overlap && project_ok) {
            continue;
        }
        if !flagged_sessions.insert(row.id.clone()) {
            continue;
        }
        let tag = short_session(&row.id);
        let reason = if matches_canceled_wait {
            format!("la sesión activa #{tag} ({}) estaba enlazada al seguimiento cancelado y arrancó antes del cambio", clean(&row.agent, 32))
        } else {
            format!("la sesión activa #{tag} ({}) arrancó antes de este cambio y coincide con el tema de «{title}»", clean(&row.agent, 32))
        };
        out.push(ConflictNotice {
            claim_key: format!("conflict:invalidates:{purpose_id}:{}:{changed_at}", row.id),
            purpose_root: Some(purpose_id),
            tier: Tier::Blocking,
            event_ts: changed_at,
            title: title.clone(),
            what: format!("El cambio registrado («{safe_change}») puede invalidar el trabajo en curso de #{tag}: {reason}."),
            why: "Ese agente podría seguir trabajando con la decisión o alcance anterior si no le avisas.".into(),
            changed: format!("Se actualizó la decisión/estado de «{title}» después de iniciarse #{tag}."),
            next_step: format!("Revisa #{tag} y decide si quieres enviarle la corrección (`/send`) o detenerlo (`/stop`); no detuve ningún agente."),
            summary: clean(&format!("«{title}»: cambio puede invalidar sesión activa #{tag}"), 180),
        });
    }

    // Check active in-memory missions started strictly before `changed_at`.
    let missions: Vec<(String, String, String, String, u64)> = {
        let guard = aether.missions.lock().unwrap();
        guard.iter()
            .filter(|m| m.settled.is_none() && !m.discarded && m.merged.is_none() && m.started_ms < changed_at)
            .filter(|m| !aether.assistant.internal_folder(&m.request.plan.repo.to_string_lossy()))
            .map(|m| (
                m.request.id.clone(),
                m.request.plan.slug.clone(),
                m.request.task.clone(),
                assistant::norm(&m.request.plan.repo.to_string_lossy()),
                m.started_ms,
            ))
            .collect()
    };
    for (mid, slug, task, repo, _started) in missions {
        let matches_canceled_wait = matches!(canceled_wait, Some(Link::Mission { id }) if id == &mid);
        let mut mission_terms = select::terms(&slug);
        mission_terms.extend(select::terms(&task));
        let topic_overlap = !query_terms.is_empty() && !query_terms.is_disjoint(&mission_terms);
        let project_ok = norm_proj.as_deref().is_none_or(|p| p == repo);
        if !matches_canceled_wait && !(topic_overlap && project_ok) {
            continue;
        }
        let safe_slug = clean(&slug, 40);
        out.push(ConflictNotice {
            claim_key: format!("conflict:invalidates:{purpose_id}:mission:{mid}:{changed_at}"),
            purpose_root: Some(purpose_id),
            tier: Tier::Blocking,
            event_ts: changed_at,
            title: title.clone(),
            what: format!("El cambio registrado («{safe_change}») puede invalidar la misión activa «{safe_slug}» (#{mid}), iniciada antes del cambio."),
            why: "La misión sigue corriendo con las instrucciones anteriores y podría producir trabajo obsoleto.".into(),
            changed: format!("Se actualizó «{title}» mientras la misión #{mid} ya estaba en curso."),
            next_step: format!("Revisa `/diff {mid}` o detén la misión explícitamente si ya no aplica; no detuve ningún agente."),
            summary: clean(&format!("«{title}»: cambio puede invalidar misión #{mid} ({safe_slug})"), 180),
        });
    }

    out
}

/// Immediate hook called from `purpose/record.rs` and `purpose/update.rs` on new
/// `Decision`, `Constraint`, `SupersedeEntry`, `Cancel`, or `ForgetDecision`.
/// Records claims atomically via `projection::display` and emits background notice(s)
/// without ever stopping an agent automatically.
#[allow(clippy::too_many_arguments)]
pub(super) fn notify_decision_invalidation(
    aether: &Aether,
    db: &Memory,
    family: &str,
    chat: &str,
    purpose_id: i64,
    purpose_title: &str,
    purpose_project: Option<&str>,
    change_summary: &str,
    changed_at: u64,
    canceled_wait: Option<&Link>,
    now: u64,
) {
    let warnings = find_decision_invalidations(
        aether,
        purpose_id,
        purpose_title,
        purpose_project,
        change_summary,
        changed_at,
        canceled_wait,
        now,
    );
    if warnings.is_empty() {
        return;
    }
    let engine = aether.me.get().cloned().unwrap_or_default();
    for warn in warnings {
        let text = warn.notice_text();
        let claim = warn.into_claim(family, chat, now);
        if db.followup_commit_delivery(family, chat, std::slice::from_ref(&claim), &text, now).unwrap_or(false) {
            Aether::emit_background_notice(&engine, &aether.sink, Some(chat), text);
        }
    }
}

/// Background scan called inside `followup::tick` to catch recent decisions/constraints/
/// superseded entries on open purposes that overlap active older sessions/missions.
pub(in crate::aether) fn scan_decision_invalidations(
    aether: &Aether,
    book: &Book,
    current_chat: &str,
    current_project: Option<&str>,
    now: u64,
) -> Vec<ConflictNotice> {
    let mut out = Vec::new();
    for item in &book.items {
        if item.forget || item.get("mute").is_some() {
            continue;
        }
        if !restricted_allowed(item, current_chat, current_project) {
            continue;
        }
        for entry in &item.entries {
            if entry.status != "active" {
                continue;
            }
            let relevant = matches!(entry.entry_type.as_str(), "decision" | "constraint" | "correction")
                || entry.supersedes_entry.is_some();
            if !relevant {
                continue;
            }
            out.extend(find_decision_invalidations(
                aether,
                item.id,
                &item.title,
                item.project.as_deref(),
                &entry.summary,
                entry.updated_at,
                None,
                now,
            ));
        }
    }
    out
}

fn restricted_allowed(item: &Purpose, current_chat: &str, current_project: Option<&str>) -> bool {
    if !item.restricted {
        return true;
    }
    if item.owner == current_chat {
        return true;
    }
    match (item.project.as_deref(), current_project) {
        (Some(p), Some(cur)) => assistant::norm(p) == assistant::norm(cur),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aether::workspace::SystemRunner;
    use crate::assistant::{Assistant, Limits, Provider, ProviderReply};
    use crate::model::{Agent, AgentEvent, Kind};
    use crate::monitor::Monitor;
    use crate::persistence::purposes::Scope;
    use crate::store::EventStore;
    use std::sync::{atomic::AtomicBool, Arc};
    use std::time::Duration;

    struct DummyProvider;
    impl Provider for DummyProvider {
        fn name(&self) -> &'static str { "test" }
        fn model(&self) -> String { "test".into() }
        fn readiness(&self) -> Result<(), String> { Ok(()) }
        fn run(&self, _p: &str, _s: &AtomicBool, _l: &Limits) -> Result<ProviderReply, crate::assistant::AssistantError> {
            Ok(ProviderReply { response: String::new(), model: "test".into(), usage: None })
        }
    }

    fn rig(add: impl FnOnce(&EventStore)) -> (Arc<Aether>, Arc<Memory>) {
        let store = Arc::new(EventStore::new(64));
        add(&store);
        let assistant = Arc::new(Assistant::new(store, Arc::new(DummyProvider), None, Limits::default()));
        let memory = Arc::new(Memory::open_in_memory().unwrap());
        assistant.set_memory(memory.clone());
        let monitor = Arc::new(Monitor::new(Arc::new(|_| {})));
        let aether = Aether::with(assistant, monitor, Arc::new(|_| {}), Arc::new(SystemRunner), Duration::from_secs(30));
        (aether, memory)
    }

    #[test]
    fn decision_invalidation_warns_only_for_active_sessions_started_before_change_or_canceled_wait() {
        let now = 50_000u64;
        let change_ts = 40_000u64;
        let (aether, _) = rig(|store| {
            // Active overlapping session started BEFORE decision -> MUST warn.
            let mut old = AgentEvent::new(Agent::Claude, "old-sess-11111111", 30_000, Kind::Prompt);
            old.project = Some("C:/work/app".into());
            old.text = Some("Implementa tema calipso para el panel".into());
            store.push(old);

            // Active overlapping session started AFTER decision -> MUST NOT warn.
            let mut newer = AgentEvent::new(Agent::Claude, "new-sess-22222222", 45_000, Kind::Prompt);
            newer.project = Some("C:/work/app".into());
            newer.text = Some("Implementa tema calipso para el panel".into());
            store.push(newer);

            // Active UNRELATED session started BEFORE decision -> MUST NOT warn.
            let mut unrelated = AgentEvent::new(Agent::Codex, "unrel-33333333", 20_000, Kind::Prompt);
            unrelated.project = Some("C:/work/other".into());
            unrelated.text = Some("Configura base de datos Postgres".into());
            store.push(unrelated);

            // Active session in a DIFFERENT repo with matching topic words -> MUST NOT warn unless canceled wait.
            let mut other_repo = AgentEvent::new(Agent::Codex, "otherrepo-44444444", 25_000, Kind::Prompt);
            other_repo.project = Some("C:/work/other-repo".into());
            other_repo.text = Some("Implementa tema calipso para el panel".into());
            store.push(other_repo);
        });

        let warnings = find_decision_invalidations(
            &aether,
            10,
            "Tema visual del panel",
            Some("C:/work/app"),
            "Cambiamos tema calipso por tema amatista",
            change_ts,
            None,
            now,
        );
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!(warnings[0].tier, Tier::Blocking);
        assert!(warnings[0].what.contains("#11111111"), "{}", warnings[0].what);
        assert!(warnings[0].notice_text().contains("no detuve ningún agente") && warnings[0].notice_text().contains(NON_ACTION_LINE));

        // Canceled "wait" link flags the previously watched session even without topic words.
        let wait_link = Link::Session {
            source: "codex".into(),
            id: "unrel-33333333".into(),
            project: Some("C:/work/other".into()),
            agent: Some("codex".into()),
        };
        let cancel_warnings = find_decision_invalidations(
            &aether,
            11,
            "Objetivo cancelado",
            None,
            "Objetivo cancelado por el usuario",
            change_ts,
            Some(&wait_link),
            now,
        );
        assert_eq!(cancel_warnings.len(), 1, "{cancel_warnings:?}");
        assert!(cancel_warnings[0].what.contains("#33333333"));
    }

    #[test]
    fn file_collision_alert_joins_open_purpose_as_blocking_warning() {
        let now = 50_000u64;
        let (aether, memory) = rig(|_| {});
        let scope = Scope { family: "tui".into(), chat: "tui".into(), project: Some("c:/work/app".into()), overview: false };
        let turn = memory.insert_chat_turn("tui", "user", "Refactorizar auth", 10_000).unwrap();
        let p = Purpose::new(&scope, turn, 10_000, "Refactorizar auth".into());
        memory.edit_purposes(&scope, turn, &[&p], Some(turn)).unwrap();

        // Trigger a real FileCollision alert in Monitor on the same project.
        // Only Windows normalizes drive-letter case when matching the purpose.
        let event_project = if cfg!(windows) { "C:/work/app" } else { "c:/work/app" };
        let mut e1 = AgentEvent::new(Agent::Claude, "sess-a", now - 500, Kind::ToolStart);
        e1.project = Some(event_project.into());
        e1.tool = Some("Edit".into());
        e1.detail = Some("src/auth.rs".into());
        let mut e2 = AgentEvent::new(Agent::Codex, "sess-b", now - 200, Kind::ToolStart);
        e2.project = Some(event_project.into());
        e2.tool = Some("Edit".into());
        e2.detail = Some("src/auth.rs".into());
        aether.monitor.observe_at(&e1, now - 500);
        aether.monitor.observe_at(&e2, now - 200);
        assert!(aether.monitor.open_alerts().iter().any(|a| a.kind == AlertKind::FileCollision));

        let book = memory.purpose_book(&scope).unwrap().unwrap();
        let notices = scan_collisions(&aether, &book, "tui", Some("c:/work/app"), now);
        assert_eq!(notices.len(), 1, "{notices:?}");
        assert_eq!(notices[0].tier, Tier::Blocking);
        assert!(notices[0].what.contains("colisión de archivos") && notices[0].what.contains("Refactorizar auth"));
        assert!(notices[0].notice_text().contains(NON_ACTION_LINE));
    }

    #[test]
    fn notify_decision_invalidation_commits_claim_emits_notice_and_dedups_without_stopping_agent() {
        let now = 50_000u64;
        let notices: Arc<std::sync::Mutex<Vec<String>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink_buf = notices.clone();
        let store = Arc::new(EventStore::new(64));
        let mut old = AgentEvent::new(Agent::Claude, "old-worker-99998888", 30_000, Kind::Prompt);
        old.project = Some("C:/work/app".into());
        old.text = Some("Implementa tema calipso para el panel".into());
        store.push(old);
        let assistant = Arc::new(Assistant::new(store, Arc::new(DummyProvider), None, Limits::default()));
        let memory = Arc::new(Memory::open_in_memory().unwrap());
        assistant.set_memory(memory.clone());
        let monitor = Arc::new(Monitor::new(Arc::new(|_| {})));
        let sink: crate::aether::EventSink = Arc::new(move |ev| {
            if let crate::aether::AetherEvent::Say { text, is_final: true } = ev {
                sink_buf.lock().unwrap().push(text.clone());
            }
        });
        let aether = Aether::with(assistant, monitor, sink, Arc::new(SystemRunner), Duration::from_secs(30));

        // Seed a real purpose so foreign-key on aether_followup_claims is satisfied.
        let scope = Scope { family: "tui".into(), chat: "tui".into(), project: Some("c:/work/app".into()), overview: false };
        let turn = memory.insert_chat_turn("tui", "user", "Tema visual del panel", 10_000).unwrap();
        let p = Purpose::new(&scope, turn, 10_000, "Tema visual del panel".into());
        memory.edit_purposes(&scope, turn, &[&p], Some(turn)).unwrap();

        notify_decision_invalidation(
            &aether, &memory, "tui", "tui", turn, "Tema visual del panel",
            Some("C:/work/app"), "Cambiamos tema calipso por amatista", 40_000, None, now,
        );
        // Repeating the exact same decision change deduplicates atomically via claim_key.
        notify_decision_invalidation(
            &aether, &memory, "tui", "tui", turn, "Tema visual del panel",
            Some("C:/work/app"), "Cambiamos tema calipso por amatista", 40_000, None, now + 1000,
        );

        let emitted = notices.lock().unwrap();
        assert_eq!(emitted.len(), 1, "must emit exactly once (deduped): {emitted:?}");
        assert!(emitted[0].contains("#99998888"), "{}", emitted[0]);
        assert!(emitted[0].contains(NON_ACTION_LINE), "{}", emitted[0]);
        assert!(emitted[0].contains("no detuve ningún agente"), "{}", emitted[0]);
    }
}
