use super::*;

fn tasks(list: &[&str]) -> Vec<String> {
    list.iter().map(|task| (*task).to_owned()).collect()
}

fn text(line: &Line) -> String {
    line.spans.iter().map(|span| span.content.as_ref()).collect()
}

fn drawn(tasks: &[String], queued: usize, frame: Option<usize>, width: usize, height: usize) -> Vec<String> {
    lines(Pending { tasks, queued, frame }, width, height).iter().map(text).collect()
}

/// The span of `line` that holds `needle`.
fn span_of<'a>(line: &'a Line<'static>, needle: &str) -> &'a Span<'static> {
    line.spans.iter().find(|span| span.content.contains(needle)).unwrap_or_else(|| panic!("{needle:?} not in {:?}", text(line)))
}

const FOUR: [&str; 4] = ["Leer el módulo del selector", "Escribir las pruebas", "Actualizar la documentación", "revisa también el modo oscuro"];

#[test]
fn with_room_the_tasks_are_stars_joined_by_a_line_in_the_order_they_will_run() {
    let pending = tasks(&FOUR);
    assert_eq!(drawn(&pending, 1, None, 60, 12), [
        "✦ Pendientes · 4",
        "✦─ Leer el módulo del selector",
        "│",
        "·─ Escribir las pruebas",
        "│",
        "·─ Actualizar la documentación",
        "┊",
        "◌  revisa también el modo oscuro",
    ], "the task in course is the bright star; a queued message is a hollow one reached by a dotted line");
    // Exactly the rows it needs fit; one row less and it folds.
    assert_eq!(drawn(&pending, 1, None, 60, 8).len(), 8);
    assert_eq!(drawn(&pending, 1, None, 60, 7), [
        "✦ Pendientes · 4",
        "✦─ Leer el módulo del selector",
        "├· Escribir las pruebas",
        "├· Actualizar la documentación",
        "╰◌ revisa también el modo oscuro",
    ]);
    // One task alone is its star, with nothing to join it to.
    assert_eq!(drawn(&tasks(&["mergea esto"]), 0, None, 60, 12), ["✦ Pendientes · 1", "✦─ mergea esto"]);
}

#[test]
fn with_little_height_it_folds_into_a_branch_and_counts_what_does_not_fit() {
    let pending = tasks(&["Leer el módulo del selector", "Escribir las pruebas", "Actualizar la documentación", "cuatro", "cinco", "seis"]);
    assert_eq!(drawn(&pending, 0, None, 60, 5), [
        "✦ Pendientes · 6",
        "✦─ Leer el módulo del selector",
        "├· Escribir las pruebas",
        "├· Actualizar la documentación",
        "╰┄ y 3 más",
    ]);
    // The heading and the task in course go last: with two rows the list is its heading and the count of the rest.
    assert_eq!(drawn(&pending, 0, None, 60, 3), ["✦ Pendientes · 6", "✦─ Leer el módulo del selector", "╰┄ y 5 más"]);
    assert_eq!(drawn(&pending, 0, None, 60, 2), ["✦ Pendientes · 6", "╰┄ y 6 más"]);
    assert_eq!(drawn(&pending, 0, None, 60, 1), ["✦ Pendientes · 6"]);
    // Every task shown is counted in the heading and none twice: what is drawn plus what is counted is the whole list.
    for height in 2..=14 {
        let rows = drawn(&pending, 2, None, 60, height);
        assert!(rows.len() <= height, "{height}: {rows:?}");
        let named = pending.iter().filter(|task| rows.iter().any(|row| row.ends_with(task.as_str()))).count();
        let counted = rows.last().and_then(|row| row.strip_prefix("╰┄ y ")).and_then(|rest| rest.strip_suffix(" más")).map_or(0, |n| n.parse::<usize>().unwrap());
        assert_eq!(named + counted, pending.len(), "{height}: {rows:?}");
    }
}

#[test]
fn nothing_is_drawn_without_tasks_or_without_room() {
    assert!(drawn(&[], 0, None, 60, 12).is_empty(), "an empty list draws not even a heading");
    assert!(drawn(&tasks(&FOUR), 1, None, 60, 0).is_empty());
    assert!(drawn(&tasks(&FOUR), 1, None, 0, 12).is_empty());
}

