use super::*;

const V: u32 = 1;
const SCOPE: u64 = 7;

/// Adds `pairs` user/aether exchanges and returns every row id in order.
fn chat(db: &Memory, id: &str, pairs: usize) -> Vec<i64> {
    for n in 0..pairs {
        db.conversation_add_turn(id, "user", &format!("question {n}"), 1).unwrap();
        db.conversation_add_turn(id, "aether", &format!("answer {n}"), 2).unwrap();
    }
    db.conversation_turns(id, 1000).iter().map(|t| t.id).collect()
}

fn record(first: i64, last: i64, text: &str) -> SynthesisRecord {
    SynthesisRecord {
        first_turn: first, last_turn: last, kept_turn: last, previous: None, text: text.into(),
        sources: vec![first, last], mode: "semantic".into(), provider: Some("deepseek".into()),
        model: Some("chat".into()), input_tokens: Some(100), output_tokens: Some(20), elapsed_ms: 50,
    }
}

fn revision(db: &Memory, id: &str, through: i64) -> SourceRevision {
    db.memory_rows(id, SCOPE, 0, through, 1000).unwrap().1
}

#[test]
fn memory_rows_are_ordered_and_carry_evidence_of_their_scope_only() {
    let db = Memory::open_in_memory().unwrap();
    let ids = chat(&db, "a", 2);
    // save_exchange only binds the newest user row, so seed older receipts directly.
    let receipt = |user: i64, answer: i64, scope: u64, outcome: &str| {
        let reads = serde_json::to_string(&[ReadReceipt { tool: "read".into(), source: "lib.rs".into(), outcome: outcome.into() }]).unwrap();
        db.conn.lock().unwrap().execute(
            "INSERT INTO aether_chat_events(user_turn,answer_turn,scope,requested,answered,reads) VALUES (?1,?2,?3,'','',?4)",
            params![user, answer, scope as i64, reads],
        ).unwrap();
    };
    receipt(ids[0], ids[1], SCOPE, "42 lines");
    receipt(ids[2], ids[3], u64::MAX, "other scope");

    let (rows, rev) = db.memory_rows("a", SCOPE, 0, ids[3], 100).unwrap();
    let shape: Vec<(i64, &str)> = rows.iter().map(|r| (r.id, r.role.as_str())).collect();
    assert_eq!(shape, vec![(ids[0], "user"), (ids[0], "evidence"), (ids[1], "aether"), (ids[2], "user"), (ids[3], "aether")]);
    assert_eq!(rows[1].text, "read lib.rs: 42 lines");
    assert!(rows.iter().all(|r| !r.text.contains("other scope")));
    assert_eq!(rev, SourceRevision { through: ids[3], rows: 4 });

    let (other, _) = db.memory_rows("a", u64::MAX, 0, ids[3], 100).unwrap();
    assert!(other.iter().any(|r| r.role == "evidence" && r.text.contains("other scope")));
    assert!(other.iter().all(|r| !r.text.contains("42 lines")));

    let (window, rev) = db.memory_rows("a", SCOPE, ids[1], ids[2], 100).unwrap();
    assert_eq!(window.iter().map(|r| r.id).collect::<Vec<_>>(), vec![ids[2]]);
    assert_eq!(rev.rows, 3);
    // The limit counts transcript rows; evidence rides along with its user row.
    let capped = db.memory_rows("a", SCOPE, 0, ids[3], 2).unwrap().0;
    assert_eq!(capped.iter().map(|r| r.role.as_str()).collect::<Vec<_>>(), vec!["user", "evidence", "aether"]);
}

#[test]
fn memory_rows_cut_long_text() {
    let db = Memory::open_in_memory().unwrap();
    db.conversation_add_turn("a", "user", &"x".repeat(9000), 1).unwrap();
    let id = db.conversation_last_user_turn_id("a").unwrap().unwrap();
    assert_eq!(db.memory_rows("a", SCOPE, 0, id, 10).unwrap().0[0].text.chars().count(), 4000);
}

