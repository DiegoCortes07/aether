//! An operator can report lost contact, not manufacture a node receipt.
//! Until a real result or a separate external-stop attestation, retain all holds.
use super::{
    continuity, machines, node, remote::{self, Target},
    store::{Observation, Outcome, Phase, Record, Store, AGENT_FILTER},
};
use aether_run::{agent::recipe_profile, sha256, Run};
use rusqlite::{params, Connection};
use serde_json::json;

#[cfg(test)]
mod tests;

const DECLARED: &str = "operator-reported-loss-v1";
const CLOSED: &str = "operator-confirmed-retirement-v1";
const MARGIN_MS: u64 = 120_000;
const USAGE: &str = "Usa /equipos perdida <alias> <id completo> en el proyecto del intento.";
const INVALID: &str = "Solo se admite un intento Linux o de un agente abierto de este proyecto y equipo. No se cambió nada.";
const STALE: &str = "La confirmación no coincide, venció o cambió el intento o el equipo. Revisa /equipos perdida.";
const UNKNOWN: &str = "No se pudo comprobar la declaración de pérdida. Revisa el registro local de Compute.";
const WAIT: &str = "La pérdida de contacto no demuestra el fin del proceso y no libera la reserva local.";
const FINAL: &str = "Cierre incompleto por declaración del operador. No hay recibo de parada ni resultado aceptado.";

fn marker(db: &Connection, r: &Record) -> Result<Option<u64>, String> {
    db.query_row(
        "SELECT max(revision) FROM run_events WHERE run_id=?1 AND revision<=?2 AND kind=?3",
        params![r.id(), r.revision, DECLARED], |row| row.get(0),
    ).map_err(|_| UNKNOWN.into())
}

/// Check under the same write lock as the offer. A second alias or destination
/// must not turn a lost run into an automatic retry.
pub(super) fn allow_offer(db: &Connection, run: &Run) -> Result<(), String> {
    let agent = match run.recipe.name.as_str() {
        "full" | "release" | aether_run::windows_release::RECIPE | super::auto::delivery::RECIPE => false,
        name if recipe_profile(name).is_some() => true,
        _ => return Ok(()),
    };
    let agent_scoped = agent
        && machines::has_cap(db, &run.destination, aether_run::agent::CONCURRENCY_CAPABILITY).unwrap_or(false);
    let held: bool = db.query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM runs r JOIN run_events e ON r.run_id=e.run_id
         WHERE r.project_id=?1 AND r.state IN ('offered','active','uncertain')
           AND e.kind=?2 AND e.revision<=r.revision
           AND ((?3 AND {AGENT_FILTER} AND (NOT ?5 OR r.commit_sha=?4)) OR
                (NOT ?3 AND r.recipe IN ('full','release','release-windows','deliver') AND r.commit_sha=?4)))"),
        params![run.project, DECLARED, agent, run.source_sha, agent_scoped], |row| row.get(0),
    ).map_err(|_| UNKNOWN)?;
    if held {
        Err("Hay un intento sin conciliar tras una pérdida de contacto. Revisa /ausencia y /equipos perdida; no se lanzó otro.".into())
    } else { Ok(()) }
}

pub(super) fn closed_by_user(r: &Record) -> bool {
    r.phase == Phase::Ended && r.outcome == Some(Outcome::Incomplete)
        && r.receipt.as_ref().is_some_and(|v| v["reason"] == CLOSED
            && v["state"] == "closed_locally" && v["run"] == r.id()
            && v["epoch"] == r.plan.run.epoch && v["attempt"] == 1)
}

pub(super) fn history(db: &Connection, r: &Record) -> Result<String, String> {
    if r.phase == Phase::Proposed { return Ok(String::new()); }
    let Some(_) = marker(db, r)? else { return Ok(String::new()); };
    if closed_by_user(r) { return Ok(format!("\n{FINAL}")); }
    if r.phase == Phase::Ended {
        return Ok("\nRespuesta del equipo posterior a la declaración de pérdida de contacto. Se conserva la declaración.".into());
    }
    Ok(format!("\nSe registró una pérdida de contacto. {WAIT}\n/equipos perdida {} {}",
        r.plan.run.destination, r.id()))
}

fn original(r: &Record) -> Result<Target, String> {
    match r.plan.run.recipe.name.as_str() {
        "full" | "release" | aether_run::windows_release::RECIPE | super::auto::delivery::RECIPE => node::bound_target(r),
        _ if r.agent().is_some() => continuity::bound_target(r),
        _ => Err(INVALID.into()),
    }
}

struct Review {
    closing: bool,
    proof: String,
    fingerprint: String,
    user: String,
}

