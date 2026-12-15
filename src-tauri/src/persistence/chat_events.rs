//! A completed exchange associates two transcript rows with typed provenance
//! and a bounded journal. Only already-filtered observations are serializable:
//! no pending action, provider cursor, bridge token or approval is an event.
use super::Memory;
use rusqlite::params;

#[path = "chat_events/compaction.rs"]
mod compaction;
#[path = "chat_events/work_memory.rs"]
mod work_memory;
#[cfg(test)]
#[path = "chat_events/work_memory_tests.rs"]
mod work_memory_tests;
pub(crate) use work_memory::MemoryRow;
#[allow(unused_imports)] // wired by T4
pub(crate) use work_memory::{SourceRevision, StoredSynthesis, SynthesisRecord};

#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub(crate) struct ReadReceipt {
    pub tool: String,
    pub source: String,
    pub outcome: String,
}

/// One inert pair, never deserialized as an executable protocol::Call.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct HistoricalTool {
    pub name: String,
    pub arguments: serde_json::Value,
    pub result: String,
    pub is_error: bool,
}

#[derive(Default)]
pub(crate) struct Exchange {
    pub requested: String,
    pub answered: String,
    pub effort: Option<String>,
    pub reads: Vec<ReadReceipt>,
    pub steps: Vec<HistoricalTool>,
    pub input_tokens: Option<u64>,
}

pub(crate) struct SavedExchange {
    pub user_turn: i64,
    pub answer_turn: i64,
    pub event: Exchange,
}

impl Memory {
    /// Check membership while holding the write lock. A late callback cannot recreate
    /// deleted history or bind its evidence to the next user's exchange.
    pub(crate) fn save_exchange(&self, chat: &str, turn: i64, scope: u64, e: &Exchange) -> Result<bool, String> {
        let reads = serde_json::to_string(&e.reads).map_err(|e| e.to_string())?;
        let steps = serde_json::to_string(&e.steps).map_err(|e| e.to_string())?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let inserted = tx.execute(
            "INSERT INTO aether_chat_events(user_turn, answer_turn, scope, requested, answered, effort, reads)
             SELECT ?2, id, ?3, ?4, ?5, ?6, ?7 FROM aether_conversation_turns
             WHERE conversation=?1 AND role='aether' AND id>?2
             AND (SELECT MAX(id) FROM aether_conversation_turns WHERE conversation=?1 AND role='user')=?2
             ORDER BY id DESC LIMIT 1",
            params![chat, turn, scope as i64, e.requested, e.answered, e.effort, reads],
        ).map_err(|e| e.to_string())?;
        if inserted != 1 { return Ok(false); }
        if !e.steps.is_empty() || e.input_tokens.is_some() {
            tx.execute(
                "INSERT INTO aether_session_records(user_turn, steps, input_tokens) VALUES (?1, ?2, ?3)",
                params![turn, steps, e.input_tokens.and_then(|n| i64::try_from(n).ok())],
            ).map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(true)
    }

    /// Newest first, within this chat and policy scope. An old database has
    /// transcripts and receipts but no tool journal, which is a valid history.
    pub(crate) fn exchanges(&self, chat: &str, scope: u64) -> rusqlite::Result<Vec<SavedExchange>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT e.user_turn, e.answer_turn, requested, answered, effort, reads, j.steps, j.input_tokens
             FROM aether_conversation_turns AS t
             JOIN aether_chat_events AS e ON e.user_turn=t.id
             LEFT JOIN aether_session_records AS j ON j.user_turn=e.user_turn
             WHERE t.conversation=?1 AND e.scope=?2 ORDER BY t.id DESC LIMIT 48")?;
        let rows = stmt.query_map(params![chat, scope as i64], |r| Ok(SavedExchange {
            user_turn: r.get(0)?, answer_turn: r.get(1)?,
            event: Exchange {
                requested: r.get(2)?, answered: r.get(3)?, effort: r.get(4)?,
                reads: serde_json::from_str(&r.get::<_, String>(5)?).unwrap_or_default(),
                steps: r.get::<_, Option<String>>(6)?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default(),
                input_tokens: r.get(7)?,
            },
        }))?;
        rows.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn universal_history_provenance_requires_a_completed_live_exchange_and_matching_scope() {
        let db = Memory::open_in_memory().unwrap();
        let event = Exchange { requested: "agy/alpha".into(), answered: "agy/alpha".into(),
            effort: Some("high".into()), input_tokens: Some(1200), steps: vec![HistoricalTool {
                name: "search".into(), arguments: serde_json::json!({"path":"lib.rs"}), result: "two matches".into(), is_error: false,
            }], ..Default::default() };
        db.conversation_add_turn("a", "user", "hello", 1).unwrap();
        let id = db.conversation_last_user_turn_id("a").unwrap().unwrap();
        assert!(!db.save_exchange("a", id, 2, &event).unwrap());
        db.conversation_add_turn("a", "aether", "hi", 2).unwrap();
        assert!(db.save_exchange("a", id, 2, &event).unwrap());
        let saved = db.exchanges("a", 2).unwrap().pop().unwrap();
        assert_eq!(saved.event.effort.as_deref(), Some("high"));
        assert_eq!(saved.event.steps, event.steps);
        assert_eq!(saved.event.input_tokens, Some(1200));
        assert_eq!(saved.user_turn, id);
        assert!(saved.answer_turn > id);
        assert!(db.exchanges("b", 2).unwrap().is_empty());
        assert!(db.exchanges("a", 3).unwrap().is_empty());
        db.conversation_clear_turns("a").unwrap();
        assert!(!db.save_exchange("a", id, 2, &event).unwrap());
        assert_eq!(db.conn.lock().unwrap().query_row("SELECT COUNT(*) FROM aether_chat_events", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert_eq!(db.conn.lock().unwrap().query_row("SELECT COUNT(*) FROM aether_session_records", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    }
}
