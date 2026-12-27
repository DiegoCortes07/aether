//! Scheduling pass through fakes: a synthetic lister and synthetic page readers, an in-memory
//! store and an explicit clock. No real session, file, thread or sleep is touched.
//! Assertions go only through public surfaces: `Scheduler::tick`'s report, `Scheduler::coverage`
//! and Memory's public rows.
use super::schedule::*;
use super::{Coverage, PageReader, READER_UNAVAILABLE};
use crate::persistence::agent_digest::AgentDigestPolicy;
use crate::persistence::Memory;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

const NOW: u64 = 4_000_000_000;
const SECRET: &str = "sk-syntheticCredential987654321";

fn key(source: Source, session: &str, actor: Option<&str>) -> StreamKey {
    StreamKey { source, session_id: session.into(), actor_id: actor.map(str::to_owned) }
}

fn source_name(source: Source) -> &'static str {
    match source { Source::Claude => "claude", Source::Codex => "codex", Source::Pi => "pi", Source::OpenCode => "opencode", Source::Agy => "agy", Source::Terminal => "terminal", Source::Unknown => "unknown" }
}

/// One row the lister reports: a session id, an optional subagent actor and its `updatedMs`.
#[derive(Clone, Debug)]
struct Session { source: Source, id: String, actor: Option<String>, updated_ms: u64 }

fn session(source: Source, id: &str, updated_ms: u64) -> Session {
    Session { source, id: id.into(), actor: None, updated_ms }
}
fn actor_session(source: Source, id: &str, actor: &str, updated_ms: u64) -> Session {
    Session { source, id: id.into(), actor: Some(actor.into()), updated_ms }
}

/// Same JSON shape as `NativeTranscriptStore::list`: newest first, `next` while more remain.
struct FakeLister {
    sessions: RefCell<Vec<Session>>,
    /// How many rows one page may carry, so `next` has to be followed.
    page_cap: usize,
    /// Sources whose listing fails; their error text must never reach the report.
    failing: Vec<Source>,
    calls: RefCell<Vec<(Source, Option<Value>, usize)>>,
}
impl FakeLister {
    fn new(sessions: &[Session]) -> Self {
        Self { sessions: RefCell::new(sessions.to_vec()), page_cap: 50, failing: vec![], calls: RefCell::new(vec![]) }
    }
    fn page_cap(mut self, cap: usize) -> Self { self.page_cap = cap; self }
    fn failing(mut self, source: Source) -> Self { self.failing.push(source); self }
    /// Change the reported `updatedMs` of one stream without rebuilding the fixture.
    fn touch(&self, source: Source, session: &str, actor: Option<&str>, updated_ms: u64) {
        let mut sessions = self.sessions.borrow_mut();
        let found = sessions.iter().position(|s| {
            s.source == source && s.id == session && s.actor.as_deref() == actor
        });
        if let Some(index) = found { sessions[index].updated_ms = updated_ms; }
    }
    fn calls(&self) -> Vec<(Source, Option<Value>, usize)> { self.calls.borrow().clone() }
}
impl SessionLister for FakeLister {
    fn list(&self, source: Source, cursor: Option<Value>, limit: usize) -> Result<Value, String> {
        self.calls.borrow_mut().push((source, cursor.clone(), limit));
        if self.failing.contains(&source) { return Err("synthetic list failure".into()); }
        let skip = cursor.as_ref().map_or(0, |c| c["skip"].as_u64().unwrap_or(0) as usize);
        let mut found: Vec<Session> =
            self.sessions.borrow().iter().filter(|s| s.source == source).cloned().collect();
        found.sort_by(|a, b| b.updated_ms.cmp(&a.updated_ms)
            .then_with(|| a.id.cmp(&b.id)).then_with(|| a.actor.cmp(&b.actor)));
        let page = limit.clamp(1, self.page_cap);
        let start = skip.min(found.len());
        let end = (start + page).min(found.len());
        let sessions: Vec<Value> = found[start..end].iter().map(|s| {
            let mut row = json!({"source": source_name(s.source), "id": s.id,
                "updatedMs": s.updated_ms, "actorId": Value::Null});
            if let Some(actor) = &s.actor { row["actorId"] = json!(actor); row["parentSessionId"] = json!(s.id); }
            row
        }).collect();
        let next = (end < found.len())
            .then(|| json!({"source": source_name(source), "kind": "list", "skip": end}));
        let state = if found.is_empty() { "empty" } else { "available" };
        Ok(json!({"source": source_name(source), "state": state, "sessions": sessions,
            "next": next, "warnings": []}))
    }
}

