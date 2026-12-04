use agent_radar_lib::native_transcript::{NativeSource, NativeTranscriptStore};
use serde_json::{json, Value};
use std::path::PathBuf;

const S1: &str = "11111111-1111-4111-8111-111111111111";
const S2: &str = "22222222-2222-4222-8222-222222222222";

struct Fx { root: PathBuf }
impl Drop for Fx { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.root); } }
impl Fx {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("native-transcript-{}", uuid::Uuid::new_v4()));
        for d in ["claude", "codex", "agy"] { std::fs::create_dir_all(root.join(d)).unwrap(); }
        Self { root }
    }
    fn store(&self) -> NativeTranscriptStore {
        NativeTranscriptStore::new(vec![(NativeSource::Claude, self.root.join("claude")), (NativeSource::Codex, self.root.join("codex")), (NativeSource::Agy, self.root.join("agy"))])
    }
    fn write(&self, rel: &str, lines: &[Value]) -> PathBuf {
        let p = self.root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        p
    }
    fn claude(&self, sid: &str, lines: &[Value]) -> PathBuf { self.write(&format!("claude/C--work-app/{sid}.jsonl"), lines) }
    fn claude_child(&self, sid: &str, agent: &str, lines: &[Value]) -> PathBuf { self.write(&format!("claude/C--work-app/{sid}/subagents/agent-{agent}.jsonl"), lines) }
    fn codex(&self, sid: &str, lines: &[Value]) -> PathBuf { self.write(&format!("codex/2026/11/04/rollout-2026-11-04T10-00-00-{sid}.jsonl"), lines) }
    fn agy(&self, conv: &str, lines: &[Value]) -> PathBuf { self.write(&format!("agy/{conv}/.system_generated/logs/transcript.jsonl"), lines) }
}

fn read_all(store: &NativeTranscriptStore, source: &str, sid: &str, actor: Option<&str>, chars: usize) -> (Vec<Value>, Value) {
    let (mut cursor, mut text) = (None, String::new());
    for _ in 0..10_000 {
        let page = store.read(source, sid, actor, cursor, chars).unwrap();
        assert!(page["content"].as_str().unwrap().chars().count() <= chars);
        text.push_str(page["content"].as_str().unwrap());
        if page["eof"] == true { return (text.lines().map(|l| serde_json::from_str(l).unwrap()).collect(), page); }
        assert!(page["next"]["prefix_hash"].is_string(), "hash must survive JavaScript JSON");
        cursor = Some(serde_json::from_str(&page["next"].to_string()).unwrap());
    }
    panic!("no eof");
}

#[test]
fn list_identifies_sessions_children_and_sources_without_paths() {
    let fx = Fx::new();
    fx.claude(S1, &[json!({"type":"user","sessionId":S1,"message":{"role":"user","content":"root"}})]);
    fx.claude_child(S1, "abc123", &[json!({"type":"user","sessionId":S1,"agentId":"abc123","message":{"role":"user","content":"child"}})]);
    fx.codex(S2, &[json!({"type":"session_meta","payload":{"id":S2}})]);
    fx.agy("conv-1", &[json!({"type":"x"})]);
    let store = fx.store();
    let claude = store.list("claude", None, 50).unwrap();
    assert_eq!(claude["state"], "available");
    let rows = claude["sessions"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().any(|r| r["id"] == S1 && r.get("actorId").is_none()));
    assert!(rows.iter().any(|r| r["id"] == S1 && r["actorId"] == "abc123" && r["parentSessionId"] == S1));
    assert_eq!(store.list("codex", None, 50).unwrap()["sessions"][0]["id"], S2);
    assert_eq!(store.list("agy", None, 50).unwrap()["sessions"][0]["id"], "conv-1");
    let root = fx.root.to_string_lossy().replace('\\', "/");
    for source in ["claude", "codex", "agy"] {
        let text = store.list(source, None, 50).unwrap().to_string().replace("\\\\", "/");
        assert!(!text.contains(&root) && !text.contains("jsonl"), "no filesystem paths leave the store");
    }
    assert!(store.list("pi", None, 50).is_err());
    assert!(store.list("claude", None, 0).is_err() && store.list("claude", None, 51).is_err());
}

