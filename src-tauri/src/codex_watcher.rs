//! Passive, bounded follower for native Codex rollout JSONL files.
use crate::{collector::{now_ms, Sink}, linefeed::Cursor, model::{Agent, AgentEvent, Kind}, timeutil::parse_iso_ms};
use serde_json::Value;
use std::{collections::HashMap, path::{Path, PathBuf}, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}, time::Duration};

const MAX_ENTRIES: usize = 8192;
const MAX_FILES: usize = 512;
const MAX_DEPTH: usize = 4;
const MAX_LINE: usize = 1024 * 1024;

pub fn default_roots() -> Vec<PathBuf> {
    if let Some(dir) = std::env::var_os("AGENT_RADAR_CODEX_DIR").filter(|v| !v.is_empty()) {
        return vec![PathBuf::from(dir)];
    }
    if let Some(home) = std::env::var_os("CODEX_HOME").filter(|v| !v.is_empty()) {
        return vec![PathBuf::from(home).join("sessions")];
    }
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))
        .filter(|v| !v.is_empty()).map(|home| vec![PathBuf::from(home).join(".codex/sessions")])
        .unwrap_or_default()
}

// Check every ancestor, including the configured root's parents. Never open a path from a payload.
fn no_links(path: &Path) -> bool {
    path.ancestors().filter(|p| !p.as_os_str().is_empty()).all(|p| {
        std::fs::symlink_metadata(p).is_ok_and(|m| !m.file_type().is_symlink())
    })
}

// A subagent names its direct parent thread. A fork (`forked_from_id`) and the root `session_id` never count.
fn spawn_parent(payload: &Value) -> Option<String> {
    let text = |v: Option<&Value>| v.and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned);
    text(payload.pointer("/source/subagent/thread_spawn/parent_thread_id")).or_else(|| text(payload.get("parent_thread_id")))
}

