//! Descriptor-validated bounded reads for node-owned policy and attempt files.

use std::{
    fs::OpenOptions,
    io::{Read, Seek, SeekFrom},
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

pub(crate) fn private_regular(meta: &std::fs::Metadata) -> bool {
    meta.is_file() && meta.uid() == unsafe { libc::geteuid() }
        && meta.mode() & 0o077 == 0 && meta.nlink() == 1
}

/// Verify every existing directory, not just the file at the end of the path.
/// Callers derive targets from the validated state root and fixed path components.
pub(crate) fn safe_directory_chain(root: &Path, target: &Path) -> bool {
    fn private(path: &Path) -> bool {
        std::fs::symlink_metadata(path).is_ok_and(|meta| {
            meta.is_dir() && meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o077 == 0
        })
    }
    let Ok(relative) = target.strip_prefix(root) else { return false };
    if !private(root) { return false; }
    let mut current = root.to_path_buf();
    for part in relative.components() {
        let std::path::Component::Normal(name) = part else { return false };
        current.push(name);
        if !private(&current) { return false; }
    }
    true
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
    if !private_regular(&before) {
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

/// The end of a private file in whole lines, and whether that is all of it.
pub(crate) fn read_tail(path: &Path, max_bytes: usize) -> Result<(Vec<u8>, bool), ReadError> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .map_err(|_| ReadError::Unavailable)?;
    let before = file.metadata().map_err(|_| ReadError::Unavailable)?;
    if !private_regular(&before) { return Err(ReadError::Unsafe); }
    let start = before.len().saturating_sub(max_bytes as u64);
    // One byte before the window says if it starts a line.
    let from = start.saturating_sub(1);
    file.seek(SeekFrom::Start(from)).map_err(|_| ReadError::Unavailable)?;
    let mut bytes = vec![0; usize::try_from(before.len() - from).map_err(|_| ReadError::TooLarge)?];
    file.read_exact(&mut bytes).map_err(|_| ReadError::Changed)?;
    let after = file.metadata().map_err(|_| ReadError::Unavailable)?;
    let current_path = std::fs::symlink_metadata(path).map_err(|_| ReadError::Changed)?;
    if !same_file_state(&before, &after) || current_path.file_type().is_symlink()
        || !same_file_state(&before, &current_path) {
        return Err(ReadError::Changed);
    }
    if start == 0 { return Ok((bytes, true)); }
    // Not even one whole line fits: its end is still the best answer.
    let line = bytes.iter().position(|byte| *byte == b'\n').filter(|at| at + 1 < bytes.len()).map_or(1, |at| at + 1);
    Ok((bytes.split_off(line), false))
}

pub(crate) fn same_file_state(before: &std::fs::Metadata, after: &std::fs::Metadata) -> bool {
    private_regular(before)
        && private_regular(after)
        && before.dev() == after.dev()
        && before.ino() == after.ino()
        && before.mode() == after.mode()
        && before.len() == after.len()
        && before.mtime() == after.mtime()
        && before.mtime_nsec() == after.mtime_nsec()
        && before.ctime() == after.ctime()
        && before.ctime_nsec() == after.ctime_nsec()
}

#[cfg(test)]
mod tests;
