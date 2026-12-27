//! Pure mirror state machine: decides what to request next and how each observer response
//! changes the local event store. No pipe, thread, clock or randomness; the caller supplies
//! `now_ms` and performs every effect listed in `Outcome`. Inert until a client drives it.
use super::api::{ErrorCode, Request, Response};
use crate::store::{CursorGap, EventCursor, MAX_EVENT_PAGE_SIZE, SequencedEvent};

/// Events requested per poll (half the store maximum; the observer may still return fewer).
pub(crate) const PAGE_LIMIT: u32 = 128;
/// Retry delay after the first consecutive failure; doubles per failure up to the cap.
pub(crate) const BACKOFF_BASE_MS: u64 = 500;
pub(crate) const BACKOFF_CAP_MS: u64 = 30_000;
const _: () = assert!(PAGE_LIMIT as usize <= MAX_EVENT_PAGE_SIZE);

/// What the future transport reports when no response arrived.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TransportError {
    /// Pipe busy: another client holds the single serial instance.
    Busy,
    /// Not found (or another connect failure): no observer is running. A connect timeout is `Busy`.
    Unavailable,
    /// Peer check or handshake refused.
    Rejected,
    /// IO failure mid-session.
    Broken,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ErrorKind {
    Transport(TransportError),
    /// The observer answered with an error code.
    Observer(ErrorCode),
    /// A well-formed response of a variant the mirror never asks for (protocol violation).
    Unexpected,
}

/// Honest connection/coverage state. `Live` and `Gap` mean the last exchange succeeded;
/// every failure moves to a non-live state. The mirror has no "connecting" state: it cannot
/// know an attempt started, so it stays `NotConnected` until the first success or failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Status {
    NotConnected,
    /// Last poll succeeded at `at_ms` and no coverage loss is pending.
    Live { at_ms: u64 },
    /// Last poll succeeded at `at_ms` but history was lost (`cause`) and no clean page has followed yet.
    Gap { at_ms: u64, cause: CursorGap },
    ObserverBusy,
    ObserverUnavailable,
    /// Peer/handshake refusal or protocol violation; retrying is allowed but unlikely to help.
    Rejected,
    /// Mid-session IO failure.
    Disconnected,
    /// The observer replied with an error code.
    ObserverError,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Counters {
    pub events_applied: u64,
    /// Events still queued at the observer's most recent high-water mark, not a cumulative loss.
    pub behind: u64,
    pub omitted: u64,
    pub retention_losses: u64,
    pub epoch_resets: u64,
    /// Error responses, unexpected variants and transport failures.
    pub errors: u64,
}

/// Effects the caller must perform, in this order: clear the local store if `clear_store`,
/// then push `events` (in order) into it and the fan-out.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Outcome {
    pub events: Vec<SequencedEvent>,
    /// An advancing page with more to fetch, even if the byte budget shortened it.
    pub drain: bool,
    pub clear_store: bool,
    /// Events the observer skipped in this response (also added to `counters.omitted`).
    pub omitted: u32,
    pub counters: Counters,
}

#[derive(Debug, Clone)]
pub(crate) struct Mirror {
    cursor: Option<EventCursor>,
    page_limit: u32,
    counters: Counters,
    last_error: Option<ErrorKind>,
    last_ok_at_ms: Option<u64>,
    failures: u32,
    status: Status,
}

impl Mirror {
    pub(crate) fn new() -> Self {
        Self { cursor: None, page_limit: PAGE_LIMIT, counters: Counters::default(), last_error: None, last_ok_at_ms: None, failures: 0, status: Status::NotConnected }
    }

    #[cfg(test)]
    pub(crate) fn cursor(&self) -> Option<&EventCursor> { self.cursor.as_ref() }
    /// Observer epoch of the cursor; `None` before the first page and right after a reset.
    #[cfg(test)]
    pub(crate) fn epoch(&self) -> Option<&str> { self.cursor.as_ref().map(|c| c.epoch.as_str()) }
    pub(crate) fn counters(&self) -> Counters { self.counters }
    /// Most recent failure, kept as history after recovery; use `status` for the present.
    #[cfg(test)]
    pub(crate) fn last_error(&self) -> Option<ErrorKind> { self.last_error }
    /// Caller time of the last successful Events response (page or reset); kept across failures.
    pub(crate) fn last_ok_at_ms(&self) -> Option<u64> { self.last_ok_at_ms }
    pub(crate) fn consecutive_failures(&self) -> u32 { self.failures }
    pub(crate) fn status(&self) -> Status { self.status }

    pub(crate) fn next_request(&self) -> Request {
        Request::EventsAfter { cursor: self.cursor.clone(), limit: self.page_limit }
    }

