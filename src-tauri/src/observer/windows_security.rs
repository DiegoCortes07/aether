//! Inert Windows identity/descriptor primitives. No pipe or peer authentication.
use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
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
    fn GetKernelObjectSecurity(handle: *mut c_void, information: u32,
        descriptor: *mut c_void, size: u32, needed: *mut u32) -> i32;
    fn GetSecurityDescriptorOwner(sd: *const c_void, owner: *mut *mut c_void,
        defaulted: *mut i32) -> i32;
    fn GetSecurityDescriptorDacl(sd: *const c_void, present: *mut i32,
        acl: *mut *mut c_void, defaulted: *mut i32) -> i32;
    fn GetSecurityDescriptorControl(sd: *const c_void, control: *mut u16,
        revision: *mut u32) -> i32;
    fn GetAce(acl: *const c_void, index: u32, ace: *mut *mut c_void) -> i32;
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
    sid_string(sid)
}

// Caller guarantees `sid` is a valid, readable SID for the duration of the call.
fn sid_string(sid: *const c_void) -> io::Result<String> {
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

/// Create (never adopt) a directory whose children inherit only the caller's
/// access. Applying permissions *after* creation would expose the first file.
pub(crate) fn create_private_directory(path: &std::path::Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[repr(C)]
    struct Attributes { size: u32, descriptor: *mut c_void, inherit_handle: i32 }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateDirectoryW(path: *const u16, attributes: *const Attributes) -> i32;
    }

    let mut path: Vec<u16> = path.as_os_str().encode_wide().collect();
    if path.contains(&0) { return Err(invalid()); }
    path.push(0);
    let sid = ProcessIdentity::current()?.sid;
    // Protected DACL. Object and container inheritance, full file access.
    let text: Vec<u16> = format!("O:{sid}D:P(A;OICI;FA;;;{sid})\0").encode_utf16().collect();
    let mut descriptor = LocalAllocation(null_mut());
    // SAFETY: the SDDL is terminated and the owned allocation outlives
    // CreateDirectoryW. No handle or ownership is passed to a child.
    if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(
        text.as_ptr(), 1, &mut descriptor.0, null_mut()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if descriptor.0.is_null() { return Err(invalid()); }
    let attributes = Attributes {
        size: std::mem::size_of::<Attributes>() as u32, descriptor: descriptor.0, inherit_handle: 0,
    };
    if unsafe { CreateDirectoryW(path.as_ptr(), &attributes) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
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
        let text: Vec<u16> = format!("O:{}D:P(A;;0x{PIPE_ACCESS_MASK:08x};;;{})\0", identity.sid, identity.sid)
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

fn denied() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "observer pipe security rejected")
}

/// Query the live kernel object's owner/DACL and require exactly the private policy:
/// current-user owner, protected non-null DACL, one non-inherited allow ACE for the
/// current user with `PIPE_ACCESS_MASK`. Metadata only: not peer or liveness proof.
/// Native query failures propagate (fail closed); policy mismatches are static.
pub(crate) fn validate_pipe_metadata(pipe: BorrowedHandle<'_>) -> io::Result<()> {
    const OWNER_DACL: u32 = 1 | 4; // OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION
    let me = ProcessIdentity::current()?;
    let mut needed = 0;
    let result = unsafe { GetKernelObjectSecurity(pipe.as_raw_handle(), OWNER_DACL,
        null_mut(), 0, &mut needed) };
    let error = io::Error::last_os_error();
    if result != 0 || error.raw_os_error() != Some(122) { return Err(error); }
    let size = needed as usize;
    if !(20..=65536).contains(&size) { return Err(denied()); }
    // usize storage keeps the descriptor/ACL pointer-aligned.
    let mut buffer = vec![0usize; size.div_ceil(std::mem::size_of::<usize>())];
    if unsafe { GetKernelObjectSecurity(pipe.as_raw_handle(), OWNER_DACL,
        buffer.as_mut_ptr().cast(), needed, &mut needed) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let sd = buffer.as_ptr().cast::<c_void>();
    let (start, end) = (buffer.as_ptr() as usize, buffer.as_ptr() as usize + size);
    let inside = |address: usize, len: usize|
        address >= start && address.checked_add(len).is_some_and(|n| n <= end);
    let (mut control, mut revision) = (0u16, 0u32);
    if unsafe { GetSecurityDescriptorControl(sd, &mut control, &mut revision) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if control & 0x1000 == 0 { return Err(denied()); } // SE_DACL_PROTECTED
    let (mut owner, mut owner_defaulted) = (null_mut(), 0);
    if unsafe { GetSecurityDescriptorOwner(sd, &mut owner, &mut owner_defaulted) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if owner.is_null() || !inside(owner as usize, 8) { return Err(denied()); }
    let owner_count = unsafe { *owner.cast::<u8>().add(1) } as usize;
    if owner_count > 15 || !inside(owner as usize, 8 + 4 * owner_count) { return Err(denied()); }
    if sid_string(owner)? != me.sid { return Err(denied()); }
    let (mut present, mut acl, mut acl_defaulted) = (0, null_mut(), 0);
    if unsafe { GetSecurityDescriptorDacl(sd, &mut present, &mut acl, &mut acl_defaulted) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // ACL header: revision/u8, reserved/u8, size/u16, ace count/u16, reserved/u16.
    if present == 0 || acl.is_null() || !inside(acl as usize, 8) { return Err(denied()); }
    if unsafe { std::ptr::read_unaligned(acl.cast::<u8>().add(4).cast::<u16>()) } != 1 { return Err(denied()); }
    let mut ace = null_mut();
    if unsafe { GetAce(acl, 0, &mut ace) } == 0 { return Err(io::Error::last_os_error()); }
    // ACCESS_ALLOWED_ACE: type/u8, flags/u8, size/u16, mask/u32, SID at byte 8.
    if ace.is_null() || !inside(ace as usize, 16) { return Err(denied()); }
    let bytes = ace.cast::<u8>();
    let ace_size = unsafe { std::ptr::read_unaligned(bytes.add(2).cast::<u16>()) } as usize;
    if ace_size < 16 || !inside(ace as usize, ace_size) { return Err(denied()); }
    let sid_count = unsafe { *bytes.add(9) } as usize;
    if sid_count > 15 || 8 + 8 + 4 * sid_count > ace_size { return Err(denied()); }
    if unsafe { *bytes } != 0 || unsafe { *bytes.add(1) } != 0
        || unsafe { std::ptr::read_unaligned(bytes.add(4).cast::<u32>()) } != PIPE_ACCESS_MASK { return Err(denied()); }
    if sid_string(unsafe { bytes.add(8) }.cast())? != me.sid { return Err(denied()); }
    Ok(())
}

#[cfg(test)]
mod tests;
