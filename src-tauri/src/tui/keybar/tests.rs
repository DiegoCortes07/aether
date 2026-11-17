use super::*;
use crate::tui::shortcuts::{BAR_ENTRADA, BAR_RADAR};

fn text(spans: &[Span]) -> String {
    spans.iter().map(|s| s.content.as_ref()).collect()
}

#[test]
fn a_hint_is_its_key_in_a_cap_then_its_word_quietly_two_cells_from_the_next() {
    let spans = spans(&BAR_RADAR[..2], 200);
    assert_eq!(text(&spans), " o  abrir   i  escribir");
    assert_eq!(spans[0], theme::key("o"), "the cap is the one every legend uses");
    assert_eq!(spans[1].style, Style::new().fg(theme::MUTED));
    assert_eq!(width(&spans), text(&spans).chars().count());
}

#[test]
fn a_narrow_room_keeps_the_first_hints_whole_and_drops_the_rest() {
    let whole = text(&spans(BAR_ENTRADA, 500));
    assert_eq!(whole, " Enter  envía   Shift+Enter  línea   ↑  historial   Ctrl+R  buscar   Esc  radar   F1  ayuda");
    // Exactly the first hint, then the first two: a hint never shows without its word, nor its word without its cap.
    let first = " Enter  envía".chars().count();
    assert_eq!(text(&spans(BAR_ENTRADA, first)), " Enter  envía");
    assert_eq!(text(&spans(BAR_ENTRADA, first + 5)), " Enter  envía");
    let two = " Enter  envía   Shift+Enter  línea".chars().count();
    assert_eq!(text(&spans(BAR_ENTRADA, two)), " Enter  envía   Shift+Enter  línea");
    for room in 0..first {
        assert!(spans(BAR_ENTRADA, room).is_empty(), "{room}");
    }
    for room in 0..whole.chars().count() + 2 {
        assert!(width(&spans(BAR_ENTRADA, room)) <= room, "{room}");
    }
}
