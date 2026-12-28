//! GitHub Actions is a single-use executor, not a publication mechanism.
//! Preflight is read-only and runs only after the user names their CLI session.
use super::{
    source::{sha, GithubSource},
    store::{Observation, Phase, Record, Store},
};
use crate::aether::{cloud::github_api_args, workspace::Runner};
use aether_run::{sha256, Effects, Permit, Recipe, RetryBudget, Run};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

#[cfg(test)]
mod tests;
mod reconcile;
mod collection;
pub(super) mod copies;
pub(super) use collection::{close_incomplete, refresh, Report, Request};
use reconcile::resolve;
pub(super) use reconcile::{cancel, run_title, Remote};

const WORKFLOW: &str = "aether-compute.yml";
const WORKFLOW_PATH: &str = ".github/workflows/aether-compute.yml";
const CONTROL_FILES: [(&str, &str); 4] = [
    (WORKFLOW_PATH, include_str!("../../../../.github/workflows/aether-compute.yml")),
    (".github/aether-compute/runner.mjs", include_str!("../../../../.github/aether-compute/runner.mjs")),
    (".github/aether-compute/runner.test.mjs", include_str!("../../../../.github/aether-compute/runner.test.mjs")),
    ("scripts/check-glibc.mjs", include_str!("../../../../scripts/check-glibc.mjs")),
];
const MISMATCH: &str = "GitHub no devolvió datos completos de la cuenta, el destino y el flujo aprobados";
const CONTROL: &str = "el flujo de Compute no está activo o no coincide con esta versión en la rama predeterminada protegida; revisa su instalación antes de confirmar";
const MOVED: &str = "el commit o la referencia publicada ya no coincide; no se enviará nada. Revisa origin y prepara otra propuesta, por ejemplo /compilar full <SHA> en github desde <rama>";
const ACCOUNT: &str = "la sesión de gh no coincide con la cuenta autorizada";
const GATE: &str = "indica tu usuario de gh y confirma «sin-pago» o «bloqueo-cero»; el saldo disponible no autoriza cargos";
const EXPIRED: &str = "la propuesta cambió, venció o ya se envió; consulta su estado";
pub(super) const DESTINATION: &str = "github";
pub(super) const PREVIEW_MS: u64 = 15 * 60 * 1000;

// Normalize checkout line endings but do not forgive any other change to the control code.
fn contents(text: &str) -> String { text.replace("\r\n", "\n").trim_end_matches('\n').to_owned() }

