//! Local socket endpoint plus an owned stream with per-operation deadlines: the Unix counterpart of `windows_pipe`.
//!
//! No worker or discovery. The socket lives at `<runtime_dir>/observer-<label>.sock`; the label is the one the Windows
//! pipe name uses (1..=96 ASCII alphanumeric or `-` characters). Security model, the same two gates as the pipe:
//!
//! - The folder is created `0700` and is used only when it is a real directory (not a symlink) owned by the effective
//!   user with no group or other permission bits; otherwise it is refused, never `chmod`-ed (it may be someone else's).
//!   The socket is set `0600` right after `bind`; the `0700` folder covers the gap.
//! - `SocketStream::verify_peer_user` reads `SO_PEERCRED` and requires the peer's uid to be ours. Callers run it through
//!   `Session::accept/connect`, which does it before any protocol byte is read or written, on both ends.
//!
//! Stale sockets: `create` never unlinks anything. Only a caller that passes the `ownership::Guard` (the proof that it
//! holds the data root's lock, so no live observer of this root exists) may replace a path left behind by a dead
//! observer, and only when that path is a socket of ours that nobody listens on. A live observer's socket is never
//! unlinked. The endpoint removes its own socket when dropped, unless the path now holds another file.
//!
//! One connection is served at a time, as on the pipe. Unlike a pipe, a listening socket queues waiting clients in its
//! backlog, so a client that arrives while another is served connects at once and waits for the server's hello answer;
//! a connect finds the observer busy (`TimedOut`) only when that backlog is full.
use super::ownership::Guard;
use crate::platform_paths;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAX_LABEL: usize = 96;
/// Default per-operation (and connect) deadline; callers pass the value they want.
pub(crate) const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);
/// Pause between connect attempts while the listener's backlog is full.
const BACKLOG_RETRY: Duration = Duration::from_millis(5);

fn euid() -> u32 {
    unsafe { libc::geteuid() }
}

/// Who "we" are for the peer check: the effective user. Unit tests may pretend to be another user on their own thread (see
/// `pretend_to_be`), so the refusal is exercised through the real code paths without a second account; the real
/// `SO_PEERCRED` read still runs.
fn own_uid() -> u32 {
    #[cfg(test)]
    if let Some(uid) = test_uid::get() {
        return uid;
    }
    euid()
}

#[cfg(test)]
mod test_uid {
    use std::cell::RefCell;
    thread_local! { static SOURCE: RefCell<Option<Box<dyn Fn() -> u32>>> = const { RefCell::new(None) }; }
    pub(super) fn get() -> Option<u32> {
        SOURCE.with(|source| source.borrow().as_ref().map(|uid| uid()))
    }
    pub(super) fn set(source: Option<Box<dyn Fn() -> u32>>) {
        SOURCE.with(|slot| *slot.borrow_mut() = source);
    }
}

/// Test support: on this thread `verify_peer_user` compares the peer's uid with `uid()` instead of the effective user's,
/// until the guard drops. `uid` is read at every check, so a test can change its answer while a server thread runs.
#[cfg(test)]
pub(crate) fn pretend_to_be(uid: impl Fn() -> u32 + 'static) -> impl Drop {
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) { test_uid::set(None); }
    }
    test_uid::set(Some(Box::new(uid)));
    Restore
}

/// Test support: a uid that is not ours.
#[cfg(test)]
pub(crate) fn another_uid() -> u32 {
    euid().wrapping_add(1)
}

/// The peer's user may use the observer only when it is ours. Pure, so the refusal is testable without a second user.
pub(crate) fn peer_allowed(peer_uid: u32, own_uid: u32) -> bool {
    peer_uid == own_uid
}

fn timed_out() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "observer socket operation timed out")
}

fn refused(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}

/// Bytes `sockaddr_un.sun_path` holds, the terminating NUL included.
pub(crate) fn sun_path_capacity() -> usize {
    let address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    std::mem::size_of_val(&address.sun_path)
}

/// Label validation (before any OS call) and the socket path under `dir`. A path that does not fit `sun_path` is an
/// error, never a truncation.
pub(crate) fn socket_path_in(dir: &Path, label: &str) -> io::Result<PathBuf> {
    if label.is_empty() || label.len() > MAX_LABEL || !label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid observer socket label"));
    }
    let path = dir.join(format!("observer-{label}.sock"));
    if std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()).len() >= sun_path_capacity() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("observer socket path is too long (at most {} bytes)", sun_path_capacity() - 1),
        ));
    }
    Ok(path)
}

