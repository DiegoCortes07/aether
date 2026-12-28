//! Human-confirmed links from an open local Google obligation to one pinned
//! SSH registration. A link is accounting evidence only; it grants no access.

use super::*;
use crate::aether::compute::machines::{self, Machine, MachineTrust};
use rusqlite::Connection;

const LINK_ERROR: &str = "no se pudo validar el vínculo manual con la identidad registrada";

#[cfg(test)]
mod tests;

pub(super) fn preview(db: &Connection, words: &[&str], now: i64) -> Result<String, String> {
    if words.len() != 5 { return Err(super::HELP.into()); }
    let alias = super::checked_alias(words[2])?;
    let revision = super::positive(words[3], "revisión")?;
    let machine_id = words[4];
    let state = super::require_open_revision(db, alias, revision)?;
    let cutoff = cutoff(db, alias, revision)?;
    let machine = current_google_machine(db, machine_id)?;
    check_running_review(&state, cutoff, now.checked_add(1).ok_or(LINK_ERROR)?)?;
    if covered_by_other_endpoint(db, alias, &machine)? {
        return Err("La declaración ya identifica otro host, puerto o huella. Revisa /gasto manual vinculos antes de continuar; no cierres la obligación para cambiar de equipo.".into());
    }
    if linked_to_other_open_record(db, alias, &machine)? {
        return Err("Ese equipo ya está vinculado a otra declaración abierta; no se reasignó. Revisa el historial y ambas declaraciones manualmente; no se cerró ningún registro.".into());
    }
    let digest = link_digest(alias, revision, &machine, cutoff)?;
    Ok(format!(
        "Vínculo local explícito · declaración {alias} revisión {revision} · corte UTC (ms): {cutoff}\n\
         Equipo: {} · {}@{}:{} · huella de host: {}\n\
         Aether no confirma la VM, no consulta Google, no reserva ni autoriza gasto.\n\
         Para guardar este vínculo tras revisar los datos, vuelve a escribir:\n\
         /gasto manual confirmar vincular {alias} {revision} {} {} {digest}",
        machine.id, machine.user, machine.host, machine.port, machine.fingerprint, machine.id, machine.revision,
    ))
}

