use super::run::{default_scratch_dir, resolve_target_dir, run_allowed_with_scratch, RunOutcome};
use crate::verify::allowlist;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::TEST_RUN_SERIAL as TEST_SERIAL;

fn temp_dir(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "aether_run_{name}_{}_{}",
        std::process::id(),
        nanos
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn disallowed_commands_are_refused_with_scope_message() {
    let project = temp_dir("refuse");
    let scratch = temp_dir("refuse_scratch");
    let stop = AtomicBool::new(false);

    for cmd in [
        "cargo clippy --fix",
        "cargo fix",
        "powershell -c whoami",
        "cmd /c dir",
        "cargo check && echo hi",
    ] {
        let err = run_allowed_with_scratch(&project, cmd, None, scratch.clone(), &stop)
            .expect_err(&format!("{cmd:?} should be refused"));
        assert!(
            err.contains("solo comandos de verificación permitidos"),
            "{cmd}: {err}"
        );
    }

    let _ = std::fs::remove_dir_all(&project);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn resolve_target_dir_reuses_project_or_manifest_target() {
    let project = Path::new("C:/repo");
    let root_check = allowlist::check_aether("cargo check").unwrap();
    assert_eq!(
        resolve_target_dir(project, &root_check),
        Some(project.join("target"))
    );

    let sub_check = allowlist::check_aether("cargo check --manifest-path src-tauri/Cargo.toml").unwrap();
    assert_eq!(
        resolve_target_dir(project, &sub_check),
        Some(project.join("src-tauri").join("target"))
    );

    let eq_check = allowlist::check_aether("cargo clippy --manifest-path=src-tauri/Cargo.toml").unwrap();
    assert_eq!(
        resolve_target_dir(project, &eq_check),
        Some(project.join("src-tauri").join("target"))
    );

    let node_check = allowlist::check_aether("node --test").unwrap();
    assert_eq!(resolve_target_dir(project, &node_check), None);
}

#[test]
fn default_scratch_dir_points_under_aether_run_scratch() {
    let dir = default_scratch_dir();
    assert!(dir.ends_with("aether-run-scratch"), "{dir:?}");
}

#[test]
fn stop_flag_set_before_execution_returns_stopped_immediately() {
    let project = temp_dir("pre_stop");
    let scratch = temp_dir("pre_stop_scratch");
    let stop = AtomicBool::new(true);

    let run = run_allowed_with_scratch(&project, "node --test", None, scratch.clone(), &stop)
        .expect("pre-stopped run returns Ok(Stopped)");
    assert_eq!(run.outcome, RunOutcome::Stopped);
    assert_eq!(run.duration_ms, 0);

    let _ = std::fs::remove_dir_all(&project);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn node_test_passes_and_fails_and_caps_large_output() {
    let _serial = TEST_SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let project = temp_dir("node_pass_fail");
    let scratch = temp_dir("node_pass_fail_scratch");
    let stop = AtomicBool::new(false);

    std::fs::write(
        project.join("pass.test.mjs"),
        "import test from 'node:test';\nimport assert from 'node:assert/strict';\ntest('ok', () => { assert.equal(1 + 1, 2); });\n",
    )
    .unwrap();
    let pass_run = run_allowed_with_scratch(
        &project,
        "node --test pass.test.mjs",
        Some(Duration::from_secs(15)),
        scratch.clone(),
        &stop,
    )
    .unwrap();
    assert_eq!(pass_run.outcome, RunOutcome::Passed, "{pass_run:?}");
    assert_eq!(pass_run.cwd, project);

    std::fs::write(
        project.join("fail.test.mjs"),
        "import test from 'node:test';\nimport assert from 'node:assert/strict';\ntest('bad', () => { assert.equal(1, 2); });\n",
    )
    .unwrap();
    let fail_run = run_allowed_with_scratch(
        &project,
        "node --test fail.test.mjs",
        Some(Duration::from_secs(15)),
        scratch.clone(),
        &stop,
    )
    .unwrap();
    assert!(
        matches!(fail_run.outcome, RunOutcome::Failed { exit_code: Some(1), .. }),
        "{fail_run:?}"
    );

    std::fs::write(
        project.join("big.test.mjs"),
        "import test from 'node:test';\ntest('big', () => { for (let i = 0; i < 4000; i++) console.log('line-' + i + '-' + 'x'.repeat(40)); });\n",
    )
    .unwrap();
    let big_run = run_allowed_with_scratch(
        &project,
        "node --test big.test.mjs",
        Some(Duration::from_secs(15)),
        scratch.clone(),
        &stop,
    )
    .unwrap();
    assert_eq!(big_run.outcome, RunOutcome::Passed, "{big_run:?}");
    assert!(big_run.truncated, "expected large output to be truncated");
    assert!(big_run.total_bytes > big_run.output.len() as u64);

    let _ = std::fs::remove_dir_all(&project);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn timeout_kills_process_tree_and_grandchild() {
    let _serial = TEST_SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let project = temp_dir("timeout_tree");
    let scratch = temp_dir("timeout_tree_scratch");
    let stop = AtomicBool::new(false);

    std::fs::write(
        project.join("grandchild.cjs"),
        r#"const fs = require('node:fs');
const beat = () => fs.appendFileSync('beat.txt', 'x');
beat();
const timer = setInterval(beat, 80);
// Bound the fixture's lifetime even if process-tree cleanup regresses.
setTimeout(() => clearInterval(timer), 120000);
"#,
    )
    .unwrap();
    std::fs::write(
        project.join("hang.test.mjs"),
        r#"import test from 'node:test';
import { spawn } from 'node:child_process';
import { setTimeout as delay } from 'node:timers/promises';

test('hang', async () => {
  // Simulate a busy test host taking longer than the former 2.5 s Windows deadline.
  await delay(3000);
  spawn(process.execPath, ['grandchild.cjs'], { stdio: 'ignore' });
  await delay(120000);
});
"#,
    )
    .unwrap();

    // The timeout also covers node --test starting its worker and the grandchild.
    // They run at low priority, so a loaded machine (the whole suite at once) may need more than the first one: a run
    // that ended before the grandchild existed proves nothing about the tree and is repeated with a longer timeout.
    let heartbeat = project.join("beat.txt");
    let beats = || std::fs::metadata(&heartbeat).map_or(0, |m| m.len());
    let mut runs = Vec::new();
    for timeout in [10, 20, 40].map(Duration::from_secs) {
        let started = Instant::now();
        let run = run_allowed_with_scratch(
            &project,
            "node --test hang.test.mjs",
            Some(timeout),
            scratch.clone(),
            &stop,
        )
        .unwrap();
        assert_eq!(run.outcome, RunOutcome::TimedOut, "{run:?}");
        assert!(started.elapsed() < timeout + Duration::from_secs(5), "{run:?}");
        runs.push(run);
        if beats() > 0 {
            break;
        }
    }

    let before = beats();
    assert!(before > 0, "grandchild should have written heartbeat: {runs:?}");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(before, beats(), "grandchild must be dead after timeout");

    let _ = std::fs::remove_dir_all(&project);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn concurrent_run_is_rejected_while_another_check_is_in_progress() {
    let _serial = TEST_SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let project = temp_dir("concurrent");
    let scratch = temp_dir("concurrent_scratch");

    std::fs::write(
        project.join("slow.test.mjs"),
        "import test from 'node:test';\ntest('slow', async () => { await new Promise((r) => setTimeout(r, 2000)); });\n",
    )
    .unwrap();

    let stop = Arc::new(AtomicBool::new(false));
    let p1 = project.clone();
    let s1 = scratch.clone();
    let stop1 = stop.clone();
    let handle = std::thread::spawn(move || {
        run_allowed_with_scratch(&p1, "node --test slow.test.mjs", Some(Duration::from_secs(10)), s1, &stop1)
    });

    // Wait briefly until the first run has acquired the lock, then assert contention.
    let mut saw_busy = false;
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(50));
        let stop2 = AtomicBool::new(false);
        match run_allowed_with_scratch(
            &project,
            "node --test slow.test.mjs",
            Some(Duration::from_secs(10)),
            scratch.clone(),
            &stop2,
        ) {
            Err(msg) if msg.contains("ya hay una comprobación en curso") => {
                saw_busy = true;
                break;
            }
            _ => {}
        }
    }
    stop.store(true, Ordering::SeqCst);
    let _ = handle.join();
    assert!(saw_busy, "expected concurrent run_allowed call to be rejected");

    let _ = std::fs::remove_dir_all(&project);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn a_check_that_runs_as_a_job_waits_for_its_turn_and_stops_waiting_when_it_is_told() {
    use super::run::turn;
    use crate::verify::exec::{followed, Live};
    let _serial = TEST_SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let (go, stop, live) = (AtomicBool::new(false), AtomicBool::new(false), Live::default());
    let project = Path::new(".");
    let first = turn(project, &go).unwrap().expect("nobody has it");
    assert!(turn(project, &go).is_err_and(|why| why.contains("ya hay una comprobación en curso")), "nobody follows this one");
    std::thread::scope(|scope| {
        let stopped = scope.spawn(|| followed(&live, || turn(project, &stop).unwrap().is_none()));
        while live.text().is_empty() { std::thread::sleep(Duration::from_millis(10)); }
        let second = scope.spawn(|| followed(&Live::default(), || turn(project, &go).unwrap().is_some()));
        std::thread::sleep(Duration::from_millis(200));
        assert!(!stopped.is_finished() && !second.is_finished());
        stop.store(true, Ordering::SeqCst);
        assert!(stopped.join().unwrap(), "it leaves without the turn");
        drop(first);
        assert!(second.join().unwrap(), "and the other one gets it");
    });
    assert_eq!(live.text(), "Espera su turno: hay otra comprobación en marcha.\n", "said once");
}

#[test]
fn resolve_target_dir_never_escapes_project_on_dot_empty_or_duplicate_manifest_path() {
    let project = Path::new("C:/workspace/repo");
    for cmd in [
        "cargo check --manifest-path .",
        "cargo check --manifest-path ./",
        "cargo check --manifest-path=",
        "cargo check --manifest-path . --manifest-path src-tauri/Cargo.toml",
        "cargo check --manifest-path src-tauri/Cargo.toml --manifest-path Cargo.toml",
    ] {
        assert!(
            allowlist::check_aether(cmd).is_err(),
            "allowlist should reject malformed or duplicate manifest-path: {cmd:?}"
        );
    }

    // Even if a Checked struct were constructed directly with dot/empty manifest paths,
    // resolve_target_dir must never escape `project`.
    for args in [
        vec!["check".into(), "--manifest-path".into(), ".".into()],
        vec!["check".into(), "--manifest-path".into(), "./".into()],
        vec!["check".into(), "--manifest-path=".into()],
        vec!["check".into(), "--manifest-path".into(), "Cargo.toml".into()],
        vec!["check".into(), "--manifest-path".into(), "src-tauri/Cargo.toml".into()],
    ] {
        let checked = allowlist::Checked { program: allowlist::Program::Cargo, args };
        let target = resolve_target_dir(project, &checked).expect("cargo target_dir");
        assert!(
            target.starts_with(project),
            "target_dir escaped project for {:?}: {target:?}",
            checked.args
        );
    }
}

// Live test of 2026-12-25: a failed `npm test` was told as «verificación fallida: ℹ tests 3».
#[test]
fn the_counts_of_node_are_told_as_a_sentence_with_the_tests_that_failed() {
    use super::run::told;
    let failed = "✔ aplica el cupón (9.9ms)\n✖ envío gratis desde 30000 (15.1ms)\nℹ tests 3\nℹ suites 0\nℹ pass 2\nℹ fail 1\n✖ failing tests:\n✖ envío gratis desde 30000 (15.1ms)\n";
    assert_eq!(told(failed, "ℹ tests 3"), "2 de 3 pruebas pasan; falla «envío gratis desde 30000»");
    assert_eq!(told("ℹ tests 3\nℹ pass 3\nℹ fail 0\n", "ℹ tests 3"), "3 de 3 pruebas pasan");
    assert_eq!(told("# tests 9\n# pass 4\n# fail 5\n", "# tests 9"), "4 de 9 pruebas pasan; fallan 5");
    for own in ["test result: ok. 10 passed; 0 failed", ""] { assert_eq!(told("running 10 tests\n", own), own, "another runner's summary stays as it is"); }
}
