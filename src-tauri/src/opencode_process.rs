//! Bounded native CLI execution. No shell is used except the Windows npm command shim.
use std::{process::Command, sync::atomic::AtomicBool, time::Duration};

#[derive(Debug, PartialEq, Eq)]
pub enum Failure { Stopped, Timeout, Oversize, Exit, Io, Unsupported }

/// Largest stdin payload `run_with_input` accepts. Callers set their own, smaller limits.
pub const MAX_INPUT: usize = 1024 * 1024;

/// What a finished child produced. `run` hides non-zero exits; callers that parse the output of a
/// failing CLI (for example a JSON error envelope) use `run_with_input` and read `success`.
#[derive(Debug, PartialEq, Eq)]
pub struct Output { pub bytes: Vec<u8>, pub success: bool }

/// Runs the command with stdin closed. Behaviour of every existing consumer.
pub fn run(command: Command, stop: &AtomicBool, timeout: Duration, cap: usize) -> Result<Vec<u8>, Failure> {
    if stop.load(std::sync::atomic::Ordering::SeqCst) { return Err(Failure::Stopped); }
    #[cfg(windows)] {
        let out = windows::execute(command, None, stop, timeout, cap)?;
        if out.success { Ok(out.bytes) } else { Err(Failure::Exit) }
    }
    #[cfg(not(windows))] { let _ = (command, timeout, cap); Err(Failure::Unsupported) }
}

/// Runs the command feeding it `input` on stdin. The input is written by a short-lived thread so a
/// child that replies before it finishes reading (or never reads) cannot block the output drain;
/// the job kill on timeout/stop/return closes the pipe and ends that thread.
pub fn run_with_input(command: Command, input: &[u8], stop: &AtomicBool, timeout: Duration, cap: usize) -> Result<Output, Failure> {
    if input.len() > MAX_INPUT { return Err(Failure::Oversize); }
    if stop.load(std::sync::atomic::Ordering::SeqCst) { return Err(Failure::Stopped); }
    #[cfg(windows)] { windows::execute(command, Some(input), stop, timeout, cap) }
    #[cfg(not(windows))] { let _ = (command, timeout, cap); Err(Failure::Unsupported) }
}

#[cfg(windows)]
pub use windows::PersistentChild;

