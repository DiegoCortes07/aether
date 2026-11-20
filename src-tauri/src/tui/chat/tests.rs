use super::*;
use crate::persistence::AetherTurn;

#[test]
fn the_chat_header_says_the_state_alone_and_the_engram_reading_sits_in_the_telemetry_bar() {
    let panel = Panel::unavailable("sin backend");
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 32)).unwrap();
    terminal.draw(|frame| render(frame, frame.area(), &panel)).unwrap();
    let screen: String = terminal.backend().buffer().content.iter().map(|c| c.symbol()).collect();
    assert!(screen.contains(" en reposo ") && !screen.contains('○') && !screen.contains("Engram") && !screen.contains("7437"), "{screen}");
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
        Entry::Confirm { title: "memory_save".into(), what, danger: vec![], parts: vec![] },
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
        Entry::Confirm { title: "other".into(), what: last::sanitize(&text), danger: vec![], parts: vec![] },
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
            Entry::Tool { tool: "session_list".into(), ok: true },
            Entry::Tool { tool: "read_file".into(), ok: false },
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
        log.push(Entry::User(format!("m{i}")));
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
    // S26: «prefijo `❯ tú`» and a lavender marker on the answers.
    let chevron = lines[0].spans.iter().find(|s| s.content.contains('❯')).unwrap();
    assert_eq!((chevron.style.fg, chevron.style.bg), (Some(theme::CYAN), Some(USER_BG)));
    let user = lines[0].spans.iter().find(|s| s.content.contains("tú")).unwrap();
    assert!(user.style.add_modifier.contains(Modifier::BOLD) && user.style.bg == Some(USER_BG));
    let aether = lines.iter().flat_map(|l| &l.spans).find(|s| s.content.contains('✧')).unwrap();
    assert_eq!(aether.content, "✧ ");
    assert_eq!(aether.style.fg, Some(LAVENDER));
    assert!(aether.style.add_modifier.contains(Modifier::BOLD));
    // S25: the name is the panel title alone, so the answers carry the mark and never the word.
    assert!(!text.iter().any(|l| l.contains("AETHER")), "{text:?}");
}

#[test]
fn reliability_user_history_retains_multiline_indentation_and_wraps_long_words() {
    let log = Log::from_history(&[turn("user", "steps:\n  check   output\n\n  abcdefghijklmnopqrstuvwxyz\ndone")]);
    let lines = rows(&log, 22, 16);
    let text = plain(&lines);
    assert!(text.iter().any(|l| l.starts_with("      check   output")), "{text:?}");
    assert!(text.iter().all(|l| cells(l) <= 22), "{text:?}");
    assert!(text.iter().any(|l| l.trim() == "done"), "{text:?}");
    assert!(lines.iter().skip(1).flat_map(|l| &l.spans).any(|span| span.content.contains("check") && span.style.fg == Some(TEXT) && span.style.bg == Some(USER_BG)));
}

#[test]
fn intermediate_steps_are_dim_and_a_tool_is_a_quiet_chip_that_only_says_more_when_it_failed() {
    let mut log = Log::default();
    log.apply(&say("pensando en voz alta", false));
    log.apply(&AetherEvent::Tool { tool: "session_list".into(), ok: true, summary: "largo".into() });
    log.apply(&AetherEvent::Tool { tool: "read_file".into(), ok: false, summary: "largo".into() });
    let lines = rows(&log, 60, 10);
    // A step on the way is quiet: a lavender mark without the speaker label, its words muted.
    assert_eq!(plain(&lines)[0], " ✧ pensando en voz alta");
    let words = lines[0].spans.iter().find(|s| s.content.contains("pensando")).unwrap();
    assert_eq!(words.style.fg, Some(MUTED));
    // tui-constelacion S6: a tool is a quiet chip, its name in neutral text on the pill colour, with no glyph of its own.
    // One that went well says nothing more; a failed one is followed by «falló» in ruby. The event carries no duration.
    let text = plain(&lines);
    assert_eq!(text[1..], ["    session_list ", "    read_file  falló"], "tools hug the entry before them");
    assert!(!text.iter().any(|l| l.contains('⚙') || l.contains('·') || l.contains("OK") || l.contains("ERROR")), "{text:?}");
    for (row, name) in [(1, " session_list "), (2, " read_file ")] {
        let chip = &lines[row].spans[2];
        assert_eq!((chip.content.as_ref(), chip.style.fg, chip.style.bg), (name, Some(theme::NEUTRAL), Some(theme::PILL_BG)));
        assert!(!chip.style.add_modifier.contains(Modifier::BOLD), "quiet: {chip:?}");
    }
    assert_eq!(lines[1].spans.len(), 3, "the margin, the indent and the chip: {:?}", lines[1]);
    let failed = lines[2].spans.last().unwrap();
    assert_eq!((failed.content.as_ref(), failed.style.fg, failed.style.bg), ("falló", Some(theme::RUBY), Some(NIGHT)));
}