/// Same page shape `feed_once` already consumes: `state`, `content`, `next`, `eof`, `warnings`.
struct FakeReader {
    streams: RefCell<Vec<(StreamKey, Vec<String>)>>,
    /// Streams the reader reports as `limited` (retained file over its read limit).
    limited: RefCell<Vec<StreamKey>>,
    /// Streams whose read fails, as a real reader does for an unreadable source.
    failing: RefCell<Vec<StreamKey>>,
    /// Every read attempt, with the cursor the caller used: proves a resume, and proves a retry.
    calls: RefCell<Vec<(StreamKey, Option<Value>)>>,
    log: Option<Rc<RefCell<Vec<&'static str>>>>,
    reads: RefCell<usize>,
}
impl FakeReader {
    fn new(streams: &[(StreamKey, Vec<String>)]) -> Self {
        Self { streams: RefCell::new(streams.to_vec()), limited: RefCell::new(vec![]),
            failing: RefCell::new(vec![]), calls: RefCell::new(vec![]), log: None, reads: RefCell::new(0) }
    }
    fn with_log(mut self, log: Rc<RefCell<Vec<&'static str>>>) -> Self { self.log = Some(log); self }
    fn limited(mut self, stream: &StreamKey) -> Self { self.limited.borrow_mut().push(stream.clone()); self }
    fn unlimit(&self, stream: &StreamKey) { self.limited.borrow_mut().retain(|k| k != stream); }
    fn failing(mut self, stream: &StreamKey) -> Self { self.failing.borrow_mut().push(stream.clone()); self }
    fn clear_failure(&self, stream: &StreamKey) { self.failing.borrow_mut().retain(|k| k != stream); }
    fn reads_for(&self, stream: &StreamKey) -> usize {
        self.calls.borrow().iter().filter(|(k, _)| k == stream).count()
    }
    fn cursors_for(&self, stream: &StreamKey) -> Vec<Option<Value>> {
        self.calls.borrow().iter().filter(|(k, _)| k == stream).map(|(_, c)| c.clone()).collect()
    }
    fn set_pages(&self, stream: &StreamKey, pages: Vec<String>) {
        let mut streams = self.streams.borrow_mut();
        match streams.iter().position(|(k, _)| k == stream) {
            Some(index) => streams[index].1 = pages,
            None => streams.push((stream.clone(), pages)),
        }
    }
    fn reads(&self) -> usize { *self.reads.borrow() }
    fn find(&self, session_id: &str, actor_id: Option<&str>) -> Result<Source, String> {
        self.streams.borrow().iter()
            .find(|(k, _)| k.session_id == session_id && k.actor_id.as_deref() == actor_id)
            .map(|(k, _)| k.source).ok_or_else(|| "session not found".to_owned())
    }
}
impl PageReader for FakeReader {
    fn read(&self, session_id: &str, actor_id: Option<&str>, cursor: Option<Value>, _page_chars: usize) -> Result<Value, String> {
        *self.reads.borrow_mut() += 1;
        if let Some(log) = &self.log { log.borrow_mut().push("read"); }
        let source = self.find(session_id, actor_id)?;
        let stream = StreamKey { source, session_id: session_id.into(), actor_id: actor_id.map(str::to_owned) };
        self.calls.borrow_mut().push((stream.clone(), cursor.clone()));
        if self.failing.borrow().contains(&stream) { return Err("synthetic reader failure".into()); }
        if self.limited.borrow().contains(&stream) {
            return Ok(json!({"source": source_name(source), "sessionId": session_id, "state": "limited",
                "content": "", "next": Value::Null, "eof": false,
                "warnings": ["sin datos: synthetic retention limit"]}));
        }
        let pages = self.streams.borrow().iter()
            .find(|(k, _)| k == &stream).map(|(_, p)| p.clone())
            .ok_or_else(|| "session not found".to_owned())?;
        // Page `i` is `pages[i]` and its cursor is `{"page": i}`; only the last page is EOF.
        let index = cursor.as_ref().map_or(0, |c| c["page"].as_u64().unwrap_or(u64::MAX) as usize);
        let content = pages.get(index).ok_or_else(|| "invalid or stale cursor".to_owned())?;
        let eof = index + 1 == pages.len();
        let next = if eof { Value::Null } else { json!({"page": index + 1}) };
        let state = if content.is_empty() { "empty" } else { "available" };
        Ok(json!({"source": source_name(source), "sessionId": session_id, "state": state,
            "content": content, "next": next, "eof": eof, "warnings": []}))
    }
}

struct FakeFactory { claude: FakeReader, codex: FakeReader }
impl FakeFactory {
    fn new(claude: FakeReader, codex: FakeReader) -> Self { Self { claude, codex } }
}
impl ReaderFactory for FakeFactory {
    fn reader(&self, source: Source) -> &dyn PageReader {
        match source { Source::Codex => &self.codex, _ => &self.claude }
    }
}

fn empty_reader() -> FakeReader { FakeReader::new(&[]) }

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
    json!({"type":"event_msg","payload":{"type":"exec_command_end","call_id":id,
        "exit_code":exit,"stdout":"","stderr":stderr}}).to_string()
}
fn chat_line() -> String { json!({"type":"user","message":{"role":"user","content":"hello"}}).to_string() }
/// Newline-terminated filtered lines, as the sanctioned reader emits them.
fn lines(items: &[String]) -> String { items.iter().map(|l| format!("{l}\n")).collect() }
/// One Claude page carrying exactly one retained tool result.
fn claude_page(id: &str, command: &str) -> String {
    lines(&[chat_line(), use_line(id, command), result_line(id, "error: boom", true)])
}
/// One Codex page carrying exactly one retained tool result.
fn codex_page(id: &str, command: &str) -> String {
    lines(&[codex_call(id, command), codex_end(id, 3, "boom")])
}

fn tick(scheduler: &mut Scheduler, memory: &Memory, lister: &FakeLister, readers: &FakeFactory,
        now_ms: u64, opts: &TickOptions) -> TickReport {
    let stop = AtomicBool::new(false);
    scheduler.tick(memory, lister, readers, now_ms, AgentDigestPolicy::default(), opts, &stop, &|| {})
}
fn tick_with(scheduler: &mut Scheduler, memory: &Memory, lister: &FakeLister, readers: &FakeFactory,
             now_ms: u64, opts: &TickOptions, stop: &AtomicBool, pause: &dyn Fn()) -> TickReport {
    scheduler.tick(memory, lister, readers, now_ms, AgentDigestPolicy::default(), opts, stop, pause)
}
fn rows(memory: &Memory) -> Vec<crate::persistence::agent_digest::AgentDigestRow> {
    memory.agent_store_rows(1000).unwrap()
}

