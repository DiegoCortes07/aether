//! Bounded passive follower of brain/<conversation>/.system_generated/logs/transcript.jsonl.
use crate::agy_session::{AgyParser, AgySubagentMeta};
use crate::collector::{now_ms, Sink};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_REPLAY_BYTES: u64 = 16 * 1024 * 1024;
const MAX_SETTINGS_BYTES: u64 = 256 * 1024;
const MAX_BRIDGE_MAP_BYTES: u64 = 1024 * 1024;
const MAX_HISTORY_TAIL_BYTES: u64 = 512 * 1024;
const MAX_DISCOVERED: usize = 4096;
const MAX_FOLLOWED: usize = 150;
const MAX_PARKED: usize = 150;
/// The 500 ms loop looks for new conversations once in this many ticks (about every two seconds).
const SCAN_EVERY_TICKS: u32 = 4;
const MAX_READ_PER_TICK: u64 = 4 * 1024 * 1024;
const MAX_PARTIAL_BYTES: usize = 8 * 1024 * 1024;

// Same bounded line semantics as linefeed, with an explicit upper bound for startup snapshots.
#[derive(Default)]
struct Cursor { offset: u64, partial: Vec<u8> }
struct Poll { grew: bool, lines: Vec<String> }
impl Cursor {
    fn at_start() -> Self { Self::default() }
    fn at_offset(offset: u64) -> Self { Self { offset, partial: Vec::new() } }
    fn at_end(path: &Path) -> Self { Self::at_offset(std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)) }
    fn offset(&self) -> u64 { self.offset }
    fn poll(&mut self, path: &Path) -> Poll { self.poll_to(path, u64::MAX) }
    fn poll_to(&mut self, path: &Path, upper: u64) -> Poll {
        let none = || Poll { grew: false, lines: Vec::new() };
        let Ok(len) = std::fs::metadata(path).map(|m| m.len()) else { return none(); };
        if len < self.offset { self.offset = 0; self.partial.clear(); }
        let end = len.min(upper);
        if end <= self.offset { return none(); }
        let Ok(mut file) = std::fs::File::open(path) else { return none(); };
        if file.seek(SeekFrom::Start(self.offset)).is_err() { return none(); }
        let mut buf = Vec::new();
        if file.take((end - self.offset).min(MAX_READ_PER_TICK)).read_to_end(&mut buf).is_err() { return none(); }
        if buf.is_empty() { return none(); }
        self.offset += buf.len() as u64;
        self.partial.extend_from_slice(&buf);
        let mut lines = Vec::new();
        if let Some(pos) = self.partial.iter().rposition(|b| *b == b'\n') {
            let remainder = self.partial.split_off(pos + 1);
            let complete = std::mem::replace(&mut self.partial, remainder);
            for raw in complete.split(|b| *b == b'\n') {
                let text = String::from_utf8_lossy(raw);
                let text = text.trim();
                if !text.is_empty() { lines.push(text.to_owned()); }
            }
        }
        if self.partial.len() > MAX_PARTIAL_BYTES { self.partial.clear(); }
        Poll { grew: true, lines }
    }
}

pub fn default_roots() -> Vec<PathBuf> {
    vec![std::env::var_os("AGENT_RADAR_AGY_DIR").map(PathBuf::from).unwrap_or_else(|| {
        std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from).unwrap_or_default().join(".gemini/antigravity-cli")
    }).join("brain")]
}
/// Where the pi Antigravity bridge records which agy conversation backs each pi session
/// (`sid:<pi-session>@acp` → `conversationId`): `<base>/antigravity-bridge/sessions.json` for every Gentle Shell base
/// whose `sessions` (or `gentle-agents/sessions`) root is watched.
pub fn bridge_maps(pi_roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for root in pi_roots {
        if root.file_name().and_then(|s| s.to_str()) != Some("sessions") { continue; }
        let Some(mut base) = root.parent() else { continue; };
        if base.file_name().and_then(|s| s.to_str()) == Some("gentle-agents") {
            let Some(p) = base.parent() else { continue; };
            base = p;
        }
        let map = base.join("antigravity-bridge").join("sessions.json");
        if !out.contains(&map) { out.push(map); }
    }
    out
}
/// A listed AGY mirror is suppressed as before. An unambiguous `sid:<id>@acp` key also names
/// the visible Pi session to which children of that mirror can link.
type BridgeMirrors = HashMap<String, Option<String>>;

fn read_bridge_mirrors(maps: &[PathBuf]) -> BridgeMirrors {
    let mut out = BridgeMirrors::new();
    for map in maps {
        if !controlled_file(map) || std::fs::metadata(map).map_or(true, |m| m.len() > MAX_BRIDGE_MAP_BYTES) { continue; }
        let Ok(text) = std::fs::read_to_string(map) else { continue; };
        let Ok(Value::Object(entries)) = serde_json::from_str::<Value>(&text) else { continue; };
        for (key, entry) in entries.into_iter().take(MAX_DISCOVERED) {
            let Some(id) = entry["conversationId"].as_str().map(str::trim).filter(|s| crate::agy_session::safe_conv_id(s)) else { continue; };
            let pi = key.strip_prefix("sid:").and_then(|s| s.strip_suffix("@acp"))
                .filter(|s| crate::agy_session::safe_conv_id(s));
            // Never choose between contradictory aliases. Suppression does not depend on the key.
            out.entry(id.to_owned()).and_modify(|old| {
                if old.as_deref() != pi { *old = None; }
            }).or_insert_with(|| pi.map(str::to_owned));
        }
    }
    out
}
#[cfg(test)]
thread_local! {
    /// Every path `controlled_file` checked on this thread, so a test can see which files were checked.
    static GUARDED: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}
fn controlled_file(path: &Path) -> bool {
    #[cfg(test)]
    GUARDED.with(|checked| checked.borrow_mut().push(path.to_path_buf()));
    path.ancestors().take(4).all(|p| std::fs::symlink_metadata(p)
        .is_ok_and(|m| !m.file_type().is_symlink())) && path.is_file()
}
/// What one file looked like when a reader last ran: its guard result, length and modification time.
type FileStamp = (bool, Option<(u64, SystemTime)>);

/// A reader's last answer and the stamps of the files it read.
struct Memo<T> {
    stamps: Vec<FileStamp>,
    value: T,
}

/// The stamps of `paths`, or None when a file exists but has no modification time (then nothing is remembered).
fn stamps(paths: &[PathBuf]) -> Option<Vec<FileStamp>> {
    paths.iter().map(|path| {
        let guarded = controlled_file(path);
        match std::fs::metadata(path) {
            Ok(meta) => Some((guarded, Some((meta.len(), meta.modified().ok()?)))),
            Err(_) => Some((guarded, None)),
        }
    }).collect()
}

/// `read`'s answer, reused while every file in `inputs` keeps its guard result, length and modification time.
fn remembered<T: Clone>(memo: &Mutex<Option<Memo<T>>>, inputs: &[PathBuf], read: impl FnOnce() -> T) -> T {
    let Some(now) = stamps(inputs) else { return read(); };
    let mut memo = memo.lock().unwrap();
    if let Some(m) = memo.as_ref().filter(|m| m.stamps == now) { return m.value.clone(); }
    let value = read();
    *memo = Some(Memo { stamps: now, value: value.clone() });
    value
}

/// The folders `read_agy_defaults` looks in: the parent of a `brain` root, then the root itself.
fn agy_bases(root: &Path) -> Vec<PathBuf> {
    let mut bases = Vec::new();
    if root.file_name().and_then(|s| s.to_str()) == Some("brain") {
        if let Some(p) = root.parent() { bases.push(p.to_path_buf()); }
    }
    bases.push(root.to_path_buf());
    bases
}

/// Every file `read_agy_defaults` may read.
fn defaults_inputs(roots: &[PathBuf]) -> Vec<PathBuf> {
    roots.iter().flat_map(|root| agy_bases(root)).flat_map(|base| [base.join("settings.json"), base.join("history.jsonl")]).collect()
}

