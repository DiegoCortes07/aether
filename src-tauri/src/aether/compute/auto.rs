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
use aether_run::agent::{profile_name, HANDOFF_CAPABILITY, MAX_SUMMARY_BYTES, PROFILE_ANTIGRAVITY, PROFILE_CLAUDE, PROFILE_CODEX, PROFILE_GENTLE_SHELL};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{cell::Cell, cmp::Reverse, io::Write, path::{Path, PathBuf}, time::Duration};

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
const LATE_MS: u64 = 15 * MINUTE;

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
    Agent { profile: Option<&'static str>, task: String, handoff: Option<String> },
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
        Ok(Self::Agent { profile, task, handoff: None })
    }

    /// The same task with its whole brief, already written for a machine that cannot open a path of this PC.
    pub fn with_handoff(self, brief: String) -> Result<Self, String> {
        let Self::Agent { profile, task, .. } = self else { return Err("solo un agente recibe un handoff".into()) };
        if let Danger::Deny(why) = launch_danger(&brief) { return Err(format!("ese handoff no se envía: {why}")); }
        Ok(Self::Agent { profile, task, handoff: Some(brief) })
    }

    fn role(&self) -> Role {
        match self { Self::Agent { .. } => Role::Agent, Self::Build { .. } => Role::Build }
    }
}

