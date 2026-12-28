//! Validate a returned one-parent Git result without exposing it to checkout,
//! refs, hooks, or the user's index. This module deliberately has no apply path.
use super::{source::Checkout, store::Store};
use aether_run::bundle::{self, Bundle};
use std::{fs, io::Write, path::{Path, PathBuf}};

#[cfg(test)]
mod tests;
mod export;
pub(super) use export::export_patch;

const INVALID: &str = "el resultado remoto no coincide con la ejecución aprobada";
const AMBIGUOUS: &str = "no se pudo actualizar el estado local con seguridad; la cuarentena no autoriza integrar";
const MAX_PACK: u64 = bundle::MAX_BYTES;
const MAX_INDEX: u64 = 16 * 1024 * 1024;
const MAX_SUMMARY_PATHS: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Delta { path: String, old_mode: String, new_mode: String, new_oid: Option<String> }
#[derive(Clone, Debug, PartialEq, Eq)]
struct LocalPath { path: String, kind: &'static str }

/// Validate and publish the result into a private Git quarantine under Compute's
/// data directory. The returned Spanish summary contains paths only, never blob
/// contents or Git diagnostics. It grants no authority to merge or execute.
pub(super) fn inspect(db: &Store, repo: &Checkout<'_>, bundle: &Bundle, pack: &Path) -> Result<String, String> {
    guard_git_environment()?;
    if bundle.files == 0 { return Err("el paquete vacío no necesita cuarentena".into()); }
    if !hex(&bundle.project, 64) || !hex(&bundle.run, 32) || !hex(&bundle.base, 40)
        || !hex(&bundle.commit, 40) || bundle.commit == bundle.base || bundle.bytes == 0 || bundle.bytes > MAX_PACK
    { return Err(INVALID.into()); }
    let record = db.lookup(&bundle.project, &bundle.run)?;
    let target = super::results::retained_target(db, &record, pack).map_err(|_| format!("{INVALID}: identidad de la copia retenida"))?;
    bundle.check(&record.plan.run, &target.wire_sha).map_err(|_| INVALID)?;
    if record.plan.run.recipe.name != "codex-agent" { return Err(INVALID.into()); }
    let selected_root = ensure_project(db, repo, &bundle.project, &bundle.base)?;

    let pack_bytes = read_pack(db, pack, bundle).map_err(|_| format!("{INVALID}: lectura y sello del paquete"))?;
    let source_head = git(repo.runner, repo.root, &["rev-parse", "--verify", "HEAD"])?;
    if !oid(&source_head) { return Err(AMBIGUOUS.into()); }
    let status_before = git_listing(repo.runner, repo.root, &[
        "status", "--porcelain=v1", "-z", "--no-renames", "--untracked-files=normal", "--ignored=matching",
    ])?;
    let local_paths = parse_porcelain(status_before.as_bytes()).map_err(|_| AMBIGUOUS)?;

    // Keep even the pack's absolute name short on Windows. The marker binds
    // the complete project and SHA; this globally unique run admits one result.
    let quarantine = db.dir.join("quarantine").join(&bundle.run);
    ensure_private_chain(db, &quarantine).map_err(|_| format!("{INVALID}: directorio de cuarentena"))?;
    init_bare(repo.runner, &quarantine).map_err(|_| format!("{INVALID}: repositorio aislado"))?;
    add_alternate(db, repo, &quarantine).map_err(|_| format!("{INVALID}: almacén base"))?;
    bind_quarantine(&quarantine, bundle).map_err(|_| format!("{INVALID}: vínculo de cuarentena"))?;
    if !refs_empty(&quarantine) { return Err(INVALID.into()); }
    validate_pack_header(&pack_bytes)?;
    let pack_sha1 = hex_bytes(pack_bytes.get(pack_bytes.len().saturating_sub(20)..).ok_or(INVALID)?);
    let pack_dir = quarantine.join("objects").join("pack");
    ensure_pack_dir(&pack_dir)?;
    let pack_path = pack_dir.join(format!("pack-{pack_sha1}.pack"));
    let idx_path = pack_dir.join(format!("pack-{pack_sha1}.idx"));
    prepare_or_verify_pack(repo.runner, &quarantine, &pack_path, &idx_path, &pack_bytes, &bundle.sha256, &pack_sha1)
        .map_err(|_| format!("{INVALID}: índice del paquete"))?;

    if !index_contains(&super::private::read(&idx_path, MAX_INDEX)?, &bundle.commit) {
        return Err(INVALID.into());
    }
    drop(pack_bytes);
    let parent_line = git(repo.runner, &quarantine, &["rev-list", "--parents", "-n", "1", &bundle.commit])?;
    check_parent_line(&parent_line, &bundle.commit, &bundle.base)?;
    let raw = git_listing(repo.runner, &quarantine, &[
        "diff-tree", "--raw", "--full-index", "--no-abbrev", "--no-renames", "--no-commit-id", "-r", "-z",
        &bundle.base, &bundle.commit,
    ])?;
    let deltas = parse_raw_delta(&raw).map_err(|_| format!("{INVALID}: lista de cambios"))?;
    if deltas.is_empty() || deltas.len() != bundle.files as usize { return Err(format!("{INVALID}: recuento de cambios")); }
    let paths: Vec<String> = deltas.iter().map(|d| d.path.clone()).collect();
    bundle::validate_paths(&paths).map_err(|_| INVALID)?;
    let mut total = 0u64;
    for delta in &deltas {
        if delta.old_mode != "000000" && !regular_mode(&delta.old_mode)
            || delta.new_mode != "000000" && !regular_mode(&delta.new_mode)
        { return Err("el resultado contiene enlaces o archivos Git especiales; no se abrirá".into()); }
        if let Some(oid) = &delta.new_oid {
            let size = git(repo.runner, &quarantine, &["cat-file", "-s", oid])?.trim().parse::<u64>().map_err(|_| INVALID)?;
            if size > bundle::MAX_FILE_BYTES || total.saturating_add(size) > MAX_PACK { return Err(INVALID.into()); }
            let _bytes = inspect_blob(repo.runner, &quarantine, oid, size)?;
            total = total.saturating_add(size);
        }
    }

    let status_after = git_listing(repo.runner, repo.root, &[
        "status", "--porcelain=v1", "-z", "--no-renames", "--untracked-files=normal", "--ignored=matching",
    ])?;
    let local_after = parse_porcelain(status_after.as_bytes()).map_err(|_| AMBIGUOUS)?;
    let head_after = git(repo.runner, repo.root, &["rev-parse", "--verify", "HEAD"])?;
    let root_after = crate::aether::workspace::real_path(repo.root).map_err(|_| AMBIGUOUS)?;
    let overlap = overlaps(&paths, &local_after);
    let stable = local_after == local_paths && head_after == source_head && root_after == selected_root;
    let at_base = source_head.trim() == bundle.base;
    Ok(render(&quarantine, &paths, &overlap, stable, at_base))
}

fn hex(value: &str, len: usize) -> bool {
    value.len() == len && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn oid(value: &str) -> bool { hex(value.trim(), 40) }
fn regular_mode(mode: &str) -> bool { matches!(mode, "100644" | "100755") }
fn inspect_blob(runner: &dyn crate::aether::workspace::Runner, quarantine: &Path, oid: &str, size: u64) -> Result<Vec<u8>, String> {
    if size > bundle::MAX_FILE_BYTES { return Err("el resultado contiene un archivo no elegible o demasiado grande".into()); }
    let bytes = runner.compute_quarantine_blob(quarantine, oid).map_err(|_| INVALID)?;
    if bytes.len() as u64 != size || !bundle::eligible_blob(&bytes) {
        return Err("el resultado contiene un archivo no elegible o demasiado grande".into());
    }
    Ok(bytes)
}

fn git(runner: &dyn crate::aether::workspace::Runner, root: &Path, args: &[&str]) -> Result<String, String> {
    guard_git_environment()?;
    let mut command = vec!["--no-replace-objects".to_owned()];
    command.extend(args.iter().map(|arg| (*arg).to_owned()));
    match runner.run_readonly_git(&command, root) {
        Ok((0, output)) => Ok(output),
        _ => Err(INVALID.into()),
    }
}

fn git_listing(runner: &dyn crate::aether::workspace::Runner, root: &Path, args: &[&str]) -> Result<String, String> {
    guard_git_environment()?;
    if !matches!(args.first().copied(), Some("status" | "diff-tree")) || !args.contains(&"-z") {
        return Err(INVALID.into());
    }
    match runner.compute_listing(&args.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>(), root) {
        Ok((0, output)) if output.len() <= 4 * 1024 * 1024 => Ok(output),
        _ => Err(INVALID.into()),
    }
}

fn guard_git_environment() -> Result<(), String> {
    for name in ["GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_TRACE", "GIT_TRACE_SETUP", "GIT_TRACE_PACKET",
        "GIT_TRACE_PERFORMANCE", "GIT_TRACE2", "GIT_TRACE2_EVENT", "GIT_TRACE2_PERF", "GIT_TRACE2_CONFIG_PARAMS"] {
        if std::env::var_os(name).is_some() { return Err("la configuración ambiental de Git impide una lectura aislada".into()); }
    }
    Ok(())
}

/// Run both before asking for data and again before interpreting it.
pub(super) fn ensure_project(
    db: &Store, repo: &Checkout<'_>, project: &str, base: &str,
) -> Result<PathBuf, String> {
    let selected_root = crate::aether::workspace::real_path(repo.root)?;
    let top = git(repo.runner, repo.root, &["rev-parse", "--show-toplevel"])?;
    if !selected_root.is_dir() || crate::aether::workspace::real_path(Path::new(top.trim_end()))? != selected_root
        || crate::aether::workspace::real_path(&db.dir)?.starts_with(&selected_root)
        || repo.select(Some(base))? != base {
        return Err(INVALID.into());
    }
    let key = crate::aether::workspace::real_path(Path::new(&repo.project_key()?))?;
    let location_key = aether_run::sha256(key.to_string_lossy().as_bytes());
    let exists: bool = db.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM compute_projects WHERE project_id=?1 AND location_key=?2)",
        rusqlite::params![project, location_key], |row| row.get(0),
    ).map_err(|_| INVALID)?;
    if exists { Ok(selected_root) } else { Err(INVALID.into()) }
}

