//! The conversation AETHER panel shows (T16c; S22): an ordered log of what the user said and what AETHER did, loaded once
//! from the persisted history of the `tui` conversation and then fed by the `AetherEvent`s of the running engine.
//! `Log` and `rows` are pure; `panel` owns the engine, the events and the background turn.
//!
//! What an entry is, and how it looks (T18a, S25; margin of one cell, a blank row between turns, full width). A user turn is a
//! block on a slightly lighter night colour with the label `tú` in Cyan; an answer (`Say` final) has a lavender `✧` mark and
//! plain light text (an intermediate `Say`, not final, is dim); a tool is one dim line (`⚙ <tool> · ok|error`, the summary is
//! not shown); a confirmation has an amber `▌` marker on a highlighted block, with how to answer it; notices and errors have
//! their own colours. The name AETHER is the panel title only. Events that carry no conversation (`State`, `OutsideRead`,
//! plain `Engine`) change nothing here; `State` is the panel's. Every span carries an explicit colour on the night
//! background and the text area is cleared of stars before it is drawn.
//!
//! Scroll. The view is an offset in rows above the newest one (`Panel::scroll_by`, `Panel::scroll`); 0 is pinned to the
//! bottom, where new content follows. Scrolled up, the view holds still as content arrives and the footer says `↓ N nuevos`.
//! The provider's `{"say":…}` envelope never shows: `say_text` takes the text out of it.
//!
//! Answering a confirmation. AETHER asks and the turn ends; the answer is the user's NEXT message, read by Rust before
//! anything else (`aether::protocol::parse_answer`, `answer_pending`): «sí» (also dale, ok, vale, hazlo, confirmo,
//! adelante...) or «no» (cancela, olvídalo...), and for something dangerous the exact phrase `AUTORIZO PELIGRO`
//! (`assistant::policy::MAX_PHRASE`). Anything else cancels the question and is taken as a new message. So no key of its own
//! is needed: `i`, the words, Enter. The question lasts 60 s in AETHER's memory.
//!
//! Text is sanitized by `last::sanitize` before it enters the log, wherever it comes from (history, events, errors): no
//! escape sequences or control characters reach the terminal. The log keeps the last `MAX_ENTRIES` entries.
use super::last;
use super::universe::{self, NIGHT};
use ratatui::buffer::Buffer;
use crate::aether::AetherEvent;
use crate::assistant::policy::MAX_PHRASE;
use crate::persistence::AetherTurn;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use std::collections::VecDeque;

mod panel;
#[cfg(test)]
mod tests;

pub(super) use panel::{Panel, Submit, QUIT_WAIT};
#[cfg(test)]
use super::assistant;

/// Most entries kept in memory.
pub(super) const MAX_ENTRIES: usize = 500;
/// AETHER's colour (the lavender of its figure and of the `agy` identity).
pub(super) const LAVENDER: Color = universe::BODY;
const CONFIRM_BG: Color = Color::Rgb(52, 40, 10);
/// The user's block: a little lighter than the night.
pub(super) const USER_BG: Color = Color::Rgb(24, 28, 58);
const AMBER: Color = Color::Rgb(240, 180, 60);
/// Plain text and dim text, both explicit so no star colour is ever inherited.
const TEXT: Color = Color::Rgb(214, 218, 238);
const MUTED: Color = Color::Rgb(132, 138, 168);
/// Cells of margin at the left of every row.
const MARGIN: usize = 1;
const AETHER_MARK: &str = "✧ ";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Entry {
    User(String),
    Aether { text: String, is_final: bool },
    Tool { tool: String, ok: bool },
    Confirm { title: String, what: String, danger: Vec<String> },
    Notice(String),
    Error(String),
}

#[derive(Debug, Default)]
pub(super) struct Log {
    entries: VecDeque<Entry>,
    /// Entries ever pushed (not reduced when the oldest are dropped): the panel counts what is new with it.
    pushed: usize,
}

impl Log {
    /// The persisted turns, oldest first.
    pub(super) fn from_history(turns: &[AetherTurn]) -> Self {
        let mut log = Log::default();
        for t in turns {
            log.push(if t.role == "user" { Entry::User(t.text.clone()) } else { Entry::Aether { text: t.text.clone(), is_final: true } });
        }
        log
    }

