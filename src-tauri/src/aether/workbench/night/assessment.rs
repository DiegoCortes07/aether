//! Respuestas nocturnas no confiables. Solo valida declaraciones y ubicaciones;
//! la sesión independiente, el SHA, los artefactos y los checks los ata el coordinador.
use super::{
    digest, Finding, GoalState, Grant, Night, RoundReview, Track, TrackVerdict, VerificationState,
    MAX_PLAN_ITEMS,
};
use crate::aether::edit::paths;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashSet, path::Path};

pub(super) mod context;
mod critique;
#[cfg(test)]
mod tests;
pub(crate) use critique::{review, review_detailed, ReviewReport};

pub(crate) fn format_for(role: &str) -> String {
    let body = match role {
        "discover" => {
            r#"Solo lectura. Respeta el foco y cupo. Descarta duplicados, sobreingeniería y teatro de rendimiento. category: feature o performance (solo con benchmark autorizado). quality: useful, theater u overengineered.
{"proposals":[{"title":"idea concreta","category":"feature","criteria":["resultado observable"],"citation":"ruta:1","impact":"beneficio esperado","measure":"cómo medir el éxito","quality":"useful"}]}"#
        }
        "specify" => {
            r#"Solo lectura. Antes de editar acredita arquitectura, invariantes, prueba automatizada o demo reproducible real. Si es técnicamente imposible responde solo {"infeasible":"motivo técnico concreto","citation":"ruta:1"}. En otro caso:
{"architecture":"componentes afectados","invariants":["qué preservar"],"criteria":["resultado verificable"],"citation":"ruta:1","demo":{"action":"pasos o prueba concreta","expected":"resultado observable"}}"#
        }
        "implement" | "fix" => {
            r#"Indica solo criterios abordados y comprobaciones realmente realizadas. En fix corrige los hallazgos concretos sin regresiones. Si el turno no cerró toda la idea o falta una verificación final, decláralo honestamente con los campos opcionales "pending_work", "pending_verifications" y "goal_state" ("met"|"implemented_pending_verification"|"incomplete") sin simular finalización.
{"summary":"cambios realizados","addressed":["C1"],"checks":["prueba y resultado"],"pending_work":["trabajo pendiente si el turno no cerró la idea"],"pending_verifications":["verificación final pendiente si no se pudo ejecutar"],"goal_state":"met|implemented_pending_verification|incomplete"}"#
        }
        "supervise" => {
            r#"Solo lectura. Supervisa el cierre de ronda contrastando todas las pistas con el objetivo original literal, detectando pendientes ("pending_items"), verificaciones faltantes ("pending_verifications") y mejoras de diseño ("design_improvements"). Emite un veredicto por pista existente con "action": "continue"|"fix"|"refine"|"verify"|"close"|"hold", y opcionalmente "goal_state" y "verification_state". Opcionalmente propón mejoras adicionales pertinentes en "extra_proposals" (solo si aportan valor real y respetan estrictamente los límites acordados de ideas e iteraciones), con cita archivo:línea real, "category": "feature" o "performance" (solo con benchmark autorizado) y "quality": "useful".
{"summary":"balance global de la ronda frente al objetivo original","track_verdicts":[{"track":"F1","action":"continue","goal_state":"incomplete","verification_state":"partial","reason":"motivo concreto","pending_items":["pendiente detectado"],"pending_verifications":["verificación pendiente"],"design_improvements":["mejora de diseño"]}],"design_improvements":["mejora transversal detectada"],"extra_proposals":[{"title":"mejora pertinente","category":"feature","criteria":["resultado observable"],"citation":"ruta:1","impact":"beneficio esperado","measure":"cómo medir el éxito","quality":"useful"}]}"#
        }
        "critic_tech" | "critic_visual" => return critique::prompt(role),
        _ => return "Rol no autorizado; no actúes.".into(),
    };
    format!("Responde con un único objeto JSON sin Markdown. Cita archivo:línea real relativo al proyecto (desde 1). {body}")
}

