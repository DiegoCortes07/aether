//! Integrating branches into the base, in a safe order.
//!
//! [`plan`] only reads; [`apply`] is the one place in the crate that changes a repository, and
//! it is deliberately narrow. It never contacts a remote, never forces anything, never deletes
//! a branch git does not consider merged and never touches a worktree with uncommitted
//! changes. A conflict is aborted, never resolved, and stops the run.
use crate::{
    base::{self, Base},
    config::{self, Strategy, CONFIG_FILE},
    git,
    status::{self, Entry, State},
    verify,
};
use std::{
    env, fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

/// Which verification runs before a branch reaches the base.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VerifyChoice {
    Quick,
    #[default]
    Full,
    /// No verification. Only ever an explicit choice of the caller.
    None,
}

impl VerifyChoice {
    pub fn token(self) -> &'static str {
        match self {
            VerifyChoice::Quick => "quick",
            VerifyChoice::Full => "full",
            VerifyChoice::None => "none",
        }
    }
}

/// What the caller asked for. The default is the safest reading: the detected base, the
/// configured strategy, the full verification, only branches that have a worktree.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Request {
    /// Base branch; `None` resolves it as `status` does.
    pub base: Option<String>,
    /// `None` takes the strategy of the base checkout's config.
    pub strategy: Option<Strategy>,
    pub verify: VerifyChoice,
    /// When not empty, only these branches are considered.
    pub only: Vec<String>,
    /// Also consider local branches that have no worktree.
    pub all_branches: bool,
    /// Integrate, but remove no worktree and delete no branch.
    pub keep: bool,
}

/// What will be done with one branch or worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Already merged: remove its worktree and delete its branch. Integrates nothing.
    Cleanup,
    /// Update it with the base, verify it, bring it into the base, then clean up.
    Integrate,
    /// Left exactly as it is, for the reason given.
    Skip,
}

impl Action {
    pub fn token(self) -> &'static str {
        match self {
            Action::Cleanup => "cleanup",
            Action::Integrate => "integrate",
            Action::Skip => "skip",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanEntry {
    /// Short branch name; `None` for a worktree with a detached HEAD.
    pub branch: Option<String>,
    pub worktree: Option<PathBuf>,
    pub head: Option<String>,
    pub action: Action,
    /// Why this action, in Spanish, for the person reading the plan.
    pub reason: String,
    pub ahead: u64,
    pub behind: u64,
    /// The process runs from inside this worktree, so it is integrated but never removed.
    pub in_use: bool,
}

/// Everything [`apply`] needs, decided without changing anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// Top level of the checkout the request pointed at.
    pub checkout: PathBuf,
    pub base: Base,
    /// Where the base branch is checked out: its config governs and the integration happens there.
    pub base_worktree: Option<PathBuf>,
    pub strategy: Strategy,
    pub verify: VerifyChoice,
    /// The steps every integrated branch must pass, from the base checkout. `None` when no
    /// verification was asked for or the base has no checkout to read them from.
    pub verification: Option<verify::Plan>,
    /// Reasons why [`apply`] will refuse to do anything at all.
    pub blockers: Vec<String>,
    /// In execution order: cleanups, branches only ahead, diverged branches, then the skipped.
    pub entries: Vec<PlanEntry>,
    /// Local branches without a worktree that the request left out.
    pub out_of_scope: usize,
    pub keep: bool,
}

impl Plan {
    /// A verification was asked for but the base checkout neither configures nor detects one:
    /// nothing may be integrated.
    pub fn verification_missing(&self) -> bool {
        self.verify != VerifyChoice::None && self.verification.as_ref().is_none_or(|plan| plan.source == verify::PlanSource::None)
    }
}

/// What the scope options and the process's own location contribute to the plan.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Scope {
    pub only: Vec<String>,
    pub all_branches: bool,
    pub keep: bool,
    pub strategy: Strategy,
    /// The worktree the process is running from, if it is one of the repository's.
    pub in_use: Option<PathBuf>,
}

