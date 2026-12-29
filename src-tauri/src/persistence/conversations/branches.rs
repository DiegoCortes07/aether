//! Copy a saved prefix into an independent chat. Chat IDs, transcript row IDs,
//! pins, and both ends of tool exchanges are remapped in one transaction.
//! No native cursor, action checkpoint, credential or pending grant is copied.
use super::*;
use std::collections::HashMap;

pub(crate) struct ConversationBranch {
    pub id: String,
    pub parent_id: Option<String>,
    pub message: Option<usize>,
}

impl Memory {
    pub(crate) fn conversation_fork(&self, source: &str, through: i64, child: &str, now: u64) -> Result<String, String> {
        self.copy_conversation_prefix(source, Some(through), child, now)
    }

    pub(crate) fn conversation_clone(&self, source: &str, child: &str, now: u64) -> Result<String, String> {
        self.copy_conversation_prefix(source, None, child, now)
    }

    fn copy_conversation_prefix(&self, source: &str, cutoff: Option<i64>, child: &str, now: u64) -> Result<String, String> {
        if source == child || child.is_empty() { return Err("la conversación nueva debe tener otro id".into()); }
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let exists = |id: &str| tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM aether_conversations WHERE conversation=?1)
             OR EXISTS(SELECT 1 FROM aether_conversation_turns WHERE conversation=?1)", [id], |r| r.get::<_, bool>(0)
        ).map_err(|e| e.to_string());
        if !exists(source)? || exists(child)? { return Err("origen inexistente o destino ya ocupado".into()); }
        let excluded: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM aether_purpose_exclusions WHERE conversation=?1)",
            [source], |r| r.get(0)).map_err(|e| e.to_string())?;
        if excluded { return Err("la conversación está excluida".into()); }

        // Stream source text through SQLite instead of holding an unbounded
        // transcript or every image in memory. Only row IDs need a map.
        let mut mapped = HashMap::new();
        let mut pin_mapped = HashMap::new();
        let mut last = None;
        {
            let mut select = tx.prepare(
                "SELECT id, role, EXISTS(SELECT 1 FROM aether_context_withheld WHERE turn_id=id)
                 FROM aether_conversation_turns
                 WHERE conversation=?1 AND id<=?2 ORDER BY id"
            ).map_err(|e| e.to_string())?;
            let mut insert = tx.prepare(
                "INSERT INTO aether_conversation_turns(conversation,ts,role,text)
                 SELECT ?1,ts,role,text FROM aether_conversation_turns WHERE id=?2"
            ).map_err(|e| e.to_string())?;
            let mut rows = select.query(params![source, cutoff.unwrap_or(i64::MAX)]).map_err(|e| e.to_string())?;
            while let Some(row) = rows.next().map_err(|e| e.to_string())? {
                let old: i64 = row.get(0).map_err(|e| e.to_string())?;
                let withheld: bool = row.get(2).map_err(|e| e.to_string())?;
                insert.execute(params![child, old]).map_err(|e| e.to_string())?;
                let new_id = tx.last_insert_rowid();
                tx.execute("INSERT INTO aether_context_withheld SELECT ?2 FROM aether_context_withheld WHERE turn_id=?1",
                    params![old, new_id]).map_err(|e| e.to_string())?;
                tx.execute("INSERT INTO aether_context_origins SELECT root,?2 FROM aether_context_origins WHERE turn_id=?1",
                    params![old, new_id]).map_err(|e| e.to_string())?;
                if row.get::<_, String>(1).map_err(|e| e.to_string())? == "user" {
                    super::super::chat_media::copy_turn(&tx, old, new_id).map_err(|e| e.to_string())?;
                }
                mapped.insert(old, new_id);
                if !withheld { pin_mapped.insert(old, new_id); }
                last = Some(old);
            }
        }
        if cutoff.is_some() && cutoff != last { return Err("el mensaje no pertenece a esa conversación".into()); }
        let now = now as i64;
        tx.execute("INSERT INTO aether_conversations(conversation,created_at,opened_at) VALUES (?1,?2,?2)",
            params![child, now]).map_err(|e| e.to_string())?;
        tx.execute("INSERT INTO aether_chat_branches(child,parent,through_turn,message_number) VALUES (?1,?2,?3,?4)",
            params![child, source, last, mapped.len() as i64]).map_err(|e| e.to_string())?;

        // Copy only complete pairs. Preserve their existing policy fingerprints.
        {
            let mut select = tx.prepare(
                "SELECT user_turn, answer_turn FROM aether_chat_events e
                 JOIN aether_conversation_turns t ON t.id=e.user_turn
                 WHERE t.conversation=?1 AND t.id<=?2"
            ).map_err(|e| e.to_string())?;
            let mut copy = tx.prepare(
                "INSERT INTO aether_chat_events(user_turn,answer_turn,scope,requested,answered,effort,reads)
                 SELECT ?1,?2,scope,requested,answered,effort,reads FROM aether_chat_events WHERE user_turn=?3"
            ).map_err(|e| e.to_string())?;
            let mut journal = tx.prepare(
                "INSERT INTO aether_session_records(user_turn,steps,input_tokens)
                 SELECT ?1,steps,input_tokens FROM aether_session_records WHERE user_turn=?2"
            ).map_err(|e| e.to_string())?;
            let pairs = select.query_map(params![source, last], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
                .map_err(|e| e.to_string())?;
            for pair in pairs {
                let (user, answer) = pair.map_err(|e| e.to_string())?;
                if let (Some(new_user), Some(new_answer)) = (mapped.get(&user), mapped.get(&answer)) {
                    copy.execute(params![new_user, new_answer, user]).map_err(|e| e.to_string())?;
                    journal.execute(params![new_user, user]).map_err(|e| e.to_string())?;
                }
            }
        }
        let memory: Option<(String, String)> = tx.query_row(
            "SELECT summary,pins FROM aether_conversation_memory WHERE conversation=?1", [source],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ).optional().map_err(|e| e.to_string())?;
        if let Some((summary, pins)) = memory {
            let pins = crate::aether::branch_pins(&pins, &pin_mapped);
            // A whole-chat clone can keep the summary, but a historical
            // cutoff cannot prove which parts of it predate the fork.
            tx.execute("INSERT INTO aether_conversation_memory(conversation,summary,pins,updated_at) VALUES (?1,?2,?3,?4)",
                params![child, if cutoff.is_none() { &summary } else { "" }, pins, now]).map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(child.to_owned())
    }

    /// The recursive union includes a root that predates chat metadata. A
    /// repeated or cyclic edge cannot grow the set past the number of chats.
    pub(crate) fn conversation_branches(&self, id: &str) -> Result<Vec<ConversationBranch>, String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "WITH RECURSIVE related(id) AS (
               SELECT ?1
               UNION SELECT child FROM aether_chat_branches b JOIN related r ON b.parent=r.id
               UNION SELECT parent FROM aether_chat_branches b JOIN related r ON b.child=r.id
             ) SELECT r.id,b.parent,b.message_number FROM related r
               LEFT JOIN aether_chat_branches b ON b.child=r.id ORDER BY r.id"
        ).map_err(|e| e.to_string())?;
        let rows = stmt.query_map([id], |r| Ok(ConversationBranch {
            id: r.get(0)?, parent_id: r.get(1)?, message: r.get(2)?,
        })).map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())
    }

    /// Stable global numbering within the selected chat, not the 50-row UI
    /// viewport. Read short previews, never media or whole transcripts.
    pub(crate) fn fork_previews(&self, chat: &str) -> Result<Vec<AetherTurn>, String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id,ts,role,substr(text,1,120) FROM aether_conversation_turns WHERE conversation=?1 ORDER BY id"
        ).map_err(|e| e.to_string())?;
        let rows = stmt.query_map([chat], |r| Ok(AetherTurn {
            id: r.get(0)?, ts: r.get::<_, i64>(1)? as u64, role: r.get(2)?, text: r.get(3)?,
        })).map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())
    }
}
