//! Frozen, one-shot transfer of a completed Codex workspace as a bounded Git delta.
//! Mutable Codex files are only read as regular files; Git runs exclusively in a fresh
//! checkout built from the separately approved local source repository.

#[cfg(test)]
pub(in crate::agent) mod tests;

use super::{AgentNode, StatusRecord};
use aether_run::{agent::AgentSpec, bundle::{self, Bundle, CHUNK_BYTES, MAX_BYTES}, sha256};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const FAILURE: &str = "agent result unavailable or unsafe";
const MAX_SCAN_ENTRIES: usize = 50_000;
const MAX_SCAN_BYTES: u64 = 512 * 1024 * 1024;
const MAX_DEPTH: usize = 128;
const GIT_MEMORY_BYTES: u64 = 1024 * 1024 * 1024;
const GIT_TOTAL_SECS: u64 = 180;
const BUILD_DIRS: [&str; 10] = ["target", "node_modules", "dist", "build", "coverage", ".next", ".turbo", ".cache", ".aether-test-temp", "out"];

/// Freeze the first successful completed result. A pre-existing partial staging
/// directory is uncertainty and is never repaired by overwriting its contents.
#[cfg(test)]
pub(super) fn offer(node: &AgentNode, run: &str, attempt: u32, epoch: u64, spec_sha: &str) -> Result<Bundle, String> {
    offer_visit(node, run, attempt, epoch, spec_sha, None)
}

pub(super) fn offer_visit(node: &AgentNode, run: &str, attempt: u32, epoch: u64, spec_sha: &str,
    expected: Option<u64>) -> Result<Bundle, String> {
    if !super::valid_identity(run, attempt, epoch, spec_sha) { return Err(FAILURE.into()); }
    // Seal at most one workspace at a time, but never hold the service lock
    // during a checkout/pack: other workers need that lock to record an exit.
    let _seal = crate::worker_lock(&node.root.join("agent-seal.lock"))?;
    let (status, spec) = {
        let _guard = node.guard()?;
        node.checked(run, Some(spec_sha), false)?
    };
    ensure_completed(&status, run, attempt, epoch, spec_sha)?;
    if expected.is_some_and(|visit| visit != status.visit) { return Err(FAILURE.into()); }
    freeze(node, &spec, spec_sha, Seal::Completed(status.visit))
}

/// `Snapshot` is a copy taken while the agent may still be working; it lives under its
/// own client nonce and never occupies the folder of a final result or visit receipt.
pub(super) enum Seal { Completed(u64), Quota, Snapshot(String) }

impl Seal {
    fn folder(&self) -> String {
        match self {
            Self::Completed(0) => "result".into(),
            Self::Completed(n) => format!("result-{n}"),
            Self::Quota => "checkpoint".into(),
            Self::Snapshot(nonce) => format!("snapshots/{nonce}"),
        }
    }
}

/// Caller checked the corresponding status and holds the agent seal lock, not
/// the service lock. Only successful results and snapshots (by nonce) may reuse a previously
/// published directory here. A checkpoint is readable only after a durable suspension.
pub(super) fn freeze(node: &AgentNode, spec: &AgentSpec, spec_sha: &str, seal: Seal) -> Result<Bundle, String> {
    freeze_with(node, spec, spec_sha, seal, || Ok(()))
}

