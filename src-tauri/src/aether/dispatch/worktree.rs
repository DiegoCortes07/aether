//! A mission's own worktree, next to the repository (ADR-01): `<repo-parent>/<repo-name>-worktrees/<slug>` on the
//! branch `aether/<slug>-<shortid>`, started from the repository's `HEAD`. Every check runs before anything is
//! created, and the only thing ever removed is what this module just created and that still has no work in it.
//!
//! git runs through `workspace::Runner` (no shell, arguments as a list, hooks and fsmonitor pinned off), always with
//! the repository or the mission worktree as its folder: the user's checked-out branch and files never change.
use std::path::{Path, PathBuf};

use crate::aether::workspace::{is_repo_root, real_path, unchanged_path, Runner};

/// Longest slug: it ends up in a folder name and a branch name.
pub const SLUG_MAX: usize = 40;

/// Why a mission works directly on a folder instead of an isolated Git worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderReason {
    /// The folder is not a Git repository and is not inside one.
    NoGit,
    /// The folder is a non-bare Git repository (or inside one) whose `HEAD` has no commits yet.
    NoCommits,
}

/// Where a mission will work, decided before anything exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub repo: PathBuf,
    pub path: PathBuf,
    pub branch: String,
    pub slug: String,
    pub commit_base: String,
    /// The branch the repository had checked out when the mission was planned (`commit_base` is its tip then); `None`
    /// on a detached `HEAD`. `/merge` integrates only into this branch.
    pub source_branch: Option<String>,
    /// Why this mission works directly on the folder instead of an isolated worktree (`None` for worktree missions).
    pub folder_reason: Option<FolderReason>,
}

impl Plan {
    /// A mission that works directly on an authorized folder that is not a Git repository (`isolation: "folder"`): the
    /// folder is both `repo` and `path`, and there is no branch or base commit (both empty).
    pub fn folder(path: PathBuf, slug: &str) -> Plan {
        Self::folder_with_reason(path, slug, FolderReason::NoGit)
    }

    /// A mission that works directly on an authorized folder for the given `reason` (`NoGit` or `NoCommits`).
    pub fn folder_with_reason(path: PathBuf, slug: &str, reason: FolderReason) -> Plan {
        Plan {
            repo: path.clone(),
            path,
            branch: String::new(),
            slug: slug.to_owned(),
            commit_base: String::new(),
            source_branch: None,
            folder_reason: Some(reason),
        }
    }

    /// Whether this is a folder mission: no worktree, no branch, nothing to merge or discard.
    pub fn is_folder(&self) -> bool { self.branch.is_empty() }

    /// The reason this mission works directly on the folder, defaulting to `NoGit` for legacy folder plans.
    pub(crate) fn resolved_folder_reason(&self) -> Option<FolderReason> {
        self.is_folder().then(|| self.folder_reason.unwrap_or(FolderReason::NoGit))
    }

    /// Honest warning for a folder mission (`NoGit` vs `NoCommits`), or `None` for worktree missions.
    pub(crate) fn folder_notice(&self) -> Option<&'static str> {
        self.resolved_folder_reason().map(super::tools::folder_notice)
    }
}

/// The nearest folder at or above `folder` that holds a `.git` entry or is itself a bare repository (a repository, or
/// inside one), read from the file system: a folder mission never runs git.
pub fn git_ancestor(folder: &Path) -> Option<PathBuf> {
    folder.ancestors().find(|dir| exists_at_all(&dir.join(".git")) || looks_bare(dir)).map(Path::to_path_buf)
}

