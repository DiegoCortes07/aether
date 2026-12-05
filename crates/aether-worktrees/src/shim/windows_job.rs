//! The job handle stays open until process exit so premature termination kills the payload tree.
use std::{
    ffi::c_void,
    io, mem,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
    ptr,
};

const EXTENDED_LIMITS: i32 = 9;
const KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;

#[repr(C)]
struct BasicLimits {
    per_process_time: i64,
    per_job_time: i64,
    flags: u32,
    min_working_set: usize,
    max_working_set: usize,
    active_process_limit: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
}

#[repr(C)]
struct ExtendedLimits {
    basic: BasicLimits,
    io_counters: [u64; 6],
    memory_limits_and_peaks: [usize; 4],
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> RawHandle;
    fn SetInformationJobObject(job: RawHandle, class: i32, info: *const c_void, len: u32) -> i32;
    fn GetCurrentProcess() -> RawHandle;
    fn AssignProcessToJobObject(job: RawHandle, process: RawHandle) -> i32;
}

pub(super) struct ProcessJob(RawHandle);

pub(super) fn join() -> io::Result<ProcessJob> {
    // SAFETY: null attributes/name create an unnamed, non-inheritable handle.
    unsafe {
        let raw = CreateJobObjectW(ptr::null(), ptr::null());
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let handle = OwnedHandle::from_raw_handle(raw);
        set_limits(handle.as_raw_handle(), KILL_ON_JOB_CLOSE)?;
        if AssignProcessToJobObject(handle.as_raw_handle(), GetCurrentProcess()) == 0 {
            return Err(io::Error::last_os_error());
        }
        // After assignment the OS, not a destructor, must close the handle at
        // process termination. Descendants inherit membership, not the handle.
        mem::forget(handle);
        Ok(ProcessJob(raw))
    }
}

impl ProcessJob {
    pub(super) fn disarm(self) -> io::Result<()> {
        set_limits(self.0, 0)
    }
}

fn set_limits(job: RawHandle, flags: u32) -> io::Result<()> {
    // SAFETY: callers hold a live job handle. The buffer has the Windows layout
    // for this class, and all fields are integers that may be zero-initialized.
    unsafe {
        let mut limits: ExtendedLimits = mem::zeroed();
        limits.basic.flags = flags;
        if SetInformationJobObject(job, EXTENDED_LIMITS, ptr::from_ref(&limits).cast(), mem::size_of_val(&limits) as u32) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}
