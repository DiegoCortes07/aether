//! The launch choice of the TUI: agent, model, effort, mode and profile, picked on one screen that is also the whole
//! confirmation of the launch.
//!
//! - A pending `Selection` holds no executable action token. Choosing derives the exact launch (`choose_launch_with_mode`, a
//!   `LaunchApproval`), and the same Enter then starts it (`launch_chosen`): the chat asks nothing after it.
//! - The screen says what it approves besides the choice (`Facts`): where the agent works, what goes with the task, what
//!   else starts and the risks of the task. `launch_chosen` covers exactly that. A risk the screen did not say, a decision
//!   of its own (`Approval::asks`) or a choice typed in the chat keeps the card, with its «sí» or its phrase.
use super::*;
use super::compute::auto::chat::{Errand, LaunchIntent};
use crate::assistant::actions::IssuedProposal;
use crate::terminal::{launch_models, protocol::{LaunchOptions, PROGRAM_AGY, PROGRAM_GENTLE_SHELL, PROGRAM_OPENCODE}};
use aether_run::agent::{swarm_prompt, LaunchMode};

const CHOOSE: &str = "Elige el modelo del agente para lanzarlo.";
const CHOOSE_OPENCODE: &str = "Elige un modelo de OpenCode, o continúa sin elegirlo, para lanzar el agente.";
/// The same for a launch whose catalog confirms efforts beside the model (Claude Code, Codex): both are chosen.
const CHOOSE_EFFORT: &str = "Elige el modelo y el esfuerzo del agente para lanzarlo.";
/// The same for a Gentle Shell launch, whose choice is the three.
const CHOOSE_GENTLE: &str = "Elige el perfil, el modelo y el esfuerzo del agente para lanzarlo.";
pub(super) const STALE: &str = "La solicitud de inicio ya no está pendiente.";
const NO_MODEL_CHOSEN: &str = "sin elegir modelo";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct View {
    pub id: String,
    pub program: String,
    pub models: Vec<String>,
    pub preferred: Option<String>,
    pub catalog_available: bool,
    /// The VM supplies a default even when this PC has no model catalogue.
    pub cloud_default: bool,
    /// Provenance of the frozen list, distinct from request warnings returned to the caller.
    pub catalog_note: Option<String>,
    /// Why what the request chose was dropped (an unknown model, an effort the model does not take, a profile that is
    /// not saved): the choice opens instead of a refusal and says this above its list.
    pub note: Option<String>,
    /// Gentle Shell only: the profile and the effort are chosen beside the model. `None` for every other program (the
    /// model alone is chosen, as before) and when there is no model to choose.
    pub gentle: Option<GentleChoice>,
    /// Every program but Gentle Shell (whose levels are in `gentle`): the efforts each of `models` accepts beside it, in
    /// the same order, as `recommend_agent` offers them (`dispatch::models::choices`); none where the catalog confirms
    /// none or the effort is part of the model id (Antigravity). With any, the effort is chosen after the model.
    pub efforts: Vec<Vec<String>>,
    /// The effort the request itself asked for (« (solicitado)»), for every program but Gentle Shell.
    pub effort: Option<String>,
    pub mode: Option<LaunchMode>,
    /// Antigravity's /swarm needs a first task. An idle launch must never type anything.
    pub swarm_available: bool,
    /// What the recommendation is for, in a few words («para interfaz», «para revisión de un diff · cuota baja en
    /// Claude»): written beside the recommended row, so the reason is read where the choice is made and is about that
    /// row. It names no model. Empty when nothing is recommended.
    pub brief: String,
    /// Every program but Gentle Shell: the model suggested for the task, marked « (recomendado)» when it is listed.
    pub recommended: Option<String>,
    /// Which of `models` are among the best answers to the task across every agent (`ranking::top`), with their place in
    /// them. The recommended one says its own in `brief`.
    pub places: Vec<(String, usize)>,
    /// The task the launch carries, on one line (empty when there is none).
    pub task: String,
    /// «Label: why»: why this agent is offered for the task; what a mission that switches to it says it was picked for.
    pub reason: String,
    /// Whether this request can be represented faithfully by the typed `cloud_machine` agent action.
    pub cloud_available: bool,
    /// Why the VM route is not offered, if this request includes unsupported state.
    pub cloud_note: Option<String>,
    /// The router puts this agent first for the task (★ on its tab).
    pub star: bool,
    /// Every agent the host can start for the task, as a choice of its own (same `id`, no tabs of its own), in the order
    /// of the task's chain; this choice's own program is among them. Picking on another tab launches that agent instead.
    /// Empty when the host could not say which programs it starts: the choice is of this program alone.
    pub tabs: Vec<View>,
    /// Profiles supported by Aether's VM path, separate from host-local ranked tabs.
    pub cloud_tabs: Vec<View>,
    /// What choosing approves besides the agent, whichever tab it is made on. Empty on the tabs' own views.
    pub facts: Facts,
}

/// What the launch screen says besides the choice, because choosing is the whole confirmation of the launch. Every text is
/// already cleaned and bounded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Facts {
    /// Where the agent will work: a branch and a folder of its own, or a folder as it is.
    pub place: String,
    /// What else goes with the launch, one fact each: shared images, the chat's history, the agents its brief mentions.
    pub also: Vec<String>,
    /// The launches queued behind this one that the same choice starts.
    pub queued: Vec<Queued>,
    /// Why the task is risky, in the gate's own words: choosing authorizes these reasons and no other.
    pub danger: Vec<String>,
    /// The choice starts nothing yet: a decision of its own is asked after it in the chat (`Approval::asks`).
    pub asks: bool,
}

/// A launch queued behind another one, as the screen of the first says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Queued {
    /// «slug» with its agent, its place and the start of its brief.
    pub text: String,
    /// It names no model of its own: it starts with what is chosen for this agent, and only if that is the agent chosen.
    pub follows: Option<String>,
}

/// What a Gentle Shell launch chooses besides the model, and what marks each choice.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct GentleChoice {
    /// The saved profiles, as the launch validates them.
    pub profiles: Vec<crate::terminal::gentle_profiles::ProfileInfo>,
    /// The providers each of `profiles` observably uses, in the same order: `claude`, `codex`, `agy`, `deepseek` or
    /// another provider's own prefix, read from the models of its roles and never from its name. None where no model
    /// says: the profile is then offered as one without an identified provider.
    pub providers: Vec<Vec<String>>,
    /// The levels each of `View::models` accepts, in the same order; none where the catalog confirms none.
    pub efforts: Vec<Vec<String>>,
    /// What the request itself asked for (« (solicitado)»): the preselection where it asked for something.
    pub asked: LaunchOptions,
    /// What AETHER recommends for the task (« (recomendado)»): the preselection where the request asked for nothing.
    pub recommended: launch::Recommended,
}

#[derive(Clone)]
pub(crate) struct Approval {
    pub id: String,
    pub card: AetherEvent,
    /// The selection the user can revisit from a TUI confirmation.
    selection: Option<Arc<Selection>>,
    /// The launch waits for a decision that is not which agent, model or effort (whether an edit of AETHER is kept or
    /// taken back, or a spending cap already reached): no choice on the launch screen answers it, so its card always asks.
    asks: bool,
}

impl Approval {
    /// What the chat said to ask for the choice, which the choice already answered.
    pub(crate) fn superseded_choice(&self) -> Option<&str> { self.selection.as_deref().map(|s| s.asked.as_str()) }

    /// Whether choosing `id` on the launch screen, which said the risks `accepted`, is all the confirmation this launch
    /// needs: it is that launch, it asks nothing else, and it has no risk the screen did not say.
    pub(crate) fn settled_by(&self, id: &str, accepted: &[String]) -> bool {
        let AetherEvent::Confirm { danger, .. } = &self.card else { return false };
        self.id == id && !self.asks && danger.iter().all(|risk| accepted.contains(risk))
    }
}

/// The choice the user just made on the launch screen: the launch it is of, and the risks that screen said.
pub(super) struct Picked<'a> { id: &'a str, accepted: &'a [String] }

impl Picked<'_> {
    /// Whether the question open now is exactly the launch chosen there, still valid and settled by that choice.
    pub(super) fn covers(&self, open: Option<&Pending>, now: u64) -> bool {
        matches!(open, Some(Pending::LaunchApproval(approval, inner)) if now <= inner.expires_at()
            && approval.settled_by(self.id, self.accepted) && inner.danger().iter().all(|risk| self.accepted.contains(risk)))
    }
}

#[derive(Clone)]
pub(super) enum Request {
    Agent { raw: RawProposal, then: Option<Followup>, no_task: bool, recommended: Option<launch::Recommended> },
    Mission(Box<dispatch::tools::MissionRequest>),
    Delegation(Box<autonomy_tools::Delegation>),
}

