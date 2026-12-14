//! Failures of the engine that answers the chat, kept as evidence: which engine and model, when, and the words the user saw.
//! Nothing else: no prompt, no answer, no tool argument, no provider output. `user_turn` points at the question that got no
//! answer when that question was stored (a direct-API turn stores none).
use super::Memory;
use rusqlite::params;

/// Only the latest ones are kept, over every chat.
const KEPT: i64 = 200;
const MAX_MESSAGE: usize = 800;

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS aether_engine_failures (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  ts INTEGER NOT NULL,
  conversation TEXT NOT NULL,
  user_turn INTEGER,
  engine TEXT NOT NULL,
  model TEXT NOT NULL,
  code TEXT NOT NULL,
  message TEXT NOT NULL
);
";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EngineFailure {
    pub ts: u64,
    /// Empty for the unnamed legacy chat.
    pub conversation: String,
    pub user_turn: Option<i64>,
    pub engine: String,
    pub model: String,
    pub code: String,
    pub message: String,
}

impl Memory {
    pub(crate) fn record_engine_failure(&self, f: &EngineFailure) -> Result<(), String> {
        let message: String = crate::assistant::redact(&f.message).chars().take(MAX_MESSAGE).collect();
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO aether_engine_failures (ts, conversation, user_turn, engine, model, code, message) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![f.ts as i64, f.conversation, f.user_turn, f.engine, f.model, f.code, message],
        ).map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM aether_engine_failures WHERE id <= (SELECT MAX(id) FROM aether_engine_failures) - ?1", [KEPT]).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// The latest failures, newest first.
    pub(crate) fn engine_failures(&self, limit: usize) -> Result<Vec<EngineFailure>, String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT ts, conversation, user_turn, engine, model, code, message FROM aether_engine_failures ORDER BY id DESC LIMIT ?1").map_err(|e| e.to_string())?;
        let rows = stmt.query_map([limit as i64], |r| Ok(EngineFailure {
            ts: r.get::<_, i64>(0)? as u64, conversation: r.get(1)?, user_turn: r.get(2)?, engine: r.get(3)?, model: r.get(4)?, code: r.get(5)?, message: r.get(6)?,
        })).map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure(chat: &str, n: u64) -> EngineFailure {
        EngineFailure { ts: n, conversation: chat.into(), user_turn: None, engine: "claude".into(), model: "m".into(), code: "provider".into(), message: format!("fallo {n}") }
    }

    #[test]
    fn failures_come_newest_first_bounded_and_without_credentials() {
        let db = Memory::open_in_memory().unwrap();
        for n in 1..=(KEPT as u64 + 5) { db.record_engine_failure(&failure("a", n)).unwrap(); }
        let all = db.engine_failures(1_000).unwrap();
        assert_eq!((all.len() as i64, all[0].ts, all.last().unwrap().ts), (KEPT, KEPT as u64 + 5, 6));
        let secret = format!("clave sk-ant-api03-{} {}", "a".repeat(40), "x".repeat(2_000));
        db.record_engine_failure(&EngineFailure { message: secret, ..failure("a", 900) }).unwrap();
        let kept = db.engine_failures(1).unwrap().remove(0).message;
        assert!(!kept.contains("sk-ant-api03") && kept.chars().count() <= MAX_MESSAGE, "{kept}");
    }

    #[test]
    fn clearing_one_chat_takes_its_failures_only_and_a_memory_reset_takes_all() {
        let db = Memory::open_in_memory().unwrap();
        db.record_engine_failure(&failure("a", 1)).unwrap();
        db.record_engine_failure(&failure("b", 2)).unwrap();
        db.conversation_clear_turns("a").unwrap();
        assert_eq!(db.engine_failures(9).unwrap().iter().map(|f| f.conversation.as_str()).collect::<Vec<_>>(), ["b"]);
        db.clear().unwrap();
        assert!(db.engine_failures(9).unwrap().is_empty());
    }
}
