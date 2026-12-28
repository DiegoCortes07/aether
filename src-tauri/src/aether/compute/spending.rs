//! Local, gross-first spending ledger. This module deliberately has no live
//! provider implementation: all create/lookup/stop operations target Fake.

use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};
use super::store::Store;
mod recovery;
mod manual;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct GoogleWindow {
    pub alias: String,
    pub revision: i64,
    pub cutoff_ms: i64,
}

const SCHEMA: &str = include_str!("spending/schema.sql");
const MICRO: i64 = 1_000_000;
const HOUR_MS: u64 = 3_600_000;
const MAX_CREDIT_READING_AGE_MS: i64 = 86_400_000;
const MAX_HOURS: u64 = 24;
const GOOGLE_PLAN_HOURS: u64 = 72;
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
     /gasto simulate <id-simulación> <oferta> <horas> <micro/h> <fijo-micro> <MONEDA> <fin-ms-UTC> [full]\n\
     /gasto reconcile <id-simulación> | stop <id-simulación> | stop-all\n\
     /gasto credit <proveedor> <concesión> <MONEDA> <micro> <vence-ms-UTC> <cobertura>\n\
     /gasto confirm-credit <concesión> <cargos-incluidos-hasta-ms-UTC>\n\
     /gasto credit-reading <concesión> <saldo-micro> <corte-ms-UTC>\n\
     /gasto settle <id-simulación> <concesión> <id-factura> <micro> <cargos-incluidos-hasta-ms-UTC>\n\
     /gasto recovery [reconcile <id-simulación> | stop <id-simulación>]\n\
     /gasto google-plan <horas> <máquina-micro/h|?> <GPU-micro/h|?> <disco-activo-micro/h|?> <disco-retenido-micro/h|?> <salida-micro|?> <fin-ms-UTC> [retencion <horas|?>]\n\
     /gasto google-readback <id-manual>\n\
     /gasto manual ayuda|lista|crear|revisar|margen|vincular|vinculos|cerrar|confirmar ...\n\
     Importes en enteros de millonésimas. No consulta cuentas ni activa gasto real.".to_owned()
}

/// The absence view must not bootstrap the ledger or enumerate VM aliases.
pub(super) fn manual_summary(store: &Store, now: u64) -> Result<Option<String>, String> {
    manual::dashboard(&store.conn, db_time(now)?)
}

/// Read-only evidence for a manually declared Google VM window bound to one
/// current registered SSH identity. This never grants spend or machine access.
pub(super) fn google_window(
    db: &rusqlite::Connection,
    machine: &super::machines::Machine,
    deadline_ms: u64,
) -> Result<GoogleWindow, String> {
    manual::google_window(db, machine, deadline_ms)
}

