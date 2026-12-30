//! Creates a clean, independent worktree from a local bare repository.
//! No clone transport, alternates, hooks, filters, submodules or LFS are used.

use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
};

#[cfg(test)]
#[path = "checkout/tests.rs"]
mod tests;
pub(super) mod source_guard;
mod history;
pub(crate) use history::{copy_history, pack_reachable};

pub const MAX_CHECKOUT_ENTRIES: usize = 1_000_000;
const MAX_OBJECT_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const MAX_CACHE_ENTRIES: usize = 1_000_000;
const MAX_CACHE_BYTES: u64 = 64 * 1024 * 1024 * 1024;
const MAX_TREE_DEPTH: usize = 128;
const MAX_TREE_OUTPUT: u64 = 128 * 1024 * 1024;
const MAX_GIT_OUTPUT: u64 = 4 * 1024 * 1024;
const MAX_GIT_MEMORY: u64 = 1024 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct OfflineCache { pub cargo_registry: PathBuf, pub cargo_git: PathBuf, pub npm: PathBuf }

pub fn offline_cache(root: &Path, project: &str) -> Result<OfflineCache, String> {
    if !is_lower_hex(project, 64) { return Err("invalid project cache identity".into()); }
    let base = root.join(project);
    let paths = OfflineCache { cargo_registry: base.join("cargo/registry"), cargo_git: base.join("cargo/git"), npm: base.join("npm") };
    for path in [&paths.cargo_registry, &paths.cargo_git, &paths.npm] { validate_readonly_tree(path)?; }
    Ok(paths)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Toolchain { git: String, node: String, npm: String, cargo: String, rustc: String }

pub fn validate_toolchain(root: &Path, project: &str, observed: &BTreeMap<String, String>) -> Result<(), String> {
    let path = root.join(project).join("toolchain.json");
    let meta = fs::symlink_metadata(&path).map_err(|_| "toolchain fingerprint is missing; offline cache is empty")?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.mode() & 0o022 != 0 || meta.len() > 4096 { return Err("toolchain fingerprint is unsafe".into()); }
    let saved: Toolchain = serde_json::from_slice(&fs::read(path).map_err(|_| "toolchain fingerprint unavailable")?)
        .map_err(|_| "toolchain fingerprint is invalid")?;
    for (name, value) in [("git", saved.git), ("node", saved.node), ("npm", saved.npm), ("cargo", saved.cargo), ("rustc", saved.rustc)] {
        if value.is_empty() || observed.get(name) != Some(&value) { return Err("observed toolchain changed; offline cache is empty".into()); }
    }
    Ok(())
}

fn validate_readonly_tree(path: &Path) -> Result<(), String> {
    let mut current = PathBuf::new();
    for component in path.components() {
        current.push(component.as_os_str());
        let parent = fs::symlink_metadata(&current).map_err(|_| "offline dependency cache is missing")?;
        let shared_tmp = parent.uid() == 0 && parent.mode() & 0o1000 != 0;
        if parent.file_type().is_symlink() || (parent.mode() & 0o022 != 0 && !shared_tmp) { return Err("offline cache path contains a symlink or writable parent".into()); }
    }
    let meta = fs::symlink_metadata(path).map_err(|_| "offline dependency cache is missing")?;
    if !meta.is_dir() || meta.file_type().is_symlink() || meta.mode() & 0o022 != 0 { return Err("offline cache path is unsafe or writable".into()); }
    let mut entries = 0usize;
    let mut bytes = 0u64;
    validate_cache_contents(path, path, &mut entries, &mut bytes, 0)
}

/// Whether `path` is inside a crate that Cargo already unpacked (`src/<index>/<crate>/…`), where every folder is
/// source code: `windows-sys` has a `Security/Credentials` module.
fn unpacked_crate_source(registry: &Path, path: &Path) -> bool {
    registry.ends_with("cargo/registry")
        && path.strip_prefix(registry).is_ok_and(|inner| inner.starts_with("src") && inner.components().count() > 3)
}

// This locked dependency ships a parser module, not a token store. Match
// the exact Cargo layout and still inspect every child below it.
fn winnow_module(registry: &Path, path: &Path) -> bool {
    registry.ends_with("cargo/registry")
        && path.strip_prefix(registry) == Ok(Path::new("src/index.crates.io-1949cf8c6b5b557f/winnow-1.0.5/src/token"))
        && fs::symlink_metadata(path.join("mod.rs")).is_ok_and(|m| m.is_file())
}

fn validate_cache_contents(root: &Path, path: &Path, entries: &mut usize, bytes: &mut u64, depth: usize) -> Result<(), String> {
    if depth > MAX_TREE_DEPTH { return Err("offline cache tree is too deep".into()); }
    for entry in fs::read_dir(path).map_err(|_| "offline dependency cache unavailable")? {
        let entry = entry.map_err(|_| "offline dependency cache unavailable")?;
        *entries = entries.checked_add(1).ok_or("offline cache entry count overflow")?;
        if *entries > MAX_CACHE_ENTRIES { return Err("offline cache exceeds entry limit".into()); }
        let child = entry.path();
        let child_meta = fs::symlink_metadata(&child).map_err(|_| "offline dependency cache unavailable")?;
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if [".npmrc", ".netrc", ".ssh", "credentials", "credentials.json", "credentials.toml", "token", "token.json", "auth.json", "id_rsa", "id_ed25519"]
            .iter().any(|blocked| name == *blocked)
            && !(child_meta.is_dir() && ((name == "credentials" && unpacked_crate_source(root, &child))
                || (name == "token" && winnow_module(root, &child))))
        {
            return Err("offline cache contains credential-named data".into());
        }
        if child_meta.file_type().is_symlink() || child_meta.mode() & 0o022 != 0 { return Err("offline cache contains unsafe or writable entries".into()); }
        if child_meta.is_dir() { validate_cache_contents(root, &child, entries, bytes, depth + 1)?; }
        else if child_meta.is_file() {
            *bytes = bytes.checked_add(child_meta.len()).ok_or("offline cache size overflow")?;
            if *bytes > MAX_CACHE_BYTES { return Err("offline cache exceeds size limit".into()); }
        } else { return Err("offline cache contains a special file".into()); }
    }
    Ok(())
}

pub fn validate_source_path(path: &Path) -> Result<(), String> {
    if !path.is_absolute() { return Err("source path must be absolute".into()); }
    let mut current = PathBuf::new();
    for component in path.components() {
        match component {
            Component::RootDir => current.push("/"),
            Component::Normal(part) => current.push(part),
            _ => return Err("source path has unsafe components".into()),
        }
        let meta = fs::symlink_metadata(&current).map_err(|_| "source path unavailable")?;
        if meta.file_type().is_symlink() { return Err("source path contains a symlink".into()); }
        let shared_tmp = meta.uid() == 0 && meta.mode() & 0o1000 != 0;
        if meta.mode() & 0o022 != 0 && !shared_tmp { return Err("source path is group/world writable".into()); }
    }
    let meta = fs::symlink_metadata(path).map_err(|_| "source repository unavailable")?;
    if !meta.is_dir() || meta.file_type().is_symlink() || meta.uid() != unsafe { libc::geteuid() } {
        return Err("source repository must be a real node-owned directory".into());
    }
    if path.join("objects/info/alternates").exists() { return Err("source repository uses object alternates".into()); }
    if path.join("objects/info/http-alternates").exists() { return Err("source repository uses HTTP alternates".into()); }
    if path.join("objects/info/commit-graphs/commit-graph.promisor").exists() { return Err("partial source repository is not allowed".into()); }
    let info = path.join("objects/info");
    if info.exists() {
        for item in fs::read_dir(info).map_err(|_| "source object metadata unavailable")? {
            let item = item.map_err(|_| "source object metadata unavailable")?;
            if item.file_name().to_string_lossy().ends_with(".promisor") { return Err("partial source repository is not allowed".into()); }
        }
    }
    Ok(())
}

/// Copy a regular-file tree without preserving hard links or following symlinks.
/// The caller supplies a fresh destination; every output is owner-only.
pub fn copy_regular_tree(source: &Path, target: &Path, max_entries: usize) -> Result<(), String> {
    copy_objects(source, target, max_entries, MAX_OBJECT_BYTES)
}

/// Screen the raw mirror before accepting a unit with LimitFSIZE. This is
/// metadata only. The same bounds are applied again to the actual copy.
pub(crate) fn inspect_object_files(repo: &Path, file_limit: u64) -> Result<(), String> {
    validate_source_path(repo)?;
    ObjectBudget::new(MAX_CHECKOUT_ENTRIES, file_limit).visit(&repo.join("objects"), None, 0)
}

fn copy_objects(source: &Path, target: &Path, max_entries: usize, file_limit: u64) -> Result<(), String> {
    if max_entries == 0 { return Err("copy entry limit is zero".into()); }
    ObjectBudget::new(max_entries, file_limit).visit(source, Some(target), 0)
}

struct ObjectBudget {
    remaining_entries: usize,
    remaining_bytes: u64,
    file_limit: u64,
}

impl ObjectBudget {
    fn new(remaining_entries: usize, file_limit: u64) -> Self {
        Self { remaining_entries, remaining_bytes: MAX_OBJECT_BYTES, file_limit }
    }

    fn visit(&mut self, source: &Path, target: Option<&Path>, depth: usize) -> Result<(), String> {
        if depth > MAX_TREE_DEPTH { return Err("source object tree exceeds depth limit".into()); }
        let source_meta = fs::symlink_metadata(source).map_err(|_| "copy source unavailable")?;
        if !source_meta.is_dir() { return Err("copy source is not a real directory".into()); }
        if let Some(target) = target {
            fs::create_dir(target).map_err(|_| "copy destination is not fresh")?;
            fs::set_permissions(target, fs::Permissions::from_mode(0o700)).map_err(|_| "copy destination unavailable")?;
        }
        for entry in fs::read_dir(source).map_err(|_| "source directory unreadable")? {
            let entry = entry.map_err(|_| "source directory unreadable")?;
            self.remaining_entries = self.remaining_entries.checked_sub(1)
                .ok_or("source tree exceeds entry limit")?;
            let from = entry.path();
            let to = target.map(|dest| dest.join(entry.file_name()));
            let meta = fs::symlink_metadata(&from).map_err(|_| "source entry unavailable")?;
            if meta.file_type().is_symlink() { return Err("source tree contains a symlink".into()); }
            if meta.is_dir() {
                self.visit(&from, to.as_deref(), depth + 1)?;
            } else if meta.is_file() {
                if meta.len() > self.file_limit { return Err("source file exceeds worker limit".into()); }
                self.remaining_bytes = self.remaining_bytes.checked_sub(meta.len())
                    .ok_or("source object store exceeds 8 GiB")?;
                if let Some(to) = to { copy_object_file(&from, &to, &meta)?; }
            } else {
                return Err("source tree contains a special file".into());
            }
        }
        if let Some(target) = target {
            File::open(target).and_then(|file| file.sync_all()).map_err(|_| "destination directory sync failed")?;
        }
        Ok(())
    }
}

fn copy_object_file(from: &Path, to: &Path, meta: &fs::Metadata) -> Result<(), String> {
    let mut input = OpenOptions::new().read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(from).map_err(|_| "source file unavailable")?;
    let opened = input.metadata().map_err(|_| "source file unavailable")?;
    if !same_regular_file(meta, &opened) { return Err("source object changed before copy".into()); }
    let mut output = OpenOptions::new().write(true).create_new(true).mode(0o600)
        .open(to).map_err(|_| "destination file unavailable")?;
    // Never write a sentinel byte beyond the approved length: at the unit
    // ceiling that can deliver SIGXFSZ. Probe for growth on the input only.
    let copied = io::copy(&mut (&mut input).take(meta.len()), &mut output)
        .map_err(|_| "source file copy failed")?;
    if copied != meta.len() || input.read(&mut [0u8]).map_err(|_| "source file unavailable")? != 0
        || !input.metadata().is_ok_and(|after| same_regular_file(meta, &after))
        || !fs::symlink_metadata(from).is_ok_and(|after| same_regular_file(meta, &after)) {
        return Err("source object changed during copy".into());
    }
    output.sync_all().map_err(|_| "destination file sync failed".into())
}

pub fn materialize(repo: &Path, commit: &str, checkout: &Path) -> Result<(), String> {
    materialize_with_file_limit(repo, commit, checkout, MAX_OBJECT_BYTES)
}

pub(crate) fn materialize_with_file_limit(
    repo: &Path, commit: &str, checkout: &Path, file_limit: u64,
) -> Result<(), String> {
    if !is_lower_hex(commit, 40) { return Err("commit must be a full SHA".into()); }
    validate_source_path(repo)?;
    let checkout_meta = fs::symlink_metadata(checkout).map_err(|_| "checkout destination unavailable")?;
    if !checkout_meta.is_dir() || checkout_meta.file_type().is_symlink() || checkout_meta.uid() != unsafe { libc::geteuid() }
        || checkout_meta.mode() & 0o077 != 0 || fs::read_dir(checkout).map_err(|_| "checkout destination unavailable")?.next().is_some() {
        return Err("checkout destination must be an empty private directory".into());
    }
    let git_dir = init_detached(checkout, commit)?;
    history::copy_with_limit(repo, commit, &git_dir.join("objects"), file_limit)?;
    check_tree(&git_tree(checkout, commit)?)?;
    git(checkout, &["checkout", "--detach", "--force", commit])?;
    let head = git(checkout, &["rev-parse", "HEAD"])?;
    if String::from_utf8_lossy(&head).trim() != commit { return Err("checkout HEAD does not match approved commit".into()); }
    reject_checkout_entries(checkout)?;
    let status = git(checkout, &["status", "--porcelain", "--untracked-files=all"])?;
    if !status.is_empty() { return Err("fresh checkout is not clean".into()); }
    Ok(())
}

/// Check uncompressed, per-path size before writing any working-tree files.
/// A pack might store a single blob behind thousands of different paths.
fn check_tree(tree: &[u8]) -> Result<(), String> {
    if tree.is_empty() { return Ok(()); }
    let records = tree.strip_suffix(&[0]).ok_or("truncated git tree")?;
    let mut total = 0u64;
    for (i, record) in records.split(|b| *b == 0).enumerate() {
        if i >= MAX_CHECKOUT_ENTRIES { return Err("source checkout exceeds entry limit".into()); }
        let tab = record.iter().position(|b| *b == b'\t').ok_or("invalid git tree record")?;
        // ls-tree -r -l -z: mode, type, id, padded size, TAB, raw path, NUL.
        let header = std::str::from_utf8(&record[..tab]).map_err(|_| "invalid git header")?;
        let mut fields = header.split_ascii_whitespace();
        if !matches!(fields.next(), Some("100644" | "100755")) || fields.next() != Some("blob")
            || !fields.next().is_some_and(|oid| is_lower_hex(oid, 40)) {
            return Err("commit contains symlink, submodule, or non-regular file".into());
        }
        let bytes = fields.next().and_then(|s| s.parse::<u64>().ok()).ok_or("invalid git blob size")?;
        total = total.checked_add(bytes).ok_or("checkout byte count overflow")?;
        if fields.next().is_some() || bytes > source_guard::MAX_SOURCE_FILE_BYTES
            || total > source_guard::MAX_SOURCE_BYTES {
            return Err("expanded checkout exceeds source limit".into());
        }
        for (depth, component) in record[tab + 1..].split(|b| *b == b'/').enumerate() {
            if depth > MAX_TREE_DEPTH || component.is_empty() || component == b"." || component == b".."
                || component.eq_ignore_ascii_case(b".git") {
                return Err("unsafe or excessively deep git path".into());
            }
        }
    }
    Ok(())
}

fn init_detached(checkout: &Path, commit: &str) -> Result<PathBuf, String> {
    let git_dir = checkout.join(".git");
    fs::create_dir(&git_dir).map_err(|_| "checkout git directory unavailable")?;
    fs::set_permissions(&git_dir, fs::Permissions::from_mode(0o700)).map_err(|_| "checkout git directory unavailable")?;
    // Git needs refs/ even for a detached HEAD. Do not inherit repository metadata.
    fs::create_dir(git_dir.join("refs")).map_err(|_| "private Git refs unavailable")?;
    write_private(&git_dir.join("config"), b"[core]\n\trepositoryformatversion = 0\n\tfilemode = true\n\tbare = false\n\tlogallrefupdates = false\n")?;
    write_private(&git_dir.join("HEAD"), format!("{commit}\n").as_bytes())?;
    Ok(git_dir)
}

fn reject_promisor_files(path: &Path) -> Result<(), String> {
    for entry in fs::read_dir(path).map_err(|_| "copied object store unavailable")? {
        let entry = entry.map_err(|_| "copied object store unavailable")?;
        if entry.file_name().to_string_lossy().ends_with(".promisor") { return Err("partial/promisor Git objects are not allowed".into()); }
        let meta = fs::symlink_metadata(entry.path()).map_err(|_| "copied object store unavailable")?;
        if meta.is_dir() { reject_promisor_files(&entry.path())?; }
    }
    Ok(())
}

fn reject_checkout_entries(root: &Path) -> Result<(), String> {
    for entry in fs::read_dir(root).map_err(|_| "checkout unavailable")? {
        let entry = entry.map_err(|_| "checkout unavailable")?;
        if entry.file_name() == ".git" { continue; }
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).map_err(|_| "checkout entry unavailable")?;
        if meta.file_type().is_symlink() { return Err("checkout contains a symlink".into()); }
        if meta.is_dir() { reject_checkout_entries(&path)?; }
        else if meta.is_file() {
            let mut input = File::open(&path).map_err(|_| "checkout file unavailable")?;
            let mut prefix = [0u8; 64];
            let size = input.read(&mut prefix).map_err(|_| "checkout file unreadable")?;
            if prefix[..size].starts_with(b"version https://git-lfs.github.com/spec/v1") { return Err("Git LFS pointer found in approved commit".into()); }
        } else { return Err("checkout contains a special file".into()); }
    }
    Ok(())
}

