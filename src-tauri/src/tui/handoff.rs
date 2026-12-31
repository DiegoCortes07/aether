//! The sheet `h` opens on the radar: what AETHER sent the selected agent, laid out to be read (docs/aether-tui.md).
//!
//! ```text
//! ╭ Handoff · selector (c73095) ─────────────────────────────────────────────╮
//! │ ✻ claude  claude-opus-5-5  Aether                                        │
//! │ ────────────────────────┬─────────────────────────────────────────────── │
//! │ ▎Objetivo               │  Objetivo ──────────────────────────────────── ┃
//! │  Contexto               │  Rediseñar la vista del handoff.               ┃
//! │  Petición original      │                                                │
//! │                         │  Contexto ──────────────────────────────────── │
//! ╰──────────────────────────────────────────────────────────────────────────╯
//! ```
//!
//! The file an agent reads is plain Markdown with fixed section names (docs/aether-handoffs.md). Here each of those
//! sections has its Spanish name, the index at the left says where the reader is, the user's own words stand on their
//! own ground and AETHER's fixed paragraphs recede. Nothing of the file is left out but its empty headings; its opening
//! paragraph, the same in every handoff, comes last. A text that is not a handoff (the task a mission typed) is one
//! body without an index. A window too narrow for the index says the section at the right of its first row.
//!
//! Render layer only: the key machine owns the scroll and the section chosen (`keys` rule 10).
use super::{chat, last, theme};
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};
use ratatui::Frame;
use std::cell::RefCell;
use std::rc::Rc;

#[cfg(test)]
pub(in crate::tui) mod tests;

/// The widest the sheet grows, borders included: the index and a full column of prose.
const MAX_WIDTH: u16 = 130;
/// The cells of the index, and the column the text starts at beside it.
const INDEX: u16 = 22;
const BESIDE: u16 = INDEX + 4;
/// Under this width inside the sheet there is no index.
const INDEX_MIN: u16 = 88;
/// The sections of a handoff in the order the file has them: its name there and here, and whether it binds the agent.
const SECTIONS: [(&str, &str, bool); 14] = [
    ("objective", "Objetivo", false),
    ("context", "Contexto", false),
    ("project", "Proyecto", false),
    ("machine", "Máquina virtual", true),
    ("related_agents", "Agentes relacionados", false),
    ("conversation", "Conversación", false),
    ("constraints", "Condiciones", true),
    ("format", "Formato", false),
    ("plan", "Plan", false),
    ("acceptance", "Aceptación", false),
    ("finish", "Cierre", true),
    ("files_read", "Archivos leídos", false),
    ("partial_diff", "Diff parcial", false),
    (REQUEST, "Petición original", false),
];
const REQUEST: &str = "user_request";
/// The paragraph every handoff opens with.
const OPENING: &str = "Encabezado";
const BINDING: &str = " obligatorio";
/// What `Aether::sent_request` ends a text with when it did not read all of it.
const CUT: &str = "\n[truncado]";

/// The agent the text was sent to, as the radar knows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Who {
    pub(crate) agent: String,
    pub(crate) source: Option<String>,
    pub(crate) model: Option<String>,
    pub(crate) project: Option<String>,
}

/// A text AETHER sent an agent, and the rows it was last laid out as.
#[derive(Clone, Debug, Default)]
pub(crate) struct Doc {
    pub(crate) title: String,
    pub(crate) text: String,
    pub(crate) who: Option<Who>,
    /// Keyed by the whole inner width, before reserving space for an optional index.
    laid: RefCell<Option<(u16, Rc<Page>)>>,
}

impl PartialEq for Doc {
    fn eq(&self, other: &Self) -> bool {
        (&self.title, &self.text, &self.who) == (&other.title, &other.text, &other.who)
    }
}

impl Doc {
    pub(crate) fn new(title: String, text: String, who: Option<Who>) -> Self {
        Self { title, text, who, laid: RefCell::default() }
    }

    fn page(&self, width: u16) -> Rc<Page> {
        let mut laid = self.laid.borrow_mut();
        match &*laid {
            Some((of, page)) if *of == width => page.clone(),
            _ => {
                let page = Rc::new(page(&self.text, width));
                *laid = Some((width, page.clone()));
                page
            }
        }
    }
}