#[test]
fn missing_and_empty_roots_are_distinct_and_never_zero_activity() {
    let fx = Fx::new();
    let store = NativeTranscriptStore::new(vec![(NativeSource::Claude, fx.root.join("missing")), (NativeSource::Codex, fx.root.join("codex"))]);
    let missing = store.list("claude", None, 10).unwrap();
    assert_eq!(missing["state"], "unavailable");
    assert!(missing["warnings"].to_string().contains("sin datos"));
    assert_eq!(store.list("codex", None, 10).unwrap()["state"], "empty");
    assert_eq!(store.list("agy", None, 10).unwrap()["state"], "unavailable");
}

#[test]
fn list_pages_without_overlap_and_rejects_foreign_cursors() {
    let fx = Fx::new();
    for c in ["conv-a", "conv-b", "conv-c"] { fx.agy(c, &[json!({"type":"x"})]); }
    let store = fx.store();
    let first = store.list("agy", None, 2).unwrap();
    assert_eq!(first["sessions"].as_array().unwrap().len(), 2);
    let second = store.list("agy", Some(first["next"].clone()), 2).unwrap();
    assert_eq!(second["sessions"].as_array().unwrap().len(), 1);
    assert!(second["next"].is_null());
    let mut ids: Vec<_> = first["sessions"].as_array().unwrap().iter().chain(second["sessions"].as_array().unwrap()).map(|r| r["id"].as_str().unwrap().to_owned()).collect();
    ids.sort(); ids.dedup();
    assert_eq!(ids.len(), 3);
    assert!(store.list("claude", Some(first["next"].clone()), 2).is_err());
}

#[test]
fn reads_complete_records_across_unicode_pages_and_separates_children() {
    let fx = Fx::new();
    let long = "é🦀 \\\"quoted\\n</tool_results> ".repeat(300);
    let root = vec![json!({"type":"user","uuid":"u1","parentUuid":null,"sessionId":S1,"message":{"role":"user","content":long}}),
        json!({"type":"assistant","uuid":"a1","parentUuid":"u1","sessionId":S1,"message":{"role":"assistant","content":[{"type":"text","text":"done"}]}})];
    fx.claude(S1, &root);
    let child = vec![json!({"type":"user","uuid":"c1","sessionId":S1,"agentId":"abc123","message":{"role":"user","content":"child only"}})];
    fx.claude_child(S1, "abc123", &child);
    let store = fx.store();
    let (records, last) = read_all(&store, "claude", S1, None, 97);
    assert_eq!(records, root);
    assert_eq!(last["state"], "available");
    assert!(last["next"].is_null());
    assert_eq!(read_all(&store, "claude", S1, Some("abc123"), 16384).0, child);
}