/// The socket path of `label` for the folders `env` spells (`XDG_RUNTIME_DIR`, else the state folder).
#[cfg(test)]
pub(crate) fn socket_path_from(env: platform_paths::Lookup, label: &str) -> io::Result<PathBuf> {
    let dir = platform_paths::unix_runtime_dir(env)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "cannot resolve the observer socket folder"))?;
    socket_path_in(&dir, label)
}

/// The folder and path of `label`: under the user's runtime folder, or, in the unit tests, under one temporary folder
/// per test process, so no test touches the real runtime folder or depends on `XDG_RUNTIME_DIR`. Test labels are
/// unique per test, so they never share a socket.
fn locate(label: &str) -> io::Result<(PathBuf, PathBuf)> {
    #[cfg(test)]
    let dir = test_folder();
    #[cfg(not(test))]
    let dir = platform_paths::runtime_dir()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "cannot resolve the observer socket folder"))?;
    Ok((dir.clone(), socket_path_in(&dir, label)?))
}

/// The folder every routed test label lives in; made on first use and removed when the test process exits.
#[cfg(test)]
fn test_folder() -> PathBuf {
    static FOLDER: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    extern "C" fn remove() {
        if let Some(folder) = FOLDER.get() {
            let _ = std::fs::remove_dir_all(folder.parent().unwrap_or(folder));
        }
    }
    FOLDER
        .get_or_init(|| {
            let base = std::env::temp_dir().join(format!("aether-ipc-{}", uuid::Uuid::new_v4().simple()));
            unsafe { libc::atexit(remove) };
            base.join("run")
        })
        .clone()
}

/// Why a folder may not hold the socket, or `None` when it is a real directory of ours with no group/other bits.
/// Pure over the facts `symlink_metadata` gives, so every refusal is tested without needing another user.
pub(crate) fn folder_problem(is_dir: bool, is_symlink: bool, uid: u32, mode: u32, own_uid: u32) -> Option<&'static str> {
    if is_symlink {
        Some("observer socket folder is a symlink")
    } else if !is_dir {
        Some("observer socket folder is not a directory")
    } else if uid != own_uid {
        Some("observer socket folder belongs to another user")
    } else if mode & 0o077 != 0 {
        Some("observer socket folder is accessible to other users")
    } else {
        None
    }
}

/// Whether the serving side may `chmod 0700` an existing folder: only a real directory (not a symlink) of ours with bits to drop.
fn may_tighten(is_dir: bool, is_symlink: bool, uid: u32, mode: u32, own_uid: u32) -> bool {
    is_dir && !is_symlink && uid == own_uid && mode & 0o077 != 0
}

/// `chmod 0700` on the folder through a descriptor opened without following a link and only if it is a directory, then
/// checks (on that descriptor) that it is ours, so the folder cannot be swapped for a link between the check and the chmod.
fn tighten(dir: &Path) -> io::Result<()> {
    let folder = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY | libc::O_CLOEXEC)
        .open(dir)?;
    let meta = folder.metadata()?;
    if !may_tighten(meta.is_dir(), false, meta.uid(), meta.mode(), euid()) {
        return Ok(()); // not ours (or nothing to do): `check_folder` decides
    }
    folder.set_permissions(std::fs::Permissions::from_mode(0o700))
}

/// Checks the folder as it is now; `NotFound` when it does not exist.
fn check_folder(dir: &Path) -> io::Result<()> {
    let meta = std::fs::symlink_metadata(dir)?;
    match folder_problem(meta.is_dir(), meta.file_type().is_symlink(), meta.uid(), meta.mode(), euid()) {
        Some(problem) => Err(refused(problem)),
        None => Ok(()),
    }
}

