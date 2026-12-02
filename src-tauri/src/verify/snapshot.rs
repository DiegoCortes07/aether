//! A silent snapshot: a copy of the exact set of files of a work tree after a turn, made without touching the tree, the
//! index, the stash or any ref of the user. It only reads (names through git, content through the file system) and writes
//! under a folder of its own. The check runs on the copy, never on the tree the user is editing.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use super::git::GitReader;

/// More files than this is not a project we copy.
pub const MAX_FILES: usize = 20_000;
/// More bytes than this is not a project we copy.
pub const MAX_BYTES: u64 = 512 * 1024 * 1024;
/// A file that changes while it is copied is tried once more.
const ATTEMPTS: usize = 2;
const TOO_BIG: &str = "el proyecto es demasiado grande para copiarlo";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub max_files: usize,
    pub max_bytes: u64,
}

impl Default for Limits {
    fn default() -> Limits { Limits { max_files: MAX_FILES, max_bytes: MAX_BYTES } }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// The folder holding the copy; the layout of the work tree is kept under it.
    pub root: PathBuf,
    /// Where the project folder sits inside the work tree (`packages/app/`), empty when it is the root.
    pub project_rel: String,
    pub files: usize,
    pub bytes: u64,
    /// Files git lists that no longer exist (deleted in the tree).
    pub deleted: usize,
    /// What was left out on purpose: links and junctions, submodules and nested repositories.
    pub notes: Vec<String>,
    /// Files that could not be copied. A snapshot with errors is partial, never complete.
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Ready(Snapshot),
    /// Some files could not be copied: whatever runs on it can never give a clean verdict.
    Partial(Snapshot),
    /// A file kept changing while it was copied, even after a retry.
    Unstable,
    Unavailable(String),
}

impl Snapshot {
    /// Deletes the copy.
    pub fn discard(self) {
        remove_tree(&self.root);
    }
}

/// Deletes a folder tree and says whether it is gone. A process that was just killed can keep holding its working folder for a
/// moment, so a refusal is retried for a bounded time before giving up (the startup sweep removes whatever is left).
pub fn remove_tree(path: &Path) -> bool {
    for attempt in 0..REMOVE_ATTEMPTS {
        if std::fs::remove_dir_all(path).is_ok() || !path.exists() {
            return true;
        }
        if attempt + 1 < REMOVE_ATTEMPTS {
            std::thread::sleep(std::time::Duration::from_millis(REMOVE_PAUSE_MS));
        }
    }
    false
}

const REMOVE_ATTEMPTS: u32 = 30;
const REMOVE_PAUSE_MS: u64 = 100;

/// A path built from the components of a relative name with forward slashes, refusing anything that could leave the root.
fn join_rel(root: &Path, rel: &str) -> Option<PathBuf> {
    let mut out = root.to_path_buf();
    for part in rel.split('/') {
        if part.is_empty() || part == "." || part == ".." || part.contains(':') || part.contains('\\') {
            return None;
        }
        out.push(part);
    }
    Some(out)
}

#[cfg(windows)]
fn is_link(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const REPARSE_POINT: u32 = 0x400; // symlinks, junctions and every other reparse point
    meta.file_type().is_symlink() || meta.file_attributes() & REPARSE_POINT != 0
}
#[cfg(not(windows))]
fn is_link(meta: &std::fs::Metadata) -> bool { meta.file_type().is_symlink() }

/// `(size, modification time)` of a file, the way two looks are compared.
fn signature(meta: &std::fs::Metadata) -> (u64, Option<std::time::SystemTime>) { (meta.len(), meta.modified().ok()) }

/// The folders of a path, without separators' differences; lowercased on Windows, to compare places on a case-insensitive
/// disk (on Unix case tells two folders apart).
fn components(p: &Path) -> Vec<String> {
    let fold = |text: String| if cfg!(windows) { text.to_lowercase() } else { text };
    p.components().map(|c| fold(c.as_os_str().to_string_lossy().into_owned())).filter(|c| c != "\\" && c != "/").collect()
}

