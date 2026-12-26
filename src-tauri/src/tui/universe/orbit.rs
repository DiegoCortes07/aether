//! The planet in its orbit (bandeja-riel-orbita S10, S12): the head of «Riel · Órbita»'s right column. The medium planet
//! without its sparkles sits in a faint ellipse 28 cells by 13 rows, drawn in half-block pixels on the chat's night;
//! under it, the row of words of the planet's ornaments (`/planet`: the name and the heart, both off by default).
//!
//! Every root session of the rail is a moon on the ellipse, and how it looks says what its agent does (`Doing`): a
//! working one is in its brand's colour and goes round, a trail behind it; a resting one is one dim pixel, still; one
//! waiting for the user is amber with a halo, still; one that failed is ruby, still. The one the cursor stands on wears
//! a halo.
//!
//! A moon goes round along the orbit's own pixels (`path`), one pixel at a time and centred on the line, so it never
//! leaves it. Where it is depends only on how long its agent has worked (`Travel`): it sets off from where it rests and
//! rests where it stopped, and nothing takes it back to a starting place. The working ones move only at the animations'
//! frames (`motion.rs`), which run only while some agent works: the screen at rest never wakes for the orbit.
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
/// Animation frames (`motion::FRAME`, 100 ms) a working moon stays on one pixel of the orbit: 0.7 s, so it goes round
/// in about three quarters of a minute.
pub(in crate::tui) const FRAMES_PER_STEP: u64 = 7;
/// Pixels of the orbit the trail of a working moon lights behind it, the nearest first.
const TRAIL: usize = 5;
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
    /// It works: a moon in its brand's colour that goes round with a trail.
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

/// The orbit's pixels in the order a moon goes through them: once round from the top, clockwise. The line is one pixel
/// thin all the way (each pixel touches the next by a side or by a corner, and none is the inside of a corner), so a
/// moon that takes them one by one moves evenly and never steps aside.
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

/// How far round one moon is: where it first rested and the frames its agent has worked since.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::tui) struct Leg {
    /// Its first place of rest: an index of `path`.
    home: usize,
    /// The frames it went round in the stretches of work that ended.
    gone: u64,
    /// The frame its stretch of work in course began at; `None` while it is still.
    since: Option<u64>,
}

impl Leg {
    /// A moon that never went round, resting at the pixel `home` of the path.
    #[cfg(test)]
    pub(in crate::tui) fn resting(home: usize) -> Self {
        Leg { home, ..Leg::default() }
    }

    /// The frames it has gone round by `frame` (with no frame, the clock is still: only the stretches that ended).
    fn frames(self, frame: Option<u64>) -> u64 {
        self.gone + self.since.zip(frame).map_or(0, |(since, now)| now.saturating_sub(since))
    }

    /// How far round it is at `frame`, from 0 to 1: from the top, clockwise. Between two pixels of the path too, for a
    /// larger orbit than this one (`designs`).
    pub(in crate::tui) fn turn(self, frame: Option<u64>) -> f64 {
        let len = path().len() as f64;
        ((self.home as f64 + self.frames(frame) as f64 / FRAMES_PER_STEP as f64) / len).fract()
    }

    /// The pixel of the path it is on at `frame`.
    pub(in crate::tui) fn place(self, frame: Option<u64>) -> usize {
        let len = path().len() as u64;
        ((self.home as u64 % len + self.frames(frame) / FRAMES_PER_STEP % len) % len) as usize
    }

    /// The exact half-block pixel occupied by this satellite at `frame`, shared by drawing and mouse hit-testing.
    pub(in crate::tui) fn position(self, frame: Option<u64>) -> (usize, usize) {
        path()[self.place(frame)]
    }
}

/// How far round every moon is, kept by the board from one reading of the sessions to the next. A session is given a
/// place of rest when it is first seen (the pixel farthest from every other moon, so nobody else moves for it); its
/// moon leaves that place only while its agent works, and stays wherever the work stopped.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::tui) struct Travel(HashMap<String, Leg>);