/// The rows of a text and its sections: the name of each and the row its heading is on.
#[derive(Debug)]
struct Page {
    beside: u16,
    rows: Vec<Line<'static>>,
    sections: Vec<(&'static str, usize)>,
}

/// What the key machine bounds its moves with: how far the sheet scrolls, the rows of a page, where each section starts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Measure {
    pub(crate) bounds: (usize, usize),
    pub(crate) sections: Vec<usize>,
}

/// The section the reader is in: the one at the top of the view, and the last one once there is nothing below.
pub(crate) fn section_at(sections: &[usize], scroll: usize, max: usize) -> usize {
    if max > 0 && scroll >= max {
        return sections.len().saturating_sub(1);
    }
    sections.iter().rposition(|start| *start <= scroll).unwrap_or(0)
}

// ---------- the text ----------

const GROUND: ratatui::style::Color = theme::SURFACE;

fn on(colour: ratatui::style::Color) -> Style {
    Style::new().fg(colour).bg(GROUND)
}

/// The fence a Markdown line opens, optionally followed by a language/info string (`>= 3` markers), and its length.
fn fence_open(line: &str) -> Option<(char, usize)> {
    let trimmed = line.trim_end_matches(['\n', '\r']);
    let ch = trimmed.chars().next()?;
    if ch != '~' && ch != '`' { return None; }
    let len = trimmed.chars().take_while(|c| *c == ch).count();
    (len >= 3 && (ch == '~' || !trimmed[len..].contains('`'))).then_some((ch, len))
}

fn fence_closes(line: &str, ch: char, min: usize) -> bool {
    let trimmed = line.trim_end_matches(['\n', '\r']);
    let len = trimmed.chars().take_while(|c| *c == ch).count();
    len >= min && trimmed[len..].trim().is_empty()
}

/// The sections of `text`, each with its place in `SECTIONS` (`None`: the opening paragraph, or a text that is no
/// handoff). A heading counts only in the order the file writes them, and nothing after the user's request is one: a
/// line of a brief or of a request that looks like a heading stays where it was written, and so does anything inside a
/// fenced block (the attached chat's own turns or a code sample).
fn split(text: &str) -> Vec<(Option<usize>, String)> {
    let Some(body) = text.trim_start().strip_prefix("# AETHER handoff\n") else { return vec![(None, text.to_owned())] };
    let mut parts = vec![(None, String::new())];
    let mut fence: Option<(char, usize)> = None;
    for line in body.split_inclusive('\n') {
        if let Some((ch, min)) = fence {
            if fence_closes(line, ch, min) { fence = None; }
            parts.last_mut().expect("the opening").1.push_str(line);
            continue;
        }
        if let Some((ch, min)) = fence_open(line) {
            fence = Some((ch, min));
            parts.last_mut().expect("the opening").1.push_str(line);
            continue;
        }
        let last = parts.iter().rev().find_map(|(at, _)| *at);
        let heading = line.strip_prefix("## ").map(str::trim_end)
            .filter(|_| last.is_none_or(|at: usize| SECTIONS[at].0 != REQUEST))
            .and_then(|name| SECTIONS.iter().position(|(known, ..)| *known == name))
            .filter(|at| last.is_none_or(|last| *at > last));
        match heading {
            Some(at) => parts.push((Some(at), String::new())),
            None => parts.last_mut().expect("the opening").1.push_str(line),
        }
    }
    parts.rotate_left(1);
    parts.retain(|(_, body)| !body.trim().is_empty());
    parts
}

