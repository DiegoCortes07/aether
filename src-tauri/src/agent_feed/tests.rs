//! Synthetic pages through an injected reader; no real session, path or clock is touched.
//! Assertions use Memory's public interface (rows and cursor readback), never SQL.
use super::*;
use crate::agent_digest::extract::Source;
use crate::persistence::agent_digest::{AgentDigestPolicy, AgentDigestRow};
use crate::persistence::agent_feed::FeedCursor;
use crate::persistence::Memory;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::VecDeque;

const NOW: u64 = 4_000_000_000;
const SESSION: &str = "session-a";
const SECRET: &str = "sk-syntheticCredential987654321";
const STALE: &str = "invalid or stale cursor";

#[derive(Clone, Debug, PartialEq)]
struct Call { session: String, actor: Option<String>, cursor: Option<Value>, page_chars: usize }

/// Page `i` is `pages[i]`; its cursor is `{"page": i}`. Only the last page is EOF.
struct Fake {
    pages: Vec<String>,
    state: &'static str,
    /// Popped once per read: `None` proceeds, `Some(e)` fails that read. Empty proceeds.
    script: RefCell<VecDeque<Option<String>>>,
    always: Option<String>,
    calls: RefCell<Vec<Call>>,
}
impl Fake {
    fn new(pages: &[String]) -> Self {
        Self { pages: pages.to_vec(), state: "available", script: RefCell::new(VecDeque::new()), always: None, calls: RefCell::new(vec![]) }
    }
    fn with_state(mut self, state: &'static str) -> Self { self.state = state; self }
    fn scripted(self, script: &[Option<&str>]) -> Self {
        *self.script.borrow_mut() = script.iter().map(|s| s.map(str::to_owned)).collect();
        self
    }
    fn always(mut self, error: &str) -> Self { self.always = Some(error.into()); self }
    fn calls(&self) -> Vec<Call> { std::mem::take(&mut *self.calls.borrow_mut()) }
    fn cursors(&self) -> Vec<Option<Value>> { self.calls().into_iter().map(|c| c.cursor).collect() }
}
impl PageReader for Fake {
    fn read(&self, session_id: &str, actor_id: Option<&str>, cursor: Option<Value>, page_chars: usize) -> Result<Value, String> {
        self.calls.borrow_mut().push(Call { session: session_id.into(), actor: actor_id.map(str::to_owned), cursor: cursor.clone(), page_chars });
        if let Some(error) = &self.always { return Err(error.clone()); }
        if let Some(Some(error)) = self.script.borrow_mut().pop_front() { return Err(error); }
        if self.state != "available" {
            return Ok(json!({"source":"claude","sessionId":session_id,"state":self.state,"content":"","next":null,"eof":false,
                "warnings":["sin datos: synthetic"]}));
        }
        let index = cursor.map_or(0, |c| c["page"].as_u64().unwrap_or(u64::MAX) as usize);
        let Some(content) = self.pages.get(index) else { return Err(STALE.into()) };
        let eof = index + 1 == self.pages.len();
        let next = if eof { Value::Null } else { json!({"page": index + 1}) };
        let state = if content.is_empty() { "empty" } else { "available" };
        Ok(json!({"source":"claude","sessionId":session_id,"state":state,"content":content,"next":next,"eof":eof,"warnings":[]}))
    }
}

fn use_line(id: &str, command: &str) -> String {
    json!({"type":"assistant","message":{"role":"assistant","content":[
        {"type":"tool_use","id":id,"name":"Bash","input":{"command":command}}]}}).to_string()
}
fn result_line(id: &str, text: &str, is_error: bool) -> String {
    json!({"type":"user","message":{"role":"user","content":[
        {"type":"tool_result","tool_use_id":id,"content":text,"is_error":is_error}]}}).to_string()
}
fn codex_call(id: &str, command: &str) -> String {
    json!({"type":"response_item","payload":{"type":"function_call","call_id":id,"name":"shell",
        "arguments":json!({"command":command}).to_string()}}).to_string()
}
fn codex_end(id: &str, exit: i64, stderr: &str) -> String {
    json!({"type":"event_msg","payload":{"type":"exec_command_end","call_id":id,"exit_code":exit,"stdout":"","stderr":stderr}}).to_string()
}
fn chat_line() -> String { json!({"type":"user","message":{"role":"user","content":"hello"}}).to_string() }
/// Newline-terminated lines, as the filtered reader emits them.
fn lines(items: &[String]) -> String { items.iter().map(|l| format!("{l}\n")).collect() }
fn pages(items: &[&str]) -> Vec<String> { items.iter().map(|s| (*s).to_owned()).collect() }

fn cursor(next_line: u64, page: u32) -> FeedCursor {
    FeedCursor { next_line, reader_cursor: format!("{{\"page\":{page}}}"), updated_at: NOW }
}
fn feed_as(m: &Memory, r: &dyn PageReader, source: Source, actor: Option<&str>, max_pages: usize) -> FeedOutcome {
    feed_once(m, r, source, SESSION, actor, NOW, AgentDigestPolicy::default(), max_pages)
}
fn feed(m: &Memory, r: &dyn PageReader, max_pages: usize) -> FeedOutcome { feed_as(m, r, Source::Claude, None, max_pages) }
fn stored(m: &Memory) -> Option<FeedCursor> { m.agent_feed_cursor_get(Source::Claude, SESSION, None).unwrap() }
// 1000 > the 300-pair real-reader fixture (the earlier cap of 100 truncated its 114 first-run rows).
fn rows(m: &Memory) -> Vec<AgentDigestRow> { m.agent_store_rows(1000).unwrap() }
fn sequences(m: &Memory) -> Vec<u64> {
    let mut all: Vec<u64> = rows(m).iter().map(|r| r.pointer.sequence).collect();
    all.sort();
    all
}

#[test]
fn agent_feed_claude_record_sequence_is_the_filtered_line_index() {
    let m = Memory::open_in_memory().unwrap();
    let page = lines(&[chat_line(), use_line("c1", "cargo test"), result_line("c1", "error: test failed", true)]);
    let fake = Fake::new(&[page]);
    let outcome = feed(&m, &fake, 4);
    assert_eq!(outcome, FeedOutcome { records_accepted: 1, records_rejected: 0, lines_seen: 3, pages_read: 1,
        reached_eof: true, coverage: Coverage::Complete });
    let r = rows(&m);
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].pointer.source, Source::Claude);
    assert_eq!(r[0].pointer.session_id, SESSION);
    assert_eq!(r[0].pointer.actor_id, None);
    assert_eq!(r[0].pointer.call_id.as_deref(), Some("c1"));
    assert_eq!(r[0].pointer.sequence, 2, "the sequence is the line carrying the result, not the call");
    assert_eq!(r[0].timestamp_ms, NOW, "timestamp comes from the now_ms argument");
    assert_eq!(r[0].command_head.as_deref(), Some("cargo test"));
    assert_eq!(r[0].exit_code, None, "Claude carries is_error, not a numeric exit");
    assert_eq!(r[0].error_excerpt, "error: test failed");
    assert_eq!(stored(&m), None, "a single EOF page has no reader cursor to resume from");
}

