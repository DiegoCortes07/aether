//! The universe behind AETHER's panel (T16c; T17b, S23): a deep night colour on every cell, sparse stars and AETHER's
//! figure. Render layer only and static: the stars are a pure function of the cell (`x`, `y`), so the sky is the same on
//! every redraw and for every panel size, and nothing animates (no timer, no extra redraw).
//!
//! The sky. About 3.5 % of the cells hold a dim `·`, `⋆` or `✦`; on top of that, about 0.3 % hold a bright `✦` heart with
//! four dim `·` arms (a small cross of five cells). Every cell keeps the night background, text included, so the text
//! stays readable; the stars are foreground only.
//!
//! The figure (`figure.rs`). `LARGE` is 24 columns × 8 text rows (24×16 pixels): a shaded lavender planet with a glow
//! halo, a tilted ring and satellite sparkles. `SMALL` is the 12×4 ringed planet of T16c. A transparent pixel takes the
//! night colour as background, never the terminal's own, so the panel stays one sheet.
//!
//! Placement (`layout`). The figure goes top right, one column in from the border; the header (the state; the name is the block title) sits to its
//! left on the same rows and the messages start below it, so text never covers the figure:
//!
//! | area (width × height)                    | figure          | header rows | messages get                |
//! |------------------------------------------|-----------------|-------------|-----------------------------|
//! | ≥ `LARGE_MIN_WIDTH` 53 × ≥ `LARGE_MIN_HEIGHT` 14 | `LARGE` 24×8 | 8           | ≥ 6 rows, header ≥ 28 wide  |
//! | ≥ `MIN_WIDTH` 30 × ≥ `MIN_HEIGHT` 8      | `SMALL` 12×4    | 4           | ≥ 4 rows, header ≥ 17 wide  |
//! | smaller                                  | none            | 1           | the rest                    |
//!
//! The first row is for a panel that asks for `Figure::Large` only (a conversation with no message yet). One that asks
//! for `Figure::Small` (a conversation with a message, tui-constelacion S6) gets the small planet in an area of any size
//! that fits it, so its header is four rows and the messages get the rest.
//!
//! `paint` draws the sky and then the figure in the rectangle `layout` gave, so the text and the figure follow one
//! decision and a caller needs no separate figure step.
mod figure;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};

#[cfg(test)]
mod tests;

pub(super) const NIGHT: Color = Color::Rgb(12, 14, 32);
/// Dim lavender, cyan and pink: stars never compete with the text.
pub(super) const STAR_COLORS: [Color; 3] = [Color::Rgb(124, 106, 178), Color::Rgb(78, 138, 170), Color::Rgb(176, 104, 146)];
/// The heart of a bright star.
pub(super) const BRIGHT_STAR: Color = Color::Rgb(230, 220, 255);
#[cfg(test)]
pub(super) const BODY: Color = figure::BODY;
#[cfg(test)]
pub(super) const RING: Color = figure::RING;

/// Smallest area that gets the small figure.
pub(super) const MIN_WIDTH: u16 = 30;
pub(super) const MIN_HEIGHT: u16 = 8;
/// Smallest area that gets the large figure: the header needs 28 columns left of it (the hint line is 25) and the
/// messages at least 6 rows below it.
pub(super) const LARGE_MIN_WIDTH: u16 = 53;
pub(super) const LARGE_MIN_HEIGHT: u16 = 14;

/// Stars per thousand cells, and bright-star hearts per thousand cells.
const STAR_PER_MILLE: u32 = 35;
const BRIGHT_PER_MILLE: u32 = 3;

/// A well-mixed 32-bit hash of the cell.
fn mix(x: u16, y: u16) -> u32 {
    let mut h = u32::from(x).wrapping_mul(0x9E37_79B1) ^ u32::from(y).wrapping_mul(0x85EB_CA6B).rotate_left(13);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^ (h >> 15)
}

/// Whether a bright star has its heart at the cell (a different hash from the dim stars').
fn heart(x: u16, y: u16) -> bool {
    mix(x ^ 0x5bd1, y ^ 0x2a6f) % 1000 < BRIGHT_PER_MILLE
}

