//! A task for a fresh session of an agent in another machine. There is no resume path, implicit polling or provider
//! substitution here: a request of the chat reaches it through `auto`, after the yes to its card.
use super::{
    machines::{self, Role},
    results::{self, Action as ResultAction},
    remote::{self, Action, Target, Transport},
    source::Checkout,
    store::{Observation, Outcome, Phase, Record, Store},
};
use crate::assistant::policy::{content_danger, Danger};
use aether_run::{agent::{profiles, AgentSpec, LaunchMode, MAX_HANDOFF_BYTES, PROFILE_ANTIGRAVITY, PROFILE_CLAUDE, PROFILE_GENTLE_SHELL, VERSION}, sha256};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fmt::Write;

mod activity;
mod continuation;
mod preflight;
pub(super) mod suspension;
#[cfg(test)]
mod tests;

pub(super) const HELP: &str = concat!(
    "/llevar [@\"ruta del proyecto\"] <equipo> <codex|claude|antigravity|opencode|gentle-shell> [SHA completo] -- <resumen sin secretos>\n",
    "/llevar ver <id> · actualizar <id> · cancelar <id> <huella> · /ausencia\n",
    "/llevar comprobar <id> <huella> <usuario> <alias-sesión> sin-pago (consulta por SSH sin enviar el resumen)\n",
    "/llevar suspender <id> <huella de pausa> (solo al agotar cuota)\n",
    "/llevar actividad <id> [actualizar] · /llevar archivos <id> (local)\n",
    "/llevar resultado <id> · parcial <id> (suspensión) · recoger <id> <huella del paquete> · parche <id> <huella del paquete>\n",
    "/llevar continuar <id-suspendido> <SHA local completo> -- <nuevo resumen> (propuesta, no importa cambios)\n",
    "Sesión nueva en una cuenta dedicada de confianza. Solo usa el commit disponible allí; no copia sesiones, claves ni cambios locales.",
);
const INVALID: &str = "esa solicitud no corresponde a una sesión de agente con estos permisos";
const MOVED: &str = "la carpeta, cuenta o sesión no coincide con la propuesta; no se envió nada";

/// The id of an agent, also by the name people use for it.
pub(super) fn agent_id(word: &str) -> Option<&'static str> {
    match word {
        "antigravity" => Some(PROFILE_ANTIGRAVITY),
        "claude-code" => Some(PROFILE_CLAUDE),
        "gentle" | "gentleshell" => Some(PROFILE_GENTLE_SHELL),
        id => profiles().find(|profile| *profile == id),
    }
}

#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Route {
    target: Target,
    workspace: String,
    summary: String,
    /// The whole brief of the task, when it has one. A request without it is stored as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    handoff: Option<String>,
    /// Marks a non-interactive automated repair turn inside Cloud Delivery.
    #[serde(default, skip_serializing_if = "is_false")]
    repair: bool,
    /// Optional model override for this run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    /// Optional reasoning effort for this run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mode: Option<LaunchMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    continuation: Option<continuation::Binding>,
}

fn is_false(flag: &bool) -> bool { !*flag }

fn workspace(repo: &Checkout<'_>) -> String {
    workspace_key(repo.root)
}

fn workspace_key(root: &std::path::Path) -> String {
    sha256(root.as_os_str().as_encoded_bytes())
}

fn route(r: &Record) -> Result<(Route,String),String> {
    let saved: Route = serde_json::from_value(r.plan.route.clone()).map_err(|_| INVALID)?;
    let spec = AgentSpec {
        version: VERSION, run: r.plan.run.clone(), profile: r.agent().ok_or(INVALID)?.into(), summary:saved.summary.clone(),
        handoff: saved.handoff.clone(), repair: saved.repair, model: saved.model.clone(), effort: saved.effort.clone(), mode: saved.mode,
    };
    spec.validate().map_err(|_| INVALID)?;
    let wire = remote::encode(&spec)?;
    if saved.target.role != Role::Agent || saved.target.profile.is_none()
        || saved.target.machine != spec.run.destination || saved.target.wire_sha != sha256(wire.as_bytes())
    {
        return Err(INVALID.into());
    }
    Ok((saved,wire))
}

/// Recover only the approved destination; never expose the summary to the reader.
pub(super) fn bound_target(r: &Record) -> Result<Target, String> {
    let (saved, _) = route(r)?;
    saved.target.approved(r).map_err(|_| INVALID.into())
}

