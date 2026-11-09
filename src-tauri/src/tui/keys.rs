//! Keyboard state machine (T7b; S10 routing, S14). Pure: no terminal, no I/O.
//!
//! Rules, in priority order:
//! 1. Only `Press` counts. `Release` is always ignored. `Repeat` is honored only where holding a
//!    key is natural: Up/Down in navigation and in the modal, and Char/Backspace/Delete/Left/Right
//!    while typing. A repeated `q`, `Enter`, `Esc`... never fires an action twice.
//! 2. Ctrl+C is `Quit` in every focus and mode.
//! 3. A modal swallows keys: j/k/Up/Down move, Enter chooses, Esc or `q` closes (it does not quit).
//! 4. Navigation focus owns the shortcuts (`q`, `j`/`k`, `m`, `i`, Space and Tab to fold a project group (S20), `/` and
//!    its alias `:` ...). Tab no longer focuses the input there: `i` does.
//! 5. Input focus never interprets a printable character as a shortcut (S14); every one is typed. The one routing
//!    rule on Enter (S10): a submitted line whose FIRST character is `/` is a command, never a chat message.
//!    `/` is the primary command prefix, `:` the secondary alias.
//!
//! 6. Chat scroll (T18a, S25), in navigation and input focus alike, never in a modal: PageUp/PageDown scroll a page,
//!    Ctrl+Up/Ctrl+Down a few lines, Ctrl+Home/Ctrl+End jump to the oldest/newest. In navigation focus plain Home/End
//!    jump too. None of these is a character, so typed text (S14) and radar `j`/`k`/Up/Down are untouched; in input
//!    focus plain Home/End keep moving the cursor.
//!
//! Alt/Ctrl combinations other than Ctrl+C do nothing and never insert text. The one exception is
//! Ctrl+Alt on a character: Windows reports AltGr (needed for `@` on Spanish layouts) that way, so
//! in input focus it types the character.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dir {
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Focus {
    #[default]
    Navigation,
    Input,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Modal {
    /// Provider picker (`m` or `/provider`); its content and choice handling are T10.
    Provider,
}

/// What the caller must do after a key. Payloads are consumed from T8 on.
/// How far a chat scroll key moves (the panel decides the rows).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scroll {
    PageUp,
    PageDown,
    LineUp,
    LineDown,
    /// The oldest message.
    Top,
    /// The newest message (pinned view).
    Bottom,
}

#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Quit,
    Move(Dir),
    Select,
    FocusInput,
    /// Space or Tab in navigation (S20): fold or unfold the selected project group.
    ToggleGroup,
    LeaveInput,
    /// Enter in plain input: the typed text (the input is cleared, focus stays in the input).
    Submit(String),
    /// Enter in command mode, or on a plain line starting with `/`: the command text without its prefix.
    Command(String),
    OpenProviderModal,
    ModalMove(Dir),
    ModalChoose,
    ModalClose,
    /// A chat scroll key (rule 6).
    ChatScroll(Scroll),
    /// Mouse (T18b, S25): a click on tree line `line` of the radar selects it; `fold` (a click on a project header's own
    /// text) also folds or unfolds its group, like Space.
    Pick { line: usize, fold: bool },
    /// Mouse wheel over the AETHER panel: rows to scroll (positive: towards older messages).
    ChatWheel(isize),
    /// Mouse: a click on provider row `i` of the open modal moves the cursor there (nothing is chosen).
    ModalPick(usize),
    /// State changed in a way that only needs a redraw (typing, cursor, resize).
    Redraw,
    None,
}

#[derive(Debug, Default)]
pub(crate) struct State {
    pub(crate) focus: Focus,
    pub(crate) input: String,
    /// Byte offset into `input`, always on a char boundary.
    pub(crate) cursor: usize,
    pub(crate) command_mode: bool,
    /// The key that opened command mode (`/` or `:`), shown in front of the input.
    pub(crate) command_prefix: char,
    pub(crate) modal: Option<Modal>,
    /// The plain-input draft parked while a `:` command is typed; restored when command mode ends.
    stash: String,
}

