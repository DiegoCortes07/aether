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
    // Fast-path: a valid non-bare repository root whose `.git/HEAD` already resolves to a commit OID
    // definitely has commits — avoid 2 sequential `git` spawns (~450 ms on Windows).
    if super::control::resolve_exact_head_ref_and_oid(&repo).is_some() {
        return None;
    }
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

/// Target maximum length for `<container>/<slug>` on auto-generated slugs so worktree roots stay
/// concise even in deep nested directories (nested files inside the worktree are additionally
/// protected by `-c core.longpaths=true` on Windows).
const SAFE_WORKTREE_ROOT_CHARS: usize = 185;
/// Target maximum length for `<repo>/.git/worktrees/<slug>` so `$GIT_DIR` and its internal files
/// (`commondir`, `index.lock`, `HEAD`) stay well under Git-for-Windows' hardcoded 260-char `$GIT_DIR` buffer
/// (which `-c core.longpaths=true` does not override).
const SAFE_GIT_WORKTREE_DIR_CHARS: usize = 210;
/// Minimum clamped slug length when tightening for worktree root path budget (fits stem + `-{6-hex-shortid}`).
const MIN_CLAMPED_SLUG: usize = 12;
/// Minimum clamped slug length when `<repo>/.git/worktrees/` itself approaches `$GIT_DIR` limits (`shortid` alone).
const MIN_GIT_DIR_SLUG: usize = 6;

/// Auto-generated mission slug for `repo`: preserves full `slugify(text)` on ordinary paths, and
/// clamps long slugs on deep repo/container paths while preserving uniqueness with `shortid`.
pub(in crate::aether::dispatch) fn slug_for_repo(repo: &Path, text: &str, shortid: &str) -> String {
    let base = slugify(text);
    fit_slug_for_repo(repo, &base, shortid)
}

/// Fits an auto-generated worktree `slug` to both `<container>/<slug>` (`SAFE_WORKTREE_ROOT_CHARS`)
/// and `<repo>/.git/worktrees/<slug>` (`SAFE_GIT_WORKTREE_DIR_CHARS`).
pub(in crate::aether::dispatch) fn fit_slug_for_repo(repo: &Path, slug: &str, shortid: &str) -> String {
    let resolved = real_path(repo).unwrap_or_else(|_| repo.to_path_buf());
    let Some(name) = resolved.file_name().map(|n| n.to_string_lossy()) else { return slug.to_owned() };
    let Some(parent) = resolved.parent() else { return slug.to_owned() };
    let container = parent.join(format!("{name}-worktrees"));
    let git_worktrees = resolved.join(".git").join("worktrees");
    clamp_slug_for_paths(Some(&container), Some(&git_worktrees), slug, shortid)
}

/// Fits an explicit caller/model-supplied `slug` ONLY against Git-for-Windows' `$GIT_DIR` limit
/// (`<repo>/.git/worktrees/<slug> <= SAFE_GIT_WORKTREE_DIR_CHARS`), leaving `<container>/<slug>`
/// untouched (protected by `-c core.longpaths=true`) so explicit slugs like `cloud-profile` or
/// `sin-seguimiento` are preserved on ordinary and test paths.
pub(in crate::aether::dispatch) fn fit_named_slug_for_repo(repo: &Path, slug: &str, shortid: &str) -> String {
    let resolved = real_path(repo).unwrap_or_else(|_| repo.to_path_buf());
    let git_worktrees = resolved.join(".git").join("worktrees");
    clamp_slug_for_paths(None, Some(&git_worktrees), slug, shortid)
}

/// Clamps `slug` when `<container>/<slug>` would exceed `SAFE_WORKTREE_ROOT_CHARS`, appending
/// `-{shortid}` to preserve folder uniqueness across tasks that share the same prefix.
pub(in crate::aether::dispatch) fn clamp_slug_for_container(container: &Path, slug: &str, shortid: &str) -> String {
    clamp_slug_for_paths(Some(container), None, slug, shortid)
}

