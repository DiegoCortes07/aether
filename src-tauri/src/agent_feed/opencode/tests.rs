use super::*;
use crate::agent_feed::{feed_once, Coverage, PAGE_CHARS};
use crate::persistence::{Memory, agent_digest::AgentDigestPolicy};
use serde_json::json;

const NOW: u64 = 4_000_000_000;
fn feed(memory: &Memory, source: &OpenCodeSource) -> crate::agent_feed::FeedOutcome {
    feed_once(memory, source, Source::OpenCode, "session", None, NOW, AgentDigestPolicy::default(), 1)
}
fn page(n: usize, count: usize) -> Value {
    if n == count { return json!({"data":[],"cursor":{"next":null}}); }
    json!({"data":[{"id":format!("message_{n}"),"content":[{"type":"tool","id":format!("tool_{n}"),
        "name":"bash","state":{"status":"completed","input":{"command":format!("echo {n}")},"output":"exit code 17"}}]}],
        "cursor":{"next":format!("page_{}",n+1)}})
}
fn index(uri: &str) -> usize {
    uri.split("cursor=page_").nth(1).map_or(0, |s| s.parse().unwrap())
}
#[test]
fn real_store_resumes_final_empty_page_and_preserves_commands() {
    let source = OpenCodeSource::new(Arc::new(OpenCodeTranscriptStore::with_get(|uri| Ok(page(index(uri), 3)))));
    let memory = Memory::open_in_memory().unwrap();
    for _ in 0..3 { assert_eq!(feed(&memory, &source).coverage, Coverage::Partial); }
    let outcome = feed(&memory, &source);
    assert_eq!((outcome.coverage, outcome.reached_eof), (Coverage::Complete, true));
    let rows = memory.agent_store_rows(10).unwrap();
    assert_eq!(rows.len(), 3);
    for n in 0..3 {
        let row = rows.iter().find(|r| r.pointer.sequence == n).unwrap();
        assert_eq!(row.command_head, Some(format!("echo {n}")));
        assert_eq!(row.exit_code, None);
        assert_eq!(row.pointer.source, Source::OpenCode);
    }
    assert_eq!(feed(&memory, &source).coverage, Coverage::Complete);
    assert_eq!(memory.agent_store_rows(10).unwrap(), rows);
}
#[test]
fn listing_preserves_only_explicit_updated_time() {
    let source = OpenCodeSource::new(Arc::new(OpenCodeTranscriptStore::with_get(|_| Ok(json!({
        "data":[{"id":"fresh","time":{"updated":NOW}}, {"id":"unknown"}],"cursor":{"next":null}})))));
    let result = source.list(Source::OpenCode, None, 50).unwrap();
    assert_eq!(result["sessions"][0]["updatedMs"], NOW);
    assert!(result["sessions"][1].get("updatedMs").is_none());
}
#[test]
fn retained_message_limit_is_limited_not_empty_or_unavailable() {
    for count in [8192, 8193] {
        let source = OpenCodeSource::new(Arc::new(OpenCodeTranscriptStore::with_get(move |uri| Ok(page(index(uri), count)))));
        // Real reader-generated resume position, including a final empty page exactly at the bound.
        let mut cursor = None;
        for _ in 0..8192 {
            let result = source.read("session", None, cursor, PAGE_CHARS).unwrap();
            assert_eq!(result["state"], "available");
            cursor = Some(result["next"].clone());
        }
        let last = source.read("session", None, cursor, PAGE_CHARS).unwrap();
        assert_eq!(last["state"], if count == 8192 { "available" } else { "limited" });
        assert_eq!(last["eof"], count == 8192);
    }
}
#[test]
fn invalid_cursor_cannot_fetch_or_replace_the_saved_position() {
    use crate::persistence::agent_feed::{FeedCursor, INVALID_CURSOR};
    use std::sync::atomic::{AtomicUsize, Ordering};
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = calls.clone();
    let source = OpenCodeSource::new(Arc::new(OpenCodeTranscriptStore::with_get(move |uri| {
        observed.fetch_add(1, Ordering::SeqCst); Ok(page(index(uri), 3))
    })));
    let next = source.read("session", None, None, PAGE_CHARS).unwrap()["next"].clone();
    let memory = Memory::open_in_memory().unwrap();
    let saved = FeedCursor {next_line:1, reader_cursor:next.to_string(), updated_at:NOW};
    memory.agent_feed_cursor_set(Source::OpenCode, "session", None, &saved).unwrap();
    let before = calls.load(Ordering::SeqCst);
    for (key, value) in [("source",json!("pi")), ("session_id",json!("foreign")),
        ("page",json!("bad/path")), ("offset",json!(-1)), ("pages",json!(8193)),
        ("recent",json!(["not-a-hash"])), ("message_id",json!("../foreign")),
        ("output",json!("must-not-be-stored"))] {
        let mut bad = next.clone(); bad[key] = value;
        assert!(source.read("session", None, Some(bad.clone()), PAGE_CHARS).is_err());
        let invalid = FeedCursor {reader_cursor:bad.to_string(), ..saved.clone()};
        assert_eq!(memory.agent_feed_cursor_set(Source::OpenCode, "session", None, &invalid), Err(INVALID_CURSOR.into()));
        assert_eq!(memory.agent_feed_cursor_get(Source::OpenCode, "session", None).unwrap(), Some(saved.clone()));
        assert!(memory.agent_store_rows(10).unwrap().is_empty());
        assert_eq!(calls.load(Ordering::SeqCst), before);
    }
    assert!(source.read("session", Some("actor"), None, PAGE_CHARS).is_err());
    assert_eq!(calls.load(Ordering::SeqCst), before);
}
#[cfg(windows)]
#[test]
fn real_store_uses_actual_synthetic_cli_without_global_environment_changes() {
    use std::{fs, ffi::OsString};
    let root = std::env::temp_dir().join(format!("opencode-feed-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("opencode.cmd"), "@echo off\r\nnode \"%~dp0fixture.cjs\" %*\r\n").unwrap();
    fs::write(root.join("fixture.cjs"), r#"const [method,verb,uri]=process.argv.slice(2);
if(method!=='api'||verb!=='GET'||!uri.startsWith('/api/session/session/message?limit=1&'))process.exit(9);
const n=Number((uri.match(/cursor=page_(\d+)/)||[])[1]||0);
const v=n===2?{data:[],cursor:{next:null}}:{data:[{id:'message_'+n,content:[{type:'tool',id:'tool_'+n,name:'bash',state:{status:'completed',input:{command:'echo '+n},output:'ok'}}]}],cursor:{next:'page_'+(n+1)}};
process.stdout.write(JSON.stringify(v));"#).unwrap();
    let mut path = OsString::from(&root);
    path.push(";"); path.push(std::env::var_os("PATH").unwrap_or_default());
    let cwd = root.clone();
    let source = OpenCodeSource::new(Arc::new(OpenCodeTranscriptStore::with_get(move |uri| {
        let output = crate::opencode_transcript::command(uri)?.env("PATH", &path).current_dir(&cwd)
            .output().map_err(|e| e.to_string())?;
        assert!(output.status.success(), "synthetic CLI rejected GET: {:?}", output.status);
        assert!(output.stderr.is_empty());
        serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())
    })));
    let memory = Memory::open_in_memory().unwrap();
    assert_eq!(feed(&memory, &source).coverage, Coverage::Partial);
    assert_eq!(feed(&memory, &source).coverage, Coverage::Partial);
    assert_eq!(feed(&memory, &source).coverage, Coverage::Complete);
    assert_eq!(memory.agent_store_rows(10).unwrap().len(), 2);
    drop(source);
    fs::remove_dir_all(root).unwrap();
}
