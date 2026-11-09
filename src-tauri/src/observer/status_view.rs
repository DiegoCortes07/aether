//! What the desktop tells its UI about observation coverage: who captures, how the mirror of
//! another process's observer is doing, and what that observer reported about itself.
//!
//! The view is plain data with fixed words and numbers only. It never carries OS error text,
//! paths, process ids or SIDs; the mirror keeps only error kinds, and this module maps those to
//! the words below. Keys are camelCase and always present (`null` when absent), so the UI can
//! rely on one shape.
//!
//! ```json
//! { "mode": "owner" | "client" | "unguarded",
//!   "mirror": null | { "status": "...", "atMs": n|null, "gapCause": "..."|null, "endedReason": "..."|null,
//!                      "lastOkAtMs": n|null, "consecutiveFailures": n, "eventsApplied": n,
//!                      "omitted": n, "retentionLosses": n, "epochResets": n },
//!   "usageMergeRunning": null | bool,
//!   "observer": null | { "captureEnabled": bool, "writeFailures": n|null },
//!   "launch": null | { "outcome": "launched" | "joined" | "fallback" | "disabled",
//!                      "reason": null | "spawnFailed" | "exitedEarly" | "notReady" } }
//! ```
//!
//! `mode`: `owner` this process holds the capture guard and captures itself (the view is static);
//! `client` another process owns capture and this one mirrors it; `unguarded` the guard could not
//! be taken (the lock file errored, or there is no data root), so capture runs without any
//! ownership claim, exactly as before the guard existed.
//!
//! `mirror.status` (client only): `notConnected` nothing exchanged yet; `live` the last poll
//! succeeded (`atMs`); `gap` the last poll succeeded but history was lost (`atMs`, `gapCause`:
//! `retentionLoss` | `epochMismatch` | `futureCursor`); `busy` another client holds the observer's
//! single pipe instance; `unavailable` no observer is running; `rejected` peer or handshake
//! refusal; `disconnected` IO failure mid-exchange; `observerError` the observer answered with an
//! error code. `endedReason` is set only on the final report (`stopped` | `panicked`); the
//! status then describes the last poll, not a live link. `lastOkAtMs` survives failures.
//!
//! `usageMergeRunning` (client only): whether the thread merging the observer's usage is alive.
//! `observer` (client only): the latest `Status` answer, `null` until one arrives and kept (last
//! known) while the observer is unreachable. `writeFailures` is `null` when the observer is older
//! than the field or has no database.
//!
//! `launch` (T6c5c1; `null` when no launch decision exists, e.g. no data root): how startup reached its mode.
//! `launched` this desktop's launch attempt saw an observer answer (another client may have won the start race) and it runs as client; `joined` one already answered (client);
//! `disabled` the opt-out env made startup behave as before launching existed; `fallback` the launch failed.
//! A fallback owner is mode `owner` plus `reason` (`spawnFailed` the copy or process could not be created,
//! `exitedEarly` the child died before answering, `notReady` no answer in time); it dies with the desktop (the UI
//! warning is T6c5c2). A fallback whose lock is held by something that does not answer yet is mode `client`,
//! `fallback` / `notReady`. `reason` is set only with `fallback`.
//!
//! Events: `observer://status` carries an `ObserverView` and is emitted only when the view
//! changes (`Dedupe`); `radar://events-reset` carries `EventsReset` after the mirror emptied the
//! local event store, before the events that are delivered again.
use super::mirror::{Counters, Status};
use crate::store::CursorGap;
use serde::Serialize;
use std::sync::{Mutex, PoisonError};

/// Tauri event name for `ObserverView` changes.
pub(crate) const STATUS_EVENT: &str = "observer://status";
/// Tauri event name for "the local event list was emptied because the observer's epoch changed".
pub(crate) const EVENTS_RESET_EVENT: &str = "radar://events-reset";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Mode { Owner, Client, Unguarded }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum EndedReason { Stopped, Panicked }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum LaunchOutcome { Launched, Joined, Fallback, Disabled }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum LaunchReason { SpawnFailed, ExitedEarly, NotReady }

/// How startup reached its mode; fixed words only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Launch {
    pub outcome: LaunchOutcome,
    pub reason: Option<LaunchReason>,
}

impl Launch {
    pub(crate) const LAUNCHED: Self = Self { outcome: LaunchOutcome::Launched, reason: None };
    pub(crate) const JOINED: Self = Self { outcome: LaunchOutcome::Joined, reason: None };
    pub(crate) const DISABLED: Self = Self { outcome: LaunchOutcome::Disabled, reason: None };
    pub(crate) const fn fallback(reason: LaunchReason) -> Self { Self { outcome: LaunchOutcome::Fallback, reason: Some(reason) } }
}

/// What the observer reported about itself through `Status`; `write_failures` is `None` when the
/// observer does not send it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ObserverFacts {
    pub capture_enabled: bool,
    pub write_failures: Option<u64>,
    /// The observer's `BUILD_ID`; `None` for an observer that predates build identity. Not part of the
    /// view the desktop reads: the terminal compares it with its own.
    #[serde(skip)]
    pub build: Option<String>,
}