/// The wire hash binds the node request, not the PC's larger stored plan.
pub(super) fn result_target(r: &Record) -> Result<Target, String> {
    let target = bound_target(r)?;
    let expected = json!({"state":"ended","reason":"completed","exit_code":0,"attempt":1,"spec_sha":target.wire_sha});
    if r.phase != Phase::Ended || r.stop_requested || r.outcome != Some(Outcome::Passed)
        || r.handle.as_deref() != Some(r.id())
        || r.receipt.as_ref() != Some(&expected) {
        return Err("solo se recoge un encargo terminado correctamente y confirmado".into());
    }
    Ok(target)
}

/// The approved destination of an agent whose workspace is still in use: it is running, or it ended well and was
/// reopened in a terminal. Cancelled, stopped or closed jobs have nothing to pick up; the node still decides its own state.
pub(super) fn live_target(r: &Record) -> Result<Target, String> {
    let open = match r.phase {
        Phase::Active => true,
        Phase::Ended => r.outcome == Some(Outcome::Passed),
        _ => false,
    };
    if r.agent().is_none() || !open || r.stop_requested || super::loss::closed_by_user(r) {
        return Err("solo se traen cambios en uso de un agente activo o de una terminal abierta".into());
    }
    if r.phase == Phase::Ended { result_target(r) } else { bound_target(r) }
}

/// Atomic no-second-successor guard called by the claim transaction after the
/// current destination has been re-bound and reserved.
pub(super) fn reserve_successor(db: &rusqlite::Connection, r: &Record) -> Result<(), String> {
    continuation::reserve(db, r)
}

/// What a fresh task needs to exist, whoever asked for it.
#[derive(Clone, Copy)]
pub(super) struct Task<'a> {
    pub machine: &'a str,
    pub profile: &'static str,
    pub commit: &'a str,
    pub summary: &'a str,
    /// What the agent receives instead of `summary`, which is then only its short name.
    pub handoff: Option<&'a str>,
    /// Non-interactive automated repair turn inside Cloud Delivery.
    pub repair: bool,
    /// Optional model override chosen for this run.
    pub model: Option<&'a str>,
    /// Optional reasoning effort chosen for this run.
    pub effort: Option<&'a str>,
    pub mode: Option<LaunchMode>,
}

/// The exact task the machine would receive. It writes nothing.
pub(super) fn spec(db:&Store, project:&str, task:&Task<'_>, now:u64) -> Result<AgentSpec,String> {
    spec_with_id(db, project, task, None, now)
}

pub(super) fn spec_with_id(db:&Store, project:&str, task:&Task<'_>, id:Option<&str>, now:u64) -> Result<AgentSpec,String> {
    let id = id.map_or_else(|| uuid::Uuid::new_v4().simple().to_string(), str::to_owned);
    let latest = now.saturating_add(remote::EXPIRY).saturating_add(4 * 60 * 60 * 1000);
    let deadline = remote::deadline(&db.conn, task.machine, now, latest, remote::AGENT_MIN_USEFUL_MINS)?;
    let mut spec = AgentSpec::new(&id, project, task.commit, task.machine, task.profile, task.summary, deadline)
        .map_err(|_| "usa un resumen de hasta 4096 bytes sin secretos ni caracteres de control")?;
    if let Some(handoff) = task.handoff {
        spec = spec.with_handoff(handoff).map_err(|_| format!("usa un handoff de hasta {} KB sin secretos ni caracteres de control", MAX_HANDOFF_BYTES / 1024))?;
    }
    if task.repair {
        spec = spec.with_repair(true);
    }
    if let Some(model) = task.model {
        spec = spec.with_model(model).map_err(|_| "el modelo elegido no es válido para este agente en la máquina virtual")?;
    }
    if let Some(effort) = task.effort {
        spec = spec.with_effort(effort).map_err(|_| "el esfuerzo elegido no es válido para este agente en la máquina virtual")?;
    }
    if let Some(mode) = task.mode {
        spec = spec.with_mode(mode).map_err(|_| "el modo elegido no es válido para este agente en la máquina virtual")?;
    }
    Ok(spec)
}

pub(super) fn propose(db:&mut Store, repo:&Checkout<'_>, project:&str, task:&Task<'_>, now:u64) -> Result<Record,String> {
    record_with_id(db, repo, project, task, None, None, now)
}