pub const RELEASE_OUTPUTS: [&str; 5] = aether_run::deliver::LINUX_FILES;
pub const WINDOWS_RELEASE_OUTPUTS: [&str; 5] = aether_run::windows_release::FILES;
pub const DELIVER_OUTPUTS: [&str; 10] = aether_run::deliver::ALL_FILES;

pub(crate) const MAX_OUTPUT: u64 = 128 * 1024 * 1024;

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OutputStamp {
    pub bytes: u64,
    pub sha256: Option<String>,
}

pub(crate) fn release_outputs(recipe: &str) -> Option<&'static [&'static str]> {
    match recipe {
        "release" => Some(&RELEASE_OUTPUTS),
        aether_run::windows_release::RECIPE => Some(&WINDOWS_RELEASE_OUTPUTS),
        aether_run::deliver::RECIPE => Some(&DELIVER_OUTPUTS),
        _ => None,
    }
}

pub(crate) fn release_relative(name: &str, recipe: &str) -> PathBuf {
    if recipe == aether_run::windows_release::RECIPE
        || (recipe == aether_run::deliver::RECIPE && aether_run::deliver::is_windows_file(name))
    {
        let base = if name == "aether-worktrees.exe" { "crates/aether-worktrees" } else { "src-tauri" };
        return Path::new(base).join("target/x86_64-pc-windows-gnu/release").join(name);
    }
    let base = if name == "aether-worktrees" { "crates/aether-worktrees" } else { "src-tauri" };
    Path::new(base).join("target/release").join(name)
}

