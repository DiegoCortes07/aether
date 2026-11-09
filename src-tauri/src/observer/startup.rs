//! Desktop startup decision: who owns capture for one data root.
//!
//! `Own` carries the OS-backed guard that must outlive every capture worker. `ObservedElsewhere`
//! means another process holds the root, so this one must start no capture and write no
//! observation data. Errors are returned, never turned into a choice.

use super::data_root::DataRoot;
use super::ownership::{Guard, Ownership};
use crate::{agy_watcher::AgyWatcher, collector::Sink, pi_watcher::PiWatcher, tailer::Tailer};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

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
        pi: PiWatcher::new(sink.clone(), capture_text.clone(), pi),
        agy: AgyWatcher::new(sink, capture_text, agy),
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

/// Client mode Claude status rule. The observer reports only the status line half (its OAuth poller
/// is off, so its `oauth` is always `None`); the desktop's own OAuth poller owns the `oauth` half.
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
