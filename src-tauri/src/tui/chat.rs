//! The conversation AETHER panel shows (T16c; S22): an ordered log of what the user said and what AETHER did, loaded once
//! from the persisted history of the `tui` conversation and then fed by the `AetherEvent`s of the running engine.
//! `Log` and `rows` are pure; `panel` owns the engine, the events and the background turn.
//!
//! What an entry is. A user turn (`tú ›`, Cyan), an answer (`Say` final, `✧ AETHER ›` in lavender, bold), an intermediate
//! step (`Say` not final, same label, dim), a tool as one line (`⚙ <tool> · ok|error`, the summary is not shown), a
//! confirmation (highlighted, with how to answer it), and notices and errors in their own colours. Events that carry no
//! conversation (`State`, `OutsideRead`, plain `Engine`) change nothing here; `State` is the panel's.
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

const USER_LABEL: &str = "tú › ";
const AETHER_LABEL: &str = "✧ AETHER › ";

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

    /// Appends `entry` with its text sanitized, dropping the oldest beyond `MAX_ENTRIES`.
    pub(super) fn push(&mut self, entry: Entry) {
        let clean = |s: String| last::sanitize(&s);
        let entry = match entry {
            Entry::User(t) => Entry::User(clean(t)),
            Entry::Aether { text, is_final } => Entry::Aether { text: clean(text), is_final },
            Entry::Tool { tool, ok } => Entry::Tool { tool: clean(tool).replace('\n', " "), ok },
            Entry::Confirm { title, what, danger } => Entry::Confirm { title: clean(title), what: clean(what), danger: danger.into_iter().map(clean).collect() },
            Entry::Notice(t) => Entry::Notice(clean(t)),
            Entry::Error(t) => Entry::Error(clean(t)),
        };
        self.entries.push_back(entry);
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

/// The lines of one entry for `width` columns.
fn entry_lines(entry: &Entry, width: usize) -> Vec<Line<'static>> {
    let dim = Style::new().add_modifier(Modifier::DIM);
    match entry {
        Entry::User(text) => labelled(USER_LABEL, Style::new().fg(Color::Cyan), Style::new(), text, width),
        Entry::Aether { text, is_final: true } => labelled(AETHER_LABEL, Style::new().fg(LAVENDER).add_modifier(Modifier::BOLD), Style::new(), text, width),
        Entry::Aether { text, is_final: false } => labelled(AETHER_LABEL, Style::new().fg(LAVENDER).add_modifier(Modifier::BOLD | Modifier::DIM), dim, text, width),
        Entry::Tool { tool, ok } => {
            let (word, colour) = if *ok { ("ok", Color::Green) } else { ("error", Color::Red) };
            vec![Line::from(vec![
                Span::styled("⚙ ", dim),
                Span::styled(tool.clone(), Style::new().fg(Color::Magenta)),
                Span::styled(" · ", dim),
                Span::styled(word, Style::new().fg(colour)),
            ])]
        }
        Entry::Confirm { title, what, danger } => {
            let base = Style::new().fg(Color::Yellow).bg(CONFIRM_BG);
            let mut text = vec![(format!("⚠ {title}"), base.add_modifier(Modifier::BOLD))];
            text.extend(last::wrap(what, width).into_iter().map(|l| (l, base)));
            text.extend(danger.iter().flat_map(|d| last::wrap(&format!("peligro: {d}"), width)).map(|l| (l, base.fg(Color::Red))));
            let answer = if danger.is_empty() { "responde «sí» o «no»".to_owned() } else { format!("escribe exactamente {MAX_PHRASE} o «no»") };
            text.extend(last::wrap(&answer, width).into_iter().map(|l| (l, base.add_modifier(Modifier::BOLD))));
            text.into_iter().map(|(l, style)| Line::from(Span::styled(l, style))).collect()
        }
        Entry::Notice(text) => last::wrap(text, width).into_iter().map(|l| Line::styled(l, dim)).collect(),
        Entry::Error(text) => last::wrap(&format!("✕ {text}"), width).into_iter().map(|l| Line::styled(l, Style::new().fg(Color::Red))).collect(),
    }
}

/// `text` wrapped under `label`: the label on the first row, the following rows indented to its width.
fn labelled(label: &'static str, label_style: Style, text_style: Style, text: &str, width: usize) -> Vec<Line<'static>> {
    let indent = Line::from(label).width();
    let wrapped = last::wrap(text, width.saturating_sub(indent).max(1));
    wrapped
        .into_iter()
        .enumerate()
        .map(|(i, row)| {
            let head = if i == 0 { Span::styled(label, label_style) } else { Span::raw(" ".repeat(indent)) };
            Line::from(vec![head, Span::styled(row, text_style)])
        })
        .collect()
}

/// The last `height` rows of the log wrapped to `width`, newest at the bottom. Entries are laid out from the newest back
/// and the walk stops once the rows are enough, so the cost follows what is shown, not the log.
pub(super) fn rows(log: &Log, width: usize, height: usize) -> Vec<Line<'static>> {
    let mut out: Vec<Line<'static>> = Vec::new();
    for entry in log.entries.iter().rev() {
        let mut lines = entry_lines(entry, width);
        lines.append(&mut out);
        out = lines;
        if out.len() >= height {
            break;
        }
    }
    out.split_off(out.len().saturating_sub(height))
}

/// Draws the panel into `inner` (the block's inside): the universe, the figure, the header (name, state, note) and the
/// conversation.
pub(super) fn render(frame: &mut Frame, inner: Rect, panel: &Panel) {
    universe::paint(frame.buffer_mut(), inner);
    let parts = universe::layout(inner);
    if let Some(figure) = parts.figure {
        frame.render_widget(Paragraph::new(universe::figure_lines()), figure);
    }
    let night = Style::new().bg(NIGHT);
    let name = Span::styled("✧ AETHER", Style::new().fg(LAVENDER).add_modifier(Modifier::BOLD));
    let dim = Style::new().fg(Color::Gray).add_modifier(Modifier::DIM);
    let state = panel.state_word();
    let mut head = vec![Line::from(vec![name])];
    if parts.figure.is_some() {
        head.push(Line::styled(state, dim));
        if let Some(note) = panel.note() {
            head.push(Line::styled(note.to_owned(), Style::new().fg(Color::Yellow)));
        }
        head.push(Line::from(vec![theme_key("i"), Span::styled(" escribir · ", dim), theme_key("Esc"), Span::styled(" cancelar", dim)]));
    } else if let Some(note) = panel.note() {
        head = vec![Line::styled(note.to_owned(), Style::new().fg(Color::Yellow))];
    } else {
        head = vec![Line::from(vec![Span::styled("✧ AETHER · ", Style::new().fg(LAVENDER).add_modifier(Modifier::BOLD)), Span::styled(state, dim)])];
    }
    frame.render_widget(Paragraph::new(head).style(night), parts.head);
    // Newest at the bottom: a short conversation sits on the last rows, the universe above it.
    let mut body = rows(panel.log(), usize::from(parts.body.width), usize::from(parts.body.height));
    body.splice(0..0, std::iter::repeat_n(Line::default(), usize::from(parts.body.height).saturating_sub(body.len())));
    frame.render_widget(Paragraph::new(body).style(night), parts.body);
}

fn theme_key(text: &'static str) -> Span<'static> {
    super::theme::key(text)
}