/// Local spending interface. `args` excludes the `/gasto` command name.
pub(super) fn command(store: &mut Store, args: &str, now: u64) -> Result<String, String> {
    let words: Vec<&str> = args.split_whitespace().collect();
    if words.first() == Some(&"manual") {
        if args.len() > 512 || args.chars().any(char::is_control) { return Err("Usa /gasto manual ayuda en una sola línea.".into()); }
        return manual::command(store, &words, now);
    }
    if words.first() == Some(&"help") { return Ok(usage()); }
    if words.first() == Some(&"google-plan") {
        return google_plan(&words, db_time(now)?);
    }
    store.writable()?;
    initialize(&store.conn)?;
    let now = db_time(now)?;
    match words.first().copied().unwrap_or("status") {
        "status" if words.len() <= 1 => status(&store.conn, now),
        "quote" => quote(&words),
        "limit" => set_limit(&mut store.conn, &words, now),
        "credit" => add_credit(&mut store.conn, &words, now),
        "confirm-credit" => confirm_credit(&mut store.conn, &words, now),
        "credit-reading" => credit_reading(&mut store.conn, &words, now),
        "settle" => settle_credit(&mut store.conn, &words, now),
        "simulate" => simulate(&mut store.conn, &words, now),
        "reconcile" => reconcile(&mut store.conn, &words, now),
        "stop" => stop_fake(&mut store.conn, &words, now),
        "stop-all" if words.len() == 1 => stop_all_fake(&mut store.conn, now),
        "recovery" => recovery::command(&mut store.conn, &words, now),
        "google-readback" => google_readback(&words),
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
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql)?;
    let changed = tx.execute("UPDATE compute_spend_credits SET state='confirmed',observed_ms=?2,covered_through_ms=?3
        WHERE grant_id=?1 AND state='pending' AND expires_ms>?2", params![words[1],now,through]).map_err(sql)?;
    if changed != 1 { return Err("no hay una concesión pendiente y vigente con ese identificador".into()); }
    let amount: i64 = tx.query_row("SELECT amount_micro FROM compute_spend_credits WHERE grant_id=?1",[words[1]],|r|r.get(0)).map_err(sql)?;
    tx.execute("INSERT INTO compute_spend_credit_readings(grant_id,as_of_ms,balance_micro,recorded_ms) VALUES(?1,?2,?3,?4)",params![words[1],through,amount,now]).map_err(sql)?;
    tx.commit().map_err(sql)?;
    Ok("Lectura manual fechada; Aether no consultó una cuenta. La reserva bruta no cambia.".into())
}

fn credit_reading(db: &mut rusqlite::Connection, words: &[&str], now: i64) -> Result<String, String> {
    if words.len() != 4 || !ident(words[1]) { return Err(usage()); }
    let balance = integer(words[2], "saldo")?;
    let as_of = integer(words[3], "corte")?;
    if balance < 0 || as_of < 0 || as_of > now {
        return Err("la lectura requiere saldo no negativo y corte no futuro".into());
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql)?;
    let grant_data: Option<(i64, i64, String)> = tx.query_row(
        "SELECT amount_micro,expires_ms,currency FROM compute_spend_credits WHERE grant_id=?1 AND state='confirmed'",
        [words[1]], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    ).optional().map_err(sql)?;
    let Some((grant_amount, expires, code)) = grant_data else {
        return Err("solo se registra lectura para una concesión confirmada".into());
    };
    if balance > grant_amount || as_of > expires {
        return Err("saldo/corte excede la concesión o su vigencia".into());
    }
    let inserted = tx.execute(
        "INSERT INTO compute_spend_credit_readings(grant_id,as_of_ms,balance_micro,recorded_ms)
         VALUES(?1,?2,?3,?4) ON CONFLICT(grant_id,as_of_ms) DO NOTHING",
        params![words[1], as_of, balance, now],
    ).map_err(sql)?;
    if inserted == 0 {
        let same: bool = tx.query_row(
            "SELECT balance_micro=?3 FROM compute_spend_credit_readings WHERE grant_id=?1 AND as_of_ms=?2",
            params![words[1], as_of, balance], |r| r.get(0),
        ).map_err(sql)?;
        if !same { return Err("ya existe una lectura para ese corte con otro saldo".into()); }
    }
    tx.commit().map_err(sql)?;
    Ok(format!("Lectura manual registrada para {} al corte {as_of}; se concilia solo una vez.", money(balance, &code)))
}

fn credit_available(db: &rusqlite::Connection, grant: &str, now: i64) -> Result<(i64, i64, i64), String> {
    let row: Option<(i64, i64, String, Option<i64>, i64)> = db.query_row(
        "SELECT c.amount_micro,c.expires_ms,c.state,
            COALESCE((SELECT r.as_of_ms FROM compute_spend_credit_readings r WHERE r.grant_id=c.grant_id ORDER BY r.as_of_ms DESC LIMIT 1),c.covered_through_ms),
            COALESCE((SELECT r.balance_micro FROM compute_spend_credit_readings r WHERE r.grant_id=c.grant_id ORDER BY r.as_of_ms DESC LIMIT 1),c.amount_micro)
         FROM compute_spend_credits c WHERE c.grant_id=?1",
        [grant], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    ).optional().map_err(sql)?;
    let Some((amount, expires, state, as_of, balance)) = row else { return Ok((0, 0, 0)); };
    let reserved: i64 = db.query_row(
        "SELECT COALESCE(SUM(amount_micro),0) FROM compute_spend_credit_reservations WHERE grant_id=?1 AND released_ms IS NULL",
        [grant], |r| r.get(0),
    ).map_err(sql)?;
    if state != "confirmed" || expires <= now || as_of.is_none() { return Ok((amount, reserved, 0)); }
    let as_of = as_of.unwrap();
    if as_of > now || now.saturating_sub(as_of) > MAX_CREDIT_READING_AGE_MS { return Ok((amount, reserved, 0)); }
    let billed: i64 = db.query_row(
        "SELECT COALESCE(SUM(amount_micro),0) FROM compute_spend_credit_bills WHERE grant_id=?1 AND covered_through_ms>?2",
        params![grant, as_of], |r| r.get(0),
    ).map_err(sql)?;
    Ok((amount, reserved, (balance.saturating_sub(reserved).saturating_sub(billed)).max(0)))
}

fn settle_credit(db: &mut rusqlite::Connection, words: &[&str], now: i64) -> Result<String, String> {
    if words.len() != 6 || !ident(words[1]) || !ident(words[2]) || !ident(words[3]) { return Err(usage()); }
    let amount = integer(words[4], "factura")?;
    let covered = integer(words[5], "corte de cargos")?;
    if amount < 0 || covered < 0 || covered > now {
        return Err("factura no negativa y corte de cargos no futuro requeridos".into());
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql)?;
    let simulation_exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM compute_spend_rentals WHERE token=?1 AND provider='fake')",
        [words[1]], |r| r.get(0),
    ).map_err(sql)?;
    if !simulation_exists { return Err("la liquidación debe corresponder a una simulación Fake existente".into()); }
    let grant_exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM compute_spend_credit_reservations x
         JOIN compute_spend_credits c USING(grant_id)
         WHERE x.token=?1 AND x.grant_id=?2 AND c.provider='fake' AND c.state='confirmed')",
        params![words[1],words[2]], |r| r.get(0),
    ).map_err(sql)?;
    if !grant_exists { return Err("la simulación Fake no tenía una reserva de esa concesión confirmada".into()); }
    let inserted = tx.execute(
        "INSERT INTO compute_spend_credit_bills(grant_id,bill_id,amount_micro,covered_through_ms,observed_ms,simulation_id)
         VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(grant_id,bill_id) DO NOTHING",
        params![words[2], words[3], amount, covered, now, words[1]],
    ).map_err(sql)?;
    if inserted == 0 {
        let same: bool = tx.query_row(
            "SELECT amount_micro=?3 AND covered_through_ms=?4 AND simulation_id=?5
             FROM compute_spend_credit_bills WHERE grant_id=?1 AND bill_id=?2",
            params![words[2], words[3], amount, covered, words[1]], |r| r.get(0),
        ).map_err(sql)?;
        if !same { return Err("id de factura ya usado con otros datos; no se cambió el ledger".into()); }
    }
    // Reconstruct gross billed usage from distinct manual bill identities. A
    // delayed invoice remains a cost even if the simulated resource is gone.
    tx.execute("UPDATE compute_spend_rentals SET billed_micro=(
            SELECT COALESCE(SUM(amount_micro),0) FROM compute_spend_credit_bills WHERE simulation_id=?1)
            WHERE token=?1 AND provider='fake'", [words[1]]).map_err(sql)?;
    tx.execute(
        "UPDATE compute_spend_credit_reservations SET released_ms=?3
         WHERE token=?1 AND grant_id=?2 AND released_ms IS NULL",
        params![words[1], words[2], now],
    ).map_err(sql)?;
    tx.commit().map_err(sql)?;
    Ok(format!("Factura manual {} conciliada una sola vez; la reserva pasa a cargo observado y el tope bruto no se reduce.", words[3]))
}

