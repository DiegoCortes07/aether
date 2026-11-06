//! The state of the work tree when a turn starts: which files were already changed and their size and modification time,
//! so that what the turn itself changed can be told apart later. Only ever captured for enabled projects.
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use super::git::GitReader;

/// More changed files than this and the list is cut and marked.
pub const MAX_ENTRIES: usize = 2_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    /// The two status letters of git (`.M`, `A.`, `UU`), or `?` for an untracked file.
    pub status: String,
    /// `None` when the path is not a regular file now (deleted, a folder, a link).
    pub size: Option<u64>,
    pub mtime_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Baseline {
    pub entries: Vec<Entry>,
    pub truncated: bool,
    /// Why there is no usable baseline (not a repository, git failed, folder gone).
    pub unavailable: Option<String>,
    /// The commit the work tree was on (`None` before the first commit).
    pub head: Option<String>,
}

/// The `(path, status)` pairs of a `git status --porcelain=v2 -z --no-renames` listing. Unknown records are skipped.
pub fn parse_status(bytes: &[u8]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut skip_next = false;
    for record in bytes.split(|b| *b == 0) {
        if std::mem::take(&mut skip_next) || record.is_empty() {
            continue;
        }
        let text = String::from_utf8_lossy(record);
        let Some((kind, rest)) = text.split_once(' ') else { continue };
        // Fields before the path: ordinary 8, rename or copy 9 (its original path is the next record), unmerged 10.
        let (status, path) = match kind {
            "?" => ("?".to_string(), rest.to_string()),
            "1" | "2" | "u" => {
                let before = match kind { "1" => 7, "2" => 8, _ => 9 };
                let fields: Vec<&str> = rest.splitn(before + 1, ' ').collect();
                if fields.len() != before + 1 { continue; }
                if kind == "2" { skip_next = true; }
                (fields[0].to_string(), fields[before].to_string())
            }
            _ => continue,
        };
        if path.is_empty() {
            continue;
        }
        out.push((path, status));
    }
    out
}

fn unavailable(reason: impl Into<String>) -> Baseline {
    Baseline { unavailable: Some(reason.into()), ..Baseline::default() }
}

/// Size and modification time of a regular file, looked at without following links. `path` is relative to `root`.
fn stat(root: &Path, path: &str) -> (Option<u64>, Option<u64>) {
    let Ok(meta) = std::fs::symlink_metadata(root.join(path)) else { return (None, None) };
    if !meta.is_file() {
        return (None, None);
    }
    let mtime = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64);
    (Some(meta.len()), mtime)
}

/// The baseline of a project folder. A folder that is not there never reaches git, and so does a stop request.
/// Paths are relative to the root of the work tree, which can be above the project folder.
pub fn capture(git: &dyn GitReader, dir: &Path, stop: &AtomicBool) -> Baseline {
    if stop.load(Ordering::SeqCst) {
        return unavailable("la lectura de git fue detenida");
    }
    if !dir.is_dir() {
        return unavailable("la carpeta del proyecto no existe");
    }
    let root = match git.toplevel(dir, stop) {
        Ok(root) => root,
        Err(reason) => return unavailable(reason),
    };
    // The tree first and the head after it: a commit that lands between the two reads then shows as a branch that moved
    // (and its files are listed) instead of a clean tree on an unmoved branch.
    let output = match git.status(dir, stop) {
        Ok(output) => output,
        Err(reason) => return unavailable(reason),
    };
    let head = match git.head(dir, stop) {
        Ok(head) => head,
        Err(reason) => return unavailable(reason),
    };
    let pairs = parse_status(&output.bytes);
    let truncated = output.truncated || pairs.len() > MAX_ENTRIES;
    let entries = pairs
        .into_iter()
        .take(MAX_ENTRIES)
        .map(|(path, status)| {
            let (size, mtime_ms) = stat(&root, &path);
            Entry { path, status, size, mtime_ms }
        })
        .collect();
    Baseline { entries, truncated, unavailable: None, head }
}