#[test]
fn a_tool_name_too_long_for_the_row_is_cut_and_a_failed_one_still_says_so() {
    for ok in [true, false] {
        let mut log = Log::default();
        log.apply(&AetherEvent::Tool { tool: "una herramienta con un nombre larguísimo de verdad".into(), ok, summary: String::new() });
        let text = plain(&rows(&log, 30, 5));
        assert_eq!(text.len(), 1);
        assert!(text[0].starts_with("    una herramienta") && Line::from(text[0].as_str()).width() <= 29, "cut inside the right margin: {text:?}");
        assert_eq!(text[0].ends_with("  falló"), !ok, "{text:?}");
    }
}

#[test]
fn the_newest_entries_stay_at_the_bottom_when_the_panel_is_short() {
    let log = Log::from_history(&(0..30).map(|i| turn("user", &format!("mensaje {i}"))).collect::<Vec<_>>());
    let text = plain(&rows(&log, 40, 5));
    assert_eq!(text.len(), 5);
    assert!(text[4].contains("mensaje 29") && text[1].contains("mensaje 28"), "{text:?}");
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
    assert_eq!(text[0].trim(), "✕ sin red");
    assert!(lines[0].spans.iter().any(|s| s.style.fg == Some(theme::RUBY) && s.content.contains("sin red")));
    assert_eq!(text[2].trim(), assistant::UNAVAILABLE);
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
    assert_eq!(text.iter().filter(|l| l.trim().is_empty()).count(), 1, "one blank line between the two turns: {text:?}");
    assert!(text.iter().any(|l| l.trim() == "❯ tú"), "the user label sits on its own row: {text:?}");
    // The answer: the mark heads the first row and the body hangs under the words («sangría de lectura cuidada»).
    let first = text.iter().position(|l| l.trim_start().starts_with('✧')).expect("mark");
    assert!(text[first].starts_with(" ✧ una respuesta"), "{text:?}");
    assert!(text[first + 1].starts_with("   ") && !text[first + 1].starts_with("    "), "every body row has the same indent: {text:?}");
    for l in &lines {
        for s in &l.spans {
            assert!(s.style.fg.is_some(), "every span has an explicit colour: {s:?}");
        }
    }
    // The user's turn is a block on a slightly lighter background that spans the row, its words under the name.
    let block: Vec<&Line> = lines.iter().take_while(|l| l.spans.iter().any(|s| s.style.bg == Some(USER_BG))).collect();
    assert_eq!(block.len(), 2);
    assert_eq!(plain(&[block[1].clone()])[0].trim_end(), "    una pregunta");
    for row in block {
        assert_eq!(row.width(), 29, "margin plus the block, to the right margin");
        assert!(row.spans.iter().skip(1).all(|s| s.style.bg == Some(USER_BG)), "no cut in the block: {row:?}");
    }
}

// ---------- S26: the body of an answer ----------

fn answer(text: &str, width: usize) -> Vec<Line<'static>> {
    rows(&Log::from_history(&[turn("aether", text)]), width, 60)
}

