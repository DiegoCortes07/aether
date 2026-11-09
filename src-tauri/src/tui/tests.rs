use super::*;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::backend::TestBackend;

fn key(code: KeyCode, mods: KeyModifiers, kind: KeyEventKind) -> KeyEvent {
    KeyEvent::new_with_kind(code, mods, kind)
}
fn press(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
    key(code, mods, KeyEventKind::Press)
}

#[test]
fn q_press_quits() {
    assert!(is_quit(&press(KeyCode::Char('q'), KeyModifiers::NONE), false));
}

#[test]
fn ctrl_c_press_quits_in_either_case() {
    assert!(is_quit(&press(KeyCode::Char('c'), KeyModifiers::CONTROL), false));
    assert!(is_quit(&press(KeyCode::Char('C'), KeyModifiers::CONTROL | KeyModifiers::SHIFT), false));
}

#[test]
fn release_and_repeat_do_not_quit() {
    assert!(!is_quit(&key(KeyCode::Char('q'), KeyModifiers::NONE, KeyEventKind::Release), false));
    assert!(!is_quit(&key(KeyCode::Char('c'), KeyModifiers::CONTROL, KeyEventKind::Release), false));
    assert!(!is_quit(&key(KeyCode::Char('q'), KeyModifiers::NONE, KeyEventKind::Repeat), false));
}

#[test]
fn other_keys_do_not_quit() {
    for k in [
        press(KeyCode::Char('c'), KeyModifiers::NONE),
        press(KeyCode::Char('Q'), KeyModifiers::SHIFT),
        press(KeyCode::Char('q'), KeyModifiers::CONTROL),
        press(KeyCode::Char('q'), KeyModifiers::ALT),
        press(KeyCode::Esc, KeyModifiers::NONE),
        press(KeyCode::Enter, KeyModifiers::NONE),
    ] {
        assert!(!is_quit(&k, false), "{k:?}");
    }
}

#[test]
fn q_is_text_while_an_input_has_focus_but_ctrl_c_still_quits() {
    assert!(!is_quit(&press(KeyCode::Char('q'), KeyModifiers::NONE), true));
    assert!(is_quit(&press(KeyCode::Char('c'), KeyModifiers::CONTROL), true));
}

fn screen(terminal: &Terminal<TestBackend>) -> String {
    let buf = terminal.backend().buffer();
    (0..buf.area.height)
        .map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn frame_shows_title_and_sin_lectura() {
    let mut terminal = Terminal::new(TestBackend::new(40, 5)).unwrap();
    terminal.draw(render).unwrap();
    let text = screen(&terminal);
    assert!(text.contains("AETHER"), "{text}");
    assert!(text.contains("sin lectura"), "{text}");
}

#[test]
fn tiny_terminals_do_not_panic() {
    for (w, h) in [(0, 0), (1, 1), (3, 1), (10, 2)] {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(render).unwrap();
    }
}

#[test]
fn loop_redraws_on_resize_ignores_noise_and_quits_on_q() {
    let mut terminal = Terminal::new(TestBackend::new(40, 5)).unwrap();
    // Popped from the back: resize, other key, release, then the press that quits.
    let mut events = vec![
        Event::Key(press(KeyCode::Char('q'), KeyModifiers::NONE)),
        Event::Key(key(KeyCode::Char('q'), KeyModifiers::NONE, KeyEventKind::Release)),
        Event::Key(press(KeyCode::Char('x'), KeyModifiers::NONE)),
        Event::Resize(30, 4),
    ];
    let mut reads = 0;
    let mut draws = 0;
    run_loop(
        &mut terminal,
        || {
            reads += 1;
            Ok(events.pop().unwrap())
        },
        || draws += 1,
    )
    .unwrap();
    assert_eq!(reads, 4);
    // Initial frame plus the resize redraw; ignored keys never redraw.
    assert_eq!(draws, 2);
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
