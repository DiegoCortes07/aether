//! Chronological thread of one session (T8c; S4, S13): the events of the selected session in `ts` order, grouped
//! into turns with the desktop's boundaries, one line per event.
//!
//! Turn rule, a port of `feedGroups` (ui/app.js:648-689) restricted to one session: a stream is the pair
//! agent + `skey` (:284-285: source, session, and the Claude actor id without its `agent-` prefix, :283; Gentle
//! Shell and Antigravity children have no actor part). Within a stream an item joins the open turn unless there is
//! none, it is closed, or the item is a prompt (:657-662); `turn.end` closes the turn (:670); an `error` only marks
//! it (:671). Which events are items follows `updateFeed` (:454-532): `session.start`, `session.end`, `model.call`
//! and a message without text, detail and tool are not items, so they open nothing and are not listed. A
//! `tool.end`/`subagent.end` whose start is known updates the start's item (:488-499): it is listed in the start's
//! turn and never opens a turn; an unmatched one is its own item (:508-512). A finished sub-agent also closes the
//! sub-agent's own turn (:504-507). Turns are listed in the order they were opened (the desktop's `groups` order).
//!
//! Decisions, in the open:
//! * Sub-agents. A Claude sub-agent shares its parent's session id, so its events are in this thread, in turns of
//!   their own labelled with the actor. A Gentle Shell / Antigravity child has its own session id and its own
//!   radar row; its events are NOT merged into the parent's thread (the desktop nests them as separate cards).
//! * Text. The desktop shows `text` of prompts and messages when text capture is on. The terminal never shows
//!   `text`: it cannot know the user's consent for this surface, and `detail` (already filtered, never prompt
//!   text, model.rs) is what every line carries. A prompt therefore reads just «prompt».
//! * Time. `HH:MM:SS` local like `fmtTime` (ui/app.js:35-38), with the UTC offset of now (no per-date DST).
//! * Length. `fit` shows the last lines that fit, newest at the bottom; there is no scrolling in this unit.
use super::radar::{clean, local};
use super::theme::{self, Identity};
use crate::model::{Agent, AgentEvent, Kind, Status};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

#[cfg(test)]
mod tests;

const MAX_TOOL: usize = 60;
const MAX_DETAIL: usize = 160;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Item {
    pub(super) ts: u64,
    pub(super) line: String,
    /// Byte range of the tool name inside `line`, for the styled render.
    tool: Option<Range<usize>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Turn {
    pub(super) start: u64,
    pub(super) actor: Option<String>,
    pub(super) items: Vec<Item>,
    closed: bool,
    /// UTC offset used for the header clock.
    offset_min: i32,
}

/// `hasChildSessions` (ui/app.js:282).
fn has_child_sessions(source: Option<&str>) -> bool {
    matches!(source, Some("gentle-shell" | "Antigravity CLI"))
}

/// The actor part of `skey`, with `actor_id` overridable (a finished sub-agent's call id is its actor id).
type Stream = (Agent, String, String);

fn stream(e: &AgentEvent, actor_id: Option<&str>) -> Stream {
    let part = if has_child_sessions(e.source.as_deref()) {
        String::new()
    } else if let Some(id) = actor_id.filter(|id| !id.is_empty()) {
        id.strip_prefix("agent-").unwrap_or(id).to_string()
    } else if e.actor.is_some() {
        format!("unknown:{}", e.id)
    } else {
        String::new()
    };
    (e.agent, e.source.clone().unwrap_or_default(), part)
}

/// The fixed Spanish word of an event kind that is a feed item on the desktop; `None` for the others.
fn kind_word(kind: Kind) -> Option<&'static str> {
    Some(match kind {
        Kind::Prompt => "prompt",
        Kind::Message => "mensaje",
        Kind::Observation => "observación",
        Kind::ToolStart => "herramienta",
        Kind::ToolEnd => "herramienta fin",
        Kind::SubagentStart => "subagente",
        Kind::SubagentEnd => "subagente fin",
        Kind::PermissionRequest => "permiso",
        Kind::TurnEnd => "fin de turno",
        Kind::Error => "error",
        Kind::SessionStart | Kind::SessionEnd | Kind::ModelCall => return None,
    })
}

fn present(text: &Option<String>) -> bool {
    text.as_deref().is_some_and(|t| !t.is_empty())
}

fn clock(ts: u64, offset_min: i32) -> String {
    local(ts, offset_min)[11..].to_string()
}

fn item_line(e: &AgentEvent, word: &str, offset_min: i32) -> (String, Option<Range<usize>>) {
    let failed = e.status == Some(Status::Error) && matches!(e.kind, Kind::ToolEnd | Kind::SubagentEnd);
    let marked = e.kind == Kind::Error || failed;
    let mut line = format!("{}{} {word}", if marked { "! " } else { "  " }, clock(e.ts, offset_min));
    let mut tool_at = None;
    if let Some(tool) = e.tool.as_deref().map(|t| clean(t, MAX_TOOL)).filter(|t| !t.is_empty()) {
        line.push(' ');
        tool_at = Some(line.len()..line.len() + tool.len());
        line.push_str(&tool);
    }
    if let Some(detail) = e.detail.as_deref().map(|d| clean(d, MAX_DETAIL)).filter(|d| !d.is_empty()) {
        line.push(' ');
        line.push_str(&detail);
    }
    if failed {
        line.push_str(" falló");
    }
    (line, tool_at)
}

fn item(e: &AgentEvent, word: &str, offset_min: i32) -> Item {
    let (line, tool) = item_line(e, word, offset_min);
    Item { ts: e.ts, line, tool }
}

