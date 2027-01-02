//! What a finished job leaves in this PC: the work of an agent in a branch of its own, the files of a build, or the
//! reason why there is nothing. Whatever an agent or a tool wrote is quoted; it is never told as a fact.
use super::{delivery, suspension, Io};
use crate::{
    aether::{background::elapsed, dispatch::worktree, workspace::Runner},
    assistant::{clean, redact},
    terminal::protocol::strip_ansi,
};
use crate::aether::compute::{
    compile::storage, continuity::{self, Query}, controller, loss, node, private, quarantine,
    results::{self, Brought}, source::Checkout, store::{Outcome, Record, Store}, transfers::{self, Copy},
};
use aether_run::{auth::classify_auth_error, windows_release};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{io::Write, path::{Path, PathBuf}, time::Duration};

#[cfg(test)]
mod tests;
mod snapshot;
mod visit;
pub(in crate::aether::compute) use snapshot::pickup;
pub(in crate::aether::compute) use visit::{visit, visited};

/// Left next to the received result once it is in a branch.
const MARK: &str = "delivered.json";
const RETRY: Duration = Duration::from_secs(10);
/// How much the model reads of what a job wrote.
const OUTPUT_LINES: usize = 40;
const OUTPUT_LINE_CHARS: usize = 300;
/// Bounds for redacted multi-line stderr surfaced in failure reports.
const STDERR_LINES: usize = 8;
const STDERR_LINE_CHARS: usize = 240;
const STDERR_CHARS: usize = 1200;

#[derive(Serialize, Deserialize)]
struct Mark {
    branch: String, path: PathBuf, slug: String, source: Option<String>,
    // Old deliveries without a pinned commit can be recalled but never advanced.
    tip: Option<String>,
}

impl Mark {
    fn new(plan: &worktree::Plan, tip: String) -> Self {
        Self { branch: plan.branch.clone(), path: plan.path.clone(), slug: plan.slug.clone(),
            source: plan.source_branch.clone(), tip: Some(tip) }
    }

    fn plan(&self, repo: &Checkout<'_>, r: &Record) -> worktree::Plan {
        worktree::Plan {
            repo: repo.root.into(), path: self.path.clone(), branch: self.branch.clone(), slug: self.slug.clone(),
            commit_base: r.plan.run.source_sha.clone(), source_branch: self.source.clone(), folder_reason: None,
        }
    }
}

pub(in crate::aether::compute) struct Report {
    /// A fresh launch proposal after a power cycle. Never publish the handoff as a status line.
    pub resume: Option<Box<super::chat::ResumeLaunch>>,
    pub ok: bool,
    pub text: String,
    pub landed: Option<Landed>,
    /// The end of what the job wrote, for the model that goes on from here (`Aether::arrive`); it may be empty. `None`
    /// when the person stopped the job: there is nothing to go on with.
    pub output: Option<String>,
}

/// The work of an agent in a branch and a folder of its own, that nobody merged.
pub(in crate::aether::compute) struct Landed {
    pub plan: worktree::Plan,
    pub profile: &'static str,
    pub task: String,
}

impl Report {
    pub(super) fn new(ok: bool, text: String) -> Self { Self { ok, text, landed: None, resume: None, output: Some(String::new()) } }
}

/// `branch` is the one the folder had when the job was asked for. `lost` says that Aether closed the job because its
/// machine no longer knew it, not because someone cancelled it.
pub(in crate::aether::compute) fn report(
    db: &Store, repo: &Checkout<'_>, r: &Record, branch: Option<&str>, lost: bool, io: &Io<'_>,
) -> Result<Report, String> {
    let mut report = if r.agent().is_some() { agent(db, repo, r, branch, lost, io)? } else { build(db, r, lost, io)? };
    if !lost && (r.stop_requested || r.outcome == Some(Outcome::Cancelled) || loss::closed_by_user(r)) { report.output = None; }
    Ok(report)
}

