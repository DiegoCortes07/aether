//! «Cambios»: the files agents modified, by agent and by project (docs/aether-changes.md).
//!
//! Two sources are crossed and neither is trusted to say what it cannot. Git says WHAT differs in a folder; the events
//! say WHICH session's edit tool named a file. A file git reports and no tool named is attributed to a session only in a
//! linked worktree where a single root session worked (`Evidence::Worktree`); anywhere else it stays without an agent:
//! git alone never proves who wrote a file.
//!
//! `touches` and `build` are pure; `scan` reads git and blocks, so the terminal calls it off its own thread.
use super::edit::paths;
use super::projects;
use super::workspace::{self, Runner};
use crate::assistant::{self, classify_file_tool, session_rows, split_detail_path, SessionRow};
use crate::file_diff::{self, DiffLine, FileDiff, Hunk};
use crate::model::{AgentEvent, Kind, Status};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub(crate) mod file;
#[cfg(test)]
pub(crate) mod tests;

/// Files listed per folder, besides the ones an agent was seen editing: those are always listed. The rest are counted in
/// its note.
const MAX_FILES: usize = 400;
/// Files of a folder kept from one reading to the next.
const MAX_READ: usize = 5_000;
/// Bytes of paths given to one command: Windows takes 32 KiB of command line.
const MAX_ARGS: usize = 20 * 1024;
/// What Codex answers to a patch it applied. Its events carry no status, and every failure says something else.
const PATCHED: &str = "Success. Updated the following files";
/// Folders read in one scan, the most recently active first, and how many at the same time.
pub(crate) const MAX_TREES: usize = 24;
const AT_ONCE: usize = 6;
/// An untracked file larger than this gets no line count.
const COUNTED_BYTES: u64 = 256 * 1024;

/// The author of what the chat itself changed. No session has this name.
const AETHER: &str = "AETHER";

/// How a file is tied to a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Evidence {
    /// An edit tool of the session named it.
    Observed,
    /// Nobody named it; it changed in a linked worktree where only that session worked.
    Worktree,
}

/// A root session that modified something (its sub-agents count as it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Author {
    pub(crate) session: String,
    pub(crate) agent: String,
    pub(crate) source: Option<String>,
    pub(crate) project: Option<String>,
    pub(crate) last_ts: u64,
    /// It (or a sub-agent of it) is working now.
    pub(crate) live: bool,
}

/// One session's tie to one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Who {
    /// Index in `Snapshot::authors`.
    pub(crate) author: usize,
    pub(crate) evidence: Evidence,
    /// An edit tool is open on the file right now.
    pub(crate) editing: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    Modified,
    Added,
    Deleted,
    Untracked,
    /// An agent edited it and git sees no difference now (reverted, merged, ignored), or the folder has no git.
    Clean,
    /// An agent edited it and the list of its folder is not complete: whether it differs is for its own diff to say.
    Unknown,
}

/// A file git reports as different from the folder's base.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Changed {
    pub(crate) rel: String,
    pub(crate) state: State,
    pub(crate) added: Option<u32>,
    pub(crate) removed: Option<u32>,
}

/// One folder agents worked in: a checkout, a linked worktree or a folder without git.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tree {
    pub(crate) root: PathBuf,
    /// The folder as a session named it, when that is another spelling of `root` (a link, a short name).
    pub(crate) seen_as: Option<String>,
    /// The repository this worktree belongs to; `root` itself otherwise.
    pub(crate) project: PathBuf,
    pub(crate) linked: bool,
    pub(crate) git: bool,
    pub(crate) branch: Option<String>,
    /// The commit the files are compared with (`HEAD` when `None`) and the branch it comes from.
    pub(crate) base: Option<String>,
    pub(crate) base_name: Option<String>,
    pub(crate) files: Vec<Changed>,
    /// `files` is not everything that differs, and how many are known to be missing.
    pub(crate) partial: bool,
    pub(crate) more: usize,
    /// What could not be read, or what was left out.
    pub(crate) note: Option<String>,
}

/// A file of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    /// Index in `Snapshot::trees`; `None` for a file outside every folder read.
    pub(crate) tree: Option<usize>,
    /// Relative to the tree's root with `/`, or the whole path without one.
    pub(crate) rel: String,
    pub(crate) state: State,
    pub(crate) added: Option<u32>,
    pub(crate) removed: Option<u32>,
    pub(crate) who: Vec<Who>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub(crate) trees: Vec<Tree>,
    pub(crate) authors: Vec<Author>,
    pub(crate) rows: Vec<Row>,
}

