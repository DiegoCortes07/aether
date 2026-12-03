//! The planet in its orbit (bandeja-riel-orbita S10): the head of «Riel · Órbita»'s right column. The medium planet
//! without its sparkles sits in a faint ellipse 28 cells by 13 rows, drawn in half-block pixels on the chat's night;
//! under it, the row of words of the planet's ornaments (`/planet`: the name and the heart, both off by default).
//!
//! The ellipse is where the agents' moons go round (T8). It is drawn, never animated here: nothing in this module moves.
use super::figure;
use super::{Ornaments, NIGHT};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

#[cfg(test)]
mod tests;

/// The orbit's box, in cells and in pixels (two pixel rows per row of cells).
pub(in crate::tui) const COLS: u16 = 28;
pub(in crate::tui) const ROWS: u16 = 13;
/// The ellipse: its centre and its half axes, in pixels.
const CX: f32 = 13.0;
const CY: f32 = 12.0;
const A: f32 = 12.0;
const B: f32 = 11.0;
/// Where the planet's first pixel sits in the box.
const PLANET_AT: (usize, usize) = (1, 6);
/// The orbit's line: barely lighter than the night.
pub(in crate::tui) const TRACK: Color = Color::Rgb(27, 29, 64);

/// The pixel of the ellipse at `angle` (radians, 0 at the right, growing downwards).
pub(in crate::tui) fn point(angle: f32) -> (usize, usize) {
    ((CX + A * angle.cos()).round() as usize, (CY + B * angle.sin()).round() as usize)
}

/// The box's pixels: the ellipse in `TRACK`, the planet over it (its sparkles left out); `None` is the night.
pub(in crate::tui) fn pixels() -> Vec<Vec<Option<Color>>> {
    let (cols, rows) = (usize::from(COLS), 2 * usize::from(ROWS));
    let mut px = vec![vec![None; cols]; rows];
    for step in 0..360 {
        let (x, y) = point(step as f32 / 360.0 * std::f32::consts::TAU);
        if let Some(cell) = px.get_mut(y).and_then(|row| row.get_mut(x)) {
            *cell = Some(TRACK);
        }
    }
    let (left, top) = PLANET_AT;
    for (dy, row) in figure::MEDIUM.iter().enumerate() {
        for (dx, ch) in row.chars().enumerate() {
            if let Some(colour) = (!matches!(ch, 'y' | '*')).then(|| figure::colour(ch)).flatten() {
                px[top + dy][left + dx] = Some(colour);
            }
        }
    }
    px
}

/// Pixels as rows of half-block cells on the night: `▀` for a lit top pixel (over the bottom one's colour, or the
/// night), `▄` for a lit bottom one alone, a blank of night for neither.
pub(in crate::tui) fn half_blocks(px: &[Vec<Option<Color>>]) -> Vec<Line<'static>> {
    let night = Style::new().bg(NIGHT);
    px.chunks(2)
        .map(|pair| {
            let (top, bottom) = (&pair[0], pair.get(1));
            Line::from(
                (0..top.len())
                    .map(|x| match (top[x], bottom.and_then(|row| row[x])) {
                        (Some(a), Some(b)) => Span::styled("▀", Style::new().fg(a).bg(b)),
                        (Some(a), None) => Span::styled("▀", night.fg(a)),
                        (None, Some(b)) => Span::styled("▄", night.fg(b)),
                        (None, None) => Span::styled(" ", night),
                    })
                    .collect::<Vec<_>>(),
            )
        })
        .collect()
}

/// The orbit's rows (`ROWS`), then the row of words of `ornaments` (blank when both are off).
pub(in crate::tui) fn lines(ornaments: Ornaments) -> Vec<Line<'static>> {
    let mut out = half_blocks(&pixels());
    out.push(figure::words(COLS, ornaments));
    out
}
