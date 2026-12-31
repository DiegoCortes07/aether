//! Bounded derived-tool facts on Memory's shared connection. No filesystem readers or ingestion.
use super::Memory;
use crate::agent_digest::extract::{Confidence, Record, Source};
use crate::assistant::{norm, redact};
use rusqlite::{params, params_from_iter, types::Value};

pub const INVALID_INPUT: &str = "Invalid agent evidence";
const UNAVAILABLE: &str = "Agent evidence store unavailable";
/// Hard read ceiling for the I-04 queries, independent of the store's row cap.
const MAX_QUERY_ROWS: usize = 1_000;
/// Default per-session row limit used by `Memory::agent_digest_status_batch` (matches `aether::EVIDENCE_MAX_LIMIT`).
pub const BATCH_PER_SESSION_LIMIT: usize = 50;
/// Column order consumed by `row_from`; every read of the store uses this exact list.
const ROW_COLUMNS: &str = "id,source,session_id,actor_id,call_id,sequence,timestamp_ms,command_head,exit_code,summary,error_excerpt,files_modified,confidence";
/// Failure evidence, and nothing else: an explicit nonzero exit, or a nonempty error excerpt.
/// Never copied from a value. Wrapped in one outer pair of parentheses so that joining it with
/// AND-ed narrowing clauses keeps its `OR` inside the group.
/// Rows of a session the user hid or deleted: left out of every open read (see hidden.rs).
pub(super) const NOT_HIDDEN: &str = "session_id NOT IN (SELECT session_id FROM hidden_agents)";
const FAILURE_CONDITION: &str = "((exit_code IS NOT NULL AND exit_code <> 0) OR error_excerpt <> '')";
pub const COMMAND_CHARS: usize = 120;
pub const EXCERPT_CHARS: usize = 300;
pub const FILE_CHARS: usize = 260;
pub const MAX_FILES: usize = 50;
pub const IDENTITY_CHARS: usize = 256;

/// An origin reference, not a transcript filename or a filesystem read capability.
/// Identity components must be nonempty, single-line opaque IDs, not paths or secrets.
/// Sequence is zero-based and must fit SQLite's signed integer range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourcePointer {
    pub source: Source,
    pub session_id: String,
    pub actor_id: Option<String>,
    pub call_id: Option<String>,
    pub sequence: u64,
}

/// No body/log/conversation parameter: callers can submit only extractor facts.
/// Record and pointer source/session/call must agree. Unknown source is not persistable.
#[derive(Clone, Debug)]
pub struct AgentDigestInput {
    pub pointer: SourcePointer,
    pub timestamp_ms: u64,
    pub record: Record,
}

/// Internal policy, validated with the whole input before any write/pruning/counter change.
/// Both fields must be positive and fit i64; retention arithmetic must not wrap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgentDigestPolicy {
    pub max_rows: u64,
    pub retention_ms: u64,
}
impl Default for AgentDigestPolicy {
    fn default() -> Self { Self { max_rows: 20_000, retention_ms: 30 * 24 * 60 * 60 * 1_000 } }
}

/// Bounded public read view for subsequent local lookups, never raw extractor bodies.
/// Stable row ID is also the future pagination tie-breaker; rejected/replayed inputs don't consume it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentDigestRow {
    pub id: i64,
    pub pointer: SourcePointer,
    pub timestamp_ms: u64,
    pub command_head: Option<String>,
    pub exit_code: Option<i64>,
    /// Generated from counts/explicit exit only, never copied from diagnostics or commands.
    pub summary: String,
    /// Errors then first trace lines, flattened/redacted together, capped at 300 Unicode chars.
    pub error_excerpt: String,
    pub files_modified: Vec<String>,
    pub confidence: Confidence,
}

/// Narrowing filter for the local read-only digest queries (I-04). Every field is optional and
/// `DigestFilter::all()` (also `Default`) reads the whole store. A filter value can only narrow:
/// an identity that matches no stream returns no rows instead of widening to everything, and a
/// source that is never persistable (`Source::Unknown`) matches no row rather than erroring.
/// Identities are opaque and validated with the same rules as the store; paths and credentials
/// are rejected with the fixed store error, never echoed back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DigestFilter<'a> {
    pub source: Option<Source>,
    pub session_id: Option<&'a str>,
    pub actor_id: Option<&'a str>,
    pub since_ms: Option<u64>,
    pub until_ms: Option<u64>,
}
impl<'a> DigestFilter<'a> {
    /// The unfiltered view: identical to `DigestFilter::default()`.
    pub fn all() -> Self { Self::default() }
}

