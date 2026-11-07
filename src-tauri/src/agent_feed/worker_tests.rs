//! Thread-level tests through fakes: a synthetic lister and page reader, an in-memory store and an
//! explicit clock. No real session, file or credential is touched, and no sleep is longer than a
//! few tens of milliseconds. Every worker is joined before the test returns — including on a failed
//! assertion, through `Guard` — so a red run never leaves a thread behind.
//! Assertions use public surfaces only: `FeedWorker::coverage`, Memory's public rows and the fakes'
//! own call counters.
use super::schedule::{SessionLister, Source, StreamKey, TickOptions};
use super::worker::{spawn_with, FeedWorker, WorkerConfig};
use super::{Coverage, PageReader};
use crate::persistence::Memory;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const NOW: u64 = 4_000_000_000;
const SESSION: &str = "session-a";

/// Joins the worker when the test returns, so a failing assertion cannot leave a thread running.
struct Guard(FeedWorker);
impl Drop for Guard {
    fn drop(&mut self) { self.0.stop_and_join(); }
}

fn key() -> StreamKey {
    StreamKey { source: Source::Claude, session_id: SESSION.into(), actor_id: None }
}

fn now() -> Arc<dyn Fn() -> u64 + Send + Sync> { Arc::new(|| NOW) }

/// Bounded wait: poll every 5 ms for at most ~2 s. A fixed long sleep would be slower and flakier.
fn wait_until(mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if done() { return true; }
        if Instant::now() >= deadline { return false; }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn fast_config() -> WorkerConfig {
    WorkerConfig {
        initial_delay: Duration::ZERO,
        interval: Duration::from_millis(20),
        idle_slice: Duration::from_millis(5),
        options: TickOptions::default(),
    }
}

fn delayed_config(initial_delay: Duration) -> WorkerConfig {
    WorkerConfig { initial_delay, interval: Duration::from_secs(1), idle_slice: Duration::from_millis(10), ..fast_config() }
}

fn chat_line() -> String { json!({"type":"user","message":{"role":"user","content":"hello"}}).to_string() }
fn use_line(id: &str, command: &str) -> String {
    json!({"type":"assistant","message":{"role":"assistant","content":[
        {"type":"tool_use","id":id,"name":"Bash","input":{"command":command}}]}}).to_string()
}
fn result_line(id: &str, text: &str, is_error: bool) -> String {
    json!({"type":"user","message":{"role":"user","content":[
        {"type":"tool_result","tool_use_id":id,"content":text,"is_error":is_error}]}}).to_string()
}
/// Newline-terminated filtered lines, as the sanctioned reader emits them.
fn lines(items: &[String]) -> String { items.iter().map(|l| format!("{l}\n")).collect() }
/// One complete filtered page carrying exactly one retained tool result.
fn claude_page(id: &str, command: &str) -> String {
    lines(&[chat_line(), use_line(id, command), result_line(id, "error: boom", true)])
}

/// What the fake reader answers on the next read; the test flips it between passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Mode {
    #[default]
    Page,
    /// Same `limited` state a real reader returns for a retained file over its read limit.
    Limited,
}

#[derive(Clone, Debug)]
struct Session { source: Source, id: String, updated_ms: u64 }

/// State shared with the worker thread, so a test can change the fixture between passes.
#[derive(Clone, Default)]
struct Shared {
    sessions: Arc<Mutex<Vec<Session>>>,
    pages: Arc<Mutex<Vec<String>>>,
    mode: Arc<Mutex<Mode>>,
    lists: Arc<AtomicUsize>,
    reads: Arc<AtomicUsize>,
}
impl Shared {
    fn empty() -> Self { Self::default() }
    fn claude_session(updated_ms: u64, page: String) -> Self {
        let shared = Self::empty();
        shared.sessions.lock().unwrap().push(Session { source: Source::Claude, id: SESSION.into(), updated_ms });
        shared.pages.lock().unwrap().push(page);
        shared
    }
    fn touch(&self, updated_ms: u64) {
        if let Some(session) = self.sessions.lock().unwrap().first_mut() { session.updated_ms = updated_ms; }
    }
    fn set_mode(&self, mode: Mode) { *self.mode.lock().unwrap() = mode; }
    fn lists(&self) -> usize { self.lists.load(Ordering::SeqCst) }
    fn reads(&self) -> usize { self.reads.load(Ordering::SeqCst) }
}

