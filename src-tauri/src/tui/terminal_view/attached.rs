//! The attached terminal view (terminal-manager S9): a hosted terminal in a pane of the normal screen, where the radar
//! and the detail were, with AETHER's chat beside it. The loop owns one `Attached` while it is open and draws it every
//! frame; the pane's output wakes the loop (`take_dirty`) so it is drawn as it comes.
//!
//! Keys: with the terminal focused every key goes to the child with the passthrough's byte mapping (`input`), Ctrl+C
//! included. Ctrl+] detaches (from the chat too: the loop asks `is_detach`). Ctrl+B is a tmux-style prefix (`command`):
//! `c`/Tab give the chat the keys, `n`/`p` move the pane to the next or previous hosted terminal (tabs), `%` splits with
//! a second one, `o`/arrows move the focus between panes, `x` closes the focused one, `[` opens the history mode
//! (`history_key`: move, search, `q`/Esc leave; Ctrl+C leaves it and is still the child's), `z` zooms, `d` detaches, `y`
//! copies the text the focused pane shows (its live screen, or the rows of its history in view; terminal-manager S5),
//! `?` explains, Ctrl+B Ctrl+B is a literal Ctrl+B; anything else is dropped with a hint.
//!
//! A pane smaller than `MIN_SCREEN` resizes nothing: the host terminal keeps its size and the pane says
//! «pantalla demasiado pequeña» (`TOO_SMALL`) until a frame has room for it.
//!
//! Mouse (`mouse`): a child that asked for the mouse gets it at its own cells; otherwise the wheel moves the pane's own
//! history (5000 rows, «historial −N» in the status bar; a key or scrolling back down returns to the live screen,
//! output does not), or scrolls a full-screen child, which has no history here (`scroll_input`). Ctrl+↑/↓ is the wheel's
//! key over the focused pane (`scroll_key`); plain arrows are the child's. A left drag selects the pane's cells for the clipboard and a right click pastes into the child.
//!
//! Detaching never stops a terminal: it stays hosted and the radar keeps showing it. A terminal that ends stays on
//! screen, with its exit in the status bar, until the user detaches.
//!
//! The tab strip numbers the terminals one can switch to, the list the loop hands `render` and `key`: tab N is where
//! Ctrl+N goes, and an ended terminal has a tab only while it is on screen, without a number (chat-decision-selector
//! S4–S5).

use super::pane::{self, Pane};
use super::DETACHED;
use crate::terminal::client::ClientConfig;
use crate::terminal::protocol::{SessionInfo, PROGRAM_GENTLE_SHELL};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Margin, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use ratatui::Frame;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::super::theme;

#[cfg(test)]
mod tests;

/// Where the keys go while a terminal is attached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Focus {
    /// The focused pane's child.
    Terminal,
    /// AETHER's input: every key of the input editor works.
    Chat,
}

/// What the loop does after a key or a paste of the view.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Nothing on screen changed (the child's answer comes as output).
    None,
    Redraw,
    /// The focus went to the chat's input.
    FocusChat,
    /// Every pane detached; the note goes to the chat.
    Detach(String),
    /// `Ctrl+B y` (terminal-manager S5): the text the focused pane shows, for the clipboard.
    Copy(String),
}

/// What the loop does after a mouse event of the view.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Pointer {
    /// Not over a pane's cells: the loop handles it as it does on the board (the chat, the input, a selection).
    Pass,
    /// The pane took it and nothing on screen changed (it went to the child, or changed nothing).
    Taken,
    Redraw,
    /// A left press on a pane whose child asked for no mouse: the anchor of a selection bounded to these cells.
    Select(Rect),
    /// A right click on such a pane: the clipboard goes to the child, as in the Windows console.
    Paste,
}

/// The view of the attached terminals.
pub(crate) struct Attached {
    panes: Vec<Pane>,
    /// Recently visited terminals, oldest first. Their workers keep the VT state current; only
    /// visible panes drive frames and receive input. An explicit detach closes all of them.
    recent: Vec<Pane>,
    focused: usize,
    pub(crate) focus: Focus,
    /// The pane takes the whole body; the chat is hidden.
    pub(crate) zoom: bool,
    /// One line for the status bar, until the next key.
    hint: Option<String>,
    hint_expires: Option<Instant>,
    /// Ctrl+B was pressed: the next key is a command of the view, not the child's.
    prefix: bool,
    /// `Ctrl+B [`: the keys move through the focused pane's history instead of reaching the child.
    history_mode: bool,
    /// `/` in the history mode: the text being typed to search for.
    search: Option<String>,
    /// The last text searched for, which `n` looks for again further back.
    query: Option<String>,
    /// The host new panes attach to (`Ctrl+B n`, `p`, `%`).
    config: ClientConfig,
    /// Workers of detached panes still finishing their detach; waited for only when Aether quits (`close`).
    leaving: Vec<JoinHandle<()>>,
    /// The pane area of the last frame (tabs, panes, status bar): where the mouse finds the panes.
    area: Rect,
    /// The names this computer gives the hosted terminals (`/alias`, terminal-manager S8), by host id: the loop sets them
    /// before every frame; a named terminal wears its name on its tab and in the status bar.
    pub(crate) aliases: std::collections::BTreeMap<String, String>,
}

