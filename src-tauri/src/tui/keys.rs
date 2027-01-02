//! Keyboard state machine (T7b; S10 routing, S14). Pure: no terminal, no I/O.
//!
//! Rules, in priority order:
//! 1. Only `Press` counts. `Release` is always ignored. `Repeat` is honored only where holding a
//!    key is natural: Up/Down in navigation and in the modal, and Char/Backspace/Delete/Left/Right
//!    while typing. A repeated `q`, `Enter`, `Esc`... never fires an action twice.
//! 2. Ctrl+C (terminal-manager S7), before every other rule: a second press within `QUIT_WINDOW_MS` of an armed one is
//!    `Quit`. Otherwise, under a modal or in the secret entry it arms the quit (`QuitArmed`: the bar reads «Pulsa Ctrl+C
//!    otra vez para salir»); in the history search it leaves the search; in chat it dismisses a pending quote first,
//!    keeping the draft; otherwise in input focus it clears typed text (Ctrl+Z brings it back); with a running turn
//!    (`State::busy`, set by the loop) it cancels it (`CancelTurn`, as Ctrl+X);
//!    else it arms the quit. Ctrl+D with an empty input arms or confirms the quit the same way. Any other key press disarms;
//!    releases and held repeats do not. The loop tells the time (`State::now_ms`) and clears an expired arm
//!    (`expire_quit`). `q` in navigation still quits at once.
//! 3. A modal swallows keys: j/k/Up/Down move, Enter chooses, Esc or `q` closes (it does not quit); in the model step of the `/model` picker (T9) the loop turns that close into a step back to the providers.
//!    The legend of the radar is a modal too, with its own one-line form of this rule (rule 10).
//!    `/` in the provider or effort modal starts a search of its rows (`State::modal_query`): while it is typed every letter
//!    is text (`j`/`k`/`h`/`l`/`q` too), Backspace erases, Up/Down still move, Enter chooses and ends it, ←/→ change the agent
//!    tab and end it, and Esc only clears it (a second Esc closes the modal). The loop narrows the picker's rows to it.
//! 4. Navigation focus owns the shortcuts (`q`, `j`/`k`, `m`, `i`, Space and Tab to fold a project group (S20), `/` and
//!    its alias `:`, `!` and `?` (rule 10) ...). Tab no longer focuses the input there: `i` does.
//! 5. Input focus never interprets a printable character as a shortcut (S14); every one is typed. The one routing
//!    rule on Enter (S10): a submitted line whose FIRST character is `/` is a command, never a chat message.
//!    `/` is the primary command prefix, `:` the secondary alias.
//!
//! 6. Chat scroll (T18a, S25), in navigation and input focus alike, never in a modal: PageUp/PageDown scroll a page,
//!    Ctrl+Up/Ctrl+Down a few lines, Ctrl+Home/Ctrl+End jump to the oldest/newest. In navigation focus plain Home/End
//!    jump too. None of these is a character, so typed text (S14) and radar `j`/`k` are untouched; in input focus plain
//!    Home/End keep moving the cursor. Esc out of the input leaves the user reading the chat (`State::reading`): plain
//!    Up/Down scroll it, while it is longer than its panel, until a key of the radar (`j`/`k`, Enter, Space, Tab, `f`,
//!    `<`/`>`, a second Esc) or the mouse on it gives them back to the selection.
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
//!    `0` the «Sesión» sheet (`Action::Window`); while the chat shows an open selector, the digits of its buttons
//!    choose them instead (rule 25). While a window is on screen (`State::window`) Esc goes back one level
//!    and does nothing else, and Up/Down, `j`/`k`, PageUp/PageDown and Enter act on the window instead of the radar and
//!    the chat. Input focus, the modal, the command preview and the secret entry keep every key they had: there a digit
//!    is text, or nothing.
//!
//! 10. Alerts and help (tui-constelacion S8, terminal-manager S10), in navigation focus with no detail window on screen:
//!    `!` opens the Bandeja (`Action::OpenInbox`, `tui::inbox`) and `c` «Cambios» (`Action::OpenChanges`,
//!    `tui::changes`), each of which then takes every key the loop gives it, and `?` opens the help
//!    window (`Modal::Legend`, `Action::OpenHelp`): the legend of the radar and every shortcut (`tui::help`). F1 opens it
//!    from any focus, the input, command mode, a detail window and the secret entry included, and never types anything;
//!    under the picker modal it does nothing. The command `/keys` (or `:keys`), with nothing after it, opens it too. The
//!    help window is a modal with nothing to choose: Up/Down, `j`/`k`,
//!    PageUp/PageDown and Home/End scroll it (a held one keeps scrolling, bounded by `State::help_bounds`, which the loop
//!    sets from the window it draws), Tab and Shift+Tab go by the sections of a document shown in its place (`h`), Esc, `q`, `?` and F1 close it (`Action::CloseHelp`) on a press only, so a held key
//!    never closes it, and every other key does nothing at all: no shortcut under it can fire by accident. Ctrl+C keeps
//!    rule 2 (it arms the quit and leaves the window open). In input focus, command mode and the secret entry `!` and `?`
//!    are text (rule 5), and under the picker modal or with a detail window on screen they do nothing.
//!
//! Plain Up/Down in ordinary message input browse the messages sent, those of the reopened conversation included, and
//! restore the parked draft/cursor.
//! Command preview arrows, Radar navigation and Ctrl+Up/Down scrolling retain priority. Ctrl+X explicitly cancels
//! AETHER work outside a modal or secret entry; Esc leaves chat focus without cancelling an active response.
//!
//! 11. Paste chips (terminal-manager S1): a paste of `CHIP_LINES` lines or more, or of more than `CHIP_CHARS` characters,
//!    is one chip in the input, `[Pasted text #N +L lines]` (L: the lines after the first) or `[Pasted text #N · C chars]`
//!    for one long line. A chip is one character of `input` (a private-use sentinel, `chip_index`), so the cursor jumps
//!    over it and one Backspace or Delete removes it; its text lives in `State::chips`, and Enter sends every chip
//!    expanded to the pasted text (line breaks as `\n`, control characters other than `\n` and Tab removed). A shorter
//!    paste is typed inline and keeps its line breaks. N counts from 1 again after a message is sent. The secret entry
//!    takes a paste as before: no chip, no line break.
//!
//! 12. Multiline input (S2): Shift+Enter, Alt+Enter, Ctrl+J, and Enter right after a `\` (which it replaces) insert a line
//!    break instead of sending. Up/Down move between the lines first and browse the history only from the first (Up) or
//!    the last (Down) line; the command preview keeps them while it is shown. Home/End move within the current line.
//!
//! 13. Readline editing (S6), in input focus: Ctrl+A/Ctrl+E start/end of the line, Ctrl+W and Alt+Backspace delete the
//!    previous word, Ctrl+U/Ctrl+K delete to the start/end of the line (at its edge, the line break), Ctrl+Left/Right,
//!    Alt+Left/Right and Alt+B/Alt+F jump words (a word is a run of non-blank characters; a chip is a word of its own),
//!    Ctrl+Z undoes the last edit (bounded, `UNDO_LIMIT`; a run of typed characters is one step), Ctrl+L clears the
//!    conversation on screen (`Action::Command("clear")`, exactly `/clear`) and Ctrl+R searches the message history
//!    backwards: typed characters extend the query, Ctrl+R again goes to the next older match, Enter or Right puts the
//!    match in the input (nothing is sent), Esc leaves it with the draft untouched.
//!
//! 14. Image paste (terminal-manager S3), in input focus: Alt+V (`PasteImage`, the chord Claude Code uses on Windows,
//!    where the terminal keeps Ctrl+V to itself) asks the loop for the clipboard's image. The loop saves it as a PNG and
//!    hands its path to `State::paste_image`: one `[Image #N]` chip, numbered apart from the text chips (both count from
//!    1 again after a message is sent), atomic like them. A paste that is only the path of an image file (a file dragged
//!    onto the terminal) becomes the same chip (`clipboard::image_path`). Enter sends the chip as the marker
//!    `[Imagen #N]` (N counts the message's images in the order they stand; a space between it and a word that touches
//!    it) and the files' paths apart, in that order (`take_images`), for the engine to attach (aether-documents-and-images
//!    S4). A queued message taken back gets its chips again (`take_back_with_images`). No modal, secret entry or history
//!    search takes one (`takes_image`). An image file the line names by its whole path is attached too, its chip right
//!    after the path: when a blank ends it, when it is pasted and on Enter (`attach_written`); taking that chip out keeps
//!    the path as plain text. When that Enter is the one that attaches it, or the end of a paste, and the model does not see,
//!    the message waits for another Enter, with who will read the image on screen. The composer lists what is attached over the line
//!    (`tui::attachments`).
//!
//! 15. Copy without the mouse (terminal-manager S5), in navigation focus: `y` is `CopyReply` (AETHER's last reply) and
//!    `Y` is `CopyCode` (the last fenced code block of that reply, without its fences). The loop runs the chat's own
//!    `/copy` and `/copy código` for them, copies what it hands back and says what in the chat's note. In the input both
//!    are text (rule 5); Ctrl+Shift+C stays Windows Terminal's own copy.
//!
//! 16. Radar filter (terminal-manager S8), in navigation focus with no detail window on screen: `f` opens the filter
//!    (`State::filter_view`), keeping the query a kept filter had. While it is typed every character (AltGr included) and
//!    Backspace edit the query, Up/Down move the selection among what is left (`Action::Move`), Enter keeps the filter and
//!    gives the keys back to the radar (an empty query is no filter), and Esc or Ctrl+C clear it. A kept filter stays on
//!    the radar until Esc in navigation clears it or `f` opens it again. The board filters its rows by the query the loop
//!    hands it after every key (`State::filter_query`); the key machine only edits the text. In the input, command mode
//!    and the secret entry `f` is text (rule 5).
//!
//! 17. Quick jumps (terminal-manager S8): Ctrl+1 … Ctrl+9 (Ctrl alone: Ctrl+Alt is AltGr typing, and Windows Terminal
//!    keeps Ctrl+Shift+N for its own new tabs) are `Action::Jump(n)` in navigation and input focus alike, never under a
//!    modal or in the secret entry. They replace Alt+1 … Alt+9, which did not work for the user; Shift+N cannot be one,
//!    since a terminal reports it as the layout's symbol (`!`, `"`, `/` …), typed text and other shortcuts. Alt+N is a
//!    plain key again (an attached child gets it). The board selects the n-th hosted
//!    terminal of the radar and the loop switches an attached pane to it. In navigation `>` and `<` (plain keys on the
//!    Spanish layout, where `[` and `]` need AltGr) are `Action::CycleTerminal`: the next or the previous hosted terminal,
//!    wrapping. Windows Terminal keeps Ctrl+Tab and Ctrl+Shift+Tab for its own tabs, so those are not used.
//!
//! 18. The keys of AETHER's question (terminal-manager S14), in input focus with an EMPTY input only, and only while
//!    the loop says a question waits whose keys apply (`State::question`, read from the chat before every key: the
//!    engine still holds it, unexpired, and no turn runs): `y` is `Submit("sí")` and `n` is `Submit("no")`,
//!    exactly as typing the word and Enter would. `s` is always typed: «sí», «sigue…» or «solo…» start with it. A
//!    dangerous question takes only `n`: `y` is typed, since its exact phrase is what authorizes it. Only the lowercase
//!    letters answer, here as in the radar: a capital (Shift or Caps Lock) starts a sentence («No envíes…») and is
//!    typed. And once the user chose «Otra respuesta» (rule 25: its digit, a click on it) they are writing their own
//!    answer: `y`, `n` and the digits are typed until that selector closes, the message is sent or Esc leaves the
//!    input. Any other key, and every key once a character is typed or in command mode, keeps rule 5.
//!    In navigation focus (the radar) the same
//!    question is answered by lowercase `y` and `n` alone, with no detail window open: while it waits they answer it instead
//!    of copying the reply (rule 15) or opening a terminal (rule 21), so the user never has to move focus to answer.
//!
//! 19. The message queue (S14): with an EMPTY input and messages waiting in the chat's queue (`State::queued`, set by
//!    the loop), Up is `Unqueue`: the loop takes the newest queued message back into the input (`State::take_back`),
//!    where it is edited and sent again. With text in the input, or nothing queued, Up keeps rule 12.
//!
//!    navigation it does nothing, as before.
//!
//! 21. Managing terminals (terminal-manager S8), in navigation focus with no detail window on screen, like `f`: `n`
//!    opens the new-terminal picker, `x` closes the selected hosted terminal, `R` restarts it, `d` removes the selected
//!    row from the radar (tui-remodel S4: `/hide` on a session Radar only observes, `/forget` on a hosted terminal that
//!    ended, `/stop` on one that is alive) and `r` names it on this computer (`Action::Manage`). The loop does each through the typed command (`/new`,
//!    `/stop`, `/restart`, `/forget`, `/hide`, `/alias`), so AETHER asks «sí» before any of its writes runs (hiding is a
//!    reversible view flag: it runs at once). In the input, command
//!    mode and the secret entry they are text (rule 5).
//!
//! 22. Chat search (terminal-manager S14): Ctrl+F in input focus (not in command mode) and in navigation focus opens a
//!    one-line search over the conversation (`State::find_query`, the panel finds the matches in what the log draws and
//!    says «N de M»). While it is open every character (AltGr included) and Backspace edit the query, never the input;
//!    Enter and Up go to the previous (older) match and Shift+Enter and Down to the next (newer) one
//!    (`Action::FindStep`); Esc or Ctrl+C close it and the input is exactly as it was (text, chips, cursor, undo). A paste
//!    goes to the query (its first line). The chat scroll keys (rule 6) and Ctrl+X keep working; nothing else does. No
//!    command preview, image paste or keystroke paste happens while it is open. In the secret entry, under a modal and
//!    in the history search Ctrl+F does nothing.
//!
//! 23. Mentions (terminal-manager S14): in a message (not a command line, not command mode), a word that starts with `@`
//!    and ends at the cursor shows the mentions that match it (`Preview::Mentions`, from `State::set_mentions`, which
//!    the loop fills while `wants_mentions`: hosted terminals, missions, files; `mention`). Up/Down choose, Tab or Enter
//!    complete the chosen one (only that word, with a space after it, one undo step) and Enter sends nothing then; Esc
//!    hides them for that word. An `@` inside a word (an e-mail) is text, and with nothing to mention there is no popup.
//!
//! 24. The `!` prefix (terminal-manager S14): a `!` the user TYPES with a key as the first character of a message line
//!    (not in command mode) is kept in `input` as the private sentinel `SHELL_BANG`, drawn as `!` (the badge reads
//!    SHELL); every other `!` is the plain character. Enter on a line that starts with the sentinel is `Action::Shell`
//!    with the rest of the line: the loop runs it as a shell command (`chat::Panel::run_shell`) and keeps the line in
//!    the history (raw, so Up and Ctrl+R bring back its typed `!`). It is refused, the line left in the input as it
//!    was, with `Action::ShellRefused` and its note when nothing follows the `!`, when it holds a line break or a chip.
//!    A line whose first character is a `!` that was NOT typed (a paste, keystrokes of a paste, `/prompt`, the history
//!    of a message whose chip began with `!`, a queued message taken back) is refused the same way: nothing but the
//!    user's own key makes a shell line, and nothing but Enter runs it. A paste never carries the sentinel. On a
//!    `!` line, Enter right after a `\` sends (a path may end in one) instead of breaking the line (rule 12). Ctrl+C
//!    with an empty input while a `!` line runs (`State::shell`, set by the loop) is `KillShell`, before it would
//!    cancel AETHER's turn or arm the quit (rule 2).
//!
//! 25. The digits of the chat's selector (chat-decision-selector S2a), in input focus with an EMPTY input only, not in
//!    command mode, and only while the loop says a selector is open (`State::choices`, read from the chat before every
//!    key: what each of its buttons does, the first one first, and `None` for a button the last frame did not show):
//!    `1`, `2` and `3` choose that button, when it is on screen: a digit chooses only what a click could. A button that
//!    sends (`Choice::Send`: «Sí» and «No» of a card, «Autorizar» of a dangerous card, which sends its phrase, an
//!    option of the model's) is `Submit` of its text, exactly as typing it and Enter would; one that only gives the
//!    input the focus (`Choice::Focus`: «Otra respuesta») is `FocusInput`, and nothing is typed; from then on the
//!    digits and rule 18's letters are typed text (rule 18), since the user said they would write.
//!    A digit with no button (`3` of a two-button selector, `0`, `4`…) or whose button is scrolled out of view, any
//!    digit once a character is typed, in command mode or with AltGr, is typed text (rule 5). In navigation focus with no detail window
//!    open the same digits choose too, whatever draft the input keeps: an open question is answered where the user is,
//!    as rule 18's `y` and `n` are, and `Choice::Focus` takes them to the input as `i` would. There a digit with no
//!    button on screen keeps rule 9 (the detail windows), which `1`, `2` and `3` get back once the selector closes.
//!    Ctrl+digit is still the jump of rule 17, and rule 18's `y` and `n` are what they were.
//!
//! 26. The suggested reply (chat-suggested-replies): while the chat shows replies the model suggests the user could
//!    write next, the loop sets `State::ghost` to the first one. In input focus with an EMPTY input, not in command
//!    mode and with no command preview, the input bar shows it dimmed where the placeholder was, and Tab copies it
//!    into the input (`fill`, like `/prompt`): it is a draft, one undo step, and only the user's own Enter sends it.
//!    Nothing is ever sent by Tab or by the suggestion itself. With anything typed, Tab is what it was. A click on a
//!    suggestion under the answer (`Choice::Fill`) copies that one the same way; suggestions have no digit.
//!
//! 27. The form of AETHER's questions (`chat::ask`), in input focus while the loop says it takes the keys (`State::form`):
//!    letters, digits, Space, Backspace, Enter, Esc and the plain arrows are the form's (`Form`), before the input, its
//!    history and the selector could take them; the rest keep their use (scroll, Ctrl+X, F keys, Tab). It takes them only
//!    with an EMPTY input, so a message being written when it appears goes on, unless the user clicked on it
//!    (`FormKeys::Taken`, until a click elsewhere). Hidden, only Enter on an empty line is its own: it comes back. A
//!    pasted text is an answer in the user's words (`FormPaste`), and the line break a paste ends with answers nothing.
//!    Two or three keys that come together are quick typing, not a paste.
//!
//! 28. The list of the orders in the chat (`chat::orders`): Ctrl+T opens and closes it from navigation and the input alike,
//!    whatever is being written there, also with the history search or the form of rule 27 on screen, and does nothing where
//!    the open one has no room or the chat is not on screen. It never takes the focus nor any other key. A modal, the secret
//!    entry, the radar filter and the chat search keep it for themselves.
//!
//! 29. Pinned processes in the chat (`chat::dock`): Ctrl+P opens, cycles through and closes the running jobs pinned over
//!    the composer from navigation and the input alike, like Ctrl+T (rule 28), without taking focus or disturbing typed
//!    text. A modal, the secret entry, the radar filter and the chat search keep it for themselves.
//!
//! Alt/Ctrl combinations other than the actions above do nothing and never insert text. One exception is
//! Ctrl+Alt on a character: Windows reports AltGr (needed for `@` on Spanish layouts) that way, so
//! in input focus it types the character. Ctrl+V in the input or the secret entry is `PasteClipboard`
//! (tui-five-adjustments S5): the loop pastes the system clipboard there. Windows Terminal pastes on
//! Ctrl+V by itself (as keystrokes) and lets only the key's release through, which counts for nothing; the loop then
//! reads the keys of that paste as one paste (`paste_key`), so the chip rule holds for it too.

