//! The POSIX counterpart of `win.rs`: the same names for what the terminal host and the contained runs need.
//!
//! A `Job` is a process group. The owner starts the child in its own group (`process_group(0)`, or `setsid` for a pty or
//! detached child, where the group id is the pid), `assign` records that group and `terminate` or `Drop` sends it
//! `SIGKILL`. The owner of the `Child` reaps it (`wait` / `try_wait`), so killing the group leaves no zombie of the
//! leader. Limit: a descendant that leaves the group on purpose (`setsid`, `setpgid`) escapes the kill, as there is no
//! kernel object here like a Windows job; a group id is also reusable once its last member is gone and reaped.
//! A pseudo-terminal child is a session leader (`setsid`), and an interactive shell puts every job in a group of its own
//! under job control: so the kill also reaches the rest of the leader's **session** (read from `/proc` on Linux), or a
//! background job would outlive the console and keep the pty open, and the host would never see the console end.

use std::ffi::OsStr;
use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicI32, Ordering};

/// A process group that is killed when terminated or dropped.
pub struct Job(AtomicI32);

impl Job {
    /// An empty job: nothing is killed until a process is assigned.
    pub fn new() -> io::Result<Job> {
        Ok(Job(AtomicI32::new(0)))
    }

    /// `pid` must be the leader of its own process group (the child was started with `process_group(0)` or `setsid`).
    pub fn assign(&self, pid: u32) -> io::Result<()> {
        match i32::try_from(pid) {
            Ok(group) if group > 1 => {
                self.0.store(group, Ordering::SeqCst);
                Ok(())
            }
            _ => Err(io::Error::new(io::ErrorKind::InvalidInput, "not a process group leader")),
        }
    }

    /// Kills every process of the group. `code` only exists for the Windows signature. A group that is already gone
    /// counts as killed. The job forgets the group once it has signalled it: a later `terminate` or the `Drop` sends
    /// nothing, so a group id the kernel has reused since can never be hit.
    pub fn terminate(&self, _code: u32) -> io::Result<()> {
        let group = self.0.swap(0, Ordering::SeqCst);
        if group == 0 {
            return Ok(());
        }
        signal_group(group)
    }
}

/// The processes whose session id is `session` (a pty child's pid), other than the leader itself: `/proc/<pid>/stat` reads
/// `pid (comm) state ppid pgrp session ...`. Where there is no `/proc` (other Unix) there is nobody to find.
fn session_members(session: i32) -> Vec<i32> {
    let Ok(entries) = std::fs::read_dir("/proc") else { return Vec::new() };
    entries
        .flatten()
        .filter_map(|entry| {
            let pid: i32 = entry.file_name().to_str()?.parse().ok()?;
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            let sid: i32 = stat.rsplit_once(')')?.1.split_whitespace().nth(3)?.parse().ok()?;
            (sid == session && pid != session).then_some(pid)
        })
        .collect()
}

/// SIGKILL to the process group `group` (already known to be `> 1`) and to what is left of the session it leads (none, unless
/// `group` is a session leader: no process can have a session id that is the pid of one that never led a session). A group that
/// is gone is success.
fn signal_group(group: i32) -> io::Result<()> {
    // Looked up before the kill, and once more after it for what was forked in between.
    let before = session_members(group);
    let killed = unsafe { libc::kill(-group, libc::SIGKILL) };
    let err = io::Error::last_os_error();
    for pid in before.into_iter().chain(session_members(group)) {
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
    if killed == 0 || err.raw_os_error() == Some(libc::ESRCH) { Ok(()) } else { Err(err) }
}

/// SIGKILL to the process group led by `pid` (a child started in its own group or session). Refuses a pid that is no
/// real group leader (`<= 1`: `kill(-1)` would reach every process of the user). A group that is gone is success.
pub fn kill_group(pid: u32) -> io::Result<()> {
    match i32::try_from(pid) {
        Ok(group) if group > 1 => signal_group(group),
        _ => Err(io::Error::new(io::ErrorKind::InvalidInput, "not a process group leader")),
    }
}

/// Kills what a pseudo-terminal child started (its whole group, which `portable_pty::Child::kill` does not: it only sends
/// SIGHUP, which a program may ignore) and reaps the child, so none is left a zombie. Bounded: never blocks for good.
pub fn kill_and_reap(child: &mut dyn portable_pty::Child) {
    let by_group = child.process_id().is_some_and(|pid| kill_group(pid).is_ok());
    if !by_group {
        let _ = child.kill();
    }
    let until = std::time::Instant::now() + std::time::Duration::from_millis(500);
    while !matches!(child.try_wait(), Ok(Some(_))) && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        let _ = self.terminate(1);
    }
}

