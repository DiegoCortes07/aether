use super::Memory;

fn scratch() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("agent-radar-native-tools-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_setting_is_off_until_someone_turns_it_on_and_writes_nothing_by_being_read() {
    let m = Memory::open_in_memory().unwrap();
    assert!(!m.native_tools());
    assert!(m.audit_list(10).is_empty(), "reading is not a change");
}

#[test]
fn turning_it_on_and_off_is_saved_and_leaves_one_audit_row_each_with_the_envelope_transport() {
    let m = Memory::open_in_memory().unwrap();
    m.set_native_tools(true, 10).unwrap();
    assert!(m.native_tools());
    m.set_native_tools(false, 20).unwrap();
    assert!(!m.native_tools());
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
    assert!(Memory::open(&path).unwrap().native_tools());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_unreadable_stored_value_reads_as_off() {
    let m = Memory::open_in_memory().unwrap();
    m.conn.lock().unwrap().execute("INSERT OR REPLACE INTO jarvis_settings (key, value) VALUES ('native_tools', 'maybe')", []).unwrap();
    assert!(!m.native_tools());
}
