use super::*;

#[test]
fn immutable_outputs_never_overwrite_or_accept_a_second_name() {
    let (_tmp, db, _) = super::super::remote::tests::fixture(super::super::machines::Role::Build);
    let path = db.dir.join("result");
    publish(&path, |out| std::io::Write::write_all(out, b"data").map_err(|_| UNSAFE.into())).unwrap();
    assert_eq!(read(&path, 4).unwrap(), b"data");
    assert!(read(&path, 3).is_err());
    assert!(publish(&path, |_| Ok(())).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"data");
    fs::hard_link(&path, db.dir.join("other")).unwrap();
    assert!(open_read_private(&path).is_err());
    assert!(lock(&path).is_err());
}

#[test]
fn locks_are_process_wide_and_release_on_close() {
    let (_tmp, db, _) = super::super::remote::tests::fixture(super::super::machines::Role::Build);
    let path = db.dir.join("busy");
    let guard = lock(&path).unwrap();
    assert!(lock(&path).is_err());
    drop(guard);
    assert!(lock(&path).is_ok());
}

#[cfg(unix)]
#[test]
fn files_and_locks_never_follow_symlinks() {
    let (_tmp, db, _) = super::super::remote::tests::fixture(super::super::machines::Role::Build);
    let path = db.dir.join("link");
    fs::write(db.dir.join("original"), b"data").unwrap();
    std::os::unix::fs::symlink("original", &path).unwrap();
    assert!(open_read_private(&path).is_err());
    assert!(lock(&path).is_err());
}