/// What `Ctrl+B ?` shows in the status bar: every key the prefix takes.
pub(crate) const PREFIX_HELP: &str = "Tras Ctrl+B: c/Tab chat · n/p pestaña · % dividir · o/flechas cambiar panel · x cerrar panel · [ historial · y copiar lo que se ve · z zoom · d separar · Ctrl+B envía Ctrl+B";
/// What the history mode says of itself, and when a key has no use there.
const HISTORY_HELP: &str = "historial: PageUp/PageDown ↑/↓ Home/End · / buscar · n siguiente · Ctrl+B y copia · q o Esc sale";
/// How often the loop looks for a pane's output while its child's answer to input is due (`awaiting_echo`).
pub(crate) const ECHO_TICK: Duration = Duration::from_millis(4);
/// Rows the wheel moves the history per notch, as it moves the chat.
const WHEEL_ROWS: usize = 3;
/// The status bar while the prefix waits for its key.
const PREFIX_ARMED: &str = "Ctrl+B… (? muestra las teclas)";
const PREFIX_UNKNOWN: &str = "Ctrl+B: tecla sin función (Ctrl+B ? muestra las teclas)";
const NO_OTHER: &str = "No hay otra terminal alojada.";
const NO_SPLIT: &str = "Sin vista dividida: Ctrl+B % divide.";
const TWO_PANES: &str = "Ya hay dos paneles: Ctrl+B x cierra el enfocado.";
/// The way out the status bar offers while the terminal has the keys, and while the chat has them (Ctrl+B there gives
/// them back to the terminal; it is no prefix).
const WAY_OUT: &str = "Ctrl+B prefijo · Ctrl+] volver";
const WAY_OUT_OF_CHAT: &str = "Ctrl+B terminal · Ctrl+] volver";
/// The smallest screen (columns, rows) a pane gives its terminal. A smaller pane resizes nothing, since a host terminal
/// shrunk to a few cells garbles what the child draws; it says `TOO_SMALL` instead.
const MIN_SCREEN: (u16, u16) = (20, 4);
/// What a pane without room for `MIN_SCREEN` shows, and the attached screen when the layout itself has no room.
pub(crate) const TOO_SMALL: &str = "pantalla demasiado pequeña: agranda la ventana para ver la terminal";

/// Ctrl+B, the prefix (tmux's): as a letter of either case or as the control character itself, never with Alt.
pub(crate) fn is_prefix(key: KeyEvent) -> bool {
    key.kind != KeyEventKind::Release
        && key.modifiers.contains(KeyModifiers::CONTROL)
        && !key.modifiers.contains(KeyModifiers::ALT)
        && matches!(key.code, KeyCode::Char('b' | 'B' | '\u{2}'))
}

/// The character of a key after the prefix, whatever Shift or AltGr (reported as Ctrl+Alt) it took to type it: `%`, `?`
/// or `[` need them on many layouts. A key with Ctrl alone or Alt alone is no character.
fn typed(key: KeyEvent) -> Option<char> {
    let mods = key.modifiers.difference(KeyModifiers::SHIFT);
    let altgr = KeyModifiers::CONTROL | KeyModifiers::ALT;
    match key.code {
        KeyCode::Char(c) if mods.is_empty() || mods == altgr => Some(c),
        _ => None,
    }
}

/// The rows of the pane area: the tab strip on top, the status bar at the bottom, the panes between.
const CHROME_ROWS: u16 = 2;

/// The frames of `count` panes side by side in the pane `area` (between its tab strip and its status bar). `bare`
/// (bandeja-riel-orbita S11, `Attached::bare`): under the tab strip alone, with no border and a column between two.
fn frames(area: Rect, count: usize, bare: bool) -> Vec<Rect> {
    let chrome = if bare { 1 } else { CHROME_ROWS };
    let body = Rect::new(area.x, area.y.saturating_add(1), area.width, area.height.saturating_sub(chrome));
    if count < 2 {
        return vec![body];
    }
    if bare {
        let left = body.width.saturating_sub(1) / 2;
        return vec![Rect::new(body.x, body.y, left, body.height), Rect::new(body.x + left + 1, body.y, body.width.saturating_sub(left + 1), body.height)];
    }
    let left = body.width / 2;
    vec![Rect::new(body.x, body.y, left, body.height), Rect::new(body.x + left, body.y, body.width - left, body.height)]
}

/// The cells of the child's screen inside a pane's frame (its border taken off; a `bare` frame has none).
fn inside(frame: Rect, bare: bool) -> Rect {
    if bare { frame } else { frame.inner(Margin::new(1, 1)) }
}

/// The size the pane at `index` of `count` panes in `area` gives its terminal (columns, rows).
fn screen_at(area: Rect, count: usize, index: usize, bare: bool) -> (u16, u16) {
    let inner = inside(frames(area, count, bare)[index], bare);
    (inner.width, inner.height)
}

/// A screen of `size` is big enough to give the host terminal (`MIN_SCREEN`).
fn roomy((cols, rows): (u16, u16)) -> bool {
    cols >= MIN_SCREEN.0 && rows >= MIN_SCREEN.1
}

/// A pane attaching `session` with a screen of `size`; without room for it the host terminal keeps its size until a
/// frame with room fits it (`render`).
fn attach(session: &SessionInfo, size: (u16, u16), config: ClientConfig) -> Pane {
    if roomy(size) { Pane::open(session, size, config) } else { Pane::unfitted(session, config) }
}

/// `TOO_SMALL`, wrapped into whatever room there is.
fn too_small() -> Paragraph<'static> {
    Paragraph::new(TOO_SMALL).style(Style::new().fg(theme::AMBER)).wrap(Wrap { trim: true })
}

/// What a wheel notch (`event`, at the pane's own cells) sends a full-screen child that asked for no mouse; `None` for any
/// other event.
///
/// A page key: never an arrow, which walks an agent's sent messages. Gentle Shell does ask for the mouse, but before its
/// console reads VT input, and ConPTY then keeps the request to itself; its viewport takes wheel reports all the same, one
/// line each, where a page key skips most of a screen.
fn scroll_input(program: &str, modes: &super::NativeView, event: MouseEvent) -> Option<Vec<u8>> {
    let page = match event.kind {
        MouseEventKind::ScrollUp => KeyCode::PageUp,
        MouseEventKind::ScrollDown => KeyCode::PageDown,
        _ => return None,
    };
    if program == PROGRAM_GENTLE_SHELL {
        let reported = super::NativeView { mouse: 1000, sgr: true, ..Default::default() };
        return Some(reported.mouse_input(event).repeat(WHEEL_ROWS));
    }
    modes.input(Event::Key(KeyEvent::new(page, KeyModifiers::NONE)))
}

