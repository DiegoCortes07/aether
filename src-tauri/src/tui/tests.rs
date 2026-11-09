use super::*;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::layout::Position;

fn key(code: KeyCode, mods: KeyModifiers, kind: KeyEventKind) -> KeyEvent {
    KeyEvent::new_with_kind(code, mods, kind)
}
fn press(code: KeyCode) -> Event {
    Event::Key(key(code, KeyModifiers::NONE, KeyEventKind::Press))
}
fn chars(text: &str) -> Vec<Event> {
    text.chars().map(|c| press(KeyCode::Char(c))).collect()
}
fn ctrl_c() -> Event {
    Event::Key(key(KeyCode::Char('c'), KeyModifiers::CONTROL, KeyEventKind::Press))
}

fn screen(terminal: &Terminal<TestBackend>) -> String {
    let buf = terminal.backend().buffer();
    (0..buf.area.height)
        .map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

fn drawn(w: u16, h: u16, state: &State) -> Terminal<TestBackend> {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|f| render(f, state)).unwrap();
    terminal
}

/// Runs the loop over `events` (then a `q` press to stop), returning the draw count and final state
/// reached through the same routing; `Err` from running out of events is a test bug.
fn run(events: Vec<Event>) -> (usize, usize) {
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let mut queue: std::collections::VecDeque<_> = events.into();
    let (mut reads, mut draws) = (0, 0);
    run_loop(
        &mut terminal,
        || {
            reads += 1;
            Ok(queue.pop_front().expect("loop read past the scripted events without quitting"))
        },
        || draws += 1,
    )
    .unwrap();
    (reads, draws)
}

#[test]
fn wide_frame_shows_hud_three_titled_panels_and_sin_lectura_in_each() {
    let text = screen(&drawn(120, 30, &State::default()));
    assert!(text.lines().next().unwrap().starts_with("AETHER — sin lectura"), "{text}");
    let title_row = text.lines().nth(1).unwrap();
    for title in ["Radar", "Hilo", "Detalle"] {
        assert!(title_row.contains(title), "{title_row}");
    }
    assert_eq!(text.matches(SIN_LECTURA).count(), 4, "HUD plus one per panel\n{text}");
    assert!(text.lines().last().unwrap().contains("q salir"), "{text}");
}

#[test]
fn stacked_frame_below_100_columns_puts_titles_on_separate_rows() {
    let text = screen(&drawn(80, 40, &State::default()));
    let rows_with = |t: &str| text.lines().enumerate().filter(|(_, l)| l.contains(t)).map(|(i, _)| i).collect::<Vec<_>>();
    assert_eq!(rows_with("Radar"), [1]);
    assert_eq!(rows_with("Hilo"), [13]);
    assert_eq!(rows_with("Detalle"), [27]);
}

#[test]
fn no_data_is_never_a_bar_or_a_number() {
    let text = screen(&drawn(120, 30, &State::default()));
    for glyph in ['█', '▌', '▎', '░', '▒', '▓', '%'] {
        assert!(!text.contains(glyph), "{glyph}");
    }
}

#[test]
fn tiny_terminal_shows_the_notice_and_never_panics() {
    let text = screen(&drawn(20, 5, &State::default()));
    assert!(text.contains("terminal"), "{text}");
    for (w, h) in [(0, 0), (1, 1), (3, 1), (10, 2), (19, 6), (20, 6), (30, 8), (99, 7), (100, 6)] {
        drawn(w, h, &State::default());
    }
}

#[test]
fn input_line_shows_prompt_cursor_only_in_input_focus() {
    let mut state = State::default();
    let mut nav = drawn(120, 30, &state);
    assert_eq!(nav.get_cursor_position().unwrap(), Position::new(0, 0), "navigation draws no cursor");
    state.handle(KeyEvent::from(KeyCode::Char('i')));
    state.paste("añ");
    let mut typing = drawn(120, 30, &state);
    assert!(screen(&typing).lines().last().unwrap().starts_with("> añ"));
    assert_eq!(typing.get_cursor_position().unwrap(), Position::new(4, 29));
}

#[test]
fn command_mode_shows_a_colon_prefix() {
    let mut state = State::default();
    state.handle(KeyEvent::from(KeyCode::Char(':')));
    state.paste("provider");
    let mut t = drawn(120, 30, &state);
    assert!(screen(&t).lines().last().unwrap().starts_with(":provider"));
    assert_eq!(t.get_cursor_position().unwrap(), Position::new(9, 29));
}

#[test]
fn long_input_scrolls_so_the_cursor_stays_on_screen() {
    let mut state = State::default();
    state.handle(KeyEvent::from(KeyCode::Char('i')));
    state.paste(&"x".repeat(200));
    let mut t = drawn(40, 10, &state);
    assert_eq!(t.get_cursor_position().unwrap(), Position::new(39, 9));
}

