//! Opt-in Compute registry. Only the caller that durably claims a preview may submit it.
//! Neither this module nor opening the database starts a worker, a timer or a network request.
use aether_run::{decide, sha256, Approval, ApprovalBinding, Decision, DecisionInput, Run};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fs, path::{Path, PathBuf}, time::Duration};

#[cfg(test)]
mod tests;
mod snapshots;
pub(super) use snapshots::private_dir;
mod transitions;

const APPLICATION: i64 = 1_097_159_278;
const VERSION: i64 = 101;
const DAY_MS: u64 = 86_400_000;
const CHANGED: &str = "la ejecución cambió en otra ventana; vuelve a consultarla";
const INVALID: &str = "la identidad de la ejecución guardada no coincide; no se enviará nada";
pub(super) const BUILD_PAGE: usize = 20;
const BUILD_FILTER: &str = "r.recipe IN ('full','release','release-windows','deliver')";
/// Every recipe of the contract that runs an agent, for a query that names `runs` as `r`.
pub(super) const AGENT_FILTER: &str = "r.recipe IN ('codex-agent','claude-agent','agy-agent','opencode-agent','gentle-shell-agent')";
const SELECT: &str = "SELECT r.run_id,r.project_id,r.spec_sha,s.body,s.expires_ms,s.account,r.state,r.desired,
    r.outcome,r.revision,a.handle,a.receipt,a.receipt_sha,r.created_ms,r.changed_ms,r.destination,r.commit_sha,r.recipe
    FROM runs r JOIN run_specs s ON s.spec_sha=r.spec_sha
    LEFT JOIN attempts a ON a.run_id=r.run_id AND a.attempt=1";

fn error(e: impl std::fmt::Display) -> String { format!("registro de Compute: {e}") }

/// Keep the fifty-result window per command; capacity checks still see all live runs.
#[derive(Clone,Copy)]
pub(super) enum History { All, Build, Agent, Transfer }

pub(super) struct Store {
    pub(super) conn: Connection,
    pub(super) dir: PathBuf,
    pub(super) read_only: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Plan {
    pub run: Run,
    /// Versioned, non-secret routing metadata. The executor validates its own keys.
    pub route: Value,
    pub expires_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase { Proposed, Offered, Active, Uncertain, Ended }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Outcome { Passed, Failed, Cancelled, Incomplete, Refused }

impl Outcome {
    fn key(self) -> &'static str {
        match self {
            Self::Passed => "passed", Self::Failed => "failed", Self::Cancelled => "cancelled",
            Self::Incomplete => "incomplete", Self::Refused => "refused",
        }
    }
}

#[derive(Debug)]
pub(super) struct Record {
    pub plan: Plan,
    // The digest covers exactly these bytes, not the result of serializing a parsed object again.
    pub body: String,
    pub digest: String,
    pub account: Option<String>,
    pub phase: Phase,
    pub outcome: Option<Outcome>,
    pub stop_requested: bool,
    pub revision: u64,
    pub handle: Option<String>,
    pub receipt: Option<Value>,
    pub created_ms: u64,
    pub changed_ms: u64,
}

impl Record {
    pub fn id(&self) -> &str { &self.plan.run.id }
    pub fn challenge(&self) -> &str { &self.digest[..12] }
    /// The agent this run belongs to, by its id; `None` for builds and uploads.
    pub fn agent(&self) -> Option<&'static str> { aether_run::agent::recipe_profile(&self.plan.run.recipe.name) }
    pub fn agent_name(&self) -> &'static str {
        self.agent().and_then(aether_run::agent::profile_name).unwrap_or("El agente")
    }

