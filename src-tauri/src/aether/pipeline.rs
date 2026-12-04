//! Mission pipelines (C4): a small graph of mission steps (at most six) that run one after another, and the pure rules
//! around it: parsing the model's arguments, validating the graph before anything is confirmed, which steps are ready,
//! and the state machine a coordinator drives. Nothing here launches, stores or reads anything.
//!
//! A failed step, or one left with uncommitted changes, pauses the whole pipeline: its dependents never become ready.
// No production caller until the coordinator (T2) and the tools (T3); the tests exercise every item.
#![allow(dead_code)]
use std::collections::BTreeSet;

use serde::Serialize;
use serde_json::Value;

/// Steps a pipeline may have: a longer chain is an uncontrolled one.
pub const MAX_STEPS: usize = 6;
const MAX_REPO_CHARS: usize = 512;
const MAX_BRANCH_CHARS: usize = 200;
const MAX_OBJECTIVE_CHARS: usize = 4000;
const MAX_LABEL_CHARS: usize = 80;
const MAX_CONSTRAINTS: usize = 10;
const MAX_CONSTRAINT_CHARS: usize = 300;
/// What a task typed into an agent may hold (leaves room for AETHER's closing line): the card shows what the agent gets.
pub const TASK_CHARS: usize = 1_700;
/// Size of the confirmation card text: six steps, each with the objective and constraints its agent will receive.
pub const MAX_RENDER_CHARS: usize = 13_000;

/// The programs `dispatch_mission` can launch (the ids of the terminal host).
pub const KNOWN_PROGRAMS: [&str; 5] = [
    crate::terminal::protocol::PROGRAM_CLAUDE, crate::terminal::protocol::PROGRAM_CODEX, crate::terminal::protocol::PROGRAM_OPENCODE,
    crate::terminal::protocol::PROGRAM_AGY, crate::terminal::protocol::PROGRAM_GENTLE_SHELL,
];

macro_rules! word_enum {
    ($(#[$m:meta])* $name:ident { $($variant:ident => $word:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($variant),+ }
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];
            pub fn as_str(self) -> &'static str { match self { $($name::$variant => $word),+ } }
            pub fn parse(word: &str) -> Option<Self> { Self::ALL.iter().copied().find(|v| v.as_str() == word.trim()) }
            fn words() -> String { Self::ALL.iter().map(|v| v.as_str()).collect::<Vec<_>>().join(" | ") }
        }
    };
}

word_enum!(PipelineStatus {
    PendingApproval => "pending_approval", Running => "running", Paused => "paused",
    Completed => "completed", Failed => "failed", Cancelled => "cancelled",
});
word_enum!(StepStatus { Pending => "pending", Running => "running", WaitingGate => "waiting_gate", Done => "done", Failed => "failed", Skipped => "skipped" });
word_enum!(
    /// `SharedBranch` continues in the worktree and branch of the single parent step; `FreshWorktree` starts a new branch from base.
    WorktreeMode { SharedBranch => "shared_branch", FreshWorktree => "fresh_worktree" }
);
word_enum!(
    /// What must hold before the next step is unlocked.
    Gate { OnCleanCommit => "on_clean_commit", OnVerifyPass => "on_verify_pass", RequireUserApproval => "require_user_approval" }
);

impl PipelineStatus {
    /// Completed, failed and cancelled never change again.
    pub fn is_final(self) -> bool { matches!(self, Self::Completed | Self::Failed | Self::Cancelled) }
}

/// Why a pipeline is `paused`. Only the pause a step's own gate caused is lifted when that gate is confirmed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PauseCause {
    /// The `require_user_approval` gate of this step.
    Gate(String),
    Manual,
    Restart,
    Failure,
    Budget,
    /// Stored without a cause (an older build): treated as not caused by a gate.
    Unknown,
}

