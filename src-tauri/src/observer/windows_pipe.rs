//! Local pipe endpoint plus an owned overlapped stream with per-operation deadlines.
//!
//! No worker or discovery. Owner/DACL metadata is not peer authentication; `PipeStream::
//! verify_peer_user` adds the OS-backed process-user check. Same-user processes remain trusted.
//!
//! Creates only the first instance of `\\.\pipe\aether-observer-<label>` and checks the
//! live handle's owner/DACL metadata. The label is injected: 1..=96 ASCII alphanumeric
//! or `-` characters (so the full name stays far below the 256-character pipe limit).
use super::windows_security::{PrivatePipeDescriptor, ProcessIdentity, validate_pipe_metadata, PIPE_ACCESS_MASK};
use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::{mpsc::RecvTimeoutError, Arc};
use std::time::{Duration, Instant};
use std::{ffi::c_void, io, io::{Read, Write}, ptr::null_mut};

#[repr(C)]
pub(super) struct SecurityAttributes { length: u32, descriptor: *mut c_void, inherit: i32 }
#[link(name = "kernel32")]
unsafe extern "system" {
    pub(super) fn CreateNamedPipeW(name: *const u16, open_mode: u32, pipe_mode: u32,
        instances: u32, out_size: u32, in_size: u32, timeout: u32,
        attributes: *mut SecurityAttributes) -> *mut c_void;
    fn CreateEventW(attributes: *mut SecurityAttributes, manual: i32, initial: i32,
        name: *const u16) -> *mut c_void;
    fn ResetEvent(event: *mut c_void) -> i32;
    fn CreateFileW(name: *const u16, access: u32, share: u32, attributes: *mut c_void,
        disposition: u32, flags: u32, template: *mut c_void) -> *mut c_void;
    fn ConnectNamedPipe(pipe: *mut c_void, overlapped: *mut Overlapped) -> i32;
    fn ReadFile(file: *mut c_void, buffer: *mut u8, len: u32, done: *mut u32,
        overlapped: *mut Overlapped) -> i32;
    fn WriteFile(file: *mut c_void, buffer: *const u8, len: u32, done: *mut u32,
        overlapped: *mut Overlapped) -> i32;
    fn GetOverlappedResultEx(file: *mut c_void, overlapped: *mut Overlapped, done: *mut u32,
        millis: u32, alertable: i32) -> i32;
    fn GetOverlappedResult(file: *mut c_void, overlapped: *mut Overlapped, done: *mut u32,
        wait: i32) -> i32;
    fn CancelIoEx(file: *mut c_void, overlapped: *mut Overlapped) -> i32;
    fn DisconnectNamedPipe(pipe: *mut c_void) -> i32;
    fn FlushFileBuffers(file: *mut c_void) -> i32;
    fn GetCurrentProcess() -> *mut c_void;
    fn DuplicateHandle(source_process: *mut c_void, source: *mut c_void, target_process: *mut c_void,
        target: *mut *mut c_void, access: u32, inherit: i32, options: u32) -> i32;
    fn WaitNamedPipeW(name: *const u16, millis: u32) -> i32;
    // Valid only for a named-pipe instance handle of the matching end.
    fn GetNamedPipeClientProcessId(pipe: *mut c_void, pid: *mut u32) -> i32;
    fn GetNamedPipeServerProcessId(pipe: *mut c_void, pid: *mut u32) -> i32;
}
#[repr(C)]
struct UnicodeString { length: u16, maximum_length: u16, buffer: *mut u16 }
#[repr(C)]
struct ObjectAttributes {
    length: u32,
    root_directory: *mut c_void,
    object_name: *mut UnicodeString,
    attributes: u32,
    security_descriptor: *mut c_void,
    security_quality_of_service: *mut c_void,
}
#[repr(C)]
struct IoStatusBlock { status_or_pointer: usize, information: usize }
#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtCreateNamedPipeFile(
        file_handle: *mut *mut c_void,
        desired_access: u32,
        object_attributes: *mut ObjectAttributes,
        io_status_block: *mut IoStatusBlock,
        share_access: u32,
        create_disposition: u32,
        create_options: u32,
        named_pipe_type: u32,
        read_mode: u32,
        completion_mode: u32,
        maximum_instances: u32,
        inbound_quota: u32,
        outbound_quota: u32,
        default_timeout: *const i64,
    ) -> i32;
    fn RtlNtStatusToDosError(status: i32) -> u32;
}
// Native OVERLAPPED layout (the offset union is unused for pipes).
#[repr(C)]
struct Overlapped { internal: usize, internal_high: usize, offset: u32, offset_high: u32, event: *mut c_void }
// DUPLEX | FIRST_PIPE_INSTANCE | OVERLAPPED; BYTE | READMODE_BYTE | WAIT | REJECT_REMOTE_CLIENTS.
const OPEN_MODE: u32 = 3 | 0x0008_0000 | 0x4000_0000;
const PIPE_MODE: u32 = 8;
const OBJ_CASE_INSENSITIVE: u32 = 0x0000_0040;
const INVALID_HANDLE: *mut c_void = -1isize as *mut c_void;
const MAX_LABEL: usize = 96;
const PREFIX: &str = "\\\\.\\pipe\\aether-observer-";
const NT_PREFIX: &str = "\\??\\pipe\\aether-observer-";
/// Default per-operation (and connect) deadline; callers pass the value they want.
pub(crate) const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);
const BUFFER: usize = 65536;
// Win32 error codes: BROKEN_PIPE, PIPE_NOT_CONNECTED, PIPE_CONNECTED, IO_PENDING, PIPE_BUSY,
// WAIT_TIMEOUT, IO_INCOMPLETE.
const BROKEN: i32 = 109;
const NOT_CONNECTED: i32 = 233;
const CONNECTED: i32 = 535;
const PENDING: i32 = 997;
const BUSY: i32 = 231;
const TIMEOUT: i32 = 258;
const INCOMPLETE: i32 = 996;