#[test]
fn agent_schedule_first_tick_feeds_recent_streams() {
    let memory = Memory::open_in_memory().unwrap();
    let mut scheduler = Scheduler::new();
    let lister = FakeLister::new(&[
        session(Source::Claude, "s-claude", NOW - 1_000),
        session(Source::Codex, "s-codex", NOW - 2_000),
    ]);
    let readers = FakeFactory::new(
        FakeReader::new(&[(key(Source::Claude, "s-claude", None), vec![claude_page("c1", "cargo test")])]),
        FakeReader::new(&[(key(Source::Codex, "s-codex", None), vec![codex_page("x1", "npm test")])]),
    );
    let report = tick(&mut scheduler, &memory, &lister, &readers, NOW, &TickOptions::default());
    assert_eq!(report, TickReport {
        streams_listed: 2, streams_fed: 2, streams_skipped_unchanged: 0, streams_skipped_old: 0,
        records_accepted: 2, records_rejected: 0, complete: 2, partial: 0, limited: 0, stalled: 0,
        unavailable: 0, listing_error: None, stopped: false,
    });
    assert_eq!(rows(&memory).len(), 2);
    let coverage = scheduler.coverage();
    assert_eq!(coverage.len(), 2);
    assert!(coverage.iter().all(|(_, c)| *c == Coverage::Complete), "{coverage:?}");
    let mut sorted = coverage.clone();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(coverage, sorted, "coverage is reported in a deterministic order");
}

#[test]
fn agent_schedule_unchanged_complete_stream_is_skipped() {
    let memory = Memory::open_in_memory().unwrap();
    let mut scheduler = Scheduler::new();
    let lister = FakeLister::new(&[session(Source::Claude, "s-1", NOW - 1_000)]);
    let readers = FakeFactory::new(
        FakeReader::new(&[(key(Source::Claude, "s-1", None), vec![claude_page("c1", "cargo test")])]),
        empty_reader(),
    );
    let first = tick(&mut scheduler, &memory, &lister, &readers, NOW, &TickOptions::default());
    assert_eq!((first.streams_fed, first.records_accepted, first.complete), (1, 1, 1));
    let second = tick(&mut scheduler, &memory, &lister, &readers, NOW, &TickOptions::default());
    assert_eq!(second.streams_skipped_unchanged, 1, "the same updatedMs means the stream is unchanged");
    assert_eq!(second.streams_fed, 0);
    assert_eq!(second.records_accepted, 0);
    assert_eq!(rows(&memory).len(), 1, "no new rows were stored");
}

#[test]
fn agent_schedule_changed_updated_ms_refeeds() {
    let memory = Memory::open_in_memory().unwrap();
    let mut scheduler = Scheduler::new();
    let lister = FakeLister::new(&[session(Source::Claude, "s-1", NOW - 1_000)]);
    let stream = key(Source::Claude, "s-1", None);
    let readers = FakeFactory::new(
        FakeReader::new(&[(stream.clone(), vec![claude_page("c1", "cargo test")])]),
        empty_reader(),
    );
    assert_eq!(tick(&mut scheduler, &memory, &lister, &readers, NOW, &TickOptions::default()).streams_fed, 1);
    assert_eq!(rows(&memory).len(), 1);
    // The transcript grew and the lister reports a newer updatedMs for the same stream.
    let grown = format!("{}{}", claude_page("c1", "cargo test"), claude_page("c2", "cargo build"));
    readers.claude.set_pages(&stream, vec![grown]);
    lister.touch(Source::Claude, "s-1", None, NOW + 60_000);
    let report = tick(&mut scheduler, &memory, &lister, &readers, NOW + 60_000, &TickOptions::default());
    assert_eq!(report.streams_fed, 1, "a changed updatedMs always refeeds");
    assert_eq!(report.streams_skipped_unchanged, 0);
    assert_eq!(rows(&memory).len(), 2, "the new record is stored once");
}

#[test]
fn agent_schedule_partial_stream_is_revisited_unchanged() {
    let memory = Memory::open_in_memory().unwrap();
    let mut scheduler = Scheduler::new();
    let lister = FakeLister::new(&[session(Source::Claude, "s-1", NOW - 1_000)]);
    let stream = key(Source::Claude, "s-1", None);
    let readers = FakeFactory::new(
        FakeReader::new(&[(stream.clone(), vec![claude_page("c1", "cargo test"), claude_page("c2", "cargo build")])]),
        empty_reader(),
    );
    let opts = TickOptions { max_sessions: 200, max_pages: 1 };
    let first = tick(&mut scheduler, &memory, &lister, &readers, NOW, &opts);
    assert_eq!((first.streams_fed, first.partial, first.complete), (1, 1, 0));
    assert_eq!(rows(&memory).len(), 1);
    // Same updatedMs: a Partial stream still has data to read, so it is not skipped.
    let second = tick(&mut scheduler, &memory, &lister, &readers, NOW, &opts);
    assert_eq!(second.streams_fed, 1);
    assert_eq!(second.streams_skipped_unchanged, 0);
    assert_eq!(second.complete, 1);
    assert_eq!(rows(&memory).len(), 2);
    assert_eq!(scheduler.coverage(), vec![(stream, Coverage::Complete)]);
}

#[test]
fn agent_schedule_old_sessions_are_skipped_by_retention() {
    let memory = Memory::open_in_memory().unwrap();
    let mut scheduler = Scheduler::new();
    let policy = AgentDigestPolicy::default();
    let old = NOW - policy.retention_ms - 1;
    let lister = FakeLister::new(&[
        session(Source::Claude, "s-recent", NOW - 1_000),
        session(Source::Claude, "s-old", old),
    ]);
    // Both streams are perfectly readable: only the retention rule may keep the old one out.
    let readers = FakeFactory::new(FakeReader::new(&[
        (key(Source::Claude, "s-recent", None), vec![claude_page("c1", "cargo test")]),
        (key(Source::Claude, "s-old", None), vec![claude_page("c2", "cargo build")]),
    ]), empty_reader());
    let report = tick(&mut scheduler, &memory, &lister, &readers, NOW, &TickOptions::default());
    assert_eq!(report.streams_listed, 2);
    assert_eq!(report.streams_skipped_old, 1);
    assert_eq!(report.streams_fed, 1);
    let stored = rows(&memory);
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].pointer.session_id, "s-recent");
}

