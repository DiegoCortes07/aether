//! Read-only provider modal (T8d; S10). Lists the engines the assistant knows (`assistant::engine::capabilities`, the one
//! fixed table the desktop also serves) and moves a cursor over them. It never changes a setting: choosing is T10.
//!
//! The terminal has no providers and no Memory, so two facts are deliberately unknown here: DeepSeek's readiness
//! (read as «Disponibilidad no comprobada.», never «Sin clave.») and the current selection (fixed copy, no «(actual)»).
//! With a chat the rows come from the passive probe (`assistant::availability`): opening the modal only stats files.

use super::keys::Dir;
use super::theme;
use crate::assistant::engine::{capabilities, EngineCapability};
use super::tree::CURSOR;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};
use ratatui::Frame;

#[cfg(test)]
mod tests;

pub(super) const SELECTION_UNKNOWN: &str = "Selección actual: no disponible en la terminal";
pub(super) const CHOOSE_LATER: &str = "Enter elige · /provider <deepseek|auto|agy|claude|openai>";
pub(super) const TITLE: &str = "Proveedor";
const AVAILABLE: &str = "Disponible";
const UNAVAILABLE: &str = "No disponible";
const UNCHECKED: &str = "Disponibilidad no comprobada.";
/// The modal never grows wider than this (cells, borders included); a row carries the provider's passive reason (CLI missing, no session).
const MAX_WIDTH: u16 = 92;
/// The width of the modal when its rows are short (the unchecked picker).
const BASE_WIDTH: u16 = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Row {
    pub(super) label: &'static str,
    pub(super) word: String,
}

/// What the modal shows and where its cursor is. `chose` only makes the fixed footer appear.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Picker {
    rows: Vec<Row>,
    /// The saved engine when the caller knows it; the terminal never does.
    current: Option<String>,
    pub(super) cursor: usize,
    pub(super) chose: bool,
    /// What the last Enter answered (the panel's note), drawn inside the modal so it is seen in the same redraw.
    notice: Option<String>,
}

impl Default for Picker {
    /// The terminal's picker: readiness unchecked, selection unknown.
    fn default() -> Self {
        Self::new(&capabilities(None), None)
    }
}

impl Picker {
    pub(super) fn new(caps: &[EngineCapability], current: Option<&str>) -> Self {
        Self { rows: caps.iter().map(row).collect(), current: current.map(str::to_owned), cursor: 0, chose: false, notice: None }
    }

    pub(super) fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Back to the first engine with no footer (the tests open a modal this way; the loop rebuilds the picker instead).
    #[cfg(test)]
    pub(super) fn reset(&mut self) {
        self.cursor = 0;
        self.chose = false;
        self.notice = None;
    }

    /// The engine under the cursor.
    pub(super) fn cursor_label(&self) -> Option<&'static str> {
        self.rows.get(self.cursor).map(|r| r.label)
    }

    /// Rebuilds the rows and the saved engine from `caps`/`saved`, keeping the cursor, the footer and the notice.
    pub(super) fn refresh(&mut self, caps: &[EngineCapability], saved: &str) {
        self.rows = caps.iter().map(row).collect();
        self.current = Some(saved.to_owned());
        self.cursor = self.cursor.min(self.rows.len().saturating_sub(1));
    }

    /// Enter on a row that was applied or refused: the footer and what the panel answered.
    pub(super) fn answered(&mut self, note: Option<&str>) {
        self.chose = true;
        self.notice = note.map(str::to_owned);
    }

    /// Moves the cursor one row; it clamps at both ends.
    pub(super) fn step(&mut self, dir: Dir) {
        self.cursor = match dir {
            Dir::Up => self.cursor.saturating_sub(1),
            Dir::Down => (self.cursor + 1).min(self.rows.len().saturating_sub(1)),
        };
    }

    /// Moves the cursor to row `i` (a click); true when it moved. An index past the last engine changes nothing.
    pub(super) fn pick(&mut self, i: usize) -> bool {
        let moved = i < self.rows.len() && i != self.cursor;
        if moved {
            self.cursor = i;
        }
        moved
    }

    /// Enter without a chat to apply it: only shows the footer. Nothing is chosen or saved.
    pub(super) fn choose(&mut self) {
        self.chose = true;
    }

    fn notice_lines(&self, width: usize) -> Vec<String> {
        self.notice.as_deref().map(|n| wrap(n, width)).unwrap_or_default()
    }

    fn selection(&self) -> String {
        match &self.current {
            Some(c) => format!("Selección actual: {c}"),
            None => SELECTION_UNKNOWN.to_owned(),
        }
    }

    /// One text line per engine: gutter, label, «(actual)» only for a known selection, availability.
    pub(super) fn row_text(&self, i: usize) -> String {
        let r = &self.rows[i];
        let gutter = if i == self.cursor { CURSOR } else { "  " };
        let mark = if self.current.as_deref() == Some(r.label) { " (actual)" } else { "" };
        format!("{gutter}{}{mark}: {}", r.label, r.word)
    }
}

