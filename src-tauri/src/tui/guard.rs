//! Terminal guard: raw mode, alternate screen, hidden cursor and mouse capture are restored on every exit path
//! (normal return, error, unwinding, panic). Terminal operations sit behind [`Term`] so the
//! order, idempotence, rollback and panic path are testable without a real console.

use std::io::{self, Write};
use std::panic::{self, PanicHookInfo};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, TryLockError};
use std::thread::{self, ThreadId};
#[cfg(windows)]
use std::time::{Duration, Instant};

/// Maximum crash log size before rotating (truncating) so fatal diagnostics stay bounded.
const CRASH_LOG_MAX: u64 = 256 * 1024;

/// Default path for fatal TUI diagnostics (`<data_dir>/logs/tui-crash.log`).
pub(crate) fn default_crash_log(data_root: &Path) -> PathBuf {
    data_root.join("logs").join("tui-crash.log")
}

/// Best-effort append of a timestamped fatal diagnostic entry to `path`. Never blocks or panics.
pub(crate) fn write_crash_log(path: &Path, kind: &str, message: &str) {
    let Some(parent) = path.parent() else { return };
    let _ = std::fs::create_dir_all(parent);
    let truncate = std::fs::metadata(path).is_ok_and(|m| m.len() >= CRASH_LOG_MAX);
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).write(true);
    if truncate { opts.truncate(true); } else { opts.append(true); }
    let Ok(mut file) = opts.open(path) else { return };
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let thread = thread::current();
    let name = thread.name().unwrap_or("unnamed");
    let _ = writeln!(file, "[{ms}] {kind} (thread={name}): {message}");
}

/// Keeps a standalone Windows console window open on fatal exit until the user presses Enter so errors can be read.
/// No-op in tests, non-Windows terminals, or non-interactive redirected streams.
pub(crate) fn wait_for_error_ack() {
    #[cfg(all(windows, not(test)))]
    {
        use std::io::IsTerminal;
        if io::stdin().is_terminal() && io::stderr().is_terminal() {
            eprintln!("\nPulsa Intro para cerrar…");
            let _ = io::stderr().flush();
            let mut line = String::new();
            let _ = io::stdin().read_line(&mut line);
        }
    }
}

#[cfg(test)]
mod tests;

/// The eight terminal operations the guard needs; nothing else is ever enabled.
pub(crate) trait Term {
    fn raw_on(&mut self) -> io::Result<()>;
    fn alt_on(&mut self) -> io::Result<()>;
    fn hide_cursor(&mut self) -> io::Result<()>;
    /// Mouse reports (clicks and wheel) for the TUI (S25); off again on every exit path.
    fn mouse_on(&mut self) -> io::Result<()>;
    fn mouse_off(&mut self) -> io::Result<()>;
    fn show_cursor(&mut self) -> io::Result<()>;
    fn alt_off(&mut self) -> io::Result<()>;
    fn raw_off(&mut self) -> io::Result<()>;
}

/// The real console through crossterm, writing to stdout.
pub(crate) struct Console;

impl Console {
    fn exec(command: impl crossterm::Command) -> io::Result<()> {
        let mut out = io::stdout();
        crossterm::queue!(out, command)?;
        out.flush()
    }
}

impl Term for Console {
    fn raw_on(&mut self) -> io::Result<()> { crossterm::terminal::enable_raw_mode() }
    fn alt_on(&mut self) -> io::Result<()> { Self::exec(crossterm::terminal::EnterAlternateScreen) }
    fn hide_cursor(&mut self) -> io::Result<()> { Self::exec(crossterm::cursor::Hide) }
    // The focus reports go with the mouse: `tui::away` reads a focus lost as the user leaving (bandeja-riel-orbita S15).
    fn mouse_on(&mut self) -> io::Result<()> {
        Self::exec(crossterm::event::EnableMouseCapture)?;
        Self::exec(crossterm::event::EnableFocusChange)
    }
    fn mouse_off(&mut self) -> io::Result<()> {
        let focus = Self::exec(crossterm::event::DisableFocusChange);
        Self::exec(crossterm::event::DisableMouseCapture).and(focus)
    }
    fn show_cursor(&mut self) -> io::Result<()> { Self::exec(crossterm::cursor::Show) }
    fn alt_off(&mut self) -> io::Result<()> { Self::exec(crossterm::terminal::LeaveAlternateScreen) }
    fn raw_off(&mut self) -> io::Result<()> { crossterm::terminal::disable_raw_mode() }
}

