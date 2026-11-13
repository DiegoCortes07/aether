//! Mouse hit-testing (T18b; S25). Pure: a click or wheel notch plus the geometry of the last frame in, one `keys::Action` out,
//! so the loop reuses the existing state machine. Nothing here ever types text (S14).
//!
//! Rules, in priority order:
//! 1. Only a left press and the vertical wheel count; moves, drags, releases and other buttons are `Action::None`.
//! 2. With the provider modal open it takes every event: a click on an engine row picks it (`ModalPick`), a click outside it
//!    closes it (like Esc), a click on its frame does nothing, the wheel moves the cursor.
//! 3. The command preview (T21b, S28) is drawn over the lower part of the panels, so it takes the events inside it first: a
//!    click on a suggestion fills the input like Tab (`PreviewPick`); its frame and its usage hint do nothing; the wheel
//!    over it does nothing (the chat below does not scroll).
//! 4. A click on the input row or anywhere in the AETHER panel focuses the input (like `i`); the wheel over AETHER scrolls the
//!    chat `WHEEL_LINES` rows per notch.
//! 5. Radar: a click on the text of a session row picks that line; on the text of a project header it picks and folds it; on a
//!    card's border or mascot it picks the card's header. The rows are those of the last frame (`radar_view`, the same
//!    scroll window the radar drew). The wheel moves the selection one line.
//! 6. Detail, Cuotas, the HUD and the empty cells do nothing.

use super::keys::{Action, Dir};
use super::layout::{self, layout_for, Screen};
use super::commands;
use super::provider::{self, Picker};
use super::{modal_body, radar_view, theme, Content};
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};

#[cfg(test)]
mod tests;

/// Chat rows per wheel notch.
const WHEEL_LINES: isize = 3;

/// What the last frame showed.
pub(super) struct View<'a> {
    /// The whole terminal area.
    pub(super) area: Rect,
    pub(super) content: Option<&'a Content>,
    pub(super) modal: bool,
    /// The chat layout is on screen (`layout_for`): the input writes to AETHER.
    pub(super) chat: bool,
    pub(super) picker: &'a Picker,
    /// The command preview the last frame showed (T21b).
    pub(super) preview: Option<&'a super::commands::Preview>,
}

pub(super) fn act(view: &View, event: MouseEvent) -> Action {
    let wheel = match event.kind {
        MouseEventKind::Down(MouseButton::Left) => None,
        MouseEventKind::ScrollUp => Some(Dir::Up),
        MouseEventKind::ScrollDown => Some(Dir::Down),
        _ => return Action::None,
    };
    let Screen::Panels(p) = layout_for(view.area, view.chat) else { return Action::None };
    let at = Position::new(event.column, event.row);
    if view.modal {
        let modal = provider::modal_area(modal_body(&p), view.picker);
        return match wheel {
            Some(dir) => Action::ModalMove(dir),
            None if !modal.contains(at) => Action::ModalClose,
            None => modal_row(modal, at, view.picker.rows().len()).map_or(Action::None, Action::ModalPick),
        };
    }
    if let Some(preview) = view.preview {
        if let Some(popup) = layout::preview_area(modal_body(&p), preview.rows()).filter(|a| a.contains(at)) {
            return match (wheel, commands::suggestion_at(popup, preview, at)) {
                (None, Some(i)) => Action::PreviewPick(i),
                _ => Action::None,
            };
        }
    }
    match wheel {
        Some(dir) if p.aether.contains(at) => Action::ChatWheel(if dir == Dir::Up { WHEEL_LINES } else { -WHEEL_LINES }),
        Some(dir) if p.radar.contains(at) => Action::Move(dir),
        Some(_) => Action::None,
        None if p.input.contains(at) || p.aether.contains(at) => Action::FocusInput,
        None if p.radar.contains(at) => view.content.and_then(|c| radar_click(c, p.radar, at)).unwrap_or(Action::None),
        None => Action::None,
    }
}

/// The engine row under `at`: the rows start under the modal's top border and stop above its footer.
fn modal_row(modal: Rect, at: Position, rows: usize) -> Option<usize> {
    let inner = theme::block("Proveedor").inner(modal);
    (inner.contains(at) && usize::from(at.y - inner.y) < rows).then(|| usize::from(at.y - inner.y))
}

fn radar_click(content: &Content, radar: Rect, at: Position) -> Option<Action> {
    let inner = theme::block("Radar").inner(radar);
    if !inner.contains(at) {
        return None;
    }
    let view = radar_view(content, usize::from(inner.width), usize::from(inner.height));
    let row = usize::from(at.y - inner.y).checked_sub(view.header_rows)?;
    let owner = view.cards.owners.get(view.span.start.checked_add(row).filter(|_| row < view.span.len())?)?;
    if owner.text.contains(&usize::from(at.x - inner.x)) {
        let fold = content.tree.get(owner.line)?.is_header();
        Some(Action::Pick { line: owner.line, fold })
    } else {
        Some(Action::Pick { line: owner.header, fold: false })
    }
}