impl Request {
    /// Shared-image folder key of a staged mission or delegation that already wrote temporary copies.
    fn shared_mission_key(&self) -> Option<String> {
        match self {
            Self::Mission(m) if !m.shared_images.is_empty() => Some(shared_images::mission_key(&m.id)),
            Self::Delegation(m) if !m.mission.shared_images.is_empty() => Some(shared_images::mission_key(&m.mission.id)),
            _ => None,
        }
    }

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
        dispatch::tools::task_without_closing_instruction(task)
    }

    /// What the agent is for, in the words the user approves it by: a delegation's objective (its typed task only points to
    /// the handoff), else the task it gets. Empty for a start without one.
    fn purpose(&self) -> &str {
        match self {
            Self::Delegation(d) => d.mission.purpose(),
            _ => self.task(),
        }
    }

    /// Where the launch works, as its spending caps are looked up.
    fn folder(&self) -> &std::path::Path {
        match self {
            Self::Agent { raw, .. } => std::path::Path::new(&raw.target_session),
            Self::Mission(m) => &m.plan.repo,
            Self::Delegation(d) => &d.mission.plan.repo,
        }
    }

    /// The task as the router read it, what the agent tabs and the recommendations are worked out from: `task` for every
    /// request but a delegation, whose typed task is only the pointer to its handoff.
    fn routed(&self) -> &str {
        match self {
            Self::Delegation(d) if !d.routed.trim().is_empty() => &d.routed,
            _ => self.task(),
        }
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

    /// Prepare the single guarded write on a copy of the request. Retrying delivery must send exactly
    /// this text, while reopening the picker must still have the original, unprefixed task.
    fn apply_swarm(&mut self) -> Result<(), String> {
        let (task, images) = match self {
            Self::Agent { then: Some(next), no_task: false, .. } => (&mut next.task, next.images.len()),
            Self::Agent { .. } => return Err("El modo /swarm necesita una tarea inicial.".into()),
            Self::Mission(m) => (&mut m.task, 0),
            Self::Delegation(d) => (&mut d.mission.task, 0),
        };
        if task.trim().is_empty() { return Err("El modo /swarm necesita una tarea inicial.".into()); }
        let prompt = swarm_prompt(task);
        if first_message_size(&prompt, images) > FIRST_TASK_CHARS {
            return Err(format!("Con /swarm la tarea inicial supera {FIRST_TASK_CHARS} caracteres. Acórtala o desactiva el modo."));
        }
        *task = prompt;
        Ok(())
    }

    /// The options a read-only host compatibility check needs for `program` before the model selector: whether this
    /// launch will carry the mission's `missionWeb` and worktree's shared Cargo flag, and for Gentle Shell whether a
    /// profile or model will need the host handoff. Another agent tab drops this request's own model and effort.
    fn host_check_options(&self, program: &str, own: bool) -> LaunchOptions {
        let mut options = match self {
            Self::Agent { raw, .. } => {
                let shared = raw.launch.shared_cargo_target
                    && crate::terminal::worktree_target::for_checkout(std::path::Path::new(&raw.target_session)).is_some();
                if own { LaunchOptions { shared_cargo_target: shared, ..raw.launch.clone() } }
                else { LaunchOptions { shared_cargo_target: shared, ..LaunchOptions::default() } }
            }
            Self::Mission(m) => m.host_check_options_for(program, own),
            Self::Delegation(d) => d.mission.host_check_options_for(program, own),
        };
        if !own {
            options.model = None;
            options.effort = None;
            options.mode = None;
            options.profile = None;
            options.permissions = None;
        }
        if program == crate::terminal::protocol::PROGRAM_GENTLE_SHELL
            && options.model.is_none() && options.effort.is_none() && options.profile.is_none()
        {
            options.profile = Some("probe".into());
        }
        options
    }

    fn cloud_source(&self) -> Result<(String, String), &'static str> {
        let (folder, task) = match self {
            Self::Agent { raw, then, no_task, .. } => {
                if *no_task || then.as_ref().is_some_and(|next| !next.images.is_empty()) {
                    return Err("La máquina virtual no admite inicios sin tarea ni imágenes adjuntas.");
                }
                (raw.target_session.clone(), self.task().to_owned())
            }
            Self::Mission(m) => {
                if !m.shared_images.is_empty() { return Err("La máquina virtual no recibe las imágenes de este chat; este encargo se inicia en Este PC."); }
                // Its reason is kept apart from its task, and the task is all that would travel.
                if m.motive.is_some() { return Err("El motivo de esta misión no está en su tarea y la máquina virtual no lo recibiría; pídela otra vez con su handoff."); }
                (m.plan.repo.to_string_lossy().into_owned(), self.task().to_owned())
            }
            // Its typed task only points to a file of this PC: the text of the handoff travels instead (`cloud_launch`).
            Self::Delegation(d) => {
                if let Some(why) = d.stays_here() { return Err(why); }
                (d.mission.plan.repo.to_string_lossy().into_owned(), self.purpose().to_owned())
            }
        };
        if !absolute_folder(&folder) { return Err("La máquina virtual necesita la carpeta absoluta original del proyecto."); }
        if task.trim().is_empty() { return Err("La máquina virtual necesita la tarea original del agente.".into()); }
        Ok((folder, task))
    }

    /// The launch goes to `program` instead (the user picked on its tab). What the request chose (model, effort, profile,
    /// the note about it) was for the other agent and is dropped; `recommended` and `reason` are the new agent's.
    fn switch_to(&mut self, program: &str, recommended: Option<launch::Recommended>, reason: &str) {
        let mission = |m: &mut dispatch::tools::MissionRequest| {
            m.program = program.to_owned();
            m.label = launch::label(program).to_owned();
            m.reason = reason.to_owned();
            m.launch = LaunchOptions::default();
            m.note = None;
            m.recommended = recommended.clone();
        };
        match self {
            Self::Agent { raw, recommended: rec, .. } => {
                raw.payload = program.to_owned();
                raw.launch = LaunchOptions { shared_cargo_target: raw.launch.shared_cargo_target, ..LaunchOptions::default() };
                *rec = recommended.clone();
            }
            Self::Mission(m) => mission(m),
            Self::Delegation(d) => mission(&mut d.mission),
        }
    }
}

/// The one agent launch authorized by finishing the VM picker.
enum CloudLaunch {
    /// The task itself, through the same typed call the chat makes.
    Task(Call, Option<LaunchMode>),
    /// A mission whose task is its handoff.
    Handoff(Errand),
}

#[derive(Clone)]
pub(super) struct Selection {
    view: View,
    /// What the chat said to ask for this choice.
    asked: String,
    /// The original backlog gate stays stable if the TUI gives a reopened chooser a new scope id.
    backlog_id: String,
    catalog: Vec<launch_models::Choice>,
    /// The catalog of every other tab's program, what a choice made on that tab is validated against.
    catalogs: Vec<(String, Vec<launch_models::Choice>)>,
    request: Request,
    pub danger: Vec<String>,
    pub expires_at: u64,
}

/// Brief per-agent time-limit notice shown on cloud VM tabs before launch confirmation.
const CLOUD_AGENT_LIMIT_NOTE: &str = "Límite: máx. 4 h por agente en la VM";

impl View {
    /// Project the same frozen model list into a VM choice. Neither local ranking, login profiles,
    /// host compatibility nor recommendations based on the PC's remaining quota apply to this account.
    fn cloud_tab(id: &str, agent: &str, catalog: &[launch_models::Choice], request: &Request) -> Self {
        let mut tab = Self {
            id: id.to_owned(), program: agent.to_owned(), cloud_available: true, cloud_default: true,
            swarm_available: agent == PROGRAM_AGY && !request.task().is_empty(),
            catalog_note: Some(CLOUD_AGENT_LIMIT_NOTE.to_owned()),
            ..Self::default()
        };
        for choice in catalog {
            if aether_run::agent::validate_model(agent, &choice.id).is_err() { continue; }
            tab.models.push(choice.id.clone());
            tab.efforts.push(choice.efforts.iter().flatten().copied()
                .filter(|level| aether_run::agent::validate_effort(agent, level).is_ok()).map(str::to_owned).collect());
        }
        tab.catalog_available = !tab.models.is_empty();
        let (requested, options) = request.options();
        if requested == agent && options.profile.is_none() {
            tab.preferred = options.model.clone().filter(|model| tab.models.contains(model));
            tab.effort = options.effort.clone();
            tab.mode = options.mode;
        }
        tab
    }

    /// Whether the effort is chosen after the model, outside Gentle Shell: some model of the catalog accepts one.
    pub(crate) fn chooses_effort(&self) -> bool { self.gentle.is_none() && self.efforts.iter().any(|e| !e.is_empty()) }

    /// What the user is told while the choice is open: what is still to be chosen for the launch.
    fn choose_text(&self) -> &'static str {
        if self.program == PROGRAM_OPENCODE { CHOOSE_OPENCODE } else if self.gentle.is_some() { CHOOSE_GENTLE } else if self.chooses_effort() { CHOOSE_EFFORT } else { CHOOSE }
    }
}

impl Selection {
    /// Stable launch identity shared from selection through approval (and across expiry).
    pub(super) fn id(&self) -> &str { &self.view.id }

    /// Shared-image folder key of a staged mission or delegation that already wrote temporary copies.
    pub(super) fn shared_mission_key(&self) -> Option<String> {
        self.request.shared_mission_key()
    }

    fn cloud_launch(&self, program: Option<&str>, launch: &LaunchOptions) -> Result<CloudLaunch, String> {
        if !self.view.cloud_available {
            return Err(self.view.cloud_note.clone().unwrap_or_else(|| "La máquina virtual no está disponible para esta solicitud.".into()));
        }
        if !self.danger.is_empty() { return Err("La nube no se ofrece para encargos que requieren esta confirmación de riesgo.".into()); }
        if !self.view.facts.queued.is_empty() { return Err("La nube no puede iniciar una selección que también ejecutaría encargos en cola.".into()); }
        if self.request.shared_mission_key().is_some() { return Err("La nube no admite imágenes compartidas de esta selección.".into()); }
        if launch.profile.is_some() { return Err("Los perfiles guardados en este PC no se envían a la máquina virtual.".into()); }
        let agent = program.unwrap_or(&self.view.program).trim();
        if !self.view.cloud_tabs.iter().any(|tab| tab.program == agent) {
            return Err("Ese agente no está entre los que ofrece esta elección.".into());
        }
        let (folder, task) = self.request.cloud_source().map_err(str::to_owned)?;
        match &self.request {
            Request::Delegation(delegation) => delegation.errand(folder, agent, launch).map(CloudLaunch::Handoff),
            _ => cloud_agent_call(&folder, &task, agent, launch.model.as_deref(), launch.effort.as_deref()).map(|call| CloudLaunch::Task(call, launch.mode)),
        }
    }

