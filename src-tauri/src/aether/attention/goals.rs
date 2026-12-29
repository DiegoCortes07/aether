//! One-shot subscriptions to observed root sessions. Only a direct typed request can create one;
//! neither the model nor a replay of the transcript can do so. The existing lookout owns delivery.
use super::{awaiting, read_progress, root, usable_id, Aether, Claim, SessionRow};
use crate::aether::context;
use crate::assistant::{self, short_session, LIVE_WINDOW_MS};
use crate::model::{AgentEvent, Kind};
use crate::monitor::{Alert, AlertKind};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Command<'a> {
    Watch(Option<&'a str>),
    Named,
    Cancel(&'a str),
    List,
}

pub(super) fn command(text: &str) -> Option<Command<'_>> {
    let text = text.trim().trim_end_matches(['.', '!', '?']).trim();
    if text.len() > 220 || text.contains(['\n', '\r']) { return None; }
    let (phrase, tag) = match text.rsplit_once(" #") {
        Some((phrase, tag)) if !tag.is_empty() && tag.len() <= 160
            && tag.bytes().all(|c| c.is_ascii_alphanumeric() || b"._:-".contains(&c)) => (phrase, Some(tag)),
        Some(_) => return None,
        None => (text, None),
    };
    let folded = crate::aether::context::work_state::fold(phrase.trim().trim_start_matches('¿'));
    match folded.as_str() {
        "avisame cuando termine" | "avisame cuando termine el agente" | "avisame cuando termine la sesion"
        | "avisame cuando termine ese agente" | "avisame cuando termine este agente"
        | "avisame cuando acabe" | "notify me when done" | "let me know when it finishes" => Some(Command::Watch(tag)),
        _ if tag.is_none() && folded.strip_prefix("avisame cuando termine ")
            .or_else(|| folded.strip_prefix("avisame cuando acabe "))
            .or_else(|| folded.strip_prefix("notify me when ")?.strip_suffix(" finishes"))
            .is_some_and(|what| matches!(what, "claude" | "claude code" | "codex" | "opencode" | "agy" | "deepseek" | "pi")) => Some(Command::Named),
        "ya no me avises" | "ya no me avises cuando termine" | "cancela el aviso" | "stop notifying me" => Some(Command::Cancel(tag?)),
        "que avisos tengo pendientes" | "mis avisos pendientes" if tag.is_none() => Some(Command::List),
        _ => None,
    }
}

/// Use the same harness aliases as the observed-evidence projection. A direct DeepSeek session
/// has no retained transcript adapter, but its local event type still identifies the source.
pub(in crate::aether) fn origin(event: &AgentEvent) -> Option<&'static str> {
    if event.agent == crate::model::Agent::Deepseek && matches!(event.source.as_deref(), None | Some("deepseek")) {
        return Some("deepseek");
    }
    context::event_source(event).map(|source| context::source_name(Some(source)))
}