/// The path with its longest existing part resolved (links and `..` included) and the rest appended as written.
fn resolve(p: &Path) -> PathBuf {
    let mut existing = p.to_path_buf();
    let mut tail = Vec::new();
    while !existing.exists() {
        match existing.file_name().map(|n| n.to_os_string()) {
            Some(name) => { tail.push(name); existing.pop(); }
            None => break,
        }
    }
    let mut out = std::fs::canonicalize(&existing).unwrap_or(existing);
    for name in tail.into_iter().rev() { out.push(name); }
    out
}

fn starts_with(path: &[String], base: &[String]) -> bool { path.len() >= base.len() && path[..base.len()] == *base }

pub fn take(git: &dyn GitReader, project: &Path, dest: &Path, stop: &AtomicBool) -> Outcome {
    take_with(git, project, dest, Limits::default(), stop, &|_, _| {})
}

fn unavailable(why: impl Into<String>) -> Outcome { Outcome::Unavailable(why.into()) }

/// `hook(path, attempt)` runs after a file was measured and before it is copied: it exists so that tests can change a file
/// in the middle of the copy.
pub(crate) fn take_with(git: &dyn GitReader, project: &Path, dest: &Path, limits: Limits, stop: &AtomicBool, hook: &dyn Fn(&Path, usize)) -> Outcome {
    if stop.load(Ordering::SeqCst) {
        return unavailable("la copia fue detenida");
    }
    if !project.is_dir() {
        return unavailable("la carpeta del proyecto no existe");
    }
    let top = match git.toplevel(project, stop) {
        Ok(top) => top,
        Err(why) => return unavailable(why),
    };
    let project_rel = match git.prefix(project, stop) {
        Ok(rel) => rel,
        Err(why) => return unavailable(why),
    };
    // The copy goes outside the tree it copies and never around it.
    let (top_parts, dest_parts) = (components(&resolve(&top)), components(&resolve(dest)));
    if starts_with(&dest_parts, &top_parts) || starts_with(&top_parts, &dest_parts) {
        return unavailable("el destino de la copia no puede estar dentro ni alrededor del proyecto");
    }
    if dest.exists() {
        let empty = std::fs::read_dir(dest).map(|mut d| d.next().is_none()).unwrap_or(false);
        if !empty {
            return unavailable("el destino de la copia ya existe y no está vacío");
        }
    }
    let list = match git.list_files(&top, stop) {
        Ok(list) => list,
        Err(why) => return unavailable(why),
    };
    if list.truncated {
        return unavailable(TOO_BIG);
    }
    let names: Vec<String> = list.bytes.split(|b| *b == 0).filter(|r| !r.is_empty()).map(|r| String::from_utf8_lossy(r).into_owned()).collect();
    if names.len() > limits.max_files.saturating_mul(4) {
        return unavailable(TOO_BIG);
    }

    // First look: decide what is copied, without writing anything.
    let mut to_copy: Vec<(String, PathBuf)> = Vec::new();
    let (mut deleted, mut bytes) = (0usize, 0u64);
    let mut notes: Vec<String> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    let mut folders: HashMap<String, bool> = HashMap::new(); // folder (relative) -> it is a link
    for name in &names {
        if stop.load(Ordering::SeqCst) {
            return unavailable("la copia fue detenida");
        }
        let rel = name.trim_end_matches('/');
        let Some(src) = join_rel(&top, rel) else {
            errors.push(format!("{name}: nombre no válido"));
            continue;
        };
        // Nothing behind a link or a junction, at any level above the file.
        let mut linked = None;
        let parts: Vec<&str> = rel.split('/').collect();
        for depth in 1..parts.len() {
            let dir_rel = parts[..depth].join("/");
            let is_linked = *folders.entry(dir_rel.clone()).or_insert_with(|| {
                join_rel(&top, &dir_rel).and_then(|d| std::fs::symlink_metadata(d).ok()).is_some_and(|m| is_link(&m))
            });
            if is_linked { linked = Some(dir_rel); break; }
        }
        if let Some(dir_rel) = linked {
            let note = format!("enlace o unión omitido: {dir_rel}");
            if !notes.contains(&note) { notes.push(note); }
            continue;
        }
        let meta = match std::fs::symlink_metadata(&src) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => { deleted += 1; continue; }
            Err(e) => { errors.push(format!("{rel}: {}", e.kind())); continue; }
        };
        if is_link(&meta) {
            notes.push(format!("enlace o unión omitido: {rel}"));
        } else if meta.is_dir() {
            notes.push(format!("carpeta omitida (submódulo o repositorio anidado): {name}"));
        } else if meta.is_file() {
            if to_copy.len() + 1 > limits.max_files || bytes.saturating_add(meta.len()) > limits.max_bytes {
                return unavailable(TOO_BIG);
            }
            bytes += meta.len();
            to_copy.push((rel.to_string(), src));
        }
    }

    // Second look: copy, file by file, checking each one did not move under our hands.
    if let Err(e) = std::fs::create_dir_all(dest) {
        return unavailable(format!("no se pudo crear la carpeta de la copia ({})", e.kind()));
    }
    let clean_up = || { let _ = std::fs::remove_dir_all(dest); };
    let (mut files, mut copied_bytes) = (0usize, 0u64);
    // What was copied and how it looked, to look again at the end.
    let mut copied: Vec<(PathBuf, (u64, Option<std::time::SystemTime>))> = Vec::new();
    let canonical_top = components(&resolve(&top));
    for (rel, src) in &to_copy {
        if stop.load(Ordering::SeqCst) {
            clean_up();
            return unavailable("la copia fue detenida");
        }
        let Some(dst) = join_rel(dest, rel) else { continue };
        let mut stable = false;
        let mut failed = false;
        for attempt in 0..ATTEMPTS {
            let Ok(first) = std::fs::symlink_metadata(src) else {
                errors.push(format!("{rel}: ya no está o no se pudo medir"));
                failed = true;
                break;
            };
            hook(src, attempt);
            if let Some(parent) = dst.parent() {
                if let Err(e) = std::fs::create_dir_all(parent) {
                    errors.push(format!("{rel}: {}", e.kind()));
                    failed = true;
                    break;
                }
            }
            if let Err(e) = std::fs::copy(src, &dst) {
                errors.push(format!("{rel}: {}", e.kind()));
                failed = true;
                break;
            }
            // A folder above the file may have become a link or a junction since the first look: what was read must
            // still be inside the tree.
            if !std::fs::canonicalize(src).is_ok_and(|real| starts_with(&components(&real), &canonical_top)) {
                let _ = std::fs::remove_file(&dst);
                errors.push(format!("{rel}: salió del árbol durante la copia"));
                failed = true;
                break;
            }
            match std::fs::symlink_metadata(src) {
                Ok(second) if signature(&first) == signature(&second) => {
                    files += 1;
                    copied_bytes += second.len();
                    copied.push((src.clone(), signature(&second)));
                    stable = true;
                    break;
                }
                _ => {}
            }
        }
        if failed { continue; }
        if !stable {
            clean_up();
            return Outcome::Unstable;
        }
    }
    // A point-in-time copy only if nothing copied earlier moved while the later files were being copied.
    if copied.iter().any(|(src, before)| std::fs::symlink_metadata(src).map(|m| signature(&m)).ok().as_ref() != Some(before)) {
        clean_up();
        return Outcome::Unstable;
    }
    let snapshot = Snapshot { root: dest.to_path_buf(), project_rel, files, bytes: copied_bytes, deleted, notes, errors };
    if snapshot.errors.is_empty() { Outcome::Ready(snapshot) } else { Outcome::Partial(snapshot) }
}