impl PauseCause {
    /// The stored word: `gate:<step_id>`, `manual`, `restart`, `failure`, `budget` or `unknown`.
    pub fn encode(&self) -> String {
        match self {
            Self::Gate(id) => format!("gate:{id}"),
            Self::Manual => "manual".to_owned(), Self::Restart => "restart".to_owned(), Self::Failure => "failure".to_owned(),
            Self::Budget => "budget".to_owned(), Self::Unknown => "unknown".to_owned(),
        }
    }
    /// Anything not recognised is `Unknown`: it fails closed.
    pub fn decode(word: &str) -> Self {
        match word {
            "manual" => Self::Manual, "restart" => Self::Restart, "failure" => Self::Failure, "budget" => Self::Budget,
            w => w.strip_prefix("gate:").filter(|id| valid_step_id(id)).map_or(Self::Unknown, |id| Self::Gate(id.to_owned())),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PipelineStep {
    pub step_id: String,
    pub depends_on: Vec<String>,
    pub program: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub profile: Option<String>,
    pub objective: String,
    pub constraints: Vec<String>,
    pub worktree_mode: WorktreeMode,
    pub gate: Gate,
    pub status: StepStatus,
    pub mission_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MissionPipeline {
    pub id: String,
    pub repo: String,
    pub base_branch: String,
    pub status: PipelineStatus,
    pub created_ms: u64,
    /// Why the pipeline is `paused`, when it is.
    pub pause_reason: Option<String>,
    /// What caused the pause, when it is `paused`.
    pub pause_cause: Option<PauseCause>,
    pub steps: Vec<PipelineStep>,
}

impl MissionPipeline {
    pub fn step(&self, step_id: &str) -> Option<&PipelineStep> { self.steps.iter().find(|s| s.step_id == step_id) }
    fn step_mut(&mut self, step_id: &str) -> Result<&mut PipelineStep, String> {
        self.steps.iter_mut().find(|s| s.step_id == step_id).ok_or_else(|| format!("el paso «{step_id}» no existe en el pipeline"))
    }
}

fn valid_step_id(id: &str) -> bool {
    (1..=32).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

fn clean_text(v: Option<&Value>, max: usize) -> Option<String> {
    v.and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty() && s.chars().count() <= max && !s.chars().any(|c| c.is_control() && c != '\n')).map(str::to_owned)
}

/// An optional text field: absent, null or blank is `None`; anything else must fit.
fn optional_text(step: &Value, key: &str, who: &str, max: usize) -> Result<Option<String>, String> {
    match step.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        v => clean_text(v, max).map(Some).ok_or_else(|| format!("{who}: «{key}» debe ser un texto de hasta {max} caracteres sin caracteres de control")),
    }
}

fn enum_field<T: Copy>(step: &Value, key: &str, who: &str, default: T, parse: fn(&str) -> Option<T>, words: fn() -> String) -> Result<T, String> {
    match step.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::String(s)) => parse(s).ok_or_else(|| format!("{who}: «{key}» «{}» no es válido; usa {}", s.chars().take(40).collect::<String>(), words())),
        Some(_) => Err(format!("{who}: «{key}» debe ser un texto; usa {}", words())),
    }
}

const STEP_KEYS: [&str; 10] = ["step_id", "depends_on", "program", "model", "effort", "profile", "objective", "constraints", "worktree_mode", "gate"];
const PIPELINE_KEYS: [&str; 3] = ["repo", "base_branch", "steps"];

fn unknown_key(object: &Value, allowed: &[&str]) -> Option<String> {
    object.as_object()?.keys().find(|k| !allowed.contains(&k.as_str())).map(|k| k.chars().take(40).collect())
}

fn parse_step(raw: &Value, index: usize) -> Result<PipelineStep, String> {
    if !raw.is_object() { return Err(format!("el paso {} no es un objeto con step_id, program y objective", index + 1)); }
    let id = raw.get("step_id").and_then(Value::as_str).map(str::trim).unwrap_or("");
    if !valid_step_id(id) { return Err(format!("el paso {}: step_id debe tener de 1 a 32 caracteres entre a-z, 0-9, «_» y «-»", index + 1)); }
    let who = format!("paso «{id}»");
    if let Some(key) = unknown_key(raw, &STEP_KEYS) { return Err(format!("{who}: la clave «{key}» no existe; usa {}", STEP_KEYS.join(" | "))); }
    let depends_on = match raw.get("depends_on") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(a)) => a.iter().map(|v| v.as_str().map(|s| s.trim().to_owned())).collect::<Option<Vec<_>>>()
            .ok_or_else(|| format!("{who}: depends_on debe ser una lista de step_id"))?,
        Some(_) => return Err(format!("{who}: depends_on debe ser una lista de step_id")),
    };
    if depends_on.len() > MAX_STEPS { return Err(format!("{who}: depends_on nombra más de {MAX_STEPS} pasos")); }
    let program = raw.get("program").and_then(Value::as_str).map(str::trim).unwrap_or("");
    if !KNOWN_PROGRAMS.contains(&program) {
        return Err(format!("{who}: program «{}» no es un programa conocido; usa {}", program.chars().take(40).collect::<String>(), KNOWN_PROGRAMS.join(" | ")));
    }
    let objective = clean_text(raw.get("objective"), MAX_OBJECTIVE_CHARS)
        .ok_or_else(|| format!("{who}: objective es obligatorio y admite hasta {MAX_OBJECTIVE_CHARS} caracteres"))?;
    let constraints = match raw.get("constraints") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::String(s)) if s.trim().is_empty() => Vec::new(),
        Some(Value::String(s)) => vec![s.trim().to_owned()],
        Some(Value::Array(a)) => a.iter().map(|v| v.as_str().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())).collect::<Option<Vec<_>>>()
            .ok_or_else(|| format!("{who}: constraints debe ser una lista de textos no vacíos"))?,
        Some(_) => return Err(format!("{who}: constraints debe ser una lista de textos")),
    };
    if constraints.len() > MAX_CONSTRAINTS || constraints.iter().any(|c| c.chars().count() > MAX_CONSTRAINT_CHARS || c.chars().any(char::is_control)) {
        return Err(format!("{who}: constraints admite hasta {MAX_CONSTRAINTS} textos de hasta {MAX_CONSTRAINT_CHARS} caracteres"));
    }
    Ok(PipelineStep {
        step_id: id.to_owned(), depends_on, program: program.to_owned(),
        model: optional_text(raw, "model", &who, MAX_LABEL_CHARS)?, effort: optional_text(raw, "effort", &who, MAX_LABEL_CHARS)?,
        profile: optional_text(raw, "profile", &who, MAX_LABEL_CHARS)?, objective, constraints,
        worktree_mode: enum_field(raw, "worktree_mode", &who, WorktreeMode::FreshWorktree, WorktreeMode::parse, WorktreeMode::words)?,
        gate: enum_field(raw, "gate", &who, Gate::OnCleanCommit, Gate::parse, Gate::words)?,
        status: StepStatus::Pending, mission_id: None,
    })
}

