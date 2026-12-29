use super::*;
use std::{os::unix::fs::DirBuilderExt, thread, time::SystemTime};

struct Fixture(std::path::PathBuf);

impl Fixture {
    fn new() -> Self {
        let nonce = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("pty-{}-{nonce}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        Self(dir.join("visit"))
    }

    fn join(&self) -> OwnedFd {
        for _ in 0..200 {
            if let Ok(fd) = dial(&self.0) {
                return fd;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("listener unavailable");
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir(self.0.parent().unwrap());
    }
}

fn until(fd: RawFd, needle: &[u8]) {
    let start = Instant::now();
    let mut seen = Vec::new();
    let mut buf = [0; 8192];
    while start.elapsed() < Duration::from_secs(5) {
        match read(fd, &mut buf).unwrap() {
            Some(0) => break,
            Some(n) => seen.extend_from_slice(&buf[..n]),
            None => thread::sleep(Duration::from_millis(10)),
        }
        if seen.windows(needle.len()).any(|s| s == needle) {
            return;
        }
    }
    panic!("missing output: {seen:?}");
}

#[test]
fn controlling_terminal_survives_detach_and_replays_to_raw_frontend() {
    let fixture = Fixture::new();
    let path = fixture.0.clone();
    let mut cmd = Command::new("/bin/sh");
    cmd.args(["-c", "test -t 0 && test -t 1 && test -t 2 || exit 1; echo ready >/dev/tty; read x; stty size; test \"$x\" = yes && exit 23; exit 2"]);
    let server = thread::spawn(move || serve(cmd, &path));
    let first = fixture.join();
    until(first.as_raw_fd(), b"ready");
    drop(first);

    let (master, slave) = open().unwrap();
    resize(master.as_raw_fd(), [39, 111], false).unwrap();
    let tty = slave.as_raw_fd();
    let before = attributes(tty).unwrap();
    write(master.as_raw_fd(), b"stale\n").unwrap();
    let second = fixture.join();
    thread::scope(|s| {
        let client = s.spawn(move || relay(second, tty, tty));
        until(master.as_raw_fd(), b"ready");
        assert_eq!(attributes(tty).unwrap().c_lflag & libc::ICANON, 0);
        write(master.as_raw_fd(), b"yes\r").unwrap();
        until(master.as_raw_fd(), b"39 111");
        client.join().unwrap().unwrap();
    });
    assert_eq!(attributes(tty).unwrap().c_lflag, before.c_lflag);
    assert_eq!(server.join().unwrap().unwrap(), 23);
    assert!(!fixture.0.exists());
}

#[test]
fn unread_viewer_cannot_block_child_or_grow_history() {
    let fixture = Fixture::new();
    let path = fixture.0.clone();
    let mut cmd = Command::new("/bin/sh");
    let marker = path.with_extension("done");
    cmd.env("MARKER", &marker);
    cmd.args(["-c", "read x; head -c 2097152 /dev/zero; echo tail; : >\"$MARKER\"; read y"]);
    let server = thread::spawn(move || serve(cmd, &path));
    let slow = fixture.join();
    until(slow.as_raw_fd(), &[READY]);
    send(slow.as_raw_fd(), &[24, 0, 80, 0, b'\n']).unwrap();
    until(slow.as_raw_fd(), &[0]);
    // Wait for eviction without consuming the socket backlog.
    let mut fds = [watch(slow.as_raw_fd(), 0)];
    for _ in 0..100 {
        poll(&mut fds).unwrap();
        if hung(&fds[0]) {
            break;
        }
    }
    assert!(hung(&fds[0]));
    for _ in 0..500 {
        if marker.exists() { break; }
        thread::sleep(Duration::from_millis(10));
    }
    fs::remove_file(marker).unwrap();
    let next = fixture.join();
    until(next.as_raw_fd(), &[READY]);
    let mut replay = Vec::new();
    let mut buf = [0; BLOCK];
    let start = Instant::now();
    while !replay.ends_with(b"tail\r\n") && start.elapsed() < Duration::from_secs(5) {
        if let Some(n) = read(next.as_raw_fd(), &mut buf).unwrap() {
            replay.extend_from_slice(&buf[..n]);
        } else {
            thread::sleep(Duration::from_millis(1));
        }
    }
    assert_eq!(replay.len(), HISTORY);
    assert!(replay.ends_with(b"tail\r\n"));
    send(next.as_raw_fd(), &[24, 0, 80, 0, b'\n']).unwrap();
    assert_eq!(server.join().unwrap().unwrap(), 0);
}

#[test]
fn signal_is_not_success_and_existing_paths_are_not_replaced() {
    let fixture = Fixture::new();
    let mut cmd = Command::new("/bin/sh");
    cmd.args(["-c", "kill -TERM $$"]);
    assert!(serve(cmd, &fixture.0).is_err());
    assert!(!fixture.0.exists());
    fs::write(&fixture.0, b"reserved").unwrap();
    assert!(serve(Command::new("/bin/true"), &fixture.0).is_err());
    assert_eq!(fs::read(&fixture.0).unwrap(), b"reserved");
    fs::remove_file(&fixture.0).unwrap();
}
