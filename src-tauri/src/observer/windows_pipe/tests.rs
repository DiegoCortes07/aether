use super::*;
use std::os::windows::io::AsRawHandle;
use std::sync::atomic::{AtomicUsize, Ordering};

fn label() -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    format!("test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

#[test]
fn private_endpoint_metadata_collision_and_drop_rebind() {
    let name = label();
    let endpoint = LocalPipeEndpoint::create(&name).unwrap();
    endpoint.validate_metadata().unwrap();
    assert!(!endpoint.borrowed_handle().as_raw_handle().is_null());
    assert!(LocalPipeEndpoint::create(&name).is_err());
    drop(endpoint);
    LocalPipeEndpoint::create(&name).unwrap().validate_metadata().unwrap();
    LocalPipeEndpoint::create(&"a".repeat(96)).unwrap();
}

#[test]
fn invalid_labels_are_rejected_before_creation() {
    for name in ["", "a/b", "a\\b", "a\0b", "a b", "é", "a_b", "a.b",
        "\\\\remote\\pipe\\x", "\\\\.\\pipe\\aether-observer-x", &"a".repeat(97)] {
        let error = LocalPipeEndpoint::create(name).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(error.to_string(), "invalid observer pipe label");
    }
}

#[test]
fn native_permissive_and_default_descriptors_are_rejected() {
    use super::super::windows_security::validate_pipe_metadata;
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn ConvertStringSecurityDescriptorToSecurityDescriptorW(text: *const u16,
            revision: u32, descriptor: *mut *mut c_void, size: *mut u32) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" { fn LocalFree(memory: *mut c_void) -> *mut c_void; }
    // Test-only raw creation: no public arbitrary-handle endpoint constructor.
    for sddl in [None, Some("D:P(A;;GA;;;WD)")] {
        let mut descriptor = std::ptr::null_mut();
        if let Some(sddl) = sddl {
            let text: Vec<u16> = sddl.encode_utf16().chain(Some(0)).collect();
            assert_ne!(unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(), 1, &mut descriptor, std::ptr::null_mut()) }, 0);
        }
        let mut attributes = SecurityAttributes { length: std::mem::size_of::<SecurityAttributes>() as u32,
            descriptor, inherit: 0 };
        let name: Vec<u16> = format!("\\\\.\\pipe\\aether-observer-{}\0", label()).encode_utf16().collect();
        let raw = unsafe { CreateNamedPipeW(name.as_ptr(), OPEN_MODE, PIPE_MODE, 255,
            4096, 4096, 0, if descriptor.is_null() { std::ptr::null_mut() } else { &mut attributes }) };
        if !descriptor.is_null() { unsafe { LocalFree(descriptor); } }
        assert_ne!(raw, INVALID_HANDLE);
        let pipe = unsafe { OwnedHandle::from_raw_handle(raw) };
        let error = validate_pipe_metadata(pipe.as_handle()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(error.to_string(), "observer pipe security rejected");
    }
}

const SHORT: Duration = Duration::from_millis(150);
const LONG: Duration = Duration::from_secs(10);

fn pair(timeout: Duration) -> (PipeStream, PipeStream, String) {
    let name = label();
    let mut endpoint = LocalPipeEndpoint::create(&name).unwrap();
    let server = std::thread::spawn(move || endpoint.accept(timeout));
    let client = PipeStream::connect(&name, timeout).unwrap();
    (server.join().unwrap().unwrap(), client, name)
}

#[test]
fn roundtrip_both_directions_beyond_the_internal_buffer() {
    let (mut server, mut client, _) = pair(LONG);
    client.write_all(b"ping").unwrap();
    let mut small = [0u8; 4];
    server.read_exact(&mut small).unwrap();
    assert_eq!(&small, b"ping");
    let payload: Vec<u8> = (0..20_000u32).map(|n| (n % 251) as u8).collect();
    let sent = payload.clone();
    let writer = std::thread::spawn(move || { server.write_all(&sent).unwrap(); server });
    let mut received = vec![0u8; payload.len()];
    client.read_exact(&mut received).unwrap();
    assert_eq!(received, payload);
    let mut server = writer.join().unwrap();
    let sent = payload.clone();
    let writer = std::thread::spawn(move || { client.write_all(&sent).unwrap(); client });
    let mut received = vec![0u8; payload.len()];
    server.read_exact(&mut received).unwrap();
    assert_eq!(received, payload);
    writer.join().unwrap();
}

