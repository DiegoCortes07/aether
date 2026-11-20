use super::*;

/// Inner cells the radar keeps at every wide size: room for a constellation with its alert line.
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

#[test]
fn wide_120x40_is_a_radar_and_quota_band_over_detail_45_and_aether_55() {
    let p = panels(120, 40);
    assert_eq!(p.hud, Rect::new(0, 0, 120, 1));
    assert_eq!(p.radar, Rect::new(0, 1, 78, 17));
    assert_eq!(p.quota, Rect::new(78, 1, 42, 17));
    assert_eq!(p.detail, Rect::new(0, 18, 54, 21));
    assert_eq!(p.aether, Rect::new(54, 18, 66, 21));
    assert_eq!(p.input, Rect::new(0, 39, 120, 1), "everyday the bar is the row of the radar's keys, the whole width");
}

#[test]
fn stacked_80x40_is_radar_quota_detail_aether_with_the_remainder_in_the_detail() {
    let p = panels(80, 40);
    assert_eq!(p.hud, Rect::new(0, 0, 80, 1));
    assert_eq!(p.radar, Rect::new(0, 1, 80, 11));
    assert_eq!(p.quota, Rect::new(0, 12, 80, 5));
    assert_eq!(p.detail, Rect::new(0, 17, 80, 11));
    assert_eq!(p.aether, Rect::new(0, 28, 80, 11));
    assert_eq!(p.input, Rect::new(0, 39, 80, 1));
    // The remainder rows go to the detail: 80x41 leaves one more.
    let q = panels(80, 41);
    assert_eq!((q.radar.height, q.quota.height, q.detail.height, q.aether.height), (11, 5, 12, 11));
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
    assert_eq!(b.radar.y, 1, "the radar and quota band is on top");
    assert_eq!(b.quota.y, b.radar.y, "quota sits beside the radar");
    assert!(b.radar.x == 0 && b.radar.x < b.quota.x && b.quota.x == b.radar.width);
    assert_eq!((b.detail.y, b.aether.y), (b.radar.y + b.radar.height, b.radar.y + b.radar.height), "detail and aether share the row under the band");
    assert!(b.detail.x == 0 && b.detail.x < b.aether.x && b.aether.x == 45);
    assert_eq!((b.radar.width, b.quota.width, b.detail.width, b.aether.width), (58, 42, 45, 55), "the quota panel's 42-column floor");
}

