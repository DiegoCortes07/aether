//! What AETHER writes is copied first, so `/undo` brings a whole request back, all its files or none (§4.4, §2).

use super::{patch, paths, ImpactLedger};
use crate::aether::{refusal::Because, workspace::{protect_existing_directory, real_path, Runner}};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// What one request may change, in all its projects together. It is the limit of the interactive chat.
pub(crate) const MAX_FILES_PER_TURN: usize = 200;
pub(crate) const MAX_BYTES_PER_TURN: u64 = 20 * 1024 * 1024;
pub(crate) const MAX_TURNS_KEPT: usize = 20;
const MAX_MANIFEST: u64 = 256 * 1024;
/// Paths given to Git in one call: a command line has a limit too.
const BATCH: usize = 40;

const INVALID: &str = "checkpoint inválido";

/// One file of a request: its state before the first change and after the last one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ManifestEntry {
    pub path: String,
    pub backup: String,
    pub hash_before: String,
    pub hash_after: String,
    /// There was no file before.
    #[serde(default)]
    pub created: bool,
    /// There is none after.
    #[serde(default)]
    pub deleted: bool,
    /// It had changes of the user's that are in no commit: the copy keeps their version.
    #[serde(default)]
    pub yours: bool,
    /// Its permissions, so a deleted script comes back as it was.
    #[serde(default)]
    pub mode: Option<u32>,
}

impl ManifestEntry {
    fn before(&self) -> Option<&str> { (!self.created).then_some(self.hash_before.as_str()) }
    fn after(&self) -> Option<&str> { (!self.deleted).then_some(self.hash_after.as_str()) }
}

/// What a request changed in one project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Manifest {
    pub turn_id: i64,
    pub project: String,
    pub files: Vec<ManifestEntry>,
    /// The folders it created, the outer ones first: `/undo` removes them when nothing is left in them.
    #[serde(default)]
    pub dirs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RestoreOutcome {
    NoCheckpoint,
    Restored(Vec<PathBuf>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RestoreError {
    ExternallyModified(Vec<PathBuf>),
    Io(String),
}

/// What is about to happen to one file. `None` in `before` or `after`: there is no file then.
pub(crate) struct Change<'a> {
    pub path: &'a Path,
    pub before: Option<(&'a [u8], String)>,
    pub after: Option<String>,
    pub yours: bool,
    pub mode: Option<u32>,
}

/// What `record` wrote, to take it back when the change could not be made.
pub(crate) struct Noted {
    dir: PathBuf,
    previous: Option<Manifest>,
    copies: Vec<PathBuf>,
    superseded: Vec<PathBuf>,
}

/// A file AETHER changed, still exactly as it left it and in no commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pending {
    pub path: PathBuf,
    before: Option<String>,
    after: Option<String>,
    /// The user had changes in it before AETHER did, so it is never only AETHER's.
    pub yours: bool,
    /// It is new and somebody added it to Git.
    pub staged: bool,
    /// The last request that changed it.
    pub turn: i64,
    copy: PathBuf,
    mode: Option<u32>,
}

impl Pending {
    fn of(entry: &ManifestEntry, record: &Record) -> Self {
        Self { path: PathBuf::from(&entry.path), before: entry.before().map(str::to_owned), after: entry.after().map(str::to_owned),
            yours: entry.yours, staged: false, turn: record.manifest.turn_id, copy: record.dir.join(&entry.backup), mode: entry.mode }
    }

    pub(crate) fn created(&self) -> bool { self.before.is_none() }
    pub(crate) fn gone(&self) -> bool { self.after.is_none() }

    /// The file before AETHER touched it. Empty for a new one.
    pub(crate) fn copy_text(&self) -> Result<String, String> {
        if self.created() { return Ok(String::new()); }
        std::fs::read_to_string(&self.copy).map_err(|_| "la copia de un archivo no está disponible".into())
    }

    fn now_text(&self, project: &Path) -> Result<String, String> {
        if self.gone() { return Ok(String::new()); }
        std::fs::read_to_string(project.join(&self.path)).map_err(|_| "archivo de checkpoint no disponible".into())
    }

    /// Lines removed and added since the copy.
    pub(crate) fn changed_lines(&self, project: &Path) -> Result<usize, String> {
        let (before, after) = (self.copy_text()?, self.now_text(project)?);
        let changed = patch::count_changed_lines_between(strip_bom(&before), strip_bom(&after));
        Ok(if self.created() || self.gone() { changed.max(1) } else { changed })
    }
}

/// Everything of AETHER's that is open in a project.
struct Open {
    files: Vec<Pending>,
    /// Another file of AETHER's is uncommitted, but somebody changed it afterwards.
    stale: bool,
    dirs: Vec<String>,
}

/// The pending changes a delegation puts back, all of them or none, before another agent starts.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct DelegationCheckpoint {
    pub files: Vec<Pending>,
    dirs: Vec<String>,
    root: PathBuf,
}

const CHANGED: &str = "changed_since_proposal: el archivo del checkpoint cambió";

impl DelegationCheckpoint {
    /// The files, as a sentence has them: «a.rs», «a.rs y 2 más».
    pub fn named(&self) -> String {
        let first = self.files.first().map(|file| shown_path(&file.path)).unwrap_or_default();
        match self.files.len() { 0 | 1 => first, n => format!("{first} y {} más", n - 1) }
    }

    /// Nothing moved, and what would come back is what the commit has: an index of the user's own is never lost.
    fn ready(&self, runner: &dyn Runner, project: &Path) -> Result<(), String> {
        if let Some(file) = self.files.iter().find(|file| file.staged) { return Err(staged(&shown_path(&file.path))); }
        self.unchanged(runner, project)?;
        // Over changes of the user's there is no commit to compare with: their own version comes back.
        for file in self.files.iter().filter(|file| !file.yours) {
            let Some(before) = &file.before else { continue };
            let path = norm_rel_key(&file.path);
            let args = ["diff", "--cached", "--quiet", "--", &path].map(str::to_owned);
            if runner.run("git", &args, project)?.0 != 0 { return Err(staged(&path)); }
            let (code, baseline) = runner.run("git", &["rev-parse".into(), "--verify".into(), format!(":{path}")], project)?;
            if code != 0 || !same_blob(runner, project, before, baseline.trim(), || file.copy_text())? { return Err(CHANGED.into()); }
        }
        Ok(())
    }

