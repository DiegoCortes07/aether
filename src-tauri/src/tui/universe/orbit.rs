//! The planet in its orbit (bandeja-riel-orbita S10, S12): the head of «Riel · Órbita»'s right column. The medium planet
//! without its sparkles sits in a faint ellipse 28 cells by 13 rows, drawn in half-block pixels on the chat's night;
//! under it, the row of words of the planet's ornaments (`/planet`: the name and the heart, both off by default).
//!
//! Every root session of the rail is a moon on the ellipse, and how it looks says what its agent does (`Doing`): a
//! working one is a static, bright body in its brand's colour; a resting one is one dim pixel, still; one
//! waiting for the user is amber with a halo, still; one that failed is ruby, still. The one the cursor stands on wears
//! a halo.
//!
//! A moon rests on a pixel of the orbit (`path`), centred on the line, so it never leaves it. `Travel` allocates each
//! session a stable, well-spaced place by id; work state and elapsed time never move it.
use super::figure;
use super::{Ornaments, NIGHT};
use crate::tui::theme;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use std::collections::HashMap;
use std::sync::OnceLock;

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
pub(in crate::tui) const ARC: Color = Color::Rgb(49, 113, 120);
/// Where the first moon rests, in turns from the top, clockwise: the lower right.
const FIRST_HOME: f32 = 0.35;
/// The pixels round a moon's centre that make its body, and the ring round those that makes its halo.
/// The centre is the moon's colour and the body round it `RIM` of the way into the night, so it reads as a round
/// glow, not as a cross.
const RIM: f32 = 0.35;
const BODY: [(isize, isize); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
const HALO: [(isize, isize); 8] = [(2, 0), (-2, 0), (0, 2), (0, -2), (1, 1), (1, -1), (-1, 1), (-1, -1)];

/// What a moon says its agent does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::tui) enum Doing {
    /// It rests: one dim pixel, still.
    Idle,
    /// It works: a static, bright moon in its brand's colour.
    Working,
    /// It waits for the user: amber with a halo, still.
    Waiting,
    /// It failed: ruby.
    Failed,
}

/// One moon: what its agent does, its brand's colour, whether the cursor stands on it, and how far round it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::tui) struct Moon {
    pub(in crate::tui) doing: Doing,
    pub(in crate::tui) colour: Color,
    pub(in crate::tui) selected: bool,
    pub(in crate::tui) leg: Leg,
}

/// The pixel of the ellipse at `angle` (radians, 0 at the right, growing downwards).
pub(in crate::tui) fn point(angle: f32) -> (usize, usize) {
    ((CX + A * angle.cos()).round() as usize, (CY + B * angle.sin()).round() as usize)
}

/// The orbit's pixels, clockwise from the top. Each touches the next by a side or a corner.
pub(in crate::tui) fn path() -> &'static [(usize, usize)] {
    static PATH: OnceLock<Vec<(usize, usize)>> = OnceLock::new();
    PATH.get_or_init(|| {
        const STEPS: usize = 720;
        let mut round: Vec<(usize, usize)> = Vec::new();
        for step in 0..STEPS {
            let at = point((step as f32 / STEPS as f32 - 0.25) * std::f32::consts::TAU);
            if !round.contains(&at) {
                round.push(at);
            }
        }
        // Rounding leaves a pixel inside some corners, between two that already touch: without it the line is thin.
        let touch = |a: (usize, usize), b: (usize, usize)| a.0.abs_diff(b.0) <= 1 && a.1.abs_diff(b.1) <= 1;
        let mut thin: Vec<(usize, usize)> = Vec::new();
        for (n, &at) in round.iter().enumerate() {
            let next = round[(n + 1) % round.len()];
            if thin.last().is_some_and(|&before| touch(before, next)) {
                continue;
            }
            thin.push(at);
        }
        thin
    })
}

/// The stable place one moon occupies on the orbit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::tui) struct Leg {
    /// Its assigned index in `path`.
    home: usize,
}

impl Leg {
    /// The same position as a fraction of a turn for the larger orbit in the other design.
    pub(in crate::tui) fn turn(self) -> f64 {
        self.place() as f64 / path().len() as f64
    }

    pub(in crate::tui) fn place(self) -> usize {
        self.home % path().len()
    }

    /// The exact half-block pixel shared by drawing and mouse hit-testing.
    pub(in crate::tui) fn position(self) -> (usize, usize) {
        path()[self.place()]
    }
}

/// The board assigns each new session the pixel farthest from the other moons, without moving them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::tui) struct Travel(HashMap<String, Leg>);