/// Label validation (before any OS call) and the NUL-terminated wide pipe name.
fn pipe_name(label: &str) -> io::Result<Vec<u16>> {
    if label.is_empty() || label.len() > MAX_LABEL
        || !label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid observer pipe label"));
    }
    Ok(PREFIX.encode_utf16().chain(label.encode_utf16()).chain(Some(0)).collect())
}

fn timed_out() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "observer pipe operation timed out")
}

fn create_manual_event() -> io::Result<OwnedHandle> {
    let event = unsafe { CreateEventW(null_mut(), 1, 0, std::ptr::null()) };
    if event.is_null() { return Err(io::Error::last_os_error()); }
    Ok(unsafe { OwnedHandle::from_raw_handle(event) })
}

/// Runs one overlapped operation to completion or deadline; nothing is pending on return.
/// The caller owns a reusable manual-reset `event` that is reset before each operation and
/// never shared concurrently. On any wait failure (deadline included) the operation is cancelled
/// with `CancelIoEx` and drained with `GetOverlappedResult(wait)` before the stack `Overlapped`
/// leaves scope. A cancel that loses the race to a successful completion keeps that result: the
/// bytes were already moved, so reporting `TimedOut` would silently drop read data or misreport a
/// delivered write. `Ok` is the byte count; other errors carry the OS code only.
///
/// # Safety
/// `handle` must be a valid overlapped-opened handle, `event` must be a manual-reset event not
/// concurrently used by another overlapped operation, and `start` must begin IO only on the given
/// OVERLAPPED, referencing only memory that outlives this call.
unsafe fn run_overlapped(handle: *mut c_void, event: &OwnedHandle, timeout: Duration,
    start: impl FnOnce(*mut Overlapped) -> i32) -> io::Result<u32> {
    if unsafe { ResetEvent(event.as_raw_handle()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut overlapped = Overlapped { internal: 0, internal_high: 0, offset: 0,
        offset_high: 0, event: event.as_raw_handle() };
    let pointer: *mut Overlapped = &mut overlapped;
    if start(pointer) == 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(PENDING) { return Err(error); }
    }
    let (mut done, millis) = (0u32, timeout.as_millis().min(0xFFFF_FFFE) as u32);
    if unsafe { GetOverlappedResultEx(handle, pointer, &mut done, millis, 0) } != 0 {
        return Ok(done);
    }
    let error = io::Error::last_os_error();
    // Completed-with-error operations make both calls below immediate no-ops.
    let completed = unsafe { CancelIoEx(handle, pointer); GetOverlappedResult(handle, pointer, &mut done, 1) };
    if completed != 0 && matches!(error.raw_os_error(), Some(TIMEOUT | INCOMPLETE)) {
        return Ok(done); // Cancel lost the race: the operation finished successfully.
    }
    match error.raw_os_error() {
        Some(TIMEOUT | INCOMPLETE) => Err(timed_out()),
        _ => Err(error),
    }
}

/// An owned, connected pipe end with one deadline applied to every read/write. All kernel
/// IO targets stream-owned buffers, never the caller's; data is copied after completion.
/// Separate read-ahead and write buffers allow header+payload framing to complete in a single
/// `ReadFile` without corrupting buffered reads on interleaved writes, and a reusable manual-reset
/// event avoids per-IO `CreateEventW`/`CloseHandle` churn.
/// A server stream also holds a lease on its endpoint, so the endpoint can tell the connection
/// is still alive.
pub(crate) struct PipeStream {
    handle: OwnedHandle,
    role: Role,
    timeout: Duration,
    event: OwnedHandle,
    read_buf: Box<[u8]>,
    read_pos: usize,
    read_len: usize,
    write_buf: Box<[u8]>,
    _lease: Option<Arc<()>>,
}

/// Which end of the pipe this stream is; selects the peer-PID query.
#[derive(Clone, Copy)]
enum Role { Server, Client }

impl PipeStream {
    fn try_new(handle: OwnedHandle, role: Role, timeout: Duration) -> io::Result<Self> {
        let event = create_manual_event()?;
        Ok(Self {
            handle,
            role,
            timeout,
            event,
            read_buf: vec![0; BUFFER].into_boxed_slice(),
            read_pos: 0,
            read_len: 0,
            write_buf: vec![0; BUFFER].into_boxed_slice(),
            _lease: None,
        })
    }

    #[cfg(test)]
    fn new(handle: OwnedHandle, role: Role, timeout: Duration) -> Self {
        Self::try_new(handle, role, timeout).expect("create pipe event")
    }

    /// The deadline of each read and write from here on.
    pub(crate) fn set_timeout(&mut self, timeout: Duration) { self.timeout = timeout; }

    /// The process at the other end, as the kernel recorded it when it connected.
    pub(crate) fn peer_pid(&self) -> io::Result<u32> {
        let (raw, mut pid) = (self.handle.as_raw_handle(), 0u32);
        let ok = unsafe { match self.role {
            Role::Server => GetNamedPipeClientProcessId(raw, &mut pid),
            Role::Client => GetNamedPipeServerProcessId(raw, &mut pid),
        } };
        if ok == 0 || pid == 0 { return Err(io::Error::last_os_error()); }
        Ok(pid)
    }

    /// OS-backed peer check, meant for `Session::accept/connect`'s checker. Sequence: read the
    /// peer PID from the pipe, query that process (the identity retains a process handle),
    /// compare its user with ours, then re-read the PID and require it unchanged. The pipe
    /// records the peer PID at connect time, so the re-read almost always matches and does not
    /// detect PID reuse before `OpenProcess`. Any mismatch or OS failure is the static
    /// `PermissionDenied: observer peer rejected`; no PID, SID or user name is exposed. A peer
    /// that has disconnected is not guaranteed to be rejected (its recorded PID may still
    /// resolve to a live same-user process).
    ///
    /// The private DACL is the primary gate (only the current user may open the pipe). This is
    /// defense in depth: it does not make same-user processes untrusted, and PID-based
    /// identity keeps a residual reuse window. Cross-account peers are not tested.
    pub(crate) fn verify_peer_user(&self) -> io::Result<()> {
        let rejected = || io::Error::new(io::ErrorKind::PermissionDenied, "observer peer rejected");
        let pid = self.peer_pid().map_err(|_| rejected())?;
        let peer = ProcessIdentity::query(pid).map_err(|_| rejected())?;
        let me = ProcessIdentity::current().map_err(|_| rejected())?;
        if !peer.same_user(&me) || self.peer_pid().ok() != Some(pid) { return Err(rejected()); }
        Ok(())
    }

    /// Connects to `\\.\pipe\aether-observer-<label>` with identification-only impersonation
    /// and exactly the rights the private DACL grants (never GENERIC_WRITE, which implies
    /// WRITE_EA/WRITE_ATTRIBUTES). A busy pipe is waited on until the deadline; then the live
    /// handle's owner/DACL must match the private policy (squatting defense) or it is dropped
    /// with PermissionDenied. `timeout` is the connect deadline and the stream's IO deadline.
    /// Metadata only: the server process identity is not checked here.
    pub(crate) fn connect(label: &str, timeout: Duration) -> io::Result<Self> {
        let name = pipe_name(label)?;
        let deadline = Instant::now() + timeout;
        loop {
            // FILE_READ_DATA|FILE_WRITE_DATA|FILE_READ_ATTRIBUTES|READ_CONTROL|SYNCHRONIZE;
            // share 0, OPEN_EXISTING; OVERLAPPED|SQOS_PRESENT|SECURITY_IDENTIFICATION.
            let raw = unsafe { CreateFileW(name.as_ptr(), 0x0012_0083, 0, null_mut(), 3,
                0x4000_0000 | 0x0010_0000 | 0x0001_0000, null_mut()) };
            if raw != INVALID_HANDLE {
                if raw.is_null() { return Err(io::Error::other("invalid pipe handle")); }
                let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
                validate_pipe_metadata(handle.as_handle())?; // Drop closes on rejection.
                return Self::try_new(handle, Role::Client, timeout);
            }
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(BUSY) { return Err(error); }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() { return Err(timed_out()); }
            let millis = left.as_millis().clamp(1, 0xFFFF_FFFE) as u32;
            if unsafe { WaitNamedPipeW(name.as_ptr(), millis) } == 0 {
                let error = io::Error::last_os_error();
                if error.raw_os_error() != Some(TIMEOUT) { return Err(error); }
            }
        }
    }
}

impl Read for PipeStream {
    /// Broken/disconnected pipe is EOF (`Ok(0)`). A deadline yields `TimedOut`.
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() { return Ok(0); }
        if self.read_pos < self.read_len {
            let avail = self.read_len - self.read_pos;
            let n = out.len().min(avail);
            out[..n].copy_from_slice(&self.read_buf[self.read_pos..self.read_pos + n]);
            self.read_pos += n;
            if self.read_pos == self.read_len {
                self.read_pos = 0;
                self.read_len = 0;
            }
            return Ok(n);
        }
        let (handle, buffer) = (self.handle.as_raw_handle(), self.read_buf.as_mut_ptr());
        match unsafe { run_overlapped(handle, &self.event, self.timeout, |o|
            ReadFile(handle, buffer, BUFFER as u32, null_mut(), o)) } {
            Ok(done) => {
                let done = (done as usize).min(BUFFER);
                let n = out.len().min(done);
                out[..n].copy_from_slice(&self.read_buf[..n]);
                if n < done {
                    self.read_pos = n;
                    self.read_len = done;
                }
                Ok(n)
            }
            Err(error) if matches!(error.raw_os_error(), Some(BROKEN | NOT_CONNECTED)) => Ok(0),
            Err(error) => Err(error),
        }
    }
}

