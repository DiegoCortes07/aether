//! Bounded native CLI execution. No shell is used except the Windows npm command shim.
//! Every child is contained: a job object on Windows, its own process group on Unix, killed whole on every way out.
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
    #[cfg(unix)] {
        let out = unix::execute(command, None, stop, timeout, cap)?;
        if out.success { Ok(out.bytes) } else { Err(Failure::Exit) }
    }
    #[cfg(not(any(windows, unix)))] { let _ = (command, timeout, cap); Err(Failure::Unsupported) }
}

/// Bytes kept of the end of a managed child's output.
pub(crate) const TAIL_BYTES: usize = 8 * 1024;

/// A contained long-lived child with a small, local-only output tail.
/// Output is always drained, even when the caller never asks for the tail.
pub(crate) struct ManagedChild {
    child: std::process::Child,
    status: Option<std::process::ExitStatus>,
    containment: ManagedContainment,
    tail: std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<u8>>>,
}

#[cfg(any(windows, unix))]
type ManagedContainment = crate::terminal::sys::Job;

#[cfg(not(any(windows, unix)))]
struct ManagedContainment;

#[cfg(not(any(windows, unix)))]
impl ManagedContainment {
    fn terminate(&self, _code: u32) -> std::io::Result<()> { Err(std::io::Error::new(std::io::ErrorKind::Other, "unsupported")) }
}

/// Return the pipes intact to synchronous runners with stricter output rules.
#[cfg(any(windows, unix))]
pub(crate) fn spawn_owned(command: &mut Command) -> Result<(crate::terminal::sys::Job, std::process::Child), Failure> {
    spawn_owned_with_stdin(command, std::process::Stdio::null())
}

/// Keep containment when a synchronous protocol needs a bounded request on stdin
/// and distinct stdout/stderr for validation. The caller owns and drains the pipes.
#[cfg(any(windows, unix))]
pub(crate) fn spawn_owned_with_stdin(
    command: &mut Command, stdin: std::process::Stdio,
) -> Result<(crate::terminal::sys::Job, std::process::Child), Failure> {
    #[cfg(windows)]
    return windows::managed_spawn(command, stdin);
    #[cfg(unix)]
    return unix::managed_spawn(command, stdin);
}

impl ManagedChild {
    pub(crate) fn spawn(command: Command) -> Result<Self, Failure> {
        #[cfg(any(windows, unix))]
        { Self::spawn_supported(command) }
        #[cfg(not(any(windows, unix)))]
        { let _ = command; Err(Failure::Unsupported) }
    }

    #[cfg(any(windows, unix))]
    fn spawn_supported(mut command: Command) -> Result<Self, Failure> {
        let (containment, mut child) = spawn_owned(&mut command)?;

        let tail = std::sync::Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new()));
        let Some(stdout) = child.stdout.take() else { stop_managed(&containment, &mut child); return Err(Failure::Io) };
        let Some(stderr) = child.stderr.take() else { stop_managed(&containment, &mut child); return Err(Failure::Io) };
        if drain_managed(stdout, tail.clone(), "managed-child-stdout").is_err()
            || drain_managed(stderr, tail.clone(), "managed-child-stderr").is_err() {
            stop_managed(&containment, &mut child);
            return Err(Failure::Io);
        }
        Ok(Self { child, status: None, containment, tail })
    }

    pub(crate) fn id(&self) -> u32 { self.child.id() }

    pub(crate) fn try_wait(&mut self) -> Result<Option<std::process::ExitStatus>, Failure> {
        if self.status.is_some() { return Ok(self.status); }
        self.status = self.child.try_wait().map_err(|_| Failure::Io)?;
        if self.status.is_some() {
            // The project launcher may have exited with a server still in its job.
            let _ = self.containment.terminate(1);
        }
        Ok(self.status)
    }

    pub(crate) fn terminate(&mut self) -> Result<(), Failure> {
        if self.status.is_some() { return Ok(()); }
        let result = self.containment.terminate(1).map_err(|_| Failure::Io);
        if self.child.kill().is_err() && result.is_err() {
            self.status = self.child.try_wait().map_err(|_| Failure::Io)?;
            return Err(Failure::Io);
        }
        self.status = Some(self.child.wait().map_err(|_| Failure::Io)?);
        result
    }

    /// A bounded snapshot for the owning local UI only. Never log or publish this value: what leaves it is masked first
    /// (`processes::Running::output`).
    pub(crate) fn tail(&self) -> String {
        let bytes: Vec<_> = self.tail.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// Whether the tail holds all it wrote. The threads that drain its pipes keep the tail until they close, a moment after
    /// the child ends.
    pub(crate) fn drained(&self) -> bool { std::sync::Arc::strong_count(&self.tail) == 1 }
}