/// `before_publish` runs after the pack is built and before the folder becomes visible,
/// so a caller can discard a copy whose agent state changed while it was being sealed.
pub(super) fn freeze_with(
    node: &AgentNode, spec: &AgentSpec, spec_sha: &str, seal: Seal, before_publish: impl FnOnce() -> Result<(), String>,
) -> Result<Bundle, String> {
    let policy = node.policy.projects.get(&spec.run.project).ok_or(FAILURE)?;
    let source = super::super::incoming::source_for(&node.root, &policy.source_bare, &spec.run.project,
        &spec.run.source_sha, &node.policy.machine, "agent", policy.allow_import)?;
    super::super::checkout::validate_source_path(&source).map_err(|_| FAILURE)?;

    let run_dir = node.run_dir(&spec.run.id, 1);
    let name = seal.folder();
    let result_dir = run_dir.join(&name);
    match fs::symlink_metadata(&result_dir) {
        Ok(meta) if !matches!(seal, Seal::Quota) && meta.is_dir() && !meta.file_type().is_symlink() => {
            return load_frozen(&result_dir, spec, spec_sha).map(|(bundle, _)| bundle);
        }
        Ok(_) => return Err(FAILURE.into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
        Err(_) => return Err(FAILURE.into()),
    }
    let stage = run_dir.join(format!("{name}.pending"));
    if !matches!(fs::symlink_metadata(&stage), Err(error) if error.kind() == std::io::ErrorKind::NotFound) { return Err(FAILURE.into()); }
    fs::create_dir(&stage).map_err(|_| FAILURE)?;
    fs::set_permissions(&stage, fs::Permissions::from_mode(0o700)).map_err(|_| FAILURE)?;

    let output = build_result(node, spec, spec_sha, &source, &stage)?;
    write_new(&stage.join("pack.bin"), &output.pack)?;
    write_bundle(&stage.join("bundle.json"), &output.bundle)?;
    sync_dir(&stage)?;
    before_publish()?;
    if !matches!(fs::symlink_metadata(&result_dir), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
        return Err(FAILURE.into());
    }
    fs::rename(&stage, &result_dir).map_err(|_| FAILURE)?;
    // The rename happened in the folder that holds the result: `snapshots` for a snapshot.
    sync_dir(result_dir.parent().ok_or(FAILURE)?)?;
    Ok(output.bundle)
}

/// Return one immutable chunk. No workspace path, filenames, diagnostics, or
/// provider output is serialized into this response.
#[cfg(test)]
pub(super) fn chunk(
    node: &AgentNode, run: &str, attempt: u32, epoch: u64, spec_sha: &str, digest: &str, offset: u64,
) -> Result<Value, String> {
    chunk_visit(node, run, attempt, epoch, spec_sha, digest, offset, None)
}

pub(super) fn chunk_visit(
    node: &AgentNode, run: &str, attempt: u32, epoch: u64, spec_sha: &str, digest: &str, offset: u64,
    expected: Option<u64>,
) -> Result<Value, String> {
    if !super::valid_identity(run, attempt, epoch, spec_sha) || !lower_hex(digest, 64) { return Err(FAILURE.into()); }
    let _guard = node.guard()?;
    let (status, spec) = node.checked(run, Some(spec_sha), false)?;
    ensure_completed(&status, run, attempt, epoch, spec_sha)?;
    if expected.is_some_and(|visit| visit != status.visit) { return Err(FAILURE.into()); }
    drop(_guard);
    frozen_chunk(&node.run_dir(run, attempt).join(Seal::Completed(status.visit).folder()), &spec, spec_sha, digest, offset)
}

pub(super) fn frozen_chunk(
    dir: &Path, spec: &AgentSpec, spec_sha: &str, digest: &str, offset: u64,
) -> Result<Value, String> {
    if !lower_hex(digest, 64) { return Err(FAILURE.into()); }
    let (bundle, pack) = load_frozen(dir, spec, spec_sha)?;
    if bundle.sha256 != digest || offset > bundle.bytes { return Err(FAILURE.into()); }
    let start = usize::try_from(offset).map_err(|_| FAILURE)?;
    let end = start.saturating_add(CHUNK_BYTES).min(pack.len());
    let data = &pack[start..end];
    Ok(json!({
        "run": bundle.run, "attempt": bundle.attempt, "epoch": bundle.epoch, "spec_sha": bundle.spec_sha,
        "sha256": bundle.sha256, "offset": offset, "data": encode64(data), "chunk_sha256": sha256(data),
        "next_offset": end, "complete": end == pack.len(),
    }))
}

struct Built { bundle: Bundle, pack: Vec<u8> }

fn build_result(node: &AgentNode, spec: &AgentSpec, spec_sha: &str, source: &Path, stage: &Path) -> Result<Built, String> {
    let run_dir = node.run_dir(&spec.run.id, 1);
    let workspace = run_dir.join("checkout");
    safe_root(&workspace)?;
    let base_checkout = stage.join("base");
    fs::create_dir(&base_checkout).map_err(|_| FAILURE)?;
    fs::set_permissions(&base_checkout, fs::Permissions::from_mode(0o700)).map_err(|_| FAILURE)?;
    super::super::checkout::materialize(source, &spec.run.source_sha, &base_checkout).map_err(|_| FAILURE)?;

    let base = scan(&base_checkout, false, None)?;
    let tracked: BTreeSet<String> = base.keys().cloned().collect();
    let current = scan(&workspace, true, Some(&tracked))?;
    if !same_tree(&current, &scan(&workspace, false, Some(&tracked))?) { return Err(FAILURE.into()); }
    let mut changed: Vec<String> = base.keys().chain(current.keys()).cloned().collect::<BTreeSet<_>>()
        .into_iter().filter(|path| !same_file(base.get(path), current.get(path)))
        .filter(|path| !excluded_path(path) || base.contains_key(path)).collect();
    bundle::validate_paths(&changed).map_err(|_| FAILURE)?;
    // Use only the approved commit's ignore rules: never run Git with the
    // agent's mutable checkout, config, hooks or index as its repository.
    let git_budget = GitBudget::new();
    let mut included = Vec::with_capacity(changed.len());
    for path in changed {
        let tracked = base.contains_key(&path);
        if !tracked {
            let status = git_command(&base_checkout, &["check-ignore", "--quiet", "--no-index", "--", &path],
                None, &git_budget)?.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
                .status().map_err(|_| FAILURE)?;
            match status.code() {
                Some(0) => continue,
                Some(1) => {}
                _ => return Err(FAILURE.into()),
            }
        }
        if !safe_result_path(&path, tracked) { return Err(FAILURE.into()); }
        included.push(path);
    }
    changed = included;
    if changed.len() > bundle::MAX_FILES as usize { return Err(FAILURE.into()); }
    let changed_bytes = changed.iter().try_fold(0u64, |sum, path| {
        let bytes = current.get(path).and_then(|file| file.data.as_ref()).map_or(0, |data| data.len() as u64);
        sum.checked_add(bytes).filter(|total| *total <= MAX_BYTES).ok_or(FAILURE)
    })?;
    if changed_bytes > MAX_BYTES { return Err(FAILURE.into()); }
    for path in &changed {
        if current.get(path).and_then(|file| file.data.as_ref()).is_some_and(|data| !bundle::eligible_blob(data)) { return Err(FAILURE.into()); }
    }
    if changed.is_empty() {
        fs::remove_dir_all(&base_checkout).map_err(|_| FAILURE)?;
        let bundle = Bundle {
            version: 1, run: spec.run.id.clone(), attempt: 1, epoch: spec.run.epoch, spec_sha: spec_sha.into(),
            project: spec.run.project.clone(), base: spec.run.source_sha.clone(), commit: spec.run.source_sha.clone(),
            files: 0, bytes: 0, sha256: sha256(&[]),
        };
        bundle.check(&spec.run, spec_sha).map_err(|_| FAILURE)?;
        return Ok(Built { bundle, pack: Vec::new() });
    }
    let index = stage.join("index");
    let index_s = index.to_str().ok_or(FAILURE)?;
    git(base_checkout.as_path(), &["read-tree", &spec.run.source_sha], Some(index_s), None, &git_budget)?;
    for path in &changed {
        let full = current.get(path);
        if let Some(data) = full {
            let bytes = data.data.as_deref().ok_or(FAILURE)?;
            let oid = git_stdin(&base_checkout, &["hash-object", "-w", "--stdin"], None, bytes, &git_budget)?;
            let oid = String::from_utf8(oid).map_err(|_| FAILURE)?.trim().to_owned();
            if !lower_hex(&oid, 40) { return Err(FAILURE.into()); }
            let mode = data.mode;
            let cache = format!("{mode},{oid},{path}");
            git(&base_checkout, &["update-index", "--add", "--cacheinfo", &cache], Some(index_s), None, &git_budget)?;
        } else {
            git(&base_checkout, &["update-index", "--force-remove", "--", path], Some(index_s), None, &git_budget)?;
        }
    }
    let tree = String::from_utf8(git(&base_checkout, &["write-tree"], Some(index_s), None, &git_budget)?).map_err(|_| FAILURE)?.trim().to_owned();
    if !lower_hex(&tree, 40) { return Err(FAILURE.into()); }
    let commit = git_stdin(&base_checkout, &["commit-tree", &tree, "-p", &spec.run.source_sha], None,
        b"Aether sealed Codex result\n", &git_budget)?;
    let commit = String::from_utf8(commit).map_err(|_| FAILURE)?.trim().to_owned();
    if !lower_hex(&commit, 40) { return Err(FAILURE.into()); }
    let pack = git_limited(&base_checkout, &["pack-objects", "--stdout", "--revs"],
        Some(format!("{commit}\n^{}\n", spec.run.source_sha).as_bytes()), MAX_BYTES, None, &git_budget)?;
    if pack.len() as u64 > MAX_BYTES || pack.len() < 32 { return Err(FAILURE.into()); }
    let bundle = Bundle {
        version: 1, run: spec.run.id.clone(), attempt: 1, epoch: spec.run.epoch, spec_sha: spec_sha.into(),
        project: spec.run.project.clone(), base: spec.run.source_sha.clone(), commit, files: changed.len() as u32,
        bytes: pack.len() as u64, sha256: sha256(&pack),
    };
    bundle.check(&spec.run, spec_sha).map_err(|_| FAILURE)?;
    fs::remove_dir_all(&base_checkout).map_err(|_| FAILURE)?;
    if index.exists() { fs::remove_file(&index).map_err(|_| FAILURE)?; }
    Ok(Built { bundle, pack })
}

fn ensure_completed(status: &StatusRecord, run: &str, attempt: u32, epoch: u64, digest: &str) -> Result<(), String> {
    if status.run != run || status.attempt != attempt || status.epoch != epoch || status.spec_sha != digest
        || status.state != "ended" || status.reason.as_deref() != Some("completed") || status.exit_code != Some(0) {
        return Err(FAILURE.into());
    }
    Ok(())
}

pub(super) fn load_frozen(dir: &Path, spec: &AgentSpec, spec_sha: &str) -> Result<(Bundle, Vec<u8>), String> {
    let meta = fs::symlink_metadata(dir).map_err(|_| FAILURE)?;
    if !meta.is_dir() || meta.file_type().is_symlink() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
        return Err(FAILURE.into());
    }
    let names: Result<Vec<String>, _> = fs::read_dir(dir).map_err(|_| FAILURE)?.map(|entry| {
        entry.map(|value| value.file_name().to_string_lossy().into_owned()).map_err(|_| FAILURE)
    }).collect();
    let names = names?;
    if names.len() != 2 || !names.iter().any(|name| name == "bundle.json") || !names.iter().any(|name| name == "pack.bin") {
        return Err(FAILURE.into());
    }
    let bytes = read_private(&dir.join("bundle.json"), 16 * 1024)?;
    let bundle: Bundle = serde_json::from_slice(&bytes).map_err(|_| FAILURE)?;
    bundle.check(&spec.run, spec_sha).map_err(|_| FAILURE)?;
    let pack = read_private(&dir.join("pack.bin"), MAX_BYTES)?;
    if pack.len() as u64 != bundle.bytes || sha256(&pack) != bundle.sha256 { return Err(FAILURE.into()); }
    Ok((bundle, pack))
}

