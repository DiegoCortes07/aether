//! Standalone AETHER terminal client (T7a/T7b/T8a): terminal guard, key state machine, panel layout and
//! the observer connection (`observer`: launch-or-join, mirror into local stores, never capture).
//! The HUD line shows the observer status word; the panels (T8c) show the radar, the thread and the detail of the
//! events the session mirrored, and say «sin lectura» while there is nothing to read.

mod assistant;
mod guard;
mod hud;
mod keys;
mod layout;
mod provider;
mod radar;
mod sprite;
mod theme;
mod thread;
mod tree;
#[cfg(windows)]
mod observer;
#[cfg(windows)]
mod root;
#[cfg(all(test, windows))]
mod e2e;
#[cfg(test)]
mod tests;

use crate::model::AgentEvent;
use crossterm::event::{self, Event};
use ratatui::backend::{Backend, CrosstermBackend};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use ratatui::{Frame, Terminal};
use std::collections::HashSet;
use std::io::{self, IsTerminal};
use std::time::Duration;

use guard::{Console, Guard};
use keys::{Action, Focus, Modal, State};
use provider::Picker;
use hud::HudModel;
use layout::{layout, Screen};
use radar::{Coverage, Selection};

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
        run_loop_with(&mut terminal, next_event, || Stop::hud(&*session), |last| Stop::mirror(&*session, last), || {})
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
    /// What the panels read; the events come only when `last` is not the current change key (no clone otherwise).
    fn mirror(&self, _last: Option<&FeedKey>) -> Option<Mirror> { None }
}

#[cfg(windows)]
impl Stop for observer::Session {
    fn stop(&mut self) -> bool { observer::Session::stop(self) }
    // Only the observer view is read here, never the stores: this runs every 250 ms.
    fn hud(&self) -> Option<HudModel> { Some(observer::Session::hud(self)) }
    fn mirror(&self, last: Option<&FeedKey>) -> Option<Mirror> { Some(observer::Session::mirror(self, last)) }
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

/// Change key of the mirrored events: events applied, store resets and retention losses of the mirror report.
type FeedKey = [u64; 3];

/// What the panels need from the session on one tick.
struct Mirror {
    key: FeedKey,
    coverage: Coverage,
    /// Minutes to add to UTC for the local clock.
    offset_min: i32,
    /// `Some` only when `key` differs from the one the caller already holds.
    events: Option<Vec<AgentEvent>>,
}

/// The text of the three panels, ready to draw.
#[derive(Debug, Default, PartialEq, Eq)]
struct Content {
    header: Option<String>,
    radar: Vec<String>,
    selected: Option<usize>,
    thread: Vec<String>,
    detail: Vec<String>,
    /// What the render layer styles (S19, S20): the radar tree lines (same order as `radar`), the thread lines with the
    /// same text as `thread`, and the identity of the selected session for the detail.
    tree: Vec<tree::TreeLine>,
    thread_styled: Vec<Line<'static>>,
    detail_who: Option<theme::Identity>,
    /// The mascot drawn above the detail text (T12b, S20): 4 half-block lines, empty for a header or no selection.
    detail_sprite: Vec<Line<'static>>,
}

impl Content {
    /// Whether `other` draws the same screen. `tree` also carries the raw ages, which move without the text
    /// moving («<1 min» stays «<1 min»), so they are compared through the text and the identity instead.
    fn same_screen(&self, other: &Content) -> bool {
        let identity = |c: &Content| c.tree.iter().map(|l| match l { tree::TreeLine::Session { row } => (row.source.clone(), row.depth), tree::TreeLine::Header { .. } => (None, 0) }).collect::<Vec<_>>();
        self.header == other.header
            && self.radar == other.radar
            && self.selected == other.selected
            && self.thread == other.thread
            && self.detail == other.detail
            && self.thread_styled == other.thread_styled
            && self.detail_who == other.detail_who
            && self.detail_sprite == other.detail_sprite
            && identity(self) == identity(other)
    }
}

/// Ages move without events, so the panels are rebuilt from the cached events at least this often (ms).
const AGE_BUCKET_MS: u64 = 10_000;

/// The panels' state: the cached events, the selection and the text built from them. Rebuilt only when the mirror's
/// change key or coverage moved, a key changed the selection, or the age bucket turned; never clones the store.
#[derive(Default)]
struct Board {
    events: Vec<AgentEvent>,
    key: Option<FeedKey>,
    coverage: Option<Coverage>,
    offset_min: i32,
    bucket: u64,
    selection: Selection,
    /// Header ids of the folded project groups (S20).
    collapsed: HashSet<String>,
    /// The id of every displayed tree line, in order.
    ids: Vec<String>,
    content: Option<Content>,
}

impl Board {
    fn key(&self) -> Option<&FeedKey> {
        self.key.as_ref()
    }