#[test]
fn a_fenced_code_block_is_a_darker_slot_that_keeps_its_lines() {
    let lines = answer("antes\n```rust\nfn main() {\n    let x = 1;\n}\n```\ndespués", 40);
    let text = plain(&lines);
    assert_eq!(text[0], " ✧ antes");
    assert!(!text.iter().any(|l| l.contains("```")), "the fences are never drawn: {text:?}");
    let code: Vec<usize> = (0..lines.len()).filter(|i| lines[*i].spans.iter().any(|s| s.style.bg == Some(CODE_BG))).collect();
    assert_eq!(code, [1, 2, 3, 4], "the language row and the three code lines");
    assert_eq!(text[1].trim(), "▎ rust");
    assert_eq!(text[2].trim_end(), "   ▎ fn main() {");
    assert_eq!(text[3].trim_end(), "   ▎     let x = 1;", "indentation is kept, the line is not re-flowed");
    assert_eq!(text[4].trim_end(), "   ▎ }");
    // The slot spans the row to the right margin, whatever the length of the line.
    assert!(code.iter().all(|i| lines[*i].width() == 39), "{text:?}");
    assert_eq!(lines[2].spans.last().unwrap().style.fg, Some(CODE));
    assert_eq!(text[5], "   después");
    assert!(lines[5].spans.iter().all(|s| s.style.bg == Some(NIGHT)));
}

#[test]
fn a_long_code_line_is_cut_into_rows_inside_the_slot() {
    let lines = answer(&format!("```\n{}\n```", "x".repeat(50)), 30);
    let text = plain(&lines);
    assert!(text.len() > 1 && text[0].starts_with(" ✧ ▎ x"), "the mark heads the first row even when it is code: {text:?}");
    assert!(text.iter().all(|l| Line::from(l.as_str()).width() <= 30), "{text:?}");
    assert_eq!(text.iter().map(|l| l.matches('x').count()).sum::<usize>(), 50, "nothing is lost: {text:?}");
}

#[test]
fn inline_bold_and_code_lose_their_marks_and_a_lone_mark_is_left_alone() {
    let lines = answer("usa **negrita** y `codigo` aquí", 60);
    assert_eq!(plain(&lines)[0], " ✧ usa negrita y codigo aquí");
    let span = |needle: &str| lines[0].spans.iter().find(|s| s.content == needle).unwrap_or_else(|| panic!("{needle} in {:?}", lines[0])).style;
    // What the model stresses is bold gold; code is a cyan chip; the prose around them keeps the plain text colour.
    assert!(span("negrita").add_modifier.contains(Modifier::BOLD) && span("negrita").fg == Some(STRONG));
    assert_eq!((span("codigo").fg, span("codigo").bg), (Some(INLINE_CODE), Some(CHIP_BG)));
    assert!(!span(" y ").add_modifier.contains(Modifier::BOLD) && span(" y ").fg == Some(TEXT));
    // A lone mark is text: it never restyles the rest of the answer.
    let lone = answer("2 ** 3 son 8 y un ` suelto", 60);
    assert_eq!(plain(&lone)[0], " ✧ 2 ** 3 son 8 y un ` suelto");
    assert!(lone[0].spans.iter().filter(|s| !s.content.contains('✧')).all(|s| !s.style.add_modifier.contains(Modifier::BOLD) && s.style.bg == Some(NIGHT)));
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
    assert_eq!(text[0], " ✧ Resumen de hoy", "the bold marks of a heading go, its words stay");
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
    assert_eq!(plain(&lines), [" ✧ Uno", "   Dos", "   Tres", "   Cuatro"]);
    let style = |row: usize| lines[row].spans.last().unwrap().style;
    assert_eq!([0, 1, 2, 3].map(|row| style(row).fg), [Some(LAVENDER), Some(theme::CYAN), Some(theme::EMERALD), Some(theme::EMERALD)]);
    assert!((0..4).all(|row| style(row).add_modifier.contains(Modifier::BOLD)));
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
    assert!(text[0].starts_with(" ✧ 1. uno bastante"), "{text:?}");
    assert!(text[1].starts_with("      ") && !text[1].starts_with("       "), "the wrapped row hangs under the words: {text:?}");
    assert_eq!(text[text.len() - 2..], ["   2. dos", "   10) diez"]);
    let number = lines[0].spans.iter().find(|s| s.content == "1. ").expect("the number is its own span").style;
    assert!(number.fg == Some(theme::CYAN) && number.add_modifier.contains(Modifier::BOLD));
    // A year or a decimal that starts a sentence is prose, not a list.
    assert_eq!(plain(&answer("2026 fue un buen año\n3.5 de media", 40)), [" ✧ 2026 fue un buen año", "   3.5 de media"]);
}

