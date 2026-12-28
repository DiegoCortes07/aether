//! The universe behind AETHER's panel (T16c; T17b, S23): a deep night colour on every cell, sparse stars and AETHER's
//! figure. Render layer only and static: the stars are a pure function of the cell (`x`, `y`), so the sky is the same on
//! every redraw and for every panel size, and nothing animates (no timer, no extra redraw).
//!
//! The sky. About 3.5 % of the cells hold a dim `·`, `⋆` or `✦`; on top of that, about 0.3 % hold a bright `✦` heart with
//! four dim `·` arms (a small cross of five cells). Every cell keeps the night background, text included, so the text
//! stays readable; the stars are foreground only.
//!
//! The figure (`figure.rs`). `LARGE` is 30 columns × 12 text rows (30×24 pixels): a shaded lavender planet with a glow
//! halo, a tilted ring and satellite sparkles. `MEDIUM` (24×8) is the same planet over seven rows and `SMALL` (12×4) a
//! smaller one over three; the last row of both is a row of words. By default the figure is the planet alone: two
//! ornaments, each on its own (`Ornaments`, from the settings file; `/planet` turns them on or off), add a pink heart
//! (the large planet's moon, `♥` in the row of words) and «Nikolsita» (lavender pixel letters under the large planet,
//! the terminal's own letters in the row of words). A transparent pixel takes the night colour as background, never the
//! terminal's own, so the panel stays one sheet.
//!
//! Placement (`layout`). The figure goes top right, one column in from the border; the header (the state; the name is the block title) sits to its
//! left on the same rows and the messages start below it, so text never covers the figure:
//!
//! | area (width × height)                    | figure          | header rows | messages get                |
//! |------------------------------------------|-----------------|-------------|-----------------------------|
//! | ≥ `LARGE_MIN_WIDTH` 59 × ≥ `LARGE_MIN_HEIGHT` 18 | `LARGE` 30×12 | 12         | ≥ 6 rows, header ≥ 28 wide  |
//! | ≥ `MEDIUM_MIN_WIDTH` 53 × ≥ `MEDIUM_MIN_HEIGHT` 14 | `MEDIUM` 24×8 | 8         | ≥ 6 rows, header ≥ 28 wide  |
//! | ≥ `MIN_WIDTH` 30 × ≥ `MIN_HEIGHT` 8      | `SMALL` 12×4    | 4           | ≥ 4 rows, header ≥ 17 wide  |
//! | smaller                                  | none            | 1           | the rest                    |
//!
//! `paint` draws the sky and then the figure, so a caller needs no separate figure step.
mod figure;
pub(super) mod orbit;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;

#[cfg(test)]
mod tests;

pub(super) const NIGHT: Color = super::theme::CANVAS;
/// Dim lavender, cyan and pink: stars never compete with the text.
pub(super) const STAR_COLORS: [Color; 3] = [Color::Rgb(124, 106, 178), Color::Rgb(78, 138, 170), Color::Rgb(176, 104, 146)];
/// The heart of a bright star.
pub(super) const BRIGHT_STAR: Color = Color::Rgb(230, 220, 255);
#[cfg(test)]
pub(super) const BODY: Color = figure::BODY;
/// The figure's heart and the front arc of its ring, named here for the theme's table of colours (`theme::SOURCE`).
pub(super) const RING: Color = figure::RING;

/// Smallest area that gets the small figure.
pub(super) const MIN_WIDTH: u16 = 30;
pub(super) const MIN_HEIGHT: u16 = 8;
/// Smallest area that gets the large figure: the header needs 28 columns left of it (the hint line is 25) and the
/// messages at least 6 rows below it.
pub(super) const LARGE_MIN_WIDTH: u16 = 59;
pub(super) const LARGE_MIN_HEIGHT: u16 = 18;
/// Smallest area that gets the medium figure, by the same two rules.
pub(super) const MEDIUM_MIN_WIDTH: u16 = 53;
pub(super) const MEDIUM_MIN_HEIGHT: u16 = 14;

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

/// A strip of sky one row high and `width` cells wide, for a block of text that draws its own stars (the chat's text
/// area is cleared of them; chat-decision-selector S3): where each star goes, left to right, with its glyph and colour.
/// A pure function of `width`, so the strip is the same on every redraw. One row has to read as sky by itself, so it is
/// denser than the sky behind the panel (a star every four to eight cells) and its glyphs follow a fixed rhythm instead
/// of chance: mostly `·`, some `⋆`, now and then one bright `✦`.
pub(super) fn strip(width: usize) -> Vec<(usize, &'static str, Color)> {
    const RHYTHM: [&str; 7] = ["·", "⋆", "·", "·", "✦", "·", "⋆"];
    let seed = width as u16;
    let mut stars = Vec::new();
    let mut x = 1 + (mix(seed, 0) % 3) as usize;
    while x < width {
        let n = stars.len();
        let hash = mix(seed, n as u16 + 1);
        let glyph = RHYTHM[(n + usize::from(seed)) % RHYTHM.len()];
        let colour = if glyph == "✦" { BRIGHT_STAR } else { STAR_COLORS[(hash % 3) as usize] };
        stars.push((x, glyph, colour));
        x += 4 + ((hash / 3) % 5) as usize;
    }
    stars
}