/// `t-` and the first characters of a host id, as the status bar names a terminal.
fn short(id: &str) -> String {
    format!("t-{}", id.chars().take(8).collect::<String>())
}

impl Attached {
    /// Attaches `session` into a pane of `area` (the pane area of the attached layout, empty when the screen has no room
    /// for that layout).
    pub(crate) fn open(session: &SessionInfo, area: Rect, config: ClientConfig) -> Self {
        // «Riel · Órbita» opens a terminal full screen (bandeja-riel-orbita S11).
        let rail = super::super::interface::rail();
        let pane = attach(session, screen_at(area, 1, 0, rail), config.clone());
        Self {
            panes: vec![pane], recent: Vec::new(), focused: 0, focus: Focus::Terminal, zoom: rail, hint: None, hint_expires: None, prefix: false,
            history_mode: false, search: None, query: None, config, leaving: Vec::new(), area, aliases: Default::default(),
        }
    }

    /// Whether the view is drawn bare (bandeja-riel-orbita S11): «Riel · Órbita» with the pane zoomed, the terminal
    /// takes the whole screen under one row of tabs, with no border and no status bar (what the status bar says that
    /// one needs is at the right of the tabs, `tail`).
    pub(crate) fn bare(&self) -> bool {
        self.zoom && super::super::interface::rail()
    }

    /// The terminal the keys go to.
    pub(crate) fn current(&self) -> &Pane {
        &self.panes[self.focused]
    }

    /// The chat's input takes the keys; the chat comes back on screen if the pane was zoomed.
    pub(crate) fn focus_chat(&mut self) {
        self.focus = Focus::Chat;
        self.zoom = false;
        self.prefix = false;
    }

    /// The focused pane takes the keys again; with «Riel · Órbita» it is full screen again (bandeja-riel-orbita S11).
    pub(crate) fn focus_terminal(&mut self) {
        self.focus = Focus::Terminal;
        if super::super::interface::rail() {
            self.zoom = true;
        }
    }

    /// A mouse event at screen cells. Over a pane's cells: a child that asked for the mouse gets it at its own cells
    /// (the passthrough's encoding); otherwise the wheel moves that pane's history, a left press anchors a selection of
    /// its cells and a right click pastes. A press also gives that pane the keys. Anywhere else it is the loop's.
    pub(crate) fn mouse(&mut self, event: MouseEvent) -> Pointer {
        let at = ratatui::layout::Position::new(event.column, event.row);
        let bare = self.bare();
        let found = frames(self.area, self.panes.len(), bare).into_iter().map(|frame| inside(frame, bare)).enumerate().find(|(_, inner)| inner.contains(at));
        let Some((index, inner)) = found else { return Pointer::Pass };
        let press = matches!(event.kind, MouseEventKind::Down(_));
        let moved = press && (index != self.focused || self.focus != Focus::Terminal);
        if press {
            self.focused = index;
            self.focus = Focus::Terminal;
            self.prefix = false;
        }
        let pane = &mut self.panes[index];
        let (modes, alternate) = {
            let term = pane.term();
            (term.modes(), term.parser.screen().alternate_screen())
        };
        if modes.mouse != 0 {
            let local = MouseEvent { column: event.column - inner.x, row: event.row - inner.y, ..event };
            let bytes = modes.mouse_input(local);
            if let Err(note) = if bytes.is_empty() { Ok(()) } else { pane.send(bytes) } {
                self.say(note);
                return Pointer::Redraw;
            }
            return if moved { Pointer::Redraw } else { Pointer::Taken };
        }
        // The alternate buffer has no parser scrollback: the application owns its viewport. A plain wheel notch is
        // input for it, through the same queue as the keyboard.
        if alternate && event.modifiers.is_empty() && !self.history_mode {
            let local = MouseEvent { column: event.column - inner.x, row: event.row - inner.y, ..event };
            if let Some(bytes) = scroll_input(&pane.program, &modes, local) {
                if let Err(note) = pane.send(bytes) {
                    self.say(note);
                    return Pointer::Redraw;
                }
                return Pointer::Taken;
            }
        }
        let history = pane.history();
        match event.kind {
            MouseEventKind::ScrollUp if pane.scroll < history => {
                pane.scroll = (pane.scroll + WHEEL_ROWS).min(history);
                Pointer::Redraw
            }
            MouseEventKind::ScrollDown if pane.scroll > 0 => {
                pane.scroll = pane.scroll.saturating_sub(WHEEL_ROWS);
                Pointer::Redraw
            }
            MouseEventKind::Down(MouseButton::Left) => Pointer::Select(inner),
            MouseEventKind::Down(MouseButton::Right) => Pointer::Paste,
            _ if moved => Pointer::Redraw,
            _ => Pointer::Taken,
        }
    }