    fn decode(row: &rusqlite::Row<'_>) -> Result<Self, String> {
        let body: String = row.get(3).map_err(error)?;
        let digest: String = row.get(2).map_err(error)?;
        if body.len() > 256 * 1024 || sha256(body.as_bytes()) != digest { return Err(INVALID.into()); }
        let plan: Plan = serde_json::from_str(&body).map_err(error)?;
        plan.run.validate()?;
        if plan.run.id != row.get::<_, String>(0).map_err(error)?
            || plan.run.project != row.get::<_, String>(1).map_err(error)?
            || plan.expires_ms != row.get::<_, u64>(4).map_err(error)?
            || plan.run.destination != row.get::<_, String>(15).map_err(error)?
            || plan.run.source_sha != row.get::<_, String>(16).map_err(error)?
            || plan.run.recipe.name != row.get::<_, String>(17).map_err(error)? {
            return Err(INVALID.into());
        }
        let phase = match row.get::<_, String>(6).map_err(error)?.as_str() {
            "proposed" => Phase::Proposed, "offered" => Phase::Offered, "active" => Phase::Active,
            "uncertain" => Phase::Uncertain, "ended" => Phase::Ended, _ => return Err(INVALID.into()),
        };
        let stop_requested = match row.get::<_, String>(7).map_err(error)?.as_str() {
            "run" => false, "stop" => true, _ => return Err(INVALID.into()),
        };
        let outcome = match row.get::<_, Option<String>>(8).map_err(error)?.as_deref() {
            None => None, Some("passed") => Some(Outcome::Passed), Some("failed") => Some(Outcome::Failed),
            Some("cancelled") => Some(Outcome::Cancelled), Some("incomplete") => Some(Outcome::Incomplete),
            Some("refused") => Some(Outcome::Refused), _ => return Err(INVALID.into()),
        };
        let receipt: Option<String> = row.get(11).map_err(error)?;
        let receipt_sha: Option<String> = row.get(12).map_err(error)?;
        if receipt.as_ref().map(|b| sha256(b.as_bytes())) != receipt_sha { return Err(INVALID.into()); }
        Ok(Self {
            plan, body, digest, phase, outcome, stop_requested,
            revision: row.get(9).map_err(error)?, account: row.get(5).map_err(error)?,
            handle: row.get(10).map_err(error)?, created_ms: row.get(13).map_err(error)?,
            changed_ms: row.get(14).map_err(error)?,
            receipt: receipt.as_deref().map(serde_json::from_str).transpose().map_err(error)?,
        })
    }
}