fn row(c: &EngineCapability) -> Row {
    let word = if c.supported && c.ready == Some(true) {
        AVAILABLE.to_owned()
    } else if let Some(reason) = c.reason {
        reason.to_owned()
    } else if c.supported {
        UNCHECKED.to_owned()
    } else {
        UNAVAILABLE.to_owned()
    };
    Row { label: c.engine, word }
}

/// `text` cut to `width` characters, ending in «…» when something was dropped.
fn clip(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_owned();
    }
    let keep = width.saturating_sub(1);
    text.chars().take(keep).chain(std::iter::once('…').filter(|_| width > 0)).collect()
}

/// Greedy word wrap to `width` characters per line; a word longer than a line is split.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let mut word: Vec<char> = word.chars().collect();
        while word.len() > width {
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            lines.push(word.drain(..width).collect());
        }
        let word: String = word.into_iter().collect();
        if word.is_empty() {
            continue;
        }
        let needed = if line.is_empty() { word.chars().count() } else { line.chars().count() + 1 + word.chars().count() };
        if needed > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(&word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// Where the modal sits inside `body`: centred, `BASE_WIDTH` wide (up to `MAX_WIDTH` when a row needs it and the two shadow columns still fit), and as tall as its text needs (never taller than `body`).
pub(super) fn modal_area(body: Rect, picker: &Picker) -> Rect {
    let longest = (0..picker.rows.len()).map(|i| picker.row_text(i).chars().count() + 2).max().unwrap_or(0);
    let base = body.width.min(BASE_WIDTH);
    let room = body.width.saturating_sub(4).max(base);
    let width = u16::try_from(longest).unwrap_or(MAX_WIDTH).clamp(base, MAX_WIDTH).min(room);
    let inner = usize::from(width.saturating_sub(2));
    let height = u16::try_from(2 + picker.rows.len() + wrap(&picker.selection(), inner).len() + picker.notice_lines(inner).len()).unwrap_or(u16::MAX).min(body.height);
    Rect::new(body.x + (body.width - width) / 2, body.y + (body.height - height) / 2, width, height)
}

/// One engine row as drawn (S19, S26): the text of `row_text` clipped to `width`, with the label (and its «(actual)» mark)
/// in the provider's brand colour and the availability in its own hue. The cursor row has the bright `❯`, is bold and
/// sits on the active background across the whole row (never REVERSED).
fn row_line(picker: &Picker, i: usize, width: usize) -> Line<'static> {
    let text = clip(&picker.row_text(i), width);
    let row = &picker.rows[i];
    let color = if row.label == "auto" { theme::NEUTRAL } else { theme::identity(row.label).color };
    let selected = i == picker.cursor;
    let mark = if picker.current.as_deref() == Some(row.label) { " (actual)".chars().count() } else { 0 };
    let label_end = 2 + row.label.chars().count() + mark;
    let chars: Vec<char> = text.chars().collect();
    let (gutter, rest) = chars.split_at(2.min(chars.len()));
    let (label, rest) = rest.split_at((label_end - 2).min(rest.len()));
    let weight = if selected { Modifier::BOLD } else { Modifier::empty() };
    let word = match row.word.as_str() {
        AVAILABLE => theme::EMERALD,
        UNAVAILABLE => theme::RUBY,
        _ if selected => theme::TEXT,
        _ => theme::MUTED,
    };
    let line = Line::from(vec![
        Span::styled(gutter.iter().collect::<String>(), Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD)),
        Span::styled(label.iter().collect::<String>(), Style::new().fg(color).add_modifier(weight)),
        Span::styled(rest.iter().collect::<String>(), Style::new().fg(word)),
        Span::raw(" ".repeat(width.saturating_sub(chars.len()))),
    ]);
    if selected { line.style(Style::new().bg(theme::SELECTED_BG)) } else { line }
}