impl Drop for ManagedChild {
    fn drop(&mut self) { let _ = self.terminate(); }
}

fn stop_managed(job: &ManagedContainment, child: &mut std::process::Child) {
    let _ = job.terminate(1);
    let _ = child.kill();
    let _ = child.wait();
}

fn drain_managed<R: std::io::Read + Send + 'static>(
    mut pipe: R,
    tail: std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<u8>>>,
    name: &str,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new().name(name.into()).spawn(move || {
        let mut bytes = [0u8; 4096];
        loop {
            let n = match pipe.read(&mut bytes) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            let mut current = tail.lock().unwrap_or_else(|e| e.into_inner());
            let excess = (current.len() + n).saturating_sub(TAIL_BYTES);
            current.drain(..excess);
            current.extend(&bytes[..n]);
        }
    })
}

#[cfg(test)]
#[path = "opencode_process/managed_tests.rs"]
mod managed_tests;

/// Runs the command feeding it `input` on stdin. The input is written by a short-lived thread so a
/// child that replies before it finishes reading (or never reads) cannot block the output drain;
/// the job kill on timeout/stop/return closes the pipe and ends that thread.
pub fn run_with_input(command: Command, input: &[u8], stop: &AtomicBool, timeout: Duration, cap: usize) -> Result<Output, Failure> {
    if input.len() > MAX_INPUT { return Err(Failure::Oversize); }
    run_with_message(command, input, stop, timeout, cap)
}

/// `run_with_input` for a message that carries images inside, whose size its caller already bounded.
pub(crate) fn run_with_message(command: Command, input: &[u8], stop: &AtomicBool, timeout: Duration, cap: usize) -> Result<Output, Failure> {
    if stop.load(std::sync::atomic::Ordering::SeqCst) { return Err(Failure::Stopped); }
    #[cfg(windows)] { windows::execute(command, Some(input), stop, timeout, cap) }
    #[cfg(unix)] { unix::execute(command, Some(input), stop, timeout, cap) }
    #[cfg(not(any(windows, unix)))] { let _ = (command, timeout, cap); Err(Failure::Unsupported) }
}

/// Keep the research credential-file locator in AETHER, not in the CLI child environment.
#[cfg(any(windows, unix))]
fn spawn_cli(command: &mut Command) -> Result<std::process::Child, Failure> {
    command.env_remove("TAVILY_API_KEY").env_remove("TAVILY_API_KEY_FILE").spawn().map_err(|_| Failure::Io)
}

/// Largest line a `PersistentChild` delivers, newline included. The biggest legitimate line is AGY's: its frames are capped by
/// `Limits::output_bytes`, at most 4096 KiB (`AGENT_RADAR_ASSISTANT_OUTPUT_KB`), and the Claude native runner's `MAX_LINE` is
/// 1 MiB. 8 MiB is twice the larger, so a frame those callers would reject for size still arrives and is rejected by them.
pub const MAX_LINE_BYTES: usize = 8 * 1024 * 1024;
/// Lines waiting for the reader at most: a child that outruns its consumer blocks on its pipe instead of growing memory
/// (64 lines of at most `MAX_LINE_BYTES` bound the queue).
const LINE_QUEUE: usize = 64;

/// Reads `stdout` line by line on its own thread. A line longer than `limit` bytes (newline included), a read error and the end
/// of the stream each send one `Err(())` and stop the thread, which closes the pipe; the oversized line is never delivered and
/// never held beyond `limit + 1` bytes. A last line without newline is delivered like any other.
#[cfg(any(windows, unix, test))]
fn line_reader<R: std::io::Read + Send + 'static>(stdout: R, limit: usize) -> std::sync::mpsc::Receiver<Result<Vec<u8>, ()>> {
    use std::io::BufRead;
    let (tx, rx) = std::sync::mpsc::sync_channel(LINE_QUEUE);
    std::thread::spawn(move || {
        let mut reader = std::io::BufReader::new(stdout);
        loop {
            let mut buf = Vec::new();
            match std::io::Read::take(&mut reader, limit as u64 + 1).read_until(10, &mut buf) {
                Ok(n) if n > 0 && buf.len() <= limit => { if tx.send(Ok(buf)).is_err() { break; } }
                _ => { let _ = tx.send(Err(())); break; }
            }
        }
    });
    rx
}

