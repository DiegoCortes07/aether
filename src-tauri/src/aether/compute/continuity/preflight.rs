//! Explicit, read-only readiness query for an unlaunched proposal.

#[cfg(test)]
mod tests;

use super::{remote, Checkout, Store, Transport, workspace, route};
use super::machines::Role;
use aether_run::agent::{profile_name, PROFILE_CODEX};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const INVALID: &str = "la comprobación no coincide con la propuesta; no se envió la tarea";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
struct Query {
    run: String,
    attempt: u32,
    epoch: u64,
    project: String,
    source_sha: String,
    session_alias: String,
    codex_version: String,
    model: String,
    /// Left out for Codex, the only agent an older node knows.
    #[serde(skip_serializing_if = "Option::is_none")]
    profile: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    run: String,
    attempt: u32,
    epoch: u64,
    machine: String,
    project: String,
    source_sha: String,
    session_alias: String,
    codex_version: String,
    model: String,
    #[serde(default)]
    profile: Option<String>,
    systemd: bool,
    codex: bool,
    source: bool,
    busy: bool,
}

impl Report {
    fn parse(value: Value, query: &Query, machine: &str) -> Result<Self,String> {
        let report: Self = serde_json::from_value(value).map_err(|_| INVALID)?;
        if report.run != query.run || report.attempt != query.attempt || report.epoch != query.epoch
            || report.machine != machine || report.project != query.project || report.source_sha != query.source_sha
            || report.session_alias != query.session_alias || report.codex_version != query.codex_version
            || report.model != query.model || report.profile != query.profile
        { return Err(INVALID.into()); }
        Ok(report)
    }

    fn display(&self, id: &str, challenge: &str, user: &str) -> String {
        let agent = self.profile.as_deref().and_then(profile_name).unwrap_or("Codex");
        let status = |value| if value { "disponible" } else { "no disponible" };
        let mut result = format!(
            "Comprobación explícita · propuesta {id}\nEquipo {} · proyecto {} · commit {}\n{agent} · sesión {} · modelo {} · versión {}\nsystemd: {} · versión de {agent}: {} · commit en el equipo: {} · agente ocupado: {}\nEsta consulta no envió el resumen ni inició, aprobó o reservó trabajo. No comprueba la cuenta ni el saldo.",
            self.machine, self.project, self.source_sha, self.session_alias, self.model, self.codex_version,
            status(self.systemd), status(self.codex), status(self.source), if self.busy { "sí" } else { "no" }
        );
        if self.systemd && self.codex && self.source && !self.busy {
            result.push_str(&format!("\nSi todo coincide, confirmación separada: /llevar confirmar {id} {challenge} {user} {} sin-pago", self.session_alias));
        } else {
            result.push_str("\nHay requisitos sin confirmar. Revisa el equipo antes de continuar.");
        }
        result
    }
}

pub(super) fn command(
    db: &mut Store, repo: &Checkout<'_>, project: &str, words: &[&str], now: &dyn Fn() -> u64,
    request: &Transport<'_>,
) -> Result<String,String> {
    let ["comprobar", id, challenge, user, alias, "sin-pago"] = words else { return Err(super::HELP.into()); };
    db.writable()?; // A rejected pin must block the host, not just fail this query.
    let r = db.lookup(project, id)?;
    let at = now();
    if r.phase != super::Phase::Proposed || r.challenge() != *challenge || at < r.created_ms || at >= r.plan.expires_ms {
        return Err(INVALID.into());
    }
    let (saved, wire) = route(&r)?;
    let profile = saved.target.profile.as_ref().ok_or(INVALID)?;
    if saved.target.role != Role::Agent || *user != saved.target.user || *alias != profile.session_alias
        || saved.workspace != workspace(repo) || saved.target.wire_sha != super::sha256(wire.as_bytes())
    { return Err(INVALID.into()); }
    repo.select(Some(&r.plan.run.source_sha))?;
    if let Some(origin) = &saved.continuation {
        super::continuation::recheck(db, repo, &r, &saved.target, origin)?;
    }
    let current = remote::Target::bind(&db.conn, &r.plan.run, Role::Agent, &wire).map_err(|_| INVALID)?;
    if current != saved.target { return Err(INVALID.into()); }
    let machine = current.current(&db.conn,&r.plan.run).map_err(|_| INVALID)?;
    let query = Query {
        run:r.id().to_owned(), attempt:1, epoch:r.plan.run.epoch, project:r.plan.run.project.clone(),
        source_sha:r.plan.run.source_sha.clone(), session_alias:profile.session_alias.clone(),
        codex_version:profile.codex_version.clone(), model:profile.model.clone(),
        profile:r.agent().filter(|id| *id != PROFILE_CODEX).map(str::to_owned),
    };
    let mut body = serde_json::to_value(&query).map_err(|_| INVALID)?;
    body["v"] = json!(1); body["rid"] = json!(next_rid()); body["op"] = json!("agent_preflight");
    let rid = body["rid"].as_u64().ok_or(INVALID)?;
    let reply = match request(&db.dir, &machine, &body) {
        Ok(response) if response["rid"].as_u64() == Some(rid) => response,
        Err(e) if e.starts_with("host_key_rejected:") => {
            super::machines::block_pin(&db.conn, &machine.id, machine.revision, now())?;
            return Err("SSH rechazó la huella. Equipo bloqueado: revisa /equipos.".into());
        }
        _ => return Err("El equipo no respondió de forma verificable; no se cambió la propuesta.".into()),
    };
    if let Some((_,reason)) = super::super::controller::denial(&reply) { return Err(reason.into()); }
    if reply["ok"] != true
        || !reply.as_object().is_some_and(|o| o.len() == 3 && o.contains_key("result"))
    { return Err("respuesta de comprobación inválida; no se cambió la propuesta".into()); }
    let mut report = Report::parse(reply["result"].clone(),&query,&machine.id)?;

    // Recheck proposal/challenge/profile/pin/window/expiry after transport.
    let latest = db.lookup(project, r.id())?;
    let received = now();
    if latest.revision != r.revision || latest.digest != r.digest || latest.challenge() != *challenge
        || latest.phase != super::Phase::Proposed || received < at || received >= latest.plan.expires_ms
    { return Err(INVALID.into()); }
    let (again, again_wire) = route(&latest)?;
    if again.target != saved.target || again_wire != wire || remote::Target::bind(&db.conn,&latest.plan.run,Role::Agent,&again_wire).as_ref() != Ok(&saved.target) {
        return Err(INVALID.into());
    }
    report.busy |= current.busy(&db.conn)?;
    Ok(report.display(r.id(), challenge, user))
}

fn next_rid() -> u64 {
    use std::sync::atomic::{AtomicU64,Ordering};
    static RID: AtomicU64 = AtomicU64::new(1);
    RID.fetch_add(1,Ordering::Relaxed)
}