#[derive(PartialEq, Eq)]
struct FileSnapshot { digest: String, size: u64, data: Option<Vec<u8>>, mode: &'static str }

fn scan(root: &Path, retain_bytes: bool, tracked: Option<&BTreeSet<String>>) -> Result<BTreeMap<String, FileSnapshot>, String> {
    let mut out = BTreeMap::new();
    let mut entries = 0usize;
    let mut bytes = 0u64;
    walk(root, root, 0, &mut entries, &mut bytes, retain_bytes, tracked, &mut out)?;
    Ok(out)
}

fn walk(root: &Path, dir: &Path, depth: usize, entries: &mut usize, bytes: &mut u64, retain_bytes: bool,
    tracked: Option<&BTreeSet<String>>, out: &mut BTreeMap<String, FileSnapshot>) -> Result<(), String> {
    if depth > MAX_DEPTH { return Err(FAILURE.into()); }
    for entry in fs::read_dir(dir).map_err(|_| FAILURE)? {
        *entries = entries.checked_add(1).filter(|count| *count <= MAX_SCAN_ENTRIES).ok_or(FAILURE)?;
        let entry = entry.map_err(|_| FAILURE)?;
        let name = entry.file_name().into_string().map_err(|_| FAILURE)?;
        if dir == root && name == ".git" { continue; }
        if name.eq_ignore_ascii_case(".git") { return Err(FAILURE.into()); }
        let path = entry.path();
        let before = fs::symlink_metadata(&path).map_err(|_| FAILURE)?;
        let relative = path.strip_prefix(root).map_err(|_| FAILURE)?.to_str().ok_or(FAILURE)?.replace(std::path::MAIN_SEPARATOR, "/");
        let excluded = excluded_path(&relative);
        if before.is_dir() && excluded && !tracked_prefix(tracked, &relative) { continue; }
        if !before.is_dir() && excluded && tracked.is_some_and(|paths| !paths.contains(&relative) && !tracked_prefix(Some(paths), &relative)) { continue; }
        if before.file_type().is_symlink() || before.uid() != unsafe { libc::geteuid() } { return Err(FAILURE.into()); }
        if before.is_dir() {
            if before.mode() & 0o022 != 0 { return Err(FAILURE.into()); }
            walk(root, &path, depth + 1, entries, bytes, retain_bytes, tracked, out)?;
        } else if before.is_file() {
            if before.nlink() != 1 || before.mode() & 0o022 != 0 { return Err(FAILURE.into()); }
            *bytes = bytes.checked_add(before.len()).filter(|n| *n <= MAX_SCAN_BYTES).ok_or(FAILURE)?;
            let file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&path).map_err(|_| FAILURE)?;
            let opened = file.metadata().map_err(|_| FAILURE)?;
            if !opened.is_file() || opened.dev() != before.dev() || opened.ino() != before.ino() || opened.len() != before.len() { return Err(FAILURE.into()); }
            let mut data = Vec::new();
            file.take(before.len().saturating_add(1)).read_to_end(&mut data).map_err(|_| FAILURE)?;
            let after = fs::symlink_metadata(&path).map_err(|_| FAILURE)?;
            if data.len() as u64 != before.len() || after.dev() != before.dev() || after.ino() != before.ino()
                || after.len() != before.len() || after.mtime() != before.mtime() || after.mtime_nsec() != before.mtime_nsec() {
                return Err(FAILURE.into());
            }
            out.insert(relative, FileSnapshot { digest: sha256(&data), size: before.len(), data: retain_bytes.then_some(data),
                mode: if before.mode() & 0o111 != 0 { "100755" } else { "100644" } });
        } else { return Err(FAILURE.into()); }
    }
    Ok(())
}

