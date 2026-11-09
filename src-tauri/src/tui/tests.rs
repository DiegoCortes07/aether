use super::*;
use crate::tui::hud::hud_model;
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
    terminal.draw(|f| render(f, state, None)).unwrap();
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
            Ok(Some(queue.pop_front().expect("loop read past the scripted events without quitting")))
        },
        || None,
        || draws += 1,
    )
    .unwrap();
    (reads, draws)
}

#[test]
fn wide_frame_shows_hud_three_titled_panels_and_sin_lectura_in_each() {
    let text = screen(&drawn(120, 30, &State::default()));
    assert!(text.lines().next().unwrap().starts_with("AETHER — sin lectura"), "{text}");
    let title_row = text.lines().nth(2).unwrap();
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
    assert_eq!(rows_with("Radar"), [2]);
    assert_eq!(rows_with("Hilo"), [14]);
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
    let hint = screen(&drawn(120, 30, &state)).lines().last().unwrap().trim_end().to_owned();
    assert_eq!(hint, "proveedor: j/k mover · Enter: ver cómo cambiar · Esc o q cerrar");
    assert!(!hint.contains("elegir"), "Enter chooses nothing yet");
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
    let err = run_loop(&mut terminal, || Err(io::Error::other("read")), || None, || {}).err().unwrap();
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

#[test]
fn the_hud_shows_the_observer_word_and_the_panels_stay_sin_lectura() {
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let model = hud_model("Observador conectado", &[], None, 0);
    terminal.draw(|f| render(f, &State::default(), Some(&model))).unwrap();
    let text = screen(&terminal);
    assert!(text.lines().next().unwrap().starts_with("AETHER — Observador conectado"), "{text}");
    let usage_row = text.lines().nth(1).unwrap();
    assert!(usage_row.starts_with("Claude sin lectura (Esperando la línea de estado) · Codex sin lectura · Antigravity sin lectura"), "{usage_row}");
    let below_hud: String = text.lines().skip(2).collect::<Vec<_>>().join("\n");
    assert_eq!(below_hud.matches(SIN_LECTURA).count(), 3, "one per panel\n{text}");
}

#[test]
fn a_narrow_screen_drops_whole_usage_segments_and_never_wraps_the_hud() {
    let model = hud_model("Observador conectado", &[], None, 0);
    let mut terminal = Terminal::new(TestBackend::new(60, 20)).unwrap();
    terminal.draw(|f| render(f, &State::default(), Some(&model))).unwrap();
    let text = screen(&terminal);
    let row = text.lines().nth(1).unwrap().trim_end();
    assert_eq!(row, "Claude sin lectura (Esperando la línea de estado) …");
    assert!(text.lines().nth(2).unwrap().contains("Radar"), "the HUD takes exactly two rows\n{text}");
}

#[test]
fn an_idle_tick_redraws_only_when_the_hud_text_changed() {
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let mut script: std::collections::VecDeque<Option<Event>> = vec![None, None, None, Some(ctrl_c())].into();
    // One reading per draw or tick: the first draw, then three ticks.
    let mut hud = ["Conectando…", "Conectando…", "Observador conectado", "Observador conectado"].into_iter();
    let mut draws = 0;
    run_loop(
        &mut terminal,
        || Ok(script.pop_front().expect("read past the script")),
        || hud.next().map(|word| hud_model(word, &[], None, 0)),
        || draws += 1,
    )
    .unwrap();
    assert_eq!(draws, 1 + 1, "only the tick whose text differs from the one on screen redraws");
    assert!(screen(&terminal).lines().next().unwrap().starts_with("AETHER — Observador conectado"));
}

mod shutdown_tests {
    use super::super::guard::{Guard, Term};
    use super::super::{shutdown, Exit, Stop};
    use std::io;
    use std::sync::{Arc, Mutex};

    type Log = Arc<Mutex<Vec<&'static str>>>;

    struct Console(Log);
    impl Term for Console {
        fn raw_on(&mut self) -> io::Result<()> { Ok(()) }
        fn alt_on(&mut self) -> io::Result<()> { Ok(()) }
        fn hide_cursor(&mut self) -> io::Result<()> { Ok(()) }
        fn show_cursor(&mut self) -> io::Result<()> { Ok(()) }
        fn alt_off(&mut self) -> io::Result<()> { Ok(()) }
        fn raw_off(&mut self) -> io::Result<()> { self.0.lock().unwrap().push("restore"); Ok(()) }
    }

    struct Fake(Log);
    impl Stop for Fake {
        fn stop(&mut self) -> bool { self.0.lock().unwrap().push("stop"); true }
        fn hud(&self) -> Option<super::super::hud::HudModel> { None }
    }
    impl Drop for Fake {
        fn drop(&mut self) { self.0.lock().unwrap().push("drop"); }
    }

    fn run(body: impl FnOnce(&mut Fake) -> io::Result<()>) -> (Exit, Vec<&'static str>) {
        let log: Log = Arc::default();
        let guard = Guard::enter_unhooked(Console(log.clone())).unwrap();
        let exit = shutdown(Fake(log.clone()), guard, body);
        let seen = log.lock().unwrap().clone();
        (exit, seen)
    }

    #[test]
    fn the_session_is_stopped_before_the_terminal_is_restored() {
        let (exit, order) = run(|_| Ok(()));
        assert!(matches!(exit, Exit::Quit));
        assert_eq!(&order[..2], ["stop", "restore"], "{order:?}");
    }

    #[test]
    fn a_body_error_still_stops_first_and_is_reported() {
        let (exit, order) = run(|_| Err(io::Error::other("boom")));
        assert!(matches!(exit, Exit::Failed(e) if e.to_string() == "boom"));
        assert_eq!(&order[..2], ["stop", "restore"], "{order:?}");
    }

    #[test]
    fn the_session_is_consumed_so_it_is_gone_when_shutdown_returns() {
        // Taken by value: its Drop has run by the time the call returns, never later.
        let (_, order) = run(|_| Ok(()));
        assert_eq!(order.last(), Some(&"drop"), "{order:?}");
        assert_eq!(order.iter().filter(|e| **e == "drop").count(), 1);
    }
}

mod board_tests {
    use super::*;
    use crate::model::{Agent, AgentEvent, Kind};
    use std::collections::VecDeque;

    const NOW: u64 = 10_000_000_000;

    fn ev(session: &str, kind: Kind, ts: u64) -> AgentEvent {
        AgentEvent::new(Agent::Claude, session, ts, kind)
    }

    fn feed(events: Vec<AgentEvent>, counter: u64, coverage: Coverage) -> Mirror {
        Mirror { key: [counter, 0, 0], coverage, offset_min: 0, events: Some(events) }
    }

    /// The same counter with no events: what the session answers when nothing changed.
    fn quiet(counter: u64, coverage: Coverage) -> Mirror {
        Mirror { key: [counter, 0, 0], coverage, offset_min: 0, events: None }
    }

    fn two_sessions() -> Vec<AgentEvent> {
        sessions_at(NOW)
    }

    fn sessions_at(now: u64) -> Vec<AgentEvent> {
        let mut a = ev("alpha", Kind::Prompt, now - 30_000);
        a.project = Some("C:\\work\\one".into());
        let mut t = ev("alpha", Kind::ToolStart, now - 20_000);
        t.tool = Some("Bash".into());
        t.detail = Some("cargo test".into());
        t.call_id = Some("c".into());
        let mut b = ev("beta", Kind::Prompt, now - 70_000);
        b.project = Some("C:\\work\\two".into());
        vec![b, a, t]
    }

    fn drawn_board(board: &Board, w: u16, h: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|f| render_board(f, &State::default(), None, board.content())).unwrap();
        screen(&terminal)
    }

    #[test]
    fn radar_thread_and_detail_are_drawn_from_the_mirrored_events() {
        let mut board = Board::default();
        assert!(board.sync(Some(feed(two_sessions(), 3, Coverage::Live)), NOW));
        let text = drawn_board(&board, 260, 30);
        assert!(text.contains("> claude · one · ejecutando herramienta"), "{text}");
        assert!(text.contains("claude · two · trabajando · 1 min"), "{text}");
        assert!(text.contains("── turno 17:46:10"), "{text}");
        assert!(text.contains("herramienta Bash cargo test"), "{text}");
        assert!(text.contains("proyecto: one"), "{text}");
        assert!(!text.contains("datos posiblemente incompletos"), "{text}");
    }

    #[test]
    fn without_data_every_panel_reads_sin_lectura() {
        let board = Board::default();
        let text = drawn_board(&board, 120, 30);
        let below_hud: String = text.lines().skip(2).collect::<Vec<_>>().join("\n");
        assert_eq!(below_hud.matches(SIN_LECTURA).count(), 3, "{text}");
        let mut empty = Board::default();
        empty.sync(Some(feed(vec![], 0, Coverage::Live)), NOW);
        let below_hud: String = drawn_board(&empty, 120, 30).lines().skip(2).collect::<Vec<_>>().join("\n");
        assert_eq!(below_hud.matches(SIN_LECTURA).count(), 3);
    }

    #[test]
    fn a_non_live_mirror_announces_incomplete_data_in_the_radar_and_the_detail() {
        let mut board = Board::default();
        board.sync(Some(feed(two_sessions(), 3, Coverage::Incomplete)), NOW);
        let text = drawn_board(&board, 260, 30);
        assert!(text.contains("datos posiblemente incompletos: el observador no está en vivo"), "{text}");
        assert!(text.contains("motivo: observación perdida"), "{text}");
        // Even with nothing to list the warning is not lost, and no row is invented.
        let mut empty = Board::default();
        empty.sync(Some(feed(vec![], 0, Coverage::Incomplete)), NOW);
        let text = drawn_board(&empty, 260, 30);
        assert!(text.contains("datos posiblemente incompletos"), "{text}");
        assert!(text.contains(SIN_LECTURA));
    }

    #[test]
    fn an_unchanged_mirror_changes_nothing_until_the_age_bucket_turns() {
        let mut board = Board::default();
        board.sync(Some(feed(two_sessions(), 3, Coverage::Live)), NOW);
        assert!(!board.sync(Some(quiet(3, Coverage::Live)), NOW + 1_000), "same token, same bucket");
        assert!(!board.sync(None, NOW + 2_000));
        // 10 s later the ages are rebuilt from the cached events; only a changed text counts as a change.
        assert!(!board.sync(Some(quiet(3, Coverage::Live)), NOW + 10_000), "<1 min stays <1 min");
        assert!(board.sync(Some(quiet(3, Coverage::Live)), NOW + 60_000), "the radar row now reads 1 min");
        assert!(drawn_board(&board, 260, 30).contains("claude · one · ejecutando herramienta · 1 min"));
    }

    #[test]
    fn new_events_and_a_coverage_change_are_changes() {
        let mut board = Board::default();
        board.sync(Some(feed(two_sessions(), 3, Coverage::Live)), NOW);
        let mut more = two_sessions();
        more.push(ev("gamma", Kind::Prompt, NOW - 1_000));
        assert!(board.sync(Some(feed(more, 4, Coverage::Live)), NOW));
        assert!(board.sync(Some(quiet(4, Coverage::Incomplete)), NOW), "losing the mirror alone changes the header");
    }

    #[test]
    fn the_thread_keeps_the_newest_lines_when_it_does_not_fit() {
        let mut events = vec![ev("s", Kind::Prompt, NOW - 500_000)];
        for i in 0..60u64 {
            let mut t = ev("s", Kind::ToolStart, NOW - 400_000 + i * 1_000);
            t.tool = Some(format!("Tool{i}"));
            t.call_id = Some(format!("c{i}"));
            events.push(t);
        }
        let mut board = Board::default();
        board.sync(Some(feed(events, 61, Coverage::Live)), NOW);
        let text = drawn_board(&board, 260, 20);
        assert!(text.contains("Tool59"), "{text}");
        assert!(!text.contains("Tool0 "), "{text}");
        assert!(!text.contains("Tool1 "), "the oldest lines were cut\n{text}");
    }

    #[test]
    fn a_long_radar_scrolls_to_keep_the_selection_in_view() {
        let events: Vec<AgentEvent> = (0..30).map(|i| ev(&format!("s{i:02}"), Kind::Prompt, NOW - 1_000 - i as u64 * 100)).collect();
        let mut board = Board::default();
        board.sync(Some(feed(events, 30, Coverage::Live)), NOW);
        for _ in 0..25 {
            board.act(&Action::Move(keys::Dir::Down), NOW);
        }
        let text = drawn_board(&board, 260, 14);
        let selected: Vec<&str> = text.lines().filter(|l| l.contains("> claude")).collect();
        assert_eq!(selected.len(), 1, "{text}");
    }

    fn run_with(script: Vec<Option<Event>>, mut mirrors: VecDeque<Option<Mirror>>, seen: &mut Vec<Option<FeedKey>>) -> (usize, String) {
        let mut terminal = Terminal::new(TestBackend::new(260, 30)).unwrap();
        let mut script: VecDeque<Option<Event>> = script.into();
        let mut draws = 0;
        run_loop_with(
            &mut terminal,
            || Ok(script.pop_front().expect("read past the script")),
            || None,
            |last| {
                seen.push(last.copied());
                mirrors.pop_front().flatten()
            },
            || draws += 1,
        )
        .unwrap();
        (draws, screen(&terminal))
    }

    #[test]
    fn the_loop_moves_the_selection_with_j_and_enter_pins_the_thread() {
        let mut seen = Vec::new();
        let mut mirrors: VecDeque<Option<Mirror>> = VecDeque::new();
        mirrors.push_back(Some(feed(sessions_at(crate::collector::now_ms()), 3, Coverage::Live)));
        let script = vec![Some(press(KeyCode::Char('j'))), Some(press(KeyCode::Enter)), Some(ctrl_c())];
        let (draws, text) = run_with(script, mirrors, &mut seen);
        assert_eq!(draws, 3);
        assert!(text.contains("> claude · two · trabajando"), "j moved to the second row\n{text}");
        assert!(text.contains("proyecto: two"), "{text}");
        assert_eq!(seen[0], None, "the first ask carries no token");
    }

    #[test]
    fn the_loop_asks_with_the_held_token_so_a_quiet_mirror_clones_nothing() {
        let mut seen = Vec::new();
        let mut mirrors: VecDeque<Option<Mirror>> = VecDeque::new();
        mirrors.push_back(Some(feed(sessions_at(crate::collector::now_ms()), 3, Coverage::Live)));
        mirrors.push_back(Some(quiet(3, Coverage::Live)));
        let script = vec![None, None, Some(ctrl_c())];
        let (draws, _) = run_with(script, mirrors, &mut seen);
        assert_eq!(draws, 1, "idle ticks over an unchanged mirror never repaint");
        assert_eq!(seen[1], Some([3, 0, 0]), "the held token is what the session is asked with");
    }

    #[test]
    fn typing_j_and_k_in_the_input_never_moves_the_selection() {
        let mut seen = Vec::new();
        let mut mirrors: VecDeque<Option<Mirror>> = VecDeque::new();
        mirrors.push_back(Some(feed(sessions_at(crate::collector::now_ms()), 3, Coverage::Live)));
        let mut script = vec![Some(press(KeyCode::Char('i')))];
        script.extend(chars("jjkk").into_iter().map(Some));
        script.push(Some(press(KeyCode::Down)));
        script.push(Some(ctrl_c()));
        let (_, text) = run_with(script, mirrors, &mut seen);
        assert!(text.contains("> claude · one · ejecutando herramienta"), "the first row is still selected\n{text}");
        assert!(text.contains("> jjkk"), "the keys were typed\n{text}");
    }
}

