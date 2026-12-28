//! The two things only the user's typed commands do to a mission's work (aether-tui-terminal-manager S13): `/merge`
//! integrates its committed branch into the source repository, `/discard` removes its worktree and its branch.
//!
//! Each has its facts first (`merge_facts`, `discard_facts`: every precondition, nothing written), its check after the
//! user's yes (`merge_check`, `discard_check`: the facts read again, which must still be the ones the card showed) and
//! its act (`merge`, `discard`), which the caller runs only after that check and its audit row. git runs through
//! `workspace::Runner` with the shape of the rest of the dispatch (`worktree::git`): no shell, arguments as a list, hooks
//! and fsmonitor pinned off. Never a push, never a checkout, never another branch: a merge runs only on the branch the
//! mission started from, already checked out and clean, and integrates exactly the commit the card showed; a discard
//! deletes only the mission's own registered worktree and its own `aether/` branch.
use std::path::Path;

use super::worktree::{self, git, is_commit_id, Plan};
use crate::aether::workspace::Runner;

/// Lines of `git diff --stat` a card shows; git's summary line is always kept.
const STAT_LINES: usize = 12;
/// Paths a sentence names.
const NAMED: usize = 6;
/// Characters of git's own error a sentence keeps (a long path or lock reason fits).
const DETAIL: usize = 400;
/// Folders whose ignored content a build or an install makes again (at any depth): deleting them loses no work.
const REGENERABLE: [&str; 7] = ["target", "node_modules", "dist", "build", ".venv", "__pycache__", ".next"];
/// Folders and files agent programs, editors and hooks write by themselves in any checkout. Untracked, they are a tool's
/// own and never the agent's work: a refusal never asks to commit them.
const TOOL_FOLDERS: [&str; 14] = [
    ".atl", ".codegraph", ".claude", ".codex", ".gemini", ".agy", ".antigravity", ".agents", ".pi", ".serena", ".cursor", ".vscode", ".idea", ".aider.tags.cache.v4",
];
const TOOL_FILES: [&str; 3] = ["Thumbs.db", "desktop.ini", ".DS_Store"];
/// What git leaves while an operation waits to be finished.
const IN_PROGRESS: [(&str, &str); 5] = [
    ("MERGE_HEAD", "una integración (merge)"), ("CHERRY_PICK_HEAD", "un cherry-pick"), ("REVERT_HEAD", "un revert"),
    ("rebase-merge", "un rebase"), ("rebase-apply", "un rebase o un git am"),
];
const NOT_OWN: &str = "la carpeta de la misión ya no es el worktree que AETHER creó para ella (falta, se movió o cambió de rama)";
const NO_ANSWER: &str = "git no respondió como se esperaba";

/// What a `/merge` would do, read before asking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MergeFacts {
    pub source_branch: String,
    /// The source repository's commit when the facts were read.
    pub source_head: String,
    /// The mission branch's commit then.
    pub tip: String,
    /// Commits of the mission branch that the source branch does not have.
    pub commits: usize,
    /// `git diff --stat <source>...<mission>`, bounded; the last line is git's summary. Empty when git could not say.
    pub stat: Vec<String>,
}

/// What a `/discard` would lose, read before asking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DiscardFacts {
    pub tip: String,
    /// Commits of the mission branch that no other local branch has: what `git branch -D` loses.
    pub unmerged: usize,
    /// The worktree's uncommitted and untracked paths: what `git worktree remove --force` loses.
    pub dirty: Vec<String>,
    /// The worktree's paths git ignores (a folder once when the whole folder is ignored): `git worktree remove --force`
    /// deletes them too.
    pub ignored: Vec<String>,
}

/// The integration a `/merge` made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Merged {
    pub commit: String,
    /// The merge commit's parents are exactly the source commit and the mission commit the card showed.
    pub exact: bool,
    /// Commits of the mission branch that the merge did not bring (they arrived after the card's commit): `Some(0)` when
    /// there are none, `None` when git could not count them.
    pub later: Option<usize>,
}

/// What git printed, without its warnings and hints (the runner mixes stderr in).
fn lines(out: &str) -> Vec<&str> {
    out.lines().map(str::trim_end).filter(|l| !l.trim().is_empty() && !l.starts_with("warning: ") && !l.starts_with("hint: ")).collect()
}

