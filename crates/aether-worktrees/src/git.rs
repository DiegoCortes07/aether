//! Shell-free access to the `git` executable, plus the two lookups every command starts with:
//! the top level of a checkout and the list of worktrees.
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// Variables that would point git at a repository other than the one in the working directory.
/// Hooks and wrappers export them; this tool always addresses a repository by directory.
const REPOSITORY_OVERRIDES: [&str; 5] = ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_PREFIX"];

/// What one git invocation produced. `code` is `None` when a signal ended the process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitOutput {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl GitOutput {
    pub fn success(&self) -> bool {
        self.code == Some(0)
    }
}

/// A `git` command in `cwd` that cannot prompt, open an editor or be redirected to another
/// repository by the caller's environment. Optional locks are off so read commands such as
/// `git status` never rewrite the index.
pub fn command(cwd: &Path) -> Command {
    let mut command = Command::new("git");
    command.current_dir(cwd).stdin(Stdio::null());
    for name in REPOSITORY_OVERRIDES {
        command.env_remove(name);
    }
    command.env("GIT_TERMINAL_PROMPT", "0").env("GIT_EDITOR", "true").env("GIT_MERGE_AUTOEDIT", "no").env("GIT_OPTIONAL_LOCKS", "0");
    command
}

/// Runs `git <args>` in `cwd`. A non-zero exit is a normal result; `Err` means git could not
/// be started at all.
pub fn run<I, S>(cwd: &Path, args: I) -> Result<GitOutput, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let output = command(cwd).args(args).output().map_err(|error| format!("no se pudo ejecutar git: {error}"))?;
    Ok(GitOutput {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

/// Runs `git <args>` and returns its stdout without the trailing line break; a non-zero exit
/// becomes an error carrying git's own message.
pub fn stdout_of(cwd: &Path, args: &[&str]) -> Result<String, String> {
    let output = run(cwd, args)?;
    if output.success() {
        return Ok(output.stdout.trim_end_matches(['\r', '\n']).to_owned());
    }
    let detail = output.stderr.trim();
    Err(format!("git {} falló: {}", args.join(" "), if detail.is_empty() { "sin mensaje" } else { detail }))
}

/// The top level of the checkout that contains `dir` (`dir` may be any directory inside it).
pub fn toplevel(dir: &Path) -> Result<PathBuf, String> {
    if !dir.is_dir() {
        return Err(format!("no existe el directorio {}", dir.display()));
    }
    let output = run(dir, ["rev-parse", "--show-toplevel"])?;
    let top = output.stdout.trim_end_matches(['\r', '\n']);
    if !output.success() || top.is_empty() {
        return Err(format!("{} no está dentro de un checkout de un repositorio git", dir.display()));
    }
    Ok(PathBuf::from(top))
}

/// True when `refs/heads/<branch>` exists.
pub fn branch_exists(repo: &Path, branch: &str) -> Result<bool, String> {
    Ok(run(repo, ["show-ref", "--verify", "--quiet", &format!("refs/heads/{branch}")])?.success())
}

/// One record of `git worktree list --porcelain`. The first record is the main worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    pub path: PathBuf,
    /// Commit checked out, absent for a bare entry or an unborn branch.
    pub head: Option<String>,
    /// Short branch name, absent when HEAD is detached or the entry is bare.
    pub branch: Option<String>,
    pub bare: bool,
    /// `Some(reason)` when locked; the reason may be empty.
    pub locked: Option<String>,
    /// `Some(reason)` when git would prune it (its directory is gone).
    pub prunable: Option<String>,
}

/// Every worktree of the repository that contains `repo`, the main one first.
pub fn worktrees(repo: &Path) -> Result<Vec<Worktree>, String> {
    // `-z` (git 2.36+) keeps paths with line breaks intact; older gits get the line format.
    let output = run(repo, ["worktree", "list", "--porcelain", "-z"])?;
    if output.success() {
        return Ok(parse_worktrees(&output.stdout, '\0'));
    }
    Ok(parse_worktrees(&stdout_of(repo, &["worktree", "list", "--porcelain"])?, '\n'))
}

fn parse_worktrees(text: &str, separator: char) -> Vec<Worktree> {
    let mut worktrees = Vec::new();
    let mut current: Option<Worktree> = None;
    for line in text.split(separator) {
        let line = if separator == '\n' { line.trim_end_matches('\r') } else { line };
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        if key == "worktree" {
            worktrees.extend(current.take());
            current = Some(Worktree { path: PathBuf::from(value), head: None, branch: None, bare: false, locked: None, prunable: None });
            continue;
        }
        let Some(worktree) = current.as_mut() else { continue };
        match key {
            // An unborn branch reports the all-zero object name.
            "HEAD" if value.bytes().any(|byte| byte != b'0') => worktree.head = Some(value.to_owned()),
            "branch" => worktree.branch = Some(value.strip_prefix("refs/heads/").unwrap_or(value).to_owned()),
            "bare" => worktree.bare = true,
            "locked" => worktree.locked = Some(value.to_owned()),
            "prunable" => worktree.prunable = Some(value.to_owned()),
            _ => {}
        }
    }
    worktrees.extend(current);
    worktrees
}
