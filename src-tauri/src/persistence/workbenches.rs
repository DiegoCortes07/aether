//! Autonomous workbenches (encargos): the durable state of each one and its journal, kept in SQLite so a restart keeps it.
//!
//! Every create and update is audited in the same transaction as the write: no log, no change. Nothing is resumed by
//! loading: `workbenches_recover_after_restart` pauses an encargo that had a mission in flight and the coordinator
//! re-checks it. Retention and legacy recovery exclude structured nights; only the daemon may reconcile them.
use rusqlite::{params, OptionalExtension, Transaction};

mod night;
pub(crate) use night::ReconcileFact;
use super::Memory;
use crate::aether::workbench::{self as wb, Area, Entry, EntryKind, Status, Workbench};

const UNAVAILABLE: &str = "las mesas de trabajo no están disponibles";
pub const NOT_FOUND: &str = "el encargo no existe";
const EXISTS: &str = "ya existe un encargo con ese id";
const FINISHED: &str = "el encargo ya terminó";
const BAD_ID: &str = "el id del encargo no es válido";
const EMPTY_ENTRY: &str = "la entrada del registro está vacía";
const MAX_ID_CHARS: usize = 64;
/// Journal lines kept per encargo; a longer journal refuses the next line.
pub const MAX_ENTRIES: usize = 2000;
/// Final (finished or cancelled) encargos kept; the oldest beyond this are deleted.
pub const KEEP_FINAL: usize = 50;

