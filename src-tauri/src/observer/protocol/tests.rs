use super::*;
use std::{cell::RefCell, io::{self, Cursor, Read, Write}, rc::Rc};
use serde::ser::{Serialize, Serializer};
use serde_json::{json, Value};

#[derive(Default)]
struct Observed { reads: usize, writes: Vec<u8>, checks: usize, flushes: usize, fail_write: bool, fail_read: bool, fail_flush: bool }
struct Duplex { input: Cursor<Vec<u8>>, seen: Rc<RefCell<Observed>> }
impl Read for Duplex {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        assert_eq!(self.seen.borrow().checks, 1);
        if self.seen.borrow().fail_read { return Err(io::Error::other("private read detail")); }
        let n = self.input.read(out)?;
        self.seen.borrow_mut().reads += n;
        Ok(n)
    }
}
impl Write for Duplex {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        assert_eq!(self.seen.borrow().checks, 1);
        if self.seen.borrow().fail_write { return Err(io::Error::other("private transport detail")); }
        // Force write_all to handle short writes.
        let n = bytes.len().min(7);
        self.seen.borrow_mut().writes.extend_from_slice(&bytes[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.seen.borrow_mut().flushes += 1;
        if self.seen.borrow().fail_flush { Err(io::Error::other("private flush detail")) } else { Ok(()) }
    }
}
fn wire(body: &[u8]) -> Vec<u8> {
    let mut bytes = (body.len() as u32).to_le_bytes().to_vec();
    bytes.extend_from_slice(body);
    bytes
}
fn hello() -> Vec<u8> { wire(br#"{"protocol":"aether-observer","version":1}"#) }
fn fixture(input: Vec<u8>) -> (Duplex, Rc<RefCell<Observed>>) {
    let seen = Rc::new(RefCell::new(Observed::default()));
    (Duplex { input: Cursor::new(input), seen: seen.clone() }, seen)
}
fn check(s: &Duplex) -> io::Result<()> {
    let mut seen = s.seen.borrow_mut();
    assert_eq!((seen.reads, seen.writes.len(), seen.checks), (0, 0, 0));
    seen.checks += 1;
    Ok(())
}
fn error<T>(result: io::Result<T>, kind: io::ErrorKind, text: &str) {
    let e = result.err().expect("must reject");
    assert_eq!(e.kind(), kind);
    assert_eq!(e.to_string(), text);
}

#[test]
fn peer_failure_is_generic_and_has_zero_io_in_both_roles() {
    for client in [false, true] {
        let (stream, seen) = fixture(hello());
        let deny = |s: &Duplex| { check(s)?; Err(io::Error::other("secret callback payload")) };
        let result = if client { Session::connect(stream, deny) } else { Session::accept(stream, deny) };
        error(result, io::ErrorKind::PermissionDenied, "observer peer rejected");
        let seen = seen.borrow();
        assert_eq!((seen.reads, seen.writes.len(), seen.flushes, seen.checks), (0, 0, 0, 1));
    }
}

#[test]
fn exact_handshake_required_before_any_application_frame() {
    for body in [
        r#"{"protocol":"other","version":1}"#,
        r#"{"protocol":"aether-observer","version":2}"#,
        r#"{"protocol":"aether-observer","version":1,"extra":true}"#,
        r#"{"command":"history"}"#,
    ] {
        for client in [false, true] {
            let (stream, seen) = fixture(wire(body.as_bytes()));
            let result = if client { Session::connect(stream, check) } else { Session::accept(stream, check) };
            error(result, io::ErrorKind::InvalidData, "invalid observer handshake");
            assert_eq!(seen.borrow().writes, if client { hello() } else { vec![] });
        }
    }
}

#[test]
fn both_roles_use_the_owned_stream_and_preserve_subsequent_payload() {
    let payload = json!({"event": [1, "ñ", null], "nested": {"ok": true}});
    for client in [false, true] {
        let mut input = hello();
        input.extend(wire(&serde_json::to_vec(&payload).unwrap()));
        let (stream, seen) = fixture(input.clone());
        let mut session = if client { Session::connect(stream, check) } else { Session::accept(stream, check) }.unwrap();
        assert_eq!(seen.borrow().writes, hello());
        assert_eq!(session.read::<Value>().unwrap(), payload);
        session.write(&payload).unwrap();
        let seen = seen.borrow();
        assert_eq!(seen.writes, input);
        assert_eq!((seen.checks, seen.flushes), (1, 2));
    }
}

#[test]
fn invalid_lengths_stop_at_header_and_poison_session() {
    for size in [0, (MAX_FRAME_BYTES + 1) as u32, u32::MAX] {
        let mut input = hello();
        input.extend(size.to_le_bytes());
        input.extend(b"unread body");
        let (stream, seen) = fixture(input);
        let mut session = Session::accept(stream, check).unwrap();
        error(session.read::<Value>(), io::ErrorKind::InvalidData, "invalid observer frame size");
        assert_eq!(seen.borrow().reads, hello().len() + 4);
        let before = seen.borrow().writes.clone();
        error(session.read::<Value>(), io::ErrorKind::NotConnected, "observer session closed");
        error(session.write(&json!(1)), io::ErrorKind::NotConnected, "observer session closed");
        assert_eq!(seen.borrow().writes, before);
        assert_eq!(seen.borrow().checks, 1);
    }
}

#[test]
fn truncated_malformed_and_non_utf8_frames_fail_closed() {
    for bad in [vec![], vec![1, 0], vec![3, 0, 0, 0, b'{'], wire(b"not json"), wire(&[255])] {
        let mut input = hello(); input.extend(bad);
        let (stream, _) = fixture(input);
        let mut session = Session::accept(stream, check).unwrap();
        error(session.read::<Value>(), io::ErrorKind::InvalidData, "invalid observer frame");
        error(session.read::<Value>(), io::ErrorKind::NotConnected, "observer session closed");
    }
}

struct Unserializable;
impl Serialize for Unserializable {
    fn serialize<S: Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("private serialization detail"))
    }
}
#[test]
fn outgoing_rejections_do_not_change_transport_and_poison() {
    for oversized in [false, true] {
        let (stream, seen) = fixture(hello());
        let mut session = Session::accept(stream, check).unwrap();
        let before = seen.borrow().writes.clone();
        let result = if oversized { session.write(&"x".repeat(MAX_FRAME_BYTES)) } else { session.write(&Unserializable) };
        error(result, io::ErrorKind::InvalidData, "invalid observer outgoing frame");
        assert_eq!(seen.borrow().writes, before);
        assert_eq!(seen.borrow().flushes, 1);
        error(session.write(&0), io::ErrorKind::NotConnected, "observer session closed");
    }
}

#[test]
fn exact_maximum_json_payload_roundtrips() {
    let payload = "x".repeat(MAX_FRAME_BYTES - 2); // JSON quotes count toward the limit.
    let bytes = wire(&serde_json::to_vec(&payload).unwrap());
    let mut input = hello(); input.extend(&bytes);
    let (stream, seen) = fixture(input.clone());
    let mut session = Session::accept(stream, check).unwrap();
    assert_eq!(session.read::<String>().unwrap(), payload);
    session.write(&payload).unwrap();
    assert_eq!(seen.borrow().writes, input);
}

#[test]
fn transport_failures_are_terminal_including_uncertain_flush() {
    for failure in 0..3 {
        let (stream, seen) = fixture(hello());
        let mut session = Session::accept(stream, check).unwrap();
        let before = seen.borrow().writes.clone();
        match failure {
            0 => seen.borrow_mut().fail_write = true,
            1 => seen.borrow_mut().fail_flush = true,
            _ => seen.borrow_mut().fail_read = true,
        }
        if failure == 2 {
            error(session.read::<Value>(), io::ErrorKind::InvalidData, "invalid observer frame");
        } else {
            error(session.write(&0), io::ErrorKind::Other, "observer transport failure");
        }
        let after = seen.borrow().writes.clone();
        if failure == 1 { assert_eq!(after.len(), before.len() + 5); }
        else { assert_eq!(after, before); }
        error(session.read::<Value>(), io::ErrorKind::NotConnected, "observer session closed");
        error(session.write(&0), io::ErrorKind::NotConnected, "observer session closed");
        assert_eq!(seen.borrow().writes, after);
        assert_eq!(seen.borrow().checks, 1);
    }
}
