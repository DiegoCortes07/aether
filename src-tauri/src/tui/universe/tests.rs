use super::figure::{self, LARGE, MEDIUM, PALETTE, SMALL};
use super::*;
use ratatui::buffer::Buffer;
use ratatui::style::Modifier;

fn painted(w: u16, h: u16) -> Buffer {
    let area = Rect::new(0, 0, w, h);
    let mut buf = Buffer::empty(area);
    paint(&mut buf, area);
    buf
}

/// Only the sky: the figure is anchored to the right edge, so it is the one thing that depends on the size.
fn sky(w: u16, h: u16) -> Buffer {
    let area = Rect::new(0, 0, w, h);
    let mut buf = Buffer::empty(area);
    paint_sky(&mut buf, area);
    buf
}

fn pixel(sprite: &[&str], row: usize, col: usize) -> Option<Color> {
    sprite[row].chars().nth(col).and_then(figure::colour)
}

#[test]
fn the_background_is_deterministic() {
    assert_eq!(painted(60, 20), painted(60, 20));
    assert_eq!(painted(120, 40), painted(120, 40), "the figure too");
    // The same cell is the same star whatever the size of the area around it.
    let (small, big) = (sky(40, 10), sky(70, 30));
    for y in 0..10 {
        for x in 0..40 {
            assert_eq!(small[(x, y)], big[(x, y)], "({x}, {y})");
        }
    }
}

#[test]
fn every_cell_has_the_night_background_and_stars_are_sparse_dim_glyphs_or_few_bright_ones() {
    let buf = sky(100, 40);
    let (mut stars, mut bright) = (0, 0);
    for cell in buf.content() {
        assert_eq!(cell.bg, NIGHT);
        if cell.symbol() != " " {
            stars += 1;
            assert!(["·", "✦", "⋆"].contains(&cell.symbol()), "{}", cell.symbol());
            if cell.fg == BRIGHT_STAR {
                bright += 1;
                assert_eq!(cell.symbol(), "✦", "only the heart of a bright star is bright");
            } else {
                assert!(STAR_COLORS.contains(&cell.fg), "{:?}", cell.fg);
            }
        }
    }
    let pct = stars as f64 * 100.0 / 4000.0;
    assert!((2.5..=6.0).contains(&pct), "star density {pct:.2} %");
    assert!((3..=40).contains(&bright), "{bright} bright stars at 100x40");
}

// chat-decision-selector S3: the strip of sky a block of text draws for itself.
#[test]
fn a_strip_of_sky_is_the_same_every_time_stays_inside_its_width_and_uses_the_skys_own_stars() {
    for width in [0, 1, 3, 12, 23, 48, 95] {
        let stars = strip(width);
        assert_eq!(stars, strip(width), "a pure function of the width: {width}");
        let mut last = None;
        for (x, glyph, colour) in &stars {
            assert!(*x < width, "{x} of {width}");
            assert!(last.is_none_or(|before| *x >= before + 4), "stars never touch: {stars:?}");
            last = Some(*x);
            assert!(["·", "⋆", "✦"].contains(glyph), "{glyph}");
            if *glyph == "✦" {
                assert_eq!(*colour, BRIGHT_STAR, "only the brightest glyph is bright");
            } else {
                assert!(STAR_COLORS.contains(colour), "{colour:?}");
            }
        }
        if width >= 12 {
            // One row must still read as sky: a star at least every eight cells.
            assert!(stars.len() >= width / 8, "{width}: {stars:?}");
        }
    }
    let glyphs: Vec<&str> = strip(95).into_iter().map(|(_, glyph, _)| glyph).collect();
    assert!(["·", "⋆", "✦"].iter().all(|glyph| glyphs.contains(glyph)), "a wide strip holds every kind of star: {glyphs:?}");
}

#[test]
fn a_bright_star_is_a_small_cross_of_dim_dots_around_a_bright_heart() {
    let buf = sky(200, 80);
    let mut seen = 0;
    for y in 1..79 {
        for x in 1..199 {
            if buf[(x, y)].fg == BRIGHT_STAR && buf[(x, y)].symbol() == "✦" {
                seen += 1;
                for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                    let n = &buf[((x as i32 + dx) as u16, (y as i32 + dy) as u16)];
                    assert_ne!(n.symbol(), " ", "arm of ({x}, {y})");
                }
            }
        }
    }
    assert!(seen > 0);
}

