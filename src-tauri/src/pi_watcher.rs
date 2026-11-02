//! Finds and follows Gentle Shell session files. Unlike Claude Code there is no hook that says
//! where a session lives, so the session folders are scanned for new and recently active files.

use crate::collector::{now_ms, Sink};
use crate::linefeed::Cursor;
use crate::pi_session::PiParser;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const POLL_INTERVAL: Duration = Duration::from_millis(500);
const SCAN_EVERY_POLLS: u32 = 4;
/// Files untouched for longer than this are not picked up (and followed ones are dropped after 2x).
const ACTIVE_WINDOW_MS: u64 = 30 * 60 * 1000;
const DROP_AFTER_MS: u64 = 2 * 60 * 60 * 1000;
const MAX_FOLLOWED: usize = 150;
const MAX_DEPTH: usize = 3;

struct Followed {
    cursor: Cursor,
    parser: PiParser,
    last_growth_ms: u64,
}

pub struct PiWatcher {
    sink: Sink,
    capture_text: Arc<AtomicBool>,
    roots: Vec<PathBuf>,
    started_ms: u64,
    files: Mutex<HashMap<PathBuf, Followed>>,
}

/// `~/.gentle-shell/agent/{sessions,gentle-agents/sessions}`; the base folder can be overridden
/// with `AGENT_RADAR_GENTLE_SHELL_DIR`.
pub fn default_roots() -> Vec<PathBuf> {
    let base = std::env::var_os("AGENT_RADAR_GENTLE_SHELL_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .map(PathBuf::from)
                .unwrap_or_default()
                .join(".gentle-shell")
                .join("agent")
        });
    vec![base.join("sessions"), base.join("gentle-agents").join("sessions")]
}

fn modified_ms(path: &Path) -> Option<u64> {
    let t = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(t.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64)
}

fn created_ms(path: &Path) -> Option<u64> {
    let t: SystemTime = std::fs::metadata(path).ok()?.created().ok()?;
    Some(t.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64)
}

fn collect_jsonl(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if depth < MAX_DEPTH {
                collect_jsonl(&p, depth + 1, out);
            }
        } else if p.extension().and_then(|e| e.to_str()) == Some("jsonl") {
            out.push(p);
        }
    }
}

/// Cheap filter: skip the big `custom` lines without parsing them.
fn interesting(line: &str) -> bool {
    line.contains("\"type\":\"message\"")
        || line.contains("\"type\":\"model_change\"")
        || line.contains("\"type\":\"session\"")
}

impl PiWatcher {
    pub fn new(sink: Sink, capture_text: Arc<AtomicBool>, roots: Vec<PathBuf>) -> Arc<Self> {
        Self::with_start(sink, capture_text, roots, now_ms())
    }

    /// `started_ms` decides which files count as new: those created after it are read from the top.
    pub fn with_start(sink: Sink, capture_text: Arc<AtomicBool>, roots: Vec<PathBuf>, started_ms: u64) -> Arc<Self> {
        Arc::new(Self {
            sink,
            capture_text,
            roots,
            started_ms,
            files: Mutex::new(HashMap::new()),
        })
    }

    pub fn followed_count(&self) -> usize {
        self.files.lock().unwrap().len()
    }

    /// Looks for session files that are new or recently active and starts following them.
    pub fn scan(&self) {
        let now = now_ms();
        let mut found = Vec::new();
        for root in &self.roots {
            collect_jsonl(root, 0, &mut found);
        }
        let mut files = self.files.lock().unwrap();
        for path in found {
            if files.contains_key(&path) || files.len() >= MAX_FOLLOWED {
                continue;
            }
            let Some(modified) = modified_ms(&path) else {
                continue;
            };
            if now.saturating_sub(modified) > ACTIVE_WINDOW_MS {
                continue;
            }
            let fallback = path.file_stem().and_then(|s| s.to_str()).unwrap_or("session").to_owned();
            let mut parser = PiParser::new(&fallback);
            if path.components().any(|c| c.as_os_str() == "gentle-agents") {
                parser = parser.with_actor("subagent");
            }
            let is_new = created_ms(&path).map(|c| c >= self.started_ms).unwrap_or(false);
            let cursor = if is_new {
                Cursor::at_start()
            } else {
                // An older session: learn its provider/model/session id from the existing lines
                // without emitting history, then only follow what is appended from now on.
                let mut c = Cursor::at_start();
                for line in c.poll(&path).lines.iter().filter(|l| interesting(l)) {
                    let _ = parser.parse_line(line, now, false);
                }
                c
            };
            files.insert(path, Followed { cursor, parser, last_growth_ms: now });
        }
    }

