use super::ledger::*;
use super::*;

fn scratch(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("agent-radar-ledger-test-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn ledger_rows(m: &Memory) -> Vec<AuditEntry> {
    m.audit_list(10_000).into_iter().filter(|a| a.action_kind == "ledger_mark").collect()
}

#[test]
fn an_empty_ledger_counts_zero() {
    let m = Memory::open_in_memory().unwrap();
    assert_eq!(m.ledger_count(), 0);
}

#[test]
fn a_mark_counts_once_per_reference_whatever_the_kind_or_the_time() {
    let m = Memory::open_in_memory().unwrap();
    assert_eq!(m.ledger_mark("blocked", "blocked:s1", 1_000).unwrap(), Mark { counted: true, total: 1 });
    assert_eq!(m.ledger_mark("blocked", "blocked:s1", 2_000).unwrap(), Mark { counted: false, total: 1 }, "same row again");
    assert_eq!(m.ledger_mark("red", "blocked:s1", 3_000).unwrap(), Mark { counted: false, total: 1 }, "the reference is the identity");
    assert_eq!(m.ledger_mark("finished", "finished:s2:5", 4_000).unwrap(), Mark { counted: true, total: 2 });
    assert_eq!(m.ledger_count(), 2);
    let first: (String, i64) = m.conn.lock().unwrap()
        .query_row("SELECT kind, ts FROM decision_ledger WHERE reference = 'blocked:s1'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!(first, ("blocked".to_string(), 1_000), "a repeat never rewrites the first mark");
}

#[test]
fn the_ledger_keeps_only_a_kind_a_reference_and_a_time() {
    let m = Memory::open_in_memory().unwrap();
    m.ledger_mark("red", "quota:claude:5 hours:99", 7).unwrap();
    let conn = m.conn.lock().unwrap();
    let mut stmt = conn.prepare("SELECT name FROM pragma_table_info('decision_ledger') ORDER BY cid").unwrap();
    let columns: Vec<String> = stmt.query_map([], |r| r.get(0)).unwrap().flatten().collect();
    assert_eq!(columns, vec!["reference", "kind", "ts"]);
}

#[test]
fn each_new_mark_is_one_audit_row_and_a_repeat_or_a_refusal_adds_none() {
    let m = Memory::open_in_memory().unwrap();
    m.ledger_mark("blocked", "blocked:s1", 1_000).unwrap();
    let rows = ledger_rows(&m);
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!((row.timestamp, row.approved_by_user, row.execution_status.as_str(), row.target_session.clone()), (1_000, true, "ok", None));
    let payload: serde_json::Value = serde_json::from_str(&row.payload).unwrap();
    assert_eq!(payload, serde_json::json!({ "kind": "blocked", "reference": "blocked:s1" }), "nothing but the two fields");
    m.ledger_mark("blocked", "blocked:s1", 2_000).unwrap();
    assert!(m.ledger_mark("nope", "x", 3_000).is_err());
    assert_eq!(ledger_rows(&m).len(), 1);
}

#[test]
fn only_known_kinds_and_plain_bounded_references_are_accepted() {
    let m = Memory::open_in_memory().unwrap();
    for kind in KINDS {
        assert!(m.ledger_mark(kind, &format!("{kind}:ok"), 1).unwrap().counted, "{kind}");
    }
    assert_eq!(m.ledger_count(), 4);
    let long = "x".repeat(MAX_REFERENCE_CHARS);
    assert!(m.ledger_mark("red", &long, 1).unwrap().counted, "exactly the limit");
    let too_long = "x".repeat(MAX_REFERENCE_CHARS + 1);
    let bad: Vec<(&str, &str)> = vec![
        ("", "a"), ("Red", "a"), ("blocked ", "a"), ("other", "a"), ("receipts", "a"),
        ("red", ""), ("red", "   "), ("red", "a\nb"), ("red", "a\u{7}b"), ("red", "a\tb"), ("red", &too_long),
    ];
    for (kind, reference) in bad {
        assert_eq!(m.ledger_mark(kind, reference, 2), Err(INVALID_INPUT.to_string()), "{kind:?} {reference:?}");
    }
    assert_eq!(m.ledger_count(), 5, "refusals counted nothing");
}

#[test]
fn a_script_cannot_grow_the_ledger_without_bound_but_an_old_mark_still_answers() {
    let m = Memory::open_in_memory().unwrap();
    for i in 0..MAX_MARKS {
        assert!(m.ledger_mark("finished", &format!("finished:s{i}:1"), i).unwrap().counted);
    }
    assert_eq!(m.ledger_count(), MAX_MARKS);
    assert_eq!(m.ledger_mark("finished", "finished:one-too-many", 1), Err(INVALID_INPUT.to_string()));
    assert_eq!(m.ledger_count(), MAX_MARKS);
    assert_eq!(m.ledger_mark("finished", "finished:s0:1", 5).unwrap(), Mark { counted: false, total: MAX_MARKS }, "a repeat is not a growth");
}

#[test]
fn wiping_the_local_memory_empties_the_ledger_and_keeps_the_audit_log() {
    let m = Memory::open_in_memory().unwrap();
    m.ledger_mark("red", "loop:s1", 1).unwrap();
    m.ledger_mark("blocked", "blocked:s1", 2).unwrap();
    m.clear().unwrap();
    assert_eq!(m.ledger_count(), 0);
    assert_eq!(ledger_rows(&m).len(), 2, "the log of what was done survives, as for every other action");
    assert!(m.ledger_mark("red", "loop:s1", 3).unwrap().counted, "a wiped mark can be made again");
}

#[test]
fn marks_survive_a_reopen_and_leave_the_settings_alone() {
    let dir = scratch("reopen");
    let path = dir.join("memory.db");
    let on = AutonomySettings { enabled: true, ..Default::default() };
    {
        let m = Memory::open(&path).unwrap();
        m.set_settings(&on, 1).unwrap();
        m.ledger_mark("blocked", "blocked:s1", 5).unwrap();
    }
    let m = Memory::open(&path).unwrap();
    assert_eq!(m.ledger_count(), 1);
    assert_eq!(m.ledger_mark("blocked", "blocked:s1", 9).unwrap(), Mark { counted: false, total: 1 });
    assert_eq!(m.settings(), on);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_mark_serializes_with_the_names_the_window_reads() {
    let v = serde_json::to_value(Mark { counted: true, total: 3 }).unwrap();
    assert_eq!(v, serde_json::json!({ "counted": true, "total": 3 }));
}
