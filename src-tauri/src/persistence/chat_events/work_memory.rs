//! Verifiable memory storage. A derived state or synthesis is a cache of rows
//! that exist: it is written only if the rows it was read from are unchanged,
//! and SQLite triggers delete it when any covered row is deleted.
use super::{Memory, ReadReceipt};
use rusqlite::{params, OptionalExtension};

const ROW_CHARS: i64 = 4000;
const RECALL_CHARS: i64 = 2000;
const STATE_MAX: usize = 64 * 1024;
const SYNTHESIS_MAX: usize = 8 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MemoryRow {
    pub id: i64,
    pub role: String,
    pub text: String,
}

/// What a derivation was read from: turns of the chat with id <= through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SourceRevision {
    pub through: i64,
    pub rows: i64,
}

pub(crate) struct SynthesisRecord {
    pub first_turn: i64,
    pub last_turn: i64,
    pub kept_turn: i64,
    pub previous: Option<i64>,
    pub text: String,
    pub sources: Vec<i64>,
    pub mode: String,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub elapsed_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StoredSynthesis {
    pub id: i64,
    pub first_turn: i64,
    pub last_turn: i64,
    pub text: String,
    pub sources: Vec<i64>,
    pub provider: Option<String>,
    pub model: Option<String>,
}

impl Memory {
    /// One consistent read: rows after<id<=through plus the revision of `through`.
    /// Each user row is followed by up to three evidence rows (same id) from the
    /// read receipts recorded under this scope.
    pub(crate) fn memory_rows(&self, chat: &str, scope: u64, after: i64, through: i64, limit: usize)
        -> Option<(Vec<MemoryRow>, SourceRevision)>
    {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT t.id, t.role, substr(t.text,1,?5), e.reads FROM aether_conversation_turns t
             LEFT JOIN aether_chat_events e ON t.role='user' AND e.user_turn=t.id AND e.scope=?4
             WHERE t.conversation=?1 AND t.id>?2 AND t.id<=?3 ORDER BY t.id LIMIT ?6"
        ).ok()?;
        let mut found = stmt.query(params![chat, after, through, scope as i64, ROW_CHARS, limit as i64]).ok()?;
        let mut rows = Vec::new();
        while let Some(row) = found.next().ok()? {
            let id: i64 = row.get(0).ok()?;
            rows.push(MemoryRow { id, role: row.get(1).ok()?, text: row.get(2).ok()? });
            if let Some(reads) = row.get::<_, Option<String>>(3).ok()? {
                if let Ok(receipts) = serde_json::from_str::<Vec<ReadReceipt>>(&reads) {
                    for r in receipts.iter().take(3) {
                        rows.push(MemoryRow { id, role: "evidence".into(), text: format!("{} {}: {}", r.tool, r.source, r.outcome) });
                    }
                }
            }
        }
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM aether_conversation_turns WHERE conversation=?1 AND id<=?2",
            params![chat, through], |r| r.get(0),
        ).ok()?;
        Some((rows, SourceRevision { through, rows: count }))
    }

    pub(crate) fn work_state_load(&self, chat: &str, scope: u64, version: u32) -> Option<(i64, String)> {
        self.conn.lock().unwrap().query_row(
            "SELECT through_turn, state FROM aether_work_state WHERE conversation=?1 AND scope=?2 AND schema_version=?3",
            params![chat, scope as i64, version], |r| Ok((r.get(0)?, r.get(1)?)),
        ).optional().ok()?
    }

    /// Refused when a row up to `revision.through` was deleted since it was read.
    pub(crate) fn work_state_store(&self, chat: &str, scope: u64, version: u32, json: &str, revision: &SourceRevision, now: u64) -> bool {
        if json.len() > STATE_MAX { return false; }
        self.conn.lock().unwrap().execute(
            "INSERT INTO aether_work_state(conversation,scope,schema_version,through_turn,state,updated_at)
             SELECT ?1,?2,?3,?4,?5,?7 WHERE EXISTS(
                SELECT 1 FROM aether_conversation_turns WHERE conversation=?1 AND id=?4)
             AND (SELECT COUNT(*) FROM aether_conversation_turns WHERE conversation=?1 AND id<=?4)=?6
             ON CONFLICT(conversation,scope) DO UPDATE SET schema_version=excluded.schema_version,
               through_turn=excluded.through_turn, state=excluded.state, updated_at=excluded.updated_at",
            params![chat, scope as i64, version, revision.through, json, revision.rows, now as i64],
        ).is_ok_and(|n| n == 1)
    }

    pub(crate) fn turn_text(&self, chat: &str, id: i64) -> Option<String> {
        self.conn.lock().unwrap().query_row(
            "SELECT text FROM aether_conversation_turns WHERE conversation=?1 AND id=?2", params![chat, id], |r| r.get(0),
        ).optional().ok()?
    }

    /// User and assistant rows before `before`, newest first.
    pub(crate) fn recall_rows(&self, chat: &str, before: i64, limit: usize) -> Vec<MemoryRow> {
        let conn = self.conn.lock().unwrap();
        let Ok(mut stmt) = conn.prepare(
            "SELECT id, role, substr(text,1,?3) FROM aether_conversation_turns
             WHERE conversation=?1 AND id<?2 AND role IN ('user','aether') ORDER BY id DESC LIMIT ?4"
        ) else { return Vec::new() };
        let Ok(rows) = stmt.query_map(params![chat, before, RECALL_CHARS, limit as i64], |r| Ok(MemoryRow {
            id: r.get(0)?, role: r.get(1)?, text: r.get(2)?,
        })) else { return Vec::new() };
        rows.filter_map(Result::ok).collect()
    }

    /// Stores a validated synthesis; `None` when stale, out of range or too large.
    pub(crate) fn synthesis_store(&self, chat: &str, scope: u64, version: u32, rec: &SynthesisRecord, revision: &SourceRevision, now: u64) -> Option<i64> {
        if rec.text.len() > SYNTHESIS_MAX || rec.first_turn > rec.last_turn || rec.last_turn > revision.through { return None; }
        let sources = serde_json::to_string(&rec.sources).ok()?;
        let conn = self.conn.lock().unwrap();
        let n = conn.execute(
            "INSERT INTO aether_memory_syntheses(conversation,scope,schema_version,first_turn,last_turn,kept_turn,source_rows,
                previous,text,sources,mode,provider,model,input_tokens,output_tokens,elapsed_ms,status,created_at)
             SELECT ?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,'valid',?17 WHERE EXISTS(
                SELECT 1 FROM aether_conversation_turns WHERE conversation=?1 AND id=?18)
             AND (SELECT COUNT(*) FROM aether_conversation_turns WHERE conversation=?1 AND id<=?18)=?7",
            params![chat, scope as i64, version, rec.first_turn, rec.last_turn, rec.kept_turn, revision.rows,
                rec.previous, rec.text, sources, rec.mode, rec.provider, rec.model,
                rec.input_tokens.and_then(|n| i64::try_from(n).ok()), rec.output_tokens.and_then(|n| i64::try_from(n).ok()),
                i64::try_from(rec.elapsed_ms).unwrap_or(i64::MAX), now as i64, revision.through],
        ).ok()?;
        (n == 1).then(|| conn.last_insert_rowid())
    }

    /// Records a rejected attempt. Never carries generated text.
    pub(crate) fn synthesis_discard(&self, chat: &str, scope: u64, version: u32, first_turn: i64, last_turn: i64,
        reason: &str, provider: Option<&str>, model: Option<&str>, elapsed_ms: u64, now: u64) -> bool
    {
        self.conn.lock().unwrap().execute(
            "INSERT INTO aether_memory_syntheses(conversation,scope,schema_version,first_turn,last_turn,kept_turn,source_rows,
                previous,text,sources,mode,provider,model,input_tokens,output_tokens,elapsed_ms,status,discard_reason,created_at)
             VALUES (?1,?2,?3,?4,?5,?5,0,NULL,'','[]','discarded',?6,?7,NULL,NULL,?8,'discarded',?9,?10)",
            params![chat, scope as i64, version, first_turn, last_turn, provider, model,
                i64::try_from(elapsed_ms).unwrap_or(i64::MAX), reason, now as i64],
        ).is_ok_and(|n| n == 1)
    }

    /// The last turn a rejected attempt covered: new material is counted from there so a failing provider is not asked every turn.
    pub(crate) fn synthesis_last_discard(&self, chat: &str, scope: u64, version: u32) -> i64 {
        self.conn.lock().unwrap().query_row(
            "SELECT COALESCE(MAX(last_turn),0) FROM aether_memory_syntheses
             WHERE conversation=?1 AND scope=?2 AND schema_version=?3 AND status='discarded'
               AND EXISTS(SELECT 1 FROM aether_conversation_turns t WHERE t.conversation=?1 AND t.id=last_turn)",
            params![chat, scope as i64, version], |r| r.get(0),
        ).unwrap_or(0)
    }

    pub(crate) fn syntheses_valid(&self, chat: &str, scope: u64, version: u32, through: i64) -> Vec<StoredSynthesis> {
        let conn = self.conn.lock().unwrap();
        let Ok(mut stmt) = conn.prepare(
            "SELECT id, first_turn, last_turn, text, sources, provider, model FROM aether_memory_syntheses
             WHERE conversation=?1 AND scope=?2 AND schema_version=?3 AND status='valid' AND last_turn<=?4
             ORDER BY first_turn, id"
        ) else { return Vec::new() };
        let Ok(rows) = stmt.query_map(params![chat, scope as i64, version, through], |r| Ok(StoredSynthesis {
            id: r.get(0)?, first_turn: r.get(1)?, last_turn: r.get(2)?, text: r.get(3)?,
            sources: serde_json::from_str(&r.get::<_, String>(4)?).unwrap_or_default(),
            provider: r.get(5)?, model: r.get(6)?,
        })) else { return Vec::new() };
        rows.filter_map(Result::ok).collect()
    }

    /// (valid, discarded, input tokens, output tokens) for measurement.
    #[cfg_attr(not(test), allow(dead_code))] // measurement only
    pub(crate) fn synthesis_stats(&self, chat: &str, scope: u64) -> (u64, u64, u64, u64) {
        self.conn.lock().unwrap().query_row(
            "SELECT COALESCE(SUM(status='valid'),0), COALESCE(SUM(status='discarded'),0),
                    COALESCE(SUM(input_tokens),0), COALESCE(SUM(output_tokens),0)
             FROM aether_memory_syntheses WHERE conversation=?1 AND scope=?2",
            params![chat, scope as i64],
            |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64, r.get::<_, i64>(2)? as u64, r.get::<_, i64>(3)? as u64)),
        ).unwrap_or_default()
    }
}
