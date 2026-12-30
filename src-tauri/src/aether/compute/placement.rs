//! Deterministic, read-only advice about explicitly eligible build destinations.
use super::{machines::{self, Machine, MachineTrust, Role}, node, remote, store::{Outcome, Phase, Store}};
use aether_run::Recipe;

#[cfg(test)]
#[path = "placement/tests.rs"]
mod tests;

const HISTORY_WINDOW_MS: u64 = 90 * 24 * 60 * 60 * 1000;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Ranked {
    alias: String,
    trust: &'static str,
    duration_secs: Option<u64>,
    queue_capacity: Option<(usize, usize)>,
}

/// Render local destination evidence only. This does not create a plan, choose a
/// machine, change permissions, refresh a probe, or contact an executor/provider.
pub(super) fn summary(
    db: &Store,
    project: &str,
    level: &str,
    now: u64,
) -> Result<String, String> {
    if !machines::project_ok(project) || !matches!(level, "full" | "release") {
        return Err("Usa /compilar destinos full o /compilar destinos release desde un proyecto seleccionado.".into());
    }

    let has_registry: bool = db.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='compute_machines')",
        [], |row| row.get(0),
    ).map_err(|_| "no se pudo consultar el registro de equipos")?;
    let all = if has_registry { machines::list(&db.conn)? } else { Vec::new() };
    let mut ranked = Vec::new();
    let mut excluded = Vec::new();
    for machine in &all {
        if !machines::alias_ok(&machine.id) {
            excluded.push((
                "equipo omitido".into(),
                "el registro local contiene un alias inválido".into(),
            ));
            continue;
        }
        // Use the same recipe and permission checks as a proposed run.
        let (target, recipe) = match bind_preview(db, project, level, machine, now) {
            Ok(target) => target,
            Err(reason) => {
                excluded.push((machine.id.clone(), format!("no elegible: {}", explain_target_error(&reason))));
                continue;
            }
        };
        if let Some(reason) = busy_note(db, &target, project)? {
            excluded.push((machine.id.clone(), reason));
            continue;
        }
        let queue_capacity = if machines::has_cap(&db.conn, &machine.id, aether_run::BUILD_QUEUE_CAPABILITY).unwrap_or(false) {
            Some((target.active_count(&db.conn)?, aether_run::MAX_CONCURRENT_BUILDS))
        } else {
            None
        };
        ranked.push(Ranked {
            alias: machine.id.clone(),
            trust: trust_label(machine.trust),
            duration_secs: last_success(db, project, &target, &recipe, now)?,
            queue_capacity,
        });
    }
    rank(&mut ranked);
    excluded.sort_by(|a, b| a.0.cmp(&b.0));

    let mut output = format!(
        "Destinos Linux para {level} · asesoría local, sin conexión ni ejecución.\n\
         Ningún equipo se selecciona automáticamente; decide con /compilar {level} <SHA completo> en <alias>.\n"
    );
    if ranked.is_empty() {
        output.push_str("No hay equipos elegibles para este proyecto. El PC no es un destino alternativo.\n");
    } else {
        output.push_str("Orden consultivo (medición comparable más rápida; luego alias):\n");
        for (index, row) in ranked.iter().enumerate() {
            let machine = all
                .iter()
                .find(|machine| machine.id == row.alias)
                .expect("ranked machine came from registry");
            let duration = row.duration_secs.map(format_duration).unwrap_or_else(|| "sin historial comparable en 90 días".into());
            let capacity = match row.queue_capacity {
                Some((active, max)) if active >= max => format!(" · cupos: {active}/{max} en curso (entrará en cola FIFO)"),
                Some((active, max)) => format!(" · cupos: {active}/{max} en curso"),
                None => String::new(),
            };
            output.push_str(&format!(
                "{}. {} · {} · RAM total sondeada: {} MiB · último éxito comparable: {}{}\n",
                index + 1, row.alias, row.trust, machine.memory_mib.unwrap_or_default(), duration, capacity,
            ));
        }
    }
    if !excluded.is_empty() {
        output.push_str("Excluidos:\n");
        for (alias, reason) in excluded {
            output.push_str(&format!("- {alias}: {reason}.\n"));
        }
    }
    if level == "full" {
        output.push_str(
            "Alternativa explícita: GitHub Actions solo para un commit publicado; consulta /compilar full <SHA completo> en github. No se ha validado ni ejecutado desde esta vista.\n",
        );
    }
    output.push_str("La sonda y los permisos actuales son evidencia local; no se actualizan aquí.");
    Ok(output)
}

