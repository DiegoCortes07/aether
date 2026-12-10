//! Finds and follows Gentle Shell session files. Unlike Claude Code there is no hook that says
//! where a session lives, so the session folders are scanned for new and recently active files.

use crate::collector::{now_ms, Sink};
use crate::linefeed::Cursor;
use crate::model::Kind;
use crate::pi_session::{Lineage, PiParser};
use std::collections::{HashMap, HashSet};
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
    metadata_only: bool,
    retained: Option<(u64, Kind)>,
    lineage_announced: bool,
}

/// Upper bound for one history replay; the session header and model lines come first anyway.
const MAX_REPLAY_BYTES: u64 = 16 * 1024 * 1024;

/// `<timestamp>_<session id>.jsonl` → session id.
fn stem_session(path: &Path) -> Option<&str> {
    path.file_stem()?.to_str()?.rsplit('_').next()
}

#[derive(Clone, Default)]
struct LineageIndex {
    valid: HashMap<PathBuf, Lineage>,
    /// Only competing validated task records with different parents can revoke an existing link.
    disputed: HashSet<PathBuf>,
}

pub struct PiWatcher {
    sink: Sink,
    capture_text: Arc<AtomicBool>,
    roots: Vec<PathBuf>,
    started_ms: u64,
    files: Mutex<HashMap<PathBuf, Followed>>,
    lineage: Mutex<LineageIndex>,
    /// Task files already read, by path: `task_lineage` re-reads only those that changed.
    task_reads: Mutex<HashMap<PathBuf, TaskRead>>,
    /// Sessions whose history should be shown although their files predate Radar (Radar-hosted terminals).
    replay: Mutex<HashSet<String>>,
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

pub(crate) fn modified_ms(path: &Path) -> Option<u64> {
    let t = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(t.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64)
}

fn created_ms(path: &Path) -> Option<u64> {
    let t: SystemTime = std::fs::metadata(path).ok()?.created().ok()?;
    Some(t.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64)
}

pub(crate) fn collect_jsonl(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        // The listing already says what an entry is; only a link needs a lookup to see where it points.
        let is_dir = match entry.file_type() { Ok(t) if !t.is_symlink() => t.is_dir(), _ => p.is_dir() };
        if is_dir {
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

// Admit larger ignored thread payloads without increasing the previous total byte allowance.
const MAX_TASK_METADATA_BYTES: u64 = 1024 * 1024;
const TASK_METADATA_SCAN_BYTES: u64 = 32 * 1024 * 1024;

/// What one task file gave the last time it was read; it stands while the file keeps the same length and
/// modification time.
#[derive(Clone)]
struct TaskRead {
    len: u64,
    modified: SystemTime,
    /// Bytes the read consumed, charged to the scan budget again when the answer is reused.
    read: u64,
    /// False when the read was cut by a limit or the file grew while it was read.
    complete: bool,
    task: Option<Lineage>,
}

/// Reads a task file under the scan budget: only the allowlisted metadata is kept.
fn read_task(path: &Path, remaining_bytes: u64) -> Option<(u64, bool, Option<Lineage>)> {
    let file = std::fs::File::open(path).ok()?;
    // Bound the underlying reader (before buffering), including a growth-detection byte
    // when the shared budget permits it. Charge malformed inputs and read-ahead too.
    let limit = (MAX_TASK_METADATA_BYTES + 1).min(remaining_bytes);
    let mut reader = std::io::BufReader::new(std::io::Read::take(file, limit));
    let parsed = serde_json::from_reader::<_, StoredMetadata>(&mut reader);
    let read = limit - reader.get_ref().limit();
    let complete = read <= MAX_TASK_METADATA_BYTES
        && reader.get_ref().get_ref().metadata().map(|m| m.len() <= limit).unwrap_or(false);
    Some((read, complete, parsed.ok().map(|stored| stored.task)))
}

/// `cache` keeps what each task file gave, so a scan only reads the files that changed since the last one. A reused
/// answer is charged the bytes its read took, so the budget admits exactly the records a fresh read would.
fn task_lineage(roots: &[PathBuf], cache: &mut HashMap<PathBuf, TaskRead>) -> LineageIndex {
    let mut remaining_bytes = TASK_METADATA_SCAN_BYTES;
    let mut out = HashMap::<PathBuf, Lineage>::new();
    let mut conflicts = HashSet::new();
    let mut disputed = HashSet::new();
    let mut kept = HashMap::new();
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
            let Ok(metadata) = entry.metadata() else { continue; };
            if metadata.len() > MAX_TASK_METADATA_BYTES { continue; }
            if metadata.len() > remaining_bytes || remaining_bytes == 0 { break; }
            let modified = metadata.modified().ok();
            let reused = cache.remove(&path).filter(|r| r.len == metadata.len() && Some(r.modified) == modified);
            let (read, complete, task) = match reused {
                Some(r) => (r.read, r.complete, r.task),
                None => {
                    let Some(fresh) = read_task(&path, remaining_bytes) else { continue; };
                    fresh
                }
            };
            remaining_bytes = remaining_bytes.saturating_sub(read);
            if let Some(modified) = modified {
                kept.insert(path.clone(), TaskRead { len: metadata.len(), modified, read, complete, task: task.clone() });
            }
            if !complete { continue; }
            let Some(task) = task else { continue; };
            let target = Path::new(&task.session_path);
            let canon_target = if target.is_absolute() { target.canonicalize().ok() } else { None };
            if !safe_id(&task.id) || !safe_id(&task.parent_session_id)
                || path.file_stem().and_then(|s| s.to_str()) != Some(task.id.as_str())
                || task.agent.is_empty() || task.agent.len() > 80 || task.agent.chars().any(char::is_control)
                || task.model.len() > 256 {
                if let Some(t) = canon_target { conflicts.insert(t); }
                continue;
            }
            let Some(target) = canon_target else { continue; };
            if !target.starts_with(&scope) || target.extension().and_then(|s| s.to_str()) != Some("jsonl") {
                conflicts.insert(target);
                continue;
            }
            if let Some(prior) = out.get(&target) {
                // Gentle Agents reuses one worker session for several tasks of the same parent: that is one link,
                // kept from the newest record (read first). Only records naming different parents conflict.
                if prior.parent_session_id == task.parent_session_id { continue; }
                disputed.insert(target.clone());
                conflicts.insert(target.clone());
            }
            out.insert(target, task);
        }
    }
    for path in &conflicts { out.remove(path); }
    // Files that left the 128 newest are forgotten; a later scan reads them again if they come back.
    *cache = kept;
    LineageIndex { valid: out, disputed }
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
            lineage: Mutex::new(LineageIndex::default()),
            task_reads: Mutex::new(HashMap::new()),
            replay: Mutex::new(HashSet::new()),
        })
    }

    /// Radar-hosted sessions keep running while Radar is closed. Their files then predate the
    /// watcher and are followed from the end; this asks for their earlier lines once, so the
    /// session card shows its history again. Lines already shown live are not repeated.
    pub fn replay_history(&self, session_ids: impl IntoIterator<Item = String>) {
        self.replay.lock().unwrap().extend(session_ids);
    }

    fn emit_history(&self, path: &Path, history_until: u64, capture: bool, task: Option<&Lineage>, now: u64) {
        use std::io::Read;
        let mut bytes = Vec::new();
        let Ok(file) = std::fs::File::open(path) else { return; };
        if file.take(history_until.min(MAX_REPLAY_BYTES)).read_to_end(&mut bytes).is_err() { return; }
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
        let index = task_lineage(&self.roots, &mut self.task_reads.lock().unwrap());
        let task_parents: HashSet<_> = index.valid.values().map(|task| task.parent_session_id.as_str()).collect();
        let mut found = Vec::new();
        for root in &self.roots {
            collect_jsonl(root, 0, &mut found);
        }
        let replay = self.replay.lock().unwrap().clone();
        let mut files = self.files.lock().unwrap();
        let mut found: Vec<_> = found.into_iter().filter(|path| !files.contains_key(path))
            .filter_map(|path| modified_ms(&path).map(|ms| (now.saturating_sub(ms) > ACTIVE_WINDOW_MS, ms, path)))
            .collect();
        // Retained parents must not displace active sessions in this scan.
        found.sort_by_key(|(stale, ms, _)| (*stale, std::cmp::Reverse(*ms)));
        for (stale, modified, path) in found {
            if files.len() >= MAX_FOLLOWED { break; }
            let retained_parent = stale && stem_session(&path).is_some_and(|id| task_parents.contains(id));
            let retained_child = stale && path.canonicalize().ok().is_some_and(|p| index.valid.contains_key(&p));
            let hosted = stem_session(&path).is_some_and(|id| replay.contains(id));
            if stale && !retained_parent && !retained_child && !hosted { continue; }
            let metadata_only = stale && !hosted;
            let fallback = path.file_stem().and_then(|s| s.to_str()).unwrap_or("session").to_owned();
            let mut parser = PiParser::new(&fallback);
            if path.components().any(|c| c.as_os_str() == "gentle-agents") {
                parser = parser.with_actor("subagent");
            }
            // The stem is only a lookup hint; the header must confirm the task's parent ID.
            let is_new = !metadata_only && created_ms(&path).map(|c| c >= self.started_ms).unwrap_or(false);
            let mut retained = None;
            let cursor = if is_new {
                Cursor::at_start()
            } else {
                // An older session: learn its provider/model/session id from the existing lines
                // without emitting history, then only follow what is appended from now on.
                let mut c = Cursor::at_start();
                let mut last = None;
                for line in c.poll(&path).lines.iter().filter(|l| interesting(l)) {
                    for event in parser.parse_line(line, if metadata_only { modified } else { now }, false) {
                        last = Some((event.ts, event.kind));
                    }
                }
                if metadata_only {
                    // Do not feed an unread historical tail into the live stream or infer its state.
                    if std::fs::metadata(&path).map_or(true, |m| m.len() != c.offset()) { continue; }
                    let (at, kind) = last.unwrap_or((modified, Kind::SessionStart));
                    let kind = if retained_child && kind == Kind::TurnEnd { Kind::TurnEnd } else { Kind::SessionStart };
                    retained = Some((at, kind));
                }
                c
            };
            if retained_parent && !retained_child && parser.session_id() != stem_session(&path) { continue; }
            let history_until = if is_new { 0 } else { cursor.offset() };
            files.insert(path, Followed { cursor, parser, last_growth_ms: now, history_until, replayed: false,
                metadata_only, retained, lineage_announced: false });
        }
        *self.lineage.lock().unwrap() = index;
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

        // Publish main sessions first so linked children can resolve their projects.
        let mut order: Vec<PathBuf> = files.keys().cloned().collect();
        order.sort_by_key(|p| files.get(p).is_some_and(|f| f.parser.is_subagent()));

        for path in order {
            let canon = path.canonicalize().ok();
            let task = canon.as_ref().and_then(|p| lineage.valid.get(p));
            let disputed = canon.as_ref().is_some_and(|p| lineage.disputed.contains(p));
            let mut pending = Vec::new();
            let mut parent_id: Option<String> = None;

            {
                let Some(f) = files.get_mut(&path) else { continue; };
                if !f.replayed && f.history_until > 0 && !replay.is_empty()
                    && (stem_session(&path).is_some_and(|s| replay.contains(s)) || f.parser.session_id().is_some_and(|s| replay.contains(s))) {
                    f.replayed = true;
                    let until = f.history_until;
                    self.emit_history(&path, until, capture, task, now);
                }
                if disputed {
                    let revocation = f.parser.revoke_lineage(now);
                    if f.lineage_announced { pending.extend(revocation); }
                    f.lineage_announced = false;
                } else if let Some(task) = task {
                    let _ = f.parser.attach_lineage(task, now);
                }
                if let Some((at, kind)) = f.retained.take() {
                    if let Some(snapshot) = f.parser.retained_snapshot(at, kind) {
                        pending.push(snapshot);
                        f.lineage_announced = f.parser.parent_session_id().is_some();
                    }
                }
                let poll = f.cursor.poll(&path);
                if poll.grew {
                    f.last_growth_ms = now;
                }
                for line in poll.lines.iter().filter(|l| interesting(l)) {
                    let events = f.parser.parse_line(line, now, capture);
                    if let Some(task) = task { let _ = f.parser.attach_lineage(task, now); }
                    if !events.is_empty() && !f.lineage_announced {
                        if let Some(update) = f.parser.lineage_update(now) {
                            pending.push(update);
                            f.lineage_announced = true;
                        }
                    }
                    for mut ev in events {
                        // The first message can establish the provider. Enrich that same batch too.
                        f.parser.enrich_lineage(&mut ev);
                        pending.push(ev);
                    }
                }
                // A header by itself is not provider evidence: let a following model record
                // win before emitting the first attributed event, including across poll boundaries.
                if !f.lineage_announced && f.parser.has_transcript_provider() {
                    if let Some(update) = f.parser.lineage_update(now) {
                        pending.push(update);
                        f.lineage_announced = true;
                    }
                }
                if !pending.is_empty() {
                    parent_id = f.parser.parent_session_id().map(str::to_owned);
                }
            }

            if let Some(pid) = parent_id {
                let mut ancestors = Vec::new();
                let mut cursor_pid = Some(pid);
                let mut visited = HashSet::new();
                while let Some(cur) = cursor_pid {
                    if !visited.insert(cur.clone()) { break; }
                    let found = files.iter_mut().find(|(_, pf)| pf.parser.session_id() == Some(cur.as_str()));
                    let Some((p_path, pf)) = found else { break; };
                    let next_pid = pf.parser.parent_session_id().map(str::to_owned);
                    if !pf.metadata_only && !pf.replayed && pf.history_until > 0 {
                        pf.replayed = true;
                        let p_canon = p_path.canonicalize().ok();
                        let p_task = p_canon.as_ref().and_then(|p| lineage.valid.get(p)).cloned();
                        ancestors.push((p_path.clone(), pf.history_until, p_task));
                    }
                    cursor_pid = next_pid;
                }
                for (p_path, p_until, p_task) in ancestors.into_iter().rev() {
                    self.emit_history(&p_path, p_until, capture, p_task.as_ref(), now);
                }
            }

            for ev in pending {
                (self.sink)(ev);
            }
        }
    }

    /// Legacy detached reader: remains alive until process exit.
    pub fn spawn(self: &Arc<Self>) {
        self.spawn_owned().detach();
    }

    /// Own stop/join; the initial scan and subsequent scan cadence are unchanged.
    pub fn spawn_owned(self: &Arc<Self>) -> crate::observer::ReaderWorker {
        let me = Arc::clone(self);
        let mut tick = 0u32;
        crate::observer::ReaderWorker::spawn(POLL_INTERVAL, false, move || {
            if tick % SCAN_EVERY_POLLS == 0 {
                me.scan();
            }
            tick = tick.wrapping_add(1);
            me.follow_once();
        })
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
    fn t2_lineage_requires_a_child_specific_link() {
        use crate::model::Agent;
        let fx = Fx::new();
        let sub = fx.root.join("gentle-agents/sessions");
        std::fs::create_dir_all(&sub).unwrap();
        let parent = SESSION.replace("s-1", "main");
        let spawn = r#"{"type":"message","message":{"role":"assistant","provider":"openai-codex","model":"gpt-6.1-sol","stopReason":"toolUse","content":[{"type":"toolCall","id":"call-1","name":"subagent_run","arguments":{"agent":"explore"}}]}}"#;
        fx.append("main.jsonl", &format!("{parent}\n{MODEL}\n{USER}\n{spawn}\n"));
        let agy = MODEL.replace("openai-codex", "antigravity").replace("gpt-6.1-sol", "gemini-fixture");
        let child = SESSION.replace("s-1", "unlinked");
        std::fs::write(sub.join("unlinked.jsonl"), format!("{child}\n{agy}\n{USER}\n")).unwrap();
        let independent = SESSION.replace("s-1", "independent");
        fx.append("independent.jsonl", &format!("{independent}\n{agy}\n{USER}\n"));
        let w = PiWatcher::with_start(fx.sink.clone(), fx.capture.clone(), vec![fx.root.join("sessions"), sub], 0);
        w.scan();
        w.follow_once();
        let events = fx.seen.lock().unwrap();
        for id in ["unlinked", "independent"] {
            let observed: Vec<_> = events.iter().filter(|e| e.session_id == id)
                .map(|e| (e.kind, e.agent, e.parent_session_id.as_deref())).collect();
            assert_eq!(observed, [(Kind::Prompt, Agent::Agy, None), (Kind::ModelCall, Agent::Agy, None)], "{id}");
        }
        let tree = crate::aether::agents::fixture_tree(&events, now_ms());
        let roots = tree["orchestrators"].as_array().unwrap();
        assert!(roots.iter().any(|r| r["sessionId"] == "independent" && r["subagents"] == serde_json::json!([])), "{tree}");
        assert!(roots.iter().any(|r| r["sessionId"] == "unlinked"), "{tree}");
    }

    #[test]
    fn t2_lineage_explicit_links_keep_provider_and_inherit_project() {
        use crate::model::Agent;
        let fx = Fx::new();
        let sub = fx.root.join("gentle-agents/sessions");
        let tasks = fx.root.join("gentle-agents/tasks");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&tasks).unwrap();
        for (id, project) in [("root-a", "C:/p-a"), ("root-b", "C:/p-b")] {
            let header = SESSION.replace("s-1", id).replace("C:/p", project);
            fx.append(&format!("fixture_{id}.jsonl"), &format!("{header}\n{MODEL}\n{USER}\n"));
        }
        // The real scan must find this known parent even though no further writes wake it up.
        std::fs::File::options().write(true).open(fx.file("fixture_root-a.jsonl")).unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(3 * 3600)).unwrap();
        let cases = [
            ("kid-a", "root-a", "antigravity", "gemini-fixture", Agent::Agy, "C:/p-a"),
            ("kid-b", "root-b", "deepseek", "deepseek-fixture", Agent::Deepseek, "C:/p-b"),
            ("kid-c", "root-b", "antigravity", "gemini-other", Agent::Agy, "C:/p-b"),
        ];
        for (id, parent, provider, model, _, _) in cases {
            let path = sub.join(format!("{id}.jsonl"));
            let header = serde_json::json!({"type":"session", "id":id});
            let model_line = serde_json::json!({"type":"model_change", "provider":provider, "modelId":model});
            let finish = serde_json::json!({"type":"message", "message":{
                "role":"assistant", "provider":provider, "model":model, "stopReason":"stop", "content":[]
            }});
            std::fs::write(&path, format!("{header}\n{model_line}\n{USER}\n{finish}\n")).unwrap();
            std::fs::write(tasks.join(format!("{id}.json")), serde_json::json!({"task":{
                "id":id, "agent":"worker", "parentSessionId":parent, "sessionPath":path,
                "model":format!("{provider}/{model}")
            }}).to_string()).unwrap();
        }
        let w = PiWatcher::with_start(fx.sink.clone(), fx.capture.clone(), vec![fx.root.join("sessions"), sub], 0);
        w.scan();
        w.follow_once();
        let events = fx.seen.lock().unwrap();
        let rows = crate::assistant::session_rows_with_actors(&events);
        for (id, parent, _, model, agent, project) in cases {
            let own: Vec<_> = events.iter().filter(|e| e.session_id == id).collect();
            assert!(own.iter().any(|e| e.kind == Kind::TurnEnd), "{id} fixture did not finish its turn");
            assert!(own.iter().all(|e| e.parent_session_id.as_deref() == Some(parent) && e.agent == agent), "{id}");
            let row = rows.iter().find(|r| r.id == id).unwrap();
            assert_eq!(row.parent.as_deref(), Some(parent), "{id}");
            assert_eq!(row.model.as_deref(), Some(model), "{id}");
            assert_eq!(row.project, Some(crate::assistant::norm(project)), "{id}");
        }
        let tree = crate::aether::agents::fixture_tree(&events, now_ms());
        let roots = tree["orchestrators"].as_array().unwrap();
        assert_eq!(roots.len(), 2, "{tree}");
        for (parent, project, expected) in [("root-a", "p-a", vec!["kid-a"]), ("root-b", "p-b", vec!["kid-b", "kid-c"])] {
            let root = roots.iter().find(|r| r["sessionId"] == parent).unwrap();
            assert_eq!(root["project"], project);
            let mut children: Vec<_> = root["subagents"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
            children.sort_unstable();
            assert_eq!(children, expected);
        }
    }

    fn t2_task(tasks: &Path, id: &str, parent: &str, child: &Path, model: &str) {
        std::fs::write(tasks.join(format!("{id}.json")), serde_json::json!({"task":{
            "id":id, "agent":"worker", "parentSessionId":parent, "sessionPath":child, "model":model
        }}).to_string()).unwrap();
    }

    fn t2_mark_stale(path: &Path) {
        std::fs::File::options().write(true).open(path).unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(3 * 3600)).unwrap();
    }

    #[test]
    fn t2_lineage_evicted_parent_does_not_replay_historical_prompts() {
        let fx = Fx::new();
        let sub = fx.root.join("gentle-agents/sessions");
        let tasks = fx.root.join("gentle-agents/tasks");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&tasks).unwrap();
        fx.append("fixture_s-1.jsonl", &format!("{SESSION}\n{MODEL}\n{USER}\n"));
        let w = PiWatcher::with_start(fx.sink.clone(), fx.capture.clone(), vec![fx.root.join("sessions"), sub.clone()], 0);
        w.scan(); w.follow_once();
        let original = fx.seen.lock().unwrap()[0].id.clone();
        t2_mark_stale(&fx.file("fixture_s-1.jsonl"));
        for f in w.files.lock().unwrap().values_mut() { f.last_growth_ms = now_ms().saturating_sub(DROP_AFTER_MS + 1); }
        w.follow_once();
        assert_eq!(w.followed_count(), 0);
        let path = sub.join("child.jsonl");
        std::fs::write(&path, format!("{{\"type\":\"session\",\"id\":\"child\"}}\n{MODEL}\n{USER}\n")).unwrap();
        t2_task(&tasks, "task-child", "s-1", &path, "openai-codex/gpt-fixture");
        w.scan(); w.follow_once(); w.scan(); w.follow_once();
        let events = fx.seen.lock().unwrap();
        let prompts: Vec<_> = events.iter().filter(|e| e.session_id == "s-1" && e.kind == Kind::Prompt).map(|e| e.id.as_str()).collect();
        assert_eq!(prompts, [original], "must not reissue a historical prompt under a new id");
        let rows = crate::assistant::session_rows_with_actors(&events);
        assert_eq!(rows.iter().find(|r| r.id == "child").unwrap().project, Some(crate::assistant::norm("C:/p")));
    }

    #[test]
    fn t2_lineage_transcript_provider_precedes_task_fallback_in_projection() {
        let fx = Fx::new();
        let sub = fx.root.join("gentle-agents/sessions");
        let tasks = fx.root.join("gentle-agents/tasks");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&tasks).unwrap();
        let path = sub.join("child.jsonl");
        let model = MODEL.replace("openai-codex", "antigravity").replace("gpt-6.1-sol", "gemini-fixture");
        std::fs::write(&path, format!("{SESSION}\n{model}\n{USER}\n")).unwrap();
        t2_task(&tasks, "task-child", "root", &path, "deepseek/deepseek-fixture");
        let w = PiWatcher::with_start(fx.sink.clone(), fx.capture.clone(), vec![sub], 0);
        w.scan(); w.follow_once();
        let events = fx.seen.lock().unwrap();
        let tree = crate::aether::agents::fixture_tree(&events, now_ms());
        let row = &tree["orchestrators"][0];
        assert_eq!(row["agent"], serde_json::to_value(crate::model::Agent::Agy).unwrap(), "{tree}");
        assert_eq!(row["model"], "gemini-fixture");
        assert!(events.iter().all(|e| e.agent == crate::model::Agent::Agy && e.parent_session_id.as_deref() == Some("root")));
    }

    #[test]
    fn t2_lineage_cold_start_recovers_stale_finished_child_without_prompt_history() {
        let fx = Fx::new();
        let sub = fx.root.join("gentle-agents/sessions");
        let tasks = fx.root.join("gentle-agents/tasks");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&tasks).unwrap();
        fx.append("fixture_s-1.jsonl", &format!("{SESSION}\n{MODEL}\n{USER}\n"));
        let path = sub.join("child.jsonl");
        let finish = r#"{"type":"message","timestamp":"2026-11-02T03:00:10.000Z","message":{"role":"assistant","provider":"antigravity","model":"gemini-fixture","stopReason":"stop","content":[]}}"#;
        std::fs::write(&path, format!("{{\"type\":\"session\",\"id\":\"child\"}}\n{USER}\n{finish}\n")).unwrap();
        t2_task(&tasks, "task-child", "s-1", &path, "deepseek/deepseek-fixture");
        t2_mark_stale(&fx.file("fixture_s-1.jsonl"));
        t2_mark_stale(&path);
        let w = PiWatcher::with_start(fx.sink.clone(), fx.capture.clone(), vec![fx.root.join("sessions"), sub], u64::MAX);
        w.scan(); w.follow_once(); w.scan(); w.follow_once();
        let events = fx.seen.lock().unwrap();
        let rows = crate::assistant::session_rows_with_actors(&events);
        let row = rows.iter().find(|r| r.id == "child").expect("stale child should be represented");
        assert_eq!(row.parent.as_deref(), Some("s-1"));
        assert_eq!(row.project, Some(crate::assistant::norm("C:/p")));
        assert_eq!(row.model.as_deref(), Some("gemini-fixture"));
        assert_eq!(row.state, "idle");
        assert!(events.iter().all(|e| e.text.is_none() && !matches!(e.kind, Kind::Prompt | Kind::Message | Kind::ModelCall | Kind::SessionEnd)));
    }

    /// Gentle Agents reuses one worker session for several tasks of the same parent (seen on 2026-12-10: one worker
    /// file named by six task records). That is one link, not a conflict: the worker stays under its parent instead of
    /// showing up as an agent of its own with no terminal. Records naming different parents still conflict.
    #[test]
    fn t2_lineage_a_worker_reused_by_tasks_of_the_same_parent_keeps_its_parent() {
        let fx = Fx::new();
        let sub = fx.root.join("gentle-agents/sessions");
        let tasks = fx.root.join("gentle-agents/tasks");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&tasks).unwrap();
        fx.append("main.jsonl", &format!("{}\n{MODEL}\n{USER}\n", SESSION.replace("s-1", "main")));
        let worker = sub.join("worker.jsonl");
        std::fs::write(&worker, format!("{}\n{MODEL}\n{USER}\n", SESSION.replace("s-1", "worker"))).unwrap();
        for task in ["task-1", "task-2", "task-3"] {
            t2_task(&tasks, task, "main", &worker, "openai-codex/gpt-fixture");
        }
        let w = PiWatcher::with_start(fx.sink.clone(), fx.capture.clone(), vec![fx.root.join("sessions"), sub], 0);
        w.scan(); w.follow_once();
        let events = fx.seen.lock().unwrap();
        let rows = crate::assistant::session_rows_with_actors(&events);
        let row = rows.iter().find(|r| r.id == "worker").expect("the worker is observed");
        assert_eq!(row.parent.as_deref(), Some("main"));
        // The fixture lines carry November timestamps and the lineage update the clock's: the radar is asked at one
        // moment both are live in.
        let mut rows = rows;
        let now = rows.iter().map(|r| r.last_ts).max().unwrap();
        rows.iter_mut().for_each(|r| r.last_ts = now);
        let radar = crate::tui::radar_rows_for_test(&rows, now);
        assert_eq!(radar, [("main".to_owned(), 0), ("worker".to_owned(), 1)], "the worker is nested under its parent");
    }

    #[test]
    fn t2_lineage_late_task_does_not_reopen_or_link_conflicting_child() {
        let fx = Fx::new();
        let sub = fx.root.join("gentle-agents/sessions");
        let tasks = fx.root.join("gentle-agents/tasks");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&tasks).unwrap();
        for id in ["clean", "conflicting"] {
            std::fs::write(sub.join(format!("{id}.jsonl")), format!("{}\n{MODEL}\n{USER}\n", SESSION.replace("s-1", id))).unwrap();
        }
        let w = PiWatcher::with_start(fx.sink.clone(), fx.capture.clone(), vec![sub.clone()], 0);
        w.scan(); w.follow_once();
        for id in ["clean", "conflicting"] {
            let frame = crate::pi_live::parse(&serde_json::json!({"schema":"aether.pi-live/v1", "observerId":"fixture", "sessionId":id,
                "cwd":"C:/p", "streamId":"session", "sequence":1, "kind":"session", "phase":"shutdown", "text":"", "truncated":false}).to_string()).unwrap();
            (fx.sink)(crate::pi_live::to_event(&frame, crate::model::Agent::Codex, now_ms()).unwrap());
        }
        t2_task(&tasks, "clean-task", "root-a", &sub.join("clean.jsonl"), "openai-codex/gpt-fixture");
        t2_task(&tasks, "conflict-a", "root-a", &sub.join("conflicting.jsonl"), "openai-codex/gpt-fixture");
        t2_task(&tasks, "conflict-b", "root-b", &sub.join("conflicting.jsonl"), "openai-codex/gpt-fixture");
        w.scan(); w.follow_once(); w.scan(); w.follow_once();
        let events = fx.seen.lock().unwrap();
        assert_eq!(events.iter().filter(|e| e.kind == Kind::Prompt).count(), 2);
        let rows = crate::assistant::session_rows_with_actors(&events);
        for (id, parent) in [("clean", Some("root-a")), ("conflicting", None)] {
            let row = rows.iter().find(|r| r.id == id).unwrap();
            assert_eq!(row.parent.as_deref(), parent, "{id}");
            assert!(row.ended && row.state == "ended", "{id} reopened as {}", row.state);
        }
        assert!(events.iter().filter(|e| e.session_id == "conflicting").all(|e| e.parent_session_id.is_none()));
    }

    #[test]
    fn t2_lineage_explicit_conflict_revokes_a_published_link_without_reopening() {
        use crate::model::Agent;
        let fx = Fx::new();
        let sub = fx.root.join("gentle-agents/sessions");
        let tasks = fx.root.join("gentle-agents/tasks");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&tasks).unwrap();
        for (id, project) in [("root-a", "C:/project-a"), ("root-b", "C:/project-b")] {
            let header = SESSION.replace("s-1", id).replace("C:/p", project);
            fx.append(&format!("{id}.jsonl"), &format!("{header}\n{MODEL}\n{USER}\n"));
        }
        let agy = MODEL.replace("openai-codex", "antigravity").replace("gpt-6.1-sol", "gemini-fixture");
        let ids = ["live-child", "closed-child"];
        for id in ids {
            let path = sub.join(format!("{id}.jsonl"));
            std::fs::write(&path, format!("{{\"type\":\"session\",\"id\":\"{id}\"}}\n{agy}\n{USER}\n")).unwrap();
            t2_task(&tasks, &format!("{id}-a"), "root-a", &path, "deepseek/deepseek-fixture");
        }
        let w = PiWatcher::with_start(fx.sink.clone(), fx.capture.clone(), vec![fx.root.join("sessions"), sub.clone()], 0);
        w.scan(); w.follow_once();
        let tree_of = |events: &[AgentEvent]| crate::aether::agents::fixture_tree(events, now_ms());
        {
            let events = fx.seen.lock().unwrap();
            let tree = tree_of(&events);
            let root = tree["orchestrators"].as_array().unwrap().iter().find(|r| r["sessionId"] == "root-a").unwrap();
            assert_eq!(root["subagents"].as_array().unwrap().len(), 2, "{tree}");
        }
        (fx.sink)(AgentEvent::new(Agent::Agy, "closed-child", now_ms(), Kind::SessionEnd));
        let start = fx.seen.lock().unwrap().len();
        // Missing metadata is not evidence that the previously validated link was false.
        let first = tasks.join("live-child-a.json");
        let saved = std::fs::read(&first).unwrap();
        std::fs::write(&first, "{}").unwrap();
        w.scan(); w.follow_once();
        assert_eq!(fx.seen.lock().unwrap().len(), start);
        std::fs::write(&first, saved).unwrap();
        for id in ids {
            t2_task(&tasks, &format!("{id}-b"), "root-b", &sub.join(format!("{id}.jsonl")), "deepseek/deepseek-fixture");
        }
        writeln!(std::fs::OpenOptions::new().append(true).open(sub.join("live-child.jsonl")).unwrap(), "{USER}").unwrap();
        w.scan(); w.follow_once(); w.scan(); w.follow_once();
        {
            let events = fx.seen.lock().unwrap();
            let tail = &events[start..];
            let prompt = tail.iter().find(|e| e.kind == Kind::Prompt).expect("independent prompt still emits");
            assert_eq!((prompt.agent, prompt.parent_session_id.as_deref()), (Agent::Agy, None), "conflict must clear the old link before the next prompt");
            assert!(tail.iter().all(|e| e.parent_session_id.is_none() && e.agent == Agent::Agy));
            assert_eq!(tail.iter().filter(|e| e.kind == Kind::Observation && e.text.is_none()).count(), 2);
            assert_eq!(tail.iter().filter(|e| e.kind == Kind::Prompt).count(), 1);
            let rows = crate::assistant::session_rows_with_actors(&events);
            for id in ids {
                let row = rows.iter().find(|r| r.id == id).unwrap();
                assert_eq!((row.parent.as_deref(), row.project.as_deref()), (None, None), "{id}");
                assert_eq!(row.ended, id == "closed-child", "{id}");
            }
            let tree = tree_of(&events);
            let roots = tree["orchestrators"].as_array().unwrap();
            assert_eq!(roots.len(), 4, "{tree}");
            for id in ids {
                let row = roots.iter().find(|r| r["sessionId"] == id).unwrap();
                assert_eq!(row["agent"], serde_json::to_value(Agent::Agy).unwrap());
                assert!(row["project"].is_null(), "{tree}");
                if id == "closed-child" { assert_eq!(row["state"], "ended_result_unobserved", "{tree}"); }
            }
            assert!(roots.iter().all(|r| r["subagents"] == serde_json::json!([])), "{tree}");
            assert_eq!(crate::assistant::project_events(&events, "C:/project-a").iter()
                .filter(|e| ids.contains(&e.session_id.as_str())).count(), 0);
            assert!(events[..start].iter().any(|e| e.session_id == "live-child" && e.parent_session_id.as_deref() == Some("root-a")), "history is unchanged");
        }
        for id in ids { std::fs::write(tasks.join(format!("{id}-a.json")), "{}").unwrap(); }
        w.scan(); w.follow_once();
        let events = fx.seen.lock().unwrap();
        let rows = crate::assistant::session_rows_with_actors(&events);
        for id in ids {
            let row = rows.iter().find(|r| r.id == id).unwrap();
            assert_eq!(row.parent.as_deref(), Some("root-b"));
            assert_eq!(row.project, Some(crate::assistant::norm("C:/project-b")));
            assert_eq!(row.ended, id == "closed-child");
        }
    }

    #[test]
    fn owned_pi_finishes_current_callback_then_joins() {
        use std::sync::mpsc;
        let fx = Fx::new();
        fx.append("owned.jsonl", &format!("{SESSION}\n{MODEL}\n{USER}\n"));
        let (entered_tx, entered) = mpsc::channel();
        let (release, release_rx) = mpsc::channel();
        let release_rx = Mutex::new(release_rx);
        let seen = fx.seen.clone();
        let sink: Sink = Arc::new(move |event| {
            seen.lock().unwrap().push(event);
            entered_tx.send(()).unwrap();
            release_rx.lock().unwrap().recv_timeout(Duration::from_secs(10)).unwrap();
        });
        let w = PiWatcher::with_start(sink, fx.capture.clone(), vec![fx.root.join("sessions")], 0);
        let worker = w.spawn_owned();
        entered.recv_timeout(Duration::from_secs(10)).unwrap();
        worker.stop();
        worker.stop();
        let (done_tx, done) = mpsc::channel();
        let joiner = std::thread::spawn(move || done_tx.send(worker.join()).unwrap());
        assert!(matches!(done.try_recv(), Err(mpsc::TryRecvError::Empty)));
        release.send(()).unwrap();
        // A current follow operation delivers its entire ordered batch, even after stop.
        entered.recv_timeout(Duration::from_secs(10)).unwrap();
        release.send(()).unwrap();
        done.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
        joiner.join().unwrap();
        assert_eq!(fx.kinds(), vec![Kind::Prompt, Kind::ModelCall]);
        fx.append("owned.jsonl", &format!("{USER}\n"));
        assert_eq!(fx.kinds(), vec![Kind::Prompt, Kind::ModelCall], "no callback after join");
        let _: fn(&Arc<PiWatcher>) = PiWatcher::spawn;
    }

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
    fn t2_lineage_idle_hosted_history_is_discovered_and_not_replayed_after_retention() {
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

    fn sized_task(id: &str, child: &Path, bytes: usize) -> String {
        let mut record = serde_json::json!({"task": {
            "id":id, "agent":"verify", "parentSessionId":"parent",
            "sessionPath":child, "model":"declared-fallback"
        }, "thread":{"items":[{"text":"PRIVATE_THREAD_MARKER"}]}});
        let padding = bytes.checked_sub(record.to_string().len()).unwrap();
        record["thread"]["items"][0]["text"] = serde_json::json!(format!("PRIVATE_THREAD_MARKER{}", "x".repeat(padding)));
        let text = record.to_string();
        assert_eq!(text.len(), bytes);
        text
    }

    #[test]
    fn lineage_large_metadata_keeps_parent_without_exporting_thread() {
        for size in [286_713, 1024 * 1024, 1024 * 1024 + 1] {
            let fx = Fx::new();
            fx.capture.store(false, Ordering::Relaxed);
            let sub = fx.root.join("gentle-agents/sessions");
            let tasks = fx.root.join("gentle-agents/tasks");
            std::fs::create_dir_all(&sub).unwrap();
            std::fs::create_dir_all(&tasks).unwrap();
            let child = sub.join("child.jsonl");
            std::fs::write(&child, format!("{SESSION}\n{MODEL}\n{USER}\n")).unwrap();
            let task = tasks.join("task-large.json");
            std::fs::write(&task, sized_task("task-large", &child, size)).unwrap();
            let w = PiWatcher::with_start(fx.sink.clone(), fx.capture.clone(), vec![sub], 0);
            w.scan(); w.follow_once();
            {
                let seen = fx.seen.lock().unwrap();
                assert!(!seen.is_empty());
                let serialized = serde_json::to_value(&*seen).unwrap();
                let linked = serialized.as_array().unwrap().iter().any(|e| e["parentSessionId"] == "parent");
                assert_eq!(linked, size <= 1024 * 1024, "metadata bytes={size}");
                assert!(!serialized.to_string().contains("PRIVATE_THREAD_MARKER"));
                assert!(seen.iter().all(|e| e.text.is_none()));
            }
            if size == 286_713 {
                let count = fx.seen.lock().unwrap().len();
                std::fs::write(&task, sized_task("task-large", &child, 600_000)).unwrap();
                w.scan(); w.follow_once();
                assert_eq!(fx.seen.lock().unwrap().len(), count, "growth must not replay events");
                let mut file = std::fs::OpenOptions::new().append(true).open(&child).unwrap();
                writeln!(file, "{USER}").unwrap();
                w.follow_once();
                let seen = fx.seen.lock().unwrap();
                assert!(seen.len() > count);
                for event in &seen[count..] {
                    let value = serde_json::to_value(event).unwrap();
                    assert_eq!(value["parentSessionId"], "parent");
                    assert_eq!(value["actorId"], "task-large");
                    assert_eq!(value["source"], "gentle-shell");
                }
            }
        }
    }

    /// The scan runs every few seconds over up to 128 task files of up to 1 MiB: an unchanged file is answered from
    /// what the last read found, so idle scans stop re-reading megabytes. A new length or modification time reads it again.
    #[test]
    fn unchanged_task_files_are_not_read_again_and_a_changed_one_is() {
        let fx = Fx::new();
        let sub = fx.root.join("gentle-agents/sessions");
        let tasks = fx.root.join("gentle-agents/tasks");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&tasks).unwrap();
        let child = sub.join("child.jsonl");
        std::fs::write(&child, format!("{SESSION}\n{MODEL}\n{USER}\n")).unwrap();
        let task = tasks.join("task-a.json");
        std::fs::write(&task, sized_task("task-a", &child, 2048)).unwrap();
        let stamp = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
        let touch = |at: SystemTime| std::fs::File::options().write(true).open(&task).unwrap().set_modified(at).unwrap();
        touch(stamp);
        let roots = [sub.clone()];
        let mut cache = HashMap::new();
        let first = task_lineage(&roots, &mut cache);
        assert_eq!(first.valid.values().map(|t| t.parent_session_id.as_str()).collect::<Vec<_>>(), ["parent"]);

        // Same length and time but content no parse accepts: only a re-read could notice.
        std::fs::write(&task, "x".repeat(2048)).unwrap();
        touch(stamp);
        let second = task_lineage(&roots, &mut cache);
        assert_eq!(second.valid, first.valid, "an unchanged file is answered from the last read");

        touch(stamp + Duration::from_secs(1));
        let third = task_lineage(&roots, &mut cache);
        assert!(third.valid.is_empty(), "a new modification time reads the file again: {:?}", third.valid);
    }

    #[test]
    fn lineage_large_metadata_scan_has_a_shared_byte_budget() {
        let fx = Fx::new();
        fx.capture.store(false, Ordering::Relaxed);
        let sub = fx.root.join("gentle-agents/sessions");
        let tasks = fx.root.join("gentle-agents/tasks");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&tasks).unwrap();
        for n in 0..33 {
            let id = format!("task-{n:02}");
            let child = sub.join(format!("child-{n:02}.jsonl"));
            let header = SESSION.replace("s-1", &format!("child-{n:02}"));
            std::fs::write(&child, format!("{header}\n{MODEL}\n{USER}\n")).unwrap();
            let task = tasks.join(format!("{id}.json"));
            std::fs::write(&task, sized_task(&id, &child, 1024 * 1024)).unwrap();
            std::fs::File::options().write(true).open(task).unwrap()
                .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(100 + n)).unwrap();
        }
        let w = PiWatcher::with_start(fx.sink.clone(), fx.capture.clone(), vec![sub], 0);
        w.scan(); w.follow_once();
        let seen = fx.seen.lock().unwrap();
        let linked: HashSet<String> = seen.iter().filter_map(|e| {
            let value = serde_json::to_value(e).unwrap();
            (value["parentSessionId"] == "parent").then(|| e.session_id.clone())
        }).collect();
        assert_eq!(linked.len(), 32, "32MiB admits 32 complete 1MiB records, not the 33rd");
        assert!(!linked.contains("child-00"), "oldest candidate lies outside the shared budget");
        assert!(!serde_json::to_string(&*seen).unwrap().contains("PRIVATE_THREAD_MARKER"));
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
    fn t2_lineage_nested_siblings_keep_real_ids_roles_models_and_privacy() {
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
    fn t2_lineage_bootstrap_links_without_history_and_actual_model_replaces_fallback() {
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
    fn t2_lineage_malformed_unmatched_and_conflicting_records_never_link_sessions() {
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

    #[test]
    fn t2_lineage_running_subagent_streams_prompt_and_tools_before_task_file_exists() {
        let fx = Fx::new();
        let sub = fx.root.join("gentle-agents/sessions");
        let tasks = fx.root.join("gentle-agents/tasks");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&tasks).unwrap();

        let parent_header = SESSION.replace("s-1", "parent-1");
        let spawn_call = r#"{"type":"message","timestamp":"2026-11-02T03:00:06.000Z","message":{"role":"assistant","provider":"openai-codex","model":"gpt-6.1-sol","stopReason":"toolUse","content":[{"type":"toolCall","id":"call-sub-1","name":"subagent_run","arguments":{"agent":"explore","task":"map repo"}}]}}"#;
        fx.append("main.jsonl", &format!("{parent_header}\n{MODEL}\n{USER}\n{spawn_call}\n"));

        // With its own provider known, live activity does not need a task record.
        let child = sub.join("child.jsonl");
        let child_header = SESSION.replace("s-1", "child-1");
        std::fs::write(&child, format!("{child_header}\n{MODEL}\n{USER}\n")).unwrap();

        let w = PiWatcher::with_start(
            fx.sink.clone(),
            fx.capture.clone(),
            vec![fx.root.join("sessions"), sub],
            0,
        );
        w.scan();
        w.follow_once();

        {
            let seen = fx.seen.lock().unwrap();
            let child_evs: Vec<_> = seen.iter().filter(|e| e.session_id == "child-1").collect();
            assert_eq!(
                child_evs.iter().map(|e| e.kind).collect::<Vec<_>>(),
                vec![Kind::Prompt, Kind::ModelCall],
                "child prompt and pending model call must emit immediately before first assistant turn or task file"
            );
            assert!(child_evs.iter().all(|e| {
                e.agent == crate::model::Agent::Codex
                    && e.parent_session_id.is_none()
                    && e.actor.as_deref() == Some("subagent")
                    && e.source.as_deref() == Some("gentle-shell")
            }));
            assert_eq!(child_evs[1].status, Some(crate::model::Status::Pending));
            assert_eq!(child_evs[1].model.as_deref(), Some("gpt-6.1-sol"));
        }

        // Mid-run tool call and tool result arrive while task file still does not exist.
        let child_tool_call = r#"{"type":"message","timestamp":"2026-11-02T03:00:07.000Z","message":{"role":"assistant","provider":"openai-codex","model":"gpt-5.3-codex","stopReason":"toolUse","content":[{"type":"toolCall","id":"c-bash-1","name":"bash","arguments":{"command":"git status"}}]}}"#;
        let child_tool_res = r#"{"type":"message","timestamp":"2026-11-02T03:00:08.000Z","message":{"role":"toolResult","toolCallId":"c-bash-1","toolName":"bash","isError":false,"durationMs":400,"content":[{"type":"text","text":"ok"}]}}"#;
        let mut cf = std::fs::OpenOptions::new().append(true).open(&child).unwrap();
        writeln!(cf, "{child_tool_call}\n{child_tool_res}").unwrap();
        w.follow_once();

        {
            let seen = fx.seen.lock().unwrap();
            let child_evs: Vec<_> = seen.iter().filter(|e| e.session_id == "child-1").collect();
            assert_eq!(
                child_evs.iter().map(|e| e.kind).collect::<Vec<_>>(),
                vec![
                    Kind::Prompt,
                    Kind::ModelCall,
                    Kind::ModelCall,
                    Kind::ToolStart,
                    Kind::ToolEnd,
                    Kind::ModelCall,
                ]
            );
            assert_eq!(child_evs[3].tool.as_deref(), Some("Bash"));
            assert!(child_evs[3].parent_session_id.is_none());
            assert!(child_evs[4].parent_session_id.is_none());
            assert_eq!(child_evs[5].status, Some(crate::model::Status::Pending));
            assert_eq!(child_evs[5].model.as_deref(), Some("gpt-5.3-codex"));
        }

        // Child finishes and Gentle Shell writes tasks/task-1.json in onFinish.
        std::fs::write(
            tasks.join("task-1.json"),
            serde_json::json!({
                "task": {
                    "id": "task-1",
                    "agent": "explore",
                    "parentSessionId": "parent-1",
                    "sessionPath": child,
                    "model": "openai-codex/gpt-5.3-codex"
                }
            })
            .to_string(),
        )
        .unwrap();
        w.scan();
        w.follow_once();

        let seen = fx.seen.lock().unwrap();
        let child_evs: Vec<_> = seen.iter().filter(|e| e.session_id == "child-1").collect();
        assert_eq!(child_evs.len(), 7, "authoritative task file adds one SessionStart metadata event");
        let last = child_evs.last().unwrap();
        assert_eq!(last.kind, Kind::SessionStart);
        assert_eq!(last.parent_session_id.as_deref(), Some("parent-1"));
        assert_eq!(last.actor.as_deref(), Some("explore"));
        assert_eq!(last.actor_id.as_deref(), Some("task-1"));
    }

    #[test]
    fn t2_lineage_a_deepseek_parent_and_unlinked_child_keep_their_provider() {
        let fx = Fx::new();
        let sub = fx.root.join("gentle-agents/sessions");
        std::fs::create_dir_all(&sub).unwrap();

        let model = MODEL.replace("openai-codex", "deepseek").replace("gpt-6.1-sol", "deepseek-flash");
        assert!(model.contains("deepseek-flash"), "fixture must really switch the model");
        let parent_header = SESSION.replace("s-1", "parent-ds");
        let spawn_call = r#"{"type":"message","timestamp":"2026-11-02T03:00:06.000Z","message":{"role":"assistant","provider":"deepseek","model":"deepseek-flash","stopReason":"toolUse","content":[{"type":"toolCall","id":"call-sub-1","name":"subagent_run","arguments":{"agent":"explore","task":"map repo"}}]}}"#;
        fx.append("main.jsonl", &format!("{parent_header}\n{model}\n{USER}\n{spawn_call}\n"));

        let child = sub.join("child.jsonl");
        let child_header = SESSION.replace("s-1", "child-ds");
        std::fs::write(&child, format!("{child_header}\n{model}\n{USER}\n")).unwrap();

        let w = PiWatcher::with_start(fx.sink.clone(), fx.capture.clone(), vec![fx.root.join("sessions"), sub], 0);
        w.scan();
        w.follow_once();

        let seen = fx.seen.lock().unwrap();
        let parent_evs: Vec<_> = seen.iter().filter(|e| e.session_id == "parent-ds").collect();
        assert!(!parent_evs.is_empty(), "a DeepSeek session must emit events");
        assert!(parent_evs.iter().all(|e| e.agent == crate::model::Agent::Deepseek));
        let child_evs: Vec<_> = seen.iter().filter(|e| e.session_id == "child-ds").collect();
        assert!(!child_evs.is_empty());
        assert!(child_evs.iter().all(|e| e.agent == crate::model::Agent::Deepseek
            && e.parent_session_id.is_none()));
    }

    #[test]
    fn t2_lineage_preexisting_parent_is_replayed_for_explicitly_linked_worktree_child() {
        let fx = Fx::new();
        let sub = fx.root.join("gentle-agents/sessions");
        std::fs::create_dir_all(&sub).unwrap();

        // Parent session predates Radar (`started_ms = 10_000`), waiting on `subagent_run`.
        let parent_header = SESSION.replace("s-1", "parent-live");
        let spawn_call = r#"{"type":"message","timestamp":"2026-11-02T03:00:06.000Z","message":{"role":"assistant","provider":"openai-codex","model":"gpt-6.1-sol","stopReason":"toolUse","content":[{"type":"toolCall","id":"call-sub-wt","name":"subagent_run","arguments":{"agent":"work","task":"implement fix"}}]}}"#;
        fx.append("main.jsonl", &format!("{parent_header}\n{MODEL}\n{USER}\n{spawn_call}\n"));

        // Watcher starts AFTER `main.jsonl` was created (`u64::MAX`), so `main.jsonl` starts silent.
        let w = PiWatcher::with_start(
            fx.sink.clone(),
            fx.capture.clone(),
            vec![fx.root.join("sessions"), sub.clone()],
            u64::MAX,
        );
        w.scan();
        w.follow_once();
        assert!(fx.kinds().is_empty(), "idle preexisting parent starts silent before any subagent");

        // Now a subagent starts in a sibling worktree `C:/p-worktrees/unit-1` and writes new lines.
        let child = sub.join("child-wt.jsonl");
        std::fs::write(&child, "").unwrap();
        let tasks = fx.root.join("gentle-agents/tasks");
        std::fs::create_dir_all(&tasks).unwrap();
        std::fs::write(tasks.join("worktree-task.json"), serde_json::json!({"task":{
            "id":"worktree-task", "parentSessionId":"parent-live", "sessionPath":child,
            "agent":"work", "model":"openai-codex/gpt-6.1-sol"
        }}).to_string()).unwrap();
        // Both files predate startup; the child's header and prompt arrive afterward.
        let w_pre = PiWatcher::with_start(
            fx.sink.clone(),
            fx.capture.clone(),
            vec![fx.root.join("sessions"), fx.root.join("gentle-agents/sessions")],
            now_ms() + 60_000,
        );
        w_pre.scan();
        w_pre.follow_once();
        assert!(fx.kinds().is_empty());

        // Child appends its session header (in a sibling worktree!) and initial user prompt live.
        let child_header = r#"{"type":"session","id":"child-wt","timestamp":"2026-11-02T03:00:07.000Z","cwd":"C:/p-worktrees/unit-1"}"#;
        let mut cf = std::fs::OpenOptions::new().append(true).open(&child).unwrap();
        writeln!(cf, "{child_header}\n{USER}").unwrap();
        w_pre.follow_once();

        let seen = fx.seen.lock().unwrap();
        let parent_evs: Vec<_> = seen.iter().filter(|e| e.session_id == "parent-live").collect();
        let child_evs: Vec<_> = seen.iter().filter(|e| e.session_id == "child-wt").collect();
        assert!(!parent_evs.is_empty(), "preexisting parent must be replayed automatically when its subagent is active");
        assert_eq!(child_evs.iter().map(|e| e.kind).collect::<Vec<_>>(), [Kind::SessionStart, Kind::Prompt, Kind::ModelCall]);
        assert!(child_evs.iter().all(|e| {
            e.parent_session_id.as_deref() == Some("parent-live")
                && e.actor.as_deref() == Some("work")
                && e.agent == crate::model::Agent::Codex
        }));
    }
}