pub(super) fn propose_with_id(db:&mut Store, repo:&Checkout<'_>, project:&str, task:&Task<'_>, id:Option<&str>, now:u64) -> Result<Record,String> {
    record_with_id(db, repo, project, task, id, None, now)
}

fn record(
    db:&mut Store, repo:&Checkout<'_>, project:&str, task:&Task<'_>, previous:Option<(Target, continuation::Binding)>, now:u64,
) -> Result<Record,String> {
    record_with_id(db, repo, project, task, None, previous, now)
}

fn record_with_id(
    db:&mut Store, repo:&Checkout<'_>, project:&str, task:&Task<'_>, id:Option<&str>, previous:Option<(Target, continuation::Binding)>, now:u64,
) -> Result<Record,String> {
    machines::initialize(&db.conn)?;
    let spec = spec_with_id(db, project, task, id, now)?;
    let target = Target::bind(&db.conn,&spec.run,Role::Agent,&remote::encode(&spec)?)?;
    let continuation = if let Some((old, binding)) = previous {
        continuation::check_destination(old, &target)?;
        Some(binding)
    } else { None };
    let route = Route { target, workspace:workspace(repo), summary:spec.summary, handoff:spec.handoff, repair:spec.repair, model:spec.model, effort:spec.effort, mode:spec.mode, continuation };
    db.propose(spec.run, json!(route), now, now.saturating_add(remote::EXPIRY))
}

/// A typed proposal: `<equipo> <agente> [SHA] -- <resumen>` or a continuation of a suspended task.
fn draft(db:&mut Store, repo:&Checkout<'_>, project:&str, args:&str, now:u64) -> Result<Record,String> {
    let (prefix, summary) = args.split_once(" -- ").ok_or(HELP)?;
    let words: Vec<_> = prefix.split_whitespace().collect();
    let summary = summary.trim();
    if summary.is_empty() || !matches!(content_danger(summary), Danger::None) {
        return Err("escribe una tarea acotada, sin secretos ni instrucciones de alto riesgo".into());
    }
    db.writable()?;
    let (machine, profile, commit, previous) = match words.as_slice() {
        ["continuar", id, sha] => {
            let commit = repo.select(Some(*sha))?;
            let prior = continuation::review(db, repo, project, id, &commit)?;
            let profile = db.lookup(project, id)?.agent().ok_or(INVALID)?;
            (prior.0.machine.clone(), profile, commit, Some(prior))
        }
        [machine, agent, commit @ ..] if commit.len() < 2 => {
            let profile = agent_id(agent).ok_or(HELP)?;
            ((*machine).to_owned(), profile, repo.select(commit.first().copied())?, None)
        }
        _ => return Err(HELP.into()),
    };
    record(db, repo, project, &Task { machine:&machine, profile, commit:&commit, summary, handoff:None, repair:false, model:None, effort:None, mode:None }, previous, now)
}

/// The folder and the commit are still the ones of the proposal.
fn ready(db:&Store, repo:&Checkout<'_>, r:&Record, saved:&Route) -> Result<(),String> {
    if saved.workspace != workspace(repo) { return Err(MOVED.into()); }
    repo.select(Some(&r.plan.run.source_sha))?;
    if let Some(origin) = &saved.continuation {
        continuation::recheck(db, repo, r, &saved.target, origin)?;
    }
    Ok(())
}

/// One message to the machine about a run and what its answer proves. The second value says that SSH refused its key.
fn exchange(
    db:&mut Store, r:&Record, action:Action<'_>, now:&dyn Fn()->u64, request:&Transport<'_>,
) -> Result<(Record,bool),String> {
    let (saved,wire) = route(r)?;
    let response = remote::send(db,r,&saved.target,&wire,action,now,request)?;
    let next = update(db,&response.record,&response.value.unwrap_or_default(),
        &saved.target.wire_sha,matches!(action,Action::Start(_)),now())?;
    Ok((next,response.blocked))
}

/// The same exchange for a task asked in the chat: its card showed the machine, the account and the text.
pub(super) fn execute(
    db:&mut Store, repo:&Checkout<'_>, r:&Record, action:Action<'_>, now:&dyn Fn()->u64, request:&Transport<'_>,
) -> Result<Record,String> {
    if matches!(action,Action::Start(_)) { ready(db,repo,r,&route(r)?.0)?; }
    let (next,blocked) = exchange(db,r,action,now,request)?;
    if blocked { return Err("SSH rechazó la clave del servidor. Equipo bloqueado; revisa /equipos.".into()); }
    Ok(next)
}

