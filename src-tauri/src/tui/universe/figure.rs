//! AETHER's figure (T16c; T17b, S23): three pixel sprites drawn with half blocks over the night sky, `LARGE` for roomy
//! panels, `MEDIUM` where the large one does not fit and `SMALL` as the fallback. Render layer only and static.
//!
//! No AETHER orb exists in ui/aether-render.js (`SPRITES` :250-257 holds the five agents and the Gentle Shell rose), so
//! this is a design of the TUI: the ringed lavender planet of T16c and tui-five-adjustments S1b with «Nikolsita» in
//! pixels under it and a heart as its moon. `LARGE` is 30×24 pixels = 30 columns × 12 text rows, as wide as the name
//! is in its font:
//!
//! - rows 0 to 15, three columns in from each side: the planet (24×16), lit from the upper left (tones `h` light, `p`
//!   body `#bc96ff`, `s` mid shadow, `d` shadow, `w` bright core where the light hits), a two tone glow halo (`G`
//!   inner, `g` outer), a ring tilted up to the right (`q` back arc, only outside the body; `r` front arc, over the
//!   body) and satellite sparkles (`*` bright heart, `y` dim arms). The heart takes the place of its lower right
//!   sparkle.
//! - rows 10 to 15, the last seven columns: the heart (`r`, the pink `RING`, and `k`, its one shine pixel), over the
//!   end of the name.
//! - rows 16 and 17: clear.
//! - rows 18 to 23: «Nikolsita» on one line, in `p`.
//!
//! `MEDIUM` is the same planet in a box of 24 columns × 8 text rows, where the pixel name (30 wide) does not fit:
//! 24×14 pixels = 7 text rows of planet (the large one's without its two outer pixel rows, and with the lower right
//! sparkle the large one gives up to its heart), then one row of the terminal's own letters, `Nikolsita ♥` centred
//! (`NAME`: the name in bold `BODY`, the heart in `RING`). `drawn` gives the rows of each box. `SMALL` (12×8) is the
//! initial «N» with the pixel heart. `.` is transparent: the cell shows the night colour, never the terminal's own
//! background. `BODY` and `RING` keep their values: the theme table (`theme::SOURCE`) maps them, so `/theme` recolours
//! the planet's body, the letters, the ring's front arc and the heart; the other tones are kept.
//!
//! The font: cap height 6 pixels, x-height 4 (the last four rows), one transparent column between letters; `N` is 4
//! wide, `i` and `l` 1, the rest 3. The `s` is one unbroken stroke: its two bars joined through the middle column
//! (`.pp`, `p..`, `.pp`, `pp.`). The heart is 7×6: two lobes and a point.
//!
//! Half blocks, as in `sprite.rs`: two pixel rows make one text row; `▀` has the top pixel as foreground and the bottom
//! one as background; top transparent + bottom opaque is `▄`; top opaque + bottom transparent is `▀` over the night;
//! both transparent is a space over the night.
use super::NIGHT;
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

pub(super) const SMALL: [&str; 8] = ["............", "p..p..rr.rr.", "pp.p.rkrrrrr", "pp.p.rrrrrrr", "p.pp..rrrrr.", "p.pp...rrr..", "p..p....r...", "............"];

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

/// The name under the medium planet, in the terminal's own letters.
const NAME: &str = "Nikolsita";
const HEART: &str = "♥";

pub(super) const LARGE: [&str; 24] = [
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
    "...r....gGssssdrrrrrGg..rr.rr.",
    "...rrrrrrrrrrrrrddddG..rkrrrrr",
    ".........gGddddddddGg..rrrrrrr",
    "..........gGGddddGGg....rrrrr.",
    "........y...ggGGgg.......rrr..",
    "..........................r...",
    "..............................",
    "..............................",
    "p..p.p.p.......p.....p..p.....",
    "pp.p...p.......p........p.....",
    "pp.p.p.p.p.ppp.p..pp.p.ppp.pp.",
    "p.pp.p.pp..p.p.p.p...p..p...pp",
    "p.pp.p.p.p.p.p.p..pp.p..p..p.p",
    "p..p.p.p.p.ppp.p.pp..p...p.ppp",
];

/// The rows of the figure box `cols` wide, one span a cell: each of the three figures has its own width. The medium
/// one is its planet and, under it, the name row.
pub(super) fn drawn(cols: u16) -> Vec<Line<'static>> {
    match cols {
        LARGE_COLS => lines(&LARGE),
        MEDIUM_COLS => lines(&MEDIUM).into_iter().chain([name_row()]).collect(),
        _ => lines(&SMALL),
    }
}

/// `Nikolsita ♥` centred in the medium box, over the night: the name in the bold lavender of the body, the heart in
/// the ring's pink.
fn name_row() -> Line<'static> {
    let night = Style::new().bg(NIGHT);
    let letter = night.fg(BODY).add_modifier(Modifier::BOLD);
    let width = usize::from(MEDIUM_COLS);
    let left = (width - NAME.chars().count() - 2) / 2;
    let mut spans = vec![Span::styled(" ", night); left];
    spans.extend(NAME.chars().map(|ch| Span::styled(ch.to_string(), letter)));
    spans.extend([Span::styled(" ", night), Span::styled(HEART, night.fg(RING))]);
    spans.resize(width, Span::styled(" ", night));
    Line::from(spans)
}

pub(super) fn colour(ch: char) -> Option<Color> {
    PALETTE.iter().find(|(c, _)| *c == ch).map(|(_, colour)| *colour)
}

/// The sprite as `rows / 2` lines of `cols` half-block cells over the night.
pub(super) fn lines(sprite: &[&str]) -> Vec<Line<'static>> {
    let pixel = |row: usize, col: usize| sprite.get(row).and_then(|r| r.chars().nth(col)).and_then(colour);
    let cols = sprite.first().map_or(0, |r| r.chars().count());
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