    fn unchanged(&self, runner: &dyn Runner, project: &Path) -> Result<Vec<Step>, String> {
        way_back(runner, &self.root, project, &self.files, false).map_err(|why| match why {
            RestoreError::ExternallyModified(_) => CHANGED.to_owned(),
            RestoreError::Io(why) => why,
        })
    }

    pub fn restore(&self, runner: &dyn Runner, project: &Path) -> Result<(), String> {
        self.ready(runner, project)?;
        apply(&self.unchanged(runner, project)?)?;
        drop_empty(project, &self.dirs);
        Ok(())
    }

    pub fn diff(&self, runner: &dyn Runner, project: &Path) -> Result<(String, usize), String> {
        self.ready(runner, project)?;
        self.read_diff(project)
    }

    fn read_diff(&self, project: &Path) -> Result<(String, usize), String> {
        // With several, what they are goes first: whoever shows this may cut the rest.
        let mut all = if self.files.len() < 2 { String::new() } else {
            self.files.iter().map(|file| format!("{} {}\n", if file.created() { 'A' } else if file.gone() { 'D' } else { 'M' }, shown_path(&file.path))).collect::<String>() + "\n"
        };
        let mut lines = 0;
        for file in &self.files {
            let (before, after) = (file.copy_text()?, file.now_text(project)?);
            let (diff, changed) = patch::whole_diff(&file.path, (!file.created()).then_some(&*before), (!file.gone()).then_some(&*after));
            all.push_str(&patch::shown(&diff));
            lines += changed;
        }
        Ok((all, lines))
    }
}

fn staged(path: &str) -> String {
    format!("changed_since_proposal: el cambio pendiente de AETHER en {path} ya está preparado en Git; confírmalo en un commit o quítalo del índice, y vuelve a pedir la delegación")
}

/// Whether the blob `oid` is the content with the hash `raw`. Git may keep LF while the copy has the exact bytes of the
/// checkout: only that known difference is allowed for, without running any filter.
fn same_blob(runner: &dyn Runner, project: &Path, raw: &str, oid: &str, text: impl FnOnce() -> Result<String, String>) -> Result<bool, String> {
    if raw == oid { return Ok(true); }
    let text = text()?;
    if !text.contains("\r\n") { return Ok(false); }
    let args = ["cat-file", "blob", oid].map(str::to_owned);
    Ok(runner.run_long("git", &args, project).is_ok_and(|(code, blob)| code == 0 && blob == text.replace("\r\n", "\n")))
}

fn shown_path(path: &Path) -> String { path.to_string_lossy().replace('\\', "/") }

/// What one file is now and what it goes back to. `None`: no file.
struct Step {
    /// The project by its real path, and the file in it.
    project: PathBuf,
    rel: PathBuf,
    now: Option<Vec<u8>>,
    then: Option<Vec<u8>>,
    mode: Option<u32>,
}

impl Step {
    /// The whole file changes at once or not at all, and only if it still is what was read.
    fn put(&self, from: Option<&[u8]>, to: Option<&[u8]>) -> Result<(), String> {
        let target = self.project.join(&self.rel);
        let parent = target.parent().ok_or("ruta sin carpeta")?;
        let moved = || format!("{} cambió mientras lo deshacía", shown_path(&self.rel));
        let still = |from: &[u8]| std::fs::read(&target).ok().filter(|now| now == from).map(|_| ()).ok_or_else(moved);
        match (from, to) {
            (Some(from), Some(to)) => {
                let _pin = protect_existing_directory(parent)?;
                patch::write_atomic_when(&target, to, |_| still(from))
            }
            (Some(from), None) => {
                let _pin = protect_existing_directory(parent)?;
                still(from)?;
                std::fs::remove_file(&target).map_err(|e| format!("no se pudo quitar {}: {e}", shown_path(&self.rel)))
            }
            (None, Some(to)) => {
                let place = paths::new_place(&self.project, &self.rel).map_err(|_| moved())?;
                let made = create_dirs(&self.project, &place.missing)?;
                let done = (|| {
                    let _pin = protect_existing_directory(parent)?;
                    patch::create_new(&target, to)?;
                    patch::set_mode(&target, self.mode)
                })();
                if done.is_err() { drop_empty(&self.project, &made); }
                done
            }
            (None, None) => Ok(()),
        }
    }
}

/// Takes every step, or leaves everything as it was. Each file is written whole, so a cut in the middle leaves some of them
/// back and the others not yet, and asking for it again finishes.
fn apply(steps: &[Step]) -> Result<(), String> {
    for (at, step) in steps.iter().enumerate() {
        let Err(why) = step.put(step.now.as_deref(), step.then.as_deref()) else { continue };
        let stuck: Vec<String> = steps[..at].iter().rev()
            .filter(|done| done.put(done.then.as_deref(), done.now.as_deref()).is_err()).map(|done| shown_path(&done.rel)).collect();
        return Err(if stuck.is_empty() { format!("{why}; no cambié ningún archivo") }
            else { format!("{why}; estos ya volvieron y los demás no: {}. Repite /undo para terminar", stuck.join(", ")) });
    }
    Ok(())
}

