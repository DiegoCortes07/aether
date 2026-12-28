use super::*;
use std::fmt::Write;

#[cfg(test)]
mod tests;

const SHOWN: usize = 5;

struct Entry {
    id: String,
    project: String,
    urgency: u8,
    text: String,
    changed_ms: u64,
}

/// Read-only local visibility for source-pack transfers. No host or remote state
/// is inferred from silence, and an accepted pack is never presented as a job.
pub(super) fn report(db: &Store, project: Option<&str>, now: u64) -> Result<String, String> {
    let global = project.is_none();
    let mut entries = Vec::new();
    let mut proposals = 0usize;
    let mut expired_proposals = 0usize;
    let mut unresolved = 0usize;
    let mut unknown_acks = 0usize;
    let mut received = 0usize;
    let mut incomplete_closed = 0usize;
    let mut invalid = Vec::new();

    for record in db.history(project, super::super::store::History::Transfer)? {
        if record.plan.run.recipe.name != RECIPE { continue; }
        let saved = match route(&record) {
            Ok(saved) => saved,
            Err(_) => {
                invalid.push((record.id().to_owned(), record.plan.run.project.clone()));
                continue;
            }
        };
        let manifest = &saved.manifest;
        let id = record.id().to_owned();
        let mut add = |urgency, text: String| entries.push(Entry {
            id: id.clone(), project: manifest.project.clone(), urgency, text, changed_ms: record.changed_ms,
        });

        match record.phase {
            Phase::Proposed if record.plan.expires_ms <= now => {
                expired_proposals += 1;
                add(4, format!("propuesta vencida · sin bytes enviados · el plazo pasó hace {} s", (now-record.plan.expires_ms)/1000));
            }
            Phase::Proposed => {
                proposals += 1;
                add(3, format!("propuesta sin enviar · 0 de {} bytes · vence en {} s", manifest.bytes, (record.plan.expires_ms-now).div_ceil(1000)));
            }
            Phase::Offered | Phase::Uncertain => {
                unresolved += 1;
                unknown_acks += 1;
                let progress = acknowledged_bytes(&record, manifest);
                let detail = progress.map_or_else(
                    || format!("acuse no concluyente · avance desconocido de {} bytes", manifest.bytes),
                    |bytes| format!("último acuse local validado {} de {} bytes · el resto no está confirmado; no es una lectura remota actual", bytes, manifest.bytes),
                );
                let deadline = if manifest.expires_ms <= now { "plazo vencido" } else { "plazo vigente" };
                let state = if record.stop_requested {
                    "parada solicitada; cierre remoto no confirmado"
                } else if record.phase == Phase::Offered {
                    "oferta local en curso o sin acuse"
                } else {
                    "estado remoto no confirmado"
                };
                add(0, format!("{state} · {detail} · {deadline}"));
            }
            Phase::Active => {
                unresolved += 1;
                let detail = acknowledged_bytes(&record, manifest).map_or_else(
                    || format!("acuse de progreso desconocido · paquete de {} bytes", manifest.bytes),
                    |bytes| format!("último acuse local validado {} de {} bytes · el resto no está confirmado; no es una lectura remota actual", bytes, manifest.bytes),
                );
                let deadline = if manifest.expires_ms <= now { "plazo vencido" } else { "plazo vigente" };
                let state = if record.stop_requested { "parada solicitada; cierre no confirmado" } else { "transferencia parcial" };
                add(1, format!("{state} · {detail} · {deadline}"));
            }
            Phase::Ended => match record.outcome {
                Some(Outcome::Passed) => received += 1,
                Some(Outcome::Incomplete) => {
                    incomplete_closed += 1;
                    let detail = acknowledged_bytes(&record, manifest).map_or_else(
                        || format!("sin avance confirmado; el total era {} bytes", manifest.bytes),
                        |bytes| format!("último acuse local validado: {} de {} bytes; no es una lectura remota actual", bytes, manifest.bytes),
                    );
                    add(2, format!("seguimiento cerrado aquí · posible copia parcial · {detail}"));
                }
                _ => {}
            },
        }
    }

    entries.sort_by(|a, b| a.urgency.cmp(&b.urgency)
        .then_with(|| a.changed_ms.cmp(&b.changed_ms))
        .then_with(|| a.id.cmp(&b.id)));

    let mut out = if global {
        String::from("Transferencias desde este PC · vista global\n")
    } else {
        String::from("Transferencias desde este PC · proyecto seleccionado\n")
    };
    if entries.is_empty() && invalid.is_empty() {
        out.push_str("No hay transferencias locales pendientes.");
        if received != 0 {
            let _ = write!(out, " Paquetes recibidos en el historial reciente: {received}. Recibir no inicia un trabajo.");
        }
    } else {
        let _ = write!(out,
            "Pendientes conocidos: {} · sin acuse concluyente: {unknown_acks} · propuestas vigentes: {proposals} · vencidas: {expired_proposals} · cierres incompletos recientes: {incomplete_closed}.",
            unresolved + proposals);
        out.push_str("\nRecuerda: apagar el PC detiene el envío local y puede quedar una copia parcial. Para continuar, reanudar requiere una confirmación explícita.");
        for entry in entries.iter().take(SHOWN) {
            let _ = write!(out, "\n{} · {}", detail_command(&entry.id), entry.text);
            if global { let _ = write!(out, " · proyecto {}", entry.project.get(..12).unwrap_or("no disponible")); }
        }
        if entries.len() > SHOWN { let _ = write!(out, "\n{} elementos adicionales; usa /equipos enviar lista en su proyecto.", entries.len()-SHOWN); }
        if !invalid.is_empty() {
            let _ = write!(out, "\n{} registro(s) de transferencia no se pudieron validar; su estado es desconocido, no se asume que estén cerrados.", invalid.len());
            for (id, project) in invalid.iter().take(3) {
                let _ = write!(out, "\n/equipos enviar ver {:.12}", id);
                if global { let _ = write!(out, " · proyecto {}", project.get(..12).unwrap_or("no disponible")); }
            }
        }
    }
    Ok(out)
}

fn detail_command(id: &str) -> String { format!("/equipos enviar ver {:.12}", id) }

fn acknowledged_bytes(record: &Record, manifest: &Manifest) -> Option<u64> {
    let receipt = record.receipt.as_ref()?;
    let next = receipt.get("next_offset")?.as_u64()?;
    (next <= manifest.bytes
        && receipt.get("sha256").and_then(Value::as_str) == Some(manifest.sha256.as_str())
        && receipt.get("commit").and_then(Value::as_str) == Some(manifest.commit.as_str()))
        .then_some(next)
}
