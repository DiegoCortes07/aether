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
fn native_tools_and_aborted_turn_are_visible_without_reasoning() {
    let root = Fixture::new(); let (w, seen) = watcher(&root);
    let path = root.path("rollout-tools.jsonl");
    append(&path, &format!("{META}{}", concat!(
        "{\"type\":\"response_item\",\"payload\":{\"type\":\"custom_tool_call\",\"name\":\"exec\",\"call_id\":\"call-1\",\"input\":\"echo synthetic\"}}\n",
        "{\"type\":\"response_item\",\"payload\":{\"type\":\"custom_tool_call_output\",\"call_id\":\"call-1\",\"output\":[{\"type\":\"text\",\"text\":\"synthetic result\"},{\"type\":\"image\",\"image_url\":\"not exposed\"}]}}\n",
        "{\"type\":\"response_item\",\"payload\":{\"type\":\"function_call\",\"name\":\"apply_patch\",\"call_id\":\"call-2\",\"arguments\":\"*** Begin Patch\\n*** Update File: example.txt\\n@@\\n-old\\n+new\\n*** End Patch\"}}\n",
        "{\"type\":\"response_item\",\"payload\":{\"type\":\"function_call_output\",\"call_id\":\"call-2\",\"output\":\"done\"}}\n",
        "{\"type\":\"event_msg\",\"payload\":{\"type\":\"turn_aborted\",\"reason\":\"interrupted\"}}\n",
        "{\"type\":\"response_item\",\"payload\":{\"type\":\"reasoning\",\"text\":\"PRIVATE REASONING\"}}\n"
    )));
    w.scan(); w.follow_once(); w.follow_once();
    let events = seen.lock().unwrap();
    assert_eq!(events.iter().map(|e| e.kind).collect::<Vec<_>>(), [Kind::SessionStart, Kind::ToolStart, Kind::ToolEnd, Kind::ToolStart, Kind::ToolEnd, Kind::TurnEnd]);
    assert_eq!(events[1].tool.as_deref(), Some("exec"));
    assert_eq!(events[1].call_id.as_deref(), Some("call-1"));
    assert_eq!(events[1].text.as_deref(), Some("echo synthetic"));
    assert_eq!(events[2].call_id.as_deref(), Some("call-1"));
    assert_eq!(events[2].text.as_deref(), Some("synthetic result"));
    assert_eq!(events[3].detail.as_deref(), Some("example.txt"));
    assert_eq!(events[4].call_id.as_deref(), Some("call-2"));
    assert_eq!(events[4].text.as_deref(), Some("done"));
    assert_eq!(events[5].detail.as_deref(), Some("turn aborted"));
    assert!(!serde_json::to_string(&*events).unwrap().contains("PRIVATE REASONING"));
}