fn read_agy_defaults(roots: &[PathBuf]) -> (Option<String>, HashMap<String, String>) {
    let mut default_model: Option<String> = None;
    let mut workspaces: HashMap<String, String> = HashMap::new();
    for root in roots {
        for base in agy_bases(root) {
            let settings_path = base.join("settings.json");
            if default_model.is_none() && controlled_file(&settings_path) {
                if let Ok(meta) = std::fs::metadata(&settings_path) {
                    if meta.len() <= MAX_SETTINGS_BYTES {
                        if let Ok(text) = std::fs::read_to_string(&settings_path) {
                            if let Ok(v) = serde_json::from_str::<Value>(&text) {
                                if let Some(m) = v["model"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                                    default_model = Some(m.to_owned());
                                }
                            }
                        }
                    }
                }
            }
            let history_path = base.join("history.jsonl");
            if controlled_file(&history_path) {
                if let Ok(mut file) = std::fs::File::open(&history_path) {
                    if let Ok(meta) = file.metadata() {
                        let skip = meta.len().saturating_sub(MAX_HISTORY_TAIL_BYTES);
                        if skip > 0 {
                            let _ = file.seek(SeekFrom::Start(skip));
                        }
                        let mut buf = Vec::new();
                        if file.take(MAX_HISTORY_TAIL_BYTES).read_to_end(&mut buf).is_ok() {
                            let text = String::from_utf8_lossy(&buf);
                            let lines = if skip > 0 {
                                text.split_once('\n').map_or("", |(_, rest)| rest)
                            } else {
                                text.as_ref()
                            };
                            for line in lines.lines() {
                                let Ok(v) = serde_json::from_str::<Value>(line) else { continue; };
                                let Some(cid) = v["conversationId"].as_str().map(str::trim).filter(|s| !s.is_empty()) else { continue; };
                                let Some(ws) = v["workspace"].as_str().map(str::trim).filter(|s| !s.is_empty() && !s.chars().any(char::is_control)) else { continue; };
                                workspaces.insert(cid.to_owned(), ws.to_owned());
                            }
                        }
                    }
                }
            }
        }
    }
    (default_model, workspaces)
}
struct Followed {
    conversation: String,
    cursor: Cursor,
    parser: AgyParser,
    last_len: u64,
    history_until: u64,
    replayed: bool,
}
pub struct AgyWatcher {
    sink: Sink,
    capture: Arc<AtomicBool>,
    roots: Vec<PathBuf>,
    /// `bridge_maps`: conversations listed there back a pi session and are never emitted.
    bridge: Vec<PathBuf>,
    files: Mutex<HashMap<PathBuf, Followed>>,
    parked: Mutex<HashMap<PathBuf, Followed>>,
    known: Mutex<HashSet<PathBuf>>,
    replay: Mutex<HashSet<String>>,
    initialized: AtomicBool,
    started_ms: u64,
    stop: AtomicBool,
    defaults_memo: Mutex<Option<Memo<(Option<String>, HashMap<String, String>)>>>,
    mirrors_memo: Mutex<Option<Memo<BridgeMirrors>>>,
}
impl AgyWatcher {
    pub fn new(sink: Sink, capture: Arc<AtomicBool>, roots: Vec<PathBuf>) -> Arc<Self> {
        Self::with_bridge(sink, capture, roots, Vec::new())
    }
    /// Like `new`, also reading the pi bridge's session maps (`bridge_maps`).
    pub fn with_bridge(sink: Sink, capture: Arc<AtomicBool>, roots: Vec<PathBuf>, bridge: Vec<PathBuf>) -> Arc<Self> {
        let me = Arc::new(Self { sink, capture, roots, bridge, files:Mutex::new(HashMap::new()), parked: Mutex::new(HashMap::new()), known: Mutex::new(HashSet::new()), replay: Mutex::new(HashSet::new()), initialized: AtomicBool::new(false), started_ms: now_ms(), stop: AtomicBool::new(false), defaults_memo: Mutex::new(None), mirrors_memo: Mutex::new(None) });
        me.scan(); // Snapshot existing transcripts at EOF before returning to the caller.
        me
    }
    pub fn replay_history(&self, session_ids: impl IntoIterator<Item = String>) {
        self.replay.lock().unwrap().extend(session_ids);
    }
    /// agy's default model and the workspace of each conversation (`read_agy_defaults`), read again only when one of
    /// its files changed: every tick asks, and the history tail alone is up to 512 KiB of JSON lines.
    fn defaults(&self) -> (Option<String>, HashMap<String, String>) {
        remembered(&self.defaults_memo, &defaults_inputs(&self.roots), || read_agy_defaults(&self.roots))
    }
    /// Conversations that mirror a pi session (`read_bridge_mirrors`), read again only when a map changed.
    fn mirrors(&self) -> BridgeMirrors {
        remembered(&self.mirrors_memo, &self.bridge, || read_bridge_mirrors(&self.bridge))
    }
    fn emit(&self, mut event: crate::model::AgentEvent, mirrors: &BridgeMirrors) {
        // Keep native conversation IDs inside the parser for transcript lookups. Translate only
        // the parent reference that consumers see, not the child's identity or provider.
        if let Some(pi) = event.parent_session_id.as_deref().and_then(|id| id.strip_prefix("agy:"))
            .and_then(|id| mirrors.get(id)).and_then(Option::as_ref) {
            event.parent_session_id = Some(pi.clone());
        }
        if !self.capture.load(Ordering::Relaxed) { crate::agy_session::withhold_capture(&mut event); }
        (self.sink)(event);
    }
    fn emit_history(&self, path: &Path, conversation: &str, history_until: u64, meta: Option<&AgySubagentMeta>, project: Option<&str>, default_model: Option<&str>) {
        let mut bytes = Vec::new();
        let Ok(file) = std::fs::File::open(path) else { return; };
        if file.take(history_until.min(MAX_REPLAY_BYTES)).read_to_end(&mut bytes).is_err() { return; }
        let end = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        let mut parser = AgyParser::new(conversation);
        parser.set_defaults(project, default_model);
        if let Some(m) = meta {
            let _ = parser.attach_meta(m, self.started_ms);
        }
        let now = now_ms();
        let mirrors = self.mirrors();
        for line in String::from_utf8_lossy(&bytes[..end]).lines().map(str::trim).filter(|l| !l.is_empty()) {
            let capture = self.capture.load(Ordering::Relaxed);
            for e in parser.parse_line(line, now, capture) { self.emit(e, &mirrors); }
        }
    }
    /// Headless startup only: replay timestamped recent evidence, never an undated record or
    /// evidence at/before a known session end.
    pub(crate) fn replay_recent_history(&self, memory: &crate::persistence::Memory) {
        let (default_model, workspaces) = self.defaults();
        let mirrors = self.mirrors();
        let mut files = self.files.lock().unwrap();
        let spawned: HashMap<_, _> = files.values().flat_map(|f| f.parser.spawned().iter())
            .map(|(k, v)| (k.clone(), v.clone())).collect();
        for (path, f) in files.iter_mut() {
            if mirrors.contains_key(&f.conversation) { f.parser.hide(); }
            if f.replayed || f.last_len > MAX_REPLAY_BYTES || !controlled_file(path) { continue; }
            // Complete the startup snapshot: Cursor::poll is bounded to 4 MiB per call.
            while f.cursor.offset() < f.last_len {
                let poll = f.cursor.poll_to(path, f.last_len);
                if !poll.grew { break; }
                for line in poll.lines { let _ = f.parser.parse_line(&line, 0, false); }
            }
            f.history_until = f.cursor.offset();
            f.replayed = true;
            if f.parser.is_hidden() { continue; }
            // Prime the live parser too: otherwise its next poll emits a synthetic metadata
            // SessionStart at the current time for an entirely historical child.
            if let Some(meta) = spawned.get(&f.conversation) { let _ = f.parser.attach_meta(meta, 0); }
            let Ok(record) = memory.session_result(f.parser.session_id()) else { continue; };
            let closed = record.and_then(|r| {
                if r.status == "closed" { Some(r.closed_at.unwrap_or(u64::MAX)) } else { None }
            });
            let Ok(file) = std::fs::File::open(path) else { continue; };
            let mut bytes = Vec::new();
            if file.take(f.history_until.min(MAX_REPLAY_BYTES)).read_to_end(&mut bytes).is_err() { continue; }
            let end = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
            let mut parser = AgyParser::new(&f.conversation);
            parser.set_defaults(workspaces.get(&f.conversation).map(String::as_str), default_model.as_deref());
            if let Some(meta) = spawned.get(&f.conversation) { let _ = parser.attach_meta(meta, 0); }
            let now = now_ms();
            for line in String::from_utf8_lossy(&bytes[..end]).lines().map(str::trim).filter(|l| !l.is_empty()) {
                let ts = serde_json::from_str::<Value>(line).ok().and_then(|v| v["created_at"].as_str().and_then(crate::timeutil::parse_iso_ms));
                let capture = self.capture.load(Ordering::Relaxed);
                let events = parser.parse_line(line, ts.unwrap_or(0), capture);
                if !ts.is_some_and(|t| t <= now && now - t <= crate::assistant::LIVE_WINDOW_MS
                    && closed.is_none_or(|end| t > end)) { continue; }
                for event in events { self.emit(event, &mirrors); }
            }
        }
    }
    pub fn scan(&self) {
        let initial = !self.initialized.swap(true, Ordering::Relaxed);
        let (default_model, workspaces) = self.defaults();
        let mut files = self.files.lock().unwrap();
        let mut parked = self.parked.lock().unwrap();
        let mut known = self.known.lock().unwrap();
        let mut discovered = Vec::new();
        let mut present = HashSet::new();
        for root in &self.roots {
            let Ok(entries) = std::fs::read_dir(root) else { continue; };
            for entry in entries.take(MAX_DISCOVERED).flatten() {
                if discovered.len() >= MAX_DISCOVERED { break; }
                if !entry.file_type().is_ok_and(|t| t.is_dir()) { continue; }
                let mut path = entry.path();
                // The last lookup is the transcript's own, and it is not a link: it already says what following it
                // would (file or not, length, times), so no second lookup of the same file.
                let mut last = None;
                for part in [".system_generated", "logs", "transcript.jsonl"] {
                    path.push(part);
                    last = std::fs::symlink_metadata(&path).ok().filter(|m| !m.file_type().is_symlink());
                    if last.is_none() { break; }
                }
                let Some(meta) = last else { continue; };
                if !present.insert(path.clone()) { continue; }
                if !meta.is_file() { continue; }
                let created = meta.created().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|t| t.as_millis() as u64);
                discovered.push((path, entry.file_name().to_string_lossy().into_owned(), meta.len(), created, meta.modified().unwrap_or(UNIX_EPOCH)));
            }
        }
        discovered.sort_by(|a, b| b.4.cmp(&a.4).then_with(|| a.0.cmp(&b.0)));
        let selected: HashSet<_> = discovered.iter().take(MAX_FOLLOWED).map(|d| d.0.clone()).collect();
        let leaving: Vec<_> = files.keys().filter(|p| !selected.contains(*p)).cloned().collect();
        for path in leaving {
            if let Some(f) = files.remove(&path) {
                if present.contains(&path) { parked.insert(path, f); }
            }
        }
        parked.retain(|path, _| present.contains(path));
        for (path, conversation, last_len, created, _) in discovered.iter().take(MAX_FOLLOWED) {
            if files.contains_key(path) { continue; }
            if let Some(f) = parked.remove(path) { files.insert(path.clone(), f); continue; }
            let new = !initial && !known.contains(path) && created.is_some_and(|t| t >= self.started_ms);
            let mut parser = AgyParser::new(conversation);
            parser.set_defaults(workspaces.get(conversation).map(String::as_str), default_model.as_deref());
            let cursor = if new {
                Cursor::at_start()
            } else if *last_len <= MAX_REPLAY_BYTES {
                let mut c = Cursor::at_start();
                while c.offset() < *last_len {
                    let poll = c.poll_to(path, *last_len);
                    if !poll.grew { break; }
                    for line in poll.lines { let _ = parser.parse_line(&line, self.started_ms, false); }
                }
                c
            } else {
                Cursor::at_offset(*last_len)
            };
            let history_until = if new { 0 } else { cursor.offset() };
            files.insert(path.clone(), Followed { conversation: conversation.clone(), cursor, parser, last_len: *last_len, history_until, replayed: new });
        }
        while parked.len() > MAX_PARKED {
            let oldest = parked.keys().min_by_key(|p| std::fs::metadata(p).ok().and_then(|m| m.modified().ok()).unwrap_or(UNIX_EPOCH)).cloned();
            if let Some(path) = oldest { parked.remove(&path); } else { break; }
        }
        *known = discovered.into_iter().map(|d| d.0).collect();
        let mirrors = self.mirrors();
        for f in files.values_mut() {
            f.parser.set_defaults(workspaces.get(&f.conversation).map(String::as_str), default_model.as_deref());
            if mirrors.contains_key(&f.conversation) { f.parser.hide(); }
        }
    }
    pub fn follow_once(&self) {
        let (default_model, workspaces) = self.defaults();
        let mirrors = self.mirrors();
        let replay = self.replay.lock().unwrap().clone();
        let mut files = self.files.lock().unwrap();
        let mut spawned: HashMap<String, AgySubagentMeta> = HashMap::new();
        for f in files.values_mut() {
            if mirrors.contains_key(&f.conversation) { f.parser.hide(); }
            f.parser.set_defaults(workspaces.get(&f.conversation).map(String::as_str), default_model.as_deref());
            for (k, v) in f.parser.spawned() {
                spawned.insert(k.clone(), v.clone());
            }
        }
        let mut order: Vec<PathBuf> = files.keys().cloned().collect();
        order.sort_by_key(|p| {
            files.get(p).is_some_and(|f| f.parser.is_subagent() || spawned.contains_key(&f.conversation))
        });

        // A replay this file asked for and has not had yet (`replay_history`): it reads the file's history.
        // Replaying a parent conversation also replays its preexisting subagent children so they appear nested.
        let wants = |id: &str| replay.contains(id) || id.strip_prefix("agy:").is_some_and(|raw| replay.contains(raw));
        let replay_due = |f: &Followed, spawned: &HashMap<String, AgySubagentMeta>| !f.replayed && f.history_until > 0 && !replay.is_empty()
            && (wants(f.parser.session_id())
                || f.parser.parent_session_id().is_some_and(wants)
                || spawned.get(&f.conversation).is_some_and(|m| wants(&m.parent_session_id)));
        for path in order {
            // Nothing to read and nothing to emit: same length, everything read, no replay due and no subagent metadata
            // to attach. Then the guard is skipped too (about five lookups per file, twice a second); it runs again
            // before any read, on the first tick the file changes or has something else to do.
            let Ok(meta) = std::fs::metadata(&path) else { continue; };
            let idle = files.get(&path).is_some_and(|f| meta.len() == f.last_len && f.cursor.offset() == f.last_len
                && !replay_due(f, &spawned) && !spawned.contains_key(&f.conversation));
            if idle { continue; }
            if !controlled_file(&path) { continue; }
            let Ok(meta) = std::fs::metadata(&path) else { continue; };
            let mut pending = Vec::new();
            let mut parent_id: Option<String> = None;
            let mut replay_self: Option<(PathBuf, String, u64, Option<AgySubagentMeta>)> = None;
            {
                let Some(f) = files.get_mut(&path) else { continue; };
                if meta.len() < f.last_len {
                    // Rotation is not permission to replay the replacement's old conversation.
                    f.cursor = Cursor::at_end(&path);
                    f.history_until = 0;
                    f.replayed = true;
                }
                f.last_len = meta.len();
                let was_replayed = f.replayed;
                if replay_due(f, &spawned) {
                    f.replayed = true;
                    if !f.parser.is_hidden() {
                        replay_self = Some((path.clone(), f.conversation.clone(), f.history_until, spawned.get(&f.conversation).cloned()));
                    }
                }
                let mut held_meta: Option<crate::model::AgentEvent> = None;
                let now = now_ms();
                let had_emitted = was_replayed && f.cursor.offset() > 0;
                if let Some(m) = spawned.get(&f.conversation) {
                    if let Some(ev) = f.parser.attach_meta(m, now) {
                        if had_emitted {
                            pending.push(ev);
                        } else if replay_self.is_none() {
                            // A child that was never emitted yet: its metadata (role, model, parent brief) goes out only together
                            // with the first lines it really produces, never alone for a purely historical child.
                            held_meta = Some(ev);
                        }
                    }
                }
                for line in f.cursor.poll(&path).lines {
                    let capture = self.capture.load(Ordering::Relaxed);
                    let now = now_ms();
                    let mut evs = f.parser.parse_line(&line, now, capture);
                    // agy stamps a step with the moment it began: a line read as it is written says when it was done.
                    for e in evs.iter_mut().filter(|e| e.kind != crate::model::Kind::Prompt) {
                        e.measured.get_or_insert_default().at = Some(now);
                    }
                    for (k, v) in f.parser.spawned() {
                        spawned.insert(k.clone(), v.clone());
                    }
                    pending.extend(evs);
                    // The metadata update (role, model and the parent's brief) follows the child's first lines instead of being dropped;
                    // `attach_meta` answers only when something changed, and the sink strips the brief when capture is off.
                    if let Some(m) = spawned.get(&f.conversation) {
                        if let Some(ev) = f.parser.attach_meta(m, now) { pending.push(ev); }
                    }
                }
                if let (Some(ev), false) = (held_meta, pending.is_empty()) { pending.push(ev); }
                if !pending.is_empty() {
                    parent_id = f.parser.parent_session_id().map(str::to_owned);
                }
            }

            if let Some((s_path, s_conv, s_until, s_meta)) = replay_self {
                self.emit_history(
                    &s_path,
                    &s_conv,
                    s_until,
                    s_meta.as_ref(),
                    workspaces.get(&s_conv).map(String::as_str),
                    default_model.as_deref(),
                );
            }

            if let Some(pid) = parent_id {
                let mut ancestors = Vec::new();
                let mut cursor_pid = Some(pid);
                while let Some(cur) = cursor_pid {
                    let Some(conv) = cur.strip_prefix("agy:") else { break; };
                    let found = files.iter_mut().find(|(_, pf)| pf.conversation == conv);
                    let Some((p_path, pf)) = found else { break; };
                    let next_pid = pf.parser.parent_session_id().map(str::to_owned);
                    if !pf.replayed && pf.history_until > 0 {
                        pf.replayed = true;
                        // A mirror parent is shown through its pi session, never replayed here.
                        if !pf.parser.is_hidden() {
                            ancestors.push((p_path.clone(), pf.conversation.clone(), pf.history_until, spawned.get(&pf.conversation).cloned()));
                        }
                    }
                    cursor_pid = next_pid;
                }
                for (p_path, p_conv, p_until, p_meta) in ancestors.into_iter().rev() {
                    self.emit_history(
                        &p_path,
                        &p_conv,
                        p_until,
                        p_meta.as_ref(),
                        workspaces.get(&p_conv).map(String::as_str),
                        default_model.as_deref(),
                    );
                }
            }

            for e in pending { self.emit(e, &mirrors); }
        }
    }
    pub fn spawn(self: &Arc<Self>) -> std::thread::JoinHandle<()> {
        let me = Arc::clone(self);
        std::thread::spawn(move || {
            // Finding new conversations stats every one of them (3 lookups each), so it runs every
            // SCAN_EVERY_TICKS ticks; following what the known ones append runs on every tick.
            let mut tick = 0u32;
            while !me.stop.load(Ordering::Relaxed) {
                if tick % SCAN_EVERY_TICKS == 0 { me.scan(); }
                tick = tick.wrapping_add(1);
                me.follow_once();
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

    /// Every tick asked for the settings, the history tail (up to 512 KiB, parsed line by line) and the bridge map
    /// again; an unchanged file is now answered from the last read, a new length or modification time reads it again.
    #[test]
    fn unchanged_agy_settings_history_and_bridge_map_are_not_read_again_and_changed_ones_are() {
        let agy_dir = std::env::temp_dir().join(format!("agy-memo-{}", uuid::Uuid::new_v4()));
        let root = agy_dir.join("brain");
        std::fs::create_dir_all(&root).unwrap();
        let settings = agy_dir.join("settings.json");
        let history = agy_dir.join("history.jsonl");
        let map = agy_dir.join("antigravity-bridge").join("sessions.json");
        std::fs::create_dir_all(map.parent().unwrap()).unwrap();
        let stamp = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
        let put = |path: &Path, text: &str, at: std::time::SystemTime| {
            std::fs::write(path, text).unwrap();
            std::fs::File::options().write(true).open(path).unwrap().set_modified(at).unwrap();
        };
        put(&settings, r#"{"model":"model-a"}"#, stamp);
        put(&history, "{\"conversationId\":\"conv-a\",\"workspace\":\"C:/one\"}\n", stamp);
        put(&map, r#"{"sid:x@acp":{"conversationId":"mirror-a"}}"#, stamp);
        let w = AgyWatcher::with_bridge(Arc::new(|_| {}), Arc::new(AtomicBool::new(false)), vec![root.clone()], vec![map.clone()]);
        let (model, workspaces) = w.defaults();
        assert_eq!(model.as_deref(), Some("model-a"));
        assert_eq!(workspaces.get("conv-a").map(String::as_str), Some("C:/one"));
        assert_eq!(w.mirrors()["mirror-a"].as_deref(), Some("x"));

        // Same lengths and times, new content: only a re-read could see it.
        put(&settings, r#"{"model":"model-b"}"#, stamp);
        put(&history, "{\"conversationId\":\"conv-a\",\"workspace\":\"C:/two\"}\n", stamp);
        put(&map, r#"{"sid:x@acp":{"conversationId":"mirror-b"}}"#, stamp);
        let (model, workspaces) = w.defaults();
        assert_eq!(model.as_deref(), Some("model-a"), "unchanged settings are answered from the last read");
        assert_eq!(workspaces.get("conv-a").map(String::as_str), Some("C:/one"));
        assert_eq!(w.mirrors()["mirror-a"].as_deref(), Some("x"));

        let later = stamp + Duration::from_secs(1);
        for path in [&settings, &history, &map] {
            std::fs::File::options().write(true).open(path).unwrap().set_modified(later).unwrap();
        }
        let (model, workspaces) = w.defaults();
        assert_eq!(model.as_deref(), Some("model-b"), "a new modification time reads the settings again");
        assert_eq!(workspaces.get("conv-a").map(String::as_str), Some("C:/two"));
        assert_eq!(w.mirrors()["mirror-b"].as_deref(), Some("x"));
        assert!(!w.mirrors().contains_key("mirror-a"));
        let _ = std::fs::remove_dir_all(&agy_dir);
    }

    /// The paths `controlled_file` checked on this thread since the last call.
    fn guarded_since_last_call() -> Vec<PathBuf> {
        GUARDED.with(|checked| std::mem::take(&mut *checked.borrow_mut()))
    }

    /// Every tick ran the guard (about five lookups) on every followed transcript, changed or not; an unchanged,
    /// fully read one is now left alone, and a grown one still passes the guard before its new line is read.
    #[test]
    fn unchanged_followed_transcripts_are_not_checked_again_and_a_grown_one_is_checked_before_it_is_read() {
        let root = std::env::temp_dir().join(format!("agy-idle-{}", uuid::Uuid::new_v4()));
        let path = root.join("conv/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let user = r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"synthetic"}"#;
        std::fs::write(&path, format!("{user}\n")).unwrap();
        let events = Arc::new(Mutex::new(Vec::<AgentEvent>::new()));
        let copy = events.clone();
        let w = AgyWatcher::new(Arc::new(move |e| copy.lock().unwrap().push(e)), Arc::new(AtomicBool::new(false)), vec![root.clone()]);
        w.follow_once();
        guarded_since_last_call();
        w.follow_once();
        w.follow_once();
        assert!(!guarded_since_last_call().contains(&path), "an unchanged, fully read transcript is not checked again");
        assert!(events.lock().unwrap().is_empty());

        writeln!(std::fs::OpenOptions::new().append(true).open(&path).unwrap(), "{}", user.replace("\"step_index\":0", "\"step_index\":1")).unwrap();
        w.follow_once();
        assert_eq!(guarded_since_last_call().iter().filter(|p| **p == path).count(), 1, "a grown transcript is checked before it is read");
        assert_eq!(events.lock().unwrap().len(), 1, "its new line is emitted on the same tick");
        w.follow_once();
        assert!(!guarded_since_last_call().contains(&path));
        assert_eq!(events.lock().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A child that already emitted and then stays unchanged still gets its role on the tick its parent names it:
    /// the skip above never holds back the metadata a parent's new line attaches.
    #[test]
    fn an_unchanged_child_gets_its_role_on_the_tick_its_parent_names_it() {
        let root = std::env::temp_dir().join(format!("agy-idle-child-{}", uuid::Uuid::new_v4()));
        let parent = root.join("parent-1/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(parent.parent().unwrap()).unwrap();
        std::fs::write(&parent, format!("{}\n", r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"investigate"}"#)).unwrap();
        let events = Arc::new(Mutex::new(Vec::<AgentEvent>::new()));
        let copy = events.clone();
        let w = AgyWatcher::new(Arc::new(move |e| copy.lock().unwrap().push(e)), Arc::new(AtomicBool::new(false)), vec![root.clone()]);
        std::thread::sleep(Duration::from_millis(30)); // the child is born after the watcher started, so it is live
        let child = root.join("child-1/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(child.parent().unwrap()).unwrap();
        std::fs::write(&child, format!("{}\n", serde_json::json!({"step_index": 0, "source": "SYSTEM", "type": "SYSTEM_MESSAGE", "status": "DONE",
            "content": "<SYSTEM_MESSAGE>\n[Message] timestamp=2026-11-03T02:49:37Z sender=parent-1 priority=MESSAGE_PRIORITY_HIGH content=short\n</SYSTEM_MESSAGE>"}))).unwrap();
        w.scan(); w.follow_once(); w.follow_once();
        assert!(events.lock().unwrap().iter().any(|e| e.session_id == "agy:child-1"), "the child emitted its first line");
        assert!(events.lock().unwrap().iter().all(|e| e.actor.as_deref() != Some("Researcher")), "no role before the parent names it");

        let invoke = serde_json::json!({"step_index": 1, "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE", "content": "Delegating",
            "tool_calls": [{"name": "invoke_subagent", "args": {"Prompt": "\"Map codebase\"", "Role": "\"Researcher\""}}]}).to_string();
        let created = serde_json::json!({"step_index": 2, "source": "MODEL", "type": "GENERIC", "status": "DONE",
            "content": "Created the following subagent:\n{\n  \"conversationId\":  \"child-1\"\n}\n"}).to_string();
        let mut file = std::fs::OpenOptions::new().append(true).open(&parent).unwrap();
        writeln!(file, "{invoke}\n{created}").unwrap();
        events.lock().unwrap().clear();
        w.follow_once();
        let seen = events.lock().unwrap();
        assert!(seen.iter().any(|e| e.session_id == "agy:child-1" && e.id == "agy:child-1:meta" && e.actor.as_deref() == Some("Researcher")),
            "the unchanged child's role goes out on the same tick: {:?}", seen.iter().map(|e| (e.session_id.clone(), e.kind, e.actor.clone())).collect::<Vec<_>>());
        drop(seen);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn agy_watcher_discovers_new_conversation_at_capacity() {
        let root = std::env::temp_dir().join(format!("agy-capacity-{}", uuid::Uuid::new_v4()));
        let line = r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"synthetic"}"#;
        for i in 0..150 {
            let path = root.join(format!("old-{i:03}/.system_generated/logs/transcript.jsonl"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, format!("{line}\n")).unwrap();
        }
        let seen = Arc::new(Mutex::new(Vec::<AgentEvent>::new()));
        let copy = seen.clone();
        let w = AgyWatcher::new(Arc::new(move |e| copy.lock().unwrap().push(e)),
            Arc::new(AtomicBool::new(false)), vec![root.clone()]);
        w.scan(); w.follow_once();
        assert!(seen.lock().unwrap().is_empty(), "existing files start at EOF");

        std::thread::sleep(Duration::from_millis(50));
        let path = root.join("new/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, format!("{line}\n")).unwrap();
        w.scan(); w.follow_once(); w.scan(); w.follow_once();
        let events = seen.lock().unwrap();
        assert_eq!(events.len(), 1, "new conversation is observed exactly once at capacity");
        assert_eq!(events[0].session_id, "agy:new");
        assert_eq!(events[0].kind, Kind::Prompt);
        assert!(events[0].text.is_none());
    }

    #[test]
    fn agy_watcher_resumes_evicted_conversation_without_duplicates() {
        let root = std::env::temp_dir().join(format!("agy-resume-{}", uuid::Uuid::new_v4()));
        let line = r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"synthetic"}"#;
        let path = |id: &str| root.join(id).join(".system_generated/logs/transcript.jsonl");
        let write = |id: &str| {
            let p = path(id);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, format!("{line}\n")).unwrap();
        };
        write("idle");
        std::thread::sleep(Duration::from_millis(100));
        for i in 0..149 { write(&format!("old-{i:03}")); }
        let seen = Arc::new(Mutex::new(Vec::<AgentEvent>::new()));
        let copy = seen.clone();
        let w = AgyWatcher::new(Arc::new(move |e| copy.lock().unwrap().push(e)),
            Arc::new(AtomicBool::new(false)), vec![root.clone()]);
        std::thread::sleep(Duration::from_millis(50));
        write("new");
        w.scan(); w.follow_once();
        std::thread::sleep(Duration::from_millis(50));
        writeln!(std::fs::OpenOptions::new().append(true).open(path("idle")).unwrap(), "{}",
            line.replace("\"step_index\":0", "\"step_index\":1")).unwrap();
        w.scan(); w.follow_once(); w.scan(); w.follow_once();
        let events = seen.lock().unwrap();
        assert_eq!(events.iter().filter(|e| e.session_id == "agy:new").count(), 1);
        assert_eq!(events.iter().filter(|e| e.session_id == "agy:idle").count(), 1,
            "an evicted transcript must resume when it grows: {events:?}");
        assert_eq!(events.len(), 2);
    }

    #[test]
    fn agy_watcher_history_does_not_consume_post_snapshot_append() {
        let root = std::env::temp_dir().join(format!("agy-snapshot-{}", uuid::Uuid::new_v4()));
        let path = root.join("old/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let long_line = format!("{}\n", " ".repeat(800_000));
        std::fs::write(&path, long_line.repeat(6)).unwrap();
        let memory = crate::persistence::Memory::open(&root.join("memory.db")).unwrap();
        let seen = Arc::new(Mutex::new(Vec::<AgentEvent>::new()));
        let copy = seen.clone();
        let w = AgyWatcher::new(Arc::new(move |e| copy.lock().unwrap().push(e)),
            Arc::new(AtomicBool::new(true)), vec![root]);
        writeln!(std::fs::OpenOptions::new().append(true).open(&path).unwrap(),
            "{}", r#"{"step_index":1,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"after snapshot"}"#).unwrap();
        w.replay_recent_history(&memory);
        w.follow_once(); w.follow_once();
        let events = seen.lock().unwrap();
        assert_eq!(events.len(), 1, "append is emitted once as live input");
        assert_eq!(events[0].text.as_deref(), Some("after snapshot"));
    }

    #[test]
    fn agy_watcher_history_stays_closed_while_a_wal_writer_is_active() {
        let root = std::env::temp_dir().join(format!("agy-lookup-{}", uuid::Uuid::new_v4()));
        let path = root.join("closed/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let now = now_ms();
        let ts = crate::assistant::fmt_utc(now - 60_000).replace(' ', "T");
        std::fs::write(&path, format!("{}\n", serde_json::json!({"step_index":0,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":ts,"content":"synthetic"}))).unwrap();
        let db = root.join("memory.db");
        let memory = crate::persistence::Memory::open(&db).unwrap();
        memory.observe(&AgentEvent::new(crate::model::Agent::Agy, "agy:closed", now - 10_000, Kind::SessionEnd));
        let lock = rusqlite::Connection::open(&db).unwrap();
        // WAL permits this reader to see the closed session while another connection holds a writer reservation.
        lock.execute_batch("BEGIN IMMEDIATE").unwrap();
        let seen = Arc::new(Mutex::new(Vec::<AgentEvent>::new()));
        let copy = seen.clone();
        let w = AgyWatcher::new(Arc::new(move |e| copy.lock().unwrap().push(e)),
            Arc::new(AtomicBool::new(true)), vec![root]);
        w.replay_recent_history(&memory);
        lock.execute_batch("ROLLBACK").unwrap();
        w.follow_once();
        assert!(seen.lock().unwrap().is_empty(), "unavailable session state must not resurrect history");
        assert_eq!(memory.session("agy:closed").unwrap().status, "closed");
    }

    #[test]
    fn agy_watcher_history_fails_closed_when_session_lookup_errors() {
        let root = std::env::temp_dir().join(format!("agy-lookup-error-{}", uuid::Uuid::new_v4()));
        let path = root.join("closed/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let now = now_ms();
        let ts = crate::assistant::fmt_utc(now - 60_000).replace(' ', "T");
        std::fs::write(&path, format!("{}\n", serde_json::json!({"step_index":0,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":ts,"content":"synthetic"}))).unwrap();
        let db = root.join("memory.db");
        let memory = crate::persistence::Memory::open(&db).unwrap();
        memory.observe(&AgentEvent::new(crate::model::Agent::Agy, "agy:closed", now - 10_000, Kind::SessionEnd));
        // An unreadable session table makes the lookup genuinely fail, independent of journal-mode locking semantics.
        rusqlite::Connection::open(&db).unwrap().execute_batch("DROP TABLE session_records").unwrap();
        let seen = Arc::new(Mutex::new(Vec::<AgentEvent>::new()));
        let copy = seen.clone();
        let w = AgyWatcher::new(Arc::new(move |e| copy.lock().unwrap().push(e)),
            Arc::new(AtomicBool::new(true)), vec![root]);
        w.replay_recent_history(&memory);
        w.follow_once();
        assert!(seen.lock().unwrap().is_empty(), "an unavailable session lookup must not resurrect history");
    }

    #[test]
    fn agy_watcher_does_not_emit_captured_tool_path_after_privacy_changes() {
        let root = std::env::temp_dir().join(format!("agy-privacy-path-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let capture = Arc::new(AtomicBool::new(true));
        let gate = capture.clone();
        let seen = Arc::new(Mutex::new(Vec::<AgentEvent>::new()));
        let copy = seen.clone();
        let watcher = AgyWatcher::new(Arc::new(move |event| {
            if event.kind == Kind::ModelCall { gate.store(false, Ordering::Relaxed); }
            copy.lock().unwrap().push(event);
        }), capture, vec![root.clone()]);
        std::thread::sleep(Duration::from_millis(50));
        let path = root.join("new/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let record = serde_json::json!({"step_index":0,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE",
            "content":"synthetic private response", "tool_calls":[{"name":"read_file","args":{"Path":"/synthetic/private-path"}}]});
        std::fs::write(path, format!("{record}\n")).unwrap();
        watcher.scan(); watcher.follow_once();
        let events = seen.lock().unwrap();
        assert_eq!(events.len(), 3);
        assert!(events.iter().all(|event| event.text.is_none()));
        assert!(!serde_json::to_string(&*events).unwrap().contains("/synthetic/private-path"),
            "tool path must not survive a disabled capture flag");
    }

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
        let mut w = AgyWatcher::new(sink, capture.clone(), vec![root.clone()]);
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
        let created_ms = std::fs::metadata(&new).unwrap().created().unwrap()
            .duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;
        // This fixture tests live discovery, not filesystem/wall-clock agreement.
        // Pin its logical startup boundary to birth time (inclusive); startup EOF
        // and partial/privacy assertions above still run through the real watcher.
        Arc::get_mut(&mut w).unwrap().started_ms = created_ms;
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

    #[test]
    fn agy_watcher_discovery_creation_boundary_preserves_no_replay_and_live_appends() {
        for start_delta in [-1_i64, 0, 1] {
            let root = std::env::temp_dir().join(format!("agy-boundary-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&root).unwrap();
            let events = Arc::new(Mutex::new(Vec::<AgentEvent>::new()));
            let copy = events.clone();
            let mut watcher = AgyWatcher::new(Arc::new(move |e| copy.lock().unwrap().push(e)),
                Arc::new(AtomicBool::new(false)), vec![root.clone()]);
            let path = root.join("discovered/.system_generated/logs/transcript.jsonl");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let user = r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"synthetic private prompt"}"#;
            std::fs::write(&path, format!("{user}\n")).unwrap();
            let created_ms = std::fs::metadata(&path).unwrap().created().unwrap()
                .duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;
            Arc::get_mut(&mut watcher).unwrap().started_ms = created_ms.checked_add_signed(start_delta).unwrap();
            watcher.scan(); watcher.follow_once(); watcher.scan(); watcher.follow_once();
            let expected = usize::from(start_delta <= 0);
            assert_eq!(events.lock().unwrap().len(), expected,
                "birth before startup is seeded silently; equal/after startup is live: {start_delta}");
            writeln!(std::fs::OpenOptions::new().append(true).open(&path).unwrap(), "{}",
                user.replace("\"step_index\":0", "\"step_index\":1")).unwrap();
            watcher.follow_once(); watcher.scan(); watcher.follow_once();
            let seen = events.lock().unwrap();
            assert_eq!(seen.len(), expected + 1, "append is live exactly once: {start_delta}");
            assert!(seen.iter().all(|e| e.kind == Kind::Prompt
                && e.session_id == "agy:discovered" && e.text.is_none()));
            assert!(!serde_json::to_string(&*seen).unwrap().contains("synthetic private prompt"));
        }
    }

    #[test]
    fn agy_watcher_links_subagent_to_preexisting_parent_and_replays_parent_context() {
        let root = std::env::temp_dir().join(format!("agy-{}", uuid::Uuid::new_v4()));
        let parent_path = root.join("parent-1/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(parent_path.parent().unwrap()).unwrap();
        let parent_user = r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"investigate subagents"}"#;
        let parent_invoke = serde_json::json!({
            "step_index": 1,
            "source": "MODEL",
            "type": "PLANNER_RESPONSE",
            "status": "DONE",
            "content": "Delegating to researcher",
            "tool_calls": [{
                "name": "invoke_subagent",
                "args": {
                    "Model": "\"flash\"",
                    "Prompt": "\"Map codebase\"",
                    "Role": "\"Codebase Researcher\"",
                    "TypeName": "\"research\""
                }
            }]
        }).to_string();
        let parent_created = serde_json::json!({
            "step_index": 2,
            "source": "MODEL",
            "type": "GENERIC",
            "status": "DONE",
            "content": "Created the following subagent:\n{\n  \"conversationId\":  \"child-1\",\n  \"workspaceUris\":  [\"file:///C:/Users/dev/agent-radar\"]\n}\n"
        }).to_string();
        std::fs::write(&parent_path, format!("{parent_user}\n{parent_invoke}\n{parent_created}\n")).unwrap();

        let events = Arc::new(Mutex::new(Vec::<AgentEvent>::new()));
        let copy = events.clone();
        let sink: Sink = Arc::new(move |e| copy.lock().unwrap().push(e));
        let w = AgyWatcher::new(sink, Arc::new(AtomicBool::new(true)), vec![root.clone()]);
        w.scan();
        w.follow_once();
        assert!(events.lock().unwrap().is_empty(), "preexisting parent stays silent until an active child links to it");

        std::thread::sleep(Duration::from_millis(30));
        let child_path = root.join("child-1/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(child_path.parent().unwrap()).unwrap();
        let child_step0 = serde_json::json!({
            "step_index": 0,
            "source": "SYSTEM",
            "type": "SYSTEM_MESSAGE",
            "status": "DONE",
            "content": "<SYSTEM_MESSAGE>\n[Message] timestamp=2026-11-03T02:49:37Z sender=parent-1 priority=MESSAGE_PRIORITY_HIGH content=Map codebase\n</SYSTEM_MESSAGE>"
        }).to_string();
        std::fs::write(&child_path, format!("{child_step0}\n")).unwrap();
        w.scan();
        w.follow_once();

        let seen = events.lock().unwrap();
        let parent_evs: Vec<_> = seen.iter().filter(|e| e.session_id == "agy:parent-1").collect();
        let child_evs: Vec<_> = seen.iter().filter(|e| e.session_id == "agy:child-1").collect();
        assert!(!parent_evs.is_empty(), "preexisting parent history is replayed when its subagent becomes active");
        assert!(!child_evs.is_empty(), "child emits live events");
        assert!(child_evs.iter().all(|e| {
            e.parent_session_id.as_deref() == Some("agy:parent-1")
                && e.actor.as_deref() == Some("Codebase Researcher")
                && e.actor_id.as_deref() == Some("child-1")
                && e.model.as_deref() == Some("flash")
        }));
    }


    fn parent_brief_probe(capture: bool) -> Vec<AgentEvent> {
        let root = std::env::temp_dir().join(format!("agy-{}", uuid::Uuid::new_v4()));
        let parent_path = root.join("parent-1/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(parent_path.parent().unwrap()).unwrap();
        let parent_user = r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"investigate"}"#;
        let parent_invoke = serde_json::json!({
            "step_index": 1, "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE", "content": "Delegating",
            "tool_calls": [{"name": "invoke_subagent", "args": {"Prompt": "\"PARENTBRIEF find the flaky tests\"", "Role": "\"Researcher\""}}]
        }).to_string();
        let parent_created = serde_json::json!({
            "step_index": 2, "source": "MODEL", "type": "GENERIC", "status": "DONE",
            "content": "Created the following subagent:\n{\n  \"conversationId\":  \"child-1\"\n}\n"
        }).to_string();
        std::fs::write(&parent_path, format!("{parent_user}\n{parent_invoke}\n{parent_created}\n")).unwrap();
        let events = Arc::new(Mutex::new(Vec::<AgentEvent>::new()));
        let copy = events.clone();
        let sink: Sink = Arc::new(move |e| copy.lock().unwrap().push(e));
        let w = AgyWatcher::new(sink, Arc::new(AtomicBool::new(capture)), vec![root.clone()]);
        w.scan();
        w.follow_once();
        std::thread::sleep(Duration::from_millis(30));
        let child_path = root.join("child-1/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(child_path.parent().unwrap()).unwrap();
        let step0 = serde_json::json!({
            "step_index": 0, "source": "SYSTEM", "type": "SYSTEM_MESSAGE", "status": "DONE",
            "content": "<SYSTEM_MESSAGE>\n[Message] timestamp=2026-11-03T02:49:37Z sender=parent-1 priority=MESSAGE_PRIORITY_HIGH content=short\n</SYSTEM_MESSAGE>"
        }).to_string();
        std::fs::write(&child_path, format!("{step0}\n")).unwrap();
        w.scan();
        w.follow_once();
        let seen = events.lock().unwrap().clone();
        let _ = std::fs::remove_dir_all(&root);
        seen
    }

    #[test]
    fn agy_watcher_forwards_the_parent_brief_on_the_child_only_with_capture_on() {
        let on = parent_brief_probe(true);
        assert!(on.iter().any(|e| e.session_id == "agy:child-1" && e.text.as_deref().is_some_and(|t| t.contains("PARENTBRIEF"))), "capture on: the child carries the parent brief: {:?}", on.iter().map(|e| (e.session_id.clone(), e.kind, e.text.clone())).collect::<Vec<_>>());
        let off = parent_brief_probe(false);
        assert!(!off.is_empty());
        assert!(off.iter().all(|e| !serde_json::to_string(e).unwrap().contains("PARENTBRIEF")), "capture off: no emitted event holds the parent brief");
    }
    #[test]
    fn agy_watcher_enriches_workspace_and_default_model_from_agy_dir_and_replays_hosted() {
        let agy_dir = std::env::temp_dir().join(format!("agy-dir-{}", uuid::Uuid::new_v4()));
        let root = agy_dir.join("brain");
        let conv_path = root.join("conv-1/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(conv_path.parent().unwrap()).unwrap();
        std::fs::write(
            agy_dir.join("settings.json"),
            r#"{"model":"Gemini 4 Argon (High)"}"#,
        ).unwrap();
        std::fs::write(
            agy_dir.join("history.jsonl"),
            "{\"display\":\"hello\",\"timestamp\":1,\"workspace\":\"C:\\\\Users\\\\dev\\\\agent-radar\",\"conversationId\":\"conv-1\"}\n",
        ).unwrap();
        let step0 = r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"hello"}"#;
        std::fs::write(&conv_path, format!("{step0}\n")).unwrap();

        let events = Arc::new(Mutex::new(Vec::<AgentEvent>::new()));
        let copy = events.clone();
        let sink: Sink = Arc::new(move |e| copy.lock().unwrap().push(e));
        let w = AgyWatcher::new(sink, Arc::new(AtomicBool::new(true)), vec![root.clone()]);
        w.scan();
        w.follow_once();
        assert!(events.lock().unwrap().is_empty(), "preexisting conversation starts at end until replayed or new lines arrive");

        w.replay_history(["agy:conv-1".to_string()]);
        w.follow_once();

        let seen = events.lock().unwrap();
        assert!(!seen.is_empty(), "replay_history emits preexisting conversation history");
        assert!(seen.iter().all(|e| {
            e.session_id == "agy:conv-1"
                && e.project.as_deref() == Some("C:\\Users\\dev\\agent-radar")
                && e.model.as_deref() == Some("Gemini 4 Argon")
                && e.effort.as_deref() == Some("high")
        }));
        let _ = std::fs::remove_dir_all(&agy_dir);
    }

    #[test]
    fn agy_watcher_replays_preexisting_subagent_children_when_parent_is_replayed() {
        let root = std::env::temp_dir().join(format!("agy-replay-kids-{}", uuid::Uuid::new_v4()));
        let parent_path = root.join("parent-1/.system_generated/logs/transcript.jsonl");
        let child_path = root.join("child-1/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(parent_path.parent().unwrap()).unwrap();
        std::fs::create_dir_all(child_path.parent().unwrap()).unwrap();

        let parent_user = r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","created_at":"2026-11-03T02:49:30Z","content":"investigate subagents"}"#;
        let parent_invoke = serde_json::json!({
            "step_index": 1,
            "source": "MODEL",
            "type": "PLANNER_RESPONSE",
            "status": "DONE",
            "created_at": "2026-11-03T02:49:35Z",
            "content": "Delegating",
            "tool_calls": [{
                "name": "invoke_subagent",
                "args": {
                    "Model": "\"flash\"",
                    "Prompt": "\"Map codebase\"",
                    "Role": "\"Codebase Researcher\"",
                    "TypeName": "\"research\""
                }
            }]
        }).to_string();
        let parent_created = serde_json::json!({
            "step_index": 2,
            "source": "MODEL",
            "type": "GENERIC",
            "status": "DONE",
            "created_at": "2026-11-03T02:49:36Z",
            "content": "Created the following subagent:\n{\n  \"conversationId\":  \"child-1\"\n}\n"
        }).to_string();
        std::fs::write(&parent_path, format!("{parent_user}\n{parent_invoke}\n{parent_created}\n")).unwrap();

        let child_step0 = serde_json::json!({
            "step_index": 0,
            "source": "SYSTEM",
            "type": "SYSTEM_MESSAGE",
            "status": "DONE",
            "created_at": "2026-11-03T02:49:37Z",
            "content": "<SYSTEM_MESSAGE>\n[Message] timestamp=2026-11-03T02:49:37Z sender=parent-1 priority=MESSAGE_PRIORITY_HIGH content=Map codebase\n</SYSTEM_MESSAGE>"
        }).to_string();
        let child_done = serde_json::json!({
            "step_index": 1,
            "source": "MODEL",
            "type": "PLANNER_RESPONSE",
            "status": "DONE",
            "created_at": "2026-11-03T02:50:10Z",
            "content": "Mapped"
        }).to_string();
        std::fs::write(&child_path, format!("{child_step0}\n{child_done}\n")).unwrap();

        let events = Arc::new(Mutex::new(Vec::<AgentEvent>::new()));
        let copy = events.clone();
        let w = AgyWatcher::new(Arc::new(move |e| copy.lock().unwrap().push(e)), Arc::new(AtomicBool::new(true)), vec![root.clone()]);
        w.scan();
        w.follow_once();
        assert!(events.lock().unwrap().is_empty(), "preexisting parent and child stay silent until replayed");

        w.replay_history(["agy:parent-1".to_string()]);
        w.follow_once();

        let seen = events.lock().unwrap();
        assert!(seen.iter().any(|e| e.session_id == "agy:parent-1"), "parent history is replayed");
        let child_evs: Vec<_> = seen.iter().filter(|e| e.session_id == "agy:child-1").collect();
        assert!(!child_evs.is_empty(), "preexisting subagent child replays alongside its parent");
        assert!(child_evs.iter().all(|e| {
            e.parent_session_id.as_deref() == Some("agy:parent-1")
                && e.actor.as_deref() == Some("Codebase Researcher")
                && e.model.as_deref() == Some("flash")
        }), "replayed child events carry parent, role, and model: {child_evs:?}");
        assert!(child_evs.iter().any(|e| e.kind == Kind::TurnEnd), "replayed child preserves its turn end");
        assert!(child_evs.iter().all(|e| e.id != "agy:child-1:meta"),
            "replaying a historical child must not emit a synthetic live SessionStart: {child_evs:?}");
        drop(seen);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// `YYYY-MM-DDTHH:MM:SSZ` for a Unix time in ms (civil-from-days), so fixtures can be recent.
    fn iso(ms: u64) -> String {
        let secs = ms / 1000;
        let (days, rem) = ((secs / 86_400) as i64, secs % 86_400);
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
        let y = yoe + era * 400 + i64::from(m <= 2);
        format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
    }

    #[test]
    fn t2_lineage_pi_bridge_mirrors_are_hidden_and_native_children_follow_the_pi_parent() {
        let base = std::env::temp_dir().join(format!("agy-bridge-{}", uuid::Uuid::new_v4()));
        let root = base.join("brain");
        let agent = base.join("gentle-shell/agent");
        let pi_roots = vec![agent.join("sessions"), agent.join("gentle-agents").join("sessions")];
        let maps = bridge_maps(&pi_roots);
        assert_eq!(maps, vec![agent.join("antigravity-bridge").join("sessions.json")], "one map per Gentle Shell base");
        std::fs::create_dir_all(agent.join("antigravity-bridge")).unwrap();
        std::fs::write(&maps[0], r#"{
  "sid:01a2052b-ca41-7005-9b7e-8d8d9ff5278e@acp": {"conversationId": "old-mapped", "lastStepIdx": -1, "lastMessageCount": 263},
  "sid:01a20573-f01e-72c1-83a3-c2060bad3405@acp": {"conversationId": "new-mapped", "lastStepIdx": -1, "lastMessageCount": 10},
  "sid:other-a@acp": {"conversationId": "conflict"},
  "sid:other-b@acp": {"conversationId": "conflict"},
  "invalid-key": {"conversationId": "unaddressed"}
}"#).unwrap();
        let aliases = read_bridge_mirrors(&maps);
        assert_eq!(aliases.get("conflict"), Some(&None));
        assert_eq!(aliases.get("unaddressed"), Some(&None));
        let now = now_ms();
        assert!(crate::timeutil::parse_iso_ms(&iso(now)).is_some_and(|t| t.abs_diff(now) < 1000), "fixture clock");
        let at = iso(now - 60_000);
        let user = |step: u64, text: &str| serde_json::json!({"step_index":step,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","created_at":at,"content":text}).to_string();
        let marked = user(0, "<USER_REQUEST>\n[The following is the system prompt of the pi session that spawned this conversation: operating instructions plus project context (AGENTS.md files). Apply it for this whole conversation.]\n\nYou are a coding assistant running inside pi.\n[END SYSTEM PROMPT]\n\n---\n\nSpec: odd/tasks/aether-autonomy.md, T0a, S0\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nnow\n</ADDITIONAL_METADATA>");
        let path = |id: &str| root.join(id).join(".system_generated/logs/transcript.jsonl");
        let write = |id: &str, lines: &[String]| {
            let p = path(id);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        };
        let append = |id: &str, line: &str| writeln!(std::fs::OpenOptions::new().append(true).open(path(id)).unwrap(), "{line}").unwrap();
        write("old-marked", &[marked.clone()]);
        write("old-mapped", &[user(0, "Spec: odd/tasks/aether-autonomy.md, T1")]); // a bridge that sends no system prompt
        write("old-plain", &[user(0, "explain this repo")]);
        let ids = |events: &[AgentEvent]| events.iter().map(|e| e.session_id.clone()).collect::<HashSet<_>>();
        let mirrors = ["agy:old-marked", "agy:old-mapped", "agy:new-marked", "agy:new-mapped"];

        // Headless startup replay of recent evidence.
        let seen = Arc::new(Mutex::new(Vec::<AgentEvent>::new()));
        let copy = seen.clone();
        let headless = AgyWatcher::with_bridge(Arc::new(move |e| copy.lock().unwrap().push(e)),
            Arc::new(AtomicBool::new(true)), vec![root.clone()], maps.clone());
        headless.replay_recent_history(&crate::persistence::Memory::open_in_memory().unwrap());
        assert_eq!(ids(&seen.lock().unwrap()), HashSet::from(["agy:old-plain".to_owned()]), "only the ordinary conversation replays");
        headless.stop();

        // Without the headless replay: hosted replay, live discovery, growth, and a native child's ancestor replay.
        let seen = Arc::new(Mutex::new(Vec::<AgentEvent>::new()));
        let copy = seen.clone();
        let w = AgyWatcher::with_bridge(Arc::new(move |e| copy.lock().unwrap().push(e)),
            Arc::new(AtomicBool::new(true)), vec![root.clone()], maps);
        w.replay_history(["agy:old-marked".to_owned(), "agy:old-plain".to_owned()]);
        w.scan(); w.follow_once();
        std::thread::sleep(Duration::from_millis(50));
        write("new-marked", &[marked.clone()]);
        write("new-mapped", &[user(0, "Spec: odd/tasks/aether-autonomy.md, T2")]);
        write("new-plain", &[user(0, "hello")]);
        write("native-child", &[serde_json::json!({"step_index":0,"source":"SYSTEM","type":"SYSTEM_MESSAGE","status":"DONE",
            "content":"<SYSTEM_MESSAGE>\n[Message] timestamp=2026-11-22T22:50:34Z sender=old-mapped priority=MESSAGE_PRIORITY_HIGH content=Map codebase\n</SYSTEM_MESSAGE>"}).to_string()]);
        append("old-marked", &user(7, "Antigravity background task watcher: no writer observed on task-44, task-39 for a while"));
        append("old-mapped", &user(7, "next step"));
        w.scan(); w.follow_once(); w.scan(); w.follow_once();
        let events = seen.lock().unwrap();
        let emitted = ids(&events);
        for mirror in mirrors { assert!(!emitted.contains(mirror), "{mirror} is a pi-bridge mirror: {emitted:?}"); }
        for plain in ["agy:old-plain", "agy:new-plain", "agy:native-child"] { assert!(emitted.contains(plain), "{plain} still shows: {emitted:?}"); }
        let native_links: Vec<_> = events.iter().filter(|e| e.session_id == "agy:native-child")
            .map(|e| (e.agent, e.parent_session_id.as_deref())).collect();
        assert!(native_links.iter().all(|&(agent, parent)| agent == crate::model::Agent::Agy
            && parent == Some("01a2052b-ca41-7005-9b7e-8d8d9ff5278e")), "native child must point to the visible Pi parent: {native_links:?}");
        assert!(events.iter().filter(|e| ["agy:old-plain", "agy:new-plain"].contains(&e.session_id.as_str()))
            .all(|e| e.parent_session_id.is_none()), "ordinary AGY conversations remain independent");
        let mut pi = AgentEvent::new(crate::model::Agent::Codex, "01a2052b-ca41-7005-9b7e-8d8d9ff5278e", now, crate::model::Kind::Prompt);
        pi.source = Some("gentle-shell".into());
        pi.project = Some("C:/fixture/native-project".into());
        let mut combined = events.clone();
        combined.push(pi);
        let rows = crate::assistant::session_rows_with_actors(&combined);
        let native = rows.iter().find(|r| r.id == "agy:native-child").unwrap();
        assert_eq!(native.project, Some(crate::assistant::norm("C:/fixture/native-project")));
        let tree = crate::aether::agents::fixture_tree(&combined, now);
        let pi = tree["orchestrators"].as_array().unwrap().iter()
            .find(|r| r["project"] == "native-project").unwrap();
        assert_eq!(pi["subagents"][0]["id"], "agy:native-child", "{tree}");
        drop(events);
        w.stop();
        let _ = std::fs::remove_dir_all(&base);
    }
}
