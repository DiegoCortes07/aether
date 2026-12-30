//! Guard behavior against a recording fake: no real console is touched, except the pseudo console of its own that
//! `a_console_mode_changed_by_another_program_gives_the_mouse_back` opens.

use super::*;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;

/// Serializes the tests that swap the process-wide panic hook.
static HOOK_LOCK: Mutex<()> = Mutex::new(());

/// Shared event log. Only the creating thread records, so a panic in an unrelated parallel test
/// that happens to run our hook cannot pollute the assertions.
#[derive(Clone)]
struct Log {
    owner: ThreadId,
    events: Arc<Mutex<Vec<&'static str>>>,
}

impl Log {
    fn new() -> Self {
        Log { owner: std::thread::current().id(), events: Arc::default() }
    }
    fn push(&self, e: &'static str) {
        if std::thread::current().id() == self.owner {
            self.events.lock().unwrap().push(e);
        }
    }
    fn take(&self) -> Vec<&'static str> {
        std::mem::take(&mut *self.events.lock().unwrap())
    }
}

struct Fake {
    log: Log,
    fail_on: Option<&'static str>,
}

impl Fake {
    fn new(log: &Log) -> Self {
        Fake { log: log.clone(), fail_on: None }
    }
    fn failing(log: &Log, op: &'static str) -> Self {
        Fake { log: log.clone(), fail_on: Some(op) }
    }
    fn step(&mut self, op: &'static str) -> io::Result<()> {
        if self.fail_on == Some(op) {
            return Err(io::Error::other(op));
        }
        self.log.push(op);
        Ok(())
    }
}

impl Term for Fake {
    fn raw_on(&mut self) -> io::Result<()> { self.step("raw_on") }
    fn alt_on(&mut self) -> io::Result<()> { self.step("alt_on") }
    fn hide_cursor(&mut self) -> io::Result<()> { self.step("hide") }
    fn mouse_on(&mut self) -> io::Result<()> { self.step("mouse_on") }
    fn mouse_off(&mut self) -> io::Result<()> { self.step("mouse_off") }
    fn show_cursor(&mut self) -> io::Result<()> { self.step("show") }
    fn alt_off(&mut self) -> io::Result<()> { self.step("alt_off") }
    fn raw_off(&mut self) -> io::Result<()> { self.step("raw_off") }
}

