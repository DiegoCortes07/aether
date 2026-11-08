//! Inert Windows identity/descriptor primitives. No pipe or peer authentication.
use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null_mut, read};

// Native TOKEN_USER contains SID_AND_ATTRIBUTES; repr(C) supplies pointer alignment
// and trailing padding on both Win32 and Win64. BOOL/DWORD are 32-bit, WCHAR 16-bit.
#[repr(C)]
struct TokenUser { sid: *mut c_void, attributes: u32 }

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn LocalFree(memory: *mut c_void) -> *mut c_void;
}
#[link(name = "advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
    fn GetTokenInformation(token: *mut c_void, class: u32, buffer: *mut c_void,
        size: u32, returned: *mut u32) -> i32;
    fn ConvertSidToStringSidW(sid: *const c_void, text: *mut *mut u16) -> i32;
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(text: *const u16,
        revision: u32, descriptor: *mut *mut c_void, size: *mut u32) -> i32;
}

// Only OS LocalAlloc outputs enter this private owner; never cloned or exported.
struct LocalAllocation(*mut c_void);
impl Drop for LocalAllocation {
    fn drop(&mut self) {
        if !self.0.is_null() { unsafe { LocalFree(self.0); } }
    }
}
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid Windows security metadata")
}
fn open_token(process: &OwnedHandle) -> io::Result<OwnedHandle> {
    let mut raw = null_mut();
    // TOKEN_QUERY only. Capture last error before any cleanup/API call.
    if unsafe { OpenProcessToken(process.as_raw_handle(), 8, &mut raw) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if raw.is_null() { return Err(invalid()); }
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}
fn user_sid(token: &OwnedHandle) -> io::Result<String> {
    let mut needed = 0;
    let result = unsafe { GetTokenInformation(token.as_raw_handle(), 1, null_mut(), 0, &mut needed) };
    let error = io::Error::last_os_error();
    if result != 0 || error.raw_os_error() != Some(122) { return Err(error); }
    // Bound allocations even though this is trusted OS output. usize storage is
    // aligned for TOKEN_USER; never reinterpret a byte-aligned Vec<u8>.
    let size = needed as usize;
    if !(std::mem::size_of::<TokenUser>()..=65536).contains(&size) { return Err(invalid()); }
    let mut buffer = vec![0usize; size.div_ceil(std::mem::size_of::<usize>())];
    let mut returned = 0;
    if unsafe { GetTokenInformation(token.as_raw_handle(), 1, buffer.as_mut_ptr().cast(),
        needed, &mut returned) } == 0 { return Err(io::Error::last_os_error()); }
    let used = returned as usize;
    if used < std::mem::size_of::<TokenUser>() || used > size { return Err(invalid()); }
    let sid = unsafe { read(buffer.as_ptr().cast::<TokenUser>()).sid };
    let start = buffer.as_ptr() as usize;
    let end = start.checked_add(used).ok_or_else(invalid)?;
    let address = sid as usize;
    // SID header is eight bytes; subauthority count at byte 1 sizes the rest.
    // Check range before dereferencing OS pointers; buffer remains alive through conversion.
    if address < start || address.checked_add(8).filter(|n| *n <= end).is_none() {
        return Err(invalid());
    }
    let count = unsafe { *sid.cast::<u8>().add(1) } as usize;
    if count > 15 || address.checked_add(8 + 4 * count).filter(|n| *n <= end).is_none() {
        return Err(invalid());
    }
    let mut raw = null_mut();
    let result = unsafe { ConvertSidToStringSidW(sid, &mut raw) };
    let error = io::Error::last_os_error();
    let text = LocalAllocation(raw.cast());
    if result == 0 { return Err(error); }
    if text.0.is_null() { return Err(invalid()); }
    // Successful OS conversion guarantees a NUL-terminated canonical SID string.
    // Maximum SID: 15 DWORD subauthorities plus a 48-bit authority (<184 WCHARs).
    let mut length = 0;
    while length < 184 && unsafe { *raw.add(length) } != 0 { length += 1; }
    if length == 184 { return Err(invalid()); }
    String::from_utf16(unsafe { std::slice::from_raw_parts(raw, length) }).map_err(|_| invalid())
}

/// A user-identity snapshot, not proof of a pipe peer or process liveness.
/// Keeps a real process handle alive to avoid rebinding this query to a reused PID.
/// Token handles are closed immediately after querying. No Debug/SID/token export.
pub(crate) struct ProcessIdentity {
    _process: OwnedHandle,
    sid: String,
}
impl ProcessIdentity {
    pub(crate) fn current() -> io::Result<Self> { Self::query(std::process::id()) }

    pub(crate) fn query(pid: u32) -> io::Result<Self> {
        // PROCESS_QUERY_LIMITED_INFORMATION; real non-inheritable handle, not pseudo handle.
        let raw = unsafe { OpenProcess(0x1000, 0, pid) };
        if raw.is_null() { return Err(io::Error::last_os_error()); }
        let process = unsafe { OwnedHandle::from_raw_handle(raw) };
        let sid = user_sid(&open_token(&process)?)?;
        Ok(Self { _process: process, sid })
    }

    pub(crate) fn same_user(&self, other: &Self) -> bool { self.sid == other.sid }
}

// FILE_READ_DATA (1), FILE_WRITE_DATA (2), FILE_CREATE_PIPE_INSTANCE (4),
// FILE_READ_ATTRIBUTES (0x80), READ_CONTROL (0x20000), SYNCHRONIZE (0x100000).
// Deliberately allow future multiple instances; no generic mapping, EA/write-
// attributes, WRITE_DAC, WRITE_OWNER or broad-group grant.
pub(crate) const PIPE_ACCESS_MASK: u32 = 0x0012_0087;

/// An owned protected, self-relative descriptor; creation alone enforces nothing.
pub(crate) struct PrivatePipeDescriptor(LocalAllocation);
impl PrivatePipeDescriptor {
    pub(crate) fn current_user() -> io::Result<Self> {
        let identity = ProcessIdentity::current()?;
        let text: Vec<u16> = format!("D:P(A;;0x{PIPE_ACCESS_MASK:08x};;;{})\0", identity.sid)
            .encode_utf16().collect();
        let mut allocation = LocalAllocation(null_mut());
        let mut size = 0;
        let result = unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(
            text.as_ptr(), 1, &mut allocation.0, &mut size) };
        if result == 0 { return Err(io::Error::last_os_error()); }
        if allocation.0.is_null() || size == 0 { return Err(invalid()); }
        Ok(Self(allocation))
    }

    /// Borrowed only while `self` lives. Future unsafe CreateNamedPipe callers must
    /// keep this owner alive throughout the call; must not free/mutate the pointer.
    pub(crate) fn as_ptr(&self) -> *const c_void { self.0.0.cast_const() }
}

#[cfg(test)]
mod tests;
