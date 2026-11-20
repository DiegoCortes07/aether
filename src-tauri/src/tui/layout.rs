//! Pure screen layout (T7b/T8b/T17a/T20c; S15, S23, S27). One HUD row on top (the observer status), the input bar at the
//! bottom (one row, up to `INPUT_MAX_ROWS` for a multiline draft: `layout_with`), and between
//! them four panels: from 100 columns the radar and the quota panel share a full-width top band (radar left, quota right) with
//! the detail and AETHER side by side below it (T15b, S21, S22), stacked vertically below that. While the input writes to
//! AETHER the chat layout takes over (`layout_for`): the conversation gets a column of the whole body.

use ratatui::{layout::Rect, style::Style, text::{Line, Span}};

#[cfg(test)]
mod tests;

/// Width at which the panels stop stacking and sit side by side.
pub(crate) const WIDE_FROM: u16 = 100;
/// Smaller than this (either dimension) nothing useful fits: one notice area is used.
pub(crate) const MIN_WIDTH: u16 = 20;
pub(crate) const MIN_HEIGHT: u16 = 6;
/// Rows of the HUD: the observer status. The usage strip left for the quota panel (S23); this also frees the row that lets
/// four panels (radar, quota, detail, AETHER) stay non-empty at `MIN_HEIGHT`.
pub(crate) const HUD_ROWS: u16 = 1;
/// Rows the stacked quota band takes when the body has room for the full compact layout: borders plus one row per provider.
const QUOTA_BAND: u16 = 5;
/// Body rows from which the stacked quota band is `QUOTA_BAND`; below it the band is a fifth of the body.
const QUOTA_BAND_FROM: u16 = 20;
/// The narrowest wide quota panel: 40 inner cells, which is also the radar's room beside the chat (the chat layout's
/// left column is as wide as the quota panel).
const QUOTA_MIN_WIDTH: u16 = 42;

/// Width of the quota panel in both wide layouts (tui-five-adjustments S2): 32 % of the screen, at least `QUOTA_MIN_WIDTH`.
fn quota_width(width: u16) -> u16 {
    (width * 32 / 100).max(QUOTA_MIN_WIDTH)
}

