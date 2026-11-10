//! Probes designed by the independent verifier (T6c5d): wire form, peer-check-first, total deadline and audit
//! sequencing of `stop` / `run`, adopted as regression tests.
use super::*;
use crate::observer::windows_pipe::LocalPipeEndpoint;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::{scope, sleep};

const WAIT: Duration = Duration::from_secs(2);
const HELLO: &str = r#"{"protocol":"aether-observer","version":1}"#;

fn label() -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    format!("ctlprobe-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}
fn frame(json: &str) -> Vec<u8> {
    let mut out = (json.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(json.as_bytes());
    out
}
fn read_frame_raw(stream: &mut PipeStream) -> Vec<u8> {
    let mut header = [0u8; 4];
    stream.read_exact(&mut header).unwrap();
    let mut body = vec![0u8; u32::from_le_bytes(header) as usize];
    stream.read_exact(&mut body).unwrap();
    body
}
fn drain(stream: &mut PipeStream) -> Vec<u8> {
    let (mut all, mut buf) = (Vec::new(), [0u8; 256]);
    loop { match stream.read(&mut buf) { Ok(0) | Err(_) => return all, Ok(n) => all.extend_from_slice(&buf[..n]) } }
}
fn serve_hello(stream: &mut PipeStream) { let _ = read_frame_raw(stream); stream.write_all(&frame(HELLO)).unwrap(); }

#[test]
fn the_stop_request_wire_form_is_pinned() {
    let name = label();
    let mut endpoint = LocalPipeEndpoint::create(&name).unwrap();
    let request = scope(|s| {
        let server = s.spawn(|| {
            let mut stream = endpoint.accept(WAIT).unwrap();
            serve_hello(&mut stream);
            let request = read_frame_raw(&mut stream);
            stream.write_all(&frame(r#"{"type":"stopping"}"#)).unwrap();
            request
        });
        assert_eq!(stop(&name, WAIT), Ok(()));
        server.join().unwrap()
    });
    assert_eq!(String::from_utf8(request).unwrap(), r#"{"type":"stop"}"#);
}

#[test]
fn a_peer_that_fails_the_hello_never_receives_stop_bytes() {
    for bad in [r#"{"protocol":"other","version":1}"#, r#"{"protocol":"aether-observer","version":2}"#, "not json", r#"{"protocol":"aether-observer","version":1,"x":1}"#] {
        let name = label();
        let mut endpoint = LocalPipeEndpoint::create(&name).unwrap();
        let (result, after) = scope(|s| {
            let server = s.spawn(|| {
                let mut stream = endpoint.accept(WAIT).unwrap();
                let _ = read_frame_raw(&mut stream);
                stream.write_all(&frame(bad)).unwrap();
                drain(&mut stream)
            });
            (stop(&name, WAIT), server.join().unwrap())
        });
        assert_eq!(result, Err(StopError::Rejected), "{bad}");
        assert!(after.is_empty(), "bytes after a bad hello: {:?}", String::from_utf8_lossy(&after));
    }
}

#[test]
fn a_failing_peer_check_writes_no_bytes_at_all() {
    let name = label();
    let mut endpoint = LocalPipeEndpoint::create(&name).unwrap();
    let (result, received) = scope(|s| {
        let server = s.spawn(|| match endpoint.accept(WAIT) { Ok(mut stream) => drain(&mut stream), Err(_) => Vec::new() });
        let inner = PipeStream::connect(&name, WAIT).unwrap();
        let stream = Bounded { inner, deadline: Instant::now() + WAIT };
        let result = Session::connect(stream, |_s| Err(io::Error::new(ErrorKind::PermissionDenied, "wrong user"))).map(|_| ()).map_err(handshake_error);
        (result, server.join().unwrap())
    });
    assert_eq!(result, Err(StopError::Rejected));
    assert!(received.is_empty(), "{} bytes written to a peer that failed the check", received.len());
}

fn dripped(drip_hello: bool, t: Duration) -> (Result<(), StopError>, Duration) {
    let name = label();
    let mut endpoint = LocalPipeEndpoint::create(&name).unwrap();
    scope(|s| {
        let server = s.spawn(|| {
            let mut stream = endpoint.accept(WAIT).unwrap();
            let payload = if drip_hello { let _ = read_frame_raw(&mut stream); frame(HELLO) } else { serve_hello(&mut stream); let _ = read_frame_raw(&mut stream); frame(r#"{"type":"stopping"}"#) };
            for byte in payload { if stream.write_all(&[byte]).is_err() { return; } sleep(Duration::from_millis(100)); }
        });
        let started = Instant::now();
        let result = stop(&name, t);
        let took = started.elapsed();
        server.join().unwrap();
        (result, took)
    })
}

#[test]
fn a_dripping_peer_is_bounded_by_the_total_deadline() {
    let t = Duration::from_millis(500);
    let (hello, took) = dripped(true, t);
    assert_eq!(hello, Err(StopError::Rejected));
    assert!(took < t * 3 + Duration::from_millis(500), "{took:?}");
    let (answer, took) = dripped(false, t);
    assert_eq!(answer, Err(StopError::Broken));
    assert!(took < t * 3 + Duration::from_millis(500), "{took:?}");
}

#[test]
fn a_silent_peer_after_the_hello_is_bounded_and_audited_failed_broken() {
    let name = label();
    let mut endpoint = LocalPipeEndpoint::create(&name).unwrap();
    let memory = Memory::open_in_memory().unwrap();
    let t = Duration::from_millis(400);
    let (result, took) = scope(|s| {
        let server = s.spawn(|| { let mut stream = endpoint.accept(WAIT).unwrap(); serve_hello(&mut stream); let _ = read_frame_raw(&mut stream); sleep(Duration::from_secs(3)); });
        let started = Instant::now();
        let result = run(Mode::Client, Some(&name), Some(&memory), 9, t, stop);
        let took = started.elapsed();
        server.join().unwrap();
        (result, took)
    });
    assert_eq!(result, Err("broken"));
    assert!(took < t * 3 + Duration::from_millis(500), "{took:?}");
    let rows = memory.audit_list(10);
    assert_eq!((rows.len(), rows[0].execution_status.as_str()), (1, "failed:broken"));
}

#[test]
fn the_row_is_pending_until_the_stop_returns_then_ok() {
    let memory = Memory::open_in_memory().unwrap();
    let seen = std::cell::RefCell::new(Vec::new());
    let _ = run(Mode::Client, Some("x"), Some(&memory), 1, WAIT, |_, _| { *seen.borrow_mut() = memory.audit_list(10); Ok(()) });
    let during = seen.into_inner();
    assert_eq!((during.len(), during[0].execution_status.as_str()), (1, "pending"));
    assert_eq!(memory.audit_list(10)[0].execution_status, "ok");
}

#[test]
fn a_panic_inside_the_stop_leaves_exactly_one_pending_row() {
    let memory = Memory::open_in_memory().unwrap();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(Mode::Client, Some("x"), Some(&memory), 1, WAIT, |_, _| -> Result<(), StopError> { panic!("boom") })));
    assert!(outcome.is_err());
    let rows = memory.audit_list(10);
    assert_eq!((rows.len(), rows[0].execution_status.as_str()), (1, "pending"));
}

#[test]
fn a_missing_label_writes_nothing_and_attempts_nothing() {
    let memory = Memory::open_in_memory().unwrap();
    let called = std::cell::Cell::new(false);
    assert_eq!(run(Mode::Client, None, Some(&memory), 1, WAIT, |_, _| { called.set(true); Ok(()) }), Err("unavailable"));
    assert!(!called.get() && memory.audit_list(10).is_empty());
}

#[test]
fn an_unexpected_answer_end_to_end_is_failed_unexpected_never_ok() {
    let name = label();
    let mut endpoint = LocalPipeEndpoint::create(&name).unwrap();
    let memory = Memory::open_in_memory().unwrap();
    let result = scope(|s| {
        let server = s.spawn(|| { let mut stream = endpoint.accept(WAIT).unwrap(); serve_hello(&mut stream); let _ = read_frame_raw(&mut stream); stream.write_all(&frame(r#"{"type":"usage","usage":[]}"#)).unwrap(); });
        let result = run(Mode::Client, Some(&name), Some(&memory), 5, WAIT, stop);
        server.join().unwrap();
        result
    });
    assert_eq!(result, Err("unexpected"));
    let rows = memory.audit_list(10);
    assert_eq!((rows.len(), rows[0].execution_status.as_str()), (1, "failed:unexpected"));
}

#[test]
fn one_row_per_attempt_over_many_attempts() {
    let memory = Memory::open_in_memory().unwrap();
    for i in 0..5 { let _ = run(Mode::Client, Some("x"), Some(&memory), i, WAIT, |_, _| if i % 2 == 0 { Ok(()) } else { Err(StopError::Busy) }); }
    let rows = memory.audit_list(50);
    assert_eq!(rows.len(), 5);
    assert_eq!(rows.iter().filter(|r| r.execution_status == "ok").count(), 3);
    assert_eq!(rows.iter().filter(|r| r.execution_status == "failed:busy").count(), 2);
}