    #[cfg(test)]
    pub(super) fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter()
    }

    /// How many entries were ever pushed.
    pub(super) fn pushed(&self) -> usize {
        self.pushed
    }

    /// Appends `entry` with its text sanitized, dropping the oldest beyond `MAX_ENTRIES`.
    pub(super) fn push(&mut self, entry: Entry) {
        let clean = |s: String| last::sanitize(&s);
        let entry = match entry {
            Entry::User(t) => Entry::User(clean(t)),
            Entry::Aether { text, is_final } => Entry::Aether { text: clean(say_text(&text)), is_final },
            Entry::Tool { tool, ok } => Entry::Tool { tool: clean(tool).replace('\n', " "), ok },
            Entry::Confirm { title, what, danger } => Entry::Confirm { title: clean(title), what: clean(what), danger: danger.into_iter().map(clean).collect() },
            Entry::Notice(t) => Entry::Notice(clean(t)),
            Entry::Error(t) => Entry::Error(clean(t)),
        };
        self.entries.push_back(entry);
        self.pushed += 1;
        while self.entries.len() > MAX_ENTRIES {
            self.entries.pop_front();
        }
    }

    /// Applies one engine event; true when the log changed. `State` is not conversation.
    pub(super) fn apply(&mut self, event: &AetherEvent) -> bool {
        match event {
            AetherEvent::Say { text, is_final } => self.push(Entry::Aether { text: text.clone(), is_final: *is_final }),
            AetherEvent::Tool { tool, ok, .. } => self.push(Entry::Tool { tool: tool.clone(), ok: *ok }),
            AetherEvent::Confirm { title, what, danger, .. } => self.push(Entry::Confirm { title: title.clone(), what: what.clone(), danger: danger.clone() }),
            AetherEvent::Cleared => {
                self.entries.clear();
                self.push(Entry::Notice("conversación borrada".into()));
            }
            AetherEvent::Engine { engine, fell_back_from: Some(from), reason } => {
                let why = reason.as_deref().map(|r| format!(": {r}")).unwrap_or_default();
                self.push(Entry::Notice(format!("respondió {engine}; {from} falló{why}")));
            }
            AetherEvent::State { .. } | AetherEvent::OutsideRead { .. } | AetherEvent::Engine { .. } => return false,
        }
        true
    }
}

/// The text AETHER shows for a stored or live answer. The provider is asked for `{"say":"…","calls":[…]}`; when its reply was
/// not strict JSON the engine keeps the raw text, so the object can arrive whole, with literal newlines, or as a tail that
/// ends in the `"}` remnant. Here the `say` string is taken out of all of those; ordinary text is returned untouched, and
/// braces or escape remnants of the envelope are never shown.
pub(super) fn say_text(raw: &str) -> String {
    let t = raw.trim();
    let t = t.strip_prefix("```json").or_else(|| t.strip_prefix("```")).unwrap_or(t);
    let t = t.trim().strip_suffix("```").unwrap_or(t).trim();
    if t.starts_with('{') {
        if let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(t) {
            if let Some(say) = map.get("say").and_then(|v| v.as_str()) {
                return say.trim().to_owned();
            }
            return raw.to_owned();
        }
        return lenient_say(t).unwrap_or_else(|| raw.to_owned());
    }
    if let Some(body) = t.strip_suffix("\"}") {
        if !t.contains('{') {
            return body.trim_end().to_owned();
        }
    }
    raw.to_owned()
}

/// The `say` of an object that is not valid JSON (raw newlines or quotes inside the string): from `{"say":"` up to the
/// closing `"}` or the `,"calls"` member, with the JSON escapes undone.
fn lenient_say(t: &str) -> Option<String> {
    let rest = t.strip_prefix('{')?.trim_start().strip_prefix("\"say\"")?.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let end = rest.find("\",\"calls\"").or_else(|| rest.find("\", \"calls\""));
    let body = match end {
        Some(at) => &rest[..at],
        None => rest.trim_end().strip_suffix('}').unwrap_or(rest).trim_end().strip_suffix('"').unwrap_or(rest),
    };
    let mut out = String::with_capacity(body.len());
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push(' '),
            Some('r') => {}
            Some('u') => {
                let hex: String = chars.by_ref().take(4).collect();
                out.push(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32).unwrap_or('�'));
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    Some(out.trim().to_owned())
}

/// Text on the night sky, never the terminal's own colour.
fn base() -> Style {
    Style::new().fg(TEXT).bg(NIGHT)
}

/// The margin cell(s) at the left of a row.
fn margin() -> Span<'static> {
    Span::styled(" ".repeat(MARGIN), base())
}

/// `text` as rows of the user's block: a label row, then the wrapped words, each padded to `inner` columns on the lighter
/// background (one space of padding on each side).
fn user_lines(text: &str, inner: usize) -> Vec<Line<'static>> {
    let block = base().bg(USER_BG);
    let row = |content: String, style: Style| {
        let pad = inner.saturating_sub(Line::from(content.as_str()).width());
        Line::from(vec![margin(), Span::styled(content, style), Span::styled(" ".repeat(pad), block)])
    };
    let mut lines = vec![row(" tú".to_owned(), block.fg(Color::Cyan).add_modifier(Modifier::BOLD))];
    lines.extend(last::wrap(text, inner.saturating_sub(2).max(1)).into_iter().map(|l| row(format!(" {l}"), block)));
    lines
}

