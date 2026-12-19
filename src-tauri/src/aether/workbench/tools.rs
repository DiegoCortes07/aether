//! The workbench tools: `workbench_start`, `workbench_limits`, `workbench_resume`, `workbench_pause`, `workbench_cancel`,
//! `workbench_status` and `workbench_report`.
//!
//! Starting asks ONE confirmation whose card says how much independence AETHER gets (the limits, in the user's words) and
//! how to change it; the encargo is stored as `pending_approval` before the question so a «cámbialo a 10 iteraciones» can
//! revise it. After the yes AETHER never asks again: the encargo is meant for a user who is asleep. Resuming and changing
//! the limits of a running encargo ask too; pausing and cancelling only stop things and never ask. Nothing here pushes or merges.
use std::path::Path;

use serde_json::{json, Value};

use super::{self as wb, Area, EntryKind, Kind, Limits, Status, Workbench};
use crate::aether::dispatch::tools::new_shortid;
use crate::aether::protocol::Call;
use crate::aether::{workspace, Aether, Op, ToolOutcome};
use crate::assistant::clean;
use crate::model::Agent;
use crate::persistence::Memory;

const NO_PUSH: &str = "el encargo nunca hace push ni merge";
const STATUS_BYTES: usize = 8_000;
const STATUS_ENCARGOS: usize = 8;
const STATUS_ENTRIES: usize = 5;
const REPORT_BYTES: usize = 12_000;
const NO_READINGS_WARNING: &str = "Ojo: ahora no puedo leer la cuota de ninguna suscripción; con tu tope de cuota el encargo se pausará en su primer lanzamiento.";
const ORIGIN: &str = "aether";

