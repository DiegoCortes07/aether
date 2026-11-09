use super::{decide, idle, Startup, OBSERVED_ELSEWHERE};
use crate::observer::data_root::DataRoot;
use crate::observer::ownership::Ownership;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

// Generated fixtures stay in the ignored build tree, never real app-data roots.
fn unused_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join(format!("observer-startup-{}", uuid::Uuid::new_v4()))
}

fn existing_root() -> DataRoot {
    let path = unused_root();
    fs::create_dir_all(&path).unwrap();
    DataRoot::new(path).unwrap()
}

#[test]
fn a_free_root_is_owned_and_a_foreign_holder_means_observed_elsewhere() {
    let free = existing_root();
    assert!(matches!(decide(&free).unwrap(), Startup::Own(_)));

    let held = existing_root();
    let _other = Ownership::try_acquire(&held).unwrap().unwrap();
    assert!(matches!(decide(&held).unwrap(), Startup::ObservedElsewhere));
}

#[test]
fn an_absent_root_is_created_then_owned() {
    let root = DataRoot::new(unused_root().join("nested")).unwrap();
    assert!(!root.as_path().exists());
    assert!(matches!(decide(&root).unwrap(), Startup::Own(_)));
    assert!(root.as_path().join("observer.lock").is_file());
}

#[test]
fn a_root_that_is_a_file_is_an_error_not_a_silent_choice() {
    let path = unused_root();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"not a directory").unwrap();
    let root = DataRoot::new(path.clone()).unwrap();
    assert!(decide(&root).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"not a directory");
}

#[test]
fn the_owned_guard_excludes_a_second_decision_until_it_is_dropped() {
    let root = existing_root();
    let Startup::Own(guard) = decide(&root).unwrap() else { panic!("free root must be owned") };
    assert!(matches!(decide(&root).unwrap(), Startup::ObservedElsewhere));
    assert!(matches!(decide(&root).unwrap(), Startup::ObservedElsewhere));
    drop(guard);
    assert!(matches!(decide(&root).unwrap(), Startup::Own(_)));
}

#[test]
fn the_fixed_status_text_is_spanish_and_stable() {
    assert_eq!(OBSERVED_ELSEWHERE, "observador activo en otro proceso");
}

#[test]
fn idle_producers_are_built_without_emitting_or_touching_roots() {
    let sink: crate::collector::Sink = Arc::new(|_| panic!("an idle producer must not emit"));
    let absent = unused_root();
    let _ = idle(sink, Arc::new(AtomicBool::new(true)), absent.clone(), vec![absent.clone()], vec![absent.clone()]);
    assert!(!absent.exists());
}

#[test]
fn backfill_is_refused_without_ownership_and_writes_nothing() {
    assert!(super::require_owner(true).is_ok());
    let err = super::require_owner(false).unwrap_err();
    assert_eq!((err.code.as_str(), err.message.as_str()), ("observed_elsewhere", OBSERVED_ELSEWHERE));
}

#[test]
#[ignore = "child fixture for the cross-process test"]
fn startup_child_fixture() {
    use std::io::{Read, Write};
    let root = DataRoot::new(PathBuf::from(std::env::var_os("AETHER_STARTUP_TEST_ROOT").unwrap())).unwrap();
    let Startup::Own(_guard) = decide(&root).unwrap() else { panic!("fixture must own") };
    println!("STARTUP_READY");
    std::io::stdout().flush().unwrap();
    let mut input = Vec::new();
    std::io::stdin().read_to_end(&mut input).unwrap();
    std::process::exit(0);
}

struct Kill(std::process::Child);
impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn another_process_holding_the_root_means_observed_elsewhere_until_it_dies() {
    use std::io::BufRead;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    let root = existing_root();
    let mut child = Kill(Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "observer::startup::tests::startup_child_fixture", "--ignored", "--nocapture"])
        .env("AETHER_STARTUP_TEST_ROOT", root.as_path())
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap());
    let stdout = child.0.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout).lines().map_while(Result::ok) {
            if line.trim() == "STARTUP_READY" { let _ = tx.send(()); }
        }
    });
    rx.recv_timeout(Duration::from_secs(15)).expect("child did not take ownership");
    let during = decide(&root);
    child.0.kill().unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while child.0.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "child did not exit");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(matches!(during.unwrap(), Startup::ObservedElsewhere));
    assert!(matches!(decide(&root).unwrap(), Startup::Own(_)));
}