/// `text` wrapped under a hanging `mark`: the mark on the first row, the next rows indented to its width only.
fn marked(mark: &'static str, mark_style: Style, text_style: Style, text: &str, inner: usize) -> Vec<Line<'static>> {
    let indent = Line::from(mark).width();
    last::wrap(text, inner.saturating_sub(indent).max(1))
        .into_iter()
        .enumerate()
        .map(|(i, row)| {
            let head = if i == 0 { Span::styled(mark, mark_style) } else { Span::styled(" ".repeat(indent), base()) };
            Line::from(vec![margin(), head, Span::styled(row, text_style)])
        })
        .collect()
}

/// The lines of one entry for `width` columns (margin included).
fn entry_lines(entry: &Entry, width: usize) -> Vec<Line<'static>> {
    let inner = width.saturating_sub(2 * MARGIN).max(1);
    let muted = Style::new().fg(MUTED).bg(NIGHT).add_modifier(Modifier::DIM);
    let aether = base().fg(LAVENDER);
    match entry {
        Entry::User(text) => user_lines(text, inner),
        Entry::Aether { text, is_final: true } => marked(AETHER_MARK, aether.add_modifier(Modifier::BOLD), base(), text, inner),
        Entry::Aether { text, is_final: false } => marked(AETHER_MARK, aether.add_modifier(Modifier::DIM), muted, text, inner),
        Entry::Tool { tool, ok } => {
            let (word, colour) = if *ok { ("ok", Color::Green) } else { ("error", Color::Red) };
            vec![Line::from(vec![
                margin(),
                Span::styled("  ⚙ ", muted),
                Span::styled(tool.clone(), base().fg(Color::Magenta).add_modifier(Modifier::DIM)),
                Span::styled(" · ", muted),
                Span::styled(word, base().fg(colour)),
            ])]
        }
        Entry::Confirm { title, what, danger } => {
            let text = Style::new().fg(Color::Yellow).bg(CONFIRM_BG);
            let mut rows = vec![(format!("⚠ {title}"), text.add_modifier(Modifier::BOLD))];
            rows.extend(last::wrap(what, inner.saturating_sub(3).max(1)).into_iter().map(|l| (l, text)));
            rows.extend(danger.iter().flat_map(|d| last::wrap(&format!("peligro: {d}"), inner.saturating_sub(3).max(1))).map(|l| (l, text.fg(Color::Red))));
            let answer = if danger.is_empty() { "responde «sí» o «no»".to_owned() } else { format!("escribe exactamente {MAX_PHRASE} o «no»") };
            rows.extend(last::wrap(&answer, inner.saturating_sub(3).max(1)).into_iter().map(|l| (l, text.add_modifier(Modifier::BOLD))));
            rows.into_iter()
                .map(|(l, style)| {
                    let pad = inner.saturating_sub(2 + Line::from(l.as_str()).width());
                    Line::from(vec![margin(), Span::styled("▌ ", Style::new().fg(AMBER).bg(CONFIRM_BG)), Span::styled(l, style), Span::styled(" ".repeat(pad), text)])
                })
                .collect()
        }
        Entry::Notice(text) => last::wrap(text, inner).into_iter().map(|l| Line::from(vec![margin(), Span::styled(l, muted)])).collect(),
        Entry::Error(text) => last::wrap(&format!("✕ {text}"), inner).into_iter().map(|l| Line::from(vec![margin(), Span::styled(l, base().fg(Color::Red))])).collect(),
    }
}

/// `height` rows of the log wrapped to `width`, ending `offset` rows above the newest one (0: the newest at the bottom).
/// Turns are told apart by a blank row; a tool line hugs the entry before it. Entries are laid out from the newest back and
/// the walk stops once the rows are enough, so the cost follows what is shown, not the log. Fewer rows come back when the
/// log does not reach that far.
pub(super) fn window(log: &Log, width: usize, height: usize, offset: usize) -> Vec<Line<'static>> {
    let need = height.saturating_add(offset);
    let mut out: Vec<Line<'static>> = Vec::new();
    let mut newer: Option<&Entry> = None;
    for entry in log.entries.iter().rev() {
        let mut lines = entry_lines(entry, width);
        if newer.is_some_and(|n| !matches!(n, Entry::Tool { .. })) {
            lines.push(Line::default());
        }
        lines.append(&mut out);
        out = lines;
        newer = Some(entry);
        if out.len() >= need {
            break;
        }
    }
    let end = out.len().saturating_sub(offset);
    out.drain(end..);
    out.split_off(out.len().saturating_sub(height))
}

/// The last `height` rows of the log (see `window`).
#[cfg(test)]
pub(super) fn rows(log: &Log, width: usize, height: usize) -> Vec<Line<'static>> {
    window(log, width, height, 0)
}

