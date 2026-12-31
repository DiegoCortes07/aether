//! Per-turn checkpoints, conditional `/undo`, and cumulative ledger reconstruction (§4.4, §2).

use super::{patch, paths, ImpactLedger};
use crate::aether::workspace::Runner;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub(crate) const MAX_FILES_PER_TURN: usize = 10;
pub(crate) const MAX_BYTES_PER_TURN: u64 = 5 * 1024 * 1024;
pub(crate) const MAX_TURNS_KEPT: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ManifestEntry {
    pub path: String,
    pub backup: String,
    pub hash_before: String,
    pub hash_after: String,
    #[serde(default)]
    pub created: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Manifest {
    pub turn_id: i64,
    pub project: String,
    pub files: Vec<ManifestEntry>,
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

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct DelegationCheckpoint {
    pub path: PathBuf,
    before: String,
    pub after: String,
    turns: (i64, i64),
    backup: Vec<u8>,
}

impl DelegationCheckpoint {
    fn ready(&self, runner: &dyn Runner, project: &Path) -> Result<PathBuf, String> {
        use crate::persistence::autonomy_tools::metadata_path;
        let target = self.unchanged_target(runner, project)?;
        let path = metadata_path(project, &self.path)?;
        let index = format!(":{path}");
        let (code, baseline) = runner.run("git", &["rev-parse".into(), "--verify".into(), index], project)?;
        let args = ["diff", "--cached", "--quiet", "--", &path].map(str::to_owned);
        // The index may store LF while the checkpoint stores the exact checkout bytes.
        // Compare only the known CRLF normalization; do not invoke arbitrary Git filters.
        let matches_index = code == 0 && (baseline.trim() == self.before || {
            let before = std::str::from_utf8(&self.backup).map_err(|_| "backup de checkpoint no es texto")?;
            if before.contains("\r\n") {
                let args = ["cat-file", "blob", baseline.trim()].map(str::to_owned);
                runner.run("git", &args, project).is_ok_and(|(code, blob)| code == 0 && blob == before.replace("\r\n", "\n"))
            } else { false }
        });
        if !matches_index || runner.run("git", &args, project)?.0 != 0 {
            return Err("changed_since_proposal: el archivo del checkpoint cambió".into());
        }
        Ok(target)
    }

    fn unchanged_target(&self, runner: &dyn Runner, project: &Path) -> Result<PathBuf, String> {
        use crate::persistence::autonomy_tools::metadata_path;
        let path = metadata_path(project, &self.path)?;
        let target = paths::validate_existing_file_on_disk(project, &self.path).map_err(|r| r.code())?;
        if !paths::same_rel_path(Path::new(&path), &self.path) || hash_file(runner, project, &self.path)? != self.after {
            return Err("changed_since_proposal: el archivo del checkpoint cambió".into());
        }
        Ok(target)
    }

    pub fn restore(&self, runner: &dyn Runner, project: &Path) -> Result<(), String> {
        let target = self.ready(runner, project)?;
        patch::write_atomic(&target, &self.backup)
    }

    pub fn diff(&self, runner: &dyn Runner, project: &Path) -> Result<(String, usize), String> {
        self.ready(runner, project)?;
        self.read_diff(runner, project)
    }

    fn read_diff(&self, runner: &dyn Runner, project: &Path) -> Result<(String, usize), String> {
        let target = self.unchanged_target(runner, project)?;
        if !std::fs::metadata(&target).is_ok_and(|m| m.len() <= MAX_BYTES_PER_TURN) { return Err("archivo de checkpoint demasiado grande".into()); }
        let after = std::fs::read_to_string(target).map_err(|_| "archivo de checkpoint no disponible")?;
        self.unchanged_target(runner, project)?;
        let before = std::str::from_utf8(&self.backup).map_err(|_| "backup de checkpoint no es texto")?;
        let (a, b): (Vec<_>, Vec<_>) = (before.lines().collect(), after.lines().collect());
        let head = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
        let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(a, b)| a == b).count();
        let (a, b) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
        let mut diff = format!("--- a/{0}\n+++ b/{0}\n@@ -{1},{2} +{1},{3} @@\n", self.path.display(), head + 1, a.len(), b.len());
        for (prefix, lines) in [('-', a), ('+', b)] {
            for line in lines { diff.push(prefix); diff.push_str(line); diff.push('\n'); }
        }
        Ok((diff, a.len() + b.len()))
    }
}

pub(crate) fn hash_file(runner: &dyn Runner, project: &Path, file: &Path) -> Result<String, String> {
    let raw = file.to_string_lossy();
    // Git for Windows rejects verbatim `\\?\C:\...` prefixes produced by `fs::canonicalize`.
    let file_str = raw
        .strip_prefix("\\\\?\\")
        .filter(|rest| rest.as_bytes().get(1) == Some(&b':'))
        .unwrap_or(&raw)
        .to_owned();
    let args = vec![
        "hash-object".to_owned(),
        "--no-filters".to_owned(),
        "--".to_owned(),
        file_str,
    ];
    let (code, out) = runner.run("git", &args, project)?;
    if code != 0 {
        return Err(format!(
            "git hash-object falló (código {code}): {}",
            out.trim()
        ));
    }
    let hash = out.trim().to_owned();
    if hash.is_empty() || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("hash inválido de git hash-object: {hash}"));
    }
    Ok(hash)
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

