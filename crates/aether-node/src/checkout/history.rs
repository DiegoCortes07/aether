//! A clean HEAD alone does not isolate Git objects. Repack from exactly one
//! root before a checkout or incremental import can expose the object store.
use super::*;

const FAILED: &str = "approved Git history unavailable or outside its limits";

pub(crate) fn copy_history(repo: &Path, commit: &str, target: &Path) -> Result<(), String> {
    copy_with_limit(repo, commit, target, MAX_OBJECT_BYTES)
}

pub(super) fn copy_with_limit(repo: &Path, commit: &str, target: &Path, file_limit: u64) -> Result<(), String> {
    if !is_lower_hex(commit, 40) { return Err(FAILED.into()); }
    validate_source_path(repo)?;
    // Never run Git with the mirror's refs, replacement history, hooks or
    // config. The source copy lives inside this fresh, unpublished target.
    fs::create_dir(target).map_err(|_| FAILED)?;
    fs::set_permissions(target, fs::Permissions::from_mode(0o700)).map_err(|_| FAILED)?;
    let stage = target.join(".source");
    fs::create_dir(&stage).map_err(|_| FAILED)?;
    fs::set_permissions(&stage, fs::Permissions::from_mode(0o700)).map_err(|_| FAILED)?;
    let original = fs::symlink_metadata(&stage).map_err(|_| FAILED)?;
    let result = repack(repo, commit, &stage, &target.join("pack"), file_limit);
    // Only discard our own newly created copy, never the original or an
    // existing destination. Failure to clean up blocks publication.
    let current = fs::symlink_metadata(&stage).map_err(|_| FAILED)?;
    if !current.is_dir() || current.dev() != original.dev() || current.ino() != original.ino() {
        return Err(FAILED.into());
    }
    fs::remove_dir_all(&stage).map_err(|_| FAILED)?;
    result?;
    crate::sync_dir(target)
}

fn repack(repo: &Path, commit: &str, stage: &Path, output: &Path, file_limit: u64) -> Result<(), String> {
    let git_dir = init_detached(stage, commit)?;
    let input = git_dir.join("objects");
    copy_objects(&repo.join("objects"), &input, MAX_CHECKOUT_ENTRIES, file_limit)?;
    validate_source_path(&git_dir)?;
    reject_promisor_files(&input)?;
    let head = File::open(git_dir.join("HEAD")).map_err(|_| FAILED)?;
    pack_reachable(stage, head, output, file_limit)
}

/// Only for a newly initialized private stage (never an operator's repository).
/// The input is one validated 40-hex commit, with no refs or exclusions.
/// Recompute deltas so sibling branches are not a source of extra bases.
pub(crate) fn pack_reachable(stage: &Path, head: File, output: &Path, file_limit: u64) -> Result<(), String> {
    fs::create_dir(output).map_err(|_| FAILED)?;
    fs::set_permissions(output, fs::Permissions::from_mode(0o700)).map_err(|_| FAILED)?;
    let prefix = fs::canonicalize(output).map_err(|_| FAILED)?.join("pack");
    let args = [
        "-c", "core.commitGraph=false", "-c", "pack.useBitmaps=false",
        "pack-objects", "--revs", "--quiet", "--threads=1", "--no-reuse-delta",
        "--max-pack-size=48m", prefix.to_str().ok_or(FAILED)?,
    ];
    git_with_input(stage, &args, MAX_GIT_OUTPUT, Some(head))?;
    let mut bytes = 0u64;
    let mut packs = 0usize;
    for entry in fs::read_dir(output).map_err(|_| FAILED)? {
        let path = entry.map_err(|_| FAILED)?.path();
        let info = fs::symlink_metadata(&path).map_err(|_| FAILED)?;
        bytes = bytes.checked_add(info.len()).ok_or(FAILED)?;
        if !info.is_file() || info.uid() != unsafe { libc::geteuid() } || info.nlink() != 1
            || info.len() == 0 || info.len() > file_limit || bytes > MAX_OBJECT_BYTES {
            return Err(FAILED.into());
        }
        if path.extension().and_then(|e| e.to_str()) == Some("pack") {
            packs += 1;
            if !path.with_extension("idx").is_file() { return Err(FAILED.into()); }
        }
        File::open(path).and_then(|f| f.sync_all()).map_err(|_| FAILED)?;
    }
    if packs == 0 { return Err(FAILED.into()); }
    crate::sync_dir(output)
}
