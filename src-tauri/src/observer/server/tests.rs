use super::*;
use std::time::Instant;
use crate::model::{Agent, AgentEvent, Kind};
use crate::observer::api::Response;
use crate::observer::windows_pipe::PipeStream;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::{scope, sleep, ScopedJoinHandle};

const DEADLINE: Duration = Duration::from_millis(200);
const CLIENT: Duration = Duration::from_secs(5);

fn label() -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    format!("server-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

fn event(ts: u64) -> AgentEvent { AgentEvent::new(Agent::Claude, "s", ts, Kind::ToolStart) }

struct Fixture { events: EventStore, usage: UsageStore, capture: AtomicBool, stop: AtomicBool, label: String }
impl Fixture {
    fn new() -> Self {
        Self { events: EventStore::new(16), usage: UsageStore::new(), capture: AtomicBool::new(true),
            stop: AtomicBool::new(false), label: label() }
    }
    fn serve(&self) -> io::Result<()> {
        serve(&self.label, DEADLINE, &self.events, &self.usage,
            || HostStatus { capture_enabled: self.capture.load(Ordering::SeqCst) }, &self.stop)
    }
    /// Runs the server in a scoped thread; always stops and joins it before returning.
    fn run<R>(&self, body: impl FnOnce(&Self, &ScopedJoinHandle<'_, io::Result<()>>) -> R) -> R {
        scope(|s| {
            let server = s.spawn(|| self.serve());
            let result = body(self, &server);
            self.stop.store(true, Ordering::SeqCst);
            assert!(server.join().unwrap().is_ok());
            result
        })
    }
    fn session(&self) -> Session<PipeStream> {
        let started = Instant::now();
        loop {
            // The name is briefly absent while the loop recreates the endpoint.
            if let Ok(stream) = PipeStream::connect(&self.label, CLIENT) {
                return Session::connect(stream, |s| s.verify_peer_user()).unwrap();
            }
            assert!(started.elapsed() < Duration::from_secs(10), "server never listened");
            sleep(Duration::from_millis(20));
        }
    }
    fn ask(&self, request: Request) -> Response {
        let mut session = self.session();
        session.write(&request).unwrap();
        session.read().unwrap()
    }
}

#[test]
fn status_reports_epoch_and_the_host_capture_flag() {
    let f = Fixture::new();
    f.events.push(event(1));
    f.run(|f, _| {
        let epoch = f.events.read_page(None, 1).unwrap().highwater.epoch;
        for flag in [true, false, true] {
            f.capture.store(flag, Ordering::SeqCst);
            assert_eq!(f.ask(Request::Status {}),
                Response::Status { epoch: epoch.clone(), highwater: 1, capture_enabled: flag });
        }
    });
}

#[test]
fn events_pushed_after_start_are_served_across_requests_on_one_connection() {
    let f = Fixture::new();
    f.run(|f, _| {
        let mut session = f.session();
        session.write(&Request::EventsAfter { cursor: None, limit: 10 }).unwrap();
        let Response::Events { page, .. } = session.read().unwrap() else { panic!("not events") };
        assert!(page.events.is_empty());
        f.events.push(event(2));
        session.write(&Request::EventsAfter { cursor: None, limit: 10 }).unwrap();
        let Response::Events { page, omitted: 0 } = session.read().unwrap() else { panic!("not events") };
        assert_eq!(page.events.len(), 1);
    });
}

#[test]
fn client_disconnect_does_not_stop_the_server() {
    let f = Fixture::new();
    f.run(|f, server| {
        drop(f.session());
        assert!(matches!(f.ask(Request::Usage {}), Response::Usage { .. }));
        assert!(!f.stop.load(Ordering::SeqCst) && !server.is_finished());
    });
}

#[test]
fn early_connect_then_disconnect_does_not_stop_the_server() {
    let f = Fixture::new();
    f.run(|f, server| {
        for _ in 0..2 {
            let started = Instant::now();
            while let Err(_) = PipeStream::connect(&f.label, CLIENT).map(drop) {
                assert!(started.elapsed() < Duration::from_secs(10));
                sleep(Duration::from_millis(20));
            }
        }
        assert!(matches!(f.ask(Request::Status {}), Response::Status { .. }));
        assert!(!server.is_finished());
    });
}

#[test]
fn idle_client_is_dropped_after_the_deadline_and_a_waiting_client_is_served() {
    let f = Fixture::new();
    f.run(|f, _| {
        let _idle = f.session(); // stays connected and silent
        let started = Instant::now();
        assert!(matches!(f.ask(Request::Status {}), Response::Status { .. }));
        let waited = started.elapsed();
        assert!(waited >= DEADLINE / 2, "served while the idle client held the server: {waited:?}");
        assert!(waited < Duration::from_secs(4), "idle client held the server too long: {waited:?}");
    });
}

#[test]
fn authenticated_stop_is_acknowledged_and_ends_the_loop() {
    let f = Fixture::new();
    scope(|s| {
        let server = s.spawn(|| f.serve());
        assert_eq!(f.ask(Request::Stop {}), Response::Stopping {});
        let started = Instant::now();
        while !server.is_finished() {
            assert!(started.elapsed() < Duration::from_secs(5), "server did not exit");
            sleep(Duration::from_millis(10));
        }
        assert!(server.join().unwrap().is_ok());
        assert!(f.stop.load(Ordering::SeqCst));
    });
}

#[test]
fn a_second_server_on_the_same_label_fails_without_disturbing_the_first() {
    let f = Fixture::new();
    f.run(|f, server| {
        // A handshaken client keeps the first server's instance alive, so the name is certainly owned.
        let held = f.session();
        let other = AtomicBool::new(false);
        let started = Instant::now();
        let result = serve(&f.label, DEADLINE, &f.events, &f.usage, || HostStatus { capture_enabled: true }, &other);
        assert!(result.is_err(), "a second server ran on a label that was already owned");
        assert!(started.elapsed() < DEADLINE, "conflict was not reported quickly");
        assert!(!server.is_finished());
        drop(held);
        assert!(matches!(f.ask(Request::Status {}), Response::Status { .. }));
    });
}

// The tests below were designed by the independent verifier of U11.

use std::io::{Read, Write};

fn frame(body: &[u8]) -> Vec<u8> {
    let mut out = (body.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(body);
    out
}

const HELLO: &[u8] = br#"{"protocol":"aether-observer","version":1}"#;

/// Raw stream after a valid hello exchange, for sending hand-built frames.
fn raw_hello(f: &Fixture) -> PipeStream {
    let started = Instant::now();
    let mut stream = loop {
        if let Ok(s) = PipeStream::connect(&f.label, CLIENT) { break s; }
        assert!(started.elapsed() < Duration::from_secs(10), "server never listened");
        sleep(Duration::from_millis(20));
    };
    stream.verify_peer_user().unwrap();
    stream.write_all(&frame(HELLO)).unwrap();
    let mut ack = vec![0; 4 + HELLO.len()];
    stream.read_exact(&mut ack).unwrap();
    stream
}

#[test]
fn unauthenticated_and_malformed_input_never_stops_the_server() {
    let f = Fixture::new();
    f.run(|f, server| {
        // Stop before any hello: no reply, no stop.
        let started = Instant::now();
        let mut early = loop {
            if let Ok(s) = PipeStream::connect(&f.label, CLIENT) { break s; }
            assert!(started.elapsed() < Duration::from_secs(10));
            sleep(Duration::from_millis(20));
        };
        early.write_all(&frame(br#"{"type":"stop"}"#)).unwrap();
        let mut byte = [0; 1];
        assert!(early.read(&mut byte).map(|n| n == 0).unwrap_or(true), "reply to an unauthenticated stop");
        drop(early);
        assert!(!f.stop.load(Ordering::SeqCst));
        let zero = 0u32.to_le_bytes().to_vec();
        let huge = u32::MAX.to_le_bytes().to_vec();
        for bad in [frame(b"not json"), frame(br#"{"type":"stop","x":1}"#), frame(br#"{"type":"halt"}"#), zero, huge] {
            let mut stream = raw_hello(f);
            stream.write_all(&bad).unwrap();
            assert!(!f.stop.load(Ordering::SeqCst));
            drop(stream);
            assert!(matches!(f.ask(Request::Status {}), Response::Status { .. }));
            assert!(!server.is_finished() && !f.stop.load(Ordering::SeqCst));
        }
    });
}

#[test]
fn stop_survives_an_unread_ack_and_plain_abandon_does_not_stop() {
    let f = Fixture::new();
    f.run(|f, server| {
        let mut abandoned = f.session();
        abandoned.write(&Request::Status {}).unwrap();
        drop(abandoned);
        assert!(matches!(f.ask(Request::Status {}), Response::Status { .. }));
        assert!(!f.stop.load(Ordering::SeqCst) && !server.is_finished());
        let mut session = f.session();
        session.write(&Request::Stop {}).unwrap();
        drop(session); // acknowledgement never read
        let started = Instant::now();
        while !f.stop.load(Ordering::SeqCst) {
            assert!(started.elapsed() < Duration::from_secs(5), "authenticated stop was lost");
            sleep(Duration::from_millis(10));
        }
    });
}

#[test]
fn capture_flag_is_read_per_request_on_one_connection() {
    let f = Fixture::new();
    f.run(|f, _| {
        let mut session = f.session();
        for flag in [true, false, false, true, false] {
            f.capture.store(flag, Ordering::SeqCst);
            session.write(&Request::Status {}).unwrap();
            let Response::Status { capture_enabled, .. } = session.read().unwrap() else { panic!("not status") };
            assert_eq!(capture_enabled, flag);
        }
    });
}

#[test]
fn caller_stop_is_not_deferred_by_an_active_connection() {
    let f = Fixture::new();
    scope(|s| {
        let server = s.spawn(|| f.serve());
        let client = s.spawn(|| {
            let mut session = f.session();
            let begun = Instant::now();
            while begun.elapsed() < Duration::from_secs(4) && session.write(&Request::Status {}).is_ok() && session.read::<Response>().is_ok() {
                sleep(Duration::from_millis(50));
            }
        });
        sleep(Duration::from_millis(300));
        f.stop.store(true, Ordering::SeqCst);
        let started = Instant::now();
        while !server.is_finished() {
            assert!(started.elapsed() < Duration::from_secs(2), "active client deferred the caller's stop");
            sleep(Duration::from_millis(10));
        }
        assert!(server.join().unwrap().is_ok());
        client.join().unwrap();
    });
}
