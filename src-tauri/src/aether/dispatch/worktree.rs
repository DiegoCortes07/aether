//! A mission's own worktree, next to the repository (ADR-01): `<repo-parent>/<repo-name>-worktrees/<slug>` on the
//! branch `aether/<slug>-<shortid>`, started from the repository's `HEAD`. Every check runs before anything is
//! created, and the only thing ever removed is what this module just created and that still has no work in it.
//!
//! git runs through `workspace::Runner` (no shell, arguments as a list, hooks and fsmonitor pinned off), always with
//! the repository or the mission worktree as its folder: the user's checked-out branch and files never change.
use std::path::{Path, PathBuf};

use crate::aether::workspace::{is_repo_root, real_path, unchanged_path, Runner};

#[path = "brief_snapshot.rs"]
mod brief_snapshot;
pub(crate) use brief_snapshot::BriefSnapshot;

/// Longest slug: it ends up in a folder name and a branch name.
pub const SLUG_MAX: usize = 40;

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
    /// Exact input brief data on the approval card, if dispatch detected any.
    pub(crate) briefs: Option<BriefSnapshot>,
}

impl Plan {
    /// A mission that works directly on an authorized folder that is not a Git repository (`isolation: "folder"`): the
    /// folder is both `repo` and `path`, and there is no branch or base commit (both empty).
    pub fn folder(path: PathBuf, slug: &str) -> Plan {
        Plan { repo: path.clone(), path, branch: String::new(), slug: slug.to_owned(), commit_base: String::new(), source_branch: None, briefs: None }
    }

    /// Detect an input brief reference without accessing the filesystem.
    pub(super) fn references_brief(task: &str) -> bool {
        !brief_snapshot::input_paths(task).is_empty()
    }

    /// Resolve the exact selected brief and references in each independent request from the pinned commit.
    /// Every input goes through the same path, content, and aggregate limits before anything is created.
    pub(super) fn snapshot_brief_requests<'a>(&self, runner: &dyn Runner, selected: Option<&str>, requests: impl IntoIterator<Item = &'a str>) -> Result<BriefSnapshot, String> {
        brief_snapshot::snapshot_requests(runner, self, selected, requests)
    }

    /// Read the input briefs of a single request.
    pub(crate) fn snapshot_briefs(&self, runner: &dyn Runner, task: &str) -> Result<BriefSnapshot, String> {
        self.snapshot_brief_requests(runner, None, [task])
    }

    /// Whether this is a folder mission: no worktree, no branch, nothing to merge or discard.
    pub fn is_folder(&self) -> bool { self.branch.is_empty() }
}

#[cfg(test)]
#[test]
fn brief_preflight_counts_the_exact_binding_and_inputs_from_both_requests() {
    use crate::aether::workspace::SystemRunner;

    let plan = Plan::folder(PathBuf::new(), "brief-inputs");
    let human = r"Lee `docs\Mission Brief.md` y `human.md`; crea `output.md`";
    let raw = "Lee `first.md` y `second.md`";
    let selected = Some(r"docs\Mission Brief.md");
    // The slash-variant duplicate and the output don't count; the four remaining paths reach the folder guard.
    assert_eq!(plan.snapshot_brief_requests(&SystemRunner, selected, [human, raw]).unwrap_err(),
        "Los briefs de entrada requieren un commit y un worktree Git aislado");
    // Adding one more raw input exceeds the cap only when the selected file and the human inputs both count.
    let raw = "Lee `first.md`, `second.md` y `third.md`";
    assert_eq!(plan.snapshot_brief_requests(&SystemRunner, selected, [human, raw]).unwrap_err(),
        "La misión menciona demasiados briefs de entrada");
}