/// Share of the width the detail takes in the everyday wide layout; AETHER, beside it, gets the rest. The detail's grid
/// needs 40 columns and its text is laid out for the width this gives it, so it stays as it was.
const DETAIL_SHARE: u16 = 45;
/// Share of the width AETHER's column takes beside an attached terminal, from the quota panel's width up: the pane keeps
/// the rest.
const ATTACHED_SHARE: u16 = 38;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Panels {
    pub(crate) hud: Rect,
    pub(crate) radar: Rect,
    pub(crate) quota: Rect,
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

/// The body is what remains between the HUD and the input row. At `MIN_HEIGHT` it is 4 rows, one for each of four stacked panels.
/// Wide (width ≥ 100): a top band of 9/20 of the body rows (room for the project cards) holds the radar (left) and the quota
/// panel (right, `quota_width`: 32 % of the width, never under `QUOTA_MIN_WIDTH` columns, so the radar keeps 56 inner
/// cells at 100 columns); below it the detail (left, `DETAIL_SHARE` % of the width) and AETHER (right, the rest), both with the
/// remaining height.
/// Stacked (width < 100): radar, quota, detail, AETHER top to bottom, full width. The quota band is `QUOTA_BAND` rows (borders plus a
/// compact row per provider) from 20 body rows, else a fifth of the body (at least one row); the rest is split in three
/// and the remainder rows go to the detail (the panel with text to read). Every returned rect lies inside `area`, none
/// overlap and none is empty, for every size at least `MIN_WIDTH`×`MIN_HEIGHT`.
#[cfg(test)] // the loop and the mouse go through `layout_for`; the tests of the everyday layout use this form
pub(crate) fn layout(area: Rect) -> Screen {
    layout_for(area, false)
}

/// `layout` for what the user is doing (T20c, S27). `chat` is true while the input writes to AETHER: the conversation
/// then gets the room. Wide: AETHER becomes a column of the whole body height on the right and the radar, the quota
/// panel and the detail stack in the left column, which is as wide as the everyday quota panel (`quota_width`, so the
/// radar keeps at least 40 inner cells, room for a constellation with its alert line). The quota panel keeps its
/// everyday height too (9/20 of the body), so opening the chat neither squeezes nor reshapes it (tui-five-adjustments
/// S2); the radar and the detail share the rest, the remainder row to the detail. The input bar is the foot of AETHER's
/// column (what is typed is in the chat box, not across the whole screen) and the detail takes the rows beside it. Stacked: the quota band is the
/// everyday one, AETHER takes half of what it leaves and the radar and the detail share the rest. The same guarantees
/// hold (inside `area`, no overlap, none empty). With `chat` false this is the everyday layout described on `layout`.
#[cfg(test)] // the loop and the mouse go through `layout_with`, with the rows the input bar has
pub(crate) fn layout_for(area: Rect, chat: bool) -> Screen {
    layout_with(area, chat, 1)
}

/// Most rows the input bar grows to with a multiline draft (terminal-manager S2); past it the bar scrolls.
pub(crate) const INPUT_MAX_ROWS: u16 = 6;

/// `layout_for` with an input bar of `input_rows` rows (S2): one per line of the draft, between 1 and `INPUT_MAX_ROWS`,
/// and never so many that the body loses the 4 rows `MIN_HEIGHT` guarantees it. The rows come from the body, which
/// shrinks by them; every guarantee of `layout_for` holds.
pub(crate) fn layout_with(area: Rect, chat: bool, input_rows: u16) -> Screen {
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        return Screen::TooSmall(area);
    }
    let Rect { x, y, width, height } = area;
    let rows = input_rows.clamp(1, INPUT_MAX_ROWS).min(height - (MIN_HEIGHT - 1));
    let hud = Rect::new(x, y, width, HUD_ROWS);
    let (by, bh) = (y + HUD_ROWS, height - HUD_ROWS - rows);
    let wide = width >= WIDE_FROM;
    // Wide and chatting: the input bar is the foot of AETHER's column, so what is typed is in the chat box (the panel above it
    // gives the `rows` up) and the detail beside it takes the rows the bar no longer uses. Everyday (the bar then only shows
    // the keys of the radar, whose whole row is needed) and stacked (AETHER and the bar are both full width) it is the
    // full-width row at the bottom, as it always was.
    let mut input = Rect::new(x, y + height - rows, width, rows);
    let (radar, quota, detail, aether) = if wide && chat {
        let (side, top) = (quota_width(width), bh * 9 / 20);
        let rest = bh - top;
        let upper = rest / 2;
        input = Rect::new(x + side, y + height - rows, width - side, rows);
        (
            Rect::new(x, by, side, upper),
            Rect::new(x, by + upper, side, top),
            Rect::new(x, by + upper + top, side, rest - upper + rows),
            Rect::new(x + side, by, width - side, bh),
        )
    } else if wide {
        let top = bh * 9 / 20;
        let left = width * DETAIL_SHARE / 100;
        let side = quota_width(width);
        (
            Rect::new(x, by, width - side, top),
            Rect::new(x + width - side, by, side, top),
            Rect::new(x, by + top, left, bh - top),
            Rect::new(x + left, by + top, width - left, bh - top),
        )
    } else if chat {
        let band = if bh >= QUOTA_BAND_FROM { QUOTA_BAND } else { (bh / 5).max(1) };
        let rest = bh - band;
        let talk = rest / 2;
        let top = (rest - talk) / 2;
        let mid = rest - talk - top;
        (
            Rect::new(x, by, width, top),
            Rect::new(x, by + top, width, band),
            Rect::new(x, by + top + band, width, mid),
            Rect::new(x, by + top + band + mid, width, talk),
        )
    } else {
        let band = if bh >= QUOTA_BAND_FROM { QUOTA_BAND } else { (bh / 5).max(1) };
        let rest = bh - band;
        let third = rest / 3;
        let mid = third + rest % 3;
        (
            Rect::new(x, by, width, third),
            Rect::new(x, by + third, width, band),
            Rect::new(x, by + third + band, width, mid),
            Rect::new(x, by + third + band + mid, width, third),
        )
    };
    Screen::Panels(Panels { hud, radar, quota, detail, aether, input })
}

/// The screen while a hosted terminal is attached (terminal-manager S9): the HUD on top, the pane where the radar, the
/// quota panel and the detail were, and AETHER beside it with the input bar under it. Its size does not depend on where
/// the keys go, so moving the focus between the terminal and the chat never resizes the child.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Attached {
    pub(crate) hud: Rect,
    /// The tab strip, the panes and their status bar.
    pub(crate) pane: Rect,
    /// AETHER's panel; empty while zoomed.
    pub(crate) aether: Rect,
    pub(crate) input: Rect,
}

impl Attached {
    /// The same screen as `Panels`, for the code that draws and hit-tests the chat, the input, the modals and the
    /// command preview: the radar, the quota panel and the detail are not on screen (empty rects contain no cell).
    pub(crate) fn panels(&self) -> Panels {
        Panels { hud: self.hud, radar: Rect::default(), quota: Rect::default(), detail: Rect::default(), aether: self.aether, input: self.input }
    }
}

