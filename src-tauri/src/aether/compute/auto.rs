//! Work that someone asks for in the chat, in a Linux machine of theirs: where it can run, the card that shows it and
//! everything after its yes, until the result is in this PC.
//!
//! The typed commands show and confirm each step on its own. Here one yes covers them all, so what the card showed is
//! kept and compared again before anything leaves this PC, and every message still goes through the same functions.
use super::{
    continuity::{self, suspension, Task},
    equipos,
    machines::{self, Machine, Role},
    node, pack, private,
    remote::{self, Action, Capacity, Target, Transport},
    source::Checkout,
    store::{self, History, Outcome, Phase, Record, Store},
    upload::{self, Contents},
};
use crate::assistant::{clean, policy::{launch_danger, Danger}};
use aether_run::agent::{profile_name, validate_effort, validate_model, HANDOFF_CAPABILITY, LaunchMode, MAX_SUMMARY_BYTES, MODE_CAPABILITY, OPTIONS_CAPABILITY, PROFILE_ANTIGRAVITY, PROFILE_CLAUDE, PROFILE_CODEX, PROFILE_GENTLE_SHELL};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{cell::Cell, cmp::Reverse, io::Write, path::{Path, PathBuf}, sync::{Arc, Condvar, Mutex, PoisonError}, time::{Duration, Instant}};

pub(in crate::aether) mod auth;
pub(in crate::aether) mod chat;
pub(in crate::aether) mod delivery;
mod deliver;
mod repair;
pub(super) mod live;
pub(in crate::aether) mod guide;
#[cfg(test)]
mod tests;

/// The agent that takes a task nobody was named for: the first one that is ready.
const PREFERRED: [&str; 4] = [PROFILE_GENTLE_SHELL, PROFILE_CLAUDE, PROFILE_ANTIGRAVITY, PROFILE_CODEX];
/// The machine only knows how to build a project that brings the script of Aether.
const SCRIPT: &str = "scripts/verify.mjs";
const CHANGED: &str = "la máquina, su permiso o el agente ya no son los de la tarjeta; no se inició nada. Pídelo otra vez";
const AGAIN: &str = "ejecuta otra vez el instalador en ella y pega aquí su línea";
const PREPARE: &str = "Pide «prepara la máquina de la nube»";

const MINUTE: u64 = 60_000;
const POLL: Duration = Duration::from_secs(20);
/// Times that a job is looked up in this PC between two questions to its machine.
const STEPS: u32 = 10;
/// How long a machine may answer without recognising a job before the job is closed as lost.
const LOST_MS: u64 = 3 * MINUTE;
/// How long it may not answer at all, and how late a job may be, before nobody waits for it any longer.
const SILENT_MS: u64 = 30 * MINUTE;
pub(super) const LATE_MS: u64 = 15 * MINUTE;

/// What the steps of a job need from outside.
pub(super) struct Io<'a> {
    pub events: Option<&'a crate::store::EventStore>,
    pub now: &'a dyn Fn() -> u64,
    pub request: &'a Transport<'a>,
    /// Waits before the next question; `false` when Aether is closing.
    pub wait: &'a dyn Fn(Duration) -> bool,
    /// Where the job is now, for whoever asks meanwhile.
    pub say: &'a dyn Fn(&str),
}

/// What was asked for, before knowing who can do it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Work {
    /// `handoff` is the whole brief, what the agent receives; `task` is then only its short name.
    Agent {
        profile: Option<&'static str>,
        task: String,
        handoff: Option<String>,
        model: Option<String>,
        effort: Option<String>,
        mode: Option<LaunchMode>,
    },
    Build { level: &'static str },
}

impl Work {
    pub fn agent(name: Option<&str>, task: &str) -> Result<Self, String> {
        let profile = name.map(str::trim).filter(|name| !name.is_empty()).map(|name| {
            continuity::agent_id(&name.to_lowercase().replace([' ', '_'], "-"))
                .ok_or("en la nube trabajan codex, claude, antigravity, opencode y gentle-shell; elige uno de ellos")
        }).transpose()?;
        // The machine takes the task in one line.
        let task = task.split_whitespace().collect::<Vec<_>>().join(" ");
        if task.is_empty() { return Err("falta la tarea: di qué tiene que hacer el agente".into()); }
        if task.len() > MAX_SUMMARY_BYTES {
            return Err(format!("la tarea ocupa {} bytes y caben {MAX_SUMMARY_BYTES}; escríbela más corta", task.len()));
        }
        if let Danger::Deny(why) = launch_danger(&task) { return Err(format!("esa tarea no se envía: {why}")); }
        Ok(Self::Agent { profile, task, handoff: None, model: None, effort: None, mode: None })
    }

    /// The same task with its whole brief, already written for a machine that cannot open a path of this PC.
    pub fn with_handoff(self, brief: String) -> Result<Self, String> {
        let Self::Agent { profile, task, model, effort, mode, .. } = self else { return Err("solo un agente recibe un handoff".into()) };
        if let Danger::Deny(why) = launch_danger(&brief) { return Err(format!("ese handoff no se envía: {why}")); }
        Ok(Self::Agent { profile, task, handoff: Some(brief), model, effort, mode })
    }

    /// Applies the launch options chosen for this run.
    pub fn with_launch(self, model: Option<String>, effort: Option<String>, mode: Option<LaunchMode>) -> Result<Self, String> {
        let Self::Agent { profile, task, handoff, .. } = self else {
            return Err("solo un agente admite elegir modelo o esfuerzo".into());
        };
        let model = model.map(|m| m.trim().to_owned()).filter(|m| !m.is_empty());
        let effort = effort.map(|e| e.trim().to_ascii_lowercase()).filter(|e| !e.is_empty());
        let check_profile = profile.unwrap_or(PROFILE_CODEX);
        if let Some(m) = &model {
            validate_model(check_profile, m).map_err(|_| "el modelo elegido no es válido para este agente en la máquina virtual")?;
        }
        if let Some(e) = &effort {
            validate_effort(check_profile, e).map_err(|_| "el esfuerzo elegido no es válido para este agente en la máquina virtual")?;
        }
        if let Some(mode) = mode {
            mode.validate(check_profile).map_err(|_| "el modo elegido no corresponde a este agente")?;
        }
        Ok(Self::Agent { profile, task, handoff, model, effort, mode })
    }