/// The destination a request was bound to, approved or not.
pub(super) fn target(r:&Record) -> Result<Target,String> { Ok(route(r)?.0.target) }

/// The task as it was sent.
pub(super) fn summary(r:&Record) -> Result<String,String> { Ok(route(r)?.0.summary) }

pub(super) fn in_workspace(r: &Record, root: &std::path::Path) -> bool {
    route(r).is_ok_and(|(saved, _)| saved.workspace == workspace_key(root))
}

/// The portable document that was approved, or a local reading copy of a summary-only
/// assignment. Do not turn a short task into a different wire request on older nodes.
pub(super) fn handoff(r: &Record, root: &std::path::Path, branch: Option<String>) -> Result<String, String> {
    use crate::aether::edit::handoff::{Handoff, HandoffBrief, ProjectFacts};
    let (saved, _) = route(r)?;
    if saved.workspace != workspace_key(root) { return Err(MOVED.into()); }
    if let Some(text) = saved.handoff { return Ok(text); }
    let project = ProjectFacts::Shared {
        name: root.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        repo: root.to_string_lossy().into_owned(),
        source_branch: branch,
        base: r.plan.run.source_sha.clone(),
    };
    let brief = HandoffBrief { objective: saved.summary, project: Some(project), ..Default::default() };
    Handoff::build_unrecorded(brief, root, None)?.for_cloud("")
}

/// Never infer an exit from silence or an arbitrary provider message. Refusal
/// means "not launched" only for typed pre-admission rejections of this start.
fn update(db:&mut Store, r:&Record, reply:&Value, digest:&str, start:bool, now:u64) -> Result<Record,String> {
    if start && reply["ok"] == false {
        let error = &reply["error"];
        if let (Some(code), Some(reason)) = (error["code"].as_str(),error["reason"].as_str()) {
            if super::controller::denial(reply).is_some()
                || matches!((code,reason), ("refused","agent_worker_busy")
                | ("denied","invalid_agent_spec" | "agent_profile_changed" | "agent_unavailable" | "commit_not_available_locally" | "agent_source_limits"
                    | "project_not_allowed" | "permit_expired" | "approval_missing_mismatched_or_expired"))
            {
                return db.observe(r,Observation::Finished(Outcome::Refused,&json!({"reason":reason})),now);
            }
        }
    }
    let value = &reply["result"];
    let state = value["state"].as_str().unwrap_or_default();
    let code = value["exit_code"].as_i64();
    let reason = value["reason"].as_str();
    if reply["ok"] != true || value["run"] != r.id() || value["attempt"] != 1
        || value["epoch"] != r.plan.run.epoch || value["spec_sha"] != digest
        || !value.as_object().is_some_and(|o| o.len() == 8 && o.contains_key("exit_code")
            && o.contains_key("quota_until_ms") && o.contains_key("reason"))
        || !value["quota_until_ms"].is_null() || (!value["exit_code"].is_null() && code.is_none())
        || (!value["reason"].is_null() && reason.is_none())
    {
        return db.observe(r,Observation::Unknown,now);
    }
    let held = r.receipt.as_ref().is_some_and(|v| v["reason"] == "quota");
    let outcome = match (state,reason,code) {
        ("waiting",Some("quota"),Some(exit @ 1..=255))
            if !held || suspension::waiting(r) == Some(exit) => None,
        ("suspended",Some("quota_checkpoint"),Some(exit @ 1..=255))
            if suspension::waiting(r) == Some(exit) && suspension::requested(db,r,exit)? => Some(Outcome::Incomplete),
        ("ended",Some("quota_stopped_by_user"),Some(exit @ 1..=255))
            if r.stop_requested && (!held || suspension::waiting(r) == Some(exit)) => Some(Outcome::Cancelled),
        _ if held => return db.observe(r,Observation::Unknown,now),
        ("accepted" | "running",None,None) => None,
        ("stopping",None,None) if r.stop_requested => None,
        ("ended",Some("cancelled"),None) if r.stop_requested => Some(Outcome::Cancelled),
        ("ended",Some("completed"),Some(0)) => Some(Outcome::Passed),
        ("ended",Some("agent_failed"),None | Some(1..=255)) => Some(Outcome::Failed),
        ("ended",Some("permit_elapsed"),None) => Some(Outcome::Failed),
        _ => return db.observe(r,Observation::Unknown,now),
    };
    let receipt = json!({"state":state,"reason":reason,"exit_code":code,"spec_sha":digest,"attempt":1});
    match outcome {
        Some(result) => remote::finish(db,r,result,&receipt,now),
        None => db.observe(r,Observation::Progress(r.id(), &receipt),now),
    }
}