fn simulate(db: &mut rusqlite::Connection, words: &[&str], now: i64) -> Result<String, String> {
    if !(words.len() == 8 || (words.len() == 9 && words[8] == "full")) { return Err(usage()); }
    let full_coverage = words.len() == 9;
    let (simulation_id, offer, hours, rate, fixed, code, deadline) = (
        words[1], words[2], integer(words[3], "horas")?, integer(words[4], "tarifa")?,
        integer(words[5], "coste fijo")?, words[6], integer(words[7], "fin")?,
    );
    let fake = Fake;
    let caps = fake.capabilities();
    if !ident(simulation_id) || !ident(offer) || !currency(code) || hours <= 0
        || hours as u64 > caps.max_hours || rate <= 0 || fixed < 0
        || deadline <= now || deadline as u64 > now as u64 + (hours as u64).saturating_mul(HOUR_MS)
        || !caps.hard_deadline {
        return Err("simulación inválida: Fake admite hasta 24 h y exige hora de fin dentro de la ventana".into());
    }
    let max = gross(hours, rate, fixed)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql)?;
    if let Some((provider, old_offer, old_hours, old_rate, old_fixed, old_currency, old_deadline, state)) =
        tx.query_row("SELECT provider,offer,hours,price_micro_per_hour,fixed_micro,currency,deadline_ms,state
            FROM compute_spend_rentals WHERE token=?1", [simulation_id], |r| Ok((
                r.get::<_,String>(0)?, r.get::<_,String>(1)?, r.get::<_,i64>(2)?, r.get::<_,i64>(3)?,
                r.get::<_,i64>(4)?, r.get::<_,String>(5)?, r.get::<_,i64>(6)?, r.get::<_,String>(7)?,
            ))).optional().map_err(sql)? {
        if (provider.as_str(), old_offer.as_str(), old_hours, old_rate, old_fixed, old_currency.as_str(), old_deadline)
            != ("fake", offer, hours, rate, fixed, code, deadline) {
            return Err("id de simulación ya usado con otra solicitud; no se creó un reemplazo".into());
        }
        return Ok(format!("La simulación Fake {simulation_id} ya existe en estado {state}; sin repetir creación."));
    }
    if tx.query_row("SELECT EXISTS(SELECT 1 FROM compute_fake_resources WHERE token=?1)",
        [simulation_id], |row| row.get::<_,bool>(0)).map_err(sql)? {
        return Err("identidad Fake sin reserva; no se reutiliza ni se reemplaza. Revisa /gasto recovery.".into());
    }
    for scope in ["global".to_owned(), "provider:fake".to_owned()] {
        let cap: Option<i64> = tx.query_row("SELECT max_micro FROM compute_spend_limits WHERE scope=?1 AND currency=?2", params![scope,code], |r| r.get(0)).optional().map_err(sql)?;
        if let Some(cap) = cap {
            let used: i64 = tx.query_row("SELECT COALESCE(SUM(CASE WHEN gone_ms IS NULL THEN max(max_micro,est_micro,billed_micro) ELSE max(est_micro,billed_micro) END),0)
                FROM compute_spend_rentals WHERE currency=?1 AND (?2='global' OR provider='fake')", params![code,scope], |r| r.get(0)).map_err(sql)?;
            if max > cap.saturating_sub(used) {
                return Err(format!("reserva bruta {} + vigente {} supera tope {} ({scope}); no se despachó ni Fake", money(max,code),money(used,code),money(cap,code)));
            }
        } else if scope == "global" { return Err(format!("falta tope bruto global para {code}; no se creó nada")); }
    }
    let grants: Vec<(String, String)> = {
        let mut stmt = tx.prepare("SELECT grant_id,coverage FROM compute_spend_credits
            WHERE provider='fake' AND currency=?1 AND state='confirmed' AND expires_ms>=?2
            ORDER BY expires_ms,grant_id").map_err(sql)?;
        let rows = stmt.query_map(params![code,deadline], |r| Ok((r.get(0)?,r.get(1)?))).map_err(sql)?;
        rows.collect::<Result<_,_>>().map_err(sql)?
    };
    let mut remaining = max;
    let mut covered = 0i64;
    let mut reservations = Vec::new();
    for (grant, coverage) in grants {
        if coverage != "*" && coverage != offer { continue; }
        let (_, _, available) = credit_available(&tx, &grant, now)?;
        let amount = available.min(remaining);
        if amount > 0 {
            reservations.push((grant, amount));
            covered += amount;
            remaining -= amount;
        }
    }
    if full_coverage && covered < max {
        return Err(format!("cobertura completa insuficiente: disponible {}, bruto requerido {}; no se despachó ni Fake", money(covered,code), money(max,code)));
    }
    tx.execute("INSERT INTO compute_spend_rentals(token,provider,offer,hours,price_micro_per_hour,fixed_micro,currency,max_micro,est_micro,billed_micro,deadline_ms,state,created_ms,changed_ms,gone_ms)
        VALUES(?1,'fake',?2,?3,?4,?5,?6,?7,0,0,?8,'uncertain',?9,?9,NULL)",
        params![simulation_id,offer,hours,rate,fixed,code,max,deadline,now]).map_err(sql)?;
    for (grant, amount) in reservations {
        tx.execute("INSERT INTO compute_spend_credit_reservations(token,grant_id,amount_micro,created_ms,released_ms) VALUES(?1,?2,?3,?4,NULL)",
            params![simulation_id,grant,amount,now]).map_err(sql)?;
    }
    match fake.create(&tx,simulation_id,offer,deadline,now)? {
        CreateReply::Confirmed(_) | CreateReply::ResponseUnknown => {}
    }
    tx.commit().map_err(sql)?;
    Ok(format!("Solo Fake: respuesta incierta en create; id de simulación {simulation_id}, reserva bruta {}. Cobertura manual reservada: {}. Usa reconcile; no se reintentará ni sustituirá automáticamente.",money(max,code),money(covered,code)))
}

/// A token alone is not a receipt. Do not reconcile another resource or
/// release its reservation on a crossed provider, offer or deadline.
fn fake_binding(db: &rusqlite::Connection, token: &str) -> Result<bool, String> {
    db.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM compute_fake_resources f
            LEFT JOIN compute_spend_rentals r ON r.token=f.token WHERE f.token=?1
            AND (f.resource_id!='fake-'||f.token OR (r.token IS NOT NULL AND
                (r.provider!='fake' OR r.offer!=f.offer OR r.deadline_ms!=f.deadline_ms))))",
        [token], |row| row.get(0),
    ).map_err(sql)
}