#[derive(Debug, Clone)]
pub(crate) struct CheckpointStore {
    root: PathBuf,
}

impl CheckpointStore {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub(crate) fn default_system() -> Option<Self> {
        let base = crate::verify::runtime::default_base()?;
        Some(Self::new(base.join("aether").join("checkpoints")))
    }

    #[allow(dead_code)]
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    fn turn_dir(&self, conversation: &str, turn_id: i64) -> Result<PathBuf, String> {
        let conv = sanitize_segment(conversation)?;
        if turn_id < 0 {
            return Err("turn_id inválido para checkpoint".to_owned());
        }
        Ok(self.root.join(conv).join(turn_id.to_string()))
    }

    pub(crate) fn record_before_and_after(
        &self,
        project: &Path,
        conversation: &str,
        turn_id: i64,
        rel_path: &Path,
        original_bytes: &[u8],
        hash_before: String,
        hash_after: String,
    ) -> Result<(), String> {
        self.record_before_and_after_tracked(
            project,
            conversation,
            turn_id,
            rel_path,
            original_bytes,
            hash_before,
            hash_after,
        )
        .map(|_| ())
    }

    pub(crate) fn record_before_and_after_tracked(
        &self,
        project: &Path,
        conversation: &str,
        turn_id: i64,
        rel_path: &Path,
        original_bytes: &[u8],
        hash_before: String,
        hash_after: String,
    ) -> Result<Option<String>, String> {
        self.record_file(project, conversation, turn_id, rel_path, Some(original_bytes), hash_before, hash_after)
    }

    pub(crate) fn record_created_file_tracked(&self, runner: &dyn Runner, project: &Path, conversation: &str,
        turn_id: i64, rel_path: &Path, hash_after: String) -> Result<(), String> {
        // A path can be absent from disk yet staged, deleted or moved by the
        // user while the confirmation was open. Absence alone is not ownership.
        if file_is_tracked(runner, project, rel_path) != Some(false)
            || git_modified_paths(runner, project)?.iter().any(|p| paths::same_rel_path(p, rel_path)) {
            return Err("changed_since_proposal: la ruta del archivo nuevo tiene cambios en Git".into());
        }
        let empty = hash_bytes(runner, project, b"")?;
        self.record_file(project, conversation, turn_id, rel_path, None, empty, hash_after).map(|_| ())
    }

