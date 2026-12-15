//! The one look of every list where something is chosen: the windows of `/model`, `/effort`, `/resume` and the other
//! command lists and the choice of agent and model before a launch (`provider`), the new-terminal window of `n`
//! (`picker`) and the popups of `/` and `@` (`commands`). Drawing only: what is listed, where the cursor is and what a
//! key does belong to each of them.
//!
//! A row reads from left to right in aligned columns: the cursor's `❯`, the brand of what it stands for, its name in the
//! bright ink, what is said of it in quiet columns, and its marks at the right edge («✓ actual», «★ para interfaz»). The
//! row under the cursor sits on the selection tint from border to border. Colour says one thing each: gold is what is in
//! use, cyan what was asked for, emerald what is recommended or ready, amber what needs something.
//!
//! An agent is told by its own colour (`Brand`). A window about one agent wears it on its border, its title, the cursor's
//! mark and its meters. A row that stands for an agent wears it on its icon and its name; a model wears its agent's icon
//! and keeps its name in the bright ink. A window about no agent keeps the lavender halo and the cyan mark.
//!
//! The text never touches the border: it starts `PAD` cells in and ends `EDGE` cells before the other side, and whatever
//! a window says above and below its rows starts on that same column.
//!
//! Every width is counted in display cells, so a title with wide characters keeps the columns in place.
use super::{last, theme};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Block;

#[cfg(test)]
mod tests;

/// Where the text of a row starts: a free cell, the cursor's mark and a space.
pub(super) const PAD: usize = 3;
/// The free cells at the right end of a row.
pub(super) const EDGE: usize = 2;
/// The free cells between two columns of a window, and of a popup (one line per row, many rows).
const GAP: usize = 3;
const TIGHT: usize = 2;
/// The free cells between two marks of a row.
const MARK_GAP: usize = 2;
/// The narrowest a quiet column gets before it is dropped whole.
const LEAST: usize = 10;
/// The narrowest a long name gets while there is still something to say after it.
const NAME_LEAST: usize = 32;
/// What joins the keys of a legend, as the hint constants write them.
const DOT: &str = " · ";

/// A run of text and its colour.
pub(super) type Ink = (String, Color);

