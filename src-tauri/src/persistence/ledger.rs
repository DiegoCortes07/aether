//! The "it helped" ledger: one row per row of the summary the user marked as having changed a decision. It stores a
//! kind, an opaque reference and a time, never free text, so it can be counted and wiped without leaking anything.
use super::Memory;
use rusqlite::{params, OptionalExtension};

/// What can be marked. `receipt` is for the verdict receipts that arrive in step 2.
pub const KINDS: [&str; 4] = ["red", "blocked", "finished", "receipt"];
/// A reference is an id built by the app (an alert id, a finished-turn id), never a sentence.
pub const MAX_REFERENCE_CHARS: usize = 200;
/// More marks than a person makes by hand; a script spamming the command stops here.
pub const MAX_MARKS: u64 = 10_000;
pub const INVALID_INPUT: &str = "Invalid ledger mark";

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mark {
    /// False when this reference had already been marked.
    pub counted: bool,
    pub total: u64,
}

const UNAVAILABLE: &str = "Ledger unavailable";

fn is_valid(kind: &str, reference: &str) -> bool {
    KINDS.contains(&kind)
        && !reference.trim().is_empty()
        && reference.chars().count() <= MAX_REFERENCE_CHARS
        && !reference.chars().any(|c| c.is_control())
}

impl Memory {
    /// Marks a row as having changed a decision. Idempotent per `reference`; a new mark is one audit row.
    pub fn ledger_mark(&self, kind: &str, reference: &str, now: u64) -> Result<Mark, String> {
        if !is_valid(kind, reference) {
            return Err(INVALID_INPUT.to_string());
        }
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(|_| UNAVAILABLE.to_string())?;
        let total: u64 = tx.query_row("SELECT COUNT(*) FROM decision_ledger", [], |r| r.get::<_, i64>(0)).map_err(|_| UNAVAILABLE.to_string())? as u64;
        let known = tx
            .query_row("SELECT 1 FROM decision_ledger WHERE reference = ?1", [reference], |_| Ok(()))
            .optional()
            .map_err(|_| UNAVAILABLE.to_string())?
            .is_some();
        if known {
            return Ok(Mark { counted: false, total });
        }
        if total >= MAX_MARKS {
            return Err(INVALID_INPUT.to_string());
        }
        let payload = serde_json::json!({ "kind": kind, "reference": reference }).to_string();
        tx.execute("INSERT INTO decision_ledger (reference, kind, ts) VALUES (?1, ?2, ?3)", params![reference, kind, now as i64]).map_err(|_| UNAVAILABLE.to_string())?;
        tx.execute(
            "INSERT INTO action_audit_log (id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status) VALUES (?1,?2,'ledger_mark',NULL,?3,1,'ok')",
            params![uuid::Uuid::new_v4().to_string(), now as i64, payload],
        ).map_err(|_| UNAVAILABLE.to_string())?;
        tx.commit().map_err(|_| UNAVAILABLE.to_string())?;
        Ok(Mark { counted: true, total: total + 1 })
    }

    /// How many different rows were marked.
    pub fn ledger_count(&self) -> u64 {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT COUNT(*) FROM decision_ledger", [], |r| r.get::<_, i64>(0)).map_or(0, |n| n as u64)
    }
}