fn name(source: Source) -> &'static str { if source == Source::Codex { "codex" } else { "claude" } }

/// One type for both roles, like the real `NativeSources`: the fixture has a single page per source.
#[derive(Clone)]
struct FakeSources { shared: Shared }
impl SessionLister for FakeSources {
    fn list(&self, source: Source, _cursor: Option<Value>, _limit: usize) -> Result<Value, String> {
        self.shared.lists.fetch_add(1, Ordering::SeqCst);
        let sessions: Vec<Value> = self.shared.sessions.lock().unwrap().iter()
            .filter(|s| s.source == source)
            .map(|s| json!({"source": name(source), "id": s.id, "updatedMs": s.updated_ms, "actorId": Value::Null}))
            .collect();
        let state = if sessions.is_empty() { "empty" } else { "available" };
        Ok(json!({"source": name(source), "state": state, "sessions": sessions,
            "next": Value::Null, "warnings": []}))
    }
}
impl super::schedule::ReaderFactory for FakeSources {
    fn reader(&self, _source: Source) -> &dyn PageReader { self }
}
impl PageReader for FakeSources {
    fn read(&self, _session_id: &str, _actor_id: Option<&str>, _cursor: Option<Value>, _page_chars: usize) -> Result<Value, String> {
        self.shared.reads.fetch_add(1, Ordering::SeqCst);
        match *self.shared.mode.lock().unwrap() {
            Mode::Limited => return Ok(json!({"state": "limited", "content": "", "next": Value::Null,
                "eof": false, "warnings": ["sin datos: synthetic limit"]})),
            Mode::Page => {}
        }
        // One complete, EOF page: `feed_once` reaches end of data in a single read.
        let content = self.shared.pages.lock().unwrap().join("");
        let state = if content.is_empty() { "empty" } else { "available" };
        Ok(json!({"state": state, "content": content, "next": Value::Null, "eof": true, "warnings": []}))
    }
}

fn sources(shared: &Shared) -> FakeSources { FakeSources { shared: shared.clone() } }

#[test]
fn agent_feed_worker_runs_a_tick_and_publishes_coverage() {
    let shared = Shared::claude_session(NOW - 1_000, claude_page("c1", "cargo test"));
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    let mut worker = Guard(spawn_with(memory.clone(), sources(&shared), sources(&shared), now(), fast_config()));
    assert!(
        wait_until(|| !worker.0.coverage().is_empty()),
        "the worker published no coverage within the bound",
    );
    worker.0.stop_and_join();
    assert_eq!(worker.0.coverage(), vec![(key(), Coverage::Complete)], "the fed stream reports what it saw");
    assert_eq!(memory.agent_store_rows(10).unwrap().len(), 1, "the extracted evidence is stored once");
}

#[test]
fn agent_feed_worker_stop_before_first_tick_does_not_feed() {
    let shared = Shared::claude_session(NOW - 1_000, claude_page("c1", "cargo test"));
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    let mut worker = Guard(spawn_with(
        memory.clone(), sources(&shared), sources(&shared), now(), delayed_config(Duration::from_secs(5)),
    ));
    let started = Instant::now();
    worker.0.stop_and_join();
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "stop before the first tick must not wait out the initial delay: {:?}", started.elapsed(),
    );
    assert_eq!(worker.0.coverage(), Vec::new(), "no pass ran, so nothing is claimed");
    assert_eq!((shared.lists(), shared.reads()), (0, 0), "no lister or reader call happened");
    assert!(memory.agent_store_rows(10).unwrap().is_empty(), "nothing was fed");
}