const DEBUG_TARGET_CRATES: [&str; 5] = [
    "src-tauri",
    "crates/aether-desktop",
    "crates/aether-run",
    "crates/aether-worktrees",
    "crates/aether-node",
];

/// Remove `<crate>/target/debug` between full tests and release builds so disk stays within budget.
/// Never follows symlinks or modifies anything outside the private checkout.
pub(crate) fn clean_debug_targets(checkout: &Path) -> Result<(), String> {
    let checkout_meta = fs::symlink_metadata(checkout).map_err(|_| "checkout unavailable")?;
    if !checkout_meta.is_dir()
        || checkout_meta.file_type().is_symlink()
        || checkout_meta.uid() != unsafe { libc::geteuid() }
    {
        return Err("checkout directory is unsafe".into());
    }
    let root = fs::canonicalize(checkout).map_err(|_| "checkout unavailable")?;
    for crate_dir in DEBUG_TARGET_CRATES {
        let relative = Path::new(crate_dir).join("target/debug");
        let mut current = root.clone();
        let mut found = true;
        for component in relative.components() {
            if !matches!(component, Component::Normal(_)) {
                return Err("debug target path is unsafe".into());
            }
            current.push(component.as_os_str());
            let meta = match fs::symlink_metadata(&current) {
                Ok(meta) => meta,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    found = false;
                    break;
                }
                Err(_) => return Err("debug target path unavailable".into()),
            };
            if meta.file_type().is_symlink()
                || !meta.is_dir()
                || meta.uid() != unsafe { libc::geteuid() }
            {
                return Err("debug target path is unsafe".into());
            }
        }
        if found {
            fs::remove_dir_all(&current).map_err(|_| "failed to clean debug target")?;
        }
    }
    Ok(())
}

