//! Process-level tests of `aether-observer`. Designed by the independent verifier of U12.
#![cfg(windows)]

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_aether-observer");
const USAGE: &str = "aether-observer: usage: aether-observer --data-root <absolute path>\n";

/// Kills and reaps the child on drop, so a failed assertion never leaks a process.
struct Kill(Child);
impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Root(PathBuf);
impl Root {
    fn new(create: bool) -> Self {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("observer-proc-{}", uuid::Uuid::new_v4()));
        if create { std::fs::create_dir_all(&path).unwrap(); }
        Self(path)
    }
}
impl Drop for Root {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

/// Runs to exit within a bound; returns (code, stdout, stderr).
fn run(args: &[&str]) -> (i32, String, String) {
    let child = Command::new(BIN).args(args).stdin(Stdio::null())
        .stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut child = child;
    let started = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if started.elapsed() >= Duration::from_secs(10) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("observer did not exit");
        }
        sleep(Duration::from_millis(20));
    }
    let output = child.wait_with_output().unwrap();
    (output.status.code().unwrap(), String::from_utf8(output.stdout).unwrap(), String::from_utf8(output.stderr).unwrap())
}

fn start(root: &Root) -> Kill {
    Kill(Command::new(BIN).arg("--data-root").arg(&root.0)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap())
}

#[test]
fn usage_and_runtime_errors_have_fixed_exit_and_text() {
    let root = Root::new(true);
    let value = root.0.to_str().unwrap();
    for args in [vec![], vec!["--bogus"], vec!["--data-root"], vec!["--data-root", value, "--data-root", value]] {
        assert_eq!(run(&args), (2, String::new(), USAGE.to_owned()), "{args:?}");
    }
    assert_eq!(run(&["--data-root", "relative"]),
        (2, String::new(), "aether-observer: data root must be absolute\n".to_owned()));
    let missing = Root::new(false);
    assert_eq!(run(&["--data-root", missing.0.to_str().unwrap()]),
        (1, String::new(), "aether-observer: cannot open the observer data root\n".to_owned()));
    assert!(!missing.0.exists());
}

// The binary now captures with the desktop defaults: it binds the real collector port 47821 and reads real
// source roots, which no test may do (the ports/roots are not injectable from outside the process). The
// in-process equivalents are cli::tests (exit 3, bind failure, stop) and ownership/startup tests.
#[test]
#[ignore = "starts a capturing observer: binds 127.0.0.1:47821 and reads real source roots"]
fn second_instance_exits_3_and_guard_is_released_by_the_os() {
    let root = Root::new(true);
    let value = root.0.to_str().unwrap();
    let mut first = start(&root);
    sleep(Duration::from_secs(2));
    assert!(first.0.try_wait().unwrap().is_none(), "first instance exited early");
    assert_eq!(run(&["--data-root", value]),
        (3, String::new(), "aether-observer: observer already running for this data root\n".to_owned()));
    assert!(first.0.try_wait().unwrap().is_none(), "first instance was disturbed");
    drop(first); // killed without a graceful stop: the OS must release the lock
    // A new instance may need a moment while the OS reclaims the killed process.
    let started = Instant::now();
    let mut second = loop {
        let mut candidate = start(&root);
        sleep(Duration::from_millis(1500));
        if candidate.0.try_wait().unwrap().is_none() { break candidate; }
        assert!(started.elapsed() < Duration::from_secs(15), "guard was never released");
    };
    assert!(second.0.try_wait().unwrap().is_none());
}

const APP: &str = env!("CARGO_BIN_EXE_agent-radar");

/// Like `run`, but for the packaged app's `--observer` entry (same exe, no desktop start).
fn run_app(args: &[&str]) -> (i32, String, String) {
    let mut child = Command::new(APP).arg("--observer").args(args).stdin(Stdio::null())
        .stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let started = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if started.elapsed() >= Duration::from_secs(10) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("app --observer did not exit");
        }
        sleep(Duration::from_millis(20));
    }
    let output = child.wait_with_output().unwrap();
    (output.status.code().unwrap(), String::from_utf8(output.stdout).unwrap(), String::from_utf8(output.stderr).unwrap())
}

// Usage and runtime errors all exit before any guard, port or real root is touched.
#[test]
fn app_observer_flag_shares_exit_codes_and_messages() {
    let root = Root::new(true);
    let value = root.0.to_str().unwrap();
    for args in [vec![], vec!["--bogus"], vec!["--data-root"], vec!["--data-root", value, "--data-root", value]] {
        assert_eq!(run_app(&args), (2, String::new(), USAGE.to_owned()), "{args:?}");
    }
    assert_eq!(run_app(&["--data-root", "relative"]),
        (2, String::new(), "aether-observer: data root must be absolute\n".to_owned()));
    let missing = Root::new(false);
    assert_eq!(run_app(&["--data-root", missing.0.to_str().unwrap()]),
        (1, String::new(), "aether-observer: cannot open the observer data root\n".to_owned()));
    assert!(!missing.0.exists());
}

// Structural: the two same-exe branches come before any desktop initialization.
#[test]
fn main_rs_runs_headless_branches_before_the_desktop() {
    let main = include_str!("../src/main.rs");
    let host = main.find("terminal::HOST_FLAG").expect("terminal host branch");
    let observer = main.find("OBSERVER_FLAG").expect("observer branch");
    let desktop = main.find("agent_radar_lib::run()").expect("desktop start");
    assert!(host < observer && observer < desktop);
}
