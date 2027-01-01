//! Mouse hit-testing (T18b; S25). Pure: a click or wheel notch plus the geometry of the last frame in, one `keys::Action` out,
//! so the loop reuses the existing state machine. Nothing here ever types text (S14); a click on a button of the chat's
//! selector sends what the button's own key sends (`act_choosing`).
//!
//! Rules, in priority order:
//! 1. Only a left press and the vertical wheel count; moves, drags, releases and other buttons are `Action::None`.
//! 2. With the picker modal open (step 1, the providers, or step 2, the models of one, which scrolls) it takes every event: a click on a row picks it (`ModalPick`), a click outside it
//!    closes it (like Esc), a click on its frame does nothing, the wheel moves the cursor. The help window
//!    (terminal-manager S10) is a modal with nothing to pick: the wheel anywhere scrolls it (`HelpWheel`), a click
//!    outside it closes it (`CloseHelp`, like Esc), a click on it does nothing, and nothing under it is ever reached.
//! 3. The command preview (T21b, S28) is drawn over the lower part of the panels, so it takes the events inside it first: a
//!    click on a suggestion fills the input like Tab (`PreviewPick`); its frame and its usage hint do nothing.
//! 4. A click on the input row or anywhere in the AETHER panel focuses the input (like `i`); the wheel over AETHER scrolls the
//!    chat `WHEEL_LINES` rows per notch. One exception (chat-decision-selector S2b, `act_choosing`): a click on a button
//!    of the chat's open selector chooses it, whatever the focus: `Submit` of what the button sends, exactly as its
//!    digit does (keys rule 25), or, for a button that only focuses the input («Otra respuesta»),
//!    the focus as before. Rules 2 and 3 still come first: nothing drawn over a button lets a click through to it. The
//!    list of orders floats over the chat and keeps every click on it, also from the focus (`tui::on_orders`, in the loop);
//!    the wheel there is the chat's.
//! 5. Radar: a click on the row of a session or of a listed sub-agent picks that line; on a project name it
//!    picks and folds it; on an empty cell it does nothing. The rows are those of the last frame (`radar_view`, the
//!    same list and the same scroll the radar drew). The wheel moves the selection one line.
//! 6. Detail (detail windows, S2), while a session is selected: in the overview a click on a window opens it and a click on
//!    the header opens the «Sesión» sheet; with a window open a click on the `Esc volver` hint of the top border goes back,
//!    a click on any row of a sub-agent of the Subagentes list opens its sheet, and the wheel anywhere over the panel moves
//!    the open window (the cursor of the list, the scroll of the others). The geometry is the frame's own (`detail::click`,
//!    `detail::plan`). With no window open the wheel does nothing there; a project header's summary takes no click.
//! 7. Cuotas, the HUD and the empty cells do nothing. The names over the quotas (`CUOTAS`, `EQUIPOS`, or the title of the
//!    classic panel) change what is under them; the loop takes that click before these rules (`tui::corner_click`).
//! 8. While the user types (`View::typing`) the wheel is the chat's wherever the pointer rests: over the input, the
//!    suggestions, the radar or anything else. Only a modal and the detail window on screen keep it (rules 2 and 6).

use super::keys::{Action, Choice, Dir, Win};
use super::layout::{self, Screen};
use super::commands;
use super::provider::{self, Picker};
use super::{detail, help, modal_body, radar_view, theme, Content};
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};

#[cfg(test)]
mod tests;

/// Chat rows per wheel notch (and help window rows).
pub(super) const WHEEL_LINES: isize = 3;

/// What the last frame showed.
pub(super) struct View<'a> {
    /// The whole terminal area.
    pub(super) area: Rect,
    pub(super) content: Option<&'a Content>,
    pub(super) modal: bool,
    /// The open modal is the help window (terminal-manager S10), which has no rows to pick.
    pub(super) help: bool,
    /// The chat layout is on screen (`layout_for`): the input writes to AETHER.
    pub(super) chat: bool,
    pub(super) picker: &'a Picker,
    /// The command preview the last frame showed (T21b).
    pub(super) preview: Option<&'a super::commands::Preview>,
    /// The rows of the input bar the last frame drew (terminal-manager S2: it grows with a multiline draft).
    pub(super) input_rows: u16,
    /// The input has the keys (rule 8).
    pub(super) typing: bool,
}

#[cfg(test)] // the loop goes through `act_with`, with the screen it drew (an attached terminal changes it)
pub(super) fn act(view: &View, event: MouseEvent) -> Action {
    act_with(view, layout::layout_with(view.area, view.chat, view.input_rows, layout::Fit::default()), event)
}