#[cfg(windows)]
pub use windows::PersistentChild;
#[cfg(unix)]
pub use unix::PersistentChild;

#[cfg(not(any(windows, unix)))]
pub struct PersistentChild;
#[cfg(not(any(windows, unix)))]
impl PersistentChild {
    pub fn spawn(_command: Command) -> Result<Self, Failure> { Err(Failure::Unsupported) }
    pub fn write_line(&mut self, _line: &[u8]) -> Result<(), Failure> { Err(Failure::Unsupported) }
    pub fn close_stdin(&mut self) {}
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
        fn WaitForSingleObject(handle: Handle, millis: u32) -> u32;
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
    pub(super) fn managed_spawn(command: &mut Command, stdin: Stdio) -> Result<(crate::terminal::sys::Job, std::process::Child), Failure> {
        use crate::terminal::sys::child_ref;
        let job = crate::terminal::sys::Job::new().map_err(|_| Failure::Io)?;
        command.env_remove("TAVILY_API_KEY").env_remove("TAVILY_API_KEY_FILE")
            .creation_flags(0x00000004 | 0x08000000)
            .stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = spawn_cli(command)?;
        if job.assign(child_ref(&child)).is_err() {
            let _ = child.kill(); let _ = child.wait();
            return Err(Failure::Io);
        }
        // SAFETY: we own this suspended process and have already assigned it to the job.
        if unsafe { NtResumeProcess(child.as_raw_handle()) } < 0 {
            super::stop_managed(&job, &mut child);
            return Err(Failure::Io);
        }
        Ok((job, child))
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
        let mut child = spawn_cli(&mut command)?;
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
                if !a && !b { unsafe { WaitForSingleObject(child.as_raw_handle(), 10); } }
            }
        };
        drop(job); // Kill descendants even when the direct child has already exited.
        if !assigned { let _ = child.kill(); }
        unsafe { WaitForSingleObject(child.as_raw_handle(), 250); }
        let _ = child.try_wait();
        result
    }

    pub struct PersistentChild {
        _job: Job,
        child: std::process::Child,
        stdin: Option<std::process::ChildStdin>,
        lines: std::sync::mpsc::Receiver<Result<Vec<u8>, ()>>,
    }

    impl PersistentChild {
        pub fn spawn(mut command: Command) -> Result<Self, Failure> {
            let job = Job::new()?;
            command.creation_flags(0x00000004 | 0x08000000)
                .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
            let mut child = spawn_cli(&mut command)?;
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
            let rx = line_reader(stdout, MAX_LINE_BYTES);
            Ok(Self { _job: job, child, stdin: Some(stdin), lines: rx })
        }

        pub fn write_line(&mut self, line: &[u8]) -> Result<(), Failure> {
            use std::io::Write;
            let stdin = self.stdin.as_mut().ok_or(Failure::Io)?;
            stdin.write_all(line).map_err(|_| Failure::Io)?;
            stdin.write_all(b"\n").map_err(|_| Failure::Io)?;
            stdin.flush().map_err(|_| Failure::Io)
        }

        /// Closes the child's stdin, so a CLI that reads its input to the end (`codex exec -`) sees EOF. A no-op when already
        /// closed; `write_line` fails afterwards.
        pub fn close_stdin(&mut self) { self.stdin = None; }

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
            unsafe { WaitForSingleObject(self.child.as_raw_handle(), 500); }
            let _ = self.child.try_wait();
        }
    }
}

#[cfg(unix)]
mod unix {
    use super::*;
    use crate::terminal::sys::Job;
    use std::{io::Read, os::unix::{io::AsRawFd, process::CommandExt}, process::Stdio, sync::atomic::Ordering, time::Instant};

