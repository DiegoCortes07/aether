//! Serial, authenticated observer server over the private local endpoint (named pipe on Windows, Unix socket elsewhere).
//!
//! One connection is served at a time. Every pipe operation (accept, handshake, each
//! request read, each response write) is bounded by the same `timeout`, so an idle or
//! stalled client can hold the server for about one deadline before it is dropped. A client that
//! sends a request and never reads the reply holds it about two (the reply write, then the
//! best-effort flush in `reset`).
//! The single pipe instance (and so the name) is created once and owned until `serve` returns; it is
//! reused for every connection (`accept`, then `reset` once the stream is gone). A client that
//! arrives meanwhile gets PIPE_BUSY and is served via `WaitNamedPipe` after the current one
//! leaves; there is no queue order. Nothing here logs; errors carry no request data.
//!
//! | Event | Action |
//! |---|---|
//! | endpoint creation fails (incl. name already owned) | return the error; never two servers per label |
//! | accept times out | keep listening (no reset needed), re-check stop |
//! | accept fails (incl. early client disconnect) | `reset`, pause 10 ms, continue |
//! | session over (any reason) | drop the stream, `reset`, continue |
//! | `reset` fails | retried 3 times, 10 ms apart; then return the error (no spin) |
//! | peer user check or handshake fails | drop the connection, continue |
//! | request read times out, EOF, invalid frame, or write fails | end that connection only |
//! | authenticated `Stop {}` | acknowledge (best effort), set stop, return `Ok` |
//! | client disconnect | never sets stop |
use super::api::{dispatch_reply, DispatchReply, HostFacts, Inputs, Request};
use super::protocol::Session;
use super::ipc::{self, IpcStream, LocalIpcEndpoint};
use super::ownership::Guard;
use crate::store::EventStore;
use crate::usage::UsageStore;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::sleep;
use std::time::Duration;

/// Pause after a failed accept, so a persistent error cannot become a busy loop.
const PACE: Duration = Duration::from_millis(10);
/// Consecutive `reset` failures tolerated before `serve` returns the error.
const RESET_ATTEMPTS: u32 = 3;

/// Serve until `stop` is set (by the caller, or by an authenticated `Stop {}`). `stop` is
/// checked between connections and before each request read, so a caller-set stop takes effect
/// within about one `timeout` (the pending operation's deadline), even with an active client.
/// `host_status` is called per request so host facts (e.g. capture enabled, the latest Claude status)
/// stay current; it returns a `HostFacts` or just a `HostStatus`.
/// Without an owner guard: the tests' entry (production goes through `serve_as`).
#[cfg(test)]
pub(crate) fn serve<H: Into<HostFacts>>(
    label: &str,
    timeout: Duration,
    events: &EventStore,
    usage: &UsageStore,
    host_status: impl Fn() -> H,
    stop: &AtomicBool,
) -> io::Result<()> {
    serve_as(label, None, timeout, events, usage, host_status, stop)
}

/// `serve` for the process that holds the data root's ownership lock (`owner`): on Unix it alone may replace the socket
/// file a dead observer left behind. The endpoint removes its own socket when `serve` returns.
pub(crate) fn serve_as<H: Into<HostFacts>>(
    label: &str,
    owner: Option<&Guard>,
    timeout: Duration,
    events: &EventStore,
    usage: &UsageStore,
    host_status: impl Fn() -> H,
    stop: &AtomicBool,
) -> io::Result<()> {
    let mut endpoint = ipc::bind(label, owner)?;
    while !stop.load(Ordering::SeqCst) {
        match endpoint.accept(timeout) {
            Ok(stream) => {
                if let Ok(session) = Session::accept(stream, |s: &IpcStream| s.verify_peer_user()) {
                    if converse(session, events, usage, &host_status, stop) { stop.store(true, Ordering::SeqCst); }
                }
                reset(&mut endpoint)?; // the stream is gone by now
            }
            Err(error) if error.kind() == io::ErrorKind::TimedOut => {} // still listening
            Err(_) => {
                reset(&mut endpoint)?;
                sleep(PACE);
            }
        }
    }
    Ok(())
}

/// Makes the instance listen again, retrying a failure a few times (paced) before giving up.
fn reset(endpoint: &mut LocalIpcEndpoint) -> io::Result<()> {
    let mut result = endpoint.reset();
    for _ in 1..RESET_ATTEMPTS {
        if result.is_ok() { break; }
        sleep(PACE);
        result = endpoint.reset();
    }
    result
}

/// Returns true only when the client sent `Stop {}`.
fn converse<H: Into<HostFacts>>(
    mut session: Session<IpcStream>,
    events: &EventStore,
    usage: &UsageStore,
    host_status: &impl Fn() -> H,
    stop: &AtomicBool,
) -> bool {
    // `stop` is checked before every read, so a caller-set stop ends even an active connection.
    while !stop.load(Ordering::SeqCst) {
        let Ok(request) = session.read::<Request>() else { break };
        let HostFacts { status, claude, write_failures, feed, away, agy } = host_status().into();
        let reply = dispatch_reply(&request, &Inputs { events, usage, status }, claude, agy, write_failures, feed.as_ref(), away.as_ref());
        let wrote = match reply {
            DispatchReply::Encoded(frame) => session.write_encoded(&frame).is_ok(),
            DispatchReply::Value(response) => session.write(&response).is_ok(),
        };
        // An authenticated stop is honoured even if the acknowledgement could not be delivered.
        if request == (Request::Stop {}) { return true; }
        if !wrote { break; }
    }
    false
}

#[cfg(test)]
mod tests;
