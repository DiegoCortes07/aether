//! Finds and follows Gentle Shell session files. Unlike Claude Code there is no hook that says
//! where a session lives, so the session folders are scanned for new and recently active files.

use crate::collector::{now_ms, Sink};
use crate::linefeed::Cursor;
use crate::pi_session::{Lineage, PiParser};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const POLL_INTERVAL: Duration = Duration::from_millis(500);
const SCAN_EVERY_POLLS: u32 = 4;
/// Unhosted files untouched for longer than this are not picked up.
const ACTIVE_WINDOW_MS: u64 = 30 * 60 * 1000;
const DROP_AFTER_MS: u64 = 2 * 60 * 60 * 1000;
const MAX_FOLLOWED: usize = 150;
const MAX_DEPTH: usize = 3;

struct Followed {
    cursor: Cursor,
    parser: PiParser,
    last_growth_ms: u64,
    /// For a file that predates Radar: the bytes that were skipped silently (its history).
    history_until: u64,
    replayed: bool,
}

/// Upper bound for one history replay; the session header and model lines come first anyway.
const MAX_REPLAY_BYTES: u64 = 16 * 1024 * 1024;

/// `<timestamp>_<session id>.jsonl` → session id.
fn stem_session(path: &Path) -> Option<&str> {
    path.file_stem()?.to_str()?.rsplit('_').next()
}