#[test]
fn the_three_sprites_have_their_size_and_every_row_has_the_same_width() {
    assert_eq!((LARGE.len(), MEDIUM.len(), SMALL.len()), (24, 14, 8));
    for row in LARGE {
        assert_eq!(row.chars().count(), 30, "{row}");
    }
    for row in MEDIUM {
        assert_eq!(row.chars().count(), 24, "{row}");
    }
    for row in SMALL {
        assert_eq!(row.chars().count(), 12, "{row}");
    }
}

#[test]
fn every_palette_char_used_is_mapped_and_the_palette_has_no_duplicates() {
    for ch in LARGE.iter().chain(MEDIUM.iter()).chain(SMALL.iter()).flat_map(|r| r.chars()) {
        assert!(ch == '.' || figure::colour(ch).is_some(), "unmapped {ch:?}");
    }
    assert_eq!(figure::colour('.'), None);
    for (i, (ch, _)) in PALETTE.iter().enumerate() {
        assert!(*ch != '.' && PALETTE[..i].iter().all(|(o, _)| o != ch), "{ch:?}");
    }
    // Every entry earns its place in the large figure.
    for (ch, _) in PALETTE {
        assert!(LARGE.iter().any(|r| r.contains(ch)), "{ch:?} unused in LARGE");
    }
}

/// The pixel font the figure spells with: cap height 6, x-height 4 (the last four rows), `#` lit.
const GLYPHS: [(char, [&str; 6]); 8] = [
    ('N', ["#..#", "##.#", "##.#", "#.##", "#.##", "#..#"]),
    ('i', ["#", ".", "#", "#", "#", "#"]),
    ('k', ["#..", "#..", "#.#", "##.", "#.#", "#.#"]),
    ('o', ["...", "...", "###", "#.#", "#.#", "###"]),
    ('l', ["#", "#", "#", "#", "#", "#"]),
    ('s', ["...", "...", ".##", "#..", ".##", "##."]),
    ('t', [".#.", ".#.", "###", ".#.", ".#.", "..#"]),
    ('a', ["...", "...", "##.", ".##", "#.#", "###"]),
];
/// The heart beside the name: two lobes and a point, 7×6.
const HEART: [&str; 6] = [".##.##.", "#######", "#######", ".#####.", "..###..", "...#..."];

/// `word` in `GLYPHS`, one transparent column between letters.
fn spelled(word: &str) -> Vec<String> {
    let glyph = |ch: char| GLYPHS.iter().find(|(c, _)| *c == ch).map(|(_, rows)| rows).expect("in the font");
    (0..6).map(|row| word.chars().map(|ch| glyph(ch)[row]).collect::<Vec<_>>().join(".")).collect()
}

/// A box of the sprite as a mask: `#` for an opaque pixel, `.` for a transparent one.
fn mask(sprite: &[&str], (x, y, w, h): (usize, usize, usize, usize)) -> Vec<String> {
    (y..y + h).map(|row| (x..x + w).map(|col| if pixel(sprite, row, col).is_some() { '#' } else { '.' }).collect()).collect()
}

/// The colours of the opaque pixels inside a box of the sprite.
fn colours_in(sprite: &[&str], (x, y, w, h): (usize, usize, usize, usize)) -> Vec<Color> {
    (y..y + h).flat_map(|row| (x..x + w).map(move |col| (row, col))).filter_map(|(row, col)| pixel(sprite, row, col)).collect()
}

