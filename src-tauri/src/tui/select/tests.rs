use super::*;

fn text(line: &Line) -> String {
    line.spans.iter().map(|span| span.content.as_ref()).collect()
}

fn mark(text: &str, ink: Color) -> Ink {
    (text.to_owned(), ink)
}

fn models() -> Vec<Item> {
    let mut opus = Item::new("Claude Opus 5.5").cell("claude-opus-5-5");
    opus.marks = vec![mark("✓ actual", theme::GOLD), mark("★ para interfaz", theme::EMERALD)];
    let mut sonnet = Item::new("Claude Sonnet 5.5").cell("claude-sonnet-5-5");
    sonnet.marks = vec![mark("predeterminado", theme::MUTED)];
    vec![sonnet, opus, Item::new("Claude Haiku 5.5").cell("claude-haiku-5-5")]
}

#[test]
fn every_row_is_as_wide_as_the_list_with_its_columns_aligned_and_its_marks_at_the_right_edge() {
    let items = models();
    let columns = Columns::of(&items).fit(90);
    let rows: Vec<String> = items.iter().enumerate().map(|(i, item)| text(&line(item, &columns, (i == 1).then_some(theme::CYAN), 90))).collect();
    assert!(rows.iter().all(|row| cells(row) == 90), "{rows:#?}");
    assert!(rows[1].starts_with(" ❯ Claude Opus 5.5") && rows[0].starts_with("   Claude Sonnet 5.5"), "{rows:#?}");
    let at = |row: &str, needle: &str| cells(&row[..row.find(needle).unwrap()]);
    assert!(rows.iter().zip(["claude-sonnet-5-5", "claude-opus-5-5", "claude-haiku-5-5"]).all(|(row, id)| at(row, id) == PAD + 17 + GAP), "{rows:#?}");
    assert!(rows[1].ends_with("✓ actual  ★ para interfaz  ") && rows[0].ends_with("predeterminado  "), "{rows:#?}");
}

#[test]
fn the_row_under_the_cursor_is_tinted_whole_and_its_quiet_ink_is_lifted() {
    let items = models();
    let columns = Columns::of(&items).fit(90);
    let ink = |line: &Line, needle: &str| line.spans.iter().find(|span| span.content.contains(needle)).unwrap().style.fg;
    let (on, off) = (line(&items[0], &columns, Some(theme::CYAN), 90), line(&items[0], &columns, None, 90));
    assert_eq!((on.style.bg, off.style.bg), (Some(theme::SELECTED_BG), None));
    assert_eq!((ink(&on, "claude-sonnet"), ink(&off, "claude-sonnet")), (Some(theme::NEUTRAL), Some(theme::MUTED)));
    assert_eq!(ink(&on, "Claude Sonnet"), Some(theme::TEXT));
}

#[test]
fn a_narrow_list_gives_up_what_is_said_then_the_words_of_the_marks_then_the_end_of_the_name() {
    let items = models();
    for width in 1..90 {
        let columns = Columns::of(&items).fit(width);
        for (i, item) in items.iter().enumerate() {
            let row = text(&line(item, &columns, (i == 1).then_some(theme::CYAN), width));
            assert_eq!(cells(&row), width, "{width}: {row:?}");
        }
    }
    let at = |width: usize| text(&line(&items[1], &Columns::of(&items).fit(width), Some(theme::CYAN), width));
    assert!(at(62).contains("claude-op") && at(62).contains("★ para interfaz"), "{}", at(62));
    assert!(at(40).contains("claude-op…") && at(40).contains("✓  ★") && !at(40).contains("para interfaz"), "{}", at(40));
    // A column with no room left says that there was something in it.
    assert!(at(32).contains("Claude Opus 5.5") && at(32).contains('…') && !at(32).contains("claude"), "{}", at(32));
    assert!(at(16).contains("❯ Cl") && at(16).contains('…'), "{}", at(16));
}

#[test]
fn a_long_title_is_cut_before_what_is_said_of_it_is_dropped() {
    let mut long = Item::new("Plan para la memoria semántica y la compactación automática del chat").cell("hace 3 h").cell("12 turnos");
    long.marks = vec![mark("✓ actual", theme::GOLD)];
    let items = [long, Item::new("hola").cell("ayer").cell("1 turno")];
    let columns = Columns::of(&items).fit(74);
    let rows: Vec<String> = items.iter().map(|item| text(&line(item, &columns, None, 74))).collect();
    assert!(rows[0].contains("Plan para la memoria") && rows[0].contains('…') && rows[0].contains("hace 3 h") && rows[0].ends_with("12 turnos   ✓ actual  "), "{rows:#?}");
    let at = |row: &str, needle: &str| cells(&row[..row.find(needle).unwrap()]);
    assert_eq!((at(&rows[0], "hace"), at(&rows[0], "12 turnos")), (at(&rows[1], "ayer"), at(&rows[1], "1 turno")));
}

