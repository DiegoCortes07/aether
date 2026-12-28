//! Local, gross-first spending ledger. This module deliberately has no live
//! provider implementation: all create/lookup/stop operations target Fake.

use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};
use super::store::Store;

const SCHEMA: &str = include_str!("spending/schema.sql");
const MICRO: i64 = 1_000_000;
const HOUR_MS: u64 = 3_600_000;
const MAX_HOURS: u64 = 24;
const MAX_TEXT: usize = 128;

#[derive(Clone, Copy)]
struct Capabilities {
    max_hours: u64,
    hard_deadline: bool,
}

enum CreateReply { Confirmed(String), ResponseUnknown }

/// The internal contract returns observations rather than assuming that a
/// timed-out create or stop did not happen. A real adapter is intentionally
/// absent until account/destination authorization and a hard-stop guarantee.
trait Provider {
    fn capabilities(&self) -> Capabilities;
    fn create(&self, tx: &Transaction<'_>, token: &str, offer: &str, deadline_ms: i64, now_ms: i64) -> Result<CreateReply, String>;
    fn lookup(&self, tx: &Transaction<'_>, token: &str) -> Result<Option<String>, String>;
    fn stop(&self, tx: &Transaction<'_>, token: &str, now_ms: i64) -> Result<bool, String>;
}

struct Fake;

impl Provider for Fake {
    fn capabilities(&self) -> Capabilities { Capabilities { max_hours: MAX_HOURS, hard_deadline: true } }

    fn create(&self, tx: &Transaction<'_>, token: &str, offer: &str, deadline_ms: i64, now_ms: i64) -> Result<CreateReply, String> {
        let id = format!("fake-{token}");
        tx.execute("INSERT INTO compute_fake_resources(token,resource_id,offer,state,deadline_ms,created_ms)
                    VALUES(?1,?2,?3,'active',?4,?5) ON CONFLICT(token) DO NOTHING",
            params![token,id,offer,deadline_ms,now_ms]).map_err(sql)?;
        // Model a lost provider response after the idempotent create took effect.
        Ok(CreateReply::ResponseUnknown)
    }

    fn lookup(&self, tx: &Transaction<'_>, token: &str) -> Result<Option<String>, String> {
        tx.query_row("SELECT resource_id FROM compute_fake_resources WHERE token=?1 AND state='active'", [token], |r| r.get(0))
            .optional().map_err(sql)
    }

    fn stop(&self, tx: &Transaction<'_>, token: &str, now_ms: i64) -> Result<bool, String> {
        let changed = tx.execute("UPDATE compute_fake_resources SET state='stopped',changed_ms=?2 WHERE token=?1 AND state='active'", params![token,now_ms]).map_err(sql)?;
        Ok(changed == 1)
    }
}

fn sql(error: rusqlite::Error) -> String { format!("ledger de gasto: {error}") }
fn db_time(now: u64) -> Result<i64, String> { i64::try_from(now).map_err(|_| "hora fuera del rango del registro".into()) }
fn ident(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_TEXT && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'*'))
}
fn currency(s: &str) -> bool { s.len() == 3 && s.bytes().all(|b| b.is_ascii_uppercase()) }
fn integer(s: &str, field: &str) -> Result<i64, String> { s.parse::<i64>().map_err(|_| format!("{field} debe ser un entero no negativo")) }
fn money(amount: i64, code: &str) -> String { format!("{} {}.{:06}", code, amount / MICRO, amount % MICRO) }
fn gross(hours: i64, rate: i64, fixed: i64) -> Result<i64, String> {
    if hours <= 0 || rate <= 0 || fixed < 0 { return Err("horas y tarifa deben ser positivos; coste fijo no negativo".into()); }
    rate.checked_mul(hours).and_then(|n| n.checked_add(fixed)).ok_or_else(|| "el cálculo supera el rango entero".into())
}

pub(crate) fn initialize(db: &rusqlite::Connection) -> Result<(), String> {
    db.execute_batch(SCHEMA).map_err(sql)
}

fn usage() -> String {
    " /gasto · solo ledger local y proveedor falso\n\
     /gasto limit global <MONEDA> <micro-unidades>\n\
     /gasto limit provider:<id> <MONEDA> <micro-unidades>\n\
     /gasto quote <proveedor> <oferta> <horas> <micro/h> <fijo-micro> <MONEDA>\n\
     /gasto simulate <token> <oferta> <horas> <micro/h> <fijo-micro> <MONEDA> <fin-ms-UTC>\n\
     /gasto reconcile <token> | stop <token>\n\
     /gasto credit <proveedor> <concesión> <MONEDA> <micro> <vence-ms-UTC> <cobertura>\n\
     /gasto confirm-credit <concesión> <cargos-incluidos-hasta-ms-UTC>\n\
     Importes en enteros de millonésimas. No consulta cuentas, no activa gasto real.".to_owned()
}

/// Local spending interface. `args` excludes the `/gasto` command name.
pub(super) fn command(store: &mut Store, args: &str, now: u64) -> Result<String, String> {
    store.writable()?;
    initialize(&store.conn)?;
    let now = db_time(now)?;
    let words: Vec<&str> = args.split_whitespace().collect();
    match words.first().copied().unwrap_or("status") {
        "help" => Ok(usage()),
        "status" if words.len() <= 1 => status(&store.conn, now),
        "quote" => quote(&words),
        "limit" => set_limit(&mut store.conn, &words, now),
        "credit" => add_credit(&mut store.conn, &words, now),
        "confirm-credit" => confirm_credit(&mut store.conn, &words, now),
        "simulate" => simulate(&mut store.conn, &words, now),
        "reconcile" => reconcile(&mut store.conn, &words, now),
        "stop" => stop_fake(&mut store.conn, &words, now),
        _ => Err(usage()),
    }
}

fn quote(words: &[&str]) -> Result<String, String> {
    if words.len() != 7 { return Err(usage()); }
    let (provider, offer, hours, rate, fixed, code) = (words[1], words[2], integer(words[3], "horas")?, integer(words[4], "tarifa")?, integer(words[5], "coste fijo")?, words[6]);
    if !ident(provider) || !ident(offer) || !currency(code) { return Err("proveedor/oferta o moneda inválidos".into()); }
    let total = gross(hours, rate, fixed)?;
    Ok(format!("Estimación manual, sin consultar proveedor: {provider}/{offer}, {hours} h × {} + fijo {} = bruto {}. No descuenta créditos ni confirma precio actual.", money(rate, code), money(fixed, code), money(total, code)))
}

fn set_limit(db: &mut rusqlite::Connection, words: &[&str], now: i64) -> Result<String, String> {
    if words.len() != 4 { return Err(usage()); }
    let scope = words[1];
    let code = words[2];
    let cap = integer(words[3], "tope")?;
    if cap < 0 || !currency(code) || !(scope == "global" || scope.strip_prefix("provider:").is_some_and(ident)) {
        return Err("usa global o provider:<id>, una moneda de tres letras y un tope no negativo".into());
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql)?;
    let used: i64 = tx.query_row("SELECT COALESCE(SUM(CASE WHEN gone_ms IS NULL THEN max(max_micro,est_micro,billed_micro) ELSE max(est_micro,billed_micro) END),0)
        FROM compute_spend_rentals WHERE currency=?1 AND (?2='global' OR provider=?3)",
        params![code,scope,scope.strip_prefix("provider:").unwrap_or("")], |r| r.get(0)).map_err(sql)?;
    if used > cap { return Err(format!("el tope propuesto {} queda por debajo de la reserva bruta vigente {}; no se cambió", money(cap,code), money(used,code))); }
    tx.execute("INSERT INTO compute_spend_limits(scope,currency,max_micro,changed_ms) VALUES(?1,?2,?3,?4)
        ON CONFLICT(scope,currency) DO UPDATE SET max_micro=excluded.max_micro,changed_ms=excluded.changed_ms", params![scope,code,cap,now]).map_err(sql)?;
    tx.commit().map_err(sql)?;
    Ok(format!("Tope bruto local guardado: {scope} {}. No autoriza ni activa gasto real.", money(cap,code)))
}

fn add_credit(db: &mut rusqlite::Connection, words: &[&str], now: i64) -> Result<String, String> {
    if words.len() != 7 { return Err(usage()); }
    let (provider, grant, code, amount, expires, coverage) = (words[1],words[2],words[3],integer(words[4],"crédito")?,integer(words[5],"caducidad")?,words[6]);
    if !ident(provider) || !ident(grant) || !ident(coverage) || !currency(code) || amount <= 0 || expires <= now {
        return Err("concesión manual inválida: importe positivo y caducidad futura requeridos".into());
    }
    let inserted = db.execute("INSERT INTO compute_spend_credits(grant_id,provider,currency,amount_micro,expires_ms,coverage,state,observed_ms,covered_through_ms)
        VALUES(?1,?2,?3,?4,?5,?6,'pending',?7,NULL) ON CONFLICT(grant_id) DO NOTHING",
        params![grant,provider,code,amount,expires,coverage,now]).map_err(sql)?;
    if inserted == 0 {
        let same: bool = db.query_row("SELECT provider=?2 AND currency=?3 AND amount_micro=?4 AND expires_ms=?5 AND coverage=?6
            FROM compute_spend_credits WHERE grant_id=?1", params![grant,provider,code,amount,expires,coverage], |r| r.get(0)).map_err(sql)?;
        if !same { return Err("esa concesión ya existe con datos distintos".into()); }
    }
    Ok(format!("Crédito manual {} guardado como pendiente para {provider}; no se cuenta ni se reserva. Verifica fuera de Aether la cobertura y vigencia antes de confirmarlo.", money(amount,code)))
}

fn confirm_credit(db: &mut rusqlite::Connection, words: &[&str], now: i64) -> Result<String, String> {
    if words.len() != 3 { return Err(usage()); }
    let through = integer(words[2], "lectura hasta")?;
    if !ident(words[1]) || through < 0 || through > now { return Err("la lectura debe indicar cargos incluidos hasta una hora no futura".into()); }
    let changed = db.execute("UPDATE compute_spend_credits SET state='confirmed',observed_ms=?2,covered_through_ms=?3
        WHERE grant_id=?1 AND state='pending' AND expires_ms>?2", params![words[1],now,through]).map_err(sql)?;
    if changed != 1 { return Err("no hay una concesión pendiente y vigente con ese identificador".into()); }
    Ok("Lectura manual confirmada; solo la cobertura, moneda y vigencia registradas pueden reservarse. Aether no consultó una cuenta.".into())
}

fn simulate(db: &mut rusqlite::Connection, words: &[&str], now: i64) -> Result<String, String> {
    if words.len() != 8 { return Err(usage()); }
    let (token,offer,hours,rate,fixed,code,deadline) = (words[1],words[2],integer(words[3],"horas")?,integer(words[4],"tarifa")?,integer(words[5],"coste fijo")?,words[6],integer(words[7],"fin")?);
    let fake = Fake;
    let caps = fake.capabilities();
    if !ident(token) || !ident(offer) || !currency(code) || hours <= 0 || hours as u64 > caps.max_hours || rate <= 0 || fixed < 0
        || deadline <= now || deadline as u64 > now as u64 + (hours as u64).saturating_mul(HOUR_MS) || !caps.hard_deadline {
        return Err("simulación inválida: Fake admite hasta 24 h y exige hora de fin dentro de la ventana".into());
    }
    let max = gross(hours,rate,fixed)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql)?;
    if let Some((p,o,h,r,f,c,d,state)) = tx.query_row("SELECT provider,offer,hours,price_micro_per_hour,fixed_micro,currency,deadline_ms,state
        FROM compute_spend_rentals WHERE token=?1", [token], |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?,r.get::<_,i64>(4)?,r.get::<_,String>(5)?,r.get::<_,i64>(6)?,r.get::<_,String>(7)?))).optional().map_err(sql)? {
        if (p.as_str(),o.as_str(),h,r,f,c.as_str(),d) != ("fake",offer,hours,rate,fixed,code,deadline) { return Err("token ya usado con otra solicitud; no se creó un reemplazo".into()); }
        return Ok(format!("Solicitud Fake {token} ya existe en estado {state}; sin repetir la creación."));
    }
    for scope in ["global".to_owned(), "provider:fake".to_owned()] {
        let cap: Option<i64> = tx.query_row("SELECT max_micro FROM compute_spend_limits WHERE scope=?1 AND currency=?2", params![scope,code], |r| r.get(0)).optional().map_err(sql)?;
        if let Some(cap) = cap {
            let used: i64 = tx.query_row("SELECT COALESCE(SUM(CASE WHEN gone_ms IS NULL THEN max(max_micro,est_micro,billed_micro) ELSE max(est_micro,billed_micro) END),0)
                FROM compute_spend_rentals WHERE currency=?1 AND (?2='global' OR provider='fake')", params![code,scope], |r| r.get(0)).map_err(sql)?;
            if max > cap.saturating_sub(used) { return Err(format!("reserva bruta {} + vigente {} supera tope {} ({scope}); proveedor no llamado",money(max,code),money(used,code),money(cap,code))); }
        } else if scope == "global" { return Err(format!("falta tope bruto global para {code}; no se creó nada")); }
    }
    let mut credit_left = max;
    let credits: Vec<(String,i64)> = {
        let mut stmt = tx.prepare("SELECT c.grant_id,c.amount_micro-COALESCE((SELECT SUM(x.amount_micro) FROM compute_spend_credit_reservations x
            WHERE x.grant_id=c.grant_id AND x.released_ms IS NULL),0)
            FROM compute_spend_credits c WHERE c.provider='fake' AND c.currency=?1 AND c.state='confirmed'
              AND c.expires_ms>=?2 AND c.covered_through_ms>=?3 AND (c.coverage='*' OR c.coverage=?4)
            ORDER BY c.expires_ms,c.grant_id").map_err(sql)?;
        let rows = stmt.query_map(params![code,deadline,now,offer], |r| Ok((r.get(0)?,r.get(1)?))).map_err(sql)?;
        rows.collect::<Result<_,_>>().map_err(sql)?
    };
    let mut covered = 0i64;
    let mut credit_reservations = Vec::new();
    for (grant,free) in credits {
        if credit_left <= 0 { break; }
        let reserve = free.max(0).min(credit_left);
        if reserve > 0 {
            credit_reservations.push((grant, reserve));
            covered += reserve;
            credit_left -= reserve;
        }
    }
    tx.execute("INSERT INTO compute_spend_rentals(token,provider,offer,hours,price_micro_per_hour,fixed_micro,currency,max_micro,est_micro,billed_micro,deadline_ms,state,created_ms,changed_ms,gone_ms)
        VALUES(?1,'fake',?2,?3,?4,?5,?6,?7,0,0,?8,'uncertain',?9,?9,NULL)", params![token,offer,hours,rate,fixed,code,max,deadline,now]).map_err(sql)?;
    for (grant, reserve) in credit_reservations {
        tx.execute("INSERT INTO compute_spend_credit_reservations(token,grant_id,amount_micro,created_ms,released_ms) VALUES(?1,?2,?3,?4,NULL)", params![token,grant,reserve,now]).map_err(sql)?;
    }
    match fake.create(&tx,token,offer,deadline,now)? {
        CreateReply::Confirmed(_) => {}
        CreateReply::ResponseUnknown => {}
    }
    tx.commit().map_err(sql)?;
    Ok(format!("Proveedor falso: create quedó con respuesta incierta; reserva bruta {} (tope compartido). Cobertura confirmada reservada: {}. Usa reconcile; no se reintentará ni sustituirá automáticamente.",money(max,code),money(covered,code)))
}

fn reconcile(db: &mut rusqlite::Connection, words: &[&str], now: i64) -> Result<String,String> {
    if words.len()!=2 || !ident(words[1]) { return Err(usage()); }
    let fake = Fake;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql)?;
    let current: Option<(String,i64)> = tx.query_row("SELECT state,deadline_ms FROM compute_spend_rentals WHERE token=?1", [words[1]], |r| Ok((r.get(0)?,r.get(1)?))).optional().map_err(sql)?;
    let Some((state,deadline)) = current else { return Err("no encuentro esa simulación local".into()) };
    if state == "stopped" { return Ok("La simulación ya está detenida; no hay recurso real que consultar.".into()); }
    let Some(resource) = fake.lookup(&tx,words[1])? else {
        return Ok(format!("Estado incierto para Fake {0}; no se encontró identidad local, no se reintenta y no se libera la reserva.",words[1]));
    };
    tx.execute("UPDATE compute_spend_rentals SET state='active',changed_ms=?2 WHERE token=?1 AND state IN ('intended','uncertain')",params![words[1],now]).map_err(sql)?;
    tx.commit().map_err(sql)?;
    let late = if now > deadline { "; límite vencido, sin reemplazo automático" } else { "" };
    Ok(format!("Reconciliación local Fake: recurso {resource} activo{late}; no es un recurso ni una confirmación de Google u otro proveedor."))
}

fn stop_fake(db: &mut rusqlite::Connection, words: &[&str], now: i64) -> Result<String,String> {
    if words.len()!=2 || !ident(words[1]) { return Err(usage()); }
    let fake = Fake;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql)?;
    let state: Option<String> = tx.query_row("SELECT state FROM compute_spend_rentals WHERE token=?1",[words[1]],|r|r.get(0)).optional().map_err(sql)?;
    let Some(state)=state else { return Err("no encuentro esa simulación local".into()) };
    if state == "stopped" { return Ok("La simulación Fake ya estaba detenida.".into()); }
    if !fake.stop(&tx,words[1],now)? { return Err("Fake no confirmó el stop; se conserva la reserva incierta".into()); }
    tx.execute("UPDATE compute_spend_rentals SET state='stopped',est_micro=0,billed_micro=0,gone_ms=?2,changed_ms=?2 WHERE token=?1",params![words[1],now]).map_err(sql)?;
    tx.execute("UPDATE compute_spend_credit_reservations SET released_ms=?2 WHERE token=?1 AND released_ms IS NULL",params![words[1],now]).map_err(sql)?;
    tx.commit().map_err(sql)?;
    Ok("Detenida solo la simulación falsa local; no confirma recursos reales ni cancela nada en Google.".into())
}

fn status(db: &rusqlite::Connection, now: i64) -> Result<String,String> {
    let mut out = vec!["Gasto desactivado · registro local sin proveedores conectados.\n/gasto help: importes y simulaciones · /cost: modelos · /budget: límites de modelos.".to_owned()];
    let mut limits = db.prepare("SELECT scope,currency,max_micro FROM compute_spend_limits ORDER BY scope,currency").map_err(sql)?;
    for row in limits.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?))).map_err(sql)? {
        let (scope,code,cap)=row.map_err(sql)?;
        let used: i64 = db.query_row("SELECT COALESCE(SUM(CASE WHEN gone_ms IS NULL THEN max(max_micro,est_micro,billed_micro) ELSE max(est_micro,billed_micro) END),0) FROM compute_spend_rentals WHERE currency=?1 AND (?2='global' OR provider=substr(?2,10))",params![code,scope],|r|r.get(0)).map_err(sql)?;
        out.push(format!("Tope bruto {scope}: usado/reservado {} de {}.",money(used,&code),money(cap,&code)));
    }
    let mut credits = db.prepare("SELECT provider,grant_id,currency,amount_micro,expires_ms,coverage,state,covered_through_ms FROM compute_spend_credits ORDER BY provider,currency,expires_ms,grant_id").map_err(sql)?;
    for row in credits.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,i64>(3)?,r.get::<_,i64>(4)?,r.get::<_,String>(5)?,r.get::<_,String>(6)?,r.get::<_,Option<i64>>(7)?))).map_err(sql)? {
        let (provider,grant,code,amount,expires,coverage,state,through)=row.map_err(sql)?;
        let effective = if expires <= now { "vencido" } else if state == "pending" { "pendiente; no se descuenta" } else if through.is_none_or(|t| t < now) { "cobertura de cargos atrasada; no se descuenta" } else { "confirmado manualmente; cobertura estimada, no descuento de factura" };
        out.push(format!("Crédito {provider}/{grant}: {} · vence_ms_UTC={expires} · cobertura={coverage} · {effective}.",money(amount,&code)));
    }
    let mut balance = db.prepare("SELECT c.provider,c.grant_id,c.currency,c.amount_micro,c.expires_ms,c.state,c.covered_through_ms,
        COALESCE((SELECT SUM(x.amount_micro) FROM compute_spend_credit_reservations x WHERE x.grant_id=c.grant_id AND x.released_ms IS NULL),0)
        FROM compute_spend_credits c ORDER BY c.provider,c.currency,c.grant_id").map_err(sql)?;
    for row in balance.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,i64>(3)?,r.get::<_,i64>(4)?,r.get::<_,String>(5)?,r.get::<_,Option<i64>>(6)?,r.get::<_,i64>(7)?))).map_err(sql)? {
        let (provider,grant,code,amount,expires,state,through,reserved)=row.map_err(sql)?;
        let available=if state=="confirmed" && expires>now && through.is_some_and(|t|t>=now) { amount.saturating_sub(reserved).max(0) } else { 0 };
        out.push(format!("Saldo {provider}/{grant}: registrado {}, reservado {}, disponible {}; vence_ms_UTC={expires}.",money(amount,&code),money(reserved,&code),money(available,&code)));
    }
    let mut rentals = db.prepare("SELECT token,offer,currency,max_micro,deadline_ms,state FROM compute_spend_rentals ORDER BY created_ms DESC,token LIMIT 50").map_err(sql)?;
    for row in rentals.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,i64>(3)?,r.get::<_,i64>(4)?,r.get::<_,String>(5)?))).map_err(sql)? {
        let (token,offer,code,max,deadline,state)=row.map_err(sql)?;
        out.push(format!("Fake {token}/{offer}: {state}, reserva bruta {}, fin_ms_UTC={deadline}{}.",money(max,&code),if deadline <= now { " (límite vencido; revisar, sin sustitución)" } else { "" }));
    }
    if out.len()==1 { out.push("Sin topes, concesiones manuales ni simulaciones registradas.".into()); }
    Ok(out.join("\n"))
}

#[cfg(test)]
mod tests;
