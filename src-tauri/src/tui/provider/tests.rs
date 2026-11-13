use super::*;
use ratatui::backend::TestBackend;
use ratatui::Terminal;

fn labels(p: &Picker) -> Vec<&'static str> {
    p.rows().iter().map(|r| r.label).collect()
}

fn text(p: &Picker, i: usize) -> String {
    p.row_text(i)
}

fn cap(engine: &'static str, supported: bool, ready: Option<bool>, reason: Option<&'static str>) -> EngineCapability {
    EngineCapability { engine, supported, ready, reason }
}

#[test]
fn the_list_and_its_order_come_from_the_assistant_table() {
    let p = Picker::default();
    assert_eq!(labels(&p), ["auto", "claude", "openai", "deepseek", "agy"]);
}

#[test]
fn claude_and_openai_are_unchecked_like_agy_until_a_chat_probes_them() {
    let p = Picker::default();
    for i in [1, 2] {
        assert!(text(&p, i).ends_with("Disponibilidad no comprobada."), "{}", text(&p, i));
        assert!(!text(&p, i).contains("deshabilitado"), "{}", text(&p, i));
    }
}

#[test]
fn deepseek_readiness_is_unchecked_and_never_claims_a_missing_key() {
    let p = Picker::default();
    for i in 0..p.rows().len() {
        assert!(!text(&p, i).contains("Sin clave"), "{}", text(&p, i));
    }
    assert!(text(&p, 3).ends_with("deepseek: Disponibilidad no comprobada."), "{}", text(&p, 3));
    assert!(text(&p, 4).ends_with("agy: Disponibilidad no comprobada."), "{}", text(&p, 4));
}

#[test]
fn engines_the_source_adds_later_get_a_neutral_word() {
    let p = Picker::new(
        &[cap("nuevo", true, None, None), cap("viejo", false, None, None), cap("listo", true, Some(true), None)],
        None,
    );
    assert_eq!(p.rows().iter().map(|r| r.word.as_str()).collect::<Vec<_>>(), ["Disponibilidad no comprobada.", "No disponible", "Disponible"]);
}

#[test]
fn an_unknown_selection_has_no_actual_marker_and_says_so() {
    let p = Picker::default();
    assert_eq!(p.selection(), "Selección actual: no disponible en la terminal");
    assert!((0..5).all(|i| !text(&p, i).contains("(actual)")));
}

#[test]
fn a_known_selection_marks_only_its_row() {
    let p = Picker::new(&capabilities(None), Some("deepseek"));
    let marked: Vec<usize> = (0..5).filter(|&i| text(&p, i).contains("(actual)")).collect();
    assert_eq!(marked, [3]);
}

#[test]
fn the_cursor_moves_and_clamps_at_both_ends() {
    let mut p = Picker::default();
    p.step(Dir::Up);
    assert_eq!(p.cursor, 0);
    for _ in 0..10 {
        p.step(Dir::Down);
    }
    assert_eq!(p.cursor, 4);
    p.step(Dir::Up);
    assert_eq!(p.cursor, 3);
    assert!(text(&p, 3).starts_with("❯ ") && text(&p, 0).starts_with("  "));
}

#[test]
fn choosing_only_shows_the_footer_and_changes_nothing_else() {
    let mut p = Picker::default();
    p.step(Dir::Down);
    let (rows, current, cursor) = (p.rows().to_vec(), p.current.clone(), p.cursor);
    p.choose();
    assert!(p.chose);
    assert_eq!((p.rows().to_vec(), p.current.clone(), p.cursor), (rows, current, cursor));
    p.reset();
    assert_eq!((p.cursor, p.chose), (0, false));
}

/// Draws the modal alone in the body (HUD of 2 rows above, input row below) and returns the screen rows plus the modal area.
fn drawn(w: u16, h: u16, p: &Picker) -> (Vec<String>, Rect, Rect) {
    let body = Rect::new(0, 2, w, h - 3);
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| render(f, body, p)).unwrap();
    let buf = t.backend().buffer();
    let rows = (0..h).map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>()).collect();
    (rows, body, modal_area(body, p))
}

