//! `@` mentions (aether-tui-terminal-manager S14 «Mención con `@` y autocompletado: `@agente`, `@archivo`, `@misión`»):
//! what a word of the input that starts with `@` may complete to, and the files of a folder, listed off the UI thread.
//!
//! The candidates, in this order: the hosted terminals (`@t-<id>`, also found by the name `/alias` gave them), the
//! missions of this run (their slug, which `/diff`, `/merge` and `/discard` take; read from the name of the mission's
//! worktree, `<repo>-worktrees/<slug>`), and the files of the selected session's project folder (or Aether's), as paths
//! relative to it with `/`. A completed mention is plain text in the message, `@t-1a2b`, `@arreglo-login` or
//! `@src/main.rs`, a path with blanks quoted as `@"a b/c.rs"`; the message goes to the model as the user's own words.
//!
//! The files come from `git ls-files` when the folder is in a git repository, else from a walk of at most `MAX_DEPTH`
//! levels that skips `SKIPPED`; at most `MAX_FILES` either way. `Files` lists each folder once on a thread of its own and
//! keeps the list (listed again in the background once it is `FRESH_FOR` old), so typing never waits for a disk.
use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::radar;

#[cfg(test)]
mod tests;

/// Most files listed for one folder.
pub(crate) const MAX_FILES: usize = 2000;
/// The walk lists files at most this many levels below the folder (when it is no git repository).
pub(crate) const MAX_DEPTH: usize = 4;
/// Folders the walk never enters.
pub(crate) const SKIPPED: [&str; 7] = [".git", "target", "node_modules", "dist", "build", ".venv", "__pycache__"];
/// Most suggestions the popup lists at once (it scrolls with its cursor).
pub(crate) const MAX_SHOWN: usize = 50;
/// A folder's list is listed again, in the background, once it is this old.
const FRESH_FOR: Duration = Duration::from_secs(60);
/// Characters of a name or a folder the row shows.
const SHOWN_CHARS: usize = 60;

/// What a candidate names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    Terminal,
    Mission,
    File,
}

/// One suggestion of the `@` popup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Candidate {
    pub(crate) kind: Kind,
    /// What follows the `@` once completed: `t-<id>`, a slug, or a path (quoted when it holds a blank).
    pub(crate) insert: String,
    /// What the row says after the reference, cleaned for the screen.
    pub(crate) about: String,
    /// What a typed word is matched against, lowercase: the ref, the id and the name of a terminal, a mission's slug,
    /// a file's path.
    keys: Vec<String>,
}

/// One line of text from data: control characters out, blanks collapsed, at most `SHOWN_CHARS`.
fn shown(text: &str) -> String {
    radar::clean(text, SHOWN_CHARS)
}

/// `path` as it is typed after an `@`: quoted when it holds a blank (`@"a b/c.rs"`).
pub(crate) fn quote(path: &str) -> String {
    if path.contains(char::is_whitespace) { format!("\"{path}\"") } else { path.to_owned() }
}

