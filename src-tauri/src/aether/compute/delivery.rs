//! Read-only handoff evidence for an externally validated Compute candidate.
use super::{
    evidence::{compatible_glibc, CheckStatus, ValidatedEvidence},
    github::{self, Report, Remote},
    source::Checkout,
    store::{Outcome, Phase, Store},
};
use std::fmt::Write;

#[cfg(test)]
mod tests;

const EVIDENCE: &str = "no hay evidencia local completa para entregar este candidato";
const CHANGED: &str = "el candidato local ya no coincide con la ejecución guardada";

/// Render a copyable, read-only handoff for one saved GitHub attempt.
/// This reports evidence only; it does not authorize integration or contact GitHub.
pub(super) fn summary(
    db: &Store,
    repo: &Checkout<'_>,
    project: &str,
    id: &str,
) -> Result<String, String> {
    let record = db.lookup(project, id)?;
    let run = &record.plan.run;
    if run.project != project || run.destination != github::DESTINATION {
        return Err(CHANGED.into());
    }
    let head = repo.select(None)?;
    if head != run.source_sha { return Err(CHANGED.into()); }
    let current = repo.github(&head)?;
    let saved = github::source(&record)?;
    let workflow_digest = github::control_digest();
    if current.slug != saved.slug || current.default != saved.default || current.control != saved.control
        || record.plan.route.get("workflow_v1").and_then(serde_json::Value::as_str) != Some(workflow_digest.as_str())
        || run.recipe.name != "full"
    {
        return Err(CHANGED.into());
    }

    let Some(handle) = record.handle.as_deref().filter(|s| positive_decimal(s)) else {
        return Err("falta una referencia de ejecución de GitHub guardada".into());
    };
    let Some(report) = Report::read(&record)? else {
        return Err("falta el recibo local; no se vuelve a consultar GitHub desde el handoff".into());
    };
    if record.phase != Phase::Ended || record.outcome != Some(Outcome::Passed)
        || report.conclusion() != Some(Outcome::Passed)
    {
        let hint = if record.phase == Phase::Ended {
            "El cierre es definitivo; una copia posterior no cambia el veredicto."
        } else {
            "Consulta los trabajos y recoge los recibos antes de cerrar."
        };
        return Err(format!("la ejecución no tiene un resultado terminal completo y aprobado en ambas plataformas. {hint} /compilar ver {}", record.id()));
    }
    if report.parts[0].artifact.as_ref().zip(report.parts[1].artifact.as_ref())
        .is_some_and(|(a, b)| a.id == b.id)
    { return Err(EVIDENCE.into()); }

    let account = github::saved_actor(record.account.as_deref().ok_or(EVIDENCE)?)?;
    let mut out = String::new();
    let _ = writeln!(out, "Entrega de evidencia · no autoriza integrar");
    let _ = writeln!(out, "Proyecto: {project}");
    let _ = writeln!(out, "GitHub: https://github.com/{}/actions/runs/{handle}", saved.slug);
    let _ = writeln!(out, "HEAD limpio: {head}");
    let _ = writeln!(out, "Origin normalizado: github.com/{}", current.slug);
    let _ = writeln!(out, "Control protegido actual: {} · huella local del controlador: {}", current.control, workflow_digest);
    let _ = writeln!(out, "Actor confirmado al lanzar: {} · resguardo declarado: {}", account.0, account.1);
    let _ = writeln!(out, "Plan guardado: {} · commit {} · rama origin/{} · SHA-256 {} · autorización inicial hasta {} ms",
        run.recipe.name, run.source_sha, saved.branch, record.digest, record.plan.expires_ms);
    let _ = writeln!(out, "Intento 1 · Compute run {} · proveedor {} · estado {:?} · preparación {:?} · resultado {:?}",
        record.id(), handle, report.state, report.prepare, record.outcome);

    for part in &report.parts {
        let evidence = part.evidence.as_ref().ok_or(EVIDENCE)?;
        let artifact = part.artifact.as_ref().ok_or(EVIDENCE)?;
        if artifact.id == 0 || artifact.expired || artifact.bytes == 0 || !artifact_digest(&artifact.digest)
            || !part.job.is_some_and(Remote::complete) || !complete_evidence(evidence, part.platform)
            || evidence.run != record.id() || evidence.commit != head
        {
            return Err(format!("{}: artefacto, trabajo o recibo incompleto, vencido o desajustado",
                part.platform.id()));
        }
        let _ = writeln!(out, "\n{} · trabajo aprobado · artefacto {} · {} bytes · {}", part.platform.id(),
            artifact.id, artifact.bytes, artifact.digest);
        let _ = writeln!(out, "Recibo validado: run {} · intento {} · commit {}", evidence.run, evidence.attempt, evidence.commit);
        let _ = writeln!(out, "Pruebas: {:?} · release: {:?} · dependencias: {:?}", evidence.suite, evidence.build, evidence.dependencies);
        if part.platform == super::evidence::Platform::LinuxX64 {
            let maximum = compatible_glibc(&evidence.versions).ok_or(EVIDENCE)?;
            let _ = writeln!(out, "glibc máxima observada: {maximum} (límite 2.35)");
        }
        for file in &evidence.outputs {
            let smoke = "smoke ejecutado y aprobado";
            let _ = writeln!(out, "{} · {} bytes · SHA-256 {} · {}", file.name, file.bytes, file.sha256, smoke);
        }
        if let Some(ms) = super::compile::analysis::elapsed(evidence) {
            let _ = writeln!(out, "Duración observada: {} s", ms.div_ceil(1000));
        }
    }
    out.push_str("\nEvidencia de candidato externo; la decisión de integración sigue pendiente y pertenece al operador.\n");
    Ok(out)
}

fn complete_evidence(e: &ValidatedEvidence, platform: super::evidence::Platform) -> bool {
    e.platform == platform && e.attempt == "1" && e.suite == CheckStatus::Passed && e.build == CheckStatus::Passed
        && e.dependencies == CheckStatus::Passed && e.failures.is_empty() && e.failed_tests_complete
        && e.failed_tests.as_ref().is_some_and(Vec::is_empty) && e.all_outputs_present && e.missing_outputs.is_empty()
        && e.outputs.len() == 5 && platform.output_names().all(|name| e.outputs.iter().any(|f| f.name == name))
        && e.outputs.iter().all(|f| f.smoke == CheckStatus::Passed
            && f.tested_on == Some(platform) && f.bytes > 0 && hex_digest(&f.sha256)
            && !f.name.is_empty() && !f.name.chars().any(|c| c == '/' || c == '\\' || c.is_control()))
}

fn positive_decimal(value: &str) -> bool {
    value.parse::<u64>().ok().is_some_and(|n| n > 0 && n.to_string() == value)
}

fn artifact_digest(value: &str) -> bool {
    value.strip_prefix("sha256:").is_some_and(hex_digest)
}

fn hex_digest(hex: &str) -> bool {
    hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
