//! Structured workbench runs. A grant is immutable from card to final review.
use super::{Limits, MAX_PLAN_ITEMS, NIGHT_HOURS};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Executor {
    pub program: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub profile: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Grant {
    pub kind: String,
    pub mode: String,
    pub original: String,
    pub plan: Vec<String>,
    pub base_sha: String,
    pub executors: Vec<Executor>,
    pub checks: Vec<Vec<String>>,
    pub benchmark: Option<Vec<String>>,
    pub visual: Option<Vec<String>>,
    pub noise_pct: f64,
    pub cloud: bool,
    /// Pinned by the backend, never deserialized from tool arguments.
    #[serde(default)]
    pub scope: Value,
    pub count: u32,
    pub max_iterations: u32,
    pub deadline: u64,
    pub reserve_ms: u64,
    pub timeout_ms: u64,
    pub max_fixes: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Night {
    pub revision: u64,
    pub grant: Grant,
    pub tracks: Vec<Track>,
    pub attempts: Vec<Attempt>,
    pub candidates: Vec<Candidate>,
    pub findings: Vec<Finding>,
    pub base_moved: bool,
    pub incidents: Vec<String>,
    pub unavailable: Vec<usize>,
    /// Exact Git intent for crash-safe, user-approved local acceptance.
    #[serde(default)]
    pub integration: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Track {
    pub id: String,
    pub category: String,
    pub title: String,
    pub criteria: Vec<String>,
    pub spec: Option<Value>,
    pub last: Option<String>,
    pub budget: u32,
    pub passes: u32,
    pub fixes: u32,
    pub status: String,
    pub reason: String,
    pub started_ms: u64,
    pub ended_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Attempt {
    pub id: String,
    pub track: String,
    pub round: u32,
    pub role: String,
    pub key: String,
    pub executor: usize,
    pub version: String,
    pub session: Option<String>,
    pub path: PathBuf,
    pub branch: String,
    pub base: String,
    pub head: Option<String>,
    pub state: String,
    pub delivery: String,
    pub cursor: u64,
    pub started_ms: u64,
    pub ended_ms: u64,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Candidate {
    pub id: String,
    pub track: String,
    pub attempt: String,
    pub sha: String,
    pub parent: Option<String>,
    pub stage: String,
    pub recipe_sha: String,
    pub checks: Value,
    pub before: Value,
    pub after: Value,
    pub review: Value,
    pub diff_stat: String,
    pub created_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Finding {
    pub id: String,
    pub track: String,
    pub candidate: String,
    pub criterion: String,
    pub kind: String,
    pub severity: String,
    pub evidence: String,
    pub suggestion: String,
    pub status: String,
    pub resolved_by: Option<String>,
}

pub(crate) mod assessment;
mod binding;
pub(crate) mod daemon;
pub(crate) mod drivers;
mod engine;
pub(in crate::aether) mod entry;
pub(in crate::aether) mod manual;
mod morning;
mod policy;
mod schedule;
pub(crate) mod trees;
pub(crate) mod verify;

// Parse optional fields strictly: wrong types must not silently grant a default.
fn field<T: serde::de::DeserializeOwned>(
    args: &Value,
    name: &str,
    fallback: T,
) -> Result<T, String> {
    match args.get(name) {
        None => Ok(fallback),
        Some(v) => {
            serde_json::from_value(v.clone()).map_err(|_| format!("campo incorrecto: {name}"))
        }
    }
}

fn safe_label(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && !s.starts_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:/-".contains(&b))
        && !s.contains("..")
}

pub(crate) fn digest(bytes: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, bytes)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl Night {
    pub(crate) fn new(
        args: &Value,
        sha: &str,
        limits: &Limits,
        now: u64,
        git_only: bool,
    ) -> Result<Self, String> {
        if git_only {
            return Err("git-only: no se permiten trabajadores locales desatendidos, ni siquiera con checks remotos. Usa un host de ejecución autorizado.".into());
        }
        if !matches!(sha.len(), 40 | 64) || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("no hay SHA base verificable".into());
        }
        let kind = field(args, "kind", String::new())?;
        let default_mode = match kind.as_str() {
            "objetivo" | "mejora" => "encadenado",
            "pistas" | "descubrimiento" => "independiente",
            _ => return Err("kind: objetivo, mejora, pistas o descubrimiento".into()),
        };
        let mode = field(args, "mode", default_mode.to_string())?;
        if mode != default_mode && !(kind == "mejora" && mode == "variantes") {
            return Err("topología incompatible con el modo".into());
        }
        let original = field(args, "objective", String::new())?;
        let plan: Vec<String> = field(args, "plan", vec![])?;
        if plan.len() > MAX_PLAN_ITEMS
            || std::iter::once(&original).chain(&plan).any(|t| {
                t.trim().is_empty()
                    || t.len() > 16_384
                    || t.chars()
                        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
            })
        {
            return Err(
                "objetivo o criterios vacíos, excesivos o con caracteres de control".into(),
            );
        }
        let cap = limits.max_iterations.unwrap_or(super::MAX_ITERATIONS);
        let count = match kind.as_str() {
            "pistas" => plan.len() as u32,
            "objetivo" => 1,
            _ => field(
                args,
                "count",
                if kind == "mejora" && mode == "encadenado" {
                    cap
                } else {
                    1
                },
            )?,
        };
        if count == 0 || count > cap || (mode != "encadenado" && count > MAX_PLAN_ITEMS as u32) {
            return Err("número de pistas o pasadas incompatible con los límites".into());
        }
        let executors: Vec<Executor> = field(args, "executors", vec![])?;
        if executors.is_empty()
            || executors.len() > 12
            || executors.iter().any(|e| {
                !matches!(
                    e.program.as_str(),
                    "claude" | "codex" | "agy" | "gentle-shell"
                ) || (e.profile.is_some() && e.program != "gentle-shell")
                    || (e.program == "gentle-shell" && e.model.is_some())
                    || e.model.iter().chain(&e.profile).any(|v| !safe_label(v))
            })
        {
            return Err("declara ejecutores, modelos y perfiles válidos".into());
        }
        let checks: Vec<Vec<String>> = field(args, "checks", vec![])?;
        let cloud = field(args, "cloud", false)?;
        let benchmark: Option<Vec<String>> = field(args, "benchmark", None)?;
        let visual: Option<Vec<String>> = field(args, "visual", None)?;
        let noise_pct = field(args, "noise_pct", 5.0)?;
        if (!cloud && checks.is_empty())
            || checks.len() > 16
            || !(0.0..100.0).contains(&noise_pct)
            || checks.iter().chain(&benchmark).chain(&visual).any(|a| {
                !policy::allowed(a)
                    || a.len() > 64
                    || a.iter()
                        .any(|v| v.is_empty() || v.len() > 1024 || v.chars().any(char::is_control))
            })
        {
            return Err(
                "se requiere una receta de verificación explícita y acotada (Git de lectura, Cargo o Node sin código en línea)"
                    .into(),
            );
        }
        if (benchmark.is_some() && (kind == "mejora" || visual.is_some()))
            || (visual.is_some() && !matches!(kind.as_str(), "objetivo" | "mejora"))
        {
            return Err(
                "Usa encargos separados para medir rendimiento y revisar la interfaz".into(),
            );
        }
        let max_fixes = field(args, "max_fixes", 2u32)?;
        let timeout = field(args, "attempt_timeout", 1800u64)?;
        let reserve = field(args, "reserve_seconds", 900u64)?;
        let end =
            now.saturating_add(u64::from(limits.max_hours.unwrap_or(NIGHT_HOURS)) * 3_600_000);
        let deadline = field(args, "deadline_ms", end)?;
        if max_fixes > 2
            || !(1..=14400).contains(&timeout)
            || !(1..=3600).contains(&reserve)
            || deadline > end
            || deadline <= now.saturating_add(reserve * 1000)
        {
            return Err("plazo insuficiente o límites no válidos".into());
        }
        let mut tracks = vec![];
        let mut add = |id: String, category: &str, title: &str, criteria: Vec<String>, budget| {
            tracks.push(Track {
                id,
                category: category.into(),
                title: title.into(),
                criteria,
                budget,
                status: "pending".into(),
                ..Track::default()
            })
        };
        let criteria = if plan.is_empty() {
            vec![original.clone()]
        } else {
            plan.clone()
        };
        match kind.as_str() {
            "objetivo" => add(
                "G1".into(),
                if benchmark.is_some() {
                    "performance"
                } else if visual.is_some() {
                    "visual"
                } else {
                    "goal"
                },
                &original,
                criteria,
                1,
            ),
            "pistas" => {
                for (i, title) in plan.iter().enumerate() {
                    add(
                        format!("F{}", i + 1),
                        if benchmark.is_some() {
                            "performance"
                        } else {
                            "feature"
                        },
                        title,
                        vec![title.clone()],
                        1,
                    )
                }
            }
            "mejora" if mode == "variantes" => {
                for i in 1..=count {
                    add(format!("V{i}"), "visual", &original, criteria.clone(), 1)
                }
            }
            "mejora" => add("V1".into(), "visual", &original, criteria, count),
            _ => {}
        }
        let grant = Grant {
            kind,
            mode,
            original,
            plan,
            base_sha: sha.into(),
            executors,
            checks,
            benchmark,
            visual,
            noise_pct,
            cloud,
            scope: Value::Null,
            count,
            max_iterations: cap,
            deadline,
            reserve_ms: reserve * 1000,
            timeout_ms: timeout * 1000,
            max_fixes,
        };
        Ok(Self {
            grant,
            tracks,
            ..Self::default()
        })
    }

    pub(crate) fn card(&self) -> String {
        let g = &self.grant;
        let payload = serde_json::to_string_pretty(g).expect("finite grant");
        let extra = if g.cloud {
            "Cloud: publicar la fuente temporal aether/night-… y despachar, consultar y reintentar el lote aether-cloud/<batch>. Nunca publicar en la base."
        } else {
            "Sin publicación."
        };
        format!("Contrato v1 · {} · {} · base {}\nHasta {} ms UTC (época Unix), reserva {} s, máximo {} s por intento.\nAutorizas worktrees, sesiones, cancelación, commits locales y ejecutar estas recetas sobre código nuevo. {extra} Siempre sin promoción ni merge automático. Cuota no medible cuando no haya telemetría (incluidos AGY e hijos).\n{payload}",g.kind,g.mode,g.base_sha,g.deadline,g.reserve_ms/1000,g.timeout_ms/1000)
    }
}
#[cfg(test)]
mod tests;
