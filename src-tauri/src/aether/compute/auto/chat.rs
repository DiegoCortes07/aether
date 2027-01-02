//! The chat side of the work in a machine of the person: one tool, one card, and a thread that follows the job until it
//! can say how it ended. Nothing here contacts a machine until someone asks.
use super::{
    auth::{self, AuthSecret, AuthStartPlan, InterceptKind},
    deliver::{self, Landed, Report},
    delivery,
    doing, follow_observed, guide, jobs, launch, nobody, open, prepare, prepare_for_chat, registered, size, step, warm_survey,
    End, Io, Job, Origin, Plan, WarmSurvey, Work,
};
use crate::{
    aether::{
        background::{elapsed, Ticket},
        compute::{
            continuity, machines::{self, Machine, Role},
            remote::{Action as Message, Transport},
            source::Checkout,
            store::{Outcome, Phase, Record, Store},
            vitals, vm,
        },
        agents::handoff_pointer,
        dispatch::{router::brief, tools::{task_without_closing_instruction, Mission, MissionRequest}},
        waits, Aether, AetherEvent, Call, ConfirmPart, Op, ToolOutcome, READ_ONLY_REFUSAL, UNASKED_REFUSAL,
    },
    assistant::clean,
    collector::now_ms,
    persistence::Memory,
};
use aether_run::{
    agent::{profile_name, validate_summary, LaunchMode},
    auth::{AuthPromptKind, AuthSessionState},
    windows_release,
};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

pub(in crate::aether) mod sessions;
mod state;
mod visits;
#[cfg(test)]
mod tests;

pub(in crate::aether) const TOOL: &str = "cloud_machine";
pub(in crate::aether) const AUDIT: &str = "aether_cloud_machine";
const FOLDER: &str = "indica la carpeta del proyecto con su ruta completa";
/// Finished jobs that the state of a project still mentions.
const FINISHED: usize = 4;
/// How long a stop waits for the machine to confirm it.
const STOPPING: Duration = Duration::from_secs(45);
/// Poll interval for guided VM provider login sessions.
const AUTH_POLL: Duration = if cfg!(test) { Duration::from_millis(25) } else { Duration::from_secs(2) };

/// How a message reaches a machine. Tests put a machine of their own here.
pub(in crate::aether) type Link = Arc<dyn Fn(&Path, &Machine, &Value) -> Result<Value, String> + Send + Sync>;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Action { Status, Agent, Build, Deliver, Result, Cancel, Prepare, Restart, Terminal, Repair, Files, AuthStatus, AuthLogin, AuthCancel }

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    action: Action,
    #[serde(default)]
    folder: Option<String>,
    #[serde(default)]
    agent: Option<String>,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    effort: Option<String>,
    #[serde(default)]
    task: Option<String>,
    #[serde(default)]
    level: Option<String>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    machine: Option<String>,
    #[serde(default)]
    branches: Option<Vec<String>>,
    #[serde(default)]
    target: Option<String>,
    #[serde(default)]
    platforms: Option<Vec<String>>,
    #[serde(default)]
    repair_agent: Option<String>,
    #[serde(default)]
    max_repairs: Option<u64>,
    #[serde(default)]
    deliver_binaries: Option<bool>,
    #[serde(default)]
    install_binaries: Option<bool>,
    #[serde(default)]
    integrate_target: Option<bool>,
    #[serde(default)]
    cleanup_worktrees: Option<bool>,
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    windows: Option<bool>,
    /// Only for the state: what happened in the last hours.
    #[serde(default, rename = "sinceHoursAgo")]
    since_hours: Option<u64>,
}

impl Request {
    fn has_deliver_fields(&self) -> bool {
        self.branches.is_some()
            || self.target.is_some()
            || self.platforms.is_some()
            || self.repair_agent.is_some()
            || self.max_repairs.is_some()
            || self.deliver_binaries.is_some()
            || self.install_binaries.is_some()
            || self.integrate_target.is_some()
            || self.cleanup_worktrees.is_some()
    }

    fn has_prepare_fields(&self) -> bool {
        self.mode.is_some() || self.windows.is_some()
    }
}

fn given(value: &Option<String>) -> Option<&str> { value.as_deref().map(str::trim).filter(|text| !text.is_empty()) }

/// A launch chosen for a machine of the user whose task is a whole handoff.
pub(in crate::aether) struct Errand {
    pub folder: String,
    pub agent: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<LaunchMode>,
    /// What the agent is for, in the words the user knows it by: it names the job, and the branch of its result.
    pub purpose: String,
    pub handoff: String,
    /// The commit the handoff says it starts from.
    pub base: String,
    /// What else the card says of the handoff.
    pub notes: Vec<(&'static str, String)>,
}

/// Characters of the name of a job whose task is a whole handoff.
const NAME_CHARS: usize = 300;

/// A job with a handoff is called after what it is for. The name travels in the field of an ordinary task, whose guard is
/// stricter than the one of the handoff.
fn named(purpose: &str) -> String {
    let name = clean(&brief(purpose, NAME_CHARS), NAME_CHARS);
    if validate_summary(&name).is_ok() { name } else { "Encargo con su handoff".into() }
}

/// Keep the requested work, not an approved launch, across a power cycle. Do not
/// reconstruct a handoff from visible chat history or replay model-supplied JSON.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::aether) struct ResumeLaunch {
    root: PathBuf,
    project: String,
    base: String,
    branch: Option<String>,
    machine: String,
    work: Work,
    repair: Option<super::repair::Failure>,
    notes: Vec<(&'static str, String)>,
}

impl ResumeLaunch {
    fn label(&self) -> String {
        match &self.work {
            Work::Agent { task, .. } => task.clone(),
            Work::Build { level } => format!("compilación {level}"),
        }
    }

    fn check(&self, chat: &Aether, db: &mut Store) -> Result<(), String> {
        let (root, project) = chat.cloud_project_of(db, self.root.to_str())?;
        let repo = Checkout::new(chat.runner.as_ref(), &root);
        if root != self.root || project != self.project || repo.head()?.0 != self.base || repo.branch() != self.branch {
            return Err("cambió el proyecto, la rama o el commit del encargo".into());
        }
        if !super::choices(db, &project, &self.work, Some(&self.machine))?.iter().any(|(m, _)| m.id == self.machine) {
            return Err("la cuenta elegida ya no está disponible o autorizada para este trabajo".into());
        }
        Ok(())
    }
}

#[derive(Clone)]
struct PowerCycle {
    plan: vm::gcloud::restart::RestartPlan,
    root: PathBuf,
    project: String,
    next: Option<Box<ResumeLaunch>>,
}

impl PowerCycle {
    fn check(&self, chat: &Aether, db: &mut Store) -> Result<(), String> {
        if let Some(next) = &self.next { return next.check(chat, db); }
        let (root, project) = chat.cloud_project_of(db, self.root.to_str())?;
        if root != self.root || project != self.project { return Err("cambió el proyecto solicitado".into()); }
        verify_grant(db, &project, &self.plan.machine)
    }
}

fn verify_grant(db: &Store, project: &str, alias: &str) -> Result<(), String> {
    let grant = machines::get_grant(&db.conn, alias, project)?;
    match machines::role(&db.conn, alias)? {
        Some(Role::Agent) if grant.agent => Ok(()),
        Some(Role::Build) if grant.build => Ok(()),
        _ => Err("indica una cuenta de Google Cloud ya autorizada para este proyecto".into()),
    }
}

/// Only the final picker choice authorizes an agent without a card. Neither a warm
/// survey nor anything the model can put in a Request counts as that choice.
#[derive(Clone, Copy)]
pub(in crate::aether) enum LaunchIntent {
    Propose,
    Picked,
}

/// The operation authorized by the user, in the chat or the launch picker.
#[derive(Clone)]
pub(in crate::aether) struct Ask(Approval);

#[derive(Clone)]
enum Approval {
    /// `until` is the time in this PC when the job is over at the latest.
    /// `notes` are the facts of a handoff that only who wrote it knows.
    /// `follows`: the model goes on with the request when the job ends (`waits.rs`).
    Start { plan: Plan, until: String, repair: Option<super::repair::Failure>, notes: Vec<(&'static str, String)>, follows: bool },
    RestartVm(Box<PowerCycle>),
    Deliver { plan: Box<delivery::DeliveryPlan>, details: String, parts: Vec<ConfirmPart> },
    VmManage { plan: Box<vm::gcloud::VmPlan>, details: String, parts: Vec<ConfirmPart> },
    AuthLogin { plan: Box<AuthStartPlan> },
    Stop { project: String, root: PathBuf, id: String, what: String, machine: String, agent: bool },
    StopDelivery { project: String, root: PathBuf, id: String, what: String, target: String },
}

impl Ask {
    pub(in crate::aether) fn stops_agent(&self) -> bool {
        matches!(&self.0, Approval::Stop { agent: true, .. })
    }

    pub(in crate::aether) fn kind(&self) -> &'static str {
        match &self.0 {
            Approval::Deliver { .. } => delivery::AUDIT,
            Approval::VmManage { .. } => vm::gcloud::AUDIT,
            Approval::RestartVm(_) => vm::gcloud::AUDIT,
            Approval::AuthLogin { .. } => auth::AUDIT,
            Approval::Start { .. } | Approval::Stop { .. } | Approval::StopDelivery { .. } => AUDIT,
        }
    }

    pub(in crate::aether) fn starts(&self) -> bool {
        matches!(self.0, Approval::Start { .. } | Approval::Deliver { .. } | Approval::VmManage { .. } | Approval::RestartVm(_) | Approval::AuthLogin { .. })
    }

    pub(in crate::aether) fn target(&self) -> String {
        match &self.0 {
            Approval::Start { plan, .. } if plan.concurrent => run_row(&plan.run_id),
            Approval::Start { plan, .. } => row(plan.machine()),
            Approval::Deliver { plan, .. } => plan.target_lock(),
            Approval::VmManage { plan, .. } => plan.target_lock(),
            Approval::RestartVm(cycle) => cycle.plan.lock(),
            Approval::AuthLogin { plan } => plan.target_lock(),
            Approval::Stop { machine, .. } => row(machine),
            Approval::StopDelivery { target, .. } => target.clone(),
        }
    }

    pub(in crate::aether) fn summary(&self) -> String {
        match &self.0 {
            Approval::Start { plan, .. } => {
                let (name, from) = (plan.machine(), format!("desde el commit {:.7} «{}»", plan.source.commit, plan.source.subject));
                match &plan.job {
                    Job::Agent { profile, handoff: None, .. } => format!("lanzar {} en tu máquina «{name}», {from}", agent(profile)),
                    Job::Agent { profile, .. } => format!("lanzar {} con su handoff en tu máquina «{name}», {from}", agent(profile)),
                    Job::Build { level: "release" } => format!("compilar en tu máquina «{name}», {from}"),
                    Job::Build { level: windows_release::RECIPE } => format!("compilar para Windows x64 en tu máquina «{name}», {from}"),
                    Job::Build { .. } => format!("pasar todas las pruebas en tu máquina «{name}», {from}"),
                }
            }
            Approval::Deliver { plan, .. } => plan.summary(),
            Approval::VmManage { plan, .. } => plan.summary(),
            Approval::RestartVm(cycle) => cycle.plan.summary(),
            Approval::AuthLogin { plan } => plan.summary(),
            Approval::Stop { what, id, .. } => format!("parar {what} · {id:.12}"),
            Approval::StopDelivery { what, .. } => format!("parar {what}"),
        }
    }

    /// The card, apart from the sentence.
    fn facts(&self) -> Vec<(&'static str, String)> {
        let Approval::Start { plan, until, repair, notes, .. } = &self.0 else { return Vec::new() };
        let mut facts = Vec::new();
        if let Job::Build { level } = &plan.job {
            let target = match *level {
                windows_release::RECIPE => "5 ejecutables de Windows x64 (.exe), sin firmar ni instalar",
                "release" => "5 programas de Linux x64, no ejecutables de Windows",
                _ => "pruebas en Linux; no se descargan programas",
            };
            facts.push(("Resultado", target.into()));
            facts.push(("Versión", format!("{} · {}", plan.source.branch.as_deref().unwrap_or("HEAD"), plan.source.commit)));
        }
        if let Some(failure) = repair { facts.push(("Trabajo fallido", failure.reference())); }
        if let Some(handoff) = plan.handoff() { facts.push(("Handoff que sale de este PC", format!("{}, entero", size(handoff.len() as u64)))); }
        facts.extend(notes.iter().cloned());
        if let (Job::Agent { model, effort, mode, .. }, Some(profile)) = (&plan.job, &plan.target.profile) {
            let shown_model = model.as_deref().unwrap_or(profile.model.as_str());
            let summary = match effort.as_deref() {
                Some(effort) => format!("{shown_model} · esfuerzo {effort} · {}", profile.session_alias),
                None => format!("{shown_model} · {}", profile.session_alias),
            };
            facts.push(("Modelo y sesión", summary));
            if let Some(mode) = mode { facts.push(("Modo", format!("/{}", mode.as_str()))); }
        }
        let mut code = match &plan.send {
            Some(send) => format!("{}, {}, con todo lo que traen", many(send.contents.commits as u64, "commit"), size(send.contents.bytes)),
            None => "nada: la máquina ya tiene ese commit".into(),
        };
        if plan.source.dirty { code.push_str(". Lo que no está en un commit se queda aquí"); }
        facts.push(("Código que sale de este PC", code));
        let limit = if plan.cut_short {
            match plan.job {
                Job::Agent { .. } => format!("hasta las {until}, porque la máquina se apaga sola (máx. 4 h por agente)"),
                Job::Build { .. } => format!("hasta las {until}, porque la máquina se apaga sola (máx. 2 h 30 min)"),
            }
        } else {
            match plan.job {
                Job::Agent { .. } => format!("4 h de trabajo (hasta las {until}, independiente del apagado de la VM)"),
                Job::Build { .. } if plan.concurrent => format!("2 h y media de trabajo (+ hasta 6 h en cola; hasta las {until})"),
                Job::Build { .. } => format!("2 h y media de trabajo (hasta las {until})"),
            }
        };
        facts.push(("Límite", limit));
        if let Some(active) = plan.build_queue_active.filter(|n| *n >= aether_run::MAX_CONCURRENT_BUILDS) {
            facts.push((
                "Cola en la VM",
                format!(
                    "{active} en curso o en cola; entrará en cola FIFO (máx. {} a la vez)",
                    aether_run::MAX_CONCURRENT_BUILDS
                ),
            ));
        }
        if plan.outdated {
            facts.push(("Aviso", "la máquina tiene otra versión del programa de Aether; conviene ejecutar otra vez el instalador".into()));
        }
        facts
    }

    fn task(&self) -> Option<(&'static str, &str)> {
        match &self.0 { Approval::Start { plan: Plan { job: Job::Agent { profile, task, .. }, .. }, .. } => Some((agent(profile), task)), _ => None }
    }

    /// The same card for who reads it as text.
    pub(in crate::aether) fn details(&self) -> String {
        if let Approval::Deliver { details, .. } | Approval::VmManage { details, .. } = &self.0 {
            return details.clone();
        }
        if let Approval::RestartVm(cycle) = &self.0 {
            return cycle.plan.details(cycle.next.as_ref().map(|next| next.label()).as_deref());
        }
        if let Approval::AuthLogin { plan } = &self.0 {
            return plan.details();
        }
        let task = self.task().map(|(_, task)| format!("\nTarea: {task}")).unwrap_or_default();
        self.facts().iter().fold(task, |text, (name, value)| format!("{text}\n{name}: {value}"))
    }

    pub(in crate::aether) fn parts(&self) -> Vec<ConfirmPart> {
        if let Approval::Deliver { parts, .. } | Approval::VmManage { parts, .. } = &self.0 {
            return parts.clone();
        }
        if let Approval::RestartVm(_) = &self.0 {
            return vec![ConfirmPart::action(self.summary()), ConfirmPart::data("Consecuencias", self.details())];
        }
        if let Approval::AuthLogin { plan } = &self.0 {
            return plan.parts();
        }
        let mut parts = vec![ConfirmPart::action(self.summary())];
        parts.extend(self.task().map(|(who, task)| ConfirmPart::prompt(format!("Tarea para {who}"), task)));
        parts.extend(self.facts().into_iter().map(|(name, value)| ConfirmPart::data(name, value)));
        if let Approval::Start { plan, .. } = &self.0 {
            parts.extend(plan.handoff().map(|handoff| ConfirmPart::document("Handoff completo", handoff)));
        }
        parts
    }

    pub(in crate::aether) fn consequences(&self) -> Vec<&'static str> {
        const FOLLOWS: &str = "Sigue en segundo plano: puedes seguir escribiendo y te aviso al terminar.";
        const READS: &str = "Cuando termine, el modelo de este chat lee las últimas líneas de su salida, sin claves reconocibles, y sigue con lo que pediste.";
        let mut told = match &self.0 {
            Approval::Deliver { plan, .. } => plan.consequences(),
            Approval::VmManage { plan, .. } => plan.consequences(),
            Approval::RestartVm(_) => vec!["Detiene e inicia una VM compartida; puede interrumpir otros trabajos y cambiar la IP.", "El reinicio no aprueba ni lanza ningún agente ni compilación."],
            Approval::AuthLogin { plan } => plan.consequences(),
            Approval::Start { plan: Plan { job: Job::Agent { .. }, .. }, .. } => vec![
                FOLLOWS,
                "Lo que haga llega a una rama aparte; no se une a nada.",
                "Si continúas en la terminal, sus cambios también vuelven al salir del agente.",
                "Gasta la suscripción iniciada en esa máquina. No puedo comprobar si cobra algo más; si se queda sin cuota, traigo lo que lleve.",
            ],
            Approval::Start { plan: Plan { job: Job::Build { level: "release" | windows_release::RECIPE }, .. }, .. } =>
                vec![FOLLOWS, "Los programas compilados llegan a la carpeta de datos de Aether; aquí no se ejecuta nada."],
            Approval::Start { .. } => vec![FOLLOWS],
            Approval::Stop { .. } => vec!["Se pierde lo que lleve hecho."],
            Approval::StopDelivery { .. } => vec!["Se detiene la entrega en la nube y el trabajo activo en la VM. La rama destino local no se modifica."],
        };
        if let Approval::Start { follows: true, .. } = &self.0 { told.push(READS); }
        told
    }
}

fn agent(profile: &str) -> &'static str { profile_name(profile).unwrap_or("el agente") }

/// Legacy target key for single-slot accounts without concurrency/queue capabilities.
fn row(machine: &str) -> String { format!("nube:{machine}") }

/// Per-run target key so concurrent agents and queued builds on one account each hold their own background ticket.
fn run_row(id: &str) -> String { format!("nube-run:{id}") }

fn target_for_record(db: &Store, r: &Record) -> String {
    let cap = if r.agent().is_some() {
        aether_run::agent::CONCURRENCY_CAPABILITY
    } else {
        aether_run::BUILD_QUEUE_CAPABILITY
    };
    if machines::has_cap(&db.conn, &r.plan.run.destination, cap).unwrap_or(false) {
        run_row(r.id())
    } else {
        row(&r.plan.run.destination)
    }
}

fn find_followed<'a>(followed: &'a [(String, String)], r: &Record) -> Option<&'a str> {
    let per_run = run_row(r.id());
    if let Some((_, step)) = followed.iter().find(|(target, _)| *target == per_run) {
        return Some(step.as_str());
    }
    let legacy = row(&r.plan.run.destination);
    followed.iter().find(|(target, _)| *target == legacy).map(|(_, step)| step.as_str())
}