    fn role(&self) -> Role {
        match self { Self::Agent { .. } => Role::Agent, Self::Build { .. } => Role::Build }
    }
}

/// The same with somebody to do it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Job {
    Agent {
        profile: &'static str,
        task: String,
        handoff: Option<String>,
        model: Option<String>,
        effort: Option<String>,
        mode: Option<LaunchMode>,
    },
    Build { level: &'static str },
}

impl Job {
    fn role(&self) -> Role {
        match self { Self::Agent { .. } => Role::Agent, Self::Build { .. } => Role::Build }
    }

    /// Normalizes per-run model/effort against the remote node's capabilities and default policy model.
    fn resolve_for_node(&mut self, name: &str, caps: &[String], agents: &machines::Agents) -> Result<(), String> {
        if let Self::Agent { profile, model, effort, .. } = self {
            if let Some(m) = model.as_deref() {
                validate_model(profile, m).map_err(|_| "el modelo elegido no es válido para este agente en la máquina virtual")?;
            }
            if let Some(e) = effort.as_deref() {
                validate_effort(profile, e).map_err(|_| "el esfuerzo elegido no es válido para este agente en la máquina virtual")?;
            }
            let supports_options = caps.iter().any(|cap| cap == OPTIONS_CAPABILITY);
            if !supports_options {
                let default_model = agents.get(*profile).map(|a| a.model.as_str());
                if effort.is_none() && model.as_deref().is_some_and(|m| Some(m) == default_model) {
                    *model = None;
                }
            }
        }
        self.check_caps(name, caps)
    }

    /// What the program of the machine has to know, besides the job itself.
    fn check_caps(&self, name: &str, caps: &[String]) -> Result<(), String> {
        if matches!(self, Self::Build { level: aether_run::windows_release::RECIPE })
            && !caps.iter().any(|cap| cap == aether_run::windows_release::CAPABILITY) {
            return Err(format!("«{name}» no anuncia compilación para Windows x64. {PREPARE} y {AGAIN}"));
        }
        if matches!(self, Self::Build { level: delivery::RECIPE })
            && !caps.iter().any(|cap| cap == delivery::CAPABILITY) {
            return Err(format!("«{name}» no anuncia entrega dual Linux + Windows x64. {PREPARE} y {AGAIN}"));
        }
        let needs = match self { Self::Agent { .. } => ["sources", "agent_answer"], Self::Build { .. } => ["sources", "log"] };
        if !needs.iter().all(|need| caps.iter().any(|cap| cap == need)) {
            return Err(format!("«{name}» tiene un programa de Aether anterior a este. {PREPARE} y {AGAIN}"));
        }
        // An older one would refuse the message, and its short name alone is not the task.
        if matches!(self, Self::Agent { handoff: Some(_), .. }) && !caps.iter().any(|cap| cap == HANDOFF_CAPABILITY) {
            return Err(format!("el programa de Aether de «{name}» es anterior a este y todavía no recibe handoffs; no se envió nada. {PREPARE} y {AGAIN}"));
        }
        if let Self::Agent { mode: Some(mode), .. } = self {
            if !caps.iter().any(|cap| cap == MODE_CAPABILITY) {
                return Err(format!("«{name}» no admite el modo /{} por encargo. No se envió nada. {PREPARE} y {AGAIN}", mode.as_str()));
            }
        }
        if matches!(self, Self::Agent { model: Some(_), .. } | Self::Agent { effort: Some(_), .. })
            && !caps.iter().any(|cap| cap == OPTIONS_CAPABILITY) {
            return Err(format!("el programa de Aether de «{name}» es anterior a este y todavía no admite elegir modelo o esfuerzo por encargo; no se envió nada. {PREPARE} y {AGAIN}"));
        }
        Ok(())
    }
}

/// The commit a request talks about: the one the folder has now, without what is not committed.
#[derive(Clone, Debug)]
pub(super) struct Source {
    pub project: String,
    pub root: PathBuf,
    /// The branch of the folder when it was asked, where the result would be merged.
    pub branch: Option<String>,
    pub commit: String,
    pub subject: String,
    pub dirty: bool,
}

/// The code a machine does not have yet.
#[derive(Clone, Debug)]
pub(super) struct Shipment { pub base: Option<String>, pub contents: Contents }

/// Everything the card shows. The yes approves exactly this.
#[derive(Clone, Debug)]
pub(super) struct Plan {
    /// Pre-allocated run ID so concurrent launches hold distinct per-run background tickets.
    pub run_id: String,
    pub source: Source,
    pub job: Job,
    pub target: Target,
    pub ends_ms: u64,
    /// The machine stops by itself before the usual limit of a job.
    pub cut_short: bool,
    pub send: Option<Shipment>,
    /// The machine has another version of the program of Aether.
    pub outdated: bool,
    /// True when the node advertises `agent_concurrency` (for agents) or `build_queue` (for builds).
    pub concurrent: bool,
    /// Locally observed open build count on the destination when `build_queue` is advertised.
    pub build_queue_active: Option<usize>,
}

impl Plan {
    pub fn danger(&self) -> Vec<String> {
        let Job::Agent { task, handoff, .. } = &self.job else { return Vec::new() };
        let mut reasons = Vec::new();
        for text in std::iter::once(task).chain(handoff) {
            if let Danger::Max(found) = launch_danger(text) {
                for reason in found { if !reasons.contains(&reason) { reasons.push(reason); } }
            }
        }
        reasons
    }

    /// The whole brief that leaves this PC, when the job has one.
    pub fn handoff(&self) -> Option<&str> {
        match &self.job { Job::Agent { handoff, .. } => handoff.as_deref(), Job::Build { .. } => None }
    }

    pub fn machine(&self) -> &str { &self.target.machine }

