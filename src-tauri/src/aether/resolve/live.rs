//! Integrator lifecycle separate from user agents. A stop and publication are mutually exclusive: finish seals the
//! job under the same lock used to request cancellation, after every independent Git check and before registration.
use super::*;
use crate::persistence::{AuditEntry, Memory};
use crate::terminal::protocol::SessionInfo;
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

pub(super) const STOP: &str = "stop_integrator";
pub(super) const STATUS: &str = "integrator_status";
pub(super) const PROMPT: &str = "integrator_prompt";
pub(in crate::aether) const STOP_AUDIT: &str = "aether_resolve_stop";
const END_AUDIT: &str = "aether_resolve_end";

const PREP: &str = "preparando worktree";
pub(super) const RESOLVING: &str = "resolviendo";
pub(super) const CHECKING: &str = "comprobación de Aether";
pub(super) const VERIFYING: &str = "verificando";
pub(super) const WAITING: &str = "necesita tu respuesta";
const STOP_FAILED: &str = "no pude detener la terminal aislada";

#[derive(Clone)]
pub(super) struct Active {
    pub(super) id: String,
    pub(super) slug: String,
    files: Vec<String>,
    program: String,
    model: Option<String>,
    repo: String,
    folder: String,
    since: u64,
    phase: &'static str,
    elapsed_secs: u64,
    hosted: Option<String>,
    stop: Arc<AtomicBool>,
    /// The user asked to stop it at some point. `stop` goes back to false when its terminal does not obey; this does not.
    unwanted: Arc<AtomicBool>,
    finishing: bool,
}

#[derive(Debug, Clone)]
pub(in crate::aether) struct StopRequest { id: String, slug: String, target: String }
impl StopRequest {
    pub(in crate::aether) fn target(&self) -> String { self.target.clone() }
    pub(in crate::aether) fn summary(&self) -> String {
        format!("detener el integrador de «{}» y conservar su worktree aislado, sin tocar la base ni la rama original", self.slug)
    }
}

impl Active {
    pub(super) fn new(req: &Request) -> Self {
        Self { id: req.mission.id.clone(), slug: req.slug.clone(), files: req.files.iter().map(|f| redact(f)).collect(),
            program: req.program(), model: None, repo: req.target(), folder: req.mission.plan.path.to_string_lossy().into_owned(), since: now_ms(), phase: PREP, elapsed_secs: 0,
            hosted: None, stop: Arc::default(), unwanted: Arc::default(), finishing: false }
    }
    pub(super) fn stopped(&self) -> bool { self.stop.load(Ordering::Acquire) }
    pub(super) fn unwanted(&self) -> bool { self.unwanted.load(Ordering::Acquire) }
    fn ask_stop(&self) {
        self.unwanted.store(true, Ordering::Release);
        self.stop.store(true, Ordering::Release);
    }
    pub(super) fn check_stop(&self) -> Result<(), String> {
        if self.stopped() { Err("detenido".into()) } else { Ok(()) }
    }
    fn help(&self) -> String {
        match self.phase {
            WAITING => format!(" · abre el aviso con /integrator-prompt {} y responde tú; si queda la tarea en la entrada, envíala ahí", self.id),
            STOP_FAILED => format!(" · no he observado su salida; vuelve a intentar con /stop-integrator {}", self.id),
            _ => String::new(),
        }
    }
    fn program_and_model(&self) -> String {
        self.model.as_ref().map_or_else(|| self.program.clone(), |m| format!("{} · modelo observado: {m}", self.program))
    }
    fn line(&self) -> String {
        format!("Integrador «{}» ({}) · {} · [{}] · {}{}", self.slug, self.id, self.program_and_model(), self.files.join(", "), self.phase, self.help())
    }
    fn event(&self) -> AetherEvent {
        AetherEvent::Integrator { id: self.id.clone(), title: format!("Integrador «{}»", self.slug),
            body: format!("{} · [{}]\n{}{} · {}", self.program_and_model(), self.files.join(", "), self.phase, self.help(), background::elapsed(self.elapsed_secs * 1_000)), phase: self.phase }
    }
}

impl Integrators {
    pub(super) fn add(&self, active: &Active) { self.live.lock().unwrap().push(active.clone()); }
    pub(super) fn remove(&self, id: &str) { self.live.lock().unwrap().retain(|j| j.id != id); }
    pub(super) fn seal(&self, id: &str) -> bool {
        let mut all = self.live.lock().unwrap();
        let Some(j) = all.iter_mut().find(|j| j.id == id) else { return false };
        j.finishing = true;
        !j.stopped()
    }
}

