//! `/deliver <misión>` retries only a first delivery that stopped before typing. The approved task is held by
//! the mission in this run; neither the model nor the saved mission brief can stand in for that text.
use std::sync::{Arc, Mutex};

use crate::aether::{Aether, ConfirmPart, Op, ToolOutcome};
use crate::aether::dispatch::tools::Mission;
use crate::aether::protocol::Call;
use crate::assistant::{clean, norm, redact};
use crate::terminal::protocol::SessionInfo;

pub(super) const DELIVER: &str = "deliver_mission";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::aether) enum Phase { Waiting, Retryable, PossiblyWritten, Sent }

/// Shared by the delivery worker, its mission's watch and the typed command. A possibly accepted write is never
/// retried: input may already be in the editor, even when the host never got a reply.
pub(in crate::aether) struct Track {
    pub slug: String,
    pub hosted: String,
    program: String,
    cwd: String,
    phase: Mutex<Phase>,
}

impl Track {
    pub fn new(m: &Mission) -> Self {
        Self { slug: m.request.plan.slug.clone(), hosted: m.hosted.clone(), program: m.request.program.clone(),
            cwd: norm(&m.request.plan.path.to_string_lossy()), phase: Mutex::new(Phase::Waiting) }
    }

    pub fn set(&self, phase: Phase) { *self.phase.lock().unwrap() = phase; }
    pub fn phase(&self) -> Phase { *self.phase.lock().unwrap() }
    pub fn sent(&self) -> bool { *self.phase.lock().unwrap() == Phase::Sent }

    /// Identity alone is for exit reporting, never permission to write.
    pub fn same_launch(&self, s: &SessionInfo) -> bool {
        s.id == self.hosted && s.program == self.program && norm(&s.cwd) == self.cwd
    }

    /// Status can describe an exited process. Writing or suggesting a retry
    /// additionally requires a live one. A reused or ambiguous id is neither.
    pub fn terminal<'a>(&self, terminals: &'a [SessionInfo]) -> Option<&'a SessionInfo> {
        let mut hosts = terminals.iter().filter(|s| s.id == self.hosted);
        let host = hosts.next()?;
        (!self.hosted.is_empty() && hosts.next().is_none() && self.same_launch(host)).then_some(host)
    }

    pub fn active(&self, terminals: &[SessionInfo]) -> bool {
        self.terminal(terminals).is_some_and(|host| host.alive)
    }
}

#[derive(Debug, Clone)]
pub(in crate::aether) struct DeliverOp { id: String, slug: String, hosted: String, task: String }

impl DeliverOp {
    pub(in crate::aether) fn summary(&self) -> String {
        format!("pasarle la tarea aprobada de la misión «{}» a t-{} cuando su terminal esté lista", self.slug, self.hosted)
    }
    pub(in crate::aether) fn target(&self) -> String { format!("{} | t-{}", self.id, self.hosted) }
    pub(in crate::aether) fn parts(&self) -> Vec<ConfirmPart> {
        let text: String = redact(&self.task).chars().take(crate::aether::FIRST_TASK_CHARS).collect();
        vec![ConfirmPart::action(self.summary()), ConfirmPart::prompt("Tarea aprobada", text)]
    }
}

impl Aether {
    pub(super) fn deliver_mission(&self, call: &Call) -> ToolOutcome {
        let raw = call.text("mission");
        let raw = raw.trim();
        if raw.is_empty() { return self.refuse(DELIVER, "falta decir qué misión: su id o su slug; /missions las lista"); }
        let m = self.missions.lock().unwrap().iter().rev().find(|m| m.request.id == raw || m.request.plan.slug == raw).cloned();
        let Some(m) = m else { return self.refuse(DELIVER, &format!("no hay ninguna misión «{}» en esta sesión; /missions las lista", clean(raw, 40))) };
        let op = DeliverOp { id: m.request.id, slug: m.request.plan.slug, hosted: m.hosted, task: m.request.task };
        if let Err(why) = self.deliver_ready(&op) { return self.refuse(DELIVER, &why); }
        self.ask_op(Op::DeliverMission(Box::new(op)), vec![])
    }

    // Also checked after the yes and before an audit row: the card never authorizes a new terminal or modified task.
    pub(in crate::aether) fn deliver_ready(&self, op: &DeliverOp) -> Result<(), String> {
        let slug = &op.slug;
        {
            let missions = self.missions.lock().unwrap();
            let Some(m) = missions.iter().find(|m| m.request.id == op.id) else { return Err("la misión ya no está en esta sesión".into()) };
            if m.discarded { return Err(format!("la misión «{slug}» ya se descartó")); }
            if m.hosted != op.hosted || m.request.task != op.task { return Err(format!("cambió la terminal o la tarea de la misión «{slug}»")); }
        }
        if op.task.is_empty() { return Err(format!("la misión «{slug}» no tiene una tarea aprobada para enviar")); }
        let track = self.delivery_track(&op.id)?;
        if track.hosted != op.hosted { return Err(format!("la misión «{slug}» ya no está en su terminal original")); }
        match *track.phase.lock().unwrap() {
            Phase::Waiting => return Err(format!("la entrega de la misión «{slug}» sigue pendiente")),
            Phase::Sent => return Err(format!("la tarea de la misión «{slug}» ya se envió a su terminal")),
            Phase::PossiblyWritten => return Err(format!("la tarea de la misión «{slug}» puede estar escrita en su terminal; revísala antes de enviar nada")),
            Phase::Retryable => {}
        }
        let term = self.assistant.terminals().ok_or_else(|| super::NO_HOST.to_owned())?;
        let list = term.list().map_err(|e| format!("no pude consultar las terminales: {}", clean(&e.message, 120)))?;
        if !track.active(&list) { return Err(format!("la terminal de la misión «{slug}» ya no está activa en el host")); }
        Ok(())
    }

    fn delivery_track(&self, id: &str) -> Result<Arc<Track>, String> {
        self.mission_deliveries.lock().unwrap().get(id).cloned().ok_or_else(|| "no hay constancia de una primera entrega sin escritura que se pueda reintentar".into())
    }

    pub(in crate::aether) fn run_deliver(&self, op: &DeliverOp) -> Result<String, String> {
        let track = self.delivery_track(&op.id)?;
        // The turn lock serializes confirmed retries. From here until the worker reports a safe failure or a
        // write, another invocation sees Waiting or Sent, never a second retryable attempt.
        track.set(Phase::Waiting);
        self.deliver_first(op.hosted.clone(), op.task.clone(), false, None, Some(track));
        Ok(format!("La tarea aprobada de la misión «{}» queda pendiente hasta que su terminal esté lista.", op.slug))
    }
}
