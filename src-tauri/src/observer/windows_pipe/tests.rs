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
    let endpoint = LocalPipeEndpoint::create(&name).unwrap();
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
fn accept_timeout_releases_the_endpoint() {
    let name = label();
    let endpoint = LocalPipeEndpoint::create(&name).unwrap();
    assert_eq!(endpoint.accept(SHORT).err().unwrap().kind(), io::ErrorKind::TimedOut);
    assert_eq!(PipeStream::connect(&name, SHORT).err().unwrap().kind(), io::ErrorKind::NotFound);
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
        let e = LocalPipeEndpoint::create(&n(t)).unwrap();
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
        fn GetTokenInformation(token: *mut c_void, class: u32, info: *mut u32, len: u32, ret: *mut u32) -> i32;
        fn RevertToSelf() -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" { fn GetCurrentThread() -> *mut c_void; fn CloseHandle(h: *mut c_void) -> i32; }
    #[test] fn server_impersonation_is_identification_level_only() {
        let e = LocalPipeEndpoint::create(&n("i")).unwrap();
        let raw = e.borrowed_handle().as_raw_handle();
        let mut c = PipeStream::connect(&n("i"), T).unwrap();
        let mut s = e.accept(T).unwrap();
        c.write_all(b"x").unwrap();
        s.read_exact(&mut [0u8; 1]).unwrap();
        let (mut level, mut ret, mut tok) = (99u32, 0u32, std::ptr::null_mut());
        unsafe {
            assert_ne!(ImpersonateNamedPipeClient(raw), 0);
            let opened = OpenThreadToken(GetCurrentThread(), 8, 1, &mut tok);
            let got = opened != 0 && GetTokenInformation(tok, 9, &mut level, 4, &mut ret) != 0;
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
        let endpoint = LocalPipeEndpoint::create(&name).unwrap();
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
        let endpoint = LocalPipeEndpoint::create(&name).unwrap();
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
