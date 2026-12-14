//! Machine-wide cross-process build/verify semaphore.
//!
//! Shares an identical lock-file protocol with `scripts/verify.mjs` so Rust and Node.js
//! verification runs coordinate without saturating the machine:
//! - Directory: `AETHER_BUILD_SEMAPHORE_DIR`, else `%LOCALAPPDATA%\aether\build-semaphore` on
//!   Windows (fallback temp `aether-build-semaphore`) or
//!   `${XDG_CACHE_HOME:-$HOME/.cache}/aether/build-semaphore` on Unix (fallback
//!   `/tmp/aether-build-semaphore`).
//! - Slots: `AETHER_BUILD_SLOTS` (positive integer, default `1`), files `slot-0.lock` .. `slot-{N-1}.lock`.
//! - Payload: `{"pid": <u32>, "startedAt": <unix_secs>, "label": "<string>", "lease": "<id>"}`.
//! - Admission: `.admission-v2` serializes every slot claim and stale recovery on a local filesystem.
//!   Drain older Rust and Node processes before upgrading; they bypass the gate.
//! - Reentry: `AETHER_BUILD_SEMAPHORE_HELD` carries `{"slot": <index>, "lease": "<id>"}`.
//!   Only a matching lease in the configured directory with a live owner grants reentry.
mod admission;
pub mod coordinator;

use admission::Admission;
use serde_json::json;
use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const DIR_ENV: &str = "AETHER_BUILD_SEMAPHORE_DIR";
pub const SLOTS_ENV: &str = "AETHER_BUILD_SLOTS";
pub const HELD_ENV: &str = "AETHER_BUILD_SEMAPHORE_HELD";

pub const DEFAULT_SLOTS: usize = 1;
pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_millis(150);
pub const DEFAULT_REMINDER_INTERVAL: Duration = Duration::from_secs(10);
pub const DEFAULT_CORRUPT_GRACE: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
pub struct Options {
    pub dir: PathBuf,
    pub slots: usize,
    pub label: String,
    pub poll_interval: Duration,
    pub reminder_interval: Duration,
    pub corrupt_grace: Duration,
    /// Candidate lease inherited from `AETHER_BUILD_SEMAPHORE_HELD`; validated on acquire.
    pub already_held: Option<String>,
}

impl Options {
    pub fn from_env(label: impl Into<String>) -> Self {
        let already_held = env::var(HELD_ENV).ok().filter(|value| !value.trim().is_empty());
        Options {
            dir: default_dir(),
            slots: slot_count_from_env(),
            label: label.into(),
            poll_interval: DEFAULT_POLL_INTERVAL,
            reminder_interval: DEFAULT_REMINDER_INTERVAL,
            corrupt_grace: DEFAULT_CORRUPT_GRACE,
            already_held,
        }
    }
}

/// Events reported while waiting for a busy build slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WaitEvent<'a> {
    Waiting { holder_pid: Option<u32>, holder_label: Option<&'a str>, waited: Duration },
    Acquired { slot: usize, waited: Duration },
}

/// RAII guard that releases the acquired slot file on drop.
pub struct Guard {
    _ticket: Option<coordinator::Ticket>,
    slot: Option<usize>,
    slot_path: Option<PathBuf>,
    held_env_value: String,
    reentrant: bool,
}

impl Guard {
    pub fn slot(&self) -> Option<usize> {
        self.slot
    }

    pub fn slot_path(&self) -> Option<&Path> {
        self.slot_path.as_deref()
    }

    pub fn held_env_value(&self) -> &str {
        &self.held_env_value
    }

    pub fn is_reentrant(&self) -> bool {
        self.reentrant
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if !self.reentrant {
            if let Some(path) = &self.slot_path {
                // A v2 contender cannot replace our initialized slot while we
                // are alive. After unlinking, we no longer touch the path.
                let _ = fs::remove_file(path);
            }
        }
    }
}

/// Resolves the machine-wide semaphore directory from the current environment.
pub fn default_dir() -> PathBuf {
    if let Ok(override_dir) = env::var(DIR_ENV) {
        if !override_dir.trim().is_empty() {
            return PathBuf::from(override_dir);
        }
    }
    #[cfg(windows)]
    {
        if let Ok(local_app_data) = env::var("LOCALAPPDATA") {
            if !local_app_data.trim().is_empty() {
                return PathBuf::from(local_app_data).join("aether").join("build-semaphore");
            }
        }
        env::temp_dir().join("aether-build-semaphore")
    }
    #[cfg(not(windows))]
    {
        if let Ok(xdg) = env::var("XDG_CACHE_HOME") {
            if !xdg.trim().is_empty() {
                return PathBuf::from(xdg).join("aether").join("build-semaphore");
            }
        }
        if let Ok(home) = env::var("HOME") {
            if !home.trim().is_empty() {
                return PathBuf::from(home).join(".cache").join("aether").join("build-semaphore");
            }
        }
        PathBuf::from("/tmp/aether-build-semaphore")
    }
}