fn parse<T: serde::de::DeserializeOwned>(reply: &str) -> Result<T, String> {
    if reply.len() > 262144 || !reply.trim_start().starts_with('{') {
        return Err("Se requiere un objeto JSON acotado.".into());
    }
    serde_json::from_str(reply)
        .map_err(|_| "Respuesta JSON incompatible con el formato del rol.".into())
}
fn text(s: &str) -> bool {
    s.len() <= 16384
        && s.chars().any(char::is_alphanumeric)
        && !s
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t' | '\r'))
}
fn key(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}
fn list(items: &[String]) -> bool {
    let mut seen = HashSet::new();
    (1..=MAX_PLAN_ITEMS).contains(&items.len())
        && items.iter().all(|s| text(s) && seen.insert(key(s)))
}
fn opt_list(items: &[String]) -> bool {
    items.len() <= MAX_PLAN_ITEMS && items.iter().all(|s| text(s))
}
fn citation(root: &Path, s: &str) -> bool {
    let Some((name, n)) = s.rsplit_once(':') else {
        return false;
    };
    let Ok(line) = n.parse::<usize>() else {
        return false;
    };
    let rel = Path::new(name);
    if line == 0
        || rel.is_absolute()
        || name.contains(':')
        || name
            .split(['/', '\\'])
            .any(|p| p.eq_ignore_ascii_case(".git"))
        || matches!(
            paths::classify_write_path(root, rel),
            paths::PathGuard::Refuse(_)
        )
    {
        return false;
    }
    let Ok(file) = paths::validate_existing_file_on_disk(root, rel) else {
        return false;
    };
    file.metadata()
        .is_ok_and(|m| m.is_file() && m.len() <= 1048576)
        && std::fs::read_to_string(file).is_ok_and(|data| {
            !data.contains('\0')
                && data
                    .lines()
                    .nth(line - 1)
                    .is_some_and(|l| !l.trim().is_empty())
        })
}
fn criterion(t: &Track, id: &str) -> bool {
    (1..=t.criteria.len()).any(|i| id == format!("C{i}"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Discovery {
    proposals: Vec<Value>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Proposal {
    title: String,
    category: String,
    criteria: Vec<String>,
    citation: String,
    impact: String,
    measure: String,
    quality: String,
}

fn valid_proposal(p: &Proposal, has_benchmark: bool, root: &Path) -> bool {
    (p.category == "feature" || (p.category == "performance" && has_benchmark))
        && p.quality == "useful"
        && list(&p.criteria)
        && [&p.title, &p.impact, &p.measure]
            .iter()
            .all(|s| text(s) && s.split_whitespace().count() >= 2)
        && key(&p.measure) != key(&p.impact)
        && citation(root, &p.citation)
}

pub(crate) fn discover(g: &Grant, root: &Path, reply: &str) -> Result<Vec<Track>, String> {
    let batch: Discovery = parse(reply)?;
    let mut titles = HashSet::new();
    let mut outcomes = HashSet::new();
    let mut tracks = vec![];
    for value in batch.proposals {
        if tracks.len() >= g.count as usize {
            break;
        }
        let Ok(p) = serde_json::from_value::<Proposal>(value) else {
            continue;
        };
        if !valid_proposal(&p, g.benchmark.is_some(), root) {
            continue;
        }
        let title = key(&p.title);
        let mut goals: Vec<_> = p.criteria.iter().map(|c| key(c)).collect();
        goals.sort();
        if titles.contains(&title) || outcomes.contains(&goals) {
            continue;
        }
        titles.insert(title);
        outcomes.insert(goals);
        tracks.push(Track {
            id: format!("P{}", tracks.len() + 1),
            category: p.category,
            title: p.title,
            criteria: p.criteria,
            budget: 1,
            status: "pending".into(),
            origin: "discovered".into(),
            reason: format!("{} · {} · {}", p.citation, p.impact, p.measure),
            ..Default::default()
        });
    }
    Ok(tracks)
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, untagged)]
enum Contract {
    Impossible {
        infeasible: String,
        citation: String,
    },
    Plan {
        architecture: String,
        invariants: Vec<String>,
        criteria: Vec<String>,
        citation: String,
        demo: Demo,
    },
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Demo {
    action: String,
    expected: String,
}

pub(crate) fn specify(root: &Path, reply: &str) -> Result<Value, String> {
    let spec: Contract = parse(reply)?;
    let valid = match &spec {
        Contract::Impossible {
            infeasible,
            citation: loc,
        } => text(infeasible) && infeasible.split_whitespace().count() >= 2 && citation(root, loc),
        Contract::Plan {
            architecture,
            invariants,
            criteria,
            citation: loc,
            demo,
        } => {
            text(architecture)
                && list(invariants)
                && list(criteria)
                && [&demo.action, &demo.expected]
                    .iter()
                    .all(|s| text(s) && s.split_whitespace().count() >= 2)
                && key(&demo.action) != key(&demo.expected)
                && citation(root, loc)
        }
    };
    if !valid {
        return Err(
            "Falta acreditar la imposibilidad o el contrato con evidencia y una prueba real."
                .into(),
        );
    }
    Ok(json!(spec))
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Delivery {
    summary: String,
    addressed: Vec<String>,
    checks: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pending_work: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pending_verifications: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    goal_state: Option<String>,
}

pub(crate) fn delivery(t: &Track, reply: &str) -> Result<Value, String> {
    let d: Delivery = parse(reply)?;
    let checks_ok = if d.checks.is_empty() {
        !d.pending_verifications.is_empty() || !d.pending_work.is_empty()
    } else {
        list(&d.checks)
    };
    let addressed_ok = if d.addressed.is_empty() {
        !d.pending_work.is_empty()
    } else {
        list(&d.addressed) && d.addressed.iter().all(|id| criterion(t, id))
    };
    let goal_ok = d.goal_state.as_deref().map_or(true, |g| {
        matches!(g, "met" | "implemented_pending_verification" | "incomplete")
    });
    if !text(&d.summary)
        || !checks_ok
        || !addressed_ok
        || !opt_list(&d.pending_work)
        || !opt_list(&d.pending_verifications)
        || !goal_ok
    {
        return Err("Indica resumen, criterios válidos y comprobaciones realizadas.".into());
    }
    Ok(json!(d))
}

pub(crate) struct SupervisionPlan {
    pub review: RoundReview,
    pub proposed_tracks: Vec<Track>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SupervisionReply {
    summary: String,
    #[serde(default)]
    track_verdicts: Vec<SupervisionVerdict>,
    #[serde(default)]
    design_improvements: Vec<String>,
    #[serde(default)]
    extra_proposals: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SupervisionVerdict {
    track: String,
    action: String,
    #[serde(default)]
    goal_state: Option<GoalState>,
    #[serde(default)]
    verification_state: Option<VerificationState>,
    #[serde(default)]
    reason: String,
    #[serde(default)]
    pending_verifications: Vec<String>,
    #[serde(default)]
    pending_items: Vec<String>,
    #[serde(default)]
    design_improvements: Vec<String>,
}

pub(crate) fn supervise(
    n: &Night,
    root: &Path,
    attempt_id: &str,
    reply: &str,
) -> Result<SupervisionPlan, String> {
    let raw: SupervisionReply = parse(reply)?;
    if !text(&raw.summary) || !opt_list(&raw.design_improvements) {
        return Err("La supervisión requiere un resumen válido y mejoras de diseño acotadas.".into());
    }
    if raw.track_verdicts.len() > MAX_PLAN_ITEMS {
        return Err("Demasiados veredictos en la supervisión de ronda.".into());
    }

    let mut seen_tracks = HashSet::new();
    let mut track_verdicts = Vec::with_capacity(raw.track_verdicts.len());
    for v in raw.track_verdicts {
        if !n.tracks.iter().any(|t| t.id == v.track) || !seen_tracks.insert(v.track.clone()) {
            return Err("Veredicto con pista desconocida o duplicada.".into());
        }
        if !matches!(
            v.action.as_str(),
            "continue" | "fix" | "refine" | "verify" | "close" | "hold"
        ) {
            return Err("Acción de supervisión no autorizada.".into());
        }
        if (!v.reason.is_empty() && !text(&v.reason))
            || !opt_list(&v.pending_verifications)
            || !opt_list(&v.pending_items)
            || !opt_list(&v.design_improvements)
        {
            return Err("Veredicto con motivo, pendientes o mejoras inválidas.".into());
        }
        track_verdicts.push(TrackVerdict {
            track: v.track,
            goal_state: v.goal_state.unwrap_or_default(),
            verification_state: v.verification_state.unwrap_or_default(),
            action: v.action,
            reason: v.reason,
            pending_verifications: v.pending_verifications,
            pending_items: v.pending_items,
            design_improvements: v.design_improvements,
        });
    }

    let remaining = (n.grant.idea_cap() as usize).saturating_sub(n.tracks.len());
    let mut titles: HashSet<String> = n.tracks.iter().map(|t| key(&t.title)).collect();
    let mut outcomes: HashSet<Vec<String>> = n
        .tracks
        .iter()
        .map(|t| {
            let mut goals: Vec<_> = t.criteria.iter().map(|c| key(c)).collect();
            goals.sort();
            goals
        })
        .collect();
    let mut proposed_tracks = Vec::new();
    for value in raw.extra_proposals {
        if proposed_tracks.len() >= remaining {
            break;
        }
        let Ok(p) = serde_json::from_value::<Proposal>(value) else {
            continue;
        };
        if !valid_proposal(&p, n.grant.benchmark.is_some(), root) {
            continue;
        }
        let title = key(&p.title);
        let mut goals: Vec<_> = p.criteria.iter().map(|c| key(c)).collect();
        goals.sort();
        if titles.contains(&title) || outcomes.contains(&goals) {
            continue;
        }
        titles.insert(title);
        outcomes.insert(goals);
        proposed_tracks.push(Track {
            id: format!("X{}", proposed_tracks.len() + 1),
            category: p.category,
            title: p.title,
            criteria: p.criteria,
            budget: 1,
            status: "pending".into(),
            origin: "supervisor_proposed".into(),
            reason: format!("{} · {} · {}", p.citation, p.impact, p.measure),
            ..Default::default()
        });
    }

    Ok(SupervisionPlan {
        review: RoundReview {
            round: n.current_round(),
            attempt: attempt_id.into(),
            mode: "model".into(),
            summary: raw.summary,
            track_verdicts,
            added_tracks: vec![],
            design_improvements: raw.design_improvements,
            created_ms: 0,
        },
        proposed_tracks,
    })
}