#[test]
fn agent_feed_parallel_results_on_one_line_each_keep_their_own_row() {
    // Claude can return several tool_result blocks in one line. All of them are evidence; the
    // second must not be swallowed by the first one's (source, session, actor, sequence) key.
    let m = Memory::open_in_memory().unwrap();
    let both = json!({"type":"user","message":{"role":"user","content":[
        {"type":"tool_result","tool_use_id":"p1","content":"error: first failed","is_error":true},
        {"type":"tool_result","tool_use_id":"p2","content":"error: second failed","is_error":true}]}}).to_string();
    let page = lines(&[chat_line(), use_line("p1", "cargo build"), use_line("p2", "npm test"), both]);
    let fake = Fake::new(&[page]);
    let outcome = feed(&m, &fake, 4);
    assert_eq!((outcome.records_accepted, outcome.records_rejected), (2, 0));
    let mut all = rows(&m);
    all.sort_by_key(|r| r.pointer.sequence);
    assert_eq!(all.len(), 2, "one row per result block, never one swallowed by first-write-wins");
    assert_eq!(all[0].pointer.call_id.as_deref(), Some("p1"));
    assert_eq!(all[1].pointer.call_id.as_deref(), Some("p2"));
    assert_eq!(all[0].error_excerpt, "error: first failed");
    assert_eq!(all[1].error_excerpt, "error: second failed");
    assert_ne!(all[0].pointer.sequence, all[1].pointer.sequence);
    // Re-running the same page is still a no-op: the sub-index is deterministic.
    let again = feed(&m, &Fake::new(&[lines(&[chat_line(), use_line("p1", "cargo build"), use_line("p2", "npm test"), json!({"type":"user","message":{"role":"user","content":[
        {"type":"tool_result","tool_use_id":"p1","content":"error: first failed","is_error":true},
        {"type":"tool_result","tool_use_id":"p2","content":"error: second failed","is_error":true}]}}).to_string()])]), 4);
    assert_eq!(again.records_rejected, 0);
    assert_eq!(rows(&m).len(), 2, "a rerun adds nothing");
}

#[test]
fn agent_feed_codex_records_carry_explicit_exit_codes() {
    let m = Memory::open_in_memory().unwrap();
    let page = lines(&[codex_call("c1", "cargo build"), codex_end("c1", 2, "error: build failed"),
        codex_call("c2", "cargo fmt"), codex_end("c2", 0, "")]);
    let fake = Fake::new(&[page]);
    let outcome = feed_as(&m, &fake, Source::Codex, None, 4);
    assert_eq!((outcome.records_accepted, outcome.lines_seen, outcome.coverage), (2, 4, Coverage::Complete));
    let mut r = rows(&m);
    r.sort_by_key(|row| row.pointer.sequence);
    assert_eq!(r.iter().map(|row| row.pointer.source).collect::<Vec<_>>(), vec![Source::Codex, Source::Codex]);
    assert_eq!(r.iter().map(|row| row.pointer.sequence).collect::<Vec<_>>(), vec![1, 3]);
    assert_eq!(r.iter().map(|row| row.exit_code).collect::<Vec<_>>(), vec![Some(2), Some(0)]);
    assert_eq!(r[0].command_head.as_deref(), Some("cargo build"));
    assert_eq!(r[0].error_excerpt, "error: build failed");
    assert_eq!(r[1].command_head.as_deref(), Some("cargo fmt"));
    assert_eq!(m.agent_feed_cursor_get(Source::Codex, SESSION, None).unwrap(), None);
}

#[test]
fn agent_feed_resumes_from_stored_cursor_and_rerun_is_idempotent() {
    let m = Memory::open_in_memory().unwrap();
    let page = |n: u32| lines(&[use_line(&format!("c{n}"), "cargo test"), result_line(&format!("c{n}"), "error: failed", true)]);
    let fake = Fake::new(&[page(1), page(2), page(3)]);

    let first = feed(&m, &fake, 1);
    assert_eq!(first, FeedOutcome { records_accepted: 1, records_rejected: 0, lines_seen: 2, pages_read: 1,
        reached_eof: false, coverage: Coverage::Partial });
    assert_eq!(stored(&m), Some(cursor(2, 1)));
    assert_eq!(fake.cursors(), vec![None]);

    let second = feed(&m, &fake, 10);
    assert_eq!(second, FeedOutcome { records_accepted: 2, records_rejected: 0, lines_seen: 4, pages_read: 2,
        reached_eof: true, coverage: Coverage::Complete });
    assert_eq!(fake.cursors(), vec![Some(json!({"page":1})), Some(json!({"page":2}))], "must resume from the stored cursor");
    assert_eq!(sequences(&m), vec![1, 3, 5], "sequences continue from the stored line index");
    assert_eq!(stored(&m), Some(cursor(4, 2)));

    let before = rows(&m);
    let third = feed(&m, &fake, 10);
    assert_eq!(third.coverage, Coverage::Complete);
    assert!(third.reached_eof);
    assert_eq!(fake.cursors(), vec![Some(json!({"page":2}))]);
    assert_eq!(rows(&m), before, "re-reading the same content must not change rows or consume ids");
    assert_eq!(stored(&m), Some(cursor(4, 2)));
}

#[test]
fn agent_feed_record_split_across_pages_is_reassembled_in_memory() {
    let m = Memory::open_in_memory().unwrap();
    let result = result_line("c1", "error: split", true);
    let mid = result.len() / 2;
    let fake = Fake::new(&[format!("{}\n{}", use_line("c1", "cargo test"), &result[..mid]), format!("{}\n", &result[mid..])]);
    let outcome = feed(&m, &fake, 4);
    assert_eq!((outcome.records_accepted, outcome.lines_seen, outcome.coverage, outcome.reached_eof),
        (1, 2, Coverage::Complete, true));
    let r = rows(&m);
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].pointer.sequence, 1);
    assert_eq!(r[0].command_head.as_deref(), Some("cargo test"));
    assert_eq!(r[0].error_excerpt, "error: split");
    assert_eq!(stored(&m), None, "carry text is never persisted and no aligned cursor exists");
}