/// Clamps `slug` against the optional worktree root container budget (`SAFE_WORKTREE_ROOT_CHARS`) and/or
/// the `<repo>/.git/worktrees` admin directory budget (`SAFE_GIT_WORKTREE_DIR_CHARS`).
pub(in crate::aether::dispatch) fn clamp_slug_for_paths(
    container: Option<&Path>,
    git_worktrees: Option<&Path>,
    slug: &str,
    shortid: &str,
) -> String {
    if !slug.is_ascii() {
        return slug.to_owned();
    }
    let container_budget = match container {
        Some(dir) => {
            let container_len = dir.to_string_lossy().chars().count();
            if container_len + 1 + slug.len() > SAFE_WORKTREE_ROOT_CHARS {
                SAFE_WORKTREE_ROOT_CHARS
                    .saturating_sub(container_len + 1)
                    .clamp(MIN_CLAMPED_SLUG, SLUG_MAX)
            } else {
                SLUG_MAX
            }
        }
        None => SLUG_MAX,
    };
    let git_dir_budget = match git_worktrees {
        Some(dir) => {
            let dir_len = dir.to_string_lossy().chars().count();
            if dir_len + 1 + slug.len() > SAFE_GIT_WORKTREE_DIR_CHARS {
                SAFE_GIT_WORKTREE_DIR_CHARS
                    .saturating_sub(dir_len + 1)
                    .clamp(MIN_GIT_DIR_SLUG, SLUG_MAX)
            } else {
                SLUG_MAX
            }
        }
        None => SLUG_MAX,
    };
    let max_len = container_budget.min(git_dir_budget);
    if slug.len() <= max_len {
        return slug.to_owned();
    }
    if valid_shortid(shortid) && max_len < MIN_CLAMPED_SLUG {
        // Admin `$GIT_DIR` budget is tight enough that even a 1-char stem + `-{shortid}` won't fit comfortably:
        // use the 6-hex `shortid` itself (always a valid, unique slug).
        let candidate = if max_len >= shortid.len() + 2 {
            let stem_budget = max_len - shortid.len() - 1;
            let trimmed = slug[..stem_budget.min(slug.len())].trim_end_matches('-');
            if trimmed.is_empty() { shortid.to_owned() } else { format!("{trimmed}-{shortid}") }
        } else {
            shortid.to_owned()
        };
        debug_assert!(valid_slug(&candidate).is_ok(), "clamped slug must remain valid: {candidate}");
        return candidate;
    }
    let suffix = if valid_shortid(shortid) { format!("-{shortid}") } else { String::new() };
    let stem_budget = max_len.saturating_sub(suffix.len());
    if stem_budget == 0 {
        return if valid_shortid(shortid) { shortid.to_owned() } else { "mision".to_owned() };
    }
    let raw_prefix = &slug[..stem_budget.min(slug.len())];
    let trimmed = match raw_prefix.rfind('-') {
        Some(pos) if pos >= (stem_budget / 2).max(3) => raw_prefix[..pos].trim_end_matches('-'),
        _ => raw_prefix.trim_end_matches('-'),
    };
    let stem = if trimmed.is_empty() { "m" } else { trimmed };
    let candidate = format!("{stem}{suffix}");
    debug_assert!(valid_slug(&candidate).is_ok(), "clamped slug must remain valid: {candidate}");
    candidate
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

/// Prepends `-c core.longpaths=true` on Windows for real Git repositories so deep worktree paths
/// never fail checkout/removal on Windows' 260-char path limit. Skips the `-c` flag for synthetic
/// test dirs without `.git/HEAD` or `.git` file so mock `Runner` fixtures matching subcommand index 0
/// stay unaffected.
fn git_worktree_args<'a>(repo: &Path, args: &[&'a str]) -> Vec<&'a str> {
    let real_git_repo = repo.join(".git").join("HEAD").is_file() || repo.join(".git").is_file();
    if cfg!(windows) && real_git_repo {
        let mut out = Vec::with_capacity(args.len() + 2);
        out.push("-c");
        out.push("core.longpaths=true");
        out.extend_from_slice(args);
        out
    } else {
        args.to_vec()
    }
}