/// Modifiers that leave the key meaning "the plain key": Shift only changes the character.
fn plain(mods: KeyModifiers) -> bool {
    mods.difference(KeyModifiers::SHIFT).is_empty()
}

/// Whether a `Char` with these modifiers is typed text (AltGr is reported as Ctrl+Alt).
fn types_text(mods: KeyModifiers) -> bool {
    let ctrl = mods.contains(KeyModifiers::CONTROL);
    let alt = mods.contains(KeyModifiers::ALT);
    ctrl == alt
}

impl State {
    pub(crate) fn handle(&mut self, key: KeyEvent) -> Action {
        if key.kind == KeyEventKind::Release {
            return Action::None;
        }
        if key.kind == KeyEventKind::Press
            && key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char(c) if c.eq_ignore_ascii_case(&'c'))
        {
            return Action::Quit;
        }
        if key.kind == KeyEventKind::Repeat && !self.repeatable(key.code) {
            return Action::None;
        }
        if self.modal.is_some() {
            return self.modal_key(key);
        }
        if let Some(scroll) = self.scroll_key(key) {
            return Action::ChatScroll(scroll);
        }
        match self.focus {
            Focus::Navigation => self.navigation_key(key),
            Focus::Input => self.input_key(key),
        }
    }

    /// Bracketed paste: typed into the input with control characters (newlines included) removed;
    /// ignored outside input focus and while a modal is open.
    pub(crate) fn paste(&mut self, text: &str) -> Action {
        if self.modal.is_some() || self.focus != Focus::Input {
            return Action::None;
        }
        let mut any = false;
        for c in text.chars().filter(|c| !c.is_control()) {
            self.insert(c);
            any = true;
        }
        if any { Action::Redraw } else { Action::None }
    }

    /// Closes the modal; the owner of the modal calls this once its choice is handled (T10).
    #[allow(dead_code)]
    pub(crate) fn close_modal(&mut self) {
        self.modal = None;
    }

    /// The chat scroll keys of rule 6.
    fn scroll_key(&self, key: KeyEvent) -> Option<Scroll> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL) && !key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::PageUp if plain(key.modifiers) => Some(Scroll::PageUp),
            KeyCode::PageDown if plain(key.modifiers) => Some(Scroll::PageDown),
            KeyCode::Up if ctrl => Some(Scroll::LineUp),
            KeyCode::Down if ctrl => Some(Scroll::LineDown),
            KeyCode::Home if ctrl => Some(Scroll::Top),
            KeyCode::End if ctrl => Some(Scroll::Bottom),
            KeyCode::Home if plain(key.modifiers) && self.focus == Focus::Navigation => Some(Scroll::Top),
            KeyCode::End if plain(key.modifiers) && self.focus == Focus::Navigation => Some(Scroll::Bottom),
            _ => None,
        }
    }

    fn repeatable(&self, code: KeyCode) -> bool {
        if matches!(code, KeyCode::PageUp | KeyCode::PageDown | KeyCode::Up | KeyCode::Down) {
            return true;
        }
        if self.modal.is_some() || self.focus == Focus::Navigation {
            matches!(code, KeyCode::Up | KeyCode::Down)
        } else {
            matches!(code, KeyCode::Char(_) | KeyCode::Backspace | KeyCode::Delete | KeyCode::Left | KeyCode::Right)
        }
    }

    fn modal_key(&mut self, key: KeyEvent) -> Action {
        if !plain(key.modifiers) {
            return Action::None;
        }
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => Action::ModalMove(Dir::Down),
            KeyCode::Up | KeyCode::Char('k') => Action::ModalMove(Dir::Up),
            KeyCode::Enter => Action::ModalChoose,
            KeyCode::Esc | KeyCode::Char('q') => {
                self.modal = None;
                Action::ModalClose
            }
            _ => Action::None,
        }
    }

    fn navigation_key(&mut self, key: KeyEvent) -> Action {
        if !plain(key.modifiers) {
            return Action::None;
        }
        match key.code {
            KeyCode::Char('q') => Action::Quit,
            KeyCode::Char('j') | KeyCode::Down => Action::Move(Dir::Down),
            KeyCode::Char('k') | KeyCode::Up => Action::Move(Dir::Up),
            KeyCode::Enter => Action::Select,
            KeyCode::Char(' ') | KeyCode::Tab => Action::ToggleGroup,
            KeyCode::Char('i') => {
                self.focus = Focus::Input;
                Action::FocusInput
            }
            KeyCode::Char('m') => {
                self.modal = Some(Modal::Provider);
                Action::OpenProviderModal
            }
            KeyCode::Char(prefix @ ('/' | ':')) => {
                self.stash = std::mem::take(&mut self.input);
                self.cursor = 0;
                self.command_mode = true;
                self.command_prefix = prefix;
                self.focus = Focus::Input;
                Action::FocusInput
            }
            _ => Action::None,
        }
    }

    fn input_key(&mut self, key: KeyEvent) -> Action {
        if let KeyCode::Char(c) = key.code {
            if !types_text(key.modifiers) {
                return Action::None;
            }
            self.insert(c);
            return Action::Redraw;
        }
        if !plain(key.modifiers) {
            return Action::None;
        }
        match key.code {
            KeyCode::Esc => {
                // A plain draft is kept for the next time; a half-typed command is dropped.
                self.end_command_mode();
                self.focus = Focus::Navigation;
                Action::LeaveInput
            }
            KeyCode::Enter => self.submit(),
            KeyCode::Backspace => match self.prev_boundary() {
                Some(at) => {
                    self.input.drain(at..self.cursor);
                    self.cursor = at;
                    Action::Redraw
                }
                None => Action::None,
            },
            KeyCode::Delete => match self.next_boundary() {
                Some(to) => {
                    self.input.drain(self.cursor..to);
                    Action::Redraw
                }
                None => Action::None,
            },
            KeyCode::Left => self.move_to(self.prev_boundary()),
            KeyCode::Right => self.move_to(self.next_boundary()),
            KeyCode::Home => self.move_to(Some(0)),
            KeyCode::End => self.move_to(Some(self.input.len())),
            _ => Action::None,
        }
    }

    /// Enter: blank text sends nothing. Otherwise the input is cleared and focus stays in the input;
    /// a command ends command mode (the next Enter is a plain submit) and brings the draft back.
    /// A plain line that starts with `/` is a command too (`/provider`), without the slash; a bare `/` sends nothing.
    fn submit(&mut self) -> Action {
        let text = std::mem::take(&mut self.input);
        self.cursor = 0;
        if self.command_mode {
            self.end_command_mode();
            // `/` then `/provider` is still `provider`.
            let command = text.strip_prefix('/').unwrap_or(&text);
            return if command.trim().is_empty() { Action::None } else { Action::Command(command.to_owned()) };
        }
        match text.strip_prefix('/') {
            Some(command) if command.trim().is_empty() => Action::None,
            Some(command) => Action::Command(command.to_owned()),
            None if text.trim().is_empty() => Action::None,
            None => Action::Submit(text),
        }
    }

    fn end_command_mode(&mut self) {
        if self.command_mode {
            self.command_mode = false;
            self.input = std::mem::take(&mut self.stash);
            self.cursor = self.input.len();
        }
    }

    fn insert(&mut self, c: char) {
        self.input.insert(self.cursor, c);
        self.cursor += c.len_utf8();
    }

    fn prev_boundary(&self) -> Option<usize> {
        self.input[..self.cursor].char_indices().next_back().map(|(i, _)| i)
    }

    fn next_boundary(&self) -> Option<usize> {
        self.input[self.cursor..].chars().next().map(|c| self.cursor + c.len_utf8())
    }

    fn move_to(&mut self, to: Option<usize>) -> Action {
        match to {
            Some(at) if at != self.cursor => {
                self.cursor = at;
                Action::Redraw
            }
            _ => Action::None,
        }
    }
}