/// Creates the folder `0700` when missing (its own parents keep the default mode), then checks it. The folder is
/// Aether's own (`.../aether`), which other parts of Aether may have made `0755`: one that already exists, is a real
/// directory (not a symlink) and is ours is tightened to `0700` first. A symlink, a non-directory or another user's folder
/// is refused and left untouched. Only the serving side calls this; a client (`connect_in`) only checks.
fn prepare_folder(dir: &Path) -> io::Result<()> {
    match std::fs::symlink_metadata(dir) {
        Ok(meta) => {
            if may_tighten(meta.is_dir(), meta.file_type().is_symlink(), meta.uid(), meta.mode(), euid()) {
                tighten(dir)?;
            }
            return check_folder(dir);
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        // Made by this call, so the umask may be tightened to exactly 0700 without touching anyone else's folder.
        Ok(()) => std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    check_folder(dir)
}

/// `sockaddr_un` for `path` (its length was checked by `socket_path_in`) and the length to pass to `connect`.
fn address(path: &Path) -> (libc::sockaddr_un, libc::socklen_t) {
    let mut address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    address.sun_family = libc::AF_UNIX as libc::sa_family_t;
    for (slot, byte) in address.sun_path.iter_mut().zip(std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str())) {
        *slot = *byte as libc::c_char;
    }
    (address, std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t)
}

fn set_blocking(fd: i32, blocking: bool) -> io::Result<()> {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 {
        return Err(io::Error::last_os_error());
    }
    let flags = if blocking { flags & !libc::O_NONBLOCK } else { flags | libc::O_NONBLOCK };
    if unsafe { libc::fcntl(fd, libc::F_SETFL, flags) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Connects without ever blocking past `deadline`: a full backlog answers `EAGAIN`, which is retried until the
/// deadline and then reported as `TimedOut` (the pipe's "busy" outcome).
fn connect_before(path: &Path, deadline: Instant) -> io::Result<UnixStream> {
    let raw = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_STREAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK, 0) };
    if raw < 0 {
        return Err(io::Error::last_os_error());
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    let (address, length) = address(path);
    loop {
        let result = unsafe { libc::connect(raw, (&raw const address).cast(), length) };
        if result == 0 {
            break;
        }
        let error = io::Error::last_os_error();
        match error.raw_os_error() {
            Some(libc::EINTR) => {}
            Some(libc::EAGAIN) | Some(libc::EINPROGRESS) => {
                if Instant::now() >= deadline {
                    return Err(timed_out());
                }
                std::thread::sleep(BACKLOG_RETRY);
            }
            _ => return Err(error),
        }
    }
    set_blocking(raw, true)?;
    Ok(UnixStream::from(fd))
}

fn peer_credentials(stream: &UnixStream) -> io::Result<libc::ucred> {
    let mut credentials = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut length = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let result = unsafe {
        libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut credentials).cast(), &mut length)
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    if length as usize != std::mem::size_of::<libc::ucred>() {
        return Err(io::Error::other("unexpected peer credentials"));
    }
    Ok(credentials)
}

/// `SO_RCVTIMEO` and `SO_SNDTIMEO`; a zero deadline is the shortest the kernel accepts (zero means "no timeout").
fn set_deadlines(stream: &UnixStream, timeout: Duration) -> io::Result<()> {
    let timeout = timeout.max(Duration::from_millis(1));
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))
}

/// An owned, connected socket end with one deadline applied to every read/write. A server stream also holds a lease on
/// its endpoint, so the endpoint can tell the connection is still alive.
pub(crate) struct SocketStream {
    inner: UnixStream,
    _lease: Option<Arc<()>>,
}

impl SocketStream {
    fn new(inner: UnixStream, timeout: Duration) -> io::Result<Self> {
        set_deadlines(&inner, timeout)?;
        Ok(Self { inner, _lease: None })
    }

    /// The uid of the process at the other end (`SO_PEERCRED`).
    pub(crate) fn peer_uid(&self) -> io::Result<u32> {
        peer_credentials(&self.inner).map(|credentials| credentials.uid)
    }

    /// OS-backed peer check, meant for `Session::accept/connect`'s checker: the peer's uid must be ours. Any mismatch or
    /// OS failure is the static `PermissionDenied: observer peer rejected`; no uid or pid is exposed. The private folder
    /// and socket modes are the first gate; this is the second, so a process of another user that reached the socket is
    /// still refused before a byte is exchanged. Same-user processes remain trusted.
    pub(crate) fn verify_peer_user(&self) -> io::Result<()> {
        let rejected = || io::Error::new(io::ErrorKind::PermissionDenied, "observer peer rejected");
        match self.peer_uid() {
            Ok(uid) if peer_allowed(uid, own_uid()) => Ok(()),
            _ => Err(rejected()),
        }
    }