/// Extracts the most actionable error line from git output: prefers the first `fatal:` or `error:`
/// line so a benign progress line like `Preparing worktree (new branch '...')` never hides the
/// real failure, falling back to the last non-empty line, bounded to 160 chars.
pub(super) fn git_error_line(s: &str) -> String {
    let lines: Vec<&str> = s.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let chosen = lines
        .iter()
        .copied()
        .find(|line| {
            let lower = line.to_ascii_lowercase();
            lower.starts_with("fatal:") || lower.starts_with("error:")
        })
        .or_else(|| lines.last().copied())
        .unwrap_or("");
    crate::assistant::redact(chosen).chars().take(160).collect()
}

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
    // Always keep `aether/<slug>-<shortid>` so `/discard` (`integrate.rs`: `starts_with("aether/{slug}-")`)
    // recognizes every mission branch uniformly, even when `slug` was clamped for deep Windows paths.
    let branch = format!("aether/{slug}-{shortid}");
    // Zero-spawn fast path for standard non-bare Git repositories with loose/packed refs:
    // avoids 4 `git` subprocesses during launch planning (~250-500 ms on Windows).
    // Falls back to the parallel `git` checks whenever direct inspection cannot conclude
    // (subfolders, empty repos, reftable repos, or custom mock runners).
    let fast_plan = match start {
        None => super::control::resolve_exact_head_ref_and_oid(&repo)
            .zip(super::control::resolve_branch_tip(&repo, &branch))
            .map(|((source_branch, commit_base), existing)| (commit_base, source_branch, existing.is_some())),
        Some((start_branch, target_base)) => super::control::resolve_branch_tip(&repo, start_branch)
            .flatten()
            .filter(|tip| is_commit_id(tip))
            .zip(super::control::resolve_branch_tip(&repo, &branch))
            .map(|(commit_base, existing)| (commit_base, Some(target_base.to_owned()), existing.is_some())),
    };
    let (commit_base, source_branch, branch_exists) = if let Some(resolved) = fast_plan {
        resolved
    } else {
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
        (commit_base, source_branch, branch_exists)
    };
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
    let add_args = git_worktree_args(&plan.repo, &["worktree", "add", "-b", &plan.branch, &path, &plan.commit_base]);
    match git(runner, &plan.repo, &add_args) {
        Ok((0, _)) => {}
        Ok((_, out)) => return Err(format!("git worktree add falló: {}", git_error_line(&out))),
        Err(e) => return Err(e),
    }
    let fast_created_ok = super::control::resolve_exact_head_ref_and_oid(&plan.path)
        .is_some_and(|(b, oid)| b.as_deref() == Some(plan.branch.as_str()) && oid == plan.commit_base);
    if !fast_created_ok {
        let (head_ok, root_ok) = std::thread::scope(|scope| {
            let h_head = scope.spawn(|| matches!(git(runner, &plan.path, &["rev-parse", "HEAD"]), Ok((0, out)) if out.trim() == plan.commit_base));
            let h_root = scope.spawn(|| is_repo_root(runner, &plan.path).is_ok());
            (h_head.join().unwrap_or(false), h_root.join().unwrap_or(false))
        });
        if !root_ok || !head_ok {
            let _ = remove(runner, plan);
            return Err("el worktree creado no quedó como se esperaba; se deshizo".into());
        }
    }
    Ok(())
}

/// Revalidate the exact created destination before granting its one-shot spawn scope.
/// A nearby directory or a forged .git pointer is not a registered mission worktree.
pub(crate) fn spawn_scope(runner: &dyn Runner, plan: &Plan) -> Result<String, String> {
    let container = verify_registered(runner, plan, Some(&plan.commit_base))?;
    Ok(container.to_string_lossy().into_owned())
}

