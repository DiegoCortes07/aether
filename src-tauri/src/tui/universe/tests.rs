use super::figure::{self, LARGE, PALETTE, SMALL};
use super::*;
use ratatui::buffer::Buffer;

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
fn both_sprites_have_their_size_and_every_row_has_the_same_width() {
    assert_eq!((LARGE.len(), SMALL.len()), (16, 8));
    for row in LARGE {
        assert_eq!(row.chars().count(), 24, "{row}");
    }
    for row in SMALL {
        assert_eq!(row.chars().count(), 12, "{row}");
    }
}

#[test]
fn every_palette_char_used_is_mapped_and_the_palette_has_no_duplicates() {
    for ch in LARGE.iter().chain(SMALL.iter()).flat_map(|r| r.chars()) {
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

#[test]
fn the_large_figure_shades_with_lavender_tones_a_bright_core_a_halo_a_ring_and_sparkles() {
    let colours: Vec<Color> = LARGE.iter().flat_map(|r| r.chars()).filter_map(figure::colour).collect();
    assert!(colours.contains(&BODY), "the body is #bc96ff");
    assert!(colours.contains(&RING), "and it has its ring");
    for ch in ['h', 'p', 's', 'd'] {
        assert!(LARGE.iter().any(|r| r.contains(ch)), "tone {ch}");
    }
    assert!(LARGE.iter().any(|r| r.contains('w')), "bright core");
    assert!(LARGE.iter().any(|r| r.contains('g')) && LARGE.iter().any(|r| r.contains('G')), "two halo tones");
    assert!(LARGE.iter().any(|r| r.contains('*')), "sparkles");
    // The light comes from one side, so the lit pixels are not mirrored.
    let (mut left, mut right) = (0u32, 0u32);
    for row in LARGE {
        for (i, ch) in row.chars().enumerate() {
            if matches!(ch, 'h' | 'w') {
                if i < 12 {
                    left += 1;
                } else {
                    right += 1;
                }
            }
        }
    }
    assert!(left > right, "lit from the upper left ({left} vs {right})");
}

#[test]
fn the_figure_lines_are_half_blocks_over_the_night_never_the_terminals_background() {
    for (sprite, cols, rows) in [(&LARGE[..], 24, 8), (&SMALL[..], 12, 4)] {
        let lines = figure::lines(sprite);
        assert_eq!(lines.len(), rows);
        for line in &lines {
            assert_eq!(line.width(), cols);
            assert!(line.spans.iter().all(|s| ["▀", "▄", " "].contains(&s.content.as_ref())));
            assert!(line.spans.iter().all(|s| s.style.bg.is_some()), "never the terminal's own background");
        }
    }
    let colours: Vec<_> = figure::lines(&SMALL).iter().flat_map(|l| l.spans.iter()).filter_map(|s| s.style.fg).collect();
    assert!(colours.contains(&BODY) && colours.contains(&RING), "the fallback keeps the planet and its ring");
}

#[test]
fn transparent_pixels_show_the_sky_colour_behind_them() {
    let buf = painted(80, 20);
    let figure = layout(Rect::new(0, 0, 80, 20)).figure.unwrap();
    assert_eq!((figure.width, figure.height), (24, 8));
    let mut empty = 0;
    for line in 0..8u16 {
        for col in 0..24u16 {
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
fn the_large_figure_needs_53_columns_and_14_rows_the_small_one_30_and_8_and_both_sit_top_right() {
    let size = |w, h| layout(Rect::new(5, 3, w, h)).figure.map(|f| (f.width, f.height));
    for (w, h, want) in [
        (53, 14, Some((24, 8))),
        (52, 14, Some((12, 4))),
        (53, 13, Some((12, 4))),
        (120, 40, Some((24, 8))),
        (30, 8, Some((12, 4))),
        (29, 8, None),
        (30, 7, None),
        (20, 6, None),
    ] {
        assert_eq!(size(w, h), want, "{w}x{h}");
    }
    for (w, h) in [(60, 20), (40, 12)] {
        let area = Rect::new(5, 3, w, h);
        let figure = layout(area).figure.unwrap();
        assert_eq!(figure.y, area.y);
        assert_eq!(figure.x + figure.width + 1, area.x + area.width, "one column of margin at the right");
    }
}

#[test]
fn text_never_overlaps_the_figure() {
    for (w, h) in [(30, 8), (40, 12), (53, 14), (60, 20), (95, 25), (120, 40), (100, 30), (80, 40)] {
        let area = Rect::new(2, 1, w, h);
        let l = layout(area);
        let figure = l.figure.unwrap();
        assert!(l.head.x + l.head.width <= figure.x, "{w}x{h}: the head is to the left of the figure");
        assert!(l.head.width >= 17, "{w}x{h}: room for the name");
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
