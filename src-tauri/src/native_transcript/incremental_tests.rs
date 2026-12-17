//! odd/tasks/chat-queue-and-transcript-measure.md S3: a feed-scoped store that already filtered a transcript filters
//! only the lines appended since, and gives exactly what filtering the grown file from its first byte gives.
use super::*;
use std::io::Write;

const ID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";

struct Fixture { root: PathBuf, file: PathBuf }
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("aether-native-incr-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("C--a")).unwrap();
        let file = root.join("C--a").join(format!("{ID}.jsonl"));
        Self { root, file }
    }
    fn store(&self) -> NativeTranscriptStore { NativeTranscriptStore::new(vec![(NativeSource::Claude, self.root.clone())]).feed_scoped() }
    fn write(&self, text: &str) { fs::write(&self.file, text).unwrap(); }
    /// Sets the modification time to `at`, so a rewrite can keep the exact same timestamp.
    fn set_modified(&self, at: SystemTime) {
        fs::File::options().write(true).open(&self.file).unwrap().set_modified(at).unwrap();
    }
    fn append(&self, text: &str) { fs::OpenOptions::new().append(true).open(&self.file).unwrap().write_all(text.as_bytes()).unwrap(); }
    /// Every page of the session, as (first page without its cursor and content, all the content).
    fn pages(&self, store: &NativeTranscriptStore) -> (Value, String) {
        let mut cursor = None;
        let (mut first, mut all) = (None, String::new());
        loop {
            let page = store.read("claude", ID, None, cursor, MAX_PAGE).unwrap();
            all.push_str(page["content"].as_str().unwrap());
            first.get_or_insert_with(|| { let mut f = page.clone(); f["next"] = Value::Null; f["content"] = Value::Null; f["eof"] = Value::Null; f });
            if page["next"].is_null() { return (first.unwrap(), all); }
            cursor = Some(page["next"].clone());
        }
    }
    /// What a store with nothing kept reads from the file now.
    fn fresh(&self) -> (Value, String) { self.pages(&self.store()) }
}
impl Drop for Fixture { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.root); } }

fn user(n: usize) -> String { format!("{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":\"hola {n}\"}}}}\n") }
fn lines(range: std::ops::Range<usize>) -> String { range.map(user).collect() }
fn filtered_bytes() -> usize { FILTERED_BYTES.with(|c| c.replace(0)) }

/// Reads with a store that keeps what it read, grows the file with `grow`, and checks the next read equals a fresh one.
fn grows_like_a_fresh_read(before: &str, grow: impl FnOnce(&Fixture)) -> (Fixture, NativeTranscriptStore) {
    let fx = Fixture::new();
    fx.write(before);
    let store = fx.store();
    fx.pages(&store);
    grow(&fx);
    assert_eq!(fx.pages(&store), fx.fresh());
    (fx, store)
}

#[test]
fn appended_lines_read_like_a_fresh_full_read() {
    grows_like_a_fresh_read(&lines(0..20), |fx| fx.append(&user(20)));
    grows_like_a_fresh_read(&lines(0..20), |fx| fx.append(&lines(20..300)));
    // A line the filter masks.
    let (fx, store) = grows_like_a_fresh_read(&lines(0..5), |fx| fx.append("{\"type\":\"user\",\"password\":\"hunter2hunter2\",\"message\":{\"role\":\"user\",\"content\":\"x\"}}\n"));
    assert!(!fx.pages(&store).1.contains("hunter2hunter2"));
    // A malformed line and a blank one.
    grows_like_a_fresh_read(&lines(0..5), |fx| fx.append("{not json\n\n   \n"));
    grows_like_a_fresh_read(&lines(0..5), |fx| { fx.append("{not json\n"); fx.append(&user(9)); });
    // A line still being written, then finished, then one more.
    let fx = Fixture::new();
    fx.write(&format!("{}{{\"type\":\"user\",\"message\":{{\"role\":\"us", lines(0..5)));
    let store = fx.store();
    fx.pages(&store);
    fx.append("er\",\"content\":\"done\"}}\n");
    assert_eq!(fx.pages(&store), fx.fresh());
    fx.append(&format!("{}{{\"type\":\"us", user(7)));
    assert_eq!(fx.pages(&store), fx.fresh());
    fx.append("er\"}\n");
    assert_eq!(fx.pages(&store), fx.fresh());
}