/// Reads `AETHER_BUILD_SLOTS` as a positive integer, falling back to `1`.
pub fn slot_count_from_env() -> usize {
    env::var(SLOTS_ENV)
        .ok()
        .and_then(|raw| raw.trim().parse::<usize>().ok())
        .filter(|count| *count >= 1)
        .unwrap_or(DEFAULT_SLOTS)
}

/// Checks whether a process with `pid` is still alive, using zero external crates.
#[cfg(windows)]
pub fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const STILL_ACTIVE: u32 = 259;
    const ERROR_ACCESS_DENIED: u32 = 5;

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> *mut std::ffi::c_void;
        fn GetExitCodeProcess(process: *mut std::ffi::c_void, exit_code: *mut u32) -> i32;
        fn CloseHandle(object: *mut std::ffi::c_void) -> i32;
        fn GetLastError() -> u32;
    }

    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return GetLastError() == ERROR_ACCESS_DENIED;
        }
        let mut exit_code: u32 = 0;
        let ok = GetExitCodeProcess(handle, &mut exit_code);
        CloseHandle(handle);
        ok != 0 && exit_code == STILL_ACTIVE
    }
}

/// Checks whether a process with `pid` is still alive, using zero external crates.
#[cfg(unix)]
pub fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    const EPERM: i32 = 1;
    let Ok(pid_i32) = i32::try_from(pid) else {
        return false;
    };
    let rc = unsafe { kill(pid_i32, 0) };
    if rc == 0 {
        return true;
    }
    io::Error::last_os_error().raw_os_error() == Some(EPERM)
}

#[cfg(not(any(windows, unix)))]
pub fn is_pid_alive(_pid: u32) -> bool {
    true
}

