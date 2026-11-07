//! OpenCode feed adapter over the existing filtered, fixed-GET retained reader.
use super::{PageReader, UNSUPPORTED_SOURCE};
use super::schedule::{SessionLister, Source};
use crate::opencode_transcript::OpenCodeTranscriptStore;
use serde_json::Value;
use std::sync::Arc;

#[derive(Clone)]
pub struct OpenCodeSource { store: Arc<OpenCodeTranscriptStore> }
impl OpenCodeSource {
    pub fn new(store: Arc<OpenCodeTranscriptStore>) -> Self { Self { store } }
}
impl PageReader for OpenCodeSource {
    fn read(&self, session: &str, actor: Option<&str>, cursor: Option<Value>, chars: usize) -> Result<Value, String> {
        if actor.is_some() { return Err("OpenCode children are independent sessions".into()); }
        self.store.read(session, cursor, chars)
    }
}
impl SessionLister for OpenCodeSource {
    fn list(&self, source: Source, cursor: Option<Value>, limit: usize) -> Result<Value, String> {
        if source != Source::OpenCode { return Err(UNSUPPORTED_SOURCE.into()); }
        self.store.list(cursor, limit)
    }
}
#[cfg(test)]
mod tests;