#[test]
fn agent_schedule_limited_stream_is_not_retried_until_it_changes() {
    let memory = Memory::open_in_memory().unwrap();
    let mut scheduler = Scheduler::new();
    let lister = FakeLister::new(&[session(Source::Claude, "s-1", NOW - 1_000)]);
    let stream = key(Source::Claude, "s-1", None);
    let readers = FakeFactory::new(
        FakeReader::new(&[(stream.clone(), vec![claude_page("c1", "cargo test")])]).limited(&stream),
        empty_reader(),
    );
    let first = tick(&mut scheduler, &memory, &lister, &readers, NOW, &TickOptions::default());
    assert_eq!((first.streams_fed, first.limited), (1, 1));
    assert_eq!(first.records_accepted, 0);
    assert!(rows(&memory).is_empty());
    assert_eq!(scheduler.coverage(), vec![(stream.clone(), Coverage::Limited)],
        "a limited stream is always visible in coverage");
    let second = tick(&mut scheduler, &memory, &lister, &readers, NOW, &TickOptions::default());
    assert_eq!(second.streams_fed, 0, "unlimited re-reading of a limited source is not progress");
    assert_eq!(second.streams_skipped_unchanged, 1);
    assert!(rows(&memory).is_empty());
    assert_eq!(scheduler.coverage(), vec![(stream.clone(), Coverage::Limited)]);
    // The source changed (e.g. the file shrank under the limit): retry, and it now feeds.
    readers.claude.unlimit(&stream);
    lister.touch(Source::Claude, "s-1", None, NOW + 1_000);
    let third = tick(&mut scheduler, &memory, &lister, &readers, NOW + 1_000, &TickOptions::default());
    assert_eq!(third.streams_fed, 1);
    assert_eq!(third.complete, 1);
    assert_eq!(rows(&memory).len(), 1);
    assert_eq!(scheduler.coverage(), vec![(stream, Coverage::Complete)]);
}

#[test]
fn agent_schedule_listing_error_for_one_source_does_not_stop_the_other() {
    let memory = Memory::open_in_memory().unwrap();
    let mut scheduler = Scheduler::new();
    let lister = FakeLister::new(&[
        session(Source::Claude, "s-claude", NOW - 1_000),
        session(Source::Codex, "s-codex", NOW - 2_000),
    ]).failing(Source::Codex);
    let readers = FakeFactory::new(
        FakeReader::new(&[(key(Source::Claude, "s-claude", None), vec![claude_page("c1", "cargo test")])]),
        FakeReader::new(&[(key(Source::Codex, "s-codex", None), vec![codex_page("x1", "npm test")])]),
    );
    let report = tick(&mut scheduler, &memory, &lister, &readers, NOW, &TickOptions::default());
    assert_eq!(report.listing_error, Some(LISTING_UNAVAILABLE));
    assert!(!report.listing_error.unwrap().contains("synthetic"),
        "the lister's own error text is never surfaced");
    assert_eq!(report.streams_fed, 1);
    assert_eq!(rows(&memory).len(), 1);
    assert_eq!(rows(&memory)[0].pointer.source, Source::Claude);
    // A listing failure is reported through listing_error, not as a stream.
    assert_eq!(scheduler.coverage(), vec![(key(Source::Claude, "s-claude", None), Coverage::Complete)]);
}

#[test]
fn agent_schedule_subagent_actor_streams_are_independent() {
    let memory = Memory::open_in_memory().unwrap();
    let mut scheduler = Scheduler::new();
    let lister = FakeLister::new(&[
        session(Source::Claude, "s-1", NOW - 1_000),
        actor_session(Source::Claude, "s-1", "a1", NOW - 2_000),
        actor_session(Source::Claude, "s-1", "a2", NOW - 3_000),
    ]);
    let readers = FakeFactory::new(FakeReader::new(&[
        (key(Source::Claude, "s-1", None), vec![claude_page("p1", "cargo test")]),
        (key(Source::Claude, "s-1", Some("a1")), vec![claude_page("b1", "cargo build")]),
        (key(Source::Claude, "s-1", Some("a2")), vec![claude_page("b2", "npm test")]),
    ]), empty_reader());
    let report = tick(&mut scheduler, &memory, &lister, &readers, NOW, &TickOptions::default());
    assert_eq!((report.streams_listed, report.streams_fed, report.records_accepted), (3, 3, 3));
    let stored = rows(&memory);
    assert_eq!(stored.len(), 3);
    let actors: BTreeSet<Option<String>> = stored.iter().map(|r| r.pointer.actor_id.clone()).collect();
    assert_eq!(actors, BTreeSet::from([None, Some("a1".to_owned()), Some("a2".to_owned())]),
        "each row carries its own actor");
    assert!(stored.iter().all(|r| r.pointer.session_id == "s-1"));
    assert_eq!(scheduler.coverage().len(), 3, "coverage is per stream, not per session");
}

#[test]
fn agent_schedule_stop_before_tick_feeds_nothing() {
    let memory = Memory::open_in_memory().unwrap();
    let mut scheduler = Scheduler::new();
    let lister = FakeLister::new(&[session(Source::Claude, "s-1", NOW - 1_000)]);
    let readers = FakeFactory::new(
        FakeReader::new(&[(key(Source::Claude, "s-1", None), vec![claude_page("c1", "cargo test")])]),
        empty_reader(),
    );
    let stop = AtomicBool::new(true);
    let report = tick_with(&mut scheduler, &memory, &lister, &readers, NOW, &TickOptions::default(), &stop, &|| {});
    assert!(report.stopped);
    assert_eq!((report.streams_fed, report.records_accepted), (0, 0));
    assert!(rows(&memory).is_empty());
    assert_eq!(readers.claude.reads(), 0, "nothing is read after shutdown");
    assert!(scheduler.coverage().is_empty());
}

