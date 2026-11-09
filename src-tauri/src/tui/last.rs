//! The last thing an agent said (S22): from the events the session already mirrored, the newest `Kind::Message` with text of
//! the selected row, cleaned for the terminal and shaped for the detail panel. Pure: no read, no request, no clock.
//!
//! Which row an event belongs to. A radar row is one `session_id` (`assistant::session_rows`, assistant.rs:632), so a
//! row is matched by its session id, plus one rule for the sub-agents that share a session id:
//! * Claude (and any source without child sessions): a sub-agent's events carry `actor`/`actor_id` and the SAME
//!   session id as its parent, and have no row of their own. The root row keeps only the events with no actor, so it
//!   never shows what its sub-agents said.
//! * Gentle Shell and Antigravity (`has_child_sessions`, as in ui/app.js:282): a child has its own session id and its
//!   own row, and `parent_session_id` links it up. Its row matches by that id alone (its events may carry an actor), and
//!   the parent, matching by its own id, never sees the child's messages.
//!
//! The scan runs backwards over the mirrored order and stops at the first event with text: cost is the distance to the
//! newest message, not the history, and the caller runs it for the selected row alone, only when the board rebuilds. A
//! session that never said anything (or whose text was not captured) is a full scan, once per rebuild.
//!
//! Text is cleaned by `sanitize` before anything else sees it: escape sequences and control characters never reach the
//! terminal, and a very long message keeps its end (the newest words), `MAX_CHARS`.
use super::radar::age_text;
use crate::model::{AgentEvent, Kind};
use ratatui::text::Line;

#[cfg(test)]
mod tests;

/// Most characters of a message kept; the end is kept, the beginning dropped.
pub(super) const MAX_CHARS: usize = 4000;
const NOT_CAPTURED: &str = "el texto no se capturó";
const NOTHING_YET: &str = "sin mensajes del agente todavía";

/// The newest message of a row. `text` is sanitized; `None` when the event had none (text capture is off).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Last {
    pub(super) ts: u64,
    pub(super) actor: Option<String>,
    pub(super) text: Option<String>,
}

/// What the detail draws under the facts: the separator row, the body, and whether the body is a placeholder (dim).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Shown {
    pub(super) head: String,
    pub(super) body: String,
    pub(super) placeholder: bool,
}

/// `hasChildSessions` (ui/app.js:282).
fn has_child_sessions(source: Option<&str>) -> bool {
    matches!(source, Some("gentle-shell" | "Antigravity CLI"))
}

/// Whether `e` is the row's own event (see the module doc).
fn belongs(e: &AgentEvent, session: &str) -> bool {
    e.session_id == session && (has_child_sessions(e.source.as_deref()) || (e.actor.is_none() && e.actor_id.is_none()))
}

/// The newest message with text of `session`'s row (the last in the mirrored order, which is arrival order). With none, the newest message without text (capture off), if any.
pub(super) fn find(events: &[AgentEvent], session: &str) -> Option<Last> {
    let mut textless = None;
    for e in events.iter().rev().filter(|e| e.kind == Kind::Message && belongs(e, session)) {
        let text = e.text.as_deref().map(sanitize).filter(|t| !t.is_empty());
        match text {
            Some(text) => return Some(Last { ts: e.ts, actor: e.actor.clone(), text: Some(text) }),
            None if textless.is_none() => textless = Some(Last { ts: e.ts, actor: e.actor.clone(), text: None }),
            None => {}
        }
    }
    textless
}

/// Escape sequences dropped (CSI `ESC [ … final`, string sequences `ESC ] … BEL|ESC \` and the like, other `ESC` pairs), then
/// every control character except `\n` dropped (a tab becomes a space), at most `MAX_CHARS` characters kept (the end).
pub(super) fn sanitize(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(MAX_CHARS * 4));
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.next() {
                Some('[') => {
                    for c in chars.by_ref() {
                        if ('\x40'..='\x7e').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']' | 'P' | 'X' | '^' | '_') => {
                    while let Some(c) = chars.next() {
                        if c == '\x07' || (c == '\x1b' && chars.next_if_eq(&char::from(92u8)).is_some()) {
                            break;
                        }
                    }
                }
                Some(c) if ('\x20'..='\x2f').contains(&c) => {
                    while chars.next_if(|c| ('\x20'..='\x2f').contains(c)).is_some() {}
                    chars.next();
                }
                _ => {}
            },
            '\n' => out.push('\n'),
            '\t' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    let total = out.chars().count();
    let kept = if total > MAX_CHARS { out.chars().skip(total - MAX_CHARS).collect() } else { out };
    kept.trim().to_owned()
}

/// The separator and the body: `── último mensaje · hace N min ──` (the radar's age words; with a sub-agent's actor before
/// the age), then the text, or a fixed sentence when there is no message or its text was not captured.
pub(super) fn shown(last: Option<&Last>, now: u64) -> Shown {
    let Some(last) = last else {
        return Shown { head: "── último mensaje ──".into(), body: NOTHING_YET.into(), placeholder: true };
    };
    let actor = last.actor.as_deref().map(|a| super::radar::clean(a, 40)).filter(|a| !a.is_empty()).map(|a| format!("{a} · ")).unwrap_or_default();
    let head = format!("── último mensaje · {actor}hace {} ──", age_text(now.saturating_sub(last.ts)));
    match &last.text {
        Some(text) => Shown { head, body: text.clone(), placeholder: false },
        None => Shown { head, body: NOT_CAPTURED.into(), placeholder: true },
    }
}

fn cells(c: char) -> usize {
    Line::from(c.to_string()).width()
}

/// `text` as rows of at most `width` display cells: newlines kept (blank lines too), breaks at spaces when there is one to
/// break at, words longer than a row split. A glyph wider than `width` is dropped. Nothing for an empty text or no room.
pub(super) fn wrap(text: &str, width: usize) -> Vec<String> {
    if width == 0 || text.is_empty() {
        return Vec::new();
    }
    let mut rows = Vec::new();
    for line in text.split('\n') {
        let (mut cur, mut used, mut space) = (String::new(), 0, None);
        for c in line.chars() {
            let w = cells(c);
            if w > width {
                continue;
            }
            if c == ' ' && used + w > width {
                // The space itself does not fit: the row ends here and the space is not carried over.
                rows.push(std::mem::take(&mut cur));
                (used, space) = (0, None);
                continue;
            }
            if used + w > width {
                match space.take() {
                    Some(at) => {
                        let rest = cur[at + 1..].to_owned();
                        rows.push(cur[..at].trim_end().to_owned());
                        used = rest.chars().map(cells).sum();
                        cur = rest;
                    }
                    None => {
                        rows.push(std::mem::take(&mut cur));
                        used = 0;
                    }
                }
            }
            if c == ' ' && cur.is_empty() {
                continue;
            }
            if c == ' ' {
                space = Some(cur.len());
            }
            cur.push(c);
            used += w;
        }
        rows.push(cur.trim_end().to_owned());
    }
    rows
}
