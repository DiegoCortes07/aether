use super::*;
use std::time::{Duration, Instant};

fn fixture_command() -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args(["--exact", "opencode_process::managed_tests::fixture", "--nocapture"])
        .env("AETHER_MANAGED_CHILD_FIXTURE", "1")
        .env_remove("AETHER_MANAGED_CHILD_SLEEP");
    command
}

#[test]
fn fixture() {
    if std::env::var_os("AETHER_MANAGED_CHILD_FIXTURE").is_none() { return; }
    // The marker itself could fall out of the bounded tail. Check in the child instead.
    assert!(std::env::var_os("TAVILY_API_KEY").is_none());
    assert!(std::env::var_os("TAVILY_API_KEY_FILE").is_none());
    if let Some(marker) = std::env::var_os("AETHER_MANAGED_CHILD_TREE") {
        if std::env::var_os("AETHER_MANAGED_GRANDCHILD").is_some() {
            let guard = std::fs::File::create(marker).unwrap();
            guard.lock().unwrap();
            println!("DESCENDANT_LOCKED");
            std::thread::sleep(Duration::from_secs(60));
            drop(guard);
        } else {
            let mut child = fixture_command().env("AETHER_MANAGED_GRANDCHILD", "1").spawn().unwrap();
            let _ = child.wait();
        }
    } else if std::env::var_os("AETHER_MANAGED_CHILD_SLEEP").is_some() {
        std::thread::sleep(Duration::from_secs(60));
    } else {
        print!("{}", "x".repeat(200 * 1024));
        eprint!("{}", "y".repeat(200 * 1024));
    }
}

#[test]
fn managed_child_drains_both_streams_into_a_bounded_tail_and_scrubs_tavily_environment() {
    let mut command = fixture_command();
    command.env("TAVILY_API_KEY", "synthetic-secret").env("TAVILY_API_KEY_FILE", "synthetic-path");
    let mut child = ManagedChild::spawn(command).unwrap();
    assert_ne!(child.id(), 0);
    let until = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() { break status; }
        assert!(Instant::now() < until, "child stalled while writing to the pipes");
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(status.success());
    assert_eq!(child.try_wait().unwrap(), Some(status));
    // Its last bytes may still be in the pipes when it ends, but never for long.
    while !child.drained() {
        assert!(Instant::now() < until, "the pipes of an ended child stayed open");
        std::thread::sleep(Duration::from_millis(5));
    }
    let tail = child.tail();
    assert_eq!(tail.len(), TAIL_BYTES);
    assert!(tail.contains("xxxxxxxx") || tail.contains("yyyyyyyy"));
}

#[test]
fn managed_child_termination_is_idempotent_and_keeps_its_identity() {
    let mut command = fixture_command();
    command.env("AETHER_MANAGED_CHILD_SLEEP", "1");
    let mut child = ManagedChild::spawn(command).unwrap();
    let pid = child.id();
    assert_ne!(pid, 0);
    child.terminate().unwrap();
    child.terminate().unwrap();
    assert!(!child.try_wait().unwrap().unwrap().success());
    assert_eq!(child.id(), pid);
}

#[test]
fn managed_stop_and_owner_drop_release_the_descendants_lock() {
    // Observe a real grandchild's lifetime without ever addressing an arbitrary system PID.
    for cancel in [true, false] {
        let file = std::env::temp_dir().join(format!("managed-{}.lock", uuid::Uuid::new_v4()));
        let mut command = fixture_command();
        command.env("AETHER_MANAGED_CHILD_TREE", &file);
        let mut child = ManagedChild::spawn(command).unwrap();
        let until = Instant::now() + Duration::from_secs(15);
        while !child.tail().contains("DESCENDANT_LOCKED") {
            assert!(Instant::now() < until && child.try_wait().unwrap().is_none(), "{}", child.tail());
            std::thread::sleep(Duration::from_millis(10));
        }
        let guard = std::fs::File::options().read(true).write(true).open(&file).unwrap();
        assert!(guard.try_lock().is_err());
        if cancel { child.terminate().unwrap(); }
        drop(child);
        while guard.try_lock().is_err() {
            assert!(Instant::now() < until, "grandchild still owns the lock");
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(guard);
        std::fs::remove_file(file).unwrap();
    }
}