use super::chat::FormKeys;
use super::commands::{self, Preview};
use super::mention;
use super::secret::Secret;
use crate::assistant::{api, registry};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use std::sync::Arc;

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

/// What the keys of AETHER's question may answer (rule 18), as the loop read it from the chat before the key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Question {
    /// No question whose keys apply (none waits, a turn runs, or it expired): every key is what it always was.
    #[default]
    None,
    /// An ordinary question: `y` answers «sí», `n` answers «no».
    Plain,
    /// A dangerous one: only its exact phrase authorizes it, typed or sent by the card's first button, so `y` is typed;
    /// `n` still answers «no».
    Danger,
}

/// What choosing one button of the chat's open selector does (rule 25; chat-decision-selector S2c), as the loop read it
/// from the chat before the key or the click.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    /// Sends this text as the user's message, exactly as typing it and Enter would: «sí» or «no» to a card, the phrase
    /// of a dangerous card for its «Autorizar», the label of one of the model's options.
    Send(String),
    /// Only gives the input the focus, for the user to type: «Otra respuesta».
    Focus,
    /// Copies this text into the input as a draft (rule 26): a reply the model suggests the user could write next.
    /// Nothing is sent; the user edits it or sends it with Enter.
    Fill(String),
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
    /// «Riel · Órbita», `o` or `O`: the overview of the detail (the header and the four windows) as the floating sheet,
    /// held on screen until `Back` closes it; from an open window, back to it.
    Overview,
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
    /// The model picker (`m`, `/provider`, `/model` or `/models`): its two steps and choice handling live in `tui::provider` and the loop.
    Provider,
    /// The effort modal (a bare `/effort`, T6): the levels of the active model, drawn by the same `tui::provider` picker; the loop applies the row.
    Effort,
    /// A command's selector (a bare `/theme`, `/key`, `/roots`… `commands::choices`): its choices, drawn by the same
    /// `tui::provider` picker, with the same keys; the loop runs the line of the row Enter chose.
    Choice,
    /// The help window (`?` or F1, rule 10): the legend of the radar and the shortcuts, drawn by `tui::help`. It has nothing
    /// to choose: it scrolls, and Esc, `q`, `?` or F1 close it. (The name is the legend's, which the window began as.)
    Legend,
}

/// What a radar key asks the loop to do with the selected terminal (rule 21). The loop runs the typed command for it, so
/// every write still asks AETHER's «sí».
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Manage {
    /// `n`: the new-terminal picker (program, then folder), which runs `/new`.
    New,
    /// `x`: `/stop` on the selected hosted terminal.
    Close,
    /// `R`: `/restart` on the selected hosted terminal.
    Restart,
    /// `d`: the selected row leaves the radar (tui-remodel S4): `/hide` on a session Radar only observes, `/forget` on a
    /// hosted terminal that ended, `/stop` on one that is alive.
    Remove,
    /// `D`: every row leaves the radar at once (the reversible `/hide` flag on each, nothing asked, no process stopped),
    /// as `/clear` does with the radar.
    ClearRadar,
    /// `r`: the prompt that names the selected hosted terminal on this computer (`/alias`).
    Rename,
    /// `h`: a sheet shows what AETHER sent the selected agent (its mission's handoff, else the task it typed).
    Handoff,
}

/// What the caller must do after a key. Payloads are consumed from T8 on.
/// How far a chat scroll key moves (the panel decides the rows).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scroll {
    PageUp,
    PageDown,
    LineUp,
    LineDown,
    PreviousQuestion,
    NextQuestion,
    /// The oldest message.
    Top,
    /// The newest message (pinned view).
    Bottom,
}

#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Quit,
    /// The first Ctrl+C (or Ctrl+D) of rule 2: the quit waits for a second press; the input bar says so (`quit_hint`).
    QuitArmed,
    /// Open the selected host-owned terminal in a pane of the screen (terminal-manager S9); Ctrl+] returns without
    /// stopping it.
    OpenTerminal,
    /// `O`: the same terminal in the raw full-screen passthrough, the fallback of S9.
    OpenRawTerminal,
    Move(Dir),
    Select,
    FocusInput,
    /// A key of the form of AETHER's questions (rule 27).
    Form(KeyEvent),
    /// Text pasted while that form has the keys.
    FormPaste(String),
    /// Space or Tab in navigation (S20): fold or unfold the selected project group.
    ToggleGroup,
    LeaveInput,
    /// Ctrl+X: explicitly cancel AETHER's turn or pending confirmation.
    CancelTurn,
    /// Enter in plain input: the typed text (the input is cleared, focus stays in the input).
    Submit(String),
    /// Only a typed question may carry the quote, never a button or an approval shortcut.
    SubmitQuoted(String),
    QuoteSelection,
    /// A click on a suggested reply (rule 26): the loop copies the text into the input (`State::fill`); nothing is sent.
    Fill(String),
    /// Enter in command mode, or on a plain line starting with `/`: the command text without its prefix.
    Command(String),
    /// `/key deepseek` (T10b): the input bar now takes a secret. Carries nothing: the text is in `State::secret`.
    SecretStart,
    /// Enter in secret entry: the owner takes the buffer with `State::take_secret`. Carries nothing either.
    SecretSubmit,
    /// `/key` with a word that names no engine, or more than one word: refused. The typed text is dropped, never carried.
    KeyRefused,
    /// A bare command that has a selector (`commands::choices::SELECTORS`): the loop opens it. Carries the command's
    /// word, in lower case, and nothing typed after it (there is nothing).
    OpenChoice(String),
    OpenProviderModal,
    ModalMove(Dir),
    /// ←/→ (h/l) in a modal: the next (`true`) or previous tab of a launch choice with agent tabs; nothing anywhere else.
    ModalTab(bool),
    /// Tab / Shift+Tab in a modal: the next (`true`) or previous button of a launch choice's filter (its families, its
    /// providers) is on; nothing in a list without one.
    ModalGroup(bool),
    /// M toggles the mode offered by the current launch step.
    ModalMode,
    ModalChoose,
    ModalClose,
    /// A chat scroll key (rule 6).
    ChatScroll(Scroll),
    ToggleToolDetail,
    NextDetail,
    ToggleDetail,
    ToggleMergeActivity,
    DraftMergeAction,
    /// Ctrl+T (rule 28).
    ToggleOrders,
    /// Ctrl+P (rule 29).
    ToggleDock,
    /// Mouse (T18b, S25): a click on tree line `line` of the radar selects it; `fold` (a click on a project header's own
    /// text) also folds or unfolds its group, like Space.
    Pick { line: usize, fold: bool },
    /// Mouse wheel over the AETHER panel: rows to scroll (positive: towards older messages).
    ChatWheel(isize),
    /// Mouse: a click on provider row `i` of the open modal moves the cursor there (nothing is chosen).
    ModalPick(usize),
    /// Mouse: a click on button `i` of the filter of the open launch choice turns it on, or off when it already was
    /// (0 is «todas»).
    ModalChip(usize),
    /// Mouse (T21b, S28): a click on suggestion `i` of the command preview; it fills the input like Tab.
    PreviewPick(usize),
    /// A key or a click for the windows of the detail panel (rule 9).
    Window(Win),
    /// `!` in navigation (rule 10): open the Bandeja (`tui::inbox`, bandeja S3) with its first pending item selected. The
    /// loop opens it on the board; while it is open the loop gives it the keys before this machine.
    OpenInbox,
    /// `c` in navigation (rule 10): open «Cambios» (`tui::changes`), the files agents modified.
    OpenChanges,
    /// `?` in navigation or F1 anywhere (rule 10): the help window is now open (`Modal::Legend`), at its top.
    OpenHelp,
    /// Esc, `q`, `?` or F1 with the help window open, or a click outside it: it closed, and nothing else happened.
    CloseHelp,
    /// Mouse: a wheel notch over the help window scrolls it (the loop applies it with `State::scroll_help`).
    HelpWheel(Dir),
    /// Mouse: a click on a section in the index of the document shown in its place (`State::go_to_section`).
    HelpSection(usize),
    /// Ctrl+1 … Ctrl+9 (rule 17): select the n-th hosted terminal of the radar (from 1); an attached pane switches to it.
    Jump(usize),
    /// `>` / `<` in navigation (rule 17): the next (`Down`) or previous (`Up`) hosted terminal of the radar, wrapping.
    CycleTerminal(Dir),
    /// `n`, `x`, `R`, `d`, `r` in navigation (rule 21): the loop manages the radar's selected terminal with the typed
    /// commands.
    Manage(Manage),
    /// Ctrl+V in the input or the secret entry (tui-five-adjustments S5): the loop reads the system clipboard and pastes it.
    PasteClipboard,
    /// Alt+V in the input (rule 14): the loop pastes the clipboard's image as an `[Image #N]` chip, else its text.
    PasteImage,
    /// `y` in navigation (rule 15): AETHER's last reply onto the clipboard.
    CopyReply,
    /// `Y` in navigation (rule 15): the last fenced code block of AETHER's last reply onto the clipboard.
    CopyCode,
    /// Up on an empty input with messages in the chat's queue (rule 19): the loop takes the newest back into the input.
    Unqueue,
    /// Enter or Up (`Up`: the older match) and Shift+Enter or Down (`Down`: the newer one) in the chat search (rule 22).
    FindStep(Dir),
    /// Enter on a line that starts with a typed `!` (rule 24): the shell line after it. The input was cleared; the loop
    /// keeps it in the history once the panel runs it (`accepted_shell`), or brings it back (`restore_submitted`).
    Shell(String),
    /// Enter on a `!` line that cannot run (rule 24): why, for the chat's note. The input is untouched.
    ShellRefused(&'static str),
    /// Ctrl+C with an empty input while a `!` line runs (rule 24): the loop stops its process tree.
    KillShell,
    /// State changed in a way that only needs a redraw (typing, cursor, resize).
    Redraw,
    None,
}

/// Target of `/key <provider>` secret entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SecretTarget {
    DeepSeek,
    Anthropic,
    OpenAi,
    /// A keyed OpenAI-compatible engine, by its registry id: its label, aliases and store come from its row.
    Compat(&'static str),
    /// The OpenCode Go subscription's key: read only to show its quota (`opencode_go_usage`), never to answer.
    OpenCodeGo,
    /// Verification code, callback URL, or prompt reply for an active guided VM login (`/codigo`).
    CloudAuth,
}

