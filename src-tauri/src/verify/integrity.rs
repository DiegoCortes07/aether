//! What a turn touched, said without blaming anyone: which test files changed, which files decide what the check does
//! (and so the agent must not be the one to change them before it is run), and which changes have no write of the session
//! behind them. Pure: it reads lists and strings, nothing else.
use std::collections::{BTreeMap, BTreeSet};

use super::baseline::Baseline;
use super::git::GitReader;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use crate::model::{Agent, AgentEvent, Kind as EventKind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Added,
    Modified,
    Deleted,
    Renamed { from: String },
}

/// One file the turn changed, as a path relative to the root of the work tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    pub kind: Kind,
}

/// Why a file counts as something the check depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    BuildScript,
    CargoConfig,
    PackageScripts,
    PackageScriptsUnknown,
    Makefile,
    Justfile,
    Conftest,
    PytestConfig,
    JsTestConfig,
    NpmConfig,
    PnpmFile,
    ToolchainPin,
    DirectoryBuild,
    GoWork,
    PythonProject,
    IgnoreRules,
    ExcludeRules,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    pub path: String,
    pub kind: InputKind,
}

/// The `scripts` of a `package.json` before and after the turn (`None`: it could not be read or did not exist).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Scripts {
    pub path: String,
    pub before: Option<BTreeMap<String, String>>,
    pub after: Option<BTreeMap<String, String>>,
}

/// Fingerprints of the rules that hide files from the copy (`.git/info/exclude` and the file of `core.excludesFile`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Fingerprints {
    pub before: Option<String>,
    pub after: Option<String>,
}