#[derive(Default)]
pub(super) struct DigestPruneState {
    generation: Option<(i64, i64)>,
    row_count: u64,
    min_ts: Option<i64>,
}

impl Memory {
    pub(super) fn digest_prune_invalidate(&self) {
        self.digest_prune
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .generation = None;
    }

    /// Atomic insert + oldest-first cap/retention pruning, using the shared Memory connection.
    /// `now_ms` is caller-supplied; positive timestamps <= now, both fitting i64, are required.
    /// Retain the exact retention boundary (age <= retention_ms). Duplicate stream sequence is
    /// first-write-wins. All invalid input errors are fixed INVALID_INPUT, never an echoed value.
    pub fn agent_store_insert(
        &self,
        input: &AgentDigestInput,
        now_ms: u64,
        policy: AgentDigestPolicy,
    ) -> Result<(), String> {
        self.agent_store_insert_inner(input, now_ms, policy, || {})
    }

    #[cfg(test)]
    pub(super) fn agent_store_insert_after_commit(
        &self,
        input: &AgentDigestInput,
        now_ms: u64,
        policy: AgentDigestPolicy,
        after_commit: impl FnOnce(),
    ) -> Result<(), String> {
        self.agent_store_insert_inner(input, now_ms, policy, after_commit)
    }