#[test]
fn agent_schedule_stop_set_by_pause_feeds_exactly_one_stream() {
    let memory = Memory::open_in_memory().unwrap();
    let mut scheduler = Scheduler::new();
    let lister = FakeLister::new(&[
        session(Source::Claude, "s-1", NOW - 1_000),
        session(Source::Claude, "s-2", NOW - 2_000),
    ]);
    let readers = FakeFactory::new(FakeReader::new(&[
        (key(Source::Claude, "s-1", None), vec![claude_page("c1", "cargo test")]),
        (key(Source::Claude, "s-2", None), vec![claude_page("c2", "cargo build")]),
    ]), empty_reader());
    let stop = AtomicBool::new(false);
    let pause = || stop.store(true, Ordering::SeqCst);
    let report = tick_with(&mut scheduler, &memory, &lister, &readers, NOW, &TickOptions::default(), &stop, &pause);
    assert!(report.stopped);
    assert_eq!(report.streams_fed, 1, "the stop flag is honoured between streams");
    assert_eq!(report.records_accepted, 1);
    assert_eq!(rows(&memory).len(), 1);
}

#[test]
fn agent_schedule_pause_is_called_between_streams_only() {
    let memory = Memory::open_in_memory().unwrap();
    let mut scheduler = Scheduler::new();
    let lister = FakeLister::new(&[
        session(Source::Claude, "s-1", NOW - 1_000),
        session(Source::Claude, "s-2", NOW - 2_000),
        session(Source::Claude, "s-3", NOW - 3_000),
    ]);
    let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));
    let readers = FakeFactory::new(FakeReader::new(&[
        (key(Source::Claude, "s-1", None), vec![claude_page("c1", "cargo test")]),
        (key(Source::Claude, "s-2", None), vec![claude_page("c2", "cargo build")]),
        (key(Source::Claude, "s-3", None), vec![claude_page("c3", "npm test")]),
    ]).with_log(log.clone()), empty_reader());
    let paused = || log.borrow_mut().push("pause");
    let stop = AtomicBool::new(false);
    let report = tick_with(&mut scheduler, &memory, &lister, &readers, NOW, &TickOptions::default(), &stop, &paused);
    assert_eq!(report.streams_fed, 3);
    let events = log.borrow().clone();
    assert_eq!(events.iter().filter(|e| **e == "pause").count(), report.streams_fed - 1);
    assert_eq!(events.first(), Some(&"read"), "never paused before the first stream");
    assert_eq!(events.last(), Some(&"read"), "never paused after the last stream");
    assert_eq!(rows(&memory).len(), 3);
}

#[test]
fn agent_schedule_max_sessions_bound_and_list_paging() {
    let sessions: Vec<Session> = (0..5)
        .map(|i| session(Source::Claude, &format!("s-{i}"), NOW - 1_000 - i as u64))
        .collect();
    let streams: Vec<(StreamKey, Vec<String>)> = (0..5)
        .map(|i| (key(Source::Claude, &format!("s-{i}"), None), vec![claude_page(&format!("c{i}"), "cargo test")]))
        .collect();
    // The bound is respected, reported, and nothing past it is listed.
    let memory = Memory::open_in_memory().unwrap();
    let mut scheduler = Scheduler::new();
    let lister = FakeLister::new(&sessions);
    let readers = FakeFactory::new(FakeReader::new(&streams), empty_reader());
    let opts = TickOptions { max_sessions: 3, max_pages: 1 };
    let report = tick(&mut scheduler, &memory, &lister, &readers, NOW, &opts);
    assert_eq!(report.streams_listed, 3);
    assert_eq!(report.streams_fed, 3);
    assert_eq!(rows(&memory).len(), 3);
    let calls = lister.calls();
    assert_eq!(calls.len(), 1, "no further page is requested once the bound is reached");
    assert_eq!(calls[0].2, 3, "only the remaining allowance is asked for");
    // `next` is followed until the bound or the end of the listing.
    let memory = Memory::open_in_memory().unwrap();
    let mut scheduler = Scheduler::new();
    let lister = FakeLister::new(&sessions).page_cap(2);
    let readers = FakeFactory::new(FakeReader::new(&streams), empty_reader());
    let opts = TickOptions { max_sessions: 5, max_pages: 1 };
    let report = tick(&mut scheduler, &memory, &lister, &readers, NOW, &opts);
    assert_eq!((report.streams_listed, report.streams_fed), (5, 5));
    assert_eq!(rows(&memory).len(), 5);
    let calls = lister.calls();
    assert_eq!(calls.len(), 3, "two pages of two plus one: `next` was followed");
    assert!(calls.iter().all(|(_, _, limit)| (1..=50).contains(limit)),
        "the lister's own 1..=50 limit range is respected: {calls:?}");
}

#[test]
fn agent_schedule_rejected_identity_is_counted_and_does_not_abort() {
    let memory = Memory::open_in_memory().unwrap();
    let mut scheduler = Scheduler::new();
    let lister = FakeLister::new(&[
        session(Source::Claude, "s-good", NOW - 1_000),
        session(Source::Claude, "s-poison", NOW - 2_000),
    ]);
    let good = key(Source::Claude, "s-good", None);
    let poison = key(Source::Claude, "s-poison", None);
    // The stream identity is valid; the store refuses the credential-shaped *call* id, which is the
    // one identity the feed cursor does not validate. The refusal must be counted, not fatal.
    let readers = FakeFactory::new(FakeReader::new(&[
        (good.clone(), vec![claude_page("c1", "cargo test")]),
        (poison.clone(), vec![claude_page(SECRET, "cargo build")]),
    ]), empty_reader());
    let report = tick(&mut scheduler, &memory, &lister, &readers, NOW, &TickOptions::default());
    assert_eq!(report.streams_fed, 2, "one refused record does not abort the pass");
    assert_eq!(report.records_rejected, 1);
    assert_eq!(report.records_accepted, 1);
    let stored = rows(&memory);
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].pointer.session_id, "s-good");
    let coverage = scheduler.coverage();
    assert_eq!(coverage.len(), 2);
    assert!(coverage.iter().any(|(k, c)| k == &poison && *c == Coverage::Complete));
    assert!(coverage.iter().any(|(k, c)| k == &good && *c == Coverage::Complete));
}