    fn record_file(&self, project: &Path, conversation: &str, turn_id: i64, rel_path: &Path,
        original: Option<&[u8]>, hash_before: String, hash_after: String) -> Result<Option<String>, String> {
        let conv = sanitize_segment(conversation)?;
        let original_bytes = original.unwrap_or_default();
        let turn_dir = self.turn_dir(conv, turn_id)?;
        std::fs::create_dir_all(&turn_dir)
            .map_err(|e| format!("no se pudo crear directorio de checkpoint: {e}"))?;

        let manifest_path = turn_dir.join("manifest.json");
        let mut manifest = if manifest_path.exists() {
            let raw = std::fs::read_to_string(&manifest_path)
                .map_err(|e| format!("no se pudo leer manifest de checkpoint: {e}"))?;
            serde_json::from_str::<Manifest>(&raw)
                .map_err(|e| format!("manifest de checkpoint corrupto: {e}"))?
        } else {
            Manifest {
                turn_id,
                project: project.to_string_lossy().into_owned(),
                files: Vec::new(),
            }
        };

        if manifest.turn_id != turn_id || !paths::same_rel_path(Path::new(&manifest.project), project) {
            return Err("el checkpoint pertenece a otro proyecto o turno".into());
        }
        let key = norm_rel_key(paths::relative_to_project(project, rel_path));
        let mut prev_hash_after = None;
        if let Some(existing) = manifest
            .files
            .iter_mut()
            .find(|e| paths::same_rel_path(Path::new(&e.path), Path::new(&key)))
        {
            if original.is_none() || existing.created {
                return Err("ya existe un checkpoint para el archivo nuevo".into());
            }
            prev_hash_after = Some(existing.hash_after.clone());
            existing.hash_after = hash_after;
        } else {
            if manifest.files.len() + 1 > MAX_FILES_PER_TURN {
                return Err(format!(
                    "el checkpoint excede el límite de {MAX_FILES_PER_TURN} archivos por turno"
                ));
            }
            let existing_bytes: u64 = manifest
                .files
                .iter()
                .map(|e| {
                    std::fs::metadata(turn_dir.join(&e.backup))
                        .map(|m| m.len())
                        .unwrap_or(0)
                })
                .sum();
            if existing_bytes.saturating_add(original_bytes.len() as u64) > MAX_BYTES_PER_TURN {
                return Err(format!(
                    "el checkpoint excede el límite de {} MiB por turno",
                    MAX_BYTES_PER_TURN / (1024 * 1024)
                ));
            }

            let backup_name = format!("file_{}.bak", manifest.files.len());
            patch::write_atomic(&turn_dir.join(&backup_name), original_bytes)?;
            manifest.files.push(ManifestEntry {
                path: key,
                backup: backup_name,
                hash_before,
                hash_after,
                created: original.is_none(),
            });
        }

        let json = serde_json::to_string_pretty(&manifest)
            .map_err(|e| format!("no se pudo serializar manifest de checkpoint: {e}"))?;
        patch::write_atomic(&manifest_path, json.as_bytes())?;

        self.prune_old_turns(conv);
        Ok(prev_hash_after)
    }

    pub(crate) fn revert_entry(
        &self,
        project: &Path,
        conversation: &str,
        turn_id: i64,
        rel_path: &Path,
        prev_hash_after: Option<&str>,
    ) {
        let Ok(turn_dir) = self.turn_dir(conversation, turn_id) else {
            return;
        };
        let manifest_path = turn_dir.join("manifest.json");
        let Ok(raw) = std::fs::read_to_string(&manifest_path) else {
            return;
        };
        let Ok(mut manifest) = serde_json::from_str::<Manifest>(&raw) else {
            return;
        };
        let key = norm_rel_key(paths::relative_to_project(project, rel_path));
        if let Some(prev) = prev_hash_after {
            if let Some(entry) = manifest
                .files
                .iter_mut()
                .find(|e| paths::same_rel_path(Path::new(&e.path), Path::new(&key)))
            {
                entry.hash_after = prev.to_owned();
            }
        } else if let Some(pos) = manifest
            .files
            .iter()
            .position(|e| paths::same_rel_path(Path::new(&e.path), Path::new(&key)))
        {
            let removed = manifest.files.remove(pos);
            let _ = std::fs::remove_file(turn_dir.join(&removed.backup));
        }

        if manifest.files.is_empty() {
            let _ = std::fs::remove_dir_all(&turn_dir);
        } else if let Ok(json) = serde_json::to_string_pretty(&manifest) {
            let _ = patch::write_atomic(&manifest_path, json.as_bytes());
        }
    }

