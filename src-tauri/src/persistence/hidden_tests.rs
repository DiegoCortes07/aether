use super::*;
use crate::model::{Agent, Kind};
use crate::store::EventStore;

fn scratch(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("agent-radar-hidden-test-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn ev(session: &str, ts: u64, kind: Kind) -> AgentEvent {
    AgentEvent::new(Agent::Claude, session, ts, kind)
}

fn ids(m: &Memory) -> Vec<String> {
    m.hidden_agents().into_iter().map(|h| h.session_id).collect()
}

/// A session with a stored record, a digest row and a verification receipt.
fn stored(m: &Memory, session: &str) {
    m.observe(&ev(session, 1_000, Kind::SessionStart));
    m.observe(&ev(session, 2_000, Kind::SessionEnd));
    let conn = m.conn.lock().unwrap();
    conn.execute(
        "INSERT INTO agent_digest (source,session_id,actor_id,sequence,timestamp_ms,summary,error_excerpt,files_modified,confidence) VALUES (1,?1,'a',1,1,'s','','[]',1)",
        [session],
    ).unwrap();
    conn.execute(
        "INSERT INTO verify_receipts (created_ms,session_id,agent,project,fingerprint,command,verdict,duration_ms,integrity,excerpt,source_kind,source_ref) VALUES (1,?1,'claude','p','f','c','pass',1,'ok','','k','r')",
        [session],
    ).unwrap();
}

fn rows(m: &Memory, table: &str, session: &str) -> i64 {
    m.conn.lock().unwrap().query_row(&format!("SELECT COUNT(*) FROM {table} WHERE session_id = ?1"), [session], |r| r.get(0)).unwrap()
}

#[test]
fn a_hidden_agent_stays_hidden_after_the_memory_is_reopened() {
    let dir = scratch("reopen");
    let db = dir.join("m.db");
    Memory::open(&db).unwrap().hide_agent("claude:s1", 5).unwrap();
    let reopened = Memory::open(&db).unwrap();
    assert_eq!(reopened.hidden_agents(), vec![HiddenAgent { session_id: "claude:s1".into(), hidden_at: 5, deleted: false }]);
    assert!(reopened.is_agent_hidden("claude:s1"));
    assert!(!reopened.is_agent_hidden("claude:s2"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn unhide_shows_the_agent_again_and_reports_whether_it_was_hidden() {
    let m = Memory::open_in_memory().unwrap();
    m.hide_agent("s1", 5).unwrap();
    assert_eq!(m.unhide_agent("s1"), Ok(true));
    assert!(ids(&m).is_empty());
    assert_eq!(m.unhide_agent("s1"), Ok(false), "nothing to show the second time");
}

#[test]
fn an_invalid_identity_is_refused_and_stores_nothing() {
    let m = Memory::open_in_memory().unwrap();
    assert!(m.hide_agent("", 1).is_err());
    assert!(m.hide_agent("a\nb", 1).is_err());
    assert!(m.hide_agent(&"x".repeat(300), 1).is_err());
    assert!(ids(&m).is_empty());
}

#[test]
fn hiding_twice_keeps_one_row_and_the_first_time() {
    let m = Memory::open_in_memory().unwrap();
    m.hide_agent("s1", 5).unwrap();
    m.hide_agent("s1", 9).unwrap();
    assert_eq!(m.hidden_agents(), vec![HiddenAgent { session_id: "s1".into(), hidden_at: 5, deleted: false }]);
}

#[test]
fn deleting_an_agent_clears_what_was_stored_about_it_and_hides_it() {
    let m = Memory::open_in_memory().unwrap();
    stored(&m, "gone");
    stored(&m, "kept");
    let report = m.delete_agent("gone", 9).unwrap();
    assert_eq!(report, DeleteReport { records: 1, digests: 1, receipts: 1 });
    assert!(m.session("gone").is_none());
    assert_eq!((rows(&m, "agent_digest", "gone"), rows(&m, "verify_receipts", "gone")), (0, 0));
    assert_eq!(m.hidden_agents(), vec![HiddenAgent { session_id: "gone".into(), hidden_at: 9, deleted: true }]);
    // unrelated agents are untouched
    assert!(m.session("kept").is_some());
    assert_eq!((rows(&m, "agent_digest", "kept"), rows(&m, "verify_receipts", "kept")), (1, 1));
}

#[test]
fn a_deleted_agent_that_keeps_emitting_is_not_remembered_again() {
    let m = Memory::open_in_memory().unwrap();
    stored(&m, "gone");
    m.delete_agent("gone", 9).unwrap();
    m.observe(&ev("gone", 3_000, Kind::SessionStart));
    m.observe(&ev("gone", 4_000, Kind::SessionEnd));
    assert!(m.session("gone").is_none(), "the flag survives new events");
    assert!(m.is_agent_hidden("gone"));
}

#[test]
fn a_hidden_but_not_deleted_agent_is_still_remembered() {
    let m = Memory::open_in_memory().unwrap();
    m.hide_agent("s1", 5).unwrap();
    m.observe(&ev("s1", 1_000, Kind::SessionStart));
    m.observe(&ev("s1", 2_000, Kind::SessionEnd));
    assert!(m.session("s1").is_some());
}

#[test]
fn unhiding_a_deleted_agent_lets_it_be_remembered_again() {
    let m = Memory::open_in_memory().unwrap();
    m.delete_agent("s1", 5).unwrap();
    m.unhide_agent("s1").unwrap();
    m.observe(&ev("s1", 1_000, Kind::SessionStart));
    m.observe(&ev("s1", 2_000, Kind::SessionEnd));
    assert!(m.session("s1").is_some());
}

#[test]
fn the_event_store_snapshot_drops_hidden_sessions_and_their_subagents() {
    let m = Memory::open_in_memory().unwrap();
    let store = EventStore::new(10);
    m.attach_hidden(&store.hidden());
    let mut child = ev("child", 3, Kind::ToolStart);
    child.parent_session_id = Some("s1".into());
    for e in [ev("s1", 1, Kind::Prompt), ev("s2", 2, Kind::Prompt), child] { store.push(e); }
    m.hide_agent("s1", 5).unwrap();
    let seen: Vec<String> = store.snapshot().into_iter().map(|e| e.session_id).collect();
    assert_eq!(seen, vec!["s2".to_string()]);
    m.unhide_agent("s1").unwrap();
    assert_eq!(store.snapshot().len(), 3, "the events were kept: showing it again restores them");
}

#[test]
fn events_arriving_after_the_agent_was_hidden_do_not_show_it_again() {
    let m = Memory::open_in_memory().unwrap();
    let store = EventStore::new(10);
    m.attach_hidden(&store.hidden());
    m.hide_agent("s1", 5).unwrap();
    store.push(ev("s1", 10, Kind::ToolStart));
    store.push(ev("s2", 11, Kind::ToolStart));
    let seen: Vec<String> = store.snapshot().into_iter().map(|e| e.session_id).collect();
    assert_eq!(seen, vec!["s2".to_string()]);
    assert!(store.hidden().hides(&ev("s1", 12, Kind::Prompt)));
}

#[test]
fn attaching_loads_what_an_earlier_run_hid() {
    let dir = scratch("attach");
    let db = dir.join("m.db");
    Memory::open(&db).unwrap().hide_agent("s1", 5).unwrap();
    let store = EventStore::new(10);
    Memory::open(&db).unwrap().attach_hidden(&store.hidden());
    store.push(ev("s1", 1, Kind::Prompt));
    assert!(store.snapshot().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_locked_database_answers_the_flag_read_at_once_instead_of_waiting_for_the_writer() {
    let dir = scratch("locked");
    let db = dir.join("m.db");
    Memory::open(&db).unwrap().hide_agent("s1", 5).unwrap();
    let writer = rusqlite::Connection::open(&db).unwrap();
    writer.execute_batch("PRAGMA locking_mode = EXCLUSIVE; BEGIN EXCLUSIVE").unwrap();
    let started = std::time::Instant::now();
    let read = read_hidden_ids(&db);
    assert!(started.elapsed() < std::time::Duration::from_millis(100), "the terminal's tick waited {:?} for the lock", started.elapsed());
    assert_eq!(read, None, "a busy database is not an empty set: the terminal keeps the one it has");
    writer.execute_batch("COMMIT; PRAGMA locking_mode = NORMAL;").unwrap();
    drop(writer);
    assert_eq!(read_hidden_ids(&db), Some(["s1".to_string()].into_iter().collect()));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn another_process_reads_the_flag_read_only_without_creating_the_database() {
    let dir = scratch("readonly");
    let db = dir.join("m.db");
    assert_eq!(read_hidden_ids(&db), Some(std::collections::HashSet::new()));
    assert!(!db.exists(), "reading must not create the file");
    Memory::open(&db).unwrap().hide_agent("s1", 5).unwrap();
    assert_eq!(read_hidden_ids(&db), Some(["s1".to_string()].into_iter().collect()));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn existing_tables_keep_working_next_to_the_new_one() {
    let m = Memory::open_in_memory().unwrap();
    m.hide_agent("s1", 5).unwrap();
    m.aether_add_turn("user", "hola", 1).unwrap();
    assert_eq!(m.aether_turns(5).len(), 1);
}

#[test]
fn a_session_deleted_by_another_process_is_not_written_by_one_still_tracking_it() {
    let dir = scratch("cross");
    let db = dir.join("m.db");
    let observer = Memory::open(&db).unwrap();
    observer.observe(&ev("s1", 1_000, Kind::SessionStart));
    Memory::open(&db).unwrap().delete_agent("s1", 5).unwrap();
    observer.observe(&ev("s1", 2_000, Kind::SessionEnd));
    assert!(Memory::open(&db).unwrap().session("s1").is_none(), "the stale in-memory set did not resurrect it");
    let _ = std::fs::remove_dir_all(dir);
}

fn failing_digest(m: &Memory, session: &str) {
    m.conn.lock().unwrap().execute(
        "INSERT INTO agent_digest (source,session_id,actor_id,sequence,timestamp_ms,summary,error_excerpt,files_modified,confidence) VALUES (1,?1,'a',2,2,'s','boom','[]',1)",
        [session],
    ).unwrap();
}

fn digest_sessions(rows: Vec<crate::persistence::agent_digest::AgentDigestRow>) -> Vec<String> {
    rows.into_iter().map(|r| r.pointer.session_id).collect()
}

#[test]
fn a_hidden_agent_has_no_digest_or_receipt_rows_in_the_open_lists_and_the_others_keep_theirs() {
    use crate::persistence::agent_digest::DigestFilter;
    use crate::persistence::verify_receipts::ReceiptFilter;
    let m = Memory::open_in_memory().unwrap();
    stored(&m, "gone");
    stored(&m, "kept");
    failing_digest(&m, "gone");
    failing_digest(&m, "kept");
    m.hide_agent("gone", 5).unwrap();
    let open = || DigestFilter::all();
    let status = digest_sessions(m.agent_digest_status(open(), 50).unwrap());
    assert!(!status.is_empty() && status.iter().all(|s| s == "kept"), "{status:?}");
    let failures = digest_sessions(m.agent_digest_last_failure(open(), 50).unwrap());
    assert!(!failures.is_empty() && failures.iter().all(|s| s == "kept"), "{failures:?}");
    let receipts: Vec<String> = m.verify_receipts(ReceiptFilter { session_id: None, project: None }, 50).unwrap().into_iter().map(|r| r.session_id).collect();
    assert_eq!(receipts, vec!["kept".to_owned()]);
}

#[test]
fn naming_a_hidden_agent_exactly_still_reads_its_rows_and_nothing_is_erased() {
    use crate::persistence::agent_digest::DigestFilter;
    use crate::persistence::verify_receipts::ReceiptFilter;
    let m = Memory::open_in_memory().unwrap();
    stored(&m, "gone");
    m.hide_agent("gone", 5).unwrap();
    let named = DigestFilter { session_id: Some("gone"), ..DigestFilter::all() };
    assert_eq!(m.agent_digest_status(named, 50).unwrap().len(), 1);
    assert_eq!(m.verify_receipts(ReceiptFilter { session_id: Some("gone"), project: None }, 50).unwrap().len(), 1);
    assert_eq!((rows(&m, "agent_digest", "gone"), rows(&m, "verify_receipts", "gone")), (1, 1));
    m.unhide_agent("gone").unwrap();
    assert_eq!(m.agent_digest_status(DigestFilter::all(), 50).unwrap().len(), 1);
}

#[test]
fn the_project_level_receipt_used_by_the_verify_gate_ignores_the_hidden_flag() {
    let m = Memory::open_in_memory().unwrap();
    stored(&m, "gone");
    m.hide_agent("gone", 5).unwrap();
    assert!(m.verify_receipt_last_for_project("p").unwrap().is_some());
}

fn token_event(session: &str, ts: u64) -> AgentEvent {
    let mut e = ev(session, ts, Kind::ModelCall);
    e.tokens = Some(crate::model::Tokens { input: Some(10), output: Some(2), cached: Some(0) });
    e
}

#[test]
fn deleting_an_agent_forgets_its_usage_rows_written_or_buffered_and_clear_keeps_the_rest() {
    let m = Memory::open_in_memory().unwrap();
    for s in ["gone", "kept"] {
        m.observe(&token_event(s, 1_000));
        m.observe(&ev(s, 2_000, Kind::TurnEnd));
    }
    assert_eq!((rows(&m, "usage_ledger", "gone"), rows(&m, "usage_ledger", "kept")), (1, 1));
    m.observe(&token_event("gone", 3_000));
    assert_eq!(m.usage_buffered(), 1);
    m.delete_agent("gone", 4_000).unwrap();
    assert_eq!(m.usage_buffered(), 0, "buffered rows of the session go too");
    m.observe(&ev("kept", 5_000, Kind::TurnEnd));
    assert_eq!((rows(&m, "usage_ledger", "gone"), rows(&m, "usage_ledger", "kept")), (0, 1));
    m.clear().unwrap();
    assert_eq!(rows(&m, "usage_ledger", "kept"), 1, "a memory reset keeps the accounting");
}