/// The star at a cell, if any: a bright heart or one of its arms, else mostly `·`, some `⋆`, few `✦`, in a dim colour.
fn star(x: u16, y: u16) -> Option<(&'static str, Color)> {
    if heart(x, y) {
        return Some(("✦", BRIGHT_STAR));
    }
    let arm = x.checked_sub(1).is_some_and(|l| heart(l, y)) || heart(x.wrapping_add(1), y) || y.checked_sub(1).is_some_and(|u| heart(x, u)) || heart(x, y.wrapping_add(1));
    if arm {
        return Some(("·", STAR_COLORS[0]));
    }
    let h = mix(x, y);
    if h % 1000 >= STAR_PER_MILLE {
        return None;
    }
    let glyph = match (h / 1000) % 10 {
        0..=6 => "·",
        7 | 8 => "⋆",
        _ => "✦",
    };
    Some((glyph, STAR_COLORS[((h / 10_000) % 3) as usize]))
}

/// Night on every cell of `area` and the stars over it. Cells are identified by their offset in `area`, so the sky does not
/// shift when the panel is resized. The radar draws its constellations over this same sky (tui-constelacion S3).
pub(super) fn paint_sky(buf: &mut Buffer, area: Rect) {
    let area = area.intersection(buf.area);
    for y in area.y..area.y + area.height {
        for x in area.x..area.x + area.width {
            let cell = &mut buf[(x, y)];
            match star(x - area.x, y - area.y) {
                Some((glyph, color)) => cell.set_symbol(glyph).set_style(Style::new().fg(color).bg(NIGHT)),
                None => cell.set_symbol(" ").set_style(Style::new().bg(NIGHT)),
            };
        }
    }
}

/// The sky over `area` and, where `parts` (the `layout` of that area) has one, the figure over the sky.
pub(super) fn paint(buf: &mut Buffer, area: Rect, parts: &Parts) {
    paint_sky(buf, area);
    let Some(rect) = parts.figure else { return };
    let sprite: &[&str] = if rect.width == figure::LARGE_COLS { &figure::LARGE } else { &figure::SMALL };
    for (dy, line) in figure::lines(sprite).iter().enumerate() {
        for (dx, span) in line.spans.iter().enumerate() {
            let (x, y) = (rect.x + dx as u16, rect.y + dy as u16);
            if rect.contains((x, y).into()) && buf.area.contains((x, y).into()) {
                buf[(x, y)].set_symbol(&span.content).set_style(span.style);
            }
        }
    }
}

/// Where each part of the panel goes inside `area`.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Parts {
    pub(super) figure: Option<Rect>,
    /// Name and state, beside the figure.
    pub(super) head: Rect,
    /// The conversation, below the header and the figure.
    pub(super) body: Rect,
}

/// The largest figure a panel asks for; whether it fits is the area's to say (`layout`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Figure {
    /// The large planet where there is room for it, else the small one: a conversation with no message yet.
    Large,
    /// The small planet whatever the room, so the conversation gets the rows the large one would take.
    Small,
}

/// The one place that decides the figure: its rectangle, if any, and where the text goes around it.
pub(super) fn layout(area: Rect, largest: Figure) -> Parts {
    let size = if largest == Figure::Large && area.width >= LARGE_MIN_WIDTH && area.height >= LARGE_MIN_HEIGHT {
        Some((figure::LARGE_COLS, figure::LARGE_ROWS))
    } else if area.width >= MIN_WIDTH && area.height >= MIN_HEIGHT {
        Some((figure::SMALL_COLS, figure::SMALL_ROWS))
    } else {
        None
    };
    if let Some((cols, rows)) = size {
        let figure = Rect::new(area.x + area.width - cols - 1, area.y, cols, rows);
        return Parts {
            figure: Some(figure),
            head: Rect::new(area.x, area.y, figure.x - area.x, rows),
            body: Rect::new(area.x, area.y + rows, area.width, area.height - rows),
        };
    }
    let head = Rect::new(area.x, area.y, area.width, area.height.min(1));
    Parts { figure: None, head, body: Rect::new(area.x, area.y + head.height, area.width, area.height - head.height) }
}
