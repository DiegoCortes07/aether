//! Deliberately accepts metadata, never a tool result or a model's summary.
use super::*;
use crate::aether::edit::paths;
use crate::verify::allowlist::{self, Program};
use std::path::Path;

const MAX_ROWS: usize = 64;
const MAX_DETAIL: usize = 240;

pub(crate) enum ToolMetadata<'a> {
    /// The caller records only reads in the active project's scope for this turn.
    Read { project: &'a Path, path: &'a Path },
    Check(&'a str),
    /// A fixed category chosen by the dispatcher, never provider or argument text.
    MissionRefusal(&'static str),
    /// The same for a refused `start_agent`: without it the row only says «falló», and a refusal that protected the
    /// user reads like an error.
    StartRefusal(&'static str),
    /// A tool name from the Rust catalog, never a model argument.
    Other(&'static str),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct TurnTool {
    pub turn_id: i64,
    pub ts: u64,
    /// Offset from the saved user message, not a measure of tool execution time.
    pub elapsed_ms: u64,
    pub kind: String,
    pub tool: String,
    pub ok: bool,
    pub summary: String,
    pub detail: String,
}

pub(crate) fn metadata_path(project: &Path, path: &Path) -> Result<String, String> {
    let (_, rel) = paths::validate_existing_file_with_rel(project, path).map_err(|r| r.code().to_owned())?;
    let raw = rel.to_str().ok_or("ruta de herramienta inválida")?;
    if cfg!(not(windows)) && raw.contains('\\') { return Err("ruta de herramienta inválida".into()); }
    let path = raw.replace('\\', "/");
    if path.len() > MAX_DETAIL || !path.chars().all(|c| c.is_alphanumeric() || " /._-".contains(c))
        || crate::assistant::redact(&path) != path
        || paths::classify_write_path(project, Path::new(&path)) != paths::PathGuard::Ok
    {
        return Err("ruta de herramienta inválida".into());
    }
    Ok(path)
}

/// Fixed words only (an allowlisted program, or the name of a declared verification), safe for the chip and persisted metadata.
pub(crate) fn check_label(command: &str) -> Result<String, String> {
    if let Some(name) = crate::aether::edit::declared::NAMES.iter().find(|name| **name == command) { return Ok((*name).to_owned()); }
    let checked = allowlist::check_aether(command).map_err(|_| "comando de herramienta inválido")?;
    if checked.program == Program::Pytest { return Ok("pytest".into()); }
    Ok(format!("{} {}", checked.program.name(), checked.args.first().ok_or("comando de herramienta inválido")?))
}

impl Memory {
    pub(crate) fn record_turn_tool(&self, turn_id: i64, ts: u64, ok: bool, metadata: ToolMetadata<'_>) -> Result<(), String> {
        let ts = i64::try_from(ts).map_err(|_| "fecha de herramienta inválida")?;
        if turn_id <= 0 { return Err("turn_id inválido para herramienta".into()); }
        let (kind, tool, detail) = match metadata {
            ToolMetadata::Read { project, path } => ("read", "read_file", metadata_path(project, path)?),
            ToolMetadata::Check(command) => ("check", "run_command", check_label(command)?),
            ToolMetadata::MissionRefusal(reason) => ("tool", "dispatch_mission", reason.to_owned()),
            ToolMetadata::StartRefusal(reason) => ("tool", "start_agent", reason.to_owned()),
            ToolMetadata::Other(tool) if !tool.is_empty() && tool.len() <= 48
                && tool.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') => ("tool", tool, String::new()),
            ToolMetadata::Other(_) => return Err("nombre de herramienta inválido".into()),
        };
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let inserted = tx.execute(
            "INSERT INTO aether_turn_tools (turn_id, ts, kind, tool, ok, summary, detail)
             SELECT id, ?2, ?3, ?4, ?5, ?6, ?7 FROM aether_conversation_turns WHERE id = ?1 AND role = 'user'",
            params![turn_id, ts, kind, tool, ok, if ok { "ok" } else { "falló" }, detail],
        ).map_err(|e| e.to_string())?;
        if inserted != 1 { return Err("turn_id inválido para herramienta".into()); }
        tx.execute(
            "DELETE FROM aether_turn_tools WHERE rowid IN
             (SELECT rowid FROM aether_turn_tools WHERE turn_id = ?1 ORDER BY rowid DESC LIMIT -1 OFFSET ?2)",
            params![turn_id, MAX_ROWS as i64],
        ).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// Oldest first among the most recently recorded rows.
    pub(crate) fn turn_tools(&self, turn_id: i64) -> Result<Vec<TurnTool>, String> {
        self.query_turn_tools("t.turn_id = ?1", turn_id, MAX_ROWS)
    }

    pub(crate) fn recent_turn_tools(&self, conversation: &str, limit: usize) -> Result<Vec<TurnTool>, String> {
        self.query_turn_tools("p.conversation = ?1", conversation, limit)
    }

    pub(crate) fn turn_tools_before(&self, conversation: &str, turn_id: i64, limit: usize) -> Result<Vec<TurnTool>, String> {
        self.query_tools("p.conversation = ?1 AND p.id < ?3", params![conversation, limit.min(MAX_ROWS) as i64, turn_id])
    }

    fn query_turn_tools(&self, filter: &str, value: impl rusqlite::ToSql, limit: usize) -> Result<Vec<TurnTool>, String> {
        self.query_tools(filter, params![value, limit.min(MAX_ROWS) as i64])
    }

    fn query_tools(&self, filter: &str, params: impl rusqlite::Params) -> Result<Vec<TurnTool>, String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(&format!(
            "SELECT t.turn_id, t.ts, t.kind, t.tool, t.ok, t.summary, t.detail, MAX(0, t.ts - p.ts) FROM aether_turn_tools t
             JOIN aether_conversation_turns p ON p.id = t.turn_id WHERE {filter} ORDER BY t.rowid DESC LIMIT ?2"
        )).map_err(|e| e.to_string())?;
        let rows = stmt.query_map(params, |r| Ok(TurnTool {
            turn_id: r.get(0)?, ts: r.get(1)?, kind: r.get(2)?, tool: r.get(3)?,
            ok: r.get(4)?, summary: r.get(5)?, detail: r.get(6)?, elapsed_ms: r.get(7)?,
        })).map_err(|e| e.to_string())?;
        let mut rows = rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
        rows.reverse();
        Ok(rows)
    }
}
