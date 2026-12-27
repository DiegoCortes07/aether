//! The last thing an agent said (S22): from the events the session already mirrored, the newest `Kind::Message` with text of
//! the selected row, cleaned for the terminal and shaped for the detail panel. Pure: no read, no request, no clock.
//!
//! Which row an event belongs to. A radar row is one `session_id` (`assistant::session_rows`, assistant.rs:632), so a
//! row is matched by its session id, plus one rule for the sub-agents that share a session id:
//! * Claude (and any source without child sessions): a sub-agent's events carry `actor`/`actor_id` and the SAME
//!   session id as its parent, and have no row of their own. The root row keeps only the events with no actor, so it
//!   never shows what its sub-agents said.
//! * Gentle Shell and Antigravity (`has_child_sessions`): a child has its own session id and its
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
use ratatui::text::Span;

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

/// What the Mensaje window draws: the age of the message (its head), the body, and whether the body is a placeholder (dim).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Shown {
    pub(super) head: String,
    pub(super) body: String,
    pub(super) placeholder: bool,
}

/// The sources whose sub-agents run in sessions of their own: Gentle Shell, Antigravity and OpenCode.
fn has_child_sessions(source: Option<&str>) -> bool {
    matches!(source, Some("gentle-shell" | "Antigravity CLI" | "OpenCode CLI"))
}

/// Whether `e` belongs to a row's own stream once its `session_id` already matched.
fn belongs_in_session(e: &AgentEvent) -> bool {
    has_child_sessions(e.source.as_deref()) || (e.actor.is_none() && e.actor_id.is_none())
}

/// Whether `e` is the row's own event (see the module doc).
fn belongs(e: &AgentEvent, session: &str) -> bool {
    e.session_id == session && belongs_in_session(e)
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

const NO_PROMPT: &str = "sin prompts observados";

/// The newest prompt `session`'s row received (odd/tasks/chat-envelope-direct-apis-spend-prompt.md S4), whoever sent
/// it: the user at the agent's own terminal, AETHER, or another program. A prompt is read from its start, so a very
/// long one keeps its beginning (`sanitize_head`). With no prompt that has text, the newest one without (not captured).
pub(super) fn find_prompt(events: &[AgentEvent], session: &str) -> Option<Last> {
    let mut textless = None;
    for e in events.iter().rev().filter(|e| e.kind == Kind::Prompt && belongs(e, session)) {
        let text = e.text.as_deref().or(e.detail.as_deref()).map(|t| sanitize_head(t, MAX_CHARS)).filter(|t| !t.is_empty());
        match text {
            Some(text) => return Some(Last { ts: e.ts, actor: None, text: Some(text) }),
            None if textless.is_none() => textless = Some(Last { ts: e.ts, actor: None, text: None }),
            None => {}
        }
    }
    textless
}

/// `shown` for a prompt: its age as the head and its text, or the fixed sentence that stands for it.
pub(super) fn shown_prompt(prompt: Option<&Last>, now: u64) -> Shown {
    match prompt {
        Some(prompt) => shown(Some(prompt), now),
        None => Shown { head: String::new(), body: NO_PROMPT.into(), placeholder: true },
    }
}

/// Escape sequences dropped (CSI `ESC [ … final`, string sequences `ESC ] … BEL|ESC \` and the like, other `ESC` pairs), then
/// every control character except `\n` dropped (a tab becomes a space), at most `MAX_CHARS` characters kept (the end).
pub(super) fn sanitize(text: &str) -> String {
    sanitize_bounded(text, MAX_CHARS)
}

/// Printable ASCII (plus `\n`) contains no escape sequences, tabs, control characters, or multibyte UTF-8,
/// so `TerminalText` preserves every byte verbatim and `chars().count() == len()`.
fn is_plain_ascii(text: &str) -> bool {
    text.bytes().all(|b| b == b'\n' || (0x20..=0x7e).contains(&b))
}

fn sanitize_cow(text: &str, max_chars: usize) -> std::borrow::Cow<'_, str> {
    if text.len() <= max_chars && is_plain_ascii(text) {
        return std::borrow::Cow::Borrowed(text.trim());
    }
    std::borrow::Cow::Owned(sanitize_bounded(text, max_chars))
}

/// The same cleaning for a message of the user's, which keeps its beginning instead: at most `max_chars` characters, then
/// a line that says how many more it had (fix-paste-and-terminal-keys: a long paste showed only its end, as if its start
/// had been lost). What is sent is the whole message; this is only what the chat draws.
pub(super) fn sanitize_head(text: &str, max_chars: usize) -> String {
    if text.len() <= max_chars && is_plain_ascii(text) {
        return text.trim().to_owned();
    }
    let mut cleaner = TerminalText::default();
    let mut out = String::with_capacity(text.len());
    out.extend(text.chars().filter_map(|c| cleaner.push(c)));
    let trimmed = out.trim();
    let total = trimmed.chars().count();
    if total <= max_chars {
        return if trimmed.len() == out.len() { out } else { trimmed.to_owned() };
    }
    let end = trimmed.char_indices().nth(max_chars).map_or(trimmed.len(), |(i, _)| i);
    format!("{}\n… +{} caracteres más", trimmed[..end].trim_end(), total - max_chars)
}

