//! A private rolling window for display, never for verdicts, answers or resuming a session.
//! Cursors count admitted bytes, not physical offsets: wrapping cannot replay old work.
//! The main log keeps the immutable prefix and receives the final ordered tail at EOF.

use super::MAX_LOG_BYTES;
use crate::private_state::{private_regular, same_file_state};
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, ErrorKind},
    os::unix::fs::{FileExt, OpenOptionsExt},
    path::Path,
};

pub(super) const NAME: &str = "agent.live";
pub(super) const CAPACITY: u64 = 8 * 1024 * 1024;
pub(super) const HEADER: u64 = 32;
const MAGIC: &[u8; 8] = b"AELIVE01";

/// The recorder already evicts whole records. Publish their exact retained interval
/// only after writing the bytes, invalidating the previous header while overwriting.
pub(super) fn publish(file: &File, prefix: u64, end: u64, retained: usize, line: &[u8]) -> io::Result<()> {
    let first = end - retained as u64;
    let offset = (end - line.len() as u64) % CAPACITY;
    let (left, right) = line.split_at(line.len().min((CAPACITY - offset) as usize));
    file.write_all_at(&[0; 8], 0)?;
    file.write_all_at(left, HEADER + offset)?;
    if !right.is_empty() { file.write_all_at(right, HEADER)?; }
    let mut bounds = [0; 24];
    for (bytes, value) in bounds.chunks_exact_mut(8).zip([prefix, first, end]) {
        bytes.copy_from_slice(&value.to_le_bytes());
    }
    file.write_all_at(&bounds, 8)?;
    file.write_all_at(MAGIC, 0)
}

pub(super) struct Window {
    file: File,
    before: Metadata,
    pub prefix: u64,
    pub first: u64,
    pub end: u64,
}

impl Window {
    /// Missing on older attempts, empty before overflow, header only after the final flush.
    pub fn open(dir: &Path, log_len: u64) -> io::Result<Option<Self>> {
        let file = match OpenOptions::new().read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC).open(dir.join(NAME))
        {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let before = file.metadata()?;
        if !private_regular(&before) || before.len() > HEADER + CAPACITY { return Err(ErrorKind::InvalidData.into()); }
        if before.len() == 0 { return Ok(None); }
        let mut header = [0; HEADER as usize];
        file.read_exact_at(&mut header, 0)?;
        if &header[..8] != MAGIC { return Err(ErrorKind::InvalidData.into()); }
        let number = |i: usize| u64::from_le_bytes(header[i..i + 8].try_into().unwrap());
        let (prefix, first, end) = (number(8), number(16), number(24));
        if prefix > MAX_LOG_BYTES - CAPACITY || first < prefix || end <= first || end - first > CAPACITY
            || end > i64::MAX as u64
        {
            return Err(ErrorKind::InvalidData.into());
        }
        let sealed_bytes = if before.len() == HEADER { end - first } else { 0 };
        if log_len != prefix + sealed_bytes { return Err(ErrorKind::InvalidData.into()); }
        Ok(Some(Self { file, before, prefix, first, end }))
    }

    /// A concurrent change or replaced file is a transient display miss. The caller
    /// also checks the main log's descriptor and path before releasing any events.
    pub fn read(&self, dir: &Path, log: &File, start: u64, bytes: &mut [u8]) -> io::Result<()> {
        if start < self.first || start > self.end || bytes.len() as u64 > self.end - start {
            return Err(ErrorKind::InvalidInput.into());
        }
        if self.before.len() == HEADER {
            log.read_exact_at(bytes, self.prefix + (start - self.first))?;
        } else {
            let offset = start % CAPACITY;
            let count = bytes.len().min((CAPACITY - offset) as usize);
            let (left, right) = bytes.split_at_mut(count);
            self.file.read_exact_at(left, HEADER + offset)?;
            if !right.is_empty() { self.file.read_exact_at(right, HEADER)?; }
        }
        if !same_file_state(&self.before, &self.file.metadata()?)
            || !same_file_state(&self.before, &fs::symlink_metadata(dir.join(NAME))?)
        {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(())
    }
}