    /// The hash of a message, the time of a restart and the version of an agent that updated itself are not part of
    /// what someone approved. Everything else is.
    fn approves(&self, mut now: Target, deadline_ms: u64) -> bool {
        // A duration can start later. A shutdown time shown on the card is an absolute ceiling.
        if self.cut_short && deadline_ms > self.ends_ms { return false; }
        now.wire_sha.clone_from(&self.target.wire_sha);
        now.machine_revision = self.target.machine_revision;
        now.stops_ms = self.target.stops_ms;
        if let (Some(shown), Some(now)) = (&self.target.profile, &mut now.profile) {
            now.codex_version.clone_from(&shown.codex_version);
        }
        self.target == now
    }
}

/// The jobs that were sent to a machine, the newest first. Builds in GitHub share their history, but are not followed here.
fn jobs(db: &Store, project: Option<&str>) -> Result<Vec<Record>, String> {
    let mut found = db.history(project, History::Agent)?;
    found.extend(db.history(project, History::Build)?.into_iter().filter(|r| r.plan.run.destination != super::github::DESTINATION));
    // A proposal without an account was never sent.
    found.retain(|r| r.phase != Phase::Proposed && r.account.is_some());
    found.sort_by_key(|r| Reverse(r.created_ms));
    Ok(found)
}

/// Those that no machine has closed.
fn open(db: &Store, project: &str) -> Result<Vec<Record>, String> {
    Ok(jobs(db, Some(project))?.into_iter().filter(|r| r.phase != Phase::Ended).collect())
}

/// Where a job of the chat was asked, for whoever continues it once Aether is opened again. Its card already said that
/// the result would be brought.
#[derive(Debug, Serialize, Deserialize)]
struct Origin {
    root: PathBuf,
    branch: Option<String>,
    #[serde(default)]
    steps: bool,
    #[serde(default)]
    terminal: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    handoff_sha: Option<String>,
}

impl Origin {
    fn path(db: &Store, id: &str) -> PathBuf { db.dir.join("chat").join(format!("{id}.json")) }

    fn handoff_path(db: &Store, id: &str) -> PathBuf { Self::path(db, id).with_extension("md") }

    fn save(db: &Store, record: &Record, source: &Source, steps: bool, terminal: bool) -> Result<(), String> {
        let id = record.id();
        store::private_dir(&db.dir.join("chat"))?;
        // Publish before agent_start, never on a proposal or warm survey. A VM run has
        // its own identity, not a local six-character mission or a worktree.
        let handoff_sha = if record.agent().is_some() {
            let text = continuity::handoff(record, &source.root, source.branch.clone())?;
            private::publish(&Self::handoff_path(db, id), |file| file.write_all(text.as_bytes())
                .map_err(|_| "no se pudo guardar el handoff del agente en la nube".to_owned()))?;
            Some(aether_run::sha256(text.as_bytes()))
        } else { None };
        let text = json!(Self { root: source.root.clone(), branch: source.branch.clone(), steps, terminal, handoff_sha }).to_string();
        private::publish(&Self::path(db, id), |file| file.write_all(text.as_bytes()).map_err(|_| "no se pudo guardar el encargo".into()))
    }

    fn of(db: &Store, id: &str) -> Option<Self> {
        serde_json::from_slice(&private::read(&Self::path(db, id), 64 * 1024).ok()?).ok()
    }
}

/// Read-only VM pre-survey started once the user explicitly chooses "Máquina virtual" in the launch picker.
/// Reused by `prepare_with_warm` only while fresh and matching `(project, commit, machine_id, machine_revision)`.
/// It never uploads or starts anything, and `launch()` still re-verifies the machine before starting.
pub(in crate::aether) struct WarmSurvey {
    pub(in crate::aether) id: String,
    state: Mutex<WarmState>,
    done: Condvar,
}

enum WarmState {
    Running,
    Ready(Option<WarmedMachine>),
}

#[derive(Clone)]
struct WarmedMachine {
    project: String,
    commit: String,
    machine_id: String,
    machine_revision: u64,
    checked: equipos::Checked,
    send: Option<Shipment>,
    at: Instant,
}

const WARM_TTL: Duration = Duration::from_secs(60);
const WARM_WAIT: Duration = Duration::from_secs(35);

impl WarmSurvey {
    pub(super) fn start(id: String) -> Arc<Self> {
        Arc::new(Self { id, state: Mutex::new(WarmState::Running), done: Condvar::new() })
    }

    pub(super) fn finish(&self, value: Option<WarmedMachine>) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        *state = WarmState::Ready(value);
        self.done.notify_all();
    }

    fn wait_for(&self, project: &str, commit: &str, machine_id: &str) -> Option<WarmedMachine> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let deadline = Instant::now() + WARM_WAIT;
        while matches!(*state, WarmState::Running) {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() { return None; }
            let (next, _) = self.done.wait_timeout(state, left).unwrap_or_else(PoisonError::into_inner);
            state = next;
        }
        let WarmState::Ready(Some(warmed)) = &*state else { return None };
        if warmed.at.elapsed() > WARM_TTL
            || warmed.project != project
            || warmed.commit != commit
            || warmed.machine_id != machine_id
        {
            return None;
        }
        Some(warmed.clone())
    }
}

/// Runs one read-only survey (`hello`, `probe`, `sources`, local git pack check) for the top candidate machine of
/// `(project, preferred_agent)` and publishes the observation into `slot`.
pub(super) fn warm_survey(
    db: &mut Store,
    repo: &Checkout<'_>,
    project: &str,
    preferred_agent: Option<&str>,
    io: &Io<'_>,
    slot: &WarmSurvey,
) {
    let warmed = (|| -> Option<WarmedMachine> {
        db.writable().ok()?;
        machines::initialize(&db.conn).ok()?;
        let preferred_work = Work::Agent {
            profile: preferred_agent.and_then(|name| continuity::agent_id(&name.to_lowercase().replace([' ', '_'], "-"))),
            task: String::new(), handoff: None, model: None, effort: None, mode: None,
        };
        let mut candidates = choices(db, project, &preferred_work, None).ok()?;
        if candidates.is_empty() && matches!(preferred_work, Work::Agent { profile: Some(_), .. }) {
            let fallback = Work::Agent { profile: None, task: String::new(), handoff: None, model: None, effort: None, mode: None };
            candidates = choices(db, project, &fallback, None).ok()?;
        }
        if open(db, project).ok()?.into_iter().any(|r| r.agent().is_some()) {
            let can_parallel = candidates.iter().any(|(m, _)| {
                machines::has_cap(&db.conn, &m.id, aether_run::agent::CONCURRENCY_CAPABILITY).unwrap_or(false)
            });
            if !can_parallel { return None; }
        }
        let (commit, dirty) = repo.head().ok()?;
        let source = Source {
            project: project.into(), root: repo.root.into(), branch: repo.branch(), dirty,
            subject: clean(&repo.subject(&commit), 72), commit,
        };
        let (machine, _) = candidates.into_iter().next()?;
        let checked = check_available(db, &machine, &source.project, io).ok()?;
        let commits = repo.ancestors(&source.commit);
        let send = missing_with_commits(db, repo, &source, &checked.machine, &commits, io).ok()?;
        Some(WarmedMachine {
            project: source.project,
            commit: source.commit,
            machine_id: machine.id,
            machine_revision: checked.machine.revision,
            checked,
            send,
            at: Instant::now(),
        })
    })();
    slot.finish(warmed);
}

