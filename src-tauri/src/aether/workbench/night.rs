//! Structured workbench runs. A grant is immutable from card to final review.
use super::{Area, Limits, MAX_PLAN_ITEMS, NIGHT_HOURS};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

pub(crate) mod execution;
pub use execution::{ExecutionTarget, FailureClass, RetryBudget};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Horizon {
    #[default]
    Fixed,
    UntilReturn,
}

impl Horizon {
    pub fn label(self) -> &'static str {
        match self {
            Self::Fixed => "plazo fijo",
            Self::UntilReturn => "hasta que vuelvas",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TurnState {
    #[default]
    Running,
    Finished,
    EndedWithPending,
    Interrupted,
    TimedOut,
    Blocked,
    Uncertain,
}

impl TurnState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Running => "en curso",
            Self::Finished => "turno finalizado",
            Self::EndedWithPending => "turno cerrado con pendientes",
            Self::Interrupted => "interrumpido",
            Self::TimedOut => "tiempo agotado",
            Self::Blocked => "bloqueado",
            Self::Uncertain => "estado incierto",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GoalState {
    #[default]
    Pending,
    InProgress,
    Incomplete,
    ImplementedPendingVerification,
    Met,
    Infeasible,
    NoGain,
    Blocked,
}

impl GoalState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pending => "pendiente",
            Self::InProgress => "en progreso",
            Self::Incomplete => "incompleta",
            Self::ImplementedPendingVerification => "implementada, pendiente de verificación",
            Self::Met => "objetivo cumplido",
            Self::Infeasible => "inviable",
            Self::NoGain => "sin mejora",
            Self::Blocked => "bloqueada",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum VerificationState {
    #[default]
    Unverified,
    Partial,
    Verified,
    Failed,
}

impl VerificationState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unverified => "sin verificar",
            Self::Partial => "verificación parcial",
            Self::Verified => "verificada",
            Self::Failed => "verificación fallida",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct TrackAssignment {
    pub track: String,
    pub executor: usize,
    #[serde(default)]
    pub critic: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct TrackVerdict {
    pub track: String,
    #[serde(default)]
    pub goal_state: GoalState,
    #[serde(default)]
    pub verification_state: VerificationState,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub pending_verifications: Vec<String>,
    #[serde(default)]
    pub pending_items: Vec<String>,
    #[serde(default)]
    pub design_improvements: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct RoundReview {
    pub round: u32,
    #[serde(default)]
    pub attempt: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub track_verdicts: Vec<TrackVerdict>,
    #[serde(default)]
    pub added_tracks: Vec<String>,
    #[serde(default)]
    pub design_improvements: Vec<String>,
    #[serde(default)]
    pub created_ms: u64,
}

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
    #[serde(default)]
    pub horizon: Horizon,
    #[serde(default)]
    pub max_ideas: u32,
    #[serde(default)]
    pub allocation: Vec<TrackAssignment>,
    #[serde(default)]
    pub target: ExecutionTarget,
    #[serde(default)]
    pub retry_budget: RetryBudget,
    #[serde(default)]
    pub approval_sha: Option<String>,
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
    #[serde(default)]
    pub round: u32,
    #[serde(default)]
    pub round_reviews: Vec<RoundReview>,
    #[serde(default)]
    pub round_done_tracks: Vec<String>,
    #[serde(default)]
    pub return_requested_ms: Option<u64>,
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(default)]
    pub epoch: u64,
    #[serde(default)]
    pub transient_failures: BTreeMap<usize, u32>,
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
    #[serde(default)]
    pub origin: String,
    #[serde(default)]
    pub goal_state: GoalState,
    #[serde(default)]
    pub verification_state: VerificationState,
    #[serde(default)]
    pub verified_items: Vec<String>,
    #[serde(default)]
    pub pending_verifications: Vec<String>,
    #[serde(default)]
    pub pending_items: Vec<String>,
    #[serde(default)]
    pub design_improvements: Vec<String>,
    #[serde(default)]
    pub latest_candidate: Option<String>,
    #[serde(default)]
    pub timeout_retries: u32,
    #[serde(default)]
    pub transient_retries: u32,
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
    #[serde(default)]
    pub turn_state: Option<TurnState>,
    #[serde(default)]
    pub failure_class: Option<FailureClass>,
    #[serde(default)]
    pub goal_state: Option<GoalState>,
    #[serde(default)]
    pub verification_state: Option<VerificationState>,
    #[serde(default)]
    pub verified_items: Vec<String>,
    #[serde(default)]
    pub pending_verifications: Vec<String>,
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
    #[serde(default)]
    pub turn_state: Option<TurnState>,
    #[serde(default)]
    pub goal_state: GoalState,
    #[serde(default)]
    pub verification_state: VerificationState,
    #[serde(default)]
    pub verified_items: Vec<String>,
    #[serde(default)]
    pub pending_verifications: Vec<String>,
    #[serde(default)]
    pub evaluated_pending: bool,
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
#[allow(unused_imports)]
pub(crate) use schedule::is_open_track;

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

impl Grant {
    pub fn idea_cap(&self) -> u32 {
        if self.max_ideas > 0 {
            self.max_ideas
        } else {
            self.count.max(1)
        }
    }

    pub(crate) fn compute_approval_sha(
        &self,
        repo: &str,
        base_branch: &str,
        limits: &Limits,
    ) -> String {
        let mut canonical = self.clone();
        canonical.approval_sha = None;
        let payload = serde_json::json!({
            "repo": repo,
            "base_branch": base_branch,
            "limits": limits,
            "grant": canonical,
        });
        let bytes = serde_json::to_vec(&payload).expect("canonical approval payload");
        digest(&bytes)
    }

    pub(crate) fn compute_allocation(
        kind: &str,
        max_ideas: u32,
        tracks: &[Track],
        executors: &[Executor],
        requested: Option<&[TrackAssignment]>,
    ) -> Result<Vec<TrackAssignment>, String> {
        if executors.is_empty() {
            return Err("sin ejecutores para repartir ideas".into());
        }
        let is_critic = |idx: usize| matches!(executors[idx].program.as_str(), "claude" | "codex");
        let default_critic = |exec_idx: usize| -> Option<usize> {
            (0..executors.len())
                .find(|&j| j != exec_idx && is_critic(j))
                .or_else(|| (0..executors.len()).find(|&j| is_critic(j)))
        };

        let mut expected: Vec<String> = Vec::new();
        if !tracks.is_empty() {
            for t in tracks {
                expected.push(t.id.clone());
            }
            if (max_ideas as usize) > tracks.len() {
                let extra = (max_ideas as usize) - tracks.len();
                let mut k = 1usize;
                for _ in 0..extra {
                    let slot = loop {
                        let candidate = format!("X{k}");
                        k += 1;
                        if !expected.iter().any(|existing| existing == &candidate) {
                            break candidate;
                        }
                    };
                    expected.push(slot);
                }
            }
        } else if kind == "descubrimiento" {
            for i in 1..=max_ideas.max(1) {
                expected.push(format!("P{i}"));
            }
        } else {
            for i in 1..=max_ideas.max(1) {
                expected.push(format!("I{i}"));
            }
        }

        if let Some(list) = requested {
            if list.is_empty() {
                return Err("allocation no puede estar vacío".into());
            }
            let mut seen = BTreeSet::new();
            for a in list {
                if a.track.trim().is_empty() || !seen.insert(a.track.as_str()) {
                    return Err(format!("allocation: pista duplicada o vacía ({})", a.track));
                }
                if !expected.iter().any(|slot| slot == &a.track) {
                    return Err(format!("allocation: pista desconocida ({})", a.track));
                }
                if a.executor >= executors.len() {
                    return Err(format!(
                        "allocation: ejecutor {} fuera de rango para {}",
                        a.executor, a.track
                    ));
                }
                if let Some(c) = a.critic {
                    if c >= executors.len() || !is_critic(c) {
                        return Err(format!(
                            "allocation: crítico {} no autorizado para {}",
                            c, a.track
                        ));
                    }
                }
            }
            let required: Vec<&str> = if !tracks.is_empty() {
                tracks.iter().map(|t| t.id.as_str()).collect()
            } else {
                expected.iter().map(String::as_str).collect()
            };
            for req in required {
                if !seen.contains(req) {
                    return Err(format!("allocation: falta asignar la pista {req}"));
                }
            }
            let mut out = Vec::with_capacity(expected.len());
            for (i, slot) in expected.iter().enumerate() {
                if let Some(a) = list.iter().find(|a| &a.track == slot) {
                    out.push(TrackAssignment {
                        track: a.track.clone(),
                        executor: a.executor,
                        critic: a.critic.or_else(|| default_critic(a.executor)),
                    });
                } else {
                    let executor = i % executors.len();
                    out.push(TrackAssignment {
                        track: slot.clone(),
                        executor,
                        critic: default_critic(executor),
                    });
                }
            }
            return Ok(out);
        }

        let mut out = Vec::with_capacity(expected.len());
        for (i, slot) in expected.iter().enumerate() {
            let executor = i % executors.len();
            out.push(TrackAssignment {
                track: slot.clone(),
                executor,
                critic: default_critic(executor),
            });
        }
        Ok(out)
    }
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
        let horizon = match args.get("horizon") {
            None => {
                if limits.until_return {
                    Horizon::UntilReturn
                } else {
                    Horizon::Fixed
                }
            }
            Some(v) => match v.as_str() {
                Some("fixed") => Horizon::Fixed,
                Some("until_return" | "hasta_volver" | "hasta_que_vuelva") => Horizon::UntilReturn,
                _ => return Err("horizon: fixed o until_return".into()),
            },
        };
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
        let count_from_args = |default_val: u32| -> Result<u32, String> {
            if args.get("count").is_some() {
                field(args, "count", default_val)
            } else if args.get("idea_count").is_some() {
                field(args, "idea_count", default_val)
            } else {
                Ok(default_val)
            }
        };
        let count = match kind.as_str() {
            "pistas" => plan.len() as u32,
            "objetivo" => 1,
            _ => count_from_args(if kind == "mejora" && mode == "encadenado" {
                cap
            } else {
                1
            })?,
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
        let target = match args.get("execution_target") {
            None => ExecutionTarget::Local,
            Some(Value::String(s)) if s == "local" => ExecutionTarget::Local,
            Some(v) => serde_json::from_value::<ExecutionTarget>(v.clone())
                .map_err(|_| "campo incorrecto: execution_target".to_owned())?,
        };
        if !target.is_local() {
            return Err(
                "Compute 3.1: la delegación a nodos remotos aún no está habilitada; usa destino local"
                    .into(),
            );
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
        if max_fixes > 2 || !(1..=14400).contains(&timeout) || !(1..=3600).contains(&reserve) {
            return Err("plazo insuficiente o límites no válidos".into());
        }
        let deadline = match horizon {
            Horizon::UntilReturn => {
                if args.get("deadline_ms").is_some_and(|v| !v.is_null()) {
                    return Err("horizon until_return no admite deadline_ms fijo".into());
                }
                0
            }
            Horizon::Fixed => {
                let end = now.saturating_add(
                    u64::from(limits.max_hours.unwrap_or(NIGHT_HOURS)) * 3_600_000,
                );
                let deadline = field(args, "deadline_ms", end)?;
                if deadline > end || deadline <= now.saturating_add(reserve * 1000) {
                    return Err("plazo insuficiente o límites no válidos".into());
                }
                deadline
            }
        };
        let mut tracks = vec![];
        let mut add = |id: String, category: &str, title: &str, criteria: Vec<String>, budget| {
            tracks.push(Track {
                id,
                category: category.into(),
                title: title.into(),
                criteria,
                budget,
                status: "pending".into(),
                origin: "user".into(),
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
        let min_ideas = if kind == "descubrimiento" {
            count
        } else {
            tracks.len() as u32
        };
        let default_max_ideas = if kind == "objetivo" || (kind == "mejora" && mode == "encadenado")
        {
            1
        } else {
            count
        };
        let max_ideas =
            field::<Option<u32>>(args, "max_ideas", None)?.unwrap_or(default_max_ideas);
        if max_ideas == 0
            || max_ideas < min_ideas
            || max_ideas > MAX_PLAN_ITEMS as u32
            || max_ideas > cap
        {
            return Err("max_ideas incompatible con los límites o el plan".into());
        }
        let requested_allocation: Option<Vec<TrackAssignment>> = field(args, "allocation", None)?;
        let allocation = Grant::compute_allocation(
            &kind,
            max_ideas,
            &tracks,
            &executors,
            requested_allocation.as_deref(),
        )?;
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
            horizon,
            max_ideas,
            allocation,
            target,
            retry_budget: RetryBudget {
                max_fixes,
                ..RetryBudget::default()
            },
            approval_sha: None,
        };
        Ok(Self {
            grant,
            tracks,
            round: 1,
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
        let horizon_line = match g.horizon {
            Horizon::Fixed => format!(
                "Hasta {} ms UTC (época Unix), reserva {} s, máximo {} s por intento.",
                g.deadline,
                g.reserve_ms / 1000,
                g.timeout_ms / 1000
            ),
            Horizon::UntilReturn => format!(
                "Horizonte: hasta que vuelvas (sin plazo fijo; cierre con workbench_return o al agotar límites), máximo {} s por intento.",
                g.timeout_ms / 1000
            ),
        };
        let approval = g
            .approval_sha
            .as_deref()
            .map(|s| format!(" · Aprobación: {}", s.chars().take(12).collect::<String>()))
            .unwrap_or_default();
        let mut table = String::new();
        if !g.allocation.is_empty() {
            table.push_str(
                "\nReparto de ideas entre agentes:\n|Pista|Agente|Crítico previsto|\n|---|---|---|",
            );
            let fmt_exec = |idx: usize| -> String {
                g.executors
                    .get(idx)
                    .map(|e| {
                        let mut s = e.program.clone();
                        if let Some(m) = &e.model {
                            s.push_str(&format!(" ({m})"));
                        }
                        if let Some(p) = &e.profile {
                            s.push_str(&format!(" [{p}]"));
                        }
                        s
                    })
                    .unwrap_or_else(|| format!("#{idx}"))
            };
            for a in &g.allocation {
                let agent = fmt_exec(a.executor);
                let critic = a.critic.map(fmt_exec).unwrap_or_else(|| "—".to_owned());
                table.push_str(&format!("\n|{}|{}|{}|", a.track, agent, critic));
            }
        }
        format!(
            "Contrato v1 · {} · {} · base {}\n{}\nIdeas máximas: {} · Iteraciones máximas: {} · Destino: {}{}{}\nAutorizas worktrees, sesiones, cancelación, commits locales y ejecutar estas recetas sobre código nuevo. {} Siempre sin promoción ni merge automático. Cuota no medible cuando no haya telemetría (incluidos AGY e hijos).\n{}",
            g.kind,
            g.mode,
            g.base_sha,
            horizon_line,
            g.idea_cap(),
            g.max_iterations,
            g.target.label(),
            approval,
            table,
            extra,
            payload
        )
    }
}
#[cfg(test)]
mod tests;
