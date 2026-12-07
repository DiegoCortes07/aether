use super::*;

fn scratch(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("agent-radar-audit-transport-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn entry(id: &str, ts: u64, status: &str) -> AuditEntry {
    AuditEntry { id: id.into(), timestamp: ts, action_kind: "term_write".into(), target_session: Some("s".into()), payload: format!("payload-{id}"), approved_by_user: true, execution_status: status.into() }
}

fn transports(m: &Memory) -> Vec<(String, String)> {
    m.audit_list_with_transport(100).into_iter().map(|(e, t)| (e.id, t)).collect()
}

#[test]
fn a_fresh_database_has_the_transport_column_and_ordinary_writes_read_envelope() {
    let m = Memory::open_in_memory().unwrap();
    m.audit_insert(&entry("a", 1, "ok")).unwrap();
    assert_eq!(m.audit_transport("a").unwrap().as_deref(), Some("envelope"));
    assert_eq!(m.audit_transport("missing").unwrap(), None);
    assert!(transports(&m).iter().all(|(_, t)| t == "envelope"));
    let cols: Vec<String> = {
        let conn = m.conn.lock().unwrap();
        let mut st = conn.prepare("PRAGMA table_info(action_audit_log)").unwrap();
        st.query_map([], |r| r.get::<_, String>(1)).unwrap().flatten().collect()
    };
    assert_eq!(cols.iter().filter(|c| *c == "transport").count(), 1);
}

#[test]
fn an_old_database_keeps_every_audit_row_and_reads_envelope_and_reopening_changes_nothing() {
    let dir = scratch("old");
    let path = dir.join(DB_FILE);
    {
        let c = Connection::open(&path).unwrap();
        c.execute_batch(
            "CREATE TABLE action_audit_log (id TEXT PRIMARY KEY, timestamp INTEGER NOT NULL, action_kind TEXT NOT NULL, target_session TEXT, payload TEXT NOT NULL, approved_by_user INTEGER NOT NULL, execution_status TEXT NOT NULL);
             INSERT INTO action_audit_log VALUES ('a', 10, 'term_write', 's', 'pa', 1, 'ok');
             INSERT INTO action_audit_log VALUES ('b', 20, 'mcp_call', NULL, 'pb', 0, 'denied');
             INSERT INTO action_audit_log VALUES ('c', 30, 'budget_set', NULL, 'pc', 1, 'failed');",
        ).unwrap();
    }
    let snapshot = |m: &Memory| -> Vec<(AuditEntry, String)> { m.audit_list_with_transport(100) };
    let first = {
        let m = Memory::open(&path).unwrap();
        let rows = snapshot(&m);
        assert_eq!(rows.iter().map(|(e, _)| (e.id.as_str(), e.payload.as_str(), e.execution_status.as_str())).collect::<Vec<_>>(),
            [("c", "pc", "failed"), ("b", "pb", "denied"), ("a", "pa", "ok")]);
        assert!(rows.iter().all(|(_, t)| t == "envelope"));
        rows
    };
    let m = Memory::open(&path).unwrap();
    assert_eq!(snapshot(&m), first, "a second open changes nothing");
    let n: i64 = m.conn.lock().unwrap().query_row("SELECT COUNT(*) FROM pragma_table_info('action_audit_log') WHERE name = 'transport'", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn transport_is_exactly_mcp_or_envelope_and_a_rejected_value_changes_nothing() {
    let m = Memory::open_in_memory().unwrap();
    m.audit_insert(&entry("a", 1, "ok")).unwrap();
    m.audit_set_transport("a", "mcp").unwrap();
    assert_eq!(m.audit_transport("a").unwrap().as_deref(), Some("mcp"));
    let before = m.audit_list_with_transport(10);
    for bad in ["bogus", "", "MCP", "mcp ", "envelope'; --"] {
        assert!(m.audit_set_transport("a", bad).is_err(), "{bad:?}");
    }
    assert_eq!(m.audit_list_with_transport(10), before);
    m.audit_set_transport("a", "envelope").unwrap();
    assert_eq!(m.audit_transport("a").unwrap().as_deref(), Some("envelope"));
    assert_eq!(m.audit_set_transport("nope", "mcp").unwrap_err(), "audit entry not found");
}

#[test]
fn the_bridge_session_row_has_engine_model_and_a_fingerprint_but_never_the_token() {
    let m = Memory::open_in_memory().unwrap();
    let token = "s3cr3t-turn-token-0123456789";
    let id = m.audit_bridge_session("claude", "claude-sonnet", token, 42).unwrap();
    let rows = m.audit_list_with_transport(10);
    assert_eq!(rows.len(), 1);
    let (e, t) = &rows[0];
    assert_eq!((e.id.as_str(), t.as_str(), e.action_kind.as_str(), e.timestamp, e.approved_by_user, e.execution_status.as_str()), (id.as_str(), "mcp", "mcp_bridge_session", 42, true, "ok"));
    assert!(!e.payload.contains(token));
    let p: serde_json::Value = serde_json::from_str(&e.payload).unwrap();
    assert_eq!((p["engine"].as_str(), p["model"].as_str()), (Some("claude"), Some("claude-sonnet")));
    let turn = p["turn"].as_str().unwrap();
    assert!(!turn.is_empty() && turn != token);
    let again = m.audit_bridge_session("claude", "claude-sonnet", token, 43).unwrap();
    assert_ne!(again, id);
    let p2: serde_json::Value = serde_json::from_str(&m.audit_list_with_transport(10).iter().find(|(e, _)| e.id == again).unwrap().0.payload).unwrap();
    assert_eq!(p2["turn"], p["turn"], "the same token gives the same fingerprint");
}

#[test]
fn losing_the_race_to_add_the_column_is_not_an_error_but_a_real_failure_still_is() {
    // Two processes open an old database at once: both see no column, one ALTER wins and the other would fail with
    // "duplicate column name". The loser must open normally (the verifier of this unit reproduced 2 failures in 1200 opens).
    let m = Memory::open_in_memory().unwrap();
    let conn = m.conn.lock().unwrap();
    assert!(add_transport_column(&conn).is_ok(), "the column is already there: the other connection won");
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM pragma_table_info('action_audit_log') WHERE name = 'transport'", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1);
    // A failure that is not a lost race is still an error: no table to alter, and no column afterwards.
    let other = Connection::open_in_memory().unwrap();
    assert!(add_transport_column(&other).is_err());
}

#[test]
fn a_transport_scope_stamps_rows_written_inside_it_on_this_thread_only_and_restores_on_drop() {
    let m = Memory::open_in_memory().unwrap();
    m.audit_insert(&entry("before", 1, "ok")).unwrap();
    {
        let _scope = transport_scope("mcp");
        m.audit_insert(&entry("inside", 2, "ok")).unwrap();
        std::thread::scope(|s| { s.spawn(|| m.audit_insert(&entry("other-thread", 3, "ok")).unwrap()); });
        {
            let _nested = transport_scope("envelope");
            m.audit_insert(&entry("nested", 4, "ok")).unwrap();
        }
        m.audit_insert(&entry("inside-again", 5, "ok")).unwrap();
    }
    m.audit_insert(&entry("after", 6, "ok")).unwrap();
    let seen = |id: &str| m.audit_transport(id).unwrap().unwrap();
    assert_eq!(
        ["before", "inside", "other-thread", "nested", "inside-again", "after"].map(seen),
        ["envelope", "mcp", "envelope", "envelope", "mcp", "envelope"],
    );
}

#[test]
fn a_transport_scope_is_restored_when_the_scoped_code_panics_and_a_bad_name_changes_nothing() {
    let m = Memory::open_in_memory().unwrap();
    let panicked = std::panic::catch_unwind(|| {
        let _scope = transport_scope("mcp");
        panic!("tool failed");
    });
    assert!(panicked.is_err());
    {
        let _bad = transport_scope("carrier-pigeon");
        m.audit_insert(&entry("bad-name", 1, "ok")).unwrap();
    }
    m.audit_insert(&entry("after-panic", 2, "ok")).unwrap();
    assert_eq!(m.audit_transport("bad-name").unwrap().as_deref(), Some("envelope"));
    assert_eq!(m.audit_transport("after-panic").unwrap().as_deref(), Some("envelope"));
}