/// Parses and validates the model's arguments (`repo`, `base_branch`, `steps`) into a pipeline awaiting approval.
/// Every refusal is a specific message naming the step; nothing is confirmed, stored or launched before this passes.
pub fn parse_pipeline(args: &Value, id: &str, created_ms: u64) -> Result<MissionPipeline, String> {
    if let Some(key) = unknown_key(args, &PIPELINE_KEYS) { return Err(format!("el pipeline no admite la clave «{key}»; usa {}", PIPELINE_KEYS.join(" | "))); }
    let repo = clean_text(args.get("repo"), MAX_REPO_CHARS).ok_or_else(|| format!("repo es obligatorio y admite hasta {MAX_REPO_CHARS} caracteres"))?;
    let base_branch = clean_text(args.get("base_branch"), MAX_BRANCH_CHARS).ok_or_else(|| format!("base_branch es obligatorio y admite hasta {MAX_BRANCH_CHARS} caracteres"))?;
    let raw = match args.get("steps") {
        Some(Value::Array(a)) => a,
        _ => return Err("steps debe ser una lista de pasos".to_owned()),
    };
    if raw.len() > MAX_STEPS { return Err(format!("el pipeline tiene {} pasos; el máximo es {MAX_STEPS}", raw.len())); }
    let steps = raw.iter().enumerate().map(|(i, s)| parse_step(s, i)).collect::<Result<Vec<_>, _>>()?;
    let pipeline = MissionPipeline { id: id.to_owned(), repo, base_branch, status: PipelineStatus::PendingApproval, created_ms, pause_reason: None, pause_cause: None, steps };
    validate(&pipeline)?;
    Ok(pipeline)
}

