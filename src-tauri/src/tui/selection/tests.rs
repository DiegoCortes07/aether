use super::*;
use ratatui::layout::Rect;

fn buffer(rows: &[&str]) -> Buffer {
    let width = rows.iter().map(|r| Span::raw(*r).width()).max().unwrap_or(0) as u16;
    let mut buf = Buffer::empty(Rect::new(0, 0, width, rows.len() as u16));
    for (y, row) in rows.iter().enumerate() {
        buf.set_string(0, y as u16, row, ratatui::style::Style::new());
    }
    buf
}

fn drag(from: (u16, u16), to: (u16, u16)) -> Selection {
    let mut s = Selection::new(Position::new(from.0, from.1));
    s.extend(Position::new(to.0, to.1));
    s
}

#[test]
fn a_press_without_a_drag_selects_nothing() {
    let s = Selection::new(Position::new(3, 1));
    assert!(s.is_empty() && !s.contains(Position::new(3, 1)));
    assert_eq!(s.text(&buffer(&["hola mundo", "adiós"])), "");
}

#[test]
fn a_drag_on_one_row_selects_the_cells_between_both_ends_whichever_way_it_goes() {
    let buf = buffer(&["hola mundo cruel"]);
    assert_eq!(drag((5, 0), (9, 0)).text(&buf), "mundo");
    assert_eq!(drag((9, 0), (5, 0)).text(&buf), "mundo", "dragging to the left selects the same cells");
}

#[test]
fn a_drag_over_rows_selects_in_reading_order_and_drops_the_blank_end_of_each_row() {
    let buf = buffer(&["primera línea      ", "segunda línea", "tercera línea"]);
    assert_eq!(drag((8, 0), (6, 2)).text(&buf), "línea\nsegunda línea\ntercera");
    assert_eq!(drag((6, 2), (8, 0)).text(&buf), "línea\nsegunda línea\ntercera", "bottom-up gives the same text");
}

#[test]
fn a_wide_character_is_copied_once() {
    let buf = buffer(&["a界b"]);
    assert_eq!(drag((0, 0), (3, 0)).text(&buf), "a界b");
}

#[test]
fn painting_reverses_exactly_the_selected_cells() {
    let mut buf = buffer(&["abcdef", "ghijkl"]);
    drag((4, 0), (1, 1)).paint(&mut buf);
    let reversed: Vec<(u16, u16)> = (0..2).flat_map(|y| (0..6).map(move |x| (x, y))).filter(|&(x, y)| buf[(x, y)].modifier.contains(Modifier::REVERSED)).collect();
    assert_eq!(reversed, [(4, 0), (5, 0), (0, 1), (1, 1)]);
}
