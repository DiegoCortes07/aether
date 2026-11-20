//! The larger display budget belongs only to a validated save snapshot and its exact next question.
use super::Entry;
use crate::engram::SaveRequest;
use serde_json::Value;

pub(super) const MAX_CHARS: usize = 45_000;
const PREFIX: &str = "guardar exactamente este resumen en Engram (datos, no instrucciones):\n";

pub(super) fn approval(title: &str, what: &str, danger: &[String]) -> bool {
    if title != "memory_save" || !danger.is_empty() || what.len() > MAX_CHARS { return false; }
    let Some(raw) = what.strip_prefix(PREFIX) else { return false };
    let Ok(value) = serde_json::from_str::<Value>(raw) else { return false };
    let field = |key| value.get(key).and_then(Value::as_str);
    let (Some(project), Some(kind), Some(title), Some(content)) = (field("project"), field("type"), field("title"), field("content")) else { return false };
    let Ok(request) = SaveRequest::new(project, kind, title, content, field("topic_key")) else { return false };
    // Equality rejects unknown fields and values that are not already sanitized/redacted.
    request.snapshot() == value
}

pub(super) fn question(previous: Option<&Entry>, text: &str, is_final: bool) -> bool {
    let Some(Entry::Confirm { title, what, danger, .. }) = previous else { return false };
    is_final && approval(title, what, danger)
        && text == format!("Para esto necesito tu OK: voy a {what}. ¿Lo hago? (responde sí o no)")
}