fn agent(db: &Store, repo: &Checkout<'_>, r: &Record, branch: Option<&str>, lost: bool, io: &Io<'_>) -> Result<Report, String> {
    let who = r.agent_name();
    if r.outcome == Some(Outcome::Passed) && r.stop_requested {
        return Ok(Report::new(false, format!("{who} terminó en la nube justo cuando se canceló, y de un encargo cancelado no se trae nada.")));
    }
    let partial = r.outcome == Some(Outcome::Incomplete) && suspension::target(db, r).is_ok();
    if r.outcome != Some(Outcome::Passed) && !partial {
        let last = if r.outcome == Some(Outcome::Failed) { again(io, || words(db, r, io)) } else { words(db, r, io) };
        // Bounded provider/CLI auth diagnostics are actionable evidence, never authority to loop on
        // broken credentials. Keep all 5 providers' auth failures out of automatic continuation.
        let auth_failed = !lost && !r.stop_requested && !loss::closed_by_user(r)
            && r.outcome == Some(Outcome::Failed) && !is_permit_timeout(r) && !node::idle_timeout(r)
            && last.as_ref().is_ok_and(|ans| {
                let primary = if ans.error { ans.whole.as_str() } else { "" };
                ans.error_kind.as_deref() == Some("auth")
                    || ((ans.error || ans.stderr.is_some())
                        && classify_auth_error(primary, ans.stderr.as_deref()))
            });
        // A wrapper can translate a signal to 128 + signal, but an ordinary exit can have the same code.
        // Keep that distinction in both the user's report and the continuation, even after a provider message.
        let observed_signal = last.as_ref().ok().and_then(|ans| ans.signal.clone());
        let hint = if !lost && !r.stop_requested && r.outcome == Some(Outcome::Failed)
            && observed_signal.is_none()
            && r.receipt.as_ref().is_some_and(|v| v["reason"] == "agent_failed" && v["exit_code"] == 153)
        {
            "\nCódigo de salida: 153. En Linux es compatible con SIGXFSZ (límite de tamaño por archivo), pero no confirma la causa ni identifica el archivo."
        } else { "" };
        let why = match &last {
            Ok(ans) if (ans.error && !ans.quote.is_empty()) || ans.stderr.is_some() => None,
            Ok(_) => Some("el agente no dejó ningún mensaje de error"),
            Err(_) => Some("la máquina no entregó su último mensaje; cuando responda, pide el resultado otra vez"),
        };
        let missing = why.map(|why| if hint.is_empty() { unread(r, lost, why) }
            else { format!("\nNo pude leer el motivo: {why}.") }).unwrap_or_default();
        let ans = last.unwrap_or_default();
        let stderr_block = ans
            .stderr
            .as_deref()
            .map(|raw| format_stderr_block(raw, ans.stderr_cut))
            .unwrap_or_default();
        let signal_line = ans
            .signal
            .as_deref()
            .filter(|sig| !ans.whole.contains(sig))
            .map(|sig| format!("\nSeñal observada: {sig}."))
            .unwrap_or_default();
        if auth_failed {
            let code = r.receipt.as_ref().and_then(|v| v["exit_code"].as_i64())
                .map(|code| format!("Código de salida: {code}."))
                .unwrap_or_else(|| "No hay código de salida reportado.".into());
            let machine = &r.plan.run.destination;
            let profile = r.agent().unwrap_or("agy");
            return Ok(Report {
                output: None,
                ..Report::new(false, format!(
                    "{who} no terminó en la nube: {}.{}{stderr_block}{signal_line}{hint}\nTrabajo {:.12} en «{machine}». {code} La autenticación falló o agotó el tiempo de espera. Comprueba la sesión de la CLI en la VM o inicia sesión guiada con cloud_machine(action=\"auth_login\", agent=\"{profile}\", machine=\"{machine}\"). No lo reintentaré automáticamente.",
                    failure(r, lost), ans.quote, r.id(),
                ))
            });
        }
        let identifier = why.map(|_| format!("\nIdentificador del trabajo: {:.12}.", r.id())).unwrap_or_default();
        let mut model_tail = format!("{}\n{}{hint}", steps(r, io), ans.whole);
        if let Some(raw_err) = ans.stderr.as_deref() {
            model_tail.push('\n');
            model_tail.push_str(raw_err);
        }
        if !signal_line.is_empty() {
            model_tail.push_str(&signal_line);
        }
        return Ok(Report {
            output: Some(last_lines(&model_tail)),
            ..Report::new(false, format!(
                "{who} no terminó en la nube: {}.{}{stderr_block}{signal_line}{missing}{hint}{identifier}",
                failure(r, lost), ans.quote,
            ))
        });
    }
    let _lock = visit::lock(db, r)?;
    if let Some(last) = visit::latest(db, r)? { return last.report(repo, r); }
    (io.say)("trayendo el resultado");
    let brought = again(io, || results::bring(db, repo, r, io.now, io.request))?;
    let how = if partial { format!("{who} agotó su cuota en la nube tras {}. Esto es lo que dejó a medias", took(r)) }
        else { format!("{who} terminó en la nube en {}", took(r)) };
    let AnswerWords { quote: said, whole, .. } = words(db, r, io).unwrap_or_default();
    let done = |ok, text, landed| Report { ok, text, landed, resume: None, output: Some(last_lines(&whole)) };
    let Some(brought) = brought else {
        return Ok(done(!partial, format!("{how}: no cambió ningún archivo.{said}"), None));
    };
    let (task, profile) = (continuity::summary(r)?, r.agent().unwrap_or_default());
    if let Some(mark) = delivered(&brought.dir) {
        let tip = git(repo.runner, repo.root, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{}", mark.branch)]);
        if tip.is_err() {
            return Ok(done(true, format!("{how}. La rama {} donde quedó su trabajo ya no existe; sus cambios siguen en {}.{said}",
                mark.branch, brought.patch.display()), None));
        }
        let plan = worktree::Plan {
            repo: repo.root.into(), path: mark.path, branch: mark.branch, slug: mark.slug, commit_base: brought.bundle.base,
            source_branch: mark.source, folder_reason: None,
        };
        let text = format!("{how}. Su trabajo ya estaba en la rama {}.{said}", plan.branch);
        // Its folder may be gone while the branch stays.
        let landed = worktree::registered(repo.runner, &plan).is_ok().then_some(Landed { plan, profile, task });
        return Ok(done(true, text, landed));
    }
    let plan = land(db, repo, r, &brought, &task, branch)
        .map_err(|why| format!("{how}, pero no pude ponerlo en una rama: {why}. Sus cambios están en {}", brought.patch.display()))?;
    let files = match brought.bundle.files { 1 => "1 archivo".into(), n => format!("{n} archivos") };
    let text = format!("{how}. Cambió {files}, en la rama {} y sin unir a nada.{said}\nPara verlo: /diff {1}. Para unirlo: /merge {1}",
        plan.branch, plan.slug);
    Ok(done(true, text, Some(Landed { plan, profile, task })))
}

/// Formats redacted multi-line stderr without flattening newlines (up to 8 lines / 1200 chars).
fn format_stderr_block(raw: &str, cut: bool) -> String {
    let stripped = strip_ansi(raw.as_bytes()).join("\n");
    let masked = redact(&stripped);
    let non_empty: Vec<&str> = masked
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if non_empty.is_empty() {
        return String::new();
    }
    let mut kept_lines: Vec<String> = Vec::new();
    let mut total_chars = 0usize;
    let mut truncated = cut || non_empty.len() > STDERR_LINES;
    for line in non_empty.iter().rev().take(STDERR_LINES) {
        let sanitized = clean(line, STDERR_LINE_CHARS);
        if sanitized.is_empty() {
            continue;
        }
        let line_chars = sanitized.chars().count();
        if total_chars + line_chars > STDERR_CHARS && !kept_lines.is_empty() {
            truncated = true;
            break;
        }
        total_chars += line_chars + 1;
        kept_lines.push(format!("  {sanitized}"));
    }
    if kept_lines.is_empty() {
        return String::new();
    }
    kept_lines.reverse();
    let suffix = if truncated { " (recortada)" } else { "" };
    format!("\nSalida de error (stderr{suffix}):\n{}", kept_lines.join("\n"))
}

fn build(db: &Store, r: &Record, lost: bool, io: &Io<'_>) -> Result<Report, String> {
    let dual = r.plan.run.recipe.name == delivery::RECIPE;
    let windows = r.plan.run.recipe.name == windows_release::RECIPE;
    let release = dual || windows || r.plan.run.recipe.name == "release";
    let what = if dual { "La entrega dual Linux + Windows x64" } else if windows { "La compilación para Windows x64" } else if release { "La compilación" } else { "La verificación con pruebas" };
    let of = format!("del commit {:.7}", r.plan.run.source_sha);
    if r.outcome != Some(Outcome::Passed) {
        // Only a build that ran has something to show.
        let log = if r.outcome == Some(Outcome::Failed) { again(io, || storage::log(db, r, (io.now)(), io.request)) } else { Ok(String::new()) };
        let why = match &log {
            Ok(log) if !log.trim().is_empty() => wrong(log),
            Ok(_) => unread(r, lost, "su registro está vacío"),
            Err(_) => unread(r, lost, "la máquina no entregó su registro; cuando responda, pide el resultado otra vez"),
        };
        let invite = if lost { String::new() } else { super::repair::invitation(r) };
        return Ok(Report {
            output: Some(last_lines(&log.unwrap_or_default())),
            ..Report::new(false, format!("{what} {of} no terminó bien en la nube: {}.{why}{invite}", failure(r, lost)))
        });
    }
    let done = format!("{what} {of} terminó bien en la nube en {}.", took(r));
    if !release { return Ok(Report::new(true, done)); }
    (io.say)("trayendo los programas compilados");
    let free = |dir: &Path| aether_worktrees::resources::sample(dir).disk_free_mb;
    let whole = again(io, || {
        transfers::collect_with(db, r, r.challenge(), (io.now)(), io.request, free)?;
        if dual {
            let linux_n = transfers::verified_platform_count(db, r, transfers::ArtifactPlatform::Linux)?;
            let win_n = transfers::verified_platform_count(db, r, transfers::ArtifactPlatform::Windows)?;
            if linux_n == transfers::FILES.len() && win_n == transfers::WINDOWS_FILES.len() {
                Ok(())
            } else {
                Err(format!("traje {linux_n}/5 Linux y {win_n}/5 Windows"))
            }
        } else {
            let whole = if windows {
                transfers::verified_windows_count(db, r)?
            } else {
                let copies = transfers::saved_copies(db, r)?;
                copies.iter().flatten().filter(|copy| matches!(copy, Copy::Complete { .. })).count()
            };
            if whole == transfers::FILES.len() { Ok(()) } else {
                Err(format!("traje {whole} de {} programas", transfers::FILES.len()))
            }
        }
    });
    if dual {
        let linux_dir = transfers::directory_for(db, r, transfers::ArtifactPlatform::Linux)?;
        let win_dir = transfers::directory_for(db, r, transfers::ArtifactPlatform::Windows)?;
        return Ok(match whole {
            Ok(()) => Report::new(true, format!(
                "{done} Recibí los 10 ejecutables verificados (5 Linux en {} · 5 Windows en {}). Sin firmar ni probar en Windows.",
                linux_dir.display(), win_dir.display()
            )),
            Err(why) => Report::new(false, format!("{done} Pero {why}. Pide el resultado otra vez para traer lo que falta.")),
        });
    }
    let folder = transfers::directory(db, r)?;
    Ok(match whole {
        Ok(()) if windows => Report::new(true, format!(
            "{done} Recibí los 5 ejecutables en {}. Programa principal: aether-tui.exe. Comprobé el formato y las huellas; no están firmados, instalados ni probados en Windows.",
            folder.display())),
        Ok(()) => Report::new(true, format!("{done} Los {} programas están en {}. Son para Linux y no van firmados.",
            transfers::FILES.len(), folder.display())),
        Err(why) => Report::new(false, format!("{done} Pero {why}. Pide el resultado otra vez para traer lo que falta.")),
    })
}

/// A download that was cut continues where it stayed.
fn again<T>(io: &Io<'_>, mut attempt: impl FnMut() -> Result<T, String>) -> Result<T, String> {
    let mut last = attempt();
    for _ in 0..2 {
        if last.is_ok() || !(io.wait)(RETRY) { break; }
        last = attempt();
    }
    last
}

fn took(r: &Record) -> String {
    let worked = r.receipt.as_ref().and_then(|v| v["active_secs"].as_u64()).map(|secs| secs * 1000);
    elapsed(worked.unwrap_or_else(|| r.changed_ms.saturating_sub(r.created_ms)))
}

fn is_permit_timeout(r: &Record) -> bool {
    node::permit_timeout(r) || continuity::permit_timeout(r)
}

pub(super) fn failure(r: &Record, lost: bool) -> String {
    let reason = r.receipt.as_ref().and_then(|v| v["reason"].as_str());
    match r.outcome {
        _ if lost && r.handle.is_none() => "la orden no llegó a la máquina y no se inició nada".into(),
        _ if lost => "se cortó, porque la máquina se reinició o lo perdió".into(),
        _ if loss::closed_by_user(r) => "se cerró su seguimiento en este PC".into(),
        Some(Outcome::Cancelled) => "se canceló".into(),
        Some(Outcome::Refused) => refusal(reason.unwrap_or_default()),
        Some(Outcome::Failed) if continuity::permit_timeout(r) => "se cumplió el límite de 4 h del encargo (la VM sigue activa)".into(),
        Some(Outcome::Failed) if node::permit_timeout(r) => "se acabó su plazo".into(),
        Some(Outcome::Failed) if node::idle_timeout(r) => "pasó 15 minutos sin avanzar y se detuvo".into(),
        Some(Outcome::Failed) => format!("falló tras {}", took(r)),
        _ => "se cortó, porque la máquina se reinició o lo perdió".into(),
    }
}

fn refusal(reason: &str) -> String {
    if let Some(known) = controller::explanation(reason) { return known.trim_end_matches('.').into(); }
    match reason {
        "agent_worker_busy" | "worker_busy" => "la máquina ya tenía otro trabajo sin cerrar",
        "build_queue_full" => "la cola de compilaciones de la máquina está llena; espera a que termine alguna",
        "agent_profile_changed" => "ese agente cambió de versión, cuenta o modelo en la máquina. Pídelo otra vez",
        "agent_unavailable" => "ese agente no está disponible en la máquina; puede que haya que iniciar sesión otra vez en ella",
        "commit_not_available_locally" => "la máquina no encontró el código que se le envió",
        "agent_source_limits" => "el proyecto es demasiado grande para la cuenta del agente",
        "project_not_allowed" | "recipe_not_allowed" => "la máquina no admite este proyecto; ejecuta otra vez en ella el instalador",
        "permit_expired" | "approval_missing_mismatched_or_expired" => "el permiso venció antes de empezar. Pídelo otra vez",
        "build_environment_unavailable" => "a la máquina le faltan herramientas o dependencias; ejecuta otra vez en ella el instalador",
        "target_volume_below_safe_free_space" => "a la máquina le quedan menos de 40 GB de disco libres",
        "worker_not_viable" => "la máquina no pudo aislar el trabajo; ejecuta otra vez en ella el instalador",
        _ => return format!("la máquina no lo admitió ({})", clean(reason, 80)),
    }.into()
}

#[derive(Default)]
struct AnswerWords {
    quote: String,
    whole: String,
    error: bool,
    stderr: Option<String>,
    stderr_cut: bool,
    signal: Option<String>,
    error_kind: Option<String>,
}

/// What the agent said last plus optional additive diagnostics (`stderr`, `signal`, `error_kind`)
/// emitted on `agent_failed` by newer nodes. Empty when it left no message or diagnostics.
fn words(db: &Store, r: &Record, io: &Io<'_>) -> Result<AnswerWords, String> {
    let answer = continuity::query(db, r, Query::Answer, io.now, io.request)?;
    if answer["run"] != r.id() { return Err("la máquina contestó sobre otro trabajo".into()); }
    let (whole, error) = (answer["text"].as_str().unwrap_or_default(), answer["failed"] == true);
    let text = clean(whole, 1200);
    let stderr = answer
        .get("stderr")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned);
    let stderr_cut = answer
        .get("stderr_cut")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let signal = answer
        .get("signal")
        .and_then(Value::as_str)
        .map(|s| clean(s, 32))
        .filter(|s| !s.is_empty());
    let error_kind = answer
        .get("error_kind")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    if text.is_empty() && stderr.is_none() && signal.is_none() && error_kind.is_none() {
        return Ok(AnswerWords::default());
    }
    let quote = if text.is_empty() {
        String::new()
    } else {
        format!("\n{} «{text}»", if error { "Error que dio:" } else { "Dice, sin comprobar:" })
    };
    Ok(AnswerWords {
        quote,
        whole: whole.to_owned(),
        error,
        stderr,
        stderr_cut,
        signal,
        error_kind,
    })
}