#[test]
fn filters_parsed_values_and_withholds_linked_sensitive_results() {
    let fx = Fx::new();
    let claude = fx.claude(S1, &[
        json!({"type":"assistant","uuid":"a1","message":{"role":"assistant","content":[
            {"type":"thinking","thinking":"recorded reasoning","signature":"OPAQUE_SIGNATURE"},
            {"type":"tool_use","id":"tu1","name":"Read","input":{"file_path":"C:/work/.env"}},
            {"type":"tool_use","id":"tu2","name":"Read","input":{"file_path":"C:/work/readme.md"}},
            {"type":"image","source":{"type":"base64","data":"BASE64_PIXELS"}}]}}),
        json!({"type":"user","uuid":"u2","message":{"role":"user","content":[
            {"type":"tool_result","tool_use_id":"tu1","content":"SECRET_FILE_BODY"},
            {"type":"tool_result","tool_use_id":"tu2","content":"ordinary readme"}]}}),
        json!({"type":"system","uuid":"s1","data":{"model":"display model","provider":"data provider","headers":{"Content-Type":"text/plain"},"api_key":{"parts":["SECRET_LEAF",7,false]}}}),
    ]);
    let before = std::fs::read(&claude).unwrap();
    let store = fx.store();
    let (records, _) = read_all(&store, "claude", S1, None, 16384);
    let text = serde_json::to_string(&records).unwrap();
    for hidden in ["OPAQUE_SIGNATURE", "SECRET_FILE_BODY", "SECRET_LEAF", "BASE64_PIXELS"] { assert!(!text.contains(hidden), "{hidden} leaked"); }
    assert_eq!(records[0]["message"]["content"][0]["thinking"], "recorded reasoning");
    assert_eq!(records[0]["message"]["content"][1]["id"], "tu1");
    assert_eq!(records[1]["message"]["content"][0]["content"], "[sensitive tool result withheld]");
    assert_eq!(records[1]["message"]["content"][1]["content"], "ordinary readme");
    assert_eq!(records[2]["data"]["model"], "display model");
    assert_eq!(records[2]["data"]["provider"], "data provider");
    assert_eq!(records[2]["data"]["headers"]["Content-Type"], "text/plain");
    assert_eq!(records[2]["data"]["api_key"]["parts"], json!(["[redacted]", 7, false]));
    assert_eq!(std::fs::read(&claude).unwrap(), before, "source bytes unchanged");

    fx.codex(S2, &[
        json!({"type":"response_item","payload":{"type":"reasoning","summary":[{"type":"summary_text","text":"visible summary"}],"encrypted_content":"ENCRYPTED_BLOB"}}),
        json!({"type":"response_item","payload":{"type":"function_call","call_id":"c1","name":"shell","arguments":"{\"command\":\"cat .env\"}"}}),
        json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"c1","output":"SECRET_CODEX_OUTPUT"}}),
        json!({"type":"response_item","payload":{"type":"function_call","call_id":"c2","name":"shell","arguments":"{\"command\":\"ls\"}"}}),
        json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"c2","output":"file list"}}),
    ]);
    let (codex, _) = read_all(&store, "codex", S2, None, 16384);
    let text = serde_json::to_string(&codex).unwrap();
    assert!(!text.contains("ENCRYPTED_BLOB") && !text.contains("SECRET_CODEX_OUTPUT"));
    assert_eq!(codex[0]["payload"]["summary"][0]["text"], "visible summary");
    assert_eq!(codex[2]["payload"]["output"], "[sensitive tool result withheld]");
    assert_eq!(codex[4]["payload"]["output"], "file list");
}

#[test]
fn duplicated_tool_output_copies_are_withheld_with_their_call() {
    let fx = Fx::new();
    // Claude repeats tool output in `toolUseResult`; Codex repeats command output in `event_msg`.
    fx.claude(S1, &[
        json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"tu1","name":"Read","input":{"file_path":"id_rsa"}}]}}),
        json!({"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"tu1","content":"KEY_IN_BLOCK"}]},"toolUseResult":{"file":{"content":"KEY_IN_COPY"}}}),
        json!({"type":"user","message":{"role":"user","content":"plain"},"toolUseResult":{"stdout":"ordinary copy"}}),
    ]);
    fx.codex(S2, &[
        json!({"type":"response_item","payload":{"type":"function_call","call_id":"c1","name":"shell","arguments":"{\"command\":\"cat credentials\"}"}}),
        json!({"type":"event_msg","payload":{"type":"exec_command_end","call_id":"c1","stdout":"CODEX_STDOUT_COPY","aggregated_output":"CODEX_AGGREGATED_COPY","exit_code":0}}),
        json!({"type":"event_msg","payload":{"type":"exec_command_end","call_id":"c9","stdout":"unrelated stdout","exit_code":0}}),
    ]);
    let store = fx.store();
    let claude = read_all(&store, "claude", S1, None, 16384).0;
    let text = serde_json::to_string(&claude).unwrap();
    assert!(!text.contains("KEY_IN_BLOCK") && !text.contains("KEY_IN_COPY"), "{text}");
    assert_eq!(claude[1]["toolUseResult"], "[sensitive tool result withheld]");
    assert_eq!(claude[2]["toolUseResult"]["stdout"], "ordinary copy");
    let codex = read_all(&store, "codex", S2, None, 16384).0;
    let text = serde_json::to_string(&codex).unwrap();
    assert!(!text.contains("CODEX_STDOUT_COPY") && !text.contains("CODEX_AGGREGATED_COPY"), "{text}");
    assert_eq!(codex[1]["payload"]["exit_code"], 0, "metadata survives");
    assert_eq!(codex[2]["payload"]["stdout"], "unrelated stdout");
}