#[test]
fn work_state_round_trips_and_ignores_other_versions_and_scopes() {
    let db = Memory::open_in_memory().unwrap();
    let ids = chat(&db, "a", 1);
    let rev = revision(&db, "a", ids[1]);
    assert_eq!(db.work_state_load("a", SCOPE, V), None);
    assert!(db.work_state_store("a", SCOPE, V, "{\"k\":1}", &rev, 5));
    assert_eq!(db.work_state_load("a", SCOPE, V), Some((ids[1], "{\"k\":1}".to_string())));
    assert_eq!(db.work_state_load("a", SCOPE, V + 1), None);
    assert_eq!(db.work_state_load("a", SCOPE + 1, V), None);
    assert_eq!(db.work_state_load("b", SCOPE, V), None);
    assert!(db.work_state_store("a", SCOPE, V, "{\"k\":2}", &rev, 6));
    assert_eq!(db.work_state_load("a", SCOPE, V).unwrap().1, "{\"k\":2}");
    assert!(!db.work_state_store("a", SCOPE, V, &"x".repeat(64 * 1024 + 1), &rev, 7));
    assert_eq!(db.work_state_load("a", SCOPE, V).unwrap().1, "{\"k\":2}");
}

#[test]
fn a_late_write_cannot_resurrect_a_deleted_row() {
    let db = Memory::open_in_memory().unwrap();
    let ids = chat(&db, "a", 2);
    let (_, rev) = db.memory_rows("a", SCOPE, 0, ids[3], 100).unwrap();
    db.conversation_undo("a").unwrap();
    assert!(!db.work_state_store("a", SCOPE, V, "{}", &rev, 5));
    assert_eq!(db.work_state_load("a", SCOPE, V), None);
    assert!(db.synthesis_store("a", SCOPE, V, &record(ids[0], ids[1], "t [t1]"), &rev, 5).is_none());
    assert!(db.syntheses_valid("a", SCOPE, V, i64::MAX).is_empty());
    // A fresh read of what remains can be stored.
    let fresh = revision(&db, "a", ids[1]);
    assert!(db.work_state_store("a", SCOPE, V, "{}", &fresh, 6));
}

#[test]
fn undo_forgets_what_covers_the_deleted_row_and_keeps_older_derivations() {
    let db = Memory::open_in_memory().unwrap();
    let ids = chat(&db, "a", 2);
    assert!(db.work_state_store("a", SCOPE, V, "{}", &revision(&db, "a", ids[1]), 1));
    db.synthesis_store("a", SCOPE, V, &record(ids[0], ids[1], "old"), &revision(&db, "a", ids[1]), 1).unwrap();
    db.synthesis_store("a", SCOPE, V, &record(ids[2], ids[3], "new"), &revision(&db, "a", ids[3]), 2).unwrap();
    db.conversation_undo("a").unwrap();
    assert_eq!(db.work_state_load("a", SCOPE, V).map(|s| s.0), Some(ids[1]));
    let kept = db.syntheses_valid("a", SCOPE, V, i64::MAX);
    assert_eq!(kept.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(), vec!["old"]);

    // A state that already covered the deleted row disappears with it.
    let ids = chat(&db, "b", 2);
    assert!(db.work_state_store("b", SCOPE, V, "{}", &revision(&db, "b", ids[3]), 1));
    db.conversation_undo("b").unwrap();
    assert_eq!(db.work_state_load("b", SCOPE, V), None);
}

