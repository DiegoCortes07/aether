//! Resumable, bounded receipt and quarantine for an explicitly authorized local Git pack.
//! Policy admission remains the caller's responsibility; this module never checks out or executes uploaded code.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const MAX_PACK: u64 = 100 * 1024 * 1024;
const MAX_CHUNK: usize = 512 * 1024;
const MAX_COPY_ENTRIES: usize = 1_000_000;
const MAX_ACTIVE_UPLOADS: usize = 8;
const MAX_ACTIVE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_STAGING_ENTRIES: usize = 4096;
const MAX_GIT_SECONDS: u64 = 60;
const LOCK_WAIT_SECS: u64 = 5;
const MAX_EXPIRY_MS: u64 = 60 * 60 * 1000;
const MAX_SOURCES: usize = 64;
const UPLOAD_ERROR: &str = "incoming pack was rejected or could not be safely verified";

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct Upload {
    pub machine: String,
    pub role: String,
    pub project: String,
    pub commit: String,
    pub base: Option<String>,
    pub run: String,
    pub sha256: String,
    pub bytes: u64,
    pub expires_ms: u64,
    pub offset: u64,
    pub data: String,
    pub chunk_sha256: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct State {
    version: u8,
    machine: String,
    role: String,
    project: String,
    commit: String,
    base: Option<String>,
    run: String,
    sha256: String,
    bytes: u64,
    expires_ms: u64,
    offset: u64,
    complete: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct ImportRecord {
    version: u8,
    machine: String,
    role: String,
    project: String,
    commit: String,
    base: Option<String>,
    run: String,
    sha256: String,
    bytes: u64,
}

/// Accept one chunk and return only the body to place beneath the normal node response envelope.
/// The caller must first enforce machine/project role policy, including the explicit allow-import bit.
pub fn accept(root: &Path, mirror: &Path, machine: &str, role: &str, upload: &Upload, now_ms: u64) -> Result<Value, String> {
    if !root.is_absolute() { return Err(UPLOAD_ERROR.into()); }
    let decoded = validate_upload(machine, role, upload, now_ms)?;
    if let Some(base) = &upload.base {
        resolve_base(root, mirror, machine, role, &upload.project, base)?;
    }
    if decoded.is_empty() { return probe(root, mirror, upload); }

    let incoming = root.join("incoming");
    ensure_child_dir(root, &incoming)?;
    let project_dir = incoming.join(&upload.project);
    ensure_child_dir(&incoming, &project_dir)?;
    let guard_path = incoming.join("lock");
    let meta_guard = lock_wait(&guard_path, Duration::from_secs(LOCK_WAIT_SECS))?;
    prune_expired(&incoming, now_ms)?;

    let stage = project_dir.join(&upload.run);
    if !path_present(&stage)? {
        if upload.offset != 0 { return Err(UPLOAD_ERROR.into()); }
        ensure_quota(&incoming, &stage, upload.bytes)?;
        ensure_child_dir(&project_dir, &stage)?;
    } else {
        safe_dir(&stage)?;
    }
    ensure_child_dir(&incoming, &incoming.join(".import-locks"))?;
    let _stage_guard = lock_wait(&stage.join(".upload.lock"), Duration::from_secs(LOCK_WAIT_SECS))?;
    clear_stale_atomic(&stage, ".upload.json.new")?;
    clear_stale_atomic(&stage, ".upload.json.update")?;
    let state_path = stage.join("upload.json");
    let pack_path = stage.join("pack.bin");
    let mut state = match read_state(&state_path) {
        Ok(Some(state)) => {
            if !same_upload(&state, upload) { return Err(UPLOAD_ERROR.into()); }
            state
        }
        Ok(None) if upload.offset == 0 => {
            if path_present(&pack_path)? { return Err(UPLOAD_ERROR.into()); }
            ensure_quota(&incoming, &stage, upload.bytes)?;
            let state = state_from(upload);
            super::write_json_atomic(&stage, "upload.json", &state)?;
            state
        }
        _ => return Err(UPLOAD_ERROR.into()),
    };
    // Release global metadata lock before streaming chunks or running Git import.
    drop(meta_guard);

    if state.complete {
        if !verified_existing_import(root, &imported_path(root, &state.project, &state.commit),
            &state.machine, &state.role, &state.project, &state.commit) {
            return Err(UPLOAD_ERROR.into());
        }
        let pack_path = stage.join("pack.bin");
        if path_present(&pack_path)? { check_regular(&pack_path)?; fs::remove_file(&pack_path).map_err(|_| UPLOAD_ERROR)?; super::sync_dir(&stage)?; }
        return Ok(ack(&state));
    }
    if state.offset == state.bytes {
        reconcile_pack_file(&pack_path, state.offset)?;
        finish_import(root, mirror, &stage, &pack_path, &mut state)?;
        return Ok(ack(&state));
    }
    if upload.offset < state.offset { return Ok(ack(&state)); }
    if upload.offset != state.offset || upload.offset.checked_add(decoded.len() as u64).map_or(true, |end| end > state.bytes) {
        return Err(UPLOAD_ERROR.into());
    }

    reconcile_pack_file(&pack_path, state.offset)?;
    let has_pack = fs::symlink_metadata(&pack_path).is_ok();
    let mut options = OpenOptions::new();
    options.write(true).append(true).mode(0o600).custom_flags(libc::O_NOFOLLOW);
    if !has_pack { options.create_new(true); }
    let mut file = options.open(&pack_path).map_err(|_| UPLOAD_ERROR)?;
    file.write_all(&decoded).and_then(|_| file.sync_all()).map_err(|_| UPLOAD_ERROR)?;
    drop(file);
    state.offset = state.offset.checked_add(decoded.len() as u64).ok_or(UPLOAD_ERROR)?;
    super::replace_json_atomic(&stage, "upload.json", &state)?;
    super::sync_dir(&stage)?;
    if state.offset == state.bytes {
        finish_import(root, mirror, &stage, &pack_path, &mut state)?;
    }
    Ok(ack(&state))
}

/// Which of these commits the mirror has and which were already sent as verified imports.
/// Either a mirror commit or a verified prior import of the same role can serve as an incremental base.
/// A start checks its commit again.
pub(super) fn known(root: &Path, mirror: &Path, project: &str, commits: &[String], allowed: bool) -> Result<Value, String> {
    if !lower_hex(project, 64) || commits.is_empty() || commits.len() > MAX_SOURCES || !commits.iter().all(|commit| lower_hex(commit, 40)) {
        return Err(UPLOAD_ERROR.into());
    }
    validate_mirror(mirror)?;
    let mut args = vec!["rev-list", "--no-walk=unsorted", "--ignore-missing"];
    args.extend(commits.iter().map(String::as_str));
    let found = String::from_utf8(git_capture(Some(mirror), &args)?).map_err(|_| UPLOAD_ERROR)?;
    let mirrored: Vec<_> = commits.iter().filter(|commit| found.lines().any(|line| line == commit.as_str())).collect();
    let sent: Vec<_> = commits.iter()
        .filter(|commit| allowed && safe_dir_chain(root, &imported_path(root, project, commit)).is_ok()).collect();
    Ok(json!({"project": project, "mirror": mirrored, "sent": sent}))
}

/// Only this role's current opt-in may use its quarantine. Revoking import
/// rights restores the original mirror-only policy even between start and exec.
pub(super) fn source_for(
    root: &Path, mirror: &Path, project: &str, commit: &str, machine: &str, role: &str, allowed: bool,
) -> Result<PathBuf, String> {
    if !allowed { return Ok(mirror.to_path_buf()); }
    let source = resolve(root, project, commit, mirror)?;
    if source != mirror {
        let record: ImportRecord = super::read_json(&source.join(".aether-import.json"))
            .map_err(|_| UPLOAD_ERROR)?;
        if record.machine != machine || record.role != role || record.project != project || record.commit != commit {
            return Err(UPLOAD_ERROR.into());
        }
    }
    Ok(source)
}

/// Resolve only a verified imported bare repository; otherwise use the pre-provisioned mirror unchanged.
pub fn resolve(root: &Path, project: &str, commit: &str, mirror: &Path) -> Result<PathBuf, String> {
    if !root.is_absolute() || !lower_hex(project, 64) || !lower_hex(commit, 40) { return Err(UPLOAD_ERROR.into()); }
    if path_present(root)? { safe_dir(root)?; }
    let import_root = root.join("imports");
    if path_present(&import_root)? { safe_dir(&import_root)?; }
    let project_root = import_root.join(project);
    if path_present(&project_root)? { safe_dir(&project_root)?; }
    let imported = imported_path(root, project, commit);
    if path_present(&imported)? {
        safe_dir_chain(root, &imported)?;
        let meta_path = imported.join(".aether-import.json");
        let record: ImportRecord = super::read_json(&meta_path).map_err(|_| UPLOAD_ERROR)?;
        if record.version != 1 || record.project != project || record.commit != commit || !valid_import(&imported, &record) {
            return Err(UPLOAD_ERROR.into());
        }
        return Ok(imported);
    }
    validate_mirror(mirror)?;
    git_ok(Some(mirror), &["cat-file", "-e", &format!("{commit}^{{commit}}")], None)?;
    Ok(mirror.to_path_buf())
}

fn validate_upload(machine: &str, role: &str, upload: &Upload, now_ms: u64) -> Result<Vec<u8>, String> {
    if !label(machine) || upload.machine != machine || upload.role != role || !matches!(role, "build" | "agent")
        || !lower_hex(&upload.project, 64) || !lower_hex(&upload.commit, 40)
        || upload.base.as_ref().is_some_and(|base| !lower_hex(base, 40) || base == &upload.commit) || !lower_hex(&upload.run, 32)
        || !lower_hex(&upload.sha256, 64) || !lower_hex(&upload.chunk_sha256, 64)
        || !(12..=MAX_PACK).contains(&upload.bytes) || upload.offset > upload.bytes
        || upload.expires_ms <= now_ms || upload.expires_ms.saturating_sub(now_ms) > MAX_EXPIRY_MS {
        return Err(UPLOAD_ERROR.into());
    }
    let bytes = decode64(&upload.data).ok_or(UPLOAD_ERROR)?;
    if bytes.len() > MAX_CHUNK || aether_run::sha256(&bytes) != upload.chunk_sha256 { return Err(UPLOAD_ERROR.into()); }
    if !bytes.is_empty() && upload.offset.checked_add(bytes.len() as u64).is_none_or(|end| end > upload.bytes) {
        return Err(UPLOAD_ERROR.into());
    }
    Ok(bytes)
}

fn resolve_base(root: &Path, mirror: &Path, machine: &str, role: &str, project: &str, base: &str) -> Result<PathBuf, String> {
    if !root.is_absolute() || !lower_hex(project, 64) || !lower_hex(base, 40) {
        return Err(UPLOAD_ERROR.into());
    }
    if validate_mirror(mirror).is_ok()
        && git_ok(Some(mirror), &["cat-file", "-e", &format!("{base}^{{commit}}")], None).is_ok()
    {
        return Ok(mirror.to_path_buf());
    }
    let imported = imported_path(root, project, base);
    if !path_present(&imported)? {
        return Err(UPLOAD_ERROR.into());
    }
    safe_dir_chain(root, &imported)?;
    let record: ImportRecord = super::read_json(&imported.join(".aether-import.json"))
        .map_err(|_| UPLOAD_ERROR)?;
    if record.version != 1
        || record.machine != machine
        || record.role != role
        || record.project != project
        || record.commit != base
        || !valid_import(&imported, &record)
    {
        return Err(UPLOAD_ERROR.into());
    }
    Ok(imported)
}

fn probe(root: &Path, mirror: &Path, upload: &Upload) -> Result<Value, String> {
    if !path_present(root)? { return Ok(probe_ack(upload, 0, false)); }
    safe_dir(root)?;
    let incoming = root.join("incoming");
    if !path_present(&incoming)? { return Ok(probe_ack(upload, 0, false)); }
    safe_dir(&incoming)?;
    let project = incoming.join(&upload.project);
    if !path_present(&project)? { return Ok(probe_ack(upload, 0, false)); }
    safe_dir(&project)?;
    let guard_path = incoming.join("lock");
    let meta_guard = lock_wait(&guard_path, Duration::from_secs(LOCK_WAIT_SECS))?;
    let stage = project.join(&upload.run);
    if !path_present(&stage)? { return Ok(probe_ack(upload, 0, false)); }
    safe_dir_chain(root, &stage)?;
    ensure_child_dir(&incoming, &incoming.join(".import-locks"))?;
    let _stage_guard = lock_wait(&stage.join(".upload.lock"), Duration::from_secs(LOCK_WAIT_SECS))?;
    drop(meta_guard);
    let state_path = stage.join("upload.json");
    let Some(mut state) = read_state(&state_path)? else {
        if path_present(&stage.join("pack.bin"))? { return Err(UPLOAD_ERROR.into()); }
        return Ok(probe_ack(upload, 0, false));
    };
    if !same_upload(&state, upload) { return Err(UPLOAD_ERROR.into()); }
    if state.complete && !verified_existing_import(root, &imported_path(root, &state.project, &state.commit),
        &state.machine, &state.role, &state.project, &state.commit) {
        return Err(UPLOAD_ERROR.into());
    }
    if !state.complete && state.offset == state.bytes {
        clear_stale_atomic(&stage, ".upload.json.update")?;
        let pack_path = stage.join("pack.bin");
        reconcile_pack_file(&pack_path, state.offset)?;
        finish_import(root, mirror, &stage, &pack_path, &mut state)?;
    }
    Ok(ack(&state))
}

fn finish_import(root: &Path, mirror: &Path, stage: &Path, pack_path: &Path, state: &mut State) -> Result<(), String> {
    let bytes = crate::private_state::read_private(pack_path, MAX_PACK as usize)
        .map_err(|_| UPLOAD_ERROR)?;
    if bytes.len() as u64 != state.bytes || aether_run::sha256(&bytes) != state.sha256 || bytes.get(..4) != Some(&b"PACK"[..]) {
        return Err(UPLOAD_ERROR.into());
    }
    let incoming = root.join("incoming");
    let locks_dir = incoming.join(".import-locks");
    ensure_child_dir(&incoming, &locks_dir)?;
    let commit_lock = locks_dir.join(format!("{}-{}.lock", state.project, state.commit));
    let _commit_guard = lock_wait(&commit_lock, Duration::from_secs(MAX_GIT_SECONDS + LOCK_WAIT_SECS))?;

    let final_path = imported_path(root, &state.project, &state.commit);
    if path_present(&final_path)? {
        if !verified_existing_import(root, &final_path, &state.machine, &state.role, &state.project, &state.commit) {
            return Err(UPLOAD_ERROR.into());
        }
        state.complete = true;
        super::replace_json_atomic(stage, "upload.json", state)?;
        if path_present(pack_path)? { check_regular(pack_path)?; fs::remove_file(pack_path).map_err(|_| UPLOAD_ERROR)?; super::sync_dir(stage)?; }
        return Ok(());
    }
    let repo = stage.join("repo");
    if path_present(&repo)? {
        safe_owned_tree(&repo)?;
        fs::remove_dir_all(&repo).map_err(|_| UPLOAD_ERROR)?;
    }
    fs::create_dir(&repo).map_err(|_| UPLOAD_ERROR)?;
    fs::set_permissions(&repo, fs::Permissions::from_mode(0o700)).map_err(|_| UPLOAD_ERROR)?;
    if let Some(base) = &state.base {
        let base_repo = resolve_base(root, mirror, &state.machine, &state.role, &state.project, base)?;
        super::checkout::copy_history(&base_repo, base, &repo.join("objects"))?;
    }
    let templates = stage.join("templates");
    if path_present(&templates)? {
        safe_dir(&templates)?;
        if fs::read_dir(&templates).map_err(|_| UPLOAD_ERROR)?.next().is_some() { return Err(UPLOAD_ERROR.into()); }
    } else {
        fs::create_dir(&templates).map_err(|_| UPLOAD_ERROR)?;
        fs::set_permissions(&templates, fs::Permissions::from_mode(0o700)).map_err(|_| UPLOAD_ERROR)?;
    }
    git_ok(None, &["init", "--bare", "--quiet", "--template", templates.to_str().ok_or(UPLOAD_ERROR)?, repo.to_str().ok_or(UPLOAD_ERROR)?], None)?;
    let input = index_input(&repo, &bytes)?;
    drop(bytes);
    git_ok(Some(&repo), &["index-pack", "--strict", "--stdin", "--threads=1"], Some(input))?;
    git_ok(Some(&repo), &["cat-file", "-e", &format!("{}^{{commit}}", state.commit)], None)?;
    if let Some(base) = &state.base {
        git_ok(Some(&repo), &["cat-file", "-e", &format!("{base}^{{commit}}")], None)?;
        git_ok(Some(&repo), &["merge-base", "--is-ancestor", base, &state.commit], None)?;
    }
    git_ok(Some(&repo), &["fsck", "--strict", "--connectivity-only", "--no-reflogs", "--no-dangling", &state.commit], None)?;
    if state.role == "agent" { prepare_agent_store(&repo, &state.commit)?; }
    let record = record_from(state);
    super::write_json_atomic(&repo, ".aether-import.json", &record)?;

    let parent = root.join("imports");
    ensure_child_dir(root, &parent)?;
    let project_dir = parent.join(&state.project);
    ensure_child_dir(&parent, &project_dir)?;
    let final_path = imported_path(root, &state.project, &state.commit);
    if path_present(&final_path)? { return Err(UPLOAD_ERROR.into()); }
    fs::rename(&repo, &final_path).map_err(|_| UPLOAD_ERROR)?;
    super::sync_dir(&project_dir)?;
    state.complete = true;
    super::replace_json_atomic(stage, "upload.json", state)?;
    check_regular(pack_path)?;
    fs::remove_file(pack_path).map_err(|_| UPLOAD_ERROR)?;
    super::sync_dir(stage)?;
    Ok(())
}

/// A valid transport pack can be larger than the Codex unit's per-file
/// ceiling. Split it in the fresh, unpublished staging repository, not in
/// the service and never in the operator's mirror. On interruption the next
/// finalization re-creates this private repo from the same verified bytes.
fn prepare_agent_store(repo: &Path, commit: &str) -> Result<(), String> {
    let limit = super::agent::MAX_LOG_BYTES;
    if !lower_hex(commit, 40) { return Err(UPLOAD_ERROR.into()); }
    let next = repo.join(".agent-objects");
    let old = repo.join(".raw-objects");
    let objects = repo.join("objects");
    safe_dir(repo)?;
    if path_present(&next)? || path_present(&old)? { return Err(UPLOAD_ERROR.into()); }
    ensure_child_dir(repo, &next)?;
    let head = index_input(repo, format!("{commit}\n").as_bytes())?;
    super::checkout::pack_reachable(repo, head, &next.join("pack"), limit)
        .map_err(|_| UPLOAD_ERROR)?;
    super::sync_dir(&next)?;

    safe_owned_tree(&objects)?;
    fs::rename(&objects, &old).map_err(|_| UPLOAD_ERROR)?;
    fs::rename(&next, &objects).map_err(|_| UPLOAD_ERROR)?;
    super::checkout::inspect_object_files(repo, limit).map_err(|_| UPLOAD_ERROR)?;
    git_ok(Some(repo), &["fsck", "--strict", "--connectivity-only", "--no-reflogs", "--no-dangling", commit], None)?;
    safe_owned_tree(&old)?;
    fs::remove_dir_all(&old).map_err(|_| UPLOAD_ERROR)?;
    super::sync_dir(repo)
}

/// Do not open the upload path again after checking its digest. Feed Git
/// from a private unnamed file created inside this fresh staging repository.
fn index_input(repo: &Path, bytes: &[u8]) -> Result<File, String> {
    use std::io::Seek;
    let path = repo.join(".aether-index-input");
    let mut input = OpenOptions::new().create_new(true).mode(0o600)
        .read(true).write(true).open(&path).map_err(|_| UPLOAD_ERROR)?;
    fs::remove_file(path).map_err(|_| UPLOAD_ERROR)?;
    if input.metadata().map_err(|_| UPLOAD_ERROR)?.nlink() != 0 {
        return Err(UPLOAD_ERROR.into());
    }
    input.write_all(bytes).and_then(|_| input.rewind()).map_err(|_| UPLOAD_ERROR)?;
    Ok(input)
}

fn validate_mirror(mirror: &Path) -> Result<(), String> {
    super::checkout::validate_source_path(mirror)?;
    if git_capture(Some(mirror), &["rev-parse", "--is-bare-repository"])?.as_slice() != b"true\n"
        || git_capture(Some(mirror), &["rev-parse", "--is-shallow-repository"])?.as_slice() != b"false\n" { return Err(UPLOAD_ERROR.into()); }
    Ok(())
}

fn valid_import(repo: &Path, expected: &ImportRecord) -> bool {
    let Ok(meta) = fs::symlink_metadata(repo) else { return false };
    if !meta.is_dir() || meta.file_type().is_symlink() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 { return false; }
    let Ok(record) = super::read_json::<ImportRecord>(&repo.join(".aether-import.json")) else { return false };
    if expected.version != 1 || !label(&expected.machine) || !matches!(expected.role.as_str(), "build" | "agent")
        || !lower_hex(&expected.project, 64) || !lower_hex(&expected.commit, 40)
        || !lower_hex(&expected.run, 32) || !lower_hex(&expected.sha256, 64)
        || !(12..=MAX_PACK).contains(&expected.bytes)
        || expected.base.as_ref().is_some_and(|base| !lower_hex(base, 40))
        || super::checkout::validate_source_path(repo).is_err()
    { return false; }
    let base_valid = expected.base.as_ref().map_or(true, |base| {
        git_ok(Some(repo), &["cat-file", "-e", &format!("{base}^{{commit}}")], None).is_ok()
            && git_ok(Some(repo), &["merge-base", "--is-ancestor", base, &expected.commit], None).is_ok()
    });
    record == *expected && base_valid && git_capture(Some(repo), &["rev-parse", "--is-bare-repository"]).is_ok_and(|out| out.as_slice() == b"true\n")
        && git_ok(Some(repo), &["cat-file", "-e", &format!("{}^{{commit}}", expected.commit)], None).is_ok()
        && git_ok(Some(repo), &["fsck", "--strict", "--connectivity-only", "--no-reflogs", "--no-dangling", &expected.commit], None).is_ok()
}

fn git_command(repo: Option<&Path>) -> Result<Command, String> {
    use std::os::unix::process::CommandExt;
    let mut command = Command::new("/usr/bin/git");
    command.current_dir("/").env_clear().env("PATH", "/usr/bin:/bin").env("HOME", "/nonexistent")
        .env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ALLOW_PROTOCOL", "").env("GIT_NO_REPLACE_OBJECTS", "1").env("GIT_NO_LAZY_FETCH", "1").env("GIT_OPTIONAL_LOCKS", "0")
        .args(["-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false"]);
    if let Some(repo) = repo { command.arg(format!("--git-dir={}", repo.to_str().ok_or(UPLOAD_ERROR)?)); }
    // Git creates subdirectories as well as files during init and index-pack.
    // Set the mask in this child only, not across all protocol requests.
    unsafe { command.pre_exec(|| { libc::umask(0o077); Ok(()) }); }
    Ok(command)
}

fn git_ok(repo: Option<&Path>, args: &[&str], input: Option<File>) -> Result<(), String> {
    let mut command = git_command(repo)?;
    command.args(args).stdin(input.map(Stdio::from).unwrap_or_else(Stdio::null)).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = command.spawn().map_err(|_| UPLOAD_ERROR)?;
    let deadline = Instant::now() + Duration::from_secs(MAX_GIT_SECONDS);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return if status.success() { Ok(()) } else { Err(UPLOAD_ERROR.into()) },
            Err(_) => { let _ = child.kill(); let _ = child.wait(); return Err(UPLOAD_ERROR.into()); }
            Ok(None) => {}
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(UPLOAD_ERROR.into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn git_capture(repo: Option<&Path>, args: &[&str]) -> Result<Vec<u8>, String> {
    use std::io::Read;
    use std::sync::{Arc, Mutex};
    const LIMIT: usize = 4096;
    let mut command = git_command(repo)?;
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = command.spawn().map_err(|_| UPLOAD_ERROR)?;
    let mut stdout = child.stdout.take().ok_or(UPLOAD_ERROR)?;
    let bytes = std::sync::Arc::new(Mutex::new((Vec::new(), false)));
    let sink = Arc::clone(&bytes);
    let reader = std::thread::spawn(move || {
        let mut chunk = [0u8; 1024];
        loop {
            match stdout.read(&mut chunk) {
                Ok(0) => break,
                Ok(size) => {
                    let mut output = sink.lock().unwrap_or_else(|error| error.into_inner());
                    if output.0.len().saturating_add(size) > LIMIT { output.1 = true; }
                    else if !output.1 { output.0.extend_from_slice(&chunk[..size]); }
                }
                Err(_) => { sink.lock().unwrap_or_else(|error| error.into_inner()).1 = true; break; }
            }
        }
    });
    let deadline = Instant::now() + Duration::from_secs(MAX_GIT_SECONDS);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => { let _ = child.kill(); let _ = child.wait(); let _ = reader.join(); return Err(UPLOAD_ERROR.into()); }
        }
    };
    if reader.join().is_err() || !status.success() { return Err(UPLOAD_ERROR.into()); }
    let output = bytes.lock().unwrap_or_else(|error| error.into_inner());
    if output.1 { return Err(UPLOAD_ERROR.into()); }
    Ok(output.0.clone())
}

fn imported_path(root: &Path, project: &str, commit: &str) -> PathBuf { root.join("imports").join(project).join(format!("{commit}.git")) }
fn verified_existing_import(
    root: &Path, repo: &Path, machine: &str, role: &str, project: &str, commit: &str,
) -> bool {
    if safe_dir_chain(root, repo).is_err() { return false; }
    let Ok(record) = super::read_json::<ImportRecord>(&repo.join(".aether-import.json")) else { return false; };
    record.version == 1
        && record.machine == machine
        && record.role == role
        && record.project == project
        && record.commit == commit
        && valid_import(repo, &record)
}
fn lock_wait(path: &Path, max_wait: Duration) -> Result<File, String> {
    check_lock_file(path)?;
    let deadline = Instant::now() + max_wait;
    loop {
        match super::lock(path) {
            Ok(file) => return Ok(file),
            Err(reason) if reason == "state lock busy" && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => return Err(UPLOAD_ERROR.into()),
        }
    }
}
fn record_from(state: &State) -> ImportRecord {
    ImportRecord { version: 1, machine: state.machine.clone(), role: state.role.clone(), project: state.project.clone(), commit: state.commit.clone(),
        base: state.base.clone(), run: state.run.clone(), sha256: state.sha256.clone(), bytes: state.bytes }
}
fn state_from(upload: &Upload) -> State {
    State { version: 1, machine: upload.machine.clone(), role: upload.role.clone(), project: upload.project.clone(), commit: upload.commit.clone(),
        base: upload.base.clone(), run: upload.run.clone(), sha256: upload.sha256.clone(), bytes: upload.bytes, expires_ms: upload.expires_ms, offset: 0, complete: false }
}
fn same_upload(state: &State, upload: &Upload) -> bool {
    state.version == 1 && state.machine == upload.machine && state.role == upload.role && state.project == upload.project && state.commit == upload.commit
        && state.base == upload.base && state.run == upload.run && state.sha256 == upload.sha256 && state.bytes == upload.bytes && state.expires_ms == upload.expires_ms
}
fn read_state(path: &Path) -> Result<Option<State>, String> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(UPLOAD_ERROR.into()),
        Ok(_) => {
            check_regular(path)?;
            let state: State = super::read_json(path)?;
            if state.offset > state.bytes || (state.complete && state.offset != state.bytes) {
                return Err(UPLOAD_ERROR.into());
            }
            Ok(Some(state))
        }
    }
}
fn ack(state: &State) -> Value {
    json!({"run":state.run,"project":state.project,"commit":state.commit,"sha256":state.sha256,"bytes":state.bytes,"next_offset":state.offset,"complete":state.complete})
}
fn ensure_child_dir(parent: &Path, path: &Path) -> Result<(), String> {
    safe_dir(parent)?;
    match fs::create_dir(path) {
        Ok(()) => fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(|_| UPLOAD_ERROR.into()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => safe_dir(path),
        Err(_) => Err(UPLOAD_ERROR.into()),
    }
}
fn safe_dir(path: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|_| UPLOAD_ERROR)?;
    if !meta.is_dir() || meta.file_type().is_symlink() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 { return Err(UPLOAD_ERROR.into()); }
    Ok(())
}
fn safe_dir_chain(root: &Path, target: &Path) -> Result<(), String> {
    if !target.starts_with(root) { return Err(UPLOAD_ERROR.into()); }
    let mut current = root.to_path_buf();
    safe_dir(&current)?;
    for part in target.strip_prefix(root).map_err(|_| UPLOAD_ERROR)?.components() { current.push(part); safe_dir(&current)?; }
    Ok(())
}
fn check_regular(path: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|_| UPLOAD_ERROR)?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 || meta.nlink() != 1 { return Err(UPLOAD_ERROR.into()); }
    Ok(())
}
fn check_lock_file(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(_) => check_regular(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(UPLOAD_ERROR.into()),
    }
}
fn clear_stale_atomic(dir: &Path, name: &str) -> Result<(), String> {
    let path = dir.join(name);
    match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(UPLOAD_ERROR.into()),
        Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() && meta.uid() == unsafe { libc::geteuid() }
            && meta.mode() & 0o077 == 0 && meta.nlink() == 1 => {
            fs::remove_file(path).map_err(|_| UPLOAD_ERROR)?;
            super::sync_dir(dir)
        }
        Ok(_) => Err(UPLOAD_ERROR.into()),
    }
}
fn ensure_quota(incoming: &Path, current_stage: &Path, reserve: u64) -> Result<(), String> {
    let mut active = 0usize;
    let mut bytes = 0u64;
    let mut entries = if path_present(current_stage)? { 0usize } else { 1usize };
    for project in fs::read_dir(incoming).map_err(|_| UPLOAD_ERROR)? {
        let project = project.map_err(|_| UPLOAD_ERROR)?;
        let name = project.file_name();
        if name == "lock" || name == ".import-locks" { continue; }
        let project_path = project.path();
        safe_dir(&project_path)?;
        for run in fs::read_dir(&project_path).map_err(|_| UPLOAD_ERROR)? {
            entries += 1;
            if entries > MAX_STAGING_ENTRIES { return Err(UPLOAD_ERROR.into()); }
            let stage = run.map_err(|_| UPLOAD_ERROR)?.path();
            safe_dir(&stage)?;
            if stage == current_stage { continue; }
            match read_state(&stage.join("upload.json"))? {
                Some(state) if state.complete => {}
                Some(state) => {
                    active += 1;
                    bytes = bytes.checked_add(state.bytes).ok_or(UPLOAD_ERROR)?;
                }
                None if !path_present(&stage.join("pack.bin"))? => {}
                None => return Err(UPLOAD_ERROR.into()),
            }
        }
    }
    if active >= MAX_ACTIVE_UPLOADS || bytes.checked_add(reserve).map_or(true, |total| total > MAX_ACTIVE_BYTES) {
        return Err(UPLOAD_ERROR.into());
    }
    Ok(())
}
fn prune_expired(incoming: &Path, now_ms: u64) -> Result<(), String> {
    let mut entries = 0usize;
    for project in fs::read_dir(incoming).map_err(|_| UPLOAD_ERROR)? {
        let project = project.map_err(|_| UPLOAD_ERROR)?;
        let name = project.file_name();
        if name == "lock" || name == ".import-locks" { continue; }
        let project_path = project.path();
        safe_dir(&project_path)?;
        for run in fs::read_dir(&project_path).map_err(|_| UPLOAD_ERROR)? {
            entries += 1;
            if entries > MAX_STAGING_ENTRIES { return Err(UPLOAD_ERROR.into()); }
            let stage = run.map_err(|_| UPLOAD_ERROR)?.path();
            safe_dir(&stage)?;
            let stage_lock = stage.join(".upload.lock");
            let _stage_guard = if path_present(&stage_lock)? {
                if check_regular(&stage_lock).is_err() { continue; }
                match super::lock(&stage_lock) {
                    Ok(guard) => Some(guard),
                    Err(_) => continue,
                }
            } else {
                None
            };
            if let Some(state) = read_state(&stage.join("upload.json"))? {
                if !state.complete && state.expires_ms <= now_ms {
                    safe_owned_tree(&stage)?;
                    fs::remove_dir_all(&stage).map_err(|_| UPLOAD_ERROR)?;
                    super::sync_dir(&project_path)?;
                }
            }
        }
    }
    Ok(())
}
fn path_present(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(UPLOAD_ERROR.into()),
    }
}
fn reconcile_pack_file(path: &Path, offset: u64) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && offset == 0 => Ok(()),
        Err(_) => Err(UPLOAD_ERROR.into()),
        Ok(_) => {
            check_regular(path)?;
            let actual = fs::metadata(path).map_err(|_| UPLOAD_ERROR)?.len();
            if actual < offset { return Err(UPLOAD_ERROR.into()); }
            if actual > offset {
                let file = OpenOptions::new().write(true).custom_flags(libc::O_NOFOLLOW).open(path).map_err(|_| UPLOAD_ERROR)?;
                file.set_len(offset).and_then(|_| file.sync_all()).map_err(|_| UPLOAD_ERROR)?;
            }
            Ok(())
        }
    }
}
fn safe_owned_tree(path: &Path) -> Result<(), String> {
    let mut entries = 0usize;
    safe_owned_tree_inner(path, 0, &mut entries)
}
fn safe_owned_tree_inner(path: &Path, depth: usize, entries: &mut usize) -> Result<(), String> {
    if depth > 16 { return Err(UPLOAD_ERROR.into()); }
    let meta = fs::symlink_metadata(path).map_err(|_| UPLOAD_ERROR)?;
    if !meta.is_dir() || meta.file_type().is_symlink() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 { return Err(UPLOAD_ERROR.into()); }
    for entry in fs::read_dir(path).map_err(|_| UPLOAD_ERROR)? {
        *entries = entries.checked_add(1).ok_or(UPLOAD_ERROR)?;
        if *entries > MAX_COPY_ENTRIES { return Err(UPLOAD_ERROR.into()); }
        let child = entry.map_err(|_| UPLOAD_ERROR)?.path();
        let meta = fs::symlink_metadata(&child).map_err(|_| UPLOAD_ERROR)?;
        if meta.uid() != unsafe { libc::geteuid() } || meta.file_type().is_symlink() || meta.mode() & 0o022 != 0
            || meta.is_file() && meta.nlink() != 1 { return Err(UPLOAD_ERROR.into()); }
        if meta.is_dir() { safe_owned_tree_inner(&child, depth + 1, entries)?; }
        else if !meta.is_file() { return Err(UPLOAD_ERROR.into()); }
    }
    Ok(())
}
fn probe_ack(upload: &Upload, offset: u64, complete: bool) -> Value {
    json!({"run":upload.run,"project":upload.project,"commit":upload.commit,"sha256":upload.sha256,"bytes":upload.bytes,"next_offset":offset,"complete":complete})
}
fn label(value: &str) -> bool {
    !value.is_empty() && value.len() <= 32 && value.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && value.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric) && value.as_bytes().last().is_some_and(u8::is_ascii_alphanumeric)
}
fn lower_hex(value: &str, length: usize) -> bool { value.len() == length && value.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)) }
fn decode64(input: &str) -> Option<Vec<u8>> {
    if input.len() % 4 != 0 || input.len() > ((MAX_CHUNK + 2) / 3) * 4 { return None; }
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(bytes.len() / 4 * 3);
    for (index, chunk) in bytes.chunks_exact(4).enumerate() {
        let last = index + 1 == bytes.len() / 4;
        let a = base64_value(chunk[0])?;
        let b = base64_value(chunk[1])?;
        let c = if chunk[2] == b'=' { if !last || chunk[3] != b'=' || b & 15 != 0 { return None; } 0 } else { base64_value(chunk[2])? };
        let d = if chunk[3] == b'=' { if !last || chunk[2] != b'=' && c & 3 != 0 { return None; } 0 } else { base64_value(chunk[3])? };
        output.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' { output.push((b << 4) | (c >> 2)); }
        if chunk[3] != b'=' { output.push((c << 6) | d); }
    }
    (output.len() <= MAX_CHUNK).then_some(output)
}
fn base64_value(value: u8) -> Option<u8> {
    Some(match value { b'A'..=b'Z' => value - b'A', b'a'..=b'z' => value - b'a' + 26, b'0'..=b'9' => value - b'0' + 52, b'+' => 62, b'/' => 63, _ => return None })
}
#[cfg(test)]
fn encode64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let a = chunk[0]; let b = *chunk.get(1).unwrap_or(&0); let c = *chunk.get(2).unwrap_or(&0);
        out.push(TABLE[(a >> 2) as usize] as char);
        out.push(TABLE[(((a & 3) << 4) | (b >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[(((b & 15) << 2) | (c >> 6)) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(c & 63) as usize] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests;
