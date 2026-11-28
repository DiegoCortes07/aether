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
fn launch_picker_renders_the_request_without_a_provider_save_action() {
    for (w, h) in [(80, 24), (180, 50)] {
        for (catalog_available, models) in [(false, vec![]), (true, vec![]), (true, vec!["a/first".into(), "b/second".into(), format!("b/{}", "long".repeat(23))])] {
            let empty = models.is_empty();
            let mut p = Picker::for_launch(crate::aether::LaunchSelection {
                id: "fixture".into(), program: "gentle-shell".into(), models,
                preferred: (!empty).then(|| "b/second".into()), catalog_available, ..Default::default()
            });
            let (rows, body, area) = drawn(w, h, &p);
            assert!(area.x >= body.x && area.y >= body.y && area.right() <= body.right() && area.bottom() <= body.bottom());
            assert_only_inside(&rows, area);
            let text = rows.join("\n");
            assert!(text.contains("Modelo de inicio · Gentle Shell") && text.contains("Esc cancela"));
            assert!(!text.contains("Enter guarda"));
            if empty {
                assert!(text.contains(if catalog_available { "No hay modelos disponibles" } else { "Catálogo no disponible" }));
                assert_eq!(p.launch_model(), None);
            } else {
                assert!(text.contains("b/second (solicitado)") && text.contains("Enter elige"));
                assert_eq!(p.launch_model(), Some("b/second"));
                p.step(Dir::Up);
                assert_eq!(p.launch_model(), Some("a/first"));
            }
            assert_eq!(p.cursor_model(), None);
            assert!(!p.back());
        }
    }
}

