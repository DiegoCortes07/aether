use super::*;

/// Inner cells the radar keeps at every wide size: the left column is never narrower than the detail grid needs.
const RADAR_ROOM: usize = 40;

fn area(w: u16, h: u16) -> Rect {
    Rect::new(0, 0, w, h)
}

fn panels(w: u16, h: u16) -> Panels {
    match layout(area(w, h)) {
        Screen::Panels(p) => p,
        other => panic!("{w}x{h}: {other:?}"),
    }
}

fn cells(r: Rect) -> u32 {
    u32::from(r.width) * u32::from(r.height)
}

/// chat-libre-segundo-plano S3: «lo escencial es SIEMPRE el chat, luego el detalle de los agentes, y poder tambien ver los
/// agentes en el radar (pero no tanto espacio como ahora)». At 120×40 the radar had a 78×17 band and AETHER 66×21.
#[test]
fn wide_120x40_is_the_chat_column_on_the_right_and_a_short_radar_over_the_quota_panel_and_the_detail() {
    let p = panels(120, 40);
    assert_eq!(p.hud, Rect::new(0, 0, 120, 1));
    assert_eq!(p.aether, Rect::new(50, 1, 70, 38), "the chat: the whole body on the right");
    assert_eq!(p.radar, Rect::new(0, 1, 50, 8), "the radar: its list (six rows by default) and its borders");
    assert_eq!(p.quota, Rect::new(0, 9, 50, 5), "the quota panel: its three compact rows");
    assert_eq!(p.detail, Rect::new(0, 14, 50, 25), "the detail: the rest of the column");
    assert_eq!(p.input, Rect::new(0, 39, 120, 1), "everyday the bar is the row of the radar's keys, the whole width");
    assert!(cells(p.radar) * 3 < 1326, "a third of the old band: {:?}", p.radar);
    assert!(cells(p.aether) > 2 * 1386 * 9 / 10, "nearly twice the old chat: {:?}", p.aether);
}

#[test]
fn stacked_80x40_is_a_short_radar_the_quota_band_then_the_detail_and_a_larger_aether() {
    let p = panels(80, 40);
    assert_eq!(p.hud, Rect::new(0, 0, 80, 1));
    assert_eq!(p.radar, Rect::new(0, 1, 80, 8));
    assert_eq!(p.quota, Rect::new(0, 9, 80, 5));
    assert_eq!(p.detail, Rect::new(0, 14, 80, 11));
    assert_eq!(p.aether, Rect::new(0, 25, 80, 14));
    assert_eq!(p.input, Rect::new(0, 39, 80, 1));
    let q = panels(80, 41);
    assert_eq!((q.radar.height, q.quota.height, q.detail.height, q.aether.height), (8, 5, 11, 15), "the rounding goes to AETHER");
}

/// S3: «hay que tener lo necesario para que se vea bien»: the radar is as tall as its list, never under two rows and its
/// borders, never over 3/10 of a wide body (a quarter of what the quota band leaves when stacked), and what it does not
/// take is the detail's; the chat does not change.
#[test]
fn the_radar_takes_the_rows_its_list_needs_and_gives_the_rest_to_the_detail() {
    let at = |w: u16, h: u16, radar: u16| match layout_with(area(w, h), false, 1, Fit { radar, quota: 3 }) {
        Screen::Panels(p) => p,
        other => panic!("{other:?}"),
    };
    let wide = |radar| at(120, 40, radar);
    assert_eq!(wide(1).radar.height, RADAR_MIN, "the empty notice still has a readable panel");
    assert_eq!((wide(2).radar.height, wide(5).radar.height, wide(9).radar.height), (4, 7, 11));
    assert_eq!(wide(60).radar.height, 11, "a long list scrolls in 3/10 of the body");
    assert_eq!(wide(2).detail.height, wide(9).detail.height + 7, "the rows the radar does not take are the detail's");
    assert_eq!(wide(2).aether, wide(60).aether, "the chat does not change with the list");
    assert_eq!((at(80, 40, 1).radar.height, at(80, 40, 3).radar.height, at(80, 40, 60).radar.height), (4, 5, 8));
    assert!(at(80, 40, 2).aether.height > at(80, 40, 60).aether.height, "stacked, a short list gives rows to the chat too");
}

