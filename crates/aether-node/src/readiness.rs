//! Conservative, local checks for an already provisioned Linux build worker.

use std::{ffi::CString, os::unix::ffi::OsStrExt, path::Path};

#[cfg(test)]
mod tests;

/// Require 40 GiB available for the disposable checkout, Rust targets, logs, and evidence.
pub(crate) const MIN_FREE_BYTES: u64 = 40 * 1024 * 1024 * 1024;

pub(crate) fn ensure_target_space(path: &Path) -> Result<(), String> {
    let path = CString::new(path.as_os_str().as_bytes()).map_err(|_| "target volume unavailable")?;
    let mut stats = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: path is NUL-terminated and stats points to writable storage for statvfs.
    if unsafe { libc::statvfs(path.as_ptr(), stats.as_mut_ptr()) } != 0 {
        return Err("target volume capacity unavailable".into());
    }
    // SAFETY: statvfs initialized the structure after returning zero.
    let stats = unsafe { stats.assume_init() };
    let bytes = u64::try_from(stats.f_bavail).ok()
        .and_then(|available| u64::try_from(stats.f_frsize).ok().and_then(|unit| available.checked_mul(unit)));
    enough_space(bytes, MIN_FREE_BYTES)
}

fn enough_space(available: Option<u64>, reserve: u64) -> Result<(), String> {
    match available {
        Some(bytes) if bytes >= reserve => Ok(()),
        Some(_) => Err("target volume has less than 40 GiB free".into()),
        None => Err("target volume capacity unavailable".into()),
    }
}
