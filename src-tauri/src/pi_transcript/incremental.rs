//! Feed-only checkpoints. Prefix bytes are rehashed on resume, never trusted by mtime.
//! This saves repeated JSON parsing/redaction, not O(prefix) validation I/O. No raw text is cached.
use super::*;
use std::{collections::VecDeque, io::{Seek, SeekFrom}};

const HASH_START: u64 = 14695981039346656037;
const CACHE_ENTRIES: usize = 8;
const CACHE_BYTES: usize = 16 * 1024 * 1024;
fn extend_hash(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |h, b| (h ^ u64::from(*b)).wrapping_mul(1099511628211))
}

#[derive(Clone)]
struct Checkpoint {
    path: PathBuf,
    raw_offset: u64,
    raw_hash: u64,
    offset: usize,
    prefix_hash: u64,
    // Only sanitized output from the current record; the raw record is discarded immediately.
    pending: String,
    consumed: usize,
    // Hashes, not raw tool identifiers. A collision only withholds an extra result.
    sensitive_calls: HashSet<u64>,
}
impl Checkpoint {
    fn new(path: PathBuf) -> Self {
        Self { path, raw_offset: 0, raw_hash: HASH_START, offset: 0, prefix_hash: HASH_START,
            pending: String::new(), consumed: 0, sensitive_calls: HashSet::new() }
    }
    fn bytes(&self) -> usize {
        self.pending.capacity().saturating_add(self.sensitive_calls.capacity().saturating_mul(16))
            .saturating_add(self.path.as_os_str().len().saturating_mul(2)).saturating_add(256)
    }
    fn advance(&mut self, bytes: usize) {
        self.prefix_hash = extend_hash(self.prefix_hash, &self.pending.as_bytes()[self.consumed..self.consumed + bytes]);
        self.offset += bytes;
        self.consumed += bytes;
    }
}
#[derive(Default)]
pub(super) struct Cache { entries: VecDeque<(String, Checkpoint)> }
impl Cache {
    fn get(&mut self, id: &str, cursor: &Cursor) -> Option<Checkpoint> {
        let index = self.entries.iter().position(|(session, c)| session == id
            && c.offset == cursor.offset && c.prefix_hash == cursor.prefix_hash)?;
        let entry = self.entries.remove(index)?;
        let state = entry.1.clone();
        self.entries.push_back(entry);
        Some(state)
    }
    fn put(&mut self, id: &str, state: Checkpoint) {
        let size = state.bytes().saturating_add(id.len());
        if size > CACHE_BYTES { return; } // Cold reconstruction preserves semantics after eviction.
        self.entries.retain(|(session, c)| session != id || c.offset != state.offset);
        while self.entries.len() >= CACHE_ENTRIES
            || self.entries.iter().map(|(id, c)| c.bytes() + id.len()).sum::<usize>() + size > CACHE_BYTES {
            self.entries.pop_front();
        }
        self.entries.push_back((id.to_owned(), state));
    }
}

fn validate_prefix(file: &mut fs::File, state: &Checkpoint) -> Result<(), String> {
    file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let mut remaining = state.raw_offset;
    let mut value = HASH_START;
    let mut buffer = [0u8; 65536];
    while remaining > 0 {
        let length = remaining.min(buffer.len() as u64) as usize;
        let count = file.read(&mut buffer[..length]).map_err(|e| e.to_string())?;
        if count == 0 { return Err("invalid or stale cursor".into()); }
        value = extend_hash(value, &buffer[..count]);
        remaining -= count as u64;
    }
    if value != state.raw_hash { return Err("invalid or stale cursor".into()); }
    Ok(())
}

// Same filtering contract as the public reader, using hashed sensitive ids in ephemeral state.
fn filtered_record(v: &Value, sensitive_calls: &mut HashSet<u64>) -> Option<String> {
    if v["type"] == "session" { return None; }
    let msg = &v["message"];
    let mut item = Map::new();
    for key in ["type", "id", "parentId"] {
        if let Some(x) = v.get(key) { item.insert(key.into(), sanitize(x)); }
    }
    if msg.is_object() {
        if msg["role"] == "toolResult" && msg["toolCallId"].as_str().is_some_and(|id| sensitive_calls.contains(&hash(id))) {
            item.insert("message".into(), Value::String("[sensitive tool result withheld]".into()));
        } else {
            for block in msg["content"].as_array().into_iter().flatten() {
                if block["type"] == "toolCall" && sensitive(&block["arguments"].to_string()) {
                    if let Some(id) = block["id"].as_str() { sensitive_calls.insert(hash(id)); }
                }
            }
            item.insert("message".into(), sanitize_message(msg));
        }
    } else if v["type"] == "custom" || v["type"] == "custom_message" {
        for key in ["customType", "content", "display", "details"] {
            if let Some(x) = v.get(key) { item.insert(key.into(), if key == "content" { sanitize_content(x) } else { sanitize(x) }); }
        }
    } else if v["type"] == "compaction" || v["type"] == "branch_summary" {
        for key in ["summary", "firstKeptEntryId", "fromId", "details", "tokensBefore", "timestamp"] {
            if let Some(x) = v.get(key) { item.insert(key.into(), sanitize(x)); }
        }
    }
    Some(format!("{}\n", Value::Object(item)))
}