#[test]
fn agent_schedule_secret_never_reaches_rows_or_report() {
    let memory = Memory::open_in_memory().unwrap();
    let mut scheduler = Scheduler::new();
    let lister = FakeLister::new(&[session(Source::Claude, "s-1", NOW - 1_000)]);
    let command = format!("export API_KEY={SECRET}");
    let readers = FakeFactory::new(
        FakeReader::new(&[(key(Source::Claude, "s-1", None), vec![claude_page("c1", &command)])]),
        empty_reader(),
    );
    let report = tick(&mut scheduler, &memory, &lister, &readers, NOW, &TickOptions::default());
    assert_eq!(report.records_accepted, 1);
    let stored = rows(&memory);
    assert_eq!(stored.len(), 1);
    let dump = format!("{:?}{:?}{:?}", stored, report, scheduler.coverage());
    assert!(!dump.contains(SECRET), "the raw key never reaches a row or a report: {dump}");
    assert!(!dump.contains("sk-syntheticCredential"), "not even a recognizable prefix: {dump}");
    assert!(dump.contains("[redacted]"), "the stored command is masked instead: {dump}");
}

#[test]
fn agent_schedule_multi_page_budget_reaches_complete_in_one_tick() {
    let memory = Memory::open_in_memory().unwrap();
    let mut scheduler = Scheduler::new();
    let lister = FakeLister::new(&[session(Source::Claude, "s-1", NOW - 1_000)]);
    let stream = key(Source::Claude, "s-1", None);
    // Two filtered pages: with a budget of one this stream would end Partial.
    let readers = FakeFactory::new(FakeReader::new(&[(stream.clone(), vec![
        claude_page("c1", "cargo test"),
        claude_page("c2", "cargo build"),
    ])]), empty_reader());
    let opts = TickOptions { max_sessions: 200, max_pages: 2 };
    let report = tick(&mut scheduler, &memory, &lister, &readers, NOW, &opts);
    assert_eq!((report.streams_fed, report.complete, report.partial), (1, 1, 0),
        "a two-page budget finishes the stream in a single pass");
    assert_eq!(report.records_accepted, 2);
    assert_eq!(rows(&memory).len(), 2);
    assert_eq!(scheduler.coverage(), vec![(stream.clone(), Coverage::Complete)]);
    assert_eq!(readers.claude.cursors_for(&stream), vec![None, Some(json!({"page": 1}))],
        "the second page was read from the first page's cursor, so both pages of the budget were used");
}

