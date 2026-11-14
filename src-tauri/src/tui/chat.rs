//! The conversation AETHER panel shows (T16c; S22): an ordered log of what the user said and what AETHER did, fed by the
//! `AetherEvent`s of the running engine. It opens empty on every start (T20b, S27): the turns of earlier sessions stay in
//! the `tui` conversation, where the engine reads them as context, and are not drawn again.
//! `Log` and `rows` are pure; `panel` owns the engine, the events and the background turn.
//!
//! What an entry is, and how it looks (T18a, T19d; S25, S26; margin of one cell, a blank row between turns, full width).
//! A user turn is a block on a slightly lighter night colour with the label `❯ tú` and the words under the name. An answer
//! (`Say` final) starts with a bold lavender `✧` and its body is indented to that mark; the usual Markdown of a model's
//! answer is drawn, not shown raw (`answer_body`: fenced code as a darker slot, headings, list items, `**bold**` and
//! `` `code` ``). An intermediate `Say` (not final) is a muted line behind the same mark. A tool is a compact pill and
//! its outcome (`⚙ <tool> · OK|ERROR`; the event carries no duration and the summary is not shown). A confirmation is
//! a banner behind a `▌` bar, amber for an ordinary one and ruby between two hazard rules for a dangerous one, with how
//! to answer it. Notices and errors have their own colours. The name AETHER is the panel title only (S25): S26's brief
//! names a `✧ AETHER` label per answer, and the mark alone does that job without repeating the word. Events that carry
//! no conversation (`State`, `OutsideRead`, plain `Engine`) change nothing here; `State` is the panel's. Every span
//! carries an explicit colour on the night background and the text area is cleared of stars before it is drawn.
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
//! escape sequences or control characters reach the terminal. Validated memory-save approvals and their exact next
//! question use the same cleaner with a larger bounded budget, so their snapshots stay complete when scrolling.
//! The log keeps the last `MAX_ENTRIES` entries.
use super::last;
use super::theme;
use super::universe::{self, NIGHT};
use ratatui::buffer::Buffer;
use crate::aether::AetherEvent;
use crate::assistant::policy::MAX_PHRASE;
#[cfg(test)]
use crate::persistence::AetherTurn;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use std::collections::VecDeque;

mod panel;
mod memory_confirmation;
#[cfg(test)]
mod tests;

pub(super) use panel::{Panel, Submit, QUIT_WAIT};
#[cfg(test)]
pub(super) use panel::Engine;
#[cfg(test)]
use super::assistant;

/// Most entries kept in memory.
pub(super) const MAX_ENTRIES: usize = 500;
/// AETHER's colour: its label, its marks, its state.
pub(super) const LAVENDER: Color = theme::LAVENDER;
/// The user's block: a little lighter than the night.
pub(super) const USER_BG: Color = theme::USER_BG;
/// A fenced code block: darker than the night, like a slot cut into it.
pub(super) const CODE_BG: Color = Color::Rgb(5, 6, 15);
/// Code, fenced or inline: a cool white, apart from the prose.
const CODE: Color = Color::Rgb(186, 222, 255);
/// The background of inline code and of the tool pill.
const CHIP_BG: Color = Color::Rgb(28, 33, 62);
/// Plain text and dim text, both explicit so no star colour is ever inherited.
const TEXT: Color = theme::TEXT;
const MUTED: Color = theme::MUTED;
/// Cells of margin at the left of every row.
const MARGIN: usize = 1;
/// Cells the body of an answer and a tool pill are indented: the width of AETHER's mark, which heads the first row.
const INDENT: usize = 2;
/// Widest line of prose: longer lines are hard to read, however wide the panel is.
const READ_MAX: usize = 100;
const AETHER_MARK: &str = "✧ ";
const USER_LABEL: &str = "tú";
/// What the empty chat says: every session starts without the earlier conversation on screen.
const EMPTY_HINT: &str = "sesión nueva · pulsa i y pregunta por tus agentes";
/// The rule above and below a dangerous confirmation.
const HAZARD: &str = "▞";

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
    /// Stored turns as a log, oldest first (the chat itself opens empty; the tests and the preview seed one with this).
    #[cfg(test)]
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
        self.push_bounded(entry, last::MAX_CHARS);
    }

    fn push_bounded(&mut self, entry: Entry, max_chars: usize) {
        let clean = |s: String| last::sanitize_bounded(&s, max_chars);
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
            AetherEvent::Say { text, is_final } => {
                let entry = Entry::Aether { text: text.clone(), is_final: *is_final };
                if memory_confirmation::question(self.entries.back(), text, *is_final) {
                    self.push_bounded(entry, memory_confirmation::MAX_CHARS);
                } else { self.push(entry); }
            },
            AetherEvent::Tool { tool, ok, .. } => self.push(Entry::Tool { tool: tool.clone(), ok: *ok }),
            AetherEvent::Confirm { title, what, danger, .. } => {
                let entry = Entry::Confirm { title: title.clone(), what: what.clone(), danger: danger.clone() };
                if memory_confirmation::approval(title, what, danger) {
                    self.push_bounded(entry, memory_confirmation::MAX_CHARS);
                } else { self.push(entry); }
            },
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

fn cells(text: &str) -> usize {
    Line::from(text).width()
}

/// `text` as rows of the user's block: the `❯ tú` label, then the words under the name, every row padded to `inner`
/// columns on the lighter background.
fn user_lines(text: &str, inner: usize) -> Vec<Line<'static>> {
    let block = base().bg(USER_BG);
    let pad = |used: usize| Span::styled(" ".repeat(inner.saturating_sub(used)), block);
    let label = vec![
        margin(),
        Span::styled(" ❯ ", block.fg(theme::CYAN).add_modifier(Modifier::BOLD)),
        Span::styled(USER_LABEL, block.add_modifier(Modifier::BOLD)),
        pad(3 + cells(USER_LABEL)),
    ];
    let mut lines = vec![Line::from(label)];
    for row in last::wrap(text, inner.saturating_sub(4).max(1)) {
        let used = 3 + cells(&row);
        lines.push(Line::from(vec![margin(), Span::styled(format!("   {row}"), block), pad(used)]));
    }
    lines
}