/// What the chat saw the agent do, one line for each step; nothing when its machine does not tell them.
fn steps(r: &Record, io: &Io<'_>) -> String {
    let Some(events) = io.events else { return String::new() };
    let session = format!("cloud-{}", r.id());
    events.snapshot_arc().iter().filter(|event| event.session_id == session)
        .filter_map(|event| event.text.as_deref().or(event.detail.as_deref())).collect::<Vec<_>>().join("\n")
}

/// Says that the reason of a failure is missing, unless the sentence before already tells it (`failure`). A model that is
/// not told so makes one up, or promises to come back with it.
fn unread(r: &Record, lost: bool, why: &str) -> String {
    let told = lost || r.stop_requested || r.outcome != Some(Outcome::Failed) || is_permit_timeout(r) || node::idle_timeout(r);
    if told { return String::new(); }
    let code = match r.receipt.as_ref().and_then(|v| v["exit_code"].as_i64()) {
        Some(code) => format!("Código de salida: {code}"),
        None => "No hay código de salida: puede que no llegara a empezar o que la máquina lo cerrara".into(),
    };
    format!("\nNo pude leer el motivo: {why}. {code}.")
}

/// The end of what a job wrote, for the model alone, with what looks like a credential masked.
fn last_lines(text: &str) -> String {
    // The colours go first: a secret with one inside would not look like a secret.
    let masked = redact(&strip_ansi(text.as_bytes()).join("\n"));
    let mut last: Vec<String> = masked.lines().rev().filter(|line| !line.trim().is_empty()).take(OUTPUT_LINES)
        .map(|line| clean(line, OUTPUT_LINE_CHARS)).collect();
    last.reverse();
    last.join("\n")
}

