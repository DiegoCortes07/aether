//! A session is single-use until a complete, stored reply rebinds it. A crash, a
//! cancelled turn, or another process cannot cause a half-run prompt to be replayed.
use super::Memory;
use rusqlite::{params, OptionalExtension, TransactionBehavior};

/// A one-use provider cursor and the bounded conversation rows recorded after it.
pub(crate) struct ChatSessionCursor {
    pub session_id: String,
    pub through_turn: i64,
    pub delta: Vec<(String, String)>,
}

impl Memory {
    pub(crate) fn drop_chat_sessions(&self, chat: &str) -> rusqlite::Result<()> {
        self.conn.lock().unwrap().execute(
            "DELETE FROM aether_chat_sessions WHERE conversation=?1", [chat],
        ).map(|_| ())
    }

    #[cfg(test)]
    pub(crate) fn take_chat_session(
        &self, chat: &str, provider: &str, scope: i64, turn: i64,
    ) -> rusqlite::Result<Option<(String, bool)>> {
        Ok(self.take_chat_session_delta(chat, provider, scope, turn, 48)?
            .map(|cursor| (cursor.session_id, cursor.delta.is_empty())))
    }

    /// Claim the cursor and, in the same transaction, its exact ordered chat delta.
    /// The cursor is still consumed before any provider-side effect is attempted.
    pub(crate) fn take_chat_session_delta(
        &self, chat: &str, provider: &str, scope: i64, turn: i64, limit: usize,
    ) -> rusqlite::Result<Option<ChatSessionCursor>> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let latest: i64 = tx.query_row(
            "SELECT id FROM aether_conversation_turns WHERE conversation=?1 AND role='user' ORDER BY id DESC LIMIT 1",
            [chat], |r| r.get(0),
        )?;
        if latest != turn { return Err(rusqlite::Error::QueryReturnedNoRows); }
        let saved = tx.query_row(
            "SELECT session_id, through_turn,
                    EXISTS (SELECT 1 FROM aether_conversation_turns WHERE conversation=?1 AND id=through_turn
                            AND role='aether' AND id < ?4)
             FROM aether_chat_sessions WHERE conversation=?1 AND provider=?2 AND scope=?3",
            params![chat, provider, scope, turn], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, bool>(2)?)),
        ).optional()?;
        let saved = match saved {
            Some((session_id, through_turn, true)) => {
                let delta = {
                    let mut stmt = tx.prepare(
                        "SELECT role, text FROM aether_conversation_turns
                         WHERE conversation=?1 AND id>?2 AND id<?3 ORDER BY id ASC LIMIT ?4")?;
                    let rows = stmt.query_map(params![chat, through_turn, turn, i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX)],
                        |r| Ok((r.get(0)?, r.get(1)?)))?;
                    rows.collect::<rusqlite::Result<Vec<_>>>()?
                };
                (delta.len() <= limit).then_some(ChatSessionCursor { session_id, through_turn, delta })
            }
            _ => None,
        };
        tx.execute("DELETE FROM aether_chat_sessions WHERE conversation=?1 AND (provider=?2 OR scope<>?3)",
            params![chat, provider, scope])?;
        tx.commit()?;
        Ok(saved)
    }

    /// Restore a cursor only when the caller proves the provider was never dispatched and the
    /// transcript still has the exact boundary/delta originally claimed. Never use after an
    /// ambiguous provider outcome; a completed/clean provider state should be saved at its new
    /// boundary instead.
    pub(crate) fn restore_chat_session_cursor(
        &self, chat: &str, provider: &str, scope: i64, turn: i64, cursor: &ChatSessionCursor,
    ) -> rusqlite::Result<bool> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM aether_conversation_turns WHERE conversation=?1 AND role='user'
                AND id=?2 AND id=(SELECT MAX(id) FROM aether_conversation_turns WHERE conversation=?1))",
            params![chat, turn], |r| r.get(0),
        )?;
        if !current { return Ok(false); }
        let boundary_is_reply: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM aether_conversation_turns WHERE conversation=?1 AND id=?2 AND role='aether' AND id<?3)",
            params![chat, cursor.through_turn, turn], |r| r.get(0),
        )?;
        if !boundary_is_reply { return Ok(false); }
        let current_delta = {
            let mut stmt = tx.prepare(
                "SELECT role, text FROM aether_conversation_turns WHERE conversation=?1 AND id>?2 AND id<?3 ORDER BY id ASC LIMIT ?4")?;
            let limit = cursor.delta.len() as i64 + 1;
            let rows = stmt.query_map(params![chat, cursor.through_turn, turn, limit], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        if current_delta != cursor.delta { return Ok(false); }
        let family = provider.split(':').next().unwrap_or(provider);
        let collision: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM aether_chat_sessions WHERE
                (conversation=?1 AND (provider=?2 OR scope<>?3)) OR
                (session_id=?4 AND (provider=?5 OR instr(provider, ?5 || ':')=1)))",
            params![chat, provider, scope, cursor.session_id, family], |r| r.get(0),
        )?;
        if collision { return Ok(false); }
        tx.execute(
            "INSERT INTO aether_chat_sessions(conversation,provider,scope,session_id,through_turn) VALUES(?1,?2,?3,?4,?5)",
            params![chat, provider, scope, cursor.session_id, cursor.through_turn],
        )?;
        tx.commit()?;
        Ok(true)
    }

    pub(crate) fn save_chat_session(
        &self, chat: &str, provider: &str, scope: i64, turn: i64, id: &str,
    ) -> rusqlite::Result<bool> {
        // An undo, clear, or intervening user message invalidates late completions.
        let family = provider.split(':').next().unwrap_or(provider);
        let count = self.conn.lock().unwrap().execute(
            "INSERT INTO aether_chat_sessions(conversation,provider,scope,session_id,through_turn)
             SELECT ?1,?2,?3,?4,id FROM aether_conversation_turns
             WHERE conversation=?1 AND role='aether' AND id > ?5
               AND (SELECT MAX(id) FROM aether_conversation_turns WHERE conversation=?1 AND role='user')=?5
               AND NOT EXISTS (SELECT 1 FROM aether_chat_sessions
                 WHERE session_id=?4 AND (provider=?6 OR instr(provider, ?6 || ':')=1))
             ORDER BY id DESC LIMIT 1",
            params![chat, provider, scope, id, turn, family],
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

    #[test]
    fn native_session_delta_is_ordered_bounded_and_chat_scoped() {
        let tmp = std::env::temp_dir().join(format!("aether-session-delta-{}.sqlite", uuid::Uuid::new_v4()));
        let m = Memory::open(&tmp).unwrap();
        m.conversation_add_turn("tui", "user", "first", 1).unwrap();
        let first = m.conversation_last_user_turn_id("tui").unwrap().unwrap();
        m.conversation_add_turn("tui", "aether", "reply from A", 2).unwrap();
        m.save_chat_session("tui", "claude", 7, first, "thread-one").unwrap();
        m.conversation_add_turn("tui", "user", "turn from B", 3).unwrap();
        m.conversation_add_turn("tui", "aether", "reply from B", 4).unwrap();
        m.conversation_add_turn("other", "aether", "do not leak", 5).unwrap();
        m.conversation_add_turn("tui", "user", "current", 6).unwrap();
        let current = m.conversation_last_user_turn_id("tui").unwrap().unwrap();
        let claimed = m.take_chat_session_delta("tui", "claude", 7, current, 48).unwrap().unwrap();
        assert_eq!(claimed.session_id, "thread-one");
        assert_eq!(claimed.delta, vec![
            ("user".into(), "turn from B".into()),
            ("aether".into(), "reply from B".into()),
        ]);
        assert!(m.take_chat_session_delta("tui", "claude", 7, current, 48).unwrap().is_none(),
            "the cursor is consumed before native use");
        drop(m);
        let _ = std::fs::remove_file(tmp);
    }

    #[test]
    fn native_session_unstarted_claim_can_be_restored_only_for_the_exact_unchanged_delta() {
        let tmp = std::env::temp_dir().join(format!("aether-session-restore-{}.sqlite", uuid::Uuid::new_v4()));
        let m = Memory::open(&tmp).unwrap();
        m.conversation_add_turn("tui", "user", "first", 1).unwrap();
        let first = m.conversation_last_user_turn_id("tui").unwrap().unwrap();
        m.conversation_add_turn("tui", "aether", "answer", 2).unwrap();
        assert!(m.save_chat_session("tui", "agy:slot-one", 7, first, "session_saved_1").unwrap());
        m.conversation_add_turn("tui", "user", "retry me", 3).unwrap();
        let current = m.conversation_last_user_turn_id("tui").unwrap().unwrap();
        let cursor = m.take_chat_session_delta("tui", "agy:slot-one", 7, current, 48).unwrap().unwrap();

        assert!(m.restore_chat_session_cursor("tui", "agy:slot-one", 7, current, &cursor).unwrap());
        assert_eq!(m.take_chat_session_delta("tui", "agy:slot-one", 7, current, 48).unwrap().unwrap().session_id, "session_saved_1");

        m.conversation_clear_turns("tui").unwrap();
        m.conversation_add_turn("tui", "user", "replacement after clear", 4).unwrap();
        let after_clear = m.conversation_last_user_turn_id("tui").unwrap().unwrap();
        assert!(!m.restore_chat_session_cursor("tui", "agy:slot-one", 7, after_clear, &cursor).unwrap(), "clear invalidates the consumed cursor");
        drop(m);
        let _ = std::fs::remove_file(tmp);
    }

    #[test]
    fn native_session_cursor_restore_rejects_a_family_id_already_held_by_another_chat() {
        let tmp = std::env::temp_dir().join(format!("aether-session-restore-collision-{}.sqlite", uuid::Uuid::new_v4()));
        let m = Memory::open(&tmp).unwrap();
        m.conversation_add_turn("tui", "user", "first", 1).unwrap();
        let first = m.conversation_last_user_turn_id("tui").unwrap().unwrap();
        m.conversation_add_turn("tui", "aether", "answer", 2).unwrap();
        assert!(m.save_chat_session("tui", "agy:slot-one", 7, first, "session_saved_1").unwrap());
        m.conversation_add_turn("tui", "user", "retry me", 3).unwrap();
        let current = m.conversation_last_user_turn_id("tui").unwrap().unwrap();
        let cursor = m.take_chat_session_delta("tui", "agy:slot-one", 7, current, 48).unwrap().unwrap();

        m.conversation_add_turn("other-chat", "user", "first", 4).unwrap();
        let other_turn = m.conversation_last_user_turn_id("other-chat").unwrap().unwrap();
        m.conversation_add_turn("other-chat", "aether", "answer", 5).unwrap();
        assert!(m.save_chat_session("other-chat", "agy:slot-other", 9, other_turn, &cursor.session_id).unwrap());
        assert!(!m.restore_chat_session_cursor("tui", "agy:slot-one", 7, current, &cursor).unwrap());
        drop(m);
        let _ = std::fs::remove_file(tmp);
    }
}