    fn agent_store_insert_inner(
        &self,
        input: &AgentDigestInput,
        now_ms: u64,
        policy: AgentDigestPolicy,
        after_commit: impl FnOnce(),
    ) -> Result<(), String> {
        validate(input, now_ms, policy)?;
        let pointer = &input.pointer;
        let record = &input.record;
        let source = source_code(pointer.source).ok_or(INVALID_INPUT)?;
        let actor = pointer.actor_id.as_deref().unwrap_or("");
        // Redact whole values before normalizing, selecting trace lines or capping. No raw field
        // below this boundary is passed as a SQL parameter (validated identity is the exception).
        let command = record.command.as_ref().map(|s| finish_redacted(&store_redact(s), COMMAND_CHARS));
        let errors = record.errors.iter().map(|s| store_redact(s)).collect::<Vec<_>>();
        let traces = record.traces.iter().map(|s| {
            store_redact(s).lines().next().unwrap_or("").to_owned()
        }).collect::<Vec<_>>();
        let excerpt = finish_redacted(&errors.into_iter().chain(traces).collect::<Vec<_>>().join(" "), EXCERPT_CHARS);
        let files = record.files_modified.iter().take(MAX_FILES)
            .map(|s| finish_redacted(&norm(&store_redact(s)), FILE_CHARS)).collect::<Vec<_>>();
        let files = serde_json::to_string(&files).map_err(|_| UNAVAILABLE.to_owned())?;
        let exit = record.exit_code.map(|v| v.to_string()).unwrap_or_else(|| "unknown".into());
        let summary = if record.source == Source::Agy {
            format!("Step observation: errors {}; traces {}", record.errors.len(), record.traces.len())
        } else {
            format!("Tool evidence: exit {exit}; errors {}; traces {}; files {}",
                record.errors.len(), record.traces.len(), record.files_modified.len())
        };
        let confidence = confidence_code(record.confidence);
        let mut conn = self.conn.lock().map_err(|_| UNAVAILABLE.to_owned())?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|_| UNAVAILABLE.to_owned())?;
        // INSERT OR IGNORE with AUTOINCREMENT would still consume a sequence value. Checking under
        // this same connection lock/transaction makes duplicates true no-ops, even for row IDs.
        let exists: bool = {
            let mut stmt = tx.prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM agent_digest WHERE source=?1 AND session_id=?2 AND actor_id=?3 AND sequence=?4)",
            ).map_err(|_| UNAVAILABLE.to_owned())?;
            stmt.query_row(
                params![source, pointer.session_id, actor, pointer.sequence as i64],
                |r| r.get(0),
            )
            .map_err(|_| UNAVAILABLE.to_owned())?
        };
        if exists { return Ok(()); }
        let pre_generation = super::db_generation(&tx).map_err(|_| UNAVAILABLE.to_owned())?;
        let cached = {
            let state = self.digest_prune.lock().unwrap_or_else(|e| e.into_inner());
            (state.generation == Some(pre_generation)).then_some((state.row_count, state.min_ts))
        };
        let (mut row_count, mut min_ts) = match cached {
            Some(c) => c,
            None => {
                let mut stmt = tx
                    .prepare_cached("SELECT COUNT(*), MIN(timestamp_ms) FROM agent_digest")
                    .map_err(|_| UNAVAILABLE.to_owned())?;
                let (cnt, min_t): (i64, Option<i64>) = stmt
                    .query_row([], |r| Ok((r.get(0)?, r.get(1)?)))
                    .map_err(|_| UNAVAILABLE.to_owned())?;
                (u64::try_from(cnt).unwrap_or(0), min_t)
            }
        };
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO agent_digest (source,session_id,actor_id,call_id,sequence,timestamp_ms,command_head,exit_code,summary,error_excerpt,files_modified,confidence)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            ).map_err(|_| UNAVAILABLE.to_owned())?;
            stmt.execute(params![
                source,
                pointer.session_id,
                actor,
                pointer.call_id,
                pointer.sequence as i64,
                input.timestamp_ms as i64,
                command,
                record.exit_code,
                summary,
                excerpt,
                files,
                confidence,
            ])
            .map_err(|_| UNAVAILABLE.to_owned())?;
        }
        row_count += 1;
        let ts = input.timestamp_ms as i64;
        min_ts = Some(min_ts.map_or(ts, |m| m.min(ts)));
        // Strictly older only: the exact retention boundary is retained. Saturation supports early
        // clocks without wrapping to an enormous cutoff and accidentally deleting everything.
        let cutoff = now_ms.saturating_sub(policy.retention_ms) as i64;
        if min_ts.is_some_and(|m| m < cutoff) {
            let dropped = {
                let mut stmt = tx
                    .prepare_cached("DELETE FROM agent_digest WHERE timestamp_ms < ?1")
                    .map_err(|_| UNAVAILABLE.to_owned())?;
                stmt.execute([cutoff]).map_err(|_| UNAVAILABLE.to_owned())? as u64
            };
            row_count = row_count.saturating_sub(dropped);
            if dropped > 0 {
                let mut stmt = tx
                    .prepare_cached("SELECT MIN(timestamp_ms) FROM agent_digest")
                    .map_err(|_| UNAVAILABLE.to_owned())?;
                min_ts = stmt
                    .query_row([], |r| r.get(0))
                    .map_err(|_| UNAVAILABLE.to_owned())?;
            }
        }
        if row_count > policy.max_rows {
            // Reverse-scan the (timestamp_ms DESC, id DESC) covering index for only the exact excess rows
            // instead of walking `OFFSET max_rows` entries on every insert.
            let excess = (row_count - policy.max_rows).min(i64::MAX as u64) as i64;
            let dropped = {
                let mut stmt = tx.prepare_cached(
                    "DELETE FROM agent_digest WHERE id IN (SELECT id FROM agent_digest ORDER BY timestamp_ms ASC, id ASC LIMIT ?1)",
                ).map_err(|_| UNAVAILABLE.to_owned())?;
                stmt.execute([excess]).map_err(|_| UNAVAILABLE.to_owned())? as u64
            };
            row_count = row_count.saturating_sub(dropped);
            if dropped > 0 {
                let mut stmt = tx
                    .prepare_cached("SELECT MIN(timestamp_ms) FROM agent_digest")
                    .map_err(|_| UNAVAILABLE.to_owned())?;
                min_ts = stmt
                    .query_row([], |r| r.get(0))
                    .map_err(|_| UNAVAILABLE.to_owned())?;
            }
        }
        // Capture the generation while the transaction still owns its writer reservation. A
        // foreign writer cannot commit between this token and our own commit, so it can never
        // label these local bounds as though they included a later external row.
        let post_generation = super::db_generation(&tx).ok();
        tx.commit().map_err(|_| UNAVAILABLE.to_owned())?;
        after_commit();
        let mut state = self.digest_prune.lock().unwrap_or_else(|e| e.into_inner());
        state.generation = post_generation;
        state.row_count = row_count;
        state.min_ts = min_ts;
        Ok(())
    }

    /// Newest timestamp/row ID first, at most `limit` rows (hard read ceiling: 20,000).
    /// Zero limit returns no rows. Retention is applied by successful inserts, not a hidden clock.
    pub fn agent_store_rows(&self, limit: usize) -> Result<Vec<AgentDigestRow>, String> {
        if limit == 0 { return Ok(vec![]); }
        let conn = self.read_lock().map_err(|_| UNAVAILABLE.to_owned())?;
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT {ROW_COLUMNS} FROM agent_digest ORDER BY timestamp_ms DESC,id DESC LIMIT ?1",
        )).map_err(|_| UNAVAILABLE.to_owned())?;
        let mapped = stmt.query_map([limit.min(20_000) as i64], row_from)
            .map_err(|_| UNAVAILABLE.to_owned())?;
        mapped.collect::<rusqlite::Result<Vec<_>>>().map_err(|_| UNAVAILABLE.to_owned())
    }

    /// `agent_status`: newest timestamp/row ID first, at most `limit` rows, hard ceiling 1000.
    /// Zero `limit` returns no rows. Optional filter fields only narrow, and each one is bound as a
    /// query parameter; an invalid identity is the fixed INVALID_INPUT (never echoed, never a
    /// partial result). A source that is never persistable (`Source::Unknown`) yields no rows
    /// rather than an error. Reads the derived store alone: no file, terminal or transcript access.
    pub fn agent_digest_status(&self, filter: DigestFilter<'_>, limit: usize) -> Result<Vec<AgentDigestRow>, String> {
        self.digest_query(filter, limit, false)
    }

    /// Batched `agent_digest_status` for multiple exact `session_id`s in a single read lock / snapshot,
    /// returning up to `BATCH_PER_SESSION_LIMIT` (50) newest rows per session via the
    /// `agent_digest_session_recent` index. Sessions with no rows or invalid identities are omitted.
    pub fn agent_digest_status_batch(&self, session_ids: &[&str]) -> std::collections::HashMap<String, Vec<AgentDigestRow>> {
        self.agent_digest_status_batch_limited(session_ids, BATCH_PER_SESSION_LIMIT).unwrap_or_default()
    }

    /// Batched exact-session lookup with an explicit per-session row limit (hard ceiling `MAX_QUERY_ROWS`).
    /// Acquires the dedicated WAL read-only connection once and runs one cached index range scan per unique
    /// valid `session_id` inside a single read snapshot. Invalid identities are skipped rather than failing
    /// the whole batch.
    pub fn agent_digest_status_batch_limited(
        &self,
        session_ids: &[&str],
        per_session_limit: usize,
    ) -> Result<std::collections::HashMap<String, Vec<AgentDigestRow>>, String> {
        use std::collections::{HashMap, HashSet};
        if session_ids.is_empty() || per_session_limit == 0 {
            return Ok(HashMap::new());
        }
        let mut seen = HashSet::with_capacity(session_ids.len());
        let mut unique: Vec<&str> = Vec::with_capacity(session_ids.len());
        for &id in session_ids {
            if valid_identity(id) && seen.insert(id) {
                unique.push(id);
            }
        }
        if unique.is_empty() {
            return Ok(HashMap::new());
        }
        let limit_i64 = per_session_limit.min(MAX_QUERY_ROWS) as i64;
        let conn = self.read_lock().map_err(|_| UNAVAILABLE.to_owned())?;
        struct ReadSnap<'a>(&'a rusqlite::Connection, bool);
        impl Drop for ReadSnap<'_> {
            fn drop(&mut self) {
                if self.1 {
                    let _ = self.0.execute_batch("ROLLBACK");
                }
            }
        }
        let _snap = ReadSnap(&conn, conn.execute_batch("BEGIN").is_ok());
        let mut stmt = conn
            .prepare_cached(&format!(
                "SELECT {ROW_COLUMNS} FROM agent_digest WHERE session_id = ?1 ORDER BY timestamp_ms DESC, id DESC LIMIT ?2",
            ))
            .map_err(|_| UNAVAILABLE.to_owned())?;
        let mut out = HashMap::with_capacity(unique.len());
        for sid in unique {
            let rows = stmt
                .query_map(params![sid, limit_i64], row_from)
                .map_err(|_| UNAVAILABLE.to_owned())?
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|_| UNAVAILABLE.to_owned())?;
            if !rows.is_empty() {
                out.insert(sid.to_owned(), rows);
            }
        }
        Ok(out)
    }

    /// `last_failure`: the same bounded newest-first read restricted to failures, meaning an exit
    /// code is present and nonzero, or the error excerpt is nonempty. A row with exit 0 and no
    /// error is never a failure; a row with neither exit nor error is not evidence of failure.
    pub fn agent_digest_last_failure(&self, filter: DigestFilter<'_>, limit: usize) -> Result<Vec<AgentDigestRow>, String> {
        self.digest_query(filter, limit, true)
    }

    /// Both I-04 queries share this path so ordering, bounds, validation and row mapping cannot
    /// drift apart. Identity is validated before the connection lock is taken, so a rejected filter
    /// can never produce a partial page. Only the clause SHAPE is assembled here from fixed text;
    /// every filter value travels as a bind parameter.
    fn digest_query(&self, filter: DigestFilter<'_>, limit: usize, failures_only: bool) -> Result<Vec<AgentDigestRow>, String> {
        if filter.session_id.is_some_and(|id| !valid_identity(id))
            || filter.actor_id.is_some_and(|id| !valid_identity(id))
        { return Err(INVALID_INPUT.into()); }
        let mut clauses: Vec<&'static str> = Vec::new();
        let mut binds: Vec<Value> = Vec::new();
        if let Some(source) = filter.source {
            // Unknown has no persistable code, so no stored row can match it: answer with no rows
            // instead of inventing an error the caller cannot fix.
            let Some(code) = source_code(source) else { return Ok(vec![]); };
            clauses.push("source = ?");
            binds.push(Value::Integer(code));
        }
        if let Some(session_id) = filter.session_id {
            clauses.push("session_id = ?");
            binds.push(Value::Text(session_id.to_owned()));
        } else {
            // An open read never lists what the user hid or deleted; naming the exact session still reads it.
            clauses.push(NOT_HIDDEN);
        }
        if let Some(actor_id) = filter.actor_id {
            clauses.push("actor_id = ?");
            binds.push(Value::Text(actor_id.to_owned()));
        }
        if let Some(since) = filter.since_ms {
            clauses.push("timestamp_ms >= ?");
            binds.push(Value::Integer(since.min(i64::MAX as u64) as i64));
        }
        if let Some(until) = filter.until_ms {
            clauses.push("timestamp_ms < ?");
            binds.push(Value::Integer(until.min(i64::MAX as u64) as i64));
        }
        if failures_only { clauses.push(FAILURE_CONDITION); }
        // Zero rows requested needs neither the lock nor a prepared statement.
        if limit == 0 { return Ok(vec![]); }
        let narrowing = if clauses.is_empty() { String::new() } else { format!(" WHERE {}", clauses.join(" AND ")) };
        let sql = format!("SELECT {ROW_COLUMNS} FROM agent_digest{narrowing} ORDER BY timestamp_ms DESC,id DESC LIMIT ?");
        binds.push(Value::Integer(limit.min(MAX_QUERY_ROWS) as i64));
        let conn = self.read_lock().map_err(|_| UNAVAILABLE.to_owned())?;
        let mut stmt = conn.prepare_cached(&sql).map_err(|_| UNAVAILABLE.to_owned())?;
        let mapped = stmt.query_map(params_from_iter(binds), row_from)
            .map_err(|_| UNAVAILABLE.to_owned())?;
        mapped.collect::<rusqlite::Result<Vec<_>>>().map_err(|_| UNAVAILABLE.to_owned())
    }
}