fn tracked_prefix(tracked: Option<&BTreeSet<String>>, path: &str) -> bool {
    let Some(tracked) = tracked else { return true; };
    let prefix = format!("{path}/");
    tracked.range(prefix.clone()..).next().is_some_and(|name| name.starts_with(&prefix))
}

fn excluded_path(path: &str) -> bool {
    path.split('/').any(|part| BUILD_DIRS.contains(&part.to_ascii_lowercase().as_str()))
}

fn same_file(left: Option<&FileSnapshot>, right: Option<&FileSnapshot>) -> bool {
    match (left, right) {
        (Some(a), Some(b)) => a.digest == b.digest && a.size == b.size && a.mode == b.mode,
        (None, None) => true,
        _ => false,
    }
}

fn same_tree(left: &BTreeMap<String, FileSnapshot>, right: &BTreeMap<String, FileSnapshot>) -> bool {
    left.len() == right.len() && left.iter().all(|(path, file)| right.get(path).is_some_and(|other|
        file.digest == other.digest && file.size == other.size && file.mode == other.mode))
}

fn safe_root(path: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|_| FAILURE)?;
    if !meta.is_dir() || meta.file_type().is_symlink() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 { return Err(FAILURE.into()); }
    Ok(())
}

fn safe_result_path(path: &str, tracked: bool) -> bool {
    if !bundle::portable_path(path) { return false; }
    if tracked { return true; }
    !path.split('/').map(str::to_ascii_lowercase).any(|part| {
        let stem = part.split('.').next().unwrap_or("");
        stem == "auth" || ["secret", "secrets", "token", "tokens", "password", "passwords", "passwd", "credential", "credentials", "access_token", "refresh_token", "client_secret", "api_key", "private_key"]
            .iter().any(|prefix| {
                let tail = stem.strip_prefix(*prefix).unwrap_or("");
                stem == *prefix || tail.starts_with('_') || tail.starts_with('-')
            })
    })
}

