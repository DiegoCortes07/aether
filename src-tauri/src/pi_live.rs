//! Untrusted, transient observations; parsing grants no authority to execute actions.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind { Session, Message, Tool }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Phase { Start, Update, End, Shutdown }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Frame {
    pub schema: String,
    pub observer_id: String,
    pub session_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_session_id: Option<String>,
    pub cwd: String,
    pub stream_id: String,
    pub sequence: u64,
    pub kind: Kind,
    pub phase: Phase,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    pub truncated: bool,
}

fn safe_id(value: &str) -> bool {
    !value.is_empty() && value.len() <= 256
        && value.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.:/-".contains(&b))
        && !value.split('/').any(|part| part == ".." || part == ".")
}

/// Validate one bounded wire frame and reapply Aether's best-effort secret masking.
pub fn parse(input: &str) -> Result<Frame, String> {
    if input.len() > 1024 * 1024 { return Err("frame exceeds 1 MiB".into()); }
    let mut frame: Frame = serde_json::from_str(input).map_err(|_| "invalid frame JSON".to_string())?;
    if frame.schema != "aether.pi-live/v1" || frame.sequence == 0
        || !safe_id(&frame.observer_id) || !safe_id(&frame.session_id) || !safe_id(&frame.stream_id)
        || frame.parent_session_id.as_deref().is_some_and(|v| !safe_id(v))
        || frame.tool_name.as_deref().is_some_and(|v| !safe_id(v))
        || frame.tool_call_id.as_deref().is_some_and(|v| !safe_id(v))
        || frame.cwd.is_empty() || frame.cwd.encode_utf16().count() > 4096
        || frame.cwd.chars().any(char::is_control)
        || frame.text.encode_utf16().count() > 65536
        || (frame.kind == Kind::Tool && (frame.tool_name.is_none() || frame.tool_call_id.is_none()))
        || (frame.kind != Kind::Tool && (frame.tool_name.is_some() || frame.tool_call_id.is_some()))
        || (frame.phase == Phase::Shutdown && frame.kind != Kind::Session)
    { return Err("invalid frame fields".into()); }
    frame.text = crate::assistant::redact(&frame.text);
    Ok(frame)
}

#[cfg(test)]
mod tests;