impl Review {
    // No network permission is needed to annotate a frozen route. The current
    // registry may already be blocked, re-keyed, or have revoked this project.
    fn load(db: &Connection, r: &Record, alias: &str, issued: u64) -> Result<Self, String> {
        if !matches!(r.phase, Phase::Offered | Phase::Uncertain | Phase::Active)
            || !machines::alias_ok(alias) || r.plan.run.destination != alias
            || r.plan.run.epoch != 1 || r.outcome.is_some() {
            return Err(INVALID.into());
        }
        let permit = r.plan.run.permit.deadline_ms;
        if issued < r.changed_ms || issued.saturating_sub(permit) < MARGIN_MS {
            return Err("Espera al vencimiento del permiso y dos minutos adicionales. Un corte no demuestra que haya terminado.".into());
        }
        let target = original(r)?;
        if !machines::endpoint_ok(&target.host, &target.user, target.port)
            || !machines::valid_fingerprint(&target.fingerprint) {
            return Err(INVALID.into());
        }
        let machine = machines::get(db, alias)?.ok_or(INVALID)?;
        let closing = r.phase == Phase::Uncertain && marker(db,r)? == Some(r.revision);
        let proof = sha256(remote::encode(&(
            "loss-v1", r.id(), &r.digest, &r.account, r.revision, alias,
            machine.revision, &machine.fingerprint, closing, issued,
        ))?.as_bytes());
        Ok(Self { closing, proof, fingerprint:target.fingerprint, user:target.user })
    }

    fn step(&self) -> (&'static str, &'static str) {
        if self.closing { ("cerrar", "verifique-fin") } else { ("declarar", "puede-seguir") }
    }

    fn card(&self, r: &Record, now: u64) -> String {
        let id = r.id();
        let alias = &r.plan.run.destination;
        let (action, acknowledgement) = self.step();
        let (role, cmd) = match r.plan.run.recipe.name.as_str() {
            _ if r.agent().is_some() => (r.agent_name(), "llevar"),
            recipe => (recipe, "compilar"),
        };
        let warning = if self.closing {
            "Cierre local irreversible, sin resultado. Solo confirma si comprobaste por otra vía que este intento ya no puede seguir ejecutándose y no falta recoger nada. El cierre libera la reserva local; otro encargo exigirá su propia confirmación."
        } else {
            "Declara la pérdida de contacto solo si no puedes conciliar el intento. El proceso puede seguir en marcha. No se libera la reserva, no se repite el trabajo y aún puedes consultar el mismo intento."
        };
        format!("Pérdida de contacto · {role} · intento 1 · {id}\nProyecto {} · commit {}\nDestino original: {} en {alias} · {}\n{warning}\nNo se tocó el equipo, la cuenta ni la facturación. Un reloj vencido no prueba una parada.\nSi recuperaste el acceso, consulta primero: /{cmd} actualizar {id}\nSolo para esta revisión, durante 15 minutos:\n/equipos perdida {alias} {id} {action} {now} {} {acknowledgement}",
            r.plan.run.project, r.plan.run.source_sha, self.user, self.fingerprint, &self.proof[..24])
    }
}

pub(super) fn command(
    store: &mut Store, project: Option<&str>, words: &[String], now: u64,
) -> Result<String, String> {
    let project = project.ok_or(USAGE)?;
    let [_, alias, id, tail @ ..] = words else { return Err(USAGE.into()); };
    if id.len() != 32 { return Err(USAGE.into()); }
    let old = store.lookup(project,id)?;
    if old.id() != id.as_str() { return Err(INVALID.into()); }
    if tail.is_empty() { return Ok(Review::load(&store.conn, &old, alias, now)?.card(&old, now)); }
    let [step, stamp, token, ack] = tail else { return Err(USAGE.into()); };
    let issued = stamp.parse::<u64>().map_err(|_| STALE)?;
    if issued > now || now - issued >= remote::EXPIRY || issued.to_string() != *stamp {
        return Err(STALE.into());
    }
    let closing = step == "cerrar";
    // Never strand a terminal response behind a locally closed attempt.
    // Check both lanes without waiting, then recheck revision and card under
    // the normal SQLite write transaction. No remote I/O occurs here.
    if old.phase == Phase::Ended || old.plan.run.destination != *alias { return Err(INVALID.into()); }
    original(&old)?;
    let _reply = remote::exchange_guard(store, &old, false)?;
    let _stop = remote::exchange_guard(store, &old, true)?;
    let receipt = json!({
        "reason":CLOSED, "state":"closed_locally", "run":old.id(), "attempt":1,
        "epoch":old.plan.run.epoch, "operator_ms":now, "last_observation":old.receipt
    });
    let observed = if closing {
        Observation::Finished(Outcome::Incomplete, &receipt)
    } else { Observation::Unknown };
    let result = store.observe_checked(&old, observed, now, |tx| {
        let current = Store::lookup_in(tx, project, id)?;
        if current.revision != old.revision || current.digest != old.digest { return Err(STALE.into()); }
        let review = Review::load(tx, &current, alias, issued)?;
        if review.step() != (step.as_str(), ack.as_str()) || token.as_str() != &review.proof[..24] {
            return Err(STALE.into());
        }
        Ok(Some(if closing { CLOSED } else { DECLARED }))
    })?;
    if closing {
        Ok(format!("{FINAL}\nNo se cerró ninguna cuenta ni se detuvieron cargos. Revisa /equipos baja {alias} y, si corresponde, /gasto manual."))
    } else {
        Ok(format!("Se registró la pérdida de contacto de {}. {WAIT}\nSi más adelante compruebas el fin por otra vía, vuelve a consultar /equipos perdida {alias} {id}.", result.id()))
    }
}
