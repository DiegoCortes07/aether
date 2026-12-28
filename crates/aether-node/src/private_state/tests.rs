use super::*;
use std::{
    ffi::CString,
    fs,
    os::unix::ffi::OsStrExt,
    os::unix::fs::{symlink, PermissionsExt},
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "aether-private-state-{}-{id}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        Self(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn bounded_read_returns_exact_private_bytes_at_the_limit() {
    let temp = Temp::new();
    let path = temp.0.join("state.json");
    fs::write(&path, b"12345").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();

    assert_eq!(read_private(&path, 5), Ok(b"12345".to_vec()));
}

#[test]
fn a_tail_keeps_whole_lines_and_says_if_something_is_missing() {
    let temp = Temp::new();
    let path = temp.0.join("output.log");
    fs::write(&path, b"one\ntwo\nthree\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    for (max, expected, whole) in [
        (14, "one\ntwo\nthree\n", true), (13, "two\nthree\n", false), (10, "two\nthree\n", false),
        (9, "three\n", false), (6, "three\n", false), (3, "ee\n", false),
    ] {
        assert_eq!(read_tail(&path, max), Ok((expected.as_bytes().to_vec(), whole)), "{max}");
    }
    fs::write(&path, b"").unwrap();
    assert_eq!(read_tail(&path, 5), Ok((Vec::new(), true)));

    fs::hard_link(&path, temp.0.join("linked.log")).unwrap();
    assert_eq!(read_tail(&path, 5), Err(ReadError::Unsafe));
    assert_eq!(read_tail(&temp.0.join("missing.log"), 5), Err(ReadError::Unavailable));
}

#[test]
fn bounded_read_rejects_oversize_symlink_and_hard_link_inputs() {
    let temp = Temp::new();
    let path = temp.0.join("state.json");
    fs::write(&path, b"123456").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(read_private(&path, 5), Err(ReadError::TooLarge));

    let link = temp.0.join("linked.json");
    fs::hard_link(&path, &link).unwrap();
    assert_eq!(read_private(&link, 6), Err(ReadError::Unsafe));

    let symlink_path = temp.0.join("symbolic.json");
    symlink(&path, &symlink_path).unwrap();
    assert!(read_private(&symlink_path, 6).is_err());
}

#[test]
fn bounded_read_rejects_non_private_file_modes() {
    let temp = Temp::new();
    let path = temp.0.join("public.json");
    fs::write(&path, b"{}").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();

    assert_eq!(read_private(&path, 8), Err(ReadError::Unsafe));
}

#[test]
fn bounded_read_rejects_a_fifo_without_waiting_for_a_writer() {
    let temp = Temp::new();
    let path = temp.0.join("pipe");
    let c_path = CString::new(path.as_os_str().as_bytes()).unwrap();

    assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
    assert_eq!(read_private(&path, 8), Err(ReadError::Unsafe));
}
