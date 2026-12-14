//! The terminal client's conversations (aether-tui-terminal-manager S12): which ones exist, their titles and dates,
//! and the one exchange `/undo` removes.
//!
//! Additive. The turns stay in `aether_conversation_turns`, in the format they always had (one row per line, `user` or
//! `aether`). The table `aether_conversations` holds only what the turns cannot say: the title the user gave with
//! `/rename`, when the conversation was created and when the terminal client last made it current. The turn count, the
//! first and the last turn's time are read from the turns, so a conversation with turns and no metadata row (the `tui`
//! of earlier builds) is listed all the same, and opening a database writes nothing.
//!
//! A family is a conversation key and the keys made from it (`tui`, `tui-1a2b3c4d`): the terminal client lists only its
//! own, never the legacy `aether_turns` nor another client's conversations.
use super::*;

/// One conversation of a family, as `/resume` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationRow {
    pub id: String,
    /// The title given with `/rename`, if any.
    pub title: Option<String>,
    /// The start of its first user line (what an untitled conversation is called).
    pub first_user: Option<String>,
    /// The earlier of its metadata's creation and its first turn.
    pub created_at: u64,
    /// The newest of its last turn, its creation and the last time it was made current.
    pub updated_at: u64,
    /// When the terminal client last made it current; 0 when it never did (the `tui` of earlier builds).
    pub opened_at: u64,
    pub turns: usize,
}

/// Characters of the first user line a listing carries (the caller shortens it again for a title).
const FIRST_USER_CHARS: i64 = 200;

/// `conversation` is `?1` or starts with `?1-`: the family test of every query here.
const IN_FAMILY: &str = "(conversation = ?1 OR substr(conversation, 1, length(?1) + 1) = ?1 || '-')";