/// The last line git printed, when it exited 0.
fn answer(runner: &dyn Runner, dir: &Path, args: &[&str]) -> Option<String> {
    match git(runner, dir, args) {
        Ok((0, out)) => lines(&out).last().map(|l| l.trim().to_owned()),
        _ => None,
    }
}

fn commit(runner: &dyn Runner, dir: &Path, rev: &str) -> Result<String, String> {
    answer(runner, dir, &["rev-parse", "--verify", "--quiet", &format!("{rev}^{{commit}}")])
        .filter(|id| is_commit_id(id))
        .ok_or_else(|| format!("{NO_ANSWER} al leer {rev}"))
}

fn count(runner: &dyn Runner, dir: &Path, args: &[&str]) -> Result<usize, String> {
    answer(runner, dir, args).and_then(|n| n.parse().ok()).ok_or_else(|| format!("{NO_ANSWER} al contar los commits"))
}

/// `git status --porcelain` of `dir`, as paths; untracked files only when `untracked`.
fn changed(runner: &dyn Runner, dir: &Path, untracked: bool) -> Result<Vec<String>, String> {
    let mode = if untracked { "--untracked-files=all" } else { "--untracked-files=no" };
    match git(runner, dir, &["status", "--porcelain", mode]) {
        Ok((0, out)) => Ok(lines(&out).into_iter().map(|l| l.get(3..).unwrap_or(l).trim().to_owned()).collect()),
        _ => Err(format!("{NO_ANSWER} al leer el estado de {}", dir.to_string_lossy())),
    }
}

/// The uncommitted paths of a mission's worktree, said apart: tracked files changed (`modified`) and files git does not
/// track (`untracked`). Untracked files under a folder the project lists in `integrate.regenerable` (`extra`) are left
/// out: a tool or a build makes them again, and they are never the mission's work.
fn worktree_changes(runner: &dyn Runner, dir: &Path, extra: &[String]) -> Result<(Vec<String>, Vec<String>), String> {
    let out = match git(runner, dir, &["status", "--porcelain", "--untracked-files=all"]) {
        Ok((0, out)) => out,
        _ => return Err(format!("{NO_ANSWER} al leer el estado de {}", dir.to_string_lossy())),
    };
    let (mut modified, mut untracked) = (Vec::new(), Vec::new());
    for line in lines(&out) {
        match line.strip_prefix("?? ") {
            Some(path) if listed_regenerable(path.trim(), extra) => {}
            Some(path) => untracked.push(path.trim().to_owned()),
            None => modified.push(line.get(3..).unwrap_or(line).trim().to_owned()),
        }
    }
    Ok((modified, untracked))
}

/// The project's own regenerable folders (`integrate.regenerable` of `.aether/project.json` in `repo`, the checkout
/// the mission came from). A missing or unreadable file lists none.
pub(crate) fn project_regenerable(repo: &Path) -> Vec<String> {
    aether_worktrees::config::load(repo).map(|c| c.regenerable).unwrap_or_default()
}

/// Whether `path` (relative, `/`-separated) lies inside a folder of `extra`, judged the way `aether-worktrees integrate`
/// does: an entry without `/` names a folder at any depth, one with `/` a folder by its relative path; only the folders
/// above a file count, never its own name.
pub(crate) fn listed_regenerable(path: &str, extra: &[String]) -> bool {
    let path = path.trim_end_matches('/');
    let folders: Vec<&str> = path.rsplit_once('/').map_or_else(Vec::new, |(dirs, _)| dirs.split('/').collect());
    let joined = folders.join("/");
    extra.iter().map(|e| e.trim_matches('/')).filter(|e| !e.is_empty()).any(|entry| {
        if entry.contains('/') { joined == entry || joined.starts_with(&format!("{entry}/")) } else { folders.contains(&entry) }
    })
}

/// Whether an untracked `path` looks like a tool's own file (`TOOL_FOLDERS`, `TOOL_FILES`) rather than the agent's work.
fn looks_like_tool(path: &str) -> bool {
    let first = path.split('/').next().unwrap_or(path);
    let name = path.rsplit('/').next().unwrap_or(path);
    (path.contains('/') && TOOL_FOLDERS.contains(&first)) || TOOL_FILES.contains(&name)
}

fn files_word(n: usize) -> String { if n == 1 { "1 archivo".into() } else { format!("{n} archivos") } }

