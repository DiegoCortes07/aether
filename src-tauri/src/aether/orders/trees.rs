//! The Git of an order: a branch and a folder of its own, where the work of its agents is joined, and the move of the
//! target once that passed. Nothing is ever joined in a folder of the user, and no branch is forced. What a process that
//! died left half done is undone, and kept under a reference of the order in case it was worth something.
use super::driver::{Landed, Merged, Snag};
use super::model::{Aim, Problem, Tip, Tree};
use super::stopped::Left;
use crate::aether::compute::auto::delivery::{advance_branch, branch_tip, conflicted_files, git, git_long, git_with_identity, is_ancestor, Advance};
use crate::aether::dispatch::worktree;
use crate::aether::workspace::{worktree_project, Runner};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A lock older than this belongs to a Git that died: in the folder of an order only its own process writes.
const LOCK_IS_OLD: Duration = Duration::from_secs(60);

fn local(said: impl Into<String>) -> Snag { Snag::new(Problem::Local, "", said) }

fn folder(tree: &Tree) -> PathBuf { PathBuf::from(&tree.path) }

/// The main checkout of the repository that `path` is a worktree of, or `path` itself.
pub(super) fn main_checkout(path: &Path) -> PathBuf { worktree_project(path).map_or_else(|| path.to_owned(), |tree| tree.parent) }

/// Every branch of the repository: first the ones that work usually ends in, then the last ones used.
pub(super) fn branches(runner: &dyn Runner, repo: &Path) -> Result<Vec<String>, String> {
    let list = git(runner, repo, &["for-each-ref", "--sort=-committerdate", "--format=%(if)%(HEAD)%(then)here%(else)other%(end) %(refname:lstrip=2)", "refs/heads"])?;
    let mut branches: Vec<(u8, String)> = list.lines().filter_map(|line| {
        // Git puts its own warnings among them.
        let (place, name) = line.trim().split_once(' ').filter(|(place, _)| matches!(*place, "here" | "other"))?;
        let usual = ["develop", "main", "master"].contains(&name);
        Some((match (usual, place) { (true, _) => 0, (_, "here") => 1, _ if name.starts_with("aether/") => 3, _ => 2 }, name.to_owned()))
    }).collect();
    branches.sort_by_key(|(place, _)| *place);
    Ok(branches.into_iter().map(|(_, name)| name).collect())
}

pub(super) fn planned(repo: &Path, tree: &Tree) -> worktree::Plan {
    let path = folder(tree);
    let slug = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    worktree::Plan { repo: repo.to_owned(), path, branch: tree.branch.clone(), slug, commit_base: tree.base.clone(), source_branch: None, folder_reason: None }
}

pub(super) fn tree_of(plan: &worktree::Plan) -> Tree {
    Tree { branch: plan.branch.clone(), path: plan.path.to_string_lossy().into_owned(), base: plan.commit_base.clone() }
}

/// Names a branch and a folder that nobody has. They start from the end of `from`, or from where the repository is when it
/// is not known. `id`: six hexadecimal digits that nobody else uses.
pub(super) fn name(runner: &dyn Runner, repo: &Path, from: Option<&str>, title: &str, id: &str) -> Result<worktree::Plan, String> {
    let plan = |slug: &str| match from {
        Some(branch) => worktree::plan_from_branch(runner, repo, branch, branch, slug, id),
        None => worktree::plan(runner, repo, slug, id),
    };
    let slug = worktree::slugify(title);
    // The folder has the name without the id, so the same title twice would want the same one.
    plan(&slug).or_else(|why| if why.starts_with("ya existe la carpeta") { plan(&worktree::slugify(&format!("{id} {title}"))) } else { Err(why) })
}

/// What no commit of that folder holds; a new folder is one line, whatever it has inside. Git puts its own warnings among them.
fn loose(runner: &dyn Runner, path: &Path) -> Result<Vec<String>, Snag> {
    let list = git_long(runner, path, &["status", "--porcelain", "--untracked-files=normal"]).map_err(local)?;
    Ok(list.lines().filter_map(|line| {
        let (state, file) = (line.get(..3)?, line.get(3..)?);
        let listed = state.ends_with(' ') && state != "   " && state[..2].bytes().all(|c| b" MTADRCU?!".contains(&c));
        (listed && !file.is_empty()).then(|| file.trim_matches('"').to_owned())
    }).collect())
}

