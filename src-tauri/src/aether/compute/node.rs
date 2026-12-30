//! Coordinator for a previously paired build account. The local plan includes
//! the route; the wire contains only the fixed Run, never the SSH identity.
use super::{
    auto::delivery,
    machines::{self, Machine, Role},
    remote::{self, Action, Target},
    store::{Observation, Outcome, Phase, Record, Store},
};
use aether_run::{windows_release, Effects, Limits, Permit, Recipe, RecipeKind, RecipeSource, RetryBudget, Run, Step};
use serde_json::{json, Value};
use std::path::Path;

#[cfg(test)]
mod tests;

const INVALID: &str = "la solicitud no corresponde a una compilación Linux confirmada";
/// Extra permit window covering up to 6 hours of FIFO build queue wait on `build_queue` nodes.
const MAX_QUEUE_WAIT_MS: u64 = 6 * 60 * 60 * 1000;

/// Additional queue wait window granted to builds on `build_queue` nodes (preserving shorter
/// operator-declared Google manual windows when `stops_ms` is absent).
pub(super) fn queue_wait_ms(db: &rusqlite::Connection, machine: &str) -> u64 {
    if !machines::has_cap(db, machine, aether_run::BUILD_QUEUE_CAPABILITY).unwrap_or(false) {
        return 0;
    }
    let manual_google = machines::get(db, machine)
        .ok()
        .flatten()
        .is_some_and(|m| m.trust == machines::MachineTrust::Google)
        && machines::stops_ms(db, machine).ok().flatten().is_none();
    if manual_google { 0 } else { MAX_QUEUE_WAIT_MS }
}

pub(super) fn propose(
    db: &mut Store, project: &str, commit: &str, level: &str, machine: &str, now: u64,
) -> Result<Record,String> {
    propose_with_id(db, project, commit, level, machine, None, now)
}

pub(super) fn propose_with_id(
    db: &mut Store, project: &str, commit: &str, level: &str, machine: &str, id: Option<&str>, now: u64,
) -> Result<Record,String> {
    db.writable()?;
    machines::initialize(&db.conn)?;
    let run = plan_with_id(&db.conn, project, commit, level, machine, id, now)?;
    let target = Target::bind(&db.conn,&run,Role::Build,&remote::encode(&run)?)?;
    db.propose(run,json!(target),now,now.saturating_add(remote::EXPIRY))
}

pub(super) fn plan(
    db: &rusqlite::Connection, project: &str, commit: &str, level: &str, machine: &str, now: u64,
) -> Result<Run, String> {
    plan_with_id(db, project, commit, level, machine, None, now)
}

pub(super) fn plan_with_id(
    db: &rusqlite::Connection, project: &str, commit: &str, level: &str, machine: &str, id: Option<&str>, now: u64,
) -> Result<Run, String> {
    if !matches!(level, "full" | "release" | windows_release::RECIPE | delivery::RECIPE) || matches!(machine, "aqui" | "aquí") {
        return Err("elige full, release, release-windows o deliver y un equipo Linux registrado; no se usará este PC".into());
    }
    let expires = now.saturating_add(remote::EXPIRY);
    let id = id.map_or_else(|| uuid::Uuid::new_v4().simple().to_string(), str::to_owned);
    let limits = Limits { time_secs: 9000, idle_secs: Some(900), log_mb: 64, recheck_secs: None };
    let queue_ms = queue_wait_ms(db, machine);
    let usual = expires.saturating_add(limits.time_secs * 1000).saturating_add(queue_ms);
    let permit = Permit {
        version:1, run:id.clone(), limits:limits.clone(), retries:RetryBudget::default(),
        effects:Effects::None,
        deadline_ms:remote::deadline(db, machine, now, usual, remote::BUILD_MIN_USEFUL_MINS)?,
    };
    let recipe = Recipe {
        recipe:1, name:level.into(), title:format!("Aether Linux · {level}"),
        kind:RecipeKind::Task, source:Some(RecipeSource::Project),
        steps:vec![Step {
            run:vec!["node".into(),"scripts/verify.mjs".into(),level.into()],
            cwd:".".into(), name:None, tests:matches!(level, "full" | delivery::RECIPE),
        }],
        limits, retry:RetryBudget::default(), effects:Effects::None, recheck:None, outputs:vec![],
    };
    Run::new(id,project,commit,machine,"pc",recipe,permit)
}