/// `text` wrapped under a hanging `mark`: the mark on the first row, the next rows indented to its width only.
fn marked(mark: &'static str, mark_style: Style, text_style: Style, text: &str, inner: usize) -> Vec<Line<'static>> {
    let indent = cells(mark);
    last::wrap(text, inner.saturating_sub(indent).max(1))
        .into_iter()
        .enumerate()
        .map(|(i, row)| {
            let head = if i == 0 { Span::styled(mark, mark_style) } else { Span::styled(" ".repeat(indent), base()) };
            Line::from(vec![margin(), head, Span::styled(row, text_style)])
        })
        .collect()
}

/// Which inline marks of a paragraph are open at the end of a row, carried to its next row.
#[derive(Clone, Copy, Default)]
struct Marks {
    bold: bool,
    code: bool,
}

/// One wrapped row of prose as spans: `**bold**` is bold and `` `code` `` wears the code colour on its chip, both without
/// their marks. A kind of mark is read only when `pairs` says the paragraph holds an even number of it, so a lone `*` or
/// backtick is drawn as it is and never restyles the rest of the answer.
fn inline(row: &str, style: Style, pairs: Marks, open: &mut Marks) -> Vec<Span<'static>> {
    let look = |m: &Marks| match (m.code, m.bold) {
        (true, _) => style.fg(CODE).bg(CHIP_BG),
        (false, true) => style.add_modifier(Modifier::BOLD),
        (false, false) => style,
    };
    let mut spans = Vec::new();
    let mut text = String::new();
    let mut rest = row;
    while let Some(c) = rest.chars().next() {
        let mark = if pairs.code && c == '`' {
            1
        } else if pairs.bold && !open.code && rest.starts_with("**") {
            2
        } else {
            0
        };
        if mark == 0 {
            text.push(c);
            rest = &rest[c.len_utf8()..];
            continue;
        }
        if !text.is_empty() {
            spans.push(Span::styled(std::mem::take(&mut text), look(open)));
        }
        if mark == 1 { open.code = !open.code } else { open.bold = !open.bold }
        rest = &rest[mark..];
    }
    if !text.is_empty() {
        spans.push(Span::styled(text, look(open)));
    }
    spans
}

/// The rows of one code line: cut every `room` cells (never re-flowed, its indentation kept), each behind the block's
/// bar and padded to the block's width.
fn code_rows(line: &str, room: usize, style: Style, out: &mut Vec<Line<'static>>) {
    let bar = Span::styled("▎", Style::new().fg(theme::mix(NIGHT, LAVENDER, 0.5)).bg(CODE_BG));
    let mut chunks: Vec<String> = vec![String::new()];
    let mut used = 0;
    for c in line.chars() {
        let w = cells(c.encode_utf8(&mut [0; 4]));
        if used + w > room && used > 0 {
            chunks.push(String::new());
            used = 0;
        }
        chunks.last_mut().expect("never empty").push(c);
        used += w;
    }
    for chunk in chunks {
        let pad = room.saturating_sub(cells(&chunk));
        out.push(Line::from(vec![margin(), Span::styled(" ".repeat(INDENT), base()), bar.clone(), Span::styled(format!(" {chunk}{} ", " ".repeat(pad)), style)]));
    }
}

