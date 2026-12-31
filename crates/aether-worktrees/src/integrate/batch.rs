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
    apply_candidate(plan, base_worktree, None, observer, None, None)
}

/// Opt-in variant that returns process-tree memory observations separately from
/// the public integration report. Policy and queue behavior are unchanged.
pub fn apply_batch_with_memory_peaks(
    plan: &Plan,
    observer: &mut dyn FnMut(Progress),
) -> (Report, Vec<verify::MemoryPeak>) {
    if !plan.verifies_batch() {
        return super::apply_with_memory_peaks(plan, observer);
    }
    let Some(base_worktree) = plan.base_worktree.as_deref() else {
        return super::apply_with_memory_peaks(plan, observer);
    };
    let mut peaks = Vec::new();
    let report = apply_candidate(plan, base_worktree, None, observer, None, Some(&mut peaks));
    (report, peaks)
}

/// Strict, opt-in execution for an approved project. Even a single diverged
/// branch must be checked on a detached candidate, never on the agent's tree.
/// Refuse rather than falling back to a per-branch update or cleanup.
pub fn apply_verified_merge(plan: &Plan, approved_base: &str, observer: &mut dyn FnMut(Progress)) -> Report {
    verified_candidate(plan, approved_base, observer, None, None)
}

/// Strict verified merge with an opt-in text-conflict resolver. Only genuine text
/// conflicts on the detached candidate reach the callback, before the full gate.
pub fn apply_verified_merge_resolving(
    plan: &Plan,
    approved_base: &str,
    observer: &mut dyn FnMut(Progress),
    resolver: &mut ConflictResolver<'_>,
) -> Report {
    verified_candidate(plan, approved_base, observer, Some(resolver), None)
}

/// Strict verified merge with per-step memory observations and a conflict resolver.
pub fn apply_verified_merge_resolving_with_memory_peaks(
    plan: &Plan,
    approved_base: &str,
    observer: &mut dyn FnMut(Progress),
    resolver: &mut ConflictResolver<'_>,
) -> (Report, Vec<verify::MemoryPeak>) {
    let mut peaks = Vec::new();
    let report = verified_candidate(plan, approved_base, observer, Some(resolver), Some(&mut peaks));
    (report, peaks)
}

fn verified_candidate(
    plan: &Plan,
    approved_base: &str,
    observer: &mut dyn FnMut(Progress),
    resolver: Option<&mut ConflictResolver<'_>>,
    peaks: Option<&mut Vec<verify::MemoryPeak>>,
) -> Report {
    let refuse = |reason: &str| Report { results: Vec::new(), refused: vec![reason.to_owned()] };
    let Some(base_worktree) = plan.base_worktree.as_deref() else { return refuse("no hay worktree para la base") };
    if approved_base.is_empty() || !strict_merge_plan(plan) {
        return refuse("el plan no permite una fusión aislada con verificación completa");
    }
    apply_candidate(plan, base_worktree, Some(approved_base), observer, resolver, peaks)
}

fn strict_merge_plan(plan: &Plan) -> bool {
    plan.blockers.is_empty() && plan.strategy == Strategy::Merge && plan.verify == VerifyChoice::Full
        && plan.keep && !plan.discard_ignored
        && plan.verification.as_ref().is_some_and(|v| v.level == verify::Level::Full && !v.steps.is_empty())
        && !plan.entries.is_empty() && plan.entries.iter().all(|e| e.action == Action::Integrate && e.head.is_some())
}