struct GitBudget { deadline: Instant }

impl GitBudget {
    fn new() -> Self { Self { deadline: Instant::now() + Duration::from_secs(GIT_TOTAL_SECS) } }
    fn command_secs(&self) -> Result<u64, String> {
        let remaining = self.deadline.saturating_duration_since(Instant::now()).as_secs().saturating_sub(5);
        (remaining > 0).then_some(remaining.min(45)).ok_or_else(|| FAILURE.into())
    }
}

fn git(cwd: &Path, args: &[&str], index: Option<&str>, input: Option<&[u8]>, budget: &GitBudget) -> Result<Vec<u8>, String> {
    git_limited(cwd, args, input, 4 * 1024 * 1024, index, budget)
}

fn git_stdin(cwd: &Path, args: &[&str], index: Option<&str>, input: &[u8], budget: &GitBudget) -> Result<Vec<u8>, String> {
    git_limited(cwd, args, Some(input), 4096, index, budget)
}

fn git_limited(cwd: &Path, args: &[&str], input: Option<&[u8]>, limit: u64, index: Option<&str>, budget: &GitBudget) -> Result<Vec<u8>, String> {
    let mut command = git_command(cwd, args, index, budget)?;
    command.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = command.spawn().map_err(|_| FAILURE)?;
    if let Some(input) = input {
        let written = child.stdin.take().ok_or(FAILURE)?.write_all(input);
        if written.is_err() { terminate_group(&mut child); return Err(FAILURE.into()); }
    }
    let Some(stdout) = child.stdout.take() else { terminate_group(&mut child); return Err(FAILURE.into()); };
    let mut output = Vec::new();
    if stdout.take(limit.saturating_add(1)).read_to_end(&mut output).is_err() || output.len() as u64 > limit {
        terminate_group(&mut child); return Err(FAILURE.into());
    }
    let status = child.wait().map_err(|_| FAILURE)?;
    if !status.success() || output.len() as u64 > limit { return Err(FAILURE.into()); }
    Ok(output)
}

