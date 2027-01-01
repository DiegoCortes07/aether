//! Additive SQLite persistence for unified, crash-resumable Cloud Deliveries in `runs.db`.
//! Every state transition uses optimistic CAS on `revision`, keeping existing Compute tables untouched.

use super::{
    BinaryCopy, DeliveryPhase, DeliveryPlatform, DeliveryPlan, DeliveryStatus, SkippedBranch,
    SourceBranch, ValidationMode,
};
use crate::aether::compute::{
    private::{self, PrivateLock},
    remote::Target,
    store::Store,
};
use rusqlite::{params, Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const CHANGED: &str = "la entrega cambió en otra ventana; vuelve a consultarla";
const INVALID: &str = "no se pudo leer el registro de entregas en la nube";
const NOT_FOUND: &str = "no encuentro esa entrega en la nube en este proyecto";
const ACTIVE: &str = "phase NOT IN ('completed','preserved_on_branch','failed','cancelled')";
/// Why a delivery that another process or window goes on with is not taken up here.
const FOLLOWED: &str = "otra ventana ya está siguiendo esta entrega en la nube";

/// Immutable Delivery Contract pinned at upfront user confirmation.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DeliveryContract {
    pub repo_root: PathBuf,
    pub target_branch: String,
    pub target_base_sha: String,
    pub target_worktree: Option<PathBuf>,
    pub included_branches: Vec<SourceBranch>,
    pub skipped_branches: Vec<SkippedBranch>,
    pub platforms: Vec<DeliveryPlatform>,
    pub validation_mode: ValidationMode,
    pub build_machine: String,
    pub build_target: Target,
    pub agent_machine: Option<String>,
    pub agent_target: Option<Target>,
    pub repair_agent: Option<String>,
    pub max_repairs: u8,
    pub deliver_binaries: bool,
    pub install_binaries: bool,
    pub integrate_target: bool,
    pub cleanup_worktrees: bool,
    pub deadline_ms: u64,
    pub cut_short: bool,
}

impl From<&DeliveryPlan> for DeliveryContract {
    fn from(plan: &DeliveryPlan) -> Self {
        Self {
            repo_root: plan.repo_root.clone(),
            target_branch: plan.target_branch.clone(),
            target_base_sha: plan.target_base_sha.clone(),
            target_worktree: plan.target_worktree.clone(),
            included_branches: plan.included_branches.clone(),
            skipped_branches: plan.skipped_branches.clone(),
            platforms: plan.platforms.clone(),
            validation_mode: plan.validation_mode,
            build_machine: plan.build_machine.clone(),
            build_target: plan.build_target.clone(),
            agent_machine: plan.agent_machine.clone(),
            agent_target: plan.agent_target.clone(),
            repair_agent: plan.repair_agent.map(str::to_owned),
            max_repairs: plan.max_repairs,
            deliver_binaries: plan.deliver_binaries,
            install_binaries: plan.install_binaries,
            integrate_target: plan.integrate_target,
            cleanup_worktrees: plan.cleanup_worktrees,
            deadline_ms: plan.deadline_ms,
            cut_short: plan.cut_short,
        }
    }
}

/// Mutable, crash-safe progress of one Cloud Delivery.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DeliveryState {
    pub phase: DeliveryPhase,
    pub round: u8,
    pub merged_branches: usize,
    pub candidate_sha: Option<String>,
    pub conflict_commit_sha: Option<String>,
    pub conflict_branch: Option<String>,
    pub conflict_tip_sha: Option<String>,
    pub conflict_files: Vec<String>,
    pub active_run_id: Option<String>,
    pub fallback_step: u8,
    pub build_run_ids: Vec<String>,
    pub verified_deliver_run_id: Option<String>,
    pub verified_full_run_id: Option<String>,
    pub verified_linux_run_id: Option<String>,
    pub verified_windows_run_id: Option<String>,
    pub repair_run_ids: Vec<String>,
    pub repair_commits: Vec<String>,
    pub last_diagnostics: Vec<String>,
    pub last_failure_handoff: Option<String>,
    pub binaries_linux: Vec<BinaryCopy>,
    pub binaries_windows: Vec<BinaryCopy>,
    pub installed_paths: Vec<PathBuf>,
    pub restart_required: bool,
    pub integrated_ref: Option<String>,
    pub preserved_branch: Option<String>,
    pub cleaned_worktrees: Vec<String>,
    pub kept_worktrees: Vec<String>,
    pub error: Option<String>,
}