#[test]
fn syntheses_are_ordered_and_discards_carry_no_text() {
    let db = Memory::open_in_memory().unwrap();
    let ids = chat(&db, "a", 3);
    let rev = revision(&db, "a", ids[5]);
    let later = db.synthesis_store("a", SCOPE, V, &record(ids[2], ids[3], "second [t3]"), &rev, 1).unwrap();
    let first = db.synthesis_store("a", SCOPE, V, &record(ids[0], ids[1], "first [t1]"), &rev, 2).unwrap();
    assert!(db.synthesis_discard("a", SCOPE, V, ids[4], ids[5], "no citations", Some("deepseek"), Some("chat"), 30, 3));

    let valid = db.syntheses_valid("a", SCOPE, V, ids[5]);
    assert_eq!(valid.iter().map(|s| s.id).collect::<Vec<_>>(), vec![first, later]);
    assert_eq!(valid[0].sources, vec![ids[0], ids[1]]);
    assert_eq!(valid[0].provider.as_deref(), Some("deepseek"));
    assert_eq!(valid[0].model.as_deref(), Some("chat"));
    assert_eq!(db.syntheses_valid("a", SCOPE, V, ids[1]).len(), 1);
    assert!(db.syntheses_valid("a", SCOPE, V + 1, ids[5]).is_empty());
    assert!(db.syntheses_valid("a", SCOPE + 1, V, ids[5]).is_empty());
    assert_eq!(db.synthesis_stats("a", SCOPE), (2, 1, 200, 40));
    assert_eq!(db.synthesis_stats("a", SCOPE + 1), (0, 0, 0, 0));

    let (text, sources, status, reason): (String, String, String, String) = db.conn.lock().unwrap().query_row(
        "SELECT text, sources, status, discard_reason FROM aether_memory_syntheses WHERE status='discarded'", [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    ).unwrap();
    assert_eq!((text.as_str(), sources.as_str(), status.as_str(), reason.as_str()), ("", "[]", "discarded", "no citations"));
}

#[test]
fn synthesis_store_refuses_oversize_text_and_ranges_beyond_the_revision() {
    let db = Memory::open_in_memory().unwrap();
    let ids = chat(&db, "a", 2);
    let rev = revision(&db, "a", ids[1]);
    assert!(db.synthesis_store("a", SCOPE, V, &record(ids[0], ids[1], &"x".repeat(8 * 1024 + 1)), &rev, 1).is_none());
    assert!(db.synthesis_store("a", SCOPE, V, &record(ids[0], ids[2], "beyond"), &rev, 1).is_none());
    assert!(db.synthesis_store("a", SCOPE, V, &record(ids[1], ids[0], "inverted"), &rev, 1).is_none());
    assert!(db.syntheses_valid("a", SCOPE, V, i64::MAX).is_empty());
    assert_eq!(db.synthesis_stats("a", SCOPE), (0, 0, 0, 0));
    assert!(db.synthesis_store("a", SCOPE, V, &record(ids[0], ids[1], &"x".repeat(8 * 1024)), &rev, 1).is_some());
}

#[test]
fn a_fork_inherits_no_derived_memory() {
    let db = Memory::open_in_memory().unwrap();
    let ids = chat(&db, "a", 3);
    let rev = revision(&db, "a", ids[5]);
    assert!(db.work_state_store("a", SCOPE, V, "{}", &rev, 1));
    db.synthesis_store("a", SCOPE, V, &record(ids[0], ids[1], "past [t1]"), &rev, 1).unwrap();
    db.conversation_fork("a", ids[3], "child", 9).unwrap();
    assert_eq!(db.work_state_load("child", SCOPE, V), None);
    assert!(db.syntheses_valid("child", SCOPE, V, i64::MAX).is_empty());
    assert_eq!(db.synthesis_stats("child", SCOPE), (0, 0, 0, 0));
    // The parent keeps its own.
    assert!(db.work_state_load("a", SCOPE, V).is_some());
    assert_eq!(db.syntheses_valid("a", SCOPE, V, i64::MAX).len(), 1);
}

#[test]
fn derived_memory_of_one_chat_is_invisible_to_another() {
    let db = Memory::open_in_memory().unwrap();
    let a = chat(&db, "a", 1);
    let b = chat(&db, "b", 1);
    assert!(db.work_state_store("a", SCOPE, V, "{}", &revision(&db, "a", a[1]), 1));
    assert_eq!(db.work_state_load("b", SCOPE, V), None);
    // A revision read from one chat cannot be stored into another.
    assert!(!db.work_state_store("b", SCOPE, V, "{}", &revision(&db, "a", a[1]), 1));
    assert_eq!(db.work_state_load("b", SCOPE, V), None);
    assert_eq!(b.len(), 2);
}

#[test]
fn recall_is_newest_first_before_the_cut_and_turn_text_reads_one_row() {
    let db = Memory::open_in_memory().unwrap();
    let ids = chat(&db, "a", 3);
    db.conversation_add_turn("a", "user", &"y".repeat(5000), 3).unwrap();
    let rows = db.recall_rows("a", ids[4], 10);
    assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), vec![ids[3], ids[2], ids[1], ids[0]]);
    assert_eq!(rows[0].text, "answer 1");
    assert_eq!(db.recall_rows("a", ids[4], 2).len(), 2);
    assert!(db.recall_rows("a", ids[0], 10).is_empty());
    assert!(db.recall_rows("b", ids[4], 10).is_empty());
    let last = db.conversation_last_user_turn_id("a").unwrap().unwrap();
    assert_eq!(db.recall_rows("a", last + 1, 1)[0].text.chars().count(), 2000);
    assert_eq!(db.turn_text("a", ids[2]).as_deref(), Some("question 1"));
    assert_eq!(db.turn_text("b", ids[2]), None);
    assert_eq!(db.turn_text("a", last + 100), None);
}
