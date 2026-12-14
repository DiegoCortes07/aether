//! One observation per completed exchange. The actual words live only in the
//! transcript; the tool/file audit uses the same user turn id. No native cursor,
//! command arguments, permission, approval or result body is serialized here.
use super::Memory;
use rusqlite::params;

#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub(crate) struct ReadReceipt {
    pub tool: String,
    pub source: String,
    pub outcome: String,
}

pub(crate) struct Exchange {
    pub requested: String,
    pub answered: String,
    pub effort: Option<String>,
    pub reads: Vec<ReadReceipt>,
}

impl Memory {
    /// The SELECT and INSERT are one statement. A late callback cannot recreate
    /// deleted history or bind its evidence to the next user's exchange.
    pub(crate) fn save_exchange(&self, chat: &str, turn: i64, scope: u64, e: &Exchange) -> Result<bool, String> {
        let reads = serde_json::to_string(&e.reads).map_err(|e| e.to_string())?;
        self.conn.lock().unwrap().execute(
            "INSERT INTO aether_chat_events(user_turn, answer_turn, scope, requested, answered, effort, reads)
             SELECT ?2, id, ?3, ?4, ?5, ?6, ?7 FROM aether_conversation_turns
             WHERE conversation=?1 AND role='aether' AND id>?2
             AND (SELECT MAX(id) FROM aether_conversation_turns WHERE conversation=?1 AND role='user')=?2
             ORDER BY id DESC LIMIT 1",
            params![chat, turn, scope as i64, e.requested, e.answered, e.effort, reads],
        ).map(|count| count == 1).map_err(|e| e.to_string())
    }

    pub(crate) fn exchanges(&self, chat: &str, scope: u64) -> rusqlite::Result<Vec<Exchange>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT requested, answered, effort, reads FROM aether_conversation_turns AS t
             JOIN aether_chat_events AS e ON e.user_turn=t.id
             WHERE t.conversation=?1 AND e.scope=?2 ORDER BY t.id DESC LIMIT 8")?;
        let rows = stmt.query_map(params![chat, scope as i64], |r| Ok(Exchange {
            requested: r.get(0)?, answered: r.get(1)?, effort: r.get(2)?,
            reads: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default(),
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
            effort: Some("high".into()), reads: vec![] };
        db.conversation_add_turn("a", "user", "hello", 1).unwrap();
        let id = db.conversation_last_user_turn_id("a").unwrap().unwrap();
        assert!(!db.save_exchange("a", id, 2, &event).unwrap());
        db.conversation_add_turn("a", "aether", "hi", 2).unwrap();
        assert!(db.save_exchange("a", id, 2, &event).unwrap());
        assert_eq!(db.exchanges("a", 2).unwrap()[0].effort.as_deref(), Some("high"));
        assert!(db.exchanges("b", 2).unwrap().is_empty());
        assert!(db.exchanges("a", 3).unwrap().is_empty());
        db.conversation_clear_turns("a").unwrap();
        assert!(!db.save_exchange("a", id, 2, &event).unwrap());
        assert_eq!(db.conn.lock().unwrap().query_row("SELECT COUNT(*) FROM aether_chat_events", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    }
}
