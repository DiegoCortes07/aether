//! Per-build copy of the running executable, so the observer never locks the installed exe.
//!
//! Same pattern as the terminal host (`terminal::client::launch_host`): `<root>\bin\agent-radar-observer-<hash>.exe`
//! (`<root>/bin/agent-radar-observer-<hash>` on Unix, no suffix, mode `0755`)
//! is created once per build and older observer copies are removed unless a process still runs from them (a
//! running image stays locked on Windows, so the removal fails and is skipped; on Unix the unlink succeeds and the
//! running process keeps its image). Host copies (`agent-radar-host-*`) are never
//! touched. The build identity is the host's: FNV-1a over exe size and modified time (nanos since the epoch),
//! except that the host also mixes in its protocol version, which does not apply here. Nothing launches the copy yet.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const PREFIX: &str = "agent-radar-observer-";
/// The copy that carries the orders. Each use sweeps only its own: on Unix a running one could be unlinked by the other.
const ORDERS_PREFIX: &str = "agent-radar-orders-";

/// Name of the observer copy for an executable of this size and modification time.
pub(crate) fn copy_name(size: u64, modified_nanos: u128) -> String { named(PREFIX, size, modified_nanos) }

fn named(prefix: &str, size: u64, modified_nanos: u128) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in size.to_le_bytes().iter().chain(modified_nanos.to_le_bytes().iter()) {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{prefix}{:012x}{}", hash & 0xffff_ffff_ffff, crate::platform_paths::exe(""))
}

/// True for names of observer copies, and only those. Without a suffix (Unix) the name must be exactly the prefix and
/// twelve hex digits, so the `<name>.<pid>.<n>.tmp` files of a concurrent copy are never taken for stale copies.
pub(crate) fn is_copy_name(name: &str) -> bool { is_named(PREFIX, name) }

fn is_named(prefix: &str, name: &str) -> bool {
    if cfg!(windows) {
        return name.starts_with(prefix) && name.ends_with(crate::platform_paths::exe("").as_str());
    }
    name.strip_prefix(prefix).is_some_and(|hash| hash.len() == 12 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Copies `exe` into `<data_root>\bin` once per build and returns the copy's path.
pub(crate) fn ensure_copy(exe: &Path, data_root: &Path) -> std::io::Result<PathBuf> { copy_for(PREFIX, exe, data_root) }

/// The same for the process that carries the orders.
pub(crate) fn ensure_orders_copy(exe: &Path, data_root: &Path) -> std::io::Result<PathBuf> { copy_for(ORDERS_PREFIX, exe, data_root) }

fn copy_for(prefix: &str, exe: &Path, data_root: &Path) -> std::io::Result<PathBuf> {
    let meta = std::fs::metadata(exe)?;
    let modified = meta.modified()?.duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let bin = data_root.join("bin");
    std::fs::create_dir_all(&bin)?;
    let name = named(prefix, meta.len(), modified);
    let target = bin.join(&name);
    if !is_complete(&target, meta.len()) {
        let tmp = tmp_path(&bin, &name);
        if let Err(e) = std::fs::copy(exe, &tmp) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        #[cfg(unix)]
        if let Err(e) = std::fs::set_permissions(&tmp, std::os::unix::fs::PermissionsExt::from_mode(0o755)) {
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
    remove_stale_copies(&bin, prefix, &name);
    Ok(target)
}

/// The other copies for the same use are deleted; one still running stays locked and is skipped silently.
fn remove_stale_copies(bin: &Path, prefix: &str, keep: &str) {
    let Ok(entries) = std::fs::read_dir(bin) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name != keep && is_named(prefix, &name) {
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