/// How each of `files` goes back. Refused whole when one is not as AETHER left it. `finish`: one that already is as it was
/// before counts as done, so what was cut in the middle can be ended.
fn way_back(runner: &dyn Runner, store: &Path, project: &Path, files: &[Pending], finish: bool) -> Result<Vec<Step>, RestoreError> {
    let io = RestoreError::Io;
    let root = real_path(project).map_err(io)?;
    let files: Vec<&Pending> = files.iter().filter(|file| file.before != file.after).collect();
    let mut changed = BTreeSet::new();
    // The bytes are read before the hashes: what changes in between is seen now or when it is written.
    let mut now: Vec<Option<Vec<u8>>> = Vec::with_capacity(files.len());
    for file in &files {
        now.push(match std::fs::symlink_metadata(root.join(&file.path)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Ok(meta) if meta.is_file() && meta.len() <= 2 * MAX_BYTES_PER_TURN && in_place(project, &file.path) => std::fs::read(root.join(&file.path)).ok(),
            _ => { changed.insert(file.path.clone()); None }
        });
    }
    let here: Vec<PathBuf> = files.iter().zip(&now).filter(|(_, now)| now.is_some()).map(|(file, _)| file.path.clone()).collect();
    let mut hashes = hash_files(runner, project, &here).map_err(io)?.into_iter();
    let hashes: Vec<Option<String>> = now.iter().map(|now| now.as_ref().and_then(|_| hashes.next())).collect();
    let mut steps = Vec::new();
    let mut made = Vec::new();
    let mut copies = Vec::new();
    for ((file, now), hash) in files.iter().zip(now).zip(hashes) {
        if changed.contains(&file.path) || (finish && hash == file.before) { continue; }
        if hash != file.after || (now.is_none() && paths::new_place(project, &file.path).is_err()) {
            changed.insert(file.path.clone());
            continue;
        }
        if file.created() { made.push(file.path.clone()); } else { copies.push(*file); }
        steps.push(Step { project: root.clone(), rel: file.path.clone(), now, then: None, mode: file.mode });
    }
    // One that Git already tracks is not only AETHER's to remove.
    let tracked = tracked(runner, project, &made).ok_or_else(|| io("no se pudo comprobar en Git qué archivos son nuevos".into()))?;
    changed.extend(made.into_iter().filter(|path| has_path(&tracked, path)));
    if !changed.is_empty() { return Err(RestoreError::ExternallyModified(changed.into_iter().collect())); }
    let sources: Vec<PathBuf> = copies.iter().map(|file| file.copy.clone()).collect();
    let store = store.canonicalize().map_err(|_| io("base de checkpoints no disponible".into()))?;
    let broken = || io("backup de checkpoint inválido".into());
    if sources.iter().any(|copy| !std::fs::symlink_metadata(copy).is_ok_and(|m| m.is_file() && m.len() <= MAX_BYTES_PER_TURN)
        || !std::fs::canonicalize(copy).is_ok_and(|real| real.starts_with(&store))) { return Err(broken()); }
    let hashes = hash_files(runner, project, &sources).map_err(io)?;
    for (file, hash) in copies.iter().zip(hashes) {
        if file.before.as_ref() != Some(&hash) { return Err(broken()); }
        let bytes = std::fs::read(&file.copy).map_err(|_| broken())?;
        if let Some(step) = steps.iter_mut().find(|step| step.rel == file.path) { step.then = Some(bytes); }
    }
    Ok(steps)
}

/// A plain file that is where its path says: a folder that became a link leads somewhere else.
fn in_place(project: &Path, rel: &Path) -> bool {
    rel.components().all(|c| matches!(c, Component::Normal(_)))
        && paths::validate_existing_file_with_rel(project, rel).is_ok_and(|(_, inside)| paths::same_rel_path(&inside, rel))
}

fn has_path(list: &[PathBuf], path: &Path) -> bool { list.iter().any(|one| paths::same_rel_path(one, path)) }

/// Creates `missing` (from `paths::new_place`), the outer one first. Returns them; none stays when one fails.
pub(crate) fn create_dirs(project: &Path, missing: &[PathBuf]) -> Result<Vec<String>, String> {
    let root = real_path(project)?;
    let mut made = Vec::new();
    for rel in missing {
        let dir = root.join(rel);
        let done = dir.parent().ok_or_else(|| "ruta sin carpeta".to_owned()).and_then(protect_existing_directory)
            .and_then(|_pin| std::fs::create_dir(&dir).map_err(|e| format!("no se pudo crear la carpeta {}: {e}", shown_path(rel))));
        if let Err(why) = done { drop_empty(project, &made); return Err(why); }
        made.push(norm_rel_key(rel));
    }
    Ok(made)
}

/// Removes those of `dirs` (the outer ones first) that nothing is left in. Never through a link.
pub(crate) fn drop_empty(project: &Path, dirs: &[String]) {
    let Ok(root) = real_path(project) else { return };
    for rel in dirs.iter().rev().filter(|rel| Path::new(rel).components().all(|c| matches!(c, Component::Normal(_)))) {
        let dir = root.join(rel);
        let Some(Ok(_pin)) = dir.parent().map(protect_existing_directory) else { continue };
        if std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink()) { let _ = std::fs::remove_dir(&dir); }
    }
}

/// Git's hash of each file as it is on disk, in their order.
pub(crate) fn hash_files(runner: &dyn Runner, project: &Path, files: &[PathBuf]) -> Result<Vec<String>, String> {
    let mut hashes = Vec::with_capacity(files.len());
    for some in files.chunks(BATCH) {
        let mut args = vec!["hash-object".to_owned(), "--no-filters".to_owned(), "--".to_owned()];
        args.extend(some.iter().map(|file| plain_path(file)));
        let (code, out) = runner.run("git", &args, project)?;
        if code != 0 { return Err(format!("git hash-object falló (código {code}): {}", out.trim())); }
        let found: Vec<&str> = out.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
        if let Some(bad) = found.iter().find(|hash| !hash.chars().all(|c| c.is_ascii_hexdigit())) { return Err(format!("hash inválido de git hash-object: {bad}")); }
        if found.len() != some.len() { return Err("hash inválido de git hash-object: falta alguno".into()); }
        hashes.extend(found.into_iter().map(str::to_owned));
    }
    Ok(hashes)
}

