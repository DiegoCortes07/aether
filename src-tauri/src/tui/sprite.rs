//! Fauna 02: one agent, two sizes and a distinct pose on a cloud. See
//! `docs/prototipos/monitos-fauna.svg` for the full sheet. The list uses hand-drawn
//! 5×2 miniatures, not scaled copies of the 12×4 portraits in the detail and scenes.
//! Braille packs a 2×4 dot grid into one cell, so each cell gets exactly one ink.
use super::scene::{BRAILLE, DOTS};
use super::theme;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

mod fauna;
#[cfg(test)]
mod tests;

/// Cells of a row of a sprite, and its rows.
pub(super) const COLS: usize = 12;
pub(super) const ROWS: u16 = 4;
/// Cells of a row of a portrait, which has two.
pub(super) const MINI_COLS: usize = 5;

type Dots = &'static [u8; 2 * COLS];
type Inks = &'static [u8; COLS];
type MiniRow = (&'static str, &'static [u8; MINI_COLS]);
/// Letter in the ink map, RGB on dark backgrounds, RGB on light backgrounds.
type Palette = &'static [(u8, u32, u32)];

pub(super) struct Sprite {
    dots: [Dots; 4 * ROWS as usize],
    inks: [Inks; ROWS as usize],
    mini: [MiniRow; 2],
    palette: Palette,
}

/// A cell of a sprite where the creature is.
pub(super) struct Cell {
    pub(super) col: usize,
    pub(super) row: usize,
    /// Its dots, or a blank inside an eye.
    pub(super) glyph: char,
    pub(super) ink: Color,
    /// How much of the cell the creature takes, its eyes included, from 0 to 1.
    pub(super) share: f64,
}

impl Sprite {
    pub(super) fn colour(&self, part: u8, light: bool) -> Option<Color> {
        let &(_, night, day) = self.palette.iter().chain(fauna::CLOUD_INKS).find(|entry| entry.0 == part)?;
        let [_, r, g, b] = (if light { day } else { night }).to_be_bytes();
        Some(Color::Rgb(r, g, b))
    }

    /// The cells it is drawn with, from the first row to the last.
    pub(super) fn cells(&self, asleep: bool) -> Vec<Cell> {
        let dot = |x: usize, y: usize| self.dots.get(y).map_or(b'.', |row| row[x]);
        let lit = |x: usize, y: usize| {
            match dot(x, y) {
                b'.' => false,
                // Fill the eye from above, leaving its last row as the closed lid.
                b'e' => asleep && dot(x, y + 1) == b'e',
                _ => true,
            }
        };
        let light = theme::tones().light;
        let mut cells = Vec::new();
        for (row, inks) in self.inks.iter().enumerate() {
            for (col, &part) in inks.iter().enumerate() {
                let (mut bits, mut own) = (0, 0_u8);
                for (dy, pair) in DOTS.iter().enumerate() {
                    for (dx, bit) in pair.iter().enumerate() {
                        let (x, y) = (2 * col + dx, 4 * row + dy);
                        own += u8::from(dot(x, y) != b'.');
                        if lit(x, y) { bits |= *bit; }
                    }
                }
                if own == 0 { continue; }
                let glyph = char::from_u32(BRAILLE | bits).filter(|_| bits != 0).unwrap_or(' ');
                let ink = self.colour(part, light).unwrap_or(theme::CYAN);
                cells.push(Cell { col, row, glyph, ink, share: f64::from(own) / 8.0 });
            }
        }
        cells
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Claude,
    Codex,
    Agy,
    Deepseek,
    Opencode,
    GentleShell,
    Other,
}

/// The mascot of a session, with the provider aliases.
fn kind_of(agent: &str, source: Option<&str>) -> Kind {
    match theme::display_name(agent, source) {
        "claude" => Kind::Claude,
        "codex" | "openai" => Kind::Codex,
        "agy" | "gemini" => Kind::Agy,
        "deepseek" => Kind::Deepseek,
        "opencode" | "opencode-go" => Kind::Opencode,
        "gentle-shell" => Kind::GentleShell,
        _ => Kind::Other,
    }
}

fn rgb_of(color: Color) -> (u8, u8, u8) {
    match color {
        Color::Rgb(r, g, b) => (r, g, b),
        _ => (0, 255, 255), // the S19 fallback is Cyan
    }
}

/// Mixes a colour towards white (k > 0) or black (k < 0).
fn shade((r, g, b): (u8, u8, u8), k: f64) -> Color {
    let to = if k >= 0.0 { 255.0 } else { 0.0 };
    let mix = |v: u8| (f64::from(v) + (to - f64::from(v)) * k.abs()).round() as u8;
    Color::Rgb(mix(r), mix(g), mix(b))
}

/// The two brand shades recognised by the theme when repainting a surface.
pub(super) fn shades(tone: Color, pale: bool) -> [Color; 2] {
    let base = rgb_of(tone);
    [shade(base, if pale { 0.2 } else { 0.55 }), shade(base, -0.5)]
}

/// Both sizes use the same identity. A cloud run's label includes the machine,
/// and its event agent can be the underlying provider rather than the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Portrait {
    pub(super) who: theme::Identity,
    kind: Kind,
    cloud: bool,
}

pub(super) fn portrait(agent: &str, source: Option<&str>, cloud_profile: Option<&str>) -> Portrait {
    let key = match cloud_profile {
        Some(profile) => profile,
        None => theme::display_name(agent, source),
    };
    Portrait { who: theme::identity(key), kind: kind_of(key, None), cloud: cloud_profile.is_some() }
}

impl Portrait {
    pub(super) fn sprite(self) -> &'static Sprite {
        fauna::sprite(self.kind, self.cloud)
    }

    /// Empty cells stay transparent so the location picker can supply its own backdrop.
    pub(super) fn lines(self) -> Vec<Line<'static>> {
        let mut lines = vec![vec![Span::raw(" "); COLS]; usize::from(ROWS)];
        for cell in self.sprite().cells(false).into_iter().filter(|cell| cell.glyph != ' ') {
            lines[cell.row][cell.col] = Span::styled(cell.glyph.to_string(), Style::new().fg(cell.ink));
        }
        lines.into_iter().map(Line::from).collect()
    }

    pub(super) fn miniature(self) -> [Vec<Span<'static>>; 2] {
        let sprite = self.sprite();
        let light = theme::tones().light;
        sprite.mini.map(|(glyphs, inks)| {
            glyphs.chars().zip(inks).map(|(glyph, &part)| {
                let ink = sprite.colour(part, light).unwrap_or(self.who.color);
                Span::styled(glyph.to_string(), Style::new().fg(ink))
            }).collect()
        })
    }
}

/// Local artwork, also used before launch when the location picker supplies its own backdrop.
pub(super) fn mascot(agent: &str, source: Option<&str>) -> Vec<Line<'static>> {
    portrait(agent, source, None).lines()
}