/// Whether a console input mode still reports the mouse and the keys as Aether reads them: the mouse on, and neither line
/// input, echo, Ctrl+C handling, quick edit nor VT input.
#[cfg(any(windows, test))]
fn captures(mode: u32) -> bool {
    const PROCESSED: u32 = 0x1;
    const LINE: u32 = 0x2;
    const ECHO: u32 = 0x4;
    const MOUSE: u32 = 0x10;
    const QUICK_EDIT: u32 = 0x40;
    const VT: u32 = 0x200;
    mode & (PROCESSED | LINE | ECHO | MOUSE | QUICK_EDIT | VT) == MOUSE
}

/// The input mode belongs to the console, not to Aether: any program that shares it can change it under the live TUI, and
/// Windows says nothing. Without the mouse the terminal turns the wheel into arrow keys (which walk the sent messages) and
/// selects by itself over every column, so the loop looks at the mode while it waits for input and takes the capture back.
#[cfg(windows)]
pub(crate) fn keep_capture() {
    if KEPT.get().is_some_and(|at| at.elapsed() < KEEP_EVERY) {
        return;
    }
    KEPT.set(Some(Instant::now()));
    // Best effort: a console that refuses is asked again at the next look.
    if console_mode().is_some_and(|mode| !captures(mode)) {
        let _ = Console::exec(crossterm::event::EnableMouseCapture);
    }
}

/// The other systems keep the mouse in the terminal, where no other program's console mode reaches it.
#[cfg(not(windows))]
pub(crate) fn keep_capture() {}

/// How often `keep_capture` looks: well under a wheel gesture, and never once per queued event.
#[cfg(windows)]
const KEEP_EVERY: Duration = Duration::from_millis(100);

#[cfg(windows)]
thread_local! {
    /// When this thread last looked.
    static KEPT: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetStdHandle(which: u32) -> *mut std::ffi::c_void;
    fn GetConsoleMode(console: *mut std::ffi::c_void, mode: *mut u32) -> i32;
    #[cfg(test)]
    fn SetConsoleMode(console: *mut std::ffi::c_void, mode: u32) -> i32;
}

#[cfg(windows)]
const STD_INPUT: u32 = -10i32 as u32;

/// The input mode of Aether's console; `None` when its input is no console.
#[cfg(windows)]
fn console_mode() -> Option<u32> {
    let mut mode = 0;
    // SAFETY: the call checks the handle itself, and `mode` outlives it.
    (unsafe { GetConsoleMode(GetStdHandle(STD_INPUT), &mut mode) } != 0).then_some(mode)
}

#[cfg(all(test, windows))]
fn set_console_mode(mode: u32) {
    // SAFETY: the call checks the handle itself.
    assert!(unsafe { SetConsoleMode(GetStdHandle(STD_INPUT), mode) } != 0);
}

/// What is currently enabled, so restore undoes exactly that and only once.
struct Inner<T> {
    term: T,
    raw: bool,
    alt: bool,
    hidden: bool,
    mouse: bool,
}

impl<T: Term> Inner<T> {
    fn enable(&mut self) -> io::Result<()> {
        self.term.raw_on()?;
        self.raw = true;
        self.term.alt_on()?;
        self.alt = true;
        self.term.hide_cursor()?;
        self.hidden = true;
        // Marked before the call: a failure after the escape bytes were written must still turn capture off.
        self.mouse = true;
        self.term.mouse_on()?;
        Ok(())
    }

    /// Reverse order. Every step is attempted even if an earlier one fails; the first error wins.
    fn restore(&mut self) -> io::Result<()> {
        let mut first = Ok(());
        let mut keep = |r: io::Result<()>| {
            if first.is_ok() {
                first = r;
            }
        };
        if std::mem::take(&mut self.mouse) {
            keep(self.term.mouse_off());
        }
        if std::mem::take(&mut self.hidden) {
            keep(self.term.show_cursor());
        }
        if std::mem::take(&mut self.alt) {
            keep(self.term.alt_off());
        }
        if std::mem::take(&mut self.raw) {
            keep(self.term.raw_off());
        }
        first
    }
}

type Hook = Arc<dyn Fn(&PanicHookInfo<'_>) + Send + Sync + 'static>;

/// Our panic hook: when the thread that drives the TUI panics, restore the terminal FIRST so the
/// message lands on the normal screen, then delegate to the hook that was installed before. A panic
/// in any other thread must not touch the shared terminal while the TUI keeps running.
struct HookState {
    previous: Hook,
}

pub(crate) struct Guard<T: Term + Send + 'static> {
    inner: Arc<Mutex<Inner<T>>>,
    hook: Option<HookState>,
}