/// The sealed commit lives only in the bare quarantine, not necessarily in
/// the user's object store. Compare the trees, preserving the approved parent.
pub(super) fn reviewed_tree(
    db: &Store, repo: &Checkout<'_>, bundle: &Bundle, pack: &Path, local: &str,
) -> Result<String, String> {
    const CHANGED: &str = "usa la base original si no hubo cambios o un commit hijo directo con el contenido exacto del trabajo parcial";
    if bundle.files == 0 {
        ensure_project(db, repo, &bundle.project, &bundle.base)?;
        if local != bundle.base || bundle.commit != bundle.base { return Err(CHANGED.into()); }
        return tree_for_commit(repo.runner, repo.root, local);
    }
    inspect(db, repo, bundle, pack)?;
    let bare = db.dir.join("quarantine").join(&bundle.run);
    let sealed = tree_for_commit(repo.runner, &bare, &bundle.commit)?;
    if tree_for_commit(repo.runner, repo.root, local)? != sealed
        || single_parent_for_commit(repo.runner, repo.root, local)? != bundle.base {
        return Err(CHANGED.into());
    }
    Ok(sealed)
}

/// Resolve an already-selected local commit to its tree without consulting
/// replacement refs. The caller must separately establish the commit's
/// authorization and parent relationship.
fn tree_for_commit(
    runner: &dyn crate::aether::workspace::Runner, root: &Path, commit: &str,
) -> Result<String, String> {
    if !hex(commit, 40) { return Err(INVALID.into()); }
    let exact = git(runner, root, &["rev-parse", "--verify", &format!("{commit}^{{commit}}")])?;
    if exact.trim() != commit { return Err(INVALID.into()); }
    let tree = git(runner, root, &["rev-parse", "--verify", &format!("{commit}^{{tree}}")])?;
    let tree = tree.trim();
    if !hex(tree, 40) { return Err(INVALID.into()); }
    Ok(tree.to_owned())
}