impl Memory {
    /// The conversations of `family`, the most recently used first. Reads only.
    pub fn conversation_list(&self, family: &str) -> Vec<ConversationRow> {
        let conn = self.conn.lock().unwrap();
        let sql = format!(
            "WITH keys AS (SELECT conversation FROM aether_conversation_turns WHERE {IN_FAMILY} UNION SELECT conversation FROM aether_conversations WHERE {IN_FAMILY})
             SELECT k.conversation, m.title, m.created_at, m.opened_at,
               (SELECT COUNT(*) FROM aether_conversation_turns t WHERE t.conversation = k.conversation),
               (SELECT MIN(ts) FROM aether_conversation_turns t WHERE t.conversation = k.conversation),
               (SELECT MAX(ts) FROM aether_conversation_turns t WHERE t.conversation = k.conversation),
               (SELECT substr(text, 1, ?2) FROM aether_conversation_turns t WHERE t.conversation = k.conversation AND t.role = 'user' ORDER BY t.id LIMIT 1)
             FROM keys k LEFT JOIN aether_conversations m ON m.conversation = k.conversation"
        );
        let Ok(mut stmt) = conn.prepare(&sql) else { return vec![] };
        let rows = stmt.query_map(params![family, FIRST_USER_CHARS], |r| {
            let (created, opened): (Option<i64>, Option<i64>) = (r.get(2)?, r.get(3)?);
            let (count, first, last): (i64, Option<i64>, Option<i64>) = (r.get(4)?, r.get(5)?, r.get(6)?);
            let created_at = [created, first].into_iter().flatten().min().unwrap_or(0).max(0) as u64;
            let opened_at = opened.unwrap_or(0).max(0) as u64;
            let updated_at = [last.unwrap_or(0).max(0) as u64, created_at, opened_at].into_iter().max().unwrap_or(0);
            Ok(ConversationRow { id: r.get(0)?, title: r.get(1)?, first_user: r.get(7)?, created_at, updated_at, opened_at, turns: count.max(0) as usize })
        });
        let mut list: Vec<ConversationRow> = rows.map(|rows| rows.flatten().collect()).unwrap_or_default();
        list.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| b.opened_at.cmp(&a.opened_at)).then_with(|| a.id.cmp(&b.id)));
        list
    }

    /// The conversation of `family` the terminal client made current last (`None`: it never switched).
    pub fn conversation_last_opened(&self, family: &str) -> Option<String> {
        let conn = self.conn.lock().unwrap();
        let sql = format!("SELECT conversation FROM aether_conversations WHERE {IN_FAMILY} AND opened_at > 0 ORDER BY opened_at DESC, created_at DESC LIMIT 1");
        conn.query_row(&sql, [family], |r| r.get(0)).optional().ok().flatten()
    }

    /// Makes `id` known as just opened: a new row (created now, or when its first turn was) or a newer `opened_at`.
    /// Never touches a turn.
    pub fn conversation_open(&self, id: &str, now: u64) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO aether_conversations (conversation, title, created_at, opened_at)
             VALUES (?1, NULL, COALESCE((SELECT MIN(ts) FROM aether_conversation_turns WHERE conversation = ?1), ?2), ?2)
             ON CONFLICT(conversation) DO UPDATE SET opened_at = excluded.opened_at",
            params![id, now as i64],
        ).map(|_| ()).map_err(|e| e.to_string())
    }

    /// A new conversation `id`, opened now, with `first` (role, text) as its first turn when given. One transaction:
    /// the metadata row and the turn are written together or not at all. Refused when `id` already exists.
    pub fn conversation_create(&self, id: &str, first: Option<(&str, &str)>, now: u64) -> Result<(), String> {
        self.create_chat(id, first, now, false)
    }

    /// A local retention choice, never a property of a model or its credentials.
    pub(crate) fn persistent_chat(&self, id: &str) -> bool {
        self.conn.lock().unwrap().query_row(
            "SELECT EXISTS(SELECT 1 FROM aether_persistent_chats WHERE conversation = ?1)",
            [id], |row| row.get(0),
        ).unwrap_or(false)
    }

    pub(crate) fn create_chat(&self, id: &str, first: Option<(&str, &str)>, now: u64, persistent: bool) -> Result<(), String> {
        let mut conn = self.conn.lock().unwrap();
        // IMMEDIATE: the existence check and the writes hold the write lock together.
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let taken: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM aether_conversations WHERE conversation = ?1) OR EXISTS(SELECT 1 FROM aether_conversation_turns WHERE conversation = ?1)",
            [id], |r| r.get(0),
        ).map_err(|e| e.to_string())?;
        if taken { return Err(format!("conversation {id} already exists")); }
        tx.execute("INSERT INTO aether_conversations (conversation, title, created_at, opened_at) VALUES (?1, NULL, ?2, ?2)", params![id, now as i64]).map_err(|e| e.to_string())?;
        if persistent {
            tx.execute("INSERT INTO aether_persistent_chats (conversation) VALUES (?1)", [id]).map_err(|e| e.to_string())?;
        }
        if let Some((role, text)) = first {
            tx.execute("INSERT INTO aether_conversation_turns (conversation, ts, role, text) VALUES (?1, ?2, ?3, ?4)", params![id, now as i64, role, text]).map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())
    }

    /// `/undo`: deletes the last exchange of conversation `id` and nothing else: its last `user` line and every line
    /// after it in that conversation (what AETHER said in answer, progress notes included). Returns the deleted lines,
    /// oldest first; empty when the conversation has no user line (nothing is deleted then). One statement in one
    /// transaction, scoped to `id`: no other conversation, no earlier line and no metadata row is touched.
    pub fn conversation_undo(&self, id: &str) -> Result<Vec<AetherTurn>, String> {
        let mut conn = self.conn.lock().unwrap();
        // IMMEDIATE: what is read is exactly what is deleted, with no write in between.
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let from: Option<i64> = tx.query_row(
            "SELECT MAX(id) FROM aether_conversation_turns WHERE conversation = ?1 AND role = 'user'", [id], |r| r.get(0),
        ).map_err(|e| e.to_string())?;
        let Some(from) = from else { return Ok(Vec::new()) };
        let removed: Vec<AetherTurn> = {
            let mut stmt = tx.prepare("SELECT id, ts, role, text FROM aether_conversation_turns WHERE conversation = ?1 AND id >= ?2 ORDER BY id").map_err(|e| e.to_string())?;
            let rows = stmt.query_map(params![id, from], |r| Ok(AetherTurn { id: r.get(0)?, ts: r.get::<_, i64>(1)? as u64, role: r.get(2)?, text: r.get(3)? }))
                .map_err(|e| e.to_string())?;
            rows.collect::<Result<_, _>>().map_err(|e| e.to_string())?
        };
        let deleted = tx.execute("DELETE FROM aether_conversation_turns WHERE conversation = ?1 AND id >= ?2", params![id, from]).map_err(|e| e.to_string())?;
        if deleted != removed.len() { return Err("the exchange changed while it was being removed".into()); }
        // A provider cannot unsee an exchange; never attach to a transcript that may contain it.
        tx.execute("DELETE FROM aether_chat_sessions WHERE conversation = ?1", [id]).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(removed)
    }

    /// Returns the `id` of the last `user` turn in conversation `id`, if any.
    pub fn conversation_last_user_turn_id(&self, id: &str) -> Result<Option<i64>, String> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT MAX(id) FROM aether_conversation_turns WHERE conversation = ?1 AND role = 'user'",
            [id],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())
    }

    /// Gives `id` the title `title` (metadata only; the caller bounds it). A conversation without a row gets one, dated
    /// by its first turn and never opened.
    pub fn conversation_rename(&self, id: &str, title: &str, now: u64) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO aether_conversations (conversation, title, created_at, opened_at)
             VALUES (?1, ?2, COALESCE((SELECT MIN(ts) FROM aether_conversation_turns WHERE conversation = ?1), ?3), 0)
             ON CONFLICT(conversation) DO UPDATE SET title = excluded.title",
            params![id, title, now as i64],
        ).map(|_| ()).map_err(|e| e.to_string())
    }
}
