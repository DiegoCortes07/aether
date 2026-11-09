//! Standalone observer process entry (Windows only): `aether-observer --data-root <absolute path>`.
//!
//! Order: arguments, `DataRoot`, ownership guard, stores, `serve`. Ownership is taken before the
//! pipe exists so two processes for one root cannot race to serve. On return the stores are
//! dropped first and the guard last. No capture is composed here: `Status` reports
//! `capture_enabled: false`. Messages are fixed strings; they never carry paths, SIDs or PIDs.
//!
//! | Exit | Meaning |
//! |---|---|
//! | 0 | stopped by an authenticated `Stop` |
//! | 1 | runtime error (root unusable, server failure) |
//! | 2 | usage error (anything but exactly `--data-root <absolute path>`) |
//! | 3 | another observer owns this data root |
//!
//! The pipe label is `v1-` plus the lowercase 16-digit hex FNV-1a 64-bit hash of the root as
//! spelled, taken as the UTF-16 code units of the Windows path, each as two little-endian bytes.
//! It is identity derivation, not security (peers are authenticated by user, not by name).
//! Different spellings of one directory (case, trailing `\`, `..`) yield different labels; the
//! ownership lock, not the label, is what keeps a single observer per directory.
use super::api::HostStatus;
use super::data_root::DataRoot;
use super::ownership::Ownership;
use super::server::serve;
use super::windows_pipe::DEFAULT_TIMEOUT;
use crate::store::EventStore;
use crate::usage::UsageStore;
use std::ffi::OsString;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

const USAGE: &str = "usage: aether-observer --data-root <absolute path>";
/// The desktop's event retention (`lib.rs`), so clients see the same window.
const EVENT_CAPACITY: usize = 5000;

/// A fixed message with the exit code to return.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Failure(u8, &'static str);

impl Failure {
    pub(crate) fn code(&self) -> u8 { self.0 }
    pub(crate) fn message(&self) -> &'static str { self.1 }
}

pub(crate) fn parse(args: &[OsString]) -> Result<DataRoot, Failure> {
    match args {
        [flag, value] if flag == "--data-root" => DataRoot::new(PathBuf::from(value))
            .map_err(|_| Failure(2, "data root must be absolute")),
        _ => Err(Failure(2, USAGE)),
    }
}

pub(crate) fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3))
}

pub(crate) fn label(root: &DataRoot) -> String {
    let bytes: Vec<u8> = root.as_path().as_os_str().encode_wide().flat_map(u16::to_le_bytes).collect();
    format!("v1-{:016x}", fnv1a64(&bytes))
}

/// Runs the observer; returns the exit code and the fixed message to print, if any.
pub(crate) fn execute(args: &[OsString]) -> (u8, String) {
    let fail = |failure: Failure| (failure.code(), failure.message().to_owned());
    let root = match parse(args) {
        Ok(root) => root,
        Err(failure) => return fail(failure),
    };
    let guard = match Ownership::try_acquire(&root) {
        Ok(Some(guard)) => guard,
        Ok(None) => return fail(Failure(3, "observer already running for this data root")),
        Err(_) => return fail(Failure(1, "cannot open the observer data root")),
    };
    let events = EventStore::new(EVENT_CAPACITY);
    let usage = UsageStore::new();
    let stop = AtomicBool::new(false);
    let result = serve(&label(&root), DEFAULT_TIMEOUT, &events, &usage,
        || HostStatus { capture_enabled: false }, &stop);
    drop((events, usage));
    drop(guard);
    match result {
        Ok(()) => (0, String::new()),
        Err(_) => fail(Failure(1, "observer server failed")),
    }
}

/// Process entry: prints any message to stderr and returns the exit code.
pub(crate) fn main(args: &[OsString]) -> i32 {
    let (code, message) = execute(args);
    if !message.is_empty() { eprintln!("aether-observer: {message}"); }
    i32::from(code)
}

#[cfg(test)]
mod tests;
