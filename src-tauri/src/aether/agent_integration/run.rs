//! One supervised job per chat. Keep a reservation for *every* approved repository
//! until the last check finishes, including those still waiting for their turn.
use super::{visible, worker, Aether, Op, ProjectIntegrationPlan, ProjectPlan};
use crate::aether::{deferred_integrate::targets::in_base, record_turn, recent_turns, worktree_tools};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage { Pending, Waiting, Running, Done, Partial, Failed, Skipped }

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Step {
    pub title: String,
    pub stage: Stage,
    pub detail: String,
}

impl Step {
    fn new(project: &ProjectPlan) -> Self {
        let name = visible(&project.label);
        let (title, stage) = if project.operation.is_some() {
            (format!("{name} · verificar y fusionar en main"), Stage::Pending)
        } else {
            (format!("{name} · revisar las ramas pendientes"), Stage::Skipped)
        };
        Self { title, stage, detail: project.issues() }
    }
}

fn report(steps: &[Step], finished: bool) -> String {
    let done = steps.iter().filter(|s| s.stage == Stage::Done).count();
    let lead = if finished { "Terminó la integración de agentes" } else { "En curso: integración de agentes" };
    let partial = steps.iter().filter(|s| s.stage == Stage::Partial).count();
    let mut summary = format!("{lead} · {done}/{} proyectos completos en main con verificación full.", steps.len());
    if partial > 0 { summary.push_str(&format!(" Integración parcial en {partial}.")); }
    let mut lines = vec![summary];
    for step in steps {
        let state = match step.stage {
            Stage::Pending => "Pendiente", Stage::Running => "En curso", Stage::Done => "Hecho",
            Stage::Waiting => "Esperando tu confirmación", Stage::Partial => "Parcial",
            Stage::Failed => "Requiere atención", Stage::Skipped => "Sin integrar",
        };
        let detail = if step.detail.is_empty() { String::new() } else { format!(" — {}", step.detail) };
        lines.push(format!("{state}: {}{detail}", step.title));
    }
    lines.join("\n")
}

#[derive(Clone, Default)]
pub(in crate::aether) struct Tracker(Arc<Mutex<HashMap<String, Vec<Step>>>>);

/// Drop revokes the transient display even on thread creation failure or unwinding.
struct Active {
    chat: String,
    tracker: Tracker,
}

impl Tracker {
    fn begin(&self, chat: String, plan: &ProjectIntegrationPlan) -> Result<Active, String> {
        let mut current = self.0.lock().unwrap();
        if current.contains_key(&chat) { return Err("ya hay una integración de agentes en curso en este chat".into()); }
        current.insert(chat.clone(), plan.projects.iter().map(Step::new).collect());
        Ok(Active { chat, tracker: self.clone() })
    }

    fn steps(&self, chat: &str) -> Option<Vec<Step>> { self.0.lock().unwrap().get(chat).cloned() }
}

impl Active {
    fn update(&self, index: usize, stage: Stage, detail: &str) {
        if let Some(step) = self.tracker.0.lock().unwrap().get_mut(&self.chat).and_then(|steps| steps.get_mut(index)) {
            step.stage = stage;
            step.detail = visible(detail);
        }
    }
}

impl Drop for Active {
    fn drop(&mut self) { self.tracker.0.lock().unwrap().remove(&self.chat); }
}

impl Aether {
    pub(in crate::aether) fn integration_chat_key(&self) -> String {
        match self.conversation_key() { Some(id) => format!("chat:{id}"), None => "desktop".into() }
    }

    pub(crate) fn agent_integration_progress(&self) -> Option<Vec<Step>> {
        if let Some(steps) = self.background.integrations.steps(&self.integration_chat_key()) { return Some(steps); }
        // The UI must not wait on the chat's confirmation lock while it is performing an action.
        let pending = self.pending.try_lock().ok()?;
        let Some(crate::aether::Pending::Op { op: Op::AgentIntegration(plan), .. }) = pending.as_ref() else { return None };
        let mut steps: Vec<_> = plan.projects.iter().map(Step::new).collect();
        if let Some(first) = steps.iter_mut().find(|s| s.stage == Stage::Pending) { first.stage = Stage::Waiting; }
        Some(steps)
    }

    pub(super) fn agent_integration_status(&self, follow_up: bool) -> Option<String> {
        if let Some(steps) = self.background.integrations.steps(&self.integration_chat_key()) { return Some(report(&steps, false)); }
        let memory = self.assistant.memory()?;
        if follow_up {
            // A generic "¿todo bien?" on another topic is not a request for an old Git result.
            let recent = recent_turns(&memory, self.conversation_key().as_ref(), 4);
            let previous = recent.iter().rev().find(|t| t.role == "aether")?;
            if !previous.text.contains("integración de agentes") { return None; }
        }
        memory.last_agent_integration(&self.integration_chat_key())
    }

    pub(in crate::aether) fn start_agent_integration(&self, op: Op, ran: &mut bool) -> String {
        match self.spawn_agent_integration(op) {
            Ok(count) => {
                *ran = true;
                let scope = if count == 1 { "un proyecto".into() } else { format!("{count} proyectos") };
                format!("Empecé la integración de agentes en segundo plano para {scope}. Puedes preguntarme «¿Cómo va la integración?» mientras trabajo.")
            }
            Err(why) => format!("No pude iniciar la integración: {why}"),
        }
    }

