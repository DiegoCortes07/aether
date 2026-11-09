//! Standalone AETHER terminal client (T7a/T7b/T8a): terminal guard, key state machine, panel layout and
//! the observer connection (`observer`: launch-or-join, mirror into local stores, never capture).
//! The HUD line shows the observer status word; the panels have no data rendering yet and say «sin lectura».

mod guard;
mod hud;
mod keys;
mod layout;
#[cfg(windows)]
mod observer;
#[cfg(windows)]
mod root;
#[cfg(test)]
mod tests;

use crossterm::event::{self, Event};
use ratatui::backend::{Backend, CrosstermBackend};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, Paragraph, Wrap};
use ratatui::{Frame, Terminal};
use std::io::{self, IsTerminal};
use std::time::Duration;

use guard::{Console, Guard};
use keys::{Action, Focus, State};
use hud::HudModel;
use layout::{layout, Screen};

const NOT_INTERACTIVE: &str = "aether-tui needs an interactive terminal";
const RESTORE_FAILED: &str = "aether-tui could not restore the terminal";
/// How long the loop waits for a key before it checks whether the HUD text changed (status moves without input).
const TICK: Duration = Duration::from_millis(250);

/// Exit codes: 0 quit by the user, 1 terminal/IO failure, unresolved data root or failed terminal restore, 2 not attached to an interactive terminal.
pub(crate) fn run() -> i32 {
    if !(io::stdin().is_terminal() && io::stdout().is_terminal()) {
        // Decided before any terminal state is touched (and before any observer is launched), so tests and CI never hang or get escape codes.
        eprintln!("{NOT_INTERACTIVE}");
        return 2;
    }
    // The observer is launched or joined BEFORE the alternate screen (see `observer`), so its notice and any failure land on the normal screen.
    #[cfg(windows)]
    let session = match root::data_root() {
        Ok(root) => observer::with_wait_notice(observer::WAIT_NOTICE_AFTER, || eprintln!("{}", observer::WAIT_NOTICE), || observer::start_real(&root)),
        Err(e) => {
            eprintln!("aether-tui: {e}");
            return 1;
        }
    };
    #[cfg(not(windows))]
    let session = Detached;
    let guard = match Guard::enter(Console) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("aether-tui: {e}");
            return 1; // the session drops here and joins its workers
        }
    };
    let body = |session: &mut Session| {
        let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
        run_loop(&mut terminal, next_event, || Stop::hud(&*session), || {})
    };
    // The terminal is restored before anything is printed, so messages land on the normal screen.
    match shutdown(session, guard, body) {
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

/// What `shutdown` needs from the observer session.
trait Stop {
    /// Ends the session's workers (bounded); true when they ended cleanly.
    fn stop(&mut self) -> bool;
    /// Status word for the HUD tick; `None` reads «sin lectura».
    fn hud(&self) -> Option<HudModel>;
}

#[cfg(windows)]
impl Stop for observer::Session {
    fn stop(&mut self) -> bool { observer::Session::stop(self) }
    // Only the observer view is read here, never the stores: this runs every 250 ms.
    fn hud(&self) -> Option<HudModel> { Some(observer::Session::hud(self)) }
}

/// Session for builds without a Windows observer (nothing to stop, no status).
#[cfg(not(windows))]
struct Detached;
#[cfg(not(windows))]
impl Stop for Detached {
    fn stop(&mut self) -> bool { true }
    fn hud(&self) -> Option<HudModel> { None }
}

#[cfg(windows)]
type Session = observer::Session;
#[cfg(not(windows))]
type Session = Detached;

/// Runs `body` with the session, stops the session (joins its workers) and only THEN restores the
/// terminal through `finish`, so no worker thread can write after the terminal is back. The session is
/// taken by value: it cannot outlive this call (no leak through the public path), and if `body`
/// panics the session's `Drop` still stops it during the unwind.
fn shutdown<S: Stop, T: guard::Term + Send + 'static>(
    session: S,
    guard: Guard<T>,
    body: impl FnOnce(&mut S) -> io::Result<()>,
) -> Exit {
    let mut session = session;
    finish(guard, || {
        let result = body(&mut session);
        session.stop();
        result
    })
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

/// Waits up to `TICK` for an event: `None` is an idle tick, not an event.
fn next_event() -> io::Result<Option<Event>> {
    if event::poll(TICK)? { event::read().map(Some) } else { Ok(None) }
}

/// Draws once, then routes every event through the key state machine until `Quit`; any action
/// other than `None` redraws (so ignored keys never do). Resize just redraws. An idle tick
/// (`next_event` returning `None`) redraws only when `hud` now reads differently from what is on
/// screen, so the status moves without input and a quiet terminal never repaints. `after_draw` lets
/// tests count redraws.
fn run_loop<B>(
    terminal: &mut Terminal<B>,
    mut next_event: impl FnMut() -> io::Result<Option<Event>>,
    mut hud: impl FnMut() -> Option<HudModel>,
    mut after_draw: impl FnMut(),
) -> io::Result<()>
where
    B: Backend,
    B::Error: std::error::Error + Send + Sync + 'static,
{
    let mut state = State::default();
    let draw = |terminal: &mut Terminal<B>, state: &State, hud: Option<&HudModel>| {
        terminal.draw(|frame| render(frame, state, hud)).map(drop).map_err(io::Error::other)
    };
    let mut shown = hud();
    draw(terminal, &state, shown.as_ref())?;
    after_draw();
    loop {
        let action = match next_event()? {
            None => {
                let now = hud();
                if now != shown {
                    shown = now;
                    draw(terminal, &state, shown.as_ref())?;
                    after_draw();
                }
                continue;
            }
            Some(Event::Key(key)) => state.handle(key),
            Some(Event::Paste(text)) => state.paste(&text),
            Some(Event::Resize(..)) => Action::Redraw,
            Some(_) => Action::None,
        };
        match action {
            Action::Quit => return Ok(()),
            Action::None => {}
            _ => {
                shown = hud();
                draw(terminal, &state, shown.as_ref())?;
                after_draw();
            }
        }
    }
}

const SIN_LECTURA: &str = "sin lectura";

/// `hud` is the observer word and usage strip; `None` (no observer connection) reads «sin lectura» on one row, never an invented state.
fn render(frame: &mut Frame, state: &State, hud: Option<&HudModel>) {
    match layout(frame.area()) {
        Screen::TooSmall(area) => {
            frame.render_widget(Paragraph::new("terminal demasiado pequeño").wrap(Wrap { trim: true }), area);
        }
        Screen::Panels(p) => {
            let lines = match hud {
                Some(model) => model.lines(p.hud.width),
                None => vec![format!("AETHER — {SIN_LECTURA}")],
            };
            let rows: Vec<Line> = lines
                .into_iter()
                .enumerate()
                .map(|(i, text)| if i == 0 { Line::styled(text, Style::new().add_modifier(Modifier::BOLD)) } else { Line::raw(text) })
                .collect();
            frame.render_widget(Paragraph::new(rows), p.hud);
            for (title, area) in [("Radar", p.radar), ("Hilo", p.thread), ("Detalle", p.detail)] {
                let block = Block::bordered().title(title);
                frame.render_widget(
                    Paragraph::new(SIN_LECTURA).style(Style::new().add_modifier(Modifier::DIM)).block(block),
                    area,
                );
            }
            render_input(frame, state, p.input);
        }
    }
}

/// Input line: `:` prefix in command mode, `> ` while typing; a dim hint otherwise. The terminal
/// cursor is shown only while the input has focus, and the line scrolls so it stays visible.
fn render_input(frame: &mut Frame, state: &State, area: Rect) {
    let dim = Style::new().add_modifier(Modifier::DIM);
    if state.modal.is_some() {
        frame.render_widget(Paragraph::new("proveedor: j/k mover · Enter elegir · Esc o q cerrar").style(dim), area);
        return;
    }
    if state.focus == Focus::Navigation && state.input.is_empty() {
        frame.render_widget(Paragraph::new("i escribir · : comando · m proveedor · q salir").style(dim), area);
        return;
    }
    let prefix = if state.focus == Focus::Input && state.command_mode { ":" } else { "> " };
    let width = |s: &str| u16::try_from(Line::from(s).width()).unwrap_or(u16::MAX);
    let before = width(prefix).saturating_add(width(&state.input[..state.cursor]));
    let scroll = (before + 1).saturating_sub(area.width);
    let style = if state.focus == Focus::Input { Style::new() } else { dim };
    frame.render_widget(Paragraph::new(format!("{prefix}{}", state.input)).style(style).scroll((0, scroll)), area);
    if state.focus == Focus::Input {
        frame.set_cursor_position((area.x + before - scroll, area.y));
    }
}