/// Zero-spawn local recheck used right after [`spawn_scope`] before consuming the single-use spawn token:
/// re-verifies the path, non-symlink container/worktree, `.git` back-pointer, shared common git dir, branch,
/// and base commit without spawning another round of `git` subprocesses. Falls back to `spawn_scope` if
/// direct `.git` file inspection cannot conclude (e.g. reftable backend).
pub(crate) fn recheck_spawn_scope_fast(plan: &Plan) -> Result<(), String> {
    let denied = || "el worktree de la misión ya no coincide con el destino aprobado".to_owned();
    valid_slug(&plan.slug)?;
    let repo = real_path(&plan.repo)?;
    let name = repo.file_name().ok_or_else(denied)?.to_string_lossy();
    let container = repo.parent().ok_or_else(denied)?.join(format!("{name}-worktrees"));
    if plan.path != container.join(&plan.slug) || !unchanged_path(&plan.path) { return Err(denied()); }
    container_ok(&container)?;
    let destination = real_path(&plan.path)?;
    match verify_worktree_on_disk(&repo, &destination, plan, Some(&plan.commit_base)) {
        Some(Ok(())) => Ok(()),
        Some(Err(e)) => Err(e),
        None => spawn_scope(&crate::aether::workspace::SystemRunner, plan).map(|_| ()),
    }
}

/// Verifies the on-disk `.git` pointers, shared common dir, `gitdir` back-pointer, branch, and optional HEAD OID
/// with zero `git` spawns. Returns `None` only when direct inspection cannot conclude (caller falls back to `git`).
fn verify_worktree_on_disk(
    repo: &Path,
    destination: &Path,
    plan: &Plan,
    expected_head: Option<&str>,
) -> Option<Result<(), String>> {
    let denied = || "el worktree de la misión ya no coincide con el destino aprobado".to_owned();
    let (_, repo_common) = super::control::resolve_exact_git_dirs(repo)?;
    let (wt_git, wt_common) = super::control::resolve_exact_git_dirs(destination)?;
    let (disk_branch, disk_head) = super::control::resolve_exact_head_ref_and_oid(destination)?;
    let Ok(repo_common_real) = real_path(&repo_common) else { return Some(Err(denied())) };
    let Ok(wt_common_real) = real_path(&wt_common) else { return Some(Err(denied())) };
    if repo_common_real != wt_common_real {
        return Some(Err(denied()));
    }
    let Ok(wt_git_real) = real_path(&wt_git) else { return Some(Err(denied())) };
    if !wt_git_real.starts_with(repo_common_real.join("worktrees")) {
        return Some(Err(denied()));
    }
    // Check Git's worktree admin back-pointer (`<common>/worktrees/<name>/gitdir` -> `<destination>/.git`).
    let back_ptr = super::control::read_small_git_file(&wt_git_real.join("gitdir"));
    let expected_marker = real_path(&destination.join(".git")).ok();
    let back_matches = back_ptr.as_deref()
        .and_then(|p| {
            let candidate = if Path::new(p).is_absolute() { PathBuf::from(p) } else { wt_git_real.join(p) };
            real_path(&candidate).ok()
        })
        .zip(expected_marker)
        .is_some_and(|(actual, expected)| actual == expected);
    if !back_matches {
        return Some(Err(denied()));
    }
    if disk_branch.as_deref() != Some(plan.branch.as_str()) {
        return Some(Err(denied()));
    }
    if expected_head.is_some_and(|expected| disk_head != expected) {
        return Some(Err(denied()));
    }
    Some(Ok(()))
}

