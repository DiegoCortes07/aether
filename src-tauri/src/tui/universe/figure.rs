//! AETHER's figure (T16c; T17b, S23; planet-ornaments): three pixel sprites drawn with half blocks over the night sky,
//! `LARGE` for roomy panels, `MEDIUM` where the large one does not fit and `SMALL` as the fallback. Render layer only
//! and static.
//!
//! No AETHER orb exists among the agent sprites (`sprite.rs` holds the five agents and the Gentle Shell rose), so
//! this is a design of the TUI: the ringed lavender planet of T16c and tui-five-adjustments S1b. By default the figure
//! is the planet alone; two ornaments, each on its own (`Ornaments`), add a heart as its moon and «Nikolsita» under it.
//! The large box is 30×24 pixels = 30 columns × 12 text rows, as wide as the name is in its font:
//!
//! - rows 0 to 15, three columns in from each side: the planet (`PLANET`, 24×16), lit from the upper left (tones `h`
//!   light, `p` body `#bc96ff`, `s` mid shadow, `d` shadow, `w` bright core where the light hits), a two tone glow halo
//!   (`G` inner, `g` outer), a ring tilted up to the right (`q` back arc, only outside the body; `r` front arc, over the
//!   body) and satellite sparkles (`*` bright heart, `y` dim arms).
//! - with the heart, rows 10 to 15, the last seven columns (`HEART_AT`): the heart (`HEART_PIXELS`: `r`, the pink
//!   `RING`, and `k`, its one shine pixel). Its box takes the place of the planet's lower right sparkle.
//! - rows 16 and 17: clear.
//! - rows 18 to 23: with the name, «Nikolsita» on one line, in `p` (`NAME_PIXELS`); clear without it.
//!
//! `MEDIUM` is the same planet in a box of 24 columns × 8 text rows, where the pixel name (30 wide) does not fit:
//! 24×14 pixels = 7 text rows of planet (the large one's without its two outer pixel rows), then one row of the
//! terminal's own letters (`words`): `Nikolsita ♥`, `Nikolsita` or `♥` centred as the ornaments say (the name in bold
//! `BODY`, the heart in `RING`), blank with neither. `SMALL` (12×4) is the same planet again, smaller (12×6 pixels = 3
//! text rows: the medium one at half size without its outer halo), over the same row of words. The ornaments never
//! change a box's size. `drawn` gives the rows of each box. `.` is transparent: the cell shows the night colour, never
//! the terminal's own background. `BODY` and `RING` keep their values: the theme table (`theme::SOURCE`) maps them, so
//! `/theme` recolours the planet's body, the letters, the ring's front arc and the heart; the other tones are kept, but
//! for a theme with a day of its own, where every part is one of its planet's tones (`by_day`).
//!
//! The font: cap height 6 pixels, x-height 4 (the last four rows), one transparent column between letters; `N` is 4
//! wide, `i` and `l` 1, the rest 3. The `s` is one unbroken stroke: its two bars joined through the middle column
//! (`.pp`, `p..`, `.pp`, `pp.`). The heart is 7×6: two lobes and a point.
//!
//! Half blocks, as in `sprite.rs`: two pixel rows make one text row; `▀` has the top pixel as foreground and the bottom
//! one as background; top transparent + bottom opaque is `▄`; top opaque + bottom transparent is `▀` over the night;
//! both transparent is a space over the night.
use super::{Ornaments, NIGHT};
use crate::tui::theme::{mix, Tones};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

pub(super) const BODY: Color = Color::Rgb(0xbc, 0x96, 0xff);
pub(super) const RING: Color = Color::Rgb(255, 150, 210);

/// Every char a sprite may use besides `.`.
pub(super) const PALETTE: [(char, Color); 12] = [
    ('w', Color::Rgb(0xff, 0xf6, 0xff)),
    ('h', Color::Rgb(0xdc, 0xc8, 0xff)),
    ('p', BODY),
    ('s', Color::Rgb(0x8f, 0x72, 0xd6)),
    ('d', Color::Rgb(0x62, 0x4c, 0xa6)),
    ('G', Color::Rgb(0x2e, 0x27, 0x62)),
    ('g', Color::Rgb(0x1c, 0x1a, 0x40)),
    ('r', RING),
    ('q', Color::Rgb(0x9a, 0x5a, 0x86)),
    ('*', Color::Rgb(0xff, 0xff, 0xff)),
    ('y', Color::Rgb(0x84, 0x78, 0xc0)),
    ('k', Color::Rgb(0xff, 0xd8, 0xee)),
];