fn git_command(cwd: &Path, args: &[&str], index: Option<&str>, budget: &GitBudget) -> Result<Command, String> {
    use std::os::unix::process::CommandExt;
    let seconds = budget.command_secs()?.to_string() + "s";
    let mut command = Command::new("/usr/bin/timeout");
    command.args(["--kill-after=5s", &seconds, "/usr/bin/git"])
        .args(["-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false", "-c", "core.autocrlf=false"])
        .args(args).current_dir(cwd).env_clear().env("PATH", "/usr/bin:/bin")
        .env("HOME", "/nonexistent")
        .env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null").env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ALLOW_PROTOCOL", "").env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_NO_LAZY_FETCH", "1").env("GIT_OPTIONAL_LOCKS", "0");
    if let Some(index) = index { command.env("GIT_INDEX_FILE", index); }
    if args.first() == Some(&"commit-tree") {
        command.env("GIT_AUTHOR_NAME", "Aether sealed result").env("GIT_AUTHOR_EMAIL", "result@invalid")
            .env("GIT_COMMITTER_NAME", "Aether sealed result").env("GIT_COMMITTER_EMAIL", "result@invalid")
            .env("GIT_AUTHOR_DATE", "@1 +0000").env("GIT_COMMITTER_DATE", "@1 +0000");
    }
    // SAFETY: no shared state or allocation before exec, only process-group and resource syscalls.
    unsafe {
        command.pre_exec(|| {
            if libc::setpgid(0, 0) != 0 { return Err(std::io::Error::last_os_error()); }
            let limit = libc::rlimit { rlim_cur: GIT_MEMORY_BYTES, rlim_max: GIT_MEMORY_BYTES };
            if libc::setrlimit(libc::RLIMIT_AS, &limit) != 0 { return Err(std::io::Error::last_os_error()); }
            Ok(())
        });
    }
    Ok(command)
}