/// The attached screen of `area`, `None` when it is too small for one. Wide (from `WIDE_FROM` columns): AETHER keeps a
/// right column as wide as the chat layout gives the radar's side (`quota_width`), the input bar of `input_rows` rows
/// (bounded as in `layout_with`) under it, and the pane takes the rest of the body's height and width. Stacked: the
/// pane takes the top three fifths of the body, AETHER the rest above the full-width input bar. `zoom` gives the pane
/// the whole body with a one-row input bar under it and no AETHER. Every rect lies inside `area` and none overlap.
pub(crate) fn attached(area: Rect, input_rows: u16, zoom: bool) -> Option<Attached> {
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        return None;
    }
    let Rect { x, y, width, height } = area;
    let hud = Rect::new(x, y, width, HUD_ROWS);
    let (by, bh) = (y + HUD_ROWS, height - HUD_ROWS);
    if zoom {
        return Some(Attached { hud, pane: Rect::new(x, by, width, bh - 1), aether: Rect::default(), input: Rect::new(x, by + bh - 1, width, 1) });
    }
    if width >= WIDE_FROM {
        // The column is `ATTACHED_SHARE` of the screen at least (never narrower than the quota panel is): the chat beside
        // a terminal needs room to read, and the pane keeps the rest.
        let side = quota_width(width).max(width * ATTACHED_SHARE / 100);
        // AETHER keeps its border and one row of conversation.
        let rows = input_rows.clamp(1, INPUT_MAX_ROWS).min(bh - 3);
        return Some(Attached {
            hud,
            pane: Rect::new(x, by, width - side, bh),
            aether: Rect::new(x + width - side, by, side, bh - rows),
            input: Rect::new(x + width - side, by + bh - rows, side, rows),
        });
    }
    let top = bh * 3 / 5;
    let rest = bh - top;
    let rows = input_rows.clamp(1, INPUT_MAX_ROWS).min(rest - 1);
    Some(Attached {
        hud,
        pane: Rect::new(x, by, width, top),
        aether: Rect::new(x, by + top, width, rest - rows),
        input: Rect::new(x, by + bh - rows, width, rows),
    })
}

/// Wrap one logical line without consuming spaces or styles (the composer needs a cell for every
/// cursor position). Each row reports its starting cell in the original line. Prefer a break
/// at whitespace, falling back to grapheme boundaries for a word wider than the viewport.
pub(super) fn wrap_editable(line: &Line<'_>, width: usize) -> Vec<(usize, Line<'static>)> {
    let width = width.max(1);
    let glyphs: Vec<_> = line.styled_graphemes(Style::default()).map(|g| {
        let cells = Span::raw(g.symbol).width();
        (g, cells)
    }).collect();
    let (mut start, mut offset) = (0, 0);
    let mut rows = Vec::new();
    while start < glyphs.len() {
        let (mut end, mut used, mut boundary, mut text) = (start, 0, None, false);
        while let Some((g, cells)) = glyphs.get(end) {
            if end > start && used + cells > width {
                if let Some((at, before)) = boundary { (end, used) = (at, before); }
                break;
            }
            used += cells;
            end += 1;
            if g.symbol.chars().all(char::is_whitespace) {
                if text { boundary = Some((end, used)); }
            } else {
                text = true;
            }
        }
        let mut spans: Vec<Span<'static>> = Vec::new();
        for (g, _) in &glyphs[start..end] {
            if let Some(span) = spans.last_mut().filter(|span| span.style == g.style) {
                span.content.to_mut().push_str(g.symbol);
            } else {
                spans.push(Span::styled(g.symbol.to_owned(), g.style));
            }
        }
        rows.push((offset, Line::from(spans)));
        offset += used;
        start = end;
    }
    if rows.is_empty() { rows.push((0, Line::default())); }
    rows
}

/// Most suggestions the command preview draws.
const PREVIEW_MAX_ROWS: usize = 6;
/// The preview never grows wider than this (cells, borders included).
const PREVIEW_MAX_WIDTH: u16 = 64;

/// Where the command preview (T21b, S28) sits inside `body` (the area between the HUD and the input row): at the bottom
/// left, right above the input bar, `rows` rows (at most `PREVIEW_MAX_ROWS`) plus a border row on each side. A short body
/// gets fewer rows; `None` when it cannot hold a border and one row, or is narrower than `MIN_WIDTH`. Drawn and hit-tested
/// through this one function.
pub(crate) fn preview_area(body: Rect, rows: usize) -> Option<Rect> {
    if rows == 0 || body.width < MIN_WIDTH || body.height < 3 {
        return None;
    }
    let height = (rows.min(PREVIEW_MAX_ROWS) as u16 + 2).min(body.height);
    Some(Rect::new(body.x, body.y + body.height - height, body.width.min(PREVIEW_MAX_WIDTH), height))
}