#[test]
fn read_timeout_drains_and_leaves_the_stream_usable() {
    let (mut server, mut client, _) = pair(SHORT);
    let started = Instant::now();
    let error = server.read(&mut [0u8; 8]).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(started.elapsed() < Duration::from_secs(5));
    // A drained cancel leaves no stale read to swallow later bytes.
    client.write_all(b"late").unwrap();
    let mut late = [0u8; 4];
    server.read_exact(&mut late).unwrap();
    assert_eq!(&late, b"late");
    drop(server);
    drop(client);
}

#[test]
fn dropping_the_endpoint_releases_the_name_after_an_accept_timeout() {
    let name = label();
    let mut endpoint = LocalPipeEndpoint::create(&name).unwrap();
    assert_eq!(endpoint.accept(SHORT).err().unwrap().kind(), io::ErrorKind::TimedOut);
    drop(endpoint);
    assert_eq!(PipeStream::connect(&name, SHORT).err().unwrap().kind(), io::ErrorKind::NotFound);
    LocalPipeEndpoint::create(&name).unwrap();
}

/// Observed: a timed-out accept leaves the instance listening, so no `reset` is needed.
#[test]
fn accept_timeout_keeps_the_endpoint_listening_without_reset() {
    let name = label();
    let mut endpoint = LocalPipeEndpoint::create(&name).unwrap();
    for _ in 0..2 {
        assert_eq!(endpoint.accept(SHORT).err().unwrap().kind(), io::ErrorKind::TimedOut);
    }
    let client = PipeStream::connect(&name, LONG).unwrap();
    let server = endpoint.accept(LONG).unwrap();
    server.verify_peer_user().unwrap();
    drop((client, server));
}

/// After `reset` the instance only listens again once `accept` runs, so clients must wait for it.
fn connect_and_accept(endpoint: &mut LocalPipeEndpoint, name: &str) -> (PipeStream, PipeStream) {
    std::thread::scope(|s| {
        let server = s.spawn(|| endpoint.accept(LONG));
        let client = PipeStream::connect(name, LONG).unwrap();
        (client, server.join().unwrap().unwrap())
    })
}

#[test]
fn endpoint_is_reused_after_the_stream_is_dropped_and_reset() {
    let name = label();
    let mut endpoint = LocalPipeEndpoint::create(&name).unwrap();
    for round in 0..3u8 {
        let (client, mut server) = connect_and_accept(&mut endpoint, &name);
        server.verify_peer_user().unwrap();
        let mut client = client;
        client.write_all(&[round]).unwrap();
        let mut byte = [0u8; 1];
        server.read_exact(&mut byte).unwrap();
        assert_eq!(byte[0], round);
        // While the stream lives, the endpoint refuses to accept or disconnect it.
        assert_eq!(endpoint.reset().unwrap_err().to_string(), "observer pipe connection still open");
        assert_eq!(endpoint.accept(SHORT).err().unwrap().to_string(), "observer pipe connection still open");
        drop(server);
        // Dropping the duplicate alone keeps the connection and the name.
        client.write_all(&[round]).unwrap();
        assert!(LocalPipeEndpoint::create(&name).is_err());
        endpoint.reset().unwrap();
        // The client now sees the disconnect.
        assert_eq!(client.read(&mut byte).unwrap(), 0);
    }
}