    /// What the user is told while the choice is open: what is still to be chosen for the launch.
    pub(super) fn choose_text(&self) -> &'static str { self.view.choose_text() }

    /// What is being asked, before the model is chosen: the program and, when there is one, the whole task.
    pub(super) fn summary(&self) -> String {
        let (program, _) = self.request.options();
        let missing = if program == PROGRAM_OPENCODE {
            "falta elegir si usar un modelo"
        } else if self.view.gentle.is_some() {
            "falta elegir perfil, modelo y esfuerzo"
        } else if self.view.chooses_effort() { "falta elegir modelo y esfuerzo" } else { "falta elegir modelo" };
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

    /// Asking for the tab again is not a choice. Keep the validated task, options,
    /// warnings and deadline together instead of discarding them and planning twice.
    pub(super) fn repeat_picker(&self, text: &str) -> Option<String> {
        if text.len() > 160 || self.accepting_batch.load(Ordering::SeqCst) || self.read_only_host() { return None; }
        let folded = investigation_intent::fold(text.trim().trim_end_matches(['.', '!'])).replace('ñ', "n");
        let words = folded.split_whitespace().collect::<Vec<_>>();
        let ["abre" | "muestra" | "muestrame" | "enviame" | "dame", rest @ ..] = words.as_slice() else { return None };
        let tail = match rest {
            ["la", "pestana", "de", "agente" | "agentes", tail @ ..]
            | ["el", "selector", "de", "agente" | "agentes", tail @ ..] => tail,
            _ => return None,
        };
        let purpose = match tail {
            [] => true,
            ["para", why @ ..] => {
                let why = why.strip_prefix(&["yo"]).unwrap_or(why);
                matches!(why, ["elegir" | "eligir" | "escoger", ..])
                    && why.iter().skip(1).all(|w| matches!(*w, "el" | "un" | "agente" | "modelo" | "cual" | "va" | "a" | "hacer" | "la" | "tarea"))
            }
            _ => false,
        };
        if !purpose { return None; }
        let slot = self.pending.lock().unwrap();
        let Pending::Selection(selection) = slot.as_ref()? else { return None };
        (selection.expires_at >= crate::collector::now_ms()).then(|| selection.asked.clone())
    }

    fn saved_profile(&self, name: Option<&str>) -> Option<crate::terminal::gentle_profiles::ProfileInfo> {
        let name = crate::terminal::gentle_profiles::canonical_name(name?);
        self.profiles().into_iter().find(|p| p.name == name)
    }

    pub(super) fn launch_epoch(&self) -> (u64, u64) {
        (self.epoch.load(Ordering::SeqCst), self.launch_reset.load(Ordering::SeqCst))
    }

    pub(super) fn stage_launch(&self, request: Request, danger: Vec<String>, epoch: (u64, u64)) -> ToolOutcome {
        self.stage_launch_with_means(request, danger, epoch, None)
    }

    pub(super) fn stage_launch_with_means(
        &self,
        request: Request,
        danger: Vec<String>,
        epoch: (u64, u64),
        precomputed: Option<dispatch::ranking::Means>,
    ) -> ToolOutcome {
        let (program, _) = request.options();
        let program = program.to_owned();
        // Every agent the host can start for the task, best first; the request's own agent keeps its own choices.
        let means = precomputed.unwrap_or_else(|| {
            let programs = self.assistant.terminals().and_then(|t| t.programs().ok()).unwrap_or_default();
            self.means(programs)
        });
        let ranked = dispatch::router::ranked(request.routed(), &means);
        let top = dispatch::router::recommend(request.routed(), &means).map(|r| r.top).unwrap_or_default();
        let id = uuid::Uuid::new_v4().to_string();
        let own = ranked.iter().find(|r| r.program == program);
        let (mut view, catalog) = self.launch_view(&id, &program, &request, true, own, &top, &means);
        let mut catalogs = Vec::new();
        if !ranked.is_empty() {
            let mut tabs = if own.is_none() { vec![view.clone()] } else { Vec::new() };
            for r in &ranked {
                if r.program == program { tabs.push(view.clone()); continue; }
                let (tab, catalog) = self.launch_view(&id, &r.program, &request, false, Some(r), &top, &means);
                catalogs.push((r.program.clone(), catalog));
                tabs.push(tab);
            }
            view.tabs = tabs;
        }
        // Missing local executables must not remove choices from the VM or become launchable on this PC.
        if view.cloud_available && danger.is_empty() {
            for agent in aether_run::agent::profiles() {
                let extra;
                let choices = if agent == program { &catalog }
                    else if let Some((_, choices)) = catalogs.iter().find(|(p, _)| p == agent) { choices }
                    else {
                        extra = self.launch_catalog(agent).0.unwrap_or_default();
                        &extra
                    };
                let mut tab = View::cloud_tab(&id, agent, choices, &request);
                if tab.note.is_none() {
                    tab.note = self.cloud_auth_profile_warning(agent);
                }
                view.cloud_tabs.push(tab);
            }
        }
        view.facts = self.launch_facts(&request, &danger);
        if !danger.is_empty() {
            view.cloud_available = false;
            view.cloud_note.get_or_insert_with(|| "La nube no se ofrece para encargos que requieren esta confirmación de riesgo.".into());
        }
        // A risky task is chosen knowing it: the exact reasons are said from the start, here and on the screen itself.
        let choose = if danger.is_empty() { view.choose_text().to_owned() } else {
            format!("{} Ojo: el encargo {}. Elegir en la pantalla de inicio también autoriza ese riesgo.", view.choose_text(), danger.join("; "))
        };
        let asked = match &view.note { Some(why) => format!("{} {choose}", clean(why, 400)), None => choose };
        let _asking = self.asking_alone();
        let mut slot = self.pending.lock().unwrap();
        if self.launch_epoch() != epoch || self.read_only_host() || self.stop.load(Ordering::SeqCst) {
            drop(slot);
            if let Some(key) = request.shared_mission_key() {
                shared_images::release(&shared_images::base(), &key);
            }
            // A refusal, so the answer names the launch that did not happen (`unrun_note`).
            return ToolOutcome::Result(format!("refused: {STALE}"));
        }
        self.question_is_mine();
        let old = slot.replace(Pending::Selection(Box::new(Selection { backlog_id: id.clone(), view, asked: asked.clone(), catalog, catalogs, request, danger, expires_at: crate::assistant::actions::NO_DEADLINE })));
        drop(slot);
        *self.cloud_warm.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        if let Some(old) = &old {
            self.discard_prepared(old);
            self.note_closed("se reemplazó por otra propuesta", old);
        }
        self.waiting_row(WAITING_CHOICE);
        ToolOutcome::Ask(asked)
    }

    /// What the launch screen says of `request` besides its choices (`Facts`): everything the user approves by choosing.
    /// The launches queued behind it are read when the screen opens (`launch_selection`).
    fn launch_facts(&self, request: &Request, danger: &[String]) -> Facts {
        let (place, images, saved) = match request {
            Request::Agent { raw, then, .. } => {
                // Fast-path when `target_session` is already an existing literal absolute folder under a saved root:
                // avoids `assistant.launch_place(raw)` calling `term.programs()` + `term.list()` again just for
                // display text (`choose_launch_held_with_selection` still enforces the full spawn gate).
                let fast_in_root = crate::assistant::actions::is_literal_absolute_path(&raw.target_session)
                    .then(|| workspace::real_path(std::path::Path::new(raw.target_session.trim())).ok())
                    .flatten()
                    .filter(|real| real.is_dir() && self.roots().iter().any(|r| {
                        workspace::real_path(std::path::Path::new(r)).is_ok_and(|root| real.starts_with(root))
                    }))
                    .map(|real| (real.to_string_lossy().into_owned(), None));
                let (folder, saved) = fast_in_root
                    .or_else(|| self.assistant.launch_place(raw))
                    .unwrap_or_else(|| (raw.target_session.clone(), None));
                let reason = dispatch::worktree::inspect_folder_git_state(std::path::Path::new(&folder));
                (dispatch::tools::folder_place_for(&folder, reason), then.as_ref().map_or(0, |t| t.images.len()), saved.is_some())
            }
            Request::Mission(m) => (m.place_text(), m.shared_images.len(), false),
            Request::Delegation(d) => (d.mission.place_text(), d.mission.shared_images.len(), false),
        };
        let mut also = Vec::new();
        match images { 0 => {} 1 => also.push("comparte con el agente 1 imagen de este chat".to_owned()), n => also.push(format!("comparte con el agente {n} imágenes de este chat")) }
        // As in `act_noted`: a yes here also saves a folder outside the roots (`actions::folders`).
        if saved { also.push("recuerdo esta carpeta para no volver a preguntar por ella".to_owned()); }
        let mut asks = false;
        if let Request::Delegation(d) = request {
            if d.history_preview().is_some() { also.push("el encargo incluye el historial de este chat".to_owned()); }
            if let Some(related) = d.related_note() { also.push(format!("el encargo habla de otros agentes: {}", clean(&related.replace('\n', " · "), FACT_CHARS))); }
            if let Some(edit) = d.checkpoint.as_ref().filter(|_| !d.keep) {
                asks = true;
                also.push(format!("antes te pregunto en el chat si conservo mi cambio en {}", clean(&edit.named(), 200)));
            }
        }
        if self.budget_gate(request.folder(), true).exceeded.is_some() {
            asks = true;
            also.push("el presupuesto está agotado: antes te pregunto en el chat".to_owned());
        }
        Facts { place, also, queued: Vec::new(), danger: danger.to_vec(), asks }
    }

    fn launch_catalog(&self, program: &str) -> (Option<Vec<launch_models::Choice>>, Option<String>) {
        #[cfg(test)]
        if let Some(choices) = self.launch_fixture.lock().unwrap().clone() {
            return ((!choices.is_empty()).then_some(choices), None);
        }
        launch_models::selection(program)
    }

    /// The choice of one agent for the request: its models and, for Gentle Shell, its profiles, efforts and recommended
    /// profile; what it is and why it is offered (`about`, from `ranked`); and its catalog. `own`: this is the request's
    /// own program, whose model, effort, profile and note are the request's; any other starts from nothing asked. `top`: the
    /// best answers to the task across every agent, the first of which wears the star.
    #[allow(clippy::too_many_arguments)]
    fn launch_view(&self, id: &str, program: &str, request: &Request, own: bool, ranked: Option<&dispatch::router::Ranked>, top: &[dispatch::ranking::Pick], means: &dispatch::ranking::Means)
        -> (View, Vec<launch_models::Choice>) {
        use crate::terminal::gentle_profiles::{canonical_model, canonical_name};
        let nothing = LaunchOptions::default();
        let options = if own { request.options().1 } else { &nothing };
        let gentle_shell = program == crate::terminal::protocol::PROGRAM_GENTLE_SHELL;
        let profiles = if options.profile.is_some() || gentle_shell { means.profiles.clone() } else { Vec::new() };
        let profile = options.profile.as_deref().map(canonical_name).and_then(|name| profiles.iter().find(|p| p.name == name));
        let preferred = options.model.clone().or_else(|| profile.and_then(|p| p.orchestrator_model.clone())).map(|m| {
            if gentle_shell { canonical_model(&m) } else { m }
        });
        let (catalog, mut catalog_note) = self.launch_catalog(program);
        let catalog_available = catalog.is_some();
        let mut catalog = catalog.unwrap_or_default();
        // OpenCode accepts a safe explicit model even if discovery did not list it. Keep only the requested extra id,
        // never an inferred model, and validate it as the launch does.
        if program == PROGRAM_OPENCODE {
            if let Some(model) = preferred.as_deref().filter(|m| crate::terminal::protocol::validate_model(m).is_ok()) {
                if !catalog.iter().any(|choice| choice.id == model) {
                    catalog.push(launch_models::Choice { id: model.to_owned(), efforts: None });
                    if let Some(note) = &mut catalog_note { note.push_str(" · Modelo solicitado sin verificar"); }
                }
            }
        }
        let models: Vec<_> = catalog.iter().map(|c| c.id.clone()).collect();
        let mut note = if own { request.note() } else { None };
        if let Some(term) = self.assistant.terminals() {
            let check = request.host_check_options(program, own);
            let compat = term.launch_compatibility(program, &check);
            let host_note = if let Some(err) = &compat.blocker {
                matches!(err.code.as_str(), "host_stale" | "host_outdated" | "host_build_mismatch")
                    .then(|| launch::host_incompatibility_note(program, err))
            } else if !compat.adaptations.is_empty() {
                Some(launch::adaptation_note(&compat.adaptations))
            } else {
                None
            };
            if let Some(host_note) = host_note {
                note = Some(match note {
                    Some(existing) if !existing.is_empty() => format!("{existing} · {host_note}"),
                    _ => host_note,
                });
            }
        }
        let routed = request.routed();
        // Gentle Shell with something to choose: the profile and the effort are chosen too, each against what the
        // request asked for and what is recommended for the task.
        let gentle = if gentle_shell && !models.is_empty() {
            let recommended = if own { request.recommended().cloned() } else { self.recommended_launch_with(program, routed, dispatch::router::classify(routed), &means.profiles, &means.quota) };
            Some(GentleChoice {
                efforts: catalog.iter().map(|c| c.efforts.iter().flatten().map(|e| (*e).to_owned()).collect()).collect(),
                asked: LaunchOptions {
                    model: options.model.as_deref().map(canonical_model).filter(|m| models.contains(m)),
                    effort: options.effort.clone(),
                    profile: profile.map(|p| p.name.clone()),
                    ..LaunchOptions::default()
                },
                recommended: recommended.unwrap_or_default(),
                providers: self.observed_providers(&profiles),
                profiles,
            })
        } else { None };
        // Every other program: the efforts of each model, the ones `recommend_agent` offers beside it. An effort carried
        // by the model id (Antigravity) is chosen with the model and is never offered apart.
        let in_model = crate::assistant::actions::launch::engine_for(program).is_some_and(crate::assistant::models::effort_is_in_model);
        let efforts: Vec<Vec<String>> = if gentle_shell || in_model { Vec::new() } else {
            catalog.iter().map(|c| c.efforts.iter().flatten().map(|e| (*e).to_owned()).collect()).collect()
        };
        let effort = if gentle_shell { None } else { options.effort.clone() };
        // Which model suits the task (every program but Gentle Shell, whose profile is what is recommended), and what
        // the recommendation is for.
        let (recommended, mut brief) = if models.is_empty() { (None, String::new()) } else {
            let (model, brief) = self.model_advice_with(program, routed, &means.profiles, &means.quota);
            (model.filter(|m| gentle.is_none() && models.contains(m)), brief)
        };
        let star = top.first().is_some_and(|pick| pick.program == program);
        let places: Vec<(String, usize)> = top.iter().zip(1..).filter(|(pick, _)| pick.program == program)
            .filter_map(|(pick, place)| Some((pick.model.clone().filter(|m| models.contains(m))?, place))).collect();
        // A Gentle Shell launch is recommended by its profile, any other by its model.
        let own_place = places.iter().find(|(model, _)| gentle.is_some() || recommended.as_ref() == Some(model));
        if let Some((_, place)) = own_place.filter(|_| !brief.is_empty()) { brief = format!("{place}.º {brief}"); }
        let reason = match ranked {
            Some(r) => format!("{}: {}", r.label, r.why),
            None => request.agent_reason().filter(|_| own).unwrap_or_default().to_owned(),
        };
        let view = View {
            id: id.to_owned(), program: program.to_owned(), preferred: preferred.filter(|p| models.contains(p)), models, catalog_available, cloud_default: false, catalog_note, note,
            gentle, efforts, effort, brief, recommended, places, task: dispatch::router::brief(request.purpose(), PURPOSE_CHARS), reason, star, tabs: Vec::new(), cloud_tabs: Vec::new(),
            mode: options.mode, swarm_available: program == PROGRAM_AGY && !request.task().is_empty(),
            cloud_available: request.cloud_source().is_ok(), cloud_note: request.cloud_source().err().map(str::to_owned),
            facts: Facts::default(),
        };
        (view, catalog)
    }

    pub(crate) fn launch_selection(&self) -> Option<View> {
        if self.accepting_batch.load(Ordering::SeqCst) { return None; }
        // The question is let go before its queue is read: `pending_tasks` takes the two locks in the other order.
        let (mut view, behind) = {
            let slot = self.pending.lock().unwrap();
            match slot.as_ref()? {
                Pending::Selection(s) if s.expires_at >= crate::collector::now_ms() => (s.view.clone(), s.backlog_id.clone()),
                _ => return None,
            }
        };
        view.facts.queued = self.batch_preview(&behind);
        if !view.facts.queued.is_empty() {
            view.cloud_available = false;
            view.cloud_note = Some("La nube no se ofrece para un inicio que también ejecutaría encargos en cola.".into());
        }
        Some(view)
    }

    /// Renews the deadline of the selection `id` while its picker is on screen, so the chooser stays until the user
    /// decides. A selection that already ran out, or is another one, is left as it is: nothing is brought back.
    pub(crate) fn hold_launch_selection(&self, id: &str) {
        let mut slot = self.pending.lock().unwrap();
        let now = crate::collector::now_ms();
        if let Some(Pending::Selection(s)) = slot.as_mut() {
            if s.view.id == id && s.expires_at != crate::assistant::actions::NO_DEADLINE && s.expires_at >= now { s.expires_at = now.saturating_add(QUESTION_MS); }
        }
    }

    /// The TUI pulls the card from the live slot, not from a queue that can outlive the request.
    pub(crate) fn launch_approval(&self) -> Option<Approval> {
        if self.accepting_batch.load(Ordering::SeqCst) { return None; }
        let slot = self.pending.lock().unwrap();
        match slot.as_ref()? {
            Pending::LaunchApproval(approval, inner) if inner.expires_at() >= crate::collector::now_ms() => Some((**approval).clone()),
            _ => None,
        }
    }

    /// Restore the exact validated picker behind an unapproved preview card.
    pub(crate) fn reopen_launch_selection(&self, id: &str) -> bool {
        if self.accepting_batch.load(Ordering::SeqCst) || self.read_only_host() { return false; }
        let _turn = match self.turn.try_lock() { Ok(turn) => turn, Err(_) => return false };
        let mut slot = self.pending.lock().unwrap();
        let Some(Pending::LaunchApproval(approval, pending)) = slot.as_ref() else { return false };
        if approval.id != id || pending.expires_at() < crate::collector::now_ms() { return false; }
        let Some(mut selection) = approval.selection.as_ref().map(|s| (**s).clone()) else { return false; };
        let token = pending.action_token().map(str::to_owned);
        selection.view.id = uuid::Uuid::new_v4().to_string();
        for tab in selection.view.tabs.iter_mut().chain(&mut selection.view.cloud_tabs) {
            tab.id.clone_from(&selection.view.id);
        }
        *slot = Some(Pending::Selection(Box::new(selection)));
        drop(slot);
        if let Some(token) = token { self.assistant.reject_action(&token); }
        true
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
        *self.cloud_warm.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        if let Some(pending) = &taken { pending.release_shared_images(); }
        if let Some(token) = taken.as_ref().and_then(Pending::action_token) { self.assistant.reject_action(token); }
        if let Some(pending) = &taken { self.note_closed("el usuario canceló con Esc", pending); }
        self.close_backlog();
        true
    }

    /// What a typed «sí» chooses while the choice is open: what the request asked for, else what is recommended for the
    /// task; OpenCode goes on without a model. `take_settled` then starts it, when nothing else is left to ask.
    /// `None`: nothing is marked, or it is no longer on offer, so the user chooses.
    pub(super) fn choose_preselected(&self) -> Option<Chosen> {
        let view = match self.pending.lock().unwrap().as_ref()? { Pending::Selection(s) => s.view.clone(), _ => return None };
        let nothing = launch::Recommended::default();
        let advised = view.gentle.as_ref().map_or(&nothing, |g| &g.recommended);
        let model = if view.program == PROGRAM_OPENCODE && view.preferred.is_none() {
            // OpenCode's explicit default is no model override; a recommendation must not silently replace it.
            String::new()
        } else {
            [&view.preferred, &advised.model, &view.recommended].into_iter().find_map(Clone::clone)
                .or_else(|| (view.program == PROGRAM_OPENCODE).then(String::new))?
        };
        let asked = view.gentle.as_ref().map(|g| &g.asked);
        let effort = asked.and_then(|a| a.effort.clone()).or_else(|| advised.effort.clone());
        let profile = asked.and_then(|a| a.profile.clone()).or_else(|| advised.profile.clone());
        self.choose_launch_held(&view.id, None, &model, effort.as_deref(), profile.as_deref(), view.mode).ok()
    }

    /// Takes the launch just chosen out of its question, when that choice was all it waited for, as with Enter on the launch
    /// screen. A risk, a spending cap or a decision of its own leaves it open: its card asks.
    pub(super) fn take_settled(&self) -> Option<Pending> {
        let mut slot = self.pending.lock().unwrap();
        slot.take_if(|open| matches!(open, Pending::LaunchApproval(a, inner) if a.settled_by(&a.id, &[]) && inner.danger().is_empty()))
    }

    /// The model alone: the effort and the profile stay the request's own.
    pub(crate) fn choose_launch_model(&self, id: &str, model: &str) -> Result<Chosen, String> { self.choose_launch(id, model, None, None) }

    /// The user's choice for the pending launch `id`: what the card then says and what the yes launches. OpenCode accepts
    /// an empty `model` to continue without overriding its model. For `effort`
    /// and `profile`, `None` keeps the request's own value, `Some("")` is none and `Some(x)` sets it. Everything is
    /// validated as the request's own choice is: the model against the catalog, the effort against the levels the
    /// catalog confirms for that model, the profile against the saved ones. `Ok` carries what the chat says about the
    /// choice (`confirmation`): the model chosen and the task it is for.
    pub(crate) fn choose_launch(&self, id: &str, model: &str, effort: Option<&str>, profile: Option<&str>) -> Result<Chosen, String> {
        self.choose_launch_for(id, None, model, effort, profile)
    }

    /// `choose_launch` on the tab of `program` (`None`: the request's own agent). Another tab's agent replaces the request's:
    /// its model is validated against that agent's catalog, and what the request chose for the first one is dropped.
    pub(crate) fn choose_launch_for(&self, id: &str, program: Option<&str>, model: &str, effort: Option<&str>, profile: Option<&str>) -> Result<Chosen, String> {
        self.choose_launch_with_mode(id, program, model, effort, profile, None)
    }

    pub(crate) fn choose_launch_with_mode(&self, id: &str, program: Option<&str>, model: &str, effort: Option<&str>, profile: Option<&str>, mode: Option<LaunchMode>) -> Result<Chosen, String> {
        let _turn = self.turn.try_lock().map_err(|_| "AETHER sigue ocupado. Inténtalo de nuevo.".to_owned())?;
        self.choose_launch_held_with_selection(id, program, model, effort, profile, mode, true)
    }

    /// Only options offered on this VM tab can override the account policy. An empty profile is the
    /// effort picker's "none", never a request to reuse the local agent's profile.
    fn resolve_cloud_options(
        selection: &Selection,
        program: Option<&str>,
        model: &str,
        effort: Option<&str>,
        profile: Option<&str>,
        mode: Option<LaunchMode>,
    ) -> Result<LaunchOptions, String> {
        let target = program.unwrap_or(selection.view.program.as_str()).trim();
        let tab = selection.view.cloud_tabs.iter().find(|t| t.program == target)
            .ok_or("Ese agente no está entre los que ofrece esta elección.")?;
        if profile.is_some_and(|p| !p.trim().is_empty()) {
            return Err("Los perfiles guardados en este PC no se envían a la máquina virtual.".into());
        }
        let effort = effort.map(|e| e.trim().to_ascii_lowercase()).filter(|e| !e.is_empty());
        if mode == Some(LaunchMode::Swarm) && !tab.swarm_available {
            return Err("El modo /swarm requiere una tarea para Antigravity.".into());
        }
        if model.is_empty() && effort.is_none() && mode != Some(LaunchMode::Ultracode) {
            return launch::validate_with_mode(target, "", "", "", mode);
        }
        let (lookup, inferred) = if target == PROGRAM_GENTLE_SHELL {
            crate::terminal::gentle_profiles::normalize_bridge_model(model, effort.as_deref())
        } else {
            (model.to_owned(), None)
        };
        let index = tab.models.iter().position(|id| id == model || id == &lookup)
            .ok_or("El modelo no está disponible para este agente.")?;
        let effort = effort.or(inferred);
        if effort.as_ref().is_some_and(|e| !tab.efforts.get(index).is_some_and(|levels| levels.contains(e))) {
            return Err("El catálogo no confirma que ese modelo admita el esfuerzo solicitado.".into());
        }
        if mode == Some(LaunchMode::Ultracode) && !tab.efforts.get(index).is_some_and(|levels| levels.iter().any(|e| e == launch::ULTRACODE)) {
            return Err("El catálogo no confirma que ese modelo admita /ultracode.".into());
        }
        launch::validate_with_mode(target, &tab.models[index], effort.as_deref().unwrap_or_default(), "", mode)
    }

    /// Starts a non-blocking, read-only VM pre-survey once the user explicitly selects "Máquina virtual" in the
    /// launch picker (or switches to another agent tab on the VM), so SSH checks run in the background while they pick
    /// model and effort.
    pub(crate) fn warm_cloud_launch(&self, id: &str, program: Option<&str>) {
        if self.read_only_host() { return; }
        let info = {
            let slot = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match slot.as_ref() {
                Some(Pending::Selection(s)) if s.view.id == id && s.view.cloud_available => {
                    s.request.cloud_source().ok().map(|(folder, _)| {
                        let agent = program.unwrap_or(&s.view.program).trim().to_owned();
                        (folder, agent)
                    })
                }
                _ => None,
            }
        };
        let Some((folder, agent)) = info else { return };
        let key = cloud_warm_key(id, &agent);
        let mut warm = self.cloud_warm.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if warm.as_ref().is_some_and(|w| w.id == key) { return; }
        *warm = self.warm_cloud_survey(&key, &folder, (!agent.is_empty()).then_some(agent.as_str()));
    }

    /// The final VM choice authorizes this task or handoff with the selected agent and options, including its mode.
    /// A separate decision (e.g. restarting the VM) still gets its own card. Never fall back to this PC.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn choose_cloud_launch_with_mode(
        &self,
        id: &str,
        program: Option<&str>,
        model: &str,
        effort: Option<&str>,
        profile: Option<&str>,
        mode: Option<LaunchMode>,
        shown: bool,
    ) -> Result<String, String> {
        // Consume the selection once, holding the turn lock across `enter_choice()` and dispatch so `request_scope`
        // and `self.pending` cannot race with concurrent turns; `warm_cloud_launch` overlaps the SSH pre-survey while
        // the user is choosing in the picker.
        let _turn = self.turn.try_lock().map_err(|_| "AETHER sigue ocupado. Inténtalo de nuevo.".to_owned())?;
        if self.read_only_host() { return Err(READ_ONLY_REFUSAL.into()); }
        let selection = match self.pending.lock().unwrap().as_ref() {
            Some(Pending::Selection(s)) if s.view.id == id && s.expires_at >= crate::collector::now_ms() => (**s).clone(),
            _ => return Err(STALE.into()),
        };
        let options = Self::resolve_cloud_options(&selection, program, model, effort, profile, mode)?;
        let launch = selection.cloud_launch(program, &options)?;
        // The same checks as the launch in this PC: the chat, its folder and what waits in it are still the ones proposed.
        if let Request::Delegation(delegation) = &selection.request {
            self.delegation_ready(delegation, true).map_err(|why| format!("El encargo ya no está como lo propuse; pídelo otra vez ({why})."))?;
        }
        {
            let mut slot = self.pending.lock().unwrap();
            if !matches!(slot.as_ref(), Some(Pending::Selection(s)) if s.view.id == id) { return Err(STALE.into()); }
            slot.take();
        }
        let target_agent = program.unwrap_or(selection.view.program.as_str()).trim();
        let warm_id = cloud_warm_key(id, target_agent);
        let warm = self.cloud_warm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .filter(|w| w.id == warm_id || w.id == id);
        let intent = if shown && !selection.view.facts.asks { LaunchIntent::Picked } else { LaunchIntent::Propose };
        let _request = self.enter_choice();
        let outcome = match launch {
            CloudLaunch::Task(call, mode) => self.cloud_machine_tool_for(&call, intent, warm.as_deref(), mode),
            CloudLaunch::Handoff(errand) => self.cloud_errand_for(errand, intent, warm.as_deref()),
        };
        match outcome {
            ToolOutcome::Ask(question) => Ok(question),
            ToolOutcome::Result(reply) => match super::refusal::why(&reply) {
                Some(why) => Err(why.to_owned()),
                None => Ok(reply),
            },
        }
    }

