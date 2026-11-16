//! The dispatch tools AETHER's model can call: `recommend_agent` (read-only), `dispatch_mission` (one confirmation
//! for worktree + agent + first instruction) and `mission_status` (read-only diff of each mission).
//!
//! A mission reuses what already exists: `worktree` for the isolated folder, the `term_spawn` gate and audit of
//! `assistant::actions` for the agent (ConPTY host, Job Object, allowlist), `deliver_later` for the first
//! instruction (it never types into a question the agent asks the user), and `verify::git` for the diff.
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use super::{diff, router, watch, worktree};
use crate::aether::protocol::Call;
use crate::aether::{record_turn, workspace, Aether, AetherEvent, Op, ToolOutcome};
use crate::assistant::actions::RawProposal;
use crate::assistant::clean;

/// Missions still being watched at once; more is refused until one settles.
pub const MAX_ACTIVE: usize = 3;
/// Missions remembered by this run (settled ones go first).
const MAX_KEPT: usize = 16;
/// Paths named in one diff summary.
const SUMMARY_FILES: usize = 8;

/// Everything the user is asked to approve, decided before anything exists.
#[derive(Debug, Clone)]
pub(crate) struct MissionRequest {
    pub id: String,
    pub plan: worktree::Plan,
    pub program: String,
    pub label: String,
    pub reason: String,
    pub task: String,
}

