//! The `native_tools` setting (odd/tasks/aether-mcp-native.md S7): whether the chat turn asks its model to call AETHER's tools
//! natively over the MCP bridge instead of writing them in the JSON envelope. Three states: never chosen (`None`: native for
//! the Claude CLI only), `on` (every engine with native tools) and `off` (none). Every change is audited in the same
//! transaction as the write. It is a user command, so the row's transport stays `envelope`.
use rusqlite::OptionalExtension;

use super::Memory;

const KEY: &str = "native_tools";

impl Memory {
    /// What the user chose: `None` when nothing was saved (the default), `Some(true)` for `on`. Any other stored value reads as
    /// an explicit `off`, so an unreadable row never turns native tools on.
    pub fn native_tools_choice(&self) -> Option<bool> {
        let conn = self.conn.lock().unwrap();
        match conn.query_row("SELECT value FROM jarvis_settings WHERE key = ?1", [KEY], |r| r.get::<_, String>(0)).optional() {
            Ok(Some(v)) => Some(v == "on"),
            Ok(None) => None,
            Err(_) => Some(false),
        }
    }

    /// Saves the choice (`None` forgets it) and logs the change in the audit log, in one step: no log, no change.
    pub fn set_native_tools_choice(&self, choice: Option<bool>, now: u64) -> Result<(), String> {
        let payload = match choice {
            Some(on) => serde_json::json!({"native_tools": on}),
            None => serde_json::json!({"native_tools": "default"}),
        }.to_string();
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO action_audit_log (id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status) VALUES (?1,?2,'native_tools',NULL,?3,1,'ok')",
            rusqlite::params![uuid::Uuid::new_v4().to_string(), now as i64, payload],
        ).map_err(|e| e.to_string())?;
        match choice {
            Some(on) => tx.execute("INSERT OR REPLACE INTO jarvis_settings (key, value) VALUES (?1, ?2)", rusqlite::params![KEY, if on { "on" } else { "off" }]),
            None => tx.execute("DELETE FROM jarvis_settings WHERE key = ?1", [KEY]),
        }.map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// An explicit `on` or `off`.
    pub fn set_native_tools(&self, on: bool, now: u64) -> Result<(), String> {
        self.set_native_tools_choice(Some(on), now)
    }
}