/// The icon of an agent, an engine or a provider and its colour.
pub(super) type Brand = (&'static str, Color);

/// The display cells `text` takes.
pub(super) fn cells(text: &str) -> usize {
    Span::raw(text).width()
}

/// The display cells a run of inks takes.
fn wide(inks: &[Ink]) -> usize {
    inks.iter().map(|(text, _)| cells(text)).sum()
}

/// `text` cut to `width` cells, ending in «…» when something was dropped.
pub(super) fn clip(text: &str, width: usize) -> String {
    cut(&[(text.to_owned(), theme::TEXT)], width, false).into_iter().map(|(text, _)| text).collect()
}

/// `inks` cut to `width` cells with a «…» where something was dropped: at its end, or at its start when what matters is
/// how it `ends` (a path: its last folder names it).
fn cut(inks: &[Ink], width: usize, ends: bool) -> Vec<Ink> {
    if wide(inks) <= width {
        return inks.to_vec();
    }
    let Some(room) = width.checked_sub(1) else { return Vec::new() };
    let all: Vec<(char, Color)> = inks.iter().flat_map(|(text, ink)| text.chars().map(|c| (c, *ink))).collect();
    let mut kept = Vec::new();
    let mut used = 0;
    let mut take = |&(c, ink): &(char, Color)| {
        used += last::cells(c);
        let fits = used <= room;
        if fits { kept.push((c, ink)); }
        fits
    };
    if ends { let _ = all.iter().rev().all(&mut take); } else { let _ = all.iter().all(&mut take); }
    let edge = kept.last().map_or(theme::MUTED, |&(_, ink)| ink);
    kept.push(('…', edge));
    if ends { kept.reverse(); }
    let mut out: Vec<Ink> = Vec::new();
    for (c, ink) in kept {
        match out.last_mut().filter(|(_, last)| *last == ink) {
            Some((text, _)) => text.push(c),
            None => out.push((c.to_string(), ink)),
        }
    }
    out
}

/// The icon of a brand and its colour, as the theme in use can be read in it: what `theme::identity` says, with the two direct APIs wearing the brand of their
/// maker and anything unknown in the neutral ink (the identity's own fallback is a named colour no theme repaints).
pub(super) fn brand(key: &str) -> Brand {
    let key = match key {
        "anthropic-api" => "claude",
        "openai-api" => "openai",
        key => key,
    };
    let ink = theme::identity_ink(key);
    (theme::identity(key).icon, if ink == Color::Cyan { theme::NEUTRAL } else { ink })
}

/// A small meter of two cells per step: `filled` of `of`, the filled ones in `ink`.
pub(super) fn meter(filled: usize, of: usize, ink: Color) -> Vec<Ink> {
    let part = |steps: usize, ink| (steps > 0).then(|| ("━━".repeat(steps), ink));
    let filled = filled.min(of);
    [part(filled, ink), part(of - filled, theme::FAINT)].into_iter().flatten().collect()
}

/// One row of a list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Item {
    /// One cell before the name, in its colour; the other rows of the list keep the place free.
    pub(super) icon: Option<Brand>,
    pub(super) name: Vec<Ink>,
    /// What is said of it, a column each; an empty one keeps its place.
    pub(super) cells: Vec<Vec<Ink>>,
    /// Its marks, at the right edge. A list too narrow for them keeps the glyph of each («✓», «★»).
    pub(super) marks: Vec<Ink>,
    /// A name that does not fit keeps its end instead of its start.
    pub(super) ends: bool,
}

impl Item {
    pub(super) fn new(name: impl Into<String>) -> Self {
        Self { name: vec![(name.into(), theme::TEXT)], ..Self::default() }
    }

    /// A row named by a path or a `provider/model`: its last part is the name, what comes before is quiet, and a long
    /// one keeps its end.
    pub(super) fn path(name: &str) -> Self {
        let at = name.trim_end_matches(['/', '\\']).rfind(['/', '\\']).map_or(0, |at| at + 1);
        let (before, last) = name.split_at(at);
        let name = [(before, theme::MUTED), (last, theme::TEXT)].into_iter().filter(|(text, _)| !text.is_empty()).map(|(text, ink)| (text.to_owned(), ink)).collect();
        Self { name, ends: true, ..Self::default() }
    }

    /// A row that stands for an agent: its icon, and its name in its colour. What stands for none («auto», in the neutral
    /// ink) keeps its name bright.
    pub(super) fn of_agent(mut self, brand: Brand) -> Self {
        self.icon = Some(brand);
        if brand.1 != theme::NEUTRAL {
            for (_, ink) in &mut self.name { *ink = brand.1; }
        }
        self
    }

    /// The colour of the cursor's mark on this row: the one of the agent its window is about (`accent`), else the one of
    /// the agent the row stands for, else cyan.
    pub(super) fn mark(&self, accent: Option<Color>) -> Color {
        accent.or(self.icon.map(|(_, ink)| ink).filter(|ink| *ink != theme::NEUTRAL)).unwrap_or(theme::CYAN)
    }

    /// A quiet column after the ones it has.
    pub(super) fn cell(mut self, text: impl Into<String>) -> Self {
        self.cells.push(vec![(text.into(), theme::MUTED)]);
        self
    }

    /// Its marks with only the glyph of the ones that have one.
    fn glyphs(&self) -> Vec<Ink> {
        self.marks.iter().filter_map(|(text, ink)| {
            let first = text.chars().next().filter(|c| !c.is_alphanumeric())?;
            Some((first.to_string(), *ink))
        }).collect()
    }
}

