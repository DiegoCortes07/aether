//! Session follow-ups in the chat. A paused turn is not an exit. The lookout can
//! offer a draft; only the person at the keyboard may start the normal resume flow.
use super::{continuous, deferred_integrate::awaiting, protocol::Call, read_progress, resume, Aether, AetherEvent, ToolOutcome};
use crate::assistant::{self, clean, redact, SessionRow, LIVE_WINDOW_MS};
use crate::model::{AgentEvent, Kind};
use crate::persistence::verify_receipts::ReceiptFilter;
use std::collections::HashMap;

const RESUME: &str = "Reanuda la sesión ";
const REPLY: &str = "Responde a #";
const RETRY_MS: u64 = 60_000;

mod questions;
pub(super) mod goals;
pub(in crate::aether) mod proactivity;
pub(in crate::aether) mod compute_watch;
#[cfg(test)]
#[path = "attention/goal_tests.rs"]
mod goal_tests;

/// Owned by the lookout thread, not a second scheduler. A fresh prompt opens a new
/// episode in the same session. Remember a clean Git probe too: tomorrow's edits
/// must not become evidence about an earlier exit.
#[derive(Default)]
pub(super) struct Lookout {
    episodes: HashMap<String, Episode>,
    announced: Vec<super::live_wait::Signal>,
    integration_cache: super::purpose::IntegrationCache,
    purpose_check: u64,
    triage_limiter: super::purpose::triage::TriageLimiter,
}

enum Claim<'a> {
    Episode { kind: &'a str, started: u64 },
    Goal { chat: &'a str, watch: &'a crate::persistence::goal_watches::GoalWatch, finished: bool },
}

#[derive(Default)]
struct Episode {
    started: u64,
    last_check: u64,
    git: Option<Vec<String>>,
    delivered: bool,
}

pub(super) fn root(event: &AgentEvent) -> bool {
    event.actor_id.is_none() && event.actor.is_none() && event.parent_session_id.is_none()
}

pub(super) fn usable_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 160 && id.bytes().all(|c| c.is_ascii_alphanumeric() || b".:_-".contains(&c))
        && !id.starts_with(['-', '.', ':']) && !id.contains("..")
        && (redact(id) == id || uuid::Uuid::parse_str(read_progress::bare_session_id(id)).is_ok())
}

/// The ordinary chat sanitizer masks UUIDs. Show World’s short tag instead of
/// bypassing redaction; keep the full identity for evidence, deduplication and actions.
fn notice_tag(id: &str) -> String {
    if id.len() >= 32 { assistant::short_session(id) } else { id.to_owned() }
}

fn reply_tag(id: &str) -> String {
    assistant::short_session(id).trim_start_matches(['-', '.', ':']).to_owned()
}

impl Lookout {
    /// A modal is for the person at the terminal, not a question to answer
    /// from history. No editable draft, transcript, or synthetic hook event.
    fn dialogs(&mut self, aether: &Aether) {
        let waits = aether.screen_waits();
        self.announced.retain(|w| waits.contains(w));
        if waits.is_empty() { return; }
        let Ok(_turn) = aether.turn.try_lock() else { return };
        if aether.question_expires().is_some() || aether.backlog.lock().unwrap().is_some() { return; }
        let conversation = aether.conversation_key();
        let engine = aether.me.get().cloned().unwrap_or_default();
        for wait in waits {
            if self.announced.contains(&wait) { continue; }
            // A running mission watcher owns its more specific chat notice.
            let watched = aether.missions.lock().unwrap().iter().any(|m| m.hosted == wait.source.hosted
                && m.settled.is_none() && !m.discarded && m.merged.is_none());
            if !watched {
                Aether::emit_background_notice(&engine, &aether.sink, conversation.as_deref(), dialog_notice(&wait));
            }
            self.announced.push(wait);
        }
    }

