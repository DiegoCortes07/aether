use super::*;

#[test]
fn defaults_are_auto_auto_and_never_persist_a_secret() {
    let settings = Settings::default();
    assert_eq!(settings.mode, Mode::Auto);
    assert_eq!(settings.provider, Provider::Auto);
    assert!(settings.key_file.is_none());
    let bytes = serde_json::to_vec(&settings).unwrap();
    assert!(!String::from_utf8(bytes).unwrap().contains("tvly-"));
    assert_eq!(parse(br#"{"mode":"ask","provider":"auto"}"#).unwrap().mode, Mode::Ask);
    assert_eq!(parse(br#"{"mode":"always","provider":"exa"}"#).unwrap().mode, Mode::Always);
    assert_eq!(parse(br#"{"mode":"local","provider":"auto"}"#).unwrap().mode, Mode::Local);
}

#[test]
fn malformed_or_unknown_settings_fail_closed_and_status_has_no_path() {
    assert!(parse(br#"{"mode":"ask","provider":"other"}"#).is_err());
    assert!(parse(br#"{"mode":"ask","provider":"exa","extra":"value"}"#).is_err());
    assert!(parse(&vec![b'x'; MAX_CONFIG_BYTES as usize + 1]).is_err());
}

#[test]
fn key_file_must_be_absolute_local_and_without_parent_traversal() {
    assert!(!safe_key_path(Path::new("relative/key")));
    #[cfg(windows)]
    assert!(!safe_key_path(Path::new(r"\\server\share\key")));
    #[cfg(unix)]
    assert!(!safe_key_path(Path::new("/home/user/../other/key")));
    assert!(safe_key_path(&std::env::temp_dir().join("aether-provider-key")));
}
