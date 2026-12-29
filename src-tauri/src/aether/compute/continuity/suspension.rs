//! An exited quota hold can be closed with a partial seal, never as a success.
//! Events reported by the remote activity feed do not confer this authority.
use super::*;

const REFUSED: &str = "necesitas una espera por cuota confirmada y la huella de suspensión de esa tarea";
const UNAVAILABLE: &str = "no hay una suspensión por cuota autorizada y confirmada para este encargo";

fn code(r: &Record, state: &str, reason: &str) -> Option<i64> {
    let receipt = r.receipt.as_ref()?;
    let exit = receipt["exit_code"].as_i64()?;
    let spec = r.plan.route["target"]["wire_sha"].as_str()?;
    let exact = json!({"state":state,"reason":reason,"exit_code":exit,"spec_sha":spec,"attempt":1});
    (r.handle.as_deref() == Some(r.id()) && (1..=255).contains(&exit) && receipt == &exact).then_some(exit)
}

pub(super) fn waiting(r: &Record) -> Option<i64> {
    code(r, "waiting", "quota")
}

// The plan digest covers the project, destination, approved identity, task,
// checkout and wire hash. The receipt also fixes the one allowed attempt.
fn proof(r: &Record, exit: i64) -> String {
    sha256(format!("quota-suspend-v1:{}:{}:1:{}:{exit}",r.id(),r.digest,r.plan.run.epoch).as_bytes())
}

pub(in crate::aether::compute) fn key(r: &Record) -> Option<String> {
    if r.phase != Phase::Active || r.stop_requested || r.outcome.is_some() { return None; }
    bound_target(r).ok()?;
    Some(format!("pausa-{}", &proof(r,waiting(r)?)[..16]))
}

pub(in crate::aether::compute) fn authorize(
    db: &mut Store, r: &Record, confirmation: &str, now: u64,
) -> Result<(Record,i64),String> {
    if key(r).as_deref() != Some(confirmation) { return Err(REFUSED.into()); }
    let exit = waiting(r).ok_or(REFUSED)?;
    let pending = db.request_suspension(r,&proof(r,exit),now)?;
    Ok((pending,exit))
}

pub(super) fn requested(db: &Store, r: &Record, exit: i64) -> Result<bool,String> {
    Store::requested_suspension(&db.conn,r,&proof(r,exit))
}

/// Recheck both the local authorization and the terminal response. A cancelled
/// task, an ordinary incomplete receipt and a held task cannot enter this path.
pub(in crate::aether::compute) fn target(db: &Store, r: &Record) -> Result<Target,String> {
    target_in(&db.conn, r)
}

pub(super) fn target_in(db: &rusqlite::Connection, r: &Record) -> Result<Target,String> {
    if r.phase != Phase::Ended || r.stop_requested || r.outcome != Some(Outcome::Incomplete) {
        return Err(UNAVAILABLE.into());
    }
    let exit = code(r,"suspended","quota_checkpoint").ok_or(UNAVAILABLE)?;
    if !Store::requested_suspension(db,r,&proof(r,exit))? { return Err(UNAVAILABLE.into()); }
    bound_target(r)
}
