//! Passive, bounded follower for native Codex rollout JSONL files.
use crate::{collector::{now_ms, Sink}, linefeed::Cursor, measure::{codex_call, AnswerShape, CallUsage, Measured}, model::{Agent, AgentEvent, Kind}, timeutil::parse_iso_ms};
use serde_json::Value;
use std::{collections::{HashMap, HashSet}, ffi::OsString, fs::FileType, io::Read, path::{Path, PathBuf}, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}, time::{Duration, Instant, SystemTime}};

const MAX_ENTRIES: usize = 8192;
const MAX_FILES: usize = 512;
const MAX_DEPTH: usize = 4;
const MAX_LINE: usize = 1024 * 1024;
const HEAD_BYTES: u64 = 64 * 1024;
const HEAD_LINES: usize = 50;
/// Model calls that may wait for an event; a turn writes one per tool call.
const MAX_CALLS: usize = 64;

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
    /// Radar's own assistant/engine session (assistant workspace or marker prompt): emits nothing.
    own_inference: bool,
    /// Whether the last turn record read said the turn was over (`task_complete`, `turn_aborted`) or open
    /// (`task_started`); read from history too, so a parent seen only at startup can be announced as it is.
    rested: Option<bool>,
    tools: HashMap<String, String>,
    /// When the turn began (`task_started`) and when its model wrote its first block, from history too: a sub-agent gets its
    /// task without a prompt, and AETHER may open in the middle of a turn.
    turn: Option<(u64, Option<u64>)>,
    /// The running token total of the last count read, from history too.
    total: Option<u64>,
    /// Model calls read since the last event, which the next one carries.
    calls: Vec<CallUsage>,
}
impl Session {
    fn event(&self, kind: Kind, ts: u64, text: Option<String>) -> Option<AgentEvent> {
        if self.own_inference { return None; }
        let mut event = AgentEvent::new(Agent::Codex, self.id.as_ref()?.clone(), ts, kind);
        event.project = self.project.clone();
        event.model = self.model.clone();
        event.effort = self.effort.clone();
        event.parent_session_id = self.parent.clone();
        event.text = text;
        Some(event)
    }
    fn parse(&mut self, line: &str, live: bool) -> Vec<AgentEvent> {
        let mut events = self.read(line, live);
        if let (Some(last), false) = (events.last_mut(), self.calls.is_empty()) {
            last.measured.get_or_insert_default().calls.append(&mut self.calls);
        }
        events
    }
    fn read(&mut self, line: &str, live: bool) -> Vec<AgentEvent> {
        if self.own_inference || line.len() > MAX_LINE { return Vec::new(); }
        let Ok(record) = serde_json::from_str::<Value>(line) else { return Vec::new(); };
        let Some(payload) = record.get("payload") else { return Vec::new(); };
        let field = |name: &str| payload.get(name).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned);
        let ts = record.get("timestamp").and_then(Value::as_str).and_then(parse_iso_ms).unwrap_or_else(now_ms);
        let mut events = Vec::new();
        if record.get("type").and_then(Value::as_str) == Some("event_msg") {
            match payload.get("type").and_then(Value::as_str) {
                Some("task_started") => { self.rested = Some(false); self.turn = Some((ts, None)); }
                Some("task_complete" | "turn_aborted") => self.rested = Some(true),
                Some("token_count") => {
                    let call = codex_call(payload, ts, self.model.as_deref(), &mut self.total);
                    if live && self.calls.len() < MAX_CALLS { self.calls.extend(call); }
                }
                _ => {}
            }
        } else if let Some((_, first @ None)) = &mut self.turn {
            let wrote = matches!(payload.get("type").and_then(Value::as_str), Some("function_call" | "custom_tool_call"))
                || payload.get("role").and_then(Value::as_str) == Some("assistant");
            if wrote { *first = Some(ts); }
        }
        match record.get("type").and_then(Value::as_str) {
            Some("session_meta") => {
                if let Some(id) = field("id") {
                    self.id = Some(id);
                    self.project = field("cwd");
                    self.parent = spawn_parent(payload);
                    if self.project.as_deref().is_some_and(crate::assistant::is_assistant_workspace) {
                        self.own_inference = true;
                        return events;
                    }
                    if live { self.announce(ts, &mut events); }
                }
            }
            Some("turn_context") => {
                self.model = field("model");
                self.effort = field("effort");
            }
            Some("response_item") if payload.get("type").and_then(Value::as_str) == Some("message") => {
                let role = payload.get("role").and_then(Value::as_str);
                let (kind, content_type) = match role {
                    Some("user") => (Kind::Prompt, "input_text"),
                    Some("assistant") if live => (Kind::Message, "output_text"),
                    _ => return events,
                };
                let Some(parts) = payload.get("content").and_then(Value::as_array) else { return events; };
                let text = parts.iter().filter(|part| part.get("type").and_then(Value::as_str) == Some(content_type))
                    .filter_map(|part| part.get("text").and_then(Value::as_str))
                    // A structured reply belongs to the open turn, not a new prompt.
                    // Drop just its transport block, not adjacent user text or agent prose.
                    .filter(|text| kind != Kind::Prompt || !text.trim().starts_with("<send_user_message_question_reply>")
                        || !text.trim_end().ends_with("</send_user_message_question_reply>"))
                    .collect::<Vec<_>>().join("\n");
                if kind == Kind::Prompt && crate::assistant::starts_with_inference_marker(&text) {
                    self.own_inference = true;
                    return events;
                }
                if !live { return events; }
                // Codex may serialize injected context as a user message. Do not forward it
                // as a prompt, even when a record also contains ordinary text.
                let context = ["<environment_context>", "<user_context>", "<user_instructions>", "<permissions instructions>", "<system_reminder>"];
                if text.is_empty() || self.id.is_none() || (kind == Kind::Prompt && context.iter().any(|tag| text.contains(tag))) { return events; }
                self.announce(ts, &mut events);
                let asks = kind == Kind::Message && crate::model::asks_user(&text);
                // A message sent while Codex works is read by the same turn: it does not begin another answer.
                let working = matches!(self.turn, Some((_, Some(_))));
                let measured = if kind == Kind::Message { Measured::answer(&text) }
                    else { working.then(|| Box::new(Measured { continues: true, ..Measured::default() })) };
                if let Some(mut event) = self.event(kind, ts, Some(text)) { event.asks = asks; event.measured = measured; events.push(event); }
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
                        event.detail = Some(crate::model::TURN_ABORTED.into());
                        event.measured = Some(Box::new(self.timed(ts, None)));
                        events.push(event);
                    }
                }
            }
            Some("event_msg") if live && payload.get("type").and_then(Value::as_str) == Some("task_complete") => {
                if self.id.is_some() {
                    self.announce(ts, &mut events);
                    if let Some(mut event) = self.event(Kind::TurnEnd, ts, None) {
                        // The final answer rides on the completion too: it decides whether the turn ended asking.
                        let last = field("last_agent_message");
                        event.asks = last.as_deref().is_some_and(crate::model::asks_user);
                        // Its own time to the first token stays out: no other program tells it, and the figures are compared.
                        event.measured = Some(Box::new(Measured { answer: last.as_deref().map(AnswerShape::of),
                            ..self.timed(ts, payload.get("duration_ms").and_then(Value::as_u64)) }));
                        events.push(event);
                    }
                }
            }
            _ => {}
        }
        events
    }
    /// The times of the turn that ends at `ts`; `told` is how long Codex says it took.
    fn timed(&mut self, ts: u64, told: Option<u64>) -> Measured {
        let turn = self.turn.take();
        Measured { first_ms: turn.and_then(|(began, first)| Some(first?.saturating_sub(began))),
            total_ms: told.or(turn.map(|(began, _)| ts.saturating_sub(began))), ..Measured::default() }
    }
    fn announce(&mut self, ts: u64, events: &mut Vec<AgentEvent>) {
        if !self.announced && !self.own_inference {
            if let Some(event) = self.event(Kind::SessionStart, ts, None) {
                self.announced = true;
                events.push(event);
            }
        }
    }
}

