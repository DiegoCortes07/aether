use super::*;
use std::io::Write;

fn fixture() -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("aether-transcript-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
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
fn escaped_edit_result_stays_json_across_pages_and_masks_credentials() {
    let (root, path) = fixture();
    let mut file = std::fs::File::create(&path).unwrap();
    line(&mut file, serde_json::json!({"type":"session","id":"edit-session"}));
    let payload = format!("{} {} {}", "escaped \\\"quote\\\" \\\\ path ".repeat(1200), r#"{"password":"syntheticsecret"}"#, "ordinary patch ".repeat(1200));
    line(&mut file, serde_json::json!({"type":"message","id":"call","message":{"role":"assistant","content":[{"type":"toolCall","id":"edit-1","name":"edit","arguments":{"password":"nestedpass","api_key":"nestedkey","token":"nestedtoken","path":"file.txt"}}]}}));
    line(&mut file, serde_json::json!({"type":"message","id":"result","parentId":"call","message":{"role":"toolResult","toolCallId":"edit-1","details":{"diff":payload,"patch":payload,"password":"resultpass","api_key":"resultkey","token":"resulttoken","note":"ghp_1234567890abcdefghij"},"content":[{"type":"text","text":"retained result"}]}}));
    drop(file);
    let before = std::fs::read(&path).unwrap();
    let store = TranscriptStore::new(vec![root]);
    let mut cursor = None;
    let mut joined = String::new();
    let mut pages = 0;
    loop {
        let page = store.read("edit-session", cursor, 1024).unwrap();
        assert!(page.warnings.is_empty());
        joined.push_str(&page.content);
        pages += 1;
        cursor = page.next;
        if cursor.is_none() { assert!(page.eof); break; }
        assert!(!page.eof);
    }
    assert!(pages > 2);
    let records: Vec<Value> = joined.lines().map(|line| serde_json::from_str(line).expect("each joined record must be valid JSON")).collect();
    assert_eq!(records.len(), 2);
    assert_eq!(records[1]["parentId"], "call");
    for key in ["diff", "patch"] {
        let value = records[1]["message"]["details"][key].as_str().unwrap();
        assert!(value.contains("escaped \\\"quote\\\" \\\\ path"));
        assert!(value.contains(&"ordinary patch ".repeat(1200)));
        assert_eq!(value, crate::assistant::redact(&payload));
    }
    assert!(joined.contains("retained result"));
    for secret in ["syntheticsecret", "nestedpass", "nestedkey", "nestedtoken", "resultpass", "resultkey", "resulttoken", "ghp_1234567890abcdefghij"] { assert!(!joined.contains(secret), "leaked {secret}"); }
    assert_eq!(std::fs::read(path).unwrap(), before);
}
#[test]
fn sensitive_key_containers_mask_text_leaves_and_preserve_structure() {
    let (root, path) = fixture();
    let mut file = std::fs::File::create(&path).unwrap();
    line(&mut file, serde_json::json!({"type":"session","id":"container-session"}));
    line(&mut file, serde_json::json!({"type":"message","id":"result","parentId":"call","message":{"role":"toolResult","details":{"password":["shortsecret", {"nested":["anothersecret", 7, true, null]}], "ordinary":"retained sibling"}}}));
    drop(file);
    let before = std::fs::read(&path).unwrap();
    let store = TranscriptStore::new(vec![root]);
    let mut cursor = None;
    let mut joined = String::new();
    loop {
        let page = store.read("container-session", cursor, 17).unwrap();
        assert!(page.warnings.is_empty());
        joined.push_str(&page.content);
        cursor = page.next;
        if cursor.is_none() { assert!(page.eof); break; }
        assert!(!page.eof);
    }
    let records: Vec<Value> = joined.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["id"], "result");
    assert_eq!(records[0]["parentId"], "call");
    assert_eq!(records[0]["message"]["details"]["ordinary"], "retained sibling");
    assert_eq!(records[0]["message"]["details"]["password"], serde_json::json!(["[redacted]", {"nested":["[redacted]", 7, true, null]}]));
    assert!(!joined.contains("shortsecret"));
    assert!(!joined.contains("anothersecret"));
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

/// P3-1b measurement (L28): a SYNTHETIC session shaped like the census (call/result pairs, thinking, text)
/// at the size of the largest child session below the read limit, read page by page to EOF. Never reads
/// real sessions. Run once: `cargo test pi_transcript -- --ignored --nocapture read_cost_of_the_largest_child_size`.
#[test]
#[ignore = "measurement for P3-1b; takes tens of seconds"]
fn read_cost_of_the_largest_child_size() {
    const TARGET: usize = 10_472_610;
    let id = "0198a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b";
    let (root, path) = fixture();
    let words = ["alpha", "build", "cargo", "diff", "error", "file", "graph", "handle", "index", "join", "kernel", "layer"];
    let prose = |n: usize, len: usize| -> String {
        let mut out = String::with_capacity(len + 8);
        let mut i = n;
        while out.len() < len { out.push_str(words[i % words.len()]); out.push(' '); i = i.wrapping_mul(31).wrapping_add(7); }
        out.truncate(len);
        out
    };
    let mut text = format!("{}\n", serde_json::json!({"type":"session","id":id,"cwd":"C:/work/demo"}));
    let mut n = 0usize;
    while text.len() < TARGET - 40_000 {
        let call = format!("tc{n}");
        text.push_str(&format!("{}\n", serde_json::json!({"type":"message","id":format!("c{n}"),"message":{"role":"assistant","content":[
            {"type":"thinking","thinking":prose(n, 2_000),"thinkingSignature":prose(n + 1, 300)},
            {"type":"text","text":prose(n + 2, 400)},
            {"type":"toolCall","id":call,"name":"bash","arguments":{"command":format!("cargo test --quiet {}", prose(n + 3, 120)),"timeout":120}}],
            "usage":{"input":1000,"output":200}}})));
        text.push_str(&format!("{}\n", serde_json::json!({"type":"message","id":format!("r{n}"),"message":{"role":"toolResult","toolCallId":call,
            "toolName":"bash","isError":n % 7 == 0,"content":[{"type":"text","text":prose(n + 4, 9_000)}],"durationMs":42}})));
        n += 1;
    }
    let empty = serde_json::json!({"type":"custom","customType":"pad","content":""}).to_string().len() + 1;
    let pad = TARGET - text.len() - empty;
    text.push_str(&format!("{}\n", serde_json::json!({"type":"custom","customType":"pad","content":"x".repeat(pad)})));
    assert_eq!(text.len(), TARGET);
    std::fs::write(&path, &text).unwrap();
    assert_eq!(std::fs::metadata(&path).unwrap().len() as usize, TARGET);

    let store = TranscriptStore::new(vec![root.clone()]);
    let (mut cursor, mut pages, mut max, mut chars) = (None, 0usize, std::time::Duration::ZERO, 0usize);
    let start = std::time::Instant::now();
    loop {
        let t = std::time::Instant::now();
        let page = store.read(id, cursor, 16_384).unwrap();
        max = max.max(t.elapsed());
        pages += 1;
        chars += page.content.len();
        if page.eof { break; }
        cursor = page.next;
    }
    let total = start.elapsed();
    println!("PI_MEASURE bytes={TARGET} filtered_bytes={chars} pairs={n} pages={pages} max_page_ms={} total_ms={}", max.as_millis(), total.as_millis());
    std::fs::remove_dir_all(root).unwrap();
}

mod p31b_verifier {
    use super::*;
    use serde_json::json;
    const STALE: &str = "invalid or stale cursor";
    fn read(s: &TranscriptStore, c: Option<Cursor>, n: usize) -> Result<Page,String> {
        s.read_feed("probe", c, n)
    }
    fn seed() -> (PathBuf,PathBuf,String) {
        let (root,path)=fixture();
        let text=[
            json!({"type":"session","id":"probe"}),
            json!({"type":"message","message":{"role":"assistant","content":[{"type":"toolCall","id":"private-call","name":"read","arguments":{"path":".env"}},{"type":"text","text":"á🦀 ordinary ".repeat(40)}]}}),
            json!({"type":"message","message":{"role":"toolResult","toolCallId":"private-call","content":"private-body-marker"}}),
            json!({"type":"message","message":{"role":"user","content":"password=firstsecret"}}),
            json!({"type":"custom","content":"tail ".repeat(80)})
        ].iter().map(|v|format!("{v}\n")).collect::<String>();
        fs::write(&path,&text).unwrap(); (root,path,text)
    }
    #[test]
    fn feed_incremental_verifier_compatibility_and_tails() {
        let (root,path,text)=seed();
        let store=TranscriptStore::new(vec![root.clone()]);
        let mut joined=String::new(); let mut cursor=None;
        for n in [1,17,128,16384] {
            let actual=read(&store,cursor.clone(),n).unwrap();
            let expected=store.read("probe",cursor.clone(),n).unwrap();
            assert_eq!(serde_json::to_value(&actual).unwrap(),serde_json::to_value(&expected).unwrap());
            let cold=TranscriptStore::new(vec![root.clone()]);
            assert_eq!(read(&cold,cursor.clone(),n).unwrap().content,expected.content);
            joined.push_str(&actual.content); cursor=actual.next;
            if actual.eof { break; }
        }
        assert!(!joined.contains("private-body-marker"));
        assert!(joined.contains("sensitive tool result withheld"));
        assert!(!joined.contains("firstsecret"));
        println!("COMPAT_HASH={}",hash(&joined));
        fs::write(&path,format!("{text}{{\"type\":" )).unwrap();
        let first=read(&store,None,17).unwrap();
        fs::write(&path,format!("{text}{}\n",json!({"type":"custom","content":"completed á🦀"}))).unwrap();
        let mut out=first.content; let mut c=first.next;
        while let Some(next)=c { let p=read(&store,Some(next),128).unwrap();out.push_str(&p.content);c=p.next; }
        assert!(out.contains("completed á🦀"));
        let before=hash(&fs::read_to_string(&path).unwrap());
        for (id,n) in [("../probe",128),("probe",0),("probe",16385)] {
            assert_eq!(store.read_feed(id,None,n).unwrap_err(),"invalid session id or page size");
            assert_eq!(before,hash(&fs::read_to_string(&path).unwrap()));
        }
        fs::write(&path,format!("{text}{{\"type\":" )).unwrap();
        let all=read(&store,None,16384).unwrap();
        assert_eq!(all.warnings,vec!["incomplete final record"]); assert!(all.eof);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn feed_incremental_verifier_raw_integrity_and_guards() {
        let (root,path,text)=seed();let s=TranscriptStore::new(vec![root.clone()]);
        let cursor=read(&s,None,1000).unwrap().next.unwrap();
        // The consumed secret is changed but its sanitized representation is identical.
        fs::write(&path,text.replace("firstsecret","othersecret")).unwrap();
        let before=hash(&fs::read_to_string(&path).unwrap());
        let raw=read(&s,Some(cursor.clone()),17);
        assert_eq!(raw.unwrap_err(),STALE);
        assert_eq!(before,hash(&fs::read_to_string(&path).unwrap()));
        fs::write(&path,&text).unwrap();fs::write(root.join("duplicate.jsonl"),&text).unwrap();
        let before=hash(&fs::read_to_string(&path).unwrap());
        assert_eq!(read(&s,Some(cursor.clone()),17).unwrap_err(),"duplicate session id");
        assert_eq!(before,hash(&fs::read_to_string(&path).unwrap()));
        fs::remove_file(root.join("duplicate.jsonl")).unwrap();
        fs::write(&path,"{\"type\":\"session\",\"id\":\"probe\"}\n").unwrap();
        let before=hash(&fs::read_to_string(&path).unwrap());
        assert_eq!(read(&s,Some(cursor),17).unwrap_err(),STALE);
        assert_eq!(before,hash(&fs::read_to_string(&path).unwrap()));
        fs::remove_dir_all(root).unwrap();
    }
    #[cfg(windows)]
    #[test]
    fn feed_incremental_verifier_warm_root_junction_is_refused() {
        let (root,path,_)=seed(); let s=TranscriptStore::new(vec![root.clone()]);
        let c=read(&s,None,17).unwrap().next;
        let moved=root.with_extension("moved");fs::rename(&root,&moved).unwrap();
        let result=std::process::Command::new("cmd").args(["/D","/C","mklink","/J"])
            .arg(&root).arg(&moved).output().unwrap();assert!(result.status.success());
        let moved_file=moved.join(path.file_name().unwrap());
        let before=hash(&fs::read_to_string(&moved_file).unwrap());
        assert_eq!(read(&s,c,17).unwrap_err(),"session not found");
        assert_eq!(before,hash(&fs::read_to_string(&moved_file).unwrap()));
        fs::remove_dir(&root).unwrap();fs::remove_dir_all(moved).unwrap();
    }
}

/// A long session whose first page is only bootstrap instructions and whose last records are the turn in progress.
fn multipage_session() -> (PathBuf, TranscriptStore) {
    let (root, path) = fixture();
    let mut file = std::fs::File::create(&path).unwrap();
    line(&mut file, serde_json::json!({"type":"session","id":"long-session"}));
    line(&mut file, serde_json::json!({"type":"message","id":"boot","message":{"role":"user","content":format!("BOOTSTRAP {}", "b".repeat(6000))}}));
    for i in 0..40 {
        line(&mut file, serde_json::json!({"type":"message","id":format!("old-{i}"),"message":{"role":"assistant","content":"o".repeat(300)}}));
    }
    line(&mut file, serde_json::json!({"type":"message","id":"now-1","message":{"role":"user","content":"CURRENT PROMPT"}}));
    line(&mut file, serde_json::json!({"type":"message","id":"now-2","message":{"role":"assistant","content":"CURRENT ANSWER"}}));
    (root.clone(), TranscriptStore::new(vec![root]))
}

#[test]
fn tail_returns_the_final_records_of_the_turn_in_progress() {
    let (root, store) = multipage_session();
    let head = store.read("long-session", None, 4000).unwrap();
    assert!(head.content.contains("BOOTSTRAP") && !head.content.contains("CURRENT") && !head.eof, "the first page is only bootstrap");
    let tail = store.read_tail("long-session", 4000).unwrap();
    assert!(tail.content.contains("CURRENT PROMPT") && tail.content.ends_with("\"type\":\"message\"}\n"), "{}", tail.content);
    assert!(tail.content.contains("CURRENT ANSWER") && !tail.content.contains("BOOTSTRAP"));
    assert!(tail.content.chars().count() <= 4000);
    assert!(tail.content.starts_with('{'), "the tail starts at a record boundary: {}", &tail.content[..40]);
    assert!(tail.eof && tail.next.is_none(), "the tail reaches the end of the stream");
    // skippedChars says how much earlier sanitized text exists, so a tail is never read as the whole session.
    let mut whole = String::new();
    let mut cursor = None;
    loop { let p = store.read("long-session", cursor, 16_384).unwrap(); whole.push_str(&p.content); cursor = p.next; if cursor.is_none() { break; } }
    assert!(whole.ends_with(&tail.content));
    assert_eq!(tail.skipped_chars, Some(whole.chars().count() - tail.content.chars().count()));
    assert_eq!(head.skipped_chars, None, "forward pages keep their shape");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn tail_of_a_short_session_is_the_whole_stream_and_an_oversized_last_record_is_cut() {
    let (root, store) = multipage_session();
    let short = store.read_tail("long-session", 16_384).unwrap();
    assert!(short.content.contains("CURRENT ANSWER"));
    let tiny = store.read_tail("long-session", 10).unwrap();
    assert_eq!(tiny.content.chars().count(), 10, "a record longer than the page is cut, not dropped");
    assert!(tiny.content.ends_with('\n'));
    assert!(store.read_tail("long-session", 0).is_err() && store.read_tail("../x", 10).is_err());
    let _ = std::fs::remove_dir_all(root);
}

/// A real Gentle Shell session starts with one ~129 KB `system` record: header, system, user, tool activity.
fn system_session(role: &str) -> (PathBuf, TranscriptStore) {
    let (root, path) = fixture();
    let mut file = std::fs::File::create(&path).unwrap();
    line(&mut file, serde_json::json!({"type":"session","id":"sys-session"}));
    let sections: serde_json::Map<String, Value> = (0..30).map(|n| (format!("section-{n}"), Value::String("s".repeat(4000)))).collect();
    line(&mut file, serde_json::json!({"type":"message","id":"sys","message":{"role":role,"content":"","sections":sections}}));
    line(&mut file, serde_json::json!({"type":"message","id":"u1","parentId":"sys","message":{"role":"user","content":"FIRST PROMPT"}}));
    line(&mut file, serde_json::json!({"type":"message","id":"a1","message":{"role":"assistant","content":[
        {"type":"toolCall","id":"tc1","name":"bash","arguments":{"command":"echo hi"}}]}}));
    line(&mut file, serde_json::json!({"type":"message","id":"r1","message":{"role":"toolResult","toolCallId":"tc1","toolName":"bash","content":[{"type":"text","text":"hi"}]}}));
    drop(file);
    assert!(std::fs::metadata(&path).unwrap().len() > 100_000);
    (root.clone(), TranscriptStore::new(vec![root]))
}

#[test]
fn system_and_developer_records_are_compacted_to_a_stub_and_the_first_page_reaches_the_activity() {
    for role in ["system", "developer"] {
        let (root, store) = system_session(role);
        let page = store.read("sys-session", None, 4000).unwrap();
        let first = page.content.lines().next().unwrap();
        assert!(first.len() < 256, "{role}: sanitized system line is {} bytes", first.len());
        let stub: Value = serde_json::from_str(first).unwrap();
        assert_eq!((stub["type"].as_str(), stub["id"].as_str(), stub["message"]["role"].as_str()), (Some("message"), Some("sys"), Some(role)));
        assert_eq!(stub["message"]["content"], "[system prompt omitted]");
        assert!(stub["message"].get("sections").is_none());
        assert!(page.content.contains("FIRST PROMPT"), "{role}: the user prompt is on page 1");
        assert!(page.content.contains("\"toolCall\"") && page.content.contains("echo hi"), "{role}: the tool call is on page 1");
        assert!(page.content.contains("\"toolResult\""), "{role}: the tool result is on page 1");
        assert!(page.eof, "{role}: the whole stream fits the first page");
        let _ = std::fs::remove_dir_all(root);
    }
}

#[test]
fn ordinary_user_and_assistant_messages_are_not_compacted() {
    let (root, path) = fixture();
    let mut file = std::fs::File::create(&path).unwrap();
    line(&mut file, serde_json::json!({"type":"session","id":"plain"}));
    line(&mut file, serde_json::json!({"type":"message","id":"u","message":{"role":"user","content":"x".repeat(2000)}}));
    line(&mut file, serde_json::json!({"type":"message","id":"a","message":{"role":"assistant","content":"short answer","sections":{"k":"kept"}}}));
    drop(file);
    let page = TranscriptStore::new(vec![root.clone()]).read("plain", None, 4000).unwrap();
    assert!(page.content.contains(&"x".repeat(2000)) && page.content.contains("short answer") && page.content.contains("\"sections\":{\"k\":\"kept\"}"));
    assert!(!page.content.contains("system prompt omitted"));
    let _ = std::fs::remove_dir_all(root);
}

fn session_file(root: &Path, id: &str, text: &str) {
    let body = format!("{}\n{}\n", serde_json::json!({"type":"session","id":id}), serde_json::json!({"type":"message","id":"m","message":{"role":"user","content":text}}));
    std::fs::write(root.join(format!("{id}.jsonl")), body).unwrap();
}

#[test]
fn a_session_is_found_by_its_full_id_its_short_tag_or_a_suffix() {
    let (root, _) = fixture();
    let full = "0198a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b";
    session_file(&root, full, "the one we want");
    session_file(&root, "0198ffff-0000-7000-8000-aaaaaaaaaaaa", "another session");
    let store = TranscriptStore::new(vec![root]);
    let short = crate::assistant::short_session(full);
    for target in [full, short.as_str(), "2e3f4a5b", &full[full.len() - 12..]] {
        let page = store.read(target, None, 4000).unwrap_or_else(|e| panic!("{target}: {e}"));
        assert!(page.content.contains("the one we want"), "{target} read the wrong session");
        assert!(store.read_tail(target, 4000).unwrap().content.contains("the one we want"));
    }
}

#[test]
fn a_short_reference_is_never_a_guess() {
    let (root, _) = fixture();
    session_file(&root, "aaaaaaaa-1111-4111-8111-00000000beef", "first");
    session_file(&root, "bbbbbbbb-2222-4222-8222-00000000beef", "second");
    let store = TranscriptStore::new(vec![root]);
    // Two sessions whose ids end the same way: the short tag names both, so it is refused.
    assert_eq!(store.read("0000beef", None, 100).unwrap_err(), "ambiguous session id");
    // Too short to be a suffix, and a tag that nothing ends with.
    assert_eq!(store.read("beef", None, 100).unwrap_err(), "session not found");
    assert_eq!(store.read("00000000", None, 100).unwrap_err(), "session not found");
    // The full id still reads exactly the one it names.
    assert!(store.read("aaaaaaaa-1111-4111-8111-00000000beef", None, 100).unwrap().content.contains("first"));
    assert!(store.read("bbbbbbbb-2222-4222-8222-00000000beef", None, 100).unwrap().content.contains("second"));
}

#[test]
fn an_exact_id_wins_over_a_longer_id_that_ends_with_it() {
    let (root, _) = fixture();
    session_file(&root, "abcdef12", "exact");
    session_file(&root, "0000-abcdef12", "suffix holder");
    let store = TranscriptStore::new(vec![root]);
    assert!(store.read("abcdef12", None, 100).unwrap().content.contains("exact"));
}

#[test]
fn fast_walk_lists_rewritten_headers_and_rejects_junctions() {
    let (root, path) = fixture();
    std::fs::write(&path, "{\"type\":\"session\",\"id\":\"hdr-v1\",\"name\":\"First\"}\n").unwrap();
    let store = TranscriptStore::new(vec![root.clone()]);
    let s1 = store.list().unwrap();
    assert_eq!(s1.len(), 1);
    assert_eq!(s1[0].id, "hdr-v1");
    assert_eq!(s1[0].label.as_deref(), Some("First"));

    // Modify header: different length / mtime invalidates global header cache immediately.
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&path, "{\"type\":\"session\",\"id\":\"hdr-v2\",\"name\":\"SecondUpdated\"}\n").unwrap();
    let s2 = store.list().unwrap();
    assert_eq!(s2.len(), 1);
    assert_eq!(s2[0].id, "hdr-v2");
    assert_eq!(s2[0].label.as_deref(), Some("SecondUpdated"));

    #[cfg(windows)]
    {
        let outside = std::env::temp_dir().join(format!("aether-pi-outside-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("escaped.jsonl"), "{\"type\":\"session\",\"id\":\"escaped-id\"}\n").unwrap();
        let junction = root.join("linked-out");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J", &junction.to_string_lossy(), &outside.to_string_lossy()])
            .status().unwrap();
        assert!(status.success(), "mklink /J should succeed without elevation");
        let listed = store.list().unwrap();
        assert!(listed.iter().all(|s| s.id != "escaped-id"), "junction dir must never be listed");
        assert!(store.read("escaped-id", None, 100).is_err(), "junction dir must never be read");
        let _ = std::fs::remove_dir(&junction);
        let _ = std::fs::remove_dir_all(&outside);
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn pi_timeline_cache_coalesces_parallel_reads_and_invalidates_on_append() {
    let (root, _) = fixture();
    session_file(&root, "pi-cache-alpha", "alpha message");
    session_file(&root, "pi-cache-beta", "beta message");
    let store = Arc::new(TranscriptStore::new(vec![root.clone()]));
    let (a1, a2, b1, b2) = std::thread::scope(|s| {
        let h1 = s.spawn(|| store.timeline("pi-cache-alpha").unwrap().0);
        let h2 = s.spawn(|| store.timeline("pi-cache-alpha").unwrap().0);
        let h3 = s.spawn(|| store.timeline("pi-cache-beta").unwrap().0);
        let h4 = s.spawn(|| store.timeline("pi-cache-beta").unwrap().0);
        (h1.join().unwrap(), h2.join().unwrap(), h3.join().unwrap(), h4.join().unwrap())
    });
    assert!(Arc::ptr_eq(&a1, &a2), "parallel reads of alpha must share one parsed Timeline");
    assert!(Arc::ptr_eq(&b1, &b2), "parallel reads of beta must share one parsed Timeline");
    let parsed_before = store.parsed_records.load(std::sync::atomic::Ordering::Relaxed);
    let a3 = store.timeline("pi-cache-alpha").unwrap().0;
    assert!(Arc::ptr_eq(&a1, &a3), "alpha must remain cached after reading beta");
    assert_eq!(store.parsed_records.load(std::sync::atomic::Ordering::Relaxed), parsed_before, "cache hit parses 0 records");

    // Appending a line invalidates the cache immediately.
    let mut f = std::fs::OpenOptions::new().append(true).open(root.join("pi-cache-alpha.jsonl")).unwrap();
    writeln!(f, "{}", serde_json::json!({"type":"message","id":"m2","message":{"role":"user","content":"appended message"}})).unwrap();
    drop(f);
    let a4 = store.timeline("pi-cache-alpha").unwrap().0;
    assert!(!Arc::ptr_eq(&a1, &a4), "appended file must produce a new Timeline");
    assert_eq!(a4.page(&crate::session_timeline::Request::default())["entries"].as_u64(), Some(2));
    let _ = std::fs::remove_dir_all(&root);
}