    fn prune_old_turns(&self, conv: &str) {
        let conv_dir = self.root.join(conv);
        let Ok(entries) = std::fs::read_dir(&conv_dir) else {
            return;
        };
        let mut turns: Vec<(i64, PathBuf)> = entries
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let path = e.path();
                if !path.is_dir() {
                    return None;
                }
                let id = e.file_name().to_string_lossy().parse::<i64>().ok()?;
                Some((id, path))
            })
            .collect();
        if turns.len() <= MAX_TURNS_KEPT {
            return;
        }
        turns.sort_by_key(|(id, _)| *id);
        let remove_count = turns.len() - MAX_TURNS_KEPT;
        for (_, dir) in turns.into_iter().take(remove_count) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// Latest retained nonempty checkpoint for this conversation and project, even if the tree is now clean.
    pub(crate) fn latest_turn(&self, conversation: &str, project: &Path) -> Result<Option<i64>, String> {
        let entries = match std::fs::read_dir(self.root.join(sanitize_segment(conversation)?)) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err.to_string()),
        };
        let mut latest = None;
        for entry in entries {
            let entry = entry.map_err(|err| err.to_string())?;
            let Some(id) = entry.file_name().to_str().and_then(|name| name.parse::<i64>().ok()).filter(|id| *id > 0) else { continue; };
            if latest.is_some_and(|previous| previous >= id) { continue; }
            if !entry.file_type().map_err(|err| err.to_string())?.is_dir() { continue; }
            let path = entry.path().join("manifest.json");
            let meta = std::fs::symlink_metadata(&path).map_err(|err| err.to_string())?;
            if !meta.is_file() || meta.len() > 64 * 1024 { return Err("checkpoint inválido".into()); }
            let raw = std::fs::read_to_string(path).map_err(|err| err.to_string())?;
            let manifest: Manifest = serde_json::from_str(&raw).map_err(|err| err.to_string())?;
            if manifest.turn_id != id { return Err("checkpoint inválido".into()); }
            if paths::same_rel_path(Path::new(&manifest.project), project) && !manifest.files.is_empty() {
                latest = Some(id);
            }
        }
        Ok(latest)
    }

    pub(crate) fn delegation_checkpoint(&self, runner: &dyn Runner, conversation: &str, project: &Path) -> Result<Option<DelegationCheckpoint>, String> {
        let plan = self.pending_checkpoint(runner, conversation, project, None)?;
        if let Some(plan) = &plan { plan.ready(runner, project)?; }
        Ok(plan)
    }

    pub(crate) fn pending_diff(&self, runner: &dyn Runner, conversation: &str, project: &Path) -> Result<Option<String>, String> {
        let owned = self.aether_modified_paths(runner, project, conversation);
        // If nothing remains owned, still diagnose a stale dirty checkpoint, but never display it.
        let filter = (!owned.is_empty()).then_some(&owned);
        let Some(plan) = self.pending_checkpoint(runner, conversation, project, filter)? else { return Ok(None); };
        if owned.is_empty() {
            plan.unchanged_target(runner, project)?;
            return Ok(None);
        }
        plan.read_diff(runner, project).map(|(diff, _)| Some(diff))
    }

    fn pending_checkpoint(&self, runner: &dyn Runner, conversation: &str, project: &Path, owned: Option<&BTreeSet<PathBuf>>) -> Result<Option<DelegationCheckpoint>, String> {
        let entries = match std::fs::read_dir(self.root.join(sanitize_segment(conversation)?)) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err("no se pudieron comprobar los checkpoints".into()),
        };
        let mut candidates = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|_| "no se pudieron comprobar los checkpoints")?;
            let Some(id) = entry.file_name().to_str().and_then(|s| s.parse::<i64>().ok()) else { continue; };
            let raw = std::fs::read_to_string(entry.path().join("manifest.json")).map_err(|_| "checkpoint no disponible")?;
            let manifest: Manifest = serde_json::from_str(&raw).map_err(|_| "checkpoint inválido")?;
            if manifest.turn_id != id { return Err("checkpoint inválido".into()); }
            if paths::same_rel_path(Path::new(&manifest.project), project) {
                candidates.extend(manifest.files.into_iter().map(|f| (id, entry.path(), f)));
            }
        }
        if candidates.is_empty() { return Ok(None); }
        let dirty = git_modified_paths(runner, project)?;
        candidates.retain(|(_, _, f)| {
            let path = Path::new(&f.path);
            // An empty backup is not a tracked baseline to restore before
            // dispatch. Only the diff viewer may use it for a new file.
            if f.created {
                return owned.is_some_and(|files| files.iter().any(|p| paths::same_rel_path(p, path)))
                    && creation_owned(runner, project, path);
            }
            dirty.iter().any(|p| paths::same_rel_path(p, path))
                && owned.is_none_or(|files| files.iter().any(|p| paths::same_rel_path(p, path)))
        });
        candidates.sort_by_key(|(id, _, _)| *id);
        let Some((latest_id, _, latest)) = candidates.last() else { return Ok(None); };
        let path = PathBuf::from(&latest.path);
        if candidates.iter().any(|(_, _, f)| !paths::same_rel_path(Path::new(&f.path), &path)) {
            return Err("hay varios archivos de checkpoint pendientes; no se pueden restaurar como una sola edición".into());
        }
        let mut oldest = candidates.last().unwrap();
        for earlier in candidates.iter().rev().skip(1) {
            if earlier.2.hash_after != oldest.2.hash_before { break; }
            oldest = earlier;
        }
        let (first_id, dir, first) = oldest;
        let root = self.root.canonicalize().map_err(|_| "base de checkpoints no disponible")?;
        let backup_name = Path::new(sanitize_segment(&first.backup)?);
        let backup = dir.join(backup_name);
        if !std::fs::symlink_metadata(&backup).is_ok_and(|m| m.is_file() && m.len() <= MAX_BYTES_PER_TURN)
            || !std::fs::canonicalize(&backup).is_ok_and(|p| p.starts_with(&root))
            || hash_file(runner, project, &backup)? != first.hash_before {
            return Err("backup de checkpoint inválido".into());
        }
        let plan = DelegationCheckpoint { path, before: first.hash_before.clone(), after: latest.hash_after.clone(),
            turns: (*first_id, *latest_id), backup: std::fs::read(backup).map_err(|_| "backup no disponible")? };
        Ok(Some(plan))
    }

    pub(crate) fn preflight_restore_turn(
        &self,
        runner: &dyn Runner,
        conversation: &str,
        turn_id: i64,
    ) -> Result<Option<Vec<PathBuf>>, RestoreError> {
        let turn_dir = self
            .turn_dir(conversation, turn_id)
            .map_err(RestoreError::Io)?;
        let manifest_path = turn_dir.join("manifest.json");
        if !manifest_path.exists() {
            return Ok(None);
        }
        let raw = std::fs::read_to_string(&manifest_path)
            .map_err(|e| RestoreError::Io(format!("no se pudo leer manifest: {e}")))?;
        let manifest: Manifest = serde_json::from_str(&raw)
            .map_err(|e| RestoreError::Io(format!("manifest corrupto: {e}")))?;

        let project = PathBuf::from(&manifest.project);
        let mut externally_modified = Vec::new();
        let mut files = Vec::with_capacity(manifest.files.len());
        for entry in &manifest.files {
            if !still_owned(runner, &project, entry) {
                externally_modified.push(PathBuf::from(&entry.path));
            }
            files.push(PathBuf::from(&entry.path));
        }
        if !externally_modified.is_empty() {
            return Err(RestoreError::ExternallyModified(externally_modified));
        }
        Ok(Some(files))
    }

    pub(crate) fn restore_turn(
        &self,
        runner: &dyn Runner,
        conversation: &str,
        turn_id: i64,
    ) -> Result<RestoreOutcome, RestoreError> {
        let turn_dir = self
            .turn_dir(conversation, turn_id)
            .map_err(RestoreError::Io)?;
        let manifest_path = turn_dir.join("manifest.json");
        if !manifest_path.exists() {
            return Ok(RestoreOutcome::NoCheckpoint);
        }
        let raw = std::fs::read_to_string(&manifest_path)
            .map_err(|e| RestoreError::Io(format!("no se pudo leer manifest: {e}")))?;
        let manifest: Manifest = serde_json::from_str(&raw)
            .map_err(|e| RestoreError::Io(format!("manifest corrupto: {e}")))?;

        let project = PathBuf::from(&manifest.project);
        let mut externally_modified = Vec::new();
        for entry in &manifest.files {
            if !still_owned(runner, &project, entry) {
                externally_modified.push(PathBuf::from(&entry.path));
            }
        }
        if !externally_modified.is_empty() {
            return Err(RestoreError::ExternallyModified(externally_modified));
        }

        let mut restored = Vec::with_capacity(manifest.files.len());
        for entry in &manifest.files {
            let target = project.join(&entry.path);
            if entry.created {
                let rel = Path::new(&entry.path);
                let changed = || RestoreError::ExternallyModified(vec![rel.to_path_buf()]);
                let parent = target.parent().ok_or_else(changed)?;
                let _pin = crate::aether::workspace::protect_existing_directory(parent).map_err(|_| changed())?;
                if !still_owned(runner, &project, entry) {
                    return Err(changed());
                }
                std::fs::remove_file(&target).map_err(|e| RestoreError::Io(format!("no se pudo quitar {}: {e}", entry.path)))?;
            } else {
                let backup_bytes = std::fs::read(turn_dir.join(&entry.backup))
                    .map_err(|e| RestoreError::Io(format!("no se pudo leer backup {}: {e}", entry.path)))?;
                patch::write_atomic(&target, &backup_bytes).map_err(RestoreError::Io)?;
            }
            restored.push(PathBuf::from(&entry.path));
        }

        let _ = std::fs::remove_dir_all(&turn_dir);
        Ok(RestoreOutcome::Restored(restored))
    }

    pub(crate) fn reconstruct_ledger(
        &self,
        runner: &dyn Runner,
        project: &Path,
        conversation: &str,
    ) -> ImpactLedger {
        let mut ledger = ImpactLedger::default();
        let Ok(conv) = sanitize_segment(conversation) else {
            return ledger;
        };
        let conv_dir = self.root.join(conv);
        let Ok(entries) = std::fs::read_dir(&conv_dir) else {
            return ledger;
        };

        let mut turns: Vec<(i64, PathBuf)> = entries
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let path = e.path();
                if !path.is_dir() {
                    return None;
                }
                let id = e.file_name().to_string_lossy().parse::<i64>().ok()?;
                Some((id, path))
            })
            .collect();
        turns.sort_by_key(|(id, _)| *id);

        // Oldest -> newest: retain the earliest backup and latest hash_after per modified file for this project.
        struct TrackedFile {
            rel: PathBuf,
            earliest_backup: PathBuf,
            latest_hash_after: String,
            created: bool,
        }
        let mut tracked: Vec<TrackedFile> = Vec::new();
        for (_, turn_dir) in turns {
            let manifest_path = turn_dir.join("manifest.json");
            let Ok(raw) = std::fs::read_to_string(&manifest_path) else {
                continue;
            };
            let Ok(manifest) = serde_json::from_str::<Manifest>(&raw) else {
                continue;
            };
            if !paths::same_rel_path(Path::new(&manifest.project), project) {
                continue;
            }
            for entry in manifest.files {
                let rel = PathBuf::from(&entry.path);
                // Git status deliberately ignores unrelated untracked files.
                // Recognize only our own, still untracked, exact creation.
                if entry.created && !creation_owned(runner, project, &rel) { continue; }
                if let Some(existing) = tracked
                    .iter_mut()
                    .find(|t| paths::same_rel_path(&t.rel, &rel))
                {
                    existing.latest_hash_after = entry.hash_after;
                    existing.created = entry.created;
                } else {
                    tracked.push(TrackedFile {
                        rel,
                        earliest_backup: turn_dir.join(&entry.backup),
                        latest_hash_after: entry.hash_after,
                        created: entry.created,
                    });
                }
            }
        }

        if tracked.is_empty() {
            return ledger;
        }

        let Ok(dirty_paths) = git_modified_paths(runner, project) else {
            return ledger;
        };
        for item in tracked {
            if !item.created && !dirty_paths
                .iter()
                .any(|d| paths::same_rel_path(d, &item.rel))
            {
                continue;
            }
            let Ok(current_hash) = hash_file(runner, project, &project.join(&item.rel)) else {
                continue;
            };
            if current_hash != item.latest_hash_after {
                continue;
            }
            let Ok(backup_raw) = std::fs::read_to_string(&item.earliest_backup) else {
                continue;
            };
            let Ok(current_raw) = std::fs::read_to_string(project.join(&item.rel)) else {
                continue;
            };
            let changed = patch::count_changed_lines_between(
                strip_bom(&backup_raw),
                strip_bom(&current_raw),
            );
            let changed = if item.created { changed.max(1) } else { changed };
            if changed > 0 {
                ledger.record(item.rel, changed);
            }
        }

        ledger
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

    pub(crate) fn earliest_backup_for(
        &self,
        project: &Path,
        conversation: &str,
        rel_path: &Path,
    ) -> Option<Vec<u8>> {
        let conv = sanitize_segment(conversation).ok()?;
        let conv_dir = self.root.join(conv);
        let entries = std::fs::read_dir(&conv_dir).ok()?;
        let mut turns: Vec<(i64, PathBuf)> = entries
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let path = e.path();
                if !path.is_dir() {
                    return None;
                }
                let id = e.file_name().to_string_lossy().parse::<i64>().ok()?;
                Some((id, path))
            })
            .collect();
        turns.sort_by_key(|(id, _)| *id);

        for (_, turn_dir) in turns {
            let manifest_path = turn_dir.join("manifest.json");
            let Ok(raw) = std::fs::read_to_string(&manifest_path) else {
                continue;
            };
            let Ok(manifest) = serde_json::from_str::<Manifest>(&raw) else {
                continue;
            };
            if !paths::same_rel_path(Path::new(&manifest.project), project) {
                continue;
            }
            if let Some(entry) = manifest
                .files
                .iter()
                .find(|e| paths::same_rel_path(Path::new(&e.path), rel_path))
            {
                return std::fs::read(turn_dir.join(&entry.backup)).ok();
            }
        }
        None
    }
}