/// Builds the plan for the repository that contains `repo`. Reads only.
pub fn plan(repo: &Path, request: &Request) -> Result<Plan, String> {
    let checkout = git::toplevel(repo)?;
    let pointed = config::load(&checkout)?;
    let base = base::resolve(&checkout, request.base.as_deref(), pointed.base.as_deref())?;
    let facts = status::collect(&checkout, &base)?;
    let base_worktree = facts.iter().find(|entry| entry.state == State::Base).and_then(|entry| entry.worktree.clone());

    // The base checkout's file governs, never the file of a branch that is being integrated:
    // a branch must not be able to weaken its own gate.
    let governing = match &base_worktree {
        Some(path) if path.is_dir() => config::load(path)?,
        _ => config::ProjectConfig::default(),
    };
    if let (None, Some(named)) = (&request.base, &governing.base) {
        if named != &base.branch {
            return Err(format!(
                "la base resuelta es \"{}\", pero el {CONFIG_FILE} del checkout de esa rama nombra \"{named}\" como base: indica la base con --base",
                base.branch
            ));
        }
    }
    let strategy = request.strategy.unwrap_or(governing.strategy);
    let verification = match (request.verify, &base_worktree) {
        (VerifyChoice::None, _) | (_, None) => None,
        (VerifyChoice::Quick, Some(path)) => Some(verify::plan(path, &governing, verify::Level::Quick)),
        (VerifyChoice::Full, Some(path)) => Some(verify::plan(path, &governing, verify::Level::Full)),
    };

    let in_use = env::current_dir().ok().and_then(|current| current.canonicalize().ok()).and_then(|current| {
        // The innermost worktree that contains the current directory.
        facts
            .iter()
            .filter_map(|entry| entry.worktree.as_ref())
            .filter(|path| path.canonicalize().is_ok_and(|path| current.starts_with(path)))
            .max_by_key(|path| path.as_os_str().len())
            .cloned()
    });
    let scope = Scope { only: request.only.clone(), all_branches: request.all_branches, keep: request.keep, strategy, in_use };
    let (entries, out_of_scope) = plan_entries(&facts, &scope);
    Ok(Plan {
        blockers: base_blockers(&checkout, &base),
        checkout,
        base,
        base_worktree,
        strategy,
        verify: request.verify,
        verification,
        entries,
        out_of_scope,
        keep: request.keep,
    })
}

/// The pure part of planning: one decision per status entry, in execution order, plus the
/// number of branches without a worktree that the scope leaves out.
pub fn plan_entries(facts: &[Entry], scope: &Scope) -> (Vec<PlanEntry>, usize) {
    let mut planned: Vec<(u8, Option<i64>, PlanEntry)> = Vec::new();
    let mut out_of_scope = 0;
    for entry in facts {
        let named = entry.branch.as_ref().is_some_and(|branch| scope.only.contains(branch));
        if !scope.only.is_empty() && !named {
            continue;
        }
        if entry.worktree.is_none() && !scope.all_branches && !named {
            out_of_scope += usize::from(entry.state != State::Base);
            continue;
        }
        let (action, reason) = decide(entry, scope);
        let group = match (action, entry.behind) {
            (Action::Cleanup, _) => 0,
            (Action::Integrate, 0) => 1,
            (Action::Integrate, _) => 2,
            // Skipped entries last, the ones without a branch at the very end.
            (Action::Skip, _) => 3 + u8::from(entry.branch.is_none()),
        };
        let in_use = entry.worktree.is_some() && entry.worktree == scope.in_use;
        let date = if action == Action::Skip { None } else { entry.committed_unix };
        planned.push((
            group,
            date,
            PlanEntry { branch: entry.branch.clone(), worktree: entry.worktree.clone(), head: entry.head.clone(), action, reason, ahead: entry.ahead, behind: entry.behind, in_use },
        ));
    }
    // Oldest tip first inside a group, then by name.
    planned.sort_by(|left, right| (left.0, left.1, &left.2.branch, &left.2.worktree).cmp(&(right.0, right.1, &right.2.branch, &right.2.worktree)));
    (planned.into_iter().map(|(_, _, entry)| entry).collect(), out_of_scope)
}