/// Puts the original panic hook back even when an assertion fails.
struct HookSaver(Option<Box<dyn Fn(&std::panic::PanicHookInfo<'_>) + Sync + Send + 'static>>);
impl HookSaver {
    fn new() -> Self { HookSaver(Some(std::panic::take_hook())) }
}
impl Drop for HookSaver {
    fn drop(&mut self) {
        if let Some(h) = self.0.take() {
            std::panic::set_hook(h);
        }
    }
}

const ENTER: [&str; 4] = ["raw_on", "alt_on", "hide", "mouse_on"];
const LEAVE: [&str; 4] = ["mouse_off", "show", "alt_off", "raw_off"];

#[test]
fn enter_enables_raw_then_alt_then_hides_cursor_then_captures_the_mouse() {
    let log = Log::new();
    let _guard = Guard::enter_unhooked(Fake::new(&log)).unwrap();
    assert_eq!(log.take(), ENTER);
}

#[test]
fn drop_restores_in_reverse_order() {
    let log = Log::new();
    let guard = Guard::enter_unhooked(Fake::new(&log)).unwrap();
    log.take();
    drop(guard);
    assert_eq!(log.take(), LEAVE);
}

#[test]
fn restore_is_idempotent_including_the_final_drop() {
    let log = Log::new();
    let mut guard = Guard::enter_unhooked(Fake::new(&log)).unwrap();
    log.take();
    guard.restore().unwrap();
    assert_eq!(log.take(), LEAVE);
    guard.restore().unwrap();
    drop(guard);
    assert!(log.take().is_empty());
}

#[test]
fn failure_at_step_two_rolls_back_step_one_only() {
    let log = Log::new();
    let err = Guard::enter_unhooked(Fake::failing(&log, "alt_on")).err().unwrap();
    assert_eq!(err.to_string(), "alt_on");
    assert_eq!(log.take(), ["raw_on", "raw_off"]);
}

#[test]
fn failure_at_step_one_enables_and_restores_nothing() {
    let log = Log::new();
    assert!(Guard::enter_unhooked(Fake::failing(&log, "raw_on")).is_err());
    assert!(log.take().is_empty());
}

#[test]
fn failure_at_step_three_rolls_back_the_first_two_in_reverse() {
    let log = Log::new();
    assert!(Guard::enter_unhooked(Fake::failing(&log, "hide")).is_err());
    assert_eq!(log.take(), ["raw_on", "alt_on", "alt_off", "raw_off"]);
}

#[test]
/// A failed `mouse_on` may already have written the escape bytes (e.g. a flush error after the write), so the rollback
/// also turns capture off; disabling capture that never started is harmless (verifier advisory A1).
fn failure_enabling_the_mouse_rolls_back_everything_including_the_mouse() {
    let log = Log::new();
    assert!(Guard::enter_unhooked(Fake::failing(&log, "mouse_on")).is_err());
    assert_eq!(log.take(), ["raw_on", "alt_on", "hide", "mouse_off", "show", "alt_off", "raw_off"]);
}

#[test]
fn a_failing_mouse_off_does_not_skip_the_rest_of_the_restore() {
    let log = Log::new();
    let mut guard = Guard::enter_unhooked(Fake::new(&log)).unwrap();
    log.take();
    guard.inner.lock().unwrap().term.fail_on = Some("mouse_off");
    assert_eq!(guard.restore().err().unwrap().to_string(), "mouse_off");
    assert_eq!(log.take(), ["show", "alt_off", "raw_off"]);
}

#[test]
fn a_failing_restore_step_does_not_skip_the_remaining_ones() {
    let log = Log::new();
    let mut guard = Guard::enter_unhooked(Fake::new(&log)).unwrap();
    log.take();
    guard.inner.lock().unwrap().term.fail_on = Some("alt_off");
    let err = guard.restore().err().unwrap();
    assert_eq!(err.to_string(), "alt_off");
    assert_eq!(log.take(), ["mouse_off", "show", "raw_off"]);
}

#[test]
fn panic_restores_the_terminal_before_the_previous_hook_and_hook_is_put_back() {
    let _serial = HOOK_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _saved = HookSaver::new();
    let log = Log::new();
    let prev = log.clone();
    std::panic::set_hook(Box::new(move |_| prev.push("prev_hook")));

    let guard = Guard::enter(Fake::new(&log)).unwrap();
    assert!(catch_unwind(AssertUnwindSafe(|| panic!("boom"))).is_err());
    let expected: Vec<_> = ENTER.iter().chain(&LEAVE).chain(&["prev_hook"]).copied().collect();
    assert_eq!(log.take(), expected);

    // Already restored by the hook: dropping must not touch the terminal again.
    drop(guard);
    assert!(log.take().is_empty());

    // The previous hook is back and ours is gone: a new panic reaches only the previous hook.
    assert!(catch_unwind(AssertUnwindSafe(|| panic!("again"))).is_err());
    assert_eq!(log.take(), ["prev_hook"]);
}

#[test]
fn dropping_the_guard_while_unwinding_restores_once_and_does_not_abort() {
    let _serial = HOOK_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _saved = HookSaver::new();
    let log = Log::new();
    let prev = log.clone();
    std::panic::set_hook(Box::new(move |_| prev.push("prev_hook")));

    let result = catch_unwind(AssertUnwindSafe(|| {
        let _guard = Guard::enter(Fake::new(&log)).unwrap();
        panic!("boom");
    }));
    assert!(result.is_err());
    let expected: Vec<_> = ENTER.iter().chain(&LEAVE).chain(&["prev_hook"]).copied().collect();
    assert_eq!(log.take(), expected);
}

#[test]
fn a_panic_in_a_worker_thread_keeps_the_terminal_raw_and_mouse_capture_on() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let _serial = HOOK_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _saved = HookSaver::new();
    let log = Log::new();
    let reported = Arc::new(AtomicUsize::new(0));
    let prev = reported.clone();
    std::panic::set_hook(Box::new(move |_| { prev.fetch_add(1, Ordering::SeqCst); }));

    let guard = Guard::enter(Fake::new(&log)).unwrap();
    assert_eq!(log.take(), ENTER);
    let worker = std::thread::spawn(|| panic!("worker failed"));
    assert!(worker.join().is_err());
    assert_eq!(log.take(), Vec::<&str>::new(), "a worker panic reports itself but must not disarm the TUI");
    assert_eq!(reported.load(Ordering::SeqCst), 1, "the previous hook still sees the worker panic");
    drop(guard);
    assert_eq!(log.take(), LEAVE, "the TUI's own thread still restores everything when it ends");
}