    /// 0 while healthy; else `min(cap, base * 2^(failures-1))` = 500, 1000, 2000 … 16000, 30000 ms.
    /// Deterministic, no jitter. Reset by the next applied page.
    pub(crate) fn retry_delay_ms(&self) -> u64 {
        match self.failures {
            0 => 0,
            n => (BACKOFF_BASE_MS << (n - 1).min(16)).min(BACKOFF_CAP_MS),
        }
    }

    pub(crate) fn on_transport_error(&mut self, kind: TransportError, _now_ms: u64) {
        self.status = match kind {
            TransportError::Busy => Status::ObserverBusy,
            TransportError::Unavailable => Status::ObserverUnavailable,
            TransportError::Rejected => Status::Rejected,
            TransportError::Broken => {
                // A large frame may repeatedly miss the exchange deadline on a loaded host.
                // Retry a smaller prefix without skipping the record at the cursor.
                self.page_limit = (self.page_limit / 4).max(1);
                Status::Disconnected
            }
        };
        self.fail(ErrorKind::Transport(kind));
    }

    fn fail(&mut self, kind: ErrorKind) {
        self.failures = self.failures.saturating_add(1);
        self.counters.errors += 1;
        self.last_error = Some(kind);
    }

    /// Apply one response to `EventsAfter`. Error and unexpected responses change nothing but
    /// counters and status. A page is rejected as a reset when its gap is `EpochMismatch` or
    /// `FutureCursor`, or when a cursor is held and the page's epoch differs from it, or when
    /// no gap is reported yet `next` is behind the cursor. A reset discards the page's events
    /// and omitted count (the refetch from `None` re-delivers them), clears the cursor and
    /// counts one epoch reset; status is `Gap` until a page without a gap arrives.
    /// `RetentionLoss` pages are applied (they restart at the oldest retained record), count
    /// one loss, and show `Gap` until the next page without a gap.
    pub(crate) fn apply(&mut self, response: Response, now_ms: u64) -> Outcome {
        let mut out = Outcome { events: vec![], drain: false, clear_store: false, omitted: 0, counters: self.counters };
        match response {
            Response::Events { page, omitted } => {
                let reset = match (&self.cursor, page.gap) {
                    (_, Some(CursorGap::EpochMismatch | CursorGap::FutureCursor)) => true,
                    (Some(c), gap) => page.next.epoch != c.epoch || (gap.is_none() && page.next.sequence < c.sequence),
                    (None, _) => false,
                };
                self.failures = 0;
                self.last_ok_at_ms = Some(now_ms);
                if reset {
                    self.cursor = None;
                    self.counters.behind = 0;
                    self.page_limit = PAGE_LIMIT;
                    self.counters.epoch_resets += 1;
                    out.clear_store = true;
                    let cause = match page.gap {
                        Some(CursorGap::FutureCursor) => CursorGap::FutureCursor,
                        _ => CursorGap::EpochMismatch,
                    };
                    self.status = Status::Gap { at_ms: now_ms, cause };
                } else {
                    // `next` is the only continuation. Highwater tells us whether to wait,
                    // not where to resume. A short or omitted page can still have a backlog.
                    self.counters.behind = page.highwater.sequence.saturating_sub(page.next.sequence);
                    out.drain = self.counters.behind > 0 && page.next.epoch == page.highwater.epoch
                        && page.next.sequence > self.cursor.as_ref().map_or(0, |c| c.sequence)
                        && (!page.events.is_empty() || omitted > 0);
                    self.page_limit = if out.drain { (self.page_limit + 1).min(PAGE_LIMIT) } else { PAGE_LIMIT };
                    self.counters.events_applied += page.events.len() as u64;
                    self.counters.omitted += u64::from(omitted);
                    self.status = match page.gap {
                        Some(cause) => Status::Gap { at_ms: now_ms, cause },
                        None => Status::Live { at_ms: now_ms },
                    };
                    self.counters.retention_losses += u64::from(page.gap == Some(CursorGap::RetentionLoss));
                    self.cursor = Some(page.next);
                    out.events = page.events;
                    out.omitted = omitted;
                }
            }
            Response::Error { code } => {
                self.status = Status::ObserverError;
                self.fail(ErrorKind::Observer(code));
            }
            Response::Status { .. } | Response::Usage { .. } | Response::Away { .. } | Response::Stopping {} => {
                self.status = Status::Rejected;
                self.fail(ErrorKind::Unexpected);
            }
        }
        out.counters = self.counters;
        out
    }
}

mod transport;
pub(crate) use transport::{query, Query};
mod client;
pub(crate) use client::{Client, End, Report};
mod usage;
pub(crate) use usage::{FeedSink, UsageMirror};

#[cfg(test)]
mod tests;