    /// Page through a plain cloud observer locally. Interactive screens keep their own keys.
    /// Ctrl+↑/↓ still act like a wheel notch at the middle of any focused pane.
    fn scroll_key(&mut self, key: KeyEvent) -> Option<Outcome> {
        if self.prefix || self.history_mode {
            return None;
        }
        if key.modifiers.is_empty() && self.current().program == crate::terminal::protocol::PROGRAM_CLOUD
            && (key.code == KeyCode::PageUp || (self.current().scroll > 0 && matches!(key.code, KeyCode::PageDown | KeyCode::End)))
        {
            let plain = {
                let term = self.current().term();
                term.modes().mouse == 0 && !term.parser.screen().alternate_screen()
            };
            if plain { return Some(self.history_key(key)); }
        }
        if key.modifiers != KeyModifiers::CONTROL {
            return None;
        }
        let kind = match key.code {
            KeyCode::Up => MouseEventKind::ScrollUp,
            KeyCode::Down => MouseEventKind::ScrollDown,
            _ => return None,
        };
        let bare = self.bare();
        let inner = inside(frames(self.area, self.panes.len(), bare)[self.focused], bare);
        let middle = MouseEvent { kind, column: inner.x + inner.width / 2, row: inner.y + inner.height / 2, modifiers: KeyModifiers::NONE };
        Some(if self.mouse(middle) == Pointer::Redraw { Outcome::Redraw } else { Outcome::None })
    }

    /// Output, an exit or a problem arrived in any pane since the last call: the frame must be drawn again.
    pub(crate) fn take_dirty(&self) -> bool {
        self.panes.iter().fold(false, |dirty, pane| pane.take_dirty() || dirty)
    }

    /// Some pane's child was sent input it has not had `pane::ECHO_WINDOW` to answer yet: the loop then looks for its
    /// output every `ECHO_TICK` instead of every `PANE_TICK`, so a typed key's echo is drawn as soon as it arrives while a
    /// terminal at rest wakes the loop no more often than before.
    pub(crate) fn awaiting_echo(&self) -> bool {
        self.panes.iter().any(Pane::awaiting_echo)
    }

    /// Detaches every pane. The workers are handed back so Aether can wait for them when it quits.
    pub(crate) fn close(self) -> Vec<JoinHandle<()>> {
        let mut workers = self.leaving;
        workers.extend(self.panes.into_iter().chain(self.recent).filter_map(Pane::detach));
        workers
    }

    /// A key while the terminal has the focus. `hosted` is the terminals one can switch to, in the radar's order (the
    /// alive ones the radar lists, chat-decision-selector S4): where `Ctrl+B n`, `p` and `%` find the next one.
    pub(crate) fn key(&mut self, key: KeyEvent, hosted: &[SessionInfo]) -> Outcome {
        // Windows reports releases too: only presses (and repeats) act, so a release never takes the prefix.
        if key.kind == KeyEventKind::Release {
            return Outcome::None;
        }
        let had_hint = self.clear_hint();
        if let Some(scrolled) = self.scroll_key(key) {
            return if had_hint { Outcome::Redraw } else { scrolled };
        }
        // Ctrl+] is the passthrough's own way out: `input` has no bytes for it. It works after the prefix too.
        let Some(bytes) = self.current().term().modes().input(Event::Key(key)) else {
            return Outcome::Detach(DETACHED.into());
        };
        if std::mem::take(&mut self.prefix) {
            return self.command(key, bytes, hosted);
        }
        if is_prefix(key) {
            self.prefix = true;
            return Outcome::Redraw;
        }
        // Ctrl+C stays the child's in the history mode too (S7): the one press leaves the mode, search included, for the
        // live screen and is sent.
        let left = self.history_mode && bytes == [3];
        if self.history_mode && !left {
            return self.history_key(key);
        }
        if left {
            self.history_mode = false;
            self.search = None;
        }
        let snapped = std::mem::take(&mut self.panes[self.focused].scroll) > 0;
        let sent = if bytes.is_empty() { Outcome::None } else { self.deliver(bytes) };
        if sent == Outcome::None && (had_hint || snapped || left) { Outcome::Redraw } else { sent }
    }

    /// A paste while the terminal has the focus: its text goes to the child, bracketed when the child asked for it.
    pub(crate) fn paste(&mut self, text: &str) -> Outcome {
        self.clear_hint();
        let bytes = self.current().term().paste(text);
        // A paste is typing: it ends the history mode and goes back to the live screen.
        self.history_mode = false;
        self.search = None;
        self.panes[self.focused].scroll = 0;
        match self.deliver(bytes) {
            Outcome::None => Outcome::Redraw,
            other => other,
        }
    }

    /// The keys of a paste the terminal typed (keys rule 11) while the pane has the focus, in one write. A paste of more
    /// than one line is pasted (`paste`), as a terminal pastes it; one line goes as the bytes its keys send, so a program
    /// that reads keys as commands (an editor) still gets keys.
    pub(crate) fn typed(&mut self, text: &str) -> Outcome {
        if text.contains('\n') {
            return self.paste(text);
        }
        let had_hint = self.clear_hint();
        let snapped = std::mem::take(&mut self.panes[self.focused].scroll) > 0;
        let sent = self.deliver(text.as_bytes().to_vec());
        if sent == Outcome::None && (had_hint || snapped) { Outcome::Redraw } else { sent }
    }

    /// Whether the next key is the child's typing: no `Ctrl+B` command, history mode or search waits for it.
    pub(crate) fn takes_paste_keys(&self) -> bool {
        !self.prefix && !self.history_mode && self.search.is_none()
    }

    /// Queues `bytes` for the focused child, or says why not.
    fn deliver(&mut self, bytes: Vec<u8>) -> Outcome {
        let pane = &self.panes[self.focused];
        let exit = pane.term().exit;
        let refused = match exit {
            Some(code) => Some(format!("{}: no recibe teclas. Ctrl+] para volver.", ended(code))),
            None => pane.send(bytes).err().map(str::to_owned),
        };
        match refused {
            Some(note) => self.say(note),
            None => Outcome::None,
        }
    }

    /// Shows the result of `Ctrl+B y` until the next key or for three seconds, whichever comes first.
    pub(crate) fn tell(&mut self, note: impl Into<String>) {
        self.hint = Some(note.into());
        self.hint_expires = Some(Instant::now() + Duration::from_secs(3));
    }