#[derive(Default)]
struct Session {
    id: Option<String>,
    project: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    parent: Option<String>,
    announced: bool,
    tools: HashMap<String, String>,
}
impl Session {
    fn event(&self, kind: Kind, ts: u64, text: Option<String>) -> Option<AgentEvent> {
        let mut event = AgentEvent::new(Agent::Codex, self.id.as_ref()?.clone(), ts, kind);
        event.project = self.project.clone();
        event.model = self.model.clone();
        event.effort = self.effort.clone();
        event.parent_session_id = self.parent.clone();
        event.text = text;
        Some(event)
    }
    fn parse(&mut self, line: &str, live: bool) -> Vec<AgentEvent> {
        if line.len() > MAX_LINE { return Vec::new(); }
        let Ok(record) = serde_json::from_str::<Value>(line) else { return Vec::new(); };
        let Some(payload) = record.get("payload") else { return Vec::new(); };
        let field = |name: &str| payload.get(name).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned);
        let ts = record.get("timestamp").and_then(Value::as_str).and_then(parse_iso_ms).unwrap_or_else(now_ms);
        let mut events = Vec::new();
        match record.get("type").and_then(Value::as_str) {
            Some("session_meta") => {
                if let Some(id) = field("id") {
                    self.id = Some(id);
                    self.project = field("cwd");
                    self.parent = spawn_parent(payload);
                    if live { self.announce(ts, &mut events); }
                }
            }
            Some("turn_context") => {
                self.model = field("model");
                self.effort = field("effort");
            }
            Some("response_item") if live && payload.get("type").and_then(Value::as_str) == Some("message") => {
                let role = payload.get("role").and_then(Value::as_str);
                let (kind, content_type) = match role {
                    Some("user") => (Kind::Prompt, "input_text"),
                    Some("assistant") => (Kind::Message, "output_text"),
                    _ => return events,
                };
                let Some(parts) = payload.get("content").and_then(Value::as_array) else { return events; };
                let text = parts.iter().filter(|part| part.get("type").and_then(Value::as_str) == Some(content_type))
                    .filter_map(|part| part.get("text").and_then(Value::as_str))
                    .collect::<Vec<_>>().join("\n");
                // Codex may serialize injected context as a user message. Do not forward it
                // as a prompt, even when a record also contains ordinary text.
                let context = ["<environment_context>", "<user_context>", "<user_instructions>", "<permissions instructions>", "<system_reminder>"];
                if text.is_empty() || self.id.is_none() || (kind == Kind::Prompt && context.iter().any(|tag| text.contains(tag))) { return events; }
                self.announce(ts, &mut events);
                if let Some(event) = self.event(kind, ts, Some(text)) { events.push(event); }
                if kind == Kind::Prompt {
                    if let Some(event) = self.event(Kind::ModelCall, ts, None) { events.push(event); }
                }
            }
            Some("response_item") if live => {
                let typ = payload.get("type").and_then(Value::as_str).unwrap_or("");
                let start = matches!(typ, "custom_tool_call" | "function_call");
                let end = matches!(typ, "custom_tool_call_output" | "function_call_output");
                if !start && !end { return events; }
                let Some(call_id) = field("call_id") else { return events; };
                if self.id.is_none() { return events; }
                self.announce(ts, &mut events);
                let mut event = self.event(if start { Kind::ToolStart } else { Kind::ToolEnd }, ts, None).unwrap();
                event.call_id = Some(call_id.clone());
                if start {
                    event.tool = field("name");
                    if let Some(name) = &event.tool {
                        if self.tools.len() < 512 { self.tools.insert(call_id, name.clone()); }
                    }
                    let input = field(if typ == "function_call" { "arguments" } else { "input" });
                    if event.tool.as_deref() == Some("apply_patch") {
                        event.detail = input.as_deref().and_then(patch_path);
                    }
                    event.text = input.map(|s| bounded(&s));
                } else {
                    event.tool = self.tools.remove(&call_id);
                    event.text = payload.get("output").and_then(output_text).map(|s| bounded(&s));
                }
                events.push(event);
            }
            Some("event_msg") if live && payload.get("type").and_then(Value::as_str) == Some("turn_aborted") => {
                if self.id.is_some() {
                    self.announce(ts, &mut events);
                    if let Some(mut event) = self.event(Kind::TurnEnd, ts, None) {
                        event.detail = Some("turn aborted".into());
                        events.push(event);
                    }
                }
            }
            Some("event_msg") if live && payload.get("type").and_then(Value::as_str) == Some("task_complete") => {
                if self.id.is_some() {
                    self.announce(ts, &mut events);
                    if let Some(event) = self.event(Kind::TurnEnd, ts, None) { events.push(event); }
                }
            }
            _ => {}
        }
        events
    }
    fn announce(&mut self, ts: u64, events: &mut Vec<AgentEvent>) {
        if !self.announced {
            if let Some(event) = self.event(Kind::SessionStart, ts, None) {
                self.announced = true;
                events.push(event);
            }
        }
    }
}

// Limits apply to characters, not bytes, so UTF-8 boundaries remain intact.
fn bounded(text: &str) -> String { text.chars().take(4000).collect() }