#[test]
fn direct_api_selector_distinguishes_key_billing_from_cli_sessions() {
    let mut caps = capabilities(None);
    caps.extend([
        cap("anthropic-api", true, Some(false), Some("Configura AETHER_ANTHROPIC_MODEL.")),
        cap("openai-api", true, Some(true), None),
    ]);
    let mut p = Picker::new(&caps, Some("openai-api"));
    p.pick(6);
    for (w, h) in [(80, 24), (139, 40), (180, 50)] {
        let (rows, _, area) = drawn(w, h, &p);
        assert_only_inside(&rows, area);
        let screen = rows.join("\n");
        assert!(screen.contains("claude: sesión CLI") && screen.contains("openai: sesión CLI"), "{screen}");
        assert!(screen.contains("anthropic-api: cobro por clave API") && screen.contains("AETHER_ANTHROPIC_MODEL"), "{screen}");
        assert!(screen.contains("❯ openai-api (actual): cobro por clave API · Disponible"), "{screen}");
    }
    assert!(p.open_models("openai-api", Some("gpt-6.1-sol")), "direct API exposes its verified model catalog");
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

// ---- T9 (S17): the model step of the two-step `/model` picker ---------------------------------------------------------

fn models_step(engine: &'static str, saved: Option<&str>) -> Picker {
    let mut p = Picker::new(&capabilities(None), Some("auto"));
    p.cursor = p.rows().iter().position(|r| r.label == engine).unwrap();
    assert!(p.open_models(engine, saved), "{engine} has models");
    p
}

#[test]
fn the_model_step_lists_every_model_of_the_provider_with_its_name_and_id() {
    for engine in ["deepseek", "agy", "claude", "openai"] {
        let p = models_step(engine, None);
        assert!(p.in_models());
        assert_eq!(p.len(), crate::assistant::models::models_for(engine).len(), "{engine}");
        for (i, m) in crate::assistant::models::models_for(engine).iter().enumerate() {
            let t = text(&p, i);
            assert!(t.contains(m.display) && t.contains(m.name), "{engine}: {t}");
        }
    }
    assert_eq!(models_step("agy", None).len(), 23);
    let neon = models_step("agy", Some("gemini-4-neon-high"));
    assert_eq!(neon.cursor_model(), Some(("agy", "gemini-4-neon-high")));
}

#[test]
fn the_default_is_marked_and_the_saved_model_is_actual_with_the_cursor_on_it() {
    let p = models_step("claude", Some("claude-opus-5-5"));
    assert_eq!(p.cursor_model(), Some(("claude", "claude-opus-5-5")));
    assert!(text(&p, 1).contains("(actual)") && !text(&p, 1).contains("predeterminado"), "{}", text(&p, 1));
    assert!(text(&p, 0).contains("(predeterminado)") && !text(&p, 0).contains("(actual)"), "{}", text(&p, 0));
    let fresh = models_step("claude", None);
    assert_eq!(fresh.cursor_model(), Some(("claude", "claude-sonnet-5-5")), "no saved model: the cursor starts on the default");
    assert!((0..fresh.len()).all(|i| !text(&fresh, i).contains("(actual)")));
    let alias = models_step("claude", Some("opus"));
    assert_eq!(alias.cursor_model(), Some(("claude", "claude-sonnet-5-5")), "a stored alias is not listed: the cursor starts on the default");
}

#[test]
fn auto_has_no_model_step() {
    let mut p = Picker::new(&capabilities(None), None);
    assert!(!p.open_models("auto", None));
    assert!(!p.in_models());
    assert_eq!(p.cursor_label(), Some("auto"));
}

#[test]
fn going_back_returns_to_the_providers_on_the_one_that_was_opened_and_closes_nothing_else() {
    let mut p = models_step("deepseek", None);
    let from = p.cursor;
    p.step(Dir::Down);
    assert_eq!(p.cursor_model(), Some(("deepseek", "deepseek-v4-pro")));
    assert!(p.back());
    assert!(!p.in_models());
    assert_eq!((p.cursor, p.cursor_label()), (from, Some("deepseek")));
    assert_eq!(p.cursor_model(), None);
    assert!(!p.back(), "Esc in the provider step is not a step back: the caller closes the modal");
}

#[test]
fn the_model_cursor_clamps_and_a_click_moves_it_in_range_only() {
    let mut p = models_step("agy", None);
    p.step(Dir::Up);
    assert_eq!(p.cursor_model().unwrap().1, "gemini-3.8-flash-low");
    for _ in 0..40 {
        p.step(Dir::Down);
    }
    assert_eq!(p.cursor_model().unwrap().1, "gpt-oss-120b-medium");
    assert!(p.pick(3) && p.cursor_model().unwrap().1 == "gemini-4-argon-low");
    assert!(!p.pick(3) && !p.pick(23), "same row and past the end change nothing");
    assert_eq!(p.cursor_model().unwrap().1, "gemini-4-argon-low");
}

#[test]
fn the_step_is_titled_with_the_provider_and_the_providers_keep_their_title() {
    let (rows, _, _) = drawn(80, 24, &models_step("claude", None));
    assert!(rows.iter().any(|r| r.contains("╭ claude ") || r.contains("claude ─")), "{}", rows.join("\n"));
    assert!(rows.join("\n").contains("Claude Sonnet 5.5") && rows.join("\n").contains("claude-haiku-5-5"));
    let (rows, _, _) = drawn(80, 24, &Picker::default());
    assert!(rows.join("\n").contains(TITLE));
}

#[test]
fn a_long_list_scrolls_and_the_cursor_row_is_always_drawn() {
    for (w, h) in [(80u16, 12u16), (60, 9), (40, 12)] {
        let mut p = models_step("agy", None);
        for step in 0..23 {
            let (rows, body, area) = drawn(w, h, &p);
            let screen = rows.join("\n");
            assert!(rows.iter().any(|r| r.contains('❯')), "{w}x{h} step {step}: the cursor must be visible\n{screen}");
            assert!(area.bottom() <= body.bottom() && area.right() <= body.right());
            assert_only_inside(&rows, area);
            p.step(Dir::Down);
        }
        let (rows, ..) = drawn(w, h, &p);
        let screen = rows.join("\n");
        assert!(screen.contains("gpt-oss") || screen.contains("GPT-OSS"), "{w}x{h} the last model is reachable\n{screen}");
        assert!(!screen.contains("Gemini 3.8 Flash (Low)"), "{w}x{h} the first one scrolled out\n{screen}");
    }
}

#[test]
fn moving_up_keeps_the_window_still_until_the_cursor_leaves_it() {
    let mut p = models_step("agy", None);
    let (w, h) = (80, 12);
    for _ in 0..22 {
        p.step(Dir::Down);
    }
    drawn(w, h, &p);
    let before = drawn(w, h, &p).0.join("\n");
    p.step(Dir::Up);
    let after = drawn(w, h, &p).0.join("\n");
    assert!(after.contains("Claude Sonnet 5.5 (High)") && before.contains("Claude Sonnet 5.5 (High)"), "one step up keeps the rows in place\n{after}");
}

#[test]
fn a_click_row_maps_through_the_scroll_offset() {
    let mut p = models_step("agy", None);
    for _ in 0..22 {
        p.step(Dir::Down);
    }
    let (_, body, area) = drawn(80, 12, &p);
    let inner = theme::block("Proveedor").inner(area);
    let last_visual = inner.height - 1;
    assert_eq!(row_at(&p, area, ratatui::layout::Position::new(inner.x, inner.y + last_visual)), Some(22), "the bottom row is the last model");
    assert_eq!(row_at(&p, area, ratatui::layout::Position::new(inner.x, inner.y)), Some(23 - usize::from(inner.height)));
    assert_eq!(row_at(&p, area, ratatui::layout::Position::new(area.x, area.y)), None, "the border is not a row");
    let _ = body;
}

#[test]
fn narrow_terminals_cut_rows_with_an_ellipsis_and_never_overflow() {
    for w in [20u16, 30, 44, 60] {
        let p = models_step("agy", Some("gemini-4-hydrogen-xhigh"));
        let (rows, _, area) = drawn(w, 24, &p);
        assert_only_inside(&rows, area);
        let screen = rows.join("\n");
        if w <= 44 {
            assert!(screen.contains('…'), "{w}: cut, not silently dropped\n{screen}");
        }
        assert!(rows.iter().all(|r| r.chars().count() == usize::from(w)));
    }
}

#[test]
fn the_model_step_shows_the_answer_of_a_refused_save_inside_the_modal() {
    let mut p = models_step("deepseek", None);
    p.answered(Some("Falló el guardado."));
    assert!(p.in_models(), "a refused save keeps the step open");
    let (rows, _, area) = drawn(80, 24, &p);
    assert_only_inside(&rows, area);
    assert!(rows.join("\n").contains("Falló el guardado"));
    assert!(p.back());
    assert!(!drawn(80, 24, &p).0.join("\n").contains("no se cambió nada"), "going back clears the answer");
}

// ---- T4 (S1): hidden rows and efforts in the bottom border of step 2 ------------------------------------------------

/// The bottom border of the modal drawn in `rows`.
fn border(rows: &[String], area: Rect) -> String {
    rows[usize::from(area.bottom()) - 1].clone()
}

/// The indices of the `engine` models whose id is on screen inside the modal, which are contiguous.
fn shown(rows: &[String], area: Rect, engine: &str) -> Vec<usize> {
    let inside = rows[usize::from(area.y) + 1..usize::from(area.bottom()) - 1].join("\n");
    (0..models::models_for(engine).len()).filter(|i| inside.contains(models::models_for(engine)[*i].name)).collect()
}

#[test]
fn a_list_longer_than_the_window_counts_the_hidden_rows_above_and_below_while_scrolling() {
    let mut p = models_step("agy", None);
    for step in 0..23 {
        let (rows, _, area) = drawn(100, 12, &p);
        let on = shown(&rows, area, "agy");
        let (first, last) = (on[0], *on.last().unwrap());
        assert!(on.len() < 23 && on.len() == last - first + 1, "step {step}: only some rows fit\n{}", rows.join("\n"));
        let bottom = border(&rows, area);
        assert_eq!(bottom.contains('▲'), first > 0, "step {step}: {bottom}");
        assert_eq!(bottom.contains('▼'), last < 22, "step {step}: {bottom}");
        if first > 0 {
            assert!(bottom.contains(&format!("▲ {first} más")), "step {step}: {bottom}");
        }
        if last < 22 {
            assert!(bottom.contains(&format!("▼ {} más", 22 - last)), "step {step}: {bottom}");
        }
        assert!(bottom.contains("Enter guarda · Esc vuelve"), "the hint stays: {bottom}");
        p.step(Dir::Down);
    }
}

#[test]
fn the_indicator_shows_the_first_window_and_the_last_one_exactly() {
    let p = models_step("agy", None);
    let (rows, _, area) = drawn(100, 12, &p);
    let fit = shown(&rows, area, "agy").len();
    let bottom = border(&rows, area);
    assert!(bottom.contains(&format!("▼ {} más · Enter guarda · Esc vuelve", 23 - fit)) && !bottom.contains('▲'), "{bottom}");
    let p = models_step("agy", Some("gpt-oss-120b-medium"));
    let (rows, _, area) = drawn(100, 12, &p);
    let bottom = border(&rows, area);
    assert!(bottom.contains(&format!("▲ {} más · Enter guarda · Esc vuelve", 23 - fit)) && !bottom.contains('▼'), "{bottom}");
}

#[test]
fn nothing_is_counted_when_every_row_fits() {
    let mut p = models_step("agy", None);
    for _ in 0..23 {
        let (rows, _, area) = drawn(100, 40, &p);
        assert_eq!(shown(&rows, area, "agy").len(), 23);
        let bottom = border(&rows, area);
        assert!(!bottom.contains('▲') && !bottom.contains('▼') && !bottom.contains("más"), "{bottom}");
        assert!(bottom.contains("Enter guarda · Esc vuelve"), "{bottom}");
        p.step(Dir::Down);
    }
}

#[test]
fn the_border_lists_the_efforts_of_the_model_under_the_cursor_and_agy_adds_nothing() {
    let mut p = models_step("claude", None);
    let (rows, _, area) = drawn(100, 30, &p);
    assert!(border(&rows, area).contains("Enter guarda · Esc vuelve · esfuerzos low · medium · high · xhigh · max · / busca"), "{}", border(&rows, area));
    for _ in 0..10 {
        p.step(Dir::Down);
    }
    assert_eq!(p.cursor_model(), Some(("claude", "claude-opus-4-6")));
    let (rows, _, area) = drawn(100, 30, &p);
    let bottom = border(&rows, area);
    assert!(bottom.contains("esfuerzos low · medium · high · max") && !bottom.contains("xhigh"), "{bottom}");
    let (rows, _, area) = drawn(100, 30, &models_step("deepseek", None));
    assert!(border(&rows, area).contains("esfuerzos none · low · high · max"), "{}", border(&rows, area));
    let (rows, _, area) = drawn(100, 30, &models_step("agy", None));
    assert!(!border(&rows, area).contains("esfuerzos"), "each AGY id already carries its level: {}", border(&rows, area));
}

#[test]
fn a_narrow_modal_clips_the_border_and_keeps_the_geometry_of_the_rows() {
    for (w, h) in [(40u16, 12u16), (60, 9)] {
        let mut p = models_step("agy", None);
        for _ in 0..18 {
            let (rows, body, area) = drawn(w, h, &p);
            assert!(area.right() <= body.right() && area.bottom() <= body.bottom());
            assert_only_inside(&rows, area);
            p.step(Dir::Down);
        }
    }
    let (rows, body, area) = drawn(44, 30, &models_step("claude", None));
    assert!(area.right() <= body.right());
    assert_only_inside(&rows, area);
    assert!(border(&rows, area).contains('…') || border(&rows, area).contains("esfuerzos"), "{}", border(&rows, area));
}

// ---- T6 (S6): the effort modal, a third mode of the picker ------------------------------------------------------------

fn efforts_picker(engine: &'static str, levels: &[&'static str], default: Option<&str>, current: Option<&str>) -> Picker {
    Picker::for_efforts(engine, "Esfuerzo · claude · Claude Sonnet 5.5".to_owned(), levels, default, current).expect("levels")
}

