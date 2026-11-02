//! Bounded native CLI execution. No shell is used except the Windows npm command shim.
use std::{process::Command, sync::atomic::AtomicBool, time::Duration};

#[derive(Debug, PartialEq, Eq)]
pub enum Failure { Stopped, Timeout, Oversize, Exit, Io, Unsupported }

pub fn run(command: Command, stop: &AtomicBool, timeout: Duration, cap: usize) -> Result<Vec<u8>, Failure> {
    if stop.load(std::sync::atomic::Ordering::SeqCst) { return Err(Failure::Stopped); }
    #[cfg(windows)] { windows::run(command, stop, timeout, cap) }
    #[cfg(not(windows))] { let _ = (command, timeout, cap); Err(Failure::Unsupported) }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::{ffi::c_void, io::Read, os::windows::{io::AsRawHandle, process::CommandExt}, process::Stdio, sync::atomic::Ordering, time::Instant};
    type Handle = *mut c_void;
    #[repr(C)]
    #[derive(Default)]
    struct BasicLimit {
        process_time: i64, job_time: i64, flags: u32, min: usize, max: usize,
        active: u32, affinity: usize, priority: u32, scheduling: u32,
    }
    #[repr(C)]
    #[derive(Default)]
    struct Limits { basic: BasicLimit, io: [u64; 6], process_memory: usize, job_memory: usize, peak_process: usize, peak_job: usize }
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(attributes: Handle, name: *const u16) -> Handle;
        fn SetInformationJobObject(job: Handle, class: u32, info: *const c_void, size: u32) -> i32;
        fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
        fn TerminateJobObject(job: Handle, code: u32) -> i32;
        fn CloseHandle(handle: Handle) -> i32;
        fn PeekNamedPipe(pipe: Handle, buffer: Handle, size: u32, read: *mut u32, available: *mut u32, left: *mut u32) -> i32;
        fn GetLastError() -> u32;
    }
    #[link(name = "ntdll")]
    extern "system" { fn NtResumeProcess(process: Handle) -> i32; }
    struct Job(Handle);
    impl Job {
        fn new() -> Result<Self, Failure> {
            // Every handle is private to this invocation. Fail closed before spawning.
            let job = Self(unsafe { CreateJobObjectW(std::ptr::null_mut(), std::ptr::null()) });
            if job.0.is_null() { return Err(Failure::Io); }
            let mut limits = Limits::default(); limits.basic.flags = 0x2000; // KILL_ON_JOB_CLOSE
            if unsafe { SetInformationJobObject(job.0, 9, &limits as *const _ as _, std::mem::size_of::<Limits>() as u32) } == 0 { return Err(Failure::Io); }
            Ok(job)
        }
    }
    impl Drop for Job {
        fn drop(&mut self) { if !self.0.is_null() { unsafe { TerminateJobObject(self.0, 1); CloseHandle(self.0); } } }
    }
    // One synchronous owner, no reader thread. Peek guarantees this read cannot wait
    // for more bytes, including when a descendant inherits the write end of the pipe.
    fn drain<R: Read + AsRawHandle>(pipe: &mut R, out: &mut Vec<u8>, used: &mut usize, cap: usize) -> Result<bool, Failure> {
        let mut available = 0;
        if unsafe { PeekNamedPipe(pipe.as_raw_handle(), std::ptr::null_mut(), 0, std::ptr::null_mut(), &mut available, std::ptr::null_mut()) } == 0 {
            return if unsafe { GetLastError() } == 109 { Ok(false) } else { Err(Failure::Io) };
        }
        if available == 0 { return Ok(false); }
        if available as usize > cap.saturating_sub(*used) { return Err(Failure::Oversize); }
        let mut buf = [0u8; 16384];
        let size = buf.len().min(available as usize);
        let n = pipe.read(&mut buf[..size]).map_err(|_| Failure::Io)?;
        *used += n; out.extend_from_slice(&buf[..n]); Ok(n > 0)
    }
    pub fn run(mut command: Command, stop: &AtomicBool, timeout: Duration, cap: usize) -> Result<Vec<u8>, Failure> {
        let job = Job::new()?;
        if stop.load(Ordering::SeqCst) { return Err(Failure::Stopped); }
        // Suspended creation closes the spawn/assignment race: no child can escape
        // the job before assignment. NtResumeProcess resumes the primary thread.
        command.creation_flags(0x00000004 | 0x08000000).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|_| Failure::Io)?;
        let assigned = unsafe { AssignProcessToJobObject(job.0, child.as_raw_handle()) } != 0;
        let ready = assigned && !stop.load(Ordering::SeqCst) && unsafe { NtResumeProcess(child.as_raw_handle()) } >= 0;
        let result = if !ready {
            Err(if stop.load(Ordering::SeqCst) { Failure::Stopped } else { Failure::Io })
        } else {
            let mut stdout = child.stdout.take().ok_or(Failure::Io)?;
            let mut stderr = child.stderr.take().ok_or(Failure::Io)?;
            let mut out = Vec::new(); let mut used = 0; let start = Instant::now();
            loop {
                if stop.load(Ordering::SeqCst) { break Err(Failure::Stopped); }
                if start.elapsed() >= timeout { break Err(Failure::Timeout); }
                let a = match drain(&mut stdout, &mut out, &mut used, cap) { Ok(a) => a, Err(e) => break Err(e) };
                // Never return/log stderr, which may contain private CLI diagnostics.
                let b = match drain(&mut stderr, &mut Vec::new(), &mut used, cap) { Ok(b) => b, Err(e) => break Err(e) };
                match child.try_wait() {
                    Ok(Some(status)) if !a && !b => break if status.success() { Ok(out) } else { Err(Failure::Exit) },
                    Err(_) => break Err(Failure::Io), _ => {}
                }
                if !a && !b { std::thread::sleep(Duration::from_millis(10)); }
            }
        };
        drop(job); // Kill descendants even when the direct child has already exited.
        if !assigned { let _ = child.kill(); }
        let until = Instant::now() + Duration::from_millis(250);
        while matches!(child.try_wait(), Ok(None)) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::{Arc, atomic::Ordering}, time::Instant};
    fn node(script: &str) -> Command {
        let mut c = Command::new("node"); c.args(["-e", script]); c
    }
    #[test]
    fn process_collects_and_rejects_failures() {
        let stop = AtomicBool::new(false);
        assert_eq!(run(node("process.stdout.write('synthetic')"), &stop, Duration::from_secs(3), 100).unwrap(), b"synthetic");
        assert_eq!(run(node("process.stderr.write('private');process.exit(2)"), &stop, Duration::from_secs(3), 100), Err(Failure::Exit));
        assert_eq!(run(node("process.stdout.write('x'.repeat(100000));setInterval(()=>{},100)"), &stop, Duration::from_secs(3), 100), Err(Failure::Oversize));
        assert_eq!(run(node("process.stderr.write('x'.repeat(100000));setInterval(()=>{},100)"), &stop, Duration::from_secs(3), 100), Err(Failure::Oversize));
    }
    #[cfg(windows)]
    #[test]
    fn process_kills_descendant_even_after_direct_child_exits() {
        use std::ffi::c_void;
        #[link(name = "kernel32")]
        extern "system" {
            fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
            fn WaitForSingleObject(handle: *mut c_void, ms: u32) -> u32;
            fn CloseHandle(handle: *mut c_void) -> i32;
        }
        let output = run(node("const c=require('child_process').spawn(process.execPath,['-e','setInterval(()=>{},100)'],{stdio:['ignore','inherit','inherit']});console.log(c.pid);c.unref()"), &AtomicBool::new(false), Duration::from_secs(3), 100).unwrap();
        let pid = String::from_utf8(output).unwrap().trim().parse::<u32>().unwrap();
        let handle = unsafe { OpenProcess(0x00100000, 0, pid) };
        if !handle.is_null() {
            let state = unsafe { WaitForSingleObject(handle, 500) };
            unsafe { CloseHandle(handle); }
            assert_eq!(state, 0, "descendant must terminate with the job");
        }
    }
    #[test]
    fn process_timeout_and_stop_are_bounded_and_stop_prevents_spawn() {
        let start = Instant::now();
        assert_eq!(run(node("setInterval(()=>{},100)"), &AtomicBool::new(false), Duration::from_millis(150), 100), Err(Failure::Timeout));
        assert!(start.elapsed() < Duration::from_secs(2));
        let stop = Arc::new(AtomicBool::new(false));
        let gate = stop.clone();
        let signal = std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(100)); gate.store(true, Ordering::SeqCst); });
        let start = Instant::now();
        assert_eq!(run(node("setInterval(()=>{},100)"), &stop, Duration::from_secs(3), 100), Err(Failure::Stopped));
        signal.join().unwrap();
        assert!(start.elapsed() < Duration::from_secs(2));
        let mut missing = Command::new("agent-radar-nonexistent-synthetic-command"); missing.arg("not-run");
        assert_eq!(run(missing, &stop, Duration::from_secs(1), 100), Err(Failure::Stopped));
    }
}