fn decide(entry: &Entry, scope: &Scope) -> (Action, String) {
    let skip = |reason: &str| (Action::Skip, reason.to_owned());
    if entry.state == State::Base {
        return skip("es la rama base");
    }
    if entry.branch.is_none() {
        return skip("worktree con HEAD separado: no tiene rama que integrar");
    }
    let in_use = entry.worktree.is_some() && entry.worktree == scope.in_use;
    if entry.worktree.is_some() {
        if entry.main_worktree {
            return skip("está en el worktree principal, que no se puede eliminar");
        }
        if entry.prunable {
            return skip("el directorio de su worktree no existe");
        }
        if entry.locked.is_some() {
            return skip("su worktree está bloqueado (git worktree unlock lo libera)");
        }
        if let Some(operation) = entry.operation {
            return (Action::Skip, format!("{} en curso en su worktree: termínalo o abórtalo antes", operation.token()));
        }
        match entry.uncommitted {
            Some(0) => {}
            Some(_) => return skip("con cambios sin commitear: haz commit o guarda los cambios antes"),
            None => return skip("no se pudo leer el estado de su worktree"),
        }
    } else if !scope.all_branches {
        return skip("no tiene worktree: añade --all-branches para incluirla");
    }

    if entry.ahead == 0 {
        if scope.keep {
            return skip("ya está mergeada y --keep conserva su worktree y su rama");
        }
        if in_use {
            return skip("ya está mergeada, pero es el worktree desde el que se ejecuta la herramienta: ejecútala desde otro directorio para limpiarlo");
        }
        let removed = if entry.worktree.is_some() { "se eliminan su worktree y su rama" } else { "se elimina la rama" };
        return (Action::Cleanup, format!("ya está mergeada (0 commits por delante): {removed}"));
    }
    let mut reason = format!("{} por delante", commits(entry.ahead));
    if entry.behind > 0 {
        let update = if scope.strategy == Strategy::Rebase { "rebase" } else { "merge" };
        reason.push_str(&format!("; la base avanzó {}: antes se actualiza con {update}", commits(entry.behind)));
    }
    if entry.worktree.is_none() {
        reason.push_str("; sin worktree: se usa uno temporal");
    }
    if in_use && !scope.keep {
        reason.push_str("; no se limpia: es el worktree desde el que se ejecuta la herramienta");
    }
    (Action::Integrate, reason)
}

fn commits(count: u64) -> String {
    if count == 1 {
        "1 commit".to_owned()
    } else {
        format!("{count} commits")
    }
}

/// Why nothing at all may be applied: the base branch must be checked out somewhere, with no
/// operation in progress and no uncommitted change to a tracked file. Untracked files do not
/// block: git itself refuses a merge that would overwrite one, and nothing else touches them.
fn base_blockers(repo: &Path, base: &Base) -> Vec<String> {
    let facts = match status::of_branch(repo, base, &base.branch) {
        Ok(Some(facts)) => facts,
        Ok(None) => return vec![format!("la rama base {} ya no existe", base.branch)],
        Err(problem) => return vec![problem],
    };
    let Some(worktree) = facts.worktree.as_ref().filter(|_| !facts.prunable) else {
        return vec![format!("la rama base {} no está en ningún worktree: haz checkout de ella en uno", base.branch)];
    };
    let mut blockers = Vec::new();
    let place = format!("el worktree de la rama base {} ({})", base.branch, worktree.display());
    if let Some(operation) = facts.operation {
        blockers.push(format!("{place} tiene un {} en curso: termínalo o abórtalo antes", operation.token()));
    }
    match git::stdout_of(worktree, &["status", "--porcelain", "--untracked-files=no"]) {
        Ok(changes) if changes.trim().is_empty() => {}
        Ok(changes) => blockers.push(format!(
            "{place} tiene cambios sin commitear en {}: haz commit o guárdalos antes",
            if changes.lines().count() == 1 { "1 archivo versionado".to_owned() } else { format!("{} archivos versionados", changes.lines().count()) }
        )),
        Err(problem) => blockers.push(problem),
    }
    blockers
}

