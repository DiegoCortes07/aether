//! Per-project opt-in for the impartial verifier: the user's confirmed check command, kept on Memory's shared
//! connection. Every effective change is audited in the same transaction: no log, no change.
// No production caller until P2-6 wires the verify flow; the tests exercise every item.
#![allow(dead_code)]
use rusqlite::{params, OptionalExtension};
use serde::Serialize;

use super::Memory;

pub const INVALID_INPUT: &str = "Invalid verify configuration";
pub(super) const UNAVAILABLE: &str = "Verify configuration unavailable";
/// Projects that can be configured at once; changing an already configured one is always allowed.
pub const MAX_PROJECTS: usize = 200;
pub const MAX_PROJECT_CHARS: usize = 512;

/// One project's opt-in as stored: `project` is `norm`-alized and `command` is the canonical `Checked::display()`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyConfig {
    pub project: String,
    pub command: String,
    pub enabled: bool,
    pub confirmed_ms: u64,
    pub updated_ms: u64,
}

const COLUMNS: &str = "project_key,command,enabled,confirmed_ms,updated_ms";

/// Absolute drive or rooted path, bounded and single-line; UNC, device and `\\?\` forms are refused.
fn project_key(project: &str) -> Result<String, String> {
    let slashed = project.replace('\\', "/");
    let b = slashed.as_bytes();
    let absolute = if slashed.starts_with("//") { false }
        else if slashed.starts_with('/') { true }
        else { b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'/' };
    // The root alone ("/", "C:/") is no project, and "." / ".." segments make the spelling ambiguous.
    let rest = if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' { &slashed[2..] } else { &slashed[..] };
    let segments: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
    let key = crate::assistant::norm(project);
    if !absolute || segments.is_empty() || segments.iter().any(|s| *s == "." || *s == "..")
        || project.chars().count() > MAX_PROJECT_CHARS || project.chars().any(|c| c.is_control()) {
        return Err(INVALID_INPUT.to_owned());
    }
    Ok(key)
}

fn row_from(r: &rusqlite::Row<'_>) -> rusqlite::Result<VerifyConfig> {
    // Malformed persisted values fail closed with a fixed public error, not a partial result.
    let invalid = || rusqlite::Error::InvalidQuery;
    let unsigned = |i: usize| -> rusqlite::Result<u64> { u64::try_from(r.get::<_, i64>(i)?).map_err(|_| invalid()) };
    let enabled = match r.get::<_, i64>(2)? { 0 => false, 1 => true, _ => return Err(invalid()) };
    Ok(VerifyConfig { project: r.get(0)?, command: r.get(1)?, enabled, confirmed_ms: unsigned(3)?, updated_ms: unsigned(4)? })
}

impl Memory {
    /// The configuration of one project (spelling-insensitive), if any.
    pub fn verify_config_get(&self, project: &str) -> Result<Option<VerifyConfig>, String> {
        let key = crate::assistant::norm(project);
        let conn = self.conn.lock().map_err(|_| UNAVAILABLE.to_owned())?;
        conn.query_row(&format!("SELECT {COLUMNS} FROM verify_projects WHERE project_key = ?1"), params![key], row_from)
            .optional().map_err(|_| UNAVAILABLE.to_owned())
    }

    /// Every configured project, sorted by project.
    pub fn verify_config_list(&self) -> Result<Vec<VerifyConfig>, String> {
        let conn = self.conn.lock().map_err(|_| UNAVAILABLE.to_owned())?;
        let mut stmt = conn.prepare(&format!("SELECT {COLUMNS} FROM verify_projects ORDER BY project_key LIMIT ?1"))
            .map_err(|_| UNAVAILABLE.to_owned())?;
        let mapped = stmt.query_map(params![MAX_PROJECTS as i64], row_from).map_err(|_| UNAVAILABLE.to_owned())?;
        mapped.collect::<rusqlite::Result<Vec<_>>>().map_err(|_| UNAVAILABLE.to_owned())
    }

    /// Enables (with the complete, allowlisted command) or disables a project, auditing the change atomically.
    pub fn verify_config_set(&self, project: &str, command: &str, enabled: bool, now_ms: u64) -> Result<VerifyConfig, String> {
        let key = project_key(project)?;
        let now = i64::try_from(now_ms).map_err(|_| INVALID_INPUT.to_owned())?;
        let checked = if enabled {
            Some(crate::verify::allowlist::check(command.trim()).map_err(|_| INVALID_INPUT.to_owned())?.display())
        } else { None };
        let unavailable = |_| UNAVAILABLE.to_owned();
        let mut conn = self.conn.lock().map_err(|_| UNAVAILABLE.to_owned())?;
        let tx = conn.transaction().map_err(unavailable)?;
        let existing = tx.query_row(&format!("SELECT {COLUMNS} FROM verify_projects WHERE project_key = ?1"), params![key], row_from)
            .optional().map_err(unavailable)?;
        let next = match (&existing, checked) {
            (Some(old), Some(cmd)) if old.enabled && old.command == cmd => return Ok(old.clone()),
            (Some(old), None) if !old.enabled => return Ok(old.clone()),
            (None, None) => {
                return Ok(VerifyConfig { project: key, command: String::new(), enabled: false, confirmed_ms: 0, updated_ms: 0 });
            }
            (Some(old), None) => VerifyConfig { enabled: false, updated_ms: now_ms, ..old.clone() },
            (_, Some(cmd)) => VerifyConfig { project: key.clone(), command: cmd, enabled: true, confirmed_ms: now_ms, updated_ms: now_ms },
        };
        if existing.is_none() {
            let count: i64 = tx.query_row("SELECT COUNT(*) FROM verify_projects", [], |r| r.get(0)).map_err(unavailable)?;
            if usize::try_from(count).map_or(true, |n| n >= MAX_PROJECTS) { return Err(INVALID_INPUT.to_owned()); }
        }
        let payload = serde_json::json!({ "project": next.project, "command": next.command, "enabled": next.enabled }).to_string();
        // Audit first: if the log cannot be written the transaction is dropped and nothing changes.
        tx.execute(
            "INSERT INTO action_audit_log (id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status) VALUES (?1,?2,'verify_config',NULL,?3,1,'ok')",
            params![uuid::Uuid::new_v4().to_string(), now, super::agent_digest::store_redact(&payload)],
        ).map_err(unavailable)?;
        tx.execute(
            "INSERT INTO verify_projects (project_key,command,enabled,confirmed_ms,updated_ms) VALUES (?1,?2,?3,?4,?5) \
             ON CONFLICT(project_key) DO UPDATE SET command=excluded.command, enabled=excluded.enabled, confirmed_ms=excluded.confirmed_ms, updated_ms=excluded.updated_ms",
            params![next.project, next.command, next.enabled as i64, next.confirmed_ms as i64, next.updated_ms as i64],
        ).map_err(unavailable)?;
        tx.commit().map_err(unavailable)?;
        Ok(next)
    }
}
