//! What a client knows about observation coverage: who captures, how the mirror of the observer
//! process is doing, and what that observer reported about itself. The terminal client reads it.
//!
//! The view is plain data with fixed words and numbers only. It never carries OS error text,
//! paths, process ids or SIDs; the mirror keeps only error kinds, and this module maps those to
//! the words below. Keys are camelCase and always present (`null` when absent), so a reader can
//! rely on one shape.
//!
//! ```json
//! { "mode": "client",
//!   "mirror": null | { "status": "...", "atMs": n|null, "gapCause": "..."|null, "endedReason": "..."|null,
//!                      "lastOkAtMs": n|null, "consecutiveFailures": n, "eventsApplied": n,
//!                      "omitted": n, "retentionLosses": n, "epochResets": n },
//!   "usageMergeRunning": null | bool,
//!   "observer": null | { "captureEnabled": bool, "writeFailures": n|null },
//!   "launch": null | { "outcome": "launched" | "joined" | "fallback",
//!                      "reason": null | "spawnFailed" | "exitedEarly" | "notReady" } }
//! ```
//!
//! `mode`: `client` another process (the observer) owns capture and this one mirrors it. `owner` and
//! `unguarded` remain in `Mode` because the observer's control channel refuses every mode but
//! `client` (`control::run`); since the desktop app was removed no process builds a view in them.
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
//! `launch` (T6c5c1; `null` when no launch decision exists, e.g. no data root): how the client reached the observer.
//! `launched` its launch attempt saw an observer answer (another client may have won the start race); `joined` one
//! already answered; `fallback` the launch failed, with `reason` (`spawnFailed` the copy or process could not be
//! created, `exitedEarly` the child died before answering, `notReady` no answer in time). `reason` is set only with
//! `fallback`.
use super::mirror::{Counters, Status};
use crate::store::CursorGap;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
// `Owner` and `Unguarded` are built only by tests: see the module text.
#[allow(dead_code)]
pub(crate) enum Mode { Owner, Client, Unguarded }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum EndedReason { Stopped, Panicked }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum LaunchOutcome { Launched, Joined, Fallback }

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
    /// view a client shows: the terminal compares it with its own.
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
    #[serde(skip_serializing_if = "Option::is_none")]
    behind: Option<u64>,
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
            behind: (counters.behind > 0).then_some(counters.behind),
        }
    }

    pub(crate) fn from_report(report: &super::mirror::Report) -> Self {
        use super::mirror::End;
        let ended = report.ended.map(|end| match end { End::Stopped => EndedReason::Stopped, End::Panicked => EndedReason::Panicked });
        Self::new(report.status, report.counters, report.last_ok_at_ms, report.consecutive_failures, ended)
    }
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
    /// The same view carrying how startup reached its mode (fixed for the whole run).
    pub(crate) fn with_launch(self, launch: Option<Launch>) -> Self { Self { launch, ..self } }

    pub(crate) fn client(report: Option<&super::mirror::Report>, usage_merge_running: bool, observer: Option<ObserverFacts>) -> Self {
        Self { mode: Mode::Client, mirror: report.map(MirrorView::from_report), usage_merge_running: Some(usage_merge_running), observer, launch: None }
    }
}

#[cfg(test)]
mod tests;
