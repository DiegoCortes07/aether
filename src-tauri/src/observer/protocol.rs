//! Inert framing only. The future OS adapter must verify the peer and own deadlines.
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::io::{self, Read, Write};

pub(crate) const MAX_FRAME_BYTES: usize = 1024 * 1024;
fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Hello { protocol: String, version: u32 }
impl Hello {
    fn current() -> Self { Self { protocol: "aether-observer".into(), version: 1 } }
    fn validate(self) -> io::Result<()> {
        if self.protocol == "aether-observer" && self.version == 1 { Ok(()) }
        else { Err(invalid("invalid observer handshake")) }
    }
}

/// Owns one peer-checked, handshaken connection; no raw-stream escape hatch.
/// Every read/write error is terminal, including pre-IO serialization rejection.
/// A transport failure may have transferred a partial frame: never resynchronize.
pub(crate) struct Session<S: Read + Write> { stream: S, poisoned: bool }
impl<S: Read + Write> Session<S> {
    /// Read and validate hello before acknowledging it. No application dispatch.
    pub(crate) fn accept(stream: S, peer: impl FnOnce(&S) -> io::Result<()>) -> io::Result<Self> {
        let mut session = Self::checked(stream, peer)?;
        session.hello()?;
        session.write(&Hello::current())?;
        Ok(session)
    }
    /// Verify the peer before sending hello, then require a matching acknowledgment.
    pub(crate) fn connect(stream: S, peer: impl FnOnce(&S) -> io::Result<()>) -> io::Result<Self> {
        let mut session = Self::checked(stream, peer)?;
        session.write(&Hello::current())?;
        session.hello()?;
        Ok(session)
    }
    fn checked(stream: S, peer: impl FnOnce(&S) -> io::Result<()>) -> io::Result<Self> {
        peer(&stream).map_err(|_| io::Error::new(io::ErrorKind::PermissionDenied, "observer peer rejected"))?;
        Ok(Self { stream, poisoned: false })
    }
    fn hello(&mut self) -> io::Result<()> {
        // Handshake failures expose neither wire data nor serde diagnostics.
        self.read::<Hello>().and_then(Hello::validate)
            .map_err(|_| invalid("invalid observer handshake"))
    }
    fn ready(&self) -> io::Result<()> {
        if self.poisoned { Err(io::Error::new(io::ErrorKind::NotConnected, "observer session closed")) }
        else { Ok(()) }
    }
    pub(crate) fn read<T: DeserializeOwned>(&mut self) -> io::Result<T> {
        self.ready()?;
        let result = read_frame(&mut self.stream);
        self.poisoned = result.is_err();
        result
    }
    pub(crate) fn write<T: Serialize + ?Sized>(&mut self, value: &T) -> io::Result<()> {
        self.ready()?;
        let result = write_frame(&mut self.stream, value);
        self.poisoned = result.is_err();
        result
    }
    pub(crate) fn write_encoded(&mut self, frame: &EncodedFrame) -> io::Result<()> {
        self.ready()?;
        let result = write_raw_frame(&mut self.stream, &frame.0);
        self.poisoned = result.is_err();
        result
    }
}

/// Pre-serialized wire frame (`4-byte LE length || JSON payload`) already validated against `MAX_FRAME_BYTES`.
pub(crate) struct EncodedFrame(Vec<u8>);

impl EncodedFrame {
    /// Serializes `value` directly into a wire frame when its JSON payload is non-empty and fits within
    /// `max_payload` (clamped to `MAX_FRAME_BYTES`). Returns `Ok(None)` without over-allocating if serialization
    /// would exceed `max_payload`, and `Err(())` on any other serialization failure.
    pub(crate) fn try_encode<T: Serialize + ?Sized>(value: &T, max_payload: usize) -> Result<Option<Self>, ()> {
        let mut frame = BoundedFrame::new(max_payload.min(MAX_FRAME_BYTES));
        match serde_json::to_writer(&mut frame, value) {
            Ok(()) => {
                let payload_len = frame.bytes.len() - 4;
                if payload_len == 0 { return Err(()); }
                frame.bytes[..4].copy_from_slice(&(payload_len as u32).to_le_bytes());
                Ok(Some(Self(frame.bytes)))
            }
            Err(_) if frame.overflowed => Ok(None),
            Err(_) => Err(()),
        }
    }
}

fn read_frame<S: Read, T: DeserializeOwned>(stream: &mut S) -> io::Result<T> {
    let mut header = [0; 4];
    stream.read_exact(&mut header).map_err(|_| invalid("invalid observer frame"))?;
    let size = u32::from_le_bytes(header) as usize;
    if size == 0 || size > MAX_FRAME_BYTES { return Err(invalid("invalid observer frame size")); }
    let mut body = vec![0; size];
    stream.read_exact(&mut body).map_err(|_| invalid("invalid observer frame"))?;
    serde_json::from_slice(&body).map_err(|_| invalid("invalid observer frame"))
}

// Serialize into bounded storage with a reserved 4-byte LE header before touching the underlying connection.
struct BoundedFrame {
    bytes: Vec<u8>,
    limit: usize,
    overflowed: bool,
}
impl BoundedFrame {
    fn new(limit: usize) -> Self {
        let mut bytes = Vec::with_capacity(256);
        bytes.extend_from_slice(&[0; 4]);
        Self { bytes, limit, overflowed: false }
    }
}
impl Write for BoundedFrame {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let payload_len = self.bytes.len() - 4;
        if bytes.len() > self.limit - payload_len {
            self.overflowed = true;
            return Err(invalid("invalid observer outgoing frame"));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}
fn write_raw_frame<S: Write>(stream: &mut S, framed: &[u8]) -> io::Result<()> {
    stream.write_all(framed)
        .and_then(|_| stream.flush())
        .map_err(|e| io::Error::new(e.kind(), "observer transport failure"))
}
fn write_frame<S: Write, T: Serialize + ?Sized>(stream: &mut S, value: &T) -> io::Result<()> {
    let mut frame = BoundedFrame::new(MAX_FRAME_BYTES);
    serde_json::to_writer(&mut frame, value).map_err(|_| invalid("invalid observer outgoing frame"))?;
    let payload_len = frame.bytes.len() - 4;
    if payload_len == 0 { return Err(invalid("invalid observer outgoing frame")); }
    frame.bytes[..4].copy_from_slice(&(payload_len as u32).to_le_bytes());
    write_raw_frame(stream, &frame.bytes)
}

#[cfg(test)]
mod tests;