fn single_parent_for_commit(
    runner: &dyn crate::aether::workspace::Runner, root: &Path, commit: &str,
) -> Result<String, String> {
    if !hex(commit, 40) { return Err(INVALID.into()); }
    let line = git(runner, root, &["rev-list", "--parents", "-n", "1", commit])?;
    let values: Vec<_> = line.split_whitespace().collect();
    if values.len() != 2 || values[0] != commit || !hex(values[1], 40) { return Err(INVALID.into()); }
    Ok(values[1].to_owned())
}

fn read_pack(db: &Store, path: &Path, bundle: &Bundle) -> Result<Vec<u8>, String> {
    if !path.is_absolute() { return Err(INVALID.into()); }
    let root = fs::canonicalize(&db.dir).map_err(|_| INVALID)?;
    let meta = fs::symlink_metadata(path).map_err(|_| INVALID)?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() != bundle.bytes || meta.len() > MAX_PACK {
        return Err(INVALID.into());
    }
    let canonical = fs::canonicalize(path).map_err(|_| INVALID)?;
    if !canonical.starts_with(&root) { return Err(INVALID.into()); }
    let parent = path.parent().ok_or(INVALID)?;
    let mut cursor = root.clone();
    for component in parent.strip_prefix(&db.dir).map_err(|_| INVALID)?.components() {
        let std::path::Component::Normal(part) = component else { return Err(INVALID.into()); };
        cursor.push(part);
        if !super::private::safe_dir(&cursor) || fs::canonicalize(&cursor).map_err(|_| INVALID)? != cursor {
            return Err(INVALID.into());
        }
    }
    let bytes = super::private::read(&canonical, MAX_PACK).map_err(|_| INVALID)?;
    if bytes.len() as u64 != bundle.bytes || aether_run::sha256(&bytes) != bundle.sha256 { return Err(INVALID.into()); }
    Ok(bytes)
}