impl Travel {
    /// Notes, at `frame`, the sessions the rail lists and whether each one's agent works (`going`). One that starts
    /// goes on from where its moon is; one that stops leaves it there; one no longer listed is forgotten.
    pub(in crate::tui) fn note<'a>(&mut self, sessions: impl IntoIterator<Item = (&'a str, bool)>, frame: Option<u64>) {
        let sessions: Vec<(&str, bool)> = sessions.into_iter().collect();
        self.0.retain(|id, _| sessions.iter().any(|(listed, _)| listed == id));
        for (id, going) in sessions {
            let mut leg = self.0.get(id).copied().unwrap_or_else(|| Leg { home: self.free_place(frame), ..Leg::default() });
            match (going, leg.since) {
                (true, None) => leg.since = Some(frame.unwrap_or(0)),
                (false, Some(_)) => leg = Leg { gone: leg.frames(frame), since: None, ..leg },
                _ => {}
            }
            self.0.insert(id.to_owned(), leg);
        }
    }

    /// How far round the moon of the session `id` is; one never noted rests at the first place.
    pub(in crate::tui) fn leg(&self, id: &str) -> Leg {
        self.0.get(id).copied().unwrap_or_else(|| Leg { home: Travel::default().free_place(None), ..Leg::default() })
    }

    /// The pixel of the path farthest from every moon at `frame`: the first place when there is none, and the nearest
    /// one after it among equals.
    fn free_place(&self, frame: Option<u64>) -> usize {
        let len = path().len();
        let first = (FIRST_HOME * len as f32) as usize % len;
        let taken: Vec<usize> = self.0.values().map(|leg| leg.place(frame)).collect();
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

/// The box's pixels: the orbit in `TRACK`, the planet over it (its sparkles left out), then the `moons` where they are
/// at the animation frame `frame` (`None`: the clock is still, and so is every moon); `None` is the night. While a
/// live run goes on, `steps` (finished, all) lights the stretch of the orbit of its finished steps in cyan, from the
/// top round to the right (bandeja-riel-orbita S13).
pub(in crate::tui) fn pixels(moons: &[Moon], frame: Option<u64>, steps: Option<(usize, usize)>) -> Vec<Vec<Option<Color>>> {
    let (cols, rows) = (usize::from(COLS), 2 * usize::from(ROWS));
    let mut px = vec![vec![None; cols]; rows];
    let path = path();
    let done = steps.filter(|(_, total)| *total > 0).map_or(0.0, |(done, total)| done as f32 / total as f32) * path.len() as f32;
    for (n, &(x, y)) in path.iter().enumerate() {
        px[y][x] = Some(if (n as f32) < done { ARC } else { TRACK });
    }
    let (left, top) = PLANET_AT;
    for (dy, row) in figure::MEDIUM.iter().enumerate() {
        for (dx, ch) in row.chars().enumerate() {
            if let Some(colour) = (!matches!(ch, 'y' | '*')).then(|| figure::colour(ch)).flatten() {
                px[top + dy][left + dx] = Some(colour);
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
        let at = moon.leg.place(frame);
        let colour = match moon.doing {
            Doing::Waiting => theme::AMBER,
            Doing::Failed => theme::RUBY,
            Doing::Idle => theme::mix(moon.colour, NIGHT, if moon.selected { 0.2 } else { 0.55 }),
            Doing::Working => moon.colour,
        };
        if moon.doing == Doing::Working {
            // The pixels of the orbit it just left, the farthest first so that the nearest stays the brightest.
            for back in (1..=TRAIL).rev() {
                put(path[(at + path.len() - back % path.len()) % path.len()], (0, 0), theme::mix(moon.colour, NIGHT, 0.4 + back as f32 * 0.1));
            }
        }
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
    // The moons go over the trails, each centred on its pixel of the orbit: a pixel and, dimmer, the four round it; one alone
    // for a resting one. Where two cross, the one that needs the user stays on top, and the one the cursor stands on
    // over all.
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

/// The orbit's rows (`ROWS`) with `moons` at `frame` and the live run's `steps`, then the row of words of
/// `ornaments` (blank when both are off).
pub(in crate::tui) fn lines(ornaments: Ornaments, moons: &[Moon], frame: Option<u64>, steps: Option<(usize, usize)>) -> Vec<Line<'static>> {
    let mut out = half_blocks(&pixels(moons, frame, steps));
    out.push(figure::words(COLS, ornaments));
    out
}
