//! Small, bounded control-process runner for fixed Linux node commands.

use std::{
    io::{self, Read},
    os::unix::{io::AsRawFd, process::CommandExt},
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

#[cfg(test)]
mod tests;

const POLL_MILLIS: i32 = 25;

#[derive(Debug)]
pub(super) enum Failure {
    Launch,
    Io,
    TimedOut,
    OutputTooLarge,
}

pub(super) struct Output {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
}

pub(crate) struct OutputWithStderr {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    #[allow(dead_code)]
    pub stdout_truncated: bool,
    #[allow(dead_code)]
    pub stderr_truncated: bool,
}

/// Only call for the owned end of a private pipe, never for inherited stdio.
pub(super) fn nonblocking(pipe: &impl AsRawFd) -> Result<(), ()> {
    let fd = pipe.as_raw_fd();
    // SAFETY: the pipe remains borrowed and open for both fcntl calls.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(());
    }
    Ok(())
}

/// Runs one fixed program with a cleared environment and bounded stdout.
/// The process group is killed on timeout or output overflow; no pipe-reader
/// threads are joined, so an inherited pipe cannot hang a caller.
pub(super) fn run(
    program: &Path,
    args: &[&str],
    env: &[(&str, &str)],
    timeout: Duration,
    max_stdout: usize,
) -> Result<Output, Failure> {
    if !program.is_absolute() { return Err(Failure::Launch); }
    if timeout.is_zero() { return Err(Failure::TimedOut); }
    let deadline = Instant::now().checked_add(timeout).ok_or(Failure::TimedOut)?;
    let mut command = Command::new(program);
    command.args(args).env_clear();
    for (name, value) in env {
        command.env(name, value);
    }
    let mut child = command
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Failure::Launch)?;
    let mut stdout = child.stdout.take().ok_or_else(|| {
        terminate(&mut child);
        Failure::Io
    })?;
    let fd = stdout.as_raw_fd();
    if nonblocking(&stdout).is_err() {
        terminate(&mut child);
        return Err(Failure::Io);
    }

    let mut captured = Vec::with_capacity(max_stdout.min(4096));
    let mut buffer = [0_u8; 4096];
    let mut eof = false;
    loop {
        if timed_out(Instant::now(), deadline) {
            terminate(&mut child);
            return Err(Failure::TimedOut);
        }
        if !eof {
            match stdout.read(&mut buffer) {
                Ok(0) => eof = true,
                Ok(count) => {
                    if !append_bounded(&mut captured, &buffer[..count], max_stdout) {
                        terminate(&mut child);
                        return Err(Failure::OutputTooLarge);
                    }
                    continue;
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => {
                    terminate(&mut child);
                    return Err(Failure::Io);
                }
            }
        }
        if eof {
            // Reap only after draining. An EAGAIN followed by a fast exit
            // does not mean the child wrote nothing. Keeping the leader
            // unreaped also prevents PID reuse while a descendant holds
            // stdout and the process-group deadline may still fire.
            match child.try_wait() {
                Ok(Some(status)) => return Ok(Output { status, stdout: captured }),
                Ok(None) => std::thread::sleep(Duration::from_millis(POLL_MILLIS as u64)),
                Err(_) => {
                    terminate(&mut child);
                    return Err(Failure::Io);
                }
            }
            continue;
        }
        let mut descriptor = libc::pollfd { fd, events: libc::POLLIN | libc::POLLHUP, revents: 0 };
        let result = unsafe { libc::poll(&mut descriptor, 1, POLL_MILLIS) };
        if result < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            terminate(&mut child);
            return Err(Failure::Io);
        }
    }
}

fn terminate(child: &mut Child) {
    let group = child.id() as libc::pid_t;
    unsafe { libc::kill(-group, libc::SIGKILL); }
    let _ = child.kill();
    let _ = child.wait();
}

fn append_bounded(captured: &mut Vec<u8>, bytes: &[u8], maximum: usize) -> bool {
    let Some(next) = captured.len().checked_add(bytes.len()) else { return false; };
    if next > maximum { return false; }
    captured.extend_from_slice(bytes);
    true
}

fn timed_out(now: Instant, deadline: Instant) -> bool { now >= deadline }