#[test]
fn a_path_keeps_its_end_and_its_last_folder_stands_out() {
    let item = Item::path("C:/work/voybus-worktrees/busqueda-sin-tildes");
    let row = line(&item, &Columns::of(std::slice::from_ref(&item)).fit(30), None, 30);
    assert!(text(&row).contains("…") && text(&row).contains("busqueda-sin-tildes"), "{:?}", text(&row));
    assert_eq!(row.spans.iter().find(|span| span.content.contains("tildes")).unwrap().style.fg, Some(theme::TEXT));
    assert_eq!(Item::path("sin-carpeta").name, [mark("sin-carpeta", theme::TEXT)]);
    assert_eq!(Item::path("a/b/").name, [mark("a/", theme::MUTED), mark("b/", theme::TEXT)]);
}

#[test]
fn wide_characters_take_the_cells_they_are_drawn_with() {
    let items = [Item::new("日本語の会話").cell("ayer"), Item::new("hola").cell("ahora")];
    let columns = Columns::of(&items).fit(40);
    let rows: Vec<String> = items.iter().map(|item| text(&line(item, &columns, None, 40))).collect();
    assert!(rows.iter().all(|row| cells(row) == 40), "{rows:?}");
    assert_eq!(cells(&rows[0][..rows[0].find("ayer").unwrap()]), cells(&rows[1][..rows[1].find("ahora").unwrap()]));
    assert_eq!((clip("日本語", 4).as_str(), clip("日本語", 6).as_str(), clip("hola", 0).as_str()), ("日…", "日本語", ""));
}

#[test]
fn a_long_name_of_a_popup_is_drawn_whole_and_pushes_only_its_own_row() {
    let items = [Item::new("/key").cell("guarda una clave"), Item::new("/stop-integrator").cell("detiene el integrador")];
    let columns = Columns::of(&items).popup(8).fit(60);
    let rows: Vec<String> = items.iter().map(|item| text(&line(item, &columns, None, 60))).collect();
    assert!(rows[0].starts_with("   /key      guarda") && rows[1].starts_with("   /stop-integrator  detiene el integrador"), "{rows:?}");
}

#[test]
fn a_legend_says_whole_keys_only_and_lights_the_key_over_its_word() {
    let hints = "Enter guarda · Esc vuelve · / busca";
    assert_eq!(text(&legend(hints, 60)), format!(" {hints} "));
    assert_eq!(text(&legend(hints, 30)), " Enter guarda · Esc vuelve ");
    assert_eq!((text(&legend(hints, 6)), text(&legend("", 60))), (String::new(), String::new()));
    let line = legend(hints, 60);
    assert_eq!((line.spans[1].content.as_ref(), line.spans[1].style.fg), ("Enter", Some(theme::NEUTRAL)));
    assert_eq!((line.spans[2].content.as_ref(), line.spans[2].style.fg), (" guarda", Some(theme::MUTED)));
}

#[test]
fn the_thumb_stays_on_the_border_beside_the_rows_and_touches_each_end_with_the_list() {
    let area = Rect::new(2, 1, 20, 8);
    let marked = |top: usize, shown: usize, total: usize| {
        let mut buf = Buffer::empty(Rect::new(0, 0, 30, 12));
        thumb(&mut buf, area, 2, top, shown, total);
        (0..12).filter(|y| buf[(21, *y)].symbol() == "┃").collect::<Vec<u16>>()
    };
    assert_eq!(marked(0, 6, 6), Vec::<u16>::new(), "every row is shown");
    assert_eq!(marked(0, 6, 18), [2, 3]);
    assert_eq!((marked(1, 6, 18), marked(11, 6, 18)), (vec![3, 4], vec![5, 6]), "at an end only when the list is");
    assert_eq!(marked(12, 6, 18), [6, 7]);
    assert_eq!(marked(40, 6, 18), [6, 7], "a stale window never leaves the rows");
    assert_eq!(marked(0, 1, 500).len(), 1);
}

#[test]
fn every_brand_and_every_ink_of_a_list_is_one_the_themes_repaint() {
    for key in ["auto", "", "anthropic-api", "openai-api", "groq", "claude", "openai", "deepseek", "agy", "opencode", "gentle-shell"] {
        let (icon, ink) = brand(key);
        assert_eq!(cells(icon), 1, "{key}");
        assert!(matches!(ink, Color::Rgb(..)), "{key}: {ink:?} is a colour no theme repaints");
    }
    assert_eq!(brand("anthropic-api"), brand("claude"));
    let ink = theme::LAVENDER;
    assert_eq!(meter(2, 3, ink), [mark("━━━━", ink), mark("━━", theme::FAINT)]);
    assert_eq!((meter(0, 2, ink).len(), meter(2, 2, ink).len(), meter(9, 2, ink)), (1, 1, meter(2, 2, ink)));
    // Words are never said in the faint ink, and what is quiet stays readable on the tint of the cursor's row.
    for name in theme::theme_names() {
        for ink in [theme::TEXT, theme::NEUTRAL, theme::GOLD, theme::CYAN, theme::EMERALD] {
            assert!(theme::contrast_under(name, ink, theme::SELECTED_BG) >= 4.5, "{name}: {ink:?}");
        }
        for ink in [theme::TEXT, theme::NEUTRAL, theme::MUTED, theme::AMBER, theme::EMERALD] {
            assert!(theme::contrast_under(name, ink, theme::SURFACE) >= 4.5, "{name}: {ink:?}");
        }
    }
}
