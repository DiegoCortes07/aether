//! Explicit local records of Google VM obligations reported by a person.
//! Nothing here discovers, prices, starts, stops, or verifies a cloud resource.

use crate::aether::compute::store::Store;
use rusqlite::{params, OptionalExtension, TransactionBehavior};

mod binding;
mod margin;
use super::GoogleWindow;

pub(super) fn google_window(
    db: &rusqlite::Connection,
    machine: &crate::aether::compute::machines::Machine,
    deadline_ms: u64,
) -> Result<GoogleWindow, String> {
    binding::google_window(db, machine, deadline_ms)
}

const TABLE: &str = "compute_spend_manual_google";
const HELP: &str = concat!(
    "Uso manual sin conexión:\n",
    "/gasto manual lista [página]\n",
    "/gasto manual vinculos <declaración> · historial local de vínculos\n",
    "/gasto manual margen <alias> <revisión> <fin-proveedor-ms-UTC|?> <fin-respaldo-ms-UTC|?> <min-recogida> · ensayo local, sin prueba ni automatización\n",
    "Solo admite dos horas futuras dentro del corte manual; reserva la recogida y redondea hacia abajo. No comprueba independencia ni activa gasto.\n",
    "Usa ? si un corte es desconocido; el ensayo nunca lo considera listo.\n",
    "Vincular exige que el corte siga vigente al preparar y confirmar; no desplaza borradores tardíos.\n",
    "/gasto manual crear <alias> <+Nh|corte-ms-UTC> · ejemplo: /gasto manual crear taller +2h\n",
    "/gasto manual crear <alias> <corte-ms-UTC> <running|stopped|unknown> <active|retained|none|unknown> <reserved|released|unknown> <open|checked|unknown>\n",
    "/gasto manual revisar <alias> <revision> <corte-ms-UTC> <vm> <discos> <ip> <cargos>\n",
    "/gasto manual cerrar <alias> <revision>\n",
    "/gasto manual vincular <declaración> <revisión> <equipo-registro>\n",
    "/gasto manual confirmar crear|revisar|cerrar ...\n",
    "/gasto manual confirmar vincular <declaración> <revisión> <equipo> <revisión-equipo> <huella-confirmación>\n",
    "/gasto manual vinculos devuelve solo alias, revisiones y huellas públicas validadas; nunca host ni usuario.\n",
    "Crear, revisar, cerrar y vincular muestran una confirmación exacta; confirma solo lo revisado manualmente. Nada consulta ni controla Google.",
);

#[derive(Clone)]
struct State { vm: String, disks: String, ip: String, billing: String, reviewed: bool }

pub(super) fn command(store: &mut Store, words: &[&str], now: u64) -> Result<String, String> {
    match words.get(1).copied().unwrap_or("lista") {
        "ayuda" if words.len() == 2 => Ok(HELP.into()),
        "lista" if words.len() <= 3 => {
            let page = positive(words.get(2).copied().unwrap_or("1"), "página")?;
            list(&store.conn, super::db_time(now)?, page)
        }
        "crear" => preview_create(&store.conn, words, now),
        "revisar" => preview_review(&store.conn, words, now),
        "cerrar" => preview_close(&store.conn, words),
        "vinculos" if words.len() == 3 => binding::history(&store.conn, checked_alias(words[2])?),
        "vincular" => binding::preview(&store.conn, words, super::db_time(now)?),
        "margen" => margin::command(&store.conn, words, now),
        "confirmar" => confirm(store, words, now),
        _ => Err(HELP.into()),
    }
}