/// Store-only strengthening: the shared masker handles complete PEM/header/assignment/userinfo
/// values first. Its remaining path components need separate inspection: `/tmp/sk-....log` and
/// `backup.sk-....txt` otherwise hide a key from a whole-token prefix/entropy check.
pub(super) fn store_redact(input: &str) -> String {
    let masked = redact(input);
    let mut rest = masked.as_str();
    let mut out = String::with_capacity(masked.len());
    while !rest.is_empty() {
        // Never run the non-idempotent shared masker over one of its own placeholders. In
        // particular, token=[redacted] must not become token=[[redacted]].
        if let Some(marker) = ["[redacted]", "[redacted private key]"].into_iter().find(|m| rest.starts_with(*m)) {
            out.push_str(marker);
            rest = &rest[marker.len()..];
            continue;
        }
        let first = rest.chars().next().expect("nonempty remainder");
        if component_boundary(first) {
            out.push(first);
            rest = &rest[first.len_utf8()..];
            continue;
        }
        let end = rest.find(component_boundary).unwrap_or(rest.len());
        let component = &rest[..end];
        // If any dotted subsegment is secret-shaped, drop the WHOLE component. Keeping the
        // surrounding dots/segments could otherwise leave a JWT reconstructable from fragments.
        let secret = redact(component) != component
            || component.split('.').any(|part| !part.is_empty() && redact(part) != part);
        out.push_str(if secret { "[redacted]" } else { component });
        rest = &rest[end..];
    }
    out
}