/// The nearest folder at or above `folder` that holds a `.git` entry or is itself a bare repository (a repository, or
/// inside one), read from the file system: a folder mission never runs git.
pub fn git_ancestor(folder: &Path) -> Option<PathBuf> {
    folder.ancestors().find(|dir| exists_at_all(&dir.join(".git")) || looks_bare(dir)).map(Path::to_path_buf)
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

pub(super) fn is_commit_id(id: &str) -> bool { matches!(id.len(), 40 | 64) && id.chars().all(|c| c.is_ascii_hexdigit()) }

pub(super) fn git(runner: &dyn Runner, dir: &Path, args: &[&str]) -> Result<(i32, String), String> {
    runner.run("git", &args.iter().map(|a| a.to_string()).collect::<Vec<_>>(), dir)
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
    is_repo_root(runner, &repo)?;
    let (commit_base, source_branch) = match start {
        None => {
            let commit_base = match git(runner, &repo, &["rev-parse", "--verify", "HEAD"]) {
                Ok((0, out)) if is_commit_id(out.trim()) => out.trim().to_owned(),
                _ => return Err("ese repositorio no tiene ningún commit todavía".into()),
            };
            let source_branch = match git(runner, &repo, &["symbolic-ref", "--quiet", "--short", "HEAD"]) {
                Ok((0, out)) => out.lines().map(str::trim).rfind(|l| !l.is_empty()).map(str::to_owned),
                _ => None,
            };
            (commit_base, source_branch)
        }
        Some((start_branch, target_base)) => {
            let commit_base = match branch_tip(runner, &repo, start_branch) {
                Some(tip) if is_commit_id(&tip) => tip,
                _ => return Err(format!("la rama local «{start_branch}» no existe")),
            };
            (commit_base, Some(target_base.to_owned()))
        }
    };
    let name = repo.file_name().map(|n| n.to_string_lossy().into_owned()).ok_or_else(|| "carpeta no válida".to_owned())?;
    let parent = repo.parent().ok_or_else(|| "el repositorio no puede estar en la raíz de un disco".to_owned())?;
    let container = parent.join(format!("{name}-worktrees"));
    container_ok(&container)?;
    let path = container.join(slug);
    if exists_at_all(&path) { return Err(format!("ya existe la carpeta de la misión «{slug}»; no la toco")); }
    let branch = format!("aether/{slug}-{shortid}");
    if branch_tip(runner, &repo, &branch).is_some() { return Err(format!("ya existe la rama {branch}")); }
    Ok(Plan { repo, path, branch, slug: slug.to_owned(), commit_base, source_branch, briefs: None })
}

/// `git worktree add -b <branch> <path> <commit_base>`, after checking again that nothing appeared in between.
pub fn create(runner: &dyn Runner, plan: &Plan) -> Result<(), String> {
    if let Some(briefs) = &plan.briefs { briefs.revalidate(runner, plan)?; }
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
    let head_ok = matches!(git(runner, &plan.path, &["rev-parse", "HEAD"]), Ok((0, out)) if out.trim() == plan.commit_base);
    if is_repo_root(runner, &plan.path).is_err() || !head_ok {
        let _ = remove(runner, plan);
        return Err("el worktree creado no quedó como se esperaba; se deshizo".into());
    }
    Ok(())
}

/// Revalidate the exact created destination before granting its one-shot spawn scope.
/// A nearby directory or a forged .git pointer is not a registered mission worktree.
pub(crate) fn spawn_scope(runner: &dyn Runner, plan: &Plan) -> Result<String, String> {
    let container = registered(runner, plan)?;
    let denied = || "el worktree de la misión ya no coincide con el destino aprobado".to_owned();
    let (code, head) = git(runner, &plan.path, &["rev-parse", "HEAD"])?;
    if code != 0 || head.trim() != plan.commit_base { return Err(denied()); }
    Ok(container.to_string_lossy().into_owned())
}

/// The mission's worktree is still exactly what this module created: `<repo-parent>/<repo-name>-worktrees/<slug>`, a
/// real folder (no link), registered in the repository's `git worktree list`, sharing its git directory and on the
/// mission's own branch. Returns the container folder. Whatever the worktree's commit is now (`spawn_scope` adds that).
pub(crate) fn registered(runner: &dyn Runner, plan: &Plan) -> Result<PathBuf, String> {
    let denied = || "el worktree de la misión ya no coincide con el destino aprobado".to_owned();
    valid_slug(&plan.slug)?;
    let repo = real_path(&plan.repo)?;
    let name = repo.file_name().ok_or_else(denied)?.to_string_lossy();
    let container = repo.parent().ok_or_else(denied)?.join(format!("{name}-worktrees"));
    if plan.path != container.join(&plan.slug) || !unchanged_path(&plan.path) { return Err(denied()); }
    container_ok(&container)?;
    is_repo_root(runner, &repo)?;
    is_repo_root(runner, &plan.path)?;
    let (code, entries) = git(runner, &repo, &["worktree", "list", "--porcelain", "-z"])?;
    let destination = real_path(&plan.path)?;
    if code != 0 || !entries.split('\0').filter_map(|s| s.strip_prefix("worktree "))
        .any(|p| real_path(Path::new(p)).is_ok_and(|p| p == destination)) {
        return Err(denied());
    }
    let common = |dir: &Path| -> Result<PathBuf, String> {
        let (code, out) = git(runner, dir, &["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
        if code != 0 { return Err(denied()); }
        real_path(Path::new(out.trim()))
    };
    if common(&repo)? != common(&plan.path)? { return Err(denied()); }
    let (code, branch) = git(runner, &plan.path, &["symbolic-ref", "--short", "HEAD"])?;
    if code != 0 || branch.trim() != plan.branch { return Err(denied()); }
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