#[test]
fn agent_feed_worker_stop_during_initial_delay_is_prompt() {
    let shared = Shared::claude_session(NOW - 1_000, claude_page("c1", "cargo test"));
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    let mut worker = Guard(spawn_with(
        memory.clone(), sources(&shared), sources(&shared), now(), delayed_config(Duration::from_secs(5)),
    ));
    let spawned = Instant::now();
    // Let the thread enter its first slice of the initial delay.
    std::thread::sleep(Duration::from_millis(50));
    let stopping = Instant::now();
    worker.0.stop_and_join();
    assert!(
        stopping.elapsed() < Duration::from_secs(1),
        "stop is observed within one idle slice, not the whole delay: {:?}", stopping.elapsed(),
    );
    assert!(
        spawned.elapsed() < Duration::from_secs(4),
        "the join finished well before the 5 s delay: {:?}", spawned.elapsed(),
    );
    assert_eq!((shared.lists(), shared.reads()), (0, 0), "the initial delay really was still running");
    assert_eq!(worker.0.coverage(), Vec::new());
}

#[test]
fn agent_feed_worker_stop_and_join_is_idempotent_and_safe_after_exit() {
    let shared = Shared::empty();
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    let mut worker = Guard(spawn_with(memory, sources(&shared), sources(&shared), now(), fast_config()));
    assert!(wait_until(|| shared.lists() > 0), "the worker never ran a pass");
    worker.0.stop_and_join();
    // The thread is gone and the handle is taken: neither call may panic or block.
    worker.0.stop_and_join();
    worker.0.stop();
    assert_eq!(worker.0.coverage(), Vec::new(), "an empty listing reports nothing instead of a claim");
}

#[test]
fn agent_feed_worker_publishes_last_coverage_across_ticks() {
    let shared = Shared::claude_session(NOW - 1_000, claude_page("c1", "cargo test"));
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    let mut worker = Guard(spawn_with(memory, sources(&shared), sources(&shared), now(), fast_config()));
    assert!(
        wait_until(|| worker.0.coverage() == vec![(key(), Coverage::Complete)]),
        "the first pass did not report Complete: {:?}", worker.0.coverage(),
    );
    // The same stream moved on and its source can no longer be read: the next pass says so.
    // Mode first, then the newer updatedMs, so a pass in between cannot mark the new ms as done.
    shared.set_mode(Mode::Limited);
    shared.touch(NOW - 500);
    assert!(
        wait_until(|| worker.0.coverage() == vec![(key(), Coverage::Limited)]),
        "coverage did not follow the last pass: {:?}", worker.0.coverage(),
    );
    worker.0.stop_and_join();
    assert_eq!(worker.0.coverage(), vec![(key(), Coverage::Limited)], "the last snapshot survives the join");
}

/// A Memory call on the worker's OWN thread inside `read()`: `std::sync::Mutex` is not reentrant,
/// so a lock held across the reader call would deadlock and the bounded wait below would fail.
struct SameThreadReader { memory: Arc<Memory>, reads: Arc<AtomicUsize> }
impl PageReader for SameThreadReader {
    fn read(&self, _session_id: &str, _actor_id: Option<&str>, _cursor: Option<Value>, _page_chars: usize) -> Result<Value, String> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.memory.agent_store_rows(1).map_err(|e| e.to_string())?;
        self.memory.agent_feed_cursor_get(Source::Claude, SESSION, None).map_err(|e| e.to_string())?;
        Ok(json!({"state": "available", "content": claude_page("c1", "cargo test"),
            "next": Value::Null, "eof": true, "warnings": []}))
    }
}
impl super::schedule::ReaderFactory for SameThreadReader {
    fn reader(&self, _source: Source) -> &dyn PageReader { self }
}

#[test]
fn agent_feed_worker_holds_no_memory_lock_across_a_reader_call() {
    let shared = Shared::claude_session(NOW - 1_000, String::new());
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    let reads = Arc::new(AtomicUsize::new(0));
    let mut worker = Guard(spawn_with(
        memory.clone(), sources(&shared), SameThreadReader { memory: memory.clone(), reads: reads.clone() },
        now(), fast_config(),
    ));
    assert!(
        wait_until(|| !worker.0.coverage().is_empty()),
        "a Memory lock held across the reader call deadlocked the worker",
    );
    worker.0.stop_and_join();
    assert_eq!(reads.load(Ordering::SeqCst), 1, "one read per pass, no retry loop");
}

