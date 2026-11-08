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

// Serialize into bounded storage before touching the underlying connection.
struct Limited(Vec<u8>);
impl Write for Limited {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_FRAME_BYTES - self.0.len() {
            return Err(invalid("invalid observer outgoing frame"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}
fn write_frame<S: Write, T: Serialize + ?Sized>(stream: &mut S, value: &T) -> io::Result<()> {
    let mut body = Limited(Vec::new());
    serde_json::to_writer(&mut body, value).map_err(|_| invalid("invalid observer outgoing frame"))?;
    if body.0.is_empty() { return Err(invalid("invalid observer outgoing frame")); }
    stream.write_all(&(body.0.len() as u32).to_le_bytes())
        .and_then(|_| stream.write_all(&body.0))
        .and_then(|_| stream.flush())
        .map_err(|e| io::Error::new(e.kind(), "observer transport failure"))
}

#[cfg(test)]
mod tests;