/// Same terminal cleaning, with an explicit bound for validated memory-save approval entries only.
pub(super) fn sanitize_bounded(text: &str, max_chars: usize) -> String {
    if text.len() <= max_chars && is_plain_ascii(text) {
        return text.trim().to_owned();
    }
    let mut out = String::with_capacity(text.len().min(max_chars * 4));
    let mut cleaner = TerminalText::default();
    let mut total = 0usize;
    for c in text.chars().filter_map(|c| cleaner.push(c)) {
        out.push(c);
        total += 1;
    }
    let slice = if total > max_chars {
        let start = out.char_indices().nth(total - max_chars).map_or(out.len(), |(i, _)| i);
        &out[start..]
    } else {
        out.as_str()
    };
    let trimmed = slice.trim();
    if trimmed.len() == out.len() { out } else { trimmed.to_owned() }
}

/// Terminal escape filtering stays in sync across streamed chunks, including a split OSC terminator.
#[derive(Debug, Default)]
enum TerminalText {
    #[default]
    Plain,
    Escape,
    Intermediate,
    Csi,
    String,
    StringEscape,
}

impl TerminalText {
    fn push(&mut self, c: char) -> Option<char> {
        use TerminalText::*;
        *self = match (&*self, c) {
            (Plain, '\x1b') => Escape,
            (Plain, '\t') => return Some(' '),
            (Plain, c) => return (c == '\n' || !c.is_control()).then_some(c),
            (Escape, '[') => Csi,
            (Escape, ']' | 'P' | 'X' | '^' | '_') => String,
            (Escape | Intermediate, '\x20'..='\x2f') => Intermediate,
            (Csi, '\x40'..='\x7e') | (String | StringEscape, '\x07') | (StringEscape, '\\') => Plain,
            (Csi, _) => Csi,
            (String | StringEscape, '\x1b') => StringEscape,
            (String | StringEscape, _) => String,
            _ => Plain,
        };
        None
    }
}

/// The assistant's default output byte allowance (2 MiB). Kept separate from the short radar/detail excerpts.
pub(super) const REPLY_BYTES: usize = 2 * 1024 * 1024;
pub(super) const REPLY_LIMIT_NOTICE: &str = "[Respuesta recortada: supera el límite de 2 MiB del historial del TUI.]";

/// Adds only new text to the live reply, without losing spacing or re-sanitizing the growing prefix.
#[derive(Debug, Default)]
pub(super) struct ReplyText {
    cleaner: TerminalText,
    clipped: bool,
}

impl ReplyText {
    pub(super) fn append(&mut self, out: &mut String, text: &str) {
        if self.clipped { return; }
        for c in text.chars().filter_map(|c| self.cleaner.push(c)) {
            if out.is_empty() && c.is_whitespace() { continue; }
            if out.len() + c.len_utf8() > REPLY_BYTES {
                out.truncate(out.trim_end().len());
                out.push('\n');
                out.push_str(REPLY_LIMIT_NOTICE);
                self.clipped = true;
                return;
            }
            out.push(c);
        }
    }
}

pub(super) fn sanitize_reply(text: &str) -> String {
    let mut clean = String::new();
    ReplyText::default().append(&mut clean, text);
    clean.truncate(clean.trim_end().len());
    clean
}

/// The head and the body: `hace N min` (the radar's age words; with a sub-agent's actor before the age), then the text,
/// or a fixed sentence when there is no message (no age either: the head is empty) or its text was not captured.
pub(super) fn shown(last: Option<&Last>, now: u64) -> Shown {
    let Some(last) = last else {
        return Shown { head: String::new(), body: NOTHING_YET.into(), placeholder: true };
    };
    let actor = last.actor.as_deref().map(|a| super::radar::clean(a, 40)).filter(|a| !a.is_empty()).map(|a| format!("{a} · ")).unwrap_or_default();
    let head = format!("{actor}hace {}", age_text(now.saturating_sub(last.ts)));
    match &last.text {
        Some(text) => Shown { head, body: text.clone(), placeholder: false },
        None => Shown { head, body: NOT_CAPTURED.into(), placeholder: true },
    }
}

/// The display cells of one character.
pub(super) fn cells(c: char) -> usize {
    if (' '..='~').contains(&c) {
        return 1;
    }
    if c == '\n' {
        return 0;
    }
    let mut buf = [0u8; 4];
    Span::raw(&*c.encode_utf8(&mut buf)).width()
}

