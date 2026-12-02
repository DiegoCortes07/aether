use super::Ownership;
use crate::observer::data_root::DataRoot;
use std::fs;
use std::io::{self, BufRead, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

// Generated fixtures stay in the ignored build tree, never real app-data roots.
fn unused_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join(format!("observer-ownership-{}", uuid::Uuid::new_v4()))
}

fn root() -> DataRoot {
    let path = unused_root();
    fs::create_dir_all(&path).unwrap();
    DataRoot::new(path).unwrap()
}

#[test]
fn exclusive_handles_drop_releases_and_other_roots_are_independent() {
    let a = root();
    let b = root();
    let first = Ownership::try_acquire(&a).unwrap().unwrap();
    assert!(Ownership::try_acquire(&a).unwrap().is_none());
    let other = Ownership::try_acquire(&b).unwrap().unwrap();
    drop(first);
    let reacquired = Ownership::try_acquire(&a).unwrap().unwrap();
    assert!(Ownership::try_acquire(&b).unwrap().is_none());
    drop((other, reacquired));
}

#[test]
fn missing_root_is_not_created_and_open_errors_propagate() {
    let path = unused_root();
    let absent = DataRoot::new(path.clone()).unwrap();
    let error = Ownership::try_acquire(&absent).err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert!(!path.exists());

    let directory = root();
    fs::create_dir(directory.as_path().join("observer.lock")).unwrap();
    assert!(Ownership::try_acquire(&directory).is_err());
    assert!(directory.as_path().join("observer.lock").is_dir());
}

fn assert_held_contents(result: io::Result<Vec<u8>>, expected: &[u8]) {
    match result {
        Ok(bytes) => assert_eq!(bytes, expected),
        // Windows LockFileEx can prevent IO through another handle while held.
        #[cfg(windows)]
        Err(error) => assert_eq!(error.raw_os_error(), Some(33)),
        #[cfg(not(windows))]
        Err(error) => panic!("unexpected read failure: {error}"),
    }
}

#[test]
fn contents_and_file_survive_acquisition_contention_and_drop() {
    let root = root();
    let path = root.as_path().join("observer.lock");
    let contents = b"existing\0contents\nnot a PID";
    fs::write(&path, contents).unwrap();
    let guard = Ownership::try_acquire(&root).unwrap().unwrap();
    assert_held_contents(fs::read(&path), contents);
    assert!(Ownership::try_acquire(&root).unwrap().is_none());
    assert_held_contents(fs::read(&path), contents);
    drop(guard);
    assert_eq!(fs::read(&path).unwrap(), contents);
    let again = Ownership::try_acquire(&root).unwrap().unwrap();
    drop(again);
    assert_eq!(fs::read(&path).unwrap(), contents);
}

#[test]
fn physical_alias_contends_without_normalizing_root_spelling() {
    let root = root();
    fs::create_dir(root.as_path().join("child")).unwrap();
    let alias_path = root.as_path().join("child").join("..");
    let alias = DataRoot::new(alias_path.clone()).unwrap();
    assert_eq!(alias.as_path(), alias_path);
    let first = Ownership::try_acquire(&root).unwrap().unwrap();
    assert!(Ownership::try_acquire(&alias).unwrap().is_none());
    drop(first);
    let _alias_guard = Ownership::try_acquire(&alias).unwrap().unwrap();
    assert!(Ownership::try_acquire(&root).unwrap().is_none());
}

// This ignored entry is explicitly executed by the parent process test below.
#[test]
#[ignore = "child fixture explicitly invoked by cross_process_exclusion_and_exit_release"]
fn ownership_child_fixture() {
    let path = std::env::var_os("AETHER_OWNERSHIP_TEST_ROOT").expect("fixture root");
    let root = DataRoot::new(PathBuf::from(path)).unwrap();
    let _guard = Ownership::try_acquire(&root).unwrap().unwrap();
    println!("OWNERSHIP_READY");
    io::stdout().flush().unwrap();
    let mut input = Vec::new();
    io::stdin().read_to_end(&mut input).unwrap();
    // Deliberately bypass Rust destructors: the OS, not Guard::drop, releases it.
    std::process::exit(0);
}

struct OwnedChild(Child);

impl Drop for OwnedChild {
    fn drop(&mut self) {
        // Only this test's child is eligible for cleanup, never external agents.
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}

#[test]
fn cross_process_exclusion_and_exit_release() {
    let root = root();
    let contents = b"cross-process contents stay intact";
    let path = root.as_path().join("observer.lock");
    fs::write(&path, contents).unwrap();
    let mut child = OwnedChild(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "observer::ownership::tests::ownership_child_fixture",
                "--ignored",
                "--nocapture",
            ])
            .env("AETHER_OWNERSHIP_TEST_ROOT", root.as_path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let stdout = child.0.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        for line in io::BufReader::new(stdout).lines() {
            match line {
                Ok(line) if line.trim() == "OWNERSHIP_READY" => {
                    let _ = tx.send(());
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
    });
    let ready = rx.recv_timeout(Duration::from_secs(15));
    if ready.is_err() {
        drop(child); // terminate/wait before joining the pipe reader
        reader.join().unwrap();
        panic!("child did not signal ownership readiness: {ready:?}");
    }
    // Collect results before cleanup so even a failed assertion cannot orphan it.
    let contention = Ownership::try_acquire(&root);
    let during = fs::read(&path);
    drop(child.0.stdin.take()); // EOF asks the fixture to process::exit(0).
    let deadline = Instant::now() + Duration::from_secs(15);
    let exit = loop {
        if let Some(status) = child.0.try_wait().unwrap() {
            break Some(status);
        }
        if Instant::now() >= deadline {
            break None;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    drop(child); // bounded wait above; fallback kills only the owned fixture
    reader.join().unwrap();
    assert!(exit.expect("child exit deadline").success());
    assert!(contention.unwrap().is_none());
    assert_held_contents(during, contents);
    assert_eq!(fs::read(&path).unwrap(), contents);
    let after_exit = Ownership::try_acquire(&root).unwrap().unwrap();
    drop(after_exit);
    assert_eq!(fs::read(path).unwrap(), contents);
}

/// A forked child holds a copy of the descriptor (the same open file description, so the same lock) until it execs; the
/// lock must go with the guard anyway, or a process that forks at the wrong moment would keep the data root "owned".
#[cfg(unix)]
#[test]
fn dropping_the_guard_releases_the_lock_even_while_a_copy_of_the_descriptor_lives() {
    let root = root();
    let guard = Ownership::try_acquire(&root).unwrap().unwrap();
    let copy = guard._file.try_clone().unwrap(); // what fork() leaves in a child until exec
    drop(guard);
    assert!(Ownership::try_acquire(&root).unwrap().is_some(), "a leftover copy kept the lock");
    drop(copy);
}
