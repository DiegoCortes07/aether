//! Persisted verification receipts on Memory's shared connection: one bounded, masked row per verify run.
//! Same privacy rules as the agent digest store: every free-text field is redacted before it is capped,
//! rejected input never changes stored rows, and nothing here keeps a log, a diff or a conversation body.
// No production caller until P2-6 wires the verify flow; the tests exercise every item.
#![allow(dead_code)]
use super::agent_digest::{finish_redacted, store_redact, valid_identity};
use super::Memory;
use crate::assistant::norm;
use rusqlite::params;
use serde::Serialize;

pub use super::agent_digest::{COMMAND_CHARS, EXCERPT_CHARS, IDENTITY_CHARS};

pub const INVALID_INPUT: &str = "Invalid verify receipt";
const UNAVAILABLE: &str = "Verify receipt store unavailable";
/// Fixed, closed verdict vocabulary; anything else is INVALID_INPUT.
pub const VERDICTS: [&str; 5] = ["passed", "failed", "not_run", "unavailable", "timeout"];
pub const INTEGRITY_CHARS: usize = 400;
pub const FINGERPRINT_CHARS: usize = 128;
pub const MAX_QUERY_ROWS: usize = 200;

/// Where the receipt came from: a kind label plus an opaque reference, never a path or a transcript.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceiptSource {
    pub kind: String,
    pub reference: String,
}

/// One verify run as the caller reports it. Validated as a whole before any write or pruning.
#[derive(Clone, Debug, Default)]
pub struct ReceiptInput {
    pub session_id: String,
    pub agent: String,
    pub project: String,
    /// `None` or a 40/64 character lowercase hex commit id.
    pub head: Option<String>,
    /// Opaque tree fingerprint: lowercase hexadecimal (a hash, never free text), at most FINGERPRINT_CHARS.
    pub fingerprint: String,
    pub command: String,
    pub verdict: String,
    pub exit_code: Option<i64>,
    /// Must fit i64 (SQLite's integer range); larger values are INVALID_INPUT.
    pub duration_ms: u64,
    /// Must fit i64 when present; larger values are INVALID_INPUT.
    pub test_count: Option<u64>,
    /// Compact text such as `tests_touched=0;inputs=1;outside=2;partial=false`.
    pub integrity: String,
    pub excerpt: String,
    pub source: ReceiptSource,
}

/// A stored receipt, already masked and normalized (project is `norm`-alized).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceiptRow {
    pub id: i64,
    pub created_ms: u64,
    pub session_id: String,
    pub agent: String,
    pub project: String,
    pub head: Option<String>,
    pub fingerprint: String,
    pub command: String,
    pub verdict: String,
    pub exit_code: Option<i64>,
    pub duration_ms: u64,
    pub test_count: Option<u64>,
    pub integrity: String,
    pub excerpt: String,
    pub source: ReceiptSource,
}

/// Retention applied by successful inserts only: keep at most `max_rows` newest rows, and drop rows
/// strictly older than `max_age_ms` (a row exactly `max_age_ms` old is kept).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReceiptPolicy {
    pub max_rows: u64,
    pub max_age_ms: u64,
}
impl Default for ReceiptPolicy {
    fn default() -> Self { Self { max_rows: 2_000, max_age_ms: 90 * 24 * 60 * 60 * 1_000 } }
}

/// Narrowing filter: every field only narrows. The project is compared after `norm`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReceiptFilter<'a> {
    pub session_id: Option<&'a str>,
    pub project: Option<&'a str>,
}

