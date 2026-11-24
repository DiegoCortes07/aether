//! Every worktree and local branch of a repository, classified against the base branch.
//! Read-only: nothing here writes to the repository, not even an index refresh.
use crate::{
    base::Base,
    git,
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
    /// The worktree is the repository's main one (it can never be removed).
    pub main_worktree: bool,
    pub state: State,
    /// Commits the base lacks.
    pub ahead: u64,
    /// Commits of the base this entry lacks.
    pub behind: u64,
    /// Uncommitted changes: what `git status` reports (untracked files one by one) plus the
    /// hidden ones. `None` without a worktree or when its directory is gone.
    pub uncommitted: Option<usize>,
    /// Tracked files hidden from `git status` by skip-worktree or assume-unchanged; they are
    /// counted in `uncommitted`.
    pub hidden: Vec<String>,
    pub operation: Option<Operation>,
    /// `Some(reason)` when the worktree is locked; the reason may be empty.
    pub locked: Option<String>,
    /// The worktree's directory is gone and `git worktree prune` would drop it.
    pub prunable: bool,
    /// Committer date of `head`, strict ISO 8601.
    pub committed_at: Option<String>,
    /// The same date as seconds since the Unix epoch, for ordering.
    pub committed_unix: Option<i64>,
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
    committed_unix: Option<i64>,
    /// `(ahead, behind)` against the base, when git reported them with the listing.
    counts: Option<(u64, u64)>,
}

/// Collects the status of the repository that contains `repo` against `base`.
///
/// Order: the base, then worktrees, then branches without a worktree; inside each group by
/// state (merged, ahead, diverged) and then by name.
pub fn collect(repo: &Path, base: &Base) -> Result<Vec<Entry>, String> {
    gather(repo, base, None)
}

/// The facts of one local branch, or `None` when there is no such branch. Costs a fraction of
/// [`collect`]: only that branch's worktree is inspected.
pub fn of_branch(repo: &Path, base: &Base, branch: &str) -> Result<Option<Entry>, String> {
    Ok(gather(repo, base, Some(branch))?.into_iter().find(|entry| entry.branch.as_deref() == Some(branch)))
}

fn gather(repo: &Path, base: &Base, only: Option<&str>) -> Result<Vec<Entry>, String> {
    let base_ref = format!("refs/heads/{}", base.branch);
    let tips = branch_tips(repo, &base_ref, only)?;
    // Counts by commit: several branches often share a tip (everything already merged).
    let mut counts: HashMap<String, (u64, u64)> = tips.values().filter_map(|tip| Some((tip.head.clone(), tip.counts?))).collect();
    let mut entries = Vec::new();
    let mut attached = Vec::new();

    for (index, worktree) in git::worktrees(repo)?.into_iter().enumerate() {
        if worktree.bare {
            continue;
        }
        let usable = worktree.prunable.is_none() && worktree.path.is_dir();
        let git_dir = if usable { git_dir_of(&worktree.path) } else { None };
        // Git detaches HEAD while it rebases; the branch still belongs to this worktree.
        let branch = worktree.branch.clone().or_else(|| git_dir.as_deref().and_then(rebasing_branch));
        if only.is_some() && branch.as_deref() != only {
            continue;
        }
        let (head, committed_at, committed_unix) = match branch.as_ref().and_then(|branch| tips.get(branch)) {
            Some(tip) => (Some(tip.head.clone()), Some(tip.committed_at.clone()), tip.committed_unix),
            None => {
                let (date, unix) = worktree.head.as_deref().and_then(|head| committer_date(repo, head)).unzip();
                (worktree.head.clone(), date, unix.flatten())
            }
        };
        attached.extend(branch.clone());
        let changes = if usable { local_changes(&worktree.path, true).ok() } else { None };
        entries.push(Entry {
            branch,
            head,
            main_worktree: index == 0,
            state: State::Merged,
            ahead: 0,
            behind: 0,
            uncommitted: changes.as_ref().map(LocalChanges::total),
            hidden: changes.map_or_else(Vec::new, |changes| changes.hidden),
            operation: git_dir.as_deref().and_then(operation_in_progress),
            locked: worktree.locked.clone(),
            prunable: !usable,
            committed_at,
            committed_unix,
            worktree: Some(worktree.path),
        });
    }
    for (branch, tip) in &tips {
        if !attached.contains(branch) {
            entries.push(Entry {
                branch: Some(branch.clone()),
                head: Some(tip.head.clone()),
                worktree: None,
                main_worktree: false,
                state: State::Merged,
                ahead: 0,
                behind: 0,
                uncommitted: None,
                hidden: Vec::new(),
                operation: None,
                locked: None,
                prunable: false,
                committed_at: Some(tip.committed_at.clone()),
                committed_unix: tip.committed_unix,
            });
        }
    }

    for entry in &mut entries {
        classify(repo, base, &base_ref, &mut counts, entry)?;
    }
    entries.sort_by(|left, right| {
        (left.group(), left.state).cmp(&(right.group(), right.state)).then_with(|| left.sort_name().cmp(&right.sort_name()))
    });
    Ok(entries)
}

/// Fills in the counts and the state of an entry whose commit is already known.
fn classify(repo: &Path, base: &Base, base_ref: &str, counts: &mut HashMap<String, (u64, u64)>, entry: &mut Entry) -> Result<(), String> {
    if let Some(head) = &entry.head {
        // Not counted with the listing (a detached HEAD, or an older git): count once per commit.
        (entry.ahead, entry.behind) = match counts.get(head) {
            Some(known) => *known,
            None => {
                let counted = ahead_behind(repo, base_ref, head)?;
                counts.insert(head.clone(), counted);
                counted
            }
        };
    }
    entry.state = if entry.branch.as_deref() == Some(base.branch.as_str()) {
        State::Base
    } else if entry.ahead == 0 {
        State::Merged
    } else if entry.behind == 0 {
        State::Ahead
    } else {
        State::Diverged
    };
    Ok(())
}

