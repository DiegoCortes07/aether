//! Descriptor-validated bounded reads for node-owned policy and attempt files.

use std::{
    fs::OpenOptions,
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ReadError {
    Unavailable,
    Unsafe,
    TooLarge,
    Changed,
}

/// Opens a private regular file without following a final symlink or blocking on a FIFO.
/// The descriptor's identity and size must remain stable through the bounded read.
pub(crate) fn read_private(path: &Path, max_bytes: usize) -> Result<Vec<u8>, ReadError> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .map_err(|_| ReadError::Unavailable)?;
    let before = file.metadata().map_err(|_| ReadError::Unavailable)?;
    if !before.is_file()
        || before.uid() != unsafe { libc::geteuid() }
        || before.mode() & 0o077 != 0
        || before.nlink() != 1
    {
        return Err(ReadError::Unsafe);
    }
    let max_u64 = u64::try_from(max_bytes).map_err(|_| ReadError::TooLarge)?;
    if before.len() > max_u64 {
        return Err(ReadError::TooLarge);
    }
    let read_limit = max_u64.checked_add(1).ok_or(ReadError::TooLarge)?;
    let capacity = usize::try_from(before.len()).map_err(|_| ReadError::TooLarge)?;
    let mut bytes = Vec::with_capacity(capacity);
    (&file)
        .take(read_limit)
        .read_to_end(&mut bytes)
        .map_err(|_| ReadError::Unavailable)?;
    let after = file.metadata().map_err(|_| ReadError::Unavailable)?;
    let current_path = std::fs::symlink_metadata(path).map_err(|_| ReadError::Changed)?;
    if bytes.len() > max_bytes {
        return Err(ReadError::TooLarge);
    }
    if bytes.len() as u64 != before.len()
        || !same_file_state(&before, &after)
        || current_path.file_type().is_symlink()
        || !same_file_state(&before, &current_path)
    {
        return Err(ReadError::Changed);
    }
    Ok(bytes)
}

fn same_file_state(before: &std::fs::Metadata, after: &std::fs::Metadata) -> bool {
    before.is_file()
        && after.is_file()
        && before.dev() == after.dev()
        && before.ino() == after.ino()
        && before.uid() == after.uid()
        && after.uid() == unsafe { libc::geteuid() }
        && before.nlink() == 1
        && after.nlink() == 1
        && before.mode() == after.mode()
        && after.mode() & 0o077 == 0
        && before.len() == after.len()
        && before.mtime() == after.mtime()
        && before.mtime_nsec() == after.mtime_nsec()
        && before.ctime() == after.ctime()
        && before.ctime_nsec() == after.ctime_nsec()
}

#[cfg(test)]
mod tests;
