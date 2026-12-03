use super::*;
use crate::model::{Agent, AgentEvent, Kind};
use crate::observer::api::HostStatus;
use crate::observer::mirror::Status;
use crate::observer::server::serve;
#[cfg(windows)]
use crate::observer::windows_pipe::CreateNamedPipeW;
use crate::observer::ipc::{IpcStream, LocalIpcEndpoint};
use crate::observer::protocol::Session;
use crate::store::EventStore;
use crate::usage::UsageStore;
use std::io::{self, Read, Write};
#[cfg(windows)]
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::{scope, sleep, ScopedJoinHandle};
use std::time::Instant;

const POLL: Duration = Duration::from_secs(2);

fn label() -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    format!("mirror-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

fn event(ts: u64) -> AgentEvent { AgentEvent::new(Agent::Claude, "s", ts, Kind::ToolStart) }

/// Real `serve` over in-memory stores on a unique local pipe; `timeout` is the server deadline.
struct Fixture { events: EventStore, usage: UsageStore, stop: AtomicBool, label: String, timeout: Duration }
impl Fixture {
    fn new(timeout: Duration) -> Self {
        Self { events: EventStore::new(64), usage: UsageStore::new(), stop: AtomicBool::new(false), label: label(), timeout }
    }
    /// Runs the server in a scoped thread; always stops and joins it before returning.
    fn run<R>(&self, body: impl FnOnce(&Self, &ScopedJoinHandle<'_, io::Result<()>>) -> R) -> R {
        struct StopOnDrop<'a>(&'a AtomicBool); // a panicking body must not leave the server running
        impl Drop for StopOnDrop<'_> { fn drop(&mut self) { self.0.store(true, Ordering::SeqCst); } }
        scope(|s| {
            let server = s.spawn(|| serve(&self.label, self.timeout, &self.events, &self.usage,
                || HostStatus { capture_enabled: true }, &self.stop));
            let _stop = StopOnDrop(&self.stop);
            let result = body(self, &server);
            self.stop.store(true, Ordering::SeqCst);
            assert!(server.join().unwrap().is_ok());
            result
        })
    }
    /// Polls until the server listens (it may not yet right after start).
    fn first_poll(&self, mirror: &mut Mirror) -> Outcome {
        let started = Instant::now();
        loop {
            match poll_once(&self.label, mirror, POLL, 0) {
                PollResult::Applied(outcome) => return outcome,
                PollResult::Failed(TransportError::Unavailable) if started.elapsed() < Duration::from_secs(10) =>
                    sleep(Duration::from_millis(20)),
                PollResult::Failed(kind) => panic!("first poll failed: {kind:?}"),
            }
        }
    }
}

fn failed(result: PollResult) -> TransportError {
    match result { PollResult::Failed(kind) => kind, PollResult::Applied(_) => panic!("poll unexpectedly applied") }
}

#[test]
fn repeated_polls_deliver_events_in_order_and_advance_the_cursor() {
    let f = Fixture::new(Duration::from_millis(200));
    let (mut mirror, mut local) = (Mirror::new(), Vec::new());
    f.run(|f, _| {
        for ts in 1..=3 { f.events.push(event(ts)); }
        local.extend(f.first_poll(&mut mirror).events);
        f.events.push(event(4));
        f.events.push(event(5));
        match poll_once(&f.label, &mut mirror, POLL, 7) {
            PollResult::Applied(outcome) => local.extend(outcome.events),
            PollResult::Failed(kind) => panic!("poll failed: {kind:?}"),
        }
        let PollResult::Applied(idle) = poll_once(&f.label, &mut mirror, POLL, 9) else { panic!("idle poll failed") };
        assert!(idle.events.is_empty());
    });
    assert_eq!(local.iter().map(|e| e.event.ts).collect::<Vec<_>>(), [1, 2, 3, 4, 5]);
    assert_eq!(mirror.cursor().unwrap().sequence, 5);
    assert_eq!(mirror.status(), Status::Live { at_ms: 9 });
    assert_eq!(mirror.counters().events_applied, 5);
    assert_eq!(mirror.consecutive_failures(), 0);
}

#[test]
fn no_server_is_unavailable_and_backoff_grows() {
    let (name, mut mirror) = (label(), Mirror::new());
    let started = Instant::now();
    assert_eq!(failed(poll_once(&name, &mut mirror, POLL, 1)), TransportError::Unavailable);
    assert_eq!(mirror.retry_delay_ms(), 500);
    assert_eq!(failed(poll_once(&name, &mut mirror, POLL, 2)), TransportError::Unavailable);
    assert_eq!(mirror.retry_delay_ms(), 1000);
    assert_eq!(mirror.status(), Status::ObserverUnavailable);
    assert!(started.elapsed() < Duration::from_secs(1), "a missing pipe must fail fast, not wait the timeout");
}

#[test]
fn an_invalid_label_is_rejected_without_touching_the_mirror_cursor() {
    let mut mirror = Mirror::new();
    assert_eq!(failed(poll_once("a/b", &mut mirror, POLL, 1)), TransportError::Rejected);
    assert_eq!(mirror.status(), Status::Rejected);
    assert!(mirror.cursor().is_none());
}

#[test]
fn a_busy_server_is_reported_within_the_timeout_and_survives() {
    let f = Fixture::new(Duration::from_secs(3)); // long enough that the holder is not dropped by the server
    let mut mirror = Mirror::new();
    f.run(|f, _| {
        f.first_poll(&mut mirror);
        let holder = Session::connect(IpcStream::connect(&f.label, POLL).unwrap(), |s| s.verify_peer_user()).unwrap();
        let started = Instant::now();
        let kind = failed(poll_once(&f.label, &mut mirror, Duration::from_millis(300), 5));
        let waited = started.elapsed();
        println!("busy poll returned {kind:?} after {waited:?}");
        // A pipe has one instance, so a held pipe is refused at connect (`Busy`). A socket queues the client, whose
        // handshake then times out waiting for the server's hello answer: that reads as `Rejected` (see `unix_socket`).
        let (expected_kind, expected_status) = if cfg!(windows) { (TransportError::Busy, Status::ObserverBusy) } else { (TransportError::Rejected, Status::Rejected) };
        assert_eq!(kind, expected_kind);
        assert!(waited >= Duration::from_millis(250) && waited < Duration::from_secs(2), "{waited:?}");
        assert_eq!(mirror.status(), expected_status);
        drop(holder);
        f.events.push(event(1));
        let PollResult::Applied(outcome) = poll_once(&f.label, &mut mirror, POLL, 6) else { panic!("server harmed by busy poll") };
        assert_eq!(outcome.events.len(), 1);
        assert_eq!(mirror.status(), Status::Live { at_ms: 6 });
    });
}

#[test]
fn a_stopped_server_is_unavailable_on_the_next_poll() {
    let f = Fixture::new(Duration::from_millis(200));
    let mut mirror = Mirror::new();
    f.run(|f, server| {
        f.first_poll(&mut mirror);
        f.stop.store(true, Ordering::SeqCst);
        let started = Instant::now();
        while !server.is_finished() {
            assert!(started.elapsed() < Duration::from_secs(10), "server never stopped");
            sleep(Duration::from_millis(10));
        }
        let started = Instant::now();
        assert_eq!(failed(poll_once(&f.label, &mut mirror, POLL, 8)), TransportError::Unavailable);
        println!("unavailable poll returned after {:?}", started.elapsed());
        assert_eq!(mirror.status(), Status::ObserverUnavailable);
    });
}

#[test]
fn a_server_that_vanishes_mid_exchange_is_broken() {
    let name = label();
    let mut endpoint = LocalIpcEndpoint::create(&name).unwrap();
    let mut mirror = Mirror::new();
    let kind = scope(|s| {
        let server = s.spawn(|| {
            let stream = endpoint.accept(POLL).unwrap();
            let mut session = Session::accept(stream, |s: &IpcStream| s.verify_peer_user()).unwrap();
            let _request: Request = session.read().unwrap();
            // Dropped without a response.
        });
        let kind = failed(poll_once(&name, &mut mirror, POLL, 3));
        server.join().unwrap();
        kind
    });
    assert_eq!(kind, TransportError::Broken);
    assert_eq!(mirror.status(), Status::Disconnected);
    assert!(mirror.cursor().is_none());
}

#[cfg(unix)]
#[test]
fn a_same_user_file_squatting_on_the_socket_path_is_rejected_and_nothing_is_applied() {
    let name = label();
    let path = crate::observer::unix_socket::prepared_path(&name);
    std::fs::write(&path, b"squatter").unwrap();
    let mut mirror = Mirror::new();
    assert_eq!(failed(poll_once(&name, &mut mirror, POLL, 1)), TransportError::Rejected);
    assert_eq!(mirror.status(), Status::Rejected);
    assert_eq!(mirror.counters().events_applied, 0);
    assert!(mirror.cursor().is_none());
    assert_eq!(std::fs::read(&path).unwrap(), b"squatter");
    std::fs::remove_file(&path).unwrap();
}

#[cfg(windows)]
#[test]
fn a_same_user_squatter_with_a_default_descriptor_is_rejected_and_nothing_is_applied() {
    let name = label();
    let wide: Vec<u16> = format!("\\\\.\\pipe\\aether-observer-{name}\0").encode_utf16().collect();
    // DUPLEX | FIRST_PIPE_INSTANCE | OVERLAPPED; BYTE | READMODE_BYTE | WAIT | REJECT_REMOTE_CLIENTS.
    let raw = unsafe { CreateNamedPipeW(wide.as_ptr(), 3 | 0x0008_0000 | 0x4000_0000, 8, 255, 4096, 4096, 0, std::ptr::null_mut()) };
    assert_ne!(raw as isize, -1);
    let _squatter = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut mirror = Mirror::new();
    assert_eq!(failed(poll_once(&name, &mut mirror, POLL, 1)), TransportError::Rejected);
    assert_eq!(mirror.status(), Status::Rejected);
    assert_eq!(mirror.counters().events_applied, 0);
    assert!(mirror.cursor().is_none());
}

#[test]
fn every_poll_releases_the_connection_for_another_client() {
    let f = Fixture::new(Duration::from_millis(200));
    let mut mirror = Mirror::new();
    f.run(|f, _| {
        f.first_poll(&mut mirror);
        for round in 0..5 {
            assert!(matches!(poll_once(&f.label, &mut mirror, POLL, round), PollResult::Applied(_)));
            let started = Instant::now();
            let other = Session::connect(IpcStream::connect(&f.label, POLL).unwrap(), |s| s.verify_peer_user());
            assert!(other.is_ok(), "round {round}: connection still held");
            assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
        }
    });
}

// The tests below up to the end of the file were designed by the independent verifier (U14a-2 round 2).
fn raw_read(s: &mut IpcStream) -> Vec<u8> {
    let mut h = [0u8; 4]; s.read_exact(&mut h).unwrap();
    let mut b = vec![0u8; u32::from_le_bytes(h) as usize]; s.read_exact(&mut b).unwrap(); b
}
fn raw_write(s: &mut IpcStream, body: &[u8]) {
    s.write_all(&(body.len() as u32).to_le_bytes()).unwrap(); s.write_all(body).unwrap();
}
const HELLO: &[u8] = br#"{"protocol":"aether-observer","version":1}"#;

/// Same-user hostile server: valid hello, request read, then `after` runs on the stream.
fn hostile(after: impl FnOnce(&mut IpcStream) + Send, timeout: Duration) -> (PollResult, Duration, Mirror) {
    let name = label();
    let mut endpoint = LocalIpcEndpoint::create(&name).unwrap();
    scope(|s| {
        let server = s.spawn(|| {
            let mut st = endpoint.accept(POLL).unwrap();
            let _ = raw_read(&mut st); raw_write(&mut st, HELLO); let _ = raw_read(&mut st);
            after(&mut st);
        });
        let mut mirror = Mirror::new();
        let started = Instant::now();
        let result = poll_once(&name, &mut mirror, timeout, 1);
        let elapsed = started.elapsed();
        server.join().unwrap();
        (result, elapsed, mirror)
    })
}

fn drip(st: &mut IpcStream) {
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_secs(4) { if st.write_all(b"x").is_err() { break; } sleep(Duration::from_millis(150)); }
}

/// S4/F1: a peer that drips bytes must not extend a poll beyond a few timeouts.
#[test]
fn a_dripping_peer_cannot_hold_a_poll_beyond_a_few_timeouts() {
    let t = Duration::from_millis(300);
    let (result, elapsed, _) = hostile(|st| {
        st.write_all(&1_000_000u32.to_le_bytes()).unwrap();
        drip(st);
    }, t);
    assert!(matches!(result, PollResult::Failed(_)));
    println!("drip in response held the poll {elapsed:?}");
    assert!(elapsed < t * 4, "poll held {elapsed:?} by a drip-feeding peer");
}

/// F1 variant: the same bound inside the hello (collapsed to Rejected by the session).
#[test]
fn a_peer_dripping_inside_the_hello_cannot_hold_a_poll_either() {
    let t = Duration::from_millis(300);
    let name = label();
    let mut endpoint = LocalIpcEndpoint::create(&name).unwrap();
    let (kind, elapsed) = scope(|s| {
        let server = s.spawn(|| {
            let mut st = endpoint.accept(POLL).unwrap();
            let _ = raw_read(&mut st);
            st.write_all(&1_000_000u32.to_le_bytes()).unwrap();
            drip(&mut st);
        });
        let started = Instant::now();
        let kind = failed(poll_once(&name, &mut Mirror::new(), t, 1));
        let elapsed = started.elapsed();
        server.join().unwrap();
        (kind, elapsed)
    });
    println!("drip in hello held the poll {elapsed:?}");
    assert_eq!(kind, TransportError::Rejected);
    assert!(elapsed < t * 4, "poll held {elapsed:?} by a drip-feeding peer");
}

/// S4: oversized, zero-sized and undecodable frames are Broken and leave the mirror untouched.
#[test]
fn hostile_frames_after_a_valid_hello_are_broken_and_change_no_mirror_data() {
    for bytes in [0u32.to_le_bytes().to_vec(), 1_048_577u32.to_le_bytes().to_vec(), u32::MAX.to_le_bytes().to_vec(),
                  { let mut v = 8u32.to_le_bytes().to_vec(); v.extend_from_slice(b"not json"); v }] {
        let (result, elapsed, mirror) = hostile(move |st| { st.write_all(&bytes).unwrap(); sleep(Duration::from_millis(50)); }, POLL);
        assert_eq!(failed(result), TransportError::Broken);
        assert!(elapsed < Duration::from_secs(1), "{elapsed:?}");
        assert!(mirror.cursor().is_none() && mirror.counters().events_applied == 0);
        assert_eq!(mirror.status(), Status::Disconnected);
    }
}

/// S1/S4: polling never stops the observer.
#[test]
fn polling_never_stops_the_server() {
    let f = Fixture::new(Duration::from_millis(200));
    let mut mirror = Mirror::new();
    f.run(|f, server| {
        f.first_poll(&mut mirror);
        for round in 0..10 { assert!(matches!(poll_once(&f.label, &mut mirror, POLL, round), PollResult::Applied(_))); }
        assert!(!f.stop.load(Ordering::SeqCst) && !server.is_finished());
    });
}

/// S4: pin the documented hello collapse — a peer gone before hello reads Rejected; gone after, Broken.
#[test]
fn a_peer_that_vanishes_during_the_hello_reads_rejected_and_after_it_broken() {
    let name = label();
    let mut endpoint = LocalIpcEndpoint::create(&name).unwrap();
    let kind = scope(|s| {
        let server = s.spawn(|| { drop(endpoint.accept(POLL).unwrap()); });
        let kind = failed(poll_once(&name, &mut Mirror::new(), POLL, 1));
        server.join().unwrap();
        kind
    });
    assert_eq!(kind, TransportError::Rejected);
    let (result, _, _) = hostile(|_| {}, POLL);
    assert_eq!(failed(result), TransportError::Broken);
}

/// A3: the public queries are read-only; none maps to `Stop`.
#[test]
fn the_public_queries_are_read_only_requests() {
    for query in [Query::Status, Query::Usage] {
        assert!(!matches!(query.request(), Request::Stop {} | Request::EventsAfter { .. }));
    }
}

/// A3: `query` reaches a real server and leaves it running.
#[test]
fn a_query_answers_status_and_usage_and_never_stops_the_server() {
    let f = Fixture::new(Duration::from_millis(200));
    let mut mirror = Mirror::new();
    f.run(|f, server| {
        f.first_poll(&mut mirror);
        assert!(matches!(query(&f.label, Query::Status, POLL), Ok(Response::Status { .. })));
        assert!(matches!(query(&f.label, Query::Usage, POLL), Ok(Response::Usage { .. })));
        assert!(!f.stop.load(Ordering::SeqCst) && !server.is_finished());
    });
}

/// Same for the mirror's exchange: a server that is "not us" is `Rejected` and receives no byte.
#[cfg(unix)]
#[test]
fn a_server_the_check_refuses_is_rejected_by_a_query_before_any_byte_is_sent() {
    use crate::observer::unix_socket::{another_uid, pretend_to_be};
    let name = label();
    let mut endpoint = LocalIpcEndpoint::create(&name).unwrap();
    let (result, read) = scope(|s| {
        let server = s.spawn(|| {
            let mut stream = endpoint.accept(POLL).unwrap();
            let mut buffer = [0u8; 64];
            stream.read(&mut buffer).unwrap_or(0)
        });
        let result = {
            let _me = pretend_to_be(another_uid);
            query(&name, Query::Status, POLL)
        };
        (result, server.join().unwrap())
    });
    assert_eq!(result.err(), Some(TransportError::Rejected));
    assert_eq!(read, 0, "the client wrote to a peer it refused");
}