/// `text` as rows of at most `width` display cells: newlines kept (blank lines too), breaks at spaces when there is one to
/// break at, words longer than a row split. A glyph wider than `width` is dropped. Nothing for an empty text or no room.
pub(super) fn wrap(text: &str, width: usize) -> Vec<String> {
    if width == 0 || text.is_empty() {
        return Vec::new();
    }
    let mut rows = Vec::new();
    for line in text.split('\n') {
        // `space`: `(byte_index_of_last_space, display_width_including_that_space)`.
        let (mut cur, mut used, mut space) = (String::with_capacity(line.len().min(width)), 0usize, None::<(usize, usize)>);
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
                    Some((at, after_space)) => {
                        let rest = cur[at + 1..].to_owned();
                        rows.push(cur[..at].trim_end().to_owned());
                        used -= after_space;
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
                space = Some((cur.len(), used + w));
            }
            cur.push(c);
            used += w;
        }
        rows.push(cur.trim_end().to_owned());
    }
    rows
}

/// Most files remembered for the detail panel; it shows the newest that fit and counts the rest.
pub(super) const MAX_FILES: usize = 50;

/// A file a session modified: its short name and, when the event carried them, the lines its newest edit added and removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Modified {
    pub(super) name: String,
    pub(super) added: Option<u32>,
    pub(super) removed: Option<u32>,
}

/// The `+40/-12`, `+12` or `-3` an adapter appends to a path, as (added, removed); anything else is no delta.
fn delta(text: Option<&str>) -> (Option<u32>, Option<u32>) {
    let (mut added, mut removed) = (None, None);
    for part in text.unwrap_or("").split('/') {
        match (part.strip_prefix('+'), part.strip_prefix('-')) {
            (Some(n), _) => added = n.parse().ok(),
            (_, Some(n)) => removed = n.parse().ok(),
            _ => return (None, None),
        }
    }
    (added, removed)
}

/// One file from the `detail` of a file-writing tool (`path (+a/-b)`), cleaned for the terminal: the base name and the
/// delta. Text that is not a path is kept as it is, cut short, with no delta: never a guessed name.
pub(super) fn named(detail: &str) -> Modified {
    let clean = sanitize(detail);
    match crate::assistant::split_detail_path(&clean) {
        Some((path, lines)) => {
            let (added, removed) = delta(lines);
            Modified { name: super::radar::clean(crate::assistant::base_name(path), 40), added, removed }
        }
        None => Modified { name: super::radar::clean(&clean, 40), added: None, removed: None },
    }
}

/// `modified` as names alone.
#[cfg(test)] // the panel draws `modified`; the tests of the name rules keep this form
pub(super) fn files(events: &[AgentEvent], session: &str) -> Vec<String> {
    modified(events, session).into_iter().map(|file| file.name).collect()
}

/// Allocation-free equivalent of `crate::assistant::classify_file_tool(tool) == Some("modified")`.
fn is_modified_tool(tool: &str) -> bool {
    const MODIFIED: [&[u8]; 14] = [
        b"edit",
        b"write",
        b"edit_file",
        b"write_file",
        b"create_file",
        b"delete_file",
        b"remove_file",
        b"multiedit",
        b"notebookedit",
        b"apply_patch",
        b"patch",
        b"replace_file_content",
        b"multi_replace_file_content",
        b"str_replace_editor",
    ];
    let tail = tool.rsplit(':').next().unwrap_or(tool).as_bytes();
    MODIFIED.iter().any(|prefix| tail.len() >= prefix.len() && tail[..prefix.len()].eq_ignore_ascii_case(prefix))
}

fn normalize_path_key(path: &str) -> String {
    if path.is_ascii() {
        let mut key = String::with_capacity(path.len());
        for &b in path.as_bytes() {
            key.push(if b == b'\\' { '/' } else { b.to_ascii_lowercase() as char });
        }
        return key;
    }
    path.replace('\\', "/").to_lowercase()
}

fn finish_modified(paths: Vec<(String, (Option<u32>, Option<u32>))>) -> Vec<Modified> {
    use crate::assistant::base_name;
    let names: Vec<String> = paths.iter().map(|(p, _)| super::radar::clean(base_name(p), 40)).collect();
    let mut counts: std::collections::HashMap<&str, usize> = std::collections::HashMap::with_capacity(names.len());
    for own in &names {
        *counts.entry(own.as_str()).or_insert(0) += 1;
    }
    paths
        .iter()
        .zip(names.iter())
        .map(|((p, (added, removed)), own)| {
            let file = |name: String| Modified { name, added: *added, removed: *removed };
            if counts.get(own.as_str()).copied().unwrap_or(0) < 2 {
                return file(own.clone());
            }
            // Same name twice: say which folder each one is in.
            let folder = p.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).nth(1).filter(|f| !f.is_empty());
            file(folder.map_or_else(|| own.clone(), |f| format!("{}/{own}", super::radar::clean(f, 20))))
        })
        .collect()
}

