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

/// What AETHER may learn from a live frame: lifecycle and tool start/end only (message and update frames are the desktop UI's).
/// The frame has no outcome, so an end carries no status; its text is the already-masked frame text and travels only with
/// capture on. The agent family is not in the frame: `Claude` is the harness default, the tailed session file refines it.
pub fn to_event(frame: &Frame, capture: bool, now: u64) -> Option<crate::model::AgentEvent> {
    use crate::model::{Agent, AgentEvent, Kind as EventKind};
    let kind = match (&frame.kind, &frame.phase) {
        (Kind::Session, Phase::Start) => EventKind::SessionStart,
        (Kind::Session, Phase::End | Phase::Shutdown) => EventKind::SessionEnd,
        (Kind::Tool, Phase::Start) => EventKind::ToolStart,
        (Kind::Tool, Phase::End) => EventKind::ToolEnd,
        _ => return None,
    };
    let mut e = AgentEvent::new(Agent::Claude, &frame.session_id, now, kind);
    e.id = format!("pi-live:{}:{}", frame.stream_id, frame.sequence);
    e.source = Some(crate::pi_session::SOURCE.to_owned());
    e.parent_session_id = frame.parent_session_id.clone();
    e.project = Some(frame.cwd.clone());
    if matches!(kind, EventKind::ToolStart | EventKind::ToolEnd) {
        e.tool = frame.tool_name.clone();
        e.call_id = frame.tool_call_id.clone();
        if capture && !frame.text.trim().is_empty() {
            e.text = Some(crate::assistant::clean(&frame.text, 400));
            e.detail = Some(crate::assistant::clean(&frame.text, 120));
        }
    }
    Some(e)
}