/// Why uncommitted work keeps a mission from merging, or `None` when there is none. Tracked changes and untracked files
/// are said apart; only the agent's own work is something to commit, never a tool's files (`looks_like_tool`).
fn uncommitted_refusal(modified: &[String], untracked: &[String]) -> Option<String> {
    let (tools, own): (Vec<String>, Vec<String>) = untracked.iter().cloned().partition(|p| looks_like_tool(p));
    let mut work = Vec::new();
    if !modified.is_empty() {
        let changed = if modified.len() == 1 { "modificado" } else { "modificados" };
        work.push(format!("{} {changed} sin commitear ({})", files_word(modified.len()), named(modified)));
    }
    if !own.is_empty() { work.push(format!("{} sin seguimiento ({})", files_word(own.len()), named(&own))); }
    let tooling = (!tools.is_empty()).then(|| {
        let (seems, them, folder) = if tools.len() == 1 { ("parece de una herramienta", "lo", "su carpeta") } else { ("parecen de herramientas", "los", "sus carpetas") };
        format!(
            "{} sin seguimiento ({}) que {seems}: no {them} commitees en la misión; añade {folder} a integrate.regenerable de .aether/project.json (o a .git/info/exclude)",
            files_word(tools.len()), named(&tools),
        )
    });
    match (work.is_empty(), tooling) {
        (true, None) => None,
        (true, Some(tooling)) => Some(format!("el worktree de la misión tiene {tooling} y vuelve a intentarlo")),
        (false, tooling) => Some(format!(
            "el worktree de la misión tiene {}; solo se integra lo commiteado: pídele al agente que haga commit (/send <agente> haz commit de tus cambios) y vuelve a intentarlo{}",
            work.join(" y "), tooling.map(|t| format!(". Además tiene {t}")).unwrap_or_default(),
        )),
    }
}

/// The paths of `dir` git ignores: a folder whose whole content is ignored by one pattern is listed once (`target/`),
/// never file by file (`--ignored=matching`), so a build folder stays one bounded line.
fn ignored(runner: &dyn Runner, dir: &Path) -> Result<Vec<String>, String> {
    match git(runner, dir, &["status", "--porcelain", "--ignored=matching", "--untracked-files=all"]) {
        Ok((0, out)) => Ok(lines(&out).into_iter().filter_map(|l| l.strip_prefix("!! ")).map(|p| p.trim().to_owned()).collect()),
        _ => Err(format!("{NO_ANSWER} al leer los archivos que git ignora en {}", dir.to_string_lossy())),
    }
}

/// Whether git reported `entry` as a wholly ignored folder named in `REGENERABLE` (`target/`, `web/node_modules/`).
fn regenerable_folder(entry: &str) -> bool {
    entry.strip_suffix('/').and_then(|p| p.rsplit('/').next()).is_some_and(|name| REGENERABLE.contains(&name))
}

/// Whether the ignored entry `entry` of `all` (the worktree's `ignored` list) is something a build or an install makes
/// again: git reported it as a wholly ignored folder whose own name is in `REGENERABLE`, or it lies inside such a folder
/// entry of `all`. A file git lists by itself is never regenerable, whatever its folders are called: `build/prod.env`
/// listed one by one means its `build/` is tracked (only the file is ignored), so it is the user's and would be lost.
/// A file that only has such a name (`dist`) is not a folder and does not count either.
pub(crate) fn regenerable(entry: &str, all: &[String]) -> bool {
    regenerable_folder(entry) || all.iter().any(|folder| folder != entry && regenerable_folder(folder) && entry.starts_with(folder.as_str()))
}

/// The first line git printed, up to `DETAIL` characters.
fn detail(s: &str) -> String { s.lines().find(|l| !l.trim().is_empty()).unwrap_or("").chars().take(DETAIL).collect() }

/// The full porcelain status (untracked included, with the status letters), to compare a repository before and after.
fn status(runner: &dyn Runner, dir: &Path) -> Option<Vec<String>> {
    match git(runner, dir, &["status", "--porcelain", "--untracked-files=all"]) {
        Ok((0, out)) => Some(lines(&out).into_iter().map(str::to_owned).collect()),
        _ => None,
    }
}

/// The unfinished operation of `repo`, in words, when there is one.
pub(in crate::aether) fn in_progress(runner: &dyn Runner, repo: &Path) -> Result<Option<&'static str>, String> {
    for (name, words) in IN_PROGRESS {
        let path = answer(runner, repo, &["rev-parse", "--path-format=absolute", "--git-path", name])
            .ok_or_else(|| "no pude comprobar si tu repositorio tiene una operación de git a medias".to_owned())?;
        if std::fs::symlink_metadata(&path).is_ok() {
            return Ok(Some(words));
        }
    }
    Ok(None)
}