    fn clear_hint(&mut self) -> bool {
        self.hint_expires = None;
        self.hint.take().is_some()
    }

    /// Returns true once when the status bar needs to redraw without the copy notice.
    pub(crate) fn expire_hint(&mut self) -> bool {
        self.hint_expires.is_some_and(|deadline| Instant::now() >= deadline) && self.clear_hint()
    }

    /// Puts `note` in the status bar until the next key.
    fn say(&mut self, note: impl Into<String>) -> Outcome {
        self.hint_expires = None;
        self.hint = Some(note.into());
        Outcome::Redraw
    }

    /// The key after the prefix (`bytes` is what it would have sent the child). Anything without a command is dropped
    /// with a hint, never sent.
    fn command(&mut self, key: KeyEvent, bytes: Vec<u8>, hosted: &[SessionInfo]) -> Outcome {
        if is_prefix(key) {
            return self.deliver(bytes);
        }
        match (key.code, typed(key)) {
            (KeyCode::Tab, _) | (_, Some('c')) => {
                self.focus_chat();
                Outcome::FocusChat
            }
            (_, Some('n')) => self.cycle(1, hosted),
            (_, Some('p')) => self.cycle(-1, hosted),
            (_, Some('%')) => self.split(hosted),
            (KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down, _) | (_, Some('o')) => {
                if self.panes.len() < 2 {
                    return self.say(NO_SPLIT);
                }
                self.focused = 1 - self.focused;
                Outcome::Redraw
            }
            (_, Some('x')) => {
                if self.panes.len() < 2 {
                    return Outcome::Detach(DETACHED.into());
                }
                let closed = self.panes.remove(self.focused);
                self.leaving.extend(closed.detach());
                self.focused = 0;
                Outcome::Redraw
            }
            (_, Some('z')) => {
                self.zoom = !self.zoom;
                Outcome::Redraw
            }
            (_, Some('[')) => {
                self.history_mode = true;
                Outcome::Redraw
            }
            (_, Some('d')) => Outcome::Detach(DETACHED.into()),
            // What the focused pane shows: the live screen, or the rows of its history in view (S5).
            (_, Some('y')) => {
                let pane = &self.panes[self.focused];
                let mut term = pane.term();
                // The rows the last frame showed: history that grew since then pushed them further back (`render`).
                let back = if pane.scroll > 0 { pane.scroll + term.history().saturating_sub(pane.seen) } else { 0 };
                Outcome::Copy(term.text(back))
            }
            (_, Some('?')) => self.say(PREFIX_HELP),
            _ => self.say(PREFIX_UNKNOWN),
        }
    }

    /// A key in the history mode (`Ctrl+B [`): it moves through the focused pane's history, searches it (`/`, then `n`
    /// for the next older match), and `q` or Esc go back to the live screen. Nothing reaches the child.
    fn history_key(&mut self, key: KeyEvent) -> Outcome {
        if let Some(search) = self.search.as_mut() {
            match key.code {
                KeyCode::Enter => {
                    let query = self.search.take().unwrap_or_default();
                    return self.find(query);
                }
                KeyCode::Esc => self.search = None,
                KeyCode::Backspace => { search.pop(); }
                _ => {
                    if let Some(c) = typed(key) {
                        search.push(c);
                    }
                }
            }
            return Outcome::Redraw;
        }
        let pane = &self.panes[self.focused];
        let (scroll, history, page) = (pane.scroll, pane.history(), usize::from(pane.size.1.max(1)));
        let next = match (key.code, typed(key)) {
            (KeyCode::PageUp, _) => (scroll + page).min(history),
            (KeyCode::PageDown, _) => scroll.saturating_sub(page),
            (KeyCode::Up, _) => (scroll + 1).min(history),
            (KeyCode::Down, _) => scroll.saturating_sub(1),
            (KeyCode::Home, _) => history,
            (KeyCode::End, _) => 0,
            (KeyCode::Esc, _) | (_, Some('q')) => {
                self.history_mode = false;
                0
            }
            (_, Some('/')) => {
                self.search = Some(String::new());
                return Outcome::Redraw;
            }
            (_, Some('n')) => match self.query.clone() {
                Some(query) => return self.find(query),
                None => return self.say(HISTORY_HELP),
            },
            _ => return self.say(HISTORY_HELP),
        };
        self.panes[self.focused].scroll = next;
        Outcome::Redraw
    }

    /// Shows the nearest row older than the top of the view that holds `query`, or says there is none.
    fn find(&mut self, query: String) -> Outcome {
        if query.is_empty() {
            return Outcome::Redraw;
        }
        let pane = &self.panes[self.focused];
        let found = pane.term().find(pane.scroll, &query);
        self.query = Some(query.clone());
        match found {
            Some(back) => {
                self.panes[self.focused].scroll = back;
                Outcome::Redraw
            }
            None => self.say(format!("sin más coincidencias para «{query}» (n busca otra vez, q sale)")),
        }
    }

    /// The hosted terminal `step` places after (or before) the focused one in `hosted`, skipping the one the other pane
    /// shows; `None` when there is no other.
    fn neighbour(&self, step: isize, hosted: &[SessionInfo]) -> Option<SessionInfo> {
        let current = &self.current().id;
        let other = (self.panes.len() == 2).then(|| &self.panes[1 - self.focused].id);
        let choices: Vec<&SessionInfo> = hosted.iter().filter(|s| Some(&s.id) != other).collect();
        let at = choices.iter().position(|s| &s.id == current);
        let len = choices.len() as isize;
        let next = match at {
            Some(at) => (at as isize + step).rem_euclid(len.max(1)),
            None => 0,
        };
        choices.get(next as usize).filter(|s| &s.id != current).map(|s| (*s).clone())
    }