pub(super) const LARGE_COLS: u16 = 30;
pub(super) const LARGE_ROWS: u16 = 12;
pub(super) const MEDIUM_COLS: u16 = 24;
pub(super) const MEDIUM_ROWS: u16 = 8;
pub(super) const SMALL_COLS: u16 = 12;
pub(super) const SMALL_ROWS: u16 = 4;

/// The planet of the large box, its top 16 pixel rows: the lower right sparkle (rows 12 to 14) is where the heart goes.
pub(super) const PLANET: [&str; 16] = [
    ".......................y......",
    "......y.....ggGGgg....y*y.....",
    ".....y*y..gGGhppsGGg...y......",
    "......y..gGhwhhppsdGg.........",
    ".........Ghwwhhppssdqqqqqqq...",
    "........gGhhhhpppssdGg....r...",
    ".......qqphhhpppssdddg...rr...",
    ".....qqqGppppppsssdddG..rr....",
    "....qq..GpppppsssddddGrrr.....",
    "...qq...gsppssssdddrrrr.......",
    "...r....gGssssdrrrrrGg........",
    "...rrrrrrrrrrrrrddddG.........",
    ".........gGddddddddGg...y.....",
    "..........gGGddddGGg...y*y....",
    "........y...ggGGgg......y.....",
    "..............................",
];

/// The heart of the large box, and its top-left pixel there: it replaces its whole box, the sparkle under it included.
pub(super) const HEART_PIXELS: [&str; 6] = [".rr.rr.", "rkrrrrr", "rrrrrrr", ".rrrrr.", "..rrr..", "...r..."];
pub(super) const HEART_AT: (usize, usize) = (23, 10);

/// «Nikolsita» in pixel letters, and its first pixel row in the large box.
pub(super) const NAME_PIXELS: [&str; 6] = [
    "p..p.p.p.......p.....p..p.....",
    "pp.p...p.......p........p.....",
    "pp.p.p.p.p.ppp.p..pp.p.ppp.pp.",
    "p.pp.p.pp..p.p.p.p...p..p...pp",
    "p.pp.p.p.p.p.p.p..pp.p..p..p.p",
    "p..p.p.p.p.ppp.p.pp..p...p.ppp",
];
pub(super) const NAME_AT: usize = 18;

pub(super) const MEDIUM: [&str; 14] = [
    "...y.....ggGGgg....y*y..",
    "..y*y..gGGhppsGGg...y...",
    "...y..gGhwhhppsdGg......",
    "......Ghwwhhppssdqqqqqqq",
    ".....gGhhhhpppssdGg....r",
    "....qqphhhpppssdddg...rr",
    "..qqqGppppppsssdddG..rr.",
    ".qq..GpppppsssddddGrrr..",
    "qq...gsppssssdddrrrr....",
    "r....gGssssdrrrrrGg.....",
    "rrrrrrrrrrrrrddddG......",
    "......gGddddddddGg...y..",
    ".......gGGddddGGg...y*y.",
    ".....y...ggGGgg......y..",
];

pub(super) const SMALL: [&str; 6] = ["...ghhpsG...", "..ghwhpsdqqr", ".qqphppsdGrr", "qq.ppssdrrr.", "rrrrrrrrd...", "...gddddG..."];

/// The name and the heart in the row of words under the medium and the small planet.
const NAME: &str = "Nikolsita";
const HEART: &str = "♥";

/// The large box's 24 pixel rows with `ornaments`: the planet, the heart in place of its lower right sparkle, the name
/// under it.
pub(super) fn large(ornaments: Ornaments) -> Vec<String> {
    let mut rows: Vec<String> = PLANET.iter().map(|row| (*row).to_owned()).collect();
    rows.resize(2 * usize::from(LARGE_ROWS), ".".repeat(usize::from(LARGE_COLS)));
    if ornaments.heart {
        let (x, y) = HEART_AT;
        for (dy, heart) in HEART_PIXELS.iter().enumerate() {
            rows[y + dy].replace_range(x..x + heart.len(), heart);
        }
    }
    if ornaments.name {
        for (dy, letters) in NAME_PIXELS.iter().enumerate() {
            rows[NAME_AT + dy] = (*letters).to_owned();
        }
    }
    rows
}