/// `paths` as one bounded list.
pub(crate) fn named(paths: &[String]) -> String {
    let shown: Vec<&str> = paths.iter().take(NAMED).map(String::as_str).collect();
    let more = if paths.len() > NAMED { format!(" y {} más", paths.len() - NAMED) } else { String::new() };
    format!("{}{more}", shown.join(", "))
}

pub(crate) fn commits_word(n: usize) -> String { if n == 1 { "1 commit".into() } else { format!("{n} commits") } }

pub(crate) fn changes_word(n: usize) -> String { if n == 1 { "1 cambio".into() } else { format!("{n} cambios") } }

/// `git diff --stat` of what the merge would bring (from the merge base), at most `STAT_LINES` files and the summary.
fn stat(runner: &dyn Runner, repo: &Path, source: &str, branch: &str) -> Vec<String> {
    let range = format!("refs/heads/{source}...refs/heads/{branch}");
    let Ok((0, out)) = git(runner, repo, &["diff", "--no-color", "--stat=100", &range]) else { return Vec::new() };
    let all: Vec<String> = lines(&out).into_iter().map(|l| l.trim().to_owned()).collect();
    let Some((summary, files)) = all.split_last() else { return Vec::new() };
    let mut shown: Vec<String> = files.iter().take(STAT_LINES).cloned().collect();
    if files.len() > STAT_LINES { shown.push(format!("… y {} archivos más", files.len() - STAT_LINES)); }
    shown.push(summary.clone());
    shown
}

/// Why a folder mission (no worktree, no branch) has nothing to merge or discard.
fn folder_refusal(plan: &Plan, action: &str) -> String {
    format!("la misión «{}» trabajó directamente sobre la carpeta {} sin worktree Git ni rama: no hay nada que integrar ni descartar; sus cambios ya están en la carpeta; no {action}", plan.slug, plan.path.to_string_lossy())
}

/// Every precondition of a `/merge`, in the order a person fixes them; nothing is written.
pub(crate) fn merge_facts(runner: &dyn Runner, plan: &Plan) -> Result<MergeFacts, String> {
    if plan.is_folder() { return Err(folder_refusal(plan, "integro nada")); }
    let source = plan.source_branch.clone().ok_or_else(|| {
        "no sé de qué rama salió esta misión: tu repositorio no estaba en ninguna rama (HEAD suelto) cuando se despachó; intégrala tú con git".to_owned()
    })?;
    worktree::registered(runner, plan).map_err(|_| format!("{NOT_OWN}; no integro nada"))?;
    let (modified, untracked) = worktree_changes(runner, &plan.path, &project_regenerable(&plan.repo))?;
    if let Some(why) = uncommitted_refusal(&modified, &untracked) {
        return Err(why);
    }
    if let Some(what) = in_progress(runner, &plan.repo)? {
        return Err(format!("tu repositorio tiene {what} a medias: termina esa operación o abórtala y vuelve a intentarlo"));
    }
    match answer(runner, &plan.repo, &["symbolic-ref", "--quiet", "--short", "HEAD"]) {
        Some(on) if on == source => {}
        Some(on) => return Err(format!("tu repositorio está en la rama {on} y la misión salió de {source}: cambia tú a {source} (git switch {source}) y vuelve a intentarlo; yo no cambio de rama")),
        None => return Err(format!("tu repositorio no está en ninguna rama (HEAD suelto) y la misión salió de {source}: cambia tú a {source} y vuelve a intentarlo")),
    }
    let source_dirty = changed(runner, &plan.repo, false)?;
    if !source_dirty.is_empty() {
        return Err(format!(
            "tu repositorio tiene {} sin commitear en {source} ({}); solo integro en un árbol limpio: haz commit o guárdalos (git stash) y vuelve a intentarlo",
            changes_word(source_dirty.len()), named(&source_dirty),
        ));
    }
    let commits = count(runner, &plan.repo, &["rev-list", "--count", &format!("refs/heads/{source}..refs/heads/{}", plan.branch)])?;
    if commits == 0 {
        return Err(format!("la rama {} no tiene commits que no estén ya en {source}: no hay nada que integrar", plan.branch));
    }
    let source_head = commit(runner, &plan.repo, "HEAD")?;
    let tip = commit(runner, &plan.repo, &format!("refs/heads/{}", plan.branch))?;
    aether_worktrees::integrate::nothing_overwritten_ref(&plan.repo, &source, &tip)?;
    let stat = stat(runner, &plan.repo, &source, &plan.branch);
    Ok(MergeFacts { source_branch: source, source_head, tip, commits, stat })
}

