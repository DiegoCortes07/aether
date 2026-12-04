use super::*;
use serde_json::json;
use std::sync::atomic::Ordering;

fn setup() -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("pi-incremental-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&root).unwrap();
    let path = root.join("session.jsonl");
    (root, path)
}
fn transcript(id: &str, count: usize) -> String {
    let mut text = format!("{}\n", json!({"type":"session","id":id}));
    for n in 0..count {
        text.push_str(&format!("{}\n", json!({"type":"message","id":format!("m-{n}"),
            "message":{"role":"assistant","content":[{"type":"text","text":"á🦀payload".repeat(20)}]}})));
    }
    text
}
fn collect(store: &TranscriptStore, feed: bool) -> String {
    let mut cursor = None;
    let mut text = String::new();
    for _ in 0..10_000 {
        let page = if feed { store.read_feed("test", cursor, 128) } else { store.read("test", cursor, 128) }.unwrap();
        text.push_str(&page.content);
        if page.eof { assert!(page.next.is_none()); return text; }
        cursor = page.next;
        assert!(cursor.is_some());
    }
    panic!("reader did not finish");
}

#[test]
fn feed_incremental_preserves_output_without_reparsing_the_prefix() {
    let (root, path) = setup();
    fs::write(&path, transcript("test", 80)).unwrap();
    let store = TranscriptStore::new(vec![root.clone()]);
    let actual = collect(&store, true);
    let parsed = store.parsed_records.load(Ordering::Relaxed);
    assert!(parsed <= 82, "80 records must not be reparsed on each page: {parsed}");
    assert_eq!(actual, collect(&store, false));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn feed_incremental_cold_cursor_append_and_same_length_rewrite() {
    let (root, path) = setup();
    let original = transcript("test", 4);
    fs::write(&path, &original).unwrap();
    let store = TranscriptStore::new(vec![root.clone()]);
    let cursor = store.read_feed("test", None, 128).unwrap().next.unwrap();
    let cold = TranscriptStore::new(vec![root.clone()]);
    let expected = store.read("test", Some(cursor.clone()), 128).unwrap();
    assert_eq!(cold.read_feed("test", Some(cursor.clone()), 128).unwrap().content, expected.content);
    let appended = format!("{original}{}\n", json!({"type":"message","message":{"role":"user","content":"appended"}}));
    fs::write(&path, &appended).unwrap();
    assert_eq!(store.read_feed("test", Some(cursor.clone()), 128).unwrap().content, expected.content);
    fs::write(&path, appended.replacen("payload", "changed", 1)).unwrap();
    assert_eq!(store.read_feed("test", Some(cursor), 128).unwrap_err(), "invalid or stale cursor");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn feed_incremental_eviction_rebuilds_and_revalidates_source_identity() {
    let (root, path) = setup();
    let original = transcript("test", 4);
    fs::write(&path, &original).unwrap();
    let store = TranscriptStore::new(vec![root.clone()]);
    let cursor = store.read_feed("test", None, 128).unwrap().next.unwrap();
    let expected = store.read("test", Some(cursor.clone()), 128).unwrap().content;
    for n in 0..10 {
        let id = format!("other-{n}");
        fs::write(root.join(format!("{id}.jsonl")), transcript(&id, 2)).unwrap();
        assert!(store.read_feed(&id, None, 128).unwrap().next.is_some());
    }
    let before = store.parsed_records.load(Ordering::Relaxed);
    assert_eq!(store.read_feed("test", Some(cursor.clone()), 128).unwrap().content, expected);
    assert!(store.parsed_records.load(Ordering::Relaxed) > before, "eviction reconstructs safely");
    let duplicate = root.join("duplicate.jsonl");
    fs::write(&duplicate, &original).unwrap();
    assert_eq!(store.read_feed("test", Some(cursor.clone()), 128).unwrap_err(), "duplicate session id");
    fs::remove_file(duplicate).unwrap();
    fs::write(&path, format!("{}\n", json!({"type":"session","id":"test"}))).unwrap();
    assert_eq!(store.read_feed("test", Some(cursor.clone()), 128).unwrap_err(), "invalid or stale cursor");
    assert!(store.read_feed("../test", Some(cursor), 128).is_err());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn feed_incremental_preserves_sensitive_result_withholding_and_incomplete_tail() {
    let (root, path) = setup();
    let text = [
        json!({"type":"session","id":"test"}),
        json!({"type":"message","message":{"role":"assistant","content":[{"type":"toolCall","id":"sensitive-call","name":"read","arguments":{"path":".env"}}]}}),
        json!({"type":"message","message":{"role":"toolResult","toolCallId":"sensitive-call","content":[{"type":"text","text":"private-value-never-retained"}]}}),
    ].iter().map(|v| format!("{v}\n")).collect::<String>();
    fs::write(&path, format!("{text}{{\"type\":" )).unwrap();
    let store = TranscriptStore::new(vec![root.clone()]);
    let output = collect(&store, true);
    assert!(output.contains("sensitive tool result withheld"));
    assert!(!output.contains("private-value-never-retained"));
    assert_eq!(output, collect(&store, false));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn feed_compacts_system_and_developer_records_identically_to_the_public_reader() {
    for role in ["system", "developer"] {
        let (root, path) = setup();
        let sections: serde_json::Map<String, Value> = (0..30).map(|n| (format!("s{n}"), Value::String("s".repeat(4000)))).collect();
        let mut text = format!("{}\n", json!({"type":"session","id":"test"}));
        text.push_str(&format!("{}\n", json!({"type":"message","id":"sys","message":{"role":role,"content":"","sections":sections}})));
        text.push_str(&format!("{}\n", json!({"type":"message","id":"u","message":{"role":"user","content":"hello"}})));
        fs::write(&path, text).unwrap();
        let store = TranscriptStore::new(vec![root.clone()]);
        let feed = store.read_feed("test", None, 4000).unwrap();
        assert!(feed.eof, "{role}: the stream fits one page");
        assert!(feed.content.lines().next().unwrap().len() < 256);
        assert!(feed.content.contains("[system prompt omitted]") && feed.content.contains("hello"));
        assert_eq!(feed.content, store.read("test", None, 4000).unwrap().content);
        fs::remove_dir_all(root).unwrap();
    }
}

/// Writes a session whose header names `cwd` and sets its modification time to `stamp` (NTFS can give two quick
/// writes the same time, so the tests set it themselves).
fn write_session(path: &Path, cwd: &str, stamp: std::time::SystemTime) {
    fs::write(path, format!("{}\n{}", json!({"type":"session","id":"test","cwd":cwd}), transcript("x", 3).split_once('\n').unwrap().1)).unwrap();
    fs::File::options().write(true).open(path).unwrap().set_modified(stamp).unwrap();
}
fn cwds(store: &TranscriptStore) -> Vec<Option<String>> { store.list().unwrap().into_iter().map(|s| s.cwd).collect() }
/// Makes a feed-scoped store's last walk look old, so the next call walks the tree again.
fn age_walk(store: &TranscriptStore) {
    if let Some(cache) = &store.feed { feed::lock(cache).age_walk(); }
}

/// odd/tasks/observer-idle-load.md S2-S3: the feed's own store keeps a header while its file keeps its length and
/// modification time, even across walks, and reads it again once the modification time changes.
#[test]
fn a_feed_scoped_store_keeps_an_unchanged_header_and_reads_a_changed_one_again() {
    let (root, path) = setup();
    let stamp = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    write_session(&path, "C:/aaaa", stamp);
    let store = TranscriptStore::new(vec![root.clone()]).feed_scoped();
    assert_eq!(cwds(&store), [Some("C:/aaaa".to_owned())]);
    // Same length and modification time, different bytes: the kept header still answers after a new walk.
    write_session(&path, "C:/bbbb", stamp);
    age_walk(&store);
    assert_eq!(cwds(&store), [Some("C:/aaaa".to_owned())], "an unchanged file's header comes from the cache");
    assert_eq!(store.read_feed("test", None, 4000).unwrap().content, store.read("test", None, 4000).unwrap().content);
    // A new modification time: the header is read again.
    write_session(&path, "C:/bbbb", stamp + std::time::Duration::from_secs(1));
    age_walk(&store);
    assert_eq!(cwds(&store), [Some("C:/bbbb".to_owned())]);
    fs::remove_dir_all(root).unwrap();
}

/// odd/tasks/observer-idle-load.md S2-S3: a plain store (Aether's own reads, the history CLI) never answers from a
/// cache: the same rewrite is listed at once.
#[test]
fn a_plain_store_lists_a_rewritten_header_at_once() {
    let (root, path) = setup();
    let stamp = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    write_session(&path, "C:/aaaa", stamp);
    let store = TranscriptStore::new(vec![root.clone()]);
    assert_eq!(cwds(&store), [Some("C:/aaaa".to_owned())]);
    write_session(&path, "C:/bbbb", stamp);
    assert_eq!(cwds(&store), [Some("C:/bbbb".to_owned())]);
    fs::write(root.join("other.jsonl"), transcript("other", 1)).unwrap();
    assert_eq!(store.list().unwrap().len(), 2, "a new session is listed at once");
    fs::remove_dir_all(root).unwrap();
}

/// odd/tasks/observer-idle-load.md S2-S3: a feed-scoped store reuses one walk for a few seconds. A session written
/// after it is still read at once and listed once the walk is old; a walked file that is gone or replaced by another
/// session is not opened from the walk.
#[test]
fn a_feed_scoped_store_reuses_a_recent_walk_and_still_finds_new_and_moved_sessions() {
    let (root, path) = setup();
    fs::write(&path, transcript("test", 2)).unwrap();
    let store = TranscriptStore::new(vec![root.clone()]).feed_scoped();
    let ids = |store: &TranscriptStore| { let mut ids: Vec<_> = store.list().unwrap().into_iter().map(|s| s.id).collect(); ids.sort(); ids };
    assert_eq!(ids(&store), ["test"]);
    fs::write(root.join("new.jsonl"), transcript("new", 2)).unwrap();
    assert_eq!(ids(&store), ["test"], "a recent walk answers the listing");
    assert!(store.read_feed("new", None, 4000).unwrap().content.contains("m-1"), "a session the walk has not seen is read at once");
    age_walk(&store);
    assert_eq!(ids(&store), ["new", "test"], "an old walk is done again");
    // The walked file of `test` now holds another session: `test` is looked up again and is not found.
    fs::write(&path, transcript("elsewhere", 2)).unwrap();
    assert_eq!(store.read_feed("test", None, 4000).unwrap_err(), "session not found");
    fs::remove_file(&path).unwrap();
    assert_eq!(store.read_feed("test", None, 4000).unwrap_err(), "session not found");
    // A second file with the same id, once the walk is old: the full lookup reports it, as a plain store does.
    fs::write(root.join("copy.jsonl"), transcript("new", 2)).unwrap();
    age_walk(&store);
    assert_eq!(store.read_feed("new", None, 4000).unwrap_err(), "duplicate session id");
    fs::remove_dir_all(root).unwrap();
}
