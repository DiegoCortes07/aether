//! The universe behind AETHER's panel (T16c; S22): a deep night colour on every cell, sparse stars and AETHER's figure.
//! Render layer only and static: the stars are a pure function of the cell (`x`, `y`), so the sky is the same on every
//! redraw and for every panel size, and nothing animates (no timer, no extra redraw).
//!
//! The figure. `SPRITES` in ui/aether-render.js (:250-257) holds only the five agents and the Gentle Shell rose, and no
//! AETHER orb exists there to pin against, so this is a design of the TUI: a small planet with a ring, 12×8 pixels drawn
//! as 12 columns × 4 rows of half blocks like `sprite.rs` (`p` body `#bc96ff`, the lavender of the `agy` identity and of
//! AETHER's label; `h` light side, `d` shadow side, `r` ring, `.` empty). Unlike `sprite.rs`, a transparent pixel takes the
//! night colour as background, never the terminal's own, so the panel stays one sheet.
//!
//! Placement (`layout`). The figure goes top right, one column in from the border, when the area is at least `MIN_WIDTH` ×
//! `MIN_HEIGHT`. The header (name and state) sits to its left on the same rows and the messages start below it, so text
//! never covers the figure. Smaller areas have no figure: one header row, messages below.
use super::sprite::{Sprite, COLS, PIXEL_ROWS};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

#[cfg(test)]
mod tests;

pub(super) const NIGHT: Color = Color::Rgb(12, 14, 32);
/// Dim lavender, cyan and pink: stars never compete with the text.
pub(super) const STAR_COLORS: [Color; 3] = [Color::Rgb(124, 106, 178), Color::Rgb(78, 138, 170), Color::Rgb(176, 104, 146)];
pub(super) const BODY: Color = Color::Rgb(0xbc, 0x96, 0xff);
pub(super) const RING: Color = Color::Rgb(255, 150, 210);
const LIGHT: Color = Color::Rgb(0xe0, 0xd0, 0xff);
const SHADOW: Color = Color::Rgb(0x6a, 0x52, 0xa8);

/// Smallest area that gets the figure.
pub(super) const MIN_WIDTH: u16 = 30;
pub(super) const MIN_HEIGHT: u16 = 8;
/// Text rows of the figure.
pub(super) const FIGURE_ROWS: u16 = (PIXEL_ROWS / 2) as u16;

const PLANET: Sprite = ["....hhpp....", "..hhhppppp..", ".hhpppppppd.", "rrrrrrrrrrrr", ".pppppppddd.", "..ppppdddd..", "...pddddd...", "....dddd...."];

/// Stars per thousand cells.
const STAR_PER_MILLE: u32 = 35;

/// A well-mixed 32-bit hash of the cell.
fn mix(x: u16, y: u16) -> u32 {
    let mut h = u32::from(x).wrapping_mul(0x9E37_79B1) ^ u32::from(y).wrapping_mul(0x85EB_CA6B).rotate_left(13);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^ (h >> 15)
}

/// The star at a cell, if any: mostly `·`, some `⋆`, few `✦`, in one of the dim colours.
fn star(x: u16, y: u16) -> Option<(&'static str, Color)> {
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
/// shift when the panel is resized.
pub(super) fn paint(buf: &mut Buffer, area: Rect) {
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

/// The planet as `FIGURE_ROWS` lines of `COLS` half-block cells over the night.
pub(super) fn figure_lines() -> Vec<Line<'static>> {
    let colour = |ch: char| match ch {
        'p' => Some(BODY),
        'h' => Some(LIGHT),
        'd' => Some(SHADOW),
        'r' => Some(RING),
        _ => None,
    };
    let pixel = |row: usize, col: usize| PLANET[row].chars().nth(col).and_then(colour);
    (0..PIXEL_ROWS / 2)
        .map(|line| {
            let spans = (0..COLS)
                .map(|col| match (pixel(2 * line, col), pixel(2 * line + 1, col)) {
                    (Some(top), Some(bottom)) => Span::styled("▀", Style::new().fg(top).bg(bottom)),
                    (Some(top), None) => Span::styled("▀", Style::new().fg(top).bg(NIGHT)),
                    (None, Some(bottom)) => Span::styled("▄", Style::new().fg(bottom).bg(NIGHT)),
                    (None, None) => Span::styled(" ", Style::new().bg(NIGHT)),
                })
                .collect::<Vec<_>>();
            Line::from(spans)
        })
        .collect()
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

pub(super) fn layout(area: Rect) -> Parts {
    if area.width >= MIN_WIDTH && area.height >= MIN_HEIGHT {
        let figure = Rect::new(area.x + area.width - COLS as u16 - 1, area.y, COLS as u16, FIGURE_ROWS);
        return Parts {
            figure: Some(figure),
            head: Rect::new(area.x, area.y, figure.x - area.x, FIGURE_ROWS),
            body: Rect::new(area.x, area.y + FIGURE_ROWS, area.width, area.height - FIGURE_ROWS),
        };
    }
    let head = Rect::new(area.x, area.y, area.width, area.height.min(1));
    Parts { figure: None, head, body: Rect::new(area.x, area.y + head.height, area.width, area.height - head.height) }
}