/// Cached sparse star coordinates for a `(width, height)` sky rectangle: `star(dx, dy)` is pure and static.
fn cached_stars(width: u16, height: u16) -> std::rc::Rc<Vec<(u16, u16, &'static str, Color)>> {
    thread_local! {
        static SKY_CACHE: std::cell::RefCell<Vec<((u16, u16), std::rc::Rc<Vec<(u16, u16, &'static str, Color)>>)>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    SKY_CACHE.with_borrow_mut(|cache| {
        if let Some((_, stars)) = cache.iter().find(|(dims, _)| *dims == (width, height)) {
            return std::rc::Rc::clone(stars);
        }
        let mut stars = Vec::with_capacity((usize::from(width) * usize::from(height)) / 24);
        for dy in 0..height {
            for dx in 0..width {
                if let Some((glyph, color)) = star(dx, dy) {
                    stars.push((dx, dy, glyph, color));
                }
            }
        }
        let stars = std::rc::Rc::new(stars);
        if cache.len() >= 8 {
            cache.remove(0);
        }
        cache.push(((width, height), std::rc::Rc::clone(&stars)));
        stars
    })
}

/// Night on every cell of `area` and the stars over it. Cells are identified by their offset in `area`, so the sky does not
/// shift when the panel is resized.
pub(super) fn paint_sky(buf: &mut Buffer, area: Rect) {
    let area = area.intersection(buf.area);
    if area.is_empty() { return; }
    let stride = usize::from(buf.area.width);
    let x_off = usize::from(area.x - buf.area.x);
    let w = usize::from(area.width);
    let y0 = usize::from(area.y - buf.area.y);
    let y1 = usize::from(area.bottom() - buf.area.y);
    for row in y0..y1 {
        let start = row * stride + x_off;
        for cell in &mut buf.content[start..start + w] {
            cell.set_symbol(" ");
            cell.bg = NIGHT;
        }
    }
    let stars = cached_stars(area.width, area.height);
    for &(dx, dy, glyph, color) in stars.iter() {
        let idx = (y0 + usize::from(dy)) * stride + x_off + usize::from(dx);
        let cell = &mut buf.content[idx];
        cell.set_symbol(glyph);
        cell.fg = color;
    }
}

/// What the figure adds to the ringed planet, each on its own (planet-ornaments): `heart`, the pink heart (the large
/// planet's moon, `♥` in the row of words of the other two), and `name`, «Nikolsita» (pixel letters under the large
/// planet, the terminal's own letters in the row of words). Both are off by default: the figure is the planet alone.
/// They never change the size of the figure, so `layout` does not depend on them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Ornaments {
    pub(super) heart: bool,
    pub(super) name: bool,
}

// The ornaments in use: per test thread under `cfg(test)` (tests run in parallel), for the process otherwise, as the
// theme in use (`theme::active`).
#[cfg(test)]
thread_local! {
    static ORNAMENTS: std::cell::Cell<Ornaments> = const { std::cell::Cell::new(Ornaments { heart: false, name: false }) };
}
#[cfg(not(test))]
static HEART: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(not(test))]
static NAME: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The ornaments `paint` draws.
/// The medium planet without its sparkles, over whatever is under it: the Bandeja's «Nada te espera» (bandeja S1).
pub(super) fn quiet_planet() -> Vec<ratatui::text::Line<'static>> {
    figure::bare(&figure::MEDIUM)
}

/// What a colour of the planet or of its orbit is by day in `tones`, `None` for any other (`theme`): the orbit is a line
/// on a pale sky as it is one on the night.
pub(super) fn by_day(colour: Color, tones: &super::theme::Tones) -> Option<Color> {
    if colour == orbit::TRACK { return tones.day.map(|_| tones.line); }
    figure::by_day(colour, tones)
}

/// The small planet without its sparkles, over whatever is under it: AETHER's face in the Bandeja's preview.
pub(super) fn small_planet() -> Vec<ratatui::text::Line<'static>> {
    figure::bare(&figure::SMALL)
}

pub(super) fn ornaments() -> Ornaments {
    #[cfg(test)]
    return ORNAMENTS.with(std::cell::Cell::get);
    #[cfg(not(test))]
    return Ornaments { heart: HEART.load(std::sync::atomic::Ordering::Relaxed), name: NAME.load(std::sync::atomic::Ordering::Relaxed) };
}

pub(super) fn set_ornaments(ornaments: Ornaments) {
    #[cfg(test)]
    ORNAMENTS.with(|cell| cell.set(ornaments));
    #[cfg(not(test))]
    {
        HEART.store(ornaments.heart, std::sync::atomic::Ordering::Relaxed);
        NAME.store(ornaments.name, std::sync::atomic::Ordering::Relaxed);
    }
}