fn reconcile(db: &mut rusqlite::Connection, words: &[&str], now: i64) -> Result<String,String> {
    if words.len()!=2 || !ident(words[1]) { return Err(usage()); }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql)?;
    let current: Option<(String,i64)> = tx.query_row("SELECT state,deadline_ms FROM compute_spend_rentals WHERE token=?1", [words[1]], |r| Ok((r.get(0)?,r.get(1)?))).optional().map_err(sql)?;
    let Some((state,deadline)) = current else { return Err("no encuentro esa simulación local".into()) };
    if !fake_binding(&tx, words[1])? { return Err("La identidad no coincide; se conserva la reserva.".into()); }
    let active_resource = Fake.lookup(&tx,words[1])?;
    let observed: Option<(String,String)> = tx.query_row(
        "SELECT state,resource_id FROM compute_fake_resources WHERE token=?1", [words[1]],
        |row| Ok((row.get(0)?,row.get(1)?)),
    ).optional().map_err(sql)?;
    match observed {
        Some((fake_state, resource)) if fake_state == "active" && state != "stopped" => {
            let resource = active_resource.unwrap_or(resource);
            tx.execute("UPDATE compute_spend_rentals SET state='active',changed_ms=?2 WHERE token=?1 AND state IN ('intended','uncertain')",
                params![words[1],now]).map_err(sql)?;
            tx.commit().map_err(sql)?;
            let late = if now >= deadline { "; límite vencido, sin reemplazo automático ni parada garantizada" } else { "" };
            Ok(format!("Reconciliación local Fake: recurso {resource} activo{late}; sigue reservado; no es un recurso ni una confirmación de Google u otro proveedor."))
        }
        Some((fake_state, resource)) if fake_state == "active" => {
            let resource = active_resource.unwrap_or(resource);
            Ok(format!("Inconsistencia local: Fake {resource} sigue activo aunque el ledger dice detenido; usa /gasto stop {}. No se liberó ninguna reserva.",words[1]))
        }
        Some((fake_state, resource)) if fake_state == "stopped" => {
            let held: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM compute_spend_credit_reservations WHERE token=?1 AND released_ms IS NULL)",
                [words[1]], |row| row.get(0),
            ).map_err(sql)?;
            if state == "stopped" && !held {
                return Ok(format!("Fake {resource} ya estaba detenido y conciliado; no se cambió el ledger."));
            }
            tx.execute("UPDATE compute_spend_rentals SET state='stopped',gone_ms=COALESCE(gone_ms,?2),changed_ms=?2 WHERE token=?1",
                params![words[1],now]).map_err(sql)?;
            tx.execute("UPDATE compute_spend_credit_reservations SET released_ms=?2 WHERE token=?1 AND released_ms IS NULL",
                params![words[1],now]).map_err(sql)?;
            tx.commit().map_err(sql)?;
            Ok(format!("Fake confirma que {resource} está detenido; la parada se reconcilió y solo entonces se liberó la cobertura reservada."))
        }
        Some((fake_state, _)) => Err(format!("estado Fake desconocido ({fake_state}); no se libera cobertura")),
        None if state == "stopped" => Ok("Ledger detenido, pero no hay recibo Fake que pruebe su estado; no se liberó cobertura. Revisa la identidad local antes de actuar.".into()),
        None => Ok(format!("Estado incierto para Fake {}; no se encontró identidad local; no se reintenta ni se libera la reserva.",words[1])),
    }
}

