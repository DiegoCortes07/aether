//! One-shot launch failure bookkeeping. Only failures that prove the agent was not
//! spawned can end a running attempt here; post-spawn uncertainty stays intact.

#[cfg(test)]
mod tests;

use super::{overflow, programs, write_status, AgentNode, AgentPolicy, ERRORS, FILE_SIZE_SIGNAL, MAX_LOG_BYTES,
    SIGNAL, SIGXFSZ_NOTE, STDERR_TAIL_BYTES};
use std::{fs::File, io, process::{Child, ExitStatus}, sync::mpsc, thread, time::{Duration, Instant}};

/// Open all outputs exclusively under the original attempt before spawning. No path is reopened to write.
pub(super) struct Logs { events: File, errors: File, signal: File, live: File }

impl Logs {
    pub(super) fn create(dir: &std::path::Path) -> io::Result<Self> {
        use std::os::unix::fs::OpenOptionsExt;
        let create = |name: &str| std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(dir.join(name));
        Ok(Self { events: create("agent.log")?, errors: create(ERRORS)?, signal: create(SIGNAL)?, live: create(overflow::NAME)? })
    }
}

/// One completion per pipe. Never join a reader unconditionally: a descendant may still have the write end.
pub(super) struct Drains {
    events: mpsc::Receiver<io::Result<()>>,
    stderr: mpsc::Receiver<io::Result<Vec<u8>>>,
    errors: File,
    signal: File,
}

impl Drains {
    pub(super) fn start(child: &mut Child, logs: Logs) -> io::Result<Self> {
        let Logs { events: log, live, errors, signal } = logs;
        let output = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
        let stderr = child.stderr.take().ok_or(io::ErrorKind::BrokenPipe)?;
        let (recorded, events) = mpsc::channel();
        let (captured, tail) = mpsc::channel();
        thread::Builder::new().name("agent-events".into()).spawn(move || {
            let _ = recorded.send(programs::record(output, log, MAX_LOG_BYTES, &live));
        })?;
        thread::Builder::new().name("agent-errors".into()).spawn(move || {
            let _ = captured.send(programs::capture_stderr(stderr));
        })?;
        Ok(Self { events, stderr: tail, errors, signal })
    }

    pub(super) fn finish(self, timeout: Duration, exit: &ExitStatus) -> bool {
        let deadline = Instant::now() + timeout;
        let Ok(Ok(tail)) = self.stderr.recv_timeout(timeout) else { return false };
        if write_errors(self.errors, self.signal, &tail, exit).is_err() { return false; }
        matches!(self.events.recv_timeout(deadline.saturating_duration_since(Instant::now())), Ok(Ok(())))
    }
}

/// Keep the human-readable tail, but record the observed cause separately from provider bytes.
fn write_errors(mut file: impl io::Write, mut signal: impl io::Write, tail: &[u8], exit: &ExitStatus) -> io::Result<()> {
    use std::os::unix::process::ExitStatusExt;
    let note = if exit.signal() == Some(libc::SIGXFSZ) {
        signal.write_all(FILE_SIZE_SIGNAL)?;
        signal.flush()?;
        SIGXFSZ_NOTE
    } else { "" };
    let skip = tail.len().saturating_sub(STDERR_TAIL_BYTES - note.len());
    file.write_all(&tail[skip..])?;
    file.write_all(note.as_bytes())?;
    file.flush()
}

/// The longest handoff in the JSON message of Antigravity, where each character takes two at most, with the fixed text
/// around it.
const MAX_INPUT_BYTES: usize = 2 * aether_run::agent::MAX_HANDOFF_BYTES + 8 * 1024;
/// What a new pipe of Linux holds.
const PIPE_BYTES: usize = 64 * 1024;

/// The Linux child receives its input in one write to a fresh, empty pipe, made
/// larger first when the input does not fit in an ordinary one.
/// Never block the worker (or hold the cancellation fence) waiting for the agent
/// to consume input. A short write cannot be replayed safely.
pub(super) fn deliver(
    mut sink: impl std::io::Write + std::os::unix::io::AsRawFd,
    input: &[u8],
) -> Result<(), ()> {
    if input.is_empty() || input.len() > MAX_INPUT_BYTES {
        return Err(());
    }
    if input.len() > PIPE_BYTES { enlarge(&sink, input.len())?; }
    crate::control::nonblocking(&sink)?;
    if sink.write(input).map_err(|_| ())? != input.len() { return Err(()); }
    sink.flush().map_err(|_| ())
}

/// Linux lets any account have pipes of up to 1 MiB. Without the room nothing is written.
#[cfg(target_os = "linux")]
fn enlarge(pipe: &impl std::os::unix::io::AsRawFd, bytes: usize) -> Result<(), ()> {
    let wanted = libc::c_int::try_from(bytes.next_power_of_two()).map_err(|_| ())?;
    // SAFETY: the pipe remains borrowed and open for the call, which takes and returns only integers.
    let size = unsafe { libc::fcntl(pipe.as_raw_fd(), libc::F_SETPIPE_SZ, wanted) };
    if usize::try_from(size).is_ok_and(|size| size >= bytes) { Ok(()) } else { Err(()) }
}