    fn content(&self) -> Option<&Content> {
        self.content.as_ref()
    }

    /// Takes what the mirror offered; true when what is on screen changed.
    fn sync(&mut self, mirror: Option<Mirror>, now: u64) -> bool {
        let mut dirty = now / AGE_BUCKET_MS != self.bucket && self.content.is_some();
        if let Some(m) = mirror {
            if let Some(events) = m.events {
                self.events = events;
                dirty = true;
            }
            dirty |= self.coverage != Some(m.coverage) || self.offset_min != m.offset_min || self.content.is_none();
            self.key = Some(m.key);
            self.coverage = Some(m.coverage);
            self.offset_min = m.offset_min;
        }
        dirty && self.rebuild(now)
    }

    /// A selection key: Move/Select/ToggleGroup act (the key machine emits them in navigation focus alone). Space or
    /// Tab (ToggleGroup) folds the group of the selected line, and so does Enter on a project header; Enter on a
    /// session pins the thread as before.
    fn act(&mut self, action: &Action, now: u64) -> bool {
        let fold = match action {
            Action::ToggleGroup => true,
            Action::Select => self.selection.selected_is_header(),
            _ => false,
        };
        if fold {
            return self.toggle_group() && self.rebuild(now);
        }
        self.selection.apply(action, &self.ids) && self.rebuild(now)
    }

    /// Folds or unfolds the group of the selected line and leaves the selection on its header (a session of a group
    /// that just folded is no longer displayed). False when nothing is selected.
    fn toggle_group(&mut self) -> bool {
        let Some(at) = self.selection.index() else { return false };
        let Some(header) = self.content.as_ref().and_then(|c| c.tree.get(..=at)?.iter().rev().find(|l| l.is_header())) else { return false };
        let id = header.id().to_owned();
        if !self.collapsed.remove(&id) {
            self.collapsed.insert(id.clone());
        }
        self.selection.select_id(&id, &self.ids);
        true
    }

