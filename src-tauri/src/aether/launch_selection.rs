//! A TUI selection is not an approval. It holds no executable action token.
use super::*;
use crate::assistant::actions::IssuedProposal;
use crate::terminal::{launch_models, protocol::LaunchOptions};

const CHOOSE: &str = "Elige el modelo del agente antes de confirmar su inicio.";
/// The same for a Gentle Shell launch, whose choice is the three.
const CHOOSE_GENTLE: &str = "Elige el perfil, el modelo y el esfuerzo del agente antes de confirmar su inicio.";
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
    /// Gentle Shell only: the profile and the effort are chosen beside the model. `None` for every other program (the
    /// model alone is chosen, as before) and when there is no model to choose.
    pub gentle: Option<GentleChoice>,
    /// Every program but Gentle Shell: why this agent and this model are recommended for the task, drawn above the
    /// models so the choice says what the recommendation is based on. Empty when nothing is recommended.
    pub about: Vec<String>,
    /// Every program but Gentle Shell: the model suggested for the task, marked « (recomendado)» when it is listed.
    pub recommended: Option<String>,
}

/// What a Gentle Shell launch chooses besides the model, and what marks each choice.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct GentleChoice {
    /// The saved profiles, as the launch validates them.
    pub profiles: Vec<crate::terminal::gentle_profiles::ProfileInfo>,
    /// The levels each of `View::models` accepts, in the same order; none where the catalog confirms none.
    pub efforts: Vec<Vec<String>>,
    /// What the request itself asked for (« (solicitado)»): the preselection where it asked for something.
    pub asked: LaunchOptions,
    /// What AETHER recommends for the task (« (recomendado)»): the preselection where the request asked for nothing.
    pub recommended: launch::Recommended,
}

#[derive(Clone, Debug)]
pub(crate) struct Approval {
    pub id: String,
    pub card: AetherEvent,
}

#[derive(Clone)]
pub(super) enum Request {
    Agent { raw: RawProposal, then: Option<Followup>, no_task: bool, recommended: Option<launch::Recommended> },
    Mission(Box<dispatch::tools::MissionRequest>),
    Delegation(Box<autonomy_tools::Delegation>),
}

impl Request {
    /// What AETHER recommends for this launch, when it is a Gentle Shell one.
    fn recommended(&self) -> Option<&launch::Recommended> {
        match self {
            Self::Agent { recommended, .. } => recommended.as_ref(),
            Self::Mission(m) => m.recommended.as_ref(),
            Self::Delegation(m) => m.mission.recommended.as_ref(),
        }
    }

    /// Why what the request chose was dropped, when it was (`dispatch_mission` with the launch choice available).
    fn note(&self) -> Option<String> {
        match self { Self::Mission(m) => m.note.clone(), Self::Delegation(m) => m.mission.note.clone(), Self::Agent { .. } => None }
    }

    /// The task the launch carries, without the closing line a mission adds to it; empty when there is none.
    fn task(&self) -> &str {
        let task = match self {
            Self::Agent { then, .. } => then.as_ref().map_or("", |t| t.task.as_str()),
            Self::Mission(m) => &m.task,
            Self::Delegation(m) => &m.mission.task,
        };
        task.strip_suffix(crate::aether::edit::handoff::FINISH_LINE).map_or(task, str::trim_end)
    }

    /// Why this agent was picked for the task (a mission's router reason); `None` for a direct start.
    fn agent_reason(&self) -> Option<&str> {
        match self {
            Self::Agent { .. } => None,
            Self::Mission(m) => Some(&m.reason),
            Self::Delegation(m) => Some(&m.mission.reason),
        }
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
    /// What the user is told while the choice is open: what is still to be chosen before the confirmation.
    pub(super) fn choose_text(&self) -> &'static str { if self.view.gentle.is_some() { CHOOSE_GENTLE } else { CHOOSE } }

    /// What is being asked, before the model is chosen: the program and, when there is one, the whole task.
    pub(super) fn summary(&self) -> String {
        let (program, _) = self.request.options();
        let missing = if self.view.gentle.is_some() { "falta elegir perfil, modelo y esfuerzo" } else { "falta elegir modelo" };
        match &self.request {
            Request::Agent { then, .. } => {
                let task = then.as_ref().map(|t| format!(" y pasarle esta tarea: «{}»", clean(&t.task, 800))).unwrap_or_default();
                format!("iniciar {program} ({missing}){task}")
            }
            Request::Mission(_) => format!("lanzar una misión con {program} ({missing})"),
            Request::Delegation(_) => format!("delegar una tarea a {program} ({missing})"),
        }
    }
}

impl Aether {
    pub(crate) fn enable_launch_selection(&self) { self.select_launch_model.store(true, Ordering::SeqCst); }