impl SecretTarget {
    pub(crate) fn from_arg(arg: &str) -> Option<Self> {
        if ["opencode-go", "opencodego"].iter().any(|a| arg.eq_ignore_ascii_case(a)) {
            return Some(Self::OpenCodeGo);
        }
        let engine = registry::ENGINES.iter().find(|e| e.key_aliases.iter().any(|a| arg.eq_ignore_ascii_case(a)))?;
        match engine.api {
            Some(api::Engine::Anthropic) => Some(Self::Anthropic),
            Some(api::Engine::OpenAi) => Some(Self::OpenAi),
            Some(engine @ api::Engine::Compat(id)) => engine.keyed().then_some(Self::Compat(id)),
            None if engine.id == "deepseek" => Some(Self::DeepSeek),
            None => None,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::DeepSeek => "DeepSeek",
            Self::Anthropic => "Anthropic",
            Self::OpenAi => "OpenAI",
            Self::Compat(id) => registry::get(id).map_or(id, |row| row.label),
            Self::OpenCodeGo => "OpenCode Go",
            Self::CloudAuth => "login en la nube",
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct State {
    pub(super) inspector: super::inspector::View,
    pub(crate) focus: Focus,
    pub(crate) quote: Option<String>,
    /// What the radar and the quota panel showed in the last frame, in rows (chat-libre-segundo-plano S3): the layout every
    /// frame and every click goes through sizes them by it (`sync_fit`).
    pub(crate) fit: super::layout::Fit,
    pub(crate) input: String,
    /// Byte offset into `input`, always on a char boundary.
    pub(crate) cursor: usize,
    pub(crate) command_mode: bool,
    /// The key that opened command mode (`/` or `:`), shown in front of the input.
    pub(crate) command_prefix: char,
    pub(crate) modal: Option<Modal>,
    /// The search typed in the provider or effort modal (rule 3), while there is one; empty right after `/`.
    modal_search: Option<String>,
    /// The secret entry of `/key deepseek|anthropic|openai`: while it is `Some`, typed characters and pastes go here and
    /// nowhere else. Its `Debug` is redacted.
    pub(crate) secret: Option<Secret>,
    pub(crate) secret_target: Option<SecretTarget>,
    /// The plain-input draft parked while a `:` command is typed; restored when command mode ends.
    stash: String,
    /// Accepted plain messages only, after those of the reopened conversation (`remember_messages`); bounded.
    history: std::collections::VecDeque<String>,
    history_at: Option<usize>,
    history_draft: Option<(String, usize)>,
    /// The suggestion of the command preview Up/Down moved to (T21b); starts over on every edit.
    choice: usize,
    completion_context: commands::CompletionContext,
    /// Esc hid the command preview for the line being typed.
    preview_off: bool,
    /// The models the active provider accepts, for the hint row of `/model ` (T3); the loop refreshes it, empty when unknown.
    model_names: Vec<&'static str>,
    /// The levels of the active model plus `default`, for the hint row of `/effort `; the loop refreshes it, empty when unknown.
    effort_names: Vec<&'static str>,
    /// A window of the detail panel is on screen (rule 9). The loop sets it from the board before every key: the key
    /// machine cannot know by itself whether a session is selected or a project header suspended the window.
    pub(crate) window: bool,
    /// Every chip of the draft (rule 11): chip `i` is the sentinel `chip_char(i)` in `input`. Only grows until a message is
    /// sent, so an undo or a parked draft always finds its chips.
    chips: Vec<Chip>,
    /// Earlier states of the line (text, cursor), newest last, at most `UNDO_LIMIT` (rule 13).
    undo: Vec<(String, usize)>,
    /// The last edit typed a character: the next typed one joins its undo step.
    typing_run: bool,
    /// The clock in milliseconds (rule 2): the loop sets it before every key, so the machine reads no clock itself.
    pub(crate) now_ms: u64,
    /// AETHER is running a turn that no Ctrl+C or Ctrl+X has cancelled yet (rule 2); the loop sets it before every key.
    pub(crate) busy: bool,
    /// A pinned merge activity exists; refreshed by the loop before each key.
    pub(crate) merge_activity: bool,
    /// Esc left the input to read the chat (rule 6): plain Up/Down scroll it until a key or a click of the radar.
    pub(crate) reading: bool,
    /// The conversation is longer than its panel, told by the loop: with nothing to scroll Up/Down stay the radar's.
    pub(crate) chat_scrolls: bool,
    /// Ctrl+C or Ctrl+D armed the quit at this time (rule 2); the key names the hint.
    quit_armed: Option<(u64, char)>,
    /// Ctrl+R (rule 13): the history search, while it is open.
    search: Option<Search>,
    /// The line as it was before the last plain message was sent, for `restore_submitted`.
    submitted: Option<Draft>,
    /// The paths of the image chips of the plain message just sent, in marker order (`take_images`).
    sent_images: Vec<String>,
    /// What was typed of that message, when the rest of it was pasted or quoted (`take_written`).
    sent_written: Option<String>,
    /// The newest texts pasted or quoted in what was sent. The history and the queue bring a message back whole, and these are
    /// still not what the user typed of it.
    pasted: std::collections::VecDeque<String>,
    /// Whether the model that answers sees images, and who reads them if not; the loop sets it before each frame.
    pub(crate) eyes: Option<super::attachments::Eyes>,
    /// Enter attached an image the line named and waits for another one: who reads it had not been on screen yet.
    pub(crate) held: bool,
    /// The first row of the help window in view (rule 10).
    help_scroll: usize,
    /// The document the help window shows instead of the help (`h` on the radar, rule 21: what AETHER sent the selected
    /// agent); `None` while it shows the help.
    doc: Option<super::handoff::Doc>,
    /// The row each section of `doc` starts at, as the loop measured the sheet it draws (with `help_bounds`).
    pub(crate) doc_sections: Vec<usize>,
    /// The section of `doc` the user went to, until the sheet is scrolled: near the end it cannot reach the top.
    doc_at: Option<usize>,
    /// How far the help window scrolls and how many rows a page is, as the loop measured the window it draws (rule 10);
    /// before the first measure nothing scrolls.
    pub(crate) help_bounds: (usize, usize),
    /// The radar filter (rule 16), while there is one.
    filter: Option<Filter>,
    /// What the keys of AETHER's question may answer (rule 18); the loop sets it before every key.
    pub(crate) question: Question,
    /// Whether the form of AETHER's questions takes keys (rule 27); the loop sets it before every key and every frame.
    pub(super) form: FormKeys,
    /// What the buttons of the chat's open selector do, the first one first (rule 25); `None` for a button that is not
    /// on screen, and empty when no selector is open. The loop sets it before every key.
    pub(crate) choices: Vec<Option<Choice>>,
    /// The user chose «Otra respuesta» (`Choice::Focus`) of the selector that is still open: they are writing their own
    /// answer, so the keys of rules 18 and 25 are typed text in the input (`writing_own_answer`).
    own_answer: bool,
    /// The key being handled is a line break a keystroke paste ended with, not one the user pressed (the loop sets it
    /// before every key): it never runs a `!` line (rule 24) nor sends an image the model does not see (rule 14).
    pub(crate) burst_break: bool,
    /// Messages waiting in the chat's queue (rule 19); the loop sets it before every key.
    pub(crate) queued: usize,
    /// The reply the chat suggests the user could write next (rule 26), shown dimmed in an empty input and copied into
    /// it by Tab; `None` when there is none. The loop sets it before every key.
    pub(crate) ghost: Option<String>,
    /// The chat search (rule 22): its query, while it is open.
    find: Option<String>,
    /// Everything an `@` word may complete to (rule 23); the loop refreshes it while one is typed.
    mentions: Arc<Vec<mention::Candidate>>,
    /// Esc hid the mentions of the `@` word that starts at this byte (rule 23).
    mention_off: Option<usize>,
    /// The user's own commands (rule 8, terminal-manager S14), as the loop last read their folder.
    own_commands: Vec<String>,
    /// A `!` line runs (rule 24); the loop sets it before every key.
    pub(crate) shell: bool,
}

/// The radar filter of rule 16: its query and whether it is being typed.
#[derive(Debug, Default)]
struct Filter {
    query: String,
    typing: bool,
}

/// A chip's sentinel lives in Supplementary Private Use Area-A: nothing types it, and pastes have it removed.
const CHIP_BASE: u32 = 0xF0000;
pub(super) const QUOTE_LIMIT: usize = 512;
const CHIP_LAST: u32 = 0xFFFFD;
/// The `!` the user typed with a key at the start of a message line (rule 24), in Supplementary Private Use Area-B: no
/// key types it and every paste has it removed, so only `input_key` puts it there. Drawn and sent as `!`.
pub(crate) const SHELL_BANG: char = '\u{10FFFD}';
/// Why a `!` line is not run (rule 24), for the chat's note.
pub(crate) const SHELL_EMPTY: &str = "Escribe el comando después de «!» (por ejemplo !git status); no ejecuté nada.";
pub(crate) const SHELL_LINES: &str = "Un comando «!» va en una sola línea; no ejecuté nada.";
pub(crate) const SHELL_CHIP: &str = "Un comando «!» no lleva texto pegado como bloque ([Pasted text …], [Image …]); escríbelo o pégalo corto. No ejecuté nada.";
pub(crate) const SHELL_NOT_TYPED: &str = "Ese «!» no lo escribiste tú (vino pegado, de /prompt o del historial de un mensaje): no ejecuto nada. Bórralo y escríbelo para ejecutar el comando, o empieza la línea con un espacio para enviarla a AETHER.";

/// `text` as it is shown and sent: the sentinel of a typed `!` (rule 24) is a `!`.
pub(crate) fn shown(text: &str) -> String {
    text.replace(SHELL_BANG, "!")
}
/// A paste becomes a chip from this many lines (rule 11)...
pub(crate) const CHIP_LINES: usize = 3;
/// ...or with more characters than this.
pub(crate) const CHIP_CHARS: usize = 200;
/// Most undo steps kept (rule 13).
pub(crate) const UNDO_LIMIT: usize = 100;
/// How long an armed quit waits for its second Ctrl+C (rule 2).
pub(crate) const QUIT_WINDOW_MS: u64 = 2_000;
/// What the input bar says while the quit is armed (rule 2).
pub(crate) const QUIT_HINT: &str = "Pulsa Ctrl+C otra vez para salir";
pub(crate) const QUIT_HINT_D: &str = "Pulsa Ctrl+D otra vez para salir";

/// F1, the help key of rule 10, pressed (never held) with no modifier but Shift.
pub(crate) fn is_help_key(key: KeyEvent) -> bool {
    key.code == KeyCode::F(1) && key.kind == KeyEventKind::Press && plain(key.modifiers)
}

/// The two keys the voice owns (voz-windows D4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VoiceKey {
    /// F2: listen, end the phrase, or interrupt the reply.
    Talk,
    /// Esc: the loop gives it to the voice only while the voice listens or speaks (`Panel::voice_escape`).
    Stop,
}

/// F2 or Esc, pressed (never held) with no modifier but Shift: the key the voice may take before the key machine.
pub(crate) fn voice_key(key: KeyEvent) -> Option<VoiceKey> {
    if key.kind != KeyEventKind::Press || !plain(key.modifiers) { return None; }
    match key.code {
        KeyCode::F(2) => Some(VoiceKey::Talk),
        KeyCode::Esc => Some(VoiceKey::Stop),
        _ => None,
    }
}

/// Ctrl+1 … Ctrl+9 (rule 17), pressed: the terminal it jumps to, from 1. Ctrl alone: Ctrl+Alt is AltGr, which types.
pub(crate) fn jump_key(key: KeyEvent) -> Option<usize> {
    match key.code {
        KeyCode::Char(digit @ '1'..='9') if key.kind == KeyEventKind::Press && key.modifiers == KeyModifiers::CONTROL => Some(digit as usize - '0' as usize),
        _ => None,
    }
}

/// Ctrl+C, any case (Ctrl+Shift+C included).
fn is_ctrl(key: KeyEvent, letter: char) -> bool {
    key.modifiers.contains(KeyModifiers::CONTROL) && matches!(key.code, KeyCode::Char(c) if c.eq_ignore_ascii_case(&letter))
}

/// The chip a character of `input` stands for, when it is a chip's sentinel.
pub(crate) fn chip_index(c: char) -> Option<usize> {
    let code = u32::from(c);
    (CHIP_BASE..=CHIP_LAST).contains(&code).then(|| (code - CHIP_BASE) as usize)
}

fn chip_char(i: usize) -> Option<char> {
    u32::try_from(i).ok().and_then(|i| CHIP_BASE.checked_add(i)).filter(|code| *code <= CHIP_LAST).and_then(char::from_u32)
}

/// What the `n`th image (from 1) of a sent message reads in its text (rule 14).
fn image_marker(n: usize) -> String {
    format!("[Imagen #{n}]")
}

/// How long the `image_marker` at the start of `text` is, the blanks before it included; 0 without one.
fn marker_len(text: &str) -> usize {
    let marker = text.trim_start_matches(' ');
    let end = marker.find(']').filter(|end| marker[..*end].strip_prefix("[Imagen #").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())));
    end.map_or(0, |end| text.len() - marker.len() + end + 1)
}

/// What text chip `n` (from 1) reads in the input: its lines after the first, or its characters when it is one line.
fn chip_label(n: usize, text: &str) -> String {
    let body = text.trim_matches('\n');
    match body.split('\n').count() {
        1 => format!("[Pasted text #{n} · {} chars]", body.chars().count()),
        lines => format!("[Pasted text #{n} +{} lines]", lines - 1),
    }
}

/// A key of a paste that Windows Terminal types as keystrokes (rule 11): the loop reads a run of them already queued as
/// one paste. `Text` is a typed character; `Break` (Enter as `\n`, Tab as `\t`) belongs to the paste only when more text
/// follows it, so a lone Enter still sends and a lone Tab still completes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PasteKey {
    Text(char),
    Break(char),
}

/// Whether `key` can be part of a keystroke paste, and as what.
pub(crate) fn paste_key(key: KeyEvent) -> Option<PasteKey> {
    match key.code {
        KeyCode::Char(c) if key.kind != KeyEventKind::Release && types_text(key.modifiers) && chip_index(c).is_none() => Some(PasteKey::Text(c)),
        KeyCode::Enter if key.kind == KeyEventKind::Press && plain(key.modifiers) => Some(PasteKey::Break('\n')),
        KeyCode::Tab if key.kind == KeyEventKind::Press && key.modifiers.is_empty() => Some(PasteKey::Break('\t')),
        _ => None,
    }
}

/// The Ctrl+R history search (rule 13): the query typed so far and the history entry it matched.
#[derive(Debug, Default)]
struct Search {
    query: String,
    at: Option<usize>,
}

/// A line with its chips, as it was before it was sent.
#[derive(Debug)]
struct Draft {
    input: String,
    cursor: usize,
    chips: Vec<Chip>,
}

/// What a chip stands for (rule 11): pasted text, or the path of a pasted image (rule 14). `number` is what its label
/// reads, counted per kind from 1 in the draft, so text chips and image chips number apart.
#[derive(Clone, Debug)]
struct Chip {
    text: String,
    image: bool,
    number: usize,
    /// What the composer says of an image.
    facts: super::attachments::Facts,
}

