//! Projection provenance. A visible transcript is not a standing instruction
//! to reuse its contents. Discard derived caches, never the user's history.
use super::*;

fn invalidate(conn: &Connection, chat: &str, all: bool) -> rusqlite::Result<()> {
    for sql in [
        "DELETE FROM aether_chat_sessions WHERE conversation=?1",
        "DELETE FROM aether_compaction_state WHERE conversation=?1",
        "DELETE FROM aether_work_state WHERE conversation=?1",
        "DELETE FROM aether_memory_syntheses WHERE conversation=?1",
    ] { conn.execute(sql, [chat])?; }
    // The extractive summary does not carry per-sentence provenance.
    // Pinned facts are independent, except when the whole chat opted out.
    conn.execute("UPDATE aether_conversation_memory SET summary='', pins=CASE WHEN ?2 THEN '[]' ELSE pins END
        WHERE conversation=?1", params![chat, all])?;
    Ok(())
}

/// Before deleting turns from `chat` (`/undo` from `Some(id)` or `/clear` for `None`),
/// retire every purpose root created or contributed to by those turns so other chats
/// stop replaying withdrawn facts in their history, summaries, or provider cursors.
pub(in crate::persistence) fn retire_turns(conn: &Connection, chat: &str, from_id: Option<i64>) -> Result<(), String> {
    let min_id = from_id.unwrap_or(i64::MIN);
    let rows = (|| -> rusqlite::Result<Vec<i64>> {
        let mut stmt = conn.prepare(
            "SELECT DISTINCT root FROM (
                SELECT p.root AS root FROM aether_purposes p
                JOIN aether_conversation_turns t ON t.id=p.root
                WHERE t.conversation=?1 AND t.id>=?2
                UNION
                SELECT n.root AS root FROM aether_purpose_parts n
                JOIN aether_conversation_turns t ON t.id=n.user_turn
                WHERE t.conversation=?1 AND t.id>=?2
                UNION
                SELECT e.root AS root FROM aether_purpose_entries e
                JOIN aether_conversation_turns t ON t.id=e.source_turn
                WHERE t.conversation=?1 AND t.id>=?2
                UNION
                SELECT e.root AS root FROM aether_purpose_entries e
                JOIN aether_conversation_turns t ON t.id=e.changed_by_turn
                WHERE t.conversation=?1 AND t.id>=?2
                UNION
                SELECT d.root AS root FROM aether_purpose_deps d
                JOIN aether_conversation_turns t ON t.id=d.source_turn
                WHERE t.conversation=?1 AND t.id>=?2
            )",
        )?;
        let roots = stmt.query_map(params![chat, min_id], |row| row.get(0))?;
        roots.collect()
    })().map_err(|e| e.to_string())?;
    for root in rows { retire(conn, root).map_err(|e| e.to_string())?; }
    Ok(())
}