#[test]
fn the_star_of_the_task_in_course_twinkles_while_a_turn_runs_and_is_still_at_rest() {
    let pending = tasks(&FOUR);
    let star = |frame: Option<usize>| drawn(&pending, 1, frame, 60, 12)[1].chars().next().unwrap();
    assert_eq!(star(None), '✦', "at rest nothing moves");
    // One glyph every five frames (half a second), round and round.
    let seen: Vec<char> = (0..25).step_by(5).map(|frame| star(Some(frame))).collect();
    assert_eq!(seen, ['✦', '✧', '⋆', '✧', '✦']);
    assert_eq!(star(Some(4)), star(Some(0)), "the glyph holds for its five frames");
    // That one cell is all a frame changes: every other row, and the rest of its own, are the same.
    let (a, b) = (drawn(&pending, 1, Some(0), 60, 12), drawn(&pending, 1, Some(10), 60, 12));
    assert_eq!(a[0], b[0]);
    assert_eq!(a[2..], b[2..]);
    assert_eq!(a[1].chars().skip(1).collect::<String>(), b[1].chars().skip(1).collect::<String>());
    // The brighter the glyph, the brighter its colour.
    let lit_at = |frame: usize| lines(Pending { tasks: &pending, queued: 1, frame: Some(frame) }, 60, 12)[1].spans[0].clone();
    assert!(lit_at(0).style.fg == Some(theme::LAVENDER) && lit_at(0).style.add_modifier.contains(Modifier::BOLD));
    assert!(lit_at(5).style.fg == Some(theme::LAVENDER) && !lit_at(5).style.add_modifier.contains(Modifier::BOLD));
    assert_eq!(lit_at(10).style.fg, Some(theme::mix(NIGHT, theme::LAVENDER, 0.6)));
}

#[test]
fn a_queued_message_never_twinkles_nothing_is_working_on_it() {
    // Only messages wait: the running turn is not one of them.
    let waiting = tasks(&["mensaje siguiente", "y otro"]);
    for frame in [None, Some(0), Some(5), Some(10)] {
        assert_eq!(drawn(&waiting, 2, frame, 60, 12), ["✦ Pendientes · 2", "◌  mensaje siguiente", "┊", "◌  y otro"], "{frame:?}");
    }
    assert_eq!(drawn(&waiting, 2, Some(10), 60, 3), ["✦ Pendientes · 2", "◌  mensaje siguiente", "╰◌ y otro"]);
}

#[test]
fn no_row_is_wider_than_the_room_and_a_task_is_one_clean_line() {
    let pending = tasks(&["una tarea   con\tespacios\ny saltos de línea, bastante más larga que la columna que tiene", "corta", "otra tarea larga que tampoco cabe en tan poco ancho"]);
    for width in [1, 2, 3, 4, 8, 16, 24, 40] {
        for height in [2, 4, 12] {
            let rows = drawn(&pending, 1, Some(0), width, height);
            assert!(rows.iter().all(|row| row.chars().count() <= width), "{width}x{height}: {rows:?}");
            assert!(rows.iter().all(|row| !row.contains('\n') && !row.contains('\t')), "{width}x{height}: {rows:?}");
        }
    }
    let rows = drawn(&pending, 1, None, 24, 12);
    assert_eq!(rows[1], "✦─ una tarea con espaci…", "whitespace folded, cut with an ellipsis");
    assert_eq!(rows[3], "·─ corta");
}

#[test]
fn the_task_in_course_is_bright_the_rest_are_dim_and_everything_sits_on_the_night() {
    let pending = tasks(&FOUR);
    let rows = lines(Pending { tasks: &pending, queued: 1, frame: None }, 60, 12);
    assert_eq!(span_of(&rows[0], "Pendientes").style.fg, Some(theme::NEUTRAL));
    assert_eq!(span_of(&rows[0], "· 4").style.fg, Some(theme::MUTED));
    assert_eq!(span_of(&rows[1], "Leer el módulo").style.fg, Some(theme::TEXT));
    assert_eq!(span_of(&rows[3], "Escribir las pruebas").style.fg, Some(theme::MUTED));
    assert_eq!(span_of(&rows[7], "revisa también").style.fg, Some(theme::MUTED));
    assert_eq!(span_of(&rows[2], "│").style.fg, Some(theme::FAINT), "the line between the stars is the faintest thing");
    assert_eq!(span_of(&rows[6], "┊").style.fg, Some(theme::FAINT));
    assert_ne!(span_of(&rows[7], "◌").style.fg, span_of(&rows[3], "·").style.fg, "a queued message does not look like a task of the engine");
    assert!(rows.iter().flat_map(|row| &row.spans).all(|span| span.style.bg == Some(NIGHT)), "no cell leaves the sky's ground");
}