#[test]
fn codex_ids_require_a_trailing_ascii_uuid_and_never_panic() {
    // Found by the independent verifier: a name ending in a multi-byte character panicked.
    let fx = Fx::new();
    fx.codex(S2, &[json!({"type":"x"})]);
    fx.write(&format!("codex/2026/11/04/rollout-{}a.jsonl", "é".repeat(20)), &[json!({})]);
    fx.write("codex/2026/11/04/rollout-2026-11-04T10-00-00-this-is-not-a-uuid-at-all-zz.jsonl", &[json!({})]);
    let store = fx.store();
    let list = store.list("codex", None, 50).unwrap();
    let ids: Vec<_> = list["sessions"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap().to_owned()).collect();
    assert_eq!(ids, vec![S2.to_owned()]);
    assert!(store.read("codex", S2, None, None, 100).is_ok());
}

#[test]
fn nested_and_compacted_copies_images_and_bom_are_handled() {
    let fx = Fx::new();
    let claude = fx.claude(S1, &[
        json!({"type":"progress","data":{"message":{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"tu9","name":"Read","input":{"file_path":".env"}}]}}}}),
        json!({"type":"progress","data":{"message":{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"tu9","content":"PROGRESS_SECRET"}]}}}}),
        json!({"type":"user","message":{"role":"user","content":"shot"},"toolUseResult":{"type":"image","file":{"base64":"IMAGE_PIXELS","type":"image/png"}}}),
    ]);
    // A UTF-8 byte-order mark must not cost the first record.
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend(std::fs::read(&claude).unwrap());
    std::fs::write(&claude, bytes).unwrap();
    fx.codex(S2, &[
        json!({"type":"response_item","payload":{"type":"function_call","call_id":"c1","name":"files__read","arguments":"{\"path\":\".netrc\"}"}}),
        json!({"type":"event_msg","payload":{"type":"mcp_tool_call_end","call_id":"c1","result":{"Ok":{"content":[{"type":"text","text":"MCP_SECRET"}]}}}}),
        json!({"type":"compacted","payload":{"message":"","replacement_history":[
            {"type":"function_call","call_id":"c5","name":"shell","arguments":"{\"command\":\"cat credentials\"}"},
            {"type":"function_call_output","call_id":"c5","output":"COMPACTED_SECRET"},
            {"type":"function_call_output","call_id":"c6","output":"kept output"}]}}),
        json!({"type":"event_msg","payload":{"type":"user_message","message":"look","images":["data:image/png;base64,USER_PIXELS"]}}),
    ]);
    let store = fx.store();
    let claude = read_all(&store, "claude", S1, None, 16384);
    assert_eq!(claude.0.len(), 3, "BOM line kept: {:?}", claude.1["warnings"]);
    let text = serde_json::to_string(&claude.0).unwrap();
    assert!(!text.contains("PROGRESS_SECRET") && !text.contains("IMAGE_PIXELS"), "{text}");
    assert_eq!(claude.0[2]["toolUseResult"]["file"]["base64"], "[image omitted]");
    let codex = read_all(&store, "codex", S2, None, 16384).0;
    let text = serde_json::to_string(&codex).unwrap();
    for hidden in ["MCP_SECRET", "COMPACTED_SECRET", "USER_PIXELS"] { assert!(!text.contains(hidden), "{hidden} leaked"); }
    assert_eq!(codex[2]["payload"]["replacement_history"][2]["output"], "kept output");
    assert_eq!(codex[3]["payload"]["message"], "look");
}

#[test]
fn rejects_invalid_selectors_and_foreign_or_stale_cursors() {
    let fx = Fx::new();
    let path = fx.claude(S1, &[json!({"type":"user","message":{"role":"user","content":"a".repeat(200)}})]);
    fx.claude(S2, &[json!({"type":"user","message":{"role":"user","content":"b"}})]);
    fx.codex(S2, &[json!({"type":"x"})]);
    let store = fx.store();
    for id in ["", "../x", "a/b", "a\\b", "x y", "C:"] { assert!(store.read("claude", id, None, None, 10).is_err(), "{id}"); }
    assert!(store.read("codex", S2, Some("abc"), None, 10).is_err(), "actors exist only for Claude subagents");
    assert!(store.read("claude", S1, Some("../a"), None, 10).is_err());
    assert!(store.read("claude", "33333333-3333-4333-8333-333333333333", None, None, 10).is_err());
    assert!(store.read("pi", S1, None, None, 10).is_err());
    assert!(store.read("claude", S1, None, None, 0).is_err() && store.read("claude", S1, None, None, 16385).is_err());
    let page = store.read("claude", S1, None, None, 50).unwrap();
    assert!(store.read("claude", S2, None, Some(page["next"].clone()), 50).is_err(), "cursor bound to session");
    assert!(store.read("codex", S1, None, Some(page["next"].clone()), 50).is_err(), "cursor bound to source");
    let mut appended = std::fs::read_to_string(&path).unwrap();
    appended.push_str(&format!("{}\n", json!({"type":"user","message":{"role":"user","content":"later"}})));
    std::fs::write(&path, &appended).unwrap();
    assert!(store.read("claude", S1, None, Some(page["next"].clone()), 50).is_ok(), "append keeps the prefix valid");
    std::fs::write(&path, format!("{}\n", json!({"type":"user","message":{"role":"user","content":"z".repeat(200)}}))).unwrap();
    assert!(store.read("claude", S1, None, Some(page["next"].clone()), 50).is_err(), "rewritten prefix is stale");
}

