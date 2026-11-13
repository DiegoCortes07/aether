//! Read-only observer request dispatcher. Pure and synchronous: no transport, thread or
//! store mutation. Events are returned exactly as retained (text already stripped when
//! capture was off); nothing is added, reconstructed or truncated.
use super::build_id::BUILD_ID;
use super::feed_wire::{self, FeedStream};
use crate::agent_feed::worker::CoverageSnapshot;
use super::protocol::MAX_FRAME_BYTES;
use crate::store::{EventCursor, EventPage, EventStore, MAX_EVENT_PAGE_SIZE};
use crate::usage::{ClaudeUsageStatus, PlanUsage, UsageStore};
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
    },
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
}

impl From<HostStatus> for HostFacts {
    fn from(status: HostStatus) -> Self { Self { status, claude: None, write_failures: None, feed: None } }
}

pub(crate) struct Inputs<'a> {
    pub events: &'a EventStore,
    pub usage: &'a UsageStore,
    pub status: HostStatus,
}

fn error(code: ErrorCode) -> Response { Response::Error { code } }

fn fits(response: &Response) -> Result<bool, ()> {
    serde_json::to_vec(response).map(|b| b.len() <= RESPONSE_BUDGET_BYTES).map_err(|_| ())
}

#[cfg(test)]
pub(crate) fn dispatch(request: &Request, inputs: &Inputs) -> Response { dispatch_with(request, inputs, None, None, None) }

/// `dispatch` plus the host's Claude status (only `Usage` carries it), write-failure count and feed coverage (only `Status` does).
/// The feed lock is held only for the copy; a `Status` over budget with it is sent without it.
pub(crate) fn dispatch_with(request: &Request, inputs: &Inputs, claude: Option<ClaudeUsageStatus>, write_failures: Option<u64>, feed: Option<&CoverageSnapshot>) -> Response {
    match request {
        Request::Status {} => match inputs.events.read_page(None, 1) {
            Ok(page) => {
                let mut response = Response::Status {
                    epoch: page.highwater.epoch,
                    highwater: page.highwater.sequence,
                    capture_enabled: inputs.status.capture_enabled,
                    write_failures,
                    build: Some(BUILD_ID.to_owned()),
                    feed: feed.map(feed_wire::read),
                };
                if !matches!(fits(&response), Ok(true)) {
                    if let Response::Status { feed, .. } = &mut response { *feed = None; }
                }
                response
            }
            Err(_) => error(ErrorCode::Internal),
        },
        Request::Stop {} => Response::Stopping {},
        Request::Usage {} => {
            let response = Response::Usage { usage: inputs.usage.all(), claude_status: claude };
            match fits(&response) {
                Ok(true) => response,
                Ok(false) => error(ErrorCode::ResponseTooLarge),
                Err(()) => error(ErrorCode::Internal),
            }
        }
        Request::EventsAfter { cursor, limit } => {
            let mut limit = *limit as usize;
            if !(1..=MAX_EVENT_PAGE_SIZE).contains(&limit) { return error(ErrorCode::InvalidLimit); }
            // Halve and re-read from the same cursor; `next` always follows the returned events.
            loop {
                let Ok(page) = inputs.events.read_page(cursor.as_ref(), limit) else {
                    return error(ErrorCode::Internal);
                };
                let response = Response::Events { page, omitted: 0 };
                match fits(&response) {
                    Ok(true) => return response,
                    Ok(false) if limit > 1 => limit /= 2,
                    Ok(false) => {
                        // One event alone is too large: advance past it, uncut, and count it.
                        let Response::Events { mut page, .. } = response else { return error(ErrorCode::Internal) };
                        page.events.clear();
                        return Response::Events { page, omitted: 1 };
                    }
                    Err(()) => return error(ErrorCode::Internal),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
