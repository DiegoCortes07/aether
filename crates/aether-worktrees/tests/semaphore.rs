//! Cross-process build/verify semaphore tests: atomic acquisition, contention with visible wait,
//! dead-PID recovery, corrupt-lock recovery, re-entrancy, and Node/Rust JSON compatibility.
mod common;

use aether_worktrees::semaphore::{self, Options, WaitEvent};
use common::Sandbox;
use std::{
    fs,
    process::Command,
    sync::{Arc, Barrier, Mutex},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

fn test_options(dir: std::path::PathBuf, label: &str) -> Options {
    Options {
        dir,
        slots: 1,
        label: label.to_owned(),
        poll_interval: Duration::from_millis(40),
        reminder_interval: Duration::from_secs(10),
        corrupt_grace: Duration::from_secs(5),
        already_held: None,
    }
}

#[test]
fn acquires_writes_json_payload_and_releases_on_drop() {
    let sandbox = Sandbox::new();
    let dir = sandbox.path("sem");
    let opts = test_options(dir.clone(), "rust-test");

    let slot_path = {
        let guard = semaphore::acquire(&opts, &mut |_| {}).unwrap();
        assert!(!guard.is_reentrant());
        assert_eq!(guard.slot(), Some(0));
        let path = guard.slot_path().expect("non-reentrant guard has slot path").to_path_buf();
        assert_eq!(guard.held_env_value(), path.to_string_lossy());
        assert!(path.is_file());

        let raw = fs::read_to_string(&path).unwrap();
        let json: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(json["pid"].as_u64(), Some(u64::from(std::process::id())));
        assert_eq!(json["label"].as_str(), Some("rust-test"));
        assert!(json["startedAt"].as_u64().is_some());
        path
    };

    assert!(!slot_path.exists(), "lock file must be removed on Drop");
}

#[test]
fn contention_across_threads_emits_waiting_and_acquired_events() {
    let sandbox = Sandbox::new();
    let dir = sandbox.path("sem-contention");
    let barrier = Arc::new(Barrier::new(2));

    let holder_dir = dir.clone();
    let holder_barrier = Arc::clone(&barrier);
    let holder = thread::spawn(move || {
        let opts = test_options(holder_dir, "holder-thread");
        let _guard = semaphore::acquire(&opts, &mut |_| {}).unwrap();
        holder_barrier.wait();
        thread::sleep(Duration::from_millis(250));
    });

    barrier.wait();

    let events: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let events_ref = Arc::clone(&events);
    let waiter_opts = test_options(dir.clone(), "waiter-thread");
    let guard = semaphore::acquire(&waiter_opts, &mut |event| match event {
        WaitEvent::Waiting { holder_pid, holder_label, .. } => {
            events_ref.lock().unwrap().push(format!("waiting:{:?}:{:?}", holder_pid, holder_label));
        }
        WaitEvent::Acquired { slot, .. } => {
            events_ref.lock().unwrap().push(format!("acquired:{slot}"));
        }
    })
    .unwrap();
    drop(guard);
    holder.join().unwrap();

    let recorded = events.lock().unwrap();
    assert!(
        recorded.iter().any(|e| e == &format!("waiting:Some({}):Some(\"holder-thread\")", std::process::id())),
        "expected waiting event with holder pid and label, got: {recorded:?}"
    );
    assert!(recorded.iter().any(|e| e == "acquired:0"), "expected acquired event, got: {recorded:?}");
}

#[test]
fn recovers_stale_lock_owned_by_dead_pid() {
    let sandbox = Sandbox::new();
    let dir = sandbox.path("sem-dead");
    fs::create_dir_all(&dir).unwrap();

    let dead_pid: u32 = 99_999_999;
    assert!(!semaphore::is_pid_alive(dead_pid));
    let slot_path = dir.join("slot-0.lock");
    fs::write(&slot_path, format!(r#"{{"pid":{dead_pid},"startedAt":1,"label":"crashed"}}"#)).unwrap();

    let mut waited = false;
    let opts = test_options(dir, "recovered");
    let guard = semaphore::acquire(&opts, &mut |ev| {
        if matches!(ev, WaitEvent::Waiting { .. }) {
            waited = true;
        }
    })
    .unwrap();
    assert!(!waited, "dead-PID lock should be reclaimed immediately without waiting");
    assert_eq!(guard.slot(), Some(0));

    let json: serde_json::Value = serde_json::from_str(&fs::read_to_string(&slot_path).unwrap()).unwrap();
    assert_eq!(json["pid"].as_u64(), Some(u64::from(std::process::id())));
    assert_eq!(json["label"].as_str(), Some("recovered"));
}

#[test]
fn recovers_corrupt_lock_older_than_grace_period() {
    let sandbox = Sandbox::new();
    let dir = sandbox.path("sem-corrupt");
    fs::create_dir_all(&dir).unwrap();
    let slot_path = dir.join("slot-0.lock");
    fs::write(&slot_path, "{broken json").unwrap();

    // Use a zero-duration grace so the corrupt lock is immediately eligible for cleanup.
    let mut opts = test_options(dir, "after-corrupt");
    opts.corrupt_grace = Duration::ZERO;
    thread::sleep(Duration::from_millis(20));

    let guard = semaphore::acquire(&opts, &mut |_| {}).unwrap();
    assert_eq!(guard.slot(), Some(0));
    let json: serde_json::Value = serde_json::from_str(&fs::read_to_string(&slot_path).unwrap()).unwrap();
    assert_eq!(json["label"].as_str(), Some("after-corrupt"));
}

#[test]
fn reentrant_acquisition_skips_lock_and_preserves_outer_file() {
    let sandbox = Sandbox::new();
    let dir = sandbox.path("sem-reentrant");
    let outer = semaphore::acquire(&test_options(dir.clone(), "outer"), &mut |_| {}).unwrap();
    let outer_path = outer.slot_path().unwrap().to_path_buf();

    let mut inner_opts = test_options(dir, "inner");
    inner_opts.already_held = Some(outer.held_env_value().to_owned());
    let inner = semaphore::acquire(&inner_opts, &mut |_| {}).unwrap();
    assert!(inner.is_reentrant());
    assert_eq!(inner.slot(), None);
    assert_eq!(inner.held_env_value(), outer.held_env_value());
    drop(inner);

    assert!(outer_path.exists(), "dropping re-entrant guard must not remove outer lock");
    drop(outer);
    assert!(!outer_path.exists());
}

#[test]
fn cross_ecosystem_json_lock_compatible_with_node_verify_script() {
    let sandbox = Sandbox::new();
    let dir = sandbox.path("sem-cross");
    let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
    let verify_mjs = repo_root.join("scripts").join("verify.mjs");

    // Hold slot-0 in Rust; verify Node's acquireBuildSlot sees our PID and label, waits, and acquires after release.
    let opts = test_options(dir.clone(), "rust-holder");
    let guard = semaphore::acquire(&opts, &mut |_| {}).unwrap();

    let node_code = format!(
        "import {{ acquireBuildSlot }} from 'file:///{}'; \
         const g = acquireBuildSlot({{ dir: process.env.TEST_SEM_DIR, slots: 1, label: 'node-waiter', env: {{}}, pollMs: 40, reminderMs: 10000 }}); \
         g.release();",
        verify_mjs.to_string_lossy().replace('\\', "/")
    );

    let child = Command::new("node")
        .args(["--input-type=module", "-e", &node_code])
        .env("TEST_SEM_DIR", &dir)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("node must be available to run cross-ecosystem test");

    thread::sleep(Duration::from_millis(250));
    drop(guard);

    let output = child.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "node waiter failed: {stderr}");
    assert!(
        stderr.contains(&format!("PID {}, rust-holder", std::process::id())),
        "expected Node to parse Rust JSON lock and wait visibly, got stderr:\n{stderr}"
    );
    assert!(stderr.contains("Turno de compilación obtenido"), "expected acquired message, got stderr:\n{stderr}");

    // Also verify Rust can read a Node-written lock format with Unix timestamp.
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    let slot_path = dir.join("slot-0.lock");
    fs::write(&slot_path, format!(r#"{{"pid":99999999,"startedAt":{now},"label":"node-dead"}}"#)).unwrap();
    let reclaimed = semaphore::acquire(&opts, &mut |_| {}).unwrap();
    assert_eq!(reclaimed.slot(), Some(0));
}
