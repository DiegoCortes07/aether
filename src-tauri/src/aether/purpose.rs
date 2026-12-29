//! Durable, user-directed purposes. These are context, never grants of authority.
mod language;
mod evidence;
mod select;
mod describe;
mod update;
mod read;
pub(super) use read::TOOL;

use super::Aether;
use super::context::work_state::fold;
use crate::model::AgentEvent;
use crate::persistence::purposes::{Book, Purpose, Scope};
use evidence::{Link, Probe, Resolution};
use language::Intent;
use crate::{assistant, persistence::Memory};

/// A bare product name never overrides an ambiguous session, even when
/// the user happens to have one of them selected in Radar.
pub(super) fn named_session(aether: &Aether, events: &[AgentEvent], text: &str, now: u64) -> Option<String> {
    match Probe::new(aether, events, now).resolve(text, None) {
        Resolution::Bound(Link::Session { id, .. }) => Some(id),
        _ => None,
    }
}


/// Separate from the code target, selected session, pending action and model
/// options. This is evidence for one normal chat turn, never a tool argument.
#[derive(Default)]
pub(super) struct Frame {
    pub(super) reply: Option<String>,
    pub(super) context: String,
    pub(super) anchor: Option<String>,
    pub(super) revised: bool,
    capture: Option<(Scope, i64, i64)>,
}

impl Frame {
    fn local(answer: impl Into<String>) -> Self { Self { reply: Some(answer.into()), ..Self::default() } }

    fn selected(scope: &Scope, item: &Purpose, turn: i64, now: u64) -> Self {
        Self {
            context: describe::index(&[item], false, now),
            capture: (!item.title.is_empty() && !select::closed(item) && !select::paused(item, now))
                .then(|| (scope.clone(), item.id, turn)),
            ..Self::default()
        }
    }

    pub(super) fn record_claims(&self, db: &Memory, answer: &str) {
        let Some((scope, id, turn)) = &self.capture else { return };
        let Ok(Some(book)) = db.purpose_book(scope) else { return };
        let Some(mut item) = book.items.into_iter().find(|item| item.id == *id) else { return };
        let now = crate::collector::now_ms();
        if !select::closed(&item) && !select::paused(&item, now) && update::claims(&mut item, *turn, now, answer) {
            let _ = db.observe_purpose(scope, &item, None);
        }
    }
}

/// Apply the existing redactor to the entire input before any clipping. Keep
/// sensitive exchanges in their original channel, not in derived memory.
fn safe_text(text: &str) -> bool {
    let q = fold(text);
    !text.chars().any(|c| c.is_control() && !c.is_whitespace())
        && !["contrasena", "password", "clave privada", "private key", "api key", "api_key", "bearer ",
             "token=", "secret=", "credencial", "codigo de acceso"].iter().any(|word| q.contains(word))
        && assistant::redact(text) == text
}

impl Aether {
    /// Only explicit project language or an already-bound destination can
    /// establish scope. An ambient Radar cursor or sole worktree cannot.
    fn purpose_scope(&self, text: &str, reject_ambiguous: bool) -> Option<Scope> {
        let bound = self.conversation.lock().unwrap().clone()?;
        let key = Some(&bound.current);
        if !self.thread.turns(key).is_empty() || !self.thread.volatile_memory(key).is_empty() { return None; }
        let held = self.thread.destination(key).map(|d| assistant::norm(&d.worktree.to_string_lossy()));
        let q = fold(text).replace('\\', "/");
        let pointed = q.contains("proyecto ") || q.contains("repo ") || q.contains('/');
        let mut project = held;
        if pointed {
            let names = |folder: &str| {
                let base = fold(assistant::base_name(folder));
                !base.is_empty() && (["proyecto ", "repo "].iter().any(|prefix| {
                    q.match_indices(prefix).any(|(at, _)| {
                        q[at + prefix.len()..].strip_prefix(&base)
                            .is_some_and(|tail| !tail.chars().next().is_some_and(|c| c.is_alphanumeric() || matches!(c, '-' | '_')))
                    })
                }) || q.split_whitespace().any(|part| part.trim_matches(['.', ',', '?', ';']) == fold(&assistant::norm(folder))))
            };
            let roots = self.roots();
            let events = self.assistant.events_arc();
            let hits: std::collections::BTreeSet<_> = roots.iter().map(String::as_str)
                .chain(events.iter().filter_map(|e| e.project.as_deref()))
                .filter(|folder| names(folder) && !self.assistant.internal_folder(folder))
                .map(assistant::norm).collect();
            if hits.len() > 1 {
                if reject_ambiguous { return None; }
                project = None;
            } else if let Some(found) = hits.into_iter().next() {
                project = Some(found);
            }
        }
        let overview = project.is_none();
        Some(Scope { family: bound.family, chat: bound.current, project, overview })
    }