/// The turns of `session`, in the order they opened, each with its items in `ts` order.
pub(super) fn thread(events: &[AgentEvent], session: &str, offset_min: i32) -> Vec<Turn> {
    let mut mine: Vec<&AgentEvent> = events.iter().filter(|e| e.session_id == session).collect();
    mine.sort_by_key(|e| e.ts); // stable, like the desktop's merge sort
    let mut turns: Vec<Turn> = Vec::new();
    let mut open_by: HashMap<Stream, usize> = HashMap::new();
    let mut open_calls: HashMap<&str, usize> = HashMap::new();
    let mut seen: HashSet<Stream> = HashSet::new();
    // `cur` of feedGroups for an item of `key`: the stream's open turn, or a new one.
    let place = |turns: &mut Vec<Turn>, open_by: &mut HashMap<Stream, usize>, key: Stream, e: &AgentEvent, new_turn: bool| -> usize {
        let idx = match open_by.get(&key) {
            Some(&i) if !turns[i].closed && !new_turn => i,
            _ => {
                turns.push(Turn { start: e.ts, actor: None, items: Vec::new(), closed: false, offset_min });
                open_by.insert(key, turns.len() - 1);
                turns.len() - 1
            }
        };
        if let Some(actor) = e.actor.as_deref() {
            let turn = &mut turns[idx];
            if turn.actor.is_none() || turn.actor.as_deref() == Some("subagent") {
                turn.actor = Some(actor.to_string());
            }
        }
        idx
    };
    for e in mine {
        let Some(word) = kind_word(e.kind) else { continue };
        if e.kind == Kind::Message && !present(&e.text) && !present(&e.detail) && !present(&e.tool) {
            continue;
        }
        let call = e.call_id.as_deref().filter(|c| !c.is_empty());
        if matches!(e.kind, Kind::ToolEnd | Kind::SubagentEnd) {
            if let Some(i) = call.and_then(|c| open_calls.remove(c)) {
                turns[i].items.push(item(e, word, offset_min));
                if e.kind == Kind::SubagentEnd && !has_child_sessions(e.source.as_deref()) {
                    let sub = stream(e, call);
                    if seen.contains(&sub) {
                        let idx = place(&mut turns, &mut open_by, sub, e, false);
                        turns[idx].closed = true;
                    }
                }
                continue;
            }
        }
        let key = stream(e, e.actor_id.as_deref());
        let idx = place(&mut turns, &mut open_by, key.clone(), e, e.kind == Kind::Prompt);
        seen.insert(key);
        turns[idx].items.push(item(e, word, offset_min));
        match e.kind {
            Kind::ToolStart | Kind::SubagentStart => {
                open_calls.insert(call.unwrap_or(e.id.as_str()), idx);
            }
            Kind::TurnEnd => turns[idx].closed = true,
            _ => {}
        }
    }
    for turn in &mut turns {
        turn.items.sort_by_key(|i| i.ts);
    }
    turns
}

/// A header per turn (`── turno HH:MM:SS`, plus ` · <actor>` for a sub-agent) and its item lines.
pub(super) fn lines(turns: &[Turn]) -> Vec<String> {
    let mut out = Vec::new();
    for turn in turns.iter().filter(|t| !t.items.is_empty()) {
        let actor = turn.actor.as_deref().map(|a| clean(a, MAX_TOOL)).filter(|a| !a.is_empty());
        out.push(format!("── turno {}{}", clock(turn.start, turn.offset_min), actor.map(|a| format!(" · {a}")).unwrap_or_default()));
        out.extend(turn.items.iter().map(|i| i.line.clone()));
    }
    out
}

/// `lines()` as drawn (S19), same text: the turn header in DarkGray with the actor in the session's mascot colour
/// (`who`, the identity of the session this thread belongs to: a sub-agent actor wears its session's colour), each
/// item's `HH:MM:SS` in DarkGray, tool names in Magenta, and the failure marker `!` in bold Red.
pub(super) fn styled_lines(turns: &[Turn], who: Identity) -> Vec<Line<'static>> {
    let time = Style::new().fg(theme::TIME);
    let mut out = Vec::new();
    for turn in turns.iter().filter(|t| !t.items.is_empty()) {
        let actor = turn.actor.as_deref().map(|a| clean(a, MAX_TOOL)).filter(|a| !a.is_empty());
        let mut header = vec![Span::styled(format!("── turno {}", clock(turn.start, turn.offset_min)), time)];
        if let Some(actor) = actor {
            header.push(Span::styled(" · ", time));
            header.push(Span::styled(actor, Style::new().fg(who.color).add_modifier(Modifier::BOLD)));
        }
        out.push(Line::from(header));
        for item in &turn.items {
            // `line` is the 2-char marker, the 8-char clock, then the rest (see `item_line`).
            let (marker, rest) = item.line.split_at(2);
            let (clock, rest) = rest.split_at(8);
            let marker_style = if marker == "! " { Style::new().fg(ratatui::style::Color::Red).add_modifier(Modifier::BOLD) } else { Style::new() };
            let mut spans = vec![Span::styled(marker.to_owned(), marker_style), Span::styled(clock.to_owned(), time)];
            match &item.tool {
                Some(at) => {
                    let (from, to) = (at.start - 10, at.end - 10);
                    spans.push(Span::raw(rest[..from].to_owned()));
                    spans.push(Span::styled(rest[from..to].to_owned(), Style::new().fg(theme::TOOL)));
                    spans.push(Span::raw(rest[to..].to_owned()));
                }
                None => spans.push(Span::raw(rest.to_owned())),
            }
            out.push(Line::from(spans));
        }
    }
    out
}

/// The last `height` lines: the newest stay at the bottom.
pub(super) fn tail<T>(lines: &[T], height: usize) -> &[T] {
    &lines[lines.len().saturating_sub(height)..]
}