    fn rebuild(&mut self, now: u64) -> bool {
        let Some(coverage) = self.coverage else { return false };
        let rows = crate::assistant::session_rows(&self.events);
        let radar = radar::radar_rows(&rows, now, coverage);
        let tree = tree::tree(&radar.rows, &self.collapsed);
        self.ids = tree.iter().map(|l| l.id().to_owned()).collect();
        self.selection.reconcile(&self.ids);
        let who = |id: Option<&str>| id.and_then(|id| rows.iter().find(|r| r.id == id)).map(|r| theme::identity_of(&r.agent, r.source.as_deref()));
        let turns = self.selection.focused().map(|id| thread::thread(&self.events, id, self.offset_min)).unwrap_or_default();
        let thread_styled = thread::styled_lines(&turns, who(self.selection.focused()).unwrap_or_else(|| theme::identity("")));
        let thread = thread::lines(&turns);
        // A project header selected shows the project summary; a session its own facts.
        let selected_line = self.selection.index().and_then(|i| tree.get(i));
        let detail = match selected_line {
            Some(line) if line.is_header() => line.summary().unwrap_or_default(),
            Some(line) => radar::detail(&rows, line.id(), now, coverage, self.offset_min).unwrap_or_default(),
            None => Vec::new(),
        };
        let mascot = |id: Option<&str>| id.and_then(|id| rows.iter().find(|r| r.id == id)).map(|r| sprite::mascot(&r.agent, r.source.as_deref()));
        let content = Content {
            header: radar.header(),
            radar: tree.iter().map(tree::TreeLine::line).collect(),
            selected: self.selection.index(),
            thread,
            detail,
            detail_who: if self.selection.selected_is_header() { None } else { who(self.selection.selected()) },
            detail_sprite: if self.selection.selected_is_header() { Vec::new() } else { mascot(self.selection.selected()).unwrap_or_default() },
            tree,
            thread_styled,
        };
        self.bucket = now / AGE_BUCKET_MS;
        let changed = !self.content.as_ref().is_some_and(|old| old.same_screen(&content));
        self.content = Some(content);
        changed
    }
}

/// Draws once, then routes every event through the key state machine until `Quit`; any action
/// other than `None` redraws (so ignored keys never do). Resize just redraws. An idle tick
/// (`next_event` returning `None`) redraws only when `hud` now reads differently from what is on
/// screen, so the status moves without input and a quiet terminal never repaints. `after_draw` lets
/// tests count redraws.
#[cfg(test)] // production goes through `run_loop_with`; the tests that only care about the HUD use this form
fn run_loop<B>(
    terminal: &mut Terminal<B>,
    next_event: impl FnMut() -> io::Result<Option<Event>>,
    hud: impl FnMut() -> Option<HudModel>,
    after_draw: impl FnMut(),
) -> io::Result<()>
where
    B: Backend,
    B::Error: std::error::Error + Send + Sync + 'static,
{
    run_loop_with(terminal, next_event, hud, |_| None, after_draw)
}

/// `run_loop` plus the panels' data: `mirror` is asked on every tick and after every action, with the change key the
/// board holds, and answers with the events only when that key moved (so a quiet mirror clones nothing). A tick
/// redraws when the HUD or the panels' text changed; a Move/Select key changes the selection only in navigation focus.
fn run_loop_with<B>(
    terminal: &mut Terminal<B>,
    mut next_event: impl FnMut() -> io::Result<Option<Event>>,
    mut hud: impl FnMut() -> Option<HudModel>,
    mut mirror: impl FnMut(Option<&FeedKey>) -> Option<Mirror>,
    mut after_draw: impl FnMut(),
) -> io::Result<()>
where
    B: Backend,
    B::Error: std::error::Error + Send + Sync + 'static,
{
    let mut state = State::default();
    let mut board = Board::default();
    let mut picker = Picker::default();
    let draw = |terminal: &mut Terminal<B>, state: &State, hud: Option<&HudModel>, board: &Board, picker: &Picker| {
        terminal.draw(|frame| render_board_with(frame, state, hud, board.content(), picker)).map(drop).map_err(io::Error::other)
    };
    let mut shown = hud();
    board.sync(mirror(board.key()), crate::collector::now_ms());
    draw(terminal, &state, shown.as_ref(), &board, &picker)?;
    after_draw();
    loop {
        let action = match next_event()? {
            None => {
                let now = hud();
                let panels = board.sync(mirror(board.key()), crate::collector::now_ms());
                if now != shown || panels {
                    shown = now;
                    draw(terminal, &state, shown.as_ref(), &board, &picker)?;
                    after_draw();
                }
                continue;
            }
            Some(Event::Key(key)) => {
                let action = state.handle(key);
                // The machine emits Move/Select in navigation focus only (S14); the focus check is a second guard.
                if state.focus == Focus::Navigation && state.modal.is_none() {
                    board.act(&action, crate::collector::now_ms());
                }
                action
            }
            Some(Event::Paste(text)) => state.paste(&text),
            Some(Event::Resize(..)) => Action::Redraw,
            Some(_) => Action::None,
        };
        // The provider modal is read-only: moving and Enter touch only the picker, never a setting (choosing is T10).
        match &action {
            Action::OpenProviderModal => picker.reset(),
            Action::ModalMove(dir) => picker.step(*dir),
            Action::ModalChoose => picker.choose(),
            // `/provider` (or `:provider`) without arguments opens the same modal; any other command waits for T10.
            Action::Command(text) if text.trim() == "provider" => {
                state.modal = Some(Modal::Provider);
                picker.reset();
            }
            _ => {}
        }
        match action {
            Action::Quit => return Ok(()),
            Action::None => {}
            _ => {
                shown = hud();
                board.sync(mirror(board.key()), crate::collector::now_ms());
                draw(terminal, &state, shown.as_ref(), &board, &picker)?;
                after_draw();
            }
        }
    }
}

const SIN_LECTURA: &str = "sin lectura";

#[cfg(test)]
fn render(frame: &mut Frame, state: &State, hud: Option<&HudModel>) {
    render_board(frame, state, hud, None);
}

#[cfg(test)] // the loop draws through `render_board_with`; the panel tests have no picker of their own
fn render_board(frame: &mut Frame, state: &State, hud: Option<&HudModel>, content: Option<&Content>) {
    render_board_with(frame, state, hud, content, &Picker::default());
}

/// `hud` is the observer word and usage strip; `None` (no observer connection) reads «sin lectura» on one row, never an invented state.
/// `content` is the radar, thread and detail text; a panel with nothing to show reads «sin lectura» too.
fn render_board_with(frame: &mut Frame, state: &State, hud: Option<&HudModel>, content: Option<&Content>, picker: &Picker) {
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
            let empty = Content::default();
            let content = content.unwrap_or(&empty);
            for (title, area) in [("Radar", p.radar), ("Hilo", p.thread), ("Detalle", p.detail)] {
                let block = theme::block(title);
                let inner = block.inner(area);
                let rows = panel_rows(title, content, usize::from(inner.width), usize::from(inner.height));
                let paragraph = if rows.is_empty() {
                    Paragraph::new(SIN_LECTURA).style(Style::new().add_modifier(Modifier::DIM))
                } else {
                    Paragraph::new(rows)
                };
                frame.render_widget(paragraph.block(block), area);
            }
            render_input(frame, state, p.input);
            if state.modal.is_some() {
                let top = p.hud.y + p.hud.height;
                provider::render(frame, Rect::new(p.hud.x, top, p.hud.width, p.input.y - top), picker);
            }
        }
    }
}