    /// Expose read-only `purpose_read` access on every saved, non-private,
    /// non-excluded turn (including voice, saved images, long prompts, option
    /// replies, and technical prose mentioning words like "password"/"token").
    pub(super) fn offer_purpose_read_scope(&self, text: &str, saved: bool) {
        if !saved { return; }
        let (Some(scope), Some(db), Some(turn)) = (
            self.purpose_scope(text, false),
            self.assistant.memory(),
            *self.current_turn_id.lock().unwrap(),
        ) else { return };
        if db.purposes_excluded(&scope.chat) { return; }
        self.thread.portable.offer_purposes(&scope, turn);
    }

    /// Only called for a complete, independent, typed human turn. Never for a
    /// dispatch, copied answer, approval, automatic wake, image, voice or plan.
    pub(super) fn purpose_turn(&self, text: &str, selected: Option<&str>, saved: bool, visual: bool) -> Frame {
        use Intent::*;
        if text.len() > 2048 || !safe_text(text) { return Frame::default(); }
        let clauses = language::understand(text);
        let kind = clauses.first().map(|c| c.kind);
        let privacy = matches!(kind, Some(OptOut | OptIn));
        let control = matches!(kind, Some(OptOut | OptIn | ForgetGoal | ForgetDecision | Correct | ProjectOnly | Mute | Unmute));
        let unavailable = || if control {
            Frame::local("No cambié la memoria. Este control necesita una conversación guardada, no privada y con un ámbito inequívoco.")
        } else { Frame::default() };
        if !saved { return unavailable(); }
        let (Some(scope), Some(db), Some(turn)) = (self.purpose_scope(text, kind == Some(ProjectOnly)), self.assistant.memory(),
            *self.current_turn_id.lock().unwrap()) else { return unavailable() };
        if self.plan_mode() && control { return Frame::local("No cambié la memoria: el modo plan es de solo lectura."); }
        if privacy {
            let exclude = kind == Some(OptOut);
            if db.exclude_purposes(&scope, turn, exclude).is_err() { return Frame::local(update::FAILURE); }
            self.thread.leases.invalidate();
            self.thread.portable.clear(Some(&scope.chat));
            self.thread.portable.clear_purposes();
            *self.chat_images.lock().unwrap() = None;
            return Frame::local(if exclude {
                "Excluí esta conversación de la continuidad futura y retiré sus objetivos y avisos. No borré el historial."
            } else { "La continuidad vuelve a estar activa para mensajes nuevos. No recuperé datos retirados." });
        }
        let Ok(Some(mut book)) = db.purpose_book(&scope) else { return unavailable() };
        self.thread.portable.offer_purposes(&scope, turn);
        let now = crate::collector::now_ms();
        let ids = select::matches(&book, text, matches!(kind, Some(Recall | Source)));
        // Questions do not update the goal or turn into local canned answers.
        // The model can also browse records beyond this small relevance pass.
        let query = matches!(kind, Some(Overview | Recall | Source));
        if query || ids.len() > 1 && kind.is_none() {
            let mut relevant = if !ids.is_empty() { ids }
                else if kind == Some(Overview) { select::pending(&book) }
                else { select::focus(&book).into_iter().collect() };
            relevant.sort_by_key(|&i| {
                let p = &book.items[i];
                (select::paused(p, now), p.get("signal").is_none(), std::cmp::Reverse(p.touched))
            });
            let shown = relevant.iter().take(3).map(|&i| book.items[i].id).collect::<Vec<_>>();
            self.thread.portable.saw_purposes(&shown);
            return Frame { context: describe::query(&book, &relevant, now), ..Frame::default() };
        }
        if kind.is_some() && !visual && !self.plan_mode() {
            return Frame::change(self, &db, &scope, &mut book, &clauses, turn, now, selected)
                .unwrap_or_else(Frame::local);
        }
        let chosen = match ids.as_slice() {
            [i] => Some(*i),
            [] if select::followup(text) => select::focus(&book),
            _ => None,
        };
        let Some(index) = chosen else { return Frame::default() };
        let item = &book.items[index];
        let mut frame = Frame::selected(&scope, item, turn, now);
        self.thread.portable.saw_purposes(&[item.id]);
        if visual || self.plan_mode() || text.contains(['?', '¿']) { frame.capture = None; }
        if let Some(link) = item.get("wait").and_then(|body| serde_json::from_str::<Link>(body).ok()) {
            let events = self.assistant.events_arc();
            frame.anchor = Probe::new(self, &events, now).session(&link);
        }
        frame
    }
}