/// Files under one heading, as indices in `Snapshot::rows`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Group {
    pub(crate) head: Head,
    pub(crate) rows: Vec<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Head {
    /// Index in `Snapshot::authors`.
    Author(usize),
    /// Changed files no agent can be tied to.
    Nobody,
    /// One folder of a project (index in `Snapshot::trees`), `first` when it opens the project.
    Tree { tree: usize, first: bool },
    /// Files outside every folder read.
    Outside,
}

/// The edits of one file by one root session, as the events show them.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Touch {
    session: String,
    /// Absolute, as `tidy` spells it.
    path: String,
    open: bool,
}

/// `path` with `/` and without `.` and `..`, its case kept.
fn tidy(path: &str) -> String {
    let path = path.strip_prefix(r"\\?\").unwrap_or(path).replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "." | "" => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    format!("{}{}", if path.starts_with('/') { "/" } else { "" }, parts.join("/"))
}

/// `path` as one comparable spelling: tidy, and lowercase on Windows.
fn key(path: &str) -> String {
    let path = tidy(path);
    if cfg!(windows) { path.to_lowercase() } else { path }
}

fn key_of(path: &Path) -> String {
    key(&path.to_string_lossy())
}

fn absolute(path: &str) -> bool {
    path.starts_with(['/', '\\']) || path.as_bytes().get(1) == Some(&b':')
}

/// Whether `path` is inside `root` (not `root` itself), both as `key` spells them.
fn below(path: &str, root: &str) -> bool {
    path.strip_prefix(root).and_then(|rest| rest.strip_prefix('/')).is_some_and(|rest| !rest.is_empty())
}

pub(in crate::aether) fn working(row: &SessionRow, now: u64) -> bool {
    in_turn(row) && now.saturating_sub(row.last_ts) <= assistant::LIVE_WINDOW_MS
}

/// Whether the last turn of `row` was not seen to end, however long ago it was last heard of.
pub(in crate::aether) fn in_turn(row: &SessionRow) -> bool {
    !row.ended && matches!(row.state, "working" | "running-tool" | "waiting-permission")
}

/// The root session of every session, and which families have a session at work.
struct Families<'a> {
    rows: HashMap<&'a str, &'a SessionRow>,
    working: HashSet<&'a str>,
    live: HashSet<&'a str>,
}

impl<'a> Families<'a> {
    fn of(sessions: &'a [SessionRow], now: u64) -> Self {
        let rows = sessions.iter().map(|r| (r.id.as_str(), r)).collect();
        let working = sessions.iter().filter(|r| working(r, now)).map(|r| r.id.as_str()).collect();
        let mut families = Self { rows, working, live: HashSet::new() };
        families.live = families.working.iter().map(|id| families.root(id)).collect();
        families
    }

