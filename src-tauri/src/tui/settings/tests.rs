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
}