pub fn collect_release_outputs(checkout: &Path, evidence: &Path) -> Result<(), String> {
    collect_recipe_outputs(checkout, evidence, "release")
}

pub fn collect_deliver_outputs(checkout: &Path, evidence: &Path) -> Result<(), String> {
    collect_recipe_outputs(checkout, evidence, aether_run::deliver::RECIPE)
}

pub(crate) fn collect_recipe_outputs(checkout: &Path, evidence: &Path, recipe: &str) -> Result<(), String> {
    use crate::private_state::{private_regular, same_file_state};
    let files = release_outputs(recipe).ok_or("unsupported release recipe")?;
    let checkout_meta = fs::symlink_metadata(checkout).map_err(|_| "checkout unavailable")?;
    if !checkout_meta.is_dir() || checkout_meta.uid() != unsafe { libc::geteuid() } {
        return Err("checkout directory is unsafe".into());
    }
    let root = fs::canonicalize(checkout).map_err(|_| "checkout unavailable")?;
    let evidence_meta = fs::symlink_metadata(evidence).map_err(|_| "evidence directory unavailable")?;
    if !evidence_meta.is_dir() || evidence_meta.file_type().is_symlink() || evidence_meta.uid() != unsafe { libc::geteuid() }
        || evidence_meta.mode() & 0o077 != 0 { return Err("evidence directory is unsafe".into()); }
    let mut stamps = BTreeMap::new();
    for &name in files {
        let source = root.join(release_relative(name, recipe));
        let (input, before) = open_release_source(&root, &source)?;
        if before.len() > MAX_OUTPUT {
            if matches!(recipe, aether_run::windows_release::RECIPE | aether_run::deliver::RECIPE) {
                return Err("release output exceeds the validated transfer limit".into());
            }
            verify_release_source(&root, &source, &input, &before)?;
            verify_evidence_directory(evidence, &evidence_meta)?;
            stamps.insert(name.to_owned(), OutputStamp { bytes: before.len(), sha256: None });
            continue;
        }
        verify_evidence_directory(evidence, &evidence_meta)?;
        let destination = evidence.join(name);
        // Reuse one bounded buffer for the independent readback. The source
        // may be hard-linked to Cargo's deps/, but never to the private copy.
        let length = usize::try_from(before.len()).map_err(|_| "release output exceeds copy limit")?;
        let mut bytes = vec![0; length];
        (&input).read_exact(&mut bytes).map_err(|_| "release output copy failed")?;
        verify_release_source(&root, &source, &input, &before)?;
        let digest = aether_run::sha256(&bytes);
        let is_windows = recipe == aether_run::windows_release::RECIPE
            || (recipe == aether_run::deliver::RECIPE && aether_run::deliver::is_windows_file(name));
        if is_windows && !aether_run::windows_release::valid_exe(&bytes) {
            return Err("Windows release output is not a valid x64 PE executable".into());
        }
        let mut output = OpenOptions::new().read(true).write(true).create_new(true).mode(0o600)
            .open(&destination).map_err(|_| "release evidence destination already exists")?;
        output.write_all(&bytes).map_err(|_| "release output copy failed")?;
        output.sync_all().map_err(|_| "release evidence sync failed")?;
        let output_before = output.metadata().map_err(|_| "release evidence unavailable")?;
        if !private_regular(&output_before) || output_before.len() != before.len() {
            return Err("release evidence file is unsafe".into());
        }
        output.seek(SeekFrom::Start(0)).map_err(|_| "release evidence unavailable")?;
        output.read_exact(&mut bytes).map_err(|_| "release evidence unavailable")?;
        let output_after = output.metadata().map_err(|_| "release evidence unavailable")?;
        let output_path = fs::symlink_metadata(&destination).map_err(|_| "release evidence unavailable")?;
        if aether_run::sha256(&bytes) != digest
            || !same_file_state(&output_before, &output_after)
            || !same_file_state(&output_before, &output_path)
            || verify_evidence_directory(evidence, &evidence_meta).is_err() {
            return Err("release output changed during copy".into());
        }
        verify_release_source(&root, &source, &input, &before)?;
        stamps.insert(name.to_owned(), OutputStamp { bytes: before.len(), sha256: Some(digest) });
    }
    // Pin the bytes once, before the terminal receipt. A later chunk must
    // not establish a new digest for files modified after the sandbox exited.
    verify_evidence_directory(evidence, &evidence_meta)?;
    let current = fs::symlink_metadata(checkout).map_err(|_| "checkout unavailable")?;
    if !current.is_dir() || current.dev() != checkout_meta.dev() || current.ino() != checkout_meta.ino() {
        return Err("checkout directory changed".into());
    }
    super::write_json_atomic(evidence,"outputs.json",&stamps)?;
    verify_evidence_directory(evidence, &evidence_meta)?;
    File::open(evidence).and_then(|file| file.sync_all()).map_err(|_| "evidence directory sync failed".into())
}