/// Read-only bounded history. Never returns endpoint, account, or credential fields.
pub(super) fn history(db: &Connection, alias: &str) -> Result<String, String> {
    if !super::table_exists(db)? {
        return Ok("No hay declaraciones manuales locales. No se consultó Google.".into());
    }
    let declaration: Option<(i64, bool)> = db.query_row(
        "SELECT revision,closed FROM compute_spend_manual_google WHERE alias=?1",
        [alias], |row| Ok((row.get(0)?, row.get(1)?)),
    ).optional().map_err(super::super::sql)?;
    let Some((current_revision, closed)) = declaration else {
        return Ok(format!("No existe la declaración local {alias}; no se modificó ningún vínculo."));
    };
    if current_revision <= 0 { return Err(LINK_ERROR.into()); }
    if !link_table_exists(db)? {
        return Ok(format!(
            "Declaración {alias}, revisión actual {current_revision}, {}. Este almacén no tiene historial de vínculos. /equipos muestra solo registros actuales; no permite reconstruir cuentas anteriores.",
            if closed { "cerrada según el registro local" } else { "abierta según el registro local" },
        ));
    }
    let mut stmt = db.prepare(
        "SELECT manual_revision,machine_id,machine_revision,fingerprint,cutoff_ms,created_ms
         FROM compute_spend_manual_google_links WHERE alias=?1
         ORDER BY manual_revision DESC,created_ms DESC,machine_id,machine_revision DESC LIMIT 17",
    ).map_err(super::super::sql)?;
    let rows = stmt.query_map([alias], |row| Ok((
        row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?,
        row.get::<_, String>(3)?, row.get::<_, i64>(4)?, row.get::<_, i64>(5)?,
    ))).map_err(super::super::sql)?;
    let mut out = vec![format!(
        "Historial local de {alias} · revisión actual {current_revision} · declaración {}. No confirma actividad, aprobación ni estado de Google.",
        if closed { "cerrada" } else { "abierta" },
    )];
    let mut listed = 0usize;
    for row in rows {
        let (manual_revision, machine_id, machine_revision, saved_pin, cutoff, created) = row.map_err(super::super::sql)?;
        if manual_revision <= 0 || manual_revision > current_revision || !machines::alias_ok(&machine_id)
            || machine_revision <= 0 || cutoff < 0 || created < 0
        { return Err(LINK_ERROR.into()); }
        if listed == 16 {
            out.push("Hay más registros. Solo se muestran los últimos 16 vínculos.".into());
            break;
        }
        listed += 1;
        let declaration_kind = if manual_revision == current_revision { "revisión actual" } else { "revisión anterior" };
        let mut line = format!(
            "- {declaration_kind} {manual_revision} · equipo {machine_id} · revisión de equipo {machine_revision} · corte declarado {cutoff} ms UTC · vínculo guardado {created} ms UTC",
        );
        match machines::get(db, &machine_id).map_err(|_| LINK_ERROR)? {
            Some(machine) if i64::try_from(machine.revision).ok() == Some(machine_revision)
                && machine.trust == MachineTrust::Google => {
                line.push_str(" · revisión de equipo registrada actual");
                if let Ok((canonical, fingerprint)) = machines::parse_pin(&machine.pinned_host_key) {
                    if canonical == machine.pinned_host_key && fingerprint == machine.fingerprint
                        && machine.observed_fingerprint.as_deref() == Some(fingerprint.as_str())
                        && fingerprint == saved_pin
                    { line.push_str(&format!(" · huella pública validada {fingerprint}")); }
                    else { line.push_str(" · huella omitida: no coincide con la revisión registrada"); }
                } else { line.push_str(" · huella omitida: pin no validable"); }
            }
            Some(_) => line.push_str(" · revisión de equipo anterior; /equipos muestra el registro actual"),
            None => line.push_str(" · alias ya no registrado; /equipos muestra solo registros actuales"),
        }
        if manual_revision != current_revision { line.push_str(" · vínculo histórico, no transferido a la declaración actual"); }
        out.push(line);
    }
    if listed == 0 {
        out.push("No hay vínculos guardados para esta declaración.".into());
    }
    Ok(out.join("\n"))
}

pub(super) fn confirm(db: &Connection, words: &[&str], now: i64) -> Result<String, String> {
    if words.len() != 8 { return Err(super::HELP.into()); }
    let alias = super::checked_alias(words[3])?;
    let revision = super::positive(words[4], "revisión")?;
    let machine_id = words[5];
    let machine_revision = super::positive(words[6], "revisión-equipo")?;
    let supplied_digest = words[7];
    let state = super::require_open_revision(db, alias, revision)?;
    let cutoff = cutoff(db, alias, revision)?;
    check_running_review(&state, cutoff, now.checked_add(1).ok_or(LINK_ERROR)?)?;
    let machine = current_google_machine(db, machine_id)?;
    if i64::try_from(machine.revision).ok() != Some(machine_revision) {
        return Err("La identidad del equipo cambió; prepara un vínculo nuevo y revísalo.".into());
    }
    if covered_by_other_endpoint(db, alias, &machine)? {
        return Err("La declaración ya identifica otro host/puerto/huella; no se sustituyó el vínculo.".into());
    }
    if linked_to_other_open_record(db, alias, &machine)? {
        return Err("Ese equipo ya está vinculado a otra declaración abierta; no se sustituyó ningún vínculo.".into());
    }
    let expected = link_digest(alias, revision, &machine, cutoff)?;
    if supplied_digest != expected {
        return Err("La huella de confirmación cambió; vuelve a preparar el vínculo manual.".into());
    }
    let inserted = db.execute(
        "INSERT INTO compute_spend_manual_google_links
            (alias,manual_revision,machine_id,machine_revision,host,username,port,fingerprint,cutoff_ms,confirmation_sha,created_ms)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
         ON CONFLICT(alias,manual_revision,machine_id,machine_revision) DO NOTHING",
        params![alias, revision, machine.id, machine_revision, machine.host, machine.user,
            i64::from(machine.port), machine.fingerprint, cutoff, expected, now],
    ).map_err(super::super::sql)?;
    if inserted == 0 {
        let same: bool = db.query_row(
            "SELECT host=?5 AND username=?6 AND port=?7 AND fingerprint=?8 AND cutoff_ms=?9 AND confirmation_sha=?10
             FROM compute_spend_manual_google_links WHERE alias=?1 AND manual_revision=?2 AND machine_id=?3 AND machine_revision=?4",
            params![alias, revision, machine.id, machine_revision, machine.host, machine.user,
                i64::from(machine.port), machine.fingerprint, cutoff, expected], |row| row.get(0),
        ).map_err(super::super::sql)?;
        if !same { return Err(LINK_ERROR.into()); }
    }
    Ok(format!(
        "Vínculo manual guardado: {alias} revisión {revision} con {} revisión {machine_revision}. Es una declaración local; no concede permiso de gasto ni verifica el estado de Google.",
        machine.id,
    ))
}

