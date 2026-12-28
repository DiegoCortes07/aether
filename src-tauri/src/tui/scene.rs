//! What the designs Órbita, Horizonte and Colonia (`interface`, `designs`) are painted with: a sheet over part of the
//! frame that takes half-cell pixels, braille dots and words, and the few functions of light and noise the visual
//! prototype of 2026-12 is made of (`planet`, `horizon`, `colony`).
//!
//! Colours. A scene is a gradient between tones that no constant of `theme` stands for, so it is painted with the final
//! colours of the theme in use (`theme::tones`) and every cell of it is noted (`theme::keep`): `theme::repaint` leaves
//! those alone. What the rest of the TUI draws over a scene (words, windows, marks) is recoloured as always.
//!
//! Pixels. A cell is two square pixels, `▀` with the upper one as its ink and the lower one as its ground. A word over
//! pixels sits on the mean of the two (`Sheet::mark`, `Sheet::under`), so it reads as printed on the picture.
//!
//! Movement. A scene is a pure function of its size, the theme and `time`, which only goes on at the animations' frames
//! (`motion`) and stays where it was while there are none: a screen at rest is still, and nothing jumps when it wakes.
//! What would change many cells by almost nothing (the breath of the sun, the turn of the planet) moves in steps, so an
//! animation frame writes few cells to the terminal.
use super::theme::{self, Tones};
use super::universe::NIGHT;
use super::{commands, motion, sprite};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;

pub(super) mod colony;
pub(super) mod horizon;
pub(super) mod planet;

#[cfg(test)]
mod tests;

/// A cell as two pixels: the upper one is its ink, the lower one its ground.
const HALF: &str = "▀";
/// The first braille glyph (no dots); the next 255 are every way of filling its two columns of four.
pub(super) const BRAILLE: u32 = 0x2800;
/// The bit of each braille dot, by row and column.
pub(super) const DOTS: [[u32; 2]; 4] = [[1, 8], [2, 16], [4, 32], [64, 128]];
const WHITE: Color = Color::Rgb(255, 255, 255);

// ---------- Time ----------

/// Most frames `time` goes on at once: after a rest the clock comes back far ahead, and the scene does not follow it.
const LEAP: u64 = 5;

thread_local! {
    /// The last animation frame a scene was drawn at, and the frames scenes have moved for.
    static CLOCK: std::cell::Cell<(u64, u64)> = const { std::cell::Cell::new((0, 0)) };
}

/// Seconds the scenes have been moving for at the animation frame `phase`. With no frame (nothing works) it is where it
/// was. Asked again for the same frame it says the same, so a click is tested against what was drawn.
pub(super) fn time(phase: Option<u64>) -> f64 {
    CLOCK.with(|clock| {
        let (seen, mut gone) = clock.get();
        if let Some(now) = phase {
            gone += now.saturating_sub(seen).min(LEAP);
            clock.set((now, gone));
        }
        gone as f64 * motion::FRAME_MS as f64 / 1000.0
    })
}

// ---------- Light and noise ----------

/// `a` moved `t` (0 to 1) of the way towards `b`.
fn mix(a: Color, b: Color, t: f64) -> Color {
    theme::mix(a, b, t as f32)
}

/// The colour at `v` (0 to 1) of a ramp of evenly spaced stops.
pub(super) fn ramp(stops: &[Color], v: f64) -> Color {
    let at = v.clamp(0.0, 1.0) * (stops.len() - 1) as f64;
    let stop = (at as usize).min(stops.len() - 2);
    mix(stops[stop], stops[stop + 1], at - stop as f64)
}

/// A number from 0 to 1 that depends only on its point: every frame and every size draws the same sky.
fn hash(x: i32, y: i32) -> f64 {
    let h = x.wrapping_mul(374_761_393).wrapping_add(y.wrapping_mul(668_265_263)) as u32;
    let h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    f64::from(h ^ (h >> 16)) / 4_294_967_296.0
}

/// `hash` between the points of a grid, without a corner.
fn noise(x: f64, y: f64) -> f64 {
    let (i, j) = (x.floor(), y.floor());
    let (u, v) = (x - i, y - j);
    let (s, t) = (u * u * (3.0 - 2.0 * u), v * v * (3.0 - 2.0 * v));
    let (i, j) = (i as i32, j as i32);
    let (a, b, c, d) = (hash(i, j), hash(i + 1, j), hash(i, j + 1), hash(i + 1, j + 1));
    a + (b - a) * s + (c - a) * t + (a - b - c + d) * s * t
}

// ---------- The sheet ----------

