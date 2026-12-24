//! Opt-in atomic merge: user branches stay untouched while a detached candidate is checked.
use super::*;

/// Checks the requested quick/full gate once on the exact combined merge commit, then
/// fast-forwards the base to that commit. Sources are never updated during preparation.
/// A failed preparation or gate moves no user branch and performs no source cleanup.
/// Verification evidence belongs to the first integrating entry only, not to each branch.
/// Ineligible plans execute with [`apply`] unchanged.
pub fn apply_batch(plan: &Plan, observer: &mut dyn FnMut(Progress)) -> Report {
    if !plan.verifies_batch() {
        return apply(plan, observer);
    }
    let Some(base_worktree) = plan.base_worktree.as_deref() else { return apply(plan, observer) };
    apply_candidate(plan, base_worktree, None, observer)
}

/// Strict, opt-in execution for an approved project. Even a single diverged
/// branch must be checked on a detached candidate, never on the agent's tree.
/// Refuse rather than falling back to a per-branch update or cleanup.
pub fn apply_verified_merge(plan: &Plan, approved_base: &str, observer: &mut dyn FnMut(Progress)) -> Report {
    let refuse = |reason: &str| Report { results: Vec::new(), refused: vec![reason.to_owned()] };
    let Some(base_worktree) = plan.base_worktree.as_deref() else { return refuse("no hay worktree para la base") };
    if approved_base.is_empty() || !plan.blockers.is_empty() || plan.strategy != Strategy::Merge
        || plan.verify != VerifyChoice::Full || !plan.keep || plan.discard_ignored
        || !plan.verification.as_ref().is_some_and(|v| v.level == verify::Level::Full && !v.steps.is_empty())
        || plan.entries.is_empty() || plan.entries.iter().any(|e| e.action != Action::Integrate || e.head.is_none()) {
        return refuse("el plan no permite una fusión aislada con verificación completa");
    }
    apply_candidate(plan, base_worktree, Some(approved_base), observer)
}

