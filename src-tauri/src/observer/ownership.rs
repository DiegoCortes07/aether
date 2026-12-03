//! Inert OS-backed ownership primitive; not yet used by runtime assembly.
//! Requires Rust 1.89+ for the standard-library file-lock API.

use super::data_root::DataRoot;
use std::fs::{File, OpenOptions, TryLockError};
use std::io;

pub(crate) struct Ownership;

/// Closing this private, unshared handle releases the OS lock, including on exit.
/// The lock file is never removed: its stable identity must survive Drop (Windows needs no explicit unlock; see Unix below).
pub(crate) struct Guard {
    _file: File,
}

/// Unix: an advisory lock belongs to the open file description, which a forked child shares until it execs. Unlocking
/// explicitly makes the release immediate and independent of any such copy (the file itself stays, as on Windows).
#[cfg(unix)]
impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self._file.unlock();
    }
}

impl Ownership {
    /// The root must already exist. Future callers must acquire before DB/capture.
    /// Advisory cooperation only; removal/replacement can defeat file identity.
    pub(crate) fn try_acquire(root: &DataRoot) -> io::Result<Option<Guard>> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.as_path().join("observer.lock"))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Guard { _file: file })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests;
