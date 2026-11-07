//! Pi (Gentle Shell) as a feed source: a read adapter over `pi_transcript::TranscriptStore`, which
//! filters and masks through bounded incremental feed checkpoints. Pi children are sessions of their own, so a stream never has an actor.
use super::schedule::{SessionLister, Source};
use super::{misaligned_prefix, PageReader, UNSUPPORTED_SOURCE};
use crate::pi_transcript::{Cursor, Page, TranscriptStore, READ_LIMIT_ERROR};
use serde_json::{json, Value};
use std::sync::Arc;

/// Fixed text for a stream with an actor: Pi children are sessions of their own, never actors.
pub const ACTOR_REFUSED: &str = "Agent feed Pi sessions have no actors";
const INVALID_READ_CURSOR: &str = "invalid read cursor";
const INVALID_LIST_CURSOR: &str = "invalid list cursor";
const INVALID_LIST_LIMIT: &str = "invalid list limit";

#[derive(Clone)]
pub struct PiSource { store: Arc<TranscriptStore> }
impl PiSource {
    pub fn new(store: Arc<TranscriptStore>) -> Self { Self { store } }
    pub fn default_roots() -> Self { Self::new(Arc::new(TranscriptStore::default_roots())) }
}

/// The feed persists only cursors made of the native key set, so Pi's `{offset, prefix_hash}` is
/// carried inside the same envelope and bound to its session.
fn encode(session_id: &str, cursor: &Cursor) -> Value {
    json!({"source":"pi","kind":"read","session_id":session_id,"actor_id":null,
        "offset":cursor.offset,"prefix_hash":cursor.prefix_hash.to_string()})
}
fn decode(session_id: &str, raw: &Value) -> Result<Cursor, String> {
    let bad = || INVALID_READ_CURSOR.to_owned();
    if raw["source"] != "pi" || raw["kind"] != "read" || raw["session_id"] != session_id
        || !(raw["actor_id"].is_null()) { return Err(bad()); }
    let offset = usize::try_from(raw["offset"].as_u64().ok_or_else(bad)?).map_err(|_| bad())?;
    let prefix_hash = raw["prefix_hash"].as_str().and_then(|s| s.parse().ok()).ok_or_else(bad)?;
    Ok(Cursor { offset, prefix_hash })
}

fn page_json(session_id: &str, page: Page) -> Value {
    let state = if page.content.is_empty() { "empty" } else { "available" };
    let next = page.next.as_ref().map_or(Value::Null, |c| encode(session_id, c));
    json!({"source":"pi","sessionId":session_id,"state":state,"content":page.content,"next":next,
        "eof":page.eof,"warnings":page.warnings})
}
/// A session over the store's read limit is reported, never read: coverage must say `Limited`.
fn limited_page(session_id: &str) -> Value {
    json!({"source":"pi","sessionId":session_id,"state":"limited","content":"","next":null,"eof":false,
        "warnings":["sin datos: Pi session is over the 16 MiB read limit; it is not fed"]})
}

impl PageReader for PiSource {
    fn read(&self, session_id: &str, actor_id: Option<&str>, cursor: Option<Value>, page_chars: usize) -> Result<Value, String> {
        if actor_id.is_some() { return Err(ACTOR_REFUSED.into()); }
        let cursor = cursor.map(|raw| decode(session_id, &raw)).transpose()?;
        let page = match self.store.read_feed(session_id, cursor.clone(), page_chars) {
            Ok(page) => page_json(session_id, page),
            Err(error) if error == READ_LIMIT_ERROR => return Ok(limited_page(session_id)),
            Err(error) => return Err(error),
        };
        let Some(aligned) = misaligned_prefix(&page) else { return Ok(page) };
        // Same realignment as the native reader: pages are cut at character offsets, so re-read with
        // the line-aligned length to get a `next` cursor that sits on a line boundary. Any doubt keeps
        // the original page, which `feed_once` already handles.
        match self.store.read_feed(session_id, cursor, aligned.chars).map(|again| page_json(session_id, again)) {
            Ok(again) if again["state"] == "available" && again["eof"] == false && again["next"].is_object()
                && again["content"].as_str() == Some(aligned.text) => Ok(again),
            _ => Ok(page),
        }
    }
}

impl SessionLister for PiSource {
    /// `TranscriptStore::list` has no pagination, so the whole list is ordered (newest first, then id)
    /// and sliced here; the `next` cursor is an offset into that stable order.
    fn list(&self, source: Source, cursor: Option<Value>, limit: usize) -> Result<Value, String> {
        if source != Source::Pi { return Err(UNSUPPORTED_SOURCE.into()); }
        if !(1..=50).contains(&limit) { return Err(INVALID_LIST_LIMIT.into()); }
        let skip = match cursor {
            None => 0,
            Some(raw) => {
                if raw["source"] != "pi" || raw["kind"] != "list" { return Err(INVALID_LIST_CURSOR.into()); }
                usize::try_from(raw["skip"].as_u64().ok_or(INVALID_LIST_CURSOR)?).map_err(|_| INVALID_LIST_CURSOR.to_owned())?
            }
        };
        let mut sessions = self.store.list()?;
        sessions.sort_by(|a, b| b.updated_ms.cmp(&a.updated_ms).then_with(|| a.id.cmp(&b.id)));
        if skip > sessions.len() { return Err(INVALID_LIST_CURSOR.into()); }
        let end = skip.saturating_add(limit).min(sessions.len());
        let rows: Vec<Value> = sessions[skip..end].iter()
            .map(|s| json!({"source":"pi","id":s.id,"updatedMs":s.updated_ms})).collect();
        let next = (end < sessions.len()).then(|| json!({"source":"pi","kind":"list","skip":end}));
        let state = if sessions.is_empty() { "empty" } else { "available" };
        Ok(json!({"source":"pi","state":state,"sessions":rows,"next":next,"warnings":[]}))
    }
}

#[cfg(test)]
mod tests;