    fn root(&self, id: &'a str) -> &'a str {
        let mut at = id;
        // A bound, not a depth anyone reaches: a cycle of parents must end.
        for _ in 0..16 {
            match self.rows.get(at).and_then(|r| r.parent.as_deref()).and_then(|parent| self.rows.get(parent)) {
                Some(parent) => at = &parent.id,
                None => break,
            }
        }
        at
    }
}

/// Whether the end of a tool call says that it did what it was asked.
fn succeeded(end: &AgentEvent) -> bool {
    match end.status {
        Some(status) => status == Status::Ok,
        None => end.text.as_deref().is_some_and(|text| text.contains(PATCHED)),
    }
}

/// Every edit the events show, each (root session, file) once. Only a call that ended well counts, and one that has not
/// ended in a session at work (`open`): one that failed, was denied or was left behind edited nothing.
fn touches(events: &[AgentEvent], families: &Families) -> Vec<Touch> {
    let mut ended: HashMap<(&str, &str), bool> = HashMap::new();
    // Where each session's last turn ended: a call it left without an end is not running any more.
    let mut turn_end: HashMap<&str, usize> = HashMap::new();
    for (i, e) in events.iter().enumerate() {
        let id = e.session_id.as_str();
        match (e.kind, e.call_id.as_deref()) {
            (Kind::ToolEnd, Some(call)) => {
                ended.insert((id, call), succeeded(e));
            }
            (Kind::TurnEnd | Kind::SessionEnd, _) if e.actor_id.is_none() => {
                turn_end.insert(id, i);
            }
            _ => {}
        }
    }
    let mut found: Vec<Touch> = Vec::new();
    let mut at: HashMap<(&str, String), usize> = HashMap::new();
    for (i, e) in events.iter().enumerate() {
        let edits = matches!(e.kind, Kind::ToolStart | Kind::ToolEnd) && e.tool.as_deref().is_some_and(|tool| classify_file_tool(tool) == Some("modified"));
        let id = e.session_id.as_str();
        let end = e.call_id.as_deref().and_then(|call| ended.get(&(id, call)));
        let open = e.kind == Kind::ToolStart && e.call_id.is_some() && end.is_none() && families.working.contains(id) && turn_end.get(id).is_none_or(|end| *end < i);
        let done = if e.kind == Kind::ToolEnd { succeeded(e) } else { end == Some(&true) };
        if !edits || !(done || open) {
            continue;
        }
        // A detail the adapter cut short names no file.
        let Some((path, _)) = e.detail.as_deref().filter(|detail| !detail.contains('…')).and_then(split_detail_path) else { continue };
        let folder = e.project.as_deref().filter(|p| !p.trim().is_empty()).or_else(|| families.rows.get(id).and_then(|r| r.project.as_deref()));
        let path = match (absolute(path), folder) {
            (true, _) => tidy(path),
            (false, Some(folder)) => tidy(&format!("{folder}/{path}")),
            (false, None) => continue,
        };
        let root = families.root(id);
        match at.get(&(root, key(&path))) {
            Some(touch) => found[*touch].open |= open,
            None => {
                at.insert((root, key(&path)), found.len());
                found.push(Touch { session: root.to_owned(), path, open });
            }
        }
    }
    found
}

/// The folders to read, the most recently active first, each once: where the sessions work, then the missions' worktrees.
pub(crate) fn folders(events: &[AgentEvent], worktrees: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    events
        .iter()
        .rev()
        .filter_map(|e| e.project.as_deref())
        .chain(worktrees.iter().map(String::as_str))
        .filter(|folder| absolute(folder) && seen.insert(key(folder)))
        .map(str::to_owned)
        .collect()
}

/// Reading must never take the index lock from an agent that is committing. `git diff` takes it all the same: here only
/// commands that never write the index are used.
const NO_LOCKS: &str = "--no-optional-locks";

fn git(runner: &dyn Runner, dir: &Path, args: &[&str]) -> Result<(i32, String), String> {
    file_diff::git(runner, dir, &[&[NO_LOCKS], args].concat())
}

/// `git` for the list of a whole folder.
fn git_long(runner: &dyn Runner, dir: &Path, args: &[&str]) -> Result<(i32, String), String> {
    runner.run_long("git", &file_diff::git_args(&[&[NO_LOCKS], args].concat()), dir)
}

/// The one line git answers, `None` when it failed or said nothing.
fn line(runner: &dyn Runner, dir: &Path, args: &[&str]) -> Option<String> {
    match git(runner, dir, args) {
        Ok((0, out)) => Some(out.trim().to_owned()).filter(|out| !out.is_empty()),
        _ => None,
    }
}

/// Reads every folder that may be looked at (`file::readable`), a few at a time; two folders of one checkout are one
/// tree. Blocking.
pub(crate) fn scan(runner: &dyn Runner, folders: &[String], access: &file::Access) -> Vec<Tree> {
    let mut trees: Vec<Tree> = Vec::new();
    for some in folders.iter().take(MAX_TREES).collect::<Vec<_>>().chunks(AT_ONCE) {
        let read: Vec<Option<Tree>> = std::thread::scope(|scope| {
            let running: Vec<_> = some.iter().map(|folder| scope.spawn(move || tree(runner, folder, access))).collect();
            running.into_iter().map(|thread| thread.join().ok().flatten()).collect()
        });
        for tree in read.into_iter().flatten() {
            if !trees.iter().any(|t| key_of(&t.root) == key_of(&tree.root)) {
                trees.push(tree);
            }
        }
    }
    trees
}

/// What differs in the checkout `folder` is in: against `HEAD`, or in a linked worktree against where it left the branch
/// its repository is on, so what an agent already committed there still shows.
fn tree(runner: &dyn Runner, folder: &str, access: &file::Access) -> Option<Tree> {
    let dir = file::readable(Path::new(folder), access).ok()?;
    // A folder inside a larger checkout may be one the user can look at when the checkout is not: then it has no git here.
    let top = line(runner, &dir, &["rev-parse", "--show-toplevel"]).and_then(|top| file::readable(Path::new(&top), access).ok());
    let Some(root) = top else {
        let seen_as = (key(folder) != key_of(&dir)).then(|| key(folder));
        return Some(Tree { project: dir.clone(), root: dir, seen_as, linked: false, git: false, branch: None, base: None, base_name: None, files: Vec::new(), partial: false, more: 0, note: None });
    };
    // A repository may name a checkout that is not around the folder (`core.worktree`): then there is no other spelling.
    let seen_as = key_of(&dir).strip_prefix(&key_of(&root)).and_then(|inside| key(folder).strip_suffix(inside).map(str::to_owned)).filter(|seen| *seen != key_of(&root));
    let branch = line(runner, &root, &["symbolic-ref", "--short", "-q", "HEAD"]);
    let source = workspace::worktree_project(&root).map(|w| w.parent);
    let from = source.as_deref().and_then(|source| {
        let head = line(runner, source, &["rev-parse", "--verify", "-q", "HEAD"])?;
        let base = line(runner, &root, &["merge-base", "HEAD", &head])?;
        Some((base, line(runner, source, &["symbolic-ref", "--short", "-q", "HEAD"])))
    });
    let (base, base_name) = from.map_or((None, None), |(base, name)| (Some(base), name));
    let List { files, partial, more, note } = changed(runner, &root, base.as_deref());
    Some(Tree { linked: source.is_some(), project: source.unwrap_or_else(|| root.clone()), root, seen_as, git: true, branch, base, base_name, files, partial, more, note })
}

/// The settings that leave every content filter of the repository (`filter.<name>.clean`) without a command, and whether
/// it has any. Comparing a file with git runs them: code the repository, and so an agent working in it, chooses.
fn no_filters(runner: &dyn Runner, root: &Path) -> Result<Vec<String>, ()> {
    let names = match git_long(runner, root, &["config", "--name-only", "-z", "--get-regexp", r"^filter\."]) {
        Ok((0, out)) => out,
        // Nothing matched.
        Ok((1, _)) => return Ok(Vec::new()),
        _ => return Err(()),
    };
    let mut drivers: Vec<&str> = names.split('\0').filter_map(|name| name.rsplit_once('.')).map(|(driver, _)| driver).filter(|driver| *driver != "filter").collect();
    drivers.sort_unstable();
    drivers.dedup();
    // `-c` would cut such a name in two and leave the filter as it is.
    if drivers.iter().any(|driver| driver.contains('=')) {
        return Err(());
    }
    Ok(drivers.iter().flat_map(|driver| ["clean=", "smudge=", "process=", "required=false"].map(|off| format!("{driver}.{off}"))).collect())
}

/// What `changed` found.
#[derive(Default)]
struct List {
    files: Vec<Changed>,
    partial: bool,
    more: usize,
    note: Option<String>,
}

/// The tracked files of `root` that differ from `against`.
fn tracked(runner: &dyn Runner, root: &Path, against: &str) -> Result<Vec<Changed>, ()> {
    let off = no_filters(runner, root)?;
    let mut args: Vec<&str> = off.iter().flat_map(|setting| ["-c", setting.as_str()]).collect();
    args.extend(["diff-index", "--raw", "--numstat", "-z", "--no-renames", "--no-ext-diff", "--no-textconv", "--ignore-submodules=all", against, "--"]);
    let Ok((0, out)) = git_long(runner, root, &args) else { return Err(()) };
    let (mut files, unsure) = parse_diff(&out);
    let same = same_bytes(runner, root, &unsure);
    files.retain(|f| !same.contains(f.rel.as_str()));
    if !off.is_empty() {
        // What a filter would have changed is not what was counted.
        let filtered = filtered(runner, root, &files)?;
        for file in files.iter_mut().filter(|f| filtered.contains(&f.rel)) {
            (file.added, file.removed) = (None, None);
        }
    }
    Ok(files)
}

/// `paths` in runs that fit in one command.
fn runs<'a>(paths: &[&'a str]) -> Vec<Vec<&'a str>> {
    let mut runs: Vec<Vec<&str>> = Vec::new();
    let mut bytes = MAX_ARGS;
    for path in paths {
        bytes += path.len() + 3;
        if bytes > MAX_ARGS {
            runs.push(Vec::new());
            bytes = path.len() + 3;
        }
        runs.last_mut().unwrap().push(path);
    }
    runs
}

