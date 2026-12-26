//! Bounded pipes. Only the caller consults the cancellation closure. A blocked
//! write or read can never prevent it from terminating the job.
use super::*;
use crate::terminal::{protocol::read_frame, sys::Job};
use std::{
    io::{BufReader, Write},
    process::{Child, Stdio},
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
const IO: &str = "Falló el canal del ejecutor";
const JOB: &str = "No se pudo confinar el árbol del ejecutor";
const POLL: Duration = Duration::from_millis(25);
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(u64::MAX, |d| d.as_millis() as u64)
}
fn check(deadline: u64, stop: &dyn Fn() -> bool) -> Result<(), String> {
    if stop() {
        Err("Intento cancelado".into())
    } else if now() >= deadline {
        Err("Plazo del intento agotado".into())
    } else {
        Ok(())
    }
}
#[cfg(windows)]
mod platform {
    use super::*;
    use std::os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    };
    use windows_sys::Win32::System::JobObjects::*;
    #[link(name = "ntdll")]
    extern "system" {
        fn NtResumeProcess(process: *mut std::ffi::c_void) -> i32;
    }
    // sys::Job owns kill-on-close. A nested accounting job lets us verify zero
    // active descendants without exposing the terminal host's private handle.
    pub struct Count(OwnedHandle);
    pub fn prepare(cmd: &mut Command) {
        cmd.creation_flags(0x0800_0004);
    }
    pub fn attach(child: &Child, job: &Job) -> Result<Count, String> {
        let handle = child.as_raw_handle();
        job.assign(handle).map_err(|_| JOB)?;
        // SAFETY: process stays alive and suspended until both jobs own it; the new
        // handle is non-null, owned once, and closed by OwnedHandle.
        unsafe {
            let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if h.is_null() {
                return Err(JOB.into());
            }
            let counter = Count(OwnedHandle::from_raw_handle(h));
            if AssignProcessToJobObject(h, handle) == 0 || NtResumeProcess(handle) < 0 {
                return Err(JOB.into());
            }
            Ok(counter)
        }
    }
    impl Count {
        pub fn empty(&self) -> bool {
            let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            // SAFETY: correct class and matching fixed-size output buffer.
            unsafe {
                QueryInformationJobObject(
                    self.0.as_raw_handle(),
                    JobObjectBasicAccountingInformation,
                    (&mut info as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                    std::mem::size_of_val(&info) as u32,
                    std::ptr::null_mut(),
                ) != 0
                    && info.ActiveProcesses == 0
            }
        }
    }
}
#[cfg(unix)]
mod platform {
    use super::*;
    use std::os::unix::process::CommandExt;
    pub struct Count(i32);
    pub fn prepare(cmd: &mut Command) {
        cmd.process_group(0);
    }
    pub fn attach(child: &Child, job: &Job) -> Result<Count, String> {
        job.assign(child.id()).map_err(|_| JOB)?;
        Ok(Count(child.id() as i32))
    }
    impl Count {
        pub fn empty(&self) -> bool {
            // Signal zero probes existence only. EPERM is not proof of absence.
            unsafe {
                libc::kill(-self.0, 0) < 0
                    && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
            }
        }
    }
}
pub(super) struct Session<'a> {
    child: Child,
    job: Job,
    count: platform::Count,
    deadline: u64,
    stop: &'a dyn Fn() -> bool,
    once: bool,
    tx: Option<SyncSender<String>>,
    rx: Receiver<Result<Vec<u8>, String>>,
    cancel: Option<Value>,
    done: bool,
}
impl<'a> Session<'a> {
    pub fn start(
        cmd: &mut Command,
        deadline: u64,
        stop: &'a dyn Fn() -> bool,
        once: bool,
    ) -> Result<Self, String> {
        check(deadline, stop)?;
        let job = Job::new().map_err(|_| JOB)?;
        platform::prepare(cmd);
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "No se pudo iniciar el ejecutor")?;
        let count = match platform::attach(&child, &job) {
            Ok(c) => c,
            Err(e) => {
                let _ = child.kill();
                let _ = child.try_wait();
                return Err(e);
            }
        };
        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let (tx, input) = mpsc::sync_channel::<String>(2);
        let (output, rx) = mpsc::sync_channel(4);
        let session = Self {
            job,
            child,
            count,
            deadline,
            stop,
            once,
            tx: Some(tx),
            rx,
            cancel: None,
            done: false,
        };
        thread::Builder::new()
            .spawn(move || {
                for line in input {
                    if writeln!(stdin, "{line}").is_err() || stdin.flush().is_err() {
                        break;
                    }
                }
            })
            .map_err(|_| IO)?;
        thread::Builder::new()
            .spawn(move || loop {
                match read_frame(&mut stdout, 4 * 1024 * 1024) {
                    Ok(Some(line)) => {
                        if output.send(Ok(line)).is_err() {
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(_) => {
                        let _ = output.send(Err(IO.into()));
                        break;
                    }
                }
            })
            .map_err(|_| IO)?;
        Ok(session)
    }
    fn next_line(&self) -> Result<Option<Vec<u8>>, String> {
        loop {
            check(self.deadline, self.stop)?;
            match self.rx.recv_timeout(POLL) {
                Ok(line) => return line.map(Some),
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(None),
                Err(_) => {}
            }
        }
    }
    pub fn finish(&mut self) -> Result<(), String> {
        self.tx.take();
        let mut eof = false;
        let start = Instant::now();
        loop {
            check(self.deadline, self.stop)?;
            if let Some(status) = self.child.try_wait().map_err(|_| IO)? {
                if !status.success() {
                    return Err(format!("El ejecutor terminó con error: {status}"));
                }
                if eof && self.count.empty() {
                    self.done = true;
                    return Ok(());
                }
            }
            if start.elapsed() > Duration::from_secs(3) {
                return Err(BLOCK.into());
            }
            match self.rx.recv_timeout(POLL) {
                Ok(line) => {
                    if !line?.is_empty() {
                        return Err(INVALID.into());
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    eof = true;
                    thread::sleep(POLL)
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }
}
impl Wire for Session<'_> {
    fn send(&mut self, line: String) -> Result<(), String> {
        check(self.deadline, self.stop)?;
        self.tx.as_ref().ok_or(IO)?.try_send(line).map_err(|_| IO)?;
        if self.once {
            self.tx.take();
        }
        Ok(())
    }
    fn recv(&mut self) -> Result<Value, String> {
        let line = self.next_line()?.ok_or(IO)?;
        serde_json::from_slice(&line).map_err(|_| INVALID.into())
    }
    fn cancel_with(&mut self, frame: Value) {
        self.cancel = Some(frame)
    }
}
impl Drop for Session<'_> {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        if let (Some(tx), Some(frame)) = (self.tx.take(), self.cancel.take()) {
            let _ = tx.try_send(frame.to_string());
            thread::sleep(POLL)
        }
        let _ = self.job.terminate(1);
        let _ = self.child.kill();
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(1) {
            if matches!(self.child.try_wait(), Ok(Some(_))) && self.count.empty() {
                break;
            }
            thread::sleep(POLL)
        }
    }
}
pub(super) fn version(
    cmd: &mut Command,
    deadline: u64,
    stop: &dyn Fn() -> bool,
) -> Result<String, String> {
    let mut s = Session::start(cmd, deadline.min(now().saturating_add(10_000)), stop, true)?;
    s.tx.take();
    let mut version = None;
    while let Some(line) = s.next_line()? {
        let line = std::str::from_utf8(&line).map_err(|_| INVALID)?;
        if version.is_none() {
            version = line
                .split_whitespace()
                .map(|t| t.trim_start_matches('v'))
                .find(|t| {
                    t.len() <= 80
                        && safe(t)
                        && t.split('.')
                            .take_while(|n| n.parse::<u32>().is_ok())
                            .count()
                            >= 2
                })
                .map(str::to_owned)
        }
    }
    s.finish()?;
    version.ok_or("No se pudo comprobar la versión del ejecutor".into())
}