/// The body of a final answer (S26): prose wrapped to a readable width and indented, with the common
/// Markdown of a model's answer drawn instead of shown raw. A fenced block (```) is a darker slot with a bar, its
/// language on the first row and its lines never re-flowed; `#` headings are bold lavender; `-`, `*` and `+` items get
/// a `•` and a hanging indent; `**bold**` and `` `code` `` are styled inline. Anything else is plain text.
fn answer_body(text: &str, inner: usize) -> Vec<Line<'static>> {
    let room = inner.saturating_sub(INDENT).clamp(1, READ_MAX);
    let code_room = inner.saturating_sub(INDENT + 3).max(1);
    let code = Style::new().fg(CODE).bg(CODE_BG);
    let indent = || Span::styled(" ".repeat(INDENT), base());
    let mut out = Vec::new();
    let mut fenced = false;
    for line in text.split('\n') {
        if let Some(language) = line.trim_start().strip_prefix("```") {
            fenced = !fenced;
            if fenced && !language.trim().is_empty() {
                code_rows(language.trim(), code_room, code.fg(MUTED), &mut out);
            }
            continue;
        }
        if fenced {
            code_rows(line, code_room, code, &mut out);
            continue;
        }
        let body = line.trim_start();
        let depth = (cells(line) - cells(body)).min(6);
        let heading = body.trim_start_matches('#');
        if body.starts_with('#') && heading.starts_with(' ') && body.len() - heading.len() <= 6 {
            let style = base().fg(LAVENDER).add_modifier(Modifier::BOLD);
            out.extend(last::wrap(heading.trim(), room).into_iter().map(|row| Line::from(vec![margin(), indent(), Span::styled(row, style)])));
            continue;
        }
        let item = ["- ", "* ", "+ "].iter().find_map(|mark| body.strip_prefix(mark));
        let (lead, words) = match item {
            Some(words) => (depth + 2, words),
            None => (0, body),
        };
        let pairs = Marks { bold: words.matches("**").count() % 2 == 0, code: words.matches('`').count() % 2 == 0 };
        let mut open = Marks::default();
        let rows = last::wrap(words, room.saturating_sub(lead).max(1));
        if rows.is_empty() {
            out.push(Line::from(vec![margin()]));
        }
        for (i, row) in rows.into_iter().enumerate() {
            let mut spans = vec![margin(), indent()];
            if item.is_some() {
                let bullet = if i == 0 { format!("{}• ", " ".repeat(depth)) } else { " ".repeat(lead) };
                spans.push(Span::styled(bullet, base().fg(LAVENDER)));
            }
            spans.extend(inline(&row, base(), pairs, &mut open));
            out.push(Line::from(spans));
        }
    }
    out
}

