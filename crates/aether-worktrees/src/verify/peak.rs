//! Per-step process-tree peak measurements from the already requested runner.
//! Unsupported or failed accounting is explicit; it is never replaced by RSS or zero.

use std::process::{Child, Command};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryPeak {
    /// Exact Windows Job Object `PeakJobMemoryUsed`, in bytes.
    Measured(u64),
    /// The host supports measurement, but this run did not yield trustworthy accounting.
    Unknown(&'static str),
    /// This platform has no safe child-tree collector in this implementation.
    Unsupported(&'static str),
}

pub(super) struct Monitor {
    #[cfg(windows)]
    job: Option<std::os::windows::io::OwnedHandle>,
    fallback: MemoryPeak,
}

impl Monitor {
    pub(super) fn sample(&self) -> MemoryPeak {
        #[cfg(windows)]
        if let Some(job) = &self.job {
            use std::os::windows::io::AsRawHandle;
            if let Some(bytes) = windows::peak(job.as_raw_handle()) {
                return MemoryPeak::Measured(bytes);
            }
            return MemoryPeak::Unknown("windows_job_accounting_unavailable");
        }
        self.fallback
    }

    #[cfg(windows)]
    fn with_job(job: std::os::windows::io::OwnedHandle) -> Self {
        Self { job: Some(job), fallback: MemoryPeak::Unknown("windows_job_accounting_unavailable") }
    }

    #[cfg(windows)]
    fn unavailable(reason: &'static str) -> Self {
        Self {
            #[cfg(windows)]
            job: None,
            fallback: MemoryPeak::Unknown(reason),
        }
    }

    #[cfg(not(windows))]
    fn unsupported(reason: &'static str) -> Self {
        Self {
            #[cfg(windows)]
            job: None,
            fallback: MemoryPeak::Unsupported(reason),
        }
    }
}

pub(super) fn spawn(command: &mut Command) -> std::io::Result<(Child, Monitor)> {
    #[cfg(windows)]
    {
        return windows::spawn(command);
    }
    #[cfg(not(windows))]
    {
        let child = command.spawn()?;
        Ok((child, Monitor::unsupported("platform_process_tree_sampling_unavailable")))
    }
}

#[cfg(windows)]
mod windows {
    use super::Monitor;
    use std::{
        ffi::c_void,
        io,
        mem,
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
        os::windows::process::CommandExt,
        process::{Child, Command},
        ptr,
    };

    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: i32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
    const CREATE_SUSPENDED: u32 = 0x0000_0004;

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
    struct IoCounters {
        read_operations: u64,
        write_operations: u64,
        other_operations: u64,
        read_bytes: u64,
        write_bytes: u64,
        other_bytes: u64,
    }

    #[repr(C)]
    struct ExtendedLimits {
        basic: BasicLimits,
        io: IoCounters,
        process_memory: usize,
        job_memory: usize,
        peak_process_memory: usize,
        peak_job_memory: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> RawHandle;
        fn SetInformationJobObject(job: RawHandle, class: i32, info: *const c_void, len: u32) -> i32;
        fn QueryInformationJobObject(job: RawHandle, class: i32, info: *mut c_void, len: u32, returned: *mut u32) -> i32;
        fn AssignProcessToJobObject(job: RawHandle, process: RawHandle) -> i32;
    }
    #[link(name = "ntdll")]
    extern "system" { fn NtResumeProcess(process: RawHandle) -> i32; }

    pub(super) fn spawn(command: &mut Command) -> io::Result<(Child, Monitor)> {
        let raw = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if raw.is_null() {
            let child = command.spawn()?;
            return Ok((child, Monitor::unavailable("windows_job_unavailable")));
        }
        let job = unsafe { OwnedHandle::from_raw_handle(raw) };
        if !set_kill_on_close(job.as_raw_handle()) {
            let child = command.spawn()?;
            return Ok((child, Monitor::unavailable("windows_job_unavailable")));
        }

        command.creation_flags(CREATE_SUSPENDED);
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(_) => {
                command.creation_flags(0);
                let child = command.spawn()?;
                return Ok((child, Monitor::unavailable("windows_job_assignment_unavailable")));
            }
        };
        let assigned = unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) } != 0;
        let resumed = unsafe { NtResumeProcess(child.as_raw_handle()) } >= 0;
        if !resumed {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(io::ErrorKind::Other, "could not resume verification process"));
        }
        if assigned {
            Ok((child, Monitor::with_job(job)))
        } else {
            Ok((child, Monitor::unavailable("windows_job_assignment_unavailable")))
        }
    }

    fn set_kill_on_close(job: RawHandle) -> bool {
        unsafe {
            let mut limits: ExtendedLimits = mem::zeroed();
            limits.basic.flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
                ptr::from_ref(&limits).cast(),
                mem::size_of_val(&limits) as u32,
            ) != 0
        }
    }

    pub(super) fn peak(job: RawHandle) -> Option<u64> {
        unsafe {
            let mut limits: ExtendedLimits = mem::zeroed();
            let mut returned = 0;
            if QueryInformationJobObject(
                job,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
                ptr::from_mut(&mut limits).cast(),
                mem::size_of_val(&limits) as u32,
                &mut returned,
            ) == 0
            {
                return None;
            }
            u64::try_from(limits.peak_job_memory).ok().filter(|bytes| *bytes > 0)
        }
    }
}
