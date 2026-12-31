//! The mascots of the agents, drawn in braille dots (monitos). Each is one creature in two sizes: the portrait of a list
//! (`miniature`, 5 cells × 2 rows) and the sprite of the detail, the Bandeja and Colonia (`Sprite`, 12 cells × 4 rows).
//! Render layer only: `radar::detail()` text is untouched, the sprite is drawn above it.
//!
//! Style. The portrait of Claude sets it: a solid body, eyes left unlit and one trait of its own. A portrait leaves its
//! first row of dots empty, so two sessions in a row do not touch; the rose, which is older, does not.
//! `docs/prototipos/monitos.html` shows the local designs; `monitos-nube.html` pairs them with their cloud riders.
//!
//! Which one. `kind_of(agent, source)`: source `gentle-shell` → rose; else the agent's own, with the provider aliases
//! (`openai` is codex, `gemini` is agy; the S19 `identity` has the same ones); an agent nobody knows has one too.
//!
//! Colours. A cell of dots has one ink, so a sprite says it cell by cell (`Sprite::inks`): `#` the colour of the agent,
//! `a` and `m` its light and its dark part (`shades`), and `p r g s` the fixed colours of the rose (`PETALS`). Out of a
//! scene the colour is the S19 brand and the theme recolours it with its shades (`theme::repaint`).
//!
//! Eyes. `e` is an eye left unlit in a body and `o` one that shines on a screen. Asleep, both close down to a line.
use super::scene::{BRAILLE, DOTS};
use super::theme;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

mod cloud;
#[cfg(test)]
mod tests;

/// Cells of a row of a sprite, and its rows.
pub(super) const COLS: usize = 12;
pub(super) const ROWS: u16 = 4;
/// Cells of a row of a portrait, which has two.
pub(super) const MINI_COLS: usize = 5;