#[test]
fn a_quote_sits_behind_a_bar_in_italics_and_a_rule_is_a_faint_line() {
    let lines = answer("> una cita\n---\nfin", 30);
    let text = plain(&lines);
    assert_eq!(text[0], " ✧ ▎ una cita");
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
    let lines = answer(&format!("antes\n```rust\n{source}\nlet n = 42;\nlet url = \"https://a.b//c\";\n```"), 60);
    let fg = |row: usize, needle: &str| lines[row].spans.iter().find(|s| s.content == needle).unwrap_or_else(|| panic!("{needle} in {:?}", lines[row])).style.fg;
    assert_eq!(plain(&lines)[2].trim_end(), format!("   ▎ {source}"), "colour never changes the text");
    assert_eq!(fg(2, "let"), Some(LAVENDER));
    assert_eq!(fg(2, "// nota 7"), Some(MUTED), "the comment runs to the end of the line");
    assert!(fg(2, "\"hola\"").is_some_and(|c| c != CODE && c != MUTED), "a string has its own colour");
    assert!(fg(3, "42").is_some_and(|c| c != CODE && c != fg(2, "\"hola\"").unwrap()), "a number has its own colour");
    assert_eq!(fg(4, "\"https://a.b//c\""), fg(2, "\"hola\""), "a `//` inside a string is not a comment");
    for row in 2..5 {
        assert!(lines[row].spans.iter().skip(2).all(|s| s.style.bg == Some(CODE_BG)), "every colour stays inside the slot: {:?}", lines[row]);
        assert_eq!(lines[row].width(), 59);
    }
    // Without a language the block may be plain output: its words are never painted as keywords.
    let output = answer("antes\n```\nif x in y for 3\n```", 60);
    assert!(output[1].spans.iter().all(|s| s.style.fg != Some(LAVENDER)), "{:?}", output[1]);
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
    for row in &lines[1..] {
        let bar = &row.spans[1];
        assert_eq!((bar.content.as_ref(), bar.style.fg, bar.style.bg), ("▌ ", Some(theme::RUBY), Some(fill)), "{row:?}");
        assert_eq!(row.width(), 49, "the banner spans the row");
        assert!(row.spans[2..].iter().all(|s| s.style.bg == Some(fill) || s.content == MAX_PHRASE), "one fill behind the whole row: {row:?}");
    }
    // Every word stays, in its colour: the title, what will be done, why it is dangerous and how to answer.
    let words: Vec<&str> = text[1..].iter().map(|l| l.trim()).collect();
    assert_eq!(words, ["▌ ⚠ Borrar", "▌ Borrar todo", "▌ peligro: borra archivos", "▌ escribe exactamente AUTORIZO PELIGRO o «no»"]);
    let style = |row: usize| lines[row].spans[2].style;
    assert!(style(1).fg == Some(theme::RUBY) && style(1).add_modifier.contains(Modifier::BOLD));
    assert!(style(2).fg == Some(TEXT) && !style(2).add_modifier.contains(Modifier::BOLD));
    assert!(style(3).fg == Some(theme::RUBY) && style(3).add_modifier.contains(Modifier::BOLD));
    assert!(style(4).fg == Some(TEXT) && style(4).add_modifier.contains(Modifier::BOLD));
    let phrase = lines.iter().flat_map(|l| &l.spans).find(|s| s.content == MAX_PHRASE).expect("the phrase is one span");
    assert_eq!((phrase.style.fg, phrase.style.bg), (Some(NIGHT), Some(theme::RUBY)));
    // An ordinary question: amber bar, no hazard rules, no phrase.
    let lines = confirm(vec![]);
    let text = plain(&lines);
    assert!(!text.iter().any(|l| l.contains(HAZARD)), "{text:?}");
    assert!(lines.iter().all(|l| l.spans[1].style.fg == Some(theme::AMBER)));
    assert!(lines[0].spans.iter().any(|s| s.content == "⚠ Borrar" && s.style.fg == Some(theme::AMBER)));
}

#[test]
fn a_long_word_wraps_inside_the_width() {
    let log = Log::from_history(&[turn("aether", &"x".repeat(100))]);
    let text = plain(&rows(&log, 20, 20));
    assert!(text.iter().all(|l| Line::from(l.as_str()).width() <= 20) && text.len() >= 5, "{text:?}");
}