#[test]
fn native_input_text_results_are_retained_with_a_character_bound() {
    let root = Fixture::new(); let (w, seen) = watcher(&root);
    let path = root.path("rollout-native-output.jsonl");
    let call = serde_json::json!({"type":"response_item","payload":{"type":"custom_tool_call","name":"exec","call_id":"native-call","input":"synthetic command"}});
    let output = serde_json::json!({"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"native-call","output":[{"type":"input_text","text":"synthetic header"},{"type":"input_image","image_url":"OMITTED_IMAGE"},{"type":"input_text","text":"漢".repeat(4200)}]}});
    append(&path, &format!("{META}{call}\n{output}\n"));
    let before = std::fs::read(&path).unwrap();
    w.scan(); w.follow_once(); w.follow_once();
    let events = seen.lock().unwrap();
    assert_eq!(events.len(), 3);
    let result = &events[2];
    assert_eq!(result.kind, Kind::ToolEnd);
    assert_eq!(result.tool.as_deref(), Some("exec"));
    assert_eq!(result.call_id.as_deref(), Some("native-call"));
    assert!(result.text.as_ref().is_some_and(|s| s.starts_with("synthetic header\n漢") && s.chars().count() == 4000));
    assert!(!serde_json::to_string(&*events).unwrap().contains("OMITTED_IMAGE"));
    assert!(std::fs::read(path).unwrap() == before);
}

#[test]
fn queued_tool_payloads_respect_capture_changes_without_executing_paths() {
    let root = Fixture::new();
    let path = root.path("rollout-toggle.jsonl");
    let target = root.0.join("must-not-be-created.txt");
    let input = format!("*** Begin Patch\n*** Add File: {}\n+NO_EXECUTION\n*** End Patch", target.display());
    let call = |id: &str| serde_json::json!({"type":"response_item","payload":{"type":"custom_tool_call","name":"apply_patch","call_id":id,"input":input}});
    let output = |id: &str| serde_json::json!({"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":id,"output":[{"type":"text","text":"head"},{"type":"input_image","text":"HIDDEN_IMAGE"},{"type":"input_text","text":"漢".repeat(4100)}]}});
    append(&path, &format!("{META}{}\n{}\n", call("old"), output("old")));
    let capture = Arc::new(AtomicBool::new(true)); let toggle = capture.clone();
    let seen = Arc::new(Mutex::new(Vec::new())); let copy = seen.clone();
    let w = CodexWatcher::new(Arc::new(move |e: AgentEvent| {
        if e.kind == Kind::SessionStart { toggle.store(false, Ordering::Relaxed); }
        copy.lock().unwrap().push(e);
    }), capture.clone(), vec![root.0.clone()]);
    w.follow_once(); assert!(seen.lock().unwrap().is_empty());
    append(&path, &format!("{}\n{}\n{{\"type\":\"response_item\",\"payload\":{{\"type\":\"reasoning\",\"text\":\"HIDDEN_REASONING\"}}}}\n", call("off"), output("off")));
    let before = std::fs::read(&path).unwrap();
    w.follow_once(); w.follow_once();
    {
        let events = seen.lock().unwrap();
        assert_eq!(events.len(), 3);
        assert!(events.iter().all(|e| e.text.is_none() && e.detail.is_none()));
    }
    assert!(std::fs::read(&path).unwrap() == before);
    capture.store(true, Ordering::Relaxed);
    append(&path, &format!("{}\n{}\n", call("on"), output("on")));
    let before = std::fs::read(&path).unwrap();
    w.follow_once(); w.follow_once();
    let events = seen.lock().unwrap();
    assert_eq!(events.len(), 5);
    assert_eq!(events[3].text.as_deref(), Some(input.as_str()));
    assert_eq!(events[3].detail.as_deref(), target.to_str());
    assert!(events[4].text.as_ref().is_some_and(|s| s.starts_with("head\n漢") && s.chars().count() == 4000));
    let json = serde_json::to_string(&*events).unwrap();
    for hidden in ["HIDDEN_REASONING", "HIDDEN_IMAGE", "\"old\""] { assert!(!json.contains(hidden)); }
    assert!(!target.exists());
    assert!(std::fs::read(path).unwrap() == before);
}

#[test]
fn tool_payloads_obey_capture_gate() {
    let root = Fixture::new();
    let seen = Arc::new(Mutex::new(Vec::new())); let copy = seen.clone();
    let w = CodexWatcher::new(Arc::new(move |e| copy.lock().unwrap().push(e)), Arc::new(AtomicBool::new(false)), vec![root.0.clone()]);
    append(&root.path("rollout-tools.jsonl"), &format!("{META}{}", concat!(
        "{\"type\":\"response_item\",\"payload\":{\"type\":\"custom_tool_call\",\"name\":\"apply_patch\",\"call_id\":\"call-3\",\"input\":\"*** Begin Patch\\n*** Add File: secret-path.txt\\n+secret-input\\n*** End Patch\"}}\n",
        "{\"type\":\"response_item\",\"payload\":{\"type\":\"custom_tool_call_output\",\"call_id\":\"call-3\",\"output\":[{\"type\":\"text\",\"text\":\"secret-result\"}]}}\n"
    )));
    w.scan(); w.follow_once();
    let events = seen.lock().unwrap();
    assert_eq!(events.iter().map(|e| e.kind).collect::<Vec<_>>(), [Kind::SessionStart, Kind::ToolStart, Kind::ToolEnd]);
    let serialized = serde_json::to_string(&*events).unwrap();
    for private in ["secret-path", "secret-input", "secret-result"] { assert!(!serialized.contains(private)); }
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

fn meta_with(id: &str, extra: serde_json::Value) -> String {
    let mut payload = serde_json::json!({"id": id, "cwd": "project-dir", "session_id": "root-thread"});
    for (k, v) in extra.as_object().unwrap() { payload[k] = v.clone(); }
    format!("{}\n", serde_json::json!({"timestamp": "2026-11-03T11:00:00Z", "type": "session_meta", "payload": payload}))
}
fn spawn_source(parent: &str) -> serde_json::Value {
    serde_json::json!({"subagent": {"thread_spawn": {"parent_thread_id": parent, "depth": 1, "agent_path": "/root/worker", "agent_nickname": "Kant"}}})
}
fn parents_of(meta: String, name: &str) -> Vec<Option<String>> {
    let root = Fixture::new(); let (w, seen) = watcher(&root);
    append(&root.path(name), &format!("{meta}{CONTEXT}{USER}"));
    w.scan(); w.follow_once(); w.follow_once();
    let events = seen.lock().unwrap();
    assert_eq!(events[0].kind, Kind::SessionStart);
    events.iter().map(|e| e.parent_session_id.clone()).collect()
}

#[test]
fn a_spawned_subagent_links_every_event_to_its_direct_parent() {
    let meta = meta_with("child", serde_json::json!({"parent_thread_id": "direct-parent", "source": spawn_source("direct-parent"), "thread_source": "subagent"}));
    let parents = parents_of(meta, "rollout-child.jsonl");
    assert!(parents.len() >= 3);
    assert!(parents.iter().all(|p| p.as_deref() == Some("direct-parent")));
}

#[test]
fn a_nested_subagent_links_to_its_direct_parent_not_the_root_thread() {
    let meta = meta_with("grandchild", serde_json::json!({"source": spawn_source("middle"), "parent_thread_id": "middle"}));
    assert!(parents_of(meta, "rollout-nested.jsonl").iter().all(|p| p.as_deref() == Some("middle")));
}

#[test]
fn the_top_level_parent_thread_id_is_used_when_the_spawn_source_is_absent() {
    let meta = meta_with("child", serde_json::json!({"parent_thread_id": "top-parent"}));
    assert!(parents_of(meta, "rollout-top.jsonl").iter().all(|p| p.as_deref() == Some("top-parent")));
}

#[test]
fn roots_forks_and_unusable_parent_values_stay_unlinked() {
    for (name, extra) in [
        ("root", serde_json::json!({})),
        ("fork", serde_json::json!({"forked_from_id": "origin"})),
        ("empty", serde_json::json!({"parent_thread_id": "", "source": spawn_source("")})),
        ("number", serde_json::json!({"parent_thread_id": 7, "source": {"subagent": {"thread_spawn": {"parent_thread_id": ["x"]}}}})),
    ] {
        let parents = parents_of(meta_with(name, extra), &format!("rollout-{name}.jsonl"));
        assert!(parents.iter().all(Option::is_none), "{name}");
    }
}

#[test]
fn a_subagent_already_running_at_startup_is_linked_on_its_first_emitted_event() {
    let root = Fixture::new(); let path = root.path("rollout-running.jsonl");
    append(&path, &format!("{}{CONTEXT}", meta_with("child", serde_json::json!({"source": spawn_source("direct-parent")}))));
    let (w, seen) = watcher(&root); w.follow_once();
    append(&path, USER); w.follow_once(); w.follow_once();
    let events = seen.lock().unwrap();
    assert!(!events.is_empty());
    assert!(events.iter().all(|e| e.parent_session_id.as_deref() == Some("direct-parent")));
}