    pub(super) fn check(&mut self, aether: &Aether, now: u64) {
        self.dialogs(aether);
        // Autonomous purpose/watch follow-up runs every 5s BEFORE the empty-events early return,
        // so persisted purposes and post-restart catch-up work even when the event ring is cold.
        let is_first_tick = self.purpose_check == 0;
        if is_first_tick || now.saturating_sub(self.purpose_check) >= super::purpose::followup::TICK_MS {
            if super::purpose::followup::tick(aether, now, &mut self.integration_cache, &mut self.triage_limiter, is_first_tick) {
                self.purpose_check = now.max(1);
            }
        }
        let mut events = aether.assistant.events();
        if events.is_empty() { self.episodes.clear(); return; }
        events.sort_by_key(|e| e.ts);
        let hidden = aether.hidden_session_ids();
        let watch_rows: Vec<_> = assistant::session_rows(&events).into_iter().filter(|row| {
            !row.spawned && row.parent.is_none() && usable_id(&row.id)
                && !hidden.contains(read_progress::bare_session_id(&row.id))
        }).collect();
        let rows: Vec<&SessionRow> = watch_rows.iter()
            .filter(|row| row.state != "interrupted" && now.saturating_sub(row.last_ts) <= LIVE_WINDOW_MS)
            .collect();
        self.episodes.retain(|id, _| rows.iter().any(|r| r.id == *id));
        if watch_rows.is_empty() { return; }
        let mut by_id: HashMap<&str, Vec<&AgentEvent>> = HashMap::new();
        for e in events.iter().filter(|e| root(e)) {
            by_id.entry(&e.session_id).or_default().push(e);
        }
        goals::notify(aether, &watch_rows, &by_id, now);
        if rows.is_empty() { return; }
        let host = aether.assistant.terminals();
        let terminals = match host.as_ref() {
            Some(host) => match host.list() { Ok(list) => list, Err(_) => return },
            None => vec![],
        };
        for row in rows {
            let Some(own) = by_id.get(row.id.as_str()) else { continue };
            let last = own.iter().copied().rev().find(|e| matches!(e.kind, Kind::Message | Kind::SessionStart | Kind::Prompt));
            if last.is_some_and(AgentEvent::declares_task_done) { continue; }
            let started = own.iter().rev().find(|e| matches!(e.kind, Kind::SessionStart | Kind::Prompt)).map_or(row.last_ts, |e| e.ts);
            let episode = self.episodes.entry(row.id.clone()).or_default();
            if episode.started != started { *episode = Episode { started, ..Episode::default() }; }
            if episode.delivered { continue; }
            let live = terminals.iter().find(|t| t.alive && awaiting::runs(t, &row.id));
            if live.is_some_and(|s| self.announced.iter().any(|w| w.matches(s))) { continue; }
            let ended = live.is_none() && (row.ended || awaiting::ended_by_host(row, &terminals, now));
            let screen = live.and_then(|t| host.as_ref().and_then(|h| h.screen(&t.id).ok()));
            if live.zip(screen.as_deref()).is_some_and(|(s, rows)| super::live_wait::detect(&s.program, rows).is_some()) { continue; }
            let question = questions::pending(own, row.state, screen.as_deref());
            if question.is_none() && !ended { continue; }
            let folder = own.iter().rev().find_map(|e| e.project.as_deref().filter(|p| !p.is_empty()));
            let evidence = ended.then(|| episode.unfinished(aether, row, folder, now)).flatten();
            let agent = label(row, folder);
            let (kind, mut text, mut draft) = if let Some(q) = question {
                let reply = format!("{REPLY}{}: {}", reply_tag(&row.id), q.suggestion);
                let help = if live.is_some() { "Puedes editarla antes de confirmar el envío." }
                    else { "Puedes copiarla en la conversación original." };
                ("question", format!("{agent} · Pregunta pendiente: {}\nRespuesta sugerida: {}\n{help}", q.text, q.suggestion), reply)
            } else {
                ("unfinished", agent, String::new())
            };
            if let Some(notice) = evidence {
                draft = format!("{RESUME}{}", notice_tag(&row.id));
                text.push_str(&format!("\nNo vi una declaración de fin. En el registro figura: {notice}.\nPara continuar con su conversación, escribe «{draft}». Te pediré confirmación."));
            }
            if !draft.is_empty() && aether.send_notice(row, Claim::Episode { kind, started }, text, draft, now) {
                episode.delivered = true;
            }
        }
    }
}

fn dialog_notice(wait: &super::live_wait::Signal) -> String {
    let hint = match wait.prompt.need {
        super::live_wait::Need::Permission => format!(
            "Responde desde el chat con /approve t-{0} o /deny t-{0}, o revisa el diálogo en su terminal.",
            wait.source.hosted
        ),
        super::live_wait::Need::Answer => "Revisa el diálogo en su terminal.".to_owned(),
    };
    format!("{} · t-{}: posible {} pendiente (heurística PTY). {hint}",
        wait.source.agent, wait.source.hosted, wait.prompt.need.label())
}