    /// Connects to the socket of `label` under the real runtime folder. See `connect_in`.
    pub(crate) fn connect(label: &str, timeout: Duration) -> io::Result<Self> {
        let (dir, _) = locate(label)?;
        Self::connect_in(&dir, label, timeout)
    }

    /// Connects to `<dir>/observer-<label>.sock`. Before connecting, the folder must pass the same check as on creation
    /// and the path must be a socket of ours (the counterpart of the pipe's owner/DACL check: a squatter's file is
    /// refused with `PermissionDenied`). Missing folder or socket is `NotFound`; a socket nobody listens on is
    /// `ConnectionRefused`; a full backlog until the deadline is `TimedOut`. `timeout` is the connect deadline and the
    /// stream's IO deadline. Metadata only: the server's identity is checked by `verify_peer_user`.
    pub(crate) fn connect_in(dir: &Path, label: &str, timeout: Duration) -> io::Result<Self> {
        let path = socket_path_in(dir, label)?;
        let deadline = Instant::now() + timeout;
        check_folder(dir)?;
        let meta = std::fs::symlink_metadata(&path)?;
        if !meta.file_type().is_socket() || meta.uid() != euid() {
            return Err(refused("observer socket is not a socket of this user"));
        }
        Self::new(connect_before(&path, deadline)?, timeout)
    }
}

impl Read for SocketStream {
    /// A reset or closed peer is EOF (`Ok(0)`). A deadline yields `TimedOut`.
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        loop {
            return match self.inner.read(out) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => Err(timed_out()),
                Err(error) if matches!(error.kind(), io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe) => Ok(0),
                other => other,
            };
        }
    }
}

impl Write for SocketStream {
    /// `MSG_NOSIGNAL`: a closed peer is an `Err`, never a signal. A deadline yields `TimedOut`.
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.is_empty() {
            return Ok(0);
        }
        loop {
            let sent = unsafe { libc::send(self.inner.as_raw_fd(), data.as_ptr().cast(), data.len(), libc::MSG_NOSIGNAL) };
            if sent >= 0 {
                return Ok(sent as usize);
            }
            let error = io::Error::last_os_error();
            return match error.kind() {
                io::ErrorKind::Interrupted => continue,
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => Err(timed_out()),
                _ => Err(error),
            };
        }
    }
    /// No-op: writes are handed to the kernel buffer.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The listening socket of one label, owned for the endpoint's whole lifetime. Dropping it closes the listener and
/// removes the socket file, unless the path was replaced by another file meanwhile. Not constructible from an
/// arbitrary descriptor. `accept` hands out one connection at a time as a `SocketStream`.
pub(crate) struct LocalSocketEndpoint {
    listener: UnixListener,
    path: PathBuf,
    /// Device and inode of the socket file this endpoint made, so `Drop` removes only that file.
    identity: (u64, u64),
    lease: Arc<()>,
}

fn still_open() -> io::Error {
    io::Error::other("observer socket connection still open")
}

/// A path left behind by a dead observer, replaced only for the holder of the ownership lock: it must be a socket of
/// ours that refuses connections. A live listener, a regular file or a symlink at the path is never touched.
fn remove_stale(path: &Path) -> io::Result<()> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if !meta.file_type().is_socket() || meta.uid() != euid() {
        return Err(io::Error::new(io::ErrorKind::AddrInUse, "observer socket path is held by something that is not a stale socket of this user"));
    }
    match connect_before(path, Instant::now() + Duration::from_millis(200)) {
        Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        _ => return Err(io::Error::new(io::ErrorKind::AddrInUse, "observer socket is in use")),
    }
    std::fs::remove_file(path)
}

impl LocalSocketEndpoint {
    /// Creates the endpoint of `label` under the real runtime folder; a taken path is never touched. See `create_in`.
    pub(crate) fn create(label: &str) -> io::Result<Self> {
        let (dir, _) = locate(label)?;
        Self::create_in(&dir, label, None)
    }