/// The cells a row's marks take, the space between them included.
fn marks_width(marks: &[Ink]) -> usize {
    wide(marks) + MARK_GAP * marks.len().saturating_sub(1)
}

/// The widths of a list's columns, the same for every row of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Columns {
    icon: bool,
    name: usize,
    cells: Vec<usize>,
    marks: usize,
    glyphs: usize,
    gap: usize,
    /// A name wider than its column is drawn whole and pushes what follows on its own row.
    pushes: bool,
    /// The marks are drawn as their glyphs alone: the list is too narrow for their words.
    pub(super) short: bool,
}

impl Columns {
    pub(super) fn of(items: &[Item]) -> Self {
        let mut columns = Self { gap: GAP, ..Self::default() };
        for item in items {
            columns.icon |= item.icon.is_some();
            columns.name = columns.name.max(wide(&item.name));
            columns.marks = columns.marks.max(marks_width(&item.marks));
            columns.glyphs = columns.glyphs.max(marks_width(&item.glyphs()));
            for (i, cell) in item.cells.iter().enumerate() {
                if columns.cells.len() == i { columns.cells.push(0); }
                columns.cells[i] = columns.cells[i].max(wide(cell));
            }
        }
        columns
    }

    /// The columns of a popup: closer together, and the name's no wider than `name`. A longer name is still drawn whole
    /// and pushes only its own row.
    pub(super) fn popup(mut self, name: usize) -> Self {
        self.gap = TIGHT;
        self.pushes = true;
        self.name = self.name.min(name);
        self
    }

    fn mark_width(&self) -> usize {
        if self.short { self.glyphs } else { self.marks }
    }

    /// The cells a row needs for every column whole.
    pub(super) fn width(&self) -> usize {
        let quiet: usize = self.cells.iter().filter(|w| **w > 0).map(|w| w + self.gap).sum();
        let marks = self.mark_width();
        PAD + if self.icon { 2 } else { 0 } + self.name + quiet + if marks > 0 { marks + self.gap } else { 0 } + EDGE
    }

    /// The columns in `width` cells. The end of a long name and the last column give way first; then the free cells
    /// between columns, the words of the marks and the other columns; then whole columns, from the last one; a short name
    /// is the last thing cut.
    pub(super) fn fit(mut self, width: usize) -> Self {
        let tight = self.gap.min(TIGHT);
        for (gap, short, all) in [(self.gap, false, false), (tight, false, false), (tight, true, false), (tight, false, true), (tight, true, true)] {
            let mut tried = Self { gap, short, ..self.clone() };
            let mut over = tried.width().saturating_sub(width);
            let mut give = |cells: &mut usize, least: usize| {
                let given = over.min(cells.saturating_sub(least));
                *cells -= given;
                over -= given;
            };
            give(&mut tried.name, NAME_LEAST);
            for cell in tried.cells.iter_mut().rev().take(if all { usize::MAX } else { 1 }) { give(cell, LEAST); }
            if over == 0 { return tried; }
        }
        (self.gap, self.short) = (tight, true);
        self.name = self.name.min(NAME_LEAST);
        for i in (0..self.cells.len()).rev() {
            if self.width() <= width { return self; }
            self.cells[i] = 0;
        }
        self.name = self.name.saturating_sub(self.width().saturating_sub(width)).max(1);
        self
    }
}

/// The spans of one row, written from left to right.
struct Pen {
    spans: Vec<Span<'static>>,
    at: usize,
    selected: bool,
}

impl Pen {
    /// Moves to cell `x`, never back.
    fn to(&mut self, x: usize) {
        if x > self.at {
            self.spans.push(Span::raw(" ".repeat(x - self.at)));
            self.at = x;
        }
    }

