//! Follows Claude Code transcript files as they grow and turns new lines into events.
//!
//! Safety: a transcript path arrives inside a hook payload POSTed to the loopback collector, so it
//! is untrusted. Only `.jsonl` files under the Claude projects directory are ever opened.

use crate::collector::{now_ms, Sink};
use crate::transcript::parse_line;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const POLL_INTERVAL: Duration = Duration::from_millis(250);
const MAX_READ_PER_TICK: u64 = 4 * 1024 * 1024;
const MAX_PARTIAL_BYTES: usize = 8 * 1024 * 1024;
const IDLE_EXPIRY_MS: u64 = 2 * 60 * 60 * 1000;

struct Watch {
    offset: u64,
    partial: Vec<u8>,
    last_growth_ms: u64,
}

pub struct Tailer {
    sink: Sink,
    capture_text: Arc<AtomicBool>,
    allowed_root: PathBuf,
    watched: Mutex<HashMap<PathBuf, Watch>>,
}

/// `~/.claude/projects`, honouring `CLAUDE_CONFIG_DIR`.
pub fn claude_projects_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR") {
        return PathBuf::from(dir).join("projects");
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_default();
    home.join(".claude").join("projects")
}

fn normalized(p: &Path) -> Vec<String> {
    p.components()
        .map(|c| {
            let s = c.as_os_str().to_string_lossy().replace('/', "\\");
            if cfg!(windows) {
                s.to_lowercase()
            } else {
                s
            }
        })
        .collect()
}