    fn park(&mut self, pane: Pane) {
        // Each parser already bounds its history and dimensions. Keep at most four off-screen
        // workers (five terminals in rotation), and avoid retaining exceptionally wide screens.
        const MAX_RECENT: usize = 4;
        if pane.size.0 > 240 {
            self.leaving.extend(pane.detach());
            return;
        }
        self.recent.push(pane);
        if self.recent.len() > MAX_RECENT {
            self.leaving.extend(self.recent.remove(0).detach());
        }
    }

    fn visit(&mut self, target: &SessionInfo, size: (u16, u16)) -> Pane {
        if let Some(at) = self.recent.iter().position(|p| p.id == target.id) {
            let mut pane = self.recent.remove(at);
            if pane.matches_live(target) {
                pane.title.clone_from(&target.title);
                if roomy(size) { pane.fit(size.0, size.1); }
                return pane;
            }
            self.leaving.extend(pane.detach());
        }
        attach(target, size, self.config.clone())
    }

    /// A numbered jump returns to one pane, retaining focus and zoom but not the old pane's commands.
    pub(crate) fn jump(&mut self, target: &SessionInfo, area: Rect) {
        self.area = area;
        let size = screen_at(area, 1, 0, self.bare());
        let pane = match self.panes.iter().position(|p| p.matches_live(target)) {
            Some(at) => self.panes.remove(at),
            None => self.visit(target, size),
        };
        for old in std::mem::replace(&mut self.panes, vec![pane]) { self.park(old); }
        self.focused = 0;
        self.prefix = false;
        self.history_mode = false;
        self.search = None;
        self.query = None;
        self.clear_hint();
    }

    /// `Ctrl+B n` / `p`: replace only the focused pane, keeping the other split pane in place.
    fn cycle(&mut self, step: isize, hosted: &[SessionInfo]) -> Outcome {
        let Some(next) = self.neighbour(step, hosted) else { return self.say(NO_OTHER) };
        // The size of the focused pane's frame in the last frame: none on a screen without room for it.
        let pane = self.visit(&next, screen_at(self.area, self.panes.len(), self.focused, self.bare()));
        let old = std::mem::replace(&mut self.panes[self.focused], pane);
        self.park(old);
        Outcome::Redraw
    }

    /// `Ctrl+B %`: a second pane beside the first with the next hosted terminal, which takes the focus.
    fn split(&mut self, hosted: &[SessionInfo]) -> Outcome {
        if self.panes.len() == 2 {
            return self.say(TWO_PANES);
        }
        let Some(next) = self.neighbour(1, hosted) else { return self.say(NO_OTHER) };
        // The right half of the last frame; the next frame fits the left pane to its half.
        let pane = self.visit(&next, screen_at(self.area, 2, 1, self.bare()));
        self.panes.push(pane);
        self.focused = 1;
        Outcome::Redraw
    }

    /// Draws the view into the pane `area`: the tab strip, the panes, the status bar. Each pane's terminal gets the size
    /// of its frame first, so the child redraws for what is shown; a frame without room for `MIN_SCREEN` resizes nothing
    /// and says `TOO_SMALL`. While the terminal has the focus the cursor is the child's.
    pub(crate) fn render(&mut self, frame: &mut Frame, area: Rect, hosted: &[SessionInfo]) {
        // A session that left the switchable list must not retain a background subscription.
        for i in (0..self.recent.len()).rev() {
            if !hosted.iter().any(|s| self.recent[i].matches_live(s)) {
                self.leaving.extend(self.recent.remove(i).detach());
            }
        }
        self.area = area;
        let bare = self.bare();
        if area.height <= CHROME_ROWS + 2 || area.width < 4 {
            frame.render_widget(too_small(), area);
            return;
        }
        let strip = Rect::new(area.x, area.y, area.width, 1);
        let tabs = self.tabs(hosted);
        let tabs_width = u16::try_from(tabs.width()).unwrap_or(u16::MAX);
        frame.render_widget(Paragraph::new(tabs).style(Style::new().bg(theme::SURFACE)), strip);
        if bare {
            // At the right of the tabs, in the room they leave: what the status bar would say that one needs, then the
            // way back to AETHER's mark, which is the first to go; what still does not fit is cut at its end.
            let room = area.width.saturating_sub(tabs_width.saturating_add(1));
            let tail = self.tail();
            let mut marked = tail.clone();
            marked.extend([Span::raw("   "), Span::styled("✦ AETHER", Style::new().fg(theme::LAVENDER).add_modifier(Modifier::BOLD)), Span::raw(" ")]);
            let line = [Line::from(marked), Line::from(tail)].into_iter().find(|line| line.width() <= usize::from(room)).unwrap_or_else(|| Line::from(self.tail()));
            let width = u16::try_from(line.width()).unwrap_or(u16::MAX).min(room);
            if width > 0 {
                frame.render_widget(Paragraph::new(line).style(Style::new().fg(theme::TEXT).bg(theme::SURFACE)), Rect::new(area.x + area.width - width, area.y, width, 1));
            }
        }
        let count = self.panes.len();
        let outers = frames(area, count, bare);
        if bare && count == 2 {
            let x = outers[0].x + outers[0].width;
            let ink = hosted.iter().find(|s| s.id == self.panes[self.focused].id).and_then(tab_ink);
            for y in outers[0].y..outers[0].y + outers[0].height {
                if let Some(cell) = frame.buffer_mut().cell_mut((x, y)) {
                    cell.set_symbol("│").set_style(Style::new().fg(ink.unwrap_or(theme::FAINT)));
                }
            }
        }
        for (i, outer) in outers.into_iter().enumerate() {
            let inner = inside(outer, bare);
            let halo = if i == self.focused && self.focus == Focus::Terminal { theme::Halo::Cyan } else { theme::Halo::Idle };
            let pane = &mut self.panes[i];
            if !bare {
                let ink = hosted.iter().find(|s| s.id == pane.id).and_then(tab_ink);
                frame.render_widget(pane_block(pane, halo, self.aliases.get(&pane.id).map(String::as_str), ink), outer);
            }
            if !roomy((inner.width, inner.height)) {
                frame.render_widget(too_small(), inner);
                continue;
            }
            pane.fit(inner.width, inner.height);
            // Rows that went into the history since the last frame while the user reads back keep what they read in view.
            let history = pane.history();
            if pane.scroll > 0 {
                pane.scroll += history.saturating_sub(pane.seen);
            }
            pane.seen = history;
            let (shown, cursor) = pane::paint(&mut pane.term(), pane.scroll, frame.buffer_mut(), inner);
            pane.scroll = shown;
            match cursor {
                Some(position) if i == self.focused && self.focus == Focus::Terminal => frame.set_cursor_position(position),
                // A pane without the keys keeps its child's cursor in view, dimmed: where typing would go.
                Some(position) => {
                    if let Some(cell) = frame.buffer_mut().cell_mut(position) {
                        cell.set_bg(theme::FAINT);
                    }
                }
                None => {}
            }
            if !bare {
                scroll_thumb(frame.buffer_mut(), outer, inner, shown, history);
            }
        }
        if !bare {
            let bar = Rect::new(area.x, area.y + area.height - 1, area.width, 1);
            frame.render_widget(Paragraph::new(self.status()).style(Style::new().fg(theme::TEXT).bg(theme::SURFACE)), bar);
        }
    }

