//! Serial, authenticated observer server over the private local pipe. Windows only.
//!
//! One connection is served at a time. Every pipe operation (accept, handshake, each
//! request read, each response write) is bounded by the same `timeout`, so an idle or
//! stalled client can hold the server for at most about one deadline before it is dropped.
//! Known gap (U11b): the name is unowned while the endpoint is recreated, so a waiting client
//! may see NotFound and must retry; there is no pre-created queue. Nothing here logs; errors
//! carry no request data.
//!
//! | Event | Action |
//! |---|---|
//! | endpoint creation fails (incl. name already owned) | return the error; never two servers per label |
//! | accept times out or fails (incl. early client disconnect) | recreate the endpoint, re-check stop |
//! | peer user check or handshake fails | drop the connection, continue |
//! | request read times out, EOF, invalid frame, or write fails | end that connection only |
//! | authenticated `Stop {}` | acknowledge (best effort), set stop, return `Ok` |
//! | client disconnect | never sets stop |
use super::api::{dispatch, HostStatus, Inputs, Request};
use super::protocol::Session;
use super::windows_pipe::{LocalPipeEndpoint, PipeStream};
use crate::store::EventStore;
use crate::usage::UsageStore;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Serve until `stop` is set (by the caller, or by an authenticated `Stop {}`). `stop` is
/// checked between connections and before each request read, so a caller-set stop takes effect
/// within about one `timeout` (the pending operation's deadline), even with an active client.
/// `host_status` is called per request so host facts (e.g. capture enabled) stay current.
pub(crate) fn serve(
    label: &str,
    timeout: Duration,
    events: &EventStore,
    usage: &UsageStore,
    host_status: impl Fn() -> HostStatus,
    stop: &AtomicBool,
) -> io::Result<()> {
    while !stop.load(Ordering::SeqCst) {
        let endpoint = LocalPipeEndpoint::create(label)?;
        let Ok(stream) = endpoint.accept(timeout) else { continue };
        let Ok(session) = Session::accept(stream, |s: &PipeStream| s.verify_peer_user()) else { continue };
        if converse(session, events, usage, &host_status, stop) { stop.store(true, Ordering::SeqCst); }
    }
    Ok(())
}

/// Returns true only when the client sent `Stop {}`.
fn converse(
    mut session: Session<PipeStream>,
    events: &EventStore,
    usage: &UsageStore,
    host_status: &impl Fn() -> HostStatus,
    stop: &AtomicBool,
) -> bool {
    // `stop` is checked before every read, so a caller-set stop ends even an active connection.
    while !stop.load(Ordering::SeqCst) {
        let Ok(request) = session.read::<Request>() else { break };
        let response = dispatch(&request, &Inputs { events, usage, status: host_status() });
        let wrote = session.write(&response).is_ok();
        // An authenticated stop is honoured even if the acknowledgement could not be delivered.
        if request == (Request::Stop {}) { return true; }
        if !wrote { break; }
    }
    false
}

#[cfg(test)]
mod tests;