/// The lines of a log that explain a failure: its own summary and the last errors, or else how it ends.
fn wrong(log: &str) -> String {
    const ERRORS: [&str; 6] = ["error[", "error:", "panicked at", "... FAILED", "npm error", "npm ERR!"];
    let lines: Vec<&str> = log.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    let summary = |line: &str| line.starts_with("FALLÓ ") || line.starts_with("Tests fallidos:");
    let last = |wanted: &dyn Fn(&str) -> bool, most: usize| {
        let mut found: Vec<&str> = Vec::new();
        for line in lines.iter().rev().filter(|line| wanted(line)) {
            if found.len() == most { break; }
            if !found.contains(line) { found.push(line); }
        }
        found.reverse();
        found
    };
    let mut shown = last(&|line| !summary(line) && ERRORS.iter().any(|mark| line.contains(mark)), 8);
    shown.extend(last(&summary, 6));
    if shown.is_empty() { shown = last(&|_| true, 8); }
    if shown.is_empty() { return String::new(); }
    let shown: Vec<String> = shown.into_iter().map(|line| format!("  {}", clean(line, 220))).collect();
    format!("\nEn su registro:\n{}", shown.join("\n"))
}

fn delivered(dir: &Path) -> Option<Mark> {
    serde_json::from_slice(&private::read(&dir.join(MARK), 64 * 1024).ok()?).ok()
}