fn ensure_private_chain(db: &Store, destination: &Path) -> Result<(), String> {
    let root = fs::canonicalize(&db.dir).map_err(|_| INVALID)?;
    let mut path = root.clone();
    let relative = destination.strip_prefix(&db.dir).map_err(|_| INVALID)?;
    for component in relative.components() {
        let std::path::Component::Normal(part) = component else { return Err(INVALID.into()); };
        path.push(part);
        super::store::private_dir(&path).map_err(|_| INVALID)?;
        let meta = fs::symlink_metadata(&path).map_err(|_| INVALID)?;
        if !super::private::safe_dir(&path) || !meta.is_dir() || fs::canonicalize(&path).map_err(|_| INVALID)? != path {
            return Err(INVALID.into());
        }
    }
    Ok(())
}

fn init_bare(runner: &dyn crate::aether::workspace::Runner, path: &Path) -> Result<(), String> {
    let git_dir = path.join("objects");
    if git_dir.is_dir() {
        // Existing quarantine must be a bare repository created here; never repair or replace it.
        if super::private::safe_dir(&git_dir) && plain_file(&path.join("HEAD")) && safe_config(&path.join("config")) { return Ok(()); }
        return Err(INVALID.into());
    }
    if fs::read_dir(path).map_err(|_| INVALID)?.next().is_some() { return Err(INVALID.into()); }
    let text = path.to_str().filter(|s| !s.chars().any(char::is_control)).ok_or(INVALID)?;
    let mut args = vec!["init", "--bare", "--quiet", "--template="];
    args.push(text);
    git(runner, path, &args)?;
    if !super::private::safe_dir(&path.join("objects")) || !plain_file(&path.join("HEAD")) || !safe_config(&path.join("config")) { return Err(INVALID.into()); }
    Ok(())
}

fn plain_file(path: &Path) -> bool {
    super::private::length(path).is_ok_and(|length| length.is_some())
}