impl Aether {
    pub(in crate::aether) fn goal_chat(&self, text: &str, selected: Option<&str>, save: bool) -> Option<String> {
        let request = command(text)?;
        let (Some(chat), Some(db)) = (self.conversation_key().filter(|_| save), self.assistant.memory()) else {
            return Some("Los avisos necesitan un chat guardado. No cambié ningún aviso.".into());
        };
        let failure = "No pude guardar el cambio del aviso. Inténtalo de nuevo.";
        if db.purposes_excluded(&chat) {
            return Some("Esta conversación está excluida del seguimiento. No activé ningún aviso.".into());
        }
        let wanted = match request {
            Command::List => {
                let Ok(watches) = db.goal_watches(&chat) else {
                    return Some("No pude consultar los avisos de este chat. Inténtalo de nuevo.".into());
                };
                let mut tags: Vec<_> = watches.iter().map(|w| format!("#{}", short_session(&w.session))).collect();
                if tags.is_empty() { return Some("No hay avisos de cierre pendientes en este chat.".into()); }
                tags.sort();
                return Some(format!("Avisos de cierre pendientes en este chat: {}. Para quitar uno, escribe «ya no me avises #etiqueta».", tags.join(", ")));
            }
            Command::Cancel(tag) => return Some(match db.cancel_goal(&chat, tag) {
                Ok(true) => format!("Quité el aviso de #{tag} de este chat."),
                Ok(false) => "No hay un aviso pendiente con esa etiqueta en este chat.".into(),
                Err(_) => failure.into(),
            }),
            Command::Named => None,
            Command::Watch(tag) => tag,
        };
        let Some(turn) = *self.current_turn_id.lock().unwrap() else { return Some(failure.into()) };
        let now = crate::collector::now_ms();
        let events = self.assistant.events();
        let named_session = if matches!(request, Command::Named) {
            crate::aether::purpose::named_session(self, &events, text, now)
        } else { None };
        let hidden = self.hidden_session_ids();
        let rows = assistant::session_rows(&events);
        let mut candidates = rows.iter().filter(|row| {
            let named = match wanted {
                Some(tag) => tag == row.id.as_str() || tag == short_session(&row.id),
                None if matches!(request, Command::Named) => named_session.as_deref() == Some(row.id.as_str()),
                None => selected == Some(row.id.as_str()),
            };
            named && !row.spawned && row.parent.is_none() && usable_id(&row.id) && row.live_at(now)
                && row.state != "interrupted" && !hidden.contains(read_progress::bare_session_id(&row.id))
                && !row.project.as_deref().is_some_and(|p| self.assistant.internal_folder(p))
        });
        let (Some(row), None) = (candidates.next(), candidates.next()) else {
            return Some("No identifiqué una única sesión activa. Selecciónala en Radar o escribe «avísame cuando termine #etiqueta» con su identificador.".into());
        };
        let tag = short_session(&row.id);
        let own = events.iter().filter(|e| e.session_id == row.id && root(e) && !assistant::pi_metadata(e));
        let source = own.clone().next().and_then(origin);
        let Some(source) = source.filter(|s| own.clone().all(|e| origin(e) == Some(*s))) else {
            return Some(format!("No pude identificar una fuente única para #{tag}. No registré ningún aviso."));
        };
        let last = own.filter(|e| matches!(e.kind, Kind::Message | Kind::SessionStart | Kind::Prompt)).max_by_key(|e| e.ts);
        if last.is_some_and(AgentEvent::declares_roster_work_done) {
            return Some(format!("La sesión #{tag} ya emitió un informe de cierre. No registré otro aviso."));
        }
        let snapshot = self.snapshot.get();
        if self.missions.lock().unwrap().iter().any(|m| m.settled.is_none() && !m.discarded && m.merged.is_none()
            && snapshot.terminals.iter().any(|t| t.id == m.hosted && awaiting::runs(t, &row.id))) {
            return Some(format!("La misión de #{tag} ya tiene seguimiento propio. No dupliqué el aviso."));
        }
        let purpose_root = self.matching_active_purpose(&db, &chat, row.project.as_deref());
        Some(match db.watch_goal_linked(&chat, turn, &row.id, source, now.max(row.last_ts), purpose_root) {
            Ok(true) => format!("Aviso registrado para #{tag}. Te avisaré aquí si observo su informe de cierre. Para cancelarlo, escribe «ya no me avises #{tag}»."),
            Ok(false) => format!("No añadí otro aviso para #{tag}. Comprueba la sesión o cancela el aviso anterior con «ya no me avises #{tag}»."),
            Err(_) => failure.into(),
        })
    }

    /// Attaches a watch to a purpose only when a single active matching purpose exists in the same project.
    fn matching_active_purpose(
        &self,
        db: &crate::persistence::Memory,
        chat: &str,
        session_project: Option<&str>,
    ) -> Option<i64> {
        let family = self.conversation.lock().unwrap().as_ref()?.family.clone();
        let norm_proj = session_project.map(assistant::norm);
        let scope = crate::persistence::purposes::Scope {
            family,
            chat: chat.to_owned(),
            project: norm_proj.clone(),
            overview: false,
        };
        let book = db.purpose_book(&scope).ok().flatten()?;
        let mut matches = book.items.iter().filter(|p| {
            !p.forget
                && !p.title.is_empty()
                && !matches!(p.status.as_str(), "completed" | "abandoned" | "superseded" | "lifted")
                && !matches!(p.get("state"), Some("done" | "cancelled"))
                && match (norm_proj.as_deref(), p.project.as_deref()) {
                    (Some(sp), Some(pp)) => assistant::norm(pp) == sp,
                    (None, None) => true,
                    _ => false,
                }
        });
        let first = matches.next()?;
        matches.next().is_none().then_some(first.id)
    }
}

