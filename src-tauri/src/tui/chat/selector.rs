//! The decision selector of the chat (chat-decision-selector S1–S3): what needs the user's decision as numbered buttons
//! inside the conversation, drawn with the universe's own material. Pure: labels, a state and a width in, rows and the
//! cells of each button out. Who owns a selector, what its buttons do and when it closes is the log's and the panel's
//! (`chat.rs`, `panel.rs`); this module only draws one.
//!
//! The picture. A strip of sky (`universe::strip`: the stars the chat's text area was cleared of) and under it the
//! buttons, at most `MAX_BUTTONS`, numbered from 1 without gaps. A button is a planet in a colour of its own
//! (`PLANETS`), ringed where the width allows, the digit that chooses it as a key cap in that colour, and its label:
//!
//! ```text
//!   ·      ⋆      ·    ·     ✦      ·      ⋆
//!  ─●─  1  Sí   ─●─  2  No   ─●─  3  Otra respuesta
//! ```
//!
//! Width. The buttons share one row when they fit in `room`; otherwise each takes rows of its own, its label wrapped
//! under itself (`wrapped`, over `last::wrap`), and the head shrinks with the room: ringed planet, bare planet, the
//! digit alone. No row is ever wider than `room` and two buttons never share a cell; under three cells nothing is drawn.
//!
//! One measure. A label is the model's text and may hold any glyph: emoji joined by zero-width joiners, wide CJK
//! characters, combining accents. Whether the buttons fit, where a label wraps and which cells are a button's are all
//! counted with `cells`, which is ratatui's own width of each grapheme, the one `Paragraph` draws the row with; a
//! button's cells are read off the very spans that are drawn. So the cells that hit a button are the cells the frame
//! shows it on, whatever its label and the labels before it hold.
//!
//! State (`Pick`). Open: every button lit. Chosen: that button stays lit, its cap filled and its label bold, and the
//! others dim. Closed: all dim. Only an open selector takes a key or a click, which is the panel's to decide; the cells
//! of a button (`Hit`) are reported whatever the state.
//!
//! Colour. Every colour is one of `theme::SOURCE` or a mix of two of them, so `/theme` recolours the selector, and the
//! picture is a pure function of its arguments: the same on every frame.
use crate::tui::last;
use crate::tui::theme;
use crate::tui::universe::{self, NIGHT};
use ratatui::buffer::CellWidth;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;

#[cfg(test)]
mod tests;

/// Most buttons a selector has: `1`, `2` and `3`.
pub(super) const MAX_BUTTONS: usize = crate::aether::protocol::MAX_OPTIONS;
/// The answers of an ordinary confirmation card (chat-decision-selector S1a). The first two answer it as typing «sí»
/// and «no» does; the third only gives the input the focus.
pub(super) const CARD_PLAIN: [&str; 3] = ["Sí", "No", "Otra respuesta"];
/// Keep the existing numeric answers (1 yes, 2 no, 3 focus). A launch can be
/// amended in the input; focusing it does not itself answer the question.
pub(super) const LAUNCH: [&str; 3] = ["Confirmar", "Cancelar", "Modificar"];
/// The answers of a dangerous card: «Autorizar» sends the phrase the engine requires, as typing it would (only the
/// user's own press of that button or the typed phrase authorizes a dangerous action, never «sí» or `y`), and «No».
pub(super) const CARD_DANGER: [&str; 2] = ["Autorizar", "No"];

/// How the buttons of a selector are lit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::tui) enum Pick {
    /// It waits for the user: every button is lit and may be chosen.
    #[default]
    Open,
    /// Answered with this button (0 is the first): it stays lit and the others dim.
    Chosen(usize),
    /// Closed without one of its buttons: the user said something else, a new turn started, it was replaced.
    Closed,
}

/// The cells of one button on one row of a drawn selector: `width` cells from column `x` of row `row`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Hit {
    pub(super) row: usize,
    pub(super) x: usize,
    pub(super) width: usize,
    /// Which button: 0 is the one numbered `1`.
    pub(super) button: usize,
}

/// A drawn selector: its rows, top to bottom, none wider than the room it was drawn for, and where its buttons are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Drawn {
    pub(super) rows: Vec<Vec<Span<'static>>>,
    pub(super) hits: Vec<Hit>,
}

/// The planets' colours, one per button: AETHER's lavender, the bright cyan and the pink of the figure's heart, the
/// bright relatives of the three star colours.
const PLANETS: [Color; MAX_BUTTONS] = [theme::LAVENDER, theme::CYAN, universe::RING];
const PLANET: &str = "●";
/// One cell of a planet's ring, on each side of it.
const RING: &str = "─";
/// Blank cells between two buttons that share a row.
const GAP: usize = 3;
/// Narrowest strip of sky: under this a row of stars does not read as one.
const SKY_MIN: usize = 12;

/// What heads a button, by the room there is: the planet with its ring, the planet alone, or only the digit.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Head {
    Ringed,
    Bare,
    Digit,
    /// The digit as a key cap and nothing else: a card's buttons (`draw_caps`).
    Cap,
}