fn names(ids: impl IntoIterator<Item = impl AsRef<str>>) -> String {
    ids.into_iter().map(|s| format!("«{}»", s.as_ref())).collect::<Vec<_>>().join(", ")
}

/// A branch name git accepts and that cannot be read as an option or a revision range.
fn safe_branch(name: &str) -> bool {
    !name.is_empty() && name.chars().count() <= MAX_BRANCH_CHARS
        && !name.starts_with(['-', '/', '.']) && !name.ends_with(['/', '.']) && !name.ends_with(".lock")
        && !name.contains("..") && !name.contains("//") && !name.contains("/.") && !name.contains(".lock/") && !name.contains("@{")
        && name != "@"
        && !name.chars().any(|c| c.is_whitespace() || c.is_control() || "~^:?*[\\".contains(c))
}

/// The graph rules: not empty, at most six steps, valid unique ids, no self-dependency, no repeated or unknown
/// parent, `shared_branch` only with exactly one parent, and no cycle.
pub fn validate(p: &MissionPipeline) -> Result<(), String> {
    if p.repo.chars().any(|c| c == '\n' || c == '\r') { return Err("repo no puede contener saltos de línea".to_owned()); }
    if !safe_branch(&p.base_branch) {
        return Err(format!("base_branch «{}» no es un nombre de rama git válido (sin espacios, «..», «~^:?*[\\», ni empezar con «-»)", p.base_branch.chars().take(40).collect::<String>().escape_debug()));
    }
    if p.steps.is_empty() { return Err("el pipeline no tiene pasos".to_owned()); }
    if p.steps.len() > MAX_STEPS { return Err(format!("el pipeline tiene {} pasos; el máximo es {MAX_STEPS}", p.steps.len())); }
    let mut seen = BTreeSet::new();
    for s in &p.steps {
        if !valid_step_id(&s.step_id) { return Err(format!("step_id «{}» no es válido: de 1 a 32 caracteres entre a-z, 0-9, «_» y «-»", s.step_id.chars().take(40).collect::<String>())); }
        if !seen.insert(s.step_id.as_str()) { return Err(format!("el step_id «{}» está duplicado", s.step_id)); }
    }
    for s in &p.steps {
        if s.depends_on.iter().any(|d| *d == s.step_id) { return Err(format!("el paso «{}» depende de sí mismo", s.step_id)); }
        let orphans: Vec<&String> = s.depends_on.iter().filter(|d| !seen.contains(d.as_str())).collect();
        if !orphans.is_empty() { return Err(format!("el paso «{}» depende de {} que no existe(n) en el pipeline", s.step_id, names(orphans))); }
        let unique: BTreeSet<&String> = s.depends_on.iter().collect();
        if unique.len() != s.depends_on.len() { return Err(format!("el paso «{}» repite una dependencia en depends_on", s.step_id)); }
        if s.worktree_mode == WorktreeMode::SharedBranch && s.depends_on.len() != 1 {
            return Err(format!("el paso «{}» usa shared_branch pero tiene {} padres; continúa la rama de un único padre (usa fresh_worktree si no)", s.step_id, s.depends_on.len()));
        }
    }
    topological_order(p).map(|_| ())
}

