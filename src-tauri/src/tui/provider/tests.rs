use super::*;
use crate::tui::tree::CURSOR;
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
        assert!(text(&p, i).ends_with("○ Disponibilidad no comprobada. · sesión CLI"), "{}", text(&p, i));
        assert!(!text(&p, i).contains("deshabilitado"), "{}", text(&p, i));
    }
}

#[test]
fn deepseek_readiness_is_unchecked_and_never_claims_a_missing_key() {
    let p = Picker::default();
    for i in 0..p.rows().len() {
        assert!(!text(&p, i).contains("Sin clave"), "{}", text(&p, i));
    }
    assert!(text(&p, 3).ends_with("deepseek · ○ Disponibilidad no comprobada."), "{}", text(&p, 3));
    assert!(text(&p, 4).ends_with("agy · ○ Disponibilidad no comprobada."), "{}", text(&p, 4));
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
    assert!(drawn(80, 24, &p).0.join("\n").contains("Selección actual: no disponible en la terminal"));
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
            let mut p = Picker::for_local_launch(crate::aether::LaunchSelection {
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
                assert!(rows[row_of(&rows, "b/second")].contains("✓ solicitado") && text.contains("Enter lanza"));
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
        let row = |label: &str| &rows[row_of(&rows, &format!(" {label}  "))];
        assert!(["claude", "openai"].iter().all(|label| row(label).contains("sesión CLI")), "{screen}");
        // What an engine needs is always whole; on a small terminal the note on its billing gives way.
        let (billed, mark) = if w == 80 { ("cobro por", "✓") } else { ("cobro por clave API", "✓ actual") };
        assert!(row("anthropic-api").contains(billed) && row("anthropic-api").contains("Configura AETHER_ANTHROPIC_MODEL."), "{screen}");
        let current = row("openai-api");
        assert!(current.contains('❯') && current.contains(billed) && current.contains("● Disponible") && current.contains(mark), "{screen}");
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
    assert!(rows[row_of(&rows, " auto ")].contains('❯'), "{screen}");
}

#[test]
fn at_40x13_the_rows_and_the_whole_selection_copy_are_visible() {
    // 40x12 fitted the five CLI rows; the sixth (`opencode`) needs one more line for the whole copy.
    let (rows, _, area) = drawn(40, 13, &Picker::default());
    let screen = rows.join("\n");
    for label in ["auto", "claude", "openai", "deepseek", "agy", "opencode"] {
        assert!(screen.contains(label), "{screen}");
    }
    assert!(screen.contains("Selección actual: no disponible") && screen.contains("en la terminal"), "{screen}");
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
fn each_provider_wears_its_icon_and_its_name_in_the_colour_of_its_brand() {
    use ratatui::style::Color;
    let p = Picker::default();
    let (area, buf) = drawn_buf(80, 24, &p);
    let brand = [
        ("auto", theme::NEUTRAL),
        ("claude", Color::Rgb(244, 140, 95)),
        ("openai", Color::Rgb(66, 214, 166)),
        ("deepseek", Color::Rgb(77, 107, 254)),
        ("agy", Color::Rgb(187, 150, 255)),
    ];
    for (i, (label, color)) in brand.into_iter().enumerate() {
        let y = area.y + 2 + i as u16;
        let x = area.x + 1 + select::PAD as u16;
        assert_eq!((buf[(x, y)].symbol(), buf[(x, y)].fg), (theme::identity(label).icon, color), "{label}");
        let name: String = (x + 2..x + 2 + label.len() as u16).map(|x| buf[(x, y)].symbol()).collect();
        // «auto» stands for no agent: its name keeps the bright ink.
        assert_eq!((name.as_str(), buf[(x + 2, y)].fg), (label, if label == "auto" { theme::TEXT } else { color }));
    }
}

// ---------- every window about an agent wears its colour ----------

/// The colour of `agent` as the radar and every other block draw it.
fn own(agent: &str) -> ratatui::style::Color {
    theme::identity(agent).color
}

/// The border, the title and the cursor's mark of the window, at the size every launch choice fits whole.
fn accents(p: &Picker) -> [ratatui::style::Color; 3] {
    let (area, buf) = drawn_buf(140, 40, p);
    let mark = (area.y..area.bottom()).find(|&y| buf[(area.x + 2, y)].symbol() == "❯").expect("the cursor's row");
    [buf[(area.x, area.y)].fg, buf[(area.x + 2, area.y)].fg, buf[(area.x + 2, mark)].fg]
}

#[test]
fn a_launch_choice_wears_the_colour_of_the_agent_of_its_open_tab_on_every_step() {
    let mut p = Picker::for_local_launch(tabbed_view());
    for agent in ["claude", "gentle-shell", "codex"] {
        assert_eq!(accents(&p), [own(agent); 3], "{agent}");
        // The strip says each agent in its own colour, whichever tab is open.
        for (tab, label) in [("claude", "Claude Code"), ("gentle-shell", "Gentle Shell"), ("codex", "Codex")] {
            assert_eq!(cell_of(&p, 140, 40, "Claude Code ★", label).fg, own(tab), "{label} with {agent} open");
        }
        let mut steps = p.clone();
        for _ in 0..2 {
            if agent != "gentle-shell" { break; }
            assert_eq!(steps.launch_enter(), None);
            assert_eq!(accents(&steps), [own(agent); 3], "a later step of {agent}");
        }
        assert!(p.switch_tab(true));
    }
    // A program without a catalogue of its own wears its colour too, not Gentle Shell's.
    let opencode = crate::aether::LaunchSelection { id: "fixture".into(), program: "opencode".into(), models: vec!["deepseek/deepseek-v4-pro".into()], catalog_available: true, ..Default::default() };
    assert_eq!(accents(&Picker::for_local_launch(opencode)), [own("opencode"); 3]);
}

#[test]
fn every_model_wears_the_icon_of_its_agent_and_keeps_its_name_in_the_bright_ink() {
    let icon_of = |p: &Picker, name: &str| {
        let (_, buf) = drawn_buf(140, 40, p);
        let rows: Vec<String> = (0..40).map(|y| (0..140).map(|x| buf[(x, y)].symbol()).collect()).collect();
        let y = row_of(&rows, name);
        let x = rows[y][..rows[y].find(name).unwrap()].chars().count() as u16;
        (buf[(x - 2, y as u16)].symbol().to_owned(), buf[(x - 2, y as u16)].fg, buf[(x, y as u16)].fg)
    };
    let said = |agent: &str| (theme::identity(agent).icon.to_owned(), own(agent), theme::TEXT);
    // The models of `/model`, then the ones of a launch.
    assert_eq!(icon_of(&models_step("claude", None), "Claude Sonnet 5.5 "), said("claude"));
    assert_eq!(icon_of(&models_step("openai", None), "GPT-6.2-Sol "), said("codex"));
    assert_eq!(accents(&models_step("claude", None)), [own("claude"); 3]);
    let launch = Picker::for_local_launch(catalog_view("claude", None, None));
    assert_eq!(icon_of(&launch, "Claude Sonnet 5.5 "), said("claude"));
    // Gentle Shell runs the models of other providers: each wears the one it belongs to.
    let mut gentle = Picker::for_local_launch(tabbed_view());
    assert!(gentle.switch_tab(true));
    gentle.launch_enter();
    assert_eq!(cell_of(&gentle, 140, 40, "deepseek/deepseek-v4-pro", "◈").fg, own("deepseek"));
    assert_eq!(cell_of(&gentle, 140, 40, "claude-bridge/claude-opus-5-5", "✻").fg, own("claude"));
}

#[test]
fn the_families_of_an_agent_are_buttons_in_its_colour() {
    let mut p = Picker::for_local_launch(catalog_view("claude", None, None));
    let line = "Familia   todas ";
    let family = p.models.as_ref().unwrap().filter.as_ref().unwrap().groups[0].label.clone();
    assert_eq!(cell_of(&p, 140, 40, line, &format!(" {family} ")).fg, own("claude"));
    assert!(p.cycle_group(true));
    let on = cell_of(&p, 140, 40, line, &format!(" {family} "));
    assert_eq!((on.bg, on.fg), (own("claude"), theme::SURFACE));
    assert_eq!(cell_of(&p, 140, 40, line, "todas").fg, theme::MUTED, "«todas» is no family");
}

#[test]
fn the_effort_window_wears_the_colour_of_its_agent_and_so_do_its_meters() {
    for (engine, agent) in [("claude", "claude"), ("openai", "codex")] {
        let p = Picker::for_efforts(engine, "Esfuerzo".to_owned(), &["low", "medium", "high"], None, Some("medium")).unwrap();
        assert_eq!(accents(&p), [own(agent); 3], "{engine}");
        assert_eq!(cell_of(&p, 140, 40, "medium", "━").fg, own(agent), "{engine}");
    }
}

#[test]
fn a_command_s_choices_wear_the_colour_of_each_agent_and_a_list_about_none_stays_lavender() {
    use super::super::commands::choices::{choices, Data};
    let data = Data::default();
    let mut key = Picker::for_choices("key", "/key".into(), choices("key", &data).unwrap());
    let at = (0..key.len()).find(|&i| key.row_text(i).to_lowercase().contains("deepseek")).expect("a DeepSeek key");
    while key.at() != at { key.step(Dir::Down); }
    // The window mixes agents: its frame is nobody's, the cursor's mark is the colour of its row.
    assert_eq!(accents(&key), [theme::FOCUS, theme::FOCUS, own("deepseek")]);
    let theme_list = Picker::for_choices("theme", "/theme".into(), choices("theme", &data).unwrap());
    assert_eq!(accents(&theme_list), [theme::FOCUS, theme::FOCUS, theme::CYAN]);
}

#[test]
fn on_the_light_theme_the_colour_of_an_agent_is_deep_enough_to_read() {
    assert!(theme::preview_theme("claro"));
    for agent in ["claude", "codex", "openai", "agy", "deepseek", "opencode", "gentle-shell"] {
        let ink = select::brand(agent).1;
        for on in [theme::SURFACE, theme::SELECTED_BG, theme::PILL_BG] {
            let contrast = theme::contrast_under("claro", ink, on);
            assert!(contrast >= 4.5, "{agent} on {on:?}: {contrast}");
        }
    }
    assert!(theme::preview_theme("constelación"));
    assert_eq!(select::brand("claude").1, own("claude"), "every other theme draws the colour of the brand itself");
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
    assert_eq!(buf[(area.x + 1, area.y + 1)].bg, theme::SURFACE, "a free line before the rows");
    assert_eq!(buf[(area.x + 1, area.y + 2)].bg, theme::SELECTED_BG, "the cursor row has the active background");
    assert_eq!(buf[(area.x + 1, area.y + 3)].bg, theme::SURFACE);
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
    let y = area.y + 2;
    assert_eq!((buf[(area.x + 2, y)].symbol(), buf[(area.x + 2, y)].fg), ("❯", theme::CYAN));
    assert!(buf[(area.x + 2, y)].modifier.contains(Modifier::BOLD));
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
    let p = models_step("claude", Some("claude-opus-5-6"));
    assert_eq!(p.cursor_model(), Some(("claude", "claude-opus-5-6")));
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
fn a_model_known_not_to_see_images_is_marked_and_a_doubt_is_not() {
    use crate::assistant::discovery::{self, Found, Snapshot, Source};
    let found = |id: &str| Found { id: id.into(), display: None, efforts: None, default_effort: None };
    let vision = [("vendor/sees".to_owned(), true), ("vendor/blind".to_owned(), false)].into_iter().collect::<discovery::Sights>();
    let _guard = discovery::inject_snapshot(Source::OpenCode, Snapshot {
        list: Some(vec![found("vendor/sees"), found("vendor/blind"), found("vendor/unsaid")].into()), vision: vision.into(), ..Default::default()
    });
    let p = models_step("opencode", None);
    let marked: Vec<bool> = (0..p.len()).map(|i| text(&p, i).contains("(sin visión)")).collect();
    assert_eq!(marked, [false, true, false], "{:?}", (0..p.len()).map(|i| text(&p, i)).collect::<Vec<_>>());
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
    let Plan { inner, head, foot, cap, .. } = plan(&p, area);
    let (first, last) = (inner.y + head.len() as u16, inner.bottom() - foot.len() as u16 - 1);
    assert_eq!(usize::from(last - first) + 1, cap, "the rows fill what the words leave");
    assert_eq!(row_at(&p, area, ratatui::layout::Position::new(inner.x, last + 1)), None, "what is said under the rows is not a model");
    assert_eq!(row_at(&p, area, ratatui::layout::Position::new(inner.x, last)), Some(17), "the bottom selectable row is the last model");
    assert_eq!(row_at(&p, area, ratatui::layout::Position::new(inner.x, first)), Some(18 - cap));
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
fn a_list_longer_than_the_window_says_which_row_the_cursor_is_on_and_where_the_window_is() {
    let mut p = models_step("agy", None);
    for step in 0..18 {
        let (rows, _, area) = drawn(100, 12, &p);
        let on = shown(&rows, area, "agy");
        let (first, last) = (on[0], *on.last().unwrap());
        assert!(on.len() < 18 && on.len() == last - first + 1, "step {step}: only some rows fit\n{}", rows.join("\n"));
        let top = &rows[usize::from(area.y)];
        assert!(top.contains(&format!(" {}/18 ", step + 1)), "step {step}: {top}");
        // The thumb is beside the rows, at their top with the first window and at their bottom with the last one.
        let thumb: Vec<usize> = (0..rows.len()).filter(|y| rows[*y].contains('┃')).collect();
        let (from, to) = (row_of(&rows, models::models_for("agy")[first].name), row_of(&rows, models::models_for("agy")[last].name));
        assert!(!thumb.is_empty() && thumb.iter().all(|y| (from..=to).contains(y)), "step {step}\n{}", rows.join("\n"));
        assert_eq!((thumb[0] == from, *thumb.last().unwrap() == to), (first == 0, last == 17), "step {step}\n{}", rows.join("\n"));
        let bottom = border(&rows, area);
        assert!(bottom.contains("Enter guarda · Esc vuelve"), "the hint stays: {bottom}");
        p.step(Dir::Down);
    }
}

#[test]
fn nothing_is_counted_when_every_row_fits() {
    let mut p = models_step("agy", None);
    for _ in 0..18 {
        let (rows, _, area) = drawn(100, 40, &p);
        assert_eq!(shown(&rows, area, "agy").len(), 18);
        assert!(!rows.join("\n").contains('┃') && !rows[usize::from(area.y)].contains("/18"), "{}", rows.join("\n"));
        assert!(border(&rows, area).contains("Enter guarda · Esc vuelve"), "{}", border(&rows, area));
        p.step(Dir::Down);
    }
}

#[test]
fn a_line_under_the_models_says_the_efforts_of_the_one_under_the_cursor_and_agy_adds_nothing() {
    let efforts = |p: &Picker| {
        let (rows, _, area) = drawn(100, 30, p);
        assert!(border(&rows, area).contains("Enter guarda · Esc vuelve · / busca"), "{}", border(&rows, area));
        rows.iter().find(|r| r.contains("Esfuerzo  ")).map(|r| r.replace('│', " ").trim().to_owned())
    };
    let mut p = models_step("claude", None);
    assert_eq!(efforts(&p).as_deref(), Some("Esfuerzo  low · medium · high · xhigh · max"));
    for _ in 0..11 {
        p.step(Dir::Down);
    }
    assert_eq!(p.cursor_model(), Some(("claude", "claude-opus-4-6")));
    assert_eq!(efforts(&p).as_deref(), Some("Esfuerzo  low · medium · high · max"));
    assert_eq!(efforts(&models_step("deepseek", None)).as_deref(), Some("Esfuerzo  none · low · high · max"));
    assert_eq!(efforts(&models_step("agy", None)), None, "each AGY id already carries its level");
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
    assert!(border(&rows, area).contains(" Enter guarda · Esc vuelve "), "whole keys only: {}", border(&rows, area));
    assert!(rows[row_of(&rows, "Esfuerzo  low")].contains('…'), "{}", rows.join("\n"));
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
        ["  low", "  medium", "  high (predeterminado)", "❯ xhigh (actual)", "  max", "  default · vuelve al predeterminado del modelo"]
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
    assert!(bottom.contains("Enter guarda · Esc cierra") && !bottom.contains("vuelve"), "{bottom}");
    assert!(!rows.join("\n").contains('┃'), "every level fits");
    let (rows, _, area) = drawn(80, 7, &p);
    assert!(rows[usize::from(area.y)].contains(" 1/6 ") && rows.join("\n").contains('┃'), "{}", rows.join("\n"));
    for _ in 0..5 {
        p.step(Dir::Down);
    }
    let (rows, _, area) = drawn(80, 7, &p);
    let inside = rows[usize::from(area.y) + 1..usize::from(area.bottom()) - 1].join("\n");
    assert!(inside.contains("❯ default") && rows[usize::from(area.y)].contains(" 6/6 "), "{}", rows.join("\n"));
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

/// The rows of the open step as plain words (`row_text`), a model whose name the table knows by its id alone.
fn launch_rows(p: &Picker) -> Vec<String> {
    (0..p.len()).map(|i| by_id(p, i)).collect()
}

fn by_id(p: &Picker, i: usize) -> String {
    let text = p.row_text(i);
    match p.models.as_ref().map(|step| &step.rows[i]).filter(|row| row.display != row.name && !row.name.is_empty()) {
        Some(row) => text.replacen(&format!("{} · ", row.display), "", 1),
        None => text,
    }
}

/// The screen row where `needle` is drawn.
fn row_of(rows: &[String], needle: &str) -> usize {
    rows.iter().position(|r| r.contains(needle)).unwrap_or_else(|| panic!("{needle:?} not drawn:\n{}", rows.join("\n")))
}

fn chosen(model: &str, effort: &str, profile: &str) -> Option<Launch> {
    Some(Launch { model: model.into(), rest: Some((effort.into(), profile.into())), mode: None, program: None, location: Location::Local })
}

/// The rows `p` drew on the screen `rows`, in plain words and from the top: the lines a click takes for a row, each one
/// checked to say its name there and to have the cursor when it is the chosen one.
fn model_rows(p: &Picker, rows: &[String], area: Rect) -> Vec<String> {
    let mut out: Vec<usize> = Vec::new();
    for y in area.y + 1..area.bottom() - 1 {
        let Some(i) = row_at(p, area, ratatui::layout::Position::new(area.x + 3, y)).filter(|i| out.last() != Some(i)) else { continue };
        let line = &rows[usize::from(y)];
        let name: String = p.models.as_ref().map_or_else(|| p.rows[i].label, |step| step.rows[i].display.as_ref()).chars().take(3).collect();
        assert!(line.contains(&name) || line.contains('…'), "row {i} is not on line {y}\n{}", rows.join("\n"));
        assert_eq!(line.contains('❯'), i == p.at(), "{line}");
        out.push(i);
    }
    out.into_iter().map(|i| by_id(p, i)).collect()
}

/// The rows the open step draws on a screen tall enough for all of them, without the gutter: what its filter and its
/// search leave.
fn rows_left(p: &Picker) -> Vec<String> {
    let (rows, _, area) = drawn(120, 80, p);
    model_rows(p, &rows, area).iter().map(|r| r.trim_start_matches(CURSOR).trim().to_owned()).collect()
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

/// Whether the button that says `label` is the one that is on: lit on its own colour.
fn lit(p: &Picker, label: &str) -> bool {
    cell_of(p, 120, 80, &format!(" {label} "), label).bg != theme::SURFACE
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
        let mut p = Picker::for_local_launch(gentle_view(asked(Some("antigravity/gemini-4-neon"), None, None), None));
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
        assert!(text.contains("Perfil de inicio · Gentle Shell (1/3)") && text.contains("Enter sigue · Esc cancela · Tab filtra") && !text.contains("Enter lanza"), "{text}");
        // The steps, then the providers as buttons («todos» on, ★ on each one that holds the recommended profile), then the rows.
        assert!(row_of(&rows, "● Perfil › ○ Modelo › ○ Esfuerzo") < row_of(&rows, "Proveedor   todos   ★ Claude   ★ DeepSeek"), "{text}");
        assert!(row_of(&rows, "Proveedor   todos ") < row_of(&rows, "deepseek-only"), "the buttons are above the rows\n{text}");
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
        assert!(row_of(&rows, "✓ opus-sonnet-deepseek › ● Modelo › ○ Esfuerzo") < row_of(&rows, "antigravity/gemini-4-neon"), "{text}");
        assert_eq!(p.launch_model(), Some("antigravity/gemini-4-neon"));
        assert_eq!(p.launch_enter(), None);
        // Step 3, the effort: the levels of that model and «por defecto»; the recommended one is preselected.
        assert_eq!(launch_rows(&p), ["  low".to_owned(), format!("{CURSOR}medium  ★ recomendado"), "  high".to_owned(), "  por defecto · el del perfil: medium".to_owned()]);
        let (rows, _, area) = drawn(w, h, &p);
        assert_only_inside(&rows, area);
        let text = rows.join("\n");
        assert!(text.contains("Esfuerzo de inicio · Gentle Shell (3/3)") && text.contains("Enter lanza · Esc cancela") && !text.contains("Enter sigue"), "{text}");
        assert!(text.contains("✓ opus-sonnet-deepseek › ✓ antigravity/gemini-4-neon › ● Esfuerzo"), "{text}");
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
    let mut p = Picker::for_local_launch(gentle_view(asked(None, None, None), None));
    p.step(Dir::Up);
    assert_eq!(under_cursor(&p), "deepseek-only · deepseek/deepseek-v4-pro · high");
    assert_eq!(p.launch_enter(), None);
    assert_eq!(launch_rows(&p), [
        "  antigravity/gemini-4-neon".to_owned(),
        "  claude-bridge/claude-opus-5-5  ★ recomendado".to_owned(),
        format!("{CURSOR}deepseek/deepseek-v4-pro"),
    ], "the orchestrator of the profile just chosen is preselected");
    assert_eq!(p.launch_enter(), None);
    assert_eq!(launch_rows(&p), [format!("{CURSOR}high"), "  max".to_owned(), "  por defecto · el del perfil: high".to_owned()], "its thinking too; the recommended level is not one of this model's");
    assert_eq!(p.launch_enter(), chosen("deepseek/deepseek-v4-pro", "high", "deepseek-only"));

    // «sin perfil»: the recommended model and effort are preselected; «por defecto» leaves the effort to the model.
    let mut p = Picker::for_local_launch(gentle_view(asked(None, None, None), None));
    p.step(Dir::Down);
    assert_eq!(launch_rows(&p)[2], format!("{CURSOR}sin perfil"));
    assert_eq!(p.launch_enter(), None);
    assert_eq!(launch_rows(&p)[1], format!("{CURSOR}claude-bridge/claude-opus-5-5  ★ recomendado"));
    assert!(drawn(120, 30, &p).0.join("\n").contains("✓ sin perfil › ● Modelo › ○ Esfuerzo"));
    assert_eq!(p.launch_enter(), None);
    assert_eq!(launch_rows(&p)[1], format!("{CURSOR}medium  ★ recomendado"));
    p.pick(3);
    assert_eq!(launch_rows(&p)[3], format!("{CURSOR}por defecto"));
    assert_eq!(p.launch_enter(), chosen("claude-bridge/claude-opus-5-5", "", ""));

    // Everything asked: each step starts on what the request asked for, marked as such, whatever is recommended.
    let mut p = Picker::for_local_launch(gentle_view(asked(Some("deepseek/deepseek-v4-pro"), Some("max"), Some("deepseek-only")), None));
    assert_eq!(launch_rows(&p)[0], format!("{CURSOR}deepseek-only · deepseek/deepseek-v4-pro · high (solicitado)"));
    assert_eq!(launch_rows(&p)[1], "  opus-sonnet-deepseek · claude-bridge/claude-opus-5-5 · medium  ★ para código");
    assert_eq!(p.launch_enter(), None);
    assert_eq!(launch_rows(&p)[2], format!("{CURSOR}deepseek/deepseek-v4-pro (solicitado)"));
    assert_eq!(p.launch_enter(), None);
    assert_eq!(launch_rows(&p), ["  high".to_owned(), format!("{CURSOR}max (solicitado)"), "  por defecto · el del perfil: high".to_owned()]);
    assert_eq!(p.launch_enter(), chosen("deepseek/deepseek-v4-pro", "max", "deepseek-only"));

    // The recommended value that is also the one asked for carries both marks.
    let p = Picker::for_local_launch(gentle_view(asked(None, None, Some("opus-sonnet-deepseek")), None));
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
    let mut p = Picker::for_local_launch(gentle_view(asked(None, None, None), None));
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
    let mut p = Picker::for_local_launch(view);
    // No provider is on: every profile once, in its own order, the cursor on the recommended one.
    let all = ["astra-terra", "claude-codex", "gemini-mix  ★ para código", "local", "mystery-claude", "opus-fleet", "sin perfil"];
    assert_eq!(rows_left(&p), all);
    assert_eq!(under_cursor(&p), "gemini-mix  ★ para código");
    // The providers AETHER knows first, then any other one the profiles name, then the profiles that name none.
    assert_eq!(buttons(&p), ["Claude", "Codex", "Gemini (Antigravity)", "DeepSeek", "ollama", "sin proveedor identificado"]);
    // Tab turns each one on in turn: only the profiles that use it are left, and «sin perfil» always. The cursor
    // stays on its row while the filter leaves it, else it goes to the recommended profile, else to the first one left.
    for (chip, button, profiles, cursor) in [
        (1, "★ Claude", vec!["claude-codex", "gemini-mix  ★ para código", "opus-fleet"], "gemini-mix  ★ para código"),
        (2, "Codex", vec!["astra-terra", "claude-codex"], "astra-terra"),
        (3, "★ Gemini (Antigravity)", vec!["gemini-mix  ★ para código"], "gemini-mix  ★ para código"),
        (4, "DeepSeek", vec!["opus-fleet"], "opus-fleet"),
        (5, "ollama", vec!["local"], "local"),
        // A profile whose models say no provider is never filed under one because of its name.
        (6, "sin proveedor identificado", vec!["mystery-claude"], "mystery-claude"),
    ] {
        assert!(p.cycle_group(true), "{button}");
        assert_eq!(p.group_on(), Some(chip), "{button}");
        let expected: Vec<String> = profiles.iter().map(|p| (*p).to_owned()).chain(["sin perfil".to_owned()]).collect();
        assert_eq!(rows_left(&p), expected, "{button}");
        assert_eq!(under_cursor(&p), cursor, "{button}");
        let (rows, _, area) = drawn(100, 30, &p);
        assert_only_inside(&rows, area);
        let text = rows.join("\n");
        assert!(text.contains(" todos ") && text.contains("Perfil de inicio · Gentle Shell (1/3)"), "a filter is not a step\n{text}");
        assert!(lit(&p, button) && !lit(&p, "todos"), "{text}");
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
    let mut p = Picker::for_local_launch(profiles_view(&[("a", &["claude"]), ("b", &["deepseek"]), ("c", &[])], None));
    let bold = |c: &ratatui::buffer::Cell| c.modifier.contains(Modifier::BOLD);
    let line = "Proveedor   todos ";
    assert_eq!(cell_of(&p, 120, 30, line, "Proveedor").fg, theme::MUTED, "the word before the buttons is said in the muted ink");
    assert_eq!(cell_of(&p, 120, 30, line, "Claude").fg, theme::identity("claude").color);
    assert_eq!(cell_of(&p, 120, 30, line, "DeepSeek").fg, theme::identity("deepseek").color);
    assert_eq!(cell_of(&p, 120, 30, line, "sin proveedor").fg, theme::NEUTRAL);
    let all = cell_of(&p, 120, 30, line, " todos ");
    assert!(all.bg == theme::TEXT && all.fg == theme::SURFACE && bold(&all), "{all:?}");
    // On: lit on its own colour; «todos» goes back to the muted ink.
    assert!(p.cycle_group(true));
    let line = "Proveedor   todos   Claude ";
    let on = cell_of(&p, 120, 30, line, "Claude");
    assert!(on.bg == theme::identity("claude").color && on.fg == theme::SURFACE && bold(&on), "{on:?}");
    assert_eq!(cell_of(&p, 120, 30, line, "todos").fg, theme::MUTED);
    // The names of the profiles are said in the bright ink, as every row's.
    assert_eq!(cell_of(&p, 120, 30, "sin perfil", "sin perfil").fg, theme::TEXT);
}

#[test]
fn without_saved_profiles_there_is_no_provider_to_filter_by_and_the_steps_are_three() {
    let mut p = Picker::for_local_launch(profiles_view(&[], None));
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
    launch_rows(p).iter().map(|r| r.trim_start_matches(CURSOR).trim().split("  ★").next().unwrap_or_default().split(" (").next().unwrap_or_default().split(" · el del ").next().unwrap_or_default().to_owned()).collect()
}

fn family_of(program: &str, model: &str) -> Option<&'static str> {
    crate::assistant::models::family(crate::assistant::actions::launch::engine_for(program).unwrap(), model)
}

#[test]
fn without_choosing_a_family_every_model_is_listed_and_enter_launches_the_one_under_the_cursor() {
    for (program, recommended) in [("claude", "claude-opus-5-5"), ("codex", "gpt-6-astra"), ("agy", "gemini-4-neon-high")] {
        let view = catalog_view(program, None, Some(recommended));
        let mut p = Picker::for_local_launch(view.clone());
        // One step: the whole catalogue, in its own order, the cursor on the recommended model.
        assert_eq!(row_names(&p), view.models, "{program}");
        assert_eq!(p.group_on(), Some(0), "{program}: «todas» is on, no family was chosen");
        assert_eq!(p.launch_model(), Some(recommended), "{program}");
        assert_eq!(p.launch_enter(), Some(Launch { model: recommended.into(), rest: None, mode: None, program: None, location: Location::Local }), "{program}: one Enter launches");
        // And any other model is one move away, whatever its family.
        let mut p = Picker::for_local_launch(view.clone());
        for (row, model) in view.models.iter().enumerate() {
            p.pick(row);
            assert_eq!(p.launch_enter(), Some(Launch { model: model.clone(), rest: None, mode: None, program: None, location: Location::Local }), "{program} {model}");
        }
    }
}

#[test]
fn claude_codex_and_antigravity_list_their_catalogue_under_the_buttons_of_its_families() {
    let claude = Picker::for_local_launch(catalog_view("claude", None, None));
    assert_eq!(buttons(&claude), ["sonnet", "opus", "fable", "haiku"], "in the catalogue's order");
    assert_eq!(buttons(&Picker::for_local_launch(catalog_view("codex", None, None))), ["sol", "astra", "terra", "luna"]);
    // Antigravity: each model once, its levels inside; the Gemini 4 line is three of them.
    let agy = buttons(&Picker::for_local_launch(catalog_view("agy", None, None)));
    assert_eq!(agy, ["Gemini 4 Hydrogen", "Gemini 4 Neon", "Gemini 4 Carbon", "Orchestrator", "Claude Opus 5.5", "Claude Sonnet 5.5"]);
    for (w, h) in [(80, 24), (180, 50)] {
        let (rows, body, area) = drawn(w, h, &claude);
        assert!(area.x >= body.x && area.y >= body.y && area.right() <= body.right() && area.bottom() <= body.bottom());
        assert_only_inside(&rows, area);
        let text = rows.join("\n");
        // One step, titled by what it chooses; the family is not a step and nothing says one must be chosen.
        assert!(text.contains("Modelo de inicio · Claude Code") && !text.contains("Familia de inicio") && !text.contains("(1/2)"), "{text}");
        assert!(text.contains("Enter lanza · Esc cancela · Tab filtra") && !text.contains("Enter sigue"), "{text}");
        assert!(text.contains("Familia   todas   sonnet   opus   fable   haiku") && lit(&claude, "todas"), "«todas» first and on, then each family\n{text}");
        assert!(row_of(&rows, "Familia   todas ") < row_of(&rows, "claude-sonnet-5-5"), "the buttons are above the rows\n{text}");
        assert!(text.contains("claude-opus-5-5") && text.contains("claude-haiku-5-5") && !text.contains("no trae familias"), "{text}");
    }
    assert_eq!(claude.launch_model(), Some("claude-sonnet-5-5"), "nothing asked and nothing recommended: the first model");
    // A screen too narrow for the buttons in one line still keeps everything inside the frame, the cursor's row drawn.
    let (rows, body, area) = drawn(40, 14, &claude);
    assert!(area.right() <= body.right() && area.bottom() <= body.bottom());
    assert_only_inside(&rows, area);
    assert!(model_rows(&claude, &rows, area).iter().any(|r| r.starts_with(CURSOR)), "{}", rows.join("\n"));
}

#[test]
fn a_family_button_leaves_only_its_models_and_every_model_of_the_catalogue_is_under_exactly_one() {
    for program in ["claude", "codex", "agy"] {
        let view = catalog_view(program, None, None);
        let mut p = Picker::for_local_launch(view.clone());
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
            assert!(lit(&p, family) && !lit(&p, "todas") && text.contains("Enter lanza · Esc cancela"), "{text}");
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
    let mut p = Picker::for_local_launch(catalog_view("claude", None, Some("claude-opus-5-5")));
    assert_eq!(under_cursor(&p), "claude-opus-5-5  ★ recomendado");
    assert!(drawn(120, 40, &p).0.join("\n").contains("Familia   todas   sonnet   ★ opus   fable   haiku"));
    assert_eq!(p.launch_enter(), Some(Launch { model: "claude-opus-5-5".into(), rest: None, mode: None, program: None, location: Location::Local }));
    // A filter that leaves the cursor's row does not move it; ↓ then walks only what the filter left.
    p.step(Dir::Down);
    assert_eq!(under_cursor(&p), "claude-fable-5-2");
    assert!(p.toggle_group(3));
    assert_eq!(under_cursor(&p), "claude-fable-5-2");
    p.step(Dir::Down);
    assert_eq!(under_cursor(&p), "claude-fable-5-1", "Haiku, between the two, is not of this family");
    // What the request asked for wins the cursor; the recommendation stays marked.
    let mut p = Picker::for_local_launch(catalog_view("codex", Some("gpt-6.1-terra"), Some("gpt-6-astra")));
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
    assert_eq!(p.launch_enter(), Some(Launch { model: "gpt-6.1-terra".into(), rest: None, mode: None, program: None, location: Location::Local }));
    // The same button again turns the filter off: every model is back and the cursor stays.
    assert!(p.toggle_group(3));
    assert_eq!((p.group_on(), rows_left(&p).len()), (Some(0), p.len()));
    assert_eq!(under_cursor(&p), "gpt-6.1-terra (solicitado)");
}

#[test]
fn a_model_that_names_no_family_is_under_the_last_button_and_none_is_made_up() {
    let mut view = catalog_view("claude", None, None);
    view.models = vec!["claude-opus-5-5".into(), "claude-next-preview".into(), "claude-haiku-5-5".into()];
    let mut p = Picker::for_local_launch(view);
    assert_eq!(buttons(&p), ["opus", "haiku", "sin familia"]);
    assert_eq!(rows_left(&p), ["claude-opus-5-5", "claude-next-preview", "claude-haiku-5-5"], "listed where the catalogue lists it");
    assert!(p.toggle_group(3));
    assert_eq!(rows_left(&p), ["claude-next-preview"]);
    assert!(lit(&p, "sin familia"));
    assert_eq!(p.launch_enter(), Some(Launch { model: "claude-next-preview".into(), rest: None, mode: None, program: None, location: Location::Local }));
}

#[test]
fn why_the_request_s_choice_was_dropped_is_drawn_above_the_rows_of_a_launch_choice() {
    const NOTE: &str = "El modelo «nope» no existe para Claude Code.";
    // One step (Claude Code): the model the request asked for under the cursor, the note above the buttons and the rows.
    let mut p = Picker::for_local_launch(crate::aether::LaunchSelection {
        id: "fixture".into(), program: "claude".into(), models: vec!["claude-sonnet-5-5".into(), "claude-opus-5-5".into()],
        preferred: Some("claude-opus-5-5".into()), catalog_available: true, note: Some(NOTE.into()), ..Default::default()
    });
    assert_eq!(launch_rows(&p), ["  claude-sonnet-5-5".to_owned(), format!("{CURSOR}claude-opus-5-5 (solicitado)")]);
    let (rows, _, area) = drawn(100, 30, &p);
    assert_only_inside(&rows, area);
    assert!(rows.join("\n").contains("Modelo de inicio · Claude Code") && rows.join("\n").contains("Enter lanza · Esc cancela"), "{}", rows.join("\n"));
    assert!(row_of(&rows, "El modelo «nope» no existe") < row_of(&rows, "Familia   todas "), "{}", rows.join("\n"));
    assert!(row_of(&rows, "Familia   todas ") < row_of(&rows, "claude-sonnet-5-5"), "{}", rows.join("\n"));
    assert_eq!(p.launch_model(), Some("claude-opus-5-5"));
    assert_eq!(p.launch_enter(), Some(Launch { model: "claude-opus-5-5".into(), rest: None, mode: None, program: None, location: Location::Local }), "the model alone is chosen");
    // It is a launch choice: Esc cancels it and it never saves a provider.
    assert!(!p.back() && p.cursor_model().is_none() && !p.in_models());
    // Without a note only the buttons are above the first row, a free line at each side of them.
    let plain = Picker::for_local_launch(crate::aether::LaunchSelection {
        id: "fixture".into(), program: "claude".into(), models: vec!["claude-sonnet-5-5".into()], catalog_available: true, ..Default::default()
    });
    let (rows, _, area) = drawn(100, 30, &plain);
    assert!(rows[usize::from(area.y) + 2].contains("Familia   todas   sonnet"), "{}", rows.join("\n"));
    assert_eq!(row_of(&rows, "claude-sonnet-5-5"), usize::from(area.y) + 4, "{}", rows.join("\n"));
    // Gentle Shell: the note stays above every step.
    let mut p = Picker::for_local_launch(gentle_view(asked(None, None, None), Some("el perfil «nope» no existe en Gentle Shell")));
    for first in ["deepseek-only", "antigravity/gemini-4-neon", "low"] {
        let (rows, _, area) = drawn(100, 30, &p);
        assert_only_inside(&rows, area);
        assert!(row_of(&rows, "el perfil «nope» no existe en Gentle Shell") < row_of(&rows, first), "{}", rows.join("\n"));
        p.launch_enter();
    }
}

#[test]
fn a_launch_choice_marks_the_other_best_answers_with_their_place() {
    let view = crate::aether::LaunchSelection {
        id: "fixture".into(), program: "claude".into(), models: ["claude-opus-5-5", "claude-fable-5-2", "claude-sonnet-5-5"].map(str::to_owned).to_vec(),
        catalog_available: true, brief: "1.º para interfaz".into(), recommended: Some("claude-opus-5-5".into()),
        places: vec![("claude-opus-5-5".into(), 1), ("claude-fable-5-2".into(), 3)], ..Default::default()
    };
    let p = Picker::for_local_launch(view);
    assert_eq!(launch_rows(&p), [format!("{CURSOR}claude-opus-5-5  ★ 1.º para interfaz"), "  claude-fable-5-2 (3.º)".to_owned(), "  claude-sonnet-5-5".to_owned()]);
    let (rows, _, area) = drawn(100, 30, &p);
    assert_only_inside(&rows, area);
    assert_eq!(cell_of(&p, 100, 30, "claude-fable-5-2", "3.º").fg, theme::EMERALD);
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
    let p = Picker::for_local_launch(view(None));
    assert_eq!(launch_rows(&p), ["  claude-sonnet-5-5".to_owned(), format!("{CURSOR}claude-opus-5-5  ★ para interfaz")]);
    let (rows, _, area) = drawn(100, 30, &p);
    assert_only_inside(&rows, area);
    assert!(rows.join("\n").contains("Familia   todas   sonnet   ★ opus"), "{}", rows.join("\n"));
    assert!(!rows.join("\n").contains("Recomendación") && !rows.join("\n").contains("Agente:"), "{}", rows.join("\n"));
    // The star of the button and the reason of the row are in the colour of what is recommended; the button's name in its agent's.
    assert_eq!(cell_of(&p, 100, 30, "Familia   todas ", "★").fg, theme::EMERALD);
    assert_eq!(cell_of(&p, 100, 30, "Familia   todas ", "opus").fg, own("claude"));
    assert_eq!(cell_of(&p, 100, 30, "claude-opus-5-5", "★ para interfaz").fg, theme::EMERALD);
    // What the request asked for still wins the cursor; the recommendation stays marked.
    let p = Picker::for_local_launch(view(Some("claude-sonnet-5-5")));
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
    let p = Picker::for_local_launch(tabbed_view());
    for (w, h) in [(80, 24), (180, 50)] {
        let (rows, _, area) = drawn(w, h, &p);
        assert_only_inside(&rows, area);
        let text = rows.join("\n");
        let strip = row_of(&rows, "Claude Code ★");
        assert!(rows[strip].contains("Gentle Shell") && rows[strip].contains("Codex"), "every agent, ★ on the first\n{text}");
        assert!(strip < row_of(&rows, "Familia   todas "), "{text}");
        assert!(row_of(&rows, "Familia   todas ") < row_of(&rows, "claude-sonnet-5-5"), "the buttons are above the rows\n{text}");
        // The open one is on the pill colour with the heavy part of the rule under it, as wide as the tab.
        assert_eq!(cell_of(&p, w, h, "Claude Code ★", "Claude Code").bg, theme::PILL_BG);
        assert_eq!(cell_of(&p, w, h, "Claude Code ★", "Gentle Shell").bg, theme::SURFACE);
        assert_eq!(rows[strip + 1].matches('━').count(), " ✻ Claude Code ★ ".chars().count(), "{text}");
        assert_eq!(cell_of(&p, w, h, "━", "━").fg, theme::identity("claude").color);
        assert!(text.contains("←/→ agente · Enter lanza · Esc cancela · Tab filtra"), "{text}");
    }
    assert_eq!(launch_rows(&p), [format!("{CURSOR}claude-sonnet-5-5"), "  claude-opus-5-5".to_owned()]);
}

/// 2026-12-01: «cada agente que se cree, debería tener un apartado para permitirte ver PARA QUÉ es ese agente». The
/// launch choice says it on its first lines, above the agent tabs, on every tab.
#[test]
fn a_launch_choice_says_what_its_agent_is_for_above_its_tabs_on_every_tab() {
    let purpose = "Arreglar cómo responde AETHER cuando le pides crear dos agentes a la vez y que cada uno reciba su tarea";
    let mut p = Picker::for_local_launch(crate::aether::LaunchSelection { task: purpose.into(), ..tabbed_view() });
    for _ in 0..3 {
        for (w, h) in [(80, 24), (180, 50)] {
            let (rows, _, area) = drawn(w, h, &p);
            assert_only_inside(&rows, area);
            let text = rows.join("\n");
            let top = usize::from(area.y) + 2;
            assert!(rows[top].contains("Para qué: Arreglar cómo responde AETHER"), "{text}");
            assert!(text.replace('│', " ").split_whitespace().collect::<Vec<_>>().join(" ").contains("cada uno reciba su tarea"), "the whole purpose, wrapped\n{text}");
            let strip = rows.iter().position(|r| r.contains("Claude Code") && r.contains("Codex")).unwrap();
            assert!(row_of(&rows, "Para qué:") < strip, "{text}");
            let label = cell_of(&p, w, h, "Para qué:", "Para qué");
            assert!(label.fg == own(p.launch_program().unwrap()) && label.modifier.contains(Modifier::BOLD), "{label:?}");
            assert_eq!(label.bg, theme::USER_BG);
        }
        assert!(p.switch_tab(true));
    }
    // With nothing to say, nothing is drawn for it.
    let (rows, _, _) = drawn(100, 30, &Picker::for_local_launch(tabbed_view()));
    assert!(!rows.join("\n").contains("Para qué"));
}

/// 2026-12-02: «la sección «para qué» se corta de forma abrupta porque el mensaje suele ser mucho más largo». A long
/// purpose is drawn whole when the modal has room for it; one cut (too many lines, or a short screen) ends in «…» on its
/// last line drawn, and the rows keep their room.
#[test]
fn a_long_purpose_is_drawn_whole_when_it_fits_and_ends_in_an_ellipsis_when_it_is_cut() {
    let purpose = (1..=80).map(|n| format!("paso{n}")).collect::<Vec<_>>().join(" ");
    let p = Picker::for_local_launch(crate::aether::LaunchSelection { task: purpose.clone(), ..tabbed_view() });
    let purpose_rows = |rows: &[String], area: Rect| {
        let strip = rows.iter().position(|r| r.contains("Claude Code") && r.contains("Codex")).unwrap();
        rows[usize::from(area.y) + 1..strip].iter().map(|r| r.replace('│', " ").trim().to_owned()).filter(|r| !r.is_empty()).collect::<Vec<_>>()
    };
    for (w, h) in [(180, 50), (80, 24)] {
        let (rows, _, area) = drawn(w, h, &p);
        assert_only_inside(&rows, area);
        let drawn_purpose = purpose_rows(&rows, area);
        assert_eq!(drawn_purpose.join(" "), format!("Para qué: {purpose}"), "the whole purpose\n{}", rows.join("\n"));
    }
    // Cut by a short screen, or by more lines than a choice gives it.
    let longer = (1..=160).map(|n| format!("paso{n}")).collect::<Vec<_>>().join(" ");
    let q = Picker::for_local_launch(crate::aether::LaunchSelection { task: longer, ..tabbed_view() });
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

// ---------- what one Enter settles: where the agent works, what goes with it and the risks it authorizes ----------

const RISKS: [&str; 2] = ["envía o descarga cosas por la red", "borra archivos"];

/// `tabbed_view` for a mission with something of everything that launching settles, and these risks.
fn settled_view(danger: &[&str]) -> crate::aether::LaunchSelection {
    let queued = |text: &str, follows: Option<&str>| crate::aether::QueuedLaunch { text: text.into(), follows: follows.map(str::to_owned) };
    crate::aether::LaunchSelection {
        task: "Mejorar el menú".into(),
        facts: crate::aether::LaunchFacts {
            place: "rama y carpeta propias (aether/menu-1a2b3c) desde dc986e9 de C:/proyectos/app; tus cambios sin commitear no entran".into(),
            also: vec!["comparte con el agente 1 imagen de este chat".into(), "recuerdo esta carpeta para no volver a preguntar por ella".into()],
            queued: vec![
                queued("«buscador» · Codex con modelo gpt-6.2-astra · en proyectos/app: mejora el buscador", None),
                queued("«iconos» · Claude Code con lo que elijas aquí · en proyectos/app: ordena los iconos", Some("claude")),
            ],
            danger: danger.iter().map(|risk| (*risk).to_owned()).collect(),
            asks: false,
        },
        ..tabbed_view()
    }
}

/// What the rows of a frame say, whatever line each word is on.
fn words(rows: &[String]) -> String {
    rows.join(" ").replace('│', " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 2026-12-26: the screen is the whole confirmation of a launch, so it says what the card of the chat used to say.
#[test]
fn a_launch_choice_says_above_its_tabs_everything_its_enter_settles() {
    for (w, h) in [(100, 30), (180, 50)] {
        let mut p = Picker::for_local_launch(settled_view(&[]));
        let (rows, _, area) = drawn(w, h, &p);
        assert_only_inside(&rows, area);
        let text = rows.join("\n");
        let said = ["Para qué: Mejorar el menú", "Dónde: rama y carpeta propias (aether/menu-1a2b3c) desde dc986e9",
            "Además: comparte con el agente 1 imagen de este chat · recuerdo", "También lanza: «buscador» · Codex con modelo gpt-6.2-astra",
            "También lanza: «iconos» · Claude Code con lo que elijas aquí", "Claude Code ★", "Familia   todas "].map(|line| row_of(&rows, line));
        assert!(said.windows(2).all(|pair| pair[0] < pair[1]), "{said:?}\n{text}");
        assert!(!text.contains("Riesgo:"), "{text}");
        assert_eq!(model_rows(&p, &rows, area).len(), 2, "a click still lands on the rows under all of it\n{text}");
        assert_eq!(cell_of(&p, w, h, "Dónde: ", "Dónde").fg, theme::MUTED, "what the agent is for is read first");
        // A queued launch with no model of its own starts with what is chosen here, so only on the tab of its agent.
        for (agent, starts) in [("gentle-shell", false), ("codex", false), ("claude", true)] {
            assert!(p.switch_tab(true));
            assert_eq!(p.launch_program(), Some(agent));
            let text = drawn(w, h, &p).0.join("\n");
            assert!(text.contains("Dónde: ") && text.contains("Además: ") && text.contains("«buscador»"), "{agent}\n{text}");
            assert_eq!(text.contains("«iconos»"), starts, "{agent}\n{text}");
        }
    }
    // Without tabs it is said for the only agent there is.
    for (program, starts) in [("claude", true), ("opencode", false)] {
        let p = Picker::for_local_launch(crate::aether::LaunchSelection { program: program.into(), tabs: Vec::new(), ..settled_view(&[]) });
        let text = drawn(100, 30, &p).0.join("\n");
        assert!(text.contains("«buscador»") && text.contains("«iconos»") == starts, "{program}\n{text}");
    }
}

#[test]
fn the_risks_of_a_task_are_said_whole_on_every_step_and_tab_and_enter_says_that_it_authorizes_them() {
    for (w, h) in [(80, 24), (180, 50)] {
        let mut p = Picker::for_local_launch(settled_view(&RISKS));
        assert_eq!(p.launch_accepts(), None, "nothing is authorized before it was on the screen");
        for _ in 0..3 {
            loop {
                let (rows, _, area) = drawn(w, h, &p);
                assert_only_inside(&rows, area);
                let text = rows.join("\n");
                assert!(words(&rows).contains("Riesgo: el encargo envía o descarga cosas por la red; borra archivos"), "{text}");
                assert!(p.launch_accepts().is_some_and(|risks| risks == RISKS), "{text}");
                let risk = cell_of(&p, w, h, "Riesgo:", "Riesgo");
                assert!(risk.fg == theme::RUBY && risk.modifier.contains(Modifier::BOLD), "{risk:?}");
                assert_eq!(risk.bg, theme::tint(theme::RUBY));
                let last = p.clone().launch_enter().is_some();
                assert_eq!(text.contains("Enter autoriza y lanza · Esc cancela"), last, "{text}");
                assert_eq!(text.contains("Enter sigue · Esc cancela"), !last, "{text}");
                if last { break; }
                p.launch_enter();
            }
            assert!(p.switch_tab(true));
        }
    }
}

#[test]
fn a_short_screen_gives_up_everything_else_before_a_risk_and_authorizes_none_unless_it_says_it_all() {
    let p = Picker::for_local_launch(settled_view(&RISKS));
    for h in [13, 11, 9] {
        let (rows, _, area) = drawn(80, h, &p);
        assert_only_inside(&rows, area);
        let text = rows.join("\n");
        assert!(words(&rows).contains("Riesgo: el encargo envía o descarga cosas por la red; borra archivos"), "{text}");
        assert!(model_rows(&p, &rows, area).iter().any(|r| r.starts_with(CURSOR)), "the row under the cursor stays\n{text}");
        // The agents that also start were left out: this Enter launches none of them, and the chat asks.
        assert!(!text.contains("«iconos»"), "{text}");
        assert!(p.launch_accepts().is_none() && text.contains("Enter sigue · Esc cancela") && !text.contains("autoriza"), "{text}");
    }
    // More risks than the screen has lines: what could not be read is not authorized either.
    let many: Vec<String> = (1..=12).map(|n| format!("hace algo peligroso número {n}")).collect();
    let p = Picker::for_local_launch(settled_view(&many.iter().map(String::as_str).collect::<Vec<_>>()));
    let (rows, _, area) = drawn(80, 9, &p);
    assert_only_inside(&rows, area);
    let text = rows.join("\n");
    assert!(p.launch_accepts().is_none() && text.contains("Enter sigue · Esc cancela") && !text.contains("autoriza"), "{text}");
    assert!(model_rows(&p, &rows, area).iter().any(|r| r.starts_with(CURSOR)), "{text}");
    // The same choice on a taller screen says it all.
    let text = drawn(80, 40, &p).0.join("\n");
    assert!(p.launch_accepts().is_some_and(|risks| risks == many) && text.contains("Enter autoriza y lanza · Esc cancela"), "{text}");
}

/// Enter starts every launch of the message: on any screen it does so only when each of them, and all that goes with them,
/// can be read on it.
#[test]
fn enter_launches_only_what_the_screen_had_room_to_say() {
    let queued = |n: usize| crate::aether::QueuedLaunch { text: format!("«tarea{n}» · Codex"), follows: None };
    let view = crate::aether::LaunchSelection {
        task: "Mejorar el menú".into(),
        facts: crate::aether::LaunchFacts {
            place: "C:/proyectos/app".into(), also: vec!["comparte con el agente 1 imagen de este chat".into()], queued: (1..=4).map(queued).collect(),
            ..Default::default()
        },
        ..tabbed_view()
    };
    let p = Picker::for_local_launch(view);
    let mut launched = Vec::new();
    for h in 8..=40 {
        let (rows, _, area) = drawn(80, h, &p);
        assert_only_inside(&rows, area);
        let text = rows.join("\n");
        let said = ["Para qué: Mejorar el menú", "Dónde: C:/proyectos/app", "Además: comparte", "«tarea1»", "«tarea2»", "«tarea3»", "«tarea4»"];
        let all = said.iter().all(|part| text.contains(part));
        assert_eq!(p.launch_accepts().is_some(), all, "{h}\n{text}");
        assert_eq!((text.contains("Enter lanza · Esc cancela"), text.contains("Enter sigue · Esc cancela")), (all, !all), "{h}\n{text}");
        launched.push(all);
    }
    assert!(!launched[0] && *launched.last().unwrap(), "{launched:?}");
    assert!(launched.windows(2).all(|pair| pair[0] <= pair[1]), "a taller screen says at least as much: {launched:?}");
}

/// What goes with the agent is several things in one text: none of them falls behind the «…» of a narrow screen.
#[test]
fn everything_that_goes_with_the_agent_is_said_whole_on_a_narrow_screen() {
    let also = ["comparte con el agente 12 imágenes de este chat", "recuerdo esta carpeta para no volver a preguntar por ella", "el encargo incluye el historial de este chat"];
    let facts = crate::aether::LaunchFacts { also: also.map(str::to_owned).to_vec(), ..Default::default() };
    let p = Picker::for_local_launch(crate::aether::LaunchSelection { facts, ..tabbed_view() });
    let (rows, _, area) = drawn(80, 30, &p);
    assert_only_inside(&rows, area);
    assert!(words(&rows).contains(&format!("Además: {}", also.join(" · "))), "{}", rows.join("\n"));
}

#[test]
fn enter_says_that_it_launches_only_where_it_does() {
    // Claude Code with efforts: Enter on a model opens them, and on a model without any it launches.
    let mut view = effort_view("claude", None);
    view.efforts[1].clear();
    let hint = |p: &Picker| {
        let text = drawn(120, 40, p).0.join("\n");
        ["Enter sigue", "Enter lanza", "Enter autoriza y lanza"].into_iter().filter(|hint| text.contains(&format!("{hint} · Esc cancela"))).collect::<Vec<_>>()
    };
    for (risks, last) in [(Vec::new(), "Enter lanza"), (RISKS.to_vec(), "Enter autoriza y lanza")] {
        let view = crate::aether::LaunchSelection { facts: settled_view(&risks).facts, ..view.clone() };
        let mut p = Picker::for_local_launch(view.clone());
        assert!(p.pick(1));
        assert_eq!(hint(&p), [last]);
        assert!(p.clone().launch_enter().is_some());
        assert!(p.pick(0));
        assert_eq!(hint(&p), ["Enter sigue"]);
        assert_eq!(p.launch_enter(), None);
        assert_eq!(hint(&p), [last], "the effort is the last step");
        // One that leaves a decision for the chat never says that it launches.
        let asks = crate::aether::LaunchFacts { asks: true, ..view.facts.clone() };
        let mut p = Picker::for_local_launch(crate::aether::LaunchSelection { facts: asks, ..view });
        assert!(p.pick(1));
        assert_eq!(hint(&p), ["Enter sigue"]);
    }
}

/// The choice opens when the model asks for it, whatever the user is doing: one who is writing the next message must not
/// move it, close it or launch with the keys that were for the chat.
#[test]
fn a_launch_choice_that_opens_while_the_user_types_takes_no_key_until_they_stop() {
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    let mut p = Picker::for_local_launch(tabbed_view());
    assert!(p.takes_key(true, start) && p.takes_key(false, start), "one that did not open by itself takes every key");
    p.settle(start);
    // In the middle of a message: each letter counts the time again, and the Enter that sends it launches nothing.
    for ms in [100, 500, 900, 1300] { assert!(!p.takes_key(true, at(ms)), "{ms}"); }
    assert!(!p.takes_key(false, at(1700)) && !p.takes_key(false, at(1799)));
    // They stopped: from then on every key is the choice's, letters included.
    assert!(p.takes_key(false, at(1800)) && p.takes_key(true, at(1801)) && p.takes_key(false, at(1802)));
    // Nobody was typing: half a second after it opened. Another tab is still the same choice.
    let mut p = Picker::for_local_launch(tabbed_view());
    p.settle(start);
    assert!(!p.takes_key(false, at(499)) && p.switch_tab(true) && !p.takes_key(false, at(499)) && p.takes_key(false, at(500)));
}

#[test]
fn left_and_right_switch_the_agent_that_launches_and_each_tab_shows_its_own_choice() {
    let mut p = Picker::for_local_launch(tabbed_view());
    assert_eq!(p.launch_program(), Some("claude"));
    // → Gentle Shell: its own three steps, from the profile, with its path and its providers above them.
    assert!(p.switch_tab(true));
    assert_eq!(p.launch_program(), Some("gentle-shell"));
    let (rows, _, area) = drawn(100, 30, &p);
    assert_only_inside(&rows, area);
    let text = rows.join("\n");
    assert!(text.contains("Perfil de inicio · Gentle Shell (1/3)"), "{text}");
    assert_eq!(cell_of(&p, 100, 30, "Claude Code ★", "Gentle Shell").bg, theme::PILL_BG);
    assert!(row_of(&rows, "Claude Code ★") < row_of(&rows, "● Perfil › ○ Modelo"), "{text}");
    assert!(row_of(&rows, "● Perfil › ○ Modelo") < row_of(&rows, "Proveedor   todos "), "{text}");
    assert!(row_of(&rows, "Proveedor   todos ") < row_of(&rows, "opus-sonnet-deepseek"), "{text}");
    assert!(text.contains("←/→ agente · Enter sigue · Esc cancela"), "{text}");
    // Its steps keep their path, and Enter on the last one launches Gentle Shell.
    assert_eq!(p.launch_enter(), None);
    let (rows, _, _) = drawn(100, 30, &p);
    assert!(rows.join("\n").contains("✓ opus-sonnet-deepseek › ● Modelo › ○ Esfuerzo"), "{}", rows.join("\n"));
    assert_eq!(p.launch_enter(), None);
    let chosen = p.launch_enter().expect("the effort step chooses");
    assert_eq!(chosen.program.as_deref(), Some("gentle-shell"));
    assert_eq!(chosen.model, "claude-bridge/claude-opus-5-5");
    // ← twice from Gentle Shell wraps to Codex; what was filtered or picked on a tab left is not kept.
    let mut p = Picker::for_local_launch(tabbed_view());
    p.switch_tab(true);
    assert!(p.cycle_group(true));
    p.launch_enter();
    assert!(p.switch_tab(false) && p.switch_tab(false));
    assert_eq!(p.launch_program(), Some("codex"));
    assert_eq!(launch_rows(&p), [format!("{CURSOR}gpt-6.2-astra")]);
    assert_eq!(p.group_on(), Some(0));
    let (rows, _, _) = drawn(100, 30, &p);
    assert!(rows.join("\n").contains("Modelo de inicio · Codex") && rows.join("\n").contains("Familia   todas   astra"), "{}", rows.join("\n"));
    assert_eq!(p.launch_enter(), Some(Launch { model: "gpt-6.2-astra".into(), rest: None, mode: None, program: Some("codex".into()), location: Location::Local }));
    assert!(p.switch_tab(true));
    assert_eq!(p.launch_program(), Some("claude"), "→ from the last tab wraps to the first");
}

#[test]
fn launch_location_is_an_explicit_first_choice_and_vm_follows_the_same_model_and_effort_steps_as_local() {
    let mut view = tabbed_view();
    view.cloud_available = true;
    for tab in &mut view.tabs { tab.cloud_available = true; }
    let mut local = Picker::for_launch(view.clone());
    let (rows, _, area) = drawn(100, 30, &local);
    assert_only_inside(&rows, area);
    let screen = rows.join("\n");
    assert!(screen.contains("Lugar de inicio") && screen.contains("Este PC") && screen.contains("Máquina virtual"), "{screen}");
    assert_eq!(local.launch_accepts(), None, "the location choice alone cannot authorize the task");
    assert!(!local.cloud_launch_shown());

    let mut switched_location = Picker::for_launch(view.clone());
    assert!(switched_location.switch_tab(true));
    let switched = drawn(100, 30, &switched_location).0.join("\n");
    assert!(switched.contains("Lugar de inicio") && switched.contains("Este PC") && switched.contains("Máquina virtual"), "{switched}");

    assert_eq!(local.launch_enter().map(|launch| launch.location), None, "Este PC remains the default and proceeds to the existing model step");
    assert!(drawn(100, 30, &local).0.join("\n").contains("Modelo de inicio"));

    // Máquina virtual enters the exact same model/effort/profile selection flow as Este PC.
    let mut vm = Picker::for_launch(view.clone());
    vm.step(Dir::Down);
    assert!(drawn(100, 30, &vm).0.join("\n").contains("Enter elige el modelo · Esc cancela"));
    assert_eq!(vm.launch_enter(), None, "selecting Máquina virtual immediately moves to the model step with zero blocking I/O");
    assert_eq!(vm.chosen_location(), Location::VirtualMachine);
    assert!(!vm.cloud_launch_shown(), "the model step has not been drawn yet");
    let vm_model_screen = drawn(100, 30, &vm).0.join("\n");
    assert!(vm_model_screen.contains("Modelo de inicio · Claude Code"), "{vm_model_screen}");
    assert!(vm_model_screen.contains("en la máquina virtual, desde tu último commit"), "{vm_model_screen}");
    assert!(vm_model_screen.contains("Enter lanza · Esc cancela"), "{vm_model_screen}");
    assert!(vm.cloud_launch_shown());
    assert_eq!(vm.launch_accepts(), None, "a VM choice never authorizes a local launch");
    let launched = vm.launch_enter().expect("final step returns the selected model with VirtualMachine location");
    assert_eq!(launched.location, Location::VirtualMachine);
    assert_eq!(launched.model, "claude-sonnet-5-5");
    assert_eq!(launched.program.as_deref(), Some("claude"));

    // Switching agents after choosing Máquina virtual preserves VirtualMachine and walks Gentle Shell's 3 steps.
    let mut vm_gentle = Picker::for_launch(view);
    vm_gentle.step(Dir::Down);
    assert_eq!(vm_gentle.launch_enter(), None);
    assert!(vm_gentle.switch_tab(true));
    assert_eq!(vm_gentle.launch_program(), Some("gentle-shell"));
    assert_eq!(vm_gentle.chosen_location(), Location::VirtualMachine);
    assert!(drawn(100, 30, &vm_gentle).0.join("\n").contains("Perfil de inicio · Gentle Shell (1/3)"));
    assert_eq!(vm_gentle.launch_enter(), None);
    assert_eq!(vm_gentle.launch_enter(), None);
    let gentle_launched = vm_gentle.launch_enter().expect("Gentle Shell finishes on the effort step");
    assert_eq!(gentle_launched.location, Location::VirtualMachine);
    assert_eq!(gentle_launched.program.as_deref(), Some("gentle-shell"));
    assert_eq!(gentle_launched.model, "claude-bridge/claude-opus-5-5");

    // Effort-capable programs (Claude/Codex) also walk both Model -> Effort for the VM identically to local.
    let mut effort_vm_view = effort_view("codex", None);
    effort_vm_view.cloud_available = true;
    let mut vm_effort = Picker::for_launch(effort_vm_view);
    vm_effort.step(Dir::Down);
    assert_eq!(vm_effort.launch_enter(), None);
    let model = drawn(100, 30, &vm_effort).0.join("\n");
    assert!(model.contains("Modelo de inicio · Codex (1/2)") && model.contains("Enter sigue"), "{model}");
    assert_eq!(vm_effort.launch_enter(), None);
    let effort = drawn(100, 30, &vm_effort).0.join("\n");
    assert!(effort.contains("Esfuerzo de inicio · Codex (2/2)") && effort.contains("Enter lanza"), "{effort}");
    let codex_launched = vm_effort.launch_enter().expect("Codex effort step completes VM launch");
    assert_eq!(codex_launched.location, Location::VirtualMachine);
    assert!(codex_launched.rest.is_some());
}

#[test]
fn vm_only_profiles_are_offered_after_location_without_adding_them_to_local_tabs_or_requiring_a_pc_catalog() {
    let mut view = crate::aether::LaunchSelection {
        id: "vm-only-agents".into(), program: "claude".into(), cloud_available: true,
        models: vec!["claude-opus-5-5".into()], catalog_available: true,
        tabs: vec![crate::aether::LaunchSelection { program: "claude".into(), ..Default::default() }],
        cloud_tabs: ["codex", "claude", "agy", "opencode", "gentle-shell"].into_iter().map(|program| crate::aether::LaunchSelection {
            id: "vm-only-agents".into(), program: program.into(), cloud_available: true, cloud_default: true,
            catalog_available: false, ..Default::default()
        }).collect(),
        ..Default::default()
    };
    assert_eq!(view.tabs.iter().map(|tab| tab.program.as_str()).collect::<Vec<_>>(), ["claude"]);
    let mut picker = Picker::for_launch(view.clone());
    picker.step(Dir::Down);
    assert_eq!(picker.launch_enter(), None);
    assert_eq!(picker.chosen_location(), Location::VirtualMachine);
    assert_eq!(picker.launch_program(), Some("claude"));
    let screen = drawn(100, 30, &picker).0.join("\n");
    assert!(screen.contains("Usar configuración de la VM") && screen.contains("Enter lanza"), "{screen}");
    assert!(picker.cloud_launch_shown());
    assert_eq!(picker.launch_enter(), Some(Launch { model: String::new(), rest: None, mode: None, program: Some("claude".into()), location: Location::VirtualMachine }));
    assert!(picker.switch_tab(true));
    assert_eq!(picker.launch_program(), Some("agy"));
    assert_eq!(picker.chosen_location(), Location::VirtualMachine);
    view.cloud_available = false;
    let local = Picker::for_launch(view);
    assert_eq!(local.launch_program(), Some("claude"));
    assert!(!local.location_step);
}

#[test]
fn vm_tabs_survive_switching_at_the_location_step_and_keep_efforts_aligned() {
    let mut view = placed_view();
    let vm = crate::aether::LaunchSelection {
        id: view.id.clone(), program: "codex".into(), cloud_available: true, cloud_default: true,
        catalog_available: true, models: vec!["gpt-6.2-astra".into()], efforts: vec![vec!["high".into()]],
        ..Default::default()
    };
    view.cloud_tabs = vec![vm, crate::aether::LaunchSelection {
        id: view.id.clone(), program: "opencode".into(), cloud_available: true, cloud_default: true, ..Default::default()
    }];
    let mut p = Picker::for_launch(view);
    assert!(p.switch_tab(false)); // Codex on the PC side.
    p.step(Dir::Down);
    assert_eq!(p.launch_enter(), None);
    assert_eq!(p.launch_program(), Some("codex"));
    assert_eq!(p.launch_model(), Some(""));
    let default_row = drawn(100, 30, &p).0.join("\n");
    assert!(p.cloud_launch_shown() && default_row.contains("Enter lanza"), "{default_row}");
    p.step(Dir::Down);
    assert_eq!(p.launch_model(), Some("gpt-6.2-astra"));
    assert!(drawn(100, 30, &p).0.join("\n").contains("Enter sigue"));
    assert_eq!(p.launch_enter(), None, "the explicit first model, not the VM default row, owns its levels");
    let launch = p.launch_enter().unwrap();
    assert_eq!(launch.location, Location::VirtualMachine);
    assert_eq!(launch.model, "gpt-6.2-astra");
    assert!(launch.rest.is_some());
    assert!(p.switch_tab(true));
    assert_eq!(p.launch_program(), Some("opencode"));
    assert_eq!(p.chosen_location(), Location::VirtualMachine);
}

/// A launch that the virtual machine can take too: Claude Code first, then Gentle Shell and Codex.
fn placed_view() -> crate::aether::LaunchSelection {
    let mut view = tabbed_view();
    view.task = "Arreglar el envío y probarlo de verdad, con todas las pruebas y la compilación final".into();
    view.facts.place = "rama y carpeta propias (aether/envio-1a2b3c) desde dc986e9 de C:/app; tus cambios sin commitear no entran".into();
    view.cloud_available = true;
    for tab in &mut view.tabs { tab.cloud_available = true; }
    view
}

/// `placed_view` with the cursor on the virtual machine.
fn on_the_vm() -> Picker {
    let mut p = Picker::for_launch(placed_view());
    p.step(Dir::Down);
    p
}

/// Both states of the pictures in `docs/prototipos/lugar-de-inicio.html`.
#[test]
fn each_place_has_its_picture_and_the_agent_is_in_the_one_under_the_cursor() {
    // What is between the borders, from the first line of the first place to the last one of the second.
    let places = |p: &Picker| {
        let (rows, _, area) = drawn(156, 41, p);
        assert_only_inside(&rows, area);
        let from = row_of(&rows, "Este PC") - 1;
        rows[from..from + place::HEIGHT].iter()
            .map(|row| row.chars().skip(usize::from(area.x) + 1).take(usize::from(area.width) - 2).collect::<String>().trim_end().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(places(&Picker::for_launch(placed_view())), [
        "    ⣴⠶⠶⠶⠶⠶⠶⠶⠶⠶⠶⠶⠶⣦",
        "    ⣿⣴⣿⣠⡆    ⢰⣄⣿⣦⣿    Este PC",
        " ❯  ⣿⠈⢻⣏⣤⠾⣷⣾⠷⣤⣹⡟⠁⣿",
        "    ⣿⢙⣲⣿⣿⢤⣿⣿⡤⣿⣿⣖⡋⣿    Trabaja aquí, en este equipo.",
        "    ⣿⠉⡴⠚⣫⠗⠒⠒⠺⣝⠓⢦⠉⣿    Ahora eliges el modelo.",
        "   ⢤⣿⣶⣶⣶⣶⣖⣒⣒⣲⣶⣶⣶⣶⣿⡤",
        "",
        "       ⣀⣤⠶⠶⠶⣤⣀",
        "     ⢀⣾⠋     ⠹⣧       Máquina virtual",
        "    ⣠⠾⠃       ⠻⠶⢶⣄",
        "   ⣼⠏            ⠙⣧   Trabaja en la nube, desde tu último commit.",
        "   ⢿⡄            ⢠⡿   Ahora eliges el modelo.",
        "   ⠈⠛⠶⠶⠶⠶⠶⠶⠶⠶⠶⠶⠶⠶⠛⠁",
    ]);
    assert_eq!(places(&on_the_vm()), [
        "    ⣴⠶⠶⠶⠶⠶⠶⠶⠶⠶⠶⠶⠶⣦",
        "    ⣿            ⣿    Este PC",
        "    ⣿            ⣿",
        "    ⣿            ⣿    Trabaja aquí, en este equipo.",
        "    ⣿            ⣿    Ahora eliges el modelo.",
        "   ⢤⣿⣶⣶⣶⣶⣖⣒⣒⣲⣶⣶⣶⣶⣿⡤",
        "",
        "       ⣀⣤⠶⠶⠶⣤⣀",
        "     ⢀⣾⠋     ⠹⣧       Máquina virtual",
        " ❯  ⣠⠾⠃ ⢦⢆⣀⡰⡴ ⠻⠶⢶⣄",
        "   ⣼⠏   ⢚⠯⣶⠽⡓    ⠙⣧   Trabaja en la nube, desde tu último commit.",
        "   ⢿⡄            ⢠⡿   Ahora eliges el modelo.",
        "   ⠈⠛⠶⠶⠶⠶⠶⠶⠶⠶⠶⠶⠶⠶⠛⠁",
    ]);
}

#[test]
fn the_place_under_the_cursor_is_lit_and_the_window_wears_the_colour_of_its_agent() {
    let mut p = on_the_vm();
    for agent in ["claude", "gentle-shell", "codex"] {
        let mini = crate::tui::sprite::portrait(agent, None, None).miniature();
        let head: String = mini[0].iter().map(|dots| dots.content.as_ref()).collect();
        assert_eq!(p.launch_program(), Some(agent));
        assert_eq!(accents(&p), [own(agent); 3], "{agent}");
        let cell = |row: &str, needle: &str| cell_of(&p, 156, 41, row, needle);
        let (chosen, other) = (cell("Máquina virtual  ", "Máquina"), cell("Este PC", "Este"));
        assert!(chosen.fg == theme::TEXT && chosen.modifier.contains(Modifier::BOLD) && chosen.bg == theme::SELECTED_BG, "{chosen:?}");
        assert!(other.fg == theme::NEUTRAL && !other.modifier.contains(Modifier::BOLD) && other.bg == theme::SURFACE, "{other:?}");
        assert_eq!([cell("Trabaja en la nube", "Trabaja").fg, cell("Trabaja aquí", "Trabaja").fg], [theme::NEUTRAL, theme::MUTED]);
        // The miniature changes with the agent and keeps its own inks, inside the same lit outline.
        assert_eq!(Some(cell(&format!("⣠⠾⠃ {head} ⠻⠶⢶⣄"), &head).fg), mini[0][0].style.fg);
        assert_eq!([cell("Trabaja en la nube", "⣧   Trabaja").fg, cell("Trabaja aquí", "⣿").fg], [theme::NEUTRAL, theme::FAINT]);
        assert!(p.switch_tab(true));
    }
    // The selection goes from border to border on every line of the place.
    let (area, buf) = drawn_buf(156, 41, &p);
    let lit: Vec<u16> = (area.y + 1..area.bottom() - 1).filter(|&y| (area.x + 1..area.right() - 1).all(|x| buf[(x, y)].bg == theme::SELECTED_BG)).collect();
    assert_eq!((lit.len(), usize::from(lit[5] - lit[0])), (place::ROWS, place::ROWS - 1), "{lit:?}");
}

#[test]
fn the_window_says_where_the_agent_works_in_the_place_under_the_cursor_and_stays_still() {
    for (w, h) in [(156, 41), (100, 30), (80, 24), (60, 30)] {
        let (local, mut vm) = (Picker::for_launch(placed_view()), on_the_vm());
        let (here, _, area) = drawn(w, h, &local);
        let (there, _, same) = drawn(w, h, &vm);
        assert_eq!(area, same, "{w}×{h}");
        assert_eq!(row_of(&here, "Claude Code ★"), row_of(&there, "Claude Code ★"), "{w}×{h}");
        assert!(words(&here).contains("Dónde: rama y carpeta propias (aether/envio-1a2b3c)") && !words(&here).contains("en la máquina virtual, desde"), "{}", here.join("\n"));
        assert!(words(&there).contains("Dónde: en la máquina virtual, desde tu último commit; aquí no se crea rama ni carpeta") && !words(&there).contains("aether/envio-1a2b3c"), "{}", there.join("\n"));
        // Neither does it move with the agent, nor does the agent change the place.
        for _ in 0..3 {
            assert!(vm.switch_tab(true));
            assert_eq!(drawn(w, h, &vm).2, area, "{w}×{h}");
            let mut entered = vm.clone();
            assert_eq!(entered.launch_enter(), None);
            assert_eq!(entered.chosen_location(), Location::VirtualMachine);
        }
    }
}

#[test]
fn a_click_on_any_line_of_a_place_is_on_it_and_the_free_line_between_them_is_on_none() {
    let p = Picker::for_launch(placed_view());
    for (w, h, lines) in [(156, 41, place::ROWS), (80, 24, 1)] {
        let (_, _, area) = drawn(w, h, &p);
        let hits: Vec<Option<usize>> = (area.y..area.bottom()).map(|y| row_at(&p, area, ratatui::layout::Position::new(area.right() - 2, y))).collect();
        let from = hits.iter().position(Option::is_some).expect("a place");
        let places: Vec<Option<usize>> = [vec![Some(0); lines], vec![None; usize::from(lines > 1)], vec![Some(1); lines]].concat();
        assert_eq!(hits[from..from + places.len()], places, "{w}×{h}");
        assert_eq!(hits.iter().flatten().count(), 2 * lines, "{w}×{h}: {hits:?}");
    }
}

/// The pictures are the first thing to go: a window without room for them says all the rest.
#[test]
fn a_screen_without_room_for_the_pictures_lists_both_places_in_plain_rows() {
    let p = Picker::for_launch(placed_view());
    for (w, h) in [(80, 24), (72, 60), (60, 30)] {
        let (rows, _, area) = drawn(w, h, &p);
        assert_only_inside(&rows, area);
        let text = rows.join("\n");
        assert!(rows[row_of(&rows, "Este PC")].contains("❯ Este PC           Aquí mismo. Ahora eliges el modelo."), "{text}");
        assert!(rows[row_of(&rows, "Máquina virtual  ")].contains("  Máquina virtual   En la nube. Ahora eliges el modelo."), "{text}");
        assert!(!text.contains('⣿'), "{text}");
        for said in ["Para qué: Arreglar el envío", "Dónde: rama y carpeta propias", "Claude Code ★", "Enter elige el modelo · Esc cancela"] { assert!(text.contains(said), "{said}\n{text}"); }
    }
    // As soon as there is room for them they are there, with a free line above the window and another one under it.
    let first = (20..=41).find(|&h| drawn(100, h, &p).0.join("\n").contains('⣿')).expect("the pictures");
    let (_, body, area) = drawn(100, first, &p);
    assert_eq!((area.y - body.y, body.bottom() - area.bottom()), (1, 1));
}

#[test]
fn two_places_are_neither_searched_nor_marked_as_asked_for() {
    let mut p = Picker::for_launch(placed_view());
    let before = p.clone();
    assert!(!p.set_filter(Some("nube")) && p == before);
    let text = drawn(156, 41, &p).0.join("\n");
    assert!(text.contains("←/→ agente · Enter elige el modelo · Esc cancela") && !text.contains("/ busca") && !text.contains("solicitado"), "{text}");
    // The models that come next are searched as always.
    assert_eq!(p.launch_enter(), None);
    assert!(p.set_filter(Some("opus")) && drawn(156, 41, &p).0.join("\n").contains("/ busca"));
}

#[test]
fn local_only_launches_keep_the_model_step_and_risk_stays_local_across_tabs() {
    let mut view = tabbed_view();
    view.cloud_available = true;
    for tab in &mut view.tabs { tab.cloud_available = true; }
    view.facts.danger.push("un riesgo explicado".into());
    let mut picker = Picker::for_launch(view);
    let local = drawn(100, 30, &picker).0.join("\n");
    assert!(!local.contains("Lugar de inicio") && local.contains("Modelo de inicio"), "{local}");
    assert!(local.contains("confirmación de riesgo"), "{local}");
    assert!(picker.switch_tab(true));
    let switched = drawn(100, 30, &picker).0.join("\n");
    assert!(!switched.contains("Lugar de inicio") && switched.contains("Perfil de inicio · Gentle Shell"), "{switched}");
    assert!(picker.switch_tab(true));
    let codex = drawn(100, 30, &picker).0.join("\n");
    assert!(!codex.contains("Lugar de inicio") && codex.contains("Modelo de inicio · Codex"), "{codex}");
}

#[test]
fn a_choice_without_tabs_and_every_other_picker_ignore_left_and_right() {
    let mut plain = Picker::for_local_launch(crate::aether::LaunchSelection { tabs: Vec::new(), ..tabbed_view() });
    let before = plain.clone();
    assert!(!plain.switch_tab(true) && !plain.switch_tab(false));
    assert_eq!(plain, before);
    assert_eq!(plain.launch_program(), None);
    let (rows, _, _) = drawn(100, 30, &plain);
    assert!(!rows.join("\n").contains("←/→ agente") && !rows.join("\n").contains("Claude Code ★") && !rows.join("\n").contains('━'), "{}", rows.join("\n"));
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
        assert!(!rows.join("\n").contains("Tab filtra") && !rows.join("\n").contains(" todas "), "{}", rows.join("\n"));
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
    let mut p = Picker::for_local_launch(searchable_view());
    // Each button maps to itself, «todas» being the first; the word before them and the gap between two are no button.
    for (needle, chip) in [(" todas ", Some(0)), ("sonnet", Some(1)), ("★ opus", Some(2)), ("haiku", Some(3)), ("Familia", None)] {
        let (at, area) = on_buttons(&p, "Familia   todas ", needle);
        assert_eq!(chip_at(&p, area, at), chip, "{needle}");
        assert_eq!(row_at(&p, area, at), None, "{needle}: a button is not a row");
    }
    let (at, area) = on_buttons(&p, "Familia   todas ", " todas ");
    assert_eq!(chip_at(&p, area, ratatui::layout::Position::new(at.x + 7, at.y)), None, "the gap after «todas»");
    // On: only that family's model is left, and the button is drawn on.
    assert!(p.toggle_group(3));
    assert_eq!(rows_left(&p), ["claude-haiku-5-5"]);
    let (at, area) = on_buttons(&p, "Familia   todas ", "haiku");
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
    let p = Picker::for_local_launch(catalog_view("agy", None, None));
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
    // A free line and then the rows follow the last line of buttons.
    let last = lines.iter().next_back().copied().unwrap();
    assert!(rows[last + 1].replace('│', " ").trim().is_empty(), "{}", rows.join("\n"));
    assert_eq!(row_at(&p, area, ratatui::layout::Position::new(area.x + 3, last as u16 + 2)), Some(0), "{}", rows.join("\n"));
}

#[test]
fn a_search_narrows_the_rows_without_minding_case_or_accents_and_enter_chooses_what_is_left() {
    let mut p = Picker::for_local_launch(searchable_view());
    assert!(p.set_filter(Some("")), "a model list can be searched");
    let (rows, _, area) = drawn(100, 30, &p);
    assert!(rows.join("\n").contains("Buscar: ▏"), "the search line shows while it is typed\n{}", rows.join("\n"));
    assert_eq!(model_rows(&p, &rows, area).len(), 3, "an empty search hides nothing");
    // Nothing left: the rows say so and Enter chooses nothing.
    assert!(p.set_filter(Some("gpt")));
    assert!(p.no_match());
    let (rows, _, area) = drawn(100, 30, &p);
    assert_only_inside(&rows, area);
    assert!(model_rows(&p, &rows, area).is_empty() && rows.join("\n").contains("Sin coincidencias"), "{}", rows.join("\n"));
    assert_eq!(p.launch_enter(), None);
    assert!(drawn(100, 30, &p).0.join("\n").contains("Modelo de inicio"), "the choice stays open");
    // Without a search every row is back, the cursor where it was, and the search line is gone.
    assert!(p.set_filter(None));
    assert!(!p.no_match());
    let (rows, _, area) = drawn(100, 30, &p);
    assert_eq!(model_rows(&p, &rows, area).len(), 3);
    assert!(!rows.join("\n").contains("Buscar:"), "{}", rows.join("\n"));
    // Upper case still matches, and the cursor jumps to the first row left when its own is hidden.
    assert!(p.set_filter(Some("SONNET")));
    let (rows, _, area) = drawn(100, 30, &p);
    assert_only_inside(&rows, area);
    assert_eq!(model_rows(&p, &rows, area), [format!("{CURSOR}claude-sonnet-5-5")]);
    assert!(rows.join("\n").contains("Buscar: SONNET▏") && rows.join("\n").contains("1 de 3"), "{}", rows.join("\n"));
    // Enter launches the model that was left.
    assert_eq!(p.launch_enter(), Some(Launch { model: "claude-sonnet-5-5".into(), rest: None, mode: None, program: None, location: Location::Local }));
    // Accents in the query match rows without them (and the other way round): «Sín perfil» finds «sin perfil».
    let mut g = Picker::for_local_launch(gentle_view(asked(None, None, None), None));
    assert!(g.set_filter(Some("Sín perfil")));
    let (rows, _, _) = drawn(100, 30, &g);
    assert!(rows.join("\n").contains("sin perfil") && !rows.join("\n").contains("opus-sonnet-deepseek"), "{}", rows.join("\n"));
    assert_eq!(g.launch_enter(), None, "the profile step passes on the row that was left");
    assert_eq!(launch_rows(&g).len(), 3, "the next step opens without the search");
}

#[test]
fn the_search_and_the_filter_narrow_together() {
    let mut p = Picker::for_local_launch(catalog_view("claude", None, None));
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
    assert!(text.contains("Sin coincidencias") && lit(&p, "opus"), "{text}");
    // The filter off: the search alone narrows again.
    assert!(p.toggle_group(2));
    assert_eq!(rows_left(&p), ["claude-haiku-5-5"]);
    assert_eq!(p.launch_enter(), Some(Launch { model: "claude-haiku-5-5".into(), rest: None, mode: None, program: None, location: Location::Local }));
}

#[test]
fn moving_and_clicking_only_reach_the_rows_the_search_or_the_filter_left() {
    let mut p = Picker::for_local_launch(searchable_view());
    assert!(p.set_filter(Some("o")));  // sonnet and opus, not haiku
    assert_eq!(under_cursor(&p), "claude-opus-5-5  ★ para interfaz", "the recommended row stays under the cursor: it matches");
    p.step(Dir::Down);
    assert_eq!(under_cursor(&p), "claude-opus-5-5  ★ para interfaz", "the last row left: the cursor clamps instead of reaching a hidden one");
    p.step(Dir::Up);
    assert_eq!(under_cursor(&p), "claude-sonnet-5-5");
    assert!(!p.pick(2), "a hidden row cannot be clicked");
    let (rows, _, area) = drawn(100, 30, &p);
    let y = row_of(&rows, "claude-opus-5-5") as u16;
    assert_eq!(row_at(&p, area, ratatui::layout::Position::new(area.x + 3, y)), Some(1), "a click maps to the row drawn there");
    // The same with a filter: Haiku alone is left, on the first line of rows.
    let mut p = Picker::for_local_launch(searchable_view());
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
fn a_launch_choice_of_several_steps_says_them_in_one_line_and_its_reason_on_the_recommended_row() {
    let mut p = Picker::for_local_launch(gentle_view(asked(None, None, None), None));
    let bold = |c: &ratatui::buffer::Cell| c.modifier.contains(Modifier::BOLD);
    // `above`: the lines over the rows. The profile step: its steps and its buttons; the model step: its steps. A free line
    // before and after each.
    for (steps, above, first, best, why) in [
        ("● Perfil › ○ Modelo › ○ Esfuerzo", 5, "deepseek-only", "claude-bridge/claude-opus-5-5", "★ para código"),
        ("✓ opus-sonnet-deepseek › ● Modelo › ○ Esfuerzo", 3, "antigravity/gemini-4-neon", "claude-bridge/claude-opus-5-5", "★ recomendado"),
    ] {
        let (rows, _, area) = drawn(120, 30, &p);
        assert_only_inside(&rows, area);
        let top = usize::from(area.y) + 1;
        assert!(rows[top + 1].contains(steps), "{}", rows.join("\n"));
        assert_eq!(row_of(&rows, first), top + above, "{}", rows.join("\n"));
        // The open step stands out, its dot in the agent's colour; what was chosen is ticked; what is to come is muted.
        let open = steps.split(" › ").find_map(|s| s.strip_prefix("● ")).unwrap();
        assert_eq!(cell_of(&p, 120, 30, steps, "●").fg, theme::identity("gentle-shell").color);
        assert_eq!(cell_of(&p, 120, 30, steps, open).bg, theme::PILL_BG);
        assert!(cell_of(&p, 120, 30, steps, open).fg == theme::TEXT && bold(&cell_of(&p, 120, 30, steps, open)));
        assert_eq!(cell_of(&p, 120, 30, steps, "Esfuerzo").fg, theme::MUTED);
        if steps.contains('✓') { assert_eq!((cell_of(&p, 120, 30, steps, "✓").fg, cell_of(&p, 120, 30, steps, "opus-sonnet-deepseek").fg), (theme::EMERALD, theme::NEUTRAL)); }
        // The reason is on the recommended row, after its star, in the colour of what is recommended.
        let star = cell_of(&p, 120, 30, best, why);
        assert!(star.fg == theme::EMERALD && bold(&star), "{star:?}\n{}", rows.join("\n"));
        p.launch_enter();
    }
    // A choice of one step has no line of steps: its title says what it chooses, and the buttons are its first line.
    let one = Picker::for_local_launch(searchable_view());
    let (rows, _, area) = drawn(100, 30, &one);
    assert!(rows[usize::from(area.y) + 2].contains("Familia   todas ") && !rows.join("\n").contains('○'), "{}", rows.join("\n"));
}

#[test]
fn a_recommended_row_without_a_reason_only_says_that_it_is_recommended() {
    let mut view = searchable_view();
    view.brief = String::new();
    let p = Picker::for_local_launch(view);
    assert_eq!(under_cursor(&p), "claude-opus-5-5  ★ recomendado");
    assert_eq!(cell_of(&p, 100, 30, "claude-opus-5-5", "recomendado").fg, theme::EMERALD);
}

#[test]
fn a_reason_too_long_for_its_row_is_drawn_under_it_and_a_click_there_lands_on_that_row() {
    let mut view = searchable_view();
    view.brief = "para revisión de un diff · cuota baja en Claude, OpenAI".into();
    let p = Picker::for_local_launch(view.clone());
    // One that fits: it stays on its row and the list keeps one line per row.
    view.brief = "para revisión de un diff · cuota baja".into();
    let fits = Picker::for_local_launch(view);
    let (rows, _, area) = drawn(180, 50, &fits);
    assert_only_inside(&rows, area);
    assert!(rows[row_of(&rows, "claude-opus-5-5")].contains("★ para revisión de un diff · cuota baja"), "{}", rows.join("\n"));
    assert!(rows[row_of(&rows, "claude-opus-5-5") + 1].contains("claude-haiku-5-5"), "{}", rows.join("\n"));
    assert_eq!(model_rows(&fits, &rows, area).len(), 3);
    // Too long: the row keeps its name and its star, and the reason takes the line under it, never past the frame.
    let (rows, _, area) = drawn(80, 24, &p);
    assert_only_inside(&rows, area);
    let y = row_of(&rows, "claude-opus-5-5");
    assert!(rows[y].contains('★') && !rows[y].contains("para revisión") && rows[y + 1].contains("   para revisión de un diff · cuota baja"), "{}", rows.join("\n"));
    assert!(rows[y + 2].contains("claude-haiku-5-5"), "the next row follows the reason\n{}", rows.join("\n"));
    assert_eq!(cell_of(&p, 80, 24, "claude-opus-5-5", "★").fg, theme::EMERALD);
    assert_eq!(cell_of(&p, 80, 24, "para revisión de un diff", "para revisión").fg, theme::EMERALD);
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
    let mut p = Picker::for_local_launch(crate::aether::LaunchSelection { program: "gentle-shell".into(), ..view });
    let (rows, _, area) = drawn(80, 12, &p);
    assert_only_inside(&rows, area);
    let listed = model_rows(&p, &rows, area);
    assert!(listed.len() < p.len(), "{}", rows.join("\n"));
    let row = &rows[row_of(&rows, "claude-opus-5-5")];
    assert!(row.contains("★ para revisión") && row.contains('…'), "{}", rows.join("\n"));
    p.step(Dir::Down);
    assert!(model_rows(&p, &drawn(80, 12, &p).0, area).iter().any(|r| r.starts_with(CURSOR)));
}

#[test]
fn a_short_launch_picker_keeps_the_selected_row_on_screen() {
    let mut view = searchable_view();
    view.note = Some("El modelo «nope» no existe para Claude Code.".into());
    let mut p = Picker::for_local_launch(view);
    for query in [None, Some("opus")] {
        p.set_filter(query);
        let (rows, _, area) = drawn(80, 9, &p); // body 6, interior 4
        assert!(model_rows(&p, &rows, area).iter().any(|r| r.starts_with(CURSOR) && r.contains("opus")), "query={query:?}\n{}", rows.join("\n"));
    }
    // With a filter on too: the lines above the rows give way, never the row under the cursor.
    assert!(p.toggle_group(2));
    let (rows, _, area) = drawn(80, 9, &p);
    assert_only_inside(&rows, area);
    assert!(model_rows(&p, &rows, area).iter().any(|r| r.starts_with(CURSOR) && r.contains("opus")), "{}", rows.join("\n"));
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
        let mut p = Picker::for_local_launch(view.clone());
        assert!(drawn(100, 30, &p).0.join("\n").contains(&format!("Modelo de inicio · {label} (1/2)")), "{program}");
        assert!(p.pick(row));
        // Enter keeps the model and opens its effort: nothing is chosen yet.
        assert_eq!(p.launch_enter(), None, "{program}");
        assert_eq!(p.launch_model(), Some(model), "{program}");
        assert!(drawn(100, 30, &p).0.join("\n").contains(&format!("Esfuerzo de inicio · {label} (2/2)")), "{program}");
        let mut expected = levels.iter().filter(|l| *l != ULTRACODE).cloned().collect::<Vec<_>>();
        expected.push("por defecto".into());
        assert_eq!(row_names(&p), expected, "{program}: the catalogue's levels, then the model's default");
        // The cursor starts on the default row: Enter launches the model with no effort of its own.
        assert_eq!(p.clone().launch_enter(), Some(Launch { model: model.into(), rest: Some((String::new(), String::new())), mode: None, program: None, location: Location::Local }), "{program}");
        assert!(p.pick(levels.iter().position(|l| l == level).unwrap()));
        assert_eq!(p.launch_enter(), Some(Launch { model: model.into(), rest: Some((level.into(), String::new())), mode: None, program: None, location: Location::Local }), "{program}");
    }
}

#[test]
fn claude_offers_ultracode_alongside_every_effort_only_where_the_model_takes_it() {
    let view = effort_view("claude", None);
    let step = |model: &str| {
        let mut p = Picker::for_local_launch(view.clone());
        assert!(!p.toggle_mode(), "the model must be chosen first");
        assert!(p.pick(view.models.iter().position(|m| m == model).expect("the model is listed")));
        assert_eq!(p.launch_enter(), None);
        p
    };
    let mut p = step("claude-opus-5-6");
    assert_eq!(row_names(&p), ["low", "medium", "high", "xhigh", "max", "por defecto"]);
    assert!(drawn(100, 30, &p).0.join("\n").contains("[ ] /ultracode  M activar"));
    let meters = |p: &Picker| p.models.as_ref().unwrap().rows[..5].iter().map(|row| row.cells.clone()).collect::<Vec<_>>();
    let five = Picker::for_efforts("claude", "Esfuerzo".to_owned(), &CLAUDE, None, None).unwrap();
    assert_eq!(meters(&p), meters(&five));
    assert_eq!(five.offered_mode(), None, "the chat's own /effort is unaffected");
    assert!(p.toggle_mode());
    assert!(by_id(&p, 5).contains("xhigh con /ultracode"));
    for (index, level) in ["low", "medium", "high", "xhigh", "max", ""].into_iter().enumerate() {
        p.pick(index);
        let picked = p.launch_enter().unwrap();
        assert_eq!(picked.mode, Some(LaunchMode::Ultracode));
        assert_eq!(picked.effort_profile(), (Some(level), Some("")));
    }
    let mut unsupported = step("claude-opus-4-6");
    assert!(!unsupported.toggle_mode() && !drawn(100, 30, &unsupported).0.join("\n").contains("/ultracode"));
    // Legacy requests with the flag in effort open on the default level, with the mode on.
    let mut p = Picker::for_local_launch(effort_view("claude", Some("ultracode")));
    assert!(p.pick(view.models.iter().position(|m| m == "claude-opus-5-6").unwrap()));
    assert_eq!(p.launch_enter(), None);
    assert!(drawn(100, 30, &p).0.join("\n").contains("[✓] /ultracode  M desactivar"));
    let default = p.launch_enter().unwrap();
    assert_eq!(default.mode, Some(LaunchMode::Ultracode));
    assert_eq!(default.effort_profile(), (Some(""), Some("")));
    assert!(p.toggle_mode());
    assert_eq!(p.launch_enter().unwrap().mode, None);
}

#[test]
fn swarm_is_independent_of_the_agy_model_and_its_embedded_level() {
    let agy = crate::aether::LaunchSelection { swarm_available: true, ..catalog_view("agy", None, None) };
    let mut p = Picker::for_local_launch(agy.clone());
    assert_eq!(p.clone().launch_enter().unwrap().mode, None);
    assert!(drawn(100, 30, &p).0.join("\n").contains("[ ] /swarm  M activar"));
    assert!(p.toggle_mode());
    assert_eq!(p.launch_accepts(), None, "the newly chosen mode must be shown first");
    assert!(drawn(100, 30, &p).0.join("\n").contains("[✓] /swarm  M desactivar"));
    assert!(p.launch_accepts().is_some());
    for (index, model) in agy.models.iter().enumerate() {
        p.pick(index);
        let launch = p.launch_enter().unwrap();
        assert_eq!(launch.mode, Some(LaunchMode::Swarm));
        assert_eq!(launch.model, *model);
        assert_eq!(launch.rest, None);
    }
    assert!(p.toggle_mode());
    assert_eq!(p.launch_enter().unwrap().mode, None);
    let no_task = crate::aether::LaunchSelection { mode: Some(LaunchMode::Swarm), swarm_available: false, ..agy };
    let mut p = Picker::for_local_launch(no_task);
    assert!(!p.toggle_mode());
    assert_eq!(p.launch_enter().unwrap().mode, None);
}

#[test]
fn a_preselected_mode_needs_a_frame_showing_its_name_and_state_to_launch_directly() {
    let agy = crate::aether::LaunchSelection {
        cloud_available: true, swarm_available: true, mode: Some(LaunchMode::Swarm), ..catalog_view("agy", None, None)
    };
    let claude = crate::aether::LaunchSelection {
        mode: Some(LaunchMode::Ultracode), preferred: Some("claude-opus-5-6".into()), ..effort_view("claude", None)
    };
    for view in [agy, claude] {
        let mut p = Picker::for_launch(view);
        p.show(100, 30);
        assert_eq!(p.launch_enter(), None); // The place for AGY, the model for Claude.
        assert_eq!(p.launch_accepts(), None, "a second Enter before the redraw still needs a card");
        p.show(100, 3);
        assert_eq!(p.launch_accepts(), None, "only the selected row fits");
        p.show(12, 30);
        assert_eq!(p.launch_accepts(), None, "the mode's name is clipped");
        p.show(100, 30);
        assert!(p.launch_accepts().is_some());
    }
}

#[test]
fn vm_launch_modes_follow_the_open_tab_and_its_own_settings() {
    let common = crate::aether::LaunchSelection { id: "vm-choice".into(), cloud_available: true, cloud_default: true, ..Default::default() };
    let agy = crate::aether::LaunchSelection { program: "agy".into(), swarm_available: true, mode: Some(LaunchMode::Swarm), ..common.clone() };
    let claude = crate::aether::LaunchSelection {
        cloud_available: true, cloud_default: true, mode: Some(LaunchMode::Ultracode),
        preferred: Some("claude-opus-5-6".into()), ..effort_view("claude", Some("medium"))
    };
    let codex = crate::aether::LaunchSelection { program: "codex".into(), ..common };
    let mut picker = Picker::for_launch(crate::aether::LaunchSelection { cloud_available: true,
        cloud_tabs: vec![agy, claude, codex], ..catalog_view("agy", None, None) });
    assert!(!picker.toggle_mode(), "the place choice has no mode");
    picker.step(Dir::Down);
    assert_eq!(picker.launch_enter(), None);
    let chosen = picker.launch_enter().unwrap();
    assert_eq!(chosen.location, Location::VirtualMachine);
    assert_eq!(chosen.model, "", "the VM default remains an option");
    assert_eq!(chosen.mode, Some(LaunchMode::Swarm));
    assert!(picker.switch_tab(true));
    assert_eq!(picker.launch_enter(), None);
    let chosen = picker.launch_enter().unwrap();
    assert_eq!(chosen.mode, Some(LaunchMode::Ultracode));
    assert_eq!(chosen.effort_profile(), (Some("medium"), Some("")));
    assert!(picker.switch_tab(true));
    assert!(!picker.toggle_mode());
    assert_eq!(picker.launch_enter().unwrap().mode, None);
}

#[test]
fn the_effort_the_request_asked_for_is_preselected_and_a_program_without_levels_still_chooses_the_model_alone() {
    let mut p = Picker::for_local_launch(effort_view("codex", Some("low")));
    let row = row_names(&p).iter().position(|m| m == "gpt-6.2-astra").unwrap();
    assert!(p.pick(row));
    assert_eq!(p.launch_enter(), None);
    assert_eq!(p.launch_enter(), Some(Launch { model: "gpt-6.2-astra".into(), rest: Some(("low".into(), String::new())), mode: None, program: None, location: Location::Local }));
    // Antigravity carries its effort in the model id: the engine offers no levels apart, and one Enter launches as before.
    let view = catalog_view("agy", None, None);
    assert!(!view.chooses_effort());
    let mut p = Picker::for_local_launch(view.clone());
    assert_eq!(p.launch_enter(), Some(Launch { model: view.models[0].clone(), rest: None, mode: None, program: None, location: Location::Local }));
}

#[test]
fn the_open_tab_is_in_sight_however_narrow_the_screen_is() {
    let mut p = Picker::for_local_launch(tabbed_view());
    for _ in 0..3 {
        let label = crate::assistant::actions::launch::label(p.launch_program().unwrap()).to_owned();
        for w in [30u16, 40, 60, 120] {
            let (rows, _, area) = drawn(w, 30, &p);
            assert_only_inside(&rows, area);
            assert!(rows[row_of(&rows, "━") - 1].contains(&label), "{label} at {w}\n{}", rows.join("\n"));
        }
        assert!(p.switch_tab(true));
    }
}

#[test]
fn the_providers_scroll_on_a_short_screen_and_a_click_follows_the_window() {
    let mut p = Picker::default();
    for i in 0..p.len() {
        let (rows, _, area) = drawn(80, 8, &p); // body 5, interior 3
        assert_only_inside(&rows, area);
        let y = rows.iter().position(|r| r.contains('❯')).unwrap_or_else(|| panic!("the cursor is out of sight\n{}", rows.join("\n")));
        assert_eq!(row_at(&p, area, ratatui::layout::Position::new(area.x + 4, y as u16)), Some(i));
        assert!(rows[usize::from(area.y)].contains(&format!(" {}/6 ", i + 1)), "{}", rows.join("\n"));
        p.step(Dir::Down);
    }
}

#[test]
fn a_command_s_list_says_under_it_what_enter_does_with_the_row_under_the_cursor() {
    use crate::tui::commands::choices::{choices, AgentRow, Data};
    let agent = |word: &str, program: &str, project: &str| AgentRow { word: word.into(), program: program.into(), project: project.into(), alive: true, hosted: true, ..AgentRow::default() };
    let data = Data { agents: vec![agent("t-1", "codex", "radar"), agent("t-2", "claude", "voybus")], ..Data::default() };
    let p = Picker::for_choices("stop", "/stop".into(), choices("stop", &data).unwrap());
    let (rows, _, area) = drawn(100, 30, &p);
    assert_only_inside(&rows, area);
    assert_eq!(rows.iter().filter(|r| r.contains("Lo detiene (pide confirmación)")).count(), 1, "{}", rows.join("\n"));
    assert!(row_of(&rows, "voybus") + 2 == row_of(&rows, "Lo detiene"), "a free line parts it from the rows\n{}", rows.join("\n"));
}
