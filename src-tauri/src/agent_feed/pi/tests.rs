//! The REAL `pi_transcript::TranscriptStore` over temp files; the shapes follow the Pi census (L28),
//! the content is synthetic. Assertions use Memory's public interface, never SQL.
use super::*;
use crate::agent_feed::{feed_once, Coverage, FeedOutcome, PAGE_CHARS, READER_UNAVAILABLE};
use crate::persistence::agent_digest::{AgentDigestPolicy, AgentDigestRow};
use crate::persistence::{Memory, DB_FILE};
use serde_json::json;
use std::path::PathBuf;

const NOW: u64 = 4_000_000_000;
const PI_SESSION: &str = "0198a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b";
const SECRET: &str = "sk-syntheticCredential987654321";

fn header(id: &str) -> String { json!({"type":"session","version":3,"id":id,"cwd":"C:/work/demo"}).to_string() }
fn call_line(id: &str, command: &str) -> String {
    json!({"type":"message","id":format!("c-{id}"),"message":{"role":"assistant","content":[
        {"type":"thinking","thinking":"private reasoning"},
        {"type":"toolCall","id":id,"name":"bash","arguments":{"command":command,"timeout":30}}]}}).to_string()
}
fn result_line(id: &str, text: &str, is_error: bool) -> String {
    json!({"type":"message","id":format!("r-{id}"),"message":{"role":"toolResult","toolCallId":id,"toolName":"bash",
        "isError":is_error,"content":[{"type":"text","text":text}],"durationMs":5}}).to_string()
}