/// What a paste becomes: `\r\n` and a lone `\r` are `\n`, and every control character but `\n` and Tab goes, as do
/// chip sentinels (nothing but a paste makes a chip).
fn clean_paste(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n").chars().filter(|c| matches!(c, '\n' | '\t') || !(c.is_control() || chip_index(*c).is_some() || *c == SHELL_BANG)).collect()
}

/// The word classes of rule 13: blanks, a chip (a word by itself), and every other character.
fn is_word_char(c: char) -> bool {
    !c.is_whitespace() && chip_index(c).is_none()
}

/// Modifiers that leave the key meaning "the plain key": Shift only changes the character.
fn plain(mods: KeyModifiers) -> bool {
    mods.difference(KeyModifiers::SHIFT).is_empty()
}

/// Ctrl+V (any case, Shift allowed), the paste key.
fn is_ctrl_v(key: KeyEvent) -> bool {
    key.modifiers.difference(KeyModifiers::SHIFT) == KeyModifiers::CONTROL && matches!(key.code, KeyCode::Char(c) if c.eq_ignore_ascii_case(&'v'))
}

/// Alt+V (any case, Shift allowed, never Ctrl: Ctrl+Alt is AltGr), the image paste of rule 14.
fn is_alt_v(key: KeyEvent) -> bool {
    key.modifiers.difference(KeyModifiers::SHIFT) == KeyModifiers::ALT && matches!(key.code, KeyCode::Char(c) if c.eq_ignore_ascii_case(&'v'))
}

/// Whether a `Char` with these modifiers is typed text (AltGr is reported as Ctrl+Alt).
fn types_text(mods: KeyModifiers) -> bool {
    let ctrl = mods.contains(KeyModifiers::CONTROL);
    let alt = mods.contains(KeyModifiers::ALT);
    ctrl == alt
}

