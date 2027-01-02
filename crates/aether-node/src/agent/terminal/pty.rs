//! One private Linux SOCK_SEQPACKET endpoint per visit. The latest authenticated
//! connection replaces the previous one, including all pending input. Server sends
//! READY, then raw output packets (history first). Client sends rows and columns
//! (two little-endian u16s) followed by optional raw keys. No command channel.
//! Only `terminal_unavailable` from connect is retryable (before any handshake).

use std::{
    collections::VecDeque,
    fs::{self, File},
    io,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        unix::{ffi::OsStrExt, fs::{MetadataExt, PermissionsExt}, process::CommandExt},
    },
    path::Path,
    process::{Child, Command},
    time::{Duration, Instant},
};

#[cfg(test)]
mod tests;

const READY: u8 = 1;
const HISTORY: usize = 256 * 1024;
const BLOCK: usize = 8192;

fn check(rc: i32) -> io::Result<i32> {
    if rc < 0 { Err(io::Error::last_os_error()) } else { Ok(rc) }
}

fn progress(rc: isize) -> io::Result<Option<usize>> {
    match check(rc as i32) {
        Ok(n) => Ok(Some(n as usize)),
        Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => Ok(None),
        Err(e) => Err(e),
    }
}

fn read(fd: RawFd, buf: &mut [u8]) -> io::Result<Option<usize>> {
    progress(unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) })
}

fn write(fd: RawFd, buf: &[u8]) -> io::Result<Option<usize>> {
    progress(unsafe { libc::write(fd, buf.as_ptr().cast(), buf.len()) })
}

fn send(fd: RawFd, buf: &[u8]) -> io::Result<bool> {
    // SEQPACKET writes are atomic.
    Ok(progress(unsafe { libc::send(fd, buf.as_ptr().cast(), buf.len(), libc::MSG_NOSIGNAL) })?.is_some())
}

fn watch(fd: RawFd, events: i16) -> libc::pollfd {
    libc::pollfd { fd, events, revents: 0 }
}

fn hung(fd: &libc::pollfd) -> bool {
    fd.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0
}

fn poll(fds: &mut [libc::pollfd]) -> io::Result<()> {
    match check(unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, 50) }) {
        Err(e) if e.kind() != io::ErrorKind::Interrupted => Err(e),
        _ => Ok(()),
    }
}

fn endpoint(path: &Path, bind: bool) -> io::Result<OwnedFd> {
    let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    addr.sun_family = libc::AF_UNIX as _;
    let bytes = path.as_os_str().as_bytes();
    if bytes.is_empty() || bytes.len() >= addr.sun_path.len() || bytes.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    for (slot, byte) in addr.sun_path.iter_mut().zip(bytes) {
        *slot = *byte as _;
    }
    let flags = libc::SOCK_SEQPACKET | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC;
    unsafe {
        let socket = OwnedFd::from_raw_fd(check(libc::socket(libc::AF_UNIX, flags, 0))?);
        let addr_ptr = (&addr as *const libc::sockaddr_un).cast();
        let len = std::mem::size_of_val(&addr) as _;
        if bind {
            // The parent directory must already be private; don't change process-wide umask.
            let dir = fs::symlink_metadata(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
            if !dir.is_dir() || dir.uid() != libc::geteuid() || dir.mode() & 0o077 != 0 {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            check(libc::bind(socket.as_raw_fd(), addr_ptr, len))?;
        } else {
            check(libc::connect(socket.as_raw_fd(), addr_ptr, len))?;
        }
        Ok(socket)
    }
}

fn authenticate(fd: RawFd) -> io::Result<()> {
    unsafe {
        let mut cred: libc::ucred = std::mem::zeroed();
        let mut len = std::mem::size_of_val(&cred) as libc::socklen_t;
        check(libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(), &mut len))?;
        if cred.uid != libc::geteuid() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok(())
}

fn dial(path: &Path) -> Result<OwnedFd, String> {
    let fd = endpoint(path, false).map_err(|e| match e.raw_os_error() {
        Some(libc::ENOENT | libc::ECONNREFUSED | libc::EAGAIN) => "terminal_unavailable",
        _ => "terminal_connect_failed",
    })?;
    authenticate(fd.as_raw_fd()).map_err(|_| "terminal_peer_denied")?;
    Ok(fd)
}

fn open() -> io::Result<(OwnedFd, File)> {
    let (mut master, mut slave) = (-1, -1);
    let size = dimensions([24, 80]);
    unsafe {
        check(libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null(), &size))?;
        let pair = (OwnedFd::from_raw_fd(master), File::from_raw_fd(slave));
        for fd in [master, slave] {
            check(libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC))?;
        }
        check(libc::fcntl(master, libc::F_SETFL, libc::O_NONBLOCK))?;
        Ok(pair)
    }
}

