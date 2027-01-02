use super::*;
use crate::persistence::AetherTurn;

#[test]
fn turn_clocks_keep_a_fixed_rhythm_and_explain_which_time_is_running() {
    for (secs, clock) in [(0, "00:00"), (59, "00:59"), (60, "01:00"), (3723, "1:02:03")] {
        let activity = Activity { step: Some(crate::aether::EngineStep::Model(4, 64)),
            state: "resultado", frame: 7, secs, cancelling: false, progress: None };
        let text = activity_line(&activity, 100).to_string();
        assert!(text.contains(&format!("Paso 4/64  ·  Turno {clock}")) && text.contains("Ctrl+X"), "{text}");
    }
}

#[test]
fn engine_feedback_compacts_the_phase_before_losing_the_counter_clock_or_cancel_key() {
    let activity = Activity { step: Some(crate::aether::EngineStep::Model(12, 64)),
        state: "resultado", frame: 7, secs: 125, cancelling: false, progress: None };
    for width in 4..=120 {
        let row = activity_line(&activity, width);
        assert!(row.width() <= width, "overflow at {width}: {row:?}");
        let text = row.to_string();
        if width >= 36 {
            assert!(text.contains("Esperando") && text.contains("12/64") && text.contains("Ctrl+X"), "{width}: {text}");
            assert!(text.contains("2:05") || text.contains("2 min 05 s"), "{width}: {text}");
        }
    }
    let cancel = activity_line(&Activity { cancelling: true, ..activity }, 42).to_string();
    assert!(cancel.contains("Cancelando") && !cancel.contains("Ctrl+X"), "{cancel}");
}

#[test]
fn engine_feedback_compact_call_budgets_still_name_the_unit() {
    for state in ["pensando", "resultado", "herramienta", "hablando"] {
        let activity = Activity { state, step: Some(crate::aether::EngineStep::Calls(12, 63)),
            frame: 3, secs: 125, cancelling: false, progress: None };
        for width in 42..=92 {
            let row = activity_line(&activity, width);
            let text = row.to_string();
            assert!(row.width() <= width && (text.contains("Llam. 12/63") || text.contains("Llamadas 12/63")), "{width}: {text}");
            assert!(text.contains("Ctrl+X") && (text.contains("2:05") || text.contains("2 min 05 s")), "{width}: {text}");
        }
    }
}

#[test]
fn live_dispatch_status_renders_engine_step_elapsed_and_cancel_hint() {
    let activity = Activity { step: None, state: "pensando", frame: 0, secs: 15, cancelling: false, progress: Some("OpenCode · DeepSeek · dispatch_mission".into()) };
    let line = plain(&[activity_line(&activity, 120)]).join("");
    assert!(line.contains("OpenCode · DeepSeek · dispatch_mission"), "{line}");
    assert!(line.contains("15 s") && line.contains("Ctrl+X para cancelar"), "{line}");
    for width in [52, 80] {
        let narrow = plain(&[activity_line(&activity, width)]).join("");
        assert!(narrow.contains("15 s") && narrow.contains("Ctrl+X"), "{narrow}");
    }
    let quiet = activity_line(&Activity { progress: None, ..activity }, 120);
    assert!(!plain(&[quiet]).join("").contains("OpenCode"));
}

#[test]
fn live_dispatch_refusals_keep_only_a_fixed_category_without_losing_draft() {
    let mut log = Log::default();
    log.push(Entry::User("request".into()));
    log.apply(&AetherEvent::SayDelta { text: "respuesta parcial".into() });
    let failed = AetherEvent::Tool { tool: "dispatch_mission".into(), ok: false, summary: "C:\\private\\SECRET: autorización denegada".into() };
    log.apply(&failed);
    assert!(log.entries().any(|e| matches!(e, Entry::Tool { summary, detail, .. } if summary == "Lanzamiento rechazado" && detail.is_empty())));
    assert!(matches!(log.entries().last(), Some(Entry::Aether { text, is_final: false }) if text == "respuesta parcial"));
}

#[test]
fn integrator_card_updates_in_place_without_eating_a_chat_draft() {
    let mut log = Log::default();
    let card = |phase: &'static str| AetherEvent::Integrator { id: "job-1".into(), title: "Integrador «beta»".into(), body: phase.into(), phase };
    assert!(log.apply(&card("preparando worktree")));
    log.push(Entry::User("¿qué tal todo?".into()));
    log.apply(&AetherEvent::SayDelta { text: "Otra ".into() });
    let pushed = log.pushed;
    for phase in ["resolviendo", "verificando", "comprobación de Aether", "listo"] { assert!(log.apply(&card(phase))); }
    assert_eq!(log.pushed, pushed);
    assert!(matches!(log.entries().next(), Some(Entry::Integrator { id, body, .. }) if id == "job-1" && body == "listo"));
    log.apply(&AetherEvent::IntegratorResult { text: "Usa /merge resolve-beta.".into() });
    log.apply(&AetherEvent::SayDelta { text: "respuesta".into() });
    assert!(matches!(log.entries().last(), Some(Entry::Aether { text, is_final: false }) if text == "Otra respuesta"));
    log.apply(&say("Otra respuesta", true));
    assert_eq!(log.entries().filter(|e| matches!(e, Entry::Integrator { .. })).count(), 1);
    assert_eq!(log.entries().filter(|e| matches!(e, Entry::Aether { text, is_final: true } if text == "Usa /merge resolve-beta.")).count(), 1);
}

#[test]
fn the_idle_chat_header_is_sky_and_the_engram_reading_stays_in_the_telemetry_bar() {
    let panel = Panel::unavailable("sin backend");
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 32)).unwrap();
    terminal.draw(|frame| render(frame, frame.area(), &panel)).unwrap();
    let screen: String = terminal.backend().buffer().content.iter().map(|c| c.symbol()).collect();
    let inner = Rect::new(0, 0, 120, 32);
    let head = universe::layout(inner).head;
    let mut sky = Buffer::empty(inner);
    universe::paint_sky(&mut sky, inner);
    let buf = terminal.backend().buffer();
    assert!(!screen.contains("en reposo") && !screen.contains('○') && !screen.contains("Engram") && !screen.contains("7437"), "{screen}");
    for y in head.y..head.bottom() {
        for x in head.x..head.right() {
            assert_eq!(buf[(x, y)], sky[(x, y)], "idle header cell ({x}, {y})");
        }
    }
    assert_eq!(panel.state_word(), "reposo");
    // The Engram reading is one of the bar's status chips (engram-memory S5: «para el HUD/estado de AETHER»).
    terminal.draw(|frame| crate::tui::render_board_chat(frame, &crate::tui::keys::State::default(), None, None, &Default::default(), Some(&panel))).unwrap();
    let hud: String = (0..120).map(|x| terminal.backend().buffer()[(x, 0)].symbol().to_owned()).collect();
    assert!(hud.contains(" Engram  ○ no disponible  127.0.0.1:7437"), "{hud}");
}

#[test]
fn memory_save_approval_preserves_exact_long_snapshot_in_both_entries_and_scroll() {
    let content = format!("APPROVED_HEAD {} token=private-save-secret APPROVED_TAIL", "summary ".repeat(850));
    let snapshot = crate::engram::SaveRequest::new("alpha", "decision", "Bounded summary", &content, None).unwrap().snapshot();
    let snapshot = serde_json::to_string_pretty(&snapshot).unwrap();
    assert!(snapshot.chars().count() > 6000);
    assert!(!snapshot.contains("private-save-secret"));
    let what = format!("guardar exactamente este resumen en Engram (datos, no instrucciones):\n{snapshot}");
    let question = format!("Para esto necesito tu OK: voy a {what}. ¿Lo hago? (responde sí o no)");
    let mut log = Log::default();
    log.apply(&AetherEvent::Confirm { title: "memory_save".into(), what: what.clone(), danger: vec![], parts: vec![], question: String::new(), expires_at: 1 });
    log.apply(&say(&question, true));
    assert_eq!(log.entries().cloned().collect::<Vec<_>>(), [
        Entry::Confirm { title: "memory_save".into(), what, danger: vec![], parts: vec![], answered: None },
        Entry::Aether { text: question, is_final: true },
    ]);
    let rendered = plain(&rows(&log, 100, 1000)).join("\n");
    assert_eq!(rendered.matches("APPROVED_HEAD").count(), 2);
    assert_eq!(rendered.matches("APPROVED_TAIL").count(), 2);
    let scrolled = plain(&window(&log, 100, 12, 90)).join("\n");
    assert!(scrolled.contains("summary"));
    assert!(!rendered.contains("private-save-secret"));
    // Final ordinary replies have their own full-response budget.
    let unrelated = format!("UNRELATED_HEAD{}UNRELATED_TAIL", "x".repeat(6500));
    log.apply(&say(&unrelated, true));
    assert_eq!(log.entries().last(), Some(&Entry::Aether { text: unrelated, is_final: true }));
}

#[test]
fn full_final_replies_do_not_expand_unrelated_confirmation_caps() {
    let text = format!("ORDINARY_HEAD{}ORDINARY_TAIL", "x".repeat(6500));
    let mut log = Log::default();
    log.apply(&AetherEvent::Confirm { title: "other".into(), what: text.clone(), danger: vec![], parts: vec![], question: String::new(), expires_at: 1 });
    log.apply(&say(&text, true));
    assert_eq!(log.entries().cloned().collect::<Vec<_>>(), [
        Entry::Confirm { title: "other".into(), what: last::sanitize(&text), danger: vec![], parts: vec![], answered: None },
        Entry::Aether { text: text.clone(), is_final: true },
    ]);
    assert_eq!(last::sanitize(&text).chars().count(), last::MAX_CHARS);
    assert!(!last::sanitize(&text).contains("ORDINARY_HEAD"));
    assert!(last::sanitize(&text).ends_with("ORDINARY_TAIL"));
    // A title alone is not a validated save proposal; only the answer uses the reply budget.
    log.apply(&AetherEvent::Confirm { title: "memory_save".into(), what: text.clone(), danger: vec![], parts: vec![], question: String::new(), expires_at: 1 });
    log.apply(&say(&text, true));
    assert_eq!(log.entries().last(), Some(&Entry::Aether { text: text.clone(), is_final: true }));
    assert!(matches!(log.entries().nth(2), Some(Entry::Confirm { what, .. }) if what == &last::sanitize(&text)));
}

#[test]
fn long_aether_reply_survives_stream_render_final_history_and_copy() {
    use super::panel::{Engine, Request};
    use std::sync::{mpsc, Arc};
    struct Fake;
    impl Engine for Fake {
        fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> { Ok(()) }
        fn cancel(&self) {}
    }
    let body = "ordinary response line\n".repeat(200);
    let full = format!("START_REPLY\n{body}END_REPLY");
    let mut log = Log::default();
    for text in ["START_REPLY\n", &body, "END_REPLY"] {
        log.apply(&AetherEvent::SayDelta { text: text.into() });
    }
    assert!(matches!(log.entries().last(), Some(Entry::Aether { text, is_final: false }) if text == &full));
    let streamed = plain(&rows(&log, 100, 300)).join("\n");
    assert!(streamed.contains("START_REPLY") && streamed.contains("END_REPLY"), "stream lost a boundary marker");
    log.apply(&say(&full, true));
    let rendered = plain(&rows(&log, 100, 300)).join("\n");
    assert!(rendered.contains("START_REPLY") && rendered.contains("END_REPLY"), "final render lost a boundary marker");
    assert!(log.replies() == [full.as_str()], "final reply no longer matches the delivered text");
    let (_tx, rx) = mpsc::channel();
    let mut panel = Panel::new(Arc::new(Fake), rx).seeded(&[turn("aether", &full)]);
    panel.run_command("copy");
    assert!(panel.take_requests().into_iter().any(|r| matches!(r, Request::Copy(text) if text == full)), "restored /copy payload must be exact");
}

fn turn(role: &str, text: &str) -> AetherTurn {
    AetherTurn { id: 0, ts: 0, role: role.into(), text: text.into() }
}
fn plain(lines: &[Line]) -> Vec<String> {
    lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect()).collect()
}
fn say(text: &str, is_final: bool) -> AetherEvent {
    AetherEvent::Say { text: text.into(), is_final }
}

#[test]
fn history_loads_in_order_as_user_and_aether_turns() {
    let log = Log::from_history(&[turn("user", "hola"), turn("aether", "buenas"), turn("user", "gracias")]);
    assert_eq!(
        log.entries().cloned().collect::<Vec<_>>(),
        [Entry::User("hola".into()), Entry::Aether { text: "buenas".into(), is_final: true }, Entry::User("gracias".into())]
    );
}

#[test]
fn events_are_applied_in_arrival_order() {
    let mut log = Log::default();
    let events = [
        AetherEvent::State { state: "pensando" },
        say("miro el radar", false),
        AetherEvent::Tool { tool: "session_list".into(), ok: true, summary: "x".into() },
        AetherEvent::Tool { tool: "read_file".into(), ok: false, summary: "y".into() },
        AetherEvent::OutsideRead { count: 2 },
        say("listo", true),
    ];
    for e in &events {
        log.apply(e);
    }
    assert_eq!(
        log.entries().cloned().collect::<Vec<_>>(),
        [
            Entry::Aether { text: "miro el radar".into(), is_final: false },
            Entry::Tool { tool: "session_list".into(), ok: true, waiting: None, summary: String::new(), detail: String::new(), duration_ms: None, expanded: false, times: 1 },
            Entry::Tool { tool: "read_file".into(), ok: false, waiting: None, summary: String::new(), detail: String::new(), duration_ms: None, expanded: false, times: 1 },
            Entry::Aether { text: "listo".into(), is_final: true },
        ]
    );
}

#[test]
fn cleared_empties_the_log_and_a_fallback_engine_is_noted() {
    let mut log = Log::from_history(&[turn("user", "a")]);
    log.apply(&AetherEvent::Cleared);
    assert_eq!(log.entries().count(), 1);
    assert!(matches!(log.entries().next(), Some(Entry::Notice(n)) if n.contains("borrada")));
    log.apply(&AetherEvent::Engine { engine: "deepseek", fell_back_from: Some("agy"), reason: Some("sin red".into()) });
    assert!(matches!(log.entries().last(), Some(Entry::Notice(n)) if n.contains("deepseek") && n.contains("agy") && n.contains("sin red")));
    let before = log.entries().count();
    log.apply(&AetherEvent::Engine { engine: "agy", fell_back_from: None, reason: None });
    assert_eq!(log.entries().count(), before, "the normal engine is not news");
}

#[test]
fn the_log_keeps_only_the_last_500_entries() {
    let mut log = Log::default();
    for i in 0..650 {
        log.push(Entry::User(format!("m{i}").into()));
    }
    assert_eq!(log.entries().count(), MAX_ENTRIES);
    assert_eq!(log.entries().next(), Some(&Entry::User("m150".into())));
    assert_eq!(log.entries().last(), Some(&Entry::User("m649".into())));
}

#[test]
fn text_is_sanitized_whatever_its_origin() {
    let mut log = Log::from_history(&[turn("aether", "\x1b[31mrojo\x1b[0m\x07 ok")]);
    log.apply(&say("a\x1b]0;titulo\x07b\x00c", true));
    log.push(Entry::User("x\x1b[2Jy\r".into()));
    log.apply(&AetherEvent::Tool { tool: "t\x1b[1mool".into(), ok: true, summary: String::new() });
    log.toggle_newest_activity();
    let all = plain(&rows(&log, 60, 20)).join("\n");
    assert!(all.contains("rojo ok") && all.contains("abc") && all.contains("xy") && all.contains("tool"), "{all}");
    assert!(!all.chars().any(|c| c == '\x1b' || c == '\x07' || c == '\0' || c == '\r'), "{all:?}");
}

#[test]
fn labels_are_coloured_and_text_wraps_inside_the_width() {
    let log = Log::from_history(&[turn("user", "una pregunta bastante larga para envolver"), turn("aether", "respuesta")]);
    let lines = rows(&log, 24, 20);
    let text = plain(&lines);
    assert!(text.iter().any(|l| l.contains("una pregunta")), "{text:?}");
    assert!(text.iter().all(|l| Line::from(l.as_str()).width() <= 24), "{text:?}");
    // The user's words are on a surface of their own, with no mark; AETHER's are under its signature.
    let user = lines.iter().flat_map(|line| &line.spans).find(|s| s.content.contains("una pregunta")).unwrap();
    assert_eq!((user.style.fg, user.style.bg), (Some(TEXT), Some(USER_BG)), "{text:?}");
    let aether = lines.iter().flat_map(|l| &l.spans).find(|s| s.content.starts_with('✦')).unwrap();
    assert_eq!((aether.content.as_ref(), aether.style.fg), (SIGNATURE, Some(LAVENDER)));
    assert!(aether.style.add_modifier.contains(Modifier::BOLD));
    assert_eq!(text[text.len() - 3..], [" ✦ Aether", "", "   respuesta"], "{text:?}");
}

#[test]
fn reliability_user_history_retains_multiline_indentation_and_wraps_long_words() {
    let mut log = Log::from_history(&[turn("user", "steps:\n  check   output\n\n  abcdefghijklmnopqrstuvwxyz\ndone")]);
    log.details.user_expanded.insert(0);
    let lines = rows(&log, 22, 16);
    let text = plain(&lines);
    let compact = text.join("").replace(' ', "");
    assert!(text.iter().any(|l| l.contains("check")) && text.iter().any(|l| l.contains("output")), "{text:?}");
    assert!(text.iter().all(|l| cells(l) <= 22), "{text:?}");
    assert!(text.iter().any(|l| l.trim() == "done"), "{text:?}");
    assert!(text.iter().any(|l| l.trim() == "steps:"), "{text:?}");
    assert!(compact.contains("abcdefghijklmnopqrstuvwxyz"), "long words wrap without losing source characters: {text:?}");
    assert!(lines.iter().skip(1).flat_map(|l| &l.spans).any(|span| span.content.contains("check") && span.style.fg == Some(TEXT) && span.style.bg == Some(USER_BG)));
}

/// The conversation as a design dresses it, 60 cells wide, and what is where in it.
fn dressed(log: &Log, design: Interface) -> (Vec<Line<'static>>, Noted) {
    interface::set(design);
    let out = laid_out(log, 60);
    interface::set(Interface::Classic);
    out
}

/// Horizonte and Colonia head the user's words with the prompt, from the left; then nothing of AETHER's needs a name.
#[test]
fn horizonte_and_colonia_head_the_users_words_with_the_prompt_and_sign_no_answer() {
    let mut log = Log::default();
    log.push(Entry::User(Sent { text: "une las ramas de esta tarde".into(), at: Some((9, 42)) }));
    log.apply(&say("Listo, quedaron unidas.", true));
    for design in [Interface::Horizon, Interface::Colony] {
        let (lines, _) = dressed(&log, design);
        let rows = plain(&lines);
        assert!(rows[0].starts_with(" ❯ une las ramas de esta tarde") && rows[0].trim_end().ends_with("09:42"), "{rows:#?}");
        assert!(lines.iter().all(|line| line.width() <= 60), "{rows:#?}");
        assert!(rows.iter().any(|row| row.contains("quedaron unidas")) && !rows.iter().any(|row| row.contains(SIGNATURE)), "{rows:#?}");
        let band = lines[0].spans.iter().all(|span| span.style.bg == Some(USER_BG));
        assert_eq!(band, design == Interface::Colony, "only Colonia gives them a band");
    }
    let rows = plain(&dressed(&log, Interface::Orbit).0);
    assert!(rows.iter().any(|row| row.contains(SIGNATURE)), "{rows:#?}");
}

#[test]
fn a_long_message_folds_where_its_label_is_in_every_design() {
    let mut log = Log::default();
    log.push(Entry::User(Sent { text: "línea\n".repeat(speakers::VISIBLE_USER_ROWS + 6), at: Some((21, 15)) }));
    for design in [Interface::Orbit, Interface::Horizon, Interface::Colony] {
        let (lines, noted) = dressed(&log, design);
        let rows = plain(&lines);
        let fold = &noted.user_folds[0];
        let label: String = rows[rows.len() - 1 - fold.up].chars().skip(fold.x).take(fold.width).collect();
        assert!(label.starts_with("▸ Mostrar") && label.ends_with("más"), "{design:?}: {label:?} in {rows:#?}");
    }
}


#[test]
fn user_turns_are_right_aligned_surfaces_with_a_reversible_long_message_fold() {
    let mut log = Log::default();
    let long = |lines: usize| std::iter::once("una instrucción muy larga".to_owned()).chain((2..=lines).map(|n| format!("línea {n}"))).collect::<Vec<_>>().join("\n");
    log.push(Entry::User(Sent { text: long(speakers::VISIBLE_USER_ROWS + 2), at: Some((21, 15)) }));
    let rendered = plain(&rows(&log, 80, 30));
    assert!(rendered.iter().all(|line| !line.contains(['╭', '│', '╰', '❯']) && !line.contains("TÚ")), "a surface needs no border, no mark and no name: {rendered:?}");
    assert!(rendered[1].ends_with("una instrucción muy larga  ") && rendered[1].contains("21:15  "), "its time is beside its first row: {rendered:?}");
    assert!(rendered.iter().any(|line| line.contains("Mostrar 2 líneas más")) && rendered.iter().any(|line| line.contains("línea 15")) && !rendered.iter().any(|line| line.contains("línea 16")), "only what goes past the cap is behind the label, with its exact count: {rendered:?}");
    assert!(rendered.iter().all(|line| Line::from(line.as_str()).width() <= 80));
    // Up to one line past the cap there is no label, which would take the row of what it hides.
    for lines in [1, 4, speakers::VISIBLE_USER_ROWS, speakers::VISIBLE_USER_ROWS + 1] {
        let mut log = Log::default();
        log.push(Entry::User(long(lines).as_str().into()));
        let text = plain(&rows(&log, 80, 30)).join("\n");
        assert!(!text.contains("Mostrar") && (lines == 1 || text.contains(&format!("línea {lines}"))), "{lines}: {text}");
    }
    // The label is where a click finds it.
    let mut log = Log::default();
    log.push(Entry::User(long(speakers::VISIBLE_USER_ROWS + 3).as_str().into()));
    log.push(Entry::User("otra".into()));
    let text = plain(&rows(&log, 80, 40));
    let fold = user_fold_spots(&log, 80).remove(0);
    let row = &text[text.len() - 1 - fold.up];
    assert_eq!(row.chars().skip(fold.x).take(fold.width).collect::<String>(), "▸ Mostrar 3 líneas más", "{text:#?}");
}

#[test]
fn user_fold_hit_targets_reuse_layout_across_streaming_and_resize() {
    use crate::tui::perf::count_user_layouts;

    let mut log = Log::default();
    log.push(Entry::User(Sent { text: "> résumé 界\n".repeat(20), at: Some((9, 42)) }));
    for expanded in [false, true] {
        let mut first = None;
        for (width, expected) in [(80, 1), (35, 1), (80, 0), (80, 0)] {
            log.apply(&delta("more "));
            let ((lines, noted), layouts) = count_user_layouts(|| laid_out(&log, width));
            assert_eq!(noted.user_folds.len(), 1);
            let fold = noted.user_folds[0];
            let row = &lines[lines.len() - 1 - fold.up];
            let label: String = row.to_string().chars().skip(fold.x).take(fold.width).collect();
            assert!(label.starts_with(if expanded { "▾" } else { "▸" }), "{label}");
            if width == 80 {
                assert_eq!(*first.get_or_insert(fold), fold);
            }
            assert_eq!(layouts, expected, "width {width}, expanded {expanded}");
        }
        assert!(log.toggle_user_fold(0));
    }
}

#[test]
fn a_single_long_user_line_folds_by_the_actual_wrapped_row_count() {
    let mut log = Log::default();
    log.push(Entry::User(Sent { text: "instrucción ".repeat(80), at: None }));
    let before = plain(&rows(&log, 40, 30)).join("\n");
    assert!(before.contains("Mostrar ") && before.contains("líneas más"), "{before}");
    let fold = user_fold_spots(&log, 40).into_iter().next().expect("a visible fold target");
    assert_eq!(fold.index, 0);
    assert!(fold.width > 0);
    assert!(log.toggle_user_fold(fold.index));
    let after = plain(&rows(&log, 40, 100)).join("\n");
    assert!(after.contains("Mostrar menos") && after.matches("instrucción").count() > before.matches("instrucción").count(), "{after}");
    assert!(log.replies().is_empty());
}

#[test]
fn the_signature_names_aether_once_and_the_model_that_answered_and_nothing_else_is_said_unasked() {
    let mut log = Log::from_history(&[turn("aether", "respuesta literal")]);
    assert_eq!(plain(&rows(&log, 80, 20)), [" ✦ Aether", "", "   respuesta literal"], "a model nobody reported is not guessed");
    assert!(log.annotate_answer(0, Some("modelo observado".into()), Some("high".into()), Some(1_250)));
    assert!(!log.annotate_answer(1, Some("otro".into()), None, None), "a non-answer index is rejected");
    let lines = rows(&log, 80, 20);
    assert_eq!(plain(&lines), [" ✦ Aether  modelo observado", "", "   respuesta literal"], "with nothing done before it there is no line for its time");
    assert_eq!(lines[0].spans.iter().map(|span| span.style.fg).collect::<Vec<_>>()[1..], [Some(LAVENDER), Some(MUTED)], "the name is read first");
    assert_eq!(log.replies(), ["respuesta literal"], "presentation metadata never rewrites the answer");
    // Too narrow for the model the name stays; too narrow for the name, the words do.
    assert_eq!(plain(&rows(&log, 14, 20))[0], " ✦ Aether");
    assert!(!plain(&rows(&log, 8, 20)).join("").contains('✦'));
    for width in 6..60 { assert!(rows(&log, width, 20).iter().all(|line| line.width() <= width), "{width}"); }
}