fn many(n: u64, what: &str) -> String { format!("{n} {what}{}", if n == 1 { "" } else { "s" }) }

/// What a job is, for a sentence that goes on.
fn what(r: &Record) -> String {
    let (commit, place) = (&r.plan.run.source_sha, &r.plan.run.destination);
    match (r.agent(), r.plan.run.recipe.name.as_str()) {
        (Some(profile), _) => {
            let task = continuity::summary(r).map(|task| format!(" («{}»)", clean(&task, 70))).unwrap_or_default();
            format!("{} en «{place}»{task}", agent(profile))
        }
        (None, "release") => format!("la compilación del commit {commit:.7} en «{place}»"),
        (None, windows_release::RECIPE) => format!("la compilación para Windows del commit {commit:.7} en «{place}»"),
        _ => format!("las pruebas del commit {commit:.7} en «{place}»"),
    }
}

const MANUAL_RESULT: &str = "no encontré la autorización del chat para recoger ese trabajo. Consulta el resultado con /llevar o /compilar según corresponda";

pub(super) fn authorized_origin(db: &Store, root: &Path, id: &str) -> Result<Origin, String> {
    Origin::of(db, id).filter(|origin| origin.root == root).ok_or_else(|| MANUAL_RESULT.into())
}

/// Follows a job and says how it ended. `None` when there is nothing to say: someone stopped it, who already had an
/// answer, or Aether is closing.
fn attend(
    db: &mut Store, repo: &Checkout<'_>, project: &str, id: &str, branch: Option<&str>, io: &Io<'_>,
    mut trace: Option<crate::aether::activity::Trace>,
) -> Result<Option<Report>, String> {
    authorized_origin(db, repo.root, id)?;
    let end = follow_observed(db, repo, project, id, io, trace.as_mut())?;
    let session = format!("Sesión {id:.12}");
    // One that failed ends once its last words are here: they are what its card shows.
    let mut failed = None;
    if let Some(mut trace) = trace {
        // The run's result is not the later delivery report. Losing contact
        // or closing the observer does not mean the remote process failed.
        use crate::aether::activity::Outcome as State;
        let state = match &end {
            End::Done(r) => match r.outcome {
                Some(Outcome::Passed) => State::Succeeded,
                Some(Outcome::Failed | Outcome::Refused) => State::Failed,
                Some(Outcome::Cancelled) => State::Cancelled,
                Some(Outcome::Incomplete) | None => State::Unknown,
            },
            End::Lost(_) | End::Unconfirmed { .. } | End::Silent(_) | End::Closing => State::Unknown,
        };
        match &end {
            End::Done(r) if state == State::Failed => {
                let code = r.receipt.as_ref().and_then(|v| v["exit_code"].as_i64()).and_then(|code| i32::try_from(code).ok());
                failed = Some((trace, code, deliver::failure(r, false)));
            }
            End::Unconfirmed { deadline_passed, .. } => {
                let note = if *deadline_passed {
                    "La VM responde, pero el encargo superó su límite de tiempo sin dejar recibo final."
                } else {
                    "La VM responde, pero no pudo confirmar cómo terminó el encargo."
                };
                trace.left(None, note, "");
                trace.finish(state, &session);
            }
            End::Silent(_) => {
                trace.left(None, "La máquina dejó de responder y no sé cómo terminó.", "");
                trace.finish(state, &session);
            }
            _ => trace.finish(state, &session),
        }
    }
    let (r, lost) = match end {
        End::Done(r) if r.outcome == Some(Outcome::Cancelled) => return Ok(None),
        End::Done(r) => (r, false),
        End::Lost(r) => (r, true),
        End::Closing => return Ok(None),
        End::Unconfirmed { record: r, deadline_passed } => {
            let detail = if deadline_passed {
                format!(
                    "«{}» sigue respondiendo, pero {} superó su límite de tiempo y su proceso o terminal se cerró sin recibo final. Queda registrado: pide el resultado si quieres comprobar qué quedó o abre una nueva tarea.",
                    r.plan.run.destination, what(&r)
                )
            } else {
                format!(
                    "«{}» sigue respondiendo, pero no pudo confirmar cómo terminó {} (el proceso o terminal no dejó recibo final). Queda registrado: pide el resultado para volver a comprobarlo.",
                    r.plan.run.destination, what(&r)
                )
            };
            return Ok(Some(Report::new(false, detail)));
        }
        End::Silent(r) => return Ok(Some(Report::new(false, format!(
            "«{}» dejó de responder y no sé cómo terminó {}. Queda registrado: cuando la máquina esté encendida, pide el resultado y sigo desde ahí.",
            r.plan.run.destination, what(&r))))),
    };
    let report = delivered(db, repo, &r, id, branch, lost, io);
    if let Some((mut trace, code, why)) = failed {
        let output = report.as_ref().ok().and_then(|report| report.output.as_deref()).unwrap_or_default();
        trace.left(code, &why, output);
        trace.finish(crate::aether::activity::Outcome::Failed, &session);
    }
    let mut report = report?;
    if report.landed.is_some() || (r.outcome == Some(Outcome::Passed)
        && matches!(r.plan.run.recipe.name.as_str(), "release" | windows_release::RECIPE))
    {
        report.text.push_str(&format!("\nPara localizar la entrega en este PC: «archivos de la VM {:.12}».", r.id()));
    }
    Ok(Some(report))
}

/// What an ended job leaves here, as its chat is told.
fn delivered(db: &mut Store, repo: &Checkout<'_>, r: &Record, id: &str, branch: Option<&str>, lost: bool, io: &Io<'_>) -> Result<Report, String> {
    authorized_origin(db, repo.root, id)?;
    let Some(visit) = visits::delivery(db, r, io)? else { return deliver::report(db, repo, r, branch, lost, io) };
    let mut rep = deliver::visit(db, repo, r, branch, visit, io)?;
    // An empty closing visit ("no cambió ningún archivo") has nothing landed to act on;
    // post the notice in chat without waking the LLM for an unsolicited turn.
    if rep.ok && rep.landed.is_none() && rep.output.as_deref().is_some_and(str::is_empty) {
        rep.output = None;
    }
    Ok(rep)
}

