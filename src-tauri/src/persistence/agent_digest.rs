//! Bounded derived-tool facts on Memory's shared connection. No filesystem readers or ingestion.
use super::Memory;
use crate::agent_digest::extract::{Confidence, Record, Source};
use crate::assistant::{norm, redact};
use rusqlite::params;

pub const INVALID_INPUT: &str = "Invalid agent evidence";
const UNAVAILABLE: &str = "Agent evidence store unavailable";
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

impl Memory {
    /// Atomic insert + oldest-first cap/retention pruning, using the shared Memory connection.
    /// `now_ms` is caller-supplied; positive timestamps <= now, both fitting i64, are required.
    /// Retain the exact retention boundary (age <= retention_ms). Duplicate stream sequence is
    /// first-write-wins. All invalid input errors are fixed INVALID_INPUT, never an echoed value.
    pub fn agent_store_insert(&self, input: &AgentDigestInput, now_ms: u64, policy: AgentDigestPolicy) -> Result<(), String> {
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
        let summary = format!("Tool evidence: exit {exit}; errors {}; traces {}; files {}",
            record.errors.len(), record.traces.len(), record.files_modified.len());
        let confidence = confidence_code(record.confidence);
        let mut conn = self.conn.lock().map_err(|_| UNAVAILABLE.to_owned())?;
        let tx = conn.transaction().map_err(|_| UNAVAILABLE.to_owned())?;
        // INSERT OR IGNORE with AUTOINCREMENT would still consume a sequence value. Checking under
        // this same connection lock/transaction makes duplicates true no-ops, even for row IDs.
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM agent_digest WHERE source=?1 AND session_id=?2 AND actor_id=?3 AND sequence=?4)",
            params![source, pointer.session_id, actor, pointer.sequence as i64], |r| r.get(0),
        ).map_err(|_| UNAVAILABLE.to_owned())?;
        if exists { return Ok(()); }
        tx.execute(
            "INSERT INTO agent_digest (source,session_id,actor_id,call_id,sequence,timestamp_ms,command_head,exit_code,summary,error_excerpt,files_modified,confidence)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            params![source, pointer.session_id, actor, pointer.call_id, pointer.sequence as i64,
                input.timestamp_ms as i64, command, record.exit_code, summary, excerpt, files, confidence],
        ).map_err(|_| UNAVAILABLE.to_owned())?;
        // Strictly older only: the exact retention boundary is retained. Saturation supports early
        // clocks without wrapping to an enormous cutoff and accidentally deleting everything.
        let cutoff = now_ms.saturating_sub(policy.retention_ms) as i64;
        tx.execute("DELETE FROM agent_digest WHERE timestamp_ms < ?1", [cutoff])
            .map_err(|_| UNAVAILABLE.to_owned())?;
        tx.execute(
            "DELETE FROM agent_digest WHERE id IN (SELECT id FROM agent_digest ORDER BY timestamp_ms DESC, id DESC LIMIT -1 OFFSET ?1)",
            [policy.max_rows as i64],
        ).map_err(|_| UNAVAILABLE.to_owned())?;
        tx.commit().map_err(|_| UNAVAILABLE.to_owned())
    }

    /// Newest timestamp/row ID first, at most `limit` rows (hard read ceiling: 20,000).
    /// Zero limit returns no rows. Retention is applied by successful inserts, not a hidden clock.
    pub fn agent_store_rows(&self, limit: usize) -> Result<Vec<AgentDigestRow>, String> {
        if limit == 0 { return Ok(vec![]); }
        let conn = self.conn.lock().map_err(|_| UNAVAILABLE.to_owned())?;
        let mut stmt = conn.prepare(
            "SELECT id,source,session_id,actor_id,call_id,sequence,timestamp_ms,command_head,exit_code,summary,error_excerpt,files_modified,confidence
             FROM agent_digest ORDER BY timestamp_ms DESC,id DESC LIMIT ?1",
        ).map_err(|_| UNAVAILABLE.to_owned())?;
        let mapped = stmt.query_map([limit.min(20_000) as i64], row_from)
            .map_err(|_| UNAVAILABLE.to_owned())?;
        mapped.collect::<rusqlite::Result<Vec<_>>>().map_err(|_| UNAVAILABLE.to_owned())
    }
}

/// Store-only strengthening: the shared masker handles complete PEM/header/assignment/userinfo
/// values first. Its remaining path components need separate inspection: `/tmp/sk-....log` and
/// `backup.sk-....txt` otherwise hide a key from a whole-token prefix/entropy check.
fn store_redact(input: &str) -> String {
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
fn finish_redacted(s: &str, max: usize) -> String {
    let flat: String = s.chars().map(|c| if c.is_control() { ' ' } else if c == '"' { '\'' } else { c }).collect();
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max { flat } else {
        format!("{}…", flat.chars().take(max.saturating_sub(1)).collect::<String>())
    }
}

pub(super) fn source_code(source: Source) -> Option<i64> {
    match source { Source::Claude => Some(0), Source::Codex => Some(1), Source::Terminal => Some(2), Source::Unknown => None }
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
    let source = match r.get::<_, i64>(1)? { 0 => Source::Claude, 1 => Source::Codex, 2 => Source::Terminal, _ => return Err(invalid()) };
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
