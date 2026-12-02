//! The operating-system layer under the terminal host and the contained runs (`verify::exec`, `opencode_process`):
//! a container that kills a whole process tree (`Job`), the single-instance lock, the system RNG, the network-path
//! check and detached process creation. `win` talks to Win32, `unix` to POSIX; callers use whichever is selected here
//! and carry no `cfg` of their own, except for the one thing that differs in kind: how a child is referred to.

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod win;

#[cfg(unix)]
pub use unix::*;
#[cfg(windows)]
pub use win::*;

/// What `Job::assign` takes to name a child: its process handle on Windows, its pid (and so its process group) on Unix.
#[cfg(windows)]
pub type ProcessRef = std::os::windows::io::RawHandle;
#[cfg(unix)]
pub type ProcessRef = u32;

/// `child` as `Job::assign` wants it.
pub fn child_ref(child: &std::process::Child) -> ProcessRef {
    #[cfg(windows)]
    return std::os::windows::io::AsRawHandle::as_raw_handle(child);
    #[cfg(unix)]
    return child.id();
}

/// A pseudo-terminal child as `Job::assign` wants it; `None` when the platform cannot say.
pub fn pty_ref(child: &dyn portable_pty::Child) -> Option<ProcessRef> {
    #[cfg(windows)]
    return child.as_raw_handle();
    #[cfg(unix)]
    return child.process_id();
}