/// Checks whether a NUL-delimited `git worktree list --porcelain -z` payload registers `destination`
/// on `refs/heads/<branch>` and (when requested) at `expected_head`.
fn porcelain_matches_worktree(entries: &str, destination: &Path, branch: &str, expected_head: Option<&str>) -> bool {
    let expected_ref = format!("refs/heads/{branch}");
    let mut cur_path: Option<&str> = None;
    let mut cur_head: Option<&str> = None;
    let mut cur_branch: Option<&str> = None;
    let mut cur_invalid = false;
    let check_record = |path: Option<&str>, head: Option<&str>, br: Option<&str>, invalid: bool| -> bool {
        if invalid { return false; }
        let Some(p) = path else { return false };
        if !real_path(Path::new(p)).is_ok_and(|real| real == destination) { return false; }
        if br != Some(expected_ref.as_str()) { return false; }
        if let Some(exp) = expected_head {
            if head != Some(exp) { return false; }
        }
        true
    };
    for field in entries.split('\0') {
        if field.is_empty() {
            if check_record(cur_path, cur_head, cur_branch, cur_invalid) {
                return true;
            }
            cur_path = None;
            cur_head = None;
            cur_branch = None;
            cur_invalid = false;
            continue;
        }
        if let Some(p) = field.strip_prefix("worktree ") {
            cur_path = Some(p);
        } else if let Some(h) = field.strip_prefix("HEAD ") {
            cur_head = Some(h.trim());
        } else if let Some(b) = field.strip_prefix("branch ") {
            cur_branch = Some(b.trim());
        } else if field == "bare" || field == "detached" || field.starts_with("prunable") {
            cur_invalid = true;
        }
    }
    check_record(cur_path, cur_head, cur_branch, cur_invalid)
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
    // Fast path: verify `.git` pointers, shared common dir, `gitdir` back-pointer, branch and HEAD directly on disk
    // and cross-check against ONE `git worktree list --porcelain -z` call (1 git spawn instead of 7).
    if let Some(disk_result) = verify_worktree_on_disk(&repo, &destination, plan, expected_head) {
        disk_result?;
        let (code, entries) = git(runner, &repo, &["worktree", "list", "--porcelain", "-z"]).map_err(|_| denied())?;
        if code != 0 || !porcelain_matches_worktree(&entries, &destination, &plan.branch, expected_head) {
            return Err(denied());
        }
        return Ok(container);
    }
    // Fallback when direct `.git` inspection cannot conclude (e.g. reftable backend or synthetic runner):
    // run every independent read-only verification command in parallel.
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
        let status_args = git_worktree_args(&plan.path, &["status", "--porcelain", "--untracked-files=all"]);
        match git(runner, &plan.path, &status_args) {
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
        let remove_args = git_worktree_args(&plan.repo, &["worktree", "remove", &path]);
        match git(runner, &plan.repo, &remove_args) {
            Ok((0, _)) => {}
            Ok((_, out)) => return Err(format!("git worktree remove falló: {}", git_error_line(&out))),
            Err(e) => return Err(e),
        }
    }
    if branch_tip(runner, &plan.repo, &plan.branch).is_some() {
        match git(runner, &plan.repo, &["branch", "-D", &plan.branch]) {
            Ok((0, _)) => {}
            Ok((_, out)) => return Err(format!("no se pudo borrar la rama: {}", git_error_line(&out))),
            Err(e) => return Err(e),
        }
    }
    // Only succeeds when empty: other missions' folders are never touched.
    if let Some(container) = plan.path.parent() { let _ = std::fs::remove_dir(container); }
    Ok(())
}

#[cfg(test)]
mod fast_verify_tests {
    use super::*;
    use crate::aether::workspace::SystemRunner;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CountingRunner {
        inner: SystemRunner,
        calls: AtomicUsize,
    }

    impl Runner for CountingRunner {
        fn run(&self, program: &str, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.inner.run(program, args, cwd)
        }
    }

