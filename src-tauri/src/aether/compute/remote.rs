//! Shared authorization for manually paired Linux nodes. A remote-trusted
//! account is not a project grant. A grant is not a launch confirmation.
use super::{
    machines::{self, Machine, MachineTrust, Role},
    store::{Observation, Phase, Record, Store},
};
use aether_run::{agent::{profile_name, recipe_profile, PROFILE_CODEX}, sha256, Approval, ApprovalBinding, Run};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;

#[cfg(test)]
pub(super) mod tests;
mod capacity;

pub(super) const EXPIRY: u64 = 15 * 60 * 1000;
/// A job ends this long before its machine stops by itself, so its result is already written.
const STOP_MARGIN: u64 = 5 * 60 * 1000;
const CHANGED: &str = "cambió el equipo, el permiso o la solicitud; revisa /equipos y vuelve a consultar";
const NO_PERMISSION: &str = "no hay un permiso vigente para ese proyecto, equipo y función; revisa /equipos";
const NOT_READY: &str = "comprueba el equipo con /equipos probar; se necesita Linux x64, systemd persistente y recursos conocidos";
pub(super) const AGENT_MIN_USEFUL_MINS: u64 = 30;
pub(super) const BUILD_MIN_USEFUL_MINS: u64 = 45;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DeadlineShortage {
    pub machine: String,
    pub left_mins: u64,
    pub needed_mins: u64,
    pub stops_ms: u64,
}

impl std::fmt::Display for DeadlineShortage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a «{}» le quedan {} minutos útiles antes de apagarse sola y hacen falta {}. Detenla e iníciala para que el plazo vuelva a empezar",
            self.machine, self.left_mins, self.needed_mins)
    }
}

pub(super) enum Capacity {
    Clear,
    SameProject(String),
    OtherProject,
}

#[derive(Clone, Copy)]
pub(super) enum Action<'a> { Start(&'a str), Status, Stop(&'a str), Suspend(&'a str) }

pub(super) type Transport<'a> = dyn Fn(&Path, &Machine, &Value) -> Result<Value,String> + 'a;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Target {
    pub role: Role,
    pub machine: String,
    pub user: String,
    pub host: String,
    pub port: u16,
    pub trust: MachineTrust,
    pub fingerprint: String,
    pub identity: String, // Explicit local SSH file reference only. Never send the path to the node.
    pub machine_revision: u64,
    pub grant_revision: u64,
    pub wire_sha: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<machines::AgentProfile>,
    // This stays on the PC. Omitting None preserves the identity digest of
    // earlier approvals for status, cancellation and result collection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_window: Option<super::spending::GoogleWindow>,
    /// When the machine said it stops by itself. It replaces the window declared by hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stops_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry: Option<String>,
    // Same host key and account do not imply the same persistent state.
    // Preserve old digests offline; don't adopt a new state on their behalf.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_id: Option<String>,
}

fn allowed(db: &Connection, run: &Run, role: Role) -> Result<(Machine, u64), String> {
    if !machines::alias_ok(&run.destination) { return Err(NO_PERMISSION.into()); }
    let machine = machines::get(db,&run.destination)?.ok_or(NO_PERMISSION)?;
    let grant = machines::get_grant(db,&machine.id,&run.project)?;
    let enabled = match role { Role::Build => grant.build, Role::Agent => grant.agent };
    if !enabled || machines::role(db,&machine.id)? != Some(role)
        || !machines::projects(db,&machine.id)?.contains(&run.project)
        || !matches!(machine.state.as_str(),"active" | "paused")
        || machine.observed_fingerprint.as_ref() != Some(&machine.fingerprint) {
        return Err(NO_PERMISSION.into());
    }
    Ok((machine,grant.revision))
}

impl Target {
    /// Bind the stored account to the frozen route, independently of whether
    /// the live registry still permits a network operation.
    pub(super) fn approved(self, r: &Record) -> Result<Self, String> {
        let account = sha256(encode(&self)?.as_bytes());
        if r.phase == Phase::Proposed || r.account.as_ref() != Some(&account)
            || r.handle.as_deref().is_some_and(|id| id != r.id()) {
            return Err(CHANGED.into());
        }
        Ok(self)
    }