fn stop_fake(db: &mut rusqlite::Connection, words: &[&str], now: i64) -> Result<String,String> {
    if words.len()!=2 || !ident(words[1]) { return Err(usage()); }
    let fake = Fake;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql)?;
    let state: Option<String> = tx.query_row("SELECT state FROM compute_spend_rentals WHERE token=?1",[words[1]],|r|r.get(0)).optional().map_err(sql)?;
    if !fake_binding(&tx, words[1])? { return Err("La identidad no coincide; se conserva la reserva.".into()); }
    let fake_state: Option<String> = tx.query_row("SELECT state FROM compute_fake_resources WHERE token=?1",[words[1]],|r|r.get(0)).optional().map_err(sql)?;
    if state.is_none() && fake_state.is_none() { return Err("no encuentro esa simulación local".into()); }
    let held: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM compute_spend_credit_reservations WHERE token=?1 AND released_ms IS NULL)",
        [words[1]], |row| row.get(0),
    ).map_err(sql)?;
    if fake_state.as_deref() == Some("stopped") && state.as_deref().is_none_or(|value| value == "stopped") && !held {
        return Ok("La simulación Fake ya estaba detenida y conciliada.".into());
    }
    match fake_state.as_deref() {
        Some("active") => {
            if !fake.stop(&tx,words[1],now)? { return Err("Fake no confirmó el stop; se conserva la reserva incierta".into()); }
        }
        Some("stopped") => {}
        None => return Err("no hay recibo Fake de parada; se conserva la reserva incierta".into()),
        _ => return Err("estado Fake no reconocido; se conserva la reserva incierta".into()),
    }
    tx.execute("UPDATE compute_spend_rentals SET state='stopped',gone_ms=COALESCE(gone_ms,?2),changed_ms=?2 WHERE token=?1",params![words[1],now]).map_err(sql)?;
    tx.execute("UPDATE compute_spend_credit_reservations SET released_ms=?2 WHERE token=?1 AND released_ms IS NULL",params![words[1],now]).map_err(sql)?;
    tx.commit().map_err(sql)?;
    Ok("Fake confirmó la parada: detenida solo la simulación falsa local; su reserva local ya es liberable; no confirma recursos reales ni cancela nada en Google.".into())
}