#[cfg(not(windows))]
pub struct PersistentChild;
#[cfg(not(windows))]
impl PersistentChild {
    pub fn spawn(_command: Command) -> Result<Self, Failure> { Err(Failure::Unsupported) }
    pub fn write_line(&mut self, _line: &[u8]) -> Result<(), Failure> { Err(Failure::Unsupported) }
    pub fn recv_line(&self, _timeout: Duration) -> Result<Vec<u8>, std::sync::mpsc::RecvTimeoutError> {
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
    }
    pub fn is_alive(&mut self) -> bool { false }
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
    unsafe impl Send for Job {}
    impl Job {
        fn new() -> Result<Self, Failure> {
            // Every handle is private to this invocation. Fail closed before spawning.
            let job = Self(unsafe { CreateJobObjectW(std::ptr::null_mut(), std::ptr::null()) });
            if job.0.is_null() { return Err(Failure::Io); }
            let mut limits = Limits::default(); limits.basic.flags = 0x2000; // KILL_ON_JOB_CLOSE
            if unsafe { SetInformationJobObject(job.0, 9, &limits as *const _ as _, std::mem::size_of::<Limits>() as u32) } == 0 { return Err(Failure::Io); }
            Ok(job)
        }
        fn terminate(&self) {
            if !self.0.is_null() { unsafe { TerminateJobObject(self.0, 1); } }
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
    pub fn execute(mut command: Command, input: Option<&[u8]>, stop: &AtomicBool, timeout: Duration, cap: usize) -> Result<Output, Failure> {
        let job = Job::new()?;
        if stop.load(Ordering::SeqCst) { return Err(Failure::Stopped); }
        // Suspended creation closes the spawn/assignment race: no child can escape
        // the job before assignment. NtResumeProcess resumes the primary thread.
        command.creation_flags(0x00000004 | 0x08000000)
            .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|_| Failure::Io)?;
        let assigned = unsafe { AssignProcessToJobObject(job.0, child.as_raw_handle()) } != 0;
        let ready = assigned && !stop.load(Ordering::SeqCst) && unsafe { NtResumeProcess(child.as_raw_handle()) } >= 0;
        let result = if !ready {
            Err(if stop.load(Ordering::SeqCst) { Failure::Stopped } else { Failure::Io })
        } else {
            let mut stdout = child.stdout.take().ok_or(Failure::Io)?;
            let mut stderr = child.stderr.take().ok_or(Failure::Io)?;
            if let (Some(data), Some(mut stdin)) = (input, child.stdin.take()) {
                let data = data.to_vec();
                // Detached on purpose: it ends by itself when the payload is written or the pipe breaks.
                std::thread::spawn(move || { let _ = std::io::Write::write_all(&mut stdin, &data); });
            }
            let mut out = Vec::new(); let mut used = 0; let start = Instant::now();
            loop {
                if stop.load(Ordering::SeqCst) { break Err(Failure::Stopped); }
                if start.elapsed() >= timeout { break Err(Failure::Timeout); }
                let a = match drain(&mut stdout, &mut out, &mut used, cap) { Ok(a) => a, Err(e) => break Err(e) };
                // Never return/log stderr, which may contain private CLI diagnostics.
                let b = match drain(&mut stderr, &mut Vec::new(), &mut used, cap) { Ok(b) => b, Err(e) => break Err(e) };
                match child.try_wait() {
                    Ok(Some(status)) if !a && !b => break Ok(Output { bytes: out, success: status.success() }),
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

    pub struct PersistentChild {
        _job: Job,
        child: std::process::Child,
        stdin: std::process::ChildStdin,
        lines: std::sync::mpsc::Receiver<Result<Vec<u8>, ()>>,
    }

    impl PersistentChild {
        pub fn spawn(mut command: Command) -> Result<Self, Failure> {
            use std::io::{BufRead, BufReader};
            let job = Job::new()?;
            command.creation_flags(0x00000004 | 0x08000000)
                .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
            let mut child = command.spawn().map_err(|_| Failure::Io)?;
            let assigned = unsafe { AssignProcessToJobObject(job.0, child.as_raw_handle()) } != 0;
            let resumed = assigned && unsafe { NtResumeProcess(child.as_raw_handle()) } >= 0;
            if !resumed {
                if !assigned { let _ = child.kill(); }
                return Err(Failure::Io);
            }
            let stdin = child.stdin.take().ok_or(Failure::Io)?;
            let stdout = child.stdout.take().ok_or(Failure::Io)?;
            let mut stderr = child.stderr.take().ok_or(Failure::Io)?;
            std::thread::spawn(move || { let _ = std::io::copy(&mut stderr, &mut std::io::sink()); });
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stdout);
                loop {
                    let mut buf = Vec::new();
                    match reader.read_until(b'\n', &mut buf) {
                        Ok(0) => { let _ = tx.send(Err(())); break; }
                        Ok(_) => { if tx.send(Ok(buf)).is_err() { break; } }
                        Err(_) => { let _ = tx.send(Err(())); break; }
                    }
                }
            });
            Ok(Self { _job: job, child, stdin, lines: rx })
        }

        pub fn write_line(&mut self, line: &[u8]) -> Result<(), Failure> {
            use std::io::Write;
            self.stdin.write_all(line).map_err(|_| Failure::Io)?;
            self.stdin.write_all(b"\n").map_err(|_| Failure::Io)?;
            self.stdin.flush().map_err(|_| Failure::Io)
        }

        pub fn recv_line(&self, timeout: Duration) -> Result<Vec<u8>, std::sync::mpsc::RecvTimeoutError> {
            match self.lines.recv_timeout(timeout) {
                Ok(Ok(line)) => Ok(line),
                Ok(Err(())) => Err(std::sync::mpsc::RecvTimeoutError::Disconnected),
                Err(e) => Err(e),
            }
        }

        pub fn is_alive(&mut self) -> bool {
            matches!(self.child.try_wait(), Ok(None))
        }
    }

    impl Drop for PersistentChild {
        fn drop(&mut self) {
            self._job.terminate();
            let until = Instant::now() + Duration::from_millis(500);
            while matches!(self.child.try_wait(), Ok(None)) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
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
    fn stdin_echo() -> Command {
        node("let b=[];process.stdin.on('data',d=>b.push(d));process.stdin.on('end',()=>process.stdout.write(Buffer.concat(b).toString().toUpperCase()))")
    }
    #[test]
    fn input_reaches_the_child_and_the_old_entry_point_still_closes_stdin() {
        let stop = AtomicBool::new(false);
        let out = run_with_input(stdin_echo(), b"synthetic input", &stop, Duration::from_secs(5), 1000).unwrap();
        assert!(out.success);
        assert_eq!(out.bytes, b"SYNTHETIC INPUT");
        // `run` keeps giving the child a closed stdin: it sees EOF at once instead of waiting.
        let eof = run(stdin_echo(), &stop, Duration::from_secs(5), 100).unwrap();
        assert!(eof.is_empty());
    }
    #[test]
    fn input_larger_than_the_pipe_buffer_does_not_deadlock_with_a_large_reply() {
        let big = vec![b'a'; 300_000]; // far above the 64 KiB pipe buffer, echoed back while still being written
        let out = run_with_input(stdin_echo(), &big, &AtomicBool::new(false), Duration::from_secs(10), 1_000_000).unwrap();
        assert_eq!(out.bytes.len(), 300_000);
    }
    #[test]
    fn nonzero_exit_keeps_the_output_for_callers_that_parse_it() {
        let cmd = node("process.stdout.write('{\"status\":\"ERROR\"}');process.exit(1)");
        let out = run_with_input(cmd, b"", &AtomicBool::new(false), Duration::from_secs(5), 1000).unwrap();
        assert!(!out.success);
        assert_eq!(out.bytes, b"{\"status\":\"ERROR\"}");
    }
    #[test]
    fn input_over_the_hard_limit_is_rejected_before_spawning() {
        let huge = vec![0u8; MAX_INPUT + 1];
        let missing = Command::new("agent-radar-nonexistent-synthetic-command");
        assert_eq!(run_with_input(missing, &huge, &AtomicBool::new(false), Duration::from_secs(1), 100).err(), Some(Failure::Oversize));
    }
    #[test]
    fn a_child_that_never_reads_a_large_input_still_times_out_and_cancels_promptly() {
        let big = vec![b'a'; 400_000];
        let start = Instant::now();
        let never_reads = || node("setInterval(()=>{},100)");
        assert_eq!(run_with_input(never_reads(), &big, &AtomicBool::new(false), Duration::from_millis(300), 100).err(), Some(Failure::Timeout));
        assert!(start.elapsed() < Duration::from_secs(3));
        let stop = Arc::new(AtomicBool::new(false));
        let gate = stop.clone();
        let signal = std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(150)); gate.store(true, Ordering::SeqCst); });
        let start = Instant::now();
        assert_eq!(run_with_input(never_reads(), &big, &stop, Duration::from_secs(10), 100).err(), Some(Failure::Stopped));
        signal.join().unwrap();
        assert!(start.elapsed() < Duration::from_secs(3));
    }
    #[cfg(windows)]
    #[test]
    fn input_runs_also_kill_descendants_when_the_direct_child_exits() {
        use std::ffi::c_void;
        #[link(name = "kernel32")]
        extern "system" {
            fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
            fn WaitForSingleObject(handle: *mut c_void, ms: u32) -> u32;
            fn CloseHandle(handle: *mut c_void) -> i32;
        }
        let script = "const c=require('child_process').spawn(process.execPath,['-e','setInterval(()=>{},100)'],{stdio:['ignore','inherit','inherit']});console.log(c.pid);c.unref()";
        let out = run_with_input(node(script), b"x", &AtomicBool::new(false), Duration::from_secs(5), 100).unwrap();
        let pid = String::from_utf8(out.bytes).unwrap().trim().parse::<u32>().unwrap();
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
