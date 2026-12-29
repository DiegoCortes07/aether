//! Resume selectors come only from the attempt's private JSON stream, never from SSH.

#[cfg(test)]
mod tests;

use super::{directory, Value, MAX_LINE, PROFILE_ANTIGRAVITY, PROFILE_CLAUDE, PROFILE_CODEX, PROFILE_GENTLE_SHELL, PROFILE_OPENCODE};
use crate::private_state::{read_private, safe_directory_chain};
use std::path::Path;

const UNAVAILABLE: &str = "agent session unavailable";

/// All four providers use UUIDs. In particular, Pi also accepts paths and prefixes: never pass those.
pub(super) fn valid(profile: &str, id: &str) -> bool {
    if profile == PROFILE_OPENCODE {
        return id.starts_with("ses_") && (8..=128).contains(&id.len())
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    }
    id.len() == 36 && id.bytes().enumerate().all(|(i, b)| match i {
        8 | 13 | 18 | 23 => b == b'-',
        _ => b.is_ascii_hexdigit(),
    })
}

pub(in crate::agent) fn session(profile: &str, log: &Path) -> Result<String, String> {
    let dir = log.parent().ok_or(UNAVAILABLE)?;
    if !log.ends_with("agent.log") || !directory(dir)? || !safe_directory_chain(dir, dir) {
        return Err(UNAVAILABLE.into());
    }
    let bytes = read_private(log, crate::agent::MAX_LOG_BYTES as usize).map_err(|_| UNAVAILABLE)?;
    for line in bytes.split(|b| *b == b'\n').filter(|line| line.len() <= MAX_LINE as usize) {
        let Ok(event) = serde_json::from_slice::<Value>(line) else { continue };
        let id = match profile {
            PROFILE_CODEX if event["type"] == "thread.started" => &event["thread_id"],
            PROFILE_CLAUDE => &event["session_id"],
            PROFILE_ANTIGRAVITY => &event["conversation_id"],
            PROFILE_GENTLE_SHELL if event["type"] == "session" => &event["id"],
            PROFILE_OPENCODE => &event["sessionID"],
            _ => continue,
        };
        if let Some(id) = id.as_str().filter(|id| valid(profile, id)) { return Ok(id.to_owned()); }
    }
    Err(UNAVAILABLE.into())
}