impl Tailer {
    pub fn new(sink: Sink, capture_text: Arc<AtomicBool>, allowed_root: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            sink,
            capture_text,
            allowed_root,
            watched: Mutex::new(HashMap::new()),
        })
    }

    pub fn is_allowed(&self, path: &Path) -> bool {
        if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
            return false;
        }
        if path.components().any(|c| matches!(c, Component::ParentDir)) {
            return false;
        }
        let root = normalized(&self.allowed_root);
        let candidate = normalized(path);
        candidate.len() > root.len() && candidate[..root.len()] == root[..]
    }

    /// Starts following `path` (idempotent). Existing content is skipped: only new lines count.
    /// Returns false if the path is not an allowed transcript location.
    pub fn watch(&self, path: &Path) -> bool {
        if !self.is_allowed(path) {
            return false;
        }
        let mut watched = self.watched.lock().unwrap();
        watched.entry(path.to_path_buf()).or_insert_with(|| Watch {
            offset: std::fs::metadata(path).map(|m| m.len()).unwrap_or(0),
            partial: Vec::new(),
            last_growth_ms: now_ms(),
        });
        true
    }

    pub fn is_watching(&self, path: &Path) -> bool {
        self.watched.lock().unwrap().contains_key(path)
    }

    /// Reads whatever was appended since the last call and emits events for it.
    pub fn poll_once(&self) {
        let now = now_ms();
        let capture = self.capture_text.load(Ordering::Relaxed);
        let mut watched = self.watched.lock().unwrap();
        watched.retain(|_, w| now.saturating_sub(w.last_growth_ms) < IDLE_EXPIRY_MS);

        for (path, w) in watched.iter_mut() {
            let Ok(len) = std::fs::metadata(path).map(|m| m.len()) else {
                continue;
            };
            if len < w.offset {
                // File was truncated or replaced: start over.
                w.offset = 0;
                w.partial.clear();
            }
            if len == w.offset {
                continue;
            }
            let Ok(mut file) = File::open(path) else {
                continue;
            };
            if file.seek(SeekFrom::Start(w.offset)).is_err() {
                continue;
            }
            let want = (len - w.offset).min(MAX_READ_PER_TICK);
            let mut buf = Vec::with_capacity(want as usize);
            if file.take(want).read_to_end(&mut buf).is_err() {
                continue;
            }
            w.offset += buf.len() as u64;
            w.last_growth_ms = now;
            w.partial.extend_from_slice(&buf);

            while let Some(pos) = w.partial.iter().position(|b| *b == b'\n') {
                let raw: Vec<u8> = w.partial.drain(..=pos).collect();
                let text = String::from_utf8_lossy(&raw);
                let text = text.trim();
                // Cheap prefilter: skip the (often huge) tool-result lines without parsing them.
                if text.contains("\"assistant\"") || text.contains("api-request") {
                    for ev in parse_line(text, now, capture) {
                        (self.sink)(ev);
                    }
                }
            }
            if w.partial.len() > MAX_PARTIAL_BYTES {
                w.partial.clear();
            }
        }
    }

    pub fn spawn(self: &Arc<Self>) {
        let me = Arc::clone(self);
        std::thread::spawn(move || loop {
            std::thread::sleep(POLL_INTERVAL);
            me.poll_once();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AgentEvent, Kind};
    use std::io::Write;

    struct Fixture {
        root: PathBuf,
        seen: Arc<Mutex<Vec<AgentEvent>>>,
        capture: Arc<AtomicBool>,
        tailer: Arc<Tailer>,
    }

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("agent-radar-test-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&root).unwrap();
            let seen = Arc::new(Mutex::new(Vec::new()));
            let s2 = seen.clone();
            let capture = Arc::new(AtomicBool::new(true));
            let tailer = Tailer::new(
                Arc::new(move |e| s2.lock().unwrap().push(e)),
                capture.clone(),
                root.clone(),
            );
            Self { root, seen, capture, tailer }
        }
        fn path(&self, name: &str) -> PathBuf {
            self.root.join(name)
        }
        fn append(&self, name: &str, s: &str) {
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.path(name))
                .unwrap();
            f.write_all(s.as_bytes()).unwrap();
        }
        fn kinds(&self) -> Vec<Kind> {
            self.seen.lock().unwrap().iter().map(|e| e.kind).collect()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    const TEXT: &str = r#"{"type":"assistant","sessionId":"s","message":{"content":[{"type":"text","text":"hi"}]}}"#;
    const REQ: &str = r#"{"type":"api-request","sessionId":"s","params":{"model":"m"}}"#;

    #[test]
    fn emits_lines_appended_after_watching_started() {
        let f = Fixture::new();
        assert!(f.tailer.watch(&f.path("a.jsonl")));
        f.append("a.jsonl", &format!("{REQ}\n{TEXT}\n"));
        f.tailer.poll_once();
        assert_eq!(f.kinds(), vec![Kind::ModelCall, Kind::Message]);
    }

    #[test]
    fn existing_history_is_not_replayed() {
        let f = Fixture::new();
        f.append("a.jsonl", &format!("{TEXT}\n{TEXT}\n"));
        f.tailer.watch(&f.path("a.jsonl"));
        f.tailer.poll_once();
        assert!(f.kinds().is_empty());
        f.append("a.jsonl", &format!("{REQ}\n"));
        f.tailer.poll_once();
        assert_eq!(f.kinds(), vec![Kind::ModelCall]);
    }

    #[test]
    fn half_written_line_waits_for_its_newline() {
        let f = Fixture::new();
        f.tailer.watch(&f.path("a.jsonl"));
        let (head, tail) = TEXT.split_at(30);
        f.append("a.jsonl", head);
        f.tailer.poll_once();
        assert!(f.kinds().is_empty());
        f.append("a.jsonl", &format!("{tail}\n"));
        f.tailer.poll_once();
        assert_eq!(f.kinds(), vec![Kind::Message]);
    }

    #[test]
    fn lines_are_emitted_once() {
        let f = Fixture::new();
        f.tailer.watch(&f.path("a.jsonl"));
        f.append("a.jsonl", &format!("{TEXT}\n"));
        f.tailer.poll_once();
        f.tailer.poll_once();
        assert_eq!(f.kinds().len(), 1);
    }

    #[test]
    fn text_capture_flag_is_read_on_every_poll() {
        let f = Fixture::new();
        f.tailer.watch(&f.path("a.jsonl"));
        f.capture.store(false, Ordering::Relaxed);
        f.append("a.jsonl", &format!("{TEXT}\n"));
        f.tailer.poll_once();
        f.capture.store(true, Ordering::Relaxed);
        f.append("a.jsonl", &format!("{TEXT}\n"));
        f.tailer.poll_once();
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].text, None);
        assert_eq!(seen[1].text.as_deref(), Some("hi"));
    }

    #[test]
    fn truncated_file_is_followed_from_the_start() {
        let f = Fixture::new();
        f.append("a.jsonl", &format!("{TEXT}\n{TEXT}\n"));
        f.tailer.watch(&f.path("a.jsonl"));
        std::fs::write(f.path("a.jsonl"), format!("{REQ}\n")).unwrap();
        f.tailer.poll_once();
        assert_eq!(f.kinds(), vec![Kind::ModelCall]);
    }

    #[test]
    fn only_jsonl_files_inside_the_allowed_root_are_accepted() {
        let f = Fixture::new();
        let outside = std::env::temp_dir().join("elsewhere.jsonl");
        assert!(!f.tailer.watch(&outside));
        assert!(!f.tailer.watch(&f.path("notes.txt")));
        assert!(!f.tailer.watch(&f.root.join("..").join("x.jsonl")));
        assert!(!f.tailer.watch(&f.root)); // the root itself
        assert!(f.tailer.watch(&f.path("ok.jsonl")));
        assert!(f.tailer.is_watching(&f.path("ok.jsonl")));
        assert!(!f.tailer.is_watching(&outside));
    }
}