const CLAUDE: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

#[test]
fn the_effort_rows_are_the_levels_then_default_with_the_marks_and_the_cursor_on_the_current_one() {
    let p = efforts_picker("claude", &CLAUDE, Some("high"), Some("xhigh"));
    let rows: Vec<String> = (0..p.len()).map(|i| text(&p, i)).collect();
    assert_eq!(
        rows,
        ["  low", "  medium", "  high (predeterminado)", "❯ xhigh (actual)", "  max", "  default (vuelve al predeterminado del modelo)"]
    );
    assert_eq!(p.cursor_effort(), Some("xhigh"));
    assert_eq!(efforts_picker("claude", &CLAUDE, Some("high"), None).cursor_effort(), Some("high"), "no current: the default");
    assert_eq!(efforts_picker("claude", &CLAUDE, None, None).cursor_effort(), Some("low"), "neither: the first row");
    assert_eq!(efforts_picker("claude", &CLAUDE, Some("high"), Some("bogus")).cursor_effort(), Some("high"), "an unknown current is ignored");
}

#[test]
fn agy_rows_are_only_the_levels_and_the_default_mark_is_not_drawn() {
    let p = efforts_picker("agy", &["low", "medium", "high", "xhigh"], None, Some("medium"));
    let rows: Vec<String> = (0..p.len()).map(|i| text(&p, i)).collect();
    assert_eq!(rows, ["  low", "❯ medium (actual)", "  high", "  xhigh"]);
}

#[test]
fn no_levels_no_picker() {
    assert!(Picker::for_efforts("agy", "Esfuerzo".to_owned(), &[], None, None).is_none());
}

#[test]
fn the_effort_mode_is_not_the_model_step_enter_chooses_a_level_and_esc_has_no_step_back() {
    let mut p = efforts_picker("claude", &CLAUDE, Some("high"), None);
    assert!(!p.in_models(), "the legend says «cerrar», not «volver»");
    assert_eq!(p.cursor_model(), None, "a level is never a model to save");
    assert_eq!(p.cursor_label(), None);
    assert!(!p.back(), "the caller closes");
    p.step(Dir::Down);
    assert_eq!(p.cursor_effort(), Some("xhigh"));
    assert!(p.pick(5) && p.cursor_effort() == Some("default"));
    assert!(!p.pick(6) && !p.pick(5), "past the end or on the cursor changes nothing");
    p.step(Dir::Down);
    assert_eq!(p.cursor_effort(), Some("default"), "clamps at the last row");
    for _ in 0..9 {
        p.step(Dir::Up);
    }
    assert_eq!(p.cursor_effort(), Some("low"), "clamps at the first row");
    assert_eq!(models_step("claude", None).cursor_effort(), None, "the model step has no effort row");
}

