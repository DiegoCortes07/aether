use super::Memory;

fn scratch() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("agent-radar-native-tools-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_setting_is_unchosen_until_someone_sets_it_and_writes_nothing_by_being_read() {
    let m = Memory::open_in_memory().unwrap();
    assert_eq!(m.native_tools_choice(), None);
    assert!(m.audit_list(10).is_empty(), "reading is not a change");
}

#[test]
fn turning_it_on_and_off_is_saved_and_leaves_one_audit_row_each_with_the_envelope_transport() {
    let m = Memory::open_in_memory().unwrap();
    m.set_native_tools(true, 10).unwrap();
    assert_eq!(m.native_tools_choice(), Some(true));
    m.set_native_tools(false, 20).unwrap();
    assert_eq!(m.native_tools_choice(), Some(false));
    let rows = m.audit_list_with_transport(10);
    assert_eq!(rows.len(), 2);
    let kinds: Vec<(&str, u64, &str, &str, &str)> = rows.iter().map(|(e, t)| (e.action_kind.as_str(), e.timestamp, e.payload.as_str(), e.execution_status.as_str(), t.as_str())).collect();
    assert_eq!(kinds, [("native_tools", 20, r#"{"native_tools":false}"#, "ok", "envelope"), ("native_tools", 10, r#"{"native_tools":true}"#, "ok", "envelope")]);
    assert!(rows.iter().all(|(e, _)| e.approved_by_user && e.target_session.is_none()));
}

#[test]
fn the_setting_survives_reopening_the_database_and_never_touches_the_autonomy_switches() {
    let dir = scratch();
    let path = dir.join(super::DB_FILE);
    {
        let m = Memory::open(&path).unwrap();
        let before = m.settings();
        m.set_native_tools(true, 5).unwrap();
        assert_eq!(m.settings(), before, "it is not an autonomy switch");
    }
    assert_eq!(Memory::open(&path).unwrap().native_tools_choice(), Some(true));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_unreadable_stored_value_reads_as_an_explicit_off() {
    let m = Memory::open_in_memory().unwrap();
    m.conn.lock().unwrap().execute("INSERT OR REPLACE INTO jarvis_settings (key, value) VALUES ('native_tools', 'maybe')", []).unwrap();
    assert_eq!(m.native_tools_choice(), Some(false));
}

#[test]
fn nothing_saved_is_no_choice_and_on_off_are_explicit_choices() {
    let m = Memory::open_in_memory().unwrap();
    assert_eq!(m.native_tools_choice(), None);
    m.set_native_tools_choice(Some(true), 1).unwrap();
    assert_eq!(m.native_tools_choice(), Some(true));
    m.set_native_tools_choice(Some(false), 2).unwrap();
    assert_eq!(m.native_tools_choice(), Some(false));
}

#[test]
fn a_value_stored_before_the_default_existed_keeps_its_meaning() {
    let m = Memory::open_in_memory().unwrap();
    for (stored, choice) in [("on", Some(true)), ("off", Some(false))] {
        m.conn.lock().unwrap().execute("INSERT OR REPLACE INTO jarvis_settings (key, value) VALUES ('native_tools', ?1)", [stored]).unwrap();
        assert_eq!(m.native_tools_choice(), choice, "{stored}");
    }
}

#[test]
fn default_forgets_the_choice_survives_reopening_and_leaves_an_audit_row() {
    let dir = scratch();
    let path = dir.join(super::DB_FILE);
    {
        let m = Memory::open(&path).unwrap();
        m.set_native_tools_choice(Some(false), 10).unwrap();
        m.set_native_tools_choice(None, 20).unwrap();
        assert_eq!(m.native_tools_choice(), None);
        let rows = m.audit_list_with_transport(10);
        let seen: Vec<(u64, &str, &str)> = rows.iter().map(|(e, t)| (e.timestamp, e.payload.as_str(), t.as_str())).collect();
        assert_eq!(seen, [(20, r#"{"native_tools":"default"}"#, "envelope"), (10, r#"{"native_tools":false}"#, "envelope")]);
        assert!(rows.iter().all(|(e, _)| e.action_kind == "native_tools" && e.approved_by_user && e.execution_status == "ok"));
    }
    assert_eq!(Memory::open(&path).unwrap().native_tools_choice(), None, "still the default after a reopen");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_stored_value_that_is_not_text_reads_as_an_explicit_off_never_as_the_default() {
    let m = Memory::open_in_memory().unwrap();
    for blob in ["x'6f6e'", "x'00ff'"] {
        m.conn.lock().unwrap().execute(&format!("INSERT OR REPLACE INTO jarvis_settings (key, value) VALUES ('native_tools', {blob})"), []).unwrap();
        assert_eq!(m.native_tools_choice(), Some(false), "{blob}");
    }
}