/// Overwrites a `String`'s UTF-8 buffer with zeroes using volatile writes and clears it.
fn zero_string(s: &mut String) {
    // SAFETY: Writing zero bytes into the initialized buffer keeps valid UTF-8 and we clear immediately.
    unsafe {
        let bytes = s.as_mut_vec();
        for b in bytes.iter_mut() {
            std::ptr::write_volatile(b, 0);
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
        bytes.clear();
    }
}

impl State {
    pub(super) fn set_quote(&mut self, selected: &str) {
        let clean = super::last::sanitize_head(selected, QUOTE_LIMIT);
        let mut chars = clean.chars().filter(|&c| chip_index(c).is_none() && c != SHELL_BANG);
        let mut text: String = chars.by_ref().take(QUOTE_LIMIT).collect();
        if chars.next().is_some() {
            text.pop();
            text.push('…');
        }
        self.quote = (!text.trim().is_empty()).then_some(text);
    }

    /// Called only after the panel accepts a plain message, never on a raw Enter.
    pub(crate) fn accepted_message(&mut self, text: &str) {
        const HISTORY_LIMIT: usize = 100;
        self.history.push_back(text.to_owned());
        if self.history.len() > HISTORY_LIMIT {
            self.history.pop_front();
        }
        self.submitted = None;
    }

    /// The messages of the conversation the chat reopened with (oldest first), as if they had just been sent: Up goes
    /// back to what was written before this start too (rule 12). A line that would open a command is left out.
    pub(crate) fn remember_messages(&mut self, sent: &[String]) {
        for text in sent {
            let text: String = text.chars().filter(|&c| chip_index(c).is_none() && (c == '\n' || !c.is_control())).collect();
            if !text.trim().is_empty() && !text.starts_with('/') {
                self.accepted_message(&text);
            }
        }
    }

    /// The panel refused the message just sent (a turn running, no chat): the line comes back as it was, chips and
    /// cursor included (rule 11).
    pub(crate) fn restore_submitted(&mut self, text: &str) {
        match self.submitted.take() {
            Some(draft) => {
                self.input = draft.input;
                self.cursor = draft.cursor;
                self.chips = draft.chips;
            }
            None => {
                self.input = text.to_owned();
                self.cursor = self.input.len();
            }
        }
        self.edited();
    }

    /// Zeroizes retained draft, chip, undo, and paste buffers after a zero-leak cloud auth submit
    /// so verification codes or OAuth callback URLs never linger in TUI RAM or history.
    pub(crate) fn wipe_submitted(&mut self) {
        if let Some(mut draft) = self.submitted.take() {
            zero_string(&mut draft.input);
            for chip in &mut draft.chips {
                zero_string(&mut chip.text);
            }
        }
        if let Some(mut written) = self.sent_written.take() {
            zero_string(&mut written);
        }
        for (entry, _) in &mut self.undo {
            zero_string(entry);
        }
        self.undo.clear();
        for chip in &mut self.chips {
            zero_string(&mut chip.text);
        }
        self.chips.clear();
        for piece in &mut self.pasted {
            zero_string(piece);
        }
        self.pasted.clear();
        self.sent_images.clear();
    }

    /// The loop took a queued message back (rule 19): it is the line now, as it would have been sent (chips expanded),
    /// the cursor at its end, one undo step.
    pub(crate) fn take_back(&mut self, text: &str) {
        self.take_back_with_images(text, &[]);
    }

    /// `take_back` of a message with images: its `[Imagen #N]` markers, in order, are the chips of `images` again (rule 14),
    /// so sending it again sends them.
    pub(crate) fn take_back_with_images(&mut self, text: &str, images: &[String]) {
        self.checkpoint(false);
        let mut input = String::new();
        let mut rest = text;
        for (n, path) in images.iter().enumerate() {
            let marker = image_marker(n + 1);
            let (Some(at), Some(sentinel)) = (rest.find(&marker), chip_char(self.chips.len())) else { break };
            input.push_str(&rest[..at]);
            input.push(sentinel);
            let number = self.chips.iter().filter(|chip| chip.image).count() + 1;
            self.chips.push(Chip { text: path.clone(), image: true, number, facts: super::attachments::Facts::of(path) });
            rest = &rest[at + marker.len()..];
        }
        input.push_str(rest);
        self.input = input;
        self.cursor = self.input.len();
        self.history_at = None;
        self.history_draft = None;
        self.typing_run = false;
        self.edited();
    }

    /// The user chose «Otra respuesta» (a key, or the loop for a click on that button): what they type next is their
    /// answer, never a key of the question (2026-12-19: the «N» of «No envíes…» answered «no» to the card).
    pub(crate) fn writes_own_answer(&mut self) {
        self.own_answer = true;
    }

    /// Whether the user is writing their own answer to the selector that is open: since they chose «Otra respuesta»
    /// and until that selector closes, the message goes or they leave the input.
    fn writing_own_answer(&mut self) -> bool {
        self.own_answer &= self.question != Question::None || !self.choices.is_empty();
        self.own_answer
    }

    /// Rule 27: the form of AETHER's questions has the keys of the input.
    pub(crate) fn form_open(&self) -> bool {
        self.takes_paste_keys() && match self.form {
            FormKeys::Taken => true,
            FormKeys::Open => self.nothing_written(),
            FormKeys::Hidden | FormKeys::None => false,
        }
    }

    fn nothing_written(&self) -> bool { self.input.is_empty() && self.quote.is_none() && !self.command_mode }

    fn form_takes(&self, key: KeyEvent) -> bool {
        match key.code {
            KeyCode::Enter if key.modifiers.is_empty() && self.form == FormKeys::Hidden => self.takes_paste_keys() && self.nothing_written(),
            KeyCode::Enter | KeyCode::Esc | KeyCode::Up | KeyCode::Down | KeyCode::Left | KeyCode::Right | KeyCode::Backspace => key.modifiers.is_empty() && self.form_open(),
            KeyCode::Char(c) => types_text(key.modifiers) && chip_index(c).is_none() && self.form_open(),
            _ => false,
        }
    }

    /// Rule 18: lowercase `y` alone on an empty line answers AETHER's open question with «sí», `n` with «no», as typing
    /// the word and Enter would; a dangerous question takes only `n`. `None`: the character is typed, as a capital
    /// always is (it starts a sentence) and as every key is once the user chose to write their own answer.
    fn answer_key(&mut self, c: char, mods: KeyModifiers) -> Option<Action> {
        if self.quote.is_some() || !self.input.is_empty() || self.command_mode || !mods.is_empty() || self.writing_own_answer() {
            return None;
        }
        let answer = match (self.question, c) {
            (Question::Plain, 'y') => "sí",
            (Question::Plain | Question::Danger, 'n') => "no",
            _ => return None,
        };
        self.history_at = None;
        self.history_draft = None;
        self.typing_run = false;
        Some(Action::Submit(answer.to_owned()))
    }

    /// Rule 25: a digit alone on an empty line chooses that button of the chat's open selector (`1` is the first). A
    /// button that sends is `Submit` of its text, as typing it and Enter would; one that only focuses the input is
    /// `FocusInput` and types nothing. `None`: there is no such button, or it is not on screen, so the digit is typed.
    fn choice_key(&mut self, c: char, mods: KeyModifiers) -> Option<Action> {
        if self.quote.is_some() || !self.input.is_empty() || self.command_mode || !plain(mods) || self.writing_own_answer() {
            return None;
        }
        let button = c.to_digit(10).and_then(|digit| (digit as usize).checked_sub(1))?;
        let action = match self.choices.get(button)?.clone()? {
            Choice::Send(text) => Action::Submit(text),
            Choice::Focus => {
                self.own_answer = true;
                Action::FocusInput
            }
            Choice::Fill(text) => {
                self.fill(&text);
                Action::Redraw
            }
        };
        self.history_at = None;
        self.history_draft = None;
        self.typing_run = false;
        Some(action)
    }

    /// Rule 25 in navigation focus: the digit of a button of the chat's open selector that is on screen chooses it,
    /// whatever draft the input keeps. A button that sends is `Submit` and the user stays in the radar; one that only
    /// focuses the input takes them there, as `i` would. `None`: no such button on screen, so the key is the radar's.
    fn radar_choice(&mut self, code: KeyCode) -> Option<Action> {
        let KeyCode::Char(c) = code else { return None };
        let button = c.to_digit(10).and_then(|digit| (digit as usize).checked_sub(1))?;
        Some(match self.choices.get(button)?.clone()? {
            Choice::Send(text) => Action::Submit(text),
            Choice::Focus => {
                self.focus = Focus::Input;
                self.own_answer = true;
                Action::FocusInput
            }
            Choice::Fill(text) => {
                self.fill(&text);
                Action::Redraw
            }
        })
    }

    /// Ctrl+C (rule 2): quit on the second press, else the first thing it can do here.
    fn ctrl_c(&mut self) -> Action {
        if self.armed() {
            return Action::Quit;
        }
        if self.modal.is_some() || self.secret.is_some() {
            return self.arm_quit('C');
        }
        if self.search.take().is_some() {
            return Action::Redraw;
        }
        // The chat search closes and leaves the input as it was (rule 22).
        if self.find.take().is_some() {
            return Action::Redraw;
        }
        // The radar filter being typed is cleared, as a typed line is (rule 16).
        if self.filter_typing() {
            self.filter = None;
            return Action::Redraw;
        }
        // Only the chat composer shows the quote, not the slash or shell command editor.
        if super::wraps_draft(self) && self.quote.take().is_some() {
            return Action::Redraw;
        }
        if self.focus == Focus::Input && !self.input.is_empty() {
            self.checkpoint(false);
            self.input.clear();
            self.cursor = 0;
            self.edited();
            return Action::Redraw;
        }
        // A running `!` line (rule 24) is the user's own foreground job: it stops first.
        if self.shell {
            return Action::KillShell;
        }
        if self.busy {
            return Action::CancelTurn;
        }
        self.arm_quit('C')
    }

    fn armed(&self) -> bool {
        self.quit_armed.is_some_and(|(at, _)| self.now_ms.saturating_sub(at) <= QUIT_WINDOW_MS)
    }

    /// The first press arms the quit (now); a second one, Ctrl+C or Ctrl+D, within `QUIT_WINDOW_MS` quits.
    fn arm_quit(&mut self, key: char) -> Action {
        if self.armed() {
            return Action::Quit;
        }
        self.quit_armed = Some((self.now_ms, key));
        Action::QuitArmed
    }

    /// What the input bar says while the quit is armed (rule 2).
    pub(crate) fn quit_hint(&self) -> Option<&'static str> {
        self.quit_armed.map(|(_, key)| if key == 'D' { QUIT_HINT_D } else { QUIT_HINT })
    }

    /// The loop's tick: an armed quit older than `QUIT_WINDOW_MS` at `now` is dropped; true when the hint must go.
    pub(crate) fn expire_quit(&mut self, now: u64) -> bool {
        let expired = self.quit_armed.is_some_and(|(at, _)| now.saturating_sub(at) > QUIT_WINDOW_MS);
        if expired {
            self.quit_armed = None;
        }
        expired
    }

    /// The line with every chip expanded to the text it stands for: what Enter sends (rule 11).
    pub(crate) fn text(&self) -> String {
        self.expand(&self.input)
    }

    /// An image chip is the marker `[Imagen #N]` (rule 14), N counting the line's images from 1 in the order they stand
    /// (`images_in` lists their paths in that order), set apart by a space from a word that touches it.
    fn expand(&self, line: &str) -> String {
        let mut out = String::new();
        let mut chars = line.chars().peekable();
        let mut images = 0;
        while let Some(c) = chars.next() {
            let Some(i) = chip_index(c) else {
                // The typed `!` of a shell line (rule 24) is a `!`.
                out.push(if c == SHELL_BANG { '!' } else { c });
                continue;
            };
            match self.chips.get(i) {
                Some(chip) if chip.image => {
                    if out.chars().next_back().is_some_and(|before| !before.is_whitespace()) {
                        out.push(' ');
                    }
                    images += 1;
                    out.push_str(&image_marker(images));
                    if chars.peek().is_some_and(|after| !after.is_whitespace()) {
                        out.push(' ');
                    }
                }
                Some(chip) => out.push_str(&chip.text),
                None => {}
            }
        }
        out
    }

    /// The paths of the line's image chips, in the order they stand: the `[Imagen #N]` of `expand` is the Nth.
    fn images_in(&self, line: &str) -> Vec<String> {
        line.chars().filter_map(chip_index).filter_map(|i| self.chips.get(i)).filter(|chip| chip.image).map(|chip| chip.text.clone()).collect()
    }

    /// The paths of the images the message Enter just sent carries (rule 14), in the order of its `[Imagen #N]` markers;
    /// empty after any other line. The loop takes them with the message it hands the chat.
    pub(crate) fn take_images(&mut self) -> Vec<String> {
        std::mem::take(&mut self.sent_images)
    }

    /// What was typed of the message Enter just sent, without what was pasted or quoted in it: only that can order
    /// something for good. None when all of it was typed.
    pub(crate) fn take_written(&mut self) -> Option<String> { self.sent_written.take() }

    /// `line` without what was pasted in it, now or before it came back from the history or the queue, and without `quoted`.
    /// `text`: the whole message.
    fn written(&mut self, line: &str, text: &str, quoted: Option<&str>) -> Option<String> {
        const PASTED: usize = 20;
        let chip = |c: char| chip_index(c).and_then(|i| self.chips.get(i)).filter(|chip| !chip.image);
        let own = self.expand(&line.replace(|c| chip(c).is_some(), " "));
        let pieces: Vec<String> = line.chars().filter_map(chip).map(|chip| chip.text.as_str()).chain(quoted)
            .map(|piece| piece.trim().to_owned()).filter(|piece| !piece.is_empty()).collect();
        self.pasted.extend(pieces);
        while self.pasted.len() > PASTED { self.pasted.pop_front(); }
        let own = self.pasted.iter().fold(own, |own, piece| own.replace(piece.as_str(), " "));
        (quoted.is_some() || own != text).then_some(own)
    }

    /// What a chip's sentinel reads in the input bar (rules 11, 14); `None` for any other character.
    pub(crate) fn chip_label(&self, c: char) -> Option<String> {
        let chip = self.chips.get(chip_index(c)?)?;
        Some(if chip.image { format!("[Image #{}]", chip.number) } else { chip_label(chip.number, &chip.text) })
    }

    /// Expanded text of a chip sentinel `c` when copied from the composer; `image_index` counts image chips from 1.
    pub(crate) fn chip_copy(&self, c: char, image_index: &mut usize) -> Option<String> {
        let chip = self.chips.get(chip_index(c)?)?;
        Some(if chip.image {
            *image_index += 1;
            image_marker(*image_index)
        } else {
            chip.text.clone()
        })
    }

    /// Puts a new chip of `text` at the cursor; false when no sentinel is left for it.
    fn insert_chip(&mut self, text: String, image: bool) -> bool {
        let Some(sentinel) = self.new_chip(text, image) else { return false };
        self.insert(sentinel);
        true
    }

    /// A new chip of `text`, not yet in the line: its sentinel.
    fn new_chip(&mut self, text: String, image: bool) -> Option<char> {
        let sentinel = chip_char(self.chips.len())?;
        let number = self.chips.iter().filter(|chip| chip.image == image).count() + 1;
        let facts = if image { super::attachments::Facts::of(&text) } else { Default::default() };
        self.chips.push(Chip { text, image, number, facts });
        Some(sentinel)
    }

    /// The images of the line, in the order they stand: the number each one reads and what the composer says of it.
    pub(crate) fn attachments(&self) -> Vec<(usize, &super::attachments::Facts)> {
        self.input.chars().filter_map(chip_index).filter_map(|i| self.chips.get(i)).filter(|chip| chip.image).map(|chip| (chip.number, &chip.facts)).collect()
    }

    /// Takes the `nth` image (from 0) out of the line: one undo step.
    pub(crate) fn detach(&mut self, nth: usize) -> Action {
        let Some((at, c)) = self.input.char_indices().filter(|(_, c)| chip_index(*c).and_then(|i| self.chips.get(i)).is_some_and(|chip| chip.image)).nth(nth) else { return Action::None };
        self.checkpoint(false);
        self.input.remove(at);
        if self.cursor > at { self.cursor -= c.len_utf8(); }
        self.edited();
        Action::Redraw
    }

    /// Attaches the image files the message names by their whole path (rule 14), each one once in a draft: the chip goes
    /// right after the path, which stays as it was written. One undo step; as many as a message may carry.
    pub(crate) fn attach_written(&mut self) -> bool {
        if !self.writes_message() { return false; }
        let room = crate::aether::images::MAX_IMAGES.saturating_sub(self.attachments().len());
        let mut found = Vec::new();
        for (range, path) in super::attachments::written(&self.input) {
            if found.len() < room && !self.chips.iter().any(|chip| chip.image && chip.text == path) && !found.iter().any(|(_, _, seen)| *seen == path) {
                // A message taken from the history reads the marker its image had: the chip takes its place.
                found.push((range.end, marker_len(&self.input[range.end..]), path));
            }
        }
        if found.is_empty() { return false; }
        self.checkpoint(false);
        let (mut put, mut cut) = (0, 0);
        for (at, marker, path) in found {
            let Some(sentinel) = self.new_chip(path, true) else { break };
            let at = at + put - cut;
            self.input.replace_range(at..at + marker, sentinel.encode_utf8(&mut [0; 4]));
            if self.cursor >= at { self.cursor = self.cursor.max(at + marker) - marker + sentinel.len_utf8(); }
            (put, cut) = (put + sentinel.len_utf8(), cut + marker);
        }
        self.edited();
        true
    }

    /// Whether the input holds a message being written, not a command nor a shell line, whose paths are arguments.
    pub(crate) fn writes_message(&self) -> bool {
        self.takes_image() && self.focus == Focus::Input && !self.command_mode && !self.input.starts_with(['/', SHELL_BANG])
    }

    /// Whether a pasted image can become a chip now (rule 14): no modal, secret entry or history search is open. The
    /// loop asks before it saves the image, so nothing is written for a paste that would be dropped.
    pub(crate) fn takes_image(&self) -> bool {
        self.modal.is_none() && self.secret.is_none() && self.search.is_none() && self.find.is_none()
    }

    /// A pasted image saved at `path` (rule 14): an `[Image #N]` chip at the cursor, which Enter sends as the path. One
    /// undo step. Ignored outside input focus and wherever `takes_image` is false.
    pub(crate) fn paste_image(&mut self, path: &str) -> Action {
        if !self.takes_image() || self.focus != Focus::Input {
            return Action::None;
        }
        self.quit_armed = None;
        self.checkpoint(false);
        if self.insert_chip(path.to_owned(), true) { Action::Redraw } else { Action::None }
    }

    /// The lines of the input (rule 12): what the input bar grows with.
    pub(crate) fn input_lines(&self) -> usize {
        self.input.split('\n').count()
    }

    /// Whether the loop may read a run of queued text keys as one paste (rule 11): plain typing into the input, with no
    /// modal, secret entry or history search, which take their keys one by one.
    pub(crate) fn takes_paste_keys(&self) -> bool {
        self.focus == Focus::Input && self.modal.is_none() && self.secret.is_none() && self.search.is_none() && self.find.is_none()
    }

    /// The chat search (rule 22), while it is open: its query (empty until a character is typed).
    pub(crate) fn find_query(&self) -> Option<&str> {
        self.find.as_deref()
    }

    /// The Ctrl+R search (rule 13), while it is open: the query and the history entry it matched.
    pub(crate) fn search_view(&self) -> Option<(&str, Option<&str>)> {
        let search = self.search.as_ref()?;
        Some((&search.query, search.at.and_then(|at| self.history.get(at)).map(String::as_str)))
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
        self.typing_run = false;
        self.edited();
        Action::Redraw
    }

    /// The command preview (T21b, S28), when the input shows one: the line is a command (plain input starting with `/`, or
    /// command mode) and no modal, secret entry or Esc has hidden it. It only reads the line; it never changes it.
    pub(crate) fn preview(&self) -> Option<Preview> {
        if self.modal.is_some() || self.secret.is_some() || self.search.is_some() || self.find.is_some() || self.focus != Focus::Input {
            return None;
        }
        // An `@` word of a message (rule 23): its own Esc, so a later word of the line still shows its mentions.
        if !self.command_mode && !self.input.starts_with('/') {
            let (start, typed) = mention::word_at(&self.input, self.cursor)?;
            if self.mention_off == Some(start) {
                return None;
            }
            let items = mention::matching(&self.mentions, typed);
            let cursor = self.choice.min(items.len().checked_sub(1)?);
            return Some(Preview::Mentions { items, cursor });
        }
        if self.preview_off {
            return None;
        }
        let line = if self.command_mode { self.input.strip_prefix('/').unwrap_or(&self.input) } else { self.input.strip_prefix('/')? };
        let preview = commands::Preview::contextual(line, self.choice, &self.completion_context)
            .or_else(|| Preview::for_line_full(line, self.choice, &self.model_names, &self.effort_names, &self.own_commands));
        // Model/effort used to be a single, noninteractive hint. Reuse the contextual value path,
        // but leave a complete value (and its trailing space) executable exactly as typed.
        if let Some(Preview::Models(command, names)) = &preview {
            let end = line.find(char::is_whitespace)?;
            let start = line.len() - line[end..].trim_start().len();
            let typed = &line[start..];
            if !typed.ends_with(char::is_whitespace) && !names.iter().any(|name| name.eq_ignore_ascii_case(typed)) {
                let prefix = typed.to_lowercase();
                let items: Vec<commands::Value> = names.iter().filter(|name| name.to_lowercase().starts_with(&prefix))
                    .map(|name| commands::Value { insert: (*name).to_owned(), about: command.about.to_owned(), ..Default::default() }).collect();
                if !items.is_empty() {
                    return Some(Preview::Arguments { command, cursor: self.choice.min(items.len() - 1), items, start });
                }
            }
        }
        preview
    }

    pub(crate) fn set_completion_context(&mut self, context: commands::CompletionContext) {
        self.completion_context = context;
    }

    /// The user's own commands (terminal-manager S14), listed after the built-ins while a command word is typed.
    pub(crate) fn set_own_commands(&mut self, names: Vec<String>) {
        self.own_commands = names;
    }

    /// Whether a command line is being typed, so the loop reads the user's own commands for its preview then.
    pub(crate) fn wants_own_commands(&self) -> bool {
        self.focus == Focus::Input && (self.command_mode || self.input.starts_with('/'))
    }

    /// The command whose argument is being typed, in lower case; `None` while its own word is.
    pub(crate) fn argument_of(&self) -> Option<String> {
        let line = self.input.strip_prefix('/').unwrap_or(&self.input);
        line.find(char::is_whitespace).map(|end| line[..end].to_lowercase())
    }

    /// The newest line of the run-local history (`/prompt guardar`, terminal-manager S14): the last message the user
    /// sent, as it was sent (the typed `!` of a shell line as a plain `!`, rule 24).
    pub(crate) fn last_sent(&self) -> Option<String> {
        self.history.back().map(|line| shown(line))
    }

    /// `/prompt <nombre>` (terminal-manager S14): a saved prompt's text into the input at the cursor, to be edited and
    /// sent with Enter; nothing is sent. Cleaned like a paste (`\r\n` is `\n`, control characters and chip sentinels go),
    /// never a chip, one undo step, and the input takes the focus.
    pub(crate) fn fill(&mut self, text: &str) {
        let text = clean_paste(text);
        let text = text.trim_matches('\n');
        self.checkpoint(false);
        for c in text.chars() {
            self.insert(c);
        }
        self.typing_run = false;
        self.focus = Focus::Input;
        self.edited();
    }

    /// Everything an `@` word may complete to (rule 23), from the loop.
    pub(crate) fn set_mentions(&mut self, all: Arc<Vec<mention::Candidate>>) {
        self.mentions = all;
    }

    /// Whether the cursor ends an `@` word of a message, so the loop gathers the mentions only then (rule 23).
    pub(crate) fn wants_mentions(&self) -> bool {
        self.focus == Focus::Input && !self.command_mode && !self.input.starts_with('/') && mention::word_at(&self.input, self.cursor).is_some()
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
        let preview = self.preview();
        // A mention (rule 23) replaces only its `@` word, with a space after it; one undo step.
        if let Some(Preview::Mentions { items, .. }) = &preview {
            let (Some(mention), Some((start, _))) = (items.get(i), mention::word_at(&self.input, self.cursor)) else { return false };
            self.checkpoint(false);
            // A blank already after the word is the space: the cursor goes past it.
            let blank = self.input[self.cursor..].chars().next().filter(|c| c.is_whitespace()).map_or(0, char::len_utf8);
            let text = format!("@{}{}", mention.insert, if blank == 0 { " " } else { "" });
            self.input.replace_range(start..self.cursor, &text);
            self.cursor = start + text.len() + blank;
            self.choice = 0;
            self.typing_run = false;
            return true;
        }
        if let Some(Preview::Arguments { items, start, .. }) = &preview {
            let Some(value) = items.get(i) else { return false };
            let offset = usize::from(self.input.starts_with('/'));
            self.checkpoint(false);
            self.input.replace_range(start + offset.., &format!("{} ", value.insert));
            self.cursor = self.input.len();
            self.choice = 0;
            self.typing_run = false;
            return true;
        }
        let Some(Preview::List { items, own, .. }) = preview else { return false };
        let slash = if self.input.starts_with('/') { "/" } else { "" };
        // After the built-ins, the user's own commands (S14): they take what is typed after them, so a space follows.
        let Some(command) = items.get(i) else {
            let Some(name) = i.checked_sub(items.len()).and_then(|at| own.get(at)) else { return false };
            self.input = format!("{slash}{name} ");
            self.cursor = self.input.len();
            self.choice = 0;
            return true;
        };
        self.input = format!("{slash}{}{}", command.name, if command.takes_args { " " } else { "" });
        self.cursor = self.input.len();
        self.choice = 0;
        true
    }

    /// Whether Enter runs the typed command rather than filling a command or argument suggestion.
    fn word_is_command(&self) -> bool {
        let word = self.input.strip_prefix('/').unwrap_or(&self.input);
        if let Some(Preview::Arguments { items, start, .. }) = self.preview() {
            // An exact typed value is already complete. Keep the suggestions visible, but do not
            // intercept its submission as another completion (or replace it with a different row).
            let typed = word[start..].trim_end();
            // What only the running program knows never takes the place of what was typed (the start of a name, a
            // number, nothing at all) unless the user went to a row.
            return items.iter().any(|value| value.insert.eq_ignore_ascii_case(typed)) || (self.choice == 0 && items[0].live);
        }
        commands::find(word).is_some() || self.own_commands.iter().any(|name| name.eq_ignore_ascii_case(word))
    }

    /// Up/Down over the suggestions; true when the choice moved (it clamps at both ends, like the provider picker).
    fn choose(&mut self, dir: Dir) -> bool {
        let Some((rows, cursor)) = self.preview().and_then(|p| p.is_list().then(|| p.rows()).zip(p.chosen())) else { return false };
        let next = match dir {
            Dir::Up => cursor.saturating_sub(1),
            Dir::Down => (cursor + 1).min(rows - 1),
        };
        self.choice = next;
        next != cursor
    }

    /// The line changed: the choice starts over, an emptied line is a new one for the popup Esc hid, and an `@` word
    /// Esc hid shows its mentions again once it is edited (rule 23).
    fn edited(&mut self) {
        self.choice = 0;
        self.held = false;
        self.mention_off = None;
        if self.input.is_empty() {
            self.preview_off = false;
        }
    }

    pub(crate) fn handle(&mut self, key: KeyEvent) -> Action {
        if key.kind == KeyEventKind::Release {
            return Action::None;
        }
        // Rule 2: a held Ctrl+C or Ctrl+D repeats nothing, and neither disarms the quit it may have armed.
        if is_ctrl(key, 'c') {
            return if key.kind == KeyEventKind::Press { self.ctrl_c() } else { Action::None };
        }
        if is_ctrl(key, 'd') && self.input.is_empty() && self.modal.is_none() && self.secret.is_none() && self.search.is_none() && self.find.is_none() {
            return if key.kind == KeyEventKind::Press { self.arm_quit('D') } else { Action::None };
        }
        self.quit_armed = None;
        if key.kind == KeyEventKind::Repeat && !self.repeatable(key.code) {
            return Action::None;
        }
        match self.modal {
            // The help window scrolls and closes, and nothing else happens under it (rule 10).
            Some(Modal::Legend) => return self.help_key(key),
            Some(Modal::Provider | Modal::Effort | Modal::Choice) => return self.modal_key(key),
            None => {}
        }
        // F1 opens the help from any focus, before anything could take the key as typing (rule 10).
        if is_help_key(key) {
            return self.open_help();
        }
        // Ctrl+1 … Ctrl+9 jump to a hosted terminal from navigation and the input alike (rule 17).
        if let Some(n) = jump_key(key).filter(|_| self.secret.is_none()) {
            return Action::Jump(n);
        }
        // The radar filter being typed takes every key, before a detail window or the chat scroll (rule 16).
        if self.filter_typing() {
            return self.filter_key(key);
        }
        // The chat search takes every key while it is open, from either focus (rule 22).
        if self.find.is_some() && self.secret.is_none() {
            return self.find_key(key);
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
        if key.modifiers == KeyModifiers::CONTROL && matches!(key.code, KeyCode::Char('t' | 'T')) {
            return if key.kind == KeyEventKind::Press { Action::ToggleOrders } else { Action::None };
        }
        if key.modifiers == KeyModifiers::CONTROL && matches!(key.code, KeyCode::Char('p' | 'P')) {
            return if key.kind == KeyEventKind::Press { Action::ToggleDock } else { Action::None };
        }
        if self.form_takes(key) {
            return if self.burst_break { Action::None } else { Action::Form(key) };
        }
        // Only an empty, ordinary composer yields Left to its pinned activity. All
        // earlier owners (modal, search, filter, secret) keep their arrows.
        if self.merge_activity && self.focus == Focus::Input && self.input.is_empty()
            && !self.command_mode && self.search.is_none()
            && key.code == KeyCode::Left && key.modifiers.is_empty()
        {
            return if key.kind == KeyEventKind::Press { Action::ToggleMergeActivity } else { Action::None };
        }
        if self.focus == Focus::Input && self.search.is_none() && key.modifiers == KeyModifiers::ALT {
            match key.code {
                KeyCode::Char('r' | 'R') if key.kind == KeyEventKind::Press => return Action::DraftMergeAction,
                KeyCode::Char('s' | 'S') if !self.command_mode && key.kind == KeyEventKind::Press => return Action::NextDetail,
                KeyCode::Char('c' | 'C') if !self.command_mode && key.kind == KeyEventKind::Press => return Action::QuoteSelection,
                KeyCode::Char('o' | 'O') if !self.command_mode && key.kind == KeyEventKind::Press => return Action::ToggleDetail,
                _ => {}
            }
        }
        if self.focus == Focus::Input && self.search.is_none() && is_ctrl(key, 'o') {
            return if key.kind == KeyEventKind::Press { Action::ToggleToolDetail } else { Action::None };
        }
        match self.focus {
            Focus::Navigation => self.navigation_key(key),
            Focus::Input => self.input_key(key),
        }
    }

    /// A paste (bracketed, the clipboard on Ctrl+V or a right click, or the keys of a keystroke paste the loop read as one):
    /// a chip when it is long, else typed inline at the cursor with its line breaks (rule 11; the breaks at its ends go).
    /// One undo step. Ignored outside input focus, while a modal or the history search is open, and when nothing but
    /// line breaks and control characters is left. The secret entry takes it as before (`Secret::push_str`). The open
    /// chat search takes its first line into the query, from either focus (rule 22).
    pub(crate) fn paste(&mut self, text: &str) -> Action {
        if let Some(query) = self.find.as_mut().filter(|_| self.modal.is_none() && self.secret.is_none()) {
            self.quit_armed = None;
            let line: String = clean_paste(text).trim_matches('\n').split('\n').next().unwrap_or_default().chars().filter(|c| !c.is_control()).collect();
            query.push_str(&line);
            return if line.is_empty() { Action::None } else { Action::Redraw };
        }
        if self.modal.is_some() || self.focus != Focus::Input || self.search.is_some() {
            return Action::None;
        }
        // Typed text, as a key press would be (rule 2).
        self.quit_armed = None;
        if let Some(secret) = self.secret.as_mut() {
            let before = secret.bullets().len();
            secret.push_str(text);
            return if secret.bullets().len() != before { Action::Redraw } else { Action::None };
        }
        let text = clean_paste(text);
        let body = text.trim_matches('\n');
        if body.chars().all(|c| c == '\t' || c == '\n') {
            return Action::None;
        }
        self.checkpoint(false);
        if (body.split('\n').count() >= CHIP_LINES || body.chars().count() > CHIP_CHARS) && self.insert_chip(text.clone(), false) {
            return Action::Redraw;
        }
        for c in body.chars() {
            self.insert(c);
        }
        Action::Redraw
    }

    /// Closes the modal; the owner of the modal calls this once its choice is handled (T10).
    #[allow(dead_code)]
    pub(crate) fn close_modal(&mut self) {
        self.modal = None;
        self.modal_search = None;
    }

    /// The search typed in the open provider or effort modal (rule 3); `None` when nothing is being searched.
    pub(crate) fn modal_query(&self) -> Option<&str> {
        self.modal_search.as_deref()
    }

    /// Drops the modal's search: the loop calls it when the open picker has no list to search.
    pub(crate) fn end_modal_search(&mut self) {
        self.modal_search = None;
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
        let question = key.modifiers == KeyModifiers::ALT && self.secret.is_none() && self.search.is_none()
            && self.find.is_none() && !self.command_mode && key.kind == KeyEventKind::Press;
        match key.code {
            KeyCode::Char('k' | 'K') if question => Some(Scroll::PreviousQuestion),
            KeyCode::Char('j' | 'J') if question => Some(Scroll::NextQuestion),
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
        // A held key scrolls the help window, but never closes it nor opens it again (rule 10).
        if self.modal == Some(Modal::Legend) {
            return matches!(code, KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown | KeyCode::Tab | KeyCode::BackTab | KeyCode::Char('j' | 'k'));
        }
        if matches!(code, KeyCode::PageUp | KeyCode::PageDown | KeyCode::Up | KeyCode::Down) {
            return true;
        }
        // The radar filter, the chat search and a modal's search are typed like the input (rules 16, 22, 3).
        if self.filter_typing() || self.find.is_some() || (self.modal.is_some() && self.modal_search.is_some()) {
            return matches!(code, KeyCode::Char(_) | KeyCode::Backspace);
        }
        if self.modal.is_some() || self.focus == Focus::Navigation {
            matches!(code, KeyCode::Up | KeyCode::Down)
        } else {
            matches!(code, KeyCode::Char(_) | KeyCode::Backspace | KeyCode::Delete | KeyCode::Left | KeyCode::Right)
        }
    }

    /// Whether the radar filter is being typed (rule 16): it takes the keys of navigation focus.
    pub(crate) fn filter_typing(&self) -> bool {
        self.focus == Focus::Navigation && self.filter.as_ref().is_some_and(|filter| filter.typing)
    }

    /// The query the radar is filtered by (rule 16), while there is a filter (being typed or kept; empty while the first
    /// letter is awaited).
    pub(crate) fn filter_query(&self) -> Option<&str> {
        self.filter.as_ref().map(|filter| filter.query.as_str())
    }

    /// A key while the radar filter is typed (rule 16).
    fn filter_key(&mut self, key: KeyEvent) -> Action {
        let Some(filter) = self.filter.as_mut() else { return Action::None };
        if let KeyCode::Char(c) = key.code {
            if !types_text(key.modifiers) || chip_index(c).is_some() || c.is_control() {
                return Action::None;
            }
            filter.query.push(c);
            return Action::Redraw;
        }
        if !plain(key.modifiers) {
            return Action::None;
        }
        match key.code {
            KeyCode::Backspace => {
                if filter.query.pop().is_some() { Action::Redraw } else { Action::None }
            }
            KeyCode::Enter => {
                if filter.query.trim().is_empty() {
                    self.filter = None;
                } else {
                    filter.typing = false;
                }
                Action::Redraw
            }
            KeyCode::Esc => {
                self.filter = None;
                Action::Redraw
            }
            KeyCode::Down => Action::Move(Dir::Down),
            KeyCode::Up => Action::Move(Dir::Up),
            _ => Action::None,
        }
    }

    /// The help window at its top (rule 10).
    fn open_help(&mut self) -> Action {
        self.modal = Some(Modal::Legend);
        self.help_scroll = 0;
        self.doc = None;
        Action::OpenHelp
    }

    /// `doc` opens in the place of the help, at its top: the same keys scroll and close it, and Tab goes by sections.
    pub(crate) fn open_doc(&mut self, doc: super::handoff::Doc) {
        self.modal = Some(Modal::Legend);
        self.help_scroll = 0;
        self.help_bounds = (0, 1);
        (self.doc_sections, self.doc_at) = (Vec::new(), None);
        // Always read the request afresh, but keep its formatted page if nothing changed.
        if self.doc.as_ref() != Some(&doc) {
            self.doc = Some(doc);
        }
    }

    /// The document the open help window shows instead of the help; `None` for the help itself.
    pub(crate) fn doc(&self) -> Option<&super::handoff::Doc> {
        self.doc.as_ref().filter(|_| self.modal == Some(Modal::Legend))
    }

    /// The section of the open document the reader is in: the one they went to, else the one at the top of the view.
    pub(crate) fn doc_section(&self) -> usize {
        self.doc_at.unwrap_or_else(|| super::handoff::section_at(&self.doc_sections, self.help_scroll(), self.help_bounds.0))
    }

    /// Shows section `at` of the open document; true when that changed the sheet.
    pub(crate) fn go_to_section(&mut self, at: usize) -> bool {
        let Some(start) = self.doc_sections.get(at).copied() else { return false };
        let was = (self.doc_section(), self.help_scroll());
        self.help_scroll = start.min(self.help_bounds.0);
        self.doc_at = Some(at);
        (at, self.help_scroll) != was
    }

    /// The first row of the help window in view, never past `help_bounds` (a smaller screen since the last key).
    pub(crate) fn help_scroll(&self) -> usize {
        self.help_scroll.min(self.help_bounds.0)
    }

    /// Scrolls the help window by `rows` (positive: down), within `help_bounds`; true when the view moved.
    pub(crate) fn scroll_help(&mut self, rows: isize) -> bool {
        let at = self.help_scroll();
        self.help_scroll = at.saturating_add_signed(rows).min(self.help_bounds.0);
        if self.help_scroll != at {
            self.doc_at = None;
        }
        self.help_scroll != at
    }

    /// A key with the help window open (rule 10): the scroll keys move it, Esc, `q`, `?` and F1 close it, anything else
    /// does nothing. Repeats only reach here for the scroll keys (`repeatable`).
    fn help_key(&mut self, key: KeyEvent) -> Action {
        if is_help_key(key) {
            self.modal = None;
            return Action::CloseHelp;
        }
        if !plain(key.modifiers) {
            return Action::None;
        }
        if self.doc.is_some() && matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
            let back = key.code == KeyCode::BackTab || key.modifiers.contains(KeyModifiers::SHIFT);
            let here = self.doc_section();
            let to = if back { here.saturating_sub(1) } else { here + 1 };
            return if self.go_to_section(to) { Action::Redraw } else { Action::None };
        }
        let page = isize::try_from(self.help_bounds.1.max(1)).unwrap_or(isize::MAX);
        let rows = match key.code {
            KeyCode::Esc | KeyCode::Char('q' | '?') => {
                self.modal = None;
                return Action::CloseHelp;
            }
            KeyCode::Down | KeyCode::Char('j') => 1,
            KeyCode::Up | KeyCode::Char('k') => -1,
            KeyCode::PageDown => page,
            KeyCode::PageUp => -page,
            KeyCode::End => isize::MAX,
            KeyCode::Home => isize::MIN,
            _ => return Action::None,
        };
        if self.scroll_help(rows) { Action::Redraw } else { Action::None }
    }

    fn modal_key(&mut self, key: KeyEvent) -> Action {
        if let Some(search) = self.modal_search.as_mut() {
            if let KeyCode::Char(c) = key.code {
                if !types_text(key.modifiers) {
                    return Action::None;
                }
                search.push(c);
                return Action::Redraw;
            }
            if !plain(key.modifiers) {
                return Action::None;
            }
            return match key.code {
                KeyCode::Backspace => {
                    search.pop();
                    Action::Redraw
                }
                KeyCode::Esc => {
                    self.modal_search = None;
                    Action::Redraw
                }
                KeyCode::Down => Action::ModalMove(Dir::Down),
                KeyCode::Up => Action::ModalMove(Dir::Up),
                KeyCode::Enter => {
                    self.modal_search = None;
                    Action::ModalChoose
                }
                KeyCode::Right | KeyCode::Left => {
                    self.modal_search = None;
                    Action::ModalTab(key.code == KeyCode::Right)
                }
                // The filter and the search narrow together: the search stays open.
                KeyCode::Tab => Action::ModalGroup(true),
                KeyCode::BackTab => Action::ModalGroup(false),
                _ => Action::None,
            };
        }
        if !plain(key.modifiers) {
            return Action::None;
        }
        match key.code {
            KeyCode::Char('/') => {
                self.modal_search = Some(String::new());
                Action::Redraw
            }
            KeyCode::Down | KeyCode::Char('j') => Action::ModalMove(Dir::Down),
            KeyCode::Up | KeyCode::Char('k') => Action::ModalMove(Dir::Up),
            KeyCode::Right | KeyCode::Char('l') => Action::ModalTab(true),
            KeyCode::Left | KeyCode::Char('h') => Action::ModalTab(false),
            KeyCode::Char('m' | 'M') if self.modal == Some(Modal::Provider) => Action::ModalMode,
            KeyCode::Tab => Action::ModalGroup(true),
            KeyCode::BackTab => Action::ModalGroup(false),
            KeyCode::Enter => Action::ModalChoose,
            KeyCode::Esc | KeyCode::Char('q') => {
                self.modal = None;
                self.modal_search = None;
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
                self.secret_target = None;
                self.focus = Focus::Navigation;
                Action::LeaveInput
            }
            _ => Action::None,
        }
    }

    /// Hands the secret buffer over and ends the entry (the buffer is the caller's to wipe; dropping it does).
    pub(crate) fn take_secret(&mut self) -> Option<Secret> {
        self.secret_target = None;
        self.secret.take()
    }

    /// Hands both the target provider and the secret buffer over, ending the entry.
    pub(crate) fn take_secret_with_target(&mut self) -> Option<(SecretTarget, Secret)> {
        let target = self.secret_target.take().unwrap_or(SecretTarget::DeepSeek);
        self.secret.take().map(|secret| (target, secret))
    }

    /// Leaves the secret entry without a submit, wiping the buffer.
    pub(crate) fn cancel_secret(&mut self) {
        self.secret = None;
        self.secret_target = None;
    }

    /// Whether plain Up/Down scroll the chat in navigation focus (rule 6).
    pub(crate) fn reads_chat(&self) -> bool {
        self.reading && self.chat_scrolls && self.focus == Focus::Navigation
    }

    fn navigation_key(&mut self, key: KeyEvent) -> Action {
        // Ctrl+F searches the conversation from the radar too (rule 22).
        if is_ctrl(key, 'f') && !key.modifiers.contains(KeyModifiers::ALT) {
            return self.open_find();
        }
        if !plain(key.modifiers) {
            return Action::None;
        }
        // Rule 18 from the radar too: an open question is answered where the user is, not only in input focus. Only the
        // lowercase letters (`Y` still copies code) and only with no detail window open; while the question waits, `y`
        // and `n` mean its answer here instead of «copy the reply» and «new terminal».
        if !self.window && !key.modifiers.contains(KeyModifiers::SHIFT) {
            let answer = match (self.question, key.code) {
                (Question::Plain, KeyCode::Char('y')) => Some("sí"),
                (Question::Plain | Question::Danger, KeyCode::Char('n')) => Some("no"),
                _ => None,
            };
            if let Some(answer) = answer {
                return Action::Submit(answer.to_owned());
            }
            // Rule 25 from the radar too: the digit of a button the chat shows chooses it, before rule 9's windows.
            if let Some(action) = self.radar_choice(key.code) {
                return action;
            }
        }
        // Just out of the input, Up/Down go on with the conversation (rule 6); a key of the radar takes them back to it.
        match key.code {
            KeyCode::Up if self.reads_chat() => return Action::ChatScroll(Scroll::LineUp),
            KeyCode::Down if self.reads_chat() => return Action::ChatScroll(Scroll::LineDown),
            KeyCode::Char('j' | 'k' | 'f' | '<' | '>' | ' ') | KeyCode::Enter | KeyCode::Tab | KeyCode::Esc => self.reading = false,
            _ => {}
        }
        match key.code {
            KeyCode::Char('q') => Action::Quit,
            // «Riel · Órbita»: `o` and `O` alike, with or without Shift, open the detail of the selected agent; its
            // terminal is Enter's there (`Action::Select`, which the loop turns into `OpenTerminal` on an agent).
            KeyCode::Char('o' | 'O') if super::interface::rail() => Action::Window(Win::Overview),
            KeyCode::Char('o') => Action::OpenTerminal,
            KeyCode::Char('O') => Action::OpenRawTerminal,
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
            // Copy without the mouse (rule 15); some hosts report Shift+y as a lowercase `y` with Shift.
            KeyCode::Char('Y') => Action::CopyCode,
            KeyCode::Char('y') if key.modifiers.contains(KeyModifiers::SHIFT) => Action::CopyCode,
            KeyCode::Char('y') => Action::CopyReply,
            // `!` and `?` (rule 10) belong to the radar: with a detail window on screen they do nothing.
            KeyCode::Char('!') if !self.window => Action::OpenInbox,
            KeyCode::Char('c') if !self.window => Action::OpenChanges,
            KeyCode::Char('?') if !self.window => self.open_help(),
            // The radar filter (rule 16): `f` types it, Esc clears a kept one.
            KeyCode::Char('f') if !self.window => {
                let query = self.filter.take().map(|filter| filter.query).unwrap_or_default();
                self.filter = Some(Filter { query, typing: true });
                Action::Redraw
            }
            KeyCode::Esc if self.filter.is_some() => {
                self.filter = None;
                Action::Redraw
            }
            // «Riel · Órbita»: Esc closes the detail `o` left on its overview (nothing changes when it is not open).
            KeyCode::Esc if super::interface::rail() => Action::Window(Win::Back),
            // Managing the selected terminal (rule 21): radar keys, like `f`; some hosts report Shift+r as `r` with Shift.
            KeyCode::Char('n') if !self.window => Action::Manage(Manage::New),
            KeyCode::Char('x') if !self.window => Action::Manage(Manage::Close),
            KeyCode::Char('R') if !self.window => Action::Manage(Manage::Restart),
            KeyCode::Char('r') if !self.window && key.modifiers.contains(KeyModifiers::SHIFT) => Action::Manage(Manage::Restart),
            KeyCode::Char('r') if !self.window => Action::Manage(Manage::Rename),
            KeyCode::Char('D') if !self.window => Action::Manage(Manage::ClearRadar),
            KeyCode::Char('d') if !self.window && key.modifiers.contains(KeyModifiers::SHIFT) => Action::Manage(Manage::ClearRadar),
            KeyCode::Char('d') if !self.window => Action::Manage(Manage::Remove),
            KeyCode::Char('h') if !self.window => Action::Manage(Manage::Handoff),
            // The next or previous hosted terminal (rule 17).
            KeyCode::Char('>') => Action::CycleTerminal(Dir::Down),
            KeyCode::Char('<') => Action::CycleTerminal(Dir::Up),
            KeyCode::Char(prefix @ ('/' | ':')) => {
                self.stash = std::mem::take(&mut self.input);
                self.cursor = 0;
                self.undo.clear();
                self.typing_run = false;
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
        if self.search.is_some() {
            return self.search_key(key);
        }
        if self.is_line_break(key) {
            return self.line_break();
        }
        if let Some(action) = self.edit_key(key) {
            return action;
        }
        if let KeyCode::Char(c) = key.code {
            if !types_text(key.modifiers) {
                return if is_ctrl_v(key) {
                    Action::PasteClipboard
                } else if is_alt_v(key) {
                    Action::PasteImage
                } else {
                    Action::None
                };
            }
            if chip_index(c).is_some() || c == SHELL_BANG {
                return Action::None;
            }
            if let Some(answer) = self.answer_key(c, key.modifiers) {
                return answer;
            }
            if let Some(choice) = self.choice_key(c, key.modifiers) {
                return choice;
            }
            self.checkpoint(true);
            // A `!` typed first on a message line is the typed `!` of a shell line (rule 24).
            let typed_bang = c == '!' && self.cursor == 0 && !self.command_mode;
            self.insert(if typed_bang { SHELL_BANG } else { c });
            if c == ' ' { self.attach_written(); }
            return Action::Redraw;
        }
        if !plain(key.modifiers) {
            return Action::None;
        }
        // The command preview (T21b) takes Up/Down/Tab/Esc while it is shown; every other key keeps its meaning.
        if let Some(preview) = self.preview() {
            let list = preview.is_list();
            let mentions = matches!(preview, Preview::Mentions { .. });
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
                // (or with no list) it falls through and runs the line. On an `@` word it always completes (rule 23): the
                // next Enter sends.
                KeyCode::Enter if list && (mentions || !self.word_is_command()) => {
                    let at = self.choice;
                    return if self.complete(at) { Action::Redraw } else { Action::None };
                }
                KeyCode::Esc if mentions => {
                    self.mention_off = mention::word_at(&self.input, self.cursor).map(|(start, _)| start);
                    return Action::Redraw;
                }
                KeyCode::Esc => {
                    self.preview_off = true;
                    return Action::Redraw;
                }
                _ => {}
            }
        }
        match key.code {
            // Tab on an empty input copies the suggested reply into it (rule 26): a draft, never sent.
            KeyCode::Tab if self.input.is_empty() && !self.command_mode => match self.ghost.clone() {
                Some(text) => {
                    self.fill(&text);
                    Action::Redraw
                }
                None => Action::None,
            },
            KeyCode::Esc => {
                // A plain draft is kept for the next time; a half-typed command is dropped.
                self.end_command_mode();
                self.edited();
                self.preview_off = false;
                self.focus = Focus::Navigation;
                self.reading = true;
                // Back in the radar the question's keys answer it again (rule 18).
                self.own_answer = false;
                Action::LeaveInput
            }
            // The newest queued message back into an empty input (rule 19).
            KeyCode::Up if self.input.is_empty() && self.queued > 0 && !self.command_mode => Action::Unqueue,
            // Between the lines first; the history only from the first or the last line (rule 12).
            KeyCode::Up => self.line_step(Dir::Up).unwrap_or_else(|| self.history_step(Dir::Up)),
            KeyCode::Down => self.line_step(Dir::Down).unwrap_or_else(|| self.history_step(Dir::Down)),
            // `\` then Enter: the backslash becomes the line break (rule 12).
            // Not on a `!` line, where a path may end in `\` (rule 24).
            KeyCode::Enter if self.input[..self.cursor].ends_with('\\') && !self.input.starts_with(SHELL_BANG) => {
                self.checkpoint(false);
                self.cursor -= 1;
                self.input.remove(self.cursor);
                self.insert('\n');
                Action::Redraw
            }
            KeyCode::Enter => self.submit(),
            KeyCode::Backspace => self.prev_boundary().map_or(Action::None, |at| self.delete(at, self.cursor)),
            KeyCode::Delete => self.next_boundary().map_or(Action::None, |to| self.delete(self.cursor, to)),
            KeyCode::Left => self.move_to(self.prev_boundary()),
            KeyCode::Right => self.move_to(self.next_boundary()),
            KeyCode::Home => self.move_to(Some(self.line_start())),
            KeyCode::End => self.move_to(Some(self.line_end())),
            _ => Action::None,
        }
    }

    /// Shift+Enter, Alt+Enter and Ctrl+J (rule 12). Ctrl+Alt+J is AltGr typing a `j`, never a line break.
    fn is_line_break(&self, key: KeyEvent) -> bool {
        let (ctrl, alt) = (key.modifiers.contains(KeyModifiers::CONTROL), key.modifiers.contains(KeyModifiers::ALT));
        match key.code {
            KeyCode::Enter => !ctrl && (alt || key.modifiers.contains(KeyModifiers::SHIFT)),
            KeyCode::Char(c) => ctrl && !alt && c.eq_ignore_ascii_case(&'j'),
            _ => false,
        }
    }

    fn line_break(&mut self) -> Action {
        self.checkpoint(false);
        self.insert('\n');
        Action::Redraw
    }

    /// The readline keys of rule 13: Ctrl or Alt (never both: that is AltGr) with a letter, an arrow or Backspace.
    fn edit_key(&mut self, key: KeyEvent) -> Option<Action> {
        let (ctrl, alt) = (key.modifiers.contains(KeyModifiers::CONTROL), key.modifiers.contains(KeyModifiers::ALT));
        if ctrl == alt {
            return None;
        }
        let letter = match key.code {
            KeyCode::Char(c) => Some(c.to_ascii_lowercase()),
            _ => None,
        };
        Some(match (key.code, letter) {
            (_, Some('a')) if ctrl => self.move_to(Some(self.line_start())),
            (_, Some('e')) if ctrl => self.move_to(Some(self.line_end())),
            (_, Some('w')) if ctrl => self.delete(self.word_left(), self.cursor),
            (KeyCode::Backspace, _) if alt => self.delete(self.word_left(), self.cursor),
            (_, Some('u')) if ctrl => self.kill_to_line_start(),
            (_, Some('k')) if ctrl => self.kill_to_line_end(),
            (KeyCode::Left, _) => self.move_to(Some(self.word_left())),
            (KeyCode::Right, _) => self.move_to(Some(self.word_right())),
            (_, Some('b')) if alt => self.move_to(Some(self.word_left())),
            (_, Some('f')) if alt => self.move_to(Some(self.word_right())),
            (_, Some('z')) if ctrl => self.undo_step(),
            (_, Some('r')) if ctrl && !self.command_mode => {
                self.search = Some(Search::default());
                self.typing_run = false;
                Action::Redraw
            }
            // The chat search (rule 22): the line stays exactly as it is.
            (_, Some('f')) if ctrl && !self.command_mode => self.open_find(),
            // Exactly `/clear`: the loop hands it to the panel like the typed command.
            (_, Some('l')) if ctrl => Action::Command("clear".to_owned()),
            _ => return None,
        })
    }

    /// The keys of the open history search (rule 13). Everything else does nothing while it is open.
    fn search_key(&mut self, key: KeyEvent) -> Action {
        let Some(search) = self.search.as_mut() else { return Action::None };
        let ctrl_r = key.modifiers.contains(KeyModifiers::CONTROL)
            && !key.modifiers.contains(KeyModifiers::ALT)
            && matches!(key.code, KeyCode::Char(c) if c.eq_ignore_ascii_case(&'r'));
        if ctrl_r {
            let before = search.at;
            if let Some(at) = before {
                search.at = Self::find(&self.history, &search.query, at).or(before);
            }
            return if search.at != before { Action::Redraw } else { Action::None };
        }
        match key.code {
            KeyCode::Char(c) if types_text(key.modifiers) && chip_index(c).is_none() => {
                search.query.push(c);
                search.at = Self::find(&self.history, &search.query, self.history.len());
                Action::Redraw
            }
            KeyCode::Backspace if plain(key.modifiers) && search.query.pop().is_some() => {
                search.at = Self::find(&self.history, &search.query, self.history.len());
                Action::Redraw
            }
            KeyCode::Enter | KeyCode::Right if plain(key.modifiers) => {
                let found = search.at.and_then(|at| self.history.get(at)).cloned();
                self.search = None;
                if let Some(text) = found {
                    self.checkpoint(false);
                    self.input = text;
                    self.cursor = self.input.len();
                    self.edited();
                }
                Action::Redraw
            }
            KeyCode::Esc if plain(key.modifiers) => {
                self.search = None;
                Action::Redraw
            }
            _ => Action::None,
        }
    }

    /// Ctrl+F (rule 22): the chat search opens with an empty query; nothing else changes.
    fn open_find(&mut self) -> Action {
        self.find = Some(String::new());
        self.typing_run = false;
        Action::Redraw
    }

    /// A key while the chat search is open (rule 22). The input is never touched.
    fn find_key(&mut self, key: KeyEvent) -> Action {
        if let Some(scroll) = self.scroll_key(key) {
            return Action::ChatScroll(scroll);
        }
        if key.modifiers == KeyModifiers::CONTROL && matches!(key.code, KeyCode::Char('x' | 'X')) {
            return Action::CancelTurn;
        }
        let Some(query) = self.find.as_mut() else { return Action::None };
        if let KeyCode::Char(c) = key.code {
            if !types_text(key.modifiers) || chip_index(c).is_some() || c.is_control() {
                return Action::None;
            }
            query.push(c);
            return Action::Redraw;
        }
        if !plain(key.modifiers) {
            return Action::None;
        }
        match key.code {
            KeyCode::Backspace => {
                if query.pop().is_some() { Action::Redraw } else { Action::None }
            }
            KeyCode::Enter if key.modifiers.contains(KeyModifiers::SHIFT) => Action::FindStep(Dir::Down),
            KeyCode::Enter | KeyCode::Up => Action::FindStep(Dir::Up),
            KeyCode::Down => Action::FindStep(Dir::Down),
            KeyCode::Esc => {
                self.find = None;
                Action::Redraw
            }
            _ => Action::None,
        }
    }

    /// The newest history entry before `before` that contains `query`, ignoring case. An empty query matches nothing.
    fn find(history: &std::collections::VecDeque<String>, query: &str, before: usize) -> Option<usize> {
        if query.is_empty() {
            return None;
        }
        let query = query.to_lowercase();
        (0..before.min(history.len())).rev().find(|&i| shown(&history[i]).to_lowercase().contains(&query))
    }

    /// Takes a snapshot of the line before an edit (rule 13). A typed character after another typed one is part of the
    /// same step.
    fn checkpoint(&mut self, typing: bool) {
        if !(typing && self.typing_run) {
            self.undo.push((self.input.clone(), self.cursor));
            if self.undo.len() > UNDO_LIMIT {
                self.undo.remove(0);
            }
        }
        self.typing_run = typing;
        self.held = false;
    }

    /// Ctrl+Z: the line as it was before the last edit.
    fn undo_step(&mut self) -> Action {
        let Some((input, cursor)) = self.undo.pop() else { return Action::None };
        self.input = input;
        self.cursor = cursor;
        self.typing_run = false;
        self.edited();
        Action::Redraw
    }

    /// Removes `from..to` (byte offsets on char boundaries) as one undo step and leaves the cursor at `from`.
    fn delete(&mut self, from: usize, to: usize) -> Action {
        if from >= to {
            return Action::None;
        }
        self.checkpoint(false);
        self.input.drain(from..to);
        self.cursor = from;
        self.edited();
        Action::Redraw
    }

    /// Ctrl+U: up to the start of the line, or the line break before it when the cursor is already there.
    fn kill_to_line_start(&mut self) -> Action {
        let start = self.line_start();
        self.delete(if start == self.cursor { start.saturating_sub(1) } else { start }, self.cursor)
    }

    /// Ctrl+K: up to the end of the line, or the line break after it when the cursor is already there.
    fn kill_to_line_end(&mut self) -> Action {
        let end = self.line_end();
        self.delete(self.cursor, if end == self.cursor && end < self.input.len() { end + 1 } else { end })
    }

    fn line_start(&self) -> usize {
        self.input[..self.cursor].rfind('\n').map_or(0, |i| i + 1)
    }

    fn line_end(&self) -> usize {
        self.input[self.cursor..].find('\n').map_or(self.input.len(), |i| self.cursor + i)
    }

    /// The start of the word before the cursor (rule 13): blanks are skipped, then one chip or one run of other characters.
    fn word_left(&self) -> usize {
        let mut chars = self.input[..self.cursor].char_indices().rev().skip_while(|(_, c)| c.is_whitespace()).peekable();
        match chars.next() {
            Some((at, c)) if !is_word_char(c) => at,
            Some((mut at, _)) => {
                while let Some((i, _)) = chars.next_if(|(_, c)| is_word_char(*c)) {
                    at = i;
                }
                at
            }
            None => 0,
        }
    }

    /// The end of the word after the cursor: blanks are skipped, then one chip or one run of other characters.
    fn word_right(&self) -> usize {
        let rest = &self.input[self.cursor..];
        let mut chars = rest.char_indices().skip_while(|(_, c)| c.is_whitespace()).peekable();
        let end = match chars.next() {
            Some((at, c)) if !is_word_char(c) => at + c.len_utf8(),
            Some((at, c)) => {
                let mut end = at + c.len_utf8();
                while let Some((i, c)) = chars.next_if(|(_, c)| is_word_char(*c)) {
                    end = i + c.len_utf8();
                }
                end
            }
            None => rest.len(),
        };
        self.cursor + end
    }

    /// Up/Down inside a multiline input (rule 12): the same column of the line above or below, or `None` on the first
    /// (Up) or the last (Down) line, where the history takes the key.
    fn line_step(&mut self, dir: Dir) -> Option<Action> {
        let start = self.line_start();
        let column = self.input[start..self.cursor].chars().count();
        let (from, to) = match dir {
            Dir::Up => {
                let end = start.checked_sub(1)?;
                (self.input[..end].rfind('\n').map_or(0, |i| i + 1), end)
            }
            Dir::Down => {
                let end = self.line_end();
                if end == self.input.len() {
                    return None;
                }
                let next = end + 1;
                (next, self.input[next..].find('\n').map_or(self.input.len(), |i| next + i))
            }
        };
        let at = self.input[from..to].char_indices().nth(column).map_or(to, |(i, _)| from + i);
        Some(self.move_to(Some(at)))
    }

    /// Enter: blank text sends nothing. Otherwise the input is cleared and focus stays in the input;
    /// a command ends command mode (the next Enter is a plain submit) and brings the draft back.
    /// A plain line that starts with `/` is a command too (`/provider`), without the slash; a bare `/` sends nothing.
    /// Chips go out expanded (rule 11); a sent plain message also starts the next draft's chips and undo over. A line
    /// that starts with a typed `!` is a shell line (rule 24), and a `!` line that cannot run is refused before anything
    /// of the input changes.
    fn submit(&mut self) -> Action {
        // A paste the terminal typed as keys ends with its own Enter: a `!` line waits for the user's (final verifier B1).
        if self.burst_break && !self.command_mode && self.input.starts_with(SHELL_BANG) {
            return Action::None;
        }
        if let Some(why) = self.shell_refusal() {
            return Action::ShellRefused(why);
        }
        // An image attached by this very Enter, or by the paste this Enter was the end of, has not been seen with who reads
        // it: the next Enter sends it.
        let unseen = self.attach_written() || self.burst_break && self.writes_message() && !self.attachments().is_empty();
        if unseen && self.eyes.as_ref().is_some_and(|eyes| eyes.sight != crate::assistant::vision::Sight::Yes) {
            self.held = true;
            return Action::Redraw;
        }
        let text = self.text();
        self.sent_images.clear();
        self.sent_written = None;
        let line = std::mem::take(&mut self.input);
        let cursor = std::mem::take(&mut self.cursor);
        self.typing_run = false;
        self.edited();
        if !self.command_mode && line.starts_with(SHELL_BANG) {
            self.history_at = None;
            self.history_draft = None;
            let command = text.strip_prefix('!').unwrap_or(&text).trim().to_owned();
            self.submitted = Some(Draft { input: line, cursor, chips: std::mem::take(&mut self.chips) });
            self.undo.clear();
            return Action::Shell(command);
        }
        if self.command_mode {
            self.end_command_mode();
            // `/` then `/provider` is still `provider`.
            let command = text.strip_prefix('/').unwrap_or(&text);
            return if command.trim().is_empty() { Action::None } else { self.command(command) };
        }
        // The line an installer of a machine ends with is a command, however the terminal cut it when it was copied.
        if let Some(line) = crate::aether::compute::vm::pasted(&text) {
            return self.command(&format!("equipos conectar {line}"));
        }
        // The line as typed decides (rule 5): a chip whose text starts with `/` is still a message.
        match text.strip_prefix('/').filter(|_| line.starts_with('/')) {
            Some(command) if command.trim().is_empty() => Action::None,
            Some(command) => self.command(command),
            None => {
                // Only plain-message submission starts a fresh draft, even when refused.
                // Commands must preserve the history position and parked draft/cursor.
                self.history_at = None;
                self.history_draft = None;
                // The answer the user chose to write went: the next question's keys are its own again.
                self.own_answer = false;
                if text.trim().is_empty() {
                    return Action::None;
                }
                self.sent_images = self.images_in(&line);
                let quoted = self.quote.as_ref().map(|quote| format!("> {}", quote.replace('\n', "\n> ")));
                self.sent_written = self.written(&line, &text, quoted.as_deref());
                self.submitted = Some(Draft { input: line, cursor, chips: std::mem::take(&mut self.chips) });
                self.undo.clear();
                match quoted {
                    Some(quoted) => Action::SubmitQuoted(format!("{quoted}\n\n{text}")),
                    None => Action::Submit(text),
                }
            },
        }
    }

    /// Why Enter may not run this `!` line (rule 24): nothing after the typed `!`, a line break or a chip in it, or a
    /// first `!` that was not typed. `None` for any other line, a command line included.
    fn shell_refusal(&self) -> Option<&'static str> {
        if self.command_mode {
            return None;
        }
        if self.input.starts_with('!') {
            return Some(SHELL_NOT_TYPED);
        }
        let rest = self.input.strip_prefix(SHELL_BANG)?;
        if rest.chars().any(|c| chip_index(c).is_some()) {
            Some(SHELL_CHIP)
        } else if rest.contains('\n') {
            Some(SHELL_LINES)
        } else if rest.trim().is_empty() {
            Some(SHELL_EMPTY)
        } else {
            None
        }
    }

    /// The panel runs the `!` line just sent (rule 24): it goes into the history like any line, raw, so Up and Ctrl+R
    /// bring back its typed `!`.
    pub(crate) fn accepted_shell(&mut self) {
        const HISTORY_LIMIT: usize = 100;
        if let Some(draft) = self.submitted.take() {
            self.history.push_back(draft.input);
            if self.history.len() > HISTORY_LIMIT {
                self.history.pop_front();
            }
        }
        self.chips.clear();
    }

    /// A command line. `key` (T10b) never becomes an `Action::Command`: `key deepseek` starts the secret entry and any
    /// other `key ...` is refused, so a key typed after the command is dropped here instead of travelling. A bare
    /// `keys` opens the help window here too. A bare command with a selector (`/theme`, `/key`, `/roots`…) opens it.
    fn command(&mut self, command: &str) -> Action {
        // A bare alias only: keep the existing /mo completion and any user-defined /models command.
        if command.trim() == "models" && !self.own_commands.iter().any(|name| name == "models") {
            return Action::Command("model".into());
        }
        let mut words = command.split_whitespace();
        if let Some(word) = words.next().filter(|w| commands::choices::has_selector(w)).filter(|_| words.next().is_none()) {
            return Action::OpenChoice(word.to_lowercase());
        }
        self.command_line(command)
    }

    /// Enter on a row of a command's selector that runs its line: the line goes exactly where the same line typed goes
    /// (`key deepseek` starts the secret entry, `theme claro` travels as a command), but a bare command never reopens
    /// the selector it came from: the row «lista» or «estado» of a selector is that command's bare form.
    pub(crate) fn run_choice(&mut self, line: &str) -> Action {
        self.close_modal();
        self.focus = Focus::Input;
        self.command_line(line)
    }

    /// A row of a selector to be finished by hand: its line, a space after it, in the input (focused, the cursor at its
    /// end), as a typed `/` line that Enter runs.
    pub(crate) fn type_choice(&mut self, line: &str) {
        self.close_modal();
        self.end_command_mode();
        self.take_back(&format!("/{} ", line.trim()));
        self.focus = Focus::Input;
    }

    /// Whether the secret entry is open with nothing typed in it yet.
    pub(crate) fn secret_is_empty(&self) -> bool {
        self.secret.as_ref().is_some_and(Secret::is_empty)
    }

    /// `command` without the selector of a bare command.
    fn command_line(&mut self, command: &str) -> Action {
        let mut words = command.split_whitespace();
        let word = words.next();
        if word.is_some_and(|w| w.eq_ignore_ascii_case(commands::KEY)) {
            let name = words.next();
            return if let Some(target) = name.and_then(SecretTarget::from_arg).filter(|_| words.next().is_none()) {
                self.secret = Some(Secret::default());
                self.secret_target = Some(target);
                Action::SecretStart
            } else {
                Action::KeyRefused
            };
        }
        if word.is_some_and(|w| w.eq_ignore_ascii_case("codigo") || w.to_lowercase() == "código") {
            self.wipe_submitted();
            return if words.next().is_none() {
                self.secret = Some(Secret::default());
                self.secret_target = Some(SecretTarget::CloudAuth);
                Action::SecretStart
            } else {
                Action::ShellRefused("Usa /codigo sin argumentos para pegar el código en el campo oculto (no se guardó ni se envió lo que escribiste).")
            };
        }
        // `/keys` alone (terminal-manager S10, S12) is `?` and F1: the help window (rule 10). With anything after it, it
        // goes on as a command and the chat answers with its usage.
        if word.is_some_and(|w| w.eq_ignore_ascii_case(commands::KEYS)) && words.next().is_none() {
            return self.open_help();
        }
        Action::Command(command.to_owned())
    }

    /// The undo steps of a command line never reach the draft it parked, nor the other way round.
    fn end_command_mode(&mut self) {
        if self.command_mode {
            self.command_mode = false;
            self.input = std::mem::take(&mut self.stash);
            self.cursor = self.input.len();
            self.undo.clear();
            self.typing_run = false;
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

    /// A cursor move; typing after it starts a new undo step.
    fn move_to(&mut self, to: Option<usize>) -> Action {
        match to {
            Some(at) if at != self.cursor => {
                self.cursor = at;
                self.typing_run = false;
                Action::Redraw
            }
            _ => Action::None,
        }
    }

    /// Moves the cursor to byte offset `at` (clamped to a valid UTF-8 char boundary in `input`).
    /// Returns `true` when the cursor changed.
    pub(crate) fn set_cursor(&mut self, at: usize) -> bool {
        let mut at = at.min(self.input.len());
        while at > 0 && !self.input.is_char_boundary(at) {
            at -= 1;
        }
        if at == self.cursor {
            return false;
        }
        self.cursor = at;
        self.typing_run = false;
        true
    }
}

#[cfg(test)]
mod registry_pins {
    use super::SecretTarget as T;

    #[test]
    fn the_key_command_targets_resolve_as_before() {
        for arg in ["deepseek", "DeepSeek"] { assert_eq!(T::from_arg(arg), Some(T::DeepSeek), "{arg}"); }
        for arg in ["anthropic", "anthropic-api", "claude", "CLAUDE", "Anthropic-API"] { assert_eq!(T::from_arg(arg), Some(T::Anthropic), "{arg}"); }
        for arg in ["openai", "openai-api", "OpenAI"] { assert_eq!(T::from_arg(arg), Some(T::OpenAi), "{arg}"); }
        for arg in ["", "codex", "opencode", "x", "agy", "auto", "openai-api ", "deepseek-api"] { assert_eq!(T::from_arg(arg), None, "{arg}"); }
    }

    #[test]
    fn a_compat_target_takes_its_label_from_the_row_and_a_keyless_row_has_none() {
        use crate::assistant::registry::{self, compat_engine};
        static ROW: registry::EngineInfo = compat_engine!("testcompat", "TestCloud", "https://api.testcloud.example/v1/chat/completions", "testcompat-api-key", "TESTCOMPAT_API_KEY", "AETHER_TESTCOMPAT_MODEL");
        registry::register_for_test(&ROW);
        assert_eq!(T::Compat("testcompat").label(), "TestCloud");
        assert_eq!(T::from_arg("local"), None, "the keyless row is never a /key target");
        for arg in ["openrouter", "OpenRouter"] { assert_eq!(T::from_arg(arg), Some(T::Compat("openrouter")), "{arg}"); }
        assert_eq!(T::Compat("openrouter").label(), "OpenRouter");
        for (args, id, label) in [(&["groq", "GROQ"][..], "groq", "Groq"), (&["kimi", "Kimi", "moonshot", "MOONSHOT"], "kimi", "Kimi"), (&["zai", "ZAI"], "zai", "Z.ai"), (&["gemini", "Gemini"], "gemini", "Gemini")] {
            for arg in args { assert_eq!(T::from_arg(arg), Some(T::Compat(id)), "{arg}"); }
            assert_eq!(T::Compat(id).label(), label, "{id}");
        }
        assert_eq!((T::DeepSeek.label(), T::Anthropic.label(), T::OpenAi.label()), ("DeepSeek", "Anthropic", "OpenAI"));
    }
}