/// The same with somebody to do it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Job {
    Agent { profile: &'static str, task: String, handoff: Option<String> },
    Build { level: &'static str },
}

impl Job {
    fn role(&self) -> Role {
        match self { Self::Agent { .. } => Role::Agent, Self::Build { .. } => Role::Build }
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
}

impl Origin {
    fn path(db: &Store, id: &str) -> PathBuf { db.dir.join("chat").join(format!("{id}.json")) }

    fn save(db: &Store, id: &str, source: &Source, steps: bool, terminal: bool) -> Result<(), String> {
        store::private_dir(&db.dir.join("chat"))?;
        let text = json!(Self { root: source.root.clone(), branch: source.branch.clone(), steps, terminal }).to_string();
        private::publish(&Self::path(db, id), |file| file.write_all(text.as_bytes()).map_err(|_| "no se pudo guardar el encargo".into()))
    }

    fn of(db: &Store, id: &str) -> Option<Self> {
        serde_json::from_slice(&private::read(&Self::path(db, id), 64 * 1024).ok()?).ok()
    }
}

/// Chooses who can do it, asks that machine how it is and finds out what code it lacks. It starts nothing.
pub(super) fn prepare(
    db: &mut Store, repo: &Checkout<'_>, project: &str, work: &Work, wanted: Option<&str>, io: &Io<'_>,
) -> Result<Plan, String> {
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
    let mut silent: Vec<(String, u16)> = Vec::new();
    for (machine, job) in choices(db, project, work, wanted)? {
        // Every account of a VM that is off would take its own ten seconds.
        let place = (machine.host.clone(), machine.port);
        if silent.contains(&place) { continue; }
        match survey(db, repo, &source, job, &machine, io) {
            Ok(plan) => return Ok(plan),
            Err(why) => {
                if unreachable(&why) { silent.push(place); }
                refused.get_or_insert_with(|| explain(&machine.id, why));
            }
        }
    }
    Err(match refused { Some(why) => why, None => nobody(db, project, work, wanted)? })
}

/// The accounts that can do it in this project, the best first.
fn choices(db: &Store, project: &str, work: &Work, wanted: Option<&str>) -> Result<Vec<(Machine, Job)>, String> {
    let mut found = Vec::new();
    for machine in allowed(db, project, work.role(), wanted)? {
        if machine.state != "active" { continue; }
        match work {
            Work::Build { level } => found.push((0, machine, Job::Build { level })),
            Work::Agent { profile, task, handoff } => {
                let ready = machines::agents(&db.conn, &machine.id)?;
                // An explicit choice may name a supported agent outside the automatic order.
                let preferred = profile.as_ref().map(std::slice::from_ref).unwrap_or(&PREFERRED);
                for (rank, id) in preferred.iter().copied().enumerate() {
                    if ready.contains_key(id) {
                        found.push((rank, machine.clone(), Job::Agent { profile: id, task: task.clone(), handoff: handoff.clone() }));
                    }
                }
            }
        }
    }
    let mut load: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    if work.role() == Role::Agent {
        Store::visit_occupied(&db.conn, |r| {
            if r.plan.run.recipe.name != "source-pack" {
                *load.entry(r.plan.run.destination.clone()).or_default() += 1;
            }
            Ok(())
        })?;
    }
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

fn survey(db: &mut Store, repo: &Checkout<'_>, source: &Source, job: Job, machine: &Machine, io: &Io<'_>) -> Result<Plan, String> {
    let name = &machine.id;
    let checked = check_available(db, machine, &source.project, io)?;
    job.check_caps(name, &checked.caps)?;
    if job.role() == Role::Agent && !checked.caps.iter().any(|c| c == aether_run::agent::CONCURRENCY_CAPABILITY) {
        if let Some(busy) = open(db, &source.project)?.into_iter().find(|r| r.agent().is_some()) {
            return Err(format!("{} ya trabaja en la nube en este proyecto (encargo {:.8}); hay que esperar a que termine, pedir su resultado o cancelarlo",
                busy.agent_name(), busy.id()));
        }
    }
    let (target, ends_ms, cut_short) = bind(db, source, &job, name, (io.now)())?;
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
    let send = missing(db, repo, source, &checked.machine, io)?;
    Ok(Plan {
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
    })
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
        Job::Agent { profile, task, handoff } => {
            let task = Task { machine, profile, commit: &source.commit, summary: task, handoff: handoff.as_deref(), repair: false };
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
    let queue_ms = if matches!(job, Job::Build { .. })
        && machines::has_cap(&db.conn, machine, aether_run::BUILD_QUEUE_CAPABILITY).unwrap_or(false)
    {
        node::MAX_QUEUE_WAIT_MS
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
fn missing(db: &Store, repo: &Checkout<'_>, source: &Source, machine: &Machine, io: &Io<'_>) -> Result<Option<Shipment>, String> {
    const RID: u64 = 3; // After the two questions of the check.
    let commits = repo.ancestors(&source.commit);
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
    let base = commits.into_iter().find(|commit| has("mirror", commit) || has("sent", commit));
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
        Job::Agent { profile, task, handoff } => {
            let task = Task { machine: name, profile, commit: &source.commit, summary: task, handoff: handoff.as_deref(), repair: false };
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
    Origin::save(db, &id, source, steps, terminal)?;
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
    /// It is still open: its machine does not answer, or cannot tell what became of it.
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
    let mut live: Option<live::Feed<'_>> = None;
    let (mut quiet, mut lost) = (None, None);
    let (mut asked, mut failures, mut closed) = (false, 0, false);
    loop {
        let r = db.lookup(project, id)?;
        if r.phase == Phase::Ended {
            if let Some(mut feed) = live { feed.finish(db, &r, io.now, io.request); }
            // It may also have ended by itself while it was being closed.
            let lost = closed && matches!(r.outcome, Some(Outcome::Cancelled | Outcome::Incomplete));
            return Ok(if lost { End::Lost(r) } else { End::Done(r) });
        }
        let now = (io.now)();
        let since = |start: Option<u64>| start.map_or(0, |start| now.saturating_sub(start));
        if !asked && r.agent().is_some() {
            live = io.events.filter(|_| Origin::of(db, r.id()).is_some_and(|o| o.steps))
                .map(|events| live::Feed::new(events, repo.root));
        }
        let late = asked && now >= r.plan.run.permit.deadline_ms.saturating_add(LATE_MS);
        if late || since(quiet) >= SILENT_MS || since(lost) >= 3 * LOST_MS { return Ok(End::Silent(r)); }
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
        let request = |dir: &Path, machine: &Machine, message: &Value| {
            let answer = (io.request)(dir, machine, message);
            missing.set(answer.as_ref().is_ok_and(|reply| absent(&r, message, reply)));
            answer
        };
        match step(db, repo, &r, action, io.now, &request) {
            Ok(next) => {
                failures = 0;
                let known = matches!(next.phase, Phase::Active | Phase::Ended);
                quiet = if known { None } else { quiet.or(Some(now)) };
                lost = if !known && missing.get() { lost.or(Some(now)) } else { None };
                if next.phase == Phase::Ended { continue; }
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
