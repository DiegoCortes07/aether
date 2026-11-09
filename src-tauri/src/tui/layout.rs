//! Pure screen layout (T7b; S15). One HUD row on top, one input row at the bottom, and between
//! them three panels: side by side from 100 columns, stacked vertically below that.

use ratatui::layout::Rect;

#[cfg(test)]
mod tests;

/// Width at which the panels stop stacking and sit side by side.
pub(crate) const WIDE_FROM: u16 = 100;
/// Smaller than this (either dimension) nothing useful fits: one notice area is used.
pub(crate) const MIN_WIDTH: u16 = 20;
pub(crate) const MIN_HEIGHT: u16 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Panels {
    pub(crate) hud: Rect,
    pub(crate) radar: Rect,
    pub(crate) thread: Rect,
    pub(crate) detail: Rect,
    pub(crate) input: Rect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Screen {
    /// The whole area is one «terminal demasiado pequeño» notice.
    TooSmall(Rect),
    Panels(Panels),
}

/// Wide (width ≥ 100): radar 30 % | thread (rest, centre) | detail 30 %, all full body height.
/// Stacked (width < 100): radar, thread, detail top to bottom, full width; the body height is split
/// in three and the remainder rows go to the thread. Every returned rect lies inside `area`, none
/// overlap and none is empty, for every size at least `MIN_WIDTH`×`MIN_HEIGHT`.
pub(crate) fn layout(area: Rect) -> Screen {
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        return Screen::TooSmall(area);
    }
    let Rect { x, y, width, height } = area;
    let hud = Rect::new(x, y, width, 1);
    let input = Rect::new(x, y + height - 1, width, 1);
    let (by, bh) = (y + 1, height - 2);
    let (radar, thread, detail) = if width >= WIDE_FROM {
        let side = width * 3 / 10;
        let mid = width - 2 * side;
        (
            Rect::new(x, by, side, bh),
            Rect::new(x + side, by, mid, bh),
            Rect::new(x + side + mid, by, side, bh),
        )
    } else {
        let third = bh / 3;
        let mid = third + bh % 3;
        (
            Rect::new(x, by, width, third),
            Rect::new(x, by + third, width, mid),
            Rect::new(x, by + third + mid, width, third),
        )
    };
    Screen::Panels(Panels { hud, radar, thread, detail, input })
}