impl DeliveryState {
    pub(super) fn initial(target_base_sha: String) -> Self {
        Self {
            phase: DeliveryPhase::Preparing,
            round: 0,
            merged_branches: 0,
            candidate_sha: Some(target_base_sha),
            conflict_commit_sha: None,
            conflict_branch: None,
            conflict_tip_sha: None,
            conflict_files: Vec::new(),
            active_run_id: None,
            fallback_step: 0,
            build_run_ids: Vec::new(),
            verified_deliver_run_id: None,
            verified_full_run_id: None,
            verified_linux_run_id: None,
            verified_windows_run_id: None,
            repair_run_ids: Vec::new(),
            repair_commits: Vec::new(),
            last_diagnostics: Vec::new(),
            last_failure_handoff: None,
            binaries_linux: Vec::new(),
            binaries_windows: Vec::new(),
            installed_paths: Vec::new(),
            restart_required: false,
            integrated_ref: None,
            preserved_branch: None,
            cleaned_worktrees: Vec::new(),
            kept_worktrees: Vec::new(),
            error: None,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct DeliveryRecord {
    pub delivery_id: String,
    pub project_id: String,
    pub contract: DeliveryContract,
    pub state: DeliveryState,
    pub cancel_requested: bool,
    pub revision: u64,
    pub created_ms: u64,
    pub updated_ms: u64,
}

impl DeliveryRecord {
    pub(super) fn to_status(&self) -> DeliveryStatus {
        let verified_build_run_id = self
            .state
            .verified_deliver_run_id
            .clone()
            .or_else(|| self.state.verified_windows_run_id.clone())
            .or_else(|| self.state.verified_linux_run_id.clone())
            .or_else(|| self.state.verified_full_run_id.clone());
        let branches: Vec<String> = self
            .contract
            .included_branches
            .iter()
            .map(|b| b.branch.clone())
            .collect();
        let summary = format!(
            "{:.8} · {} -> {} · {} (ronda {}/{})",
            self.delivery_id,
            branches.join(", "),
            self.contract.target_branch,
            self.state.phase.label_es(),
            self.state.round,
            self.contract.max_repairs,
        );
        DeliveryStatus {
            delivery_id: self.delivery_id.clone(),
            phase: self.state.phase,
            build_machine: self.contract.build_machine.clone(),
            repo_root: self.contract.repo_root.clone(),
            target_branch: self.contract.target_branch.clone(),
            branches,
            round: self.state.round,
            max_repairs: self.contract.max_repairs,
            candidate_sha: self.state.candidate_sha.clone(),
            active_run_id: self.state.active_run_id.clone(),
            verified_build_run_id,
            created_ms: self.created_ms,
            updated_ms: self.updated_ms,
            summary,
        }
    }
}

pub(super) fn initialize(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS compute_deliveries (
            delivery_id TEXT PRIMARY KEY,
            project_id TEXT NOT NULL REFERENCES compute_projects(project_id),
            repo_root TEXT NOT NULL,
            target_branch TEXT NOT NULL,
            target_base_sha TEXT NOT NULL,
            contract_json TEXT NOT NULL,
            state_json TEXT NOT NULL,
            phase TEXT NOT NULL,
            cancel_requested INTEGER NOT NULL DEFAULT 0 CHECK(cancel_requested IN (0, 1)),
            revision INTEGER NOT NULL DEFAULT 1 CHECK(revision > 0),
            created_ms INTEGER NOT NULL,
            updated_ms INTEGER NOT NULL
        ) STRICT;
        CREATE INDEX IF NOT EXISTS compute_deliveries_recent
            ON compute_deliveries(project_id, updated_ms DESC);",
    )
    .map_err(|e| format!("{INVALID}: {e}"))
}

fn table_exists(conn: &Connection) -> Result<bool, String> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='compute_deliveries' AND type='table')",
        [],
        |row| row.get(0),
    )
    .map_err(|e| format!("{INVALID}: {e}"))
}

