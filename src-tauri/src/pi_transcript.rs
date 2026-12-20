//! Read-only, bounded access to persisted Pi JSONL transcripts.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{collections::{HashMap, HashSet}, fs, io::{BufRead, BufReader, Read}, path::{Path, PathBuf}, sync::{Arc, LazyLock, Mutex, Weak}, time::{SystemTime, UNIX_EPOCH}};

const MAX_FILES: usize = 4096;
const MAX_BYTES: u64 = 16 * 1024 * 1024;
const MAX_PAGE: usize = 16_384;
/// The error `read` returns for a session over `MAX_BYTES`; callers match it to report a limit.
pub const READ_LIMIT_ERROR: &str = "session exceeds read limit";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub cwd: Option<String>,
    pub parent: Option<String>,
    #[serde(rename = "parentSessionId")]
    pub parent_session_id: Option<String>,
    pub label: Option<String>,
    pub updated_ms: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Cursor { pub offset: usize, #[serde(with = "decimal_u64")] pub prefix_hash: u64 }

mod decimal_u64 {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(value: &u64, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&value.to_string())
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
        let value = String::deserialize(deserializer)?;
        value.parse().map_err(serde::de::Error::custom)
    }
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Page {
    pub content: String, pub next: Option<Cursor>, pub eof: bool, pub warnings: Vec<String>,
    /// Only on a tail page: how many sanitized characters precede it. Forward pages omit it.
    #[serde(rename = "skippedChars", default, skip_serializing_if = "Option::is_none")]
    pub skipped_chars: Option<usize>,
}

mod feed;
mod incremental;

pub struct TranscriptStore {
    roots: Vec<PathBuf>,
    feed_cache: std::sync::Mutex<incremental::Cache>,
    /// Only the agent feed's store has one (`feed_scoped`).
    feed: Option<std::sync::Mutex<feed::FeedCache>>,
    #[cfg(test)]
    parsed_records: std::sync::atomic::AtomicUsize,
}

/// Retained-source identifier guard; never accepts a filesystem path.
pub fn safe_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 160 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}
/// Shortest id suffix accepted as a reference to a session. World prints the last eight characters of an id
/// (`assistant::short_session`), so anything from six up is a plausible copy of that tag.
pub const MIN_SUFFIX: usize = 6;

/// Picks the one candidate `target` names: an exact id first, else the one whose id is
/// the target's `short_session` tag or ends with it. More than one match is an error, never a guess.
pub fn resolve_session<T>(candidates: impl IntoIterator<Item = (String, T)>, target: &str) -> Result<T, String> {
    let (mut exact, mut suffix) = (Vec::new(), Vec::new());
    for (id, value) in candidates {
        if id == target { exact.push(value); }
        else if target.len() >= MIN_SUFFIX && id.ends_with(target) { suffix.push(value); }
    }
    let (mut pool, many) = if exact.is_empty() { (suffix, "ambiguous session id") } else { (exact, "duplicate session id") };
    match pool.len() {
        0 => Err("session not found".into()),
        1 => Ok(pool.remove(0)),
        _ => Err(many.into()),
    }
}
fn hash(s: &str) -> u64 {
    s.bytes().fold(14695981039346656037u64, |h, b| (h ^ u64::from(b)).wrapping_mul(1099511628211))
}
/// Reject symbolic links and Windows reparse points before reading a known root.
pub fn regular(path: &Path) -> bool {
    fs::symlink_metadata(path).map(|m| meta_is_regular(&m)).unwrap_or(false)
}
/// Fast zero-syscall check on a `DirEntry`'s cached `FileType` (rejects symlinks and Windows symlink/junction dir flags).
pub(crate) fn entry_is_link(typ: &fs::FileType) -> bool {
    if typ.is_symlink() { return true; }
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileTypeExt;
        if typ.is_symlink_dir() || typ.is_symlink_file() { return true; }
    }
    false
}
/// Checks whether an already-fetched `Metadata` describes a plain local entry (no symlink or Windows reparse point).
pub(crate) fn meta_is_regular(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    { use std::os::windows::fs::MetadataExt; if m.file_attributes() & 0x400 != 0 { return false; } }
    !m.file_type().is_symlink()
}
pub(crate) fn modified_ms(m: &fs::Metadata) -> u64 {
    m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64)
}
/// Detect network paths, including canonical Windows UNC paths.
pub fn network(path: &Path) -> bool {
    let p = path.to_string_lossy();
    let p = p.strip_prefix("\\\\?\\").unwrap_or(&p);
    p.starts_with("\\\\") || p.starts_with("//") || p.to_ascii_lowercase().starts_with("unc\\")
}
fn header(path: &Path) -> Result<Value, String> { parse_header(&header_line(path).map_err(|e| e.to_string())?) }
/// The first line of a session file, at most 64 KiB + 1 bytes. An error here is an I/O failure (the file is held by
/// another process, it vanished): worth reading again, unlike a header that was read and is invalid.
fn header_line(path: &Path) -> std::io::Result<Vec<u8>> {
    let f = fs::File::open(path)?;
    let mut line = Vec::new();
    BufReader::new(f).take(65537).read_until(b'\n', &mut line)?;
    Ok(line)
}
fn parse_header(line: &[u8]) -> Result<Value, String> {
    if line.last() != Some(&b'\n') { return Err("incomplete or oversized header".into()); }
    let v: Value = serde_json::from_slice(line).map_err(|_| "malformed header")?;
    if v["type"] != "session" || !v["id"].as_str().is_some_and(safe_id) { return Err("invalid session header".into()); }
    Ok(v)
}