fn page(text: &str, width: u16) -> Page {
    let text = text.replace('\r', "").replace('\t', "    ");
    let (text, cut) = text.strip_suffix(CUT).map_or((text.as_str(), false), |whole| (whole, true));
    let parts = split(text);
    // Section count is known before wrapping. A plain request must not alternate between
    // a speculative narrow page and a full-width one on every draw, key or click.
    let beside = if parts.len() >= 2 && width >= INDEX_MIN { BESIDE } else { 0 };
    let width = usize::from(width - beside).max(1);
    let mut page = Page { beside, rows: Vec::new(), sections: Vec::new() };
    if let [(None, body)] = parts.as_slice() {
        page.rows = markdown(body, width);
    } else {
        for (at, body) in parts {
            let (name, label, binds) = at.map_or(("", OPENING, false), |at| SECTIONS[at]);
            if !page.rows.is_empty() {
                page.rows.extend([Line::default(), Line::default()]);
            }
            page.sections.push((label, page.rows.len()));
            page.rows.push(heading(label, binds, width));
            page.rows.extend(match name {
                "" | "finish" => receded(markdown(&body, width)),
                "files_read" => files(&body, width),
                "partial_diff" => diff(&body, width),
                REQUEST => request(&body, width),
                _ => markdown(&body, width),
            });
        }
    }
    if cut {
        page.rows.extend([Line::default(), Line::from(Span::styled("El texto sigue: es demasiado largo para mostrarlo entero.", on(theme::AMBER)))]);
    }
    page
}

/// A section's name on its own rule.
fn heading(label: &'static str, binds: bool, width: usize) -> Line<'static> {
    let note = if binds && width >= label.chars().count() + BINDING.len() + 8 { BINDING } else { "" };
    let rule = width.min(chat::READ_MAX).saturating_sub(label.chars().count() + 1 + note.len());
    Line::from(vec![
        Span::styled(label, on(theme::LAVENDER).add_modifier(Modifier::BOLD)),
        Span::styled(format!(" {}", "─".repeat(rule)), on(theme::FAINT)),
        Span::styled(note, on(theme::MUTED)),
    ])
}

fn markdown(body: &str, width: usize) -> Vec<Line<'static>> {
    chat::markdown(body.trim_matches('\n').trim_end(), width, chat::Paper::flush(GROUND))
}

/// What AETHER writes the same in every handoff, a tone under the rest.
fn receded(mut rows: Vec<Line<'static>>) -> Vec<Line<'static>> {
    for span in rows.iter_mut().flat_map(|row| &mut row.spans) {
        if span.style.fg == Some(theme::TEXT) {
            span.style = span.style.fg(theme::MUTED);
        }
    }
    rows
}

/// `- folder/name` rows with the name lit and its folder quiet.
fn files(body: &str, width: usize) -> Vec<Line<'static>> {
    let mut rows = Vec::new();
    for line in body.trim().lines() {
        let Some(path) = line.strip_prefix("- ").map(str::trim).filter(|path| Span::raw(*path).width() + 2 <= width) else {
            rows.extend(markdown(line, width));
            continue;
        };
        let name = path.rfind(['/', '\\']).map_or(0, |at| at + 1);
        rows.push(Line::from(vec![
            Span::styled("• ", on(theme::LAVENDER)),
            Span::styled(path[..name].to_owned(), on(theme::MUTED)),
            Span::styled(path[name..].to_owned(), on(theme::TEXT)),
        ]));
    }
    rows
}

/// The lines of a diff on the ground of code, the added and the removed ones in their colour.
fn diff(body: &str, width: usize) -> Vec<Line<'static>> {
    let room = width.saturating_sub(2).max(1);
    let mut rows = Vec::new();
    for line in body.trim_matches('\n').trim_end().lines() {
        let colour = match line.as_bytes() {
            [b'+', b'+', b'+', ..] | [b'-', b'-', b'-', ..] | [b'@', b'@', ..] => theme::MUTED,
            [b'+', ..] => theme::EMERALD,
            [b'-', ..] => theme::RUBY,
            _ => theme::NEUTRAL,
        };
        rows.extend(cut(line, room).into_iter().map(|piece| block_row(piece, room, Style::new().fg(colour).bg(chat::CODE_BG), None)));
    }
    rows
}

/// `line` in pieces of at most `room` cells, its spaces kept.
fn cut(line: &str, room: usize) -> Vec<String> {
    let mut pieces = vec![String::new()];
    let mut used = 0;
    for c in line.chars() {
        let w = Span::raw(c.to_string()).width();
        if used + w > room && used > 0 {
            pieces.push(String::new());
            used = 0;
        }
        used += w;
        pieces.last_mut().expect("a piece").push(c);
    }
    pieces
}