/// Git for Windows rejects verbatim `\\?\C:\...` prefixes produced by `fs::canonicalize`.
fn plain_path(file: &Path) -> String {
    let raw = file.to_string_lossy();
    raw.strip_prefix("\\\\?\\").filter(|rest| rest.as_bytes().get(1) == Some(&b':')).unwrap_or(&raw).to_owned()
}

pub(crate) fn hash_file(runner: &dyn Runner, project: &Path, file: &Path) -> Result<String, String> {
    hash_files(runner, project, &[file.to_path_buf()])?.pop().ok_or_else(|| "hash inválido de git hash-object".to_owned())
}

pub(crate) fn hash_bytes(runner: &dyn Runner, project: &Path, bytes: &[u8]) -> Result<String, String> {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    #[cfg(not(test))]
    let scratch = std::env::temp_dir();
    #[cfg(test)]
    let scratch = {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/aether-autonomy-tests");
        std::fs::create_dir_all(&path).map_err(|_| "no se pudo preparar directorio temporal para hash")?;
        path
    };
    let tmp_path = scratch.join(format!("aether-hash-{}-{seq}-{}.tmp", std::process::id(), uuid::Uuid::new_v4()));
    std::fs::write(&tmp_path, bytes)
        .map_err(|e| format!("no se pudo escribir archivo temporal para hash: {e}"))?;
    let res = hash_file(runner, project, &tmp_path);
    let _ = std::fs::remove_file(&tmp_path);
    res
}

fn sanitize_segment(seg: &str) -> Result<&str, String> {
    if seg.is_empty()
        || seg == "."
        || seg == ".."
        || seg.contains(['/', '\\', ':', '\0'])
    {
        return Err("identificador de conversación inválido para checkpoint".to_owned());
    }
    Ok(seg)
}