fn component_boundary(c: char) -> bool {
    // Keep dots and '=' inside the component so padded JWT fragments are masked together.
    // Assignment prefixes ending in '=' remain unchanged before a protected placeholder.
    c.is_whitespace() || c.is_control()
        || matches!(c, '/' | '\\' | ':' | '?' | '#' | '&' | ',' | ';'
            | '"' | '\'' | '`' | '(' | ')' | '<' | '>' | '{' | '}' | '[' | ']')
}

/// Same one-line/Unicode-cap convention as clean, but only for ALREADY redacted values.
/// Redaction is not idempotent for e.g. token=[redacted]; calling clean again would remask the
/// placeholder. This lets us redact complete traces before selecting their first lines, and
/// complete file names before platform path normalization, without applying the masker twice.
pub(crate) fn finish_redacted(s: &str, max: usize) -> String {
    let flat: String = s.chars().map(|c| if c.is_control() { ' ' } else if c == '"' { '\'' } else { c }).collect();
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max { flat } else {
        format!("{}…", flat.chars().take(max.saturating_sub(1)).collect::<String>())
    }
}

pub(super) fn source_code(source: Source) -> Option<i64> {
    match source { Source::Claude => Some(0), Source::Codex => Some(1), Source::Terminal => Some(2), Source::Pi => Some(3), Source::OpenCode => Some(4), Source::Agy => Some(5), Source::Unknown => None }
}
fn confidence_code(confidence: Confidence) -> i64 {
    match confidence { Confidence::Unknown => 0, Confidence::Structured => 1, Confidence::TerminalPattern => 2 }
}

