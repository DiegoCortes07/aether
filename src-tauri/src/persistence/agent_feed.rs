//! Per-stream resume cursor for the agent feed, on Memory's shared connection.
//! Stores a position only (line index + opaque reader cursor), never page text.
use super::agent_digest::{source_code, valid_identity};
use super::Memory;
use crate::agent_digest::extract::Source;
use rusqlite::{params, OptionalExtension};

pub const INVALID_CURSOR: &str = "Invalid agent feed cursor";
const UNAVAILABLE: &str = "Agent feed cursor unavailable";
/// Upper bound for the opaque reader cursor, as serialized JSON.
pub const READER_CURSOR_CHARS: usize = 2048;

/// Resume position of one (source, session, actor) stream.
/// `next_line` is the 0-based filtered-line index that the cursor's first line will have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeedCursor {
    pub next_line: u64,
    /// The reader's opaque cursor, serialized JSON object.
    pub reader_cursor: String,
    pub updated_at: u64,
}

/// Only supported feed sources are persistable; identity follows the evidence store rules.
fn key(source: Source, session_id: &str, actor_id: Option<&str>) -> Result<(i64, String), String> {
    let code = match source { Source::Claude | Source::Codex | Source::Pi | Source::OpenCode | Source::Agy => source_code(source), _ => None };
    let code = code.ok_or(INVALID_CURSOR)?;
    if !valid_identity(session_id) || actor_id.is_some_and(|id| !valid_identity(id))
        || (source == Source::Agy && actor_id.is_some()) {
        return Err(INVALID_CURSOR.into());
    }
    Ok((code, actor_id.unwrap_or("").to_owned()))
}

/// The reader's own cursor keys (native_transcript.rs `ReadCursor`). Anything else could carry
/// text from a non-native reader into the database, so unknown keys are refused outright.
const NATIVE_CURSOR_KEYS: [&str; 6] = ["source", "kind", "session_id", "actor_id", "offset", "prefix_hash"];

/// An object of the native cursor keys only, bounded in size. Test builds additionally accept the
/// feed fakes' `{"page": n}` shape; production builds compile without that allowance.
fn reader_cursor_ok(source: Source, session_id: &str, raw: &str) -> bool {
    if source == Source::OpenCode {
        // A provider token may contain 4096 characters; all remaining fields are typed and bounded.
        if raw.chars().count() > 8192 { return false; }
        return serde_json::from_str(raw).is_ok_and(|v| crate::opencode_transcript::valid_read_cursor(session_id, &v));
    }
    if raw.chars().count() > READER_CURSOR_CHARS { return false; }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else { return false };
    let Some(object) = value.as_object() else { return false };
    // An empty object has no native key at all: `all` would accept it vacuously.
    if object.is_empty() { return false; }
    if source == Source::Agy {
        return object.keys().all(|key| NATIVE_CURSOR_KEYS.contains(&key.as_str()))
            && value["source"] == "agy" && value["kind"] == "read"
            && value["session_id"].as_str() == Some(session_id)
            && object.get("actor_id").is_some_and(serde_json::Value::is_null)
            && value["offset"].as_u64().is_some()
            && value["prefix_hash"].as_str().is_some_and(|hash|
                hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit()));
    }
    object.iter().all(|(key, value)| {
        if NATIVE_CURSOR_KEYS.contains(&key.as_str()) { return true; }
        cfg!(test) && key == "page" && value.as_u64().is_some()
    })
}

impl Memory {
    /// `Ok(None)` when the stream has no stored cursor. Invalid identity is a fixed error.
    pub fn agent_feed_cursor_get(&self, source: Source, session_id: &str, actor_id: Option<&str>) -> Result<Option<FeedCursor>, String> {
        let (code, actor) = key(source, session_id, actor_id)?;
        let conn = self.conn.lock().map_err(|_| UNAVAILABLE.to_owned())?;
        let row = conn.query_row(
            "SELECT next_line,reader_cursor,updated_at FROM agent_feed_cursor WHERE source=?1 AND session_id=?2 AND actor_id=?3",
            params![code, session_id, actor],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)),
        ).optional().map_err(|_| UNAVAILABLE.to_owned())?;
        match row {
            None => Ok(None),
            Some((line, reader_cursor, at)) => Ok(Some(FeedCursor {
                next_line: u64::try_from(line).map_err(|_| UNAVAILABLE.to_owned())?,
                reader_cursor,
                updated_at: u64::try_from(at).map_err(|_| UNAVAILABLE.to_owned())?,
            })),
        }
    }

    /// Validates source, identity, line index, timestamp and cursor shape before any write; the
    /// whole record replaces the previous cursor of the stream. Errors are fixed, never echoed.
    pub fn agent_feed_cursor_set(&self, source: Source, session_id: &str, actor_id: Option<&str>, cursor: &FeedCursor) -> Result<(), String> {
        let (code, actor) = key(source, session_id, actor_id)?;
        let line = i64::try_from(cursor.next_line).map_err(|_| INVALID_CURSOR.to_owned())?;
        let at = i64::try_from(cursor.updated_at).ok().filter(|n| *n > 0).ok_or(INVALID_CURSOR)?;
        if !reader_cursor_ok(source, session_id, &cursor.reader_cursor) { return Err(INVALID_CURSOR.into()); }
        let mut conn = self.conn.lock().map_err(|_| UNAVAILABLE.to_owned())?;
        let tx = conn.transaction().map_err(|_| UNAVAILABLE.to_owned())?;
        tx.execute(
            "INSERT OR REPLACE INTO agent_feed_cursor (source,session_id,actor_id,next_line,reader_cursor,updated_at) VALUES (?1,?2,?3,?4,?5,?6)",
            params![code, session_id, actor, line, cursor.reader_cursor, at],
        ).map_err(|_| UNAVAILABLE.to_owned())?;
        tx.commit().map_err(|_| UNAVAILABLE.to_owned())
    }
}