fn norm_rel_key(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn strip_bom(s: &str) -> &str {
    s.strip_prefix('\u{FEFF}').unwrap_or(s)
}

/// What a request noted of one project, and the folder with its copies.
struct Record {
    dir: PathBuf,
    manifest: Manifest,
}

impl Record {
    fn is_of(&self, project: &Path) -> bool { paths::same_rel_path(Path::new(&self.manifest.project), project) }
}

/// The limit of a request, over all its projects, and that nobody touched a file between two changes of it.
fn admit(records: &[Record], project: &Path, changes: &[Change<'_>], command: Option<(&dyn Runner, &[(PathBuf, String)])>) -> Result<(), (Because, String)> {
    let mut files: usize = records.iter().map(|r| r.manifest.files.len()).sum();
    let mut bytes: u64 = records.iter().flat_map(|r| r.manifest.files.iter().map(|f| r.dir.join(&f.backup)))
        .map(|copy| std::fs::metadata(copy).map_or(0, |m| m.len())).sum();
    for change in changes {
        let rel = paths::relative_to_project(project, change.path);
        let before = change.before.as_ref().map(|(_, hash)| hash.as_str());
        match records.iter().filter(|r| r.is_of(project)).flat_map(|r| &r.manifest.files).find(|e| paths::same_rel_path(Path::new(&e.path), rel)) {
            Some(entry) if entry.after() == before => {}
            Some(entry) if command.is_some_and(|(runner, paths)| paths.iter().any(|(path, hash)| paths::same_rel_path(path, rel)
                && before == Some(hash.as_str()) && hash_file(runner, project, rel).is_ok_and(|current| current == *hash))) => {
                let old_bytes = records.iter().find(|record| record.is_of(project))
                    .map(|record| std::fs::metadata(record.dir.join(&entry.backup)).map_or(0, |metadata| metadata.len())).unwrap_or(0);
                let new_bytes = change.before.as_ref().map_or(0, |(content, _)| content.len() as u64);
                bytes = bytes.saturating_sub(old_bytes).saturating_add(new_bytes);
            }
            Some(_) => return Err((Because::State, format!("{} cambió después de lo que le hice en esta misma petición y /undo no podría devolver las dos versiones: que el usuario pida este cambio en un mensaje nuevo", shown_path(rel)))),
            None => {
                files += 1;
                bytes = bytes.saturating_add(change.before.as_ref().map_or(0, |(content, _)| content.len() as u64));
            }
        }
    }
    let way_on = "es lo que /undo puede devolver; cuenta lo que ya cambiaste y sigue cuando el usuario escriba, que es otra petición";
    if files > MAX_FILES_PER_TURN { return Err((Because::Limit, format!("el checkpoint excede el límite de {MAX_FILES_PER_TURN} archivos por petición: {way_on}"))); }
    if bytes > MAX_BYTES_PER_TURN {
        return Err((Because::Limit, format!("el checkpoint excede el límite de {} MiB por petición: {way_on}", MAX_BYTES_PER_TURN / (1024 * 1024))));
    }
    Ok(())
}

fn next_backup_name(dir: &Path, file_index: usize) -> Result<String, String> {
    if !std::fs::symlink_metadata(dir).is_ok_and(|metadata| metadata.is_dir() && !metadata.file_type().is_symlink()) {
        return Err("checkpoint no disponible".into());
    }
    for boundary in 0..MAX_FILES_PER_TURN {
        let name = format!("file_{file_index}_boundary_{boundary}.bak");
        match std::fs::symlink_metadata(dir.join(&name)) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(name),
            Ok(_) => continue,
            Err(_) => return Err("checkpoint no disponible".into()),
        }
    }
    Err("demasiados límites de undo para este archivo".into())
}

/// The records of a request: its first project in the folder of the turn, as always, and the others in `p1`, `p2`…
fn records_of(turn: i64, dir: &Path) -> Result<Vec<Record>, String> {
    let mut found = Vec::new();
    for n in 0..=MAX_FILES_PER_TURN {
        let dir = if n == 0 { dir.to_path_buf() } else { dir.join(format!("p{n}")) };
        let path = dir.join("manifest.json");
        match std::fs::symlink_metadata(&path) {
            // Nothing is changed before its note is written: a folder without one has nothing to bring back.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(_) => return Err("checkpoint no disponible".into()),
            Ok(meta) if !meta.is_file() || meta.len() > MAX_MANIFEST => return Err(INVALID.into()),
            Ok(_) => {}
        }
        let raw = std::fs::read_to_string(&path).map_err(|_| "checkpoint no disponible")?;
        let manifest: Manifest = serde_json::from_str(&raw).map_err(|_| INVALID)?;
        if manifest.turn_id != turn || manifest.files.iter().any(|file| sanitize_segment(&file.backup).is_err()) { return Err(INVALID.into()); }
        found.push(Record { dir, manifest });
    }
    Ok(found)
}

#[derive(Debug, Clone)]
pub(crate) struct CheckpointStore {
    root: PathBuf,
    /// One change at a time: its note, its copies and the file go together.
    writing: Arc<Mutex<()>>,
}

impl CheckpointStore {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self { root, writing: Arc::default() }
    }

    pub(crate) fn default_system() -> Option<Self> {
        let base = crate::verify::runtime::default_base()?;
        Some(Self::new(base.join("aether").join("checkpoints")))
    }

    /// Held from the last look at a file until it is written.
    pub(crate) fn writing(&self) -> MutexGuard<'_, ()> { self.writing.lock().unwrap_or_else(|e| e.into_inner()) }

    fn turn_dir(&self, conversation: &str, turn_id: i64) -> Result<PathBuf, String> {
        let conv = sanitize_segment(conversation)?;
        if turn_id < 0 {
            return Err("turn_id inválido para checkpoint".to_owned());
        }
        Ok(self.root.join(conv).join(turn_id.to_string()))
    }

    /// The requests of a conversation that have a record, oldest first.
    fn turns(&self, conversation: &str) -> Result<Vec<(i64, PathBuf)>, String> {
        const WHY: &str = "no se pudieron comprobar los checkpoints";
        let entries = match std::fs::read_dir(self.root.join(sanitize_segment(conversation)?)) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(_) => return Err(WHY.into()),
        };
        let mut turns = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|_| WHY)?;
            let Some(id) = entry.file_name().to_str().and_then(|name| name.parse::<i64>().ok()) else { continue };
            if entry.file_type().map_err(|_| WHY)?.is_dir() { turns.push((id, entry.path())); }
        }
        turns.sort_by_key(|(id, _)| *id);
        Ok(turns)
    }

    /// Whether `/undo` could bring all of `changes` back with the rest of the request.
    pub(in crate::aether) fn fits(&self, project: &Path, conversation: &str, turn_id: i64, changes: &[Change<'_>],
        command: Option<(&dyn Runner, &[(PathBuf, String)])>) -> Result<(), (Because, String)> {
        let records = self.turn_dir(conversation, turn_id).and_then(|dir| records_of(turn_id, &dir)).map_err(|why| (Because::State, why))?;
        admit(&records, project, changes, command)
    }

    /// Notes what is about to change in `project` and keeps the copies, before anything is written. All of `changes` or none.
    /// `dirs`: the folders that will be created for them.
    pub(crate) fn record(&self, project: &Path, conversation: &str, turn_id: i64, changes: &[Change<'_>], dirs: &[PathBuf]) -> Result<Noted, String> {
        self.record_inner(project, conversation, turn_id, changes, dirs, None)
    }

    /// Starts a new edit undo boundary only for paths whose current bytes still match the command fingerprint.
    pub(crate) fn record_after_command(
        &self, runner: &dyn Runner, project: &Path, conversation: &str, turn_id: i64, changes: &[Change<'_>], dirs: &[PathBuf],
        command_paths: &[(PathBuf, String)],
    ) -> Result<Noted, String> {
        self.record_inner(project, conversation, turn_id, changes, dirs, Some((runner, command_paths)))
    }

    fn record_inner(
        &self, project: &Path, conversation: &str, turn_id: i64, changes: &[Change<'_>], dirs: &[PathBuf],
        command: Option<(&dyn Runner, &[(PathBuf, String)])>,
    ) -> Result<Noted, String> {
        let turn_dir = self.turn_dir(conversation, turn_id)?;
        let records = records_of(turn_id, &turn_dir)?;
        admit(&records, project, changes, command).map_err(|(_, why)| why)?;
        let (dir, previous) = match records.iter().find(|r| r.is_of(project)) {
            Some(record) => (record.dir.clone(), Some(record.manifest.clone())),
            None if records.is_empty() => (turn_dir, None),
            None => (turn_dir.join(format!("p{}", records.len())), None),
        };
        let mut manifest = previous.clone().unwrap_or_else(|| Manifest { turn_id, project: project.to_string_lossy().into_owned(), ..Default::default() });
        std::fs::create_dir_all(&dir).map_err(|e| format!("no se pudo crear directorio de checkpoint: {e}"))?;
        let mut noted = Noted { dir, previous, copies: Vec::new(), superseded: Vec::new() };
        let result = (|| {
            let boundary_file_index = manifest.files.len();
            for change in changes {
                let key = norm_rel_key(paths::relative_to_project(project, change.path));
                if let Some(entry) = manifest.files.iter_mut().find(|e| paths::same_rel_path(Path::new(&e.path), Path::new(&key))) {
                    if entry.after() != change.before.as_ref().map(|(_, hash)| hash.as_str()) {
                        let Some((runner, command_paths)) = command else {
                            return Err("checkpoint cambió fuera de una operación propia".into());
                        };
                        let Some((_, trusted_hash)) = command_paths.iter().find(|(path, _)| paths::same_rel_path(path, Path::new(&key))) else {
                            return Err("checkpoint cambió fuera de una operación propia".into());
                        };
                        let Some((original, before_hash)) = change.before.as_ref() else {
                            return Err("no se puede abrir un límite de undo para un archivo ausente".into());
                        };
                        if trusted_hash != before_hash || hash_file(runner, project, Path::new(&key))? != *trusted_hash {
                            return Err("el archivo cambió después del comando; no se escribió nada".into());
                        }
                        let backup = next_backup_name(&noted.dir, boundary_file_index)?;
                        let copy = noted.dir.join(&backup);
                        patch::write_atomic(&copy, original)?;
                        noted.copies.push(copy);
                        noted.superseded.push(noted.dir.join(&entry.backup));
                        entry.backup = backup;
                        entry.hash_before = before_hash.clone();
                        entry.created = false;
                        entry.mode = change.mode;
                    }
                    entry.deleted = change.after.is_none();
                    entry.hash_after = change.after.clone().unwrap_or_default();
                    entry.yours |= change.yours;
                    continue;
                }
                let (original, hash_before) = change.before.clone().unwrap_or_default();
                let backup = format!("file_{}.bak", manifest.files.len());
                let copy = noted.dir.join(&backup);
                patch::write_atomic(&copy, original)?;
                noted.copies.push(copy);
                manifest.files.push(ManifestEntry { path: key, backup, hash_before, hash_after: change.after.clone().unwrap_or_default(),
                    created: change.before.is_none(), deleted: change.after.is_none(), yours: change.yours, mode: change.mode });
            }
            for made in dirs.iter().map(|dir| norm_rel_key(dir)) {
                if !manifest.dirs.contains(&made) { manifest.dirs.push(made); }
            }
            let json = serde_json::to_string_pretty(&manifest).map_err(|e| format!("no se pudo serializar manifest de checkpoint: {e}"))?;
            patch::write_atomic(&noted.dir.join("manifest.json"), json.as_bytes())
        })();
        if let Err(why) = result { self.forget(noted); return Err(why); }
        if let Ok(conv) = sanitize_segment(conversation) { self.prune_old_turns(conv); }
        Ok(noted)
    }

    /// Drops backups replaced by a trusted command boundary after the edit itself succeeded.
    pub(crate) fn commit(&self, noted: Noted) {
        for copy in noted.superseded { let _ = std::fs::remove_file(copy); }
    }

    /// Takes back what `record` noted: the change was not made.
    pub(crate) fn forget(&self, noted: Noted) {
        let path = noted.dir.join("manifest.json");
        let back = match &noted.previous {
            Some(manifest) => serde_json::to_string_pretty(manifest).is_ok_and(|json| patch::write_atomic(&path, json.as_bytes()).is_ok()),
            None => std::fs::remove_file(&path).map_or_else(|e| e.kind() == std::io::ErrorKind::NotFound, |()| true),
        };
        // While the note names them the copies stay.
        if !back { return; }
        for copy in &noted.copies { let _ = std::fs::remove_file(copy); }
        if noted.previous.is_none() {
            let _ = std::fs::remove_dir(&noted.dir);
            if noted.dir.file_name().is_some_and(|name| name.to_string_lossy().starts_with('p')) { let _ = noted.dir.parent().map(std::fs::remove_dir); }
        }
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record_before_and_after(&self, project: &Path, conversation: &str, turn_id: i64, rel_path: &Path, original: &[u8],
        hash_before: String, hash_after: String) -> Result<(), String> {
        let change = Change { path: rel_path, before: Some((original, hash_before)), after: Some(hash_after), yours: false, mode: None };
        self.record(project, conversation, turn_id, &[change], &[]).map(|_| ())
    }

    fn prune_old_turns(&self, conv: &str) {
        let Ok(turns) = self.turns(conv) else { return };
        for (_, dir) in &turns[..turns.len().saturating_sub(MAX_TURNS_KEPT)] { let _ = std::fs::remove_dir_all(dir); }
    }

    /// Latest retained nonempty checkpoint for this conversation and project, even if the tree is now clean.
    pub(crate) fn latest_turn(&self, conversation: &str, project: &Path) -> Result<Option<i64>, String> {
        for (id, dir) in self.turns(conversation)?.into_iter().rev().filter(|(id, _)| *id > 0) {
            if records_of(id, &dir)?.iter().any(|r| !r.manifest.files.is_empty() && r.is_of(project)) { return Ok(Some(id)); }
        }
        Ok(None)
    }

    /// What a delegation has to put back or keep. `all`, for the interactive chat: also the files AETHER created, and what
    /// cannot be put back (somebody added it to Git) stays there and stops no launch.
    pub(crate) fn delegation_checkpoint(&self, runner: &dyn Runner, conversation: &str, project: &Path, all: bool) -> Result<Option<DelegationCheckpoint>, String> {
        let mut open = self.open(runner, conversation, project)?;
        if !all { open.files.retain(|file| !file.created()); }
        if open.files.is_empty() { return if open.stale && !all { Err(CHANGED.into()) } else { Ok(None) }; }
        let plan = self.plan(open);
        match plan.ready(runner, project) { Ok(()) => Ok(Some(plan)), Err(_) if all => Ok(None), Err(why) => Err(why) }
    }

    fn plan(&self, open: Open) -> DelegationCheckpoint { DelegationCheckpoint { files: open.files, dirs: open.dirs, root: self.root.clone() } }

    pub(crate) fn pending_diff(&self, runner: &dyn Runner, conversation: &str, project: &Path) -> Result<Option<String>, String> {
        let open = self.open(runner, conversation, project)?;
        // If nothing remains owned, still diagnose a stale dirty checkpoint, but never display it.
        if open.files.is_empty() { return if open.stale { Err(CHANGED.into()) } else { Ok(None) }; }
        self.plan(open).read_diff(project).map(|(diff, _)| Some(diff))
    }

    /// The files of AETHER's that are still open in `project`.
    pub(crate) fn pending(&self, runner: &dyn Runner, conversation: &str, project: &Path) -> Result<Vec<Pending>, String> {
        self.open(runner, conversation, project).map(|open| open.files)
    }

    fn open(&self, runner: &dyn Runner, conversation: &str, project: &Path) -> Result<Open, String> {
        let mut open = Open { files: Vec::new(), stale: false, dirs: Vec::new() };
        // Each file's changes, oldest first.
        let mut chains: Vec<Vec<Pending>> = Vec::new();
        for (id, dir) in self.turns(conversation)? {
            for record in records_of(id, &dir)? {
                if !record.is_of(project) { continue; }
                open.dirs.extend(record.manifest.dirs.iter().cloned());
                for entry in &record.manifest.files {
                    let one = Pending::of(entry, &record);
                    match chains.iter_mut().find(|chain| paths::same_rel_path(&chain[0].path, &one.path)) {
                        // Somebody changed it between the two: only what came after is AETHER's.
                        Some(chain) if chain.last().is_some_and(|last| last.after != one.before) => *chain = vec![one],
                        Some(chain) => chain.push(one),
                        None => chains.push(vec![one]),
                    }
                }
            }
        }
        if chains.is_empty() { return Ok(open); }
        let dirty = git_changes(runner, project)?;
        let state = |path: &Path| dirty.iter().find(|one| paths::same_rel_path(&one.path, path));
        // What is committed has no change, and neither has what Git does not know: those are told apart.
        let quiet: Vec<PathBuf> = chains.iter().map(|chain| chain[0].path.clone()).filter(|path| state(path).is_none()).collect();
        let known = tracked(runner, project, &quiet).ok_or("no se pudo comprobar qué archivos sigue Git")?;
        chains.retain(|chain| state(&chain[0].path).is_some() || !(has_path(&known, &chain[0].path) || chain.last().is_some_and(Pending::gone)));
        // What was already committed of a chain is not open any more.
        let several: Vec<String> = chains.iter().filter(|chain| chain.len() > 1).map(|chain| norm_rel_key(&chain[0].path)).collect();
        let committed = committed_blobs(runner, project, &several);
        let mut found = Vec::new();
        for chain in chains {
            let oid = committed.iter().find(|(path, _)| paths::same_rel_path(path, &chain[0].path)).map(|(_, oid)| oid.as_str());
            let mut from = 0;
            if let Some(oid) = oid {
                for (at, link) in chain.iter().enumerate().rev() {
                    let Some(before) = &link.before else { continue };
                    if same_blob(runner, project, before, oid, || link.copy_text()).unwrap_or(false) { from = at; break; }
                }
            }
            let (first, last) = (&chain[from], &chain[chain.len() - 1]);
            if first.before == last.after { continue; }
            found.push(Pending { after: last.after.clone(), turn: last.turn, yours: chain[from..].iter().any(|link| link.yours),
                staged: first.created() && state(&first.path).is_some_and(|change| change.added), ..first.clone() });
        }
        let here: Vec<PathBuf> = found.iter().map(|file| file.path.clone()).filter(|path| in_place(project, path)).collect();
        let hashes = hash_files(runner, project, &here)?;
        for file in found {
            let now = here.iter().position(|path| *path == file.path).map(|at| &hashes[at]);
            let there = now.is_some() || std::fs::symlink_metadata(project.join(&file.path)).is_ok();
            if now == file.after.as_ref() && there != file.gone() { open.files.push(file); } else { open.stale = true; }
        }
        open.files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(open)
    }

    /// Everything the request changed, when all of it can come back.
    fn back(&self, runner: &dyn Runner, conversation: &str, turn_id: i64) -> Result<Option<Back>, RestoreError> {
        let dir = self.turn_dir(conversation, turn_id).map_err(RestoreError::Io)?;
        let records = records_of(turn_id, &dir).map_err(RestoreError::Io)?;
        if records.is_empty() { return Ok(None); }
        let mut back = Back { dir, steps: Vec::new(), files: Vec::new(), dirs: Vec::new() };
        let mut changed = Vec::new();
        for record in &records {
            let project = PathBuf::from(&record.manifest.project);
            // With several projects, each file says which one it is in.
            let named = |path: &Path| match project.file_name() { Some(name) if records.len() > 1 => Path::new(name).join(path), _ => path.to_path_buf() };
            let files: Vec<Pending> = record.manifest.files.iter().map(|entry| Pending::of(entry, record)).collect();
            back.files.extend(files.iter().map(|file| named(&file.path)));
            match way_back(runner, &self.root, &project, &files, true) {
                Ok(steps) => back.steps.extend(steps),
                Err(RestoreError::ExternallyModified(paths)) => changed.extend(paths.iter().map(|path| named(path))),
                Err(why) => return Err(why),
            }
            back.dirs.push((project.clone(), record.manifest.dirs.clone()));
        }
        if changed.is_empty() { Ok(Some(back)) } else { Err(RestoreError::ExternallyModified(changed)) }
    }

    pub(crate) fn preflight_restore_turn(
        &self,
        runner: &dyn Runner,
        conversation: &str,
        turn_id: i64,
    ) -> Result<Option<Vec<PathBuf>>, RestoreError> {
        Ok(self.back(runner, conversation, turn_id)?.map(|back| back.files))
    }

    pub(crate) fn restore_turn(
        &self,
        runner: &dyn Runner,
        conversation: &str,
        turn_id: i64,
    ) -> Result<RestoreOutcome, RestoreError> {
        let _writing = self.writing();
        let Some(back) = self.back(runner, conversation, turn_id)? else { return Ok(RestoreOutcome::NoCheckpoint) };
        apply(&back.steps).map_err(RestoreError::Io)?;
        for (project, dirs) in &back.dirs { drop_empty(project, dirs); }
        let _ = std::fs::remove_dir_all(&back.dir);
        Ok(RestoreOutcome::Restored(back.files))
    }

    /// What the supervised host counts against its limit. A new file that somebody added to Git is theirs there.
    pub(crate) fn reconstruct_ledger(
        &self,
        runner: &dyn Runner,
        project: &Path,
        conversation: &str,
    ) -> ImpactLedger {
        let pending = self.pending(runner, conversation, project).unwrap_or_default();
        ledger_of(project, pending.iter().filter(|file| !file.staged))
    }

    pub(crate) fn aether_modified_paths(
        &self,
        runner: &dyn Runner,
        project: &Path,
        conversation: &str,
    ) -> BTreeSet<PathBuf> {
        self.reconstruct_ledger(runner, project, conversation)
            .files
            .into_keys()
            .collect()
    }

    /// Every file AETHER changed in the conversations it still has records of: its folder, its path and when.
    pub(crate) fn touched(&self) -> Vec<(String, String, u64)> {
        let mut found = Vec::new();
        for conversation in std::fs::read_dir(&self.root).into_iter().flatten().flatten() {
            let Ok(turns) = self.turns(&conversation.file_name().to_string_lossy()) else { continue };
            for record in turns.into_iter().filter_map(|(id, dir)| records_of(id, &dir).ok()).flatten() {
                let at = std::fs::metadata(record.dir.join("manifest.json")).and_then(|m| m.modified()).ok()
                    .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |at| at.as_millis() as u64);
                found.extend(record.manifest.files.into_iter().map(|file| (record.manifest.project.clone(), file.path, at)));
            }
        }
        found
    }
}

struct Back {
    dir: PathBuf,
    steps: Vec<Step>,
    files: Vec<PathBuf>,
    dirs: Vec<(PathBuf, Vec<String>)>,
}

pub(crate) fn ledger_of<'a>(project: &Path, pending: impl Iterator<Item = &'a Pending>) -> ImpactLedger {
    let mut ledger = ImpactLedger::default();
    for file in pending {
        if let Some(lines) = file.changed_lines(project).ok().filter(|lines| *lines > 0) { ledger.record(file.path.clone(), lines); }
    }
    ledger
}

/// Whether nothing of Git's is at `rel`: a path can be absent from disk and staged, deleted or moved by the user.
pub(crate) fn creation_is_clear(runner: &dyn Runner, project: &Path, rel: &Path) -> Result<(), String> {
    let free = tracked(runner, project, &[rel.to_path_buf()]).is_some_and(|known| known.is_empty())
        && !has_path(&git_modified_paths(runner, project)?, rel);
    free.then_some(()).ok_or_else(|| "changed_since_proposal: la ruta del archivo nuevo tiene cambios en Git; recupera o confirma antes ese archivo".into())
}

/// Those of `files` that Git tracks. `None`: it did not say.
pub(crate) fn tracked(runner: &dyn Runner, project: &Path, files: &[PathBuf]) -> Option<Vec<PathBuf>> {
    let mut found = Vec::new();
    for some in files.chunks(BATCH) {
        let mut args: Vec<String> = ["--literal-pathspecs", "ls-files", "-z", "--"].map(str::to_owned).to_vec();
        args.extend(some.iter().map(|file| norm_rel_key(file)));
        let (code, out) = runner.run("git", &args, project).ok()?;
        if code != 0 { return None; }
        found.extend(out.split('\0').filter(|path| !path.is_empty()).map(PathBuf::from));
    }
    Some(found)
}

/// The blobs the last commit has of `files`. Empty when there is no commit: then nothing of them is in one.
fn committed_blobs(runner: &dyn Runner, project: &Path, files: &[String]) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    for some in files.chunks(BATCH) {
        let mut args: Vec<String> = ["--literal-pathspecs", "ls-tree", "-z", "HEAD", "--"].map(str::to_owned).to_vec();
        args.extend(some.iter().cloned());
        let Ok((0, out)) = runner.run("git", &args, project) else { continue };
        found.extend(out.split('\0').filter_map(|line| {
            let (meta, path) = line.split_once('\t')?;
            Some((PathBuf::from(path), meta.split_whitespace().nth(2)?.to_owned()))
        }));
    }
    found
}

/// A path that Git says is uncommitted.
struct GitChange {
    path: PathBuf,
    /// No commit has it yet.
    added: bool,
}

fn git_changes(runner: &dyn Runner, project: &Path) -> Result<Vec<GitChange>, String> {
    let args = vec![
        "status".to_owned(),
        "--porcelain=v1".to_owned(),
        "-z".to_owned(),
        "--untracked-files=no".to_owned(),
    ];
    let (code, out) = runner.run_long("git", &args, project)?;
    if code != 0 {
        return Err(format!("git status falló (código {code}): {}", out.trim()));
    }
    if out.is_empty() {
        return Ok(Vec::new());
    }
    let sep = if out.contains('\0') { '\0' } else { '\n' };
    let mut changes = Vec::new();
    let mut records = out.split(sep);
    while let Some(rec) = records.next() {
        if rec.len() <= 3 || !rec.is_char_boundary(3) {
            continue;
        }
        let status = &rec.as_bytes()[..2];
        let moved = matches!(status[0], b'R' | b'C') || matches!(status[1], b'R' | b'C');
        changes.push(GitChange { path: PathBuf::from(&rec[3..]), added: moved || (status[0] == b'A' && status[1] != b'A' && status[1] != b'U') });
        // The name it had comes after it: that one is uncommitted too.
        if let Some(old) = moved.then(|| records.next()).flatten() { changes.push(GitChange { path: PathBuf::from(old), added: false }); }
    }
    Ok(changes)
}

pub(crate) fn git_modified_paths(
    runner: &dyn Runner,
    project: &Path,
) -> Result<Vec<PathBuf>, String> {
    Ok(git_changes(runner, project)?.into_iter().map(|change| change.path).collect())
}