#[test]
fn the_effort_modal_has_its_own_title_and_keys_and_counts_the_hidden_rows() {
    let mut p = efforts_picker("claude", &CLAUDE, Some("high"), Some("low"));
    let (rows, _, area) = drawn(80, 40, &p);
    assert!(rows[usize::from(area.y)].contains("Esfuerzo · claude · Claude Sonnet 5.5"), "{}", rows.join("\n"));
    let bottom = border(&rows, area);
    assert!(bottom.contains("Enter guarda · Esc cierra") && !bottom.contains("vuelve") && !bottom.contains("esfuerzos") && !bottom.contains("más"), "{bottom}");
    let (rows, _, area) = drawn(80, 7, &p);
    assert!(border(&rows, area).contains("▼ ") && !border(&rows, area).contains('▲'), "{}", rows.join("\n"));
    for _ in 0..5 {
        p.step(Dir::Down);
    }
    let (rows, _, area) = drawn(80, 7, &p);
    let inside = rows[usize::from(area.y) + 1..usize::from(area.bottom()) - 1].join("\n");
    assert!(inside.contains("❯ default") && border(&rows, area).contains('▲') && !border(&rows, area).contains('▼'), "{}", rows.join("\n"));
}

// ---------- the launch choice of Gentle Shell: profile, model and effort ----------

fn asked(model: Option<&str>, effort: Option<&str>, profile: Option<&str>) -> crate::terminal::protocol::LaunchOptions {
    crate::terminal::protocol::LaunchOptions { model: model.map(str::to_owned), effort: effort.map(str::to_owned), profile: profile.map(str::to_owned) }
}

/// A Gentle Shell request with two saved profiles and three models, `opus-sonnet-deepseek` being what is recommended.
fn gentle_view(asked: crate::terminal::protocol::LaunchOptions, note: Option<&str>) -> crate::aether::LaunchSelection {
    use crate::terminal::gentle_profiles::ProfileInfo;
    let profile = |name: &str, model: &str, thinking: &str| ProfileInfo { name: name.into(), orchestrator_model: Some(model.into()), orchestrator_thinking: Some(thinking.into()), worker_model: None, active: false };
    let levels = |list: &[&str]| list.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>();
    crate::aether::LaunchSelection {
        id: "fixture".into(), program: "gentle-shell".into(),
        models: vec!["antigravity/gemini-4-neon".into(), "claude-bridge/claude-opus-5-5".into(), "deepseek/deepseek-v4-pro".into()],
        preferred: asked.model.clone(), catalog_available: true, note: note.map(str::to_owned),
        gentle: Some(crate::aether::GentleLaunchChoice {
            profiles: vec![profile("deepseek-only", "deepseek/deepseek-v4-pro", "high"), profile("opus-sonnet-deepseek", "claude-bridge/claude-opus-5-5", "medium")],
            providers: vec![levels(&["deepseek"]), levels(&["claude", "deepseek"])],
            efforts: vec![levels(&["low", "medium", "high"]), levels(&["low", "medium", "high"]), levels(&["high", "max"])],
            asked,
            recommended: crate::assistant::actions::launch::Recommended {
                model: Some("claude-bridge/claude-opus-5-5".into()), effort: Some("medium".into()), profile: Some("opus-sonnet-deepseek".into()),
                reason: "perfil opus-sonnet-deepseek: trabajo normal: Opus diseña, Sonnet, Terra o DeepSeek programan".into(),
            },
        }),
        ..Default::default()
    }
}

fn launch_rows(p: &Picker) -> Vec<String> {
    (0..p.len()).map(|i| p.row_text(i)).collect()
}

/// The screen row where `needle` is drawn.
fn row_of(rows: &[String], needle: &str) -> usize {
    rows.iter().position(|r| r.contains(needle)).unwrap_or_else(|| panic!("{needle:?} not drawn:\n{}", rows.join("\n")))
}

fn chosen(model: &str, effort: &str, profile: &str) -> Option<Launch> {
    Some(Launch { model: model.into(), rest: Some((effort.into(), profile.into())), program: None })
}

