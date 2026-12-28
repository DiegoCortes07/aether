//! Explicit local inspection for uncertain Fake resources and held reservations.

use rusqlite::Connection;

use super::{money, reconcile, sql, stop_fake};

type Rental = (String, String, String, i64, String, i64, i64, i64, Option<String>, Option<String>, i64);

fn report(db: &Connection, now: i64) -> Result<String, String> {
    let rows: Vec<Rental> = {
        let mut statement = db.prepare(
            "SELECT r.token,r.provider,r.state,r.deadline_ms,r.currency,r.max_micro,r.est_micro,r.billed_micro,
                    f.state,f.resource_id,
                    COALESCE((SELECT SUM(x.amount_micro) FROM compute_spend_credit_reservations x
                              WHERE x.token=r.token AND x.released_ms IS NULL),0)
             FROM compute_spend_rentals r
             LEFT JOIN compute_fake_resources f ON f.token=r.token
             WHERE r.state IN ('intended','uncertain')
                OR (f.token IS NOT NULL AND (f.resource_id!='fake-'||f.token OR r.provider!='fake'
                     OR r.offer!=f.offer OR r.deadline_ms!=f.deadline_ms))
                OR (r.state='active' AND (r.deadline_ms<=?1 OR f.state IS NULL OR f.state!='active'))
                OR (r.state='stopped' AND f.state='active')
                OR (r.state='stopped' AND f.state IS NULL AND EXISTS(
                    SELECT 1 FROM compute_spend_credit_reservations x
                    WHERE x.token=r.token AND x.released_ms IS NULL))
             ORDER BY r.created_ms,r.token",
        ).map_err(sql)?;
        let result = statement.query_map([now], |row| Ok((
            row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?,
            row.get(6)?, row.get(7)?, row.get(8)?, row.get(9)?, row.get(10)?,
        ))).map_err(sql)?;
        result.collect::<Result<_, _>>().map_err(sql)?
    };
    let orphaned: Vec<(String, String, String, i64)> = {
        let mut statement = db.prepare(
            "SELECT f.token,f.resource_id,f.state,f.deadline_ms
             FROM compute_fake_resources f LEFT JOIN compute_spend_rentals r ON r.token=f.token
             WHERE r.token IS NULL AND f.state!='stopped' ORDER BY f.token",
        ).map_err(sql)?;
        let result = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))
            .map_err(sql)?;
        result.collect::<Result<_, _>>().map_err(sql)?
    };
    let mut lines = vec!["Revisión local de gasto · solo Fake · sin consultas a proveedores".to_owned()];
    let caps: Vec<(String,String,i64,i64)> = {
        let mut statement = db.prepare(
            "SELECT l.scope,l.currency,l.max_micro,
                    COALESCE(SUM(CASE WHEN r.gone_ms IS NULL THEN max(r.max_micro,r.est_micro,r.billed_micro)
                                      ELSE max(r.est_micro,r.billed_micro) END),0)
             FROM compute_spend_limits l LEFT JOIN compute_spend_rentals r
               ON r.currency=l.currency AND (l.scope='global' OR r.provider=substr(l.scope,10))
             GROUP BY l.scope,l.currency,l.max_micro ORDER BY l.scope,l.currency",
        ).map_err(sql)?;
        let result = statement.query_map([], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?))).map_err(sql)?;
        result.collect::<Result<_, _>>().map_err(sql)?
    };
    for (scope, currency, limit, used) in caps {
        lines.push(format!("Tope bruto {scope}: usado/reservado {} de {}; se aplica antes de créditos.",
            money(used,&currency), money(limit,&currency)));
    }
    if rows.is_empty() && orphaned.is_empty() {
        lines.push("No hay reservas inciertas ni recursos Fake olvidados detectados.".into());
        return Ok(lines.join("\n"));
    }
    for (token, provider, state, deadline, currency, maximum, estimate, billed, fake_state, resource, reserved) in rows {
        let elapsed = if deadline <= now {
            format!("límite vencido hace {} ms", now.saturating_sub(deadline))
        } else {
            format!("límite en {} ms", deadline.saturating_sub(now))
        };
        if !super::fake_binding(db, &token)? {
            lines.push(format!("{token}: la identidad no coincide; no se puede autorizar una parada. Se conserva la reserva de {}.", money(maximum, &currency)));
            continue;
        }
        let state_reason = match (state.as_str(), fake_state.as_deref()) {
            ("uncertain" | "intended", Some("active")) => "create tuvo respuesta incierta; reconciliar solo busca esta identidad",
            ("uncertain" | "intended", _) => "sin identidad Fake activa; no se reintenta y no se libera la reserva",
            ("active", None) => "ledger activo pero Fake no tiene identidad activa; reserva retenida hasta aclararlo",
            ("active", Some("stopped")) => "Fake confirma parada, pero el ledger no la refleja; una parada explícita puede cerrar el registro",
            ("active", Some(_)) if deadline <= now => "el límite venció, pero no detiene Fake por sí solo; se requiere parada explícita",
            ("stopped", Some("active")) => "Fake sigue activo sin correspondencia activa en el ledger; requiere parada explícita",
            ("stopped", None) => "ledger detenido sin recibo Fake; no se puede probar la parada y la cobertura permanece retenida",
            _ => "estado local no conciliado; revisar antes de liberar",
        };
        let next = if state == "stopped" && fake_state.is_none() {
            "sin liberación segura; conservar reserva y revisar la identidad local".to_owned()
        } else if matches!(state.as_str(), "uncertain" | "intended") {
            format!("/gasto reconcile {token} · /gasto stop {token}")
        } else if fake_state.as_deref() == Some("active") {
            format!("/gasto stop {token}")
        } else {
            format!("/gasto reconcile {token} · /gasto stop {token}")
        };
        lines.push(format!(
            "{}/{token}: {state}; Fake={}; {elapsed}; bruto reservado {}; estimado {}; facturado {}; crédito retenido {}. {state_reason}. Revisión manual: {next}.",
            if provider == "fake" { "Fake" } else { "proveedor desconocido" },
            fake_state.as_deref().unwrap_or("sin identidad"), money(maximum, &currency),
            money(estimate, &currency), money(billed, &currency), money(reserved, &currency),
        ));
        if let Some(resource) = resource {
            lines.push(format!("  Identidad Fake local: {resource}; no es una identidad de nube."));
        }
    }
    for (token, resource, state, deadline) in orphaned {
        lines.push(format!(
            "fake/{token}: Fake={state}, fin_ms_UTC={deadline}. Importe y moneda no disponibles: sin fila de alquiler/reserva; no puede conciliarse como factura. Revisión manual: /gasto stop {token}. Identidad local: {resource}.",
        ));
    }
    Ok(lines.join("\n"))
}

/// An explicit read-only inventory plus the existing one-token Fake operations.
pub(super) fn command(db: &mut Connection, words: &[&str], now: i64) -> Result<String, String> {
    match words {
        ["recovery"] => {
            let tx = db.transaction().map_err(sql)?;
            let summary = report(&tx, now)?;
            tx.commit().map_err(sql)?;
            Ok(summary)
        }
        ["recovery", "reconcile", token] => reconcile(db, &["reconcile", token], now),
        ["recovery", "stop", token] => stop_fake(db, &["stop", token], now),
        _ => Err("uso: /gasto recovery | recovery reconcile <id-simulación> | recovery stop <id-simulación>".into()),
    }
}

#[cfg(test)]
mod tests;