fn safe_config(path: &Path) -> bool {
    let Ok(bytes) = super::private::read(path, 4096) else { return false };
    let Ok(config) = std::str::from_utf8(&bytes) else { return false };
    let mut keys = Vec::new();
    let mut section = String::new();
    for line in config.lines().map(str::trim).filter(|line| !line.is_empty()) {
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_ascii_lowercase();
            if section != "core" { return false; }
        } else if section == "core" {
            let Some((key, value)) = line.split_once('=') else { return false };
            let key = key.trim().to_ascii_lowercase();
            let value = value.trim().to_ascii_lowercase();
            if !matches!((key.as_str(), value.as_str()),
                ("repositoryformatversion", "0") | ("filemode", "true" | "false")
                | ("ignorecase", "true" | "false") | ("symlinks", "true" | "false")
                | ("bare", "true") | ("logallrefupdates", "true" | "false")) { return false; }
            keys.push(key);
        } else { return false; }
    }
    let unique: std::collections::BTreeSet<_> = keys.iter().collect();
    unique.len() == keys.len() && keys.iter().any(|key| key == "repositoryformatversion") && keys.iter().any(|key| key == "bare")
}

fn bind_quarantine(path: &Path, bundle: &Bundle) -> Result<(), String> {
    let marker = path.join("binding.json");
    let expected = serde_json::to_vec(&serde_json::json!({
        "version": bundle.version, "run": bundle.run, "project": bundle.project,
        "attempt": bundle.attempt, "epoch": bundle.epoch, "spec_sha": bundle.spec_sha,
        "base": bundle.base, "commit": bundle.commit, "files": bundle.files,
        "bytes": bundle.bytes, "sha256": bundle.sha256,
    })).map_err(|_| INVALID)?;
    if super::private::length(&marker).map_err(|_| INVALID)?.is_none() {
        super::private::publish(&marker, |file| file.write_all(&expected).map_err(|_| INVALID.to_owned())).map_err(|_| INVALID)?;
    }
    if super::private::read(&marker, 4096).map_err(|_| INVALID)? != expected { return Err(INVALID.into()); }
    Ok(())
}

fn refs_empty(git_dir: &Path) -> bool {
    fn empty_tree(path: &Path, depth: usize) -> bool {
        if depth > 12 || !super::private::safe_dir(path) { return false; }
        let Ok(entries) = fs::read_dir(path) else { return false };
        for entry in entries {
            let Ok(entry) = entry else { return false };
            let Ok(kind) = entry.file_type() else { return false };
            if kind.is_symlink() || !kind.is_dir() || !empty_tree(&entry.path(), depth + 1) { return false; }
        }
        true
    }
    let refs = git_dir.join("refs");
    let packed = git_dir.join("packed-refs");
    let packed_empty = super::private::length(&packed).is_ok_and(|len| len.map_or(true, |n| n == 0));
    packed_empty && empty_tree(&refs, 0)
}

fn add_alternate(_db: &Store, repo: &Checkout<'_>, quarantine: &Path) -> Result<(), String> {
    let out = git(repo.runner, repo.root, &["rev-parse", "--path-format=absolute", "--git-path", "objects"])?;
    let objects = PathBuf::from(out.trim());
    let objects = crate::aether::workspace::real_path(&objects)?;
    if !objects.is_absolute() || !objects.is_dir() || objects.to_string_lossy().chars().any(|c| c == '\n' || c == '\r') { return Err(INVALID.into()); }
    let info = quarantine.join("objects").join("info");
    if !info.exists() { fs::create_dir(&info).map_err(|_| INVALID)?; }
    if !super::private::safe_dir(&info) { return Err(INVALID.into()); }
    let alternates = info.join("alternates");
    let value = format!("{}\n", objects.to_string_lossy().replace('\\', "/"));
    if super::private::length(&alternates).map_err(|_| INVALID)?.is_none() {
        super::private::publish(&alternates, |file| file.write_all(value.as_bytes()).map_err(|_| INVALID.to_owned())).map_err(|_| INVALID)?;
    }
    if super::private::read(&alternates, 32 * 1024).map_err(|_| INVALID)? != value.as_bytes() { return Err(INVALID.into()); }
    Ok(())
}

fn hex_bytes(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes { let byte = *byte; out.push(HEX[(byte >> 4) as usize] as char); out.push(HEX[(byte & 15) as usize] as char); }
    out
}

fn ensure_pack_dir(dir: &Path) -> Result<(), String> {
    if !dir.exists() { fs::create_dir(dir).map_err(|_| INVALID)?; }
    if super::private::safe_dir(dir) { Ok(()) } else { Err(INVALID.into()) }
}

