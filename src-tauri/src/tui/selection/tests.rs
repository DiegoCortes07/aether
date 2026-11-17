use super::*;
use ratatui::layout::Rect;

fn buffer(rows: &[&str]) -> Buffer {
    let width = rows.iter().map(|r| Span::raw(*r).width()).max().unwrap_or(0) as u16;
    let mut buf = Buffer::empty(Rect::new(0, 0, width, rows.len() as u16));
    for (y, row) in rows.iter().enumerate() {
        buf.set_string(0, y as u16, row, ratatui::style::Style::new());
    }
    buf
}

fn drag(from: (u16, u16), to: (u16, u16)) -> Selection {
    let mut s = Selection::new(Position::new(from.0, from.1));
    s.extend(Position::new(to.0, to.1));
    s
}

#[test]
fn a_press_without_a_drag_selects_nothing() {
    let s = Selection::new(Position::new(3, 1));
    assert!(s.is_empty() && !s.contains(Position::new(3, 1)));
    assert_eq!(s.text(&buffer(&["hola mundo", "adiós"])), "");
}

#[test]
fn a_drag_on_one_row_selects_the_cells_between_both_ends_whichever_way_it_goes() {
    let buf = buffer(&["hola mundo cruel"]);
    assert_eq!(drag((5, 0), (9, 0)).text(&buf), "mundo");
    assert_eq!(drag((9, 0), (5, 0)).text(&buf), "mundo", "dragging to the left selects the same cells");
}

#[test]
fn a_drag_over_rows_selects_in_reading_order_and_drops_the_blank_end_of_each_row() {
    let buf = buffer(&["primera línea      ", "segunda línea", "tercera línea"]);
    assert_eq!(drag((8, 0), (6, 2)).text(&buf), "línea\nsegunda línea\ntercera");
    assert_eq!(drag((6, 2), (8, 0)).text(&buf), "línea\nsegunda línea\ntercera", "bottom-up gives the same text");
}

#[test]
fn a_wide_character_is_copied_once() {
    let buf = buffer(&["a界b"]);
    assert_eq!(drag((0, 0), (3, 0)).text(&buf), "a界b");
}

#[test]
fn painting_reverses_exactly_the_selected_cells() {
    let mut buf = buffer(&["abcdef", "ghijkl"]);
    drag((4, 0), (1, 1)).paint(&mut buf);
    let reversed: Vec<(u16, u16)> = (0..2).flat_map(|y| (0..6).map(move |x| (x, y))).filter(|&(x, y)| buf[(x, y)].modifier.contains(Modifier::REVERSED)).collect();
    assert_eq!(reversed, [(4, 0), (5, 0), (0, 1), (1, 1)]);
}

#[test]
fn wheel_drag_copies_offscreen_history_both_directions() {
    use crate::tui::*;
    use crossterm::event::{KeyEvent, KeyModifiers, MouseEvent};
    use ratatui::backend::TestBackend;
    use std::cell::RefCell;
    use std::collections::VecDeque;
    for width in [80, 140, 180] {
        for reverse in [false, true] {
            let area = Rect::new(0, 0, width, 24);
            let Screen::Panels(p) = layout_for(area, true) else { panic!("panels") };
            let inner = theme::block(AETHER_TITLE).inner(p.aether);
            let body = universe::layout(inner).body;
            let panel = Panel::unavailable(&(0..90).map(|i| format!("row{i:02}")).collect::<Vec<_>>().join("\n"));
            let mut terminal = Terminal::new(TestBackend::new(width, 24)).unwrap();
            // First draw records the viewport, just as the loop does before accepting input.
            let mut state = State::default();
            state.focus = Focus::Input;
            terminal.draw(|f| render_board_chat(f, &state, None, None, &Picker::default(), Some(&panel))).unwrap();
            let transcript = panel.transcript_area(inner).unwrap();
            let x = transcript.x + 1;
            let y = if reverse { transcript.top() } else { transcript.bottom() - 1 };
            let step = if reverse { 3 } else { -3 };
            let offset = if reverse { 0 } else { 12 };
            let lines = chat::window(panel.log(), body.width as usize, usize::MAX, 0);
            let top = lines.len() - transcript.height as usize - offset;
            let anchor = top + (y - transcript.y) as usize;
            let head = (anchor as isize - 2 * step) as usize;
            let (lo, hi) = (anchor.min(head), anchor.max(head));
            let expected = lines[lo..=hi].iter().enumerate().map(|(i, line)| {
                let text = line.to_string();
                let from = if i == 0 { 1 } else { 0 };
                let to = if i == hi - lo { 2 } else { text.chars().count() };
                text.chars().skip(from).take(to.saturating_sub(from)).collect::<String>().trim_end().to_owned()
            }).collect::<Vec<_>>().join("\n");
            let mouse = |kind| Event::Mouse(MouseEvent { kind, column: x, row: y, modifiers: KeyModifiers::NONE });
            let wheel = if reverse { MouseEventKind::ScrollUp } else { MouseEventKind::ScrollDown };
            let mut events = vec![Event::Key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE))];
            if !reverse { for _ in 0..4 { events.push(mouse(MouseEventKind::ScrollUp)); } }
            events.extend([mouse(MouseEventKind::Down(MouseButton::Left)), mouse(MouseEventKind::Drag(MouseButton::Left)), mouse(wheel), mouse(wheel), mouse(MouseEventKind::Up(MouseButton::Left))]);
            // Replay each prefix to inspect every redraw without a live terminal or clipboard.
            let setup = if reverse { 1 } else { 5 };
            for end in setup + 1..=events.len() {
                let panel = Panel::unavailable(&(0..90).map(|i| format!("row{i:02}")).collect::<Vec<_>>().join("\n"));
                let mut terminal = Terminal::new(TestBackend::new(width, 24)).unwrap();
                let mut script = events[..end].to_vec();
                script.push(Event::Key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)));
                let queue = RefCell::new(VecDeque::from(script));
                clipboard::set("unchanged").unwrap();
                run_loop_chat(&mut terminal, one_at_a_time(|| Ok(queue.borrow_mut().pop_front())), || None, |_| None, Some(panel), || {}, || {}).unwrap();
                let copied = if end == events.len() { expected.as_str() } else { "unchanged" };
                assert_eq!(clipboard::get().unwrap().as_deref(), Some(copied), "width={width} reverse={reverse} end={end}");
                let buf = terminal.backend().buffer();
                let travelled = end.saturating_sub(setup + 2).min(2) * 3;
                let head = (anchor as isize + if reverse { -(travelled as isize) } else { travelled as isize }) as usize;
                let current_top = (top as isize + if reverse { -(travelled as isize) } else { travelled as isize }) as usize;
                for row in 0u16..24 { for col in 0..width {
                    let point = (current_top + row.saturating_sub(transcript.y) as usize, col.saturating_sub(transcript.x));
                    let selected = transcript.contains(Position::new(col, row)) && anchor != head
                        && point >= (anchor.min(head), 1) && point <= (anchor.max(head), 1);
                    assert_eq!(buf[(col, row)].modifier.contains(Modifier::REVERSED), selected, "width={width} reverse={reverse} end={end} cell={col},{row}");
                }}
            }
        }
    }
}
