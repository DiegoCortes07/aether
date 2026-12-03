//! Process-level pins for `aether-tui` when it is NOT attached to a terminal (tests/CI): it must
//! refuse before touching raw mode or the alternate screen, and never block waiting for keys.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const DEADLINE: Duration = Duration::from_secs(20);
const REFUSAL: &[u8] = b"aether-tui needs an interactive terminal\n";

/// Kills the child on drop so a regression that blocks can never hang the suite.
struct Kill(Child);
impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn drain(mut pipe: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = pipe.read_to_end(&mut v);
        v
    })
}

fn run(stdin: Stdio) -> (Option<i32>, Vec<u8>, Vec<u8>) {
    let child = Command::new(env!("CARGO_BIN_EXE_aether-tui"))
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn aether-tui");
    let mut child = Kill(child);
    let out = drain(child.0.stdout.take().unwrap());
    let err = drain(child.0.stderr.take().unwrap());
    let start = Instant::now();
    let code = loop {
        if let Some(status) = child.0.try_wait().unwrap() {
            break status.code();
        }
        assert!(start.elapsed() < DEADLINE, "aether-tui did not exit without a terminal");
        std::thread::sleep(Duration::from_millis(20));
    };
    (code, out.join().unwrap(), err.join().unwrap())
}

#[test]
fn piped_stdout_and_null_stdin_refuse_with_exit_2() {
    let (code, out, err) = run(Stdio::null());
    assert_eq!(code, Some(2));
    assert!(out.is_empty(), "stdout must stay empty, got {out:?}");
    assert_eq!(err, REFUSAL);
}

#[test]
fn piped_stdin_also_refuses_and_prints_nothing_on_stdout() {
    let (code, out, err) = run(Stdio::piped());
    assert_eq!(code, Some(2));
    assert!(out.is_empty(), "stdout must stay empty, got {out:?}");
    assert_eq!(err, REFUSAL);
}

/// `aether-tui --setup` is the guided setup on every supported platform: without a terminal it refuses before touching the
/// database or the user's files (the wizard is interactive only), with exit 2 and nothing on stdout.
#[test]
fn setup_without_a_terminal_refuses_with_exit_2_on_every_platform() {
    let out = Command::new(env!("CARGO_BIN_EXE_aether-tui"))
        .arg("--setup")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("spawn aether-tui --setup");
    assert_eq!(out.status.code(), Some(2), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert!(out.stdout.is_empty(), "stdout must stay empty, got {:?}", out.stdout);
    assert_eq!(out.stderr, b"aether-tui --setup necesita una terminal interactiva.\n");
}

/// `aether-tui --observer ...` must be the observer entry, not the TUI: identical to the `aether-observer` binary.
mod helper_dispatch {
    use std::ffi::OsString;
    use std::process::{Command, Stdio};

    fn run(mut command: Command, args: &[OsString]) -> (Option<i32>, Vec<u8>, Vec<u8>) {
        let o = command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).output().unwrap();
        (o.status.code(), o.stdout, o.stderr)
    }

    fn same_as_observer(args: Vec<OsString>) -> (Option<i32>, Vec<u8>, Vec<u8>) {
        let mut tui = Command::new(env!("CARGO_BIN_EXE_aether-tui"));
        tui.arg("--observer");
        let tui = run(tui, &args);
        let observer = run(Command::new(env!("CARGO_BIN_EXE_aether-observer")), &args);
        assert_eq!(tui, observer, "args {args:?}");
        tui
    }

    #[test]
    fn observer_without_args_matches_the_observer_binary() {
        assert_ne!(same_as_observer(vec![]).2, super::REFUSAL);
    }

    #[test]
    fn observer_relative_root_matches_the_observer_binary() {
        let r = same_as_observer(vec!["--data-root".into(), "relative".into()]);
        assert_eq!(r.0, Some(2));
    }

    /// A relative root that is not valid text: a lone UTF-16 surrogate on Windows, a byte that is not UTF-8 on Unix.
    #[test]
    fn observer_invalid_text_relative_root_matches_the_observer_binary() {
        #[cfg(windows)]
        let v = {
            use std::os::windows::ffi::OsStringExt;
            OsString::from_wide(&['r' as u16, 0xD800, 'x' as u16])
        };
        #[cfg(unix)]
        let v = {
            use std::os::unix::ffi::OsStringExt;
            OsString::from_vec(vec![b'r', 0xFF, b'x'])
        };
        let r = same_as_observer(vec!["--data-root".into(), v]);
        assert_eq!(r.0, Some(2));
    }

    #[test]
    fn observer_missing_absolute_root_matches_the_observer_binary() {
        let missing = std::env::temp_dir().join(format!("t8f-missing-{}", std::process::id())).join("none");
        let r = same_as_observer(vec!["--data-root".into(), missing.clone().into_os_string()]);
        assert_eq!(r.0, Some(1));
        assert!(!missing.exists());
    }
}

/// `--terminal-host` has no early-exit path (it would start a real host in the user's base dir), so the
/// dispatch is pinned structurally: the client binary calls the one shared function before its normal entry.
#[test]
fn the_client_binary_uses_the_shared_dispatch_before_its_entry() {
    let tui = include_str!("../src/bin/aether-tui.rs");
    let lib = include_str!("../src/lib.rs");
    let at = |s: &str, p: &str| s.find(p).unwrap_or_else(|| panic!("missing {p}"));
    assert!(at(tui, "dispatch_helper(") < at(tui, "run_tui()"));
    let f = &lib[at(lib, "pub fn dispatch_helper")..];
    assert!(at(f, "terminal::HOST_FLAG") < at(f, "OBSERVER_FLAG"));
    assert!(f.contains("terminal::host::main()"));
}
