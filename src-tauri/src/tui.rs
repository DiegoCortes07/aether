//! Standalone AETHER terminal client (T7a/T7b): terminal guard, key state machine, panel layout.
//! No observer connection and no data yet; without data every panel says «sin lectura».

mod guard;
mod keys;
mod layout;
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

use guard::{Console, Guard};
use keys::{Action, Focus, State};
use layout::{layout, Screen};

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

/// Draws once, then routes every event through the key state machine until `Quit`; any action
/// other than `None` redraws (so ignored keys never do). Resize just redraws. `after_draw` lets
/// tests count redraws.
fn run_loop<B>(
    terminal: &mut Terminal<B>,
    mut next_event: impl FnMut() -> io::Result<Event>,
    mut after_draw: impl FnMut(),
) -> io::Result<()>
where
    B: Backend,
    B::Error: std::error::Error + Send + Sync + 'static,
{
    let mut state = State::default();
    let draw = |terminal: &mut Terminal<B>, state: &State| {
        terminal.draw(|frame| render(frame, state)).map(drop).map_err(io::Error::other)
    };
    draw(terminal, &state)?;
    after_draw();
    loop {
        let action = match next_event()? {
            Event::Key(key) => state.handle(key),
            Event::Paste(text) => state.paste(&text),
            Event::Resize(..) => Action::Redraw,
            _ => Action::None,
        };
        match action {
            Action::Quit => return Ok(()),
            Action::None => {}
            _ => {
                draw(terminal, &state)?;
                after_draw();
            }
        }
    }
}

const SIN_LECTURA: &str = "sin lectura";

fn render(frame: &mut Frame, state: &State) {
    match layout(frame.area()) {
        Screen::TooSmall(area) => {
            frame.render_widget(Paragraph::new("terminal demasiado pequeño").wrap(Wrap { trim: true }), area);
        }
        Screen::Panels(p) => {
            frame.render_widget(
                Paragraph::new("AETHER — sin lectura").style(Style::new().add_modifier(Modifier::BOLD)),
                p.hud,
            );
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