#[test]
fn a_gentle_shell_launch_choice_walks_profile_model_and_effort_marking_the_recommended_and_the_requested() {
    // The report of 2026-11-23: the request named a model and nothing else.
    for (w, h) in [(80, 24), (180, 50)] {
        let mut p = Picker::for_launch(gentle_view(asked(Some("antigravity/gemini-4-neon"), None, None), None));
        assert_eq!(p.launch_id(), Some("fixture"));
        // Step 1, the profile: every saved one and «sin perfil»; the request asked for none, so the recommended one is preselected.
        assert_eq!(launch_rows(&p), [
            "  deepseek-only · deepseek/deepseek-v4-pro · high".to_owned(),
            format!("{CURSOR}opus-sonnet-deepseek · claude-bridge/claude-opus-5-5 · medium (recomendado)"),
            "  sin perfil".to_owned(),
        ]);
        let (rows, body, area) = drawn(w, h, &p);
        assert!(area.x >= body.x && area.y >= body.y && area.right() <= body.right() && area.bottom() <= body.bottom());
        assert_only_inside(&rows, area);
        let text = rows.join("\n");
        assert!(text.contains("Perfil de inicio · Gentle Shell (1/3)") && text.contains("Enter sigue · Esc cancela") && !text.contains("Enter elige"), "{text}");
        assert!(row_of(&rows, "Recomendación: perfil opus-sonnet-deepseek") < row_of(&rows, "deepseek-only · "), "the reason is above the rows\n{text}");
        assert_eq!(p.launch_model(), None);
        assert_eq!(p.launch_enter(), None, "Enter on the profile opens the model step: nothing is chosen yet");
        // Step 2, the model: what the request asked for is preselected and marked; the recommended one is marked too.
        assert_eq!(launch_rows(&p), [
            format!("{CURSOR}antigravity/gemini-4-neon (solicitado)"),
            "  claude-bridge/claude-opus-5-5 (recomendado)".to_owned(),
            "  deepseek/deepseek-v4-pro".to_owned(),
        ]);
        let (rows, _, area) = drawn(w, h, &p);
        assert_only_inside(&rows, area);
        let text = rows.join("\n");
        assert!(text.contains("Modelo de inicio · Gentle Shell (2/3)") && text.contains("Enter sigue · Esc cancela"), "{text}");
        assert!(row_of(&rows, "Perfil: opus-sonnet-deepseek") < row_of(&rows, "antigravity/gemini-4-neon (solicitado)"), "{text}");
        assert_eq!(p.launch_model(), Some("antigravity/gemini-4-neon"));
        assert_eq!(p.launch_enter(), None);
        // Step 3, the effort: the levels of that model and «por defecto»; the recommended one is preselected.
        assert_eq!(launch_rows(&p), ["  low".to_owned(), format!("{CURSOR}medium (recomendado)"), "  high".to_owned(), "  por defecto (el del perfil: medium)".to_owned()]);
        let (rows, _, area) = drawn(w, h, &p);
        assert_only_inside(&rows, area);
        let text = rows.join("\n");
        assert!(text.contains("Esfuerzo de inicio · Gentle Shell (3/3)") && text.contains("Enter elige · Esc cancela") && !text.contains("Enter sigue"), "{text}");
        assert!(text.contains("Perfil: opus-sonnet-deepseek") && text.contains("Modelo: antigravity/gemini-4-neon"), "{text}");
        // Enter through the three launches the preselection; asking again (a refused choice) gives the same.
        assert_eq!(p.launch_enter(), chosen("antigravity/gemini-4-neon", "medium", "opus-sonnet-deepseek"));
        assert_eq!(p.launch_enter(), chosen("antigravity/gemini-4-neon", "medium", "opus-sonnet-deepseek"));
        // It is a launch choice in every step: Esc cancels it (no step to go back to) and it never saves a provider.
        assert!(!p.back() && p.cursor_model().is_none() && p.cursor_effort().is_none() && !p.in_models());
    }
}

#[test]
fn another_profile_brings_its_orchestrator_and_thinking_and_no_profile_or_the_default_effort_are_choices_too() {
    // Nothing asked: the recommended profile is preselected; the user takes the other one.
    let mut p = Picker::for_launch(gentle_view(asked(None, None, None), None));
    p.step(Dir::Up);
    assert_eq!(p.launch_enter(), None);
    assert_eq!(launch_rows(&p), [
        "  antigravity/gemini-4-neon".to_owned(),
        "  claude-bridge/claude-opus-5-5 (recomendado)".to_owned(),
        format!("{CURSOR}deepseek/deepseek-v4-pro"),
    ], "the orchestrator of the profile just chosen is preselected");
    assert_eq!(p.launch_enter(), None);
    assert_eq!(launch_rows(&p), [format!("{CURSOR}high"), "  max".to_owned(), "  por defecto (el del perfil: high)".to_owned()], "its thinking too; the recommended level is not one of this model's");
    assert_eq!(p.launch_enter(), chosen("deepseek/deepseek-v4-pro", "high", "deepseek-only"));

    // «sin perfil»: the recommended model and effort are preselected; «por defecto» leaves the effort to the model.
    let mut p = Picker::for_launch(gentle_view(asked(None, None, None), None));
    p.step(Dir::Down);
    assert_eq!(launch_rows(&p)[2], format!("{CURSOR}sin perfil"));
    assert_eq!(p.launch_enter(), None);
    assert_eq!(launch_rows(&p)[1], format!("{CURSOR}claude-bridge/claude-opus-5-5 (recomendado)"));
    assert!(drawn(120, 30, &p).0.join("\n").contains("Perfil: sin perfil"));
    assert_eq!(p.launch_enter(), None);
    assert_eq!(launch_rows(&p)[1], format!("{CURSOR}medium (recomendado)"));
    p.pick(3);
    assert_eq!(launch_rows(&p)[3], format!("{CURSOR}por defecto"));
    assert_eq!(p.launch_enter(), chosen("claude-bridge/claude-opus-5-5", "", ""));

    // Everything asked: each step starts on what the request asked for, marked as such, whatever is recommended.
    let mut p = Picker::for_launch(gentle_view(asked(Some("deepseek/deepseek-v4-pro"), Some("max"), Some("deepseek-only")), None));
    assert_eq!(launch_rows(&p)[0], format!("{CURSOR}deepseek-only · deepseek/deepseek-v4-pro · high (solicitado)"));
    assert_eq!(launch_rows(&p)[1], "  opus-sonnet-deepseek · claude-bridge/claude-opus-5-5 · medium (recomendado)");
    assert_eq!(p.launch_enter(), None);
    assert_eq!(launch_rows(&p)[2], format!("{CURSOR}deepseek/deepseek-v4-pro (solicitado)"));
    assert_eq!(p.launch_enter(), None);
    assert_eq!(launch_rows(&p), ["  high".to_owned(), format!("{CURSOR}max (solicitado)"), "  por defecto (el del perfil: high)".to_owned()]);
    assert_eq!(p.launch_enter(), chosen("deepseek/deepseek-v4-pro", "max", "deepseek-only"));

    // The recommended value that is also the one asked for carries both marks.
    let p = Picker::for_launch(gentle_view(asked(None, None, Some("opus-sonnet-deepseek")), None));
    assert_eq!(launch_rows(&p)[1], format!("{CURSOR}opus-sonnet-deepseek · claude-bridge/claude-opus-5-5 · medium (recomendado) (solicitado)"));
}

