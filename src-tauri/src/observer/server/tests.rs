use super::*;
#[cfg(windows)]
use super::super::windows_pipe::CreateNamedPipeW;
#[cfg(windows)]
use std::os::windows::io::FromRawHandle;
use std::time::Instant;
use crate::model::{Agent, AgentEvent, Kind};
use crate::observer::api::{HostStatus, Response};
use crate::observer::ipc::IpcStream;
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
        struct StopOnDrop<'a>(&'a AtomicBool); // a panicking body must not leave the server running
        impl Drop for StopOnDrop<'_> { fn drop(&mut self) { self.0.store(true, Ordering::SeqCst); } }
        scope(|s| {
            let server = s.spawn(|| self.serve());
            let _stop = StopOnDrop(&self.stop);
            let result = body(self, &server);
            self.stop.store(true, Ordering::SeqCst);
            assert!(server.join().unwrap().is_ok());
            result
        })
    }
    fn session(&self) -> Session<IpcStream> {
        let started = Instant::now();
        loop {
            // The server may not be listening yet right after it starts.
            if let Ok(stream) = IpcStream::connect(&self.label, CLIENT) {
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
                Response::Status { epoch: epoch.clone(), highwater: 1, capture_enabled: flag, write_failures: None,
                    build: Some(crate::observer::build_id::BUILD_ID.to_owned()), feed: None });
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
            while let Err(_) = IpcStream::connect(&f.label, CLIENT).map(drop) {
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
fn raw_hello(f: &Fixture) -> IpcStream {
    let started = Instant::now();
    let mut stream = loop {
        if let Ok(s) = IpcStream::connect(&f.label, CLIENT) { break s; }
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
            if let Ok(s) = IpcStream::connect(&f.label, CLIENT) { break s; }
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

// U11b: the single instance (and the name) lives as long as `serve`.

#[test]
fn waiting_client_is_served_after_the_current_client_leaves() {
    let f = Fixture::new();
    f.run(|f, _| {
        let current = f.session(); // handshaken and silent: the instance is busy
        scope(|s| {
            let waiting = s.spawn(|| {
                // One attempt only: a busy pipe must be waited on, never reported missing.
                let stream = IpcStream::connect(&f.label, Duration::from_secs(3)).unwrap();
                let mut session = Session::connect(stream, |s| s.verify_peer_user()).unwrap();
                session.write(&Request::Status {}).unwrap();
                session.read::<Response>().unwrap()
            });
            sleep(Duration::from_millis(50));
            drop(current);
            assert!(matches!(waiting.join().unwrap(), Response::Status { .. }));
        });
    });
}

#[cfg(windows)]
#[test]
fn name_stays_owned_between_connections() {
    let f = Fixture::new();
    let wide: Vec<u16> = format!("\\\\.\\pipe\\aether-observer-{}\0", f.label).encode_utf16().collect();
    f.run(|f, server| {
        assert!(matches!(f.ask(Request::Status {}), Response::Status { .. })); // the server owns the name now
        let finished = AtomicBool::new(false);
        let squatted = scope(|s| {
            // Same-user default-descriptor squatter; cross-user is not covered.
            let squatter = s.spawn(|| {
                let started = Instant::now();
                let mut won = false;
                while !finished.load(Ordering::SeqCst) && started.elapsed() < Duration::from_secs(10) {
                    // DUPLEX | FIRST_PIPE_INSTANCE | OVERLAPPED; BYTE | READMODE_BYTE | WAIT | REJECT_REMOTE.
                    let raw = unsafe { CreateNamedPipeW(wide.as_ptr(), 3 | 0x0008_0000 | 0x4000_0000, 8,
                        255, 4096, 4096, 0, std::ptr::null_mut()) };
                    if raw as isize != -1 { drop(unsafe { std::os::windows::io::OwnedHandle::from_raw_handle(raw) }); won = true; break; }
                    sleep(Duration::from_millis(1));
                }
                won
            });
            for _ in 0..6 {
                assert!(matches!(f.ask(Request::Status {}), Response::Status { .. }));
                drop(f.session()); // connect and leave without a request
                sleep(Duration::from_millis(30));
            }
            sleep(DEADLINE * 2); // include accept-timeout turnovers
            finished.store(true, Ordering::SeqCst);
            squatter.join().unwrap()
        });
        assert!(!squatted, "a squatter created the name between connections");
        assert!(!server.is_finished());
    });
}

// The tests below were designed by the independent verifier of U11b.

#[test]
fn connect_disconnect_flood_does_not_stop_the_server() {
    let f = Fixture::new();
    f.run(|f, server| {
        let started = Instant::now();
        let mut cycles = 0;
        while started.elapsed() < Duration::from_secs(2) && cycles < 200 {
            if IpcStream::connect(&f.label, Duration::from_millis(500)).map(drop).is_ok() { cycles += 1; }
            assert!(!server.is_finished(), "the flood stopped the server");
        }
        assert!(cycles > 0, "no flood connection ever succeeded");
        assert!(matches!(f.ask(Request::Status {}), Response::Status { .. }));
        assert!(!f.stop.load(Ordering::SeqCst));
    });
}

#[test]
fn several_waiting_clients_are_all_served() {
    let f = Fixture::new();
    f.run(|f, _| {
        let current = f.session();
        scope(|s| {
            let waiting: Vec<_> = (0..3).map(|_| s.spawn(|| {
                let stream = IpcStream::connect(&f.label, Duration::from_secs(8)).unwrap();
                let mut session = Session::connect(stream, |s| s.verify_peer_user()).unwrap();
                session.write(&Request::Status {}).unwrap();
                session.read::<Response>().unwrap()
            })).collect();
            sleep(Duration::from_millis(100));
            drop(current);
            for client in waiting { assert!(matches!(client.join().unwrap(), Response::Status { .. })); }
        });
    });
}

/// The socket's counterpart of `name_stays_owned_between_connections`: the same file stays bound to the same server
/// between connections, so no second endpoint can take the label over while one is served.
#[cfg(unix)]
#[test]
fn name_stays_owned_between_connections_on_unix() {
    use std::os::unix::fs::MetadataExt;
    let f = Fixture::new();
    f.run(|f, server| {
        assert!(matches!(f.ask(Request::Status {}), Response::Status { .. })); // the server owns the label now
        let path = crate::observer::unix_socket::prepared_path(&f.label);
        let inode = std::fs::symlink_metadata(&path).unwrap().ino();
        for _ in 0..6 {
            assert!(matches!(f.ask(Request::Status {}), Response::Status { .. }));
            drop(f.session()); // connect and leave without a request
            sleep(Duration::from_millis(30));
            let taken = crate::observer::ipc::bind(&f.label, None);
            assert_eq!(taken.err().map(|e| e.kind()), Some(io::ErrorKind::AddrInUse), "a second endpoint took the label between connections");
            assert_eq!(std::fs::symlink_metadata(&path).unwrap().ino(), inode, "the live socket was replaced");
        }
        sleep(DEADLINE * 2); // include accept-timeout turnovers
        assert_eq!(std::fs::symlink_metadata(&path).unwrap().ino(), inode);
        assert!(!server.is_finished());
    });
}

#[cfg(unix)]
#[test]
fn the_socket_file_is_gone_after_the_server_returns_and_is_never_left_for_a_stop() {
    let f = Fixture::new();
    f.run(|f, _| {
        assert!(matches!(f.ask(Request::Status {}), Response::Status { .. }));
        assert!(crate::observer::unix_socket::prepared_path(&f.label).exists());
    });
    assert!(!crate::observer::unix_socket::prepared_path(&f.label).exists(), "no socket file after a clean stop");
}

#[cfg(unix)]
#[test]
fn a_second_server_never_unlinks_a_live_socket_even_with_the_lock_and_a_dead_ones_is_replaced() {
    use crate::observer::data_root::DataRoot;
    use crate::observer::ownership::Ownership;
    let f = Fixture::new();
    let base = std::env::temp_dir().join(format!("aether-serve-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&base).unwrap();
    let root = DataRoot::new(base.clone()).unwrap();
    let guard = Ownership::try_acquire(&root).unwrap().unwrap();
    f.run(|f, server| {
        assert!(matches!(f.ask(Request::Status {}), Response::Status { .. }));
        let other = AtomicBool::new(false);
        let result = serve_as(&f.label, Some(&guard), DEADLINE, &f.events, &f.usage, || HostStatus { capture_enabled: true }, &other);
        assert!(result.is_err(), "a second owner-backed server ran over a live socket");
        assert!(!server.is_finished());
        assert!(matches!(f.ask(Request::Status {}), Response::Status { .. }), "the live server was disturbed");
    });
    // A killed observer leaves its file behind; the lock holder serves over it.
    let stale = crate::observer::unix_socket::prepared_path(&f.label);
    drop(std::os::unix::net::UnixListener::bind(&stale).unwrap());
    let f2 = Fixture { label: f.label.clone(), ..Fixture::new() };
    scope(|s| {
        let server = s.spawn(|| serve_as(&f2.label, Some(&guard), DEADLINE, &f2.events, &f2.usage, || HostStatus { capture_enabled: true }, &f2.stop));
        assert!(matches!(f2.ask(Request::Status {}), Response::Status { .. }));
        f2.stop.store(true, Ordering::SeqCst);
        assert!(server.join().unwrap().is_ok());
    });
    let _ = std::fs::remove_dir_all(&base);
}

/// The server's peer check really runs: a connection whose peer is "not us" is closed before any protocol byte, and the
/// same server (no restart) then serves a normal stop. Mutation: with the check skipped the client reads the hello ack.
#[cfg(unix)]
#[test]
fn a_peer_the_check_refuses_gets_no_protocol_byte_and_never_stops_the_server() {
    use crate::observer::unix_socket::{another_uid, pretend_to_be};
    let f = Fixture::new();
    let refuse = std::sync::Arc::new(AtomicBool::new(true));
    let own = unsafe { libc::geteuid() };
    scope(|s| {
        let gate = refuse.clone();
        let f = &f;
        let server = s.spawn(move || {
            let _me = pretend_to_be(move || if gate.load(Ordering::SeqCst) { another_uid() } else { own });
            f.serve()
        });
        struct StopOnDrop<'a>(&'a AtomicBool); // a failing assertion must not leave the server running (the scope would wait for it)
        impl Drop for StopOnDrop<'_> { fn drop(&mut self) { self.0.store(true, Ordering::SeqCst); } }
        let _stop = StopOnDrop(&f.stop);
        let started = Instant::now();
        let mut raw = loop {
            if let Ok(stream) = IpcStream::connect(&f.label, CLIENT) { break stream; }
            assert!(started.elapsed() < Duration::from_secs(10), "server never listened");
            sleep(Duration::from_millis(20));
        };
        // The refusal may close the connection before or after these bytes arrive; either way nothing comes back.
        let _ = raw.write_all(&frame(HELLO));
        let mut reply = [0u8; 64];
        let got = raw.read(&mut reply);
        assert!(matches!(got, Ok(0) | Err(_)), "a refused peer was answered: {got:?}");
        drop(raw);
        assert!(!server.is_finished() && !f.stop.load(Ordering::SeqCst), "a refused peer must not stop the server");
        refuse.store(false, Ordering::SeqCst);
        assert_eq!(f.ask(Request::Stop {}), Response::Stopping {});
        assert!(server.join().unwrap().is_ok());
    });
}
