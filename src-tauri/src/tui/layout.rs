//! Pure screen layout (T7b/T8b/T17a/T20c; S15, S23, S27; chat-libre-segundo-plano S3). One HUD row on top (the observer
//! status), the input bar at the bottom (one row, up to `INPUT_MAX_ROWS` for a multiline draft: `layout_with`), and between
//! them four panels, the chat first, the detail next and the radar last: from 100 columns AETHER is a column of the whole
//! body on the right and the left column stacks the radar and the quota panel, each as tall as what it shows (`Fit`,
//! bounded), over the detail, which takes the rest; below 100 columns they stack, the radar as tall as its list and AETHER
//! with the larger share. While the input writes to AETHER (`layout_for`) the input bar is the foot of its column.

use ratatui::{layout::Rect, style::Style, text::{Line, Span}};

pub(crate) mod columns;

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
/// The narrowest wide left column (and so the narrowest wide radar, quota panel and detail): 40 inner cells, what the
/// detail's grid needs.
const QUOTA_MIN_WIDTH: u16 = 42;

/// Width of AETHER's column beside an attached terminal, at least (tui-five-adjustments S2): 32 % of the screen, never
/// under `QUOTA_MIN_WIDTH`.
fn quota_width(width: u16) -> u16 {
    (width * 32 / 100).max(QUOTA_MIN_WIDTH)
}

/// Share of the width the left column (radar, quota panel, detail) takes in both wide layouts (chat-libre-segundo-plano
/// S3: the chat first, the detail next, the radar last), between `QUOTA_MIN_WIDTH` and `SIDE_MAX_WIDTH` columns. At 120
/// columns it is 50: the detail keeps the 48×12 its mascot header needs, and AETHER gets the other 70.
const SIDE_SHARE: u16 = 42;
/// The widest left column: past it every extra column goes to the chat.
const SIDE_MAX_WIDTH: u16 = 64;

/// Width of the left column of the wide layouts.
fn side_width(width: u16) -> u16 {
    (width * SIDE_SHARE / 100).clamp(QUOTA_MIN_WIDTH, SIDE_MAX_WIDTH)
}

/// Share of the width AETHER's column takes beside an attached terminal, from the quota panel's width up: the pane keeps
/// the rest.
const ATTACHED_SHARE: u16 = 38;

/// Rows the radar's and the quota panel's content want inside their borders, at the widths of `room` (chat-libre-segundo-plano
/// S3). The layout gives each what it wants, between a floor that keeps it readable and a cap that keeps the room for
/// the chat and the detail; the loop measures it from what it is about to draw (`sync_fit`), so a click lands where the
/// frame drew. The default is a short list and the compact quota rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Fit {
    pub(crate) radar: u16,
    pub(crate) quota: u16,
}

impl Default for Fit {
    fn default() -> Self {
        Fit { radar: 6, quota: 3 }
    }
}

/// The smallest radar: its borders and two rows (a project and a session, or the empty notice and the incomplete-data one).
const RADAR_MIN: u16 = 4;
/// The smallest quota panel beside the detail: its borders and one row.
const QUOTA_MIN: u16 = 3;
/// Most of a wide left column the radar takes, in tenths: past it the list scrolls.
const RADAR_TENTHS: u16 = 3;
/// Most of the body the radar takes when the panels stack, in quarters of what the quota band leaves.
const STACKED_RADAR_QUARTERS: u16 = 1;
/// Share, in percent, of what the radar and the quota band leave that the detail takes when the panels stack: AETHER
/// gets the rest, more of it while it is written to.
const STACKED_DETAIL_SHARE: u16 = 45;
const STACKED_DETAIL_SHARE_CHAT: u16 = 35;

/// How wide the radar and the quota panel are and how tall the quota panel may grow, inside their borders, for a screen of
/// `area` with an input bar of `input_rows` rows (`layout_with`'s arguments; chatting or not changes neither): what `Fit`
/// is measured against. `None` when the screen is too small for panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Room {
    pub(crate) radar_width: u16,
    pub(crate) quota_width: u16,
    pub(crate) quota_rows: u16,
}

