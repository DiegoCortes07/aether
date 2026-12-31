//! Integrating branches into the base, in a safe order.
//!
//! [`plan`] only reads; [`apply`] is the one place in the crate that changes a repository, and
//! it is deliberately narrow. It never contacts a remote, never forces anything, never deletes
//! a branch git does not consider merged and never removes a worktree that holds something
//! git would not bring back: uncommitted changes (visible or hidden by index flags), ignored
//! files outside regenerable directories, nested repositories. A conflict is aborted, never
//! resolved, and stops the run.
use crate::{
    base::{self, Base},
    config::{self, Strategy, CONFIG_FILE},
    git,
    ignored::{self, Ignored},
    status::{self, Entry, State},
    verify,
};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::Stdio,
    time::{SystemTime, UNIX_EPOCH},
};

mod batch;
pub use batch::{
    apply_batch,
    apply_batch_with_memory_peaks,
    apply_verified_merge,
    apply_verified_merge_resolving,
    apply_verified_merge_resolving_with_memory_peaks,
};

/// Refuses a candidate that would replace an untracked or ignored path in the target worktree.
/// Shared by batch integration and the single-mission `/merge` path.
pub fn nothing_overwritten_ref(base_worktree: &Path, base: &str, candidate_ref: &str) -> Result<(), String> {
    let base_ref = format!("refs/heads/{base}");
    let added = git::stdout_of(base_worktree, &["diff", "--name-only", "-z", "--no-renames", "--diff-filter=A", &base_ref, candidate_ref, "--"])?;
    let mut present = Vec::new();
    for path in added.split('\0').filter(|path| !path.is_empty()) {
        let target = base_worktree.join(path);
        // A file standing where the branch needs a directory is in the way as well.
        let blocked_above = target.ancestors().skip(1).take_while(|ancestor| *ancestor != base_worktree).any(|ancestor| fs::symlink_metadata(ancestor).is_ok_and(|kind| !kind.is_dir()));
        let occupied = match fs::symlink_metadata(&target) {
            // A directory there only matters when the base tracks nothing inside it.
            Ok(kind) if kind.is_dir() => git::stdout_of(base_worktree, &["--literal-pathspecs", "ls-files", "-z", "--", path])?.is_empty(),
            Ok(_) => true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
            Err(_) => true,
        };
        if blocked_above || occupied { present.push(path.to_owned()); }
    }
    if present.is_empty() { return Ok(()); }
    let shown: Vec<&str> = present.iter().take(5).map(String::as_str).collect();
    let more = if present.len() > shown.len() { format!(" … y {} más", present.len() - shown.len()) } else { String::new() };
    Err(format!(
        "no se integró: la rama añade archivos que ya existen, sin seguimiento o ignorados, en el worktree de {base} y git los sobrescribiría: {}{more} (muévelos o bórralos de {})",
        shown.join(", "), base_worktree.display()
    ))
}

/// Replaces one Git conflict hunk. Arguments: branch, literal relative path, marker-delimited
/// conflict, up to three preceding lines, up to three following lines.
pub type ConflictResolver<'a> = dyn FnMut(&str, &str, &str, &str, &str) -> Result<String, String> + 'a;

/// Resolve Git's standard text conflict markers without choosing a side silently.
/// Kept shared by worktree and ordinary local merge integrations.
pub fn resolve_marked_text(
    text: &str,
    branch: &str,
    file: &str,
    resolver: &mut ConflictResolver<'_>,
) -> Result<String, String> {
    batch::resolve_marked_text(text, branch, file, resolver)
}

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
/// configured strategy, the full verification, only branches that have a worktree, and no
/// ignored file ever discarded.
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
    /// Allow removing a worktree that holds ignored files outside regenerable directories.
    /// A nested repository still keeps its worktree.
    pub discard_ignored: bool,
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
    /// Ignored files and directories of its worktree, outside regenerable directories, that
    /// removing the worktree would delete.
    pub ignored: Vec<String>,
    /// Git repositories nested in ignored paths of its worktree: they always keep it in place.
    pub nested: Vec<String>,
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
    pub discard_ignored: bool,
    /// Regenerable directories the base checkout's config adds to the built-in list.
    pub regenerable: Vec<String>,
}

