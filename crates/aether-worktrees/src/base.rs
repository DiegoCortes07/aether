//! Which branch everything is compared against, and where that answer came from.
use crate::{config::CONFIG_FILE, git};
use std::path::Path;

/// The rule that picked the base branch, in priority order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaseSource {
    Flag,
    Config,
    OriginHead,
    InitDefaultBranch,
    Main,
    Master,
    MainWorktree,
}

impl BaseSource {
    /// Stable token for JSON output.
    pub fn token(self) -> &'static str {
        match self {
            BaseSource::Flag => "flag",
            BaseSource::Config => "config",
            BaseSource::OriginHead => "origin-head",
            BaseSource::InitDefaultBranch => "init-default-branch",
            BaseSource::Main => "main",
            BaseSource::Master => "master",
            BaseSource::MainWorktree => "main-worktree",
        }
    }

    /// Spanish explanation for the status table.
    pub fn label(self) -> String {
        match self {
            BaseSource::Flag => "indicada con --base".to_owned(),
            BaseSource::Config => format!("definida en {CONFIG_FILE}"),
            BaseSource::OriginHead => "rama por defecto del remoto, origin/HEAD".to_owned(),
            BaseSource::InitDefaultBranch => "init.defaultBranch de git".to_owned(),
            BaseSource::Main => "existe la rama main".to_owned(),
            BaseSource::Master => "existe la rama master".to_owned(),
            BaseSource::MainWorktree => "rama del worktree principal".to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Base {
    /// Short name of a local branch that exists.
    pub branch: String,
    pub source: BaseSource,
}

/// Resolves the base branch of the repository that contains `repo`:
///
/// 1. `flag` (`--base`), 2. `configured` (the config file's `base`): either must name an
///    existing local branch or the call fails; an explicit choice is never replaced by a guess.
/// 3. `refs/remotes/origin/HEAD`, 4. `init.defaultBranch`, 5. `main`, 6. `master`: each is used
///    only when a local branch of that name exists.
/// 7. The branch checked out in the main worktree.
pub fn resolve(repo: &Path, flag: Option<&str>, configured: Option<&str>) -> Result<Base, String> {
    for (choice, source, origin) in [(flag, BaseSource::Flag, "--base".to_owned()), (configured, BaseSource::Config, format!("\"base\" en {CONFIG_FILE}"))] {
        let Some(choice) = choice else { continue };
        let branch = choice.strip_prefix("refs/heads/").unwrap_or(choice);
        if !git::branch_exists(repo, branch)? {
            return Err(format!("la rama base \"{branch}\" ({origin}) no existe como rama local"));
        }
        return Ok(Base { branch: branch.to_owned(), source });
    }

    let origin_head = git::run(repo, ["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"])?;
    let init_default = git::run(repo, ["config", "--get", "init.defaultBranch"])?;
    let candidates = [
        (origin_head.success().then(|| origin_head.stdout.trim().strip_prefix("refs/remotes/origin/").map(str::to_owned)).flatten(), BaseSource::OriginHead),
        (init_default.success().then(|| init_default.stdout.trim().to_owned()), BaseSource::InitDefaultBranch),
        (Some("main".to_owned()), BaseSource::Main),
        (Some("master".to_owned()), BaseSource::Master),
    ];
    for (candidate, source) in candidates {
        let Some(branch) = candidate.filter(|branch| !branch.is_empty()) else { continue };
        if git::branch_exists(repo, &branch)? {
            return Ok(Base { branch, source });
        }
    }

    match main_worktree_branch(repo)? {
        Some(branch) if git::branch_exists(repo, &branch)? => Ok(Base { branch, source: BaseSource::MainWorktree }),
        Some(branch) => Err(format!("la rama \"{branch}\" del worktree principal aún no tiene commits: no hay nada que comparar")),
        None => Err(format!("no se pudo determinar la rama base: indícala con --base o con \"base\" en {CONFIG_FILE}")),
    }
}

/// The branch HEAD names in the main worktree. A bare repository has no checkout, but its HEAD
/// still names its default branch.
fn main_worktree_branch(repo: &Path) -> Result<Option<String>, String> {
    let Some(main) = git::worktrees(repo)?.into_iter().next() else { return Ok(None) };
    if main.branch.is_some() || !main.bare {
        return Ok(main.branch);
    }
    let head = git::run(&main.path, ["symbolic-ref", "--quiet", "HEAD"])?;
    // The full ref, shortened by hand: `--short` turns ambiguous with a tag of the same name.
    Ok(head.success().then(|| head.stdout.trim().strip_prefix("refs/heads/").map(str::to_owned)).flatten().filter(|branch| !branch.is_empty()))
}
