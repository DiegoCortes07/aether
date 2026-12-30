//! Read-only, bounded view of saved off-PC build acceptance and evidence state.

#[cfg(test)]
mod tests;

use super::super::{github, node, store::{History, Outcome, Phase, Record, Store}};
use std::fmt::Write;

const PER_GROUP: usize = 3;
const MAX_GROUPS: usize = 5;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Group { Approval, Pending, Accepted, Receipts, Ended }

struct Entry {
    id: String,
    platform: &'static str,
    status: String,
}

/// Read only the locally saved Compute history. This does not contact an executor
/// or provider and never equates an accepted dispatch with live activity or success.
pub(in crate::aether::compute) fn absence(db: &Store, project: Option<&str>, now: u64, report: bool) -> Result<String, String> {
    let mut groups: [Vec<Entry>; MAX_GROUPS] = std::array::from_fn(|_| Vec::new());
    let mut counts = [0usize; MAX_GROUPS];
    for record in db.history(project, History::Build)? {
        if !report && record.phase == Phase::Ended { continue; }
        let platform = if record.plan.run.destination == github::DESTINATION && github::source(&record).is_ok() {
            "GitHub Actions"
        } else if node::target(&record).is_ok() {
            "Linux"
        } else { "destino sin validar" };
        let (group, status) = if platform == "destino sin validar" {
            (Group::Pending, "estado desconocido; revisa el registro local antes de actuar".into())
        } else {
            let Some(classification) = classify(&record, now, report) else { continue };
            classification
        };
        let index = index(group);
        counts[index] = counts[index].saturating_add(1);
        if groups[index].len() < PER_GROUP {
            let status = if project.is_none() {
                format!("proyecto {} · {status}", safe_project(&record.plan.run.project))
            } else { status };
            groups[index].push(Entry {
                id: safe_id(record.id()),
                platform,
                status,
            });
        }
    }

    let total = counts.iter().sum::<usize>();
    let scope = if project.is_some() { "proyecto seleccionado" } else { "todos los proyectos" };
    let mut out = format!("Compilaciones · {scope} · {total} en esta vista. Estado local: no se ha consultado el destino.");
    for (group, title) in [
        (Group::Pending, "Respuestas pendientes"),
        (Group::Receipts, "Recibos por recuperar o revisar"),
        (Group::Accepted, "Última aceptación externa"),
        (Group::Approval, "Confirmación pendiente o propuesta vencida"),
        (Group::Ended, "Ejecuciones finalizadas recientes"),
    ] {
        let i = index(group);
        if counts[i] == 0 { continue; }
        let _ = write!(out, "\n{title} ({})", counts[i]);
        for entry in &groups[i] {
            let _ = write!(out, "\n- {} · {} · /compilar ver {}", entry.platform, entry.status, entry.id);
        }
        if counts[i] > PER_GROUP { let _ = write!(out, "\n… {} más; usa /compilar lista para navegar el historial del proyecto", counts[i] - PER_GROUP); }
    }
    if total == 0 {
        out.push_str("\nSin compilaciones pendientes en el registro local.");
    } else if counts[index(Group::Receipts)] != 0 {
        out.push_str("\nRevisa la ficha antes de usar /compilar recoger con su huella.");
    }
    if report { out.push_str("\n/compilar ver <id> abre la ficha local; solo sus acciones explícitas consultan o recogen datos."); }
    Ok(out)
}

fn classify(record: &Record, now: u64, report: bool) -> Option<(Group, String)> {
    if record.phase == Phase::Proposed {
        let status = if record.plan.expires_ms <= now {
            "propuesta vencida; no se envió"
        } else { "confirmación pendiente; aún no se envió fuera de este PC" };
        return Some((Group::Approval, status.into()));
    }
    if record.phase == Phase::Ended {
        if !report { return None; }
        let outcome = match record.outcome {
            Some(Outcome::Passed) => "veredicto guardado: correcto",
            Some(Outcome::Failed) if super::node::permit_timeout(record) => "veredicto guardado: venció el plazo del permiso",
            Some(Outcome::Failed) if super::node::idle_timeout(record) => "veredicto guardado: detenida por inactividad",
            Some(Outcome::Failed) => "veredicto guardado: falló",
            Some(Outcome::Incomplete) if super::super::loss::closed_by_user(record) => "cierre local sin resultado; no es prueba de parada",
            Some(Outcome::Incomplete) => "veredicto guardado: incompleto",
            Some(Outcome::Refused) => "veredicto guardado: rechazado",
            Some(Outcome::Cancelled) => "veredicto guardado: cancelado",
            None => "cerró sin veredicto guardado",
        };
        return Some((Group::Ended, outcome.into()));
    }
    if record.stop_requested {
        return Some((Group::Pending, "parada solicitada; falta observar el acuse o resultado, no se reenvía".into()));
    }
    if matches!(record.phase, Phase::Offered | Phase::Uncertain) {
        return Some((Group::Pending, "envío sin acuse concluyente; no lo repitas".into()));
    }
    if record.plan.run.destination != github::DESTINATION {
        if now >= record.plan.run.permit.deadline_ms {
            return Some((Group::Pending, "plazo vencido; falta confirmar si terminó".into()));
        }
        if let Some(queued) = node::queue_label(record) {
            return Some((Group::Accepted, format!("último estado observado: {queued}")));
        }
        return Some((Group::Accepted, "aceptación guardada; estado actual del equipo desconocido".into()));
    }
    match github::Report::read(record) {
        Err(_) => Some((Group::Receipts, "el recibo guardado no se pudo validar; no hay veredicto inferido".into())),
        Ok(None) => Some((Group::Accepted, "aceptación guardada; último estado de Actions no disponible".into())),
        Ok(Some(remote)) if !remote.state.complete() => Some((Group::Accepted, format!(
            "última observación de Actions: {}; no acredita el estado actual", remote_state(remote.state)
        ))),
        Ok(Some(remote)) => {
            let missing = remote.parts.iter().filter(|part| part.evidence.is_none()).count();
            if missing > 0 {
                let expired = remote.parts.iter().filter(|part| part.evidence.is_none() && part.artifact.as_ref().is_some_and(|a| a.expired)).count();
                let status = if expired > 0 {
                    format!("Actions terminó; recibos pendientes: {missing}, artefactos vencidos: {expired}. No se presume éxito")
                } else {
                    format!("Actions terminó; recibos de plataforma pendientes: {missing}")
                };
                Some((Group::Receipts, status))
            } else {
                Some((Group::Receipts, "recibos de ambas plataformas guardados localmente; revisa la ficha para leer el veredicto registrado".into()))
            }
        }
    }
}

fn remote_state(state: github::Remote) -> &'static str {
    match state {
        github::Remote::Queued => "en cola",
        github::Remote::Running => "en curso",
        github::Remote::Success => "completado, recibos aún por revisar",
        github::Remote::Cancelled => "cancelado",
        github::Remote::Failure => "falló",
    }
}

fn index(group: Group) -> usize {
    match group { Group::Approval => 0, Group::Pending => 1, Group::Accepted => 2, Group::Receipts => 3, Group::Ended => 4 }
}

fn safe_id(id: &str) -> String {
    if id.len() >= 12 && id.bytes().all(|b| b.is_ascii_hexdigit()) { id[..12].to_ascii_lowercase() }
    else { "identificador no disponible".into() }
}

fn safe_project(project: &str) -> String {
    if project.len() >= 8 && project.bytes().all(|b| b.is_ascii_hexdigit()) { project[..8].to_ascii_lowercase() }
    else { "desconocido".into() }
}
