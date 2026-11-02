//! Bounded passive follower of brain/<conversation>/.system_generated/logs/transcript.jsonl.
use crate::agy_session::AgyParser;
use crate::collector::{now_ms, Sink};
use crate::linefeed::Cursor;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, UNIX_EPOCH};

pub fn default_roots() -> Vec<PathBuf> {
    vec![std::env::var_os("AGENT_RADAR_AGY_DIR").map(PathBuf::from).unwrap_or_else(|| {
        std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from).unwrap_or_default().join(".gemini/antigravity-cli")
    }).join("brain")]
}
fn controlled_file(path: &Path) -> bool {
    path.ancestors().take(4).all(|p| std::fs::symlink_metadata(p)
        .is_ok_and(|m| !m.file_type().is_symlink())) && path.is_file()
}
struct Followed { cursor: Cursor, parser: AgyParser, last_len: u64 }
pub struct AgyWatcher {
    sink: Sink,
    capture: Arc<AtomicBool>,
    roots: Vec<PathBuf>,
    files: Mutex<HashMap<PathBuf, Followed>>,
    initialized: AtomicBool,
    started_ms: u64,
    stop: AtomicBool,
}
impl AgyWatcher {
    pub fn new(sink: Sink, capture: Arc<AtomicBool>, roots: Vec<PathBuf>) -> Arc<Self> {
        let me = Arc::new(Self { sink, capture, roots, files: Mutex::new(HashMap::new()), initialized: AtomicBool::new(false), started_ms: now_ms(), stop: AtomicBool::new(false) });
        me.scan(); // Snapshot existing transcripts at EOF before returning to the caller.
        me
    }
    pub fn scan(&self) {
        let initial = !self.initialized.swap(true, Ordering::Relaxed);
        let mut files = self.files.lock().unwrap();
        for root in &self.roots {
            let Ok(entries) = std::fs::read_dir(root) else { continue; };
            for entry in entries.take(4096).flatten() {
                if files.len() >= 150 { break; }
                if !entry.file_type().is_ok_and(|t| t.is_dir()) { continue; }
                let mut path = entry.path();
                // Only this verified layout; never traverse links or payload-provided paths.
                let mut valid = true;
                for part in [".system_generated", "logs", "transcript.jsonl"] {
                    path.push(part);
                    if !std::fs::symlink_metadata(&path).is_ok_and(|m| !m.file_type().is_symlink()) { valid = false; break; }
                }
                if !valid || files.contains_key(&path) || !path.is_file() { continue; }
                let created = std::fs::metadata(&path).ok().and_then(|m| m.created().ok())
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|t| t.as_millis() as u64);
                let new = !initial && created.is_some_and(|t| t >= self.started_ms);
                let cursor = if new { Cursor::at_start() } else { Cursor::at_end(&path) };
                let conversation = entry.file_name().to_string_lossy().into_owned();
                let last_len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                files.insert(path, Followed { cursor, parser: AgyParser::new(&conversation), last_len });
            }
        }
    }
    pub fn follow_once(&self) {
        let mut files = self.files.lock().unwrap();
        for (path, f) in files.iter_mut() {
            if !controlled_file(path) { continue; }
            let Ok(meta) = std::fs::metadata(path) else { continue; };
            if meta.len() < f.last_len {
                // Rotation is not permission to replay the replacement's old conversation.
                f.cursor = Cursor::at_end(path);
            }
            f.last_len = meta.len();
            for line in f.cursor.poll(path).lines {
                let capture = self.capture.load(Ordering::Relaxed);
                for mut e in f.parser.parse_line(&line, now_ms(), capture) {
                    if !self.capture.load(Ordering::Relaxed) { e.text = None; }
                    (self.sink)(e);
                }
            }
        }
    }
    pub fn spawn(self: &Arc<Self>) -> std::thread::JoinHandle<()> {
        let me = Arc::clone(self);
        std::thread::spawn(move || {
            while !me.stop.load(Ordering::Relaxed) {
                me.scan(); me.follow_once();
                std::thread::sleep(Duration::from_millis(500));
            }
        })
    }
    pub fn stop(&self) { self.stop.store(true, Ordering::Relaxed); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AgentEvent, Kind};
    use std::io::Write;
    #[test]
    fn agy_watcher_rechecks_privacy_before_each_sink_event() {
        let root = std::env::temp_dir().join(format!("agy-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let capture = Arc::new(AtomicBool::new(true));
        let gate = capture.clone();
        let seen = Arc::new(Mutex::new(Vec::<AgentEvent>::new()));
        let copy = seen.clone();
        let w = AgyWatcher::new(Arc::new(move |e| {
            if e.kind == Kind::ModelCall { gate.store(false, Ordering::Relaxed); }
            copy.lock().unwrap().push(e);
        }), capture, vec![root.clone()]);
        std::thread::sleep(Duration::from_millis(30)); // file creation time must be after the watcher start
        let path = root.join("new/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "{\"step_index\":1,\"source\":\"MODEL\",\"type\":\"PLANNER_RESPONSE\",\"status\":\"DONE\",\"content\":\"private\"}\n").unwrap();
        w.scan(); w.follow_once();
        let events = seen.lock().unwrap();
        assert_eq!(events.len(), 3); // model call, message, and the turn end of a tool-free answer
        assert!(events.iter().all(|e| e.text.is_none()));
    }
    #[test]
    fn agy_watcher_does_not_replay_history_after_truncation() {
        let root = std::env::temp_dir().join(format!("agy-{}", uuid::Uuid::new_v4()));
        let path = root.join("old/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let user = r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"synthetic"}"#;
        std::fs::write(&path, format!("{user}\n{}\n", " ".repeat(200))).unwrap();
        let events = Arc::new(Mutex::new(Vec::<AgentEvent>::new()));
        let copy = events.clone();
        let w = AgyWatcher::new(Arc::new(move |e| copy.lock().unwrap().push(e)), Arc::new(AtomicBool::new(true)), vec![root]);
        std::fs::write(&path, format!("{user}\n")).unwrap();
        w.follow_once();
        assert!(events.lock().unwrap().is_empty(), "truncation must not replay preexisting history");
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "{}", user.replace("\"step_index\":0", "\"step_index\":1")).unwrap();
        w.follow_once();
        assert_eq!(events.lock().unwrap().len(), 1);
    }
    #[test]
    fn agy_watcher_sink_no_replay_discovery_partial_privacy_errors() {
        let root = std::env::temp_dir().join(format!("agy-{}", uuid::Uuid::new_v4()));
        let path = root.join("old/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let user = r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"synthetic prompt"}"#;
        let response = r#"{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","content":"synthetic response","thinking":"secret","tool_calls":[{"name":"run_command"}]}"#;
        std::fs::write(&path, format!("{user}\n")).unwrap();
        let events = Arc::new(Mutex::new(Vec::<AgentEvent>::new()));
        let copy = events.clone();
        let sink: Sink = Arc::new(move |e| copy.lock().unwrap().push(e));
        let capture = Arc::new(AtomicBool::new(false));
        let w = AgyWatcher::new(sink, capture.clone(), vec![root.clone()]);
        w.scan(); w.follow_once();
        assert!(events.lock().unwrap().is_empty());
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        write!(file, "{response}").unwrap();
        w.follow_once();
        assert!(events.lock().unwrap().is_empty());
        writeln!(file).unwrap(); w.follow_once(); w.follow_once();
        assert_eq!(events.lock().unwrap().len(), 3);
        assert!(events.lock().unwrap().iter().all(|e| e.text.is_none()));
        capture.store(true, Ordering::Relaxed);
        let new = root.join("new/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(new.parent().unwrap()).unwrap();
        std::fs::write(&new, format!("{user}\n{response}\n{{\"step_index\":2,\"status\":\"ERROR\",\"type\":\"GENERIC\",\"source\":\"SYSTEM\",\"content\":\"secret\"}}\n")).unwrap();
        w.scan(); w.follow_once();
        let seen = events.lock().unwrap();
        assert_eq!(seen.len(), 8);
        assert_eq!(seen[3].text.as_deref(), Some("synthetic prompt"));
        assert_eq!(seen[5].text.as_deref(), Some("synthetic response"));
        assert_eq!(seen[7].kind, Kind::Error);
        assert!(seen.iter().all(|e| !matches!(e.kind, Kind::ToolStart | Kind::ToolEnd | Kind::TurnEnd)));
        assert!(seen.iter().all(|e| !serde_json::to_string(e).unwrap().contains("secret")));
        w.stop();
        assert!(w.spawn().join().is_ok());
    }
}