impl Plan {
    /// Whether the opt-in executor can check one combined merge candidate. Other plans
    /// retain the per-branch executor, including explicit `none` and rebase requests.
    pub fn verifies_batch(&self) -> bool {
        self.strategy == Strategy::Merge
            && self.verify != VerifyChoice::None
            && !self.verification_missing()
            && self.verification.as_ref().is_some_and(|plan| !plan.steps.is_empty())
            && self.entries.iter().filter(|entry| entry.action == Action::Integrate).count() >= 2
    }

    /// A verification was asked for but the base checkout neither configures nor detects one:
    /// nothing may be integrated.
    pub fn verification_missing(&self) -> bool {
        self.verify != VerifyChoice::None && self.verification.as_ref().is_none_or(|plan| plan.source == verify::PlanSource::None)
    }
}

/// What the options, the process's own location and the ignored files of each worktree
/// contribute to the plan.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Scope {
    pub only: Vec<String>,
    pub all_branches: bool,
    pub keep: bool,
    pub discard_ignored: bool,
    pub strategy: Strategy,
    /// The worktree the process is running from, if it is one of the repository's.
    pub in_use: Option<PathBuf>,
    /// What git ignores in each worktree that could be removed.
    pub ignored: Vec<(PathBuf, Ignored)>,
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
    // What git would delete without a word if the worktree were removed. Only asked of the
    // worktrees that could be removed at all.
    let removable = |entry: &&Entry| !request.keep && entry.state != State::Base && entry.branch.is_some() && !entry.main_worktree && !entry.prunable && entry.uncommitted == Some(0);
    let ignored = facts
        .iter()
        .filter(removable)
        .filter_map(|entry| entry.worktree.clone())
        .map(|path| {
            let found = ignored::scan(&path, &governing.regenerable).unwrap_or_else(|problem| Ignored { precious: vec![format!("(no se pudieron listar: {problem})")], ..Ignored::default() });
            (path, found)
        })
        .collect();
    let scope = Scope { only: request.only.clone(), all_branches: request.all_branches, keep: request.keep, discard_ignored: request.discard_ignored, strategy, in_use, ignored };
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
        discard_ignored: request.discard_ignored,
        regenerable: governing.regenerable,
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
        let found = entry.worktree.as_ref().and_then(|path| scope.ignored.iter().find(|(scanned, _)| scanned == path)).map(|(_, found)| found);
        let (action, reason) = decide(entry, scope, found);
        let group = match (action, entry.behind) {
            (Action::Cleanup, _) => 0,
            (Action::Integrate, 0) => 1,
            (Action::Integrate, _) => 2,
            // Skipped entries last, the ones without a branch at the very end.
            (Action::Skip, _) => 3 + u8::from(entry.branch.is_none()),
        };
        let date = if action == Action::Skip { None } else { entry.committed_unix };
        planned.push((
            group,
            date,
            PlanEntry {
                branch: entry.branch.clone(),
                worktree: entry.worktree.clone(),
                head: entry.head.clone(),
                action,
                reason,
                ahead: entry.ahead,
                behind: entry.behind,
                in_use: entry.worktree.is_some() && entry.worktree == scope.in_use,
                ignored: found.map_or_else(Vec::new, |found| found.precious.clone()),
                nested: found.map_or_else(Vec::new, |found| found.nested.clone()),
            },
        ));
    }
    // Oldest tip first inside a group, then by name.
    planned.sort_by(|left, right| (left.0, left.1, &left.2.branch, &left.2.worktree).cmp(&(right.0, right.1, &right.2.branch, &right.2.worktree)));
    (planned.into_iter().map(|(_, _, entry)| entry).collect(), out_of_scope)
}