/// At start: the ornaments the settings file turns on (`{"planet": {"heart": true, "name": true}}`), each off when the
/// file does not say `true` for it.
pub(super) fn load_saved() {
    let [heart, name] = super::settings::saved_ornaments(["heart", "name"]);
    set_ornaments(Ornaments { heart, name });
}

/// How the notes say an ornament's state.
fn state(on: bool) -> &'static str {
    if on {
        "encendido"
    } else {
        "apagado"
    }
}

/// `/planet` alone (planet-ornaments): which ornaments are on.
pub(super) fn summary() -> String {
    let ornaments = ornaments();
    format!("Planeta: corazón {}, nombre {}. Enciende o apaga cada uno con /planet corazón o /planet nombre.", state(ornaments.heart), state(ornaments.name))
}

/// `/planet <corazón|nombre>` (planet-ornaments): turns that ornament on when it is off and off when it is on, the
/// other one untouched, from the next frame on, and saves it in the settings file for the next start. Case, accents and
/// blanks do not matter. A choice that cannot be saved still applies to this session and the sentence says so; a word
/// that names no ornament changes nothing.
pub(super) fn toggle(word: &str) -> Result<String, String> {
    let mut ornaments = ornaments();
    let (key, label, on) = match super::radar::fold(word.trim()).as_str() {
        "corazon" => ("heart", "Corazón", &mut ornaments.heart),
        "nombre" => ("name", "Nombre", &mut ornaments.name),
        _ => return Err(format!("No hay ningún adorno «{}». El planeta tiene dos: /planet corazón o /planet nombre.", word.trim())),
    };
    *on = !*on;
    let on = *on;
    set_ornaments(ornaments);
    Ok(match super::settings::save_ornament(key, on) {
        Ok(()) => format!("{label} del planeta {}.", state(on)),
        Err(_) => format!("{label} del planeta {} solo en esta sesión: no se pudo guardar la elección.", state(on)),
    })
}

/// Cached drawn planet lines by `(width, ornaments)` so classic frames skip rebuilding figure spans every frame.
fn cached_figure(width: u16, ornaments: Ornaments) -> std::rc::Rc<Vec<ratatui::text::Line<'static>>> {
    thread_local! {
        static FIGURE_CACHE: std::cell::RefCell<Vec<((u16, Ornaments), std::rc::Rc<Vec<ratatui::text::Line<'static>>>)>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    FIGURE_CACHE.with_borrow_mut(|cache| {
        if let Some((_, lines)) = cache.iter().find(|(k, _)| *k == (width, ornaments)) {
            return std::rc::Rc::clone(lines);
        }
        let lines = std::rc::Rc::new(figure::drawn(width, ornaments));
        if cache.len() >= 12 {
            cache.remove(0);
        }
        cache.push(((width, ornaments), std::rc::Rc::clone(&lines)));
        lines
    })
}

/// The sky over `area` and, where `layout` gives one, the figure over the sky with the ornaments in use.
pub(super) fn paint(buf: &mut Buffer, area: Rect) {
    // «Riel · Órbita» has no stars (S8): the chat is the same night as the rest of the sheet.
    if super::interface::rail() {
        let area = area.intersection(buf.area);
        if area.is_empty() { return; }
        let stride = usize::from(buf.area.width);
        let x_off = usize::from(area.x - buf.area.x);
        let w = usize::from(area.width);
        let y0 = usize::from(area.y - buf.area.y);
        let y1 = usize::from(area.bottom() - buf.area.y);
        for row in y0..y1 {
            let start = row * stride + x_off;
            for cell in &mut buf.content[start..start + w] {
                cell.set_symbol(" ");
                cell.bg = NIGHT;
            }
        }
        return;
    }
    paint_sky(buf, area);
    let Some(rect) = layout(area).figure else { return };
    let clip = rect.intersection(buf.area);
    if clip.is_empty() { return; }
    let stride = usize::from(buf.area.width);
    let lines = cached_figure(rect.width, ornaments());
    for (dy, line) in lines.iter().enumerate() {
        let y = rect.y + dy as u16;
        if y < clip.y || y >= clip.bottom() { continue; }
        let row_start = usize::from(y - buf.area.y) * stride;
        for (dx, span) in line.spans.iter().enumerate() {
            let x = rect.x + dx as u16;
            if x >= clip.x && x < clip.right() {
                let cell = &mut buf.content[row_start + usize::from(x - buf.area.x)];
                cell.set_symbol(&span.content).set_style(span.style);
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
    /// The conversation, below the header and the figure, at every column of the panel.
    pub(super) body: Rect,
}

pub(super) fn layout(area: Rect) -> Parts {
    // «Riel · Órbita» (bandeja-riel-orbita S8): the planet lives in the right column, not in the chat.
    let size = if super::interface::rail() {
        None
    } else if area.width >= LARGE_MIN_WIDTH && area.height >= LARGE_MIN_HEIGHT {
        Some((figure::LARGE_COLS, figure::LARGE_ROWS))
    } else if area.width >= MEDIUM_MIN_WIDTH && area.height >= MEDIUM_MIN_HEIGHT {
        Some((figure::MEDIUM_COLS, figure::MEDIUM_ROWS))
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