fn stop_all_fake(db: &mut rusqlite::Connection, now: i64) -> Result<String, String> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql)?;
    let ids: Vec<(String,String)> = {
        let mut stmt = tx.prepare("SELECT token,state FROM compute_fake_resources ORDER BY token").map_err(sql)?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?,r.get(1)?))).map_err(sql)?;
        rows.collect::<Result<_, _>>().map_err(sql)?
    };
    let fake = Fake;
    let mut reconciled = 0usize;
    for (id, fake_state) in &ids {
        if !fake_binding(&tx, id)? { continue; }
        let needs_close: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM compute_spend_rentals WHERE token=?1 AND state!='stopped')
                    OR EXISTS(SELECT 1 FROM compute_spend_credit_reservations WHERE token=?1 AND released_ms IS NULL)",
            [id], |row| row.get(0),
        ).map_err(sql)?;
        if fake_state == "stopped" && !needs_close { continue; }
        match fake_state.as_str() {
            "active" if !fake.stop(&tx, id, now)? => {
                return Err(format!("no se confirmó stop-all de Fake {id}; se conservan reservas y estado"));
            }
            "active" | "stopped" => {}
            _ => return Err(format!("estado Fake no reconocido para {id}; stop-all conserva el ledger")),
        }
        tx.execute(
            "UPDATE compute_spend_rentals SET state='stopped',gone_ms=COALESCE(gone_ms,?2),changed_ms=?2 WHERE token=?1",
            params![id, now],
        ).map_err(sql)?;
        reconciled += 1;
        tx.execute(
            "UPDATE compute_spend_credit_reservations SET released_ms=?2 WHERE token=?1 AND released_ms IS NULL",
            params![id, now],
        ).map_err(sql)?;
    }
    let unresolved: i64 = tx.query_row(
        "SELECT COUNT(*) FROM compute_spend_rentals r
         WHERE (r.state IN ('intended','uncertain','active') OR
                (r.state='stopped' AND EXISTS(SELECT 1 FROM compute_spend_credit_reservations x
                 WHERE x.token=r.token AND x.released_ms IS NULL)))
           AND NOT EXISTS(SELECT 1 FROM compute_fake_resources f WHERE f.token=r.token AND f.state='stopped'
               AND r.provider='fake' AND f.resource_id='fake-'||r.token AND f.offer=r.offer AND f.deadline_ms=r.deadline_ms)",
        [], |r| r.get(0),
    ).map_err(sql)?;
    tx.commit().map_err(sql)?;
    Ok(format!(
        "stop-all reconcilió {} simulaciones Fake locales (detenidas o ya detenidas); quedan {unresolved} sin prueba Fake de parada, con sus reservas conservadas. Ningún recurso real fue consultado, detenido ni confirmado.",
        reconciled,
    ))
}

fn optional_micro(raw: &str, field: &str) -> Result<Option<i64>, String> {
    if raw == "?" { return Ok(None); }
    let value = integer(raw, field)?;
    if value < 0 { return Err(format!("{field} debe ser no negativo o ?")); }
    Ok(Some(value))
}