impl Head {
    /// The head of a button that has rows of its own in `room` cells; none when not even a digit and a letter fit.
    fn stacked(room: usize) -> Option<Head> {
        match room {
            0..=2 => None,
            3..=11 => Some(Head::Digit),
            12..=23 => Some(Head::Bare),
            _ => Some(Head::Ringed),
        }
    }

    /// Cells before the label.
    fn width(self) -> usize {
        match self {
            Head::Ringed => 8,
            Head::Bare => 6,
            Head::Digit => 2,
            Head::Cap => 4,
        }
    }
}

/// The styles of one button: its planet, its ring, its key cap and its label; `digit` is the digit where there is no
/// room for a cap, and `blank` the ground between them.
struct Look {
    planet: Style,
    ring: Style,
    cap: Style,
    digit: Style,
    label: Style,
    blank: Style,
}

impl Look {
    /// Button `n` (0 is the first) of a selector in state `pick`, on `ground`. Every colour is a `theme::SOURCE` colour
    /// or a mix of the night with one, never of `ground`, so the themes can recolour it.
    fn of(n: usize, pick: Pick, ground: Color) -> Look {
        let colour = PLANETS[n % PLANETS.len()];
        let on = Style::new().bg(ground);
        let blank = on.fg(theme::TEXT);
        match pick {
            Pick::Open => Look {
                planet: on.fg(colour),
                ring: on.fg(theme::mix(NIGHT, colour, 0.5)),
                cap: Style::new().fg(colour).bg(theme::mix(NIGHT, colour, 0.2)).add_modifier(Modifier::BOLD),
                digit: on.fg(colour).add_modifier(Modifier::BOLD),
                label: blank,
                blank,
            },
            Pick::Chosen(chosen) if chosen == n => Look {
                planet: on.fg(colour),
                ring: on.fg(theme::mix(NIGHT, colour, 0.5)),
                cap: Style::new().fg(NIGHT).bg(colour).add_modifier(Modifier::BOLD),
                digit: on.fg(colour).add_modifier(Modifier::BOLD),
                label: blank.add_modifier(Modifier::BOLD),
                blank,
            },
            // Dim. A quiet label keeps the readable neutral on a card's tint, where the muted grey falls under AA.
            Pick::Chosen(_) | Pick::Closed => Look {
                planet: on.fg(theme::mix(NIGHT, colour, 0.4)),
                ring: on.fg(theme::mix(NIGHT, colour, 0.22)),
                cap: on.fg(theme::mix(NIGHT, colour, 0.5)),
                digit: on.fg(theme::mix(NIGHT, colour, 0.5)),
                label: on.fg(if ground == NIGHT { theme::MUTED } else { theme::NEUTRAL }),
                blank,
            },
        }
    }

    /// The spans before the label of button `n`: `head.width()` cells.
    fn head(&self, n: usize, head: Head) -> Vec<Span<'static>> {
        let digit = n + 1;
        let (space, planet) = (Span::styled(" ", self.blank), Span::styled(PLANET, self.planet));
        let cap = Span::styled(format!(" {digit} "), self.cap);
        match head {
            Head::Ringed => vec![Span::styled(RING, self.ring), planet, Span::styled(RING, self.ring), space.clone(), cap, space],
            Head::Bare => vec![planet, space.clone(), cap, space],
            Head::Digit => vec![Span::styled(digit.to_string(), self.digit), space],
            Head::Cap => vec![cap, space],
        }
    }
}

/// A strip of sky `width` cells wide on `ground`: the universe's stars (`universe::strip`) with blanks between them.
fn sky(width: usize, ground: Color) -> Vec<Span<'static>> {
    let blank = Style::new().fg(theme::TEXT).bg(ground);
    let mut row = Vec::new();
    let mut drawn = 0;
    for (x, glyph, colour) in universe::strip(width) {
        if x > drawn {
            row.push(Span::styled(" ".repeat(x - drawn), blank));
        }
        row.push(Span::styled(glyph, Style::new().fg(colour).bg(ground)));
        drawn = x + 1;
    }
    row
}

/// The cells ratatui draws `text` on when it is one span of a row: its graphemes, each as wide as ratatui itself
/// measures it (`CellWidth`), a zero-width one drawing nothing. This is `Paragraph`'s own arithmetic, grapheme by
/// grapheme, so it is the one measure of this module: what decides whether the buttons fit, where a label wraps and
/// which cells are a button's. Adding the widths of the characters is not it: emoji joined by zero-width joiners or
/// made by a variation selector are one glyph, narrower or wider than their characters add up to.
fn cells(text: &str) -> usize {
    Span::raw(text).styled_graphemes(Style::new()).map(|grapheme| usize::from(grapheme.symbol.cell_width())).sum()
}