/// Classifies whether `dir` must run directly in-folder instead of an isolated Git worktree.
/// - Returns `Some(FolderReason::NoGit)` with zero `git` commands when no Git ancestor exists.
/// - Returns `None` with zero `git` commands for bare repositories or paths inside `.git`.
/// - Returns `Some(FolderReason::NoCommits)` only when `dir` is inside a valid non-bare Git repository
///   whose `HEAD` is unborn and the repository has no commits on any ref (`rev-list --all --max-count=1`
///   succeeds with empty output).
/// - Returns `None` for normal Git repositories with commits (including unborn orphan branches in repos
///   that already have commits), invalid/unreadable `.git` entries, or any Git error (fail closed).
pub(crate) fn folder_reason(runner: &dyn Runner, dir: &Path) -> Option<FolderReason> {
    let real = real_path(dir).ok()?;
    if !real.is_dir() { return None; }
    let Some(repo) = git_ancestor(&real) else { return Some(FolderReason::NoGit); };
    if looks_bare(&repo) || real.components().any(|c| c.as_os_str() == ".git") { return None; }
    let repo = real_path(&repo).ok()?;
    let is_root = matches!(
        readonly_git(runner, &repo, &["rev-parse", "--show-toplevel"]),
        Ok((0, out)) if out.lines().next().map(str::trim).filter(|s| !s.is_empty())
            .and_then(|top| real_path(Path::new(top)).ok())
            .is_some_and(|top| top == repo)
    );
    if !is_root { return None; }
    match readonly_git(runner, &repo, &["rev-parse", "--verify", "HEAD"]) {
        Ok((0, _)) => None,
        Ok((code, _)) if code != 0 => match readonly_git(runner, &repo, &["rev-list", "--all", "--max-count=1"]) {
            Ok((0, out)) if out.trim().is_empty() => Some(FolderReason::NoCommits),
            _ => None,
        },
        _ => None,
    }
}

/// Read-only inspection of a folder's Git state using `SystemRunner`.
/// Runs zero `git` commands when `git_ancestor(dir).is_none()`, and returns `None` if `dir` does not exist.
pub(crate) fn inspect_folder_git_state(dir: &Path) -> Option<FolderReason> {
    folder_reason(&crate::aether::workspace::SystemRunner, dir)
}

/// A bare repository has no `.git` entry: its own `HEAD` file with `objects/` and `refs/` beside it.
fn looks_bare(dir: &Path) -> bool {
    dir.join("HEAD").is_file() && dir.join("objects").is_dir() && dir.join("refs").is_dir()
}

/// A slug from free text: lowercase ASCII words joined by dashes, whole words up to `SLUG_MAX`; "mision" when
/// nothing usable is left.
pub fn slugify(text: &str) -> String {
    let folded = super::router::fold(text);
    let mut slug = String::new();
    for word in folded.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()) {
        let extra = if slug.is_empty() { word.len() } else { word.len() + 1 };
        if slug.len() + extra > SLUG_MAX {
            if slug.is_empty() { slug.push_str(&word[..SLUG_MAX]); }
            break;
        }
        if !slug.is_empty() { slug.push('-'); }
        slug.push_str(word);
    }
    if slug.is_empty() { "mision".to_owned() } else { slug }
}

/// `[a-z0-9-]`, 1..=`SLUG_MAX`, no leading, trailing or doubled dash: always a valid folder and branch part.
pub fn valid_slug(slug: &str) -> Result<(), String> {
    let ok = !slug.is_empty() && slug.len() <= SLUG_MAX
        && slug.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !slug.starts_with('-') && !slug.ends_with('-') && !slug.contains("--");
    if ok { Ok(()) } else { Err(format!("el nombre corto de la misión solo puede llevar minúsculas, números y guiones (máximo {SLUG_MAX})")) }
}

fn valid_shortid(id: &str) -> bool { id.len() == 6 && id.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)) }

pub(in crate::aether) fn is_commit_id(id: &str) -> bool { matches!(id.len(), 40 | 64) && id.chars().all(|c| c.is_ascii_hexdigit()) }

pub(super) fn git(runner: &dyn Runner, dir: &Path, args: &[&str]) -> Result<(i32, String), String> {
    runner.run("git", &args.iter().map(|a| a.to_string()).collect::<Vec<_>>(), dir)
}

fn readonly_git(runner: &dyn Runner, dir: &Path, args: &[&str]) -> Result<(i32, String), String> {
    runner.run_readonly_git(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>(), dir)
}

pub(super) fn first_line(s: &str) -> String { s.lines().find(|l| !l.trim().is_empty()).unwrap_or("").chars().take(160).collect() }