fn google_plan(words: &[&str], now: i64) -> Result<String, String> {
    if words.len() != 8 && !(words.len() == 10 && words[8] == "retencion") { return Err(usage()); }
    let hours = integer(words[1], "horas")?;
    let retention_assumed = words.len() == 8;
    let retention_hours = if retention_assumed { Some(hours) } else { optional_hours(words[9])? };
    let machine = optional_micro(words[2], "máquina")?;
    let gpu = optional_micro(words[3], "GPU")?;
    let active_disk = optional_micro(words[4], "disco activo")?;
    let retained_disk = optional_micro(words[5], "disco retenido")?;
    let egress = optional_micro(words[6], "salida")?;
    let deadline = integer(words[7], "fin")?;
    if hours <= 0 || hours > GOOGLE_PLAN_HOURS as i64 || deadline <= now
        || deadline as u64 > now as u64 + (hours as u64).saturating_mul(HOUR_MS) {
        return Err("plan inválido: requiere hasta 72 h y una fecha de fin futura dentro de esa ventana".into());
    }
    let active_total = match (machine, gpu, active_disk) {
        (Some(vm), Some(gpu), Some(disk)) => Some(vm.checked_add(gpu)
            .and_then(|n| n.checked_add(disk))
            .and_then(|n| n.checked_mul(hours))
            .ok_or_else(|| "subtotal de VM + GPU + disco activo fuera del rango entero; no se estimó".to_owned())?),
        _ => None,
    };
    let retained_total = match (retained_disk, retention_hours) {
        (Some(rate), Some(retention_hours)) => Some(rate.checked_mul(retention_hours)
            .ok_or_else(|| "subtotal de disco retenido fuera del rango entero; no se estimó".to_owned())?),
        _ => None,
    };
    let total = match (active_total, retained_total, egress) {
        (Some(active), Some(retained), Some(egress)) => Some(active.checked_add(retained)
            .and_then(|n| n.checked_add(egress))
            .ok_or_else(|| "costo total fuera del rango entero; no se estimó".to_owned())?),
        _ => None,
    };
    let show = |value: Option<i64>, unit: &str| value.map(|n| money(n, "USD"))
        .unwrap_or_else(|| format!("precio desconocido ({unit}); total no estimable"));
    let active_show = active_total.map(|n| money(n, "USD"))
        .unwrap_or_else(|| "no estimable: falta una tarifa".into());
    let retained_show = retained_total.map(|n| money(n, "USD"))
        .unwrap_or_else(|| "no estimable: falta la tarifa o la retención".into());
    let retention_label = if retention_assumed {
        format!("retención no indicada; se asume la misma duración de la VM: {hours} h")
    } else {
        retention_hours.map_or_else(|| "retención desconocida (ingresada como ?)".into(),
            |value| format!("retención ingresada: {value} h"))
    };
    let cost = total.map(|n| format!("total bruto: {}", money(n, "USD")))
        .unwrap_or_else(|| "total bruto no estimable: hay tarifas o retención desconocidas".into());
    Ok(format!(
        "Google/Linux · plan local. No se consultó Google ni se inició nada; no se activa el gasto.\n\
         Horizonte activo {hours} h; fin_ms_UTC={deadline} (revisión manual obligatoria).\n\
         Tarifas por hora: VM {}, GPU {}, disco activo {}, disco retenido {}.\n\
         Subtotal VM + GPU + disco activo x {hours} h: {active_show}.\n\
         Subtotal disco retenido x {} h: {retained_show} ({retention_label}).\n\
         Salida una vez: {}. Estimación · {cost}.\n\
         Confirma si la GPU ya está incluida en la VM. Puede haber cargos adicionales por más retención, IP, operaciones, snapshots o almacenamiento externo.\n\
         Revisa /equipos para capacidad, /cost y /budget para modelos. Antes de borrar, comprueba la copia de tus datos. Revisa en la consola la VM, los discos y la IP tras detenerla. No hay reemplazo automático ni parada remota garantizada.",
        show(machine, "micro/h"), show(gpu, "micro/h"), show(active_disk, "micro/h"),
        show(retained_disk, "micro/h"),
        retention_hours.map_or_else(|| "?".into(), |n| n.to_string()), show(egress, "micro"),
    ))
}