impl Candidate {
    /// A hosted terminal: `@t-<id>`, found by its ref, its id or the name this computer gave it. `None` for an id that
    /// could not be typed back as one word.
    pub(crate) fn terminal(id: &str, alias: Option<&str>, program: &str, folder: &str) -> Option<Candidate> {
        if id.is_empty() || id.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"') {
            return None;
        }
        let insert = format!("t-{id}");
        let mut keys = vec![insert.to_lowercase(), id.to_lowercase()];
        let alias = alias.map(shown).filter(|name| !name.is_empty());
        if let Some(name) = &alias {
            keys.push(name.to_lowercase());
        }
        let about = match &alias {
            Some(name) => format!("terminal «{name}» · {} · {}", shown(program), shown(folder)),
            None => format!("terminal · {} · {}", shown(program), shown(folder)),
        };
        Some(Candidate { kind: Kind::Terminal, insert, about, keys })
    }

    /// A mission of this run, by the slug the typed commands take: the name of its worktree folder. `None` when that
    /// name is no mission slug (`worktree::valid_slug`).
    pub(crate) fn mission(worktree: &str, repo: &str) -> Option<Candidate> {
        let slug = Path::new(worktree).file_name()?.to_str()?;
        crate::aether::dispatch::worktree::valid_slug(slug).ok()?;
        let repo = Path::new(repo).file_name().and_then(|n| n.to_str()).unwrap_or(repo);
        Some(Candidate { kind: Kind::Mission, insert: slug.to_owned(), about: format!("misión · {}", shown(repo)), keys: vec![slug.to_owned()] })
    }

    /// A file, by its path relative to the folder (`/` between its parts). `None` for a path that cannot be inserted as
    /// plain text: a control character or a double quote in it.
    pub(crate) fn file(path: &str) -> Option<Candidate> {
        let path = path.replace('\\', "/");
        if path.is_empty() || path.chars().any(|c| c.is_control() || c == '"') {
            return None;
        }
        Some(Candidate { kind: Kind::File, insert: quote(&path), about: "archivo".to_owned(), keys: vec![path.to_lowercase()] })
    }

    /// How well `typed` (lowercase) matches: a terminal or a mission by the start of one of its keys; a file by the start
    /// of its path (0), the start of its name (1) or anywhere in its path (2). `None`: no match.
    fn rank(&self, typed: &str) -> Option<u8> {
        if self.kind != Kind::File {
            return self.keys.iter().any(|key| key.starts_with(typed)).then_some(0);
        }
        let path = self.keys.first()?;
        let name = path.rsplit('/').next().unwrap_or(path);
        if path.starts_with(typed) {
            Some(0)
        } else if name.starts_with(typed) {
            Some(1)
        } else {
            path.contains(typed).then_some(2)
        }
    }
}

/// The candidates that match `typed` (what follows the `@`, a leading quote ignored, case ignored): terminals, then
/// missions, then files, the better matches of a kind first, at most `MAX_SHOWN`.
pub(crate) fn matching(all: &[Candidate], typed: &str) -> Vec<Candidate> {
    let typed = typed.trim_start_matches('"').to_lowercase();
    let mut found: Vec<(Kind, u8, usize)> = all.iter().enumerate().filter_map(|(i, c)| c.rank(&typed).map(|rank| (c.kind, rank, i))).collect();
    found.sort();
    found.into_iter().take(MAX_SHOWN).map(|(_, _, i)| all[i].clone()).collect()
}

/// The `@` word the cursor ends, if any: where it starts (the byte of its `@`) and what was typed after the `@`. A word
/// is a mention only when its `@` starts it (after a blank or at the start of the input: an e-mail is no mention), the
/// cursor is at its end, and it holds no chip.
pub(crate) fn word_at(input: &str, cursor: usize) -> Option<(usize, &str)> {
    let before = input.get(..cursor)?;
    let start = before.char_indices().rev().find(|(_, c)| c.is_whitespace()).map_or(0, |(i, c)| i + c.len_utf8());
    let word = &before[start..];
    let at_end = input[cursor..].chars().next().is_none_or(char::is_whitespace);
    let typed = word.strip_prefix('@').filter(|_| at_end)?;
    if typed.chars().any(|c| super::keys::chip_index(c).is_some()) {
        return None;
    }
    Some((start, typed))
}

/// The candidates of the loop: `terminals` as (host id, name, program, folder), `missions` as (worktree, repo), then
/// `files`.
pub(crate) fn candidates(terminals: &[(String, Option<String>, String, String)], missions: &[(String, String)], files: &[String]) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = terminals.iter().filter_map(|(id, alias, program, folder)| Candidate::terminal(id, alias.as_deref(), program, folder)).collect();
    for (worktree, repo) in missions {
        if let Some(mission) = Candidate::mission(worktree, repo).filter(|m| !out.iter().any(|c| c.kind == Kind::Mission && c.insert == m.insert)) {
            out.push(mission);
        }
    }
    out.extend(files.iter().filter_map(|path| Candidate::file(path)));
    out
}

/// How a folder's files are listed (`list`; a test hands its own).
pub(crate) type Lister = Arc<dyn Fn(&Path) -> Vec<String> + Send + Sync>;

/// The file lists of the folders mentions were typed in, each listed on a thread of its own.
pub(crate) struct Files {
    slots: HashMap<PathBuf, Slot>,
    lister: Lister,
}

#[derive(Default)]
struct Slot {
    /// The list and when it came in.
    ready: Option<(Arc<Vec<String>>, Instant)>,
    /// A listing that is running.
    loading: Option<Receiver<Vec<String>>>,
}

impl Default for Files {
    fn default() -> Self {
        Self::with_lister(Arc::new(list))
    }
}

