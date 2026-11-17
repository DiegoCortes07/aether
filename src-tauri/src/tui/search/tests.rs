use super::*;
use ratatui::style::Color;

fn rows(texts: &[&str]) -> Vec<Line<'static>> {
    texts.iter().map(|t| Line::from(vec![Span::raw(" "), Span::raw((*t).to_owned())])).collect()
}

#[test]
fn every_match_is_found_oldest_first_ignoring_case_and_never_overlapping() {
    let rows = rows(&["Hola mundo", "nada", "HOLA hola", "aaaa"]);
    let found = hits(&rows, "hola");
    assert_eq!(found, [Hit { row: 0, start: 1, len: 4 }, Hit { row: 2, start: 1, len: 4 }, Hit { row: 2, start: 6, len: 4 }]);
    assert_eq!(hits(&rows, "aa").len(), 2, "aaaa holds two matches, not three");
    // Accents are characters of their own; offsets are characters, not bytes.
    let accented = self::rows(&["canción Canción"]);
    assert_eq!(hits(&accented, "CANCIÓN"), [Hit { row: 0, start: 1, len: 7 }, Hit { row: 0, start: 9, len: 7 }]);
}

#[test]
fn a_blank_query_matches_nothing() {
    let rows = rows(&["a b c"]);
    assert!(hits(&rows, "").is_empty());
    assert!(hits(&rows, "   ").is_empty());
}

#[test]
fn a_highlight_keeps_the_text_and_colours_only_the_marked_characters() {
    let line = Line::from(vec![Span::styled("ab", Style::new().fg(Color::Red)), Span::styled("cdef", Style::new().fg(Color::Blue))]);
    let lit = highlight(line.clone(), &[(1, 2, false), (4, 1, true)]);
    assert_eq!(row_text(&lit), "abcdef", "the row says the same");
    let cells: Vec<(String, Option<Color>, Option<Color>)> = lit.spans.iter().map(|s| (s.content.to_string(), s.style.fg, s.style.bg)).collect();
    assert_eq!(cells, [
        ("a".to_owned(), Some(Color::Red), None),
        ("b".to_owned(), Some(theme::CANVAS), Some(theme::AMBER)),
        ("c".to_owned(), Some(theme::CANVAS), Some(theme::AMBER)),
        ("d".to_owned(), Some(Color::Blue), None),
        ("e".to_owned(), Some(theme::CANVAS), Some(theme::CYAN)),
        ("f".to_owned(), Some(Color::Blue), None),
    ]);
    assert_eq!(highlight(line.clone(), &[]), line, "no marks: the row as it was");
}