impl MissionRequest {
    /// What the confirmation says it will do.
    pub fn summary(&self) -> String {
        format!(
            "crear un worktree aislado en {} (rama {}, desde el commit {} de {}; los cambios sin commitear de tu árbol no entran) y lanzar {} allí ({}) con la tarea «{}»",
            clean(&self.plan.path.to_string_lossy(), 200), self.plan.branch, short(&self.plan.commit_base),
            clean(&self.plan.repo.to_string_lossy(), 200), clean(&self.label, 40), clean(&self.reason, 160), clean(&self.task, 800),
        )
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Mission {
    pub request: MissionRequest,
    pub hosted: String,
    pub started_ms: u64,
    /// Why it settled, once it has.
    pub settled: Option<String>,
}

fn short(id: &str) -> &str { &id[..id.len().min(7)] }

fn now_ms() -> u64 { crate::collector::now_ms() }

/// Six hex digits that tell missions with the same slug apart.
fn new_shortid() -> String { uuid::Uuid::new_v4().simple().to_string()[..6].to_owned() }

/// Whether `path` sits strictly inside one of the working roots (it may not exist yet).
fn within_roots(path: &Path, roots: &[String]) -> bool {
    roots.iter().any(|r| workspace::real_path(Path::new(r)).is_ok_and(|root| path != root && path.starts_with(&root)))
}

/// The diff of a mission now, as one sentence.
fn diff_sentence(plan: &worktree::Plan) -> String {
    let stop = AtomicBool::new(false);
    match diff::read(&crate::verify::SystemGit, &plan.path, &plan.commit_base, &stop) {
        Ok(d) => diff::summary(&d, &plan.commit_base, SUMMARY_FILES),
        Err(why) => format!("No pude leer los cambios de la misión: {}.", clean(&why, 160)),
    }
}

impl Aether {
    /// `recommend_agent`: which agent fits a task, among the ones the host can start. Read-only.
    pub(in crate::aether) fn recommend_agent(&self, call: &Call) -> ToolOutcome {
        const TOOL: &str = "recommend_agent";
        let task = crate::assistant::actions::clean_message(&call.text("task"));
        if task.is_empty() { return self.refuse(TOOL, "falta el encargo a evaluar"); }
        let Some(term) = self.assistant.terminals() else { return self.refuse(TOOL, "no hay conexión con las terminales de Radar") };
        let Ok(programs) = term.programs() else { return self.refuse(TOOL, "no se pudo consultar los programas disponibles") };
        let Some(r) = router::recommend(&task, &programs) else { return self.refuse(TOOL, "no hay ningún agente disponible para iniciarse") };
        self.emit(AetherEvent::Tool { tool: TOOL.into(), ok: true, summary: clean(&r.reason, 160) });
        ToolOutcome::Result(serde_json::json!({
            "state": "recommendation", "program": r.program, "label": r.label, "kind": format!("{:?}", r.kind).to_lowercase(),
            "reason": r.reason, "fallback": r.fallback,
            "note": "sugerencia por palabras del encargo; el usuario puede elegir otro programa",
        }).to_string())
    }

    /// `dispatch_mission`: checks everything, then asks once. Nothing exists until the user says yes.
    pub(in crate::aether) fn dispatch_mission(&self, call: &Call) -> ToolOutcome {
        const TOOL: &str = "dispatch_mission";
        let (task, danger) = match self.first_task(TOOL, &call.text("task")) {
            Ok(Some((task, danger, _))) => (task, danger),
            Ok(None) => return self.refuse(TOOL, "una misión necesita una tarea para el agente"),
            Err(refused) => return refused,
        };
        let repo = std::path::PathBuf::from(call.text("repo"));
        if let Err(why) = self.inside_roots(&repo) { return self.refuse(TOOL, &why); }
        let Some(term) = self.assistant.terminals() else { return self.refuse(TOOL, "no hay conexión con las terminales de Radar") };
        if let Some(why) = term.spawn_refusal() { return self.refuse(TOOL, why); }
        let Ok(programs) = term.programs() else { return self.refuse(TOOL, "no se pudo consultar los programas disponibles") };
        let pick = match router::choose(&call.text("program"), &task, &programs) { Ok(p) => p, Err(why) => return self.refuse(TOOL, &why) };
        let slug = match call.text("slug") { s if s.trim().is_empty() => worktree::slugify(&task), s => s.trim().to_owned() };
        // Active = still being watched AND its terminal is still listed and alive: a mission whose task was held
        // back, or whose watch ended early, must not hold a slot forever.
        let live = term.list().ok();
        let active = self.missions.lock().unwrap().iter().filter(|m| m.settled.is_none())
            .filter(|m| live.as_ref().map_or(true, |list| list.iter().any(|s| s.id == m.hosted && s.alive))).count();
        if active >= MAX_ACTIVE { return self.refuse(TOOL, &format!("ya hay {MAX_ACTIVE} misiones en marcha; espera a que alguna termine")); }
        let id = new_shortid();
        let plan = match worktree::plan(&*self.runner, &repo, &slug, &id) { Ok(p) => p, Err(why) => return self.refuse(TOOL, &why) };
        // The agent may only be started where `term_spawn` allows it: strictly inside a working root.
        if !within_roots(&plan.path, &self.roots()) { return self.refuse(TOOL, "la carpeta de la misión quedaría fuera de tus raíces de trabajo"); }
        let request = MissionRequest { id, plan, program: pick.program, label: pick.label, reason: pick.reason, task };
        self.ask_op(Op::Dispatch(Box::new(request)), danger)
    }

    /// After the user's yes (inside `run_op`, so the audit row already exists): worktree, agent, first instruction.
    pub(in crate::aether) fn run_dispatch(&self, m: &MissionRequest) -> Result<String, String> {
        worktree::create(&*self.runner, &m.plan)?;
        let raw = RawProposal {
            title: "Iniciar un agente en una misión".into(), target_session: m.plan.path.to_string_lossy().into_owned(),
            action: "term_spawn".into(), payload: m.program.clone(), explanation: format!("Misión {} aprobada por el usuario", m.id),
        };
        // Always through the gate's own question, answered by the yes the user already gave to the whole mission:
        // the spawn is validated, audited as approved and run exactly like any other `term_spawn`.
        let (issued, rejected, _) = self.assistant.propose_with(&raw, None, true);
        let spawned = match issued {
            Some(p) => self.assistant.execute_action(&p.token, &p.proposal, None).map_err(|e| e.message)
                .and_then(|out| out.spawned.ok_or_else(|| "el host no devolvió la terminal nueva".to_owned())),
            None => Err(rejected.unwrap_or_else(|| "no se pudo".to_owned())),
        };
        let hosted = match spawned {
            Ok(hosted) => hosted,
            Err(why) => {
                let undo = match worktree::remove(&*self.runner, &m.plan) { Ok(()) => "deshice el worktree".to_owned(), Err(e) => format!("el worktree se conservó: {e}") };
                return Err(format!("no pude lanzar el agente ({}); {undo}", clean(&why, 160)));
            }
        };
        self.emit(AetherEvent::Tool { tool: "term_spawn".into(), ok: true, summary: clean(&format!("{} · {}", m.label, m.plan.path.to_string_lossy()), 160) });
        {
            let mut missions = self.missions.lock().unwrap();
            missions.push(Mission { request: m.clone(), hosted: hosted.clone(), started_ms: now_ms(), settled: None });
            while missions.len() > MAX_KEPT {
                let Some(i) = missions.iter().position(|x| x.settled.is_some()) else { break };
                missions.remove(i);
            }
        }
        // The watch starts now, so an exit, a closed terminal or the cap is always reported, even when the task is
        // held back (a trust prompt in the new folder); silence only counts once the task was actually typed.
        let delivered = Arc::new(AtomicBool::new(false));
        self.spawn_mission_watch(m.clone(), hosted.clone(), delivered.clone());
        self.deliver_then(hosted, m.task.clone(), false, Some(Box::new(move || delivered.store(true, Ordering::SeqCst))));
        Ok(format!(
            "Creé el worktree {} (rama {}) y lancé {} allí. Le paso la tarea en cuanto esté listo y te aviso con el diff cuando termine; tu árbol y tus terminales no se tocan.",
            m.plan.path.to_string_lossy(), m.plan.branch, m.label,
        ))
    }

    /// Polls the mission's terminal on its own thread until the mission settles, then says the diff. Only "parar
    /// todo" (`mission_epoch`, bumped by `stop_all` alone) ends it early: cancelling an unrelated turn does not.
    fn spawn_mission_watch(&self, m: MissionRequest, hosted: String, delivered: Arc<AtomicBool>) {
        let assistant = self.assistant.clone();
        let sink = self.sink.clone();
        let epoch = self.mission_epoch.clone();
        let born = epoch.load(Ordering::SeqCst);
        let conversation = self.conversation.get().cloned();
        let missions = self.missions.clone();
        let settle = *self.settle.lock().unwrap();
        std::thread::spawn(move || {
            let say = |text: String| {
                if let Some(mem) = assistant.memory() { let _ = record_turn(&mem, conversation.as_ref(), "aether", &text, now_ms()); }
                sink(&AetherEvent::Say { text, is_final: true });
            };
            let settle_as = |why: &str| {
                if let Some(x) = missions.lock().unwrap().iter_mut().find(|x| x.request.id == m.id) { x.settled = Some(why.to_owned()); }
            };
            let poll = Duration::from_millis((settle.active_ms / 2).clamp(10, 2_000));
            let mut watch = watch::Watch::new(now_ms(), settle);
            let mut told_waiting = false;
            let verdict = loop {
                // "parar todo" ends the watch; the mission stays on disk and mission_status still reads it.
                if epoch.load(Ordering::SeqCst) != born { settle_as("vigilancia detenida por «parar todo»"); return; }
                std::thread::sleep(poll);
                let Some(term) = assistant.terminals() else { settle_as("vigilancia interrumpida: sin conexión con las terminales"); return };
                // A failed listing is not a closed terminal.
                let Ok(list) = term.list() else { continue };
                let mut seen = list.iter().find(|s| s.id == hosted).cloned();
                // Before the task was typed, silence means nothing (the agent may be waiting at its trust prompt).
                if !delivered.load(Ordering::SeqCst) { if let Some(s) = seen.as_mut() { s.idle_ms = None; } }
                let Some(v) = watch.observe(seen.as_ref(), now_ms()) else { continue };
                if v != watch::Settled::Idle { break v; }
                // Quiet at a question (a permission prompt) is not finished: say so once and keep watching.
                let owner = crate::assistant::actions::targets(&list).into_iter().find(|t| t.hosted_id == hosted).and_then(|t| t.owner);
                let waiting = owner.is_some_and(|o| crate::assistant::waiting_sessions(&assistant.events()).contains(&o.session_id))
                    || crate::aether::looks_like_question(&term.tail(&hosted, 30).unwrap_or_default());
                if !waiting { break v; }
                watch.rearm();
                if !std::mem::replace(&mut told_waiting, true) {
                    say(format!("La misión «{}» con {} parece esperar una respuesta tuya en su terminal; sigo vigilando.", m.plan.slug, clean(&m.label, 40)));
                }
            };
            settle_as(&verdict.describe());
            say(format!(
                "Misión «{}» con {}: {}. {} Rama {} en {}; nada se integró en tu árbol.",
                m.plan.slug, clean(&m.label, 40), verdict.describe(), diff_sentence(&m.plan), m.plan.branch, m.plan.path.to_string_lossy(),
            ));
        });
    }

    /// `mission_status`: every mission of this run (or the one named), newest first, with its diff read now. Read-only.
    pub(in crate::aether) fn mission_status(&self, call: &Call, budget: usize) -> ToolOutcome {
        const TOOL: &str = "mission_status";
        self.state("investigando");
        let wanted = call.text("mission");
        let missions: Vec<Mission> = self.missions.lock().unwrap().iter().rev()
            .filter(|m| wanted.is_empty() || m.request.id == wanted || m.request.plan.slug == wanted).take(5).cloned().collect();
        if missions.is_empty() {
            self.emit(AetherEvent::Tool { tool: TOOL.into(), ok: true, summary: "sin misiones".into() });
            return ToolOutcome::Result(serde_json::json!({ "state": "missions", "rows": [], "note": "no hay misiones despachadas en esta sesión" }).to_string());
        }
        let mut rows: Vec<serde_json::Value> = missions.iter().map(|m| serde_json::json!({
            "mission": m.request.id, "slug": m.request.plan.slug, "agent": m.request.label, "terminal": format!("t-{}", m.hosted),
            "branch": m.request.plan.branch, "worktree": m.request.plan.path.to_string_lossy(), "base": short(&m.request.plan.commit_base),
            "state": m.settled.clone().unwrap_or_else(|| "en marcha".into()), "diff": diff_sentence(&m.request.plan), "startedMs": m.started_ms,
        })).collect();
        // Whole rows are dropped (oldest first) to fit the budget: a cut JSON object would not be an answer.
        let note = "diff leído ahora dentro de cada worktree; nada se integró en el árbol del usuario";
        let mut truncated = false;
        let answer = loop {
            let answer = serde_json::json!({ "state": "missions", "rows": rows, "truncated": truncated, "note": note }).to_string();
            if answer.chars().count() <= budget || rows.len() <= 1 { break answer; }
            rows.pop();
            truncated = true;
        };
        self.emit(AetherEvent::Tool { tool: TOOL.into(), ok: true, summary: format!("{} misiones consultadas", rows.len()) });
        ToolOutcome::Result(answer)
    }
}