/// How one entry ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The branch is in the base.
    Integrated,
    /// An already-merged branch was removed.
    Cleaned,
    /// Left alone, as planned or because it no longer qualified for a cleanup.
    Skipped,
    /// Updating it with the base stopped on conflicts; the update was aborted.
    Conflict,
    /// A verification step failed or timed out; the base was not touched.
    VerificationFailed,
    /// A git step failed for another reason; the detail says where things were left.
    Failed,
    /// The run stopped or was refused before reaching it.
    NotAttempted,
    /// An already-merged branch could not be removed. A warning: nothing was lost.
    NotCleaned,
}

impl Outcome {
    pub fn token(self) -> &'static str {
        match self {
            Outcome::Integrated => "integrated",
            Outcome::Cleaned => "cleaned",
            Outcome::Skipped => "skipped",
            Outcome::Conflict => "conflict",
            Outcome::VerificationFailed => "verification-failed",
            Outcome::Failed => "failed",
            Outcome::NotAttempted => "not-attempted",
            Outcome::NotCleaned => "not-cleaned",
        }
    }

    /// The run cannot go on after this.
    fn stops(self) -> bool {
        matches!(self, Outcome::Conflict | Outcome::VerificationFailed | Outcome::Failed)
    }
}

/// What happened to the worktree and the branch of an entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cleanup {
    /// Nothing was to be removed (skipped, stopped, not attempted).
    None,
    /// Worktree removed (if it had one) and branch deleted.
    Done,
    /// Deliberately left in place, for this reason.
    Kept(String),
    /// Removal failed, with git's message. The integration, if any, stands.
    Failed(String),
}