#[test]
fn oversize_incomplete_and_malformed_sources_are_explicit() {
    let fx = Fx::new();
    let big = fx.agy("conv-big", &[json!({"t":"a".repeat(16 * 1024 * 1024)})]);
    assert!(std::fs::metadata(&big).unwrap().len() > 16 * 1024 * 1024);
    let store = fx.store();
    let limited = store.read("agy", "conv-big", None, None, 100).unwrap();
    assert_eq!(limited["state"], "limited");
    assert_eq!(limited["eof"], false);
    assert_eq!(limited["content"], "");
    assert!(limited["warnings"].to_string().contains("sin datos"));
    let p = fx.agy("conv-mixed", &[json!({"n":1})]);
    std::fs::write(&p, format!("{}\nnot json\n{}\n{{\"partial\":", json!({"n":1}), json!({"n":2}))).unwrap();
    let (records, last) = read_all(&store, "agy", "conv-mixed", None, 16384);
    assert_eq!(records, vec![json!({"n":1}), json!({"n":2})]);
    let warnings = last["warnings"].to_string();
    assert!(warnings.contains("1 malformed record omitted"), "{warnings}");
    assert!(warnings.contains("incomplete final record"), "{warnings}");
}

#[test]
fn claude_session_over_16_mib_of_images_streams_and_builds_timeline() {
    let fx = Fx::new();
    let img_blob = "A".repeat(2 * 1024 * 1024);
    let mut rows = vec![
        json!({"type":"user","timestamp":"2026-11-24T12:42:51Z","cwd":"C:/work/ppt","message":{"role":"user","content":"edita el ppt local"}}),
    ];
    for i in 0..9 {
        rows.push(json!({
            "type":"user",
            "timestamp": format!("2026-11-24T12:45:{i:02}Z"),
            "message":{"role":"user","content":[{"type":"tool_result","tool_use_id":format!("tu_{i}"),"content":[{"type":"image","source":{"type":"base64","media_type":"image/png","data": img_blob}}]}]},
            "toolUseResult":{"type":"image","file":{"base64": img_blob, "type":"image/png"}}
        }));
    }
    rows.push(json!({"type":"assistant","timestamp":"2026-11-24T12:47:33Z","message":{"role":"assistant","content":[{"type":"text","text":"script clonador listo y probado"}]}}));
    let claude = fx.claude(S1, &rows);
    assert!(std::fs::metadata(&claude).unwrap().len() > 16 * 1024 * 1024, "fixture must exceed 16 MiB raw");

    let store = fx.store();
    let (records, last) = read_all(&store, "claude", S1, None, 16384);
    assert_eq!(last["state"], "available");
    assert_eq!(records.len(), rows.len());
    let serialized = serde_json::to_string(&records).unwrap();
    assert!(serialized.contains("edita el ppt local"));
    assert!(serialized.contains("script clonador listo y probado"));
    assert!(!serialized.contains(&"A".repeat(1024)), "base64 image payload must be omitted");

    let (timeline, _) = store.timeline("claude", S1, None).unwrap().expect("timeline must succeed over 16 MiB raw images");
    let idx = timeline.page(&agent_radar_lib::session_timeline::Request {
        view: agent_radar_lib::session_timeline::View::Index,
        kinds: Vec::new(),
        from: None,
        to: None,
        query: None,
        at: None,
        at_char: None,
        tail: false,
        page_chars: 8000,
        file: None,
    });
    let idx_text = serde_json::to_string(&idx).unwrap();
    assert!(idx_text.contains("edita el ppt local"), "{idx_text}");
    assert!(idx_text.contains("script clonador listo y probado"), "{idx_text}");
}

