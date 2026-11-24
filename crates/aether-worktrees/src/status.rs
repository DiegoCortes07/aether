//! Every worktree and local branch of a repository, classified against the base branch.
//! Read-only: nothing here writes to the repository, not even an index refresh.
use crate::{
    base::Base,
    git::{self, Worktree},
};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
};

/// Where a branch stands against the base. Declaration order is display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    /// The base branch itself.
    Base,
    /// No commits the base lacks.
    Merged,
    /// Commits the base lacks, and the base has not moved since.
    Ahead,
    /// Commits the base lacks, and the base has commits it lacks.
    Diverged,
}

impl State {
    /// Stable token for JSON output.
    pub fn token(self) -> &'static str {
        match self {
            State::Base => "base",
            State::Merged => "merged",
            State::Ahead => "ahead",
            State::Diverged => "diverged",
        }
    }

    /// Spanish word for the status table.
    pub fn label(self) -> &'static str {
        match self {
            State::Base => "base",
            State::Merged => "mergeada",
            State::Ahead => "adelantada",
            State::Diverged => "desfasada",
        }
    }
}

/// A git operation left unfinished in a worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Merge,
    CherryPick,
    Revert,
    Rebase,
}

impl Operation {
    pub fn token(self) -> &'static str {
        match self {
            Operation::Merge => "merge",
            Operation::CherryPick => "cherry-pick",
            Operation::Revert => "revert",
            Operation::Rebase => "rebase",
        }
    }
}

/// One row of the status: a worktree (with or without a branch) or a branch without a worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Short branch name; `None` when the worktree's HEAD is detached.
    pub branch: Option<String>,
    /// Commit the counts refer to: the branch tip, or the detached HEAD.
    pub head: Option<String>,
    /// Checkout directory; `None` for a branch that is not checked out anywhere.
    pub worktree: Option<PathBuf>,
    pub state: State,
    /// Commits the base lacks.
    pub ahead: u64,
    /// Commits of the base this entry lacks.
    pub behind: u64,
    /// Lines of `git status --porcelain`; `None` without a worktree or when its directory is gone.
    pub uncommitted: Option<usize>,
    pub operation: Option<Operation>,
    /// `Some(reason)` when the worktree is locked; the reason may be empty.
    pub locked: Option<String>,
    /// The worktree's directory is gone and `git worktree prune` would drop it.
    pub prunable: bool,
    /// Committer date of `head`, strict ISO 8601.
    pub committed_at: Option<String>,
}

impl Entry {
    /// "Con cambios sin commitear": independent of the state.
    pub fn dirty(&self) -> bool {
        self.uncommitted.is_some_and(|count| count > 0)
    }

    fn sort_name(&self) -> String {
        match (&self.branch, &self.worktree) {
            (Some(branch), _) => branch.clone(),
            (None, Some(path)) => path.to_string_lossy().into_owned(),
            (None, None) => String::new(),
        }
    }

    fn group(&self) -> u8 {
        match (self.state, &self.worktree) {
            (State::Base, _) => 0,
            (_, Some(_)) => 1,
            (_, None) => 2,
        }
    }
}

struct Tip {
    head: String,
    committed_at: String,
    /// `(ahead, behind)` against the base, when git reported them with the listing.
    counts: Option<(u64, u64)>,
}

/// Collects the status of the repository that contains `repo` against `base`.
///
/// Order: the base, then worktrees, then branches without a worktree; inside each group by
/// state (merged, ahead, diverged) and then by name.
pub fn collect(repo: &Path, base: &Base) -> Result<Vec<Entry>, String> {
    let base_ref = format!("refs/heads/{}", base.branch);
    let tips = branch_tips(repo, &base_ref)?;
    // Counts by commit: several branches often share a tip (everything already merged).
    let mut counts: HashMap<String, (u64, u64)> = tips.values().filter_map(|tip| Some((tip.head.clone(), tip.counts?))).collect();
    let mut entries = Vec::new();
    let mut attached = Vec::new();

    for worktree in git::worktrees(repo)?.into_iter().filter(|worktree| !worktree.bare) {
        let usable = worktree.prunable.is_none() && worktree.path.is_dir();
        let git_dir = if usable { git_dir_of(&worktree.path) } else { None };
        let operation = git_dir.as_deref().and_then(operation_in_progress);
        // Git detaches HEAD while it rebases; the branch still belongs to this worktree.
        let branch = worktree.branch.clone().or_else(|| git_dir.as_deref().and_then(rebasing_branch));
        let uncommitted = if usable { uncommitted_changes(&worktree.path) } else { None };
        let (head, committed_at) = match branch.as_ref().and_then(|branch| tips.get(branch)) {
            Some(tip) => (Some(tip.head.clone()), Some(tip.committed_at.clone())),
            None => (worktree.head.clone(), worktree.head.as_deref().and_then(|head| committer_date(repo, head))),
        };
        attached.extend(branch.clone());
        entries.push(entry(repo, base, &base_ref, &mut counts, branch, head, committed_at, Some(&worktree), uncommitted, operation)?);
    }
    for (branch, tip) in &tips {
        if !attached.contains(branch) {
            let (head, date) = (Some(tip.head.clone()), Some(tip.committed_at.clone()));
            entries.push(entry(repo, base, &base_ref, &mut counts, Some(branch.clone()), head, date, None, None, None)?);
        }
    }

    entries.sort_by(|left, right| {
        (left.group(), left.state).cmp(&(right.group(), right.state)).then_with(|| left.sort_name().cmp(&right.sort_name()))
    });
    Ok(entries)
}