    /// Writes `inks` in at most `room` cells. The muted ink is lifted on the selection tint, where it would be too dim.
    fn write(&mut self, inks: &[Ink], room: usize, ends: bool, weight: Modifier) {
        for (text, ink) in cut(inks, room, ends) {
            let ink = if self.selected && ink == theme::MUTED { theme::NEUTRAL } else { ink };
            self.at += cells(&text);
            self.spans.push(Span::styled(text, Style::new().fg(ink).add_modifier(weight)));
        }
    }
}

/// One row as drawn: `width` cells, its columns where `columns` puts them, the last one free to use the room the marks of
/// this row leave. `cursor`: the colour of the cursor's mark, on the row it is on.
pub(super) fn line(item: &Item, columns: &Columns, cursor: Option<Color>, width: usize) -> Line<'static> {
    let selected = cursor.is_some();
    let mut pen = Pen { spans: Vec::new(), at: 0, selected };
    if let Some(ink) = cursor {
        pen.to(1);
        pen.write(&[("❯".to_owned(), ink)], width.saturating_sub(1), false, Modifier::BOLD);
    }
    let marks = if columns.short { item.glyphs() } else { item.marks.clone() };
    let marks_from = width.saturating_sub(EDGE + marks_width(&marks));
    // Where the name and the columns end: a space before the marks of this row, when it has any.
    let end = if marks.is_empty() { marks_from } else { marks_from.saturating_sub(MARK_GAP) };
    if let Some((icon, ink)) = item.icon.filter(|_| PAD < end) {
        pen.to(PAD);
        pen.write(&[(icon.to_owned(), ink)], 1, false, Modifier::empty());
    }
    let mut from = PAD + if columns.icon { 2 } else { 0 };
    pen.to(from.min(end));
    let name = if columns.pushes || item.cells.iter().all(|cell| wide(cell) == 0) { end.saturating_sub(from) } else { end.saturating_sub(from).min(columns.name) };
    pen.write(&item.name, name, item.ends, if selected { Modifier::BOLD } else { Modifier::empty() });
    from += columns.name + columns.gap;
    let last = item.cells.iter().rposition(|cell| wide(cell) > 0);
    for (i, cell) in item.cells.iter().enumerate() {
        let column = columns.cells.get(i).copied().unwrap_or(0);
        if column == 0 && wide(cell) > 0 {
            // No room for what is said: a mark of its own tells that there was something.
            let start = from.min(end.saturating_sub(1)).max(pen.at + 1);
            if start < end {
                pen.to(start);
                pen.write(&[("…".to_owned(), theme::MUTED)], 1, false, Modifier::empty());
            }
            break;
        }
        if column == 0 { continue; }
        let start = from.max(pen.at + columns.gap);
        let room = end.saturating_sub(start);
        if wide(cell) > 0 && room > 1 {
            pen.to(start);
            pen.write(cell, if last == Some(i) { room } else { room.min(column) }, false, Modifier::empty());
        }
        from += column + columns.gap;
    }
    for (i, mark) in marks.iter().enumerate() {
        let start = if i == 0 { marks_from } else { pen.at + MARK_GAP };
        // A name cut to the last cell still leaves the glyph of its first mark.
        if start < pen.at { break; }
        pen.to(start);
        pen.write(std::slice::from_ref(mark), width.saturating_sub(start), false, if mark.1 == theme::MUTED { Modifier::empty() } else { Modifier::BOLD });
    }
    pen.to(width);
    let line = Line::from(pen.spans);
    if selected { line.style(Style::new().bg(theme::SELECTED_BG)) } else { line }
}

