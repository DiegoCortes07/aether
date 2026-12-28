//! A bounded, local-only operator view of durable Codex handoffs.
use super::{continuity, store::{History, Outcome, Phase, Record, Store}};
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

/// The direct `/ausencia informe` view; reads local durable facts only.
pub(super) fn summary(db: &Store, project: Option<&str>, now: u64) -> Result<String, String> {
    let records = db.history(project, History::Agent).map_err(|_| "no se pudo leer el historial local de Compute".to_owned())?;
    let items: Vec<_> = records.iter()
        .map(|record| classify(record, now))
        .collect();
    let mut out = String::from(
        "Ausencia · estado local guardado; no se consultó ningún equipo, no se reintentó ni se modificó ningún encargo.\n",
    );
    let _ = writeln!(out, "Alcance: {} · historial de encargos Codex, no actividad de terminales.",
        if project.is_some() { "proyecto seleccionado" } else { "todos los proyectos locales" });
    out.push_str("Incluye encargos de Codex abiertos sin límite de antigüedad y hasta 50 finalizados recientemente.\n");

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
            let _ = write!(out, "- {id} · {} · {}", item.status, recency(now, item.record.changed_ms));
            if project.is_none() {
                let key = &item.record.plan.run.project;
                if key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()) {
                    let _ = write!(out, " · proyecto {:.12}", key);
                }
            }
            if let Some(action) = item.action {
                let _ = write!(out, " · {action} {id}");
            }
            out.push('\n');
        }
        if rows.len() > MAX_PER_GROUP {
            let _ = writeln!(out, "- {} más; listado limitado a {MAX_PER_GROUP} por grupo.", rows.len() - MAX_PER_GROUP);
        }
    }
    if !any { out.push_str("\nNo hay encargos de Codex en el historial local que requieran atención.\n"); }
    out.push_str("\nPara consultar el equipo selecciona el proyecto y usa /llevar actualizar <id>. Un encargo incierto no se relanza automáticamente.");
    Ok(out)
}

fn classify(record: &Record, now: u64) -> Item<'_> {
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
        Phase::Ended if record.outcome == Some(Outcome::Passed) && continuity::result_target(record).is_ok() => Item {
            record, group: Group::Review, status: "proceso finalizado · comprueba los cambios", action: Some("/llevar resultado"),
        },
        Phase::Ended if record.outcome == Some(Outcome::Passed) => Item {
            record, group: Group::Closed, status: "Codex terminó · resultado no validado para recuperación", action: Some("/llevar ver"),
        },
        Phase::Ended => Item {
            record, group: Group::Closed, status: ended_status(record.outcome), action: Some("/llevar ver"),
        },
    }
}

fn ended_status(outcome: Option<Outcome>) -> &'static str {
    match outcome {
        Some(Outcome::Failed) => "Codex informó fallo · sin reintento automático",
        Some(Outcome::Cancelled) => "encargo cancelado",
        Some(Outcome::Refused) => "rechazado antes de iniciar",
        Some(Outcome::Incomplete) | None => "resultado incompleto · no se infiere éxito",
        Some(Outcome::Passed) => "Codex terminó",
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