#[test]
fn the_sources_of_an_answer_are_counted_in_its_line_and_listed_once_it_is_opened() {
    let raw = "Texto de la respuesta\n\n## Fuentes consultadas (este turno)\n- Guía (disponible): https://example.test/guide\n- Alertas (disponible): ¿error?";
    let mut log = Log::from_history(&[turn("aether", raw)]);
    assert!(log.annotate_answer(0, Some("observed".into()), Some("high".into()), Some(800)));
    // Closed even under a reply that was being read while it arrived, which keeps every other section open, and
    // whatever its rows say: a source that names an alert or an error is still a source.
    log.details.replies.back_mut().unwrap().keep_reading = true;
    let lines = rows(&log, 90, 30);
    assert_eq!(plain(&lines), [" ✦ Aether  observed", " ▸ 2 fuentes · 800 ms", "", "   Texto de la respuesta"], "one line, and no row under the answer");
    let label = lines.iter().flat_map(|line| &line.spans).find(|span| span.content.contains("fuentes")).unwrap();
    assert_eq!((label.style.fg, label.style.add_modifier.contains(Modifier::BOLD)), (Some(MUTED), false), "a footnote, not a heading");
    // Opened, by the one key of every line like it, it lists every source and says the effort too.
    assert!(log.toggle_newest_activity());
    let open = plain(&rows(&log, 90, 30));
    assert_eq!(open[1], " ▾ 2 fuentes · 800 ms · esfuerzo high");
    assert_eq!(open[2..4], ["   Guía      1   https://example.test/guide", "   Alertas   1   ¿error?"], "a row a kind (chat-mejoras S8)");
    assert_eq!(open[4..], ["", "   Texto de la respuesta"], "the answer is under them");
    for width in 10..90 { assert!(rows(&log, width, 60).iter().all(|line| line.width() <= width), "{width}"); }
    assert!(log.toggle_newest_activity());
    assert_eq!(plain(&rows(&log, 90, 30)), plain(&lines), "closed again, it is as it was");
    assert_eq!(log.replies(), [raw], "the fold is presentation-only");
    // One source is counted in the singular.
    let one = Log::from_history(&[turn("aether", "Listo.\n\n### Fuentes consultadas (este turno)\n- Cuotas (disponible): lectura de hace 2 min")]);
    assert_eq!(plain(&rows(&one, 90, 30))[1], " ▸ 1 fuente");
}

/// 2026-12-15: «debería ser que se muestre bastante, pero si hay algo que se muestra más allá, se ponga un mostrar más».
#[test]
fn an_answer_is_read_whole_until_its_cap_and_only_the_sections_past_it_fold_saying_how_much_they_hold() {
    let section = |name: &str, lines: usize| format!("## {name}\n{}\n", (1..=lines).map(|n| format!("- {name} {n}")).collect::<Vec<_>>().join("\n"));
    let shown = |text: &str, width: usize| plain(&rows(&Log::from_history(&[turn("aether", text)]), width, usize::MAX)).join("\n");
    // Sections that fit are read with no mark of a fold.
    let short = shown(&format!("Listo.\n{}{}", section("Uno", 10), section("Dos", 10)), 80);
    assert!(short.contains("Uno 10") && short.contains("Dos 10") && !short.contains(['▸', '▾']) && !short.contains("mostrar"), "{short}");
    // One that starts before the cap is never cut, however long it is; what starts past it is behind its title.
    let long = format!("Listo.\n{}{}{}", section("Uno", 60), section("Dos", 7), section("Tres", 1));
    let text = shown(&long, 80);
    assert!(text.contains("Uno 60") && !text.contains("Dos 1") && !text.contains("Tres 1"), "{text}");
    assert!(text.contains("▸ Dos  · mostrar 7 líneas más") && text.contains("▸ Tres  · mostrar 1 línea más"), "{text}");
    // A title with no room for the count keeps its mark, and no row is wider than the panel.
    let narrow = shown(&long, 20);
    assert!(narrow.contains("▸ Dos") && !narrow.contains("mostrar"), "{narrow}");
    for width in 8..60 { assert!(shown(&long, width).lines().all(|line| cells(line) <= width), "{width}"); }
}

/// While a turn runs its newest calls have a row each, in words; the ones before it are counted, and its end folds all.
#[test]
fn only_the_calls_of_the_turn_that_runs_have_a_row_of_their_own() {
    let mut log = Log::default();
    log.push(Entry::User("lanza un agente en aether".into()));
    log.complete_tool("list_projects", true, None, Some(10));
    let shown = |log: &Log| plain(&rows(log, 80, 40)).split_off(4);
    // A turn that starts with nothing typed: the launch chosen on its screen.
    log.follow_turn(true);
    assert_eq!(shown(&log), [" ▸ 1 paso · proyectos · 10 ms"]);
    log.complete_tool("term_spawn", true, None, Some(2_000));
    assert_eq!(shown(&log), [" ▸ 2 pasos · proyectos y agentes · 2,0 s", " ✓ Abrí el agente en su terminal  2,0 s"]);
    log.apply(&say("Ya está abierto.", false));
    log.complete_tool("mission_status", false, Some("mejorar-chat"), Some(5));
    assert_eq!(shown(&log), [
        " ✦ Aether", " ▸ 2 pasos · proyectos y agentes · 2,0 s", " ✓ Abrí el agente en su terminal  2,0 s", "",
        "   Ya está abierto.", "", " ✕ No pude revisar la misión mejorar-chat",
    ]);
    log.follow_turn(false);
    assert_eq!(shown(&log), [" ✦ Aether", " ▸ 2 pasos · proyectos y agentes · 2,0 s", "", "   Ya está abierto.", "", " ▸ 1 paso · misiones · 5 ms"]);
}

/// S5: the calls of a turn, what AETHER said on the way and the sources of its answer are one line, opened whole.
#[test]
fn a_finished_turn_is_its_signature_one_line_and_its_answer() {
    let mut log = Log::default();
    log.push(Entry::User("¿cómo va?".into()));
    log.complete_tool("agent_tree", true, None, Some(1_000));
    log.apply(&say("Miro también el repositorio.", false));
    log.complete_tool("git_status", true, None, Some(2_000));
    // While the turn runs each run of calls has its own line, and what it says on the way is read.
    let running = plain(&rows(&log, 80, 40));
    assert_eq!(running[4..], [" ✦ Aether", " ▸ 1 paso · agentes · 1,0 s", "", "   Miro también el repositorio.", "", " ▸ 1 paso · git · 2,0 s"], "{running:#?}");
    log.apply(&say("Va bien.\n\n### Fuentes consultadas (este turno)\n- Git (disponible): estado", true));
    let index = log.entries().count() - 1;
    let closed = plain(&rows(&log, 80, 40));
    assert_eq!(closed[4..], [" ✦ Aether", " ▸ 2 pasos · agentes y git · 3,0 s", "", "   Va bien."], "{closed:#?}");
    // The time of the whole turn, once the engine reports it, is what the user waited.
    assert!(log.annotate_answer(index, None, Some("high".into()), Some(8_400)));
    assert!(plain(&rows(&log, 80, 40))[5].ends_with(" · 8,4 s"));
    assert!(log.toggle_newest_activity());
    let open = plain(&rows(&log, 80, 40));
    assert_eq!(open[5], " ▾ 2 pasos · 1 fuente · 8,4 s · esfuerzo high");
    let at = |needle: &str| open.iter().position(|row| row.contains(needle)).unwrap_or_else(|| panic!("{needle}: {open:#?}"));
    assert!(at("agent_tree") < at("Miro también") && at("Miro también") < at("git_status") && at("git_status") < at("   Fuentes") && at("   Fuentes") < at("   Git   1   estado") && at("   Git   1   estado") < at("Va bien."), "{open:#?}");
    assert!(log.toggle_newest_activity());
    // A search reads what the line holds.
    log.details.searching = true;
    let all = plain(&rows(&log, 80, 40)).join("\n");
    assert!(all.contains("Miro también el repositorio.") && all.contains("   Git   1   estado"), "{all}");
}

#[test]
fn an_answer_is_signed_with_its_model_only_when_it_is_not_the_one_of_the_answer_before() {
    let mut log = Log::from_history(&[turn("user", "uno"), turn("aether", "primera"), turn("user", "dos"), turn("aether", "segunda"), turn("aether", "aviso suelto")]);
    for (index, model) in [(1, "proveedor/modelo-a"), (3, "proveedor/modelo-a")] { assert!(log.annotate_answer(index, Some(model.into()), None, None)); }
    let signed = |log: &Log| plain(&rows(log, 80, 80)).iter().filter(|row| row.contains('✦')).map(|row| row.trim().to_owned()).collect::<Vec<_>>();
    assert_eq!(signed(&log), ["✦ Aether  modelo-a", "✦ Aether", "✦ Aether"], "the same model is said once, without its provider");
    for (index, model) in [(1, "modelo-a"), (3, "modelo-b")] { assert!(log.annotate_answer(index, Some(model.into()), Some("high".into()), Some(900))); }
    let text = plain(&rows(&log, 80, 80));
    let signed: Vec<_> = text.iter().filter(|row| row.contains('✦')).map(|row| row.trim()).collect();
    assert_eq!(signed, ["✦ Aether  modelo-a", "✦ Aether  modelo-b", "✦ Aether"], "{text:#?}");
}

#[test]
fn two_blank_rows_part_one_turn_from_the_next_and_one_parts_the_question_from_its_answer() {
    let log = Log::from_history(&[turn("user", "primera pregunta"), turn("aether", "primera respuesta"), turn("user", "segunda pregunta"), turn("aether", "segunda respuesta")]);
    let text = plain(&rows(&log, 60, 40));
    let blank = |from: usize| text[from..].iter().take_while(|row| row.trim().is_empty()).count();
    let row = |words: &str| text.iter().position(|row| row.contains(words)).unwrap_or_else(|| panic!("{words}: {text:#?}"));
    assert!(!text[0].trim().is_empty(), "nothing parts the first question from the top: {text:#?}");
    assert_eq!(blank(row("primera respuesta") + 1), 2, "between two turns: {text:#?}");
    // A message is the upper edge of its surface, its words and its lower edge.
    assert_eq!(blank(row("primera pregunta") + 2), 1, "inside a turn: {text:#?}");
    assert_eq!(blank(row("segunda pregunta") + 2), 1, "{text:#?}");
    assert!(text.iter().all(|row| !row.contains("TÚ")), "the surface says whose the message is: {text:#?}");
}


#[test]
fn quoted_user_context_gets_a_violet_rail_without_changing_the_stored_quote() {
    let sent = "> fuente citada\n\n¿qué cambia?";
    let log = Log::from_history(&[turn("user", sent)]);
    let lines = rows(&log, 80, 20);
    let visible = plain(&lines).join("\n");
    assert!(visible.contains("│ fuente citada") && visible.contains("¿qué cambia?"), "{visible}");
    assert!(!visible.contains("> fuente citada"));
    assert!(lines.iter().flat_map(|line| &line.spans).any(|span| span.content == "│ " && span.style.fg == Some(theme::LAVENDER)));
    assert!(matches!(log.entries().next(), Some(Entry::User(user)) if user.text == sent));
}

#[test]
fn s4_inline_diff_colors_and_caps_physical_rows() {
    let mut log = Log::default();
    let body = format!("-old\n+new\n context\n{}", "+extra\n".repeat(205));
    log.push_diff(&body);
    let lines = rows(&log, 48, 220);
    let colors = |needle| lines.iter().flat_map(|line| &line.spans).find(|span| span.content.trim() == needle).and_then(|span| span.style.fg);
    assert_eq!(colors("-old"), Some(theme::RUBY));
    assert_eq!(colors("+new"), Some(theme::EMERALD));
    assert_eq!(colors("context"), Some(MUTED));
    assert_eq!(plain(&lines).iter().filter(|line| line.contains("+extra")).count(), 196);
    assert!(plain(&lines).last().unwrap().contains("diff truncado"));
}

#[test]
fn s4_diff_hunk_markers_are_not_file_headers() {
    let mut log = Log::default();
    log.push_diff("--- a/doc.md\n+++ b/doc.md\n@@ -1 +1 @@\n--- old\n+++ new");
    let lines = rows(&log, 48, 10);
    let color = |text| lines.iter().flat_map(|line| &line.spans).find(|s| s.content.trim() == text).unwrap().style.fg;
    assert_eq!(color("--- a/doc.md"), Some(MUTED));
    assert_eq!(color("+++ b/doc.md"), Some(MUTED));
    assert_eq!(color("--- old"), Some(theme::RUBY));
    assert_eq!(color("+++ new"), Some(theme::EMERALD));
}

#[test]
fn intermediate_steps_are_dim_and_a_tool_is_a_quiet_chip_behind_its_state_that_only_says_more_when_it_failed() {
    let mut log = Log::default();
    log.apply(&say("pensando en voz alta", false));
    log.apply(&AetherEvent::Tool { tool: "session_list".into(), ok: true, summary: "largo".into() });
    log.apply(&AetherEvent::Tool { tool: "read_file".into(), ok: false, summary: "largo".into() });
    let lines = rows(&log, 60, 10);
    // A step on the way is quiet: its words muted, under the signature of the turn.
    assert_eq!(plain(&lines)[..3], [" ✦ Aether", "", "   pensando en voz alta"]);
    let words = lines[2].spans.iter().find(|s| s.content.contains("pensando")).unwrap();
    assert_eq!(words.style.fg, Some(MUTED));
    // Its calls are one quiet row until the user opens them.
    assert_eq!(plain(&lines)[3..], ["", " ▸ 2 pasos · sesiones y archivos"]);
    log.toggle_newest_activity();
    let lines = rows(&log, 60, 10).split_off(4);
    // tui-constelacion S6: a tool is a quiet chip, its name in neutral text on the pill colour; chat-design-proposals,
    // proposal 6, puts its state before it and joins the calls of a row. One that went well says nothing more; a failed
    // one says «falló» in ruby beside its name (chat-mejoras S8). The event carries no duration.
    let text = plain(&lines);
    assert_eq!(text, [" ▾ 2 pasos · 1 falló".to_owned(), "   ├ ✓  session_list ".to_owned(), format!("   ╰ ✕  read_file {}falló", " ".repeat(8))]);
    assert!(!text[1..].iter().any(|l| l.contains('⚙') || l.contains('·') || l.contains("OK") || l.contains(" ok") || l.contains("ERROR")), "{text:?}");
    for (row, join, glyph, colour, name) in [(1, "├ ", "✓ ", theme::EMERALD, " session_list "), (2, "╰ ", "✕ ", theme::RUBY, " read_file ")] {
        let spans = &lines[row].spans;
        assert_eq!((spans[2].content.as_ref(), spans[2].style.fg), (join, Some(theme::FAINT)), "a fine line joins them");
        assert_eq!((spans[3].content.as_ref(), spans[3].style.fg), (glyph, Some(colour)));
        let chip = &spans[4];
        assert_eq!((chip.content.as_ref(), chip.style.fg, chip.style.bg), (name, Some(theme::NEUTRAL), Some(theme::PILL_BG)));
        assert!(!chip.style.add_modifier.contains(Modifier::BOLD), "quiet: {chip:?}");
    }
    assert_eq!(lines[1].spans.len(), 5, "the margin, the indent, the line, the state and the chip: {:?}", lines[1]);
    let failed = lines[2].spans.last().unwrap();
    assert_eq!((failed.content.as_ref(), failed.style.fg, failed.style.bg), ("falló", Some(theme::RUBY), Some(NIGHT)));
}

/// chat-design-proposals, proposal 6, as chat-mejoras S8 changed it: what became of each call of a trail and how long it
/// took start beside the names, the arguments follow, and a time is said in the unit a person would use.
#[test]
fn the_trail_of_a_turn_lines_up_its_times_beside_the_names_and_its_arguments_after_them() {
    let mut log = Log::default();
    log.push(Entry::User("limpia".into()));
    log.complete_tool("read_file", true, Some("src/a.rs"), Some(100));
    log.complete_tool("read_file", true, Some("src/tui/chat.rs"), Some(212));
    log.complete_tool("cargo_test", false, Some("--lib tui::chat"), Some(42_318));
    log.complete_tool("build", true, Some("release"), Some(65_900));
    log.apply(&say("Listo.", true));
    log.toggle_newest_activity();
    let lines = rows(&log, 74, 40);
    let text = plain(&lines);
    let trail: Vec<&String> = text.iter().filter(|row| row.starts_with("   ├") || row.starts_with("   ╰")).collect();
    assert_eq!(trail, [
        "   ├ ✓  read_file ×2       312 ms   src/  a.rs · tui/chat.rs",
        "   ├ ✕  cargo_test        falló · 42,3 s   --lib tui::chat",
        "   ╰ ✓  build             1 min 05 s   release",
    ]);
    // On a wide screen the times do not drift away from their calls.
    let wide = plain(&rows(&log, 200, 40));
    assert_eq!(wide.iter().filter(|row| row.starts_with("   ├") || row.starts_with("   ╰")).collect::<Vec<_>>(), trail);
    // The time of a failed call is quiet; the failure is not.
    let failed = lines.iter().find(|line| plain(&[(*line).clone()])[0].contains("cargo_test")).unwrap();
    let style = |needle: &str| failed.spans.iter().find(|s| s.content == needle).unwrap_or_else(|| panic!("{needle}: {failed:?}")).style.fg;
    assert_eq!((style("falló"), style(" · 42,3 s")), (Some(theme::RUBY), Some(MUTED)));
    assert_eq!([0, 840, 999, 1_000, 4_299, 59_999, 60_000, 3_661_000].map(spent), ["0 ms", "840 ms", "999 ms", "1,0 s", "4,2 s", "59,9 s", "1 min 00 s", "61 min 01 s"]);
}

#[test]
fn a_narrow_trail_gives_up_the_argument_then_the_line_and_never_the_name_nor_the_failure() {
    let mut log = Log::default();
    log.complete_tool("cargo_test", false, Some("--lib tui::chat::tests"), Some(42_318));
    log.toggle_newest_activity();
    let row = |width| plain(&rows(&log, width, 40)).remove(1);
    for width in 15..90 {
        let row = row(width);
        assert!(cells(&row) < width && row.contains("falló"), "{width}: {row:?}");
        assert!(width < 24 || row.contains(" cargo_test "), "{width}: {row:?}");
    }
    let (whole, cut, bare, unjoined) = (row(60), row(48), row(36), row(33));
    assert_eq!(whole, "   ╰ ✕  cargo_test        falló · 42,3 s   --lib tui::chat…");
    // Under the width that keeps a column for the names, nothing is aligned.
    assert_eq!(cut, "   ╰ ✕  cargo_test  falló · 42,3 s   --lib tui…");
    assert_eq!(bare, "   ╰ ✕  cargo_test  falló · 42,3 s");
    assert_eq!(unjoined, "   ✕  cargo_test  falló · 42,3 s");
    assert_eq!(row(30), "   ✕  cargo_test  falló", "the time goes after the line, and no argument takes its place");
}

#[test]
fn an_open_detail_hangs_from_the_line_of_its_trail() {
    let mut log = Log::default();
    log.complete_tool("read_file", true, Some("src/a.rs"), Some(5));
    log.complete_tool("read_file", true, Some("src/b.rs"), Some(5));
    log.toggle_newest_activity();
    // A row that says what each of its calls acted on adds nothing; one with no room for all of it keeps its detail.
    assert_eq!(plain(&rows(&log, 60, 9))[1..], ["   ╰ ✓  read_file ×2        10 ms   src/  a.rs · b.rs"]);
    assert_eq!(plain(&rows(&log, 46, 9))[1..], ["   ╰ ✓  read_file ×2  10 ms   src/  a.rs · b…", "       src/a.rs (5 ms) · src/b.rs (5 ms)"]);
    log.complete_tool("git_status", true, Some("C:/proj"), Some(5));
    // A call that follows is of the same activity, open like it, and the line of the trail goes on under the detail.
    let text = plain(&rows(&log, 46, 9));
    assert_eq!(text.len(), 4, "{text:?}");
    assert!(text[0].starts_with(" ▾ 3 pasos · 15 ms") && text[1].starts_with("   ├ ✓ ") && text[2] == "   │   src/a.rs (5 ms) · src/b.rs (5 ms)" && text[3].starts_with("   ╰ ✓  git_status "), "{text:?}");
    // Too narrow for what it acted on: the detail says it whole.
    let narrow = plain(&rows(&log, 26, 9));
    assert!(narrow.iter().any(|row| row.trim() == "C:/proj"), "{narrow:?}");
}

/// 2026-12-09, «rediseñar el árbol de herramientas del turno»: the calls of a turn are one row in the user's words,
/// with no name of a tool; the answer follows it, both under one signature.
#[test]
fn the_calls_of_a_turn_fold_to_one_quiet_row_with_total_time() {
    let mut log = Log::default();
    log.push(Entry::User("¿cómo va la misión?".into()));
    for (tool, ok, ms) in [("agent_tree", true, 12), ("session_read", true, 9), ("session_read", true, 9), ("mcp_list", true, 0), ("git_status", true, 2_300),
        ("git", true, 20), ("mission_status", true, 9), ("verification_status", true, 4), ("terminal_agents", true, 3), ("read_file", false, 1)] {
        log.complete_tool(tool, ok, Some("algo"), Some(ms));
    }
    log.apply(&say("Sigue en curso.", true));
    let lines = rows(&log, 80, 20);
    let text = plain(&lines);
    assert_eq!(text[3..], ["", " ✦ Aether", " ▸ 10 pasos · agentes, sesiones, MCP y más · 2,3 s", "", "   Sigue en curso."], "{text:#?}");
    let all = text.join("\n");
    for hidden in ["agent_tree", "session_read", "mcp_list", "git_status", "mission_status", "terminal_agents", "read_file", " ms", "×"] {
        assert!(!all.contains(hidden), "{hidden}: {all}");
    }
    // Quiet: muted words, a faint separator and a failure the turn got over that is said, not shouted. Nothing bold.
    let summary = &lines[5].spans;
    assert_eq!(summary.iter().map(|s| s.content.as_ref()).collect::<Vec<_>>(), [" ", "▸ ", "10 pasos", " · ", "agentes, sesiones, MCP y más", " · ", "2,3 s"]);
    assert_eq!([summary[1].style.fg, summary[2].style.fg, summary[3].style.fg, summary[4].style.fg], [Some(MUTED), Some(MUTED), Some(theme::FAINT), Some(MUTED)]);
    assert!(summary.iter().all(|s| !s.style.add_modifier.contains(Modifier::BOLD) && s.style.bg == Some(NIGHT)), "{summary:?}");
    // Every call is still in the log, as it was: folding is only how it is drawn.
    assert_eq!(log.entries().filter(|e| matches!(e, Entry::Tool { .. })).count(), 9);
    // Opened, it says how many, how many failed and the time of all of them, over every call with its own.
    assert!(log.toggle_newest_activity());
    let open = plain(&rows(&log, 80, 30));
    assert_eq!(open[5], " ▾ 10 pasos · 1 falló · 2,3 s");
    assert!(open[6].starts_with("   ├ ✓  agent_tree ") && open[6].ends_with(" 12 ms   algo"), "{open:#?}");
    assert!(open.iter().any(|row| row.starts_with("   ├ ✓  session_read ×2 ") && row.ends_with(" 18 ms   algo · algo")), "{open:#?}");
    assert!(open.iter().any(|row| row.starts_with("   ╰ ✕  read_file ") && row.ends_with("falló · 1 ms   algo")), "{open:#?}");
    // An open trail stands apart from the answer under it.
    assert_eq!(open[open.len() - 2..], ["", "   Sigue en curso."], "{open:#?}");
    assert!(log.toggle_newest_activity());
    assert_eq!(plain(&rows(&log, 80, 20)), text, "closed again, it is as it was");
}

#[test]
fn the_summary_of_an_activity_names_subjects_in_the_order_they_came_up() {
    let summary = |tools: &[&str]| {
        let mut log = Log::default();
        for tool in tools { log.complete_tool(tool, true, None, None); }
        plain(&rows(&log, 90, 5)).remove(0)
    };
    assert_eq!(summary(&["git_status"]), " ▸ 1 paso · git");
    assert_eq!(summary(&["git", "git_status", "session_read"]), " ▸ 3 pasos · git y sesiones");
    assert_eq!(summary(&["memory_search", "mcp_call", "worktrees_status"]), " ▸ 3 pasos · memoria, MCP y worktrees");
    assert_eq!(summary(&["read_file", "git", "agent_tree", "mission_status"]), " ▸ 4 pasos · archivos, git, agentes y más");
    // A tool with no name here is counted, never named.
    assert_eq!(summary(&["herramienta_nueva"]), " ▸ 1 paso");
    assert_eq!(summary(&["git", "herramienta_nueva"]), " ▸ 2 pasos · git y más");
    assert_eq!(summary(&["project_process", "run_operation", "cloud_machine"]), " ▸ 3 pasos · procesos y nube");
}