fn assert_only_inside(rows: &[String], area: Rect) {
    for (y, row) in rows.iter().enumerate() {
        for (x, c) in row.chars().enumerate() {
            let (x, y) = (x as u16, y as u16);
            let inside = x >= area.x && x < area.x + area.width && y >= area.y && y < area.y + area.height;
            assert!(inside || c == ' ', "text {c:?} outside the modal at ({x},{y})\n{}", rows.join("\n"));
        }
    }
}

#[test]
fn it_fits_inside_the_body_at_80x24_and_40x12() {
    for (w, h) in [(80, 24), (40, 12), (20, 6)] {
        for chose in [false, true] {
            let mut p = Picker::default();
            if chose {
                p.choose();
            }
            let (rows, body, area) = drawn(w, h, &p);
            assert!(area.x >= body.x && area.y >= body.y && area.right() <= body.right() && area.bottom() <= body.bottom(), "{area:?} in {body:?}");
            assert_only_inside(&rows, area);
        }
    }
}

#[test]
fn at_80x24_every_engine_and_the_selection_copy_are_visible() {
    let (rows, _, _) = drawn(80, 24, &Picker::default());
    let screen = rows.join("\n");
    for label in ["auto", "claude", "openai", "deepseek", "agy"] {
        assert!(screen.contains(label), "{screen}");
    }
    assert!(screen.contains("Selección actual: no disponible en la terminal"), "{screen}");
    assert!(screen.contains("❯ auto"), "{screen}");
}

#[test]
fn at_40x12_the_rows_and_the_whole_selection_copy_are_visible() {
    let (rows, _, area) = drawn(40, 12, &Picker::default());
    let screen = rows.join("\n");
    for label in ["auto", "claude", "openai", "deepseek", "agy"] {
        assert!(screen.contains(label), "{screen}");
    }
    assert!(screen.contains("Selección actual: no disponible en la") && screen.contains("terminal"), "{screen}");
    assert_eq!(area.height, 9, "five rows, two copy lines, two borders");
}

#[test]
fn the_footer_appears_only_after_choosing() {
    let mut p = Picker::default();
    assert!(!drawn(80, 24, &p).0.join("\n").contains(CHOOSE_LATER));
    p.choose();
    assert!(drawn(80, 24, &p).0.join("\n").contains(CHOOSE_LATER));
}

#[test]
fn the_cursor_row_has_no_reversed_block() {
    let p = Picker::default();
    let (_, buf) = drawn_buf(80, 24, &p);
    assert!(buf.content().iter().all(|c| !c.modifier.contains(ratatui::style::Modifier::REVERSED)));
}

fn drawn_buf(w: u16, h: u16, p: &Picker) -> (Rect, ratatui::buffer::Buffer) {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    let body = Rect::new(0, 0, w, h);
    t.draw(|f| render(f, body, p)).unwrap();
    (modal_area(body, p), t.backend().buffer().clone())
}

#[test]
fn each_provider_label_is_drawn_in_its_brand_colour() {
    use ratatui::style::Color;
    let p = Picker::default();
    let (area, buf) = drawn_buf(80, 24, &p);
    let brand = [
        ("auto", theme::NEUTRAL),
        ("claude", Color::Rgb(244, 140, 95)),
        ("openai", Color::Rgb(66, 214, 166)),
        ("deepseek", Color::Rgb(77, 107, 254)),
        ("agy", Color::Rgb(188, 150, 255)),
    ];
    for (i, (label, color)) in brand.into_iter().enumerate() {
        let y = area.y + 1 + i as u16;
        let row: String = (area.x..area.x + area.width).map(|x| buf[(x, y)].symbol()).collect();
        let at = row.find(label).unwrap_or_else(|| panic!("{label} in {row:?}"));
        let x = area.x + row[..at].chars().count() as u16;
        for k in 0..label.chars().count() as u16 {
            assert_eq!(buf[(x + k, y)].fg, color, "{label} cell {k}");
        }
    }
}