fn terminate_group(child: &mut std::process::Child) {
    if let Ok(pid) = i32::try_from(child.id()) {
        unsafe { libc::kill(-pid, libc::SIGKILL); }
    }
    let _ = child.wait();
}

pub(super) fn write_new(path: &Path, data: &[u8]) -> Result<(), String> {
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(path).map_err(|_| FAILURE)?;
    file.write_all(data).and_then(|_| file.sync_all()).map_err(|_| FAILURE.into())
}

pub(super) fn write_bundle(path: &Path, bundle: &Bundle) -> Result<(), String> {
    let data = serde_json::to_vec(bundle).map_err(|_| FAILURE)?;
    write_new(path, &data)
}

fn read_private(path: &Path, max: u64) -> Result<Vec<u8>, String> {
    let file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path).map_err(|_| FAILURE)?;
    let meta = file.metadata().map_err(|_| FAILURE)?;
    if !meta.is_file() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 || meta.nlink() != 1 || meta.len() > max { return Err(FAILURE.into()); }
    let mut bytes = Vec::new();
    file.take(max.saturating_add(1)).read_to_end(&mut bytes).map_err(|_| FAILURE)?;
    if bytes.len() as u64 != meta.len() { return Err(FAILURE.into()); }
    Ok(bytes)
}

fn sync_dir(path: &Path) -> Result<(), String> { File::open(path).and_then(|file| file.sync_all()).map_err(|_| FAILURE.into()) }
fn lower_hex(value: &str, len: usize) -> bool { value.len() == len && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) }

fn encode64(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let a = chunk[0] as usize; let b = chunk.get(1).copied().unwrap_or(0) as usize; let c = chunk.get(2).copied().unwrap_or(0) as usize;
        out.push(TABLE[a >> 2] as char); out.push(TABLE[((a & 3) << 4) | (b >> 4)] as char);
        out.push(if chunk.len() > 1 { TABLE[((b & 15) << 2) | (c >> 6)] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[c & 63] as char } else { '=' });
    }
    out
}