    fn saved_profile(&self, name: Option<&str>) -> Option<crate::terminal::gentle_profiles::ProfileInfo> {
        let name = crate::terminal::gentle_profiles::canonical_name(name?);
        self.profiles().into_iter().find(|p| p.name == name)
    }

    pub(super) fn launch_epoch(&self) -> (u64, u64) {
        (self.epoch.load(Ordering::SeqCst), self.launch_reset.load(Ordering::SeqCst))
    }

    pub(super) fn stage_launch(&self, request: Request, danger: Vec<String>, epoch: (u64, u64)) -> ToolOutcome {
        use crate::terminal::gentle_profiles::{canonical_model, canonical_name};
        let (program, options) = request.options();
        let gentle_shell = program == crate::terminal::protocol::PROGRAM_GENTLE_SHELL;
        let profiles = if options.profile.is_some() || gentle_shell { self.profiles() } else { Vec::new() };
        let profile = options.profile.as_deref().map(canonical_name).and_then(|name| profiles.iter().find(|p| p.name == name));
        let preferred = options.model.clone().or_else(|| profile.and_then(|p| p.orchestrator_model.clone())).map(|m| {
            if gentle_shell { canonical_model(&m) } else { m }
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
        // Gentle Shell with something to choose: the profile and the effort are chosen too, each against what the
        // request asked for and what is recommended for the task.
        let gentle = if gentle_shell && !models.is_empty() {
            Some(GentleChoice {
                efforts: catalog.iter().map(|c| c.efforts.iter().flatten().map(|e| (*e).to_owned()).collect()).collect(),
                asked: LaunchOptions {
                    model: options.model.as_deref().map(canonical_model).filter(|m| models.contains(m)),
                    effort: options.effort.clone(),
                    profile: profile.map(|p| p.name.clone()),
                },
                recommended: request.recommended().cloned().unwrap_or_default(),
                profiles,
            })
        } else { None };
        // Every other program: why this agent and which model suit the task, so the choice explains its recommendation.
        let (about, recommended) = if gentle.is_none() && !models.is_empty() {
            let (model, why) = self.model_advice(program, request.task());
            let said = |prefix: &str, text: &str| Some(text.trim()).filter(|t| !t.is_empty()).map(|t| format!("{prefix}: {t}"));
            let about = [request.agent_reason().and_then(|r| said("Agente", r)), said("Recomendación", &why)].into_iter().flatten().collect();
            (about, model.filter(|m| models.contains(m)))
        } else { (Vec::new(), None) };
        let view = View { id: uuid::Uuid::new_v4().to_string(), program: program.to_owned(), preferred: preferred.filter(|p| models.contains(p)), models, catalog_available, note: note.clone(), gentle, about, recommended };
        let choose = if view.gentle.is_some() { CHOOSE_GENTLE } else { CHOOSE };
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
        ToolOutcome::Ask(match note { Some(why) => format!("{} {choose}", clean(&why, 400)), None => choose.into() })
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

    /// The model alone: the effort and the profile stay the request's own.
    pub(crate) fn choose_launch_model(&self, id: &str, model: &str) -> Result<String, String> { self.choose_launch(id, model, None, None) }

    /// The user's choice for the pending launch `id`: what the card then says and what the yes launches. For `effort`
    /// and `profile`, `None` keeps the request's own value, `Some("")` is none and `Some(x)` sets it. Everything is
    /// validated as the request's own choice is: the model against the catalog, the effort against the levels the
    /// catalog confirms for that model, the profile against the saved ones. `Ok` carries what the chat says about the
    /// choice (`confirmation`): the model chosen and the task it is for.
    pub(crate) fn choose_launch(&self, id: &str, model: &str, effort: Option<&str>, profile: Option<&str>) -> Result<String, String> {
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
        let chosen = |text: &str| Some(text.trim().to_owned()).filter(|t| !t.is_empty());
        let profile: Option<String> = match profile { Some(p) => chosen(p), None => options.profile.clone() };
        self.check_profile(profile.as_deref())?;
        let effort: Option<String> = match effort {
            Some(e) => chosen(&e.to_ascii_lowercase()),
            // Not chosen here: the request's own, else what the model's spelling carries, else the profile's.
            None => options.effort.clone().or(inferred_effort).or_else(|| self.saved_profile(profile.as_deref()).and_then(|p| p.orchestrator_thinking)),
        };
        if effort.as_deref().is_some_and(|e| !levels.as_ref().is_some_and(|levels| levels.contains(&e))) {
            return Err("El catálogo no confirma que ese modelo admita el esfuerzo solicitado.".into());
        }
        let launch = launch::validate(program, &chosen_model, effort.as_deref().unwrap_or_default(), profile.as_deref().unwrap_or_default())?;
        let confirmed = confirmation(program, &launch, request.task());
        let (pending, title, what, parts, expires_at) = match &mut request {
            Request::Agent { raw, then, no_task, recommended } => {
                let recommended = recommended.as_ref();
                raw.launch = launch;
                let (proposal, rejected, _) = self.assistant.propose_with(raw, None, true);
                let Some(IssuedProposal { token, proposal, target_label, danger: gate, expires_at, .. }) = proposal else {
                    return Err(rejected.unwrap_or_else(|| "No se pudo validar el inicio.".into()));
                };
                for risk in gate { if !danger.contains(&risk) { danger.push(risk); } }
                let title = clean(&proposal.title, 120);
                let what = launch_summary(&proposal, &target_label, then.as_ref(), (*no_task).then_some(NO_TASK), recommended);
                // As in `act_noted`: a yes here also saves a folder outside the roots (`actions::folders`).
                let what = if self.assistant.folder_to_remember(&token).is_some() { format!("{what}, y recordar esta carpeta para no volver a preguntar") } else { what };
                let parts = action_parts(&proposal, &target_label, then.as_ref(), (*no_task).then_some(NO_TASK), &[], recommended);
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
        Ok(confirmed)
    }
}

/// What the chat says once the launch choice is made: «Escogiste el modelo X (esfuerzo Y, perfil Z) para la tarea «T».»,
/// and that the start still waits for its confirmation. A start without a task says which agent it is for instead.
pub(super) fn confirmation(program: &str, launch: &LaunchOptions, task: &str) -> String {
    let label = crate::assistant::actions::launch::label(program);
    let model = launch.model.as_deref().map_or_else(|| "por defecto".to_owned(), |m| clean(m, 80));
    let beside: Vec<String> = [launch.effort.as_deref().map(|e| format!("esfuerzo {}", clean(e, 20))), launch.profile.as_deref().map(|p| format!("perfil {}", clean(p, 60)))]
        .into_iter().flatten().collect();
    let beside = if beside.is_empty() { String::new() } else { format!(" ({})", beside.join(", ")) };
    let task = dispatch::router::brief(task, CONFIRMED_TASK_CHARS);
    let what = if task.is_empty() { format!("iniciar {label} sin tarea") } else { format!("la tarea «{task}»") };
    format!("Escogiste el modelo {model}{beside} para {what}. Falta confirmar el inicio de {label}.")
}

/// Characters of the task the choice's confirmation names: enough to tell which request it answers.
const CONFIRMED_TASK_CHARS: usize = 120;

/// `recommended`: what AETHER advises for a Gentle Shell start whose choice was just made; `None` anywhere else.
pub(super) fn launch_summary(proposal: &Proposal, target: &str, then: Option<&Followup>, note: Option<&str>, recommended: Option<&launch::Recommended>) -> String {
    let what = start_text(proposal, target, recommended);
    match (then, note) {
        (Some(t), _) => format!("{what} y pasarle esta tarea: «{}»", clean(&t.task, super::FIRST_TASK_CHARS)),
        (None, Some(note)) => format!("{what} {note}"),
        _ => what,
    }
}
