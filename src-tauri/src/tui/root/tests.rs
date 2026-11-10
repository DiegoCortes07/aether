use super::*;
use serde_json::Value;
use std::path::PathBuf;

const CONFIG: &str = include_str!("../../../tauri.conf.json");

fn config() -> Value {
    serde_json::from_str(CONFIG).unwrap()
}

/// Every object key anywhere in the config, so an override cannot hide in a nested section.
fn keys(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                out.push(key.clone());
                keys(inner, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|inner| keys(inner, out)),
        _ => {}
    }
}

#[test]
fn the_identifier_constant_is_the_one_tauri_conf_json_declares() {
    assert_eq!(config()["identifier"].as_str(), Some(IDENTIFIER));
    assert_eq!(IDENTIFIER, "dev.diegocortes.agentradar");
}

#[test]
fn the_config_has_no_override_that_would_move_app_data_dir() {
    let mut found = Vec::new();
    keys(&config(), &mut found);
    let overrides: Vec<_> = found.iter().filter(|k| k.to_ascii_lowercase().contains("override")).collect();
    assert!(overrides.is_empty(), "a directory override changes app_data_dir: {overrides:?}");
    // Platform-specific config files are merged over tauri.conf.json by Tauri; none may exist.
    for extra in ["tauri.windows.conf.json", "tauri.conf.json5", "Tauri.toml"] {
        assert!(!PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(extra).exists(), "{extra} could override the identifier or the directories");
    }
}

#[test]
fn the_root_is_the_base_joined_with_the_identifier_and_nothing_else() {
    let base = PathBuf::from(r"C:\Users\someone\AppData\Roaming");
    let root = with_identifier(base.clone());
    assert_eq!(root.as_os_str(), base.join("dev.diegocortes.agentradar").as_os_str());
    assert_eq!(root.to_str(), Some(r"C:\Users\someone\AppData\Roaming\dev.diegocortes.agentradar"));
    // No canonicalization and no normalisation: the base spelling is kept as given.
    let odd = with_identifier(PathBuf::from(r"c:\Users\x\..\AppData\Roaming"));
    assert_eq!(odd.to_str(), Some(r"c:\Users\x\..\AppData\Roaming\dev.diegocortes.agentradar"));
}

#[test]
fn the_resolved_root_is_absolute_without_trailing_separator_and_ends_with_the_identifier() {
    // SHGetKnownFolderPath answers from the registry/policy; nothing under the folder is read, created or opened.
    let root = data_root().unwrap();
    let text = root.as_path().to_str().unwrap();
    assert!(root.as_path().is_absolute(), "{text}");
    assert!(text.ends_with(r"\dev.diegocortes.agentradar"), "{text}");
    assert!(!text.ends_with(std::path::MAIN_SEPARATOR) && !text.ends_with('/'), "{text}");
}

#[test]
fn the_roaming_base_agrees_with_the_appdata_variable_when_it_is_set() {
    let Some(appdata) = std::env::var_os("APPDATA") else { return };
    let base = roaming_app_data().unwrap();
    assert!(base.to_string_lossy().eq_ignore_ascii_case(&appdata.to_string_lossy()), "{base:?} vs {appdata:?}");
}

#[test]
fn the_root_is_appdata_plus_the_identifier_byte_for_byte_when_appdata_is_set() {
    // Exact case and spelling, as the desktop's app_data_dir (verifier-designed).
    let Some(appdata) = std::env::var_os("APPDATA") else { return };
    let mut expected = appdata;
    expected.push(r"\dev.diegocortes.agentradar");
    let root = data_root().unwrap();
    assert_eq!(root.as_path().as_os_str(), expected.as_os_str());
}