#[test]
fn reset_delivers_bytes_the_client_has_not_read_yet() {
    let name = label();
    let mut endpoint = LocalPipeEndpoint::create(&name).unwrap();
    let mut client = PipeStream::connect(&name, LONG).unwrap();
    let mut server = endpoint.accept(LONG).unwrap();
    server.write_all(b"bye").unwrap();
    drop(server);
    let reader = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        let mut got = [0u8; 3];
        client.read_exact(&mut got).unwrap();
        got
    });
    endpoint.reset().unwrap();
    assert_eq!(&reader.join().unwrap(), b"bye");
}

#[test]
fn reset_is_bounded_when_the_client_never_reads() {
    let name = label();
    let mut endpoint = LocalPipeEndpoint::create(&name).unwrap();
    let _client = PipeStream::connect(&name, LONG).unwrap();
    let mut server = endpoint.accept(SHORT).unwrap();
    server.write_all(b"unread").unwrap();
    drop(server);
    let started = Instant::now();
    endpoint.reset().unwrap();
    assert!(started.elapsed() < Duration::from_secs(5), "reset waited on an idle client");
}

#[test]
fn early_connect_then_disconnect_needs_reset_before_the_next_client() {
    let name = label();
    let mut endpoint = LocalPipeEndpoint::create(&name).unwrap();
    drop(PipeStream::connect(&name, LONG).unwrap());
    let error = endpoint.accept(SHORT).err().unwrap();
    assert_ne!(error.kind(), io::ErrorKind::TimedOut);
    endpoint.reset().unwrap();
    let (client, server) = connect_and_accept(&mut endpoint, &name);
    server.verify_peer_user().unwrap();
    drop((client, server));
}

#[test]
fn name_stays_owned_by_the_endpoint_between_connections() {
    let name = label();
    let mut endpoint = LocalPipeEndpoint::create(&name).unwrap();
    for _ in 0..3 {
        assert!(LocalPipeEndpoint::create(&name).is_err());
        let (client, server) = connect_and_accept(&mut endpoint, &name);
        drop((client, server));
        assert!(LocalPipeEndpoint::create(&name).is_err());
        endpoint.reset().unwrap();
    }
}

#[test]
fn client_close_is_eof_for_the_server() {
    let (mut server, client, _) = pair(LONG);
    drop(client);
    assert_eq!(server.read(&mut [0u8; 8]).unwrap(), 0);
}

#[test]
fn connect_rejects_missing_pipes_and_invalid_labels() {
    assert_eq!(PipeStream::connect(&label(), SHORT).err().unwrap().kind(), io::ErrorKind::NotFound);
    let error = PipeStream::connect("a/b", SHORT).err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert_eq!(error.to_string(), "invalid observer pipe label");
}

#[test]
fn connect_rejects_a_same_user_pipe_with_a_default_descriptor() {
    let name = label();
    let wide: Vec<u16> = format!("{PREFIX}{name}\0").encode_utf16().collect();
    let raw = unsafe { CreateNamedPipeW(wide.as_ptr(), OPEN_MODE, PIPE_MODE, 255,
        4096, 4096, 0, std::ptr::null_mut()) };
    assert_ne!(raw, INVALID_HANDLE);
    let _squatter = unsafe { OwnedHandle::from_raw_handle(raw) };
    let error = PipeStream::connect(&name, LONG).err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(error.to_string(), "observer pipe security rejected");
}

#[test]
fn second_connect_to_a_busy_pipe_times_out() {
    let (_server, _client, name) = pair(LONG);
    let started = Instant::now();
    assert_eq!(PipeStream::connect(&name, SHORT).err().unwrap().kind(), io::ErrorKind::TimedOut);
    assert!(started.elapsed() < Duration::from_secs(5));
}