pub(super) fn dashboard(db: &rusqlite::Connection, now: i64) -> Result<Option<String>, String> {
    if !table_exists(db)? { return Ok(None); }
    let (open, overdue, unreviewed): (i64, i64, i64) = db.query_row(
        "SELECT COALESCE(sum(closed=0),0),COALESCE(sum(closed=0 AND cutoff_ms<=?1),0),COALESCE(sum(closed=0 AND reviewed_ms IS NULL),0) FROM compute_spend_manual_google",
        [now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    ).map_err(super::sql)?;
    if open == 0 { return Ok(None); }
    Ok(Some(format!("Obligaciones Google manuales (sin validar): {open} abiertas, {unreviewed} sin revisar, {overdue} con corte vencido; usa /gasto manual lista.")))
}

// Only previews accept relative hours; a delayed confirmation never moves the cutoff.
fn preview_cutoff(word: &str, now: u64) -> Result<i64, String> {
    let Some(hours) = word.strip_prefix('+').and_then(|v| v.strip_suffix('h')) else {
        return nonnegative(word, "corte");
    };
    let now = super::db_time(now)?;
    positive(hours, "horas")?.checked_mul(super::HOUR_MS as i64)
        .and_then(|delta| now.checked_add(delta))
        .ok_or_else(|| "El corte está fuera de rango.".into())
}

fn preview_change(verb: &str, alias: &str, revision: i64, cutoff: i64, state: &State) -> String {
    let State { vm, disks, ip, billing, .. } = state;
    format!(
        "Registro manual de {alias} · corte UTC (ms): {cutoff}\nVM={vm}, discos={disks}, IP={ip}, cargos={billing}.\n\
         No se consulta Google ni se programa un apagado. Para guardar estos datos en este PC:\n\
         /gasto manual confirmar {verb} {alias} {revision} {cutoff} {vm} {disks} {ip} {billing}"
    )
}

fn preview_create(db: &rusqlite::Connection, words: &[&str], now: u64) -> Result<String, String> {
    if !matches!(words.len(), 4 | 8) { return Err(HELP.into()); }
    let alias = checked_alias(words[2])?;
    let cutoff = preview_cutoff(words[3], now)?;
    let state = if words.len() == 4 {
        checked_state("unknown", "unknown", "unknown", "unknown")?
    } else {
        checked_state(words[4], words[5], words[6], words[7])?
    };
    if table_exists(db)? && exists(db, alias)? { return Err("Ese alias ya existe. Usa /gasto manual lista para ver su revisión.".into()); }
    Ok(preview_change("crear", alias, 0, cutoff, &state))
}

fn preview_review(db: &rusqlite::Connection, words: &[&str], now: u64) -> Result<String, String> {
    if words.len() != 9 { return Err(HELP.into()); }
    let alias = checked_alias(words[2])?;
    let revision = positive(words[3], "revisión")?;
    let cutoff = preview_cutoff(words[4], now)?;
    let state = checked_state(words[5], words[6], words[7], words[8])?;
    require_open_revision(db, alias, revision)?;
    Ok(preview_change("revisar", alias, revision, cutoff, &state))
}

fn preview_close(db: &rusqlite::Connection, words: &[&str]) -> Result<String, String> {
    if words.len() != 4 { return Err(HELP.into()); }
    let alias = checked_alias(words[2])?;
    let revision = positive(words[3], "revisión")?;
    let state = require_open_revision(db, alias, revision)?;
    if !state.reviewed || state.vm != "stopped" || state.disks != "none" || state.ip != "released" || state.billing != "checked" {
        return Err("No se puede preparar el cierre: registra y revisa manualmente VM stopped, discos none, IP released y cargos checked.".into());
    }
    Ok(format!("Cierre explícito pendiente para {alias}, revisión {revision}. Aether no comprobó el estado. Para marcarlo cerrado tras tu comprobación manual, vuelve a escribir:\n/gasto manual confirmar cerrar {alias} {revision}"))
}

fn confirm(store: &mut Store, words: &[&str], now: u64) -> Result<String, String> {
    store.writable()?;
    let now = super::db_time(now)?;
    let tx = store.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(super::sql)?;
    super::initialize(&tx)?;
    let result = match words.get(2).copied() {
        Some("crear") if words.len() == 10 => {
            let alias = checked_alias(words[3])?;
            if nonnegative(words[4], "revisión")? != 0 { return Err("Crear requiere la revisión esperada 0.".into()); }
            let cutoff = nonnegative(words[5], "corte")?;
            let state = checked_state(words[6], words[7], words[8], words[9])?;
            let inserted = tx.execute("INSERT INTO compute_spend_manual_google(alias,revision,cutoff_ms,vm_state,disks_state,ip_state,billing_state,reviewed_ms,closed,changed_ms)
                VALUES(?1,1,?2,?3,?4,?5,?6,NULL,0,?7) ON CONFLICT(alias) DO NOTHING",
                params![alias,cutoff,state.vm,state.disks,state.ip,state.billing,now]).map_err(super::sql)?;
            if inserted != 1 { return Err("Ese alias ya existe; no se sobrescribió.".into()); }
            format!("Obligación manual {alias} guardada en revisión 1; reporte del usuario, no verificado por Aether.")
        }
        Some("revisar") if words.len() == 10 => {
            let alias = checked_alias(words[3])?;
            let revision = positive(words[4], "revisión")?;
            let cutoff = nonnegative(words[5], "corte")?;
            let state = checked_state(words[6], words[7], words[8], words[9])?;
            let changed = tx.execute("UPDATE compute_spend_manual_google SET revision=revision+1,cutoff_ms=?3,vm_state=?4,disks_state=?5,ip_state=?6,billing_state=?7,reviewed_ms=?8,changed_ms=?8
                WHERE alias=?1 AND revision=?2 AND closed=0", params![alias,revision,cutoff,state.vm,state.disks,state.ip,state.billing,now]).map_err(super::sql)?;
            if changed != 1 { return Err("La revisión cambió o el registro está cerrado; no se aplicó.".into()); }
            format!("Obligación manual {alias} revisada explícitamente en revisión {}; estado no verificado por Aether.", revision + 1)
        }
        Some("cerrar") if words.len() == 5 => {
            let alias = checked_alias(words[3])?;
            let revision = positive(words[4], "revisión")?;
            let eligible: Option<bool> = tx.query_row("SELECT reviewed_ms IS NOT NULL AND vm_state='stopped' AND disks_state='none' AND ip_state='released' AND billing_state='checked' FROM compute_spend_manual_google WHERE alias=?1 AND revision=?2 AND closed=0", params![alias,revision], |r| r.get(0)).optional().map_err(super::sql)?;
            if eligible != Some(true) { return Err("No se cerró: la revisión cambió o faltan estados manuales seguros comprobados.".into()); }
            let changed = tx.execute("UPDATE compute_spend_manual_google SET revision=revision+1,closed=1,reviewed_ms=?3,changed_ms=?3 WHERE alias=?1 AND revision=?2 AND closed=0", params![alias,revision,now]).map_err(super::sql)?;
            if changed != 1 { return Err("La revisión cambió; no se cerró.".into()); }
            format!("Obligación manual {alias} marcada cerrada explícitamente; no confirma cargos ni actividad en Google.")
        }
        Some("vincular") if words.len() == 8 => binding::confirm(&tx, words, now)?,
        _ => return Err(HELP.into()),
    };
    tx.commit().map_err(super::sql)?;
    Ok(result)
}

fn list(db: &rusqlite::Connection, now: i64, page: i64) -> Result<String, String> {
    let offset = (page - 1).checked_mul(50).ok_or("Número de página fuera de rango")?;
    if !table_exists(db)? { return Ok("Sin obligaciones manuales registradas. Esto no consulta Google.".into()); }
    let mut stmt = db.prepare("SELECT alias,revision,cutoff_ms,vm_state,disks_state,ip_state,billing_state,reviewed_ms,closed
        FROM compute_spend_manual_google ORDER BY closed, cutoff_ms, alias LIMIT 51 OFFSET ?1").map_err(super::sql)?;
    let mut out = Vec::new();
    let mut listed = 0;
    let rows = stmt.query_map([offset], |r| Ok((
        r.get::<_,String>(0)?, r.get::<_,i64>(1)?, r.get::<_,i64>(2)?,
        r.get::<_,String>(3)?, r.get::<_,String>(4)?, r.get::<_,String>(5)?,
        r.get::<_,String>(6)?, r.get::<_,Option<i64>>(7)?, r.get::<_,bool>(8)?,
    ))).map_err(super::sql)?;
    for row in rows {
        if listed == 50 {
            out.push(format!("Página siguiente: /gasto manual lista {}", page + 1));
            break;
        }
        let (alias,rev,cutoff,vm,disks,ip,billing,reviewed,closed)=row.map_err(super::sql)?;
        listed += 1;
        if checked_alias(&alias).is_err() || rev <= 0 || cutoff < 0 || checked_state(&vm, &disks, &ip, &billing).is_err() {
            out.push("Registro manual inválido omitido; revisa la base local antes de continuar.".into());
            continue;
        }
        out.push(format!("{alias}: revisión {rev}, corte_ms_UTC={cutoff}, VM={vm}, discos={disks}, IP={ip}, cargos={billing}; {}, {}{}.",
            if closed { "cerrada explícitamente" } else { "abierta" }, if reviewed.is_some() { "revisada manualmente" } else { "sin revisar" },
            if !closed && cutoff <= now { ", revisión vencida; comprueba la consola y la factura" } else { "" }));
        out.extend(binding::listed(db, &alias, rev)?);
    }
    if listed > 0 && binding::link_table_exists(db)? {
        out.push("Historial de revisiones de vínculos: /gasto manual vinculos <declaración>. /equipos solo muestra registros actuales.".into());
    }
    if out.is_empty() {
        return Ok(if page == 1 { "Sin obligaciones manuales registradas. Esto no consulta Google." }
            else { "No hay registros en esta página. Usa /gasto manual lista." }.into());
    }

    Ok(out.join("\n"))
}

fn table_exists(db: &rusqlite::Connection) -> Result<bool, String> {
    db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)", [TABLE], |r| r.get(0)).map_err(super::sql)
}

fn exists(db: &rusqlite::Connection, alias: &str) -> Result<bool, String> {
    db.query_row("SELECT EXISTS(SELECT 1 FROM compute_spend_manual_google WHERE alias=?1)", [alias], |r| r.get(0)).map_err(super::sql)
}

fn require_open_revision(db: &rusqlite::Connection, alias: &str, revision: i64) -> Result<State, String> {
    if !table_exists(db)? { return Err("No existe esa obligación manual; no se modificó el registro.".into()); }
    let row: Option<(String,String,String,String,bool,bool)> = db.query_row(
        "SELECT vm_state,disks_state,ip_state,billing_state,reviewed_ms IS NOT NULL,closed FROM compute_spend_manual_google WHERE alias=?1 AND revision=?2",
        params![alias,revision], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?))).optional().map_err(super::sql)?;
    match row {
        Some((vm,disks,ip,billing,reviewed,false)) => Ok(State { vm, disks, ip, billing, reviewed }),
        Some(_) => Err("La obligación ya está cerrada; no se reabre por una confirmación antigua.".into()),
        None => Err("La revisión cambió o no existe; prepara una confirmación nueva.".into()),
    }
}

