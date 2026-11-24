//! A TUI selection is not an approval. It holds no executable action token.
use super::*;
use crate::assistant::actions::IssuedProposal;
use crate::terminal::{launch_models, protocol::LaunchOptions};

pub(super) const CHOOSE: &str = "Elige el modelo del agente antes de confirmar su inicio.";
const STALE: &str = "La solicitud de inicio ya no está pendiente.";

#[derive(Clone, Debug, Default)]
pub(crate) struct View {
    pub id: String,
    pub program: String,
    pub models: Vec<String>,
    pub preferred: Option<String>,
    pub catalog_available: bool,
    /// Why what the request chose was dropped (an unknown model, an effort the model does not take, a profile that is
    /// not saved): the choice opens instead of a refusal and says this above its list.
    pub note: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct Approval {
    pub id: String,
    pub card: AetherEvent,
}

#[derive(Clone)]
pub(super) enum Request {
    Agent { raw: RawProposal, then: Option<Followup>, no_task: bool },
    Mission(Box<dispatch::tools::MissionRequest>),
    Delegation(Box<autonomy_tools::Delegation>),
}

impl Request {
    /// Why what the request chose was dropped, when it was (`dispatch_mission` with the launch choice available).
    fn note(&self) -> Option<String> {
        match self { Self::Mission(m) => m.note.clone(), Self::Delegation(m) => m.mission.note.clone(), Self::Agent { .. } => None }
    }

    fn options(&self) -> (&str, &LaunchOptions) {
        match self {
            Self::Agent { raw, .. } => (&raw.payload, &raw.launch),
            Self::Mission(m) => (&m.program, &m.launch),
            Self::Delegation(m) => (&m.mission.program, &m.mission.launch),
        }
    }
}

pub(super) struct Selection {
    view: View,
    catalog: Vec<launch_models::Choice>,
    request: Request,
    pub danger: Vec<String>,
    pub expires_at: u64,
}

impl Selection {
    /// What is being asked, before the model is chosen: the program and, when there is one, the whole task.
    pub(super) fn summary(&self) -> String {
        let (program, _) = self.request.options();
        match &self.request {
            Request::Agent { then, .. } => {
                let task = then.as_ref().map(|t| format!(" y pasarle esta tarea: «{}»", clean(&t.task, 800))).unwrap_or_default();
                format!("iniciar {program} (falta elegir modelo){task}")
            }
            Request::Mission(_) => format!("lanzar una misión con {program} (falta elegir modelo)"),
            Request::Delegation(_) => format!("delegar una tarea a {program} (falta elegir modelo)"),
        }
    }
}

impl Aether {
    pub(crate) fn enable_launch_selection(&self) { self.select_launch_model.store(true, Ordering::SeqCst); }

    fn selected_profile(&self, options: &LaunchOptions) -> Option<crate::terminal::gentle_profiles::ProfileInfo> {
        let name = crate::terminal::gentle_profiles::canonical_name(options.profile.as_deref()?);
        self.profiles().into_iter().find(|p| p.name == name)
    }

    pub(super) fn launch_epoch(&self) -> (u64, u64) {
        (self.epoch.load(Ordering::SeqCst), self.launch_reset.load(Ordering::SeqCst))
    }

