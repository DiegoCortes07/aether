//! The planet in its orbit (bandeja-riel-orbita S10, S12): the head of «Riel · Órbita»'s right column. The medium planet
//! without its sparkles sits in a faint ellipse 28 cells by 13 rows, drawn in half-block pixels on the chat's night;
//! under it, the row of words of the planet's ornaments (`/planet`: the name and the heart, both off by default).
//!
//! Every root session of the rail is a moon on the ellipse, and how it looks says what its agent does (`Doing`): a
//! working one is in its brand's colour and goes round, a trail behind it; a resting one is small and dim; one waiting
//! for the user is amber and beats; one that failed is ruby. The one the cursor stands on wears a halo. They move only
//! at the animations' frames (`motion.rs`), which run only while some agent works: with no frame every moon is at its
//! place of rest, and the screen at rest never wakes for the orbit.
use super::figure;
use super::{Ornaments, NIGHT};
use crate::tui::theme;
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
/// The stretch of the orbit a live run has done: cyan, half into the night.
pub(in crate::tui) const ARC: Color = Color::Rgb(56, 117, 144);
/// Animation frames (`motion::FRAME`, 100 ms) in one tick of the orbit: 0.4 s, the prototype's.
const FRAMES_PER_TICK: u64 = 4;
/// Ticks a working moon takes to go round: 48 s.
const TURN_TICKS: f32 = 120.0;
/// How much slower than a working moon a resting one drifts.
const DRIFT: f32 = 0.12;
/// Where the trail of a working moon falls behind it (radians), its nearest pixel first.
const TRAIL: [f32; 4] = [0.12, 0.2, 0.28, 0.36];

/// What a moon says its agent does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::tui) enum Doing {
    /// It rests: a small dim moon that drifts.
    Idle,
    /// It works: a moon in its brand's colour that goes round with a trail.
    Working,
    /// It waits for the user: amber, it beats.
    Waiting,
    /// It failed: ruby.
    Failed,
}

/// One moon: what its agent does, its brand's colour, whether the cursor stands on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::tui) struct Moon {
    pub(in crate::tui) doing: Doing,
    pub(in crate::tui) colour: Color,
    pub(in crate::tui) selected: bool,
}

/// The pixel of the ellipse at `angle` (radians, 0 at the right, growing downwards).
pub(in crate::tui) fn point(angle: f32) -> (usize, usize) {
    ((CX + A * angle.cos()).round() as usize, (CY + B * angle.sin()).round() as usize)
}

/// Where the moon `index` of `count` is at `tick` (fractional): a working one goes round, a resting one drifts, the
/// others stay at their place, which spreads the moons evenly round the ellipse.
fn angle(doing: Doing, index: usize, count: usize, tick: f32) -> f32 {
    let home = index as f32 / count.max(1) as f32 * std::f32::consts::TAU + 0.6;
    let turn = std::f32::consts::TAU / TURN_TICKS;
    match doing {
        Doing::Working => home + tick * turn,
        Doing::Idle => home + tick * turn * DRIFT,
        Doing::Waiting | Doing::Failed => home,
    }
}

/// The box's pixels: the ellipse in `TRACK`, the planet over it (its sparkles left out), then the `moons` at the
/// animation frame `frame` (`None`: every moon at its place of rest, a waiting one lit); `None` is the night. While a
/// live run goes on, `steps` (finished, all) lights the stretch of the ellipse of its finished steps in cyan, from the
/// top round to the right (bandeja-riel-orbita S13).
pub(in crate::tui) fn pixels(moons: &[Moon], frame: Option<u64>, steps: Option<(usize, usize)>) -> Vec<Vec<Option<Color>>> {
    let (cols, rows) = (usize::from(COLS), 2 * usize::from(ROWS));
    let mut px = vec![vec![None; cols]; rows];
    let done = steps.filter(|(_, total)| *total > 0).map_or(0.0, |(done, total)| done as f32 / total as f32);
    for step in 0..360 {
        let turn = step as f32 / 360.0;
        let (x, y) = point((turn - 0.25) * std::f32::consts::TAU);
        // A pixel the end of the round shares with its start stays lit.
        if let Some(cell) = px.get_mut(y).and_then(|row| row.get_mut(x)).filter(|cell| **cell != Some(ARC)) {
            *cell = Some(if turn < done { ARC } else { TRACK });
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
    let mut put = |(x, y): (usize, usize), colour: Color| {
        if let Some(cell) = px.get_mut(y).and_then(|row| row.get_mut(x)) {
            *cell = Some(colour);
        }
    };
    let tick = frame.map_or(0.0, |frame| frame as f32 / FRAMES_PER_TICK as f32);
    // The beat of a waiting moon: lit for two ticks, dim for two; lit when nothing moves.
    let lit = frame.is_none_or(|frame| (frame / FRAMES_PER_TICK) % 4 < 2);
    let mut drawn: Vec<(u8, (usize, usize), Color, bool, bool)> = Vec::new();
    for (index, moon) in moons.iter().enumerate() {
        let at = angle(moon.doing, index, moons.len(), tick);
        let colour = match moon.doing {
            Doing::Waiting if lit => theme::AMBER,
            Doing::Waiting => theme::mix(theme::AMBER, NIGHT, 0.4),
            Doing::Failed => theme::RUBY,
            Doing::Idle => theme::mix(moon.colour, NIGHT, if moon.selected { 0.2 } else { 0.55 }),
            Doing::Working => moon.colour,
        };
        if moon.doing == Doing::Working {
            for (n, back) in TRAIL.iter().enumerate() {
                put(point(at - back), theme::mix(moon.colour, NIGHT, 0.5 + n as f32 * 0.12));
            }
        }
        let rank = match moon.doing {
            Doing::Idle => 0,
            Doing::Working => 1,
            Doing::Failed => 2,
            Doing::Waiting => 3,
        } + if moon.selected { 4 } else { 0 };
        let small = moon.doing == Doing::Idle && !moon.selected;
        let halo = moon.selected || (moon.doing == Doing::Waiting && lit);
        drawn.push((rank, point(at), colour, small, halo));
    }
    // The moons go over the trails: two pixels by two, one for a resting one. Where two cross, the one that needs the
    // user stays on top, and the one the cursor stands on over all.
    drawn.sort_by_key(|moon| moon.0);
    for (_, (x, y), colour, small, halo) in drawn {
        let size = if small { 1 } else { 2 };
        if halo {
            let glow = theme::mix(colour, NIGHT, 0.62);
            for d in 0..size {
                for (hx, hy) in [(x.wrapping_sub(1), y + d), (x + size, y + d), (x + d, y.wrapping_sub(1)), (x + d, y + size)] {
                    put((hx, hy), glow);
                }
            }
        }
        for dy in 0..size {
            for dx in 0..size {
                put((x + dx, y + dy), colour);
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

/// The orbit's rows (`ROWS`) with `moons` at `frame` and the live run's `steps`, then the row of words of
/// `ornaments` (blank when both are off).
pub(in crate::tui) fn lines(ornaments: Ornaments, moons: &[Moon], frame: Option<u64>, steps: Option<(usize, usize)>) -> Vec<Line<'static>> {
    let mut out = half_blocks(&pixels(moons, frame, steps));
    out.push(figure::words(COLS, ornaments));
    out
}