    /// The command leads a new process group, which the job kills whole (SIGKILL), so the child is contained from its first
    /// instruction. A child that cannot be put in the job is killed at once.
    fn start(command: &mut Command, job: &Job) -> Result<std::process::Child, Failure> {
        command.process_group(0);
        let mut child = spawn_cli(command)?;
        if job.assign(child.id()).is_err() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Failure::Io);
        }
        Ok(child)
    }
    pub(super) fn managed_spawn(command: &mut Command, stdin: Stdio) -> Result<(Job, std::process::Child), Failure> {
        let job = Job::new().map_err(|_| Failure::Io)?;
        command.env_remove("TAVILY_API_KEY").env_remove("TAVILY_API_KEY_FILE")
            .stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::piped());
        let child = start(command, &job)?;
        Ok((job, child))
    }
    /// Kills the job and the child itself (in case it left the group) and reaps it: no zombie is left.
    fn finish(job: Job, child: &mut std::process::Child) {
        drop(job);
        let _ = child.kill();
        let _ = child.wait();
    }
    // One synchronous owner, no reader thread. FIONREAD says how many bytes are waiting, so this read cannot block for
    // more, including when a descendant inherits the write end of the pipe.
    fn drain<R: Read + AsRawFd>(pipe: &mut R, out: &mut Vec<u8>, used: &mut usize, cap: usize) -> Result<bool, Failure> {
        let mut available: libc::c_int = 0;
        if unsafe { libc::ioctl(pipe.as_raw_fd(), libc::FIONREAD as _, &mut available) } != 0 { return Err(Failure::Io); }
        if available <= 0 { return Ok(false); }
        if available as usize > cap.saturating_sub(*used) { return Err(Failure::Oversize); }
        let mut buf = [0u8; 16384];
        let size = buf.len().min(available as usize);
        let n = pipe.read(&mut buf[..size]).map_err(|_| Failure::Io)?;
        *used += n; out.extend_from_slice(&buf[..n]); Ok(n > 0)
    }
    pub fn execute(mut command: Command, input: Option<&[u8]>, stop: &AtomicBool, timeout: Duration, cap: usize) -> Result<Output, Failure> {
        let job = Job::new().map_err(|_| Failure::Io)?;
        if stop.load(Ordering::SeqCst) { return Err(Failure::Stopped); }
        command.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = start(&mut command, &job)?;
        let result = (|| {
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
        })();
        finish(job, &mut child); // Kill descendants even when the direct child has already exited.
        result
    }

    pub struct PersistentChild {
        job: Option<Job>,
        child: std::process::Child,
        stdin: Option<std::process::ChildStdin>,
        lines: std::sync::mpsc::Receiver<Result<Vec<u8>, ()>>,
    }

    impl PersistentChild {
        pub fn spawn(mut command: Command) -> Result<Self, Failure> {
            let job = Job::new().map_err(|_| Failure::Io)?;
            command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
            let mut child = start(&mut command, &job)?;
            let (Some(stdin), Some(stdout), Some(mut stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
                finish(job, &mut child);
                return Err(Failure::Io);
            };
            std::thread::spawn(move || { let _ = std::io::copy(&mut stderr, &mut std::io::sink()); });
            let rx = line_reader(stdout, MAX_LINE_BYTES);
            Ok(Self { job: Some(job), child, stdin: Some(stdin), lines: rx })
        }

        pub fn write_line(&mut self, line: &[u8]) -> Result<(), Failure> {
            use std::io::Write;
            let stdin = self.stdin.as_mut().ok_or(Failure::Io)?;
            stdin.write_all(line).map_err(|_| Failure::Io)?;
            stdin.write_all(b"\n").map_err(|_| Failure::Io)?;
            stdin.flush().map_err(|_| Failure::Io)
        }

        /// Closes the child's stdin, so a CLI that reads its input to the end (`codex exec -`) sees EOF. A no-op when already
        /// closed; `write_line` fails afterwards.
        pub fn close_stdin(&mut self) { self.stdin = None; }

        pub fn recv_line(&self, timeout: Duration) -> Result<Vec<u8>, std::sync::mpsc::RecvTimeoutError> {
            match self.lines.recv_timeout(timeout) {
                Ok(Ok(line)) => Ok(line),
                Ok(Err(())) => Err(std::sync::mpsc::RecvTimeoutError::Disconnected),
                Err(e) => Err(e),
            }
        }

        /// Once the leader is seen to have exited (`try_wait` has reaped it), whatever it left in the group is killed and
        /// the group forgotten right here, so a later `Drop` can never signal a group id the kernel has reused.
        pub fn is_alive(&mut self) -> bool {
            match self.child.try_wait() {
                Ok(None) => true,
                Ok(Some(_)) => {
                    drop(self.job.take());
                    false
                }
                Err(_) => false,
            }
        }
    }

    impl Drop for PersistentChild {
        fn drop(&mut self) {
            if let Some(job) = self.job.take() { finish(job, &mut self.child); }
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
    fn research_env_probe() -> Command {
        let mut command = node("console.log(('TAVILY_API_KEY_FILE' in process.env || 'TAVILY_API_KEY' in process.env ? 'present' : 'absent') + ':' + (process.env.AETHER_TEST_KEEP === 'kept' ? 'kept' : 'lost'))");
        command.env("TAVILY_API_KEY", "synthetic-test").env("TAVILY_API_KEY_FILE", "synthetic-path-not-opened").env("AETHER_TEST_KEEP", "kept");
        command
    }

    // --- PersistentChild line bound (AGY's ACP frames and the Claude native stream both read through it) ---
    /// Waits for the next result of `recv_line`, bounded: a hung reader fails the test instead of hanging it.
    fn next(child: &PersistentChild) -> Result<Vec<u8>, std::sync::mpsc::RecvTimeoutError> { child.recv_line(Duration::from_secs(20)) }
    #[test]
    fn persistent_child_keeps_delivering_lines_in_order_and_the_unterminated_last_one() {
        // Preserve (AGY's path): small frames in order, then a last line without newline, then the end.
        let child = PersistentChild::spawn(node("process.stdout.write('one'+String.fromCharCode(10)+'{}'+String.fromCharCode(13)+String.fromCharCode(10)+'last')")).unwrap();
        assert_eq!(next(&child).unwrap(), b"one\n");
        assert_eq!(next(&child).unwrap(), [b'{', b'}', 13, 10]);
        assert_eq!(next(&child).unwrap(), b"last");
        assert_eq!(next(&child), Err(std::sync::mpsc::RecvTimeoutError::Disconnected));
    }
    #[test]
    fn a_line_just_under_the_bound_is_delivered_and_one_over_it_is_an_error_not_a_line() {
        let limit = 1000;
        let feed = |bytes: Vec<u8>| line_reader(std::io::Cursor::new(bytes), limit);
        let wait = Duration::from_secs(5);
        // Exactly the limit, newline included: delivered whole; the next line still comes.
        let mut at = vec![b'a'; limit - 1]; at.push(b'\n'); at.extend_from_slice(b"next\n");
        let rx = feed(at);
        assert_eq!(rx.recv_timeout(wait).unwrap().unwrap().len(), limit);
        assert_eq!(rx.recv_timeout(wait).unwrap().unwrap(), b"next\n");
        // One byte more: only the terminal error, and the line after it is never read.
        let mut over = vec![b'a'; limit]; over.push(b'\n'); over.extend_from_slice(b"after\n");
        let rx = feed(over);
        assert_eq!(rx.recv_timeout(wait).unwrap(), Err(()));
        assert!(rx.recv_timeout(wait).is_err(), "nothing follows the terminal error");
        // No newline at all and far past the limit: the same.
        let rx = feed(vec![b'x'; limit * 50]);
        assert_eq!(rx.recv_timeout(wait).unwrap(), Err(()));
    }
    #[test]
    fn a_child_that_streams_without_a_newline_gets_a_prompt_error_and_is_stopped() {
        // 40 MiB with no newline, written in 1 MiB chunks: the reader gives up at MAX_LINE_BYTES instead of buffering it all.
        let child = PersistentChild::spawn(node("const c=Buffer.alloc(1<<20,97);let i=0;const w=()=>{while(i<40){i++;if(!process.stdout.write(c))return process.stdout.once('drain',w)}};w();setInterval(()=>{},100)")).unwrap();
        let start = Instant::now();
        assert_eq!(next(&child), Err(std::sync::mpsc::RecvTimeoutError::Disconnected));
        assert!(start.elapsed() < Duration::from_secs(15), "{:?}", start.elapsed());
    }
    #[test]
    fn a_5_mib_line_with_its_newline_is_still_delivered_whole() {
        let child = PersistentChild::spawn(node("process.stdout.write(Buffer.concat([Buffer.alloc(5<<20,98),Buffer.from(String.fromCharCode(10))]))")).unwrap();
        let line = next(&child).unwrap();
        assert_eq!(line.len(), (5 << 20) + 1);
        assert!(line.starts_with(b"bbb") && line.ends_with(b"b\n"));
    }
    #[test]
    fn a_line_just_under_the_real_bound_arrives_through_the_child() {
        let child = PersistentChild::spawn(node("process.stdout.write(Buffer.concat([Buffer.alloc((8<<20)-1,99),Buffer.from(String.fromCharCode(10)),Buffer.from('ok'+String.fromCharCode(10))]))")).unwrap();
        assert_eq!(next(&child).unwrap().len(), MAX_LINE_BYTES);
        assert_eq!(next(&child).unwrap(), b"ok\n");
    }
    #[test]
    fn a_child_that_outruns_an_idle_consumer_blocks_on_its_pipe_and_every_line_arrives_in_order() {
        // 300 lines of 100 KB (30 MB, far past the 64-line queue) written with backpressure; the consumer starts reading after 3 s.
        let child = PersistentChild::spawn(node("const n=300;let i=0;const w=()=>{while(i<n){const l=Buffer.from(String(i).padStart(4,'0')+'x'.repeat(100000-5)+String.fromCharCode(10));i++;if(!process.stdout.write(l))return process.stdout.once('drain',w)}};w()")).unwrap();
        std::thread::sleep(Duration::from_secs(3));
        for i in 0..300 {
            let line = next(&child).unwrap_or_else(|e| panic!("line {i}: {e:?}"));
            assert_eq!(line.len(), 100_000, "line {i}");
            assert!(line.starts_with(format!("{i:04}").as_bytes()) && line.ends_with(b"x\n"), "line {i} out of order");
        }
        assert_eq!(next(&child), Err(std::sync::mpsc::RecvTimeoutError::Disconnected));
    }
    #[test]
    fn close_stdin_gives_the_child_eof_and_a_second_close_or_a_later_write_is_harmless() {
        // The child answers only once stdin ends: a newline alone never makes it speak.
        let mut child = PersistentChild::spawn(node("let d='';process.stdin.on('data',c=>d+=c);process.stdin.on('end',()=>console.log('read:'+d.trim()))")).unwrap();
        child.write_line(b"hello").unwrap();
        child.close_stdin();
        child.close_stdin();
        assert_eq!(child.write_line(b"late"), Err(Failure::Io));
        assert_eq!(next(&child).unwrap(), b"read:hello\n");
        assert_eq!(next(&child), Err(std::sync::mpsc::RecvTimeoutError::Disconnected));
    }
    #[test]
    fn tavily_path_is_not_passed_to_inference_cli() {
        let out = run_with_input(research_env_probe(), b"", &AtomicBool::new(false), Duration::from_secs(5), 100).unwrap();
        assert!(out.success);
        assert_eq!(out.bytes, b"absent:kept\n");
    }

    #[test]
    fn tavily_path_is_not_passed_to_persistent_cli() {
        let child = PersistentChild::spawn(research_env_probe()).unwrap();
        assert_eq!(child.recv_line(Duration::from_secs(5)).unwrap(), b"absent:kept\n");
    }

    #[test]
    fn tavily_path_is_not_passed_to_related_cli_tools() {
        let out = run(research_env_probe(), &AtomicBool::new(false), Duration::from_secs(5), 100).unwrap();
        assert_eq!(out, b"absent:kept\n");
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
    /// True once the process no longer exists, or only as a zombie nobody has reaped yet.
    #[cfg(unix)]
    fn dead(pid: i32) -> bool {
        if unsafe { libc::kill(pid, 0) } != 0 { return true; }
        std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| stat.rsplit(')').next().is_some_and(|rest| rest.trim_start().starts_with('Z')))
    }
    #[cfg(unix)]
    fn dead_soon(pid: i32) -> bool {
        (0..150).any(|_| { if dead(pid) { return true; } std::thread::sleep(Duration::from_millis(20)); false })
    }
    /// A shell that leaves a sleeping grandchild behind; both pids are written to files.
    #[cfg(unix)]
    fn shell_with_grandchild(wait: &str) -> (Command, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("aether-opencode-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = format!("sleep 60 & echo $! > '{d}/child'; echo $$ > '{d}/leader'; {wait}", d = dir.display());
        let mut c = Command::new("/bin/sh"); c.args(["-c", &script]); (c, dir)
    }
    #[cfg(unix)]
    fn pid_in(dir: &std::path::Path, name: &str) -> i32 {
        (0..100).find_map(|_| { std::thread::sleep(Duration::from_millis(20)); std::fs::read_to_string(dir.join(name)).ok()?.trim().parse().ok() }).expect("pid file")
    }
    /// A reaped process has no /proc entry at all (a zombie keeps one).
    #[cfg(target_os = "linux")]
    fn reaped(pid: i32) -> bool { !std::path::Path::new(&format!("/proc/{pid}")).exists() }
    #[cfg(unix)]
    #[test]
    fn unix_timeout_kills_the_whole_group_and_reaps_the_leader() {
        let (command, dir) = shell_with_grandchild("wait");
        assert_eq!(run(command, &AtomicBool::new(false), Duration::from_millis(600), 100), Err(Failure::Timeout));
        let (leader, child) = (pid_in(&dir, "leader"), pid_in(&dir, "child"));
        assert!(dead_soon(child), "the grandchild must die with the group");
        #[cfg(target_os = "linux")]
        assert!(reaped(leader), "the leader must be reaped, not left a zombie");
        let _ = (leader, std::fs::remove_dir_all(dir));
    }
    #[cfg(unix)]
    #[test]
    fn unix_stop_kills_the_whole_group_and_reaps_the_leader() {
        let (command, dir) = shell_with_grandchild("wait");
        let stop = Arc::new(AtomicBool::new(false));
        let gate = stop.clone();
        let signal = std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(600)); gate.store(true, Ordering::SeqCst); });
        assert_eq!(run_with_input(command, b"x", &stop, Duration::from_secs(10), 100).err(), Some(Failure::Stopped));
        signal.join().unwrap();
        let (leader, child) = (pid_in(&dir, "leader"), pid_in(&dir, "child"));
        assert!(dead_soon(child), "the grandchild must die with the group");
        #[cfg(target_os = "linux")]
        assert!(reaped(leader), "the leader must be reaped");
        let _ = (leader, std::fs::remove_dir_all(dir));
    }
    #[cfg(unix)]
    #[test]
    fn unix_a_descendant_left_behind_by_an_exited_child_is_killed() {
        let (command, dir) = shell_with_grandchild("sleep 0.3");
        let out = run_with_input(command, b"", &AtomicBool::new(false), Duration::from_secs(5), 100).unwrap();
        assert!(out.success);
        assert!(dead_soon(pid_in(&dir, "child")), "descendant must terminate with the group");
        let _ = std::fs::remove_dir_all(dir);
    }
    #[cfg(unix)]
    #[test]
    fn unix_persistent_child_exchanges_lines_and_dies_with_its_group_on_drop() {
        let (command, dir) = shell_with_grandchild("while read l; do echo \"got $l\"; done");
        let mut child = PersistentChild::spawn(command).unwrap();
        child.write_line(b"hello").unwrap();
        assert_eq!(child.recv_line(Duration::from_secs(5)).unwrap(), b"got hello\n");
        assert!(child.is_alive());
        let (leader, grandchild) = (pid_in(&dir, "leader"), pid_in(&dir, "child"));
        drop(child);
        assert!(dead_soon(grandchild));
        #[cfg(target_os = "linux")]
        assert!(reaped(leader), "the leader must be reaped");
        let _ = (leader, std::fs::remove_dir_all(dir));
    }
    #[cfg(unix)]
    #[test]
    fn unix_a_leader_that_exited_is_not_alive_and_what_it_left_in_the_group_dies_at_once() {
        // The leader exits by itself after 0.3 s and leaves the sleeping grandchild; nobody drops the child meanwhile.
        let (command, dir) = shell_with_grandchild("sleep 0.3");
        let mut child = PersistentChild::spawn(command).unwrap();
        let grandchild = pid_in(&dir, "child");
        let started = Instant::now();
        while child.is_alive() {
            assert!(started.elapsed() < Duration::from_secs(10), "the leader never exited");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(dead_soon(grandchild), "is_alive() saw the exit, so the group must be gone before the child is dropped");
        assert!(!child.is_alive());
        drop(child);
        let _ = std::fs::remove_dir_all(dir);
    }
    #[cfg(unix)]
    #[test]
    fn unix_never_reports_unsupported() {
        let missing = || Command::new("agent-radar-nonexistent-synthetic-command");
        assert_eq!(run(missing(), &AtomicBool::new(false), Duration::from_secs(1), 100), Err(Failure::Io));
        assert!(PersistentChild::spawn(missing()).err() == Some(Failure::Io));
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