fn open_release_source(root: &Path, source: &Path) -> Result<(File, fs::Metadata), String> {
    reject_symlink_components(root, source)?;
    let file = OpenOptions::new().read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(source).map_err(|_| "release output unavailable")?;
    let metadata = file.metadata().map_err(|_| "release output unavailable")?;
    let path_metadata = fs::symlink_metadata(source).map_err(|_| "release output unavailable")?;
    let canonical = fs::canonicalize(source).map_err(|_| "release output unavailable")?;
    if !metadata.is_file() || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.len() == 0 || !canonical.starts_with(root)
        || !same_regular_file(&metadata, &path_metadata) {
        return Err("required release output is not a bounded regular file".into());
    }
    Ok((file, metadata))
}

fn verify_release_source(root: &Path, source: &Path, file: &File, before: &fs::Metadata) -> Result<(), String> {
    reject_symlink_components(root, source)?;
    let after = file.metadata().map_err(|_| "release output unavailable")?;
    let path_metadata = fs::symlink_metadata(source).map_err(|_| "release output unavailable")?;
    let canonical = fs::canonicalize(source).map_err(|_| "release output unavailable")?;
    if !canonical.starts_with(root) || !same_regular_file(before, &after) || !same_regular_file(before, &path_metadata) {
        return Err("release output changed during collection".into());
    }
    Ok(())
}

