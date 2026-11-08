//! Follows Claude Code transcript files as they grow and turns new lines into events.
//!
//! Safety: a transcript path arrives inside a hook payload POSTed to the loopback collector, so it
//! is untrusted. Only `.jsonl` files under the Claude projects directory are ever opened.

use crate::collector::{now_ms, Sink};
use crate::linefeed::Cursor;
use crate::model::normalize_agent_id;
use crate::transcript::{parse_line_with, ActorHint};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

const POLL_INTERVAL: Duration = Duration::from_millis(250);
const IDLE_EXPIRY_MS: u64 = 2 * 60 * 60 * 1000;

/// A sub-agent file created up to this long before we started watching still counts as new.
const FRESH_GRACE_MS: u64 = 500;

struct Watch {
    cursor: Cursor,
    last_growth_ms: u64,
    started_ms: u64,
    /// Set for sub-agent files, which say who wrote them in their path.
    actor: Option<ActorHint>,
}

fn created_ms(path: &Path) -> Option<u64> {
    let t = std::fs::metadata(path).ok()?.created().ok()?;
    Some(t.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64)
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

    /// Whether prompt/reply text is captured (always true in the app).
    pub fn capture_text(&self) -> bool {
        self.capture_text.load(Ordering::Relaxed)
    }

    /// The directory every followed or replayed transcript must live under.
    pub fn allowed_root(&self) -> &Path {
        &self.allowed_root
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
        let now = now_ms();
        watched.entry(path.to_path_buf()).or_insert_with(|| Watch {
            cursor: Cursor::at_end(path),
            last_growth_ms: now,
            started_ms: now,
            actor: None,
        });
        true
    }

    /// Stops following `path` and the sub-agent files tailed with it. Only touches the watched set.
    pub fn unwatch(&self, path: &Path) -> bool {
        let mut watched = self.watched.lock().unwrap();
        if watched.remove(path).is_none() {
            return false;
        }
        let subagents = path.with_extension("").join("subagents");
        watched.retain(|p, w| !(w.actor.is_some() && p.parent() == Some(subagents.as_path())));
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

        // Sub-agents write to <session>/subagents/agent-<id>.jsonl, next to the session transcript.
        // Pick up the ones that appeared; a file created after we began watching is read from the top.
        let mains: Vec<(PathBuf, u64)> = watched
            .iter()
            .filter(|(_, w)| w.actor.is_none())
            .map(|(p, w)| (p.clone(), w.started_ms))
            .collect();
        for (main, started) in mains {
            let Ok(entries) = std::fs::read_dir(main.with_extension("").join("subagents")) else {
                continue;
            };
            for entry in entries.flatten() {
                let p = entry.path();
                let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_owned();
                if !stem.starts_with("agent-") || watched.contains_key(&p) || !self.is_allowed(&p) {
                    continue;
                }
                let fresh = created_ms(&p).map(|c| c + FRESH_GRACE_MS >= started).unwrap_or(false);
                watched.insert(
                    p.clone(),
                    Watch {
                        cursor: if fresh { Cursor::at_start() } else { Cursor::at_end(&p) },
                        last_growth_ms: now,
                        started_ms: now,
                        actor: Some(ActorHint { id: normalize_agent_id(&stem), label: "subagent".to_owned() }),
                    },
                );
            }
        }

        for (path, w) in watched.iter_mut() {
            let poll = w.cursor.poll(path);
            if poll.grew {
                w.last_growth_ms = now;
            }
            for text in &poll.lines {
                // Cheap prefilter: skip the (often huge) tool-result lines without parsing them.
                if text.contains("\"assistant\"") || text.contains("api-request") {
                    for ev in parse_line_with(text, now, capture, w.actor.as_ref()) {
                        (self.sink)(ev);
                    }
                }
            }
        }
    }

    /// Legacy detached reader: remains alive until process exit.
    pub fn spawn(self: &Arc<Self>) {
        self.spawn_owned().detach();
    }

    /// Own stop/join without changing transcript capture or the polling interval.
    pub fn spawn_owned(self: &Arc<Self>) -> crate::observer::ReaderWorker {
        let me = Arc::clone(self);
        crate::observer::ReaderWorker::spawn(POLL_INTERVAL, true, move || me.poll_once())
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
    fn owned_tailer_finishes_current_callback_then_joins() {
        use std::sync::mpsc;
        let f = Fixture::new();
        let (entered_tx, entered) = mpsc::channel();
        let (release, release_rx) = mpsc::channel();
        let release_rx = Mutex::new(release_rx);
        let seen = f.seen.clone();
        let t = Tailer::new(Arc::new(move |event| {
            seen.lock().unwrap().push(event);
            entered_tx.send(()).unwrap();
            release_rx.lock().unwrap().recv_timeout(Duration::from_secs(10)).unwrap();
        }), f.capture.clone(), f.root.clone());
        t.watch(&f.path("owned.jsonl"));
        f.append("owned.jsonl", &format!("{TEXT}\n"));
        let worker = t.spawn_owned();
        entered.recv_timeout(Duration::from_secs(10)).unwrap();
        worker.stop();
        worker.stop();
        let (done_tx, done) = mpsc::channel();
        let joiner = std::thread::spawn(move || done_tx.send(worker.join()).unwrap());
        assert!(matches!(done.try_recv(), Err(mpsc::TryRecvError::Empty)));
        release.send(()).unwrap();
        done.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
        joiner.join().unwrap();
        assert_eq!(f.kinds(), vec![Kind::Message]);
        f.append("owned.jsonl", &format!("{REQ}\n"));
        assert_eq!(f.kinds(), vec![Kind::Message], "no callback after join");
        let _: fn(&Arc<Tailer>) = Tailer::spawn; // Signature only: no detached test worker.
    }

    #[test]
    fn unwatch_stops_emitting_and_only_touches_watched_files() {
        let f = Fixture::new();
        f.append("a.jsonl", "");
        assert!(f.tailer.watch(&f.path("a.jsonl")));
        assert!(f.tailer.unwatch(&f.path("a.jsonl")));
        assert!(!f.tailer.is_watching(&f.path("a.jsonl")));
        f.append("a.jsonl", &format!("{TEXT}\n"));
        f.tailer.poll_once();
        assert!(f.kinds().is_empty());
        assert!(!f.tailer.unwatch(&f.path("a.jsonl")), "not watched: nothing to do");
        assert!(!f.tailer.unwatch(&std::env::temp_dir().join("outside.jsonl")));
    }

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

    fn sub_lines(model: &str) -> String {
        format!(
            "{}\n{}\n",
            r#"{"type":"api-request","sessionId":"s","querySource":"agent:builtin:Explore","params":{"model":"MODEL"}}"#.replace("MODEL", model),
            r#"{"type":"assistant","sessionId":"s","isSidechain":true,"agentId":"ab12","message":{"content":[{"type":"text","text":"found it"}]}}"#
        )
    }

    #[test]
    fn sub_agent_files_that_appear_are_followed_from_the_top_with_their_identity() {
        let f = Fixture::new();
        assert!(f.tailer.watch(&f.path("s1.jsonl")));
        f.append("s1.jsonl", &format!("{REQ}\n")); // the orchestrator's own call
        std::fs::create_dir_all(f.root.join("s1").join("subagents")).unwrap();
        f.append("s1/subagents/agent-ab12.jsonl", &sub_lines("claude-sonnet-5-5"));
        f.tailer.poll_once();
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen.len(), 3);
        let subs: Vec<_> = seen.iter().filter(|e| e.actor_id.is_some()).collect();
        assert_eq!(subs.len(), 2);
        assert!(subs.iter().all(|e| e.actor_id.as_deref() == Some("ab12")));
        assert_eq!(subs[0].model.as_deref(), Some("claude-sonnet-5-5"));
        assert_eq!(subs[0].actor.as_deref(), Some("Explore"));
        let main: Vec<_> = seen.iter().filter(|e| e.actor_id.is_none()).collect();
        assert_eq!(main.len(), 1);
        assert_eq!(main[0].actor, None);
    }

    #[test]
    fn a_sub_agent_file_that_predates_watching_is_not_replayed() {
        let f = Fixture::new();
        std::fs::create_dir_all(f.root.join("s1").join("subagents")).unwrap();
        f.append("s1/subagents/agent-old.jsonl", &sub_lines("claude-sonnet-5-5"));
        std::thread::sleep(Duration::from_millis(700));
        assert!(f.tailer.watch(&f.path("s1.jsonl")));
        f.tailer.poll_once();
        assert!(f.kinds().is_empty(), "history must not be replayed");
        f.append("s1/subagents/agent-old.jsonl", &sub_lines("claude-sonnet-5-5"));
        f.tailer.poll_once();
        assert_eq!(f.kinds().len(), 2);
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