/// `act` over `screen`, the screen the last frame was drawn with (`screen_of`): the everyday or chat layout, or the
/// attached one (terminal-manager S9), where the radar, the quota panel and the detail are empty and so take nothing.
pub(super) fn act_with(view: &View, screen: Screen, event: MouseEvent) -> Action {
    let wheel = match event.kind {
        MouseEventKind::Down(MouseButton::Left) => None,
        MouseEventKind::ScrollUp => Some(Dir::Up),
        MouseEventKind::ScrollDown => Some(Dir::Down),
        _ => return Action::None,
    };
    let Screen::Panels(mut p) = screen else { return Action::None };
    let at = Position::new(event.column, event.row);
    // «Riel · Órbita» (bandeja-riel-orbita S9): the detail is a sheet that floats over the chat while `o` holds its
    // overview or one of its windows is open, and takes the click and the wheel before what is under it; closed, it is
    // not there.
    let sheet = layout::is_rail(&p) && view.content.is_some_and(Content::sheet_open);
    if layout::is_rail(&p) && !sheet {
        p.detail = Rect::default();
    }
    if view.help {
        // Nothing in the help window is picked and nothing under it is reached: the wheel scrolls it, a click outside closes it.
        return match wheel {
            Some(dir) => Action::HelpWheel(dir),
            None if help::area(modal_body(&p)).contains(at) => Action::None,
            None => Action::CloseHelp,
        };
    }
    if view.modal {
        let modal = provider::modal_area(modal_body(&p), view.picker);
        return match wheel {
            Some(dir) => Action::ModalMove(dir),
            // A pending launch choice is only dropped by choosing or by Esc, never by a stray click beside the picker.
            None if !modal.contains(at) => if view.picker.launch_id().is_some() { Action::None } else { Action::ModalClose },
            None if provider::mode_at(view.picker, modal, at) => Action::ModalMode,
            // A button of a launch choice's filter is above the rows, so a click is one or the other.
            None => provider::chip_at(view.picker, modal, at).map(Action::ModalChip)
                .or_else(|| provider::row_at(view.picker, modal, at).map(Action::ModalPick)).unwrap_or(Action::None),
        };
    }
    if let Some(dir) = wheel.filter(|_| view.typing) {
        let window = view.content.is_some_and(Content::window_open);
        return if p.detail.contains(at) && (sheet || window) { Action::Window(Win::Wheel(dir)) } else { chat_wheel(dir) };
    }
    if let Some(preview) = view.preview {
        if let Some(popup) = layout::preview_area_with_width(&p, preview.rows(), preview.popup_width()).filter(|a| a.contains(at)) {
            return match (wheel, commands::suggestion_at(popup, preview, at)) {
                (None, Some(i)) => Action::PreviewPick(i),
                _ => Action::None,
            };
        }
    }
    let over = layout::floats(&p) && p.radar.contains(at);
    match wheel {
        Some(dir) if sheet && p.detail.contains(at) => Action::Window(Win::Wheel(dir)),
        None if sheet && p.detail.contains(at) => view.content.and_then(|c| detail_click(c, p.detail, at)).map_or(Action::None, Action::Window),
        Some(dir) if super::chat_pane(&p).contains(at) && !over => chat_wheel(dir),
        Some(dir) if p.radar.contains(at) => Action::Move(dir),
        Some(dir) if p.detail.contains(at) && view.content.is_some_and(Content::window_open) => Action::Window(Win::Wheel(dir)),
        Some(_) => Action::None,
        None if !over && (super::composer_hit_rect(&p).contains(at) || super::chat_pane(&p).contains(at)) => Action::FocusInput,
        None if p.radar.contains(at) => view.content.and_then(|c| radar_click(c, p.radar, at, layout::is_rail(&p))).unwrap_or(Action::None),
        None if p.detail.contains(at) => view.content.and_then(|c| detail_click(c, p.detail, at)).map_or(Action::None, Action::Window),
        None => Action::None,
    }
}

fn chat_wheel(dir: Dir) -> Action {
    Action::ChatWheel(if dir == Dir::Up { WHEEL_LINES } else { -WHEEL_LINES })
}

/// `act_with`, then rule 4's exception (chat-decision-selector S2b). `buttons` are the buttons of the chat's open
/// selector as the last frame drew them: the cells of each and what choosing it does (`chat::Panel::buttons`; empty when
/// no selector is open). What the loop calls.
pub(super) fn act_choosing(view: &View, screen: Screen, event: MouseEvent, buttons: &[(Rect, Choice)]) -> Action {
    let at = Position::new(event.column, event.row);
    match act_with(view, screen, event) {
        // Rule 4 found the press in the chat (nothing drawn over it took it): on a button it chooses it.
        Action::FocusInput => match buttons.iter().find(|(cells, _)| cells.contains(at)) {
            Some((_, Choice::Send(text))) => Action::Submit(text.clone()),
            // A suggested reply only becomes the draft (keys rule 26): nothing is sent.
            Some((_, Choice::Fill(text))) => Action::Fill(text.clone()),
            Some((_, Choice::Focus)) | None => Action::FocusInput,
        },
        other => other,
    }
}

/// Whether this press is on «Otra respuesta» (`Choice::Focus`) of the chat's open selector. When `act_choosing` gave
/// that press to the chat (`FocusInput`), the loop tells the keys the user is writing their own answer (keys rule 18).
pub(super) fn on_own_answer(event: MouseEvent, buttons: &[(Rect, Choice)]) -> bool {
    let at = Position::new(event.column, event.row);
    matches!(event.kind, MouseEventKind::Down(MouseButton::Left)) && buttons.iter().any(|(cells, choice)| *choice == Choice::Focus && cells.contains(at))
}

/// A click on the detail panel of a selected session, by the geometry the frame drew it with (`detail::click`). A project
/// header's summary has nothing to click.
fn detail_click(content: &Content, panel: Rect, at: Position) -> Option<Win> {
    detail::click(content.session.as_ref()?, &content.nav, panel, at)
}

fn radar_click(content: &Content, radar: Rect, at: Position, rail: bool) -> Option<Action> {
    let inner = theme::block("Radar").inner(radar);
    if !inner.contains(at) {
        return None;
    }
    let view = radar_view(content, usize::from(inner.width), usize::from(inner.height), rail);
    let row = usize::from(at.y - inner.y).checked_sub(view.header_rows).filter(|row| *row < view.room)?;
    let (x, y) = (usize::from(at.x - inner.x), view.scroll + row);
    let line = view.list.marks.iter().find(|mark| mark.y == y && (mark.x..mark.x + mark.width()).contains(&x))?.line?;
    let fold = content.tree.get(line)?.is_header();
    Some(Action::Pick { line, fold })
}