pub(super) const TABLE: &str = "
CREATE TABLE IF NOT EXISTS workbenches (
  id TEXT PRIMARY KEY,
  conversation TEXT,
  status TEXT NOT NULL CHECK(status IN ('pending_approval','running','paused','finished','cancelled')),
  created_ms INTEGER NOT NULL,
  updated_ms INTEGER NOT NULL,
  state TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS workbench_entries (
  workbench_id TEXT NOT NULL REFERENCES workbenches(id) ON DELETE CASCADE,
  seq INTEGER NOT NULL,
  at_ms INTEGER NOT NULL,
  kind TEXT NOT NULL,
  area TEXT,
  mission_id TEXT,
  text TEXT NOT NULL,
  PRIMARY KEY (workbench_id, seq)
);
CREATE INDEX IF NOT EXISTS workbenches_by_status ON workbenches(status, created_ms);
CREATE TABLE IF NOT EXISTS workbench_tracks (
  workbench_id TEXT NOT NULL REFERENCES workbenches(id), track_id TEXT NOT NULL,
  mode TEXT, origin TEXT, category TEXT, title TEXT, original_prompt_ref TEXT, mini_spec_ref TEXT,
  base_sha TEXT, last_valid_candidate_id TEXT, budget_iterations INTEGER, status TEXT,
  PRIMARY KEY(workbench_id, track_id)
);
CREATE TABLE IF NOT EXISTS workbench_attempts (
  workbench_id TEXT NOT NULL REFERENCES workbenches(id), attempt_id TEXT NOT NULL,
  track_id TEXT NOT NULL, round INTEGER, role TEXT, idempotency_key TEXT NOT NULL,
  executor TEXT, executor_version TEXT, profile_or_model TEXT, external_session_id TEXT,
  repo TEXT, worktree_path TEXT, branch TEXT, commit_base TEXT, commit_head TEXT,
  run_state TEXT NOT NULL, delivery_state TEXT, last_event_cursor INTEGER,
  PRIMARY KEY(workbench_id, attempt_id), UNIQUE(workbench_id, idempotency_key)
);
CREATE UNIQUE INDEX IF NOT EXISTS workbench_one_launch ON workbench_attempts(workbench_id)
  WHERE run_state IN ('launching','running');
CREATE TABLE IF NOT EXISTS workbench_candidates (
  workbench_id TEXT NOT NULL REFERENCES workbenches(id), candidate_id TEXT NOT NULL,
  track_id TEXT NOT NULL, sha TEXT, parent_candidate_id TEXT, stage TEXT, is_last_valid INTEGER,
  check_recipe_sha TEXT, bench_before_json TEXT, bench_after_json TEXT, created_ms INTEGER,
  PRIMARY KEY(workbench_id, candidate_id)
);
CREATE TABLE IF NOT EXISTS workbench_findings (
  workbench_id TEXT NOT NULL REFERENCES workbenches(id), finding_id TEXT NOT NULL,
  track_id TEXT NOT NULL, candidate_id TEXT, criterion_id TEXT, kind TEXT, severity TEXT,
  evidence_ref TEXT, status TEXT, resolved_by_candidate_id TEXT,
  PRIMARY KEY(workbench_id, finding_id)
);
";

fn unavailable<E>(_: E) -> String { UNAVAILABLE.to_owned() }

fn audit(tx: &Transaction, kind: &str, w: &Workbench, origin: &str, before: Option<Status>, now_ms: u64) -> Result<(), String> {
    let mut payload = serde_json::json!({
        "workbench": w.id, "origin": origin, "before": before.map(Status::as_str), "after": w.status.as_str(), "reason": w.pause_reason,
        "iterations": w.iterations, "inFlight": w.in_flight,
    });
    let status = if kind == "night_reserve" { "pending" } else { "ok" };
    if let Some(n) = &w.night {
        payload["revision"] = n.revision.into();
        if let Some(a) = n.attempts.last() {
            payload["attempt"] = serde_json::json!({"id":a.id,"key":a.key,"track":a.track,"state":a.state});
        }
    }
    tx.execute(
        "INSERT INTO action_audit_log (id, timestamp, action_kind, target_session, payload, approved_by_user, execution_status) VALUES (?1,?2,?3,NULL,?4,1,?5)",
        params![uuid::Uuid::new_v4().to_string(), now_ms as i64, kind, super::agent_digest::store_redact(&payload.to_string()), status],
    ).map(|_| ()).map_err(unavailable)
}

fn load_in(conn: &rusqlite::Connection, id: &str) -> Result<Option<Workbench>, String> {
    let state: Option<String> = conn.query_row("SELECT state FROM workbenches WHERE id = ?1", [id], |r| r.get(0)).optional().map_err(unavailable)?;
    state.map(|s| serde_json::from_str(&s).map_err(unavailable)).transpose()
}

/// Deletes the final encargos beyond the newest `KEEP_FINAL`, journal included.
fn prune(tx: &Transaction) -> Result<(), String> {
    let old = "SELECT id FROM workbenches WHERE status IN ('finished','cancelled') AND json_extract(state,'$.night') IS NULL ORDER BY created_ms DESC, id DESC LIMIT -1 OFFSET ?1";
    tx.execute(&format!("DELETE FROM workbench_entries WHERE workbench_id IN ({old})"), [KEEP_FINAL as i64]).map_err(unavailable)?;
    tx.execute(&format!("DELETE FROM workbenches WHERE id IN ({old})"), [KEEP_FINAL as i64]).map_err(unavailable)?;
    Ok(())
}

fn entry_from(r: &rusqlite::Row) -> rusqlite::Result<Entry> {
    let kind: String = r.get(2)?;
    let area: Option<String> = r.get(3)?;
    Ok(Entry {
        seq: r.get::<_, i64>(0)? as u32, at_ms: r.get::<_, i64>(1)? as u64, kind: EntryKind::parse(&kind).unwrap_or(EntryKind::Note),
        area: area.as_deref().and_then(Area::parse), mission_id: r.get(4)?, text: r.get(5)?,
    })
}

const ENTRY_COLUMNS: &str = "seq, at_ms, kind, area, mission_id, text";

impl Memory {
    /// Never redirect an approval on an alternate or transient connection to the user's queue.
    pub(crate) fn night_database(&self) -> Result<std::path::PathBuf, String> {
        const WRONG_DB: &str = "el proceso nocturno requiere la base de datos del observador";
        let path = self.conn.lock().map_err(unavailable)?.path()
            .filter(|s| !s.is_empty()).map(std::path::PathBuf::from).ok_or(WRONG_DB)?;
        let expected = crate::platform_paths::data_root().ok_or(WRONG_DB)?.join(super::DB_FILE);
        if !expected.is_file() { return Err(WRONG_DB.into()); }
        let expected = expected.canonicalize().map_err(|_| WRONG_DB)?;
        if path.canonicalize().map_err(|_| WRONG_DB)? != expected { return Err(WRONG_DB.into()); }
        Ok(expected)
    }

    /// Stores a new encargo, audited in the same step. A refused one changes nothing, audit included.
    pub fn workbench_create(&self, w: &Workbench, origin: &str, now_ms: u64) -> Result<(), String> {
        if w.id.is_empty() || w.id.chars().count() > MAX_ID_CHARS || w.id.chars().any(char::is_control) { return Err(BAD_ID.to_owned()); }
        let state = serde_json::to_string(w).map_err(unavailable)?;
        let mut conn = self.conn.lock().map_err(unavailable)?;
        let tx = conn.transaction().map_err(unavailable)?;
        let exists: Option<i64> = tx.query_row("SELECT 1 FROM workbenches WHERE id = ?1", [&w.id], |r| r.get(0)).optional().map_err(unavailable)?;
        if exists.is_some() { return Err(EXISTS.to_owned()); }
        audit(&tx, "workbench_create", w, origin, None, now_ms)?;
        tx.execute(
            "INSERT INTO workbenches (id, conversation, status, created_ms, updated_ms, state) VALUES (?1,?2,?3,?4,?5,?6)",
            params![w.id, w.conversation, w.status.as_str(), w.created_ms as i64, now_ms as i64, state],
        ).map_err(unavailable)?;
        if let Some(n) = &w.night { night::initialize(&tx, w, n)?; }
        prune(&tx)?;
        tx.commit().map_err(unavailable)
    }

    /// Saves the state of a stored encargo, audited in the same step. A final encargo never changes again.
    pub fn workbench_update(&self, w: &Workbench, origin: &str, now_ms: u64) -> Result<(), String> {
        let state = serde_json::to_string(w).map_err(unavailable)?;
        let mut conn = self.conn.lock().map_err(unavailable)?;
        let tx = conn.transaction().map_err(unavailable)?;
        let stored = load_in(&tx, &w.id)?.ok_or_else(|| NOT_FOUND.to_owned())?;
        if w.night.is_some() || stored.night.is_some() { return Err("usa el registro nocturno del encargo".into()); }
        let before = stored.status;
        if before.is_final() { return Err(FINISHED.to_owned()); }
        audit(&tx, "workbench_update", w, origin, Some(before), now_ms)?;
        tx.execute(
            "UPDATE workbenches SET conversation = ?2, status = ?3, updated_ms = ?4, state = ?5 WHERE id = ?1",
            params![w.id, w.conversation, w.status.as_str(), now_ms as i64, state],
        ).map_err(unavailable)?;
        prune(&tx)?;
        tx.commit().map_err(unavailable)
    }

    pub fn workbench_load(&self, id: &str) -> Result<Option<Workbench>, String> {
        let conn = self.conn.lock().map_err(unavailable)?;
        load_in(&conn, id)
    }

    fn workbenches_where(&self, clause: &str, limit: i64) -> Result<Vec<Workbench>, String> {
        let conn = self.conn.lock().map_err(unavailable)?;
        let ids: Vec<String> = {
            let mut stmt = conn.prepare(&format!("SELECT id FROM workbenches {clause}")).map_err(unavailable)?;
            let rows = stmt.query_map([limit], |r| r.get(0)).map_err(unavailable)?;
            rows.collect::<Result<_, _>>().map_err(unavailable)?
        };
        ids.iter().filter_map(|id| load_in(&conn, id).transpose()).collect()
    }

    /// Encargos that are not final, oldest first.
    pub fn workbenches_active(&self) -> Result<Vec<Workbench>, String> {
        self.workbenches_where("WHERE status IN ('pending_approval','running','paused') ORDER BY created_ms, id LIMIT ?1", -1)
    }

    /// The newest encargos of any status, newest first, at most `limit`.
    pub fn workbenches_recent(&self, limit: usize) -> Result<Vec<Workbench>, String> {
        self.workbenches_where("ORDER BY created_ms DESC, id DESC LIMIT ?1", limit as i64)
    }

    /// Appends a line to the journal of a stored encargo: its text is flattened, bounded to `MAX_ENTRY_CHARS` and
    /// redacted. `seq` is the last one plus one.
    pub fn workbench_add_entry(&self, id: &str, kind: EntryKind, area: Option<Area>, mission_id: Option<&str>, text: &str, now_ms: u64) -> Result<Entry, String> {
        let text = wb::clean_field(text, wb::MAX_ENTRY_CHARS).ok_or_else(|| EMPTY_ENTRY.to_owned())?;
        let text = super::agent_digest::store_redact(&text);
        let mut conn = self.conn.lock().map_err(unavailable)?;
        let tx = conn.transaction().map_err(unavailable)?;
        let status: Option<String> = tx.query_row("SELECT status FROM workbenches WHERE id = ?1", [id], |r| r.get(0)).optional().map_err(unavailable)?;
        status.ok_or_else(|| NOT_FOUND.to_owned())?;
        let last: i64 = tx.query_row("SELECT COALESCE(MAX(seq), 0) FROM workbench_entries WHERE workbench_id = ?1", [id], |r| r.get(0)).map_err(unavailable)?;
        let count: i64 = tx.query_row("SELECT COUNT(*) FROM workbench_entries WHERE workbench_id = ?1", [id], |r| r.get(0)).map_err(unavailable)?;
        if count as usize >= MAX_ENTRIES { return Err(format!("el registro del encargo admite hasta {MAX_ENTRIES} entradas")); }
        let entry = Entry { seq: (last + 1) as u32, at_ms: now_ms, kind, area, mission_id: mission_id.map(str::to_owned), text };
        tx.execute(
            "INSERT INTO workbench_entries (workbench_id, seq, at_ms, kind, area, mission_id, text) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![id, entry.seq as i64, now_ms as i64, kind.as_str(), area.map(Area::as_str), entry.mission_id, entry.text],
        ).map_err(unavailable)?;
        tx.commit().map_err(unavailable)?;
        Ok(entry)
    }

    /// The whole journal, oldest first.
    pub fn workbench_entries(&self, id: &str) -> Result<Vec<Entry>, String> {
        let conn = self.conn.lock().map_err(unavailable)?;
        let mut stmt = conn.prepare(&format!("SELECT {ENTRY_COLUMNS} FROM workbench_entries WHERE workbench_id = ?1 ORDER BY seq")).map_err(unavailable)?;
        let rows = stmt.query_map([id], entry_from).map_err(unavailable)?;
        rows.collect::<Result<_, _>>().map_err(unavailable)
    }

    /// The last `n` journal lines, still oldest first.
    pub fn workbench_entries_tail(&self, id: &str, n: usize) -> Result<Vec<Entry>, String> {
        let conn = self.conn.lock().map_err(unavailable)?;
        let mut stmt = conn.prepare(&format!("SELECT {ENTRY_COLUMNS} FROM workbench_entries WHERE workbench_id = ?1 ORDER BY seq DESC LIMIT ?2")).map_err(unavailable)?;
        let rows = stmt.query_map(params![id, n as i64], entry_from).map_err(unavailable)?;
        let mut tail: Vec<Entry> = rows.collect::<Result<_, _>>().map_err(unavailable)?;
        tail.reverse();
        Ok(tail)
    }

    /// After a restart: every encargo that was running with a mission in flight becomes `paused` (saved and audited).
    /// Nothing is launched or resumed; the caller gets the active encargos.
    pub fn workbenches_recover_after_restart(&self, origin: &str, now_ms: u64) -> Result<Vec<Workbench>, String> {
        let mut active = self.workbenches_active()?;
        for w in active.iter_mut() {
            let Some(mission) = w.in_flight.clone() else { continue };
            if w.night.is_some() || w.status != Status::Running { continue; }
            w.pause(&format!("AETHER se reinició con la misión {mission} en curso; revisa su estado y reanuda el encargo"))?;
            self.workbench_update(w, origin, now_ms)?;
        }
        Ok(active)
    }
}