/// After Git's strict verification, require the commit in this v2 pack
/// index, not merely resolvable via the local parent object store.
fn index_contains(index: &[u8], commit: &str) -> bool {
    const TABLE: usize = 8 + 256 * 4;
    if index.len() < TABLE || &index[..8] != b"\xfftOc\x00\x00\x00\x02" { return false; }
    let count = u32::from_be_bytes(index[TABLE - 4..TABLE].try_into().unwrap()) as usize;
    if !(1..=100_000).contains(&count) || index.len() < TABLE + count * 28 + 40 { return false; }
    index[TABLE..TABLE + count * 20].chunks_exact(20).any(|id| hex_bytes(id) == commit)
}

fn index_present(path: &Path) -> Result<bool, String> {
    match super::private::length(path).map_err(|_| INVALID)? {
        None => Ok(false),
        Some(size) if size > 0 && size <= MAX_INDEX => Ok(true),
        _ => Err(INVALID.into()),
    }
}

fn prepare_or_verify_pack(
    runner: &dyn crate::aether::workspace::Runner, git_dir: &Path, pack: &Path, idx: &Path,
    bytes: &[u8], api_sha256: &str, trailer_sha1: &str,
) -> Result<(), String> {
    let directory = pack.parent().ok_or(INVALID)?;
    let expected_pack = pack.file_name().and_then(|s| s.to_str()).ok_or(INVALID)?;
    let expected_idx = idx.file_name().and_then(|s| s.to_str()).ok_or(INVALID)?;
    let mut entries = Vec::new();
    for entry in fs::read_dir(directory).map_err(|_| INVALID)? {
        let entry = entry.map_err(|_| INVALID)?;
        let kind = entry.file_type().map_err(|_| INVALID)?;
        if kind.is_symlink() || !(entry.file_name() == expected_pack || entry.file_name() == expected_idx) {
            return Err(INVALID.into());
        }
        entries.push(entry.file_name());
    }
    if super::private::length(pack).map_err(|_| INVALID)?.is_none() {
        if !entries.is_empty() { return Err(INVALID.into()); }
        super::private::publish(pack, |file| file.write_all(bytes).map_err(|_| INVALID.to_owned())).map_err(|_| INVALID)?;
    }
    let existing = super::private::read(pack, MAX_PACK).map_err(|_| INVALID)?;
    if existing.len() != bytes.len() || aether_run::sha256(&existing) != api_sha256 || hex_bytes(existing.get(existing.len().saturating_sub(20)..).ok_or(INVALID)?) != trailer_sha1 {
        return Err(INVALID.into());
    }
    drop(existing);
    if !pack.is_absolute() { return Err(INVALID.into()); }
    let pack_text = pack.to_str().filter(|s| !s.chars().any(char::is_control)).ok_or(INVALID)?;
    if !index_present(idx)? {
        if entries.len() > 1 { return Err(INVALID.into()); }
        // Git 2.41 and later also write a `.rev` beside the index, which the exact two-file check below refuses.
        let indexed = git(runner, git_dir, &["-c", "pack.writeReverseIndex=false", "index-pack", "--strict", "--threads=1", "--index-version=2", pack_text])?;
        if indexed.trim() != trailer_sha1 { return Err(INVALID.into()); }
    } else {
        let verified = git(runner, git_dir, &["index-pack", "--verify", "--strict", "--threads=1", pack_text])?;
        if !verified.trim().is_empty() && verified.trim() != trailer_sha1 { return Err(INVALID.into()); }
        if !super::private::safe_dir(directory) { return Err(INVALID.into()); }
        if !index_present(idx)? { return Err(INVALID.into()); }
    }
    let final_pack = super::private::read(pack, MAX_PACK).map_err(|_| INVALID)?;
    if final_pack != bytes || aether_run::sha256(&final_pack) != api_sha256 { return Err(INVALID.into()); }
    let mut final_entries = Vec::new();
    for entry in fs::read_dir(directory).map_err(|_| INVALID)? {
        let entry = entry.map_err(|_| INVALID)?;
        let kind = entry.file_type().map_err(|_| INVALID)?;
        if kind.is_symlink() || !(entry.file_name() == expected_pack || entry.file_name() == expected_idx) {
            return Err(INVALID.into());
        }
        final_entries.push(entry.file_name());
    }
    if final_entries.len() != 2 || !index_present(idx)? { return Err(INVALID.into()); }
    Ok(())
}