impl<T: Term + Send + 'static> Guard<T> {
    /// Installs the panic hook, then enables raw mode → alternate screen → hidden cursor → mouse capture.
    /// A failing step rolls back what was already enabled and uninstalls the hook.
    #[allow(dead_code)]
    pub(crate) fn enter(term: T) -> io::Result<Self> {
        Self::enter_with(term, true, None)
    }

    /// Same as [`enter`](Self::enter), also recording panics to `crash_log`.
    pub(crate) fn enter_logged(term: T, crash_log: PathBuf) -> io::Result<Self> {
        Self::enter_with(term, true, Some(crash_log))
    }

    /// Same as [`enter`](Self::enter) without touching the process-wide panic hook.
    #[cfg(test)]
    pub(crate) fn enter_unhooked(term: T) -> io::Result<Self> {
        Self::enter_with(term, false, None)
    }

    fn enter_with(term: T, hooked: bool, crash_log: Option<PathBuf>) -> io::Result<Self> {
        let inner = Arc::new(Mutex::new(Inner { term, raw: false, alt: false, hidden: false, mouse: false }));
        let hook = hooked.then(|| install_hook(&inner, crash_log));
        let mut guard = Guard { inner, hook };
        let enabled = guard.lock().enable();
        if let Err(e) = enabled {
            let _ = guard.restore();
            // Dropping `guard` uninstalls the hook.
            return Err(e);
        }
        Ok(guard)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner<T>> {
        self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Undoes what is enabled, once; later calls (and the final drop) do nothing.
    pub(crate) fn restore(&mut self) -> io::Result<()> {
        self.lock().restore()
    }
}

impl<T: Term + Send + 'static> Drop for Guard<T> {
    fn drop(&mut self) {
        let _ = self.restore();
        if let Some(state) = self.hook.take() {
            // `set_hook` panics on a panicking thread. Then our hook has already restored the
            // terminal and stays installed, harmlessly: restore is idempotent and it delegates.
            if !std::thread::panicking() {
                let previous = state.previous;
                let _ = panic::take_hook();
                panic::set_hook(Box::new(move |info| previous(info)));
            }
        }
    }
}

fn panic_summary(info: &PanicHookInfo<'_>) -> String {
    let payload = info
        .payload()
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| info.payload().downcast_ref::<String>().map(String::as_str))
        .unwrap_or("panic");
    match info.location() {
        Some(loc) => format!("{payload} at {}:{}:{}", loc.file(), loc.line(), loc.column()),
        None => payload.to_owned(),
    }
}

fn install_hook<T: Term + Send + 'static>(inner: &Arc<Mutex<Inner<T>>>, crash_log: Option<PathBuf>) -> HookState {
    let previous: Hook = Arc::from(panic::take_hook());
    let chained = Arc::clone(&previous);
    let inner = Arc::clone(inner);
    let owner: ThreadId = thread::current().id();
    panic::set_hook(Box::new(move |info| {
        let is_owner = thread::current().id() == owner;
        if let Some(path) = &crash_log {
            write_crash_log(path, if is_owner { "panic" } else { "worker-panic" }, &panic_summary(info));
        }
        // Only a panic on the thread that drives the TUI is taking the terminal down. A worker thread that panics
        // while the loop keeps running (a chat turn worker, a terminal worker, the observer) used to restore the
        // shared terminal: it left the alternate screen, disabled raw mode and turned mouse capture off under the
        // live UI, so typing kept working but every click and wheel notch stopped reaching the app.
        if is_owner {
            // Never block inside a panic hook: skip if the lock is held (the panic came from within a
            // terminal operation itself).
            let mut state = match inner.try_lock() {
                Ok(g) => Some(g),
                Err(TryLockError::Poisoned(p)) => Some(p.into_inner()),
                Err(TryLockError::WouldBlock) => None,
            };
            if let Some(state) = state.as_mut() {
                let _ = state.restore();
            }
            drop(state);
        }
        chained(info);
        if is_owner {
            if let Some(path) = &crash_log {
                eprintln!("aether-tui: registro del fallo en {}", path.display());
            }
            wait_for_error_ack();
        }
    }));
    HookState { previous }
}