/// Checks the sprite draws exactly `words` (each at its top-left pixel, in `BODY`) and the heart (at its top-left pixel,
/// in `RING` save one lighter shine), and nothing else.
fn assert_spells(sprite: &[&str], words: &[(&str, usize, usize)], heart: (usize, usize)) {
    let mut boxes = Vec::new();
    for &(word, x, y) in words {
        let want = spelled(word);
        let area = (x, y, want[0].len(), 6);
        assert_eq!(mask(sprite, area), want, "{word:?} at ({x}, {y})");
        assert!(colours_in(sprite, area).iter().all(|c| *c == BODY), "{word:?} is drawn in the lavender body colour");
        boxes.push(area);
    }
    let area = (heart.0, heart.1, 7, 6);
    assert_eq!(mask(sprite, area), HEART, "the heart at {heart:?}");
    let pinks = colours_in(sprite, area);
    assert!(pinks.iter().filter(|c| **c == RING).count() >= pinks.len() - 1, "the heart is the ring pink, one shine pixel at most");
    assert!(!pinks.contains(&BODY), "and never the letters' colour");
    boxes.push(area);
    for (row, line) in sprite.iter().enumerate() {
        for col in 0..line.chars().count() {
            let inside = boxes.iter().any(|&(x, y, w, h)| (x..x + w).contains(&col) && (y..y + h).contains(&row));
            assert!(inside || pixel(sprite, row, col).is_none(), "nothing else is drawn: pixel ({col}, {row})");
        }
    }
}

/// The chars of the sprite outside `boxes`, each with its (column, row).
fn outside(sprite: &[&str], boxes: &[(usize, usize, usize, usize)]) -> Vec<(char, usize, usize)> {
    let inside = |col: usize, row: usize| boxes.iter().any(|&(x, y, w, h)| (x..x + w).contains(&col) && (y..y + h).contains(&row));
    sprite.iter().enumerate().flat_map(|(row, line)| line.chars().enumerate().map(move |(col, ch)| (ch, col, row))).filter(|&(ch, col, row)| ch != '.' && !inside(col, row)).collect()
}

#[test]
fn the_large_figure_is_the_ringed_planet_over_nikolsita_on_one_line_with_the_heart_as_its_moon() {
    // «Nikolsita» on one line (30 pixels in this font, the width of the figure) under the planet, two clear pixel rows
    // between them; the heart floats at the planet's lower right, over the end of the name.
    let (name, heart) = ((0, 18, 30, 6), (23, 10, 7, 6));
    assert_eq!(mask(&LARGE, name), spelled("Nikolsita"), "the name under the planet");
    assert!(colours_in(&LARGE, name).iter().all(|c| *c == BODY), "the name is drawn in the lavender body colour");
    assert_eq!(mask(&LARGE, heart), HEART, "the heart at {heart:?}");
    let pinks = colours_in(&LARGE, heart);
    assert!(pinks.iter().filter(|c| **c == RING).count() == pinks.len() - 1, "the heart is the ring pink with one shine pixel");
    assert_eq!(mask(&LARGE, (0, 16, 30, 2)), ["..............................", ".............................."], "clear rows between the planet and the name");

    // Everything else is the planet: inside its 24×16 box (three columns in from each side), lit from the upper left,
    // with its halo, both arcs of the ring and its sparkles.
    let planet = outside(&LARGE, &[name, heart]);
    assert!(planet.iter().all(|&(_, col, row)| (3..27).contains(&col) && row < 16), "the planet keeps to its box");
    for tone in ['w', 'h', 'p', 's', 'd', 'G', 'g', 'r', 'q', '*', 'y'] {
        assert!(planet.iter().any(|&(ch, _, _)| ch == tone), "the planet keeps its tone {tone:?}");
    }
    assert!(planet.iter().filter(|p| p.0 == 'w').all(|&(_, col, row)| col < 15 && row < 8), "the bright core is where the light hits, upper left");
    assert!(planet.iter().filter(|p| p.0 == 'd').all(|&(_, col, row)| col > 12 || row > 8), "the shadow is on the far side, lower right");
    assert!(!planet.iter().any(|p| p.0 == 'k'), "the heart's shine is the heart's alone");
    let row = |r: usize| planet.iter().filter(|p| p.2 == r).map(|p| p.1).collect::<Vec<_>>();
    assert_eq!((row(11).first().copied(), row(4).last().copied()), (Some(3), Some(26)), "the ring spans the whole box, low on the left and high on the right");
}

