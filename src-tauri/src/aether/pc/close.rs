//! The two things that touch a process which is not ours: whether the system leaves it to this user, and ending it.
use aether_worktrees::resources::Process;

const FOREIGN: &str = "es de otro usuario o del sistema, y este usuario no puede cerrarlo";
const REFUSED: &str = "el sistema no me deja cerrarlo: quizá se abrió como administrador. Ciérralo tú desde su ventana o el Administrador de tareas";
const ANOTHER: &str = "ya terminó, o su número es de otro proceso; no cerré nada";
const ALIVE: &str = "le pedí al sistema que lo cerrara y todavía sigue ahí";

#[cfg(windows)]
mod system {
    use super::*;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, FILETIME, HANDLE, WAIT_OBJECT_0},
        Security::{EqualSid, GetTokenInformation, TokenUser, PSID, TOKEN_QUERY, TOKEN_USER},
        System::Threading::{GetCurrentProcess, GetProcessTimes, IsProcessCritical, OpenProcess, OpenProcessToken, TerminateProcess, WaitForSingleObject,
            PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE},
    };

    struct Handle(HANDLE);
    impl Drop for Handle {
        // SAFETY: this type owns a handle that was opened and never closed elsewhere.
        fn drop(&mut self) { unsafe { CloseHandle(self.0) }; }
    }

    fn open(pid: u32, access: u32) -> Option<Handle> {
        // SAFETY: takes numbers only; what it returns is owned here.
        let handle = unsafe { OpenProcess(access, 0, pid) };
        (!handle.is_null()).then_some(Handle(handle))
    }

    /// The user of a process, in words of eight bytes, which is how the system aligns it. In a box: it holds a pointer to itself.
    fn user(process: HANDLE) -> Option<Box<[u64; 32]>> {
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: `process` is open and `token` is writable.
        if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 { return None; }
        let token = Handle(token);
        let (mut told, mut size) = (Box::new([0u64; 32]), 0u32);
        // SAFETY: the buffer is writable and its size in bytes is the one passed.
        let ok = unsafe { GetTokenInformation(token.0, TokenUser, told.as_mut_ptr().cast(), std::mem::size_of_val(&*told) as u32, &mut size) };
        (ok != 0).then_some(told)
    }

    fn sid(told: &[u64; 32]) -> PSID {
        // SAFETY: `GetTokenInformation` wrote a TOKEN_USER at the start of an aligned buffer that outlives this read.
        unsafe { (*told.as_ptr().cast::<TOKEN_USER>()).User.Sid }
    }

    pub fn barred(process: &Process) -> Option<String> {
        let Some(open) = open(process.pid, PROCESS_QUERY_LIMITED_INFORMATION) else { return Some(format!("«{}» {FOREIGN}", process.name)) };
        // SAFETY: the handle of this very process needs no closing.
        let own = user(unsafe { GetCurrentProcess() });
        let same = user(open.0).zip(own).is_some_and(|(theirs, own)| {
            // SAFETY: the system wrote both, and each buffer lives until the end of this block.
            unsafe { EqualSid(sid(&theirs), sid(&own)) != 0 }
        });
        if !same { return Some(format!("«{}» {FOREIGN}", process.name)); }
        let mut critical = 0;
        // SAFETY: the handle is open and `critical` is writable.
        let told = unsafe { IsProcessCritical(open.0, &mut critical) };
        (told != 0 && critical != 0).then(|| format!("Windows necesita «{}» para funcionar", process.name))
    }

    /// Everything goes through one handle: while it is open, its number cannot become another process.
    pub fn close(process: &Process) -> Result<(), String> {
        let open = open(process.pid, PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE).ok_or(REFUSED)?;
        let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
        // SAFETY: the handle is open and the four times are writable.
        let told = unsafe { GetProcessTimes(open.0, &mut created, &mut exited, &mut kernel, &mut user) };
        let born = u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime);
        if told == 0 || born != process.born { return Err(ANOTHER.into()); }
        // SAFETY: the handle has the right to end it, and is the process that was just checked.
        if unsafe { TerminateProcess(open.0, 1) } == 0 { return Err(REFUSED.into()); }
        // SAFETY: the handle has the right to wait for it.
        if unsafe { WaitForSingleObject(open.0, 5_000) } != WAIT_OBJECT_0 { return Err(ALIVE.into()); }
        Ok(())
    }
}

#[cfg(unix)]
mod system {
    use super::*;
    use std::{os::unix::fs::MetadataExt, time::{Duration, Instant}};

    pub fn barred(process: &Process) -> Option<String> {
        let owner = std::fs::metadata(format!("/proc/{}", process.pid)).ok().map(|one| one.uid());
        // SAFETY: takes nothing and always answers.
        let own = unsafe { libc::geteuid() };
        (owner != Some(own)).then(|| format!("«{}» {FOREIGN}", process.name))
    }

    fn still(process: &Process) -> bool { aether_worktrees::resources::process(process.pid).is_some_and(|now| now.born == process.born) }

    /// First the signal that lets it close by itself, then the one that does not.
    pub fn close(process: &Process) -> Result<(), String> {
        let pid = i32::try_from(process.pid).ok().filter(|pid| *pid > 1).ok_or(ANOTHER)?;
        if !still(process) { return Err(ANOTHER.into()); }
        for (signal, patience) in [(libc::SIGTERM, 3_000), (libc::SIGKILL, 2_000)] {
            // SAFETY: a positive number names one process, never a group.
            if unsafe { libc::kill(pid, signal) } != 0 { return if still(process) { Err(REFUSED.into()) } else { Ok(()) }; }
            let start = Instant::now();
            while start.elapsed() < Duration::from_millis(patience) {
                if !still(process) { return Ok(()); }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        Err(ALIVE.into())
    }
}

pub(super) use system::{barred, close};