    #[test]
    fn fast_plan_create_and_spawn_scope_minimize_git_spawns_and_catch_tampering() {
        let t = crate::aether::dispatch::worktree_tests::temp_repo();
        let runner = CountingRunner { inner: SystemRunner, calls: AtomicUsize::new(0) };

        // Normal committed repo: folder_reason and plan resolve from `.git` files with zero git spawns.
        assert_eq!(folder_reason(&runner, &t.repo), None);
        let p = plan(&runner, &t.repo, "fast-scope", "abcdef").unwrap();
        assert_eq!(runner.calls.load(Ordering::SeqCst), 0, "folder_reason + plan should need 0 git spawns");

        // create needs only 1 git spawn (`git worktree add`).
        create(&runner, &p).unwrap();
        assert_eq!(runner.calls.load(Ordering::SeqCst), 1, "create should need only 1 git spawn");

        // spawn_scope needs only 1 git spawn (`git worktree list --porcelain -z`).
        let scope = spawn_scope(&runner, &p).unwrap();
        assert_eq!(scope, p.path.parent().unwrap().to_string_lossy());
        assert_eq!(runner.calls.load(Ordering::SeqCst), 2, "spawn_scope should add only 1 git spawn");

        // Fast recheck uses 0 git spawns and rejects wrong branch, wrong commit, or forged .git pointer.
        assert!(recheck_spawn_scope_fast(&p).is_ok());
        let mut bad_branch = p.clone();
        bad_branch.branch = "main".into();
        assert!(recheck_spawn_scope_fast(&bad_branch).is_err());
        let mut bad_commit = p.clone();
        bad_commit.commit_base = "0".repeat(40);
        assert!(recheck_spawn_scope_fast(&bad_commit).is_err());

        // Forged .git pointer pointing to another repository is rejected by both fast recheck and spawn_scope.
        let other = crate::aether::dispatch::worktree_tests::temp_repo();
        let original_git = std::fs::read_to_string(p.path.join(".git")).unwrap();
        std::fs::write(p.path.join(".git"), format!("gitdir: {}\n", other.repo.join(".git").display())).unwrap();
        assert!(recheck_spawn_scope_fast(&p).is_err());
        assert!(spawn_scope(&runner, &p).is_err());
        std::fs::write(p.path.join(".git"), original_git).unwrap();
        assert!(recheck_spawn_scope_fast(&p).is_ok());
    }

    #[test]
    fn clamp_slug_for_container_shortens_long_spanish_slugs_and_preserves_uniqueness() {
        let short_container = Path::new(r"C:\work\proj-worktrees");
        let spanish = slugify("Agregar pruebas unitarias de router y parser");
        assert_eq!(clamp_slug_for_container(short_container, &spanish, "60e772"), spanish);

        let deep_container = Path::new(
            r"C:\Users\diego\Aether-worktrees\.aether-test-temp\phase3\live-iter1\agent-with-task-openai-12345678-1234-1234-1234-1234567890ab\deep-workspace\fixture-repo-worktrees"
        );
        let a = clamp_slug_for_container(deep_container, "agregar-pruebas-unitarias-de-route", "60e772");
        let b = clamp_slug_for_container(deep_container, "agregar-pruebas-unitarias-de-parser", "91f00a");
        assert!(valid_slug(&a).is_ok(), "clamped slug invalid: {a}");
        assert!(valid_slug(&b).is_ok(), "clamped slug invalid: {b}");
        assert!(a.len() < "agregar-pruebas-unitarias-de-route".len(), "expected clamping, got {a}");
        assert!(a.ends_with("-60e772") && b.ends_with("-91f00a"), "{a} vs {b}");
        assert_ne!(a, b);
    }