/// The tools' schema, added to a turn's prompt only when it is about leaving agents working or an encargo is open (the
/// rules' own text sits at its size budget, and an unrelated turn pays nothing for this feature).
const GUIDE: &str = "
WORKBENCH (encargos: AETHER keeps launching agent missions one at a time after this turn ends, reviews each result, notes proposals and tests, and stops only when the encargo is met or at the limits the user chose):
{\"tool\":\"workbench_start\",\"args\":{\"repo\":\"absolute path of a git repository under a working root\",\"base_branch\":\"existing local branch\",\"objective\":\"required\",\"kind\":\"mejora (open improvement: keep reviewing, improving, adding and testing)|objetivo (a concrete goal, e.g. a copy of a program)\",\"limits\":\"the user's OWN words about independence, e.g. 10 iteraciones, solo rendimiento y documentación, no gastes el 20% de las cuotas, sin pasarte del 70% de uso, durante 8 horas, modo YOLO; omit for the defaults (5 iteraciones, 80% de uso)\",\"plan\":[\"optional steps\"]}}   (Radar shows one card with the independence AETHER gets and how to change it; ALWAYS tell the user those limits and that they can choose them; during the encargo AETHER never asks again; it never pushes or merges)
{\"tool\":\"workbench_limits\",\"args\":{\"id\":\"…\",\"limits\":\"the user's new words, e.g. no gastes el 20% de las cuotas\"}}   (changes the limits of an encargo; a running one asks first)
{\"tool\":\"workbench_resume\",\"args\":{\"id\":\"…\"}}   (asks; resumes a paused encargo)
{\"tool\":\"workbench_pause\",\"args\":{\"id\":\"optional\"}}   (pauses at once; a running mission keeps going)
{\"tool\":\"workbench_cancel\",\"args\":{\"id\":\"optional\"}}   (ends the encargo at once; a running mission keeps going: stop_agent stops it)
{\"tool\":\"workbench_status\",\"args\":{\"id\":\"optional\"}}   (read-only)
{\"tool\":\"workbench_report\",\"args\":{\"id\":\"optional\"}}   (read-only: the report with the work done and the improvement proposals)
";

/// Words that say the user wants agents left working on their own.
const WORDS: [&str; 17] = [
    "encargo", "toda la noche", "mientras duermo", "deja agentes", "dejar agentes", "deja trabajando", "dejar trabajando", "agentes trabajando",
    "yolo", "mesa de trabajo", "workbench", "iterar", "iteraciones", "no gastes el", "sin pasarte", "durante la noche", "overnight",
];

/// What a confirmed workbench operation does.
#[derive(Clone)]
pub(in crate::aether) enum WorkbenchOp {
    /// `card`: what the user reads (limits included) when the encargo is asked.
    Start { id: String, card: String },
    Limits { id: String, limits: Limits, card: String },
    Resume { id: String, card: String },
}

impl WorkbenchOp {
    pub(in crate::aether) fn kind(&self) -> &'static str {
        match self { Self::Start { .. } => "aether_workbench", Self::Limits { .. } => "aether_workbench_limits", Self::Resume { .. } => "aether_workbench_resume" }
    }
    pub(in crate::aether) fn target(&self) -> String {
        match self { Self::Start { id, .. } | Self::Limits { id, .. } | Self::Resume { id, .. } => id.clone() }
    }
    pub(in crate::aether) fn summary(&self) -> String {
        match self {
            Self::Start { id, card } => format!("iniciar el encargo {id}: AETHER trabajará solo, sin volver a preguntarte, hasta cumplirlo o llegar a sus límites; {NO_PUSH}. {}", independence(card)),
            Self::Limits { id, limits, .. } => format!("cambiar los límites del encargo {id} a: {}", wb::describe(limits)),
            Self::Resume { id, .. } => format!("reanudar el encargo {id}: seguirá lanzando misiones sin volver a preguntarte; {NO_PUSH}"),
        }
    }
    /// Under the sentence of the card: the whole encargo with its limits and how to change them.
    pub(in crate::aether) fn details(&self) -> String {
        match self { Self::Start { card, .. } | Self::Limits { card, .. } | Self::Resume { card, .. } => format!("\n{card}") }
    }
}

/// The «Independencia de AETHER» line of a card, for the spoken question.
fn independence(card: &str) -> String {
    card.lines().find(|l| l.starts_with("Independencia de AETHER")).unwrap_or_default().to_owned()
}

impl Aether {
    /// `workbench_start`: validated first (a refusal is a message), stored as `pending_approval`, then always one question.
    pub(in crate::aether) fn workbench_start_tool(&self, call: &Call) -> ToolOutcome {
        const TOOL: &str = "workbench_start";
        let Some(memory) = self.assistant.memory() else { return self.refuse(TOOL, "no hay base de datos; los encargos no están disponibles") };
        let repo = call.text("repo");
        if !crate::assistant::actions::is_literal_absolute_path(&repo) { return self.refuse(TOOL, "indica el repositorio por su ruta completa, sin «..»"); }
        let repo_path = Path::new(&repo);
        if let Err(why) = self.mission_repo_allowed(repo_path) { return self.refuse(TOOL, &format!("{why}; elige un repositorio dentro de una raíz o añade la carpeta con add_root")); }
        if let Err(why) = workspace::is_repo_root(&*self.runner, repo_path) { return self.refuse(TOOL, &why); }
        let base = call.text("base_branch");
        if base.is_empty() { return self.refuse(TOOL, "indica la rama base del repositorio (base_branch)"); }
        let reference = format!("refs/heads/{base}");
        if !matches!(self.runner.run("git", &["rev-parse".into(), "--verify".into(), "--quiet".into(), reference], repo_path), Ok((0, _))) {
            return self.refuse(TOOL, &format!("la rama base «{}» no existe como rama local en ese repositorio", clean(&base, 60)));
        }
        let kind = match call.text("kind") { k if k.is_empty() => Kind::Improve, k => match Kind::parse(&k) { Some(kind) => kind, None => return self.refuse(TOOL, &format!("«kind» debe ser {}", Kind::words())) } };
        let limits = match call.text("limits") {
            text if text.is_empty() => Limits::default(),
            text => match wb::parse_limits(&text, &Limits::default()) { Ok(l) => l, Err(why) => return self.refuse(TOOL, &why) },
        };
        let plan: Vec<String> = call.args.get("plan").and_then(Value::as_array).map(|l| l.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default();
        let Some(term) = self.assistant.terminals() else { return self.refuse(TOOL, "no hay conexión con las terminales de Radar: abre Radar (o reinícialo) e inténtalo de nuevo") };
        if let Some(why) = term.spawn_refusal() { return self.refuse(TOOL, &format!("{why}: reinicia aether-tui e inténtalo de nuevo")); }
        let now = crate::collector::now_ms();
        let w = match Workbench::new(&new_shortid(), self.conversation_key(), &repo, &base, &call.text("objective"), kind, limits, &plan, now) {
            Ok(w) => w,
            Err(why) => return self.refuse(TOOL, &why),
        };
        {
            let _held = self.workbenches.hold();
            // An encargo that was asked and never answered gives way to this one.
            for mut stale in memory.workbenches_active().unwrap_or_default().into_iter().filter(|s| s.status == Status::PendingApproval && s.conversation == w.conversation) {
                if stale.cancel().is_ok() { self.store(&memory, &stale); }
            }
            if let Err(why) = memory.workbench_create(&w, ORIGIN, now) { return self.refuse(TOOL, &why); }
        }
        self.ask_op(Op::Workbench(Box::new(WorkbenchOp::Start { id: w.id.clone(), card: self.card_with_warning(wb::render_card(&w), &w.limits) })), vec![])
    }

    /// `workbench_limits`: a pending encargo takes the new limits and asks its start again with them; a running or paused
    /// one asks to change them.
    pub(in crate::aether) fn workbench_limits_tool(&self, call: &Call) -> ToolOutcome {
        const TOOL: &str = "workbench_limits";
        let (memory, mut w) = match self.stored_workbench(call) { Ok(found) => found, Err(why) => return self.refuse(TOOL, &why) };
        if w.status.is_final() { return self.refuse(TOOL, &format!("el encargo {} ya terminó", w.id)); }
        let words = call.text("limits");
        if words.is_empty() { return self.refuse(TOOL, &format!("di los nuevos límites con las palabras del usuario; {}", wb::HOW_TO_CHOOSE)); }
        let limits = match wb::parse_limits(&words, &w.limits) { Ok(l) => l, Err(why) => return self.refuse(TOOL, &why) };
        if w.status == Status::PendingApproval {
            let _held = self.workbenches.hold();
            let Ok(Some(mut fresh)) = memory.workbench_load(&w.id) else { return self.refuse(TOOL, crate::persistence::workbenches::NOT_FOUND) };
            if fresh.status != Status::PendingApproval { return self.refuse(TOOL, "el encargo ya no espera confirmación"); }
            fresh.limits = limits;
            if !self.store(&memory, &fresh) { return self.refuse(TOOL, "no pude guardar los nuevos límites"); }
            drop(_held);
            return self.ask_op(Op::Workbench(Box::new(WorkbenchOp::Start { id: fresh.id.clone(), card: self.card_with_warning(wb::render_card(&fresh), &fresh.limits) })), vec![]);
        }
        let card = format!("Encargo {} ({}).\nAntes: {}.\nDespués: {}.\n{NO_PUSH}.", w.id, clean(&w.objective, 200), wb::describe(&w.limits), wb::describe(&limits));
        w.limits = limits.clone();
        self.ask_op(Op::Workbench(Box::new(WorkbenchOp::Limits { id: w.id, limits, card })), vec![])
    }

    /// `workbench_resume`: asks first.
    pub(in crate::aether) fn workbench_resume_tool(&self, call: &Call) -> ToolOutcome {
        const TOOL: &str = "workbench_resume";
        let (memory, w) = match self.stored_workbench(call) { Ok(found) => found, Err(why) => return self.refuse(TOOL, &why) };
        if w.status != Status::Paused { return self.refuse(TOOL, &format!("el encargo {} no está en pausa ({})", w.id, wb::render_status(&w))); }
        let lost = w.in_flight.as_deref().filter(|id| !self.missions.lock().unwrap().iter().any(|m| m.request.id == *id)).map(|id| {
            format!("\nLa misión {id} estaba en curso cuando AETHER se reinició: no sé cómo terminó; seguiré sin su resultado y revisaré el estado del repositorio.")
        }).unwrap_or_default();
        let card = self.card_with_warning(format!("{}\nIndependencia de AETHER: {}.{lost}\nAntes de confirmar {}.", wb::render_status(&w), wb::describe(&w.limits), wb::HOW_TO_CHOOSE), &w.limits);
        drop(memory);
        self.ask_op(Op::Workbench(Box::new(WorkbenchOp::Resume { id: w.id, card })), vec![])
    }

    /// The card, plus a warning line when the user's own quota cap meets no reading at all: that cap never launches blind, so
    /// the encargo would pause at its first launch.
    fn card_with_warning(&self, card: String, limits: &Limits) -> String {
        if !limits.quota_chosen || !limits.has_quota_cap() { return card; }
        let quota = self.quota_remaining();
        if [Agent::Claude, Agent::Codex, Agent::Agy].into_iter().any(|a| quota.remaining(a).is_some()) { return card; }
        format!("{card}\n{NO_READINGS_WARNING}")
    }

    /// `workbench_pause`: at once; a running mission keeps going.
    pub(in crate::aether) fn workbench_pause_tool(&self, call: &Call) -> ToolOutcome {
        const TOOL: &str = "workbench_pause";
        let (memory, _) = match self.stored_workbench(call) { Ok(found) => found, Err(why) => return self.refuse(TOOL, &why) };
        let _held = self.workbenches.hold();
        let Ok(Some(mut w)) = memory.workbench_load(&call_id(call, &memory)) else { return self.refuse(TOOL, crate::persistence::workbenches::NOT_FOUND) };
        if let Err(why) = w.pause("pausado por el usuario") { return self.refuse(TOOL, &why); }
        self.entry(&memory, &w.id, EntryKind::Pause, None, None, "pausado por el usuario");
        if !self.store(&memory, &w) { return self.refuse(TOOL, "no pude guardar la pausa"); }
        ToolOutcome::Result(format!("Encargo {} en pausa. {}Reanúdalo con workbench_resume.", w.id, w.in_flight.as_deref().map(|m| format!("La misión {m} sigue en curso (stop_agent la detiene). ")).unwrap_or_default()))
    }

    /// `workbench_cancel`: at once; a running mission keeps going.
    pub(in crate::aether) fn workbench_cancel_tool(&self, call: &Call) -> ToolOutcome {
        const TOOL: &str = "workbench_cancel";
        let (memory, _) = match self.stored_workbench(call) { Ok(found) => found, Err(why) => return self.refuse(TOOL, &why) };
        let _held = self.workbenches.hold();
        let Ok(Some(mut w)) = memory.workbench_load(&call_id(call, &memory)) else { return self.refuse(TOOL, crate::persistence::workbenches::NOT_FOUND) };
        if let Err(why) = w.cancel() { return self.refuse(TOOL, &why); }
        self.entry(&memory, &w.id, EntryKind::Stop, None, None, "cancelado por el usuario");
        if !self.store(&memory, &w) { return self.refuse(TOOL, "no pude guardar la cancelación"); }
        ToolOutcome::Result(format!("Encargo {} cancelado: no lanzaré más misiones. {}", w.id, w.in_flight.as_deref().map(|m| format!("La misión {m} sigue en curso; para pararla usa stop_agent.")).unwrap_or_default()))
    }

    /// `workbench_status` (read-only): the newest encargos, or the one named, as bounded JSON.
    pub(in crate::aether) fn workbench_status_tool(&self, call: &Call, budget: usize) -> ToolOutcome {
        const TOOL: &str = "workbench_status";
        let Some(memory) = self.assistant.memory() else { return self.refuse(TOOL, "no hay base de datos; los encargos no están disponibles") };
        let id = call.text("id");
        let found = if id.is_empty() { memory.workbenches_recent(STATUS_ENCARGOS) } else { memory.workbench_load(&id).and_then(|w| w.map(|w| vec![w]).ok_or_else(|| crate::persistence::workbenches::NOT_FOUND.to_owned())) };
        let found = match found { Ok(f) => f, Err(why) => return self.refuse(TOOL, &why) };
        let limit = budget.min(STATUS_BYTES);
        let mut shown: Vec<Value> = Vec::new();
        let mut cut = false;
        for w in &found {
            let tail = memory.workbench_entries_tail(&w.id, STATUS_ENTRIES).unwrap_or_default();
            shown.push(status_json(w, &tail, self.report_path(&w.id).map(|p| p.display().to_string())));
            if json!({ "encargos": shown }).to_string().len() > limit && shown.len() > 1 { shown.pop(); cut = true; break; }
        }
        cut |= found.len() > shown.len();
        ToolOutcome::Result(json!({ "encargos": shown, "truncated": cut, "note": "datos de solo lectura; el encargo nunca hace push ni merge" }).to_string())
    }

    /// `workbench_report` (read-only): the report of the encargo named, or of the newest one.
    pub(in crate::aether) fn workbench_report_tool(&self, call: &Call, budget: usize) -> ToolOutcome {
        const TOOL: &str = "workbench_report";
        let Some(memory) = self.assistant.memory() else { return self.refuse(TOOL, "no hay base de datos; los encargos no están disponibles") };
        let id = call.text("id");
        let w = if id.is_empty() { memory.workbenches_recent(1).map(|mut l| l.pop()) } else { memory.workbench_load(&id) };
        let w = match w { Ok(Some(w)) => w, Ok(None) => return self.refuse(TOOL, crate::persistence::workbenches::NOT_FOUND), Err(why) => return self.refuse(TOOL, &why) };
        let entries = memory.workbench_entries(&w.id).unwrap_or_default();
        let report = crate::assistant::redact(&wb::render_report(&w, &entries));
        let limit = budget.min(REPORT_BYTES);
        let shown: String = if report.len() <= limit { report } else { format!("{}\n…(informe recortado)", report.chars().take(limit.saturating_sub(40)).collect::<String>()) };
        let file = self.report_path(&w.id).map(|p| format!("\nArchivo del informe: {}", p.display())).unwrap_or_default();
        ToolOutcome::Result(format!("{shown}{file}"))
    }

    /// The encargo the call names; without an id, the only one that is not final.
    fn stored_workbench(&self, call: &Call) -> Result<(std::sync::Arc<Memory>, Workbench), String> {
        let memory = self.assistant.memory().ok_or_else(|| "no hay base de datos; los encargos no están disponibles".to_owned())?;
        let id = call_id(call, &memory);
        if id.is_empty() {
            let active = memory.workbenches_active()?;
            return Err(if active.is_empty() { "no hay ningún encargo abierto".to_owned() } else {
                format!("indica el id del encargo: {}", active.iter().map(|w| w.id.as_str()).collect::<Vec<_>>().join(", "))
            });
        }
        let w = memory.workbench_load(&id)?.ok_or_else(|| crate::persistence::workbenches::NOT_FOUND.to_owned())?;
        Ok((memory, w))
    }

    /// After the user's yes (inside `run_op`, so the audit row already exists).
    pub(in crate::aether) fn run_workbench_op(&self, op: &WorkbenchOp, memory: &Memory) -> Result<String, String> {
        let now = crate::collector::now_ms();
        match op {
            WorkbenchOp::Start { id, .. } => {
                let held = self.workbenches.hold();
                let mut w = memory.workbench_load(id)?.ok_or_else(|| crate::persistence::workbenches::NOT_FOUND.to_owned())?;
                self.mission_repo_allowed(Path::new(&w.repo))?;
                w.approve(now)?;
                let quota = self.quota_remaining();
                for (name, agent) in [("claude", crate::model::Agent::Claude), ("codex", crate::model::Agent::Codex), ("agy", crate::model::Agent::Agy)] {
                    if let Some(remaining) = quota.remaining(agent) { w.quota_start.entry(name.to_owned()).or_insert(100.0 - remaining); }
                }
                memory.workbench_update(&w, ORIGIN, now)?;
                self.entry(memory, id, EntryKind::Start, None, None, &format!("{} · {}", clean(&w.objective, 600), wb::describe(&w.limits)));
                self.write_report(memory, &w);
                drop(held);
                self.spawn_wake(id);
                Ok(format!("Encargo {id} iniciado con estos límites: {}. Lanzo la primera misión en cuanto el modelo la decida y te aviso en cada paso.{} {NO_PUSH}.", wb::describe(&w.limits), self.report_line(id)))
            }
            WorkbenchOp::Limits { id, limits, .. } => {
                let _held = self.workbenches.hold();
                let mut w = memory.workbench_load(id)?.ok_or_else(|| crate::persistence::workbenches::NOT_FOUND.to_owned())?;
                if w.status.is_final() { return Err("el encargo ya terminó".to_owned()); }
                w.limits = limits.clone();
                memory.workbench_update(&w, ORIGIN, now)?;
                self.entry(memory, id, EntryKind::Limits, None, None, &format!("límites: {}", wb::describe(limits)));
                self.write_report(memory, &w);
                Ok(format!("Límites del encargo {id} actualizados: {}.", wb::describe(limits)))
            }
            WorkbenchOp::Resume { id, .. } => {
                let held = self.workbenches.hold();
                let mut w = memory.workbench_load(id)?.ok_or_else(|| crate::persistence::workbenches::NOT_FOUND.to_owned())?;
                self.mission_repo_allowed(Path::new(&w.repo))?;
                // A mission this run does not know (AETHER restarted) is given up: its outcome is not recoverable.
                if let Some(lost) = w.in_flight.clone().filter(|m| !self.missions.lock().unwrap().iter().any(|x| x.request.id == *m)) {
                    self.entry(memory, id, EntryKind::Note, None, Some(&lost), "la misión ya no está registrada en esta sesión: sigo sin su resultado");
                    w.settled(&lost);
                }
                w.resume()?;
                memory.workbench_update(&w, ORIGIN, now)?;
                self.entry(memory, id, EntryKind::Note, None, None, "encargo reanudado por el usuario");
                self.write_report(memory, &w);
                let wake = w.wants_wake();
                drop(held);
                if wake { self.spawn_wake(id); }
                Ok(format!("Encargo {id} reanudado. {NO_PUSH}."))
            }
        }
    }

    /// The tools' schema for this turn: when the user speaks of leaving agents working or an encargo is open.
    pub(in crate::aether) fn workbench_prompt(&self, user: &str) -> &'static str {
        let lower = user.to_lowercase();
        let open = || self.assistant.memory().and_then(|m| m.workbenches_active().ok()).is_some_and(|w| !w.is_empty());
        if WORDS.iter().any(|w| lower.contains(w)) || lower.contains("workbench_") || open() { GUIDE } else { "" }
    }
}

/// The id the call names, or the only open encargo's when it names none.
fn call_id(call: &Call, memory: &Memory) -> String {
    let id = call.text("id");
    if !id.is_empty() { return id; }
    match memory.workbenches_active() { Ok(active) if active.len() == 1 => active[0].id.clone(), _ => String::new() }
}

fn status_json(w: &Workbench, tail: &[wb::Entry], report: Option<String>) -> Value {
    let recent: Vec<Value> = tail.iter().map(|e| json!({ "seq": e.seq, "kind": e.kind.as_str(), "area": e.area.map(Area::as_str), "mission": e.mission_id, "text": clean(&e.text, 300) })).collect();
    json!({
        "id": w.id, "status": w.status.as_str(), "kind": w.kind.as_str(), "objective": clean(&w.objective, 300), "repo": clean(&w.repo, 160), "baseBranch": w.base_branch,
        "iterations": w.iterations, "limits": wb::describe(&w.limits), "inFlight": w.in_flight, "pauseReason": w.pause_reason.as_deref().map(|r| clean(r, 200)),
        "summary": w.summary.as_deref().map(|s| clean(s, 600)),
        "plan": w.plan.iter().map(|p| json!({ "text": p.text, "done": p.done })).collect::<Vec<_>>(), "recent": recent, "report": report,
    })
}
