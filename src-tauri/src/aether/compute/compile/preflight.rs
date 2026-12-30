//! An operator-authorized observation, never a launch or an approval.
use super::{node, Phase, Record, Store};
use crate::aether::compute::{controller, machines, remote::{self, Target, Transport}};
use serde_json::{json, Value};
use std::fmt::Write as _;

#[cfg(test)]
mod tests;

const STALE: &str = "La propuesta venció, cambió el equipo o la huella no coincide. Revisa /compilar ver antes de decidir.";
const UNKNOWN: &str = "No se pudo confirmar la preparación del equipo. Esta consulta no inició ninguna compilación.";

fn binding(db: &Store, draft: &Record, key: &str, now: u64, wire: &str) -> Result<(Target, machines::Machine), String> {
    let record = db.lookup(&draft.plan.run.project, draft.id())?;
    if record.phase != Phase::Proposed || record.revision != draft.revision || record.digest != draft.digest
        || record.challenge() != key || now < record.created_ms || now >= record.plan.expires_ms {
        return Err(STALE.into());
    }
    let run = &record.plan.run;
    let target = node::target(&record)?;
    if Target::bind(&db.conn, run, machines::Role::Build, wire)? != target {
        return Err(STALE.into());
    }
    let machine = target.current(&db.conn, run)?;
    Ok((target, machine))
}

pub(super) fn inspect(
    db: &Store, draft: &Record, key: &str, now: impl Fn() -> u64, send: &Transport<'_>,
) -> Result<String, String> {
    db.writable()?; // The only possible mutation here is blocking a rejected host key.
    let run = &draft.plan.run;
    let wire = remote::encode(run)?;
    let (target, machine) = binding(db, draft, key, now(), &wire)?;
    let body = json!({
        "op":"preflight", "v":1, "rid":draft.revision, "run":draft.id(), "attempt":1,
        "epoch":run.epoch, "spec_sha":target.wire_sha, "spec":wire
    });
    let answer = match send(&db.dir, &machine, &body) {
        Ok(answer) if answer["rid"] == draft.revision => answer,
        Err(error) if error.starts_with("host_key_rejected:") => {
            machines::block_pin(&db.conn, &machine.id, machine.revision, now())?;
            return Err("SSH rechazó la clave del servidor. Equipo bloqueado; revisa /equipos.".into());
        }
        _ => return Err(UNKNOWN.into()),
    };
    if let Some((_, reason)) = controller::denial(&answer) { return Err(reason.into()); }
    if answer["ok"] == false && answer["error"]["code"] == "denied" {
        return Err(match answer["error"]["reason"].as_str() {
            Some("project_not_allowed" | "recipe_not_allowed") =>
                "El nodo no admite el proyecto o la receta. Revisa la política en el equipo.",
            Some("permit_expired") => STALE,
            _ => UNKNOWN,
        }.into());
    }
    let result = &answer["result"];
    if answer["ok"] != true || !answer.as_object().is_some_and(|o| o.len() == 3)
        || result["run"] != draft.id() || result["attempt"] != 1 || result["epoch"] != run.epoch
        || result["spec_sha"] != target.wire_sha || result["machine"] != target.machine
        || result["project"] != run.project || result["commit"] != run.source_sha
        || result["recipe"] != run.recipe.name {
        return Err(UNKNOWN.into());
    }
    let queue_info = match result.as_object().map(serde_json::Map::len) {
        Some(13) => None,
        Some(16) => {
            let active = result["active_builds"].as_u64().filter(|n| *n <= 1024).ok_or(UNKNOWN)?;
            let queued = result["queued_builds"].as_u64().filter(|n| *n <= 1024).ok_or(UNKNOWN)?;
            let max = result["max_builds"].as_u64().filter(|n| *n >= 1 && *n <= 1024).ok_or(UNKNOWN)?;
            Some((active, queued, max))
        }
        _ => return Err(UNKNOWN.into()),
    };
    // An observation that crossed a cancellation or revocation is stale.
    binding(db, draft, key, now(), &wire)?;
    render(draft, result, target.busy(&db.conn)?, queue_info)
}

fn render(draft: &Record, result: &Value, local_busy: bool, queue_info: Option<(u64, u64, u64)>) -> Result<String, String> {
    let environment = match result["environment"].as_str() {
        Some("ok") => None,
        Some("tool_missing") => Some("Falta una herramienta fija o no se pudo comprobar su versión."),
        Some("toolchain_changed") => Some("Las herramientas no coinciden con el registro de versiones. Revisa la caché."),
        Some("cache_unavailable") => Some("Falta la caché sin conexión o el registro de versiones está incompleto."),
        Some("isolation_unavailable") => Some("Revisa la instalación protegida de aether-node para la red aislada."),
        Some("unknown") => Some("No se confirmó el entorno de compilación."),
        _ => return Err(UNKNOWN.into()),
    };
    let flag = |key: &str| result[key].as_bool().ok_or(UNKNOWN);
    let mut warnings = Vec::new();
    if let Some(reason) = environment { warnings.push(reason); }
    if !flag("systemd")? { warnings.push("Falta confirmar systemd persistente y el aislamiento básico."); }
    if !flag("space")? { warnings.push("No se confirmaron 40 GiB libres en el disco de trabajo."); }
    if !flag("source")? { warnings.push("El nodo no confirmó el commit. No se envió código."); }
    let node_busy = flag("busy")?;
    let will_queue = queue_info.is_some_and(|(active, queued, max)| active >= max || queued > 0);
    let hard_busy = match queue_info {
        None => node_busy || local_busy,
        Some((active, queued, max)) => (node_busy && active < max && queued == 0) || local_busy,
    };
    if hard_busy { warnings.push("Equipo ocupado o con un intento sin cerrar. Revisa /ausencia."); }
    let run = &draft.plan.run;
    let mut out = format!("Linux · {} · {} · {}\nCommit {}", run.destination, run.recipe.name, draft.id(), run.source_sha);
    if warnings.is_empty() {
        if will_queue {
            out.push_str("\nSin impedimentos observados: entorno, caché, systemd, 40 GiB libres y commit. Al confirmar entrará en cola FIFO.");
        } else {
            out.push_str("\nSin impedimentos observados: entorno, caché, systemd, 40 GiB libres y commit. El equipo parece disponible.");
        }
    } else {
        for reason in &warnings { let _ = write!(out, "\n· {reason}"); }
    }
    if let Some((active, queued, max)) = queue_info {
        let _ = write!(out, "\nCapacidad en la VM: {active}/{max} en curso · {queued} en cola.");
        if will_queue && !warnings.is_empty() {
            out.push_str(" Al confirmar entrará en cola FIFO.");
        }
    }
    let _ = write!(out, "\nNo se inició ni se reservó trabajo. El estado puede cambiar. Revisa /compilar ver {}.", draft.id());
    Ok(out)
}