pub(super) fn permit_timeout(r: &Record) -> bool {
    r.outcome == Some(Outcome::Failed)
        && r.receipt.as_ref().is_some_and(|v| v["reason"] == "permit_elapsed"
            && v.get("exit_code") == Some(&Value::Null))
}

pub(super) fn state(r:&Record, now:u64) -> String {
    match (r.phase, r.outcome) {
        (Phase::Ended, Some(Outcome::Passed)) if !super::loss::closed_by_user(r) =>
            format!("{} terminó · no demuestra pruebas ni integración", r.agent_name()),
        (Phase::Ended, Some(Outcome::Failed)) if permit_timeout(r) =>
            format!("{} se detuvo al cumplirse el límite de 4 h · no se reintentará", r.agent_name()),
        (Phase::Ended, Some(Outcome::Failed)) =>
            format!("{} falló · revisa el equipo; no se reintentará", r.agent_name()),
        _ => fixed_state(r, now).into(),
    }
}

fn fixed_state(r:&Record, now:u64) -> &'static str {
    let reason = r.receipt.as_ref().and_then(|v| v["reason"].as_str());
    match r.phase {
        Phase::Proposed if now >= r.plan.expires_ms => "propuesta vencida; no se envió",
        Phase::Proposed => "propuesta local · no se ha enviado",
        Phase::Offered | Phase::Uncertain => "no se sabe si está ejecutándose; consulta el mismo id, no repitas",
        Phase::Active if r.stop_requested => "parada solicitada; falta confirmación",
        Phase::Active if reason == Some("quota") => "en espera por cuota · sin reintento, cambio de cuenta ni gasto extra",
        Phase::Active if now >= r.plan.run.permit.deadline_ms => "plazo vencido · no se sabe si terminó; actualiza",
        Phase::Active => "aceptado por el equipo · sin resultado final",
        Phase::Ended if super::loss::closed_by_user(r) => "seguimiento cerrado localmente, sin resultado",
        Phase::Ended => match r.outcome {
            Some(Outcome::Incomplete) if reason == Some("quota_checkpoint") && r.stop_requested =>
                "el nodo registró la suspensión antes de la cancelación · recogida deshabilitada",
            Some(Outcome::Incomplete) if reason == Some("quota_checkpoint") =>
                "suspendido por cuota · trabajo parcial, sin validar · no se reanudará",
            Some(Outcome::Cancelled) if reason == Some("quota_stopped_by_user") => "espera por cuota cerrada por ti",
            Some(Outcome::Cancelled) => "cancelado",
            Some(Outcome::Refused) if reason == Some("other_registry") => super::controller::OTHER,
            Some(Outcome::Refused) if reason == Some("state_changed") => super::controller::STATE,
            Some(Outcome::Refused) if reason == Some("clock_doubtful") => super::controller::CLOCK,
            Some(Outcome::Refused) if reason == Some("commit_not_available_locally") => "rechazado: falta el commit en el equipo",
            Some(Outcome::Refused) if reason == Some("agent_source_limits") =>
                "rechazado antes de iniciar el encargo · revisa el almacén Git dedicado del agente: sin enlaces, hasta 64 MiB por archivo, 8 GiB en total y un millón de entradas",
            Some(Outcome::Refused) if reason == Some("agent_worker_busy") => "rechazado: hay otro encargo sin cerrar en el equipo",
            Some(Outcome::Refused) if reason == Some("invalid_agent_spec") =>
                "rechazado antes de iniciar: el programa de Aether del equipo no entiende este encargo · actualízalo con el instalador",
            Some(Outcome::Refused) => "rechazado antes de iniciar · revisa usuario, perfil, permisos y plazo",
            _ => "resultado incompleto",
        }
    }
}

