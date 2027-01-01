//! Starts the observer process when none runs (D5/D8); not wired into any host yet.
//!
//! Sequence: probe the ownership lock and release it at once (holding it would make the child
//! exit 3), spawn the per-build copy detached, then poll a read-only pipe `Status` query until
//! it answers, the child dies early, or the deadline passes. The launcher never waits on or
//! kills a child that is running: it must outlive the caller.
//!
//! | Outcome | Meaning |
//! |---|---|
//! | `Running` | We spawned the observer and its pipe answered |
//! | `AlreadyRunning` | Another client owns/started it (lock held, or our child exited 3) and the pipe answers |
//! | `Failed(SpawnFailed)` | The copy or the process could not be created |
//! | `Failed(ExitedEarly(code))` | The child exited (any code but 3) before the pipe answered |
//! | `Failed(NotReady)` | The deadline passed without an answer |
//!
//! Exit 3 means another client won the spawn race: its pipe may appear later, so polling
//! continues and the answer is `AlreadyRunning` (this launch did not start that observer).
//! Transient NotFound/PIPE_BUSY while the observer starts are just a `false` probe.

use super::data_root::DataRoot;
use super::exe_copy::ensure_copy;
use super::mirror::{query, Query};
use super::ownership::Ownership;
use crate::observer::api::Response;
use crate::observer::cli::label;
use crate::terminal::sys::{retry_while_text_busy, spawn_detached_with_handle};
#[cfg(windows)]
use std::ffi::c_void;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::Path;
#[cfg(windows)]
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::time::{Duration, Instant};

/// How long a launch waits for the pipe, like the terminal host's `CONNECT_DEADLINE`.
pub(crate) const DEADLINE: Duration = Duration::from_secs(10);
/// Pause between readiness polls.
pub(crate) const INTERVAL: Duration = Duration::from_millis(100);
/// Bound of one real probe; one poll can overrun the deadline by at most this.
pub(crate) const PROBE_TIMEOUT: Duration = Duration::from_millis(500);
/// Exit code of an observer that finds the data root owned (see `cli`).
const LOST_RACE: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Timing { pub deadline: Duration, pub interval: Duration }

