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
    assert_eq!(labels(&p), ["auto", "claude", "openai", "deepseek", "agy", "opencode"]);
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
    assert_eq!(p.cursor, 5);
    p.step(Dir::Up);
    assert_eq!(p.cursor, 4);
    assert!(text(&p, 4).starts_with("❯ ") && text(&p, 0).starts_with("  "));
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
                // Models no catalogue lists name no family: they are listed as every catalogue is, without buttons to
                // filter them by, and nothing is said about families.
                assert!(!text.contains("Familia") && !text.contains("familias") && !text.contains("Tab filtra"), "{text}");
                assert!(!p.cycle_group(true) && p.group_on().is_none());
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
    p.pick(7);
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
fn at_40x13_the_rows_and_the_whole_selection_copy_are_visible() {
    // 40x12 fitted the five CLI rows; the sixth (`opencode`) needs one more line for the whole copy.
    let (rows, _, area) = drawn(40, 13, &Picker::default());
    let screen = rows.join("\n");
    for label in ["auto", "claude", "openai", "deepseek", "agy", "opencode"] {
        assert!(screen.contains(label), "{screen}");
    }
    assert!(screen.contains("Selección actual: no disponible en la") && screen.contains("terminal"), "{screen}");
    assert_eq!(area.height, 10, "six rows, two copy lines, two borders");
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
    assert_eq!(models_step("agy", None).len(), 18);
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
fn model_picker_distinguishes_empty_stale_and_fallback_catalogs() {
    use crate::assistant::discovery::{self, Found, Issue, Snapshot, Source};
    let fallback = models_step("claude", None);
    let screen = |picker: &Picker| drawn(135, 34, picker).0.join("\n");
    assert!(screen(&fallback).contains("Semilla de respaldo"));
    let _guard = discovery::inject(Source::Claude, vec![]);
    let empty = models_step("claude", None);
    assert!(empty.no_match());
    assert!(empty.cursor_model().is_none());
    let text = screen(&empty);
    assert!(text.contains("La fuente no informa de modelos disponibles"), "{text}");
    assert!(!text.contains("claude-sonnet-5-5"));
    drop(_guard);
    let stale = Snapshot {
        issue: Some(Issue::Failed),
        list: Some(vec![Found { id: "claude-next".into(), display: None, efforts: None, default_effort: None }].into()),
        ..Default::default()
    };
    let _guard = discovery::inject_snapshot(Source::Claude, stale);
    let picker = models_step("claude", None);
    assert_eq!(picker.cursor_model(), Some(("claude", "claude-next")));
    let text = screen(&picker);
    assert!(text.contains("Claude Code") && text.contains("Última lista conocida · no se pudo actualizar"), "{text}");
    assert!(!picker.row_text(0).contains("predeterminado"));
}

#[test]
fn settled_engine_picker_follows_dispatch_and_keeps_the_active_search() {
    use crate::aether::dispatch::models::choices;
    use crate::assistant::discovery::{self, Found, Source};

    for (engine, source, program, new_id) in [
        ("openai", Source::Codex, Some("codex"), "gpt-6.3-astra"),
        ("claude", Source::Claude, Some("claude"), "claude-future"),
        ("agy", Source::Agy, Some("agy"), "gemini-future-high"),
        ("deepseek", Source::Api("deepseek"), None, "deepseek-future"),
    ] {
        let earlier = discovery::inject(source, vec![Found {
            id: "earlier".into(), display: None, efforts: None, default_effort: None,
        }]);
        let mut picker = models_step(engine, None);
        picker.set_filter(Some(new_id));
        assert!(picker.no_match());
        drop(earlier);
        let _live = discovery::inject(source, vec![Found {
            id: new_id.into(), display: None, efforts: None, default_effort: None,
        }]);
        if let Some(program) = program {
            assert!(choices(program).iter().any(|(name, _)| *name == new_id));
        }
        assert!(picker.refresh_models(), "{engine} still shows the previous list after discovery");
        assert_eq!(picker.cursor_model(), Some((engine, new_id)));
        assert!(drawn(130, 28, &picker).0.join("\n").contains(new_id));
        assert_eq!(picker.models.as_ref().unwrap().query.as_deref(), Some(new_id));
        assert!(!picker.refresh_models(), "unchanged lists must not trigger redraws");
    }
}

#[test]
fn an_open_picker_updates_after_the_background_request_without_resetting_search() {
    use crate::assistant::discovery::{self, Found, Snapshot, Source};
    let _pending = discovery::inject_snapshot(Source::Agy, Snapshot { refreshing: true, ..Default::default() });
    let mut picker = models_step("agy", None);
    picker.set_filter(Some("xenon"));
    assert!(!picker.refresh_models());
    assert!(picker.no_match());
    drop(_pending);
    let _ready = discovery::inject(Source::Agy, vec![Found {
        id: "gemini-5-xenon".into(), display: None, efforts: None, default_effort: None,
    }]);
    assert!(picker.refresh_models());
    assert_eq!(picker.cursor_model(), Some(("agy", "gemini-5-xenon")));
    assert_eq!(picker.models.as_ref().unwrap().query.as_deref(), Some("xenon"));
    assert!(!picker.refresh_models());
}

#[test]
fn an_empty_free_catalog_offers_manual_entry_without_a_model_to_save() {
    use crate::assistant::discovery::{self, Source};
    let _guard = discovery::inject(Source::Api("local"), vec![]);
    let mut p = Picker::new(&[cap("local", true, None, None)], Some("local"));
    assert!(p.open_models("local", None));
    assert_eq!(p.cursor_model(), None);
    let rendered = drawn(140, 30, &p).0.join("\n");
    assert!(rendered.contains("/model <nombre>") && rendered.contains("sin verificar"), "{rendered}");
    assert!(rendered.contains("La fuente no informa de modelos disponibles"), "{rendered}");
}

#[test]
fn a_free_engine_lists_discovered_models_without_marking_a_default() {
    use crate::assistant::discovery::{self, Found, Source};
    let _guard = discovery::inject(Source::Api("openrouter"), vec![
        Found { id: "nous-hermes-405b".into(), display: None, efforts: None, default_effort: None },
        Found { id: "llama-3.3-70b".into(), display: None, efforts: None, default_effort: None },
    ]);
    let mut caps = capabilities(None);
    caps.extend([cap("openrouter", true, Some(true), None)]);
    let mut p = Picker::new(&caps, Some("openrouter"));
    p.cursor = p.rows().iter().position(|r| r.label == "openrouter").unwrap();
    assert!(p.open_models("openrouter", None));
    assert_eq!(p.len(), 2);
    for i in 0..p.len() {
        assert!(!text(&p, i).contains("predeterminado"), "a free engine has no default row: {}", text(&p, i));
    }
    assert_eq!(crate::assistant::models::default_model("openrouter"), None);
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
    assert_eq!(p.cursor_model().unwrap().1, "gemini-4-hydrogen-medium");
    for _ in 0..40 {
        p.step(Dir::Down);
    }
    assert_eq!(p.cursor_model().unwrap().1, "claude-sonnet-5-5-high");
    assert!(p.pick(3) && p.cursor_model().unwrap().1 == "gemini-4-hydrogen-xhigh");
    assert!(!p.pick(3) && !p.pick(18), "same row and past the end change nothing");
    assert_eq!(p.cursor_model().unwrap().1, "gemini-4-hydrogen-xhigh");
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
        for step in 0..18 {
            let (rows, body, area) = drawn(w, h, &p);
            let screen = rows.join("\n");
            assert!(rows.iter().any(|r| r.contains('❯')), "{w}x{h} step {step}: the cursor must be visible\n{screen}");
            assert!(area.bottom() <= body.bottom() && area.right() <= body.right());
            assert_only_inside(&rows, area);
            p.step(Dir::Down);
        }
        let (rows, ..) = drawn(w, h, &p);
        let screen = rows.join("\n");
        assert!(screen.contains("sonnet-5-5-high") || screen.contains("Sonnet 5.5 (High)"), "{w}x{h} the last model is reachable\n{screen}");
        assert!(!screen.contains("Gemini 4 Hydrogen (Low)"), "{w}x{h} the first one scrolled out\n{screen}");
    }
}