fn same_regular_file(left: &fs::Metadata, right: &fs::Metadata) -> bool {
    left.is_file() && right.is_file() && !right.file_type().is_symlink()
        && left.dev() == right.dev() && left.ino() == right.ino() && left.uid() == right.uid()
        && left.mode() == right.mode() && left.len() == right.len() && left.nlink() == right.nlink()
        && left.mtime() == right.mtime() && left.mtime_nsec() == right.mtime_nsec()
        && left.ctime() == right.ctime() && left.ctime_nsec() == right.ctime_nsec()
}

fn verify_evidence_directory(path: &Path, original: &fs::Metadata) -> Result<(), String> {
    let current = fs::symlink_metadata(path).map_err(|_| "evidence directory unavailable")?;
    if !current.is_dir() || current.file_type().is_symlink() || current.uid() != unsafe { libc::geteuid() }
        || current.mode() & 0o077 != 0 || current.dev() != original.dev() || current.ino() != original.ino() {
        return Err("evidence directory is unsafe".into());
    }
    Ok(())
}

fn reject_symlink_components(root: &Path, path: &Path) -> Result<(), String> {
    let relative = path.strip_prefix(root).map_err(|_| "release output escapes checkout")?;
    let mut current = root.to_path_buf();
    for component in relative.components() {
        if !matches!(component, Component::Normal(_)) { return Err("release output path is unsafe".into()); }
        current.push(component.as_os_str());
        let meta = fs::symlink_metadata(&current).map_err(|_| "required release output missing")?;
        if meta.file_type().is_symlink() { return Err("release output path contains a symlink".into()); }
    }
    Ok(())
}