fn apply_candidate(plan: &Plan, base_worktree: &Path, approved_base: Option<&str>, observer: &mut dyn FnMut(Progress)) -> Report {
    let run = Run { plan, base_worktree };
    let first = plan.entries.iter().position(|entry| entry.action == Action::Integrate).unwrap();
    let mut failure = None;
    let mut evidence = None;
    let mut temporary = None;
    let mut succeeded = false;
    let preparation = (|| -> Result<(), String> {
        let before = run.batch_ready()?;
        if approved_base.is_some_and(|tip| tip != before) {
            return Err("la base cambió desde la confirmación; no se tocó ninguna rama".into());
        }
        for entry in plan.entries.iter().filter(|entry| entry.action == Action::Integrate) {
            run.batch_source(entry)?;
        }
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_nanos());
        // The project runner creates its test roots beside the checkout. On Windows,
        // moving them under the system TEMP (AppData) can invalidate the entire suite.
        let parent = base_worktree.parent().ok_or("no se encontró dónde preparar el lote")?;
        // Git also embeds this name in .git/worktrees/<name> when merging.
        // Reserve it atomically, keeping both Windows paths short.
        let path = parent.join(format!("aeb-{:x}-{nanos:x}", std::process::id()));
        fs::create_dir(&path).map_err(|err| format!("no se pudo reservar {}: {err}", path.display()))?;
        temporary = Some(path.clone());
        run_git(base_worktree, &["worktree", "add", "--detach", &path.to_string_lossy(), &before])?;
        candidate_ready(&path, &before)?;
        for (index, entry) in plan.entries.iter().enumerate().filter(|(_, entry)| entry.action == Action::Integrate) {
            observer(Progress::EntryStarted(entry));
            let tip = run.batch_source(entry)?;
            if let Err(problem) = run_git(&path, &["merge", "--no-ff", "--no-edit", &tip]) {
                let files = git::stdout_of(&path, &["diff", "--name-only", "--diff-filter=U"])
                    .unwrap_or_default().lines().filter(|s| !s.is_empty()).map(str::to_owned).collect::<Vec<_>>();
                let aborted = if status::operation_in(&path).is_some() { run_git(&path, &["merge", "--abort"]) } else { Ok(()) };
                let mut result = EntryResult::new(entry, if files.is_empty() { Outcome::Failed } else { Outcome::Conflict },
                    format!("no se pudo preparar el lote: {problem}; las ramas originales y {} no cambiaron", run.base()));
                if let Err(left) = aborted { result.detail.push_str(&format!("; no se pudo abortar: {left}")); }
                result.conflicted_files = files;
                failure = Some((index, result));
                return Err("se detuvo la preparación del lote".to_owned());
            }
        }
        let candidate = git::stdout_of(&path, &["rev-parse", "HEAD"])?;
        candidate_ready(&path, &candidate)?;
        // Hooks may return success after moving detached HEAD. The gate must see every
        // planned tip and the original target, not just whichever commit a hook left.
        for tip in std::iter::once(before.as_str()).chain(plan.entries.iter().filter(|e| e.action == Action::Integrate).filter_map(|e| e.head.as_deref())) {
            // Ask about commits directly: a revision range can also be probed as a
            // filename, which fails for deep but otherwise valid Windows checkouts.
            let ancestry = git::run(&path, ["merge-base", "--is-ancestor", tip, &candidate])?;
            match ancestry.code {
                Some(0) => {}
                Some(1) => return Err("el candidato ya no contiene todos los commits del lote; no se integró".to_owned()),
                _ => return Err(format!("no se pudo verificar el historial del lote: {}", ancestry.stderr.trim())),
            }
        }
        run.batch_unchanged(&before)?;
        run.nothing_overwritten_ref(&candidate)?;
        let verification = verify::run(&path, plan.verification.as_ref().unwrap(), &mut |event| observer(Progress::Verification(event)));
        let passed = verification.outcome() == verify::Outcome::Passed;
        if !passed {
            let mut result = EntryResult::new(&plan.entries[first], Outcome::VerificationFailed,
                format!("{}; falló la verificación del lote; {} y las ramas originales no cambiaron", failed_step(&verification), run.base()));
            result.verification = Some(verification);
            failure = Some((first, result));
            return Err("falló la verificación del lote".to_owned());
        }
        evidence = Some(verification);
        // A passing command is not proof if it modified the checkout it checked.
        candidate_ready(&path, &candidate)?;
        run.batch_unchanged(&before)?;
        run.nothing_overwritten_ref(&candidate)?;
        if let Err(problem) = run_git(base_worktree, &["merge", "--ff-only", &candidate]) {
            let abort = if status::operation_in(base_worktree).is_some() { run_git(base_worktree, &["merge", "--abort"]) } else { Ok(()) };
            return Err(format!("no se pudo actualizar {}: {problem}; aborto: {abort:?}; revisa el worktree base", run.base()));
        }
        if run.batch_ready()? != candidate {
            return Err("la base no quedó en el commit verificado; revisa su worktree".to_owned());
        }
        succeeded = true;
        Ok(())
    })();
    if let Err(problem) = preparation {
        if failure.is_none() {
            failure = Some((first, EntryResult::new(&plan.entries[first], Outcome::Failed, problem)));
        }
    }
    // Never force-delete even a temporary checkout: hooks and gates may have put files
    // there. Keep it, with its exact path, if ordinary Git removal refuses.
    let leftover = temporary.and_then(|path| {
        if !run.is_registered(|listed| listed == path) {
            if !path.exists() || fs::remove_dir(&path).is_ok() { return None; }
            return Some(format!("revisa el directorio temporal {}", path.display()));
        }
        // Ordinary `worktree remove` may discard ignored files. Treat unknown ignored
        // contents like source-worktree cleanup does, rather than trusting that command.
        if path.exists() {
            let keep = match ignored::scan(&path, &plan.regenerable) {
                Ok(found) if found.precious.is_empty() && found.nested.is_empty() => None,
                Ok(_) => Some("contiene archivos ignorados o repositorios anidados".to_owned()),
                Err(problem) => Some(format!("no se pudieron inspeccionar los archivos ignorados: {problem}")),
            };
            if let Some(reason) = keep { return Some(format!("se conserva el worktree temporal {}: {reason}", path.display())); }
        }
        match run_git(base_worktree, &["worktree", "remove", &path.to_string_lossy()]) {
            Ok(()) => None,
            Err(problem) => Some(format!("se conserva el worktree temporal {}: {problem}", path.display())),
        }
    });
    let mut report = Report { results: Vec::new(), refused: Vec::new() };
    for (index, entry) in plan.entries.iter().enumerate() {
        let mut result = if failure.as_ref().is_some_and(|(failed, _)| *failed == index) {
            failure.take().unwrap().1
        } else if entry.action == Action::Skip {
            EntryResult::new(entry, Outcome::Skipped, entry.reason.clone())
        } else if !succeeded {
            EntryResult::new(entry, Outcome::NotAttempted, "el lote no se integró; no se limpió ninguna rama")
        } else if entry.action == Action::Cleanup {
            run.cleanup(entry)
        } else {
            let mut result = EntryResult::new(entry, Outcome::Integrated, format!("en {}; verificación única del lote", run.base()));
            result.cleanup = if plan.keep {
                Cleanup::Kept("--keep".to_owned())
            } else if entry.in_use {
                Cleanup::Kept("es el worktree desde el que se ejecuta la herramienta".to_owned())
            } else {
                // Source facts can still change after the atomic target update. In that
                // case keep the source rather than deleting work created concurrently.
                match run.batch_source(entry) {
                    Ok(_) => run.clean_up(entry.worktree.as_deref(), entry.branch.as_deref().unwrap()),
                    Err(problem) => Cleanup::Kept(problem),
                }
            };
            result
        };
        if index == first {
            if evidence.is_some() { result.verification = evidence.take(); }
            if let Some(left) = &leftover { result.detail.push_str(&format!("; {left}")); }
        }
        observer(Progress::EntryFinished(&result));
        report.results.push(result);
    }
    report
}