/// S3: the chat is the largest panel and the detail the next, at every size and whatever the radar and quota panel want.
#[test]
fn the_chat_is_the_largest_panel_and_the_detail_the_next_at_every_size() {
    for w in (MIN_WIDTH..=300u16).step_by(7) {
        for h in (12..=100u16).step_by(3) {
            for chat in [false, true] {
                for (radar, quota) in [(0, 0), (1, 3), (6, 3), (14, 12), (200, 200)] {
                    let Screen::Panels(p) = layout_with(area(w, h), chat, 1, Fit { radar, quota }) else { panic!("{w}x{h}") };
                    assert!(cells(p.aether) >= cells(p.detail), "{w}x{h} chat {chat} fit {radar},{quota}: {p:?}");
                    assert!(cells(p.detail) >= cells(p.radar), "{w}x{h} chat {chat} fit {radar},{quota}: {p:?}");
                }
            }
        }
    }
}

#[test]
fn the_room_the_fit_is_measured_in_is_the_radar_and_the_quota_panel_inside_their_borders() {
    assert_eq!(room(area(120, 40), 1), Some(Room { radar_width: 48, quota_width: 48, quota_rows: 7 }));
    assert_eq!(room(area(80, 40), 1), Some(Room { radar_width: 78, quota_width: 78, quota_rows: 3 }));
    assert_eq!(room(area(MIN_WIDTH - 1, 40), 1), None);
    for (w, h) in [(120u16, 40u16), (100, 30), (80, 40), (300, 90)] {
        let Screen::Panels(p) = layout_for(area(w, h), false) else { panic!() };
        let r = room(area(w, h), 1).unwrap();
        assert_eq!((r.radar_width, r.quota_width), (p.radar.width - 2, p.quota.width - 2), "{w}x{h}");
        let tall = layout_with(area(w, h), false, 1, Fit { radar: 6, quota: 500 });
        let Screen::Panels(tall) = tall else { panic!() };
        assert_eq!(tall.quota.height - 2, r.quota_rows, "{w}x{h}: the quota panel's cap");
    }
}

#[test]
fn a_short_stacked_screen_gives_the_quota_a_smaller_band() {
    // Below 20 body rows the band is a fifth of the body (at least one row): three one-row providers do not fit
    // there, the panel then shows what fits (the compact rows of quota.rs).
    assert_eq!(panels(80, 21).quota.height, 3);
    assert_eq!(panels(80, 12).quota.height, 2);
    assert_eq!(panels(80, 6).quota.height, 1);
    assert_eq!(panels(80, 22).quota.height, 5);
}

#[test]
fn breakpoint_is_99_stacked_100_side_by_side() {
    let (a, b) = (panels(99, 30), panels(100, 30));
    assert_eq!((a.radar.x, a.quota.x, a.detail.x, a.aether.x), (0, 0, 0, 0), "stacked share the left edge");
    assert!(a.radar.y < a.quota.y && a.quota.y < a.detail.y && a.detail.y < a.aether.y);
    assert_eq!((b.radar.x, b.quota.x, b.detail.x), (0, 0, 0), "the left column");
    assert_eq!((b.radar.y, b.quota.y, b.detail.y), (1, 1 + b.radar.height, 1 + b.radar.height + b.quota.height), "radar, quota, detail");
    assert_eq!(b.aether, Rect::new(42, 1, 58, 28), "AETHER: the rest of the width, the whole body");
    assert_eq!((b.radar.width, b.quota.width, b.detail.width), (42, 42, 42), "the column's 42-column floor");
}

#[test]
fn the_wide_left_column_keeps_room_for_the_detail_grid_and_gives_every_extra_column_past_64_to_the_chat() {
    // The detail's grid needs 40 inner cells (detail.rs); the column is 42 % of the width, between 42 and 64 columns.
    for w in 100..=300u16 {
        let p = panels(w, 40);
        assert!(usize::from(p.radar.width - 2) >= RADAR_ROOM, "{w}: radar {:?}", p.radar);
        assert_eq!(p.detail.width, (w * 42 / 100).clamp(42, 64), "{w}");
        assert_eq!((p.radar.width, p.quota.width), (p.detail.width, p.detail.width), "{w}");
        assert_eq!(p.aether.width, w - p.detail.width, "{w}");
    }
}

