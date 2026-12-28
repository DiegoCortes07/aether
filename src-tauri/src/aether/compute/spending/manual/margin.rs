//! Offline rehearsal of two operator-reported stop times for a manual VM.
//! Neither timestamp proves that a stop exists or will run.

use rusqlite::OptionalExtension;

const MINUTE_MS: i64 = 60_000;

pub(super) fn command(
    db: &rusqlite::Connection,
    words: &[&str],
    now: u64,
) -> Result<String, String> {
    if words.len() != 7 {
        return Err(super::HELP.into());
    }
    let alias = super::checked_alias(words[2])?;
    let revision = super::positive(words[3], "revisión")?;
    let now = super::super::db_time(now)?;
    let state = super::require_open_revision(db, alias, revision)?;
    if !state.reviewed {
        return Err("No listo: la declaración no tiene una revisión manual vigente.".into());
    }
    if state.vm != "running" {
        return Err("No listo: la revisión actual no declara la VM running.".into());
    }
    super::checked_state(&state.vm, &state.disks, &state.ip, &state.billing)
        .map_err(|_| "No listo: los estados reportados en la declaración son inválidos.".to_owned())?;

    let cutoff: Option<i64> = db.query_row(
        "SELECT cutoff_ms FROM compute_spend_manual_google
         WHERE alias=?1 AND revision=?2 AND closed=0
           AND reviewed_ms BETWEEN 0 AND ?3 AND changed_ms BETWEEN 0 AND ?3",
        rusqlite::params![alias, revision, now],
        |row| row.get(0),
    ).optional().map_err(super::super::sql)?;
    let cutoff = cutoff.ok_or_else(|| "No listo: cambió la revisión o la fecha no concuerda con el reloj local.".to_owned())?;
    if cutoff < 0 {
        return Err("No listo: el corte UTC de la declaración es inválido.".into());
    }
    if cutoff <= now {
        return Err("No listo: la declaración manual está vencida; no se extiende automáticamente.".into());
    }

    let pickup_minutes = super::positive(words[6], "minutos de recogida")?;
    let pickup_ms = pickup_minutes.checked_mul(MINUTE_MS)
        .ok_or_else(|| "El margen de recogida está fuera de rango.".to_owned())?;
    let provider_stop = stop_time(words[4], "fin del proveedor", now, cutoff)?;
    let backup_stop = stop_time(words[5], "fin del respaldo", now, cutoff)?;

    let (Some(provider_stop), Some(backup_stop)) = (provider_stop, backup_stop) else {
        let missing = match (provider_stop, backup_stop) {
            (None, None) => "faltan ambos tiempos de parada",
            (None, Some(_)) => "falta el tiempo de parada del proveedor",
            (Some(_), None) => "falta el tiempo del respaldo externo independiente",
            (Some(_), Some(_)) => unreachable!(),
        };
        return Ok(not_ready(alias, revision, missing));
    };
    if provider_stop == backup_stop {
        return Ok(not_ready(alias, revision,
            "dos horas iguales no acreditan un segundo mecanismo de parada independiente"));
    }

    let earliest = provider_stop.min(backup_stop);
    let latest = provider_stop.max(backup_stop);
    let later_label = if provider_stop > backup_stop { "proveedor" } else { "respaldo externo" };
    let work_cutoff = earliest.checked_sub(pickup_ms)
        .ok_or_else(|| "El corte conservador está fuera de rango.".to_owned())?;
    let available_ms = work_cutoff.saturating_sub(now);
    let available_minutes = available_ms / MINUTE_MS;
    if available_minutes < 1 {
        return Ok(not_ready(alias, revision,
            "el tiempo disponible no cubre un minuto completo después de reservar la recogida"));
    }

    let (disks, ip, billing) = (&state.disks, &state.ip, &state.billing);
    Ok(format!(
        "Ensayo local para {alias}, revisión {revision} · declaración vigente hasta {cutoff} ms UTC.\n\
         Fin de proveedor declarado: {provider_stop} ms UTC · fin de respaldo externo declarado: {backup_stop} ms UTC.\n\
         Tope conservador de trabajo: {work_cutoff} ms UTC (parada más temprana menos {pickup_minutes} min de recogida).\n\
         Tiempo disponible: {available_minutes} min, redondeado hacia abajo. Segunda parada declarada: {latest} ms UTC ({later_label}); no amplía el tiempo de trabajo.\n\
         Declaración reportada: discos={disks}, IP={ip}, cargos={billing}; no verificado. Discos retenidos e IP reservada pueden conservar costos; cargos pueden llegar con retraso. Revisar esos estados y el segundo mecanismo de parada fuera de Aether. No es prueba de independencia, estado, facturación ni apagado; no activa automatización ni autoriza gasto."
    ))
}

fn stop_time(value: &str, label: &str, now: i64, cutoff: i64) -> Result<Option<i64>, String> {
    if value == "?" {
        return Ok(None);
    }
    let stop = super::nonnegative(value, label)?;
    if stop <= now {
        return Err(format!("No listo: {label} debe estar en el futuro respecto del reloj local."));
    }
    if stop > cutoff {
        return Err(format!("No listo: {label} excede el corte de la declaración manual."));
    }
    Ok(Some(stop))
}

fn not_ready(alias: &str, revision: i64, reason: &str) -> String {
    format!(
        "Ensayo local para {alias}, revisión {revision}.\nNo listo: {reason}.\n\
         Un horario desconocido o insuficiente nunca habilita trabajo. Discos retenidos e IP reservada pueden conservar costos y los cargos pueden llegar con retraso; revisa una parada externa independiente. Ningún proveedor fue consultado; no es prueba ni autorización."
    )
}
