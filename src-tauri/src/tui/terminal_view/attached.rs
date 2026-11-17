//! The attached terminal view (terminal-manager S9): a hosted terminal in a pane of the normal screen, where the radar
//! and the detail were, with AETHER's chat beside it. The loop owns one `Attached` while it is open and draws it every
//! frame; the pane's output wakes the loop (`take_dirty`) so it is drawn as it comes.
//!
//! Keys: with the terminal focused every key goes to the child with the passthrough's byte mapping (`input`), Ctrl+C
//! included. Ctrl+] detaches. Ctrl+B is a tmux-style prefix (`command`): `c`/Tab give the chat the keys, `n`/`p` move the
//! pane to the next or previous hosted terminal (tabs), `%` splits with a second one, `o`/arrows move the focus between
//! panes, `x` closes the focused one, `z` zooms, `d` detaches, `?` explains, Ctrl+B Ctrl+B is a literal Ctrl+B; anything
//! else is dropped with a hint. Detaching never stops a terminal: it stays hosted and the radar keeps showing it. A
//! terminal that ends stays on screen, with its exit in the status bar, until the user detaches.

use super::pane::{self, Pane};
use super::DETACHED;
use crate::terminal::client::ClientConfig;
use crate::terminal::protocol::SessionInfo;
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Margin, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use std::thread::JoinHandle;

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
}

/// The view of the attached terminals.
pub(crate) struct Attached {
    panes: Vec<Pane>,
    focused: usize,
    pub(crate) focus: Focus,
    /// The pane takes the whole body; the chat is hidden.
    pub(crate) zoom: bool,
    /// One line for the status bar, until the next key.
    hint: Option<String>,
    /// Ctrl+B was pressed: the next key is a command of the view, not the child's.
    prefix: bool,
    /// The host new panes attach to (`Ctrl+B n`, `p`, `%`).
    config: ClientConfig,
    /// Workers of detached panes still finishing their detach; waited for only when Aether quits (`close`).
    leaving: Vec<JoinHandle<()>>,
}

/// What `Ctrl+B ?` shows in the status bar: every key the prefix takes.
pub(crate) const PREFIX_HELP: &str = "Ctrl+B y: c/Tab chat · n/p pestaña · % dividir · o/flechas cambiar panel · x cerrar panel · z zoom · d separar · Ctrl+B envía Ctrl+B";
/// The status bar while the prefix waits for its key.
const PREFIX_ARMED: &str = "Ctrl+B… (? muestra las teclas)";
const PREFIX_UNKNOWN: &str = "Ctrl+B: tecla sin función (Ctrl+B ? muestra las teclas)";
const NO_OTHER: &str = "No hay otra terminal alojada.";
const NO_SPLIT: &str = "Sin vista dividida: Ctrl+B % divide.";
const TWO_PANES: &str = "Ya hay dos paneles: Ctrl+B x cierra el enfocado.";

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

/// The frames of `count` panes side by side in the pane `area` (between its tab strip and its status bar).
fn frames(area: Rect, count: usize) -> Vec<Rect> {
    let body = Rect::new(area.x, area.y.saturating_add(1), area.width, area.height.saturating_sub(CHROME_ROWS));
    if count < 2 {
        return vec![body];
    }
    let left = body.width / 2;
    vec![Rect::new(body.x, body.y, left, body.height), Rect::new(body.x + left, body.y, body.width - left, body.height)]
}

/// The cells of the child's screen inside a pane's frame (its border taken off).
fn inside(frame: Rect) -> Rect {
    frame.inner(Margin::new(1, 1))
}

/// The size a pane of `area` gives its terminal (columns, rows).
pub(crate) fn screen_size(area: Rect, count: usize) -> (u16, u16) {
    let inner = inside(frames(area, count)[0]);
    (inner.width, inner.height)
}

/// `t-` and the first characters of a host id, as the status bar names a terminal.
fn short(id: &str) -> String {
    format!("t-{}", id.chars().take(8).collect::<String>())
}