/// Probes written by the independent U9e verifier; run here because its scratch was lost.
mod verifier_probes {
    use super::super::{LocalPipeEndpoint, PipeStream};
    use std::ffi::c_void;
    use std::io::{ErrorKind, Read, Write};
    use std::os::windows::io::AsRawHandle;
    use std::time::{Duration, Instant};
    const T: Duration = Duration::from_secs(5);
    fn n(t: &str) -> String { format!("probe-{}-{}", std::process::id(), t) }
    fn pair(t: &str, d: Duration) -> (PipeStream, PipeStream) {
        let mut e = LocalPipeEndpoint::create(&n(t)).unwrap();
        let c = PipeStream::connect(&n(t), d).unwrap(); // client first: ERROR_PIPE_CONNECTED path
        (e.accept(d).unwrap(), c)
    }
    #[test] fn connect_first_zero_length_short_read() {
        let (mut s, mut c) = pair("a", T);
        assert_eq!(s.write(&[]).unwrap(), 0);
        assert_eq!(c.read(&mut []).unwrap(), 0);
        c.write_all(b"xy").unwrap();
        let mut b = [0u8; 8];
        assert_eq!(s.read(&mut b).unwrap(), 2);
        assert_eq!(&b[..2], b"xy");
    }
    #[test] fn zero_deadline_reads_available_data_and_times_out_when_empty() {
        let (mut s, mut c) = pair("z", Duration::ZERO);
        let mut b = [0u8; 4];
        assert_eq!(s.read(&mut b).unwrap_err().kind(), ErrorKind::TimedOut);
        c.write_all(b"q").unwrap();
        assert_eq!(s.read(&mut b).unwrap(), 1);
    }
    #[test] fn write_timeout_drains_then_peer_reads_everything_reported() {
        let (mut s, mut c) = pair("w", Duration::from_millis(200));
        let (chunk, started, mut sent) = ([7u8; 4096], Instant::now(), 0usize);
        let err = loop { match s.write(&chunk) { Ok(k) => sent += k, Err(e) => break e } };
        assert_eq!(err.kind(), ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(5) && sent >= 4096);
        let (mut got, mut b) = (0usize, [0u8; 4096]);
        while got < sent { let k = c.read(&mut b).unwrap(); assert!(k > 0); got += k; }
        println!("write timeout: sent={sent} got={got}");
    }
    #[test] fn cancel_completion_race_never_hangs_or_invents_bytes() {
        let (mut s, c) = pair("r", Duration::from_millis(1));
        let w = std::thread::spawn(move || { let mut c = c;
            for _ in 0..300 { c.write_all(b"z").unwrap(); std::thread::sleep(Duration::from_micros(700)); } c });
        let (mut ok, mut timeouts, started) = (0u32, 0u32, Instant::now());
        while started.elapsed() < Duration::from_secs(2) {
            match s.read(&mut [0u8; 1]) { Ok(1) => ok += 1, Ok(k) => panic!("read {k}"),
                Err(e) => { assert_eq!(e.kind(), ErrorKind::TimedOut); timeouts += 1 } } }
        let _c = w.join().unwrap();
        let mut drained = 0u32;
        while let Ok(1) = s.read(&mut [0u8; 1]) { drained += 1; }
        println!("race: ok={ok} drained_after={drained} timeouts={timeouts} lost={}", 300 - i64::from(ok + drained));
        // A cancel that loses the race to a completed read must keep its byte, not drop it.
        assert_eq!(ok + drained, 300, "bytes lost to cancel/completion race");
    }
    #[test] fn peer_drop_ends_a_blocked_write_without_hanging() {
        let (mut s, c) = pair("d", T);
        let h = std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(300)); drop(c); });
        let (chunk, started) = ([1u8; 4096], Instant::now());
        let e = loop { if let Err(e) = s.write(&chunk) { break e } };
        h.join().unwrap();
        assert_ne!(e.kind(), ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(4));
        println!("peer drop write error: {e}");
    }
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn ImpersonateNamedPipeClient(pipe: *mut c_void) -> i32;
        fn OpenThreadToken(thread: *mut c_void, access: u32, as_self: i32, token: *mut *mut c_void) -> i32;
        fn GetTokenInformation(token: *mut c_void, class: u32, buffer: *mut c_void, size: u32, returned: *mut u32) -> i32;
        fn RevertToSelf() -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" { fn GetCurrentThread() -> *mut c_void; fn CloseHandle(h: *mut c_void) -> i32; }
    #[test] fn server_impersonation_is_identification_level_only() {
        let mut e = LocalPipeEndpoint::create(&n("i")).unwrap();
        let raw = e.borrowed_handle().as_raw_handle();
        let mut c = PipeStream::connect(&n("i"), T).unwrap();
        let mut s = e.accept(T).unwrap();
        c.write_all(b"x").unwrap();
        s.read_exact(&mut [0u8; 1]).unwrap();
        let (mut level, mut ret, mut tok) = (99u32, 0u32, std::ptr::null_mut());
        unsafe {
            assert_ne!(ImpersonateNamedPipeClient(raw), 0);
            let opened = OpenThreadToken(GetCurrentThread(), 8, 1, &mut tok);
            let got = opened != 0 && GetTokenInformation(tok, 9, (&mut level as *mut u32).cast(), 4, &mut ret) != 0;
            RevertToSelf();
            if opened != 0 { CloseHandle(tok); }
            assert!(got);
        }
        assert_eq!(level, 1, "TokenImpersonationLevel must be SecurityIdentification");
    }
}

