//! Real retained AGY reader fixtures; bodies are synthetic, not copied conversations.
use super::*;
use crate::native_transcript::NativeSource;
use crate::persistence::{Memory, DB_FILE};
use serde_json::json;
use std::{fs, path::PathBuf, sync::{Arc, atomic::AtomicBool}};
const NOW: u64 = 4_000_000_000;
const SECRET: &str = concat!("sk-", "syntheticCredential987654321");
struct Fixture { root: PathBuf, store: Arc<NativeTranscriptStore> }
impl Fixture {
    fn new(values: &[Value]) -> Self {
        let root = std::env::temp_dir().join(format!("agy-feed-{}", uuid::Uuid::new_v4()));
        let path = root.join("brain/conversation/.system_generated/logs/transcript.jsonl");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, values.iter().map(|v| format!("{v}\n")).collect::<String>()).unwrap();
        let store = Arc::new(NativeTranscriptStore::new(vec![(NativeSource::Agy, root.join("brain"))]));
        Self { root, store }
    }
    fn feed(&self, memory: &Memory, pages: usize) -> FeedOutcome {
        feed_once(memory, &NativeReader {store:&self.store,source:Source::Agy}, Source::Agy,
            "conversation", None, NOW, AgentDigestPolicy::default(), pages)
    }
}
impl Drop for Fixture { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.root); } }
fn step(n: usize, status: &str, content: &str) -> Value {
    json!({"step_index":n,"status":status,"source":"MODEL","type":"GENERIC","content":content})
}
#[test]
fn real_reader_masks_error_body_done_is_observation_and_running_is_absent() {
    let fx = Fixture::new(&[step(0,"ERROR",&format!("failure token={SECRET}")),
        step(1,"DONE","echo guessed; exit code 0"),step(2,"RUNNING","partial")]);
    let db = fx.root.join(DB_FILE);
    let memory = Memory::open(&db).unwrap();
    let outcome = fx.feed(&memory, 2);
    assert_eq!((outcome.coverage,outcome.records_accepted), (Coverage::Complete,2));
    let rows = memory.agent_store_rows(10).unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r.pointer.source == Source::Agy && r.pointer.call_id.is_none()
        && r.command_head.is_none() && r.exit_code.is_none() && r.files_modified.is_empty()));
    let error = rows.iter().find(|r| r.pointer.sequence == 0).unwrap();
    assert!(error.error_excerpt.contains("[redacted]"));
    let done = rows.iter().find(|r| r.pointer.sequence == 1).unwrap();
    assert!(done.error_excerpt.is_empty());
    assert!(done.summary.starts_with("Step observation:"));
    assert!(!done.summary.to_lowercase().contains("success"));
    assert_eq!(fx.feed(&memory,2).coverage, Coverage::Complete);
    assert_eq!(memory.agent_store_rows(10).unwrap(),rows);
    drop(memory);
    for entry in fs::read_dir(&fx.root).unwrap() {
        let entry = entry.unwrap(); if !entry.file_type().unwrap().is_file() { continue; }
        let bytes = fs::read(entry.path()).unwrap();
        for needle in [SECRET,"sk-synth","sk-"] {
            assert!(!bytes.windows(needle.len()).any(|w|w==needle.as_bytes()));
        }
    }
}
#[test]
fn real_reader_resumes_without_step_to_tool_correlation() {
    let values: Vec<_> = (0..300).map(|n|step(n,["ERROR","DONE","RUNNING"][n%3],&"detail ".repeat(30))).collect();
    let fx = Fixture::new(&values);
    let memory = Memory::open_in_memory().unwrap();
    let mut outcome = fx.feed(&memory,2);
    assert_eq!(outcome.coverage, Coverage::Partial);
    for _ in 0..30 {
        if outcome.reached_eof { break; }
        outcome = fx.feed(&memory,2);
    }
    assert_eq!(outcome.coverage, Coverage::Complete);
    let rows = memory.agent_store_rows(1000).unwrap();
    assert_eq!(rows.len(),200);
    let mut sequences:Vec<_> = rows.iter().map(|r|r.pointer.sequence).collect();sequences.sort();
    assert_eq!(sequences,(0..300).filter(|n|n%3!=2).collect::<Vec<_>>());
    assert!(rows.iter().all(|r|r.pointer.call_id.is_none() && r.command_head.is_none() && r.exit_code.is_none()));
    assert_eq!(fx.feed(&memory,2).coverage, Coverage::Complete);
    assert_eq!(memory.agent_store_rows(1000).unwrap(),rows);
}
#[test]
fn agy_cursor_rejects_foreign_or_text_values_without_changing_database() {
    use crate::persistence::agent_feed::INVALID_CURSOR;
    let fx = Fixture::new(&[]);
    let memory = Memory::open(&fx.root.join(DB_FILE)).unwrap();
    let valid = json!({"source":"agy","kind":"read","session_id":"conversation","actor_id":null,
        "offset":10,"prefix_hash":"0123456789abcdef"});
    let cursor = FeedCursor {next_line:1,reader_cursor:valid.to_string(),updated_at:NOW};
    memory.agent_feed_cursor_set(Source::Agy,"conversation",None,&cursor).unwrap();
    let before = fs::read(fx.root.join(DB_FILE)).unwrap();
    for (key,value) in [("source",json!("codex")),("session_id",json!("foreign")),
        ("actor_id",json!("child")),("kind",json!("list")),("offset",json!(-1)),
        ("prefix_hash",json!(SECRET)),("content",json!(SECRET))] {
        let mut bad = valid.clone(); bad[key] = value;
        let bad = FeedCursor {reader_cursor:bad.to_string(),..cursor.clone()};
        assert_eq!(memory.agent_feed_cursor_set(Source::Agy,"conversation",None,&bad),Err(INVALID_CURSOR.into()));
        assert_eq!(memory.agent_feed_cursor_get(Source::Agy,"conversation",None).unwrap(),Some(cursor.clone()));
        assert_eq!(fs::read(fx.root.join(DB_FILE)).unwrap(),before);
    }
    assert_eq!(memory.agent_feed_cursor_set(Source::Agy,"conversation",Some("child"),&cursor),Err(INVALID_CURSOR.into()));
    assert_eq!(fs::read(fx.root.join(DB_FILE)).unwrap(),before);
}
#[test]
fn real_scheduler_lists_and_feeds_agy_with_native_store() {
    use super::schedule::{Scheduler, SessionLister, TickOptions};
    let fx = Fixture::new(&[step(0,"DONE","not a command")]);
    let pi = super::pi::PiSource::new(Arc::new(crate::pi_transcript::TranscriptStore::new(vec![])));
    let sources = super::worker::NativeSources::with_stores(fx.store.clone(),pi);
    let updated = fx.store.list("agy",None,50).unwrap()["sessions"][0]["updatedMs"].as_u64().unwrap();
    let memory = Memory::open_in_memory().unwrap();
    let mut scheduler = Scheduler::new();
    let report = scheduler.tick(&memory,&sources,&sources,updated+1000,AgentDigestPolicy::default(),
        &TickOptions::default(),&AtomicBool::new(false),&||{});
    assert_eq!((report.streams_fed,report.complete,report.records_accepted),(1,1,1));
    assert_eq!(sources.list(Source::Agy,None,50).unwrap()["sessions"][0]["id"],"conversation");
    assert_eq!(memory.agent_store_rows(10).unwrap()[0].pointer.source,Source::Agy);
}