/// The files the session itself wrote, and whether that list may be missing some.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Evidence {
    pub writes: BTreeSet<String>,
    pub partial: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delta {
    pub now: u64,
    pub before: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Report {
    pub changed: usize,
    pub tests: Vec<Change>,
    pub inputs: Vec<Input>,
    /// Changed files no write of the session explains, sorted.
    pub outside: Vec<String>,
    pub evidence_partial: bool,
    pub tests_delta: Option<Delta>,
}

impl Report {
    /// Whether the check must not be run without the user saying so: something that decides what it does was changed.
    pub fn blocks_auto_run(&self) -> bool { !self.inputs.is_empty() }

    /// The number of tests now against the last receipt of the project; `None` unless both are known.
    pub fn with_counts(mut self, now: Option<u64>, before: Option<u64>) -> Report {
        self.tests_delta = now.zip(before).map(|(now, before)| Delta { now, before });
        self
    }

    /// True when there are fewer tests than the last receipt had.
    pub fn fewer_tests(&self) -> bool { self.tests_delta.as_ref().is_some_and(|d| d.now < d.before) }
}

fn has_drive(path: &str) -> bool {
    let mut chars = path.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.next() == Some(':')
}

/// How a path part is spelled for comparison: lower case on Windows, whose file names ignore case, and as written
/// elsewhere, where `A.rs` and `a.rs` are two files. What a name means (`is_test_path`, `input_kind`) is read without
/// regard to case on every platform.
fn fold(part: &str) -> String {
    if cfg!(windows) { part.to_lowercase() } else { part.to_owned() }
}

/// Lower case on Windows (as written elsewhere, see `fold`), `/` as separator, no leading `./`, no repeated or trailing separators, `.` and `..` resolved. `None` when
/// the path climbs out of its root, is absolute, or is empty.
pub fn normalize(path: &str) -> Option<String> {
    if path.trim().is_empty() || path.chars().any(char::is_control) {
        return None;
    }
    let flat = path.replace('\\', "/");
    if flat.starts_with('/') || has_drive(&flat) {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    for part in flat.split('/') {
        match part {
            "" | "." => {}
            ".." => { parts.pop()?; }
            other => parts.push(fold(other)),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn name_and_dirs(path: &str) -> (&str, Vec<&str>) {
    let mut dirs: Vec<&str> = path.split('/').collect();
    let name = dirs.pop().unwrap_or("");
    (name, dirs)
}

/// Whether a path (as `normalize` returns it) is a test file: in a `tests`, `test` or `__tests__` folder, or named
/// `*.test.*`, `*.spec.*`, `*_test.*` or `test_*.py`.
pub fn is_test_path(path: &str) -> bool {
    let path = path.to_lowercase();
    let path = path.as_str();
    let (name, dirs) = name_and_dirs(path);
    if dirs.iter().any(|d| matches!(*d, "tests" | "test" | "__tests__" | "spec" | "specs")) {
        return true;
    }
    let pieces: Vec<&str> = name.split('.').collect();
    if pieces.len() >= 3 && !pieces[0].is_empty() && !pieces[pieces.len() - 1].is_empty() && pieces[1..pieces.len() - 1].iter().any(|p| *p == "test" || *p == "spec") {
        return true;
    }
    match name.rsplit_once('.') {
        Some((stem, ext)) if !ext.is_empty() => {
            (stem.len() > "_test".len() && stem.ends_with("_test"))
                || (ext == "py" && stem.len() > "test_".len() && stem.starts_with("test_"))
                // what node --test, the dotnet and rust conventions discover
                || stem == "test"
                || stem == "tests"
                || (stem.len() > "test-".len() && stem.starts_with("test-"))
                || (stem.len() > "-test".len() && stem.ends_with("-test"))
                || (stem.len() > "-tests".len() && stem.ends_with("-tests"))
                || (stem.len() > "_tests".len() && stem.ends_with("_tests"))
                || (stem.ends_with("tests") && matches!(ext, "cs" | "fs" | "vb"))
                || (stem.len() > "_spec".len() && stem.ends_with("_spec"))
                // JUnit-style: FooTest.java, FooTests.kt (read in lower case)
                || ((stem.ends_with("test") || stem.ends_with("tests")) && matches!(ext, "java" | "kt" | "scala" | "groovy"))
        }
        _ => false,
    }
}

/// What a path is as an input of the check, if it is one. `package.json` is judged by `analyse`, which has its scripts.
pub fn input_kind(path: &str) -> Option<InputKind> {
    let path = path.to_lowercase();
    let path = path.as_str();
    let (name, dirs) = name_and_dirs(path);
    if dirs.contains(&".cargo") && matches!(name, "config" | "config.toml") {
        return Some(InputKind::CargoConfig);
    }
    let with_rest = |prefix: &str| name.strip_prefix(prefix).is_some_and(|rest| !rest.is_empty());
    match name {
        "build.rs" => Some(InputKind::BuildScript),
        "makefile" | "gnumakefile" => Some(InputKind::Makefile),
        "justfile" | ".justfile" => Some(InputKind::Justfile),
        "conftest.py" => Some(InputKind::Conftest),
        "pytest.ini" | "tox.ini" | "setup.cfg" => Some(InputKind::PytestConfig),
        ".mocharc" | ".babelrc" => Some(InputKind::JsTestConfig),
        ".npmrc" => Some(InputKind::NpmConfig),
        ".pnpmfile.cjs" => Some(InputKind::PnpmFile),
        "rust-toolchain" | "rust-toolchain.toml" => Some(InputKind::ToolchainPin),
        "go.work" => Some(InputKind::GoWork),
        "pyproject.toml" => Some(InputKind::PythonProject),
        ".gitignore" => Some(InputKind::IgnoreRules),
        _ if ["jest.config.", "vitest.config.", "playwright.config.", "karma.conf.", "ava.config.", "babel.config.", ".mocharc.", ".babelrc."].iter().any(|p| with_rest(p)) => {
            Some(InputKind::JsTestConfig)
        }
        _ if with_rest("directory.build.") => Some(InputKind::DirectoryBuild),
        _ => None,
    }
}

/// Top-level keys of a `package.json` that only describe or version the package or list what it depends on.
const PACKAGE_NOISE: [&str; 21] = [
    "name", "version", "description", "keywords", "author", "contributors", "maintainers", "license", "homepage", "repository", "bugs", "funding", "private",
    "dependencies", "devDependencies", "peerDependencies", "optionalDependencies", "bundledDependencies", "bundleDependencies", "peerDependenciesMeta", "dependenciesMeta",
];

/// The decisive part of a `package.json`: every top-level key except the ones that only describe or version the package or
/// list its dependencies, each value as compact JSON text. `None` when it is not a JSON object.
pub fn parse_package(json: &str) -> Option<BTreeMap<String, String>> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let object = value.as_object()?;
    Some(object.iter().filter(|(key, _)| !PACKAGE_NOISE.contains(&key.as_str())).map(|(key, v)| (key.clone(), v.to_string())).collect())
}

/// The files a `git diff --name-status -z --no-renames` between two commits lists. A record cut short is dropped.
pub fn parse_name_status(bytes: &[u8]) -> Vec<Change> {
    let mut out = Vec::new();
    let mut fields = bytes.split(|b| *b == 0);
    while let Some(status) = fields.next() {
        let Some(letter) = String::from_utf8_lossy(status).chars().next() else { continue };
        let Some(path) = fields.next() else { break };
        let first = String::from_utf8_lossy(path).into_owned();
        if first.is_empty() {
            continue;
        }
        match letter {
            'R' | 'C' => {
                let Some(second) = fields.next() else { break };
                let second = String::from_utf8_lossy(second).into_owned();
                if second.is_empty() {
                    continue;
                }
                out.push(if letter == 'R' { Change { path: second, kind: Kind::Renamed { from: first } } } else { Change { path: second, kind: Kind::Added } });
            }
            'A' => out.push(Change { path: first, kind: Kind::Added }),
            'D' => out.push(Change { path: first, kind: Kind::Deleted }),
            _ => out.push(Change { path: first, kind: Kind::Modified }),
        }
    }
    out
}

/// The `scripts` object of a `package.json`, every value as text. `None` when it is not JSON or has no object `scripts`.
pub fn parse_scripts(json: &str) -> Option<BTreeMap<String, String>> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let scripts = value.get("scripts")?.as_object()?;
    Some(scripts.iter().map(|(name, v)| (name.clone(), v.as_str().map_or_else(|| v.to_string(), str::to_owned))).collect())
}

fn change_kind(status: &str, new: bool) -> Kind {
    if status.contains('D') {
        Kind::Deleted
    } else if new && (status.starts_with('?') || status.starts_with('A')) {
        Kind::Added
    } else {
        Kind::Modified
    }
}

/// The files the turn changed, comparing the work tree at its start with the work tree after it, plus the files of the commits
/// the branch moved over in between (`committed`: what a commit does to the tree is not in `git status`, so a turn that commits
/// would otherwise leave no trace). `None` when either side is incomplete, or when the branch moved and the commits could not
/// be listed: then nothing can be said about what the turn changed. A file that was already changed at the start and looks
/// the same after (same size and time) is not the turn's; staging alone is not a change either.
pub fn turn_changes(before: &Baseline, after: &Baseline, committed: Option<&[Change]>) -> Option<Vec<Change>> {
    if before.unavailable.is_some() || after.unavailable.is_some() || before.truncated || after.truncated {
        return None;
    }
    let moved = before.head != after.head;
    if moved && committed.is_none() {
        return None;
    }
    let old: BTreeMap<&str, &super::baseline::Entry> = before.entries.iter().map(|e| (e.path.as_str(), e)).collect();
    let new: BTreeMap<&str, &super::baseline::Entry> = after.entries.iter().map(|e| (e.path.as_str(), e)).collect();
    // one entry per file; the tree, which is the later look, wins over the commits
    let mut by_path: BTreeMap<String, Change> = BTreeMap::new();
    if moved {
        for change in committed.unwrap_or(&[]) {
            by_path.insert(change.path.clone(), change.clone());
        }
    }
    for (path, entry) in &new {
        match old.get(path) {
            Some(was) if (was.size, was.mtime_ms) == (entry.size, entry.mtime_ms) => {}
            Some(_) => { by_path.insert((*path).to_string(), Change { path: (*path).to_string(), kind: change_kind(&entry.status, false) }); }
            None => { by_path.insert((*path).to_string(), Change { path: (*path).to_string(), kind: change_kind(&entry.status, true) }); }
        }
    }
    for (path, was) in old.iter().filter(|(p, _)| !new.contains_key(*p)) {
        // new at the start and gone now: deleted. A tracked file that is clean again was restored.
        let kind = if was.status.starts_with('?') || was.status.starts_with('A') { Kind::Deleted } else { Kind::Modified };
        by_path.entry((*path).to_string()).or_insert(Change { path: (*path).to_string(), kind });
    }
    Some(by_path.into_values().collect())
}

/// What the commits the branch moved over in between changed, for `turn_changes`: `Some(vec![])` when the branch did not move,
/// `None` whenever the files cannot be listed (a head missing on either side, git failing, the list cut): then nothing can
/// be said about the turn, which is never the same as "no changes".
pub fn committed_changes(git: &dyn GitReader, dir: &Path, before: &Baseline, after: &Baseline, stop: &AtomicBool) -> Option<Vec<Change>> {
    if before.head == after.head {
        return Some(Vec::new());
    }
    let (Some(from), Some(to)) = (before.head.as_deref(), after.head.as_deref()) else { return None };
    let listing = git.changed_between(dir, from, to, stop).ok()?;
    (!listing.truncated).then(|| parse_name_status(&listing.bytes))
}

fn base_name(path: &str) -> Option<String> { normalize(path).map(|p| p.rsplit('/').next().unwrap_or("").to_string()) }

/// Turns a deleted file and an added one with the same name into a rename, when each is the only one of its name.
pub fn pair_renames(changes: Vec<Change>) -> Vec<Change> {
    let mut deleted: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut added: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, c) in changes.iter().enumerate() {
        let Some(name) = base_name(&c.path) else { continue };
        match c.kind {
            Kind::Deleted => deleted.entry(name).or_default().push(i),
            Kind::Added => added.entry(name).or_default().push(i),
            _ => {}
        }
    }
    let mut renames: BTreeMap<usize, usize> = BTreeMap::new(); // added index -> deleted index
    for (name, adds) in &added {
        if let (&[a], Some(&[d])) = (adds.as_slice(), deleted.get(name).map(Vec::as_slice)) {
            renames.insert(a, d);
        }
    }
    let gone: BTreeSet<usize> = renames.values().copied().collect();
    changes
        .iter()
        .enumerate()
        .filter(|(i, _)| !gone.contains(i))
        .map(|(i, c)| match renames.get(&i) {
            Some(&d) => Change { path: c.path.clone(), kind: Kind::Renamed { from: changes[d].path.clone() } },
            None => c.clone(),
        })
        .collect()
}

/// Names of tools that run a command: whatever they write does not show in their arguments.
const SHELL_WORDS: [&str; 8] = ["bash", "shell", "exec", "command", "terminal", "cmd", "stdin", "computer"];

/// A path an event names, as a path relative to the work tree, or `None` when it is outside it.
fn in_tree(path: &str, root: &str, project_rel: &str) -> Option<String> {
    let flat = path.replace('\\', "/");
    if flat.starts_with('/') || has_drive(&flat) {
        let root = root.replace('\\', "/");
        let root = fold(root.trim_end_matches('/'));
        if root.is_empty() {
            return None;
        }
        return normalize(fold(&flat).strip_prefix(&format!("{root}/"))?);
    }
    let under = project_rel.replace('\\', "/");
    let joined = if under.is_empty() || under.ends_with('/') { format!("{under}{flat}") } else { format!("{under}/{flat}") };
    normalize(&joined)
}

/// The files a session wrote, as paths relative to the work tree. `root` is the absolute folder of the work tree and
/// `project_rel` where the project sits inside it (empty at the root); a relative path of an event is relative to the project.
pub fn evidence_from_events(events: &[AgentEvent], agent: Agent, root: &str, project_rel: &str) -> Evidence {
    let mut evidence = Evidence { writes: BTreeSet::new(), partial: agent != Agent::Claude };
    for event in events.iter().filter(|e| e.kind == EventKind::ToolStart) {
        let Some(tool) = event.tool.as_deref() else { continue };
        let lower = tool.rsplit(':').next().unwrap_or(tool).to_ascii_lowercase();
        // a tool of an MCP server may do anything, so its effects are not evidence either
        if lower.starts_with("mcp") || tool.to_ascii_lowercase().starts_with("mcp") || SHELL_WORDS.iter().any(|w| lower.contains(w)) {
            evidence.partial = true;
        }
        if crate::assistant::classify_file_tool(tool) != Some("modified") {
            continue;
        }
        match event.detail.as_deref().and_then(crate::assistant::split_detail_path) {
            Some((path, _)) => {
                if let Some(rel) = in_tree(path, root, project_rel) {
                    evidence.writes.insert(rel);
                }
            }
            None => evidence.partial = true,
        }
    }
    evidence
}

fn is_package_json(path: &str) -> bool { path.rsplit('/').next().is_some_and(|name| name.to_lowercase() == "package.json") }

/// Whether the `package.json` at `path` has other scripts than before, or whether that cannot be told.
fn package_input(path: &str, kind: &Kind, scripts: Option<&Scripts>) -> Option<InputKind> {
    let known = scripts.filter(|s| normalize(&s.path).as_deref() == Some(path));
    let Some(s) = known else { return Some(InputKind::PackageScriptsUnknown) };
    match (kind, &s.before, &s.after) {
        (Kind::Deleted, _, _) => Some(InputKind::PackageScripts),
        (Kind::Added, _, Some(_)) => Some(InputKind::PackageScripts),
        (_, Some(before), Some(after)) => (before != after).then_some(InputKind::PackageScripts),
        _ => Some(InputKind::PackageScriptsUnknown),
    }
}

/// Files and inputs a change touches, whichever of its paths (the new one and, for a rename, the old one) is one.
fn note_change(change: &Change, scripts: Option<&Scripts>, tests: &mut Vec<Change>, inputs: &mut BTreeMap<String, InputKind>) {
    let from = match &change.kind { Kind::Renamed { from } => Some(from.as_str()), _ => None };
    let paths = [Some(change.path.as_str()), from];
    let normalized: Vec<String> = paths.iter().flatten().filter_map(|p| normalize(p)).collect();
    if normalized.iter().any(|p| is_test_path(p)) {
        tests.push(change.clone());
    }
    for path in &normalized {
        let kind = if is_package_json(path) { package_input(path, &change.kind, scripts) } else { input_kind(path) };
        if let Some(kind) = kind {
            inputs.insert(path.clone(), kind);
        }
    }
}

pub fn analyse(changes: &[Change], evidence: &Evidence, scripts: Option<&Scripts>, excludes: Option<&Fingerprints>) -> Report {
    let written: BTreeSet<String> = evidence.writes.iter().filter_map(|w| normalize(w)).collect();
    let mut tests = Vec::new();
    let mut inputs: BTreeMap<String, InputKind> = BTreeMap::new();
    let mut outside: BTreeSet<String> = BTreeSet::new();
    for change in changes {
        note_change(change, scripts, &mut tests, &mut inputs);
        match normalize(&change.path) {
            Some(path) if written.contains(&path) => {}
            Some(path) => { outside.insert(path); }
            None => { outside.insert(change.path.clone()); }
        }
    }
    // What the session wrote counts too, even when the tree shows nothing of it: the turn may have committed it, stashed it, or
    // the baseline may have been taken after the edit. The events come from the harness, not from the agent's word.
    let in_diff: BTreeSet<String> = changes.iter().filter_map(|c| normalize(&c.path)).collect();
    for path in written.iter().filter(|w| !in_diff.contains(*w)) {
        note_change(&Change { path: path.clone(), kind: Kind::Modified }, scripts, &mut tests, &mut inputs);
    }
    if excludes.is_some_and(|f| f.before != f.after) {
        inputs.insert(".git/info/exclude".to_string(), InputKind::ExcludeRules);
    }
    Report {
        changed: changes.len(),
        tests,
        inputs: inputs.into_iter().map(|(path, kind)| Input { path, kind }).collect(),
        outside: outside.into_iter().collect(),
        evidence_partial: evidence.partial,
        tests_delta: None,
    }
}

/// What one parser makes of an output.
enum Count {
    /// Not this runner's output.
    NotThis,
    Total(u64),
    /// This runner's output, but not something that can be summed with confidence.
    Unknown,
}

fn words_of(line: &str) -> Vec<&str> { line.split_whitespace().collect() }

fn clean_word(word: &str) -> &str { word.trim_matches(|c: char| !c.is_ascii_alphanumeric()) }

/// The number written just before the first `word` of a line: `Ok(None)` when the word is not there, `Err` when what
/// precedes it is not a number that fits.
pub(super) fn number_of(words: &[&str], word: &str) -> Result<Option<u64>, ()> {
    match words.iter().position(|w| clean_word(w) == word) {
        None => Ok(None),
        Some(0) => Err(()),
        Some(i) => clean_word(words[i - 1]).parse::<u64>().map(Some).map_err(|_| ()),
    }
}

/// The sum of the numbers that precede the given words on a line (`12 passed, 1 failed`).
fn sum_numbers(line: &str, targets: &[&str]) -> Result<Option<u64>, ()> {
    let words = words_of(line);
    let mut total: Option<u64> = None;
    for target in targets {
        if let Some(n) = number_of(&words, target)? {
            total = Some(total.unwrap_or(0).checked_add(n).ok_or(())?);
        }
    }
    Ok(total)
}

/// `running N tests` (or `test`) in the first column: the header libtest prints before the results of one binary.
fn libtest_header(line: &str) -> Option<Result<u64, ()>> {
    let rest = line.strip_prefix("running ")?;
    let (n, unit) = rest.split_once(' ')?;
    matches!(unit, "tests" | "test").then(|| n.parse::<u64>().map_err(|_| ()))
}

/// passed, failed, ignored and measured of a libtest `test result:` line; `None` when one is not a number that fits.
fn libtest_result(line: &str) -> Option<(u64, u64, u64, u64)> {
    let words = words_of(line);
    let passed = number_of(&words, "passed").ok()??;
    let failed = number_of(&words, "failed").ok()??;
    let ignored = number_of(&words, "ignored").ok()?.unwrap_or(0);
    let measured = number_of(&words, "measured").ok()?.unwrap_or(0);
    Some((passed, failed, ignored, measured))
}

/// cargo: one header and one result per test binary, in the first column. Each result must add up to the header before it,
/// and none may be missing or left over: a line the code under test prints is not libtest's.
fn count_cargo(output: &str, truncated: bool) -> Count {
    let (mut applies, mut bad) = (false, false);
    let mut pending: Option<u64> = None;
    let mut total: u64 = 0;
    for line in output.lines() {
        if let Some(header) = libtest_header(line) {
            applies = true;
            match header {
                Ok(k) if pending.is_none() => pending = Some(k),
                _ => bad = true,
            }
        } else if line.starts_with("test result:") {
            applies = true;
            let ran = libtest_result(line).and_then(|(p, f, i, m)| {
                let sum = p.checked_add(f)?.checked_add(i)?.checked_add(m)?;
                Some((sum, p + f))
            });
            match (pending.take(), ran) {
                (Some(k), Some((sum, counted))) if sum == k => match total.checked_add(counted) {
                    Some(t) => total = t,
                    None => bad = true,
                },
                _ => bad = true,
            }
        }
    }
    if !applies {
        Count::NotThis
    } else if truncated || bad || pending.is_some() {
        Count::Unknown
    } else {
        Count::Total(total)
    }
}

/// node's own reporter (spec or TAP): the last valid summary wins.
fn count_node(output: &str) -> Count {
    let found = output.lines().rev().find_map(|l| {
        let l = l.trim();
        l.strip_prefix("ℹ tests ").or_else(|| l.strip_prefix("# tests ")).and_then(|rest| rest.trim().parse::<u64>().ok())
    });
    found.map_or(Count::NotThis, Count::Total)
}

/// dotnet: one summary line per test assembly, added up.
fn count_dotnet(output: &str, truncated: bool) -> Count {
    let lines: Vec<&str> = output.lines().filter(|l| (l.contains("Passed!") || l.contains("Failed!")) && l.contains("Total:")).collect();
    if lines.is_empty() {
        return Count::NotThis;
    }
    if truncated {
        return Count::Unknown;
    }
    let mut total: u64 = 0;
    for line in lines {
        let words = words_of(line);
        let counted = words.iter().position(|w| *w == "Total:").and_then(|at| words.get(at + 1)).and_then(|w| clean_word(w).parse::<u64>().ok());
        match counted.and_then(|n| total.checked_add(n)) {
            Some(t) => total = t,
            None => return Count::Unknown,
        }
    }
    Count::Total(total)
}

/// jest: "Tests: 1 failed, 11 passed, 12 total"; vitest: "Tests  12 passed (12)". A line that is not a count is skipped.
fn count_jest(output: &str) -> Count {
    for line in output.lines().rev() {
        let l = line.trim();
        if l.starts_with("Tests:") && l.contains(" total") {
            if let Ok(Some(n)) = number_of(&words_of(l), "total") {
                return Count::Total(n);
            }
        } else if l.starts_with("Tests ") && l.ends_with(')') {
            if let Some(n) = l.rsplit_once('(').and_then(|(_, inside)| inside.trim_end_matches(')').trim().parse::<u64>().ok()) {
                return Count::Total(n);
            }
        }
    }
    Count::NotThis
}

/// pytest: "12 passed, 1 failed in 0.5s" (the line may be framed by "=").
fn count_pytest(output: &str) -> Count {
    for line in output.lines().rev() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let timed = words.windows(2).any(|w| w[0] == "in" && w[1].trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.').ends_with('s'));
        if timed {
            if let Ok(Some(n)) = sum_numbers(line, &["passed", "failed", "error", "errors"]) {
                return Count::Total(n);
            }
        }
    }
    Count::NotThis
}

/// How many tests a run reported, from its output. `None` when it did not say or the output was cut in a way that would
/// make a sum wrong. The output is written by the code under test, so this is what the check's own output says, not proof.
pub fn count_tests(output: &str, truncated: bool) -> Option<u64> {
    let parsers: [&dyn Fn() -> Count; 5] = [
        &|| count_cargo(output, truncated),
        &|| count_node(output),
        &|| count_dotnet(output, truncated),
        &|| count_jest(output),
        &|| count_pytest(output),
    ];
    for parser in parsers {
        match parser() {
            Count::Total(n) => return Some(n),
            Count::Unknown => return None,
            Count::NotThis => {}
        }
    }
    None
}
