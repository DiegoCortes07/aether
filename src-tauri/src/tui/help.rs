//! The help window (terminal-manager S10): `?` in navigation or F1 anywhere opens it over the panels; Esc, `q`, `?` or F1
//! close it and the arrows, `j`/`k`, the page keys and the wheel scroll it (`keys` rule 10, `mouse` rule 2). Render layer
//! only: the key machine owns whether it is open and where it is scrolled to.
//!
//! ```text
//! ╭ Ayuda ─────────────────────────────────────────────────────────────────────╮
//! │ Leyenda del radar                                                          │
//! │   ✻ claude               una sesión que trabaja                            │
//! │   …                                                                        │
//! │                                                                            │
//! │ Radar                                                                      │
//! │   q                      salir                                             │
//! │   o                      abrir la terminal seleccionada en un panel        │
//! │   …                                                                        │
//! ╰ Esc, q o ? cierra · ↑ ↓ desplaza ──────────────────────────────── ↓ más ───╯
//! ```
//!
//! One window, two parts: the legend of the radar first (`legend::lines`, its samples drawn by the list's own functions), then
//! every row of the shortcut table (`shortcuts::SHORTCUTS`, the one source of what a key does) under the heading of its
//! context, the contexts in the order they first appear in the table. A key's explanation wraps under its own column when
//! the window is narrow, so nothing is lost; the legend's samples are cut at the edge, like the list. The window is as wide
//! as `MAX_WIDTH` allows, centred in the body between the telemetry bar and the input row, with the lavender halo of a
//! floating window, and as tall as the body leaves it (one row free above and below when there is room). What does not
//! fit scrolls; the bottom border says that there is more above or below.
use super::shortcuts::{self, Shortcut};
use super::{legend, theme};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};
use ratatui::Frame;

#[cfg(test)]
mod tests;

pub(super) const TITLE: &str = "Ayuda";
/// The bottom border: how to close it and how to move in it.
pub(super) const CLOSE_HINT: &str = "Esc, q o ? cierra · ↑ ↓ desplaza";
/// The heading of the legend of the radar.
pub(super) const LEGEND_HEADING: &str = "Leyenda del radar";
/// The widest the window grows, borders included.
const MAX_WIDTH: u16 = 104;
/// The key column never takes more than this many cells; a wider key pushes its explanation right.
const KEYS_MAX: usize = 26;
/// Cells before a key, under its heading.
const INDENT: usize = 2;
/// Cells between the key column and the explanation.
const GAP: usize = 2;

/// The contexts of the table, in the order they first appear in it (the help lists them so).
pub(super) fn contexts() -> Vec<&'static str> {
    let mut seen: Vec<&'static str> = Vec::new();
    for shortcut in shortcuts::SHORTCUTS {
        if !seen.contains(&shortcut.context) {
            seen.push(shortcut.context);
        }
    }
    seen
}

/// A context as a heading: its first letter upper case.
fn heading(context: &str) -> String {
    let mut chars = context.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

fn heading_line(text: String) -> Line<'static> {
    Line::from(Span::styled(text, Style::new().fg(theme::LAVENDER).add_modifier(Modifier::BOLD)))
}

/// `text` in lines of at most `width` cells, broken between words (a word wider than a line is cut into pieces).
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = Vec::new();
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
        let len = line.chars().count();
        if len > 0 && len + 1 + word.chars().count() > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(&word);
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

/// The lines of one shortcut: the key in a bright cap colour, its explanation in readable quiet text from `column` on,
/// wrapped under that column within `width` cells.
fn shortcut_lines(shortcut: &Shortcut, column: usize, width: usize) -> Vec<Line<'static>> {
    let keys = shortcut.keys.chars().count();
    let start = INDENT + column.max(keys) + GAP;
    let room = width.saturating_sub(start).max(8);
    let about = Style::new().fg(theme::NEUTRAL);
    wrap(shortcut.about, room)
        .into_iter()
        .enumerate()
        .map(|(i, text)| {
            let lead = if i == 0 {
                vec![
                    Span::raw(" ".repeat(INDENT)),
                    Span::styled(shortcut.keys, Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD)),
                    Span::raw(" ".repeat(start - INDENT - keys)),
                ]
            } else {
                vec![Span::raw(" ".repeat(start))]
            };
            Line::from(lead.into_iter().chain([Span::styled(text, about)]).collect::<Vec<_>>())
        })
        .collect()
}