pub(super) fn listed(db: &Connection, alias: &str, revision: i64) -> Result<Vec<String>, String> {
    if !link_table_exists(db)? { return Ok(Vec::new()); }
    let mut stmt = db.prepare(
        "SELECT machine_id, MAX(machine_revision) FROM compute_spend_manual_google_links
         WHERE alias=?1 AND manual_revision=?2 GROUP BY machine_id ORDER BY machine_id LIMIT 17",
    ).map_err(super::super::sql)?;
    let rows = stmt.query_map(params![alias, revision], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    }).map_err(super::super::sql)?;
    let mut out = Vec::new();
    for row in rows {
        let (machine, machine_revision) = row.map_err(super::super::sql)?;
        if out.len() == 16 {
            out.push("Más vínculos guardados; revisa cada equipo por separado.".into());
            break;
        }
        if !machines::alias_ok(&machine) || machine_revision < 1 { return Err(LINK_ERROR.into()); }
        out.push(format!("vínculo {machine} · última revisión vinculada {machine_revision} (no acredita el estado actual)"));
    }
    Ok(out)
}

pub(super) fn google_window(
    db: &Connection,
    machine: &Machine,
    deadline_ms: u64,
) -> Result<GoogleWindow, String> {
    let deadline = i64::try_from(deadline_ms).map_err(|_| "plazo fuera del rango local".to_owned())?;
    if deadline <= 0 { return Err("el plazo del trabajo debe ser positivo".into()); }
    let current = machines::get(db, &machine.id).map_err(|_| LINK_ERROR)?.ok_or(LINK_ERROR)?;
    if current != *machine || current.trust != MachineTrust::Google || current.state != "active"
        || current.observed_fingerprint.as_deref() != Some(current.fingerprint.as_str())
    {
        return Err("El equipo Google ya no coincide con su registro activo y su huella fijada.".into());
    }
    const NEED_LINK: &str = "vincula una VM de Google revisada que cubra todo el plazo; usa /gasto manual ayuda";
    if !link_table_exists(db)? { return Err(NEED_LINK.into()); }
    let mut stmt = db.prepare(
        "SELECT m.alias,m.revision,m.cutoff_ms,l.confirmation_sha
         FROM compute_spend_manual_google m
         JOIN compute_spend_manual_google_links l ON l.alias=m.alias AND l.manual_revision=m.revision
         WHERE l.machine_id=?1 AND l.machine_revision=?2 AND l.host=?3 AND l.username=?4
           AND l.port=?5 AND l.fingerprint=?6 AND l.cutoff_ms=m.cutoff_ms
           AND m.closed=0 AND m.reviewed_ms IS NOT NULL AND m.vm_state='running' LIMIT 2",
    ).map_err(|_| LINK_ERROR)?;
    let mut rows = stmt.query_map(
        params![current.id, i64::try_from(current.revision).map_err(|_| LINK_ERROR)?, current.host,
            current.user, i64::from(current.port), current.fingerprint],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?,
            row.get::<_, i64>(2)?, row.get::<_, String>(3)?)),
    ).map_err(|_| LINK_ERROR)?;
    let (alias, revision, cutoff_ms, proof) = rows.next().ok_or(NEED_LINK)?.map_err(|_| LINK_ERROR)?;
    if rows.next().is_some() || super::checked_alias(&alias).is_err()
        || proof != link_digest(&alias, revision, machine, cutoff_ms)?
        || linked_to_other_open_record(db, &alias, machine)?
    {
        return Err(LINK_ERROR.into());
    }
    if cutoff_ms < deadline {
        return Err(format!("el corte declarado para {alias} no cubre el permiso hasta {deadline} ms UTC; revisa /gasto manual"));
    }
    Ok(GoogleWindow { alias, revision, cutoff_ms })
}

