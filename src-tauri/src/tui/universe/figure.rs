//! AETHER's figure (T16c; T17b, S23): two pixel sprites drawn with half blocks over the night sky, `LARGE` for roomy
//! panels and `SMALL` as the fallback. Render layer only and static.
//!
//! No AETHER orb exists in ui/aether-render.js (`SPRITES` :250-257 holds the five agents and the Gentle Shell rose), so
//! this is a design of the TUI. It spells «Nikolsita» in pixels with a heart beside it (it replaced the ringed lavender
//! planet of T16c and tui-five-adjustments S1b, in the same box). `LARGE` is 24×16 pixels = 24 columns × 8 text rows:
//! «Nikolsita» is 30 pixels wide in its font, more than the 24 of the box, so it takes two lines, «Nikol» over «sita»,
//! with the heart to their right, centred on them. `SMALL` (12×8) is the initial «N» with the same heart. `p` is a
//! letter (the lavender body `#bc96ff`), `r` the heart (the pink `RING`) and `w` the heart's one shine pixel; `.` is
//! transparent: the cell shows the night colour, never the terminal's own background. `BODY` and `RING` keep their
//! values: the theme table (`theme::SOURCE`) maps them, so `/theme` recolours the letters and the heart.
//!
//! The font: cap height 6 pixels, x-height 4 (the last four rows), one transparent column between letters; `N` is 4
//! wide, `i` and `l` 1, the rest 3. The heart is 7×6: two lobes and a point.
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
pub(super) const PALETTE: [(char, Color); 3] = [('p', BODY), ('r', RING), ('w', Color::Rgb(0xff, 0xd8, 0xee))];

pub(super) const LARGE_COLS: u16 = 24;
pub(super) const LARGE_ROWS: u16 = 8;
pub(super) const SMALL_COLS: u16 = 12;
pub(super) const SMALL_ROWS: u16 = 4;

pub(super) const SMALL: [&str; 8] = ["............", "p..p..rr.rr.", "pp.p.rwrrrrr", "pp.p.rrrrrrr", "p.pp..rrrrr.", "p.pp...rrr..", "p..p....r...", "............"];

pub(super) const LARGE: [&str; 16] = [
    "........................",
    "p..p.p.p.......p........",
    "pp.p...p.......p........",
    "pp.p.p.p.p.ppp.p........",
    "p.pp.p.pp..p.p.p..rr.rr.",
    "p.pp.p.p.p.p.p.p.rwrrrrr",
    "p..p.p.p.p.ppp.p.rrrrrrr",
    "..................rrrrr.",
    ".....p..p..........rrr..",
    "........p...........r...",
    "..pp.p.ppp.pp...........",
    ".p...p..p...pp..........",
    "...p.p..p..p.p..........",
    ".pp..p...p.ppp..........",
    "........................",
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
