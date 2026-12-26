use super::*;

const OFFERED: &str = "/interfaz riel, /interfaz órbita, /interfaz horizonte, /interfaz colonia o /interfaz clásica";

/// Each design is chosen by its name, typed with or without its accent, is saved, and shares what the rail does.
#[test]
fn the_three_designs_are_chosen_by_name_and_saved_as_any_interface() {
    let dir = std::env::temp_dir().join(format!("aether-tui-interface-{}", uuid::Uuid::new_v4()));
    crate::tui::settings::set_root(Some(dir.clone()));
    std::fs::create_dir_all(&dir).unwrap();
    theme::load_saved();
    for (typed, interface, name, palette) in [
        ("orbita", Interface::Orbit, "órbita", "nebulosa"),
        ("Horizonte", Interface::Horizon, "horizonte", "medianoche"),
        (" COLONIA ", Interface::Colony, "colonia", "marte"),
        ("órbita", Interface::Orbit, "órbita", "nebulosa"),
    ] {
        assert_eq!(command(typed), format!("Interfaz {name}, con su tema «{palette}»."));
        assert_eq!((current(), rail(), designed()), (interface, true, true), "{typed}");
        assert_eq!(saved(&dir.join(crate::tui::settings::FILE))["interface"], name);
        assert_eq!(theme::active_theme(), palette);
        set(Interface::Classic);
        load_saved();
        assert_eq!((current(), theme::active_theme()), (interface, palette), "the next start");
    }
    // The name the rail has always had is still the rail's, and brings the default theme back.
    assert_eq!(command("Riel · Órbita"), "Interfaz riel.");
    assert_eq!((current(), designed(), theme::active_theme()), (Interface::Rail, false, "constelación"));
    // A theme the user chose dresses every interface.
    theme::set_theme("selene").unwrap();
    assert_eq!(command("colonia"), "Interfaz colonia.");
    assert_eq!(theme::active_theme(), "selene");
    std::fs::remove_dir_all(&dir).unwrap();
    crate::tui::settings::set_root(None);
    set(Interface::Classic);
    theme::load_saved();
}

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
    assert_eq!(command(""), format!("Interfaz riel. Cámbiala con {OFFERED}."));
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
    assert_eq!(command("moderna"), format!("No hay ninguna interfaz «moderna». Hay cinco: {OFFERED}."));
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