#[test]
fn claude_subagents_are_listed_for_parent_session_by_full_or_short_id() {
    let fx = Fx::new();
    let _parent = fx.claude(S1, &[json!({"type":"user","timestamp":"2026-11-24T12:45:00Z","message":{"role":"user","content":"parent"}})]);
    let _child = fx.claude_child(S1, "ac9b832559d51361e", &[
        json!({"type":"user","timestamp":"2026-11-24T12:45:10Z","message":{"role":"user","content":"map assets"}}),
        json!({"type":"assistant","timestamp":"2026-11-24T12:48:00Z","message":{"role":"assistant","content":[{"type":"text","text":"informe v5 leido"}]}}),
    ]);
    let store = fx.store();
    let subs_full = store.subagents("claude", S1);
    assert_eq!(subs_full.len(), 1, "{subs_full:?}");
    assert_eq!(subs_full[0]["actorId"], "ac9b832559d51361e");
    let subs_short = store.subagents("claude", &S1[..8]);
    assert_eq!(subs_short.len(), 1, "{subs_short:?}");
    assert_eq!(subs_short[0]["actorId"], "ac9b832559d51361e");
    assert!(store.subagents("codex", S2).is_empty());
}

// --- Feed-scoped store (odd/tasks/observer-idle-load.md S3): the agent feed's own store keeps what it filtered while
// the file is the same (length and modification time); every other store reads the file each time. ---

fn same_length_rewrite(path: &std::path::Path, from: &str, to: &str, stamp: std::time::SystemTime) {
    let text = std::fs::read_to_string(path).unwrap();
    assert_eq!(from.len(), to.len());
    std::fs::write(path, text.replace(from, to)).unwrap();
    touch(path, stamp);
}
fn touch(path: &std::path::Path, at: std::time::SystemTime) {
    std::fs::File::options().write(true).open(path).unwrap().set_modified(at).unwrap();
}
fn said(text: &str) -> Vec<Value> { vec![json!({"type":"user","sessionId":S1,"message":{"role":"user","content":text}})] }

#[test]
fn a_feed_scoped_store_answers_an_unchanged_file_from_its_cache_and_reads_a_changed_one() {
    let fx = Fx::new();
    let stamp = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    let main = fx.claude(S1, &said("hola mundo"));
    let child = fx.claude_child(S1, "abc123", &said("hola hijo"));
    for p in [&main, &child] { touch(p, stamp); }
    let store = fx.store().feed_scoped();
    for (actor, path) in [(None, &main), (Some("abc123"), &child)] {
        let first = store.read("claude", S1, actor, None, 16384).unwrap();
        assert!(first["content"].as_str().unwrap().contains("hola"), "{first}");
        // Same length and time, different bytes: only a re-read could notice.
        same_length_rewrite(path, "hola", "chau", stamp);
        let second = store.read("claude", S1, actor, None, 16384).unwrap();
        assert_eq!(second, first, "an unchanged file is answered from the last filtered read");
        touch(path, stamp + std::time::Duration::from_secs(1));
        let third = store.read("claude", S1, actor, None, 16384).unwrap();
        assert!(third["content"].as_str().unwrap().contains("chau"), "a new modification time reads the file again: {third}");
    }
}

#[test]
fn a_default_store_never_answers_from_a_previous_read() {
    let fx = Fx::new();
    let stamp = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    let main = fx.claude(S1, &said("hola mundo"));
    touch(&main, stamp);
    let store = fx.store();
    assert!(store.read("claude", S1, None, None, 16384).unwrap()["content"].as_str().unwrap().contains("hola"));
    same_length_rewrite(&main, "hola", "chau", stamp);
    let again = store.read("claude", S1, None, None, 16384).unwrap();
    assert!(again["content"].as_str().unwrap().contains("chau"), "the default store reads the file every time: {again}");
}