    pub fn bind(db: &Connection, run: &Run, role: Role, wire: &str) -> Result<Self, String> {
        let (machine, rev) = allowed(db,run,role)?;
        let identity = machine.identity_file.as_ref().filter(|p| machines::identity_ok(p)).ok_or(NO_PERMISSION)?.clone();
        if machine.state != "active" || machine.linux != Some(true) || machine.x64 != Some(true)
            || machine.systemd_persistent != Some(true) || machine.memory_mib.is_none() {
            return Err(NOT_READY.into());
        }
        let (min, tools): (u64,&[&str]) = match role {
            // Allow for memory reserved by the kernel on 16 GiB / 4 GiB machines.
            Role::Build => (14 * 1024, &["node","npm","git","cargo","rustc","aether-node"]),
            Role::Agent => (3500, &["git"]),
        };
        if !machine.memory_mib.is_some_and(|m| m >= min) {
            return Err(format!("memoria insuficiente para este perfil: mínimo {min} MiB disponibles para el sistema"));
        }
        for tool in tools {
            if !machine.tools.iter().any(|t| t == *tool) {
                return Err(format!("el equipo no confirmó {tool}; revisa su instalación y repite la sonda"));
            }
        }
        let profile = match role {
            Role::Agent => Some(Self::agent(&machine, machines::agents(db,&machine.id)?, run)?),
            Role::Build => None,
        };
        if !machine.state_id.as_deref().is_some_and(machines::valid_state_id) {
            return Err("Falta una identidad persistente del nodo. Confirma la versión y repite /equipos probar.".into());
        }
        let manual_window = Self::window(db, &machine, run)?;
        let stops_ms = machines::stops_ms(db, &machine.id)?;
        Ok(Self {
            registry: Some(super::controller::for_db(db, &machine)?),
            state_id: machine.state_id,
            role, profile, manual_window, stops_ms, machine:machine.id, user:machine.user, host:machine.host, port:machine.port,
            fingerprint:machine.fingerprint, trust:machine.trust, identity,
            machine_revision:machine.revision, grant_revision:rev, wire_sha:sha256(wire.as_bytes()),
        })
    }

    fn agent(machine: &Machine, mut agents: machines::Agents, run: &Run) -> Result<machines::AgentProfile, String> {
        let wanted = match recipe_profile(&run.recipe.name) {
            Some(profile) => profile.to_owned(),
            // An upload only needs the account; it names one of its agents, Codex if there is one.
            None if agents.contains_key(PROFILE_CODEX) => PROFILE_CODEX.into(),
            None => agents.keys().next().ok_or(NOT_READY)?.clone(),
        };
        let ready = machine.tools.contains(&wanted);
        agents.remove(&wanted).filter(|_| ready).ok_or_else(|| {
            let name = |id: &str| profile_name(id).unwrap_or("ese agente").to_owned();
            let others: Vec<_> = agents.keys().map(|id| name(id)).collect();
            let others = if others.is_empty() { "ninguno".into() } else { others.join(", ") };
            format!("el equipo no confirmó {}; agentes listos en {}: {others}", name(&wanted), machine.id)
        })
    }

    /// An open run is followed while its account and model are the approved ones,
    /// even if its program changed version or did not answer the last probe.
    fn same_agent(&self, db: &Connection, run: &Run) -> Result<bool, String> {
        let Some(mine) = &self.profile else { return Ok(false) };
        let known = machines::known_agents(db, &self.machine, false)?;
        Ok(match recipe_profile(&run.recipe.name) {
            Some(profile) => known.get(profile).is_some_and(|info| info.same_session(mine)),
            None => known.values().any(|info| info.same_session(mine)),
        })
    }

