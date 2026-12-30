//! Durable, user-directed purposes. These are context, never grants of authority.
mod language;
pub(in crate::aether) mod evidence;
mod select;
mod describe;
mod update;
mod read;
mod record;
pub(in crate::aether) mod followup;
pub(in crate::aether) mod conflicts;
pub(crate) mod triage;
pub(super) use read::TOOL;
pub(super) use record::RECORD_TOOL;
pub(super) use evidence::IntegrationCache;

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
    pub(super) project: Option<String>,
    pub(super) revised: bool,
}

impl Frame {
    fn local(answer: impl Into<String>) -> Self { Self { reply: Some(answer.into()), ..Self::default() } }

    fn selected(item: &Purpose, now: u64) -> Self {
        Self::selected_with_inbox(item, &[], now)
    }

    fn selected_with_inbox(item: &Purpose, deferred: &[String], now: u64) -> Self {
        Self {
            context: describe::index_with_inbox(&[item], false, deferred, now),
            project: item.project.clone(),
            ..Self::default()
        }
    }
}

/// Apply the existing redactor to the entire input before any clipping. Keep
/// sensitive exchanges in their original channel, not in derived memory.
fn safe_text(text: &str) -> bool {
    !text.chars().any(|c| c.is_control() && !c.is_whitespace())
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
        // An explicit un-pointed overview ("¿cómo vamos?", "¿qué novedades?") widens read scope
        // across non-restricted goals even when the chat previously touched one project (`held`),
        // while keeping `restricted=1` purposes strictly isolated and honoring explicit `proyecto X`.
        let broad_overview = !pointed && !reject_ambiguous && (
            super::ambient::asks_fleet_overview(&q)
            || language::understand_with_rest(text).0.first().is_some_and(|c| c.kind == Intent::Overview)
        );
        let mut project = if broad_overview { None } else { held };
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
    /// Deterministic local execution handles ONLY explicit offline controls
    /// (privacy, forget, mute/unmute, project-only, cancel/done/pause, explicit
    /// wait). General capture and updates go through `purpose_record`.
    pub(super) fn purpose_turn(&self, text: &str, selected: Option<&str>, saved: bool, visual: bool) -> Frame {
        use Intent::*;
        if text.len() > 2048 || !safe_text(text) { return Frame::default(); }
        let (clauses, has_non_control) = language::understand_with_rest(text);
        let kind = clauses.first().map(|c| c.kind);
        let privacy = matches!(kind, Some(OptOut | OptIn));
        let control = clauses.iter().any(|c| c.kind.is_control());
        let unavailable = || if control {
            Frame::local("No cambié la memoria. Este control necesita una conversación guardada, no privada y con un ámbito inequívoco.")
        } else { Frame::default() };
        if !saved { return unavailable(); }
        let (Some(scope), Some(db), Some(turn)) = (self.purpose_scope(text, kind == Some(ProjectOnly)), self.assistant.memory(),
            *self.current_turn_id.lock().unwrap()) else { return unavailable() };
        if self.read_only_host() && control { return Frame::local("No cambié la memoria: es un servicio de solo lectura."); }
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
        let fleet_overview = super::ambient::asks_fleet_overview(&fold(text));
        // Questions do not update the goal or turn into local canned answers.
        // The model can also browse records beyond this small relevance pass.
        let query = matches!(kind, Some(Overview | Recall | Source));
        if query || (ids.len() > 1 && !control) {
            let mut relevant = if !ids.is_empty() { ids }
                else if kind == Some(Overview) { select::pending(&book) }
                else { select::focus(&book).into_iter().collect() };
            if kind == Some(Overview) && relevant.is_empty() {
                return Frame::default();
            }
            relevant.sort_by_key(|&i| {
                let p = &book.items[i];
                (select::paused(p, now), p.get("signal").is_none(), std::cmp::Reverse(p.touched))
            });
            let shown = relevant.iter().take(3).map(|&i| book.items[i].id).collect::<Vec<_>>();
            self.thread.portable.saw_purposes(&shown);
            let project = if kind == Some(Overview) {
                scope.project.clone()
            } else {
                scope.project.clone().or_else(|| {
                    let mut projs = relevant.iter().filter_map(|&i| book.items[i].project.as_deref());
                    let first = projs.next()?;
                    projs.all(|p| p == first).then(|| first.to_owned())
                })
            };
            let deferred = followup::deferred_inbox_lines(&db, &scope.family, &book);
            return Frame { context: describe::query_with_inbox(&book, &relevant, &deferred, now), project, ..Frame::default() };
        }
        if control && !visual && !self.read_only_host() {
            return Frame::change(self, &db, &scope, &mut book, &clauses, has_non_control, turn, now, selected)
                .unwrap_or_else(Frame::local);
        }
        let chosen = match ids.as_slice() {
            [i] => Some(*i),
            [] if select::followup(text) => select::focus(&book),
            _ => None,
        };
        if let Some(index) = chosen {
            let item = &book.items[index];
            let deferred = followup::deferred_inbox_lines(&db, &scope.family, &book);
            let mut frame = Frame::selected_with_inbox(item, &deferred, now);
            self.thread.portable.saw_purposes(&[item.id]);
            if let Some(link) = item.get("wait").and_then(|body| serde_json::from_str::<Link>(body).ok()) {
                let events = self.assistant.events_arc();
                frame.anchor = Probe::new(self, &events, now).session(&link);
            }
            return frame;
        }
        // On fleet Overview or Turn 1 of a new saved conversation with >= 1 open purpose,
        // emit a compact <= 3-line `<purpose_index>` even when phrasing misses keywords.
        // Skip unsolicited injection on explicit web queries so local purpose titles never taint web_search/web_fetch.
        let is_web_turn = super::research::is_explicit_web_turn(text) || super::research::explicit_web_request(text);
        let is_first_turn = db.conversation_turns(&scope.chat, 2).len() <= 1;
        if !is_web_turn && (fleet_overview || is_first_turn) {
            let mut pending = select::pending(&book);
            if !pending.is_empty() {
                pending.sort_by_key(|&i| {
                    let p = &book.items[i];
                    (select::paused(p, now), p.get("signal").is_none(), std::cmp::Reverse(p.touched))
                });
                let shown = pending.iter().take(3).map(|&i| book.items[i].id).collect::<Vec<_>>();
                self.thread.portable.saw_purposes(&shown);
                let items: Vec<&Purpose> = pending.iter().filter_map(|&i| book.items.get(i)).collect();
                let more = book.more || pending.len() > 3;
                let deferred = followup::deferred_inbox_lines(&db, &scope.family, &book);
                return Frame {
                    context: describe::index_with_inbox(&items, more, &deferred, now),
                    project: scope.project.clone(),
                    ..Frame::default()
                };
            }
        }
        Frame::default()
    }
}