/// Every line of the window for an inside `width` cells wide: the legend of the radar under its heading, then each context
/// under its heading with its keys, a blank line between the sections.
pub(super) fn lines(width: usize) -> Vec<Line<'static>> {
    let column = shortcuts::SHORTCUTS.iter().map(|s| s.keys.chars().count()).max().unwrap_or(0).min(KEYS_MAX).min(width / 3);
    let mut out = vec![heading_line(LEGEND_HEADING.to_owned())];
    out.extend(legend::lines());
    for context in contexts() {
        out.push(Line::default());
        out.push(heading_line(heading(context)));
        for shortcut in shortcuts::SHORTCUTS.iter().filter(|s| s.context == context) {
            out.extend(shortcut_lines(shortcut, column, width));
        }
    }
    out
}

/// Where the window sits inside `body` (the area between the telemetry bar and the input row): centred, at most
/// `MAX_WIDTH` wide, and as tall as the body with one row free above and below once the body has more than ten rows.
pub(super) fn area(body: Rect) -> Rect {
    let width = MAX_WIDTH.min(body.width);
    let height = if body.height > 10 { body.height - 2 } else { body.height };
    Rect::new(body.x + (body.width - width) / 2, body.y + (body.height - height) / 2, width, height)
}

/// The inside of the window: its borders and a one-cell margin at each side taken off.
fn inside(area: Rect) -> Rect {
    let width = area.width.saturating_sub(4);
    let height = area.height.saturating_sub(2);
    Rect::new(area.x + 2.min(area.width), area.y + 1.min(area.height), width, height)
}

/// A document the same window shows instead of the help (`h` on the radar: what AETHER sent the selected agent): its
/// title and its text, wrapped to the window, with the same keys to scroll and close it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Doc {
    pub title: String,
    pub text: String,
}

/// The bottom border of a document: how to close it and how to move in it.
pub(super) const DOC_HINT: &str = "Esc o q cierra · ↑ ↓ desplaza";

/// The lines of the window for an inside `width` cells wide: the help, or `doc` wrapped to the width.
fn content(width: usize, doc: Option<&Doc>) -> Vec<Line<'static>> {
    match doc {
        Some(doc) => super::last::wrap(&doc.text, width).into_iter().map(Line::from).collect(),
        None => lines(width),
    }
}

/// How far the window in `body` scrolls and how many rows one page is: what the key machine bounds its scroll with
/// (`State::help_bounds`). `doc`: the document it shows instead of the help.
pub(super) fn bounds(body: Rect, doc: Option<&Doc>) -> (usize, usize) {
    let inner = inside(area(body));
    let room = usize::from(inner.height);
    (content(usize::from(inner.width), doc).len().saturating_sub(room), room.max(1))
}

/// Draws the help window (or `doc` in it) over whatever `body` shows, from row `scroll` of its lines on (clamped to
/// what fits): only the cells of its own window change.
pub(super) fn render(frame: &mut Frame, body: Rect, scroll: usize, doc: Option<&Doc>) {
    let area = area(body);
    let inner = inside(area);
    let lines = content(usize::from(inner.width), doc);
    let room = usize::from(inner.height);
    let (title, hint) = doc.map_or((TITLE, CLOSE_HINT), |d| (d.title.as_str(), DOC_HINT));
    let scroll = scroll.min(lines.len().saturating_sub(room));
    let quiet = Style::new().fg(theme::MUTED);
    let mut block = theme::panel(title, theme::Halo::Lavender).title_bottom(Span::styled(format!(" {hint} "), quiet));
    let more = match (scroll > 0, lines.len() > scroll + room) {
        (true, true) => Some("↑ ↓ más"),
        (true, false) => Some("↑ más"),
        (false, true) => Some("↓ más"),
        (false, false) => None,
    };
    if let Some(more) = more {
        block = block.title_bottom(Line::from(Span::styled(format!(" {more} "), quiet)).right_aligned());
    }
    frame.render_widget(Clear, area);
    frame.render_widget(block.style(Style::new().fg(theme::TEXT).bg(theme::SURFACE)), area);
    let shown: Vec<Line> = lines.into_iter().skip(scroll).take(room).collect();
    frame.render_widget(Paragraph::new(shown).style(Style::new().fg(theme::TEXT).bg(theme::SURFACE)), inner);
}
