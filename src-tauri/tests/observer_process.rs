//! Process-level tests of `aether-observer`. Designed by the independent verifier of U12.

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

// The binary now captures with the standard defaults (`Config::standard`): it binds the real collector port 47821 and reads real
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

const APP: &str = env!("CARGO_BIN_EXE_aether-tui");

/// Like `run`, but for the terminal client's `--observer` entry (same exe, no terminal UI start).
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

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};
    use std::path::Path;

    /// A short folder under the temp dir, so the socket path stays far below `sun_path`; removed on drop.
    struct Base(PathBuf);
    impl Base {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("aether-e2e-{}", &uuid::Uuid::new_v4().simple().to_string()[..12]));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Base {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    /// The command with its home, state and runtime folders inside `base`, so nothing of the user's is read or written.
    /// `runtime`: whether `XDG_RUNTIME_DIR` is set (otherwise the socket falls back to the state folder).
    fn command(program: &str, base: &Base, runtime: bool) -> Command {
        let mut command = Command::new(program);
        // A fixed PATH with no provider CLI on it: the observer's usage pollers run `agy`, `codex`... when they find them.
        command.env_clear().env("PATH", "/usr/bin:/bin")
            .env("HOME", base.0.join("home")).env("XDG_DATA_HOME", base.0.join("data"))
            .env("XDG_STATE_HOME", base.0.join("state")).env("XDG_CONFIG_HOME", base.0.join("config"))
            .env("XDG_CACHE_HOME", base.0.join("cache"));
        if runtime { command.env("XDG_RUNTIME_DIR", base.0.join("run")); }
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        command
    }

    fn mode(path: &Path) -> u32 { std::fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777 }

    fn socket_in(folder: &Path) -> Option<PathBuf> {
        std::fs::read_dir(folder).ok()?.flatten().map(|e| e.path())
            .find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("observer-v1-")))
    }

    fn wait_for<T>(what: &str, mut ready: impl FnMut() -> Option<T>) -> T {
        let started = Instant::now();
        loop {
            if let Some(found) = ready() { return found; }
            assert!(started.elapsed() < Duration::from_secs(20), "timed out waiting for {what}");
            sleep(Duration::from_millis(50));
        }
    }

    fn wait_exit(child: &mut Child) -> i32 {
        wait_for("the observer to exit", || child.try_wait().unwrap()).code().unwrap()
    }

    fn stop(base: &Base, runtime: bool, root: &Path) -> (i32, String, String) {
        let output = command(APP, base, runtime).arg("--observer-stop").arg("--data-root").arg(root).output().unwrap();
        (output.status.code().unwrap(), String::from_utf8(output.stdout).unwrap(), String::from_utf8(output.stderr).unwrap())
    }

    /// The whole life of the observer on Linux, through the real binaries: a private `0700`/`0600` socket under the
    /// runtime folder (or the state folder without `XDG_RUNTIME_DIR`), a second observer refused with exit 3 without
    /// touching it, an authenticated stop that exits 0 and removes the socket, and a stale socket of a killed observer
    /// replaced by the next one. Ignored like its Windows twin: the observer binds the real collector port.
    #[test]
    #[ignore = "starts a capturing observer: binds 127.0.0.1:47821 (home, state and runtime folders are redirected to a temp folder)"]
    fn the_observer_serves_on_a_private_socket_stops_cleanly_and_replaces_a_stale_one() {
        for runtime in [true, false] {
            let base = Base::new();
            let root = base.0.join("data-root");
            std::fs::create_dir_all(&root).unwrap();
            let folder = base.0.join(if runtime { "run" } else { "state" }).join("aether");
            let start = || {
                let mut child = command(BIN, &base, runtime);
                child.arg("--data-root").arg(&root).stdout(Stdio::null()).stderr(Stdio::null());
                Kill(child.spawn().unwrap())
            };

            let mut first = start();
            let socket = wait_for("the socket", || socket_in(&folder));
            assert_eq!(mode(&folder), 0o700, "runtime={runtime}");
            assert_eq!(mode(&socket), 0o600, "runtime={runtime}");
            assert!(std::fs::symlink_metadata(&socket).unwrap().file_type().is_socket());

            let second = command(BIN, &base, runtime).arg("--data-root").arg(&root).output().unwrap();
            assert_eq!(second.status.code(), Some(3));
            assert_eq!(String::from_utf8(second.stderr).unwrap(), "aether-observer: observer already running for this data root\n");
            assert!(std::fs::symlink_metadata(&socket).unwrap().file_type().is_socket(), "a second process unlinked a live socket");

            assert_eq!(stop(&base, runtime, &root), (0, "observador detenido\n".to_owned(), String::new()));
            assert_eq!(wait_exit(&mut first.0), 0);
            assert!(socket_in(&folder).is_none(), "the socket file outlived a clean stop");

            // A killed observer leaves its socket behind; the next owner of the data root replaces it.
            let mut killed = start();
            let stale = wait_for("the socket", || socket_in(&folder));
            killed.0.kill().unwrap();
            killed.0.wait().unwrap();
            assert!(std::fs::symlink_metadata(&stale).unwrap().file_type().is_socket(), "SIGKILL leaves the file behind");
            let mut next = start();
            wait_for("the replacement to serve", || (stop_probe(&base, runtime, &root)).then_some(()));
            assert_eq!(wait_exit(&mut next.0), 0);
            assert!(socket_in(&folder).is_none());
        }
    }

    /// Without `XDG_RUNTIME_DIR` the socket lives in `<state>/aether`, a folder other parts of Aether make `0755`: the
    /// observer tightens its own folder to `0700` and serves; a stop exits 0 and the socket is gone.
    #[test]
    #[ignore = "starts a capturing observer: binds 127.0.0.1:47821 (home, state and runtime folders are redirected to a temp folder)"]
    fn without_a_runtime_folder_the_observer_tightens_its_own_state_folder_and_serves() {
        let base = Base::new();
        let root = base.0.join("data-root");
        std::fs::create_dir_all(&root).unwrap();
        let folder = base.0.join("state").join("aether");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut child = command(BIN, &base, false);
        child.arg("--data-root").arg(&root).stdout(Stdio::null()).stderr(Stdio::piped());
        let mut observer = Kill(child.spawn().unwrap());
        let socket = wait_for("the socket", || socket_in(&folder));
        assert_eq!(mode(&folder), 0o700, "the folder was 0755 before");
        assert_eq!(mode(&socket), 0o600);
        assert_eq!(stop(&base, false, &root), (0, "observador detenido
".to_owned(), String::new()));
        assert_eq!(wait_exit(&mut observer.0), 0);
        assert!(socket_in(&folder).is_none(), "the socket file outlived a clean stop");
        assert_eq!(mode(&folder), 0o700);
    }

    /// A folder that is a symlink is refused and the reason reaches the user, as a fixed sentence without a path.
    #[test]
    #[ignore = "starts a capturing observer: binds 127.0.0.1:47821 (home, state and runtime folders are redirected to a temp folder)"]
    fn a_symlinked_socket_folder_is_refused_with_its_reason() {
        let base = Base::new();
        let root = base.0.join("data-root");
        std::fs::create_dir_all(&root).unwrap();
        let real = base.0.join("real");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::create_dir_all(base.0.join("state")).unwrap();
        std::os::unix::fs::symlink(&real, base.0.join("state").join("aether")).unwrap();
        let output = command(BIN, &base, false).arg("--data-root").arg(&root).output().unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(String::from_utf8(output.stderr).unwrap(), "aether-observer: observer server failed: observer socket folder is a symlink
");
        assert_eq!(mode(&real), 0o755, "the link's target is not touched");
        assert_eq!(std::fs::read_dir(&real).unwrap().count(), 0);
    }

    /// True once a stop request was answered (which also ends the observer it reached).
    fn stop_probe(base: &Base, runtime: bool, root: &Path) -> bool { stop(base, runtime, root).0 == 0 }
}