/// A panicking lister/reader must end the thread after publishing what it saw, never spin and never
/// leave a claim the store cannot back.
struct PanickingReader(Arc<AtomicUsize>);
impl PageReader for PanickingReader {
    fn read(&self, _session_id: &str, _actor_id: Option<&str>, _cursor: Option<Value>, _page_chars: usize) -> Result<Value, String> {
        self.0.fetch_add(1, Ordering::SeqCst);
        panic!("synthetic reader panic");
    }
}
impl super::schedule::ReaderFactory for PanickingReader {
    fn reader(&self, _source: Source) -> &dyn PageReader { self }
}

#[test]
fn agent_feed_worker_contains_a_panicking_reader() {
    let shared = Shared::claude_session(NOW - 1_000, String::new());
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    let reads = Arc::new(AtomicUsize::new(0));
    let mut worker = Guard(spawn_with(
        memory.clone(), sources(&shared), PanickingReader(reads.clone()), now(), fast_config(),
    ));
    assert!(wait_until(|| reads.load(Ordering::SeqCst) >= 1), "the reader was never called");
    worker.0.stop_and_join();
    assert_eq!(reads.load(Ordering::SeqCst), 1, "the thread kept reading after the panic");
    assert!(memory.agent_store_rows(10).unwrap().is_empty(), "a panicking reader claimed rows");
    assert_eq!(worker.0.coverage(), Vec::new(), "coverage was invented");
}

// --- NativeSources: the real factory and lister, over temp roots (never the user's home). ---

mod native {
    use super::*;
    use crate::agent_feed::pi::PiSource;
    use crate::agent_feed::schedule::{ReaderFactory, Scheduler};
    use crate::agent_feed::{PAGE_CHARS, UNSUPPORTED_SOURCE};
    use crate::agent_feed::worker::NativeSources;
    use crate::native_transcript::NativeTranscriptStore;
    use crate::persistence::agent_digest::AgentDigestPolicy;
    use crate::pi_transcript::TranscriptStore;
    use std::sync::atomic::AtomicBool;

    const PI_SESSION: &str = "0198a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b";