pub struct PiWatcher {
    sink: Sink,
    capture_text: Arc<AtomicBool>,
    roots: Vec<PathBuf>,
    started_ms: u64,
    files: Mutex<HashMap<PathBuf, Followed>>,
    lineage: Mutex<HashMap<PathBuf, Lineage>>,
    /// Sessions whose history should be shown although their files predate Radar (Radar-hosted terminals).
    replay: Mutex<std::collections::HashSet<String>>,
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

/// Deserialize only the allowlisted metadata; serde skips prompt/result/thread payloads.
#[derive(serde::Deserialize)]
struct StoredMetadata { task: Lineage }

fn safe_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 160 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn task_lineage(roots: &[PathBuf]) -> HashMap<PathBuf, Lineage> {
    let mut out = HashMap::new();
    let mut conflicts = std::collections::HashSet::new();
    for root in roots {
        // Only the exact Gentle Agents session root authorizes its sibling task directory.
        if root.file_name().and_then(|s| s.to_str()) != Some("sessions") { continue; }
        let Some(base) = root.parent().filter(|p| p.file_name().and_then(|s| s.to_str()) == Some("gentle-agents")) else { continue; };
        let Ok(scope) = root.canonicalize() else { continue; };
        let Ok(entries) = std::fs::read_dir(base.join("tasks")) else { continue; };
        let mut records: Vec<_> = entries.flatten().filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("json"))
            .take(2048).collect();
        // Prefer recent records when history exceeds the bounded read budget.
        records.sort_by_key(|e| std::cmp::Reverse(e.metadata().ok().and_then(|m| m.modified().ok())));
        for entry in records.into_iter().take(128) {
            let path = entry.path();
            if entry.file_type().map(|t| !t.is_file()).unwrap_or(true) { continue; }
            if entry.metadata().map(|m| m.len() > 256 * 1024).unwrap_or(true) { continue; }
            let Ok(file) = std::fs::File::open(&path) else { continue; };
            let Ok(stored) = serde_json::from_reader::<_, StoredMetadata>(std::io::BufReader::new(std::io::Read::take(file, 256 * 1024 + 1))) else { continue; };
            let task = stored.task;
            if !safe_id(&task.id) || !safe_id(&task.parent_session_id)
                || path.file_stem().and_then(|s| s.to_str()) != Some(task.id.as_str())
                || task.agent.is_empty() || task.agent.len() > 80 || task.agent.chars().any(char::is_control)
                || task.model.len() > 256 { continue; }
            let target = Path::new(&task.session_path);
            if !target.is_absolute() { continue; }
            let Ok(target) = target.canonicalize() else { continue; };
            if !target.starts_with(&scope) || target.extension().and_then(|s| s.to_str()) != Some("jsonl") { continue; }
            if out.contains_key(&target) { conflicts.insert(target.clone()); }
            out.insert(target, task);
        }
    }
    for path in conflicts { out.remove(&path); }
    out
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
            lineage: Mutex::new(HashMap::new()),
            replay: Mutex::new(std::collections::HashSet::new()),
        })
    }

    /// Radar-hosted sessions keep running while Radar is closed. Their files then predate the
    /// watcher and are followed from the end; this asks for their earlier lines once, so the
    /// session card shows its history again. Lines already shown live are not repeated.
    pub fn replay_history(&self, session_ids: impl IntoIterator<Item = String>) {
        self.replay.lock().unwrap().extend(session_ids);
    }

    fn emit_history(&self, path: &Path, f: &mut Followed, capture: bool, task: Option<&Lineage>, now: u64) {
        use std::io::Read;
        let mut bytes = Vec::new();
        let Ok(file) = std::fs::File::open(path) else { return; };
        if file.take(f.history_until.min(MAX_REPLAY_BYTES)).read_to_end(&mut bytes).is_err() { return; }
        // Only complete lines: a trailing fragment belongs to what is followed live.
        let end = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        let fallback = path.file_stem().and_then(|s| s.to_str()).unwrap_or("session").to_owned();
        let mut parser = PiParser::new(&fallback);
        if path.components().any(|c| c.as_os_str() == "gentle-agents") {
            parser = parser.with_actor("subagent");
        }
        for line in String::from_utf8_lossy(&bytes[..end]).lines().map(str::trim).filter(|l| !l.is_empty() && interesting(l)) {
            let events = parser.parse_line(line, now, capture);
            if let Some(t) = task { let _ = parser.attach_lineage(t, now); }
            for mut ev in events {
                parser.enrich_lineage(&mut ev);
                (self.sink)(ev);
            }
        }
    }

    pub fn followed_count(&self) -> usize {
        self.files.lock().unwrap().len()
    }

    /// Looks for session files that are new or recently active and starts following them.
    pub fn scan(&self) {
        let now = now_ms();
        *self.lineage.lock().unwrap() = task_lineage(&self.roots);
        let mut found = Vec::new();
        for root in &self.roots {
            collect_jsonl(root, 0, &mut found);
        }
        let replay = self.replay.lock().unwrap().clone();
        let mut files = self.files.lock().unwrap();
        for path in found {
            if files.contains_key(&path) || files.len() >= MAX_FOLLOWED {
                continue;
            }
            let Some(modified) = modified_ms(&path) else {
                continue;
            };
            if now.saturating_sub(modified) > ACTIVE_WINDOW_MS
                && !stem_session(&path).is_some_and(|id| replay.contains(id)) {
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
            let history_until = if is_new { 0 } else { cursor.offset() };
            files.insert(path, Followed { cursor, parser, last_growth_ms: now, history_until, replayed: false });
        }
    }

    /// Reads whatever was appended to the followed files and emits events for it.
    pub fn follow_once(&self) {
        let now = now_ms();
        let capture = self.capture_text.load(Ordering::Relaxed);
        let lineage = self.lineage.lock().unwrap().clone();
        let replay = self.replay.lock().unwrap().clone();
        let mut files = self.files.lock().unwrap();
        files.retain(|path, f| now.saturating_sub(f.last_growth_ms) < DROP_AFTER_MS
            || stem_session(path).is_some_and(|id| replay.contains(id))
            || f.parser.session_id().is_some_and(|id| replay.contains(id)));
        for (path, f) in files.iter_mut() {
            let task = path.canonicalize().ok().and_then(|p| lineage.get(&p));
            if !f.replayed && f.history_until > 0 && !replay.is_empty()
                && (stem_session(path).is_some_and(|s| replay.contains(s)) || f.parser.session_id().is_some_and(|s| replay.contains(s))) {
                f.replayed = true;
                self.emit_history(path, f, capture, task, now);
            }
            if let Some(update) = task.and_then(|t| f.parser.attach_lineage(t, now)) {
                (self.sink)(update);
            }
            let poll = f.cursor.poll(path);
            if poll.grew {
                f.last_growth_ms = now;
            }
            for line in poll.lines.iter().filter(|l| interesting(l)) {
                let events = f.parser.parse_line(line, now, capture);
                if let Some(update) = task.and_then(|t| f.parser.attach_lineage(t, now)) {
                    (self.sink)(update);
                }
                for mut ev in events {
                    // The first message can establish the provider. Enrich that same batch too.
                    f.parser.enrich_lineage(&mut ev);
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
    fn a_hosted_session_replays_its_history_once_without_repeating_live_lines() {
        let fx = Fx::new();
        let id = "11111111-2222-4333-8444-555555555555";
        let name = format!("2026-11-02T03-00-00-000Z_{id}.jsonl");
        let other = "2026-11-02T03-00-00-000Z_99999999-2222-4333-8444-555555555555.jsonl";
        let header = SESSION.replace("s-1", id);
        fx.append(&name, &format!("{header}
{MODEL}
{USER}
"));
        fx.append(other, &format!("{SESSION}
{MODEL}
{USER}
"));
        // Both files predate Radar: they are followed from their end, history stays silent.
        let w = fx.watcher(u64::MAX);
        w.scan(); w.follow_once();
        assert!(fx.kinds().is_empty());
        let live = r#"{"type":"message","timestamp":"2026-11-02T03:00:09.000Z","message":{"role":"user","content":[{"type":"text","text":"LIVE_LINE"}]}}"#;
        fx.append(&name, &format!("{live}
"));
        w.follow_once();
        assert_eq!(fx.seen.lock().unwrap().len(), 2, "the live prompt (and its model call) only");
        // Radar learns this session belongs to one of its hosted terminals: its history is replayed once.
        w.replay_history([id.to_owned()]);
        w.follow_once();
        let seen = fx.seen.lock().unwrap().clone();
        let prompts: Vec<_> = seen.iter().filter(|e| e.kind == Kind::Prompt).filter_map(|e| e.text.clone()).collect();
        assert_eq!(prompts, ["LIVE_LINE", "hi"], "history arrives once, the live line is not repeated");
        assert!(seen.iter().all(|e| e.session_id == id), "the other, unrequested session stays silent");
        w.follow_once();
        w.replay_history([id.to_owned()]);
        w.follow_once();
        assert_eq!(fx.seen.lock().unwrap().len(), seen.len(), "a second request does not replay again");
    }

    #[test]
    fn idle_hosted_history_is_discovered_and_not_replayed_after_retention() {
        let fx = Fx::new();
        let name = "2026-11-02T03-00-00-000Z_s-1.jsonl";
        fx.append(name, &format!("{SESSION}\n{MODEL}\n{USER}\n"));
        fx.append("unhosted.jsonl", &format!("{SESSION}\n{MODEL}\n{USER}\n"));
        for file in [name, "unhosted.jsonl"] {
            std::fs::File::options().write(true).open(fx.file(file)).unwrap()
                .set_modified(SystemTime::now() - Duration::from_secs(3 * 3600)).unwrap();
        }
        let w = fx.watcher(u64::MAX);
        w.scan(); w.follow_once();
        assert_eq!(w.followed_count(), 0, "unrequested stale files stay ignored");
        w.replay_history(["s-1".to_string()]);
        w.scan(); w.follow_once();
        assert_eq!(w.followed_count(), 1, "hosted file bypasses the active window only");
        {
            let seen = fx.seen.lock().unwrap();
            assert_eq!(seen.iter().filter_map(|e| e.text.as_deref()).collect::<Vec<_>>(), ["hi"]);
            assert!(seen.iter().all(|e| e.session_id == "s-1"));
        }
        let count = fx.seen.lock().unwrap().len();
        // Simulate retention elapsing without a multi-hour test delay.
        for f in w.files.lock().unwrap().values_mut() {
            f.last_growth_ms = now_ms().saturating_sub(DROP_AFTER_MS + 1);
        }
        w.follow_once(); w.scan(); w.follow_once();
        assert_eq!(w.followed_count(), 1, "linked idle files stay followed");
        assert_eq!(fx.seen.lock().unwrap().len(), count, "idle retention must not duplicate history");
        fx.append(name, &format!("{USER}\n"));
        w.follow_once();
        assert_eq!(fx.seen.lock().unwrap().len(), count + 2, "new live prompt still followed");
    }

    #[test]
    fn authoritative_lineage_arrives_late_without_replaying_text() {
        let fx = Fx::new();
        let sub = fx.root.join("gentle-agents/sessions");
        let tasks = fx.root.join("gentle-agents/tasks");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&tasks).unwrap();
        let child = sub.join("child.jsonl");
        std::fs::write(&child, format!("{SESSION}\n{MODEL}\n{USER}\n")).unwrap();
        let w = PiWatcher::with_start(fx.sink.clone(), fx.capture.clone(),
            vec![fx.root.join("sessions"), sub], 0);
        w.scan(); w.follow_once();
        assert_eq!(fx.kinds(), vec![Kind::Prompt, Kind::ModelCall]);
        fx.capture.store(false, Ordering::Relaxed);
        std::fs::write(tasks.join("task-1.json"), serde_json::json!({"task": {
            "id":"task-1", "agent":"verify", "parentSessionId":"parent",
            "sessionPath":child, "model":"declared-fallback"
        }, "thread":{"items":[]}}).to_string()).unwrap();
        w.scan(); w.follow_once(); w.scan(); w.follow_once();
        let seen = fx.seen.lock().unwrap();
        assert_eq!(seen.len(), 3, "one metadata event, never replay conversation");
        let update = serde_json::to_value(&seen[2]).unwrap();
        assert_eq!(update["parentSessionId"], "parent");
        assert_eq!(update["sessionId"], "s-1");
        assert_eq!(update["actor"], "verify");
        assert_eq!(update["actorId"], "task-1");
        assert_eq!(update["model"], "gpt-6.1-sol");
        assert_eq!(update["source"], "gentle-shell");
        assert!(update.get("text").is_none());
    }

    #[test]
    fn nested_siblings_keep_real_ids_roles_models_and_privacy() {
        let fx = Fx::new();
        fx.capture.store(false, Ordering::Relaxed);
        let sub = fx.root.join("gentle-agents/sessions");
        let tasks = fx.root.join("gentle-agents/tasks");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&tasks).unwrap();
        for (id, parent, role, model) in [("child-a", "root", "work", "actual"),
            ("child-b", "root", "verify", "actual"), ("grandchild", "child-a", "verify", "")] {
            let path = sub.join(format!("{id}.jsonl"));
            std::fs::write(&path, format!("{{\"type\":\"session\",\"id\":\"{id}\"}}\n{{\"type\":\"model_change\",\"provider\":\"anthropic\"{}}}\n{USER}\n",
                if model.is_empty() { String::new() } else { format!(",\"modelId\":\"{model}\"") })).unwrap();
            std::fs::write(tasks.join(format!("{id}.json")), serde_json::json!({"task": {
                "id":id, "agent":role, "parentSessionId":parent, "sessionPath":path, "model":"fallback"
            }}).to_string()).unwrap();
        }
        let w = PiWatcher::with_start(fx.sink.clone(), fx.capture.clone(),
            vec![fx.root.join("sessions"), sub], 0);
        w.scan(); w.follow_once(); w.follow_once();
        // The parent may appear later; lineage does not depend on its discovery order.
        fx.append("root.jsonl", &format!("{{\"type\":\"session\",\"id\":\"root\"}}\n{MODEL}\n{USER}\n"));
        w.scan(); w.follow_once();
        let seen = fx.seen.lock().unwrap();
        assert_eq!(seen.len(), 11);
        for (id, parent, role, model) in [("child-a", "root", "work", "actual"),
            ("child-b", "root", "verify", "actual"), ("grandchild", "child-a", "verify", "fallback")] {
            let events: Vec<_> = seen.iter().filter(|e| e.session_id == id).collect();
            assert_eq!(events.iter().map(|e| e.kind).collect::<Vec<_>>(), vec![Kind::SessionStart, Kind::Prompt, Kind::ModelCall]);
            assert!(events.iter().all(|e| e.parent_session_id.as_deref() == Some(parent)
                && e.actor_id.as_deref() == Some(id) && e.actor.as_deref() == Some(role)
                && e.model.as_deref() == Some(model) && e.text.is_none()
                && e.agent == crate::model::Agent::Claude));
        }
        assert!(seen.iter().filter(|e| e.session_id == "root").all(|e| e.parent_session_id.is_none() && e.actor_id.is_none()));
        assert!(seen.iter().all(|e| e.text.is_none()));
    }

    #[test]
    fn bootstrap_links_without_history_and_actual_model_replaces_fallback() {
        let fx = Fx::new();
        let sub = fx.root.join("gentle-agents/sessions");
        let tasks = fx.root.join("gentle-agents/tasks");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&tasks).unwrap();
        let child = sub.join("child.jsonl");
        std::fs::write(&child, format!("{SESSION}\n{{\"type\":\"model_change\",\"provider\":\"openai-codex\"}}\n{USER}\n")).unwrap();
        std::fs::write(tasks.join("task.json"), serde_json::json!({"task": {
            "id":"task", "agent":"work", "parentSessionId":"parent", "sessionPath":child, "model":"fallback"
        }}).to_string()).unwrap();
        let w = PiWatcher::with_start(fx.sink.clone(), fx.capture.clone(), vec![sub], u64::MAX);
        w.scan(); w.follow_once(); w.follow_once();
        {
            let seen = fx.seen.lock().unwrap();
            assert_eq!(seen.len(), 1);
            assert_eq!(seen[0].kind, Kind::SessionStart);
            assert_eq!(seen[0].model.as_deref(), Some("fallback"));
            assert!(seen[0].text.is_none());
        }
        let mut file = std::fs::OpenOptions::new().append(true).open(child).unwrap();
        writeln!(file, "{MODEL}\n{USER}").unwrap();
        w.follow_once();
        let seen = fx.seen.lock().unwrap();
        assert_eq!(seen.len(), 3);
        assert_eq!(seen[2].model.as_deref(), Some("gpt-6.1-sol"));
        assert_eq!(seen[2].actor_id.as_deref(), Some("task"));
        assert_eq!(seen[2].parent_session_id.as_deref(), Some("parent"));
    }

    #[test]
    fn missing_or_invalid_headers_and_invalid_task_metadata_stay_unmatched() {
        for (header, parent, record_id, role) in [
            ("", "parent", "task", "work"),
            ("{\"type\":\"session\",\"id\":\"\"}", "parent", "task", "work"),
            (SESSION, "s-1", "task", "work"),
            (SESSION, "parent", "wrong-filename", "work"),
            (SESSION, "parent", "task", ""),
        ] {
            let fx = Fx::new();
            let sub = fx.root.join("gentle-agents/sessions");
            let tasks = fx.root.join("gentle-agents/tasks");
            std::fs::create_dir_all(&sub).unwrap();
            std::fs::create_dir_all(&tasks).unwrap();
            let child = sub.join("child.jsonl");
            std::fs::write(&child, format!("{header}\n{MODEL}\n{USER}\n")).unwrap();
            std::fs::write(tasks.join("task.json"), serde_json::json!({"task": {
                "id":record_id, "agent":role, "parentSessionId":parent,
                "sessionPath":child, "model":"fallback"
            }}).to_string()).unwrap();
            let w = PiWatcher::with_start(fx.sink.clone(), fx.capture.clone(), vec![sub], 0);
            w.scan(); w.follow_once(); w.scan(); w.follow_once();
            let seen = fx.seen.lock().unwrap();
            assert_eq!(seen.len(), 2);
            assert_eq!(seen[0].kind, Kind::Prompt);
            assert_eq!(seen[1].kind, Kind::ModelCall);
            assert!(seen.iter().all(|e| e.parent_session_id.is_none() && e.actor_id.is_none()));
        }
    }

    #[test]
    fn malformed_unmatched_and_conflicting_records_never_link_sessions() {
        let fx = Fx::new();
        let sub = fx.root.join("gentle-agents/sessions");
        let tasks = fx.root.join("gentle-agents/tasks");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&tasks).unwrap();
        fx.append("main.jsonl", &format!("{SESSION}\n{MODEL}\n{USER}\n"));
        let child = sub.join("child.jsonl");
        std::fs::write(&child, format!("{SESSION}\n{MODEL}\n{USER}\n")).unwrap();
        std::fs::write(tasks.join("bad.json"), "not json").unwrap();
        for (id, target, parent) in [("outside", fx.file("main.jsonl"), "parent"),
            ("missing", sub.join("missing.jsonl"), "parent"), ("self", child.clone(), "s-1"),
            ("conflict", child.clone(), "other")] {
            std::fs::write(tasks.join(format!("{id}.json")), serde_json::json!({"task": {
                "id":id, "agent":"work", "parentSessionId":parent, "sessionPath":target, "model":"x"
            }}).to_string()).unwrap();
        }
        let w = PiWatcher::with_start(fx.sink.clone(), fx.capture.clone(), vec![fx.root.join("sessions"), sub], 0);
        w.scan(); w.follow_once(); w.scan(); w.follow_once();
        let seen = fx.seen.lock().unwrap();
        assert_eq!(seen.len(), 4);
        assert!(seen.iter().all(|e| e.parent_session_id.is_none() && e.actor_id.is_none()));
    }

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