/// Chooses who can do it, asks that machine how it is and finds out what code it lacks. It starts nothing.
pub(super) fn prepare(
    db: &mut Store, repo: &Checkout<'_>, project: &str, work: &Work, wanted: Option<&str>, io: &Io<'_>,
) -> Result<Plan, String> {
    prepare_with_warm(db, repo, project, work, wanted, io, None)
}

pub(super) fn prepare_with_warm(
    db: &mut Store, repo: &Checkout<'_>, project: &str, work: &Work, wanted: Option<&str>, io: &Io<'_>, warm: Option<&WarmSurvey>,
) -> Result<Plan, String> {
    match prepare_for_chat(db, repo, project, work, wanted, io, warm)? {
        Prepared::Ready(plan) => Ok(plan),
        Prepared::Short(shortage, _) => Err(shortage.to_string()),
    }
}

/// Only exhaustion of a freshly probed boot lease has a power recovery path. Other
/// failures (including a permission denial) must never be interpreted as one.
enum Prepared {
    Ready(Plan),
    Short(remote::DeadlineShortage, Source),
}

fn prepare_for_chat(
    db: &mut Store, repo: &Checkout<'_>, project: &str, work: &Work, wanted: Option<&str>, io: &Io<'_>, warm: Option<&WarmSurvey>,
) -> Result<Prepared, String> {
    db.writable()?;
    machines::initialize(&db.conn)?;
    if work.role() == Role::Agent {
        if let Some(busy) = open(db, project)?.into_iter().find(|r| r.agent().is_some()) {
            let can_parallel = choices(db, project, work, wanted)?.iter().any(|(m, _)| {
                machines::has_cap(&db.conn, &m.id, aether_run::agent::CONCURRENCY_CAPABILITY)
                    .unwrap_or(false)
            });
            if !can_parallel {
                return Err(format!("{} ya trabaja en la nube en este proyecto (encargo {:.8}); hay que esperar a que termine, pedir su resultado o cancelarlo",
                    busy.agent_name(), busy.id()));
            }
        }
    }
    let (commit, dirty) = repo.head()?;
    if dirty && matches!(work, Work::Build { level: aether_run::windows_release::RECIPE }) {
        return Err("Hay cambios sin guardar en Git. Para traer los ejecutables de la última versión, haz commit de los cambios que quieras incluir y deja la carpeta limpia.".into());
    }
    if work.role() == Role::Build && !repo.holds(&commit, SCRIPT) {
        return Err(format!("la nube solo sabe compilar proyectos que traen {SCRIPT}, como Aether, y este no lo tiene"));
    }
    let source = Source {
        project: project.into(), root: repo.root.into(), branch: repo.branch(), dirty,
        subject: clean(&repo.subject(&commit), 72), commit,
    };
    let mut refused = None;
    let mut deadline_shortage = None;
    let mut silent: Vec<(String, u16)> = Vec::new();
    let mut ancestors: Option<Vec<String>> = None;
    for (machine, job) in choices(db, project, work, wanted)? {
        // Every account of a VM that is off would take its own ten seconds.
        let place = (machine.host.clone(), machine.port);
        if silent.contains(&place) { continue; }
        match survey_with_warm(db, repo, &source, job, &machine, io, warm, &mut ancestors) {
            Ok(ready @ Prepared::Ready(_)) => return Ok(ready),
            Ok(short @ Prepared::Short(..)) => { deadline_shortage.get_or_insert(short); }
            Err(why) => {
                if unreachable(&why) { silent.push(place); }
                refused.get_or_insert_with(|| explain(&machine.id, why));
            }
        }
    }
    if let Some(short) = deadline_shortage { return Ok(short); }
    Err(match refused { Some(why) => why, None => nobody(db, project, work, wanted)? })
}

/// The accounts that can do it in this project, the best first.
fn choices(db: &Store, project: &str, work: &Work, wanted: Option<&str>) -> Result<Vec<(Machine, Job)>, String> {
    let mut found = Vec::new();
    for machine in allowed(db, project, work.role(), wanted)? {
        if machine.state != "active" { continue; }
        match work {
            Work::Build { level } => found.push((0, machine, Job::Build { level })),
            Work::Agent { profile, task, handoff, model, effort, mode } => {
                let ready = machines::agents(&db.conn, &machine.id)?;
                // An explicit choice may name a supported agent outside the automatic order.
                let preferred = profile.as_ref().map(std::slice::from_ref).unwrap_or(&PREFERRED);
                for (rank, id) in preferred.iter().copied().enumerate() {
                    if ready.contains_key(id) {
                        found.push((rank, machine.clone(), Job::Agent {
                            profile: id, task: task.clone(), handoff: handoff.clone(), model: model.clone(), effort: effort.clone(), mode: *mode,
                        }));
                    }
                }
            }
        }
    }
    let mut load: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    Store::visit_occupied(&db.conn, |r| {
        if work.role() == Role::Build || r.plan.run.recipe.name != "source-pack" {
            *load.entry(r.plan.run.destination.clone()).or_default() += 1;
        }
        Ok(())
    })?;
    found.sort_by_key(|(rank, machine, _)| (*rank, load.get(&machine.id).copied().unwrap_or(0), Reverse(machine.seen_ms)));
    Ok(found.into_iter().map(|(_, machine, job)| (machine, job)).collect())
}