// At most the file's bounded snapshot is read; incomplete tails are retried after a later append.
fn fill(store: &TranscriptStore, reader: &mut BufReader<fs::File>, size: u64,
        state: &mut Checkpoint, warnings: &mut Vec<String>) -> Result<bool, String> {
    if state.consumed < state.pending.len() { return Ok(true); }
    state.pending.clear();
    state.consumed = 0;
    while state.raw_offset < size {
        let mut line = Vec::new();
        let count = (&mut *reader).take(size - state.raw_offset).read_until(b'\n', &mut line).map_err(|e| e.to_string())?;
        if count == 0 { break; }
        if line.last() != Some(&b'\n') { warnings.push("incomplete final record".into()); return Ok(false); }
        #[cfg(test)]
        store.parsed_records.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        #[cfg(not(test))]
        let _ = store;
        let value: Value = serde_json::from_slice(&line).map_err(|_| "malformed JSONL record")?;
        state.raw_offset += count as u64;
        state.raw_hash = extend_hash(state.raw_hash, &line);
        if let Some(text) = filtered_record(&value, &mut state.sensitive_calls) {
            state.pending = text;
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn read(store: &TranscriptStore, id: &str, cursor: Option<Cursor>, page_chars: usize) -> Result<Page, String> {
    if !safe_id(id) || page_chars == 0 || page_chars > MAX_PAGE { return Err("invalid session id or page size".into()); }
    // Re-resolve the source every call: cache entries grant no path or duplicate-id authority. A feed-scoped store
    // resolves through its recent walk and checks that path again (`walked_path`); anything else walks the tree.
    let mut found = store.walked_path(id);
    if found.is_none() {
        for path in store.files()? {
            if header(&path).ok().and_then(|v| v["id"].as_str().map(str::to_owned)).as_deref() == Some(id) {
                if found.is_some() { return Err("duplicate session id".into()); }
                found = Some(path.canonicalize().map_err(|e| e.to_string())?);
            }
        }
    }
    let path = found.ok_or("session not found")?;
    let mut file = fs::File::open(&path).map_err(|e| e.to_string())?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    if size > MAX_BYTES { return Err(READ_LIMIT_ERROR.into()); }
    let cached = if let Some(cursor) = &cursor {
        store.feed_cache.lock().map_err(|_| "feed checkpoint unavailable")?.get(id, cursor)
    } else { None };
    let mut state = match cached {
        Some(state) => {
            if state.path != path || state.raw_offset > size { return Err("invalid or stale cursor".into()); }
            validate_prefix(&mut file, &state)?;
            state
        }
        None => Checkpoint::new(path),
    };
    file.seek(SeekFrom::Start(state.raw_offset)).map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(file);
    let mut warnings = Vec::new();
    // Reconstruct only up to the requested filtered byte offset on cold/evicted cursors.
    if let Some(cursor) = &cursor {
        while state.offset < cursor.offset {
            if !fill(store, &mut reader, size, &mut state, &mut warnings)? { return Err("invalid or stale cursor".into()); }
            let bytes = (cursor.offset - state.offset).min(state.pending.len() - state.consumed);
            if !state.pending.is_char_boundary(state.consumed + bytes) { return Err("invalid or stale cursor".into()); }
            state.advance(bytes);
        }
        if state.offset != cursor.offset || state.prefix_hash != cursor.prefix_hash { return Err("invalid or stale cursor".into()); }
    }
    let mut content = String::new();
    let mut remaining = page_chars;
    while remaining > 0 && fill(store, &mut reader, size, &mut state, &mut warnings)? {
        let tail = &state.pending[state.consumed..];
        let bytes = tail.char_indices().nth(remaining).map_or(tail.len(), |(i, _)| i);
        let chunk = &tail[..bytes];
        remaining -= chunk.chars().count();
        content.push_str(chunk);
        state.advance(bytes);
    }
    // One bounded record of lookahead distinguishes EOF from a page ending exactly at a record.
    let eof = !fill(store, &mut reader, size, &mut state, &mut warnings)?;
    let next = (!eof).then(|| Cursor { offset: state.offset, prefix_hash: state.prefix_hash });
    if next.is_some() {
        store.feed_cache.lock().map_err(|_| "feed checkpoint unavailable")?.put(id, state);
    }
    warnings.dedup();
    Ok(Page { content, next, eof, warnings, skipped_chars: None })
}