/// Writes `<tmp>/sessions/<id>.jsonl` (header first) and returns the temp root and a store over it.
fn pi_store(id: &str, body: &[String]) -> (PathBuf, Arc<TranscriptStore>) {
    let root = std::env::temp_dir().join(format!("agent-feed-pi-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(root.join("sessions")).unwrap();
    let mut text = format!("{}\n", header(id));
    for line in body { text.push_str(line); text.push('\n'); }
    std::fs::write(root.join("sessions").join(format!("{id}.jsonl")), text).unwrap();
    let store = Arc::new(TranscriptStore::new(vec![root.join("sessions")]));
    (root, store)
}
fn feed(m: &Memory, r: &dyn PageReader, max_pages: usize) -> FeedOutcome {
    feed_once(m, r, Source::Pi, PI_SESSION, None, NOW, AgentDigestPolicy::default(), max_pages)
}
fn rows(m: &Memory) -> Vec<AgentDigestRow> { m.agent_store_rows(1000).unwrap() }

#[test]
fn agent_feed_pi_real_store_300_pairs_end_complete_with_no_duplicates() {
    const PAIRS: u64 = 300;
    let mut body = vec![];
    for n in 0..PAIRS {
        body.push(call_line(&format!("tc{n}"), &format!("echo {n}")));
        body.push(result_line(&format!("tc{n}"), &format!("error: failure {n}"), true));
    }
    let (root, store) = pi_store(PI_SESSION, &body);
    let source = PiSource::new(store.clone());

    // Precondition from the RAW store: several pages, one of them ending inside a line.
    let (mut cursor, mut pages_total, mut mid_line_ends) = (None, 0, 0);
    loop {
        let page = store.read(PI_SESSION, cursor, PAGE_CHARS).unwrap();
        pages_total += 1;
        if !page.content.ends_with('\n') && !page.eof { mid_line_ends += 1; }
        if page.eof { break; }
        cursor = page.next;
    }
    assert!(pages_total > 3, "fixture too small: {pages_total} pages");
    assert!(mid_line_ends > 0, "fixture never ends a page mid-line");

    let m = Memory::open_in_memory().unwrap();
    let first = feed(&m, &source, 2);
    assert_eq!((first.coverage, first.pages_read, first.reached_eof), (Coverage::Partial, 2, false));
    let saved = m.agent_feed_cursor_get(Source::Pi, PI_SESSION, None).unwrap().expect("a cursor after two pages");
    assert!(saved.next_line > 0 && saved.next_line <= first.lines_seen, "{saved:?} {first:?}");
    let after_first = rows(&m);
    assert!(!after_first.is_empty());

    let mut done = first;
    for _ in 0..40 {
        if done.coverage == Coverage::Complete { break; }
        done = feed(&m, &source, 2);
        assert_ne!(done.coverage, Coverage::Stalled, "{done:?}");
    }
    assert_eq!(done.coverage, Coverage::Complete);
    assert!(done.reached_eof);
    let all = rows(&m);
    assert_eq!(all.len() as u64, PAIRS, "every pair once, none lost");
    for old in &after_first { assert!(all.contains(old), "row lost or changed: {old:?}"); }
    let mut by_call = all.clone();
    by_call.sort_by_key(|r| r.pointer.sequence);
    for (n, row) in by_call.iter().enumerate() {
        let n = n as u64;
        // The header is not part of the filtered text: pair n is lines 2n (call) and 2n + 1 (result).
        assert_eq!(row.pointer.sequence, 2 * n + 1, "{row:?}");
        assert_eq!(row.pointer.call_id, Some(format!("tc{n}")));
        assert_eq!((row.pointer.source, row.pointer.session_id.as_str(), row.pointer.actor_id.as_deref()), (Source::Pi, PI_SESSION, None));
        assert_eq!(row.error_excerpt, format!("error: failure {n}"));
        assert_eq!(row.exit_code, None, "Pi has no explicit exit code");
        assert!(row.command_head.is_none() || row.command_head == Some(format!("echo {n}")), "wrong command: {row:?}");
    }
    assert!(by_call.iter().any(|r| r.command_head.is_some()));
    let mut ids: Vec<_> = all.iter().map(|r| r.pointer.call_id.clone()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len() as u64, PAIRS, "0 duplicates");

    let again = feed(&m, &source, 40);
    assert_eq!((again.coverage, again.reached_eof), (Coverage::Complete, true));
    assert_eq!(rows(&m), all, "a further pass adds nothing and changes nothing");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn agent_feed_pi_source_above_the_read_limit_is_limited_never_empty_or_unavailable() {
    let (root, store) = pi_store(PI_SESSION, &[call_line("big", "echo hi")]);
    // Same file grown past 16 MiB with one valid, oversized record.
    let path = root.join("sessions").join(format!("{PI_SESSION}.jsonl"));
    let filler = json!({"type":"custom","customType":"pad","content":"x".repeat(17 * 1024 * 1024)}).to_string();
    let mut text = std::fs::read_to_string(&path).unwrap();
    text.push_str(&filler);
    text.push('\n');
    std::fs::write(&path, text).unwrap();
    assert!(std::fs::metadata(&path).unwrap().len() > 16 * 1024 * 1024);
    assert_eq!(store.read(PI_SESSION, None, PAGE_CHARS).unwrap_err(), "session exceeds read limit");

    let source = PiSource::new(store);
    let page = source.read(PI_SESSION, None, None, PAGE_CHARS).unwrap();
    assert_eq!(page["state"], "limited");
    assert!(page["warnings"][0].as_str().unwrap().starts_with("sin datos"), "{page}");

    let m = Memory::open_in_memory().unwrap();
    let outcome = feed(&m, &source, 4);
    assert_eq!(outcome.coverage, Coverage::Limited);
    assert!(!outcome.reached_eof);
    assert_eq!((outcome.records_accepted, outcome.records_rejected, outcome.pages_read), (0, 0, 0));
    assert!(rows(&m).is_empty());
    std::fs::remove_dir_all(root).unwrap();
}

fn contains_bytes(hay: &[u8], needle: &str) -> bool { hay.windows(needle.len()).any(|w| w == needle.as_bytes()) }

#[test]
fn agent_feed_pi_database_bytes_hold_no_trace_of_a_planted_secret() {
    let body = vec![
        call_line("p1", &format!("curl --token {SECRET} https://example.test")),
        result_line("p1", &format!("error: token={SECRET} rejected"), true),
        call_line("p2", "cargo test"),
        result_line("p2", "error: plain failure", true),
    ];
    let (root, store) = pi_store(PI_SESSION, &body);
    let source = PiSource::new(store);
    let db_dir = std::env::temp_dir().join(format!("agent-feed-pi-db-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&db_dir).unwrap();
    let path = db_dir.join(DB_FILE);
    let scan = |stage: &str| {
        for entry in std::fs::read_dir(&db_dir).unwrap() {
            let bytes = std::fs::read(entry.unwrap().path()).unwrap();
            for needle in [SECRET, "sk-synth", "sk-"] {
                assert!(!contains_bytes(&bytes, needle), "{stage}: database bytes still contain {needle}");
            }
        }
    };
    {
        let m = Memory::open(&path).unwrap();
        let outcome = feed(&m, &source, 8);
        assert_eq!((outcome.records_accepted, outcome.coverage), (2, Coverage::Complete));
        let stored = rows(&m);
        assert_eq!(stored.len(), 2, "the rows must exist for the scan to mean anything");
        let first = stored.iter().find(|r| r.pointer.call_id.as_deref() == Some("p1")).unwrap();
        assert!(first.command_head.as_deref().unwrap().contains("[redacted]"), "{first:?}");
        assert!(first.error_excerpt.contains("[redacted]"), "{first:?}");
        scan("store open");
    }
    scan("store closed");
    std::fs::remove_dir_all(root).unwrap();
    std::fs::remove_dir_all(db_dir).unwrap();
}

#[test]
fn agent_feed_pi_actor_is_refused_and_other_reader_errors_stay_unavailable() {
    let (root, store) = pi_store(PI_SESSION, &[call_line("a", "ls"), result_line("a", "error: x", true)]);
    let source = PiSource::new(store);
    assert_eq!(source.read(PI_SESSION, Some("child"), None, PAGE_CHARS), Err(ACTOR_REFUSED.to_owned()));
    let m = Memory::open_in_memory().unwrap();
    let with_actor = feed_once(&m, &source, Source::Pi, PI_SESSION, Some("child"), NOW, AgentDigestPolicy::default(), 4);
    assert_eq!(with_actor.coverage, Coverage::Unavailable(READER_UNAVAILABLE));
    assert!(rows(&m).is_empty());
    let missing = feed_once(&m, &source, Source::Pi, "0198a1b2-0000-7e5f-8a9b-0c1d2e3f4a5b", None, NOW, AgentDigestPolicy::default(), 4);
    assert_eq!(missing.coverage, Coverage::Unavailable(READER_UNAVAILABLE));
    // A cursor that is not this stream's own is refused with the reader's stale wording, never a panic.
    for bad in [json!({"source":"claude","kind":"read","session_id":PI_SESSION,"actor_id":null,"offset":0,"prefix_hash":"1"}),
        json!({"source":"pi","kind":"read","session_id":"other","actor_id":null,"offset":0,"prefix_hash":"1"}),
        json!({"source":"pi","kind":"read","session_id":PI_SESSION,"actor_id":null,"offset":0,"prefix_hash":7})] {
        assert_eq!(source.read(PI_SESSION, None, Some(bad), PAGE_CHARS), Err("invalid read cursor".to_owned()));
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn agent_feed_pi_cursor_is_stored_in_the_native_key_shape_and_pages_end_on_a_line() {
    let mut body = vec![];
    for n in 0..120 {
        body.push(call_line(&format!("k{n}"), "echo"));
        body.push(result_line(&format!("k{n}"), "error: e", true));
    }
    let (root, store) = pi_store(PI_SESSION, &body);
    let source = PiSource::new(store);
    let page = source.read(PI_SESSION, None, None, 2_000).unwrap();
    assert_eq!(page["eof"], false);
    let next = page["next"].clone();
    for key in next.as_object().unwrap().keys() {
        assert!(["source", "kind", "session_id", "actor_id", "offset", "prefix_hash"].contains(&key.as_str()), "{key}");
    }
    assert_eq!(next["source"], "pi");
    assert!(page["content"].as_str().unwrap().ends_with('\n'), "a non-final page is realigned to a line end");
    let second = source.read(PI_SESSION, None, Some(next), 2_000).unwrap();
    assert_ne!(second["content"], page["content"]);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn agent_feed_pi_listing_pages_with_a_stable_order_and_a_next_cursor() {
    let root = std::env::temp_dir().join(format!("agent-feed-pi-list-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(root.join("sessions")).unwrap();
    let ids: Vec<String> = (1..=7).map(|n| format!("0198a1b2-000{n}-7e5f-8a9b-0c1d2e3f4a5b")).collect();
    let base = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000);
    for (n, id) in ids.iter().enumerate() {
        let path = root.join("sessions").join(format!("{id}.jsonl"));
        std::fs::write(&path, format!("{}\n", header(id))).unwrap();
        // 0001 and 0002 share the oldest timestamp: the id breaks the tie.
        let age = if n <= 1 { 0 } else { n as u64 };
        std::fs::File::options().write(true).open(&path).unwrap()
            .set_modified(base + std::time::Duration::from_secs(age * 10)).unwrap();
    }
    let source = PiSource::new(Arc::new(TranscriptStore::new(vec![root.join("sessions")])));
    let walk = || {
        let (mut seen, mut cursor, mut pages) = (vec![], None, 0);
        loop {
            let page = source.list(Source::Pi, cursor, 3).unwrap();
            pages += 1;
            assert_eq!((page["source"].as_str(), page["state"].as_str()), (Some("pi"), Some("available")));
            for row in page["sessions"].as_array().unwrap() {
                assert!(row["updatedMs"].as_u64().unwrap() > 0);
                assert!(row["actorId"].is_null(), "children are their own sessions");
                seen.push(row["id"].as_str().unwrap().to_owned());
            }
            match page["next"].clone() { n if n.is_object() => cursor = Some(n), _ => break }
        }
        (seen, pages)
    };
    let (first, pages) = walk();
    assert_eq!(pages, 3);
    let mut expected: Vec<String> = ids.iter().rev().take(5).cloned().collect();
    expected.extend([ids[0].clone(), ids[1].clone()]);
    assert_eq!(first, expected, "newest first, id ascending on ties, every session once");
    assert_eq!(walk().0, first, "the order is stable across calls");
    for limit in [0, 51] { assert!(source.list(Source::Pi, None, limit).is_err()); }
    assert!(source.list(Source::Pi, Some(json!({"source":"claude","kind":"list","skip":0})), 3).is_err());
    assert!(source.list(Source::Pi, Some(json!({"source":"pi","kind":"list","skip":99})), 3).is_err());
    assert!(source.list(Source::Claude, None, 3).is_err());
    assert_eq!(source.list(Source::Pi, None, 50).unwrap()["sessions"].as_array().unwrap().len(), 7);
    std::fs::remove_dir_all(root).unwrap();
    let empty = PiSource::new(Arc::new(TranscriptStore::new(vec![])));
    let page = empty.list(Source::Pi, None, 50).unwrap();
    assert_eq!((page["state"].as_str(), page["sessions"].as_array().unwrap().len(), page["next"].is_null()), (Some("empty"), 0, true));
}
