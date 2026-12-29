//! A bounded, local-only operator view. No executor or live terminal interface.
use super::{compile, continuity, notices, spending, upload, store::{History, Outcome, Phase, Record, Store}};
use std::fmt::Write;

#[cfg(test)]
mod tests;

const MAX_PER_GROUP: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Group { Uncertain, Quota, Active, Proposal, Review, Closed }

struct Item<'a> {
    record: &'a Record,
    group: Group,
    status: &'static str,
    action: Option<&'static str>,
}

pub(super) const SCOPED_COSTS: &str =
    "Las obligaciones de máquinas no se asignan a proyectos. Revísalas por separado: /gasto manual lista.";

pub(super) fn overview(db: &Store, project: Option<&str>, now: u64, report: bool, local: &str) -> String {
    let mut sections = vec![format!("Ausencia · último estado guardado en este PC. No se ha consultado ningún equipo.\n{local}")];
    if project.is_some() {
        sections.push(SCOPED_COSTS.into());
    } else {
        match spending::manual_summary(db, now) {
            Ok(Some(line)) => sections.push(line),
            Err(_) => sections.push("Obligaciones manuales: estado desconocido. Revisa /gasto manual lista.".into()),
            Ok(None) => {}
        }
    }
    for (name, result) in [
        ("Compilaciones", compile::absence(db, project, now, report)),
        ("Transferencias", upload::absence(db, project, now)),
        ("Agentes", summary(db, project, now, report)),
    ] {
        sections.push(result.unwrap_or_else(|_| format!("{name}: estado desconocido; no se pudo leer el historial local.")));
    }
    let unread = notices::unread(db, project).map(|n| n.to_string()).unwrap_or_else(|_| "sin datos".to_owned());
    let more = if report { "" } else { " · /ausencia informe" };
    sections.push(format!("Avisos de Compute sin leer: {unread} · /ausencia avisos{more}"));
    sections.join("\n\n")
}

fn summary(db: &Store, project: Option<&str>, now: u64, report: bool) -> Result<String, String> {
    let records = db.history(project, History::Agent).map_err(|_| "no se pudo leer el historial local de Compute".to_owned())?;
    let items: Vec<_> = records.iter()
        .filter(|r| report || (r.phase != Phase::Ended && !(r.phase == Phase::Proposed && r.plan.expires_ms <= now)))
        .map(|record| classify(db, record, now))
        .collect();
    let scope = if project.is_some() { "proyecto seleccionado" } else { "todos los proyectos locales" };
    let mut out = format!("Agentes · {scope} · no se consultó ningún equipo ni se reintentó ningún encargo.\n");
    if report {
        out.push_str("Incluye todos los encargos abiertos y hasta 50 finalizados recientemente.\n");
    }

    let mut any = false;
    for (group, heading) in [
        (Group::Uncertain, "Estado incierto · no relanzar"),
        (Group::Quota, "En espera por cuota · sin reintento"),
        (Group::Active, "En curso según la última consulta"),
        (Group::Proposal, "Propuestas locales · todavía no enviadas"),
        (Group::Review, "Procesos finalizados · cambios por revisar"),
        (Group::Closed, "Otros encargos finalizados"),
    ] {
        let rows: Vec<_> = items.iter().filter(|item| item.group == group).collect();
        if rows.is_empty() { continue; }
        any = true;
        let _ = writeln!(out, "\n{heading} ({}):", rows.len());
        for item in rows.iter().take(MAX_PER_GROUP) {
            let id = item.record.id();
            let id = if report { id } else { id.get(..12).unwrap_or(id) };
            let _ = write!(out, "- {id} · {} · {} · {}", item.record.agent_name(), item.status, recency(now, item.record.changed_ms));
            if project.is_none() {
                let key = &item.record.plan.run.project;
                if key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()) {
                    let _ = write!(out, " · proyecto {:.12}", key);
                }
            }
            if let Some(action) = item.action.filter(|_| report) {
                let _ = write!(out, " · {action} {id}");
            }
            out.push('\n');
        }
        if rows.len() > MAX_PER_GROUP {
            let _ = writeln!(out, "- {} más; listado limitado a {MAX_PER_GROUP} por grupo.", rows.len() - MAX_PER_GROUP);
        }
    }
    if !any {
        out.push_str(if report { "Sin encargos de agentes en esta vista." } else { "Sin encargos abiertos ni propuestas vigentes." });
    } else {
        out.push_str("/llevar ver <id> abre la ficha local. /llevar actualizar <id> consulta el equipo autorizado. Sin reintentos ni reemplazos automáticos.");
    }
    Ok(out)
}

