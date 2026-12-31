//! Read-only, bounded access to retained Claude Code, Codex and Antigravity JSONL transcripts.
//! Pi keeps its own reader (`pi_transcript`). Callers select a session by source, id and, for a
//! Claude subagent, its actor id; they never pass filesystem paths, and none are returned.
use crate::pi_transcript::{entry_is_link, is_stripped_content_key, meta_is_regular, modified_ms, network, regular, resolve_session, safe_id, sanitize, sanitize_content, sanitize_field, sensitive_value};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use crate::session_timeline::{Format, Timeline, TimelineBuilder};
use std::{collections::{HashMap, HashSet}, fs, io::{BufRead, BufReader, Read, Seek, SeekFrom}, path::{Path, PathBuf}, sync::{Arc, LazyLock, Mutex, Weak}, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};

mod feed;
#[cfg(test)]
mod incremental_tests;

const MAX_FILES: usize = 4096;
/// Filtered retained text kept in memory per transcript (images and opaque blobs are stripped per line before counting).
const MAX_BYTES: usize = 16 * 1024 * 1024;
/// Raw on-disk ceiling so visual sessions with base64 screenshots still stream while runaway files stay bounded.
const MAX_RAW_BYTES: u64 = 256 * 1024 * 1024;
const MAX_LINE_BYTES: usize = 32 * 1024 * 1024;
const MAX_PAGE: usize = 16_384;
const WITHHELD: &str = "[sensitive tool result withheld]";
const TOO_LARGE: &str = "sin datos: retained source exceeds the 16 MiB read limit";
const FILTER_NOTE: &str = "filtered retained text: best-effort secret filter; known opaque signatures, encrypted reasoning and images omitted";
/// Starts like the refusal of an argument a source does not take, so a read that named the wrong store is retried in
/// the others (`Aether::session_tool_routed`).
pub const NO_TIMELINE: &str = "unsupported source argument: this source has no index, search or time window; page it with cursor";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NativeSource { Claude, Codex, Agy }
impl NativeSource {
    fn parse(s: &str) -> Result<Self, String> {
        match s { "claude" => Ok(Self::Claude), "codex" => Ok(Self::Codex), "agy" => Ok(Self::Agy), _ => Err("unsupported source".into()) }
    }
    fn name(self) -> &'static str { match self { Self::Claude => "claude", Self::Codex => "codex", Self::Agy => "agy" } }
}