impl Memory {
    /// Validates, masks, stores and prunes atomically; returns the new row id.
    pub fn verify_receipt_insert(&self, input: &ReceiptInput, now_ms: u64, policy: ReceiptPolicy) -> Result<i64, String> {
        validate(input, now_ms, policy)?;
        // Redact whole values before flattening or capping, so a cap can never leave a key prefix behind.
        let command = finish_redacted(&store_redact(&input.command), COMMAND_CHARS);
        let excerpt = finish_redacted(&store_redact(&input.excerpt), EXCERPT_CHARS);
        let integrity = finish_redacted(&store_redact(&input.integrity), INTEGRITY_CHARS);
        let project = masked_project(&input.project);
        let cutoff = now_ms.saturating_sub(policy.max_age_ms) as i64;
        let mut conn = self.conn.lock().map_err(|_| UNAVAILABLE.to_owned())?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|_| UNAVAILABLE.to_owned())?;
        tx.execute(
            "INSERT INTO verify_receipts (created_ms,session_id,agent,project,head,fingerprint,command,verdict,exit_code,duration_ms,test_count,integrity,excerpt,source_kind,source_ref)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
            params![now_ms as i64, input.session_id, input.agent, project, input.head, input.fingerprint,
                command, input.verdict, input.exit_code, input.duration_ms as i64, input.test_count.map(|n| n as i64),
                integrity, excerpt, input.source.kind, input.source.reference],
        ).map_err(|_| UNAVAILABLE.to_owned())?;
        let id = tx.last_insert_rowid();
        // Strictly older only: a row exactly max_age_ms old is kept.
        tx.execute("DELETE FROM verify_receipts WHERE created_ms < ?1", [cutoff])
            .map_err(|_| UNAVAILABLE.to_owned())?;
        tx.execute(
            "DELETE FROM verify_receipts WHERE id IN (SELECT id FROM verify_receipts ORDER BY created_ms DESC, id DESC LIMIT -1 OFFSET ?1)",
            [policy.max_rows as i64],
        ).map_err(|_| UNAVAILABLE.to_owned())?;
        // A receipt dated so far back that the retention just removed it was never stored: say so instead of returning its id.
        let kept: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM verify_receipts WHERE id = ?1)", [id], |r| r.get(0)).map_err(|_| UNAVAILABLE.to_owned())?;
        if !kept {
            return Err(INVALID_INPUT.to_owned());
        }
        tx.commit().map_err(|_| UNAVAILABLE.to_owned())?;
        Ok(id)
    }

    /// Newest first (created_ms, then id), `limit` clamped to 1..=MAX_QUERY_ROWS. An open read (no session id) leaves
    /// out hidden or deleted agents; naming the exact session id still reads it.
    pub fn verify_receipts(&self, filter: ReceiptFilter<'_>, limit: usize) -> Result<Vec<ReceiptRow>, String> {
        self.receipts_query(filter, limit, filter.session_id.is_none())
    }

    fn receipts_query(&self, filter: ReceiptFilter<'_>, limit: usize, skip_hidden: bool) -> Result<Vec<ReceiptRow>, String> {
        if filter.session_id.is_some_and(|id| !valid_identity(id))
            || filter.project.is_some_and(|p| !valid_project(p))
        { return Err(INVALID_INPUT.into()); }
        let project = filter.project.map(masked_project);
        let conn = self.conn.lock().map_err(|_| UNAVAILABLE.to_owned())?;
        let hidden = if skip_hidden { format!(" AND {}", super::agent_digest::NOT_HIDDEN) } else { String::new() };
        let mut stmt = conn.prepare(&format!(
            "SELECT {ROW_COLUMNS} FROM verify_receipts WHERE (?1 IS NULL OR session_id = ?1) AND (?2 IS NULL OR project = ?2){hidden} ORDER BY created_ms DESC, id DESC LIMIT ?3",
        )).map_err(|_| UNAVAILABLE.to_owned())?;
        let mapped = stmt.query_map(params![filter.session_id, project, limit.clamp(1, MAX_QUERY_ROWS) as i64], row_from)
            .map_err(|_| UNAVAILABLE.to_owned())?;
        mapped.collect::<rusqlite::Result<Vec<_>>>().map_err(|_| UNAVAILABLE.to_owned())
    }

    /// The newest receipt of a project (compared after `norm`), or `None`.
    pub fn verify_receipt_last_for_project(&self, project: &str) -> Result<Option<ReceiptRow>, String> {
        // The project's verification fact for the gate: it does not depend on whether an agent is shown.
        Ok(self.receipts_query(ReceiptFilter { session_id: None, project: Some(project) }, 1, false)?.into_iter().next())
    }

    /// Deletes every receipt; secure_delete, VACUUM and WAL truncation leave no row bytes in the database files.
    pub fn verify_receipts_clear(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| UNAVAILABLE.to_owned())?;
        conn.execute_batch("DELETE FROM verify_receipts; VACUUM;")
            .map_err(|_| UNAVAILABLE.to_owned())?;
        super::checkpoint_wal_truncate(&conn).map_err(|_| UNAVAILABLE.to_owned())
    }

    pub fn verify_receipts_count(&self) -> Result<u64, String> {
        let conn = self.conn.lock().map_err(|_| UNAVAILABLE.to_owned())?;
        conn.query_row("SELECT COUNT(*) FROM verify_receipts", [], |r| r.get::<_, i64>(0))
            .ok().and_then(|n| u64::try_from(n).ok()).ok_or_else(|| UNAVAILABLE.to_owned())
    }
}