fn optional_hours(raw: &str) -> Result<Option<i64>, String> {
    if raw == "?" { return Ok(None); }
    let value = integer(raw, "horas de retención")?;
    if !(0..=GOOGLE_PLAN_HOURS as i64).contains(&value) {
        return Err(format!("horas de retención deben estar entre 0 y {GOOGLE_PLAN_HOURS}, o ?"));
    }
    Ok(Some(value))
}

fn google_readback(words: &[&str]) -> Result<String, String> {
    if words.len() != 2 || !ident(words[1]) { return Err(usage()); }
    Ok(format!(
        "Lectura manual pendiente para id {}: no consulté Google ni verifiqué que exista. Fuera de Aether comprueba VM/estado, discos activos y retenidos, IP/reservas, facturas/cargos y última fecha de fin. Si aparece huérfano, conserva evidencia y decide manualmente detenerlo o preservar datos; no borrar ni reemplazar automáticamente.",
        words[1],
    ))
}

fn status(db: &rusqlite::Connection, now: i64) -> Result<String,String> {
    let mut out = vec!["Gasto desactivado · registro local sin proveedores conectados.\n/gasto help: importes y simulaciones · /gasto manual: VM registradas por ti · /cost: modelos · /budget: límites de modelos.".to_owned()];
    let mut limits = db.prepare("SELECT scope,currency,max_micro FROM compute_spend_limits ORDER BY scope,currency").map_err(sql)?;
    for row in limits.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?))).map_err(sql)? {
        let (scope,code,cap)=row.map_err(sql)?;
        let used: i64 = db.query_row("SELECT COALESCE(SUM(CASE WHEN gone_ms IS NULL THEN max(max_micro,est_micro,billed_micro) ELSE max(est_micro,billed_micro) END),0) FROM compute_spend_rentals WHERE currency=?1 AND (?2='global' OR provider=substr(?2,10))",params![code,scope],|r|r.get(0)).map_err(sql)?;
        out.push(format!("Tope bruto {scope}: usado/reservado {} de {}.",money(used,&code),money(cap,&code)));
    }
    let credit_rows:Vec<(String,String,String,i64,i64,String,String,Option<i64>)>={
        let mut stmt=db.prepare("SELECT provider,grant_id,currency,amount_micro,expires_ms,coverage,state,covered_through_ms
            FROM compute_spend_credits ORDER BY provider,currency,expires_ms,grant_id").map_err(sql)?;
        let rows=stmt.query_map([],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?))).map_err(sql)?;
        rows.collect::<Result<_,_>>().map_err(sql)?
    };
    for (provider,grant,code,amount,expires,coverage,state,legacy_cutoff) in credit_rows {
        let (_,reserved,available)=credit_available(db,&grant,now)?;
        let cutoff:Option<i64>=db.query_row("SELECT COALESCE((SELECT as_of_ms FROM compute_spend_credit_readings WHERE grant_id=?1 ORDER BY as_of_ms DESC LIMIT 1),?2)",params![grant,legacy_cutoff],|r|r.get(0)).map_err(sql)?;
        let effective=if expires<=now { "vencido; disponible cero" }
            else if state=="pending" { "pendiente; no se descuenta" }
            else if cutoff.is_none_or(|t| t > now || now.saturating_sub(t)>MAX_CREDIT_READING_AGE_MS) { "lectura vencida; actualice manualmente; disponible cero" }
            else { "confirmado manualmente; no es saldo consultado por Aether" };
        out.push(format!("Saldo {provider}/{grant}: registrado {}, reservado {}, disponible {}; vence_ms_UTC={expires}, corte_manual_ms_UTC={cutoff:?}, cobertura={coverage}; {effective}.",money(amount,&code),money(reserved,&code),money(available,&code)));
    }
    let mut rentals = db.prepare("SELECT token,offer,currency,max_micro,deadline_ms,state FROM compute_spend_rentals ORDER BY created_ms DESC,token LIMIT 50").map_err(sql)?;
    for row in rentals.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,i64>(3)?,r.get::<_,i64>(4)?,r.get::<_,String>(5)?))).map_err(sql)? {
        let (token,offer,code,max,deadline,state)=row.map_err(sql)?;
        out.push(format!("Simulación Fake {token}/{offer}: {state}, reserva bruta {}, fin_ms_UTC={deadline}{}.",money(max,&code),if deadline <= now { " (límite vencido; revisar, sin sustitución)" } else { "" }));
    }
    if let Some(line) = manual::dashboard(db, now)? { out.push(line); }
    if out.len()==1 { out.push("Sin topes, concesiones manuales ni simulaciones registradas.".into()); }
    Ok(out.join("\n"))
}

#[cfg(test)]
mod tests;