/// A confirmation (S26): a banner on a tinted block behind a `▌` bar, amber for an ordinary question and ruby, between
/// two hazard rules, for a dangerous one. It says what will be done, why it is dangerous and how to answer; the exact
/// phrase a dangerous one needs is drawn as a badge.
fn confirm_lines(title: &str, what: &str, danger: &[String], inner: usize) -> Vec<Line<'static>> {
    let accent = if danger.is_empty() { theme::AMBER } else { theme::RUBY };
    let bg = theme::mix(NIGHT, accent, 0.14);
    let on = Style::new().fg(TEXT).bg(bg);
    let room = inner.saturating_sub(3).max(1);
    let mut rows: Vec<Vec<Span<'static>>> = vec![vec![Span::styled(format!("⚠ {title}"), on.fg(accent).add_modifier(Modifier::BOLD))]];
    rows.extend(last::wrap(what, room).into_iter().map(|l| vec![Span::styled(l, on)]));
    rows.extend(danger.iter().flat_map(|d| last::wrap(&format!("peligro: {d}"), room)).map(|l| vec![Span::styled(l, on.fg(theme::RUBY).add_modifier(Modifier::BOLD))]));
    let answer = if danger.is_empty() { "responde «sí» o «no»".to_owned() } else { format!("escribe exactamente {MAX_PHRASE} o «no»") };
    for row in last::wrap(&answer, room) {
        let bold = on.add_modifier(Modifier::BOLD);
        rows.push(match row.split_once(MAX_PHRASE) {
            Some((before, after)) => vec![Span::styled(before.to_owned(), bold), Span::styled(MAX_PHRASE, bold.fg(NIGHT).bg(theme::RUBY)), Span::styled(after.to_owned(), bold)],
            None => vec![Span::styled(row, bold)],
        });
    }
    let bar = Span::styled("▌ ", Style::new().fg(accent).bg(bg));
    let rule = || Line::from(vec![margin(), Span::styled(HAZARD.repeat(inner), Style::new().fg(theme::mix(NIGHT, accent, 0.7)).bg(bg))]);
    let mut lines = Vec::new();
    if !danger.is_empty() {
        lines.push(rule());
    }
    for row in rows {
        let used: usize = 2 + row.iter().map(Span::width).sum::<usize>();
        let mut spans = vec![margin(), bar.clone()];
        spans.extend(row);
        spans.push(Span::styled(" ".repeat(inner.saturating_sub(used)), on));
        lines.push(Line::from(spans));
    }
    if !danger.is_empty() {
        lines.push(rule());
    }
    lines
}

/// The lines of one entry for `width` columns (margin included).
fn entry_lines(entry: &Entry, width: usize) -> Vec<Line<'static>> {
    let inner = width.saturating_sub(2 * MARGIN).max(1);
    let muted = Style::new().fg(MUTED).bg(NIGHT);
    let aether = base().fg(LAVENDER);
    match entry {
        Entry::User(text) => user_lines(text, inner),
        Entry::Aether { text, is_final: true } => {
            // AETHER's mark takes the indent of the first row (both are `INDENT` cells). The name itself stays in the
            // panel title alone: S25 asked that it never appear twice, so the answers carry the mark, not the word.
            let mut lines = answer_body(text, inner);
            let mark = Span::styled(AETHER_MARK, aether.add_modifier(Modifier::BOLD));
            match lines.first_mut() {
                Some(first) if first.spans.len() > 1 => first.spans[1] = mark,
                Some(first) => first.spans.push(mark),
                None => lines.push(Line::from(vec![margin(), mark])),
            }
            lines
        }
        Entry::Aether { text, is_final: false } => marked(AETHER_MARK, aether, muted, text, inner),
        Entry::Tool { tool, ok } => {
            let (word, colour) = if *ok { ("OK", theme::EMERALD) } else { ("ERROR", theme::RUBY) };
            // The pill, ` · ` and the word must fit: a long tool name is cut.
            let name = last::wrap(tool, inner.saturating_sub(INDENT + 4 + 3 + cells(word)).max(1)).into_iter().next().unwrap_or_default();
            vec![Line::from(vec![
                margin(),
                Span::styled(" ".repeat(INDENT), base()),
                Span::styled(format!(" ⚙ {name} "), Style::new().fg(theme::CYAN).bg(CHIP_BG)),
                Span::styled(" · ", muted),
                Span::styled(word, base().fg(colour).add_modifier(Modifier::BOLD)),
            ])]
        }
        Entry::Confirm { title, what, danger } => confirm_lines(title, what, danger, inner),
        Entry::Notice(text) => last::wrap(text, inner).into_iter().map(|l| Line::from(vec![margin(), Span::styled(l, muted)])).collect(),
        Entry::Error(text) => last::wrap(&format!("✕ {text}"), inner).into_iter().map(|l| Line::from(vec![margin(), Span::styled(l, base().fg(theme::RUBY))])).collect(),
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

/// The keys of the footer line, each in its cap, and its width.
fn hints() -> (Vec<Span<'static>>, usize) {
    let word = |t: &'static str| Span::styled(t, Style::new().fg(MUTED).bg(NIGHT));
    let spans = vec![theme::key("i"), word(" escribir  "), theme::key("Esc"), word(" cancelar  "), theme::key("PgUp PgDn"), word(" desplazar ")];
    let width = spans.iter().map(Span::width).sum();
    (spans, width)
}

/// AETHER's state as a pill: neutral at rest, lavender while a turn runs, amber while a question waits for its answer.
fn state_pill(panel: &Panel) -> Span<'static> {
    let (glyph, accent) = if panel.asking() {
        ("◆", theme::AMBER)
    } else if panel.busy() {
        ("◉", LAVENDER)
    } else {
        ("○", theme::NEUTRAL)
    };
    theme::pill(format!("{glyph} {} · {}", panel.state_word(), panel.memory_status_label()), accent)
}

