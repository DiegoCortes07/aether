//! Keyboard state machine (T7b; S10 routing, S14). Pure: no terminal, no I/O.
//!
//! Rules, in priority order:
//! 1. Only `Press` counts. `Release` is always ignored. `Repeat` is honored only where holding a
//!    key is natural: Up/Down in navigation and in the modal, and Char/Backspace/Delete/Left/Right
//!    while typing. A repeated `q`, `Enter`, `Esc`... never fires an action twice.
//! 2. Ctrl+C is `Quit` in every focus and mode.
//! 3. A modal swallows keys: j/k/Up/Down move, Enter chooses, Esc or `q` closes (it does not quit); in the model step of the `/model` picker (T9) the loop turns that close into a step back to the providers.
//!    The legend of the sky is a modal too, with its own one-line form of this rule (rule 10).
//! 4. Navigation focus owns the shortcuts (`q`, `j`/`k`, `m`, `i`, Space and Tab to fold a project group (S20), `/` and
//!    its alias `:`, `!` and `?` (rule 10) ...). Tab no longer focuses the input there: `i` does.
//! 5. Input focus never interprets a printable character as a shortcut (S14); every one is typed. The one routing
//!    rule on Enter (S10): a submitted line whose FIRST character is `/` is a command, never a chat message.
//!    `/` is the primary command prefix, `:` the secondary alias.
//!
//! 6. Chat scroll (T18a, S25), in navigation and input focus alike, never in a modal: PageUp/PageDown scroll a page,
//!    Ctrl+Up/Ctrl+Down a few lines, Ctrl+Home/Ctrl+End jump to the oldest/newest. In navigation focus plain Home/End
//!    jump too. None of these is a character, so typed text (S14) and radar `j`/`k`/Up/Down are untouched; in input
//!    focus plain Home/End keep moving the cursor.
//!
//! 7. Secret entry (T10b): `/key deepseek` + Enter makes every character and paste go to a private `Secret` buffer (`State::secret`),
//!    never to `input`; Enter is `SecretSubmit`, Esc cancels and wipes. No `Action` ever carries the text.
//!
//! 8. Command preview (T21b, S28): while the line is a command (plain input starting with `/`, or command mode) and no modal or secret
//!    entry is open, `State::preview` lists the matching commands (`commands`). Up/Down choose (clamped), Tab completes the chosen
//!    one, Esc hides the popup for this line (a second Esc leaves as before); Enter (T1, S7) on a word that is not a command yet
//!    completes the chosen one exactly like Tab (`/pr` -> `/provider `, `/mo` -> `/model`) and runs nothing; on a complete word
//!    (`/provider`, `/model`, `/key deepseek`) or with the popup hidden it runs what was typed, so a no-argument command takes
//!    Tab or Enter, then Enter. Every character is still text (S14).
//!
//! 9. Detail windows (S4), in navigation focus only: `1`, `2`, `3`, `4` open Subagentes, Actividad, Archivos and Mensaje, and
//!    `0` the «Sesión» sheet (`Action::Window`). While a window is on screen (`State::window`) Esc goes back one level
//!    and does nothing else, and Up/Down, `j`/`k`, PageUp/PageDown and Enter act on the window instead of the radar and
//!    the chat. Input focus, the modal, the command preview and the secret entry keep every key they had: there a digit
//!    is text, or nothing.
//!
//! 10. Alerts and legend (tui-constelacion S8), in navigation focus with no detail window on screen: `!` asks the board for
//!    the next line of the radar that needs the user (`Action::NextAlert`) and `?` opens the legend of the sky
//!    (`Modal::Legend`, `Action::OpenLegend`). The legend is a modal with nothing to choose, so rule 3 is one line for it:
//!    any press closes it (`Action::CloseLegend`) and does nothing else, the keys that mean something elsewhere (`q`, Esc,
//!    Enter, `j`…) included; a held key never closes it (no repeat counts there), and Ctrl+C still quits (rule 2). In
//!    input focus, command mode and the secret entry both characters are text (rule 5), and under the picker modal or
//!    with a detail window on screen they do nothing.
//!
//! Plain Up/Down in ordinary message input browse accepted run-local messages and restore the parked draft/cursor.
//! Command preview arrows, Radar navigation and Ctrl+Up/Down scrolling retain priority. Ctrl+X explicitly cancels
//! AETHER work outside a modal or secret entry; Esc leaves chat focus without cancelling an active response.
//!
//! Alt/Ctrl combinations other than the actions above do nothing and never insert text. One exception is
//! Ctrl+Alt on a character: Windows reports AltGr (needed for `@` on Spanish layouts) that way, so
//! in input focus it types the character. Ctrl+V in the input or the secret entry is `PasteClipboard`
//! (tui-five-adjustments S5): the loop pastes the system clipboard there. Windows Terminal pastes on
//! Ctrl+V by itself (as keystrokes) and lets only the key's release through, which counts for nothing.

