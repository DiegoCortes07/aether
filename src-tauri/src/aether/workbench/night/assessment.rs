//! Respuestas nocturnas no confiables. Solo valida declaraciones y ubicaciones;
//! la sesión independiente, el SHA, los artefactos y los checks los ata el coordinador.
use super::{digest, Finding, Grant, Track, MAX_PLAN_ITEMS};
use crate::aether::edit::paths;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashSet, path::Path};

pub(super) mod context;
mod critique;
#[cfg(test)]
mod tests;
pub(crate) use critique::review;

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
            r#"Indica solo criterios abordados y comprobaciones realmente realizadas. En fix corrige los hallazgos concretos sin regresiones.
{"summary":"cambios realizados","addressed":["C1"],"checks":["prueba y resultado"]}"#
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
        if !(p.category == "feature" || (p.category == "performance" && g.benchmark.is_some()))
            || p.quality != "useful"
            || !list(&p.criteria)
            || ![&p.title, &p.impact, &p.measure]
                .iter()
                .all(|s| text(s) && s.split_whitespace().count() >= 2)
            || key(&p.measure) == key(&p.impact)
            || !citation(root, &p.citation)
        {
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
}

pub(crate) fn delivery(t: &Track, reply: &str) -> Result<Value, String> {
    let d: Delivery = parse(reply)?;
    if !text(&d.summary)
        || !list(&d.checks)
        || !list(&d.addressed)
        || !d.addressed.iter().all(|id| criterion(t, id))
    {
        return Err("Indica resumen, criterios válidos y comprobaciones realizadas.".into());
    }
    Ok(json!(d))
}