mod peer {
    use super::*;
    use crate::observer::protocol::Session;

    fn denied() -> io::Error { io::Error::new(io::ErrorKind::PermissionDenied, "test") }

    #[test]
    fn same_process_pair_verifies_both_roles() {
        let (server, client, _) = pair(LONG);
        server.verify_peer_user().unwrap();
        client.verify_peer_user().unwrap();
    }

    #[test]
    fn session_handshake_and_frames_over_real_pipe() {
        let name = label();
        let mut endpoint = LocalPipeEndpoint::create(&name).unwrap();
        let server = std::thread::spawn(move || {
            let stream = endpoint.accept(LONG)?;
            let mut session = Session::accept(stream, |s| s.verify_peer_user())?;
            let got: serde_json::Value = session.read()?;
            session.write(&serde_json::json!({"echo": got}))?;
            io::Result::Ok(())
        });
        let client = PipeStream::connect(&name, LONG).unwrap();
        let mut session = Session::connect(client, |s| s.verify_peer_user()).unwrap();
        session.write(&serde_json::json!({"n": 7})).unwrap();
        let reply: serde_json::Value = session.read().unwrap();
        assert_eq!(reply, serde_json::json!({"echo": {"n": 7}}));
        server.join().unwrap().unwrap();
    }

    #[test]
    fn failing_client_checker_sends_no_hello_and_server_sees_eof() {
        let (mut server, client, _) = pair(LONG);
        let error = Session::connect(client, |_| Err(denied())).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(error.to_string(), "observer peer rejected");
        // The rejected client was dropped without writing: the server reads EOF, not a hello.
        let mut byte = [0u8; 1];
        assert_eq!(server.read(&mut byte).unwrap(), 0);
    }

    #[test]
    fn failing_server_checker_sends_no_hello_and_client_sees_eof() {
        let (server, mut client, _) = pair(LONG);
        let error = Session::accept(server, |_| Err(denied())).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(error.to_string(), "observer peer rejected");
        let mut byte = [0u8; 1];
        assert_eq!(client.read(&mut byte).unwrap(), 0);
    }

    #[test]
    fn verify_rejects_non_pipe_handle_in_both_roles() {
        for role in [Role::Server, Role::Client] {
            let file = std::fs::File::open("NUL").unwrap();
            let stream = PipeStream::new(OwnedHandle::from(file), role, SHORT);
            let error = stream.verify_peer_user().unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
            assert_eq!(error.to_string(), "observer peer rejected");
        }
    }

    const CHILD_TEST: &str = "observer::windows_pipe::tests::peer::cross_process_role_mapping";