/// A rectangle of the frame as something to paint on. Every coordinate counts from its corner, in cells or in pixels
/// (two rows of pixels per row of cells); what falls out of it is not drawn.
pub(super) struct Sheet<'a> {
    buf: &'a mut Buffer,
    area: Rect,
}

/// A picture of half-cell pixels kept between frames: the cells it covers, with their upper and their lower pixel.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Picture {
    cells: Vec<(u16, u16, Color, Color)>,
}

impl Picture {
    /// The picture of `width` columns by the rows `rows` whose pixel at (x, y) is `paint`'s; `None` is the ground.
    fn of(width: u16, rows: std::ops::Range<u16>, ground: Color, paint: impl Fn(i32, i32) -> Option<Color>) -> Self {
        let mut cells = Vec::with_capacity(usize::from(width) * rows.len());
        for y in rows {
            for x in 0..width {
                let at = i32::from(y) * 2;
                match (paint(i32::from(x), at), paint(i32::from(x), at + 1)) {
                    (None, None) => {}
                    (upper, lower) => cells.push((x, y, upper.unwrap_or(ground), lower.unwrap_or(ground))),
                }
            }
        }
        Self { cells }
    }
}

/// A colour of the frame as the theme in use shows it.
fn shown(colour: Color) -> Color {
    if colour == Color::Reset { theme::tones().bg } else { theme::drawn(colour) }
}

impl<'a> Sheet<'a> {
    pub(super) fn new(buf: &'a mut Buffer, area: Rect) -> Self {
        let area = area.intersection(buf.area);
        Self { buf, area }
    }

    pub(super) fn width(&self) -> i32 {
        i32::from(self.area.width)
    }

    pub(super) fn height(&self) -> i32 {
        i32::from(self.area.height)
    }

    /// The cell of the frame at (x, y) of the sheet.
    fn at(&self, x: i32, y: i32) -> Option<(u16, u16)> {
        let inside = (0..self.width()).contains(&x) && (0..self.height()).contains(&y);
        inside.then(|| (self.area.x + x as u16, self.area.y + y as u16))
    }

    /// The two pixels of a cell, in final colours: both are its ground unless a scene painted it.
    fn pixels(&self, x: u16, y: u16) -> (Color, Color) {
        let cell = &self.buf[(x, y)];
        let (ink, ground) = theme::kept(x, y, cell);
        let lower = if ground { cell.bg } else { shown(cell.bg) };
        (if ink && cell.symbol() == HALF { cell.fg } else { lower }, lower)
    }

    fn write(&mut self, x: u16, y: u16, symbol: &str, ink: Color, ground: Color) {
        self.buf[(x, y)].set_symbol(symbol).set_style(Style::new().fg(ink).bg(ground).remove_modifier(Modifier::all()));
        theme::keep(x, y, Some(ink), Some(ground));
    }

    fn write_pixels(&mut self, x: u16, y: u16, upper: Color, lower: Color) {
        self.write(x, y, if upper == lower { " " } else { HALF }, upper, lower);
    }

    /// One pixel, `alpha` of it over what is there.
    pub(super) fn px(&mut self, x: i32, py: i32, colour: Color, alpha: f64) {
        let Some((x, y)) = self.at(x, py.div_euclid(2)).filter(|_| alpha > 0.0) else { return };
        let (mut upper, mut lower) = self.pixels(x, y);
        let pixel = if py.rem_euclid(2) == 0 { &mut upper } else { &mut lower };
        *pixel = mix(*pixel, colour, alpha);
        self.write_pixels(x, y, upper, lower);
    }

    /// One braille dot, two per column and four per row of cells, on a cell with nothing but dots in it.
    pub(super) fn dot(&mut self, dx: i32, dy: i32, colour: Color) {
        let Some((x, y)) = self.at(dx.div_euclid(2), dy.div_euclid(4)) else { return };
        let dots = match self.buf[(x, y)].symbol() {
            " " => BRAILLE,
            other => other.chars().next().map_or(0, u32::from),
        };
        if !(BRAILLE..BRAILLE + 256).contains(&dots) { return; }
        let Some(glyph) = char::from_u32(dots | DOTS[dy.rem_euclid(4) as usize][dx.rem_euclid(2) as usize]) else { return };
        let ground = self.pixels(x, y).1;
        self.write(x, y, glyph.encode_utf8(&mut [0; 4]), colour, ground);
    }