/// Steps in an order where every step comes after its parents (ties keep the declared order). A cycle is an error
/// naming the steps involved.
pub fn topological_order(p: &MissionPipeline) -> Result<Vec<String>, String> {
    let mut done: BTreeSet<&str> = BTreeSet::new();
    let mut order: Vec<String> = Vec::with_capacity(p.steps.len());
    while order.len() < p.steps.len() {
        let next = p.steps.iter().find(|s| !done.contains(s.step_id.as_str()) && s.depends_on.iter().all(|d| done.contains(d.as_str())));
        match next {
            Some(s) => { done.insert(&s.step_id); order.push(s.step_id.clone()); }
            None => {
                let rest = p.steps.iter().filter(|s| !done.contains(s.step_id.as_str())).map(|s| s.step_id.as_str());
                return Err(format!("el grafo tiene un ciclo entre los pasos {}", names(rest)));
            }
        }
    }
    Ok(order)
}

/// Pending steps whose parents are all done, in declared order. Empty unless the pipeline is `running`: a paused,
/// cancelled or unapproved pipeline launches nothing, and a failed parent never reaches `done`.
pub fn ready_steps(p: &MissionPipeline) -> Vec<&PipelineStep> {
    if p.status != PipelineStatus::Running { return Vec::new(); }
    let done: BTreeSet<&str> = p.steps.iter().filter(|s| s.status == StepStatus::Done).map(|s| s.step_id.as_str()).collect();
    p.steps.iter().filter(|s| s.status == StepStatus::Pending && s.depends_on.iter().all(|d| done.contains(d.as_str()))).collect()
}

/// Steps a coordinator must re-check against the real world after a restart (their mission may have ended meanwhile).
pub fn needs_recheck(p: &MissionPipeline) -> Vec<&str> {
    p.steps.iter().filter(|s| matches!(s.status, StepStatus::Running | StepStatus::WaitingGate)).map(|s| s.step_id.as_str()).collect()
}

fn cut(text: &str, max: usize) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max { flat } else { format!("{}…", flat.chars().take(max.saturating_sub(1)).collect::<String>()) }
}

/// The graph as compact text for the single confirmation card: one line per step in execution order (agent, model,
/// gate, worktree, what it waits for, its objective and its constraints, as far as the agent receives them). Bounded in size.
pub fn render_graph(p: &MissionPipeline) -> String {
    let order = topological_order(p).unwrap_or_else(|_| p.steps.iter().map(|s| s.step_id.clone()).collect());
    let mut out = format!("Pipeline {} de {} pasos sobre {} (base {})", cut(&p.id, 40), p.steps.len(), cut(&p.repo, 120), cut(&p.base_branch, 60));
    for (n, id) in order.iter().enumerate() {
        let Some(s) = p.step(id) else { continue };
        let model = [s.model.as_deref(), s.effort.as_deref(), s.profile.as_deref()].into_iter().flatten().collect::<Vec<_>>().join("/");
        let after = if s.depends_on.is_empty() { "inicio".to_owned() } else { format!("tras {}", s.depends_on.join(", ")) };
        let objective = cut(&s.objective, TASK_CHARS);
        let constraints = if s.constraints.is_empty() { String::new() } else {
            let room = TASK_CHARS.saturating_sub(objective.chars().count());
            format!(" · restricciones: {}", cut(&s.constraints.join("; "), room.max(MAX_CONSTRAINT_CHARS)))
        };
        out.push_str(&format!("\n{}. {} · {}{} · gate {} · {} · {} · {}{constraints}",
            n + 1, s.step_id, s.program, if model.is_empty() { String::new() } else { format!(" ({model})") }, s.gate.as_str(), s.worktree_mode.as_str(), after, objective));
    }
    if out.chars().count() > MAX_RENDER_CHARS { out = format!("{}…", out.chars().take(MAX_RENDER_CHARS - 1).collect::<String>()); }
    out
}

