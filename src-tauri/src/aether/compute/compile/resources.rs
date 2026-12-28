//! Project-scoped view of saved receipts, not a probe or a prediction.
use super::{github, node, Record, Store};
use super::super::evidence::{Usage, ValidatedEvidence};
use std::fmt::Write;

pub(in crate::aether::compute) fn summary(db: &Store, r: &Record) -> Result<String, String> {
    let run = &r.plan.run;
    let mut out = format!("Mediciones guardadas · {} · {}", r.id(), run.source_sha);
    if run.destination != github::DESTINATION {
        node::target(r)?;
        out.push_str("\nLinux · sin muestreo de RAM ni disco en el nodo.");
        match r.receipt.as_ref().and_then(|v| v["active_secs"].as_u64())
            .filter(|s| *s > 0 && *s <= run.permit.limits.time_secs) {
            Some(s) => { let _ = write!(out, "\nTiempo registrado en el nodo: {s} s."); }
            None => out.push_str("\nSin duración registrada."),
        }
        return Ok(out);
    }
    let Some(report) = github::Report::read(r)? else {
        return Ok(format!("{out}\nTodavía no hay recibos locales de Actions."));
    };
    out.push_str("\nMáquina completa, incluido el sistema operativo. Máximo observado, no pico del proceso. No decide la aprobación ni el tamaño de una VM.");
    for part in &report.parts {
        let _ = write!(out, "\n\n{}", part.platform.id());
        if let Some(e) = &part.evidence {
            steps(&mut out, e);
        } else {
            match github::copies::latest(db, r, part) {
                Ok(Some(e)) => {
                    out.push_str(" · copia recuperada después del cierre, fuera del veredicto");
                    steps(&mut out, &e);
                }
                Ok(None) => out.push_str(" · sin recibo local"),
                Err(_) => out.push_str(" · no se pudo comprobar la copia posterior al cierre"),
            }
        }
    }
    Ok(out)
}

fn steps(out: &mut String, e: &ValidatedEvidence) {
    for (step, label) in [
        ("dependencies", "Dependencias"),
        ("full_suite", "Pruebas"),
        ("release_build", "Release"),
    ] {
        let _ = write!(out, "\n{label}");
        match e.step_times_ms[step].as_u64() {
            Some(ms) => { let _ = write!(out, " · {ms} ms"); }
            None => out.push_str(" · sin duración"),
        }
        if let Some(s) = e.resource_samples.get(step) {
            let _ = write!(out, " · {} muestras (intervalo objetivo: 2 s)", s.count);
            usage(out, "RAM", s.memory.as_ref());
            usage(out, "Disco", s.volume.as_ref());
        } else {
            out.push_str(" · sin muestreo");
        }
    }
}

fn usage(out: &mut String, label: &str, measure: Option<&Usage>) {
    let _ = write!(out, "\n  {label}: ");
    if let Some(v) = measure {
        let _ = write!(out, "{}/{} MiB ocupados · libres: {} al inicio, {} mínimo",
            v.total_mib - v.low_free_mib, v.total_mib, v.start_free_mib, v.low_free_mib);
    } else {
        out.push_str("sin muestra");
    }
}
