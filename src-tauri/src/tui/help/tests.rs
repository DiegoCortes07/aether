use super::*;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::Terminal;

fn text(line: &Line) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}

/// The help window drawn in a body that is the whole `w`×`h` screen, scrolled to `scroll`.
fn drawn(w: u16, h: u16, scroll: usize) -> Buffer { drawn_doc(w, h, scroll, None) }

/// The same window showing `doc` instead of the help (`None`: the help).
fn drawn_doc(w: u16, h: u16, scroll: usize, doc: Option<&Doc>) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|f| render(f, f.area(), scroll, doc)).unwrap();
    terminal.backend().buffer().clone()
}

fn row(buf: &Buffer, y: u16) -> String {
    (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect()
}

#[test]
fn the_contexts_come_in_the_order_they_first_appear_in_the_table_each_once() {
    let contexts = contexts();
    assert_eq!(contexts.first(), Some(&shortcuts::GLOBAL), "F1 opens the table");
    for (i, context) in contexts.iter().enumerate() {
        assert!(!contexts[i + 1..].contains(context), "{context} twice");
    }
    // The terminal's mouse rows come after the history mode in the table: they are listed under «terminal» anyway.
    let at = |name: &str| contexts.iter().position(|c| *c == name).unwrap();
    assert!(at(shortcuts::RADAR) < at(shortcuts::ENTRADA) && at(shortcuts::TERMINAL) < at(shortcuts::HISTORIAL) && at(shortcuts::HISTORIAL) < at(shortcuts::AYUDA));
    assert_eq!(contexts.len(), shortcuts::SHORTCUTS.iter().map(|s| s.context).collect::<std::collections::HashSet<_>>().len());
}

#[test]
fn the_lines_are_the_legend_then_every_context_under_its_heading() {
    let lines = lines(100);
    let texts: Vec<String> = lines.iter().map(text).collect();
    assert_eq!(texts[0], LEGEND_HEADING);
    let legend: Vec<String> = legend::lines().iter().map(text).collect();
    assert_eq!(texts[1..=legend.len()], legend[..], "the legend of the radar, as its own section draws it");
    // Every context: a blank line, its heading, then its keys.
    for context in contexts() {
        let heading = heading(context);
        let at = texts.iter().position(|t| *t == heading).unwrap_or_else(|| panic!("{heading}"));
        assert_eq!(texts[at - 1], "", "{heading}");
        assert!(texts[at + 1].starts_with("  "), "{heading}: {}", texts[at + 1]);
    }
    assert_eq!(heading("radar y entrada"), "Radar y entrada");
    assert_eq!(heading("ayuda"), "Ayuda");
    // A key and what it does, the explanation from the column of the widest key.
    let quit = texts.iter().find(|t| t.trim_start().starts_with("q ")).unwrap();
    let column = shortcuts::SHORTCUTS.iter().map(|s| s.keys.chars().count()).max().unwrap().min(26);
    assert_eq!(quit.as_str(), format!("  {:<width$}salir", "q", width = column + 2));
}

#[test]
fn a_narrow_window_wraps_an_explanation_under_its_own_column_and_never_draws_past_its_width() {
    for width in [40, 56, 72, 100] {
        let lines = lines(width);
        let legend = legend::lines().len() + 1;
        for line in &lines[legend..] {
            assert!(line.width() <= width, "{width}: {:?}", text(line));
        }
        // Every word of every explanation is drawn, whatever the width.
        let all: String = lines.iter().map(text).collect::<Vec<_>>().join(" ");
        for shortcut in shortcuts::SHORTCUTS {
            assert!(shortcut.about.split_whitespace().all(|word| all.contains(word)), "{width}: {shortcut:?}");
        }
    }
    // The longest explanation takes two lines at 72 cells, the second one starting under the first one's column.
    let lines: Vec<String> = lines(72).iter().map(text).collect();
    let about = "borrar la entrada; vacía, cancelar el turno de AETHER; si no, dos veces para salir";
    let at = lines.iter().position(|l| l.contains("borrar la entrada;")).unwrap();
    let column = lines[at].find("borrar").unwrap();
    assert!(lines[at + 1].starts_with(&" ".repeat(column)) && !lines[at + 1][column..].starts_with(' '), "{:?}", &lines[at..at + 2]);
    assert_eq!(format!("{} {}", lines[at][column..].trim_end(), lines[at + 1].trim()), about);
}

#[test]
fn wrapping_breaks_between_words_and_cuts_only_a_word_wider_than_the_line() {
    assert_eq!(wrap("uno dos tres", 7), ["uno dos", "tres"]);
    assert_eq!(wrap("uno dos tres", 100), ["uno dos tres"]);
    assert_eq!(wrap("abcdefghij", 4), ["abcd", "efgh", "ij"]);
    assert_eq!(wrap("", 10), [""]);
    assert_eq!(wrap("a  b", 10), ["a b"]);
}

#[test]
fn the_window_is_centred_with_a_free_row_above_and_below_and_never_larger_than_the_body() {
    assert_eq!(area(Rect::new(0, 1, 140, 42)), Rect::new(18, 2, 104, 40));
    assert_eq!(area(Rect::new(0, 1, 120, 28)), Rect::new(8, 2, 104, 26));
    // A narrow body: the window is as wide as the body.
    assert_eq!(area(Rect::new(0, 1, 62, 28)), Rect::new(0, 2, 62, 26));
    // A short body (ten rows or fewer): the window takes all of it.
    assert_eq!(area(Rect::new(0, 1, 80, 10)), Rect::new(0, 1, 80, 10));
    assert_eq!(area(Rect::new(0, 1, 20, 4)), Rect::new(0, 1, 20, 4));
    assert_eq!(area(Rect::new(3, 2, 0, 0)), Rect::new(3, 2, 0, 0));
}

#[test]
fn the_bounds_are_what_scrolls_and_one_page_of_the_window_that_is_drawn() {
    let body = Rect::new(0, 0, 120, 28);
    let (max, page) = bounds(body, None);
    let inner = area(body).inner(ratatui::layout::Margin::new(2, 1));
    assert_eq!(page, usize::from(inner.height));
    assert_eq!(max, lines(usize::from(inner.width)).len() - page);
    // The last page: its last line is the last of the table, and the border says there is more above only.
    let buf = drawn(120, 28, max);
    let last = text(lines(usize::from(inner.width)).last().unwrap());
    assert!(row(&buf, 2 + inner.height - 1).contains(last.trim()), "{}", row(&buf, 2 + inner.height - 1));
    // The window takes rows 1 to 26 of the 28: its bottom border is row 26.
    assert!(row(&buf, 26).contains(" ↑ más ") && !row(&buf, 26).contains("↑ ↓ más"), "{}", row(&buf, 26));
    // Scrolled past the end (a larger window a moment ago): it shows the last page anyway.
    assert_eq!(drawn(120, 28, max + 50), buf);
    // The top: more below only, and the heading of the legend first.
    let top = drawn(120, 28, 0);
    assert!(row(&top, 2).contains(LEGEND_HEADING) && row(&top, 26).contains(" ↓ más ") && !row(&top, 26).contains("↑ más") && !row(&top, 26).contains("↑ ↓ más"), "{}", row(&top, 26));
    // Nothing to scroll in a body without rows; nothing panics in a tiny one.
    assert_eq!(bounds(Rect::new(0, 0, 0, 0), None).1, 1);
    for (w, h) in [(0, 0), (1, 1), (3, 3), (5, 2), (20, 4)] {
        drawn(w, h, 3);
    }
}

#[test]
fn the_window_shows_a_document_instead_of_the_help_with_its_title_wrapped_and_scrolled_by_the_same_bounds() {
    let doc = Doc { title: "Handoff · selector (c73095)".into(), text: format!("# AETHER handoff

## objective

{}
fin", "palabra ".repeat(160)) };
    let buf = drawn_doc(60, 16, 0, Some(&doc));
    let all: Vec<String> = (0..buf.area.height).map(|y| row(&buf, y)).collect();
    assert!(all[1].contains("Handoff · selector (c73095)"), "{all:#?}");
    assert!(all.iter().any(|r| r.contains("# AETHER handoff")) && all.iter().any(|r| r.contains("## objective")), "{all:#?}");
    assert!(all.iter().any(|r| r.contains(DOC_HINT)) && !all.iter().any(|r| r.contains(TITLE) && !r.contains("Handoff")), "{all:#?}");
    assert!(!all.iter().any(|r| r.contains(LEGEND_HEADING)), "the help is not drawn under the document: {all:#?}");
    // The long line wraps: nothing is cut, and the bounds count the wrapped rows, so its end is reached by scrolling.
    let (max, _) = bounds(Rect::new(0, 0, 60, 16), Some(&doc));
    assert!(max > 0);
    let end = drawn_doc(60, 16, max, Some(&doc));
    assert!((0..end.area.height).any(|y| row(&end, y).contains("fin")));
    assert!(bounds(Rect::new(0, 0, 60, 16), None).0 != max, "the help keeps its own bounds");
}