    #[cfg(test)]
    pub(crate) fn choose_cloud_launch(&self, id: &str, program: Option<&str>, model: &str, effort: Option<&str>, profile: Option<&str>, shown: bool) -> Result<String, String> {
        self.choose_cloud_launch_with_mode(id, program, model, effort, profile, None, shown)
    }

    /// `choose_launch_with_mode`, for a caller that already holds the turn.
    pub(super) fn choose_launch_held(&self, id: &str, program: Option<&str>, model: &str, effort: Option<&str>, profile: Option<&str>, mode: Option<LaunchMode>) -> Result<Chosen, String> {
        self.choose_launch_held_with_selection(id, program, model, effort, profile, mode, false)
    }

    #[allow(clippy::too_many_arguments)]
    fn choose_launch_held_with_selection(&self, id: &str, program: Option<&str>, model: &str, effort: Option<&str>, profile: Option<&str>, mode: Option<LaunchMode>, retain_selection: bool) -> Result<Chosen, String> {
        let epoch = self.launch_epoch();
        let (mut request, mut danger, chosen_model, inferred_effort, levels, switch, backlog_id, saved_selection) = {
            let mut slot = self.pending.lock().unwrap();
            let now = crate::collector::now_ms();
            if matches!(slot.as_ref(), Some(Pending::Selection(s)) if s.expires_at < now) {
                let expired = slot.take();
                drop(slot);
                if let Some(pending) = expired { pending.release_shared_images(); }
                return Err(STALE.into());
            }
            let Some(Pending::Selection(s)) = slot.as_ref() else { return Err(STALE.into()) };
            if s.view.id != id { return Err(STALE.into()); }
            let target = program.unwrap_or(s.view.program.as_str());
            let (catalog, tab) = if target == s.view.program { (&s.catalog, None) } else {
                let tab = s.view.tabs.iter().find(|t| t.program == target).ok_or("Ese agente no está entre los que ofrece esta elección.")?;
                let catalog = s.catalogs.iter().find(|(p, _)| p == target).map(|(_, c)| c).ok_or("Ese agente no está entre los que ofrece esta elección.")?;
                (catalog, Some(tab))
            };
            let (lookup, inferred) = if target == "gentle-shell" {
                crate::terminal::gentle_profiles::normalize_bridge_model(model, None)
            } else {
                (model.to_owned(), None)
            };
            let (chosen_model, levels) = if target == PROGRAM_OPENCODE && model.is_empty() {
                (String::new(), None)
            } else {
                let choice = catalog.iter().find(|c| c.id == model || c.id == lookup).ok_or("El modelo no está disponible para este agente.")?;
                (choice.id.clone(), choice.efforts.clone())
            };
            let switch = tab.map(|t| (t.program.clone(), t.gentle.as_ref().map(|g| g.recommended.clone()), t.reason.clone()));
            (s.request.clone(), s.danger.clone(), chosen_model, inferred, levels, switch, s.backlog_id.clone(),
                retain_selection.then(|| Arc::new((**s).clone())))
        };
        if let Some((program, recommended, reason)) = switch { request.switch_to(&program, recommended, &reason); }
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
        if mode == Some(LaunchMode::Ultracode) && !levels.as_ref().is_some_and(|levels| levels.contains(&launch::ULTRACODE)) {
            return Err("El catálogo no confirma que ese modelo admita /ultracode.".into());
        }
        let launch = launch::validate_with_mode(program, &chosen_model, effort.as_deref().unwrap_or_default(), profile.as_deref().unwrap_or_default(), mode)?;
        // An older busy host cannot apply a separate effort beside ultracode. Leave the choice open.
        if mode == Some(LaunchMode::Ultracode) && launch.effort.is_some() {
            if let Some(term) = self.assistant.terminals() {
                term.preflight_launch(program, &launch).map_err(|e| {
                    if e.code == "host_stale" {
                        "El host de terminales abierto no admite /ultracode con un esfuerzo aparte. Elige «por defecto», desactiva el modo o actualiza el host.".to_owned()
                    } else {
                        launch::spawn_error(program, &e)
                    }
                })?;
            }
        }
        let confirmed = confirmation(program, &launch, request.task(), request.purpose());
        if mode == Some(LaunchMode::Swarm) { request.apply_swarm()?; }
        let batch = self.list_batch(&backlog_id, request.options().0, &launch);
        let over = self.budget_gate(request.folder(), true).exceeded;
        let (pending, title, mut what, mut parts, expires_at) = match &mut request {
            Request::Agent { raw, then, no_task, recommended } => {
                let recommended = recommended.as_ref();
                raw.launch = LaunchOptions { shared_cargo_target: raw.launch.shared_cargo_target, ..launch };
                let (proposal, rejected, _) = self.assistant.propose_for_chat(raw, true);
                let Some(IssuedProposal { token, proposal, target_label, danger: gate, expires_at, .. }) = proposal else {
                    return Err(rejected.unwrap_or_else(|| "No se pudo validar el inicio.".into()));
                };
                for risk in gate { if !danger.contains(&risk) { danger.push(risk); } }
                let title = clean(&proposal.title, 120);
                let what = launch_summary(&proposal, &target_label, then.as_ref(), (*no_task).then_some(NO_TASK), recommended);
                // As in `act_noted`: a yes here also saves a folder outside the roots (`actions::folders`).
                let remembers = self.assistant.folder_to_remember(&token).is_some();
                let what = if remembers { format!("{what}, y recordar esta carpeta para no volver a preguntar") } else { what };
                let parts = action_parts(&proposal, &target_label, then.as_ref(), (*no_task).then_some(NO_TASK), &[], recommended);
                let parts = consequences::add(parts, &what, consequences::of_action(&proposal, remembers), None);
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
                let expires_at = crate::assistant::actions::NO_DEADLINE;
                let title = op.kind().into();
                let parts = consequences::add(op_parts(&op), &what, consequences::of_op(&op), None);
                (Pending::Op { op, danger: danger.clone(), expires_at, transport: crate::persistence::current_transport() }, title, what, parts, expires_at)
            }
        };
        if let Some(why) = &over {
            what.push_str(&format!("\n{why}"));
            parts.push(ConfirmPart::data("Presupuesto", why.clone()));
        }
        // One answer for all the launches of a message: what that «sí» also starts is on the card, whole.
        if let Some(batch) = batch {
            what.push_str(&format!("\nCon este mismo «sí» también lanzo:\n{batch}"));
            parts.push(ConfirmPart::data("Con este mismo «sí» también lanzo", batch));
        }
        if saved_selection.is_some() {
            what.push_str("\nPuedes responder «cambiar modelo» para volver a la elección antes de confirmar.");
            parts.push(ConfirmPart::data("Cambiar modelo", "Responde «cambiar modelo» para volver a la elección antes de confirmar."));
        }
        let mut slot = self.pending.lock().unwrap();
        if self.launch_epoch() != epoch || self.read_only_host() || !matches!(slot.as_ref(), Some(Pending::Selection(s)) if s.view.id == id && s.expires_at >= crate::collector::now_ms()) {
            drop(slot);
            if let Pending::Action { token, .. } = pending { self.assistant.withdraw_unshown_action(&token); }
            return Err(STALE.into());
        }
        // No `question`: this card is published by the screen once the picker closes, with nothing said after it.
        let card = AetherEvent::Confirm { title, what, danger: danger.clone(), parts, question: String::new(), expires_at };
        let asks = over.is_some() || matches!(&pending, Pending::Op { op: Op::Delegate(m), .. } if m.checkpoint.is_some() && !m.keep);
        *slot = Some(Pending::LaunchApproval(Box::new(Approval { id: id.into(), card, selection: saved_selection, asks }), Box::new(pending)));
        drop(slot);
        // A progress notification only. A queued notification cannot publish or restore a card.
        self.state(if danger.is_empty() { "esperando" } else { "peligro" });
        Ok(confirmed)
    }