pub(crate) fn room(area: Rect, input_rows: u16) -> Option<Room> {
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        return None;
    }
    let rows = input_rows.clamp(1, INPUT_MAX_ROWS).min(area.height - (MIN_HEIGHT - 1));
    let bh = area.height - HUD_ROWS - rows;
    let inner = |outer: u16| outer.saturating_sub(2);
    // The chat moves neither panel (`layout_with`): their room does not depend on it.
    if area.width >= WIDE_FROM {
        let side = side_width(area.width);
        return Some(Room { radar_width: inner(side), quota_width: inner(side), quota_rows: inner(quota_cap(bh)) });
    }
    Some(Room { radar_width: inner(area.width), quota_width: inner(area.width), quota_rows: inner(stacked_band(bh)) })
}

/// The tallest the radar grows in a wide body of `bh` rows.
fn radar_cap(bh: u16) -> u16 {
    (bh * RADAR_TENTHS / 10).max(1)
}

/// The tallest the quota panel grows in a wide body of `bh` rows.
fn quota_cap(bh: u16) -> u16 {
    (bh / 4).max(1)
}

/// The rows of the stacked quota band in a body of `bh` rows.
fn stacked_band(bh: u16) -> u16 {
    if bh >= QUOTA_BAND_FROM { QUOTA_BAND } else { (bh / 5).max(1) }
}

/// A panel that wants `want` rows inside its borders, given between `floor` and `cap` rows with its borders (the floor
/// never above the cap).
fn fitted(want: u16, floor: u16, cap: u16) -> u16 {
    want.saturating_add(2).clamp(floor.min(cap), cap)
}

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
/// Wide (width ≥ 100): AETHER is the right column of the whole body; the left column (`SIDE_SHARE` % of the width, between
/// `QUOTA_MIN_WIDTH` and `SIDE_MAX_WIDTH` columns) holds the radar on top, as tall as its list (`Fit::radar` plus its
/// borders, at least `RADAR_MIN` rows and at most `RADAR_TENTHS` tenths of the column), the quota panel below it (as tall
/// as its rows, at most a quarter of the column) and the detail with the rest.
/// Stacked (width < 100): radar, quota, detail, AETHER top to bottom, full width. The quota band is `QUOTA_BAND` rows (borders plus a
/// compact row per provider) from 20 body rows, else a fifth of the body (at least one row); the radar is as tall as its
/// list, at most a quarter of what the band leaves; the detail takes `STACKED_DETAIL_SHARE` % of the rest and AETHER the
/// remainder. Every returned rect lies inside `area`, none overlap and none is empty, for every size at least
/// `MIN_WIDTH`×`MIN_HEIGHT`.
#[cfg(test)] // the loop and the mouse go through `layout_for`; the tests of the everyday layout use this form
pub(crate) fn layout(area: Rect) -> Screen {
    layout_for(area, false)
}

/// `layout` for what the user is doing (T20c, S27). `chat` is true while the input writes to AETHER. Wide: the panels
/// stay where they are; the input bar becomes the foot of AETHER's column (what is typed is in the chat box, not across
/// the whole screen) and the left column, the detail at its foot, takes the rows beside it. Stacked: AETHER's share of
/// what the radar and the quota band leave grows (`STACKED_DETAIL_SHARE_CHAT`). The same guarantees hold (inside `area`,
/// no overlap, none empty). With `chat` false this is the everyday layout described on `layout`.
#[cfg(test)] // the loop and the mouse go through `layout_with`, with the rows the input bar has
pub(crate) fn layout_for(area: Rect, chat: bool) -> Screen {
    layout_with(area, chat, 1, Fit::default())
}

/// Most rows the input bar grows to with a multiline draft (terminal-manager S2); past it the bar scrolls.
pub(crate) const INPUT_MAX_ROWS: u16 = 6;

