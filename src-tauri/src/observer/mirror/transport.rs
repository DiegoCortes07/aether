//! One-shot mirror transport: every poll is connect → peer-checked handshake → one request →
//! one response → disconnect. The connection never outlives the call, so the serial observer
//! is held for about one round trip. No thread, loop, timer or retry: the caller paces polls
//! with `Mirror::retry_delay_ms`.
//!
//! Read-only by construction: the generic exchange is private and the only public entry points
//! are `poll_once` (always `EventsAfter`) and `query` (`Query` has only Status, Usage and Away), so
//! nothing in this module can send `Stop`; the mirror must not stop the observer.
//!
//! Time bound, with `T` = `timeout`: connect waits at most `T` (busy pipe). After that the whole
//! handshake + request + response shares one IO deadline of `T`, enforced by `Bounded`, which
//! refuses every read/write once it has passed. `IpcStream` cannot shorten its own per-operation
//! deadline (also `T`), so one operation that began just before the deadline may finish up to `T`
//! later. Total: at most `3T` plus scheduling noise, however slowly a peer drips bytes.
//!
//! Error mapping (`TransportError`); error text never reaches the caller, only the kind:
//!
//! | Phase                                              | Cause                                              | Kind          |
//! |----------------------------------------------------|----------------------------------------------------|---------------|
//! | `IpcStream::connect`                              | `NotFound` (no such pipe)                          | `Unavailable` |
//! | `IpcStream::connect`                              | `TimedOut` (`PIPE_BUSY` until the deadline)        | `Busy`        |
//! | `IpcStream::connect`                              | `PermissionDenied` (owner/DACL squatting defense)  | `Rejected`    |
//! | `IpcStream::connect`                              | `InvalidInput` (bad label; retrying cannot help)   | `Rejected`    |
//! | `IpcStream::connect`                              | any other OS error (no connection was made)        | `Unavailable` |
//! | `Session::connect` peer check                      | `PermissionDenied`                                 | `Rejected`    |
//! | `Session::connect` hello exchange                  | `InvalidData`: bad hello, but also EOF/timeout/IO  | `Rejected`    |
//! | request write, response read (or undecodable frame)| any error, including EOF and timeout               | `Broken`      |
//!
//! The session maps every handshake failure to `InvalidData`, so a peer that vanishes, stalls or
//! exceeds the deadline during the hello reads as `Rejected`, not `Broken`. A crashing or
//! restarting observer can therefore show `Rejected` briefly; the mirror backs off the same way
//! for both, so no behaviour depends on the difference.
//!
//! On Unix the stream is a socket (`ipc`), with two differences that change only the status word shown (the backoff
//! is the same for every kind). A socket queues a client that
//! arrives while the observer serves another, so a held observer is not refused at connect (`Busy`): the client waits for
//! the hello answer and its deadline reads as `Rejected`. And a server that closed before the hello makes the hello
//! write itself fail (`ipc::peer_closed`), which also reads as `Rejected`, as the pipe's end of stream does. A
//! missing folder, a missing socket and a socket nobody listens on are `Unavailable`; a folder or socket that fails the
//! ownership/mode checks is `Rejected`.
use super::{Mirror, Outcome, TransportError};
use crate::observer::api::{Request, Response};
use crate::observer::protocol::Session;
use crate::observer::ipc::IpcStream;
use std::io::{self, ErrorKind, Read, Write};
use std::time::{Duration, Instant};

/// Result of one poll: the mirror's effects to perform, or why nothing arrived. In the second
/// case `Mirror::on_transport_error` has already been called.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PollResult {
    Applied(Outcome),
    Failed(TransportError),
}

/// The read-only requests besides the mirror's own `EventsAfter`. Deliberately has no stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Query { Status, Usage, Away { since: u64 } }

impl Query {
    fn request(self) -> Request {
        match self { Query::Status => Request::Status {}, Query::Usage => Request::Usage {}, Query::Away { since } => Request::Away { since } }
    }
}

/// A pipe stream under one total deadline: every read/write fails with `TimedOut` once it passes.
struct Bounded { inner: IpcStream, deadline: Instant }

impl Bounded {
    fn live(&self) -> io::Result<()> {
        if Instant::now() >= self.deadline { Err(io::Error::new(ErrorKind::TimedOut, "observer exchange deadline")) } else { Ok(()) }
    }
}

impl Read for Bounded {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> { self.live()?; self.inner.read(out) }
}

impl Write for Bounded {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> { self.live()?; self.inner.write(data) }
    fn flush(&mut self) -> io::Result<()> { self.inner.flush() }
}

fn connect_error(error: io::Error) -> TransportError {
    match error.kind() {
        ErrorKind::TimedOut => TransportError::Busy,
        ErrorKind::PermissionDenied | ErrorKind::InvalidInput => TransportError::Rejected,
        _ => TransportError::Unavailable, // NotFound and anything else: no connection exists
    }
}

fn handshake_error(error: io::Error) -> TransportError {
    match error.kind() {
        ErrorKind::PermissionDenied | ErrorKind::InvalidData => TransportError::Rejected,
        kind if crate::observer::ipc::peer_closed(kind) => TransportError::Rejected,
        _ => TransportError::Broken,
    }
}

/// Sends one request and returns its response over a fresh connection, dropped before return.
/// Private on purpose: see the module docs (no `Stop` path).
fn exchange(label: &str, request: &Request, timeout: Duration) -> Result<Response, TransportError> {
    let inner = IpcStream::connect(label, timeout).map_err(connect_error)?;
    let stream = Bounded { inner, deadline: Instant::now() + timeout };
    let mut session = Session::connect(stream, |s| s.inner.verify_peer_user()).map_err(handshake_error)?;
    session.write(request).map_err(|_| TransportError::Broken)?;
    session.read().map_err(|_| TransportError::Broken)
}

/// One read-only query (Status, Usage or Away) over a fresh connection; same bounds as `poll_once`.
pub(crate) fn query(label: &str, query: Query, timeout: Duration) -> Result<Response, TransportError> {
    exchange(label, &query.request(), timeout)
}

/// One mirror poll: exchange `mirror.next_request()`, then `apply` the response (an observer
/// error response is applied too: the mirror records it and the poll still counts as delivered).
pub(crate) fn poll_once(label: &str, mirror: &mut Mirror, timeout: Duration, now_ms: u64) -> PollResult {
    match exchange(label, &mirror.next_request(), timeout) {
        Ok(response) => PollResult::Applied(mirror.apply(response, now_ms)),
        Err(kind) => {
            mirror.on_transport_error(kind, now_ms);
            PollResult::Failed(kind)
        }
    }
}

#[cfg(test)]
mod tests;
