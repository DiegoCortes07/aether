//! Client startup against the observer of one data root: launching it (or joining the one that
//! answers) and mirroring its events and usage into the client's local stores.

use super::data_root::DataRoot;
use crate::collector::Sink;
use std::sync::Arc;

/// The launcher's result types, re-exported (the `launch` module stays private) so the terminal client and tests
/// can name them. Visibility only.
pub(crate) use super::launch::Outcome as LaunchResult;
pub(crate) use super::launch::Reason as LaunchFailure;
pub(crate) use super::launch::start_apart;

/// The real launcher: starts the detached observer for `root` unless one answers, with the default timing.
/// Blocks the caller: typically ~250 ms; on failure up to the copy time + 10 s (`launch::DEADLINE`) + one
/// 500 ms probe (`launch::PROBE_TIMEOUT`).
pub(crate) fn launch_real(root: &DataRoot) -> super::launch::Outcome {
    use super::launch::{launch, pipe_probe, ProcessSpawner, SystemClock, Timing};
    launch(root, &ProcessSpawner, &pipe_probe(root), &SystemClock::new(), Timing::DEFAULT)
}

/// Client mode: mirrors the observer owning `root` into the local store through `mirrored` (the
/// non-persisting fan-out). `clear` empties `store`; each report replaces the latest in `slot`.
/// `on_reset` runs right after the store was emptied (the observer's epoch changed) and before the
/// events delivered again; `on_report` runs after each report was stored in `slot`. A panic in either
/// ends the loop like any callback. The label is derived from `root` exactly as the observer derives it.
pub(crate) fn start_mirror(
    root: &DataRoot,
    mirrored: Sink,
    store: Arc<crate::store::EventStore>,
    slot: Arc<std::sync::Mutex<Option<super::mirror::Report>>>,
    on_reset: Arc<dyn Fn() + Send + Sync>,
    on_report: Arc<dyn Fn() + Send + Sync>,
) -> super::mirror::Client {
    let progress = store.clone();
    super::mirror::Client::start(
        super::cli::label(root),
        mirrored,
        Arc::new(move || { store.clear(); on_reset(); }),
        Arc::new(move |report| {
            progress.note_mirror(crate::store::MirrorProgress {
                last_ok_ms: report.last_ok_at_ms,
                live: report.ended.is_none() && matches!(report.status, super::mirror::Status::Live { .. }),
                behind: report.counters.behind,
            });
            *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(*report);
            on_report();
        }),
    )
}

/// Client mode: merges the usage snapshots of the observer owning `root` through `sink` (the normal usage sink), only
/// entries newer than `store`'s, reports its Antigravity reading status to `on_agy`, the observer's own facts (`Status`) to `on_facts` and its feed coverage to
/// `on_feed` on each `Status` answer that carries one. Same label derivation as `start_mirror`.
pub(crate) fn start_usage_mirror_with_feed(
    root: &DataRoot,
    sink: crate::usage::UsageSink,
    store: Arc<crate::usage::UsageStore>,
    on_status: crate::usage::ClaudeStatusSink,
    on_agy: crate::usage::AgyStatusSink,
    on_facts: super::status_view::FactsSink,
    on_feed: super::mirror::FeedSink,
) -> super::mirror::UsageMirror {
    super::mirror::UsageMirror::start_with_feed(super::cli::label(root), sink, store, on_status, on_agy, on_facts, on_feed)
}

#[cfg(test)]
mod tests;
