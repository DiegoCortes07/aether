use super::*;

fn saved(file: &std::path::Path) -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
}

/// S1: «debe permitirse agregar o quitar» the quotas of the chat's right column, and the choice stays for the next start.
#[test]
fn quotas_are_taken_off_and_brought_back_and_the_choice_is_saved() {
    let dir = std::env::temp_dir().join(format!("aether-tui-cuotas-{}", uuid::Uuid::new_v4()));
    crate::tui::settings::set_root(Some(dir.clone()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(crate::tui::settings::FILE);
    load_saved();
    assert!(hidden().is_empty(), "no setting: every quota shows");
    let all = command("");
    assert!(all.starts_with("Cuotas en pantalla: Claude, Codex, Antigravity, OpenCode Go, DeepSeek"), "{all}");
    assert!(all.contains("Ocultas: ninguna."), "{all}");

    assert_eq!(command("quitar codex"), "Codex queda oculta.");
    assert_eq!(command("ocultar   OpenCode-GO "), "OpenCode Go queda oculta.", "case, hyphens and blanks do not matter");
    assert_eq!(hidden(), ["codex", super::super::OPENCODE_GO]);
    assert_eq!(saved(&file)["hidden_quotas"], serde_json::json!(["codex", "opencode-go"]), "saved for the next start");
    assert!(command("").contains("Ocultas: Codex, OpenCode Go."));
    assert_eq!(command("quitar codex"), "Codex ya no está en pantalla.", "nothing changes twice");

    set(Vec::new());
    load_saved();
    assert_eq!(hidden(), ["codex", "opencode-go"], "the next start reads it back");
    let quota = super::super::quota_model(&[], None, 0).with_opencode_go(None, 0).without(&hidden());
    assert_eq!(quota.entries.iter().map(|e| e.id).collect::<Vec<_>>(), ["claude", "agy"], "the panel leaves them out");

    assert_eq!(command("agregar Codex"), "Codex vuelve a estar en pantalla.");
    assert_eq!(command("mostrar codex"), "Codex ya está en pantalla.");
    assert_eq!(command("añadir antigravity"), "Antigravity ya está en pantalla.", "another name of the same quota");
    assert_eq!(saved(&file)["hidden_quotas"], serde_json::json!(["opencode-go"]));
    assert_eq!(command("agregar todas"), "Todas las cuotas vuelven a estar en pantalla.");
    assert!(saved(&file).get("hidden_quotas").is_none(), "nothing hidden: the key goes");
    assert_eq!(command("quitar todas"), "Todas las cuotas quedan ocultas.");
    assert!(super::super::Quota::empty().entries.is_empty());
    command("agregar todas");

    // The other keys of the file are kept.
    std::fs::write(&file, r#"{"theme": "claro"}"#).unwrap();
    command("quitar deepseek");
    assert_eq!((saved(&file)["theme"].clone(), saved(&file)["hidden_quotas"].clone()), ("claro".into(), serde_json::json!(["deepseek"])));
    // A file whose list is broken hides nothing; an id this build does not know is kept.
    for (broken, want) in [(r#"{"hidden_quotas": "codex"}"#, vec![]), (r#"{"hidden_quotas": [1, " ", "codex", "future"]}"#, vec!["codex", "future"]), ("{ roto", vec![])] {
        std::fs::write(&file, broken).unwrap();
        load_saved();
        assert_eq!(hidden(), want, "{broken}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
    crate::tui::settings::set_root(None);
    set(Vec::new());
    assert_eq!(command("quitar claude"), "Claude queda oculta solo en esta sesión: no se pudo guardar la elección.");
    assert_eq!(hidden(), ["claude"], "it still applies to this session");
    set(Vec::new());
}

#[test]
fn an_unknown_quota_or_verb_changes_nothing_and_says_what_can_be_named() {
    set(Vec::new());
    let unknown = command("quitar netflix");
    assert!(unknown.starts_with("No hay ninguna cuota «netflix». Puedes nombrar: Claude, Codex, Antigravity, OpenCode Go, DeepSeek"), "{unknown}");
    for wrong in ["borrar codex", "quitar", "agregar  "] {
        assert_eq!(command(wrong), USAGE, "{wrong}");
    }
    assert!(hidden().is_empty());
}

#[test]
fn every_choice_names_a_quota_and_says_whether_it_shows() {
    set(vec!["codex".into()]);
    let choices = choices();
    assert!(choices.contains(&("Codex", false)) && choices.contains(&("OpenCode Go", true)), "{choices:?}");
    set(Vec::new());
}