struct WalkedFile { path: PathBuf, canonical: PathBuf, len: u64, modified: Option<SystemTime> }

const PI_TIMELINE_SLOTS: usize = 16;

#[derive(Clone, PartialEq, Eq)]
struct PiTimelineVersion { canonical: PathBuf, len: u64, modified: Option<SystemTime> }

struct CachedPiTimeline {
    version: PiTimelineVersion,
    timeline: Arc<crate::session_timeline::Timeline>,
    warnings: Vec<String>,
    used: u64,
}

#[derive(Default)]
struct PiTimelineCache {
    entries: HashMap<PathBuf, CachedPiTimeline>,
    clock: u64,
}

impl PiTimelineCache {
    fn get(&mut self, version: &PiTimelineVersion) -> Option<(Arc<crate::session_timeline::Timeline>, Vec<String>)> {
        let entry = self.entries.get_mut(&version.canonical).filter(|e| e.version == *version)?;
        self.clock += 1;
        entry.used = self.clock;
        Some((entry.timeline.clone(), entry.warnings.clone()))
    }
    fn insert(&mut self, version: PiTimelineVersion, timeline: Arc<crate::session_timeline::Timeline>, warnings: Vec<String>) {
        self.entries.remove(&version.canonical);
        while self.entries.len() >= PI_TIMELINE_SLOTS {
            let Some(oldest) = self.entries.iter().min_by_key(|(_, e)| e.used).map(|(p, _)| p.clone()) else { break };
            self.entries.remove(&oldest);
        }
        self.clock += 1;
        self.entries.insert(version.canonical.clone(), CachedPiTimeline { version, timeline, warnings, used: self.clock });
    }
}