/// The accounts with this function and a permission for the project, whatever their state.
fn allowed(db: &Store, project: &str, role: Role, wanted: Option<&str>) -> Result<Vec<Machine>, String> {
    let mut found = Vec::new();
    for machine in registered(db, wanted)? {
        let grant = machines::get_grant(&db.conn, &machine.id, project)?;
        let granted = match role { Role::Build => grant.build, Role::Agent => grant.agent };
        if granted && machines::role(&db.conn, &machine.id)? == Some(role) { found.push(machine); }
    }
    Ok(found)
}

/// Whether local metadata contains an active, authenticated build account for this project (or any project).
/// This is only chat-intent discovery; `prepare_for_chat` still performs every fresh project, capacity and capability check.
fn has_build_builder(db: &Store, project: Option<&str>) -> Result<bool, String> {
    for machine in registered(db, None)? {
        if machine.state != "active" || machines::role(&db.conn, &machine.id)? != Some(Role::Build) { continue; }
        let granted = if let Some(project) = project {
            machines::get_grant(&db.conn, &machine.id, project)?.build
        } else {
            machines::grants(&db.conn, &machine.id)?.iter().any(|(_, grant)| grant.build)
        };
        if granted { return Ok(true); }
    }
    Ok(false)
}

/// Every account of a VM starts with the name of the VM.
fn registered(db: &Store, wanted: Option<&str>) -> Result<Vec<Machine>, String> {
    let named = |id: &str| wanted.is_none_or(|name| id.strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.starts_with('-')));
    Ok(machines::list(&db.conn)?.into_iter().filter(|m| m.state != "removed" && named(&m.id)).collect())
}

/// Why nobody can do it, with what to do about it.
fn nobody(db: &Store, project: &str, work: &Work, wanted: Option<&str>) -> Result<String, String> {
    let all = registered(db, wanted)?;
    if all.is_empty() {
        return Ok(match wanted {
            Some(name) => format!("no hay ninguna máquina que se llame «{}»", clean(name, 40)),
            None => format!("todavía no hay ninguna máquina preparada. {PREPARE} y te doy un archivo que la deja lista"),
        });
    }
    let here = allowed(db, project, work.role(), wanted)?;
    if let Some(machine) = here.iter().find(|m| m.state == "blocked") {
        return Ok(format!("en la dirección de «{}» contestó otro servidor y quedó bloqueada. Si la VM cambió de dirección, {AGAIN}", machine.id));
    }
    if let Some(machine) = here.iter().find(|m| m.state == "paused") {
        return Ok(format!("«{0}» está en pausa; se reanuda con /equipos reanudar {0}", machine.id));
    }
    if here.is_empty() {
        let mut same_role = false;
        for machine in &all { same_role |= machines::role(&db.conn, &machine.id)? == Some(work.role()); }
        return Ok(match work {
            Work::Build { .. } if !same_role =>
                "ninguna máquina tiene lista la compilación. El instalador la prepara si la VM tiene 16 GB de memoria".into(),
            _ => format!("tus máquinas todavía no conocen este proyecto. {PREPARE} desde él: el instalador lo añade y conserva lo que ya había"),
        });
    }
    let Work::Agent { profile, .. } = work else { return Ok(CHANGED.into()) };
    let mut ready: Vec<&str> = Vec::new();
    for machine in &here { ready.extend(machines::agents(&db.conn, &machine.id)?.keys().filter_map(|id| profile_name(id))); }
    ready.sort_unstable();
    ready.dedup();
    let ready = if ready.is_empty() { "no hay ninguno listo".into() } else { format!("están listos: {}", ready.join(", ")) };
    let wanted = profile.and_then(profile_name).unwrap_or("Ningún agente");
    Ok(format!("{wanted} no está listo en tus máquinas; {ready}. Para añadirlo, ejecuta otra vez el instalador en la VM e inicia sesión con él"))
}

fn survey_with_warm(
    db: &mut Store,
    repo: &Checkout<'_>,
    source: &Source,
    mut job: Job,
    machine: &Machine,
    io: &Io<'_>,
    warm: Option<&WarmSurvey>,
    ancestors: &mut Option<Vec<String>>,
) -> Result<Prepared, String> {
    let name = &machine.id;
    let needed = match job.role() {
        Role::Agent => remote::AGENT_MIN_USEFUL_MINS,
        Role::Build => remote::BUILD_MIN_USEFUL_MINS,
    };
    let reused = warm
        .and_then(|w| w.wait_for(&source.project, &source.commit, name))
        .filter(|w| machines::get(&db.conn, name).ok().flatten().is_some_and(|m| m.revision == w.machine_revision));
    // Never use a cached shortage to propose a power action. Take the full, fresh survey path.
    let reused = if reused.is_some() && remote::shortage(&db.conn, name, (io.now)(), needed)?.is_some() { None } else { reused };
    let (checked, precomputed_send) = if let Some(warmed) = reused {
        let _guard = upload::before_probe(db, name, (io.now)())?;
        let supports_concurrency = match job.role() {
            Role::Agent => warmed.checked.caps.iter().any(|c| c == aether_run::agent::CONCURRENCY_CAPABILITY),
            Role::Build => warmed.checked.caps.iter().any(|c| c == aether_run::BUILD_QUEUE_CAPABILITY),
        };
        if !supports_concurrency {
            if let Some(taken) = occupied(db, name)? { return Err(busy(name, &source.project, taken)); }
        }
        (warmed.checked, Some(warmed.send))
    } else {
        (check_available(db, machine, &source.project, io)?, None)
    };
    job.resolve_for_node(name, &checked.caps, &checked.agents)?;
    if job.role() == Role::Agent && !checked.caps.iter().any(|c| c == aether_run::agent::CONCURRENCY_CAPABILITY) {
        if let Some(busy) = open(db, &source.project)?.into_iter().find(|r| r.agent().is_some()) {
            return Err(format!("{} ya trabaja en la nube en este proyecto (encargo {:.8}); hay que esperar a que termine, pedir su resultado o cancelarlo",
                busy.agent_name(), busy.id()));
        }
    }
    let now = (io.now)();
    if let Some(shortage) = remote::shortage(&db.conn, name, now, needed)? {
        return Ok(Prepared::Short(shortage, source.clone()));
    }
    let (target, ends_ms, cut_short) = bind(db, source, &job, name, now)?;
    match target.capacity(&db.conn, &source.project)? {
        Capacity::Clear => {}
        Capacity::SameProject(id) => return Err(busy(name, &source.project, (id, source.project.clone()))),
        Capacity::OtherProject => return Err(busy(name, &source.project, Default::default())),
    }
    let concurrent = match &job {
        Job::Agent { .. } => checked.caps.iter().any(|c| c == aether_run::agent::CONCURRENCY_CAPABILITY),
        Job::Build { .. } => checked.caps.iter().any(|c| c == aether_run::BUILD_QUEUE_CAPABILITY),
    };
    let build_queue_active = if concurrent && matches!(job, Job::Build { .. }) {
        Some(target.active_count(&db.conn)?)
    } else {
        None
    };
    let send = match precomputed_send {
        Some(send) => send,
        None => {
            let commits = ancestors.get_or_insert_with(|| repo.ancestors(&source.commit));
            missing_with_commits(db, repo, source, &checked.machine, commits, io)?
        }
    };
    Ok(Prepared::Ready(Plan {
        run_id: uuid::Uuid::new_v4().simple().to_string(),
        source: source.clone(),
        job,
        target,
        ends_ms,
        cut_short,
        send,
        outdated: checked.outdated,
        concurrent,
        build_queue_active,
    }))
}