// ---- State machine ---------------------------------------------------------------------------------------------

/// The user's confirmation: `pending_approval` → `running`.
pub fn approve(p: &mut MissionPipeline) -> Result<(), String> {
    if p.status != PipelineStatus::PendingApproval { return Err("el pipeline ya no espera aprobación".to_owned()); }
    p.status = PipelineStatus::Running;
    Ok(())
}

/// Pauses a running pipeline and says why (a pause of the caller's own, not a gate's).
pub fn pause(p: &mut MissionPipeline, reason: &str) -> Result<(), String> { pause_for(p, reason, PauseCause::Manual) }

/// Like `pause`, recording what caused it.
pub fn pause_for(p: &mut MissionPipeline, reason: &str, cause: PauseCause) -> Result<(), String> {
    if p.status != PipelineStatus::Running { return Err("solo un pipeline en ejecución puede pausarse".to_owned()); }
    p.status = PipelineStatus::Paused;
    p.pause_reason = Some(cut(reason, 300));
    p.pause_cause = Some(cause);
    Ok(())
}

/// The first step (declared order) that reached its `require_user_approval` gate and still waits for the user.
pub fn pending_gate(p: &MissionPipeline) -> Option<&str> {
    p.steps.iter().find(|s| s.status == StepStatus::WaitingGate && s.gate == Gate::RequireUserApproval).map(|s| s.step_id.as_str())
}

/// A pipeline about to run while some step still waits at its approval gate pauses on that gate: one confirmation
/// never confirms another step's gate.
fn pause_on_pending_gate(p: &mut MissionPipeline) {
    if p.status != PipelineStatus::Running { return; }
    if let Some(step) = pending_gate(p).map(str::to_owned) {
        p.status = PipelineStatus::Paused;
        p.pause_reason = Some(format!("el paso «{step}» espera tu confirmación"));
        p.pause_cause = Some(PauseCause::Gate(step));
    }
}

/// `paused` → `running` (or paused again on the approval gate some step still waits at). A failed step keeps the
/// pipeline from being resumed: its dependents would never be ready.
pub fn resume(p: &mut MissionPipeline) -> Result<(), String> {
    if p.status != PipelineStatus::Paused { return Err("solo un pipeline pausado puede reanudarse".to_owned()); }
    if let Some(s) = p.steps.iter().find(|s| s.status == StepStatus::Failed) {
        return Err(format!("el paso «{}» falló; cancela el pipeline o rehaz ese paso antes de reanudar", s.step_id));
    }
    p.status = PipelineStatus::Running;
    p.pause_reason = None;
    p.pause_cause = None;
    pause_on_pending_gate(p);
    Ok(())
}

/// `pending` → `running` for a step that is ready, remembering the mission that runs it.
pub fn mark_running(p: &mut MissionPipeline, step_id: &str, mission_id: &str) -> Result<(), String> {
    if !ready_steps(p).iter().any(|s| s.step_id == step_id) {
        return Err(format!("el paso «{step_id}» no está listo: el pipeline debe estar en ejecución y sus padres terminados"));
    }
    let s = p.step_mut(step_id)?;
    s.status = StepStatus::Running;
    s.mission_id = Some(mission_id.to_owned());
    Ok(())
}

/// `running` → `waiting_gate`. A step whose gate is `require_user_approval` also pauses the pipeline until the user confirms.
pub fn mark_waiting_gate(p: &mut MissionPipeline, step_id: &str) -> Result<(), String> {
    let s = p.step_mut(step_id)?;
    if s.status != StepStatus::Running { return Err(format!("el paso «{step_id}» no está en ejecución")); }
    s.status = StepStatus::WaitingGate;
    if s.gate == Gate::RequireUserApproval && p.status == PipelineStatus::Running {
        p.status = PipelineStatus::Paused;
        p.pause_reason = Some(format!("el paso «{step_id}» espera tu confirmación"));
        p.pause_cause = Some(PauseCause::Gate(step_id.to_owned()));
    }
    Ok(())
}

