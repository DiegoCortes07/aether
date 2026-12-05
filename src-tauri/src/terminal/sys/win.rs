//! The few Win32 calls the terminal host needs, declared by hand to avoid a new crate:
//! job objects (kill a whole process tree), a named mutex (single host instance),
//! the system RNG (connection token), drive type checks and detached process creation.

#![allow(non_snake_case, clippy::upper_case_acronyms)]

use std::ffi::{c_void, OsStr};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::Path;

type HANDLE = *mut c_void;
type BOOL = i32;

const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: u32 = 9;
const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;
const ERROR_ALREADY_EXISTS: u32 = 183;
const ERROR_ACCESS_DENIED: u32 = 5;
const DRIVE_REMOTE: u32 = 4;
const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 2;

pub const DETACHED_PROCESS: u32 = 0x0000_0008;
pub const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
pub const CREATE_UNICODE_ENVIRONMENT: u32 = 0x0000_0400;
pub const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

#[repr(C)]
#[derive(Default)]
struct JOBOBJECT_BASIC_LIMIT_INFORMATION {
    PerProcessUserTimeLimit: i64,
    PerJobUserTimeLimit: i64,
    LimitFlags: u32,
    MinimumWorkingSetSize: usize,
    MaximumWorkingSetSize: usize,
    ActiveProcessLimit: u32,
    Affinity: usize,
    PriorityClass: u32,
    SchedulingClass: u32,
}

#[repr(C)]
#[derive(Default)]
struct IO_COUNTERS {
    counters: [u64; 6],
}

#[repr(C)]
#[derive(Default)]
struct JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
    BasicLimitInformation: JOBOBJECT_BASIC_LIMIT_INFORMATION,
    IoInfo: IO_COUNTERS,
    ProcessMemoryLimit: usize,
    JobMemoryLimit: usize,
    PeakProcessMemoryUsed: usize,
    PeakJobMemoryUsed: usize,
}

#[repr(C)]
struct STARTUPINFOW {
    cb: u32,
    lpReserved: *mut u16,
    lpDesktop: *mut u16,
    lpTitle: *mut u16,
    dwX: u32,
    dwY: u32,
    dwXSize: u32,
    dwYSize: u32,
    dwXCountChars: u32,
    dwYCountChars: u32,
    dwFillAttribute: u32,
    dwFlags: u32,
    wShowWindow: u16,
    cbReserved2: u16,
    lpReserved2: *mut u8,
    hStdInput: HANDLE,
    hStdOutput: HANDLE,
    hStdError: HANDLE,
}

#[repr(C)]
struct PROCESS_INFORMATION {
    hProcess: HANDLE,
    hThread: HANDLE,
    dwProcessId: u32,
    dwThreadId: u32,
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateJobObjectW(attributes: *mut c_void, name: *const u16) -> HANDLE;
    // Same signature as the declaration in opencode_process.rs (rustc compares them).
    fn SetInformationJobObject(job: HANDLE, class: u32, info: *const c_void, len: u32) -> BOOL;
    fn AssignProcessToJobObject(job: HANDLE, process: HANDLE) -> BOOL;
    fn TerminateJobObject(job: HANDLE, exit_code: u32) -> BOOL;
    fn CloseHandle(handle: HANDLE) -> BOOL;
    fn CreateMutexW(attributes: *mut c_void, initial_owner: BOOL, name: *const u16) -> HANDLE;
    fn GetLastError() -> u32;
    fn GetCurrentProcess() -> HANDLE;
    fn SetPriorityClass(process: HANDLE, class: u32) -> BOOL;
    fn GetDriveTypeW(root: *const u16) -> u32;
    fn CreateProcessW(
        application: *const u16,
        command_line: *mut u16,
        process_attributes: *mut c_void,
        thread_attributes: *mut c_void,
        inherit_handles: BOOL,
        flags: u32,
        environment: *mut c_void,
        current_directory: *const u16,
        startup: *mut STARTUPINFOW,
        info: *mut PROCESS_INFORMATION,
    ) -> BOOL;
}