    /// Pause must still allow a previously authorized cancellation. A changed
    /// key, credential reference or revoked grant never inherits that authority.
    pub fn current(&self, db: &Connection, run: &Run) -> Result<Machine, String> {
        let (m,rev) = allowed(db,run,self.role)?;
        // The tag of a machine paired by hand includes its address. One prepared by an installer
        // can move to another IP: its server key, its account and its key say it is the same.
        let moved = self.registry.is_none() && (m.host != self.host || m.port != self.port);
        if m.id != self.machine || m.user != self.user || moved
            || m.fingerprint != self.fingerprint || m.identity_file.as_ref() != Some(&self.identity)
            || m.trust != self.trust || rev != self.grant_revision { return Err(CHANGED.into()); }
        if self.state_id != m.state_id || !self.state_id.as_deref().is_some_and(machines::valid_state_id) {
            return Err(super::controller::STATE.into());
        }
        if let Some(bound) = &self.registry {
            if super::controller::for_db(db, &m)? != *bound {
                return Err("Cambió el registro local respecto del aprobado. No se contactó al equipo.".into());
            }
        }
        if self.role == Role::Agent && !self.same_agent(db, run)? {
            return Err(CHANGED.into());
        }
        Ok(m)
    }

    fn window(db: &Connection, machine: &Machine, run: &Run)
        -> Result<Option<super::spending::GoogleWindow>, String>
    {
        match machine.trust {
            MachineTrust::Own => {
                // A second alias or OS user must not bypass the operator's
                // Google declaration for the same pinned physical host.
                let known_google: bool = db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM compute_machines WHERE fingerprint=?1 AND trust='google')",
                    [&machine.fingerprint], |row| row.get(0),
                ).map_err(|_| CHANGED)?;
                if known_google {
                    return Err("hay una VM de Google con esta huella; usa su alias google y revisa /gasto manual".into());
                }
                Ok(None)
            }
            // It stops without anyone having to remember it.
            MachineTrust::Google if machines::stops_ms(db, &machine.id)?.is_some_and(|at| run.permit.deadline_ms < at) => Ok(None),
            MachineTrust::Google => super::spending::google_window(db, machine, run.permit.deadline_ms).map(Some),
        }
    }

    /// An upload sends source even when resuming it. Unlike a status query,
    /// a new block still needs the window accepted by the operator.
    pub(super) fn for_upload(&self, db: &Connection, run: &Run) -> Result<Machine, String> {
        let machine = self.current(db, run)?;
        if Self::window(db, &machine, run)? != self.manual_window {
            return Err("cambió la revisión de la VM; cierra el seguimiento y prepara otro envío".into());
        }
        Ok(machine)
    }

    pub fn describe(&self) -> String {
        let cost = match self.trust {
            MachineTrust::Own => "equipo propio",
            MachineTrust::Google if self.stops_ms.is_some() => "VM de Google · se apaga sola · el coste sigue a tu cargo",
            MachineTrust::Google => "VM manual de Google · el coste y el apagado siguen a tu cargo",
        };
        let review = self.manual_window.as_ref().map(|w| format!(
            "\nRegistro manual {} · revisión {} · corte declarado {} ms UTC (sin apagado automático)",
            w.alias, w.revision, w.cutoff_ms,
        )).unwrap_or_default();
        let state = self.state_id.as_deref().filter(|id| machines::valid_state_id(id))
            .map(|id| &id[..12]).unwrap_or("sin vincular");
        format!("{} · {}@{}:{} · {cost}{review}\nHuella del servidor: {} · identidad SSH: {} · estado: {state}",
            self.machine,self.user,self.host,self.port,self.fingerprint,self.identity)
    }

    pub(super) fn reserve(&self, db: &Connection, run: &Run, wire: &str) -> Result<(),String> {
        let agent_concurrent = self.role == Role::Agent
            && machines::has_cap(db, &self.machine, aether_run::agent::CONCURRENCY_CAPABILITY).unwrap_or(false);
        let build_queued = self.role == Role::Build
            && machines::has_cap(db, &self.machine, aether_run::BUILD_QUEUE_CAPABILITY).unwrap_or(false);
        let mut current = Self::bind(db, run, self.role, wire)?;
        if (agent_concurrent || build_queued) && self.manual_window.is_none() {
            current.machine_revision = self.machine_revision;
        }
        if current != *self { return Err(CHANGED.into()); }
        // A quota hold or an ambiguous acknowledgement is still a writer.
        // This is in the same IMMEDIATE transaction as the single offer.
        if recipe_profile(&run.recipe.name).is_some() && !agent_concurrent {
            let busy: bool = db.query_row(
                &format!("SELECT EXISTS(SELECT 1 FROM runs r WHERE r.project_id=?1 AND {}
                    AND r.state IN ('offered','active','uncertain'))", super::store::AGENT_FILTER),
                [&run.project], |row| row.get(0))
                .map_err(|_| "no se pudo comprobar la titularidad del encargo")?;
            if busy {
                return Err("ya hay un agente remoto sin cerrar en este proyecto; revisa /ausencia".into());
            }
        }
        if self.busy(db)? {
            return Err("el equipo ya tiene un intento sin cerrar; comprueba su estado antes de lanzar otro".into());
        }
        Ok(())
    }

    /// Same capacity check for previews and admission. Neither aliases nor
    /// a reservation outside the visible history window free a build slot.
    pub(super) fn busy(&self, db: &Connection) -> Result<bool, String> {
        capacity::busy(db, self)
    }

    pub(super) fn capacity(&self, db: &Connection, project: &str) -> Result<Capacity, String> {
        capacity::capacity(db, self, project)
    }

    pub(super) fn active_count(&self, db: &Connection) -> Result<usize, String> {
        capacity::active_count(db, self)
    }
}