/// After the user's yes and before anything is written: every precondition again, and the same commits the card showed.
pub(crate) fn merge_check(runner: &dyn Runner, plan: &Plan, shown: &MergeFacts) -> Result<(), String> {
    let now = merge_facts(runner, plan).map_err(|why| format!("{}; no integré nada", why.trim_end_matches("; no integro nada")))?;
    if now.source_branch != shown.source_branch || now.source_head != shown.source_head || now.tip != shown.tip {
        return Err("tu repositorio o la rama de la misión cambiaron desde la pregunta; no integré nada: vuelve a pedir /merge para ver lo nuevo".into());
    }
    Ok(())
}

/// The subject git itself writes for merging a branch: `Merge branch '<branch>'`, plus ` into <target>` unless the
/// target is `main` or `master` (git's `merge.suppressDest` when it is not configured).
fn merge_message(branch: &str, into: &str) -> String {
    if matches!(into, "main" | "master") { format!("Merge branch '{branch}'") } else { format!("Merge branch '{branch}' into {into}") }
}

/// After `merge_check` (and the caller's audit row): `git merge --no-ff --no-edit -m <git's message> <commit>` in the
/// source repository, with the exact mission commit the card showed, so a commit the branch got in between is never
/// merged. A failure (a conflict among them) is aborted and the repository is checked to be exactly as before; the
/// words say what happened.
pub(crate) fn merge(runner: &dyn Runner, plan: &Plan, shown: &MergeFacts) -> Result<Merged, String> {
    let before = status(runner, &plan.repo).ok_or_else(|| format!("{NO_ANSWER} al leer el estado de tu repositorio; no integré nada"))?;
    aether_worktrees::integrate::nothing_overwritten_ref(&plan.repo, &shown.source_branch, &shown.tip)
        .map_err(|why| format!("{why}; no integré nada"))?;
    let message = merge_message(&plan.branch, &shown.source_branch);
    match git(runner, &plan.repo, &["merge", "--no-ff", "--no-overwrite-ignore", "--no-edit", "-m", &message, &shown.tip]) {
        Ok((0, _)) => {}
        failed => return Err(undo(runner, plan, shown, &before, failed)),
    }
    let merged = commit(runner, &plan.repo, "HEAD")?;
    let exact = commit(runner, &plan.repo, "HEAD^1").is_ok_and(|p| p == shown.source_head) && commit(runner, &plan.repo, "HEAD^2").is_ok_and(|p| p == shown.tip);
    // What the mission branch has now that the merge commit does not: commits that landed after the card's commit.
    let later = count(runner, &plan.repo, &["rev-list", "--count", &format!("{merged}..refs/heads/{}", plan.branch)]).ok();
    Ok(Merged { commit: merged, exact, later })
}

/// A merge that did not finish: its conflicts named, `git merge --abort` when git left one half done, and the
/// repository compared with what it was before. The words for the user.
fn undo(runner: &dyn Runner, plan: &Plan, facts: &MergeFacts, before: &[String], failed: Result<(i32, String), String>) -> String {
    let why = match &failed {
        Ok((_, out)) => lines(out).first().map(|l| detail(l)).unwrap_or_default(),
        Err(e) => e.clone(),
    };
    let conflicts: Vec<String> = match git(runner, &plan.repo, &["diff", "--name-only", "--diff-filter=U"]) {
        Ok((0, out)) => lines(&out).into_iter().map(|l| l.trim().to_owned()).collect(),
        _ => Vec::new(),
    };
    let half_done = answer(runner, &plan.repo, &["rev-parse", "--path-format=absolute", "--git-path", "MERGE_HEAD"])
        .is_some_and(|p| std::fs::symlink_metadata(p).is_ok());
    let aborted = half_done && matches!(git(runner, &plan.repo, &["merge", "--abort"]), Ok((0, _)));
    let restored = (!half_done || aborted)
        && commit(runner, &plan.repo, "HEAD").is_ok_and(|h| h == facts.source_head)
        && status(runner, &plan.repo).is_some_and(|s| s == before);
    let what = if conflicts.is_empty() {
        format!("git merge falló ({})", if why.is_empty() { "sin detalle" } else { why.as_str() })
    } else {
        format!("git merge encontró conflictos en {} · Agente pendiente", named(&conflicts))
    };
    let advice = if conflicts.is_empty() { String::new() } else {
        format!(": pídele al agente que integre {} en su rama y resuelva los conflictos, y vuelve a pedir /merge; o usa /resolve {} para lanzar un integrador de Aether", facts.source_branch, plan.slug)
    };
    if restored {
        format!("{what}; {}tu repositorio quedó exactamente como estaba y nada se integró{advice}", if aborted { "lo aborté (git merge --abort), " } else { "" })
    } else {
        format!(
            "{what} y NO pude dejar tu repositorio como estaba: revisa git status en {} (git merge --abort deshace una integración a medias)",
            plan.repo.to_string_lossy(),
        )
    }
}