/// `running` or `waiting_gate` → `done`. When the last step is done the pipeline is `completed`; confirming the
/// `require_user_approval` gate of the step that paused the pipeline resumes it (unless another step failed, or another step still waits at its own approval gate: then it pauses on that one). A pause
/// that gate did not cause is left alone, and a final pipeline keeps its status (the step is still recorded).
pub fn mark_done(p: &mut MissionPipeline, step_id: &str) -> Result<(), String> {
    let caused_by_gate = p.pause_cause == Some(PauseCause::Gate(step_id.to_owned()));
    let s = p.step_mut(step_id)?;
    if !matches!(s.status, StepStatus::Running | StepStatus::WaitingGate) { return Err(format!("el paso «{step_id}» no está en ejecución")); }
    let own_gate_pause = s.status == StepStatus::WaitingGate && s.gate == Gate::RequireUserApproval && caused_by_gate;
    s.status = StepStatus::Done;
    if p.status.is_final() { return Ok(()); }
    if p.steps.iter().all(|s| s.status == StepStatus::Done) {
        p.status = PipelineStatus::Completed;
        p.pause_reason = None;
        p.pause_cause = None;
    } else if own_gate_pause && p.status == PipelineStatus::Paused && !p.steps.iter().any(|s| s.status == StepStatus::Failed) {
        p.status = PipelineStatus::Running;
        p.pause_reason = None;
        p.pause_cause = None;
        pause_on_pending_gate(p);
    }
    Ok(())
}

/// `running` or `waiting_gate` → `failed`; the pipeline pauses and the step's dependents never become ready.
pub fn mark_failed(p: &mut MissionPipeline, step_id: &str, reason: &str) -> Result<(), String> {
    let s = p.step_mut(step_id)?;
    if !matches!(s.status, StepStatus::Running | StepStatus::WaitingGate) { return Err(format!("el paso «{step_id}» no está en ejecución")); }
    s.status = StepStatus::Failed;
    if !p.status.is_final() {
        p.status = PipelineStatus::Paused;
        p.pause_reason = Some(format!("el paso «{step_id}» falló: {}", cut(reason, 200)));
        p.pause_cause = Some(PauseCause::Failure);
    }
    Ok(())
}

/// A step that ended leaving uncommitted changes: the same as a failure, with that reason.
pub fn mark_dirty(p: &mut MissionPipeline, step_id: &str) -> Result<(), String> {
    mark_failed(p, step_id, "terminó con cambios sin commitear")
}

/// Cancels a pipeline that is not final: pending steps are skipped; running ones keep their state for whoever stops their missions.
pub fn cancel(p: &mut MissionPipeline) -> Result<(), String> {
    if p.status.is_final() { return Err("el pipeline ya terminó".to_owned()); }
    for s in p.steps.iter_mut().filter(|s| s.status == StepStatus::Pending) { s.status = StepStatus::Skipped; }
    p.status = PipelineStatus::Cancelled;
    p.pause_reason = None;
    p.pause_cause = None;
    Ok(())
}

/// Restart safety: a pipeline that was running with a step in flight (running or at its gate) becomes `paused` (the mission may have ended or
/// not; a coordinator must look before anything else is launched). Returns whether it changed.
pub fn pause_after_restart(p: &mut MissionPipeline) -> bool {
    if p.status != PipelineStatus::Running || needs_recheck(p).is_empty() { return false; }
    let reason = format!("AETHER se reinició con {} en ejecución; revisa su estado antes de reanudar", names(needs_recheck(p)));
    p.status = PipelineStatus::Paused;
    p.pause_reason = Some(reason);
    p.pause_cause = Some(PauseCause::Restart);
    true
}

mod coordinator;
mod tools;
pub(in crate::aether) use coordinator::State;
pub(in crate::aether) use tools::PipelineOp;

#[cfg(test)]
mod tests;