fn label(row: &SessionRow, folder: Option<&str>) -> String {
    let agent = clean(&row.agent, 48);
    match folder {
        Some(dir) => format!("{agent} · {}", clean(&redact(assistant::base_name(dir)), 80)),
        None => agent,
    }
}

impl Episode {
    fn unfinished(&mut self, aether: &Aether, row: &SessionRow, folder: Option<&str>, now: u64) -> Option<String> {
        if self.git.is_none() && (self.last_check == 0 || now.saturating_sub(self.last_check) >= RETRY_MS) {
            self.last_check = now;
            self.git = folder.and_then(|dir| aether.pending_git(dir));
        }
        let mut evidence = self.git.clone().unwrap_or_default();
        let filter = ReceiptFilter { session_id: Some(&row.id), project: folder };
        // Newest only. A later pass (or an inconclusive run) displaces a prior failure.
        if aether.assistant.memory().and_then(|m| m.verify_receipts(filter, 1).ok())
            .and_then(|mut rows| rows.pop()).is_some_and(|r| r.verdict == "failed") {
            evidence.push("la última prueba registrada terminó con fallos".into());
        }
        (!evidence.is_empty()).then(|| evidence.join("; "))
    }
}

impl Aether {
    /// No interruption of an active turn, approval or draft. A busy chat retries on the next look.
    fn send_notice(&self, row: &SessionRow, claim: Claim<'_>, text: String, draft: String, now: u64) -> bool {
        let Ok(_turn) = self.turn.try_lock() else { return false };
        if self.question_expires().is_some() || self.backlog.lock().unwrap().is_some() { return false; }
        // Git can take time. Do not offer a stale resume after a newer prompt or a late declaration.
        if self.assistant.events().iter().any(|e| e.session_id == row.id && e.ts > row.last_ts && root(e)) { return false; }
        if self.hidden_session_ids().contains(read_progress::bare_session_id(&row.id)) { return false; }
        let conversation = self.conversation_key();
        // What the user asked to hear about is not over with the line that says so: the model goes on from it.
        let awaited = matches!(claim, Claim::Goal { finished: true, .. });
        if let Some(memory) = self.assistant.memory() {
            let stored = match claim {
                Claim::Episode { kind, started } => memory.add_agent_notice(conversation.as_deref(), &row.id, kind, started, &text, now),
                Claim::Goal { chat, watch, finished } => {
                    if conversation.as_deref() != Some(chat) || (!finished && !memory.settings().effective().proactive) {
                        return false;
                    }
                    memory.post_goal_notice(chat, watch, finished, &text, now)
                }
            };
            match stored {
                Ok(true) => continuous::record(&memory, conversation.as_deref(), "aether", &text),
                Ok(false) => return true, // another window already recorded it
                Err(_) => return false,
            }
        } else if matches!(claim, Claim::Goal { .. }) { return false; }
        let engine = self.me.get().cloned().unwrap_or_default();
        Aether::emit_background_notice(&engine, &self.sink, conversation.as_deref(), text.clone());
        if awaited {
            let origin = self.origin().about(&format!("avísame cuando termine #{}", assistant::short_session(&row.id)));
            if self.goes_on_from(&origin, &row.id) { Aether::follow(&engine, &origin, &text, &self.last_words(&row.id)); }
        }
        if !draft.is_empty() && draft.chars().count() <= super::protocol::SUGGESTION_CHARS && self.conversation_key() == conversation {
            let suggestions = super::protocol::suggested(std::slice::from_ref(&draft));
            if suggestions == [draft] { self.emit(AetherEvent::Suggestions { suggestions }); }
        }
        true
    }

    /// The exact, editable draft is deterministic. It queues the existing card, never an execution.
    pub(super) fn action_from_notice(&self, text: &str) -> Option<String> {
        if let Some(rest) = text.trim().strip_prefix(REPLY) {
            if let Some((tag, reply)) = rest.split_once(": ") {
                return Some(self.reply_from_notice(tag, reply));
            }
        }
        let tag = text.trim().strip_prefix(RESUME)?;
        if !usable_id(tag) { return None; }
        // Prefer the exact observed session. If the feed rotated, the existing
        // resume resolver can still disambiguate a tag in the saved transcripts.
        let ids: std::collections::HashSet<_> = self.assistant.events().into_iter()
            .map(|e| e.session_id).filter(|id| usable_id(id) && notice_tag(id) == tag).collect();
        if ids.len() > 1 { return Some("Hay varias sesiones con esa referencia. Copia el id completo de World.".into()); }
        let id = match ids.into_iter().next() {
            Some(id) => id,
            None if uuid::Uuid::parse_str(read_progress::bare_session_id(tag)).is_ok()
                || tag.len() == 8 && tag.bytes().all(|c| c.is_ascii_hexdigit()) => tag.to_owned(),
            None => return None, // e.g. «la sesión anterior»
        };
        let call = Call { tool: resume::TOOL.into(), args: serde_json::json!({"session": id}) };
        Some(match self.run_tool_recorded(&call, 12_000, None) {
            ToolOutcome::Ask(question) => question,
            ToolOutcome::Result(reply) => super::refusal::why(&reply).unwrap_or(&reply).to_owned(),
        })
    }