#[test]
fn open_modal_shows_its_keys_on_the_input_line() {
    let mut state = State::default();
    state.handle(KeyEvent::from(KeyCode::Char('m')));
    assert!(screen(&drawn(120, 30, &state)).lines().last().unwrap().contains("Esc o q cerrar"));
}

#[test]
fn loop_redraws_on_resize_ignores_noise_and_quits_on_q() {
    let (reads, draws) = run(vec![
        Event::Resize(30, 4),
        press(KeyCode::Char('x')),
        Event::Key(key(KeyCode::Char('q'), KeyModifiers::NONE, KeyEventKind::Release)),
        press(KeyCode::Char('q')),
    ]);
    assert_eq!(reads, 4);
    // Initial frame plus the resize redraw; ignored keys never redraw.
    assert_eq!(draws, 2);
}

#[test]
fn typing_q_in_the_input_does_not_quit_but_ctrl_c_does() {
    let mut events = vec![press(KeyCode::Char('i'))];
    events.extend(chars("qqj:m"));
    events.push(ctrl_c());
    let (reads, draws) = run(events);
    assert_eq!(reads, 7);
    assert_eq!(draws, 1 + 6, "initial + focus + five typed characters");
}

#[test]
fn esc_then_q_quits_after_typing() {
    let (reads, _) = run(vec![press(KeyCode::Char('i')), press(KeyCode::Char('q')), press(KeyCode::Esc), press(KeyCode::Char('q'))]);
    assert_eq!(reads, 4);
}

#[test]
fn q_closes_the_modal_instead_of_quitting() {
    let (reads, _) = run(vec![press(KeyCode::Char('m')), press(KeyCode::Char('q')), press(KeyCode::Char('q'))]);
    assert_eq!(reads, 3);
}

#[test]
fn paste_events_are_routed_into_the_input_only() {
    let (_, draws) = run(vec![Event::Paste("hola".into()), press(KeyCode::Char('i')), Event::Paste("hola".into()), ctrl_c()]);
    assert_eq!(draws, 1 + 2, "the first paste is ignored (navigation focus)");
}

#[test]
fn loop_propagates_read_errors() {
    let mut terminal = Terminal::new(TestBackend::new(40, 5)).unwrap();
    let err = run_loop(&mut terminal, || Err(io::Error::other("read")), || {}).err().unwrap();
    assert_eq!(err.to_string(), "read");
}

mod finish_tests {
    use super::super::guard::{Guard, Term};
    use super::super::{finish, Exit};
    use std::io;

    /// Terminal whose restore fails at `raw_off`.
    struct BadRestore;
    impl Term for BadRestore {
        fn raw_on(&mut self) -> io::Result<()> { Ok(()) }
        fn alt_on(&mut self) -> io::Result<()> { Ok(()) }
        fn hide_cursor(&mut self) -> io::Result<()> { Ok(()) }
        fn show_cursor(&mut self) -> io::Result<()> { Ok(()) }
        fn alt_off(&mut self) -> io::Result<()> { Ok(()) }
        fn raw_off(&mut self) -> io::Result<()> { Err(io::Error::other("raw_off")) }
    }

    #[test]
    fn a_failed_restore_on_the_normal_path_is_reported_not_swallowed() {
        let guard = Guard::enter_unhooked(BadRestore).unwrap();
        assert!(matches!(finish(guard, || Ok(())), Exit::RestoreFailed));
    }

    #[test]
    fn a_failed_restore_wins_over_a_body_error() {
        let guard = Guard::enter_unhooked(BadRestore).unwrap();
        assert!(matches!(finish(guard, || Err(io::Error::other("x"))), Exit::RestoreFailed));
    }

    #[test]
    fn clean_restore_reports_quit_or_the_body_error() {
        struct Ok_;
        impl Term for Ok_ {
            fn raw_on(&mut self) -> io::Result<()> { Ok(()) }
            fn alt_on(&mut self) -> io::Result<()> { Ok(()) }
            fn hide_cursor(&mut self) -> io::Result<()> { Ok(()) }
            fn show_cursor(&mut self) -> io::Result<()> { Ok(()) }
            fn alt_off(&mut self) -> io::Result<()> { Ok(()) }
            fn raw_off(&mut self) -> io::Result<()> { Ok(()) }
        }
        let g = Guard::enter_unhooked(Ok_).unwrap();
        assert!(matches!(finish(g, || Ok(())), Exit::Quit));
        let g = Guard::enter_unhooked(Ok_).unwrap();
        match finish(g, || Err(io::Error::other("boom"))) {
            Exit::Failed(e) => assert_eq!(e.to_string(), "boom"),
            other => panic!("{other:?}"),
        }
    }
}
