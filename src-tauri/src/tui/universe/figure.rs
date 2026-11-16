//! AETHER's figure (T16c; T17b, S23): two pixel sprites drawn with half blocks over the night sky, `LARGE` for roomy
//! panels and `SMALL` as the fallback. Render layer only and static.
//!
//! No AETHER orb exists in ui/aether-render.js (`SPRITES` :250-257 holds the five agents and the Gentle Shell rose), so
//! this is a design of the TUI. `LARGE` is 24×16 pixels = 24 columns × 8 text rows: a lavender planet lit from the upper
//! left (tones `h` light, `p` body `#bc96ff`, `s` mid shadow, `d` shadow, `w` bright core where the light hits), a two
//! tone glow halo (`G` inner, `g` outer), a ring tilted up to the right (`q` back arc, only outside the body; `r` front
//! arc, over the body) and satellite sparkles (`*` bright heart, `y` dim arms). `SMALL` is the first 12×8 ringed planet
//! (`p h d r`). `.` is transparent: the cell shows the night colour, never the terminal's own background.
//!
//! The pixels of `LARGE` (tui-five-adjustments S1b) keep that design and redraw it cleanly: a round body of radius 5.8
//! pixels shaded per pixel from the upper-left light, a halo one pixel thin (`G`) fading to `g` so it reads as a glow
//! rather than a dark square, and a one-pixel ring traced on a smooth ellipse tilted 12° up to the right.
//!
//! Half blocks, as in `sprite.rs`: two pixel rows make one text row; `▀` has the top pixel as foreground and the bottom
//! one as background; top transparent + bottom opaque is `▄`; top opaque + bottom transparent is `▀` over the night;
//! both transparent is a space over the night.
use super::NIGHT;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

pub(super) const BODY: Color = Color::Rgb(0xbc, 0x96, 0xff);
pub(super) const RING: Color = Color::Rgb(255, 150, 210);

/// Every char a sprite may use besides `.`.
pub(super) const PALETTE: [(char, Color); 11] = [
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
];

pub(super) const LARGE_COLS: u16 = 24;
pub(super) const LARGE_ROWS: u16 = 8;
pub(super) const SMALL_COLS: u16 = 12;
pub(super) const SMALL_ROWS: u16 = 4;

pub(super) const SMALL: [&str; 8] = ["....hhpp....", "..hhhppppp..", ".hhpppppppd.", "rrrrrrrrrrrr", ".pppppppddd.", "..ppppdddd..", "...pddddd...", "....dddd...."];

pub(super) const LARGE: [&str; 16] = [
    "....................y...",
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
    "........................",
];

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