    fn reply_from_notice(&self, tag: &str, reply: &str) -> String {
        let reply = reply.trim().to_owned();
        if !usable_id(tag) || reply.is_empty() || reply.chars().count() > super::protocol::SUGGESTION_CHARS
            || super::protocol::suggested(std::slice::from_ref(&reply)) != [reply.clone()] {
            return "No pude validar esa respuesta. Revísala y vuelve a escribirla.".into();
        }
        let mut events = self.assistant.events();
        events.sort_by_key(|e| e.ts);
        let ids: std::collections::HashSet<_> = events.iter()
            .filter(|e| root(e) && usable_id(&e.session_id) && reply_tag(&e.session_id) == tag)
            .map(|e| e.session_id.clone()).collect();
        if ids.len() != 1 { return "La sesión ya no se puede identificar con seguridad. Copia la respuesta en su terminal.".into(); }
        let id = ids.into_iter().next().unwrap();
        if self.hidden_session_ids().contains(read_progress::bare_session_id(&id)) {
            return "Esa sesión está oculta y no enviaré la respuesta.".into();
        }
        let Some(host) = self.assistant.terminals() else {
            return "No hay una terminal alojada para esa sesión. Copia la respuesta en la terminal original.".into();
        };
        let Ok(terminals) = host.list() else { return "No pude verificar la terminal; no envié nada.".into(); };
        let mut matches = terminals.iter().filter(|t| t.alive && awaiting::runs(t, &id));
        let Some(terminal) = matches.next() else {
            return "La sesión ya no tiene una terminal activa asociada. Copia la respuesta en su terminal original.".into();
        };
        if matches.next().is_some() { return "Hay más de una terminal asociada; no envié nada.".into(); }
        let own: Vec<_> = events.iter().filter(|e| root(e) && e.session_id == id).collect();
        let row = assistant::session_rows(&events).into_iter().find(|row| row.id == id);
        let screen = host.screen(&terminal.id).ok();
        if row.is_none_or(|row| row.spawned || row.parent.is_some()
            || crate::collector::now_ms().saturating_sub(row.last_ts) > LIVE_WINDOW_MS
            || !questions::still_current(&own, row.state, screen.as_deref())) {
            return "La pregunta ya no está pendiente en esa terminal. No envié nada.".into();
        }
        let call = Call { tool: "message_agent".into(), args: serde_json::json!({"target": format!("t-{}", terminal.id), "text": reply}) };
        match self.message_agent_with(&call, true) {
            ToolOutcome::Ask(question) => question,
            ToolOutcome::Result(reply) => super::refusal::why(&reply).unwrap_or(&reply).to_owned(),
        }
    }
}

#[cfg(test)]
mod dialog_notice_tests {
    use super::*;
    use crate::terminal::protocol::SessionInfo;

    #[test]
    fn pty_permission_dialog_notice_includes_chat_approve_and_deny_commands() {
        let host = SessionInfo {
            id: "ag1".into(),
            program: "agy".into(),
            title: "compile".into(),
            cwd: "C:\\work\\app".into(),
            linked_session_id: None,
            started_ms: 100,
            alive: true,
            exit_code: None,
            idle_ms: Some(10_000),
            agents: vec![],
        };
        let screen: Vec<String> = include_str!("../../tests/fixtures/pty_wait/agy-approval.txt")
            .lines().map(str::to_owned).collect();
        let wait = super::super::live_wait::Signal::for_test(&host, &screen);
        let text = dialog_notice(&wait);
        assert!(text.contains("t-ag1") && text.contains("permiso") && text.contains("heurística PTY"), "{text}");
        assert!(text.contains("/approve t-ag1") && text.contains("/deny t-ag1"), "{text}");
    }
}