fn git(checkout: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    git_output(checkout, args, MAX_GIT_OUTPUT)
}

fn git_tree(checkout: &Path, commit: &str) -> Result<Vec<u8>, String> {
    git_output(checkout, &["ls-tree", "-r", "-l", "-z", commit], MAX_TREE_OUTPUT)
}

fn git_output(checkout: &Path, args: &[&str], max_output: u64) -> Result<Vec<u8>, String> {
    git_with_input(checkout, args, max_output, None)
}

fn git_with_input(checkout: &Path, args: &[&str], max_output: u64, input: Option<File>) -> Result<Vec<u8>, String> {
    use std::os::unix::process::CommandExt;
    let mut command = Command::new("/usr/bin/timeout");
    command.args(["--kill-after=5s", "45s", "/usr/bin/git"])
        .args(["-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false", "-c", "core.autocrlf=false", "-c", "core.symlinks=false", "-C"])
        .arg(checkout).args(args).env_clear().env("PATH", "/usr/bin:/bin")
        .env("HOME", "/nonexistent").env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null").env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_TERMINAL_PROMPT", "0").env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_NO_LAZY_FETCH", "1").env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(input.map_or_else(Stdio::null, Stdio::from)).stdout(Stdio::piped()).stderr(Stdio::null());
    // SAFETY: pre-exec uses only async-signal-safe calls and captures no shared state.
    unsafe {
        command.pre_exec(|| {
            // A group-writable SSH login umask must not weaken the private checkout.
            libc::umask(0o077);
            if libc::setpgid(0, 0) != 0 { return Err(io::Error::last_os_error()); }
            let limit = libc::rlimit { rlim_cur: MAX_GIT_MEMORY, rlim_max: MAX_GIT_MEMORY };
            if libc::setrlimit(libc::RLIMIT_AS, &limit) != 0 { return Err(io::Error::last_os_error()); }
            Ok(())
        });
    }
    let mut child = command.spawn().map_err(|_| "fixed timeout or git executable unavailable")?;
    let mut output = Vec::new();
    let Some(stdout) = child.stdout.take() else {
        terminate_git_group(&mut child);
        return Err("git output unavailable".into());
    };
    if stdout.take(max_output.saturating_add(1)).read_to_end(&mut output).is_err()
        || output.len() as u64 > max_output {
        terminate_git_group(&mut child);
        return Err("local Git output exceeded its bound".into());
    }
    if !child.wait().map_err(|_| "local Git command failed")?.success() { return Err("local Git command failed or timed out".into()); }
    Ok(output)
}

fn terminate_git_group(child: &mut std::process::Child) {
    if let Ok(pid) = i32::try_from(child.id()) { unsafe { libc::kill(-pid, libc::SIGKILL); } }
    let _ = child.wait();
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(path).map_err(|_| "private git metadata unavailable")?;
    file.write_all(bytes).and_then(|_| file.sync_all()).map_err(|_| "private git metadata write failed".into())
}

fn is_lower_hex(value: &str, length: usize) -> bool { value.len() == length && value.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)) }