    /// One symbol over whatever is there, `ink` being a final colour.
    pub(super) fn mark(&mut self, x: i32, y: i32, symbol: &str, ink: Color, bold: bool) {
        let Some((x, y)) = self.at(x, y) else { return };
        let (upper, lower) = self.pixels(x, y);
        self.write(x, y, symbol, ink, mix(upper, lower, 0.5));
        if bold { self.buf[(x, y)].modifier.insert(Modifier::BOLD); }
    }

    /// `text` from the cell (x, y), cut with «…» at `room` cells. Returns the column after it.
    pub(super) fn text(&mut self, x: i32, y: i32, text: &str, ink: Color, bold: bool, room: usize) -> i32 {
        let mut at = x;
        if room == 0 { return at; }
        let text = Span::raw(commands::clip(text, room));
        for grapheme in text.styled_graphemes(Style::default()) {
            let width = Span::raw(grapheme.symbol).width() as i32;
            if width == 0 { continue; }
            self.mark(at, y, grapheme.symbol, ink, bold);
            for hidden in 1..width { self.mark(at + hidden, y, " ", ink, false); }
            at += width;
        }
        at
    }

    /// `text` ending right before the column `x`. Returns the column it starts at.
    pub(super) fn right(&mut self, x: i32, y: i32, text: &str, ink: Color, bold: bool) -> i32 {
        let from = x - Span::raw(text).width() as i32;
        self.text(from, y, text, ink, bold, usize::MAX);
        from
    }

    /// A bar of `width` cells, `share` (0 to 1) of it in `ink`: anything over nothing shows at least one cell.
    pub(super) fn bar(&mut self, x: i32, y: i32, width: i32, share: f64, ink: Color, track: Color) {
        let share = share.clamp(0.0, 1.0);
        let filled = ((f64::from(width) * share).round() as i32).max(i32::from(share > 0.0));
        for cell in 0..width { self.mark(x + cell, y, "━", if cell < filled { ink } else { track }, false); }
    }

    /// A rounded box round the cells of `rect` (of the frame), in `ink`, over whatever is there.
    pub(super) fn outline(&mut self, rect: Rect, ink: Color) {
        if rect.width < 2 || rect.height < 2 { return; }
        let (x, y) = (i32::from(rect.x) - i32::from(self.area.x), i32::from(rect.y) - i32::from(self.area.y));
        let (right, bottom) = (x + i32::from(rect.width) - 1, y + i32::from(rect.height) - 1);
        for (row, left, end) in [(y, "╭", "╮"), (bottom, "╰", "╯")] {
            self.mark(x, row, left, ink, false);
            for x in x + 1..right { self.mark(x, row, "─", ink, false); }
            self.mark(right, row, end, ink, false);
        }
        for y in y + 1..bottom {
            self.mark(x, y, "│", ink, false);
            self.mark(right, y, "│", ink, false);
        }
    }

    /// `colour` as the ground of every cell of `rect` (of the frame) that has the bare night under it.
    pub(super) fn ground(&mut self, rect: Rect, colour: Color) {
        let rect = rect.intersection(self.area);
        for y in rect.y..rect.bottom() {
            for x in rect.x..rect.right() {
                let cell = &mut self.buf[(x, y)];
                if cell.bg != NIGHT && cell.bg != Color::Reset { continue; }
                cell.bg = colour;
                theme::keep(x, y, None, Some(colour));
            }
        }
    }


    /// `picture` over whatever is there.
    pub(super) fn lay(&mut self, picture: &Picture) {
        for &(x, y, upper, lower) in &picture.cells {
            if let Some((x, y)) = self.at(i32::from(x), i32::from(y)) { self.write_pixels(x, y, upper, lower); }
        }
    }

    /// `picture` under what is drawn: a cell with nothing on it is the picture's, a word on the bare night has the
    /// picture as its ground, and anything with a ground of its own (a card, a selected row, a window) covers it.
    pub(super) fn under(&mut self, picture: &Picture) {
        for &(x, y, upper, lower) in &picture.cells {
            let Some((x, y)) = self.at(i32::from(x), i32::from(y)) else { continue };
            let cell = &mut self.buf[(x, y)];
            if cell.bg != NIGHT && cell.bg != Color::Reset { continue; }
            if cell.symbol() == " " && !cell.modifier.intersects(Modifier::UNDERLINED | Modifier::REVERSED) {
                self.write_pixels(x, y, upper, lower);
            } else {
                let ground = mix(upper, lower, 0.5);
                cell.bg = ground;
                theme::keep(x, y, None, Some(ground));
            }
        }
    }

