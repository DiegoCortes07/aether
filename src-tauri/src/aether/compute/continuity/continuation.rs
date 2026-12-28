//! A new proposal for the same agent can reference one explicitly suspended predecessor.
//! Neither reviewing a checkpoint nor preparing a proposal starts an agent.
use super::{remote::Target, suspension, Checkout, Record, Route, Store};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

const INVALID: &str = "la suspensión o el código ha cambiado; revisa el encargo original";
const LINK_ERROR: &str = "no se pudo comprobar la continuación; no se inició otra sesión";

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Binding {
    pub predecessor: String,
    digest: String,
    revision: u64,
    offer_sha: String,
    pub tree: String,
}

#[cfg(test)]
mod tests;

// The fresh proposal has its own wire hash and current operator cutoff. A
// routine probe may also advance the registration revision. Everything else,
// including the grant revision and exact agent profile, must be identical.
pub(super) fn check_destination(mut previous: Target, current: &Target) -> Result<(), String> {
    previous.wire_sha.clone_from(&current.wire_sha);
    previous.machine_revision = current.machine_revision;
    previous.manual_window.clone_from(&current.manual_window);
    previous.stops_ms = current.stops_ms;
    if previous != *current {
        return Err("cambiaron el equipo, el usuario, la identidad, el perfil o el permiso desde la suspensión".into());
    }
    Ok(())
}

pub(super) fn successor(db: &Connection, id: &str) -> Result<Option<String>, String> {
    let exists: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='compute_agent_successors')",
        [], |row| row.get(0),
    ).map_err(|_| LINK_ERROR)?;
    if !exists { return Ok(None); }
    let successor: Option<String> = db.query_row(
        "SELECT successor FROM compute_agent_successors WHERE predecessor=?1",
        [id], |row| row.get(0),
    ).optional().map_err(|_| LINK_ERROR)?;
    if successor.as_deref().is_some_and(|id| !full_id(id)) { return Err(LINK_ERROR.into()); }
    Ok(successor)
}

fn full_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Validate at preview and again at confirmation. A changed package, parent,
/// tree or operator receipt must not inherit a draft's challenge.
pub(super) fn review(
    db: &Store, repo: &Checkout<'_>, project: &str, id: &str, local: &str,
) -> Result<(Target, Binding), String> {
    if !full_id(id) { return Err("usa el identificador completo de la tarea suspendida".into()); }
    let prior = db.lookup(project, id)?;
    let target = suspension::target(db, &prior)?;
    if let Some(next) = successor(&db.conn, id)? {
        return Err(format!("ya confirmaste una continuación; consulta /llevar ver {next}"));
    }
    let (offer_sha, tree) = super::results::checkpoint_for_commit(db, repo, &prior, local)?;
    Ok((target, Binding {
        predecessor: id.to_owned(), digest: prior.digest, revision: prior.revision, offer_sha, tree,
    }))
}

pub(super) fn recheck(
    db: &Store, repo: &Checkout<'_>, run: &Record, target: &Target, expected: &Binding,
) -> Result<(), String> {
    let spec = &run.plan.run;
    let (prior, actual) = review(db, repo, &spec.project, &expected.predecessor, &spec.source_sha)?;
    if actual != *expected { return Err(INVALID.into()); }
    check_destination(prior, target)
}

/// Only called inside the IMMEDIATE offer transaction after Target::reserve.
/// The successor's sealed plan already contains the complete binding. The
/// unique pair survives unknown delivery, cancellation and eventual closure.
pub(super) fn reserve(db: &Connection, r: &Record) -> Result<(), String> {
    let saved: Route = serde_json::from_value(r.plan.route.clone()).map_err(|_| INVALID)?;
    let Some(binding) = saved.continuation else { return Ok(()); };
    let prior = Store::lookup_in(db, &r.plan.run.project, &binding.predecessor)?;
    if prior.id() != binding.predecessor || prior.digest != binding.digest || prior.revision != binding.revision {
        return Err(INVALID.into());
    }
    check_destination(suspension::target_in(db, &prior)?, &saved.target)?;
    // The storage state is "ended"; "suspended" belongs to the typed receipt.
    let closed: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM attempts WHERE run_id=?1 AND attempt=1
         AND epoch=?2 AND state='ended' AND ended_ms IS NOT NULL)",
        params![prior.id(), prior.plan.run.epoch], |row| row.get(0),
    ).map_err(|_| LINK_ERROR)?;
    if !closed { return Err(INVALID.into()); }
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS compute_agent_successors (
            predecessor TEXT PRIMARY KEY REFERENCES runs(run_id),
            successor TEXT NOT NULL UNIQUE REFERENCES runs(run_id),
            CHECK (predecessor != successor)
        ) STRICT;",
    ).map_err(|_| LINK_ERROR)?;
    let inserted = db.execute(
        "INSERT INTO compute_agent_successors(predecessor,successor) VALUES(?1,?2)
         ON CONFLICT(predecessor) DO NOTHING",
        params![prior.id(), r.id()],
    ).map_err(|_| LINK_ERROR)?;
    if inserted != 1 { return Err("esta suspensión ya tiene una continuación reservada".into()); }
    Ok(())
}
