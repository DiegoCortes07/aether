use super::Memory;
use rusqlite::{params, OptionalExtension};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ConversationMemory {
    pub summary: String,
    pub pins: String,
}

impl Memory {
    pub(crate) fn conversation_memory(&self, key: &str) -> ConversationMemory {
        self.conn.lock().unwrap().query_row(
            "SELECT summary, pins FROM aether_conversation_memory WHERE conversation = ?1",
            [key], |r| Ok(ConversationMemory { summary: r.get(0)?, pins: r.get(1)? }),
        ).optional().ok().flatten().unwrap_or_default()
    }

    pub(crate) fn conversation_memory_edit(&self, key: &str, now: u64, edit: impl FnOnce(&mut ConversationMemory)) -> Result<(), String> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let mut value = tx.query_row(
            "SELECT summary, pins FROM aether_conversation_memory WHERE conversation = ?1", [key],
            |r| Ok(ConversationMemory { summary: r.get(0)?, pins: r.get(1)? }),
        ).optional().map_err(|e| e.to_string())?.unwrap_or_default();
        edit(&mut value);
        tx.execute(
            "INSERT INTO aether_conversation_memory (conversation, summary, pins, updated_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(conversation) DO UPDATE SET summary=excluded.summary, pins=excluded.pins, updated_at=excluded.updated_at",
            params![key, value.summary, value.pins, now as i64],
        ).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    pub(crate) fn conversation_memory_copy(&self, from: &str, to: &str, now: u64) -> Result<(), String> {
        // The destination was just created by /compact. A single statement captures both fields.
        self.conn.lock().unwrap().execute(
            "INSERT INTO aether_conversation_memory (conversation, summary, pins, updated_at)
             SELECT ?2, summary, pins, ?3 FROM aether_conversation_memory WHERE conversation = ?1",
            params![from, to, now as i64],
        ).map(|_| ()).map_err(|e| e.to_string())
    }
}