/// The ones of `files` a content filter is set for.
fn filtered(runner: &dyn Runner, root: &Path, files: &[Changed]) -> Result<HashSet<String>, ()> {
    let mut found = HashSet::new();
    for some in runs(&files.iter().map(|f| f.rel.as_str()).collect::<Vec<_>>()) {
        let Ok((0, out)) = git_long(runner, root, &[&["check-attr", "-z", "filter", "--"], some.as_slice()].concat()) else { return Err(()) };
        let fields: Vec<&str> = out.split('\0').collect();
        found.extend(fields.chunks_exact(3).filter(|f| !matches!(f[2], "unspecified" | "unset")).map(|f| f[0].to_owned()));
    }
    Ok(found)
}

/// The ones of `unsure` (a binary file and the blob it is compared with) whose bytes are still that blob: they were only
/// touched. What cannot be read stays listed.
fn same_bytes<'a>(runner: &dyn Runner, root: &Path, unsure: &'a [(String, String)]) -> HashSet<&'a str> {
    let blobs: HashMap<&str, &str> = unsure.iter().map(|(rel, blob)| (rel.as_str(), blob.as_str())).collect();
    let mut same = HashSet::new();
    for some in runs(&unsure.iter().map(|(rel, _)| rel.as_str()).collect::<Vec<_>>()) {
        let Ok((0, out)) = git_long(runner, root, &[&["hash-object", "--no-filters", "--"], some.as_slice()].concat()) else { continue };
        same.extend(some.into_iter().zip(out.lines()).filter(|(rel, hash)| blobs[rel] == *hash).map(|(rel, _)| rel));
    }
    same
}