#[test]
fn moving_up_keeps_the_window_still_until_the_cursor_leaves_it() {
    let mut p = models_step("agy", None);
    let (w, h) = (80, 12);
    for _ in 0..17 {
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
    for _ in 0..17 {
        p.step(Dir::Down);
    }
    let (_, body, area) = drawn(80, 12, &p);
    let inner = theme::block("Proveedor").inner(area);
    let rows = inner.height - p.notice_lines(inner.width.into()).len() as u16;
    assert_eq!(row_at(&p, area, ratatui::layout::Position::new(inner.x, inner.y + rows)), None, "the source status is not a model");
    assert_eq!(row_at(&p, area, ratatui::layout::Position::new(inner.x, inner.y + rows - 1)), Some(17), "the bottom selectable row is the last model");
    assert_eq!(row_at(&p, area, ratatui::layout::Position::new(inner.x, inner.y)), Some(18 - usize::from(rows)));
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
    for step in 0..18 {
        let (rows, _, area) = drawn(100, 12, &p);
        let on = shown(&rows, area, "agy");
        let (first, last) = (on[0], *on.last().unwrap());
        assert!(on.len() < 18 && on.len() == last - first + 1, "step {step}: only some rows fit\n{}", rows.join("\n"));
        let bottom = border(&rows, area);
        assert_eq!(bottom.contains('▲'), first > 0, "step {step}: {bottom}");
        assert_eq!(bottom.contains('▼'), last < 17, "step {step}: {bottom}");
        if first > 0 {
            assert!(bottom.contains(&format!("▲ {first} más")), "step {step}: {bottom}");
        }
        if last < 17 {
            assert!(bottom.contains(&format!("▼ {} más", 17 - last)), "step {step}: {bottom}");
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
    assert!(bottom.contains(&format!("▼ {} más · Enter guarda · Esc vuelve", 18 - fit)) && !bottom.contains('▲'), "{bottom}");
    let p = models_step("agy", Some("claude-sonnet-5-5-high"));
    let (rows, _, area) = drawn(100, 12, &p);
    let bottom = border(&rows, area);
    assert!(bottom.contains(&format!("▲ {} más · Enter guarda · Esc vuelve", 18 - fit)) && !bottom.contains('▼'), "{bottom}");
}

#[test]
fn nothing_is_counted_when_every_row_fits() {
    let mut p = models_step("agy", None);
    for _ in 0..18 {
        let (rows, _, area) = drawn(100, 40, &p);
        assert_eq!(shown(&rows, area, "agy").len(), 18);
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

// ---------- the launch choice of Gentle Shell: profile, model and effort, the providers as a filter ----------

fn asked(model: Option<&str>, effort: Option<&str>, profile: Option<&str>) -> crate::terminal::protocol::LaunchOptions {
    crate::terminal::protocol::LaunchOptions { model: model.map(str::to_owned), effort: effort.map(str::to_owned), profile: profile.map(str::to_owned), ..Default::default() }
}

/// A Gentle Shell request with two saved profiles and three models, `opus-sonnet-deepseek` being what is recommended.
/// `deepseek-only` runs on DeepSeek alone; `opus-sonnet-deepseek` on Claude (its orchestrator) and on DeepSeek.
fn gentle_view(asked: crate::terminal::protocol::LaunchOptions, note: Option<&str>) -> crate::aether::LaunchSelection {
    use crate::terminal::gentle_profiles::ProfileInfo;
    let profile = |name: &str, model: &str, thinking: &str| ProfileInfo { name: name.into(), orchestrator_model: Some(model.into()), orchestrator_thinking: Some(thinking.into()), worker_model: None, active: false };
    let levels = |list: &[&str]| list.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>();
    crate::aether::LaunchSelection {
        id: "fixture".into(), program: "gentle-shell".into(),
        models: vec!["antigravity/gemini-4-neon".into(), "claude-bridge/claude-opus-5-5".into(), "deepseek/deepseek-v4-pro".into()],
        preferred: asked.model.clone(), catalog_available: true, note: note.map(str::to_owned), brief: "para código".into(),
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

/// The screen rows a modal draws its list rows on (the cursor row or the two-space gutter), as text: not the lines above
/// the rows (the path and the buttons start at the edge, the buttons that wrap hang under the first), nor the reason that
/// hangs under its row, nor the line that says nothing matches.
fn model_rows(rows: &[String], area: Rect) -> Vec<String> {
    rows[usize::from(area.y) + 1..usize::from(area.bottom()) - 1].iter()
        .map(|r| r.chars().skip(usize::from(area.x) + 1).take(usize::from(area.width) - 2).collect::<String>())
        .filter(|r| r.starts_with(CURSOR) || (r.starts_with("  ") && !r.starts_with("   ") && !r.starts_with("  Sin coincidencias")))
        .map(|r| r.trim_end().to_owned())
        .collect()
}

/// The rows the open step draws on a screen tall enough for all of them, without the gutter: what its filter and its
/// search leave.
fn rows_left(p: &Picker) -> Vec<String> {
    let (rows, _, area) = drawn(120, 80, p);
    model_rows(&rows, area).iter().map(|r| r.trim_start_matches(CURSOR).trim().to_owned()).collect()
}

/// What the buttons of the open step's filter say, after «todas», in their order.
fn buttons(p: &Picker) -> Vec<String> {
    p.models.as_ref().and_then(|m| m.filter.as_ref()).map(|f| f.groups.iter().map(|g| g.label.clone()).collect()).unwrap_or_default()
}

/// The row under the cursor of the open step, without its gutter.
fn under_cursor(p: &Picker) -> String {
    launch_rows(p).into_iter().find_map(|r| r.strip_prefix(CURSOR).map(str::to_owned)).unwrap_or_default()
}

/// The frame of `p` at `w`×`h` as text rows, and where `needle` starts on the screen row that holds `row`.
fn cell_of(p: &Picker, w: u16, h: u16, row: &str, needle: &str) -> ratatui::buffer::Cell {
    let (_, buf) = drawn_buf(w, h, p);
    let rows: Vec<String> = (0..h).map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect()).collect();
    let y = row_of(&rows, row);
    let x = rows[y].find(needle).map(|b| rows[y][..b].chars().count()).unwrap_or_else(|| panic!("{needle:?} not on the row of {row:?}:\n{}", rows.join("\n")));
    buf[(x as u16, y as u16)].clone()
}

/// Where `needle` is drawn on the line of buttons that holds `line`, at 100×30, and the modal's area.
fn on_buttons(p: &Picker, line: &str, needle: &str) -> (ratatui::layout::Position, Rect) {
    let (rows, _, area) = drawn(100, 30, p);
    let y = row_of(&rows, line);
    let x = rows[y].find(needle).map(|b| rows[y][..b].chars().count()).unwrap_or_else(|| panic!("{needle:?} not on the line of {line:?}:\n{}", rows.join("\n")));
    (ratatui::layout::Position::new(x as u16, y as u16), area)
}

#[test]
fn a_gentle_shell_launch_choice_walks_profile_model_and_effort_marking_the_recommended_and_the_requested() {
    // The report of 2026-11-23: the request named a model and nothing else.
    for (w, h) in [(80, 24), (180, 50)] {
        let mut p = Picker::for_launch(gentle_view(asked(Some("antigravity/gemini-4-neon"), None, None), None));
        assert_eq!(p.launch_id(), Some("fixture"));
        // Step 1, the profile: every saved profile once and «sin perfil», no provider chosen first; the request asked
        // for none, so the recommended one is preselected.
        assert_eq!(launch_rows(&p), [
            "  deepseek-only · deepseek/deepseek-v4-pro · high".to_owned(),
            format!("{CURSOR}opus-sonnet-deepseek · claude-bridge/claude-opus-5-5 · medium  ★ para código"),
            "  sin perfil".to_owned(),
        ]);
        let (rows, body, area) = drawn(w, h, &p);
        assert!(area.x >= body.x && area.y >= body.y && area.right() <= body.right() && area.bottom() <= body.bottom());
        assert_only_inside(&rows, area);
        let text = rows.join("\n");
        assert!(text.contains("Perfil de inicio · Gentle Shell (1/3)") && text.contains("Enter sigue · Esc cancela · Tab filtra") && !text.contains("Enter elige"), "{text}");
        // The path, then the providers as buttons («todos» on, ★ on each one that holds the recommended profile), then the rows.
        assert!(row_of(&rows, "Gentle Shell › perfil") < row_of(&rows, "Proveedor  [todos]  ★ Claude   ★ DeepSeek"), "{text}");
        assert!(row_of(&rows, "Proveedor  [todos]") < row_of(&rows, "deepseek-only · "), "the buttons are above the rows\n{text}");
        assert!(!text.contains("Recomendación") && !text.contains("Opus diseña"), "the reason is on the recommended row, in a few words\n{text}");
        assert_eq!(p.launch_model(), None);
        assert_eq!(p.launch_enter(), None, "Enter on the profile opens the model step: nothing is chosen yet");
        // Step 2, the model: what the request asked for is preselected and marked; the recommended one is marked too.
        assert_eq!(launch_rows(&p), [
            format!("{CURSOR}antigravity/gemini-4-neon (solicitado)"),
            "  claude-bridge/claude-opus-5-5  ★ recomendado".to_owned(),
            "  deepseek/deepseek-v4-pro".to_owned(),
        ]);
        let (rows, _, area) = drawn(w, h, &p);
        assert_only_inside(&rows, area);
        let text = rows.join("\n");
        assert!(text.contains("Modelo de inicio · Gentle Shell (2/3)") && text.contains("Enter sigue · Esc cancela") && !text.contains("Tab filtra") && !text.contains("Proveedor"), "{text}");
        assert!(row_of(&rows, "Gentle Shell › opus-sonnet-deepseek › modelo") < row_of(&rows, "antigravity/gemini-4-neon (solicitado)"), "{text}");
        assert_eq!(p.launch_model(), Some("antigravity/gemini-4-neon"));
        assert_eq!(p.launch_enter(), None);
        // Step 3, the effort: the levels of that model and «por defecto»; the recommended one is preselected.
        assert_eq!(launch_rows(&p), ["  low".to_owned(), format!("{CURSOR}medium  ★ recomendado"), "  high".to_owned(), "  por defecto (el del perfil: medium)".to_owned()]);
        let (rows, _, area) = drawn(w, h, &p);
        assert_only_inside(&rows, area);
        let text = rows.join("\n");
        assert!(text.contains("Esfuerzo de inicio · Gentle Shell (3/3)") && text.contains("Enter elige · Esc cancela") && !text.contains("Enter sigue"), "{text}");
        assert!(text.contains("Gentle Shell › opus-sonnet-deepseek › antigravity/gemini-4-neon › esfuerzo"), "{text}");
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
    assert_eq!(under_cursor(&p), "deepseek-only · deepseek/deepseek-v4-pro · high");
    assert_eq!(p.launch_enter(), None);
    assert_eq!(launch_rows(&p), [
        "  antigravity/gemini-4-neon".to_owned(),
        "  claude-bridge/claude-opus-5-5  ★ recomendado".to_owned(),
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
    assert_eq!(launch_rows(&p)[1], format!("{CURSOR}claude-bridge/claude-opus-5-5  ★ recomendado"));
    assert!(drawn(120, 30, &p).0.join("\n").contains("Gentle Shell › sin perfil › modelo"));
    assert_eq!(p.launch_enter(), None);
    assert_eq!(launch_rows(&p)[1], format!("{CURSOR}medium  ★ recomendado"));
    p.pick(3);
    assert_eq!(launch_rows(&p)[3], format!("{CURSOR}por defecto"));
    assert_eq!(p.launch_enter(), chosen("claude-bridge/claude-opus-5-5", "", ""));

    // Everything asked: each step starts on what the request asked for, marked as such, whatever is recommended.
    let mut p = Picker::for_launch(gentle_view(asked(Some("deepseek/deepseek-v4-pro"), Some("max"), Some("deepseek-only")), None));
    assert_eq!(launch_rows(&p)[0], format!("{CURSOR}deepseek-only · deepseek/deepseek-v4-pro · high (solicitado)"));
    assert_eq!(launch_rows(&p)[1], "  opus-sonnet-deepseek · claude-bridge/claude-opus-5-5 · medium  ★ para código");
    assert_eq!(p.launch_enter(), None);
    assert_eq!(launch_rows(&p)[2], format!("{CURSOR}deepseek/deepseek-v4-pro (solicitado)"));
    assert_eq!(p.launch_enter(), None);
    assert_eq!(launch_rows(&p), ["  high".to_owned(), format!("{CURSOR}max (solicitado)"), "  por defecto (el del perfil: high)".to_owned()]);
    assert_eq!(p.launch_enter(), chosen("deepseek/deepseek-v4-pro", "max", "deepseek-only"));

    // The recommended value that is also the one asked for carries both marks.
    let p = Picker::for_launch(gentle_view(asked(None, None, Some("opus-sonnet-deepseek")), None));
    assert_eq!(launch_rows(&p)[1], format!("{CURSOR}opus-sonnet-deepseek · claude-bridge/claude-opus-5-5 · medium (solicitado)  ★ para código"));
}

/// `gentle_view` with these profiles instead, each with the providers its models say (none for a profile whose models say nothing).
fn profiles_view(profiles: &[(&str, &[&str])], recommended: Option<&str>) -> crate::aether::LaunchSelection {
    use crate::terminal::gentle_profiles::ProfileInfo;
    let mut view = gentle_view(asked(None, None, None), None);
    let gentle = view.gentle.as_mut().unwrap();
    gentle.profiles = profiles.iter().map(|(name, _)| ProfileInfo { name: (*name).into(), orchestrator_model: None, orchestrator_thinking: None, worker_model: None, active: false }).collect();
    gentle.providers = profiles.iter().map(|(_, providers)| providers.iter().map(|p| (*p).to_owned()).collect()).collect();
    gentle.recommended.profile = recommended.map(str::to_owned);
    view
}

#[test]
fn without_choosing_a_provider_every_profile_is_listed_and_enter_through_three_steps_launches() {
    let mut p = Picker::for_launch(gentle_view(asked(None, None, None), None));
    assert_eq!(launch_rows(&p), [
        "  deepseek-only · deepseek/deepseek-v4-pro · high".to_owned(),
        format!("{CURSOR}opus-sonnet-deepseek · claude-bridge/claude-opus-5-5 · medium  ★ para código"),
        "  sin perfil".to_owned(),
    ], "each profile once, whatever providers it uses");
    assert_eq!(p.group_on(), Some(0), "«todos» is on: no provider was chosen");
    assert!(drawn(100, 30, &p).0.join("\n").contains("Perfil de inicio · Gentle Shell (1/3)"));
    assert_eq!(p.launch_enter(), None);
    assert_eq!(p.launch_enter(), None);
    assert_eq!(p.launch_enter(), chosen("claude-bridge/claude-opus-5-5", "medium", "opus-sonnet-deepseek"));
}

#[test]
fn a_provider_button_leaves_only_the_profiles_that_use_it_and_todos_brings_them_all_back() {
    let view = profiles_view(&[
        ("astra-terra", &["codex"]), ("claude-codex", &["claude", "codex"]), ("gemini-mix", &["agy", "claude"]),
        ("local", &["ollama"]), ("mystery-claude", &[]), ("opus-fleet", &["claude", "deepseek"]),
    ], Some("gemini-mix"));
    let mut p = Picker::for_launch(view);
    // No provider is on: every profile once, in its own order, the cursor on the recommended one.
    let all = ["astra-terra", "claude-codex", "gemini-mix  ★ para código", "local", "mystery-claude", "opus-fleet", "sin perfil"];
    assert_eq!(rows_left(&p), all);
    assert_eq!(under_cursor(&p), "gemini-mix  ★ para código");
    // The providers AETHER knows first, then any other one the profiles name, then the profiles that name none.
    assert_eq!(buttons(&p), ["Claude", "Codex", "Gemini (Antigravity)", "DeepSeek", "ollama", "sin proveedor identificado"]);
    // Tab turns each one on in turn: only the profiles that use it are left, and «sin perfil» always. The cursor
    // stays on its row while the filter leaves it, else it goes to the recommended profile, else to the first one left.
    for (chip, button, profiles, cursor) in [
        (1, "[★ Claude]", vec!["claude-codex", "gemini-mix  ★ para código", "opus-fleet"], "gemini-mix  ★ para código"),
        (2, "[Codex]", vec!["astra-terra", "claude-codex"], "astra-terra"),
        (3, "[★ Gemini (Antigravity)]", vec!["gemini-mix  ★ para código"], "gemini-mix  ★ para código"),
        (4, "[DeepSeek]", vec!["opus-fleet"], "opus-fleet"),
        (5, "[ollama]", vec!["local"], "local"),
        // A profile whose models say no provider is never filed under one because of its name.
        (6, "[sin proveedor identificado]", vec!["mystery-claude"], "mystery-claude"),
    ] {
        assert!(p.cycle_group(true), "{button}");
        assert_eq!(p.group_on(), Some(chip), "{button}");
        let expected: Vec<String> = profiles.iter().map(|p| (*p).to_owned()).chain(["sin perfil".to_owned()]).collect();
        assert_eq!(rows_left(&p), expected, "{button}");
        assert_eq!(under_cursor(&p), cursor, "{button}");
        let (rows, _, area) = drawn(100, 30, &p);
        assert_only_inside(&rows, area);
        let text = rows.join("\n");
        assert!(text.contains(button) && text.contains(" todos ") && text.contains("Perfil de inicio · Gentle Shell (1/3)"), "a filter is not a step\n{text}");
        assert_eq!(p.launch_model(), None, "a filter chooses nothing");
    }
    // Tab past the last button: «todos» again, every profile back, the cursor where it was.
    assert!(p.cycle_group(true));
    assert_eq!((p.group_on(), rows_left(&p)), (Some(0), all.iter().map(|p| (*p).to_owned()).collect()));
    assert_eq!(under_cursor(&p), "mystery-claude");
    // Shift+Tab walks the other way, wrapping too.
    assert!(p.cycle_group(false));
    assert_eq!(p.group_on(), Some(6));
    // A click on a button turns it on; a click on the one that is on turns it off.
    assert!(p.toggle_group(2));
    assert_eq!((p.group_on(), rows_left(&p).len()), (Some(2), 3));
    assert!(p.toggle_group(2));
    assert_eq!((p.group_on(), rows_left(&p).len()), (Some(0), 7));
    assert!(!p.toggle_group(7), "there is no seventh provider");
    assert_eq!(p.group_on(), Some(0));
    // Under a filter the choice still launches what is under the cursor: Codex, its second profile.
    assert!(p.toggle_group(2));
    assert!(p.pick(1) && !p.pick(3), "a profile the filter hides cannot be clicked");
    assert_eq!(p.launch_enter(), None);
    assert_eq!(p.launch_enter(), None);
    let chosen = p.launch_enter().expect("the effort step chooses");
    assert_eq!(chosen.rest.map(|(_, profile)| profile).as_deref(), Some("claude-codex"));
}

#[test]
fn each_provider_button_wears_its_own_colour_and_the_one_that_is_on_is_lit() {
    let mut p = Picker::for_launch(profiles_view(&[("a", &["claude"]), ("b", &["deepseek"]), ("c", &[])], None));
    let bold = |c: &ratatui::buffer::Cell| c.modifier.contains(Modifier::BOLD);
    let line = "Proveedor  [todos]";
    assert_eq!(cell_of(&p, 120, 30, line, "Proveedor").fg, theme::MUTED, "the word before the buttons is said in the muted ink");
    assert_eq!(cell_of(&p, 120, 30, line, "Claude").fg, theme::identity("claude").color);
    assert_eq!(cell_of(&p, 120, 30, line, "DeepSeek").fg, theme::identity("deepseek").color);
    assert_eq!(cell_of(&p, 120, 30, line, "sin proveedor").fg, theme::NEUTRAL);
    let all = cell_of(&p, 120, 30, line, "[todos]");
    assert!(all.bg == theme::TEXT && all.fg == theme::SURFACE && bold(&all), "{all:?}");
    // On: lit on its own colour; «todos» goes back to the muted ink.
    assert!(p.cycle_group(true));
    let line = "Proveedor   todos  [Claude]";
    let on = cell_of(&p, 120, 30, line, "[Claude]");
    assert!(on.bg == theme::identity("claude").color && on.fg == theme::SURFACE && bold(&on), "{on:?}");
    assert_eq!(cell_of(&p, 120, 30, line, "todos").fg, theme::MUTED);
    // The profiles themselves are rows of Gentle Shell.
    assert_eq!(cell_of(&p, 120, 30, "sin perfil", "sin perfil").fg, theme::identity("gentle-shell").color);
}

#[test]
fn without_saved_profiles_there_is_no_provider_to_filter_by_and_the_steps_are_three() {
    let mut p = Picker::for_launch(profiles_view(&[], None));
    assert_eq!(launch_rows(&p), [format!("{CURSOR}sin perfil")]);
    let text = drawn(100, 30, &p).0.join("\n");
    assert!(text.contains("Perfil de inicio · Gentle Shell (1/3)") && !text.contains("Proveedor") && !text.contains("Tab filtra"), "{text}");
    assert!(!p.cycle_group(true) && !p.toggle_group(1) && p.group_on().is_none(), "nothing to filter");
    assert_eq!(p.launch_enter(), None);
    assert!(drawn(100, 30, &p).0.join("\n").contains("Modelo de inicio · Gentle Shell (2/3)"));
    assert_eq!(p.launch_enter(), None);
    assert!(drawn(100, 30, &p).0.join("\n").contains("Esfuerzo de inicio · Gentle Shell (3/3)"));
    assert!(p.launch_enter().is_some_and(|l| l.rest.is_some_and(|(_, profile)| profile.is_empty())));
}

// ---------- the launch choice of every other agent: its whole catalogue, the families as a filter ----------

/// The launch choice of `program` over its whole catalogue, as the launch itself lists it.
fn catalog_view(program: &str, preferred: Option<&str>, recommended: Option<&str>) -> crate::aether::LaunchSelection {
    let models = crate::terminal::launch_models::for_program(program).expect("a catalogue").into_iter().map(|c| c.id).collect();
    crate::aether::LaunchSelection {
        id: "fixture".into(), program: program.into(), models, catalog_available: true,
        preferred: preferred.map(str::to_owned), recommended: recommended.map(str::to_owned), ..Default::default()
    }
}

/// The names of the rows of the open step, without the cursor and the marks.
fn row_names(p: &Picker) -> Vec<String> {
    launch_rows(p).iter().map(|r| r.trim_start_matches(CURSOR).trim().split("  ★").next().unwrap_or_default().split(" (").next().unwrap_or_default().to_owned()).collect()
}

fn family_of(program: &str, model: &str) -> Option<&'static str> {
    crate::assistant::models::family(crate::assistant::actions::launch::engine_for(program).unwrap(), model)
}

#[test]
fn without_choosing_a_family_every_model_is_listed_and_enter_launches_the_one_under_the_cursor() {
    for (program, recommended) in [("claude", "claude-opus-5-5"), ("codex", "gpt-6-astra"), ("agy", "gemini-4-neon-high")] {
        let view = catalog_view(program, None, Some(recommended));
        let mut p = Picker::for_launch(view.clone());
        // One step: the whole catalogue, in its own order, the cursor on the recommended model.
        assert_eq!(row_names(&p), view.models, "{program}");
        assert_eq!(p.group_on(), Some(0), "{program}: «todas» is on, no family was chosen");
        assert_eq!(p.launch_model(), Some(recommended), "{program}");
        assert_eq!(p.launch_enter(), Some(Launch { model: recommended.into(), rest: None, program: None }), "{program}: one Enter launches");
        // And any other model is one move away, whatever its family.
        let mut p = Picker::for_launch(view.clone());
        for (row, model) in view.models.iter().enumerate() {
            p.pick(row);
            assert_eq!(p.launch_enter(), Some(Launch { model: model.clone(), rest: None, program: None }), "{program} {model}");
        }
    }
}

#[test]
fn claude_codex_and_antigravity_list_their_catalogue_under_the_buttons_of_its_families() {
    let claude = Picker::for_launch(catalog_view("claude", None, None));
    assert_eq!(buttons(&claude), ["sonnet", "opus", "fable", "haiku"], "in the catalogue's order");
    assert_eq!(buttons(&Picker::for_launch(catalog_view("codex", None, None))), ["sol", "astra", "terra", "luna"]);
    // Antigravity: each model once, its levels inside; the Gemini 4 line is three of them.
    let agy = buttons(&Picker::for_launch(catalog_view("agy", None, None)));
    assert_eq!(agy, ["Gemini 4 Hydrogen", "Gemini 4 Neon", "Gemini 4 Carbon", "Orchestrator", "Claude Opus 5.5", "Claude Sonnet 5.5"]);
    for (w, h) in [(80, 24), (180, 50)] {
        let (rows, body, area) = drawn(w, h, &claude);
        assert!(area.x >= body.x && area.y >= body.y && area.right() <= body.right() && area.bottom() <= body.bottom());
        assert_only_inside(&rows, area);
        let text = rows.join("\n");
        // One step, titled by what it chooses; the family is not a step and nothing says one must be chosen.
        assert!(text.contains("Modelo de inicio · Claude Code") && !text.contains("Familia de inicio") && !text.contains("(1/2)"), "{text}");
        assert!(text.contains("Enter elige · Esc cancela · Tab filtra") && !text.contains("Enter sigue"), "{text}");
        assert!(text.contains("Familia  [todas]  sonnet   opus   fable   haiku"), "«todas» first and on, then each family\n{text}");
        assert!(row_of(&rows, "Familia  [todas]") < row_of(&rows, "claude-sonnet-5-5"), "the buttons are above the rows\n{text}");
        assert!(text.contains("claude-opus-5-5") && text.contains("claude-haiku-5-5") && !text.contains("no trae familias"), "{text}");
    }
    assert_eq!(claude.launch_model(), Some("claude-sonnet-5-5"), "nothing asked and nothing recommended: the first model");
    // A screen too narrow for the buttons in one line still keeps everything inside the frame, the cursor's row drawn.
    let (rows, body, area) = drawn(40, 14, &claude);
    assert!(area.right() <= body.right() && area.bottom() <= body.bottom());
    assert_only_inside(&rows, area);
    assert!(model_rows(&rows, area).iter().any(|r| r.starts_with(CURSOR)), "{}", rows.join("\n"));
}

#[test]
fn a_family_button_leaves_only_its_models_and_every_model_of_the_catalogue_is_under_exactly_one() {
    for program in ["claude", "codex", "agy"] {
        let view = catalog_view(program, None, None);
        let mut p = Picker::for_launch(view.clone());
        let families = buttons(&p);
        let mut seen: Vec<String> = Vec::new();
        for (i, family) in families.iter().enumerate() {
            assert!(p.cycle_group(true), "{program} {family}");
            assert_eq!(p.group_on(), Some(i + 1), "{program} {family}");
            let listed = rows_left(&p);
            assert!(!listed.is_empty(), "{program} {family}");
            for id in &listed {
                assert_eq!(family_of(program, id), Some(family.as_str()), "{program}: {id} is listed under {family}");
            }
            let text = drawn(120, 80, &p).0.join("\n");
            assert!(text.contains(&format!("[{family}]")) && text.contains(" todas ") && text.contains("Enter elige · Esc cancela"), "{text}");
            assert!(text.contains(&format!("Modelo de inicio · {}", crate::assistant::actions::launch::label(program))) && !text.contains("(2/2)"), "a filter is not a step\n{text}");
            // Enter under a filter launches the model under the cursor, one of that family.
            let launched = p.clone().launch_enter().expect("Enter under a filter launches").model;
            assert_eq!(family_of(program, &launched), Some(family.as_str()), "{program} {family}");
            seen.extend(listed);
        }
        // Tab past the last family: «todas» again, the whole catalogue back in its own order.
        assert!(p.cycle_group(true));
        assert_eq!((p.group_on(), rows_left(&p)), (Some(0), view.models.clone()), "{program}");
        assert_eq!(seen, {
            // The catalogue's models, family by family: none is lost and none is repeated.
            let mut by_family = view.models.clone();
            by_family.sort_by_key(|m| families.iter().position(|f| Some(f.as_str()) == family_of(program, m)));
            by_family
        }, "{program}");
    }
}

#[test]
fn the_cursor_starts_on_what_was_asked_for_else_on_what_is_recommended_and_a_filter_that_hides_its_row_moves_it_there() {
    // Nothing asked: the recommended model, marked, and its family's button wears the star. One Enter launches it.
    let mut p = Picker::for_launch(catalog_view("claude", None, Some("claude-opus-5-5")));
    assert_eq!(under_cursor(&p), "claude-opus-5-5  ★ recomendado");
    assert!(drawn(120, 40, &p).0.join("\n").contains("Familia  [todas]  sonnet   ★ opus   fable   haiku"));
    assert_eq!(p.launch_enter(), Some(Launch { model: "claude-opus-5-5".into(), rest: None, program: None }));
    // A filter that leaves the cursor's row does not move it; ↓ then walks only what the filter left.
    p.step(Dir::Down);
    assert_eq!(under_cursor(&p), "claude-fable-5-2");
    assert!(p.toggle_group(3));
    assert_eq!(under_cursor(&p), "claude-fable-5-2");
    p.step(Dir::Down);
    assert_eq!(under_cursor(&p), "claude-fable-5-1", "Haiku, between the two, is not of this family");
    // What the request asked for wins the cursor; the recommendation stays marked.
    let mut p = Picker::for_launch(catalog_view("codex", Some("gpt-6.1-terra"), Some("gpt-6-astra")));
    assert_eq!(under_cursor(&p), "gpt-6.1-terra (solicitado)");
    assert!(launch_rows(&p).contains(&"  gpt-6-astra  ★ recomendado".to_owned()), "{:?}", launch_rows(&p));
    // A family that holds neither: its first model.
    assert!(p.toggle_group(1));
    assert_eq!(Some(under_cursor(&p)), rows_left(&p).first().cloned());
    assert_eq!(family_of("codex", &under_cursor(&p)), Some("sol"));
    // The family of the recommended model: that model, wherever it is listed in it.
    assert!(p.toggle_group(2));
    assert_eq!(under_cursor(&p), "gpt-6-astra  ★ recomendado");
    // The family of the model asked for: that model.
    assert!(p.toggle_group(3));
    assert_eq!(under_cursor(&p), "gpt-6.1-terra (solicitado)");
    assert_eq!(p.launch_enter(), Some(Launch { model: "gpt-6.1-terra".into(), rest: None, program: None }));
    // The same button again turns the filter off: every model is back and the cursor stays.
    assert!(p.toggle_group(3));
    assert_eq!((p.group_on(), rows_left(&p).len()), (Some(0), p.len()));
    assert_eq!(under_cursor(&p), "gpt-6.1-terra (solicitado)");
}

#[test]
fn a_model_that_names_no_family_is_under_the_last_button_and_none_is_made_up() {
    let mut view = catalog_view("claude", None, None);
    view.models = vec!["claude-opus-5-5".into(), "claude-next-preview".into(), "claude-haiku-5-5".into()];
    let mut p = Picker::for_launch(view);
    assert_eq!(buttons(&p), ["opus", "haiku", "sin familia"]);
    assert_eq!(rows_left(&p), ["claude-opus-5-5", "claude-next-preview", "claude-haiku-5-5"], "listed where the catalogue lists it");
    assert!(p.toggle_group(3));
    assert_eq!(rows_left(&p), ["claude-next-preview"]);
    assert!(drawn(100, 30, &p).0.join("\n").contains("[sin familia]"));
    assert_eq!(p.launch_enter(), Some(Launch { model: "claude-next-preview".into(), rest: None, program: None }));
}

#[test]
fn why_the_request_s_choice_was_dropped_is_drawn_above_the_rows_of_a_launch_choice() {
    const NOTE: &str = "El modelo «nope» no existe para Claude Code.";
    // One step (Claude Code): the model the request asked for under the cursor, the note above the buttons and the rows.
    let mut p = Picker::for_launch(crate::aether::LaunchSelection {
        id: "fixture".into(), program: "claude".into(), models: vec!["claude-sonnet-5-5".into(), "claude-opus-5-5".into()],
        preferred: Some("claude-opus-5-5".into()), catalog_available: true, note: Some(NOTE.into()), ..Default::default()
    });
    assert_eq!(launch_rows(&p), ["  claude-sonnet-5-5".to_owned(), format!("{CURSOR}claude-opus-5-5 (solicitado)")]);
    let (rows, _, area) = drawn(100, 30, &p);
    assert_only_inside(&rows, area);
    assert!(rows.join("\n").contains("Modelo de inicio · Claude Code") && rows.join("\n").contains("Enter elige · Esc cancela"), "{}", rows.join("\n"));
    assert!(row_of(&rows, "El modelo «nope» no existe") < row_of(&rows, "Familia  [todas]"), "{}", rows.join("\n"));
    assert!(row_of(&rows, "Familia  [todas]") < row_of(&rows, "claude-sonnet-5-5"), "{}", rows.join("\n"));
    assert_eq!(p.launch_model(), Some("claude-opus-5-5"));
    assert_eq!(p.launch_enter(), Some(Launch { model: "claude-opus-5-5".into(), rest: None, program: None }), "the model alone is chosen");
    // It is a launch choice: Esc cancels it and it never saves a provider.
    assert!(!p.back() && p.cursor_model().is_none() && !p.in_models());
    // Without a note only the buttons and their rule are drawn above the first row.
    let plain = Picker::for_launch(crate::aether::LaunchSelection {
        id: "fixture".into(), program: "claude".into(), models: vec!["claude-sonnet-5-5".into()], catalog_available: true, ..Default::default()
    });
    let (rows, _, area) = drawn(100, 30, &plain);
    assert!(rows[usize::from(area.y) + 1].contains("Familia  [todas]  sonnet") && rows[usize::from(area.y) + 2].contains("────"), "{}", rows.join("\n"));
    assert_eq!(row_of(&rows, "claude-sonnet-5-5"), usize::from(area.y) + 3, "{}", rows.join("\n"));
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
fn a_launch_choice_explains_and_marks_the_recommended_model() {
    let view = |preferred: Option<&str>| crate::aether::LaunchSelection {
        id: "fixture".into(), program: "claude".into(), models: vec!["claude-sonnet-5-5".into(), "claude-opus-5-5".into()],
        preferred: preferred.map(str::to_owned), catalog_available: true,
        brief: "para interfaz".into(),
        recommended: Some("claude-opus-5-5".into()), ..Default::default()
    };
    // Nothing asked: the cursor starts on the recommended model, which says what it is recommended for; its family's
    // button wears the star and nothing else is said above the rows.
    let p = Picker::for_launch(view(None));
    assert_eq!(launch_rows(&p), ["  claude-sonnet-5-5".to_owned(), format!("{CURSOR}claude-opus-5-5  ★ para interfaz")]);
    let (rows, _, area) = drawn(100, 30, &p);
    assert_only_inside(&rows, area);
    assert!(rows.join("\n").contains("Familia  [todas]  sonnet   ★ opus"), "{}", rows.join("\n"));
    assert!(!rows.join("\n").contains("Recomendación") && !rows.join("\n").contains("Agente:"), "{}", rows.join("\n"));
    // The star of the button and the reason of the row are in the colour of what is recommended; the button's name is muted.
    assert_eq!(cell_of(&p, 100, 30, "Familia  [todas]", "★").fg, theme::EMERALD);
    assert_eq!(cell_of(&p, 100, 30, "Familia  [todas]", "opus").fg, theme::MUTED);
    assert_eq!(cell_of(&p, 100, 30, "claude-opus-5-5  ★ para interfaz", "para interfaz").fg, theme::EMERALD);
    // What the request asked for still wins the cursor; the recommendation stays marked.
    let p = Picker::for_launch(view(Some("claude-sonnet-5-5")));
    assert_eq!(launch_rows(&p), [format!("{CURSOR}claude-sonnet-5-5 (solicitado)"), "  claude-opus-5-5  ★ para interfaz".to_owned()]);
}

/// A request for Claude Code whose choice offers three agents, Claude Code first (★), then Gentle Shell and Codex.
fn tabbed_view() -> crate::aether::LaunchSelection {
    let tab = |program: &str, models: &[&str], star: bool| crate::aether::LaunchSelection {
        id: "fixture".into(), program: program.into(), models: models.iter().map(|m| (*m).to_owned()).collect(), catalog_available: true,
        star, ..Default::default()
    };
    let claude = tab("claude", &["claude-sonnet-5-5", "claude-opus-5-5"], true);
    let gentle = crate::aether::LaunchSelection {
        gentle: gentle_view(asked(None, None, None), None).gentle, brief: "para código".into(),
        ..tab("gentle-shell", &["antigravity/gemini-4-neon", "claude-bridge/claude-opus-5-5", "deepseek/deepseek-v4-pro"], false)
    };
    let codex = tab("codex", &["gpt-6.2-astra"], false);
    crate::aether::LaunchSelection { tabs: vec![claude.clone(), gentle, codex], ..claude }
}

#[test]
fn a_launch_choice_shows_a_tab_per_recommended_agent_and_its_filter_under_them() {
    let p = Picker::for_launch(tabbed_view());
    for (w, h) in [(80, 24), (180, 50)] {
        let (rows, _, area) = drawn(w, h, &p);
        assert_only_inside(&rows, area);
        let text = rows.join("\n");
        assert!(text.contains("[★ Claude Code]   Gentle Shell    Codex "), "every agent, the open one bracketed, ★ on the first\n{text}");
        assert!(row_of(&rows, "[★ Claude Code]") < row_of(&rows, "Familia  [todas]"), "{text}");
        assert!(row_of(&rows, "Familia  [todas]") < row_of(&rows, "claude-sonnet-5-5"), "the buttons are above the rows\n{text}");
        assert!(text.contains("←/→ agente · Enter elige · Esc cancela · Tab filtra"), "{text}");
    }
    assert_eq!(launch_rows(&p), [format!("{CURSOR}claude-sonnet-5-5"), "  claude-opus-5-5".to_owned()]);
}

/// 2026-12-01: «cada agente que se cree, debería tener un apartado para permitirte ver PARA QUÉ es ese agente». The
/// launch choice says it on its first lines, above the agent tabs, on every tab.
#[test]
fn a_launch_choice_says_what_its_agent_is_for_above_its_tabs_on_every_tab() {
    let purpose = "Arreglar cómo responde AETHER cuando le pides crear dos agentes a la vez y que cada uno reciba su tarea";
    let mut p = Picker::for_launch(crate::aether::LaunchSelection { task: purpose.into(), ..tabbed_view() });
    for _ in 0..3 {
        for (w, h) in [(80, 24), (180, 50)] {
            let (rows, _, area) = drawn(w, h, &p);
            assert_only_inside(&rows, area);
            let text = rows.join("\n");
            let top = usize::from(area.y) + 1;
            assert!(rows[top].contains("Para qué: Arreglar cómo responde AETHER"), "{text}");
            assert!(text.replace('│', " ").split_whitespace().collect::<Vec<_>>().join(" ").contains("cada uno reciba su tarea"), "the whole purpose, wrapped\n{text}");
            let strip = rows.iter().position(|r| r.contains("Claude Code") && r.contains("Codex")).unwrap();
            assert!(row_of(&rows, "Para qué:") < strip, "{text}");
            let label = cell_of(&p, w, h, "Para qué:", "Para qué");
            assert!(label.fg == theme::LAVENDER && label.modifier.contains(Modifier::BOLD), "{label:?}");
        }
        assert!(p.switch_tab(true));
    }
    // With nothing to say, nothing is drawn for it.
    let (rows, _, _) = drawn(100, 30, &Picker::for_launch(tabbed_view()));
    assert!(!rows.join("\n").contains("Para qué"));
}

/// 2026-12-02: «la sección «para qué» se corta de forma abrupta porque el mensaje suele ser mucho más largo». A long
/// purpose is drawn whole when the modal has room for it; one cut (too many lines, or a short screen) ends in «…» on its
/// last line drawn, and the rows keep their room.
#[test]
fn a_long_purpose_is_drawn_whole_when_it_fits_and_ends_in_an_ellipsis_when_it_is_cut() {
    let purpose = (1..=80).map(|n| format!("paso{n}")).collect::<Vec<_>>().join(" ");
    let p = Picker::for_launch(crate::aether::LaunchSelection { task: purpose.clone(), ..tabbed_view() });
    let purpose_rows = |rows: &[String], area: Rect| {
        let strip = rows.iter().position(|r| r.contains("Claude Code") && r.contains("Codex")).unwrap();
        rows[usize::from(area.y) + 1..strip].iter().map(|r| r.replace('│', " ").trim().to_owned()).collect::<Vec<_>>()
    };
    for (w, h) in [(180, 50), (80, 24)] {
        let (rows, _, area) = drawn(w, h, &p);
        assert_only_inside(&rows, area);
        let drawn_purpose = purpose_rows(&rows, area);
        assert_eq!(drawn_purpose.join(" "), format!("Para qué: {purpose}"), "the whole purpose\n{}", rows.join("\n"));
    }
    // Cut by a short screen, or by more lines than a choice gives it.
    let longer = (1..=160).map(|n| format!("paso{n}")).collect::<Vec<_>>().join(" ");
    let q = Picker::for_launch(crate::aether::LaunchSelection { task: longer, ..tabbed_view() });
    for (w, h, p, last) in [(80, 13, &p, "paso80"), (180, 50, &q, "paso160"), (80, 24, &q, "paso160")] {
        let (rows, _, area) = drawn(w, h, p);
        assert_only_inside(&rows, area);
        let text = rows.join("\n");
        let drawn_purpose = purpose_rows(&rows, area);
        assert!(drawn_purpose.len() >= 2, "{text}");
        assert!(drawn_purpose.last().unwrap().ends_with('…'), "a cut purpose says so\n{text}");
        assert!(drawn_purpose[..drawn_purpose.len() - 1].iter().all(|l| !l.contains('…')), "{text}");
        assert!(!text.contains(last), "{text}");
        assert!(text.contains("claude-sonnet-5-5"), "the rows keep their room\n{text}");
    }
}

#[test]
fn left_and_right_switch_the_agent_that_launches_and_each_tab_shows_its_own_choice() {
    let mut p = Picker::for_launch(tabbed_view());
    assert_eq!(p.launch_program(), Some("claude"));
    // → Gentle Shell: its own three steps, from the profile, with its path and its providers above them.
    assert!(p.switch_tab(true));
    assert_eq!(p.launch_program(), Some("gentle-shell"));
    let (rows, _, area) = drawn(100, 30, &p);
    assert_only_inside(&rows, area);
    let text = rows.join("\n");
    assert!(text.contains(" ★ Claude Code   [Gentle Shell]   Codex ") && text.contains("Perfil de inicio · Gentle Shell (1/3)"), "{text}");
    assert!(row_of(&rows, "[Gentle Shell]") < row_of(&rows, "Gentle Shell › perfil"), "{text}");
    assert!(row_of(&rows, "Gentle Shell › perfil") < row_of(&rows, "Proveedor  [todos]"), "{text}");
    assert!(row_of(&rows, "Proveedor  [todos]") < row_of(&rows, "opus-sonnet-deepseek · "), "{text}");
    assert!(text.contains("←/→ agente · Enter sigue · Esc cancela"), "{text}");
    // Its steps keep their path, and Enter on the last one launches Gentle Shell.
    assert_eq!(p.launch_enter(), None);
    let (rows, _, _) = drawn(100, 30, &p);
    assert!(rows.join("\n").contains("Gentle Shell › opus-sonnet-deepseek › modelo"), "{}", rows.join("\n"));
    assert_eq!(p.launch_enter(), None);
    let chosen = p.launch_enter().expect("the effort step chooses");
    assert_eq!(chosen.program.as_deref(), Some("gentle-shell"));
    assert_eq!(chosen.model, "claude-bridge/claude-opus-5-5");
    // ← twice from Gentle Shell wraps to Codex; what was filtered or picked on a tab left is not kept.
    let mut p = Picker::for_launch(tabbed_view());
    p.switch_tab(true);
    assert!(p.cycle_group(true));
    p.launch_enter();
    assert!(p.switch_tab(false) && p.switch_tab(false));
    assert_eq!(p.launch_program(), Some("codex"));
    assert_eq!(launch_rows(&p), [format!("{CURSOR}gpt-6.2-astra")]);
    assert_eq!(p.group_on(), Some(0));
    let (rows, _, _) = drawn(100, 30, &p);
    assert!(rows.join("\n").contains("Modelo de inicio · Codex") && rows.join("\n").contains("Familia  [todas]  astra"), "{}", rows.join("\n"));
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

#[test]
fn only_a_launch_choice_with_groups_has_a_filter_and_every_other_picker_ignores_tab() {
    // The providers of `/model`, its models and the effort modal: Tab does nothing and no button is drawn.
    let mut pickers = [Picker::default(), models_step("claude", None), efforts_picker("claude", &["low", "high"], None, None)];
    for p in &mut pickers {
        let before = p.clone();
        assert!(!p.cycle_group(true) && !p.cycle_group(false) && !p.toggle_group(0) && !p.toggle_group(1));
        assert_eq!(*p, before);
        assert_eq!(p.group_on(), None);
        let (rows, _, area) = drawn(100, 30, p);
        assert!(!rows.join("\n").contains("Tab filtra") && !rows.join("\n").contains("[todas]"), "{}", rows.join("\n"));
        for y in area.y..area.bottom() {
            assert_eq!(chip_at(p, area, ratatui::layout::Position::new(area.x + 12, y)), None);
        }
    }
}

/// A launch choice of Claude Code with three models, each of its own family, Opus being recommended for interface work.
fn searchable_view() -> crate::aether::LaunchSelection {
    crate::aether::LaunchSelection {
        id: "fixture".into(), program: "claude".into(),
        models: vec!["claude-sonnet-5-5".into(), "claude-opus-5-5".into(), "claude-haiku-5-5".into()],
        catalog_available: true, brief: "para interfaz".into(),
        recommended: Some("claude-opus-5-5".into()), ..Default::default()
    }
}

#[test]
fn a_click_on_a_button_turns_its_filter_on_and_a_click_on_the_one_that_is_on_turns_it_off() {
    let mut p = Picker::for_launch(searchable_view());
    // Each button maps to itself, «todas» being the first; the word before them and the gap between two are no button.
    for (needle, chip) in [("[todas]", Some(0)), ("sonnet", Some(1)), ("★ opus", Some(2)), ("haiku", Some(3)), ("Familia", None)] {
        let (at, area) = on_buttons(&p, "Familia  [todas]", needle);
        assert_eq!(chip_at(&p, area, at), chip, "{needle}");
        assert_eq!(row_at(&p, area, at), None, "{needle}: a button is not a row");
    }
    let (at, area) = on_buttons(&p, "Familia  [todas]", "[todas]");
    assert_eq!(chip_at(&p, area, ratatui::layout::Position::new(at.x + 7, at.y)), None, "the gap after «todas»");
    // On: only that family's model is left, and the button is drawn on.
    assert!(p.toggle_group(3));
    assert_eq!(rows_left(&p), ["claude-haiku-5-5"]);
    let (at, area) = on_buttons(&p, "Familia   todas ", "[haiku]");
    assert_eq!(chip_at(&p, area, at), Some(3));
    // The same button again: off, every model back.
    assert!(p.toggle_group(3));
    assert_eq!((p.group_on(), rows_left(&p).len()), (Some(0), 3));
    // The rows keep mapping to rows, never to a button.
    let (rows, _, area) = drawn(100, 30, &p);
    let at = ratatui::layout::Position::new(area.x + 3, row_of(&rows, "claude-sonnet-5-5") as u16);
    assert_eq!((chip_at(&p, area, at), row_at(&p, area, at)), (None, Some(0)));
}

#[test]
fn buttons_that_do_not_fit_in_one_line_wrap_and_a_click_lands_on_the_button_drawn_there() {
    let p = Picker::for_launch(catalog_view("agy", None, None));
    let (rows, _, area) = drawn(100, 60, &p);
    assert_only_inside(&rows, area);
    let mut lines = std::collections::BTreeSet::new();
    for (i, family) in buttons(&p).iter().enumerate() {
        let y = row_of(&rows, &format!(" {family} "));
        let x = rows[y].find(family.as_str()).map(|b| rows[y][..b].chars().count()).unwrap();
        assert_eq!(chip_at(&p, area, ratatui::layout::Position::new(x as u16, y as u16)), Some(i + 1), "{family}\n{}", rows.join("\n"));
        lines.insert(y);
    }
    assert!(lines.len() > 1, "eight families do not fit in one line\n{}", rows.join("\n"));
    // The rule and then the rows follow the last line of buttons.
    let last = lines.iter().next_back().copied().unwrap();
    assert!(rows[last + 1].contains("────"), "{}", rows.join("\n"));
    assert_eq!(row_at(&p, area, ratatui::layout::Position::new(area.x + 3, last as u16 + 2)), Some(0), "{}", rows.join("\n"));
}

#[test]
fn a_search_narrows_the_rows_without_minding_case_or_accents_and_enter_chooses_what_is_left() {
    let mut p = Picker::for_launch(searchable_view());
    assert!(p.set_filter(Some("")), "a model list can be searched");
    let (rows, _, area) = drawn(100, 30, &p);
    assert!(rows.join("\n").contains("Buscar: ▏"), "the search line shows while it is typed\n{}", rows.join("\n"));
    assert_eq!(model_rows(&rows, area).len(), 3, "an empty search hides nothing");
    // Nothing left: the rows say so and Enter chooses nothing.
    assert!(p.set_filter(Some("gpt")));
    assert!(p.no_match());
    let (rows, _, area) = drawn(100, 30, &p);
    assert_only_inside(&rows, area);
    assert!(model_rows(&rows, area).is_empty() && rows.join("\n").contains("Sin coincidencias"), "{}", rows.join("\n"));
    assert_eq!(p.launch_enter(), None);
    assert!(drawn(100, 30, &p).0.join("\n").contains("Modelo de inicio"), "the choice stays open");
    // Without a search every row is back, the cursor where it was, and the search line is gone.
    assert!(p.set_filter(None));
    assert!(!p.no_match());
    let (rows, _, area) = drawn(100, 30, &p);
    assert_eq!(model_rows(&rows, area).len(), 3);
    assert!(!rows.join("\n").contains("Buscar:"), "{}", rows.join("\n"));
    // Upper case still matches, and the cursor jumps to the first row left when its own is hidden.
    assert!(p.set_filter(Some("SONNET")));
    let (rows, _, area) = drawn(100, 30, &p);
    assert_only_inside(&rows, area);
    assert_eq!(model_rows(&rows, area), [format!("{CURSOR}claude-sonnet-5-5")]);
    assert!(rows.join("\n").contains("Buscar: SONNET▏") && rows.join("\n").contains("1 de 3"), "{}", rows.join("\n"));
    // Enter launches the model that was left.
    assert_eq!(p.launch_enter(), Some(Launch { model: "claude-sonnet-5-5".into(), rest: None, program: None }));
    // Accents in the query match rows without them (and the other way round): «Sín perfil» finds «sin perfil».
    let mut g = Picker::for_launch(gentle_view(asked(None, None, None), None));
    assert!(g.set_filter(Some("Sín perfil")));
    let (rows, _, _) = drawn(100, 30, &g);
    assert!(rows.join("\n").contains("sin perfil") && !rows.join("\n").contains("opus-sonnet-deepseek · "), "{}", rows.join("\n"));
    assert_eq!(g.launch_enter(), None, "the profile step passes on the row that was left");
    assert_eq!(launch_rows(&g).len(), 3, "the next step opens without the search");
}

#[test]
fn the_search_and_the_filter_narrow_together() {
    let mut p = Picker::for_launch(catalog_view("claude", None, None));
    assert!(p.set_filter(Some("5-5")));
    assert_eq!(rows_left(&p), ["claude-sonnet-5-5", "claude-opus-5-5", "claude-haiku-5-5"]);
    // «opus» on: of those three, the one Opus.
    assert!(p.toggle_group(2));
    assert_eq!(rows_left(&p), ["claude-opus-5-5"]);
    assert_eq!(p.launch_model(), Some("claude-opus-5-5"));
    // A search nothing of that family matches: nothing is left, Enter chooses nothing, and the buttons stay to undo it.
    assert!(p.set_filter(Some("haiku")));
    assert!(p.no_match());
    assert_eq!(p.launch_enter(), None);
    let text = drawn(120, 40, &p).0.join("\n");
    assert!(text.contains("Sin coincidencias") && text.contains("[opus]"), "{text}");
    // The filter off: the search alone narrows again.
    assert!(p.toggle_group(2));
    assert_eq!(rows_left(&p), ["claude-haiku-5-5"]);
    assert_eq!(p.launch_enter(), Some(Launch { model: "claude-haiku-5-5".into(), rest: None, program: None }));
}

#[test]
fn moving_and_clicking_only_reach_the_rows_the_search_or_the_filter_left() {
    let mut p = Picker::for_launch(searchable_view());
    assert!(p.set_filter(Some("o")));  // sonnet and opus, not haiku
    assert_eq!(under_cursor(&p), "claude-opus-5-5  ★ para interfaz", "the recommended row stays under the cursor: it matches");
    p.step(Dir::Down);
    assert_eq!(under_cursor(&p), "claude-opus-5-5  ★ para interfaz", "the last row left: the cursor clamps instead of reaching a hidden one");
    p.step(Dir::Up);
    assert_eq!(under_cursor(&p), "claude-sonnet-5-5");
    assert!(!p.pick(2), "a hidden row cannot be clicked");
    let (rows, _, area) = drawn(100, 30, &p);
    let y = row_of(&rows, "claude-opus-5-5  ★ para interfaz") as u16;
    assert_eq!(row_at(&p, area, ratatui::layout::Position::new(area.x + 3, y)), Some(1), "a click maps to the row drawn there");
    // The same with a filter: Haiku alone is left, on the first line of rows.
    let mut p = Picker::for_launch(searchable_view());
    assert!(p.toggle_group(3));
    assert_eq!(under_cursor(&p), "claude-haiku-5-5");
    p.step(Dir::Up);
    assert_eq!(under_cursor(&p), "claude-haiku-5-5");
    assert!(!p.pick(0) && !p.pick(1), "a row the filter hides cannot be clicked");
    let (rows, _, area) = drawn(100, 30, &p);
    let y = row_of(&rows, "claude-haiku-5-5") as u16;
    assert_eq!(row_at(&p, area, ratatui::layout::Position::new(area.x + 3, y)), Some(2), "a click maps to the row drawn there");
    assert_eq!(row_at(&p, area, ratatui::layout::Position::new(area.x + 3, y + 1)), None, "past the last row left");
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
fn a_launch_choice_of_several_steps_says_its_path_in_one_line_and_its_reason_beside_the_recommended_row() {
    let mut p = Picker::for_launch(gentle_view(asked(None, None, None), None));
    let bold = |c: &ratatui::buffer::Cell| c.modifier.contains(Modifier::BOLD);
    // `above`: the lines over the rows. The profile step: its path, its buttons and a rule; the model step: its path and a rule.
    for (crumb, above, first, best, why) in [
        ("Gentle Shell › perfil", 3, "deepseek-only · ", "opus-sonnet-deepseek · claude-bridge/claude-opus-5-5 · medium  ★ para código", "para código"),
        ("Gentle Shell › opus-sonnet-deepseek › modelo", 2, "antigravity/gemini-4-neon", "claude-bridge/claude-opus-5-5  ★ recomendado", "recomendado"),
    ] {
        let (rows, _, area) = drawn(120, 30, &p);
        assert_only_inside(&rows, area);
        let top = usize::from(area.y) + 1;
        assert!(rows[top].contains(crumb), "{}", rows.join("\n"));
        assert!(rows[top + above - 1].contains("────") && row_of(&rows, first) == top + above, "{}", rows.join("\n"));
        // The agent stands out in its brand colour, what was chosen is bright, what this step chooses is muted.
        let agent = cell_of(&p, 120, 30, crumb, "Gentle Shell");
        assert!(agent.fg == theme::identity("gentle-shell").color && bold(&agent), "{agent:?}");
        let step = crumb.rsplit(" › ").next().unwrap();
        assert_eq!(cell_of(&p, 120, 30, crumb, step).fg, theme::MUTED);
        if crumb.contains("opus-sonnet") { assert_eq!(cell_of(&p, 120, 30, crumb, "opus-sonnet-deepseek").fg, theme::TEXT); }
        // The reason is on the recommended row, after its star, in the colour of what is recommended.
        assert!(rows.iter().any(|r| r.contains(best)), "{}", rows.join("\n"));
        let star = cell_of(&p, 120, 30, best, "★");
        assert!(star.fg == theme::EMERALD && bold(&star), "{star:?}");
        assert_eq!(cell_of(&p, 120, 30, best, why).fg, theme::EMERALD);
        p.launch_enter();
    }
    // A choice of one step has no path: its title says what it chooses, and the buttons are its first line.
    let one = Picker::for_launch(searchable_view());
    let (rows, _, area) = drawn(100, 30, &one);
    assert!(rows[usize::from(area.y) + 1].contains("Familia  [todas]") && !rows.join("\n").contains("Claude Code › "), "{}", rows.join("\n"));
}

#[test]
fn a_recommended_row_without_a_reason_only_says_that_it_is_recommended() {
    let mut view = searchable_view();
    view.brief = String::new();
    let p = Picker::for_launch(view);
    assert_eq!(under_cursor(&p), "claude-opus-5-5  ★ recomendado");
    assert_eq!(cell_of(&p, 100, 30, "claude-opus-5-5", "recomendado").fg, theme::EMERALD);
}

#[test]
fn a_reason_too_long_for_its_row_is_drawn_under_it_and_a_click_there_lands_on_that_row() {
    let mut view = searchable_view();
    view.brief = "para revisión de un diff · cuota baja en Claude, OpenAI".into();
    let p = Picker::for_launch(view);
    // Wide enough: the reason stays beside its row and the list keeps one line per row.
    let (rows, _, area) = drawn(180, 50, &p);
    assert_only_inside(&rows, area);
    assert!(rows.iter().any(|r| r.contains("claude-opus-5-5  ★ para revisión de un diff · cuota baja en Claude, OpenAI")), "{}", rows.join("\n"));
    assert_eq!(model_rows(&rows, area).len(), 3);
    // Narrow: the row keeps its name and the star and the reason take the line under it, never past the frame.
    let (rows, _, area) = drawn(80, 24, &p);
    assert_only_inside(&rows, area);
    let y = row_of(&rows, "claude-opus-5-5");
    assert!(!rows[y].contains('★') && rows[y + 1].contains("    ★ para revisión de un diff"), "{}", rows.join("\n"));
    assert!(rows[y + 2].contains("claude-haiku-5-5"), "the next row follows the reason\n{}", rows.join("\n"));
    assert_eq!(cell_of(&p, 80, 24, "    ★ para revisión de un diff", "★").fg, theme::EMERALD);
    assert_eq!(cell_of(&p, 80, 24, "    ★ para revisión de un diff", "para revisión").fg, theme::EMERALD);
    // Each row, and the line of the reason, map to their row: a click on the reason is a click on its row.
    let x = area.x + 3;
    for (line, row) in [(y - 1, 0), (y, 1), (y + 1, 1), (y + 2, 2)] {
        assert_eq!(row_at(&p, area, ratatui::layout::Position::new(x, line as u16)), Some(row), "screen row {line}\n{}", rows.join("\n"));
    }
    assert_eq!(row_at(&p, area, ratatui::layout::Position::new(x, y as u16 + 3)), None, "past the last row");
    // A search or a filter that hides the recommended row hides its reason with it.
    let mut hidden = p.clone();
    hidden.set_filter(Some("haiku"));
    let (rows, _, _) = drawn(80, 24, &hidden);
    assert!(!rows.join("\n").contains("para revisión"), "{}", rows.join("\n"));
    let mut hidden = p.clone();
    assert!(hidden.toggle_group(3));
    let (rows, _, _) = drawn(80, 24, &hidden);
    assert!(!rows.join("\n").contains("para revisión"), "{}", rows.join("\n"));
}

#[test]
fn in_a_list_that_scrolls_the_reason_stays_on_its_row_cut_at_the_edge() {
    // Thirteen models on a screen that shows fewer: the window keeps one line per row.
    let mut view = catalog_view("claude", None, Some("claude-opus-5-5"));
    view.brief = "para revisión de un diff con dos jueces de familias distintas · cuota baja en Claude, OpenAI".into();
    view.models.sort();
    let mut p = Picker::for_launch(crate::aether::LaunchSelection { program: "gentle-shell".into(), ..view });
    let (rows, _, area) = drawn(80, 12, &p);
    assert_only_inside(&rows, area);
    let listed = model_rows(&rows, area);
    assert!(listed.len() < p.len() && !rows.join("\n").contains("    ★ para revisión"), "{}", rows.join("\n"));
    assert!(listed.iter().any(|r| r.contains("claude-opus-5-5  ★ para revisión") && r.ends_with('…')), "{}", rows.join("\n"));
    p.step(Dir::Down);
    assert!(model_rows(&drawn(80, 12, &p).0, area).iter().any(|r| r.starts_with(CURSOR)));
}

#[test]
fn a_short_launch_picker_keeps_the_selected_row_on_screen() {
    let mut view = searchable_view();
    view.note = Some("El modelo «nope» no existe para Claude Code.".into());
    let mut p = Picker::for_launch(view);
    for query in [None, Some("opus")] {
        p.set_filter(query);
        let (rows, _, area) = drawn(80, 9, &p); // body 6, interior 4
        assert!(model_rows(&rows, area).iter().any(|r| r.starts_with(CURSOR) && r.contains("opus")), "query={query:?}\n{}", rows.join("\n"));
    }
    // With a filter on too: the lines above the rows give way, never the row under the cursor.
    assert!(p.toggle_group(2));
    let (rows, _, area) = drawn(80, 9, &p);
    assert_only_inside(&rows, area);
    assert!(model_rows(&rows, area).iter().any(|r| r.starts_with(CURSOR) && r.contains("opus")), "{}", rows.join("\n"));
}

// ---------- the effort of every other agent: chosen after its model when the catalogue confirms levels ----------

/// `catalog_view` with the efforts of each model, as the engine offers them, and the effort the request asked for.
fn effort_view(program: &str, asked: Option<&str>) -> crate::aether::LaunchSelection {
    let efforts = crate::terminal::launch_models::for_program(program).expect("a catalogue").into_iter()
        .map(|c| c.efforts.unwrap_or_default().into_iter().map(str::to_owned).collect()).collect();
    crate::aether::LaunchSelection { efforts, effort: asked.map(str::to_owned), ..catalog_view(program, None, None) }
}

#[test]
fn a_claude_or_codex_launch_choice_chooses_the_effort_after_the_model() {
    for (program, label, model, level) in [("claude", "Claude Code", "claude-opus-5-5", "high"), ("codex", "Codex", "gpt-6.2-astra", "high")] {
        let view = effort_view(program, None);
        let row = view.models.iter().position(|m| m == model).expect("the model is listed");
        let levels = view.efforts[row].clone();
        assert!(levels.iter().any(|l| l == level), "{program}: {levels:?}");
        let mut p = Picker::for_launch(view.clone());
        assert!(drawn(100, 30, &p).0.join("\n").contains(&format!("Modelo de inicio · {label} (1/2)")), "{program}");
        assert!(p.pick(row));
        // Enter keeps the model and opens its effort: nothing is chosen yet.
        assert_eq!(p.launch_enter(), None, "{program}");
        assert_eq!(p.launch_model(), Some(model), "{program}");
        assert!(drawn(100, 30, &p).0.join("\n").contains(&format!("Esfuerzo de inicio · {label} (2/2)")), "{program}");
        let mut expected = levels.clone();
        expected.push("por defecto".into());
        assert_eq!(row_names(&p), expected, "{program}: the catalogue's levels, then the model's default");
        // The cursor starts on the default row: Enter launches the model with no effort of its own.
        assert_eq!(p.clone().launch_enter(), Some(Launch { model: model.into(), rest: Some((String::new(), String::new())), program: None }), "{program}");
        assert!(p.pick(levels.iter().position(|l| l == level).unwrap()));
        assert_eq!(p.launch_enter(), Some(Launch { model: model.into(), rest: Some((level.into(), String::new())), program: None }), "{program}");
    }
}

#[test]
fn the_effort_the_request_asked_for_is_preselected_and_a_program_without_levels_still_chooses_the_model_alone() {
    let mut p = Picker::for_launch(effort_view("codex", Some("low")));
    let row = row_names(&p).iter().position(|m| m == "gpt-6.2-astra").unwrap();
    assert!(p.pick(row));
    assert_eq!(p.launch_enter(), None);
    assert_eq!(p.launch_enter(), Some(Launch { model: "gpt-6.2-astra".into(), rest: Some(("low".into(), String::new())), program: None }));
    // Antigravity carries its effort in the model id: the engine offers no levels apart, and one Enter launches as before.
    let view = catalog_view("agy", None, None);
    assert!(!view.chooses_effort());
    let mut p = Picker::for_launch(view.clone());
    assert_eq!(p.launch_enter(), Some(Launch { model: view.models[0].clone(), rest: None, program: None }));
}
