//! Follows Claude Code transcript files as they grow and turns new lines into events.
//!
//! A transcript is followed when a hook names it (`watch`), or when it appears under the Claude projects directory
//! after the tailer started and no hook claimed it (`discover_once`): a `claude -p` or a session started without hooks
//! is seen too (odd/tasks/aether-haiku-latency-live-detection.md S4). Such a hook-less session is read from its first
//! line, and its prompt and tool calls come from the transcript, since no hook says them.
//!
//! Safety: a transcript path arrives inside a hook payload POSTed to the loopback collector, so it
//! is untrusted. Only `.jsonl` files under the Claude projects directory are ever opened.

use crate::adapters::claude::ClaudeAdapter;
use crate::collector::{now_ms, Sink};
use crate::linefeed::Cursor;
use crate::model::{normalize_agent_id, Agent, AgentEvent, Kind};
use crate::transcript::{hookless_events, parse_line_with, ActorHint, PendingCalls, ToolNames};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const POLL_INTERVAL: Duration = Duration::from_millis(250);
const IDLE_EXPIRY_MS: u64 = 2 * 60 * 60 * 1000;

/// A sub-agent file created up to this long before we started watching still counts as new.
const FRESH_GRACE_MS: u64 = 500;
/// The projects directory is scanned for new transcripts every this many polls (one second).
const DISCOVER_EVERY: u32 = 4;
/// A new transcript is only taken this long after it was created: a session with hooks has said so by then.
const ADOPT_AFTER_MS: u64 = 1_500;
/// A new transcript whose head still names no entrypoint after this long is no session to follow.
const GIVE_UP_MS: u64 = 60_000;
/// Transcripts the scan remembers having decided; past it the memory starts again (and re-decides, cheaply).
const MAX_KNOWN: usize = 50_000;
const MAX_HEAD_CACHE: usize = 4_096;
/// How long after a folder changed it is listed on every scan (`discover_once`).
const RECENT_FOLDER: Duration = Duration::from_secs(10);
const HEAD_BYTES: u64 = 64 * 1024;
const HEAD_LINES: usize = 50;

struct Watch {
    cursor: Cursor,
    last_growth_ms: u64,
    started_ms: u64,
    /// Set for sub-agent files, which say who wrote them in their path.
    actor: Option<ActorHint>,
    /// Found by the scan, never named by a hook: the transcript is the only source of its prompt and tool calls.
    hookless: bool,
    /// Belongs to Radar's own assistant/engine inference: drop every line and never discover sub-agents.
    own_inference: bool,
    /// Usage read from lines that gave no event.
    calls: PendingCalls,
}

/// What the scan of the projects directory remembers between passes.
struct Discovery {
    /// Transcripts created before this moment were there before the tailer: never taken by the scan.
    since_ms: u64,
    /// The last modification time of each project folder: an unchanged folder got no new file.
    folders: HashMap<PathBuf, SystemTime>,
    /// Decided for good: followed, an SDK host's session, too old, or let go by `unwatch`.
    known: HashSet<PathBuf>,
    /// New transcripts not decided yet: too young, or no entrypoint written yet.
    pending: HashSet<PathBuf>,
    /// Cached negative/pending head probes keyed by path: `(modified, len, created_ms)`.
    /// While an unchanged pending file keeps the same `(modified, len)`, we skip re-reading 64 KiB on each 1 s tick.
    head_cache: HashMap<PathBuf, (Option<SystemTime>, u64, u64)>,
    /// `ADOPT_AFTER_MS`, shorter in tests.
    adopt_after_ms: u64,
}