/// Runs the loop over `events` and returns the last frame drawn (the events must end with Ctrl+C, which draws nothing).
fn last_screen(w: u16, h: u16, events: Vec<Event>) -> String {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    let mut queue: std::collections::VecDeque<_> = events.into();
    run_loop(&mut terminal, || Ok(Some(queue.pop_front().expect("loop read past the scripted events"))), || None, || {}).unwrap();
    screen(&terminal)
}

fn cursor_row(screen: &str) -> Vec<&str> {
    screen.lines().filter(|l| l.contains("> ") && ["auto", "claude", "openai", "deepseek", "agy"].iter().any(|e| l.contains(e))).collect()
}

#[test]
fn m_opens_the_provider_modal_with_every_engine() {
    let text = last_screen(80, 24, vec![press(KeyCode::Char('m')), ctrl_c()]);
    for engine in ["auto", "claude", "openai", "deepseek", "agy"] {
        assert!(text.contains(engine), "{text}");
    }
    assert!(text.contains("Proveedor deshabilitado: aislamiento no verificado."), "{text}");
    assert!(text.contains("Selección actual: no disponible en la terminal"), "{text}");
    assert!(!text.contains("Sin clave"), "{text}");
}

#[test]
fn colon_provider_enter_opens_the_same_modal() {
    let mut events = vec![press(KeyCode::Char(':'))];
    events.extend(chars("provider"));
    events.extend([press(KeyCode::Enter), ctrl_c()]);
    let text = last_screen(80, 24, events);
    assert!(text.contains("Proveedor") && text.contains("deepseek"), "{text}");
    assert!(text.lines().last().unwrap().contains("Esc o q cerrar"), "{text}");
}