    /// What the status bar says that one needs while the view is bare (`bare`, bandeja-riel-orbita S11): the state
    /// when the terminal is not «vivo», the history it shows, the history mode, then the armed prefix, the search being
    /// typed, a hint or a problem, or the way out. The name and where the keys go are the tabs'.
    pub(crate) fn tail(&self) -> Vec<Span<'static>> {
        let pane = self.current();
        let term = pane.term();
        let muted = Style::new().fg(theme::MUTED);
        let mut spans: Vec<Span<'static>> = Vec::new();
        let mut part = |span: Span<'static>| {
            if !spans.is_empty() {
                spans.push(theme::divider());
            }
            spans.push(span);
        };
        match (term.exit, &term.problem) {
            (Some(code), _) => part(Span::styled(ended(code), Style::new().fg(theme::AMBER).add_modifier(Modifier::BOLD))),
            (None, Some(_)) => part(Span::styled("desconectada", Style::new().fg(theme::RUBY).add_modifier(Modifier::BOLD))),
            (None, None) => {}
        }
        if pane.scroll > 0 {
            part(Span::styled(format!("historial −{}", pane.scroll), Style::new().fg(theme::AMBER)));
        }
        if self.history_mode {
            part(Span::styled("modo historial", Style::new().fg(theme::AMBER).add_modifier(Modifier::BOLD)));
        }
        if self.prefix {
            part(Span::styled(PREFIX_ARMED, Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD)));
        } else if let Some(search) = &self.search {
            part(Span::styled(format!("buscar: {search}▏ (Enter busca, Esc cancela)"), Style::new().fg(theme::CYAN)));
        } else {
            match self.hint.as_deref().or(term.problem.as_deref()).or(term.notice()) {
                Some(hint) => part(Span::styled(hint.to_owned(), Style::new().fg(theme::AMBER))),
                None if self.history_mode => part(Span::styled(HISTORY_HELP, muted)),
                None if self.focus == Focus::Chat => part(Span::styled(WAY_OUT_OF_CHAT, muted)),
                None => part(Span::styled(WAY_OUT, muted)),
            }
        }
        spans
    }

    /// The tab strip: every terminal of `hosted` (the ones one can switch to) by its number and its short name (the name
    /// this computer gave it, else its program), the attached ones lit, the focused one brightest. The number is the
    /// digit of Ctrl+N that goes there (chat-decision-selector S5). A terminal on screen that is not in the list (it
    /// ended) keeps a tab until it is detached, without a number: no jump reaches it.
    fn tabs(&self, hosted: &[SessionInfo]) -> Line<'static> {
        let mut spans = Vec::new();
        let mut names: Vec<(Option<usize>, &str, &str)> = hosted.iter().enumerate().map(|(n, s)| (Some(n + 1), s.id.as_str(), s.program.as_str())).collect();
        for pane in &self.panes {
            if !names.iter().any(|(_, id, _)| *id == pane.id) {
                names.push((None, &pane.id, &pane.program));
            }
        }
        for (number, id, program) in &names {
            let attached = self.panes.iter().position(|p| p.id == *id);
            let ink = number.and_then(|n| tab_ink(&hosted[n - 1]));
            let style = match attached {
                Some(i) if i == self.focused => Style::new().fg(theme::CANVAS).bg(ink.unwrap_or(theme::CYAN)).add_modifier(Modifier::BOLD),
                Some(_) => Style::new().fg(ink.unwrap_or(theme::LAVENDER)).add_modifier(Modifier::BOLD),
                None => Style::new().fg(ink.unwrap_or(theme::MUTED)),
            };
            let name = self.aliases.get(*id).map_or(*program, String::as_str);
            let label = match (number, attached) {
                (Some(number), Some(i)) if i == self.focused => format!(" ▶ {number}:{name} "),
                (Some(number), Some(_)) => format!(" ◆ {number}:{name} "),
                (Some(number), None) => format!(" {number}:{name} "),
                (None, _) => format!(" {name} "),
            };
            spans.push(Span::styled(label, style));
            spans.push(Span::raw(" "));
        }
        Line::from(spans)
    }

    /// The status bar of the focused pane: the name this computer gave it (`/alias`), program and title, `t-<id>`, vivo
    /// or finalizado (código), the history it shows, where the keys go, then the hint of the last key or the way out.
    pub(crate) fn status(&self) -> Line<'static> {
        let pane = self.current();
        let term = pane.term();
        let muted = Style::new().fg(theme::MUTED);
        let title = term.parser.callbacks().title.clone().unwrap_or_else(|| pane.title.clone());
        let name = if title.is_empty() || title == pane.program { pane.program.clone() } else { format!("{} · {title}", pane.program) };
        let name = match self.aliases.get(&pane.id) {
            Some(alias) => format!("{alias} · {name}"),
            None => name,
        };
        let (state, accent) = match (term.exit, &term.problem) {
            (Some(code), _) => (ended(code), theme::AMBER),
            (None, Some(_)) => ("desconectada".to_owned(), theme::RUBY),
            (None, None) => ("vivo".to_owned(), theme::EMERALD),
        };
        let mut spans = vec![
            Span::styled(format!(" {name} "), Style::new().fg(theme::TEXT).add_modifier(Modifier::BOLD)),
            Span::styled(short(&pane.id), muted),
            theme::divider(),
            Span::styled(state, Style::new().fg(accent).add_modifier(Modifier::BOLD)),
        ];
        if pane.scroll > 0 {
            spans.push(theme::divider());
            spans.push(Span::styled(format!("historial −{}", pane.scroll), Style::new().fg(theme::AMBER)));
        }
        if self.history_mode {
            spans.push(theme::divider());
            spans.push(Span::styled("modo historial", Style::new().fg(theme::AMBER).add_modifier(Modifier::BOLD)));
        }
        spans.push(theme::divider());
        spans.push(Span::styled(if self.focus == Focus::Terminal { "foco: terminal" } else { "foco: chat" }, Style::new().fg(theme::CYAN)));
        spans.push(theme::divider());
        if self.prefix {
            spans.push(Span::styled(PREFIX_ARMED, Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD)));
        } else if let Some(search) = &self.search {
            spans.push(Span::styled(format!("buscar: {search}▏ (Enter busca, Esc cancela)"), Style::new().fg(theme::CYAN)));
        } else {
            match self.hint.as_deref().or(term.problem.as_deref()).or(term.notice()) {
                Some(hint) => spans.push(Span::styled(hint.to_owned(), Style::new().fg(theme::AMBER))),
                None if self.history_mode => spans.push(Span::styled(HISTORY_HELP, muted)),
                None if self.focus == Focus::Chat => spans.push(Span::styled(WAY_OUT_OF_CHAT, muted)),
                None => spans.push(Span::styled(WAY_OUT, muted)),
            }
        }
        Line::from(spans)
    }
}