/// A probe changes the account revision pinned by an upload, even if nothing is sent.
fn check_available(db: &mut Store, machine: &Machine, project: &str, io: &Io<'_>) -> Result<equipos::Checked, String> {
    let name = &machine.id;
    let _guard = upload::before_probe(db, name, (io.now)())?;
    let role = machines::role(&db.conn, name)?;
    let supports_concurrency = match role {
        Some(Role::Agent) => machines::has_cap(&db.conn, name, aether_run::agent::CONCURRENCY_CAPABILITY).unwrap_or(false),
        Some(Role::Build) => machines::has_cap(&db.conn, name, aether_run::BUILD_QUEUE_CAPABILITY).unwrap_or(false),
        None => false,
    };
    if !supports_concurrency {
        if let Some(taken) = occupied(db, name)? { return Err(busy(name, project, taken)); }
    }
    equipos::check(db, machine, (io.now)(), io.request)
}

/// The open run that holds an account, and its project.
fn occupied(db: &Store, machine: &str) -> Result<Option<(String, String)>, String> {
    let mut found = None;
    Store::visit_occupied(&db.conn, |r| {
        if r.plan.run.destination == machine { found = Some((r.id().to_owned(), r.plan.run.project.clone())); }
        Ok(())
    })?;
    Ok(found)
}

fn busy(machine: &str, project: &str, (id, owner): (String, String)) -> String {
    if owner == project { format!("«{machine}» está ocupada con otro trabajo de este proyecto ({id:.8})") }
    else { format!("«{machine}» está ocupada con un trabajo de otro proyecto") }
}

/// What a job would use now, when it has to be over, and whether that is before the usual.
fn bind(db: &Store, source: &Source, job: &Job, machine: &str, now: u64) -> Result<(Target, u64, bool), String> {
    let (run, wire) = match job {
        Job::Agent { profile, task, handoff, model, effort, mode } => {
            let task = Task { machine, profile, commit: &source.commit, summary: task, handoff: handoff.as_deref(), repair: false, model: model.as_deref(), effort: effort.as_deref(), mode: *mode };
            let spec = continuity::spec(db, &source.project, &task, now)?;
            let wire = remote::encode(&spec)?;
            (spec.run, wire)
        }
        Job::Build { level } => {
            let run = node::plan(&db.conn, &source.project, &source.commit, level, machine, now)?;
            let wire = remote::encode(&run)?;
            (run, wire)
        }
    };
    let ends_ms = run.permit.deadline_ms;
    let queue_ms = if matches!(job, Job::Build { .. }) {
        node::queue_wait_ms(&db.conn, machine)
    } else {
        0
    };
    let usual = now
        .saturating_add(remote::EXPIRY)
        .saturating_add(run.permit.limits.time_secs * 1000)
        .saturating_add(queue_ms);
    Ok((Target::bind(&db.conn, &run, job.role(), &wire)?, ends_ms, ends_ms < usual))
}

/// The code the machine lacks, or `None` when it already has the commit.
fn missing_with_commits(db: &Store, repo: &Checkout<'_>, source: &Source, machine: &Machine, commits: &[String], io: &Io<'_>) -> Result<Option<Shipment>, String> {
    const RID: u64 = 3; // After the two questions of the check.
    if commits.first() != Some(&source.commit) { return Err("no pude leer el historial de Git del proyecto".into()); }
    let reply = (io.request)(&db.dir, machine, &json!({
        "op":"sources", "v":1, "rid":RID, "project":source.project, "commits":commits,
    }))?;
    let result = &reply["result"];
    if reply["rid"] != RID || reply["ok"] != true || result["project"] != source.project.as_str() {
        return Err(format!("«{}» no pudo decir qué código tiene de este proyecto. {PREPARE} y {AGAIN}", machine.id));
    }
    let has = |place: &str, commit: &String| result[place].as_array().is_some_and(|list| list.iter().any(|v| v == commit));
    if has("mirror", &source.commit) || has("sent", &source.commit) { return Ok(None); }
    let base = commits.iter().find(|commit| has("mirror", commit) || has("sent", commit)).cloned();
    let pack = pack::prepare_detailed(repo.runner, repo.root, &source.commit, base.as_deref())
        .map_err(|err| unsendable(&err, base.is_some()))?;
    Ok(Some(Shipment { base, contents: Contents { sha256: pack.sha256, bytes: pack.bytes.len() as u64, commits: pack.commits } }))
}