impl Attached {
    /// Attaches `session` into a pane of `area` (the pane area of the attached layout).
    pub(crate) fn open(session: &SessionInfo, area: Rect, config: ClientConfig) -> Self {
        let pane = Pane::open(session, screen_size(area, 1), config.clone());
        Self { panes: vec![pane], focused: 0, focus: Focus::Terminal, zoom: false, hint: None, prefix: false, config, leaving: Vec::new() }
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

    /// The focused pane takes the keys again.
    pub(crate) fn focus_terminal(&mut self) {
        self.focus = Focus::Terminal;
    }

    /// Output, an exit or a problem arrived in any pane since the last call: the frame must be drawn again.
    pub(crate) fn take_dirty(&self) -> bool {
        self.panes.iter().fold(false, |dirty, pane| pane.take_dirty() || dirty)
    }

    /// Detaches every pane. The workers are handed back so Aether can wait for them when it quits.
    pub(crate) fn close(self) -> Vec<JoinHandle<()>> {
        let mut workers = self.leaving;
        workers.extend(self.panes.into_iter().filter_map(Pane::detach));
        workers
    }

    /// A key while the terminal has the focus. `hosted` is every terminal the host lists, in the radar's order: where
    /// `Ctrl+B n`, `p` and `%` find the next one.
    pub(crate) fn key(&mut self, key: KeyEvent, hosted: &[SessionInfo]) -> Outcome {
        // Windows reports releases too: only presses (and repeats) act, so a release never takes the prefix.
        if key.kind == KeyEventKind::Release {
            return Outcome::None;
        }
        let had_hint = self.hint.take().is_some();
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
        let snapped = std::mem::take(&mut self.panes[self.focused].scroll) > 0;
        let sent = if bytes.is_empty() { Outcome::None } else { self.deliver(bytes) };
        if sent == Outcome::None && (had_hint || snapped) { Outcome::Redraw } else { sent }
    }

    /// A paste while the terminal has the focus: its text goes to the child, bracketed when the child asked for it.
    pub(crate) fn paste(&mut self, text: &str) -> Outcome {
        self.hint = None;
        let bytes = self.current().term().paste(text);
        self.panes[self.focused].scroll = 0;
        match self.deliver(bytes) {
            Outcome::None => Outcome::Redraw,
            other => other,
        }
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

    /// Puts `note` in the status bar until the next key.
    fn say(&mut self, note: impl Into<String>) -> Outcome {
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
            (_, Some('d')) => Outcome::Detach(DETACHED.into()),
            (_, Some('?')) => self.say(PREFIX_HELP),
            _ => self.say(PREFIX_UNKNOWN),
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

    /// `Ctrl+B n` / `p`: the focused pane detaches its terminal and attaches the next (or previous) hosted one.
    fn cycle(&mut self, step: isize, hosted: &[SessionInfo]) -> Outcome {
        let Some(next) = self.neighbour(step, hosted) else { return self.say(NO_OTHER) };
        let pane = Pane::open(&next, self.current().size, self.config.clone());
        let old = std::mem::replace(&mut self.panes[self.focused], pane);
        self.leaving.extend(old.detach());
        Outcome::Redraw
    }

    /// `Ctrl+B %`: a second pane beside the first with the next hosted terminal, which takes the focus.
    fn split(&mut self, hosted: &[SessionInfo]) -> Outcome {
        if self.panes.len() == 2 {
            return self.say(TWO_PANES);
        }
        let Some(next) = self.neighbour(1, hosted) else { return self.say(NO_OTHER) };
        // Half the width now; the next frame gives both panes their exact size.
        let (cols, rows) = self.current().size;
        self.panes.push(Pane::open(&next, (cols / 2, rows), self.config.clone()));
        self.focused = 1;
        Outcome::Redraw
    }

    /// Draws the view into the pane `area`: the tab strip, the panes, the status bar. Each pane's terminal gets the size
    /// of its frame first, so the child redraws for what is shown. While the terminal has the focus the cursor is the
    /// child's.
    pub(crate) fn render(&mut self, frame: &mut Frame, area: Rect, hosted: &[SessionInfo]) {
        if area.height <= CHROME_ROWS + 2 || area.width < 4 {
            return;
        }
        frame.render_widget(Paragraph::new(self.tabs(hosted)).style(Style::new().bg(theme::SURFACE)), Rect::new(area.x, area.y, area.width, 1));
        let count = self.panes.len();
        for (i, outer) in frames(area, count).into_iter().enumerate() {
            let inner = inside(outer);
            let pane = &mut self.panes[i];
            pane.fit(inner.width, inner.height);
            let halo = if i == self.focused && self.focus == Focus::Terminal { theme::Halo::Cyan } else { theme::Halo::Idle };
            frame.render_widget(theme::panel(&pane.program, halo), outer);
            let (shown, cursor) = pane::paint(&mut pane.term(), pane.scroll, frame.buffer_mut(), inner);
            pane.scroll = shown;
            if let (Some(position), true) = (cursor, i == self.focused && self.focus == Focus::Terminal) {
                frame.set_cursor_position(position);
            }
        }
        let bar = Rect::new(area.x, area.y + area.height - 1, area.width, 1);
        frame.render_widget(Paragraph::new(self.status()).style(Style::new().fg(theme::TEXT).bg(theme::SURFACE)), bar);
    }

    /// The tab strip: every hosted terminal by its short name, the attached ones lit, the focused one brightest.
    fn tabs(&self, hosted: &[SessionInfo]) -> Line<'static> {
        let mut spans = Vec::new();
        let mut names: Vec<(&str, &str)> = hosted.iter().map(|s| (s.id.as_str(), s.program.as_str())).collect();
        // A terminal the host stopped listing is still on screen until it is detached.
        for pane in &self.panes {
            if !names.iter().any(|(id, _)| *id == pane.id) {
                names.push((&pane.id, &pane.program));
            }
        }
        for (n, (id, program)) in names.iter().enumerate() {
            let style = match self.panes.iter().position(|p| p.id == *id) {
                Some(i) if i == self.focused => Style::new().fg(theme::CANVAS).bg(theme::CYAN).add_modifier(Modifier::BOLD),
                Some(_) => Style::new().fg(theme::LAVENDER).add_modifier(Modifier::BOLD),
                None => Style::new().fg(theme::MUTED),
            };
            spans.push(Span::styled(format!(" {}:{program} ", n + 1), style));
            spans.push(Span::raw(" "));
        }
        Line::from(spans)
    }

    /// The status bar of the focused pane: program and title, `t-<id>`, vivo or finalizado (código), the history it shows,
    /// where the keys go, then the hint of the last key or the way out.
    pub(crate) fn status(&self) -> Line<'static> {
        let pane = self.current();
        let term = pane.term();
        let muted = Style::new().fg(theme::MUTED);
        let title = term.parser.callbacks().title.clone().unwrap_or_else(|| pane.title.clone());
        let name = if title.is_empty() || title == pane.program { pane.program.clone() } else { format!("{} · {title}", pane.program) };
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
        spans.push(theme::divider());
        spans.push(Span::styled(if self.focus == Focus::Terminal { "foco: terminal" } else { "foco: chat" }, Style::new().fg(theme::CYAN)));
        spans.push(theme::divider());
        if self.prefix {
            spans.push(Span::styled(PREFIX_ARMED, Style::new().fg(theme::CYAN).add_modifier(Modifier::BOLD)));
        } else {
            match self.hint.as_ref().or(term.problem.as_ref()) {
                Some(hint) => spans.push(Span::styled(hint.clone(), Style::new().fg(theme::AMBER))),
                None => spans.push(Span::styled("Ctrl+B prefijo · Ctrl+] volver", muted)),
            }
        }
        Line::from(spans)
    }
}

/// «finalizado (código N)», or without a code when the host does not know it.
fn ended(code: Option<i64>) -> String {
    match code {
        Some(code) => format!("finalizado (código {code})"),
        None => "finalizado".to_owned(),
    }
}
