//! Per-build copy of the running executable, so the observer never locks the installed exe.
//!
//! Same pattern as the terminal host (`terminal::client::launch_host`): `<root>\bin\agent-radar-observer-<hash>.exe`
//! is created once per build and older observer copies are removed unless a process still runs from them (a
//! running image stays locked, so the removal fails and is skipped). Host copies (`agent-radar-host-*`) are never
//! touched. The build identity is the host's: FNV-1a over exe size and modified time (nanos since the epoch),
//! except that the host also mixes in its protocol version, which does not apply here. Nothing launches the copy yet.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const PREFIX: &str = "agent-radar-observer-";
const SUFFIX: &str = ".exe";

/// Name of the observer copy for an executable of this size and modification time.
pub(crate) fn copy_name(size: u64, modified_nanos: u128) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in size.to_le_bytes().iter().chain(modified_nanos.to_le_bytes().iter()) {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{PREFIX}{:012x}{SUFFIX}", hash & 0xffff_ffff_ffff)
}

/// True for names of observer copies, and only those.
pub(crate) fn is_copy_name(name: &str) -> bool {
    name.starts_with(PREFIX) && name.ends_with(SUFFIX)
}

/// Copies `exe` into `<data_root>\bin` once per build and returns the copy's path.
pub(crate) fn ensure_copy(exe: &Path, data_root: &Path) -> std::io::Result<PathBuf> {
    let meta = std::fs::metadata(exe)?;
    let modified = meta.modified()?.duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let bin = data_root.join("bin");
    std::fs::create_dir_all(&bin)?;
    let name = copy_name(meta.len(), modified);
    let target = bin.join(&name);
    if !is_complete(&target, meta.len()) {
        let tmp = tmp_path(&bin, &name);
        if let Err(e) = std::fs::copy(exe, &tmp) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        if std::fs::rename(&tmp, &target).is_err() {
            let _ = std::fs::remove_file(&tmp);
            // A racing caller may have installed the same build; a wrong (e.g. running) file is an error.
            if !is_complete(&target, meta.len()) {
                return Err(std::io::Error::new(std::io::ErrorKind::Other, "observer copy failed"));
            }
        }
    }
    remove_stale_copies(&bin, &name);
    Ok(target)
}

/// Other observer copies are deleted; one still running stays locked and is skipped silently.
fn remove_stale_copies(bin: &Path, keep: &str) {
    let Ok(entries) = std::fs::read_dir(bin) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name != keep && is_copy_name(&name) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// An existing copy counts only when it is a file of the source's length (a truncated one is replaced).
fn is_complete(target: &Path, len: u64) -> bool {
    std::fs::metadata(target).map_or(false, |m| m.is_file() && m.len() == len)
}

/// Temp path unique per call (pid + process-wide counter), so threads never share one.
pub(crate) fn tmp_path(bin: &Path, name: &str) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    bin.join(format!("{name}.{}.{n}.tmp", std::process::id()))
}

#[cfg(test)]
mod tests;