/// Like the radar, follow the active run in a shell and the program in a direct terminal.
/// The raw pane only remaps exact theme tokens, so its chrome needs the final brand ink.
fn tab_ink(session: &SessionInfo) -> Option<ratatui::style::Color> {
    let (agent, _) = crate::tui::radar::host_agent(session);
    theme::brand_tone(agent)
}

/// A pane's frame: the panel of the theme in the halo's colour, titled with a dot in the terminal's state colour (vivo,
/// finalizado, desconectada, as the status bar says them) and the name this computer gives it, else its program.
fn pane_block(pane: &Pane, halo: theme::Halo, alias: Option<&str>, ink: Option<ratatui::style::Color>) -> ratatui::widgets::Block<'static> {
    let term = pane.term();
    let state = match (term.exit, &term.problem) {
        (Some(_), _) => theme::AMBER,
        (None, Some(_)) => theme::RUBY,
        (None, None) => theme::EMERALD,
    };
    let name = ink.unwrap_or_else(|| if halo == theme::Halo::Idle { theme::NEUTRAL } else { halo.color() });
    let border = ink.unwrap_or_else(|| halo.color());
    // `theme::panel`'s rounded frame, with a title of two colours.
    ratatui::widgets::Block::bordered()
        .border_type(ratatui::widgets::BorderType::Rounded)
        .border_style(Style::new().fg(border).add_modifier(if halo == theme::Halo::Idle { Modifier::empty() } else { Modifier::BOLD }))
        .title(Line::from(vec![
        Span::styled(" ● ", Style::new().fg(state)),
        Span::styled(format!("{} ", alias.unwrap_or(&pane.program)), Style::new().fg(name).add_modifier(Modifier::BOLD)),
    ]))
}

/// Where the rows in view are in a pane's history while it is read back (`shown` rows back of `history`): a thumb on
/// the frame's right edge, beside the child's cells, as the chat shows its own. The live screen draws none.
fn scroll_thumb(buf: &mut ratatui::buffer::Buffer, outer: Rect, inner: Rect, shown: usize, history: usize) {
    let height = usize::from(inner.height);
    if shown == 0 || history == 0 || height < 3 || outer.width < 2 {
        return;
    }
    let size = (height * height / (height + history)).clamp(1, height - 1);
    // Every row back moves the thumb up: all the history back puts it at the top of the track.
    let top = (history - shown.min(history)) * (height - size) / history;
    let x = outer.x + outer.width - 1;
    for row in top..top + size {
        if let Some(cell) = buf.cell_mut((x, inner.y + row as u16)) {
            cell.set_symbol("┃").set_fg(theme::AMBER);
        }
    }
}

/// «finalizado (código N)», or without a code when the host does not know it.
fn ended(code: Option<i64>) -> String {
    match code {
        Some(code) => format!("finalizado (código {code})"),
        None => "finalizado".to_owned(),
    }
}