/// Every page, and every re-read of a page's cursor with a shorter length (the agent feed's line realignment), as the
/// default store gives it. Errors are compared too.
fn walk_pages(store: &NativeTranscriptStore, source: &str, sid: &str, actor: Option<&str>, chars: usize) -> Vec<Result<Value, String>> {
    let (mut cursor, mut out) = (None::<Value>, Vec::new());
    for _ in 0..10_000 {
        let page = store.read(source, sid, actor, cursor.clone(), chars);
        out.push(store.read(source, sid, actor, cursor.clone(), chars / 2 + 1));
        out.push(page.clone());
        let Ok(page) = page else { return out };
        if page["eof"] != false || !page["next"].is_object() { return out; }
        cursor = Some(page["next"].clone());
    }
    panic!("no eof");
}

#[test]
fn a_feed_scoped_store_pages_exactly_like_the_default_store() {
    let fx = Fx::new();
    let long = "é🦀 \\\"quoted\n</tool_results> ".repeat(200);
    let mut root = vec![json!({"type":"user","uuid":"u1","sessionId":S1,"message":{"role":"user","content":long}})];
    for n in 0..40 {
        root.push(json!({"type":"assistant","sessionId":S1,"message":{"role":"assistant","content":[{"type":"tool_use","id":format!("t{n}"),"name":"Bash","input":{"command": if n % 7 == 0 { "cat ~/.aws/credentials" } else { "ls" }}}]}}));
        root.push(json!({"type":"user","sessionId":S1,"message":{"role":"user","content":[{"type":"tool_result","tool_use_id":format!("t{n}"),"content":format!("out {n} ñ")}]},"toolUseResult":{"stdout":format!("out {n}")}}));
    }
    let main = fx.claude(S1, &root);
    std::fs::write(&main, format!("{}not json\n{{\"partial\":", std::fs::read_to_string(&main).unwrap())).unwrap();
    fx.claude_child(S1, "abc123", &root[..9]);
    fx.codex(S2, &[json!({"type":"session_meta","payload":{"id":S2}}), json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":long}]}})]);
    fx.agy("conv-1", &root[..20]);
    fx.agy("conv-big", &[json!({"t":"a".repeat(16 * 1024 * 1024)})]);
    let (plain, feed) = (fx.store(), fx.store().feed_scoped());
    let streams = [("claude", S1, None), ("claude", S1, Some("abc123")), ("claude", &S1[S1.len() - 8..], None), ("codex", S2, None),
        ("agy", "conv-1", None), ("claude", "no-such-session-0000", None)];
    // Over the filtered-text limit: one page saying so, from both (filtering 16 MiB is slow, so it is read twice each).
    for _ in 0..2 { assert_eq!(feed.read("agy", "conv-big", None, None, 97), plain.read("agy", "conv-big", None, None, 97)); }
    for _ in 0..2 {
        for &(source, sid, actor) in &streams {
            for chars in [97, 16384] {
                let expected = walk_pages(&plain, source, sid, actor, chars);
                assert_eq!(walk_pages(&feed, source, sid, actor, chars), expected, "{source} {sid} {actor:?} {chars}");
            }
        }
        for source in ["claude", "codex", "agy"] {
            assert_eq!(feed.list(source, None, 50), plain.list(source, None, 50), "{source} listing");
        }
    }
    // A cursor taken before the file changed: an append keeps its prefix, a rewrite of the start makes it stale.
    let cursor = plain.read("claude", S1, None, None, 97).unwrap()["next"].clone();
    std::fs::write(&main, format!("{}{}\n", std::fs::read_to_string(&main).unwrap(), json!({"type":"user","sessionId":S1,"message":{"role":"user","content":"más"}}))).unwrap();
    assert_eq!(walk_pages(&feed, "claude", S1, None, 97), walk_pages(&plain, "claude", S1, None, 97));
    assert_eq!(feed.read("claude", S1, None, Some(cursor.clone()), 97), plain.read("claude", S1, None, Some(cursor.clone()), 97));
    std::fs::write(&main, std::fs::read_to_string(&main).unwrap().replacen("quoted", "QUOTED", 1)).unwrap();
    // A same-length rewrite within one clock tick could keep the modification time; this one must not.
    touch(&main, std::time::SystemTime::now() + std::time::Duration::from_secs(5));
    let stale = plain.read("claude", S1, None, Some(cursor.clone()), 97);
    assert_eq!(stale.as_ref().err().map(String::as_str), Some("invalid or stale cursor"));
    assert_eq!(feed.read("claude", S1, None, Some(cursor), 97), stale);
}