    /// Reads whatever was appended to the followed files and emits events for it.
    pub fn follow_once(&self) {
        let now = now_ms();
        let capture = self.capture_text.load(Ordering::Relaxed);
        let mut files = self.files.lock().unwrap();
        files.retain(|_, f| now.saturating_sub(f.last_growth_ms) < DROP_AFTER_MS);
        for (path, f) in files.iter_mut() {
            let poll = f.cursor.poll(path);
            if poll.grew {
                f.last_growth_ms = now;
            }
            for line in poll.lines.iter().filter(|l| interesting(l)) {
                for ev in f.parser.parse_line(line, now, capture) {
                    (self.sink)(ev);
                }
            }
        }
    }

    pub fn spawn(self: &Arc<Self>) {
        let me = Arc::clone(self);
        std::thread::spawn(move || {
            let mut tick = 0u32;
            loop {
                if tick % SCAN_EVERY_POLLS == 0 {
                    me.scan();
                }
                tick = tick.wrapping_add(1);
                me.follow_once();
                std::thread::sleep(POLL_INTERVAL);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AgentEvent, Kind};
    use std::io::Write;

    struct Fx {
        root: PathBuf,
        seen: Arc<Mutex<Vec<AgentEvent>>>,
        capture: Arc<AtomicBool>,
        sink: Sink,
    }

    impl Fx {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("agent-radar-pi-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(root.join("sessions").join("--proj--")).unwrap();
            let seen = Arc::new(Mutex::new(Vec::new()));
            let s2 = seen.clone();
            let sink: Sink = Arc::new(move |e| s2.lock().unwrap().push(e));
            Self { root, seen, capture: Arc::new(AtomicBool::new(true)), sink }
        }
        fn watcher(&self, started_ms: u64) -> Arc<PiWatcher> {
            PiWatcher::with_start(self.sink.clone(), self.capture.clone(), vec![self.root.join("sessions")], started_ms)
        }
        fn file(&self, name: &str) -> PathBuf {
            self.root.join("sessions").join("--proj--").join(name)
        }
        fn append(&self, name: &str, s: &str) {
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(self.file(name)).unwrap();
            f.write_all(s.as_bytes()).unwrap();
        }
        fn kinds(&self) -> Vec<Kind> {
            self.seen.lock().unwrap().iter().map(|e| e.kind).collect()
        }
    }

    impl Drop for Fx {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    const SESSION: &str = r#"{"type":"session","id":"s-1","timestamp":"2026-11-02T03:00:00.000Z","cwd":"C:/p"}"#;
    const MODEL: &str = r#"{"type":"model_change","timestamp":"2026-11-02T03:00:00.000Z","provider":"openai-codex","modelId":"gpt-6.1-sol"}"#;
    const USER: &str = r#"{"type":"message","timestamp":"2026-11-02T03:00:05.000Z","message":{"role":"user","content":[{"type":"text","text":"hi"}]}}"#;

    #[test]
    fn a_file_created_after_start_is_read_from_the_top() {
        let fx = Fx::new();
        let w = fx.watcher(0); // everything counts as new
        fx.append("a.jsonl", &format!("{SESSION}\n{MODEL}\n{USER}\n"));
        w.scan();
        w.follow_once();
        assert_eq!(fx.kinds(), vec![Kind::Prompt, Kind::ModelCall]);
        assert_eq!(fx.seen.lock().unwrap()[0].session_id, "s-1");
    }

    #[test]
    fn an_older_file_is_not_replayed_but_its_context_is_learned() {
        let fx = Fx::new();
        fx.append("old.jsonl", &format!("{SESSION}\n{MODEL}\n{USER}\n"));
        let w = fx.watcher(u64::MAX); // nothing counts as new
        w.scan();
        w.follow_once();
        assert!(fx.kinds().is_empty(), "history must not be replayed");
        fx.append("old.jsonl", &format!("{USER}\n"));
        w.follow_once();
        let seen = fx.seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].session_id, "s-1");
        assert_eq!(seen[0].agent, crate::model::Agent::Codex);
    }

    #[test]
    fn sessions_under_gentle_agents_are_subagents_and_the_rest_are_not() {
        let fx = Fx::new();
        let sub_dir = fx.root.join("gentle-agents").join("sessions").join("--p--");
        std::fs::create_dir_all(&sub_dir).unwrap();
        let w = PiWatcher::with_start(
            fx.sink.clone(),
            fx.capture.clone(),
            vec![fx.root.join("sessions"), fx.root.join("gentle-agents").join("sessions")],
            0,
        );
        fx.append("main.jsonl", &format!("{SESSION}\n{MODEL}\n{USER}\n"));
        std::fs::write(sub_dir.join("sub.jsonl"), format!("{SESSION}\n{MODEL}\n{USER}\n")).unwrap();
        w.scan();
        w.follow_once();
        let seen = fx.seen.lock().unwrap();
        assert_eq!(seen.len(), 4);
        assert_eq!(seen.iter().filter(|e| e.actor.as_deref() == Some("subagent")).count(), 2);
        assert_eq!(seen.iter().filter(|e| e.actor.is_none()).count(), 2);
    }

    #[test]
    fn non_jsonl_and_long_idle_files_are_ignored() {
        let fx = Fx::new();
        fx.append("notes.txt", "hello\n");
        fx.append("stale.jsonl", &format!("{SESSION}\n"));
        let f = std::fs::File::options().write(true).open(fx.file("stale.jsonl")).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(3 * 3600)).unwrap();
        let w = fx.watcher(0);
        w.scan();
        assert_eq!(w.followed_count(), 0);
    }

    #[test]
    fn lines_split_across_writes_are_handled_and_big_custom_lines_skipped() {
        let fx = Fx::new();
        let w = fx.watcher(0);
        fx.append("a.jsonl", &format!("{SESSION}\n{MODEL}\n"));
        w.scan();
        w.follow_once();
        let (head, tail) = USER.split_at(40);
        fx.append("a.jsonl", head);
        w.follow_once();
        assert!(fx.kinds().is_empty());
        fx.append("a.jsonl", &format!("{tail}\n{{\"type\":\"custom\",\"customType\":\"x\",\"data\":{{}}}}\n"));
        w.follow_once();
        assert_eq!(fx.kinds(), vec![Kind::Prompt, Kind::ModelCall]);
    }

    #[test]
    fn the_text_switch_is_read_on_every_poll() {
        let fx = Fx::new();
        let w = fx.watcher(0);
        let reply = r#"{"type":"message","timestamp":"2026-11-02T03:00:09.000Z","message":{"role":"assistant","provider":"openai-codex","model":"m","stopReason":"stop","content":[{"type":"text","text":"done"}]}}"#;
        fx.append("a.jsonl", &format!("{SESSION}\n{MODEL}\n"));
        w.scan();
        fx.capture.store(false, Ordering::Relaxed);
        fx.append("a.jsonl", &format!("{reply}\n"));
        w.follow_once();
        fx.capture.store(true, Ordering::Relaxed);
        fx.append("a.jsonl", &format!("{reply}\n"));
        w.follow_once();
        let seen = fx.seen.lock().unwrap();
        let texts: Vec<_> = seen.iter().filter(|e| e.kind == Kind::Message).map(|e| e.text.clone()).collect();
        assert_eq!(texts, vec![None, Some("done".to_string())]);
    }
}