fn decode_row(row: &rusqlite::Row<'_>) -> Result<DeliveryRecord, String> {
    let delivery_id: String = row.get(0).map_err(|e| format!("{INVALID}: {e}"))?;
    let project_id: String = row.get(1).map_err(|e| format!("{INVALID}: {e}"))?;
    let contract_json: String = row.get(2).map_err(|e| format!("{INVALID}: {e}"))?;
    let state_json: String = row.get(3).map_err(|e| format!("{INVALID}: {e}"))?;
    let cancel_requested: i64 = row.get(4).map_err(|e| format!("{INVALID}: {e}"))?;
    let revision: u64 = row.get(5).map_err(|e| format!("{INVALID}: {e}"))?;
    let created_ms: u64 = row.get(6).map_err(|e| format!("{INVALID}: {e}"))?;
    let updated_ms: u64 = row.get(7).map_err(|e| format!("{INVALID}: {e}"))?;
    let contract: DeliveryContract =
        serde_json::from_str(&contract_json).map_err(|e| format!("{INVALID}: {e}"))?;
    let state: DeliveryState =
        serde_json::from_str(&state_json).map_err(|e| format!("{INVALID}: {e}"))?;
    Ok(DeliveryRecord {
        delivery_id,
        project_id,
        contract,
        state,
        cancel_requested: cancel_requested != 0,
        revision,
        created_ms,
        updated_ms,
    })
}

pub(super) fn create(
    db: &mut Store,
    delivery_id: &str,
    project_id: &str,
    contract: &DeliveryContract,
    state: &DeliveryState,
    now_ms: u64,
) -> Result<DeliveryRecord, String> {
    db.writable()?;
    initialize(&db.conn)?;
    let contract_json =
        serde_json::to_string(contract).map_err(|e| format!("{INVALID}: {e}"))?;
    let state_json = serde_json::to_string(state).map_err(|e| format!("{INVALID}: {e}"))?;
    let repo_root = contract.repo_root.to_string_lossy().into_owned();
    let tx = db
        .conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| format!("{INVALID}: {e}"))?;
    let sources = contract.included_branches.iter().map(|source| source.branch.as_str());
    if let Some(why) = in_the_way(&tx, project_id, &contract.target_branch, sources)? {
        return Err(why);
    }
    tx.execute(
        "INSERT INTO compute_deliveries
         (delivery_id, project_id, repo_root, target_branch, target_base_sha,
          contract_json, state_json, phase, cancel_requested, revision, created_ms, updated_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, 1, ?9, ?9)",
        params![
            delivery_id,
            project_id,
            repo_root,
            contract.target_branch,
            contract.target_base_sha,
            contract_json,
            state_json,
            state.phase.as_str(),
            now_ms,
        ],
    )
    .map_err(|e| format!("{INVALID}: {e}"))?;
    tx.commit().map_err(|e| format!("{INVALID}: {e}"))?;
    lookup(db, project_id, delivery_id)
}

/// Why a delivery of these branches cannot start yet: another one of the project that goes on has one of them. Two that
/// share none move nothing of each other.
pub(super) fn in_the_way<'a>(
    conn: &Connection,
    project_id: &str,
    target: &'a str,
    sources: impl Iterator<Item = &'a str>,
) -> Result<Option<String>, String> {
    let wanted: std::collections::HashSet<&str> = sources.chain([target]).collect();
    let mut stmt = conn
        .prepare(&format!("SELECT delivery_id, contract_json FROM compute_deliveries WHERE project_id=?1 AND {ACTIVE}"))
        .map_err(|e| format!("{INVALID}: {e}"))?;
    let mut rows = stmt.query([project_id]).map_err(|e| format!("{INVALID}: {e}"))?;
    while let Some(row) = rows.next().map_err(|e| format!("{INVALID}: {e}"))? {
        let text = |at: usize| row.get::<_, String>(at).map_err(|e| format!("{INVALID}: {e}"));
        let (id, contract) = (text(0)?, text(1)?);
        let contract: DeliveryContract = serde_json::from_str(&contract).map_err(|e| format!("{INVALID}: {e}"))?;
        let held = contract.included_branches.iter().map(|source| source.branch.as_str()).chain([contract.target_branch.as_str()]);
        let conflict = held.into_iter().find(|branch| wanted.contains(branch));
        if let Some(branch) = conflict {
            return Ok(Some(format!(
                "ya hay una entrega en la nube en curso con la rama «{branch}» ({id:.8}); consúltala o cancélala antes de lanzar otra"
            )));
        }
    }
    Ok(None)
}

