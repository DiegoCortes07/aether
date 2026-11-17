//! Parsing and wording of the conversation commands (aether-tui-terminal-manager S12).
use super::*;

#[test]
fn each_command_takes_exactly_its_arguments_and_refuses_the_rest_with_its_usage() {
    assert_eq!(Conv::parse("reset", "  "), Some(Ok(Conv::Reset)));
    assert_eq!(Conv::parse("reset", "ya"), Some(Err(usage_note("reset"))));
    assert_eq!(Conv::parse("resume", ""), Some(Ok(Conv::Resume(None))));
    assert_eq!(Conv::parse("resume", " 2 "), Some(Ok(Conv::Resume(Some("2".into())))));
    assert_eq!(Conv::parse("resume", "tui-1a2b3c4d"), Some(Ok(Conv::Resume(Some("tui-1a2b3c4d".into())))));
    assert_eq!(Conv::parse("resume", "dos palabras"), Some(Err(usage_note("resume"))));
    assert_eq!(Conv::parse("rename", "  Arreglar el login "), Some(Ok(Conv::Rename("Arreglar el login".into()))));
    assert_eq!(Conv::parse("rename", ""), Some(Err(usage_note("rename"))));
    assert_eq!(Conv::parse("agents", ""), None, "not a conversation command");
    assert_eq!(usage_note("resume"), "Uso: /resume [n|id] — lista las conversaciones guardadas o vuelve a una.");
}

#[test]
fn the_undo_note_says_which_message_went_and_how_much_of_the_answer() {
    let t = |role: &str, text: &str| crate::persistence::AetherTurn { id: 1, ts: 1, role: role.into(), text: text.into() };
    assert_eq!(undone_note(&[t("user", "hola")], true), "Deshecho: borré tu mensaje «hola», que no tenía respuesta, de esta conversación.");
    assert_eq!(undone_note(&[t("user", "hola\nmundo"), t("aether", "nota"), t("aether", "final")], false),
        "Deshecho: borré tu mensaje «hola mundo» y las 2 líneas de AETHER que lo siguieron de esta conversación (no estaba en pantalla).");
    assert_eq!(Conv::parse("undo", ""), Some(Ok(Conv::Undo)));
    assert_eq!(Conv::parse("undo", "todo"), Some(Err(usage_note("undo"))));
}

#[test]
fn the_list_numbers_the_conversations_newest_first_and_marks_the_current_one() {
    let c = |id: &str, title: &str, turns, current| Conversation { id: id.into(), title: title.into(), created_at: 1, updated_at: 1_763_374_800_000, turns, current };
    let (title, body) = list_text(&[c("tui-1a2b3c4d", "Arreglar el login", 1, true), c("tui", "¿cómo va el build?", 40, false)]);
    assert_eq!(title, "Conversaciones (2)");
    assert_eq!(body, "1. «Arreglar el login» · tui-1a2b3c4d · 2025-11-17 10:20 UTC · 1 turno · actual\n\
        2. «¿cómo va el build?» · tui · 2025-11-17 10:20 UTC · 40 turnos\n\
        /resume <n> o /resume <id> vuelve a una; /reset empieza otra; /rename <título> nombra la actual.");
    assert_eq!(list_text(&[]).1, "No hay conversaciones guardadas todavía. Escribe a AETHER, o /reset empieza una nueva.");
    assert_eq!(when(0), "sin fecha");
}