fn changed(runner: &dyn Runner, root: &Path, base: Option<&str>) -> List {
    const FAILED: &str = "git no pudo leer todos los cambios de esta carpeta";
    let mut list = List::default();
    let mut failed = false;
    let against = match base {
        Some(base) => base,
        None if line(runner, root, &["rev-parse", "--verify", "-q", "HEAD"]).is_some() => "HEAD",
        None => file_diff::EMPTY_TREE,
    };
    match tracked(runner, root, against) {
        Ok(files) => list.files = files,
        Err(()) => failed = true,
    }
    let others = |how: &str| git_long(runner, root, &["ls-files", "-z", "--others", "--exclude-standard", how]);
    // Build output nobody ignored can be longer than the runner reads: then its folders are listed instead, and skipped.
    let whole = others("--");
    list.partial = whole.is_err();
    match whole.or_else(|_| others("--directory")) {
        Ok((0, out)) => {
            let tracked: HashSet<String> = list.files.iter().map(|f| f.rel.clone()).collect();
            for rel in out.split('\0').filter(|rel| !rel.is_empty() && !rel.ends_with('/') && !tracked.contains(*rel)) {
                // The tracked ones are in already: what is left out is new files, the last ones.
                if list.files.len() >= MAX_READ {
                    list.more += 1;
                    continue;
                }
                let added = if list.files.len() < MAX_FILES { count_lines(root, rel) } else { None };
                list.files.push(Changed { rel: rel.to_owned(), state: State::Untracked, added, removed: None });
            }
        }
        _ => failed = true,
    }
    if list.files.len() > MAX_READ {
        list.more += list.files.len() - MAX_READ;
        list.files.truncate(MAX_READ);
    }
    list.partial |= failed || list.more > 0;
    list.note = (failed || (list.partial && list.more == 0)).then(|| FAILED.to_owned());
    list.files.sort_by(|a, b| a.rel.cmp(&b.rel));
    list
}