/// Tip commit, committer date and (when git can count them in the same call) the ahead/behind
/// counts of every local branch, or of just `only`, by short name.
fn branch_tips(repo: &Path, base_ref: &str, only: Option<&str>) -> Result<BTreeMap<String, Tip>, String> {
    const FIELDS: &str = "--format=%(refname)%09%(objectname)%09%(committerdate:iso-strict)%09%(committerdate:unix)";
    let pattern = only.map_or_else(|| "refs/heads".to_owned(), |branch| format!("refs/heads/{branch}"));
    // One call for every branch instead of one `rev-list` each. The atom needs git 2.41; an
    // older git rejects it and the counts are then computed branch by branch.
    let counted = git::run(repo, ["for-each-ref", &format!("{FIELDS}%09%(ahead-behind:{base_ref})"), &pattern])?;
    let listing = if counted.success() { counted.stdout } else { git::stdout_of(repo, &["for-each-ref", FIELDS, &pattern])? };
    let mut tips = BTreeMap::new();
    for line in listing.lines() {
        // Ref names cannot contain a tab, so the fields are unambiguous.
        let mut fields = line.trim_end_matches('\r').split('\t');
        if let (Some(name), Some(head), Some(date), Some(unix)) = (fields.next(), fields.next(), fields.next(), fields.next()) {
            let name = name.strip_prefix("refs/heads/").unwrap_or(name);
            // A pattern also matches the refs below it (`a` matches `a/b`): keep the exact one.
            if only.is_some_and(|only| only != name) {
                continue;
            }
            let mut numbers = fields.next().unwrap_or("").split_whitespace().map(str::parse::<u64>);
            let counts = match (numbers.next(), numbers.next()) {
                (Some(Ok(ahead)), Some(Ok(behind))) => Some((ahead, behind)),
                _ => None,
            };
            tips.insert(name.to_owned(), Tip { head: head.to_owned(), committed_at: date.to_owned(), committed_unix: unix.parse().ok(), counts });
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

/// Committer date of a commit: strict ISO 8601 and seconds since the epoch.
fn committer_date(repo: &Path, commit: &str) -> Option<(String, Option<i64>)> {
    let dates = git::stdout_of(repo, &["log", "-1", "--format=%cI%x09%ct", commit]).ok()?;
    let (iso, unix) = dates.split_once('\t')?;
    (!iso.is_empty()).then(|| (iso.to_owned(), unix.trim().parse().ok()))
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

/// What a checkout holds that is not in a commit.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LocalChanges {
    /// Entries `git status` reports: staged, modified, deleted, unmerged and untracked files.
    pub visible: usize,
    /// Tracked files whose index entry tells git not to look at them (see [`hidden_changes`]).
    pub hidden: Vec<String>,
}

impl LocalChanges {
    pub fn total(&self) -> usize {
        self.visible + self.hidden.len()
    }
}

/// Counts the uncommitted changes of the checkout at `worktree`.
///
/// The answer never depends on the user's git configuration: untracked files are always asked
/// for one by one (`status.showUntrackedFiles=no` would hide them) and submodules are never
/// skipped. With `untracked` false only tracked files count, which is the question asked about
/// the base worktree.
pub fn local_changes(worktree: &Path, untracked: bool) -> Result<LocalChanges, String> {
    let mode = if untracked { "--untracked-files=all" } else { "--untracked-files=no" };
    Ok(LocalChanges { visible: status_entries(worktree, &[mode])?.len(), hidden: hidden_changes(worktree)? })
}

/// The records of `git status --porcelain -z <extra>` as `(XY, path)`, with nothing quoted.
pub fn status_entries(worktree: &Path, extra: &[&str]) -> Result<Vec<(String, String)>, String> {
    let mut args = vec!["status", "--porcelain", "-z", "--ignore-submodules=none"];
    args.extend(extra);
    let listing = git::stdout_of(worktree, &args)?;
    let mut entries = Vec::new();
    let mut records = listing.split('\0').filter(|record| !record.is_empty());
    while let Some(record) = records.next() {
        let Some((code, path)) = record.split_at_checked(2) else { continue };
        // A rename or a copy is followed by one more record: the path it came from.
        if code.contains(['R', 'C']) {
            records.next();
        }
        entries.push((code.to_owned(), path.strip_prefix(' ').unwrap_or(path).to_owned()));
    }
    Ok(entries)
}

/// Tracked files that `git status` is told not to look at: index entries flagged
/// assume-unchanged, and entries flagged skip-worktree whose file is present. Edits to them
/// are invisible to git, so they count as changes that removing the worktree would lose.
/// A skip-worktree entry with no file is what a sparse checkout looks like: nothing to lose.
pub fn hidden_changes(worktree: &Path) -> Result<Vec<String>, String> {
    let listing = git::stdout_of(worktree, &["ls-files", "-v", "-z"])?;
    let mut hidden = Vec::new();
    for record in listing.split('\0') {
        let Some((tag, path)) = record.split_once(' ') else { continue };
        let assume_unchanged = tag.chars().all(|letter| letter.is_ascii_lowercase());
        let skip_worktree = tag.eq_ignore_ascii_case("s");
        if assume_unchanged || (skip_worktree && fs::symlink_metadata(worktree.join(path)).is_ok()) {
            hidden.push(path.to_owned());
        }
    }
    Ok(hidden)
}

/// The git operation left unfinished in the checkout at `worktree`, if any.
pub fn operation_in(worktree: &Path) -> Option<Operation> {
    git_dir_of(worktree).as_deref().and_then(operation_in_progress)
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
