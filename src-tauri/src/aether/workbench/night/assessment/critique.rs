//! Vincula hallazgos a una pista y candidato sin aceptar identificadores del crítico.
use super::*;

pub(super) fn prompt(role: &str) -> String {
    let visual = if role == "critic_visual" {
        r#"Inspecciona capturas reales antes/después; no infieras la UI del código. Añade al objeto la clave «visual» con este valor, identificando artefactos y escenario reales; false exige blocker visual. Para un hallazgo visual usa como citation el identificador after.
{"before":"antes.png","after":"después.png","scenario":"pantalla y viewport","contrast":true,"hierarchy":true,"unclipped":true,"empty":true,"error":true,"scroll":true}"#
    } else {
        ""
    };
    format!(
        "{}\n{visual}",
        r#"Solo lectura. Contrasta independientemente el texto original literal del encargo (no solo el resumen), contrato, diff y pruebas del SHA. En original copia literalmente el título de la pista. verdict: faithful, shell (cascarón), simulation o divergent. Aporta una prueba por cada C1..Cn con archivo:línea real relativo desde 1. Usa findings: [] si no hay defectos; cada criterio fallido exige blocker. kind: technical, fidelity o visual; severity: blocker o warning. Opcionalmente declara "pending_verifications", "pending_items", "design_improvements" y "goal_state" ("met"|"implemented_pending_verification"|"incomplete") si falta una verificación final o detectas pendientes o mejoras de diseño. Devuelve un único objeto JSON sin Markdown:
{"proof":[{"criterion":"C1","citation":"ruta:1","evidence":"comportamiento observado","passed":true}],"fidelity":{"original":"título literal","verdict":"faithful","citation":"ruta:1","evidence":"contraste con la petición original"},"findings":[{"criterion":"C1","kind":"technical","severity":"warning","citation":"ruta:1","evidence":"defecto reproducible","suggestion":"corrección concreta"}],"pending_verifications":["qué falta comprobar"],"pending_items":["qué quedó pendiente"],"design_improvements":["mejora de diseño detectada"],"goal_state":"met|implemented_pending_verification|incomplete"}"#
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Review {
    proof: Vec<Proof>,
    fidelity: Fidelity,
    visual: Option<Visual>,
    findings: Vec<Issue>,
    #[serde(default)]
    pending_verifications: Vec<String>,
    #[serde(default)]
    pending_items: Vec<String>,
    #[serde(default)]
    design_improvements: Vec<String>,
    #[serde(default)]
    goal_state: Option<GoalState>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Proof {
    criterion: String,
    citation: String,
    evidence: String,
    passed: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fidelity {
    original: String,
    verdict: String,
    citation: String,
    evidence: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Visual {
    before: String,
    after: String,
    scenario: String,
    contrast: bool,
    hierarchy: bool,
    unclipped: bool,
    empty: bool,
    error: bool,
    scroll: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Issue {
    criterion: String,
    kind: String,
    severity: String,
    citation: String,
    evidence: String,
    suggestion: String,
}

pub(crate) struct ReviewReport {
    pub findings: Vec<Finding>,
    pub pending_verifications: Vec<String>,
    pub pending_items: Vec<String>,
    pub design_improvements: Vec<String>,
    pub goal_state: Option<GoalState>,
}

pub(crate) fn review(
    t: &Track,
    candidate: &str,
    root: &Path,
    reply: &str,
) -> Result<Vec<Finding>, String> {
    review_detailed(t, candidate, root, reply).map(|r| r.findings)
}

pub(crate) fn review_detailed(
    t: &Track,
    candidate: &str,
    root: &Path,
    reply: &str,
) -> Result<ReviewReport, String> {
    let Review {
        proof,
        fidelity,
        visual,
        mut findings,
        pending_verifications,
        pending_items,
        design_improvements,
        goal_state,
    } = parse(reply)?;
    if !opt_list(&pending_verifications)
        || !opt_list(&pending_items)
        || !opt_list(&design_improvements)
    {
        return Err("Pendientes o mejoras de diseño vacíos o excesivos.".into());
    }
    let mut seen = HashSet::new();
    if !text(candidate)
        || proof.is_empty()
        || proof.len() != t.criteria.len()
        || proof.iter().any(|p| {
            !criterion(t, &p.criterion)
                || !seen.insert(&p.criterion)
                || !text(&p.evidence)
                || !citation(root, &p.citation)
        })
    {
        return Err("Se requiere una prueba con cita real por cada criterio del candidato.".into());
    }
    if fidelity.original != t.title
        || !text(&fidelity.original)
        || !text(&fidelity.evidence)
        || !citation(root, &fidelity.citation)
    {
        return Err("Falta contrastar la pista original con evidencia real.".into());
    }
    match fidelity.verdict.as_str() {
        "faithful" => {}
        "shell" | "simulation" | "divergent" => {
            findings.push(Issue {
                criterion: "C1".into(),
                kind: "fidelity".into(),
                severity: "blocker".into(),
                citation: fidelity.citation,
                evidence: format!("{}: {}", fidelity.verdict, fidelity.evidence),
                suggestion:
                    "Implementa la petición original sin simulaciones y demuestra el flujo real."
                        .into(),
            })
        }
        _ => return Err("Dictamen de fidelidad desconocido.".into()),
    }
    if proof.iter().any(|p| {
        !p.passed
            && !findings
                .iter()
                .any(|f| f.criterion == p.criterion && f.severity == "blocker")
    }) {
        return Err("Cada criterio incumplido requiere un hallazgo bloqueante.".into());
    }
    if let Some(v) = &visual {
        if !text(&v.before)
            || !text(&v.after)
            || v.before.trim() == v.after.trim()
            || !text(&v.scenario)
        {
            return Err("Faltan capturas distintas y escenario visual.".into());
        }
        if !(v.contrast && v.hierarchy && v.unclipped && v.empty && v.error && v.scroll)
            && !findings
                .iter()
                .any(|f| f.kind == "visual" && f.severity == "blocker")
        {
            return Err("Documenta el fallo visual como bloqueante.".into());
        }
    } else if t.category == "visual"
        && !pending_verifications
            .iter()
            .any(|s| s.to_lowercase().contains("visual"))
    {
        return Err("Verificación visual pendiente: falta la rúbrica.".into());
    }
    let mut result = vec![];
    let mut ids = HashSet::new();
    for f in findings {
        let location = match f.kind.as_str() {
            "visual" => visual
                .as_ref()
                .filter(|v| v.after == f.citation)
                .map(|v| format!("{} / {}", v.after, v.scenario)),
            "fidelity" | "technical" if citation(root, &f.citation) => Some(f.citation),
            _ => None,
        }
        .ok_or("Hallazgo sin ubicación comprobable.")?;
        if !criterion(t, &f.criterion)
            || !text(&f.evidence)
            || !text(&f.suggestion)
            || !matches!(f.severity.as_str(), "warning" | "blocker")
        {
            return Err("Hallazgo sin criterio, gravedad, evidencia o corrección válida.".into());
        }
        let evidence = format!("{location} · {}", f.evidence);
        let id = digest(
            json!([t.id, candidate, f.criterion, f.kind, evidence])
                .to_string()
                .as_bytes(),
        );
        if !ids.insert(id.clone()) {
            return Err("Hallazgo duplicado.".into());
        }
        result.push(Finding {
            id,
            track: t.id.clone(),
            candidate: candidate.into(),
            criterion: f.criterion,
            kind: f.kind,
            severity: f.severity,
            evidence,
            suggestion: f.suggestion,
            status: "open".into(),
            resolved_by: None,
        });
    }
    Ok(ReviewReport {
        findings: result,
        pending_verifications,
        pending_items,
        design_improvements,
        goal_state,
    })
}