struct Entry { id: String, actor: Option<String>, path: PathBuf, updated_ms: u64, project: Option<String> }
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListCursor { source: String, kind: String, skip: usize, #[serde(default, skip_serializing_if = "Option::is_none")] filter: Option<String> }
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadCursor { source: String, kind: String, session_id: String, actor_id: Option<String>, offset: usize, prefix_hash: String }

/// FNV-1a over a cursor's text prefix. `fnv` continues from a known state, so a prefix can be extended page by page.
const FNV_START: u64 = 14695981039346656037;
fn fnv(state: u64, bytes: &[u8]) -> u64 { bytes.iter().fold(state, |h, b| (h ^ u64::from(*b)).wrapping_mul(1099511628211)) }
fn hash(s: &str) -> String { format!("{:016x}", fnv(FNV_START, s.as_bytes())) }
/// A filter of `session_list` that names a folder the store's index does not hold.
const NO_FOLDERS: &str = "sin datos: this store's index has no folders; a folder filter cannot match";
pub const BAD_QUERY: &str = "invalid query: one to eight words, 200 characters at most";
pub const BAD_FOLDER: &str = "invalid folder: a folder path or a project name, 300 characters at most";
pub const BAD_SINCE: &str = "sinceHoursAgo must be a non-negative integer";

/// The optional filters of `session_list` on every source (odd/tasks/aether-mcp-native.md T14), applied before paging.
/// `query`: every word (case-insensitive) in the id, label or name, folder or project of a session. `folder`: a path
/// (the folder itself or anything inside it) or a project name (a whole folder name of the path). `sinceHoursAgo`:
/// updated within that many hours, 720 at most. What each store can match: Pi, OpenCode and Claude know where a session
/// ran (Pi and OpenCode its cwd, Claude only its project folder, named by the path with every character that is not a
/// letter or digit turned into `-`, so a path also reaches siblings that start with the same name and `-`); Codex and
/// Agy keep no folder in their index, so a folder filter finds nothing there and says so.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionFilter { words: Vec<String>, folder: Option<String>, since_hours: Option<u64> }

fn flat(text: &str) -> String { text.replace('\\', "/").to_lowercase() }
/// How Claude names a project folder: everything that is not an ASCII letter or digit becomes `-`.
fn encoded(text: &str) -> String { text.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect() }

impl SessionFilter {
    pub const KEYS: [&'static str; 3] = ["query", "folder", "sinceHoursAgo"];

    /// The filters of one call's arguments; anything but an object holds none. A wrong type or size is refused with a fixed sentence.
    pub fn from_args(args: &Value) -> Result<Self, String> {
        let Some(args) = args.as_object() else { return Ok(Self::default()) };
        let given = |key: &str| args.get(key).filter(|v| !v.is_null());
        let words = match given("query") {
            None => Vec::new(),
            Some(v) => {
                let text = v.as_str().map(str::trim).filter(|q| !q.is_empty() && q.chars().count() <= 200).ok_or(BAD_QUERY)?;
                let words: Vec<String> = text.split_whitespace().map(flat).collect();
                if words.len() > 8 { return Err(BAD_QUERY.into()); }
                words
            }
        };
        let folder = match given("folder") {
            None => None,
            Some(v) => Some(flat(v.as_str().map(str::trim).filter(|f| !f.is_empty() && f.chars().count() <= 300).ok_or(BAD_FOLDER)?).trim_end_matches('/').to_owned()),
        };
        let since_hours = match given("sinceHoursAgo") { None => None, Some(v) => Some(v.as_u64().ok_or(BAD_SINCE)?.min(720)) };
        Ok(Self { words, folder, since_hours })
    }

    pub fn is_empty(&self) -> bool { self.words.is_empty() && self.folder.is_none() && self.since_hours.is_none() }
    /// Binds a list cursor to the filters it was made with; `None` without filters (the cursor is then what it always was).
    fn fingerprint(&self) -> Option<String> { (!self.is_empty()).then(|| hash(&format!("{self:?}"))) }
    pub fn has_folder(&self) -> bool { self.folder.is_some() }

    /// Whether a session passes every filter given. `label` is any other name it carries (a label, a title, an actor).
    pub fn matches(&self, id: &str, label: Option<&str>, cwd: Option<&str>, project: Option<&str>, updated_ms: Option<u64>) -> bool {
        if let Some(hours) = self.since_hours {
            let now = std::time::SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
            if !updated_ms.is_some_and(|at| at >= now.saturating_sub(hours * 3_600_000)) { return false; }
        }
        if !self.words.is_empty() {
            let text = flat(&[Some(id), label, cwd, project].into_iter().flatten().collect::<Vec<_>>().join("\n"));
            if !self.words.iter().all(|word| text.contains(word.as_str())) { return false; }
        }
        let Some(folder) = &self.folder else { return true };
        let path_like = folder.contains('/') || folder.contains(':');
        let by_cwd = cwd.is_some_and(|cwd| {
            let cwd = flat(cwd);
            let cwd = cwd.trim_end_matches('/');
            if path_like { cwd == folder || cwd.strip_prefix(folder.as_str()).is_some_and(|rest| rest.starts_with('/')) } else { cwd.split('/').any(|part| part == folder) }
        });
        let by_project = project.is_some_and(|project| {
            let (project, wanted) = (project.to_lowercase(), encoded(folder));
            if path_like { project == wanted || project.strip_prefix(wanted.as_str()).is_some_and(|rest| rest.starts_with('-')) } else { project == wanted || project.ends_with(&format!("-{wanted}")) }
        });
        by_cwd || by_project
    }
}

fn unavailable(source: NativeSource, why: &str) -> Value {
    json!({"source":source.name(),"state":"unavailable","next":null,"warnings":[format!("sin datos: {why}")]})
}

/// Bounded directory walk: counts every entry, keeps only plain local entries inside `base`.
/// Directories are always verified with `regular` + `canonicalize` confinement; plain files inside a confined
/// regular directory avoid extra `CreateFileW` / `canonicalize` syscalls during listing and carry their `DirEntry`
/// modification time directly (every file opened by `open()` is still verified via `still_confined`).
struct Walk { base: PathBuf, seen: usize, limited: bool }
struct WalkItem { path: PathBuf, is_dir: bool, updated_ms: u64 }
impl Walk {
    fn entries(&mut self, dir: &Path) -> Vec<WalkItem> {
        let mut out = Vec::new();
        let Ok(read) = fs::read_dir(dir) else { return out };
        for entry in read.flatten() {
            self.seen += 1;
            if self.seen > MAX_FILES { self.limited = true; break; }
            let Ok(kind) = entry.file_type() else { continue };
            if entry_is_link(&kind) { continue; }
            if kind.is_dir() {
                let p = entry.path();
                if !regular(&p) || !p.canonicalize().is_ok_and(|c| c.starts_with(&self.base)) { continue; }
                out.push(WalkItem { path: p, is_dir: true, updated_ms: 0 });
            } else if kind.is_file() {
                let name = entry.file_name();
                if !name.to_str().is_some_and(|s| s.ends_with(".jsonl")) { continue; }
                let Ok(meta) = entry.metadata() else { continue };
                if !meta_is_regular(&meta) { continue; }
                out.push(WalkItem { path: dir.join(name), is_dir: false, updated_ms: modified_ms(&meta) });
            }
        }
        out
    }
}
fn stem(p: &Path) -> Option<&str> { p.file_name()?.to_str()?.strip_suffix(".jsonl") }
/// The trailing `-<uuid>` of a Codex rollout name, only when it is a real ASCII 8-4-4-4-12 UUID.
fn rollout_uuid(stem: &str) -> Option<&str> {
    let rest = stem.strip_prefix("rollout-")?;
    let split = rest.len().checked_sub(37)?;
    if !rest.is_char_boundary(split) || !rest[split..].starts_with('-') { return None; }
    let id = &rest[split + 1..];
    let shape = id.bytes().enumerate().all(|(i, b)| if matches!(i, 8 | 13 | 18 | 23) { b == b'-' } else { b.is_ascii_hexdigit() });
    shape.then_some(id)
}
fn entry_with_ms(id: &str, actor: Option<&str>, path: PathBuf, updated_ms: u64) -> Option<Entry> {
    (safe_id(id) && actor.is_none_or(safe_id)).then(|| Entry { id: id.into(), actor: actor.map(str::to_owned), updated_ms, path, project: None })
}

/// Bounded head inspection of an AGY JSONL transcript for Radar's own-inference marker.
fn agy_is_own_inference(path: &Path) -> bool {
    let mut head = Vec::new();
    if let Ok(file) = fs::File::open(path) {
        let _ = file.take(64 * 1024).read_to_end(&mut head);
    }
    for raw in head.split(|b| *b == b'\n').take(50) {
        let Ok(line) = std::str::from_utf8(raw) else { continue };
        if crate::agy_session::is_own_inference_line(line) { return true; }
        if line.contains("\"USER_INPUT\"") { break; }
    }
    false
}

const OWN_INFERENCE_CACHE_MAX: usize = 4096;
static OWN_INFERENCE_CACHE: LazyLock<Mutex<HashMap<(NativeSource, PathBuf), (u64, SystemTime, bool)>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn is_own_inference_file(source: NativeSource, path: &Path) -> bool {
    let stamp = fs::metadata(path).ok().and_then(|m| Some((m.len(), m.modified().ok()?)));
    if let Some((len, modified)) = stamp.filter(|(len, _)| *len > 0) {
        let key = (source, path.to_path_buf());
        if let Some(&(c_len, c_mod, verdict)) = OWN_INFERENCE_CACHE.lock().unwrap_or_else(|p| p.into_inner()).get(&key) {
            if c_len == len && c_mod == modified {
                return verdict;
            }
        }
        let verdict = match source {
            NativeSource::Claude => crate::tailer::is_own_inference_transcript(path),
            NativeSource::Codex => crate::codex_watcher::is_own_inference_rollout(path),
            NativeSource::Agy => agy_is_own_inference(path),
        };
        let mut cache = OWN_INFERENCE_CACHE.lock().unwrap_or_else(|p| p.into_inner());
        if cache.len() >= OWN_INFERENCE_CACHE_MAX {
            cache.clear();
        }
        cache.insert(key, (len, modified, verdict));
        return verdict;
    }
    match source {
        NativeSource::Claude => crate::tailer::is_own_inference_transcript(path),
        NativeSource::Codex => crate::codex_watcher::is_own_inference_rollout(path),
        NativeSource::Agy => agy_is_own_inference(path),
    }
}

fn id_candidate(id: &str, target: &str) -> bool {
    id == target || (target.len() >= 6 && id.ends_with(target))
}

/// One walk of a source's tree: its entries and whether it stopped at `MAX_FILES`.
type Walked = Arc<(Vec<Entry>, bool)>;

const SHORT_WALK_TTL: Duration = Duration::from_secs(2);
/// Wait past NTFS's ~16 ms timestamp tick before trusting directory mtimes alone.
const SHORT_WALK_SETTLE: Duration = Duration::from_millis(250);
const SHORT_WALK_SLOTS: usize = 8;
const SHORT_WALK_MAX_DIRS: usize = 512;

/// Short-lived path cache keyed by `(source, roots, session_id, actor_id)` eliminating repeated
/// 4096-file walks on both known paths (re-verified via `still_confined`) and missing sessions.
const PATH_CACHE_SLOTS: usize = 256;
const PATH_POSITIVE_TTL: Duration = Duration::from_secs(30);
const PATH_NEGATIVE_TTL: Duration = Duration::from_secs(5);
const PATH_NEG_MAX_DIRS: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct PathCacheKey {
    source: NativeSource,
    roots: Vec<PathBuf>,
    session_id: String,
    actor_id: Option<String>,
}

enum PathCacheEntry {
    Hit {
        path: PathBuf,
        full_id: String,
        at: Instant,
    },
    Miss {
        at: Instant,
        dir_stamps: Vec<(PathBuf, SystemTime)>,
    },
}

static PATH_CACHE: LazyLock<Mutex<HashMap<PathCacheKey, PathCacheEntry>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

enum PathLookup {
    Hit(PathBuf, String),
    Miss(Vec<(PathBuf, SystemTime)>),
    Absent,
}

fn path_cache_get(key: &PathCacheKey) -> PathLookup {
    let mut cache = PATH_CACHE.lock().unwrap_or_else(|p| p.into_inner());
    let Some(entry) = cache.get(key) else { return PathLookup::Absent };
    match entry {
        PathCacheEntry::Hit { path, full_id, at } if at.elapsed() < PATH_POSITIVE_TTL => {
            PathLookup::Hit(path.clone(), full_id.clone())
        }
        PathCacheEntry::Miss { at, dir_stamps } if at.elapsed() < PATH_NEGATIVE_TTL => {
            PathLookup::Miss(dir_stamps.clone())
        }
        _ => {
            cache.remove(key);
            PathLookup::Absent
        }
    }
}

fn path_cache_put(key: PathCacheKey, entry: PathCacheEntry) {
    let mut cache = PATH_CACHE.lock().unwrap_or_else(|p| p.into_inner());
    if cache.len() >= PATH_CACHE_SLOTS {
        cache.retain(|_, v| match v {
            PathCacheEntry::Hit { at, .. } => at.elapsed() < PATH_POSITIVE_TTL,
            PathCacheEntry::Miss { at, .. } => at.elapsed() < PATH_NEGATIVE_TTL,
        });
        if cache.len() >= PATH_CACHE_SLOTS {
            cache.clear();
        }
    }
    cache.insert(key, entry);
}

fn path_cache_evict(key: &PathCacheKey) {
    PATH_CACHE.lock().unwrap_or_else(|p| p.into_inner()).remove(key);
}

fn neg_stamps_unchanged(stamps: &[(PathBuf, SystemTime)]) -> bool {
    !stamps.is_empty()
        && stamps.iter().all(|(dir, saved)| fs::metadata(dir).and_then(|m| m.modified()).ok() == Some(*saved))
}

fn sorted_subdirs_desc(dir: &Path, base: &Path) -> Vec<PathBuf> {
    let Ok(read) = fs::read_dir(dir) else { return Vec::new() };
    let mut dirs: Vec<(String, PathBuf)> = read
        .flatten()
        .filter_map(|entry| {
            let ft = entry.file_type().ok()?;
            if entry_is_link(&ft) || !ft.is_dir() { return None; }
            let name = entry.file_name().to_str()?.to_owned();
            let path = entry.path();
            if !regular(&path) || !path.canonicalize().is_ok_and(|c| c.starts_with(base)) { return None; }
            Some((name, path))
        })
        .collect();
    dirs.sort_by(|a, b| b.0.cmp(&a.0));
    dirs.into_iter().map(|(_, p)| p).collect()
}

fn is_hyphenated_uuid(id: &str) -> bool {
    id.len() == 36 && id.bytes().enumerate().all(|(i, b)| {
        if matches!(i, 8 | 13 | 18 | 23) { b == b'-' } else { b.is_ascii_hexdigit() }
    })
}

struct CachedWalk {
    source: NativeSource,
    roots: Vec<PathBuf>,
    at: Instant,
    dir_stamps: Vec<(PathBuf, SystemTime)>,
    walk: Option<Walked>,
}

static WALK_CACHE: LazyLock<Mutex<Vec<CachedWalk>>> = LazyLock::new(|| Mutex::new(Vec::new()));

#[cfg(test)]
thread_local! { static WALK_SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

fn record_dir_stamp(stamps: &mut Vec<(PathBuf, SystemTime)>, dir: &Path) {
    if stamps.len() > SHORT_WALK_MAX_DIRS { return; }
    if let Ok(modified) = fs::metadata(dir).and_then(|m| m.modified()) {
        stamps.push((dir.to_path_buf(), modified));
    }
}

fn stamps_fresh(stamps: &[(PathBuf, SystemTime)]) -> bool {
    if stamps.is_empty() { return false; }
    let now = SystemTime::now();
    stamps.iter().all(|(dir, saved)| {
        now.duration_since(*saved).is_ok_and(|age| age >= SHORT_WALK_SETTLE)
            && fs::metadata(dir).and_then(|m| m.modified()).ok() == Some(*saved)
    })
}

pub struct NativeTranscriptStore { roots: Vec<(NativeSource, PathBuf)>, feed: Option<Mutex<feed::FeedCache>> }
impl NativeTranscriptStore {
    pub fn new(roots: Vec<(NativeSource, PathBuf)>) -> Self { Self { roots, feed: None } }
    /// The agent feed's store (odd/tasks/observer-idle-load.md S3): it keeps each file's filtered text while the file
    /// keeps its canonical path, length and a settled modification time, and reuses one walk of a source's tree for a few
    /// seconds (listing pages and finding a session's file). Pages, cursors and warnings are the same as a plain
    /// store's. Only the feed builds one: every other caller needs each read to see the file as it is now.
    pub fn feed_scoped(mut self) -> Self {
        self.feed = Some(Mutex::new(feed::FeedCache::default()));
        self
    }
    pub fn default_roots() -> Self {
        let mut roots = vec![(NativeSource::Claude, crate::tailer::claude_projects_dir())];
        roots.extend(crate::codex_watcher::default_roots().into_iter().map(|p| (NativeSource::Codex, p)));
        roots.extend(crate::agy_watcher::default_roots().into_iter().map(|p| (NativeSource::Agy, p)));
        Self::new(roots)
    }

    /// The one `projects/<project>/<id>.jsonl` of a Claude session asked for by its full id, found by looking for that
    /// name in each project folder instead of walking every transcript (`scan`: about 0.8 s over a busy profile, paid on
    /// every read; odd/tasks/aether-haiku-latency-live-detection.md S6). The same confinement as the walk: a plain local
    /// file inside the root. `None` (the walk decides, as before) for a sub-agent, a short id, no match or two.
    fn claude_main_file(&self, source: NativeSource, session_id: &str, actor_id: Option<&str>) -> Option<(PathBuf, PathBuf)> {
        if source != NativeSource::Claude || actor_id.is_some() || !safe_id(session_id) { return None; }
        let name = format!("{session_id}.jsonl");
        let mut found = Vec::new();
        for (_, root) in self.roots.iter().filter(|(s, _)| *s == source) {
            if network(root) || !root.is_dir() || !regular(root) { continue; }
            let Ok(base) = root.canonicalize() else { continue };
            if network(&base) { continue; }
            let Ok(projects) = fs::read_dir(root) else { continue };
            for project in projects.flatten() {
                let Ok(ft) = project.file_type() else { continue };
                if entry_is_link(&ft) || !ft.is_dir() { continue; }
                let proj_path = project.path();
                if proj_path.file_name().and_then(|s| s.to_str()).is_some_and(crate::assistant::is_assistant_claude_project_dir) {
                    continue;
                }
                let candidate = proj_path.join(&name);
                let Ok(meta) = fs::symlink_metadata(&candidate) else { continue };
                if !meta.is_file() || !meta_is_regular(&meta) || !regular(&proj_path) { continue; }
                if let Some(canonical) = candidate.canonicalize().ok().filter(|c| c.starts_with(&base)) {
                    if !crate::tailer::is_own_inference_transcript(&candidate) {
                        found.push((candidate, canonical));
                    }
                }
                if found.len() > 1 { return None; }
            }
        }
        found.pop()
    }

    /// O(1) direct lookup for an Antigravity transcript (`<root>/<id>/.system_generated/logs/transcript.jsonl`),
    /// enforcing the same confinement checks as `scan_with_stamps`. Returns `None` on short/missing ids or >1 match.
    fn agy_main_file(&self, source: NativeSource, session_id: &str, actor_id: Option<&str>) -> Option<(PathBuf, PathBuf)> {
        if source != NativeSource::Agy || actor_id.is_some() || !safe_id(session_id) { return None; }
        let mut found = Vec::new();
        for (_, root) in self.roots.iter().filter(|(s, _)| *s == source) {
            if network(root) || !root.is_dir() || !regular(root) { continue; }
            let Ok(base) = root.canonicalize() else { continue };
            if network(&base) { continue; }
            let conv = root.join(session_id);
            let sys_gen = conv.join(".system_generated");
            let logs = sys_gen.join("logs");
            let candidate = logs.join("transcript.jsonl");
            let Ok(meta) = fs::symlink_metadata(&candidate) else { continue };
            if !meta.is_file() || !meta_is_regular(&meta)
                || !regular(&logs) || !regular(&sys_gen) || !regular(&conv)
            {
                continue;
            }
            if let Some(canonical) = candidate.canonicalize().ok().filter(|c| c.starts_with(&base)) {
                if !is_own_inference_file(source, &candidate) {
                    found.push((candidate, canonical));
                }
            }
            if found.len() > 1 { return None; }
        }
        found.pop()
    }

    /// Newest-date-first lookup for a full Codex session UUID across only the newest 3 day directories
    /// (`<root>/YYYY/MM/DD/rollout-*-<uuid>.jsonl`) before any full directory walk.
    fn codex_recent_file(&self, source: NativeSource, session_id: &str, actor_id: Option<&str>) -> Option<(PathBuf, PathBuf, String)> {
        const RECENT_DAYS: usize = 3;
        if source != NativeSource::Codex || actor_id.is_some() || !safe_id(session_id) || !is_hyphenated_uuid(session_id) {
            return None;
        }
        let mut found = Vec::new();
        for (_, root) in self.roots.iter().filter(|(s, _)| *s == source) {
            if network(root) || !root.is_dir() || !regular(root) { continue; }
            let Ok(base) = root.canonicalize() else { continue };
            if network(&base) { continue; }
            let mut checked_days = 0usize;
            'days: for y in sorted_subdirs_desc(root, &base) {
                for m in sorted_subdirs_desc(&y, &base) {
                    for d in sorted_subdirs_desc(&m, &base) {
                        if checked_days >= RECENT_DAYS { break 'days; }
                        checked_days += 1;
                        let Ok(read) = fs::read_dir(&d) else { continue };
                        for entry in read.flatten() {
                            let Ok(ft) = entry.file_type() else { continue };
                            if entry_is_link(&ft) || !ft.is_file() { continue; }
                            let name = entry.file_name();
                            let Some(file_stem) = name.to_str().and_then(|s| s.strip_suffix(".jsonl")) else { continue };
                            let Some(id) = rollout_uuid(file_stem) else { continue };
                            if id != session_id { continue; }
                            let candidate = d.join(&name);
                            let Ok(meta) = entry.metadata() else { continue };
                            if !meta_is_regular(&meta) { continue; }
                            if let Some(canonical) = candidate.canonicalize().ok().filter(|c| c.starts_with(&base)) {
                                if !is_own_inference_file(source, &candidate) {
                                    found.push((candidate, canonical, id.to_owned()));
                                }
                            }
                            if found.len() > 1 { return None; }
                        }
                    }
                }
            }
        }
        found.pop()
    }

    fn direct_fast_file(&self, source: NativeSource, session_id: &str, actor_id: Option<&str>) -> Option<(PathBuf, PathBuf, String)> {
        match source {
            NativeSource::Claude => self.claude_main_file(source, session_id, actor_id).map(|(p, c)| (p, c, session_id.to_owned())),
            NativeSource::Agy => self.agy_main_file(source, session_id, actor_id).map(|(p, c)| (p, c, session_id.to_owned())),
            NativeSource::Codex => self.codex_recent_file(source, session_id, actor_id),
        }
    }

    fn source_roots(&self, source: NativeSource) -> Vec<PathBuf> {
        self.roots.iter().filter(|(s, _)| *s == source).map(|(_, p)| p.clone()).collect()
    }

    /// Collects root + hot directory mtimes so a 5s negative `PATH_CACHE` entry invalidates as soon as
    /// a new session folder or rollout file appears on disk.
    fn neg_dir_stamps(&self, source: NativeSource) -> Vec<(PathBuf, SystemTime)> {
        let mut stamps = Vec::new();
        for (_, root) in self.roots.iter().filter(|(s, _)| *s == source) {
            if network(root) || !root.is_dir() || !regular(root) { continue; }
            let Ok(base) = root.canonicalize() else { continue };
            if network(&base) { continue; }
            if let Ok(modified) = fs::metadata(root).and_then(|m| m.modified()) {
                stamps.push((root.clone(), modified));
            }
            match source {
                NativeSource::Claude => {
                    if let Ok(read) = fs::read_dir(root) {
                        for entry in read.flatten() {
                            if stamps.len() >= PATH_NEG_MAX_DIRS { break; }
                            if entry.file_type().is_ok_and(|ft| !entry_is_link(&ft) && ft.is_dir()) {
                                let p = entry.path();
                                if let Ok(modified) = fs::metadata(&p).and_then(|m| m.modified()) {
                                    stamps.push((p, modified));
                                }
                            }
                        }
                    }
                }
                NativeSource::Codex => {
                    if let Some(y) = sorted_subdirs_desc(root, &base).into_iter().next() {
                        if let Ok(modified) = fs::metadata(&y).and_then(|m| m.modified()) { stamps.push((y.clone(), modified)); }
                        if let Some(m) = sorted_subdirs_desc(&y, &base).into_iter().next() {
                            if let Ok(modified) = fs::metadata(&m).and_then(|m| m.modified()) { stamps.push((m.clone(), modified)); }
                            if let Some(d) = sorted_subdirs_desc(&m, &base).into_iter().next() {
                                if let Ok(modified) = fs::metadata(&d).and_then(|m| m.modified()) { stamps.push((d, modified)); }
                            }
                        }
                    }
                }
                NativeSource::Agy => {}
            }
        }
        stamps
    }

    /// `None` when no configured root of this source exists: that is "sin datos", not zero sessions.
    fn scan(&self, source: NativeSource) -> Option<(Vec<Entry>, bool)> {
        self.scan_with_stamps(source).0
    }

    fn scan_with_stamps(&self, source: NativeSource) -> (Option<(Vec<Entry>, bool)>, Vec<(PathBuf, SystemTime)>) {
        #[cfg(test)]
        WALK_SCANS.with(|c| c.set(c.get() + 1));
        let mut found = None::<(Vec<Entry>, bool)>;
        let mut stamps: Vec<(PathBuf, SystemTime)> = Vec::new();
        let mut root_stamps: Vec<(PathBuf, SystemTime)> = Vec::new();
        for (_, root) in self.roots.iter().filter(|(s, _)| *s == source) {
            if network(root) || !root.is_dir() || !regular(root) { continue; }
            let Ok(base) = root.canonicalize() else { continue };
            if network(&base) { continue; }
            record_dir_stamp(&mut stamps, root);
            record_dir_stamp(&mut root_stamps, root);
            let (entries, limited) = found.get_or_insert_with(|| (Vec::new(), false));
            let mut walk = Walk { base, seen: 0, limited: false };
            match source {
                // projects/<project>/<session>.jsonl and projects/<project>/<session>/subagents/agent-<actor>.jsonl
                NativeSource::Claude => for item in walk.entries(root) {
                    if !item.is_dir { continue; }
                    let project = item.path;
                    record_dir_stamp(&mut stamps, &project);
                    let (first, name) = (entries.len(), project.file_name().and_then(|s| s.to_str()).map(str::to_owned));
                    if name.as_deref().is_some_and(crate::assistant::is_assistant_claude_project_dir) {
                        continue;
                    }
                    let check_head = name.as_deref().is_some_and(crate::assistant::maybe_assistant_claude_project_dir);
                    for child_item in walk.entries(&project) {
                        if !child_item.is_dir {
                            if let Some(id) = stem(&child_item.path) {
                                if !check_head || !crate::tailer::is_own_inference_transcript(&child_item.path) {
                                    entries.extend(entry_with_ms(id, None, child_item.path.clone(), child_item.updated_ms));
                                }
                            }
                            continue;
                        }
                        let p = child_item.path;
                        let Some(session) = p.file_name().and_then(|s| s.to_str()).map(str::to_owned) else { continue };
                        let subagents = p.join("subagents");
                        if !subagents.is_dir() || !regular(&subagents) || !subagents.canonicalize().is_ok_and(|c| c.starts_with(&walk.base)) { continue; }
                        record_dir_stamp(&mut stamps, &subagents);
                        for sub_item in walk.entries(&subagents) {
                            let actor = stem(&sub_item.path).and_then(|s| s.strip_prefix("agent-")).map(str::to_owned);
                            if let (false, Some(actor)) = (sub_item.is_dir, actor) {
                                if !check_head || !crate::tailer::is_own_inference_transcript(&sub_item.path) {
                                    entries.extend(entry_with_ms(&session, Some(&actor), sub_item.path.clone(), sub_item.updated_ms));
                                }
                            }
                        }
                    }
                    for found in &mut entries[first..] { found.project = name.clone(); }
                },
                // sessions/<year>/<month>/<day>/rollout-<timestamp>-<uuid>.jsonl
                NativeSource::Codex => for y in walk.entries(root) {
                    if !y.is_dir { continue; }
                    record_dir_stamp(&mut stamps, &y.path);
                    for m in walk.entries(&y.path) {
                        if !m.is_dir { continue; }
                        record_dir_stamp(&mut stamps, &m.path);
                        for d in walk.entries(&m.path) {
                            if !d.is_dir { continue; }
                            record_dir_stamp(&mut stamps, &d.path);
                            for f in walk.entries(&d.path) {
                                if let (false, Some(id)) = (f.is_dir, stem(&f.path).and_then(rollout_uuid)) {
                                    entries.extend(entry_with_ms(id, None, f.path.clone(), f.updated_ms));
                                }
                            }
                        }
                    }
                },
                // brain/<conversation>/.system_generated/logs/transcript.jsonl
                NativeSource::Agy => for conv in walk.entries(root) {
                    if !conv.is_dir { continue; }
                    record_dir_stamp(&mut stamps, &conv.path);
                    let logs = conv.path.join(".system_generated").join("logs");
                    let p = logs.join("transcript.jsonl");
                    let local = p.ancestors().take(3).all(regular) && p.is_file() && p.canonicalize().is_ok_and(|c| c.starts_with(&walk.base));
                    if let (true, Some(id)) = (local, conv.path.file_name().and_then(|s| s.to_str())) {
                        record_dir_stamp(&mut stamps, &logs);
                        let updated_ms = fs::metadata(&p).ok().map_or(0, |m| modified_ms(&m));
                        entries.extend(entry_with_ms(id, None, p, updated_ms));
                    }
                },
            }
            *limited |= walk.limited;
        }
        if stamps.len() > SHORT_WALK_MAX_DIRS {
            stamps = root_stamps;
        }
        (found, stamps)
    }

    /// `scan`, reusing a recent walk from `FeedCache` (`feed_scoped`) or from the shared short-TTL
    /// walk cache (2 s TTL, validated against settled directory mtimes).
    fn walked(&self, source: NativeSource) -> Option<Walked> {
        if let Some(cache) = &self.feed {
            if let Some(recent) = feed::lock(cache).recent_walk(source) { return recent; }
            let walk = self.scan(source).map(Arc::new);
            feed::lock(cache).keep_walk(source, walk.clone());
            return walk;
        }
        let roots: Vec<PathBuf> = self.roots.iter().filter(|(s, _)| *s == source).map(|(_, p)| p.clone()).collect();
        if !roots.is_empty() {
            let candidate = {
                let cache = WALK_CACHE.lock().unwrap_or_else(|p| p.into_inner());
                cache.iter()
                    .find(|e| e.source == source && e.roots == roots && e.at.elapsed() < SHORT_WALK_TTL)
                    .map(|e| (e.dir_stamps.clone(), e.walk.clone()))
            };
            if let Some((stamps, walk)) = candidate {
                if stamps_fresh(&stamps) {
                    return walk;
                }
            }
        }
        let (scanned, dir_stamps) = self.scan_with_stamps(source);
        let walk = scanned.map(Arc::new);
        if !roots.is_empty() && !dir_stamps.is_empty() {
            let mut cache = WALK_CACHE.lock().unwrap_or_else(|p| p.into_inner());
            cache.retain(|e| !(e.source == source && e.roots == roots));
            if cache.len() >= SHORT_WALK_SLOTS { cache.remove(0); }
            cache.push(CachedWalk { source, roots, at: Instant::now(), dir_stamps, walk: walk.clone() });
        }
        walk
    }

    /// Feed-scoped stores only: the one file a recent complete walk names for this selector (resolved as `open`
    /// resolves it from a walk), with its canonical path, when that file still passes the walk's checks right now.
    /// `None` leaves the decision to the usual lookup: no answer in the walk, an ambiguous one, or a file that moved.
    fn walked_path(&self, source: NativeSource, session_id: &str, actor_id: Option<&str>) -> Option<(PathBuf, PathBuf)> {
        self.feed.as_ref()?;
        let walk = self.walked(source)?;
        let (entries, limited) = &*walk;
        if *limited { return None; }
        let found = resolve_session(
            entries.iter()
                .filter(|e| e.actor.as_deref() == actor_id && id_candidate(&e.id, session_id))
                .filter(|e| !is_own_inference_file(source, &e.path))
                .map(|e| (e.id.clone(), e)),
            session_id,
        ).ok()?;
        let canonical = self.still_confined(source, &found.path)?;
        Some((found.path.clone(), canonical))
    }

    /// The walk's own checks, repeated for one path it found: a local root of this source, every component below the
    /// root a plain local entry (no link or reparse point), a file, and canonically inside the root. Its canonical path.
    fn still_confined(&self, source: NativeSource, path: &Path) -> Option<PathBuf> {
        if network(path) { return None; }
        self.roots.iter().filter(|(s, _)| *s == source).find_map(|(_, root)| {
            let depth = path.strip_prefix(root).ok()?.components().count();
            if depth == 0 || network(root) || !root.is_dir() || !regular(root) { return None; }
            let base = root.canonicalize().ok().filter(|base| !network(base))?;
            if !path.ancestors().take(depth).all(regular) || !path.is_file() { return None; }
            path.canonicalize().ok().filter(|canonical| canonical.starts_with(&base))
        })
    }

    pub fn list(&self, source: &str, cursor: Option<Value>, limit: usize) -> Result<Value, String> {
        self.list_filtered(source, cursor, limit, &SessionFilter::default())
    }

    /// `list` of the sessions that pass `filter`: it is applied before paging, so a page holds up to `limit` matches and
    /// the cursor of a filtered list only continues that same filtered list.
    pub fn list_filtered(&self, source: &str, cursor: Option<Value>, limit: usize, filter: &SessionFilter) -> Result<Value, String> {
        let source = NativeSource::parse(source)?;
        if !(1..=50).contains(&limit) { return Err("invalid list limit".into()); }
        let skip = match cursor {
            None => 0,
            Some(v) => {
                let c: ListCursor = serde_json::from_value(v).map_err(|_| "invalid list cursor")?;
                if c.source != source.name() || c.kind != "list" || c.filter != filter.fingerprint() { return Err("invalid list cursor".into()); }
                c.skip
            }
        };
        let Some(walk) = self.walked(source) else { return Ok(unavailable(source, "no retained source directory for this agent")) };
        let limited = walk.1;
        let mut entries: Vec<&Entry> = walk.0.iter().filter(|e| filter.matches(&e.id, e.actor.as_deref(), None, e.project.as_deref(), Some(e.updated_ms))).collect();
        entries.sort_by(|a, b| b.updated_ms.cmp(&a.updated_ms).then_with(|| a.id.cmp(&b.id)).then_with(|| a.actor.cmp(&b.actor)));
        let mut page: Vec<&Entry> = Vec::with_capacity(limit);
        let mut visible = 0usize;
        let mut has_more = false;
        for e in entries {
            if is_own_inference_file(source, &e.path) { continue; }
            if visible < skip {
                visible += 1;
                continue;
            }
            if page.len() < limit {
                page.push(e);
                visible += 1;
            } else {
                has_more = true;
                break;
            }
        }
        if skip > visible { return Err("invalid list cursor".into()); }
        let end = skip.saturating_add(page.len());
        let sessions: Vec<Value> = page.iter().map(|e| {
            let mut row = json!({"source":source.name(),"id":e.id,"updatedMs":e.updated_ms});
            if let Some(actor) = &e.actor { row["actorId"] = json!(actor); row["parentSessionId"] = json!(e.id); }
            row
        }).collect();
        let next = has_more.then(|| json!(ListCursor { source: source.name().into(), kind: "list".into(), skip: end, filter: filter.fingerprint() }));
        let state = if limited { "limited" } else if visible == 0 { "empty" } else { "available" };
        let mut warnings: Vec<String> = if limited { vec![format!("sin datos: scan stopped after {MAX_FILES} entries; other sessions are not listed")] } else { vec![] };
        if filter.has_folder() && source != NativeSource::Claude { warnings.push(NO_FOLDERS.into()); }
        Ok(json!({"source":source.name(),"state":state,"sessions":sessions,"next":next,"warnings":warnings}))
    }

    pub fn read(&self, source: &str, session_id: &str, actor_id: Option<&str>, cursor: Option<Value>, page_chars: usize) -> Result<Value, String> {
        let source = NativeSource::parse(source)?;
        if !safe_id(session_id) || !(1..=MAX_PAGE).contains(&page_chars) { return Err("invalid session id or page size".into()); }
        if let Some(actor) = actor_id { if source != NativeSource::Claude || !safe_id(actor) { return Err("invalid actor id".into()); } }
        let (offset, prefix) = match cursor {
            None => (0, hash("")),
            Some(v) => {
                let c: ReadCursor = serde_json::from_value(v).map_err(|_| "invalid read cursor")?;
                if c.source != source.name() || c.kind != "read" || c.session_id != session_id || c.actor_id.as_deref() != actor_id
                    || c.prefix_hash.len() != 16 || !c.prefix_hash.bytes().all(|b| b.is_ascii_hexdigit()) { return Err("invalid read cursor".into()); }
                (c.offset, c.prefix_hash)
            }
        };
        let session = |state: &str, content: &str, next: Value, eof: bool, warnings: Vec<String>| {
            let mut v = json!({"source":source.name(),"sessionId":session_id,"state":state,"content":content,"next":next,"eof":eof,"warnings":warnings});
            if let Some(actor) = actor_id { v["actorId"] = json!(actor); }
            v
        };
        let (streamed, kept) = match self.open(source, session_id, actor_id)? {
            Opened::File(file, version, canonical) => self.filtered(source, file, &version.path, canonical)?,
            Opened::NoRoot => return Ok(unavailable(source, "no retained source directory for this agent")),
            Opened::TooLarge => return Ok(session("limited", "", Value::Null, false, vec![TOO_LARGE.into()])),
        };
        let (text, malformed, incomplete) = match &*streamed {
            Streamed::Ok((text, malformed, incomplete)) => (text.as_str(), *malformed, *incomplete),
            Streamed::TooLarge => return Ok(session("limited", "", Value::Null, false, vec![TOO_LARGE.into()])),
        };
        if offset > text.len() || !text.is_char_boundary(offset) { return Err("invalid or stale cursor".into()); }
        let at = self.prefix_state(kept.as_ref(), text, offset);
        if format!("{at:016x}") != prefix { return Err("invalid or stale cursor".into()); }
        let end = text[offset..].char_indices().nth(page_chars).map_or(text.len(), |(i, _)| offset + i);
        let eof = end == text.len();
        let mut warnings = vec![FILTER_NOTE.to_owned()];
        if malformed > 0 { warnings.push(format!("{malformed} malformed record{} omitted", if malformed == 1 { "" } else { "s" })); }
        if incomplete { warnings.push("incomplete final record (still being written) not shown".into()); }
        let next = if eof { Value::Null } else {
            let state = fnv(at, &text.as_bytes()[offset..end]);
            self.remember_hash(kept.as_ref(), end, state);
            json!(ReadCursor { source: source.name().into(), kind: "read".into(), session_id: session_id.into(), actor_id: actor_id.map(str::to_owned), offset: end, prefix_hash: format!("{state:016x}") })
        };
        Ok(session(if text.is_empty() { "empty" } else { "available" }, &text[offset..end], next, eof, warnings))
    }

    /// The full id, the file and the last write (ms) of the one main session `session_id` names (whole, or the short tag
    /// World prints). For AETHER's own use (`aether::resume`): the path never goes to a caller of the session tools.
    pub(crate) fn locate(&self, source: NativeSource, session_id: &str) -> Result<(String, PathBuf, u64), String> {
        if !safe_id(session_id) { return Err("session not found".into()); }
        if let Some((path, _, full_id)) = self.direct_fast_file(source, session_id, None) {
            let updated = fs::metadata(&path).map_or(0, |m| modified_ms(&m));
            return Ok((full_id, path, updated));
        }
        let cache_key = self.feed.is_none().then(|| PathCacheKey {
            source,
            roots: self.source_roots(source),
            session_id: session_id.to_owned(),
            actor_id: None,
        });
        if let Some(ref key) = cache_key {
            match path_cache_get(key) {
                PathLookup::Hit(path, full_id) => {
                    if self.still_confined(source, &path).is_some() && !is_own_inference_file(source, &path) {
                        if let Ok(meta) = fs::metadata(&path) {
                            return Ok((full_id, path, modified_ms(&meta)));
                        }
                    }
                    path_cache_evict(key);
                }
                PathLookup::Miss(stamps) => {
                    if neg_stamps_unchanged(&stamps) {
                        return Err("session not found".into());
                    }
                    path_cache_evict(key);
                }
                PathLookup::Absent => {}
            }
        }
        let walk = if self.feed.is_none() { self.walked(source) } else { self.scan(source).map(Arc::new) };
        let Some(walk) = walk else { return Err("session not found".into()) };
        let found = match resolve_session(
            walk.0.iter()
                .filter(|e| e.actor.is_none() && id_candidate(&e.id, session_id) && !is_own_inference_file(source, &e.path))
                .map(|e| (e.id.clone(), e)),
            session_id,
        ) {
            Ok(found) => found,
            Err(e) => {
                if e == "session not found" {
                    if let Some(key) = cache_key {
                        let stamps = self.neg_dir_stamps(source);
                        if !stamps.is_empty() {
                            path_cache_put(key, PathCacheEntry::Miss { at: Instant::now(), dir_stamps: stamps });
                        }
                    }
                }
                return Err(e);
            }
        };
        self.still_confined(source, &found.path).ok_or("session not found")?;
        if let Some(key) = cache_key {
            path_cache_put(key, PathCacheEntry::Hit { path: found.path.clone(), full_id: found.id.clone(), at: Instant::now() });
        }
        Ok((found.id.clone(), found.path.clone(), found.updated_ms))
    }

    /// Opens the one retained file `session_id` (and `actor_id`) names, returning its version before reading its body.
    /// A feed-scoped store first tries the file its recent walk names (`walked_path`); anything else tries O(1) direct
    /// lookups (`claude_main_file`, `agy_main_file`, `codex_recent_file`) and `PATH_CACHE` before falling back to a walk.
    fn open(&self, source: NativeSource, session_id: &str, actor_id: Option<&str>) -> Result<Opened, String> {
        if let Some((path, canonical)) = self.walked_path(source, session_id, actor_id) {
            if let Some((file, meta)) = fs::File::open(&path).ok().and_then(|f| f.metadata().ok().map(|m| (f, m))) {
                if meta.len() > MAX_RAW_BYTES { return Ok(Opened::TooLarge); }
                let version = Version { path: canonical.clone(), len: meta.len(), modified: meta.modified().ok() };
                return Ok(Opened::File(file, version, Some(canonical)));
            }
        }
        // Direct O(1) / newest-3-days lookups always run before the negative path cache so a newly created
        // file on disk is found immediately (even inside the same NTFS timestamp tick).
        if let Some((path, canonical, _)) = self.direct_fast_file(source, session_id, actor_id) {
            let file = fs::File::open(&path).map_err(|_| "source unreadable")?;
            let meta = file.metadata().map_err(|_| "source unreadable")?;
            let len = meta.len();
            if len > MAX_RAW_BYTES { return Ok(Opened::TooLarge); }
            let version = Version { path: canonical.clone(), len, modified: meta.modified().ok() };
            return Ok(Opened::File(file, version, Some(canonical)));
        }
        let cache_key = self.feed.is_none().then(|| PathCacheKey {
            source,
            roots: self.source_roots(source),
            session_id: session_id.to_owned(),
            actor_id: actor_id.map(str::to_owned),
        });
        if let Some(ref key) = cache_key {
            match path_cache_get(key) {
                PathLookup::Hit(path, _) => {
                    if let Some(canonical) = self.still_confined(source, &path) {
                        if !is_own_inference_file(source, &path) {
                            if let Ok(file) = fs::File::open(&path) {
                                if let Ok(meta) = file.metadata() {
                                    let len = meta.len();
                                    if len > MAX_RAW_BYTES { return Ok(Opened::TooLarge); }
                                    let version = Version { path: canonical.clone(), len, modified: meta.modified().ok() };
                                    return Ok(Opened::File(file, version, Some(canonical)));
                                }
                            }
                        }
                    }
                    path_cache_evict(key);
                }
                PathLookup::Miss(stamps) => {
                    if neg_stamps_unchanged(&stamps) {
                        return Err("session not found".into());
                    }
                    path_cache_evict(key);
                }
                PathLookup::Absent => {}
            }
        }
        let resolve = |entries: &[Entry]| -> Result<(PathBuf, PathBuf, String), String> {
            // The id may be the full one or the short tag World prints (see `resolve_session`).
            let found = resolve_session(
                entries.iter()
                    .filter(|e| e.actor.as_deref() == actor_id && id_candidate(&e.id, session_id))
                    .filter(|e| !is_own_inference_file(source, &e.path))
                    .map(|e| (e.id.clone(), e)),
                session_id,
            )?;
            let canonical = self.still_confined(source, &found.path).ok_or_else(|| "source unreadable".to_owned())?;
            Ok((found.path.clone(), canonical, found.id.clone()))
        };
        let (path, canonical, full_id) = if self.feed.is_none() {
            let Some(walk) = self.walked(source) else { return Ok(Opened::NoRoot) };
            match resolve(&walk.0) {
                Ok(triple) => triple,
                Err(e) if e == "source unreadable" => {
                    // Cached entry moved or vanished since the short-TTL walk; rescan once directly.
                    let Some((fresh, _)) = self.scan(source) else { return Ok(Opened::NoRoot) };
                    resolve(&fresh)?
                }
                Err(e) => {
                    if e == "session not found" {
                        if let Some(key) = cache_key {
                            let stamps = self.neg_dir_stamps(source);
                            if !stamps.is_empty() {
                                path_cache_put(key, PathCacheEntry::Miss { at: Instant::now(), dir_stamps: stamps });
                            }
                        }
                    }
                    return Err(e);
                }
            }
        } else {
            let Some((entries, _)) = self.scan(source) else { return Ok(Opened::NoRoot) };
            resolve(&entries)?
        };
        let file = fs::File::open(&path).map_err(|_| "source unreadable")?;
        let meta = file.metadata().map_err(|_| "source unreadable")?;
        let len = meta.len();
        if len > MAX_RAW_BYTES { return Ok(Opened::TooLarge); }
        if let Some(key) = cache_key {
            path_cache_put(key, PathCacheEntry::Hit { path, full_id, at: Instant::now() });
        }
        let version = Version { path: canonical.clone(), len, modified: meta.modified().ok() };
        Ok(Opened::File(file, version, Some(canonical)))
    }

    /// The filtered text of an opened file. A feed-scoped store answers from what it kept for this exact version
    /// (canonical path, length and a settled modification time of the open handle) and keeps what it reads, unless the file
    /// changed while it was being read. The key is returned only for a kept text, whose prefix hashes may be remembered.
    fn filtered(&self, source: NativeSource, file: fs::File, path: &Path, canonical: Option<PathBuf>) -> Result<(Arc<Streamed>, Option<feed::Key>), String> {
        let Some(cache) = &self.feed else { return Ok((Arc::new(filtered_jsonl_stream(source, &file)?), None)) };
        let stamp = |f: &fs::File| f.metadata().ok().and_then(|m| Some((m.len(), m.modified().ok()?)));
        let (Some(path), Some((len, modified))) = (canonical.or_else(|| path.canonicalize().ok()), stamp(&file)) else {
            return Ok((Arc::new(filtered_jsonl_stream(source, &file)?), None));
        };
        let key = feed::Key { path, len, modified };
        if let Some(kept) = feed::lock(cache).text(&key) { return Ok((kept, Some(key))); }
        // A file that only grew since its text was kept, and whose first `consumed` bytes (up to the end of the last whole
        // line kept) all hash as they did: filter just what was appended. Anything else is filtered again from its start.
        // The hash reads the whole prefix, so it runs after the cache lock is released.
        let resumable = feed::lock(cache).resumable(&key);
        let prior = resumable.filter(|(_, resume)| resume.matches(&file));
        let (streamed, stopped) = match prior {
            Some((body, resume)) => match (&*body, (&file).seek(SeekFrom::Start(resume.consumed))) {
                (Streamed::Ok((text, malformed, _)), Ok(_)) => stream(source, &file, Some(Resumed { consumed: resume.consumed, calls: resume.calls, hash: resume.hash, text: text.clone(), malformed: *malformed }))?,
                _ => from_start(source, &file)?,
            },
            // Checking the prefix moved the handle.
            None => from_start(source, &file)?,
        };
        let streamed = Arc::new(streamed);
        let resume = matches!(&*streamed, Streamed::Ok(..)).then(|| feed::Resume { consumed: stopped.consumed, calls: stopped.calls, hash: stopped.hash }).filter(|r| r.consumed > 0);
        if stamp(&file) != Some((len, modified)) { return Ok((streamed, None)); }
        let mut kept = feed::lock(cache);
        kept.keep_text(&key, streamed.clone());
        if let Some(resume) = resume { kept.keep_resume(&key, resume); }
        drop(kept);
        Ok((streamed, Some(key)))
    }

    /// The hash state of `text[..offset]`, continued from the nearest state remembered for this kept text.
    fn prefix_state(&self, kept: Option<&feed::Key>, text: &str, offset: usize) -> u64 {
        let nearest = self.feed.as_ref().zip(kept).and_then(|(cache, key)| feed::lock(cache).nearest_hash(key, offset));
        let (from, state) = nearest.unwrap_or((0, FNV_START));
        let at = fnv(state, &text.as_bytes()[from..offset]);
        self.remember_hash(kept, offset, at);
        at
    }
    fn remember_hash(&self, kept: Option<&feed::Key>, offset: usize, state: u64) {
        if let (Some(cache), Some(key)) = (&self.feed, kept) { feed::lock(cache).remember_hash(key, offset, state); }
    }

    /// The session as a navigable timeline (`session_timeline`), built from the same filtered records `read` pages.
    /// `Ok(Err(value))` is the store saying it has nothing to read (no directory, or a file over the limit), in the
    /// shape `read` gives. Antigravity records carry no typed tool calls, so that source has no timeline.
    pub fn timeline(&self, source: &str, session_id: &str, actor_id: Option<&str>) -> Result<Result<(Arc<Timeline>, Vec<String>), Value>, String> {
        Ok(self.timeline_inner(source, session_id, actor_id)?.map(|(tl, warnings, _)| (tl, warnings)))
    }

    /// `timeline`, plus live Claude subagent listing from the already-resolved session folder so callers
    /// never repeat `claude_main_file` or a full `scan` for short session IDs.
    pub fn timeline_with_subagents(&self, source: &str, session_id: &str, actor_id: Option<&str>) -> Result<Result<(Arc<Timeline>, Vec<String>, Vec<Value>), Value>, String> {
        let is_claude_main = source == "claude" && actor_id.is_none();
        Ok(self.timeline_inner(source, session_id, actor_id)?.map(|(tl, warnings, canonical)| {
            let subagents = if is_claude_main {
                let full_id = stem(&canonical).unwrap_or(session_id);
                self.subagents_in_main_dir(&canonical, full_id)
            } else {
                Vec::new()
            };
            (tl, warnings, subagents)
        }))
    }

    fn timeline_inner(&self, source: &str, session_id: &str, actor_id: Option<&str>) -> Result<Result<(Arc<Timeline>, Vec<String>, PathBuf), Value>, String> {
        let source = NativeSource::parse(source)?;
        let format = match source {
            NativeSource::Claude => Format::Claude,
            NativeSource::Codex => Format::Codex,
            NativeSource::Agy => Format::Agy,
        };
        if !safe_id(session_id) { return Err("invalid session id or page size".into()); }
        if let Some(actor) = actor_id { if source != NativeSource::Claude || !safe_id(actor) { return Err("invalid actor id".into()); } }
        let (file, version) = match self.open(source, session_id, actor_id)? {
            Opened::File(file, version, _) => (file, version),
            Opened::NoRoot => return Ok(Err(unavailable(source, "no retained source directory for this agent"))),
            Opened::TooLarge => return Ok(Err(json!({"source":source.name(),"sessionId":session_id,"state":"limited","next":null,"eof":false,"warnings":[TOO_LARGE]}))),
        };
        let canonical = version.path.clone();
        let mut warnings = vec![FILTER_NOTE.to_owned()];
        // Fast path: unchanged file hits the multi-slot LRU cache without acquiring the per-path single-flight lock.
        if version.modified.is_some() {
            let mut cache = TIMELINE_CACHE.lock().unwrap_or_else(|p| p.into_inner());
            if let Some((timeline, notes)) = cache.get(source, &version) {
                warnings.extend(notes);
                return Ok(Ok((timeline, warnings, canonical)));
            }
        }
        // Single-flight per canonical path: concurrent `index` + `tail` calls on the same session parse once.
        let path_lock = timeline_single_flight(&version.path);
        let _flight_guard = path_lock.lock().unwrap_or_else(|p| p.into_inner());
        let resumable = if version.modified.is_some() {
            let mut cache = TIMELINE_CACHE.lock().unwrap_or_else(|p| p.into_inner());
            if let Some((timeline, notes)) = cache.get(source, &version) {
                warnings.extend(notes);
                return Ok(Ok((timeline, warnings, canonical)));
            }
            cache.resumable(source, &version)
        } else {
            None
        };
        let (streamed, stopped) = match resumable.filter(|r| r.resume.matches(&file)) {
            Some(res) if (&file).seek(SeekFrom::Start(res.resume.consumed)).is_ok() => {
                stream_timeline(source, format, &file, Some(ResumedTimeline {
                    consumed: res.resume.consumed,
                    calls: res.resume.calls,
                    hash: res.resume.hash,
                    builder: (*res.builder).clone(),
                    filtered_bytes: res.filtered_bytes,
                    malformed: res.malformed,
                }))?
            }
            _ => timeline_from_start(source, format, &file)?,
        };
        let (builder, filtered_bytes, malformed, incomplete) = match streamed {
            TimelineStreamed::Ok(res) => res,
            TimelineStreamed::TooLarge => return Ok(Err(json!({"source":source.name(),"sessionId":session_id,"state":"limited","next":null,"eof":false,"warnings":[TOO_LARGE]}))),
        };
        let mut notes = Vec::new();
        if malformed > 0 { notes.push(format!("{malformed} malformed record{} omitted", if malformed == 1 { "" } else { "s" })); }
        if incomplete { notes.push("incomplete final record (still being written) not shown".into()); }
        let unchanged = version.modified.is_some()
            && file.metadata().ok().map(|m| (m.len(), m.modified().ok())) == Some((version.len, version.modified));
        let timeline = if unchanged && stopped.consumed > 0 {
            let timeline = Arc::new(builder.snapshot());
            let resumable = Some(ResumableTimeline {
                builder: Arc::new(builder),
                filtered_bytes,
                malformed,
                resume: feed::Resume { consumed: stopped.consumed, calls: stopped.calls, hash: stopped.hash },
            });
            TIMELINE_CACHE.lock().unwrap_or_else(|p| p.into_inner())
                .insert(source, version, timeline.clone(), notes.clone(), resumable);
            timeline
        } else {
            let timeline = Arc::new(builder.into_timeline());
            if unchanged {
                TIMELINE_CACHE.lock().unwrap_or_else(|p| p.into_inner())
                    .insert(source, version, timeline.clone(), notes.clone(), None);
            }
            timeline
        };
        warnings.extend(notes);
        Ok(Ok((timeline, warnings, canonical)))
    }

    fn subagents_in_main_dir(&self, main_canonical: &Path, session_id: &str) -> Vec<Value> {
        let base = self.roots.iter()
            .filter(|(s, _)| *s == NativeSource::Claude)
            .find_map(|(_, r)| r.canonicalize().ok().filter(|b| main_canonical.starts_with(b)));
        let dir = main_canonical.with_extension("").join("subagents");
        let mut children: Vec<Entry> = match (base, fs::read_dir(&dir)) {
            (Some(base), Ok(read)) if regular(&dir) && dir.canonicalize().is_ok_and(|c| c.starts_with(&base)) => read.flatten()
                .filter_map(|e| {
                    let ft = e.file_type().ok()?;
                    if entry_is_link(&ft) || !ft.is_file() { return None; }
                    let name = e.file_name();
                    let actor = name.to_str()?.strip_suffix(".jsonl")?.strip_prefix("agent-")?.to_owned();
                    let meta = e.metadata().ok()?;
                    if !meta_is_regular(&meta) { return None; }
                    entry_with_ms(session_id, Some(&actor), dir.join(name), modified_ms(&meta))
                })
                .collect(),
            _ => Vec::new(),
        };
        children.sort_by(|a, b| b.updated_ms.cmp(&a.updated_ms).then_with(|| a.actor.cmp(&b.actor)));
        children.into_iter().take(20).filter_map(|e| e.actor.map(|actor| json!({"actorId": actor, "updatedMs": e.updated_ms}))).collect()
    }

    /// Retained Claude subagent actor IDs belonging to `session_id` (full id or short prefix), newest first.
    pub fn subagents(&self, source: &str, session_id: &str) -> Vec<Value> {
        if NativeSource::parse(source).ok() != Some(NativeSource::Claude) || !safe_id(session_id) {
            return Vec::new();
        }
        // A full id found by name: its `<id>/subagents/` folder is listed alone, not every transcript (S6, as `open`).
        if let Some((_, main_canonical)) = self.claude_main_file(NativeSource::Claude, session_id, None) {
            return self.subagents_in_main_dir(&main_canonical, session_id);
        }
        let walk = if self.feed.is_none() { self.walked(NativeSource::Claude) } else { self.scan(NativeSource::Claude).map(Arc::new) };
        let Some(walk) = walk else { return Vec::new() };
        let entries = &walk.0;
        let parent_id = resolve_session(
            entries.iter().filter(|e| e.actor.is_none() && id_candidate(&e.id, session_id)).map(|e| (e.id.clone(), e.id.clone())),
            session_id,
        ).unwrap_or_else(|_| session_id.to_owned());
        if entries.iter().any(|e| e.actor.is_none() && e.id == parent_id && is_own_inference_file(NativeSource::Claude, &e.path)) {
            return Vec::new();
        }
        let mut children: Vec<&Entry> = entries.iter()
            .filter(|e| e.id == parent_id && e.actor.is_some() && !is_own_inference_file(NativeSource::Claude, &e.path))
            .collect();
        children.sort_by(|a, b| b.updated_ms.cmp(&a.updated_ms).then_with(|| a.actor.cmp(&b.actor)));
        children.into_iter().take(20).filter_map(|e| {
            e.actor.as_deref().map(|actor| json!({"actorId": actor, "updatedMs": e.updated_ms}))
        }).collect()
    }
}

/// `File` carries the canonical path when the lookup already resolved it.
enum Opened { File(fs::File, Version, Option<PathBuf>), NoRoot, TooLarge }
enum Streamed { Ok((String, usize, bool)), TooLarge }
/// One version of a retained file: its canonical path, length, and full-resolution modification time.
#[derive(Clone, PartialEq, Eq)]
struct Version { path: PathBuf, len: u64, modified: Option<SystemTime> }

const TIMELINE_CACHE_SLOTS: usize = 16;
const TIMELINE_RESUME_BYTES: usize = 48 * 1024 * 1024;

#[derive(Clone)]
struct ResumableTimeline {
    builder: Arc<TimelineBuilder>,
    filtered_bytes: usize,
    malformed: usize,
    resume: feed::Resume,
}

impl ResumableTimeline {
    fn approx_bytes(&self) -> usize {
        self.builder.approx_bytes()
    }
}

struct CachedTimeline {
    source: NativeSource,
    version: Version,
    timeline: Arc<Timeline>,
    notes: Vec<String>,
    used: u64,
    resumable: Option<ResumableTimeline>,
}

#[derive(Default)]
struct TimelineCache {
    entries: HashMap<PathBuf, CachedTimeline>,
    resume_bytes: usize,
    clock: u64,
}

impl TimelineCache {
    fn get(&mut self, source: NativeSource, version: &Version) -> Option<(Arc<Timeline>, Vec<String>)> {
        let entry = self.entries.get_mut(&version.path)
            .filter(|e| e.source == source && e.version == *version)?;
        self.clock += 1;
        entry.used = self.clock;
        Some((entry.timeline.clone(), entry.notes.clone()))
    }

    fn resumable(&self, source: NativeSource, version: &Version) -> Option<ResumableTimeline> {
        let entry = self.entries.get(&version.path)
            .filter(|e| e.source == source && e.version.len < version.len)?;
        entry.resumable.clone()
    }

    fn insert(&mut self, source: NativeSource, version: Version, timeline: Arc<Timeline>, notes: Vec<String>, mut resumable: Option<ResumableTimeline>) {
        if let Some(old) = self.entries.remove(&version.path) {
            if let Some(r) = old.resumable { self.resume_bytes = self.resume_bytes.saturating_sub(r.approx_bytes()); }
        }
        if resumable.as_ref().is_some_and(|r| r.approx_bytes() > TIMELINE_RESUME_BYTES) {
            resumable = None;
        }
        let add_bytes = resumable.as_ref().map_or(0, ResumableTimeline::approx_bytes);
        while self.entries.len() >= TIMELINE_CACHE_SLOTS {
            let Some(oldest) = self.entries.iter().min_by_key(|(_, e)| e.used).map(|(p, _)| p.clone()) else { break };
            if let Some(old) = self.entries.remove(&oldest) {
                if let Some(r) = old.resumable { self.resume_bytes = self.resume_bytes.saturating_sub(r.approx_bytes()); }
            }
        }
        while self.resume_bytes + add_bytes > TIMELINE_RESUME_BYTES {
            let Some(oldest_res) = self.entries.iter()
                .filter(|(_, e)| e.resumable.is_some())
                .min_by_key(|(_, e)| e.used)
                .map(|(p, _)| p.clone()) else { break };
            if let Some(e) = self.entries.get_mut(&oldest_res) {
                if let Some(r) = e.resumable.take() {
                    self.resume_bytes = self.resume_bytes.saturating_sub(r.approx_bytes());
                }
            }
        }
        self.clock += 1;
        self.resume_bytes += add_bytes;
        self.entries.insert(version.path.clone(), CachedTimeline {
            source,
            version,
            timeline,
            notes,
            used: self.clock,
            resumable,
        });
    }
}

/// Multi-slot LRU timeline cache with bounded incremental filtered-text resume state.
static TIMELINE_CACHE: LazyLock<Mutex<TimelineCache>> = LazyLock::new(|| Mutex::new(TimelineCache::default()));
/// Per-canonical-path single-flight locks so parallel reads of the same session coalesce to one parse.
static TIMELINE_IN_FLIGHT: LazyLock<Mutex<HashMap<PathBuf, Weak<Mutex<()>>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn timeline_single_flight(path: &Path) -> Arc<Mutex<()>> {
    let mut map = TIMELINE_IN_FLIGHT.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(lock) = map.get(path).and_then(Weak::upgrade) {
        return lock;
    }
    if map.len() >= 64 {
        map.retain(|_, w| w.strong_count() > 0);
    }
    let lock = Arc::new(Mutex::new(()));
    map.insert(path.to_path_buf(), Arc::downgrade(&lock));
    lock
}

// Test-only: bytes of non-blank lines this thread has passed through the filter.
#[cfg(test)]
thread_local! { static FILTERED_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

/// Streams one JSONL file line by line, filtering each record before counting against `MAX_BYTES`
/// so large base64 screenshots are stripped without rejecting the session.
fn filtered_jsonl_stream(source: NativeSource, file: impl Read) -> Result<Streamed, String> {
    stream(source, file, None).map(|(streamed, _)| streamed)
}

/// A whole pass over `file`, from its first byte whatever the handle's position.
fn from_start(source: NativeSource, mut file: &fs::File) -> Result<(Streamed, Stopped), String> {
    file.seek(SeekFrom::Start(0)).map_err(|_| "source unreadable")?;
    stream(source, file, None)
}

/// What a filter pass carries from one line to the next and so must hand to a pass that continues it: the filtered
/// text and malformed count so far, and the tool calls whose results are withheld (the filter's only cross-line state).
pub(super) struct Resumed { pub consumed: u64, pub calls: HashSet<String>, pub hash: feed::PrefixHash, pub text: String, pub malformed: usize }
/// Where a pass stopped: the bytes up to the end of its last whole line, the call set and the hash of those bytes.
pub(super) struct Stopped { pub consumed: u64, pub calls: HashSet<String>, pub hash: feed::PrefixHash }

enum TimelineStreamed { Ok((TimelineBuilder, usize, usize, bool)), TooLarge }

struct ResumedTimeline {
    consumed: u64,
    calls: HashSet<String>,
    hash: feed::PrefixHash,
    builder: TimelineBuilder,
    filtered_bytes: usize,
    malformed: usize,
}

/// Counts exact compact-JSON byte length without allocating an intermediate `String`.
struct ByteCounter(usize);
impl std::io::Write for ByteCounter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0 = self.0.saturating_add(buf.len());
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}

fn timeline_from_start(source: NativeSource, format: Format, mut file: &fs::File) -> Result<(TimelineStreamed, Stopped), String> {
    file.seek(SeekFrom::Start(0)).map_err(|_| "source unreadable")?;
    stream_timeline(source, format, file, None)
}

/// Streams JSONL directly into a `TimelineBuilder` (optionally resuming from `from.consumed`),
/// eliminating intermediate JSON serialization + second `serde_json::from_str` and avoiding byte-0 reparse on append.
fn stream_timeline(source: NativeSource, format: Format, file: impl Read, from: Option<ResumedTimeline>) -> Result<(TimelineStreamed, Stopped), String> {
    let start = from.as_ref().map_or(0, |r| r.consumed);
    let mut reader = BufReader::with_capacity(64 * 1024, file.take(MAX_RAW_BYTES + 1 - start));
    let (mut builder, mut filtered_bytes, mut malformed, mut incomplete, mut calls, mut hash) = match from {
        Some(r) => (r.builder, r.filtered_bytes, r.malformed, false, r.calls, r.hash),
        None => (TimelineBuilder::new(None), 0usize, 0usize, false, HashSet::new(), feed::PrefixHash::new()),
    };
    let mut buf = Vec::new();
    let mut first = start == 0;
    let mut raw_read: u64 = start;
    let mut consumed = start;
    loop {
        buf.clear();
        let n = reader.read_until(b'\n', &mut buf).map_err(|_| "source unreadable")?;
        if n == 0 { break; }
        raw_read = raw_read.saturating_add(n as u64);
        if raw_read > MAX_RAW_BYTES {
            return Ok((TimelineStreamed::TooLarge, Stopped { consumed: 0, calls: HashSet::new(), hash: feed::PrefixHash::new() }));
        }
        let has_nl = buf.ends_with(b"\n");
        let mut slice: &[u8] = if has_nl { &buf[..buf.len() - 1] } else { &buf[..] };
        if first {
            first = false;
            slice = slice.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(slice);
        }
        if !has_nl {
            if !slice.iter().all(u8::is_ascii_whitespace) { incomplete = true; }
            break;
        }
        consumed = raw_read;
        hash.update(&buf);
        let line = slice.strip_suffix(b"\r").unwrap_or(slice);
        if line.iter().all(u8::is_ascii_whitespace) { continue; }
        if line.len() > MAX_LINE_BYTES { malformed += 1; continue; }
        #[cfg(test)]
        FILTERED_BYTES.with(|c| c.set(c.get() + line.len()));
        let Ok(raw) = serde_json::from_slice::<Value>(line) else { malformed += 1; continue };
        let record = match source { NativeSource::Claude => claude(&raw, &mut calls), NativeSource::Codex => codex(&raw, &mut calls), NativeSource::Agy => sanitize(&raw) };
        let mut counter = ByteCounter(0);
        let _ = serde_json::to_writer(&mut counter, &record);
        if filtered_bytes.saturating_add(counter.0 + 1) > MAX_BYTES {
            return Ok((TimelineStreamed::TooLarge, Stopped { consumed: 0, calls: HashSet::new(), hash: feed::PrefixHash::new() }));
        }
        filtered_bytes += counter.0 + 1;
        builder.push_value(format, &record);
    }
    Ok((TimelineStreamed::Ok((builder, filtered_bytes, malformed, incomplete)), Stopped { consumed, calls, hash }))
}

/// `filtered_jsonl_stream`, optionally continuing a pass over the same file from the end of its last whole line;
/// `file` must then already be positioned at `from.consumed`.
fn stream(source: NativeSource, file: impl Read, from: Option<Resumed>) -> Result<(Streamed, Stopped), String> {
    let start = from.as_ref().map_or(0, |r| r.consumed);
    let mut reader = BufReader::with_capacity(64 * 1024, file.take(MAX_RAW_BYTES + 1 - start));
    let (mut text, mut malformed, mut incomplete, mut calls, mut hash) = match from {
        Some(r) => (r.text, r.malformed, false, r.calls, r.hash),
        None => (String::new(), 0usize, false, HashSet::new(), feed::PrefixHash::new()),
    };
    let mut buf = Vec::new();
    let mut first = start == 0;
    let mut raw_read: u64 = start;
    let mut consumed = start;
    loop {
        buf.clear();
        let n = reader.read_until(b'\n', &mut buf).map_err(|_| "source unreadable")?;
        if n == 0 { break; }
        raw_read = raw_read.saturating_add(n as u64);
        if raw_read > MAX_RAW_BYTES { return Ok((Streamed::TooLarge, Stopped { consumed: 0, calls: HashSet::new(), hash: feed::PrefixHash::new() })); }
        let has_nl = buf.ends_with(b"\n");
        let mut slice: &[u8] = if has_nl { &buf[..buf.len() - 1] } else { &buf[..] };
        if first {
            first = false;
            slice = slice.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(slice);
        }
        if !has_nl {
            if !slice.iter().all(u8::is_ascii_whitespace) { incomplete = true; }
            break;
        }
        consumed = raw_read;
        hash.update(&buf);
        let line = slice.strip_suffix(b"\r").unwrap_or(slice);
        if line.iter().all(u8::is_ascii_whitespace) { continue; }
        if line.len() > MAX_LINE_BYTES { malformed += 1; continue; }
        #[cfg(test)]
        FILTERED_BYTES.with(|c| c.set(c.get() + line.len()));
        let Ok(raw) = serde_json::from_slice::<Value>(line) else { malformed += 1; continue };
        let record = match source { NativeSource::Claude => claude(&raw, &mut calls), NativeSource::Codex => codex(&raw, &mut calls), NativeSource::Agy => sanitize(&raw) };
        let encoded = record.to_string();
        if text.len().saturating_add(encoded.len() + 1) > MAX_BYTES {
            return Ok((Streamed::TooLarge, Stopped { consumed: 0, calls: HashSet::new(), hash: feed::PrefixHash::new() }));
        }
        text.push_str(&encoded);
        text.push('\n');
    }
    Ok((Streamed::Ok((text, malformed, incomplete)), Stopped { consumed, calls, hash }))
}


fn sanitize_claude_tool_use_result(v: &Value) -> Value {
    let Some(obj) = v.as_object() else { return sanitize(v); };
    if !obj.get("file").and_then(|f| f.get("base64")).is_some_and(Value::is_string) {
        return sanitize(v);
    }
    let mut out = Map::with_capacity(obj.len());
    for (k, val) in obj {
        if k == "file" {
            if let Some(fobj) = val.as_object() {
                let mut fout = Map::with_capacity(fobj.len());
                for (fk, fval) in fobj {
                    if fk == "base64" && fval.is_string() {
                        fout.insert(fk.clone(), json!("[image omitted]"));
                    } else {
                        fout.insert(fk.clone(), sanitize_field(fk, fval));
                    }
                }
                out.insert(k.clone(), Value::Object(fout));
                continue;
            }
        }
        out.insert(k.clone(), sanitize_field(k, val));
    }
    Value::Object(out)
}

fn sanitize_claude_blocks(blocks: &[Value], calls: &mut HashSet<String>) -> (Value, bool) {
    let mut parts = Vec::with_capacity(blocks.len());
    let mut withheld = false;
    for block in blocks {
        let Some(m) = block.as_object() else {
            parts.push(sanitize(block));
            continue;
        };
        match m.get("type").and_then(Value::as_str) {
            Some("image") => {
                parts.push(Value::String("[image omitted]".into()));
                continue;
            }
            Some("redacted_thinking") => {
                parts.push(json!("[redacted thinking omitted]"));
                continue;
            }
            Some("tool_use") => {
                if m.get("input").is_some_and(sensitive_value) {
                    if let Some(id) = m.get("id").and_then(Value::as_str) {
                        calls.insert(id.to_owned());
                    }
                }
            }
            Some("tool_result") => {
                let is_withheld = m.get("tool_use_id").and_then(Value::as_str).is_some_and(|id| calls.contains(id));
                if is_withheld { withheld = true; }
                let mut part = Map::with_capacity(m.len() + usize::from(is_withheld));
                for (k, v) in m {
                    if is_stripped_content_key(k) { continue; }
                    if k == "content" {
                        if is_withheld {
                            part.insert(k.clone(), json!(WITHHELD));
                        } else if v.is_array() {
                            part.insert(k.clone(), sanitize_content(v));
                        } else {
                            part.insert(k.clone(), sanitize_field(k, v));
                        }
                    } else {
                        part.insert(k.clone(), sanitize_field(k, v));
                    }
                }
                if is_withheld && !part.contains_key("content") {
                    part.insert("content".into(), json!(WITHHELD));
                }
                parts.push(Value::Object(part));
                continue;
            }
            _ => {}
        }
        let part = m.iter()
            .filter(|(k, _)| !is_stripped_content_key(k))
            .map(|(k, v)| (k.clone(), sanitize_field(k, v)))
            .collect();
        parts.push(Value::Object(part));
    }
    (Value::Array(parts), withheld)
}

/// Single-pass Claude record filter: avoids sanitizing nested `progress.data.message`, `message.content`,
/// `tool_result` arrays, `redacted_thinking`, `toolUseResult.file.base64`, or withheld results more than once.
fn claude(raw: &Value, calls: &mut HashSet<String>) -> Value {
    let Some(obj) = raw.as_object() else { return sanitize(raw); };
    let is_progress_nested = obj.get("type").and_then(Value::as_str) == Some("progress")
        && obj.get("data").and_then(|d| d.get("message")).is_some_and(Value::is_object);
    // Preserve exact call-set update order: nested `progress.data.message` runs before `message.content`.
    let nested_progress_msg = is_progress_nested.then(|| claude(&obj["data"]["message"], calls));
    let message_blocks = obj.get("message").and_then(|m| m.get("content")).and_then(Value::as_array)
        .map(|blocks| sanitize_claude_blocks(blocks, calls));
    let withheld = message_blocks.as_ref().is_some_and(|(_, w)| *w);
    let mut message_content = message_blocks.map(|(c, _)| c);
    let mut nested_msg = nested_progress_msg;

    let mut out = Map::with_capacity(obj.len());
    for (k, v) in obj {
        if k == "data" && nested_msg.is_some() {
            if let Some(dobj) = v.as_object() {
                let mut dout = Map::with_capacity(dobj.len());
                for (dk, dv) in dobj {
                    if dk == "message" {
                        if let Some(mval) = nested_msg.take() {
                            dout.insert(dk.clone(), mval);
                            continue;
                        }
                    }
                    dout.insert(dk.clone(), sanitize_field(dk, dv));
                }
                out.insert(k.clone(), Value::Object(dout));
                continue;
            }
        }
        if k == "message" && message_content.is_some() {
            if let Some(mobj) = v.as_object() {
                let mut mout = Map::with_capacity(mobj.len());
                for (mk, mv) in mobj {
                    if mk == "content" {
                        if let Some(cval) = message_content.take() {
                            mout.insert(mk.clone(), cval);
                            continue;
                        }
                    }
                    mout.insert(mk.clone(), sanitize_field(mk, mv));
                }
                out.insert(k.clone(), Value::Object(mout));
                continue;
            }
        }
        if k == "toolUseResult" {
            // Claude repeats the tool output in `toolUseResult`; never let it bypass the withheld block.
            if withheld {
                out.insert(k.clone(), json!(WITHHELD));
            } else {
                out.insert(k.clone(), sanitize_claude_tool_use_result(v));
            }
            continue;
        }
        out.insert(k.clone(), sanitize_field(k, v));
    }
    Value::Object(out)
}

/// Single-pass Codex record filter: skips sanitizing fields that are omitted, replaced, or withheld
/// (`replacement_history`, `encrypted_content`, `images`, `input_image`, withheld tool outputs).
fn codex(raw: &Value, calls: &mut HashSet<String>) -> Value {
    let Some(obj) = raw.as_object() else { return sanitize(raw); };
    let Some(payload_obj) = obj.get("payload").and_then(Value::as_object) else { return sanitize(raw); };
    let raw_type = obj.get("type").and_then(Value::as_str);
    let payload_type = payload_obj.get("type").and_then(Value::as_str);
    let call = payload_obj.get("call_id").and_then(Value::as_str);

    // Compaction repeats earlier items; run each through the same filter and call set.
    let replaced = (raw_type == Some("compacted"))
        .then(|| payload_obj.get("replacement_history").and_then(Value::as_array))
        .flatten()
        .map(|items| items.iter().map(|item| codex(&json!({"type":"response_item","payload":item}), calls)["payload"].clone()).collect::<Vec<_>>());

    if matches!(payload_type, Some("function_call" | "custom_tool_call" | "local_shell_call")) {
        let is_sens = payload_obj.get("arguments").is_some_and(sensitive_value)
            || payload_obj.get("input").is_some_and(sensitive_value)
            || payload_obj.get("action").is_some_and(sensitive_value);
        if let (true, Some(id)) = (is_sens, call) {
            calls.insert(id.to_owned());
        }
    }

    let is_withheld_call = call.is_some_and(|id| calls.contains(id));
    let withhold_output = is_withheld_call && matches!(payload_type, Some("function_call_output" | "custom_tool_call_output"));
    let withhold_event = raw_type == Some("event_msg") && is_withheld_call;
    let is_user_msg_event = raw_type == Some("event_msg") && payload_type == Some("user_message");
    let is_reasoning = payload_type == Some("reasoning");
    let is_message = payload_type == Some("message");

    let mut replaced_opt = replaced;
    let mut fields = Map::with_capacity(payload_obj.len());
    for (pk, pv) in payload_obj {
        if pk == "replacement_history" {
            if let Some(items) = replaced_opt.take() {
                fields.insert(pk.clone(), Value::Array(items));
                continue;
            }
        }
        if is_reasoning && pk == "encrypted_content" { continue; }
        if is_user_msg_event && pk == "images" {
            if let Some(imgs) = pv.as_array() {
                fields.insert(pk.clone(), Value::Array(vec![json!("[image omitted]"); imgs.len()]));
                continue;
            }
        }
        if withhold_output && pk == "output" {
            fields.insert(pk.clone(), json!(WITHHELD));
            continue;
        }
        if withhold_event && matches!(pk.as_str(), "stdout" | "stderr" | "aggregated_output" | "formatted_output" | "output" | "result") {
            fields.insert(pk.clone(), json!(WITHHELD));
            continue;
        }
        if is_message && pk == "content" {
            if let Some(blocks) = pv.as_array() {
                let parts = blocks.iter().map(|b| {
                    if b.get("type").and_then(Value::as_str) == Some("input_image") {
                        json!("[image omitted]")
                    } else {
                        sanitize(b)
                    }
                }).collect();
                fields.insert(pk.clone(), Value::Array(parts));
                continue;
            }
        }
        fields.insert(pk.clone(), sanitize_field(pk, pv));
    }
    if withhold_output && !fields.contains_key("output") {
        fields.insert("output".into(), json!(WITHHELD));
    }
    if let Some(items) = replaced_opt {
        fields.insert("replacement_history".into(), Value::Array(items));
    }

    let mut fields = Some(fields);
    let mut out = Map::with_capacity(obj.len());
    for (k, v) in obj {
        if k == "payload" {
            if let Some(f) = fields.take() {
                out.insert(k.clone(), Value::Object(f));
                continue;
            }
        }
        out.insert(k.clone(), sanitize_field(k, v));
    }
    Value::Object(out)
}

#[cfg(test)]
mod fast_open_tests {
    use super::*;

    /// odd/tasks/aether-haiku-latency-live-detection.md S6: a full Claude id is opened from its project folder without the
    /// walk; a short id, a sub-agent and a duplicate still go the walk's way, with its answers.
    #[test]
    fn a_full_claude_id_opens_its_file_and_short_or_duplicate_ids_keep_the_walk_s_answers() {
        let root = std::env::temp_dir().join(format!("aether-native-open-{}", uuid::Uuid::new_v4()));
        let line = "{\"type\":\"user\",\"sessionId\":\"x\",\"message\":{\"role\":\"user\",\"content\":\"hola\"}}\n";
        for project in ["C--a", "C--b"] { fs::create_dir_all(root.join(project)).unwrap(); }
        let id = "0f8fad5b-d9cb-469f-a165-70867728950e";
        fs::write(root.join("C--a").join(format!("{id}.jsonl")), line).unwrap();
        let store = NativeTranscriptStore::new(vec![(NativeSource::Claude, root.clone())]);
        let (fast, _) = store.claude_main_file(NativeSource::Claude, id, None).expect("found by name");
        assert!(fast.ends_with(format!("C--a/{id}.jsonl").replace('/', std::path::MAIN_SEPARATOR_STR)));
        assert!(store.timeline("claude", id, None).unwrap().is_ok(), "read through the fast path");
        assert!(store.claude_main_file(NativeSource::Claude, &id[id.len() - 12..], None).is_none(), "a short id is the walk's");
        assert!(store.timeline("claude", &id[id.len() - 12..], None).unwrap().is_ok(), "and the walk still resolves it");
        assert!(store.claude_main_file(NativeSource::Claude, id, Some("a1")).is_none(), "a sub-agent is the walk's");
        fs::write(root.join("C--b").join(format!("{id}.jsonl")), line).unwrap();
        assert!(store.claude_main_file(NativeSource::Claude, id, None).is_none(), "two of them: the walk decides");
        assert_eq!(store.timeline("claude", id, None).err().as_deref(), Some("duplicate session id"));
        assert_eq!(store.timeline("claude", "no-such-session-0000", None).err().as_deref(), Some("session not found"));
        // Sub-agents of a full id come from its own folder, newest first, as the walk lists them.
        fs::remove_file(root.join("C--b").join(format!("{id}.jsonl"))).unwrap();
        let subs = root.join("C--a").join(id).join("subagents");
        fs::create_dir_all(&subs).unwrap();
        fs::write(subs.join("agent-a1.jsonl"), line).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(subs.join("agent-b2.jsonl"), line).unwrap();
        fs::write(subs.join("notes.txt"), "x").unwrap();
        let fast: Vec<Value> = store.subagents("claude", id);
        assert_eq!(fast.iter().map(|v| v["actorId"].as_str().unwrap()).collect::<Vec<_>>(), ["b2", "a1"]);
        let walked = store.subagents("claude", &id[id.len() - 12..]);
        assert_eq!(walked, fast, "the walk (short id) lists the same");
        let (_, _, via_full) = store.timeline_with_subagents("claude", id, None).unwrap().unwrap();
        let (_, _, via_short) = store.timeline_with_subagents("claude", &id[id.len() - 12..], None).unwrap().unwrap();
        assert_eq!(via_full, fast, "timeline_with_subagents matches subagents for full id");
        assert_eq!(via_short, fast, "timeline_with_subagents matches subagents for short id");
        let _ = fs::remove_dir_all(root);
    }

    /// odd/tasks/observer-idle-load.md S3: a feed-scoped store reuses one walk for listings and lookups for a few
    /// seconds; a session written after that walk is still read at once and listed once the walk is old.
    #[test]
    fn a_feed_scoped_store_reuses_a_recent_walk_and_still_finds_a_new_session() {
        let root = std::env::temp_dir().join(format!("aether-native-walk-{}", uuid::Uuid::new_v4()));
        let line = "{\"type\":\"user\",\"sessionId\":\"x\",\"message\":{\"role\":\"user\",\"content\":\"hola\"}}\n";
        fs::create_dir_all(root.join("C--a")).unwrap();
        let (old, new) = ("0f8fad5b-d9cb-469f-a165-70867728950e", "7c9e6679-7425-40de-944b-e07fc1f90ae7");
        fs::write(root.join("C--a").join(format!("{old}.jsonl")), line).unwrap();
        let store = NativeTranscriptStore::new(vec![(NativeSource::Claude, root.clone())]).feed_scoped();
        let ids = |store: &NativeTranscriptStore| store.list("claude", None, 50).unwrap()["sessions"].as_array().unwrap()
            .iter().map(|r| r["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        assert_eq!(ids(&store), [old]);
        fs::write(root.join("C--a").join(format!("{new}.jsonl")), line).unwrap();
        assert_eq!(ids(&store), [old], "a recent walk answers the listing");
        assert_eq!(store.read("claude", new, None, None, 100).unwrap()["state"], "available", "a session the walk has not seen is read at once");
        feed::lock(store.feed.as_ref().unwrap()).age_walks();
        assert_eq!(ids(&store).len(), 2, "an old walk is done again");
        // A file the walk found and that is gone since is not opened from the walk: the usual lookup answers.
        fs::remove_file(root.join("C--a").join(format!("{old}.jsonl"))).unwrap();
        assert_eq!(store.read("claude", old, None, None, 100).err().as_deref(), Some("session not found"));
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(windows)]
    #[test]
    fn fast_walk_and_claude_main_file_reject_junction_directories() {
        let root = std::env::temp_dir().join(format!("aether-native-junc-{}", uuid::Uuid::new_v4()));
        let outside = std::env::temp_dir().join(format!("aether-native-out-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("C--real")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let real_id = "11111111-1111-4111-8111-111111111111";
        let escaped_id = "22222222-2222-4222-8222-222222222222";
        let line = "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"ok\"}}\n";
        fs::write(root.join("C--real").join(format!("{real_id}.jsonl")), line).unwrap();
        fs::write(outside.join(format!("{escaped_id}.jsonl")), line).unwrap();
        let junction = root.join("C--escaped");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J", &junction.to_string_lossy(), &outside.to_string_lossy()])
            .status().unwrap();
        assert!(status.success(), "mklink /J should succeed without elevation");
        let store = NativeTranscriptStore::new(vec![(NativeSource::Claude, root.clone())]);
        let listed = store.list("claude", None, 50).unwrap();
        let ids: Vec<&str> = listed["sessions"].as_array().unwrap().iter().filter_map(|s| s["id"].as_str()).collect();
        assert_eq!(ids, vec![real_id]);
        assert!(store.claude_main_file(NativeSource::Claude, escaped_id, None).is_none());
        assert_eq!(store.read("claude", escaped_id, None, None, 100).err().as_deref(), Some("session not found"));
        let _ = fs::remove_dir(&junction);
        let _ = fs::remove_dir_all(&outside);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn single_pass_claude_and_codex_filters_preserve_all_redaction_and_withholding_rules() {
        let mut calls = HashSet::new();
        // 1. Claude tool_use reading .env + thinking signature + redacted_thinking + image
        let c1 = json!({
            "type": "assistant",
            "password": "topsecretvalue",
            "message": {
                "role": "assistant",
                "content": [
                    {"type": "thinking", "thinking": "check token=abc123", "signature": "sig-drop"},
                    {"type": "redacted_thinking", "data": "opaque-secret-blob"},
                    {"type": "image", "source": {"data": "raw-base64-img"}},
                    {"type": "tool_use", "id": "tu_env", "name": "Read", "input": {"file_path": "/proj/.ENV"}},
                    {"type": "tool_use", "id": "tu_ok", "name": "Read", "input": {"file_path": "/proj/lib.rs"}}
                ]
            }
        });
        let o1 = claude(&c1, &mut calls);
        assert_eq!(o1["password"], "[redacted]");
        let blk = o1["message"]["content"].as_array().unwrap();
        assert!(blk[0].get("signature").is_none());
        assert_eq!(blk[0]["thinking"], "check token=[redacted]");
        assert_eq!(blk[1], "[redacted thinking omitted]");
        assert_eq!(blk[2], "[image omitted]");
        assert!(calls.contains("tu_env") && !calls.contains("tu_ok"));

        // 2. Claude withheld tool_result + withheld toolUseResult
        let c2 = json!({
            "type": "user",
            "message": {
                "role": "user",
                "content": [
                    {"type": "tool_result", "tool_use_id": "tu_env", "content": [{"type": "text", "text": "DB_PASS=leaked"}]}
                ]
            },
            "toolUseResult": {"file": {"content": "DB_PASS=leaked", "base64": "hugeimg"}}
        });
        let o2 = claude(&c2, &mut calls);
        assert_eq!(o2["message"]["content"][0]["content"], WITHHELD);
        assert_eq!(o2["toolUseResult"], WITHHELD);
        assert!(!o2.to_string().contains("leaked"));

        // 3. Claude non-withheld array tool_result with image + toolUseResult.file.base64 + nested progress
        let c3 = json!({
            "type": "progress",
            "data": {
                "message": {
                    "type": "assistant",
                    "message": {
                        "role": "assistant",
                        "content": [{"type": "tool_use", "id": "tu_nested", "name": "Read", "input": {"path": "id_rsa"}}]
                    }
                }
            },
            "message": {
                "role": "user",
                "content": [
                    {"type": "tool_result", "tool_use_id": "tu_ok", "content": [
                        {"type": "image", "data": "imgbytes"},
                        {"type": "text", "text": "password=inlinepass"}
                    ]}
                ]
            },
            "toolUseResult": {"file": {"base64": "HUGE_BASE64", "api_key": "ksecret"}}
        });
        let o3 = claude(&c3, &mut calls);
        assert!(calls.contains("tu_nested"));
        assert_eq!(o3["message"]["content"][0]["content"][0], "[image omitted]");
        assert_eq!(o3["message"]["content"][0]["content"][1]["text"], "password=[redacted]");
        assert_eq!(o3["toolUseResult"]["file"]["base64"], "[image omitted]");
        assert_eq!(o3["toolUseResult"]["file"]["api_key"], "[redacted]");
        assert!(!o3.to_string().contains("HUGE_BASE64") && !o3.to_string().contains("ksecret"));

        // 4. Codex reasoning, images, input_image, compacted, and withheld event_msg
        let mut ccalls = HashSet::new();
        let x1 = json!({
            "type": "compacted",
            "payload": {
                "replacement_history": [
                    {"type": "function_call", "call_id": "cx1", "arguments": "{\"path\":\"/home/u/.netrc\"}"},
                    {"type": "function_call_output", "call_id": "cx1", "output": "machine secret-login"},
                    {"type": "reasoning", "summary": "safe", "encrypted_content": "ENCRYPTED_BLOB"},
                    {"type": "message", "content": [{"type": "input_image", "url": "data:img"}, {"type": "text", "text": "token=xyz999"}]}
                ]
            }
        });
        let ox1 = codex(&x1, &mut ccalls);
        let hist = ox1["payload"]["replacement_history"].as_array().unwrap();
        assert!(ccalls.contains("cx1"));
        assert_eq!(hist[1]["output"], WITHHELD);
        assert!(hist[2].get("encrypted_content").is_none());
        assert_eq!(hist[3]["content"][0], "[image omitted]");
        assert_eq!(hist[3]["content"][1]["text"], "token=[redacted]");
        assert!(!ox1.to_string().contains("secret-login") && !ox1.to_string().contains("ENCRYPTED_BLOB"));

        let x2 = json!({"type": "event_msg", "payload": {"type": "user_message", "images": ["img1", "img2"], "call_id": "cx1", "stdout": "secret-stdout"}});
        let ox2 = codex(&x2, &mut ccalls);
        assert_eq!(ox2["payload"]["images"], json!(["[image omitted]", "[image omitted]"]));
        assert_eq!(ox2["payload"]["stdout"], WITHHELD);
    }

    #[test]
    fn timeline_cache_holds_multiple_sessions_coalesces_parallel_reads_and_resumes_incrementally() {
        use std::io::Write;
        let root = std::env::temp_dir().join(format!("aether-native-tlcache-{}", uuid::Uuid::new_v4()));
        let proj = root.join("C--proj");
        fs::create_dir_all(&proj).unwrap();
        let id_a = "aaaaaaaa-0000-4000-8000-000000000011";
        let id_b = "bbbbbbbb-0000-4000-8000-000000000022";
        let line = |n: usize| format!("{{\"type\":\"user\",\"timestamp\":\"2026-12-10T10:00:{:02}Z\",\"message\":{{\"role\":\"user\",\"content\":\"turn {n}\"}}}}\n", n % 60);
        let initial_a: String = (0..40).map(line).collect();
        let initial_b: String = (0..30).map(line).collect();
        let path_a = proj.join(format!("{id_a}.jsonl"));
        let path_b = proj.join(format!("{id_b}.jsonl"));
        fs::write(&path_a, &initial_a).unwrap();
        fs::write(&path_b, &initial_b).unwrap();

        let store = Arc::new(NativeTranscriptStore::new(vec![(NativeSource::Claude, root.clone())]));
        // 1. Concurrent reads of A + B coalesce per path and return identical Arc<Timeline> per session.
        let (tl_a1, tl_a2, tl_b1, tl_b2) = std::thread::scope(|s| {
            let h1 = s.spawn(|| store.timeline("claude", id_a, None).unwrap().unwrap().0);
            let h2 = s.spawn(|| store.timeline("claude", id_a, None).unwrap().unwrap().0);
            let h3 = s.spawn(|| store.timeline("claude", id_b, None).unwrap().unwrap().0);
            let h4 = s.spawn(|| store.timeline("claude", id_b, None).unwrap().unwrap().0);
            (h1.join().unwrap(), h2.join().unwrap(), h3.join().unwrap(), h4.join().unwrap())
        });
        assert!(Arc::ptr_eq(&tl_a1, &tl_a2), "parallel reads of session A must share the same cached Timeline");
        assert!(Arc::ptr_eq(&tl_b1, &tl_b2), "parallel reads of session B must share the same cached Timeline");
        // 2. Multi-slot LRU: reading A after B still hits cache without re-filtering.
        FILTERED_BYTES.with(|c| c.set(0));
        let tl_a_again = store.timeline("claude", id_a, None).unwrap().unwrap().0;
        assert!(Arc::ptr_eq(&tl_a1, &tl_a_again), "session A must remain cached after reading session B");
        assert_eq!(FILTERED_BYTES.with(|c| c.get()), 0, "cache hit must filter 0 bytes");

        // 3. Incremental append: appending 1 line filters ONLY that 1 line!
        let appended = line(40);
        fs::OpenOptions::new().append(true).open(&path_a).unwrap().write_all(appended.as_bytes()).unwrap();
        FILTERED_BYTES.with(|c| c.set(0));
        let tl_a_grown = store.timeline("claude", id_a, None).unwrap().unwrap().0;
        assert_eq!(FILTERED_BYTES.with(|c| c.get()), appended.len() - 1, "incremental append must filter only appended line");
        assert_eq!(
            tl_a_grown.page(&crate::session_timeline::Request::default())["entries"].as_u64(),
            Some(41)
        );
        // Verify incremental timeline matches a fresh parse from byte 0 (including closing-report marking across appended turns).
        let extra_turns = format!(
            "{{\"type\":\"assistant\",\"timestamp\":\"2026-12-10T10:01:00Z\",\"message\":{{\"role\":\"assistant\",\"content\":[{{\"type\":\"text\",\"text\":\"first say\"}}]}}}}\n\
             {{\"type\":\"assistant\",\"timestamp\":\"2026-12-10T10:01:05Z\",\"message\":{{\"role\":\"assistant\",\"content\":[{{\"type\":\"text\",\"text\":\"final report\"}}]}}}}\n\
             not-json\n"
        );
        fs::OpenOptions::new().append(true).open(&path_a).unwrap().write_all(extra_turns.as_bytes()).unwrap();
        let (tl_inc, warn_inc) = store.timeline("claude", id_a, None).unwrap().unwrap();
        let fresh_path = proj.join("cccccccc-0000-4000-8000-000000000033.jsonl");
        fs::copy(&path_a, &fresh_path).unwrap();
        let (tl_fresh, warn_fresh) = store.timeline("claude", "cccccccc-0000-4000-8000-000000000033", None).unwrap().unwrap();
        assert_eq!(warn_inc, warn_fresh);
        assert_eq!(
            tl_inc.page(&crate::session_timeline::Request::default()),
            tl_fresh.page(&crate::session_timeline::Request::default()),
            "incremental timeline index must match fresh byte-0 parse"
        );
        assert_eq!(
            tl_inc.page(&crate::session_timeline::Request { view: crate::session_timeline::View::Text, ..Default::default() }),
            tl_fresh.page(&crate::session_timeline::Request { view: crate::session_timeline::View::Text, ..Default::default() }),
            "incremental timeline text must match fresh byte-0 parse"
        );
        let _ = fs::remove_file(&fresh_path);

        // 4. Mid-prefix rewrite + append: PrefixHash mismatch forces full re-filter from byte 0.
        let rewritten = format!("{}{}{}", initial_a.replacen("turn 0", "turn X", 1), appended, line(41));
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&path_a, &rewritten).unwrap();
        FILTERED_BYTES.with(|c| c.set(0));
        let tl_a_rewritten = store.timeline("claude", id_a, None).unwrap().unwrap().0;
        assert!(FILTERED_BYTES.with(|c| c.get()) >= initial_a.len() - 40, "prefix mismatch must re-filter entire file");
        let text = tl_a_rewritten.page(&crate::session_timeline::Request { view: crate::session_timeline::View::Text, ..Default::default() });
        assert!(text["content"].as_str().unwrap_or("").contains("turn X"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn short_ttl_walk_cache_reuses_settled_walk_and_invalidates_on_new_file() {
        let root = std::env::temp_dir().join(format!("aether-native-shortwalk-{}", uuid::Uuid::new_v4()));
        let day = root.join("2026").join("12").join("27");
        fs::create_dir_all(&day).unwrap();
        let id1 = "11111111-1111-4111-8111-111111111111";
        let id2 = "22222222-2222-4222-8222-222222222222";
        let line = "{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":[{\"type\":\"input_text\",\"text\":\"hola\"}]}}\n";
        fs::write(day.join(format!("rollout-2026-12-27T00-00-00-{id1}.jsonl")), line).unwrap();
        // Wait past SHORT_WALK_SETTLE so directory mtimes are settled.
        std::thread::sleep(SHORT_WALK_SETTLE + Duration::from_millis(60));

        WALK_SCANS.with(|c| c.set(0));
        let store1 = NativeTranscriptStore::new(vec![(NativeSource::Codex, root.clone())]);
        let listed1 = store1.list("codex", None, 50).unwrap();
        assert_eq!(listed1["sessions"].as_array().unwrap().len(), 1);
        assert_eq!(WALK_SCANS.with(|c| c.get()), 1);

        // A freshly constructed store over the same roots reuses the walk cache for both list and read.
        let store2 = NativeTranscriptStore::new(vec![(NativeSource::Codex, root.clone())]);
        let listed2 = store2.list("codex", None, 50).unwrap();
        assert_eq!(listed2["sessions"].as_array().unwrap().len(), 1);
        let read = store2.read("codex", id1, None, None, 200).unwrap();
        assert_eq!(read["state"], "available");
        assert_eq!(WALK_SCANS.with(|c| c.get()), 1, "list and read within TTL must reuse the cached walk");

        // Adding a new file updates the day directory's mtime and invalidates immediately.
        fs::write(day.join(format!("rollout-2026-12-27T00-01-00-{id2}.jsonl")), line).unwrap();
        let listed3 = store2.list("codex", None, 50).unwrap();
        assert_eq!(listed3["sessions"].as_array().unwrap().len(), 2);
        assert_eq!(WALK_SCANS.with(|c| c.get()), 2, "new file in day directory must invalidate walk cache");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn agy_direct_and_codex_recent_fast_paths_avoid_walks_and_negative_cache_eliminates_repeat_miss_scans() {
        let root = std::env::temp_dir().join(format!("aether-native-fastpath-{}", uuid::Uuid::new_v4()));
        let agy_root = root.join("agy");
        let codex_root = root.join("codex");
        let agy_id = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
        let agy_logs = agy_root.join(agy_id).join(".system_generated").join("logs");
        fs::create_dir_all(&agy_logs).unwrap();
        let agy_line = "{\"type\":\"USER_INPUT\",\"content\":\"hola\"}\n";
        fs::write(agy_logs.join("transcript.jsonl"), agy_line).unwrap();

        let codex_recent_id = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
        let codex_old_id = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
        let codex_line = "{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":[{\"type\":\"input_text\",\"text\":\"hola\"}]}}\n";
        for (y, m, d, id) in [
            ("2026", "12", "30", codex_recent_id),
            ("2026", "12", "29", "dddddddd-dddd-4ddd-8ddd-dddddddddddd"),
            ("2026", "12", "28", "eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee"),
            ("2026", "12", "01", codex_old_id),
        ] {
            let dir = codex_root.join(y).join(m).join(d);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(format!("rollout-{y}-{m}-{d}T00-00-00-{id}.jsonl")), codex_line).unwrap();
        }

        let store = NativeTranscriptStore::new(vec![
            (NativeSource::Agy, agy_root.clone()),
            (NativeSource::Codex, codex_root.clone()),
        ]);

        // 1. O(1) AGY direct open + locate triggers 0 full walks.
        WALK_SCANS.with(|c| c.set(0));
        assert_eq!(store.read("agy", agy_id, None, None, 200).unwrap()["state"], "available");
        assert_eq!(store.locate(NativeSource::Agy, agy_id).unwrap().0, agy_id);
        assert_eq!(WALK_SCANS.with(|c| c.get()), 0, "AGY direct path must bypass full walk");

        // 2. Codex newest-3-days open + locate triggers 0 full walks.
        assert_eq!(store.read("codex", codex_recent_id, None, None, 200).unwrap()["state"], "available");
        assert_eq!(store.locate(NativeSource::Codex, codex_recent_id).unwrap().0, codex_recent_id);
        assert_eq!(WALK_SCANS.with(|c| c.get()), 0, "Codex recent 3-day lookup must bypass full walk");

        // 3. Older Codex rollout (>3 days) falls back once, populates positive PATH_CACHE, and repeats with 0 walks.
        assert_eq!(store.read("codex", codex_old_id, None, None, 200).unwrap()["state"], "available");
        assert_eq!(WALK_SCANS.with(|c| c.get()), 1);
        assert_eq!(store.read("codex", codex_old_id, None, None, 200).unwrap()["state"], "available");
        assert_eq!(store.locate(NativeSource::Codex, codex_old_id).unwrap().0, codex_old_id);
        assert_eq!(WALK_SCANS.with(|c| c.get()), 1, "positive PATH_CACHE hit must skip repeat walk");

        // 4. Repeated misses hit 5s negative PATH_CACHE with 0 extra walks (even across fresh stores).
        let missing_id = "ffffffff-ffff-4fff-8fff-ffffffffffff";
        WALK_SCANS.with(|c| c.set(0));
        assert_eq!(store.read("agy", missing_id, None, None, 200).err().as_deref(), Some("session not found"));
        assert_eq!(WALK_SCANS.with(|c| c.get()), 1);
        for _ in 0..5 {
            assert_eq!(store.read("agy", missing_id, None, None, 200).err().as_deref(), Some("session not found"));
            assert_eq!(store.locate(NativeSource::Agy, missing_id).err().as_deref(), Some("session not found"));
        }
        assert_eq!(WALK_SCANS.with(|c| c.get()), 1, "negative PATH_CACHE must short-circuit repeat misses");

        // 5. Creating the missing AGY file later is found immediately via direct fast path (0 extra walks).
        let new_logs = agy_root.join(missing_id).join(".system_generated").join("logs");
        fs::create_dir_all(&new_logs).unwrap();
        fs::write(new_logs.join("transcript.jsonl"), agy_line).unwrap();
        assert_eq!(store.read("agy", missing_id, None, None, 200).unwrap()["state"], "available");
        assert_eq!(WALK_SCANS.with(|c| c.get()), 1, "direct fast path must find newly created session immediately");

        let _ = fs::remove_dir_all(&root);
    }
}
