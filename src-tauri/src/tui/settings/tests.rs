use super::*;

/// A fresh folder under the test temp dir as this thread's data root; removed by the caller.
fn scratch() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("aether-tui-settings-{}", uuid::Uuid::new_v4()));
    set_root(Some(dir.clone()));
    dir
}

#[test]
fn a_saved_theme_is_read_back_and_the_file_is_plain_json() {
    let dir = scratch();
    assert_eq!(saved_theme(), None, "no folder yet: no setting, no error");
    save_theme("claro").unwrap();
    assert_eq!(saved_theme().as_deref(), Some("claro"));
    let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), serde_json::json!({ "theme": "claro" }));
    assert!(!dir.join(format!("{FILE}.tmp")).exists(), "the temporary file was renamed over the real one");
    save_theme("alto-contraste").unwrap();
    assert_eq!(saved_theme().as_deref(), Some("alto-contraste"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn saving_keeps_the_other_keys_of_the_file() {
    let dir = scratch();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(FILE), r#"{"theme": "claro", "futuro": [1, 2], "otro": "sí"}"#).unwrap();
    save_theme("constelación").unwrap();
    let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), serde_json::json!({ "theme": "constelación", "futuro": [1, 2], "otro": "sí" }));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn column_preferences_round_trip_without_replacing_other_settings() {
    let dir = scratch();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(FILE), r#"{"theme":"noche","interface":"riel","future":{"keep":true}}"#).unwrap();

    let preference = serde_json::json!({"preset":"reading","left":0,"right":25});
    save_columns(&preference).unwrap();
    assert_eq!(saved_columns(), Some(preference.clone()));
    let written: Value = serde_json::from_str(&std::fs::read_to_string(dir.join(FILE)).unwrap()).unwrap();
    assert_eq!(written, serde_json::json!({
        "theme":"noche", "interface":"riel", "future":{"keep":true},
        "columns":{"preset":"reading","left":0,"right":25}
    }));

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn missing_column_preference_remains_optional_and_does_not_change_existing_settings() {
    let dir = scratch();
    std::fs::create_dir_all(&dir).unwrap();
    let original = serde_json::json!({"theme":"claro","unknown":[1,2]});
    std::fs::write(dir.join(FILE), original.to_string()).unwrap();
    assert_eq!(saved_columns(), None);
    assert_eq!(serde_json::from_str::<Value>(&std::fs::read_to_string(dir.join(FILE)).unwrap()).unwrap(), original);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_corrupt_or_odd_file_reads_as_no_setting_and_is_replaced_on_the_next_save() {
    let dir = scratch();
    std::fs::create_dir_all(&dir).unwrap();
    for text in ["{ esto no es json", "", "[\"claro\"]", "\"claro\"", r#"{"theme": 3}"#, r#"{"theme": null}"#] {
        std::fs::write(dir.join(FILE), text).unwrap();
        assert_eq!(saved_theme(), None, "{text:?}");
    }
    std::fs::write(dir.join(FILE), "{ roto").unwrap();
    save_theme("claro").unwrap();
    assert_eq!(saved_theme().as_deref(), Some("claro"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn without_a_data_root_nothing_is_read_and_saving_says_it_failed() {
    set_root(None);
    assert_eq!(saved_theme(), None);
    assert!(save_theme("claro").is_err());
    assert!(saved_aliases().is_empty());
    assert!(save_alias("a1", Some("revisor")).is_err());
    assert_eq!(saved_ornaments(["heart", "name"]), [false, false], "planet-ornaments: off");
    assert!(save_ornament("heart", true).is_err());
    assert!(!saved_orders_open() && save_orders_open(true).is_err());
}

// planet-ornaments: `/planet` saves each ornament on its own.
#[test]
fn an_ornament_is_saved_on_its_own_keeping_the_other_one_and_every_other_key() {
    let dir = scratch();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(FILE), r#"{"theme": "claro", "planet": {"name": true, "futuro": 1}}"#).unwrap();
    save_ornament("heart", true).unwrap();
    assert_eq!(saved_ornaments(["heart", "name"]), [true, true]);
    save_ornament("name", false).unwrap();
    assert_eq!(saved_ornaments(["heart", "name"]), [true, false]);
    assert_eq!(saved_ornaments(["name"]), [false], "each ornament is read on its own");
    let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), serde_json::json!({ "theme": "claro", "planet": { "name": false, "futuro": 1, "heart": true } }));
    // A `planet` that is not an object is replaced by one.
    std::fs::write(dir.join(FILE), r#"{"planet": true}"#).unwrap();
    save_ornament("name", true).unwrap();
    let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), serde_json::json!({ "planet": { "name": true } }));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_list_of_orders_is_read_back_as_the_user_left_it_and_closed_until_then() {
    let dir = scratch();
    assert!(!saved_orders_open(), "no file yet");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(FILE), r#"{"theme": "claro", "orders_open": "sí"}"#).unwrap();
    assert!(!saved_orders_open(), "not a yes or no");
    save_orders_open(true).unwrap();
    assert_eq!((saved_orders_open(), saved_theme().as_deref()), (true, Some("claro")));
    save_orders_open(false).unwrap();
    assert!(!saved_orders_open());
    std::fs::remove_dir_all(&dir).unwrap();
}

// ---------- terminal-manager S8: the names of the hosted terminals (`/alias`, `r`) ----------

#[test]
fn an_alias_is_saved_by_host_id_read_back_and_an_empty_one_removes_it_keeping_every_other_key() {
    let dir = scratch();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(FILE), r#"{"theme": "claro", "futuro": [1, 2]}"#).unwrap();
    assert!(saved_aliases().is_empty(), "no names yet");
    let names = save_alias("a1", Some("revisor")).unwrap();
    assert_eq!(names, Aliases::from([("a1".to_owned(), "revisor".to_owned())]), "what is now saved");
    save_alias("b2", Some("docs y tests")).unwrap();
    assert_eq!(saved_aliases(), Aliases::from([("a1".to_owned(), "revisor".to_owned()), ("b2".to_owned(), "docs y tests".to_owned())]));
    let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), serde_json::json!({ "theme": "claro", "futuro": [1, 2], "aliases": { "a1": "revisor", "b2": "docs y tests" } }));
    // Renaming replaces; no name removes; the last one removed takes the key away.
    save_alias("a1", Some("otro")).unwrap();
    assert_eq!(saved_aliases().get("a1").map(String::as_str), Some("otro"));
    save_alias("a1", None).unwrap();
    save_alias("b2", Some("  ")).unwrap();
    assert!(saved_aliases().is_empty());
    let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), serde_json::json!({ "theme": "claro", "futuro": [1, 2] }));
    // The theme keeps working beside them.
    save_alias("a1", Some("revisor")).unwrap();
    save_theme("alto-contraste").unwrap();
    assert_eq!((saved_theme().as_deref(), saved_aliases().len()), (Some("alto-contraste"), 1));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn odd_aliases_in_the_file_are_left_out_and_never_break_the_theme() {
    let dir = scratch();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(FILE), r#"{"theme": "claro", "aliases": {"a1": "bien", "a2": 3, "a3": "", "a4": "  línea\nrota "}}"#).unwrap();
    assert_eq!(saved_aliases(), Aliases::from([("a1".to_owned(), "bien".to_owned()), ("a4".to_owned(), "línea rota".to_owned())]));
    assert_eq!(saved_theme().as_deref(), Some("claro"));
    std::fs::write(dir.join(FILE), r#"{"aliases": ["a1"]}"#).unwrap();
    assert!(saved_aliases().is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn with_read_batch_reuses_one_read_and_clears_after_scope() {
    let dir = scratch();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(FILE),
        r#"{"theme":"claro","interface":"clásica","planet":{"heart":true},"hidden_quotas":["q1"],"aliases":{"a1":"uno"}}"#,
    ).unwrap();
    with_read_batch(|| {
        assert_eq!(saved_theme().as_deref(), Some("claro"));
        // Removing the file mid-batch proves subsequent reads serve from the single batched parse.
        std::fs::remove_file(dir.join(FILE)).unwrap();
        assert_eq!(saved_interface().as_deref(), Some("clásica"));
        assert_eq!(saved_ornaments(["heart", "name"]), [true, false]);
        assert_eq!(saved_hidden_quotas(), vec!["q1".to_owned()]);
        assert_eq!(saved_aliases().get("a1").map(String::as_str), Some("uno"));
        // Writes inside a batch keep the in-memory batch coherent.
        save_theme("noche").unwrap();
        assert_eq!(saved_theme().as_deref(), Some("noche"));
    });
    // Exiting the batch clears the cached map so subsequent external edits are seen immediately.
    std::fs::write(dir.join(FILE), r#"{"theme":"constelación"}"#).unwrap();
    assert_eq!(saved_theme().as_deref(), Some("constelación"));
    std::fs::remove_dir_all(&dir).unwrap();
}
