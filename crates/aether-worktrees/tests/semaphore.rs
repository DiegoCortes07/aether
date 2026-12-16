//! Cross-process build/verify semaphore tests: atomic acquisition, contention with visible wait,
//! dead-PID recovery, corrupt-lock recovery, re-entrancy, and Node/Rust JSON compatibility.
mod common;

use aether_worktrees::semaphore::{self, Options, WaitEvent};
use common::Sandbox;
use std::{
    fs,
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    sync::{mpsc, Arc, Barrier, Mutex},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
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
        assert_eq!(path, dir.join("slot-0.lock"));
        let marker: serde_json::Value = serde_json::from_str(guard.held_env_value()).unwrap();
        assert_eq!(marker["slot"], 0);
        assert!(marker["lease"].as_str().is_some_and(|lease| !lease.is_empty() && lease.is_ascii()));
        assert!(path.is_file());

        let raw = fs::read_to_string(&path).unwrap();
        let json: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(json["pid"].as_u64(), Some(u64::from(std::process::id())));
        assert_eq!(json["label"].as_str(), Some("rust-test"));
        assert_eq!(json["lease"], marker["lease"]);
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
fn expired_and_legacy_markers_do_not_skip_acquisition() {
    let sandbox = Sandbox::new();
    let mut opts = test_options(sandbox.path("sem-expired"), "outer");
    let outer = semaphore::acquire(&opts, &mut |_| panic!("unexpected wait")).unwrap();
    let path = outer.slot_path().unwrap().to_owned();
    let marker = outer.held_env_value().to_owned();
    drop(outer);

    for inherited in [&marker, &path.to_string_lossy().into_owned()] {
        opts.already_held = Some(inherited.clone());
        let actual = semaphore::acquire(&opts, &mut |_| panic!("unexpected wait")).unwrap();
        assert!(!actual.is_reentrant(), "expired or legacy marker bypassed admission");
        assert_eq!(actual.slot_path(), Some(path.as_path()));
        assert_ne!(actual.held_env_value(), inherited);
        drop(actual);
        assert!(!path.exists());
    }

    // Even a matching lease in a leftover file cannot grant reentry after the owner dies.
    let marker: serde_json::Value = serde_json::from_str(&marker).unwrap();
    fs::write(&path, serde_json::json!({"pid": 99999999, "lease": marker["lease"]}).to_string()).unwrap();
    opts.already_held = Some(marker.to_string());
    let actual = semaphore::acquire(&opts, &mut |_| panic!("dead owner should be reclaimed immediately")).unwrap();
    assert!(!actual.is_reentrant());
    assert_eq!(actual.slot_path(), Some(path.as_path()));
    drop(actual);
    assert!(!path.exists());
}

#[test]
fn old_lease_cannot_reenter_the_same_slot_reused_by_the_same_pid() {
    let sandbox = Sandbox::new();
    let mut opts = test_options(sandbox.path("sem-reused"), "first");
    let first = semaphore::acquire(&opts, &mut |_| panic!("unexpected wait")).unwrap();
    let marker = first.held_env_value().to_owned();
    drop(first);

    let mut next = Some(semaphore::acquire(&opts, &mut |_| panic!("unexpected wait")).unwrap());
    let path = next.as_ref().unwrap().slot_path().unwrap().to_owned();
    let original = fs::read(&path).unwrap();
    opts.already_held = Some(marker);
    opts.label = "third".into();
    let mut events = Vec::new();
    let actual = semaphore::acquire(&opts, &mut |event| match event {
        WaitEvent::Waiting { holder_pid, holder_label, .. } => {
            assert_eq!(holder_pid, Some(std::process::id()));
            assert_eq!(holder_label, Some("first"));
            assert_eq!(fs::read(&path).unwrap(), original);
            drop(next.take().expect("only one wait before the owner releases"));
            events.push("waiting");
        }
        WaitEvent::Acquired { slot, .. } => {
            assert_eq!(slot, 0);
            events.push("acquired");
        }
    }).unwrap();
    assert!(!actual.is_reentrant());
    assert_eq!(events, ["waiting", "acquired"]);
    assert_eq!(actual.slot_path(), Some(path.as_path()));
    drop(actual);
    assert!(!path.exists());
}

#[test]
fn admission_excludes_all_claims_until_reclaim_and_handoff_finish() {
    for initial in [None, Some("{partial json"), Some(r#"{"pid":99999999,"label":"dead"}"#)] {
        let sandbox = Sandbox::new();
        let dir = sandbox.path("sem-gated");
        let path = dir.join("slot-0.lock");
        let gate = dir.join(".admission-v2");
        let earlier = gate.join(format!("{}-earlier", std::process::id()));
        fs::create_dir_all(earlier.join("t-1")).unwrap();
        fs::create_dir_all(gate.join("99999999-dead")).unwrap();
        if let Some(initial) = initial {
            fs::write(&path, initial).unwrap();
        }

        // The fixture owns admission until it publishes a replacement. The contender must
        // register and publish its ticket without touching even a missing/corrupt slot.
        let contender_path = path.clone();
        let (tx, rx) = mpsc::channel();
        let contender = thread::spawn(move || {
            let mut opts = test_options(dir, "contender");
            opts.corrupt_grace = Duration::ZERO;
            let guard = semaphore::acquire(&opts, &mut |event| {
                if let WaitEvent::Waiting { holder_pid, holder_label, .. } = event {
                    assert_eq!(holder_pid, Some(std::process::id()));
                    assert_eq!(holder_label, Some("handoff"));
                    assert!(!fs::read_dir(opts.dir.join(".admission-v2")).unwrap().flatten().any(|entry| {
                        entry.file_name().to_string_lossy().starts_with(&format!("{}-", std::process::id()))
                    }), "waiting callback ran with an active admission registration");
                    fs::remove_file(&contender_path).unwrap();
                }
            }).unwrap();
            tx.send(guard).unwrap();
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        let ticket_seen = loop {
            if fs::read_dir(&gate).unwrap().flatten().any(|entry| {
                entry.path() != earlier && entry.path().join("t-2").is_dir()
            }) {
                break true;
            }
            if contender.is_finished() || Instant::now() >= deadline {
                break false;
            }
            thread::sleep(Duration::from_millis(10));
        };
        let before = fs::read_to_string(&path).ok();
        if ticket_seen {
            fs::write(&path, format!(r#"{{"pid":{},"lease":"handoff","label":"handoff"}}"#, std::process::id())).unwrap();
        }
        fs::remove_dir_all(&earlier).unwrap();
        let guard = rx.recv_timeout(Duration::from_secs(5)).expect("contender did not complete after handoff");
        contender.join().unwrap();
        assert!(ticket_seen, "contender did not queue behind admission");
        assert_eq!(before.as_deref(), initial);
        assert_eq!(guard.slot_path(), Some(path.as_path()));
        drop(guard);
        assert!(!path.exists());
        assert!(gate.is_dir(), "shared admission directory persists");
    }
}

#[cfg(windows)]
#[test]
fn admission_retirement_retries_a_busy_registration_then_surfaces_a_persistent_failure() {
    use std::os::windows::fs::OpenOptionsExt;

    for unblock in [false, true] {
        let sandbox = Sandbox::new();
        let dir = sandbox.path("sem-retire");
        let path = dir.join("slot-0.lock");
        let gate = dir.join(".admission-v2");
        let earlier = gate.join(format!("{}-earlier", std::process::id()));
        fs::create_dir_all(earlier.join("t-1")).unwrap();
        let (tx, rx) = mpsc::channel();
        let contender = thread::spawn(move || {
            let opts = test_options(dir, "contender");
            tx.send(semaphore::acquire(&opts, &mut |_| panic!("slot is free"))).unwrap();
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        let registration = loop {
            let path = fs::read_dir(&gate).unwrap().flatten().map(|entry| entry.path())
                .find(|path| path != &earlier && path.join("t-2").is_dir());
            if path.is_some() || contender.is_finished() || Instant::now() >= deadline {
                break path;
            }
            thread::sleep(Duration::from_millis(5));
        };
        // Open the directory with FILE_FLAG_BACKUP_SEMANTICS and omit FILE_SHARE_DELETE.
        let pin = registration.as_ref().map(|registration| fs::OpenOptions::new().read(true)
            .share_mode(3).custom_flags(0x02000000).open(registration).unwrap());
        fs::remove_dir_all(&earlier).unwrap();
        let registration = registration.expect("contender did not publish its ticket");
        let result = if unblock {
            let early = rx.recv_timeout(Duration::from_millis(80));
            drop(pin);
            assert!(matches!(early, Err(mpsc::RecvTimeoutError::Timeout)), "claim returned before registration could retire");
            rx.recv_timeout(Duration::from_secs(5)).unwrap()
        } else {
            let result = rx.recv_timeout(Duration::from_secs(5));
            drop(pin);
            result.unwrap()
        };
        contender.join().unwrap();
        if unblock {
            let guard = result.unwrap();
            assert_eq!(guard.slot_path(), Some(path.as_path()));
            assert!(!registration.exists());
            drop(guard);
        } else {
            assert!(result.is_err(), "permanent retirement failure must not return a usable guard");
        }
        assert!(!path.exists(), "claim must not leak the slot on retirement failure");
        assert!(gate.is_dir());
    }
}

#[test]
fn live_leases_nest_across_rust_and_node_even_with_fewer_slots() {
    let sandbox = Sandbox::new();
    let dir = sandbox.path("sem-cross-nest");
    let opts = test_options(dir.clone(), "rust-holder");
    let outer = semaphore::acquire(&opts, &mut |_| panic!("unexpected wait")).unwrap();
    let verify = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/verify.mjs");
    let code = r#"
        import { pathToFileURL } from 'node:url';
        const { acquireBuildSlot } = await import(pathToFileURL(process.env.TEST_VERIFY));
        const { TEST_DIR: dir, TEST_HELD: marker } = process.env;
        const acquire = (env, slots) => acquireBuildSlot({ dir, env, slots, onWait() { throw Error('unexpected wait'); } });
        const nested = acquire({ AETHER_BUILD_SEMAPHORE_HELD: marker }, 1);
        if (!nested.reentrant || nested.heldEnvValue !== marker) throw Error('Rust lease rejected');
        nested.release();
        const owner = acquire({}, 2);
        if (owner.slot !== 1) throw Error('expected slot 1');
        console.log(owner.heldEnvValue);
        const deadline = setTimeout(() => { owner.release(); process.exitCode = 1; process.stdin.destroy(); }, 10000);
        process.stdin.resume();
        process.stdin.on('end', () => { clearTimeout(deadline); owner.release(); });
    "#;
    let mut child = Command::new("node").args(["--input-type=module", "-e", code])
        .env("TEST_VERIFY", verify).env("TEST_DIR", &dir).env("TEST_HELD", outer.held_env_value())
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let (tx, rx) = mpsc::channel();
    let reader = thread::spawn(move || {
        let mut marker = String::new();
        stdout.read_line(&mut marker).unwrap();
        tx.send(marker).unwrap();
    });
    let received = rx.recv_timeout(Duration::from_secs(5));
    if received.is_err() {
        let _ = child.kill();
    }
    reader.join().unwrap();
    let marker = received.unwrap_or_default();
    let marker = marker.trim();
    let path = dir.join("slot-1.lock");
    let original = fs::read(&path);
    let mut nested_opts = opts;
    nested_opts.already_held = Some(marker.to_owned());
    // Catch an assertion from the waiting callback so we still stop/reap the fixture.
    let nested = std::panic::catch_unwind(|| semaphore::acquire(&nested_opts, &mut |_| panic!("Node lease rejected")));
    let unchanged = fs::read(&path);
    drop(child.stdin.take());
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "Node nesting failed: {:?}", output);
    assert!(output.stderr.is_empty());
    let nested = nested.unwrap().unwrap();
    assert!(nested.is_reentrant());
    assert_eq!(nested.slot(), None);
    assert_eq!(nested.slot_path(), None);
    assert_eq!(nested.held_env_value(), marker);
    assert!(!marker.is_empty());
    assert_eq!(unchanged.unwrap(), original.unwrap());
    assert!(!path.exists());
    assert!(outer.slot_path().unwrap().exists());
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

    let mut child = Command::new("node")
        .args(["--input-type=module", "-e", &node_code])
        .env("TEST_SEM_DIR", &dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("node must be available to run cross-ecosystem test");

    // Keep holding the slot until Node reports that it is waiting for us, so a slow
    // Node startup can never race the release and skip the wait message.
    let (tx, rx) = mpsc::channel();
    let mut child_stderr = child.stderr.take().expect("piped stderr");
    let stderr_reader = thread::spawn(move || {
        let mut reader = BufReader::new(&mut child_stderr);
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            }
        }
    });

    let mut stderr = String::new();
    let mut timed_out = false;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(remaining) {
            Ok(line) => {
                stderr.push_str(&line);
                if line.contains("Esperando turno de compilación") {
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                timed_out = true;
                break;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    drop(guard);

    if timed_out {
        let _ = child.kill();
    } else {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            match rx.recv_timeout(remaining) {
                Ok(line) => stderr.push_str(&line),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let _ = child.kill();
                    break;
                }
            }
        }
    }
    let status = child.wait().unwrap();
    stderr_reader.join().unwrap();

    assert!(status.success(), "node waiter failed: {stderr}");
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
