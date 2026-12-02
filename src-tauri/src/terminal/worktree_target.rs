//! Locate the shared Cargo target using Git's linked-worktree metadata, without running a command.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

fn pointer(file: &Path) -> Option<String> {
    if !fs::symlink_metadata(file).ok()?.is_file() { return None; }
    let mut text = String::new();
    fs::File::open(file).ok()?.take(8193).read_to_string(&mut text).ok()?;
    let line = text.trim_end_matches(['\r', '\n']);
    (text.len() <= 8192 && !line.is_empty() && !line.chars().any(char::is_control)).then(|| line.to_owned())
}

fn local(path: &Path) -> bool {
    crate::verify::exec::location_problem(path, &crate::verify::exec::drive_is_remote).is_none()
}

pub(crate) fn for_checkout(cwd: &Path) -> Option<PathBuf> {
    let cwd = cwd.canonicalize().ok().filter(|p| local(p))?;
    let dot_git = cwd.ancestors().find_map(|dir| {
        let entry = dir.join(".git");
        match fs::symlink_metadata(&entry) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            result => Some(result.ok().filter(|meta| meta.is_file()).map(|_| entry)),
        }
    })??;
    let gitdir = pointer(&dot_git)?;
    let admin = dot_git.parent()?.join(gitdir.strip_prefix("gitdir: ")?);
    if !local(&admin) { return None; }
    let admin = admin.canonicalize().ok().filter(|p| local(p))?;
    let worktrees = admin.parent()?;
    let common = worktrees.parent()?;
    if worktrees.file_name()? != OsStr::new("worktrees") || common.file_name()? != OsStr::new(".git") {
        return None;
    }
    // Git writes a two-way registration. A submodule or stray .git pointer is not a linked worktree.
    let backlink = admin.join(pointer(&admin.join("gitdir"))?);
    let common_pointer = admin.join(pointer(&admin.join("commondir"))?);
    if !local(&backlink) || !local(&common_pointer)
        || backlink.canonicalize().ok()? != dot_git || common_pointer.canonicalize().ok()? != common {
        return None;
    }
    let repo = common.parent()?;
    let mut target_name = repo.file_name()?.to_os_string();
    target_name.push(".aether-target");
    let target = repo.with_file_name(target_name);
    match fs::symlink_metadata(&target) {
        Ok(meta) if meta.is_dir() && target.canonicalize().ok()? == target => Some(target),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Some(target),
        _ => None,
    }
}