pub(in crate::aether) fn reported(own: &[&AgentEvent], after: u64, now: u64) -> bool {
    own.iter().copied().rev().find(|e| root(e) && !assistant::pi_metadata(e)
        && matches!(e.kind, Kind::Message | Kind::SessionStart | Kind::Prompt))
        .is_some_and(|e| e.ts > after && e.ts <= now && e.declares_roster_work_done())
}

fn warning(alert: &Alert) -> &'static str {
    match alert.kind {
        AlertKind::UnattendedBlock => "puede estar esperando un permiso. Revisa su terminal; no respondí por ti",
        AlertKind::ExecutionLoop => "se detectaron fallos repetidos. Revisa el último intento antes de reintentar",
        AlertKind::FileCollision => "puede haber ediciones simultáneas. Revisa los cambios antes de integrarlos",
        AlertKind::StalledSession => "lleva un tiempo sin señales. Comprueba si necesita tu intervención",
    }
}

pub(super) fn notify(aether: &Aether, rows: &[SessionRow], by_id: &HashMap<&str, Vec<&AgentEvent>>, now: u64) {
    let (Some(chat), Some(db)) = (aether.conversation_key(), aether.assistant.memory()) else { return };
    let Ok(watches) = db.goal_watches(&chat) else { return };
    if watches.is_empty() { return; }
    // A requested report is a local subscription. Additional early warnings need the proactive switch.
    let alerts = if db.settings().effective().proactive { aether.monitor.open_alerts() } else { Vec::new() };
    for watch in watches {
        let Some(row) = rows.iter().find(|r| r.id == watch.session) else { continue };
        let Some(events) = by_id.get(row.id.as_str()) else { continue };
        let own: Vec<_> = events.iter().copied().filter(|e| origin(e) == Some(watch.source.as_str())).collect();
        if own.is_empty() { continue; }
        if row.project.as_deref().is_some_and(|p| aether.assistant.internal_folder(p)) { continue; }
        let tag = short_session(&row.id);
        // Monitor alerts don't include a transcript source. Don't guess in a mixed stream.
        let can_warn = own.len() == events.len() && !watch.alerted;
        let (finished, text) = if row.state == "interrupted" && row.last_ts > watch.after && row.last_ts <= now {
            (true, format!("La sesión #{tag} se interrumpió antes de entregar un informe. Cerré el aviso pendiente; revisa su terminal si quieres reanudarla. No ejecuté ni aprobé nada."))
        } else if own.iter().any(|e| e.kind == Kind::SessionStart
            && !assistant::pi_metadata(e) && e.ts > watch.after && e.ts <= now) {
            (true, format!("La sesión #{tag} se reinició. Cerré el aviso anterior sin dar la tarea por terminada."))
        } else if reported(&own, watch.after, now) {
            let report_ts = own.iter().copied().rev()
                .find(|e| root(e) && !assistant::pi_metadata(e) && e.declares_roster_work_done())
                .map_or(row.last_ts, |e| e.ts);
            let claim_key = crate::aether::purpose::evidence::normalized_claim_key(
                &watch.source, &watch.session, report_ts, "reported",
            );
            if matches!(db.followup_claim_state(&claim_key).as_deref(), Some("delivered" | "suppressed")) {
                let _ = db.finish_goal_watch(&chat, &watch, true);
                continue;
            }
            (true, format!("La sesión #{tag} entregó su informe. Revisa el resultado antes de continuar: no verifiqué los cambios ni las pruebas."))
        } else if let Some(alert) = alerts.iter().find(|a| can_warn && a.ts > watch.after && a.ts <= now
            && now - a.ts <= LIVE_WINDOW_MS && a.sessions.contains(&row.id)
            && !a.project.as_deref().is_some_and(|p| aether.assistant.internal_folder(p))) {
            (false, format!("Seguimiento de #{tag}: {}. El aviso de cierre sigue activo.", warning(alert)))
        } else { continue };
        let claim = Claim::Goal { chat: &chat, watch: &watch, finished };
        aether.send_notice(row, claim, text, String::new(), now);
    }
}