#[test]
fn agent_feed_cursor_advances_only_at_line_aligned_page_ends() {
    let (u1, r1) = (use_line("c1", "cargo test"), result_line("c1", "error: one", true));
    let (u2, r2) = (use_line("c2", "cargo build"), result_line("c2", "error: two", true));
    let mid = r1.len() / 2;
    let fake = Fake::new(&[format!("{u1}\n{}", &r1[..mid]), format!("{}\n{u2}\n", &r1[mid..]), format!("{r2}\n")]);
    let m = Memory::open_in_memory().unwrap();

    feed(&m, &fake, 1);
    assert_eq!(stored(&m), None, "page 0 ends inside a record: the cursor must not move");
    feed(&m, &fake, 2);
    assert_eq!(stored(&m), Some(cursor(3, 2)), "page 1 ends on a newline: three lines are behind it");
    let stored_json = stored(&m).unwrap().reader_cursor;
    assert_eq!(stored_json, "{\"page\":2}", "only the opaque reader cursor, never text");

    // A single uninterrupted run keeps its extractor state and sees both commands.
    let whole = Memory::open_in_memory().unwrap();
    let outcome = feed(&whole, &fake, 3);
    assert_eq!((outcome.records_accepted, outcome.lines_seen, outcome.coverage), (2, 4, Coverage::Complete));
    assert_eq!(sequences(&whole), vec![1, 3]);
    assert_eq!(stored(&whole), Some(cursor(3, 2)), "the EOF page has no next cursor, so the last aligned one stays");
}

#[test]
fn agent_feed_malformed_lines_count_as_seen_but_create_no_facts() {
    let m = Memory::open_in_memory().unwrap();
    let page = format!("not json\n{{\"broken\n42\n{}\n{}\n", use_line("c1", "cargo test"), result_line("c1", "error: x", true));
    let fake = Fake::new(&[page]);
    let outcome = feed(&m, &fake, 4);
    assert_eq!(outcome, FeedOutcome { records_accepted: 1, records_rejected: 0, lines_seen: 5, pages_read: 1,
        reached_eof: true, coverage: Coverage::Complete });
    assert_eq!(sequences(&m), vec![4], "malformed lines still occupy their line index");
}

#[test]
fn agent_feed_empty_source_completes_with_known_eof() {
    let m = Memory::open_in_memory().unwrap();
    let fake = Fake::new(&[String::new()]);
    let outcome = feed(&m, &fake, 4);
    assert_eq!(outcome, FeedOutcome { records_accepted: 0, records_rejected: 0, lines_seen: 0, pages_read: 1,
        reached_eof: true, coverage: Coverage::Complete });
    assert!(rows(&m).is_empty());
    assert_eq!(stored(&m), None);
}

#[test]
fn agent_feed_limited_reader_state_is_reported_and_cursor_unchanged() {
    let m = Memory::open_in_memory().unwrap();
    m.agent_feed_cursor_set(Source::Claude, SESSION, None, &cursor(7, 3)).unwrap();
    let fake = Fake::new(&[lines(&[use_line("c1", "ls")])]).with_state("limited");
    let outcome = feed(&m, &fake, 4);
    assert_eq!(outcome.coverage, Coverage::Limited);
    assert!(!outcome.reached_eof, "a limited source was not read to its end");
    assert_eq!((outcome.records_accepted, outcome.records_rejected, outcome.lines_seen), (0, 0, 0));
    assert_eq!(fake.calls().len(), 1, "a limited state is final for this run, not retried");
    assert_eq!(stored(&m), Some(cursor(7, 3)));
    assert!(rows(&m).is_empty());
}

#[test]
fn agent_feed_stalled_when_one_record_exceeds_the_page_budget() {
    let m = Memory::open_in_memory().unwrap();
    m.agent_feed_cursor_set(Source::Claude, SESSION, None, &cursor(7, 0)).unwrap();
    let record = result_line("c1", "error: huge", true);
    let q = record.len() / 4;
    let fake = Fake::new(&[record[..q].to_owned(), record[q..2 * q].to_owned(), record[2 * q..3 * q].to_owned(), format!("{}\n", &record[3 * q..])]);

    let stalled = feed(&m, &fake, 3);
    assert_eq!(stalled.coverage, Coverage::Stalled);
    assert!(!stalled.reached_eof);
    assert_eq!((stalled.records_accepted, stalled.lines_seen), (0, 0));
    assert_eq!(fake.calls().len(), 3);
    assert_eq!(stored(&m), Some(cursor(7, 0)), "no aligned page end was reached: the cursor must not move");
    assert!(rows(&m).is_empty());

    let done = feed(&m, &fake, 4);
    assert_eq!((done.coverage, done.reached_eof, done.lines_seen, done.records_accepted), (Coverage::Complete, true, 1, 1));
    assert_eq!(sequences(&m), vec![7]);
}

#[test]
fn agent_feed_unavailable_reader_reports_fixed_text_and_keeps_cursor() {
    let m = Memory::open_in_memory().unwrap();
    m.agent_feed_cursor_set(Source::Claude, SESSION, None, &cursor(7, 1)).unwrap();
    let page = lines(&[use_line("c1", "ls"), result_line("c1", "error: x", true)]);

    let fake = Fake::new(&[page.clone()]).scripted(&[Some("C:/Users/diego/private/transcript.jsonl: permission denied")]);
    let outcome = feed(&m, &fake, 4);
    assert_eq!(outcome.coverage, Coverage::Unavailable(READER_UNAVAILABLE));
    assert!(!outcome.reached_eof);
    assert_eq!((outcome.records_accepted, outcome.lines_seen), (0, 0));
    assert!(!format!("{outcome:?}").contains("private"), "reader error text must never be echoed");
    assert_eq!(stored(&m), Some(cursor(7, 1)));
    assert_eq!(fake.calls().len(), 1, "an ordinary reader error is not retried");

    let gone = Fake::new(&[page.clone()]).with_state("unavailable");
    assert_eq!(feed(&m, &gone, 4).coverage, Coverage::Unavailable(READER_UNAVAILABLE));
    assert_eq!(stored(&m), Some(cursor(7, 1)));

    for source in [Source::Terminal, Source::Unknown] {
        let never = Fake::new(&[page.clone()]);
        let outcome = feed_as(&m, &never, source, None, 4);
        assert_eq!(outcome.coverage, Coverage::Unavailable(UNSUPPORTED_SOURCE));
        assert!(never.calls().is_empty(), "an unsupported source must not reach the reader");
        assert_eq!((outcome.records_accepted, outcome.lines_seen, outcome.reached_eof), (0, 0, false));
    }
}