/// A line a window says above or below its rows, starting on the column of their names.
pub(super) fn indented(mut line: Line<'static>) -> Line<'static> {
    line.spans.insert(0, Span::raw(" ".repeat(PAD)));
    line
}

/// The cells a line above or below the rows has in a window of `width` cells.
pub(super) fn text_width(width: usize) -> usize {
    width.saturating_sub(PAD + EDGE).max(1)
}

/// A typed field: its prompt in cyan, the end of the text (where the cursor is) and a cursor bar after it.
pub(super) fn field(prompt: &str, text: &str, width: usize) -> Line<'static> {
    let room = width.saturating_sub(cells(prompt) + 1);
    let mut from = text.chars().count();
    let mut used = 0;
    for c in text.chars().rev() {
        used += last::cells(c);
        if used > room { break; }
        from -= 1;
    }
    Line::from(vec![
        Span::styled(prompt.to_owned(), Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD)),
        Span::styled(text.chars().skip(from).collect::<String>(), Style::new().fg(theme::TEXT)),
        Span::styled("▏", Style::new().fg(theme::CYAN)),
    ])
}

/// The keys of a window for its bottom border, from a hint like «Enter guarda · Esc vuelve»: each key in the bright
/// neutral ink, its word quiet. Only whole keys are said: what `width` cells cannot hold goes from the end.
pub(super) fn legend(hints: &str, width: usize) -> Line<'static> {
    let mut spans = Vec::new();
    let mut used = 2;
    for hint in hints.split(DOT).filter(|hint| !hint.is_empty()) {
        let joined = if spans.is_empty() { 0 } else { cells(DOT) };
        if used + joined + cells(hint) > width { break; }
        used += joined + cells(hint);
        if joined > 0 { spans.push(Span::styled(DOT, Style::new().fg(theme::FAINT))); }
        let (key, word) = hint.split_once(' ').unwrap_or((hint, ""));
        spans.push(Span::styled(key.to_owned(), Style::new().fg(theme::NEUTRAL).add_modifier(Modifier::BOLD)));
        spans.push(Span::styled(format!(" {word}"), Style::new().fg(theme::MUTED)));
    }
    if !spans.is_empty() {
        spans.insert(0, Span::raw(" "));
        spans.push(Span::raw(" "));
    }
    Line::from(spans)
}

/// The frame of a selection window `width` cells wide: its halo and its title in the colour of the agent it is about
/// (`accent`; lavender when it is about none), its keys on the bottom border and, when the list does not fit, which row
/// the cursor is on of how many (`place`) at the right of the title.
pub(super) fn frame(title: &str, keys: &str, place: Option<(usize, usize)>, width: u16, accent: Option<Color>) -> Block<'static> {
    let room = usize::from(width).saturating_sub(2);
    let place = place.map(|(at, total)| format!(" {at}/{total} ")).filter(|place| cells(place) + LEAST <= room).unwrap_or_default();
    let mut block = theme::panel_in(&clip(title, room.saturating_sub(cells(&place) + 2)), accent.unwrap_or(theme::FOCUS));
    if !place.is_empty() {
        block = block.title_top(Line::styled(place, Style::new().fg(theme::MUTED)).right_aligned());
    }
    let keys = legend(keys, room);
    if keys.spans.is_empty() { block } else { block.title_bottom(keys) }
}

/// The thumb of a list that does not fit, on the right border of `area`: `shown` rows drawn from screen row `y`, the
/// first one being row `top` of `total`. Nothing when every row is shown.
pub(super) fn thumb(buf: &mut Buffer, area: Rect, y: u16, top: usize, shown: usize, total: usize) {
    if shown == 0 || shown >= total || area.width == 0 {
        return;
    }
    let len = (shown * shown / total).max(1);
    let (hidden, travel) = (total - shown, shown - len);
    // At an end only when the list is.
    let from = match top.min(hidden) {
        0 => 0,
        at if at == hidden => travel,
        at => (at * travel / hidden).max(1).min(travel.saturating_sub(1)),
    };
    for row in from..from + len {
        let at = (area.right() - 1, y.saturating_add(u16::try_from(row).unwrap_or(u16::MAX)));
        if let Some(cell) = buf.cell_mut(at) {
            cell.set_symbol("┃").set_fg(theme::TEXT);
        }
    }
}