impl Aether {
    pub(super) fn update_integrator(&self, active: &Active, phase: &'static str, hosted: Option<&str>, ticket: &background::Ticket) {
        let event = {
            let mut all = self.integrators.live.lock().unwrap();
            let Some(j) = all.iter_mut().find(|j| j.id == active.id) else { return };
            if let Some(id) = hosted { j.hosted = Some(id.into()); }
            let elapsed = now_ms().saturating_sub(j.since) / 1_000;
            if elapsed == j.elapsed_secs && phase == j.phase && phase != PREP { return; }
            j.phase = phase;
            j.elapsed_secs = elapsed;
            ticket.step(phase);
            j.event()
        };
        self.emit(event);
    }

    pub(super) fn note_integrator_model(&self, active: &Active, model: &str) {
        if let Some(j) = self.integrators.live.lock().unwrap().iter_mut().find(|j| j.id == active.id) {
            j.model = Some(clean(&redact(model), 80));
        }
    }

    /// The worker keeps the ticket and the terminal record until a successful listing observes exit. A kill RPC
    /// acknowledgement alone isn't proof. After a failure only a new authorized stop retries; resolution never resumes.
    pub(super) fn close_integrator_terminal(&self, term: &dyn Terminals, hosted: &str, active: &Active, ticket: &background::Ticket) -> Result<(), String> {
        let exited = || term.list().is_ok_and(|list| term.connected() != Some(false) && !list.iter().any(|s| s.id == hosted && s.alive));
        let mut failure = None;
        loop {
            if exited() { return failure.map_or(Ok(()), Err); }
            if failure.is_none() || active.stopped() {
                let problem = match term.kill(hosted) {
                    Err(e) => clean(&redact(&e.message), 160),
                    Ok(()) => {
                        let started = Instant::now();
                        loop {
                            if exited() { return failure.map_or(Ok(()), Err); }
                            if started.elapsed() >= Duration::from_secs(2) { break; }
                            std::thread::sleep(Duration::from_millis(100));
                        }
                        "el host no confirmó su salida".into()
                    }
                };
                failure = Some(format!("{STOP_FAILED}: {problem}"));
                // Reset only the request bit so the same worker can accept another confirmed attempt. It cannot
                // publish after a failed close: even if the process exits on its own, `failure` stays set.
                if let Some(j) = self.integrators.live.lock().unwrap().iter().find(|j| j.id == active.id) {
                    j.stop.store(false, Ordering::Release);
                }
            }
            self.update_integrator(active, STOP_FAILED, None, ticket);
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn integrator_named(&self, name: &str) -> Result<Active, String> {
        let all = self.integrators.live.lock().unwrap();
        if let Some(j) = all.iter().find(|j| j.id == name) { return Ok(j.clone()); }
        let mut matches = all.iter().filter(|j| name.is_empty() || j.slug == name);
        let j = matches.next().ok_or("no hay ningún integrador activo que coincida; /integrador muestra el estado")?;
        if matches.next().is_some() { return Err("hay más de un integrador que coincide: usa el id que muestra /integrador".into()); }
        Ok(j.clone())
    }

    pub(in crate::aether) fn integrator_status(&self) -> ToolOutcome {
        let all = self.integrators.live.lock().unwrap().clone();
        let term = self.assistant.terminals();
        let mut lines = vec![];
        for j in all {
            lines.push(format!("{} · {}", j.line(), background::elapsed(now_ms().saturating_sub(j.since))));
            if let (Some(term), Some(id)) = (&term, &j.hosted) {
                for line in tail(&**term, id) { lines.push(format!("  {line}")); }
            }
        }
        if lines.is_empty() { lines.push("No hay integradores activos.".into()); }
        ToolOutcome::Result(serde_json::json!({"body": lines.join("\n")}).to_string())
    }

    pub(in crate::aether) fn ask_integrator_stop(&self, name: &str) -> ToolOutcome {
        match self.integrator_named(name) {
            Ok(j) if !j.finishing && !j.stopped() => self.ask_op(Op::StopIntegrator(Box::new(StopRequest { id: j.id, slug: j.slug, target: j.repo })), vec![]),
            Ok(_) => self.refuse(STOP, "el integrador ya está terminando"),
            Err(why) => self.refuse(STOP, &why),
        }
    }

    pub(in crate::aether) fn stop_integrator(&self, request: &StopRequest) -> Result<String, String> {
        let all = self.integrators.live.lock().unwrap();
        let j = all.iter().find(|j| j.id == request.id && !j.finishing && !j.stopped()).ok_or("el integrador ya está terminando; no detuve otro")?;
        j.ask_stop();
        Ok(format!("Pedí detener el integrador de «{}». El worktree se conserva; la base y la rama original no se tocan.", j.slug))
    }

    pub(in crate::aether) fn stop_integrators(&self) {
        let memory = self.assistant.memory();
        for j in self.integrators.live.lock().unwrap().iter().filter(|j| !j.finishing && !j.stopped()) {
            if let Some(memory) = &memory { let _ = log(memory, STOP_AUDIT, &j.repo, true, "ok", "parar todo"); }
            j.ask_stop();
        }
    }

    pub(in crate::aether) fn integrator_prompt(&self, name: &str) -> ToolOutcome {
        let j = match self.integrator_named(name) { Ok(j) => j, Err(why) => return self.refuse(PROMPT, &why) };
        if j.phase != WAITING || j.stopped() { return self.refuse(PROMPT, "el integrador no necesita una respuesta ahora"); }
        let Some(term) = self.assistant.terminals() else { return self.refuse(PROMPT, "no hay conexión con el host de terminales"); };
        let s = j.hosted.and_then(|id| {
            let list = term.list().ok()?;
            let s = list.iter().find(|s| s.id == id && s.alive && self.assistant.internal_terminal(s))?;
            let screen = term.tail(&id, first_task::SCREEN_LINES).ok()?;
            let events = self.assistant.integrator_events(&j.folder, s.linked_session_id.as_deref());
            let owner = targets(&list).into_iter().find(|t| t.hosted_id == id).and_then(|t| t.owner);
            (looks_like_question(&screen) || owner.is_some_and(|o| crate::assistant::waiting_sessions(&events).contains(&o.session_id))).then(|| s.clone())
        });
        match s {
            Some(s) => match serde_json::to_string(&s) { Ok(s) => ToolOutcome::Result(s), Err(_) => self.refuse(PROMPT, "no pude leer la terminal del integrador") },
            None => self.refuse(PROMPT, "no pude confirmar un aviso activo en la terminal aislada"),
        }
    }

    pub(in crate::aether) fn integrator_world_missions(&self) -> String {
        if self.active_integrators() == 0 { return String::new(); }
        let missions = self.missions.lock().unwrap();
        let mut text = "\n## Registered missions alongside the integrator\nThe status is what Aether last observed, not a claim of progress.\n".to_owned();
        for m in missions.iter().rev().take(10) {
            text.push_str(&format!("- {}: {}\n", clean(&m.request.plan.slug, 40), clean(m.settled.as_deref().unwrap_or("terminal iniciada, sin resultado observado"), 120)));
        }
        text
    }
}

pub(super) fn tail(term: &dyn Terminals, hosted: &str) -> Vec<String> {
    let raw = term.tail(hosted, 15).unwrap_or_default();
    // Mask the whole tail before splitting: secret detectors may depend on nearby context.
    redact(&raw.join("\n")).lines().map(|line| clean(line, 240)).filter(|line| !line.is_empty()).collect()
}

pub(super) fn record_end(memory: &Memory, active: &Active, state: &str) {
    let _ = log(memory, END_AUDIT, &active.repo, false, state, "");
}

fn log(memory: &Memory, kind: &str, target: &str, approved_by_user: bool, execution_status: &str, payload: &str) -> Result<(), String> {
    memory.audit_insert(&AuditEntry { id: uuid::Uuid::new_v4().to_string(), timestamp: now_ms(), action_kind: kind.into(),
        target_session: Some(clean(target, 300)), approved_by_user, payload: payload.into(), execution_status: execution_status.into() })
}

/// Only tool telemetry for this host owner, never the agent's claim about what it ran. Some adapters do not report
/// a command at all; then we leave the phase as resolving rather than claiming to observe a verification.
pub(super) fn verifying(events: &[crate::model::AgentEvent], session: &SessionInfo, commands: &[String], since: u64) -> bool {
    use crate::model::Kind;
    let Some(owner) = targets(std::slice::from_ref(session)).pop().and_then(|t| t.owner) else { return false; };
    let Some(event) = events.iter().rev().find(|e| e.ts >= since && e.session_id == owner.session_id && matches!(e.kind, Kind::ToolStart | Kind::ToolEnd | Kind::TurnEnd | Kind::SessionEnd)) else { return false; };
    event.kind == Kind::ToolStart
        && event.tool.as_ref().is_some_and(|tool| matches!(tool.to_ascii_lowercase().as_str(), "bash" | "shell" | "shell_command" | "exec_command" | "terminal"))
        && event.detail.as_ref().is_some_and(|detail| commands.iter().any(|command| detail.trim() == command))
}