fn exists_at_all(path: &Path) -> bool { std::fs::symlink_metadata(path).is_ok() }

fn branch_tip(runner: &dyn Runner, repo: &Path, branch: &str) -> Option<String> {
    match git(runner, repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]) {
        Ok((0, out)) => Some(out.trim().to_owned()),
        _ => None,
    }
}

/// The folder that holds every mission of this repository: a real folder, never a link somewhere else.
fn container_ok(container: &Path) -> Result<(), String> {
    if !exists_at_all(container) { return Ok(()); }
    if !container.is_dir() || !unchanged_path(container) {
        return Err("la carpeta de worktrees es un enlace o no es una carpeta; no la uso".into());
    }
    Ok(())
}

/// Checks everything and decides the paths; creates nothing.
pub fn plan(runner: &dyn Runner, repo: &Path, slug: &str, shortid: &str) -> Result<Plan, String> {
    plan_from(runner, repo, None, slug, shortid)
}

/// Like [`plan`], starting the isolated worktree from local branch `start_branch` instead of `HEAD`,
/// while keeping `source_branch` set to `target_base` (used for conflict-resolution worktrees).
pub fn plan_from_branch(
    runner: &dyn Runner,
    repo: &Path,
    start_branch: &str,
    target_base: &str,
    slug: &str,
    shortid: &str,
) -> Result<Plan, String> {
    plan_from(runner, repo, Some((start_branch, target_base)), slug, shortid)
}

fn plan_from(
    runner: &dyn Runner,
    repo: &Path,
    start: Option<(&str, &str)>,
    slug: &str,
    shortid: &str,
) -> Result<Plan, String> {
    valid_slug(slug)?;
    if !valid_shortid(shortid) { return Err("identificador de misión no válido".into()); }
    let repo = real_path(repo)?;
    if !repo.is_dir() { return Err("esa carpeta no existe".into()); }
    let branch = format!("aether/{slug}-{shortid}");
    // Run the independent read-only git checks concurrently so planning takes ~1 subprocess wall time
    // instead of 4 sequential spawns, while reporting errors in the exact same order.
    let (root_check, head_check, branch_exists) = std::thread::scope(|scope| {
        let h_root = scope.spawn(|| is_repo_root(runner, &repo));
        let h_head = scope.spawn(|| match start {
            None => std::thread::scope(|inner| {
                let h_base = inner.spawn(|| git(runner, &repo, &["rev-parse", "--verify", "HEAD"]));
                let h_sym = inner.spawn(|| git(runner, &repo, &["symbolic-ref", "--quiet", "--short", "HEAD"]));
                let commit_base = match h_base.join().unwrap_or_else(|_| Err("git falló".into())) {
                    Ok((0, out)) if is_commit_id(out.trim()) => out.trim().to_owned(),
                    _ => return Err("ese repositorio no tiene ningún commit todavía".into()),
                };
                let source_branch = match h_sym.join().unwrap_or_else(|_| Err("git falló".into())) {
                    Ok((0, out)) => out.lines().map(str::trim).rfind(|l| !l.is_empty()).map(str::to_owned),
                    _ => None,
                };
                Ok((commit_base, source_branch))
            }),
            Some((start_branch, target_base)) => {
                let commit_base = match branch_tip(runner, &repo, start_branch) {
                    Some(tip) if is_commit_id(&tip) => tip,
                    _ => return Err(format!("la rama local «{start_branch}» no existe")),
                };
                Ok((commit_base, Some(target_base.to_owned())))
            }
        });
        let h_branch = scope.spawn(|| branch_tip(runner, &repo, &branch).is_some());
        (
            h_root.join().unwrap_or_else(|_| Err("esa carpeta no es un repositorio de git".into())),
            h_head.join().unwrap_or_else(|_| Err("ese repositorio no tiene ningún commit todavía".into())),
            h_branch.join().unwrap_or(false),
        )
    });
    root_check?;
    let (commit_base, source_branch) = head_check?;
    let name = repo.file_name().map(|n| n.to_string_lossy().into_owned()).ok_or_else(|| "carpeta no válida".to_owned())?;
    let parent = repo.parent().ok_or_else(|| "el repositorio no puede estar en la raíz de un disco".to_owned())?;
    let container = parent.join(format!("{name}-worktrees"));
    container_ok(&container)?;
    let path = container.join(slug);
    if exists_at_all(&path) { return Err(format!("ya existe la carpeta de la misión «{slug}»; no la toco")); }
    if branch_exists { return Err(format!("ya existe la rama {branch}")); }
    Ok(Plan { repo, path, branch, slug: slug.to_owned(), commit_base, source_branch, folder_reason: None })
}