fn show(db:&Store,r:&Record,now:u64) -> Result<String,String> {
    let (saved,_) = route(r)?;
    let target = saved.target;
    let info = target.profile.as_ref().ok_or(INVALID)?;
    let id = r.id();
    let key = r.challenge();
    let mut out = format!("{} · {id} · {}\n{}\n{}\nProyecto: {} · commit: {}",
        r.agent_name(), state(r,now), target.describe(),info.describe(r.agent().ok_or(INVALID)?),r.plan.run.project,r.plan.run.source_sha);
    if let Some(handoff) = &saved.handoff {
        let _ = write!(out, "\nLleva su handoff completo ({}); el resumen es solo su nombre.", super::auto::size(handoff.len() as u64));
    }
    if let Some(origin) = &saved.continuation {
        let _ = write!(out, "\nContinuación de {} · árbol revisado: {}\nSolo el resumen nuevo. No se transfiere el código ni la conversación anterior.", origin.predecessor, origin.tree);
    }
    if r.phase == Phase::Proposed && r.plan.expires_ms > now {
        let _ = write!(out,"\nOpcional: consultar el entorno por SSH sin enviar la tarea.\n/llevar comprobar {id} {key} {} {} sin-pago",
            target.user,info.session_alias);
        let _ = write!(out,"\nResumen guardado localmente; se enviará al confirmar: «{}»\
            \nSesión nueva · máximo 4 h · el commit debe estar allí. El modelo podrá leer el proyecto y usar la red de su servicio.\
            \nConfirma solo si el equipo es de confianza y la cuenta usa tu suscripción sin cargos adicionales. No puedo verificar la facturación.\
            \nVence en {} s · /llevar confirmar {id} {key} {} {} sin-pago",
            saved.summary,(r.plan.expires_ms-now).div_ceil(1000),target.user,info.session_alias);
    } else if !matches!(r.phase,Phase::Proposed | Phase::Ended) {
        let _ = write!(out,"\n/llevar actualizar {id}");
    }
    out.push_str(&super::loss::history(&db.conn,r)?);
    if bound_target(r).is_ok() && !super::loss::closed_by_user(r) {
        let _ = write!(out,"\n/llevar actividad {id} · añade actualizar para consultar al equipo");
    }
    if let Some(pause) = suspension::key(r) {
        let _ = write!(out,"\nPuedes seguir esperando. Si prefieres cerrar este intento, el equipo guardará los cambios parciales \
            solo si confirma que el proceso terminó. No iniciará otra sesión.\n/llevar suspender {id} {pause}");
    }
    if r.phase != Phase::Ended {
        let _ = write!(out,"\n/llevar cancelar {id} {key}");
    } else if suspension::target(db,r).is_ok() {
        let _ = write!(out,"\nCopias locales: /llevar archivos {id}\nVer la oferta de trabajo parcial sin descargar el paquete: /llevar parcial {id}");
        if let Some(next) = continuation::successor(&db.conn, id)? {
            let _ = write!(out, "\nContinuación ya confirmada: /llevar ver {next}");
        } else {
            let _ = write!(out, "\nTras revisar el trabajo parcial: /llevar continuar {id} <SHA local completo> -- <nuevo resumen>");
        }
    } else if result_target(r).is_ok() {
        let _ = write!(out,"\nEl proceso terminó. Para ver las copias locales: /llevar archivos {id}\nPara pedir al equipo que prepare los cambios, sin integrarlos: /llevar resultado {id}");
    }
    Ok(out)
}