impl Timing {
    pub(crate) const DEFAULT: Timing = Timing { deadline: DEADLINE, interval: INTERVAL };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reason { SpawnFailed, ExitedEarly(u32), NotReady }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome { Running, AlreadyRunning, Failed(Reason) }

/// A started process whose exit can be checked without blocking.
pub(crate) trait Child {
    /// `Some(code)` once it has exited, `None` while it runs (or cannot be tracked).
    fn exit_code(&mut self) -> Option<u32>;
}

pub(crate) trait Spawner {
    fn spawn(&self, root: &DataRoot) -> io::Result<Box<dyn Child>>;
}

/// Time source, injectable so deadlines are testable without real waiting.
pub(crate) trait Clock {
    fn elapsed(&self) -> Duration;
    fn sleep(&self, duration: Duration);
}

pub(crate) struct SystemClock(Instant);

impl SystemClock {
    pub(crate) fn new() -> Self { Self(Instant::now()) }
}

impl Clock for SystemClock {
    fn elapsed(&self) -> Duration { self.0.elapsed() }
    fn sleep(&self, duration: Duration) { std::thread::sleep(duration) }
}

/// Starts the observer for `root` unless one already answers. `probe` is true once the
/// observer's pipe answers a Status query. The readiness deadline starts once the spawner returns,
/// so the total bound is the spawner's time (copy + create) + `timing.deadline` + one probe.
pub(crate) fn launch(root: &DataRoot, spawner: &dyn Spawner, probe: &dyn Fn() -> bool, clock: &dyn Clock, timing: Timing) -> Outcome {
    // Probe only: the guard is dropped here, before any child exists. A lock error (e.g. a
    // missing root) is not proof of an owner, so we spawn and let the child report it.
    if matches!(Ownership::try_acquire(root), Ok(None)) {
        return match wait(None, probe, clock, timing.interval, clock.elapsed() + timing.deadline) {
            Wait::Answered(_) => Outcome::AlreadyRunning,
            _ => Outcome::Failed(Reason::NotReady),
        };
    }
    let mut child = match spawner.spawn(root) {
        Ok(child) => child,
        Err(_) => return Outcome::Failed(Reason::SpawnFailed),
    };
    // Anchored after the spawn: copying/creating the process is not charged to readiness.
    let deadline = clock.elapsed() + timing.deadline;
    match wait(Some(child.as_mut()), probe, clock, timing.interval, deadline) {
        Wait::Answered(false) => Outcome::Running,
        Wait::Answered(true) => Outcome::AlreadyRunning,
        Wait::Exited(code) => Outcome::Failed(Reason::ExitedEarly(code)),
        Wait::Timeout => Outcome::Failed(Reason::NotReady),
    }
}

enum Wait { Answered(bool), Exited(u32), Timeout }

/// `Answered(lost_race)`: the pipe answered; `lost_race` when our child exited 3 first.
fn wait(mut child: Option<&mut dyn Child>, probe: &dyn Fn() -> bool, clock: &dyn Clock, interval: Duration, deadline: Duration) -> Wait {
    let mut lost_race = false;
    loop {
        if probe() {
            return Wait::Answered(lost_race);
        }
        if let (false, Some(child)) = (lost_race, child.as_mut()) {
            match child.exit_code() {
                Some(LOST_RACE) => lost_race = true,
                Some(code) => return Wait::Exited(code),
                None => {}
            }
        }
        let now = clock.elapsed();
        if now >= deadline {
            return Wait::Timeout;
        }
        clock.sleep(interval.min(deadline - now));
    }
}

/// The real probe: a read-only Status query over the authenticated pipe of `root`.
pub(crate) fn pipe_probe(root: &DataRoot) -> impl Fn() -> bool + use<> {
    let label = label(root);
    move || matches!(query(&label, Query::Status, PROBE_TIMEOUT), Ok(Response::Status { .. }))
}

/// Spawns the per-build copy of this exe as `--observer --data-root <root>`, detached.
pub(crate) struct ProcessSpawner;

impl Spawner for ProcessSpawner {
    fn spawn(&self, root: &DataRoot) -> io::Result<Box<dyn Child>> {
        let copy = ensure_copy(&crate::platform_paths::app_exe()?, root.as_path())?;
        // The root is passed as spelled: the pipe label depends on its exact spelling.
        let (flag, value): (OsString, OsString) = ("--observer".into(), "--data-root".into());
        let args: [&OsStr; 3] = [&flag, &value, root.as_path().as_os_str()];
        start_copy(&copy, &args, &own_env(), root.as_path())
    }
}

/// What a copy gets as its environment: the one of this process.
fn own_env() -> Vec<(String, String)> {
    std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .filter(|(k, _)| !k.starts_with('=')).collect()
}

/// Starts a copy of the program that outlives this process, with `extra` in its environment.
pub(crate) fn start_apart(copy: &Path, args: &[&OsStr], extra: (&str, &str), cwd: &Path) -> io::Result<()> {
    let mut env = own_env();
    env.retain(|(name, _)| !name.eq_ignore_ascii_case(extra.0));
    env.push((extra.0.to_owned(), extra.1.to_owned()));
    start_copy(copy, args, &env, cwd).map(drop)
}

/// Starts the observer copy detached. A copy just written can be refused with `ETXTBSY` for a moment (see
/// `retry_while_text_busy`: the same refusal the terminal host start retries), which the launcher must not report as a failed start.
fn start_copy(copy: &Path, args: &[&OsStr], env: &[(String, String)], cwd: &Path) -> io::Result<Box<dyn Child>> {
    let (_pid, handle) = retry_while_text_busy(|| spawn_detached_with_handle(copy, args, env, cwd))?;
    Ok(Box::new(ProcessChild::new(handle)))
}

/// The child's process handle from `CreateProcessW`; dropping it closes the handle, never the process.
#[cfg(windows)]
pub(crate) struct ProcessChild(pub(crate) OwnedHandle);

#[cfg(windows)]
impl ProcessChild {
    pub(crate) fn new(handle: OwnedHandle) -> Self { Self(handle) }
}

#[cfg(windows)]
const WAIT_OBJECT_0: u32 = 0;

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn WaitForSingleObject(handle: *mut c_void, millis: u32) -> u32;
    fn GetExitCodeProcess(process: *mut c_void, code: *mut u32) -> i32;
}

/// The detached observer's `std::process::Child`. Its exit is read with `try_wait`, which reaps it. A child still
/// running when the launcher lets go of it is handed to a thread that waits for it, so the observer never becomes a
/// zombie of the launcher while it lives under it; the launcher itself never waits, kills or signals it.
#[cfg(unix)]
pub(crate) struct ProcessChild(Option<std::process::Child>);

#[cfg(unix)]
impl ProcessChild {
    pub(crate) fn new(child: std::process::Child) -> Self { Self(Some(child)) }
}

#[cfg(unix)]
impl Child for ProcessChild {
    /// The exit code, or `128 + signal` for a child a signal ended (the shell's convention, as `Child` has one number).
    fn exit_code(&mut self) -> Option<u32> {
        use std::os::unix::process::ExitStatusExt;
        let status = self.0.as_mut()?.try_wait().ok()??;
        self.0 = None; // reaped by `try_wait`
        status.code().map(|code| code as u32).or_else(|| status.signal().map(|signal| 128 + signal as u32))
    }
}

#[cfg(unix)]
impl Drop for ProcessChild {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            // If the thread cannot start, the child is dropped unreaped and init collects it when this process ends.
            let _ = std::thread::Builder::new().name("observer-reaper".into()).spawn(move || { let _ = child.wait(); });
        }
    }
}

#[cfg(windows)]
impl Child for ProcessChild {
    fn exit_code(&mut self) -> Option<u32> {
        // Signaled only once the process has really exited, so a real exit code of 259 is not
        // mistaken for STILL_ACTIVE.
        let raw = self.0.as_raw_handle();
        if unsafe { WaitForSingleObject(raw, 0) } != WAIT_OBJECT_0 {
            return None;
        }
        let mut code = 0u32;
        (unsafe { GetExitCodeProcess(raw, &mut code) } != 0).then_some(code)
    }
}

#[cfg(test)]
mod tests;