    pub(super) fn stage_launch(&self, request: Request, danger: Vec<String>, epoch: (u64, u64)) -> ToolOutcome {
        let (program, options) = request.options();
        let profile = self.selected_profile(options);
        let preferred = options.model.clone().or_else(|| profile.and_then(|p| p.orchestrator_model)).map(|m| {
            if program == "gentle-shell" { crate::terminal::gentle_profiles::canonical_model(&m) } else { m }
        });
        #[cfg(test)]
        let fixture = self.launch_fixture.lock().unwrap().clone();
        #[cfg(not(test))]
        let fixture: Option<Vec<launch_models::Choice>> = None;
        let catalog = match fixture {
            Some(v) if v.is_empty() => None,
            Some(v) => Some(v),
            None => launch_models::for_program(program),
        };
        let catalog_available = catalog.is_some();
        let catalog = catalog.unwrap_or_default();
        let models: Vec<_> = catalog.iter().map(|c| c.id.clone()).collect();
        let note = request.note();
        let view = View { id: uuid::Uuid::new_v4().to_string(), program: program.to_owned(), preferred: preferred.filter(|p| models.contains(p)), models, catalog_available, note: note.clone() };
        let mut slot = self.pending.lock().unwrap();
        if self.launch_epoch() != epoch || self.plan_mode() || self.stop.load(Ordering::SeqCst) {
            // A refusal, so the answer names the launch that did not happen (`unrun_note`).
            return ToolOutcome::Result(format!("refused: {STALE}"));
        }
        let old = slot.replace(Pending::Selection(Box::new(Selection { view, catalog, request, danger, expires_at: crate::collector::now_ms() + QUESTION_MS })));
        drop(slot);
        if let Some(token) = old.as_ref().and_then(Pending::action_token) { self.assistant.reject_action(token); }
        if let Some(old) = &old { self.note_closed("se reemplazó por otra propuesta", old); }
        self.waiting_row(WAITING_CHOICE);
        ToolOutcome::Ask(match note { Some(why) => format!("{} {CHOOSE}", clean(&why, 400)), None => CHOOSE.into() })
    }

    pub(crate) fn launch_selection(&self) -> Option<View> {
        let slot = self.pending.lock().unwrap();
        match slot.as_ref()? {
            Pending::Selection(s) if s.expires_at >= crate::collector::now_ms() => Some(s.view.clone()),
            _ => None,
        }
    }

    /// Renews the deadline of the selection `id` while its picker is on screen, so the chooser stays until the user
    /// decides. A selection that already ran out, or is another one, is left as it is: nothing is brought back.
    pub(crate) fn hold_launch_selection(&self, id: &str) {
        let mut slot = self.pending.lock().unwrap();
        let now = crate::collector::now_ms();
        if let Some(Pending::Selection(s)) = slot.as_mut() {
            if s.view.id == id && s.expires_at >= now { s.expires_at = now + QUESTION_MS; }
        }
    }

    /// The TUI pulls the card from the live slot, not from a queue that can outlive the request.
    pub(crate) fn launch_approval(&self) -> Option<Approval> {
        let slot = self.pending.lock().unwrap();
        match slot.as_ref()? {
            Pending::LaunchApproval(approval, inner) if inner.expires_at() >= crate::collector::now_ms() => Some((**approval).clone()),
            _ => None,
        }
    }

    pub(crate) fn cancel_launch_selection(&self, id: &str) -> bool {
        let mut slot = self.pending.lock().unwrap();
        let matches = match slot.as_ref() {
            Some(Pending::Selection(s)) => s.view.id == id,
            Some(Pending::LaunchApproval(a, _)) => a.id == id,
            _ => false,
        };
        if !matches { return false; }
        let taken = slot.take();
        drop(slot);
        if let Some(token) = taken.as_ref().and_then(Pending::action_token) { self.assistant.reject_action(token); }
        if let Some(pending) = &taken { self.note_closed("el usuario canceló con Esc", pending); }
        true
    }

