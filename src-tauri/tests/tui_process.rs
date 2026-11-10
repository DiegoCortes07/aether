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

/// `aether-tui --observer ...` must be the observer entry, not the TUI: identical to `agent-radar --observer`.
#[cfg(windows)]
mod helper_dispatch {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::process::{Command, Stdio};

    fn run(exe: &str, args: &[OsString]) -> (Option<i32>, Vec<u8>, Vec<u8>) {
        let o = Command::new(exe).arg("--observer").args(args).stdin(Stdio::null())
            .stdout(Stdio::piped()).stderr(Stdio::piped()).output().unwrap();
        (o.status.code(), o.stdout, o.stderr)
    }

    fn same_as_desktop(args: Vec<OsString>) -> (Option<i32>, Vec<u8>, Vec<u8>) {
        let tui = run(env!("CARGO_BIN_EXE_aether-tui"), &args);
        let desktop = run(env!("CARGO_BIN_EXE_agent-radar"), &args);
        assert_eq!(tui, desktop, "args {args:?}");
        tui
    }

    #[test]
    fn observer_without_args_matches_desktop() {
        assert_ne!(same_as_desktop(vec![]).2, super::REFUSAL);
    }

    #[test]
    fn observer_relative_root_matches_desktop() {
        let r = same_as_desktop(vec!["--data-root".into(), "relative".into()]);
        assert_eq!(r.0, Some(2));
    }

    #[test]
    fn observer_lone_surrogate_relative_root_matches_desktop() {
        let v = OsString::from_wide(&['r' as u16, 0xD800, 'x' as u16]);
        let r = same_as_desktop(vec!["--data-root".into(), v]);
        assert_eq!(r.0, Some(2));
    }

    #[test]
    fn observer_missing_absolute_root_matches_desktop() {
        let missing = std::env::temp_dir().join(format!("t8f-missing-{}", std::process::id())).join("none");
        let r = same_as_desktop(vec!["--data-root".into(), missing.clone().into_os_string()]);
        assert_eq!(r.0, Some(1));
        assert!(!missing.exists());
    }
}

/// `--terminal-host` has no early-exit path (it would start a real host in the user's base dir), so the
/// dispatch is pinned structurally: both binaries call the one shared function before their normal entry.
#[test]
fn both_binaries_use_the_shared_dispatch_before_their_entry() {
    let tui = include_str!("../src/bin/aether-tui.rs");
    let desktop = include_str!("../src/main.rs");
    let lib = include_str!("../src/lib.rs");
    let at = |s: &str, p: &str| s.find(p).unwrap_or_else(|| panic!("missing {p}"));
    assert!(at(tui, "dispatch_helper(") < at(tui, "run_tui()"));
    assert!(at(desktop, "dispatch_helper(") < at(desktop, "agent_radar_lib::run()"));
    let f = &lib[at(lib, "pub fn dispatch_helper")..];
    assert!(at(f, "terminal::HOST_FLAG") < at(f, "OBSERVER_FLAG"));
    assert!(f.contains("terminal::host::main()"));
}
