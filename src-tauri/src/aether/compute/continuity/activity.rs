//! Read-only with respect to the run: the event stream is never used as a
//! status response, restart decision, launch permission, or approval of code.
use super::{bound_target, query, Query, Record, Store, Transport};
use aether_run::{agent::activity::{valid_history, Event}, sha256};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt::Write;

const INVALID: &str = "no se sabe: la actividad no coincide con el intento o el historial anterior; no se sustituyeron los datos locales";
const DATABASE: &str = "no se pudo leer o guardar la actividad local; consulta el estado del mismo encargo";
const TABLE: &str = "CREATE TABLE IF NOT EXISTS compute_agent_history(
    run_id TEXT PRIMARY KEY REFERENCES runs(run_id), body TEXT NOT NULL CHECK(length(body)<=32768),
    seal TEXT NOT NULL
) STRICT;";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct History {
    run: String,
    attempt: u32,
    epoch: u64,
    spec_sha: String,
    after: u64,
    events: Vec<Event>,
    complete: bool,
}

impl History {
    fn parse(value: Value, r: &Record) -> Result<Self, String> {
        let identity = bound_target(r)?;
        let h: Self = serde_json::from_value(value.clone()).map_err(|_| INVALID)?;
        // Optional values must still be present as null. No free-form text
        // or provider logs cross into the local store or the displayed view.
        if h.run != r.id() || h.attempt != 1 || h.epoch != r.plan.run.epoch
            || h.spec_sha != identity.wire_sha || h.after != 0 || !valid_history(&h.events,h.complete)
            || serde_json::to_value(&h).map_err(|_| INVALID)? != value {
            return Err(INVALID.into());
        }
        Ok(h)
    }

    fn read(db: &Connection, r: &Record) -> Result<Option<Self>, String> {
        let exists: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='compute_agent_history')",
            [], |row| row.get(0)).map_err(|_| DATABASE)?;
        if !exists { return Ok(None); }
        let stored: Option<(String,String)> = db.query_row(
            "SELECT body,seal FROM compute_agent_history WHERE run_id=?1",
            [r.id()], |row| Ok((row.get(0)?,row.get(1)?)),
        ).optional().map_err(|_| DATABASE)?;
        let Some((body,seal)) = stored else { return Ok(None); };
        if body.len() > 32768 || sha256(body.as_bytes()) != seal { return Err(INVALID.into()); }
        Self::parse(serde_json::from_str(&body).map_err(|_| INVALID)?,r).map(Some)
    }

    /// Compare inside the transaction, not against a stale pre-network view.
    /// Concurrent observations can extend a prefix, never replace it.
    fn save(&self, store: &mut Store, r: &Record) -> Result<usize,String> {
        let body = serde_json::to_string(self).map_err(|_| INVALID)?;
        if body.len() > 32768 { return Err(INVALID.into()); }
        let tx = store.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|_| DATABASE)?;
        bound_target(r)?.current(&tx,&r.plan.run)?;
        tx.execute_batch(TABLE).map_err(|_| DATABASE)?;
        let previous = Self::read(&tx, r)?;
        let prefix = previous.as_ref().map_or(&[][..], |h| h.events.as_slice());
        if !self.events.starts_with(prefix) { return Err(INVALID.into()); }
        tx.execute(
            "INSERT INTO compute_agent_history(run_id,body,seal) VALUES(?1,?2,?3)
             ON CONFLICT(run_id) DO UPDATE SET body=excluded.body,seal=excluded.seal",
            params![r.id(),body,sha256(body.as_bytes())],
        ).map_err(|_| DATABASE)?;
        tx.commit().map_err(|_| DATABASE)?;
        Ok(prefix.len())
    }

    fn display(&self, agent: &str, skip: usize, refreshed: bool) -> String {
        let source = if refreshed { "consulta explícita al equipo" } else { "historial local · sin conexión" };
        let mut text = format!("{agent} · {} · {source}\nActividad observada; no es un recibo de ejecución.", self.run);
        if !self.complete { text.push_str("\nHistorial incompleto: puede haber transiciones sin registrar."); }
        if skip == self.events.len() {
            text.push_str(if refreshed { "\nSin sucesos nuevos." } else { "\nNo hay sucesos guardados." });
        }
        for e in self.events.iter().skip(skip) {
            let label = match (e.state.as_str(), e.reason.as_deref()) {
                ("accepted",_) => "el nodo aceptó la solicitud",
                ("running",_) => "supervisor en marcha",
                ("stopping",_) => "parada solicitada",
                ("waiting",Some("quota")) => "en espera por cuota · sin reintento ni sustitución",
                ("suspended",Some("quota_checkpoint")) => "intento suspendido por cuota · trabajo parcial, no validado",
                ("ended",Some("quota_stopped_by_user")) => "espera por cuota cerrada por el usuario",
                ("ended",Some("cancelled")) => "cancelación registrada",
                ("ended",Some("agent_failed")) => "fallo del proceso registrado",
                ("ended",Some("permit_elapsed")) => "límite de tiempo del encargo agotado (4 h)",
                ("ended",Some("completed")) => "salida 0 registrada · falta comprobar el resultado",
                _ => "no se sabe",
            };
            let seconds = e.at_ms / 1000;
            let _ = write!(text,"\n#{} · {:02}:{:02}:{:02} UTC · {label}",
                e.seq, (seconds / 3600) % 24, (seconds / 60) % 60, seconds % 60);
        }
        let _ = write!(text,"\nEstado del encargo: /llevar ver {} · historial local: /llevar actividad {}",self.run,self.run);
        text
    }
}

pub(super) fn command(
    db: &mut Store, r: &Record, refresh: bool, now: &dyn Fn() -> u64, request: &Transport<'_>,
) -> Result<String,String> {
    bound_target(r)?;
    if !refresh {
        let cached = History::read(&db.conn,r)?;
        let message = cached.map_or_else(|| "Sin actividad guardada en este PC.".into(), |h| h.display(r.agent_name(),0,false));
        if super::super::loss::closed_by_user(r) { return Ok(message); }
        return Ok(format!("{message}\nConsultar el equipo: /llevar actividad {} actualizar",r.id()));
    }
    // The entire stream is <=32 events. A suffix alone would not reveal a
    // reset log after the node lost its state while the PC was disconnected.
    let value = query(db,r,Query::Events,now,request)?;
    let history = History::parse(value,r)?;
    let skip = history.save(db,r)?;
    Ok(history.display(r.agent_name(),skip,true))
}
