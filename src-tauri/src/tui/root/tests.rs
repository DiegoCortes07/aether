use super::*;
use std::path::PathBuf;

#[test]
fn the_identifier_is_the_data_root_every_existing_install_already_uses() {
    // A data contract: the folder name the removed desktop app created and the observer, the TUI and their database
    // still live in. Changing it would silently start every user on an empty root.
    assert_eq!(IDENTIFIER, "dev.diegocortes.agentradar");
}

#[cfg(unix)]
#[test]
fn the_root_is_the_base_joined_with_the_identifier_and_nothing_else() {
    let base = PathBuf::from("/home/someone/.config/roaming");
    let root = with_identifier(base.clone());
    assert_eq!(root.as_os_str(), base.join("dev.diegocortes.agentradar").as_os_str());
    assert_eq!(root.to_str(), Some("/home/someone/.config/roaming/dev.diegocortes.agentradar"));
    // No canonicalization and no normalisation: the base spelling is kept as given.
    let odd = with_identifier(PathBuf::from("/Home/x/../.local//share"));
    assert_eq!(odd.to_str(), Some("/Home/x/../.local//share/dev.diegocortes.agentradar"));
}

#[cfg(windows)]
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

/// On Linux the data root is `$XDG_DATA_HOME/aether` (`~/.local/share/aether`): absolute and without a trailing separator.
#[cfg(unix)]
#[test]
fn the_resolved_root_is_absolute_without_trailing_separator_and_ends_with_aether() {
    let root = data_root().unwrap();
    let text = root.as_path().to_str().unwrap();
    assert!(root.as_path().is_absolute(), "{text}");
    assert!(text.ends_with("/aether"), "{text}");
    assert!(!text.ends_with('/'), "{text}");
}

#[cfg(windows)]
#[test]
fn the_resolved_root_is_absolute_without_trailing_separator_and_ends_with_the_identifier() {
    // SHGetKnownFolderPath answers from the registry/policy; nothing under the folder is read, created or opened.
    let root = data_root().unwrap();
    let text = root.as_path().to_str().unwrap();
    assert!(root.as_path().is_absolute(), "{text}");
    assert!(text.ends_with(r"\dev.diegocortes.agentradar"), "{text}");
    assert!(!text.ends_with(std::path::MAIN_SEPARATOR) && !text.ends_with('/'), "{text}");
}

#[cfg(windows)]
#[test]
fn the_roaming_base_agrees_with_the_appdata_variable_when_it_is_set() {
    let Some(appdata) = std::env::var_os("APPDATA") else { return };
    let base = roaming_app_data().unwrap();
    assert!(base.to_string_lossy().eq_ignore_ascii_case(&appdata.to_string_lossy()), "{base:?} vs {appdata:?}");
}

#[test]
fn the_root_is_appdata_plus_the_identifier_byte_for_byte_when_appdata_is_set() {
    // Exact case and spelling of the folder existing installs use (verifier-designed).
    let Some(appdata) = std::env::var_os("APPDATA") else { return };
    let mut expected = appdata;
    expected.push(r"\dev.diegocortes.agentradar");
    let root = data_root().unwrap();
    assert_eq!(root.as_path().as_os_str(), expected.as_os_str());
}