impl Write for PipeStream {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.is_empty() { return Ok(0); }
        let len = data.len().min(BUFFER);
        self.write_buf[..len].copy_from_slice(&data[..len]);
        let (handle, buffer) = (self.handle.as_raw_handle(), self.write_buf.as_ptr());
        let done = unsafe { run_overlapped(handle, &self.event, self.timeout, |o|
            WriteFile(handle, buffer, len as u32, null_mut(), o)) }?;
        Ok((done as usize).min(len))
    }
    /// No-op: writes are handed to the pipe buffer on completion.
    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}

/// Server endpoint of a private local pipe, owned for the endpoint's whole lifetime so the
/// name is never released between connections. Dropping the endpoint closes its listening
/// instance; the name disappears once every handle (including live server streams) is closed.
/// Not constructible from an arbitrary handle. `accept` hands out one leased connection at a
/// time on a duplicated handle (`reset` makes that instance listen again); `accept_concurrent`
/// hands out each connected instance directly and immediately provisions a new private
/// listening instance so multiple clients can stay connected concurrently.
pub(crate) struct LocalPipeEndpoint {
    nt_name: Vec<u16>,
    handle: OwnedHandle,
    event: OwnedHandle,
    lease: Arc<()>,
    timeout: Duration,
}

fn still_open() -> io::Error { io::Error::other("observer pipe connection still open") }