fn decide(entry: &Entry, scope: &Scope, found: Option<&Ignored>) -> (Action, String) {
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
            Some(_) if !entry.hidden.is_empty() => return (Action::Skip, hidden_reason(&entry.hidden)),
            Some(_) => return skip("con cambios sin commitear: haz commit o guarda los cambios antes"),
            None => return skip("no se pudo leer el estado de su worktree"),
        }
    } else if !scope.all_branches {
        return skip("no tiene worktree: añade --all-branches para incluirla");
    }
    // Removing the worktree would delete these without git saying a word.
    let lost = found.filter(|found| found.blocks(scope.discard_ignored)).map(|found| lost_reason(found, scope.discard_ignored));
    let discarded = found.filter(|found| scope.discard_ignored && !found.precious.is_empty()).map(|found| found.precious.join(", "));

    if entry.ahead == 0 {
        if scope.keep {
            return skip("ya está mergeada y --keep conserva su worktree y su rama");
        }
        if in_use {
            return skip("ya está mergeada, pero es el worktree desde el que se ejecuta la herramienta: ejecútala desde otro directorio para limpiarlo");
        }
        if let Some(lost) = lost {
            return (Action::Skip, lost);
        }
        let removed = if entry.worktree.is_some() { "se eliminan su worktree y su rama" } else { "se elimina la rama" };
        let discarded = discarded.map_or_else(String::new, |files| format!("; se descartan los archivos ignorados: {files}"));
        return (Action::Cleanup, format!("ya está mergeada (0 commits por delante): {removed}{discarded}"));
    }
    let mut reason = format!("{} por delante", commits(entry.ahead));
    if entry.behind > 0 {
        let update = if scope.strategy == Strategy::Rebase { "rebase" } else { "merge" };
        reason.push_str(&format!("; la base avanzó {}: antes se actualiza con {update}", commits(entry.behind)));
    }
    if entry.worktree.is_none() {
        reason.push_str("; sin worktree: se usa uno temporal");
    }
    if !scope.keep {
        if in_use {
            reason.push_str("; no se limpia: es el worktree desde el que se ejecuta la herramienta");
        } else if let Some(lost) = lost {
            reason.push_str(&format!("; no se limpiará: {lost}"));
        } else if let Some(files) = discarded {
            reason.push_str(&format!("; al limpiar se descartan los archivos ignorados: {files}"));
        }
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

/// Why a worktree with flagged index entries is left alone.
fn hidden_reason(hidden: &[String]) -> String {
    let shown: Vec<&str> = hidden.iter().take(3).map(String::as_str).collect();
    let more = if hidden.len() > shown.len() { format!(" … y {} más", hidden.len() - shown.len()) } else { String::new() };
    format!(
        "con cambios ocultos por skip-worktree/assume-unchanged: {}{more} (git no los muestra: quita la marca con git update-index y haz commit o descártalos)",
        shown.join(", ")
    )
}

/// Why a worktree is not removed over what git ignores in it.
fn lost_reason(found: &Ignored, discard: bool) -> String {
    if discard || found.precious.is_empty() {
        // Only what `--discard-ignored` can never discard is left to explain.
        let nested = Ignored { precious: Vec::new(), ..found.clone() };
        return format!("contiene repositorios anidados que esta herramienta nunca elimina: {}", nested.describe(5));
    }
    let nested = if found.nested.is_empty() { "" } else { "; un repositorio anidado no se elimina nunca" };
    format!("tiene archivos ignorados que se perderían: {} (guárdalos, o usa --discard-ignored para descartarlos{nested})", found.describe(5))
}

/// Why nothing at all may be applied: the base branch must be checked out somewhere, with no
/// operation in progress and no uncommitted change to a tracked file, visible or hidden by an
/// index flag. Untracked files do not block: they are checked against each branch before it
/// is merged, and nothing else touches them.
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
    match status::local_changes(worktree, false) {
        Ok(changes) => {
            if changes.visible > 0 {
                let files = if changes.visible == 1 { "1 archivo versionado".to_owned() } else { format!("{} archivos versionados", changes.visible) };
                blockers.push(format!("{place} tiene cambios sin commitear en {files}: haz commit o guárdalos antes"));
            }
            if !changes.hidden.is_empty() {
                blockers.push(format!("{place} está {}", hidden_reason(&changes.hidden)));
            }
        }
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
    /// Removed and deleted, but something was left on disk that the note describes (an empty
    /// directory another process was using).
    DoneWithNote(String),
    /// Deliberately left in place, for this reason.
    Kept(String),
    /// Not removed because it would have deleted ignored files or a nested repository.
    Blocked(String),
    /// Removal failed, with git's message. The integration, if any, stands.
    Failed(String),
}

impl Cleanup {
    pub fn token(&self) -> &'static str {
        match self {
            Cleanup::None => "none",
            Cleanup::Done | Cleanup::DoneWithNote(_) => "done",
            Cleanup::Kept(_) => "kept",
            Cleanup::Blocked(_) => "blocked",
            Cleanup::Failed(_) => "failed",
        }
    }

    pub fn detail(&self) -> Option<&str> {
        match self {
            Cleanup::DoneWithNote(detail) | Cleanup::Kept(detail) | Cleanup::Blocked(detail) | Cleanup::Failed(detail) => Some(detail),
            Cleanup::None | Cleanup::Done => None,
        }
    }

    /// The integration or the plan stands, but the user should look at this.
    pub fn is_warning(&self) -> bool {
        matches!(self, Cleanup::DoneWithNote(_) | Cleanup::Blocked(_) | Cleanup::Failed(_))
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
    apply_inner(plan, observer, None)
}

/// Optional measurement path for callers that already record local step results.
/// The ordinary apply path and all integration policy remain unchanged.
pub fn apply_with_memory_peaks(
    plan: &Plan,
    observer: &mut dyn FnMut(Progress),
) -> (Report, Vec<verify::MemoryPeak>) {
    let mut peaks = Vec::new();
    let report = apply_inner(plan, observer, Some(&mut peaks));
    (report, peaks)
}

fn apply_inner(
    plan: &Plan,
    observer: &mut dyn FnMut(Progress),
    peaks: Option<&mut Vec<verify::MemoryPeak>>,
) -> Report {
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

    let mut run = Run { plan, base_worktree: &base_worktree, peaks };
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
    peaks: Option<&'a mut Vec<verify::MemoryPeak>>,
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
            if !facts.hidden.is_empty() {
                return Err(format!("su worktree está ahora {}", hidden_reason(&facts.hidden)));
            }
            if facts.uncommitted != Some(0) {
                return Err("su worktree tiene ahora cambios sin commitear".to_owned());
            }
        }
        Ok(facts)
    }

    fn integrate(&mut self, entry: &PlanEntry, observer: &mut dyn FnMut(Progress)) -> EntryResult {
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
        // A branch that needs no update is exactly what the base will receive: check now,
        // before any verification time is spent, that it would overwrite nothing there.
        if facts.behind == 0 {
            if let Err(problem) = self.nothing_overwritten(branch) {
                return EntryResult::new(entry, Outcome::Failed, format!("{problem}; ni la rama ni {} cambiaron", self.base()));
            }
        }

        // A branch without a worktree is checked out in a temporary one for the update and
        // the verification. Keep it if a hook or the verification left work behind.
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
            if let Err(left) = self.remove_temporary_worktree(&worktree, branch) {
                if result.outcome == Outcome::Integrated {
                    result.cleanup = Cleanup::Blocked(left);
                } else {
                    result.detail.push_str(&format!("; {left}"));
                }
                return result;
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
            self.clean_up(entry.worktree.as_deref(), branch)
        };
        result
    }

    /// Step 6 with its guard: nothing git ignores is deleted behind the user's back.
    fn clean_up(&self, worktree: Option<&Path>, branch: &str) -> Cleanup {
        if let Some(path) = worktree {
            // Read again here, not taken from the plan: a verification may have written files.
            match ignored::scan(path, &self.plan.regenerable) {
                Ok(found) if found.blocks(self.plan.discard_ignored) => return Cleanup::Blocked(lost_reason(&found, self.plan.discard_ignored)),
                Ok(_) => {}
                Err(problem) => return Cleanup::Blocked(format!("no se pudieron listar los archivos ignorados de su worktree ({problem})")),
            }
        }
        match self.remove_worktree_and_branch(worktree, branch) {
            Ok(None) => Cleanup::Done,
            Ok(Some(note)) => Cleanup::DoneWithNote(note),
            Err(problem) => Cleanup::Failed(problem),
        }
    }

    /// `git worktree remove` (never forced) and then `git branch -d` (never `-D`: git decides
    /// whether the branch is merged). `Ok` may carry a note about a directory left on disk;
    /// the error says exactly what was left.
    fn remove_worktree_and_branch(&self, worktree: Option<&Path>, branch: &str) -> Result<Option<String>, String> {
        let mut note = None;
        if let Some(path) = worktree {
            if let Err(problem) = run_git(self.base_worktree, &["worktree", "remove", &path.to_string_lossy()]) {
                // What git says and what it did can differ: on Windows it deletes the files and
                // its own registration, then fails on a directory another process is using.
                if self.is_registered(|listed| listed == path) {
                    return Err(format!("no se pudo eliminar su worktree y la rama se conserva: {problem}"));
                }
                if path.exists() {
                    let contents = if fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_none()) { "vacío" } else { "con archivos" };
                    note = Some(format!("git eliminó el worktree, pero quedó el directorio {} ({contents}; otro proceso lo tiene en uso): bórralo a mano", path.display()));
                }
            }
        }
        match run_git(self.base_worktree, &["branch", "-d", branch]) {
            Ok(()) => Ok(note),
            Err(problem) => {
                let removed = if worktree.is_some() { "se eliminó su worktree, pero " } else { "" };
                let note = note.map_or_else(String::new, |note| format!("; {note}"));
                Err(format!("{removed}la rama se conserva porque git no la borra: {problem}{note}"))
            }
        }
    }

    /// Whether git still lists a worktree. An unreadable list counts as "yes": the caller then
    /// reports the worse case instead of assuming a removal that may not have happened.
    fn is_registered(&self, matches: impl Fn(&Path) -> bool) -> bool {
        git::worktrees(self.base_worktree).map_or(true, |worktrees| worktrees.iter().any(|worktree| matches(&worktree.path)))
    }

    /// Steps 2 to 5 for one branch checked out at `worktree`.
    fn integrate_in(&mut self, entry: &PlanEntry, branch: &str, facts: &Entry, worktree: &Path, observer: &mut dyn FnMut(Progress)) -> EntryResult {
        let base = self.plan.base.branch.as_str();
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
        // Pin both tips after the optional update and before verification. Verification is
        // untrusted code: its success cannot authorize changes it made while running.
        let candidate = match git::stdout_of(worktree, &["rev-parse", &format!("refs/heads/{branch}")]) {
            Ok(tip) => tip,
            Err(problem) => return EntryResult::new(entry, Outcome::Failed, format!("no se pudo fijar la rama candidata: {problem}")),
        };
        let base_before = match self.base_ready() {
            Ok(tip) => tip,
            Err(problem) => return EntryResult::new(entry, Outcome::Failed, format!("{problem}; no se integró")),
        };
        let verification = self.plan.verification.as_ref().map(|steps| {
            let mut forward = |event: verify::Event<'_>| observer(Progress::Verification(event));
            if let Some(peaks) = self.peaks.as_deref_mut() {
                let (report, observed) = verify::run_with_memory_peaks(worktree, steps, &mut forward);
                peaks.extend(observed);
                report
            } else {
                verify::run(worktree, steps, &mut forward)
            }
        });
        // Check even a failed step: it may have moved the branch or left edits to recover.
        let unchanged = self.check_gate(worktree, branch, &candidate, &base_before);
        if let Some(report) = verification.as_ref().filter(|r| r.outcome() != verify::Outcome::Passed) {
            let left = match unchanged {
                Err(problem) => format!("{problem}; no se integró"),
                Ok(()) if updated => format!("la rama conserva la actualización con {base} para que puedas corregirla; {base} no cambió"),
                Ok(()) => format!("ni la rama ni {base} cambiaron"),
            };
            let mut result = EntryResult::new(entry, Outcome::VerificationFailed, format!("{}; {left}", failed_step(report)));
            result.verification = verification;
            return result;
        }

        // 5. Into the base, in the base's worktree. The branch already contains the base, so
        // this cannot conflict unless the base moved meanwhile.
        let stop = |detail: String, verification: Option<verify::Report>| {
            let mut result = EntryResult::new(entry, Outcome::Failed, detail);
            result.verification = verification;
            result
        };
        let kept = if updated { format!("; la rama conserva la actualización con {base}") } else { String::new() };
        if let Err(problem) = unchanged {
            return stop(format!("{problem}; no se integró"), verification);
        }
        if let Err(problem) = self.nothing_overwritten_ref(&candidate) {
            return stop(format!("{problem}; {base} no cambió{kept}"), verification);
        }
        let message = if rebase { None } else {
            match merge_message(self.base_worktree, &candidate, &merge_name(self.base_worktree, branch)) {
                Ok(message) => Some(message),
                Err(problem) => return stop(format!("no se pudo preparar el mensaje de integración ({problem}); {base} no cambió{kept}"), verification),
            }
        };
        let merge = if let Some(message) = message.as_deref() {
            // fmt-merge-msg already included the configured shortlog under the branch
            // name. Do not append a second one naming only the raw object ID.
            run_git(self.base_worktree, &["merge", "--no-ff", "--no-edit", "--no-log", "-m", message, &candidate])
        } else {
            run_git(self.base_worktree, &["merge", "--ff-only", &candidate])
        };
        if let Err(problem) = merge {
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
        // The full ref: a tag named like the base would make the short name ambiguous.
        let head = git::stdout_of(self.base_worktree, &["symbolic-ref", "--quiet", "HEAD"]).unwrap_or_default();
        if head != format!("refs/heads/{base}") {
            return Err(format!("{} ya no tiene {base} en checkout", self.base_worktree.display()));
        }
        if let Some(operation) = status::operation_in(self.base_worktree) {
            return Err(format!("hay un {} en curso en el worktree de {base}", operation.token()));
        }
        git::stdout_of(self.base_worktree, &["rev-parse", &format!("refs/heads/{base}")])
    }

    /// Neither checkout may drift while the gate runs. Check the stable base worktree,
    /// not the caller's path: an earlier entry may already have removed that checkout.
    fn check_gate(&self, worktree: &Path, branch: &str, candidate: &str, base_before: &str) -> Result<(), String> {
        if self.base_ready()? != base_before {
            return Err(format!("{} cambió durante la verificación", self.base()));
        }
        let blockers = base_blockers(self.base_worktree, &self.plan.base);
        if !blockers.is_empty() {
            return Err(blockers.join("; "));
        }
        self.check_restored(worktree, branch, Some(candidate))
            .map_err(|problem| format!("cambió la rama candidata o no se pudo comprobar ({problem})"))
    }

    /// Merging `branch` into the base writes every file the branch has and the base lacks.
    /// None of them is tracked in the base, so one that already exists in the base worktree
    /// is untracked or ignored there: git refuses to overwrite the first kind and silently
    /// overwrites the second. Neither is allowed to happen.
    fn nothing_overwritten(&self, branch: &str) -> Result<(), String> {
        self.nothing_overwritten_ref(&format!("refs/heads/{branch}"))
    }

    /// Also accepts the pinned detached candidate, without creating a temporary branch.
    fn nothing_overwritten_ref(&self, branch_ref: &str) -> Result<(), String> {
        nothing_overwritten_ref(self.base_worktree, self.base(), branch_ref)
    }

    /// After a gate or an aborted update, require the same branch, tip and clean tree.
    fn check_restored(&self, worktree: &Path, branch: &str, tip_before: Option<&str>) -> Result<(), String> {
        let tip = self.clean_checkout_tip(worktree, branch)?;
        if Some(tip.as_str()) != tip_before {
            return Err(format!("la rama quedó en {tip}"));
        }
        Ok(())
    }

    fn clean_checkout_tip(&self, worktree: &Path, branch: &str) -> Result<String, String> {
        let head = git::stdout_of(worktree, &["symbolic-ref", "--quiet", "HEAD"])?;
        if head != format!("refs/heads/{branch}") {
            return Err(format!("HEAD quedó en {head}"));
        }
        if let Some(operation) = status::operation_in(worktree) {
            return Err(format!("hay un {} en curso", operation.token()));
        }
        if status::local_changes(worktree, true)?.total() > 0 {
            return Err("quedaron cambios sin commitear".to_owned());
        }
        git::stdout_of(worktree, &["rev-parse", &head])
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
        let noted = |text: String| if note.is_empty() { text } else { format!("{note}; {text}") };
        if self.plan.keep || entry.in_use {
            let why = if self.plan.keep { "--keep" } else { "es el worktree desde el que se ejecuta la herramienta" };
            let mut result = EntryResult::new(entry, Outcome::Skipped, noted(format!("se conserva: {why}")));
            result.cleanup = Cleanup::Kept(why.to_owned());
            return result;
        }
        let cleanup = self.clean_up(entry.worktree.as_deref(), branch);
        let what = if entry.worktree.is_some() { "worktree y rama eliminados" } else { "rama eliminada" };
        let (outcome, detail) = match &cleanup {
            Cleanup::DoneWithNote(left) => (Outcome::Cleaned, noted(format!("{what}; {left}"))),
            Cleanup::Blocked(reason) => (Outcome::Skipped, noted(reason.clone())),
            Cleanup::Failed(problem) => (Outcome::NotCleaned, noted(problem.clone())),
            Cleanup::Done | Cleanup::Kept(_) | Cleanup::None => (Outcome::Cleaned, noted(what.to_owned())),
        };
        let mut result = EntryResult::new(entry, outcome, detail);
        result.cleanup = cleanup;
        result
    }

    /// Checks `branch` out in a new directory under the system temp dir. If git fails after
    /// creating or registering it, try the same guarded cleanup as after a verification.
    fn add_temporary_worktree(&self, branch: &str) -> Result<PathBuf, String> {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_nanos());
        let path = env::temp_dir().join(format!("aether-worktrees-integrate-{}-{nanos}", std::process::id()));
        match run_git(self.base_worktree, &["worktree", "add", &path.to_string_lossy(), branch]) {
            Ok(()) => Ok(path),
            Err(problem) => Err(match self.remove_temporary_worktree(&path, branch) {
                Ok(()) => problem,
                Err(left) => format!("{problem}; {left}"),
            }),
        }
    }

    /// Even unforced Git removal can discard ignored files and a detached checkout.
    /// Keep unexpected state and report where to inspect it; never delete it recursively.
    fn remove_temporary_worktree(&self, path: &Path, branch: &str) -> Result<(), String> {
        let shown = path.to_string_lossy();
        // The directory name is unique to this run, and git may spell the rest of the path
        // differently (separators, short names), so the name is what identifies it.
        let registered = || self.is_registered(|listed| listed.file_name() == path.file_name());
        if registered() {
            if path.exists() {
                let keep = |why: String| format!("se conserva el worktree temporal {shown}: {why}");
                self.clean_checkout_tip(path, branch).map_err(keep)?;
                let found = ignored::scan(path, &self.plan.regenerable).map_err(keep)?;
                if found.blocks(self.plan.discard_ignored) {
                    return Err(keep(lost_reason(&found, self.plan.discard_ignored)));
                }
            }
            let _ = run_git(self.base_worktree, &["worktree", "remove", &shown]);
        }
        // A failed add or a Windows directory handle may leave an empty placeholder.
        if path.exists() && !registered() {
            let _ = fs::remove_dir(path);
        }
        match (registered(), path.exists()) {
            (false, false) => Ok(()),
            (true, on_disk) => Err(format!(
                "el worktree temporal {shown} sigue registrado en git{}: elimínalo con git worktree remove",
                if on_disk { " y su directorio sigue en disco" } else { "" }
            )),
            (false, true) => Err(format!("el directorio del worktree temporal {shown} sigue en disco (git ya no lo registra): bórralo a mano")),
        }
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

/// Same failure wording for per-branch and combined verification.
fn failed_step(report: &verify::Report) -> String {
    let Some(step) = report.steps.last() else { return "no había pasos que ejecutar".into() };
    let command = step.step.command_line();
    match (step.status, step.exit_code) {
        (verify::StepStatus::TimedOut, _) => format!("{command} (tiempo agotado)"),
        (_, Some(code)) => format!("{command} (código {code})"),
        (_, None) => format!("{command} (no se pudo ejecutar)"),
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

/// Recreate Git's normal merge message for the named branch while the merge itself consumes
/// the immutable object id (never a ref that verification could have moved).
fn merge_message(base_worktree: &Path, candidate: &str, branch: &str) -> Result<String, String> {
    let input = format!("{candidate}\t\tbranch '{branch}' of .\n");
    let mut child = git::command(base_worktree).arg("fmt-merge-msg").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|error| format!("no se pudo iniciar git fmt-merge-msg: {error}"))?;
    child.stdin.take().ok_or("no se pudo escribir el mensaje de integración")?.write_all(input.as_bytes())
        .map_err(|error| format!("no se pudo escribir el mensaje de integración: {error}"))?;
    let output = child.wait_with_output().map_err(|error| format!("no se pudo leer el mensaje de integración: {error}"))?;
    if !output.status.success() { return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned()); }
    let message = String::from_utf8_lossy(&output.stdout).trim_end().to_owned();
    if message.is_empty() { Err("git no produjo un mensaje de integración".into()) } else { Ok(message) }
}

#[cfg(test)]
mod overwrite_tests {
    use super::nothing_overwritten_ref;
    use std::{fs, path::Path, process::Command};

    fn git(dir: &Path, args: &[&str]) {
        let output = Command::new("git").args(args).current_dir(dir).output().unwrap();
        assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    }

    #[test]
    fn a_candidate_is_refused_before_it_can_replace_an_ignored_target_file() {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
        let root = std::env::temp_dir().join(format!("aether-overwrite-{}-{}", std::process::id(), now.as_nanos()));
        fs::create_dir(&root).unwrap();
        {
            git(&root, &["init", "-q", "-b", "main"]);
            git(&root, &["config", "user.name", "Aether Test"]);
            git(&root, &["config", "user.email", "aether@example.invalid"]);
            fs::write(root.join("README.md"), "base\n").unwrap();
            fs::write(root.join(".gitignore"), "private.txt\n").unwrap();
            git(&root, &["add", "README.md", ".gitignore"]);
            git(&root, &["commit", "-qm", "base"]);
            git(&root, &["switch", "-qc", "mission"]);
            fs::write(root.join("private.txt"), "mission content\n").unwrap();
            fs::write(root.join("untracked.txt"), "mission untracked\n").unwrap();
            git(&root, &["add", "-f", "--", "private.txt", "untracked.txt"]);
            git(&root, &["commit", "-qm", "mission file"]);
            let tip = Command::new("git").args(["rev-parse", "HEAD"]).current_dir(&root).output().unwrap();
            assert!(tip.status.success());
            let tip = String::from_utf8_lossy(&tip.stdout).trim().to_owned();
            git(&root, &["switch", "-q", "main"]);
            fs::write(root.join("private.txt"), "user data\n").unwrap();
            fs::write(root.join("untracked.txt"), "also user data\n").unwrap();
            let before = [fs::read(root.join("private.txt")).unwrap(), fs::read(root.join("untracked.txt")).unwrap()];
            let refusal = nothing_overwritten_ref(&root, "main", &tip).unwrap_err();
            assert!(refusal.contains("private.txt"), "the conflict is named: {refusal}");
            assert!(refusal.contains("untracked.txt"), "both conflicts are named: {refusal}");
            assert_eq!([fs::read(root.join("private.txt")).unwrap(), fs::read(root.join("untracked.txt")).unwrap()], before, "preflight is read-only");
        }
        let _ = fs::remove_dir_all(root);
    }
}