/// What the state of a project shows, after asking the machines about the jobs that nobody follows.
fn overview(
    db: &mut Store, repo: Option<(&Checkout<'_>, &str)>, followed: &[(String, String)], ask: bool, io: &Io<'_>,
) -> Result<String, String> {
    machines::initialize(&db.conn)?;
    let known = registered(db, None)?;
    if known.is_empty() { return nobody(db, "", &Work::Build { level: "full" }, None); }
    let asking = ask.then(|| vitals::ask(db, &known));
    let answers = if ask { vitals::answers(db, &known, io.request) } else { Vec::new() };
    let on = |id: &str| answers.iter().find(|(name, _)| name == id).map(|(_, same_boot)| *same_boot);
    let owned_runs = match repo {
        Some((_, project)) => delivery::delivery_owned_run_ids(db, project)?,
        None => Default::default(),
    };
    if let Some((repo, project)) = repo.filter(|_| ask) {
        for r in open(db, project)? {
            if owned_runs.contains(r.id()) { continue; }
            let answered = matches!(on(&r.plan.run.destination), Some(Some(_)));
            let watched = find_followed(followed, &r).is_some();
            // Whatever goes wrong here, the job stays as it was and its line says so.
            if answered && !watched { let _ = step(db, repo, &r, Message::Status, io.now, io.request); }
        }
    }
    let told = match asking {
        Some(asking) => vitals::now(db, &known, asking, &|id| on(id).map(|answer| answer.is_some()), io.request, (io.now)()),
        None => vitals::Told { sheets: vitals::last(db, &known, (io.now)()), notes: Vec::new() },
    };

    // A refresh can free a slot. Count after probing and read the project
    // rows in the same snapshot, without keeping a transaction across I/O.
    let snapshot = db.conn.unchecked_transaction().map_err(|e| format!("registro de Compute: {e}"))?;
    let mut active_by_machine = std::collections::HashMap::<String, usize>::new();
    Store::visit_occupied(&snapshot, |r| {
        if r.plan.run.recipe.name != "source-pack" {
            *active_by_machine.entry(r.plan.run.destination.clone()).or_default() += 1;
        }
        Ok(())
    })?;
    let (deliveries, all) = match repo {
        Some((_, project)) => (
            delivery::delivery_status(db, project, None)?,
            jobs(db, Some(project))?.into_iter().filter(|r| !owned_runs.contains(r.id())).collect::<Vec<_>>(),
        ),
        None => (Vec::new(), Vec::new()),
    };
    snapshot.commit().map_err(|e| format!("registro de Compute: {e}"))?;

    let mut lines = vec!["Máquinas".to_owned()];
    for sheet in told.sheets {
        lines.extend(sheet.lines);
        for machine in sheet.accounts {
            let role = machines::role(&db.conn, &machine.id)?;
            let mut line = format!("- {} · {}", machine.id, match role {
                Some(Role::Agent) => {
                    let ready: Vec<_> = machines::agents(&db.conn, &machine.id)?.keys().filter_map(|id| profile_name(id)).collect();
                    if ready.is_empty() { "ningún agente listo".into() } else { ready.join(", ") }
                }
                Some(Role::Build) => "compila y prueba".into(),
                None => "sin comprobar".into(),
            });
            line.push_str(match machine.state.as_str() {
                "paused" => " · en pausa",
                "blocked" => " · bloqueada: contestó otro servidor en su dirección",
                _ => match on(&machine.id) {
                    Some(Some(_)) => " · responde",
                    Some(None) => " · no responde",
                    None => "",
                },
            });
            let active = active_by_machine.get(&machine.id).copied().unwrap_or(0);
            if active > 0 {
                match role {
                    Some(Role::Build)
                        if machines::has_cap(&db.conn, &machine.id, aether_run::BUILD_QUEUE_CAPABILITY)
                            .unwrap_or(false) =>
                    {
                        line.push_str(&format!(
                            " · {active} en curso/cola (máx. {})",
                            aether_run::MAX_CONCURRENT_BUILDS
                        ));
                    }
                    Some(Role::Agent)
                        if machines::has_cap(&db.conn, &machine.id, aether_run::agent::CONCURRENCY_CAPABILITY)
                            .unwrap_or(false) =>
                    {
                        line.push_str(&format!(" · {active} en marcha"));
                    }
                    _ => {}
                }
            }
            if let Some((_, project)) = repo {
                let grant = machines::get_grant(&db.conn, &machine.id, project)?;
                if !(grant.build || grant.agent) { line.push_str(" · no conoce este proyecto"); }
            }
            // The time that was read before a restart says nothing of this one.
            if !sheet.stops && on(&machine.id) == Some(Some(true)) {
                if let Some(at) = machines::stops_ms(&db.conn, &machine.id)?.filter(|at| *at > (io.now)()) {
                    line.push_str(&format!(" · se apaga a las {}", db.clock(at)));
                }
            }
            lines.push(line);
            if role == Some(Role::Agent) {
                if let Some(auth_line) = auth::cached_summary_line(db, &machine.id) {
                    lines.push(format!("  {auth_line}"));
                }
            }
        }
    }
    lines.extend(told.notes);
    if repo.is_none() { return Ok(lines.join("\n")); }
    let shown: Vec<_> = all.iter().filter(|r| r.phase != Phase::Ended)
        .chain(all.iter().filter(|r| r.phase == Phase::Ended).take(FINISHED)).collect();
    let shown_deliveries: Vec<_> = deliveries.iter().filter(|d| !d.phase.is_terminal())
        .chain(deliveries.iter().filter(|d| d.phase.is_terminal()).take(FINISHED)).collect();
    if shown.is_empty() && shown_deliveries.is_empty() {
        lines.push("En este proyecto todavía no se ha enviado ningún trabajo".into());
        return Ok(lines.join("\n"));
    }
    if !shown_deliveries.is_empty() {
        lines.push("Entregas en la nube de este proyecto".into());
        let now = (io.now)();
        for d in shown_deliveries {
            if d.phase.is_terminal() {
                lines.push(format!("- {} · {}", d.summary, db.day(d.updated_ms)));
            } else {
                let step = followed.iter().find(|(target, _)| *target == d.target_lock())
                    .map(|(_, step)| step.as_str()).filter(|s| !s.is_empty());
                let detail = match step {
                    Some(s) => format!("{} ({s})", d.phase.label_es()),
                    None => d.phase.label_es().into(),
                };
                lines.push(format!(
                    "- {:.8} · entrega {} -> {} · {detail} · ronda {}/{} · desde hace {}",
                    d.delivery_id, d.branches.join(", "), d.target_branch, d.round, d.max_repairs,
                    elapsed(now.saturating_sub(d.created_ms)),
                ));
            }
        }
    }
    if !shown.is_empty() {
        lines.push("Trabajos de este proyecto".into());
        for r in shown {
            let step = find_followed(followed, r);
            let progress = if r.phase != Phase::Ended && on(&r.plan.run.destination) == Some(None) {
                format!("sin contacto · no se sabe cómo sigue · última noticia a las {}", db.clock(r.changed_ms))
            } else { state(db, r, step, (io.now)()) };
            let ended = if r.phase == Phase::Ended { format!(" · {}", db.day(r.changed_ms)) } else { String::new() };
            lines.push(format!("- {:.8} · {} · {}{ended}", r.id(), what(r), progress));
        }
    }
    Ok(lines.join("\n"))
}

fn state(db: &Store, r: &Record, step: Option<&str>, now: u64) -> String {
    if r.phase != Phase::Ended {
        let expired = r.phase == Phase::Uncertain && now >= r.plan.run.permit.deadline_ms;
        let step = step.filter(|step| !step.is_empty()).map_or_else(|| {
            if expired { "plazo vencido sin recibo final".into() } else { doing(r) }
        }, str::to_owned);
        let limit = if expired {
            String::new()
        } else if r.agent().is_some() {
            format!(" · límite del agente 4 h (hasta las {})", db.clock(r.plan.run.permit.deadline_ms))
        } else {
            format!(" · límite hasta las {}", db.clock(r.plan.run.permit.deadline_ms))
        };
        return format!("{step} · desde hace {}{limit}", elapsed(now.saturating_sub(r.created_ms)));
    }
    match r.outcome {
        _ if !deliver::settled(db, r) => "terminó; falta traer su resultado".into(),
        Some(Outcome::Passed) => match deliver::branch(db, r) {
            Some(branch) => format!("terminó; su trabajo está en la rama {branch}"),
            None => "terminó bien".into(),
        },
        Some(Outcome::Cancelled) => "se canceló".into(),
        Some(Outcome::Failed) if continuity::permit_timeout(r) => "se detuvo al cumplirse el límite de 4 h".into(),
        Some(Outcome::Failed) => "no terminó bien; pide su resultado para ver el motivo".into(),
        Some(Outcome::Refused) => "la máquina no lo admitió".into(),
        _ => deliver::branch(db, r).map_or_else(|| "se cortó".into(), |branch| format!("se cortó; lo que dejó está en la rama {branch}")),
    }
}

/// The job someone means: the one with that id or, without one, the only candidate or the newest.
fn pick(db: &Store, project: &str, id: Option<&str>, wanted: impl Fn(&Record) -> bool, none: &str) -> Result<Record, String> {
    let all = jobs(db, Some(project))?;
    match id {
        Some(id) if id.len() >= 6 => all.into_iter().find(|r| r.id().starts_with(&id.to_lowercase()))
            .ok_or_else(|| format!("no hay ningún trabajo «{}» en este proyecto", clean(id, 40))),
        Some(_) => Err("el id de un trabajo tiene al menos 6 caracteres; pide el estado de la nube para verlo".into()),
        None => all.into_iter().find(wanted).ok_or_else(|| none.into()),
    }
}

/// What a thread that follows a job needs of the one that started it.
struct Line {
    engine: std::sync::Weak<Aether>,
    data: PathBuf,
    link: Link,
    runner: Arc<dyn crate::aether::workspace::Runner>,
    root: PathBuf,
    /// Where its news go.
    chat: waits::Origin,
}

impl Line {
    /// Runs `work` against the registry and the machines, with the row of the job to say where it is.
    fn run<T>(&self, ticket: &Ticket, work: impl FnOnce(&mut Store, &Checkout<'_>, &Io<'_>) -> Result<T, String>) -> Result<T, String> {
        let mut db = Store::open(&self.data)?;
        let repo = Checkout::new(self.runner.as_ref(), &self.root);
        // The engine goes away before the process: until then a wait notices it soon.
        let wait = |time: Duration| {
            let start = Instant::now();
            while start.elapsed() < time {
                if self.engine.strong_count() == 0 { return false; }
                std::thread::sleep(Duration::from_millis(200).min(time));
            }
            self.engine.strong_count() > 0
        };
        let events = self.engine.upgrade().map(|engine| engine.assistant.event_store());
        work(&mut db, &repo, &Io { events: events.as_deref(), now: &now_ms, request: &*self.link, wait: &wait, say: &|text| ticket.step(text) })
    }
}

impl Aether {
    /// A local hint for destination wording. It never initializes the Compute store or probes a VM; the actual
    /// project grant, capability, reachability and capacity are rechecked when a build is prepared.
    pub(in crate::aether) fn has_cloud_builder(&self) -> bool {
        self.cloud_registry().is_some_and(|db| super::has_build_builder(&db, None).unwrap_or(false))
    }

    /// The instructions of the tool, when the user speaks of a machine of theirs, the last answer did or a job is running.
    pub(in crate::aether) fn cloud_machine_prompt(&self, user: &str) -> &'static str {
        let answered = || self.history().iter().rev().find(|turn| turn.role == "aether").is_some_and(|turn| guide::named(&turn.text));
        let running = || self.background.running().iter().any(|job| {
            job.kind == AUDIT || job.kind == delivery::AUDIT || job.kind == vm::gcloud::AUDIT || job.kind == auth::AUDIT
        }) || self.cloud_auth.get(&self.conversation_key()).is_some();
        if guide::named(user) || running() || answered() { guide::GUIDE } else { "" }
    }

    pub(super) fn cloud_link(&self) -> Link {
        #[cfg(test)]
        if let Some(link) = self.cloud_link.lock().unwrap().clone() { return link; }
        Arc::new(crate::aether::compute::ssh::request)
    }

    fn cloud_store(&self) -> Result<Store, String> {
        let data = self.assistant.memory().and_then(|m| m.live_data_dir()).ok_or("no hay una carpeta de datos donde llevar el registro")?;
        Store::open(&data)
    }

    /// The repository of a folder, and its project in the registry.
    fn cloud_project_of(&self, db: &mut Store, folder: Option<&str>) -> Result<(PathBuf, String), String> {
        let folder = self.compute_folder(folder.ok_or(FOLDER)?)?;
        let args = ["rev-parse", "--show-toplevel"].map(str::to_owned);
        let root = match self.runner.run_readonly_git(&args, &folder) {
            Ok((0, top)) => self.compute_folder(top.trim_end_matches(['\r', '\n']))?,
            _ => return Err("esa carpeta no es un proyecto de Git".into()),
        };
        let project = db.project(&Checkout::new(self.runner.as_ref(), &root).project_key()?)?;
        Ok((root, project))
    }

    /// Validates `folder` through `agent_repository` (saved working root, never mere `seen`),
    /// required by Cloud Delivery because it may advance local `target` and clean absorbed worktrees.
    fn delivery_project_of(&self, db: &mut Store, folder: Option<&str>) -> Result<(PathBuf, String), String> {
        let repo_path = self.agent_repository(folder.ok_or(FOLDER)?)?;
        let root = crate::aether::workspace::real_path(&repo_path)?;
        let project = db.project(&Checkout::new(self.runner.as_ref(), &root).project_key()?)?;
        Ok((root, project))
    }

    pub(in crate::aether) fn cloud_machine_tool(&self, call: &Call) -> ToolOutcome {
        self.cloud_machine_tool_for(call, LaunchIntent::Propose, None, None)
    }

    /// Only the launch picker supplies a dispatch mode. The tool's own `mode` belongs to VM setup.
    pub(in crate::aether) fn cloud_machine_tool_for(&self, call: &Call, intent: LaunchIntent, warm: Option<&WarmSurvey>, mode: Option<LaunchMode>) -> ToolOutcome {
        let req = match serde_json::from_value::<Request>(call.args.clone()) {
            Ok(req) => req,
            Err(_) => return self.refuse(TOOL, &invalid_cloud_request_reason(&call.args)),
        };
        if self.read_only_host() && !matches!(req.action, Action::Status | Action::AuthStatus) { return self.refuse(TOOL, READ_ONLY_REFUSAL); }
        if req.action != Action::Agent && (req.model.is_some() || req.effort.is_some() || mode.is_some()) {
            return self.refuse(TOOL, "model y effort solo se usan con action=\"agent\"");
        }
        if req.action != Action::AuthLogin && req.provider.is_some() {
            return self.refuse(TOOL, "provider solo se usa con action=\"auth_login\"");
        }
        if req.action != Action::Status && req.since_hours.is_some() {
            return self.refuse(TOOL, &crate::aether::refusal::Because::Arguments.says("sinceHoursAgo solo se usa con action=\"status\""));
        }
        // It opens at once, and nobody asked for it.
        if req.action == Action::Terminal && self.waits.unasked() && !self.requested_action() { return self.refuse(TOOL, UNASKED_REFUSAL); }
        if req.action == Action::Deliver {
            if req.task.is_some() || req.level.is_some() || req.id.is_some() || req.agent.is_some() {
                return self.refuse(TOOL, "en deliver no indiques task, level, id ni agent (usa repair_agent para elegir el agente de reparación)");
            }
        } else if req.has_deliver_fields() {
            return self.refuse(TOOL, "branches, target, platforms, repair_agent, max_repairs, deliver_binaries, install_binaries, integrate_target y cleanup_worktrees solo se usan con action=\"deliver\"");
        }
        if req.action == Action::Prepare {
            if req.task.is_some() || req.level.is_some() || req.id.is_some() || req.agent.is_some() {
                return self.refuse(TOOL, "en prepare indica solo folder y opcionalmente machine, mode (auto o script) y windows");
            }
        } else if req.has_prepare_fields() {
            return self.refuse(TOOL, "mode y windows solo se usan con action=\"prepare\"");
        }
        let done = match req.action {
            Action::Status => self.cloud_status(&req),
            Action::AuthStatus => self.cloud_auth_status(&req),
            Action::AuthLogin => return self.cloud_auth_login(&req).unwrap_or_else(|why| self.refuse(TOOL, &why)),
            Action::AuthCancel => self.cloud_auth_cancel(&req),
            Action::Agent | Action::Build | Action::Repair => return self.cloud_launch_request(&req, intent, warm, mode).unwrap_or_else(|why| self.refuse(TOOL, &why)),
            Action::Deliver => return self.cloud_deliver(&req).unwrap_or_else(|why| self.refuse(TOOL, &why)),
            Action::Cancel => return self.cloud_stop(&req).unwrap_or_else(|why| self.refuse(TOOL, &why)),
            Action::Result => self.cloud_result(&req),
            Action::Files => self.cloud_files(&req),
            Action::Prepare => return self.cloud_prepare(&req).unwrap_or_else(|why| self.refuse(TOOL, &why)),
            Action::Restart => return self.cloud_restart(&req).unwrap_or_else(|why| self.refuse(TOOL, &why)),
            Action::Terminal => self.cloud_terminal(&req),
        };
        match done {
            Ok(text) => {
                self.emit(AetherEvent::Tool { tool: TOOL.into(), ok: true, summary: clean(text.lines().next().unwrap_or_default(), 160) });
                ToolOutcome::Result(text)
            }
            Err(why) => self.refuse(TOOL, &why),
        }
    }

    /// Spawns a read-only background VM pre-survey for the launch picker once the user picks "Máquina virtual".
    pub(in crate::aether) fn warm_cloud_survey(&self, id: &str, folder: &str, agent: Option<&str>) -> Option<Arc<WarmSurvey>> {
        if self.read_only_host() { return None; }
        let engine = self.me.get()?.clone();
        let data = self.assistant.memory().and_then(|m| m.live_data_dir())?;
        let link = self.cloud_link();
        let runner = self.runner.clone();
        let folder = folder.to_owned();
        let agent = agent.map(str::to_owned);
        let slot = WarmSurvey::start(id.to_owned());
        let slot_bg = Arc::clone(&slot);
        let spawned = std::thread::Builder::new().name("aether-cloud-warm".into()).spawn(move || {
            let Some(engine) = engine.upgrade() else { slot_bg.finish(None); return; };
            let Ok(mut db) = Store::open(&data) else { slot_bg.finish(None); return; };
            let Ok((root, project)) = engine.cloud_project_of(&mut db, Some(&folder)) else { slot_bg.finish(None); return; };
            let repo = Checkout::new(runner.as_ref(), &root);
            let io = Io { events: None, now: &now_ms, request: &*link, wait: &|_| false, say: &|_| {} };
            warm_survey(&mut db, &repo, &project, agent.as_deref(), &io, &slot_bg);
        });
        if spawned.is_err() {
            slot.finish(None);
            return None;
        }
        Some(slot)
    }

    /// The card of a launch whose task is a whole handoff. The handoff comes from AETHER, never from an argument of a model.
    pub(in crate::aether) fn cloud_errand(&self, errand: Errand) -> ToolOutcome {
        self.cloud_errand_for(errand, LaunchIntent::Propose, None)
    }

    pub(in crate::aether) fn cloud_errand_for(&self, errand: Errand, intent: LaunchIntent, warm: Option<&WarmSurvey>) -> ToolOutcome {
        if self.read_only_host() { return self.refuse(TOOL, READ_ONLY_REFUSAL); }
        self.cloud_launch_errand(errand, intent, warm).unwrap_or_else(|why| self.refuse(TOOL, &why))
    }

    fn cloud_launch_errand(&self, errand: Errand, intent: LaunchIntent, warm: Option<&WarmSurvey>) -> Result<ToolOutcome, String> {
        let Errand { folder, agent, model, effort, mode, purpose, handoff, base, notes } = errand;
        let work = Work::agent(Some(&agent), &named(&purpose))?.with_handoff(handoff)?.with_launch(model, effort, mode)?;
        let mut db = self.cloud_store()?;
        let (root, project) = self.cloud_project_of(&mut db, Some(&folder))?;
        let repo = Checkout::new(self.runner.as_ref(), &root);
        // The machine works from the commit of the folder. Another one is not what the handoff describes.
        let (commit, _) = repo.head()?;
        if commit != base {
            return Err(format!("el encargo parte del commit {base:.7} y la carpeta está ahora en {commit:.7}, que es el que usaría la máquina virtual. Pídelo otra vez desde ese commit o inícialo en este PC"));
        }
        let link = self.cloud_link();
        let io = Io { events: None, now: &now_ms, request: &*link, wait: &|_| false, say: &|_| {} };
        let prepared = prepare_for_chat(&mut db, &repo, &project, &work, None, &io, warm)?;
        self.offer_prepared(&db, prepared, work, None, notes, intent)
    }

    /// The task someone wrote for an agent. One that only points to a handoff of this PC takes its text along, because no
    /// path of this PC opens in the machine.
    fn cloud_task(&self, agent: Option<&str>, task: &str) -> Result<Work, String> {
        let Some((mission, said)) = handoff_pointer(task_without_closing_instruction(task)) else {
            // The local task closer asks where to build. Keep any web policy before it.
            let task = task.strip_suffix(crate::aether::edit::handoff::TASK_DONE_INSTRUCTION).unwrap_or(task);
            return Work::agent(agent, task);
        };
        // Only the handoff of a mission AETHER launched is read, as `mission_handoff` does.
        let known = self.missions.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().any(|m| m.request.id == mission)
            || self.assistant.memory().is_some_and(|memory| memory.mission_briefs().iter().any(|saved| saved.id == mission));
        if !known {
            return Err(format!("la tarea apunta al handoff {mission}, que no está entre las misiones de AETHER, y la máquina virtual no puede abrir una ruta de este PC; escribe la tarea completa"));
        }
        let store = self.handoff_store.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone().ok_or("no hay una carpeta de handoffs en este PC; escribe la tarea completa")?;
        let (purpose, handoff) = store.for_cloud(mission, said)?;
        Work::agent(agent, &named(&purpose))?.with_handoff(handoff)
    }

    fn offer_cloud_start(&self, db: &Store, plan: Plan, repair: Option<super::repair::Failure>,
        notes: Vec<(&'static str, String)>, intent: LaunchIntent) -> ToolOutcome {
        let (danger, until, follows) = (plan.danger(), db.clock(plan.ends_ms), self.goes_on_alone());
        // The final plan can reveal a risk in the full handoff that the picker did not show.
        let picked = matches!(intent, LaunchIntent::Picked) && matches!(plan.job, Job::Agent { .. })
            && repair.is_none() && danger.is_empty();
        let ask = Ask(Approval::Start { plan, until, repair, notes, follows });
        if !picked {
            return self.ask_op(Op::CloudMachine(Box::new(ask)), danger);
        }
        let mut ran = false;
        let reply = self.start_cloud_machine(ask, &mut ran);
        if ran { ToolOutcome::Result(reply) } else { self.refuse(TOOL, &reply) }
    }

    fn cloud_launch_request(&self, req: &Request, intent: LaunchIntent, warm: Option<&WarmSurvey>, mode: Option<LaunchMode>) -> Result<ToolOutcome, String> {
        let work = match req.action {
            Action::Repair => None, // Requires a verified receipt from this project.
            Action::Agent => {
                let agent = given(&req.agent);
                let (model, effort) = match (given(&req.model), given(&req.effort)) {
                    (None, None) => (None, None),
                    (m, e) => {
                        let Some(raw_agent) = agent else {
                            return Err("indica el agente cuando elijas modelo o esfuerzo para la máquina virtual".into());
                        };
                        let canonical = continuity::agent_id(&raw_agent.to_lowercase().replace([' ', '_'], "-"))
                            .ok_or("en la nube trabajan codex, claude, antigravity, opencode y gentle-shell; elige uno de ellos")?;
                        let validated = crate::assistant::actions::launch::validate(
                            canonical,
                            m.unwrap_or_default(),
                            e.unwrap_or_default(),
                            "",
                        )?;
                        (validated.model, validated.effort)
                    }
                };
                Some(self.cloud_task(agent, given(&req.task).unwrap_or_default())?.with_launch(model, effort, mode)?)
            }
            _ => Some(Work::Build { level: match given(&req.level) {
                None if cfg!(windows) => windows_release::RECIPE,
                None | Some("release") => "release",
                Some(windows_release::RECIPE) => windows_release::RECIPE,
                Some("full") => "full",
                Some(_) => return Err("elige release-windows (.exe), release (Linux) o full (pruebas)".into()),
            } }),
        };
        let mut db = self.cloud_store()?;
        let (root, project) = self.cloud_project_of(&mut db, given(&req.folder))?;
        let repo = Checkout::new(self.runner.as_ref(), &root);
        let link = self.cloud_link();
        let io = Io { events: None, now: &now_ms, request: &*link, wait: &|_| false, say: &|_| {} };
        let (work, repair) = match work {
            Some(work) => (work, None),
            None => {
                if req.task.is_some() || req.level.is_some() {
                    return Err("la reparación usa el fallo registrado; no indiques otra tarea ni otro nivel".into());
                }
                let id = given(&req.id).ok_or("indica el ID de la compilación fallida que muestra el estado de la nube")?;
                let agent = given(&req.agent).ok_or("elige Codex, Claude, Antigravity, OpenCode o Gentle Shell para este fallo")?;
                let (work, failure) = super::repair::request(&db, &repo, &project, id, agent, &io)?;
                (work, Some(failure))
            }
        };
        let prepared = prepare_for_chat(&mut db, &repo, &project, &work, given(&req.machine), &io, warm)?;
        self.offer_prepared(&db, prepared, work, repair, Vec::new(), intent)
    }

    fn offer_prepared(&self, db: &Store, prepared: super::Prepared, work: Work, repair: Option<super::repair::Failure>,
        notes: Vec<(&'static str, String)>, intent: LaunchIntent) -> Result<ToolOutcome, String> {
        let plan = match prepared {
            super::Prepared::Ready(plan) => plan,
            super::Prepared::Short(shortage, source) => {
                let runner = vm::gcloud::runner_for(&db.dir);
                let next = Box::new(ResumeLaunch {
                    root: source.root, project: source.project, base: source.commit, branch: source.branch,
                    machine: shortage.machine.clone(), work, repair, notes,
                });
                let plan = vm::gcloud::restart::prepare_restart(db, shortage, &*runner)?;
                return Ok(self.power_card(PowerCycle {
                    plan, root: next.root.clone(), project: next.project.clone(), next: Some(next),
                }));
            }
        };
        if let Some(failure) = &repair { failure.plan(&plan)?; }
        Ok(self.offer_cloud_start(db, plan, repair, notes, intent))
    }

    /// Reprobe and build a fresh ordinary approval, or start it when it goes on with the order that asked for it
    /// (`Aether::wake`). A stale launch must never trigger a second power cycle.
    pub(in crate::aether) fn resume_after_power(&self, next: ResumeLaunch) -> Result<String, String> {
        if self.read_only_host() || self.stop.load(std::sync::atomic::Ordering::SeqCst) || self.web_tainted() {
            return Err("el chat ya no admite esta operación".into());
        }
        let mut db = self.cloud_store()?;
        next.check(self, &mut db)?;
        let repo = Checkout::new(self.runner.as_ref(), &next.root);
        let link = self.cloud_link();
        let io = Io { events: None, now: &now_ms, request: &*link, wait: &|_| false, say: &|_| {} };
        let plan = prepare(&mut db, &repo, &next.project, &next.work, Some(&next.machine), &io)?;
        if plan.source.commit != next.base || plan.source.branch != next.branch {
            return Err("la rama o el commit cambiaron durante la comprobación".into());
        }
        if let Some(failure) = &next.repair { failure.plan(&plan)?; }
        let offered = self.offer_cloud_start(&db, plan, next.repair, next.notes, LaunchIntent::Propose);
        let started = offered.dispatch_succeeded();
        match offered {
            ToolOutcome::Ask(question) => Ok(question),
            ToolOutcome::Result(text) if started => Ok(text),
            ToolOutcome::Result(text) => Err(crate::aether::refusal::why(&text).unwrap_or(&text).to_owned()),
        }
    }

    fn cloud_deliver(&self, req: &Request) -> Result<ToolOutcome, String> {
        let mut db = self.cloud_store()?;
        let (root, project) = self.delivery_project_of(&mut db, given(&req.folder))?;
        let mut dreq = delivery::DeliveryRequest::new(root.clone());
        if let Some(list) = &req.branches {
            let mut cleaned = Vec::with_capacity(list.len());
            for raw in list {
                let name = raw.trim();
                if name.is_empty() {
                    return Err("si indicas «branches», incluye solo nombres de ramas locales válidos".into());
                }
                cleaned.push(name.to_owned());
            }
            if cleaned.is_empty() {
                return Err("si indicas «branches», incluye al menos una rama local válida".into());
            }
            dreq.branches = Some(cleaned);
        }
        dreq.target = given(&req.target).map(str::to_owned);
        if let Some(list) = &req.platforms {
            if list.is_empty() {
                return Err("elige al menos una plataforma válida: windows, linux o ambas".into());
            }
            let mut parsed = Vec::with_capacity(list.len());
            for raw in list {
                parsed.push(delivery::DeliveryPlatform::parse(raw)?);
            }
            dreq.platforms = parsed;
        }
        dreq.repair_agent = given(&req.repair_agent).map(str::to_owned);
        if let Some(max) = req.max_repairs {
            if max > delivery::MAX_REPAIRS as u64 {
                return Err(format!(
                    "el máximo permitido de reparaciones automáticas es {}",
                    delivery::MAX_REPAIRS
                ));
            }
            dreq.max_repairs = Some(max as u8);
        }
        if let Some(v) = req.deliver_binaries { dreq.deliver_binaries = v; }
        if let Some(v) = req.install_binaries { dreq.install_binaries = v; }
        if let Some(v) = req.integrate_target { dreq.integrate_target = v; }
        if let Some(v) = req.cleanup_worktrees { dreq.cleanup_worktrees = v; }
        dreq.machine = given(&req.machine).map(str::to_owned);

        let repo = Checkout::new(self.runner.as_ref(), &root);
        let link = self.cloud_link();
        let io = Io { events: None, now: &now_ms, request: &*link, wait: &|_| false, say: &|_| {} };
        let plan = delivery::prepare_delivery(&mut db, &repo, &project, &dreq, &io)?;
        if !self.requested_delivery(&plan.target_branch, plan.included_branches.iter().map(|source| source.branch.as_str())) {
            return Err(crate::aether::refusal::Because::Permission.says("El destino de compilación ya está elegido, pero no pude vincular las ramas de esta entrega con la petición. Pregúntalo en una sola frase con sus nombres: «¿Integro A y B en C?». Su «sí» basta; no incluyas otras."));
        }
        let details = plan.details(&db);
        let parts = plan.parts(&db);
        Ok(self.ask_op(
            Op::CloudMachine(Box::new(Ask(Approval::Deliver { plan: Box::new(plan), details, parts }))),
            Vec::new(),
        ))
    }

    fn cloud_stop(&self, req: &Request) -> Result<ToolOutcome, String> {
        let mut db = self.cloud_store()?;
        let (root, project) = self.cloud_project_of(&mut db, given(&req.folder))?;
        let id = given(&req.id);
        if id.is_some_and(|id| id.len() < 6) {
            return Err("el id de un trabajo tiene al menos 6 caracteres; pide los trabajos activos para verlo".into());
        }
        // Resolve across both offline registries. Never pick a delivery over an independent
        // run just because we looked it up first. Its own child runs are not separate targets.
        let prefix = id.unwrap_or_default().to_ascii_lowercase();
        let deliveries = delivery::delivery_status(&db, &project, None)?.into_iter()
            .filter(|d| d.repo_root == root && d.delivery_id.starts_with(&prefix)
                && (id.is_some() || !d.phase.is_terminal())).collect::<Vec<_>>();
        let owned_runs = delivery::delivery_owned_run_ids(&db, &project)?;
        let runs = jobs(&db, Some(&project))?.into_iter().filter(|r| {
            r.id().starts_with(&prefix) && (id.is_some() || r.phase != Phase::Ended)
                && !owned_runs.contains(r.id()) && authorized_origin(&db, &root, r.id()).is_ok()
        }).collect::<Vec<_>>();
        if deliveries.len() + runs.len() > 1 {
            let choices = deliveries.iter().map(|d| format!("{:.12} → {}", d.delivery_id, clean(&d.target_branch, 80)))
                .chain(runs.iter().map(|r| format!("{:.12} → {}", r.id(), clean(&what(r), 80))))
                .collect::<Vec<_>>().join(", ");
            return Err(format!("Hay varios trabajos: {choices}. ¿Cuál quieres detener? Indica su id."));
        }
        if let Some(d) = deliveries.first() {
            if d.phase.is_terminal() {
                return Err(format!("la entrega {:.8} ya había terminado ({})", d.delivery_id, d.phase.label_es()));
            }
            let what = format!("la entrega {:.8} ({} -> {})", d.delivery_id, d.branches.join(", "), d.target_branch);
            let ask = Ask(Approval::StopDelivery { project, root, id: d.delivery_id.clone(), what, target: d.target_lock() });
            return Ok(self.ask_op(Op::CloudMachine(Box::new(ask)), Vec::new()));
        }
        let Some(r) = runs.first() else {
            return Err(match id {
                Some(_) => "no hay un trabajo del chat con ese id en esta carpeta",
                None => "no hay ningún trabajo en marcha en la nube en este proyecto",
            }.into());
        };
        if r.phase == Phase::Ended { return Err(format!("{} ya había terminado", what(r))); }
        let ask = Ask(Approval::Stop { project, root, id: r.id().into(), what: what(r),
            machine: r.plan.run.destination.clone(), agent: r.agent().is_some() });
        Ok(self.ask_op(Op::CloudMachine(Box::new(ask)), Vec::new()))
    }

    /// Stops a job or active Cloud Delivery and waits a moment for confirmation.
    pub(in crate::aether) fn run_cloud_stop(&self, ask: &Ask) -> Result<String, String> {
        if let Ask(Approval::StopDelivery { project, root, id, what, .. }) = ask {
            let mut db = self.cloud_store()?;
            let repo = Checkout::new(self.runner.as_ref(), root);
            let link = self.cloud_link();
            let io = Io { events: None, now: &now_ms, request: &*link, wait: &|_| false, say: &|_| {} };
            let mut status = delivery::cancel_delivery(&mut db, &repo, project, Some(id), &io)?;
            let start = Instant::now();
            while !status.phase.is_terminal() && start.elapsed() < STOPPING {
                std::thread::sleep(Duration::from_millis(150));
                if let Some(latest) = delivery::find_delivery(&db, project, id)? {
                    status = latest;
                }
            }
            return Ok(match status.phase {
                delivery::DeliveryPhase::Cancelled => format!("Paré {what}."),
                other if other.is_terminal() => format!("No hizo falta: {what} ya había terminado ({}).", other.label_es()),
                _ => format!("Pedí parar {what}; se detendrá al cerrar el paso actual. La rama destino no se modificará."),
            });
        }
        let Ask(Approval::Stop { project, root, id, what, .. }) = ask else { return Err("ese trabajo solo empieza en segundo plano".into()) };
        let mut db = self.cloud_store()?;
        let repo = Checkout::new(self.runner.as_ref(), root);
        let link = self.cloud_link();
        let mut r = db.lookup(project, id)?;
        let start = Instant::now();
        let mut stopped = false;
        while r.phase != Phase::Ended && start.elapsed() < STOPPING {
            let key = r.challenge().to_owned();
            let action = if stopped { Message::Status } else { Message::Stop(&key) };
            match step(&mut db, &repo, &r, action, &now_ms, &*link) {
                Ok(_) => stopped = true,
                // The thread that follows the job may have just written what it knows of it.
                Err(why) if !stopped && start.elapsed() > STOPPING / 3 => return Err(why),
                Err(_) => {}
            }
            r = db.lookup(project, id)?;
            if r.phase != Phase::Ended { std::thread::sleep(Duration::from_secs(2)); }
        }
        Ok(match (r.phase, r.outcome) {
            (Phase::Ended, Some(Outcome::Cancelled)) => format!("Paré {what}."),
            (Phase::Ended, _) => format!("No hizo falta: {what} ya había terminado."),
            _ => format!("Pedí parar {what}, pero la máquina no lo ha confirmado. No se lanzará otra vez."),
        })
    }

    fn cloud_restart(&self, req: &Request) -> Result<ToolOutcome, String> {
        if req.task.is_some() || req.level.is_some() || req.id.is_some() || req.agent.is_some() {
            return Err("en restart indica solo folder y machine; la autorización no incluye lanzar un trabajo".into());
        }
        let alias = given(&req.machine).ok_or("indica el alias exacto de la cuenta que usa la VM")?;
        let mut db = self.cloud_store()?;
        let (root, project) = self.cloud_project_of(&mut db, given(&req.folder))?;
        verify_grant(&db, &project, alias)?;
        let runner = vm::gcloud::runner_for(&db.dir);
        let plan = vm::gcloud::restart::requested_restart(&db, alias, &*runner)?;
        Ok(self.power_card(PowerCycle { plan, root, project, next: None }))
    }

    fn power_card(&self, cycle: PowerCycle) -> ToolOutcome {
        self.ask_op(Op::CloudMachine(Box::new(Ask(Approval::RestartVm(Box::new(cycle))))), Vec::new())
    }

    fn cloud_prepare(&self, req: &Request) -> Result<ToolOutcome, String> {
        let mode = match given(&req.mode) {
            None => None,
            Some("auto") => Some("auto"),
            Some("script") => Some("script"),
            Some(_) => return Err("en prepare, «mode» debe ser \"auto\" (gcloud) o \"script\" (aether-vm.sh)".into()),
        };
        let windows = req.windows.unwrap_or(cfg!(windows));
        let mut db = self.cloud_store()?;
        let (root, project) = self.cloud_project_of(&mut db, given(&req.folder))?;
        let repo = Checkout::new(self.runner.as_ref(), &root);

        if mode == Some("script") { return self.cloud_installer(&db, &repo, &project); }

        let link = self.cloud_link();
        let io = Io { events: None, now: &now_ms, request: &*link, wait: &|_| false, say: &|_| {} };
        let runner = vm::gcloud::runner_for(&db.dir);
        match vm::gcloud::prepare_vm_plan(&mut db, &repo, &project, given(&req.machine), windows, &io, &*runner)? {
            Ok(plan) => {
                let details = plan.details();
                let parts = plan.parts();
                Ok(self.ask_op(
                    Op::CloudMachine(Box::new(Ask(Approval::VmManage { plan: Box::new(plan), details, parts }))),
                    Vec::new(),
                ))
            }
            Err(why) if mode == Some("auto") => Err(format!(
                "no pude usar gcloud CLI automáticamente ({why}). Si prefieres el archivo manual, usa mode=\"script\"."
            )),
            // Default mode gracefully falls back to generating the offline installer script when gcloud is absent.
            Err(_) => self.cloud_installer(&db, &repo, &project),
        }
    }

    /// The script that prepares a machine by hand. It is written at once, so only for whoever asked for it.
    fn cloud_installer(&self, db: &Store, repo: &Checkout, project: &str) -> Result<ToolOutcome, String> {
        if self.waits.unasked() && !self.requested_action() { return Err(UNASKED_REFUSAL.into()); }
        let text = vm::installer(db, repo, project, false)?;
        self.emit(AetherEvent::Tool { tool: TOOL.into(), ok: true, summary: clean(text.lines().next().unwrap_or_default(), 160) });
        Ok(ToolOutcome::Result(text))
    }

    fn cloud_status(&self, req: &Request) -> Result<String, String> {
        let mut db = self.cloud_store()?;
        let here = given(&req.folder).map(|folder| self.cloud_project_of(&mut db, Some(folder))).transpose()?;
        let followed: Vec<_> = self.background.running().into_iter()
            .filter(|job| job.kind == AUDIT || job.kind == delivery::AUDIT || job.kind == vm::gcloud::AUDIT)
            .map(|job| (job.target, job.step)).collect();
        let link = self.cloud_link();
        let io = Io { events: None, now: &now_ms, request: &*link, wait: &|_| false, say: &|_| {} };
        let place = here.as_ref().map(|(root, project)| (Checkout::new(self.runner.as_ref(), root), project.as_str()));
        let asks = !self.read_only_host();
        let mut text = overview(&mut db, place.as_ref().map(|(repo, project)| (repo, *project)), &followed, asks, &io)?;
        if here.is_none() || req.since_hours.is_some() {
            let only = here.as_ref().map(|(_, project)| project.as_str());
            for line in state::dated(&db, only, req.since_hours, &|root| self.compute_folder(&root.to_string_lossy()).is_ok(), &followed)? {
                text.push_str(&format!("\n{line}"));
            }
        }
        if let (true, Some((root, project))) = (asks, &here) {
            if self.agent_repository(&root.to_string_lossy()).is_ok() {
                for d in delivery::delivery_status(&db, project, None)? {
                    if d.phase.is_terminal() || d.repo_root != *root || delivery::store::followed(&db, &d.delivery_id) { continue; }
                    if self.cloud_resume_delivery(&d, project, root).is_ok() {
                        text.push_str(&format!("\nSigo pendiente de la entrega {:.8} y te aviso cuando termine.", d.delivery_id));
                    }
                }
            }
            let owned_runs = delivery::delivery_owned_run_ids(&db, project)?;
            // The card of a job of the chat already said that its result would come by itself.
            for r in jobs(&db, Some(project))? {
                if owned_runs.contains(r.id()) { continue; }
                if authorized_origin(&db, root, r.id()).is_err() { continue; }
                if r.phase == Phase::Ended && deliver::settled(&db, &r) {
                    if !visits::pending(&db, &r, &io) { continue; }
                }
                if r.phase == Phase::Uncertain
                    && now_ms() >= r.plan.run.permit.deadline_ms.saturating_add(super::LATE_MS)
                {
                    continue;
                }
                if self.cloud_resume(&db, &r, root, None, self.origin().taking_up()).is_ok() { text.push_str(&format!("\nSigo pendiente de {:.8} y te aviso cuando tenga su resultado.", r.id())); }
            }
        }
        Ok(text)
    }

    /// Unlike status/result, a question about this PC must not probe or resume a job.
    fn cloud_files(&self, req: &Request) -> Result<String, String> {
        if req.agent.is_some() || req.task.is_some() || req.level.is_some() || req.machine.is_some() {
            return Err("para consultar copias locales indica solo la carpeta y, si lo sabes, el ID del trabajo".into());
        }
        let mut db = self.cloud_store()?;
        let (root, project) = self.cloud_project_of(&mut db, given(&req.folder))?;
        let label = |r: &Record| {
            let name = match r.plan.run.recipe.name.as_str() {
                windows_release::RECIPE => "compilación para Windows",
                "release" => "compilación Linux",
                delivery::RECIPE => "compilación Windows y Linux",
                "full" => "pruebas",
                _ => r.agent_name(),
            };
            format!("{:.12} · {name} · commit {:.12}", r.id(), r.plan.run.source_sha)
        };
        let Some(id) = given(&req.id) else {
            let followed: Vec<(String, String)> = self.background.running().into_iter()
                .filter(|job| job.kind == AUDIT || job.kind == delivery::AUDIT || job.kind == vm::gcloud::AUDIT)
                .map(|job| (job.target, job.step)).collect();
            let mut lines = vec!["Trabajos recientes del chat · registro de este PC, sin consultar la VM".to_owned()];
            let deliveries = delivery::delivery_status(&db, &project, None)?.into_iter().filter(|d| d.repo_root == root).collect::<Vec<_>>();
            for d in deliveries.iter().filter(|d| !d.phase.is_terminal())
                .chain(deliveries.iter().filter(|d| d.phase.is_terminal()).take(FINISHED))
            {
                let active = !d.phase.is_terminal();
                let note = if active {
                    if followed.iter().any(|(t, _)| *t == d.target_lock()) {
                        " · en curso en registro local (sin consultar la VM; usa action=\"status\" para estado real; id listo para cancelar)"
                    } else {
                        " · sin cierre en registro local (no verificado en la VM: pudo haber terminado o fallado; usa action=\"status\" para estado real; id listo para cancelar)"
                    }
                } else { "" };
                lines.push(format!("- {:.12} · entrega {} -> {} · {}{note}", d.delivery_id, d.branches.join(", "),
                    d.target_branch, d.phase.label_es()));
            }
            let owned_runs = delivery::delivery_owned_run_ids(&db, &project)?;
            let runs = jobs(&db, Some(&project))?;
            let visible = |r: &&Record| !owned_runs.contains(r.id()) && authorized_origin(&db, &root, r.id()).is_ok();
            let active = runs.iter().filter(|r| r.phase != Phase::Ended).filter(visible);
            let finished = runs.iter().filter(|r| {
                r.phase == Phase::Ended
                    && (r.agent().is_some() || matches!(r.plan.run.recipe.name.as_str(), "release" | windows_release::RECIPE))
            }).filter(visible).take(FINISHED);
            for r in active {
                let status_note = if find_followed(&followed, r).is_some() {
                    "en curso según registro local (sin consultar la VM; usa action=\"status\" para estado real; id listo para cancelar)"
                } else {
                    "sin cierre en registro local (no verificado en la VM: pudo haber fallado o terminado; usa action=\"status\" para estado real; id listo para cancelar)"
                };
                lines.push(format!("- {:.12} · {} · {status_note}", r.id(), what(r)));
            }
            for r in finished {
                lines.push(format!("- {}", label(r)));
            }
            lines.push(if lines.len() == 1 { "No hay entregas registradas para esta carpeta." }
                else { "Indica el ID para comprobar qué quedó en este PC." }.into());
            return Ok(lines.join("\n"));
        };
        if let Some(d) = delivery::find_delivery(&db, &project, id)? {
            if d.repo_root != root { return Err(MANUAL_RESULT.into()); }
            return delivery::delivery_files(&db, &project, &d.delivery_id);
        }
        let r = db.lookup(&project, id)?;
        authorized_origin(&db, &root, r.id())?;
        if r.phase != Phase::Ended { return Err("el registro local aún no muestra el trabajo como terminado".into()); }
        let details = if r.agent().is_some() {
            deliver::local_agent(&db, &Checkout::new(self.runner.as_ref(), &root), &r)?
        } else if matches!(r.plan.run.recipe.name.as_str(), "release" | windows_release::RECIPE | delivery::RECIPE) {
            crate::aether::compute::local_files::summary(&db, &project, r.id())?
        } else {
            return Err("esa tarea no entrega programas ni cambios de un agente".into());
        };
        Ok(format!("{} · sin consultar la VM\n{details}", label(&r)))
    }

    fn cloud_result(&self, req: &Request) -> Result<String, String> {
        let mut db = self.cloud_store()?;
        let (root, project) = self.cloud_project_of(&mut db, given(&req.folder))?;
        let id = given(&req.id);
        if let Some(id) = id {
            if id.len() < 6 {
                return Err("el id de un trabajo tiene al menos 6 caracteres; pide el estado de la nube para verlo".into());
            }
            if let Some(d) = delivery::find_delivery(&db, &project, id)? {
                return self.cloud_delivery_result(&mut db, &root, &project, d);
            }
        } else {
            let deliveries: Vec<_> = delivery::delivery_status(&db, &project, None)?
                .into_iter()
                .filter(|d| d.repo_root == root)
                .collect();
            if let Some(active) = deliveries.iter().find(|d| !d.phase.is_terminal()).cloned() {
                return self.cloud_delivery_result(&mut db, &root, &project, active);
            }
            let owned_runs = delivery::delivery_owned_run_ids(&db, &project)?;
            let standalone: Vec<_> = jobs(&db, Some(&project))?.into_iter()
                .filter(|r| !owned_runs.contains(r.id()))
                .collect();
            let has_open_standalone = standalone.iter().any(|r| r.phase != Phase::Ended || !deliver::settled(&db, r));
            if !has_open_standalone {
                let latest_delivery = deliveries.first();
                let latest_run_ms = standalone.first().map(|r| r.changed_ms).unwrap_or(0);
                if let Some(d) = latest_delivery.filter(|d| standalone.is_empty() || d.updated_ms >= latest_run_ms) {
                    return self.cloud_delivery_result(&mut db, &root, &project, d.clone());
                }
            }
        }
        let r = pick(&db, &project, id, |r| r.phase != Phase::Ended || !deliver::settled(&db, r), "")
            .or_else(|why| if id.is_some() { Err(why) } else { pick(&db, &project, None, |_| true, "en este proyecto todavía no se ha enviado ningún trabajo a la nube") })?;
        authorized_origin(&db, &root, r.id())?;
        // Asked for by name, so a follower of the same agent or an open terminal is no reason to wait for its end.
        let link = self.cloud_link();
        let io = Io { events: None, now: &now_ms, request: &*link, wait: &|_| false, say: &|_| {} };
        if let Some(open) = visits::live(&db, &r, &io) {
            if self.waits.unasked() { return Err(UNASKED_REFUSAL.into()); }
            return self.cloud_pickup(&db, &r, &root, open);
        }
        let per_run = run_row(r.id());
        let legacy = row(&r.plan.run.destination);
        if let Some(job) = self.background.running().into_iter().find(|job| job.target == per_run || job.target == legacy) {
            let step = if job.step.is_empty() { String::new() } else { format!(" Ahora: {}.", job.step) };
            return Ok(format!("Todavía no: sigo con {}.{step} {}", what(&r), self.where_it_ends(&job)));
        }
        self.cloud_resume(&db, &r, &root, None, self.origin().taking_up())?;
        Ok(match r.phase {
            Phase::Ended => format!("Voy a traer el resultado de {}. Te aviso aquí.", what(&r)),
            _ => format!("Retomo {}. Te aviso aquí cuando termine.", what(&r)),
        })
    }

    /// Offline local-registry summary of open cloud runs/deliveries not currently tracked in `self.background`,
    /// used by `background_status_overview` so models see unfollowed cloud state without calling SSH.
    pub(in crate::aether) fn cloud_active_summary(&self) -> Vec<String> {
        self.cloud_local_open_entries(true)
    }

    /// Offline local-registry block (<1 ms, zero SSH) listing open local cloud jobs with exact `id` and `folder`
    /// so desktop VM-stop requests can propose `cloud_machine(action="cancel", folder=..., id=...)` in 1 round.
    /// Returns an empty string when no open cloud jobs or deliveries exist in local SQLite.
    #[allow(dead_code)]
    pub(in crate::aether) fn cloud_local_jobs_context(&self) -> String {
        let entries = self.cloud_local_open_entries(false);
        if entries.is_empty() { return String::new(); }
        format!(
            "\n## Cloud jobs in local registry (offline, not verified on VM; ready for cloud_machine action=\"cancel\" with exact folder+id, or action=\"status\" for live VM truth)\n{}\n",
            entries.into_iter().map(|line| format!("- {line}")).collect::<Vec<_>>().join("\n")
        )
    }

    fn cloud_local_open_entries(&self, unfollowed_only: bool) -> Vec<String> {
        let Some(db) = self.cloud_registry() else { return Vec::new() };
        let followed: Vec<(String, String)> = self.background.running().into_iter()
            .filter(|job| job.kind == AUDIT || job.kind == delivery::AUDIT || job.kind == vm::gcloud::AUDIT)
            .map(|job| (job.target, job.step)).collect();
        let Ok(runs) = jobs(&db, None) else { return Vec::new() };
        let mut owned_by_project: std::collections::HashMap<String, std::collections::HashSet<String>> =
            std::collections::HashMap::new();
        let mut seen_projects: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        let mut lines = Vec::new();
        for r in &runs {
            seen_projects.insert(r.plan.run.project.clone());
            if r.phase == Phase::Ended { continue; }
            let owned = owned_by_project
                .entry(r.plan.run.project.clone())
                .or_insert_with(|| delivery::delivery_owned_run_ids(&db, &r.plan.run.project).unwrap_or_default());
            if owned.contains(r.id()) { continue; }
            let is_followed = find_followed(&followed, r).is_some();
            if unfollowed_only && is_followed { continue; }
            let folder = Origin::of(&db, r.id())
                .map(|o| format!(" · folder: {}", crate::aether::projects::display_path(&o.root)))
                .unwrap_or_default();
            let note = if is_followed {
                "en curso en registro local (sin consultar la VM; usa cloud_machine action=\"status\" para estado real)"
            } else {
                "sin cierre en registro local (no verificado en la VM; usa cloud_machine action=\"status\" para estado real)"
            };
            let limit = if r.agent().is_some() {
                format!(" · límite 4 h (hasta las {})", db.clock(r.plan.run.permit.deadline_ms))
            } else {
                format!(" · límite hasta las {}", db.clock(r.plan.run.permit.deadline_ms))
            };
            lines.push(format!("id: {:.12}{folder} · {}{limit} · {note}", r.id(), what(r)));
            if lines.len() >= 8 { return lines; }
        }
        for project in seen_projects {
            let Ok(deliveries) = delivery::delivery_status(&db, &project, None) else { continue };
            for d in deliveries.into_iter().filter(|d| !d.phase.is_terminal()) {
                let is_followed = followed.iter().any(|(t, _)| *t == d.target_lock());
                if unfollowed_only && is_followed { continue; }
                let folder = crate::aether::projects::display_path(&d.repo_root);
                lines.push(format!(
                    "id: {:.12} · folder: {folder} · entrega {} -> {} ({}) · registro local (sin consultar la VM)",
                    d.delivery_id, d.branches.join(", "), d.target_branch, d.phase.label_es()
                ));
                if lines.len() >= 8 { return lines; }
            }
        }
        lines
    }

    /// The changes an agent has now, uncommitted ones included, in a branch of their own: it keeps working and its
    /// terminal stays open. `open` is the visit that is open, if any. Only `result` reaches it; no listener or status does.
    fn cloud_pickup(&self, db: &Store, r: &Record, root: &Path, open: Option<u64>) -> Result<String, String> {
        let (project, id, follow) = (r.plan.run.project.clone(), r.id().to_owned(), target_for_record(db, r));
        let summary = format!("la copia de los cambios actuales de {}", what(r));
        let taken_up = self.origin().taking_up();
        self.cloud_thread_with_kind(AUDIT, &format!("{follow}:copia"), root, &summary, taken_up.clone(), || Ok(None), move |line, ticket| {
            line.run(ticket, |db, repo, io| {
                let origin = authorized_origin(db, repo.root, &id)?;
                let r = db.lookup(&project, &id)?;
                deliver::pickup(db, repo, &r, origin.branch.as_deref(), open, io).map(Some)
            })
        })?;
        // An agent at work keeps its follower: bring it back when nobody follows it any more.
        if r.phase == Phase::Active && self.background.available(&follow, now_ms()).is_ok() {
            let _ = self.cloud_resume(db, r, root, None, taken_up);
        }
        Ok(format!("Voy a traer ahora una copia de los cambios actuales de {}, incluidos los que aún no confirmó, sin interrumpirlo ni cerrar su terminal. Quedará en una rama aparte y te aviso aquí.", what(r)))
    }

    /// Where the end of a `job` that already runs is told: in the chat that asked for it, which may be another one.
    fn where_it_ends(&self, job: &crate::aether::background::Job) -> &'static str {
        if job.chat == self.origin().chat_id() { "Te aviso cuando termine." } else { "El aviso llegará al chat que lo pidió." }
    }

    fn cloud_delivery_result(
        &self,
        db: &mut Store,
        root: &Path,
        project: &str,
        d: delivery::DeliveryStatus,
    ) -> Result<String, String> {
        if d.repo_root != root { return Err(MANUAL_RESULT.into()); }
        let target = d.target_lock();
        if let Some(job) = self.background.running().into_iter().find(|job| job.target == target) {
            let step = if job.step.is_empty() { String::new() } else { format!(" Ahora: {}.", job.step) };
            return Ok(format!(
                "Todavía no: sigo con la entrega {:.8} ({} -> {}).{step} {}",
                d.delivery_id, d.branches.join(", "), d.target_branch, self.where_it_ends(&job)
            ));
        }
        if d.phase.is_terminal() {
            let repo = Checkout::new(self.runner.as_ref(), root);
            let link = self.cloud_link();
            let io = Io { events: None, now: &now_ms, request: &*link, wait: &|_| false, say: &|_| {} };
            let report = delivery::resume_delivery(db, &repo, project, Some(&d.delivery_id), &io)?;
            return Ok(delivery_to_chat_report(report).text);
        }
        self.agent_repository(&root.to_string_lossy())?;
        self.cloud_resume_delivery(&d, project, root)?;
        Ok(format!(
            "Retomo la entrega {:.8} ({} -> {}, {}). Te aviso aquí cuando termine.",
            d.delivery_id, d.branches.join(", "), d.target_branch, d.phase.label_es()
        ))
    }

    fn cloud_resume_delivery(&self, d: &delivery::DeliveryStatus, project: &str, root: &Path) -> Result<(), String> {
        let (project, delivery_id) = (project.to_owned(), d.delivery_id.clone());
        let summary = format!("entrega {:.8} ({} -> {})", d.delivery_id, d.branches.join(", "), d.target_branch);
        self.cloud_thread_with_kind(delivery::AUDIT, &d.target_lock(), root, &summary, self.origin(), || Ok(None), move |line, ticket| {
            line.run(ticket, |db, repo, io| {
                let engine = line.engine.upgrade().ok_or("Aether se está cerrando")?;
                let (checked_root, checked_project) = engine.delivery_project_of(db, repo.root.to_str())?;
                if checked_root != repo.root || checked_project != project { return Err(FOLDER.into()); }
                // A different process may have acquired the lock since the status snapshot.
                match delivery::resume_delivery(db, repo, &project, Some(&delivery_id), io) {
                    Ok(report) => Ok(finish_delivery_report(&line.engine, report)),
                    Err(why) if delivery::store::is_followed(&why) => Ok(None),
                    Err(why) => Err(why),
                }
            })
        })
    }

    /// Continues with a job that was already approved, from wherever it is.
    fn cloud_resume(&self, db: &Store, r: &Record, root: &Path, branch: Option<String>, chat: waits::Origin) -> Result<(), String> {
        let (project, id) = (r.plan.run.project.clone(), r.id().to_owned());
        let target = target_for_record(db, r);
        self.cloud_thread_with_kind(AUDIT, &target, root, &what(r), chat, || Ok(None), move |line, ticket| line.run(ticket, |db, repo, io| {
            let origin = authorized_origin(db, repo.root, &id)?;
            let branch = branch.or(origin.branch);
            attend(db, repo, &project, &id, branch.as_deref(), io, None)
        }))
    }

    fn cloud_auth_status(&self, req: &Request) -> Result<String, String> {
        if req.task.is_some() || req.level.is_some() || req.id.is_some() {
            return Err("en auth_status indica solo opcionalmente machine y agent".into());
        }
        let mut db = if self.read_only_host() {
            self.cloud_registry().ok_or_else(|| {
                format!(
                    "Todavía no hay ninguna máquina virtual vinculada. {} para conectar o preparar una.",
                    super::PREPARE
                )
            })?
        } else {
            self.cloud_store()?
        };
        let link = self.cloud_link();
        let io = Io { events: None, now: &now_ms, request: &*link, wait: &|_| false, say: &|_| {} };
        let reports = auth::check_providers(&mut db, given(&req.machine), given(&req.agent), &io)?;
        Ok(auth::format_status_report(&reports))
    }

    fn cloud_auth_login(&self, req: &Request) -> Result<ToolOutcome, String> {
        if req.task.is_some() || req.level.is_some() || req.id.is_some() {
            return Err("en auth_login indica agent y opcionalmente machine y provider".into());
        }
        let profile = given(&req.agent)
            .ok_or("indica el proveedor en «agent» (codex, claude, antigravity, gentle-shell u opencode)")?;
        let mut db = self.cloud_store()?;
        let link = self.cloud_link();
        let io = Io { events: None, now: &now_ms, request: &*link, wait: &|_| false, say: &|_| {} };
        let plan = auth::prepare_login(&mut db, given(&req.machine), profile, given(&req.provider), &io)?;
        Ok(self.ask_op(
            Op::CloudMachine(Box::new(Ask(Approval::AuthLogin { plan: Box::new(plan) }))),
            Vec::new(),
        ))
    }

    fn cloud_auth_cancel(&self, req: &Request) -> Result<String, String> {
        if req.task.is_some() || req.level.is_some() || req.id.is_some() {
            return Err("en auth_cancel no indiques task, level ni id; opcionalmente indica machine".into());
        }
        if let Some(wanted) = given(&req.machine) {
            if let Some(snap) = self.cloud_auth.get(&self.conversation_key()) {
                if !snap.machine.eq_ignore_ascii_case(wanted) {
                    return Err(format!(
                        "el inicio de sesión activo está en «{}», no en «{}»",
                        snap.machine,
                        clean(wanted, 40)
                    ));
                }
            }
        }
        self.cancel_active_cloud_auth()
    }

    /// Whether this conversation currently has a guided VM login awaiting a verification code,
    /// callback URL, choice, or Enter confirmation.
    pub(crate) fn cloud_auth_awaiting_input(&self) -> bool {
        self.cloud_auth.awaiting_input(&self.conversation_key()).is_some()
    }

    /// Whether the active guided VM login accepts an empty submission (Enter-only prompt).
    pub(crate) fn cloud_auth_allows_empty_secret(&self) -> bool {
        self.cloud_auth
            .awaiting_input(&self.conversation_key())
            .is_some_and(|snap| snap.prompt_kind == Some(AuthPromptKind::Enter))
    }

    /// Cached, zero-SSH auth warning for `profile` shown on the launch picker's VM tab.
    pub(in crate::aether) fn cloud_auth_profile_warning(&self, profile: &str) -> Option<String> {
        let db = self.cloud_registry()?;
        auth::cached_profile_warning(&db, profile)
    }

    /// Zero-leak chat intercept shared by TUI (`try_intercept_cloud_auth`) and `Aether::say`.
    /// Returns `None` when `text` is ordinary chat and must continue normally.
    pub(crate) fn cloud_auth_intercept_chat(&self, text: &str) -> Option<Result<String, String>> {
        let conv = self.conversation_key();
        let snap = self.cloud_auth.get(&conv)?;
        let no_card = self.question_expires().is_none();
        match auth::classify_chat_intercept(text, snap.prompt_kind) {
            InterceptKind::Cancel if no_card => Some(self.cancel_active_cloud_auth()),
            InterceptKind::Code
                if snap.state == AuthSessionState::AwaitingCode
                    && (no_card
                        || !matches!(
                            snap.prompt_kind,
                            Some(AuthPromptKind::Enter | AuthPromptKind::Choice)
                        )) =>
            {
                Some(self.submit_cloud_auth_code(text))
            }
            _ => None,
        }
    }

    /// Zero-leak intercept called by `Aether::say_with_visible_context` BEFORE `turn.try_lock`,
    /// `record_turn`, `memory.db`, or the LLM. Emits only a neutral `AetherEvent::Say`.
    pub(in crate::aether) fn cloud_auth_intercept(&self, text: &str) -> Option<String> {
        let outcome = self.cloud_auth_intercept_chat(text)?;
        let reply = match outcome {
            Ok(msg) => msg,
            Err(why) => format!("No se pudo enviar la entrada al login de la VM: {why}"),
        };
        self.emit(AetherEvent::Say { text: reply.clone(), is_final: true });
        Some(reply)
    }

    /// Delivers a sensitive verification code / callback URL directly to the active VM login PTY
    /// and zeroizes it immediately without storing it in chat history, SQLite, or audit logs.
    pub(in crate::aether) fn submit_cloud_auth_secret(&self, mut secret: AuthSecret) -> Result<String, String> {
        let conv = self.conversation_key();
        let Some(snap) = self.cloud_auth.awaiting_input(&conv) else {
            secret.wipe();
            return Err("no hay ningún inicio de sesión en la VM esperando un código ahora mismo.".into());
        };
        if snap.prompt_kind == Some(AuthPromptKind::Enter) {
            let lower = secret.as_str().trim().to_ascii_lowercase();
            if matches!(lower.as_str(), "" | "enter" | "continuar" | "listo" | "ok" | "si" | "sí") {
                secret.wipe();
                secret = AuthSecret::new(String::new());
            }
        }
        let db = match self.cloud_store() {
            Ok(db) => db,
            Err(err) => {
                secret.wipe();
                return Err(err);
            }
        };
        let link = self.cloud_link();
        let io = Io { events: None, now: &now_ms, request: &*link, wait: &|_| false, say: &|_| {} };
        let next_state = auth::send_input(&db, &snap.machine, &snap.session_id, secret, &io)?;
        self.cloud_auth.update(&conv, &snap.session_id, next_state, None, None);
        Ok("Código enviado a la VM (oculto; no se guardó en el historial ni se envió al modelo). Comprobando…".into())
    }

    /// `crate`-visible entry point for `crate::tui` so it never names `pub(in crate::aether)` auth types.
    pub(crate) fn submit_cloud_auth_code(&self, raw: &str) -> Result<String, String> {
        self.submit_cloud_auth_secret(AuthSecret::from_str_trimmed(raw))
    }

    /// Cancels the active guided VM login session for this conversation (idempotent on the node).
    pub(crate) fn cancel_active_cloud_auth(&self) -> Result<String, String> {
        let conv = self.conversation_key();
        let Some(snap) = self.cloud_auth.get(&conv) else {
            return Err("no hay ningún inicio de sesión en la VM en marcha en este chat.".into());
        };
        let db = self.cloud_store()?;
        let link = self.cloud_link();
        let io = Io { events: None, now: &now_ms, request: &*link, wait: &|_| false, say: &|_| {} };
        let res = auth::cancel_session(&db, &snap.machine, &snap.session_id, &io);
        self.cloud_auth.clear(&conv, Some(&snap.session_id));
        res?;
        let who = agent(snap.profile);
        Ok(format!("Cancelé el inicio de sesión de {who} en «{}».", snap.machine))
    }

    /// The approved start: everything it does comes after its audit row.
    pub(in crate::aether) fn start_cloud_machine(&self, ask: Ask, ran: &mut bool) -> String {
        match ask.clone().0 {
            Approval::Deliver { plan, .. } => return self.start_cloud_delivery(ask, *plan, ran),
            Approval::VmManage { plan, .. } => return self.start_cloud_vm(ask, *plan, ran),
            Approval::RestartVm(cycle) => return self.start_cloud_vm_restart(ask, *cycle, ran),
            Approval::AuthLogin { plan } => return self.start_cloud_auth(ask, *plan, ran),
            Approval::Start { plan, until, repair, .. } => {
                let summary = match &plan.job {
                    Job::Agent { profile, task, .. } => format!("{} en «{}» («{}»)", agent(profile), plan.machine(), clean(task, 70)),
                    Job::Build { level: "release" } => format!("la compilación en «{}»", plan.machine()),
                    Job::Build { level: windows_release::RECIPE } => format!("la compilación para Windows en «{}»", plan.machine()),
                    Job::Build { .. } => format!("las pruebas en «{}»", plan.machine()),
                };
                let limit_note = if plan.cut_short {
                    match &plan.job {
                        Job::Agent { .. } => format!(" Límite de este agente: hasta las {until} (por apagado de la VM; máx. 4 h)."),
                        Job::Build { .. } => format!(" Límite: hasta las {until} (por apagado de la VM)."),
                    }
                } else {
                    match &plan.job {
                        Job::Agent { .. } => format!(" Límite de este agente: 4 h (hasta las {until}, independiente del apagado de la VM)."),
                        Job::Build { .. } => format!(" Límite de compilación: 2 h y media (hasta las {until})."),
                    }
                };
                // Keep the prompt out of the receipt. The worker retains the original chat.
                let name = match &plan.job {
                    Job::Agent { profile, .. } => agent(profile),
                    Job::Build { level: "release" } => "Compilación",
                    Job::Build { level: windows_release::RECIPE } => "Compilación para Windows",
                    Job::Build { .. } => "Pruebas",
                };
                let mut trace = self.activity(TOOL, &format!("{name} · VM {}", plan.machine()));
                trace.at(&format!("VM {}", plan.machine()), "");
                let target = if plan.concurrent { run_row(&plan.run_id) } else { row(plan.machine()) };
                let root = plan.source.root.clone();
                let started = self.cloud_thread_with_kind(AUDIT, &target, &root, &summary, self.origin(),
                    || self.admit_op(&Op::CloudMachine(Box::new(ask)), true).map(Some),
                    move |line, ticket| line.run(ticket, move |db, repo, io| {
                        if repair.is_some() || matches!(plan.job, Job::Build { level: windows_release::RECIPE }) {
                            let engine = line.engine.upgrade().ok_or("Aether se está cerrando")?;
                            let (root, project) = engine.cloud_project_of(db, repo.root.to_str())?;
                            if root != repo.root || project != plan.source.project { return Err(FOLDER.into()); }
                            if let Some(failure) = &repair { failure.recheck(db, repo, &project)?; }
                        }
                        let r = match launch(db, repo, &plan, io) {
                            Ok(r) => r,
                            Err(why) => {
                                trace.left(None, &why, "");
                                trace.finish(crate::aether::activity::Outcome::Unknown, "Sin confirmación de inicio");
                                return Err(why);
                            }
                        };
                        if let Some(engine) = line.engine.upgrade() {
                            // The terminal is optional; an older host or node cannot invalidate the approved job,
                            // but tell the user why it could not open instead of failing silently.
                            if Origin::of(db, r.id()).is_some_and(|o| o.terminal) {
                                if let Err(why) = engine.open_view(db, repo.root, &r, &line.chat) {
                                    Aether::tell(
                                        &line.engine,
                                        Some(&engine.sink), None, &line.chat,
                                        format!(
                                            "Solicitud en la nube: {} @{}. Sin terminal: {why}",
                                            r.agent_name(),
                                            r.plan.run.destination
                                        ), None,
                                    );
                                }
                            }
                        }
                        attend(db, repo, &plan.source.project, r.id(), plan.source.branch.as_deref(), io, Some(trace))
                    }));
                match started {
                    Ok(()) => { *ran = true; format!("Solicitud registrada: {summary}.{limit_note} Te aviso aquí cuando termine; mientras, puedes seguir hablándome.") }
                    Err(why) => format!("No pude hacerlo: {why}"),
                }
            }
            _ => "No pude hacerlo: eso no corre en segundo plano".into(),
        }
    }

    fn start_cloud_delivery(&self, ask: Ask, plan: delivery::DeliveryPlan, ran: &mut bool) -> String {
        let summary = plan.summary();
        let target_lock = plan.target_lock();
        let root = plan.repo_root.clone();
        let started = self.cloud_thread_with_kind(
            delivery::AUDIT,
            &target_lock,
            &root,
            &summary,
            self.origin(),
            || self.admit_op(&Op::CloudMachine(Box::new(ask)), true).map(Some),
            move |line, ticket| line.run(ticket, |db, repo, io| {
                let engine = line.engine.upgrade().ok_or("Aether se está cerrando")?;
                let (checked_root, checked_project) = engine.delivery_project_of(db, repo.root.to_str())?;
                if checked_root != repo.root || checked_project != plan.project {
                    return Err(FOLDER.into());
                }
                let report = delivery::run_delivery(db, repo, &plan, io)?;
                Ok(finish_delivery_report(&line.engine, report))
            }),
        );
        match started {
            Ok(()) => {
                *ran = true;
                format!("Empecé la entrega en la nube: {summary}. Te aviso aquí cuando termine; mientras, puedes seguir hablándome.")
            }
            Err(why) => format!("No pude hacerlo: {why}"),
        }
    }

    fn start_cloud_vm(&self, ask: Ask, plan: vm::gcloud::VmPlan, ran: &mut bool) -> String {
        let summary = plan.summary();
        let target_lock = plan.target_lock();
        let root = plan.repo_root.clone();
        let started = self.cloud_thread_with_kind(
            vm::gcloud::AUDIT,
            &target_lock,
            &root,
            &summary,
            self.origin(),
            || self.admit_op(&Op::CloudMachine(Box::new(ask)), true).map(Some),
            move |line, ticket| {
                line.run(ticket, |db, repo, io| {
                    let runner = vm::gcloud::runner_for(&db.dir);
                    let text = vm::gcloud::execute_vm_plan(db, repo, &plan, io, &*runner)?;
                    Ok(Some(Report::new(true, text)))
                })
            },
        );
        match started {
            Ok(()) => {
                *ran = true;
                format!("Empecé a {summary}. Te aviso aquí cuando termine; mientras, puedes seguir hablándome.")
            }
            Err(why) => format!("No pude hacerlo: {why}"),
        }
    }

    fn start_cloud_vm_restart(&self, ask: Ask, cycle: PowerCycle, ran: &mut bool) -> String {
        if let Err(why) = self.cloud_store().and_then(|mut db| cycle.check(self, &mut db)) {
            return format!("No reinicié la VM: {why}.");
        }
        let PowerCycle { plan, root, next, .. } = cycle;
        let summary = plan.summary();
        let target = plan.lock();
        let started = self.cloud_thread_with_kind(
            vm::gcloud::AUDIT, &target, &root, &summary, self.origin(),
            || self.admit_op(&Op::CloudMachine(Box::new(ask)), true).map(Some),
            move |line, ticket| line.run(ticket, |db, _, io| {
                let runner = vm::gcloud::runner_for(&db.dir);
                let text = vm::gcloud::restart::execute_restart(db, &plan, io, &*runner)?;
                Ok(Some(Report { resume: next, ..Report::new(true, text) }))
            }),
        );
        match started {
            Ok(()) => { *ran = true; format!("Empecé a {summary}. Te avisaré cuando verifique SSH y las cuentas vinculadas.") }
            Err(why) => format!("No pude reiniciar la VM: {why}"),
        }
    }

    fn start_cloud_auth(&self, ask: Ask, plan: AuthStartPlan, ran: &mut bool) -> String {
        let summary = plan.summary();
        let target_lock = plan.target_lock();
        let conv = self.conversation_key();
        let sink = self.sink.clone();
        let who = agent(plan.profile);
        let started = self.cloud_thread_with_kind(
            auth::AUDIT,
            &target_lock,
            Path::new(""),
            &summary,
            self.origin(),
            || self.admit_op(&Op::CloudMachine(Box::new(ask)), true).map(Some),
            move |line, ticket| {
                line.run(ticket, |db, _, io| {
                    let mut poll = match auth::start_session(db, &plan, io) {
                        Ok(poll) => poll,
                        Err(why) => {
                            return Ok(Some(Report {
                                ok: false,
                                text: format!("No pude iniciar la sesión de {who} en «{}»: {why}", plan.machine),
                                landed: None,
                                resume: None,
                                output: None,
                            }));
                        }
                    };
                    if !poll.state.is_terminal() {
                        let Some(engine) = line.engine.upgrade() else { return Ok(None); };
                        engine.cloud_auth.register(
                            conv.clone(),
                            auth::ActiveAuthSnapshot {
                                machine: plan.machine.clone(),
                                profile: plan.profile,
                                session_id: plan.session_id.clone(),
                                state: poll.state,
                                prompt_kind: poll.prompt_kind,
                                prompt: poll.prompt.clone(),
                            },
                        );
                    }

                    let mut last_screen: Option<String> = None;
                    let mut consecutive_errors: u8 = 0;

                    loop {
                        let step_label = match poll.state {
                            AuthSessionState::Starting => "iniciando sesión en la VM",
                            AuthSessionState::AwaitingBrowser => "esperando confirmación en el navegador",
                            AuthSessionState::AwaitingCode => "esperando código o confirmación",
                            AuthSessionState::Completing => "comprobando sesión",
                            _ => "",
                        };
                        if !step_label.is_empty() {
                            ticket.step(step_label);
                        }

                        if poll.state.is_terminal() {
                            if let Some(engine) = line.engine.upgrade() {
                                engine.cloud_auth.clear(&conv, Some(&plan.session_id));
                            }
                            let history = auth::format_poll_guidance(&plan.machine, &poll)
                                .map(|(_, safe)| safe)
                                .unwrap_or_else(|| {
                                    format!("Inicio de sesión de {who} en «{}» finalizado.", plan.machine)
                                });
                            return Ok(Some(Report {
                                ok: poll.state == AuthSessionState::Succeeded,
                                text: history,
                                landed: None,
                                resume: None,
                                output: None,
                            }));
                        }

                        if let Some((screen, _safe_history)) = auth::format_poll_guidance(&plan.machine, &poll) {
                            if last_screen.as_deref() != Some(screen.as_str()) {
                                last_screen = Some(screen.clone());
                                // Ephemeral display only: validated URL query params and user_code
                                // never enter memory.db, conversation history, or audit logs.
                                Aether::emit_background_notice(&line.engine, &sink, conv.as_deref(), screen);
                            }
                        }

                        let after = poll.next;
                        if !(io.wait)(AUTH_POLL) {
                            if let Some(engine) = line.engine.upgrade() {
                                engine.cloud_auth.clear(&conv, Some(&plan.session_id));
                            }
                            return Ok(None);
                        }

                        let still_active = line.engine.upgrade().is_some_and(|engine| {
                            engine
                                .cloud_auth
                                .get(&conv)
                                .is_some_and(|snap| snap.session_id == plan.session_id)
                        });
                        if !still_active {
                            return Ok(None);
                        }

                        match auth::poll_session(db, &plan.machine, &plan.session_id, after, io) {
                            Ok(next_poll) => {
                                consecutive_errors = 0;
                                poll = next_poll;
                                if let Some(engine) = line.engine.upgrade() {
                                    if poll.state.is_terminal() {
                                        engine.cloud_auth.clear(&conv, Some(&plan.session_id));
                                    } else {
                                        engine.cloud_auth.update(
                                            &conv,
                                            &plan.session_id,
                                            poll.state,
                                            poll.prompt_kind,
                                            poll.prompt.clone(),
                                        );
                                    }
                                }
                            }
                            Err(why) => {
                                let still_active = line.engine.upgrade().is_some_and(|engine| {
                                    engine
                                        .cloud_auth
                                        .get(&conv)
                                        .is_some_and(|snap| snap.session_id == plan.session_id)
                                });
                                if !still_active {
                                    return Ok(None);
                                }
                                consecutive_errors = consecutive_errors.saturating_add(1);
                                let fatal = why.contains("ya no está registrada")
                                    || why.contains("inválido")
                                    || why.contains("otra sesión")
                                    || why.contains("rechazó");
                                if fatal || consecutive_errors >= 3 {
                                    if let Some(engine) = line.engine.upgrade() {
                                        engine.cloud_auth.clear(&conv, Some(&plan.session_id));
                                    }
                                    return Ok(Some(Report {
                                        ok: false,
                                        text: format!(
                                            "Se interrumpió el seguimiento del inicio de sesión de {who} en «{}»: {why}",
                                            plan.machine
                                        ),
                                        landed: None,
                                        resume: None,
                                        output: None,
                                    }));
                                }
                            }
                        }
                    }
                })
            },
        );
        match started {
            Ok(()) => {
                *ran = true;
                format!(
                    "Inicié el proceso para {summary}. Te mostraré aquí el enlace o código en cuanto la VM lo genere; mientras, puedes seguir escribiendo."
                )
            }
            Err(why) => format!("No pude hacerlo: {why}"),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn cloud_thread_with_kind(
        &self, kind: &'static str, target: &str, root: &Path, summary: &str, chat: waits::Origin,
        admit: impl FnOnce() -> Result<Option<(Arc<Memory>, String)>, String>,
        work: impl FnOnce(&Line, &Ticket) -> Result<Option<Report>, String> + Send + 'static,
    ) -> Result<(), String> {
        let memory = self.assistant.memory().ok_or("no hay registro de auditoría; no se ejecuta nada sin dejar constancia")?;
        let line = Line {
            engine: self.me.get().cloned().unwrap_or_default(), link: self.cloud_link(), runner: self.runner.clone(), root: root.into(), chat,
            data: memory.live_data_dir().ok_or("no hay una carpeta de datos donde llevar el registro")?,
        };
        let ticket = self.background.start(kind, target, summary, now_ms(), line.chat.chat_id())?;
        let audit = admit()?;
        let failed = audit.clone();
        let (sink, missions) = (self.sink.clone(), self.missions.clone());
        let summary = summary.to_owned();
        let target_key = target.to_owned();
        std::thread::Builder::new().name("aether-cloud-machine".into()).spawn(move || {
            let done = work(&line, &ticket);
            if let Some((memory, id)) = &audit {
                let ok = done.as_ref().is_ok_and(|report| report.as_ref().is_none_or(|report| report.ok));
                let _ = memory.audit_update_status(id, if ok { "ok" } else { "failed" });
            }
            drop(ticket);
            let (ok, text, output, resume) = match done {
                Ok(None) => return,
                Ok(Some(report)) => {
                    if let Some(landed) = report.landed {
                        if let Some(chat) = line.engine.upgrade() { chat.waits.launched(&line.chat, &landed.plan.branch); }
                        settle(&mut missions.lock().unwrap_or_else(std::sync::PoisonError::into_inner), landed);
                    }
                    (report.ok, report.text, report.output, report.resume)
                }
                // Nothing to go on with while the person is still in the terminal: its listener brings the work later.
                Err(why) => (false, format!("No pude seguir con {summary}: {why}"), (why != visits::OPEN).then(String::new), None),
            };
            if resume.is_none() && is_duplicate_cloud_notice(&line.data, line.chat.chat_id(), &target_key, ok, &text) {
                return;
            }
            if let Some(next) = resume {
                Aether::tell(&line.engine, Some(&sink), Some(&memory), &line.chat, text.clone(), None);
                if let Some(chat) = line.engine.upgrade() {
                    chat.waits.push_launch(&line.chat, &text, next);
                }
            } else {
                Aether::arrive(&line.engine, &sink, &memory, &line.chat, text, output.as_deref());
            }
        }).map_err(|_| {
            if let Some((memory, id)) = failed { let _ = memory.audit_update_status(&id, "failed"); }
            "no se pudo abrir el hilo para seguir el trabajo; no se inició nada"
        })?;
        Ok(())
    }
}

fn delivery_to_chat_report(mut report: delivery::DeliveryReport) -> Report {
    if report.ok && (!report.binaries_windows.is_empty() || !report.binaries_linux.is_empty()) {
        report.text.push_str(&format!(
            "\nPara localizar la entrega en este PC: «archivos de la VM {:.12}».",
            report.delivery_id
        ));
    }
    Report::new(report.ok, report.text)
}

fn finish_delivery_report(
    engine: &std::sync::Weak<Aether>,
    report: delivery::DeliveryReport,
) -> Option<Report> {
    if report.phase == delivery::DeliveryPhase::Cancelled {
        return None;
    }
    if !report.phase.is_terminal() && engine.strong_count() == 0 {
        return None;
    }
    Some(delivery_to_chat_report(report))
}

const VALID_ACTIONS_HINT: &str = "status, agent, build, deliver, result, files, cancel, terminal, repair, restart, prepare, auth_status, auth_login o auth_cancel";
const REQUEST_FIELDS: &[&str] = &[
    "action", "folder", "agent", "provider", "model", "effort", "task", "level", "id", "machine",
    "branches", "target", "platforms", "repair_agent", "max_repairs",
    "deliver_binaries", "install_binaries", "integrate_target", "cleanup_worktrees",
    "mode", "windows", "sinceHoursAgo",
];

/// Actionable parameter validation error for `cloud_machine` without leaking values.
fn invalid_cloud_request_reason(args: &Value) -> String {
    let Some(obj) = args.as_object() else {
        return format!("indica un objeto JSON con «action» ({VALID_ACTIONS_HINT}) y solo sus parámetros");
    };
    if let Some(unknown) = obj.keys().find(|k| !REQUEST_FIELDS.contains(&k.as_str())) {
        return format!(
            "parámetro no admitido «{}» en cloud_machine; indica una acción ({VALID_ACTIONS_HINT}) y solo sus parámetros",
            clean(unknown, 40)
        );
    }
    match obj.get("action") {
        None | Some(Value::Null) => format!("falta «action» en cloud_machine; usa una de: {VALID_ACTIONS_HINT}"),
        Some(Value::String(action)) => {
            const ACTIONS: &[&str] = &[
                "status", "agent", "build", "deliver", "result", "cancel", "prepare", "restart",
                "terminal", "repair", "files", "auth_status", "auth_login", "auth_cancel",
            ];
            if !ACTIONS.contains(&action.as_str()) {
                format!("acción no válida «{}» en cloud_machine; usa una de: {VALID_ACTIONS_HINT}", clean(action, 40))
            } else {
                format!("tipo de dato inválido en los parámetros de cloud_machine (action=\"{}\"); revisa el esquema de la herramienta", clean(action, 30))
            }
        }
        Some(_) => format!("«action» debe ser texto ({VALID_ACTIONS_HINT})"),
    }
}

/// Suppresses duplicate identical cloud notices emitted for the same store & chat
/// (60 s for notices carrying a specific job/delivery ID; tight 8 s window for unkeyed notices so rapid
/// racing threads dedup cleanly without swallowing legitimate later retries).
fn is_duplicate_cloud_notice(data_dir: &Path, chat_id: u64, target: &str, ok: bool, text: &str) -> bool {
    const KEYED_WINDOW: Duration = Duration::from_secs(60);
    const UNKEYED_WINDOW: Duration = Duration::from_secs(8);
    const CAP: usize = 64;
    static RECENT: OnceLock<Mutex<VecDeque<(PathBuf, u64, String, String, Instant)>>> = OnceLock::new();
    let has_job_id = text.contains("Trabajo ")
        || text.contains("Identificador del trabajo:")
        || text.contains("archivos de la VM ");
    let window = if has_job_id { KEYED_WINDOW } else { UNKEYED_WINDOW };
    let cross_target = has_job_id || !ok;
    let now = Instant::now();
    let mut guard = RECENT.get_or_init(|| Mutex::new(VecDeque::new())).lock().unwrap_or_else(|e| e.into_inner());
    guard.retain(|(_, _, _, _, at)| now.saturating_duration_since(*at) <= KEYED_WINDOW);
    let duplicate = guard.iter().any(|(dir, cid, prev_target, prev_text, at)| {
        now.saturating_duration_since(*at) <= window
            && dir.as_path() == data_dir
            && *cid == chat_id
            && prev_text == text
            && (cross_target || prev_target == target)
    });
    if duplicate {
        return true;
    }
    guard.push_back((data_dir.to_path_buf(), chat_id, target.to_owned(), text.to_owned(), now));
    while guard.len() > CAP {
        guard.pop_front();
    }
    false
}

/// The work that arrived is one more mission, so /diff, /merge and /discard take it.
fn settle(missions: &mut Vec<Mission>, landed: Landed) {
    let Landed { plan, profile, task } = landed;
    if missions.iter().any(|m| m.request.plan.branch == plan.branch) { return; }
    let id = plan.branch.rsplit('-').next().unwrap_or_default().to_owned();
    missions.push(Mission {
        request: MissionRequest {
            id, plan, program: profile.into(), label: format!("{} en la nube", agent(profile)), reason: "lo pediste para la nube".into(), task,
            note: None, launch: Default::default(), recommended: None, in_words: false, motive: None, shared_images: Vec::new(),
            web_policy: crate::aether::mission_web::Policy::No,
        },
        hosted: String::new(), started_ms: now_ms(), settled: Some("su trabajo llegó de la nube".into()), failed: None, merged: None,
        discarded: false, settled_ms: Some(now_ms()), ready: None,
    });
}
