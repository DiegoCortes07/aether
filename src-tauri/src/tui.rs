//! Standalone AETHER terminal client (T7a skeleton): terminal guard, one frame, quit keys.
//! No observer connection and no data yet; without data the screen says «sin lectura».

mod guard;
#[cfg(test)]
mod tests;

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::backend::{Backend, CrosstermBackend};
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Modifier, Style};
use ratatui::widgets::Paragraph;
use ratatui::{Frame, Terminal};
use std::io::{self, IsTerminal};

use guard::{Console, Guard};

const NOT_INTERACTIVE: &str = "aether-tui needs an interactive terminal";
const RESTORE_FAILED: &str = "aether-tui could not restore the terminal";

/// Exit codes: 0 quit by the user, 1 terminal/IO failure or failed terminal restore, 2 not attached to an interactive terminal.
pub(crate) fn run() -> i32 {
    if !(io::stdin().is_terminal() && io::stdout().is_terminal()) {
        // Decided before any terminal state is touched, so tests and CI never hang or get escape codes.
        eprintln!("{NOT_INTERACTIVE}");
        return 2;
    }
    let guard = match Guard::enter(Console) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("aether-tui: {e}");
            return 1;
        }
    };
    let body = || {
        let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
        run_loop(&mut terminal, event::read, || {})
    };
    // The terminal is restored before anything is printed, so messages land on the normal screen.
    match finish(guard, body) {
        Exit::Quit => 0,
        Exit::Failed(e) => {
            eprintln!("aether-tui: {e}");
            1
        }
        Exit::RestoreFailed => {
            eprintln!("{RESTORE_FAILED}");
            1
        }
    }
}

/// How a guarded session ended.
#[derive(Debug)]
pub(crate) enum Exit {
    Quit,
    Failed(io::Error),
    /// The body may have succeeded, but the terminal could not be put back.
    RestoreFailed,
}

/// Runs `body`, then restores the terminal explicitly so a failed restore is reported instead of
/// swallowed by `Drop` (which stays as the safety net for panics and early returns).
fn finish<T: guard::Term + Send + 'static>(mut guard: Guard<T>, body: impl FnOnce() -> io::Result<()>) -> Exit {
    let result = body();
    if guard.restore().is_err() {
        return Exit::RestoreFailed;
    }
    match result {
        Ok(()) => Exit::Quit,
        Err(e) => Exit::Failed(e),
    }
}

/// Whether this key press asks to leave. Releases/repeats never do (Windows reports both press and
/// release). Ctrl+C always quits; a bare `q` quits only when no input has focus, so shortcuts never
/// swallow typed text (S14). T7a has no input yet, so the caller passes `false`; T7b owns focus.
pub(crate) fn is_quit(key: &KeyEvent, input_focus: bool) -> bool {
    if key.kind != KeyEventKind::Press {
        return false;
    }
    match key.code {
        KeyCode::Char(c) if key.modifiers.contains(KeyModifiers::CONTROL) => c.eq_ignore_ascii_case(&'c'),
        KeyCode::Char('q') => !input_focus && !key.modifiers.intersects(KeyModifiers::ALT),
        _ => false,
    }
}

/// Draws once, then redraws on resize until a quit key. `after_draw` lets tests count redraws.
fn run_loop<B>(
    terminal: &mut Terminal<B>,
    mut next_event: impl FnMut() -> io::Result<Event>,
    mut after_draw: impl FnMut(),
) -> io::Result<()>
where
    B: Backend,
    B::Error: std::error::Error + Send + Sync + 'static,
{
    let draw = |terminal: &mut Terminal<B>| terminal.draw(render).map(drop).map_err(io::Error::other);
    draw(terminal)?;
    after_draw();
    loop {
        match next_event()? {
            Event::Key(key) if is_quit(&key, false) => return Ok(()),
            Event::Resize(..) => {
                draw(terminal)?;
                after_draw();
            }
            _ => {}
        }
    }
}

fn render(frame: &mut Frame) {
    let [title, status] = Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).areas(frame.area());
    frame.render_widget(Paragraph::new("AETHER").style(Style::new().add_modifier(Modifier::BOLD)), title);
    frame.render_widget(
        Paragraph::new("sin lectura  ·  q o Ctrl+C para salir").style(Style::new().add_modifier(Modifier::DIM)),
        status,
    );
}