/// Acquires a cross-process build/verify slot, blocking while all slots are busy and emitting
/// [`WaitEvent`] updates to `on_event`.
pub fn acquire(options: &Options, on_event: &mut dyn FnMut(WaitEvent<'_>)) -> io::Result<Guard> {
    acquire_for(options, None, on_event)
}

fn acquire_for(options: &Options, job: Option<coordinator::Job>, on_event: &mut dyn FnMut(WaitEvent<'_>)) -> io::Result<Guard> {
    if let Some(held) = options.already_held.as_deref().filter(|value| has_live_lease(&options.dir, value)) {
        return Ok(Guard {
            _ticket: None,
            slot: None,
            slot_path: None,
            held_env_value: held.to_owned(),
            reentrant: true,
        });
    }

    fs::create_dir_all(&options.dir)?;
    let slots = options.slots.max(1);
    let lease = unique_id();
    let mut ticket = job.map(|job| coordinator::Ticket::register(options, &lease, job)).transpose()?;
    let started = Instant::now();
    let mut waited_once = false;
    let mut last_notified = Instant::now();

    loop {
        let mut first_holder: Option<(u32, Option<String>)> = None;
        if let Some(waiter) = &mut ticket {
            waiter.refresh();
        }
        let admission = Admission::enter(&options.dir, options.poll_interval)?;
        let claim = (|| {
            let range = if let Some(waiter) = &ticket {
                let Some(range) = waiter.turn(options, &mut first_holder)? else { return Ok(None) };
                range
            } else {
                0..slots
            };
            for slot in range {
                let slot_path = options.dir.join(format!("slot-{slot}.lock"));
                match try_claim_slot(&slot_path, &options.label, &lease, options.corrupt_grace)? {
                    Claim::Acquired => return Ok(Some(Guard {
                        _ticket: ticket.take(),
                        slot: Some(slot),
                        slot_path: Some(slot_path),
                        held_env_value: json!({ "slot": slot, "lease": lease }).to_string(),
                        reentrant: false,
                    })),
                    Claim::Busy(holder) => {
                        if first_holder.is_none() {
                            first_holder = holder;
                        }
                    }
                }
            }
            Ok(None)
        })();
        if let Some(guard) = admission.finish(claim)? {
            if waited_once {
                on_event(WaitEvent::Acquired { slot: guard.slot.expect("claimed slot"), waited: started.elapsed() });
            }
            return Ok(guard);
        }

        if !waited_once || last_notified.elapsed() >= options.reminder_interval {
            let (holder_pid, holder_label) = match &first_holder {
                Some((pid, label)) => (Some(*pid), label.as_deref()),
                None => (None, None),
            };
            on_event(WaitEvent::Waiting {
                holder_pid,
                holder_label,
                waited: started.elapsed(),
            });
            waited_once = true;
            last_notified = Instant::now();
        }
        thread::sleep(options.poll_interval);
    }
}

fn unique_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    format!("{}-{now:x}-{:x}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

fn has_live_lease(dir: &Path, held: &str) -> bool {
    let Ok(marker) = serde_json::from_str::<serde_json::Value>(held) else { return false };
    // Node uses safe integers. The outer slot need not be in our configured range.
    let Some(slot) = marker["slot"].as_u64().filter(|n| *n <= 9_007_199_254_740_991) else { return false };
    let Some(lease) = marker["lease"].as_str().filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_graphic())) else { return false };
    let Ok(raw) = fs::read_to_string(dir.join(format!("slot-{slot}.lock"))) else { return false };
    let Ok(owner) = serde_json::from_str::<serde_json::Value>(&raw) else { return false };
    owner["lease"].as_str() == Some(lease) && owner_pid(&owner).is_some_and(is_pid_alive)
}

fn owner_pid(value: &serde_json::Value) -> Option<u32> {
    value["pid"].as_u64().and_then(|pid| u32::try_from(pid).ok()).filter(|pid| *pid > 0)
}

enum Claim {
    Acquired,
    Busy(Option<(u32, Option<String>)>),
}

enum LockState {
    Missing,
    Stale,
    Busy(Option<(u32, Option<String>)>),
}

fn write_slot_file(slot_path: &Path, label: &str, lease: &str) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(slot_path)?;
    let started_at = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO).as_secs();
    let payload = json!({
        "pid": std::process::id(),
        "startedAt": started_at,
        "label": label,
        "lease": lease,
    })
    .to_string();
    let written = file.write_all(payload.as_bytes()).and_then(|()| file.flush());
    if written.is_err() {
        drop(file);
        // We created it under admission, so the path still belongs to us.
        let _ = fs::remove_file(slot_path);
    }
    written
}

fn inspect_slot(slot_path: &Path, corrupt_grace: Duration) -> LockState {
    let raw = match fs::read_to_string(slot_path) {
        Ok(content) => content,
        Err(error) if error.kind() == ErrorKind::NotFound => return LockState::Missing,
        Err(_) => return LockState::Busy(None),
    };

    if let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) {
        if let Some(pid) = owner_pid(&value) {
            if !is_pid_alive(pid) {
                return LockState::Stale;
            }
            let label = value.get("label").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(str::to_owned);
            return LockState::Busy(Some((pid, label)));
        }
    }

    // Corrupt or half-written lock file: only unlink if mtime is older than corrupt_grace.
    match fs::metadata(slot_path).and_then(|meta| meta.modified()) {
        Ok(modified) => {
            let age = SystemTime::now().duration_since(modified).unwrap_or(Duration::ZERO);
            if age >= corrupt_grace {
                LockState::Stale
            } else {
                LockState::Busy(None)
            }
        }
        Err(error) if error.kind() == ErrorKind::NotFound => LockState::Missing,
        Err(_) => LockState::Busy(None),
    }
}

// All claims run under admission, including the ordinary create before inspection.
fn try_claim_slot(slot_path: &Path, label: &str, lease: &str, corrupt_grace: Duration) -> io::Result<Claim> {
    match write_slot_file(slot_path, label, lease) {
        Ok(()) => return Ok(Claim::Acquired),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }

    match inspect_slot(slot_path, corrupt_grace) {
        LockState::Stale => match fs::remove_file(slot_path) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(_) => return Ok(Claim::Busy(None)),
        },
        // The owner can release between create and inspect. Retry create, never unlink.
        LockState::Missing => {}
        LockState::Busy(holder) => return Ok(Claim::Busy(holder)),
    }
    match write_slot_file(slot_path, label, lease) {
        Ok(()) => Ok(Claim::Acquired),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => match inspect_slot(slot_path, corrupt_grace) {
            LockState::Busy(holder) => Ok(Claim::Busy(holder)),
            LockState::Missing | LockState::Stale => Ok(Claim::Busy(None)),
        },
        Err(error) => Err(error),
    }
}
