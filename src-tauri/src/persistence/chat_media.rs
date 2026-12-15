//! Locally retained image blocks for accepted named-chat user turns.

use crate::aether::images::{self, ImageInput};
use rusqlite::{params, Transaction};

#[derive(Debug)]
pub(crate) struct ChatImage {
    pub user_turn: i64,
    pub ordinal: usize,
    pub image: ImageInput,
}

/// Persist the visible user row and its already-validated bytes atomically. Paths are deliberately not accepted here.
impl super::Memory {
    pub(crate) fn insert_chat_turn_with_images(
        &self, conversation: &str, text: &str, ts: u64, images: &[ImageInput], ordinals: &[usize],
    ) -> Result<i64, String> {
        if images.is_empty() || images.len() > images::MAX_IMAGES || images.len() != ordinals.len()
            || ordinals.iter().any(|&n| n >= images::MAX_IMAGES) || ordinals.windows(2).any(|p| p[0] >= p[1])
            || images.iter().any(|image| image.bytes.is_empty() || image.bytes.len() as u64 > images::MAX_IMAGE_BYTES
                || images::sniff(&image.bytes) != Some(image.media_type))
            || images.iter().map(|image| image.bytes.len() as u64).sum::<u64>() > images::MAX_TOTAL_BYTES
        { return Err("invalid bounded chat media".into()); }

        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO aether_conversation_turns (conversation, ts, role, text) VALUES (?1, ?2, 'user', ?3)",
            params![conversation, ts as i64, crate::assistant::redact(text)],
        ).map_err(|e| e.to_string())?;
        let turn = tx.last_insert_rowid();
        for (ordinal, image) in ordinals.iter().zip(images) {
            tx.execute("INSERT INTO aether_chat_media(user_turn, ordinal, media_type, bytes) VALUES (?1, ?2, ?3, ?4)",
                params![turn, *ordinal as i64, image.media_type, image.bytes]).map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(turn)
    }

    /// One indexed read for the entire window, newest turn first. Limit the
    /// BLOBs before allocation, recheck the format and stop at the shared cap.
    pub(crate) fn chat_media_between(&self, chat: &str, first: i64, last: i64, count: usize, bytes: u64) -> rusqlite::Result<Vec<ChatImage>> {
        let mut out = Vec::new();
        if count == 0 || bytes == 0 { return Ok(out); }
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT t.id, m.ordinal, m.media_type, m.bytes FROM aether_chat_media m
             JOIN aether_conversation_turns t ON t.id=m.user_turn
             WHERE t.conversation=?1 AND t.role='user' AND t.id BETWEEN ?2 AND ?3
               AND m.ordinal>=0 AND m.ordinal<?4 AND length(m.bytes) BETWEEN 1 AND ?5
             ORDER BY t.id DESC, m.ordinal LIMIT ?6")?;
        let mut rows = stmt.query(params![chat, first, last, images::MAX_IMAGES as i64, images::MAX_IMAGE_BYTES as i64,
            count.min(images::MAX_IMAGES) as i64])?;
        let mut remaining = bytes.min(images::MAX_TOTAL_BYTES);
        while let Some(row) = rows.next()? {
            let bytes: Vec<u8> = row.get(3)?;
            let Some(media_type) = images::sniff(&bytes) else { continue };
            if media_type != row.get::<_, String>(2)? { continue; }
            if bytes.len() as u64 > remaining { break; }
            remaining -= bytes.len() as u64;
            out.push(ChatImage { user_turn: row.get(0)?, ordinal: row.get::<_, i64>(1)? as usize,
                image: ImageInput { media_type, bytes } });
        }
        Ok(out)
    }

    #[cfg(test)]
    pub(crate) fn chat_images(&self, chat: &str, user_turn: i64) -> rusqlite::Result<Vec<ImageInput>> {
        Ok(self.chat_media_between(chat, user_turn, user_turn, images::MAX_IMAGES, images::MAX_TOTAL_BYTES)?
            .into_iter().map(|m| m.image).collect())
    }
}

/// Copy image bytes while a branch's user-turn copy is inserted in its transaction.
pub(crate) fn copy_turn(tx: &Transaction<'_>, old: i64, new: i64) -> rusqlite::Result<()> {
    tx.execute("INSERT INTO aether_chat_media(user_turn, ordinal, media_type, bytes) SELECT ?2, ordinal, media_type, bytes FROM aether_chat_media WHERE user_turn=?1", params![old, new])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_turn_is_scoped_to_the_exact_user_row() {
        let memory = super::super::Memory::open_in_memory().unwrap();
        let image = crate::aether::images::ImageInput { media_type: "image/png", bytes: b"\x89PNG\r\n\x1a\nsynthetic".to_vec() };
        let id = memory.insert_chat_turn_with_images("chat-a", "picture", 1, &[image], &[0]).unwrap();
        let mut conn = memory.conn.lock().unwrap();
        conn.execute("INSERT INTO aether_conversation_turns(conversation,ts,role,text) VALUES('chat-b',1,'user','branch')", []).unwrap();
        let branch = conn.last_insert_rowid();
        let tx = conn.transaction().unwrap();
        copy_turn(&tx, id, branch).unwrap();
        tx.commit().unwrap();
        drop(conn);
        assert!(memory.chat_images("chat-b", id).unwrap().is_empty());
        assert_eq!(memory.chat_images("chat-a", id).unwrap(), memory.chat_images("chat-b", branch).unwrap());
        assert!(memory.conversation_clear_turns("chat-a").is_ok());
        assert!(memory.chat_images("chat-a", id).unwrap().is_empty());
        assert_eq!(memory.chat_images("chat-b", branch).unwrap().len(), 1);
    }
}