fn current_google_machine(db: &Connection, id: &str) -> Result<Machine, String> {
    let machine = machines::get(db, id).map_err(|_| "No se pudo leer el registro de equipos.".to_owned())?
        .ok_or_else(|| "No existe ese equipo registrado; usa /equipos.".to_owned())?;
    if machine.trust != MachineTrust::Google || machine.state != "active"
        || machine.observed_fingerprint.as_deref() != Some(machine.fingerprint.as_str())
    {
        return Err("El equipo debe ser Google, estar activo y conservar la huella fijada.".into());
    }
    Ok(machine)
}

fn cutoff(db: &Connection, alias: &str, revision: i64) -> Result<i64, String> {
    db.query_row(
        "SELECT cutoff_ms FROM compute_spend_manual_google WHERE alias=?1 AND revision=?2 AND closed=0",
        params![alias, revision], |row| row.get(0),
    ).optional().map_err(super::super::sql)?
        .ok_or_else(|| "La declaración cambió o está cerrada; prepara un vínculo nuevo.".into())
}

fn check_running_review(state: &State, cutoff: i64, deadline: i64) -> Result<(), String> {
    if !state.reviewed || state.vm != "running" || cutoff < deadline {
        return Err("Vincular requiere una declaración abierta, revisada como running y con corte suficiente.".into());
    }
    Ok(())
}

fn covered_by_other_endpoint(db: &Connection, alias: &str, machine: &Machine) -> Result<bool, String> {
    if !link_table_exists(db)? { return Ok(false); }
    let different: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM compute_spend_manual_google_links
         WHERE alias=?1 AND (host!=?2 OR port!=?3 OR fingerprint!=?4))",
        params![alias, machine.host, i64::from(machine.port), machine.fingerprint], |row| row.get(0),
    ).map_err(super::super::sql)?;
    Ok(different)
}

fn linked_to_other_open_record(db: &Connection, alias: &str, machine: &Machine) -> Result<bool, String> {
    if !link_table_exists(db)? { return Ok(false); }
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM compute_spend_manual_google_links l
         JOIN compute_spend_manual_google m ON m.alias=l.alias
         WHERE (l.machine_id=?1 OR l.fingerprint=?2) AND m.closed=0 AND m.alias!=?3)",
        params![machine.id, machine.fingerprint, alias],
        |row| row.get(0),
    ).map_err(super::super::sql)
}

pub(super) fn link_table_exists(db: &Connection) -> Result<bool, String> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='compute_spend_manual_google_links')",
        [], |row| row.get(0),
    ).map_err(super::super::sql)
}

fn link_digest(alias: &str, revision: i64, machine: &Machine, cutoff: i64) -> Result<String, String> {
    let bytes = serde_json::to_vec(&(
        "manual-google-link-v1", alias, revision, &machine.id, machine.revision,
        &machine.host, &machine.user, machine.port, &machine.fingerprint, cutoff,
    )).map_err(|_| LINK_ERROR)?;
    Ok(aether_run::sha256(&bytes))
}