fn unsendable(err: &pack::PackError, known: bool) -> String {
    let why = match err {
        pack::PackError::Lfs => "el proyecto usa Git LFS, que la nube todavía no admite".into(),
        pack::PackError::TooLarge => "el código que falta allí ocupa más de 100 MB".into(),
        pack::PackError::Safety(failure) => failure.compute_message(known),
        pack::PackError::NoNewCommits => "no hay commits nuevos que enviar".into(),
        pack::PackError::InvalidBase => "la base incremental indicada no es un ancestro válido del commit".into(),
        pack::PackError::InvalidIdentity | pack::PackError::Git(_) => {
            "Git no pudo preparar el código que falta allí".into()
        }
    };
    format!("no puedo enviar el código: {why}")
}

fn unreachable(why: &str) -> bool { why.contains("remote outcome unknown") }

/// An error of the transport, for who does not know what is behind.
fn explain(machine: &str, why: String) -> String {
    if why.contains("SSH key refused") { return format!("«{machine}» no reconoce la clave de este Aether: {AGAIN}"); }
    if !unreachable(&why) { return why; }
    format!("«{machine}» no responde. Si la VM está apagada, enciéndela en Google Cloud y pídelo otra vez. Si al encenderla cambió de dirección, {AGAIN}")
}

/// Everything between the yes and a machine at work.
pub(super) fn launch(db: &mut Store, repo: &Checkout<'_>, plan: &Plan, io: &Io<'_>) -> Result<Record, String> {
    let Plan { source, job, send, .. } = plan;
    // Never retarget an approval to a newer commit, or ship a stale build as the latest one.
    let require_current = || -> Result<(), String> {
        if matches!(job, Job::Build { level: aether_run::windows_release::RECIPE }) {
            let (commit, dirty) = repo.head()?;
            if dirty || commit != source.commit || repo.branch() != source.branch {
                return Err("Desde que te pregunté cambió la versión o la rama. Vuelve a pedir la compilación con la carpeta limpia.".into());
            }
        }
        Ok(())
    };
    require_current()?;
    let name = plan.machine();
    (io.say)("comprobando la máquina");
    let machine = machines::get(&db.conn, name)?.ok_or(CHANGED)?;
    let checked = check_available(db, &machine, &source.project, io).map_err(|why| explain(name, why))?;
    job.check_caps(name, &checked.caps)?;
    let (approved, deadline_ms, _) = bind(db, source, job, name, (io.now)())?;
    if !plan.approves(approved.clone(), deadline_ms) { return Err(CHANGED.into()); }
    match approved.capacity(&db.conn, &source.project)? {
        Capacity::Clear => {}
        Capacity::SameProject(id) => return Err(busy(name, &source.project, (id, source.project.clone()))),
        Capacity::OtherProject => return Err(busy(name, &source.project, Default::default())),
    }
    if let Some(Shipment { base, contents }) = send {
        require_current()?;
        (io.say)(&format!("enviando el código ({})", size(contents.bytes)));
        upload::transfer(db, repo, &source.project, approved, &source.commit, base.as_deref(), contents, io.now, io.request,
            &|| (io.wait)(Duration::from_secs(10))).map_err(|why| explain(name, why))?;
    }
    require_current()?;
    (io.say)("arrancando el trabajo");
    let now = (io.now)();
    let (r, target) = match job {
        Job::Agent { profile, task, handoff, model, effort, mode } => {
            let task = Task { machine: name, profile, commit: &source.commit, summary: task, handoff: handoff.as_deref(), repair: false, model: model.as_deref(), effort: effort.as_deref(), mode: *mode };
            let r = continuity::propose_with_id(db, repo, &source.project, &task, Some(&plan.run_id), now)?;
            let target = continuity::target(&r)?;
            (r, target)
        }
        Job::Build { level } => {
            let r = node::propose_with_id(db, &source.project, &source.commit, level, name, Some(&plan.run_id), now)?;
            let target = node::target(&r)?;
            (r, target)
        }
    };
    // Sending the code took its time.
    if !plan.approves(target, r.plan.run.permit.deadline_ms) {
        db.request_stop(&r, now)?;
        return Err(CHANGED.into());
    }
    let (id, key) = (r.id().to_owned(), r.challenge().to_owned());
    let steps = r.agent().is_some() && checked.caps.iter().any(|cap| cap == "agent_steps");
    let terminal = r.agent().is_some() && ["attach", "agent_visit"].iter()
        .all(|name| checked.caps.iter().any(|cap| cap == name));
    Origin::save(db, &r, source, steps, terminal)?;
    step(db, repo, &r, Action::Start(&key), io.now, io.request).or_else(|why| {
        // Once the order may have left, what became of it is asked and never assumed.
        let r = db.lookup(&source.project, &id)?;
        if r.phase != Phase::Proposed { return Ok(r); }
        db.request_stop(&r, (io.now)())?;
        Err(why)
    })
}

/// One message about a job that was already approved.
pub(super) fn step(
    db: &mut Store, repo: &Checkout<'_>, r: &Record, action: Action<'_>, now: &dyn Fn() -> u64, request: &Transport<'_>,
) -> Result<Record, String> {
    if r.agent().is_some() { continuity::execute(db, repo, r, action, now, request) }
    else { node::execute(db, r, action, now, |dir, machine, message| request(dir, machine, message)) }
}

/// Why a job is not followed any longer.
pub(super) enum End {
    Done(Record),
    /// The machine did not know the job any longer, and it was closed there so that it can never run.
    Lost(Record),
    /// The machine IS reachable and replied, but could not confirm a final receipt
    /// (e.g. a worker/terminal closed on the 4h permit limit on an older node).
    Unconfirmed { record: Record, deadline_passed: bool },
    /// It is still open: its machine does not answer at all (transport silence).
    Silent(Record),
    /// Aether is closing. Whoever asks for the result continues from here.
    Closing,
}

/// A response on the pinned route is not proof that an attempt is missing.
/// Only an exact status reply for the unacknowledged start permits a fence.
fn absent(r: &Record, request: &Value, reply: &Value) -> bool {
    if r.handle.is_some() || r.stop_requested || request["run"] != r.id() || request["attempt"] != 1
        || request["epoch"] != r.plan.run.epoch || request["rid"] != r.revision { return false; }
    let result = match (r.agent().is_some(), request["op"].as_str()) {
        (true, Some("agent_status")) => json!({"run":r.id(), "attempt":1, "epoch":r.plan.run.epoch,
            "spec_sha":request["spec_sha"], "state":"not_found", "exit_code":null, "reason":null, "quota_until_ms":null}),
        (false, Some("status")) => json!({"run":r.id(), "attempt":1, "epoch":null, "spec_sha":null,
            "state":"not_found", "exit_code":null, "outcome":null}),
        _ => return false,
    };
    reply == &json!({"rid":r.revision,"ok":true,"result":result})
}

