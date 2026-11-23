//! Desktop startup decision: who owns capture for one data root.
//!
//! `Own` carries the OS-backed guard that must outlive every capture worker. `ObservedElsewhere`
//! means another process holds the root, so this one must start no capture and write no
//! observation data. Errors are returned, never turned into a choice.

use super::data_root::DataRoot;
use super::ownership::{Guard, Ownership};
use super::status_view::{Launch, LaunchReason, Mode};
use crate::{agy_watcher::AgyWatcher, collector::Sink, pi_watcher::PiWatcher, tailer::Tailer};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// The launcher's result types, re-exported (the `launch` module stays private) so a host that supplies its
/// own launcher to `plan` (the terminal client, tests) can name them. Visibility only.
#[cfg(windows)]
pub(crate) use super::launch::Outcome as LaunchResult;
#[cfg(windows)]
pub(crate) use super::launch::Reason as LaunchFailure;

/// Fixed status shown where the collector address normally is.
pub(crate) const OBSERVED_ELSEWHERE: &str = "observador activo en otro proceso";

pub(crate) enum Startup {
    Own(Guard),
    ObservedElsewhere,
}

/// Creates the root (the desktop already implies this by opening Memory there), then tries the
/// guard. Must run before Memory is opened and before any capture starts.
pub(crate) fn decide(root: &DataRoot) -> io::Result<Startup> {
    std::fs::create_dir_all(root.as_path())?;
    Ok(match Ownership::try_acquire(root)? {
        Some(guard) => Startup::Own(guard),
        None => Startup::ObservedElsewhere,
    })
}

/// What this process does for the root, and how startup got there.
pub(crate) enum Role {
    /// Captures in-process, holding the guard.
    Owner(Guard),
    /// Another process captures; this one mirrors it.
    Client,
    /// Captures in-process with no ownership claim (no data root, or the lock file errored; the error is kept for the log).
    Unguarded(Option<io::Error>),
}

pub(crate) struct Plan {
    pub role: Role,
    pub launch: Option<Launch>,
}

impl Plan {
    /// No data root: nothing to own, launch or mirror.
    pub(crate) fn no_root() -> Self { Self { role: Role::Unguarded(None), launch: None } }

    pub(crate) fn mode(&self) -> Mode {
        match self.role { Role::Owner(_) => Mode::Owner, Role::Client => Mode::Client, Role::Unguarded(_) => Mode::Unguarded }
    }

    /// True when this process starts capture (everything but client mode). Test-only: lib.rs keys on `Role`.
    #[cfg(test)]
    pub(crate) fn owns_capture(&self) -> bool { !matches!(self.role, Role::Client) }

    fn from_decision(decision: io::Result<Startup>, launch: Launch, not_ready: Launch) -> Self {
        match decision {
            Ok(Startup::Own(guard)) => Self { role: Role::Owner(guard), launch: Some(launch) },
            Ok(Startup::ObservedElsewhere) => Self { role: Role::Client, launch: Some(not_ready) },
            Err(e) => Self { role: Role::Unguarded(Some(e)), launch: Some(launch) },
        }
    }
}

/// Today's startup (no launch): the opt-out path, and the only path where there is no launcher.
pub(crate) fn plan_in_process(root: &DataRoot, decide: impl FnOnce(&DataRoot) -> io::Result<Startup>) -> Plan {
    Plan::from_decision(decide(root), Launch::DISABLED, Launch::DISABLED)
}

/// Startup plan for one data root. `opt_out` is today's decision with no launch. Otherwise `launcher`
/// runs first (it probes and drops the lock itself; the plan holds no guard meanwhile): an observer
/// that answers (`Running` / `AlreadyRunning`, treated alike) means client mode and `decide` is never
/// asked. A failed launch asks `decide`: a free root is captured in-process with the failure as a fixed
/// reason, a held one is a client whose mirror reports it, and a lock error stays unguarded.
#[cfg(windows)]
pub(crate) fn plan(
    root: &DataRoot,
    launcher: impl FnOnce(&DataRoot) -> super::launch::Outcome,
    decide: impl FnOnce(&DataRoot) -> io::Result<Startup>,
    opt_out: bool,
) -> Plan {
    use super::launch::{Outcome, Reason};
    if opt_out { return plan_in_process(root, decide); }
    let reason = match launcher(root) {
        Outcome::Running => return Plan { role: Role::Client, launch: Some(Launch::LAUNCHED) },
        Outcome::AlreadyRunning => return Plan { role: Role::Client, launch: Some(Launch::JOINED) },
        Outcome::Failed(Reason::SpawnFailed) => LaunchReason::SpawnFailed,
        Outcome::Failed(Reason::ExitedEarly(_)) => LaunchReason::ExitedEarly,
        Outcome::Failed(Reason::NotReady) => LaunchReason::NotReady,
    };
    Plan::from_decision(decide(root), Launch::fallback(reason), Launch::fallback(LaunchReason::NotReady))
}

