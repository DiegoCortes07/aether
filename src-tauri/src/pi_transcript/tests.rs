use super::*;
use std::io::Write;

fn fixture() -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("aether-transcript-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("synthetic.jsonl");
    (root, path)
}
fn line(file: &mut std::fs::File, value: Value) { writeln!(file, "{value}").unwrap(); }
#[test]
fn parent_path_must_match_the_actual_source_file() {
    let (root, parent) = fixture();
    let dir = root.join("child");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(&parent, "{\"type\":\"session\",\"id\":\"parent\"}\n").unwrap();
    for (name, id, path) in [("good.jsonl", "good", "../synthetic.jsonl"), ("bad.jsonl", "bad", "../foreign/synthetic.jsonl")] {
        std::fs::write(dir.join(name), format!("{}\n", serde_json::json!({"type":"session","id":id,"parentSession":path}))).unwrap();
    }
    std::fs::write(dir.join("absolute.jsonl"), format!("{}\n", serde_json::json!({"type":"session","id":"absolute","parentSession":parent.to_string_lossy()}))).unwrap();
    let sessions = TranscriptStore::new(vec![root]).list().unwrap();
    assert_eq!(sessions.iter().find(|s| s.id == "absolute").unwrap().parent_session_id.as_deref(), Some("parent"));
    assert_eq!(sessions.iter().find(|s| s.id == "good").unwrap().parent_session_id.as_deref(), Some("parent"));
    assert_eq!(sessions.iter().find(|s| s.id == "bad").unwrap().parent_session_id, None);
}
#[test]
fn cursor_survives_javascript_json_roundtrip() {
    let cursor = Cursor { offset: 42, prefix_hash: u64::MAX };
    let json = serde_json::to_string(&cursor).unwrap();
    let output = std::process::Command::new("node")
        .args(["-e", "process.stdout.write(JSON.stringify(JSON.parse(process.argv[1])))", &json])
        .output().unwrap();
    assert!(output.status.success());
    let returned: Cursor = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(returned.offset, cursor.offset);
    assert_eq!(returned.prefix_hash, cursor.prefix_hash);
}
#[test]
fn paging_retains_large_messages_and_results() {
    let (root, path) = fixture();
    let mut file = std::fs::File::create(&path).unwrap();
    line(&mut file, serde_json::json!({"type":"session","id":"test-session","cwd":"project","parentSession":"parent.jsonl"}));
    line(&mut file, serde_json::json!({"type":"message","id":"a","message":{"role":"assistant","content":[{"type":"text","text":"A".repeat(29000)}]}}));
    line(&mut file, serde_json::json!({"type":"message","id":"b","parentId":"a","message":{"role":"toolResult","toolName":"bash","content":[{"type":"text","text":"B".repeat(7000)}]}}));
    let store = TranscriptStore::new(vec![root]);
    assert_eq!(store.list().unwrap()[0].parent.as_deref(), Some("parent.jsonl"));
    let mut cursor = None;
    let mut text = String::new();
    loop {
        let page = store.read("test-session", cursor, 512).unwrap();
        text.push_str(&page.content);
        cursor = page.next;
        if cursor.is_none() { assert!(page.eof); break; }
    }
    assert!(text.contains(&"A".repeat(29000)));
    assert!(text.contains(&"B".repeat(7000)));
    assert!(text.contains("parentId"));
}
#[test]
fn rejects_paths_and_masks_known_secrets_and_signatures() {
    let (root, path) = fixture();
    let mut file = std::fs::File::create(path).unwrap();
    line(&mut file, serde_json::json!({"type":"session","id":"safe"}));
    line(&mut file, serde_json::json!({"type":"message","id":"a","message":{"role":"assistant","content":[{"type":"thinking","thinking":"visible", "thinkingSignature":"opaque-signature"},{"type":"text","text":"password=supersecret"},{"type":"image","data":"imagepayload"}]}}));
    let store = TranscriptStore::new(vec![root]);
    for id in ["../safe", "unknown", "a/b"] { assert!(store.read(id, None, 1000).is_err()); }
    assert!(store.read("safe", Some(Cursor { offset: 1000, prefix_hash: 0 }), 1000).is_err());
    let page = store.read("safe", None, 1000).unwrap();
    assert!(page.content.contains("visible"));
    assert!(!page.content.contains("supersecret"));
    assert!(!page.content.contains("opaque-signature"));
    assert!(!page.content.contains("imagepayload"));
}
#[test]
fn preserves_tool_payloads_and_tree_summaries() {
    let (root, path) = fixture();
    let mut file = std::fs::File::create(&path).unwrap();
    line(&mut file, serde_json::json!({"type":"session","id":"safe"}));
    line(&mut file, serde_json::json!({"type":"message","id":"call","message":{"role":"assistant","content":[{"type":"toolCall","id":"call-1","name":"lookup","arguments":{"data":{"city":"Lima"},"model":"chair","provider":"carpenter","headers":["Title"]}},{"type":"toolCall","id":"call-2","name":"read","arguments":{"path":".env"}}]}}));
    line(&mut file, serde_json::json!({"type":"message","id":"result","parentId":"call","message":{"role":"toolResult","toolCallId":"call-1","details":{"data":"ordinary result"},"content":[{"type":"text","text":"result"}]}}));
    line(&mut file, serde_json::json!({"type":"message","id":"secret","message":{"role":"toolResult","toolCallId":"call-2","content":[{"type":"text","text":"hidden sensitive body"}]}}));
    line(&mut file, serde_json::json!({"type":"compaction","id":"compact","parentId":"result","summary":"retained compact context","firstKeptEntryId":"first-entry"}));
    line(&mut file, serde_json::json!({"type":"branch_summary","id":"branch","parentId":"compact","summary":"retained branch context","fromId":"branch-origin"}));
    line(&mut file, serde_json::json!({"type":"custom_message","id":"custom","content":"retained custom text"}));
    let before = std::fs::read(&path).unwrap();
    let store = TranscriptStore::new(vec![root]);
    let mut cursor = None;
    let mut text = String::new();
    loop {
        let page = store.read("safe", cursor, 17).unwrap();
        text.push_str(&page.content);
        cursor = page.next;
        if cursor.is_none() { assert!(page.eof); break; }
    }
    let missing: Vec<_> = ["Lima", "chair", "carpenter", "Title", "ordinary result", "retained compact context", "retained branch context", "first-entry", "branch-origin", "retained custom text"].into_iter().filter(|s| !text.contains(s)).collect();
    assert!(missing.is_empty(), "missing: {missing:?}");
    assert!(text.contains("[sensitive tool result withheld]"));
    assert!(!text.contains("hidden sensitive body"));
    assert_eq!(std::fs::read(path).unwrap(), before);
}
#[test]
fn append_during_paging_and_incomplete_line() {
    let (root, path) = fixture();
    let mut file = std::fs::File::create(&path).unwrap();
    line(&mut file, serde_json::json!({"type":"session","id":"safe"}));
    line(&mut file, serde_json::json!({"type":"message","id":"one","message":{"role":"user","content":"hello world"}}));
    write!(file, "{{\"type\":").unwrap();
    let store = TranscriptStore::new(vec![root]);
    let first = store.read("safe", None, 5).unwrap();
    assert!(!first.warnings.is_empty());
    writeln!(file, "\"message\",\"id\":\"two\",\"message\":{{\"role\":\"user\",\"content\":\"appended\"}}}}").unwrap();
    let mut cursor = first.next;
    let mut text = first.content;
    while let Some(c) = cursor {
        let page = store.read("safe", Some(c), 5).unwrap();
        text.push_str(&page.content);
        cursor = page.next;
    }
    assert!(text.contains("appended"));
}