/// Held for the life of the host; a second host for the same base dir sees it taken. The lock is an advisory lock on a
/// file in the runtime directory, released by the kernel when the process ends, however it ends.
pub struct InstanceLock(File);

impl Drop for InstanceLock {
    /// Unlocks on purpose instead of only closing: a child forked by another thread keeps a copy of the descriptor until
    /// its exec, and the lock belongs to the open file, so closing this end alone would leave it taken meanwhile.
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn lock_path(name: &str) -> io::Result<PathBuf> {
    let dir = crate::platform_paths::runtime_dir().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no runtime directory"))?;
    let file: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    Ok(dir.join(format!("{file}.lock")))
}

impl InstanceLock {
    /// `Ok(None)` when another process already holds the lock.
    pub fn acquire(name: &str) -> io::Result<Option<InstanceLock>> {
        let path = lock_path(name)?;
        if let Some(dir) = path.parent() {
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        }
        let file = OpenOptions::new().create(true).write(true).truncate(false).mode(0o600).open(&path)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(InstanceLock(file))),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(e),
        }
    }
}

pub fn random_bytes(buf: &mut [u8]) -> io::Result<()> {
    let mut filled = 0;
    while filled < buf.len() {
        let got = unsafe { libc::getrandom(buf[filled..].as_mut_ptr().cast(), buf.len() - filled, 0) };
        if got < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        filled += got as usize;
    }
    Ok(())
}

/// True when `path` (or the nearest folder of it that exists) is on NFS, CIFS or SMB.
pub fn is_remote_path(path: &Path) -> bool {
    const NFS: u32 = 0x6969;
    const SMB: u32 = 0x517B;
    const CIFS: u32 = 0xFF53_4D42;
    const SMB2: u32 = 0xFE53_4D42;
    let mut existing = path.to_path_buf();
    loop {
        if let Ok(c_path) = std::ffi::CString::new(std::os::unix::ffi::OsStrExt::as_bytes(existing.as_os_str())) {
            let mut stat: libc::statfs = unsafe { std::mem::zeroed() };
            if unsafe { libc::statfs(c_path.as_ptr(), &mut stat) } == 0 {
                return matches!(stat.f_type as u32, NFS | SMB | CIFS | SMB2);
            }
        }
        if !existing.pop() {
            return false;
        }
    }
}

/// Starts `exe args` in its own session with no stdio and `env` as its whole environment; returns the pid. A thread
/// reaps the child when it ends, so it never stays a zombie of this process; if this process ends first, init adopts it.
pub fn spawn_detached(exe: &Path, args: &[&OsStr], env: &[(String, String)], cwd: &Path, low_priority: bool) -> io::Result<u32> {
    let (pid, mut child) = spawn_detached_command(exe, args, env, cwd, low_priority)?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(pid)
}

/// Like `spawn_detached`, but hands back the `Child` so the caller can wait on it and read its exit status; whoever
/// holds it reaps it (`wait` / `try_wait`). Dropping it neither kills nor reaps the process.
#[allow(dead_code)] // The production observer spawner is currently Windows-only.
pub(crate) fn spawn_detached_with_handle(exe: &Path, args: &[&OsStr], env: &[(String, String)], cwd: &Path) -> io::Result<(u32, Child)> {
    spawn_detached_command(exe, args, env, cwd, false)
}

fn spawn_detached_command(exe: &Path, args: &[&OsStr], env: &[(String, String)], cwd: &Path, low_priority: bool) -> io::Result<(u32, Child)> {
    let mut command = Command::new(exe);
    command.args(args).current_dir(cwd).env_clear();
    command.envs(env.iter().map(|(k, v)| (k, v))).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    unsafe {
        command.pre_exec(move || {
            if libc::setsid() < 0 {
                return Err(io::Error::last_os_error());
            }
            if low_priority {
                lower_pty_host_priority();
            }
            Ok(())
        });
    }
    let child = command.spawn()?;
    Ok((child.id(), child))
}