    /// Stars over the bare night of the rows `rows`, one in `every` cells, away from the words. None on a light theme.
    pub(super) fn stars(&mut self, rows: std::ops::Range<i32>, every: f64, seconds: f64) {
        let tones = theme::tones();
        if tones.light { return; }
        for y in rows {
            for x in 0..self.width() {
                if hash(x * 7 + 3, y * 13 + 5) * every > 1.0 { continue; }
                let Some((cx, cy)) = self.at(x, y) else { continue };
                if self.buf[(cx, cy)].symbol() != " " || self.pixels(cx, cy).1 != tones.bg { continue; }
                if [-3, -1, 1, 3].iter().any(|step| self.at(x + step, y).is_some_and(|at| self.written(at))) { continue; }
                let own = hash(x, y + 99);
                // Four lights and no more: a star changes now and then, not at every frame.
                let blink = 0.75 + 0.25 * ((seconds * (0.6 + own) + own * 9.0).sin() * 1.5).round() / 1.5;
                let ink = mix(tones.bg, tones.soft, (0.25 + own * 0.5) * blink);
                self.dot(x * 2 + i32::from(own > 0.5), y * 4 + (own * 4.0) as i32, ink);
            }
        }
    }

    /// Whether the cell holds a word or a mark: neither blank nor something a scene painted.
    fn written(&self, (x, y): (u16, u16)) -> bool {
        self.buf[(x, y)].symbol().chars().next().is_some_and(|c| c != ' ' && u32::from(c) < 0x2580)
    }
}


// ---------- The name in pixels ----------

const LETTERS: [(char, [&str; 5]); 5] = [
    ('A', [".##.", "#..#", "####", "#..#", "#..#"]),
    ('E', ["###", "#..", "##.", "#..", "###"]),
    ('T', ["###", ".#.", ".#.", ".#.", ".#."]),
    ('H', ["#..#", "#..#", "####", "#..#", "#..#"]),
    ('R', ["###.", "#..#", "###.", "#.#.", "#..#"]),
];
/// Columns «AETHER» takes.
pub(super) const LOGO_COLS: i32 = 26;

/// «AETHER» in half-cell pixels from the column `x` and the row of pixels `py`; `ink` gives the colour of each column.
pub(super) fn logo(sheet: &mut Sheet, x: i32, py: i32, ink: impl Fn(i32) -> Color) {
    let mut from = 0;
    for letter in "AETHER".chars() {
        let Some((_, rows)) = LETTERS.iter().find(|(c, _)| *c == letter) else { continue };
        for (row, line) in rows.iter().enumerate() {
            for (col, _) in line.bytes().enumerate().filter(|(_, lit)| *lit == b'#') {
                let col = from + col as i32;
                sheet.px(x + col, py + row as i32, ink(col), 1.0);
            }
        }
        from += rows[0].len() as i32 + 1;
    }
}

/// The name in the two accents of the theme, one turning into the other; by day, in the three colours of its planet.
pub(super) fn bright_logo(sheet: &mut Sheet, x: i32, py: i32) {
    let tones = theme::tones();
    let along = |col: i32| f64::from(col) / f64::from(LOGO_COLS);
    match &tones.day {
        Some(day) => logo(sheet, x, py, |col| ramp(&day.logo, along(col))),
        None => logo(sheet, x, py, |col| mix(tones.accent, tones.accent2, along(col))),
    }
}

// ---------- The mascots ----------

/// The mascot of an agent (`sprite`) from the cell (x, y), in `tone`; one that is asleep has its eyes closed. Its dots
/// stand on a shade of its own colour, or they would be lost in front of the sun: the fuller the cell the deeper, so the
/// shade ends where the creature does.
pub(super) fn mascot(sheet: &mut Sheet, x: i32, y: i32, agent: &str, source: Option<&str>, tone: Color, asleep: bool) {
    let tones = theme::tones();
    let paint = sprite::palette(tone, tones.light);
    for cell in sprite::kind_of(agent, source).sprite().cells(asleep) {
        let (x, y, ink) = (x + cell.col as i32, y + cell.row as i32, paint(cell.part));
        let shade = if tones.light { mix(tones.bg, ink, 0.12) } else { mix(ink, tones.sunk, 0.78) };
        for half in 0..2 { sheet.px(x, 2 * y + half, shade, 0.9 * cell.share); }
        sheet.mark(x, y, cell.glyph.encode_utf8(&mut [0; 4]), ink, false);
    }
}

/// What a kept picture depends on besides its own measures: the theme it was painted in.
fn dress() -> (&'static str, &'static Tones) {
    (theme::active_theme(), theme::tones())
}