/// The branch where the work of an agent already is.
pub(in crate::aether::compute) fn branch(db: &Store, r: &Record) -> Option<String> {
    if let Some(last) = visit::latest(db, r).ok()? { return last.mark.map(|mark| mark.branch); }
    Some(delivered(&results::folder(db, r)?.0)?.branch)
}

/// Locate the latest delivered worktree without importing anything. A terminal
/// visit supersedes the original delivery, even if it left no changes.
pub(super) fn local_agent(db: &Store, repo: &Checkout<'_>, r: &Record) -> Result<String, String> {
    let mark = if let Some(last) = visit::latest(db, r)? {
        last.mark
    } else {
        let Some((dir, empty)) = results::folder(db, r) else {
            return Ok("No hay una entrega local comprobable de este agente.".into());
        };
        if empty { None } else {
            Some(delivered(&dir).ok_or("no se pudo comprobar la entrega en una rama local")?)
        }
    };
    let Some(mark) = mark else { return Ok("El agente no dejó cambios en la última entrega.".into()) };
    let plan = mark.plan(repo, r);
    worktree::registered(repo.runner, &plan)?;
    Ok(format!("Rama: {}\nCarpeta: {}\nPara revisar: /diff {}. La carpeta puede tener cambios posteriores.",
        plan.branch, plan.path.display(), plan.slug))
}