pub(super) fn target(r: &Record) -> Result<Target,String> {
    let run = &r.plan.run;
    let target: Target = serde_json::from_value(r.plan.route.clone()).map_err(|_| INVALID)?;
    if target.role != Role::Build || target.machine != run.destination
        || !matches!(run.recipe.name.as_str(), "full" | "release" | windows_release::RECIPE | delivery::RECIPE)
        || target.wire_sha != aether_run::sha256(remote::encode(run)?.as_bytes()) {
        return Err(INVALID.into());
    }
    Ok(target)
}

pub(super) fn bound_target(r: &Record) -> Result<Target, String> {
    target(r)?.approved(r)
}

pub(super) fn idle_limited(run: &Run) -> bool {
    run.recipe.limits.idle_secs == Some(900) && run.permit.limits.idle_secs == Some(900)
}

pub(super) fn idle_timeout(record: &Record) -> bool {
    record.outcome == Some(Outcome::Failed)
        && idle_limited(&record.plan.run)
        && record.receipt.as_ref().is_some_and(|v| v["outcome"] == "timed_out" && v.get("exit_code") == Some(&Value::Null))
}

pub(super) fn permit_timeout(record: &Record) -> bool {
    record.outcome == Some(Outcome::Failed)
        && record.receipt.as_ref().is_some_and(|v| v["platform"] == "linux-x64"
            && v["outcome"] == "permit_elapsed" && v.get("exit_code") == Some(&Value::Null))
}

fn refusal(reply: &Value) -> Option<&str> {
    if let Some((reason, _)) = super::controller::denial(reply) { return Some(reason); }
    if reply["ok"] != false { return None; }
    let error = &reply["error"];
    let reason = error["reason"].as_str()?;
    if error["code"] == "denied" && reason.starts_with("build_environment_unavailable: ") {
        return Some("build_environment_unavailable");
    }
    match (error["code"].as_str()?,reason) {
        ("denied","project_not_allowed" | "recipe_not_allowed" | "commit_not_available_locally"
            | "node_disallows_retries_effects_and_unsupported_limits"
            | "worker_not_viable" | "target_volume_below_safe_free_space" | "permit_expired" | "approval_missing_mismatched_or_expired")
        | ("refused","worker_busy" | "cancelled_before_start" | "build_queue_full") => Some(reason),
        _ => None,
    }
}