/// `layout_for` with an input bar of `input_rows` rows (S2): one per line of the draft, between 1 and `INPUT_MAX_ROWS`,
/// and never so many that the body loses the 4 rows `MIN_HEIGHT` guarantees it. The rows come from the body, which
/// shrinks by them; every guarantee of `layout_for` holds.
/// `fit` is what the radar and the quota panel want to show (`Fit`, measured at `room`'s widths).
pub(crate) fn layout_with(area: Rect, chat: bool, input_rows: u16, fit: Fit) -> Screen {
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        return Screen::TooSmall(area);
    }
    // «Riel · Órbita» (bandeja-riel-orbita S8, S14), when it is the interface in use and the screen is wide enough.
    // The designs (`designs`) have a layout of their own where the screen has room for one, and this one under it.
    if super::interface::rail() {
        if let Some(panels) = super::designs::panels(area, chat, input_rows).or_else(|| rail(area, input_rows)) {
            return Screen::Panels(panels);
        }
    }
    let Rect { x, y, width, height } = area;
    let rows = input_rows.clamp(1, INPUT_MAX_ROWS).min(height - (MIN_HEIGHT - 1));
    let hud = Rect::new(x, y, width, HUD_ROWS);
    let (by, bh) = (y + HUD_ROWS, height - HUD_ROWS - rows);
    // Wide and chatting: the input bar is the foot of AETHER's column, so what is typed is in the chat box (the panel above it
    // gives the `rows` up) and the detail beside it takes the rows the bar no longer uses. Everyday (the bar then only shows
    // the keys of the radar, whose whole row is needed) and stacked (AETHER and the bar are both full width) it is the
    // full-width row at the bottom, as it always was.
    let mut input = Rect::new(x, y + height - rows, width, rows);
    let (radar, quota, detail, aether) = if width >= WIDE_FROM {
        // The chat is a column of the whole body on the right in both modes, so opening it moves no panel; the left
        // column stacks the radar and the quota panel, each as tall as what it shows (bounded), and the detail below
        // them takes the rest.
        // Their caps come from the body without the chat's bar, so opening the chat moves neither: only the detail at
        // the foot of the column takes the rows beside the bar.
        let side = side_width(width);
        let column = if chat { bh + rows } else { bh };
        if chat {
            input = Rect::new(x + side, y + height - rows, width - side, rows);
        }
        let radar_h = fitted(fit.radar, RADAR_MIN, radar_cap(bh));
        let quota_h = fitted(fit.quota, QUOTA_MIN, quota_cap(bh));
        (
            Rect::new(x, by, side, radar_h),
            Rect::new(x, by + radar_h, side, quota_h),
            Rect::new(x, by + radar_h + quota_h, side, column - radar_h - quota_h),
            Rect::new(x + side, by, width - side, bh),
        )
    } else {
        // Stacked, top to bottom: the radar as tall as its list (at most a quarter of what the quota band leaves), the
        // quota band, the detail and AETHER, which gets the larger share of what is left.
        let band = stacked_band(bh);
        let rest = bh - band;
        let radar_h = fitted(fit.radar, RADAR_MIN, (rest * STACKED_RADAR_QUARTERS / 4).max(1));
        let left = rest - radar_h;
        let share = if chat { STACKED_DETAIL_SHARE_CHAT } else { STACKED_DETAIL_SHARE };
        let detail_h = (left * share / 100).clamp(1, left - 1);
        (
            Rect::new(x, by, width, radar_h),
            Rect::new(x, by + radar_h, width, band),
            Rect::new(x, by + radar_h + band, width, detail_h),
            Rect::new(x, by + radar_h + band + detail_h, width, left - detail_h),
        )
    };
    Screen::Panels(Panels { hud, radar, quota, detail, aether, input })
}