/// Dims what is under the modal (S26): every cell of `body` keeps its symbol and loses most of its colour, so the
/// floating window is the one bright thing on screen.
fn dim_backdrop(buf: &mut Buffer, body: Rect) {
    let body = body.intersection(buf.area);
    for y in body.y..body.y + body.height {
        for x in body.x..body.x + body.width {
            let cell = &mut buf[(x, y)];
            cell.fg = theme::mix(cell.fg, theme::CANVAS, 0.62);
            cell.bg = theme::mix(cell.bg, theme::SHADOW, 0.5);
            cell.modifier.remove(Modifier::BOLD);
        }
    }
}

/// The shadow the window casts on the backdrop: two columns to its right and one row under it, shifted like a light
/// from the upper left. Only cells inside `body` are touched.
fn cast_shadow(buf: &mut Buffer, body: Rect, area: Rect) {
    let body = body.intersection(buf.area);
    let right = Rect::new(area.x + area.width, area.y + 1, 2, area.height);
    let under = Rect::new(area.x + 2, area.y + area.height, area.width.saturating_sub(2), 1);
    for part in [right, under] {
        let part = part.intersection(body);
        for y in part.y..part.y + part.height {
            for x in part.x..part.x + part.width {
                let cell = &mut buf[(x, y)];
                cell.fg = theme::mix(cell.fg, theme::SHADOW, 0.7);
                cell.bg = theme::SHADOW;
            }
        }
    }
}

/// Draws the modal inside `body` (the area between the HUD and the input row) as a floating window (S26): the backdrop
/// is dimmed, the window casts a shadow, wears the lavender halo and sits on the lifted surface colour. Outside the
/// returned area only colours change, never a symbol.
pub(super) fn render(frame: &mut Frame, body: Rect, picker: &Picker) {
    let area = modal_area(body, picker);
    let inner = usize::from(area.width.saturating_sub(2));
    let mut lines: Vec<Line> = (0..picker.rows.len()).map(|i| row_line(picker, i, inner)).collect();
    lines.extend(wrap(&picker.selection(), inner).into_iter().map(|l| Line::styled(l, Style::new().fg(theme::MUTED))));
    lines.extend(picker.notice_lines(inner).into_iter().map(|l| Line::styled(l, Style::new().fg(theme::AMBER))));
    let mut block = theme::panel(TITLE, theme::Halo::Lavender);
    if picker.chose {
        block = block.title_bottom(Span::styled(format!(" {CHOOSE_LATER} "), Style::new().fg(theme::AMBER)));
    }
    dim_backdrop(frame.buffer_mut(), body);
    cast_shadow(frame.buffer_mut(), body, area);
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(block).style(Style::new().fg(theme::TEXT).bg(theme::SURFACE)), area);
}