#[test]
fn agent_feed_error_after_progress_keeps_progress_and_reports_unavailable() {
    let m = Memory::open_in_memory().unwrap();
    let page0 = lines(&[use_line("c1", "cargo test"), result_line("c1", "error: one", true)]);
    let fake = Fake::new(&[page0, lines(&[chat_line()])]).scripted(&[None, Some("source unreadable")]);
    let outcome = feed(&m, &fake, 4);
    assert_eq!(outcome, FeedOutcome { records_accepted: 1, records_rejected: 0, lines_seen: 2, pages_read: 1,
        reached_eof: false, coverage: Coverage::Unavailable(READER_UNAVAILABLE) });
    assert_eq!(sequences(&m), vec![1]);
    assert_eq!(stored(&m), Some(cursor(2, 1)), "the aligned end already reached stays persisted");
}

#[test]
fn agent_feed_stale_cursor_resets_to_a_fresh_read_once() {
    let m = Memory::open_in_memory().unwrap();
    m.agent_feed_cursor_set(Source::Claude, SESSION, None, &cursor(50, 9)).unwrap();
    let fake = Fake::new(&[lines(&[use_line("c1", "cargo test"), result_line("c1", "error: x", true)])]).scripted(&[Some(STALE)]);
    let outcome = feed(&m, &fake, 4);
    assert_eq!(fake.cursors(), vec![Some(json!({"page":9})), None], "one failed resume, then one read from the start");
    assert_eq!((outcome.coverage, outcome.reached_eof, outcome.records_accepted), (Coverage::Complete, true, 1));
    assert_eq!(sequences(&m), vec![1], "after a reset the line index restarts at 0, not at the stale 50");

    for error in [STALE, "invalid read cursor"] {
        let m = Memory::open_in_memory().unwrap();
        m.agent_feed_cursor_set(Source::Claude, SESSION, None, &cursor(50, 9)).unwrap();
        let broken = Fake::new(&[lines(&[use_line("c1", "ls")])]).always(error);
        let outcome = feed(&m, &broken, 4);
        assert_eq!(outcome.coverage, Coverage::Unavailable(READER_UNAVAILABLE));
        assert_eq!(broken.cursors(), vec![Some(json!({"page":9})), None], "reset exactly once, never a loop");
        assert!(rows(&m).is_empty());
        assert_eq!(stored(&m), Some(cursor(50, 9)));
    }
}

#[test]
fn agent_feed_rejected_record_is_counted_without_aborting_the_batch() {
    let m = Memory::open_in_memory().unwrap();
    let first = lines(&[use_line(SECRET, "ls"), result_line(SECRET, "error: secret id", true)]);
    let second = lines(&[use_line("c2", "cargo test"), result_line("c2", "error: ok", true)]);
    let fake = Fake::new(&[first, second]);
    let outcome = feed(&m, &fake, 4);
    assert_eq!(outcome, FeedOutcome { records_accepted: 1, records_rejected: 1, lines_seen: 4, pages_read: 2,
        reached_eof: true, coverage: Coverage::Complete });
    assert_eq!(sequences(&m), vec![3]);
    assert!(!format!("{:?}{outcome:?}", rows(&m)).contains(SECRET));
    assert_eq!(stored(&m), Some(cursor(2, 1)), "the rejection is reported in the outcome, and the cursor still advances");
}

#[test]
fn agent_feed_page_budget_is_respected() {
    let pages_of = |n: usize| (0..n).map(|_| lines(&[json!({"type":"system"}).to_string()])).collect::<Vec<_>>();

    let m = Memory::open_in_memory().unwrap();
    let fake = Fake::new(&pages_of(5));
    let outcome = feed(&m, &fake, 2);
    assert_eq!(fake.calls().len(), 2);
    assert_eq!(outcome, FeedOutcome { records_accepted: 0, records_rejected: 0, lines_seen: 2, pages_read: 2,
        reached_eof: false, coverage: Coverage::Partial });
    assert_eq!(stored(&m), Some(cursor(2, 2)));

    let none = feed(&Memory::open_in_memory().unwrap(), &fake, 0);
    assert!(fake.calls().is_empty(), "a zero budget never calls the reader");
    assert_eq!((none.coverage, none.pages_read, none.lines_seen, none.reached_eof), (Coverage::Partial, 0, 0, false));

    let exact = feed(&Memory::open_in_memory().unwrap(), &fake, 5);
    assert_eq!((exact.coverage, exact.pages_read, exact.reached_eof, exact.lines_seen), (Coverage::Complete, 5, true, 5));
    let short = feed(&Memory::open_in_memory().unwrap(), &fake, 4);
    assert_eq!((short.coverage, short.pages_read, short.reached_eof), (Coverage::Partial, 4, false));
}

#[test]
fn agent_feed_forwards_identity_and_page_size_and_keys_cursors_by_actor() {
    let m = Memory::open_in_memory().unwrap();
    let page = |n: u32| lines(&[use_line(&format!("c{n}"), "cargo test"), result_line(&format!("c{n}"), "error: x", true)]);
    let fake = Fake::new(&[page(1), page(2)]);
    feed_as(&m, &fake, Source::Claude, Some("actor-a"), 1);
    assert_eq!(fake.calls(), vec![Call { session: SESSION.into(), actor: Some("actor-a".into()), cursor: None, page_chars: PAGE_CHARS }]);
    let r = rows(&m);
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].pointer.actor_id.as_deref(), Some("actor-a"));
    assert_eq!(m.agent_feed_cursor_get(Source::Claude, SESSION, Some("actor-a")).unwrap(), Some(cursor(2, 1)));
    assert_eq!(m.agent_feed_cursor_get(Source::Claude, SESSION, None).unwrap(), None);
    assert_eq!(m.agent_feed_cursor_get(Source::Codex, SESSION, Some("actor-a")).unwrap(), None);
}

#[test]
fn agent_feed_secret_never_reaches_rows_cursor_or_outcome() {
    let m = Memory::open_in_memory().unwrap();
    let (u1, r1) = (use_line("c1", &format!("curl --token {SECRET} https://example.test")), result_line("c1", &format!("error: token={SECRET}"), true));
    let (u2, r2) = (use_line("c2", "cargo test"), result_line("c2", "error: plain", true));
    // The first result line is cut inside the key, so the key sits in the in-memory carry.
    let cut = r1.find("sk-synth").unwrap() + 8;
    let fake = Fake::new(&[format!("{u1}\n{}", &r1[..cut]), format!("{}\n{u2}\n", &r1[cut..]), format!("{r2}\n")]);
    let outcome = feed(&m, &fake, 4);
    assert_eq!((outcome.records_accepted, outcome.coverage), (2, Coverage::Complete));
    let cursor_row = stored(&m).unwrap();
    assert_eq!(cursor_row, cursor(3, 2));
    let visible = format!("{:?}{:?}{outcome:?}", rows(&m), cursor_row);
    assert!(!visible.contains(SECRET));
    assert!(!visible.contains("sk-synth"), "no key prefix may survive either");
    let first = rows(&m).into_iter().find(|r| r.pointer.sequence == 1).unwrap();
    assert!(first.command_head.as_deref().unwrap().contains("[redacted]"));
    assert_eq!(first.error_excerpt, "error: token=[redacted]");
}