#[test]
fn why_the_request_s_choice_was_dropped_is_drawn_above_the_rows_of_a_launch_choice() {
    const NOTE: &str = "El modelo «nope» no existe para Claude Code.";
    // One step (Claude Code): the rows, the mark and what Enter chooses are what they were; the note is new, above them.
    let mut p = Picker::for_launch(crate::aether::LaunchSelection {
        id: "fixture".into(), program: "claude".into(), models: vec!["claude-sonnet-5-5".into(), "claude-opus-5-5".into()],
        preferred: Some("claude-opus-5-5".into()), catalog_available: true, note: Some(NOTE.into()), ..Default::default()
    });
    assert_eq!(launch_rows(&p), ["  claude-sonnet-5-5".to_owned(), format!("{CURSOR}claude-opus-5-5 (solicitado)")]);
    let (rows, _, area) = drawn(100, 30, &p);
    assert_only_inside(&rows, area);
    assert!(rows.join("\n").contains("Modelo de inicio · Claude Code") && rows.join("\n").contains("Enter elige · Esc cancela"), "{}", rows.join("\n"));
    assert!(row_of(&rows, "El modelo «nope» no existe") < row_of(&rows, "claude-sonnet-5-5"), "{}", rows.join("\n"));
    assert_eq!(p.launch_model(), Some("claude-opus-5-5"));
    assert_eq!(p.launch_enter(), Some(Launch { model: "claude-opus-5-5".into(), rest: None, program: None }), "one step: the model alone is chosen");
    // Without a note nothing is drawn above the first row.
    let plain = Picker::for_launch(crate::aether::LaunchSelection {
        id: "fixture".into(), program: "claude".into(), models: vec!["claude-sonnet-5-5".into()], catalog_available: true, ..Default::default()
    });
    let (rows, _, area) = drawn(100, 30, &plain);
    assert_eq!(row_of(&rows, "claude-sonnet-5-5"), usize::from(area.y) + 1, "{}", rows.join("\n"));
    // Gentle Shell: the note stays above every step.
    let mut p = Picker::for_launch(gentle_view(asked(None, None, None), Some("el perfil «nope» no existe en Gentle Shell")));
    for first in ["deepseek-only · ", "antigravity/gemini-4-neon", "low"] {
        let (rows, _, area) = drawn(100, 30, &p);
        assert_only_inside(&rows, area);
        assert!(row_of(&rows, "el perfil «nope» no existe en Gentle Shell") < row_of(&rows, first), "{}", rows.join("\n"));
        p.launch_enter();
    }
}

#[test]
fn a_one_step_launch_choice_explains_and_marks_the_recommended_model() {
    let view = |preferred: Option<&str>| crate::aether::LaunchSelection {
        id: "fixture".into(), program: "claude".into(), models: vec!["claude-sonnet-5-5".into(), "claude-opus-5-5".into()],
        preferred: preferred.map(str::to_owned), catalog_available: true,
        about: vec!["Agente: Claude Code: el encargo es de interfaz".into(), "Recomendación: modelo Claude Opus 5.5 (claude-opus-5-5): diseño".into()],
        recommended: Some("claude-opus-5-5".into()), ..Default::default()
    };
    // Nothing asked: the cursor starts on the recommended model, which is marked, and the reasons are drawn above the rows.
    let p = Picker::for_launch(view(None));
    assert_eq!(launch_rows(&p), ["  claude-sonnet-5-5".to_owned(), format!("{CURSOR}claude-opus-5-5 (recomendado)")]);
    let (rows, _, area) = drawn(100, 30, &p);
    assert_only_inside(&rows, area);
    assert!(row_of(&rows, "Agente: Claude Code") < row_of(&rows, "claude-sonnet-5-5"), "{}", rows.join("\n"));
    assert!(row_of(&rows, "Recomendación: modelo Claude Opus 5.5") < row_of(&rows, "claude-sonnet-5-5"), "{}", rows.join("\n"));
    // What the request asked for still wins the cursor; the recommendation stays marked.
    let p = Picker::for_launch(view(Some("claude-sonnet-5-5")));
    assert_eq!(launch_rows(&p), [format!("{CURSOR}claude-sonnet-5-5 (solicitado)"), "  claude-opus-5-5 (recomendado)".to_owned()]);
}

/// A request for Claude Code whose choice offers three agents, Claude Code first (★), then Gentle Shell and Codex.
fn tabbed_view() -> crate::aether::LaunchSelection {
    let tab = |program: &str, models: &[&str], about: &[&str], star: bool| crate::aether::LaunchSelection {
        id: "fixture".into(), program: program.into(), models: models.iter().map(|m| (*m).to_owned()).collect(), catalog_available: true,
        about: about.iter().map(|a| (*a).to_owned()).collect(), star, ..Default::default()
    };
    let claude = tab("claude", &["claude-sonnet-5-5", "claude-opus-5-5"],
        &["Claude Code: agente de terminal de Anthropic", "Por qué: el encargo es de interfaz (UI, TUI o frontend)"], true);
    let gentle = crate::aether::LaunchSelection {
        gentle: gentle_view(asked(None, None, None), None).gentle,
        ..tab("gentle-shell", &["antigravity/gemini-4-neon", "claude-bridge/claude-opus-5-5", "deepseek/deepseek-v4-pro"],
            &["Gentle Shell: arnés con subagentes por perfil y TDD", "Por qué: opción 2 para este encargo"], false)
    };
    let codex = tab("codex", &["gpt-6.2-astra"], &["Codex: agente de OpenAI (GPT-6)", "Por qué: opción 3 para este encargo"], false);
    crate::aether::LaunchSelection { tabs: vec![claude.clone(), gentle, codex], ..claude }
}

#[test]
fn a_launch_choice_shows_a_tab_per_recommended_agent_with_its_description_inside_the_popup() {
    let p = Picker::for_launch(tabbed_view());
    for (w, h) in [(80, 24), (180, 50)] {
        let (rows, _, area) = drawn(w, h, &p);
        assert_only_inside(&rows, area);
        let text = rows.join("\n");
        assert!(text.contains("[★ Claude Code]   Gentle Shell    Codex "), "every agent, the open one bracketed, ★ on the first\n{text}");
        assert!(row_of(&rows, "[★ Claude Code]") < row_of(&rows, "Claude Code: agente de terminal de Anthropic"), "{text}");
        assert!(row_of(&rows, "Claude Code: agente de terminal") < row_of(&rows, "Por qué: el encargo es de interfaz"), "{text}");
        assert!(row_of(&rows, "Por qué: el encargo es de interfaz") < row_of(&rows, "claude-sonnet-5-5"), "the explanation is above the rows\n{text}");
        assert!(text.contains("←/→ agente · Enter elige · Esc cancela"), "{text}");
    }
    assert_eq!(launch_rows(&p), [format!("{CURSOR}claude-sonnet-5-5"), "  claude-opus-5-5".to_owned()]);
}