#[link(name = "bcrypt")]
extern "system" {
    fn BCryptGenRandom(algorithm: *mut c_void, buffer: *mut u8, len: u32, flags: u32) -> i32;
}

/// ConPTY supplies no priority creation flag, so its programs inherit the host's class at creation.
/// `normal` sets Normal explicitly: a host started by a below-normal parent would otherwise inherit
/// that class and pass it on, ignoring the normal-priority opt-out.
pub(crate) fn set_pty_host_priority(normal: bool) -> io::Result<()> {
    const NORMAL_PRIORITY_CLASS: u32 = 0x0000_0020;
    const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
    let class = if normal { NORMAL_PRIORITY_CLASS } else { BELOW_NORMAL_PRIORITY_CLASS };
    if unsafe { SetPriorityClass(GetCurrentProcess(), class) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// A job object that kills every process in it when it is terminated or closed.
pub struct Job(HANDLE);

// The handle is only used through thread-safe kernel calls.
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

impl Job {
    pub fn new() -> io::Result<Job> {
        unsafe {
            let handle = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Job(handle);
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                handle,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                &info as *const _ as *const c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(job)
        }
    }

    /// `process` must be a live process handle owned by the caller.
    pub fn assign(&self, process: std::os::windows::io::RawHandle) -> io::Result<()> {
        if unsafe { AssignProcessToJobObject(self.0, process as HANDLE) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub fn terminate(&self, code: u32) -> io::Result<()> {
        if unsafe { TerminateJobObject(self.0, code) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// Held for the life of the host; a second host for the same base dir sees it taken.
pub struct InstanceLock(HANDLE);

unsafe impl Send for InstanceLock {}

impl InstanceLock {
    /// `Ok(None)` when another process already holds the lock.
    pub fn acquire(name: &str) -> io::Result<Option<InstanceLock>> {
        let name = wide(OsStr::new(name));
        unsafe {
            let handle = CreateMutexW(std::ptr::null_mut(), 0, name.as_ptr());
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                CloseHandle(handle);
                return Ok(None);
            }
            Ok(Some(InstanceLock(handle)))
        }
    }
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

pub fn random_bytes(buf: &mut [u8]) -> io::Result<()> {
    let status = unsafe { BCryptGenRandom(std::ptr::null_mut(), buf.as_mut_ptr(), buf.len() as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if status != 0 {
        return Err(io::Error::new(io::ErrorKind::Other, "system random generator failed"));
    }
    Ok(())
}

/// True for a mapped network drive letter.
pub fn is_remote_drive(letter: char) -> bool {
    let root = wide(OsStr::new(&format!("{letter}:\\")));
    unsafe { GetDriveTypeW(root.as_ptr()) == DRIVE_REMOTE }
}

fn quote_arg(arg: &OsStr, out: &mut Vec<u16>) {
    let a: Vec<u16> = arg.encode_wide().collect();
    let needs = a.is_empty() || a.iter().any(|&c| c == b' ' as u16 || c == b'\t' as u16 || c == b'"' as u16);
    if !needs {
        out.extend(a);
        return;
    }
    out.push(b'"' as u16);
    let mut backslashes = 0;
    for c in a {
        if c == b'\\' as u16 {
            backslashes += 1;
            continue;
        }
        let n = if c == b'"' as u16 { backslashes * 2 + 1 } else { backslashes };
        out.extend(std::iter::repeat(b'\\' as u16).take(n));
        out.push(c);
        backslashes = 0;
    }
    out.extend(std::iter::repeat(b'\\' as u16).take(backslashes * 2));
    out.push(b'"' as u16);
}

/// Starts `exe args` with no inherited handles and no console, outside Radar's job
/// when Windows allows it. `env` replaces the environment block; returns the pid.
pub fn spawn_detached(exe: &Path, args: &[&OsStr], env: &[(String, String)], cwd: &Path) -> io::Result<u32> {
    spawn_detached_with_handle(exe, args, env, cwd).map(|(pid, _handle)| pid)
}

/// Like `spawn_detached`, but keeps the process handle (all access, so it can be waited on and its
/// exit code read) instead of closing it; dropping the handle closes it and never affects the process.
pub(crate) fn spawn_detached_with_handle(exe: &Path, args: &[&OsStr], env: &[(String, String)], cwd: &Path) -> io::Result<(u32, OwnedHandle)> {
    let app = wide(exe.as_os_str());
    let mut cmdline = Vec::new();
    quote_arg(exe.as_os_str(), &mut cmdline);
    for arg in args {
        cmdline.push(b' ' as u16);
        quote_arg(arg, &mut cmdline);
    }
    cmdline.push(0);
    let mut sorted: Vec<&(String, String)> = env.iter().collect();
    sorted.sort_by_key(|(k, _)| k.to_uppercase());
    let mut block: Vec<u16> = Vec::new();
    for (k, v) in sorted {
        block.extend(OsStr::new(&format!("{k}={v}")).encode_wide());
        block.push(0);
    }
    block.push(0);
    if env.is_empty() {
        block.push(0);
    }
    let dir = wide(cwd.as_os_str());
    let base = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_UNICODE_ENVIRONMENT;
    let mut attempt = |flags: u32| -> Result<(u32, OwnedHandle), u32> {
        let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
        si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        let mut line = cmdline.clone();
        let ok = unsafe {
            CreateProcessW(
                app.as_ptr(),
                line.as_mut_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
                flags,
                block.as_mut_ptr() as *mut c_void,
                dir.as_ptr(),
                &mut si,
                &mut pi,
            )
        };
        if ok == 0 {
            return Err(unsafe { GetLastError() });
        }
        unsafe { CloseHandle(pi.hThread) };
        Ok((pi.dwProcessId, unsafe { OwnedHandle::from_raw_handle(pi.hProcess) }))
    };
    match attempt(base | CREATE_BREAKAWAY_FROM_JOB) {
        Ok(started) => Ok(started),
        // The job Radar runs in may forbid breakaway; the host then shares its fate.
        Err(ERROR_ACCESS_DENIED) => attempt(base).map_err(|e| io::Error::from_raw_os_error(e as i32)),
        Err(e) => Err(io::Error::from_raw_os_error(e as i32)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_info_struct_matches_the_win32_size() {
        // sizeof(JOBOBJECT_EXTENDED_LIMIT_INFORMATION) is 144 on x64 and 112 on x86.
        let expected = if cfg!(target_pointer_width = "64") { 144 } else { 112 };
        assert_eq!(std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>(), expected);
    }

    #[test]
    fn random_bytes_are_not_constant() {
        let (mut a, mut b) = ([0u8; 32], [0u8; 32]);
        random_bytes(&mut a).unwrap();
        random_bytes(&mut b).unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn arguments_are_quoted_like_the_crt_expects() {
        let mut out = Vec::new();
        for arg in ["plain", "with space", "q\"uote", "trail\\", "sp ace\\"] {
            out.push(b'|' as u16);
            quote_arg(OsStr::new(arg), &mut out);
        }
        assert_eq!(String::from_utf16(&out).unwrap(), "|plain|\"with space\"|\"q\\\"uote\"|trail\\|\"sp ace\\\\\"");
    }

    #[test]
    fn instance_lock_is_exclusive() {
        let name = format!("Local\\agent-radar-test-lock-{}", uuid::Uuid::new_v4());
        let first = InstanceLock::acquire(&name).unwrap();
        assert!(first.is_some());
        assert!(InstanceLock::acquire(&name).unwrap().is_none());
        drop(first);
        assert!(InstanceLock::acquire(&name).unwrap().is_some());
    }
}