/// Bounded head inspection of a Codex rollout JSONL file: whether it belongs to Radar's own assistant/engine.
pub(crate) fn is_own_inference_rollout(path: &Path) -> bool {
    let mut head = Vec::new();
    if let Ok(file) = std::fs::File::open(path) {
        let _ = file.take(HEAD_BYTES).read_to_end(&mut head);
    }
    let mut session = Session::default();
    for raw in head.split(|b| *b == b'\n').take(HEAD_LINES) {
        let Ok(line) = std::str::from_utf8(raw) else { continue };
        session.parse(line, false);
        if session.own_inference { return true; }
    }
    session.own_inference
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

/// One folder entry as `read_dir` gives it: path, name and type (None when the type could not be read).
type DirEntryCopy = (PathBuf, OsString, Option<FileType>);

/// A complete listing of one folder and the folder's modification time when it was taken (`listing`).
struct Listing { modified: SystemTime, listed: Instant, entries: Vec<DirEntryCopy> }

/// A folder modified this close to the moment it was listed may change again within the same timestamp, so its
/// listing is not kept.
const SETTLED: Duration = Duration::from_secs(2);
/// Every kept listing is taken again after this long, even when the folder's time says nothing changed (a file
/// system that does not stamp a folder when an entry is added to it).
const RELIST_EVERY: Duration = Duration::from_secs(30);

#[cfg(test)]
thread_local! {
    /// Every folder `listing` really listed on this thread, so a test can see which ones were read.
    static LISTED: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The entries of `dir` that `read_dir(dir).take(budget).flatten()` gives, or None when that folder is skipped: a link,
/// a link above it, or not listable. The scan used to check every ancestor and list every folder every second, about
/// ten lookups per folder for a tree of mostly old day folders. A folder that keeps the modification time of its last
/// complete, settled listing is now answered from that listing: adding, removing or renaming an entry stamps the
/// folder. Then nothing is read from it, so its full link check is skipped as well: the folder itself is still looked
/// up without following a link, the folders above it were checked earlier in this same scan and the root's ancestors
/// at its start, and the full check runs again before the next real listing.
fn listing(listings: &mut HashMap<PathBuf, Listing>, dir: &Path, budget: usize) -> Option<Vec<DirEntryCopy>> {
    let started = SystemTime::now();
    let meta = std::fs::symlink_metadata(dir).ok().filter(|m| !m.file_type().is_symlink());
    let modified = meta.as_ref().and_then(|m| m.modified().ok());
    if let (Some(meta), Some(kept)) = (&meta, listings.get(dir)) {
        if meta.is_dir() && modified == Some(kept.modified) && kept.listed.elapsed() < RELIST_EVERY {
            return Some(kept.entries.iter().take(budget).cloned().collect());
        }
    }
    listings.remove(dir);
    meta?;
    if !no_links(dir) { return None; }
    #[cfg(test)]
    LISTED.with(|listed| listed.borrow_mut().push(dir.to_path_buf()));
    let mut read = std::fs::read_dir(dir).ok()?;
    let (mut entries, mut taken, mut whole) = (Vec::new(), 0, true);
    for item in read.by_ref().take(budget) {
        taken += 1;
        match item {
            Ok(entry) => {
                let kind = entry.file_type().ok();
                whole &= kind.is_some();
                entries.push((entry.path(), entry.file_name(), kind));
            }
            Err(_) => whole = false,
        }
    }
    // Keep only a complete, error-free listing of a folder that has been quiet for a moment.
    if whole && (taken < budget || read.next().is_none()) {
        if let Some(modified) = modified.filter(|m| m.checked_add(SETTLED).is_some_and(|quiet| quiet <= started)) {
            listings.insert(dir.to_path_buf(), Listing { modified, listed: Instant::now(), entries: entries.clone() });
        }
    }
    Some(entries)
}

struct Followed { cursor: Cursor, session: Session, last_len: u64 }
pub struct CodexWatcher {
    sink: Sink,
    capture_text: Arc<AtomicBool>,
    roots: Vec<PathBuf>,
    files: Mutex<HashMap<PathBuf, Followed>>,
    /// Folder listings kept between scans (`listing`).
    listings: Mutex<HashMap<PathBuf, Listing>>,
    stop: AtomicBool,
}
impl CodexWatcher {
    pub fn new(sink: Sink, capture_text: Arc<AtomicBool>, roots: Vec<PathBuf>) -> Arc<Self> {
        let watcher = Arc::new(Self { sink, capture_text, roots, files: Mutex::new(HashMap::new()), listings: Mutex::new(HashMap::new()), stop: AtomicBool::new(false) });
        watcher.scan_inventory(true);
        watcher
    }
    pub fn scan(&self) { self.scan_inventory(false); }
    fn scan_inventory(&self, initial: bool) {
        let mut files = self.files.lock().unwrap();
        let mut listings = self.listings.lock().unwrap();
        let mut visited = HashSet::new();
        let mut budget = MAX_ENTRIES;
        for root in &self.roots {
            if !no_links(root) { continue; }
            let mut dirs = vec![(root.clone(), 0)];
            while let Some((dir, depth)) = dirs.pop() {
                if budget == 0 { break; }
                let Some(mut entries) = listing(&mut listings, &dir, budget) else { continue; };
                visited.insert(dir);
                budget -= entries.len();
                entries.sort_by_key(|e| std::cmp::Reverse(e.1.clone()));
                for (path, name, kind) in entries {
                    let Some(kind) = kind else { continue; };
                    if kind.is_symlink() { continue; }
                    if kind.is_dir() && depth < MAX_DEPTH {
                        // Entries are newest-first; pop the newest directory first too.
                        dirs.insert(0, (path, depth + 1));
                    } else if kind.is_file() && !files.contains_key(&path) {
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
        listings.retain(|dir, _| visited.contains(dir));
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
                let mut file_events = Vec::new();
                for line in followed.cursor.poll(path).lines {
                    file_events.extend(followed.session.parse(&line, true));
                }
                if !followed.session.own_inference {
                    pending.extend(file_events);
                }
            }
        }
        // A sub-agent whose parent thread was only seeded at startup (it has said nothing since) would point at a session
        // the radar does not list, and be listed alone: its parent is announced first, at rest when its last turn ended.
        let wanted: HashSet<String> = pending.iter().filter_map(|e| e.parent_session_id.clone()).collect();
        if !wanted.is_empty() {
            let mut files = self.files.lock().unwrap();
            let mut first = Vec::new();
            for followed in files.values_mut() {
                let session = &mut followed.session;
                if session.announced || session.own_inference || !session.id.as_ref().is_some_and(|id| wanted.contains(id)) { continue; }
                let at = pending.iter().filter(|e| e.parent_session_id == session.id).map(|e| e.ts).min().unwrap_or_else(now_ms);
                session.announce(at, &mut first);
                if session.rested == Some(true) {
                    first.extend(session.event(Kind::TurnEnd, at, None));
                }
            }
            first.append(&mut pending);
            pending = first;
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

#[cfg(test)]
mod tests {
    #[test]
    fn a_message_sent_while_codex_works_belongs_to_the_turn_it_landed_in() {
        let mut s = Session::default();
        let said = |second: u64, role: &str, part: &str| serde_json::json!({"timestamp": format!("2026-12-05T10:00:0{second}Z"), "type": "response_item",
            "payload": {"type":"message","role":role,"content":[{"type":part,"text":"Texto"}]}}).to_string();
        let continues = |events: Vec<AgentEvent>| events.iter().find(|e| e.kind == Kind::Prompt).unwrap().measured.as_deref().is_some_and(|m| m.continues);
        s.parse(META, true);
        s.parse(r#"{"timestamp":"2026-12-05T10:00:00Z","type":"event_msg","payload":{"type":"task_started"}}"#, true);
        assert!(!continues(s.parse(&said(1, "user", "input_text"), true)));
        s.parse(&said(2, "assistant", "output_text"), true);
        assert!(continues(s.parse(&said(3, "user", "input_text"), true)));
        s.parse(r#"{"timestamp":"2026-12-05T10:00:05Z","type":"event_msg","payload":{"type":"task_complete"}}"#, true);
        assert!(!continues(s.parse(&said(6, "user", "input_text"), true)));
    }
    #[test]
    fn a_turn_is_timed_from_its_start_even_without_a_prompt_or_half_read() {
        let mut s = Session::default();
        let line = |second: u64, kind: &str, payload: serde_json::Value| serde_json::json!({"timestamp": format!("2026-12-05T10:00:0{second}Z"), "type": kind, "payload": payload}).to_string();
        s.parse(META, false);
        s.parse(&line(0, "event_msg", serde_json::json!({"type":"task_started"})), false);
        s.parse(&line(2, "response_item", serde_json::json!({"type":"function_call","call_id":"c","name":"shell","arguments":"{}"})), false);
        s.parse(&line(3, "response_item", serde_json::json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":"Hecho"}]})), true);
        let end = s.parse(&line(5, "event_msg", serde_json::json!({"type":"turn_aborted"})), true);
        let measured = end.last().unwrap().measured.as_deref().unwrap();
        assert_eq!((measured.first_ms, measured.total_ms), (Some(2_000), Some(5_000)));
        assert_eq!(s.timed(9, None), Measured::default(), "the next turn starts from nothing");
    }

    use super::*;

    const META: &str = "{\"timestamp\":\"2026-12-04T11:00:00Z\",\"type\":\"session_meta\",\"payload\":{\"id\":\"ID\",\"cwd\":\"work\"}}\n";

    /// The folders `listing` really listed on this thread since the last call.
    fn listed_since_last_call() -> Vec<PathBuf> {
        LISTED.with(|listed| std::mem::take(&mut *listed.borrow_mut()))
    }

    /// Sets a folder's modification time (it needs a handle opened for attribute writes on Windows).
    fn set_folder_time(dir: &Path, at: SystemTime) {
        #[cfg(windows)]
        let folder = {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_WRITE_ATTRIBUTES; FILE_FLAG_BACKUP_SEMANTICS opens a folder.
            std::fs::OpenOptions::new().access_mode(0x100).custom_flags(0x0200_0000).open(dir).unwrap()
        };
        #[cfg(not(windows))]
        let folder = std::fs::File::open(dir).unwrap();
        folder.set_modified(at).unwrap();
    }

    /// A rollout tree whose folders were last changed an hour ago: root, year, month and day.
    fn quiet_tree() -> (PathBuf, PathBuf, Vec<PathBuf>) {
        let root = std::env::temp_dir().join(format!("codex-listing-{}", uuid::Uuid::new_v4())).join("sessions");
        let day = root.join("2026/12/04");
        std::fs::create_dir_all(&day).unwrap();
        std::fs::write(day.join("rollout-2026-12-04T10-00-00-a.jsonl"), META.replace("ID", "a")).unwrap();
        let folders = vec![root.clone(), root.join("2026"), root.join("2026/12"), day.clone()];
        let hour_ago = SystemTime::now() - Duration::from_secs(3600);
        for folder in &folders { set_folder_time(folder, hour_ago); }
        (root, day, folders)
    }

    fn watcher(root: &Path) -> (Arc<CodexWatcher>, Arc<Mutex<Vec<AgentEvent>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let copy = seen.clone();
        (CodexWatcher::new(Arc::new(move |e| copy.lock().unwrap().push(e)), Arc::new(AtomicBool::new(true)), vec![root.to_path_buf()]), seen)
    }

    /// Every scan (once a second) checked every ancestor of every rollout folder and listed it again; a folder that
    /// kept its modification time is now answered from its last listing, and a new rollout still shows at the next scan.
    #[test]
    fn unchanged_rollout_folders_are_not_listed_again_and_a_new_rollout_still_appears_at_the_next_scan() {
        let (root, day, folders) = quiet_tree();
        let (w, seen) = watcher(&root);
        assert_eq!(listed_since_last_call(), folders, "the first scan lists every folder");
        w.scan();
        assert!(listed_since_last_call().is_empty(), "folders whose time did not change are not listed again");

        let new = day.join("rollout-2026-12-04T11-00-00-b.jsonl");
        let prompt = "{\"timestamp\":\"2026-12-04T11:00:01Z\",\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":[{\"type\":\"input_text\",\"text\":\"hello\"}]}}\n";
        std::fs::write(&new, format!("{}{prompt}", META.replace("ID", "b"))).unwrap();
        w.scan();
        assert_eq!(listed_since_last_call(), vec![day.clone()], "only the folder that gained an entry is listed");
        w.follow_once();
        let kinds: Vec<_> = seen.lock().unwrap().iter().map(|e| (e.session_id.clone(), e.kind)).collect();
        assert_eq!(kinds, vec![("b".to_owned(), Kind::SessionStart), ("b".to_owned(), Kind::Prompt), ("b".to_owned(), Kind::ModelCall)],
            "the new rollout is read from its start");
        w.scan();
        assert_eq!(listed_since_last_call(), vec![day.clone()], "a folder changed a moment ago is listed again until it settles");
        let _ = std::fs::remove_dir_all(root.parent().unwrap());
    }

    /// The kept listings are a shortcut, not a promise: each folder is listed again at least every RELIST_EVERY.
    #[test]
    fn a_kept_folder_listing_is_taken_again_after_the_relist_interval() {
        let (root, _day, folders) = quiet_tree();
        let (w, _seen) = watcher(&root);
        listed_since_last_call();
        for kept in w.listings.lock().unwrap().values_mut() {
            kept.listed = Instant::now().checked_sub(RELIST_EVERY).unwrap();
        }
        w.scan();
        assert_eq!(listed_since_last_call(), folders);
        w.scan();
        assert!(listed_since_last_call().is_empty());
        let _ = std::fs::remove_dir_all(root.parent().unwrap());
    }
}

#[cfg(test)]
mod attention_tests {
    use super::*;

    const META: &str = r#"{"timestamp":"2026-12-05T10:00:00Z","type":"session_meta","payload":{"id":"T","cwd":"work"}}"#;

    /// odd/tasks/subagents-and-attention-states.md S1, from the shape of real rollouts (cli 0.173): a child's
    /// `session_meta` names the root in `session_id`, itself in `id` and its parent in `parent_thread_id` and
    /// `source.subagent.thread_spawn`.
    #[test]
    fn a_subagent_of_a_parent_seen_only_at_startup_is_listed_under_that_parent() {
        let root = std::env::temp_dir().join(format!("codex-sub-{}", uuid::Uuid::new_v4()));
        let day = root.join("2026/12/05");
        std::fs::create_dir_all(&day).unwrap();
        let parent = [
            r#"{"timestamp":"2026-12-05T10:00:00Z","type":"session_meta","payload":{"session_id":"P","id":"P","cwd":"C:/work","source":"vscode"}}"#,
            r#"{"timestamp":"2026-12-05T10:00:01Z","type":"event_msg","payload":{"type":"task_started"}}"#,
            r#"{"timestamp":"2026-12-05T10:00:02Z","type":"response_item","payload":{"type":"function_call","name":"spawn_agent","arguments":"{}","call_id":"s1"}}"#,
            r#"{"timestamp":"2026-12-05T10:00:03Z","type":"event_msg","payload":{"type":"task_complete","last_agent_message":"Lancé un subagente."}}"#,
        ];
        std::fs::write(day.join("rollout-2026-12-05T10-00-00-P.jsonl"), parent.join("
") + "
").unwrap();
        let events = Arc::new(Mutex::new(Vec::<AgentEvent>::new()));
        let copy = events.clone();
        let w = CodexWatcher::new(Arc::new(move |e| copy.lock().unwrap().push(e)), Arc::new(AtomicBool::new(false)), vec![root.clone()]);
        w.follow_once();
        assert!(events.lock().unwrap().is_empty(), "history is not replayed");
        let child = [
            r#"{"timestamp":"2026-12-05T10:01:00Z","type":"session_meta","payload":{"session_id":"P","id":"C","parent_thread_id":"P","cwd":"C:/work","source":{"subagent":{"thread_spawn":{"parent_thread_id":"P","depth":1}}},"thread_source":"subagent"}}"#,
            r#"{"timestamp":"2026-12-05T10:01:01Z","type":"response_item","payload":{"type":"function_call","name":"shell","arguments":"{}","call_id":"c1"}}"#,
        ];
        std::fs::write(day.join("rollout-2026-12-05T10-01-00-C.jsonl"), child.join("
") + "
").unwrap();
        w.scan();
        w.follow_once();
        let seen = events.lock().unwrap().clone();
        let _ = std::fs::remove_dir_all(&root);
        let order: Vec<(&str, Kind)> = seen.iter().map(|e| (e.session_id.as_str(), e.kind)).collect();
        assert_eq!(order, vec![("P", Kind::SessionStart), ("P", Kind::TurnEnd), ("C", Kind::SessionStart), ("C", Kind::ToolStart)]);
        assert!(seen.iter().filter(|e| e.session_id == "C").all(|e| e.parent_session_id.as_deref() == Some("P")));
        let rows = crate::assistant::session_rows_with_actors(&seen);
        let state = |id: &str| rows.iter().find(|r| r.id == id).map(|r| (r.parent.clone(), r.state));
        assert_eq!(state("P"), Some((None, "idle")), "the parent is listed, at rest as its last turn left it");
        assert_eq!(state("C"), Some((Some("P".into()), "running-tool")));
    }

    #[test]
    fn a_question_reply_is_not_a_new_prompt_or_an_agent_answer() {
        let mut s = Session::default();
        s.parse(META, true);
        let reply = "<send_user_message_question_reply>\n[{\"answer\":\"option one\",\"question\":\"Which?\",\"questionItemId\":\"private\"}]\n</send_user_message_question_reply>";
        let item = |role, parts: &[&str]| serde_json::json!({
            "timestamp": "2026-12-05T10:00:01Z", "type": "response_item",
            "payload": {"type": "message", "role": role, "content": parts.iter().map(|text| serde_json::json!({
                "type": if role == "user" { "input_text" } else { "output_text" }, "text": text,
            })).collect::<Vec<_>>()}
        }).to_string();
        assert!(s.parse(&item("user", &[reply]), true).is_empty());
        let mixed = s.parse(&item("user", &[reply, "Otra consulta"]), true);
        assert!(mixed.iter().any(|e| e.kind == Kind::Prompt && e.text.as_deref() == Some("Otra consulta")));
        assert_eq!(mixed.iter().filter(|e| e.kind == Kind::ModelCall).count(), 1);
        let quoted = "La etiqueta <send_user_message_question_reply> no es la respuesta.";
        let answer = s.parse(&item("assistant", &[quoted]), true);
        assert!(answer.iter().any(|e| e.kind == Kind::Message && e.text.as_deref() == Some(quoted)));
    }

    #[test]
    fn a_codex_turn_that_completes_asking_or_is_aborted_says_so() {
        let mut s = Session::default();
        s.parse(META, true);
        // The same count again is a rate-limit update; it rides on the next event with the turn's own time.
        for _ in 0..2 {
            assert!(s.parse(r#"{"timestamp":"2026-12-05T10:00:00Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":12},"last_token_usage":{"input_tokens":10,"cached_input_tokens":4,"output_tokens":2}}}}"#, true).is_empty());
        }
        let timed = s.parse(r#"{"timestamp":"2026-12-05T10:00:01Z","type":"event_msg","payload":{"type":"task_complete","last_agent_message":"Dos palabras","duration_ms":900}}"#, true);
        let measured = timed[0].measured.as_deref().unwrap();
        assert_eq!((measured.total_ms, measured.answer.unwrap().words), (Some(900), 2));
        assert_eq!(measured.calls.iter().map(|c| (c.usage.input, c.usage.output, c.usage.cache_read)).collect::<Vec<_>>(), [(Some(10), Some(2), Some(4))]);
        let done = s.parse(r#"{"timestamp":"2026-12-05T10:00:01Z","type":"event_msg","payload":{"type":"task_complete","last_agent_message":"¿Aplico el parche?"}}"#, true);
        assert!(done.iter().any(|e| e.kind == Kind::TurnEnd && e.asks));
        let plain = s.parse(r#"{"timestamp":"2026-12-05T10:00:02Z","type":"event_msg","payload":{"type":"task_complete","last_agent_message":"Aplicado."}}"#, true);
        assert!(plain.iter().any(|e| e.kind == Kind::TurnEnd && !e.asks));
        let message = s.parse(r#"{"timestamp":"2026-12-05T10:00:03Z","type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"¿Sigo?"}]}}"#, true);
        assert!(message.iter().any(|e| e.kind == Kind::Message && e.asks));
        let aborted = s.parse(r#"{"timestamp":"2026-12-05T10:00:04Z","type":"event_msg","payload":{"type":"turn_aborted"}}"#, true);
        assert!(aborted.iter().any(|e| e.kind == Kind::TurnEnd && e.detail.as_deref() == Some(crate::model::TURN_ABORTED)));
    }

    #[test]
    fn aether_own_codex_sessions_emit_nothing_while_user_sessions_stay_visible() {
        let root = std::env::temp_dir().join(format!("codex-own-{}", uuid::Uuid::new_v4()));
        let day = root.join("2026/12/13");
        std::fs::create_dir_all(&day).unwrap();
        let events = Arc::new(Mutex::new(Vec::<AgentEvent>::new()));
        let copy = events.clone();
        let w = CodexWatcher::new(Arc::new(move |e| copy.lock().unwrap().push(e)), Arc::new(AtomicBool::new(true)), vec![root.clone()]);

        let ws = crate::assistant::provider_workspace("codex").to_string_lossy().into_owned();
        let ws_json = serde_json::to_string(&ws).unwrap();
        let motor_ws = [
            format!(r#"{{"timestamp":"2026-12-13T01:00:00Z","type":"session_meta","payload":{{"id":"motor-ws","cwd":{ws_json}}}}}"#),
            r#"{"timestamp":"2026-12-13T01:00:01Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"hola"}]}}"#.to_owned(),
            r#"{"timestamp":"2026-12-13T01:00:02Z","type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"listo"}]}}"#.to_owned(),
        ].join("\n") + "\n";
        std::fs::write(day.join("rollout-2026-12-13T01-00-00-00000000-0000-0000-0000-000000000001.jsonl"), motor_ws).unwrap();

        let mark = crate::assistant::INFERENCE_MARKER;
        let motor_mark = [
            r#"{"timestamp":"2026-12-13T01:01:00Z","type":"session_meta","payload":{"id":"motor-mark","cwd":"C:/work/app"}}"#.to_owned(),
            format!(r#"{{"timestamp":"2026-12-13T01:01:01Z","type":"response_item","payload":{{"type":"message","role":"user","content":[{{"type":"input_text","text":"{mark}\nrules"}}]}}}}"#),
        ].join("\n") + "\n";
        std::fs::write(day.join("rollout-2026-12-13T01-01-00-00000000-0000-0000-0000-000000000002.jsonl"), motor_mark).unwrap();

        let real_user = [
            r#"{"timestamp":"2026-12-13T01:02:00Z","type":"session_meta","payload":{"id":"user-codex","cwd":"C:/work/app"}}"#.to_owned(),
            format!(r#"{{"timestamp":"2026-12-13T01:02:01Z","type":"response_item","payload":{{"type":"message","role":"user","content":[{{"type":"input_text","text":"explain {mark}"}}]}}}}"#),
        ].join("\n") + "\n";
        std::fs::write(day.join("rollout-2026-12-13T01-02-00-00000000-0000-0000-0000-000000000003.jsonl"), real_user).unwrap();

        w.scan();
        w.follow_once();
        let seen = events.lock().unwrap().clone();
        let _ = std::fs::remove_dir_all(&root);
        assert!(!seen.iter().any(|e| e.session_id == "motor-ws" || e.session_id == "motor-mark"), "{seen:?}");
        assert!(seen.iter().any(|e| e.session_id == "user-codex" && e.kind == Kind::SessionStart));
        assert!(seen.iter().any(|e| e.session_id == "user-codex" && e.kind == Kind::Prompt));
    }
}
