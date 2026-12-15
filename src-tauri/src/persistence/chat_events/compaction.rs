//! Rolling, disposable cache. Scope hashes use the same bit-preserving
//! conversion as aether_chat_events, including when the high bit is set.
use super::Memory;
use rusqlite::{params, OptionalExtension};

pub(crate) struct Prefix {
    pub through: i64,
    pub previous: String,
    pub rows: Vec<(String, String)>,
}

impl Memory {
    /// Find the exact prefix boundary in this conversation, not by subtracting
    /// a message count from a global SQLite row id. Importing an old chat
    /// samples both ends, then ordinary turns read only the incremental delta.
    pub(crate) fn compaction_prefix(&self, chat: &str, scope: u64, current: i64, keep: usize) -> Option<Prefix> {
        let conn = self.conn.lock().unwrap();
        let through: i64 = conn.query_row(
            "SELECT id FROM aether_conversation_turns WHERE conversation=?1 AND id<?2
             AND (SELECT MAX(id) FROM aether_conversation_turns WHERE conversation=?1 AND role='user')=?2
             ORDER BY id DESC LIMIT 1 OFFSET ?3", params![chat, current, keep as i64], |r| r.get(0),
        ).ok()?;
        let (last, previous) = conn.query_row(
            "SELECT through_turn, summary FROM aether_compaction_state
             WHERE conversation=?1 AND scope=?2 AND through_turn<=?3",
            params![chat, scope as i64, through], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
        ).optional().ok()?.unwrap_or_default();
        let mut rows = Vec::new();
        if last < through {
            let mut stmt = conn.prepare(
                "SELECT t.role, substr(t.text,1,1200), e.reads FROM aether_conversation_turns t
                 LEFT JOIN aether_chat_events e ON t.id=e.user_turn AND e.scope=?4
                 WHERE t.conversation=?1 AND t.id IN (
                   SELECT id FROM (SELECT id FROM aether_conversation_turns WHERE conversation=?1 AND id>?2 AND id<=?3 ORDER BY id LIMIT 16)
                   UNION SELECT id FROM (SELECT id FROM aether_conversation_turns WHERE conversation=?1 AND id>?2 AND id<=?3 ORDER BY id DESC LIMIT 64)
                 ) ORDER BY t.id"
            ).ok()?;
            let mut delta = stmt.query(params![chat, last, through, scope as i64]).ok()?;
            while let Some(row) = delta.next().ok()? {
                rows.push((row.get(0).ok()?, row.get(1).ok()?));
                if let Some(reads) = row.get::<_, Option<String>>(2).ok()? {
                    if let Ok(receipts) = serde_json::from_str::<Vec<super::ReadReceipt>>(&reads) {
                        for pair in receipts.iter().take(3) {
                            rows.push(("evidence".into(), format!("{}: {}", pair.tool, pair.outcome)));
                        }
                    }
                }
            }
        }
        Some(Prefix { through, previous, rows })
    }

    /// If an undo, clear, or a newer user message won the race, don't let
    /// this turn recreate the deleted cache or send a stale projection.
    pub(crate) fn store_compaction(&self, chat: &str, scope: u64, current: i64, through: i64, text: &str) -> bool {
        if text.len() > 8192 { return false; }
        self.conn.lock().unwrap().execute(
            "INSERT INTO aether_compaction_state(conversation,scope,through_turn,summary)
             SELECT ?1,?2,?3,?4 WHERE ?3<?5 AND EXISTS(
                SELECT 1 FROM aether_conversation_turns WHERE conversation=?1 AND id=?3)
             AND (SELECT MAX(id) FROM aether_conversation_turns WHERE conversation=?1 AND role='user')=?5
             ON CONFLICT(conversation,scope) DO UPDATE SET through_turn=excluded.through_turn,summary=excluded.summary",
            params![chat, scope as i64, through, text, current],
        ).is_ok_and(|n| n == 1)
    }
}