#[allow(clippy::too_many_arguments)]
fn entry(
    repo: &Path,
    base: &Base,
    base_ref: &str,
    counts: &mut HashMap<String, (u64, u64)>,
    branch: Option<String>,
    head: Option<String>,
    committed_at: Option<String>,
    worktree: Option<&Worktree>,
    uncommitted: Option<usize>,
    operation: Option<Operation>,
) -> Result<Entry, String> {
    let (ahead, behind) = match &head {
        // Not counted with the listing (a detached HEAD, or an older git): count once per commit.
        Some(head) => match counts.get(head) {
            Some(known) => *known,
            None => {
                let counted = ahead_behind(repo, base_ref, head)?;
                counts.insert(head.clone(), counted);
                counted
            }
        },
        None => (0, 0),
    };
    let state = if branch.as_deref() == Some(base.branch.as_str()) {
        State::Base
    } else if ahead == 0 {
        State::Merged
    } else if behind == 0 {
        State::Ahead
    } else {
        State::Diverged
    };
    Ok(Entry {
        branch,
        head,
        worktree: worktree.map(|worktree| worktree.path.clone()),
        state,
        ahead,
        behind,
        uncommitted,
        operation,
        locked: worktree.and_then(|worktree| worktree.locked.clone()),
        prunable: worktree.is_some_and(|worktree| worktree.prunable.is_some() || !worktree.path.is_dir()),
        committed_at,
    })
}

/// Tip commit, committer date and (when git can count them in the same call) the ahead/behind
/// counts of every local branch, by short name.
fn branch_tips(repo: &Path, base_ref: &str) -> Result<BTreeMap<String, Tip>, String> {
    const FIELDS: &str = "--format=%(refname)%09%(objectname)%09%(committerdate:iso-strict)";
    // One call for every branch instead of one `rev-list` each. The atom needs git 2.41; an
    // older git rejects it and the counts are then computed branch by branch.
    let counted = git::run(repo, ["for-each-ref", &format!("{FIELDS}%09%(ahead-behind:{base_ref})"), "refs/heads"])?;
    let listing = if counted.success() { counted.stdout } else { git::stdout_of(repo, &["for-each-ref", FIELDS, "refs/heads"])? };
    let mut tips = BTreeMap::new();
    for line in listing.lines() {
        // Ref names cannot contain a tab, so the fields are unambiguous.
        let mut fields = line.trim_end_matches('\r').split('\t');
        if let (Some(name), Some(head), Some(date)) = (fields.next(), fields.next(), fields.next()) {
            let name = name.strip_prefix("refs/heads/").unwrap_or(name);
            let mut numbers = fields.next().unwrap_or("").split_whitespace().map(str::parse::<u64>);
            let counts = match (numbers.next(), numbers.next()) {
                (Some(Ok(ahead)), Some(Ok(behind))) => Some((ahead, behind)),
                _ => None,
            };
            tips.insert(name.to_owned(), Tip { head: head.to_owned(), committed_at: date.to_owned(), counts });
        }
    }
    Ok(tips)
}

/// The git directory of a checkout, read from disk: `.git` itself in the main worktree, or
/// the directory its `.git` file points to in a linked one.
fn git_dir_of(worktree: &Path) -> Option<PathBuf> {
    let dot_git = worktree.join(".git");
    if dot_git.is_dir() {
        return Some(dot_git);
    }
    let pointer = fs::read_to_string(&dot_git).ok()?;
    let target = Path::new(pointer.lines().next()?.strip_prefix("gitdir:")?.trim());
    let git_dir = if target.is_absolute() { target.to_path_buf() } else { worktree.join(target) };
    git_dir.is_dir().then_some(git_dir)
}

fn committer_date(repo: &Path, commit: &str) -> Option<String> {
    git::stdout_of(repo, &["log", "-1", "--format=%cI", commit]).ok().filter(|date| !date.is_empty())
}

/// `(ahead, behind)` of `commit` against the base: commits only it has, commits only the base has.
fn ahead_behind(repo: &Path, base_ref: &str, commit: &str) -> Result<(u64, u64), String> {
    let range = format!("{base_ref}...{commit}");
    let output = git::stdout_of(repo, &["rev-list", "--left-right", "--count", &range])?;
    let mut numbers = output.split_whitespace().map(str::parse::<u64>);
    match (numbers.next(), numbers.next()) {
        (Some(Ok(behind)), Some(Ok(ahead))) => Ok((ahead, behind)),
        _ => Err(format!("git rev-list devolvió un recuento inesperado para {range}: {output}")),
    }
}

fn uncommitted_changes(worktree: &Path) -> Option<usize> {
    let output = git::run(worktree, ["status", "--porcelain"]).ok()?;
    output.success().then(|| output.stdout.lines().filter(|line| !line.trim().is_empty()).count())
}

fn operation_in_progress(git_dir: &Path) -> Option<Operation> {
    if git_dir.join("rebase-merge").is_dir() || git_dir.join("rebase-apply").is_dir() {
        Some(Operation::Rebase)
    } else if git_dir.join("MERGE_HEAD").exists() {
        Some(Operation::Merge)
    } else if git_dir.join("CHERRY_PICK_HEAD").exists() {
        Some(Operation::CherryPick)
    } else if git_dir.join("REVERT_HEAD").exists() {
        Some(Operation::Revert)
    } else {
        None
    }
}

/// The branch a stopped rebase is rewriting, read from the rebase state git keeps.
fn rebasing_branch(git_dir: &Path) -> Option<String> {
    ["rebase-merge", "rebase-apply"].iter().find_map(|state| {
        let name = fs::read_to_string(git_dir.join(state).join("head-name")).ok()?;
        name.trim().strip_prefix("refs/heads/").map(str::to_owned)
    })
}
