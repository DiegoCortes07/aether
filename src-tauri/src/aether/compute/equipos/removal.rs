use super::*;

#[cfg(test)]
mod tests;

const USAGE: &str = "Uso: /equipos baja <alias> [confirmar <revisión> <huella>]";

pub(super) fn command(store: &mut Store, words: &[String], now: u64) -> Result<String, String> {
    match words {
        [_, id] => preview(store, id),
        [_, id, confirm, revision, fingerprint] if confirm == "confirmar" => {
            confirm_removal(store, id, revision, fingerprint, now)
        }
        _ => Err(USAGE.into()),
    }
}

fn preview(store: &Store, id: &str) -> Result<String, String> {
    let machine = machines::get(&store.conn, id)?.ok_or("Máquina no encontrada")?;
    let role = machines::role(&store.conn, id)?
        .map(|role| format!("{role:?}"))
        .unwrap_or_else(|| "sin rol verificado".into());
    let projects = machines::projects(&store.conn, id)?;
    let grants = machines::grants(&store.conn, id)?;
    let (unresolved, completed_codex) = job_inventory(store, id)?;
    let key_reference = if machine.identity_file.is_some() { "Hay una referencia local de clave" } else { "No hay referencia local de clave" };

    let mut lines = vec![
        format!("Baja local de {} · {} · revisión {} · {}", machine.id, super::endpoint(&machine), machine.revision, machine.state),
        format!("Huella: {} · rol {role} · proyectos declarados: {}", machine.fingerprint, projects.len()),
        format!("Permisos locales: {} activos de {} registrados. Se conserva la auditoría.",
            grants.iter().filter(|(_, grant)| grant.build || grant.agent).count(), grants.len()),
        format!("{key_reference}. No se lee ni se revoca esa clave. Revisa las claves de acceso en ambas direcciones."),
        "No se consultaron la VM, la cuenta ni la facturación. Comprueba los cargos, espejos, carpetas de trabajo y artefactos en el equipo.".into(),
    ];
    if !completed_codex.is_empty() {
        lines.push(format!(
            "Encargos Codex terminados en el historial reciente: {}. Antes de retirar el acceso, comprueba si falta recoger resultados.",
            summarize_ids(&completed_codex)));
    }
    if machine.state == "removed" {
        lines.push("Este registro ya está retirado.".into());
    } else if !unresolved.is_empty() {
        lines.push(format!("Baja bloqueada. Revisa los trabajos sin cerrar: {}.", summarize_ids(&unresolved)));
        lines.push(format!("Si perdiste el contacto, selecciona cada proyecto. Para intentos Linux o Codex vencidos: /equipos perdida {id} <id completo>. Para un envío pendiente, revisa /equipos enviar ayuda."));
    } else {
        let verb = if machine.state == "removing" { "Completar la baja pendiente" } else { "Retirar solo el registro local" };
        lines.push(format!("{verb}:\n/equipos baja {} confirmar {} {}", machine.id, machine.revision, machine.fingerprint));
    }
    Ok(lines.join("\n"))
}

fn confirm_removal(store: &mut Store, id: &str, revision: &str, fingerprint: &str, now: u64) -> Result<String, String> {
    store.writable()?;
    let machine = machines::get(&store.conn, id)?.ok_or("Máquina no encontrada")?;
    if revision != machine.revision.to_string() || fingerprint != machine.fingerprint {
        return Err(format!(
            "La revisión o huella cambió; no se retiró nada. Vuelve a revisar: /equipos baja {}",
            machine.id
        ));
    }

    let blockers = matching_unresolved(store, id)?;
    if !blockers.is_empty() {
        return Err(format!(
            "No se retiró el registro: trabajos sin cerrar en este equipo ({}): {}. Concílialos primero.",
            blockers.len(), summarize_ids(&blockers)
        ));
    }

    if machine.state == "removed" {
        return Ok(format!(
            "El registro local {} ya está retirado (rev {}). No se consultaron ni tocaron VM, cuenta, clave ni archivos remotos.",
            machine.id, machine.revision
        ));
    }

    // `removing` is durable: after a process interruption, finish the exact same
    // pinned removal rather than attempting the begin transition a second time.
    let removing = if machine.state == "removing" {
        machine
    } else {
        machines::begin_removal(&store.conn, id, machine.revision, now)?
    };
    let removed = machines::finish_removal(&store.conn, id, removing.revision, now).map_err(|error| {
        format!(
            "La retirada local quedó en estado removing y no se completó. Revisa trabajo pendiente y reintenta con la revisión {} y huella {}: {error}",
            removing.revision, removing.fingerprint
        )
    })?;
    Ok(format!(
        "Registro local retirado: {} (rev {}). Se revocaron los permisos locales; las filas de auditoría se conservan. No se tocó la VM, la cuenta, la clave ni los archivos remotos. Revísalos manualmente.",
        removed.id, removed.revision
    ))
}

fn job_inventory(store: &Store, id: &str) -> Result<(Vec<String>, Vec<String>), String> {
    let records = store.list(None)?;
    let unresolved = records.iter()
        .filter(|record| matches!(record.phase, Phase::Offered | Phase::Active | Phase::Uncertain)
            && super::targets_machine(&record.plan.run.destination, &record.plan.route, id))
        .map(|record| record.id().to_owned())
        .collect();
    let completed_codex = records.iter()
        .filter(|record| record.plan.run.recipe.name == "codex-agent")
        .filter(|record| super::super::continuity::result_target(record).is_ok_and(|target| target.machine == id))
        .map(|record| record.id().to_owned())
        .collect();
    Ok((unresolved, completed_codex))
}

fn matching_unresolved(store: &Store, id: &str) -> Result<Vec<String>, String> {
    Ok(job_inventory(store, id)?.0)
}

fn summarize_ids(ids: &[String]) -> String {
    if ids.is_empty() { return "ninguno".into(); }
    const SHOWN: usize = 8;
    let shown = ids.iter().take(SHOWN).cloned().collect::<Vec<_>>().join(", ");
    if ids.len() > SHOWN { format!("{shown} y {} más", ids.len() - SHOWN) } else { shown }
}
