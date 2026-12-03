//! Standalone observer process entry: `aether-observer --data-root <absolute path>`.
//!
//! Order: arguments, `DataRoot`, ownership guard, headless capture (`headless`: Memory, collector
//! bind, producers), `serve`. Ownership is taken before the pipe exists so two processes for one
//! root cannot race to serve. After `serve` returns (authenticated `Stop`) the workers and the
//! collector are stopped and joined, stores and Memory are dropped, and the guard goes last.
//! `Status` reports the real capture-text flag. If Memory cannot open, capture runs without
//! persistence and says so on stderr. Messages are fixed strings; they never carry paths, SIDs or PIDs.
//!
//! | Exit | Meaning |
//! |---|---|
//! | 0 | stopped by an authenticated `Stop` |
//! | 1 | runtime error (root unusable, collector port unavailable, server failure) |
//! | 2 | usage error (anything but exactly `--data-root <absolute path>`) |
//! | 3 | another observer owns this data root |
//!
//! The pipe/socket label is `v1-` plus the lowercase 16-digit hex FNV-1a 64-bit hash of the root as
//! spelled: on Windows the UTF-16 code units of the path, each as two little-endian bytes; on Unix the raw bytes
//! of the path. It is identity derivation, not security (peers are authenticated by user, not by name).
//! On Unix the socket is `<runtime folder>/observer-<label>.sock` and is removed when `serve` returns.
//! Different spellings of one directory (case, trailing `\`, `..`) yield different labels; the
//! ownership lock, not the label, is what keeps a single observer per directory.
use super::control::{self, StopError};
use super::status_view::Mode;
use crate::persistence::Memory;
use super::data_root::DataRoot;
use super::headless::{Config, Headless};
use super::ownership::Ownership;
use super::server::serve_as;
use super::ipc::DEFAULT_TIMEOUT;
use std::ffi::OsString;
use std::io;
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

const USAGE: &str = "usage: aether-observer --data-root <absolute path>";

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
    #[cfg(windows)]
    let bytes: Vec<u8> = root.as_path().as_os_str().encode_wide().flat_map(u16::to_le_bytes).collect();
    #[cfg(unix)]
    let bytes: Vec<u8> = std::os::unix::ffi::OsStrExt::as_bytes(root.as_path().as_os_str()).to_vec();
    format!("v1-{:016x}", fnv1a64(&bytes))
}

/// Runs the observer with the real collector address and source roots (`Config::standard`).
pub(crate) fn execute(args: &[OsString]) -> (u8, String) {
    execute_with(args, Config::standard())
}

/// Returns the exit code and the fixed message to print, if any. Tests inject `config` so they
/// never bind the real collector port or read real source roots.
pub(crate) fn execute_with(args: &[OsString], config: Config) -> (u8, String) {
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
    // A bind failure leaves no producer running; the guard is released on return.
    let Ok(headless) = Headless::start(&root, config) else {
        return fail(Failure(1, "cannot bind the collector port"));
    };
    if !headless.persists() {
        eprintln!("aether-observer: local memory unavailable; capturing without persistence");
    }
    let stop = AtomicBool::new(false);
    let result = serve_as(&label(&root), Some(&guard), DEFAULT_TIMEOUT, headless.events(), headless.usage(),
        || headless.status(), &stop);
    headless.stop();
    drop(guard);
    match result {
        Ok(()) => (0, String::new()),
        Err(error) => (1, server_failure(&error)),
    }
}

/// The line for a server that could not run. On Unix an error of this crate's own (no OS code: a refused folder, a path that
/// is too long, a taken socket) says why in its fixed sentence, which never holds a path, a user or a process id; an OS
/// error stays "observer server failed", as on Windows.
fn server_failure(error: &io::Error) -> String {
    #[cfg(unix)]
    if error.raw_os_error().is_none() {
        return format!("observer server failed: {error}");
    }
    let _ = error;
    "observer server failed".to_owned()
}

const STOP_USAGE: &str = "usage: aether-tui --observer-stop [--data-root <absolute path>]";

/// `--observer-stop [--data-root <absolute path>]`: `None` means the caller's default root.
pub(crate) fn parse_stop(args: &[OsString]) -> Result<Option<DataRoot>, Failure> {
    match args {
        [] => Ok(None),
        [flag, value] if flag == "--data-root" => DataRoot::new(PathBuf::from(value))
            .map(Some).map_err(|_| Failure(2, "data root must be absolute")),
        _ => Err(Failure(2, STOP_USAGE)),
    }
}

/// Stops the observer of one data root through `control::run` (the audited path, client mode),
/// and returns the exit code with the fixed line to print: 0 stopped, 1 not stopped, 2 usage. `default_root`
/// is asked only when no root was given. The audit log is the root's own database, opened only if it
/// already exists (this never creates one), so a root without it stops nothing.
pub(crate) fn stop_with(
    args: &[OsString],
    default_root: impl FnOnce() -> Option<DataRoot>,
    stopper: impl FnOnce(&str, Duration) -> Result<(), StopError>,
) -> (u8, String) {
    let root = match parse_stop(args) {
        Ok(Some(root)) => root,
        Ok(None) => match default_root() {
            Some(root) => root,
            None => return (1, "no se pudo resolver la carpeta de datos del observador".to_owned()),
        },
        Err(failure) => return (failure.code(), failure.message().to_owned()),
    };
    let memory = root.memory_path().is_file().then(|| Memory::open(&root.memory_path()).ok()).flatten();
    let now = crate::collector::now_ms();
    match control::run(Mode::Client, Some(&label(&root)), memory.as_ref(), now, control::COMMAND_TIMEOUT, stopper) {
        Ok(()) => (0, "observador detenido".to_owned()),
        Err("unavailable") => (1, "no hay un observador en ejecución para esta carpeta de datos".to_owned()),
        Err("audit_unavailable") => (1, "no se pudo auditar la detención; no se detuvo nada".to_owned()),
        Err(word) => (1, format!("no se pudo detener el observador ({word})")),
    }
}

/// Entry of `--observer-stop`: prints the line (stdout when stopped, stderr otherwise) and returns the exit code.
pub(crate) fn stop_main(args: &[OsString], default_root: impl FnOnce() -> Option<DataRoot>) -> i32 {
    let (code, message) = stop_with(args, default_root, control::stop);
    if code == 0 { println!("{message}"); } else { eprintln!("aether-tui: {message}"); }
    i32::from(code)
}

/// Process entry: prints any message to stderr and returns the exit code.
pub(crate) fn main(args: &[OsString]) -> i32 {
    let (code, message) = execute(args);
    if !message.is_empty() { eprintln!("aether-observer: {message}"); }
    i32::from(code)
}

#[cfg(test)]
mod tests;