#[test]
fn the_wide_radar_keeps_room_for_its_cards_at_every_wide_width() {
    // The card needs MIN_WIDTH cells inside the border (card.rs); the quota takes 32 %, never under 42 columns (the
    // width of the chat layout's left column, tui-five-adjustments S2), so 100 columns leave 56.
    for w in 100..=300u16 {
        let p = panels(w, 40);
        assert!(usize::from(p.radar.width - 2) >= RADAR_ROOM, "{w}: radar {:?}", p.radar);
        assert_eq!(p.quota.width, (w * 32 / 100).max(42), "{w}");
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
    assert_eq!(p.radar.x, 7);
    assert_eq!(p.quota.x + p.quota.width, 127);
    assert_eq!(p.aether.x + p.aether.width, 127);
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
fn chat_mode_wide_gives_aether_a_column_of_the_whole_body_and_stacks_the_rest_beside_it() {
    // 120×40: body rows 1..39. AETHER: everything right of the left column, all 38 rows. The left column is as wide as the
    // everyday quota panel (42) and the quota panel keeps its everyday 17 rows (tui-five-adjustments S2); the radar and
    // the detail share the other 21, the remainder row in the detail.
    let p = chat_panels(120, 40);
    assert_eq!(p.aether, Rect::new(42, 1, 78, 38));
    assert_eq!(p.radar, Rect::new(0, 1, 42, 10));
    assert_eq!(p.quota, Rect::new(0, 11, 42, 17));
    assert_eq!(p.detail, Rect::new(0, 28, 42, 12));
    assert_eq!(p.input, Rect::new(42, 39, 78, 1), "the bar is the foot of the chat column");
    assert_eq!(p.hud, panels(120, 40).hud, "the HUD does not move");
    // «hacer mas amplio el chat»: nearly twice the cells of the everyday panel.
    let cells = |r: Rect| u32::from(r.width) * u32::from(r.height);
    assert!(cells(p.aether) * 10 >= cells(panels(120, 40).aether) * 18, "{:?} vs {:?}", p.aether, panels(120, 40).aether);
}

#[test]
fn chat_mode_stacked_gives_aether_half_of_what_the_quota_band_leaves() {
    // 80×40: body 38 rows, quota band 5, 33 left: AETHER 16, the radar 8 and the detail 9.
    let p = chat_panels(80, 40);
    assert_eq!(p.radar, Rect::new(0, 1, 80, 8));
    assert_eq!(p.quota, Rect::new(0, 9, 80, 5));
    assert_eq!(p.detail, Rect::new(0, 14, 80, 9));
    assert_eq!(p.aether, Rect::new(0, 23, 80, 16));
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

#[test]
fn the_preview_hugs_the_bottom_left_of_the_body_with_a_border_row_on_each_side() {
    let body = Rect::new(0, 1, 120, 28);
    assert_eq!(preview_area(body, 4), Some(Rect::new(0, 23, 64, 6)), "four rows, borders, bounded width, bottom of the body");
    assert_eq!(preview_area(body, 1), Some(Rect::new(0, 26, 64, 3)));
    assert_eq!(preview_area(body, 40), Some(Rect::new(0, 21, 64, 8)), "at most six rows");
    assert_eq!(preview_area(Rect::new(0, 1, 40, 10), 2), Some(Rect::new(0, 7, 40, 4)), "never wider than the body");
}

#[test]
fn a_short_or_narrow_body_gets_fewer_rows_or_none_and_never_leaves_the_body() {
    let body = Rect::new(0, 1, 30, 4);
    assert_eq!(preview_area(body, 4), Some(Rect::new(0, 1, 30, 4)), "two rows inside the borders");
    assert_eq!(preview_area(Rect::new(0, 1, 30, 3), 4), Some(Rect::new(0, 1, 30, 3)), "one row");
    assert_eq!(preview_area(Rect::new(0, 1, 30, 2), 4), None, "no room for a border and a row");
    assert_eq!(preview_area(Rect::new(0, 1, 12, 20), 4), None, "too narrow");
    assert_eq!(preview_area(Rect::new(0, 1, 80, 20), 0), None, "nothing to show");
    for (w, h) in [(20, 6), (21, 7), (39, 12), (80, 24), (200, 60)] {
        let Screen::Panels(p) = layout_for(area(w, h), true) else { panic!("{w}x{h}") };
        let body = Rect::new(p.hud.x, p.hud.y + p.hud.height, p.hud.width, p.input.y - p.hud.y - p.hud.height);
        for rows in 0..9 {
            if let Some(a) = preview_area(body, rows) {
                assert_eq!(a, a.intersection(body), "{w}x{h} rows {rows}");
                assert_eq!(a.y + a.height, p.input.y, "{w}x{h}: it ends right above the input row");
            }
        }
    }
}

// ---------- terminal-manager S2: the input bar grows with a multiline draft ----------

#[test]
fn the_input_bar_grows_one_row_per_line_up_to_six_taken_from_the_body() {
    for chat in [false, true] {
        let one = match layout_for(area(120, 40), chat) { Screen::Panels(p) => p, other => panic!("{other:?}") };
        for rows in 0..=9u16 {
            let Screen::Panels(p) = layout_with(area(120, 40), chat, rows) else { panic!("{rows}") };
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
        assert_eq!(layout_with(area(120, 40), chat, 1), layout_for(area(120, 40), chat), "one row is the layout as it was");
    }
}

#[test]
fn a_grown_input_bar_never_takes_the_rows_the_four_panels_need() {
    for w in [20u16, 60, 99, 100, 160, 300] {
        for h in [6u16, 7, 8, 9, 10, 12, 24, 60] {
            for chat in [false, true] {
                let Screen::Panels(p) = layout_with(area(w, h), chat, INPUT_MAX_ROWS) else { panic!("{w}x{h}") };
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