#[test]
fn the_medium_figure_is_the_same_planet_over_the_name_and_a_heart_in_the_terminals_own_letters() {
    // The planet of the large figure without its two outer pixel rows (14 rows = 7 text rows), with the sparkle the
    // large one gives up to its heart.
    for (row, line) in MEDIUM.iter().enumerate() {
        for (col, ch) in line.chars().enumerate() {
            let hearts = col + 3 >= 23 && row + 1 >= 10;
            assert!(hearts || LARGE[row + 1].chars().nth(col + 3) == Some(ch), "pixel ({col}, {row}) is the large planet's");
        }
    }
    assert!(MEDIUM[11..14].iter().any(|r| r[20..].contains('*')), "the lower right sparkle is back");

    // Eight rows in the box: the seven of the planet and the name under it, centred, one cell a span as the rest.
    let rows = figure::drawn(24);
    assert_eq!(rows.len(), 8);
    assert_eq!(rows[..7], figure::lines(&MEDIUM)[..]);
    let name = &rows[7];
    assert_eq!(name.spans.len(), 24);
    assert_eq!(name.spans.iter().map(|s| s.content.as_ref()).collect::<String>(), "      Nikolsita ♥       ");
    assert!(name.spans.iter().all(|s| s.style.bg == Some(NIGHT)), "never the terminal's own background");
    for (i, span) in name.spans.iter().enumerate() {
        match span.content.as_ref() {
            " " => {}
            "♥" => assert_eq!(span.style.fg, Some(RING), "the heart is the ring pink"),
            _ => assert!(span.style.fg == Some(BODY) && span.style.add_modifier.contains(Modifier::BOLD), "letter {i} is the bold lavender of the body"),
        }
    }
}

#[test]
fn the_large_and_the_small_boxes_draw_only_their_pixels() {
    assert_eq!(figure::drawn(30), figure::lines(&LARGE));
    assert_eq!(figure::drawn(12), figure::lines(&SMALL));
}

#[test]
fn the_small_figure_is_the_initial_with_the_heart_beside_it() {
    assert_spells(&SMALL, &[("N", 0, 1)], (5, 1));
}

#[test]
fn the_figure_lines_are_half_blocks_over_the_night_never_the_terminals_background() {
    for (sprite, cols, rows) in [(&LARGE[..], 30, 12), (&MEDIUM[..], 24, 7), (&SMALL[..], 12, 4)] {
        let lines = figure::lines(sprite);
        assert_eq!(lines.len(), rows);
        for line in &lines {
            assert_eq!(line.width(), cols);
            assert!(line.spans.iter().all(|s| ["▀", "▄", " "].contains(&s.content.as_ref())));
            assert!(line.spans.iter().all(|s| s.style.bg.is_some()), "never the terminal's own background");
        }
    }
    let colours: Vec<_> = figure::lines(&SMALL).iter().flat_map(|l| l.spans.iter()).filter_map(|s| s.style.fg).collect();
    assert!(colours.contains(&BODY) && colours.contains(&RING), "the fallback keeps the lavender letter and the pink heart");
}

#[test]
fn each_size_of_panel_draws_its_own_figure() {
    for (w, h, cols) in [(80u16, 20u16, 30u16), (56, 16, 24), (40, 12, 12)] {
        let buf = painted(w, h);
        let figure = layout(Rect::new(0, 0, w, h)).figure.unwrap();
        let rows = figure::drawn(cols);
        assert_eq!((figure.width, usize::from(figure.height)), (cols, rows.len()), "{w}x{h}");
        for (dy, line) in rows.iter().enumerate() {
            assert_eq!(line.spans.len(), usize::from(figure.width), "{w}x{h}");
            for (dx, span) in line.spans.iter().enumerate() {
                let cell = &buf[(figure.x + dx as u16, figure.y + dy as u16)];
                assert_eq!((cell.symbol(), Some(cell.bg)), (span.content.as_ref(), span.style.bg), "{w}x{h} ({dx}, {dy})");
                assert!(span.style.fg.is_none_or(|fg| fg == cell.fg), "{w}x{h} ({dx}, {dy})");
            }
        }
    }
}