/// From this width «Riel · Órbita» draws its own layout; under it, the classic narrow one (S14).
pub(crate) const RAIL_FROM: u16 = 100;
/// Minimum rail width before the wide conversation-first split can grow it.
pub(crate) const RAIL_W: u16 = 24;
/// Minimum orbit width; the sprite and its satellite markers use 28 columns.
pub(crate) const RIGHT_W: u16 = 28;
const RAIL_SHARE: u16 = 18;
const CHAT_SHARE: u16 = 64;
const RIGHT_SHARE: u16 = 18;
/// Cells a trail takes between the chat and its neighbour: the line and a cell of air on the chat's side.
const TRAIL_SIDE: u16 = 2;
/// Cells around each side panel apart from the side panel itself.
const RAIL_GUTTER: u16 = 1 + 1 + TRAIL_SIDE;
const RIGHT_GUTTER: u16 = TRAIL_SIDE + 1;
/// The chat's width from which the right column is beside it: the planet and the quotas never leave it narrower.
pub(crate) const CHAT_BESIDE: u16 = 80;
/// From this width the right column (the planet and the quotas) is on screen; under it the quotas are one line over
/// the chat (S14), which keeps their columns.
pub(crate) const RIGHT_FROM: u16 = RAIL_W + RAIL_GUTTER + CHAT_BESIDE + RIGHT_W + RIGHT_GUTTER;
/// The layout never gives the chat fewer columns than this (S14).
pub(crate) const CHAT_MIN: u16 = 60;
/// The fewest rows the rail layout is drawn in; under it, the classic one.
const RAIL_MIN_HEIGHT: u16 = 16;
/// The full orbit + project/activity + quota stack needs enough vertical room to keep each section distinct.
const RIGHT_MIN_HEIGHT: u16 = 28;
/// Rows from the top to the rail's list: a margin, the three rows of the pixel wordmark and a row of air.
const RAIL_TOP: u16 = 5;

/// Riel keeps its conversation without a HUD even with both side panels hidden.
/// Full-screen terminal and live panes have no visible conversation.
pub(crate) fn is_rail(p: &Panels) -> bool {
    p.hud.height == 0 && !p.aether.is_empty()
}

/// Whether the list of agents floats over the chat, as it does in the designs with no column for it: then it takes the
/// clicks and the wheel before what is under it.
pub(crate) fn floats(p: &Panels) -> bool {
    !p.radar.is_empty() && p.radar.intersects(p.aether)
}

/// The rail has fixed panel heights independent of the classic layout's measured `Fit`.
pub(super) fn rail_fits(area: Rect) -> bool {
    area.width >= RAIL_FROM && area.height >= RAIL_MIN_HEIGHT
}