#[cfg(not(target_os = "linux"))]
fn enlarge(_: &impl std::os::unix::io::AsRawFd, _: usize) -> Result<(), ()> { Err(()) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Supervision<T> {
    Exited(T),
    Expired,
    Failed,
}

/// Deadline-first polling keeps the process wait interruptible by the sealed
/// clock. The poll closure must be nonblocking; tests inject all three steps.
pub(super) fn supervise_checked<T>(
    mut in_time: impl FnMut() -> bool,
    mut poll: impl FnMut() -> Result<Option<T>, ()>,
    mut pause: impl FnMut(),
) -> Supervision<T> {
    loop {
        if !in_time() { return Supervision::Expired; }
        match poll() {
            Ok(Some(value)) => return if in_time() { Supervision::Exited(value) } else { Supervision::Expired },
            Ok(None) => pause(),
            Err(()) => return Supervision::Failed,
        }
    }
}

#[cfg(test)]
pub(super) fn supervise<T>(
    in_time: impl FnMut() -> bool,
    poll: impl FnMut() -> Result<Option<T>, ()>,
    pause: impl FnMut(),
) -> Result<T, ()> {
    match supervise_checked(in_time, poll, pause) {
        Supervision::Exited(value) => Ok(value),
        Supervision::Expired | Supervision::Failed => Err(()),
    }
}

pub(super) fn policy_matches(approved: &AgentPolicy, current: &AgentPolicy) -> bool {
    approved == current
}

#[cfg(test)]
pub(super) fn fail_before_spawn(
    node: &AgentNode,
    run: &str,
    attempt: u32,
    epoch: u64,
    digest: &str,
) -> Result<i32, String> {
    fail_before_spawn_with_note(node, run, attempt, epoch, digest, "")
}

pub(super) fn fail_before_spawn_with_note(
    node: &AgentNode,
    run: &str,
    attempt: u32,
    epoch: u64,
    digest: &str,
    note: &str,
) -> Result<i32, String> {
    if !super::valid_identity(run, attempt, epoch, digest) {
        return Err("invalid agent attempt identity".into());
    }
    let guard = node.guard().map_err(|_| "agent state busy before launch")?;
    let (mut status, _) = node.checked(run, Some(digest), false)
        .map_err(|_| "agent identity changed before launch")?;
    if status.state == "running" || status.state == "accepted" {
        let dir = node.run_dir(run, attempt);
        write_pre_spawn_note(&dir, note);
        status.state = "ended".into();
        status.reason = Some("agent_failed".into());
        status.exit_code = None;
        status.quota_until_ms = None;
        write_status(&dir, &status)
            .map_err(|_| "agent failure state unavailable")?;
    }
    drop(guard);
    Err("agent failed before process creation".into())
}

/// Persists a redacted pre-spawn diagnostic to `agent.err` without following symlinks or
/// overwriting any non-empty or non-private file.
fn write_pre_spawn_note(dir: &std::path::Path, note: &str) {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let cleaned = crate::redact::redact_plain(note);
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return;
    }
    let mut end = trimmed.len().min(STDERR_TAIL_BYTES);
    while end > 0 && !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    let bytes = &trimmed.as_bytes()[..end];
    if bytes.is_empty() {
        return;
    }
    let path = dir.join(ERRORS);
    let mut file = match std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&path)
    {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
            let Ok(file) = std::fs::OpenOptions::new()
                .write(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
                .open(&path)
            else {
                return;
            };
            let Ok(meta) = file.metadata() else { return };
            if !crate::private_state::private_regular(&meta) || meta.len() != 0 {
                return;
            }
            file
        }
        Err(_) => return,
    };
    let _ = file.write_all(bytes);
    let _ = file.flush();
}

/// The sealed execution permit elapsed while the child was running and the
/// wrapper stopped it. Record `permit_elapsed` only if the attempt is still
/// `running` (never overwrite `stopping`, `attended`, `waiting`, or `ended`).
pub(super) fn expire_after_spawn(
    node: &AgentNode,
    run: &str,
    attempt: u32,
    epoch: u64,
    digest: &str,
) -> Result<i32, String> {
    if !super::valid_identity(run, attempt, epoch, digest) {
        return Err("invalid agent attempt identity".into());
    }
    let _guard = node.guard().map_err(|_| "agent state busy after launch")?;
    let (mut status, _) = node.checked(run, Some(digest), false)
        .map_err(|_| "agent identity changed after launch")?;
    if status.state == "running" {
        let dir = node.run_dir(run, attempt);
        status.state = "ended".into();
        status.reason = Some("permit_elapsed".into());
        status.exit_code = None;
        status.quota_until_ms = None;
        write_status(&dir, &status)
            .map_err(|_| "agent expiry state unavailable")?;
    }
    Err("agent permit expired".into())
}

/// A child exists or may have exited, but no authoritative completion was
/// observed. Validate identity while leaving state untouched.
pub(super) fn post_spawn_uncertain(
    node: &AgentNode,
    run: &str,
    attempt: u32,
    epoch: u64,
    digest: &str,
) -> Result<i32, String> {
    if !super::valid_identity(run, attempt, epoch, digest) {
        return Err("invalid agent attempt identity".into());
    }
    let _guard = node.guard().map_err(|_| "agent state busy after launch")?;
    let _ = node.checked(run, Some(digest), false)
        .map_err(|_| "agent identity changed after launch")?;
    Err("agent process outcome uncertain".into())
}