#[test]
fn agent_feed_native_reader_adapter_rejects_unsupported_sources_without_a_store_read() {
    let store = NativeTranscriptStore::new(vec![]);
    for source in [Source::Terminal, Source::Unknown] {
        let reader = NativeReader { store: &store, source };
        assert_eq!(reader.read(SESSION, None, None, PAGE_CHARS), Err(UNSUPPORTED_SOURCE.to_owned()));
    }
    // With no configured roots the real reader reports "sin datos", which the core must not call Complete.
    let m = Memory::open_in_memory().unwrap();
    let outcome = feed(&m, &NativeReader { store: &store, source: Source::Claude }, 4);
    assert_eq!(outcome.coverage, Coverage::Unavailable(READER_UNAVAILABLE));
    assert!(!outcome.reached_eof);
}

// --- Real NativeTranscriptStore: pages end at character offsets, almost never on a newline. ---

const REAL_SESSION: &str = "123e4567-e89b-42d3-a456-426614174000";

/// Writes `<tmp>/claude/proj/<REAL_SESSION>.jsonl` and returns (root, store over that root).
fn real_claude_store(lines: &[String]) -> (std::path::PathBuf, NativeTranscriptStore) {
    let root = std::env::temp_dir().join(format!("agent-feed-real-reader-{}", uuid::Uuid::new_v4()));
    let dir = root.join("claude").join("proj");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{REAL_SESSION}.jsonl")), lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
    let store = NativeTranscriptStore::new(vec![(crate::native_transcript::NativeSource::Claude, root.join("claude"))]);
    (root, store)
}
fn real_feed(m: &Memory, r: &dyn PageReader, max_pages: usize) -> FeedOutcome {
    feed_once(m, r, Source::Claude, REAL_SESSION, None, NOW, AgentDigestPolicy::default(), max_pages)
}
fn real_cursor(m: &Memory) -> Option<FeedCursor> { m.agent_feed_cursor_get(Source::Claude, REAL_SESSION, None).unwrap() }

#[test]
fn agent_feed_real_reader_cursor_advances_across_mid_line_page_ends() {
    // 90 pairs produced only 2 pages of PAGE_CHARS (job-21 precondition); 300 gives well over 3.
    const PAIRS: u64 = 300;
    let mut transcript = vec![];
    for n in 0..PAIRS {
        transcript.push(use_line(&format!("tu{n}"), &format!("echo {n}")));
        transcript.push(result_line(&format!("tu{n}"), &format!("error: failure {n}"), true));
    }
    let (root, store) = real_claude_store(&transcript);
    let reader = NativeReader { store: &store, source: Source::Claude };

    // Precondition, read from the RAW store (not the adapter, which now aligns pages): more than
    // three pages, with a page that ends inside a line. Otherwise this test would not exercise
    // the failure it guards.
    let (mut cursor, mut pages_total, mut mid_line_ends) = (None, 0, 0);
    loop {
        let page = store.read("claude", REAL_SESSION, None, cursor, PAGE_CHARS).unwrap();
        pages_total += 1;
        if !page["content"].as_str().unwrap().ends_with('\n') && page["eof"] == false { mid_line_ends += 1; }
        if page["eof"] == true { break; }
        cursor = Some(page["next"].clone());
    }
    assert!(pages_total > 3, "fixture too small: {pages_total} pages");
    assert!(mid_line_ends > 0, "fixture never ends a page mid-line");

    let m = Memory::open_in_memory().unwrap();
    let first = real_feed(&m, &reader, 2);
    assert_ne!(first.coverage, Coverage::Stalled, "{first:?}");
    assert_eq!(first.coverage, Coverage::Partial);
    assert!(!first.reached_eof);
    assert_eq!(first.pages_read, 2);
    let saved = real_cursor(&m).expect("a cursor must be stored after two real pages");
    assert!(saved.next_line > 0, "{saved:?}");
    assert!(saved.next_line <= first.lines_seen, "the cursor cannot be ahead of the lines handled: {saved:?} {first:?}");
    assert_eq!(saved.updated_at, NOW);
    let after_first = rows(&m);
    assert!(!after_first.is_empty());
    assert_eq!(after_first.len() as u64, first.records_accepted);

    // (b) A second bounded run continues from the cursor: strictly more rows, none lost.
    let second = real_feed(&m, &reader, 2);
    assert_ne!(second.coverage, Coverage::Stalled, "{second:?}");
    let after_second = rows(&m);
    assert!(after_second.len() > after_first.len(), "{} !> {}", after_second.len(), after_first.len());
    for old in &after_first { assert!(after_second.contains(old), "row lost or changed: {old:?}"); }
    assert!(real_cursor(&m).unwrap().next_line > saved.next_line, "the cursor must keep moving");

    // (c) Repeat bounded runs until Complete.
    let mut done = second;
    for _ in 0..20 {
        if done.coverage == Coverage::Complete { break; }
        done = real_feed(&m, &reader, 2);
        assert_ne!(done.coverage, Coverage::Stalled, "{done:?}");
    }
    assert_eq!(done.coverage, Coverage::Complete);
    assert!(done.reached_eof);
    let all = rows(&m);
    assert_eq!(all.len() as u64, PAIRS);
    let mut by_call = all.clone();
    by_call.sort_by_key(|r| r.pointer.sequence);
    for (n, row) in by_call.iter().enumerate() {
        let n = n as u64;
        // Pair n: tool_use on filtered line 2n, its result on line 2n + 1.
        assert_eq!(row.pointer.sequence, 2 * n + 1, "{row:?}");
        assert_eq!(row.pointer.call_id, Some(format!("tu{n}")));
        assert_eq!(row.pointer.source, Source::Claude);
        assert_eq!(row.pointer.session_id, REAL_SESSION);
        assert_eq!(row.pointer.actor_id, None);
        assert_eq!(row.error_excerpt, format!("error: failure {n}"));
        assert_eq!(row.timestamp_ms, NOW);
        // (d) After a resume the call line may be behind the cursor (command unknown), but a
        // command is never invented or borrowed from another call.
        assert!(row.command_head.is_none() || row.command_head == Some(format!("echo {n}")), "wrong command: {row:?}");
    }
    assert!(by_call.iter().any(|r| r.command_head.is_some()), "the first run sees whole pairs and must keep their commands");

    // One more run is a no-op for the store.
    let again = real_feed(&m, &reader, 20);
    assert_eq!(again.coverage, Coverage::Complete);
    assert!(again.reached_eof);
    assert_eq!(rows(&m), all, "re-running over the same content must not change rows or consume ids");

    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn agent_feed_real_reader_page_size_forwarded_and_content_is_filtered_only() {
    const WITHHELD_TEXT: &str = "[sensitive tool result withheld]";
    const BODY: &str = "RAW_RESULT_BODY_MARKER";
    struct Recording<'a> { inner: NativeReader<'a>, sizes: RefCell<Vec<usize>>, texts: RefCell<String> }
    impl PageReader for Recording<'_> {
        fn read(&self, session_id: &str, actor_id: Option<&str>, cursor: Option<Value>, page_chars: usize) -> Result<Value, String> {
            self.sizes.borrow_mut().push(page_chars);
            let page = self.inner.read(session_id, actor_id, cursor, page_chars)?;
            self.texts.borrow_mut().push_str(page["content"].as_str().unwrap_or(""));
            Ok(page)
        }
    }
    // `.env` in a tool input makes the real filter withhold that call's result.
    let transcript = vec![
        use_line("tu1", &format!("cat .env # key {SECRET}")),
        result_line("tu1", &format!("error: {BODY} {SECRET}"), true),
        use_line("tu2", "cargo test"),
        result_line("tu2", "error: ordinary failure", true),
    ];
    let (root, store) = real_claude_store(&transcript);
    let reader = Recording { inner: NativeReader { store: &store, source: Source::Claude }, sizes: RefCell::new(vec![]), texts: RefCell::new(String::new()) };
    let m = Memory::open_in_memory().unwrap();
    let outcome = real_feed(&m, &reader, 4);

    assert_eq!(*reader.sizes.borrow(), vec![PAGE_CHARS], "one EOF page, requested at PAGE_CHARS");
    // Sanity: the real filter did withhold, so the raw body was never offered to the feeder.
    let seen = reader.texts.borrow().clone();
    assert!(seen.contains(WITHHELD_TEXT));
    assert!(!seen.contains(BODY));
    assert_eq!((outcome.records_accepted, outcome.records_rejected, outcome.lines_seen, outcome.coverage, outcome.reached_eof),
        (2, 0, 4, Coverage::Complete, true));
    let mut r = rows(&m);
    r.sort_by_key(|row| row.pointer.sequence);
    assert_eq!(r.iter().map(|row| row.pointer.sequence).collect::<Vec<_>>(), vec![1, 3]);
    assert_eq!(r[0].error_excerpt, WITHHELD_TEXT, "only the filtered placeholder may reach the store");
    assert_eq!(r[1].error_excerpt, "error: ordinary failure");
    assert_eq!(r[1].command_head.as_deref(), Some("cargo test"));
    let visible = format!("{r:?}{outcome:?}{:?}", real_cursor(&m));
    assert!(!visible.contains(BODY), "withheld result text reached a stored row");
    assert!(!visible.contains(SECRET));
    assert!(!visible.contains("sk-synth"));
    std::fs::remove_dir_all(root).unwrap();
}