pub(super) fn exclude(conn: &Connection, chat: &str) -> Result<(), String> {
    retire_turns(conn, chat, None)?;
    conn.execute("DELETE FROM aether_context_origins WHERE turn_id IN
        (SELECT id FROM aether_conversation_turns WHERE conversation=?1)", [chat]).map_err(|e| e.to_string())?;
    conn.execute("INSERT OR IGNORE INTO aether_context_withheld SELECT id FROM aether_conversation_turns
        WHERE conversation=?1", [chat]).map_err(|e| e.to_string())?;
    invalidate(conn, chat, true).map_err(|e| e.to_string())
}

/// An exchange can include a quotation, a model paraphrase, or a summary of
/// several slots. Withdraw those exchanges as units; the other facets remain
/// available in the current, authoritative purpose and through the read tool.
pub(super) fn retire(conn: &Connection, root: i64) -> rusqlite::Result<()> {
    let mut stmt = conn.prepare("SELECT DISTINCT t.conversation FROM aether_context_origins o
        JOIN aether_conversation_turns t ON t.id=o.turn_id WHERE o.root=?1")?;
    let chats: Vec<String> = stmt.query_map([root], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    conn.execute("INSERT OR IGNORE INTO aether_context_withheld
        SELECT a.id FROM aether_context_origins o
        JOIN aether_conversation_turns u ON u.id=o.turn_id
        JOIN aether_conversation_turns a ON a.conversation=u.conversation AND a.id>=u.id
          AND a.id<COALESCE((SELECT MIN(n.id) FROM aether_conversation_turns n
              WHERE n.conversation=u.conversation AND n.id>u.id AND n.role='user'),9223372036854775807)
        WHERE o.root=?1", [root])?;
    conn.execute("DELETE FROM aether_context_origins WHERE root=?1", [root])?;
    for chat in chats { invalidate(conn, &chat, false)?; }
    Ok(())
}

pub(super) fn revise(conn: &Connection, item: &Purpose) -> rusqlite::Result<bool> {
    let mut changed = item.forget
        || !item.forget_entries.is_empty()
        || matches!(item.get("state"), Some("done" | "cancelled"))
        || matches!(item.status.as_str(), "completed" | "abandoned" | "superseded" | "lifted");
    if !changed {
        changed = conn.query_row("SELECT restricted<>?2 OR project IS NOT ?3 OR status<>?4 FROM aether_purposes WHERE root=?1",
            params![item.id, item.restricted, item.project, item.status], |r| r.get(0))?;
    }
    if !changed {
        let mut stmt = conn.prepare("SELECT slot,body FROM aether_purpose_parts WHERE root=?1")?;
        let mut rows = stmt.query([item.id])?;
        while let Some(row) = rows.next()? {
            let key: String = row.get(0)?;
            if matches!(key.as_str(), "cursor" | "offer" | "notify" | "after" | "mute") { continue; }
            if item.get(&key) != Some(row.get::<_, String>(1)?.as_str()) {
                changed = true;
                break;
            }
        }
    }
    if changed { retire(conn, item.id)?; }
    Ok(changed)
}

pub(super) fn link(conn: &Connection, root: i64, turn: i64) -> rusqlite::Result<usize> {
    conn.execute("INSERT OR IGNORE INTO aether_context_origins(root,turn_id) VALUES(?1,?2)", params![root, turn])
}

/// Local controls and notices are rendered in the chat. They never become a
/// second, independently indexed copy of an old answer or a new instruction.
pub(super) fn display(conn: &Connection, chat: &str, text: &str, now: u64) -> Result<(), String> {
    let id = Memory::insert_named_turn(conn, chat, "aether", text, now)?;
    conn.execute("INSERT INTO aether_context_withheld VALUES(?1)", [id]).map_err(|e| e.to_string())?;
    Ok(())
}

impl Memory {
    /// Only the enclosing chat commit records provenance. A tool call itself
    /// is read-only: it cannot change focus, acknowledge a signal or edit facts.
    pub(crate) fn link_purpose_projection(&self, scope: &Scope, turn: i64,
        roots: &std::collections::BTreeSet<i64>) -> Result<(), String> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        if !scope.valid() || excluded(&tx, &scope.chat)? { return Err(CHANGED.into()); }
        user_turn(&tx, &scope.chat, turn)?;
        let sql = format!("INSERT OR IGNORE INTO aether_context_origins(root,turn_id)
            SELECT p.root,?6 FROM aether_purposes p JOIN aether_conversation_turns t ON t.id=p.root
            WHERE {VISIBLE} AND p.root=?5");
        for root in roots {
            tx.execute(&sql, params![scope.family,scope.chat,scope.project,scope.overview,root,turn])
                .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())
    }

    pub(crate) fn purpose_reply(&self, chat: &str, text: &str, now: u64) -> Result<(), String> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        display(&tx, chat, text, now)?;
        tx.commit().map_err(|e| e.to_string())
    }
}