/// Runs one fixed program with a cleared environment and bounded concurrent capture of both
/// stdout and stderr. Both pipes are drained with `poll()` so neither stream can stall the other.
/// Excess output beyond `max_stdout`/`max_stderr` is marked truncated while draining up to a hard
/// ceiling; runaway output or deadline expiry kills the entire process group.
pub(crate) fn run_capturing(
    program: &Path,
    args: &[&str],
    env: &[(&str, &str)],
    timeout: Duration,
    max_stdout: usize,
    max_stderr: usize,
) -> Result<OutputWithStderr, Failure> {
    if !program.is_absolute() {
        return Err(Failure::Launch);
    }
    if timeout.is_zero() {
        return Err(Failure::TimedOut);
    }
    let deadline = Instant::now().checked_add(timeout).ok_or(Failure::TimedOut)?;
    let mut command = Command::new(program);
    command.args(args).env_clear();
    for (name, value) in env {
        command.env(name, value);
    }
    let mut child = command
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| Failure::Launch)?;
    let mut stdout = child.stdout.take().ok_or_else(|| {
        terminate(&mut child);
        Failure::Io
    })?;
    let mut stderr = child.stderr.take().ok_or_else(|| {
        terminate(&mut child);
        Failure::Io
    })?;
    if nonblocking(&stdout).is_err() || nonblocking(&stderr).is_err() {
        terminate(&mut child);
        return Err(Failure::Io);
    }
    let out_fd = stdout.as_raw_fd();
    let err_fd = stderr.as_raw_fd();
    let mut out_buf = Vec::with_capacity(max_stdout.min(4096));
    let mut err_buf = Vec::with_capacity(max_stderr.min(4096));
    let (mut out_eof, mut err_eof) = (false, false);
    let (mut out_truncated, mut err_truncated) = (false, false);
    let (mut out_drained, mut err_drained) = (0usize, 0usize);
    let out_cap = max_stdout.saturating_mul(16).max(256 * 1024);
    let err_cap = max_stderr.saturating_mul(16).max(256 * 1024);

    loop {
        if timed_out(Instant::now(), deadline) {
            terminate(&mut child);
            return Err(Failure::TimedOut);
        }
        if !out_eof {
            if let Err(err) = drain_pipe(
                &mut stdout,
                &mut out_buf,
                max_stdout,
                &mut out_truncated,
                &mut out_drained,
                out_cap,
                &mut out_eof,
                deadline,
            ) {
                terminate(&mut child);
                return Err(err);
            }
        }
        if !err_eof {
            if let Err(err) = drain_pipe(
                &mut stderr,
                &mut err_buf,
                max_stderr,
                &mut err_truncated,
                &mut err_drained,
                err_cap,
                &mut err_eof,
                deadline,
            ) {
                terminate(&mut child);
                return Err(err);
            }
        }
        if out_eof && err_eof {
            match child.try_wait() {
                Ok(Some(status)) => {
                    return Ok(OutputWithStderr {
                        status,
                        stdout: out_buf,
                        stderr: err_buf,
                        stdout_truncated: out_truncated,
                        stderr_truncated: err_truncated,
                    });
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(POLL_MILLIS as u64)),
                Err(_) => {
                    terminate(&mut child);
                    return Err(Failure::Io);
                }
            }
            continue;
        }
        let mut fds = [
            libc::pollfd {
                fd: if out_eof { -1 } else { out_fd },
                events: libc::POLLIN | libc::POLLHUP,
                revents: 0,
            },
            libc::pollfd {
                fd: if err_eof { -1 } else { err_fd },
                events: libc::POLLIN | libc::POLLHUP,
                revents: 0,
            },
        ];
        let result = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, POLL_MILLIS) };
        if result < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            terminate(&mut child);
            return Err(Failure::Io);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn drain_pipe(
    pipe: &mut impl Read,
    captured: &mut Vec<u8>,
    max_bytes: usize,
    truncated: &mut bool,
    drained: &mut usize,
    hard_cap: usize,
    eof: &mut bool,
    deadline: Instant,
) -> Result<(), Failure> {
    let mut buffer = [0_u8; 4096];
    loop {
        if timed_out(Instant::now(), deadline) {
            return Err(Failure::TimedOut);
        }
        match pipe.read(&mut buffer) {
            Ok(0) => {
                *eof = true;
                return Ok(());
            }
            Ok(count) => {
                *drained = drained.saturating_add(count);
                if *drained > hard_cap {
                    return Err(Failure::OutputTooLarge);
                }
                let room = max_bytes.saturating_sub(captured.len());
                if room > 0 {
                    let take = count.min(room);
                    captured.extend_from_slice(&buffer[..take]);
                    if take < count {
                        *truncated = true;
                    }
                } else {
                    *truncated = true;
                }
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => return Ok(()),
            Err(_) => return Err(Failure::Io),
        }
    }
}

pub(super) fn parse_unit_state(success: bool, stdout: &[u8]) -> Result<crate::UnitState, ()> {
    if !success { return Err(()); }
    let value = std::str::from_utf8(stdout).map_err(|_| ())?.trim();
    match value {
        "active" | "activating" | "reloading" | "deactivating" => Ok(crate::UnitState::Active),
        "inactive" | "failed" => Ok(crate::UnitState::Inactive),
        _ => Err(()),
    }
}
