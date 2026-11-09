//! Read-only provider modal (T8d; S10). Lists the engines the assistant knows (`assistant::engine::capabilities`, the one
//! fixed table the desktop also serves) and moves a cursor over them. It never changes a setting: choosing is T10.
//!
//! The terminal has no providers and no Memory, so two facts are deliberately unknown here: DeepSeek's readiness
//! (read as «Disponibilidad no comprobada.», never «Sin clave.») and the current selection (fixed copy, no «(actual)»).

use super::keys::Dir;
use super::theme;
use crate::assistant::engine::{capabilities, EngineCapability};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};
use ratatui::Frame;

#[cfg(test)]
mod tests;

pub(super) const SELECTION_UNKNOWN: &str = "Selección actual: no disponible en la terminal";
pub(super) const CHOOSE_LATER: &str = "Cambiar llega con /provider (T10)";
const AVAILABLE: &str = "Disponible";
const UNAVAILABLE: &str = "No disponible";
const UNCHECKED: &str = "Disponibilidad no comprobada.";
/// The modal never grows wider than this (cells, borders included).
const MAX_WIDTH: u16 = 64;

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
}

impl Default for Picker {
    /// The terminal's picker: readiness unchecked, selection unknown.
    fn default() -> Self {
        Self::new(&capabilities(None), None)
    }
}

impl Picker {
    pub(super) fn new(caps: &[EngineCapability], current: Option<&str>) -> Self {
        Self { rows: caps.iter().map(row).collect(), current: current.map(str::to_owned), cursor: 0, chose: false }
    }

    pub(super) fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Back to the first engine with no footer (every time the modal opens).
    pub(super) fn reset(&mut self) {
        self.cursor = 0;
        self.chose = false;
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

    /// Enter: only shows the footer. Nothing is chosen or saved (T10).
    pub(super) fn choose(&mut self) {
        self.chose = true;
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
        let gutter = if i == self.cursor { "> " } else { "  " };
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

/// Where the modal sits inside `body`: centred, at most `MAX_WIDTH` wide, and as tall as its text needs (never taller than `body`).
pub(super) fn modal_area(body: Rect, picker: &Picker) -> Rect {
    let width = body.width.min(MAX_WIDTH);
    let inner = usize::from(width.saturating_sub(2));
    let height = u16::try_from(2 + picker.rows.len() + wrap(&picker.selection(), inner).len()).unwrap_or(u16::MAX).min(body.height);
    Rect::new(body.x + (body.width - width) / 2, body.y + (body.height - height) / 2, width, height)
}

/// One engine row as drawn (S19): the text of `row_text` clipped to `width`, with the label (and its «(actual)» mark)
/// in the provider's brand colour; the cursor row is bold on the subtle selection background (never REVERSED).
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
    let gutter_style = if selected { Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD) } else { Style::new() };
    let line = Line::from(vec![
        Span::styled(gutter.iter().collect::<String>(), gutter_style),
        Span::styled(label.iter().collect::<String>(), Style::new().fg(color).add_modifier(weight)),
        Span::raw(rest.iter().collect::<String>()),
    ]);
    if selected { line.style(Style::new().bg(theme::SELECTED_BG)) } else { line }
}

/// Draws the modal inside `body` (the area between the HUD and the input row); nothing is drawn outside the returned area.
pub(super) fn render(frame: &mut Frame, body: Rect, picker: &Picker) {
    let area = modal_area(body, picker);
    let inner = usize::from(area.width.saturating_sub(2));
    let mut lines: Vec<Line> = (0..picker.rows.len()).map(|i| row_line(picker, i, inner)).collect();
    lines.extend(wrap(&picker.selection(), inner).into_iter().map(|l| Line::styled(l, Style::new().add_modifier(Modifier::DIM))));
    let mut block = theme::block("Proveedor");
    if picker.chose {
        block = block.title_bottom(Span::styled(CHOOSE_LATER, Style::new().add_modifier(Modifier::DIM)));
    }
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(block), area);
}
