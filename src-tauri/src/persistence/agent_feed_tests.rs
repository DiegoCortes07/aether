//! Cursor persistence only; the feeding behavior is tested in crate::agent_feed::tests.
//! All assertions use Memory's public interface, never SQL.
use super::agent_digest::{AgentDigestInput, AgentDigestPolicy, SourcePointer};
use super::agent_feed::*;
use super::{AutonomySettings, EngineSettings, Memory, DB_FILE};
use crate::agent_digest::extract::{Confidence, Record, Source};

const NOW: u64 = 4_000_000_000;
const SECRET: &str = "sk-syntheticCredential987654321";

fn cursor(next_line: u64, page: u32) -> FeedCursor {
    FeedCursor { next_line, reader_cursor: format!("{{\"page\":{page}}}"), updated_at: NOW }
}
fn get(m: &Memory, source: Source, session: &str, actor: Option<&str>) -> Option<FeedCursor> {
    m.agent_feed_cursor_get(source, session, actor).unwrap()
}

#[test]
fn agent_feed_cursor_roundtrips_replaces_and_reopens() {
    let dir = std::env::temp_dir().join(format!("agent-radar-memory-test-agent-feed-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(DB_FILE);
    {
        let m = Memory::open(&path).unwrap();
        assert_eq!(get(&m, Source::Claude, "session-a", None), None);
        m.agent_feed_cursor_set(Source::Claude, "session-a", None, &cursor(7, 1)).unwrap();
        assert_eq!(get(&m, Source::Claude, "session-a", None), Some(cursor(7, 1)));
        // The stream's whole record is replaced, including a smaller line index and the timestamp.
        let newer = FeedCursor { updated_at: NOW + 5, ..cursor(3, 2) };
        m.agent_feed_cursor_set(Source::Claude, "session-a", None, &newer).unwrap();
        assert_eq!(get(&m, Source::Claude, "session-a", None), Some(newer));
    }
    {
        let m = Memory::open(&path).unwrap();
        assert_eq!(get(&m, Source::Claude, "session-a", None), Some(FeedCursor { updated_at: NOW + 5, ..cursor(3, 2) }));
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn agent_feed_cursor_rejects_reader_cursor_text_outside_the_native_keys() {
    // A non-native PageReader could try to smuggle transcript text into `reader_cursor`. Only the
    // native ReadCursor keys are accepted, so nothing free-form can reach the database.
    let m = Memory::open_in_memory().unwrap();
    let good = FeedCursor {
        next_line: 4,
        reader_cursor: "{\"source\":\"claude\",\"kind\":\"read\",\"session_id\":\"s\",\"actor_id\":null,\"offset\":40,\"prefix_hash\":\"abc\"}".into(),
        updated_at: NOW,
    };
    m.agent_feed_cursor_set(Source::Claude, "session-a", None, &good).unwrap();
    for bad in [
        format!("{{\"note\":\"hello transcript text {SECRET}\",\"page\":1}}"),
        format!("{{\"source\":\"claude\",\"note\":\"{SECRET}\"}}"),
        "{\"page\":1,\"note\":\"x\"}".to_string(),
        format!("{{\"content\":\"{SECRET}\"}}"),
        // An empty object carries no text, but it is not a native cursor either: refuse it so
        // "only the native keys" is literally true.
        "{}".to_string(),
    ] {
        let bad = FeedCursor { reader_cursor: bad.clone(), ..good.clone() };
        assert_eq!(m.agent_feed_cursor_set(Source::Claude, "session-a", None, &bad), Err(INVALID_CURSOR.into()), "{bad:?}");
        assert_eq!(get(&m, Source::Claude, "session-a", None), Some(good.clone()), "a rejected cursor must not replace the previous one");
    }
    // The reader's own paging shape keeps working (the feed's fakes use it).
    m.agent_feed_cursor_set(Source::Claude, "session-a", None, &cursor(4, 2)).unwrap();
    assert_eq!(get(&m, Source::Claude, "session-a", None), Some(cursor(4, 2)));
}

#[test]
fn agent_feed_cursor_streams_are_isolated_by_source_session_and_actor() {
    let m = Memory::open_in_memory().unwrap();
    m.agent_feed_cursor_set(Source::Claude, "session-a", None, &cursor(1, 1)).unwrap();
    m.agent_feed_cursor_set(Source::Claude, "session-a", Some("actor-a"), &cursor(2, 2)).unwrap();
    m.agent_feed_cursor_set(Source::Codex, "session-a", None, &cursor(3, 3)).unwrap();
    m.agent_feed_cursor_set(Source::Claude, "session-b", None, &cursor(4, 4)).unwrap();
    assert_eq!(get(&m, Source::Claude, "session-a", None), Some(cursor(1, 1)));
    assert_eq!(get(&m, Source::Claude, "session-a", Some("actor-a")), Some(cursor(2, 2)));
    assert_eq!(get(&m, Source::Codex, "session-a", None), Some(cursor(3, 3)));
    assert_eq!(get(&m, Source::Claude, "session-b", None), Some(cursor(4, 4)));
    assert_eq!(get(&m, Source::Claude, "session-a", Some("actor-b")), None);
    assert_eq!(get(&m, Source::Codex, "session-a", Some("actor-a")), None);
}

#[test]
fn agent_feed_cursor_numeric_boundaries_are_exact() {
    let m = Memory::open_in_memory().unwrap();
    let max = FeedCursor { next_line: i64::MAX as u64, updated_at: i64::MAX as u64, ..cursor(0, 1) };
    m.agent_feed_cursor_set(Source::Claude, "session-a", None, &max).unwrap();
    assert_eq!(get(&m, Source::Claude, "session-a", None), Some(max));
    let zero = cursor(0, 1);
    m.agent_feed_cursor_set(Source::Codex, "session-a", None, &zero).unwrap();
    assert_eq!(get(&m, Source::Codex, "session-a", None), Some(zero));
}

#[test]
fn agent_feed_cursor_invalid_input_is_rejected_without_echo_or_change() {
    let m = Memory::open_in_memory().unwrap();
    let good = cursor(5, 1);
    m.agent_feed_cursor_set(Source::Claude, "session-a", None, &good).unwrap();
    let long = format!("{{\"page\":\"{}\"}}", "x".repeat(READER_CURSOR_CHARS));
    // A native key, because invented keys are now refused: the size limit is still inclusive.
    let at_limit = format!("{{\"prefix_hash\":\"{}\"}}", "x".repeat(READER_CURSOR_CHARS - 18));
    assert_eq!(at_limit.chars().count(), READER_CURSOR_CHARS);
    let mut cases: Vec<(Source, String, Option<String>, FeedCursor)> = vec![];
    for source in [Source::Terminal, Source::Unknown] {
        cases.push((source, "session-a".into(), None, good.clone()));
    }
    for id in ["", " ", ".", "..", "bad\nid", "C:/private/session.jsonl", "..\\private", SECRET] {
        cases.push((Source::Claude, id.into(), None, good.clone()));
        cases.push((Source::Claude, "session-a".into(), Some(id.into()), good.clone()));
    }
    cases.push((Source::Claude, "界".repeat(257), None, good.clone()));
    cases.push((Source::Claude, "session-a".into(), Some("界".repeat(257)), good.clone()));
    cases.push((Source::Claude, "session-a".into(), None, FeedCursor { next_line: i64::MAX as u64 + 1, ..good.clone() }));
    cases.push((Source::Claude, "session-a".into(), None, FeedCursor { next_line: u64::MAX, ..good.clone() }));
    cases.push((Source::Claude, "session-a".into(), None, FeedCursor { updated_at: 0, ..good.clone() }));
    cases.push((Source::Claude, "session-a".into(), None, FeedCursor { updated_at: i64::MAX as u64 + 1, ..good.clone() }));
    for bad in ["", "not json", "{\"page\":", "[]", "null", "7", "\"text\"", long.as_str()] {
        cases.push((Source::Claude, "session-a".into(), None, FeedCursor { reader_cursor: bad.into(), ..good.clone() }));
    }
    for (source, session, actor, cursor) in cases {
        let err = m.agent_feed_cursor_set(source, &session, actor.as_deref(), &cursor).unwrap_err();
        assert_eq!(err, INVALID_CURSOR);
        assert!(!err.contains(SECRET));
        assert_eq!(get(&m, Source::Claude, "session-a", None), Some(good.clone()), "rejection must not change the stored cursor");
    }
    // The size limit is inclusive.
    m.agent_feed_cursor_set(Source::Claude, "session-b", None, &FeedCursor { reader_cursor: at_limit.clone(), ..good }).unwrap();
    assert_eq!(get(&m, Source::Claude, "session-b", None).unwrap().reader_cursor, at_limit);
}

#[test]
fn agent_feed_cursor_get_rejects_unpersistable_identity() {
    let m = Memory::open_in_memory().unwrap();
    for (source, session, actor) in [
        (Source::Terminal, "session-a", None), (Source::Unknown, "session-a", None),
        (Source::Claude, "", None), (Source::Claude, SECRET, None),
        (Source::Claude, "session-a", Some("bad/actor")), (Source::Claude, "session-a", Some(SECRET)),
    ] {
        assert_eq!(m.agent_feed_cursor_get(source, session, actor), Err(INVALID_CURSOR.to_owned()));
    }
}

fn insert_row(m: &Memory, sequence: u64) {
    let input = AgentDigestInput {
        pointer: SourcePointer { source: Source::Claude, session_id: "session-a".into(), actor_id: None,
            call_id: Some(format!("call-{sequence}")), sequence },
        timestamp_ms: NOW,
        record: Record { source: Source::Claude, session_id: "session-a".into(), call_id: Some(format!("call-{sequence}")),
            command: Some("cargo test".into()), exit_code: Some(1), errors: vec!["error: failed".into()],
            traces: vec![], files_modified: vec![], confidence: Confidence::Structured },
    };
    m.agent_store_insert(&input, NOW, AgentDigestPolicy::default()).unwrap();
}

#[test]
fn agent_feed_clear_removes_cursor_and_rows_but_keeps_audit_settings_roots() {
    let m = Memory::open_in_memory().unwrap();
    let settings = AutonomySettings { enabled: true, investigate: true, ..Default::default() };
    let engine = EngineSettings { engine: "agy".into(), fallback: false };
    m.set_settings(&settings, 10).unwrap();
    m.set_engine_settings(&engine, 11).unwrap();
    m.aether_add_root("C:/w/project", 12).unwrap();
    insert_row(&m, 0);
    m.agent_feed_cursor_set(Source::Claude, "session-a", None, &cursor(1, 1)).unwrap();
    m.agent_feed_cursor_set(Source::Codex, "session-b", Some("actor-a"), &cursor(2, 2)).unwrap();
    let audit = m.audit_list(100);
    assert_eq!(audit.len(), 3);
    assert_eq!(m.agent_store_rows(100).unwrap().len(), 1);
    m.clear().unwrap();
    assert_eq!(get(&m, Source::Claude, "session-a", None), None);
    assert_eq!(get(&m, Source::Codex, "session-b", Some("actor-a")), None);
    assert!(m.agent_store_rows(100).unwrap().is_empty());
    assert_eq!(m.audit_list(100), audit);
    assert_eq!(m.settings(), settings);
    assert_eq!(m.engine_settings(), engine);
    assert_eq!(m.aether_roots(), vec!["C:/w/project"]);
    // The table is still usable after clear.
    m.agent_feed_cursor_set(Source::Claude, "session-a", None, &cursor(9, 3)).unwrap();
    assert_eq!(get(&m, Source::Claude, "session-a", None), Some(cursor(9, 3)));
}

#[test]
fn agent_feed_cursor_pi_roundtrips_in_its_own_stream() {
    let m = Memory::open_in_memory().unwrap();
    let pi = FeedCursor {
        next_line: 9,
        reader_cursor: "{\"source\":\"pi\",\"kind\":\"read\",\"session_id\":\"session-a\",\"actor_id\":null,\"offset\":120,\"prefix_hash\":\"18446744073709551615\"}".into(),
        updated_at: NOW,
    };
    m.agent_feed_cursor_set(Source::Pi, "session-a", None, &pi).unwrap();
    assert_eq!(get(&m, Source::Pi, "session-a", None), Some(pi.clone()));
    assert_eq!(get(&m, Source::Claude, "session-a", None), None, "Pi shares no stream with Claude");
    assert_eq!(get(&m, Source::Codex, "session-a", None), None, "Pi shares no stream with Codex");
    // Terminal and Unknown stay refused.
    for source in [Source::Terminal, Source::Unknown] {
        assert_eq!(m.agent_feed_cursor_set(source, "session-a", None, &pi), Err(INVALID_CURSOR.into()));
    }
}