#[test]
fn other_commands_and_provider_with_arguments_do_not_open_the_modal() {
    for command in ["model x", "provider openai", "login openai"] {
        let mut events = vec![press(KeyCode::Char(':'))];
        events.extend(chars(command));
        events.extend([press(KeyCode::Enter), ctrl_c()]);
        let text = last_screen(80, 24, events);
        assert!(!text.contains("Selección actual"), "{command}\n{text}");
    }
}

#[test]
fn j_and_k_move_the_cursor_and_clamp() {
    let mut events = vec![press(KeyCode::Char('m'))];
    events.extend(std::iter::repeat_with(|| press(KeyCode::Char('j'))).take(9));
    events.push(ctrl_c());
    assert_eq!(cursor_row(&last_screen(80, 24, events)).len(), 1);
    let down = last_screen(80, 24, vec![press(KeyCode::Char('m')), press(KeyCode::Down), press(KeyCode::Char('j')), ctrl_c()]);
    assert!(cursor_row(&down)[0].contains("openai"), "{down}");
    let up = last_screen(80, 24, vec![press(KeyCode::Char('m')), press(KeyCode::Up), press(KeyCode::Char('k')), ctrl_c()]);
    assert!(cursor_row(&up)[0].contains("auto"), "{up}");
}

#[test]
fn enter_shows_the_fixed_footer_and_keeps_the_modal_open() {
    let before = last_screen(80, 24, vec![press(KeyCode::Char('m')), press(KeyCode::Char('j')), ctrl_c()]);
    assert!(!before.contains(provider::CHOOSE_LATER));
    let after = last_screen(80, 24, vec![press(KeyCode::Char('m')), press(KeyCode::Char('j')), press(KeyCode::Enter), ctrl_c()]);
    assert!(after.contains(provider::CHOOSE_LATER), "{after}");
    assert!(cursor_row(&after)[0].contains("claude"), "nothing is chosen, the cursor stays\n{after}");
    // The footer is gone when the modal is reopened.
    let again = last_screen(80, 24, vec![press(KeyCode::Char('m')), press(KeyCode::Enter), press(KeyCode::Esc), press(KeyCode::Char('m')), ctrl_c()]);
    assert!(!again.contains(provider::CHOOSE_LATER), "{again}");
}

#[test]
fn esc_and_q_close_the_modal_and_ctrl_c_quits_from_it() {
    for close in [KeyCode::Esc, KeyCode::Char('q')] {
        let text = last_screen(80, 24, vec![press(KeyCode::Char('m')), press(close), ctrl_c()]);
        assert!(!text.contains("Selección actual") && text.contains("Radar"), "{text}");
    }
    let (reads, _) = run(vec![press(KeyCode::Char('m')), ctrl_c()]);
    assert_eq!(reads, 2);
}

#[test]
fn the_modal_fits_the_narrow_terminals() {
    for (w, h) in [(80, 24), (40, 12)] {
        let text = last_screen(w, h, vec![press(KeyCode::Char('m')), press(KeyCode::Enter), ctrl_c()]);
        assert_eq!(text.lines().count(), usize::from(h));
        assert!(text.lines().all(|l| l.chars().count() == usize::from(w)));
        assert!(text.contains("claude") && text.contains("agy"), "{text}");
        assert!(text.lines().last().unwrap().contains("proveedor:"), "the input row keeps its modal hint\n{text}");
    }
}