/// The files session `session` modified, newest first, each once, as short names (T20e, S27). Read from the events the
/// board already holds (no file read, no request): an event of a file-writing tool (`assistant::classify_file_tool`:
/// Edit, Write, MultiEdit, NotebookEdit, apply_patch and the like) whose `detail` is a path
/// (`assistant::split_detail_path`), unless the event says the tool failed. Every event of the session counts, the
/// ones of its Claude sub-agents too (they share its id and have no row of their own). A name is the file's base
/// name; when two listed files share it, each gets its folder in front. Nothing is shown for a session whose adapter
/// does not report paths (OpenCode) or while text capture is off, which strips `detail`: never a guessed name. The
/// `+/−` of a file is the one its newest event carried (an adapter repeats the path on the start and the end of one
/// call, so deltas are never added up).
pub(super) fn modified(events: &[AgentEvent], session: &str) -> Vec<Modified> {
    use crate::assistant::split_detail_path;
    let mut seen = std::collections::HashSet::new();
    // The details already read: a session edits the same few files again and again, and the same detail names the
    // same path, which is listed once, so it is not read a second time.
    let mut read = std::collections::HashSet::new();
    let mut paths: Vec<(String, (Option<u32>, Option<u32>))> = Vec::new();
    for e in events.iter().rev() {
        if e.session_id != session || e.status == Some(crate::model::Status::Error) {
            continue;
        }
        let (Some(detail), Some(tool)) = (e.detail.as_deref(), e.tool.as_deref()) else { continue };
        if !is_modified_tool(tool) || !read.insert(detail) {
            continue;
        }
        let clean = sanitize_cow(detail, MAX_CHARS);
        let Some((path, lines)) = split_detail_path(&clean) else { continue };
        if seen.insert(normalize_path_key(path)) {
            paths.push((path.to_owned(), delta(lines)));
            if paths.len() == MAX_FILES {
                break;
            }
        }
    }
    finish_modified(paths)
}

/// Combined single-pass reading of `modified`, `find`, and `find_prompt` for one session in `detail::Model::build`.
pub(super) struct SessionSummary {
    pub(super) files: Vec<Modified>,
    pub(super) message: Option<Last>,
    pub(super) prompt: Option<Last>,
}

pub(super) fn session_summary(events: &[AgentEvent], session: &str) -> SessionSummary {
    use crate::assistant::split_detail_path;
    let mut message: Option<Last> = None;
    let mut message_done = false;
    let mut prompt: Option<Last> = None;
    let mut prompt_done = false;
    let mut seen = std::collections::HashSet::new();
    let mut read = std::collections::HashSet::new();
    let mut paths: Vec<(String, (Option<u32>, Option<u32>))> = Vec::new();
    let mut files_done = false;
    for e in events.iter().rev() {
        if e.session_id != session {
            continue;
        }
        if !files_done && e.status != Some(crate::model::Status::Error) {
            if let (Some(detail), Some(tool)) = (e.detail.as_deref(), e.tool.as_deref()) {
                if is_modified_tool(tool) && read.insert(detail) {
                    let clean = sanitize_cow(detail, MAX_CHARS);
                    if let Some((path, lines)) = split_detail_path(&clean) {
                        if seen.insert(normalize_path_key(path)) {
                            paths.push((path.to_owned(), delta(lines)));
                            if paths.len() == MAX_FILES {
                                files_done = true;
                            }
                        }
                    }
                }
            }
        }
        match e.kind {
            Kind::Message if !message_done && belongs_in_session(e) => {
                let text = e.text.as_deref().map(sanitize).filter(|t| !t.is_empty());
                match text {
                    Some(text) => {
                        message = Some(Last { ts: e.ts, actor: e.actor.clone(), text: Some(text) });
                        message_done = true;
                    }
                    None if message.is_none() => {
                        message = Some(Last { ts: e.ts, actor: e.actor.clone(), text: None });
                    }
                    None => {}
                }
            }
            Kind::Prompt if !prompt_done && belongs_in_session(e) => {
                let text = e.text.as_deref().or(e.detail.as_deref()).map(|t| sanitize_head(t, MAX_CHARS)).filter(|t| !t.is_empty());
                match text {
                    Some(text) => {
                        prompt = Some(Last { ts: e.ts, actor: None, text: Some(text) });
                        prompt_done = true;
                    }
                    None if prompt.is_none() => {
                        prompt = Some(Last { ts: e.ts, actor: None, text: None });
                    }
                    None => {}
                }
            }
            _ => {}
        }
        if message_done && prompt_done && files_done {
            break;
        }
    }
    SessionSummary { files: finish_modified(paths), message, prompt }
}