pub(super) fn lookup(db: &Store, project_id: &str, prefix: &str) -> Result<DeliveryRecord, String> {
    if !table_exists(&db.conn)? {
        return Err(NOT_FOUND.into());
    }
    let prefix = prefix.trim().to_ascii_lowercase();
    if !(6..=32).contains(&prefix.len()) || !prefix.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("usa al menos los primeros 6 caracteres hexadecimales del ID de la entrega".into());
    }
    let mut stmt = db
        .conn
        .prepare(
            "SELECT delivery_id, project_id, contract_json, state_json, cancel_requested, revision, created_ms, updated_ms
             FROM compute_deliveries
             WHERE project_id=?1 AND delivery_id LIKE ?2
             LIMIT 2",
        )
        .map_err(|e| format!("{INVALID}: {e}"))?;
    let mut rows = stmt
        .query(params![project_id, format!("{prefix}%")])
        .map_err(|e| format!("{INVALID}: {e}"))?;
    let first = rows
        .next()
        .map_err(|e| format!("{INVALID}: {e}"))?
        .ok_or_else(|| NOT_FOUND.to_owned())?;
    let record = decode_row(first)?;
    if rows.next().map_err(|e| format!("{INVALID}: {e}"))?.is_some() {
        return Err("identificador de entrega ambiguo; escribe más caracteres".into());
    }
    Ok(record)
}

pub(super) fn list(db: &Store, project_id: &str) -> Result<Vec<DeliveryRecord>, String> {
    if !table_exists(&db.conn)? {
        return Ok(Vec::new());
    }
    let mut stmt = db
        .conn
        .prepare(
            "SELECT delivery_id, project_id, contract_json, state_json, cancel_requested, revision, created_ms, updated_ms
             FROM compute_deliveries
             WHERE project_id=?1
             ORDER BY updated_ms DESC, delivery_id DESC
             LIMIT 32",
        )
        .map_err(|e| format!("{INVALID}: {e}"))?;
    let mut rows = stmt
        .query([project_id])
        .map_err(|e| format!("{INVALID}: {e}"))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next().map_err(|e| format!("{INVALID}: {e}"))? {
        out.push(decode_row(row)?);
    }
    Ok(out)
}

pub(super) fn find_optional(
    db: &Store,
    project_id: &str,
    prefix: &str,
) -> Result<Option<DeliveryRecord>, String> {
    if !table_exists(&db.conn)? {
        return Ok(None);
    }
    let prefix = prefix.trim().to_ascii_lowercase();
    if !(6..=32).contains(&prefix.len()) || !prefix.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(None);
    }
    let mut stmt = db
        .conn
        .prepare(
            "SELECT delivery_id, project_id, contract_json, state_json, cancel_requested, revision, created_ms, updated_ms
             FROM compute_deliveries
             WHERE project_id=?1 AND delivery_id LIKE ?2
             LIMIT 2",
        )
        .map_err(|e| format!("{INVALID}: {e}"))?;
    let mut rows = stmt
        .query(params![project_id, format!("{prefix}%")])
        .map_err(|e| format!("{INVALID}: {e}"))?;
    let Some(first) = rows.next().map_err(|e| format!("{INVALID}: {e}"))? else {
        return Ok(None);
    };
    let record = decode_row(first)?;
    if rows.next().map_err(|e| format!("{INVALID}: {e}"))?.is_some() {
        return Err("identificador de entrega ambiguo; escribe más caracteres".into());
    }
    Ok(Some(record))
}