pub(super) fn busy_note(
    db: &Store,
    target: &remote::Target,
    project: &str,
) -> Result<Option<String>, String> {
    let generic = "ocupado por un trabajo remoto pendiente o de resultado incierto; no se reserva ni se lanza nada. Vuelve a consultar /compilar destinos después de resolverlo y confirma solo si la propuesta sigue vigente";
    match target.capacity(&db.conn, project)? {
        remote::Capacity::Clear => Ok(None),
        remote::Capacity::OtherProject => Ok(Some(generic.into())),
        remote::Capacity::SameProject(id) => {
            let valid = db.lookup(project, &id).ok().is_some_and(|record| {
                record.id() == id.as_str()
                    && record.plan.run.project == project
                    && matches!(record.plan.run.recipe.name.as_str(), "full" | "release" | aether_run::windows_release::RECIPE)
                    && matches!(record.phase, Phase::Offered | Phase::Active | Phase::Uncertain)
                    && node::target(&record).is_ok_and(|saved| {
                        saved.role == Role::Build && saved.fingerprint == target.fingerprint
                    })
            });
            if valid {
                Ok(Some(format!(
                    "ocupado por el trabajo {id}. Para comprobarlo:\n/compilar actualizar {id}\nNo se reserva ni se lanza nada. Después consulta /compilar destinos y confirma solo si la propuesta sigue vigente"
                )))
            } else {
                Ok(Some(generic.into()))
            }
        }
    }
}

fn explain_target_error(reason: &str) -> String {
    if reason.starts_with("no hay un permiso vigente") {
        "no supera el estado activo, la confianza fijada, el rol build o el permiso de este proyecto; revisa /equipos"
            .into()
    } else {
        reason.to_owned()
    }
}

fn bind_preview(
    db: &Store,
    project: &str,
    level: &str,
    machine: &Machine,
    now: u64,
) -> Result<(remote::Target, Recipe), String> {
    let run = super::node::plan(&db.conn, project, &"0".repeat(40), level, &machine.id, now)?;
    let wire = remote::encode(&run)?;
    let target = remote::Target::bind(&db.conn, &run, Role::Build, &wire)?;
    Ok((target, run.recipe))
}

fn last_success(
    db: &Store,
    project: &str,
    target: &remote::Target,
    recipe: &Recipe,
    now: u64,
) -> Result<Option<u64>, String> {
    let level = recipe.name.as_str();
    let cutoff = i64::try_from(now.saturating_sub(HISTORY_WINDOW_MS))
        .map_err(|_| "la hora de la consulta está fuera de rango")?;
    let ids = {
        let mut statement = db.conn.prepare(
            "SELECT run_id FROM runs
             WHERE project_id=?1 AND destination=?2 AND recipe=?3 AND state='ended' AND outcome='passed' AND changed_ms BETWEEN ?4 AND ?5
             ORDER BY changed_ms DESC,run_id LIMIT 100",
        ).map_err(|_| "no se pudo leer la duración comparable")?;
        let rows = statement
            .query_map(
                rusqlite::params![project, target.machine, level, cutoff, now],
                |row| row.get::<_, String>(0),
            )
            .map_err(|_| "no se pudo leer la duración comparable")?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|_| "no se pudo leer la duración comparable")?
    };
    for id in ids {
        let record = db.lookup(project, &id)?;
        if &record.plan.run.recipe != recipe { continue; }
        let previous = match super::node::target(&record) {
            Ok(target) => target,
            Err(_) => continue,
        };
        let same_executor = previous.machine == target.machine && previous.user == target.user
            && previous.host == target.host && previous.port == target.port
            && previous.fingerprint == target.fingerprint && previous.identity == target.identity
            && previous.trust == target.trust;
        if record.phase != Phase::Ended || record.outcome != Some(Outcome::Passed) || !same_executor {
            continue;
        }
        if let Some(seconds) = validated_active_seconds(&record, &previous, level) {
            return Ok(Some(seconds));
        }
    }
    Ok(None)
}

fn validated_active_seconds(
    record: &super::store::Record,
    target: &remote::Target,
    level: &str,
) -> Option<u64> {
    let receipt = record.receipt.as_ref()?;
    let wire = remote::encode(&record.plan.run).ok()?;
    (target.role == Role::Build
        && target.machine == record.plan.run.destination
        && target.wire_sha == aether_run::sha256(wire.as_bytes())
        && receipt["run"].as_str() == Some(record.id())
        && receipt["epoch"].as_u64() == Some(record.plan.run.epoch)
        && receipt["attempt"].as_u64() == Some(1)
        && receipt["spec_sha"].as_str() == Some(target.wire_sha.as_str())
        && receipt["state"] == "ended"
        && receipt["outcome"] == "ok"
        && receipt["exit_code"].as_i64() == Some(0)
        && receipt["platform"] == "linux-x64"
        && receipt["recipe"] == level
        && receipt["tested_on"] == false)
    .then(|| receipt["active_secs"].as_u64())
    .flatten()
    .filter(|seconds| (1..=9000).contains(seconds))
}

fn trust_label(trust: MachineTrust) -> &'static str {
    match trust {
        MachineTrust::Own => "propio",
        MachineTrust::Google => "Google manual",
    }
}

fn rank(rows: &mut [Ranked]) {
    rows.sort_by(|left, right| match (left.duration_secs, right.duration_secs) {
        (Some(a), Some(b)) => a.cmp(&b).then_with(|| left.alias.cmp(&right.alias)),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => left.alias.cmp(&right.alias),
    });
}

fn format_duration(seconds: u64) -> String {
    if seconds < 60 {
        format!("{seconds} s")
    } else {
        format!("{} min {} s", seconds / 60, seconds % 60)
    }
}