/// Whether one parsed Claude Code JSONL record identifies Radar's own assistant/engine inference
/// (its `cwd` sits inside an assistant workspace, or its user prompt starts with `INFERENCE_MARKER`).
fn claude_line_is_own_inference(v: &serde_json::Value) -> bool {
    if v.get("cwd").and_then(|x| x.as_str()).is_some_and(crate::assistant::is_assistant_workspace) {
        return true;
    }
    if v.get("type").and_then(|x| x.as_str()) != Some("user") {
        return false;
    }
    match v.pointer("/message/content") {
        Some(serde_json::Value::String(s)) => crate::assistant::starts_with_inference_marker(s),
        Some(serde_json::Value::Array(blocks)) => blocks.iter().any(|b| {
            b.get("type").and_then(|t| t.as_str()) == Some("text")
                && b.get("text").and_then(|t| t.as_str()).is_some_and(crate::assistant::starts_with_inference_marker)
        }),
        _ => false,
    }
}

/// Whether `path` sits inside a `~/.claude/projects/<encoded-assistant-dir>` folder (main or subagent file).
fn parent_dir_is_assistant(path: &Path) -> bool {
    let parent = path.parent();
    let project_dir = match parent.and_then(|p| p.file_name()).and_then(|n| n.to_str()) {
        Some("subagents") => parent.and_then(|p| p.parent()).and_then(|p| p.parent()),
        _ => parent,
    };
    project_dir
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .is_some_and(crate::assistant::is_assistant_claude_project_dir)
}

struct HeadInfo {
    entry: Option<String>,
    session: Option<String>,
    cwd: Option<String>,
    own_inference: bool,
}