impl LocalPipeEndpoint {
    /// Opens a subsequent listening instance of an already-created pipe using `NtCreateNamedPipeFile`
    /// with the exact `PIPE_ACCESS_MASK` (Win32 `CreateNamedPipeW` internally requests EA/write-attr
    /// rights intentionally omitted from our private DACL) and `FILE_OPEN` (fail-closed: never
    /// creates a default-DACL pipe if the first instance disappeared).
    fn create_next_instance(&self) -> io::Result<OwnedHandle> {
        let chars = self.nt_name.len().saturating_sub(1);
        let length = u16::try_from(chars.saturating_mul(2))
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid observer pipe label"))?;
        let maximum_length = u16::try_from(self.nt_name.len().saturating_mul(2))
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid observer pipe label"))?;
        let mut unicode_name = UnicodeString {
            length,
            maximum_length,
            buffer: self.nt_name.as_ptr().cast_mut(),
        };
        let mut object_attributes = ObjectAttributes {
            length: std::mem::size_of::<ObjectAttributes>() as u32,
            root_directory: null_mut(),
            object_name: &mut unicode_name,
            attributes: OBJ_CASE_INSENSITIVE,
            security_descriptor: null_mut(),
            security_quality_of_service: null_mut(),
        };
        let mut io_status = IoStatusBlock { status_or_pointer: 0, information: 0 };
        let default_timeout: i64 = -500_000;
        let mut raw = null_mut();
        let status = unsafe {
            NtCreateNamedPipeFile(
                &mut raw,
                PIPE_ACCESS_MASK,
                &mut object_attributes,
                &mut io_status,
                3, // FILE_SHARE_READ | FILE_SHARE_WRITE
                1, // FILE_OPEN: fail closed if the first instance is gone
                0, // asynchronous (overlapped) IO
                2, // FILE_PIPE_BYTE_STREAM_TYPE | FILE_PIPE_REJECT_REMOTE_CLIENTS
                0, // FILE_PIPE_BYTE_STREAM_MODE
                0, // FILE_PIPE_QUEUE_OPERATION
                255,
                BUFFER as u32,
                BUFFER as u32,
                &default_timeout,
            )
        };
        if status != 0 {
            let dos = unsafe { RtlNtStatusToDosError(status) };
            return Err(io::Error::from_raw_os_error(dos as i32));
        }
        if raw.is_null() || raw == INVALID_HANDLE {
            return Err(io::Error::other("invalid pipe handle"));
        }
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        validate_pipe_metadata(handle.as_handle())?; // Drop closes the handle on rejection.
        Ok(handle)
    }