// ---------- the same look on another panel's background (detail windows, S5) ----------

#[test]
fn the_markdown_look_is_drawn_flush_on_another_ground_and_only_code_keeps_its_own_colour() {
    let ground = theme::CANVAS;
    let lines = markdown("# Título\n- **uno** con `código`\n\n```rust\nlet x = 1;\n```\n> cita", 30, Paper::flush(ground));
    let text = plain(&lines);
    assert_eq!(text[0], "Título", "no margin and no indent: {text:?}");
    assert_eq!(text[1], "• uno con código");
    assert_eq!(text[2], "", "a blank line stays a blank row");
    assert_eq!((text[3].trim_end(), text[4].trim_end()), ("▎ rust", "▎ let x = 1;"), "the slot starts at the first column");
    assert_eq!(text[5], "▎ cita");
    assert!(lines[3].width() == 30 && lines[4].width() == 30, "the slot spans the width it was given: {text:?}");
    assert!(lines.iter().all(|l| l.width() <= 30), "{text:?}");
    let spans = || lines.iter().flat_map(|l| l.spans.iter());
    assert!(spans().all(|s| [Some(ground), Some(CODE_BG), Some(CHIP_BG)].contains(&s.style.bg)), "ground, slot or chip, nothing else");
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
        let styled = answer(&text, width);
        assert!((1..=4).contains(&accent_count(&styled)), "a few letters, not whole words: {}", accent_count(&styled));
        assert_eq!(styled, answer(&text, width), "redrawing does not sparkle randomly");
        let original = markdown(&text, width - 2, Paper::CHAT);
        let mut unmarked = styled.clone();
        unmarked[0].spans[1] = Span::styled("  ", base());
        assert_eq!(plain(&unmarked), plain(&original));
        assert!(styled.iter().all(|l| l.width() <= width));
        let footer = styled.iter().position(|l| plain(&[l.clone()])[0].contains("Fuentes consultadas")).unwrap();
        assert_eq!(accent_count(&styled[footer..]), 0, "source identifiers stay literal");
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
fn completed_answer_after_tool_activity_has_a_clear_synthesis_boundary() {
    let mut log = Log::default();
    log.apply(&say("Voy a contrastar el contexto disponible.", false));
    log.apply(&AetherEvent::Tool { tool: "memory_search".into(), ok: true, summary: String::new() });
    log.apply(&AetherEvent::Tool { tool: "memory_observation".into(), ok: true, summary: String::new() });
    log.apply(&say("## Resultado\n- Memoria contrastada.\n\n### Fuentes consultadas (este turno)\n- Engram: observation_481", true));
    for width in [100, 42] {
        let lines = rows(&log, width, 60);
        let text = plain(&lines).join("\n");
        assert!(text.contains("Respuesta"), "{text}");
        assert!(text.contains("memory_search") && text.contains("memory_observation") && text.contains("Fuentes consultadas"));
        let label = lines.iter().flat_map(|l| &l.spans).find(|s| s.content.contains("Respuesta")).unwrap();
        assert!(label.style.add_modifier.contains(Modifier::BOLD));
        assert!(lines.iter().all(|l| l.width() <= width));
    }
}

#[test]
fn a_long_message_of_the_users_keeps_its_beginning_and_says_how_much_more_it_had() {
    // fix-paste-and-terminal-keys: a long pasted message showed only its end, as if its start had been lost.
    let mut log = Log::default();
    log.push(Entry::User(format!("INICIO{}", "x".repeat(last::MAX_CHARS + 494))));
    let Some(Entry::User(kept)) = log.entries().next() else { panic!("no user entry") };
    assert!(kept.starts_with("INICIOxxx"), "{}", &kept[..20]);
    assert!(kept.ends_with("\n… +500 caracteres más"), "{}", &kept[kept.len() - 40..]);
    // AETHER's own long text still keeps its end (the newest words).
    log.apply(&say(&format!("{}FIN", "y".repeat(last::MAX_CHARS + 10)), false));
    assert!(matches!(log.entries().last(), Some(Entry::Aether { text, .. }) if text.ends_with("FIN")));
}