pub(super) fn execute(
    db: &mut Store, old: &Record, action: Action<'_>, now: impl Fn() -> u64,
    request: impl Fn(&Path,&Machine,&Value) -> Result<Value,String>,
) -> Result<Record,String> {
    let target = target(old)?;
    let wire = remote::encode(&old.plan.run)?;
    let response = remote::send(db,old,&target,&wire,action,&now,&request)?;
    let r = &response.record;
    if response.blocked {
        db.observe(r,Observation::Unknown,now())?;
        return Err("SSH rechazó la clave del servidor. Equipo bloqueado; no repitas la ejecución. Revisa /equipos.".into());
    }
    let reply = response.value.unwrap_or_default();
    if matches!(action,Action::Start(_)) {
        if let Some(reason) = refusal(&reply) {
            return db.observe(r,Observation::Finished(Outcome::Refused,&json!({"reason":reason})),now());
        }
    }
    let result = &reply["result"];
    // A cancel ack and an absent attempt are not termination receipts.
    if reply["ok"] != true || result["run"] != r.id() || result["attempt"] != 1 {
        return db.observe(r,Observation::Unknown,now());
    }
    let state = result["state"].as_str().unwrap_or_default();
    if matches!(action,Action::Start(_)) && state == "accepted"
        && result.get("spec_sha").is_none() && result.get("epoch").is_none() {
        return db.observe(r,Observation::Active(r.id()),now());
    }
    let tombstone = r.stop_requested && state == "ended" && result["outcome"] == "refused"
        && result.get("spec_sha") == Some(&Value::Null);
    if result["epoch"] != r.plan.run.epoch || (!tombstone && result["spec_sha"] != target.wire_sha) {
        return db.observe(r,Observation::Unknown,now());
    }
    if state == "queued" && result["outcome"].is_null() {
        if let (Some(position), Some(active), Some(max)) = (
            result["queue_position"].as_u64().filter(|p| *p >= 1 && *p <= 1024),
            result["active_builds"].as_u64().filter(|a| *a <= 1024),
            result["max_builds"].as_u64().filter(|m| *m >= 1 && *m <= 1024),
        ) {
            let observation = json!({
                "state": "queued",
                "queue_position": position,
                "active_builds": active,
                "max_builds": max,
            });
            return db.observe(r, Observation::Progress(r.id(), &observation), now());
        }
        return db.observe(r, Observation::Unknown, now());
    }
    if matches!(state,"accepted" | "running" | "offered" | "stopping") && result["outcome"].is_null() {
        let mut observation = json!({"state":state});
        if let Some(detail) = validated_progress(result, r, state) {
            observation["progress"] = detail;
        }
        return db.observe(r,Observation::Progress(r.id(),&observation),now());
    }
    let code = result["exit_code"].as_i64();
    let outcome = match (state,result["outcome"].as_str()) {
        ("ended",Some("ok")) if code == Some(0) => Outcome::Passed,
        ("ended",Some("failed")) if code != Some(0) => Outcome::Failed,
        ("ended",Some("timed_out")) if idle_limited(&r.plan.run)
            && result.get("exit_code") == Some(&Value::Null) => Outcome::Failed,
        ("ended",Some("permit_elapsed")) if result.get("exit_code") == Some(&Value::Null) => Outcome::Failed,
        ("ended",Some("refused")) if r.stop_requested => Outcome::Cancelled,
        ("ended",Some("refused")) => Outcome::Refused,
        ("ended",Some("lost")) => Outcome::Incomplete,
        _ => return db.observe(r,Observation::Unknown,now()),
    };
    // Persist only typed facts. In particular, a successful release command
    // does not prove its files arrived or those binaries were executed.
    let receipt = json!({
        "run":r.id(),"attempt":1,"epoch":r.plan.run.epoch,"spec_sha":result["spec_sha"],
        "state":"ended","outcome":result["outcome"],"exit_code":code,"platform":"linux-x64",
        "recipe":r.plan.run.recipe.name,"tested_on":false,
        "active_secs":result["active_secs"].as_u64().filter(|s| *s>0 && *s<=r.plan.run.permit.limits.time_secs),
    });
    remote::finish(db,r,outcome,&receipt,now())
}

fn validated_progress(result: &Value, record: &Record, state: &str) -> Option<Value> {
    if !matches!(state,"running" | "stopping") { return None; }
    let recipe = record.plan.run.recipe.name.as_str();
    let raw = result.get("progress")?;
    let step = raw.get("step")?.as_str()?;
    let cargo_step = matches!(step,"cargo_fetch_0" | "cargo_fetch_1" | "cargo_fetch_2" | "cargo_fetch_3" | "cargo_fetch_4");
    let allowed_step = match recipe {
        "full" => matches!(step, "full_loopback_probe" | "npm_install" | "verify_full") || cargo_step,
        "release" => cargo_step || step == "verify_release",
        windows_release::RECIPE => cargo_step || step == "verify_release_windows",
        delivery::RECIPE => {
            matches!(
                step,
                "full_loopback_probe"
                    | "npm_install"
                    | "verify_full"
                    | "clean_debug"
                    | "verify_release"
                    | "verify_release_windows"
            ) || cargo_step
        }
        _ => false,
    };
    let max_bytes = u64::from(record.plan.run.permit.limits.log_mb.min(record.plan.run.recipe.limits.log_mb)) * 1024 * 1024;
    let log_bytes = raw.get("log_bytes")?.as_u64()?;
    let capped = raw.get("capped")?.as_bool()?;
    let silence_value = raw.get("silence_secs")?;
    let silence_secs = if silence_value.is_null() { None } else { Some(silence_value.as_u64()?) };
    if !allowed_step || log_bytes > max_bytes || silence_secs.is_some_and(|seconds| seconds > 9000)
        || capped != (max_bytes == 0 || log_bytes >= max_bytes) || ((capped || log_bytes == 0) && silence_secs.is_some()) { return None; }
    Some(json!({"step":step,"log_bytes":log_bytes,"capped":capped,"silence_secs":silence_secs}))
}