    /// Validates the label before any OS call, then refuses to return an endpoint
    /// whose actual owner/DACL does not match the private policy.
    pub(crate) fn create(label: &str) -> io::Result<Self> {
        let name = pipe_name(label)?;
        let nt_name: Vec<u16> = NT_PREFIX.encode_utf16().chain(label.encode_utf16()).chain(Some(0)).collect();
        // Must outlive CreateNamedPipeW; the OS copies the descriptor into the object.
        let descriptor = PrivatePipeDescriptor::current_user()?;
        let mut attributes = SecurityAttributes {
            length: std::mem::size_of::<SecurityAttributes>() as u32,
            descriptor: descriptor.as_ptr().cast_mut(),
            inherit: 0,
        };
        let raw = unsafe { CreateNamedPipeW(name.as_ptr(), OPEN_MODE, PIPE_MODE, 255,
            BUFFER as u32, BUFFER as u32, 0, &mut attributes) };
        if raw == INVALID_HANDLE { return Err(io::Error::last_os_error()); }
        if raw.is_null() { return Err(io::Error::other("invalid pipe handle")); }
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        let event = create_manual_event()?;
        let endpoint = Self { nt_name, handle, event, lease: Arc::new(()), timeout: DEFAULT_TIMEOUT };
        endpoint.validate_metadata()?; // Drop closes the handle on rejection.
        Ok(endpoint)
    }

    /// Re-query the actual handle's owner/DACL. Metadata only, not peer authentication.
    pub(crate) fn validate_metadata(&self) -> io::Result<()> {
        validate_pipe_metadata(self.handle.as_handle())
    }