/// How many rows the whole log takes at `width`.
pub(super) fn total_rows(log: &Log, width: usize) -> usize {
    window(log, width, usize::MAX, 0).len()
}

/// Blanks `area` (a space on the night colour, explicit text colour) so nothing painted under it, a star above all, can show
/// through the text drawn over it.
fn clear(buf: &mut Buffer, area: Rect) {
    let area = area.intersection(buf.area);
    for y in area.y..area.y + area.height {
        for x in area.x..area.x + area.width {
            buf[(x, y)].set_symbol(" ").set_style(base());
        }
    }
}

/// The keys of the footer line, and its width.
fn hints() -> (Vec<Span<'static>>, usize) {
    let dim = Style::new().fg(MUTED).bg(NIGHT).add_modifier(Modifier::DIM);
    let key = |t: &'static str| Span::styled(t, Style::new().fg(Color::Cyan).bg(NIGHT));
    let spans = vec![key("i"), Span::styled(" escribir · ", dim), key("Esc"), Span::styled(" cancelar · ", dim), key("PgUp/PgDn"), Span::styled(" desplazar ", dim)];
    let width = spans.iter().map(Span::width).sum();
    (spans, width)
}

/// Draws the panel into `inner` (the block's inside): the universe and, when it fits, the figure; the state beside the figure;
/// the conversation below it, full width, over a star-free text area; and the footer (new-content hint, key hints). The name
/// is the block's title, not repeated here.
pub(super) fn render(frame: &mut Frame, inner: Rect, panel: &Panel) {
    // The sky and, when it fits, the figure (drawn by `paint` itself, sized to the panel).
    universe::paint(frame.buffer_mut(), inner);
    let parts = universe::layout(inner);
    let footer = (inner.height >= 6 && inner.width >= 24).then(|| Rect::new(inner.x, inner.y + inner.height - 1, inner.width, 1));
    let mut body = parts.body;
    if footer.is_some() && body.height > 1 {
        body.height -= 1;
    }

    // Header: the state, and under it the note (a refusal, «cancelando…») in Yellow.
    let state = Style::new().fg(MUTED).bg(NIGHT).add_modifier(Modifier::DIM);
    let note = Style::new().fg(Color::Yellow).bg(NIGHT);
    let head_width = usize::from(parts.head.width).saturating_sub(2 * MARGIN).max(1);
    let mut head = Vec::new();
    if parts.figure.is_some() {
        head.push(Line::from(vec![margin(), Span::styled(panel.state_word(), state)]));
        if let Some(text) = panel.note() {
            head.extend(last::wrap(text, head_width).into_iter().map(|l| Line::from(vec![margin(), Span::styled(l, note)])));
        }
    } else {
        let mut spans = vec![margin(), Span::styled(panel.state_word(), state)];
        if let Some(text) = panel.note() {
            spans.extend([Span::styled(" · ", state), Span::styled(text.to_owned(), note)]);
        }
        head.push(Line::from(spans));
    }
    head.truncate(usize::from(parts.head.height));
    let head_area = Rect::new(parts.head.x, parts.head.y, parts.head.width, head.len() as u16);
    clear(frame.buffer_mut(), head_area);
    frame.render_widget(Paragraph::new(head).style(base()), head_area);

    // Conversation: newest at the bottom (or `scroll` rows above it); a short one sits on the last rows, sky above it.
    let (width, height) = (usize::from(body.width), usize::from(body.height));
    panel.set_view(width, height);
    let lines = window(panel.log(), width, height, panel.scroll_offset());
    let top = body.height.saturating_sub(lines.len() as u16);
    let text_area = Rect::new(body.x, body.y + top, body.width, body.height - top);
    clear(frame.buffer_mut(), text_area);
    frame.render_widget(Paragraph::new(lines).style(base()), text_area);

    if let Some(footer) = footer {
        clear(frame.buffer_mut(), footer);
        let unseen = panel.unseen();
        let left = if unseen > 0 {
            Some(Span::styled(format!(" ↓ {unseen} nuevos"), Style::new().fg(AMBER).bg(NIGHT).add_modifier(Modifier::BOLD)))
        } else if panel.scroll_offset() > 0 {
            Some(Span::styled(" ↑ historial · End para volver", state))
        } else {
            None
        };
        let left_width = left.as_ref().map_or(0, Span::width);
        let (spans, width) = hints();
        if usize::from(footer.width) >= left_width + width + 1 {
            let at = footer.x + footer.width - width as u16;
            frame.render_widget(Paragraph::new(Line::from(spans)).style(base()), Rect::new(at, footer.y, width as u16, 1));
        }
        if let Some(left) = left {
            frame.render_widget(Paragraph::new(Line::from(left)).style(base()), footer);
        }
    }
}