use super::commands::{self, Preview};
use super::secret::Secret;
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

/// A window of the detail panel (detail windows, S1, S2): the four numbered ones and the «Sesión» sheet behind the header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pane {
    /// The facts of the session: a click on the header, or `0`.
    Session,
    Subagents,
    Activity,
    Files,
    Message,
}

impl Pane {
    /// The four windows of the overview: `1`, `2`, `3`, `4`.
    pub(crate) const WINDOWS: [Pane; 4] = [Pane::Subagents, Pane::Activity, Pane::Files, Pane::Message];

    /// The window a digit key opens.
    fn of_key(digit: char) -> Option<Pane> {
        match digit {
            '0' => Some(Pane::Session),
            '1'..='4' => Some(Pane::WINDOWS[digit as usize - '1' as usize]),
            _ => None,
        }
    }
}

/// What a key or the mouse asks of the windows of the detail panel (detail windows, S2–S4). The board applies it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Win {
    Open(Pane),
    /// One level back: the sheet of a sub-agent, then its list, then the overview.
    Back,
    /// One row: the cursor of the Subagentes list, the scroll of every other window.
    Step(Dir),
    /// One page of the same.
    Page(Dir),
    /// Enter: the sheet of the sub-agent under the cursor.
    Enter,
    /// Mouse: a wheel notch over the panel (one row of the list, a few rows of text).
    Wheel(Dir),
    /// Mouse: a click on any row of sub-agent `i` of the list opens its sheet.
    Sub(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Modal {
    /// The `/model` picker (`m`, `/provider` or `/model`): its two steps, their content and the choice handling live in `tui::provider` and the loop (T9).
    Provider,
    /// The effort modal (a bare `/effort`, T6): the levels of the active model, drawn by the same `tui::provider` picker; the loop applies the row.
    Effort,
    /// The legend of the sky (`?`, rule 10): drawn by `tui::legend`. It has nothing to choose: any key closes it.
    Legend,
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
    /// Open the selected host-owned terminal; Ctrl+] returns without stopping it.
    OpenTerminal,
    Move(Dir),
    Select,
    FocusInput,
    /// Space or Tab in navigation (S20): fold or unfold the selected project group.
    ToggleGroup,
    LeaveInput,
    /// Ctrl+X: explicitly cancel AETHER's turn or pending confirmation.
    CancelTurn,
    /// Enter in plain input: the typed text (the input is cleared, focus stays in the input).
    Submit(String),
    /// Enter in command mode, or on a plain line starting with `/`: the command text without its prefix.
    Command(String),
    /// `/key deepseek` (T10b): the input bar now takes a secret. Carries nothing: the text is in `State::secret`.
    SecretStart,
    /// Enter in secret entry: the owner takes the buffer with `State::take_secret`. Carries nothing either.
    SecretSubmit,
    /// `/key` with anything but exactly `deepseek`: refused. The typed text is dropped, never carried.
    KeyRefused,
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
    /// Mouse (T21b, S28): a click on suggestion `i` of the command preview; it fills the input like Tab.
    PreviewPick(usize),
    /// A key or a click for the windows of the detail panel (rule 9).
    Window(Win),
    /// `!` in navigation (rule 10): select the next line of the radar that needs the user. The board finds it.
    NextAlert,
    /// `?` in navigation (rule 10): the legend of the sky is now open (`Modal::Legend`).
    OpenLegend,
    /// Any key, or a click, with the legend open: it closed, and nothing else happened.
    CloseLegend,
    /// Ctrl+V in the input or the secret entry (tui-five-adjustments S5): the loop reads the system clipboard and pastes it.
    PasteClipboard,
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
    /// The secret entry of `/key deepseek` (T10b): while it is `Some`, typed characters and pastes go here and
    /// nowhere else. Its `Debug` is redacted.
    pub(crate) secret: Option<Secret>,
    /// The plain-input draft parked while a `:` command is typed; restored when command mode ends.
    stash: String,
    /// Accepted plain messages only; run-local, bounded, never persisted.
    history: std::collections::VecDeque<String>,
    history_at: Option<usize>,
    history_draft: Option<(String, usize)>,
    /// The suggestion of the command preview Up/Down moved to (T21b); starts over on every edit.
    choice: usize,
    /// Esc hid the command preview for the line being typed.
    preview_off: bool,
    /// The models the active provider accepts, for the hint row of `/model ` (T3); the loop refreshes it, empty when unknown.
    model_names: Vec<&'static str>,
    /// The levels of the active model plus `default`, for the hint row of `/effort `; the loop refreshes it, empty when unknown.
    effort_names: Vec<&'static str>,
    /// A window of the detail panel is on screen (rule 9). The loop sets it from the board before every key: the key
    /// machine cannot know by itself whether a session is selected or a project header suspended the window.
    pub(crate) window: bool,
}

/// Modifiers that leave the key meaning "the plain key": Shift only changes the character.
fn plain(mods: KeyModifiers) -> bool {
    mods.difference(KeyModifiers::SHIFT).is_empty()
}

/// Ctrl+V (any case, Shift allowed), the paste key.
fn is_ctrl_v(key: KeyEvent) -> bool {
    key.modifiers.difference(KeyModifiers::SHIFT) == KeyModifiers::CONTROL && matches!(key.code, KeyCode::Char(c) if c.eq_ignore_ascii_case(&'v'))
}

/// Whether a `Char` with these modifiers is typed text (AltGr is reported as Ctrl+Alt).
fn types_text(mods: KeyModifiers) -> bool {
    let ctrl = mods.contains(KeyModifiers::CONTROL);
    let alt = mods.contains(KeyModifiers::ALT);
    ctrl == alt
}

impl State {
    /// Called only after the panel accepts a plain message, never on a raw Enter.
    pub(crate) fn accepted_message(&mut self, text: &str) {
        const HISTORY_LIMIT: usize = 100;
        self.history.push_back(text.to_owned());
        if self.history.len() > HISTORY_LIMIT {
            self.history.pop_front();
        }
    }

    fn history_step(&mut self, dir: Dir) -> Action {
        if self.command_mode || self.input.starts_with('/') || self.history.is_empty() {
            return Action::None;
        }
        let next = match (self.history_at, dir) {
            (None, Dir::Down) | (Some(0), Dir::Up) => return Action::None,
            (None, Dir::Up) => {
                self.history_draft = Some((self.input.clone(), self.cursor));
                Some(self.history.len() - 1)
            }
            (Some(at), Dir::Up) => Some(at - 1),
            (Some(at), Dir::Down) if at + 1 < self.history.len() => Some(at + 1),
            (Some(_), Dir::Down) => None,
        };
        self.history_at = next;
        if let Some(at) = next {
            self.input = self.history[at].clone();
            self.cursor = self.input.len();
        } else if let Some((draft, cursor)) = self.history_draft.take() {
            self.input = draft;
            self.cursor = cursor;
        }
        self.edited();
        Action::Redraw
    }

    /// The command preview (T21b, S28), when the input shows one: the line is a command (plain input starting with `/`, or
    /// command mode) and no modal, secret entry or Esc has hidden it. It only reads the line; it never changes it.
    pub(crate) fn preview(&self) -> Option<Preview> {
        if self.modal.is_some() || self.secret.is_some() || self.focus != Focus::Input || self.preview_off {
            return None;
        }
        let line = if self.command_mode { self.input.strip_prefix('/').unwrap_or(&self.input) } else { self.input.strip_prefix('/')? };
        Preview::for_line_with_hints(line, self.choice, &self.model_names, &self.effort_names)
    }

    /// The valid models of the active provider, listed by the hint row after `/model `.
    pub(crate) fn set_model_names(&mut self, names: Vec<&'static str>) {
        self.model_names = names;
    }

    /// The levels of the active model, listed by the hint row after `/effort `.
    pub(crate) fn set_effort_names(&mut self, names: Vec<&'static str>) {
        self.effort_names = names;
    }

    /// Whether the line is on its way to a `/model` or `/effort` hint, so the loop only reads the active provider's models and levels then.
    pub(crate) fn wants_model_names(&self) -> bool {
        let line = self.input.trim_start_matches(['/', ':']);
        line.starts_with("model") || line.starts_with("effort")
    }

    /// Puts suggestion `i` of the preview into the input (Tab, or a click): its name, a space after it when it takes
    /// arguments, and the cursor at the end. A slash already typed stays. False when there is no such suggestion.
    pub(crate) fn complete(&mut self, i: usize) -> bool {
        let Some(Preview::List { items, .. }) = self.preview() else { return false };
        let Some(command) = items.get(i) else { return false };
        let slash = if self.input.starts_with('/') { "/" } else { "" };
        self.input = format!("{slash}{}{}", command.name, if command.takes_args { " " } else { "" });
        self.cursor = self.input.len();
        self.choice = 0;
        true
    }

    /// Whether the word being typed (after the optional slash) already names a command, so Enter runs it.
    fn word_is_command(&self) -> bool {
        commands::find(self.input.strip_prefix('/').unwrap_or(&self.input)).is_some()
    }

    /// Up/Down over the suggestions; true when the choice moved (it clamps at both ends, like the provider picker).
    fn choose(&mut self, dir: Dir) -> bool {
        let Some(Preview::List { items, cursor }) = self.preview() else { return false };
        let next = match dir {
            Dir::Up => cursor.saturating_sub(1),
            Dir::Down => (cursor + 1).min(items.len() - 1),
        };
        self.choice = next;
        next != cursor
    }

    /// The line changed: the choice starts over, and an emptied line is a new one for the popup Esc hid.
    fn edited(&mut self) {
        self.choice = 0;
        if self.input.is_empty() {
            self.preview_off = false;
        }
    }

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
        match self.modal {
            // The legend has nothing to move in or to choose: whatever was pressed closes it, and that is all (rule 10).
            Some(Modal::Legend) => {
                self.modal = None;
                return Action::CloseLegend;
            }
            Some(Modal::Provider | Modal::Effort) => return self.modal_key(key),
            None => {}
        }
        // A detail window on screen takes its keys before the chat scroll and the radar do (rule 9).
        if self.window && self.focus == Focus::Navigation && self.secret.is_none() {
            if let Some(win) = Self::window_key(key) {
                return Action::Window(win);
            }
        }
        if let Some(scroll) = self.scroll_key(key) {
            return Action::ChatScroll(scroll);
        }
        if self.secret.is_some() {
            return self.secret_key(key);
        }
        if key.kind == KeyEventKind::Press
            && key.modifiers == KeyModifiers::CONTROL
            && matches!(key.code, KeyCode::Char('x' | 'X'))
        {
            return Action::CancelTurn;
        }
        match self.focus {
            Focus::Navigation => self.navigation_key(key),
            Focus::Input => self.input_key(key),
        }
    }

    /// A paste (bracketed, or the clipboard on Ctrl+V or a right click): typed into the input as one line. The line breaks
    /// and tabs at its ends go, each run of them inside it is one space (tui-five-adjustments S5), and every other control
    /// character is removed; ignored outside input focus and while a modal is open.
    pub(crate) fn paste(&mut self, text: &str) -> Action {
        if self.modal.is_some() || self.focus != Focus::Input {
            return Action::None;
        }
        if let Some(secret) = self.secret.as_mut() {
            let before = secret.bullets().len();
            secret.push_str(text);
            return if secret.bullets().len() != before { Action::Redraw } else { Action::None };
        }
        let breaks: &[char] = &['\r', '\n', '\t'];
        let mut any = false;
        let mut gap = false;
        for c in text.trim_matches(breaks).chars() {
            if breaks.contains(&c) {
                gap = true;
                continue;
            }
            if c.is_control() {
                continue;
            }
            if std::mem::take(&mut gap) {
                self.insert(' ');
            }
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

    /// The keys an open detail window takes (rule 9): Esc, the arrows and `j`/`k`, the page keys and Enter, unmodified.
    fn window_key(key: KeyEvent) -> Option<Win> {
        if !plain(key.modifiers) {
            return None;
        }
        match key.code {
            KeyCode::Esc => Some(Win::Back),
            KeyCode::Down | KeyCode::Char('j') => Some(Win::Step(Dir::Down)),
            KeyCode::Up | KeyCode::Char('k') => Some(Win::Step(Dir::Up)),
            KeyCode::PageDown => Some(Win::Page(Dir::Down)),
            KeyCode::PageUp => Some(Win::Page(Dir::Up)),
            KeyCode::Enter => Some(Win::Enter),
            _ => None,
        }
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
        // A key held a moment too long must not close the legend it just opened, nor open it again (rule 10).
        if self.modal == Some(Modal::Legend) {
            return false;
        }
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

    /// Secret entry (T10b): every character is typed into the private buffer, none is a shortcut. Enter submits (the owner
    /// takes the buffer), Esc cancels and wipes; anything else does nothing.
    fn secret_key(&mut self, key: KeyEvent) -> Action {
        let Some(secret) = self.secret.as_mut() else { return Action::None };
        if let KeyCode::Char(c) = key.code {
            if !types_text(key.modifiers) {
                return if is_ctrl_v(key) { Action::PasteClipboard } else { Action::None };
            }
            secret.push(c);
            return Action::Redraw;
        }
        if !plain(key.modifiers) {
            return Action::None;
        }
        match key.code {
            KeyCode::Enter => Action::SecretSubmit,
            KeyCode::Backspace if !secret.is_empty() => {
                secret.pop();
                Action::Redraw
            }
            KeyCode::Esc => {
                self.secret = None; // dropping it wipes it
                self.focus = Focus::Navigation;
                Action::LeaveInput
            }
            _ => Action::None,
        }
    }

    /// Hands the secret buffer over and ends the entry (the buffer is the caller's to wipe; dropping it does).
    pub(crate) fn take_secret(&mut self) -> Option<Secret> {
        self.secret.take()
    }

    /// Leaves the secret entry without a submit, wiping the buffer.
    pub(crate) fn cancel_secret(&mut self) {
        self.secret = None;
    }

    fn navigation_key(&mut self, key: KeyEvent) -> Action {
        if !plain(key.modifiers) {
            return Action::None;
        }
        match key.code {
            KeyCode::Char('q') => Action::Quit,
            KeyCode::Char('o') => Action::OpenTerminal,
            KeyCode::Char('j') | KeyCode::Down => Action::Move(Dir::Down),
            KeyCode::Char('k') | KeyCode::Up => Action::Move(Dir::Up),
            KeyCode::Enter => Action::Select,
            KeyCode::Char(' ') | KeyCode::Tab => Action::ToggleGroup,
            // `1`–`4` and `0`: the windows of the detail panel (rule 9).
            KeyCode::Char(digit @ '0'..='4') => Pane::of_key(digit).map_or(Action::None, |pane| Action::Window(Win::Open(pane))),
            KeyCode::Char('i') => {
                self.focus = Focus::Input;
                Action::FocusInput
            }
            KeyCode::Char('m') => {
                self.modal = Some(Modal::Provider);
                Action::OpenProviderModal
            }
            // `!` and `?` (rule 10) belong to the radar: with a detail window on screen they do nothing.
            KeyCode::Char('!') if !self.window => Action::NextAlert,
            KeyCode::Char('?') if !self.window => {
                self.modal = Some(Modal::Legend);
                Action::OpenLegend
            }
            KeyCode::Char(prefix @ ('/' | ':')) => {
                self.stash = std::mem::take(&mut self.input);
                self.cursor = 0;
                self.edited();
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
                return if is_ctrl_v(key) { Action::PasteClipboard } else { Action::None };
            }
            self.insert(c);
            return Action::Redraw;
        }
        if !plain(key.modifiers) {
            return Action::None;
        }
        // The command preview (T21b) takes Up/Down/Tab/Esc while it is shown; every other key keeps its meaning.
        if let Some(preview) = self.preview() {
            let list = matches!(preview, Preview::List { .. });
            match key.code {
                KeyCode::Up | KeyCode::Down if list => {
                    let moved = self.choose(if key.code == KeyCode::Up { Dir::Up } else { Dir::Down });
                    return if moved { Action::Redraw } else { Action::None };
                }
                KeyCode::Tab if list => {
                    let at = self.choice;
                    return if self.complete(at) { Action::Redraw } else { Action::None };
                }
                // Enter on a word that is not a command yet completes the chosen suggestion, like Tab; on a complete word
                // (or with no list) it falls through and runs the line.
                KeyCode::Enter if list && !self.word_is_command() => {
                    let at = self.choice;
                    return if self.complete(at) { Action::Redraw } else { Action::None };
                }
                KeyCode::Esc => {
                    self.preview_off = true;
                    return Action::Redraw;
                }
                _ => {}
            }
        }
        match key.code {
            KeyCode::Esc => {
                // A plain draft is kept for the next time; a half-typed command is dropped.
                self.end_command_mode();
                self.edited();
                self.preview_off = false;
                self.focus = Focus::Navigation;
                Action::LeaveInput
            }
            KeyCode::Up => self.history_step(Dir::Up),
            KeyCode::Down => self.history_step(Dir::Down),
            KeyCode::Enter => self.submit(),
            KeyCode::Backspace => match self.prev_boundary() {
                Some(at) => {
                    self.input.drain(at..self.cursor);
                    self.cursor = at;
                    self.edited();
                    Action::Redraw
                }
                None => Action::None,
            },
            KeyCode::Delete => match self.next_boundary() {
                Some(to) => {
                    self.input.drain(self.cursor..to);
                    self.edited();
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
        self.edited();
        if self.command_mode {
            self.end_command_mode();
            // `/` then `/provider` is still `provider`.
            let command = text.strip_prefix('/').unwrap_or(&text);
            return if command.trim().is_empty() { Action::None } else { self.command(command) };
        }
        match text.strip_prefix('/') {
            Some(command) if command.trim().is_empty() => Action::None,
            Some(command) => self.command(command),
            None => {
                // Only plain-message submission starts a fresh draft, even when refused.
                // Commands must preserve the history position and parked draft/cursor.
                self.history_at = None;
                self.history_draft = None;
                if text.trim().is_empty() { Action::None } else { Action::Submit(text) }
            },
        }
    }

    /// A command line. `key` (T10b) never becomes an `Action::Command`: `key deepseek` starts the secret entry and any
    /// other `key ...` is refused, so a key typed after the command is dropped here instead of travelling.
    fn command(&mut self, command: &str) -> Action {
        let mut words = command.split_whitespace();
        if words.next().is_some_and(|w| w.eq_ignore_ascii_case(commands::KEY)) {
            let name = words.next();
            return if name.is_some_and(|n| n.eq_ignore_ascii_case("deepseek")) && words.next().is_none() {
                self.secret = Some(Secret::default());
                Action::SecretStart
            } else {
                Action::KeyRefused
            };
        }
        Action::Command(command.to_owned())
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
        self.choice = 0;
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