/// The scroll thumb in the margin column at the right of `body`: where the view is in the whole conversation. Nothing is
/// drawn while everything fits.
fn scroll_thumb(buf: &mut Buffer, body: Rect, panel: &Panel) {
    let (height, hidden) = (usize::from(body.height), panel.max_scroll());
    if hidden == 0 || height < 3 || body.width < 4 {
        return;
    }
    let size = (height * height / (height + hidden)).clamp(1, height - 1);
    // Offset 0 is the bottom of the conversation: the thumb sits at the bottom of the track.
    let top = (hidden - panel.scroll_offset().min(hidden)) * (height - size) / hidden;
    let x = body.x + body.width - 1;
    for row in 0..height {
        let lit = (top..top + size).contains(&row);
        let style = Style::new().fg(if lit { theme::mix(NIGHT, LAVENDER, 0.6) } else { theme::mix(NIGHT, LAVENDER, 0.12) }).bg(NIGHT);
        if let Some(cell) = buf.cell_mut((x, body.y + row as u16)) {
            cell.set_symbol(if lit { "┃" } else { "│" }).set_style(style);
        }
    }
}

/// Draws the panel into `inner` (the block's inside): the universe and, when it fits, the figure; the state pill beside the
/// figure; the conversation below it, full width, over a star-free text area with its scroll thumb; and the footer
/// (new-content hint, key hints). The name is the block's title, not repeated here.
pub(super) fn render(frame: &mut Frame, inner: Rect, panel: &Panel) {
    // The sky and, when it fits, the figure (drawn by `paint` itself, sized to the panel).
    universe::paint(frame.buffer_mut(), inner);
    let parts = universe::layout(inner);
    let footer = (inner.height >= 6 && inner.width >= 24).then(|| Rect::new(inner.x, inner.y + inner.height - 1, inner.width, 1));
    let mut body = parts.body;
    if footer.is_some() && body.height > 1 {
        body.height -= 1;
    }

    // Header: the state pill, and under it the note (a refusal, «cancelando…») in amber.
    let quiet = Style::new().fg(MUTED).bg(NIGHT);
    let note = Style::new().fg(theme::AMBER).bg(NIGHT);
    let head_width = usize::from(parts.head.width).saturating_sub(2 * MARGIN).max(1);
    let mut head = Vec::new();
    if parts.figure.is_some() {
        head.push(Line::from(vec![margin(), state_pill(panel)]));
        if let Some(text) = panel.note() {
            head.extend(last::wrap(text, head_width).into_iter().map(|l| Line::from(vec![margin(), Span::styled(l, note)])));
        }
    } else {
        let mut spans = vec![margin(), state_pill(panel)];
        if let Some(text) = panel.note() {
            spans.extend([Span::styled(" · ", quiet), Span::styled(text.to_owned(), note)]);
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
    // Nothing said yet in this session: one quiet line where the conversation will start, so the panel is not a void.
    let lines = if lines.is_empty() && width > 2 * MARGIN {
        let room = width - 2 * MARGIN;
        let mut spans = vec![margin(), Span::styled(AETHER_MARK, base().fg(LAVENDER).add_modifier(Modifier::BOLD))];
        spans.extend(last::wrap(EMPTY_HINT, room.saturating_sub(INDENT).max(1)).into_iter().take(1).map(|l| Span::styled(l, Style::new().fg(MUTED).bg(NIGHT))));
        vec![Line::from(spans)]
    } else {
        lines
    };
    let top = body.height.saturating_sub(lines.len() as u16);
    let text_area = Rect::new(body.x, body.y + top, body.width, body.height - top);
    clear(frame.buffer_mut(), text_area);
    frame.render_widget(Paragraph::new(lines).style(base()), text_area);
    scroll_thumb(frame.buffer_mut(), body, panel);

    if let Some(footer) = footer {
        clear(frame.buffer_mut(), footer);
        let unseen = panel.unseen();
        let left = if unseen > 0 {
            Some(theme::pill(format!("↓ {unseen} nuevos"), theme::AMBER))
        } else if panel.scroll_offset() > 0 {
            Some(Span::styled(" ↑ historial · End para volver", quiet))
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
            frame.render_widget(Paragraph::new(Line::from(vec![margin(), left])).style(base()), footer);
        }
    }
}