/// The rows of the figure box `cols` wide with `ornaments`, one span a cell: each of the three figures has its own
/// width. The medium and the small one are their planet and, under it, the row of words.
pub(super) fn drawn(cols: u16, ornaments: Ornaments) -> Vec<Line<'static>> {
    match cols {
        LARGE_COLS => lines(&large(ornaments)),
        MEDIUM_COLS => lines(&MEDIUM).into_iter().chain([words(MEDIUM_COLS, ornaments)]).collect(),
        _ => lines(&SMALL).into_iter().chain([words(SMALL_COLS, ornaments)]).collect(),
    }
}

/// The row of words, `cols` wide over the night: the name in the bold lavender of the body and the heart in the ring's
/// pink, each when its ornament is on, one space between them, centred; blank with neither.
pub(super) fn words(cols: u16, ornaments: Ornaments) -> Line<'static> {
    let night = Style::new().bg(NIGHT);
    let mut words = Vec::new();
    if ornaments.name {
        let letter = night.fg(BODY).add_modifier(Modifier::BOLD);
        words.extend(NAME.chars().map(|ch| Span::styled(ch.to_string(), letter)));
    }
    if ornaments.heart {
        if !words.is_empty() {
            words.push(Span::styled(" ", night));
        }
        words.push(Span::styled(HEART, night.fg(RING)));
    }
    let width = usize::from(cols);
    let mut spans = vec![Span::styled(" ", night); (width - words.len()) / 2];
    spans.extend(words);
    spans.resize(width, Span::styled(" ", night));
    Line::from(spans)
}

/// `sprite` without its sparkles (`y`, `*`), over whatever is under it: a transparent pixel keeps the cell's own
/// background (the Bandeja draws it on its sheet, not on the night).
pub(super) fn bare(sprite: &[&str]) -> Vec<Line<'static>> {
    let pixel = |row: usize, col: usize| sprite.get(row).and_then(|r| r.chars().nth(col)).filter(|ch| !matches!(ch, 'y' | '*')).and_then(colour);
    let cols = sprite.first().map_or(0, |r| r.chars().count());
    (0..sprite.len() / 2)
        .map(|line| {
            let spans = (0..cols)
                .map(|col| match (pixel(2 * line, col), pixel(2 * line + 1, col)) {
                    (Some(top), Some(bottom)) => Span::styled("▀", Style::new().fg(top).bg(bottom)),
                    (Some(top), None) => Span::styled("▀", Style::new().fg(top)),
                    (None, Some(bottom)) => Span::styled("▄", Style::new().fg(bottom)),
                    (None, None) => Span::raw(" "),
                })
                .collect::<Vec<_>>();
            Line::from(spans)
        })
        .collect()
}

pub(super) fn colour(ch: char) -> Option<Color> {
    PALETTE.iter().find(|(c, _)| *c == ch).map(|(_, colour)| *colour)
}

/// What a colour of the figure is by day in `tones`, `None` for any other: the body goes from its light to its shadow in
/// the tones of the big planet (`scene::planet`), the far half of the ring is paler than the near one, and what glows at
/// night is the sky.
pub(super) fn by_day(colour: Color, tones: &Tones) -> Option<Color> {
    let [near, far] = tones.day?.halo;
    let (part, _) = *PALETTE.iter().find(|(_, own)| *own == colour)?;
    let ([dark, shadow, body, light, core], ring) = (tones.planet, tones.fills.accent2);
    Some(match part {
        'w' => core,
        'h' => mix(light, body, 0.35),
        // Deeper than the big one's: the pixel letters are written in it.
        'p' => mix(body, shadow, 0.65),
        's' => mix(shadow, dark, 0.15),
        'd' => mix(shadow, dark, 0.75),
        'r' => ring,
        'q' => mix(tones.bg, ring, 0.5),
        'k' => mix(ring, Color::Rgb(255, 255, 255), 0.7),
        'G' => mix(near, far, 0.45),
        '*' => near,
        // `g` and `y`.
        _ => far,
    })
}

/// The sprite as `rows / 2` lines of `cols` half-block cells over the night.
pub(super) fn lines<S: AsRef<str>>(sprite: &[S]) -> Vec<Line<'static>> {
    let pixel = |row: usize, col: usize| sprite.get(row).and_then(|r| r.as_ref().chars().nth(col)).and_then(colour);
    let cols = sprite.first().map_or(0, |r| r.as_ref().chars().count());
    (0..sprite.len() / 2)
        .map(|line| {
            let spans = (0..cols)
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