/// The same stop margin is used by the permit and by the chat's recovery offer.
fn last_useful(machine: &str, stops_ms: u64, now: u64, needed_mins: u64) -> Result<u64, DeadlineShortage> {
    let last = stops_ms.saturating_sub(STOP_MARGIN);
    let left_mins = last.saturating_sub(now) / 60_000;
    if left_mins < needed_mins {
        return Err(DeadlineShortage { machine: machine.into(), left_mins, needed_mins, stops_ms });
    }
    Ok(last)
}

pub(super) fn shortage(db: &Connection, machine: &str, now: u64, needed_mins: u64) -> Result<Option<DeadlineShortage>, String> {
    Ok(machines::stops_ms(db, machine)?.and_then(|stops| last_useful(machine, stops, now, needed_mins).err()))
}

/// When a job has to be over: the usual moment or, in a machine that stops by itself, before it does.
pub(super) fn deadline(db: &Connection, machine: &str, now: u64, usual: u64, needed_mins: u64) -> Result<u64, String> {
    let Some(stops) = machines::stops_ms(db, machine)? else { return Ok(usual) };
    last_useful(machine, stops, now, needed_mins).map(|last| usual.min(last)).map_err(|why| why.to_string())
}

pub(super) fn encode<T: Serialize>(value: &T) -> Result<String,String> {
    serde_json::to_string(value).map_err(|_| CHANGED.into())
}

fn approval(r: &Record, wire: &str) -> Result<Approval, String> {
    let run = &r.plan.run;
    Approval::bind(wire.as_bytes(), ApprovalBinding {
        project:run.project.clone(), source_sha:run.source_sha.clone(), destination:run.destination.clone(),
        recipe_sha:sha256(encode(&run.recipe)?.as_bytes()), limits:run.permit.limits.clone(),
    }, r.plan.expires_ms)
}

pub(super) struct Response {
    pub record: Record,
    pub value: Option<Value>,
    pub blocked: bool,
    // Kept until the caller validates and stores the reply, not just until SSH returns.
    _in_flight: super::private::PrivateLock,
}

/// Interlock local loss decisions with exchanges that can produce a receipt.
/// Stop has its own lane so a stalled poll can never suppress cancellation.
pub(super) fn exchange_guard(db: &Store, r: &Record, stop: bool) -> Result<super::private::PrivateLock, String> {
    db.writable()?;
    if r.digest.len() != 64 || !r.digest.bytes().all(|b| b.is_ascii_hexdigit())
        || !super::private::safe_dir(&db.dir) {
        return Err(CHANGED.into());
    }
    let lane = if stop { "stop" } else { "reply" };
    let path = db.dir.join(format!(".exchange-{}-{lane}.lock", r.digest));
    super::private::lock(&path).map_err(|_| {
        "No se pudo reservar el intercambio. Comprueba si otra ventana espera una respuesta o revisa los permisos locales. No repitas el lanzamiento.".into()
    })
}