/// Creation is tied to the original plain file *and* its location. A
/// junction replaced after a write must not redirect a read or an undo.
fn creation_owned(runner: &dyn Runner, project: &Path, rel: &Path) -> bool {
    if !rel.components().all(|c| matches!(c, std::path::Component::Normal(_))) { return false; }
    let target = project.join(rel);
    paths::validate_existing_file_with_rel(project, rel).is_ok_and(|(actual, inside)|
        paths::same_rel_path(&actual, &target) && paths::same_rel_path(&inside, rel))
        && std::fs::symlink_metadata(&target).is_ok_and(|m| m.is_file() && m.len() <= MAX_BYTES_PER_TURN)
        && file_is_tracked(runner, project, rel) == Some(false)
}

fn still_owned(runner: &dyn Runner, project: &Path, entry: &ManifestEntry) -> bool {
    let rel = Path::new(&entry.path);
    (!entry.created || creation_owned(runner, project, rel))
        && project.join(rel).is_file()
        && hash_file(runner, project, rel).ok().as_deref() == Some(entry.hash_after.as_str())
}

fn file_is_tracked(runner: &dyn Runner, project: &Path, rel: &Path) -> Option<bool> {
    match runner.run("git", &["--literal-pathspecs".into(), "ls-files".into(), "--error-unmatch".into(), "--".into(), norm_rel_key(rel)], project) {
        Ok((0, _)) => Some(true),
        Ok((1, _)) => Some(false),
        _ => None,
    }
}

pub(crate) fn git_modified_paths(
    runner: &dyn Runner,
    project: &Path,
) -> Result<Vec<PathBuf>, String> {
    let args = vec![
        "status".to_owned(),
        "--porcelain=v1".to_owned(),
        "-z".to_owned(),
        "--untracked-files=no".to_owned(),
    ];
    let (code, out) = runner.run("git", &args, project)?;
    if code != 0 {
        return Err(format!("git status falló (código {code}): {}", out.trim()));
    }
    if out.is_empty() {
        return Ok(Vec::new());
    }
    let sep = if out.contains('\0') { '\0' } else { '\n' };
    let mut paths = Vec::new();
    let mut skip_next = false;
    for rec in out.split(sep) {
        if skip_next {
            skip_next = false;
            continue;
        }
        if rec.len() <= 3 {
            continue;
        }
        let status = &rec.as_bytes()[..2];
        if status[0] == b'R' || status[0] == b'C' {
            skip_next = true;
        }
        paths.push(PathBuf::from(&rec[3..]));
    }
    Ok(paths)
}