#[test]
fn a_long_native_record_can_span_ticks_without_moving_the_durable_cursor_mid_line() {
    let memory = Memory::open_in_memory().unwrap();
    let mut scheduler = Scheduler::new();
    let lister = FakeLister::new(&[session(Source::Claude, "long", NOW)]);
    let stream = key(Source::Claude, "long", None);
    let first = format!(r#"{{"type":"user","message":{{"role":"user","content":"{SECRET}"#);
    let readers = FakeFactory::new(FakeReader::new(&[(stream.clone(), vec![
        first, "x".repeat(super::PAGE_CHARS), "\"}}\n".into(), claude_page("c1", "cargo test"),
    ])]), empty_reader());
    let opts = TickOptions { max_sessions: 10, max_pages: 2 };
    let report = tick(&mut scheduler, &memory, &lister, &readers, NOW, &opts);
    assert_eq!((report.partial, report.stalled, report.records_accepted), (1, 0, 0));
    assert_eq!(readers.claude.reads_for(&stream), 2);
    assert!(memory.agent_feed_cursor_get(Source::Claude, "long", None).unwrap().is_none());
    assert!(!format!("{scheduler:?}").contains(SECRET));
    let done = tick(&mut scheduler, &memory, &lister, &readers, NOW + 1, &opts);
    assert_eq!((done.complete, done.records_accepted), (1, 1));
    assert_eq!(readers.claude.cursors_for(&stream), vec![None, Some(json!({"page":1})),
        Some(json!({"page":2})), Some(json!({"page":3}))]);
    assert_eq!(memory.agent_feed_cursor_get(Source::Claude, "long", None).unwrap().unwrap().next_line, 1);
    assert_eq!(rows(&memory).len(), 1);
}

#[test]
fn a_full_shared_carry_budget_does_not_stall_an_unchanged_native_stream() {
    let memory = Memory::open_in_memory().unwrap();
    let mut scheduler = Scheduler::new();
    // The first 16 unfinished lines fill 8 MiB. The 17th fits by itself;
    // the 18th exceeds even a stream's own allowance.
    let sessions: Vec<_> = (0..18).map(|i| session(Source::Claude, &format!("s-{i:02}"), NOW)).collect();
    let lister = FakeLister::new(&sessions);
    let streams: Vec<_> = sessions.iter().map(|s| {
        let len = if s.id == "s-17" { 512 * 1024 + 1 } else { 512 * 1024 };
        (key(Source::Claude, &s.id, None), vec![" ".repeat(len), "{}\n".into()])
    }).collect();
    let readers = FakeFactory::new(FakeReader::new(&streams), empty_reader());
    let opts = TickOptions { max_sessions: 20, max_pages: 1 };
    let first = tick(&mut scheduler, &memory, &lister, &readers, NOW, &opts);
    assert_eq!((first.partial, first.stalled), (17, 1));
    let second = tick(&mut scheduler, &memory, &lister, &readers, NOW + 1, &opts);
    assert_eq!((second.complete, second.partial, second.streams_skipped_unchanged), (16, 1, 1));
    let third = tick(&mut scheduler, &memory, &lister, &readers, NOW + 2, &opts);
    assert_eq!((third.streams_fed, third.complete), (1, 1));
    let retried = key(Source::Claude, "s-16", None);
    assert_eq!(readers.claude.cursors_for(&retried), vec![None, None, Some(json!({"page":1}))]);
    assert!(memory.agent_feed_cursor_get(Source::Claude, "s-16", None).unwrap().is_none());
}

#[test]
fn a_rewritten_transcript_discards_the_unfinished_record_on_stale_cursor() {
    let memory = Memory::open_in_memory().unwrap();
    let mut scheduler = Scheduler::new();
    let lister = FakeLister::new(&[session(Source::Codex, "rewritten", NOW)]);
    let stream = key(Source::Codex, "rewritten", None);
    let readers = FakeFactory::new(empty_reader(), FakeReader::new(&[(stream.clone(), vec![
        "unfinished".into(), " tail\n".into(),
    ])]));
    let opts = TickOptions { max_sessions: 10, max_pages: 1 };
    assert_eq!(tick(&mut scheduler, &memory, &lister, &readers, NOW, &opts).partial, 1);
    readers.codex.set_pages(&stream, vec![codex_page("new", "cargo build")]);
    lister.touch(Source::Codex, "rewritten", None, NOW + 1);
    let report = tick(&mut scheduler, &memory, &lister, &readers, NOW + 1, &opts);
    assert_eq!(readers.codex.cursors_for(&stream), vec![None, Some(json!({"page":1})), None]);
    assert_eq!((report.complete, report.records_accepted), (1, 1));
    assert_eq!(rows(&memory).len(), 1);
}

#[test]
fn agent_schedule_unavailable_stream_is_marked_and_not_retried_until_it_changes() {
    let memory = Memory::open_in_memory().unwrap();
    let mut scheduler = Scheduler::new();
    let lister = FakeLister::new(&[
        session(Source::Claude, "s-good", NOW - 1_000),
        session(Source::Claude, "s-broken", NOW - 2_000),
    ]);
    let good = key(Source::Claude, "s-good", None);
    let broken = key(Source::Claude, "s-broken", None);
    let readers = FakeFactory::new(FakeReader::new(&[
        (good.clone(), vec![claude_page("c1", "cargo test")]),
        (broken.clone(), vec![claude_page("c2", "cargo build")]),
    ]).failing(&broken), empty_reader());
    let first = tick(&mut scheduler, &memory, &lister, &readers, NOW, &TickOptions::default());
    assert_eq!((first.streams_fed, first.complete, first.unavailable), (2, 1, 1),
        "a failing reader is counted and does not abort the pass");
    assert_eq!((first.records_accepted, first.records_rejected), (1, 0));
    assert!(!first.stopped);
    assert_eq!(readers.claude.reads_for(&broken), 1);
    let stored = rows(&memory);
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].pointer.session_id, "s-good");
    assert_eq!(
        scheduler.coverage(),
        vec![(broken.clone(), Coverage::Unavailable(READER_UNAVAILABLE)), (good.clone(), Coverage::Complete)],
        "an unavailable stream stays visible with a fixed text and no reader error string",
    );
    // Same updatedMs: the broken stream is not hammered again, while a changed stream is fed.
    lister.touch(Source::Claude, "s-good", None, NOW + 1_000);
    let second = tick(&mut scheduler, &memory, &lister, &readers, NOW + 1_000, &TickOptions::default());
    assert_eq!(second.streams_skipped_unchanged, 1, "the unchanged unavailable stream is skipped");
    assert_eq!(second.streams_fed, 1, "the changed stream is still fed");
    assert_eq!(readers.claude.reads_for(&broken), 1, "no new read was attempted for it");
    assert_eq!(rows(&memory).len(), 1, "the changed stream re-read the same record");
    assert_eq!(scheduler.coverage().iter().find(|(k, _)| k == &broken).map(|(_, c)| *c),
        Some(Coverage::Unavailable(READER_UNAVAILABLE)), "coverage keeps the last observation");
    // The source changed and the error is gone: it is retried and completes.
    readers.claude.clear_failure(&broken);
    lister.touch(Source::Claude, "s-broken", None, NOW + 1_001);
    let third = tick(&mut scheduler, &memory, &lister, &readers, NOW + 2_000, &TickOptions::default());
    assert_eq!(third.streams_fed, 1, "only the changed stream is retried");
    assert_eq!(third.streams_skipped_unchanged, 1, "the unchanged good stream is skipped");
    assert_eq!(third.complete, 1);
    assert_eq!(readers.claude.reads_for(&broken), 2, "a changed updatedMs retries the broken stream");
    assert_eq!(rows(&memory).len(), 2);
    assert_eq!(scheduler.coverage(), vec![(broken, Coverage::Complete), (good, Coverage::Complete)]);
}

#[test]
fn agent_schedule_retention_boundary_is_inclusive() {
    let memory = Memory::open_in_memory().unwrap();
    let mut scheduler = Scheduler::new();
    let policy = AgentDigestPolicy::default();
    let cutoff = NOW - policy.retention_ms;
    let lister = FakeLister::new(&[
        session(Source::Claude, "s-boundary", cutoff),
        session(Source::Claude, "s-older", cutoff - 1),
    ]);
    let boundary = key(Source::Claude, "s-boundary", None);
    // Both streams are readable: only the strictly-older rule may keep one out.
    let readers = FakeFactory::new(FakeReader::new(&[
        (boundary.clone(), vec![claude_page("c1", "cargo test")]),
        (key(Source::Claude, "s-older", None), vec![claude_page("c2", "cargo build")]),
    ]), empty_reader());
    let report = tick(&mut scheduler, &memory, &lister, &readers, NOW, &TickOptions::default());
    assert_eq!(report.streams_listed, 2);
    assert_eq!(report.streams_skipped_old, 1, "only strictly older than the window is skipped");
    assert_eq!((report.streams_fed, report.complete, report.records_accepted), (1, 1, 1));
    let stored = rows(&memory);
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].pointer.session_id, "s-boundary", "age == retention is still inside the window");
    assert_eq!(scheduler.coverage(), vec![(boundary, Coverage::Complete)]);
}

