//! The pipeline tools (C4 S4, S5, S6, S8): `dispatch_pipeline`, `pipeline_status`, `pipeline_resume` and `pipeline_cancel`.
//!
//! A graph is parsed and validated before anything is asked (S6), then one confirmation shows all of it (S4); the
//! model's call never starts anything on its own, whatever the autonomy switches say. Resuming and cancelling ask too.
//! A pipeline never pushes or merges, and cancelling never stops a running mission.
use std::path::Path;

use serde_json::{json, Value};

use super::{self as pl, MissionPipeline, PauseCause, PipelineStatus, StepStatus};
use crate::aether::dispatch::tools::new_shortid;
use crate::aether::protocol::Call;
use crate::aether::{workspace, Aether, Op, ToolOutcome};
use crate::assistant::actions::launch;
use crate::assistant::clean;

const NO_PUSH: &str = "el pipeline nunca hace push ni merge";
const STATUS_BYTES: usize = 8_000;
const STATUS_PIPELINES: usize = 8;

/// The tools' schema, added to a turn's prompt only when it is about a chain of missions or one is open (the rules'
/// own text sits at its size budget, and an unrelated turn pays nothing for this feature).
const GUIDE: &str = "
PIPELINES (chains of missions, at most 6 steps, no cycles):
{\"tool\":\"dispatch_pipeline\",\"args\":{\"repo\":\"absolute path of a git repository under a working root\",\"base_branch\":\"existing local branch\",\"steps\":[{\"step_id\":\"a-z 0-9 _ -\",\"depends_on\":[\"step_id\"],\"program\":\"claude|codex|opencode|agy|gentle-shell\",\"objective\":\"required\",\"model\":\"optional\",\"effort\":\"optional\",\"profile\":\"optional\",\"constraints\":[\"optional\"],\"worktree_mode\":\"fresh_worktree (default)|shared_branch (one parent, continues its branch)\",\"gate\":\"on_clean_commit (default)|on_verify_pass|require_user_approval\"}]}}   (Radar shows the whole graph in one card and always asks; no other keys are accepted; it never pushes or merges)
{\"tool\":\"pipeline_status\",\"args\":{\"id\":\"optional\"}}   (read-only)
{\"tool\":\"pipeline_resume\",\"args\":{\"id\":\"…\"}}   (asks; a pipeline paused at a require_user_approval gate resumes when the user confirms it; a failed step must be fixed or cancelled)
{\"tool\":\"pipeline_cancel\",\"args\":{\"id\":\"…\"}}   (asks; running missions keep going: stop_agent stops them)
";

/// Words that say the user wants missions chained.
const CHAIN_WORDS: [&str; 8] = ["pipeline", "encaden", "en cadena", "cadena de misiones", "tras otro", "tras otra", "uno despu", "dispatch_pipeline"];

/// What a confirmed pipeline operation does.
#[derive(Clone)]
pub(in crate::aether) enum PipelineOp {
    Start(MissionPipeline),
    /// `gate`: the `require_user_approval` step whose confirmation this resume is.
    Resume { id: String, gate: Option<String> },
    Cancel { id: String },
}

impl PipelineOp {
    pub(in crate::aether) fn kind(&self) -> &'static str {
        match self { Self::Start(_) => "aether_pipeline", Self::Resume { .. } => "aether_pipeline_resume", Self::Cancel { .. } => "aether_pipeline_cancel" }
    }
    pub(in crate::aether) fn target(&self) -> String {
        match self { Self::Start(p) => format!("{} | {}", p.repo, p.id), Self::Resume { id, .. } | Self::Cancel { id } => id.clone() }
    }
    pub(in crate::aether) fn summary(&self) -> String {
        match self {
            Self::Start(p) => format!("iniciar el pipeline {} de {} pasos sobre {} (base {}); {NO_PUSH}", p.id, p.steps.len(), clean(&p.repo, 200), clean(&p.base_branch, 60)),
            Self::Resume { id, gate: Some(step) } => format!("confirmar la compuerta del paso «{step}» del pipeline {id} y reanudarlo: se lanzarán los pasos que dependen de él; {NO_PUSH}"),
            Self::Resume { id, gate: None } => format!("reanudar el pipeline {id}: seguirá con los pasos listos; {NO_PUSH}"),
            Self::Cancel { id } => format!("cancelar el pipeline {id}: los pasos pendientes se omiten; las misiones que ya corren NO se detienen (para eso, stop_agent)"),
        }
    }
    /// Under the sentence of the card: the whole graph, steps and agents, models, gates and edges.
    pub(in crate::aether) fn details(&self) -> String {
        match self { Self::Start(p) => format!("\n{}\n({NO_PUSH}: integrar o publicar lo decides tú, con tu propia confirmación)", pl::render_graph(p)), _ => String::new() }
    }
}

impl Aether {
    /// `dispatch_pipeline`: validated first (a refusal is a message, no card and no audit row), then always one question.
    pub(in crate::aether) fn dispatch_pipeline_tool(&self, call: &Call) -> ToolOutcome {
        const TOOL: &str = "dispatch_pipeline";
        let pipeline = match pl::parse_pipeline(&call.args, &new_shortid(), crate::collector::now_ms()) { Ok(p) => p, Err(why) => return self.refuse(TOOL, &why) };
        if !crate::assistant::actions::is_literal_absolute_path(&pipeline.repo) {
            return self.refuse(TOOL, "indica el repositorio por su ruta completa, sin «..»");
        }
        let repo = Path::new(&pipeline.repo);
        if let Err(why) = self.mission_repo_allowed(repo) { return self.refuse(TOOL, &format!("{why}; elige un repositorio dentro de una raíz o añade la carpeta con add_root")); }
        if let Err(why) = workspace::is_repo_root(&*self.runner, repo) { return self.refuse(TOOL, &why); }
        let base = format!("refs/heads/{}", pipeline.base_branch);
        if !matches!(self.runner.run("git", &["rev-parse".into(), "--verify".into(), "--quiet".into(), base], repo), Ok((0, _))) {
            return self.refuse(TOOL, &format!("la rama base «{}» no existe como rama local en ese repositorio (una etiqueta o una rama remota no sirve)", clean(&pipeline.base_branch, 60)));
        }
        let Some(term) = self.assistant.terminals() else { return self.refuse(TOOL, "no hay conexión con las terminales de Radar: abre Radar (o reinícialo) e inténtalo de nuevo") };
        if let Some(why) = term.spawn_refusal() { return self.refuse(TOOL, &format!("{why}: reinicia aether-tui e inténtalo de nuevo")); }
        let Ok(programs) = term.programs() else { return self.refuse(TOOL, "no se pudo consultar los programas del host de terminales; reinicia Radar e inténtalo de nuevo") };
        for step in &pipeline.steps {
            if !programs.iter().any(|p| p.id == step.program && p.available) {
                return self.refuse(TOOL, &format!("paso «{}»: el programa «{}» no está disponible en este equipo", step.step_id, clean(&step.program, 40)));
            }
            let checked = launch::validate(&step.program, step.model.as_deref().unwrap_or(""), step.effort.as_deref().unwrap_or(""), step.profile.as_deref().unwrap_or(""))
                .and_then(|options| self.check_profile(options.profile.as_deref()));
            if let Err(why) = checked { return self.refuse(TOOL, &format!("paso «{}»: {why}", step.step_id)); }
        }
        // Always asked, whatever the autonomy switches say: it is never put through the routine path of a mission.
        self.ask_op(Op::Pipeline(Box::new(PipelineOp::Start(pipeline))), vec![])
    }

    /// `pipeline_status` (read-only): the active pipelines, or the one named, as bounded JSON.
    pub(in crate::aether) fn pipeline_status_tool(&self, call: &Call, budget: usize) -> ToolOutcome {
        const TOOL: &str = "pipeline_status";
        let Some(memory) = self.assistant.memory() else { return self.refuse(TOOL, "no hay base de datos; los pipelines no están disponibles") };
        let id = call.text("id");
        let pipelines = if id.is_empty() { memory.pipelines_active() } else { memory.pipeline_load(&id).and_then(|p| p.map(|p| vec![p]).ok_or_else(|| crate::persistence::pipelines::NOT_FOUND.to_owned())) };
        let pipelines = match pipelines { Ok(p) => p, Err(why) => return self.refuse(TOOL, &why) };
        let known: Vec<String> = self.missions.lock().unwrap().iter().map(|m| m.request.id.clone()).collect();
        let limit = budget.min(STATUS_BYTES);
        let mut shown: Vec<Value> = Vec::new();
        let mut cut = false;
        for p in pipelines.iter().take(STATUS_PIPELINES) {
            shown.push(status_json(p, &known));
            if json!({ "pipelines": shown }).to_string().len() > limit && shown.len() > 1 { shown.pop(); cut = true; break; }
        }
        cut |= pipelines.len() > shown.len();
        let text = json!({ "pipelines": shown, "truncated": cut, "note": "datos de solo lectura; el pipeline nunca hace push ni merge" }).to_string();
        ToolOutcome::Result(text)
    }

    /// `pipeline_resume`: asks first. A gate pause is lifted by confirming that step; anything else by `resume`.
    pub(in crate::aether) fn pipeline_resume_tool(&self, call: &Call) -> ToolOutcome {
        const TOOL: &str = "pipeline_resume";
        let p = match self.stored_pipeline(call) { Ok(p) => p, Err(why) => return self.refuse(TOOL, &why) };
        match self.resume_plan(&p) {
            Ok(gate) => self.ask_op(Op::Pipeline(Box::new(PipelineOp::Resume { id: p.id, gate })), vec![]),
            Err(why) => self.refuse(TOOL, &why),
        }
    }

    /// `pipeline_cancel`: asks first.
    pub(in crate::aether) fn pipeline_cancel_tool(&self, call: &Call) -> ToolOutcome {
        const TOOL: &str = "pipeline_cancel";
        let p = match self.stored_pipeline(call) { Ok(p) => p, Err(why) => return self.refuse(TOOL, &why) };
        if p.status.is_final() { return self.refuse(TOOL, &format!("el pipeline {} ya terminó ({})", p.id, p.status.as_str())); }
        self.ask_op(Op::Pipeline(Box::new(PipelineOp::Cancel { id: p.id })), vec![])
    }

    fn stored_pipeline(&self, call: &Call) -> Result<MissionPipeline, String> {
        let memory = self.assistant.memory().ok_or_else(|| "no hay base de datos; los pipelines no están disponibles".to_owned())?;
        let id = call.text("id");
        if id.is_empty() { return Err("indica el id del pipeline".to_owned()); }
        memory.pipeline_load(&id)?.ok_or_else(|| crate::persistence::pipelines::NOT_FOUND.to_owned())
    }

    /// Whether the pipeline can be resumed now, and which gate step the resume confirms. A step that was in flight when
    /// AETHER restarted is never relaunched silently: the user is told which one and offered the cancel.
    fn resume_plan(&self, p: &MissionPipeline) -> Result<Option<String>, String> {
        if p.status != PipelineStatus::Paused { return Err(format!("el pipeline {} está {}; solo un pipeline pausado puede reanudarse", p.id, p.status.as_str())); }
        let mut probe = p.clone();
        let gate = match &p.pause_cause {
            Some(PauseCause::Gate(step)) if p.step(step).is_some_and(|s| s.status == StepStatus::WaitingGate) => Some(step.clone()),
            _ => None,
        };
        if gate.is_none() {
            pl::resume(&mut probe).map_err(|why| format!("{why} (para cancelarlo, pipeline_cancel)"))?;
        } else if let Some(failed) = p.steps.iter().find(|s| s.status == StepStatus::Failed) {
            return Err(format!("el paso «{}» falló; arréglalo o cancela el pipeline (pipeline_cancel) antes de reanudar", failed.step_id));
        }
        let missions = self.missions.lock().unwrap();
        let stuck = p.steps.iter().find(|s| match s.status {
            StepStatus::Running => !s.mission_id.as_deref().is_some_and(|id| missions.iter().any(|m| m.request.id == id)),
            // A step at its approval gate waits for the user, and a verification in flight ends by itself: neither is a restart.
            StepStatus::WaitingGate => s.gate != pl::Gate::RequireUserApproval && !self.pipelines.is_verifying(&p.id, &s.step_id),
            _ => false,
        });
        if let Some(step) = stuck {
            return Err(format!(
                "el paso «{}» estaba en curso cuando AETHER se reinició y no sé cómo terminó su misión; no lo relanzo solo. Dile al usuario cuál es y ofrécele cancelar el pipeline (pipeline_cancel) o revisar esa misión a mano",
                step.step_id,
            ));
        }
        Ok(gate)
    }

    /// After the user's yes (inside `run_op`, so the audit row already exists).
    pub(in crate::aether) fn run_pipeline_op(&self, op: &PipelineOp, memory: &crate::persistence::Memory) -> Result<String, String> {
        let now = crate::collector::now_ms();
        match op {
            PipelineOp::Start(p) => {
                self.mission_repo_allowed(Path::new(&p.repo))?;
                let mut approved = p.clone();
                pl::approve(&mut approved)?;
                // Under the coordinator's lock: the tick of another mission would move it before it has its chat.
                let held = self.pipelines.hold();
                memory.pipeline_create(&approved, "aether", now)?;
                self.bind_pipeline(&approved);
                drop(held);
                self.pipeline_tick();
                Ok(format!("Pipeline {} iniciado. {} {NO_PUSH}.", p.id, self.launched_text(memory, &p.id)))
            }
            PipelineOp::Resume { id, .. } => {
                // Load-modify-save under the coordinator's lock: a verification storing its outcome never interleaves.
                let held = self.pipelines.hold();
                let mut p = memory.pipeline_load(id)?.ok_or_else(|| crate::persistence::pipelines::NOT_FOUND.to_owned())?;
                match self.resume_plan(&p)? {
                    Some(step) => pl::mark_done(&mut p, &step)?,
                    None => pl::resume(&mut p)?,
                }
                memory.pipeline_update(&p, "aether", now)?;
                self.bind_pipeline(&p);
                drop(held);
                self.pipeline_tick();
                Ok(format!("Pipeline {id} reanudado. {} {NO_PUSH}.", self.launched_text(memory, id)))
            }
            PipelineOp::Cancel { id } => {
                let p = { let _held = self.pipelines.hold(); memory.pipeline_cancel(id, "aether", now)? };
                self.pipelines.chats().remove(id);
                let running: Vec<String> = p.steps.iter().filter(|s| s.status == StepStatus::Running).map(|s| format!("«{}»", s.step_id)).collect();
                Ok(if running.is_empty() { format!("Pipeline {id} cancelado: los pasos pendientes se omitieron.") } else {
                    format!("Pipeline {id} cancelado: los pasos pendientes se omitieron, pero no detuve las misiones de {} que ya corren; para pararlas usa stop_agent.", running.join(", "))
                })
            }
        }
    }

    fn launched_text(&self, memory: &crate::persistence::Memory, id: &str) -> String {
        let Ok(Some(p)) = memory.pipeline_load(id) else { return String::new() };
        let running: Vec<String> = p.steps.iter().filter(|s| s.status == StepStatus::Running).map(|s| format!("«{}»", s.step_id)).collect();
        let state = match (&p.status, &p.pause_reason) { (PipelineStatus::Paused, Some(why)) => format!(" En pausa: {why}."), (status, _) => format!(" Estado: {}.", status.as_str()) };
        if running.is_empty() { format!("No hay pasos en ejecución.{state}") } else { format!("En ejecución: {}.{state}", running.join(", ")) }
    }

    /// The pipeline tools' schema for this turn: when the user speaks of chaining missions or a pipeline is open.
    pub(in crate::aether) fn pipeline_prompt(&self, user: &str) -> &'static str {
        let lower = user.to_lowercase();
        let open = || self.assistant.memory().and_then(|m| m.pipelines_active().ok()).is_some_and(|p| !p.is_empty());
        if CHAIN_WORDS.iter().any(|w| lower.contains(w)) || lower.contains("pipeline_") || open() { GUIDE } else { "" }
    }

    /// Restart safety (S8): called once where the engine is built over a Memory. A pipeline that had a step in flight is
    /// paused and nothing is launched; the user resumes or cancels it.
    pub(in crate::aether) fn recover_pipelines(&self) {
        if let Some(memory) = self.assistant.memory() { let _ = memory.pipelines_recover_after_restart("restart", crate::collector::now_ms()); }
    }
}

fn status_json(p: &MissionPipeline, known: &[String]) -> Value {
    let steps: Vec<Value> = p.steps.iter().map(|s| json!({
        "stepId": s.step_id, "status": s.status.as_str(), "program": s.program, "gate": s.gate.as_str(), "dependsOn": s.depends_on,
        "missionId": s.mission_id,
        "missionKnown": s.mission_id.as_ref().map(|id| known.contains(id)),
    })).collect();
    json!({
        "id": p.id, "repo": clean(&p.repo, 160), "baseBranch": p.base_branch, "status": p.status.as_str(),
        "pauseReason": p.pause_reason.as_deref().map(|r| clean(r, 200)), "pauseCause": p.pause_cause.as_ref().map(PauseCause::encode), "steps": steps,
    })
}