fn output_text(value: &Value) -> Option<String> {
    if let Some(text) = value.as_str() { return Some(text.to_owned()); }
    let parts = value.as_array()?;
    let text = parts.iter().filter(|part| matches!(part.get("type").and_then(Value::as_str), Some("text" | "input_text")))
        .filter_map(|part| part.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n");
    if text.is_empty() { None } else { Some(text) }
}

fn patch_path(input: &str) -> Option<String> {
    if !input.lines().next().is_some_and(|line| line == "*** Begin Patch") { return None; }
    input.lines().find_map(|line| ["*** Add File: ", "*** Update File: ", "*** Delete File: "]
        .iter().find_map(|prefix| line.strip_prefix(prefix)).filter(|path| !path.is_empty()).map(bounded))
}

struct Followed { cursor: Cursor, session: Session, last_len: u64 }
pub struct CodexWatcher {
    sink: Sink,
    capture_text: Arc<AtomicBool>,
    roots: Vec<PathBuf>,
    files: Mutex<HashMap<PathBuf, Followed>>,
    stop: AtomicBool,
}
impl CodexWatcher {
    pub fn new(sink: Sink, capture_text: Arc<AtomicBool>, roots: Vec<PathBuf>) -> Arc<Self> {
        let watcher = Arc::new(Self { sink, capture_text, roots, files: Mutex::new(HashMap::new()), stop: AtomicBool::new(false) });
        watcher.scan_inventory(true);
        watcher
    }
    pub fn scan(&self) { self.scan_inventory(false); }
    fn scan_inventory(&self, initial: bool) {
        let mut files = self.files.lock().unwrap();
        let mut budget = MAX_ENTRIES;
        for root in &self.roots {
            if !no_links(root) { continue; }
            let mut dirs = vec![(root.clone(), 0)];
            while let Some((dir, depth)) = dirs.pop() {
                if budget == 0 { break; }
                if !no_links(&dir) { continue; }
                let Ok(entries) = std::fs::read_dir(&dir) else { continue; };
                let mut entries: Vec<_> = entries.take(budget).flatten().collect();
                budget -= entries.len();
                entries.sort_by_key(|e| std::cmp::Reverse(e.file_name()));
                for entry in entries {
                    let path = entry.path();
                    let Ok(kind) = entry.file_type() else { continue; };
                    if kind.is_symlink() { continue; }
                    if kind.is_dir() && depth < MAX_DEPTH {
                        // Entries are newest-first; pop the newest directory first too.
                        dirs.insert(0, (path, depth + 1));
                    } else if kind.is_file() && !files.contains_key(&path) {
                        let name = entry.file_name();
                        let name = name.to_string_lossy();
                        if !name.starts_with("rollout-") || !name.ends_with(".jsonl") || !no_links(&path) { continue; }
                        let Ok(meta) = std::fs::metadata(&path) else { continue; };
                        if files.len() >= MAX_FILES {
                            // Prefer recent date-nested rollout paths when the bound is reached.
                            let Some(oldest) = files.keys().min().cloned() else { continue; };
                            if path <= oldest { continue; }
                            files.remove(&oldest);
                        }
                        let mut session = Session::default();
                        let cursor = if initial {
                            // Seed only metadata/context from a bounded prefix; never replay history.
                            let mut seed = Cursor::at_start();
                            for line in seed.poll(&path).lines { session.parse(&line, false); }
                            Cursor::at_end(&path)
                        } else {
                            Cursor::at_start()
                        };
                        files.insert(path, Followed { cursor, session, last_len: meta.len() });
                    }
                }
            }
        }
    }
    pub fn follow_once(&self) {
        let mut pending = Vec::new();
        {
            let mut files = self.files.lock().unwrap();
            for (path, followed) in files.iter_mut() {
                let Ok(meta) = std::fs::metadata(path) else { continue; };
                // Nothing new to read: skip the link check of every ancestor, which runs again before any read.
                if meta.len() == followed.last_len && followed.cursor.offset() == meta.len() { continue; }
                if !no_links(path) { continue; }
                if meta.len() < followed.last_len {
                    // Replacement content is history, not new activity.
                    followed.cursor = Cursor::at_end(path);
                }
                followed.last_len = meta.len();
                for line in followed.cursor.poll(path).lines {
                    pending.extend(followed.session.parse(&line, true));
                }
            }
        }
        for mut event in pending {
            if !self.capture_text.load(Ordering::Relaxed) {
                event.text = None;
                if matches!(event.kind, Kind::ToolStart | Kind::ToolEnd) { event.detail = None; }
            }
            (self.sink)(event);
        }
    }
    pub fn stop(&self) { self.stop.store(true, Ordering::Relaxed); }
    pub fn spawn(self: &Arc<Self>) -> std::thread::JoinHandle<()> {
        let watcher = self.clone();
        std::thread::spawn(move || {
            while !watcher.stop.load(Ordering::Relaxed) {
                watcher.scan();
                watcher.follow_once();
                for _ in 0..10 {
                    if watcher.stop.load(Ordering::Relaxed) { break; }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        })
    }
}