pub(super) fn command(
    db:&mut Store, repo:&Checkout<'_>, project:&str, args:&str, now:impl Fn()->u64,
    request:&Transport<'_>, idle:impl FnOnce()->Result<(),String>,
) -> Result<String,String> {
    if args.len() > 4608 || args.chars().any(char::is_control) { return Err(HELP.into()); }
    let words: Vec<_> = args.split_whitespace().collect();
    let (id,action) = match words.as_slice() {
        ["ver",id] => return show(db,&db.lookup(project,id)?,now()),
        ["actividad",id] | ["actividad",id,"actualizar"] => {
            let r = db.lookup(project,id)?;
            return activity::command(db,&r,words.len()==3,&now,request);
        }
        ["archivos",id] => return results::inventory(db, &db.lookup(project, id)?),
        ["comprobar", ..] if !args.contains(" -- ") => return preflight::command(db, repo, project, &words, &now, request),
        ["resultado",id] => return results::command(db,repo,&db.lookup(project,id)?,ResultAction::Preview,&now,request),
        ["parcial",id] => return results::command(db,repo,&db.lookup(project,id)?,ResultAction::Partial,&now,request),
        ["recoger",id,key] => return results::command(db,repo,&db.lookup(project,id)?,ResultAction::Collect(key),&now,request),
        ["parche",id,key] => return results::command(db,repo,&db.lookup(project,id)?,ResultAction::Patch(key),&now,request),
        ["actualizar",id] => (*id,Action::Status),
        ["cancelar",id,key] => (*id,Action::Stop(key)),
        ["suspender",id,key] => (*id,Action::Suspend(key)),
        ["confirmar",id,key,_,_,"sin-pago"] => (*id,Action::Start(key)),
        _ if args.contains(" -- ") => {
            idle()?;
            let draft = draft(db,repo,project,args,now())?;
            return show(db,&draft,now());
        }
        _ => return Err(HELP.into()),
    };
    let r = db.lookup(project,id)?;
    let (saved,_) = route(&r)?;
    let target = &saved.target;
    if let Action::Stop(key) = action {
        if r.phase == Phase::Proposed && r.challenge() == key {
            let stopped = db.request_stop(&r,now())?;
            return show(db,&stopped,now());
        }
    }
    if matches!(action,Action::Start(_)) {
        let profile = target.profile.as_ref().ok_or(INVALID)?;
        if words[3] != target.user || words[4] != profile.session_alias
            || !matches!(content_danger(&saved.summary), Danger::None)
        {
            return Err(MOVED.into());
        }
        ready(db,repo,&r,&saved)?;
        idle()?;
    }
    let (next,blocked) = exchange(db,&r,action,&now,request)?;
    let mut view = show(db,&next,now())?;
    if blocked {
        view.push_str("\nSSH rechazó la huella. Equipo bloqueado: revisa /equipos antes de volver a consultar.");
    }
    Ok(view)
}

/// Unlike status/cancel these queries never advance a run or retry a start.
/// The node can report activity, seal an already-ended result, or read its immutable bytes.
pub(super) enum Query<'a> {
    Events,
    Steps { after: u64 },
    Visit,
    /// The last words of an agent that stopped, however it ended.
    Answer,
    /// `Kind::Snapshot` needs its nonce (and the open visit, if any) added by whoever sends it: see `auto::deliver`.
    Offer(results::Kind),
    Chunk { kind: results::Kind, digest: &'a str, offset: u64 },
}

pub(super) fn query(
    db: &Store, r: &Record, action: Query<'_>, now: &dyn Fn() -> u64, request: &Transport<'_>,
) -> Result<Value, String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static RID: AtomicU64 = AtomicU64::new(1);
    db.writable()?;
    let current = db.lookup(&r.plan.run.project, r.id())?;
    // Following a live agent updates its local revision even while a pack is in flight.
    // Only that read may span progress updates: keep the approved plan and phase pinned,
    // and re-check the latest stop flag, authority and machine for every chunk below.
    let following = matches!(&action, Query::Offer(results::Kind::Snapshot)
        | Query::Chunk { kind: results::Kind::Snapshot, .. })
        && r.phase == Phase::Active && current.phase == Phase::Active
        && current.revision > r.revision && current.handle == r.handle;
    if current.digest != r.digest || (current.revision != r.revision && !following) {
        return Err(INVALID.into());
    }
    if super::loss::closed_by_user(&current) {
        return Err("El seguimiento se cerró localmente. No se contactó al equipo.".into());
    }
    let target = match &action {
        Query::Events | Query::Answer | Query::Visit | Query::Steps { .. } => bound_target(&current)?,
        Query::Offer(kind) | Query::Chunk { kind, .. } => kind.target(db, &current)?,
    };
    let rid = RID.fetch_add(1, Ordering::Relaxed);
    let mut body = json!({"v":1,"rid":rid,"run":r.id(),"attempt":1,"epoch":r.plan.run.epoch,
        "spec_sha":target.wire_sha});
    match action {
        Query::Events => {
            body["op"] = json!("agent_events");
            body["after"] = json!(0);
        }
        Query::Visit => body["op"] = json!("agent_visit"),
        Query::Steps { after } => {
            body["op"] = json!("agent_steps");
            body["after"] = json!(after);
        }
        Query::Answer => body["op"] = json!("agent_answer"),
        Query::Offer(kind) => body["op"] = json!(match kind {
            results::Kind::Completed => "agent_result",
            results::Kind::Checkpoint => "agent_checkpoint",
            results::Kind::Snapshot => "agent_snapshot",
        }),
        Query::Chunk { kind, digest, offset } => {
            body["op"] = json!(match kind {
                results::Kind::Completed => "agent_recv",
                results::Kind::Checkpoint => "agent_checkpoint_recv",
                results::Kind::Snapshot => "agent_snapshot_recv",
            });
            body["sha256"] = json!(digest);
            body["offset"] = json!(offset);
        }
    }
    // A new host pin, changed profile or even a re-grant cannot inherit the old route.
    let machine = target.current(&db.conn, &current.plan.run)?;
    match request(&db.dir, &machine, &body) {
        Ok(reply) if reply["rid"].as_u64() == Some(rid) && reply["ok"] == false => {
            let hint = super::controller::denial(&reply).map(|(_, hint)| hint)
                .unwrap_or("El nodo rechazó la consulta. No se cambió el estado local.");
            Err(hint.into())
        }
        Ok(mut reply) if reply["ok"] == true && reply["rid"].as_u64() == Some(rid)
            && reply.as_object().is_some_and(|o| o.len() == 3 && o.contains_key("result")) =>
                Ok(reply["result"].take()),
        Err(e) if e.starts_with("host_key_rejected:") => {
            machines::block_pin(&db.conn, &machine.id, machine.revision, now())?;
            Err("SSH rechazó la huella. Equipo bloqueado: revisa /equipos.".into())
        }
        _ => Err("no pude confirmar la respuesta del equipo. Conservé el estado local; no se reintentó.".into()),
    }
}