#[test]
fn logged_panic_hook_records_owner_and_worker_panics_to_crash_log() {
    let _serial = HOOK_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _saved = HookSaver::new();
    let log = Log::new();
    std::panic::set_hook(Box::new(|_| {}));

    let dir = std::env::temp_dir().join(format!("aether-guard-crash-{}", uuid::Uuid::new_v4()));
    let crash = default_crash_log(&dir);
    let guard = Guard::enter_logged(Fake::new(&log), crash.clone()).unwrap();
    log.take();

    let worker = std::thread::Builder::new().name("test-cloud-worker".into()).spawn(|| panic!("worker boom")).unwrap();
    assert!(worker.join().is_err());
    assert!(log.take().is_empty(), "worker panic must not restore owner terminal");

    assert!(catch_unwind(AssertUnwindSafe(|| panic!("owner boom"))).is_err());
    assert_eq!(log.take(), LEAVE, "owner panic restores terminal");
    drop(guard);

    let recorded = std::fs::read_to_string(&crash).expect("crash log written");
    assert!(recorded.contains("worker-panic (thread=test-cloud-worker): worker boom"), "{recorded}");
    assert!(recorded.contains("panic (thread=" ) && recorded.contains("owner boom"), "{recorded}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn normal_exit_puts_the_previous_hook_back() {
    let _serial = HOOK_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _saved = HookSaver::new();
    let log = Log::new();
    let prev = log.clone();
    std::panic::set_hook(Box::new(move |_| prev.push("prev_hook")));

    drop(Guard::enter(Fake::new(&log)).unwrap());
    log.take();
    assert!(catch_unwind(AssertUnwindSafe(|| panic!("after"))).is_err());
    assert_eq!(log.take(), ["prev_hook"]);
}

#[test]
fn failed_enter_uninstalls_the_hook_it_installed() {
    let _serial = HOOK_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _saved = HookSaver::new();
    let log = Log::new();
    let prev = log.clone();
    std::panic::set_hook(Box::new(move |_| prev.push("prev_hook")));

    assert!(Guard::enter(Fake::failing(&log, "alt_on")).is_err());
    assert_eq!(log.take(), ["raw_on", "raw_off"]);
    assert!(catch_unwind(AssertUnwindSafe(|| panic!("after"))).is_err());
    assert_eq!(log.take(), ["prev_hook"]);
}

// The two Panicky tests below were designed by the independent verifier.
struct Panicky {
    log: Log,
    panic_on: &'static str,
}

impl Panicky {
    fn step(&mut self, op: &'static str) -> io::Result<()> {
        if self.panic_on == op {
            panic!("{op}");
        }
        self.log.push(op);
        Ok(())
    }
}

impl Term for Panicky {
    fn raw_on(&mut self) -> io::Result<()> { self.step("raw_on") }
    fn alt_on(&mut self) -> io::Result<()> { self.step("alt_on") }
    fn hide_cursor(&mut self) -> io::Result<()> { self.step("hide") }
    fn mouse_on(&mut self) -> io::Result<()> { self.step("mouse_on") }
    fn mouse_off(&mut self) -> io::Result<()> { self.step("mouse_off") }
    fn show_cursor(&mut self) -> io::Result<()> { self.step("show") }
    fn alt_off(&mut self) -> io::Result<()> { self.step("alt_off") }
    fn raw_off(&mut self) -> io::Result<()> { self.step("raw_off") }
}

#[test]
fn a_panic_inside_enter_still_leaves_raw_mode_off() {
    let _serial = HOOK_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _saved = HookSaver::new();
    let log = Log::new();
    let prev = log.clone();
    std::panic::set_hook(Box::new(move |_| prev.push("prev_hook")));
    let result = catch_unwind(AssertUnwindSafe(|| {
        let _ = Guard::enter(Panicky { log: log.clone(), panic_on: "alt_on" });
    }));
    assert!(result.is_err());
    assert_eq!(log.take(), ["raw_on", "prev_hook", "raw_off"]);
}

#[test]
fn a_panic_inside_restore_does_not_abort_the_process_and_reaches_the_previous_hook() {
    let _serial = HOOK_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _saved = HookSaver::new();
    let log = Log::new();
    let prev = log.clone();
    std::panic::set_hook(Box::new(move |_| prev.push("prev_hook")));
    let guard = Guard::enter(Panicky { log: log.clone(), panic_on: "alt_off" }).unwrap();
    log.take();
    let result = catch_unwind(AssertUnwindSafe(|| drop(guard)));
    assert!(result.is_err());
    assert!(log.take().contains(&"prev_hook"));
}

#[test]
fn only_the_captured_console_mode_reports_the_mouse() {
    // ENABLE_EXTENDED_FLAGS | ENABLE_MOUSE_INPUT | ENABLE_WINDOW_INPUT: what crossterm's capture sets.
    assert!(captures(0x98));
    // Read from a live Aether whose wheel had become arrow keys: line input and echo back on, the mouse off.
    assert!(!captures(0x8f));
    assert!(!captures(0x9f), "line input back on");
    assert!(!captures(0xd8), "quick edit: the terminal selects by itself, over every column");
    assert!(!captures(0x298), "VT input: the keys come as escape sequences");
    assert!(!captures(0x1f7), "a shell's own mode");
}

/// The helper of the test below, run inside its pseudo console: another program of the console turns the mouse off, and
/// the next look at the events turns it on again.
#[cfg(windows)]
#[test]
#[ignore = "run by a_console_mode_changed_by_another_program_gives_the_mouse_back in a console of its own"]
fn console_mode_child() {
    let _guard = Guard::enter_unhooked(Console).unwrap();
    assert!(captures(console_mode().unwrap()));
    set_console_mode(0x8f);
    assert!(!captures(console_mode().unwrap()));
    KEPT.set(None);
    crate::tui::next_event(std::time::Duration::ZERO).unwrap();
    assert!(captures(console_mode().unwrap()), "{:x}", console_mode().unwrap());
}

#[cfg(windows)]
#[test]
fn a_console_mode_changed_by_another_program_gives_the_mouse_back() {
    use std::io::{Read, Write};
    let pair = portable_pty::native_pty_system().openpty(portable_pty::PtySize { rows: 30, cols: 100, pixel_width: 0, pixel_height: 0 }).unwrap();
    let mut command = portable_pty::CommandBuilder::new(std::env::current_exe().unwrap());
    command.args(["tui::guard::tests::console_mode_child", "--exact", "--ignored", "--nocapture"]);
    let mut child = pair.slave.spawn_command(command).unwrap();
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader().unwrap();
    let mut writer = pair.master.take_writer().unwrap();
    // The pseudo console asks where the cursor is before it runs anything.
    writer.write_all(b"\x1b[1;1R").unwrap();
    let output = std::thread::spawn(move || {
        let mut all = Vec::new();
        let _ = reader.read_to_end(&mut all);
        String::from_utf8_lossy(&all).into_owned()
    });
    let status = child.wait().unwrap();
    drop(writer);
    drop(pair.master);
    let output = output.join().unwrap();
    assert!(status.success() && output.contains("1 passed"), "{output}");
}