pub(super) fn control_digest() -> String {
    let files: String = CONTROL_FILES.iter().map(|(_, text)| sha256(contents(text).as_bytes())).collect();
    sha256(files.as_bytes())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Route {
    workflow_v1: String,
    source: GithubSource,
}

pub(super) fn source(record: &Record) -> Result<GithubSource, String> {
    let route = route(record)?;
    Ok(route.source)
}

fn route(record: &Record) -> Result<Route, String> {
    let route: Route = serde_json::from_value(record.plan.route.clone()).map_err(|_| MISMATCH)?;
    if record.plan.run.destination != DESTINATION { return Err(MISMATCH.into()); }
    route.source.validate()?;
    Ok(route)
}

fn recipe() -> Result<Recipe, String> {
    Recipe::parse(r#"{"recipe":1,"name":"full","title":"Windows x64 + Linux x64","kind":"task",
        "source":"project","steps":[{"run":["node","scripts/verify.mjs","full"],"cwd":".","tests":true},
        {"run":["node","scripts/verify.mjs","release"],"cwd":"."}],
        "limits":{"timeSecs":9000,"logMb":64},"effects":"none"}"#)
}

pub(super) fn propose(
    store: &mut Store, project: &str, commit: &str, source: &GithubSource, now: u64,
) -> Result<Record, String> {
    source.validate()?;
    let id = uuid::Uuid::new_v4().simple().to_string();
    let recipe = recipe()?;
    let permit = Permit {
        version: 1, run: id.clone(), limits: recipe.limits.clone(), retries: RetryBudget::default(),
        effects: Effects::None, deadline_ms: now.saturating_add(PREVIEW_MS + 9_000_000),
    };
    let run = Run::new(id, project, commit, DESTINATION, "pc", recipe, permit)?;
    let route = Route { source: source.clone(), workflow_v1: control_digest() };
    store.propose(run, serde_json::to_value(route).map_err(|_| MISMATCH)?, now, now.saturating_add(PREVIEW_MS))
}

fn login_ok(login: &str) -> bool {
    (1..=39).contains(&login.len()) && !login.starts_with('-') && !login.ends_with('-')
        && login.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn guard_ok(guard: &str) -> bool { matches!(guard, "sin-pago" | "bloqueo-cero") }

fn number(value: &Value, field: &str) -> Result<u64, String> {
    value[field].as_u64().filter(|n| *n > 0).ok_or_else(|| MISMATCH.into())
}

fn positive(text: &str) -> Result<u64, String> {
    text.parse::<u64>().ok().filter(|n| *n > 0 && n.to_string() == text).ok_or_else(|| MISMATCH.into())
}

/// Only identifiers and the user's zero-charge declaration. Never a token.
#[derive(Debug, PartialEq, Eq)]
struct Account {
    login: String,
    user: u64,
    repo: u64,
    workflow: u64,
    guard: String,
}

impl Account {
    fn encode(&self) -> String {
        format!("{}:{}:{}:{}:{}", self.login, self.user, self.repo, self.workflow, self.guard)
    }

    fn parse(raw: &str) -> Result<Self, String> {
        let fields: Vec<_> = raw.split(':').collect();
        let [login, user, repo, workflow, guard] = fields.as_slice() else { return Err(ACCOUNT.into()) };
        if !login_ok(login) || !guard_ok(guard) { return Err(ACCOUNT.into()); }
        Ok(Self { login: login.to_string(), user: positive(user)?, repo: positive(repo)?,
            workflow: positive(workflow)?, guard: guard.to_string() })
    }
}

pub(super) fn saved_actor(raw: &str) -> Result<(String, String), String> {
    let actor = Account::parse(raw)?;
    Ok((actor.login, actor.guard))
}

struct Client<'a> {
    runner: &'a dyn Runner,
    dir: &'a Path,
    src: &'a GithubSource,
}

impl Client<'_> {
    fn api(&self, method: &str, route: &str, args: &[String]) -> Result<String, String> {
        let args = github_api_args(&self.src.slug, method, route, args);
        match self.runner.run_saved_gh(&args, self.dir) {
            Ok((0, output)) => Ok(output),
            _ => Err("GitHub no respondió. Revisa la sesión guardada de gh sin reenviar la petición".into()),
        }
    }

    fn get(&self, route: &str, jq: &str) -> Result<Value, String> {
        let body = self.api("GET", route, &["--jq".into(), jq.into()])?;
        serde_json::from_str(&body).map_err(|_| MISMATCH.into())
    }

    fn user(&self, login: &str) -> Result<u64, String> {
        let user = self.get("user", "{login,id}")?;
        if !user["login"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(login)) { return Err(ACCOUNT.into()); }
        number(&user, "id")
    }

    fn repository(&self, launching: bool) -> Result<u64, String> {
        let repo = self.get("", "{id,full_name,default_branch,private,visibility,archived,disabled}")?;
        if !repo["full_name"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(&self.src.slug))
            || (launching && (repo["default_branch"] != self.src.default
                || repo["archived"] != false || repo["disabled"] != false)) {
            return Err(MISMATCH.into());
        }
        // The billing declaration does not authorize public or enterprise-wide
        // logs. Keep recovery and cancellation available for an existing run.
        if launching && (repo["private"] != true || repo["visibility"] != "private") {
            return Err("GitHub no confirmó un repositorio privado; no se inició la validación".into());
        }
        number(&repo, "id")
    }

    fn check_commit(&self, commit: &str) -> Result<(), String> {
        if !sha(commit) { return Err(MOVED.into()); }
        let branch = self.get(&format!("branches/{}", self.src.branch), "{name,sha:.commit.sha}")?;
        if branch["name"] != self.src.branch || branch["sha"] != self.src.tip { return Err(MOVED.into()); }
        if self.src.tip != commit {
            let compare = self.get(&format!("compare/{commit}...{}", self.src.tip), "{status,base:.merge_base_commit.sha}")?;
            if compare["status"] != "ahead" || compare["base"] != commit { return Err(MOVED.into()); }
        }
        Ok(())
    }

    fn preflight(&self, commit: &str, login: &str, guard: &str) -> Result<Account, String> {
        if !login_ok(login) || !guard_ok(guard) { return Err(GATE.into()); }
        let user = self.user(login)?;
        let repo = self.repository(true)?;
        let workflow = self.get(&format!("actions/workflows/{WORKFLOW}"), "{id,path,state}").map_err(|_| CONTROL)?;
        if workflow["path"] != WORKFLOW_PATH || workflow["state"] != "active" { return Err(CONTROL.into()); }
        let branch = self.get(&format!("branches/{}", self.src.default), "{name,protected,sha:.commit.sha}")?;
        if branch["name"] != self.src.default || branch["protected"] != true || branch["sha"] != self.src.control {
            return Err(CONTROL.into());
        }
        self.check_commit(commit)?;
        for (path, expected) in CONTROL_FILES {
            let raw = self.api("GET", &format!("contents/{path}?ref={}", self.src.control),
                &["-H".into(), "Accept: application/vnd.github.raw+json".into()]).map_err(|_| CONTROL)?;
            if contents(&raw) != contents(expected) { return Err(CONTROL.into()); }
        }
        if self.user(login)? != user { return Err(ACCOUNT.into()); }
        Ok(Account { login: login.into(), repo, user, workflow: number(&workflow, "id")?, guard: guard.into() })
    }

    fn dispatch(&self, offer: &Record) -> Result<u64, String> {
        let mut args = Vec::new();
        for (key, value) in [
            ("ref", self.src.default.as_str()), ("inputs[attempt]", "1"), ("inputs[run]", offer.id()),
            ("inputs[commit]", &offer.plan.run.source_sha), ("inputs[spec_sha]", &offer.digest),
            ("inputs[control]", &self.src.control),
        ] {
            args.extend(["--raw-field".to_string(), format!("{key}={value}")]);
        }
        let body = self.api("POST", &format!("actions/workflows/{WORKFLOW}/dispatches"), &args)?;
        number(&serde_json::from_str(&body).map_err(|_| MISMATCH)?, "workflow_run_id")
    }
}