fn checked_alias(value: &str) -> Result<&str, String> {
    if (1..=32).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') && value.as_bytes()[0].is_ascii_lowercase() {
        Ok(value)
    } else { Err("Alias inválido: usa 1–32 letras minúsculas ASCII, números o guiones; no incluyas IDs ni secretos.".into()) }
}

fn checked_state(vm: &str, disks: &str, ip: &str, billing: &str) -> Result<State, String> {
    if !matches!(vm,"running"|"stopped"|"unknown") || !matches!(disks,"active"|"retained"|"none"|"unknown") ||
        !matches!(ip,"reserved"|"released"|"unknown") || !matches!(billing,"open"|"checked"|"unknown") { return Err(HELP.into()); }
    Ok(State { vm: vm.into(), disks: disks.into(), ip: ip.into(), billing: billing.into(), reviewed: false })
}

fn nonnegative(value: &str, label: &str) -> Result<i64, String> {
    let parsed = value.parse::<i64>().map_err(|_| format!("{label} debe ser un entero decimal no negativo"))?;
    if parsed < 0 || parsed.to_string() != value { return Err(format!("{label} debe ser un entero decimal no negativo")); }
    Ok(parsed)
}

fn positive(value: &str, label: &str) -> Result<i64, String> {
    let parsed = nonnegative(value, label)?;
    if parsed == 0 { return Err(format!("{label} debe ser positivo")); }
    Ok(parsed)
}
