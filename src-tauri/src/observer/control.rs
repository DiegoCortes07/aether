//! The explicit "stop the shared observer" action (D8 q4): closing a client never stops the
//! observer, only this does. It is the ONLY code path in the product that sends `Request::Stop`:
//! the mirror transport has no stop (a structural test keeps it that way).
//!
//! Same authenticated path as the mirror: `IpcStream::connect` + `Session::connect` with the
//! peer-user check, one request (`Stop`), one response (`Stopping`), then the connection drops.
//! Time bound, as in the mirror transport: connect waits at most `T`; handshake + exchange share
//! one deadline of `T` enforced by `Bounded` (one operation that began just before it may finish
//! up to `T` later), so at most `3T`.
//!
//! Errors are fixed words (`StopError::word`); OS text never leaves this module.
use crate::observer::api::{Request, Response};
use crate::observer::protocol::Session;
use crate::observer::status_view::Mode;
use crate::observer::ipc::IpcStream;
use crate::persistence::{AuditEntry, Memory};
use std::io::{self, ErrorKind, Read, Write};
use std::time::{Duration, Instant};

/// Audit `action_kind` of a stop request.
pub(crate) const ACTION_KIND: &str = "observer_stop";
/// Audit `action_kind` when the terminal replaces an observer built from other code, with nobody asking: not an approval.
pub(crate) const REPLACE_KIND: &str = "observer_replace";
/// Upper bound the stop callers pass as `timeout` (so the whole action takes at most ~3×).
pub(crate) const COMMAND_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StopError {
    /// No observer is listening.
    Unavailable,
    /// Another client holds the observer's single pipe instance.
    Busy,
    /// Peer check or handshake refused.
    Rejected,
    /// IO failure mid-exchange.
    Broken,
    /// The peer answered something other than `Stopping`.
    Unexpected,
}

impl StopError {
    pub(crate) fn word(self) -> &'static str {
        match self {
            StopError::Unavailable => "unavailable",
            StopError::Busy => "busy",
            StopError::Rejected => "rejected",
            StopError::Broken => "broken",
            StopError::Unexpected => "unexpected",
        }
    }
}

/// A pipe stream under one total deadline: every read/write fails with `TimedOut` once it passes.
struct Bounded { inner: IpcStream, deadline: Instant }

impl Bounded {
    fn live(&self) -> io::Result<()> {
        if Instant::now() >= self.deadline { Err(io::Error::new(ErrorKind::TimedOut, "observer stop deadline")) } else { Ok(()) }
    }
}

impl Read for Bounded {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> { self.live()?; self.inner.read(out) }
}

impl Write for Bounded {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> { self.live()?; self.inner.write(data) }
    fn flush(&mut self) -> io::Result<()> { self.inner.flush() }
}

fn connect_error(error: io::Error) -> StopError {
    match error.kind() {
        ErrorKind::TimedOut => StopError::Busy,
        ErrorKind::PermissionDenied | ErrorKind::InvalidInput => StopError::Rejected,
        _ => StopError::Unavailable,
    }
}

fn handshake_error(error: io::Error) -> StopError {
    match error.kind() {
        ErrorKind::PermissionDenied | ErrorKind::InvalidData => StopError::Rejected,
        kind if crate::observer::ipc::peer_closed(kind) => StopError::Rejected,
        _ => StopError::Broken,
    }
}

/// Asks the observer on `label` to stop and waits for its acknowledgement.
pub(crate) fn stop(label: &str, timeout: Duration) -> Result<(), StopError> {
    let inner = IpcStream::connect(label, timeout).map_err(connect_error)?;
    let stream = Bounded { inner, deadline: Instant::now() + timeout };
    let mut session = Session::connect(stream, |s| s.inner.verify_peer_user()).map_err(handshake_error)?;
    session.write(&Request::Stop {}).map_err(|_| StopError::Broken)?;
    match session.read::<Response>() {
        Ok(Response::Stopping {}) => Ok(()),
        Ok(_) => Err(StopError::Unexpected),
        Err(_) => Err(StopError::Broken),
    }
}

/// Core of the `observer_stop` action: client mode only, audited. Returns a fixed word on failure.
///
/// Like other supervised actions it fails closed: without an audit log nothing is stopped
/// (`audit_unavailable`). One row per attempt: written `pending` before the stop, then updated to
/// `ok` or `failed:<word>` (the fixed `StopError` word; the payload is a constant `{}`). Outside client mode it
/// returns `not_client` and does nothing at all (no connection, no row).
pub(crate) fn run(
    mode: Mode,
    label: Option<&str>,
    memory: Option<&Memory>,
    now_ms: u64,
    timeout: Duration,
    stopper: impl FnOnce(&str, Duration) -> Result<(), StopError>,
) -> Result<(), &'static str> {
    run_as(Origin::User, mode, label, memory, now_ms, timeout, stopper)
}

/// Who asked for the stop, which is what its audit row says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Origin {
    /// The user, with `--observer-stop`: `observer_stop`, approved.
    User,
    /// The terminal client replacing an observer built from other code at startup: `observer_replace`, not an approval.
    Replacement,
}

/// `run` for either origin; only the audit row differs (`action_kind` and `approved_by_user`).
pub(crate) fn run_as(
    origin: Origin,
    mode: Mode,
    label: Option<&str>,
    memory: Option<&Memory>,
    now_ms: u64,
    timeout: Duration,
    stopper: impl FnOnce(&str, Duration) -> Result<(), StopError>,
) -> Result<(), &'static str> {
    if mode != Mode::Client { return Err("not_client"); }
    let memory = memory.ok_or("audit_unavailable")?;
    let label = label.ok_or("unavailable")?;
    let (action_kind, approved_by_user) = match origin { Origin::User => (ACTION_KIND, true), Origin::Replacement => (REPLACE_KIND, false) };
    let entry = AuditEntry {
        id: uuid::Uuid::new_v4().to_string(), timestamp: now_ms, action_kind: action_kind.to_owned(), target_session: None,
        payload: "{}".to_owned(), approved_by_user, execution_status: "pending".to_owned(),
    };
    memory.audit_insert(&entry).map_err(|_| "audit_unavailable")?;
    let result = stopper(label, timeout);
    let status = match result { Ok(()) => "ok".to_owned(), Err(e) => format!("failed:{}", e.word()) };
    // The row already exists; if this update fails it stays `pending`, which is truthful about what was recorded.
    let _ = memory.audit_update_status(&entry.id, &status);
    result.map_err(StopError::word)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod probes;