/// How whoever worked in a folder left it. `base`: the commit that work starts from.
pub(super) fn left(runner: &dyn Runner, tree: &Tree, base: &str) -> Result<Left, Snag> {
    let path = folder(tree);
    let halfway = aether_worktrees::status::operation_in(&path).is_some();
    Ok(Left { base: base.to_owned(), head: head(runner, tree)?, loose: loose(runner, &path)?, halfway })
}

/// Brings what an agent had not committed to the folder of the one that goes on with its work, which starts at the same
/// commit. The first one may still be at it, so nothing of its folder is written, not even its index. `false`: there was
/// nothing to bring.
pub(super) fn carry(runner: &dyn Runner, from: &Tree, to: &Tree) -> Result<bool, Snag> {
    if loose(runner, &folder(from))?.is_empty() { return Ok(false); }
    let here = folder(to);
    let run = |args: &[&str]| git(runner, &here, args).map_err(local);
    // Git reads the files of the other folder with the index of this one.
    git_long(runner, &here, &[&format!("--work-tree={}", from.path), "add", "--all"]).map_err(local)?;
    let written = run(&["write-tree"])?;
    let content = written.lines().map(str::trim).rfind(|line| worktree::is_commit_id(line)).ok_or_else(|| local("no pude leer lo que el otro agente dejó sin commit"))?;
    // Back to the commit, then on to what was read: that is what writes the files here, and removes the ones it removed.
    run(&["reset", "--hard", "HEAD"])?;
    run(&["read-tree", "-m", "-u", "HEAD", content])?;
    // Loose again, as it was there.
    run(&["reset", "--quiet"]).map(|_| true)
}

pub(super) fn plant(runner: &dyn Runner, repo: &Path, from: Option<&str>, title: &str, id: &str) -> Result<Tree, Snag> {
    name(runner, repo, from, &format!("encargo {title}"), id).map(|plan| tree_of(&plan)).map_err(local)
}

/// Makes the branch and the folder, or finds them made and ready to join something in them.
pub(super) fn grow(runner: &dyn Runner, repo: &Path, tree: &Tree) -> Result<(), Snag> {
    let made = folder(tree).exists();
    stand(runner, repo, tree)?;
    if made { tidy(runner, repo, tree) } else { Ok(()) }
}

/// Makes the branch and the folder, or finds them made. What is in the folder stays as it is.
pub(super) fn stand(runner: &dyn Runner, repo: &Path, tree: &Tree) -> Result<(), Snag> {
    if folder(tree).exists() { return worktree::registered(runner, &planned(repo, tree)).map(|_| ()).map_err(local); }
    match branch_tip(runner, repo, &tree.branch).map_err(local)? {
        None => worktree::create(runner, &planned(repo, tree)).map_err(local),
        // Somebody removed the folder, and the commits are still there.
        Some(_) => {
            git(runner, repo, &["worktree", "prune"]).map_err(local)?;
            git(runner, repo, &["worktree", "add", &tree.path, &tree.branch]).map(|_| ()).map_err(local)
        }
    }
}

/// Leaves the folder at the last commit of its branch. It is only called when no agent works in it, so whatever is there
/// was left by a join that was cut.
fn tidy(runner: &dyn Runner, repo: &Path, tree: &Tree) -> Result<(), Snag> {
    let path = folder(tree);
    let lock = git(runner, &path, &["rev-parse", "--path-format=absolute", "--git-path", "index.lock"]).map_err(local)?;
    let lock = PathBuf::from(lock.trim());
    if let Ok(found) = std::fs::metadata(&lock) {
        let age = found.modified().ok().and_then(|at| at.elapsed().ok()).unwrap_or_default();
        if age < LOCK_IS_OLD { return Err(Snag::Busy("Git todavía trabaja en la carpeta del encargo".into())); }
        std::fs::remove_file(&lock).map_err(|e| local(e.to_string()))?;
    }
    let changes = git_long(runner, &path, &["status", "--porcelain", "--untracked-files=normal"]).map_err(local)?;
    let joining = aether_worktrees::status::operation_in(&path).is_some();
    if changes.trim().is_empty() && !joining { return Ok(()); }
    if !changes.trim().is_empty() {
        git_long(runner, &path, &["add", "--all"]).map_err(local)?;
        let kept = git_with_identity(runner, &path, &["stash", "create", "AETHER: un encargo que se cortó"]).map_err(local)?;
        // Nothing to keep when the join had only come to what the branch already has.
        if let Some(sha) = kept.lines().map(str::trim).rfind(|line| worktree::is_commit_id(line)) {
            let name = tree.branch.replace('/', "-");
            git(runner, repo, &["update-ref", &format!("refs/aether/orders/{name}/{sha}"), sha]).map_err(local)?;
        }
    }
    git(runner, &path, &["reset", "--hard", "HEAD"]).map_err(local)?;
    git(runner, &path, &["clean", "-fdq"]).map(|_| ()).map_err(local)
}