#[test]
fn left_and_right_switch_the_agent_that_launches_and_each_tab_shows_its_own_description() {
    let mut p = Picker::for_launch(tabbed_view());
    assert_eq!(p.launch_program(), Some("claude"));
    // → Gentle Shell: its own three steps, from the profile, with its description above them.
    assert!(p.switch_tab(true));
    assert_eq!(p.launch_program(), Some("gentle-shell"));
    let (rows, _, area) = drawn(100, 30, &p);
    assert_only_inside(&rows, area);
    let text = rows.join("\n");
    assert!(text.contains(" ★ Claude Code   [Gentle Shell]   Codex ") && text.contains("Perfil de inicio · Gentle Shell (1/3)"), "{text}");
    assert!(row_of(&rows, "Gentle Shell: arnés con subagentes") < row_of(&rows, "Recomendación: perfil opus-sonnet-deepseek"), "{text}");
    assert!(row_of(&rows, "Por qué: opción 2 para este encargo") < row_of(&rows, "deepseek-only · "), "{text}");
    assert!(text.contains("←/→ agente · Enter sigue · Esc cancela"), "{text}");
    // Its steps keep the description, and Enter on the last one launches Gentle Shell.
    assert_eq!(p.launch_enter(), None);
    let (rows, _, _) = drawn(100, 30, &p);
    assert!(rows.join("\n").contains("Gentle Shell: arnés con subagentes") && rows.join("\n").contains("Perfil: opus-sonnet-deepseek"), "{}", rows.join("\n"));
    assert_eq!(p.launch_enter(), None);
    let chosen = p.launch_enter().expect("the effort step chooses");
    assert_eq!(chosen.program.as_deref(), Some("gentle-shell"));
    assert_eq!(chosen.model, "claude-bridge/claude-opus-5-5");
    // ← twice from Gentle Shell wraps to Codex; what was picked on a tab left is not kept.
    let mut p = Picker::for_launch(tabbed_view());
    p.switch_tab(true);
    p.launch_enter();
    assert!(p.switch_tab(false) && p.switch_tab(false));
    assert_eq!(p.launch_program(), Some("codex"));
    assert_eq!(launch_rows(&p), [format!("{CURSOR}gpt-6.2-astra")]);
    let (rows, _, _) = drawn(100, 30, &p);
    assert!(rows.join("\n").contains("Codex: agente de OpenAI (GPT-6)"), "{}", rows.join("\n"));
    assert_eq!(p.launch_enter(), Some(Launch { model: "gpt-6.2-astra".into(), rest: None, program: Some("codex".into()) }));
    assert!(p.switch_tab(true));
    assert_eq!(p.launch_program(), Some("claude"), "→ from the last tab wraps to the first");
}

#[test]
fn a_choice_without_tabs_and_every_other_picker_ignore_left_and_right() {
    let mut plain = Picker::for_launch(crate::aether::LaunchSelection { tabs: Vec::new(), ..tabbed_view() });
    let before = plain.clone();
    assert!(!plain.switch_tab(true) && !plain.switch_tab(false));
    assert_eq!(plain, before);
    assert_eq!(plain.launch_program(), None);
    let (rows, _, _) = drawn(100, 30, &plain);
    assert!(!rows.join("\n").contains("←/→ agente") && !rows.join("\n").contains("[★"), "{}", rows.join("\n"));
    let mut models = Picker::default();
    assert!(!models.switch_tab(true));
    assert_eq!(models, Picker::default());
}

/// A one-step launch choice of Claude Code with three models and a reason long enough to wrap.
fn searchable_view() -> crate::aether::LaunchSelection {
    crate::aether::LaunchSelection {
        id: "fixture".into(), program: "claude".into(),
        models: vec!["claude-sonnet-5-5".into(), "claude-opus-5-5".into(), "claude-haiku-5-5".into()],
        catalog_available: true,
        about: vec![
            "Claude Code: agente de terminal de Anthropic".into(),
            "Por qué: el encargo es de interfaz (UI, TUI o frontend) y pide revisar varias pantallas con cuidado y criterio visual".into(),
            "Recomendación: modelo Claude Opus 5.5 (claude-opus-5-5): diseño".into(),
        ],
        recommended: Some("claude-opus-5-5".into()), ..Default::default()
    }
}

/// The screen rows a modal draws its model rows on (the cursor row or the two-space gutter), as text.
fn model_rows(rows: &[String], area: Rect) -> Vec<String> {
    rows[usize::from(area.y) + 1..usize::from(area.bottom()) - 1].iter()
        .map(|r| r.chars().skip(usize::from(area.x) + 1).take(usize::from(area.width) - 2).collect::<String>())
        .filter(|r| r.starts_with(CURSOR) || r.starts_with("  claude"))
        .map(|r| r.trim_end().to_owned())
        .collect()
}

