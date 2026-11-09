use super::*;
use crate::persistence::AetherTurn;
use ratatui::style::Color;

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
        AetherEvent::Tool { tool: "list_sessions".into(), ok: true, summary: "x".into() },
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
            Entry::Tool { tool: "list_sessions".into(), ok: true },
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
fn labels_are_coloured_and_text_wraps_under_its_label() {
    let log = Log::from_history(&[turn("user", "una pregunta bastante larga para envolver"), turn("aether", "respuesta")]);
    let lines = rows(&log, 24, 20);
    let text = plain(&lines);
    assert!(text[0].starts_with("tú › una pregunta"), "{text:?}");
    assert!(text[1].starts_with("     "), "continuation indented under the text: {text:?}");
    assert!(text.iter().all(|l| Line::from(l.as_str()).width() <= 24), "{text:?}");
    let user = &lines[0].spans[0];
    assert_eq!((user.content.as_ref(), user.style.fg), ("tú › ", Some(Color::Cyan)));
    let aether = &lines.last().unwrap().spans[0];
    assert_eq!(aether.content.as_ref(), "✧ AETHER › ");
    assert_eq!(aether.style.fg, Some(LAVENDER));
    assert!(aether.style.add_modifier.contains(Modifier::BOLD));
}

#[test]
fn intermediate_steps_are_dim_and_tools_are_one_compact_line() {
    let mut log = Log::default();
    log.apply(&say("pensando en voz alta", false));
    log.apply(&AetherEvent::Tool { tool: "list_sessions".into(), ok: true, summary: "largo".into() });
    log.apply(&AetherEvent::Tool { tool: "read_file".into(), ok: false, summary: "largo".into() });
    let lines = rows(&log, 60, 10);
    assert!(lines[0].spans.iter().all(|s| s.style.add_modifier.contains(Modifier::DIM)));
    assert_eq!(plain(&lines)[1..], ["⚙ list_sessions · ok", "⚙ read_file · error"]);
}

#[test]
fn the_newest_entries_stay_at_the_bottom_when_the_panel_is_short() {
    let log = Log::from_history(&(0..30).map(|i| turn("user", &format!("mensaje {i}"))).collect::<Vec<_>>());
    let text = plain(&rows(&log, 40, 5));
    assert_eq!(text.len(), 5);
    assert_eq!(text[4], "tú › mensaje 29");
    assert_eq!(text[0], "tú › mensaje 25");
}

#[test]
fn a_confirmation_is_highlighted_and_says_how_to_answer_it() {
    let mut log = Log::default();
    log.apply(&AetherEvent::Confirm { title: "Crear repo".into(), what: "Crear el repo demo".into(), danger: vec![], expires_at: 1 });
    let lines = rows(&log, 70, 10);
    let text = plain(&lines).join("\n");
    assert!(text.contains("Crear repo") && text.contains("Crear el repo demo"), "{text}");
    assert!(text.contains("«sí»") && text.contains("«no»") && !text.contains("AUTORIZO PELIGRO"), "{text}");
    assert!(lines.iter().all(|l| l.spans.iter().all(|s| s.style.bg.is_some())), "every row of the question is highlighted");

    let mut log = Log::default();
    log.apply(&AetherEvent::Confirm { title: "Borrar".into(), what: "Borrar todo".into(), danger: vec!["borra archivos".into()], expires_at: 1 });
    let text = plain(&rows(&log, 70, 10)).join("\n");
    assert!(text.contains("borra archivos") && text.contains("AUTORIZO PELIGRO"), "{text}");
}

#[test]
fn errors_and_notices_read_plainly() {
    let mut log = Log::default();
    log.push(Entry::Error("sin red".into()));
    log.push(Entry::Notice(assistant::UNAVAILABLE.into()));
    let lines = rows(&log, 200, 5);
    let text = plain(&lines);
    assert_eq!(text[0], "✕ sin red");
    assert_eq!(lines[0].style.fg, Some(Color::Red));
    assert_eq!(text[1], assistant::UNAVAILABLE);
}