    pub(crate) fn choose_launch_model(&self, id: &str, model: &str) -> Result<(), String> {
        let _turn = self.turn.try_lock().map_err(|_| "AETHER sigue ocupado. Inténtalo de nuevo.".to_owned())?;
        let epoch = self.launch_epoch();
        let (mut request, mut danger, chosen_model, inferred_effort, levels) = {
            let slot = self.pending.lock().unwrap();
            let Some(Pending::Selection(s)) = slot.as_ref() else { return Err(STALE.into()) };
            if s.view.id != id || s.expires_at < crate::collector::now_ms() { return Err(STALE.into()); }
            let (lookup, inferred) = if s.view.program == "gentle-shell" {
                crate::terminal::gentle_profiles::normalize_bridge_model(model, None)
            } else {
                (model.to_owned(), None)
            };
            let choice = s.catalog.iter().find(|c| c.id == model || c.id == lookup).ok_or("El modelo no está disponible para este agente.")?;
            (s.request.clone(), s.danger.clone(), choice.id.clone(), inferred, choice.efforts.clone())
        };
        let (program, options) = request.options();
        let mut effort = options.effort.clone().or(inferred_effort);
        let profile = options.profile.as_deref();
        self.check_profile(profile)?;
        effort = effort.or_else(|| self.selected_profile(options).and_then(|p| p.orchestrator_thinking));
        if effort.as_deref().is_some_and(|e| !levels.as_ref().is_some_and(|levels| levels.contains(&e))) {
            return Err("El catálogo no confirma que ese modelo admita el esfuerzo solicitado.".into());
        }
        let launch = launch::validate(program, &chosen_model, effort.as_deref().unwrap_or_default(), profile.unwrap_or_default())?;
        let (pending, title, what, parts, expires_at) = match &mut request {
            Request::Agent { raw, then, no_task } => {
                raw.launch = launch;
                let (proposal, rejected, _) = self.assistant.propose_with(raw, None, true);
                let Some(IssuedProposal { token, proposal, target_label, danger: gate, expires_at, .. }) = proposal else {
                    return Err(rejected.unwrap_or_else(|| "No se pudo validar el inicio.".into()));
                };
                for risk in gate { if !danger.contains(&risk) { danger.push(risk); } }
                let title = clean(&proposal.title, 120);
                let what = launch_summary(&proposal, &target_label, then.as_ref(), (*no_task).then_some(NO_TASK));
                let parts = action_parts(&proposal, &target_label, then.as_ref(), (*no_task).then_some(NO_TASK), &[]);
                (Pending::Action { token, proposal, danger: danger.clone(), expires_at, then: then.take() }, title, what, parts, expires_at)
            }
            Request::Mission(_) | Request::Delegation(_) => {
                let op = match request {
                    Request::Mission(mut m) => {
                        m.launch = launch;
                        self.mission_repo_allowed(&m.plan.repo)?;
                        Op::Dispatch(m)
                    }
                    Request::Delegation(mut m) => {
                        m.mission.launch = launch;
                        self.delegation_ready(&m, true)?;
                        Op::Delegate(m)
                    }
                    Request::Agent { .. } => unreachable!(),
                };
                let what = format!("{}{}", op_summary(&op), op_details(&op));
                let expires_at = crate::collector::now_ms() + QUESTION_MS;
                let title = op.kind().into();
                let parts = op_parts(&op);
                (Pending::Op { op, danger: danger.clone(), expires_at }, title, what, parts, expires_at)
            }
        };
        let mut slot = self.pending.lock().unwrap();
        if self.launch_epoch() != epoch || self.plan_mode() || !matches!(slot.as_ref(), Some(Pending::Selection(s)) if s.view.id == id && s.expires_at >= crate::collector::now_ms()) {
            drop(slot);
            if let Pending::Action { token, .. } = pending { self.assistant.withdraw_unshown_action(&token); }
            return Err(STALE.into());
        }
        // No `question`: this card is published by the screen once the picker closes, with nothing said after it.
        let card = AetherEvent::Confirm { title, what, danger: danger.clone(), parts, question: String::new(), expires_at };
        *slot = Some(Pending::LaunchApproval(Box::new(Approval { id: id.into(), card }), Box::new(pending)));
        drop(slot);
        // A progress notification only. A queued notification cannot publish or restore a card.
        self.state(if danger.is_empty() { "esperando" } else { "peligro" });
        Ok(())
    }
}

pub(super) fn launch_summary(proposal: &Proposal, target: &str, then: Option<&Followup>, note: Option<&str>) -> String {
    let what = what_it_does(proposal, target);
    match (then, note) {
        (Some(t), _) => format!("{what} y pasarle esta tarea: «{}»", clean(&t.task, super::FIRST_TASK_CHARS)),
        (None, Some(note)) => format!("{what} {note}"),
        _ => what,
    }
}