/// Whether nothing of this job is left to bring.
pub(in crate::aether::compute) fn settled(db: &Store, r: &Record) -> bool {
    if r.outcome == Some(Outcome::Passed) && r.plan.run.recipe.name == delivery::RECIPE {
        let linux_ok = transfers::saved_platform_copies(db, r, transfers::ArtifactPlatform::Linux)
            .ok()
            .flatten()
            .is_some_and(|copies| copies.iter().all(|copy| matches!(copy, Copy::Complete { .. })));
        let win_ok = transfers::saved_platform_copies(db, r, transfers::ArtifactPlatform::Windows)
            .ok()
            .flatten()
            .is_some_and(|copies| copies.iter().all(|copy| matches!(copy, Copy::Complete { .. })));
        return linux_ok && win_ok;
    }
    let release = matches!(r.plan.run.recipe.name.as_str(), "release" | windows_release::RECIPE);
    if r.outcome == Some(Outcome::Passed) && release {
        return transfers::saved_copies(db, r).ok().flatten()
            .is_some_and(|copies| copies.iter().all(|copy| matches!(copy, Copy::Complete { .. })));
    }
    if r.agent().is_none() || r.outcome != Some(Outcome::Passed) && suspension::target(db, r).is_err() { return true; }
    visited(db, r) > 0 || results::folder(db, r).is_some_and(|(dir, empty)| empty || delivered(&dir).is_some())
}