fn apply_candidate(
    plan: &Plan,
    base_worktree: &Path,
    approved_base: Option<&str>,
    observer: &mut dyn FnMut(Progress),
    mut resolver: Option<&mut super::ConflictResolver<'_>>,
    mut peaks: Option<&mut Vec<verify::MemoryPeak>>,
) -> Report {
    let run = Run { plan, base_worktree, peaks: None };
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
            let parent = resolver.as_ref().map(|_| git::stdout_of(&path, &["rev-parse", "HEAD"])).transpose()?;
            if let Err(mut problem) = run_git(&path, &["merge", "--no-ff", "--no-edit", &tip]) {
                let files = git::stdout_of(&path, &["diff", "--name-only", "--diff-filter=U"])
                    .unwrap_or_default().lines().filter(|s| !s.is_empty()).map(str::to_owned).collect::<Vec<_>>();
                if let (Some(resolve), Some(parent), Some(branch)) =
                    (resolver.as_deref_mut(), parent, entry.branch.as_deref().filter(|_| !files.is_empty()))
                {
                    match resolve_merge(&path, branch, &parent, &tip, resolve) {
                        Ok(()) => continue,
                        Err(why) => problem = format!("no se pudo resolver el conflicto de forma segura: {why}"),
                    }
                }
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
        let mut forward = |event: verify::Event<'_>| observer(Progress::Verification(event));
        let verification = if let Some(peaks) = peaks.as_deref_mut() {
            let (report, observed) = verify::run_with_memory_peaks(
                &path,
                plan.verification.as_ref().unwrap(),
                &mut forward,
            );
            peaks.extend(observed);
            report
        } else {
            verify::run(&path, plan.verification.as_ref().unwrap(), &mut forward)
        };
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

fn resolve_merge(candidate: &Path, branch: &str, parent: &str, tip: &str, resolver: &mut ConflictResolver<'_>) -> Result<(), String> {
    resolve_text_conflicts(candidate, branch, resolver)?;
    let tree = git::stdout_of(candidate, &["write-tree"])?;
    run_git(candidate, &["commit", "--no-edit"])?;
    if git::stdout_of(candidate, &["rev-parse", "HEAD^{tree}"])? != tree {
        return Err("un hook modificó el árbol de la fusión resuelta".into());
    }
    let parents = git::stdout_of(candidate, &["show", "-s", "--format=%P", "HEAD"])?;
    if parents != format!("{parent} {tip}") {
        return Err("la fusión resuelta no conservó exactamente los padres esperados".into());
    }
    Ok(())
}

fn resolve_text_conflicts(candidate: &Path, branch: &str, resolver: &mut ConflictResolver<'_>) -> Result<(), String> {
    let raw = git::stdout_of(candidate, &["ls-files", "-u", "-z"])?;
    let mut stages = std::collections::BTreeMap::<String, (bool, bool)>::new();
    for record in raw.split('\0').filter(|record| !record.is_empty()) {
        let (metadata, file) = record.split_once('\t').ok_or("Git devolvió una entrada de conflicto mal formada")?;
        let mut fields = metadata.split_whitespace();
        let mode = fields.next().ok_or("falta el modo del archivo en conflicto")?;
        let _object = fields.next().ok_or("falta el objeto del archivo en conflicto")?;
        let stage = fields.next().ok_or("falta la etapa del archivo en conflicto")?;
        if fields.next().is_some() { return Err("entrada de conflicto Git mal formada".into()); }
        if !matches!(mode, "100644" | "100755") { return Err(format!("tipo de archivo no admitido en conflicto: {file}")); }
        if file.contains(['\u{fffd}', ':']) || unsafe_repo_path(file) { return Err(format!("ruta de conflicto insegura: {file}")); }
        let flags = stages.entry(file.to_owned()).or_default();
        match stage { "2" => flags.0 = true, "3" => flags.1 = true, _ => {} }
    }
    if stages.is_empty() { return Err("Git no informó etapas de conflicto".into()); }
    for (file, (ours, theirs)) in stages {
        if !ours || !theirs { return Err(format!("{file} no tiene las etapas 2 y 3 requeridas")); }
        let path = candidate.join(&file);
        ensure_safe_path(candidate, &path, &file)?;
        if !fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_file()) {
            return Err(format!("{file} no es un archivo regular"));
        }
        let bytes = fs::read(&path).map_err(|err| format!("no se pudo leer {file}: {err}"))?;
        if bytes.contains(&0) { return Err(format!("{file} contiene bytes NUL y no es texto seguro")); }
        let text = String::from_utf8(bytes).map_err(|_| format!("{file} no es texto UTF-8"))?;
        let resolved = resolve_marked_text(&text, branch, &file, resolver)?;
        ensure_safe_path(candidate, &path, &file)?;
        if !fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_file())
            || fs::read(&path).as_deref().ok() != Some(text.as_bytes()) {
            return Err(format!("{file} cambió durante la resolución"));
        }
        fs::write(&path, resolved).map_err(|err| format!("no se pudo escribir {file}: {err}"))?;
        run_git(candidate, &["--literal-pathspecs", "add", "--", &file])?;
    }
    if !git::stdout_of(candidate, &["diff", "--name-only", "--diff-filter=U"])?.trim().is_empty() {
        return Err("quedaron archivos con etapas de conflicto sin resolver".into());
    }
    Ok(())
}