pub(super) enum Observation<'a> {
    Unknown,
    Active(&'a str),
    Progress(&'a str, &'a Value),
    Finished(Outcome, &'a Value),
}

/// A VM power operation holds all its alias leases until the accounts are responding again.
/// A local job holds only its own lease through insertion: its durable record then prevents
/// a restart. Never block while holding a database transaction.
pub(super) fn power_lease(dir: &Path, destination: &str) -> Result<super::private::PrivateLock, String> {
    let digest = sha256(destination.as_bytes());
    super::private::lock(&dir.join(format!("power-{digest}.lock")))
        .map_err(|_| "otra ventana está usando o reiniciando la máquina; espera a que termine".into())
}

impl Store {
    pub fn open(data: &Path) -> Result<Self, String> {
        if !data.is_absolute() { return Err("Compute requiere una carpeta de datos local absoluta".into()); }
        let dir = data.join("compute");
        snapshots::private_dir(&dir)?;
        let path = dir.join("runs.db");
        if fs::symlink_metadata(&path).is_ok_and(|m| !m.is_file()) { return Err(INVALID.into()); }
        let mut conn = Connection::open(path).map_err(error)?;
        conn.busy_timeout(Duration::from_secs(3)).map_err(error)?;
        conn.execute_batch("PRAGMA foreign_keys=ON; PRAGMA trusted_schema=OFF; PRAGMA synchronous=FULL;").map_err(error)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(error)?;
        let id: i64 = tx.query_row("PRAGMA application_id", [], |r| r.get(0)).map_err(error)?;
        let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(error)?;
        let fresh = id == 0 && version == 0 &&
            !tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master)", [], |r| r.get::<_, bool>(0)).map_err(error)?;
        if !fresh && (id != APPLICATION || version < 100) {
            return Err("runs.db no es un registro de Compute compatible; no se modificó".into());
        }
        if version < VERSION { tx.execute_batch(include_str!("store/schema.sql")).map_err(error)?; }
        tx.commit().map_err(error)?;
        let read_only = version / 100 > VERSION / 100;
        if read_only { conn.execute_batch("PRAGMA query_only=ON").map_err(error)?; }
        Ok(Self { conn, dir, read_only })
    }

    pub fn writable(&self) -> Result<(), String> {
        if self.read_only { Err("runs.db es de una versión más nueva: actualiza Aether antes de modificarla".into()) }
        else { Ok(()) }
    }

    /// A missing selected project is not the same scope as all projects.
    pub fn find_project(&self, key: &str) -> Result<Option<String>, String> {
        if key.is_empty() { return Err(INVALID.into()); }
        self.project_by_hash(&sha256(key.as_bytes())).optional().map_err(error)
    }

    /// That moment on the clock of this PC, for a person.
    pub fn clock(&self, at_ms: u64) -> String {
        self.conn.query_row("SELECT strftime('%H:%M',?1/1000,'unixepoch','localtime')", [at_ms], |r| r.get(0))
            .unwrap_or_else(|_| "una hora desconocida".into())
    }

    /// The same with its day.
    pub fn day(&self, at_ms: u64) -> String {
        self.conn.query_row("SELECT strftime('%Y-%m-%d %H:%M',?1/1000,'unixepoch','localtime')", [at_ms], |r| r.get(0))
            .unwrap_or_else(|_| "una fecha desconocida".into())
    }

    /// Whether this registry gave that ID to a project.
    pub fn knows_project(&self, id: &str) -> Result<bool, String> {
        self.conn.query_row("SELECT EXISTS(SELECT 1 FROM compute_projects WHERE project_id=?1)",
            [id], |r| r.get(0)).map_err(error)
    }

    fn project_by_hash(&self, hash: &str) -> rusqlite::Result<String> {
        self.conn.query_row("SELECT project_id FROM compute_projects WHERE location_key=?1",
            [hash], |r| r.get(0))
    }

    /// Map the caller's canonical Git identity to a random, machine-independent project ID.
    pub fn project(&mut self, key: &str) -> Result<String, String> {
        if key.is_empty() { return Err(INVALID.into()); }
        let key = sha256(key.as_bytes());
        if !self.read_only {
            let id = sha256(uuid::Uuid::new_v4().as_bytes());
            self.conn.execute("INSERT INTO compute_projects(project_id,location_key) VALUES(?1,?2)
                ON CONFLICT(location_key) DO NOTHING", params![id, key]).map_err(error)?;
        }
        self.project_by_hash(&key).map_err(error)
    }

    pub fn lookup(&self, project: &str, prefix: &str) -> Result<Record, String> {
        Self::lookup_in(&self.conn, project, prefix)
    }

    /// A radar selection has a full run ID, not a prefix or a trusted project path.
    pub(super) fn exact_run(&self, id: &str) -> Result<Record, String> {
        let mut query = self.conn.prepare(&format!("{SELECT} WHERE r.run_id=?1")).map_err(error)?;
        let mut rows = query.query([id]).map_err(error)?;
        Record::decode(rows.next().map_err(error)?.ok_or(INVALID)?)
    }

    /// Use the same record/receipt validation inside an existing claim transaction.
    pub(super) fn lookup_in(db: &Connection, project: &str, prefix: &str) -> Result<Record, String> {
        if !(8..=32).contains(&prefix.len()) || !prefix.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("usa al menos los primeros 8 caracteres del identificador".into());
        }
        let sql = format!("{SELECT} WHERE r.project_id=?1 AND r.run_id LIKE ?2 LIMIT 2");
        let mut stmt = db.prepare(&sql).map_err(error)?;
        let mut rows = stmt.query(params![project, format!("{prefix}%")]).map_err(error)?;
        let first = rows.next().map_err(error)?.ok_or("no encuentro esa ejecución en este proyecto")?;
        let record = Record::decode(first)?;
        if rows.next().map_err(error)?.is_some() { return Err("identificador ambiguo; escribe más caracteres".into()); }
        Ok(record)
    }

    /// One snapshot of every occupied node slot, even if outside the visible
    /// history window. Do not accumulate other projects' plans in memory.
    pub(super) fn visit_occupied(
        db: &Connection, mut visit: impl FnMut(&Record) -> Result<(), String>,
    ) -> Result<(), String> {
        let sql = format!("{SELECT} WHERE r.state IN ('offered','active','uncertain')
            AND r.destination!=?1 ORDER BY r.project_id,r.run_id");
        let mut statement = db.prepare(&sql).map_err(error)?;
        let mut rows = statement.query([super::github::DESTINATION]).map_err(error)?;
        while let Some(row) = rows.next().map_err(error)? {
            visit(&Record::decode(row)?)?;
        }
        Ok(())
    }

    /// All unresolved runs plus the fifty most recent terminal ones, scoped to the selected project.
    pub fn list(&self, project: Option<&str>) -> Result<Vec<Record>, String> {
        self.history(project,History::All)
    }

    pub fn history(&self, project: Option<&str>, kind:History) -> Result<Vec<Record>,String> {
        let filter = match kind {
            History::All => "1",
            History::Build => BUILD_FILTER,
            History::Agent => AGENT_FILTER,
            History::Transfer => "r.recipe='source-pack'",
        };
        let sql = format!("{SELECT} WHERE (?1 IS NULL OR r.project_id=?1) AND {filter}
            AND (r.state!='ended' OR r.run_id IN (SELECT r.run_id FROM runs r WHERE r.state='ended'
            AND (?1 IS NULL OR r.project_id=?1) AND {filter} ORDER BY r.changed_ms DESC,r.run_id LIMIT 50))
            ORDER BY r.state='ended',r.changed_ms DESC,r.run_id");
        let mut stmt = self.conn.prepare(&sql).map_err(error)?;
        let mut rows = stmt.query([project]).map_err(error)?;
        let mut result = Vec::new();
        while let Some(row) = rows.next().map_err(error)? { result.push(Record::decode(row)?); }
        Ok(result)
    }

    /// Find every historical build for one exact project and commit without
    /// applying the interactive-history window. The caller bounds each page.
    pub fn builds_for_commit(
        &self, project: &str, commit: &str, offset: i64,
    ) -> Result<Vec<Record>, String> {
        if offset < 0 { return Err(INVALID.into()); }
        let sql = format!("{SELECT} WHERE r.project_id=?1 AND r.commit_sha=?2
            AND {BUILD_FILTER}
            ORDER BY r.created_ms DESC,r.run_id LIMIT ?4 OFFSET ?3");
        let mut stmt = self.conn.prepare(&sql).map_err(error)?;
        let mut rows = stmt.query(params![project, commit, offset, (BUILD_PAGE + 1) as i64]).map_err(error)?;
        let mut records = Vec::new();
        while let Some(row) = rows.next().map_err(error)? { records.push(Record::decode(row)?); }
        Ok(records)
    }

    /// A late receipt may overlap a newer launch, even outside the interactive
    /// history window. The caller can hold an IMMEDIATE transaction through the
    /// authorization fence. Always use the canonical decoder, including digests.
    pub(super) fn subsequent(
        conn: &Connection, current: &Record, matches: impl Fn(&Record) -> bool,
    ) -> Result<Option<Record>, String> {
        let run = &current.plan.run;
        let sql = format!("{SELECT} WHERE r.project_id=?1 AND r.destination=?2 AND r.commit_sha=?3
            AND r.recipe=?4 AND r.run_id!=?5 AND (r.created_ms>=?6 OR r.changed_ms>=?6)
            ORDER BY r.created_ms DESC,r.run_id");
        let mut statement = conn.prepare(&sql).map_err(error)?;
        let mut rows = statement.query(params![run.project,run.destination,run.source_sha,run.recipe.name,
            current.id(),current.created_ms]).map_err(error)?;
        while let Some(row) = rows.next().map_err(error)? {
            let candidate = Record::decode(row)?;
            if matches(&candidate) { return Ok(Some(candidate)); }
        }
        Ok(None)
    }

    /// Baselines may have fallen off the interactive history window.
    pub fn for_commit(&self, project: &str, commit: &str, destination: &str) -> Result<Vec<Record>, String> {
        let sql = format!("{SELECT} WHERE r.project_id=?1 AND r.commit_sha=?2 AND r.destination=?3
            AND r.state='ended' AND a.receipt IS NOT NULL ORDER BY r.changed_ms DESC,r.run_id LIMIT 16");
        let mut stmt = self.conn.prepare(&sql).map_err(error)?;
        let mut rows = stmt.query(params![project, commit, destination]).map_err(error)?;
        let mut records = Vec::new();
        while let Some(row) = rows.next().map_err(error)? { records.push(Record::decode(row)?); }
        Ok(records)
    }

    pub fn propose(&mut self, run: Run, route: Value, now: u64, expires: u64) -> Result<Record, String> {
        self.writable()?;
        if expires <= now || expires > run.permit.deadline_ms || !route.is_object()
            || decide(&DecisionInput { run: &run, now_ms: now, failure: None }) != (Decision::StartAttempt { attempt: 1 }) {
            return Err("la petición no puede abrir un primer intento".into());
        }
        let plan = Plan { run, route, expires_ms: expires };
        let body = serde_json::to_string(&plan).map_err(error)?;
        if body.len() > 256 * 1024 { return Err("petición demasiado grande".into()); }
        let digest = sha256(body.as_bytes());
        let run = &plan.run;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(error)?;
        let _alias = if run.destination == super::github::DESTINATION { None } else { Some(power_lease(&self.dir, &run.destination)?) };
        let allow_concurrent = if aether_run::agent::recipe_profile(&run.recipe.name).is_some() {
            super::machines::has_cap(&tx, &run.destination, aether_run::agent::CONCURRENCY_CAPABILITY).unwrap_or(false)
        } else if run.recipe.name == "source-pack" {
            super::machines::has_cap(&tx, &run.destination, aether_run::agent::CONCURRENCY_CAPABILITY).unwrap_or(false)
                || super::machines::has_cap(&tx, &run.destination, aether_run::BUILD_QUEUE_CAPABILITY).unwrap_or(false)
        } else {
            false
        };
        if !allow_concurrent {
            let previous: Option<String> = tx.query_row(
                "SELECT r.run_id FROM runs r JOIN run_specs s USING(spec_sha) WHERE r.project_id=?1
                 AND r.commit_sha=?2 AND r.destination=?3 AND r.recipe=?4 AND r.state!='ended'
                 AND (r.state!='proposed' OR s.expires_ms>?5) LIMIT 1",
                params![run.project, run.source_sha, run.destination, run.recipe.name, now], |r| r.get(0)
            ).optional().map_err(error)?;
            if let Some(id) = previous {
                return Err(format!("ya hay una solicitud para ese destino y commit: {id}; consulta su estado antes de repetirla"));
            }
        }
        tx.execute("INSERT INTO run_specs(spec_sha,body,expires_ms) VALUES(?1,?2,?3)", params![digest,body,expires]).map_err(error)?;
        tx.execute("INSERT INTO runs(run_id,project_id,spec_sha,destination,commit_sha,recipe,state,created_ms,changed_ms)
            VALUES(?1,?2,?3,?4,?5,?6,'proposed',?7,?7)",
            params![run.id,run.project,digest,run.destination,run.source_sha,run.recipe.name,now]).map_err(error)?;
        tx.execute("INSERT INTO run_events(run_id,revision,at_ms,kind) VALUES(?1,1,?2,'proposed')",
            params![run.id,now]).map_err(error)?;
        tx.commit().map_err(error)?;
        self.lookup(&run.project, &run.id)
    }
}
