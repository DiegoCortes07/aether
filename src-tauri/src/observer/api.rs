//! Read-only observer request dispatcher. Pure and synchronous: no transport, thread or
//! store mutation. Events are returned exactly as retained (text already stripped when
//! capture was off); nothing is added, reconstructed or truncated.
use super::build_id::BUILD_ID;
use super::feed_wire::{self, FeedStream};
use crate::agent_feed::worker::CoverageSnapshot;
use super::protocol::{EncodedFrame, MAX_FRAME_BYTES};
use crate::store::{EventCursor, EventPage, EventStore, MAX_EVENT_PAGE_SIZE};
use crate::usage::{AgyUsageStatus, ClaudeUsageStatus, PlanUsage, UsageStore};
use serde::{Deserialize, Serialize};

/// Largest serialized `Response`: 64 KiB of headroom below the protocol frame limit.
pub(crate) const RESPONSE_BUDGET_BYTES: usize = MAX_FRAME_BYTES - 64 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Request {
    // Empty struct variants so `deny_unknown_fields` applies (it is ignored on internally tagged unit variants).
    Status {},
    EventsAfter { cursor: Option<EventCursor>, limit: u32 },
    Usage {},
    /// What happened since the client's user last looked (`since`, epoch ms): bandeja-riel-orbita S15.
    Away { since: u64 },
    /// Ask the server loop to end; acknowledged with `Response::Stopping`. Dispatch itself stops nothing.
    Stop {},
}

/// Fixed codes; never carry or echo request input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ErrorCode {
    InvalidLimit,
    /// The usage list alone exceeds `RESPONSE_BUDGET_BYTES` (events are skipped instead).
    ResponseTooLarge,
    Internal,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Response {
    /// `epoch`/`highwater` come from the event store; `capture_enabled` from the host. `write_failures` is
    /// the host's count of observation writes that failed (its database); optional both ways like
    /// `claude_status`, and absent when the host has no database.
    Status {
        epoch: String,
        highwater: u64,
        capture_enabled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        write_failures: Option<u64>,
        /// The serving binary's `BUILD_ID`; absent from an observer that predates build identity.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        build: Option<String>,
        /// The last coverage of the observer's feed worker, bounded (`feed_wire::MAX_STREAMS`). Absent from an
        /// observer without a feed worker or one that predates the field: a client then reads «sin datos»,
        /// never zero. `Some(vec![])` means the worker exists and has not finished a pass.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        feed: Option<Vec<FeedStream>>,
    },
    /// `omitted` counts events skipped because one event alone exceeded the budget (else 0).
    Events { page: EventPage, omitted: u32 },
    /// `claude_status` is the observer's latest Claude connection status. Optional both ways: an
    /// older observer omits it and an older client ignores it; `None` is never serialized.
    Usage {
        usage: Vec<PlanUsage>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        claude_status: Option<ClaudeUsageStatus>,
        /// Where the passive Antigravity reading stands; optional both ways like `claude_status`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agy_status: Option<AgyUsageStatus>,
    },
    /// Answers `Request::Away`: at most `away::MAX_ROWS` rows, worst first, how many more and whether part of the time
    /// nobody watched. An observer without the log answers `Error { code: Internal }`.
    Away { report: crate::away::AwayReport },
    /// Acknowledges `Request::Stop`; the transport owns the actual stop.
    Stopping {},
    Error { code: ErrorCode },
}

/// Host-owned facts the stores do not hold.
#[derive(Debug, Clone, Copy)]
pub(crate) struct HostStatus {
    pub capture_enabled: bool,
}

/// What a host reports per request: the capture flag, its latest Claude status and its database
/// write-failure count, when it has them.
/// `HostStatus` converts, so a host with nothing else to report keeps returning it.
#[derive(Debug, Clone)]
pub(crate) struct HostFacts {
    pub status: HostStatus,
    pub claude: Option<ClaudeUsageStatus>,
    pub write_failures: Option<u64>,
    /// The feed worker's shared snapshot (a handle only; copied under its lock when `Status` is answered).
    pub feed: Option<CoverageSnapshot>,
    /// What the host saw happen, for `Away` (a handle only).
    pub away: Option<AwaySource>,
    /// Why there is, or is not, an Antigravity status line reading (`agy_statusline`).
    pub agy: Option<AgyUsageStatus>,
}

impl From<HostStatus> for HostFacts {
    fn from(status: HostStatus) -> Self { Self { status, claude: None, write_failures: None, feed: None, away: None, agy: None } }
}

/// The host's log of what happened and its database, to answer `Away`.
#[derive(Clone)]
pub(crate) struct AwaySource {
    pub log: std::sync::Arc<crate::away::AwayLog>,
    pub memory: Option<std::sync::Arc<crate::persistence::Memory>>,
}

