//! Explicit chat subscriptions. Never infer one by parsing a model reply or replaying a copied chat.
use super::{params, short_session, Memory};

pub(crate) struct GoalWatch {
    pub session: String,
    pub source: String,
    pub after: u64,
    pub alerted: bool,
    turn: i64,
}

impl Memory {
    /// The tag is for cancelling from the UI. Delivery requires both the full ID and the source.
    pub(crate) fn watch_goal(&self, chat: &str, turn: i64, id: &str, source: &str, after: u64) -> Result<bool, String> {
        let bare = id.rsplit(':').next().unwrap_or(id);
        self.conn.lock().unwrap().execute(
            "INSERT OR IGNORE INTO aether_goal_watches (conversation, user_turn, session_id, source, tag, after_ms)
             SELECT conversation, id, ?3, ?4, ?5, ?6 FROM aether_conversation_turns
             WHERE conversation=?1 AND id=?2 AND role='user'
               AND NOT EXISTS (SELECT 1 FROM aether_purpose_exclusions WHERE conversation=?1)
               AND NOT EXISTS (SELECT 1 FROM hidden_agents WHERE session_id IN (?3, ?7))",
            params![chat, turn, id, source, short_session(id), after as i64, bare],
        ).map(|n| n == 1).map_err(|e| e.to_string())
    }

    pub(crate) fn cancel_goal(&self, chat: &str, tag: &str) -> Result<bool, String> {
        self.conn.lock().unwrap().execute(
            "DELETE FROM aether_goal_watches WHERE conversation=?1 AND (tag=?2 OR session_id=?2)",
            params![chat, tag],
        ).map(|n| n == 1).map_err(|e| e.to_string())
    }

    pub(crate) fn goal_watches(&self, chat: &str) -> Result<Vec<GoalWatch>, String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT user_turn, session_id, source, after_ms, alerted FROM aether_goal_watches WHERE conversation=?1"
        ).map_err(|e| e.to_string())?;
        let rows = stmt.query_map([chat], |r| Ok(GoalWatch {
            turn: r.get(0)?, session: r.get(1)?, source: r.get(2)?, after: r.get::<_, i64>(3)? as u64, alerted: r.get(4)?,
        })).map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    /// Claim one alert and one eventual result. A cancellation, undo, re-arm or second window
    /// racing this tick cannot consume a newer request. A failed transcript insert rolls back.
    pub(crate) fn post_goal_notice(&self, chat: &str, watch: &GoalWatch, finished: bool, text: &str, now: u64) -> Result<bool, String> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let sql = if finished {
            "DELETE FROM aether_goal_watches WHERE conversation=?1 AND user_turn=?2 AND session_id=?3 AND source=?4"
        } else {
            "UPDATE aether_goal_watches SET alerted=1 WHERE conversation=?1 AND user_turn=?2 AND session_id=?3 AND source=?4 AND alerted=0"
        };
        let changed = tx.execute(sql, params![chat, watch.turn, watch.session, watch.source]).map_err(|e| e.to_string())?;
        if changed == 0 { return Ok(false); }
        Self::insert_named_turn(&tx, chat, "aether", text, now)?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(true)
    }
}