/// The files of `git diff-index --raw --numstat -z --no-renames`: every file's letter (`:… M\0path\0`), then its counts
/// (`a\td\tpath\0`, `-` for a binary one). A text file that was only touched has a letter and no counts: it is left out. A
/// binary one has the same `-` as one that changed: those come apart too, with the blob they are compared with.
fn parse_diff(out: &str) -> (Vec<Changed>, Vec<(String, String)>) {
    let mut files: Vec<Changed> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    // Files git did not compare yet, the mode the same on both sides.
    let mut touched: HashMap<usize, &str> = HashMap::new();
    let mut unsure = Vec::new();
    let mut fields = out.split('\0');
    while let Some(field) = fields.next() {
        if let Some(raw) = field.strip_prefix(':') {
            let Some(rel) = fields.next() else { break };
            let state = match raw.rsplit(' ').next().and_then(|letter| letter.chars().next()) {
                Some('A') => State::Added,
                Some('D') => State::Deleted,
                _ => State::Modified,
            };
            // One in the middle of a merge is told twice.
            if at.contains_key(rel) {
                continue;
            }
            let parts: Vec<&str> = raw.split(' ').collect();
            if let [old, new, blob, sha, "M"] = parts[..] {
                if old == new && sha.bytes().all(|b| b == b'0') {
                    touched.insert(files.len(), blob);
                }
            }
            at.insert(rel.to_owned(), files.len());
            files.push(Changed { rel: rel.to_owned(), state, added: None, removed: None });
            continue;
        }
        let mut counts = field.splitn(3, '\t');
        if let (Some(added), Some(removed), Some(file)) = (counts.next(), counts.next(), counts.next().and_then(|rel| at.get(rel))) {
            (files[*file].added, files[*file].removed) = (added.parse().ok(), removed.parse().ok());
            if let Some(blob) = touched.remove(file).filter(|_| added == "-") {
                unsure.push((files[*file].rel.clone(), blob.to_owned()));
            }
        }
    }
    let mut i = 0;
    files.retain(|_| {
        i += 1;
        !touched.contains_key(&(i - 1))
    });
    (files, unsure)
}

/// The lines of a new file, unless it is large or binary, or may hold a secret (then it is not read at all).
fn count_lines(root: &Path, rel: &str) -> Option<u32> {
    let path = file::plain_file(root, Path::new(rel)).ok()?;
    if std::fs::metadata(&path).ok()?.len() > COUNTED_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    (!paths::is_binary_bytes(&bytes)).then(|| String::from_utf8_lossy(&bytes).lines().count() as u32)
}