#[test]
fn a_tool_call_withheld_before_the_append_still_withholds_its_result_after_it() {
    let call = "{\"type\":\"assistant\",\"message\":{\"role\":\"assistant\",\"content\":[{\"type\":\"tool_use\",\"id\":\"toolu_1\",\"name\":\"Read\",\"input\":{\"file_path\":\"C:/p/id_rsa\"}}]}}\n";
    let result = "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":[{\"type\":\"tool_result\",\"tool_use_id\":\"toolu_1\",\"content\":\"zzz-secret-body\"}]}}\n";
    let (fx, store) = grows_like_a_fresh_read(&format!("{}{call}", lines(0..5)), |fx| fx.append(result));
    let text = fx.pages(&store).1;
    assert!(text.contains(WITHHELD) && !text.contains("zzz-secret-body"), "{text}");
}

#[test]
fn growing_past_the_text_cap_is_limited_like_a_fresh_read() {
    let big = |n: usize| format!("{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":\"{}{n}\"}}}}\n", "hola ".repeat(200_000));
    let (fx, store) = grows_like_a_fresh_read(&(0..10).map(big).collect::<String>(), |fx| fx.append(&(10..20).map(big).collect::<String>()));
    assert_eq!(fx.pages(&store).0["state"], "limited");
}

#[test]
fn a_file_that_shrank_or_was_rewritten_is_filtered_again_from_its_start() {
    // Shorter.
    grows_like_a_fresh_read(&lines(0..20), |fx| fx.write(&lines(0..3)));
    // Replaced by a longer, different file.
    grows_like_a_fresh_read(&lines(0..20), |fx| fx.write(&lines(100..160)));
    // First line rewritten in place with the same length, then lines appended.
    grows_like_a_fresh_read(&lines(10..30), |fx| fx.write(&format!("{}{}", lines(10..30).replacen("hola 10", "hola 99", 1), lines(30..32))));
    // Same length, other content.
    grows_like_a_fresh_read(&lines(10..30), |fx| fx.write(&lines(10..30).replace("hola", "adio")));
}

#[test]
fn a_same_length_rewrite_that_keeps_a_recent_timestamp_is_filtered_again() {
    let fx = Fixture::new();
    let before = lines(10..30);
    // Far enough ahead that it stays inside the unsettled window for the whole test, even on a loaded machine.
    let stamp = SystemTime::now() + std::time::Duration::from_secs(60);
    fx.write(&before);
    fx.set_modified(stamp);
    let store = fx.store();
    fx.pages(&store);
    fx.write(&before.replace("hola", "adio"));
    fx.set_modified(stamp);
    assert_eq!(fx.pages(&store), fx.fresh());
}

#[test]
fn only_the_appended_lines_go_through_the_filter() {
    let fx = Fixture::new();
    fx.write(&lines(0..200));
    let store = fx.store();
    fx.pages(&store);
    assert!(filtered_bytes() >= lines(0..200).len() - 200, "the first read filters the whole file");
    fx.append(&user(200));
    fx.pages(&store);
    assert_eq!(filtered_bytes(), user(200).len() - 1, "after one appended line, only that line is filtered");
    // A paged read racing a writer: the cursor's prefix is still valid after the file grew.
    let first = store.read("claude", ID, None, None, 100).unwrap();
    fx.append(&user(201));
    let expected = fx.fresh().1.chars().skip(100).take(100).collect::<String>();
    filtered_bytes();
    let second = store.read("claude", ID, None, Some(first["next"].clone()), 100).unwrap();
    assert_eq!(second["content"], expected);
    assert_eq!(filtered_bytes(), user(201).len() - 1, "only the new line was filtered for the cursor page");
}

fn call_for(path: &str) -> String {
    format!("{{\"type\":\"assistant\",\"message\":{{\"role\":\"assistant\",\"content\":[{{\"type\":\"tool_use\",\"id\":\"toolu_9\",\"name\":\"Read\",\"input\":{{\"file_path\":\"{path}\"}}}}]}}}}\n")
}
fn result_of(body: &str) -> String {
    format!("{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":[{{\"type\":\"tool_result\",\"tool_use_id\":\"toolu_9\",\"content\":\"{body}\"}}]}}}}\n")
}

/// A tool call far (over 64 KiB) from both ends of the kept prefix, rewritten in place to a sensitive path with the
/// same length, must still withhold the result appended afterwards, as a fresh read does.
#[test]
fn a_tool_call_rewritten_in_the_middle_of_the_kept_prefix_still_withholds_its_result() {
    let (safe, sensitive) = (format!("C:/p/{}", "safe_x"), format!("C:/p/id_{}", "rsa"));
    assert_eq!(safe.len(), sensitive.len());
    let before = format!("{}{}{}", lines(0..3000), call_for(&safe), lines(3000..6000));
    let (fx, store) = grows_like_a_fresh_read(&before, |fx| {
        fx.write(&before.replace(&safe, &sensitive));
        fx.append(&result_of("zzz-secret-body"));
    });
    let text = fx.pages(&store).1;
    assert!(text.contains(WITHHELD) && !text.contains("zzz-secret-body"), "leaked");
}

/// Same rewrite in the first and in the last line before the resume point, and one byte in the middle of a line.
#[test]
fn a_single_byte_changed_anywhere_in_the_kept_prefix_is_filtered_again() {
    let before = lines(0..4000);
    for at in [3, before.len() / 2, before.len() - 5] {
        let mut bytes = before.clone().into_bytes();
        bytes[at] = if bytes[at] == b'x' { b'y' } else { b'x' };
        let changed = String::from_utf8(bytes).unwrap();
        grows_like_a_fresh_read(&before, |fx| { fx.write(&changed); fx.append(&user(4000)); });
    }
}

#[test]
fn own_engine_retained_sessions_are_excluded_from_list_and_read_across_claude_codex_and_agy() {
    let root = std::env::temp_dir().join(format!("native-own-{}", uuid::Uuid::new_v4()));
    let (claude_root, codex_root, agy_root) = (root.join("claude"), root.join("codex"), root.join("agy"));
    let write = |path: PathBuf, lines: &[Value]| {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
    };

    let mark = crate::assistant::INFERENCE_MARKER;
    let claude_ws = crate::assistant::provider_workspace("claude").to_string_lossy().into_owned();
    let claude_motor_dir = crate::assistant::claude_encoded_dir(&claude_ws);
    let motor_c1 = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa1";
    let motor_c2 = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa2";
    let real_c = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbb1";
    write(claude_root.join(&claude_motor_dir).join(format!("{motor_c1}.jsonl")), &[
        json!({"type":"user","entrypoint":"sdk-cli","sessionId":motor_c1,"cwd":claude_ws,"message":{"role":"user","content":"hola"}}),
    ]);
    write(claude_root.join("C--work-app").join(format!("{motor_c2}.jsonl")), &[
        json!({"type":"user","entrypoint":"sdk-cli","sessionId":motor_c2,"cwd":"C:/work/app","message":{"role":"user","content":format!("{mark}\nsummarise")}}),
    ]);
    write(claude_root.join("C--work-app").join(format!("{real_c}.jsonl")), &[
        json!({"type":"user","entrypoint":"cli","sessionId":real_c,"cwd":"C:/work/app","message":{"role":"user","content":format!("explain {mark}")}}),
    ]);

    let codex_ws = crate::assistant::provider_workspace("codex").to_string_lossy().into_owned();
    let motor_x1 = "cccccccc-cccc-4ccc-8ccc-ccccccccccc1";
    let motor_x2 = "cccccccc-cccc-4ccc-8ccc-ccccccccccc2";
    let real_x = "dddddddd-dddd-4ddd-8ddd-ddddddddddd1";
    write(codex_root.join("2026/12/13").join(format!("rollout-2026-12-13T01-00-00-{motor_x1}.jsonl")), &[
        json!({"type":"session_meta","payload":{"id":motor_x1,"cwd":codex_ws}}),
        json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"hola"}]}}),
    ]);
    write(codex_root.join("2026/12/13").join(format!("rollout-2026-12-13T01-01-00-{motor_x2}.jsonl")), &[
        json!({"type":"session_meta","payload":{"id":motor_x2,"cwd":"C:/work/app"}}),
        json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":format!("{mark}\nrules")}]}}),
    ]);
    write(codex_root.join("2026/12/13").join(format!("rollout-2026-12-13T01-02-00-{real_x}.jsonl")), &[
        json!({"type":"session_meta","payload":{"id":real_x,"cwd":"C:/work/app"}}),
        json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"fix bug"}]}}),
    ]);

    write(agy_root.join("motor-agy/.system_generated/logs/transcript.jsonl"), &[
        json!({"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":format!("<USER_REQUEST>\n{mark}\nsummarise\n</USER_REQUEST>")}),
    ]);
    write(agy_root.join("real-agy/.system_generated/logs/transcript.jsonl"), &[
        json!({"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"<USER_REQUEST>\nhello\n</USER_REQUEST>"}),
    ]);

    for store in [
        NativeTranscriptStore::new(vec![
            (NativeSource::Claude, claude_root.clone()),
            (NativeSource::Codex, codex_root.clone()),
            (NativeSource::Agy, agy_root.clone()),
        ]),
        NativeTranscriptStore::new(vec![
            (NativeSource::Claude, claude_root.clone()),
            (NativeSource::Codex, codex_root.clone()),
            (NativeSource::Agy, agy_root.clone()),
        ]).feed_scoped(),
    ] {
        let ids = |src: &str| -> Vec<String> {
            store.list(src, None, 50).unwrap()["sessions"].as_array().unwrap()
                .iter().map(|r| r["id"].as_str().unwrap().to_owned()).collect()
        };
        assert_eq!(ids("claude"), vec![real_c]);
        assert_eq!(ids("codex"), vec![real_x]);
        assert_eq!(ids("agy"), vec!["real-agy"]);

        assert!(store.read("claude", motor_c1, None, None, 1000).is_err());
        assert!(store.read("claude", motor_c2, None, None, 1000).is_err());
        assert!(store.read("claude", real_c, None, None, 1000).is_ok());

        assert!(store.read("codex", motor_x1, None, None, 1000).is_err());
        assert!(store.read("codex", motor_x2, None, None, 1000).is_err());
        assert!(store.read("codex", real_x, None, None, 1000).is_ok());

        assert!(store.read("agy", "motor-agy", None, None, 1000).is_err());
        assert!(store.read("agy", "real-agy", None, None, 1000).is_ok());
    }
    let _ = fs::remove_dir_all(&root);
}