    /// A temp Pi root with one session holding one failing bash call, plus `NativeSources` over it and
    /// an empty native store (no Claude or Codex data at all).
    fn fixture() -> (std::path::PathBuf, NativeSources) {
        let root = std::env::temp_dir().join(format!("agent-feed-worker-pi-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("sessions")).unwrap();
        let text = [
            json!({"type":"session","id":PI_SESSION}),
            json!({"type":"message","id":"a","message":{"role":"assistant","content":[
                {"type":"toolCall","id":"t1","name":"bash","arguments":{"command":"cargo test"}}]}}),
            json!({"type":"message","id":"b","message":{"role":"toolResult","toolCallId":"t1","toolName":"bash",
                "isError":true,"content":[{"type":"text","text":"error: boom"}]}}),
        ].iter().map(|v| format!("{v}\n")).collect::<String>();
        std::fs::write(root.join("sessions").join(format!("{PI_SESSION}.jsonl")), text).unwrap();
        let pi = PiSource::new(Arc::new(TranscriptStore::new(vec![root.join("sessions")])));
        (root, NativeSources::with_stores(Arc::new(NativeTranscriptStore::new(vec![])), pi))
    }

    #[test]
    fn agent_feed_native_sources_give_every_source_its_own_reader_and_never_fall_back() {
        let (root, sources) = fixture();
        let pi = sources.reader(Source::Pi).read(PI_SESSION, None, None, PAGE_CHARS).unwrap();
        assert_eq!(pi["state"], "available");
        assert!(pi["content"].as_str().unwrap().contains("toolCall"), "{pi}");
        // The Claude and Codex readers go to the native store, which knows no such session.
        for source in [Source::Claude, Source::Codex] {
            let page = sources.reader(source).read(PI_SESSION, None, None, PAGE_CHARS);
            assert!(page.as_ref().map_or(true, |p| p["state"] != "available"), "{source:?} read Pi data: {page:?}");
        }
        for source in [Source::Terminal, Source::Unknown] {
            assert_eq!(sources.reader(source).read(PI_SESSION, None, None, PAGE_CHARS), Err(UNSUPPORTED_SOURCE.to_owned()));
            assert_eq!(sources.list(source, None, 10), Err(UNSUPPORTED_SOURCE.to_owned()));
        }
        let listed = sources.list(Source::Pi, None, 10).unwrap();
        assert_eq!(listed["sessions"][0]["id"], PI_SESSION);
        // Claude and Codex listings still answer from the native store alone (previous behaviour).
        for source in [Source::Claude, Source::Codex] {
            let page = sources.list(source, None, 10).unwrap();
            assert!(page["sessions"].as_array().map_or(true, |rows| rows.is_empty()), "{page}");
            assert_ne!(page["state"], "available", "{page}");
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn agent_feed_native_sources_feed_opencode_through_a_real_tick() {
        use crate::agent_feed::opencode::OpenCodeSource;
        use crate::opencode_transcript::OpenCodeTranscriptStore;
        const NOW: u64 = 4_000_000_000;
        let opencode = OpenCodeSource::new(Arc::new(OpenCodeTranscriptStore::with_get(|uri| {
            if uri.starts_with("/api/session?") {
                Ok(json!({"data":[{"id":"opencode-session","time":{"updated":NOW}}],"cursor":{"next":null}}))
            } else {
                Ok(json!({"data":[{"id":"message","content":[{"id":"tool","type":"tool","tool":"bash",
                    "state":{"status":"completed","input":{"command":"cargo test"},"output":"ok"}}]}],"cursor":{"next":null}}))
            }
        })));
        let sources = NativeSources::with_all_stores(Arc::new(NativeTranscriptStore::new(vec![])),
            PiSource::new(Arc::new(TranscriptStore::new(vec![]))), opencode);
        let memory = Memory::open_in_memory().unwrap();
        let mut scheduler = Scheduler::new();
        let stop = AtomicBool::new(false);
        let report = scheduler.tick(&memory, &sources, &sources, NOW, AgentDigestPolicy::default(),
            &TickOptions::default(), &stop, &|| {});
        assert_eq!((report.streams_fed, report.complete, report.records_accepted), (1,1,1));
        let rows = memory.agent_store_rows(10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].pointer.source, Source::OpenCode);
        assert_eq!(rows[0].command_head.as_deref(), Some("cargo test"));
        assert_eq!(rows[0].exit_code, None);
        let again = scheduler.tick(&memory, &sources, &sources, NOW, AgentDigestPolicy::default(),
            &TickOptions::default(), &stop, &|| {});
        assert_eq!((again.streams_fed, again.streams_skipped_unchanged), (0,1));
        assert_eq!(memory.agent_store_rows(10).unwrap(), rows);
    }

    #[test]
    fn agent_feed_native_sources_feed_a_pi_session_through_a_real_tick() {
        let (root, sources) = fixture();
        let updated = sources.list(Source::Pi, None, 10).unwrap()["sessions"][0]["updatedMs"].as_u64().unwrap();
        let memory = Memory::open_in_memory().unwrap();
        let mut scheduler = Scheduler::new();
        let stop = AtomicBool::new(false);
        let report = scheduler.tick(&memory, &sources, &sources, updated + 1_000, AgentDigestPolicy::default(),
            &TickOptions::default(), &stop, &|| {});
        assert_eq!((report.streams_fed, report.complete, report.records_accepted), (1, 1, 1), "{report:?}");
        let stream = StreamKey { source: Source::Pi, session_id: PI_SESSION.into(), actor_id: None };
        assert_eq!(scheduler.coverage(), vec![(stream, Coverage::Complete)]);
        let rows = memory.agent_store_rows(10).unwrap();
        assert_eq!((rows.len(), rows[0].pointer.source, rows[0].command_head.as_deref()), (1, Source::Pi, Some("cargo test")));
        assert_eq!(rows[0].error_excerpt, "error: boom");
        std::fs::remove_dir_all(root).unwrap();
    }
}