/// Crosses the events with what git reported.
pub(crate) fn build(events: &[AgentEvent], mut trees: Vec<Tree>, now: u64) -> Snapshot {
    let sessions = session_rows(events);
    let families = Families::of(&sessions, now);
    // Every spelling of every tree's root, the deepest first: a nested worktree wins over what is around it.
    let mut roots: Vec<(String, usize)> = trees.iter().enumerate().flat_map(|(i, t)| std::iter::once(key_of(&t.root)).chain(t.seen_as.clone()).map(move |root| (root, i))).collect();
    roots.sort_by_key(|(root, _)| std::cmp::Reverse(root.len()));
    let mut authors: Vec<Author> = Vec::new();
    let mut author = |session: &str| -> Option<usize> {
        if let Some(at) = authors.iter().position(|a| a.session == session) {
            return Some(at);
        }
        let row = families.rows.get(session)?;
        authors.push(Author { session: row.id.clone(), agent: row.agent.clone(), source: row.source.clone(), project: row.project.clone(), last_ts: row.last_ts, live: families.live.contains(session) });
        Some(authors.len() - 1)
    };
    let mut rows: Vec<Row> = trees
        .iter()
        .enumerate()
        .flat_map(|(i, t)| t.files.iter().map(move |f| Row { tree: Some(i), rel: f.rel.clone(), state: f.state, added: f.added, removed: f.removed, who: Vec::new() }))
        .collect();
    let mut at: HashMap<(Option<usize>, String), usize> = rows.iter().enumerate().map(|(i, r)| ((r.tree, key(&r.rel)), i)).collect();
    // The root sessions that worked in each tree: the ones that run there and the ones that edited something in it.
    let mut workers: Vec<HashSet<String>> = vec![HashSet::new(); trees.len()];
    // A session may move between folders, and then its row names none: every folder its events name counts.
    for e in events {
        let Some(project) = e.project.as_deref().map(key) else { continue };
        if let Some((_, tree)) = roots.iter().find(|(root, _)| project == *root || below(&project, root)) {
            let root = families.root(&e.session_id);
            if !workers[*tree].contains(root) {
                workers[*tree].insert(root.to_owned());
            }
        }
    }
    for touch in touches(events, &families) {
        let spelled = key(&touch.path);
        let (tree, rel) = match roots.iter().find(|(root, _)| below(&spelled, root)) {
            // Folding the case may change a path's length outside ASCII: then it is listed as folded.
            Some((root, tree)) => (Some(*tree), if touch.path.len() == spelled.len() { touch.path.get(root.len() + 1..) } else { None }.unwrap_or(&spelled[root.len() + 1..]).to_owned()),
            None => (None, touch.path.clone()),
        };
        if let Some(tree) = tree {
            workers[tree].insert(touch.session.clone());
        }
        let Some(author) = author(&touch.session) else { continue };
        let row = *at.entry((tree, key(&rel))).or_insert_with(|| {
            let state = if tree.is_some_and(|t| trees[t].partial) { State::Unknown } else { State::Clean };
            rows.push(Row { tree, rel, state, added: None, removed: None, who: Vec::new() });
            rows.len() - 1
        });
        rows[row].who.push(Who { author, evidence: Evidence::Observed, editing: touch.open });
    }
    for row in rows.iter_mut().filter(|r| r.who.is_empty()) {
        let Some(tree) = row.tree.filter(|t| trees[*t].linked) else { continue };
        if let (1, Some(only)) = (workers[tree].len(), workers[tree].iter().next()) {
            row.who.extend(author(only).map(|author| Who { author, evidence: Evidence::Worktree, editing: false }));
        }
    }
    // The cut comes last, when it is known which files somebody was seen editing.
    let mut listed = vec![0; trees.len()];
    rows.retain(|row| {
        let Some(tree) = row.tree.filter(|_| row.who.iter().all(|w| w.evidence != Evidence::Observed)) else { return true };
        listed[tree] += 1;
        listed[tree] <= MAX_FILES
    });
    for (tree, listed) in trees.iter_mut().zip(listed) {
        let hidden = tree.more + listed.saturating_sub(MAX_FILES);
        if hidden > 0 && tree.note.is_none() {
            tree.note = Some(format!("{hidden} archivos más sin mostrar"));
        }
    }
    Snapshot { trees, authors, rows }
}

/// Whose files the chat of AETHER changed: it has no session of its own, and its checkpoints say which ones
/// (folder, path and when). Only what git still reports as different is tied to it.
pub(crate) fn sign(snapshot: &mut Snapshot, own: &[(String, String, u64)]) {
    let own: HashMap<String, u64> = own.iter().map(|(folder, path, at)| (key(&format!("{folder}/{path}")), *at)).collect();
    let Snapshot { trees, authors, rows } = snapshot;
    for row in rows.iter_mut().filter(|row| row.state != State::Clean) {
        let Some(tree) = row.tree.map(|at| &trees[at]) else { continue };
        let spelled = |root: &str| own.get(&key(&format!("{root}/{}", row.rel))).copied();
        let Some(at) = spelled(&tree.root.to_string_lossy()).or_else(|| spelled(tree.seen_as.as_deref()?)) else { continue };
        let author = authors.iter().position(|a| a.session == AETHER).unwrap_or_else(|| {
            authors.push(Author { session: AETHER.into(), agent: AETHER.into(), source: None, project: None, last_ts: at, live: false });
            authors.len() - 1
        });
        authors[author].last_ts = authors[author].last_ts.max(at);
        row.who.push(Who { author, evidence: Evidence::Observed, editing: false });
    }
}

impl Snapshot {
    /// One group per agent, the ones at work first and then the most recent, and last the files without one. A file
    /// several agents edited is in the group of each.
    pub(crate) fn by_agent(&self) -> Vec<Group> {
        let mut authors: Vec<usize> = (0..self.authors.len()).collect();
        authors.sort_by_key(|i| {
            let a = &self.authors[*i];
            (!a.live, std::cmp::Reverse(a.last_ts), a.session.as_str())
        });
        let mut groups: Vec<Group> = authors.into_iter().map(|a| self.group(Head::Author(a), |r| r.who.iter().any(|w| w.author == a))).collect();
        groups.push(self.group(Head::Nobody, |r| r.who.is_empty()));
        groups.retain(|g| !g.rows.is_empty());
        groups
    }