fn parse_raw_delta(raw: &str) -> Result<Vec<Delta>, String> {
    if raw.is_empty() || !raw.ends_with('\0') { return Err(INVALID.into()); }
    let mut fields = raw[..raw.len() - 1].split('\0');
    let mut result = Vec::new();
    while let Some(header) = fields.next() {
        if header.is_empty() { return Err(INVALID.into()); }
        let path = fields.next().ok_or(INVALID)?;
        if path.is_empty() { return Err(INVALID.into()); }
        let values: Vec<_> = header.split_ascii_whitespace().collect();
        if values.len() != 5 || !values[0].starts_with(':') { return Err(INVALID.into()); }
        let old_mode = values[0].trim_start_matches(':');
        let new_mode = values[1];
        let old_oid = values[2];
        let new_oid = values[3];
        let status = values[4];
        if !matches!(status, "A" | "M" | "D" | "T") || !oid(old_oid) || !oid(new_oid)
            || !safe_relative_path(path, false)
        { return Err(INVALID.into()); }
        if status == "T" || (old_mode != "000000" && !regular_mode(old_mode))
            || (new_mode != "000000" && !regular_mode(new_mode))
        { return Err("el resultado contiene enlaces o archivos Git especiales; no se abrirá".into()); }
        if (status == "A") != (old_mode == "000000") || (status == "D") != (new_mode == "000000") {
            return Err(INVALID.into());
        }
        result.push(Delta {
            path: path.to_owned(), old_mode: old_mode.to_owned(), new_mode: new_mode.to_owned(),
            new_oid: (new_mode != "000000").then(|| new_oid.to_owned()),
        });
    }
    let mut paths: Vec<&str> = result.iter().map(|delta| delta.path.as_str()).collect();
    paths.sort_unstable();
    if paths.windows(2).any(|pair| pair[0] == pair[1]) { return Err(INVALID.into()); }
    Ok(result)
}

fn parse_porcelain(raw: &[u8]) -> Result<Vec<LocalPath>, String> {
    if raw.is_empty() { return Ok(Vec::new()); }
    if raw.last() != Some(&0) { return Err(AMBIGUOUS.into()); }
    let body = &raw[..raw.len() - 1];
    if body.is_empty() || body.split(|b| *b == 0).any(|field| field.is_empty()) { return Err(AMBIGUOUS.into()); }
    let mut result = Vec::new();
    for field in body.split(|b| *b == 0) {
        if field.len() < 4 || field[2] != b' ' { return Err(AMBIGUOUS.into()); }
        let status = &field[..2];
        if status.iter().any(|b| matches!(*b, b'R' | b'C' | b'U'))
            || status.iter().any(|b| !matches!(*b, b' ' | b'M' | b'A' | b'D' | b'T' | b'?' | b'!'))
        { return Err(AMBIGUOUS.into()); }
        let path = std::str::from_utf8(&field[3..]).map_err(|_| AMBIGUOUS)?;
        if !safe_relative_path(path, true) { return Err(AMBIGUOUS.into()); }
        let kind = match status { b"??" => "nuevo", b"!!" => "ignorado", _ => "cambiado" };
        result.push(LocalPath { path: path.to_owned(), kind });
    }
    result.sort_by(|a,b| a.path.cmp(&b.path));
    if result.windows(2).any(|pair| pair[0].path == pair[1].path) { return Err(AMBIGUOUS.into()); }
    Ok(result)
}

fn check_parent_line(line: &str, commit: &str, base: &str) -> Result<(), String> {
    let words: Vec<_> = line.split_whitespace().collect();
    if words.as_slice() == [commit, base] { Ok(()) } else { Err("el resultado no es un commit con exactamente el padre aprobado".into()) }
}

