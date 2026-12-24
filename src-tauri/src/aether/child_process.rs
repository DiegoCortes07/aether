//! Private Windows workers: release the request only after assigning the job.
//! A child must verify the owner of its input pipe before accepting any work.
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::Child;
use std::ptr::{null, null_mut};
use windows_sys::Win32::System::{JobObjects::*, Pipes::GetNamedPipeServerProcessId, Threading::*};

pub(super) fn trusted_parent(owner: u32) -> bool {
    if owner == 0 || owner == std::process::id() {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    // SAFETY: the borrowed input handle lives for this call. Handles returned
    // from OpenProcess are uniquely owned; buffers cover the supplied lengths.
    unsafe {
        let mut pid = 0;
        let mut assigned = 0;
        if GetNamedPipeServerProcessId(std::io::stdin().as_raw_handle(), &mut pid) == 0
            || pid != owner
            || IsProcessInJob(GetCurrentProcess(), null_mut(), &mut assigned) == 0
            || assigned == 0
        {
            return false;
        }
        let raw = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, owner);
        if raw.is_null() {
            return false;
        }
        let process = OwnedHandle::from_raw_handle(raw);
        let mut path = vec![0u16; 32768];
        let mut len = path.len() as u32;
        if QueryFullProcessImageNameW(process.as_raw_handle(), 0, path.as_mut_ptr(), &mut len) == 0
        {
            return false;
        }
        use std::os::windows::ffi::OsStringExt;
        exe.as_os_str() == std::ffi::OsString::from_wide(&path[..len as usize])
    }
}

pub(super) fn contain(child: &Child) -> Option<OwnedHandle> {
    // SAFETY: the unnamed job is non-inheritable. Limits and the process
    // handle stay live for both calls. Dropping the last handle ends the job.
    unsafe {
        let raw = CreateJobObjectW(null(), null());
        if raw.is_null() {
            return None;
        }
        let job = OwnedHandle::from_raw_handle(raw);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&limits) as u32,
        ) == 0
            || AssignProcessToJobObject(raw, child.as_raw_handle()) == 0
        {
            return None;
        }
        Some(job)
    }
}
