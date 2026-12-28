use super::*;
use crate::aether::compute::store::Store;
use rusqlite::Connection;
use serde_json::Value;
use std::fs;
use std::path::PathBuf;

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("aether-notices-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn open(&self) -> Store {
        Store::open(&self.0).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn notice(db: &Connection, project: &str, run: &str, revision: u64, recipe: &str,
    old_phase: &str, phase: &str, outcome: Option<&str>, old_receipt: Option<&Value>,
    receipt: Option<&str>, at: u64) {
    record_typed(db, project, run, revision, recipe, old_phase, phase, outcome, old_receipt, receipt, at).unwrap();
}

fn count(db: &Connection) -> u64 {
    db.query_row("SELECT count(*) FROM compute_notices", [], |row| row.get(0)).unwrap()
}

#[test]
fn pages_are_ordered_and_seen_through_never_consumes_later_arrivals() {
    let dir = Fixture::new();
    let mut db = dir.open();
    let project = db.project("repo-one").unwrap();
    let conn = &db.conn;
    notice(conn, &project, "a1", 4, "full", "active", "ended", Some("passed"), None, None, 10);
    notice(conn, &project, "a2", 7, "release", "active", "ended", Some("failed"), None, None, 20);

    let page = command(&mut db, Some(&project), "").unwrap();
    assert!(page.find("#1").unwrap() < page.find("#2").unwrap());
    assert!(page.contains("/ausencia avisos visto 2"));

    notice(&db.conn, &project, "a3", 9, "full", "active", "ended", Some("cancelled"), None, None, 30);
    command(&mut db, Some(&project), "visto 2").unwrap();
    assert_eq!(unread(&db, Some(&project)).unwrap(), 1);

    drop(db);
    let reopened = dir.open();
    assert_eq!(unread(&reopened, Some(&project)).unwrap(), 1);
    let mut reopened = dir.open();
    assert!(command(&mut reopened, Some(&project), "").unwrap().contains("#3"));
}

#[test]
fn quota_and_unknown_observations_do_not_become_finished_notices() {
    let conn = Connection::open_in_memory().unwrap();
    let project = "a".repeat(64);
    let quota = r#"{"state":"waiting","reason":"quota"}"#;
    let not_quota = r#"{"state":"waiting","reason":"user"}"#;
    notice(&conn, &project, "a01", 3, "codex-agent", "offered", "active", None, None, Some(quota), 1);
    notice(&conn, &project, "a01", 4, "codex-agent", "active", "active", None,
        Some(&serde_json::json!({"state":"waiting","reason":"quota"})), Some(quota), 2);
    notice(&conn, &project, "a02", 5, "codex-agent", "offered", "active", None, None, Some(not_quota), 3);
    notice(&conn, &project, "a03", 6, "full", "offered", "uncertain", None, None, None, 4);
    notice(&conn, &project, "a04", 7, "full", "active", "ended", Some("incomplete"), None, None, 5);
    let mut kinds = Vec::new();
    let mut statement = conn.prepare("SELECT kind FROM compute_notices ORDER BY seq").unwrap();
    let rows = statement.query_map([], |row| row.get::<_, String>(0)).unwrap();
    for row in rows { kinds.push(row.unwrap()); }
    assert_eq!(kinds, vec!["quota".to_owned(), "uncertain".to_owned(), "incomplete".to_owned()]);
}

#[test]
fn repeated_observation_is_once_only_and_projects_have_independent_cursors() {
    let dir = Fixture::new();
    let mut db = dir.open();
    let first = db.project("repo-one").unwrap();
    let second = db.project("repo-two").unwrap();
    notice(&db.conn, &first, "a4", 8, "full", "active", "ended", Some("passed"), None, None, 10);
    notice(&db.conn, &first, "a4", 8, "full", "active", "ended", Some("passed"), None, None, 10);
    notice(&db.conn, &second, "b4", 8, "release", "active", "ended", Some("failed"), None, None, 11);
    assert_eq!(unread(&db, Some(&first)).unwrap(), 1);
    assert_eq!(unread(&db, Some(&second)).unwrap(), 1);

    command(&mut db, Some(&first), "visto 1").unwrap();
    assert_eq!(unread(&db, Some(&first)).unwrap(), 0);
    assert_eq!(unread(&db, Some(&second)).unwrap(), 1);
    assert_eq!(unread(&db, None).unwrap(), 1);
    let global = command(&mut db, None, "").unwrap();
    assert!(!global.contains("#1"), "project-seen rows are not resurfaced globally");
    assert!(global.contains("#2"));
    assert!(global.contains("b4") && global.contains(&second[..12]));
    command(&mut db, None, "visto 2").unwrap();
    assert_eq!(unread(&db, Some(&second)).unwrap(), 0, "global seen-through applies to included rows");
}

#[test]
fn a_notice_and_schema_creation_roll_back_with_the_observation_transaction() {
    let conn = Connection::open_in_memory().unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    notice(&tx, &"b".repeat(64), "b0", 2, "full", "active", "ended", Some("failed"), None, None, 5);
    assert_eq!(count(&tx), 1);
    tx.rollback().unwrap();
    assert!(!table_exists(&conn).unwrap());
}

#[test]
fn only_the_first_twenty_unread_rows_are_eligible_for_seen_through() {
    let dir = Fixture::new();
    let mut db = dir.open();
    let project = db.project("repo-one").unwrap();
    for n in 0..21 {
        notice(&db.conn, &project, &format!("{n:032x}"), n + 1, "full", "active", "ended", Some("passed"), None, None, n + 1);
    }
    assert!(command(&mut db, Some(&project), "visto 21").is_err());
    assert_eq!(unread(&db, Some(&project)).unwrap(), 21);
}