    /// Waits for one client (overlapped `ConnectNamedPipe`, same deadline/cancel-drain as
    /// stream IO; `ERROR_PIPE_CONNECTED` is success) and returns the server stream, which owns
    /// a same-access, non-inheritable duplicate of the instance. The endpoint keeps the name.
    /// Errors: `TimedOut` leaves the instance listening (`reset` not needed; see the tests);
    /// any other error (e.g. a client that connected and left: `ERROR_NO_DATA`) needs `reset`.
    /// While a previous stream is alive the call fails and touches nothing. The owner/DACL
    /// invariant was checked at creation and is not weakened here.
    pub(crate) fn accept(&mut self, timeout: Duration) -> io::Result<PipeStream> {
        if Arc::strong_count(&self.lease) > 1 { return Err(still_open()); }
        let handle = self.handle.as_raw_handle();
        match unsafe { run_overlapped(handle, &self.event, timeout, |o| ConnectNamedPipe(handle, o)) } {
            Ok(_) => {}
            Err(error) if error.raw_os_error() == Some(CONNECTED) => {}
            Err(error) => return Err(error),
        }
        self.timeout = timeout;
        let (process, mut duplicate) = (unsafe { GetCurrentProcess() }, null_mut());
        // Same access (option 2), not inheritable.
        if unsafe { DuplicateHandle(process, handle, process, &mut duplicate, 0, 0, 2) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if duplicate.is_null() { return Err(io::Error::other("invalid pipe handle")); }
        let mut stream = PipeStream::try_new(unsafe { OwnedHandle::from_raw_handle(duplicate) },
            Role::Server, timeout)?;
        stream._lease = Some(Arc::clone(&self.lease));
        Ok(stream)
    }

    /// Waits for one client, immediately provisions a fresh private listening pipe instance on
    /// the same name (before handing away the connected handle so the name is never vacant), and
    /// returns an independently owned [`PipeStream`] with no endpoint lease. Subsequent clients
    /// connect immediately while earlier streams remain open. Still refuses mixing with a live
    /// leased [`accept`] stream.
    pub(crate) fn accept_concurrent(&mut self, timeout: Duration) -> io::Result<PipeStream> {
        if Arc::strong_count(&self.lease) > 1 { return Err(still_open()); }
        let handle = self.handle.as_raw_handle();
        match unsafe { run_overlapped(handle, &self.event, timeout, |o| ConnectNamedPipe(handle, o)) } {
            Ok(_) => {}
            Err(error) if error.raw_os_error() == Some(CONNECTED) => {}
            Err(error) => return Err(error),
        }
        self.timeout = timeout;
        let next = self.create_next_instance()?;
        let connected = std::mem::replace(&mut self.handle, next);
        PipeStream::try_new(connected, Role::Server, timeout)
    }

    /// Ends the current connection (`DisconnectNamedPipe`) so `accept` can listen again; the
    /// client sees a broken pipe. Fails, touching nothing, while the stream from `accept` is
    /// alive, so a disconnect can never race a live stream. Every stream operation drains its IO
    /// (`run_overlapped`) before returning, so a dropped stream leaves nothing pending. Disconnect
    /// discards bytes the client has not read yet, so first wait (best effort, at most the last
    /// accept deadline) for the client to read what the server wrote, then cancel that wait. The cancel
    /// is re-issued every 5 ms until the helper reports back: a single `CancelIoEx` can run before
    /// the helper has entered `FlushFileBuffers` (e.g. a zero deadline) and cancel nothing. Already
    /// disconnected (`ERROR_PIPE_NOT_CONNECTED`) counts as success, so `reset` is idempotent.
    pub(crate) fn reset(&mut self) -> io::Result<()> {
        if Arc::strong_count(&self.lease) > 1 { return Err(still_open()); }
        let raw = self.handle.as_raw_handle() as usize;
        let (done, finished) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(move || {
                unsafe { FlushFileBuffers(raw as *mut c_void) };
                let _ = done.send(());
            });
            if finished.recv_timeout(self.timeout).is_err() {
                while finished.recv_timeout(Duration::from_millis(5)) == Err(RecvTimeoutError::Timeout) {
                    unsafe { CancelIoEx(raw as *mut c_void, null_mut()) };
                }
            }
        });
        if unsafe { DisconnectNamedPipe(self.handle.as_raw_handle()) } == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(NOT_CONNECTED) { return Err(error); }
        }
        Ok(())
    }

    /// Borrowed for unsafe IO only (today the tests); ownership stays with the endpoint.
    #[cfg(test)]
    pub(crate) fn borrowed_handle(&self) -> std::os::windows::io::BorrowedHandle<'_> { self.handle.as_handle() }
}

#[cfg(test)]
mod tests;