impl std::fmt::Debug for AwaySource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("AwaySource") }
}

pub(crate) struct Inputs<'a> {
    pub events: &'a EventStore,
    pub usage: &'a UsageStore,
    pub status: HostStatus,
}

fn error(code: ErrorCode) -> Response { Response::Error { code } }

/// Dispatched reply for the transport loop: either already framed during budget validation (avoiding a second
/// JSON serialization) or a small `Response` ready for `Session::write`.
pub(crate) enum DispatchReply {
    Encoded(EncodedFrame),
    Value(Response),
}

#[cfg(test)]
pub(crate) fn dispatch(request: &Request, inputs: &Inputs) -> Response { dispatch_with(request, inputs, None, None, None, None, None) }

/// `dispatch` plus the host's Claude and Antigravity statuses (only `Usage` carries them), write-failure count and feed coverage (only `Status` does).
/// The feed lock is held only for the copy; a `Status` over budget with it is sent without it. `away` answers `Away`.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn dispatch_with(request: &Request, inputs: &Inputs, claude: Option<ClaudeUsageStatus>, agy: Option<AgyUsageStatus>, write_failures: Option<u64>, feed: Option<&CoverageSnapshot>, away: Option<&AwaySource>) -> Response {
    dispatch_inner(request, inputs, claude, agy, write_failures, feed, away).0
}

/// Same semantics as `dispatch_with`, returning the already-serialized wire frame whenever budget validation already
/// encoded the response so the server writes it directly without serializing a second time.
pub(crate) fn dispatch_reply(request: &Request, inputs: &Inputs, claude: Option<ClaudeUsageStatus>, agy: Option<AgyUsageStatus>, write_failures: Option<u64>, feed: Option<&CoverageSnapshot>, away: Option<&AwaySource>) -> DispatchReply {
    match dispatch_inner(request, inputs, claude, agy, write_failures, feed, away) {
        (_, Some(frame)) => DispatchReply::Encoded(frame),
        (response, None) => DispatchReply::Value(response),
    }
}

fn dispatch_inner(request: &Request, inputs: &Inputs, claude: Option<ClaudeUsageStatus>, agy: Option<AgyUsageStatus>, write_failures: Option<u64>, feed: Option<&CoverageSnapshot>, away: Option<&AwaySource>) -> (Response, Option<EncodedFrame>) {
    match request {
        Request::Away { since } => match away {
            Some(source) => {
                let now = crate::collector::now_ms();
                (Response::Away { report: crate::away::report(source.memory.as_deref(), &source.log, *since, now) }, None)
            }
            None => (error(ErrorCode::Internal), None),
        },
        Request::Status {} => {
            let highwater = inputs.events.highwater();
            let mut response = Response::Status {
                epoch: highwater.epoch,
                highwater: highwater.sequence,
                capture_enabled: inputs.status.capture_enabled,
                write_failures,
                build: Some(BUILD_ID.to_owned()),
                feed: feed.map(feed_wire::read),
            };
            match EncodedFrame::try_encode(&response, RESPONSE_BUDGET_BYTES) {
                Ok(Some(frame)) => (response, Some(frame)),
                _ => {
                    if let Response::Status { feed, .. } = &mut response { *feed = None; }
                    (response, None)
                }
            }
        }
        Request::Stop {} => (Response::Stopping {}, None),
        Request::Usage {} => {
            let response = Response::Usage { usage: inputs.usage.all(), claude_status: claude, agy_status: agy };
            match EncodedFrame::try_encode(&response, RESPONSE_BUDGET_BYTES) {
                Ok(Some(frame)) => (response, Some(frame)),
                Ok(None) => (error(ErrorCode::ResponseTooLarge), None),
                Err(()) => (error(ErrorCode::Internal), None),
            }
        }
        Request::EventsAfter { cursor, limit } => {
            let mut limit = *limit as usize;
            if !(1..=MAX_EVENT_PAGE_SIZE).contains(&limit) { return (error(ErrorCode::InvalidLimit), None); }
            // Halve and re-read from the same cursor; `next` always follows the returned events.
            loop {
                let Ok(page) = inputs.events.read_page(cursor.as_ref(), limit) else {
                    return (error(ErrorCode::Internal), None);
                };
                let response = Response::Events { page, omitted: 0 };
                match EncodedFrame::try_encode(&response, RESPONSE_BUDGET_BYTES) {
                    Ok(Some(frame)) => return (response, Some(frame)),
                    Ok(None) if limit > 1 => limit /= 2,
                    Ok(None) => {
                        // One event alone is too large: advance past it, uncut, and count it.
                        let Response::Events { mut page, .. } = response else { return (error(ErrorCode::Internal), None) };
                        page.events.clear();
                        return (Response::Events { page, omitted: 1 }, None);
                    }
                    Err(()) => return (error(ErrorCode::Internal), None),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