impl Files {
    pub(crate) fn with_lister(lister: Lister) -> Self {
        Self { slots: HashMap::new(), lister }
    }

    /// The files of `folder` known now, never waiting: the list kept for it, or an empty one while its first listing
    /// runs (started here, the first time and once the list is `FRESH_FOR` old). True as well when a listing came in
    /// since the last call, so the popup is drawn again.
    pub(crate) fn get(&mut self, folder: &Path) -> (Arc<Vec<String>>, bool) {
        let slot = self.slots.entry(folder.to_path_buf()).or_default();
        let mut arrived = false;
        if let Some(rx) = slot.loading.as_ref() {
            match rx.try_recv() {
                Ok(files) => {
                    slot.ready = Some((Arc::new(files), Instant::now()));
                    slot.loading = None;
                    arrived = true;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => slot.loading = None,
            }
        }
        let stale = slot.ready.as_ref().is_none_or(|(_, at)| at.elapsed() >= FRESH_FOR);
        if stale && slot.loading.is_none() {
            let (tx, rx) = channel();
            let (lister, folder) = (Arc::clone(&self.lister), folder.to_path_buf());
            let started = std::thread::Builder::new().name("aether-mentions".into()).spawn(move || {
                let _ = tx.send(lister(&folder));
            });
            match started {
                Ok(_) => slot.loading = Some(rx),
                // No thread: no files for a while, rather than a try on every key.
                Err(_) => slot.ready = Some((Arc::default(), Instant::now())),
            }
        }
        (slot.ready.as_ref().map(|(files, _)| Arc::clone(files)).unwrap_or_default(), arrived)
    }
}

/// The files of `folder`, relative to it with `/`: `git ls-files` (tracked, and untracked ones git does not ignore)
/// when the folder is in a git repository, else the walk. At most `MAX_FILES`. Blocking: `Files` calls it on its thread.
pub(crate) fn list(folder: &Path) -> Vec<String> {
    git_files(folder).unwrap_or_else(|| walk(folder))
}

/// `git ls-files -z` in `folder`, read until `MAX_FILES` names (then git is stopped). `None` when git is not there or
/// the folder is in no repository.
fn git_files(folder: &Path) -> Option<Vec<String>> {
    let mut command = Command::new("git");
    command
        // A repository's own fsmonitor is a command of its config: listing files never runs it.
        .args(["-c", "core.fsmonitor=false", "ls-files", "-z", "--cached", "--others", "--exclude-standard"])
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Its own hidden console: nothing of git ever reaches the TUI's screen.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().ok()?;
    let mut out = child.stdout.take()?;
    let (mut names, mut pending, mut chunk) = (Vec::new(), Vec::new(), [0u8; 8192]);
    let mut full = false;
    while !full {
        let n = match out.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        pending.extend_from_slice(&chunk[..n]);
        while let Some(end) = pending.iter().position(|b| *b == 0) {
            let name: Vec<u8> = pending.drain(..=end).take(end).collect();
            names.push(String::from_utf8_lossy(&name).into_owned());
            if names.len() >= MAX_FILES {
                full = true;
                break;
            }
        }
    }
    if full {
        let _ = child.kill();
    }
    let status = child.wait().ok()?;
    if !full && !status.success() {
        return None;
    }
    // A name git listed twice (cached and changed) counts once.
    let mut seen = std::collections::HashSet::new();
    names.retain(|name| !name.is_empty() && seen.insert(name.clone()));
    Some(names)
}

/// The files at most `MAX_DEPTH` levels below `folder`, breadth first and by name, never inside `SKIPPED` folders nor
/// through a link; at most `MAX_FILES`.
fn walk(folder: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut queue: VecDeque<(PathBuf, String, usize)> = VecDeque::from([(folder.to_path_buf(), String::new(), 1)]);
    while let Some((dir, prefix, depth)) = queue.pop_front() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let Ok(kind) = entry.file_type() else { continue };
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else { continue };
            let path = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
            if kind.is_dir() {
                if depth < MAX_DEPTH && !SKIPPED.contains(&name.as_str()) {
                    queue.push_back((entry.path(), path, depth + 1));
                }
            } else if kind.is_file() {
                out.push(path);
                if out.len() >= MAX_FILES {
                    return out;
                }
            }
        }
    }
    out
}
