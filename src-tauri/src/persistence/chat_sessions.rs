//! A session is single-use until a complete, stored reply rebinds it. A crash, a
//! cancelled turn, or another process cannot cause a half-run prompt to be replayed.
use super::Memory;
use rusqlite::{params, OptionalExtension, TransactionBehavior};

impl Memory {
    /// Claim only for the current user turn. A missing binding starts a new session;
    /// an unavailable store must instead use the original non-persistent runner.
    pub(crate) fn take_chat_session(
        &self, chat: &str, provider: &str, scope: i64, turn: i64,
    ) -> rusqlite::Result<Option<(String, bool)>> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let latest: i64 = tx.query_row(
            "SELECT id FROM aether_conversation_turns WHERE conversation=?1 AND role='user' ORDER BY id DESC LIMIT 1",
            [chat], |r| r.get(0),
        )?;
        if latest != turn { return Err(rusqlite::Error::QueryReturnedNoRows); }
        let saved = tx.query_row(
            "SELECT session_id, through_turn = (SELECT MAX(id) FROM aether_conversation_turns WHERE conversation=?1 AND id < ?4)
             FROM aether_chat_sessions WHERE conversation=?1 AND provider=?2 AND scope=?3",
            params![chat, provider, scope, turn], |r| Ok((r.get(0)?, r.get(1)?)),
        ).optional()?;
        tx.execute("DELETE FROM aether_chat_sessions WHERE conversation=?1 AND provider=?2", [chat, provider])?;
        tx.commit()?;
        Ok(saved)
    }

    pub(crate) fn save_chat_session(
        &self, chat: &str, provider: &str, scope: i64, turn: i64, id: &str,
    ) -> rusqlite::Result<bool> {
        // An undo, clear, or intervening user message invalidates late completions.
        let count = self.conn.lock().unwrap().execute(
            "INSERT INTO aether_chat_sessions(conversation,provider,scope,session_id,through_turn)
             SELECT ?1,?2,?3,?4,id FROM aether_conversation_turns
             WHERE conversation=?1 AND role='aether' AND id > ?5
               AND (SELECT MAX(id) FROM aether_conversation_turns WHERE conversation=?1 AND role='user')=?5
             ORDER BY id DESC LIMIT 1",
            params![chat, provider, scope, id, turn],
        )?;
        Ok(count == 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_session_survives_reopen_but_not_clear_or_late_completion() {
        let tmp = std::env::temp_dir().join(format!("aether-session-{}.sqlite", uuid::Uuid::new_v4()));
        let turn = |m: &Memory, ts| {
            m.conversation_add_turn("tui", "user", "question", ts).unwrap();
            m.conversation_last_user_turn_id("tui").unwrap().unwrap()
        };
        let m = Memory::open(&tmp).unwrap();
        let first = turn(&m, 1);
        m.conversation_add_turn("tui", "aether", "answer", 2).unwrap();
        assert!(m.save_chat_session("tui", "claude", 7, first, "thread-one").unwrap());
        drop(m);
        let m = Memory::open(&tmp).unwrap();
        let next = turn(&m, 3);
        assert_eq!(m.take_chat_session("tui", "claude", 7, next).unwrap(), Some(("thread-one".into(), true)));
        assert_eq!(m.take_chat_session("tui", "claude", 7, next).unwrap(), None);
        m.conversation_add_turn("tui", "aether", "answer two", 4).unwrap();
        assert!(!m.save_chat_session("tui", "claude", 7, first, "old-session").unwrap());
        assert!(m.save_chat_session("tui", "claude", 7, next, "new-session").unwrap());
        m.conversation_clear_turns("tui").unwrap();
        let after = turn(&m, 5);
        assert_eq!(m.take_chat_session("tui", "claude", 7, after).unwrap(), None);
        drop(m);
        let _ = std::fs::remove_file(tmp);
    }
}