#[test]
fn transparent_pixels_show_the_sky_colour_behind_them() {
    let buf = painted(80, 20);
    let figure = layout(Rect::new(0, 0, 80, 20)).figure.unwrap();
    assert_eq!((figure.width, figure.height), (30, 12));
    let mut empty = 0;
    for line in 0..12u16 {
        for col in 0..30u16 {
            let (top, bottom) = (pixel(&LARGE, usize::from(2 * line), usize::from(col)), pixel(&LARGE, usize::from(2 * line + 1), usize::from(col)));
            let cell = &buf[(figure.x + col, figure.y + line)];
            match (top, bottom) {
                (None, None) => {
                    empty += 1;
                    assert_eq!((cell.symbol(), cell.bg), (" ", NIGHT), "({col}, {line})");
                }
                (Some(t), None) => assert_eq!((cell.symbol(), cell.fg, cell.bg), ("▀", t, NIGHT), "({col}, {line})"),
                (None, Some(b)) => assert_eq!((cell.symbol(), cell.fg, cell.bg), ("▄", b, NIGHT), "({col}, {line})"),
                (Some(t), Some(b)) => assert_eq!((cell.symbol(), cell.fg, cell.bg), ("▀", t, b), "({col}, {line})"),
            }
        }
    }
    assert!(empty > 0, "the corners are open sky");
}

#[test]
fn the_large_figure_needs_59_columns_and_18_rows_the_medium_one_53_and_14_the_small_one_30_and_8_and_all_sit_top_right() {
    let size = |w, h| layout(Rect::new(5, 3, w, h)).figure.map(|f| (f.width, f.height));
    for (w, h, want) in [
        (59, 18, Some((30, 12))),
        (58, 18, Some((24, 8))),
        (59, 17, Some((24, 8))),
        (120, 40, Some((30, 12))),
        (53, 14, Some((24, 8))),
        (120, 14, Some((24, 8))),
        (52, 14, Some((12, 4))),
        (53, 13, Some((12, 4))),
        (30, 8, Some((12, 4))),
        (29, 8, None),
        (30, 7, None),
        (20, 6, None),
    ] {
        assert_eq!(size(w, h), want, "{w}x{h}");
    }
    for (w, h) in [(60, 20), (56, 16), (40, 12)] {
        let area = Rect::new(5, 3, w, h);
        let figure = layout(area).figure.unwrap();
        assert_eq!(figure.y, area.y);
        assert_eq!(figure.x + figure.width + 1, area.x + area.width, "one column of margin at the right");
    }
}

#[test]
fn text_never_overlaps_the_figure() {
    for (w, h) in [(30, 8), (40, 12), (53, 14), (59, 18), (60, 20), (95, 25), (120, 40), (100, 30), (80, 40)] {
        let area = Rect::new(2, 1, w, h);
        let l = layout(area);
        let figure = l.figure.unwrap();
        assert!(l.head.x + l.head.width <= figure.x, "{w}x{h}: the head is to the left of the figure");
        assert!(l.head.width >= if figure.width >= 24 { 28 } else { 17 }, "{w}x{h}: room for the state and its note");
        assert!(l.body.height >= if figure.width >= 24 { 6 } else { 4 }, "{w}x{h}: room for the conversation");
        assert!(l.body.y >= figure.y + figure.height, "{w}x{h}: messages start below the figure");
        assert!(l.body.height >= 4, "{w}x{h}: and keep room");
        assert_eq!((l.body.x, l.body.width), (area.x, area.width));
        assert_eq!(l.body.y + l.body.height, area.y + area.height);
        assert!(figure.x >= area.x && figure.right() <= area.right() && figure.bottom() <= area.bottom());
    }
    let l = layout(Rect::new(0, 0, 20, 6));
    assert!(l.figure.is_none());
    assert_eq!((l.head.height, l.body.y), (1, 1), "small panels keep one header row");
}

#[test]
fn painting_never_leaves_half_blocks_outside_the_figure_so_text_rows_stay_sky() {
    for (w, h) in [(120, 40), (100, 30), (80, 40)] {
        let buf = painted(w, h);
        let l = layout(Rect::new(0, 0, w, h));
        let figure = l.figure.unwrap();
        for y in 0..h {
            for x in 0..w {
                if figure.contains((x, y).into()) {
                    continue;
                }
                let cell = &buf[(x, y)];
                assert_eq!(cell.bg, NIGHT, "{w}x{h} ({x}, {y})");
                assert!(!["▀", "▄"].contains(&cell.symbol()), "{w}x{h} ({x}, {y})");
            }
        }
        for cell in l.body.positions().chain(l.head.positions()) {
            assert!(!figure.contains(cell), "{w}x{h}");
        }
    }
}