    /// Re-executes this test binary: the child is the pipe client, the parent the server.
    #[test]
    fn cross_process_role_mapping() {
        if let Ok(name) = std::env::var("AETHER_TEST_PIPE") {
            let parent: u32 = std::env::var("AETHER_TEST_PARENT").unwrap().parse().unwrap();
            let client = PipeStream::connect(&name, LONG).unwrap();
            assert_eq!(client.peer_pid().unwrap(), parent);
            client.verify_peer_user().unwrap();
            return;
        }
        let name = label();
        let mut endpoint = LocalPipeEndpoint::create(&name).unwrap();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", CHILD_TEST, "--test-threads=1"])
            .env("AETHER_TEST_PIPE", &name)
            .env("AETHER_TEST_PARENT", std::process::id().to_string())
            .spawn().unwrap();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let server = endpoint.accept(LONG).unwrap();
            assert_eq!(server.peer_pid().unwrap(), child.id());
            server.verify_peer_user().unwrap();
        }));
        if result.is_err() { let _ = child.kill(); }
        let status = child.wait().unwrap();
        if let Err(panic) = result { std::panic::resume_unwind(panic); }
        assert!(status.success());
    }
}

#[test]
fn reset_with_a_zero_deadline_does_not_hang() {
    let name = label();
    let mut endpoint = LocalPipeEndpoint::create(&name).unwrap();
    let _client = PipeStream::connect(&name, LONG).unwrap();
    let mut server = endpoint.accept(Duration::ZERO).unwrap();
    server.write_all(b"unread").unwrap();
    drop(server);
    let (done, finished) = std::sync::mpsc::channel();
    // Detached on purpose: a hanging reset must fail this test, not block the suite.
    std::thread::spawn(move || { let _client = _client; let _ = endpoint.reset(); let _ = done.send(()); });
    assert!(finished.recv_timeout(Duration::from_secs(5)).is_ok(), "reset hung with a zero deadline");
}

#[test]
fn reset_twice_in_a_row_succeeds() {
    let name = label();
    let mut endpoint = LocalPipeEndpoint::create(&name).unwrap();
    let (client, server) = connect_and_accept(&mut endpoint, &name);
    drop((client, server));
    endpoint.reset().unwrap();
    endpoint.reset().unwrap(); // already disconnected (os error 233) is success
}

// The tests below were designed by the independent verifier of U11b.

#[test]
fn reset_returns_within_the_accept_deadline_when_client_never_reads() {
    let name = label();
    let mut endpoint = LocalPipeEndpoint::create(&name).unwrap();
    let _client = PipeStream::connect(&name, LONG).unwrap();
    let mut server = endpoint.accept(Duration::from_millis(300)).unwrap();
    server.write_all(b"unread").unwrap();
    drop(server);
    let started = Instant::now();
    endpoint.reset().unwrap();
    let took = started.elapsed();
    assert!(took >= Duration::from_millis(150) && took < Duration::from_secs(3), "{took:?}");
}

#[test]
fn accepted_stream_handle_is_a_non_inheritable_duplicate() {
    #[link(name = "kernel32")]
    unsafe extern "system" { fn GetHandleInformation(handle: *mut c_void, flags: *mut u32) -> i32; }
    let name = label();
    let mut endpoint = LocalPipeEndpoint::create(&name).unwrap();
    let (_client, server) = connect_and_accept(&mut endpoint, &name);
    let (mut flags, original) = (u32::MAX, endpoint.borrowed_handle().as_raw_handle());
    assert_ne!(server.handle.as_raw_handle(), original, "stream must own a duplicate");
    assert_ne!(unsafe { GetHandleInformation(server.handle.as_raw_handle(), &mut flags) }, 0);
    assert_eq!(flags & 1, 0, "duplicate must not be inheritable");
    drop(server);
    endpoint.reset().unwrap();
}

#[test]
fn forgotten_stream_keeps_the_lease() {
    let name = label();
    let mut endpoint = LocalPipeEndpoint::create(&name).unwrap();
    let (_client, server) = connect_and_accept(&mut endpoint, &name);
    std::mem::forget(server); // leaks the handle; the lease must keep reset/accept refused
    assert_eq!(endpoint.reset().unwrap_err().to_string(), "observer pipe connection still open");
    assert_eq!(endpoint.accept(SHORT).err().unwrap().to_string(), "observer pipe connection still open");
}