fn dimensions([rows, cols]: [u16; 2]) -> libc::winsize {
    libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 }
}

fn resize(fd: RawFd, size: [u16; 2], force: bool) -> io::Result<()> {
    unsafe {
        if force {
            let other = [if size[0] == 1 { 2 } else { 1 }, size[1]];
            check(libc::ioctl(fd, libc::TIOCSWINSZ, &dimensions(other)))?;
        }
        check(libc::ioctl(fd, libc::TIOCSWINSZ, &dimensions(size)))?;
    }
    Ok(())
}

fn spawn(mut cmd: Command, slave: File) -> io::Result<Child> {
    cmd.stdin(slave.try_clone()?).stdout(slave.try_clone()?).stderr(slave);
    unsafe {
        cmd.pre_exec(|| {
            check(libc::setsid())?;
            check(libc::ioctl(0, libc::TIOCSCTTY, 0))?;
            libc::umask(0o077);
            Ok(())
        });
    }
    cmd.spawn()
}

struct Viewer {
    socket: OwnedFd,
    size: Option<[u16; 2]>,
    pending: VecDeque<u8>,
    unsent: usize,
}

impl Viewer {
    fn accept(listener: RawFd, unsent: usize) -> io::Result<Self> {
        let flags = libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC;
        let fd = check(unsafe { libc::accept4(listener, std::ptr::null_mut(), std::ptr::null_mut(), flags) })?;
        let socket = unsafe { OwnedFd::from_raw_fd(fd) };
        authenticate(fd)?;
        if !send(fd, &[READY])? {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        Ok(Self { socket, size: None, pending: VecDeque::new(), unsent })
    }

    fn pump(&mut self, master: RawFd, history: &VecDeque<u8>) -> io::Result<()> {
        let fd = self.socket.as_raw_fd();
        if self.pending.is_empty() {
            let mut buf = [0; BLOCK + 5];
            if let Some(n) = read(fd, &mut buf)? {
                let size = [u16::from_le_bytes([buf[0], buf[1]]), u16::from_le_bytes([buf[2], buf[3]])];
                if !(4..buf.len()).contains(&n) || size.contains(&0) {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                if self.size != Some(size) {
                    resize(master, size, self.size.is_none())?;
                    self.size = Some(size);
                }
                self.pending.extend(&buf[4..n]);
            }
        }
        if !self.pending.is_empty() {
            let n = write(master, self.pending.as_slices().0)?.unwrap_or(0);
            self.pending.drain(..n);
        }
        // A slow reader loses its connection, never a silent hole in the stream.
        if self.unsent > history.len() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let start = history.len() - self.unsent;
        let (a, b) = history.as_slices();
        let bytes = if start < a.len() { &a[start..] } else { &b[start - a.len()..] };
        let n = bytes.len().min(BLOCK);
        if n != 0 && send(fd, &bytes[..n])? {
            self.unsent -= n;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TerminalExit {
    Exited(i32),
    Expired,
}

fn supervise(
    child: &mut Child,
    master: RawFd,
    listener: RawFd,
    mut in_time: impl FnMut() -> bool,
) -> io::Result<TerminalExit> {
    let mut history = VecDeque::with_capacity(HISTORY);
    let mut viewer: Option<Viewer> = None;
    let mut ended = None;
    let mut eof = false;
    loop {
        if !in_time() {
            let _ = child.kill();
            let _ = child.try_wait();
            return Ok(TerminalExit::Expired);
        }
        let mut tty = watch(if eof { -1 } else { master }, libc::POLLIN);
        let mut peer = watch(-1, 0);
        if let Some(v) = &viewer {
            peer.fd = v.socket.as_raw_fd();
            if v.pending.is_empty() { peer.events |= libc::POLLIN; } else { tty.events |= libc::POLLOUT; }
            if v.unsent > 0 { peer.events |= libc::POLLOUT; }
        }
        let mut fds = [tty, peer, watch(listener, libc::POLLIN)];
        poll(&mut fds)?;
        if hung(&fds[1]) {
            viewer = None;
        }
        if fds[2].revents != 0 {
            if let Ok(next) = Viewer::accept(listener, history.len()) {
                unsafe { libc::tcflush(master, libc::TCOFLUSH); }
                viewer = Some(next);
            }
        }
        if let Some(v) = &mut viewer {
            if v.pump(master, &history).is_err() { viewer = None; }
        }
        if fds[0].revents != 0 {
            let mut buf = [0; BLOCK];
            match read(master, &mut buf) {
                Ok(Some(0)) => eof = true,
                Err(e) if e.raw_os_error() == Some(libc::EIO) => eof = true,
                Err(e) => return Err(e),
                Ok(None) => (),
                Ok(Some(n)) => {
                    history.drain(..(history.len() + n).saturating_sub(HISTORY));
                    history.extend(&buf[..n]);
                    if let Some(v) = &mut viewer { v.unsent += n; }
                }
            }
        }
        if let Some(status) = child.try_wait()? {
            let elapsed = ended.get_or_insert_with(Instant::now).elapsed();
            if (eof && viewer.as_ref().map_or(true, |v| v.unsent == 0)) || elapsed >= Duration::from_secs(1) {
                return status
                    .code()
                    .map(TerminalExit::Exited)
                    .ok_or_else(|| io::ErrorKind::Interrupted.into());
            }
        }
    }
}

struct Bound<'a>(&'a Path);
impl Drop for Bound<'_> {
    fn drop(&mut self) { let _ = fs::remove_file(self.0); }
}

#[cfg(test)]
fn serve(command: Command, socket: &Path) -> Result<i32, String> {
    match serve_guarded_until(command, socket, (), || true)? {
        TerminalExit::Exited(code) => Ok(code),
        TerminalExit::Expired => Err("terminal_expired".into()),
    }
}

/// Keep the cancellation fence through spawn only, never through terminal I/O.
pub(super) fn serve_guarded_until(
    command: Command,
    socket: &Path,
    fence: impl Sized,
    in_time: impl FnMut() -> bool,
) -> Result<TerminalExit, String> {
    let listener = endpoint(socket, true).map_err(|_| "terminal_bind_failed")?;
    let _bound = Bound(socket);
    fs::set_permissions(socket, fs::Permissions::from_mode(0o600)).map_err(|_| "terminal_permissions")?;
    check(unsafe { libc::listen(listener.as_raw_fd(), 4) }).map_err(|_| "terminal_listen_failed")?;
    let (master, slave) = open().map_err(|_| "terminal_open_failed")?;
    let mut child = spawn(command, slave).map_err(|_| "terminal_spawn_failed")?;
    drop(fence);
    supervise(&mut child, master.as_raw_fd(), listener.as_raw_fd(), in_time).map_err(|_| {
        let _ = child.kill();
        let _ = child.try_wait();
        "terminal_aborted".to_owned()
    })
}

fn attributes(fd: RawFd) -> io::Result<libc::termios> {
    unsafe {
        let mut attrs = std::mem::zeroed();
        check(libc::tcgetattr(fd, &mut attrs))?;
        Ok(attrs)
    }
}

struct Raw {
    input: RawFd,
    output: RawFd,
    attrs: libc::termios,
    flags: [i32; 2],
}

impl Raw {
    fn enter(input: RawFd, output: RawFd) -> io::Result<Self> {
        let attrs = attributes(input)?;
        unsafe {
            let flags = [check(libc::fcntl(input, libc::F_GETFL))?, check(libc::fcntl(output, libc::F_GETFL))?];
            let guard = Self { input, output, attrs, flags };
            let mut raw = attrs;
            libc::cfmakeraw(&mut raw);
            // TCSAFLUSH may drain indefinitely. Switch immediately, then discard
            // anything typed during startup/reconnection before accepting keys.
            check(libc::tcsetattr(input, libc::TCSANOW, &raw))?;
            check(libc::tcflush(input, libc::TCIFLUSH))?;
            check(libc::fcntl(input, libc::F_SETFL, flags[0] | libc::O_NONBLOCK))?;
            check(libc::fcntl(output, libc::F_SETFL, flags[1] | libc::O_NONBLOCK))?;
            Ok(guard)
        }
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        unsafe {
            libc::fcntl(self.output, libc::F_SETFL, self.flags[1]);
            libc::fcntl(self.input, libc::F_SETFL, self.flags[0]);
            libc::tcsetattr(self.input, libc::TCSANOW, &self.attrs);
        }
    }
}

fn window(fd: RawFd) -> io::Result<[u16; 2]> {
    let mut ws = dimensions([0, 0]);
    check(unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &mut ws) })?;
    Ok(if ws.ws_row == 0 || ws.ws_col == 0 { [24, 80] } else { [ws.ws_row, ws.ws_col] })
}

fn relay(socket: OwnedFd, tty: RawFd, out: RawFd) -> io::Result<()> {
    let fd = socket.as_raw_fd();
    let start = Instant::now();
    loop {
        let mut hello = [0; 2];
        match read(fd, &mut hello)? {
            Some(1) if hello[0] == READY => break,
            None if start.elapsed() < Duration::from_secs(3) => poll(&mut [watch(fd, libc::POLLIN)])?,
            _ => return Err(io::ErrorKind::ConnectionAborted.into()),
        }
    }
    let _raw = Raw::enter(tty, out)?;
    let mut keys = [0; BLOCK + 4];
    let mut output = [0; BLOCK];
    let mut pending = 0..0;
    let mut last = [0, 0];
    let mut count = 0;
    let mut stalled = Instant::now();
    loop {
        let size = window(tty)?;
        let mut peer = watch(fd, 0);
        if pending.is_empty() { peer.events |= libc::POLLIN; }
        if size != last || count != 0 { peer.events |= libc::POLLOUT; }
        let mut fds = [peer, watch(tty, if count == 0 { libc::POLLIN } else { 0 }),
            watch(out, if pending.is_empty() { 0 } else { libc::POLLOUT })];
        poll(&mut fds)?;
        if hung(&fds[1]) || hung(&fds[2]) { return Ok(()); }
        if pending.is_empty() {
            if let Some(n) = read(fd, &mut output)? {
                if n == 0 { return Ok(()); }
                pending = 0..n;
                stalled = Instant::now();
            }
        }
        if !pending.is_empty() {
            if let Some(n) = write(out, &output[pending.clone()])? {
                pending.start += n;
                if n != 0 { stalled = Instant::now(); }
            }
            if stalled.elapsed() > Duration::from_secs(5) {
                return Err(io::ErrorKind::TimedOut.into());
            }
        }
        if hung(&fds[0]) {
            // Drain final output, never forward more input.
            if !pending.is_empty() { poll(&mut [watch(out, libc::POLLOUT)])?; }
            continue;
        }
        if count == 0 && fds[1].revents & libc::POLLIN != 0 {
            if let Some(n) = read(tty, &mut keys[4..])? {
                if n == 0 { return Ok(()); }
                count = n;
            }
        }
        if count != 0 || size != last {
            keys[..2].copy_from_slice(&size[0].to_le_bytes());
            keys[2..4].copy_from_slice(&size[1].to_le_bytes());
            if send(fd, &keys[..4 + count])? {
                last = size;
                count = 0;
            }
        }
    }
}

pub(super) fn connect(socket: &Path) -> Result<(), String> {
    if unsafe { libc::isatty(0) != 1 || libc::isatty(1) != 1 } {
        return Err("terminal_tty_required".into());
    }
    relay(dial(socket)?, 0, 1).map_err(|_| "terminal_disconnected".into())
}
