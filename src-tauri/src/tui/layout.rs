//! Pure screen layout (T7b/T8b; S15). Two HUD rows on top (observer word, usage strip), one input row at the bottom, and between
//! them three panels: from 100 columns the radar is a full-width top band with the detail and AETHER side by side below it
//! (T15b, S21, S22), stacked vertically below that.

use ratatui::layout::Rect;

#[cfg(test)]
mod tests;

/// Width at which the panels stop stacking and sit side by side.
pub(crate) const WIDE_FROM: u16 = 100;
/// Smaller than this (either dimension) nothing useful fits: one notice area is used.
pub(crate) const MIN_WIDTH: u16 = 20;
pub(crate) const MIN_HEIGHT: u16 = 6;
/// Rows of the HUD: the observer word and the usage strip.
pub(crate) const HUD_ROWS: u16 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Panels {
    pub(crate) hud: Rect,
    pub(crate) radar: Rect,
    pub(crate) detail: Rect,
    pub(crate) aether: Rect,
    pub(crate) input: Rect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Screen {
    /// The whole area is one «terminal demasiado pequeño» notice.
    TooSmall(Rect),
    Panels(Panels),
}

/// The body is what remains between the HUD and the input row. At `MIN_HEIGHT` it is 3 rows, enough for three stacked one-row panels.
/// Wide (width ≥ 100): radar a full-width top band of 9/20 of the body rows (room for its project cards); below it the detail
/// (left, 45 % of the width) and AETHER (right, the rest), both with the remaining height.
/// Stacked (width < 100): radar, detail, AETHER top to bottom, full width; the body height is split
/// in three and the remainder rows go to the detail (the middle panel, the one with text to read). Every returned rect lies inside `area`, none
/// overlap and none is empty, for every size at least `MIN_WIDTH`×`MIN_HEIGHT`.
pub(crate) fn layout(area: Rect) -> Screen {
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        return Screen::TooSmall(area);
    }
    let Rect { x, y, width, height } = area;
    let hud = Rect::new(x, y, width, HUD_ROWS);
    let input = Rect::new(x, y + height - 1, width, 1);
    let (by, bh) = (y + HUD_ROWS, height - HUD_ROWS - 1);
    let (radar, detail, aether) = if width >= WIDE_FROM {
        let top = bh * 9 / 20;
        let left = width * 45 / 100;
        (
            Rect::new(x, by, width, top),
            Rect::new(x, by + top, left, bh - top),
            Rect::new(x + left, by + top, width - left, bh - top),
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
    Screen::Panels(Panels { hud, radar, detail, aether, input })
}