/// `git worktree add -b <branch> <path> <commit_base>`, after checking again that nothing appeared in between.
pub fn create(runner: &dyn Runner, plan: &Plan) -> Result<(), String> {
    let container = plan.path.parent().ok_or_else(|| "ruta de misión no válida".to_owned())?;
    container_ok(container)?;
    if !exists_at_all(container) {
        match std::fs::create_dir(container) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err("no se pudo crear la carpeta de worktrees".into()),
        }
        container_ok(container)?;
    }
    if exists_at_all(&plan.path) { return Err(format!("ya existe la carpeta de la misión «{}»; no la toco", plan.slug)); }
    let path = plan.path.to_string_lossy().into_owned();
    match git(runner, &plan.repo, &["worktree", "add", "-b", &plan.branch, &path, &plan.commit_base]) {
        Ok((0, _)) => {}
        Ok((_, out)) => return Err(format!("git worktree add falló: {}", first_line(&out))),
        Err(e) => return Err(e),
    }
    let (head_ok, root_ok) = std::thread::scope(|scope| {
        let h_head = scope.spawn(|| matches!(git(runner, &plan.path, &["rev-parse", "HEAD"]), Ok((0, out)) if out.trim() == plan.commit_base));
        let h_root = scope.spawn(|| is_repo_root(runner, &plan.path).is_ok());
        (h_head.join().unwrap_or(false), h_root.join().unwrap_or(false))
    });
    if !root_ok || !head_ok {
        let _ = remove(runner, plan);
        return Err("el worktree creado no quedó como se esperaba; se deshizo".into());
    }
    Ok(())
}

/// Revalidate the exact created destination before granting its one-shot spawn scope.
/// A nearby directory or a forged .git pointer is not a registered mission worktree.
pub(crate) fn spawn_scope(runner: &dyn Runner, plan: &Plan) -> Result<String, String> {
    let container = verify_registered(runner, plan, Some(&plan.commit_base))?;
    Ok(container.to_string_lossy().into_owned())
}

/// The mission's worktree is still exactly what this module created: `<repo-parent>/<repo-name>-worktrees/<slug>`, a
/// real folder (no link), registered in the repository's `git worktree list`, sharing its git directory and on the
/// mission's own branch. Returns the container folder. Whatever the worktree's commit is now (`spawn_scope` adds that).
pub(crate) fn registered(runner: &dyn Runner, plan: &Plan) -> Result<PathBuf, String> {
    verify_registered(runner, plan, None)
}