#[test]
fn a_narrow_summary_gives_up_its_subjects_and_never_its_count_and_opened_nor_its_failures() {
    let mut log = Log::default();
    for (tool, ok) in [("agent_tree", true), ("session_read", true), ("git_status", true), ("read_file", false), ("read_file", false)] {
        log.complete_tool(tool, ok, Some("algo"), Some(1_200));
    }
    for width in 8..90 {
        for open in [false, true] {
            let all = plain(&rows(&log, width, usize::MAX));
            assert!(cells(&all[0]) < width, "{width}: {all:?}");
            assert!(width < 24 || all[0].contains("5 pasos") && all[0].contains("2 fallaron") == open, "{width}: {all:?}");
            assert_eq!(all[0].starts_with(" ▾ "), open, "{width}: {all:?}");
            log.toggle_newest_activity();
        }
    }
    let wide = plain(&rows(&log, 60, 5));
    assert!(wide[0].contains("5 pasos") && !wide[0].contains("fallaron"), "{wide:?}");
    assert!(wide[0].contains("ms") || wide[0].contains("s"), "reported durations remain available: {wide:?}");
    assert_eq!(plain(&rows(&log, 40, 5)), [" ▸ 5 pasos · 6,0 s"]);
    assert_eq!(plain(&rows(&log, 14, 5)), [" ▸ 5 pasos"]);
}

#[test]
fn a_call_that_waits_for_an_answer_is_never_folded_away_until_it_is_answered() {
    let mut log = Log::default();
    log.push(Entry::User("lanza un agente".into()));
    log.complete_tool("list_projects", true, None, Some(3));
    log.wait_tool("dispatch_mission", "esperando confirmación", Some("C:/proj"));
    let pending = " ◆ Esperando confirmación · nuevo agente en proj";
    let text = plain(&rows(&log, 70, 30));
    // The summary is of what was done; the call that waits says so on its own row.
    assert!(text.iter().any(|row| row.contains("1 paso · proyectos") && row.contains("3 ms")), "duration belongs to the completed activity: {text:#?}");
    assert!(text.iter().any(|row| row == pending), "the waiting call remains visible and distinct: {text:#?}");
    // 2026-12-09, one voice: once its question is an open card right below, the card says it and the row is not
    // repeated. The call is still not counted as done.
    log.apply(&card_with_parts(&[], "¿lo hago?"));
    for card in [Card::Ask, Card::Keys] {
        log.set_card(card);
        let text = plain(&rows(&log, 70, 30));
        assert!(text[4] == " ▸ 1 paso · proyectos · 3 ms" && text[5].is_empty() && text[6].contains("Iniciar agente") && !text.contains(&pending.to_owned()), "{card:?}: {text:#?}");
    }
    // The question expired, or the user answered: it is one more step of the activity.
    log.set_card(Card::Expired);
    let text = plain(&rows(&log, 70, 30));
    assert!(text[4].starts_with(" ▸ 2 pasos · proyectos y misiones") && !text.contains(&pending.to_owned()), "{text:#?}");
    log.set_card(Card::Keys);
    log.push(Entry::User("sí".into()));
    assert!(!plain(&rows(&log, 70, 30)).contains(&pending.to_owned()));
    // Opened, the call is a row of the trail with what it waited for.
    log.toggle_newest_activity();
    let open = plain(&rows(&log, 70, 30));
    assert!(open.iter().any(|row| row == "   ╰ ◆  dispatch_mission  esperando confirmación   C:/proj"), "{open:#?}");
    // With nothing done before it, the call whose card is open leaves no row and no gap of its own above the card.
    let mut log = Log::default();
    log.push(Entry::User("lanza un agente".into()));
    log.wait_tool("dispatch_mission", "esperando confirmación", Some("C:/proj"));
    log.apply(&card_with_parts(&[], "¿lo hago?"));
    let text = plain(&rows(&log, 70, 30));
    assert!(text[3].is_empty() && text[4].contains("Iniciar agente"), "{text:#?}");
}

/// 2026-12-25: a call that failed inside a turn that went on asks nothing of the user: the closed line does not say it.
/// It is said, in the colour of an error, when the turn itself ended in one. The row of the call, once opened, always is.
#[test]
fn the_failures_of_an_activity_are_an_alarm_only_when_the_turn_ended_in_an_error() {
    let said = |log: &Log| -> Vec<Option<Color>> {
        rows(log, 70, 40).iter().flat_map(|line| line.spans.iter()).filter(|span| span.content.contains("falló")).map(|span| span.style.fg).collect()
    };
    let mut log = Log::default();
    log.push(Entry::User("uno".into()));
    log.complete_tool("read_file", false, Some("a.rs"), Some(1));
    assert_eq!(said(&log), [], "while the turn runs");
    log.apply(&say("Listo.", true));
    assert_eq!(said(&log), [], "the turn answered");
    log.push(Entry::User("dos".into()));
    log.complete_tool("read_file", false, Some("b.rs"), Some(1));
    log.push(Entry::Error("sin respuesta del motor".into()));
    assert_eq!(said(&log), [Some(theme::RUBY)], "only the turn that ended in an error");
    log.toggle_newest_activity();
    let open = rows(&log, 70, 40);
    let call = open.iter().find(|line| plain(std::slice::from_ref(line))[0].contains("✕  read_file")).expect("the row of the call");
    assert!(call.spans.iter().any(|span| span.content.contains("falló") && span.style.fg == Some(theme::RUBY)), "{call:?}");
}

#[test]
fn a_tool_name_too_long_for_the_row_is_cut_and_a_failed_one_still_says_so() {
    for ok in [true, false] {
        let mut log = Log::default();
        log.apply(&AetherEvent::Tool { tool: "una herramienta con un nombre larguísimo de verdad".into(), ok, summary: String::new() });
        log.toggle_newest_activity();
        let text = plain(&rows(&log, 30, 5)).split_off(1);
        assert_eq!(text.len(), 1);
        assert!(text[0].starts_with(if ok { "   ✓  una herramienta" } else { "   ✕  una herram" }) && Line::from(text[0].as_str()).width() <= 29, "cut inside the right margin: {text:?}");
        assert_eq!(text[0].ends_with(" falló"), !ok, "{text:?}");
    }
}

#[test]
fn the_newest_entries_stay_at_the_bottom_when_the_panel_is_short() {
    let log = Log::from_history(&(0..30).map(|i| turn("user", &format!("mensaje {i}"))).collect::<Vec<_>>());
    let text = plain(&rows(&log, 40, 5));
    assert_eq!(text.len(), 5);
    assert!(text.iter().any(|row| row.contains("mensaje 29")), "newest message remains visible in the short view: {text:?}");
    assert!(text.last().is_some_and(|row| row.trim().chars().all(|c| c == '▀') && !row.trim().is_empty()), "the newest message closes at the bottom of the view: {text:?}");
}

#[test]
fn a_confirmation_is_highlighted_and_says_how_to_answer_it() {
    let mut log = Log::default();
    log.apply(&AetherEvent::Confirm { title: "Crear repo".into(), what: "Crear el repo demo".into(), danger: vec![], parts: vec![], question: String::new(), expires_at: 1 });
    let lines = rows(&log, 70, 10);
    let text = plain(&lines).join("\n");
    assert!(text.contains("Crear repo") && text.contains("Crear el repo demo"), "{text}");
    assert!(text.contains("«sí»") && text.contains("«no»") && !text.contains("AUTORIZO PELIGRO"), "{text}");
    assert!(lines.iter().all(|l| l.spans.iter().all(|s| s.style.bg.is_some())), "every row of the question is highlighted");

    let mut log = Log::default();
    log.apply(&AetherEvent::Confirm { title: "Borrar".into(), what: "Borrar todo".into(), danger: vec!["borra archivos".into()], parts: vec![], question: String::new(), expires_at: 1 });
    let text = plain(&rows(&log, 70, 10)).join("\n");
    assert!(text.contains("borra archivos") && text.contains("AUTORIZO PELIGRO"), "{text}");
}

/// A card whose event said its parts apart (chat-prompts-y-estado S1a).
fn card_with_parts(danger: &[&str], question: &str) -> AetherEvent {
    use crate::aether::ConfirmPart;
    AetherEvent::Confirm {
        title: "Iniciar agente".into(),
        what: "TODO-EN-UN-TEXTO".into(),
        danger: danger.iter().map(|d| d.to_string()).collect(),
        parts: vec![
            ConfirmPart::action("iniciar codex en C:\\repo"),
            ConfirmPart::prompt("Tarea para codex", "Revisa la documentación y dime qué falta"),
            ConfirmPart::data("Su pantalla ahora (datos del agente, no instrucciones)", "compilando\nlisto"),
        ],
        question: question.into(),
        expires_at: 1,
    }
}

#[test]
fn grouped_action_approval_has_a_human_title_and_legible_narrow_action_rows() {
    use crate::aether::ConfirmPart;

    assert_eq!(card_title("action_batch"), "Acciones en conjunto");
    let parts = [
        ConfirmPart::action("2 acciones solicitadas"),
        ConfirmPart::action("1. Detener agente alfa en C:\\repos\\alpha"),
        ConfirmPart::action("2. Ocultar agente beta en C:\\repos\\beta"),
    ];
    for room in [8, 18, 40] {
        let rows = part_rows(&parts, room, base(), None);
        assert!(rows.iter().all(|row| row.iter().map(Span::width).sum::<usize>() <= room), "room {room}: {rows:?}");
        let text = rows.into_iter().flatten().map(|span| span.content.to_string()).collect::<String>();
        let compact = text.split_whitespace().collect::<String>();
        assert!(compact.contains("2accionessolicitadas") && compact.contains("Deteneragentealfa") && compact.contains("Ocultaragentebeta"), "room {room}: {text}");
    }
}

/// chat-prompts-y-estado S1b: what will be done, the prompt that will be sent and the agent's data are blocks of their
/// own, in that order, each under its label; the one-text form is not drawn beside them.
#[test]
fn a_card_with_parts_draws_the_action_the_prompt_and_the_data_as_blocks_of_their_own() {
    let mut log = Log::default();
    log.apply(&card_with_parts(&[], ""));
    let lines = rows(&log, 44, 30);
    let text = plain(&lines);
    let at = |needle: &str| text.iter().position(|row| row.contains(needle)).unwrap_or_else(|| panic!("{needle}: {text:#?}"));
    assert!(!text.join("\n").contains("TODO-EN-UN-TEXTO"), "the one-text form is not repeated: {text:#?}");
    let (head, action, label, prompt) = (at("Iniciar agente"), at("iniciar codex en C:\\repo"), at("Tarea para codex"), at("▎ Revisa la documentación"));
    let (data_label, first, second, answer) = (at("Su pantalla ahora"), at("│ compilando"), at("│ listo"), at("«sí»"));
    assert!(head < action && action < label && label + 1 == prompt, "the prompt sits under its label: {text:#?}");
    assert!(prompt < data_label && data_label < first && first + 1 == second && second < answer, "{text:#?}");
    assert!(text[label - 1].trim_matches(|c| c == ' ' || c == '▌').is_empty(), "a blank row sets the prompt apart: {text:#?}");
    assert!(text[data_label - 1].trim_matches(|c| c == ' ' || c == '▌').is_empty(), "and the data: {text:#?}");
    // The prompt wraps inside its own bar; no row is wider than the panel and every cell is part of the card.
    assert!(text[prompt + 1].contains("▎ "), "a wrapped prompt keeps its bar: {text:#?}");
    assert!(text.iter().all(|row| Line::from(row.as_str()).width() <= 44), "{text:#?}");
    assert!(lines.iter().all(|l| l.spans.iter().all(|s| s.style.bg.is_some())), "every row of the card is highlighted");
    // The prompt is drawn on a surface of its own, apart from the card's.
    let surface = |row: usize, needle: &str| lines[row].spans.iter().find(|s| s.content.contains(needle)).and_then(|s| s.style.bg).unwrap();
    assert_ne!(surface(prompt, "Revisa"), surface(action, "iniciar"));

    // A dangerous card keeps its reasons and its phrase after the blocks.
    let mut log = Log::default();
    log.apply(&card_with_parts(&["borra archivos"], ""));
    let text = plain(&rows(&log, 60, 30));
    let at = |needle: &str| text.iter().position(|row| row.contains(needle)).unwrap_or_else(|| panic!("{needle}: {text:#?}"));
    assert!(at("│ listo") < at("peligro: borra archivos") && at("peligro: borra archivos") < at("AUTORIZO PELIGRO"), "{text:#?}");
}

#[test]
fn a_bulk_confirmation_keeps_each_recipient_readable_without_repeating_the_roster_in_its_action() {
    use crate::aether::ConfirmPart;
    let recipients: Vec<String> = (1..=18).map(|n| format!("- codex · agente-{n:02} (t-{n:02}-12345678)")).collect();
    let mut log = Log::default();
    log.apply(&AetherEvent::Confirm {
        title: "aether_stop_agents".into(),
        what: "detener 18 agentes y todo lo que iniciaron".into(),
        danger: vec![],
        parts: vec![
            ConfirmPart::action("detener 18 agentes y todo lo que iniciaron (3 omitidos)"),
            ConfirmPart::data("Destinatarios (18)", recipients.join("\n")),
            ConfirmPart::data("Omitidos (3)", "- terminal-x: terminó\n- terminal-y: esperando respuesta\n- terminal-z: permiso pendiente"),
        ],
        question: String::new(),
        expires_at: 1,
    });
    log.set_card(Card::Keys);
    for width in [96, 48, 32] {
        let lines = rows(&log, width, 60);
        let text = plain(&lines).join("\n");
        assert!(lines.iter().all(|line| line.width() <= width), "width {width}: {text}");
        assert!(text.contains("Destinatarios (18)") && text.contains("Omitidos (3)"), "width {width}: {text}");
        for n in 1..=18 {
            assert!(text.contains(&format!("agente-{n:02}")) && text.contains(&format!("t-{n:02}-12345678")), "recipient {n} lost at width {width}: {text}");
        }
        let compact = text.replace(['▌', '│'], "").split_whitespace().collect::<String>();
        for reason in ["terminó", "esperandorespuesta", "permisopendiente"] {
            assert!(compact.contains(reason), "omission {reason} lost at width {width}: {text}");
        }
        assert!(compact.contains("detener18agentesytodoloqueiniciaron") && compact.contains("1Sí") && compact.contains("2No"), "width {width}: {text}");
    }
    let lines = rows(&log, 96, 60);
    let text = plain(&lines).join("\n");
    assert_eq!(text.matches("agente-01").count(), 1, "the action should not echo recipients already listed below: {text}");
    let label = lines.iter().flat_map(|line| &line.spans).find(|span| span.content == "Destinatarios (18)").expect("section heading");
    let recipient = lines.iter().flat_map(|line| &line.spans).find(|span| span.content.contains("agente-01")).expect("recipient row");
    assert!(label.style.add_modifier.contains(Modifier::BOLD), "section label is a clear heading: {label:?}");
    assert_eq!(recipient.style.fg, Some(TEXT), "recipient details remain primary and readable: {recipient:?}");
    assert_eq!(style_of(&lines, "(t-01-12345678)").fg, Some(theme::NEUTRAL));
}

/// chat-prompts-y-estado S2: the question AETHER says right after a card repeats it, so it is not drawn again; anything
/// else it says is.
#[test]
fn the_question_said_right_after_its_card_is_not_drawn_again() {
    let question = "Para esto necesito tu OK: voy a iniciar codex. ¿Lo hago? (responde sí o no)";
    let mut log = Log::default();
    log.apply(&card_with_parts(&[], question));
    assert!(!log.apply(&say(question, true)), "nothing on screen changed");
    assert!(matches!(log.entries().last(), Some(Entry::Confirm { .. })) && log.entries().count() == 1, "{:?}", log.entries().collect::<Vec<_>>());
    assert!(log.replies().is_empty());
    // Said again later it is an answer like any other: only the one right after the card is the repeat.
    assert!(log.apply(&say(question, true)));
    assert_eq!(log.replies(), [question]);

    // Something else said after the card is shown, and ends the fold.
    let mut log = Log::default();
    log.apply(&card_with_parts(&[], question));
    assert!(log.apply(&say("No pude preparar eso.", true)));
    assert!(log.apply(&say(question, true)));
    assert_eq!(log.replies(), [question, "No pude preparar eso."]);

    // A card that names no question folds nothing.
    let mut log = Log::default();
    log.apply(&card_with_parts(&[], ""));
    assert!(log.apply(&say(question, true)));
    assert_eq!(log.replies(), [question]);
}

#[test]
fn errors_and_notices_read_plainly() {
    let mut log = Log::default();
    log.push(Entry::Error("sin red".into()));
    log.push(Entry::Notice(assistant::UNAVAILABLE.into()));
    let lines = rows(&log, 200, 5);
    let text = plain(&lines);
    assert_eq!(text[0].trim(), "▌ ✕ sin red");
    assert!(lines[0].spans.iter().any(|s| s.style.fg == Some(theme::RUBY) && s.content.contains("sin red")));
    assert_eq!(text[2].trim(), format!("· {}", assistant::UNAVAILABLE));
}

/// chat-design-proposals, proposal 9: what failed first and loud, the rest readable under it, and a notice behind a mark
/// so it does not read as loose prose.
#[test]
fn an_error_is_a_card_whose_first_line_is_loud_and_whose_rest_is_plain_and_a_notice_hangs_behind_its_mark() {
    let mut log = Log::default();
    log.push(Entry::Error("El proveedor no respondió a tiempo\nSe agotaron 120 s de espera y la conexión se cerró".into()));
    log.push(Entry::Notice("respondió claude; codex falló: sin cuota hasta mañana".into()));
    let lines = rows(&log, 44, 20);
    let text: Vec<String> = plain(&lines).iter().map(|row| row.trim_end().to_owned()).collect();
    assert_eq!(text, [
        " ▌ ✕ El proveedor no respondió a tiempo",
        " ▌   Se agotaron 120 s de espera y la",
        " ▌   conexión se cerró",
        "",
        " · respondió claude; codex falló: sin cuota",
        "   hasta mañana",
    ]);
    let ground = theme::mix(NIGHT, theme::RUBY, 0.07);
    for row in &lines[..3] {
        assert_eq!((row.spans[1].content.as_ref(), row.spans[1].style), ("▌ ", Style::new().fg(theme::RUBY).bg(ground)));
        assert!(row.width() == 43 && row.spans[1..].iter().all(|s| s.style.bg == Some(ground)), "one block: {row:?}");
    }
    assert!(lines[0].spans[2].style.fg == Some(theme::RUBY) && lines[0].spans[2].style.add_modifier.contains(Modifier::BOLD));
    assert!(lines[1].spans[2..].iter().all(|s| s.style.fg == Some(TEXT) && s.style.add_modifier.is_empty()), "{:?}", lines[1]);
    assert!(lines[4].spans.iter().all(|s| s.style.add_modifier.is_empty()) && lines[4].spans.last().unwrap().style.fg == Some(MUTED));
}

// ---------- T18a (S25): the provider's JSON never reaches the screen ----------