    /// One group per folder, the folders of a project together: its own checkout, then its worktrees. A folder with
    /// nothing to show is left out unless it has a note.
    pub(crate) fn by_project(&self) -> Vec<Group> {
        let mut projects: Vec<String> = Vec::new();
        for tree in &self.trees {
            let project = key_of(&tree.project);
            if !projects.contains(&project) {
                projects.push(project);
            }
        }
        let mut groups = Vec::new();
        for project in projects {
            let mut trees: Vec<usize> = (0..self.trees.len()).filter(|i| key_of(&self.trees[*i].project) == project).collect();
            trees.sort_by_key(|i| (self.trees[*i].linked, *i));
            let mut first = true;
            for tree in trees {
                let group = self.group(Head::Tree { tree, first }, |r| r.tree == Some(tree));
                if !group.rows.is_empty() || self.trees[tree].note.is_some() {
                    groups.push(group);
                    first = false;
                }
            }
        }
        let outside = self.group(Head::Outside, |r| r.tree.is_none());
        groups.extend((!outside.rows.is_empty()).then_some(outside));
        groups
    }

    /// The rows `keep` takes: the ones that differ now first, then by folder and path.
    fn group(&self, head: Head, keep: impl Fn(&Row) -> bool) -> Group {
        let mut rows: Vec<usize> = (0..self.rows.len()).filter(|i| keep(&self.rows[*i])).collect();
        rows.sort_by_key(|i| {
            let r = &self.rows[*i];
            (r.state == State::Clean, r.tree, r.rel.as_str())
        });
        Group { head, rows }
    }

    /// The agents at work that were seen editing `row`, the ones with a tool open on it (`true`) first.
    pub(crate) fn live_on(&self, row: &Row) -> Vec<(&Author, bool)> {
        let mut live: Vec<(&Author, bool)> = row.who.iter().filter(|w| w.evidence == Evidence::Observed).map(|w| (&self.authors[w.author], w.editing)).filter(|(author, _)| author.live).collect();
        live.sort_by_key(|(_, editing)| !editing);
        live
    }
}

/// The change of one file of `tree` against its base. A path that may hold a secret is not shown. Blocking.
pub(crate) fn diff(runner: &dyn Runner, tree: &Tree, rel: &str, access: &file::Access) -> Result<FileDiff, String> {
    let root = file::readable(&tree.root, access)?;
    if let paths::PathGuard::Refuse(why) = paths::classify_write_path(&root, Path::new(rel)) {
        return Err(file::sentence(why.message()));
    }
    // A link may give a protected file another name.
    let root = root.to_string_lossy();
    let real = file_diff::resolve(&root, rel)?;
    if let paths::PathGuard::Refuse(why) = paths::classify_write_path(&real.root, Path::new(&real.rel)) {
        return Err(file::sentence(why.message()));
    }
    let mut diff = file_diff::diff_whole(runner, &root, rel, tree.base.as_deref())?;
    // Nothing to compare, or nothing that may be compared: the file itself, with no line marked.
    if diff.hunks.is_empty() && matches!(diff.state, "unchanged" | "filtered" | "notRepo") {
        if let Ok((_, mut lines)) = file::on_disk(&real.root, &real.rel).and_then(|bytes| file::split(&bytes)) {
            // The empty one after the last line break is for the editor's caret.
            lines.pop_if(|line| line.text.is_empty());
            let lines: Vec<DiffLine> = lines.into_iter().zip(1..).map(|(line, n)| DiffLine { kind: "ctx", old: Some(n), new: Some(n), text: line.text }).collect();
            diff.hunks.extend((!lines.is_empty()).then(|| Hunk { header: String::new(), lines }));
        }
    }
    Ok(diff)
}

/// The folder guard of the model's own tools (`git_status`, `project_card`).
fn guarded(folder: &str, roots: &[String], seen: &[String]) -> Option<PathBuf> {
    projects::guarded(folder, &projects::Access { roots: roots.to_vec(), seen: seen.to_vec() }, false).ok()
}