    #[test]
    fn clamp_slug_for_paths_protects_windows_git_dir_budget_for_explicit_named_slugs() {
        // Explicit short and moderate-path slugs (like `cloud-profile`, `sin-seguimiento`, `css-menu-otro`)
        // stay untouched because `<repo>\.git\worktrees\<slug>` fits comfortably under `$GIT_DIR` limits.
        let short_repo = Path::new(r"C:\work\proj");
        assert_eq!(fit_named_slug_for_repo(short_repo, "my-explicit-slug", "a1b2c3"), "my-explicit-slug");
        let test_temp_repo = Path::new(
            r"C:\Users\diego\Aether-worktrees\.aether-test-temp\iter2\aether-dispatch-test-12345678-1234-1234-1234-1234567890ab\proj"
        );
        for explicit in ["cloud-profile", "sin-seguimiento", "css-menu-otro", "four-files"] {
            assert_eq!(fit_named_slug_for_repo(test_temp_repo, explicit, "a1b2c3"), explicit);
        }

        // Deep Windows repo path where `<repo>\.git\worktrees\<explicit-slug>` exceeds Git-for-Windows' `$GIT_DIR` budget.
        let deep_repo = Path::new(
            r"C:\Users\diego\Aether-worktrees\.aether-test-temp\phase3\live-iter2\agent-with-task-warm-opencode-12345678-1234-1234-1234-1234567890ab\very-deep-nested-workspace\fixture-repo"
        );
        let explicit = "agregar-pruebas-unitarias-route-handler";
        let fitted = fit_named_slug_for_repo(deep_repo, explicit, "60e772");
        assert!(valid_slug(&fitted).is_ok(), "fitted explicit slug invalid: {fitted}");
        let git_dir_len = deep_repo.join(".git").join("worktrees").join(&fitted).to_string_lossy().chars().count();
        assert!(git_dir_len <= SAFE_GIT_WORKTREE_DIR_CHARS + MIN_GIT_DIR_SLUG, "expected safe $GIT_DIR length, got {git_dir_len} ({fitted})");
        assert!(fitted.ends_with("60e772"), "unique shortid must be preserved: {fitted}");

        // Ultra-deep repo where `<repo>\.git\worktrees\` itself nears 210 chars: falls back to `shortid` (6 chars).
        let ultra_git_wt = Path::new(
            r"C:\Users\diego\Aether-worktrees\.aether-test-temp\phase3\live-iter2\agent-with-task-warm-opencode-12345678-1234-1234-1234-1234567890ab\very-deep-nested-workspace\extra-subdir-level\fixture-repo\.git\worktrees"
        );
        let ultra = clamp_slug_for_paths(None, Some(ultra_git_wt), explicit, "60e772");
        assert_eq!(ultra, "60e772");
        assert!(valid_slug(&ultra).is_ok());
    }

    #[test]
    fn git_error_line_extracts_fatal_or_error_line_past_preparing_worktree_progress() {
        let out = "Preparing worktree (new branch 'aether/agregar-pruebas-unitarias-de-route-60e772')\nfatal: cannot create directory at 'deep/path': Filename too long\n";
        assert_eq!(
            git_error_line(out),
            "fatal: cannot create directory at 'deep/path': Filename too long"
        );
        let err_out = "Preparing worktree (new branch 'aether/x-111111')\nerror: unable to create file foo.rs: Invalid argument\n";
        assert_eq!(git_error_line(err_out), "error: unable to create file foo.rs: Invalid argument");
        let plain = "line one\nlast detail\n";
        assert_eq!(git_error_line(plain), "last detail");
    }

    #[test]
    fn worktree_create_passes_longpaths_on_windows_real_repos() {
        use std::sync::Mutex;
        struct RecordingRunner {
            inner: SystemRunner,
            seen: Mutex<Vec<Vec<String>>>,
        }
        impl Runner for RecordingRunner {
            fn run(&self, program: &str, args: &[String], cwd: &Path) -> Result<(i32, String), String> {
                self.seen.lock().unwrap().push(args.to_vec());
                self.inner.run(program, args, cwd)
            }
        }
        let t = crate::aether::dispatch::worktree_tests::temp_repo();
        let runner = RecordingRunner { inner: SystemRunner, seen: Mutex::new(Vec::new()) };
        let p = plan(&runner, &t.repo, "agregar-60e772", "60e772").unwrap();
        assert_eq!(p.branch, "aether/agregar-60e772-60e772", "branch must always keep `aether/<slug>-<shortid>` for /discard");
        create(&runner, &p).unwrap();
        let calls = runner.seen.lock().unwrap();
        assert_eq!(calls.len(), 1);
        if cfg!(windows) {
            assert_eq!(&calls[0][..4], &["-c", "core.longpaths=true", "worktree", "add"][..]);
        } else {
            assert_eq!(&calls[0][..2], &["worktree", "add"][..]);
        }
    }
}