fn canonical_uuid(id: &str) -> bool {
    // parse_str also accepts compact/braced forms. Only the exact hyphenated ASCII shape may
    // bypass entropy masking; never normalize the accepted origin string or change its case.
    id.len() == 36 && id.bytes().enumerate().all(|(i, b)| {
        if matches!(i, 8 | 13 | 18 | 23) { b == b'-' } else { b.is_ascii_hexdigit() }
    }) && uuid::Uuid::parse_str(id).is_ok()
}

pub(super) fn valid_identity(id: &str) -> bool {
    // Bounds/path/control checks apply even to UUIDs. Only strict UUIDs bypass secret-shape
    // checks; all other opaque IDs use the stronger store masker, including dotted credentials.
    !id.is_empty() && id.chars().count() <= IDENTITY_CHARS && !matches!(id, "." | "..")
        && !id.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '/' | '\\' | ':'))
        && (canonical_uuid(id) || store_redact(id) == id)
}
fn validate(input: &AgentDigestInput, now: u64, policy: AgentDigestPolicy) -> Result<(), String> {
    let p = &input.pointer;
    let r = &input.record;
    let positive_i64 = |n: u64| n > 0 && i64::try_from(n).is_ok();
    if source_code(p.source).is_none() || p.source != r.source || p.session_id != r.session_id
        || p.call_id != r.call_id || !valid_identity(&p.session_id)
        || p.actor_id.as_deref().is_some_and(|id| !valid_identity(id))
        || p.call_id.as_deref().is_some_and(|id| !valid_identity(id))
        || i64::try_from(p.sequence).is_err()
        || !positive_i64(input.timestamp_ms) || !positive_i64(now) || input.timestamp_ms > now
        || !positive_i64(policy.max_rows) || !positive_i64(policy.retention_ms)
    { return Err(INVALID_INPUT.into()); }
    Ok(())
}

