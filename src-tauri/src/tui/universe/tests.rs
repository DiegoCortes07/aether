use super::*;
use ratatui::buffer::Buffer;

fn painted(w: u16, h: u16) -> Buffer {
    let area = Rect::new(0, 0, w, h);
    let mut buf = Buffer::empty(area);
    paint(&mut buf, area);
    buf
}

#[test]
fn the_background_is_deterministic() {
    assert_eq!(painted(60, 20), painted(60, 20));
    // The same cell is the same star whatever the size of the area around it.
    let (small, big) = (painted(40, 10), painted(70, 30));
    for y in 0..10 {
        for x in 0..40 {
            assert_eq!(small[(x, y)], big[(x, y)], "({x}, {y})");
        }
    }
}

#[test]
fn every_cell_has_the_night_background_and_stars_are_sparse_dim_glyphs() {
    let buf = painted(100, 40);
    let mut stars = 0;
    for cell in buf.content() {
        assert_eq!(cell.bg, NIGHT);
        if cell.symbol() != " " {
            stars += 1;
            assert!(["·", "✦", "⋆"].contains(&cell.symbol()), "{}", cell.symbol());
            assert!(STAR_COLORS.contains(&cell.fg), "{:?}", cell.fg);
        }
    }
    let pct = stars as f64 * 100.0 / 4000.0;
    assert!((2.5..=4.5).contains(&pct), "star density {pct:.2} %");
}

#[test]
fn the_figure_is_twelve_columns_by_four_rows_of_lavender_half_blocks() {
    let lines = figure_lines();
    assert_eq!(lines.len(), 4);
    for line in &lines {
        assert_eq!(line.width(), 12);
        assert!(line.spans.iter().all(|s| ["▀", "▄", " "].contains(&s.content.as_ref())));
        assert!(line.spans.iter().all(|s| s.style.bg == Some(NIGHT) || s.style.bg.is_some()), "never the terminal's own background");
    }
    let colours: Vec<_> = lines.iter().flat_map(|l| l.spans.iter()).filter_map(|s| s.style.fg).collect();
    assert!(colours.contains(&Color::Rgb(0xbc, 0x96, 0xff)), "the body is #bc96ff");
    assert!(colours.contains(&RING), "and it has its ring");
}

#[test]
fn the_figure_needs_30_columns_and_8_rows_and_sits_top_right() {
    for (w, h, fits) in [(30, 8, true), (29, 8, false), (30, 7, false), (60, 20, true)] {
        let l = layout(Rect::new(5, 3, w, h));
        assert_eq!(l.figure.is_some(), fits, "{w}x{h}");
    }
    let area = Rect::new(5, 3, 60, 20);
    let l = layout(area);
    let figure = l.figure.unwrap();
    assert_eq!((figure.width, figure.height, figure.y), (12, 4, area.y));
    assert_eq!(figure.x + figure.width + 1, area.x + area.width, "one column of margin at the right");
}

#[test]
fn text_never_overlaps_the_figure() {
    for (w, h) in [(30, 8), (60, 20), (95, 25)] {
        let area = Rect::new(2, 1, w, h);
        let l = layout(area);
        let figure = l.figure.unwrap();
        assert!(l.head.x + l.head.width <= figure.x, "the head is to the left of the figure");
        assert!(l.body.y >= figure.y + figure.height, "messages start below the figure");
        assert_eq!((l.body.x, l.body.width), (area.x, area.width));
        assert_eq!(l.body.y + l.body.height, area.y + area.height);
    }
    let l = layout(Rect::new(0, 0, 20, 6));
    assert!(l.figure.is_none());
    assert_eq!((l.head.height, l.body.y), (1, 1), "small panels keep one header row");
}