#[cfg(test)]
mod answer_diagnostics_tests {
    use super::*;
    use crate::aether::workspace::Runner;
    use std::path::Path;

    struct StubRunner;
    impl Runner for StubRunner {
        fn run(&self, _: &str, _: &[String], _: &Path) -> Result<(i32, String), String> {
            panic!("no shell")
        }
        fn run_readonly_git(&self, args: &[String], _: &Path) -> Result<(i32, String), String> {
            match args.get(3).map(String::as_str) {
                Some("status") => Ok((0, String::new())),
                Some("rev-parse") => Ok((0, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into())),
                _ => panic!("unexpected git query: {args:?}"),
            }
        }
    }

    #[test]
    fn query_answer_preserves_additive_diagnostic_fields() {
        let (temp, mut db, project) = super::super::remote::tests::fixture(Role::Agent);
        let repo = Checkout::new(&StubRunner, &temp.0);
        let task = Task {
            machine: "lab",
            profile: aether_run::agent::PROFILE_CODEX,
            commit: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            summary: "Diagnostico",
            handoff: None,
            repair: false,
            model: None,
            effort: None,
            mode: None,
        };
        let draft = propose(&mut db, &repo, &project, &task, 10).unwrap();
        let key = draft.challenge().to_owned();
        let started = execute(&mut db, &repo, &draft, Action::Start(&key), &|| 11, &|_, _, req| {
            Ok(json!({"ok":true,"rid":req["rid"],"result":{
                "run":req["run"],"attempt":1,"epoch":1,"spec_sha":req["spec_sha"],
                "state":"accepted","reason":null,"exit_code":null,"quota_until_ms":null
            }}))
        }).unwrap();
        let failed = execute(&mut db, &repo, &started, Action::Status, &|| 12, &|_, _, req| {
            Ok(json!({"ok":true,"rid":req["rid"],"result":{
                "run":req["run"],"attempt":1,"epoch":1,"spec_sha":req["spec_sha"],
                "state":"ended","reason":"agent_failed","exit_code":1,"quota_until_ms":null
            }}))
        }).unwrap();

        let ans = query(&db, &failed, Query::Answer, &|| 13, &|_, _, req| {
            assert_eq!(req["op"], "agent_answer");
            Ok(json!({"ok":true,"rid":req["rid"],"result":{
                "run":req["run"],"attempt":1,"epoch":1,"spec_sha":req["spec_sha"],
                "text":"authentication failed or timed out","failed":true,"cut":false,
                "stderr":"Error: invalid_grant\nkeyring unavailable","stderr_cut":true,
                "signal":"SIGXFSZ","error_kind":"auth"
            }}))
        }).unwrap();
        assert_eq!(ans["text"], "authentication failed or timed out");
        assert_eq!(ans["stderr"], "Error: invalid_grant\nkeyring unavailable");
        assert_eq!(ans["stderr_cut"], true);
        assert_eq!(ans["signal"], "SIGXFSZ");
        assert_eq!(ans["error_kind"], "auth");
    }
}