fn verify_registered(runner: &dyn Runner, plan: &Plan, expected_head: Option<&str>) -> Result<PathBuf, String> {
    let denied = || "el worktree de la misión ya no coincide con el destino aprobado".to_owned();
    valid_slug(&plan.slug)?;
    let repo = real_path(&plan.repo)?;
    let name = repo.file_name().ok_or_else(denied)?.to_string_lossy();
    let container = repo.parent().ok_or_else(denied)?.join(format!("{name}-worktrees"));
    if plan.path != container.join(&plan.slug) || !unchanged_path(&plan.path) { return Err(denied()); }
    container_ok(&container)?;
    let destination = real_path(&plan.path)?;
    // Run every independent read-only verification command in parallel so revalidation takes one
    // subprocess wall time instead of 6-7 sequential git spawns.
    let common_args = &["rev-parse", "--path-format=absolute", "--git-common-dir"];
    let (repo_root, wt_root, list_out, repo_common, wt_common, branch_out, head_out) = std::thread::scope(|scope| {
        let h_repo_root = scope.spawn(|| is_repo_root(runner, &repo));
        let h_wt_root = scope.spawn(|| is_repo_root(runner, &plan.path));
        let h_list = scope.spawn(|| git(runner, &repo, &["worktree", "list", "--porcelain", "-z"]));
        let h_repo_common = scope.spawn(|| git(runner, &repo, common_args));
        let h_wt_common = scope.spawn(|| git(runner, &plan.path, common_args));
        let h_branch = scope.spawn(|| git(runner, &plan.path, &["symbolic-ref", "--short", "HEAD"]));
        let h_head = expected_head.map(|_| scope.spawn(|| git(runner, &plan.path, &["rev-parse", "HEAD"])));
        (
            h_repo_root.join().unwrap_or_else(|_| Err(denied())),
            h_wt_root.join().unwrap_or_else(|_| Err(denied())),
            h_list.join().unwrap_or_else(|_| Err(denied())),
            h_repo_common.join().unwrap_or_else(|_| Err(denied())),
            h_wt_common.join().unwrap_or_else(|_| Err(denied())),
            h_branch.join().unwrap_or_else(|_| Err(denied())),
            h_head.map(|h| h.join().unwrap_or_else(|_| Err(denied()))),
        )
    });
    repo_root?;
    wt_root?;
    let (code, entries) = list_out?;
    if code != 0 || !entries.split('\0').filter_map(|s| s.strip_prefix("worktree "))
        .any(|p| real_path(Path::new(p)).is_ok_and(|p| p == destination)) {
        return Err(denied());
    }
    let parse_common = |res: Result<(i32, String), String>| -> Result<PathBuf, String> {
        let (code, out) = res?;
        if code != 0 { return Err(denied()); }
        real_path(Path::new(out.trim()))
    };
    if parse_common(repo_common)? != parse_common(wt_common)? { return Err(denied()); }
    let (code, branch) = branch_out?;
    if code != 0 || branch.trim() != plan.branch { return Err(denied()); }
    if let (Some(expected), Some(head_res)) = (expected_head, head_out) {
        let (code, head) = head_res?;
        if code != 0 || head.trim() != expected { return Err(denied()); }
    }
    Ok(container)
}

/// Undoes a mission that has no work in it: clean worktree and a branch still at `commit_base`. Anything else is
/// kept and the reason is returned.
pub fn remove(runner: &dyn Runner, plan: &Plan) -> Result<(), String> {
    if exists_at_all(&plan.path) {
        match git(runner, &plan.path, &["status", "--porcelain", "--untracked-files=all"]) {
            Ok((0, out)) if out.trim().is_empty() => {}
            Ok((0, _)) => return Err("el worktree tiene cambios sin commitear; lo conservo".into()),
            _ => return Err("no se pudo comprobar el worktree; lo conservo".into()),
        }
    }
    match branch_tip(runner, &plan.repo, &plan.branch) {
        Some(tip) if tip != plan.commit_base => return Err(format!("la rama {} tiene commits propios; la conservo", plan.branch)),
        _ => {}
    }
    if exists_at_all(&plan.path) {
        let path = plan.path.to_string_lossy().into_owned();
        match git(runner, &plan.repo, &["worktree", "remove", &path]) {
            Ok((0, _)) => {}
            Ok((_, out)) => return Err(format!("git worktree remove falló: {}", first_line(&out))),
            Err(e) => return Err(e),
        }
    }
    if branch_tip(runner, &plan.repo, &plan.branch).is_some() {
        match git(runner, &plan.repo, &["branch", "-D", &plan.branch]) {
            Ok((0, _)) => {}
            Ok((_, out)) => return Err(format!("no se pudo borrar la rama: {}", first_line(&out))),
            Err(e) => return Err(e),
        }
    }
    // Only succeeds when empty: other missions' folders are never touched.
    if let Some(container) = plan.path.parent() { let _ = std::fs::remove_dir(container); }
    Ok(())
}