fn overlaps(returned: &[String], local: &[LocalPath]) -> Vec<(String, LocalPath)> {
    let mut found = Vec::new();
    for change in returned { for dirty in local {
        let change_key = change.to_ascii_lowercase();
        let dirty_key = dirty.path.trim_end_matches('/').to_ascii_lowercase();
        if change_key == dirty_key || change_key.strip_prefix(&dirty_key).is_some_and(|tail| tail.starts_with('/'))
            || dirty_key.strip_prefix(&change_key).is_some_and(|tail| tail.starts_with('/'))
        { found.push((change.clone(), dirty.clone())); }
    }}
    found.sort_by(|left, right| left.0.cmp(&right.0).then(left.1.path.cmp(&right.1.path)));
    found.dedup(); found
}

fn safe_relative_path(path: &str, allow_directory_slash: bool) -> bool {
    if path.is_empty() || path.starts_with('/') || path.contains('\\') || path.contains(':')
        || path.contains('\u{fffd}') || path.chars().any(char::is_control) { return false; }
    let trimmed = if allow_directory_slash { path.strip_suffix('/').unwrap_or(path) } else { path };
    !trimmed.is_empty() && trimmed.split('/').all(|part| {
        if part.is_empty() || part == "." || part == ".." || part.ends_with(['.', ' ']) { return false; }
        let stem = part.split('.').next().unwrap_or(part).to_ascii_uppercase();
        !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9" | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9")
    })
}

fn render(dir: &Path, paths: &[String], overlaps: &[(String, LocalPath)], stable: bool, at_base: bool) -> String {
    let location = display_path(&dir.to_string_lossy());
    let mut out = format!("Resultado en cuarentena; no se ejecutó ni se integró.\nRevisión manual (solo datos): {location}\nRutas recibidas: {}", paths.len());
    if at_base { out.push_str("\nHEAD coincide con la instantánea aprobada."); }
    else { out.push_str("\nHEAD no coincide con la base aprobada. Revisa las diferencias antes de integrar."); }
    if !stable { out.push_str("\nEl estado local cambió durante la comprobación: no se puede autorizar integración."); }
    out.push_str("\nCambios recibidos:");
    for path in paths.iter().take(MAX_SUMMARY_PATHS) { out.push_str(&format!("\n- {}", display_path(path))); }
    if paths.len() > MAX_SUMMARY_PATHS { out.push_str(&format!("\n… y {} más", paths.len() - MAX_SUMMARY_PATHS)); }
    if overlaps.is_empty() { out.push_str("\nNo se detectaron colisiones con cambios locales al actualizar el informe."); }
    else {
        out.push_str(&format!("\nRiesgos de colisión ({}):", overlaps.len()));
        out.push_str("\nNo se debe integrar: hay rutas coincidentes o anidadas.");
        for (remote, local) in overlaps.iter().take(MAX_SUMMARY_PATHS) {
            out.push_str(&format!("\n- {} ↔ {} ({})", display_path(remote), display_path(&local.path), local.kind));
        }
        if overlaps.len() > MAX_SUMMARY_PATHS { out.push_str(&format!("\n… y {} más", overlaps.len() - MAX_SUMMARY_PATHS)); }
    }
    out.push_str("\nNo se cambió rama, índice, worktree ni historial. Revisa los nombres en la carpeta de cuarentena; no abras ni ejecutes archivos recibidos.");
    out
}

fn display_path(path: &str) -> String {
    let mut safe = String::new();
    for byte in path.bytes() {
        if (0x20..=0x7e).contains(&byte) && byte != b'%' { safe.push(byte as char); }
        else { safe.push_str(&format!("%{byte:02X}")); }
    }
    safe
}

fn validate_pack_header(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() < 32 || bytes.len() as u64 > MAX_PACK || &bytes[..4] != b"PACK" { return Err(INVALID.into()); }
    let version = u32::from_be_bytes(bytes[4..8].try_into().map_err(|_| INVALID)?);
    let objects = u32::from_be_bytes(bytes[8..12].try_into().map_err(|_| INVALID)?);
    if !matches!(version, 2 | 3) || objects == 0 || objects > 100_000 { return Err(INVALID.into()); }
    Ok(())
}