#[test]
fn agent_schedule_large_budget_is_clamped_to_the_lister_limit() {
    // 130 retained Claude sessions, a shared 120-session allowance and no Codex session at all.
    // What bounds the pass is the budget, what bounds each request is the lister's own 1..=50
    // ceiling, and what the last page asks for is exactly what remained: 120 - 50 - 50 = 20.
    let claude: Vec<Session> = (0..130)
        .map(|i| session(Source::Claude, &format!("s-{i:03}"), NOW - 1_000 - i as u64))
        .collect();
    let streams: Vec<(StreamKey, Vec<String>)> = (0..130)
        .map(|i| (key(Source::Claude, &format!("s-{i:03}"), None), vec![claude_page(&format!("c{i}"), "cargo test")]))
        .collect();
    let memory = Memory::open_in_memory().unwrap();
    let mut scheduler = Scheduler::new();
    let lister = FakeLister::new(&claude); // the lister only ever exposes sessions of the asked source
    let readers = FakeFactory::new(FakeReader::new(&streams), empty_reader());
    let opts = TickOptions { max_sessions: 120, ..TickOptions::default() };
    let report = tick(&mut scheduler, &memory, &lister, &readers, NOW, &opts);
    assert_eq!((report.streams_listed, report.streams_fed), (120, 120),
        "the 120 allowance stops the pass before the 130-session listing ends");
    assert_eq!(report.streams_skipped_old, 0);
    assert_eq!(rows(&memory).len(), 120);
    let calls = lister.calls();
    let limits: Vec<usize> = calls.iter().map(|(_, _, limit)| *limit).collect();
    assert_eq!(limits, vec![50, 50, 20],
        "two clamped pages and one asking for exactly the 20 that remained: {calls:?}");
    assert!(calls.iter().all(|(source, _, _)| *source == Source::Claude),
        "with no allowance left, Codex is not listed at all: {calls:?}");
    let mut remaining = opts.max_sessions;
    for (_, _, limit) in &calls {
        assert!((1..=50).contains(limit), "a request left the lister's 1..=50 range: {calls:?}");
        assert!(*limit <= remaining, "a call asked for more than the remaining allowance: {calls:?}");
        assert_eq!(*limit, remaining.min(50), "each request is exactly min(50, remaining): {calls:?}");
        remaining -= *limit; // each page came back full up to its requested limit
    }
    assert_eq!(remaining, 0, "the allowance was spent exactly on the listed sessions");
}

#[test]
fn agent_schedule_pi_gets_a_turn_despite_full_native_source_budgets() {
    for (budget, target) in [(1, Source::Pi), (200, Source::Pi), (1, Source::Agy), (200, Source::Agy)] {
        for old in [false, true] {
            let memory = Memory::open_in_memory().unwrap();
            let mut scheduler = Scheduler::new();
            let updated = if old { NOW - AgentDigestPolicy::default().retention_ms - 1 } else { NOW };
            let mut sessions = Vec::new();
            let mut claude = Vec::new();
            let mut codex = Vec::new();
            for (source, streams) in [(Source::Claude, &mut claude), (Source::Codex, &mut codex)] {
                for n in 0..200 {
                    let id = format!("{}-{n:03}", source_name(source));
                    sessions.push(session(source, &id, updated));
                    streams.push((key(source, &id, None), vec![String::new()]));
                }
            }
            let pi = key(target, "target-session", None);
            sessions.push(session(target, "target-session", NOW));
            claude.push((pi.clone(), vec![String::new()]));
            let readers = FakeFactory::new(FakeReader::new(&claude), FakeReader::new(&codex));
            let lister = FakeLister::new(&sessions);
            let opts = TickOptions { max_sessions: budget, ..TickOptions::default() };
            let mut skipped_unchanged = 0;
            for _ in 0..6 {
                let report = tick(&mut scheduler, &memory, &lister, &readers, NOW, &opts);
                assert!(report.streams_listed <= budget);
                assert!(report.streams_fed <= budget);
                assert_eq!(report.unavailable, 0);
                skipped_unchanged += report.streams_skipped_unchanged;
            }
            assert!(scheduler.coverage().contains(&(pi.clone(), Coverage::Complete)),
                "Pi/AGY need a turn even with full Claude/Codex listings: budget={budget}, old={old}");
            assert_eq!(readers.claude.reads_for(&pi), 1, "unchanged complete stream is not refed");
            assert!(skipped_unchanged > 0, "unchanged streams still use their existing skip rule");
            assert!(lister.calls().iter().all(|(_, _, limit)| (1..=50).contains(limit)));
            assert!(rows(&memory).is_empty(), "empty streams create no digest records");
        }
    }
}

#[test]
fn agent_schedule_pi_is_listed_after_claude_and_codex_and_sorts_between_codex_and_terminal() {
    let memory = Memory::open_in_memory().unwrap();
    let mut scheduler = Scheduler::new();
    let lister = FakeLister::new(&[
        session(Source::Pi, "s-pi", NOW - 1_000),
        session(Source::Codex, "s-codex", NOW - 2_000),
        session(Source::Claude, "s-claude", NOW - 3_000),
    ]);
    let readers = FakeFactory::new(
        FakeReader::new(&[
            (key(Source::Claude, "s-claude", None), vec![claude_page("c1", "cargo test")]),
            (key(Source::Pi, "s-pi", None), vec![lines(&[chat_line()])]),
        ]),
        FakeReader::new(&[(key(Source::Codex, "s-codex", None), vec![codex_page("x1", "npm test")])]),
    );
    let report = tick(&mut scheduler, &memory, &lister, &readers, NOW, &TickOptions::default());
    let listed: Vec<Source> = lister.calls().iter().map(|(source, _, _)| *source).collect();
    assert_eq!(listed, vec![Source::Claude, Source::Codex, Source::Pi, Source::OpenCode, Source::Agy], "one listing per source, in this order");
    assert_eq!((report.streams_listed, report.streams_fed, report.complete), (3, 3, 3));
    let order: Vec<Source> = scheduler.coverage().iter().map(|(stream, _)| stream.source).collect();
    assert_eq!(order, vec![Source::Claude, Source::Codex, Source::Pi]);
    assert!(key(Source::Codex, "z", None) < key(Source::Pi, "a", None));
    assert!(key(Source::Pi, "z", None) < key(Source::Terminal, "a", None));
}