fn unsafe_repo_path(file: &str) -> bool {
    let path = Path::new(file);
    path.is_absolute() || path.components().any(|part| matches!(part, std::path::Component::ParentDir | std::path::Component::RootDir | std::path::Component::Prefix(_)))
}

fn ensure_safe_path(root: &Path, path: &Path, file: &str) -> Result<(), String> {
    let candidate = root;
    let root = root.canonicalize().map_err(|err| format!("no se pudo canonicalizar el candidato: {err}"))?;
    let parent = path.parent().ok_or_else(|| format!("ruta sin directorio padre: {file}"))?;
    let canonical_parent = parent.canonicalize().map_err(|err| format!("no se pudo validar el directorio de {file}: {err}"))?;
    if !canonical_parent.starts_with(&root) {
        return Err(format!("la ruta de {file} sale del candidato"));
    }
    let relative = parent.strip_prefix(candidate).map_err(|_| format!("la ruta de {file} sale del candidato"))?;
    let mut cursor = root;
    for component in relative.components() {
        cursor.push(component);
        let info = fs::symlink_metadata(&cursor).map_err(|err| format!("no se pudo validar el padre de {file}: {err}"))?;
        if info.file_type().is_symlink() || !info.is_dir() { return Err(format!("directorio inseguro en la ruta de {file}")); }
    }
    Ok(())
}

pub(super) fn resolve_marked_text(text: &str, branch: &str, file: &str, resolver: &mut ConflictResolver<'_>) -> Result<String, String> {
    if text.contains('\0') { return Err(format!("{file} contiene bytes NUL")); }
    let crlf = text.contains("\r\n");
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut output = String::with_capacity(text.len());
    let mut line = 0;
    let mut conflicts = 0;
    while line < lines.len() {
        if !marker_line(lines[line], "<<<<<<<") {
            if marker_line(lines[line], "=======") || marker_line(lines[line], ">>>>>>>") {
                return Err(format!("marcadores Git mal formados en {file}"));
            }
            output.push_str(lines[line]);
            line += 1;
            continue;
        }
        let start = line;
        conflicts += 1;
        let mut separator = None;
        let mut end = None;
        line += 1;
        while line < lines.len() {
            if marker_line(lines[line], "<<<<<<<") { return Err(format!("marcadores de conflicto anidados en {file}")); }
            if marker_line(lines[line], "=======") && separator.replace(line).is_some() {
                return Err(format!("separadores de conflicto duplicados en {file}"));
            }
            if marker_line(lines[line], ">>>>>>>") { end = Some(line); break; }
            line += 1;
        }
        let separator = separator.ok_or_else(|| format!("falta el separador de conflicto en {file}"))?;
        let end = end.ok_or_else(|| format!("falta el cierre de conflicto en {file}"))?;
        if end <= separator { return Err(format!("orden de marcadores inválido en {file}")); }
        let before = lines[start.saturating_sub(3)..start].concat();
        let after = lines[end + 1..(end + 4).min(lines.len())].concat();
        let conflict = lines[start..=end].concat();
        let replacement = resolver(branch, file, &conflict, &before, &after).map_err(|why| format!("el resolvedor rechazó {file}: {why}"))?;
        if replacement.contains('\0') || replacement.lines().any(|line| ["<<<<<<<", "|||||||", "=======", ">>>>>>>"]
            .iter().any(|marker| marker_line(line.trim_start(), marker))) {
            return Err(format!("la respuesta conserva marcadores de conflicto en {file}"));
        }
        output.push_str(&if crlf { replacement.replace("\r\n", "\n").replace('\n', "\r\n") } else { replacement });
        line = end + 1;
    }
    if conflicts == 0 { return Err(format!("no se encontraron marcadores Git de texto en {file}")); }
    Ok(output)
}

fn marker_line(line: &str, marker: &str) -> bool { line.trim_end_matches(['\r', '\n']).starts_with(marker) }