#[test]
fn multi_frame_roundtrip_across_4k_and_64k_boundaries_with_fragmented_reads() {
    use crate::observer::protocol::Session;
    use serde_json::{json, Value};

    // Exercise Session framing across small, >4 KiB, and >64 KiB payloads back-to-back.
    let name = label();
    let mut endpoint = LocalPipeEndpoint::create(&name).unwrap();
    let payloads = vec![
        json!({"k": "small", "v": "ok"}),
        json!({"k": "over-4k", "v": "a".repeat(12_000)}),
        json!({"k": "over-64k", "v": "b".repeat(BUFFER * 2 + 17_321)}),
        json!({"k": "tail", "v": 42}),
    ];
    let server_expected = payloads.clone();
    let server = std::thread::spawn(move || {
        let stream = endpoint.accept(LONG)?;
        let mut session = Session::accept(stream, |s| s.verify_peer_user())?;
        for expected in &server_expected {
            let got: Value = session.read()?;
            assert_eq!(&got, expected);
            session.write(&got)?;
        }
        io::Result::Ok(())
    });
    let client = PipeStream::connect(&name, LONG).unwrap();
    let mut session = Session::connect(client, |s| s.verify_peer_user()).unwrap();
    for expected in &payloads {
        session.write(expected).unwrap();
        let reply: Value = session.read().unwrap();
        assert_eq!(&reply, expected);
    }
    server.join().unwrap().unwrap();

    // Exercise raw PipeStream read-ahead buffer with fragmented reads and interleaved writes.
    let (mut server, mut client, _) = pair(LONG);
    let big: Vec<u8> = (0..(BUFFER * 2 + 5_003)).map(|i| (i % 251) as u8).collect();
    let sent = big.clone();
    let writer = std::thread::spawn(move || {
        client.write_all(&sent).unwrap();
        let mut ack = [0u8; 5];
        client.read_exact(&mut ack).unwrap();
        assert_eq!(&ack, b"ready");
        client
    });
    let mut received = Vec::with_capacity(big.len());
    let mut sizes = [1usize, 3, 7, 13, 64, 4096].into_iter().cycle();
    while received.len() < big.len() {
        let want = sizes.next().unwrap().min(big.len() - received.len());
        let mut chunk = vec![0u8; want];
        server.read_exact(&mut chunk).unwrap();
        received.extend_from_slice(&chunk);
        // Interleave a write while read-ahead buffer still holds unread bytes to prove read_buf isolation.
        if received.len() == 11 {
            server.write_all(b"ready").unwrap();
        }
    }
    assert_eq!(received, big);
    let _client = writer.join().unwrap();
}

#[test]
fn timeout_and_cancel_recovery_reuses_event_handle_across_mixed_reads_and_writes() {
    let (mut server, mut client, _) = pair(SHORT);
    for round in 0..4u8 {
        assert_eq!(server.read(&mut [0u8; 16]).unwrap_err().kind(), io::ErrorKind::TimedOut);
        let msg = [round; 12];
        client.write_all(&msg).unwrap();
        // Read in two tiny pieces to exercise both freshly completed IO and buffered read-ahead after timeout.
        let (mut head, mut tail) = ([0u8; 4], [0u8; 8]);
        server.read_exact(&mut head).unwrap();
        server.read_exact(&mut tail).unwrap();
        assert_eq!([&head[..], &tail[..]].concat(), msg);
        // Write back on the same stream right after read timeouts to verify reusable event reset on WriteFile.
        let reply = [round.wrapping_add(10); 6];
        server.write_all(&reply).unwrap();
        let mut got = [0u8; 6];
        client.read_exact(&mut got).unwrap();
        assert_eq!(got, reply);
    }
}