    fn spawn_agent_integration(&self, op: Op) -> Result<usize, String> {
        let Op::AgentIntegration(plan) = &op else { return Err("falta el plan de proyectos".into()); };
        for project in &plan.projects {
            if let Some(operation) = &project.operation {
                if let Some(why) = crate::aether::cloud_policy::local_execution_refusal(self, &operation.repo, "integrar ramas") {
                    return Err(why);
                }
            }
        }
        let engine = self.me.get().and_then(|weak| weak.upgrade()).ok_or("el chat no está conectado al ejecutor")?;
        let mut tickets = Vec::new();
        for p in &plan.projects {
            let Some(work) = &p.operation else { continue };
            let target = work.repo.to_string_lossy();
            let ticket = self.background.start(op.kind(), &target, &work.summary(), crate::collector::now_ms())?;
            ticket.step("pendiente de verificación");
            tickets.push(ticket);
        }
        let count = tickets.len();
        if count == 0 { return Err("no hay proyectos listos".into()); }
        let active = self.background.integrations.begin(self.integration_chat_key(), plan)?;
        let (memory, id) = self.admit_op(&op, true)?;
        let conversation = self.conversation_key();
        let epoch = self.mission_epoch.load(std::sync::atomic::Ordering::SeqCst);
        let audit = (memory.clone(), id.clone());
        let Op::AgentIntegration(plan) = op else { unreachable!() };
        let spawned = std::thread::Builder::new().name("aether-agent-integration".into()).spawn(move || {
            let mut reserved = tickets.iter();
            for (index, project) in plan.projects.iter().enumerate() {
                let Some(work) = &project.operation else { continue };
                let ticket = reserved.next().expect("one ticket for each approved project");
                active.update(index, Stage::Running, "Comprobando las ramas autorizadas");
                let mut resolved = 0;
                let result = engine.run_agent_project(work, |conflict| {
                    let text = engine.resolve_agent_conflict(plan.resolver.as_ref(), conversation.as_ref(), epoch, work, conflict)?;
                    resolved += 1;
                    Ok(text)
                }, |detail| {
                    ticket.step(detail);
                    active.update(index, Stage::Running, detail);
                });
                let (stage, mut text) = match result {
                    Ok(_) => {
                        let stage = if project.skipped.is_empty() { Stage::Done } else { Stage::Partial };
                        let note = if resolved > 0 { format!(" · bloques resueltos por el subagente: {resolved}") } else { String::new() };
                        (stage, format!("{} · verificación full superada{note}", work.to_integrate.join(", ")))
                    }
                    Err(why) => (Stage::Failed, why),
                };
                if !project.skipped.is_empty() { text.push_str(&format!(" · Sin integrar: {}", project.issues())); }
                ticket.step(&text);
                active.update(index, stage, &text);
            }
            let steps = active.tracker.steps(&active.chat).unwrap_or_default();
            let ok = !steps.is_empty() && steps.iter().all(|s| s.stage == Stage::Done);
            let mut text = report(&steps, true);
            if !ok { text.push_str("\nNo quedó todo integrado. Revisa las ramas pendientes antes de volver a pedirlo."); }
            if memory.finish_agent_integration(&id, ok, &text).is_err() {
                text.push_str("\nNo pude guardar el informe en el registro de auditoría.");
            }
            drop(tickets);
            drop(active);
            let _ = record_turn(&memory, conversation.as_ref(), "aether", &text, crate::collector::now_ms());
            Aether::emit_background_notice(&Arc::downgrade(&engine), &engine.sink, conversation.as_deref(), text);
        });
        if spawned.is_err() {
            let _ = audit.0.audit_update_status(&audit.1, "failed");
            return Err("no se pudo iniciar el proceso de integración; no se hizo nada".into());
        }
        Ok(count)
    }

    fn run_agent_project(&self, work: &worktree_tools::IntegrateOp,
        resolve: impl FnMut(super::resolver::Conflict) -> Result<String, String>, mut step: impl FnMut(&str),
    ) -> Result<String, String> {
        if let Some(why) = crate::aether::cloud_policy::local_execution_refusal(self, &work.repo, "integrar ramas") {
            return Err(why);
        }
        let path = self.agent_repository(&work.repo.to_string_lossy())?;
        if path != work.repo { return Err("cambió el repositorio autorizado".into()); }
        let (_, frozen) = work.approved_batch.as_ref().ok_or("no se fijaron las ramas de este proyecto")?;
        let busy = self.busy_agent_branches(frozen);
        if !busy.is_empty() { return Err(format!("hay agentes activos en {}", busy.join(", "))); }
        let feed = self.merge_feed(&path);
        let result = worker::run(work, resolve, |detail| {
            step(detail);
            feed.send("Integración", detail, crate::aether::merge_activity::Phase::Running);
        }).and_then(|message| {
            if frozen.entries.iter().any(|entry| !entry.head.as_ref().is_some_and(|tip| in_base(&path, "main", tip))) {
                return Err("no pude confirmar que main contenga todos los commits aprobados".into());
            }
            Ok(message)
        });
        feed.finish(&result);
        result
    }
}