#[test]
fn a_search_narrows_the_rows_without_minding_case_or_accents_and_enter_chooses_what_is_left() {
    let mut p = Picker::for_launch(searchable_view());
    assert!(p.set_filter(Some("")), "a model list can be searched");
    let (rows, _, area) = drawn(100, 30, &p);
    assert!(rows.join("\n").contains("Buscar: ▏"), "the search line shows while it is typed\n{}", rows.join("\n"));
    assert_eq!(model_rows(&rows, area).len(), 3, "an empty search hides nothing");
    // Upper case still matches, and the cursor jumps to the first row left when its own is hidden.
    assert!(p.set_filter(Some("SONNET")));
    let (rows, _, area) = drawn(100, 30, &p);
    assert_only_inside(&rows, area);
    assert_eq!(model_rows(&rows, area), [format!("{CURSOR}claude-sonnet-5-5")]);
    assert!(rows.join("\n").contains("Buscar: SONNET▏") && rows.join("\n").contains("1 de 3"), "{}", rows.join("\n"));
    assert_eq!(p.launch_enter(), Some(Launch { model: "claude-sonnet-5-5".into(), rest: None, program: None }));
    // Nothing left: the rows say so and Enter chooses nothing.
    assert!(p.set_filter(Some("gpt")));
    assert!(p.no_match());
    let (rows, _, area) = drawn(100, 30, &p);
    assert_only_inside(&rows, area);
    assert!(model_rows(&rows, area).is_empty() && rows.join("\n").contains("Sin coincidencias"), "{}", rows.join("\n"));
    assert_eq!(p.launch_enter(), None);
    // Without a search every row is back, the cursor where the search left it, and the search line is gone.
    assert!(p.set_filter(None));
    assert!(!p.no_match());
    let (rows, _, area) = drawn(100, 30, &p);
    assert_eq!(model_rows(&rows, area).len(), 3);
    assert!(!rows.join("\n").contains("Buscar:"), "{}", rows.join("\n"));
    // Accents in the query match rows without them (and the other way round): «Sín perfil» finds «sin perfil».
    let mut g = Picker::for_launch(gentle_view(asked(None, None, None), None));
    assert!(g.set_filter(Some("Sín perfil")));
    let (rows, _, _) = drawn(100, 30, &g);
    assert!(rows.join("\n").contains("sin perfil") && !rows.join("\n").contains("deepseek-only · "), "{}", rows.join("\n"));
    assert_eq!(g.launch_enter(), None, "the profile step passes on the row that was left");
    assert_eq!(launch_rows(&g).len(), 3, "the next step opens without the search");
}

#[test]
fn moving_and_clicking_only_reach_the_rows_the_search_left() {
    let mut p = Picker::for_launch(searchable_view());
    assert!(p.set_filter(Some("o")));  // sonnet and opus, not haiku
    assert_eq!(p.launch_model(), Some("claude-opus-5-5"), "the recommended row stays under the cursor: it matches");
    p.step(Dir::Down);
    assert_eq!(p.launch_model(), Some("claude-opus-5-5"), "the last row left: the cursor clamps instead of reaching a hidden one");
    p.step(Dir::Up);
    assert_eq!(p.launch_model(), Some("claude-sonnet-5-5"));
    assert!(!p.pick(2), "a hidden row cannot be clicked");
    let (_, _, area) = drawn(100, 30, &p);
    let (rows, _, _) = drawn(100, 30, &p);
    let y = row_of(&rows, "claude-opus-5-5 (recomendado)") as u16;
    assert_eq!(row_at(&p, area, ratatui::layout::Position::new(area.x + 3, y)), Some(1), "a click maps to the row drawn there");
}

#[test]
fn the_provider_list_has_no_search_and_every_model_list_has_one() {
    let mut providers = Picker::default();
    assert!(!providers.set_filter(Some("claude")));
    assert_eq!(providers, Picker::default());
    let mut models = models_step("claude", None);
    assert!(models.set_filter(Some("opus")));
    let (rows, _, area) = drawn(100, 30, &models);
    assert!(border(&rows, area).contains("/ busca"), "{}", border(&rows, area));
    let mut efforts = efforts_picker("claude", &["low", "high"], None, None);
    assert!(efforts.set_filter(Some("hi")));
    assert_eq!(efforts.cursor_effort(), Some("high"));
}

#[test]
fn the_explanation_reads_as_labelled_blocks_in_colour_with_a_rule_before_the_rows() {
    let p = Picker::for_launch(searchable_view());
    let (area, buf) = drawn_buf(100, 30, &p);
    let rows: Vec<String> = (0..30).map(|y| (0..100).map(|x| buf[(x, y)].symbol()).collect()).collect();
    let at = |needle: &str| -> (u16, u16) {
        let y = row_of(&rows, needle);
        let x = rows[y].find(needle).map(|b| rows[y][..b].chars().count()).unwrap();
        (x as u16, y as u16)
    };
    let bold = |c: &ratatui::buffer::Cell| c.modifier.contains(Modifier::BOLD);
    // Each label in its own colour and bold; the text after it in the bright ink, not the muted one.
    let (x, y) = at("Por qué:");
    assert!(buf[(x, y)].fg == theme::CYAN && bold(&buf[(x, y)]), "{:?}", buf[(x, y)]);
    let (tx, ty) = at("el encargo es de interfaz");
    assert_eq!(buf[(tx, ty)].fg, theme::TEXT);
    let (x, y) = at("Recomendación:");
    assert!(buf[(x, y)].fg == theme::EMERALD && bold(&buf[(x, y)]), "{:?}", buf[(x, y)]);
    let (x, y) = at("Claude Code:");
    assert!(bold(&buf[(x, y)]) && buf[(x, y)].fg != theme::MUTED, "the agent's name stands out: {:?}", buf[(x, y)]);
    // A reason that wraps continues under its text, not under its label.
    let next = &rows[usize::from(ty) + 1];
    let indent = next.chars().skip(usize::from(area.x) + 1).take_while(|c| *c == ' ').count();
    assert_eq!(indent, "Por qué: ".chars().count(), "hanging indent:\n{}", rows.join("\n"));
    // A rule separates the explanation from the rows.
    let first_row = row_of(&rows, "claude-sonnet-5-5");
    assert!(rows[first_row - 1].contains("────"), "{}", rows.join("\n"));
    // The marks of the rows wear colour too.
    let (x, y) = at("(recomendado)");
    assert_eq!(buf[(x, y)].fg, theme::EMERALD);
}

#[test]
fn a_short_launch_picker_keeps_the_selected_row_on_screen() {
    let mut view = searchable_view();
    view.about = vec!["Claude Code: agente".into(), "Por qué: diseño".into(), "Recomendación: Opus".into()];
    let mut p = Picker::for_launch(view);
    for query in [None, Some("opus")] {
        p.set_filter(query);
        let (rows, _, area) = drawn(80, 9, &p); // body 6, interior 4
        assert!(model_rows(&rows, area).iter().any(|r| r.starts_with(CURSOR) && r.contains("opus")), "query={query:?}\n{}", rows.join("\n"));
    }
}