static PI_TIMELINE_CACHE: LazyLock<Mutex<PiTimelineCache>> = LazyLock::new(|| Mutex::new(PiTimelineCache::default()));
static PI_TIMELINE_IN_FLIGHT: LazyLock<Mutex<HashMap<PathBuf, Weak<Mutex<()>>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn pi_timeline_single_flight(path: &Path) -> Arc<Mutex<()>> {
    let mut map = PI_TIMELINE_IN_FLIGHT.lock().unwrap_or_else(|p| p.into_inner());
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
fn optional(v: &Value, key: &str) -> Option<String> { v[key].as_str().map(crate::assistant::redact) }
/// Normalize components without granting access outside a caller's known roots.
pub fn lexical(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for part in path.components() {
        match part { std::path::Component::CurDir => {}, std::path::Component::ParentDir => { result.pop(); }, other => result.push(other.as_os_str()) }
    }
    result
}

impl TranscriptStore {
    pub fn new(roots: Vec<PathBuf>) -> Self {
        Self { roots, feed_cache: std::sync::Mutex::new(incremental::Cache::default()), feed: None,
            #[cfg(test)] parsed_records: std::sync::atomic::AtomicUsize::new(0) }
    }
    /// The agent feed's store (odd/tasks/observer-idle-load.md S2-S3): it reuses one walk of the session tree for a
    /// few seconds (listing pages and finding a session's file, whose path is checked again before it is opened) and
    /// keeps each header while its file keeps its canonical path, length and modification time. Listings, pages,
    /// cursors and errors are the same as a plain store's. Only the feed builds one: every other caller needs each
    /// call to see the tree as it is now.
    pub fn feed_scoped(mut self) -> Self {
        self.feed = Some(std::sync::Mutex::new(feed::FeedCache::default()));
        self
    }
    /// Feed-specific entry point; the public UI reader remains independently usable.
    pub(crate) fn read_feed(&self, id: &str, cursor: Option<Cursor>, page_chars: usize) -> Result<Page, String> {
        incremental::read(self, id, cursor, page_chars)
    }
    pub fn default_roots() -> Self { Self::new(crate::pi_watcher::default_roots()) }
    fn files(&self) -> Result<Vec<PathBuf>, String> {
        Ok(self.walk_files()?.into_iter().map(|f| f.path).collect())
    }
    /// Every session file under the roots, with its canonical path, byte length, and mtime.
    /// Directories are checked with `regular` + `canonicalize` confinement; plain `.jsonl` files inside an
    /// already-confined regular directory use `DirEntry` metadata directly (zero extra `CreateFileW` syscalls on Windows)
    /// and are re-verified with `regular` + `canonicalize` before being opened.
    fn walk_files(&self) -> Result<Vec<WalkedFile>, String> {
        let mut result = Vec::new();
        let mut seen = 0usize;
        for root in &self.roots {
            if network(root) || !regular(root) { continue; }
            let base = match root.canonicalize() { Ok(p) if !network(&p) => p, _ => continue };
            let mut dirs = vec![(root.clone(), base.clone(), 0usize)];
            while let Some((dir, canonical_dir, depth)) = dirs.pop() {
                for entry in fs::read_dir(&dir).map_err(|e| e.to_string())? {
                    let entry = entry.map_err(|e| e.to_string())?;
                    seen += 1;
                    if seen > MAX_FILES { return Err("directory scan limit exceeded".into()); }
                    let typ = entry.file_type().map_err(|e| e.to_string())?;
                    if entry_is_link(&typ) { continue; }
                    if typ.is_dir() {
                        if depth >= 3 { continue; }
                        let p = entry.path();
                        if !regular(&p) { continue; }
                        let Some(canonical) = p.canonicalize().ok().filter(|x| x.starts_with(&base)) else { continue };
                        dirs.push((p, canonical, depth + 1));
                    } else if typ.is_file() {
                        let name = entry.file_name();
                        if !Path::new(&name).extension().is_some_and(|e| e == "jsonl") { continue; }
                        let Ok(meta) = entry.metadata() else { continue };
                        if !meta_is_regular(&meta) { continue; }
                        let canonical = canonical_dir.join(&name);
                        if !canonical.starts_with(&base) { continue; }
                        result.push(WalkedFile { path: dir.join(&name), canonical, len: meta.len(), modified: meta.modified().ok() });
                    }
                }
            }
        }
        Ok(result)
    }
    pub fn list(&self) -> Result<Vec<Session>, String> {
        if let Some(cache) = &self.feed {
            let walk = self.walked(cache);
            let seen = walk.as_ref().as_ref().map_err(Clone::clone)?;
            let ms = |t: SystemTime| t.duration_since(UNIX_EPOCH).ok().map_or(0, |t| t.as_millis() as u64);
            return Ok(Self::sessions(seen.iter().filter_map(|s| Some((s.path.clone(), s.head.clone()?, ms(s.stamp.modified))))));
        }
        let mut found = Vec::new();
        for file in self.walk_files()? {
            let Ok(v) = header(&file.path) else { continue };
            let updated_ms = file.modified.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |t| t.as_millis() as u64);
            found.push((file.path, Arc::new(v), updated_ms));
        }
        Ok(Self::sessions(found))
    }
    /// The one session `id` names (whole, or by its unique end) and its file. For AETHER's own use (`aether::resume`).
    pub(crate) fn locate(&self, id: &str) -> Result<(Session, PathBuf), String> {
        let mut found = Vec::new();
        for file in self.walk_files()? {
            let Ok(v) = header(&file.path) else { continue };
            let updated_ms = file.modified.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |t| t.as_millis() as u64);
            found.push((file.path, Arc::new(v), updated_ms));
        }
        let paths: Vec<PathBuf> = found.iter().map(|(path, _, _)| path.clone()).collect();
        resolve_session(Self::sessions(found).into_iter().zip(paths).map(|(s, path)| (s.id.clone(), (s, path))), id)
    }
    /// Sessions from each file's path, valid header and modification time, in walk order.
    fn sessions(found: impl IntoIterator<Item = (PathBuf, Arc<Value>, u64)>) -> Vec<Session> {
        let mut sessions = Vec::new();
        let mut paths = Vec::new();
        for (path, v, updated_ms) in found {
            let id = v["id"].as_str().unwrap().to_owned();
            paths.push((Some(lexical(&path)), id.clone()));
            sessions.push(Session { id, cwd: optional(&v, "cwd"), parent: optional(&v, "parentSession"), parent_session_id: None, label: optional(&v, "name"), updated_ms });
        }
        let ids: HashSet<_> = sessions.iter().map(|s| s.id.clone()).collect();
        for (session, (child, _)) in sessions.iter_mut().zip(paths.iter()) {
            if let Some(parent) = &session.parent {
                if ids.contains(parent) { session.parent_session_id = Some(parent.clone()); }
                else if let Some(child) = child {
                    let candidate = lexical(&child.parent().unwrap_or(Path::new("")).join(parent));
                    let matches: Vec<_> = paths.iter().filter(|(p, _)| p.as_ref().is_some_and(|p| *p == candidate)).collect();
                    if matches.len() == 1 { session.parent_session_id = Some(matches[0].1.clone()); }
                }
            }
        }
        sessions
    }
    /// Feed-scoped stores only: the last walk while it is recent (`feed::WALK_TTL`), else a new one, with each file's
    /// version and header (a kept header is reused while its file is unchanged).
    fn walked(&self, cache: &Mutex<feed::FeedCache>) -> feed::Walked {
        if let Some(recent) = feed::lock(cache).recent_walk() { return recent; }
        let walk = Arc::new(self.walk_files().map(|files| files.into_iter().filter_map(|file| {
            let modified = file.modified?;
            let stamp = feed::Stamp { canonical: file.canonical, len: file.len, modified };
            let head = feed::head_of(cache, &file.path, &stamp);
            Some(feed::Seen { path: file.path, stamp, head })
        }).collect()));
        feed::lock(cache).keep_walk(walk.clone());
        walk
    }
    /// Feed-scoped stores only: the canonical path of the one file a recent walk names `id` (exactly, as the feed's
    /// reader matches it), when that file still passes the walk's checks and still carries that id right now. `None`
    /// leaves the decision to the full lookup: a plain store, no or several matches, a walk error or a moved file.
    fn walked_path(&self, id: &str) -> Option<PathBuf> {
        let cache = self.feed.as_ref()?;
        let walk = self.walked(cache);
        let seen = walk.as_ref().as_ref().ok()?;
        let mut named = seen.iter().filter(|s| s.head.as_ref().is_some_and(|v| v["id"].as_str() == Some(id)));
        let (Some(found), None) = (named.next(), named.next()) else { return None };
        let canonical = feed::still_confined(&self.roots, &found.path).filter(|c| *c == found.stamp.canonical)?;
        let now = feed::Stamp::now(&found.path, canonical.clone())?;
        let head = if now == found.stamp { found.head.clone() } else { feed::head_of(cache, &found.path, &now) };
        head.is_some_and(|v| v["id"].as_str() == Some(id)).then_some(canonical)
    }
    pub fn read(&self, id: &str, cursor: Option<Cursor>, page_chars: usize) -> Result<Page, String> {
        if !safe_id(id) || page_chars == 0 || page_chars > MAX_PAGE { return Err("invalid session id or page size".into()); }
        let (text, warnings) = self.sanitized(id)?;
        let offset = cursor.as_ref().map_or(0, |c| c.offset);
        if offset > text.len() || !text.is_char_boundary(offset) || cursor.as_ref().is_some_and(|c| hash(&text[..offset]) != c.prefix_hash) { return Err("invalid or stale cursor".into()); }
        let end = text[offset..].char_indices().nth(page_chars).map_or(text.len(), |(i, _)| offset + i);
        let eof = end == text.len();
        Ok(Page { content: text[offset..end].to_owned(), next: (!eof).then(|| Cursor { offset: end, prefix_hash: hash(&text[..end]) }), eof, warnings, skipped_chars: None })
    }
    /// The last `page_chars` of the sanitized stream: the most recent activity of a long session.
    /// It starts at a record boundary unless the final record alone is longer than the page.
    pub fn read_tail(&self, id: &str, page_chars: usize) -> Result<Page, String> {
        if !safe_id(id) || page_chars == 0 || page_chars > MAX_PAGE { return Err("invalid session id or page size".into()); }
        let (text, warnings) = self.sanitized(id)?;
        let mut start = text.char_indices().rev().nth(page_chars.saturating_sub(1)).map_or(0, |(i, _)| i);
        if start > 0 && text.as_bytes()[start - 1] != b'\n' {
            if let Some(i) = text[start..text.len().saturating_sub(1)].find('\n') { start += i + 1; }
        }
        Ok(Page { content: text[start..].to_owned(), next: None, eof: true, warnings, skipped_chars: Some(text[..start].chars().count()) })
    }
    /// The session as a navigable timeline (`session_timeline`), built from the same sanitized records `read` pages.
    /// The folder comes from the session header: Pi records do not repeat it.
    pub fn timeline(&self, id: &str) -> Result<(Arc<crate::session_timeline::Timeline>, Vec<String>), String> {
        if !safe_id(id) { return Err("invalid session id or page size".into()); }
        let (path, canonical) = self.resolve_confined(id)?;
        let file = fs::File::open(&path).map_err(|e| e.to_string())?;
        let meta = file.metadata().map_err(|e| e.to_string())?;
        if meta.len() > MAX_BYTES { return Err(READ_LIMIT_ERROR.into()); }
        let version = PiTimelineVersion { canonical: canonical.clone(), len: meta.len(), modified: meta.modified().ok() };
        if version.modified.is_some() {
            let mut cache = PI_TIMELINE_CACHE.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(hit) = cache.get(&version) { return Ok(hit); }
        }
        let path_lock = pi_timeline_single_flight(&canonical);
        let _flight_guard = path_lock.lock().unwrap_or_else(|p| p.into_inner());
        if version.modified.is_some() {
            let mut cache = PI_TIMELINE_CACHE.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(hit) = cache.get(&version) { return Ok(hit); }
        }
        let (text, warnings, cwd) = self.sanitized_open_file(&file)?;
        let timeline = Arc::new(crate::session_timeline::Timeline::parse(crate::session_timeline::Format::Pi, &text, cwd.as_deref()));
        let unchanged = version.modified.is_some()
            && file.metadata().ok().map(|m| (m.len(), m.modified().ok())) == Some((version.len, version.modified));
        if unchanged {
            PI_TIMELINE_CACHE.lock().unwrap_or_else(|p| p.into_inner()).insert(version, timeline.clone(), warnings.clone());
        }
        Ok((timeline, warnings))
    }
    /// The one session file `id` names (the full id or the short tag World prints), with its confined canonical path.
    fn resolve_confined(&self, id: &str) -> Result<(PathBuf, PathBuf), String> {
        let headers = self.walk_files()?.into_iter().filter_map(|file| {
            let id = header(&file.path).ok()?["id"].as_str()?.to_owned();
            Some((id, file.path))
        });
        let path = resolve_session(headers, id)?;
        let canonical = feed::still_confined(&self.roots, &path).ok_or_else(|| "session not found".to_owned())?;
        Ok((path, canonical))
    }
    fn resolve(&self, id: &str) -> Result<PathBuf, String> {
        Ok(self.resolve_confined(id)?.0)
    }
    /// The whole session as sanitized JSONL, one filtered record per line.
    fn sanitized(&self, id: &str) -> Result<(String, Vec<String>), String> {
        let path = self.resolve(id)?;
        self.sanitized_file(&path)
    }
    fn sanitized_file(&self, path: &Path) -> Result<(String, Vec<String>), String> {
        let file = fs::File::open(path).map_err(|e| e.to_string())?;
        if file.metadata().map_err(|e| e.to_string())?.len() > MAX_BYTES { return Err(READ_LIMIT_ERROR.into()); }
        let (text, warnings, _) = self.sanitized_open_file(&file)?;
        Ok((text, warnings))
    }
    fn sanitized_open_file(&self, file: &fs::File) -> Result<(String, Vec<String>, Option<String>), String> {
        let mut reader = BufReader::new(file.take(MAX_BYTES + 1));
        let mut line = Vec::new();
        let mut text = String::new();
        let mut warnings = Vec::new();
        let mut sensitive_calls = HashSet::new();
        let mut cwd = None;
        let mut first = true;
        loop {
            line.clear();
            if reader.read_until(b'\n', &mut line).map_err(|e| e.to_string())? == 0 { break; }
            if line.last() != Some(&b'\n') { warnings.push("incomplete final record".into()); break; }
            #[cfg(test)]
            self.parsed_records.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let v: Value = serde_json::from_slice(&line).map_err(|_| "malformed JSONL record")?;
            if first {
                first = false;
                if line.len() <= 65537 && v["type"] == "session" && v["id"].as_str().is_some_and(safe_id) {
                    cwd = v["cwd"].as_str().map(str::to_owned);
                }
            }
            if v["type"] == "session" { continue; }
            let msg = &v["message"];
            let mut item = Map::new();
            for key in ["type", "id", "parentId"] { if let Some(x) = v.get(key) { item.insert(key.into(), sanitize(x)); } }
            if msg.is_object() {
                if msg["role"] == "toolResult" && msg["toolCallId"].as_str().is_some_and(|id| sensitive_calls.contains(id)) {
                    item.insert("message".into(), Value::String("[sensitive tool result withheld]".into()));
                } else {
                    if let Some(blocks) = msg["content"].as_array() {
                        for b in blocks {
                            if b["type"] == "toolCall" && sensitive_value(&b["arguments"]) {
                                if let Some(id) = b["id"].as_str() { sensitive_calls.insert(id.to_owned()); }
                            }
                        }
                    }
                    item.insert("message".into(), sanitize_message(msg));
                }
            } else if v["type"] == "custom" || v["type"] == "custom_message" {
                for key in ["customType", "content", "display", "details"] { if let Some(x) = v.get(key) { item.insert(key.into(), if key == "content" { sanitize_content(x) } else { sanitize(x) }); } }
            } else if v["type"] == "compaction" || v["type"] == "branch_summary" {
                for key in ["summary", "firstKeptEntryId", "fromId", "details", "tokensBefore", "timestamp"] {
                    if let Some(x) = v.get(key) { item.insert(key.into(), sanitize(x)); }
                }
            }
            text.push_str(&Value::Object(item).to_string());
            text.push('\n');
        }
        Ok((text, warnings, cwd))
    }
}
/// Best-effort sensitive tool-argument heuristic, not an access-control check.
pub fn sensitive(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() < 4 { return false; }
    const PATTERNS: [&[u8]; 6] = [b".env", b"credentials", b"id_rsa", b"private_key", b".npmrc", b".netrc"];
    PATTERNS.iter().any(|p| bytes.len() >= p.len() && bytes.windows(p.len()).any(|w| w.eq_ignore_ascii_case(p)))
}
/// Zero-allocation equivalent of `sensitive(&v.to_string())` for parsed JSON values.
pub(crate) fn sensitive_value(v: &Value) -> bool {
    match v {
        Value::String(s) => sensitive(s),
        Value::Array(items) => items.iter().any(sensitive_value),
        Value::Object(map) => map.iter().any(|(k, val)| sensitive(k) || sensitive_value(val)),
        _ => false,
    }
}
fn is_stripped_message_key(k: &str) -> bool {
    k.eq_ignore_ascii_case("signature")
        || k.eq_ignore_ascii_case("thinkingsignature")
        || k.eq_ignore_ascii_case("provider")
        || k.eq_ignore_ascii_case("model")
        || k.eq_ignore_ascii_case("usage")
        || k.eq_ignore_ascii_case("headers")
        || k.eq_ignore_ascii_case("authorization")
        || k.eq_ignore_ascii_case("api_key")
        || k.eq_ignore_ascii_case("token")
}
pub(crate) fn is_stripped_content_key(k: &str) -> bool {
    k.eq_ignore_ascii_case("signature") || k.eq_ignore_ascii_case("thinkingsignature")
}
// Message transport fields and content-block replay metadata are not tool payloads.
fn sanitize_message(v: &Value) -> Value {
    let Some(m) = v.as_object() else { return sanitize(v); };
    // The harness prompt dump is one ~129 KB line; keep the record and its role, drop the body.
    if let Some(role @ ("system" | "developer")) = m.get("role").and_then(Value::as_str) {
        return serde_json::json!({"role": role, "content": "[system prompt omitted]"});
    }
    Value::Object(m.iter().filter(|(k, _)| !is_stripped_message_key(k))
        .map(|(k, v)| (k.clone(), if k == "content" { sanitize_content(v) } else { sanitize_field(k, v) })).collect())
}
/// Filter parsed content blocks; tool payload containers remain ordinary data.
pub fn sanitize_content(v: &Value) -> Value {
    let Some(blocks) = v.as_array() else { return sanitize(v); };
    Value::Array(blocks.iter().map(|block| {
        let Some(m) = block.as_object() else { return sanitize(block); };
        if m.get("type").and_then(Value::as_str) == Some("image") { return Value::String("[image omitted]".into()); }
        Value::Object(m.iter().filter(|(k, _)| !is_stripped_content_key(k))
            .map(|(k, v)| (k.clone(), sanitize_field(k, v))).collect())
    }).collect())
}
// Ask the shared filter whether this key masks a value, without filtering serialized JSON.
pub fn sanitize_field(key: &str, value: &Value) -> Value {
    if crate::assistant::field_key_is_sensitive(key) {
        mask_text_leaves(value)
    } else {
        sanitize(value)
    }
}
fn mask_text_leaves(value: &Value) -> Value {
    match value {
        Value::String(_) => Value::String("[redacted]".into()),
        Value::Array(items) => Value::Array(items.iter().map(mask_text_leaves).collect()),
        Value::Object(fields) => Value::Object(fields.iter().map(|(key, value)| (key.clone(), mask_text_leaves(value))).collect()),
        _ => value.clone(),
    }
}
/// Filter parsed values before serialization, preserving containers and scalars.
pub fn sanitize(v: &Value) -> Value {
    match v {
        Value::Array(a) => Value::Array(a.iter().map(sanitize).collect()),
        Value::Object(m) => Value::Object(m.iter().map(|(k, v)| (k.clone(), sanitize_field(k, v))).collect()),
        Value::String(s) => Value::String(crate::assistant::redact(s)),
        _ => v.clone(),
    }
}
#[cfg(test)]
mod tests;
#[cfg(test)]
mod incremental_tests;