/// «Riel · Órbita» (bandeja-riel-orbita S8, S14) for `area`, `None` under `RAIL_FROM` columns or `RAIL_MIN_HEIGHT`
/// rows. One sheet with no HUD row (`hud` is empty at the top, so `modal_body` starts at the top): left, the rail
/// (`RAIL_W`); right, from `RIGHT_FROM`, a column of `RIGHT_W` (the planet and the quotas), and under that width one
/// line over the chat for the quotas instead; between them the chat, which takes every column they leave (it grows
/// with the screen and is never under `CHAT_MIN`), its input box under it (the only box on the screen), as wide as the
/// chat, and a row of quiet hints under that. Nothing caps the width the conversation is read in: the user asked for
/// every column of it each time one did.
///
/// The chat and the rail are drawn without boxes, but `aether` and `radar` are given one cell larger on every side
/// than what is drawn, as if they had one: every hit-test that takes the inside of the panel's block (the chat's
/// transcript, its buttons, the selection, a click on the radar) lands where the frame drew. The screen's only lines
/// go round the chat: the rule under the row over the chat on `aether`'s top row, and a trail in the column right
/// before `aether` and in the one right after it, which part the chat from the rail and from the right column (the
/// cell of `aether` beside each is the air between the line and the chat). `quota` is the right
/// column, or the quota line, as drawn; `detail` is the floating detail (`sheet`), over the chat; `input` is the
/// text row(s) inside the box. No two of the others overlap.
pub(crate) fn rail(area: Rect, input_rows: u16) -> Option<Panels> {
    let Rect { x, y, width, height } = area;
    if !rail_fits(area) {
        return None;
    }
    let preference = columns::current();
    let (rail_w, right_w) = column_widths(width, preference.left, preference.right);
    let candidate_right_side = if right_w == 0 { 0 } else { right_w.saturating_add(RIGHT_GUTTER) };
    let rail_cap = width.saturating_sub(candidate_right_side.saturating_add(RAIL_GUTTER).saturating_add(CHAT_MIN));
    let rail_w = rail_w.min(rail_cap.max(RAIL_W));
    let left_side = if rail_w == 0 { 0 } else { rail_w.saturating_add(RAIL_GUTTER) };
    let right = right_w > 0 && width >= RIGHT_FROM && height >= RIGHT_MIN_HEIGHT
        && width.saturating_sub(left_side.saturating_add(candidate_right_side)) >= CHAT_BESIDE;
    let right_side = if right { candidate_right_side } else { 0 };
    // The chat is every column between the rail's side and the right column's (or the right margin, 1, without one).
    let chat_x = x.saturating_add(left_side);
    let chat_w = width.saturating_sub(left_side).saturating_sub(if right { right_side } else { 1 }).max(CHAT_MIN);
    debug_assert!(chat_w >= CHAT_MIN, "{width} columns leave the chat {chat_w}");
    // From the bottom: a margin row, the hints, the input box (its text rows and two borders), a row of air.
    let rows = input_rows.clamp(1, INPUT_MAX_ROWS).min(height.saturating_sub(RAIL_MIN_HEIGHT).saturating_add(1));
    let hints_y = y.saturating_add(height.saturating_sub(2));
    let box_y = hints_y.saturating_sub(rows).saturating_sub(2);
    // From the top: a margin row, the quota line (without the right column), the row over the chat and its rule.
    // In concentration (`columns::focused`) there is neither that row nor its rule: the conversation starts at once.
    let top = y.saturating_add(if columns::focused() { 2 } else if right { 3 } else { 4 });
    let chat = Rect::new(chat_x, top, chat_w, box_y.saturating_sub(1).saturating_sub(top));
    let quota = if right {
        Rect::new(x.saturating_add(width.saturating_sub(1).saturating_sub(right_w)), y.saturating_add(1), right_w, hints_y.saturating_sub(y).saturating_sub(1))
    } else if preference.right == 0 {
        Rect::new(chat_x, y.saturating_add(1), 0, 0)
    } else {
        Rect::new(chat_x, y.saturating_add(1), chat_w, 1)
    };
    let list = Rect::new(x.saturating_add(1), y.saturating_add(RAIL_TOP), rail_w, hints_y.saturating_sub(y).saturating_sub(RAIL_TOP));
    let aether = {
        let left_border = u16::from(rail_w > 0);
        let right_edge = chat.right().saturating_add(1).min(x.saturating_add(width));
        let left_edge = chat.x.saturating_sub(left_border);
        Rect::new(left_edge, chat.y.saturating_sub(1), right_edge.saturating_sub(left_edge), chat.height.saturating_add(2))
    };
    // The composer's box is as wide as the conversation over it: the inside of `aether`, as it is drawn. Its text row is
    // a border and a cell of air further in at each side (`input_box`).
    let input = Rect::new(aether.x.saturating_add(3), box_y.saturating_add(1), aether.width.saturating_sub(6), rows);
    Some(Panels {
        hud: Rect::new(x, y, width, 0),
        radar: if rail_w == 0 { Rect::new(x, y, 0, 0) } else { Rect::new(list.x.saturating_sub(1), list.y.saturating_sub(1), list.width.saturating_add(2), list.height.saturating_add(2)) },
        quota,
        detail: sheet(area),
        aether,
        input,
    })
}