/// The visible rows of one panel for `height` rows: radar rows scroll to keep the selection in view (with the
/// incomplete-data header on top and a `> ` gutter on the selected row), the thread keeps its newest lines at the
/// bottom, the detail shows its mascot (when it fits, T12b) and then its first lines. Empty means «sin lectura». The text is the models' (`TreeLine::line`,
/// `thread::lines`, `radar::detail`); only the spans carry the style (S19).
fn panel_rows(title: &str, content: &Content, width: usize, height: usize) -> Vec<Line<'static>> {
    match title {
        "Radar" => {
            let mut rows = Vec::new();
            if let Some(header) = &content.header {
                rows.push(Line::styled(header.clone(), Style::new().add_modifier(Modifier::BOLD)));
            }
            let room = height.saturating_sub(rows.len());
            let span = radar::window(content.tree.len(), content.selected, room);
            for i in span {
                let selected = content.selected == Some(i);
                let mut line = content.tree[i].spans(selected);
                if selected {
                    // A line's background only covers its own cells: pad it so the selection spans the panel.
                    line.spans.push(Span::raw(" ".repeat(width.saturating_sub(line.width()))));
                }
                rows.push(line);
            }
            if content.radar.is_empty() && content.header.is_some() {
                rows.push(Line::styled(SIN_LECTURA, Style::new().add_modifier(Modifier::DIM)));
            }
            rows
        }
        "Hilo" => thread::tail(&content.thread_styled, height).to_vec(),
        _ => {
            // The mascot goes on top when it fits with at least one text row (S20); else the text comes first.
            let sprite = if width >= sprite::COLS && height > usize::from(sprite::ROWS) { content.detail_sprite.as_slice() } else { &[] };
            let text = content.detail.iter().take(height - sprite.len()).map(|text| detail_line(text, content.detail_who));
            sprite.iter().cloned().chain(text).collect()
        }
    }
}

/// A detail row `label: value`: the label in DarkGray, the agent's name in its brand colour (bold).
fn detail_line(text: &str, who: Option<theme::Identity>) -> Line<'static> {
    let Some((label, value)) = text.split_once(": ") else { return Line::raw(text.to_owned()) };
    let value = match who {
        Some(who) if label == "agente" => Span::styled(value.to_owned(), Style::new().fg(who.color).add_modifier(Modifier::BOLD)),
        _ => Span::raw(value.to_owned()),
    };
    Line::from(vec![Span::styled(format!("{label}: "), Style::new().fg(theme::TIME)), value])
}

/// Input line: the command prefix (`/`, or the `:` alias) in command mode, `> ` while typing; otherwise the shortcut
/// bar with its keys in Cyan. The terminal cursor is shown only while the input has focus, and the line scrolls so
/// it stays visible.
fn render_input(frame: &mut Frame, state: &State, area: Rect) {
    let dim = Style::new().add_modifier(Modifier::DIM);
    if state.modal.is_some() {
        frame.render_widget(Paragraph::new("proveedor: j/k mover · Enter: ver cómo cambiar · Esc o q cerrar").style(dim), area);
        return;
    }
    if state.focus == Focus::Navigation && state.input.is_empty() {
        let hint = Line::from(vec![
            theme::key("/"),
            Span::styled(" comando · ", dim),
            theme::key("i"),
            Span::styled(" escribir · ", dim),
            theme::key("m"),
            Span::styled(" proveedor · ", dim),
            theme::key("q"),
            Span::styled(" salir", dim),
        ]);
        frame.render_widget(Paragraph::new(hint), area);
        return;
    }
    let prefix = if state.focus == Focus::Input && state.command_mode { state.command_prefix.to_string() } else { "> ".to_owned() };
    let width = |s: &str| u16::try_from(Line::from(s).width()).unwrap_or(u16::MAX);
    let before = width(&prefix).saturating_add(width(&state.input[..state.cursor]));
    let scroll = (before + 1).saturating_sub(area.width);
    let style = if state.focus == Focus::Input { Style::new() } else { dim };
    let line = Line::from(vec![Span::styled(prefix, Style::new().fg(ratatui::style::Color::Cyan)), Span::raw(state.input.clone())]);
    frame.render_widget(Paragraph::new(line).style(style).scroll((0, scroll)), area);
    if state.focus == Focus::Input {
        frame.set_cursor_position((area.x + before - scroll, area.y));
    }
}