    /// `create` for the process that holds the ownership lock: a stale socket of a dead observer is replaced.
    pub(crate) fn create_reclaiming(label: &str, owner: &Guard) -> io::Result<Self> {
        let (dir, _) = locate(label)?;
        Self::create_in(&dir, label, Some(owner))
    }

    /// Validates the label and the path length before any OS call, prepares the folder (`0700`, checked), binds and
    /// sets the socket `0600`. A path that is already taken is `AddrInUse` and is left alone, unless `owner` (the
    /// ownership lock's guard) is given and the path is a stale socket nobody listens on: then it is replaced.
    pub(crate) fn create_in(dir: &Path, label: &str, owner: Option<&Guard>) -> io::Result<Self> {
        let path = socket_path_in(dir, label)?;
        prepare_folder(dir)?;
        let listener = match UnixListener::bind(&path) {
            Ok(listener) => listener,
            Err(error) if error.kind() == io::ErrorKind::AddrInUse && owner.is_some() => {
                remove_stale(&path)?;
                UnixListener::bind(&path)?
            }
            Err(error) => return Err(error),
        };
        let made = |path: &Path| -> io::Result<(u64, u64)> {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
            let meta = std::fs::symlink_metadata(path)?;
            Ok((meta.dev(), meta.ino()))
        };
        // Dropping `endpoint` below removes the file again if the final steps fail.
        let identity = made(&path).inspect_err(|_| { let _ = std::fs::remove_file(&path); })?;
        Ok(Self { listener, path, identity, lease: Arc::new(()) })
    }

    fn accept_raw(&mut self, timeout: Duration) -> io::Result<SocketStream> {
        if Arc::strong_count(&self.lease) > 1 {
            return Err(still_open());
        }
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let millis = left.as_millis().min(i32::MAX as u128) as i32 + i32::from(left.subsec_nanos() % 1_000_000 != 0);
            let mut poll = libc::pollfd { fd: self.listener.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            let ready = unsafe { libc::poll(&mut poll, 1, millis) };
            if ready < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(error);
            }
            if ready == 0 {
                return Err(timed_out());
            }
            break;
        }
        let (stream, _) = self.listener.accept()?;
        SocketStream::new(stream, timeout)
    }

    /// Waits for one client (`poll`, interrupted waits resumed against the same deadline) and returns the server
    /// stream with `SO_RCVTIMEO`/`SO_SNDTIMEO` set to `timeout`. `TimedOut` leaves the endpoint listening. While a
    /// previous stream is alive the call fails and touches nothing. The peer is not checked here: `Session::accept`
    /// runs `verify_peer_user` before any protocol byte, and closes the connection when it refuses.
    pub(crate) fn accept(&mut self, timeout: Duration) -> io::Result<SocketStream> {
        let mut stream = self.accept_raw(timeout)?;
        stream._lease = Some(Arc::clone(&self.lease));
        Ok(stream)
    }

    /// Waits for one client and returns an independently owned [`SocketStream`] without attaching the
    /// endpoint's single-connection lease, so additional clients can stay connected concurrently while
    /// earlier streams remain open. Still refuses mixing with a live leased [`accept`] stream.
    pub(crate) fn accept_concurrent(&mut self, timeout: Duration) -> io::Result<SocketStream> {
        self.accept_raw(timeout)
    }

    /// Nothing to reset: a socket serves its next client as soon as the previous stream is dropped. Kept so the server
    /// loop is the same on both platforms.
    pub(crate) fn reset(&mut self) -> io::Result<()> {
        if Arc::strong_count(&self.lease) > 1 {
            return Err(still_open());
        }
        Ok(())
    }
}

impl Drop for LocalSocketEndpoint {
    fn drop(&mut self) {
        if let Ok(meta) = std::fs::symlink_metadata(&self.path) {
            if meta.file_type().is_socket() && (meta.dev(), meta.ino()) == self.identity {
                let _ = std::fs::remove_file(&self.path);
            }
        }
    }
}

/// Test support: the path `label` uses, with its folder prepared, for tests that plant something there.
#[cfg(test)]
pub(crate) fn prepared_path(label: &str) -> PathBuf {
    let (dir, path) = locate(label).unwrap();
    prepare_folder(&dir).unwrap();
    path
}

#[cfg(test)]
mod tests;