fn classify<'a>(db: &Store, record: &'a Record, now: u64) -> Item<'a> {
    match record.phase {
        Phase::Proposed if record.plan.expires_ms <= now => Item {
            record, group: Group::Proposal, status: "propuesta vencida · no se envió", action: None,
        },
        Phase::Proposed => Item {
            record, group: Group::Proposal, status: "propuesta local · no enviada", action: Some("/llevar ver"),
        },
        Phase::Offered | Phase::Uncertain => Item {
            record, group: Group::Uncertain, status: "respuesta incierta · consulta este mismo id", action: Some("/llevar actualizar"),
        },
        Phase::Active if !record.stop_requested && quota_hold(record) => Item {
            record, group: Group::Quota, status: "pausa confirmada · no hay reintento automático", action: Some("/llevar actualizar"),
        },
        Phase::Active if record.stop_requested => Item {
            record, group: Group::Uncertain, status: "parada solicitada · falta respuesta", action: Some("/llevar actualizar"),
        },
        Phase::Active if record.receipt.as_ref().is_some_and(|r| r["state"] == "waiting") => Item {
            record, group: Group::Uncertain, status: "estado de espera sin confirmar", action: Some("/llevar actualizar"),
        },
        Phase::Active if now >= record.plan.run.permit.deadline_ms => Item {
            record, group: Group::Uncertain, status: "plazo local vencido · final desconocido", action: Some("/llevar actualizar"),
        },
        Phase::Active => Item {
            record, group: Group::Active, status: "aceptado por el equipo · sin resultado final", action: Some("/llevar actualizar"),
        },
        Phase::Ended if continuity::suspension::target(db,record).is_ok() => Item {
            record, group: Group::Review, status: "suspendido por cuota · trabajo parcial sin validar", action: Some("/llevar parcial"),
        },
        Phase::Ended if record.outcome == Some(Outcome::Passed) && continuity::result_target(record).is_ok() => Item {
            record, group: Group::Review, status: "proceso finalizado · comprueba los cambios", action: Some("/llevar resultado"),
        },
        Phase::Ended if record.outcome == Some(Outcome::Passed) => Item {
            record, group: Group::Closed, status: "el agente terminó · resultado no validado para recuperación", action: Some("/llevar ver"),
        },
        Phase::Ended => Item {
            record, group: Group::Closed, status: ended_status(record.outcome), action: Some("/llevar ver"),
        },
    }
}

fn ended_status(outcome: Option<Outcome>) -> &'static str {
    match outcome {
        Some(Outcome::Failed) => "el agente informó fallo · sin reintento automático",
        Some(Outcome::Cancelled) => "encargo cancelado",
        Some(Outcome::Refused) => "rechazado antes de iniciar",
        Some(Outcome::Incomplete) | None => "resultado incompleto · no se infiere éxito",
        Some(Outcome::Passed) => "el agente terminó",
    }
}

fn quota_hold(record: &Record) -> bool {
    if record.phase != Phase::Active || record.outcome.is_some() || record.handle.as_deref() != Some(record.id()) {
        return false;
    }
    let Some(expected_sha) = record.plan.route["target"]["wire_sha"].as_str() else { return false };
    let Some(receipt) = record.receipt.as_ref().and_then(serde_json::Value::as_object) else { return false };
    receipt.len() == 5
        && receipt.get("state").and_then(serde_json::Value::as_str) == Some("waiting")
        && receipt.get("reason").and_then(serde_json::Value::as_str) == Some("quota")
        && receipt.get("exit_code").and_then(serde_json::Value::as_i64).is_some_and(|code| (1..=255).contains(&code))
        && receipt.get("attempt").and_then(serde_json::Value::as_u64) == Some(1)
        && receipt.get("spec_sha").and_then(serde_json::Value::as_str) == Some(expected_sha)
}

fn recency(now: u64, changed: u64) -> String {
    if changed > now { "marca de hora local posterior al reloj".into() }
    else { format!("hace {} min (hora local)", now.saturating_sub(changed) / 60_000) }
}