/// Column order consumed by `row_from`.
const ROW_COLUMNS: &str = "id,created_ms,session_id,agent,project,head,fingerprint,command,verdict,exit_code,duration_ms,test_count,integrity,excerpt,source_kind,source_ref";

/// Projects are paths, so `/`, `\` and `:` are fine; they only need to be bounded and single-line.
fn valid_project(p: &str) -> bool {
    !p.is_empty() && p.chars().count() <= IDENTITY_CHARS && !p.chars().any(|c| c.is_control())
}

/// Masked before it is stored or compared, so a key planted in a path is neither saved nor echoed,
/// and the same spelling still finds its own row.
pub(crate) fn masked_project(p: &str) -> String {
    norm(&finish_redacted(&store_redact(p), IDENTITY_CHARS))
}

fn validate(input: &ReceiptInput, now_ms: u64, policy: ReceiptPolicy) -> Result<(), String> {
    let fits = |n: u64| i64::try_from(n).is_ok();
    let head_ok = input.head.as_deref().map_or(true, |h| {
        matches!(h.len(), 40 | 64) && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    });
    if !valid_identity(&input.session_id) || !valid_identity(&input.agent) || !valid_project(&input.project)
        || !valid_identity(&input.source.kind) || !valid_identity(&input.source.reference)
        || input.fingerprint.is_empty() || input.fingerprint.len() > FINGERPRINT_CHARS
        || !input.fingerprint.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        || !head_ok || !VERDICTS.contains(&input.verdict.as_str())
        || !fits(input.duration_ms) || input.test_count.is_some_and(|n| !fits(n))
        || !fits(now_ms) || policy.max_rows == 0 || !fits(policy.max_rows) || !fits(policy.max_age_ms)
    { return Err(INVALID_INPUT.into()); }
    Ok(())
}

fn row_from(r: &rusqlite::Row<'_>) -> rusqlite::Result<ReceiptRow> {
    // Malformed persisted values fail closed with a fixed public error, not a partial result.
    let invalid = || rusqlite::Error::InvalidQuery;
    let unsigned = |i: usize| -> rusqlite::Result<u64> { u64::try_from(r.get::<_, i64>(i)?).map_err(|_| invalid()) };
    Ok(ReceiptRow {
        id: r.get(0)?, created_ms: unsigned(1)?, session_id: r.get(2)?, agent: r.get(3)?, project: r.get(4)?,
        head: r.get(5)?, fingerprint: r.get(6)?, command: r.get(7)?, verdict: r.get(8)?, exit_code: r.get(9)?,
        duration_ms: unsigned(10)?,
        test_count: r.get::<_, Option<i64>>(11)?.map(|n| u64::try_from(n).map_err(|_| invalid())).transpose()?,
        integrity: r.get(12)?, excerpt: r.get(13)?,
        source: ReceiptSource { kind: r.get(14)?, reference: r.get(15)? },
    })
}
