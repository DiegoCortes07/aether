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

/// What AETHER may learn from a live frame: only that a Pi session started or shut down. Tool activity is NOT taken from live
/// frames: the tailed session file carries the richer record (status, duration, files), so a live copy would only shadow it.
/// A live event must never decide a session's agent, so the caller passes the agent already known from tailed events and
/// emits nothing when there is none. The frame has no outcome, so an end carries no status; no text travels at all.
pub fn to_event(frame: &Frame, agent: crate::model::Agent, now: u64) -> Option<crate::model::AgentEvent> {
    use crate::model::{AgentEvent, Kind as EventKind};
    let kind = match (&frame.kind, &frame.phase) {
        (Kind::Session, Phase::Start) => EventKind::SessionStart,
        (Kind::Session, Phase::End | Phase::Shutdown) => EventKind::SessionEnd,
        _ => return None,
    };
    let mut e = AgentEvent::new(agent, &frame.session_id, now, kind);
    // Unique per observer, session, stream and sequence: sequences restart at 1 in every session.
    e.id = format!("pi-live:{}:{}:{}:{}", frame.observer_id, frame.session_id, frame.stream_id, frame.sequence);
    e.source = Some(crate::pi_session::SOURCE.to_owned());
    e.parent_session_id = frame.parent_session_id.clone();
    e.project = Some(frame.cwd.clone());
    Some(e)
}