impl Run<'_> {
    fn batch_source(&self, entry: &PlanEntry) -> Result<String, String> {
        let branch = entry.branch.as_deref().ok_or("el lote contiene una entrada sin rama")?;
        let facts = self.recheck(entry, branch)?;
        if facts.head.is_none() || facts.head != entry.head {
            return Err(format!("{branch} cambió desde el plan; no se tocó"));
        }
        Ok(facts.head.unwrap())
    }

    fn batch_ready(&self) -> Result<String, String> {
        let blockers = base_blockers(&self.plan.checkout, &self.plan.base);
        if !blockers.is_empty() { return Err(blockers.join("; ")); }
        self.base_ready()
    }

    fn batch_unchanged(&self, before: &str) -> Result<(), String> {
        if self.batch_ready()? != before { return Err("la base cambió durante la preparación; no se integró el lote".to_owned()); }
        for entry in self.plan.entries.iter().filter(|entry| entry.action == Action::Integrate) {
            self.batch_source(entry)?;
        }
        Ok(())
    }
}

fn candidate_ready(path: &Path, expected: &str) -> Result<(), String> {
    let head = git::stdout_of(path, &["rev-parse", "HEAD"])?;
    let attached = git::run(path, ["symbolic-ref", "--quiet", "HEAD"])?;
    let changes = status::local_changes(path, false)?;
    if head != expected || attached.success() || changes.total() != 0 || status::operation_in(path).is_some() {
        return Err(format!("el checkout temporal {} cambió; no se integró el lote", path.display()));
    }
    Ok(())
}
