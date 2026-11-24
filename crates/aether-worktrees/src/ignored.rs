//! What removing a worktree would delete without git saying a word: the files git ignores.
//!
//! `git worktree remove` only refuses over untracked or modified files. Everything matched by
//! `.gitignore` or `.git/info/exclude` goes with the directory: build output, but also a
//! `.env`, local notes or a whole nested repository. This module lists those files so the
//! caller can refuse first.
use crate::status;
use std::{
    collections::VecDeque,
    fs,
    path::{Path, PathBuf},
};

/// Directory names whose ignored contents a build or an install recreates.
pub const REGENERABLE: [&str; 13] =
    ["target", "node_modules", "dist", "build", ".venv", "venv", "__pycache__", ".next", ".turbo", ".cache", ".pytest_cache", ".mypy_cache", ".gradle"];

/// How deep a nested repository is looked for in an ignored directory that is not regenerable,
/// and how many directory entries are read, before giving up.
const SEARCH: (usize, usize) = (32, 200_000);

/// The ignored content of one worktree, by what losing it would mean. Paths are relative to
/// the worktree, `/`-separated; an ignored directory ends in `/`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ignored {
    /// Inside a regenerable directory: lost without harm.
    pub regenerable: Vec<String>,
    /// Anything else git ignores: lost for good with the worktree.
    pub precious: Vec<String>,
    /// Git repositories in ignored paths outside regenerable directories, and regenerable
    /// directories that are themselves a repository. Never deleted: they keep the worktree in
    /// place even with a discard. A repository inside a regenerable directory is not listed:
    /// it is build output like the rest of that directory.
    pub nested: Vec<String>,
    /// Ignored directories too large or too deep to rule a nested repository out. They keep
    /// the worktree in place exactly as a nested repository does.
    pub unchecked: Vec<String>,
}

impl Ignored {
    /// The worktree must not be removed: it holds a nested repository, or ignored files the
    /// caller did not explicitly agree to discard.
    pub fn blocks(&self, discard: bool) -> bool {
        !self.nested.is_empty() || !self.unchecked.is_empty() || (!discard && !self.precious.is_empty())
    }

    /// The paths that would be lost, nested repositories marked as such; at most `limit` of
    /// them, followed by how many more there are.
    pub fn describe(&self, limit: usize) -> String {
        let mut items: Vec<String> = self.precious.clone();
        items.extend(self.nested.iter().map(|path| format!("{path} (repositorio anidado)")));
        items.extend(self.unchecked.iter().map(|path| format!("{path} (demasiado grande para comprobar que no contiene un repositorio)")));
        let extra = items.len().saturating_sub(limit);
        items.truncate(limit);
        let mut text = items.join(", ");
        if extra > 0 {
            text.push_str(&format!(" … y {extra} más"));
        }
        text
    }
}

/// Lists what git ignores in the checkout at `worktree`. `extra` adds regenerable directories
/// to [`REGENERABLE`]: a bare name matches a directory of that name anywhere, a name with `/`
/// matches that path from the top of the worktree.
pub fn scan(worktree: &Path, extra: &[String]) -> Result<Ignored, String> {
    // `matching` reports an ignored directory once instead of every file in it, so a build
    // directory with a hundred thousand files costs nothing here.
    let entries = status::status_entries(worktree, &["--ignored=matching", "--untracked-files=all"])?;
    let mut ignored = Ignored::default();
    for (_, path) in entries.into_iter().filter(|(code, _)| code == "!!") {
        let regenerable = is_regenerable(&path, extra);
        let directory = worktree.join(&path);
        let nested = match (path.strip_suffix('/'), regenerable) {
            (None, _) => Nested::None,
            // Whatever is inside a regenerable directory is build output, repositories
            // included (test fixtures, git dependencies): it is not even looked at. Only the
            // directory being a repository itself, a clone that happens to be called `build`,
            // is something a build would not bring back.
            (Some(own), true) => match own.rsplit_once('/') {
                Some((parent, _)) if is_regenerable(&format!("{parent}/"), extra) => Nested::None,
                _ if fs::symlink_metadata(directory.join(".git")).is_ok() => Nested::Found(directory.clone()),
                _ => Nested::None,
            },
            (Some(_), false) => nested_repository(&directory, SEARCH),
        };
        match nested {
            Nested::Found(repository) => {
                let relative = repository.strip_prefix(worktree).unwrap_or(&repository).to_string_lossy().replace('\\', "/");
                ignored.nested.push(relative.trim_end_matches('/').to_owned());
            }
            // Too large to be sure: only a problem where the contents would otherwise go.
            Nested::Unknown if !regenerable => ignored.unchecked.push(path.trim_end_matches('/').to_owned()),
            _ if regenerable => ignored.regenerable.push(path),
            _ => ignored.precious.push(path),
        }
    }
    Ok(ignored)
}

fn is_regenerable(path: &str, extra: &[String]) -> bool {
    // Only directories make a path regenerable: a file is judged by the directories above it.
    let directories: Vec<&str> = match path.strip_suffix('/') {
        Some(directory) => directory.split('/').collect(),
        None => path.split('/').rev().skip(1).collect::<Vec<_>>().into_iter().rev().collect(),
    };
    let named = |name: &str| directories.contains(&name);
    let under = |prefix: &str| directories.join("/") == prefix || directories.join("/").starts_with(&format!("{prefix}/"));
    REGENERABLE.iter().any(|name| named(name)) || extra.iter().any(|entry| if entry.contains('/') { under(entry) } else { named(entry) })
}

enum Nested {
    None,
    Found(PathBuf),
    Unknown,
}

/// Looks for a `.git` entry at `directory` or below it, breadth first so the shallow levels
/// are always covered, without following links.
fn nested_repository(directory: &Path, (max_depth, max_entries): (usize, usize)) -> Nested {
    let mut queue = VecDeque::from([(directory.to_path_buf(), 0)]);
    let mut seen = 0;
    let mut complete = true;
    while let Some((current, depth)) = queue.pop_front() {
        let Ok(entries) = fs::read_dir(&current) else { continue };
        for entry in entries.flatten() {
            seen += 1;
            if seen > max_entries {
                return Nested::Unknown;
            }
            if entry.file_name() == ".git" {
                return Nested::Found(current);
            }
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                if depth < max_depth {
                    queue.push_back((entry.path(), depth + 1));
                } else {
                    complete = false;
                }
            }
        }
    }
    if complete {
        Nested::None
    } else {
        Nested::Unknown
    }
}