/// Its dots, two by cell and four by row (`.` is none), and the part of the creature each cell is.
pub(super) struct Sprite {
    dots: [&'static str; 4 * ROWS as usize],
    inks: [&'static str; ROWS as usize],
}

/// A cell of a sprite where the creature is.
pub(super) struct Cell {
    pub(super) col: usize,
    pub(super) row: usize,
    /// Its dots, or a blank inside an eye.
    pub(super) glyph: char,
    /// What `palette` gives its ink for.
    pub(super) part: char,
    /// How much of the cell the creature takes, its eyes included, from 0 to 1.
    pub(super) share: f64,
}

const CLAUDE: Sprite = Sprite {
    dots: [
        "........................",
        "........................",
        ".....##############.....",
        "....################....",
        "....################....",
        "....################....",
        "....####ee####ee####....",
        "....####ee####ee####....",
        "..######ee####ee######..",
        "..######ee####ee######..",
        "..####################..",
        "..####################..",
        "....################....",
        "....################....",
        "....##..##....##..##....",
        "....##..##....##..##....",
    ],
    inks: ["############", "############", "############", "############"],
};
/// A little martian with its antennae open.
const CODEX: Sprite = Sprite {
    dots: [
        "....##............##....",
        ".....##..........##.....",
        "......##........##......",
        ".......##......##.......",
        ".....##############.....",
        "...##################...",
        "..#####ee######ee#####..",
        "..#####ee######ee#####..",
        ".######ee######ee######.",
        ".######ee######ee######.",
        ".######################.",
        ".######################.",
        "..####################..",
        "....################....",
        ".....####......####.....",
        ".....####......####.....",
    ],
    inks: ["aaaaaaaaaaaa", "############", "############", "############"],
};
/// Antigravity: it hovers over its shadow.
const AGY: Sprite = Sprite {
    dots: [
        ".........######.........",
        ".......##########.......",
        "......############......",
        ".....##############.....",
        "....####ee####ee####....",
        "....####ee####ee####....",
        "....####ee####ee####....",
        "....####ee####ee####....",
        "....################....",
        "....################....",
        ".....#####....#####.....",
        "......###......###......",
        "........................",
        "........................",
        ".......##########.......",
        ".........######.........",
    ],
    inks: ["############", "############", "############", "mmmmmmmmmmmm"],
};
/// A whale with its tail up.
const DEEPSEEK: Sprite = Sprite {
    dots: [
        ".................##...##",
        "...##...##.......#######",
        "....##.##.........#####.",
        "......#.............##..",
        "...##########.......##..",
        "..##############....##..",
        ".##################.##..",
        ".######################.",
        "#####ee################.",
        "#####ee################.",
        "#####ee###############..",
        "#####ee###############..",
        "#####################...",
        ".###################....",
        "..################......",
        ".....##########.........",
    ],
    inks: ["aaaaaa######", "############", "############", "aaaaaaaaaaaa"],
};
/// A screen on two legs, with lit eyes.
const OPENCODE: Sprite = Sprite {
    dots: [
        "....################....",
        "..####################..",
        "..####............####..",
        "..##................##..",
        "..##....oo....oo....##..",
        "..##....oo....oo....##..",
        "..##....oo....oo....##..",
        "..##....oo....oo....##..",
        "..##................##..",
        "..####............####..",
        "..####################..",
        "....################....",
        ".......##......##.......",
        ".......##......##.......",
        ".....####......####.....",
        ".....####......####.....",
    ],
    inks: ["############", "####aaaa####", "############", "mmmmmmmmmmmm"],
};
/// The rose of Gentle Shell.
const ROSE: Sprite = Sprite {
    dots: [
        "........########........",
        "......############......",
        "....######....######....",
        "....#####......#####....",
        "....####..##########....",
        "....####..##########....",
        "....######......####....",
        ".....######....####.....",
        "......############......",
        "........########........",
        ".####......##......####.",
        ".######....##....######.",
        "...######..##..######...",
        ".....#####.##.#####.....",
        ".......##########.......",
        "...........##...........",
    ],
    inks: ["pppppppppppp", "pppppppppppp", "gggrrrrrrggg", "gggggssggggg"],
};
/// An agent nobody knows.
const OTHER: Sprite = Sprite {
    dots: [
        "..........####..........",
        "........########........",
        "......############......",
        "....################....",
        "...####ee######ee####...",
        "..#####ee######ee#####..",
        ".######ee######ee######.",
        ".######ee######ee######.",
        ".######################.",
        "..####################..",
        "...##################...",
        "....################....",
        "......############......",
        "........########........",
        "..........####..........",
        "........................",
    ],
    inks: ["############", "############", "############", "############"],
};

impl Sprite {
    /// The cells it is drawn with, from the first row to the last.
    pub(super) fn cells(&self, asleep: bool) -> Vec<Cell> {
        let dot = |x: usize, y: usize| self.dots.get(y).map_or(b'.', |row| row.as_bytes()[x]);
        let lit = |x: usize, y: usize| {
            // A closed eye keeps only its last row.
            let closed = asleep && dot(x, y + 1) == dot(x, y);
            match dot(x, y) {
                b'.' => false,
                b'e' => closed,
                b'o' => !closed,
                _ => true,
            }
        };
        let mut cells = Vec::new();
        for (row, inks) in self.inks.iter().enumerate() {
            for (col, part) in inks.chars().enumerate() {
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
                cells.push(Cell { col, row, glyph, part, share: f64::from(own) / 8.0 });
            }
        }
        cells
    }
}

/// The two rows of a local portrait in the colour of its agent; the leaves of the rose are green.
fn miniature(kind: Kind, ink: Color) -> [Vec<Span<'static>>; 2] {
    let body = Style::new().fg(ink);
    let whole = |head: &'static str, feet: &'static str| [vec![Span::styled(head, body)], vec![Span::styled(feet, body)]];
    match kind {
        Kind::Claude => whole("⢰⡶⣶⢶⡆", "⢻⢷⠿⡾⡟"),
        Kind::Codex => whole("⢐⣤⣤⣤⡂", "⠿⣼⠿⣧⠿"),
        // Its last row of dots is its shadow: it hovers.
        Kind::Agy => whole("⢠⡴⣶⢦⡄", "⠘⣓⣛⣚⠃"),
        Kind::Deepseek => whole("⠠⡠⠀⠰⡴", "⢾⣹⣿⣷⡷"),
        Kind::Opencode => whole("⣴⢒⠒⡒⣦", "⠻⣬⠤⣥⠟"),
        Kind::Other => whole("⣀⡤⣶⢤⣀", "⠙⠷⣿⠾⠋"),
        Kind::Rose => {
            let leaf = Style::new().fg(LEAF);
            let [head, _] = whole("⢰⣞⠭⢷⡆", "");
            [head, vec![Span::styled("⠲⣌", leaf), Span::styled("⣿", body), Span::styled("⣡⠖", leaf)]]
        }
    }
}

/// The green of the leaves of the rose.
pub(super) const LEAF: Color = Color::Rgb(0x3f, 0x9d, 0x5a);
/// The fixed colours of the rose: its petals, lit and in the shade, its leaves and its stem.
const PETALS: [(char, Color); 4] = [
    ('p', Color::Rgb(0xff, 0x1f, 0x7a)),
    ('r', Color::Rgb(0xc2, 0x18, 0x5b)),
    ('g', LEAF),
    ('s', Color::Rgb(0x2e, 0x7d, 0x46)),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Claude,
    Codex,
    Agy,
    Deepseek,
    Opencode,
    Rose,
    Other,
}

impl Kind {
    pub(super) fn sprite(self) -> &'static Sprite {
        match self {
            Kind::Claude => &CLAUDE,
            Kind::Codex => &CODEX,
            Kind::Agy => &AGY,
            Kind::Deepseek => &DEEPSEEK,
            Kind::Opencode => &OPENCODE,
            Kind::Rose => &ROSE,
            Kind::Other => &OTHER,
        }
    }
}

/// The mascot of a session, with the provider aliases.
pub(super) fn kind_of(agent: &str, source: Option<&str>) -> Kind {
    match theme::display_name(agent, source) {
        "claude" => Kind::Claude,
        "codex" | "openai" => Kind::Codex,
        "agy" | "gemini" => Kind::Agy,
        "deepseek" => Kind::Deepseek,
        "opencode" | "opencode-go" => Kind::Opencode,
        "gentle-shell" => Kind::Rose,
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

/// The light and the dark part of a mascot whose body is `tone`. In a light theme (`pale`) the light one is less so: it
/// would be lost on the ground.
pub(super) fn shades(tone: Color, pale: bool) -> [Color; 2] {
    let base = rgb_of(tone);
    [shade(base, if pale { 0.2 } else { 0.55 }), shade(base, -0.5)]
}

/// The ink of each part of a mascot whose body is `tone`, in a light theme (`pale`) or in a dark one.
pub(super) fn palette(tone: Color, pale: bool) -> impl Fn(char) -> Color {
    let [light, dark] = shades(tone, pale);
    move |part| match part {
        'a' => light,
        'm' => dark,
        _ => PETALS.iter().find(|(petal, _)| *petal == part).map_or(tone, |(_, ink)| *ink),
    }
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
        if self.cloud { cloud::sprite(self.kind) } else { self.kind.sprite() }
    }

    pub(super) fn lines(self) -> Vec<Line<'static>> {
        sprite_lines(self.sprite(), palette(self.who.color, false))
    }

    pub(super) fn miniature(self) -> [Vec<Span<'static>>; 2] {
        if !self.cloud { return miniature(self.kind, self.who.color); }
        let (head, feet) = cloud::miniature(self.kind);
        let [light, _] = shades(self.who.color, false);
        [vec![Span::styled(head, Style::new().fg(self.who.color))], vec![Span::styled(feet, Style::new().fg(light))]]
    }
}

/// Local artwork, also used before launch when the location picker supplies its own backdrop.
pub(super) fn mascot(agent: &str, source: Option<&str>) -> Vec<Line<'static>> {
    portrait(agent, source, None).lines()
}

/// A sprite as `ROWS` lines of `COLS` spans of one cell. Where the creature is not, the cell is a blank with no style.
fn sprite_lines(sprite: &Sprite, ink: impl Fn(char) -> Color) -> Vec<Line<'static>> {
    let mut lines = vec![vec![Span::raw(" "); COLS]; usize::from(ROWS)];
    for cell in sprite.cells(false).into_iter().filter(|cell| cell.glyph != ' ') {
        lines[cell.row][cell.col] = Span::styled(cell.glyph.to_string(), Style::new().fg(ink(cell.part)));
    }
    lines.into_iter().map(Line::from).collect()
}