    /// Starts the launch `id` the user just chose on the launch screen, with no question after it: that choice is the
    /// confirmation, for exactly what the screen showed (`accepted`: the risks it said). One whole turn, as the «sí» to its
    /// card is: the same gates, the same audit rows, and what waited behind it goes on. Anything the choice does not cover
    /// (`Picked::covers`) is an error here, runs nothing and leaves the question open for its card.
    pub(crate) fn launch_chosen(&self, id: &str, accepted: &[String], session: Option<&str>) -> Result<TurnOutcome, AssistantError> {
        let Ok(_turn) = self.turn.try_lock() else { return Err(AssistantError::new("busy", "Sigo con lo anterior")) };
        let picked = Picked { id, accepted };
        if self.read_only_host() || !picked.covers(self.pending.lock().unwrap().as_ref(), crate::collector::now_ms()) {
            return Err(AssistantError::new("stale", STALE));
        }
        let _latency = self.latency.start();
        let result = self.say_locked("", &[], false, session, None, Some(&picked));
        self.benchmark_turn(&result);
        result
    }
}

fn cloud_warm_key(id: &str, agent: &str) -> String {
    if agent.is_empty() { id.to_owned() } else { format!("{id}\0{agent}") }
}

fn cloud_agent_call(folder: &str, task: &str, agent: &str, model: Option<&str>, effort: Option<&str>) -> Result<Call, String> {
    if !absolute_folder(folder) {
        return Err("La máquina virtual necesita la carpeta absoluta original del proyecto.".into());
    }
    if agent.trim().is_empty() { return Err("Elige el agente que se iniciará en la máquina virtual.".into()); }
    let mut args = serde_json::json!({ "action": "agent", "agent": agent, "task": task, "folder": folder });
    if let Some(model) = model.filter(|m| !m.trim().is_empty()) { args["model"] = serde_json::json!(model); }
    if let Some(effort) = effort.filter(|e| !e.trim().is_empty()) { args["effort"] = serde_json::json!(effort); }
    Ok(Call {
        tool: crate::aether::compute::auto::chat::TOOL.into(),
        args,
    })
}

