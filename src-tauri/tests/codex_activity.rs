use agent_radar_lib::{codex_watcher::CodexWatcher, model::{Agent, AgentEvent, Kind}};
use std::{io::Write, path::PathBuf, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("radar-codex-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("2026/11/03")).unwrap();
        Self(root)
    }
    fn path(&self, name: &str) -> PathBuf { self.0.join("2026/11/03").join(name) }
}
impl Drop for Fixture { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
fn append(path: &std::path::Path, text: &str) {
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
    f.write_all(text.as_bytes()).unwrap();
}
const META: &str = "{\"timestamp\":\"2026-11-03T11:00:00Z\",\"type\":\"session_meta\",\"payload\":{\"id\":\"native-session\",\"cwd\":\"C:\\\\work\\\\any-project\",\"base_instructions\":\"PRIVATE\"}}\n";
const CONTEXT: &str = "{\"type\":\"turn_context\",\"payload\":{\"model\":\"gpt-6.1-sol\",\"effort\":\"medium\"}}\n";
const USER: &str = "{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":[{\"type\":\"input_text\",\"text\":\"synthetic prompt\"}]}}\n";
const REPLY: &str = "{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"synthetic reply\"}]}}\n";
const END: &str = "{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_complete\"}}\n";
fn watcher(root: &Fixture) -> (Arc<CodexWatcher>, Arc<Mutex<Vec<AgentEvent>>>) {
    let seen = Arc::new(Mutex::new(Vec::new())); let copy = seen.clone();
    (CodexWatcher::new(Arc::new(move |e| copy.lock().unwrap().push(e)), Arc::new(AtomicBool::new(true)), vec![root.0.clone()]), seen)
}

#[test]
fn capture_flag_is_checked_before_each_event() {
    let root = Fixture::new();
    let capture = Arc::new(AtomicBool::new(true));
    let toggle = capture.clone();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let copy = seen.clone();
    let w = CodexWatcher::new(Arc::new(move |e: AgentEvent| {
        if e.kind == Kind::SessionStart { toggle.store(false, Ordering::Relaxed); }
        copy.lock().unwrap().push(e);
    }), capture.clone(), vec![root.0.clone()]);
    append(&root.path("rollout-private.jsonl"), &format!("{META}{USER}{REPLY}{END}"));
    w.scan(); w.follow_once();
    let events = seen.lock().unwrap();
    assert_eq!(events.iter().map(|e| e.kind).collect::<Vec<_>>(), [Kind::SessionStart, Kind::Prompt, Kind::ModelCall, Kind::Message, Kind::TurnEnd]);
    assert!(events.iter().all(|e| e.text.is_none()));
}

#[test]
fn rollout_discovered_after_initial_inventory_starts_at_beginning() {
    let root = Fixture::new();
    let old_path = root.0.join("waiting.jsonl");
    append(&old_path, &format!("{META}{USER}"));
    let (w, seen) = watcher(&root);
    std::fs::rename(&old_path, root.path("rollout-arrived.jsonl")).unwrap();
    w.scan(); w.follow_once();
    assert_eq!(seen.lock().unwrap().iter().map(|e| e.kind).collect::<Vec<_>>(), [Kind::SessionStart, Kind::Prompt, Kind::ModelCall]);
}

#[test]
fn native_codex_started_in_any_project_reaches_the_event_sink_once() {
    let root = Fixture::new(); let (w, seen) = watcher(&root);
    let path = root.path("rollout-new.jsonl");
    append(&path, &format!("{META}{CONTEXT}{USER}{REPLY}{END}"));
    w.scan(); w.follow_once(); w.scan(); w.follow_once();
    let events = seen.lock().unwrap();
    assert_eq!(events.iter().map(|e| e.kind).collect::<Vec<_>>(), [Kind::SessionStart, Kind::Prompt, Kind::ModelCall, Kind::Message, Kind::TurnEnd]);
    assert!(events.iter().all(|e| e.agent == Agent::Codex && e.session_id == "native-session" && e.source.is_none()));
    assert!(events.iter().all(|e| e.project.as_deref() == Some(r"C:\work\any-project")));
    assert_eq!(events[1].text.as_deref(), Some("synthetic prompt"));
    assert_eq!(events[2].model.as_deref(), Some("gpt-6.1-sol"));
    assert_eq!(events[2].effort.as_deref(), Some("medium"));
    assert_eq!(events[3].text.as_deref(), Some("synthetic reply"));
    assert!(!serde_json::to_string(&*events).unwrap().contains("PRIVATE"));
}

#[test]
fn missing_root_is_rescanned_when_it_appears() {
    let root = Fixture::new();
    let missing = root.0.join("later");
    let seen = Arc::new(Mutex::new(Vec::new())); let copy = seen.clone();
    let w = CodexWatcher::new(Arc::new(move |e| copy.lock().unwrap().push(e)), Arc::new(AtomicBool::new(true)), vec![missing.clone()]);
    w.scan(); w.follow_once();
    assert!(seen.lock().unwrap().is_empty());
    std::fs::create_dir_all(&missing).unwrap();
    append(&missing.join("rollout-later.jsonl"), META);
    w.scan(); w.follow_once();
    assert_eq!(seen.lock().unwrap().iter().map(|e| e.kind).collect::<Vec<_>>(), [Kind::SessionStart]);
}

#[cfg(unix)]
#[test]
fn symlinked_roots_and_directories_are_not_followed() {
    use std::os::unix::fs::symlink;
    let root = Fixture::new(); let outside = Fixture::new();
    let link = root.0.join("linked");
    symlink(&outside.0, &link).unwrap();
    let seen = Arc::new(Mutex::new(Vec::new())); let copy = seen.clone();
    let w = CodexWatcher::new(Arc::new(move |e| copy.lock().unwrap().push(e)), Arc::new(AtomicBool::new(true)), vec![root.0.clone(), link]);
    append(&outside.path("rollout-outside.jsonl"), META);
    w.scan(); w.follow_once();
    assert!(seen.lock().unwrap().is_empty());
}

#[test]
fn metadata_announces_a_new_session_before_any_prompt_and_ignores_duplicate_events() {
    let root = Fixture::new(); let (w, seen) = watcher(&root);
    let path = root.path("rollout-meta.jsonl");
    append(&path, META); w.scan(); w.follow_once();
    assert_eq!(seen.lock().unwrap().iter().map(|e| e.kind).collect::<Vec<_>>(), [Kind::SessionStart]);
    append(&path, &format!("{CONTEXT}{USER}{{\"type\":\"event_msg\",\"payload\":{{\"type\":\"user_message\",\"message\":\"duplicate PRIVATE\"}}}}\n{{\"type\":\"response_item\",\"payload\":{{\"type\":\"reasoning\",\"content\":\"PRIVATE\"}}}}\n{{\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"<environment_context>PRIVATE</environment_context>\"}}]}}}}\n{REPLY}{END}"));
    w.follow_once(); w.follow_once();
    let events = seen.lock().unwrap();
    assert_eq!(events.iter().map(|e| e.kind).collect::<Vec<_>>(), [Kind::SessionStart, Kind::Prompt, Kind::ModelCall, Kind::Message, Kind::TurnEnd]);
    assert!(!serde_json::to_string(&*events).unwrap().contains("PRIVATE"));
}

#[test]
fn existing_rollouts_seed_metadata_but_only_new_complete_lines_are_emitted() {
    let root = Fixture::new(); let path = root.path("rollout-existing.jsonl");
    append(&path, &format!("{META}{CONTEXT}{USER}{REPLY}{END}"));
    let (w, seen) = watcher(&root); w.follow_once();
    assert!(seen.lock().unwrap().is_empty());
    append(&path, USER.trim_end()); w.follow_once();
    assert!(seen.lock().unwrap().is_empty());
    append(&path, "\n"); w.follow_once(); w.follow_once();
    let events = seen.lock().unwrap();
    assert_eq!(events.iter().map(|e| e.kind).collect::<Vec<_>>(), [Kind::SessionStart, Kind::Prompt, Kind::ModelCall]);
    assert!(events.iter().all(|e| e.session_id == "native-session" && e.model.as_deref() == Some("gpt-6.1-sol")));
}

#[test]
fn malformed_private_and_compressed_records_do_not_create_activity() {
    let root = Fixture::new(); let (w, seen) = watcher(&root);
    append(&root.path("rollout-archive.jsonl.zst"), "not a live transcript");
    let path = root.path("rollout-private.jsonl");
    append(&path, "not json\n{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"developer\",\"content\":[{\"text\":\"PRIVATE\"}]}}\n");
    w.scan(); w.follow_once(); assert!(seen.lock().unwrap().is_empty());
    // Establish metadata, then truncate. Old replacement content must not become live activity.
    append(&path, &format!("{META}{CONTEXT}{USER}")); w.follow_once(); seen.lock().unwrap().clear();
    std::fs::write(&path, format!("{META}{USER}")).unwrap(); w.follow_once();
    assert!(seen.lock().unwrap().is_empty());
    append(&path, USER); w.follow_once();
    assert_eq!(seen.lock().unwrap().iter().map(|e| e.kind).collect::<Vec<_>>(), [Kind::Prompt, Kind::ModelCall]);
    w.stop(); w.spawn().join().unwrap();
}