// ---------- the floating window (S26) ----------

/// A body full of bright text, as the panels behind the modal are.
fn drawn_over_text(w: u16, h: u16, p: &Picker) -> (Rect, Rect, ratatui::buffer::Buffer) {
    use ratatui::widgets::Paragraph;
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
    let body = Rect::new(0, 1, w, h - 2);
    terminal
        .draw(|f| {
            let filler = vec![Line::styled("x".repeat(usize::from(w)), Style::new().fg(theme::TEXT).bg(theme::CANVAS).add_modifier(Modifier::BOLD)); usize::from(h)];
            f.render_widget(Paragraph::new(filler), f.area());
            render(f, body, p);
        })
        .unwrap();
    (body, modal_area(body, p), terminal.backend().buffer().clone())
}

#[test]
fn the_backdrop_is_dimmed_and_keeps_its_text_and_the_bars_stay_bright() {
    let (body, area, buf) = drawn_over_text(80, 24, &Picker::default());
    for y in 0..24 {
        for x in 0..80 {
            let (cell, at) = (&buf[(x, y)], ratatui::layout::Position::new(x, y));
            if area.contains(at) {
                continue;
            }
            assert_eq!(cell.symbol(), "x", "the backdrop keeps its symbols ({x},{y})");
            if body.contains(at) {
                assert_ne!(cell.fg, theme::TEXT, "({x},{y}) is dimmed");
                assert!(!cell.modifier.contains(Modifier::BOLD), "({x},{y}) lost its weight");
            } else {
                assert_eq!((cell.fg, cell.bg), (theme::TEXT, theme::CANVAS), "the HUD and input rows are untouched ({x},{y})");
            }
        }
    }
}

#[test]
fn the_window_casts_a_shadow_wears_the_lavender_halo_and_sits_on_the_surface() {
    let (_, area, buf) = drawn_over_text(80, 24, &Picker::default());
    // The halo: border and title in the focus colour.
    assert_eq!(buf[(area.x, area.y)].fg, theme::FOCUS);
    assert_eq!(buf[(area.x + 2, area.y)].fg, theme::FOCUS, "the title");
    // The window itself is on the lifted surface, brighter than the dimmed backdrop.
    assert_eq!(buf[(area.x + 1, area.y + 1)].bg, theme::SELECTED_BG, "the cursor row has the active background");
    assert_eq!(buf[(area.x + 1, area.y + 2)].bg, theme::SURFACE);
    // The shadow falls to the right and under the window, shifted from the upper left.
    let (right, under) = (area.x + area.width, area.y + area.height);
    assert_eq!(buf[(right, area.y + 1)].bg, theme::SHADOW);
    assert_eq!(buf[(right + 1, under - 1)].bg, theme::SHADOW);
    assert_eq!(buf[(area.x + 2, under)].bg, theme::SHADOW);
    assert_ne!(buf[(right, area.y)].bg, theme::SHADOW, "no shadow beside the top edge");
    assert_ne!(buf[(area.x, under)].bg, theme::SHADOW, "no shadow under the left corner");
}

#[test]
fn the_cursor_row_is_active_across_the_whole_row_with_a_bright_chevron() {
    let (_, area, buf) = drawn_over_text(80, 24, &Picker::default());
    let y = area.y + 1;
    assert_eq!((buf[(area.x + 1, y)].symbol(), buf[(area.x + 1, y)].fg), ("❯", theme::CYAN));
    assert!(buf[(area.x + 1, y)].modifier.contains(Modifier::BOLD));
    for x in area.x + 1..area.x + area.width - 1 {
        assert_eq!(buf[(x, y)].bg, theme::SELECTED_BG, "column {x} of the cursor row");
        assert_eq!(buf[(x, y + 1)].bg, theme::SURFACE, "column {x} of the next row");
    }
}