fn absolute_folder(folder: &str) -> bool {
    std::path::Path::new(folder).is_absolute()
        || folder.starts_with("\\\\") || folder.starts_with("//")
        || folder.as_bytes().get(1) == Some(&b':')
            && folder.as_bytes().get(2).is_some_and(|slash| matches!(slash, b'\\' | b'/'))
}

#[cfg(test)]
mod cloud_location_tests {
    use super::*;

    fn task(launch: Result<CloudLaunch, String>) -> Call {
        match launch { Ok(CloudLaunch::Task(call, None)) => call, Ok(_) => panic!("expected a plain task"), Err(why) => panic!("{why}") }
    }

    fn direct_selection() -> Selection {
        Selection {
            view: View { id: "launch-1".into(), program: "claude".into(), cloud_available: true,
                cloud_tabs: vec![View { program: "claude".into(), ..Default::default() }], ..Default::default() },
            asked: String::new(), backlog_id: "launch-1".into(), catalog: Vec::new(), catalogs: Vec::new(),
            request: Request::Agent {
                raw: RawProposal { title: "Iniciar un agente".into(), target_session: r"C:\work\Aether".into(), action: "term_spawn".into(),
                    payload: "claude".into(), explanation: String::new(), launch: LaunchOptions::default() },
                then: Some(Followup { task: "Lee el README".into(), automatic: false, images: Vec::new() }), no_task: false, recommended: None,
            },
            danger: Vec::new(), expires_at: u64::MAX,
        }
    }