fn current_proposal(
    store: &Store, preview: &Record, challenge: &str, now: u64,
) -> Result<(Record, Route), String> {
    let p = store.lookup(&preview.plan.run.project, preview.id())?;
    if p.phase != Phase::Proposed || p.digest != preview.digest || p.challenge() != challenge
        || p.revision != preview.revision || p.plan.expires_ms <= now || p.stop_requested {
        return Err(EXPIRED.into());
    }
    let route = route(&p)?;
    if route.workflow_v1 != control_digest() || p.plan.run.recipe != recipe()? { return Err(CONTROL.into()); }
    Ok((p, route))
}

/// Read-only live check for one exact, still-current GitHub proposal. It never claims the offer.
pub(super) fn preflight_check(
    runner: &dyn Runner, store: &Store, preview: &Record, challenge: &str, login: &str, guard: &str,
    now: impl Fn() -> u64,
) -> Result<String, String> {
    let (p, route) = current_proposal(store, preview, challenge, now())?;
    let client = Client { runner, dir: &store.dir, src: &route.source };
    let account = client.preflight(&p.plan.run.source_sha, login, guard)?;

    // GitHub reads can take time. Never report a check for a proposal that changed while they ran.
    let (latest, _) = current_proposal(store, &p, challenge, now())?;
    let source = &route.source;
    let tip = if source.tip == latest.plan.run.source_sha {
        format!("Rama publicada {}: {} (coincide con el candidato)", source.branch, source.tip)
    } else {
        format!("Rama publicada {}: {} (punta distinta del candidato)", source.branch, source.tip)
    };
    Ok(format!(
        "Comprobación GitHub en vivo · solo lectura\nCuenta observada: {}\nDestino observado privado: {}\nCandidato: {}\n{}\nControl: {} · {}\nNo se verificó la facturación. No se inició nada; el lanzamiento real repetirá las comprobaciones.",
        account.login, source.slug, latest.plan.run.source_sha, tip, source.default, source.control,
    ))
}

pub(super) fn launch(
    runner: &dyn Runner, store: &mut Store, preview: &Record, challenge: &str, login: &str, guard: &str,
    now: impl Fn() -> u64,
) -> Result<Record, String> {
    store.writable()?;
    let (p, route) = current_proposal(store, preview, challenge, now())?;
    let dir = store.dir.clone();
    let client = Client { runner, dir: &dir, src: &route.source };
    let account = client.preflight(&p.plan.run.source_sha, login, guard)?;
    let offer = store.claim(&p, challenge, &account.encode(), now())?;
    // No other transition authorizes this POST. Even a malformed success could mean
    // GitHub accepted it; missing evidence must be reconciled, never retried.
    let id = client.dispatch(&offer).ok().map(|id| id.to_string());
    let observed = id.as_deref().map_or(Observation::Unknown, Observation::Active);
    store.observe(&offer, observed, now()).map_err(|_| format!(
        "se reservó el envío {}, pero no pude guardar la respuesta. Usa /compilar actualizar {}; no lo vuelvas a lanzar",
        offer.id(), offer.id()))
}