/// Callback receiving the facts of each successful `Status` fetch.
pub(crate) type FactsSink = std::sync::Arc<dyn Fn(ObserverFacts) + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MirrorView {
    status: &'static str,
    at_ms: Option<u64>,
    gap_cause: Option<&'static str>,
    ended_reason: Option<EndedReason>,
    last_ok_at_ms: Option<u64>,
    consecutive_failures: u32,
    events_applied: u64,
    omitted: u64,
    retention_losses: u64,
    epoch_resets: u64,
}

fn gap_word(cause: CursorGap) -> &'static str {
    match cause {
        CursorGap::RetentionLoss => "retentionLoss",
        CursorGap::EpochMismatch => "epochMismatch",
        CursorGap::FutureCursor => "futureCursor",
    }
}

impl MirrorView {
    fn new(status: Status, counters: Counters, last_ok_at_ms: Option<u64>, consecutive_failures: u32, ended_reason: Option<EndedReason>) -> Self {
        let (word, at_ms, gap_cause) = match status {
            Status::NotConnected => ("notConnected", None, None),
            Status::Live { at_ms } => ("live", Some(at_ms), None),
            Status::Gap { at_ms, cause } => ("gap", Some(at_ms), Some(gap_word(cause))),
            Status::ObserverBusy => ("busy", None, None),
            Status::ObserverUnavailable => ("unavailable", None, None),
            Status::Rejected => ("rejected", None, None),
            Status::Disconnected => ("disconnected", None, None),
            Status::ObserverError => ("observerError", None, None),
        };
        Self {
            status: word, at_ms, gap_cause, ended_reason, last_ok_at_ms, consecutive_failures,
            events_applied: counters.events_applied, omitted: counters.omitted,
            retention_losses: counters.retention_losses, epoch_resets: counters.epoch_resets,
        }
    }

    #[cfg(windows)]
    pub(crate) fn from_report(report: &super::mirror::Report) -> Self {
        use super::mirror::End;
        let ended = report.ended.map(|end| match end { End::Stopped => EndedReason::Stopped, End::Panicked => EndedReason::Panicked });
        Self::new(report.status, report.counters, report.last_ok_at_ms, report.consecutive_failures, ended)
    }

    /// The same view without the two clocks, which move on every healthy poll.
    fn without_clock(&self) -> Self { Self { at_ms: None, last_ok_at_ms: None, ..self.clone() } }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ObserverView {
    mode: Mode,
    mirror: Option<MirrorView>,
    usage_merge_running: Option<bool>,
    observer: Option<ObserverFacts>,
    launch: Option<Launch>,
}

impl ObserverView {
    /// Owner and unguarded: nothing is mirrored, so the view is static.
    pub(crate) fn local(mode: Mode) -> Self {
        Self { mode, mirror: None, usage_merge_running: None, observer: None, launch: None }
    }

    /// The same view carrying how startup reached its mode (fixed for the whole run).
    pub(crate) fn with_launch(self, launch: Option<Launch>) -> Self { Self { launch, ..self } }

    #[cfg(windows)]
    pub(crate) fn client(report: Option<&super::mirror::Report>, usage_merge_running: bool, observer: Option<ObserverFacts>) -> Self {
        Self { mode: Mode::Client, mirror: report.map(MirrorView::from_report), usage_merge_running: Some(usage_merge_running), observer, launch: None }
    }
}

/// Decides whether a view is worth emitting: only when it differs from the last one checked.
/// Both clocks are ignored, so a healthy mirror does not emit once per poll; they refresh with the
/// next real change or when the UI asks through the command.
#[derive(Default)]
pub(crate) struct Dedupe {
    last: Mutex<Option<ObserverView>>,
}

impl Dedupe {
    /// True when `view` differs from the previous one (or is the first); remembers it either way. Test-only: production goes through `publish`.
    #[cfg(test)]
    pub(crate) fn changed(&self, view: &ObserverView) -> bool {
        let key = ObserverView { mirror: view.mirror.as_ref().map(MirrorView::without_clock), ..view.clone() };
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if last.as_ref() == Some(&key) { return false; }
        *last = Some(key);
        true
    }

    /// Computes, compares and emits as one step under the lock, so two publishers cannot interleave
    /// and leave the UI on an older view while the dedupe holds the newer one. Lock order: this lock
    /// first, then whatever `compute` reads (the host's slots). Neither `compute` nor `emit` may call
    /// back into this `Dedupe`, and no slot's writer may hold a slot guard while publishing.
    pub(crate) fn publish(&self, compute: impl FnOnce() -> ObserverView, emit: impl FnOnce(&ObserverView)) {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let view = compute();
        let key = ObserverView { mirror: view.mirror.as_ref().map(MirrorView::without_clock), ..view.clone() };
        if last.as_ref() == Some(&key) { return; }
        *last = Some(key);
        emit(&view); // still under the lock: emit order is compare order
    }
}

/// Payload of `radar://events-reset`: one fixed word, never data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EventsReset {
    reason: &'static str,
}

impl EventsReset {
    /// The observer's epoch changed (it restarted or cleared), so the mirrored list was emptied.
    pub(crate) fn observer_restarted() -> Self { Self { reason: "observerRestarted" } }
}

#[cfg(all(test, windows))]
mod tests;