/// One row of a block with a ground of its own, `room` cells of `text` between its margins; `bar`: the colour of its edge.
fn block_row(text: String, room: usize, style: Style, bar: Option<ratatui::style::Color>) -> Line<'static> {
    let pad = room.saturating_sub(Span::raw(text.as_str()).width()) + 1;
    let edge = bar.map_or(Span::styled(" ", style), |colour| Span::styled("▎", style.fg(colour)));
    Line::from(vec![edge, Span::styled(text, style), Span::styled(" ".repeat(pad), style)])
}

/// The user's own words as they were sent, on the ground the chat gives them, then what AETHER says about them.
fn request(body: &str, width: usize) -> Vec<Line<'static>> {
    let lines: Vec<&str> = body.trim_matches('\n').split('\n').collect();
    let is_fence = |line: &&str| line.len() >= 3 && line.bytes().all(|b| b == b'~');
    let Some(open) = lines.iter().position(|line| is_fence(&line)) else { return markdown(body, width) };
    let close = lines.iter().rposition(|line| *line == lines[open]).filter(|close| *close > open).unwrap_or(lines.len());
    let room = width.min(chat::READ_MAX).saturating_sub(2).max(1);
    let mut rows: Vec<Line<'static>> = last::wrap(&lines[open + 1..close].join("\n"), room)
        .into_iter().map(|row| block_row(row, room, Style::new().fg(theme::TEXT).bg(theme::USER_BG), Some(theme::LAVENDER))).collect();
    let about: Vec<&str> = lines[..open].iter().chain(lines.get(close + 1..).unwrap_or_default()).copied().collect();
    let about = about.join("\n");
    if !about.trim().is_empty() {
        rows.push(Line::default());
        rows.extend(receded(markdown(&about, width)));
    }
    rows
}

// ---------- the sheet ----------

/// Where the sheet sits inside `body`: centred, with one row free above and below once there is room.
pub(super) fn area(body: Rect) -> Rect {
    let width = MAX_WIDTH.min(body.width);
    let height = if body.height > 10 { body.height - 2 } else { body.height };
    Rect::new(body.x + (body.width - width) / 2, body.y + (body.height - height) / 2, width, height)
}

/// The parts of the sheet; one that is not on screen is empty.
struct Parts {
    area: Rect,
    /// Who it was sent to; the rule is on the row after it.
    head: Rect,
    index: Rect,
    text: Rect,
}

/// The parts for `doc` and its page share the same index and wrapping decision.
fn laid(body: Rect, doc: &Doc) -> (Parts, Rc<Page>) {
    let area = area(body);
    let inner = Rect::new(area.x + 2.min(area.width), area.y + 1.min(area.height), area.width.saturating_sub(4), area.height.saturating_sub(2));
    let top = if inner.height >= 8 { 2 } else { 0 };
    let under = Rect { y: inner.y + top, height: inner.height - top, ..inner };
    let page = doc.page(inner.width);
    let beside = page.beside;
    let parts = Parts {
        area,
        head: Rect { height: top.min(1), ..inner },
        index: Rect { width: beside.min(INDEX), ..under },
        text: Rect { x: under.x + beside, width: under.width - beside, ..under },
    };
    (parts, page)
}

pub(super) fn measure(body: Rect, doc: &Doc) -> Measure {
    let (parts, page) = laid(body, doc);
    let room = usize::from(parts.text.height);
    Measure { bounds: (page.rows.len().saturating_sub(room), room.max(1)), sections: page.sections.iter().map(|(_, start)| *start).collect() }
}

/// The first section the index lists, so `here` is on it.
fn index_top(height: u16, here: usize) -> usize {
    (here + 1).saturating_sub(usize::from(height))
}

/// The section of the index at `at`, with the reader in `here`.
pub(super) fn index_at(body: Rect, doc: &Doc, here: usize, at: Position) -> Option<usize> {
    let (parts, page) = laid(body, doc);
    let row = parts.index.contains(at).then(|| usize::from(at.y - parts.index.y) + index_top(parts.index.height, here))?;
    (row < page.sections.len()).then_some(row)
}

