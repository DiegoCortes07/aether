use super::*;

fn saved(file: &std::path::Path) -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
}

#[test]
fn the_rail_is_the_default_and_the_interface_command_switches_and_saves_it() {
    let dir = std::env::temp_dir().join(format!("aether-tui-interface-{}", uuid::Uuid::new_v4()));
    crate::tui::settings::set_root(Some(dir.clone()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(crate::tui::settings::FILE);
    load_saved();
    assert_eq!(current(), Interface::Rail, "no setting: «Riel · Órbita»");
    assert!(!file.exists(), "the default is not written: only a choice is");
    assert_eq!(command(""), "Interfaz riel. Cámbiala con /interfaz riel o /interfaz clásica.");
    assert_eq!(command(" CLASICA "), "Interfaz clásica.", "case, accents and blanks do not matter");
    assert_eq!(current(), Interface::Classic);
    assert_eq!(saved(&file)["interface"], "clásica", "saved for the next start");
    set(Interface::Rail);
    load_saved();
    assert_eq!(current(), Interface::Classic, "the next start reads it back: a saved classic stays classic");
    assert_eq!(command("Riel"), "Interfaz riel.");
    assert!(rail());
    assert_eq!(saved(&file)["interface"], "riel");
    set(Interface::Classic);
    load_saved();
    assert!(rail(), "and a saved rail, the rail");
    assert_eq!(command("moderna"), "No hay ninguna interfaz «moderna». Hay dos: /interfaz riel o /interfaz clásica.");
    assert_eq!(current(), Interface::Rail, "an unknown word changes nothing");
    // The theme the file already holds is kept.
    std::fs::write(&file, r#"{"theme": "claro", "interface": "riel"}"#).unwrap();
    load_saved();
    assert!(rail());
    command("clásica");
    assert_eq!((saved(&file)["theme"].clone(), saved(&file)["interface"].clone()), ("claro".into(), "clásica".into()));
    // A file that names no interface, or none of the two, is no choice: the default.
    for broken in [r#"{"theme": "claro"}"#, r#"{"interface": 1}"#, r#"{"interface": "moderna"}"#, "{ roto"] {
        set(Interface::Classic);
        std::fs::write(&file, broken).unwrap();
        load_saved();
        assert_eq!(current(), Interface::Rail, "{broken}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
    crate::tui::settings::set_root(None);
    assert_eq!(command("clásica"), "Interfaz clásica solo en esta sesión: no se pudo guardar la elección.");
    load_saved();
    assert_eq!(current(), Interface::Rail, "no settings root: the default");
    set(Interface::Classic);
}