/// The real launcher: starts the detached observer for `root` unless one answers, with the default timing.
/// Blocks the caller: typically ~250 ms; on failure up to the copy time + 10 s (`launch::DEADLINE`) + one
/// 500 ms probe (`launch::PROBE_TIMEOUT`).
#[cfg(windows)]
pub(crate) fn launch_real(root: &DataRoot) -> super::launch::Outcome {
    use super::launch::{launch, pipe_probe, ProcessSpawner, SystemClock, Timing};
    launch(root, &ProcessSpawner, &pipe_probe(root), &SystemClock::new(), Timing::DEFAULT)
}

/// Handles the UI keeps (backfill, hosted-session replay) when no capture runs. Constructors
/// start no thread and read nothing; nothing here emits an event.
pub(crate) struct Idle {
    pub tailer: Arc<Tailer>,
    pub pi: Arc<PiWatcher>,
    pub agy: Arc<AgyWatcher>,
}

pub(crate) fn idle(sink: Sink, capture_text: Arc<AtomicBool>, claude: PathBuf, agy: Vec<PathBuf>, pi: Vec<PathBuf>) -> Idle {
    Idle {
        tailer: Tailer::new(sink.clone(), capture_text.clone(), claude),
        agy: AgyWatcher::with_bridge(sink.clone(), capture_text.clone(), agy, crate::agy_watcher::bridge_maps(&pi)),
        pi: PiWatcher::new(sink, capture_text, pi),
    }
}

/// Backfill replays through the live sink (Memory, verification), so only the capture owner may run it.
/// The reason is fixed and carries no path or process detail.
pub(crate) fn require_owner(owned: bool) -> Result<(), crate::backfill::BackfillError> {
    if owned { return Ok(()); }
    Err(crate::backfill::BackfillError { code: "observed_elsewhere".into(), message: OBSERVED_ELSEWHERE.into() })
}

/// Client mode: mirrors the observer owning `root` into the local store through `mirrored` (the
/// non-persisting fan-out). `clear` empties `store`; each report replaces the latest in `slot`.
/// `on_reset` runs right after the store was emptied (the observer's epoch changed) and before the
/// events delivered again; `on_report` runs after each report was stored in `slot`. A panic in either
/// ends the loop like any callback. The label is derived from `root` exactly as the observer derives it.
#[cfg(windows)]
pub(crate) fn start_mirror(
    root: &DataRoot,
    mirrored: Sink,
    store: Arc<crate::store::EventStore>,
    slot: Arc<std::sync::Mutex<Option<super::mirror::Report>>>,
    on_reset: Arc<dyn Fn() + Send + Sync>,
    on_report: Arc<dyn Fn() + Send + Sync>,
) -> super::mirror::Client {
    super::mirror::Client::start(
        super::cli::label(root),
        mirrored,
        Arc::new(move || { store.clear(); on_reset(); }),
        Arc::new(move |report| {
            *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(*report);
            on_report();
        }),
    )
}

/// Client mode: merges the usage snapshots of the observer owning `root` through `sink` (the
/// normal usage sink), only entries newer than `store`'s, and reports the observer's own facts
/// (`Status`) to `on_facts`. Same label derivation as `start_mirror`.
#[cfg(windows)]
pub(crate) fn start_usage_mirror(
    root: &DataRoot,
    sink: crate::usage::UsageSink,
    store: Arc<crate::usage::UsageStore>,
    on_status: crate::usage::ClaudeStatusSink,
    on_facts: super::status_view::FactsSink,
) -> super::mirror::UsageMirror {
    super::mirror::UsageMirror::start(super::cli::label(root), sink, store, on_status, on_facts)
}

/// `start_usage_mirror` plus the observer's feed coverage, handed to `on_feed` on each `Status` answer that carries one.
#[cfg(windows)]
pub(crate) fn start_usage_mirror_with_feed(
    root: &DataRoot,
    sink: crate::usage::UsageSink,
    store: Arc<crate::usage::UsageStore>,
    on_status: crate::usage::ClaudeStatusSink,
    on_facts: super::status_view::FactsSink,
    on_feed: super::mirror::FeedSink,
) -> super::mirror::UsageMirror {
    super::mirror::UsageMirror::start_with_feed(super::cli::label(root), sink, store, on_status, on_facts, on_feed)
}

/// Client mode Claude status rule. The desktop uses only the observer's status line half (the observer
/// also polls OAuth since S21, but its `oauth` is ignored here); the desktop's own OAuth poller owns the `oauth` half.
/// The observer's `state` and `last_received_ms` replace the local ones only when its report is not
/// older than the local one (`observed.last_received_ms >= local.last_received_ms`, `None` oldest,
/// both `None` applies); otherwise the local pair stays, so a fresher local OAuth success is never
/// rolled back. The local `oauth` is always kept and the observer's `oauth` is ignored. A later local OAuth poll (`with_oauth`) then folds into
/// this result as usual, so neither side erases the other.
pub(crate) fn merge_observer_claude_status(
    local: &crate::usage::ClaudeUsageStatus,
    observed: crate::usage::ClaudeUsageStatus,
) -> crate::usage::ClaudeUsageStatus {
    if observed.last_received_ms < local.last_received_ms { return local.clone(); }
    crate::usage::ClaudeUsageStatus { state: observed.state, last_received_ms: observed.last_received_ms, oauth: local.oauth }
}

#[cfg(test)]
mod tests;