    #[test]
    fn a_real_selection_builds_the_typed_vm_proposal_with_the_selected_agent_and_original_inputs() {
        let mut selection = direct_selection();
        selection.view.cloud_tabs.push(View { program: "antigravity".into(), ..Default::default() });
        let options = LaunchOptions { model: Some("gemini-4-neon-high".into()), ..Default::default() };
        let call = task(selection.cloud_launch(Some("antigravity"), &options));
        assert_eq!(call.tool, crate::aether::compute::auto::chat::TOOL);
        assert_eq!(call.args["action"], "agent");
        assert_eq!(call.args["agent"], "antigravity");
        assert_eq!(call.args["model"], "gemini-4-neon-high");
        assert!(call.args.get("effort").is_none());
        assert_eq!(call.args["task"], "Lee el README");
        assert_eq!(call.args["folder"], r"C:\work\Aether");
    }

    #[test]
    fn swarm_stays_separate_from_the_vm_task_and_is_allowed_with_its_default_model() {
        let mut selection = direct_selection();
        selection.view.cloud_tabs.push(View::cloud_tab("launch-1", "agy", &[], &selection.request));
        let options = Aether::resolve_cloud_options(&selection, Some("agy"), "", None, None, Some(LaunchMode::Swarm)).unwrap();
        let Ok(CloudLaunch::Task(call, Some(LaunchMode::Swarm))) = selection.cloud_launch(Some("agy"), &options) else { panic!("missing swarm") };
        assert_eq!(call.args["task"], "Lee el README");
        assert!(call.args.get("mode").is_none() && call.args.get("effort").is_none() && call.args.get("model").is_none());
        assert!(Aether::resolve_cloud_options(&selection, Some("claude"), "", None, None, Some(LaunchMode::Swarm)).is_err());
        assert!(Aether::resolve_cloud_options(&selection, Some("agy"), "", None, None, Some(LaunchMode::Ultracode)).is_err());
    }

    #[test]
    fn cloud_tab_surfaces_per_agent_vm_time_limit_without_overwriting_auth_note() {
        let selection = direct_selection();
        let tab = View::cloud_tab("launch-1", "codex", &[], &selection.request);
        assert_eq!(tab.catalog_note.as_deref(), Some(CLOUD_AGENT_LIMIT_NOTE));
        assert!(tab.note.is_none(), "auth warning slot must remain unset so stage_launch_with_means can populate it");
    }

    #[test]
    fn a_local_swarm_never_truncates_the_approved_task_or_creates_an_idle_command() {
        let mut request = direct_selection().request;
        let Request::Agent { then: Some(next), .. } = &mut request else { unreachable!() };
        next.task = "a".repeat(FIRST_TASK_CHARS);
        assert!(request.apply_swarm().is_err());
        assert_eq!(request.task(), "a".repeat(FIRST_TASK_CHARS));
        let Request::Agent { then, .. } = &mut request else { unreachable!() };
        *then = None;
        assert!(request.apply_swarm().is_err());
    }

    #[test]
    fn every_supported_vm_profile_is_an_explicit_cloud_choice_and_keeps_the_vm_default() {
        let mut selection = direct_selection();
        selection.view.cloud_tabs = aether_run::agent::profiles()
            .map(|profile| View { program: profile.into(), cloud_default: true, ..Default::default() })
            .collect();
        let expected = ["codex", "claude", "agy", "opencode", "gentle-shell"];
        assert_eq!(selection.view.cloud_tabs.iter().map(|view| view.program.as_str()).collect::<Vec<_>>(), expected);
        for profile in expected {
            let call = task(selection.cloud_launch(Some(profile), &LaunchOptions::default()));
            assert_eq!(call.args["agent"], profile);
            assert_eq!(call.args["task"], "Lee el README");
            assert_eq!(call.args["folder"], r"C:\work\Aether");
            assert!(call.args.get("model").is_none());
            assert!(call.args.get("effort").is_none());
        }
        assert!(selection.cloud_launch(Some("not-a-profile"), &LaunchOptions::default()).is_err());
        let local_profile = LaunchOptions { profile: Some("local-profile-name".into()), ..Default::default() };
        assert!(selection.cloud_launch(Some("gentle-shell"), &local_profile).is_err());
    }

    #[test]
    fn a_real_selection_rejects_unsupported_programs_and_unsafe_paths_without_fallback() {
        let none = LaunchOptions::default();
        let mut selection = direct_selection();
        assert!(selection.cloud_launch(Some("opencode"), &none).is_err());
        selection.danger.push("riesgo adicional".into());
        assert!(selection.cloud_launch(None, &none).is_err(), "selection danger stays in the original selection and is never silently dropped");
        selection.danger.clear();
        selection.view.facts.queued.push(Queued { text: "otro encargo".into(), follows: None });
        assert!(selection.cloud_launch(None, &none).is_err(), "queued work is not silently omitted");
        selection.view.facts.queued.clear();
        selection.request = Request::Agent {
            raw: RawProposal { title: String::new(), target_session: "relative/path".into(), action: "term_spawn".into(),
                payload: "claude".into(), explanation: String::new(), launch: LaunchOptions::default() },
            then: Some(Followup { task: "tarea".into(), automatic: false, images: Vec::new() }), no_task: false, recommended: None,
        };
        assert!(selection.cloud_launch(None, &none).is_err());
    }

    #[test]
    fn a_plain_mission_is_preserved_and_one_whose_reason_would_be_lost_is_rejected() {
        let none = LaunchOptions::default();
        let mut selection = direct_selection();
        let plan = dispatch::worktree::Plan { repo: r"C:\work\Aether".into(), path: r"C:\work\Aether".into(), branch: "main".into(),
            slug: "fixture".into(), commit_base: "deadbeef".into(), source_branch: Some("main".into()), folder_reason: None };
        let mission = dispatch::tools::MissionRequest {
            web_policy: crate::aether::mission_web::Policy::No, id: "mission-1".into(), plan, program: "claude".into(),
            label: "Claude Code".into(), reason: String::new(), task: "Implement the change".into(), note: None,
            launch: LaunchOptions::default(), recommended: None, in_words: false,
            motive: None,
            shared_images: Vec::new(),
        };
        selection.request = Request::Mission(Box::new(mission.clone()));
        let chosen = LaunchOptions { model: Some("claude-opus-5-6".into()), effort: Some("high".into()), ..Default::default() };
        let call = task(selection.cloud_launch(Some("claude"), &chosen));
        assert_eq!(call.args["task"], "Implement the change");
        assert_eq!(call.args["folder"], r"C:\work\Aether");
        assert_eq!(call.args["model"], "claude-opus-5-6");
        assert_eq!(call.args["effort"], "high");

        let mut explained = mission.clone();
        explained.motive = Some(dispatch::tools::Motive { objective: "Implement the change".into(), why: "Its reason is only here".into() });
        selection.request = Request::Mission(Box::new(explained));
        assert!(cloud_agent_call("relative/path", "tarea", "opencode", None, None).is_err());
        assert!(cloud_agent_call(r"C:\work\Aether", "tarea", " ", None, None).is_err());
        assert!(selection.cloud_launch(None, &none).is_err(), "the reason of a mission is never silently dropped");

        let mut pictured = mission;
        pictured.shared_images = vec![crate::aether::shared_images::Shared { number: 1, path: r"C:\work\shared\1.png".into() }];
        selection.request = Request::Mission(Box::new(pictured));
        assert!(selection.cloud_launch(None, &none).is_err(), "nor are the images of the chat");
    }
}

