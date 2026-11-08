//! Inert local endpoint: no connection, IO, worker or discovery.
//!
//! Creates only the first instance of `\\.\pipe\aether-observer-<label>` and checks the
//! live handle's owner/DACL metadata. The label is injected: 1..=96 ASCII alphanumeric
//! or `-` characters (so the full name stays far below the 256-character pipe limit).
use super::windows_security::{PrivatePipeDescriptor, validate_pipe_metadata};
use std::os::windows::io::{AsHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use std::{ffi::c_void, io};

#[repr(C)]
struct SecurityAttributes { length: u32, descriptor: *mut c_void, inherit: i32 }
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateNamedPipeW(name: *const u16, open_mode: u32, pipe_mode: u32,
        instances: u32, out_size: u32, in_size: u32, timeout: u32,
        attributes: *mut SecurityAttributes) -> *mut c_void;
}
// DUPLEX | FIRST_PIPE_INSTANCE | OVERLAPPED; BYTE | READMODE_BYTE | WAIT | REJECT_REMOTE_CLIENTS.
const OPEN_MODE: u32 = 3 | 0x0008_0000 | 0x4000_0000;
const PIPE_MODE: u32 = 8;
const INVALID_HANDLE: *mut c_void = -1isize as *mut c_void;
const MAX_LABEL: usize = 96;
const PREFIX: &str = "\\\\.\\pipe\\aether-observer-";

/// The first server instance of a private local pipe. Dropping it closes the name
/// once every handle is closed. Not constructible from an arbitrary handle; no
/// accept/read/write is provided, so this is not a usable transport yet.
pub(crate) struct LocalPipeEndpoint(OwnedHandle);

impl LocalPipeEndpoint {
    /// Validates the label before any OS call, then refuses to return an endpoint
    /// whose actual owner/DACL does not match the private policy.
    pub(crate) fn create(label: &str) -> io::Result<Self> {
        if label.is_empty() || label.len() > MAX_LABEL
            || !label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid observer pipe label"));
        }
        let name: Vec<u16> = PREFIX.encode_utf16().chain(label.encode_utf16()).chain(Some(0)).collect();
        // Must outlive CreateNamedPipeW; the OS copies the descriptor into the object.
        let descriptor = PrivatePipeDescriptor::current_user()?;
        let mut attributes = SecurityAttributes {
            length: std::mem::size_of::<SecurityAttributes>() as u32,
            descriptor: descriptor.as_ptr().cast_mut(),
            inherit: 0,
        };
        let raw = unsafe { CreateNamedPipeW(name.as_ptr(), OPEN_MODE, PIPE_MODE, 255,
            4096, 4096, 0, &mut attributes) };
        if raw == INVALID_HANDLE { return Err(io::Error::last_os_error()); }
        if raw.is_null() { return Err(io::Error::other("invalid pipe handle")); }
        let endpoint = Self(unsafe { OwnedHandle::from_raw_handle(raw) });
        endpoint.validate_metadata()?; // Drop closes the handle on rejection.
        Ok(endpoint)
    }

    /// Re-query the actual handle's owner/DACL. Metadata only, not peer authentication.
    pub(crate) fn validate_metadata(&self) -> io::Result<()> {
        validate_pipe_metadata(self.0.as_handle())
    }

    /// Borrowed for future unsafe IO only; ownership stays with the endpoint.
    pub(crate) fn borrowed_handle(&self) -> BorrowedHandle<'_> { self.0.as_handle() }
}

#[cfg(test)]
mod tests;