struct LandLock(std::fs::File);

impl Drop for LandLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// Serialize local worktree creation per project so concurrent cloud deliveries never race on the same slug.
fn land_lock(db: &Store, project: &str) -> Result<LandLock, String> {
    let path = db.dir.join(format!(".land-{}.lock", aether_run::sha256(project.as_bytes())));
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|_| "no se pudo bloquear la entrega local")?;
    for attempt in 0..100 {
        if file.try_lock().is_ok() {
            return Ok(LandLock(file));
        }
        if attempt + 1 < 100 {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    Err("otra entrega local está creando un worktree en este proyecto; inténtalo de nuevo".into())
}

/// A new branch from the approved commit with the checked patch as its only commit. The folder and the branch where
/// the person works do not change.
fn land(
    db: &Store, repo: &Checkout<'_>, r: &Record, brought: &Brought, task: &str, branch: Option<&str>,
) -> Result<worktree::Plan, String> {
    let short = &r.id()[..6];
    let plan = {
        let _guard = land_lock(db, &r.plan.run.project)?;
        let make = |name: String| -> Result<worktree::Plan, String> {
            let mut plan = worktree::plan(repo.runner, repo.root, &worktree::slugify(&name), short)?;
            plan.commit_base.clone_from(&brought.bundle.base);
            if let Some(branch) = branch { plan.source_branch = Some(branch.into()); }
            worktree::create(repo.runner, &plan)?;
            Ok(plan)
        };
        match make(format!("nube {task}")) {
            Ok(plan) => plan,
            Err(why) if why.contains("ya existe la carpeta") || why.contains("already exists") => {
                make(format!("nube {short} {task}"))?
            }
            Err(why) => return Err(why),
        }
    };
    let done = commit(repo.runner, &plan, r, task, &brought.patch)
        .and_then(|tip| quarantine::reviewed_tree(db, repo, &brought.bundle, &brought.pack, &tip).map(|_| tip));
    let tip = done.map_err(|why| {
        // Nobody has worked in this folder yet: it was made some lines above.
        let _ = git(repo.runner, &plan.path, &["reset", "--hard", "--quiet", &plan.commit_base]);
        let _ = worktree::remove(repo.runner, &plan);
        why
    })?;
    let mark = json!(Mark::new(&plan, tip)).to_string();
    private::publish(&brought.dir.join(MARK), |file| file.write_all(mark.as_bytes()).map_err(|_| private::UNSAFE.into()))?;
    Ok(plan)
}

/// The index takes the exact bytes of the patch, whatever line endings the folder uses.
fn commit(runner: &dyn Runner, plan: &worktree::Plan, r: &Record, task: &str, patch: &Path) -> Result<String, String> {
    git(runner, &plan.path, &["apply", "--index", "--whitespace=nowarn", &patch.to_string_lossy()])?;
    let message = format!("{}\n\nAether-Run: {}\nAether-Agent: {} ({})", clean(task, 72), r.id(), r.agent_name(), r.plan.run.destination);
    let commit = ["commit", "--quiet", "--no-verify", "--no-gpg-sign", "-m", &message];
    git(runner, &plan.path, &commit).or_else(|_| {
        // Someone who never set up their name in Git also gets the result.
        let unnamed = ["-c", "user.name=AETHER", "-c", "user.email=aether@localhost"];
        git(runner, &plan.path, &[&unnamed[..], &commit].concat())
    })?;
    Ok(git(runner, &plan.path, &["rev-parse", "--verify", "HEAD"])?.trim().to_owned())
}

fn git(runner: &dyn Runner, dir: &Path, args: &[&str]) -> Result<String, String> {
    match runner.run("git", &args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>(), dir)? {
        (0, out) => Ok(out),
        (_, out) => Err(format!("git {} falló: {}", args.iter().find(|arg| !arg.starts_with('-') && !arg.contains('=')).unwrap_or(&""),
            clean(&out, 160))),
    }
}