/// The cells of the spans of `row`, as they are drawn.
fn row_cells(row: &[Span<'static>]) -> usize {
    row.iter().map(|span| cells(&span.content)).sum()
}

/// `label` as rows of at most `room` cells: the chat's own wrap (`last::wrap`, which counts character by character),
/// and any row that is still drawn wider than `room` cut again glyph by glyph. A glyph wider than `room` is dropped,
/// as `last::wrap` drops it. Rows that draw nothing are left out, but for one: a button always has its first row.
fn wrapped(label: &str, room: usize) -> Vec<String> {
    let mut rows = Vec::new();
    for piece in last::wrap(label, room) {
        if cells(&piece) <= room {
            rows.push(piece);
            continue;
        }
        let (mut row, mut used) = (String::new(), 0);
        let span = Span::raw(piece.as_str());
        for grapheme in span.styled_graphemes(Style::new()) {
            let width = usize::from(grapheme.symbol.cell_width());
            if width > room {
                continue;
            }
            if used + width > room {
                rows.push(std::mem::take(&mut row));
                used = 0;
            }
            row.push_str(grapheme.symbol);
            used += width;
        }
        rows.push(row);
    }
    rows.retain(|row| cells(row) > 0);
    if rows.is_empty() {
        rows.push(String::new());
    }
    rows
}

/// The selector of `labels` (the first `MAX_BUTTONS`) for `room` cells, on `ground`: the night for an answer's
/// options, a card's own tint inside a card.
///
/// A button's cells (`Hit`) are measured on the very spans that are drawn, with the measure that draws them (`cells`):
/// from its planet (or its digit) to the last cell of its label on its first row, and the cells of its label on the
/// rows it wraps to. The blank cells between two buttons, and those a wrapped label is indented by, are no button.
pub(super) fn draw<S: AsRef<str>>(labels: &[S], pick: Pick, room: usize, ground: Color) -> Drawn {
    draw_as(labels, pick, room, ground, false)
}

/// The same buttons as key caps alone, for a card (chat-mejoras S7): the digit in its cap and the label, on one row when
/// they fit and on rows of their own when not. No strip of sky over them and no planets: a card is already a block of
/// its own tint, and what it asks is read better without ornaments around its keys. Rows and cells as `draw` tells
/// them, the first row of buttons being row 0.
pub(super) fn draw_caps<S: AsRef<str>>(labels: &[S], pick: Pick, room: usize, ground: Color) -> Drawn {
    draw_as(labels, pick, room, ground, true)
}

fn draw_as<S: AsRef<str>>(labels: &[S], pick: Pick, room: usize, ground: Color, caps: bool) -> Drawn {
    // The rows over the buttons, and what heads a button that shares its row.
    let (over, ringed) = if caps { (0, Head::Cap) } else { (1, Head::Ringed) };
    let labels: Vec<&str> = labels.iter().take(MAX_BUTTONS).map(AsRef::as_ref).collect();
    let mut drawn = Drawn::default();
    if labels.is_empty() {
        return drawn;
    }
    // One row for all of them when it fits, each behind its ringed planet.
    let inline = labels.iter().map(|label| ringed.width() + cells(label)).sum::<usize>() + GAP * (labels.len() - 1);
    let widest = if inline <= room {
        let mut row = Vec::new();
        for (n, label) in labels.iter().enumerate() {
            let look = Look::of(n, pick, ground);
            if n > 0 {
                row.push(Span::styled(" ".repeat(GAP), look.blank));
            }
            let x = row_cells(&row);
            row.extend(look.head(n, ringed));
            row.push(Span::styled(label.to_string(), look.label));
            drawn.hits.push(Hit { row: over, x, width: button_cells(row_cells(&row) - x, label), button: n });
        }
        let width = row_cells(&row);
        drawn.rows.push(row);
        width
    } else {
        // Rows of its own for each: the label wraps under itself, and every one of its rows is the button.
        let stacked = match room { 0..=2 => None, 3..=5 => Some(Head::Digit), _ => Some(Head::Cap) };
        let Some(head) = (if caps { stacked } else { Head::stacked(room) }) else { return drawn };
        let mut widest = 0;
        for (n, label) in labels.iter().enumerate() {
            let look = Look::of(n, pick, ground);
            for (i, piece) in wrapped(label, room - head.width()).into_iter().enumerate() {
                let mut row = if i == 0 { look.head(n, head) } else { vec![Span::styled(" ".repeat(head.width()), look.blank)] };
                // The first row from its head, a row it wraps to from where its words start.
                let x = if i == 0 { 0 } else { row_cells(&row) };
                row.push(Span::styled(piece.clone(), look.label));
                let width = button_cells(row_cells(&row) - x, &piece);
                if width > 0 {
                    drawn.hits.push(Hit { row: drawn.rows.len() + over, x, width, button: n });
                }
                widest = widest.max(row_cells(&row));
                drawn.rows.push(row);
            }
        }
        widest
    };
    if !caps { drawn.rows.insert(0, sky(widest.max(SKY_MIN).min(room), ground)); }
    drawn
}

/// The cells of a button on a row where its spans take `drawn` cells and end with `label`: all of them, but for the
/// blank that would follow its head when the label draws nothing there (no glyph of it fits).
fn button_cells(drawn: usize, label: &str) -> usize {
    if cells(label) > 0 { drawn } else { drawn.saturating_sub(1) }
}