fn row_from(r: &rusqlite::Row<'_>) -> rusqlite::Result<AgentDigestRow> {
    // Malformed persisted values fail closed with a fixed public error, not a partial query result.
    let invalid = || rusqlite::Error::InvalidQuery;
    let source = match r.get::<_, i64>(1)? { 0 => Source::Claude, 1 => Source::Codex, 2 => Source::Terminal, 3 => Source::Pi, 4 => Source::OpenCode, 5 => Source::Agy, _ => return Err(invalid()) };
    let confidence = match r.get::<_, i64>(12)? { 0 => Confidence::Unknown, 1 => Confidence::Structured, 2 => Confidence::TerminalPattern, _ => return Err(invalid()) };
    let actor: String = r.get(3)?;
    let sequence = u64::try_from(r.get::<_, i64>(5)?).map_err(|_| invalid())?;
    let timestamp_ms = u64::try_from(r.get::<_, i64>(6)?).map_err(|_| invalid())?;
    let files: String = r.get(11)?;
    let files_modified = serde_json::from_str(&files).map_err(|_| invalid())?;
    Ok(AgentDigestRow {
        id: r.get(0)?, pointer: SourcePointer { source, session_id: r.get(2)?,
            actor_id: if actor.is_empty() { None } else { Some(actor) }, call_id: r.get(4)?, sequence },
        timestamp_ms, command_head: r.get(7)?, exit_code: r.get(8)?, summary: r.get(9)?,
        error_excerpt: r.get(10)?, files_modified, confidence,
    })
}

#[cfg(test)]
mod batch_tests {
    use super::*;

    fn sample_input(session_id: &str, seq: u64, ts: u64, cmd: &str) -> AgentDigestInput {
        AgentDigestInput {
            pointer: SourcePointer {
                source: Source::Claude,
                session_id: session_id.to_owned(),
                actor_id: None,
                call_id: None,
                sequence: seq,
            },
            timestamp_ms: ts,
            record: Record {
                source: Source::Claude,
                session_id: session_id.to_owned(),
                call_id: None,
                command: Some(cmd.to_owned()),
                exit_code: Some(0),
                errors: Vec::new(),
                traces: Vec::new(),
                files_modified: Vec::new(),
                confidence: Confidence::Structured,
            },
        }
    }

    #[test]
    fn batch_status_matches_single_queries_caps_per_session_skips_invalid_ids_and_reads_via_wal_ro() {
        let dir = std::env::temp_dir().join(format!("aether-digest-batch-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join(super::super::DB_FILE);
        {
            let m = Memory::open(&db).unwrap();
            let policy = AgentDigestPolicy::default();
            for seq in 0..5u64 {
                m.agent_store_insert(&sample_input("sess-a", seq, 1_000 + seq * 10, &format!("cmd-a-{seq}")), 2_000, policy).unwrap();
            }
            for seq in 0..2u64 {
                m.agent_store_insert(&sample_input("sess-b", seq, 1_500 + seq * 10, &format!("cmd-b-{seq}")), 2_000, policy).unwrap();
            }

            // Deduplicates IDs, skips invalid IDs (like `host:xyz` with colon) and absent sessions.
            let batch = m.agent_digest_status_batch(&["sess-a", "sess-a", "sess-b", "host:synthetic", "missing"]);
            assert_eq!(batch.len(), 2);
            let single_a = m.agent_digest_status(DigestFilter { session_id: Some("sess-a"), ..Default::default() }, BATCH_PER_SESSION_LIMIT).unwrap();
            let single_b = m.agent_digest_status(DigestFilter { session_id: Some("sess-b"), ..Default::default() }, BATCH_PER_SESSION_LIMIT).unwrap();
            assert_eq!(batch["sess-a"], single_a);
            assert_eq!(batch["sess-b"], single_b);
            assert_eq!(batch["sess-a"][0].pointer.sequence, 4, "newest first");

            // Explicit per-session limit caps each session independently.
            let limited = m.agent_digest_status_batch_limited(&["sess-a", "sess-b"], 2).unwrap();
            assert_eq!(limited["sess-a"].len(), 2);
            assert_eq!(limited["sess-a"][0].pointer.sequence, 4);
            assert_eq!(limited["sess-a"][1].pointer.sequence, 3);
            assert_eq!(limited["sess-b"].len(), 2);
            assert!(m.agent_digest_status_batch_limited(&["sess-a"], 0).unwrap().is_empty());
            assert!(m.agent_digest_status_batch(&[]).is_empty());

            // Reads succeed concurrently via read_conn while write conn is locked.
            let _write_lock = m.conn.lock().unwrap();
            let concurrent = m.agent_digest_status_batch(&["sess-a", "sess-b"]);
            assert_eq!(concurrent["sess-a"].len(), 5);
            assert_eq!(concurrent["sess-b"].len(), 2);
            drop(_write_lock);
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