/// Joins a commit into the order's own branch. What clashes leaves it as it was.
pub(super) fn merge(runner: &dyn Runner, tree: &Tree, tip: &Tip) -> Result<Merged, Snag> {
    let path = folder(tree);
    if is_ancestor(runner, &path, &tip.sha, "HEAD").map_err(local)? { return Ok(Merged::Yes); }
    let message = format!("Merge branch '{}'", tip.branch);
    let Err(why) = git_with_identity(runner, &path, &["merge", "--no-edit", "--no-verify", "-m", &message, &tip.sha]) else { return Ok(Merged::Yes) };
    let files = conflicted_files(runner, &path).map_err(local)?;
    let _ = git(runner, &path, &["merge", "--abort"]);
    if files.is_empty() { Err(local(why)) } else { Ok(Merged::Clash(files)) }
}

pub(super) fn head(runner: &dyn Runner, tree: &Tree) -> Result<String, Snag> {
    git(runner, &folder(tree), &["rev-parse", "--verify", "HEAD"]).map(|sha| sha.trim().to_owned()).map_err(local)
}

/// The last commit of a branch, if there is such a branch.
pub(super) fn tip(runner: &dyn Runner, repo: &Path, branch: &str) -> Result<Option<String>, Snag> { branch_tip(runner, repo, branch).map_err(local) }

pub(super) fn end_of(runner: &dyn Runner, repo: &Path, branch: &str) -> Result<String, Snag> {
    tip(runner, repo, branch)?.ok_or_else(|| Snag::Yours(format!("la rama «{branch}» ya no existe")))
}

/// How many commits the agents started from that the branch does not have. `starts`: the commits they started from that
/// are not the work of another agent of the same order.
pub(super) fn strays(runner: &dyn Runner, repo: &Path, branch: &str, starts: &[String]) -> Result<usize, Snag> {
    if starts.is_empty() { return Ok(0); }
    let without = format!("^{}", end_of(runner, repo, branch)?);
    let mut args = vec!["rev-list", "--count"];
    args.extend(starts.iter().map(String::as_str));
    args.push(&without);
    git(runner, repo, &args).map_err(local)?.trim().parse().map_err(|_| local("no pude contar los commits que faltan"))
}

/// Moves the target to what passed, or finds it moved.
pub(super) fn land(runner: &dyn Runner, repo: &Path, aim: &Aim) -> Result<Landed, Snag> {
    let tip = end_of(runner, repo, &aim.branch)?;
    if is_ancestor(runner, repo, &aim.to, &tip).map_err(local)? { return Ok(Landed::Yes); }
    // What passed may lack commits of that branch: they came while it was checked, or it was joined for another branch.
    if tip != aim.from || !is_ancestor(runner, repo, &tip, &aim.to).map_err(local)? { return Ok(Landed::Moved); }
    match advance_branch(runner, repo, &aim.branch, &aim.from, &aim.to).map_err(local)? {
        Advance::Done => Ok(Landed::Yes),
        Advance::Moved => Ok(Landed::Moved),
        // Something of the user in the folder of that branch: it is theirs to save, and this looks again by itself.
        Advance::Held(why) => Err(Snag::Yours(why)),
        Advance::Failed(why) => Err(local(why)),
    }
}