/// What a `/discard` would delete and lose. The folder must be the mission's own registered worktree on its own
/// `aether/<slug>-…` branch, or nothing is offered.
pub(crate) fn discard_facts(runner: &dyn Runner, plan: &Plan) -> Result<DiscardFacts, String> {
    if plan.is_folder() { return Err(folder_refusal(plan, "borro nada")); }
    if !plan.branch.starts_with(&format!("aether/{}-", plan.slug)) {
        return Err(format!("{NOT_OWN}; no borro nada"));
    }
    worktree::registered(runner, plan).map_err(|_| format!("{NOT_OWN}; no borro nada"))?;
    let tip = commit(runner, &plan.repo, &format!("refs/heads/{}", plan.branch))?;
    let unmerged = count(runner, &plan.repo, &["rev-list", "--count", &format!("refs/heads/{}", plan.branch), "--not", &format!("--exclude={}", plan.branch), "--branches"])?;
    let dirty = changed(runner, &plan.path, true)?;
    let ignored = ignored(runner, &plan.path)?;
    Ok(DiscardFacts { tip, unmerged, dirty, ignored })
}

/// After the user's yes (and the phrase when work would be lost) and before anything is deleted: the same facts the
/// card showed (no new commit, change or ignored file).
pub(crate) fn discard_check(runner: &dyn Runner, plan: &Plan, shown: &DiscardFacts) -> Result<(), String> {
    let now = discard_facts(runner, plan).map_err(|why| format!("{}; no borré nada", why.trim_end_matches("; no borro nada")))?;
    if now != *shown {
        return Err("la misión cambió desde la pregunta (commits o cambios nuevos); no borré nada: vuelve a pedir /discard para ver lo que se perdería".into());
    }
    Ok(())
}

/// After `discard_check` (and the caller's audit row): `git worktree remove --force <path>` and `git branch -D <branch>`
/// in the source repository, and the worktrees folder when it is left empty.
pub(crate) fn discard(runner: &dyn Runner, plan: &Plan) -> Result<(), String> {
    let path = plan.path.to_string_lossy().into_owned();
    // A removal that fails part way (a file still open on Windows) may have deleted some files: say so, never "nothing".
    let partial = |why: String| match std::fs::symlink_metadata(&plan.path) {
        Ok(_) => format!("git worktree remove falló ({why}); la rama {} se conserva y la carpeta {path} puede haber quedado a medias: revísala", plan.branch),
        Err(_) => format!("git worktree remove falló ({why}) y la carpeta {path} ya no está; la rama {} se conserva", plan.branch),
    };
    match git(runner, &plan.repo, &["worktree", "remove", "--force", &path]) {
        Ok((0, _)) => {}
        Ok((_, out)) => return Err(partial(detail(&lines(&out).join("\n")))),
        Err(e) => return Err(partial(e)),
    }
    match git(runner, &plan.repo, &["branch", "-D", &plan.branch]) {
        Ok((0, _)) => {}
        Ok((_, out)) => return Err(format!("borré el worktree, pero git branch -D falló ({}); la rama {} sigue ahí", detail(&lines(&out).join("\n")), plan.branch)),
        Err(e) => return Err(format!("borré el worktree, pero no la rama {} ({e})", plan.branch)),
    }
    // Only succeeds when empty: other missions' folders are never touched.
    if let Some(container) = plan.path.parent() { let _ = std::fs::remove_dir(container); }
    Ok(())
}