pub(super) fn owned_run_ids(
    db: &Store,
    project_id: &str,
) -> Result<std::collections::HashSet<String>, String> {
    let mut ids = std::collections::HashSet::new();
    for rec in list(db, project_id)? {
        if let Some(id) = rec.state.active_run_id {
            ids.insert(id);
        }
        ids.extend(rec.state.build_run_ids);
        ids.extend(rec.state.repair_run_ids);
        if let Some(id) = rec.state.verified_deliver_run_id {
            ids.insert(id);
        }
        if let Some(id) = rec.state.verified_full_run_id {
            ids.insert(id);
        }
        if let Some(id) = rec.state.verified_linux_run_id {
            ids.insert(id);
        }
        if let Some(id) = rec.state.verified_windows_run_id {
            ids.insert(id);
        }
    }
    Ok(ids)
}

pub(super) fn open(db: &Store, project_id: &str) -> Result<Vec<DeliveryRecord>, String> {
    Ok(list(db, project_id)?
        .into_iter()
        .filter(|r| !r.state.phase.is_terminal())
        .collect())
}

pub(super) fn update(
    db: &mut Store,
    old: &DeliveryRecord,
    next_state: DeliveryState,
    now_ms: u64,
) -> Result<DeliveryRecord, String> {
    db.writable()?;
    initialize(&db.conn)?;
    let state_json = serde_json::to_string(&next_state).map_err(|e| format!("{INVALID}: {e}"))?;
    let tx = db
        .conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| format!("{INVALID}: {e}"))?;
    let changed = tx
        .execute(
            "UPDATE compute_deliveries
             SET state_json=?1, phase=?2, revision=revision+1, updated_ms=?3
             WHERE delivery_id=?4 AND project_id=?5 AND revision=?6",
            params![
                state_json,
                next_state.phase.as_str(),
                now_ms,
                old.delivery_id,
                old.project_id,
                old.revision,
            ],
        )
        .map_err(|e| format!("{INVALID}: {e}"))?;
    if changed != 1 {
        return Err(CHANGED.into());
    }
    tx.commit().map_err(|e| format!("{INVALID}: {e}"))?;
    lookup(db, &old.project_id, &old.delivery_id)
}

pub(super) fn request_cancel(
    db: &mut Store,
    old: &DeliveryRecord,
    now_ms: u64,
) -> Result<DeliveryRecord, String> {
    db.writable()?;
    initialize(&db.conn)?;
    let tx = db
        .conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| format!("{INVALID}: {e}"))?;
    let changed = tx
        .execute(
            "UPDATE compute_deliveries
             SET cancel_requested=1, revision=revision+1, updated_ms=?1
             WHERE delivery_id=?2 AND project_id=?3 AND revision=?4",
            params![now_ms, old.delivery_id, old.project_id, old.revision],
        )
        .map_err(|e| format!("{INVALID}: {e}"))?;
    if changed != 1 {
        return Err(CHANGED.into());
    }
    tx.commit().map_err(|e| format!("{INVALID}: {e}"))?;
    lookup(db, &old.project_id, &old.delivery_id)
}

pub(super) fn lock_delivery(db: &Store, delivery_id: &str) -> Result<PrivateLock, String> {
    if !private::safe_dir(&db.dir) {
        return Err(private::UNSAFE.into());
    }
    private::lock(&db.dir.join(format!(".delivery-{delivery_id}.lock")))
        .map_err(|_| FOLLOWED.into())
}

/// Whether some process goes on with it now. One that took it only to look gives it back at once.
pub(in crate::aether::compute::auto) fn followed(db: &Store, delivery_id: &str) -> bool {
    lock_delivery(db, delivery_id).is_err_and(|why| why == FOLLOWED)
}

/// Whether that is the reason why it was not taken up.
pub(in crate::aether::compute::auto) fn is_followed(why: &str) -> bool { why == FOLLOWED }