#[test]
fn tiny_sizes_use_a_single_notice_area() {
    for (w, h) in [(0, 0), (1, 1), (19, 40), (120, 5), (19, 5), (MIN_WIDTH - 1, 100)] {
        assert_eq!(layout(area(w, h)), Screen::TooSmall(area(w, h)), "{w}x{h}");
    }
    assert!(matches!(layout(area(MIN_WIDTH, MIN_HEIGHT)), Screen::Panels(_)));
}

#[test]
fn a_shifted_origin_is_respected() {
    let origin = Rect::new(7, 3, 120, 40);
    let Screen::Panels(p) = layout(origin) else { panic!() };
    assert_eq!(p.hud, Rect::new(7, 3, 120, 1));
    assert_eq!(p.input, Rect::new(7, 42, 120, 1));
    assert_eq!((p.radar.x, p.quota.x, p.detail.x), (7, 7, 7));
    assert_eq!(p.aether.x + p.aether.width, 127);
    assert_eq!(p.aether.y, 4);
}

fn overlap(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

#[test]
fn every_size_up_to_300x100_stays_inside_without_overlap_or_empty_rects() {
    for w in 1..=300u16 {
        for h in 1..=100u16 {
            let a = area(w, h);
            for chat in [false, true] {
            match layout_for(a, chat) {
                Screen::TooSmall(r) => {
                    assert_eq!(r, a);
                    assert!(w < MIN_WIDTH || h < MIN_HEIGHT, "{w}x{h}");
                }
                Screen::Panels(p) => {
                    assert!(w >= MIN_WIDTH && h >= MIN_HEIGHT, "{w}x{h}");
                    let all = [p.hud, p.radar, p.quota, p.detail, p.aether, p.input];
                    for (i, r) in all.iter().enumerate() {
                        assert!(r.width > 0 && r.height > 0, "{w}x{h} empty {r:?}");
                        assert!(r.x + r.width <= w && r.y + r.height <= h, "{w}x{h} outside {r:?}");
                        for o in &all[i + 1..] {
                            assert!(!overlap(*r, *o), "{w}x{h}: {r:?} overlaps {o:?}");
                        }
                    }
                    // The panels plus HUD and input tile the area exactly.
                    let cells: u32 = all.iter().map(|r| u32::from(r.width) * u32::from(r.height)).sum();
                    assert_eq!(cells, u32::from(w) * u32::from(h), "{w}x{h} leaves gaps");
                }
            }
            }
        }
    }
}

// ---------- the chat layout (T20c, S27) ----------

fn chat_panels(w: u16, h: u16) -> Panels {
    match layout_for(area(w, h), true) {
        Screen::Panels(p) => p,
        other => panic!("{w}x{h}: {other:?}"),
    }
}

#[test]
fn chat_mode_wide_keeps_every_panel_where_it_was_and_puts_the_bar_at_the_foot_of_the_chat() {
    // 120×40: the chat column is the everyday one; the bar leaves the bottom row to the detail beside it.
    let (day, p) = (panels(120, 40), chat_panels(120, 40));
    assert_eq!(p.aether, Rect::new(50, 1, 70, 38));
    assert_eq!((p.aether, p.radar, p.quota), (day.aether, day.radar, day.quota), "opening the chat moves nothing");
    assert_eq!(p.detail, Rect::new(0, 14, 50, 26), "the detail runs to the bottom row");
    assert_eq!(p.input, Rect::new(50, 39, 70, 1), "the bar is the foot of the chat column");
    assert_eq!(p.hud, day.hud, "the HUD does not move");
}

#[test]
fn chat_mode_stacked_gives_aether_more_of_what_the_radar_and_the_quota_band_leave() {
    // 80×40: body 38 rows, quota band 5, radar 8: of the 25 left the detail takes 35 % and AETHER the rest.
    let p = chat_panels(80, 40);
    assert_eq!(p.radar, Rect::new(0, 1, 80, 8));
    assert_eq!(p.quota, Rect::new(0, 9, 80, 5));
    assert_eq!(p.detail, Rect::new(0, 14, 80, 8));
    assert_eq!(p.aether, Rect::new(0, 22, 80, 17));
    assert!(p.aether.height > panels(80, 40).aether.height);
}

#[test]
fn the_radar_keeps_room_for_its_cards_beside_the_chat_at_every_wide_width() {
    for w in 100..=300u16 {
        let p = chat_panels(w, 40);
        assert!(usize::from(p.radar.width - 2) >= RADAR_ROOM, "{w}: radar {:?}", p.radar);
    }
}

#[test]
fn without_chat_the_layout_is_the_everyday_one() {
    for (w, h) in [(120, 40), (100, 30), (80, 40), (20, 6), (10, 3)] {
        assert_eq!(layout_for(area(w, h), false), layout(area(w, h)), "{w}x{h}");
    }
}

// ---- T21b: the command preview sits just above the input bar ----

fn preview_with_room(width: u16, height: u16, rows: usize) -> Option<Rect> {
    let p = Panels {
        hud: Rect::new(0, 0, 120, 1),
        input: Rect::new(0, 1 + height, width, 1),
        ..panels(120, 30)
    };
    preview_area(&p, rows)
}

#[test]
fn the_preview_hugs_the_composer_with_a_border_row_on_each_side() {
    assert_eq!(preview_with_room(120, 28, 4), Some(Rect::new(0, 23, 64, 6)), "four rows, borders, bounded width, above the composer");
    assert_eq!(preview_with_room(120, 28, 1), Some(Rect::new(0, 26, 64, 3)));
    assert_eq!(preview_with_room(120, 28, 40), Some(Rect::new(0, 21, 64, 8)), "at most six rows");
    assert_eq!(preview_with_room(40, 10, 2), Some(Rect::new(0, 7, 40, 4)), "never wider than the composer");
}

#[test]
fn long_usage_hints_expand_within_the_terminal_body() {
    let mut p = Panels {
        hud: Rect::new(0, 0, 180, 1),
        input: Rect::new(0, 29, 180, 1),
        ..panels(180, 30)
    };
    assert_eq!(preview_area_with_width(&p, 1, 150), Some(Rect::new(0, 26, 150, 3)));
    p.input = Rect::new(90, 29, 90, 1);
    assert_eq!(preview_area_with_width(&p, 1, 150), Some(Rect::new(30, 26, 150, 3)));
    assert_eq!(preview_area_with_width(&p, 1, 64), Some(Rect::new(90, 26, 64, 3)));
    assert_eq!(preview_area_with_width(&p, 1, 250), Some(Rect::new(0, 26, 180, 3)));
}

#[test]
fn a_short_or_narrow_body_gets_fewer_rows_or_none_and_never_leaves_the_body() {
    assert_eq!(preview_with_room(30, 4, 4), Some(Rect::new(0, 1, 30, 4)), "two rows inside the borders");
    assert_eq!(preview_with_room(30, 3, 4), Some(Rect::new(0, 1, 30, 3)), "one row");
    assert_eq!(preview_with_room(30, 2, 4), None, "no room for a border and a row");
    assert_eq!(preview_with_room(12, 20, 4), None, "too narrow");
    assert_eq!(preview_with_room(80, 20, 0), None, "nothing to show");
    for (w, h) in [(20, 6), (21, 7), (39, 12), (80, 24), (200, 60)] {
        let Screen::Panels(p) = layout_for(area(w, h), true) else { panic!("{w}x{h}") };
        let above_composer = Rect::new(p.input.x, p.hud.bottom(), p.input.width, p.input.y - p.hud.bottom());
        for rows in 0..9 {
            if let Some(a) = preview_area(&p, rows) {
                assert_eq!(a, a.intersection(above_composer), "{w}x{h} rows {rows}");
                assert_eq!((a.x, a.bottom()), (p.input.x, p.input.y), "{w}x{h}: flush with the composer");
            }
        }
    }
}

#[test]
fn the_preview_tracks_an_attached_terminals_multiline_composer() {
    for (w, x, width) in [(80, 9, 64), (120, 84, 45)] {
        let p = attached(Rect::new(9, 8, w, 40), 4, false).unwrap().panels();
        assert_eq!(preview_area(&p, 6), Some(Rect::new(x, 36, width, 8)), "{w} columns");
    }
    use crate::tui::interface::{self, Interface::{Classic, Rail}};
    interface::set(Rail);
    let zoomed = attached(Rect::new(9, 8, 120, 40), 4, true).unwrap().panels();
    interface::set(Classic);
    assert_eq!(preview_area(&zoomed, 6), None, "no popup without a visible composer");
}

// ---------- terminal-manager S2: the input bar grows with a multiline draft ----------

#[test]
fn the_input_bar_grows_one_row_per_line_up_to_six_taken_from_the_body() {
    for chat in [false, true] {
        let one = match layout_for(area(120, 40), chat) { Screen::Panels(p) => p, other => panic!("{other:?}") };
        for rows in 0..=9u16 {
            let Screen::Panels(p) = layout_with(area(120, 40), chat, rows, Fit::default()) else { panic!("{rows}") };
            let grown = rows.clamp(1, INPUT_MAX_ROWS);
            // Chatting, wide, the bar is the foot of AETHER's column and the detail beside it runs to the bottom; otherwise the bar
            // is the whole bottom row and the body ends right above it.
            let x = if chat { p.aether.x } else { 0 };
            assert_eq!(p.input, Rect::new(x, 40 - grown, 120 - x, grown), "chat {chat}, {rows} rows: the bar ends at the bottom");
            assert_eq!(p.hud, one.hud, "the HUD does not move");
            assert_eq!(p.aether.y + p.aether.height, p.input.y, "chat {chat}, {rows} rows: the chat ends right above the bar");
            let bottom = [p.radar, p.quota, p.aether].iter().map(|r| r.y + r.height).max().unwrap();
            assert_eq!(bottom, p.input.y, "chat {chat}, {rows} rows: the body ends right above the bar");
            assert_eq!(p.detail.y + p.detail.height, if chat { 40 } else { p.input.y }, "chat {chat}, {rows} rows: the detail");
        }
        assert_eq!(layout_with(area(120, 40), chat, 1, Fit::default()), layout_for(area(120, 40), chat), "one row is the layout as it was");
    }
}

#[test]
fn a_grown_input_bar_never_takes_the_rows_the_four_panels_need() {
    for w in [20u16, 60, 99, 100, 160, 300] {
        for h in [6u16, 7, 8, 9, 10, 12, 24, 60] {
            for chat in [false, true] {
                let Screen::Panels(p) = layout_with(area(w, h), chat, INPUT_MAX_ROWS, Fit::default()) else { panic!("{w}x{h}") };
                assert_eq!(p.input.height, INPUT_MAX_ROWS.min(h - (MIN_HEIGHT - 1)), "{w}x{h}");
                let all = [p.hud, p.radar, p.quota, p.detail, p.aether, p.input];
                for (i, r) in all.iter().enumerate() {
                    assert!(r.width > 0 && r.height > 0, "{w}x{h} chat {chat}: empty {r:?}");
                    assert!(r.x + r.width <= w && r.y + r.height <= h, "{w}x{h} outside {r:?}");
                    assert!(all[i + 1..].iter().all(|o| !overlap(*r, *o)), "{w}x{h}: {r:?} overlaps");
                }
                let cells: u32 = all.iter().map(|r| u32::from(r.width) * u32::from(r.height)).sum();
                assert_eq!(cells, u32::from(w) * u32::from(h), "{w}x{h} leaves gaps");
            }
        }
    }
}

// ---------- tui-five-adjustments S2: the quota panel does not move its size when the chat opens ----------

#[test]
fn the_quota_panel_keeps_its_size_when_the_chat_layout_takes_over() {
    // «Ajusta el panel de cuotas para que no se comprima ni se deforme al abrir o desplegar el chat.»
    for w in [20u16, 60, 99, 100, 110, 120, 131, 132, 160, 200, 300] {
        for h in [6u16, 8, 12, 24, 34, 40, 60] {
            let (Screen::Panels(day), Screen::Panels(chat)) = (layout_for(area(w, h), false), layout_for(area(w, h), true)) else { continue };
            assert_eq!((chat.quota.width, chat.quota.height), (day.quota.width, day.quota.height), "{w}x{h}: {:?} vs {:?}", day.quota, chat.quota);
        }
    }
}

// ---------- an attached terminal (terminal-manager S9) ----------

#[test]
fn an_attached_terminal_takes_the_radar_side_and_aether_keeps_a_column_with_the_input_under_it() {
    let l = attached(area(120, 40), 1, false).unwrap();
    assert_eq!(l.hud, Rect::new(0, 0, 120, 1));
    assert_eq!(l.pane, Rect::new(0, 1, 75, 39));
    assert_eq!(l.aether, Rect::new(75, 1, 45, 38));
    assert_eq!(l.input, Rect::new(75, 39, 45, 1));
    // A multiline draft grows the input into AETHER's column, never into the pane: the child is not resized.
    let grown = attached(area(120, 40), 4, false).unwrap();
    assert_eq!((grown.pane, grown.aether.height, grown.input), (l.pane, 35, Rect::new(75, 36, 45, 4)));
    let stacked = attached(area(80, 40), 1, false).unwrap();
    assert_eq!((stacked.pane, stacked.aether, stacked.input), (Rect::new(0, 1, 80, 23), Rect::new(0, 24, 80, 15), Rect::new(0, 39, 80, 1)));
    let zoomed = attached(area(120, 40), 3, true).unwrap();
    assert_eq!((zoomed.pane, zoomed.aether, zoomed.input), (Rect::new(0, 1, 120, 38), Rect::default(), Rect::new(0, 39, 120, 1)));
    let p = l.panels();
    assert_eq!((p.radar, p.quota, p.detail), (Rect::default(), Rect::default(), Rect::default()), "nothing of the board is on screen");
    assert!(attached(area(MIN_WIDTH - 1, 40), 1, false).is_none() && attached(area(80, MIN_HEIGHT - 1), 1, false).is_none());
}

#[test]
fn every_attached_size_up_to_300x100_stays_inside_without_overlap_or_gaps() {
    for w in MIN_WIDTH..=300u16 {
        for h in MIN_HEIGHT..=100u16 {
            for (rows, zoom) in [(1, false), (INPUT_MAX_ROWS, false), (1, true)] {
                let l = attached(area(w, h), rows, zoom).unwrap_or_else(|| panic!("{w}x{h}"));
                let all: Vec<Rect> = [l.hud, l.pane, l.aether, l.input].into_iter().filter(|r| !r.is_empty()).collect();
                assert_eq!(all.len(), if zoom { 3 } else { 4 }, "{w}x{h} {zoom}: {l:?}");
                for (i, r) in all.iter().enumerate() {
                    assert!(r.x + r.width <= w && r.y + r.height <= h, "{w}x{h} outside {r:?}");
                    for o in &all[i + 1..] {
                        assert!(!overlap(*r, *o), "{w}x{h}: {r:?} overlaps {o:?}");
                    }
                }
                let cells: u32 = all.iter().map(|r| u32::from(r.width) * u32::from(r.height)).sum();
                assert_eq!(cells, u32::from(w) * u32::from(h), "{w}x{h} {zoom} leaves gaps");
            }
        }
    }
}

#[test]
fn the_chat_beside_an_attached_terminal_gets_more_than_the_quota_panels_width() {
    // 38 % of the width (the quota panel's 32 % was less), never under its 42-column floor; the pane keeps the rest.
    for w in 100..=300u16 {
        let a = attached(area(w, 40), 1, false).expect("attached");
        assert_eq!(a.aether.width, quota_width(w).max(w * 38 / 100), "{w}");
        assert_eq!(a.pane.width + a.aether.width, w, "{w}: the pane keeps the rest");
    }
}

#[test]
fn reliability_wrapped_paste_renders_and_keeps_the_cursor_visible() {
    use crate::tui::{keys::{Action, Focus, State}, render_board_chat, screen_for, Picker};
    use ratatui::{backend::{Backend, TestBackend}, Terminal};
    let mut state = State::default();
    state.focus = Focus::Input;
    let draft = format!("start words {}\nfinish", "x".repeat(145));
    assert_eq!(state.paste(&draft), Action::Redraw);
    assert_eq!(state.text(), draft);
    let mut terminal = Terminal::new(TestBackend::new(32, 24)).unwrap();
    let body = Rect::new(0, 0, 32, 24);
    let Screen::Panels(p) = screen_for(body, &state) else { panic!("no panels") };
    assert_eq!(p.input.height, INPUT_MAX_ROWS);
    terminal.draw(|frame| render_board_chat(frame, &state, None, None, &Picker::default(), None)).unwrap();
    let cursor = terminal.backend_mut().get_cursor_position().unwrap();
    assert!(p.input.contains(cursor));
    let buf = terminal.backend().buffer();
    let row = |y| (0..32).map(|x| buf[(x, y)].symbol()).collect::<String>();
    assert!(row(cursor.y).contains("finish"));
    assert!(row(cursor.y - 1).contains("xxxx"));
    assert!(!row(p.input.y).contains("start"), "overflow follows the cursor");
    state.cursor = 0;
    terminal.draw(|frame| render_board_chat(frame, &state, None, None, &Picker::default(), None)).unwrap();
    let cursor = terminal.backend_mut().get_cursor_position().unwrap();
    assert_eq!(cursor.y, p.input.y);
    assert_eq!(terminal.backend().buffer()[cursor].symbol(), "s");
}

/// «Riel · Órbita» on for this test thread (`interface` keeps it per thread under test); back to classic when dropped.
struct Rail;
impl Rail {
    fn on() -> Self {
        crate::tui::interface::set(crate::tui::interface::Interface::Rail);
        Rail
    }
}
impl Drop for Rail {
    fn drop(&mut self) {
        crate::tui::interface::set(crate::tui::interface::Interface::Classic);
    }
}

/// The inside of a rail rect, where it is drawn (the rects are one cell larger on every side: `layout::rail`).
fn drawn_in(r: Rect) -> Rect {
    Rect::new(r.x + 1, r.y + 1, r.width - 2, r.height - 2)
}

/// bandeja-riel-orbita S8, as it is since the chat takes the room: at 140 columns a rail of 24, the chat with every
/// column between the rail and the right column but the two trails' (81) and a right column of 28; no HUD row and no
/// boxes but the input's.
#[test]
fn the_rail_at_140_columns_is_a_rail_of_24_a_right_column_of_28_and_the_chat_between_them_with_no_hud_row() {
    let _rail = Rail::on();
    let p = panels(140, 44);
    assert!(is_rail(&p));
    assert_eq!(p.hud, Rect::new(0, 0, 140, 0), "no HUD row");
    assert_eq!(drawn_in(p.radar), Rect::new(1, 5, 24, 37), "the rail: under the brand, to the hints' row");
    assert_eq!(drawn_in(p.aether), Rect::new(28, 3, 81, 35), "the chat: a trail and its air past the rail, the same before the right column, under its rule and down to the input box");
    assert_eq!((p.radar.right(), p.aether.x, p.aether.right(), p.quota.x), (26, 27, 110, 111), "a free column on each side of the chat's rect: the trails'");
    assert_eq!(p.quota, Rect::new(111, 1, 28, 41), "the right column");
    assert_eq!(p.input, Rect::new(30, 40, 77, 1), "one row of text inside the box");
    assert_eq!(input_box(p.input), Rect::new(28, 39, 81, 3), "the box is as wide as the chat");
    assert_eq!(p.detail, Rect::new(20, 7, 100, 30), "the detail is a sheet floating in the middle");
}

#[test]
fn the_wide_rail_uses_the_conversation_focused_18_64_18_column_balance() {
    let _rail = Rail::on();
    let p = panels(240, 48);
    let inner_radar = drawn_in(p.radar).width;
    let chat = drawn_in(p.aether).width;
    let right = p.quota.width;
    let total = u32::from(inner_radar + chat + right);
    let share = |part: u16| u32::from(part) * 100 / total;
    assert!((14..=22).contains(&share(inner_radar)), "left share: {}% ({p:?})", share(inner_radar));
    assert!((58..=70).contains(&share(chat)), "chat share: {}% ({p:?})", share(chat));
    assert!((14..=22).contains(&share(right)), "right share: {}% ({p:?})", share(right));
}

#[test]
fn a_short_rail_keeps_quotas_as_a_compact_line_instead_of_crushing_the_orbit_stack() {
    let _rail = Rail::on();
    for height in 16..28 {
        let p = panels(180, height);
        assert_eq!(p.quota.height, 1, "{height} rows: {:?}", p.quota);
        assert!(drawn_in(p.aether).width >= CHAT_MIN, "{height} rows: {:?}", p.aether);
    }
}

/// S14, as it is since the chat takes the room: the right column is on screen only where the chat keeps 80 columns
/// beside it (from 138); under that the quotas are one line over the chat; under 100, the classic narrow layout; the
/// chat is never under 60.
#[test]
fn under_138_the_quotas_are_a_line_over_the_chat_under_100_the_classic_narrow_layout_and_the_chat_never_under_60() {
    let _rail = Rail::on();
    assert_eq!(RIGHT_FROM, 139);
    let p = panels(110, 40);
    assert!(is_rail(&p));
    assert_eq!(p.quota, Rect::new(28, 1, 81, 1), "one line over the chat");
    assert_eq!(drawn_in(p.aether), Rect::new(28, 4, 81, 30), "the chat under it and its rule, every column but the rail's");
    assert_eq!(drawn_in(panels(138, 40).aether).width, 109, "the last width without the right column");
    assert_eq!(drawn_in(panels(139, 40).aether).width, CHAT_BESIDE, "the first with it: the chat keeps 80");
    let p = panels(96, 40);
    assert!(!is_rail(&p), "under 100 columns: the classic layout");
    assert_eq!(p.hud.height, HUD_ROWS);
    assert!(!is_rail(&panels(140, 15)), "too short for the rail: the classic layout");
    for width in RAIL_FROM..=320 {
        let p = panels(width, 40);
        let chat = drawn_in(p.aether);
        assert!(chat.width >= CHAT_MIN, "{width}: {chat:?}");
        assert_eq!(p.quota.height > 1, width >= RIGHT_FROM, "{width}: the right panel replaces the quota line");
        if width >= RIGHT_FROM {
            assert!(p.quota.width >= RIGHT_W, "{width}: the right panel keeps its readable minimum");
        }
        // Nothing overlaps and everything is on screen.
        let parts = [p.radar, p.aether, input_box(p.input), p.quota];
        for (i, a) in parts.iter().enumerate() {
            assert!(a.x + a.width <= width && a.y + a.height <= 40, "{width}: {a:?}");
            for b in &parts[i + 1..] {
                assert!(a.intersection(*b).is_empty(), "{width}: {a:?} and {b:?}");
            }
        }
    }
}

/// The chat is what the screen is for: it keeps most of the width, grows monotonically, and the five-share split keeps
/// the side rails on their respective edges.
#[test]
fn the_chat_has_most_of_the_width_at_every_size_and_grows_with_the_screen() {
    let _rail = Rail::on();
    let mut previous = 0;
    for width in RAIL_FROM..=320 {
        let p = panels(width, 40);
        let chat = drawn_in(p.aether);
        assert!(u32::from(chat.width) * 2 > u32::from(width), "{width}: the chat has {}", chat.width);
        assert!(chat.x >= drawn_in(p.radar).right(), "{width}: the center follows the rail");
        assert!(chat.x - drawn_in(p.radar).right() < RAIL_GUTTER, "{width}: the gutter stays compact");
        if width == RIGHT_FROM {
            assert_eq!(chat.width, CHAT_BESIDE, "the orbit becomes visible without squeezing the chat");
        } else {
            assert!(chat.width >= previous, "{width}: center width does not shrink within a layout");
        }
        previous = chat.width;
        if p.quota.height > 1 {
            assert_eq!(chat.right() + RIGHT_GUTTER - 1, p.quota.x, "{width}: the right panel stays on its edge");
        } else {
            assert_eq!(chat.right() + 1, width, "{width}: the chat keeps the right margin");
        }
    }
    let wide = drawn_in(panels(240, 40).aether).width;
    assert!(wide >= 140 && wide <= 160, "18/64/18 leaves the center the largest share: {wide}");
}

/// A wider screen widens the chat and the right column keeps the right edge; a draft of several lines grows the box
/// upwards and the chat gives the rows.
#[test]
fn a_wider_screen_widens_the_chat_and_a_draft_of_several_lines_grows_the_box_upwards() {
    let _rail = Rail::on();
    let p = panels(160, 44);
    assert_eq!(drawn_in(p.aether), Rect::new(31, 3, 98, 35), "the conversation-focused split leaves most width to chat");
    assert_eq!(p.quota.x, 131, "the right column keeps the right edge");
    assert_eq!(input_box(p.input), Rect::new(31, 39, 98, 3), "and the input box follows the chat");
    let Screen::Panels(p) = layout_with(area(140, 44), true, 3, Fit::default()) else { panic!() };
    assert_eq!(p.input, Rect::new(30, 38, 77, 3));
    assert_eq!(input_box(p.input), Rect::new(28, 37, 81, 5));
    assert_eq!(drawn_in(p.aether).height, 33);
}