/// The typed progress of the last authenticated answer about an open build.
/// No older-node, malformed, or non-build record is rendered as activity detail.
fn progress(record: &Record) -> Option<&Value> {
    if record.phase != Phase::Active || record.stop_requested || record.outcome.is_some()
        || !matches!(record.plan.run.recipe.name.as_str(),"full" | "release" | windows_release::RECIPE | delivery::RECIPE) { return None; }
    let receipt = record.receipt.as_ref()?;
    let state = receipt.get("state")?.as_str()?;
    if !matches!(state,"running" | "stopping") { return None; }
    validated_progress(receipt, record, state)?;
    receipt.get("progress")
}

/// Queue position of an open Linux build when its machine last reported it waiting in FIFO order.
pub(super) fn queue_label(record: &Record) -> Option<String> {
    if record.phase != Phase::Active || record.stop_requested || record.outcome.is_some()
        || !matches!(record.plan.run.recipe.name.as_str(), "full" | "release" | windows_release::RECIPE | delivery::RECIPE)
    {
        return None;
    }
    let receipt = record.receipt.as_ref()?;
    if receipt.get("state")?.as_str()? != "queued" {
        return None;
    }
    let pos = receipt.get("queue_position")?.as_u64().filter(|p| *p >= 1 && *p <= 1024)?;
    let active = receipt.get("active_builds")?.as_u64().filter(|a| *a <= 1024)?;
    let max = receipt.get("max_builds")?.as_u64().filter(|m| *m >= 1 && *m <= 1024)?;
    Some(format!("en cola (posición {pos}, {active}/{max} en curso)"))
}

/// The step an open build was in when its machine last answered.
pub(super) fn step_label(record: &Record) -> Option<&'static str> {
    Some(match progress(record)?.get("step")?.as_str()? {
        "full_loopback_probe" => "Comprobación de red privada",
        "npm_install" => "Instalación offline de npm",
        "cargo_fetch_0" => "Preparación de Cargo (1/5)",
        "cargo_fetch_1" => "Preparación de Cargo (2/5)",
        "cargo_fetch_2" => "Preparación de Cargo (3/5)",
        "cargo_fetch_3" => "Preparación de Cargo (4/5)",
        "cargo_fetch_4" => "Preparación de Cargo (5/5)",
        "verify_full" => "Verificación completa",
        "clean_debug" => "Limpieza de compilación debug",
        "verify_release" => "Verificación de release",
        "verify_release_windows" => "Compilación para Windows x64",
        _ => return None,
    })
}

/// A read-only summary of one authenticated, typed build-progress observation.
pub(super) fn progress_summary(record: &Record) -> Option<String> {
    let (progress, label) = (progress(record)?, step_label(record)?);
    let bytes = progress.get("log_bytes")?.as_u64()?;
    let capped = progress.get("capped")?.as_bool()?;
    let silence = progress.get("silence_secs").and_then(Value::as_u64);
    let silence_text = silence.map_or_else(|| if capped { "silencio desconocido (registro al límite)".into() }
        else { "silencio desconocido".into() },|seconds| format!("{seconds} s sin salida en el momento de la consulta"));
    Some(format!("Paso observado: {label}\nRegistro: {bytes} bytes{}\nActividad: {silence_text}",
        if capped { " (límite alcanzado)" } else { "" }))
}