/// Safe in `pre_exec`: no allocation or locks. The host's PTY subprocesses inherit the priorities.
pub(crate) fn lower_pty_host_priority() {
    unsafe {
        let nice = libc::getpriority(libc::PRIO_PROCESS, 0);
        let _ = libc::setpriority(libc::PRIO_PROCESS, 0, (nice + 10).min(19));
        // Linux best-effort class (2), lowest priority (7). Unsupported schedulers may ignore it.
        #[cfg(target_os = "linux")]
        let _ = libc::syscall(libc::SYS_ioprio_set, 1, 0, (2 << 13) | 7);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alive(pid: i32) -> bool {
        unsafe { libc::kill(pid, 0) == 0 }
    }


    #[test]
    fn kill_group_refuses_pids_that_are_no_group_leader_and_accepts_a_gone_group() {
        for pid in [0, 1, u32::MAX] {
            assert_eq!(kill_group(pid).unwrap_err().kind(), io::ErrorKind::InvalidInput, "{pid}");
        }
        let mut child = Command::new("true");
        std::os::unix::process::CommandExt::process_group(&mut child, 0);
        let mut child = child.spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        kill_group(pid).unwrap(); // reaped and gone (ESRCH): nothing to kill is not an error
    }

    #[test]
    fn a_pty_child_that_ignores_sighup_is_killed_with_its_group_and_reaped() {
        use portable_pty::{native_pty_system, CommandBuilder, PtySize};
        let dir = std::env::temp_dir().join(format!("aether-sys-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = format!("trap '' HUP; sleep 60 & echo $! > '{d}/grandchild'; echo $$ > '{d}/leader'; wait", d = dir.display());
        let pair = native_pty_system().openpty(PtySize { rows: 24, cols: 80, pixel_width: 0, pixel_height: 0 }).unwrap();
        let mut command = CommandBuilder::new("/bin/sh");
        command.args(["-c", &script]);
        let mut child = pair.slave.spawn_command(command).unwrap();
        drop(pair.slave);
        let pid_of = |name: &str| -> i32 {
            (0..200).find_map(|_| { std::thread::sleep(std::time::Duration::from_millis(20)); std::fs::read_to_string(dir.join(name)).ok()?.trim().parse().ok() }).expect("pid file")
        };
        let (leader, grandchild) = (pid_of("leader"), pid_of("grandchild"));
        assert_eq!(child.process_id(), Some(leader as u32));
        // What the old code did: SIGHUP only. The program shrugs it off.
        child.kill().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(alive(leader), "the premise: a program that ignores SIGHUP survives portable-pty's kill");
        kill_and_reap(&mut *child);
        assert!(wait_gone(grandchild), "the group must die with the leader");
        assert!(!std::path::Path::new(&format!("/proc/{leader}")).exists(), "the leader must be reaped, not a zombie");
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn killing_a_pty_child_also_ends_the_jobs_job_control_put_in_other_groups() {
        use portable_pty::{native_pty_system, CommandBuilder, PtySize};
        let dir = std::env::temp_dir().join(format!("aether-sys-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        // Job control (`set -m`) puts the background `sleep` in a group of its own, as an interactive shell does for every job.
        let script = format!("set -m; sleep 60 & echo $! > '{d}/job'; echo $$ > '{d}/leader'; wait", d = dir.display());
        let pair = native_pty_system().openpty(PtySize { rows: 24, cols: 80, pixel_width: 0, pixel_height: 0 }).unwrap();
        let mut command = CommandBuilder::new("bash");
        command.args(["-c", &script]);
        let mut child = pair.slave.spawn_command(command).unwrap();
        drop(pair.slave);
        let pid_of = |name: &str| -> i32 {
            (0..200).find_map(|_| { std::thread::sleep(std::time::Duration::from_millis(20)); std::fs::read_to_string(dir.join(name)).ok()?.trim().parse().ok() }).expect("pid file")
        };
        let (leader, job) = (pid_of("leader"), pid_of("job"));
        let group_of = |pid: i32| unsafe { libc::getpgid(pid) };
        assert_ne!(group_of(job), group_of(leader), "the premise: the job is not in the leader's group");
        let session_of = |pid: i32| std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap().rsplit_once(')').unwrap().1.split_whitespace().nth(3).unwrap().to_owned();
        assert_eq!(session_of(job), session_of(leader), "the premise: it is in the leader's session");
        kill_and_reap(&mut *child);
        assert!(wait_gone(job), "a job in the session's other group must die with the console");
        assert!(!std::path::Path::new(&format!("/proc/{leader}")).exists(), "the leader is reaped");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_job_refuses_the_group_ids_that_would_signal_everything() {
        // `kill(-1, SIGKILL)` reaches every process of the user: pid 1 (and 0) must never become a group. The group is
        // read back and cleared before any assertion, so even a failing run never signals anything.
        for pid in [0, 1] {
            let job = Job::new().unwrap();
            let result = job.assign(pid);
            let held = job.0.swap(0, Ordering::SeqCst);
            assert_eq!(result.as_ref().err().map(io::Error::kind), Some(io::ErrorKind::InvalidInput), "assign({pid})");
            assert_eq!(held, 0, "assign({pid}) must not store a group");
            job.terminate(1).unwrap();
        }
        let job = Job::new().unwrap();
        job.assign(2).unwrap();
        assert_eq!(job.0.swap(0, Ordering::SeqCst), 2, "the smallest real group is still accepted");
    }

    fn wait_gone(pid: i32) -> bool {
        for _ in 0..100 {
            if !alive(pid) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        false
    }

    /// A shell that starts a background `sleep` in its group and prints its pid, then sleeps itself.
    fn group_with_grandchild() -> (Child, i32) {
        let mut child = Command::new("/bin/sh").args(["-c", "sleep 60 & echo $!; sleep 60"]).stdout(Stdio::piped()).process_group(0).spawn().unwrap();
        let mut line = String::new();
        io::BufRead::read_line(&mut io::BufReader::new(child.stdout.take().unwrap()), &mut line).unwrap();
        (child, line.trim().parse().unwrap())
    }

    #[test]
    fn terminating_a_job_kills_the_group_and_the_leader_can_be_reaped() {
        let (mut child, grandchild) = group_with_grandchild();
        let job = Job::new().unwrap();
        job.assign(child.id()).unwrap();
        job.terminate(1).unwrap();
        assert!(child.wait().is_ok_and(|status| !status.success()));
        assert!(wait_gone(grandchild), "the grandchild survived the group kill");
        assert!(job.terminate(1).is_ok(), "a group that is already gone is not an error");
    }

    #[test]
    fn dropping_a_job_kills_the_group() {
        let (mut child, grandchild) = group_with_grandchild();
        let job = Job::new().unwrap();
        job.assign(child.id()).unwrap();
        drop(job);
        let _ = child.wait();
        assert!(wait_gone(grandchild), "the grandchild survived dropping the job");
    }

    #[test]
    fn an_empty_job_kills_nothing_and_a_bad_pid_is_refused() {
        let job = Job::new().unwrap();
        assert!(job.terminate(1).is_ok());
        assert_eq!(job.assign(0).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert_eq!(job.assign(u32::MAX).unwrap_err().kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn random_bytes_are_not_constant() {
        let (mut a, mut b) = ([0u8; 32], [0u8; 32]);
        random_bytes(&mut a).unwrap();
        random_bytes(&mut b).unwrap();
        assert_ne!(a, b);
        assert_ne!(a, [0u8; 32]);
    }

    #[test]
    fn instance_lock_is_exclusive_and_owner_only() {
        let name = format!("Local\\agent-radar-test-lock-{}", uuid::Uuid::new_v4());
        let first = InstanceLock::acquire(&name).unwrap();
        assert!(first.is_some());
        assert!(InstanceLock::acquire(&name).unwrap().is_none());
        let path = lock_path(&name).unwrap();
        let mode = |p: &Path| std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(p).unwrap().permissions()) & 0o777;
        assert_eq!(mode(&path), 0o600);
        drop(first);
        assert!(InstanceLock::acquire(&name).unwrap().is_some());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn dropping_the_instance_lock_frees_it_even_while_a_copy_of_its_descriptor_lives() {
        // What a child forked by another thread holds until its exec: a copy of the descriptor, and with it the lock.
        let name = format!("agent-radar-test-lock-copy-{}", uuid::Uuid::new_v4());
        let first = InstanceLock::acquire(&name).unwrap().unwrap();
        let copy = first.0.try_clone().unwrap();
        drop(first);
        assert!(InstanceLock::acquire(&name).unwrap().is_some(), "a leftover copy of the descriptor kept the lock");
        drop(copy);
        let _ = std::fs::remove_file(lock_path(&name).unwrap());
    }

    #[test]
    fn lock_names_become_plain_file_names() {
        let path = lock_path("Local\\a/b c..").unwrap();
        assert_eq!(path.file_name().unwrap(), "Local_a_b_c__.lock");
    }

    #[test]
    fn a_local_folder_is_not_remote() {
        assert!(!is_remote_path(&std::env::temp_dir()));
        assert!(!is_remote_path(&std::env::temp_dir().join("does-not-exist-yet/inner")));
    }

    #[test]
    fn a_detached_child_runs_in_its_own_session_with_only_the_given_environment() {
        let dir = std::env::temp_dir().join(format!("aether-detached-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("out.txt");
        let script = format!("echo \"$AETHER_T $(pwd -P) $(ps -o sid= -p $$ | tr -d ' ') $$ ${{HOME:-nohome}}\" > '{}'", out.display());
        let env = vec![("AETHER_T".to_string(), "yes".to_string()), ("PATH".to_string(), "/usr/bin:/bin".to_string())];
        let (pid, mut child) = spawn_detached_with_handle(Path::new("/bin/sh"), &[OsStr::new("-c"), OsStr::new(&script)], &env, &dir).unwrap();
        assert!(child.wait().unwrap().success());
        let text = std::fs::read_to_string(&out).unwrap();
        let cwd = std::fs::canonicalize(&dir).unwrap();
        assert_eq!(text.trim(), format!("yes {} {pid} {pid} nohome", cwd.display()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