#[test]
fn a_json_say_object_shows_its_say_text() {
    assert_eq!(say_text(r#"{"say":"Hola, Diego.","calls":[]}"#), "Hola, Diego.");
    assert_eq!(say_text("```json\n{\"say\": \"con \\\"comillas\\\"\ny salto\"}\n```"), "con \"comillas\"\ny salto");
}

#[test]
fn a_broken_json_reply_with_the_brace_remnant_shows_only_the_say_text() {
    // The raw reply the fallback of `parse_reply` stores when serde rejects it: literal newlines inside the string.
    let raw = "{\"say\":\"Primera línea.\n\nSegunda, con «comillas» y `código`.\"}";
    assert_eq!(say_text(raw), "Primera línea.\n\nSegunda, con «comillas» y `código`.");
    // Only the tail of the object survived (the head is gone): the remnant is cut, never shown.
    assert_eq!(say_text("hechas o pendientes.\"}"), "hechas o pendientes.");
    assert_eq!(say_text("{\"say\":\"a\",\"calls\":[]}"), "a");
    let mut log = Log::default();
    log.apply(&say("{\"say\":\"Listo.\n\nMás.\"}", true));
    log.push(Entry::Aether { text: "fin.\"}".into(), is_final: true });
    let all = plain(&rows(&log, 60, 20)).join("\n");
    assert!(all.contains("Listo.") && all.contains("Más.") && all.contains("fin."), "{all}");
    assert!(!all.contains('{') && !all.contains('}') && !all.contains("\"}") && !all.contains("say"), "{all}");
}

#[test]
fn the_options_of_a_reply_are_never_shown_as_text_whole_or_broken() {
    // chat-decision-selector S1b: `options` is part of the envelope, like `calls`.
    assert_eq!(say_text(r#"{"say":"¿A o B?","options":["A","B"]}"#), "¿A o B?");
    assert_eq!(say_text(r#"{"say":"¿A o B?","calls":[],"options":["A","B"]}"#), "¿A o B?");
    // The raw reply `parse_reply` keeps when serde rejects it (a literal newline inside the string).
    assert_eq!(say_text("{\"say\":\"¿A\no B?\",\"options\":[\"A\",\"B\"]}"), "¿A\no B?");
    assert_eq!(say_text("{\"say\":\"¿A\no B?\", \"options\": [\"A\", \"B\"]}"), "¿A\no B?");
}

#[test]
fn a_stored_reply_that_holds_two_envelopes_shows_the_say_of_the_first_and_no_braces() {
    // odd/tasks/chat-envelope-direct-apis-spend-prompt.md S1: what an older turn kept when the model repeated its step.
    let twice = "{\"calls\":[{\"args\":{\"fetch\":false},\"tool\":\"git_status\"}],\"say\":\"Voy a revisar el repositorio.\"}\n\n{\"say\":\"Voy a revisar el repositorio y el chat.\",\"calls\":[{\"tool\":\"git_status\",\"args\":{}}]}";
    assert_eq!(say_text(twice), "Voy a revisar el repositorio.");
    let mut log = Log::default();
    log.apply(&say(twice, true));
    let all = plain(&rows(&log, 60, 20)).join("\n");
    assert!(all.contains("Voy a revisar el repositorio."), "{all}");
    assert!(!all.contains('{') && !all.contains('}') && !all.contains("calls"), "{all}");
}

#[test]
fn ordinary_text_is_never_rewritten_by_the_json_clean_up() {
    for text in ["Hola.", "usa {x} y \"y\" tal cual", "dice \"hola\"", "{no es json"] {
        assert_eq!(say_text(text), text);
    }
}

#[test]
fn rows_have_a_small_margin_a_hanging_mark_and_a_blank_line_between_turns() {
    let log = Log::from_history(&[turn("user", "una pregunta"), turn("aether", "una respuesta bastante larga que debe envolver bien")]);
    let lines = rows(&log, 30, 20);
    let text = plain(&lines);
    assert!(text.iter().all(|l| Line::from(l.as_str()).width() <= 30), "{text:?}");
    assert_eq!(text.iter().filter(|l| l.trim().is_empty()).count(), 2, "one blank line between the two, and one under the signature: {text:?}");
    assert!(text.iter().all(|l| !l.contains("TÚ")), "the surface itself says whose the message is: {text:?}");
    assert!(text.iter().any(|l| l.contains("  una pregunta  ")), "{text:?}");
    // The answer: every row of it hangs on one column («sangría de lectura cuidada»).
    let first = text.iter().position(|l| l.starts_with(" ✦ Aether")).expect("signature") + 2;
    assert!(text[first].starts_with("   una respuesta"), "{text:?}");
    assert!(text[first + 1].starts_with("   ") && !text[first + 1].starts_with("    "), "every body row has the same indent: {text:?}");
    for l in &lines {
        for s in &l.spans {
            assert!(s.style.fg.is_some(), "every span has an explicit colour: {s:?}");
        }
    }
    // The user's turn is a block on a slightly lighter background that spans the row.
    let block: Vec<&Line> = lines.iter().filter(|l| l.spans.iter().any(|s| s.style.bg == Some(USER_BG))).collect();
    assert_eq!(block.len(), 1, "its one row of words; the half rows over and under it are drawn in its colour: {block:?}");
    for row in block {
        assert!(row.width() <= 30, "it stays inside the available width");
        assert!(row.spans.iter().skip_while(|s| s.style.bg != Some(USER_BG)).all(|s| s.style.bg == Some(USER_BG)), "no cut in the block: {row:?}");
    }
    let edges: Vec<_> = lines.iter().flat_map(|l| &l.spans).filter(|s| s.style.fg == Some(USER_BG)).map(|s| s.content.chars().next().unwrap()).collect();
    assert_eq!(edges, ['▄', '▀']);
}

// ---------- S26: the body of an answer ----------

/// The rows of an answer alone: what is under its signature and the blank row after it.
fn answer(text: &str, width: usize) -> Vec<Line<'static>> {
    let mut lines = rows(&Log::from_history(&[turn("aether", text)]), width, 60);
    assert_eq!(plain(&lines)[..2], [" ✦ Aether", ""]);
    lines.split_off(2)
}

#[test]
fn a_fenced_code_block_is_a_darker_slot_that_keeps_its_lines() {
    let lines = answer("antes\n```rust\nfn main() {\n    let x = 1;\n}\n```\ndespués", 40);
    let text = plain(&lines);
    assert_eq!(text[0], "   antes");
    assert!(!text.iter().any(|l| l.contains("```")), "the fences are never drawn: {text:?}");
    let code: Vec<usize> = (0..lines.len()).filter(|i| lines[*i].spans.iter().any(|s| s.style.bg == Some(CODE_BG))).collect();
    // chat-mejoras S3: glued to its paragraph as it came, the block stands one blank row apart from it, above and below.
    assert_eq!(code, [2, 3, 4, 5], "the language row and the three code lines");
    assert!(text[1].trim().is_empty() && text[6].trim().is_empty(), "{text:?}");
    assert_eq!(text[2].trim(), format!("▎ rust{}3 líneas", " ".repeat(21)));
    assert_eq!(text[3].trim_end(), "   ▎ fn main() {");
    assert_eq!(text[4].trim_end(), "   ▎     let x = 1;", "indentation is kept, the line is not re-flowed");
    assert_eq!(text[5].trim_end(), "   ▎ }");
    // The slot spans the row to the right margin, whatever the length of the line.
    assert!(code.iter().all(|i| lines[*i].width() == 39), "{text:?}");
    assert_eq!(lines[3].spans.last().unwrap().style.fg, Some(CODE));
    assert_eq!(text[7], "   después");
    assert!(lines[7].spans.iter().all(|s| s.style.bg == Some(NIGHT)));
}

#[test]
fn a_long_code_line_is_cut_into_rows_inside_the_slot() {
    let lines = answer(&format!("```\n{}\n```", "x".repeat(50)), 30);
    let text = plain(&lines);
    assert!(text.len() > 1 && text[0].starts_with("   ▎ x"), "the first row of an answer may be code: {text:?}");
    assert!(text.iter().all(|l| Line::from(l.as_str()).width() <= 30), "{text:?}");
    assert_eq!(text.iter().map(|l| l.matches('x').count()).sum::<usize>(), 50, "nothing is lost: {text:?}");
}

#[test]
fn inline_bold_and_code_lose_their_marks_and_a_lone_mark_is_left_alone() {
    let lines = answer("usa **negrita** y `codigo` aquí", 60);
    assert_eq!(plain(&lines)[0], "   usa negrita y codigo aquí");
    let span = |needle: &str| lines[0].spans.iter().find(|s| s.content == needle).unwrap_or_else(|| panic!("{needle} in {:?}", lines[0])).style;
    // Restore the warm emphasis colour without changing code or surrounding prose.
    assert!(span("negrita").add_modifier.contains(Modifier::BOLD) && span("negrita").fg == Some(STRONG));
    assert_eq!(STRONG, Color::Rgb(255, 214, 140));
    assert_eq!((span("codigo").fg, span("codigo").bg), (Some(INLINE_CODE), Some(CHIP_BG)));
    assert!(!span(" y ").add_modifier.contains(Modifier::BOLD) && span(" y ").fg == Some(TEXT));
    // A lone mark is text: it never restyles the rest of the answer.
    let lone = answer("2 ** 3 son 8 y un ` suelto", 60);
    assert_eq!(plain(&lone)[0], "   2 ** 3 son 8 y un ` suelto");
    assert!(lone[0].spans.iter().all(|s| !s.style.add_modifier.contains(Modifier::BOLD) && s.style.bg == Some(NIGHT)));
}

#[test]
fn wrapped_code_keeps_its_style_on_plain_intermediate_rows() {
    let lines = answer("`words and numbers 1234567 in the middle of a long code span`", 20);
    assert!(lines.len() >= 3);
    for line in &lines[1..lines.len() - 1] {
        let span = line.spans.iter().find(|s| !s.content.trim().is_empty()).unwrap();
        assert_eq!((span.style.fg, span.style.bg), (Some(INLINE_CODE), Some(CHIP_BG)));
    }
}

#[test]
fn bold_that_wraps_stays_bold_on_the_next_row() {
    let lines = answer("**una frase en negrita que no cabe en una sola fila**", 24);
    let body = &lines[..];
    assert!(body.len() > 1);
    for row in body {
        let words: Vec<_> = row.spans.iter().filter(|s| !s.content.trim().is_empty()).collect();
        assert!(!words.is_empty() && words.iter().all(|s| s.style.add_modifier.contains(Modifier::BOLD)), "{row:?}");
        assert!(!plain(&[row.clone()])[0].contains('*'));
    }
}

#[test]
fn list_items_get_a_bullet_with_a_hanging_indent_and_headings_are_bold_lavender() {
    let lines = answer("# Resumen **de hoy**\n- uno bastante largo para que envuelva en dos filas\n  - anidado\n* dos", 34);
    let text = plain(&lines);
    assert_eq!(text[0], "   Resumen de hoy", "the bold marks of a heading go, its words stay");
    assert!(lines[0].spans.iter().skip(2).all(|s| s.style.fg == Some(LAVENDER) && s.style.add_modifier.contains(Modifier::BOLD)), "one colour for the whole heading: {:?}", lines[0]);
    assert!(text[1].starts_with("   • uno bastante"), "{text:?}");
    assert!(text[2].starts_with("     ") && !text[2].contains('•'), "the wrapped row hangs under the words: {text:?}");
    assert!(text.iter().any(|l| l.starts_with("     • anidado")), "a nested item is indented: {text:?}");
    assert_eq!(text.last().unwrap(), "   • dos");
    assert!(!text.iter().any(|l| l.contains('#') || l.contains("- ")), "{text:?}");
}

// ---------- colour in the answers ----------

#[test]
fn headings_wear_one_colour_per_level() {
    let lines = answer("# Uno\n## Dos\n### Tres\n#### Cuatro", 40);
    assert_eq!(plain(&lines), ["   Uno", "   Dos", "   Tres", "   Cuatro"]);
    let style = |row: usize| lines[row].spans.last().unwrap().style;
    assert_eq!([0, 1, 2, 3].map(|row| style(row).fg), [Some(LAVENDER), Some(theme::CYAN), Some(theme::EMERALD), Some(theme::EMERALD)]);
    assert!((0..4).all(|row| style(row).add_modifier.contains(Modifier::BOLD)));
    assert_eq!(style(0).bg, Some(theme::PILL_BG));
    assert_eq!(style(1).bg, Some(NIGHT));
}

#[test]
fn bullets_change_colour_with_their_depth() {
    let lines = answer("- a\n  - b\n    - c\n      - d", 40);
    let bullet = |row: usize| lines[row].spans.iter().find(|s| s.content.contains('•')).unwrap().style.fg;
    assert_eq!([0, 1, 2, 3].map(bullet), [Some(LAVENDER), Some(theme::CYAN), Some(theme::EMERALD), Some(theme::EMERALD)]);
}

#[test]
fn a_numbered_item_keeps_its_number_in_cyan_and_hangs_under_its_words() {
    let lines = answer("1. uno bastante largo para que envuelva en dos filas\n2. dos\n10) diez", 34);
    let text = plain(&lines);
    assert!(text[0].starts_with("   1. uno bastante"), "{text:?}");
    assert!(text[1].starts_with("      ") && !text[1].starts_with("       "), "the wrapped row hangs under the words: {text:?}");
    assert_eq!(text[text.len() - 2..], ["   2. dos", "   10) diez"]);
    let number = lines[0].spans.iter().find(|s| s.content == "1. ").expect("the number is its own span").style;
    assert!(number.fg == Some(theme::CYAN) && number.add_modifier.contains(Modifier::BOLD));
    // A year or a decimal that starts a sentence is prose, not a list.
    assert_eq!(plain(&answer("2026 fue un buen año\n3.5 de media", 40)), ["   2026 fue un buen año", "   3.5 de media"]);
}

#[test]
fn a_quote_sits_behind_a_bar_in_italics_and_a_rule_is_a_faint_line() {
    let lines = answer("> una cita\n---\nfin", 30);
    let text = plain(&lines);
    assert_eq!(text[0], "   ▎ una cita");
    let quoted = lines[0].spans.iter().find(|s| s.content == "una cita").unwrap().style;
    assert!(quoted.add_modifier.contains(Modifier::ITALIC) && quoted.fg == Some(theme::NEUTRAL));
    assert_eq!(text[1], format!("   {}", "─".repeat(26)), "the rule spans the reading width");
    assert_eq!(lines[1].spans.last().unwrap().style.fg, Some(theme::FAINT));
    assert_eq!(text[2], "   fin");
    assert!(!text.iter().any(|l| l.contains('>') || l.contains("---")), "{text:?}");
}

#[test]
fn code_in_a_named_language_gets_keywords_strings_numbers_and_comments_in_colour() {
    let source = "let x = \"hola\"; // nota 7";
    let lines = answer(&format!("```rust\n{source}\nlet n = 42;\nlet url = \"https://a.b//c\";\n```"), 60);
    let fg = |row: usize, needle: &str| lines[row].spans.iter().find(|s| s.content == needle).unwrap_or_else(|| panic!("{needle} in {:?}", lines[row])).style.fg;
    assert_eq!(plain(&lines)[1].trim_end(), format!("   ▎ {source}"), "colour never changes the text");
    assert_eq!(fg(1, "let"), Some(LAVENDER));
    assert_eq!(fg(1, "// nota 7"), Some(MUTED), "the comment runs to the end of the line");
    assert!(fg(1, "\"hola\"").is_some_and(|c| c != CODE && c != MUTED), "a string has its own colour");
    assert!(fg(2, "42").is_some_and(|c| c != CODE && c != fg(1, "\"hola\"").unwrap()), "a number has its own colour");
    assert_eq!(fg(3, "\"https://a.b//c\""), fg(1, "\"hola\""), "a `//` inside a string is not a comment");
    for row in 1..4 {
        assert!(lines[row].spans.iter().skip(2).all(|s| s.style.bg == Some(CODE_BG)), "every colour stays inside the slot: {:?}", lines[row]);
        assert_eq!(lines[row].width(), 59);
    }
    // Without a language the block may be plain output: its words are never painted as keywords.
    let output = answer("```\nif x in y for 3\n```", 60);
    assert!(output[0].spans.iter().all(|s| s.style.fg != Some(LAVENDER)), "{:?}", output[0]);
}

#[test]
fn a_dangerous_confirmation_is_a_ruby_banner_under_one_hazard_rule_with_a_bar_on_every_row_and_the_phrase_as_a_badge() {
    let confirm = |danger: Vec<String>| {
        let mut log = Log::default();
        log.apply(&AetherEvent::Confirm { title: "Borrar".into(), what: "Borrar todo".into(), danger, parts: vec![], question: String::new(), expires_at: 1 });
        rows(&log, 50, 20)
    };
    let lines = confirm(vec!["borra archivos".into()]);
    let text = plain(&lines);
    // tui-constelacion S6: one stripe row, above, and a ruby bar on the left edge of each of its rows; no stripe row below.
    let fill = theme::mix(NIGHT, theme::RUBY, 0.14);
    assert_eq!(text[0].trim(), HAZARD.repeat(48), "the hazard rule is the first row: {text:?}");
    assert_eq!(lines[0].spans[1].style, Style::new().fg(theme::mix(NIGHT, theme::RUBY, 0.7)).bg(fill));
    assert_eq!(text.iter().filter(|l| l.contains(HAZARD)).count(), 1, "and the only one: {text:?}");
    for (i, row) in lines[1..].iter().enumerate() {
        let surface = if i == 0 { fill } else { theme::SURFACE };
        let bar = &row.spans[1];
        assert_eq!((bar.content.as_ref(), bar.style.fg, bar.style.bg), ("▌ ", Some(theme::RUBY), Some(surface)), "{row:?}");
        assert_eq!(row.width(), 49, "the banner spans the row");
        assert!(row.spans[2..].iter().all(|s| s.style.bg == Some(surface) || s.content == MAX_PHRASE), "one fill behind the whole row: {row:?}");
    }
    // Every word stays, in its colour: the title, what will be done, why it is dangerous and how to answer.
    let words: Vec<&str> = text[1..].iter().map(|l| l.trim_end().trim_end_matches(NEEDS_YOU).trim()).collect();
    assert!(text[1].trim_end().ends_with(NEEDS_YOU), "what it waits for is said on its title row: {text:?}");
    assert_eq!(words, ["▌ ◆ Borrar", "▌", "▌ Borrar todo", "▌ peligro: borra archivos", "▌ escribe exactamente AUTORIZO PELIGRO o «no»"]);
    let style = |row: usize| lines[row].spans[2].style;
    assert!(style(1).fg == Some(theme::RUBY) && style(1).add_modifier.contains(Modifier::BOLD));
    assert!(style(3).fg == Some(TEXT) && !style(3).add_modifier.contains(Modifier::BOLD));
    assert!(style(4).fg == Some(theme::RUBY) && style(4).add_modifier.contains(Modifier::BOLD));
    assert!(style(5).fg == Some(TEXT) && style(5).add_modifier.contains(Modifier::BOLD));
    let phrase = lines.iter().flat_map(|l| &l.spans).find(|s| s.content == MAX_PHRASE).expect("the phrase is one span");
    assert_eq!((phrase.style.fg, phrase.style.bg), (Some(NIGHT), Some(theme::RUBY)));
    // An ordinary question: amber bar, no hazard rules, no phrase.
    let lines = confirm(vec![]);
    let text = plain(&lines);
    assert!(!text.iter().any(|l| l.contains(HAZARD)), "{text:?}");
    assert!(lines.iter().all(|l| l.spans[1].style.fg == Some(theme::AMBER)));
    assert!(lines[0].spans.iter().any(|s| s.content == "◆ Borrar" && s.style.fg == Some(theme::AMBER)));
}

#[test]
fn a_long_word_wraps_inside_the_width() {
    let log = Log::from_history(&[turn("aether", &"x".repeat(100))]);
    let text = plain(&rows(&log, 20, 20));
    assert!(text.iter().all(|l| Line::from(l.as_str()).width() <= 20) && text.len() >= 5, "{text:?}");
}

// ---------- the same look on another panel's background (detail windows, S5) ----------

#[test]
fn the_markdown_look_is_drawn_flush_with_a_title_band_and_code_on_its_own_ground() {
    let ground = theme::CANVAS;
    let lines = markdown("# Título\n- **uno** con `código`\n\n```rust\nlet x = 1;\n```\n> cita", 30, Paper::flush(ground));
    let text = plain(&lines);
    assert_eq!(text[0], "Título", "no margin and no indent: {text:?}");
    assert_eq!(text[1], "• uno con código");
    assert_eq!(text[2], "", "a blank line stays a blank row");
    assert_eq!((text[3].trim_end(), text[4].trim_end()), ("▎ rust                1 línea", "▎ let x = 1;"), "the slot starts at the first column");
    assert_eq!(text[5], "▎ cita");
    assert!(lines[3].width() == 30 && lines[4].width() == 30, "the slot spans the width it was given: {text:?}");
    assert!(lines.iter().all(|l| l.width() <= 30), "{text:?}");
    let spans = || lines.iter().flat_map(|l| l.spans.iter());
    assert!(lines[0].spans.iter().all(|s| s.style.bg == Some(theme::PILL_BG)), "the level-one title has its own band");
    assert!(lines[1..].iter().flat_map(|l| &l.spans).all(|s| [Some(ground), Some(CODE_BG), Some(CHIP_BG)].contains(&s.style.bg)), "ground, slot or chip outside the title, nothing else");
    assert!(spans().any(|s| s.content == "código" && s.style.bg == Some(CHIP_BG)) && spans().any(|s| s.style.bg == Some(CODE_BG)));
    // The colours are the chat's: the heading of level one, the bold and the bullet.
    assert!(lines[0].spans.iter().all(|s| s.style.fg == Some(LAVENDER) && s.style.add_modifier.contains(Modifier::BOLD)));
    assert!(spans().any(|s| s.content == "uno" && s.style.fg == Some(STRONG)));
}

#[test]
fn say_delta_streams_into_one_draft_and_finalizes_on_say() {
    let mut log = Log::default();
    assert!(log.apply(&AetherEvent::SayDelta { text: "Ho".into() }));
    assert!(log.apply(&AetherEvent::SayDelta { text: "la".into() }));
    let entries: Vec<_> = log.entries().collect();
    assert_eq!(entries, [&Entry::Aether { text: "Hola".into(), is_final: false }]);

    assert!(log.apply(&AetherEvent::Say { text: "Hola!".into(), is_final: true }));
    let entries: Vec<_> = log.entries().collect();
    assert_eq!(entries, [&Entry::Aether { text: "Hola!".into(), is_final: true }]);

    assert!(log.apply(&AetherEvent::SayDelta { text: "parcial".into() }));
    assert!(log.apply(&AetherEvent::State { state: "parado" }));
    assert_eq!(log.entries().count(), 1, "cancelled draft is dropped on parado");
}


// Grounded final synthesis: terminal styling never becomes conversation data.
pub(super) const PROSE_ACCENTS: [Color; 3] = [Color::Rgb(194, 177, 236), Color::Rgb(153, 203, 219), Color::Rgb(225, 189, 163)];
fn accent_count(lines: &[Line]) -> usize {
    lines.iter().flat_map(|l| &l.spans).filter(|s| s.style.fg.is_some_and(|c| PROSE_ACCENTS.contains(&c))).map(|s| s.content.chars().count()).sum()
}

#[test]
fn long_final_prose_has_sparse_stable_letter_accents_without_changing_text() {
    let text = format!("{}\n\n### Fuentes consultadas (este turno)\n- Engram: memory_observation / observation_481\n- Radar: session_scope", "El contexto permite explicar avances concretos mientras conserva evidencia verificable para responder con claridad. ".repeat(14));
    for width in [100, 42] {
        let styled = rows(&Log::from_history(&[turn("aether", &text)]), width, 60);
        assert!((1..=4).contains(&accent_count(&styled)), "a few letters, not whole words: {}", accent_count(&styled));
        assert_eq!(styled, rows(&Log::from_history(&[turn("aether", &text)]), width, 60), "redrawing does not sparkle randomly");
        let original = spoken(&text, Part::WHOLE, width - 2);
        let body = original.iter().position(|l| l.spans.iter().any(|s| s.content.contains("Fuentes consultadas"))).unwrap();
        // The signature, the line with its sources and a blank row, then the prose as any Markdown of AETHER's is drawn.
        assert!(plain(&styled)[1].contains("▸ 2 fuentes"));
        assert_eq!(plain(&styled[3..]).join("\n").trim_end(), plain(&original[..body]).join("\n").trim_end());
        assert!(styled.iter().all(|l| l.width() <= width));
        let mut log = Log::from_history(&[turn("aether", &text)]);
        log.toggle_newest_activity();
        let open = rows(&log, width, 60);
        let answer = open.iter().position(|l| plain(std::slice::from_ref(l))[0].contains("El contexto")).unwrap();
        assert!(plain(&open[..answer]).join("\n").contains("observation_481") && accent_count(&open[..answer]) == 0, "source identifiers stay literal");
    }
}

#[test]
fn decorative_accents_leave_shared_markdown_code_urls_unicode_and_approvals_alone() {
    let sensitive = "Cafe\u{301} \u{1f469}\u{200d}\u{1f4bb} \u{754c} https://example.com/context/identifier observation_481 `literal`";
    let text = format!("{}\n```text\n{}\n```", sensitive.repeat(8), sensitive);
    assert_eq!(accent_count(&answer(&text, 44)), 0);
    let prose = "contexto evidencia resultado concreto permite explicar claramente ".repeat(40);
    assert_eq!(accent_count(&markdown(&prose, 80, Paper::flush(USER_BG))), 0, "detail views are not decorated");
    assert_eq!(accent_count(&answer(&format!("Para esto necesito tu OK: {prose}"), 80)), 0);
    assert_eq!(accent_count(&answer("Una respuesta breve.", 80)), 0);
}

#[test]
fn completed_answer_after_tool_activity_stands_alone_under_one_line() {
    let mut log = Log::default();
    log.apply(&say("Voy a contrastar el contexto disponible.", false));
    log.apply(&AetherEvent::Tool { tool: "memory_search".into(), ok: true, summary: String::new() });
    log.apply(&AetherEvent::Tool { tool: "memory_observation".into(), ok: true, summary: String::new() });
    log.apply(&say("## Resultado\n- Memoria contrastada.\n\n### Fuentes consultadas (este turno)\n- Engram: observation_481", true));
    for width in [100, 42] {
        let lines = rows(&log, width, 60);
        let text = plain(&lines).join("\n");
        assert!(!text.contains("Voy a contrastar") && !text.contains("memory_"), "what led to it is folded: {text}");
        assert!(text.starts_with(" ✦ Aether\n ▸ 2 pasos · memoria\n\n   Resultado\n"), "{text}");
        assert!(lines.iter().all(|l| l.width() <= width));
    }
}

#[test]
fn a_long_message_of_the_users_keeps_its_beginning_and_says_how_much_more_it_had() {
    // fix-paste-and-terminal-keys: a long pasted message showed only its end, as if its start had been lost.
    let mut log = Log::default();
    log.push(Entry::User(format!("INICIO{}", "x".repeat(last::MAX_CHARS + 494)).into()));
    let Some(Entry::User(Sent { text: kept, .. })) = log.entries().next() else { panic!("no user entry") };
    assert!(kept.starts_with("INICIOxxx"), "{}", &kept[..20]);
    assert!(kept.ends_with("\n… +500 caracteres más"), "{}", &kept[kept.len() - 40..]);
    // AETHER's own long text still keeps its end (the newest words).
    log.apply(&say(&format!("{}FIN", "y".repeat(last::MAX_CHARS + 10)), false));
    assert!(matches!(log.entries().last(), Some(Entry::Aether { text, .. }) if text.ends_with("FIN")));
}

// ---------- chat-decision-selector: the selector inside the conversation ----------

fn confirm(danger: &[&str]) -> AetherEvent {
    AetherEvent::Confirm { title: "Crear repo".into(), what: "Crear el repo demo".into(), danger: danger.iter().map(|d| d.to_string()).collect(), parts: vec![], question: String::new(), expires_at: 1 }
}

fn options(labels: &[&str]) -> AetherEvent {
    AetherEvent::Options { options: labels.iter().map(|label| label.to_string()).collect() }
}

/// The style of the first span of `lines` whose text is `content`.
fn style_of(lines: &[Line], content: &str) -> Style {
    lines.iter().flat_map(|line| &line.spans).find(|span| span.content == content).unwrap_or_else(|| panic!("{content:?} not drawn: {:?}", plain(lines))).style
}

/// Whether a row is only sky: blank cells and stars behind `lead`.
fn is_sky(row: &str, lead: &str) -> bool {
    row.strip_prefix(lead).is_some_and(|sky| sky.chars().any(|c| "·⋆✦".contains(c)) && sky.chars().all(|c| " ·⋆✦".contains(c)))
}

/// A row of a card without what its title row says at the right while it waits.
fn unmarked(row: &str) -> &str {
    row.trim_end().trim_end_matches(NEEDS_YOU).trim()
}

/// S8: an open card says that it needs the user, names the decision in words and ends with what follows from a yes.
#[test]
fn a_card_says_what_it_needs_names_the_decision_in_words_and_ends_with_what_follows_from_a_yes() {
    use crate::aether::{ConfirmPart, PartKind};
    let card = |danger: &[&str]| AetherEvent::Confirm {
        title: "aether_run".into(), what: "TODO-EN-UN-TEXTO".into(), danger: danger.iter().map(|d| d.to_string()).collect(),
        parts: vec![
            ConfirmPart::action("ejecutar «cargo test» en C:\\repo"),
            ConfirmPart { kind: PartKind::Consequence, label: "Si autorizas".into(), text: "Corre en tu equipo con tu usuario, 10 minutos como mucho.\n/undo no deshace lo que el comando escriba.".into() },
        ],
        question: String::new(), expires_at: 1,
    };
    for (danger, accent) in [(&[][..], theme::AMBER), (&["borra archivos"][..], theme::RUBY)] {
        let mut log = Log::default();
        log.apply(&card(danger));
        log.set_card(Card::Keys);
        let lines = rows(&log, 70, 40);
        let text = plain(&lines);
        let at = |needle: &str| text.iter().position(|row| row.contains(needle)).unwrap_or_else(|| panic!("{needle}: {text:#?}"));
        let title = at("◆ Ejecutar un comando");
        assert!(text[title].trim_end().ends_with(NEEDS_YOU) && !text.join("").contains("aether_run"), "{text:#?}");
        let needs = style_of(&lines, NEEDS_YOU);
        assert!(needs.fg == Some(accent) && needs.add_modifier.contains(Modifier::BOLD), "{needs:?}");
        let (label, first, second, buttons) = (at("Si autorizas"), at("· Corre en tu equipo"), at("· /undo no deshace"), at("▌  1  "));
        assert!(at("ejecutar «cargo test»") < label && label + 1 == first && first < second && second < buttons, "{text:#?}");
        assert!(text[label - 1].trim_matches(|c| c == ' ' || c == '▌').is_empty(), "a blank row sets them apart: {text:#?}");
        assert!(style_of(&lines, "Si autorizas").add_modifier.contains(Modifier::BOLD));
        assert!(lines.iter().all(|line| line.width() == 69), "{text:#?}");
        // Too narrow for both, the title stays whole and what it needs is in the buttons.
        let narrow = plain(&rows(&log, 34, 60));
        assert!(narrow.iter().any(|row| row.contains("◆ Ejecutar un comando")) && !narrow.join("").contains(NEEDS_YOU), "{narrow:#?}");
        for width in 12..70 { assert!(rows(&log, width, 99).iter().all(|line| line.width() <= width), "{width}"); }
        // Expired, it needs nothing.
        log.set_card(Card::Expired);
        assert!(!plain(&rows(&log, 70, 40)).join("").contains(NEEDS_YOU));
    }
    assert_eq!(card_title("Iniciar agente"), "Iniciar agente", "a title in words stays as it is");
}

#[test]
fn the_encargo_cards_read_as_words_never_as_their_kind() {
    assert_eq!(card_title("aether_workbench"), "Dejar un encargo trabajando");
    assert_eq!(card_title("aether_workbench_limits"), "Cambiar los límites de un encargo");
    assert_eq!(card_title("aether_workbench_resume"), "Reanudar un encargo");
    assert_eq!(card_title("aether_pipeline"), "Iniciar un pipeline", "the pipeline titles are unchanged");
    assert_eq!(card_title("aether_cloud_machine"), "Máquina en la nube");
    assert_eq!(card_title("aether_cloud_delivery"), "Entrega verificada en la nube");
    assert_eq!(card_title("aether_cloud_vm"), "Máquina virtual (gcloud)");
    assert_eq!(card_title("aether_cloud_auth"), "Autenticación en la nube");

    let mut log = Log::default();
    log.apply(&AetherEvent::Confirm {
        title: "aether_cloud_delivery".into(),
        what: "Entregar 3 ramas en main".into(),
        danger: vec![],
        parts: vec![crate::aether::ConfirmPart::action("Integrar [a, b, c] en main y compilar Windows + Linux en la VM")],
        question: String::new(),
        expires_at: 1,
    });
    let text = plain(&rows(&log, 100, 20)).join("\n");
    assert!(text.contains("Entrega verificada en la nube"), "{text}");
    assert!(text.contains("«sí» para aprobar el plan completo · «no» para cancelar"), "{text}");
    assert!(!text.contains("aether_cloud_delivery"), "{text}");

    let mut vm_log = Log::default();
    vm_log.apply(&AetherEvent::Confirm {
        title: "aether_cloud_vm".into(),
        what: "Actualizar aether-node en aether-lab".into(),
        danger: vec![],
        parts: vec![crate::aether::ConfirmPart::action("Actualizar aether-node y MinGW en «aether-lab» vía gcloud")],
        question: String::new(),
        expires_at: 1,
    });
    let vm_text = plain(&rows(&vm_log, 100, 20)).join("\n");
    assert!(vm_text.contains("Máquina virtual (gcloud)"), "{vm_text}");
    assert!(vm_text.contains("«sí» para aprobar el plan completo · «no» para cancelar"), "{vm_text}");
    assert!(!vm_text.contains("aether_cloud_vm"), "{vm_text}");
}

#[test]
fn an_open_card_draws_its_selector_in_place_of_the_keys_hint_and_keeps_every_other_word() {
    // S1a: «Sí», «No», «Otra respuesta» where the hint `y sí · n no` was.
    let mut log = Log::default();
    log.apply(&confirm(&[]));
    let asked = plain(&rows(&log, 100, 20));
    assert_eq!(asked.iter().map(|row| unmarked(row)).collect::<Vec<_>>(), ["▌ ◆ Crear repo", "▌", "▌ Crear el repo demo", "▌ responde «sí» o «no»"], "a card nobody opened yet is answered with words, as before");
    log.set_card(Card::Keys);
    let lines = rows(&log, 100, 20);
    let text = plain(&lines);
    assert_eq!(text.len(), 5, "{text:?}");
    assert_eq!(text[..3], asked[..3], "the card keeps every word it had");
    // chat-mejoras S7: a blank row and the key caps, with no sky and no planets.
    assert_eq!(text[3].trim(), "▌", "{text:?}");
    assert_eq!(text[4].trim_end(), " ▌  1  Sí    2  No    3  Otra respuesta");
    assert_eq!(style_of(&lines, "Crear el repo demo").bg, Some(theme::SURFACE));
    assert_ne!(style_of(&lines, "◆ Crear repo").bg, Some(theme::SURFACE));
    assert_eq!(style_of(&lines, "Sí").bg, style_of(&lines, "◆ Crear repo").bg);
    assert!(!text.join("\n").contains("y sí") && !text.join("\n").contains("responde"), "{text:?}");
    // Still one block: the bar and a background on every row, each as wide as the card.
    for line in &lines {
        assert_eq!((line.spans[1].content.as_ref(), line.width()), ("▌ ", 99), "{line:?}");
        assert!(line.spans.iter().all(|span| span.style.bg.is_some()), "{line:?}");
    }
    // A dangerous card: its phrase is still asked for, as a badge, and its two buttons follow.
    let mut log = Log::default();
    log.apply(&confirm(&["borra archivos"]));
    log.set_card(Card::Keys);
    let lines = rows(&log, 100, 20);
    let text = plain(&lines);
    let words: Vec<&str> = text.iter().map(|row| unmarked(row)).collect();
    assert_eq!(words[1..6], ["▌ ◆ Crear repo", "▌", "▌ Crear el repo demo", "▌ peligro: borra archivos", "▌ pulsa 1 para autorizar, o escribe AUTORIZO PELIGRO"], "{text:?}");
    assert_eq!(words[6..], ["▌", "▌  1  Autorizar    2  No"], "two buttons, numbered 1 and 2: {text:?}");
    assert_eq!((style_of(&lines, MAX_PHRASE).fg, style_of(&lines, MAX_PHRASE).bg), (Some(NIGHT), Some(theme::RUBY)));
}

#[test]
fn a_closed_card_keeps_the_button_it_was_answered_with_lit_and_draws_none_when_it_was_not_answered() {
    // S2d: «the chosen button stays lit, the others dim»; cancelled, replaced or expired, a card has no selector.
    let mut log = Log::default();
    log.apply(&confirm(&[]));
    let asked = plain(&rows(&log, 100, 20));
    log.set_card(Card::Keys);
    let open = plain(&rows(&log, 100, 20));
    log.set_card(Card::Closed);
    let closed = plain(&rows(&log, 100, 20));
    assert_eq!((closed[0].trim(), &closed[1..]), ("▌ ◆ Crear repo", &asked[1..3]), "closed with no answer: only what it asked, and it needs nothing now");
    assert!(log.answer_card(Some(1)));
    let lines = rows(&log, 100, 20);
    let answered = plain(&lines);
    assert_eq!((answered[0].trim(), &answered[1..]), ("▌ ◆ Crear repo", &open[1..]), "answered: the buttons stay where they were");
    // It recedes: a weaker bar and tint, its title in the neutral tone, and every word still readable (proposal 8).
    let quiet = theme::mix(NIGHT, theme::AMBER, 0.07);
    assert!(lines.iter().all(|line| line.spans[1].style.fg == Some(theme::mix(NIGHT, theme::AMBER, 0.45))), "{lines:?}");
    assert_eq!(style_of(&lines, "◆ Crear repo").bg, Some(quiet));
    assert_eq!(style_of(&lines, "Crear el repo demo").bg, Some(theme::SURFACE));
    assert_eq!((style_of(&lines, "◆ Crear repo").fg, style_of(&lines, "Crear el repo demo").fg), (Some(theme::NEUTRAL), Some(theme::NEUTRAL)));
    assert!(style_of(&lines, "No").add_modifier.contains(Modifier::BOLD) && style_of(&lines, " 2 ").bg == Some(theme::CYAN), "«No» is lit");
    for (label, cap) in [("Sí", " 1 "), ("Otra respuesta", " 3 ")] {
        assert!(!style_of(&lines, label).add_modifier.contains(Modifier::BOLD) && style_of(&lines, label).fg == Some(theme::NEUTRAL), "{label} is dim");
        assert_ne!(style_of(&lines, cap).fg, Some(NIGHT), "{cap} is not filled");
    }
    // A newer card does not take it: the answered one keeps its button, the new one is asked with words.
    log.apply(&confirm(&[]));
    let text = plain(&rows(&log, 100, 40));
    assert_eq!(text.iter().filter(|row| row.contains(" 1  Sí ")).count(), 1, "{text:?}");
    assert!(text.last().unwrap().contains("responde «sí» o «no»"), "{text:?}");
    // Expired: it says so and has no buttons. Open again (the engine kept it): no button is lit any more.
    log.set_card(Card::Expired);
    let text = plain(&rows(&log, 100, 40))[6..].join("\n");
    assert!(text.contains("○ Crear repo") && text.contains("la pregunta venció") && !text.contains(" 1  Sí ") && !text.contains('◆'), "{text}");
    log.answer_card(Some(0));
    log.set_card(Card::Keys);
    log.set_card(Card::Closed);
    assert!(!plain(&rows(&log, 100, 40))[6..].join("\n").contains(" 1  Sí "), "an answer that left it open lights nothing once it closes");
}

// ---------- chat-suggested-replies: what the user could write next ----------

fn suggestions(texts: &[&str]) -> AetherEvent {
    AetherEvent::Suggestions { suggestions: texts.iter().map(|text| text.to_string()).collect() }
}

#[test]
fn suggested_replies_are_rows_under_the_answer_each_a_target_of_its_own() {
    let mut log = Log::default();
    log.apply(&say("Listo, quedó hecho.", true));
    let before = plain(&rows(&log, 100, 20));
    assert!(log.apply(&suggestions(&["Agrega pruebas para ese caso", "¿Qué falta para cerrarlo?"])));
    let (lines, spots) = drawn(&log, 100);
    let text = plain(&lines);
    assert_eq!(before, [" ✦ Aether", "", "   Listo, quedó hecho."]);
    let (answer, replies) = text.split_at(before.len());
    assert_eq!(answer, before.as_slice(), "the complete answer stays in place");
    assert_eq!(replies.iter().map(|line| line.trim_end()).collect::<Vec<_>>(),
        ["   ↳ Agrega pruebas para ese caso", "   ↳ ¿Qué falta para cerrarlo?"]);
    assert_eq!(log.open_suggestions().map(<[String]>::to_vec), Some(vec!["Agrega pruebas para ese caso".to_owned(), "¿Qué falta para cerrarlo?".to_owned()]));
    // Each row is a spot of its own, owned by the suggestions: never read as an option or a card's answer.
    assert_eq!(spots.len(), 2, "{spots:?}");
    assert!(spots.iter().all(|spot| spot.owner == Owner::Suggestions && spot.x == 3), "{spots:?}");
    assert_eq!((spots[0].button, spots[0].up, spots[1].button, spots[1].up), (0, 1, 1, 0));
    assert_eq!(spots[0].width, "↳ Agrega pruebas para ese caso".chars().count());
}

#[test]
fn suggested_replies_follow_the_options_and_are_cleaned_like_every_text_of_the_log() {
    let mut log = Log::default();
    log.apply(&say("¿A o B?", true));
    log.apply(&options(&["A", "B"]));
    assert!(!log.apply(&suggestions(&["", "sí", "dale"])), "nothing to suggest changes nothing");
    log.apply(&suggestions(&["\u{1b}[31mrojo\u{1b}[0m\ny\tverde", &"palabra ".repeat(30)]));
    let labels = log.open_suggestions().unwrap().to_vec();
    assert_eq!(labels[0], "rojo y verde");
    assert!(labels[1].chars().count() <= crate::aether::protocol::SUGGESTION_CHARS && labels[1].ends_with('…'), "{:?}", labels[1]);
    let (lines, spots) = drawn(&log, 60);
    let text = plain(&lines);
    assert!(text.iter().all(|row| row.chars().count() <= 60 && !row.chars().any(char::is_control)), "{text:?}");
    assert!(text.iter().any(|row| row.contains("─●─  1  A")) && text.iter().any(|row| row.contains("↳ rojo y verde")), "{text:?}");
    assert_eq!(spots.iter().filter(|spot| spot.owner == Owner::Options).count(), 2, "the options keep their own buttons");
    assert_eq!(spots.iter().filter(|spot| spot.owner == Owner::Suggestions).count(), 2);
}

#[test]
fn only_the_newest_suggestions_are_open_and_a_card_or_closing_them_leaves_no_trace() {
    let mut log = Log::default();
    log.apply(&say("uno", true));
    log.apply(&suggestions(&["primera"]));
    log.apply(&say("dos", true));
    log.apply(&suggestions(&["segunda"]));
    assert_eq!(log.open_suggestions().map(<[String]>::to_vec), Some(vec!["segunda".to_owned()]));
    let text = plain(&rows(&log, 80, 40)).join("\n");
    assert!(!text.contains("primera") && text.contains("↳ segunda"), "{text}");
    // A question of Radar's closes them: the input answers the card now.
    log.apply(&confirm(&[]));
    assert_eq!(log.open_suggestions(), None);
    let (lines, spots) = drawn(&log, 80);
    assert!(!plain(&lines).join("\n").contains("segunda") && spots.iter().all(|spot| spot.owner != Owner::Suggestions));
    // Closed ones leave the answer and what follows exactly as without them.
    let mut alone = Log::default();
    alone.apply(&say("tres", true));
    alone.push(Entry::User("otra cosa".into()));
    let mut closed = Log::default();
    closed.apply(&say("tres", true));
    closed.apply(&suggestions(&["cuarta"]));
    assert!(closed.close_suggestions() && !closed.close_suggestions(), "closed once");
    closed.push(Entry::User("otra cosa".into()));
    assert_eq!(plain(&rows(&closed, 80, 20)), plain(&rows(&alone, 80, 20)));
}

#[test]
fn suggestions_that_arrive_while_a_card_waits_are_never_open() {
    let mut log = Log::default();
    log.apply(&confirm(&[]));
    log.set_card(Card::Keys);
    log.apply(&say("mientras tanto", true));
    log.apply(&suggestions(&["algo"]));
    assert_eq!(log.open_suggestions(), None);
    assert!(drawn(&log, 100).1.iter().all(|spot| spot.owner == Owner::Card));
}

#[test]
fn the_options_of_an_answer_are_a_selector_that_hugs_it() {
    // S1b: the question stays in the answer; its options are numbered buttons right under it.
    let mut log = Log::default();
    log.apply(&say("¿Publico ya o espero a las pruebas?", true));
    let before = plain(&rows(&log, 100, 20));
    assert!(log.apply(&options(&["Publicar ahora", "Esperar a las pruebas", "Cancelar"])));
    let lines = rows(&log, 100, 20);
    let text = plain(&lines);
    assert_eq!(text.len(), 5, "the signed answer, the sky and the buttons, with no blank row between them: {text:?}");
    assert_eq!(text[..3], before[..3], "the answer is drawn as it always was");
    assert!(is_sky(&text[3], "   "), "{text:?}");
    assert_eq!(text[4], "   ─●─  1  Publicar ahora   ─●─  2  Esperar a las pruebas   ─●─  3  Cancelar");
    assert!(lines.iter().flat_map(|line| &line.spans).all(|span| span.style.bg == Some(NIGHT) || span.content.trim().len() == 1), "on the night, but for the key caps");
    assert_eq!(log.open_options().map(<[String]>::to_vec), Some(vec!["Publicar ahora".to_owned(), "Esperar a las pruebas".to_owned(), "Cancelar".to_owned()]));
    // The next turn stands apart from it by the two blank rows that part turns.
    log.push(Entry::User("otra cosa".into()));
    let text = plain(&rows(&log, 100, 20));
    assert!(text[5].trim().is_empty() && text[6].trim().is_empty() && text[7].trim().starts_with('▄') && text[8].contains("otra cosa"), "{text:?}");
}

#[test]
fn an_answer_without_options_is_drawn_exactly_as_before() {
    // S1b: «A reply without `options` looks exactly as it does today».
    let alone = {
        let mut log = Log::default();
        log.apply(&say("Hola, todo en calma.", true));
        rows(&log, 80, 20)
    };
    for none in [options(&[]), options(&["", "  ", "\u{1b}[0m"])] {
        let mut log = Log::default();
        log.apply(&say("Hola, todo en calma.", true));
        assert!(!log.apply(&none), "nothing to offer changes nothing");
        assert_eq!(rows(&log, 80, 20), alone);
        assert_eq!((log.entries().count(), log.open_options()), (1, None));
    }
}

#[test]
fn option_labels_are_cleaned_like_every_text_of_the_log_and_only_three_are_kept() {
    let mut log = Log::default();
    log.apply(&say("elige", true));
    let long = "palabra ".repeat(30);
    log.apply(&options(&["\u{1b}[31mrojo\u{1b}[0m\ny\tverde\u{7}", &long, "tres", "cuatro"]));
    let labels = log.open_options().expect("the options are open").to_vec();
    assert_eq!(labels.len(), 3, "{labels:?}");
    assert_eq!((labels[0].as_str(), labels[2].as_str()), ("rojo y verde", "tres"), "no escapes, one line, the fourth ignored");
    assert_eq!(labels[1], long.trim(), "choosing it sends the whole option");
    let screen = plain(&rows(&log, 200, 40)).join(" ");
    assert!(screen.contains(&super::super::commands::clip(long.trim(), crate::aether::protocol::OPTION_CHARS)) && !screen.contains(long.trim()), "its button shows a short one: {screen}");
    for row in plain(&rows(&log, 60, 40)) {
        assert!(row.chars().count() <= 60 && !row.chars().any(char::is_control), "{row:?}");
    }
}

#[test]
fn the_chat_applies_the_engines_own_rule_to_the_labels_it_receives() {
    // Defense in depth: whoever sent the event, a label that says yes is never a button, only the first three of
    // the list count, and a label that says no is offered (`protocol::offered`, the one rule).
    let mut log = Log::default();
    log.apply(&say("elige", true));
    assert!(log.apply(&options(&["Dale", "Conservar", "Cancelar", "Otra"])));
    assert_eq!(log.open_options().map(<[String]>::to_vec), Some(vec!["Conservar".to_owned(), "Cancelar".to_owned()]));
    assert!(!plain(&rows(&log, 100, 20)).join("\n").contains("Dale"));
    // Nothing left to offer: nothing is drawn. Invisible characters are gone from what is shown and sent.
    let mut log = Log::default();
    log.apply(&say("elige", true));
    assert!(!log.apply(&options(&["sí", "AUTORIZO PELIGRO", "", "esta no llega"])));
    assert_eq!((log.entries().count(), log.open_options()), (1, None));
    log.apply(&options(&["👨\u{200d}👩\u{200d}👧 Borrar", "⚠\u{fe0f} Revisar"]));
    assert_eq!(log.open_options().map(<[String]>::to_vec), Some(vec!["👨👩👧 Borrar".to_owned(), "⚠ Revisar".to_owned()]));
}

#[test]
fn options_that_arrive_while_a_card_is_open_are_never_an_open_selector() {
    // One selector is open at a time: while Radar's own question waits, an answer's options take no key and no click.
    let picks = |log: &Log| log.entries().filter_map(|e| if let Entry::Options { pick, .. } = e { Some(*pick) } else { None }).collect::<Vec<_>>();
    for card in [Card::Ask, Card::Keys] {
        let mut log = Log::default();
        log.apply(&confirm(&[]));
        log.set_card(card);
        log.apply(&say("¿A o B?", true));
        assert!(log.apply(&options(&["A", "B"])), "they are still shown, as what the answer offered");
        assert_eq!((picks(&log), log.open_options()), (vec![Pick::Closed], None), "{card:?}");
        let (lines, spots) = drawn(&log, 100);
        assert!(spots.iter().all(|spot| spot.owner == super::Owner::Card) && spots.len() == if card == Card::Keys { 3 } else { 0 }, "{card:?}: only the card's buttons take a click: {spots:?}");
        assert!(style_of(&lines, "A").fg == Some(MUTED) && style_of(&lines, "B").fg == Some(MUTED), "{card:?}: dim");
        // Once the card is closed they stay closed: an answer to the card never reopens them.
        log.set_card(Card::Closed);
        assert_eq!((picks(&log), log.open_options()), (vec![Pick::Closed], None));
    }
    // No card waits (none at all, or one that was closed or expired): the options are open, as before.
    for closed in [None, Some(Card::Closed), Some(Card::Expired)] {
        let mut log = Log::default();
        if let Some(card) = closed {
            log.apply(&confirm(&[]));
            log.set_card(card);
        }
        log.apply(&say("¿A o B?", true));
        log.apply(&options(&["A", "B"]));
        assert_eq!(picks(&log), [Pick::Open], "{closed:?}");
    }
}

#[test]
fn only_the_newest_selector_is_open_and_a_closed_one_keeps_what_was_chosen() {
    // S2d: «Only the newest selector is ever open».
    let mut log = Log::default();
    log.apply(&say("¿A o B?", true));
    log.apply(&options(&["A", "B"]));
    log.apply(&say("¿C o D?", true));
    log.apply(&options(&["C", "D"]));
    let picks = |log: &Log| log.entries().filter_map(|e| if let Entry::Options { pick, .. } = e { Some(*pick) } else { None }).collect::<Vec<_>>();
    assert_eq!(picks(&log), [Pick::Closed, Pick::Open]);
    assert_eq!(log.open_options().map(<[String]>::to_vec), Some(vec!["C".to_owned(), "D".to_owned()]));
    // Chosen: that button stays lit and the other dims, on the screen too.
    assert!(log.close_options(Some(1)));
    assert_eq!((picks(&log), log.open_options()), (vec![Pick::Closed, Pick::Chosen(1)], None));
    let lines = rows(&log, 80, 20);
    assert!(style_of(&lines, "D").add_modifier.contains(Modifier::BOLD) && style_of(&lines, "C").fg == Some(MUTED));
    assert!(!log.close_options(None), "closing again changes nothing, and keeps what was chosen");
    assert_eq!(picks(&log), [Pick::Closed, Pick::Chosen(1)]);
    // A question of Radar's own closes the options that still waited: its card is the newest selector.
    log.apply(&say("¿E o F?", true));
    log.apply(&options(&["E", "F"]));
    log.apply(&confirm(&[]));
    assert_eq!((picks(&log).last().copied(), log.open_options()), (Some(Pick::Closed), None));
    // Sent something else: all of them dim.
    let mut log = Log::default();
    log.apply(&say("¿A o B?", true));
    log.apply(&options(&["A", "B"]));
    assert!(log.close_options(None));
    let lines = rows(&log, 80, 20);
    assert!(style_of(&lines, "A").fg == Some(MUTED) && style_of(&lines, "B").fg == Some(MUTED));
    // `Cleared` leaves none.
    log.apply(&AetherEvent::Cleared);
    assert_eq!((picks(&log), log.open_options()), (vec![], None));
}

#[test]
fn the_buttons_of_the_open_selector_are_found_where_the_conversation_draws_them() {
    // S2b: a click needs the cells of each button, whatever follows the selector in the conversation.
    let cut = |lines: &[Line<'static>], spot: &Spot| -> String {
        let row = &plain(lines)[lines.len() - 1 - spot.up];
        row.chars().skip(spot.x).take(spot.width).collect()
    };
    let mut log = Log::default();
    log.apply(&say("¿A o B?", true));
    log.apply(&options(&["Publicar ahora", "Esperar"]));
    let (lines, spots) = drawn(&log, 100);
    assert_eq!(lines, window(&log, 100, usize::MAX, 0), "the same rows the panel draws");
    assert_eq!(spots.iter().map(|spot| (spot.button, cut(&lines, spot))).collect::<Vec<_>>(), [(0, "─●─  1  Publicar ahora".to_owned()), (1, "─●─  2  Esperar".to_owned())]);
    // A notice lands under it (a mission's news): the buttons are still found, two rows further up.
    log.push(Entry::Notice("una misión terminó".into()));
    let (lines, spots) = drawn(&log, 100);
    assert_eq!(spots.iter().map(|spot| (spot.up, cut(&lines, spot))).collect::<Vec<_>>(), [(2, "─●─  1  Publicar ahora".to_owned()), (2, "─●─  2  Esperar".to_owned())]);
    // Narrow: every row of a wrapped button is its own.
    let (lines, spots) = drawn(&log, 20);
    assert!(spots.len() > 2 && spots.iter().all(|spot| spot.x + spot.width <= 20), "{spots:?}");
    let first: String = spots.iter().filter(|spot| spot.button == 0).map(|spot| cut(&lines, spot)).collect();
    assert!(first.contains('1') && first.split_whitespace().collect::<String>().ends_with("Publicarahora"), "{first:?}");
    // Closed: no button takes a click.
    log.close_options(None);
    assert!(drawn(&log, 100).1.is_empty());
    // An open card: its buttons, behind the bar; closed or only asked with words, none.
    let mut log = Log::default();
    log.apply(&confirm(&["borra archivos"]));
    assert!(drawn(&log, 100).1.is_empty(), "a card nobody opened has no buttons yet");
    log.set_card(Card::Keys);
    let (lines, spots) = drawn(&log, 100);
    assert_eq!(spots.iter().map(|spot| (spot.button, cut(&lines, spot))).collect::<Vec<_>>(), [(0, " 1  Autorizar".to_owned()), (1, " 2  No".to_owned())]);
    log.set_card(Card::Closed);
    log.answer_card(Some(1));
    assert!(drawn(&log, 100).1.is_empty(), "an answered card takes no click");
}

#[test]
fn a_tool_that_stopped_at_a_question_says_what_it_waits_for_and_never_that_it_failed() {
    let mut log = Log::default();
    log.apply(&AetherEvent::ToolWaiting { tool: "dispatch_mission".into(), summary: "esperando confirmación".into() });
    let lines = rows(&log, 60, 10);
    let text = plain(&lines);
    // It leads with what it waits for, in words; which call it is comes after, quietly.
    assert_eq!(text, [" ◆ Esperando confirmación · nuevo agente"]);
    assert!(!text[0].contains("falló") && !text[0].contains(" ok"), "{text:?}");
    // Amber, the colour of something pending: not the ruby of a failure nor the muted grey of a finished call.
    let status = &lines[0].spans[2];
    assert_eq!((status.content.as_ref(), status.style.fg, status.style.bg), ("Esperando confirmación", Some(theme::AMBER), Some(NIGHT)));
    assert_eq!(lines[0].spans.last().map(|s| (s.content.as_ref(), s.style.fg)), Some(("nuevo agente", Some(MUTED))));
    for width in 6..60 {
        let row = plain(&rows(&log, width, 3)).remove(0);
        assert!(cells(&row) < width && (width < 28 || row.contains("Esperando confirmación")), "{width}: {row:?}");
    }
}

#[test]
fn a_recommendation_is_explained_in_the_launch_choice_not_in_the_conversation() {
    let mut log = Log::default();
    let summary = "Claude Code: el encargo es de interfaz (UI, TUI o frontend) · modelo Claude Opus 5.5 (claude-opus-5-5): diseño";
    // A recommendation, a failed one and any other tool add only their tool row: the reason is on the agent's tab.
    log.apply(&AetherEvent::Tool { tool: "recommend_agent".into(), ok: true, summary: summary.into() });
    log.apply(&AetherEvent::Tool { tool: "recommend_agent".into(), ok: false, summary: "refused".into() });
    log.apply(&AetherEvent::Tool { tool: "read_file".into(), ok: true, summary: "src/main.rs".into() });
    assert_eq!(log.entries().count(), 3);
    assert!(log.entries().all(|e| matches!(e, Entry::Tool { .. })), "{:?}", log.entries().collect::<Vec<_>>());
    assert!(!log.entries().any(|e| matches!(e, Entry::Notice(text) if text.contains("Por qué se recomienda"))));
}

fn chosen(effort: Option<&str>, profile: Option<&str>, task: &str) -> crate::aether::ChosenLaunch {
    crate::aether::ChosenLaunch { agent: "Gentle Shell".into(), model: "antigravity/gemini-4-neon".into(),
        effort: effort.map(str::to_owned), mode: None, profile: profile.map(str::to_owned), task: task.into(), purpose: task.into() }
}

#[test]
fn the_launch_card_keeps_the_mode_separate_from_the_level() {
    let mut log = Log::default();
    log.push(Entry::Choice(crate::aether::ChosenLaunch {
        agent: "Claude Code".into(), model: "claude-opus-5-6".into(), mode: Some(aether_run::agent::LaunchMode::Ultracode),
        ..chosen(Some("high"), None, "revisar")
    }));
    let text = plain(&window(&log, 100, usize::MAX, 0)).join("\n");
    assert!(text.contains("Modelo   claude-opus-5-6 · alto") && text.contains("Modo     /ultracode"), "{text}");
}

#[test]
fn the_launch_choice_is_a_card_with_a_row_per_fact_the_model_lit_and_nothing_asked() {
    let mut log = Log::default();
    log.push(Entry::Choice(chosen(Some("high"), Some("solo-gemini"), "rediseñar el popup de recomendación")));
    for width in [60, 100, 160] {
        let lines = window(&log, width, usize::MAX, 0);
        let rows = plain(&lines);
        let text = rows.join("\n");
        let at = |needle: &str| rows.iter().position(|r| r.contains(needle)).unwrap_or_else(|| panic!("{needle:?} not drawn:\n{text}"));
        assert!(rows[at("╭ Elección de inicio ")].trim_end().ends_with('╮'), "{text}");
        assert!(at("Agente   Gentle Shell") < at("Modelo   antigravity/gemini-4-neon · alto"), "{text}");
        assert!(at("Modelo   ") < at("Perfil   solo-gemini") && at("Perfil   ") < at("Para qué «rediseñar el popup de recomendación»"), "{text}");
        assert!(!text.contains("Tarea"), "a task that is its purpose is said once: {text}");
        // Choosing was the confirmation: the card closes with a plain edge and asks for nothing.
        assert!(rows[at("╰─")].trim_end().ends_with("─╯") && !text.contains("confirmar"), "{text}");
        // A frame: every row of the card is as wide as its edges.
        let card: Vec<&String> = rows.iter().skip(at("╭")).take(6).collect();
        let widths: Vec<usize> = card.iter().map(|r| r.trim_end().chars().count()).collect();
        assert!(widths.windows(2).all(|w| w[0] == w[1]), "{widths:?}\n{text}");
        // The model is what is lit; the labels are muted.
        let model = lines[at("Modelo")].spans.iter().find(|s| s.content.contains("gemini-4-neon")).unwrap();
        assert_eq!((model.style.fg, model.style.add_modifier.contains(Modifier::BOLD)), (Some(LAVENDER), true));
        let label = lines[at("Modelo")].spans.iter().find(|s| s.content.starts_with("Modelo")).unwrap();
        assert_eq!(label.style.fg, Some(MUTED));
    }
}

/// 2026-12-02: «el chat utiliza un espacio máximo, y en pantallas más grandes, no aprovecha ese espacio». AETHER's
/// answers, its options and the launch choice card wrap at the panel's own width, however wide it is.
#[test]
fn on_a_wide_panel_the_answers_the_options_and_the_choice_card_use_the_whole_width() {
    let words = |prefix: &str| (1..=120).map(|n| format!("{prefix}{n}")).collect::<Vec<_>>().join(" ");
    let mut log = Log::default();
    log.push(Entry::Aether { text: words("respuesta"), is_final: true });
    let options: Vec<String> = (1..=3).map(|n| format!("opción{n} con bastante texto para leer")).collect();
    log.push(Entry::Options { labels: options.clone(), pick: Pick::Open });
    log.push(Entry::Choice(chosen(None, None, &words("tarea"))));
    for width in [160, 240] {
        let rows = plain(&window(&log, width, usize::MAX, 0));
        let text = rows.join("\n");
        let widest = |needle: &str| rows.iter().filter(|r| r.contains(needle)).map(|r| r.trim_end().chars().count()).max().unwrap_or(0);
        // Buttons that would wrap at a fixed width of reading sit side by side.
        assert!(rows.iter().any(|r| options.iter().all(|o| r.contains(o.as_str()))), "{text}");
        for needle in ["respuesta", "tarea"] {
            let used = widest(needle);
            assert!(used > width - 20 && used <= width, "{needle} uses {used} of {width} columns\n{text}");
        }
        assert!(rows.iter().all(|r| r.chars().count() <= width), "{text}");
    }
    // An agent's last message in the detail panel keeps its width of reading.
    let detail = super::markdown(&words("mensaje"), 240, super::Paper::flush(theme::CANVAS));
    assert!(plain(&detail).iter().all(|r| r.trim_end().chars().count() <= 100), "{:?}", plain(&detail));
}

#[test]
fn a_choice_without_profile_or_task_says_only_what_it_has_and_a_long_task_wraps_inside_the_card() {
    let mut log = Log::default();
    log.push(Entry::Choice(chosen(None, None, "")));
    let text = plain(&window(&log, 100, usize::MAX, 0)).join("\n");
    assert!(text.contains("Modelo   antigravity/gemini-4-neon ") && !text.contains("Perfil") && text.contains("Para qué sin tarea"), "{text}");
    let long = "una tarea larga ".repeat(12);
    let mut log = Log::default();
    log.push(Entry::Choice(chosen(Some("xhigh"), None, long.trim())));
    let rows = plain(&window(&log, 60, usize::MAX, 0));
    let text = rows.join("\n");
    assert!(text.contains("antigravity/gemini-4-neon · muy alto"), "{text}");
    let tarea = rows.iter().position(|r| r.contains("Para qué «una tarea larga")).unwrap();
    let under = format!("│{}", " ".repeat(10));
    assert!(rows[tarea + 1].contains(&under) && rows[tarea + 1].contains("tarea"), "the task wraps under its own column\n{text}");
    let widths: Vec<usize> = rows.iter().filter(|r| r.contains('│') || r.contains('╭') || r.contains('╰')).map(|r| r.trim_end().chars().count()).collect();
    assert!(widths.windows(2).all(|w| w[0] == w[1]), "{widths:?}\n{text}");
}

/// 2026-12-01: «cada agente que se cree, debería tener un apartado para permitirte ver PARA QUÉ es ese agente». A
/// delegation types only a pointer to its handoff: the card says what the agent is for, and the pointer under it.
#[test]
fn a_delegations_choice_says_what_the_agent_is_for_above_the_pointer_it_types() {
    let mut log = Log::default();
    let mut c = chosen(None, None, "Lee primero el handoff: C:\\h\\ab12.md");
    c.purpose = "Arreglar cómo se visualiza la interfaz del proyecto x".into();
    log.push(Entry::Choice(c));
    let rows = plain(&window(&log, 100, usize::MAX, 0));
    let text = rows.join("\n");
    let at = |needle: &str| rows.iter().position(|r| r.contains(needle)).unwrap_or_else(|| panic!("{needle:?} not drawn:\n{text}"));
    assert!(at("Para qué «Arreglar cómo se visualiza la interfaz del proyecto x»") < at("Tarea    «Lee primero el handoff"), "{text}");
}

#[test]
fn effort_levels_are_said_in_words_on_the_card_and_an_unknown_one_as_it_came() {
    for (level, said) in [("off", "sin razonamiento"), ("minimal", "mínimo"), ("low", "bajo"), ("medium", "medio"), ("high", "alto"), ("xhigh", "muy alto"), ("max", "máximo"), ("persistent", "persistente"), ("turbo", "turbo")] {
        assert_eq!(super::effort_words(level), said);
    }
}

/// The rows kept between frames (`Laid`, tui-performance-five-agents S4) are the rows a log laid out for the first time
/// draws: after every change of the conversation (an answer that grows, a tool that opens its detail, a card that is
/// asked, expires and closes, two entries that say the same), at any width and anywhere in the scroll; and they never
/// outnumber the entries of the log.
#[test]
fn the_rows_kept_between_frames_are_the_rows_a_first_layout_draws() {
    let tool = |ok| AetherEvent::Tool { tool: "read_file".into(), ok, summary: "src/tui/chat.rs".into() };
    let steps: Vec<Box<dyn Fn(&mut Log)>> = vec![
        Box::new(|log| log.push(Entry::User("¿qué hizo el agente?".into()))),
        Box::new(|log| log.follow_turn(true)),
        Box::new(|log| { log.apply(&AetherEvent::SayDelta { text: "Está **ejecutando** ".into() }); }),
        Box::new(|log| { log.apply(&AetherEvent::SayDelta { text: "los tests con `cargo test`".into() }); }),
        Box::new(move |log| { log.apply(&tool(true)); }),
        Box::new(|log| { log.toggle_newest_activity(); }),
        Box::new(|log| { log.apply(&say("# Estado\nEstá **ejecutando** los tests:\n\n```rust\nlet n = 1;\n```\n\n- uno\n- dos", true)); }),
        Box::new(|log| { log.apply(&AetherEvent::Options { options: vec!["sí, sigue".into(), "no, para".into()] }); }),
        Box::new(|log| log.push(Entry::User("igual".into()))),
        Box::new(|log| log.push(Entry::User("igual".into()))),
        Box::new(|log| { log.apply(&card_with_parts(&["borra la rama"], "¿lo hago?")); }),
        Box::new(|log| { log.set_card(Card::Keys); }),
        Box::new(|log| { log.set_card(Card::Expired); }),
        Box::new(|log| { log.set_card(Card::Closed); }),
        Box::new(move |log| { log.apply(&tool(false)); }),
        Box::new(|log| log.follow_turn(false)),
        Box::new(|log| log.push(Entry::Notice("una nota".into()))),
        Box::new(|log| { log.apply(&AetherEvent::Cleared); }),
        Box::new(|log| log.push(Entry::User("otra conversación".into()))),
    ];
    // One log is drawn after every step, as the frames draw it; the other is built again for each comparison and has
    // never been drawn before it.
    let mut warm = Log::default();
    for (done, step) in steps.iter().enumerate() {
        step(&mut warm);
        let mut cold = Log::default();
        steps[..=done].iter().for_each(|step| step(&mut cold));
        for width in [60, 24, 60] {
            assert_eq!(drawn(&warm, width), drawn(&cold, width), "step {done}, width {width}: the whole conversation and its buttons");
            let kept: usize = warm.laid.borrow().slots.values().map(Vec::len).sum();
            assert!(kept <= warm.entries.len(), "step {done}: {kept} kept rows for {} entries", warm.entries.len());
            assert_eq!(window(&warm, width, 4, 2), window(&cold, width, 4, 2), "step {done}, width {width}: a view scrolled up");
        }
    }
}

/// Should no walk over the whole log come while the log changes (a view that only asks for its last rows), the rows
/// kept between frames start again rather than grow: they never pass `LAID_MAX`.
#[test]
fn the_rows_kept_between_frames_are_bounded_without_a_walk_over_the_whole_log() {
    let mut log = Log::default();
    log.push(Entry::User("una pregunta larga ".repeat(20).into()));
    for n in 0..2 * LAID_MAX + 10 {
        // The answer grows by a word: its entry is another one for the kept rows, and two rows of it fill the view.
        log.apply(&AetherEvent::SayDelta { text: format!("palabra{n} ") });
        let rows = window(&log, 40, 2, 0);
        assert!(n < 20 || rows.len() == 2, "the view shows the end of the answer");
        let kept: usize = log.laid.borrow().slots.values().map(Vec::len).sum();
        assert!(kept <= LAID_MAX && kept == log.laid.borrow().kept, "{kept} kept rows after {n} changes");
    }
}

#[test]
fn width_layout_reuses_finished_markdown_across_view_transitions() {
    use crate::tui::perf::count_full_markdown;

    let build = || {
        let mut log = Log::default();
        for n in 0..4 {
            log.apply(&say(&format!("## Respuesta {n}\n\n**Estado:** {}\n\n```rust\nlet n = {n};\n```", "una palabra ".repeat(12)), true));
        }
        log.apply(&card_with_parts(&["revisar el resultado"], "¿continúo?"));
        log.set_card(Card::Keys);
        log.apply(&delta("Borrador **en curso** "));
        log
    };
    let change = |log: &mut Log| {
        log.set_card(Card::Expired);
        log.apply(&delta("con `texto nuevo`"));
    };
    let mut warm = build();
    for width in [141, 74] {
        let (actual, misses) = count_full_markdown(|| drawn(&warm, width));
        assert_eq!(misses, (4, 1), "first walk at width {width}");
        assert!(!actual.1.is_empty(), "the open card has selector hits");
        assert_eq!(actual, drawn(&build(), width));
    }

    let (actual, unchanged) = count_full_markdown(|| drawn(&warm, 141));
    assert_eq!(actual, drawn(&build(), 141), "warmed rows and open selector hits");

    change(&mut warm);
    let mut changed = Vec::new();
    for width in [74, 141] {
        let mut cold = build();
        change(&mut cold);
        let (actual, misses) = count_full_markdown(|| drawn(&warm, width));
        assert!(actual.1.is_empty(), "the expired card has no selector hits");
        assert_eq!(actual, drawn(&cold, width), "styled rows and selector hits at {width}");
        assert_eq!(window(&warm, width, 5, 3), window(&cold, width, 5, 3), "scrolled rows at {width}");
        assert!(warm.laid.borrow().kept <= warm.entries.len(), "old draft and card slots were swept");
        changed.push(misses);
    }
    assert_eq!((unchanged, changed), ((0, 0), vec![(0, 1), (0, 1)]), "returning to a warmed width must not reformat finished Markdown");
}

#[test]
fn width_layout_does_not_retain_three_widths_for_one_entry() {
    use crate::tui::perf::count_full_markdown;

    let build = || {
        let mut log = Log::default();
        log.apply(&say(&format!("**Resultado:** {}", "texto largo ".repeat(20)), true));
        log
    };
    let warm = build();
    for width in [141, 74, 97] {
        let (actual, misses) = count_full_markdown(|| drawn(&warm, width));
        assert_eq!(actual, drawn(&build(), width));
        assert_eq!(misses, (1, 0), "a new width needs its own layout");
    }
    let mut misses = 0;
    for width in [141, 74, 97] {
        let (actual, (final_md, _)) = count_full_markdown(|| drawn(&warm, width));
        assert_eq!(actual, drawn(&build(), width));
        assert!(warm.laid.borrow().kept <= 1, "one entry has at most one identity");
        misses += final_md;
    }
    assert!(misses > 0, "three widths cannot all remain warm");
}

#[test]
fn width_layout_evicts_renderings_not_identities_at_capacity_on_partial_walks() {
    let mut log = Log::default();
    for n in 0..MAX_ENTRIES {
        log.push(Entry::Notice(format!("Notice {n}")));
    }
    for width in [141, 74] { drawn(&log, width); }
    let check = |log: &Log, identities| {
        let laid = log.laid.borrow();
        let slots = || laid.slots.values().flatten();
        assert_eq!(slots().count(), identities);
        assert_eq!(laid.kept, identities);
        assert_eq!(slots().map(|slot| 1 + usize::from(slot.alternate.is_some())).sum::<usize>(), LAID_MAX);
        assert_eq!(laid.renderings, LAID_MAX);
    };
    check(&log, MAX_ENTRIES);

    let previous = Laid::key(log.entries.back().unwrap());
    assert_eq!(window(&log, 97, 1, 0).len(), 1);
    check(&log, MAX_ENTRIES);
    {
        let laid = log.laid.borrow();
        let slot = &laid.slots[&previous][0];
        assert_eq!(slot.latest.width, 97);
        assert_eq!(slot.alternate.as_ref().map(|r| r.width), Some(74), "third width evicts the least recently used one");
    }

    log.push(Entry::Notice("Newest notice".into()));
    let newest = Laid::key(log.entries.back().unwrap());
    for width in [97, 141] {
        assert_eq!(window(&log, width, 1, 0).len(), 1);
        check(&log, MAX_ENTRIES + 1);
        let laid = log.laid.borrow();
        let slot = &laid.slots[&newest][0];
        assert_eq!(slot.latest.width, width);
        assert!(slot.alternate.is_none(), "a slot cannot add a second width at capacity");
    }
}

#[test]
fn width_layout_forgets_only_the_live_draft_on_partial_walks() {
    let build = || {
        let mut log = Log::default();
        log.apply(&say("Matching text", false));
        log.apply(&delta("Matching text"));
        log
    };
    let mut warm = build();
    let shared = Laid::key(warm.entries.back().unwrap());
    assert_eq!(Some(shared), warm.entries.front().map(Laid::key));
    for width in [141, 74] { drawn(&warm, width); }
    {
        let laid = warm.laid.borrow();
        assert_eq!(laid.slots[&shared].len(), 2);
        assert_eq!(laid.renderings, 4);
    }

    let mut cold = build();
    for log in [&mut warm, &mut cold] { log.apply(&delta(" with more words")); }
    assert_eq!(window(&warm, 74, 1, 0), window(&cold, 74, 1, 0));
    let changed = Laid::key(warm.entries.back().unwrap());
    {
        let laid = warm.laid.borrow();
        let slots = &laid.slots[&shared];
        assert_eq!(slots.len(), 1);
        assert!(!slots[0].place.draft && slots[0].alternate.is_some());
        assert_eq!(laid.draft_key, Some(changed));
        assert_eq!(laid.renderings, 3);
    }

    for log in [&mut warm, &mut cold] {
        log.push(Entry::Output { title: "Output".into(), body: "a trailing line".into() });
        assert!(log.draft.is_some(), "the stream still exists, but is not the newest drawable entry");
    }
    assert_eq!(window(&warm, 74, 1, 0), window(&cold, 74, 1, 0));
    let laid = warm.laid.borrow();
    assert!(laid.draft_key.is_none());
    assert!(!laid.slots.contains_key(&changed), "the bounded walk discarded an undrawable draft");
    assert_eq!(laid.slots[&shared].len(), 1, "the closed step is still cached");
    assert_eq!(laid.renderings, 3);
}

// ---- The answer while it arrives (chat-design-proposals, proposal 3) --------------------------------------------

fn delta(text: &str) -> AetherEvent {
    AetherEvent::SayDelta { text: text.into() }
}

#[test]
fn a_draft_is_drawn_as_the_answer_it_will_be_with_a_cursor_at_its_end() {
    let mut log = Log::default();
    for piece in ["## Resul", "tado\nCambié **3 archivos**:\n- `theme", ".rs`\n- `quo"] { log.apply(&delta(piece)); }
    let lines = rows(&log, 60, 20);
    assert_eq!(plain(&lines), [" ✦ Aether", "", "   Resultado", "   Cambié 3 archivos:", "   • theme.rs", "   • quo▌"]);
    let style = |needle: &str| style_of(&lines, needle);
    assert_eq!((style("Cambié ").fg, style("3 archivos").fg), (Some(TEXT), Some(STRONG)), "the colours of a finished answer, not the grey of a step");
    assert_eq!((style("quo").fg, style("quo").bg), (Some(INLINE_CODE), Some(CHIP_BG)), "a mark still open on the last line is closed for now");
    assert_eq!((style("▌").fg, style("▌").bg), (Some(LAVENDER), Some(NIGHT)));
    // The answer takes its place: the same rows, without the cursor.
    let whole = "## Resultado\nCambié **3 archivos**:\n- `theme.rs`\n- `quota.rs`";
    log.apply(&delta("ta.rs`"));
    let draft = plain(&rows(&log, 60, 20));
    log.apply(&say(whole, true));
    let done = plain(&rows(&log, 60, 20));
    assert_eq!(draft.iter().map(|row| row.replace('▌', "")).collect::<Vec<_>>(), done);
    assert!(!done.join("\n").contains('▌'));
}

#[test]
fn no_mark_of_a_draft_shows_raw_at_any_point_of_its_arrival_and_no_row_passes_the_width() {
    let text = "# Título **fuerte**\n\nCambié **tres archivos** y `dos rutas`:\n- **uno** con `código`\n* dos\n\n---\n```rust\nlet x = 1;\n```\n> cita\nfin";
    let mut log = Log::default();
    for (n, c) in text.chars().enumerate() {
        log.apply(&delta(&c.to_string()));
        for width in [60, 18] {
            let lines = rows(&log, width, 60);
            let shown = plain(&lines);
            let all = shown.join("\n");
            assert!(!all.contains(['*', '`', '#']) && !all.contains("--"), "after {} characters, width {width}: {shown:#?}", n + 1);
            assert_eq!(all.matches('▌').count(), 1, "one cursor: {shown:#?}");
            assert!(lines.iter().all(|line| line.width() <= width), "after {} characters, width {width}: {shown:#?}", n + 1);
        }
    }
    // Inside a block of code a lone mark is code: shown, and the cursor sits in the slot without widening it.
    let mut log = Log::default();
    log.apply(&delta("```sh\necho **"));
    let lines = rows(&log, 40, 10);
    assert_eq!(plain(&lines)[3].trim_end(), "   ▎ echo **▌");
    assert_eq!((lines[3].width(), lines[2].width()), (39, 39));
    assert!(lines[3].spans.iter().skip(2).all(|s| s.style.bg == Some(CODE_BG)));
}

#[test]
fn a_step_that_closed_keeps_the_rows_of_its_draft_in_grey() {
    let mut log = Log::default();
    let text = "Voy a leer **dos archivos** con `read_file`:\n- uno\n- dos";
    log.apply(&delta(text));
    let draft = plain(&rows(&log, 40, 20));
    log.apply(&say(text, false));
    let lines = rows(&log, 40, 20);
    assert_eq!(plain(&lines), draft.iter().map(|row| row.replace('▌', "")).collect::<Vec<_>>(), "nothing moves when it closes");
    assert!(lines[2..].iter().flat_map(|l| &l.spans).filter(|s| !s.content.trim().is_empty())
        .all(|s| (s.style.fg, s.style.bg) == (Some(MUTED), Some(NIGHT)) && s.style.add_modifier.is_empty()), "{lines:?}");
}

// ---- The user's turn (chat-design-proposals, proposal 5) --------------------------------------------------------

#[test]
fn the_time_of_the_users_turn_is_quiet_and_beside_its_first_row() {
    let sent = |text: &str, at| { let mut log = Log::default(); log.push(Entry::User(Sent { text: text.into(), at })); log };
    let long = "revisa el módulo del selector y dime si conserva el contraste\n  y el resto";
    let lines = rows(&sent(long, Some((9, 5))), 50, 20);
    let text = plain(&lines);
    assert!(text[0].trim().chars().all(|c| c == '▄') && text.last().unwrap().trim().chars().all(|c| c == '▀'), "{text:?}");
    assert!(text[1].contains("09:05    revisa el módulo del selector"), "the time costs no row of its own: {text:?}");
    assert!(text.iter().all(|row| !row.contains("TÚ")), "{text:?}");
    let time = lines[1].spans.iter().find(|s| s.content.contains("09:05")).unwrap();
    assert_eq!((time.style.fg, time.style.bg), (Some(theme::MUTED), Some(NIGHT)), "outside the surface");
    assert_eq!(text.iter().filter(|row| row.contains(':')).count(), 1, "once: {text:?}");
    for width in 6..80 {
        for at in [None, Some((23, 59))] {
            let lines = rows(&sent(long, at), width, 60);
            assert!(lines.iter().all(|line| line.width() <= width), "{width}: {:#?}", plain(&lines));
            assert!(lines.iter().all(|line| line.width() == lines[0].width()), "{width}: every row ends at the same edge");
            assert_eq!(plain(&lines).concat().contains("23:59"), at.is_some() && width - 2 * MARGIN >= 24,
                "{width}: time is said only when the words keep their room");
        }
    }
    assert_eq!(plain(&rows(&sent("ok", Some((7, 3))), 60, 20))[1].trim(), "07:03    ok");
    assert_eq!(plain(&rows(&sent("ok", None), 60, 20)).iter().map(|row| row.trim().to_owned()).collect::<Vec<_>>(), ["▄▄▄▄▄▄", "ok", "▀▀▀▀▀▀"]);
    // Two messages that say the same at two times are not the same rows.
    let mut log = sent("igual", Some((10, 0)));
    log.push(Entry::User(Sent { text: "igual".into(), at: Some((10, 1)) }));
    let text = plain(&rows(&log, 60, 20));
    let said: Vec<_> = text.iter().filter(|line| line.contains("igual")).map(|line| line.trim()).collect();
    assert_eq!(said, ["10:00    igual", "10:01    igual"]);
}

// ---- Code and tables (chat-design-proposals, proposal 7) --------------------------------------------------------

#[test]
fn the_header_of_a_block_counts_its_lines_once_it_is_whole_and_a_cut_line_says_it_goes_on() {
    let source = "```rust\nfn main() {\n    let mensaje = \"una línea larga\";\n}\n```";
    let lines = answer(source, 36);
    let text = plain(&lines);
    assert_eq!(text, [
        "   ▎ rust                 3 líneas ",
        "   ▎ fn main() {                   ",
        "   ▎     let mensaje = \"una línea  ",
        "   ↳ larga\";                       ",
        "   ▎ }                             ",
    ].map(str::to_owned).map(|row| format!("{:<35}", row.trim_end())));
    assert!(lines.iter().all(|line| line.width() == 35), "{text:?}");
    assert!(plain(&answer("```sh\nls\n```", 36))[0].trim_end().ends_with(" 1 línea"));
    // Still open, nobody knows how many it will have; with no language there is no header, as before.
    assert_eq!(plain(&answer("```rust\nfn main() {", 36))[0].trim_end(), "   ▎ rust");
    assert_eq!(plain(&answer("```\nuno\n```", 36)).len(), 1);
    // Too narrow for both, the language stays, on one row.
    assert_eq!(plain(&answer("```typescript\nx\n```", 20))[0].trim_end(), "   ▎ typescript");
}

#[test]
fn a_waiting_tool_or_a_card_closes_the_live_table_without_erasing_it() {
    let text = "Comparación:\n\n| Fuente | Estado |\n| --- | --- |\n| Web | Pendiente |";
    for waiting in [true, false] {
        let mut log = Log::default();
        log.apply(&delta(text));
        if waiting {
            log.apply(&AetherEvent::ToolWaiting { tool: "dispatch_mission".into(), summary: "esperando tu elección".into() });
        }
        log.apply(&confirm(&[]));
        for answered in [false, true] {
            if answered {
                assert!(log.answer_card(Some(0)));
                log.apply(&say("Agente iniciado.", true));
            }
            let screen = plain(&rows(&log, 72, 50));
            assert_eq!(screen.iter().filter(|line| line.contains("Web") && line.contains('│') && line.contains("Pendiente")).count(), 1, "{screen:?}");
            assert!(matches!(log.entries().next(), Some(Entry::Aether { text: shown, is_final: true }) if shown == text));
            assert!(log.draft.is_none());
        }
    }
}

#[test]
fn a_table_has_its_columns_lined_up_in_cells_and_its_inline_marks_drawn() {
    let source = "Cambios:\n| Archivo | Cambio | Riesgo |\n|:--|:-:|--:|\n| `theme.rs` | **+1** color | bajo |\n| 界.rs | a \\| b | medio |\n| solo |\nfin";
    for (lines, lead) in [(answer(source, 60), "   "), (markdown(source, 60, Paper::flush(theme::CANVAS)), "")] {
        let text = plain(&lines);
        assert_eq!(text[1..], [
            "Archivo  │  Cambio  │ Riesgo",
            "─────────┼──────────┼───────",
            "theme.rs │ +1 color │   bajo",
            "界.rs    │  a | b   │  medio",
            "solo     │          │",
        ].map(|row| format!("{lead}{row}")).into_iter().chain([format!("{lead}fin")]).collect::<Vec<_>>());
        assert_eq!(style_of(&lines, "Archivo").fg, Some(LAVENDER));
        assert_eq!(style_of(&lines, "Archivo").bg, Some(theme::PILL_BG));
        assert_eq!((style_of(&lines, "theme.rs").bg, style_of(&lines, "+1").fg), (Some(CHIP_BG), Some(STRONG)), "the look of any other words");
        assert_eq!(style_of(&lines, "────────").fg, Some(theme::FAINT));
    }
}

#[test]
fn a_table_that_does_not_fit_is_a_record_per_row_and_loses_nothing() {
    let source = "| Archivo | Cambio |\n|---|---|\n| theme.rs | un color nuevo en la tabla |\n| chat.rs | tres ramas | y una más |";
    assert_eq!(plain(&answer(source, 30)), [
        "   Archivo  theme.rs",
        "   Cambio   un color nuevo en",
        "            la tabla",
        "   ───────────────",
        "   Archivo  chat.rs",
        "   Cambio   tres ramas | y",
        "            una más",
    ]);
    // No room beside the titles either: the values go under them.
    assert_eq!(plain(&answer("| Archivo | Cambio |\n|---|---|\n| theme.rs | un color |", 20)), ["   Archivo", "     theme.rs", "   Cambio", "     un color"]);
    for width in 12..70 {
        let lines = answer(source, width);
        let all = plain(&lines).concat().replace([' ', '─', '|'], "");
        assert!(lines.iter().all(|line| line.width() <= width), "{width}: {:#?}", plain(&lines));
        for word in ["theme.rs", "nuevo", "ramas", "más"] { assert!(all.contains(word), "{width}, {word}: {all}"); }
    }
}

#[test]
fn bars_that_make_no_table_stay_prose_and_code_keeps_its_own() {
    assert_eq!(plain(&answer("usa a | b\ny sigue", 60)), ["   usa a | b", "   y sigue"]);
    assert_eq!(plain(&answer("| a | b |\n|---|\n| c | d |", 60))[0], "   | a | b |", "another number of columns under the titles");
    assert_eq!(plain(&answer("a | b\n---", 60))[0], "   a | b", "a rule is not the line of a table");
    let code = plain(&answer("```\n| a |\n|---|\n```", 60));
    assert!(code[0].contains("| a |") && code[1].contains("|---|"), "{code:?}");
    assert_eq!(plain(&answer("| orden |\n|---|\n| `ls | wc` |", 60)), ["   orden", "   ───────", "   ls | wc"]);
}

#[test]
fn a_table_that_is_arriving_shows_whole_rows_only() {
    let source = "Cambios:\n\n| Archivo | Cambio |\n|---|---|\n| theme.rs | uno |\n| chat.rs | dos |\n\nfin";
    let mut log = Log::default();
    for (n, c) in source.chars().enumerate() {
        log.apply(&delta(&c.to_string()));
        let text = plain(&rows(&log, 60, 30));
        assert!(!text.join("\n").contains('|') && text.join("\n").matches('▌').count() == 1, "after {} characters: {text:#?}", n + 1);
    }
    let all = plain(&rows(&log, 60, 30));
    assert_eq!(all, [
        " ✦ Aether", "", "   Cambios:", " ",
        "   Archivo  │ Cambio", "   ─────────┼───────", "   theme.rs │ uno", "   chat.rs  │ dos",
        " ", "   fin▌",
    ]);
}

/// Proposal 10: the words of a finished task's card are readable from its first frame, in the three themes.
#[test]
fn the_strongest_tint_of_an_arriving_card_keeps_its_words_readable() {
    let mut lines = done_lines("Claude", "voybus", None, 60);
    Arrival::Done.paint(&mut lines, 0);
    for span in lines.iter().flat_map(|line| &line.spans).filter(|span| !span.content.trim().is_empty()) {
        assert_eq!(span.style.bg, Some(theme::mix(NIGHT, theme::GOLD, DONE_FRESH)));
        for name in theme::theme_names() {
            let ratio = theme::contrast_under(name, span.style.fg.unwrap(), span.style.bg.unwrap());
            assert!(ratio >= 4.5, "{name}: {:?} is {ratio:.2}:1", span.content);
        }
    }
}

/// chat-mejoras S2: the blocks a header offers to copy are the ones drawn with one, in their order, each without its
/// fences and without the indent of its opening one.
#[test]
fn the_blocks_with_a_header_are_told_apart_in_the_order_they_are_drawn() {
    assert_eq!(named_blocks("a\n```rust\nlet x = 1;\n  let y = 2;\n```\nb"), ["let x = 1;\n  let y = 2;"]);
    assert_eq!(named_blocks("```rust\nx\n```\n```\ny\n```\n- uno\n  ```sh\n  ls\n    -a\n  ```"), ["x", "ls\n  -a"]);
    assert_eq!(named_blocks("```rust\nx"), ["x"], "a fence left open runs to the end");
    assert!(named_blocks("sin código").is_empty() && named_blocks("```\nx\n```").is_empty());
}

/// The offer goes after the count of lines, takes its cells from the blanks of the header and says where it is; a header
/// with no room for it stays as it was.
#[test]
fn the_offer_to_copy_is_written_over_the_blanks_of_a_header_and_says_its_cells() {
    let head = || markdown("```rust\nlet x = 1;\n```", 40, Paper::CHAT).remove(0);
    let (mut plain, mut done) = (head(), head());
    let width = plain.width();
    let (x, cells) = offer_copy(&mut plain, false).unwrap();
    assert_eq!((plain.width(), cells), (width, 8));
    assert!(plain.to_string().trim_end().ends_with("1 línea   Copiar"), "{plain}");
    assert_eq!(plain.to_string().chars().skip(x).take(cells).collect::<String>(), " Copiar ");
    let (x, cells) = offer_copy(&mut done, true).unwrap();
    assert_eq!(done.to_string().chars().skip(x).take(cells).collect::<String>(), " ✓ Copiado ");
    let mut narrow = markdown("```rust\nlet x = 1;\n```", 18, Paper::CHAT).remove(0);
    let kept = narrow.clone();
    assert!(offer_copy(&mut narrow, false).is_none() && narrow == kept);
}

// ---- The live row of a question (chat-design-proposals, proposal 8) ---------------------------------------------

#[test]
fn the_row_of_a_question_empties_its_bar_and_gives_up_the_bar_first_and_the_seconds_next() {
    let line = |left, lit, width| plain(&[waiting_line(&Waiting { left, lit }, None, width)]).remove(0);
    assert_eq!(line(Some(42), 7, 80), " ◆ Esperando tu respuesta  ·  caduca en 42 s  ━━━━━━━╌╌╌");
    assert_eq!(line(Some(1), 1, 80), " ◆ Esperando tu respuesta  ·  caduca en 1 s  ━╌╌╌╌╌╌╌╌╌");
    assert_eq!(line(Some(42), 7, 56), " ◆ Esperando tu respuesta  ·  caduca en 42 s", "no cell for the whole bar");
    assert_eq!(line(Some(42), 7, 40), " ◆ Esperando tu respuesta");
    assert_eq!(line(None, 0, 80), " ◆ Esperando tu respuesta", "no deadline to count");
}

// ---- Readable in every theme (chat-design-proposals, proposal 1) ------------------------------------------------

/// Every word the conversation draws, whatever says it, is at least 4.5:1 on its own ground in the three themes, and no
/// mark of the chat has an emoji form a console could draw in colours of its own.
#[test]
fn every_word_of_the_chat_is_readable_in_the_three_themes_and_no_mark_has_an_emoji_form() {
    let mut log = Log::default();
    log.push(Entry::User(Sent { text: "una pregunta del usuario".into(), at: Some((14, 32)) }));
    assert!(theme::theme_names().iter().all(|name| theme::contrast_under(name, theme::NEUTRAL, USER_BG) >= 4.5), "the time of the user's turn, which has no letters");
    log.apply(&say("un paso intermedio", false));
    log.apply(&AetherEvent::Tool { tool: "read_file".into(), ok: true, summary: "x".into() });
    log.apply(&AetherEvent::Tool { tool: "git_diff".into(), ok: false, summary: "x".into() });
    log.apply(&AetherEvent::ToolWaiting { tool: "dispatch_mission".into(), summary: "esperando confirmación".into() });
    log.apply(&say("# Uno\n## Dos\nprosa **fuerte** y `código`\n- punto\n1. número\n> cita\n```rust\nlet x = \"a\"; // nota\n```\n### Fuentes consultadas (este turno)\n- src/tui/chat.rs", true));
    log.push(Entry::Done { who: "Claude".into(), project: "voybus".into(), unchanged: None });
    log.push(Entry::Done { who: "Claude".into(), project: "voybus".into(), unchanged: Some("abc1234".into()) });
    log.push(Entry::Paused { who: "Codex".into(), project: "voybus".into(), what: "espera 2 subagentes".into() });
    log.push(Entry::Notice("un aviso".into()));
    log.push(Entry::Error("sin red\nse agotó la espera".into()));
    log.push(Entry::Output { title: "ayuda".into(), body: "líneas".into() });
    log.push(Entry::Choice(chosen(Some("high"), Some("solo-gemini"), "una tarea")));
    log.push_diff("-viejo\n+nuevo\n contexto");
    let mut checked = 0;
    let mut check = |what: &str, lines: &[Line]| {
        for span in lines.iter().flat_map(|line| &line.spans) {
            assert!(!span.content.chars().any(|c| "✔⚠✖❌✅⚡⏳".contains(c)), "{what}: {span:?}");
            if span.content.chars().filter(|c| c.is_alphabetic()).count() < 2 { continue; }
            let (text, on) = (span.style.fg.expect("a colour"), span.style.bg.expect("a ground"));
            for theme in theme::theme_names() {
                let ratio = theme::contrast_under(theme, text, on);
                assert!(ratio >= 4.5, "{what}, {theme}: {:?} is {ratio:.2}:1", span.content);
                checked += 1;
            }
        }
    };
    check("the conversation", &rows(&log, 100, usize::MAX));
    let mut running = Log::default();
    running.follow_turn(true);
    for (tool, ok, acts_on, ms) in [("read_file", true, "src/a.rs", 1_200), ("read_file", true, "src/b.rs", 5), ("search", false, "«x» en aether", 5)] {
        running.complete_tool(tool, ok, Some(acts_on), Some(ms));
    }
    check("the calls of a running turn", &rows(&running, 100, usize::MAX));
    check("the call it is at", &[process::running("git_status", "C:/work/aether", 0, 20, 90)]);
    let now = std::time::Instant::now();
    let launch = [crate::aether::stages::Stage::Worktree("parser".into()), crate::aether::stages::Stage::Terminal("Codex".into())];
    check("the parts of an action", &process::parts(&launch.map(|stage| (stage, now)), 0, 90));
    let mut layers = Log::default();
    layers.apply(&say(&format!("{}Listo.\n## Qué hizo\nGuardó la lista\n## Qué falta\nRevisar la lista", "- punto\n".repeat(details::ANSWER_ROWS)), true));
    check("folded sections", &rows(&layers, 18, usize::MAX));
    layers.details.replies.back_mut().unwrap().keep_reading = true;
    check("expanded sections", &rows(&layers, 18, usize::MAX));
    for danger in [&[][..], &["borra archivos"]] {
        let mut log = Log::default();
        log.apply(&card_with_parts(danger, ""));
        for card in [Card::Ask, Card::Keys, Card::Expired, Card::Closed] {
            log.set_card(card);
            check(&format!("{card:?}"), &rows(&log, 100, usize::MAX));
        }
        log.answer_card(Some(1));
        check("answered", &rows(&log, 100, usize::MAX));
    }
    check("a new chat", &super::welcome::lines(120, 60));
    assert!(checked > 200, "{checked}");
}

// ---- A new chat (`welcome`) -------------------------------------------------------------------------------------

#[test]
fn welcome_constellation_uses_only_spare_columns() {
    for width in 36..120 {
        let lines = welcome::lines(width, 40);
        assert!(lines[0].width() <= width);
        let title = plain(&lines)[0].clone();
        assert_eq!(title.contains('╱'), width >= 2 * MARGIN + INDENT + cells(EMPTY_HINT) + cells(welcome::SKY));
    }
}

#[test]
fn obsidian_applies_the_static_palette_across_the_whole_top_rule() {
    let mut buf = Buffer::empty(Rect::new(0, 0, 32, 10));
    let area = Rect::new(2, 1, 28, 8);
    for x in 0..32 { buf[(x, 1)].set_symbol("─").set_fg(theme::MUTED).set_bg(NIGHT); }
    let outside = buf[(1, 1)].clone();
    buf[(3, 3)].set_fg(STRONG).set_bg(USER_BG);
    finish_chat(&mut buf, area);
    for x in area.x..area.right() {
        assert_eq!(buf[(x, 1)].symbol(), "─");
        assert_eq!(buf[(x, 1)].fg, Color::Rgb(0x85, 0x8b, 0x9c), "column {x}");
        assert_eq!(buf[(x, 1)].bg, Color::Rgb(13, 15, 20));
    }
    assert_eq!(buf[(1, 1)], outside);
    assert_eq!(buf[(3, 3)].bg, Color::Rgb(21, 24, 32));
    assert_eq!(buf[(3, 3)].fg, STRONG);
}

/// 2026-12-01: «hay información referente a las acciones que puede realizar aether que podríamos mostrar al usuario».
#[test]
fn a_new_chat_says_what_aether_can_do_with_examples_and_the_real_commands() {
    let rows = plain(&super::welcome::lines(120, 40));
    let text = rows.join("\n");
    assert!(rows[0].contains("✦ sesión nueva · pulsa i y pregunta por tus agentes"), "{text}");
    assert!(text.contains("antes de actuar te muestro una tarjeta para que confirmes"), "{text}");
    let at = |needle: &str| rows.iter().position(|r| r.contains(needle)).unwrap_or_else(|| panic!("{needle:?} not drawn:\n{text}"));
    for (label, command) in [("Agentes", "/new"), ("Seguimiento", "/tail"), ("Misiones", "/mission"), ("Proyecto", "/project"), ("Esta charla", "/model")] {
        assert!(at(label) < at(command), "{label} before its commands\n{text}");
    }
    assert!(at("Agentes") < at("Seguimiento") && at("Seguimiento") < at("Misiones") && at("Misiones") < at("Proyecto"), "{text}");
    assert!(rows.last().unwrap().contains("/help los lista todos"), "{text}");
    // Every command it names is one the table has.
    for name in super::welcome::named_commands() {
        assert!(crate::tui::commands::find(name).is_some(), "/{name} is not a command");
    }
    // Nothing is drawn past the panel's width.
    assert!(rows.iter().all(|r| r.trim_end().chars().count() <= 120), "{text}");
}

#[test]
fn a_new_chat_in_a_small_panel_keeps_its_quiet_line_and_only_the_sections_that_fit() {
    for (width, height) in [(30, 40), (120, 5)] {
        let rows = plain(&super::welcome::lines(width, height));
        assert_eq!(rows.len(), 1, "{width}x{height}: {rows:?}");
        assert!(rows[0].contains("✦ sesión nueva"), "{rows:?}");
    }
    let full = super::welcome::lines(120, 60).len();
    for height in 8..full {
        let rows = plain(&super::welcome::lines(120, height));
        assert!(rows.len() <= height, "{height}: {} rows", rows.len());
        assert!(rows.len() == 1 || rows.last().unwrap().contains("/help"), "a guide that is drawn ends with how to see the rest: {rows:?}");
    }
    // The examples wrap under their own column in a narrow panel.
    let rows = plain(&super::welcome::lines(60, 60));
    let agents = rows.iter().position(|r| r.contains("Agentes")).unwrap();
    assert!(rows[agents + 1].starts_with(&" ".repeat(1 + 2 + 13)) && rows[agents + 1].trim().starts_with(|c: char| c.is_alphabetic()), "{rows:?}");
}

#[test]
fn a_data_part_keeps_every_space_across_a_wrap() {
    let rows = part_rows(&[ConfirmPart::data("A", "ab   cd")], 6, Style::new(), None);
    let text: String = rows.iter().flatten().map(|s| s.content.to_string()).collect();
    assert!(text.matches(' ').count() >= 3 || text.contains("ab   cd"), "{text:?}");
}

#[test]
fn note_paused_deduplicates_across_interleaved_agents_and_updates_when_wait_changes() {
    let mut log = Log::default();
    log.note_paused("agy", "pruebas-visuales-live", "espera 1 subagente");
    log.note_paused("claude", "riel-izquierdo-cristalino", "espera 4 procesos en segundo plano");
    // Same agy pause repeated after another agent's pause must be suppressed, not stacked.
    log.note_paused("agy", "pruebas-visuales-live", "espera 1 subagente");
    // Changed claude pause replaces its earlier row instead of keeping both.
    log.note_paused("claude", "riel-izquierdo-cristalino", "espera 1 proceso en segundo plano");
    let paused: Vec<(&str, &str, &str)> = log.entries().filter_map(|e| match e {
        Entry::Paused { who, project, what } => Some((who.as_str(), project.as_str(), what.as_str())),
        _ => None,
    }).collect();
    assert_eq!(paused, vec![
        ("agy", "pruebas-visuales-live", "espera 1 subagente"),
        ("claude", "riel-izquierdo-cristalino", "espera 1 proceso en segundo plano"),
    ]);
}

#[test]
fn streamed_layout_keeps_completed_rows_only_once() {
    let mut log = Log::default();
    let mut text = "Résumé **α**.\n\n".repeat(64);
    log.apply(&delta(&text));
    for piece in ["", "界", " again\n\n", "more", "\n\n", "last"] {
        log.apply(&delta(piece));
        text.push_str(piece);
        let mut fresh = Log::default();
        fresh.apply(&delta(&text));
        let expected = drawn(&fresh, 74);
        assert_eq!(drawn(&log, 74), expected);
        assert_eq!(drawn(&log, 74), expected, "a cache hit must not append another cursor");
        let laid = log.laid.borrow();
        let draft = &laid.slots[&laid.draft_key.unwrap()][0].latest;
        assert!(draft.lines.len() < 4, "only the active block belongs in the tail, got {} rows", draft.lines.len());
    }
    log.apply(&say(&text, true));
    let mut closed = Log::default();
    closed.apply(&say(&text, true));
    assert_eq!(drawn(&log, 74), drawn(&closed, 74));
}

#[test]
fn incremental_draft_prefix_cache_matches_fresh_layout_across_blocks_fences_tables_and_footer() {
    let full = concat!(
        "# Resumen\nRevisé **tres archivos** y `chat.rs`.\n\n",
        "```rust\nfn demo() {\n    // blank inside fence\n\n    let x = 1;\n}\n```\n\n",
        "| Col | Val |\n|---|---|\n| a | 1 |\n\n",
        "Último párrafo con **negrita** y `código`.\n\n",
        "### Fuentes consultadas (este turno)\n- local:world\n",
    );
    let mut streamed = Log::default();
    let mut built = String::new();
    for chunk in full.as_bytes().chunks(7) {
        let piece = std::str::from_utf8(chunk);
        if let Ok(piece) = piece {
            streamed.apply(&delta(piece));
            built.push_str(piece);
            let mut fresh = Log::default();
            fresh.apply(&delta(&built));
            assert_eq!(drawn(&streamed, 74).0, drawn(&fresh, 74).0, "diverged at len {}", built.len());
        } else {
            break;
        }
    }
    // Also test char-boundary chunks over the entire UTF-8 string (including multi-byte chars and footer).
    let mut streamed = Log::default();
    let mut built = String::new();
    let mut it = full.chars();
    loop {
        let piece: String = it.by_ref().take(5).collect();
        if piece.is_empty() { break; }
        streamed.apply(&delta(&piece));
        built.push_str(&piece);
        let mut fresh = Log::default();
        fresh.apply(&delta(&built));
        assert_eq!(drawn(&streamed, 74).0, drawn(&fresh, 74).0, "UTF-8 diverged at len {}", built.len());
    }
}

/// A launch as the engine asks for it: the plan with its facts, what the agent is for, the task it is typed and the brief.
fn launch_card(danger: &[&str]) -> AetherEvent {
    use crate::aether::ConfirmPart;
    let long = "La propuesta busca una estética sobria y editorial, con un ancho de lectura cómodo. ".repeat(12);
    AetherEvent::Confirm {
        title: "aether_dispatch_mission".into(),
        what: "TODO-EN-UN-TEXTO".into(),
        danger: danger.iter().map(|d| d.to_string()).collect(),
        parts: vec![
            ConfirmPart::action("Crear un worktree aislado y lanzar Claude Code\nCarpeta: C:\\w\\chat\nRama: aether/chat-1\nBase: commit 1a8fd71 de C:\\r"),
            ConfirmPart::data("Para qué (Claude Code)", "Mejorar el \"chat\""),
            ConfirmPart::prompt("Tarea para Claude Code", "Lee primero el handoff: C:\\h.md"),
            ConfirmPart::document("Instrucciones de la misión", format!("## objective\n\nMejorar el 'chat'\n\n## context\n\n{long}\n\n\n\nÚLTIMA LÍNEA\n\n## constraints\n\n\n\n## acceptance\n\nSe lee  mejor\n\n")),
        ],
        question: String::new(),
        expires_at: 1,
    }
}

/// chat-mejoras S7: folded, the task and the documents a start hands its agent are one row, so the decision and its keys
/// stay in view; open, every line is there as it will be sent, under one row that folds it again.
#[test]
fn a_launch_card_folds_what_it_hands_the_agent_into_one_row_and_opens_it_whole() {
    let mut log = Log::default();
    log.apply(&launch_card(&[]));
    let lines = rows(&log, 90, 200);
    let folded = plain(&lines);
    let all = folded.join("\n");
    assert!(folded[0].contains("◆ Lanzar un agente") && !all.contains("aether_dispatch_mission"), "{all}");
    assert!(all.contains("▸ Lo que recibirá el agente · tarea y 1 documento · ") && all.contains(" líneas · Alt+U"), "{all}");
    // What the agent is for and where it will work stay: they are what is decided.
    assert!(all.contains("Para qué") && all.contains("Carpeta") && all.contains("Rama"), "{all}");
    for gone in ["##", "Condiciones", "Objetivo", "ÚLTIMA LÍNEA", "Contexto", "Lee primero el handoff", "Instrucciones de la misión", "Leer completo"] { assert!(!all.contains(gone), "{gone}: {all}"); }
    assert!(folded.len() < 16, "the decision stays in view: {all}");
    assert!(folded.iter().all(|row| Line::from(row.as_str()).width() <= 90), "{all}");

    let fold = user_fold_spots(&log, 90)[0];
    let painted = &folded[folded.len() - 1 - fold.up];
    assert!(painted.contains("▸ Lo que recibirá el agente"), "a click finds the row: {fold:?}");
    assert_eq!(painted.chars().skip(fold.x).take(1).collect::<String>(), "▸", "{fold:?}");
    assert!(log.toggle_user_fold(fold.index));
    let open = plain(&rows(&log, 90, 200)).join("\n");
    assert!(open.contains("ÚLTIMA LÍNEA") && open.contains("│ Se lee  mejor") && open.contains("Lee primero el handoff: C:\\h.md"), "every line, as it will be sent: {open}");
    assert!(open.contains("Instrucciones de la misión") && open.matches("▾ Plegar · Alt+U").count() == 1 && !open.contains("▸"), "{open}");
    assert_eq!(open.matches("cómodo.").count(), 12, "{open}");
    assert!(open.find("ÚLTIMA LÍNEA").unwrap() < open.find("▾ Plegar").unwrap(), "{open}");
    assert!(log.toggle_user_fold(fold.index));
    assert_eq!(plain(&rows(&log, 90, 200)), folded, "and it closes again");
}

/// chat-mejoras S7: the box of a start chosen in the picker is not drawn over the card that confirms that start, which
/// says the same; alone, after a card or beside any other one, it is.
#[test]
fn the_choice_of_a_start_is_not_drawn_beside_the_card_that_confirms_it() {
    let mut log = Log::default();
    log.push(Entry::Choice(chosen(Some("high"), None, "mejorar el chat")));
    let alone = plain(&rows(&log, 100, 200));
    assert!(alone.iter().any(|row| row.contains("╭ Elección de inicio ")), "{alone:?}");
    log.apply(&launch_card(&[]));
    let both = plain(&rows(&log, 100, 200));
    let all = both.join("\n");
    assert!(!all.contains("Elección de inicio") && !all.contains("Falta confirmar") && !all.contains('╭'), "{all}");
    assert!(both[0].contains("◆ Lanzar un agente"), "no blank row is left where the box was: {all}");
    // Chosen again after a card («cambiar modelo»), it starts with no other card: the box says what was chosen last.
    let mut log = Log::default();
    log.apply(&launch_card(&[]));
    log.push(Entry::Choice(chosen(Some("high"), None, "mejorar el chat")));
    let again = plain(&rows(&log, 100, 200)).join("\n");
    assert!(again.find("◆ Lanzar un agente").unwrap() < again.find("╭ Elección de inicio ").unwrap(), "{again}");
    // A card that starts nothing does not say what the choice says.
    let mut log = Log::default();
    log.push(Entry::Choice(chosen(Some("high"), None, "mejorar el chat")));
    log.apply(&AetherEvent::Confirm { title: "git_commit".into(), what: "Crear un commit".into(), danger: vec![], parts: vec![], question: String::new(), expires_at: 1 });
    assert!(plain(&rows(&log, 100, 200)).iter().any(|row| row.contains("╭ Elección de inicio ")));
}

/// A mission for Gentle Shell as the engine says it: every choice against the recommended one, and where it will work.
fn gentle_launch_card() -> AetherEvent {
    use crate::aether::ConfirmPart;
    AetherEvent::Confirm {
        title: "aether_dispatch_mission".into(), what: "TODO-EN-UN-TEXTO".into(), danger: vec![], question: String::new(), expires_at: 1,
        parts: vec![
            ConfirmPart::action("Crear un worktree aislado y lanzar Gentle Shell\nModelo: antigravity/gemini-4-neon (recomendado: claude-bridge/claude-opus-5-5)\nEsfuerzo: high (recomendado: medium)\nPerfil: opus-sonnet-deepseek (recomendado)\nMotivo: el encargo es de backend riguroso\nRecomendación: perfil opus-sonnet-deepseek: trabajo normal\nCarpeta: C:\\w\\tests\nRama: aether/tests-2cde90\nBase: commit afa93a3 de C:\\r; los cambios sin commitear de tu árbol no entran"),
            ConfirmPart::data("Para qué (Gentle Shell)", "Corregir los tests que fallan"),
            ConfirmPart::prompt("Tarea para Gentle Shell", "Lee primero el handoff: C:\\h.md"),
            ConfirmPart::document("Petición original del usuario", "arregla los tests"),
        ],
    }
}

#[test]
fn a_launch_card_says_who_starts_and_its_facts_as_a_table() {
    let mut log = Log::default();
    log.apply(&gentle_launch_card());
    log.set_card(Card::Keys);
    let lines = rows(&log, 120, 200);
    let text = plain(&lines);
    let at = |needle: &str| text.iter().position(|row| row.contains(needle)).unwrap_or_else(|| panic!("{needle}: {text:#?}"));
    // The cell a text starts at: the bar and the glyphs of a row are one cell each, as many as their characters.
    let cell = |needle: &str| text[at(needle)].split(needle).next().unwrap().chars().count();

    // Who starts, in its own colour.
    let head = at("❀ Crear un worktree aislado y lanzar Gentle Shell");
    let who = style_of(&lines, "Gentle Shell");
    assert!(who.fg == Some(theme::identity_ink("gentle-shell")) && who.add_modifier.contains(Modifier::BOLD), "{who:?}");

    // What it is for comes first and is said once; then what runs, then where.
    let order = [head, at("Para qué "), at("Modelo "), at("Esfuerzo "), at("Perfil "), at("Motivo "), at("Recomendación "), at("Carpeta "), at("Rama "), at("Base "), at("Tarea para Gentle Shell")];
    assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{order:?} {text:#?}");
    assert_eq!(text.iter().filter(|row| row.contains("Para qué")).count(), 1, "{text:#?}");
    assert!(text[at("Carpeta ") - 1].trim_matches(|c| c == ' ' || c == '▌').is_empty(), "a blank row sets the place apart: {text:#?}");

    // The values share a column and the recommendations another one.
    let values = ["Corregir los tests", "antigravity/gemini-4-neon", "alto", "el encargo es", "C:\\w\\tests", "aether/tests-2cde90", "commit afa93a3"].map(cell);
    assert!(values.iter().all(|x| *x == values[0]), "{values:?} {text:#?}");
    let marks = ["recomendado: claude-bridge/claude-opus-5-5", "recomendado: medio", "✓ recomendado"].map(cell);
    assert!(marks.iter().all(|x| *x == marks[0]), "{marks:?} {text:#?}");
    assert!(style_of(&lines, "antigravity/gemini-4-neon").add_modifier.contains(Modifier::BOLD));
    assert_eq!(style_of(&lines, "✓ recomendado").fg, Some(theme::EMERALD));

    // A rule sets what is there to be read apart from what is being decided.
    assert!(text[at("Petición original del usuario")].contains("Petición original del usuario ───"), "{text:#?}");

    // Closed, the card recedes: none of its colours stay.
    log.set_card(Card::Closed);
    let closed = rows(&log, 120, 200);
    assert_eq!(style_of(&closed, "Gentle Shell").fg, Some(theme::NEUTRAL));
    assert_eq!(style_of(&closed, "✓ recomendado").fg, Some(theme::NEUTRAL));
}

#[test]
fn the_facts_of_a_launch_card_keep_every_word_at_any_width() {
    let mut log = Log::default();
    log.apply(&gentle_launch_card());
    for width in 12..140 {
        let text = plain(&rows(&log, width, 999));
        assert!(text.iter().all(|row| Line::from(row.as_str()).width() <= width), "{width}: {text:#?}");
        // Wrapping may cut a word in two and the second column puts blanks between them: only the letters are compared.
        let letters: String = text.iter().flat_map(|row| row.chars()).filter(|c| c.is_alphanumeric()).collect();
        for value in ["antigravitygemini4neon", "claudebridgeclaudeopus55", "elencargoesdebackendriguroso", "aethertests2cde90", "loscambiossincommiteardetuárbolnoentran", "Corregirlostestsquefallan"] {
            assert!(letters.contains(value), "{width} {value}: {text:#?}");
        }
    }
}

#[test]
fn an_action_that_is_only_a_sentence_is_drawn_as_it_comes() {
    // Other cards that start an agent (a resolver) say one long sentence: no mascot, no table, no rule.
    let mut log = Log::default();
    log.apply(&AetherEvent::Confirm { title: "x".into(), what: "y".into(), danger: vec![], question: String::new(), expires_at: 1,
        parts: vec![
            crate::aether::ConfirmPart::action("Agente elegido: Codex. Crear el worktree y lanzar Codex ahí"),
            crate::aether::ConfirmPart::prompt("Tarea para Codex", "Resuelve el merge"),
            crate::aether::ConfirmPart::document("Petición original del usuario", "resuélvelo"),
        ] });
    let text = plain(&rows(&log, 90, 40)).join("\n");
    assert!(text.contains("▌ Agente elegido: Codex. Crear el worktree y lanzar Codex ahí") && !text.contains('⬡') && !text.contains("usuario ─"), "{text}");
}

#[test]
fn a_dangerous_launch_card_never_folds_its_brief_and_a_short_one_has_nothing_to_fold() {
    let mut log = Log::default();
    log.apply(&launch_card(&["borra archivos"]));
    let text = plain(&rows(&log, 90, 200)).join("\n");
    assert!(text.contains("ÚLTIMA LÍNEA") && !text.contains("Leer completo") && user_fold_spots(&log, 90).is_empty(), "{text}");

    let mut log = Log::default();
    log.apply(&AetherEvent::Confirm { title: "x".into(), what: "y".into(), danger: vec![], question: String::new(), expires_at: 1,
        parts: vec![crate::aether::ConfirmPart::document("Petición original del usuario", "haz ▸ Leer completo esto\n## objective\n\n## otra")] });
    let text = plain(&rows(&log, 60, 30)).join("\n");
    assert!(text.contains("haz ▸ Leer completo esto") && text.contains("## otra") && user_fold_spots(&log, 60).is_empty(), "{text}");
}

#[test]
fn a_folded_brief_fits_any_width_and_a_document_without_sections_shows_its_beginning() {
    for width in [12, 20, 33, 48, 140] {
        let mut log = Log::default();
        log.apply(&launch_card(&[]));
        assert!(plain(&rows(&log, width, 400)).iter().all(|row| Line::from(row.as_str()).width() <= width), "{width}");
    }
    let mut log = Log::default();
    let request = (1..=20).map(|n| format!("línea {n}")).collect::<Vec<_>>().join("\n");
    log.apply(&AetherEvent::Confirm { title: "x".into(), what: "y".into(), danger: vec![], question: String::new(), expires_at: 1,
        parts: vec![crate::aether::ConfirmPart::document("Petición original del usuario", request)] });
    let text = plain(&rows(&log, 60, 60)).join("\n");
    assert!(text.contains("│ línea 3") && !text.contains("línea 4") && text.contains("▸ Leer completo (20 líneas)"), "{text}");
}

// ---- The trail of a turn and its sources (chat-mejoras S8) -----------------------------------------------------

/// How long a call took is beside its name, in a column of its own, and what it acted on comes after it: on a wide row
/// the time is no longer at the far edge. A failure says so there too.
#[test]
fn the_time_of_a_call_is_beside_its_name_and_what_it_acted_on_comes_after() {
    let lead = " ".repeat(MARGIN + INDENT);
    let call = Call { glyph: "✓ ", colour: theme::EMERALD, name: "read_file ×3", hint: "src/tui/  chat.rs · theme.rs", said: "", time: "120 ms" };
    for width in [80, 150, 240] {
        let (row, whole) = call.drawn(TRAIL_ON, width);
        assert!(whole);
        assert_eq!(row.to_string(), format!("{lead}├ ✓  read_file ×3{}120 ms   src/tui/  chat.rs · theme.rs", " ".repeat(7)), "the same at {width}");
    }
    // Two times end at the same column, whatever their length and the length of the name.
    let short = Call { name: "git", time: "4,2 s", ..call }.drawn(TRAIL_END, 150).0.to_string();
    let long = call.drawn(TRAIL_END, 150).0.to_string();
    assert_eq!(short.find(" s   ").map(|at| short[..at].chars().count() + 2), long.find(" ms   ").map(|at| long[..at].chars().count() + 3), "{short}\n{long}");
    let failed = Call { glyph: "✕ ", colour: theme::RUBY, name: "git", hint: "push", said: TOOL_FAILED, time: "12 ms" }.drawn(TRAIL_END, 150).0.to_string();
    assert_eq!(failed, format!("{lead}╰ ✕  git {}falló · 12 ms   push", " ".repeat(14)));
    // Narrow, nothing is aligned and no row is wider than its room; the argument goes first.
    let narrow = call.drawn(TRAIL_ON, 40);
    assert!(narrow.0.width() <= MARGIN + INDENT + 40 && !narrow.1 && narrow.0.to_string().contains("read_file ×3  120 ms   "), "{}", narrow.0);
    assert!(call.drawn(TRAIL_ON, 24).0.to_string().trim_end().ends_with("120 ms"));
}

/// A row that stands for several calls says what each acted on, the folder they share once; a call with nothing to tell
/// it by is counted and timed, and gets no `#n` label.
#[test]
fn several_calls_of_a_tool_say_the_folder_they_share_once_and_no_step_labels() {
    assert_eq!(acted_on_together("Argumento: src/tui/chat.rs (40 ms) · src/tui/theme.rs (30 ms) · src/keys.rs (1,2 s)"), "src/  tui/chat.rs · tui/theme.rs · keys.rs");
    assert_eq!(acted_on_together("Argumento: C:\\w\\a.rs (4 ms) · C:\\w\\b.rs"), "C:\\w\\  a.rs · b.rs");
    assert_eq!(acted_on_together("Argumento: git status (4 ms) · git log (1 min 05 s)"), "git status · git log", "no folder, nothing in common to say");
    assert_eq!(acted_on_together("Argumento: mañana/a (4 ms) · mañana/á (4 ms)"), "mañana/  a · á");
    assert_eq!(shared_folder(&["a/b.rs"]), "");
    let mut log = Log::default();
    log.complete_tool("search", true, None, Some(5));
    log.complete_tool("search", true, None, Some(7));
    log.complete_tool("search", true, None, None);
    assert!(matches!(log.entries().last(), Some(Entry::Tool { times: 3, summary, detail, duration_ms: None, .. }) if summary.is_empty() && detail.is_empty()), "{:?}", log.entries().last());
    // With something to tell them by, the row keeps every one and the time of all of them.
    let mut log = Log::default();
    for (file, ms) in [("src/tui/chat.rs", 40), ("src/tui/theme.rs", 30)] { log.complete_tool("read_file", true, Some(file), Some(ms)); }
    let Some(Entry::Tool { times: 2, detail, duration_ms: Some(70), .. }) = log.entries().last() else { panic!("{:?}", log.entries().last()) };
    assert_eq!(acted_on_together(detail), "src/tui/  chat.rs · theme.rs");
}

/// The sources of a turn are a row a kind: how many and what each read, «disponible» said of none; any other state stays
/// beside what it is of, and what is not a source keeps a row of its own. What is not the engine's list stays as it came.
#[test]
fn the_sources_of_a_turn_are_a_row_a_kind() {
    let lead = " ".repeat(MARGIN + INDENT);
    let list = "- Git (disponible): log\n- Archivo (parcial): chat.rs\n- Git (disponible): status\n- Historial de sesión (proyecto blog, disponible): 3 turnos\n- Límite: parte de los resultados quedó fuera.";
    let grouped = details::by_kind(&markdown(list, 100, Paper::CHAT), 100).expect("the engine's own list");
    let row = |kind: &str, count: usize, read: &str| format!("{lead}{kind:<37}{count:>2}   {read}");
    assert_eq!(plain(&grouped), [
        row("Git", 2, "log · status"),
        row("Archivo", 1, "chat.rs (parcial)"),
        row("Historial de sesión (proyecto blog)", 1, "3 turnos"),
        format!("{lead}• Límite: parte de los resultados quedó fuera."),
    ]);
    // What a kind read wraps under itself, and no row is wider than the room.
    let many = (0..12).map(|n| format!("- Archivo (disponible): chat/fichero-{n}.rs")).collect::<Vec<_>>().join("\n");
    let rows = details::by_kind(&markdown(&many, 70, Paper::CHAT), 70).unwrap();
    assert!(rows.len() < 12 && rows.iter().all(|row| row.width() <= MARGIN + 70), "{:?}", plain(&rows));
    assert!(plain(&rows)[0].starts_with(&format!("{lead}Archivo  12   chat/fichero-0.rs · ")) && plain(&rows)[1].starts_with(&" ".repeat(MARGIN + INDENT + 14)), "{:?}", plain(&rows));
    assert_eq!(plain(&rows).join(" ").matches("fichero-").count(), 12);
    // Too narrow for two columns: what was read goes under its kind.
    let narrow = details::by_kind(&markdown(list, 30, Paper::CHAT), 30).unwrap();
    assert!(narrow.iter().all(|row| row.width() <= MARGIN + 30), "{:?}", plain(&narrow));
    assert_eq!(plain(&narrow)[..2], [format!("{lead}Git  2"), format!("{lead}  log · status")]);
    for other in ["texto suelto", "- uno\n- dos", "antes\n- Git (disponible): log"] {
        assert!(details::by_kind(&markdown(other, 100, Paper::CHAT), 100).is_none(), "{other}");
    }
}

#[test]
fn a_call_that_waits_is_named_in_the_words_of_the_user() {
    for (tool, hint, said) in [
        ("start_agent", "C:\\Trabajo\\tienda", "nuevo agente en tienda"), ("dispatch_mission", "/home/ana/tienda/", "nuevo agente en tienda"),
        ("start_agent", "", "nuevo agente"), ("run_command", "C:/x/tienda", "comprobación en tienda"), ("git", "C:/x/tienda", "tienda"), ("message_agent", "t-7", "t-7"), ("otra", "", ""),
    ] { assert_eq!(awaited(tool, hint), said, "{tool} {hint}"); }
}

#[test]
fn what_is_remembered_is_said_only_once_something_was_left_out() {
    use crate::aether::history_window::{turn_key, Window};
    let mut log = Log::from_history(&[turn("user", "uno"), turn("aether", "primera"), turn("user", "dos")]);
    let facts = vec!["repo: tienda".to_owned()];
    log.show_window(Window { turns: vec![turn_key(true, "uno"), turn_key(false, "primera")], facts: facts.clone() });
    assert!(!plain(&rows(&log, 80, 40)).join("\n").contains("repo: tienda"));
    log.show_window(Window { turns: vec![], facts });
    assert!(plain(&rows(&log, 80, 40)).join("\n").contains("repo: tienda"));
}

#[test]
fn the_output_of_a_check_shows_what_happened_and_never_a_stack() {
    let body = "> tienda@0.3.0 test\n✔ aplica el cupón (9.9ms)\n✖ envío gratis (15.1ms)\nℹ tests 3\nℹ suites 0\nℹ pass 2\nℹ fail 1\nℹ duration_ms 875.3\n3990 !== 0\n    at Test.run (node:internal/test_runner/test:1106:25)\n";
    let mut log = Log::default();
    log.push_check("npm test", body, false);
    let shown = plain(&rows(&log, 80, 40)).join("\n");
    for said in ["npm test", "✖ envío gratis", "ℹ pass 2", "ℹ fail 1", "3990 !== 0", "… 4 líneas de detalle más"] { assert!(shown.contains(said), "{said}: {shown}"); }
    for noise in ["test_runner", "suites", "duration_ms", "tienda@"] { assert!(!shown.contains(noise), "{noise}: {shown}"); }
    log.push_check("npm test", &(0..40).map(|i| format!("línea {i}")).collect::<Vec<_>>().join("\n"), false);
    assert!(plain(&rows(&log, 80, 80)).join("\n").contains("… 28 líneas de detalle más"));
}

#[test]
fn a_diff_the_user_just_accepted_on_its_card_is_not_drawn_again() {
    let diff = "--- a/x.js\n+++ b/x.js\n-viejo\n+nuevo";
    let shown = |log: &Log| plain(&rows(log, 80, 60)).join("\n").matches("+nuevo").count();
    let mut log = Log::default();
    log.apply(&AetherEvent::Confirm { title: "aether_edit".into(), what: "editar x.js".into(), danger: vec![], parts: vec![ConfirmPart::action("editar x.js"), ConfirmPart::data("Diff de x.js", diff)], question: "¿Lo hago?".into(), expires_at: 0 });
    log.push_diff(diff);
    assert_eq!(shown(&log), 1);
    log.push_diff("--- a/y.js\n+++ b/y.js\n-viejo\n+nuevo");
    assert_eq!(shown(&log), 2, "one that nobody was shown is drawn");
}

#[test]
fn push_background_shifts_details_indices_and_aligns_reply_expansions() {
    let mut log = Log::default();
    log.push(Entry::User("pregunta".into()));
    log.apply(&say("primera respuesta", true));
    log.details.answer_meta.insert(1, details::AnswerMeta { model: Some("gpt-5".into()), ..Default::default() });
    log.apply(&AetherEvent::Confirm {
        title: "aether_dispatch_mission".into(),
        what: "lanzar en nube".into(),
        danger: vec![],
        parts: vec![],
        question: "¿Lo hago?".into(),
        expires_at: 1,
    });
    log.details.picked = Some(2);
    log.details.user_expanded.insert(2);

    log.push_background_say("aviso en segundo plano");

    assert_eq!(log.entries().count(), 4);
    assert!(matches!(log.entries().nth(2), Some(Entry::Aether { text, is_final: true }) if text == "aviso en segundo plano"));
    assert!(matches!(log.entries().nth(3), Some(Entry::Confirm { .. })));
    assert_eq!(log.details.answer_meta.get(&1).and_then(|m| m.model.as_deref()), Some("gpt-5"));
    assert_eq!(log.details.picked, Some(3));
    assert!(log.details.user_expanded.contains(&3) && !log.details.user_expanded.contains(&2));
    assert_eq!(log.details.replies.len(), 2);

    // Also preserves shifted indices while a streaming draft sits at the back.
    let mut streaming = Log::default();
    streaming.push(Entry::User("hola".into()));
    streaming.apply(&AetherEvent::SayDelta { text: "borrador".into() });
    streaming.details.picked = Some(1);
    streaming.push_background_say("nota de la nube");
    assert_eq!(streaming.details.picked, Some(2));
    assert!(matches!(streaming.entries().nth(1), Some(Entry::Aether { text, is_final: true }) if text == "nota de la nube"));
    assert!(matches!(streaming.entries().nth(2), Some(Entry::Aether { text, is_final: false }) if text == "borrador"));
    assert_eq!(streaming.details.replies.len(), 1);
}

#[test]
fn recipient_rows_handles_multibyte_and_wide_glyphs_at_narrow_widths_without_panicking() {
    let line = "✦ agente · 🚀órbita 日本 (t-9999)";
    for room in 1..=40 {
        let rows = recipient_rows(line, room, base());
        assert!(!rows.is_empty(), "room={room}");
        let joined: String = rows.iter().flat_map(|spans| spans.iter().map(|s| s.content.as_ref())).collect();
        assert!(joined.contains("│ "), "room={room}: {joined}");
    }
}