impl Travel {
    /// Notes the sessions the rail lists. Work state never changes an allocated place; one no longer listed is forgotten.
    pub(in crate::tui) fn note<'a>(&mut self, sessions: impl IntoIterator<Item = &'a str>) {
        let sessions: Vec<&str> = sessions.into_iter().collect();
        self.0.retain(|id, _| sessions.contains(&id.as_str()));
        for id in sessions {
            if !self.0.contains_key(id) {
                let home = self.free_place();
                self.0.insert(id.to_owned(), Leg { home });
            }
        }
    }

    /// How far round the moon of the session `id` is; one never noted rests at the first place.
    pub(in crate::tui) fn leg(&self, id: &str) -> Leg {
        self.0.get(id).copied().unwrap_or_else(|| Leg { home: Self::first_place() })
    }

    fn first_place() -> usize {
        (FIRST_HOME * path().len() as f32) as usize
    }

    /// The pixel of the path farthest from every moon: the first place when there is none, and the nearest
    /// one after it among equals.
    fn free_place(&self) -> usize {
        let len = path().len();
        let first = Self::first_place();
        let taken: Vec<usize> = self.0.values().map(|leg| leg.place()).collect();
        let apart = |at: usize| taken.iter().map(|&other| at.abs_diff(other).min(len - at.abs_diff(other))).min().unwrap_or(len);
        let mut best = first;
        for at in (0..len).map(|n| (first + n) % len) {
            if apart(at) > apart(best) {
                best = at;
            }
        }
        best
    }
}

/// Static base grid (orbit track + medium planet without live arc or moons), built once per process.
fn base_pixels() -> &'static Vec<Vec<Option<Color>>> {
    static BASE: OnceLock<Vec<Vec<Option<Color>>>> = OnceLock::new();
    BASE.get_or_init(|| {
        let (cols, rows) = (usize::from(COLS), 2 * usize::from(ROWS));
        let mut px = vec![vec![None; cols]; rows];
        for &(x, y) in path() {
            px[y][x] = Some(TRACK);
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
    })
}

/// The box's pixels: the orbit in `TRACK`, the planet over it (its sparkles left out), then the static `moons`; `None` is the night. While a
/// live run goes on, `steps` (finished, all) lights the stretch of the orbit of its finished steps in cyan, from the
/// top round to the right (bandeja-riel-orbita S13).
pub(in crate::tui) fn pixels(moons: &[Moon], steps: Option<(usize, usize)>) -> Vec<Vec<Option<Color>>> {
    let mut px = base_pixels().clone();
    let path = path();
    if let Some((done, total)) = steps.filter(|(_, total)| *total > 0) {
        let arc_end = (done as f32 / total as f32) * path.len() as f32;
        for (n, &(x, y)) in path.iter().enumerate() {
            if (n as f32) < arc_end {
                px[y][x] = Some(ARC);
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
    }
    let mut put = |(x, y): (usize, usize), (dx, dy): (isize, isize), colour: Color| {
        let at = x.checked_add_signed(dx).zip(y.checked_add_signed(dy));
        if let Some(cell) = at.and_then(|(x, y)| px.get_mut(y).and_then(|row| row.get_mut(x))) {
            *cell = Some(colour);
        }
    };
    let mut drawn: Vec<(u8, (usize, usize), Color, bool, bool)> = Vec::new();
    for moon in moons {
        let at = moon.leg.place();
        let colour = match moon.doing {
            Doing::Waiting => theme::AMBER,
            Doing::Failed => theme::RUBY,
            Doing::Idle => theme::mix(moon.colour, NIGHT, if moon.selected { 0.2 } else { 0.55 }),
            Doing::Working => moon.colour,
        };
        let rank = match moon.doing {
            Doing::Idle => 0,
            Doing::Working => 1,
            Doing::Failed => 2,
            Doing::Waiting => 3,
        } + if moon.selected { 4 } else { 0 };
        let small = moon.doing == Doing::Idle && !moon.selected;
        let halo = moon.selected || moon.doing == Doing::Waiting;
        drawn.push((rank, path[at], colour, small, halo));
    }
    // Draw each moon on its assigned pixel. If bodies overlap, attention and selection take priority.
    drawn.sort_by_key(|moon| moon.0);
    for (_, centre, colour, small, halo) in drawn {
        if halo {
            let glow = theme::mix(colour, NIGHT, 0.62);
            for around in HALO {
                put(centre, around, glow);
            }
        }
        put(centre, (0, 0), colour);
        if !small {
            for around in BODY {
                put(centre, around, theme::mix(colour, NIGHT, RIM));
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

/// The orbit's rows (`ROWS`) with static `moons` and the live run's `steps`, then the row of words of
/// `ornaments` (blank when both are off). Cached per thread when inputs are unchanged.
pub(in crate::tui) fn lines(ornaments: Ornaments, moons: &[Moon], steps: Option<(usize, usize)>) -> Vec<Line<'static>> {
    type CacheEntry = (Ornaments, Vec<Moon>, Option<(usize, usize)>, Vec<Line<'static>>);
    thread_local! {
        static ORBIT_CACHE: std::cell::RefCell<Option<CacheEntry>> = const { std::cell::RefCell::new(None) };
    }
    ORBIT_CACHE.with_borrow_mut(|slot| {
        if let Some((c_orn, c_moons, c_steps, lines)) = slot.as_ref() {
            if *c_orn == ornaments && *c_steps == steps && c_moons.as_slice() == moons {
                return lines.clone();
            }
        }
        let mut out = half_blocks(&pixels(moons, steps));
        out.push(figure::words(COLS, ornaments));
        *slot = Some((ornaments, moons.to_vec(), steps, out.clone()));
        out
    })
}