/// Every page of `reader` at `page_chars`, as (content, eof), following `next` cursors.
fn all_pages(reader: &dyn PageReader, page_chars: usize) -> Vec<(String, bool)> {
    let (mut cursor, mut pages) = (None, vec![]);
    loop {
        let page = reader.read(REAL_SESSION, None, cursor, page_chars).unwrap();
        let eof = page["eof"] == true;
        pages.push((page["content"].as_str().unwrap().to_owned(), eof));
        assert!(pages.len() < 10_000, "reader never reached EOF");
        if eof { return pages; }
        assert!(page["next"].is_object());
        cursor = Some(page["next"].clone());
    }
}

#[test]
fn agent_feed_real_reader_pages_are_line_aligned() {
    let mut transcript = vec![];
    for n in 0..300 {
        transcript.push(use_line(&format!("tu{n}"), &format!("echo {n}")));
        transcript.push(result_line(&format!("tu{n}"), &format!("error: failure {n}"), true));
    }
    let (root, store) = real_claude_store(&transcript);
    let reader = NativeReader { store: &store, source: Source::Claude };
    // The raw store does end pages mid-line here, so the adapter's realignment is exercised.
    let raw = store.read("claude", REAL_SESSION, None, None, PAGE_CHARS).unwrap();
    assert!(raw["eof"] == false && !raw["content"].as_str().unwrap().ends_with('\n'));

    let pages = all_pages(&reader, PAGE_CHARS);
    assert!(pages.len() > 3);
    for (content, eof) in &pages {
        assert!(*eof || content.ends_with('\n'), "a non-final page ends mid-line");
        assert!(content.chars().count() <= PAGE_CHARS);
    }
    assert!(pages.last().unwrap().1);
    let joined: String = pages.iter().map(|(c, _)| c.as_str()).collect();
    assert_eq!(joined.lines().count(), 600);
    assert!(joined.ends_with('\n'));
    // Realignment loses and repeats nothing: the same text as a differently sized pagination.
    let other: String = all_pages(&reader, 5_000).iter().map(|(c, _)| c.as_str()).collect();
    assert_eq!(joined, other);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn agent_feed_real_reader_realignment_counts_chars_not_bytes() {
    let mut transcript = vec![];
    for n in 0..20 {
        transcript.push(use_line(&format!("tu{n}"), &format!("echo 界 {n}")));
        transcript.push(result_line(&format!("tu{n}"), &format!("error: 界界界 😀 fallo {n}"), true));
    }
    let (root, store) = real_claude_store(&transcript);
    let reader = NativeReader { store: &store, source: Source::Claude };
    let whole: String = all_pages(&reader, PAGE_CHARS).iter().map(|(c, _)| c.as_str()).collect();
    assert!(whole.contains("界界界 😀 fallo 19"), "multi-byte text must survive the filter");
    assert_eq!(whole.lines().count(), 40);

    // A 400-char page holds a few lines but ends mid-line (inside multi-byte text for some cuts).
    let mut cursor = None;
    let mut raw_mid_line = false;
    loop {
        let page = store.read("claude", REAL_SESSION, None, cursor, 400).unwrap();
        raw_mid_line |= page["eof"] == false && !page["content"].as_str().unwrap().ends_with('\n');
        if page["eof"] == true { break; }
        cursor = Some(page["next"].clone());
    }
    assert!(raw_mid_line, "fixture never ends a raw page mid-line");

    let pages = all_pages(&reader, 400);
    assert!(pages.len() > 3);
    for (content, eof) in &pages {
        assert!(*eof || content.ends_with('\n'), "{content:?}");
        assert!(content.chars().count() <= 400);
    }
    let joined: String = pages.iter().map(|(c, _)| c.as_str()).collect();
    assert_eq!(joined, whole, "char-count realignment must neither drop nor repeat text");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn agent_feed_real_reader_feeds_lines_whose_session_id_the_reader_masks() {
    // Real Claude lines carry the session UUID in `sessionId`; the filtered store masks it with `redact`.
    // The smoke run (P0-3) found that the feeder then accepted nothing at all from real transcripts.
    let with_id = |mut line: Value| { line["sessionId"] = json!(REAL_SESSION); line.to_string() };
    let lines = vec![
        with_id(serde_json::from_str(&use_line("tu1", "cargo build --offline")).unwrap()),
        with_id(serde_json::from_str(&result_line("tu1", "error[E0425]: cannot find value `smoke` in this scope", true)).unwrap()),
    ];
    let (root, store) = real_claude_store(&lines);
    let raw = store.read("claude", REAL_SESSION, None, None, PAGE_CHARS).unwrap();
    assert!(raw["content"].as_str().unwrap().contains("\"sessionId\":\"[redacted]\""), "precondition: the store masks the id: {raw}");
    let m = Memory::open_in_memory().unwrap();
    let outcome = real_feed(&m, &NativeReader { store: &store, source: Source::Claude }, 4);
    assert_eq!(outcome.coverage, Coverage::Complete, "{outcome:?}");
    assert_eq!(outcome.records_accepted, 1, "{outcome:?}");
    let all = rows(&m);
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0].pointer.session_id, REAL_SESSION);
    assert_eq!(all[0].pointer.call_id.as_deref(), Some("tu1"));
    assert_eq!(all[0].command_head.as_deref(), Some("cargo build --offline"));
    assert!(all[0].error_excerpt.contains("E0425"), "{all:?}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn agent_feed_native_reader_adapter_never_reads_pi_through_the_native_store() {
    // Pi has its own reader; the native adapter must refuse it instead of reading another harness.
    let (root, store) = real_claude_store(&[use_line("tu1", "cargo test"), result_line("tu1", "error: x", true)]);
    let reader = NativeReader { store: &store, source: Source::Pi };
    assert_eq!(reader.read(REAL_SESSION, None, None, PAGE_CHARS), Err(UNSUPPORTED_SOURCE.to_owned()));
    let m = Memory::open_in_memory().unwrap();
    let outcome = feed_once(&m, &reader, Source::Pi, REAL_SESSION, None, NOW, AgentDigestPolicy::default(), 4);
    assert_eq!(outcome.coverage, Coverage::Unavailable(READER_UNAVAILABLE));
    assert!(rows(&m).is_empty());
    std::fs::remove_dir_all(root).unwrap();
}

// --- Pi: the ~129 KB `system` record at the head of every Gentle Shell session. ---

const PI_SYSTEM_SESSION: &str = "0198a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b";

fn pi_system_store(extra_pairs: usize) -> (std::path::PathBuf, std::sync::Arc<crate::pi_transcript::TranscriptStore>) {
    let root = std::env::temp_dir().join(format!("agent-feed-pi-system-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(root.join("sessions")).unwrap();
    let sections: serde_json::Map<String, Value> = (0..30).map(|n| (format!("section-{n}"), Value::String("s".repeat(4000)))).collect();
    let mut body = vec![
        json!({"type":"session","version":3,"id":PI_SYSTEM_SESSION}),
        json!({"type":"message","id":"sys","message":{"role":"system","content":"","sections":sections}}),
        json!({"type":"message","id":"u1","message":{"role":"user","content":"first prompt"}}),
        json!({"type":"message","id":"a1","message":{"role":"assistant","content":[
            {"type":"toolCall","id":"tc1","name":"bash","arguments":{"command":"cargo test","timeout":30}}]}}),
        json!({"type":"message","id":"r1","message":{"role":"toolResult","toolCallId":"tc1","toolName":"bash","isError":true,
            "content":[{"type":"text","text":"error: boom"}]}}),
    ];
    for n in 0..extra_pairs {
        body.push(json!({"type":"message","id":format!("xa{n}"),"message":{"role":"assistant","content":[{"type":"toolCall","id":format!("x{n}"),"name":"bash","arguments":{"command":format!("echo {n}")}}]}}));
        body.push(json!({"type":"message","id":format!("xr{n}"),"message":{"role":"toolResult","toolCallId":format!("x{n}"),"toolName":"bash","isError":true,"content":[{"type":"text","text":format!("error: failure {n}")}]}}));
    }
    let text: String = body.iter().map(|v| format!("{v}\n")).collect();
    assert!(text.len() > 100_000);
    std::fs::write(root.join("sessions").join(format!("{PI_SYSTEM_SESSION}.jsonl")), text).unwrap();
    (root.clone(), std::sync::Arc::new(crate::pi_transcript::TranscriptStore::new(vec![root.join("sessions")])))
}
fn pi_feed(m: &Memory, r: &dyn PageReader, max_pages: usize) -> FeedOutcome {
    feed_once(m, r, Source::Pi, PI_SYSTEM_SESSION, None, NOW, AgentDigestPolicy::default(), max_pages)
}
fn pi_cursor(m: &Memory) -> Option<FeedCursor> { m.agent_feed_cursor_get(Source::Pi, PI_SYSTEM_SESSION, None).unwrap() }

#[test]
fn agent_feed_pi_oversized_system_record_does_not_stall_and_later_evidence_is_extracted() {
    let (root, store) = pi_system_store(0);
    let reader = pi::PiSource::new(store);
    let m = Memory::open_in_memory().unwrap();
    let outcome = pi_feed(&m, &reader, 2);
    assert_ne!(outcome.coverage, Coverage::Stalled, "{outcome:?}");
    assert_eq!((outcome.coverage, outcome.reached_eof), (Coverage::Complete, true), "{outcome:?}");
    assert_eq!(outcome.lines_seen, 4, "system, user, assistant and toolResult lines");
    let evidence = rows(&m);
    assert_eq!(evidence.len() as u64, outcome.records_accepted);
    assert!(!evidence.is_empty(), "the toolCall/toolResult evidence is extracted");
    assert!(evidence.iter().all(|r| r.pointer.call_id.as_deref() == Some("tc1")), "{evidence:?}");
    // The reader's EOF page carries no cursor, so a session that fits two pages persists none (see feed_once docs).
    assert_eq!(pi_cursor(&m), None);
    let again = pi_feed(&m, &reader, 2);
    assert_eq!(again.coverage, Coverage::Complete);
    assert_eq!(rows(&m), evidence, "a rerun is idempotent");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn agent_feed_pi_cursor_saved_against_the_old_full_system_stream_resets_once_without_duplicates() {
    let (root, store) = pi_system_store(0);
    let reader = pi::PiSource::new(store);
    let m = Memory::open_in_memory().unwrap();
    // Shape of a cursor persisted before system records were compacted: its offset lies past the
    // (now much shorter) stream and its hash cannot match.
    let old = json!({"source":"pi","kind":"read","session_id":PI_SYSTEM_SESSION,"actor_id":null,"offset":130_000,"prefix_hash":"12345"});
    m.agent_feed_cursor_set(Source::Pi, PI_SYSTEM_SESSION, None,
        &FeedCursor { next_line: 3, reader_cursor: old.to_string(), updated_at: NOW }).unwrap();
    let outcome = pi_feed(&m, &reader, 2);
    assert_eq!(outcome.coverage, Coverage::Complete, "{outcome:?}");
    let first = rows(&m);
    assert!(!first.is_empty());
    // The reset re-reads from line 0, so sequences are the filtered line indexes again (no stale 3-based keys).
    let again = pi_feed(&m, &reader, 2);
    assert_eq!(again.coverage, Coverage::Complete);
    assert_eq!(rows(&m), first, "no duplicate rows after the reset");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn agent_feed_pi_system_record_then_a_longer_session_advances_and_persists_the_cursor() {
    let (root, store) = pi_system_store(200);
    let reader = pi::PiSource::new(store);
    let m = Memory::open_in_memory().unwrap();
    let first = pi_feed(&m, &reader, 2);
    assert_eq!((first.coverage, first.pages_read), (Coverage::Partial, 2), "{first:?}");
    let saved = pi_cursor(&m).expect("the cursor moved past the compacted system record");
    assert!(saved.next_line >= 1 && saved.next_line <= first.lines_seen, "{saved:?} {first:?}");
    assert!(!rows(&m).is_empty(), "assistant/toolResult evidence from the first pages");
    let mut done = first;
    for _ in 0..20 {
        if done.coverage == Coverage::Complete { break; }
        done = pi_feed(&m, &reader, 2);
        assert_ne!(done.coverage, Coverage::Stalled, "{done:?}");
    }
    assert_eq!(done.coverage, Coverage::Complete);
    assert_eq!(rows(&m).len(), 201, "tc1 plus 200 extra pairs, one row each");
    std::fs::remove_dir_all(root).unwrap();
}

/// odd/tasks/observer-idle-load.md S3: the feed's own store (`feed_scoped`) keeps what it filtered, and the feed writes
/// exactly the same outcomes, cursors and rows as over a store that reads the file on every page.
#[test]
fn agent_feed_over_a_feed_scoped_store_writes_exactly_what_the_plain_store_writes() {
    let mut transcript = vec![];
    for n in 0..300u64 {
        transcript.push(use_line(&format!("tu{n}"), &format!("echo {n} ñ")));
        transcript.push(result_line(&format!("tu{n}"), &format!("error: failure {n}"), n % 3 == 0));
    }
    let (root, plain) = real_claude_store(&transcript);
    let feed = NativeTranscriptStore::new(vec![(crate::native_transcript::NativeSource::Claude, root.join("claude"))]).feed_scoped();
    let (plain_memory, feed_memory) = (Memory::open_in_memory().unwrap(), Memory::open_in_memory().unwrap());
    for run in 0..40 {
        let expected = real_feed(&plain_memory, &NativeReader { store: &plain, source: Source::Claude }, 2);
        let got = real_feed(&feed_memory, &NativeReader { store: &feed, source: Source::Claude }, 2);
        assert_eq!(got, expected, "run {run}");
        assert_eq!(real_cursor(&feed_memory), real_cursor(&plain_memory), "run {run}");
        if run == 3 {
            // The transcript grows between two passes: both stores see the appended lines.
            let path = root.join("claude").join("proj").join(format!("{REAL_SESSION}.jsonl"));
            let grown = format!("{}{}\n{}\n", std::fs::read_to_string(&path).unwrap(), use_line("late", "echo late"), result_line("late", "error: late", true));
            std::fs::write(&path, grown).unwrap();
        }
        if expected.coverage == Coverage::Complete && run > 3 { break; }
    }
    assert_eq!(real_cursor(&feed_memory).is_some(), true);
    assert_eq!(rows(&feed_memory), rows(&plain_memory));
    assert!(rows(&plain_memory).len() > 300, "every pair and the late one were fed");
    let _ = std::fs::remove_dir_all(root);
}

/// odd/tasks/observer-idle-load.md S2-S3: the feed's own Pi store (`feed_scoped`) reuses its walk and kept headers,
/// and the feed writes exactly the same outcomes, cursors and rows as over a store that walks the tree on every call,
/// including when the session grows between two passes.
#[test]
fn agent_feed_over_a_feed_scoped_pi_store_writes_exactly_what_the_plain_store_writes() {
    let (root, plain) = pi_system_store(300);
    let feed = std::sync::Arc::new(crate::pi_transcript::TranscriptStore::new(vec![root.join("sessions")]).feed_scoped());
    let (plain_reader, feed_reader) = (pi::PiSource::new(plain), pi::PiSource::new(feed));
    let (plain_memory, feed_memory) = (Memory::open_in_memory().unwrap(), Memory::open_in_memory().unwrap());
    let path = root.join("sessions").join(format!("{PI_SYSTEM_SESSION}.jsonl"));
    for run in 0..60 {
        let expected = pi_feed(&plain_memory, &plain_reader, 2);
        let got = pi_feed(&feed_memory, &feed_reader, 2);
        assert_eq!(got, expected, "run {run}");
        assert_eq!(pi_cursor(&feed_memory), pi_cursor(&plain_memory), "run {run}");
        if run == 3 {
            // The session grows between two passes: both stores see the appended lines.
            let late = [
                json!({"type":"message","id":"la","message":{"role":"assistant","content":[{"type":"toolCall","id":"late","name":"bash","arguments":{"command":"echo late"}}]}}),
                json!({"type":"message","id":"lr","message":{"role":"toolResult","toolCallId":"late","toolName":"bash","isError":true,"content":[{"type":"text","text":"error: late"}]}}),
            ];
            let grown = format!("{}{}\n{}\n", std::fs::read_to_string(&path).unwrap(), late[0], late[1]);
            std::fs::write(&path, grown).unwrap();
        }
        if expected.coverage == Coverage::Complete && run > 3 { break; }
    }
    assert_eq!(pi_feed(&plain_memory, &plain_reader, 2).coverage, Coverage::Complete, "the fixture was fed to the end");
    assert_eq!(rows(&feed_memory), rows(&plain_memory));
    assert_eq!(rows(&plain_memory).len(), 302, "tc1, 300 extra pairs and the late one, one row each");
    std::fs::remove_dir_all(root).unwrap();
}