#[cfg(test)]
thread_local! { static HEAD_PROBES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

/// Bounded head inspection of a Claude transcript: first `entrypoint`, `sessionId`, `cwd`, and whether
/// it belongs to Radar's own assistant/engine inference.
fn head_info(path: &Path) -> HeadInfo {
    #[cfg(test)]
    HEAD_PROBES.with(|c| c.set(c.get() + 1));
    let mut head = Vec::new();
    if let Ok(file) = std::fs::File::open(path) { let _ = file.take(HEAD_BYTES).read_to_end(&mut head); }
    let (mut entry, mut session, mut cwd) = (None, None, None);
    let mut own_inference = false;
    let mut saw_user = false;
    for line in head.split(|b| *b == b'\n').take(HEAD_LINES) {
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(line) else { continue };
        let field = |key: &str| v.get(key).and_then(|x| x.as_str()).map(str::to_owned);
        entry = entry.or_else(|| field("entrypoint"));
        session = session.or_else(|| field("sessionId"));
        cwd = cwd.or_else(|| field("cwd"));
        if claude_line_is_own_inference(&v) {
            own_inference = true;
            break;
        }
        if v.get("type").and_then(|x| x.as_str()) == Some("user")
            && v.get("isMeta").and_then(|x| x.as_bool()) != Some(true)
            && v.get("isCompactSummary").and_then(|x| x.as_bool()) != Some(true)
        {
            saw_user = true;
        }
        if entry.is_some() && session.is_some() && cwd.is_some() && saw_user { break; }
    }
    if !own_inference && cwd.is_none() && parent_dir_is_assistant(path) {
        own_inference = true;
    }
    HeadInfo { entry, session, cwd, own_inference }
}

/// Whether a Claude Code transcript file belongs to Radar's own assistant/engine inference.
pub(crate) fn is_own_inference_transcript(path: &Path) -> bool {
    head_info(path).own_inference
}

/// An entrypoint the scan follows: the interactive CLI and `claude -p` (`sdk-cli`). Another SDK host's session (Gentle
/// Shell's are `sdk-ts`) is shown through that host, never as a Claude Code session of its own.
fn followed_entrypoint(entry: &str) -> bool { matches!(entry, "cli" | "sdk-cli") }

fn created_ms(path: &Path) -> Option<u64> {
    let t = std::fs::metadata(path).ok()?.created().ok()?;
    Some(t.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64)
}

pub struct Tailer {
    sink: Sink,
    capture_text: Arc<AtomicBool>,
    allowed_root: PathBuf,
    watched: Mutex<HashMap<PathBuf, Watch>>,
    discovery: Mutex<Discovery>,
    /// Shapes a hook-less session's prompt and tool calls exactly like the hooks would have (tool durations included).
    adapter: ClaudeAdapter,
    names: Mutex<ToolNames>,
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
            discovery: Mutex::new(Discovery { since_ms: now_ms(), folders: HashMap::new(), known: HashSet::new(), pending: HashSet::new(), head_cache: HashMap::new(), adopt_after_ms: ADOPT_AFTER_MS }),
            adapter: ClaudeAdapter::new(),
            names: Mutex::new(ToolNames::default()),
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
        if is_own_inference_transcript(path) {
            let mut d = self.discovery.lock().unwrap();
            d.head_cache.remove(path);
            d.known.insert(path.to_path_buf());
            return false;
        }
        let mut watched = self.watched.lock().unwrap();
        let now = now_ms();
        let watch = watched.entry(path.to_path_buf()).or_insert_with(|| Watch {
            cursor: Cursor::at_end(path),
            last_growth_ms: now,
            started_ms: now,
            actor: None,
            hookless: false,
            own_inference: false,
            calls: PendingCalls::default(),
        });
        // A hook named it: from now on the hooks say its prompt and tools, the transcript only its messages.
        watch.hookless = false;
        let subagents = path.with_extension("").join("subagents");
        for (p, w) in watched.iter_mut() {
            if w.actor.is_some() && p.parent() == Some(subagents.as_path()) { w.hookless = false; }
        }
        drop(watched);
        let mut d = self.discovery.lock().unwrap();
        d.head_cache.remove(path);
        d.known.insert(path.to_path_buf());
        true
    }

    /// A hook named `path`: whatever its session's origin decides (followed, held until its transcript says what it
    /// is, or dropped as Gentle Shell's), the scan never takes it as a hook-less session. Only touches the scan's memory.
    pub fn claim(&self, path: &Path) {
        if !self.is_allowed(path) { return; }
        let mut discovery = self.discovery.lock().unwrap();
        discovery.pending.remove(path);
        discovery.head_cache.remove(path);
        discovery.known.insert(path.to_path_buf());
    }

    /// The scan's clock for a test: when the tailer counts as started, and how old a transcript must be to be taken.
    #[cfg(test)]
    pub(crate) fn discovery_clock(&self, since_ms: u64, adopt_after_ms: u64) {
        let mut d = self.discovery.lock().unwrap();
        d.since_ms = since_ms;
        d.adopt_after_ms = adopt_after_ms;
    }

    /// Stops following `path` and the sub-agent files tailed with it. Only touches the watched set.
    pub fn unwatch(&self, path: &Path) -> bool {
        // Let go for good: the scan never takes it back.
        let mut d = self.discovery.lock().unwrap();
        d.head_cache.remove(path);
        d.known.insert(path.to_path_buf());
        drop(d);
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
        let mains: Vec<(PathBuf, u64, bool)> = watched
            .iter()
            .filter(|(_, w)| w.actor.is_none() && !w.own_inference)
            .map(|(p, w)| (p.clone(), w.started_ms, w.hookless))
            .collect();
        for (main, started, hookless) in mains {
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
                        hookless,
                        own_inference: false,
                        calls: PendingCalls::default(),
                    },
                );
            }
        }

        let mut names = self.names.lock().unwrap();
        for (path, w) in watched.iter_mut() {
            let poll = w.cursor.poll(path);
            if poll.grew {
                w.last_growth_ms = now;
            }
            if w.own_inference {
                continue;
            }
            for text in &poll.lines {
                if (w.hookless || text.contains(crate::assistant::INFERENCE_MARKER) || text.contains("\"cwd\""))
                    && serde_json::from_str::<serde_json::Value>(text).ok().is_some_and(|v| claude_line_is_own_inference(&v))
                {
                    w.own_inference = true;
                    break;
                }
                if w.hookless {
                    // No hook reports this session: the user lines (its prompt, its tool results) count too.
                    let mut events = hookless_events(text, now, capture, w.actor.as_ref(), &self.adapter, &mut names);
                    w.calls.ride(text, &mut events);
                    for ev in events {
                        (self.sink)(ev);
                    }
                } else if text.contains("\"assistant\"") || text.contains("api-request") {
                    // Cheap prefilter: skip the (often huge) tool-result lines without parsing them.
                    let mut events = parse_line_with(text, now, capture, w.actor.as_ref());
                    w.calls.ride(text, &mut events);
                    for ev in events {
                        (self.sink)(ev);
                    }
                }
            }
        }
    }

    /// Takes the transcripts that appeared under the projects directory since the tailer started and that no hook
    /// named: an interactive session or a `claude -p` without hooks (S4). A folder whose modification time did not
    /// change got no new file, so it is not listed again. A transcript is taken `ADOPT_AFTER_MS` after it was created
    /// (a session with hooks has named it by then), read from its first line, and announced with a `SessionStart`.
    /// One of another SDK host (`sdk-ts`, Gentle Shell) is never taken.
    pub fn discover_once(&self) {
        let now = now_ms();
        let mut found = Vec::new();
        let mut discovery = self.discovery.lock().unwrap();
        if discovery.known.len() > MAX_KNOWN {
            discovery.known.clear();
            discovery.head_cache.clear();
        }
        if discovery.head_cache.len() > MAX_HEAD_CACHE {
            discovery.head_cache.clear();
        }
        let Ok(folders) = std::fs::read_dir(&self.allowed_root) else { return };
        for folder in folders.flatten() {
            if !folder.file_type().is_ok_and(|t| t.is_dir()) { continue; }
            let path = folder.path();
            let Ok(modified) = folder.metadata().and_then(|m| m.modified()) else { continue };
            // Windows updates a folder's time in a listing lazily (a few seconds after a file is created): a folder that
            // changed lately is listed again even when the time it shows is the one already seen.
            let recent = modified.elapsed().map_or(true, |age| age < RECENT_FOLDER);
            if discovery.folders.get(&path) == Some(&modified) && !recent { continue; }
            discovery.folders.insert(path.clone(), modified);
            let Ok(files) = std::fs::read_dir(&path) else { continue };
            for file in files.flatten() {
                let p = file.path();
                if file.file_type().is_ok_and(|t| t.is_file()) && !discovery.known.contains(&p) && self.is_allowed(&p) {
                    found.push(p);
                }
            }
        }
        let mut seen_candidates: HashSet<PathBuf> = HashSet::new();
        let candidates: Vec<PathBuf> = discovery
            .pending
            .drain()
            .chain(found)
            .filter(|p| seen_candidates.insert(p.clone()))
            .collect();
        let (since, adopt_after) = (discovery.since_ms, discovery.adopt_after_ms);
        for path in candidates {
            if discovery.known.contains(&path) || self.is_watching(&path) {
                discovery.head_cache.remove(&path);
                discovery.known.insert(path);
                continue;
            }
            let Ok(meta) = std::fs::metadata(&path) else {
                discovery.head_cache.remove(&path);
                continue;
            };
            let Some(created) = meta
                .created()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64)
            else {
                continue;
            };
            if created + FRESH_GRACE_MS < since {
                discovery.head_cache.remove(&path);
                discovery.known.insert(path);
                continue;
            }
            if now < created + adopt_after {
                discovery.pending.insert(path);
                continue;
            }
            let stamp = (meta.modified().ok(), meta.len());
            if stamp.0.is_some() && discovery.head_cache.get(&path) == Some(&(stamp.0, stamp.1, created)) {
                if now.saturating_sub(created) > GIVE_UP_MS {
                    discovery.head_cache.remove(&path);
                    discovery.known.insert(path);
                } else {
                    discovery.pending.insert(path);
                }
                continue;
            }
            let head = head_info(&path);
            if head.own_inference {
                discovery.head_cache.remove(&path);
                discovery.known.insert(path);
                continue;
            }
            match (head.entry, head.session, head.cwd) {
                (Some(entry), Some(session), cwd) if followed_entrypoint(&entry) => {
                    discovery.head_cache.remove(&path);
                    discovery.known.insert(path.clone());
                    let mut watched = self.watched.lock().unwrap();
                    if watched.contains_key(&path) { continue; }
                    watched.insert(path.clone(), Watch { cursor: Cursor::at_start(), last_growth_ms: now, started_ms: now, actor: None, hookless: true, own_inference: false, calls: PendingCalls::default() });
                    let mut start = AgentEvent::new(Agent::Claude, &session, now, Kind::SessionStart);
                    start.project = cwd;
                    (self.sink)(start);
                }
                (Some(_), _, _) => {
                    discovery.head_cache.remove(&path);
                    discovery.known.insert(path);
                }
                (None, _, _) if now.saturating_sub(created) > GIVE_UP_MS => {
                    discovery.head_cache.remove(&path);
                    discovery.known.insert(path);
                }
                (None, _, _) => {
                    if stamp.0.is_some() {
                        discovery.head_cache.insert(path.clone(), (stamp.0, stamp.1, created));
                    }
                    discovery.pending.insert(path);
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
        let mut tick = 0u32;
        crate::observer::ReaderWorker::spawn(POLL_INTERVAL, true, move || {
            if tick % DISCOVER_EVERY == 0 { me.discover_once(); }
            tick = tick.wrapping_add(1);
            me.poll_once();
        })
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

    /// A `claude -p` transcript as Claude Code 2.x writes it: the prompt, a tool call, its result, then the reply.
    fn claude_p_lines(entry: &str) -> String {
        [
            format!(r#"{{"type":"user","entrypoint":"{entry}","sessionId":"live","cwd":"C:\\Users\\u\\Aether","message":{{"role":"user","content":"Audita src/lib.rs"}}}}"#),
            r#"{"type":"assistant","sessionId":"live","cwd":"C:\\Users\\u\\Aether","message":{"model":"claude-haiku-5-5","content":[{"type":"tool_use","id":"t1","name":"Read","input":{"file_path":"src/lib.rs"}}]}}"#.to_owned(),
            r#"{"type":"user","sessionId":"live","cwd":"C:\\Users\\u\\Aether","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"fn main() {}"}]},"toolUseResult":{}}"#.to_owned(),
            r#"{"type":"assistant","sessionId":"live","cwd":"C:\\Users\\u\\Aether","message":{"model":"claude-haiku-5-5","content":[{"type":"text","text":"Listo"}]}}"#.to_owned(),
        ].map(|l| l + "\n").concat()
    }

    /// What Claude Code appends when the turn stops (with no hook at all).
    const STOP: &str = r#"{"type":"system","subtype":"stop_hook_summary","hookCount":0,"sessionId":"live","cwd":"C:\\Users\\u\\Aether","isSidechain":false}"#;

    #[test]
    fn a_hookless_session_s_turn_ends_when_its_transcript_says_it_stopped() {
        let f = Fixture::new();
        f.tailer.discovery_clock(now_ms().saturating_sub(5_000), 0);
        let file = project(&f).join("live.jsonl");
        std::fs::write(&file, claude_p_lines("sdk-cli")).unwrap();
        f.tailer.discover_once();
        f.tailer.poll_once();
        f.append("C--Users-u-Aether/live.jsonl", &format!("{STOP}\n"));
        f.tailer.poll_once();
        assert_eq!(f.kinds().last(), Some(&Kind::TurnEnd));
        // A hooked session's own Stop hook says it: the line adds nothing there.
        let hooked = project(&f).join("hooked.jsonl");
        std::fs::write(&hooked, "").unwrap();
        f.tailer.watch(&hooked);
        let before = f.kinds().len();
        f.append("C--Users-u-Aether/hooked.jsonl", &format!("{}\n", STOP.replace("\"live\"", "\"hooked\"")));
        f.tailer.poll_once();
        assert_eq!(f.kinds().len(), before);
    }

    fn project(f: &Fixture) -> PathBuf {
        let dir = f.root.join("C--Users-u-Aether");
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_claude_p_transcript_no_hook_named_is_followed_from_its_first_line_with_its_prompt_and_tools() {
        let f = Fixture::new();
        f.tailer.discovery_clock(now_ms().saturating_sub(5_000), 0);
        let file = project(&f).join("live.jsonl");
        std::fs::write(&file, claude_p_lines("sdk-cli")).unwrap();
        f.tailer.discover_once();
        assert!(f.tailer.is_watching(&file));
        f.tailer.poll_once();
        assert_eq!(f.kinds(), vec![Kind::SessionStart, Kind::Prompt, Kind::ToolStart, Kind::ToolEnd, Kind::Message]);
        let seen = f.seen.lock().unwrap();
        assert!(seen.iter().all(|e| e.session_id == "live" && e.project.as_deref() == Some("C:\\Users\\u\\Aether")), "{seen:?}");
        assert_eq!(seen[1].text.as_deref(), Some("Audita src/lib.rs"));
        assert_eq!((seen[2].tool.as_deref(), seen[2].detail.as_deref(), seen[2].call_id.as_deref()), (Some("Read"), Some("src/lib.rs"), Some("t1")));
        assert_eq!((seen[3].tool.as_deref(), seen[3].status), (Some("Read"), Some(crate::model::Status::Ok)), "the result ends the tool it names");
        assert_eq!(seen[2].model.as_deref(), Some("claude-haiku-5-5"));
        drop(seen);
        // Taken once: a second scan neither restarts it nor announces it again.
        f.tailer.discover_once();
        f.tailer.poll_once();
        assert_eq!(f.kinds().len(), 5);
    }

    #[test]
    fn an_interactive_transcript_without_hooks_is_followed_too() {
        let f = Fixture::new();
        f.tailer.discovery_clock(now_ms().saturating_sub(5_000), 0);
        let file = project(&f).join("cli.jsonl");
        std::fs::write(&file, claude_p_lines("cli")).unwrap();
        f.tailer.discover_once();
        assert!(f.tailer.is_watching(&file));
    }

    #[test]
    fn a_gentle_shell_sdk_transcript_and_one_from_before_the_tailer_are_never_taken() {
        let f = Fixture::new();
        let dir = project(&f);
        let before = dir.join("before.jsonl");
        std::fs::write(&before, claude_p_lines("sdk-cli")).unwrap();
        // The tailer started well after that file was created.
        f.tailer.discovery_clock(now_ms() + 10_000, 0);
        f.tailer.discover_once();
        assert!(!f.tailer.is_watching(&before), "an old transcript is history, not a live session");
        f.tailer.discovery_clock(now_ms().saturating_sub(5_000), 0);
        let gentle = dir.join("gentle.jsonl");
        std::fs::write(&gentle, claude_p_lines("sdk-ts")).unwrap();
        f.tailer.discover_once();
        f.tailer.poll_once();
        assert!(!f.tailer.is_watching(&gentle), "Gentle Shell shows its own sessions");
        assert!(f.kinds().is_empty());
    }

    #[test]
    fn a_young_transcript_or_one_without_its_entrypoint_yet_waits_and_is_taken_later() {
        let f = Fixture::new();
        f.tailer.discovery_clock(now_ms().saturating_sub(5_000), 60_000);
        let file = project(&f).join("young.jsonl");
        std::fs::write(&file, claude_p_lines("sdk-cli")).unwrap();
        f.tailer.discover_once();
        assert!(!f.tailer.is_watching(&file), "too young: a hook may still name it");
        f.tailer.discovery_clock(now_ms().saturating_sub(5_000), 0);
        f.tailer.discover_once();
        assert!(f.tailer.is_watching(&file), "pending files are looked at again even when their folder did not change");

        let empty = project(&f).join("empty.jsonl");
        std::fs::write(&empty, "{\"type\":\"queue-operation\"}\n").unwrap();
        f.tailer.discover_once();
        assert!(!f.tailer.is_watching(&empty));
        std::fs::write(&empty, claude_p_lines("sdk-cli")).unwrap();
        f.tailer.discover_once();
        assert!(f.tailer.is_watching(&empty), "taken once its head says what it is");
    }

    #[test]
    fn discover_once_caches_unchanged_pending_head_info_and_reprobes_on_growth() {
        let f = Fixture::new();
        f.tailer.discovery_clock(now_ms().saturating_sub(5_000), 0);
        let file = project(&f).join("pending.jsonl");
        std::fs::write(&file, "{\"type\":\"queue-operation\"}\n").unwrap();

        HEAD_PROBES.with(|c| c.set(0));
        for _ in 0..4 {
            f.tailer.discover_once();
            assert!(!f.tailer.is_watching(&file));
        }
        assert_eq!(HEAD_PROBES.with(|c| c.get()), 1, "unchanged pending file must only be head-probed once");

        f.append("C--Users-u-Aether/pending.jsonl", &claude_p_lines("sdk-cli"));
        f.tailer.discover_once();
        assert!(f.tailer.is_watching(&file), "growing pending file must be reprobed and adopted");
        assert_eq!(HEAD_PROBES.with(|c| c.get()), 2);
    }

    #[test]
    fn a_transcript_a_hook_named_keeps_its_tools_to_the_hooks_and_an_unwatched_one_is_never_taken_back() {
        let f = Fixture::new();
        f.tailer.discovery_clock(now_ms().saturating_sub(5_000), 0);
        let dir = project(&f);
        let hooked = dir.join("hooked.jsonl");
        std::fs::write(&hooked, "").unwrap();
        assert!(f.tailer.watch(&hooked));
        std::fs::write(&hooked, claude_p_lines("cli")).unwrap();
        f.tailer.discover_once();
        f.tailer.poll_once();
        assert_eq!(f.kinds(), vec![Kind::Message], "the hooks report its prompt and tools, never twice");

        let dropped = dir.join("dropped.jsonl");
        std::fs::write(&dropped, "").unwrap();
        assert!(f.tailer.watch(&dropped));
        assert!(f.tailer.unwatch(&dropped));
        std::fs::write(&dropped, claude_p_lines("sdk-cli")).unwrap();
        f.tailer.discover_once();
        assert!(!f.tailer.is_watching(&dropped), "let go for good");
    }

    #[test]
    fn a_hookless_session_s_sub_agents_are_hookless_too() {
        let f = Fixture::new();
        f.tailer.discovery_clock(now_ms().saturating_sub(5_000), 0);
        let file = project(&f).join("live.jsonl");
        std::fs::write(&file, claude_p_lines("sdk-cli")).unwrap();
        f.tailer.discover_once();
        f.tailer.poll_once();
        let subs = project(&f).join("live").join("subagents");
        std::fs::create_dir_all(&subs).unwrap();
        std::fs::write(subs.join("agent-a1.jsonl"), [
            r#"{"type":"user","sessionId":"live","isSidechain":true,"message":{"role":"user","content":"Busca las funciones"}}"#,
            r#"{"type":"assistant","sessionId":"live","isSidechain":true,"message":{"content":[{"type":"tool_use","id":"t9","name":"Grep","input":{"pattern":"fn"}}]}}"#,
        ].map(|l| l.to_owned() + "\n").concat()).unwrap();
        f.tailer.poll_once();
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen.iter().filter(|e| e.kind == Kind::Prompt).count(), 1, "only the session's own prompt, not the sub-agent's task");
        let tool = seen.iter().find(|e| e.kind == Kind::ToolStart && e.tool.as_deref() == Some("Grep")).expect("the sub-agent's tool");
        assert_eq!(tool.actor.as_deref(), Some("subagent"));
        assert!(tool.actor_id.is_some());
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

    #[test]
    fn aether_own_claude_native_session_in_assistant_workspace_emits_nothing_while_user_session_still_appears() {
        let f = Fixture::new();
        f.tailer.discovery_clock(now_ms().saturating_sub(5_000), 0);
        let ws = crate::assistant::provider_workspace("claude").to_string_lossy().into_owned();
        let ws_json = serde_json::to_string(&ws).unwrap();
        let motor_dir = f.root.join(crate::assistant::claude_encoded_dir(&ws));
        std::fs::create_dir_all(&motor_dir).unwrap();
        let motor_file = motor_dir.join("motor-uuid.jsonl");
        let motor_lines = [
            format!(r#"{{"type":"user","entrypoint":"sdk-cli","sessionId":"motor-uuid","cwd":{ws_json},"message":{{"role":"user","content":"¿cómo van mis agentes?"}}}}"#),
            format!(r#"{{"type":"assistant","sessionId":"motor-uuid","cwd":{ws_json},"message":{{"model":"claude-fable-5-2","content":[{{"type":"tool_use","id":"t1","name":"mcp__aether__git","input":{{"op":"status"}}}}]}}}}"#),
            format!(r#"{{"type":"assistant","sessionId":"motor-uuid","cwd":{ws_json},"message":{{"model":"claude-fable-5-2","content":[{{"type":"text","text":"Todo en orden."}}]}}}}"#),
        ].map(|l| l + "\n").concat();
        std::fs::write(&motor_file, motor_lines).unwrap();

        let real_file = project(&f).join("real-user.jsonl");
        std::fs::write(&real_file, claude_p_lines("sdk-cli").replace("\"live\"", "\"real-user\"")).unwrap();

        f.tailer.discover_once();
        f.tailer.poll_once();

        assert!(!f.tailer.is_watching(&motor_file), "AETHER's own Claude motor session must never be watched");
        assert!(f.tailer.is_watching(&real_file), "a real user Claude -p session must still be watched");
        let seen = f.seen.lock().unwrap();
        assert!(!seen.iter().any(|e| e.session_id == "motor-uuid"), "motor session must emit nothing: {seen:?}");
        assert!(seen.iter().any(|e| e.session_id == "real-user" && e.kind == Kind::SessionStart));
        assert!(seen.iter().any(|e| e.session_id == "real-user" && e.kind == Kind::Prompt));
    }

    #[test]
    fn claude_session_with_inference_marker_prompt_is_dropped_while_mid_prompt_mention_stays_visible() {
        let f = Fixture::new();
        f.tailer.discovery_clock(now_ms().saturating_sub(5_000), 0);
        let mark = crate::assistant::INFERENCE_MARKER;
        let own_file = project(&f).join("marked.jsonl");
        std::fs::write(
            &own_file,
            format!(
                "{{\"type\":\"user\",\"entrypoint\":\"sdk-cli\",\"sessionId\":\"marked\",\"cwd\":\"C:\\\\Users\\\\u\\\\Aether\",\"message\":{{\"role\":\"user\",\"content\":\"{mark}\\nsummarise\"}}}}\n\
                 {{\"type\":\"assistant\",\"sessionId\":\"marked\",\"cwd\":\"C:\\\\Users\\\\u\\\\Aether\",\"message\":{{\"model\":\"claude-fable-5-2\",\"content\":[{{\"type\":\"text\",\"text\":\"ok\"}}]}}}}\n"
            ),
        ).unwrap();
        let mention_file = project(&f).join("mention.jsonl");
        std::fs::write(
            &mention_file,
            format!(
                "{{\"type\":\"user\",\"entrypoint\":\"cli\",\"sessionId\":\"mention\",\"cwd\":\"C:\\\\Users\\\\u\\\\Aether\",\"message\":{{\"role\":\"user\",\"content\":\"explain {mark} please\"}}}}\n"
            ),
        ).unwrap();

        f.tailer.discover_once();
        f.tailer.poll_once();

        assert!(!f.tailer.is_watching(&own_file));
        assert!(f.tailer.is_watching(&mention_file));
        let seen = f.seen.lock().unwrap();
        assert!(!seen.iter().any(|e| e.session_id == "marked"));
        assert!(seen.iter().any(|e| e.session_id == "mention" && e.kind == Kind::Prompt));
    }
}