pub(super) fn follow(db: &mut Store, repo: &Checkout<'_>, project: &str, id: &str, io: &Io<'_>) -> Result<End, String> {
    follow_observed(db, repo, project, id, io, None)
}

/// Project only typed observations from the normal follower. An accepted
/// request and a queued build both have an active record, but neither proves
/// that the worker has begun executing the command.
fn show_run(trace: &mut crate::aether::activity::Trace, r: &Record) {
    let identity = format!("Sesión {:.12}", r.id());
    let state = r.receipt.as_ref().and_then(|v| v["state"].as_str());
    if r.stop_requested {
        trace.waiting(&format!("{identity} · deteniendo"));
    } else if r.phase != Phase::Active {
        trace.waiting(&format!("{identity} · sin respuesta de la máquina"));
    } else if state == Some("running") {
        let step = node::step_label(r).map_or(String::new(), |s| format!(" · {s}"));
        trace.running(&format!("{identity}{step}"));
    } else {
        let pending = node::queue_label(r).unwrap_or_else(|| match state {
            Some("accepted") => "solicitud aceptada",
            Some("waiting" | "suspended") => "en pausa",
            _ => "pendiente de inicio",
        }.into());
        trace.waiting(&format!("{identity} · {pending}"));
    }
}

fn follow_observed(
    db: &mut Store, repo: &Checkout<'_>, project: &str, id: &str, io: &Io<'_>,
    mut trace: Option<&mut crate::aether::activity::Trace>,
) -> Result<End, String> {
    let mut live: Option<live::Feed<'_>> = None;
    let (mut quiet, mut lost) = (None, None);
    let (mut asked, mut failures, mut closed) = (false, 0, false);
    let mut last_replied = false;
    loop {
        let r = db.lookup(project, id)?;
        if r.phase == Phase::Ended {
            if let Some(mut feed) = live {
                feed.finish(db, &r, io.now, io.request);
                if let Some(t) = trace.as_deref_mut() { t.actions(&feed.recent); }
            }
            // It may also have ended by itself while it was being closed.
            let lost = closed && matches!(r.outcome, Some(Outcome::Cancelled | Outcome::Incomplete));
            return Ok(if lost { End::Lost(r) } else { End::Done(r) });
        }
        if let Some(t) = trace.as_deref_mut() { show_run(t, &r); }
        let now = (io.now)();
        let since = |start: Option<u64>| start.map_or(0, |start| now.saturating_sub(start));
        if !asked && r.agent().is_some() {
            let steps = Origin::of(db, r.id()).is_some_and(|o| o.steps);
            live = io.events.map(|events| {
                let mut feed = live::Feed::with_steps(events, repo.root, steps);
                feed.announce(&r, io.now);
                feed
            });
        }
        let late = asked && now >= r.plan.run.permit.deadline_ms.saturating_add(LATE_MS);
        if late || since(quiet) >= SILENT_MS || since(lost) >= 3 * LOST_MS {
            return Ok(if last_replied {
                End::Unconfirmed {
                    deadline_passed: now >= r.plan.run.permit.deadline_ms,
                    record: r,
                }
            } else {
                End::Silent(r)
            });
        }
        asked = true;
        (io.say)(&doing(&r));
        // A machine that restarted, or that never got the order, does not know the job. Stopping it there is what
        // makes sure that it will not run, and frees the account.
        let close = !closed && since(lost) >= LOST_MS;
        let (pause, key) = (suspension::key(&r), r.challenge().to_owned());
        let action = match &pause {
            Some(pause) => Action::Suspend(pause),
            None if close => Action::Stop(&key),
            None => Action::Status,
        };
        closed |= close;
        let missing = Cell::new(false);
        let replied = Cell::new(false);
        let request = |dir: &Path, machine: &Machine, message: &Value| {
            let answer = (io.request)(dir, machine, message);
            replied.set(answer.is_ok());
            missing.set(answer.as_ref().is_ok_and(|reply| absent(&r, message, reply)));
            answer
        };
        match step(db, repo, &r, action, io.now, &request) {
            Ok(next) => {
                failures = 0;
                last_replied = replied.get();
                let known = matches!(next.phase, Phase::Active | Phase::Ended);
                quiet = if known { None } else { quiet.or(Some(now)) };
                lost = if !known && missing.get() { lost.or(Some(now)) } else { None };
                if next.phase == Phase::Ended { continue; }
                if let Some(t) = trace.as_deref_mut() { show_run(t, &next); }
            }
            // Another window may be asking the same at this moment.
            Err(why) => {
                lost = None;
                failures += 1;
                if failures == 5 { return Err(why); }
            }
        }
        // Whoever stops it meanwhile finds its account free soon after.
        for _ in 0..STEPS {
            if !(io.wait)(POLL / STEPS) { return Ok(End::Closing); }
            let current = db.lookup(project, id)?;
            if current.phase == Phase::Ended { break; }
            if let Some(feed) = &mut live {
                feed.poll(db, &current, io.now, io.request);
                if let Some(t) = trace.as_deref_mut() { t.actions(&feed.recent); }
            }
        }
    }
}

/// Where an open job is, in a few words.
pub(super) fn doing(r: &Record) -> String {
    if r.stop_requested { return "parando".into(); }
    match (r.phase, r.agent()) {
        (Phase::Uncertain | Phase::Offered, _) => "esperando respuesta de la máquina".into(),
        (_, Some(_)) => "el agente trabaja".into(),
        (_, None) => node::queue_label(r)
            .unwrap_or_else(|| node::step_label(r).unwrap_or("en marcha").to_lowercase()),
    }
}

pub(super) fn size(bytes: u64) -> String {
    match bytes {
        0..1_000_000 => format!("{} KB", bytes.div_ceil(1000)),
        _ => format!("{} MB", bytes.div_ceil(1_000_000)),
    }
}
