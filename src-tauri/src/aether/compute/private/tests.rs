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
fn lock_guard_releases_even_if_a_fork_temporarily_retains_the_file_description() {
    let (_tmp, db, _) = super::super::remote::tests::fixture(super::super::machines::Role::Build);
    let path = db.dir.join("busy-fork");
    let guard = lock(&path).unwrap();
    let inherited = guard.0.try_clone().unwrap();
    assert!(lock(&path).is_err());
    drop(guard);
    let next = lock(&path).expect("unlock must not wait for the inherited file description to close");
    drop(inherited);
    assert!(lock(&path).is_err(), "closing the old description cannot unlock the new guard");
    drop(next);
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

#[cfg(unix)]
#[test]
fn replacing_the_staging_name_never_publishes_or_unlinks_the_replacement() {
    use std::io::Write;
    for fail_write in [false, true] {
        let (_tmp, db, _) = super::super::remote::tests::fixture(super::super::machines::Role::Build);
        let target = db.dir.join("result");
        let mut swapped = None;
        let outcome = publish(&target, |writer| {
            writer.write_all(b"original").unwrap();
            let temp = fs::read_dir(&db.dir).unwrap().map(|entry| entry.unwrap().path())
                .find(|name| name.extension().is_some_and(|ext| ext == "new") && same_file(name, writer)).unwrap();
            fs::rename(&temp, db.dir.join("moved")).unwrap();
            fs::write(&temp, b"different").unwrap();
            swapped = Some(temp);
            if fail_write { Err("interrupted".into()) } else { Ok(()) }
        });
        assert!(outcome.is_err());
        assert!(!target.exists());
        assert_eq!(fs::read(swapped.unwrap()).unwrap(), b"different");
        assert_eq!(fs::read(db.dir.join("moved")).unwrap(), b"original");
    }
}

#[test]
fn interrupted_publication_removes_its_own_temporary_file_only() {
    let (_tmp, db, _) = super::super::remote::tests::fixture(super::super::machines::Role::Build);
    let target = db.dir.join("result");
    let mut temporary = None;
    assert_eq!(publish(&target, |writer| {
        temporary = fs::read_dir(&db.dir).unwrap().map(|entry| entry.unwrap().path())
            .find(|name| name.extension().is_some_and(|ext| ext == "new") && same_file(name, writer));
        Err("interrupted".into())
    }).unwrap_err(), "interrupted");
    assert!(!target.exists() && !temporary.unwrap().exists());
}