/// The store commits the full route, credential reference and approval before
/// the first network byte. A single failure never implies non-delivery.
pub(super) fn send(
    db: &mut Store, record: &Record, target: &Target, wire: &str, action: Action<'_>,
    now: impl Fn() -> u64, request: &Transport<'_>,
) -> Result<Response,String> {
    let in_flight = exchange_guard(db, record, matches!(action, Action::Stop(_)))?;
    let old = db.lookup(&record.plan.run.project,record.id())?;
    if old.revision != record.revision || old.digest != record.digest || old.phase == Phase::Ended
        || target.wire_sha != sha256(wire.as_bytes()) || target.machine != old.plan.run.destination {
        return Err(CHANGED.into());
    }
    let machine = target.current(&db.conn,&old.plan.run)?;
    let account = sha256(encode(target)?.as_bytes());
    let mut message = json!({"v":1,"rid":old.revision,"run":old.id(),"attempt":1,"epoch":old.plan.run.epoch});
    if target.role == Role::Agent { message["spec_sha"] = json!(target.wire_sha); }
    let (r,verb) = match action {
        Action::Start(key) => {
            if old.phase != Phase::Proposed || key != old.challenge() || old.plan.expires_ms <= now() {
                return Err("huella incorrecta, propuesta vencida o intento ya enviado".into());
            }
            message["spec_sha"] = json!(target.wire_sha);
            message["spec"] = json!(wire);
            message["approval"] = json!(approval(&old,wire)?);
            if target.role == Role::Build
                && machines::has_cap(&db.conn, &target.machine, aether_run::BUILD_QUEUE_CAPABILITY).unwrap_or(false)
            {
                message["queue"] = json!(true);
            }
            if let Some(info) = &target.profile {
                message["session_alias"] = json!(info.session_alias);
                message["model"] = json!(info.model);
                message["codex_version"] = json!(info.codex_version);
            }
            let r = db.claim_checked(&old, key, &account, now(), |tx| {
                target.reserve(tx, &old.plan.run, wire)?;
                if target.role == Role::Agent {
                    super::continuity::reserve_successor(tx, &old)?;
                }
                Ok(())
            })?;
            (r,"start")
        }
        _ if old.account.as_ref() != Some(&account) || old.phase == Phase::Proposed => return Err(CHANGED.into()),
        Action::Status => (old,"status"),
        Action::Suspend(key) => {
            if target.role != Role::Agent { return Err(CHANGED.into()); }
            let (pending,exit) = super::continuity::suspension::authorize(db,&old,key,now())?;
            // A concurrent re-grant or pin change cannot inherit the logged intent.
            target.current(&db.conn,&pending.plan.run)?;
            message["exit_code"] = json!(exit);
            (pending,"suspend")
        }
        Action::Stop(key) => {
            if key != old.challenge() { return Err("huella incorrecta; no se envió nada".into()); }
            if target.role == Role::Build {
                message["mode"] = json!("stop");
                message["grace_s"] = json!(15);
            }
            let intent = if old.stop_requested { old } else { db.request_stop(&old,now())? };
            (intent,"cancel")
        }
    };
    message["op"] = match target.role { Role::Build => json!(verb), Role::Agent => json!(format!("agent_{verb}")) };
    let (value, blocked) = match request(&db.dir,&machine,&message) {
        Ok(reply) if reply["rid"] == message["rid"] => (Some(reply),false),
        Err(error) if error.starts_with("host_key_rejected:") => {
            machines::block_pin(&db.conn,&machine.id,machine.revision,now())?;
            (None,true)
        }
        _ => (None,false),
    };
    // A denial of this query says nothing about an earlier launch. Keep its
    // reservation; only a denied initial offer can be finalized as refused.
    if !matches!(action, Action::Start(_)) {
        if let Some((_, explanation)) = value.as_ref().and_then(super::controller::denial) {
            db.observe(&r, Observation::Unknown, now())?;
            return Err(explanation.into());
        }
    }
    Ok(Response { record:r, value, blocked, _in_flight:in_flight })
}

/// Never replace an already observed attempt handle, even after cancellation.
pub(super) fn finish(db: &mut Store, r: &Record, outcome: super::store::Outcome, receipt: &Value, now: u64)
    -> Result<Record,String>
{
    if r.handle.is_none() {
        let with_id = db.observe(r, Observation::Active(r.id()), now)?;
        db.observe(&with_id,Observation::Finished(outcome,receipt),now)
    } else {
        db.observe(r,Observation::Finished(outcome,receipt),now)
    }
}