/// What the user chose in the launch picker, as the chat's «Elección de inicio» card shows it: the agent, the model with
/// its effort, the profile and the task. Every text is already cleaned and bounded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Chosen {
    pub agent: String,
    /// The model id, or a description of the absence of a model override.
    pub model: String,
    pub effort: Option<String>,
    pub mode: Option<LaunchMode>,
    pub profile: Option<String>,
    /// The task on one line; empty for a start without one.
    pub task: String,
    /// What the agent is for (`Request::purpose`) on one line: the task itself, or a delegation's objective.
    pub purpose: String,
}

impl Chosen {
    /// The same in one sentence: «Escogiste el modelo X (esfuerzo Y, perfil Z) para la tarea «T».», and that the start still
    /// waits for its confirmation. A start without a task says which agent it is for instead.
    pub(crate) fn text(&self) -> String {
        let beside = self.beside();
        // A delegation's typed task only points to its handoff: what the agent is for is what tells the request apart.
        let what = match (self.task.is_empty(), self.purpose.is_empty()) {
            (true, true) => format!("iniciar {} sin tarea", self.agent),
            (_, false) if self.purpose != self.task => format!("«{}»", objective(&self.purpose)),
            _ => format!("la tarea «{}»", objective(&self.task)),
        };
        let decision = if self.model == NO_MODEL_CHOSEN {
            "Decidiste continuar sin elegir modelo".to_owned()
        } else {
            format!("Escogiste el modelo {}{beside}", self.model)
        };
        format!("{decision} para {what}. Falta confirmar el inicio de {}.", self.agent)
    }

    /// What it started with, for the user who said yes to what the choice had marked.
    pub(super) fn started(&self) -> String {
        if self.model == NO_MODEL_CHOSEN { "Va sin elegir modelo.".to_owned() } else { format!("Modelo: {}{}.", self.model, self.beside()) }
    }

    fn beside(&self) -> String {
        let beside: Vec<String> = [self.effort.as_deref().map(|e| format!("esfuerzo {e}")), self.mode.map(|m| format!("modo /{}", m.as_str())), self.profile.as_deref().map(|p| format!("perfil {p}"))]
            .into_iter().flatten().collect();
        if beside.is_empty() { String::new() } else { format!(" ({})", beside.join(", ")) }
    }
}

/// What the user asked for, of an instruction written in parts («Objetivo: … | Contexto: …»): the card has it whole.
fn objective(task: &str) -> &str {
    task.strip_prefix("Objetivo: ").map_or(task, |rest| rest.split(" | ").next().unwrap_or(rest))
}

/// What the chat shows once the launch choice is made (`Chosen`).
pub(super) fn confirmation(program: &str, launch: &LaunchOptions, task: &str, purpose: &str) -> Chosen {
    Chosen {
        agent: crate::assistant::actions::launch::label(program).to_owned(),
        model: launch.model.as_deref().map_or_else(|| {
            if program == PROGRAM_OPENCODE { NO_MODEL_CHOSEN } else { "por defecto" }.to_owned()
        }, |m| clean(m, 80)),
        effort: launch.effort.as_deref().map(|e| clean(e, 20)),
        mode: launch.mode,
        profile: launch.profile.as_deref().map(|p| clean(p, 60)),
        task: dispatch::router::brief(task, CONFIRMED_TASK_CHARS),
        purpose: dispatch::router::brief(purpose, PURPOSE_CHARS),
    }
}

/// Characters of what an agent is for that a launch choice and its confirmation show: about eight lines of a narrow
/// modal; a longer one is cut at a word and closed with «…».
pub(crate) const PURPOSE_CHARS: usize = 600;

/// Characters of the task the choice's confirmation names: enough to tell which request it answers.
const CONFIRMED_TASK_CHARS: usize = 120;

/// Characters of one fact of the launch screen that quotes other text (the agents a brief mentions).
const FACT_CHARS: usize = 300;

/// `recommended`: what AETHER advises for a Gentle Shell start whose choice was just made; `None` anywhere else.
pub(super) fn launch_summary(proposal: &Proposal, target: &str, then: Option<&Followup>, note: Option<&str>, recommended: Option<&launch::Recommended>) -> String {
    let what = start_text(proposal, target, recommended);
    match (then, note) {
        (Some(t), _) => format!("{what} y pasarle esta tarea: «{}»", clean(&t.task, super::FIRST_TASK_CHARS)),
        (None, Some(note)) => format!("{what} {note}"),
        _ => what,
    }
}

#[cfg(test)]
mod fast_launch_tests {
    use super::*;
    use crate::assistant::actions::Terminals;
    use crate::assistant::{Assistant, AssistantError, Limits, Provider, ProviderReply};
    use crate::monitor::Monitor;
    use crate::persistence::Memory;
    use crate::store::EventStore;
    use crate::terminal::protocol::{ExpectedOwner, ProgramInfo, SessionInfo, TermError};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    struct PanicProvider;
    impl Provider for PanicProvider {
        fn name(&self) -> &'static str { "agy" }
        fn model(&self) -> String { "dummy".into() }
        fn readiness(&self) -> Result<(), String> { Ok(()) }
        fn run(&self, _: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> {
            panic!("LLM provider must never be invoked during fast picked launch");
        }
    }

    struct SpyLaunchTerminals {
        programs_calls: AtomicUsize,
        spawn_calls: AtomicUsize,
    }

    impl Terminals for SpyLaunchTerminals {
        fn list(&self) -> Result<Vec<SessionInfo>, TermError> { Ok(Vec::new()) }
        fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> {
            self.programs_calls.fetch_add(1, Ordering::SeqCst);
            Ok(vec![ProgramInfo { id: "claude".into(), label: "Claude Code".into(), available: true, can_resume: false }])
        }
        fn write_guarded(&self, _: &str, _: &[u8], _: &ExpectedOwner) -> Result<(), TermError> { Ok(()) }
        fn kill(&self, _: &str) -> Result<(), TermError> { Ok(()) }
        fn tail(&self, _: &str, _: usize) -> Result<Vec<String>, TermError> { Ok(Vec::new()) }
        fn spawn(&self, _: &str, _: &str, _: &str) -> Result<String, TermError> {
            let n = self.spawn_calls.fetch_add(1, Ordering::SeqCst) + 1;
            Ok(format!("hosted-{n}"))
        }
        fn spawn_launch(&self, program: &str, cwd: &str, title: &str, _: &LaunchOptions) -> Result<String, TermError> {
            self.spawn(program, cwd, title)
        }
    }

    #[test]
    fn cloud_warm_key_separates_agents_for_the_same_selection_id() {
        assert_eq!(cloud_warm_key("sel-1", ""), "sel-1");
        assert_ne!(cloud_warm_key("sel-1", "claude"), cloud_warm_key("sel-1", "codex"));
        assert_eq!(cloud_warm_key("sel-1", "claude"), "sel-1\0claude");
    }

    #[test]
    fn stage_launch_with_means_reuses_precomputed_means_and_fast_launches_without_llm() {
        let dir = std::env::temp_dir().join(format!("aether-fast-launch-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = workspace::real_path(&dir).unwrap();
        let spy = Arc::new(SpyLaunchTerminals {
            programs_calls: AtomicUsize::new(0),
            spawn_calls: AtomicUsize::new(0),
        });
        let store = Arc::new(EventStore::new(32));
        let assistant = Arc::new(Assistant::new(store, Arc::new(PanicProvider), None, Limits::default()));
        assistant.set_terminals(spy.clone());
        let memory = Arc::new(Memory::open_in_memory().unwrap());
        memory.aether_add_root(&dir.to_string_lossy(), crate::collector::now_ms()).unwrap();
        assistant.set_memory(memory);
        let monitor = Arc::new(Monitor::new(Arc::new(|_| {})));
        let aether = Aether::with(assistant, monitor, Arc::new(|_| {}), Arc::new(workspace::SystemRunner), Duration::from_secs(2));
        aether.select_launch_model.store(true, Ordering::SeqCst);
        *aether.launch_fixture.lock().unwrap() = Some(vec![launch_models::Choice { id: "claude-opus-5-6".into(), efforts: None }]);

        let precomputed = dispatch::ranking::Means {
            programs: vec![ProgramInfo { id: "claude".into(), label: "Claude Code".into(), available: true, can_resume: false }],
            profiles: Vec::new(),
            quota: Default::default(),
        };
        let raw = RawProposal {
            title: "Iniciar un agente".into(),
            target_session: dir.to_string_lossy().into_owned(),
            action: "term_spawn".into(),
            payload: "claude".into(),
            explanation: "test".into(),
            launch: LaunchOptions::default(),
        };
        let epoch = aether.launch_epoch();
        // Reset after `Aether::with`'s startup snapshot so we only count RPCs performed by `stage_launch_with_means`.
        spy.programs_calls.store(0, Ordering::SeqCst);
        let outcome = aether.stage_launch_with_means(
            Request::Agent { raw, then: None, no_task: true, recommended: None },
            Vec::new(),
            epoch,
            Some(precomputed),
        );
        assert!(matches!(outcome, ToolOutcome::Ask(_)));
        assert_eq!(spy.programs_calls.load(Ordering::SeqCst), 0, "stage_launch_with_means should skip duplicate term.programs() RPC");

        let view = aether.launch_selection().expect("selection staged");
        let chosen = aether.choose_launch_for(&view.id, Some("claude"), "claude-opus-5-6", None, None).unwrap();
        assert_eq!(chosen.model, "claude-opus-5-6");

        let outcome = aether.launch_chosen(&view.id, &[], None).unwrap();
        assert!(!outcome.reply.is_empty());
        assert_eq!(spy.spawn_calls.load(Ordering::SeqCst), 1, "agent must have spawned once");
        assert!(aether.launch_selection().is_none() && aether.launch_approval().is_none());

        let _ = std::fs::remove_dir_all(dir);
    }
}
