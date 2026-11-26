//! Deferred worktree integration: wait for a concrete batch of missions to finish, then either
//! prepare the Radar confirmation card (`confirm_when_ready`) or launch the pre-authorized
//! integration (`preauthorized`) only when every branch and the base are clean and conflict-free.
//! Never pushes automatically; never discards uncommitted work.
use super::dispatch::tools::Mission;
use super::dispatch::watch;
use super::workspace::{self, Runner};
use super::worktree_tools::{self, IntegrateOp};
use super::{record_turn, Aether, AetherEvent, Op, ToolOutcome};
use crate::assistant::{base_name, clean, norm, redact};
use aether_worktrees::{base, config, integrate, status};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[cfg(test)]
mod tests;

const MAX_KEPT: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::aether) enum Mode {
    #[default]
    ConfirmWhenReady,
    Preauthorized,
}

#[allow(dead_code)]
impl Mode {
    pub(in crate::aether) fn token(self) -> &'static str {
        match self {
            Mode::ConfirmWhenReady => "confirm_when_ready",
            Mode::Preauthorized => "preauthorized",
        }
    }

    pub(in crate::aether) fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim() {
            "" | "confirm_when_ready" => Ok(Mode::ConfirmWhenReady),
            "preauthorized" => Ok(Mode::Preauthorized),
            other => Err(format!(
                "modo desconocido «{}»; usa confirm_when_ready o preauthorized",
                clean(other, 60)
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::aether) struct Expected {
    pub mission: String,
    pub slug: String,
    pub branch: String,
    pub worktree: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::aether) enum Status {
    Waiting,
    Ready(String),
    Started(String),
    Blocked(String),
    Cancelled(String),
}

#[allow(dead_code)]
impl Status {
    pub(in crate::aether) fn token(&self) -> &'static str {
        match self {
            Status::Waiting => "waiting",
            Status::Ready(_) => "ready",
            Status::Started(_) => "started",
            Status::Blocked(_) => "blocked",
            Status::Cancelled(_) => "cancelled",
        }
    }

    pub(in crate::aether) fn detail(&self) -> Option<&str> {
        match self {
            Status::Waiting => None,
            Status::Ready(s) | Status::Started(s) | Status::Blocked(s) | Status::Cancelled(s) => Some(s.as_str()),
        }
    }

    pub(in crate::aether) fn is_waiting(&self) -> bool {
        matches!(self, Status::Waiting)
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub(in crate::aether) struct DeferredIntegration {
    pub id: String,
    pub repo: PathBuf,
    pub base: String,
    pub missions: Vec<Expected>,
    pub strategy: config::Strategy,
    pub verify: integrate::VerifyChoice,
    pub rebuild: bool,
    pub mode: Mode,
    pub status: Status,
    pub created_ms: u64,
}

fn strategy_token(strategy: config::Strategy) -> &'static str {
    match strategy {
        config::Strategy::Merge => "merge",
        config::Strategy::Rebase => "rebase",
    }
}

#[allow(dead_code)]
impl DeferredIntegration {
    pub(in crate::aether) fn new(
        repo: PathBuf,
        base: String,
        missions: Vec<Expected>,
        strategy: config::Strategy,
        created_ms: u64,
    ) -> Self {
        Self {
            id: format!("int-{}", &uuid::Uuid::new_v4().simple().to_string()[..6]),
            repo,
            base,
            missions,
            strategy,
            verify: integrate::VerifyChoice::default(),
            rebuild: false,
            mode: Mode::default(),
            status: Status::Waiting,
            created_ms,
        }
    }

    pub(in crate::aether) fn branches(&self) -> Vec<String> {
        self.missions.iter().map(|m| m.branch.clone()).collect()
    }

    pub(in crate::aether) fn request(&self) -> integrate::Request {
        integrate::Request {
            base: Some(self.base.clone()),
            strategy: Some(self.strategy),
            verify: self.verify,
            only: self.branches(),
            all_branches: false,
            keep: false,
            discard_ignored: false,
        }
    }

    pub(in crate::aether) fn summary(&self) -> String {
        let slugs = self
            .missions
            .iter()
            .map(|m| m.slug.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let rebuild = if self.rebuild { ", rebuild" } else { "" };
        let detail = self
            .status
            .detail()
            .map(|d| format!(" ({})", clean(d, 120)))
            .unwrap_or_default();
        format!(
            "{} · {} → {} [{}] · {}, verify={}, {}{rebuild} · {}{detail}",
            self.id,
            base_name(&self.repo.to_string_lossy()),
            clean(&self.base, 60),
            slugs,
            strategy_token(self.strategy),
            self.verify.token(),
            self.mode.token(),
            self.status.token(),
        )
    }

    pub(in crate::aether) fn json(&self) -> Value {
        json!({
            "id": self.id,
            "repo": redact(&self.repo.to_string_lossy()),
            "base": self.base,
            "missions": self.missions.iter().map(|m| json!({
                "mission": m.mission,
                "slug": m.slug,
                "branch": m.branch,
                "worktree": redact(&m.worktree.to_string_lossy()),
            })).collect::<Vec<_>>(),
            "branches": self.branches(),
            "strategy": strategy_token(self.strategy),
            "verify": self.verify.token(),
            "rebuild": self.rebuild,
            "mode": self.mode.token(),
            "status": self.status.token(),
            "detail": self.status.detail(),
            "createdMs": self.created_ms,
            "summary": self.summary(),
        })
    }
}

fn folder_key(path: &Path) -> String {
    let resolved = workspace::real_path(path).unwrap_or_else(|_| path.to_path_buf());
    norm(&resolved.to_string_lossy())
}

#[derive(Clone, Default)]
pub(in crate::aether) struct Schedules {
    items: Arc<Mutex<Vec<DeferredIntegration>>>,
    tick_lock: Arc<Mutex<()>>,
}

#[allow(dead_code)]
impl Schedules {
    pub(in crate::aether) fn add(&self, item: DeferredIntegration) {
        let mut items = self.items.lock().unwrap();
        items.push(item);
        while items.len() > MAX_KEPT {
            let drop_idx = items.iter().position(|x| !x.status.is_waiting()).unwrap_or(0);
            items.remove(drop_idx);
        }
    }

    pub(in crate::aether) fn list(&self) -> Vec<DeferredIntegration> {
        self.items.lock().unwrap().clone()
    }

    pub(in crate::aether) fn waiting(&self) -> Vec<DeferredIntegration> {
        self.items
            .lock()
            .unwrap()
            .iter()
            .filter(|x| x.status.is_waiting())
            .cloned()
            .collect()
    }

    pub(in crate::aether) fn transition(&self, id: &str, next: Status) -> bool {
        let mut items = self.items.lock().unwrap();
        let Some(item) = items.iter_mut().find(|x| x.id == id) else {
            return false;
        };
        if !item.status.is_waiting() {
            return false;
        }
        item.status = next;
        true
    }

    pub(in crate::aether) fn cancel_by_id(&self, id: &str, why: &str) -> Vec<DeferredIntegration> {
        let mut items = self.items.lock().unwrap();
        let mut cancelled = Vec::new();
        for item in items.iter_mut() {
            if item.id == id && item.status.is_waiting() {
                item.status = Status::Cancelled(why.to_owned());
                cancelled.push(item.clone());
            }
        }
        cancelled
    }

    pub(in crate::aether) fn cancel_by_repo(&self, repo: &Path, why: &str) -> Vec<DeferredIntegration> {
        let wanted = folder_key(repo);
        let mut items = self.items.lock().unwrap();
        let mut cancelled = Vec::new();
        for item in items.iter_mut() {
            if item.status.is_waiting() && folder_key(&item.repo) == wanted {
                item.status = Status::Cancelled(why.to_owned());
                cancelled.push(item.clone());
            }
        }
        cancelled
    }

    pub(in crate::aether) fn cancel_all(&self, why: &str) -> Vec<DeferredIntegration> {
        let mut items = self.items.lock().unwrap();
        let mut cancelled = Vec::new();
        for item in items.iter_mut() {
            if item.status.is_waiting() {
                item.status = Status::Cancelled(why.to_owned());
                cancelled.push(item.clone());
            }
        }
        cancelled
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::aether) enum Decision {
    Wait(Vec<String>),
    Due,
    Cancel(String),
    Block(String),
}

pub(in crate::aether) fn decide(item: &DeferredIntegration, missions: &[Mission]) -> Decision {
    let mut pending = Vec::new();
    for expected in &item.missions {
        let Some(found) = missions.iter().find(|m| m.request.id == expected.mission) else {
            return Decision::Cancel(format!(
                "la misión «{}» ({}) ya no está registrada en esta sesión (se eliminó)",
                expected.slug, expected.mission
            ));
        };
        if found.discarded {
            return Decision::Cancel(format!(
                "la misión «{}» ({}) se descartó con /discard",
                expected.slug, expected.mission
            ));
        }
        if let Some(err) = &found.failed {
            return Decision::Block(format!(
                "la misión «{}» ({}) terminó con error: {err}",
                expected.slug, expected.mission
            ));
        }
        if found.settled.is_none() {
            pending.push(expected.slug.clone());
        }
    }
    if pending.is_empty() {
        Decision::Due
    } else {
        Decision::Wait(pending)
    }
}

pub(in crate::aether) fn failure_of(verdict: &watch::Settled) -> Option<String> {
    match verdict {
        watch::Settled::Exited(Some(0))
        | watch::Settled::Exited(None)
        | watch::Settled::Gone
        | watch::Settled::Idle => None,
        watch::Settled::Exited(Some(_)) | watch::Settled::TimedOut => Some(verdict.describe()),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::aether) struct BatchConflict {
    pub branch: String,
    pub files: Vec<String>,
}

#[derive(Debug, Clone)]
pub(in crate::aether) struct Prepared {
    pub op: IntegrateOp,
    pub danger: Vec<String>,
    pub conflicts: Vec<BatchConflict>,
}

fn parse_merge_tree_conflicts(out: &str) -> Vec<String> {
    let mut files = Vec::new();
    let mut lines = out.lines();
    // First line is the resulting tree OID.
    let _tree = lines.next();
    for line in lines.by_ref() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if !trimmed.starts_with("CONFLICT ") && !trimmed.starts_with("Auto-merging ") {
            if !files.iter().any(|f| f == trimmed) {
                files.push(trimmed.to_owned());
            }
        }
    }
    if files.is_empty() {
        for line in out.lines() {
            if let Some((_, tail)) = line.split_once("Merge conflict in ") {
                let path = tail.trim();
                if !path.is_empty() && !files.iter().any(|f| f == path) {
                    files.push(path.to_owned());
                }
            }
        }
    }
    if files.is_empty() {
        files.push("(conflicto detectado por git merge-tree)".into());
    }
    files
}

/// Predicts conflicts for the entire batch in plan order using only loose Git objects
/// (`git merge-tree --write-tree --name-only` + `git commit-tree`): never touches refs,
/// the index, or any worktree.
fn predict_batch_conflicts(
    runner: &dyn Runner,
    repo: &Path,
    base_branch: &str,
    branches: &[String],
) -> Result<Vec<BatchConflict>, String> {
    if branches.is_empty() {
        return Ok(Vec::new());
    }
    let base_ref = format!("refs/heads/{base_branch}");
    let (code, out) = runner.run(
        "git",
        &["rev-parse".into(), "--verify".into(), base_ref.clone()],
        repo,
    )?;
    if code != 0 {
        let first = out.lines().find(|l| !l.trim().is_empty()).unwrap_or("error desconocido");
        return Err(format!("no se pudo resolver la rama base «{base_branch}»: {}", clean(first, 160)));
    }
    let mut tip = out.trim().to_owned();
    let mut conflicts = Vec::new();

    for (idx, branch) in branches.iter().enumerate() {
        let branch_ref = format!("refs/heads/{branch}");
        let args = vec![
            "merge-tree".into(),
            "--write-tree".into(),
            "--name-only".into(),
            tip.clone(),
            branch_ref.clone(),
        ];
        let (code, out) = runner.run("git", &args, repo)?;
        match code {
            0 => {
                let tree = out.lines().next().unwrap_or("").trim();
                if tree.is_empty() {
                    return Err(format!("git merge-tree no devolvió un árbol válido para «{branch}»"));
                }
                if idx + 1 < branches.len() {
                    let commit_args = vec![
                        "-c".into(),
                        "user.name=AETHER".into(),
                        "-c".into(),
                        "user.email=aether@localhost".into(),
                        "commit-tree".into(),
                        tree.to_owned(),
                        "-p".into(),
                        tip.clone(),
                        "-p".into(),
                        branch_ref,
                        "-m".into(),
                        "aether dry-run merge".into(),
                    ];
                    let (ccode, cout) = runner.run("git", &commit_args, repo)?;
                    if ccode != 0 {
                        let first = cout.lines().find(|l| !l.trim().is_empty()).unwrap_or("error desconocido");
                        return Err(format!(
                            "no se pudo simular el lote con git commit-tree para «{branch}»: {}",
                            clean(first, 160)
                        ));
                    }
                    tip = cout.trim().to_owned();
                }
            }
            1 => {
                conflicts.push(BatchConflict {
                    branch: branch.clone(),
                    files: parse_merge_tree_conflicts(&out),
                });
            }
            _ => {
                let first = out.lines().find(|l| !l.trim().is_empty()).unwrap_or("error desconocido");
                return Err(format!(
                    "no se pudo comprobar conflictos con git merge-tree para «{branch}»: {}",
                    clean(first, 160)
                ));
            }
        }
    }

    Ok(conflicts)
}

/// Read-only preparation of a due deferred integration. Never changes refs, index, or worktrees.
pub(in crate::aether) fn prepare(
    runner: &dyn Runner,
    item: &DeferredIntegration,
) -> Result<Prepared, String> {
    let resolved_base = base::resolve(&item.repo, Some(&item.base), None)?;

    for expected in &item.missions {
        let entry = status::of_branch(&item.repo, &resolved_base, &expected.branch)?;
        let Some(entry) = entry else {
            return Err(format!(
                "la rama «{}» de la misión «{}» ya no existe",
                expected.branch, expected.slug
            ));
        };
        if let Some(op) = entry.operation {
            return Err(format!(
                "el worktree de la misión «{}» (rama «{}») tiene una operación git en curso ({})",
                expected.slug,
                expected.branch,
                op.token()
            ));
        }
        if entry.worktree.is_some() && entry.uncommitted.is_none() {
            return Err(format!(
                "no se pudo leer el estado de cambios sin commitear del worktree de la misión «{}» (rama «{}»)",
                expected.slug, expected.branch
            ));
        }
        if entry.dirty() {
            return Err(format!(
                "la misión «{}» (rama «{}») tiene {} cambio(s) sin commitear",
                expected.slug,
                expected.branch,
                entry.uncommitted.unwrap_or(0)
            ));
        }
        if item.mode == Mode::Preauthorized && entry.ahead == 0 {
            return Err(format!(
                "la misión «{}» (rama «{}») no tiene commits por delante de «{}»",
                expected.slug, expected.branch, item.base
            ));
        }
    }

    let request = item.request();
    let plan = integrate::plan(&item.repo, &request)?;
    let (op, danger) = worktree_tools::prepare_integrate_op(&plan, request, item.rebuild)?;

    if item.mode == Mode::Preauthorized {
        for expected in &item.missions {
            let entry = plan
                .entries
                .iter()
                .find(|e| e.branch.as_deref() == Some(expected.branch.as_str()));
            let ok = entry.is_some_and(|e| {
                matches!(e.action, integrate::Action::Integrate | integrate::Action::Cleanup)
            });
            if !ok {
                let reason = entry.map(|e| e.reason.as_str()).unwrap_or("omitida del plan");
                return Err(format!(
                    "la rama «{}» de la misión «{}» no entra en el plan de integración ({reason})",
                    expected.branch, expected.slug
                ));
            }
        }
    }

    let conflicts = predict_batch_conflicts(runner, &plan.checkout, &plan.base.branch, &op.to_integrate)?;
    if !conflicts.is_empty() && item.mode == Mode::Preauthorized {
        let detail = conflicts
            .iter()
            .map(|c| format!("«{}» ({})", c.branch, c.files.join(", ")))
            .collect::<Vec<_>>()
            .join("; ");
        return Err(format!(
            "hay conflictos al integrar el lote en «{}»: {detail}. Usa resolve_worktree_conflicts o revisa las ramas manualmente",
            plan.base.branch
        ));
    }

    Ok(Prepared { op, danger, conflicts })
}

/// What a blocked schedule offers besides the reason: a review of what stopped it.
const REVIEW: &str = " Revísalo con mission_status o worktrees_status y vuelve a programarla cuando esté lista.";

fn format_conflict_notice(conflicts: &[BatchConflict]) -> String {
    if conflicts.is_empty() {
        return String::new();
    }
    let detail = conflicts
        .iter()
        .map(|c| format!("«{}» ({})", c.branch, c.files.join(", ")))
        .collect::<Vec<_>>()
        .join("; ");
    format!(" Aviso: se predicen conflictos en {detail}; puedes usar resolve_worktree_conflicts antes de integrar.")
}

impl Aether {
    fn say_deferred(&self, text: String) {
        let conversation = self.conversation_key();
        if let Some(mem) = self.assistant.memory() {
            let _ = record_turn(&mem, conversation.as_ref(), "aether", &text, crate::collector::now_ms());
        }
        (self.sink)(&AetherEvent::Say { text, is_final: true });
    }

    /// Evaluates every waiting deferred integration. Must never be called while holding `self.turn`.
    pub(in crate::aether) fn scheduled_tick(&self) {
        let _guard = self.scheduled.tick_lock.lock().unwrap();
        let waiting = self.scheduled.waiting();
        if waiting.is_empty() {
            return;
        }
        let missions = self.missions.lock().unwrap().clone();

        for item in waiting {
            match decide(&item, &missions) {
                Decision::Wait(_) => continue,
                Decision::Cancel(why) => {
                    if self.scheduled.transition(&item.id, Status::Cancelled(why.clone())) {
                        self.say_deferred(format!(
                            "Integración diferida {} cancelada: {why}. No toqué Git.",
                            item.id
                        ));
                    }
                }
                Decision::Block(why) => {
                    if self.scheduled.transition(&item.id, Status::Blocked(why.clone())) {
                        self.say_deferred(format!(
                            "Integración diferida {} bloqueada: {why}. No toqué Git.{REVIEW}",
                            item.id
                        ));
                    }
                }
                Decision::Due => {
                    let prepared = match prepare(&*self.runner, &item) {
                        Ok(p) => p,
                        Err(why) => {
                            if self.scheduled.transition(&item.id, Status::Blocked(why.clone())) {
                                self.say_deferred(format!(
                                    "Integración diferida {} bloqueada: {why}. No toqué Git.{REVIEW}",
                                    item.id
                                ));
                            }
                            continue;
                        }
                    };

                    match item.mode {
                        Mode::ConfirmWhenReady => {
                            let conflict_note = format_conflict_notice(&prepared.conflicts);
                            let summary = prepared.op.summary();
                            let _turn = self.turn.lock().unwrap();
                            let has_pending = self.pending.lock().unwrap().is_some();
                            if !has_pending {
                                let outcome = self.ask_op(
                                    Op::IntegrateWorktrees(Box::new(prepared.op)),
                                    prepared.danger,
                                );
                                let question = match outcome {
                                    ToolOutcome::Ask(q) => q,
                                    ToolOutcome::Result(r) => r,
                                };
                                if self.scheduled.transition(&item.id, Status::Ready(summary)) {
                                    self.say_deferred(format!(
                                        "Integración diferida {} lista.{conflict_note}\n{question}",
                                        item.id
                                    ));
                                }
                            } else {
                                let args_hint = json!({
                                    "folder": redact(&item.repo.to_string_lossy()),
                                    "base": item.base,
                                    "strategy": strategy_token(item.strategy),
                                    "verify": item.verify.token(),
                                    "only": item.branches(),
                                    "rebuild": item.rebuild,
                                });
                                if self.scheduled.transition(&item.id, Status::Ready(summary.clone())) {
                                    self.say_deferred(format!(
                                        "Integración diferida {} lista, pero ya hay otra confirmación pendiente (no la reemplazo). Plan: {summary}.{conflict_note} Puedes ejecutarla con worktrees_integrate_apply {args_hint}. No toqué Git.",
                                        item.id
                                    ));
                                }
                            }
                        }
                        Mode::Preauthorized => {
                            let mut ran = false;
                            let msg = self.start_background(
                                Op::IntegrateWorktrees(Box::new(prepared.op)),
                                &mut ran,
                            );
                            if ran {
                                if self.scheduled.transition(&item.id, Status::Started(msg.clone())) {
                                    self.say_deferred(format!(
                                        "Integración preautorizada {} iniciada. {msg} No haré push: publicarlo sigue siendo publish_branches con su confirmación aparte.",
                                        item.id
                                    ));
                                }
                            } else if self.scheduled.transition(&item.id, Status::Blocked(msg.clone())) {
                                self.say_deferred(format!(
                                    "Integración preautorizada {} bloqueada: {msg}. No toqué Git.{REVIEW}",
                                    item.id
                                ));
                            }
                        }
                    }
                }
            }
        }
    }
}