impl Cleanup {
    pub fn token(&self) -> &'static str {
        match self {
            Cleanup::None => "none",
            Cleanup::Done => "done",
            Cleanup::Kept(_) => "kept",
            Cleanup::Failed(_) => "failed",
        }
    }

    pub fn detail(&self) -> Option<&str> {
        match self {
            Cleanup::Kept(detail) | Cleanup::Failed(detail) => Some(detail),
            Cleanup::None | Cleanup::Done => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryResult {
    pub entry: PlanEntry,
    pub outcome: Outcome,
    /// What happened and where things were left, in Spanish.
    pub detail: String,
    /// Files with conflicts when the outcome is [`Outcome::Conflict`].
    pub conflicted_files: Vec<String>,
    /// The verification of this branch, when one ran.
    pub verification: Option<verify::Report>,
    pub cleanup: Cleanup,
}

impl EntryResult {
    fn new(entry: &PlanEntry, outcome: Outcome, detail: impl Into<String>) -> Self {
        EntryResult { entry: entry.clone(), outcome, detail: detail.into(), conflicted_files: Vec::new(), verification: None, cleanup: Cleanup::None }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// One result per plan entry, in plan order.
    pub results: Vec<EntryResult>,
    /// Why nothing was done at all, when the run was refused.
    pub refused: Vec<String>,
}

impl Report {
    /// Every entry that was to be acted on was dealt with. A failed removal is a warning and
    /// does not count against this.
    pub fn completed(&self) -> bool {
        self.refused.is_empty() && self.results.iter().all(|result| !result.outcome.stops() && result.outcome != Outcome::NotAttempted)
    }
}

/// What [`apply`] tells its caller while it works.
pub enum Progress<'a> {
    /// A branch is about to be updated and verified; step output may follow.
    EntryStarted(&'a PlanEntry),
    Verification(verify::Event<'a>),
    EntryFinished(&'a EntryResult),
}

/// Executes a plan. This is the explicit confirmation: nothing asks again.
pub fn apply(plan: &Plan, observer: &mut dyn FnMut(Progress)) -> Report {
    let mut report = Report { results: Vec::new(), refused: Vec::new() };
    // Facts may have changed since the plan was shown; the preconditions are read again.
    let blockers = base_blockers(&plan.checkout, &plan.base);
    let base_worktree = match (&plan.base_worktree, blockers.is_empty()) {
        (Some(path), true) => path.clone(),
        _ => {
            report.refused = if blockers.is_empty() { vec![format!("la rama base {} no está en ningún worktree", plan.base.branch)] } else { blockers };
            for entry in &plan.entries {
                let result = match entry.action {
                    Action::Skip => EntryResult::new(entry, Outcome::Skipped, entry.reason.clone()),
                    _ => EntryResult::new(entry, Outcome::NotAttempted, "la ejecución se rechazó antes de empezar"),
                };
                observer(Progress::EntryFinished(&result));
                report.results.push(result);
            }
            return report;
        }
    };

    let run = Run { plan, base_worktree: &base_worktree };
    let mut stopped = false;
    for entry in &plan.entries {
        let result = match entry.action {
            Action::Skip => EntryResult::new(entry, Outcome::Skipped, entry.reason.clone()),
            _ if stopped => EntryResult::new(entry, Outcome::NotAttempted, ""),
            Action::Cleanup => run.cleanup(entry),
            Action::Integrate if plan.verification_missing() => EntryResult::new(
                entry,
                Outcome::NotAttempted,
                format!("no hay verificación configurada en el checkout de la rama base (define los pasos en su {CONFIG_FILE} o usa --verify none)"),
            ),
            Action::Integrate => {
                observer(Progress::EntryStarted(entry));
                run.integrate(entry, observer)
            }
        };
        stopped |= result.outcome.stops();
        observer(Progress::EntryFinished(&result));
        report.results.push(result);
    }
    report
}

/// One execution of a plan against the base checkout.
struct Run<'a> {
    plan: &'a Plan,
    base_worktree: &'a Path,
}

impl Run<'_> {
    fn base(&self) -> &str {
        &self.plan.base.branch
    }

    /// Reads the branch's facts again and says why it can no longer be acted on, if so.
    fn recheck(&self, entry: &PlanEntry, branch: &str) -> Result<Entry, String> {
        let facts = status::of_branch(self.base_worktree, &self.plan.base, branch)?.ok_or("la rama ya no existe")?;
        if facts.worktree != entry.worktree {
            return Err("su worktree ya no es el del plan".to_owned());
        }
        if facts.worktree.is_some() {
            if facts.prunable {
                return Err("el directorio de su worktree ya no existe".to_owned());
            }
            if facts.locked.is_some() {
                return Err("su worktree está ahora bloqueado".to_owned());
            }
            if let Some(operation) = facts.operation {
                return Err(format!("hay un {} en curso en su worktree", operation.token()));
            }
            if facts.uncommitted != Some(0) {
                return Err("su worktree tiene ahora cambios sin commitear".to_owned());
            }
        }
        Ok(facts)
    }

    fn integrate(&self, entry: &PlanEntry, observer: &mut dyn FnMut(Progress)) -> EntryResult {
        let Some(branch) = entry.branch.as_deref() else { return EntryResult::new(entry, Outcome::Skipped, entry.reason.clone()) };
        // 1. The base moved with every earlier integration: read this branch again.
        let facts = match self.recheck(entry, branch) {
            Ok(facts) => facts,
            Err(change) => return EntryResult::new(entry, Outcome::Failed, format!("cambió desde el plan ({change}); no se tocó")),
        };
        if facts.ahead == 0 {
            // An earlier integration already brought its commits in.
            return self.remove(entry, branch, "ya estaba integrada en la base");
        }

        // A branch without a worktree is checked out in a temporary one for the update and
        // the verification, and that worktree is removed whatever happens.
        let temporary = entry.worktree.is_none();
        let worktree = match &entry.worktree {
            Some(path) => path.clone(),
            None => match self.add_temporary_worktree(branch) {
                Ok(path) => path,
                Err(problem) => return EntryResult::new(entry, Outcome::Failed, format!("no se pudo crear el worktree temporal: {problem}")),
            },
        };
        let mut result = self.integrate_in(entry, branch, &facts, &worktree, observer);
        if temporary {
            if let Err(problem) = self.remove_temporary_worktree(&worktree) {
                result.detail.push_str(&format!("; no se pudo eliminar el worktree temporal {}: {problem}", worktree.display()));
            }
        }
        if result.outcome != Outcome::Integrated {
            return result;
        }

        // 6. The branch is in the base: its worktree and the branch itself can go.
        result.cleanup = if self.plan.keep {
            Cleanup::Kept("--keep".to_owned())
        } else if entry.in_use {
            Cleanup::Kept("es el worktree desde el que se ejecuta la herramienta".to_owned())
        } else {
            match self.remove_worktree_and_branch(entry.worktree.as_deref(), branch) {
                Ok(()) => Cleanup::Done,
                Err(problem) => Cleanup::Failed(problem),
            }
        };
        result
    }

    /// Step 6: `git worktree remove` (never forced) and then `git branch -d` (never `-D`: git
    /// decides whether the branch is merged). The error says exactly what was left.
    fn remove_worktree_and_branch(&self, worktree: Option<&Path>, branch: &str) -> Result<(), String> {
        if let Some(path) = worktree {
            run_git(self.base_worktree, &["worktree", "remove", &path.to_string_lossy()])
                .map_err(|problem| format!("no se pudo eliminar su worktree y la rama se conserva: {problem}"))?;
        }
        run_git(self.base_worktree, &["branch", "-d", branch]).map_err(|problem| {
            let removed = if worktree.is_some() { "se eliminó su worktree, pero " } else { "" };
            format!("{removed}la rama se conserva porque git no la borra: {problem}")
        })
    }

    /// Steps 2 to 5 for one branch checked out at `worktree`.
    fn integrate_in(&self, entry: &PlanEntry, branch: &str, facts: &Entry, worktree: &Path, observer: &mut dyn FnMut(Progress)) -> EntryResult {
        let base = self.base();
        let rebase = self.plan.strategy == Strategy::Rebase;
        let mut updated = false;

        // 2. Bring the base into the branch, in the branch's own worktree.
        if facts.behind > 0 {
            let base_ref = merge_name(worktree, base);
            let update: &[&str] = if rebase { &["rebase", &base_ref] } else { &["merge", "--no-edit", &base_ref] };
            let name = update[0];
            if let Err(problem) = run_git(worktree, update) {
                // 3. A conflict is never resolved here: list the files, abort, check, stop.
                let files = git::stdout_of(worktree, &["diff", "--name-only", "--diff-filter=U"]).unwrap_or_default();
                let files: Vec<String> = files.lines().map(str::trim).filter(|file| !file.is_empty()).map(str::to_owned).collect();
                let aborted = match status::operation_in(worktree) {
                    Some(_) => run_git(worktree, &[name, "--abort"]),
                    None => Ok(()),
                };
                let restored = aborted.and_then(|()| self.check_restored(worktree, branch, facts.head.as_deref()));
                let left = match &restored {
                    Ok(()) => format!("se abortó el {name}; la rama y su worktree quedan como estaban"),
                    Err(problem) => format!("no se pudo dejar la rama como estaba ({problem}): revisa {}", worktree.display()),
                };
                let mut result = if files.is_empty() {
                    EntryResult::new(entry, Outcome::Failed, format!("el {name} con {base} falló: {problem}; {left}"))
                } else {
                    EntryResult::new(entry, Outcome::Conflict, left)
                };
                result.conflicted_files = files;
                return result;
            }
            updated = true;
        }

        // 4. The gate, with the base checkout's steps, run where the branch is checked out.
        let mut verification = None;
        if let Some(steps) = &self.plan.verification {
            let report = verify::run(worktree, steps, &mut |event| observer(Progress::Verification(event)));
            let passed = report.outcome() == verify::Outcome::Passed;
            let failed_step = report.steps.last().map(|step| (step.step.command_line(), step.status, step.exit_code));
            verification = Some(report);
            if !passed {
                let step = match failed_step {
                    Some((command, verify::StepStatus::TimedOut, _)) => format!("{command} (tiempo agotado)"),
                    Some((command, _, Some(code))) => format!("{command} (código {code})"),
                    Some((command, _, None)) => format!("{command} (no se pudo ejecutar)"),
                    None => "no había pasos que ejecutar".to_owned(),
                };
                let left = if updated {
                    format!("la rama conserva la actualización con {base} para que puedas corregirla; {base} no cambió")
                } else {
                    format!("ni la rama ni {base} cambiaron")
                };
                let mut result = EntryResult::new(entry, Outcome::VerificationFailed, format!("{step}; {left}"));
                result.verification = verification;
                return result;
            }
        }

        // 5. Into the base, in the base's worktree. The branch already contains the base, so
        // this cannot conflict unless the base moved meanwhile.
        let stop = |detail: String, verification: Option<verify::Report>| {
            let mut result = EntryResult::new(entry, Outcome::Failed, detail);
            result.verification = verification;
            result
        };
        let base_before = match self.base_ready() {
            Ok(tip) => tip,
            Err(problem) => return stop(format!("{problem}; {base} no cambió"), verification),
        };
        let branch_ref = merge_name(self.base_worktree, branch);
        let merge: &[&str] = if rebase { &["merge", "--ff-only", &branch_ref] } else { &["merge", "--no-ff", "--no-edit", &branch_ref] };
        if let Err(problem) = run_git(self.base_worktree, merge) {
            let aborted = match status::operation_in(self.base_worktree) {
                Some(_) => run_git(self.base_worktree, &["merge", "--abort"]),
                None => Ok(()),
            };
            let untouched = aborted.and_then(|()| match git::stdout_of(self.base_worktree, &["rev-parse", &format!("refs/heads/{base}")]) {
                Ok(tip) if tip == base_before => Ok(()),
                Ok(_) => Err(format!("{base} se movió")),
                Err(problem) => Err(problem),
            });
            let left = match untouched {
                Ok(()) => format!("{base} quedó como estaba"),
                Err(problem) => format!("no se pudo comprobar el estado de {base} ({problem}): revisa {}", self.base_worktree.display()),
            };
            let kept = if updated { format!("; la rama conserva la actualización con {base}") } else { String::new() };
            return stop(format!("no se pudo integrar en {base}: {problem}; {left}{kept}"), verification);
        }

        let mut result = EntryResult::new(entry, Outcome::Integrated, format!("en {base}"));
        result.verification = verification;
        result
    }

    /// The base worktree still has the base branch checked out with nothing in progress;
    /// returns the base tip.
    fn base_ready(&self) -> Result<String, String> {
        let base = self.base();
        let head = git::stdout_of(self.base_worktree, &["symbolic-ref", "--quiet", "--short", "HEAD"]).unwrap_or_default();
        if head != base {
            return Err(format!("{} ya no tiene {base} en checkout", self.base_worktree.display()));
        }
        if let Some(operation) = status::operation_in(self.base_worktree) {
            return Err(format!("hay un {} en curso en el worktree de {base}", operation.token()));
        }
        git::stdout_of(self.base_worktree, &["rev-parse", &format!("refs/heads/{base}")])
    }

    /// After an aborted update: the branch is checked out, at the tip it had, with a clean tree.
    fn check_restored(&self, worktree: &Path, branch: &str, tip_before: Option<&str>) -> Result<(), String> {
        let head = git::stdout_of(worktree, &["symbolic-ref", "--quiet", "--short", "HEAD"])?;
        let tip = git::stdout_of(worktree, &["rev-parse", &format!("refs/heads/{branch}")])?;
        let changes = git::stdout_of(worktree, &["status", "--porcelain"])?;
        if head != branch {
            Err(format!("HEAD quedó en {head}"))
        } else if Some(tip.as_str()) != tip_before {
            Err(format!("la rama quedó en {tip}"))
        } else if !changes.trim().is_empty() {
            Err("quedaron cambios sin commitear".to_owned())
        } else {
            Ok(())
        }
    }

    /// A `cleanup` entry: only step 6, after checking again that it is still fully merged.
    fn cleanup(&self, entry: &PlanEntry) -> EntryResult {
        let Some(branch) = entry.branch.as_deref() else { return EntryResult::new(entry, Outcome::Skipped, entry.reason.clone()) };
        match self.recheck(entry, branch) {
            Ok(facts) if facts.ahead == 0 => self.remove(entry, branch, ""),
            Ok(_) => EntryResult::new(entry, Outcome::Skipped, "ya no está mergeada: tiene commits nuevos; no se tocó"),
            Err(change) => EntryResult::new(entry, Outcome::Skipped, format!("cambió desde el plan ({change}); no se tocó")),
        }
    }

    /// Removes the worktree (never forced) and deletes the branch (only if git agrees it is
    /// merged). A failure is a warning: nothing has been lost.
    fn remove(&self, entry: &PlanEntry, branch: &str, note: &str) -> EntryResult {
        if self.plan.keep || entry.in_use {
            let why = if self.plan.keep { "--keep" } else { "es el worktree desde el que se ejecuta la herramienta" };
            let mut result = EntryResult::new(entry, Outcome::Skipped, format!("{note}{}se conserva: {why}", if note.is_empty() { "" } else { "; " }));
            result.cleanup = Cleanup::Kept(why.to_owned());
            return result;
        }
        match self.remove_worktree_and_branch(entry.worktree.as_deref(), branch) {
            Ok(()) => {
                let what = if entry.worktree.is_some() { "worktree y rama eliminados" } else { "rama eliminada" };
                let mut result = EntryResult::new(entry, Outcome::Cleaned, if note.is_empty() { what.to_owned() } else { format!("{note}; {what}") });
                result.cleanup = Cleanup::Done;
                result
            }
            Err(problem) => {
                let mut result = EntryResult::new(entry, Outcome::NotCleaned, problem.clone());
                result.cleanup = Cleanup::Failed(problem);
                result
            }
        }
    }

    fn add_temporary_worktree(&self, branch: &str) -> Result<PathBuf, String> {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_nanos());
        let path = env::temp_dir().join(format!("aether-worktrees-integrate-{}-{nanos}", std::process::id()));
        run_git(self.base_worktree, &["worktree", "add", &path.to_string_lossy(), branch])?;
        Ok(path)
    }

    /// Removes a worktree this run created. It holds nothing of the user's: the branch's
    /// commits are in the repository. If git refuses (a verification left files behind), the
    /// directory is deleted and git is told again, which then only drops its bookkeeping.
    fn remove_temporary_worktree(&self, path: &Path) -> Result<(), String> {
        let shown = path.to_string_lossy();
        if run_git(self.base_worktree, &["worktree", "remove", &shown]).is_ok() {
            return Ok(());
        }
        fs::remove_dir_all(path).map_err(|error| error.to_string())?;
        run_git(self.base_worktree, &["worktree", "remove", &shown])
    }
}

/// How to name a branch to `git merge` or `git rebase`. The short name gives the commit message
/// a person would get ("Merge branch 'x'"), but only when git resolves it to that branch: with
/// a tag of the same name around, the full ref is the only safe spelling.
fn merge_name(cwd: &Path, branch: &str) -> String {
    let full = format!("refs/heads/{branch}");
    match git::run(cwd, ["rev-parse", "--symbolic-full-name", branch]) {
        Ok(output) if output.success() && output.stdout.trim() == full => branch.to_owned(),
        _ => full,
    }
}

/// Runs a git command that changes something; a failure carries git's own words.
fn run_git(cwd: &Path, args: &[&str]) -> Result<(), String> {
    let output = git::run(cwd, args)?;
    if output.success() {
        return Ok(());
    }
    let said = if output.stderr.trim().is_empty() { output.stdout.trim() } else { output.stderr.trim() };
    // Git's hints suggest ways around its own refusal (`branch -D`, `--force`): not passed on.
    let said: Vec<&str> = said.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with("hint:")).collect();
    Err(if said.is_empty() { format!("git {} terminó con error", args[0]) } else { said.join(" / ") })
}