/// The side columns track the user's wide-layout 18/64/18 split while preserving readable minimum widths.
fn column_widths(width: u16, left_share: u8, right_share: u8) -> (u16, u16) {
    let content = width.saturating_sub(RAIL_GUTTER + RIGHT_GUTTER);
    let left = (u32::from(content) * u32::from(left_share) / 100) as u16;
    // Give the right side the balance of the two rails' target share. This
    // leaves any fractional cell with the center instead of shrinking chat.
    let side_total = (u32::from(content) * u32::from(left_share.saturating_add(right_share)) / 100) as u16;
    let right = side_total.saturating_sub(left);
    (
        if left_share == 0 { 0 } else { left.max(RAIL_W) },
        if right_share == 0 { 0 } else { right.max(RIGHT_W) },
    )
}

/// The floating detail of the rail layout (S9): `SHEET_W`×`SHEET_H` at most, centred, two cells clear of every edge.
/// It covers the chat, so it is only on screen, and only takes clicks, while one of the detail's windows is open.
pub(crate) fn sheet(area: Rect) -> Rect {
    let width = SHEET_W.min(area.width.saturating_sub(4));
    let height = SHEET_H.min(area.height.saturating_sub(4));
    Rect::new(area.x + (area.width - width) / 2, area.y + (area.height - height) / 2, width, height)
}

/// The largest floating detail: the prototype's sheet.
pub(crate) const SHEET_W: u16 = 100;
pub(crate) const SHEET_H: u16 = 30;

/// The input box around the rail layout's `input` rows: a border and a cell of air on each side.
pub(crate) fn input_box(input: Rect) -> Rect {
    Rect::new(input.x.saturating_sub(2), input.y.saturating_sub(1), input.width + 4, input.height + 2)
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
    // «Riel · Órbita» (bandeja-riel-orbita S11): a zoomed terminal takes the whole screen, its one row of tabs on top;
    // no HUD row and no input row (the chat's input comes back with the chat, which unzooms).
    if zoom && super::interface::rail() {
        return Some(Attached { hud: Rect::new(x, y, width, 0), pane: area, aether: Rect::default(), input: Rect::new(x, y + height - 1, width, 0) });
    }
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
/// Default width of the compact suggestion list (cells, borders included).
const PREVIEW_MAX_WIDTH: u16 = 64;

/// The command preview hugs the composer's upper-left corner, at most six suggestions plus borders. It can cover
/// panels above the composer but never extends past the terminal body or into the HUD. Drawing and hit-testing share this.
pub(crate) fn preview_area(p: &Panels, rows: usize) -> Option<Rect> {
    preview_area_with_width(p, rows, PREVIEW_MAX_WIDTH)
}

pub(super) fn preview_area_with_width(p: &Panels, rows: usize, width: u16) -> Option<Rect> {
    if rows == 0 || p.input.is_empty() {
        return None;
    }
    // With an input but no HUD, the composer is Rail's bordered box, even when the live run hides the rail itself.
    let composer = if p.hud.height == 0 { input_box(p.input) } else { p.input };
    let room = composer.y.saturating_sub(p.hud.bottom());
    if composer.width < MIN_WIDTH || room < 3 {
        return None;
    }
    let height = (rows.min(PREVIEW_MAX_ROWS) as u16 + 2).min(room);
    if width <= PREVIEW_MAX_WIDTH || width <= composer.width {
        return Some(Rect::new(composer.x, composer.y - height, composer.width.min(width), height));
    }
    // Long, non-selectable usage hints may extend over the adjacent body panel.
    // Keep their whole syntax readable when the terminal has sufficient room,
    // without changing hit-testing/geometry for the compact selectable list.
    let mut left = composer.left();
    let mut right = composer.right();
    for panel in [p.hud, p.radar, p.quota, p.detail, p.aether] {
        if !panel.is_empty() {
            left = left.min(panel.left());
            right = right.max(panel.right());
        }
    }
    let width = width.min(right.saturating_sub(left));
    let x = composer.x.min(right.saturating_sub(width)).max(left);
    Some(Rect::new(x, composer.y - height, width, height))
}
