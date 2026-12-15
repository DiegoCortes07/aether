//! Terminal guard: raw mode, alternate screen, hidden cursor and mouse capture are restored on every exit path
//! (normal return, error, unwinding, panic). Terminal operations sit behind [`Term`] so the
//! order, idempotence, rollback and panic path are testable without a real console.

use std::io::{self, Write};
use std::panic::{self, PanicHookInfo};
use std::sync::{Arc, Mutex, TryLockError};
use std::thread::{self, ThreadId};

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
    pub(crate) fn enter(term: T) -> io::Result<Self> {
        Self::enter_with(term, true)
    }

    /// Same as [`enter`](Self::enter) without touching the process-wide panic hook.
    #[cfg(test)]
    pub(crate) fn enter_unhooked(term: T) -> io::Result<Self> {
        Self::enter_with(term, false)
    }

    fn enter_with(term: T, hooked: bool) -> io::Result<Self> {
        let inner = Arc::new(Mutex::new(Inner { term, raw: false, alt: false, hidden: false, mouse: false }));
        let hook = hooked.then(|| install_hook(&inner));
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

fn install_hook<T: Term + Send + 'static>(inner: &Arc<Mutex<Inner<T>>>) -> HookState {
    let previous: Hook = Arc::from(panic::take_hook());
    let chained = Arc::clone(&previous);
    let inner = Arc::clone(inner);
    let owner: ThreadId = thread::current().id();
    panic::set_hook(Box::new(move |info| {
        // Only a panic on the thread that drives the TUI is taking the terminal down. A worker thread that panics
        // while the loop keeps running (a chat turn worker, a terminal worker, the observer) used to restore the
        // shared terminal: it left the alternate screen, disabled raw mode and turned mouse capture off under the
        // live UI, so typing kept working but every click and wheel notch stopped reaching the app.
        if thread::current().id() == owner {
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
    }));
    HookState { previous }
}