/// Draws the sheet over whatever `body` shows, from row `scroll` on, with section `here` lit in the index.
pub(super) fn render(frame: &mut Frame, body: Rect, doc: &Doc, scroll: usize, here: usize) {
    let (parts, page) = laid(body, doc);
    let room = usize::from(parts.text.height);
    let max = page.rows.len().saturating_sub(room);
    let scroll = scroll.min(max);
    let here = here.min(page.sections.len().saturating_sub(1));
    frame.render_widget(Clear, parts.area);
    frame.render_widget(theme::panel(&doc.title, theme::Halo::Lavender).style(on(theme::TEXT)), parts.area);
    head(frame, &parts, &page, doc, here);
    index(frame.buffer_mut(), &parts, &page, here);
    let shown: Vec<Line> = page.rows.iter().skip(scroll).take(room).cloned().collect();
    frame.render_widget(Paragraph::new(shown).style(on(theme::TEXT)), parts.text);
    thumb(frame.buffer_mut(), &parts, scroll, max);
}

/// The agent, its model and its project; at the right, with no index to say it, the section on screen.
fn head(frame: &mut Frame, parts: &Parts, page: &Page, doc: &Doc, here: usize) {
    if parts.head.height == 0 {
        return;
    }
    let mut spans = Vec::new();
    if let Some(who) = &doc.who {
        let id = theme::identity_of(&who.agent, who.source.as_deref());
        spans.push(Span::styled(format!("{} {}", id.icon, theme::display_name(&who.agent, who.source.as_deref())), on(id.color).add_modifier(Modifier::BOLD)));
        for (part, colour) in [(&who.model, theme::NEUTRAL), (&who.project, theme::MUTED)] {
            spans.extend(part.as_ref().map(|part| Span::styled(format!("   {part}"), on(colour))));
        }
    }
    frame.render_widget(Paragraph::new(Line::from(spans)).style(on(theme::TEXT)), parts.head);
    if let Some((label, _)) = page.sections.get(here).filter(|_| parts.index.width == 0) {
        let place = format!("  {label}  {}/{}", here + 1, page.sections.len());
        let w = (place.chars().count() as u16).min(parts.head.width);
        let at = Rect { x: parts.head.right() - w, width: w, ..parts.head };
        frame.render_widget(Paragraph::new(Span::styled(place, on(theme::NEUTRAL))), at);
    }
    let buf = frame.buffer_mut();
    for x in parts.head.x..parts.head.right() {
        let joint = parts.index.width > 0 && x == parts.index.right() + 1;
        buf[(x, parts.head.y + 1)].set_symbol(if joint { "┬" } else { "─" }).set_fg(theme::FAINT);
    }
}

fn index(buf: &mut Buffer, parts: &Parts, page: &Page, here: usize) {
    if parts.index.width == 0 {
        return;
    }
    for y in parts.index.y..parts.index.bottom() {
        buf[(parts.index.right() + 1, y)].set_symbol("│").set_fg(theme::FAINT);
    }
    let top = index_top(parts.index.height, here);
    for (y, (i, (label, _))) in (parts.index.y..parts.index.bottom()).zip(page.sections.iter().enumerate().skip(top)) {
        let (mark, style) = if i == here { ("▎", on(theme::TEXT).add_modifier(Modifier::BOLD)) } else { (" ", on(theme::MUTED)) };
        buf.set_line(parts.index.x, y, &Line::from(vec![Span::styled(mark, on(theme::FOCUS)), Span::styled(*label, style)]), parts.index.width);
    }
}

/// Where the view is in the text, on the right border.
fn thumb(buf: &mut Buffer, parts: &Parts, scroll: usize, max: usize) {
    let height = usize::from(parts.text.height);
    if max == 0 || height < 3 {
        return;
    }
    let size = (height * height / (height + max)).clamp(1, height - 1);
    let top = scroll * (height - size) / max;
    for row in top..top + size {
        buf[(parts.area.right() - 1, parts.text.y + row as u16)].set_symbol("┃");
    }
}

#[cfg(test)]
#[test]
fn a_labelled_fence_keeps_inner_headings_and_releases_later_sections() {
    let parts = split("# AETHER handoff\n\n## context\n\n```rust\n## project\n```\n\n## project\n\nActual project\n\n## machine\n\nVM\n\n## finish\n\nDone\n");
    assert_eq!(parts.iter().filter_map(|(at, _)| at.map(|i| SECTIONS[i].0)).collect::<Vec<_>>(), ["context", "project", "machine", "finish"]);
    assert!(parts[0].1.contains("```rust\n## project\n```"));
    assert!(parts[1].1.contains("Actual project"));
}
