use super::*;
use super::super::pane::tests::{session, FakeHost};
use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::Terminal;

fn press(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
    KeyEvent::new_with_kind(code, modifiers, KeyEventKind::Press)
}

fn text(line: &Line) -> String {
    line.spans.iter().map(|span| span.content.as_ref()).collect()
}

/// A view of `id` over a host listing `sessions`, once its snapshot is on screen.
fn attached(host: &FakeHost, id: &str, sessions: &[SessionInfo]) -> Attached {
    let target = sessions.iter().find(|s| s.id == id).unwrap();
    let view = Attached::open(target, Rect::new(0, 0, 60, 12), host.config());
    assert!(host.wait(|h| h.count("attach") >= 1), "{:?}", host.ops());
    view
}

/// The rows `render` draws in a `width`×`height` frame, and where the cursor is after it (a frame that sets none leaves
/// it at the origin).
fn drawn(view: &mut Attached, hosted: &[SessionInfo], width: u16, height: u16) -> (Vec<String>, ratatui::layout::Position) {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| view.render(frame, Rect::new(0, 0, width, height), hosted)).unwrap();
    let buf = terminal.backend().buffer().clone();
    let rows = (0..height).map(|y| (0..width).map(|x| buf[(x, y)].symbol()).collect::<String>()).collect();
    (rows, terminal.get_cursor_position().unwrap())
}

#[test]
fn keys_go_to_the_child_as_bytes_ctrl_c_included_releases_do_nothing_and_ctrl_close_bracket_detaches() {
    let sessions = vec![session("t1", "test-shell", true)];
    let host = FakeHost::start(sessions.clone(), &[]);
    let mut view = attached(&host, "t1", &sessions);
    assert_eq!(view.key(press(KeyCode::Char('c'), KeyModifiers::CONTROL), &sessions), Outcome::None);
    assert_eq!(view.key(KeyEvent::new_with_kind(KeyCode::Char('c'), KeyModifiers::CONTROL, KeyEventKind::Release), &sessions), Outcome::None);
    assert_eq!(view.key(press(KeyCode::Char('q'), KeyModifiers::NONE), &sessions), Outcome::None);
    assert_eq!(view.key(press(KeyCode::Up, KeyModifiers::NONE), &sessions), Outcome::None);
    assert_eq!(view.paste("hola"), Outcome::Redraw);
    assert!(host.wait(|h| h.writes() == vec![vec![3], b"q".to_vec(), b"\x1b[A".to_vec(), b"hola".to_vec()]), "{:?}", host.writes());
    assert_eq!(view.key(press(KeyCode::Char(']'), KeyModifiers::CONTROL), &sessions), Outcome::Detach(DETACHED.into()));
    for worker in view.close() {
        worker.join().unwrap();
    }
    assert_eq!(host.count("detach"), 1);
    assert!(host.only_views(), "{:?}", host.ops());
}

#[test]
fn an_ended_terminal_stays_on_screen_says_its_exit_and_refuses_keys_until_detached() {
    let sessions = vec![session("t1", "test-shell", true)];
    let host = FakeHost::start(sessions.clone(), &[("t1", b"bye")]);
    let mut view = attached(&host, "t1", &sessions);
    host.push(serde_json::json!({"ev":"exit", "id":"t1", "code":5}));
    assert!(host.wait(|_| view.current().term().exit.is_some()));
    assert!(text(&view.status()).contains("finalizado (código 5)"), "{}", text(&view.status()));
    assert_eq!(view.key(press(KeyCode::Char('x'), KeyModifiers::NONE), &sessions), Outcome::Redraw);
    assert!(text(&view.status()).contains("no recibe teclas"), "{}", text(&view.status()));
    let (rows, _) = drawn(&mut view, &sessions, 40, 8);
    assert!(rows.iter().any(|r| r.contains("bye")), "the last screen stays\n{}", rows.join("\n"));
    assert!(host.writes().is_empty(), "nothing was sent to an ended terminal");
}

#[test]
fn an_unreadable_frame_is_said_while_the_terminal_stays_live() {
    let sessions = vec![session("t1", "test-shell", true)];
    let host = FakeHost::start(sessions.clone(), &[]);
    let view = attached(&host, "t1", &sessions);
    host.push(serde_json::json!({"ev":"output", "id":"t1", "data":"not base64 !"}));
    assert!(host.wait(|_| view.current().term().notice.is_some()));
    let status = text(&view.status());
    assert!(status.contains("vivo") && status.contains("ilegible"), "{status}");
    assert!(view.current().term().problem.is_none(), "only the worker's error disconnects");
}

#[test]
fn the_status_bar_names_the_terminal_its_state_the_history_and_the_focus() {
    let sessions = vec![session("abcdef0123456789", "claude", true)];
    let host = FakeHost::start(sessions.clone(), &[("abcdef0123456789", b"\x1b]2;mi tarea\x07ok")]);
    let mut view = attached(&host, "abcdef0123456789", &sessions);
    assert!(host.wait(|_| view.current().term().parser.callbacks().title.is_some()));
    let status = text(&view.status());
    for part in ["claude · mi tarea", "t-abcdef01", "vivo", "foco: terminal", "Ctrl+B prefijo · Ctrl+] volver"] {
        assert!(status.contains(part), "{part:?} in {status:?}");
    }
    assert!(!status.contains("historial"), "{status}");
    view.panes[0].scroll = 4;
    assert!(text(&view.status()).contains("historial −4"));
    view.focus_chat();
    assert!(text(&view.status()).contains("foco: chat"));
}

#[test]
fn render_draws_the_tabs_the_pane_with_the_child_screen_its_cursor_and_the_status_bar_and_fits_the_terminal() {
    let sessions = vec![session("t1", "test-shell", true), session("t2", "codex", true)];
    let host = FakeHost::start(sessions.clone(), &[("t1", b"$ hola")]);
    let mut view = attached(&host, "t1", &sessions);
    assert!(host.wait(|_| view.current().term().parser.screen().contents().contains("hola")));
    let (rows, cursor) = drawn(&mut view, &sessions, 40, 8);
    assert!(rows[0].contains("1:test-shell") && rows[0].contains("2:codex"), "{}", rows[0]);
    assert!(rows[1].contains("test-shell"), "the pane's frame names it: {}", rows[1]);
    assert!(rows[2].starts_with("│$ hola"), "{}", rows.join("\n"));
    assert!(rows[7].contains("vivo"), "{}", rows[7]);
    assert_eq!(cursor, ratatui::layout::Position::new(7, 2), "the child's cursor, after `hola`");
    // The frame's inside is 38×4: the terminal is resized to it once.
    assert!(host.wait(|h| h.count("resize") == 2), "{:?}", host.ops());
    assert_eq!(view.current().size, (38, 4));
    drawn(&mut view, &sessions, 40, 8);
    assert_eq!(host.count("resize"), 2, "an unchanged size is not sent again");
}

#[test]
fn agent_terminal_tabs_and_frame_keep_identity_and_focus_visible_in_light_theme() {
    assert!(crate::tui::theme::preview_theme("claro"));
    let mut first = session("t1", crate::terminal::console::PROGRAM_SHELL, true);
    first.agents.push(crate::terminal::console::AgentRun {
        run_id: None,
        agent: "codex".into(),
        cwd: "C:\\fixture".into(),
        started_ms: 1,
        ended_ms: None,
        session_id: Some("different-feed-id".into()),
    });
    let sessions = vec![first, session("t2", "codex", true)];
    let host = FakeHost::start(sessions.clone(), &[("t1", b"$ hola")]);
    let mut view = attached(&host, "t1", &sessions);
    let (rows, _) = drawn(&mut view, &sessions, 60, 12);
    assert!(rows[0].contains("▶ 1:shell"), "focused tab has a non-colour marker: {}", rows[0]);
    assert!(rows[0].contains("2:codex"), "other tabs remain visible: {}", rows[0]);
    let mut terminal = Terminal::new(TestBackend::new(60, 12)).unwrap();
    terminal.draw(|frame| view.render(frame, Rect::new(0, 0, 60, 12), &sessions)).unwrap();
    let buf = terminal.backend().buffer();
    assert_eq!(buf[(0, 1)].fg, crate::tui::theme::agent_tone("codex"), "agent colour frames the terminal in the light palette");
    assert_eq!(buf[(3, 0)].bg, crate::tui::theme::agent_tone("codex"), "the active tab uses its agent hue");
    assert!(crate::tui::theme::preview_theme("constelación"));
}

fn ctrl_b() -> KeyEvent {
    press(KeyCode::Char('b'), KeyModifiers::CONTROL)
}

fn key_of(c: char) -> KeyEvent {
    press(KeyCode::Char(c), KeyModifiers::NONE)
}

/// The prefix, then `key`.
fn prefixed(view: &mut Attached, key: KeyEvent, hosted: &[SessionInfo]) -> Outcome {
    assert_eq!(view.key(ctrl_b(), hosted), Outcome::Redraw, "the prefix is shown armed");
    view.key(key, hosted)
}

fn ids(view: &Attached) -> Vec<String> {
    view.panes.iter().map(|pane| pane.id.clone()).collect()
}

#[test]
fn ctrl_b_then_c_or_tab_gives_the_chat_the_keys_and_a_release_never_takes_the_prefix() {
    let sessions = vec![session("t1", "test-shell", true)];
    let host = FakeHost::start(sessions.clone(), &[]);
    let mut view = attached(&host, "t1", &sessions);
    assert_eq!(view.key(ctrl_b(), &sessions), Outcome::Redraw);
    assert!(text(&view.status()).contains("Ctrl+B"), "{}", text(&view.status()));
    // Windows reports the release of Ctrl+B: it is not the key after the prefix.
    assert_eq!(view.key(KeyEvent::new_with_kind(KeyCode::Char('b'), KeyModifiers::CONTROL, KeyEventKind::Release), &sessions), Outcome::None);
    assert_eq!(view.key(key_of('c'), &sessions), Outcome::FocusChat);
    assert_eq!(view.focus, Focus::Chat);
    view.focus_terminal();
    view.zoom = true;
    assert_eq!(prefixed(&mut view, press(KeyCode::Tab, KeyModifiers::NONE), &sessions), Outcome::FocusChat);
    assert!(!view.zoom, "the chat comes back on screen");
    // Every way a terminal reports Ctrl+B arms the prefix.
    view.focus_terminal();
    for code in [KeyCode::Char('B'), KeyCode::Char('\u{2}')] {
        assert_eq!(view.key(press(code, KeyModifiers::CONTROL), &sessions), Outcome::Redraw);
        assert_eq!(view.key(key_of('c'), &sessions), Outcome::FocusChat, "{code:?}");
        view.focus_terminal();
    }
    assert!(host.writes().is_empty(), "nothing of the prefix reached the child: {:?}", host.writes());
}

#[test]
fn the_prefix_sends_a_literal_ctrl_b_detaches_explains_itself_and_drops_other_keys_with_a_hint() {
    let sessions = vec![session("t1", "test-shell", true)];
    let host = FakeHost::start(sessions.clone(), &[]);
    let mut view = attached(&host, "t1", &sessions);
    assert_eq!(prefixed(&mut view, ctrl_b(), &sessions), Outcome::None);
    assert!(host.wait(|h| h.writes() == vec![vec![2]]), "Ctrl+B Ctrl+B is the child's Ctrl+B: {:?}", host.writes());
    assert_eq!(prefixed(&mut view, key_of('?'), &sessions), Outcome::Redraw);
    assert!(text(&view.status()).contains(PREFIX_HELP), "{}", text(&view.status()));
    assert_eq!(prefixed(&mut view, key_of('w'), &sessions), Outcome::Redraw);
    assert!(text(&view.status()).contains("sin función"), "{}", text(&view.status()));
    // A character after the prefix counts whatever Shift or AltGr (Ctrl+Alt) it took to type it.
    assert_eq!(prefixed(&mut view, press(KeyCode::Char('?'), KeyModifiers::CONTROL | KeyModifiers::ALT), &sessions), Outcome::Redraw);
    assert!(text(&view.status()).contains(PREFIX_HELP));
    assert_eq!(view.key(key_of('q'), &sessions), Outcome::Redraw, "the next key takes the hint away");
    assert!(!text(&view.status()).contains(PREFIX_HELP));
    assert_eq!(prefixed(&mut view, key_of('d'), &sessions), Outcome::Detach(DETACHED.into()));
    assert!(host.wait(|h| h.writes() == vec![vec![2], b"q".to_vec()]), "only the literal Ctrl+B and `q` reached the child: {:?}", host.writes());
}

#[test]
fn n_and_p_reuse_visited_live_terminals_and_detach_each_on_close() {
    let sessions = vec![session("t1", "test-shell", true), session("t2", "codex", true), session("t3", "claude", true)];
    let host = FakeHost::start(sessions.clone(), &[]);
    let mut view = attached(&host, "t1", &sessions);
    assert_eq!(prefixed(&mut view, key_of('n'), &sessions), Outcome::Redraw);
    assert_eq!(ids(&view), ["t2"]);
    assert_eq!(prefixed(&mut view, key_of('p'), &sessions), Outcome::Redraw);
    assert_eq!(prefixed(&mut view, key_of('p'), &sessions), Outcome::Redraw);
    assert_eq!(ids(&view), ["t3"], "previous from the first wraps to the last");
    let (rows, _) = drawn(&mut view, &sessions, 60, 8);
    assert!(rows[0].contains("1:test-shell") && rows[0].contains("3:claude"), "{}", rows[0]);
    let alone = vec![session("t3", "claude", true)];
    assert_eq!(prefixed(&mut view, key_of('n'), &alone), Outcome::Redraw);
    assert_eq!(ids(&view), ["t3"]);
    assert!(text(&view.status()).contains("No hay otra terminal alojada"), "{}", text(&view.status()));
    for worker in view.close() { worker.join().unwrap(); }
    assert_eq!(host.count("attach"), 3, "{:?}", host.ops());
    assert_eq!(host.count("detach"), 3, "{:?}", host.ops());
    assert!(host.only_views(), "{:?}", host.ops());
}

#[test]
fn cycling_preserves_background_output_modes_and_queued_keys_and_pastes_in_order() {
    let sessions = vec![session("one", "test-shell", true), session("two", "codex", true)];
    let host = FakeHost::start(sessions.clone(), &[("one", b"first "), ("two", b"second ")]);
    let mut view = attached(&host, "one", &sessions);
    assert!(host.wait(|_| view.current().term().parser.screen().contents().contains("first")));
    let mut expected = Vec::new();
    for c in 'a'..='z' {
        view.key(key_of(c), &sessions);
        view.paste("!1");
        expected.extend([vec![c as u8], b"!1".to_vec()]);
    }
    assert_eq!(prefixed(&mut view, key_of('n'), &sessions), Outcome::Redraw);
    assert!(host.wait(|_| view.current().term().parser.screen().contents().contains("second")));
    assert!(host.wait(|h| h.writes() == expected), "queued bytes must drain in FIFO order");
    for i in 0..32 {
        host.output("one", format!("\r\nrow{i:02}").as_bytes());
    }
    host.output("one", b"\x1b[?2004h");
    assert_eq!(prefixed(&mut view, key_of('p'), &sessions), Outcome::Redraw);
    assert!(host.wait(|_| view.current().term().parser.screen().bracketed_paste()));
    let mut term = view.current().term();
    let history = term.history();
    assert!(history > 0);
    let mut transcript = String::new();
    for back in (0..=history).rev() {
        term.parser.screen_mut().set_scrollback(back);
        transcript.push_str(&term.parser.screen().rows(0, 58).next().unwrap());
    }
    transcript.push_str(&term.parser.screen().rows(0, 58).skip(1).collect::<String>());
    assert!(transcript.contains(&(0..32).map(|i| format!("row{i:02}")).collect::<String>()), "{transcript}");
    drop(term);
    view.paste("last");
    expected.push(b"\x1b[200~last\x1b[201~".to_vec());
    assert!(host.wait(|h| h.writes() == expected));
    assert_eq!(host.count("attach"), 2);
}

#[test]
fn remote_tabs_route_input_to_the_focused_host_and_detach_without_stopping_it() {
    let remote = |id: &str, key: &str| {
        let mut s = session(id, "cloud", true);
        s.linked_session_id = Some(format!("cloud-{}", key.repeat(32)));
        s
    };
    let sessions = vec![session("local", "test-shell", true), remote("codex", "a"), remote("claude", "b")];
    let host = FakeHost::start(sessions.clone(), &[]);
    let mut view = attached(&host, "claude", &sessions);
    let area = Rect::new(0, 0, 60, 12);
    for (i, word) in [(2, "uno"), (0, "dos"), (1, "tres"), (2, "cuatro")] {
        view.jump(&sessions[i], area);
        assert_eq!(view.focus, Focus::Terminal);
        assert_eq!(view.current().id, sessions[i].id);
        assert_eq!(view.key(key_of('z'), &sessions), Outcome::None);
        assert_eq!(view.paste(word), Outcome::Redraw);
        // The fixture echoes on the exact connection and id written to.
        assert!(host.wait(|_| view.current().term().parser.screen().contents().contains(&format!("z{word}"))));
    }
    assert_eq!(view.key(press(KeyCode::Char(']'), KeyModifiers::CONTROL), &sessions), Outcome::Detach(DETACHED.into()));
    for worker in view.close() { worker.join().unwrap(); }
    assert_eq!((host.count("attach"), host.count("detach")), (3, 3));
    assert_eq!(host.writes().concat(), b"zunozdosztreszcuatro");
    assert!(host.only_views());
}

#[test]
fn numbered_jumps_bound_the_idle_set_and_close_drains_accepted_input() {
    let sessions: Vec<_> = (0..6).map(|n| session(&format!("s{n}"), "test-shell", true)).collect();
    let host = FakeHost::start(sessions.clone(), &[]);
    let mut view = attached(&host, "s0", &sessions);
    let area = Rect::new(0, 0, 60, 12);
    view.focus_chat();
    for target in &sessions[1..] {
        view.jump(target, area);
        assert_eq!(view.focus, Focus::Chat);
        assert_eq!(view.current().id, target.id);
    }
    assert_eq!(view.recent.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["s1", "s2", "s3", "s4"]);
    assert!(host.wait(|h| h.count("detach") == 1));
    view.jump(&sessions[1], area);
    view.focus_terminal();
    let expected: Vec<_> = (0..32).map(|n| format!("paste-{n}")).collect();
    for text in &expected { assert_eq!(view.paste(text), Outcome::Redraw); }
    for worker in view.close() { worker.join().unwrap(); }
    assert_eq!(host.writes(), expected.into_iter().map(String::into_bytes).collect::<Vec<_>>());
    assert_eq!((host.count("attach"), host.count("detach")), (6, 6));
    assert!(host.only_views());
}

/// chat-decision-selector S4–S5: the strip numbers the list it is given (the terminals one can switch to); a terminal on
/// screen that is not in it (it ended) keeps its tab, without a number, and `n` leaves it for the first of the list.
#[test]
fn a_terminal_on_screen_that_left_the_list_keeps_an_unnumbered_tab_and_n_leaves_it() {
    let sessions = vec![session("t1", "test-shell", true), session("t2", "codex", false), session("t3", "claude", true)];
    let switchable = vec![sessions[0].clone(), sessions[2].clone()];
    let host = FakeHost::start(sessions.clone(), &[]);
    let mut view = attached(&host, "t2", &sessions);
    let (rows, _) = drawn(&mut view, &switchable, 60, 8);
    assert!(rows[0].contains(" 1:test-shell ") && rows[0].contains(" 2:claude "), "{}", rows[0]);
    assert!(rows[0].contains(" codex ") && !rows[0].contains(":codex"), "on screen, so it has a tab, but no number reaches it: {}", rows[0]);
    assert_eq!(prefixed(&mut view, key_of('n'), &switchable), Outcome::Redraw);
    assert_eq!(ids(&view), ["t1"]);
    assert!(host.only_views(), "{:?}", host.ops());
}

#[test]
fn percent_splits_with_another_terminal_o_and_arrows_move_the_focus_and_x_closes_the_focused_pane() {
    let sessions = vec![session("t1", "test-shell", true), session("t2", "codex", true)];
    let host = FakeHost::start(sessions.clone(), &[("t1", b"left"), ("t2", b"right")]);
    let mut view = attached(&host, "t1", &sessions);
    assert_eq!(prefixed(&mut view, key_of('o'), &sessions), Outcome::Redraw);
    assert!(text(&view.status()).contains("Sin vista dividida"), "{}", text(&view.status()));
    assert_eq!(prefixed(&mut view, press(KeyCode::Char('%'), KeyModifiers::SHIFT), &sessions), Outcome::Redraw);
    assert_eq!((ids(&view), view.focused), (vec!["t1".to_owned(), "t2".to_owned()], 1));
    assert!(host.wait(|_| view.panes[1].term().parser.screen().contents().contains("right")));
    let (rows, _) = drawn(&mut view, &sessions, 60, 8);
    assert!(rows[1].contains("test-shell") && rows[1].contains("codex"), "side by side: {}", rows[1]);
    assert!(rows[2].contains("left") && rows[2].contains("right"), "{}", rows[2]);
    assert_eq!(view.panes[0].size, (28, 4), "each terminal is as wide as its half");
    assert_eq!(prefixed(&mut view, key_of('%'), &sessions), Outcome::Redraw);
    assert!(text(&view.status()).contains("Ya hay dos paneles"));
    assert_eq!(prefixed(&mut view, key_of('o'), &sessions), Outcome::Redraw);
    assert_eq!(view.focused, 0);
    assert_eq!(prefixed(&mut view, press(KeyCode::Right, KeyModifiers::NONE), &sessions), Outcome::Redraw);
    assert_eq!(view.focused, 1);
    view.key(key_of('k'), &sessions);
    assert!(host.wait(|h| h.writes() == vec![b"k".to_vec()]), "keys go to the focused pane");
    assert_eq!(prefixed(&mut view, key_of('x'), &sessions), Outcome::Redraw);
    assert_eq!((ids(&view), view.focused), (vec!["t1".to_owned()], 0));
    assert!(host.wait(|h| h.count("detach") == 1), "the closed pane detached: {:?}", host.ops());
    assert_eq!(prefixed(&mut view, key_of('x'), &sessions), Outcome::Detach(DETACHED.into()), "the last pane closes the view");
    let alone = vec![session("t1", "test-shell", true)];
    let mut view = attached(&host, "t1", &alone);
    assert_eq!(prefixed(&mut view, key_of('%'), &alone), Outcome::Redraw);
    assert!(text(&view.status()).contains("No hay otra terminal alojada"));
    assert!(host.only_views(), "{:?}", host.ops());
}

fn mouse(kind: MouseEventKind, column: u16, row: u16) -> MouseEvent {
    MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }
}

/// `count` numbered lines, one of them `needle` lines at `needles`.
fn lines(count: usize, needles: &[usize]) -> Vec<u8> {
    (0..count).map(|i| if needles.contains(&i) { format!("needle {i}\r\n") } else { format!("l{i}\r\n") }).collect::<String>().into_bytes()
}

/// A view drawn once in 40×8 (its pane's cells are columns 1–38 of rows 2–5) with `snapshot` on its screen.
fn drawn_view(host: &FakeHost, sessions: &[SessionInfo], snapshot_end: &str) -> Attached {
    let mut view = attached(host, &sessions[0].id, sessions);
    assert!(host.wait(|_| view.current().term().parser.screen().contents().contains(snapshot_end)));
    drawn(&mut view, sessions, 40, 8);
    view
}

#[test]
fn the_wheel_scrolls_the_history_of_a_pane_whose_child_takes_no_mouse_and_a_key_snaps_back_to_live() {
    let sessions = vec![session("t1", "test-shell", true)];
    let host = FakeHost::start(sessions.clone(), &[("t1", &lines(30, &[]))]);
    let mut view = drawn_view(&host, &sessions, "l29");
    assert_eq!(view.mouse(mouse(MouseEventKind::ScrollUp, 10, 3)), Pointer::Redraw);
    assert_eq!(view.current().scroll, 3);
    let (rows, _) = drawn(&mut view, &sessions, 40, 8);
    assert!(rows[2].contains("l24"), "three rows back:\n{}", rows.join("\n"));
    assert!(text(&view.status()).contains("historial −3"), "{}", text(&view.status()));
    // Output keeps the rows on screen where they are: the history grows under them.
    host.output("t1", b"new\r\n");
    assert!(host.wait(|_| view.current().term().parser.screen().contents().contains("new")));
    let (rows, _) = drawn(&mut view, &sessions, 40, 8);
    assert!(rows[2].contains("l24"), "output does not move the history in view:\n{}", rows.join("\n"));
    assert_eq!(view.mouse(mouse(MouseEventKind::ScrollDown, 10, 3)), Pointer::Redraw);
    assert_eq!(view.mouse(mouse(MouseEventKind::ScrollDown, 10, 3)), Pointer::Redraw);
    assert_eq!(view.current().scroll, 0);
    assert_eq!(view.mouse(mouse(MouseEventKind::ScrollDown, 10, 3)), Pointer::Taken, "down on the live screen changes nothing");
    view.mouse(mouse(MouseEventKind::ScrollUp, 10, 3));
    assert_eq!(view.key(key_of('a'), &sessions), Outcome::Redraw, "a key snaps back to live");
    assert_eq!(view.current().scroll, 0);
    assert!(host.wait(|h| h.writes() == vec![b"a".to_vec()]), "and is sent: {:?}", host.writes());
}

#[test]
fn a_child_that_asked_for_the_mouse_gets_it_at_its_own_cells_and_a_press_focuses_its_pane() {
    let sessions = vec![session("t1", "test-shell", true)];
    let host = FakeHost::start(sessions.clone(), &[("t1", b"\x1b[?1000;1006hready")]);
    let mut view = drawn_view(&host, &sessions, "ready");
    view.focus_chat();
    assert_eq!(view.mouse(mouse(MouseEventKind::Down(MouseButton::Left), 1, 2)), Pointer::Redraw, "the press moves the focus");
    assert_eq!(view.focus, Focus::Terminal);
    assert_eq!(view.mouse(mouse(MouseEventKind::ScrollUp, 5, 4)), Pointer::Taken);
    assert_eq!(view.current().scroll, 0, "the child's wheel, not the history");
    assert!(host.wait(|h| h.writes() == vec![b"\x1b[<0;1;1M".to_vec(), b"\x1b[<64;5;3M".to_vec()]), "pane cells, not screen cells: {:?}", host.writes());
    assert_eq!(view.mouse(mouse(MouseEventKind::Down(MouseButton::Left), 0, 2)), Pointer::Pass, "the frame's border is no cell of the child");
    assert_eq!(view.mouse(mouse(MouseEventKind::ScrollUp, 10, 7)), Pointer::Pass, "nor is the status bar");
}

#[test]
fn a_left_press_without_mouse_reporting_anchors_a_selection_in_the_pane_and_a_right_click_pastes() {
    let sessions = vec![session("t1", "test-shell", true)];
    let host = FakeHost::start(sessions.clone(), &[("t1", b"text")]);
    let mut view = drawn_view(&host, &sessions, "text");
    assert_eq!(view.mouse(mouse(MouseEventKind::Down(MouseButton::Left), 3, 2)), Pointer::Select(Rect::new(1, 2, 38, 4)));
    assert_eq!(view.mouse(mouse(MouseEventKind::Down(MouseButton::Right), 3, 2)), Pointer::Paste);
    assert_eq!(view.mouse(mouse(MouseEventKind::Moved, 3, 2)), Pointer::Taken);
    assert!(host.writes().is_empty(), "nothing reached a child that asked for no mouse");
}

#[test]
fn cloud_page_keys_read_history_without_sending_input_or_snapping_to_new_output() {
    let sessions = vec![session("t1", crate::terminal::protocol::PROGRAM_CLOUD, true)];
    let host = FakeHost::start(sessions.clone(), &[("t1", &lines(30, &[]))]);
    let mut view = drawn_view(&host, &sessions, "l29");
    let page = |code| press(code, KeyModifiers::NONE);
    assert_eq!(view.key(page(KeyCode::PageUp), &sessions), Outcome::Redraw);
    assert_eq!(view.current().scroll, 4);
    let before = drawn(&mut view, &sessions, 40, 8).0;
    host.output("t1", b"new output\r\n");
    assert!(host.wait(|_| view.current().term().parser.screen().contents().contains("new output")));
    let after = drawn(&mut view, &sessions, 40, 8).0;
    assert!(before[2].contains("l23") && after[2].contains("l23"));
    assert_eq!(view.key(page(KeyCode::PageDown), &sessions), Outcome::Redraw);
    assert_eq!(view.current().scroll, 1);
    assert_eq!(view.key(page(KeyCode::End), &sessions), Outcome::Redraw);
    assert_eq!(view.current().scroll, 0);
    assert!(host.writes().is_empty());
}

#[test]
fn ctrl_b_bracket_opens_the_history_mode_whose_keys_move_and_q_or_esc_leave() {
    let sessions = vec![session("t1", "test-shell", true)];
    let host = FakeHost::start(sessions.clone(), &[("t1", &lines(30, &[]))]);
    let mut view = drawn_view(&host, &sessions, "l29");
    let history = view.current().term().parser.screen().scrollback_len();
    assert!(history >= 20, "{history}");
    assert_eq!(prefixed(&mut view, key_of('['), &sessions), Outcome::Redraw);
    assert!(text(&view.status()).contains("modo historial"), "{}", text(&view.status()));
    for (code, expected) in [(KeyCode::PageUp, 4), (KeyCode::Up, 5), (KeyCode::Down, 4), (KeyCode::PageDown, 0), (KeyCode::Down, 0), (KeyCode::Home, history), (KeyCode::Up, history), (KeyCode::End, 0)] {
        assert_eq!(view.key(press(code, KeyModifiers::NONE), &sessions), Outcome::Redraw, "{code:?}");
        assert_eq!(view.current().scroll, expected, "{code:?}");
    }
    assert_eq!(view.key(key_of('w'), &sessions), Outcome::Redraw);
    assert!(text(&view.status()).contains("q o Esc sale"), "other keys explain the mode: {}", text(&view.status()));
    view.key(press(KeyCode::PageUp, KeyModifiers::NONE), &sessions);
    assert_eq!(view.key(key_of('q'), &sessions), Outcome::Redraw);
    assert_eq!(view.current().scroll, 0, "leaving goes back to the live screen");
    assert!(!text(&view.status()).contains("modo historial"));
    prefixed(&mut view, key_of('['), &sessions);
    assert_eq!(view.key(press(KeyCode::Esc, KeyModifiers::NONE), &sessions), Outcome::Redraw);
    assert!(!text(&view.status()).contains("modo historial"));
    view.key(key_of('k'), &sessions);
    assert!(host.wait(|h| h.writes() == vec![b"k".to_vec()]), "nothing of the mode reached the child: {:?}", host.writes());
}

#[test]
fn slash_in_the_history_mode_finds_the_nearest_older_line_and_n_the_next_one() {
    let sessions = vec![session("t1", "test-shell", true)];
    let host = FakeHost::start(sessions.clone(), &[("t1", &lines(30, &[5, 20]))]);
    let mut view = drawn_view(&host, &sessions, "l29");
    prefixed(&mut view, key_of('['), &sessions);
    assert_eq!(view.key(key_of('/'), &sessions), Outcome::Redraw);
    for c in "needle".chars() {
        view.key(key_of(c), &sessions);
    }
    assert!(text(&view.status()).contains("buscar: needle"), "{}", text(&view.status()));
    assert_eq!(view.key(press(KeyCode::Enter, KeyModifiers::NONE), &sessions), Outcome::Redraw);
    let (rows, _) = drawn(&mut view, &sessions, 40, 8);
    assert!(rows[2].contains("needle 20"), "the match is the top row:\n{}", rows.join("\n"));
    assert_eq!(view.key(key_of('n'), &sessions), Outcome::Redraw);
    let (rows, _) = drawn(&mut view, &sessions, 40, 8);
    assert!(rows[2].contains("needle 5"), "the next older match:\n{}", rows.join("\n"));
    assert_eq!(view.key(key_of('n'), &sessions), Outcome::Redraw);
    assert!(text(&view.status()).contains("sin más coincidencias"), "{}", text(&view.status()));
    assert!(rows[2].contains("needle 5"), "a search that finds nothing more stays where it was");
    assert!(host.writes().is_empty(), "{:?}", host.writes());
}

/// Waits up to `seconds` for `done` to hold.
fn within(seconds: u64, mut done: impl FnMut() -> bool) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(seconds);
    while std::time::Instant::now() < deadline {
        if done() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    done()
}

#[test]
fn a_notice_is_said_for_a_few_seconds_and_then_the_way_out_comes_back() {
    // T3f A1: a notice of the attachment never hides «Ctrl+] volver» for good.
    let sessions = vec![session("t1", "test-shell", true)];
    let host = FakeHost::start(sessions.clone(), &[]);
    let view = attached(&host, "t1", &sessions);
    host.push(serde_json::json!({"ev":"output", "id":"t1", "data":"not base64 !"}));
    assert!(host.wait(|_| text(&view.status()).contains("ilegible")), "{}", text(&view.status()));
    assert!(!text(&view.status()).contains("Ctrl+] volver"), "the notice is said in its place for a while");
    // Then it goes on its own: the loop is asked for one more frame, and the way out is back in it.
    assert!(within(10, || view.take_dirty() && text(&view.status()).contains("Ctrl+B prefijo · Ctrl+] volver")), "{}", text(&view.status()));
    assert!(!text(&view.status()).contains("ilegible"), "{}", text(&view.status()));
    assert!(view.current().term().notice.is_none(), "the notice is gone, not only hidden");
}

#[test]
fn with_the_chat_focused_the_status_bar_offers_the_keys_that_work_from_there() {
    // T3f A2: from the chat, Ctrl+B gives the keys back to the terminal (no prefix there) and Ctrl+] detaches.
    let sessions = vec![session("t1", "test-shell", true)];
    let host = FakeHost::start(sessions.clone(), &[]);
    let mut view = attached(&host, "t1", &sessions);
    view.focus_chat();
    let status = text(&view.status());
    assert!(status.contains("foco: chat") && status.contains("Ctrl+B terminal · Ctrl+] volver"), "{status}");
    assert!(!status.contains("prefijo"), "Ctrl+B is no prefix in the chat: {status}");
    view.focus_terminal();
    assert!(text(&view.status()).contains("Ctrl+B prefijo · Ctrl+] volver"), "{}", text(&view.status()));
}

#[test]
fn ctrl_c_in_the_history_mode_goes_back_to_the_live_screen_and_reaches_the_child() {
    // T3f A3 (S7: inside an attached terminal Ctrl+C stays a byte for the child): one press does both.
    let sessions = vec![session("t1", "test-shell", true)];
    let host = FakeHost::start(sessions.clone(), &[("t1", &lines(30, &[]))]);
    let mut view = drawn_view(&host, &sessions, "l29");
    let ctrl_c = press(KeyCode::Char('c'), KeyModifiers::CONTROL);
    prefixed(&mut view, key_of('['), &sessions);
    view.key(press(KeyCode::PageUp, KeyModifiers::NONE), &sessions);
    assert_eq!(view.current().scroll, 4);
    assert_eq!(view.key(ctrl_c, &sessions), Outcome::Redraw, "the mode is left on screen");
    assert_eq!(view.current().scroll, 0, "back on the live screen");
    assert!(!text(&view.status()).contains("modo historial"), "{}", text(&view.status()));
    assert!(host.wait(|h| h.writes() == vec![vec![3]]), "the child got its Ctrl+C: {:?}", host.writes());
    // While a search is typed too.
    prefixed(&mut view, key_of('['), &sessions);
    view.key(key_of('/'), &sessions);
    view.key(key_of('l'), &sessions);
    assert_eq!(view.key(ctrl_c, &sessions), Outcome::Redraw);
    let status = text(&view.status());
    assert!(!status.contains("modo historial") && !status.contains("buscar:"), "{status}");
    assert!(host.wait(|h| h.writes() == vec![vec![3], vec![3]]), "{:?}", host.writes());
}

#[test]
fn a_screen_too_small_for_the_pane_never_resizes_the_host_says_so_and_fits_once_there_is_room() {
    // T3f A4: `o` on a screen too small for the layout opens the view over an empty area.
    let sessions = vec![session("t1", "test-shell", true)];
    let host = FakeHost::start(sessions.clone(), &[("t1", b"hola")]);
    let mut view = Attached::open(&sessions[0], Rect::default(), host.config());
    assert!(host.wait(|h| h.count("attach") == 1), "{:?}", host.ops());
    assert_eq!(host.count("resize"), 0, "the host terminal keeps its size: {:?}", host.ops());
    // A pane with room for a two-row screen is still too small, and says so.
    let (rows, _) = drawn(&mut view, &sessions, 40, 6);
    assert!(rows.iter().any(|r| r.contains("pantalla demasiado pequeña")), "{}", rows.join("\n"));
    // With room the terminal gets the pane's size, once.
    let (rows, _) = drawn(&mut view, &sessions, 40, 8);
    assert!(!rows.iter().any(|r| r.contains("pantalla demasiado pequeña")), "{}", rows.join("\n"));
    view.key(key_of('k'), &sessions);
    // The worker takes its commands in order: once `k` is written, every resize before it was sent.
    assert!(host.wait(|h| h.writes() == vec![b"k".to_vec()]), "{:?}", host.writes());
    assert_eq!(host.count("resize"), 1, "only the size with room reached the host: {:?}", host.ops());
    assert_eq!(view.current().size, (38, 4));
}

#[test]
fn a_write_the_host_refuses_is_said_while_the_terminal_stays_live_and_watched() {
    // T3f A7: a refused write is its own notice, never «desconectada»; the attachment goes on.
    let sessions = vec![session("t1", "test-shell", true)];
    let host = FakeHost::start(sessions.clone(), &[]);
    let mut view = attached(&host, "t1", &sessions);
    host.refuse_writes(true);
    assert_eq!(view.key(key_of('x'), &sessions), Outcome::None);
    assert!(host.wait(|_| text(&view.status()).contains("No se pudo escribir")), "{}", text(&view.status()));
    let status = text(&view.status());
    assert!(status.contains("vivo") && !status.contains("desconectada"), "{status}");
    assert!(view.current().term().problem.is_none(), "{:?}", view.current().term().problem);
    // The next key reaches the child, and an exit is still seen.
    host.refuse_writes(false);
    view.key(key_of('y'), &sessions);
    assert!(host.wait(|h| h.writes() == vec![b"y".to_vec()]), "{:?}", host.writes());
    host.push(serde_json::json!({"ev":"exit", "id":"t1", "code":0}));
    assert!(host.wait(|_| text(&view.status()).contains("finalizado (código 0)")), "{}", text(&view.status()));
    assert!(host.only_views(), "{:?}", host.ops());
}

#[test]
fn z_zooms_the_pane_and_again_brings_the_chat_back() {
    let sessions = vec![session("t1", "test-shell", true)];
    let host = FakeHost::start(sessions.clone(), &[]);
    let mut view = attached(&host, "t1", &sessions);
    assert_eq!(prefixed(&mut view, key_of('z'), &sessions), Outcome::Redraw);
    assert!(view.zoom);
    assert_eq!(prefixed(&mut view, key_of('z'), &sessions), Outcome::Redraw);
    assert!(!view.zoom);
}

#[test]
fn reliability_wheel_over_alt_screen_delegates_to_the_child_without_stealing_mouse_reports() {
    let sessions = vec![session("t1", "codex", true)];
    let host = FakeHost::start(sessions.clone(), &[("t1", b"\x1b[?1049hready")]);
    let mut view = drawn_view(&host, &sessions, "ready");
    assert_eq!(view.current().history(), 0, "alternate buffer has no local history");
    assert_eq!(view.mouse(mouse(MouseEventKind::ScrollUp, 5, 4)), Pointer::Taken);
    assert_eq!(view.mouse(mouse(MouseEventKind::ScrollDown, 5, 4)), Pointer::Taken);
    let pages = vec![b"\x1b[5~".to_vec(), b"\x1b[6~".to_vec()];
    assert!(host.wait(|h| h.writes() == pages), "child scroll keys: {:?}", host.writes());
    // A synthetic child interprets the received keys and emits a replacement alternate-screen page.
    for (key, marker) in host.writes().into_iter().zip(["older fixture page", "newer fixture page"]) {
        let page: &[u8] = match key.as_slice() {
            b"\x1b[5~" => b"\x1b[2J\x1b[Holder fixture page",
            b"\x1b[6~" => b"\x1b[2J\x1b[Hnewer fixture page",
            other => panic!("unexpected paging bytes: {other:?}"),
        };
        host.output("t1", page);
        assert!(host.wait(|_| view.current().term().parser.screen().contents().contains(marker)));
        let (rows, _) = drawn(&mut view, &sessions, 40, 8);
        assert!(rows[2].contains(marker), "wheel response is visible in the pane: {rows:?}");
    }
    assert!(matches!(view.mouse(mouse(MouseEventKind::Down(MouseButton::Left), 5, 4)), Pointer::Select(_)));
    host.output("t1", b"\x1b[?1000;1006h");
    assert!(host.wait(|_| view.current().term().modes().mouse != 0));
    assert_eq!(view.mouse(mouse(MouseEventKind::ScrollUp, 5, 4)), Pointer::Taken);
    let mut forwarded = pages;
    forwarded.push(b"\x1b[<64;5;3M".to_vec());
    assert!(host.wait(|h| h.writes() == forwarded), "native reporting takes priority: {:?}", host.writes());
}

/// Gentle Shell asks for the mouse before its console reads VT input, and ConPTY keeps that request to itself: the pane
/// sees a full-screen program with no mouse. A page key there skips most of a screen per notch; its viewport takes
/// wheel reports anyway, a line each.
#[test]
fn the_wheel_over_full_screen_gentle_shell_moves_it_by_lines_and_never_by_pages() {
    let sessions = vec![session("t1", "gentle-shell", true)];
    let host = FakeHost::start(sessions.clone(), &[("t1", b"\x1b[?1049hready")]);
    let mut view = drawn_view(&host, &sessions, "ready");
    assert_eq!(view.mouse(mouse(MouseEventKind::ScrollUp, 5, 4)), Pointer::Taken);
    assert_eq!(view.mouse(mouse(MouseEventKind::ScrollDown, 5, 4)), Pointer::Taken);
    let notches = vec![b"\x1b[<64;5;3M".repeat(3), b"\x1b[<65;5;3M".repeat(3)];
    assert!(host.wait(|h| h.writes() == notches), "{:?}", host.writes());
    assert!(matches!(view.mouse(mouse(MouseEventKind::Down(MouseButton::Left), 5, 4)), Pointer::Select(_)), "only the wheel: a drag still selects in Aether");
    // Out of the full screen it is a program like any other: the pane's own history.
    host.output("t1", b"\x1b[?1049l");
    assert!(host.wait(|_| !view.current().term().parser.screen().alternate_screen()));
    view.mouse(mouse(MouseEventKind::ScrollUp, 5, 4));
    assert_eq!(host.writes(), notches, "nothing more was sent");
}

/// Ctrl+↑/↓ is the wheel's key, whatever the wheel does over that program; plain arrows stay the program's own history.
#[test]
fn ctrl_arrows_scroll_the_focused_terminal_as_the_wheel_does_and_plain_arrows_reach_the_child() {
    let ctrl = |code| press(code, KeyModifiers::CONTROL);
    let sessions = vec![session("t1", "test-shell", true)];
    let host = FakeHost::start(sessions.clone(), &[("t1", &lines(30, &[]))]);
    let mut view = drawn_view(&host, &sessions, "l29");
    assert_eq!(view.key(ctrl(KeyCode::Up), &sessions), Outcome::Redraw);
    assert_eq!(view.key(ctrl(KeyCode::Up), &sessions), Outcome::Redraw, "the next one goes further back instead of snapping to live");
    assert_eq!(view.current().scroll, 6);
    assert_eq!(view.key(ctrl(KeyCode::Down), &sessions), Outcome::Redraw);
    assert_eq!(view.current().scroll, 3);
    assert!(host.writes().is_empty(), "scrolling is not typing: {:?}", host.writes());
    assert_eq!(view.key(press(KeyCode::Up, KeyModifiers::NONE), &sessions), Outcome::Redraw);
    assert_eq!(view.key(press(KeyCode::Up, KeyModifiers::CONTROL | KeyModifiers::SHIFT), &sessions), Outcome::None);
    assert!(host.wait(|h| h.writes() == vec![b"\x1b[A".to_vec(), b"\x1b[1;6A".to_vec()]), "{:?}", host.writes());

    // Full screen: the program scrolls, at the middle of its pane (columns 1-38, rows 2-5 of the frame).
    for (program, snapshot, up, down) in [
        ("gentle-shell", &b"\x1b[?1049hready"[..], b"\x1b[<64;20;3M".repeat(3), b"\x1b[<65;20;3M".repeat(3)),
        ("opencode", &b"\x1b[?1049h\x1b[?1000;1006hready"[..], b"\x1b[<64;20;3M".to_vec(), b"\x1b[<65;20;3M".to_vec()),
        ("codex", &b"\x1b[?1049hready"[..], b"\x1b[5~".to_vec(), b"\x1b[6~".to_vec()),
    ] {
        let sessions = vec![session("t1", program, true)];
        let host = FakeHost::start(sessions.clone(), &[("t1", snapshot)]);
        let mut view = drawn_view(&host, &sessions, "ready");
        assert_eq!(view.key(ctrl(KeyCode::Up), &sessions), Outcome::None, "{program}");
        assert_eq!(view.key(ctrl(KeyCode::Down), &sessions), Outcome::None, "{program}");
        assert!(host.wait(|h| h.writes() == vec![up.clone(), down.clone()]), "{program}: {:?}", host.writes());
    }
}

/// «Riel · Órbita» on for this test thread, back to classic when dropped.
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

/// bandeja-riel-orbita S11: «Terminal: pantalla completa con una fila de pestañas». With «Riel · Órbita» a terminal
/// opens zoomed; the view is its tabs on one row (with what the status bar says that one needs and the way back at the
/// right) and the child's screen under it, with no border and no status bar; the terminal is sized to all of it. Out of
/// the zoom it is the classic view again.
#[test]
fn with_the_rail_a_terminal_opens_full_screen_under_one_row_of_tabs_with_no_border_and_no_status_bar() {
    let _rail = Rail::on();
    let sessions = vec![session("t1", "test-shell", true), session("t2", "codex", true)];
    let host = FakeHost::start(sessions.clone(), &[("t1", b"$ hola")]);
    let mut view = attached(&host, "t1", &sessions);
    assert!(view.zoom && view.bare(), "it opens full screen");
    assert!(host.wait(|_| view.current().term().parser.screen().contents().contains("hola")));
    let (rows, cursor) = drawn(&mut view, &sessions, 80, 8);
    assert!(rows[0].contains("1:test-shell") && rows[0].trim_end().ends_with("Ctrl+] volver   ✦ AETHER"), "{}", rows[0]);
    assert!(rows[1].starts_with("$ hola"), "no border: {}", rows.join("\n"));
    assert!(rows.iter().all(|row| !row.contains('╭') && !row.contains("vivo") && !row.contains("foco")), "{}", rows.join("\n"));
    assert_eq!(cursor, ratatui::layout::Position::new(6, 1));
    assert!(host.wait(|h| h.count("resize") == 2), "{:?}", host.ops());
    assert_eq!(view.current().size, (80, 7), "every row but the tabs'");
    // The prefix is said where the status bar said it.
    view.key(ctrl_b(), &sessions);
    let (rows, _) = drawn(&mut view, &sessions, 80, 8);
    assert!(rows[0].contains("Ctrl+B…"), "{}", rows[0]);
    // Narrow, the tabs stay whole and what is said at their right takes the room left.
    let (rows, _) = drawn(&mut view, &sessions, 40, 8);
    assert!(rows[0].contains(" 1:test-shell ") && rows[0].contains(" 2:codex ") && !rows[0].contains("AETHER"), "{}", rows[0]);
    view.key(press(KeyCode::Char('z'), KeyModifiers::NONE), &sessions);
    assert!(!view.bare());
    let (rows, _) = drawn(&mut view, &sessions, 40, 8);
    assert!(rows[7].contains("vivo") && rows[1].contains('╭'), "unzoomed: the classic view: {}", rows.join("\n"));
    // The chat takes the keys, then the terminal again: full screen again.
    view.focus_chat();
    view.focus_terminal();
    assert!(view.bare());
}

#[test]
fn input_sent_to_the_child_makes_its_echo_due_and_a_view_at_rest_or_a_refused_key_does_not() {
    let sessions = vec![session("t1", "test-shell", true)];
    let host = FakeHost::start(sessions.clone(), &[]);
    let mut view = attached(&host, "t1", &sessions);
    assert!(!view.awaiting_echo(), "nothing was typed yet");
    // Keys the view keeps (the prefix, a release) send nothing: no echo is due.
    assert_eq!(view.key(KeyEvent::new_with_kind(KeyCode::Char('x'), KeyModifiers::NONE, KeyEventKind::Release), &sessions), Outcome::None);
    assert_eq!(view.key(press(KeyCode::Char('b'), KeyModifiers::CONTROL), &sessions), Outcome::Redraw);
    assert!(!view.awaiting_echo());
    assert_eq!(view.key(press(KeyCode::Esc, KeyModifiers::NONE), &sessions), Outcome::Redraw);
    assert!(!view.awaiting_echo(), "a key after the prefix is the view's");
    // The key also takes the prefix's hint away, so the bar is drawn again.
    assert_eq!(view.key(press(KeyCode::Char('x'), KeyModifiers::NONE), &sessions), Outcome::Redraw);
    assert!(view.awaiting_echo(), "a typed key's echo is due");
    assert!(host.wait(|h| h.writes() == vec![b"x".to_vec()]), "{:?}", host.writes());
    std::thread::sleep(pane::ECHO_WINDOW);
    assert!(!view.awaiting_echo(), "once the window passed the loop rests again");
    assert_eq!(view.paste("hola"), Outcome::Redraw);
    assert!(view.awaiting_echo(), "a paste is input too");
}

#[test]
fn a_pane_read_back_shows_where_its_rows_are_on_its_right_edge_and_the_live_screen_shows_no_thumb() {
    let sessions = vec![session("t1", "test-shell", true)];
    let host = FakeHost::start(sessions.clone(), &[("t1", &lines(30, &[]))]);
    let mut view = drawn_view(&host, &sessions, "l29");
    // The right edge of the pane's frame, beside its four rows of cells (rows 2–5 of a 40×8 frame).
    let edge = |rows: &[String]| -> Vec<char> { (2..6).map(|r| rows[r].chars().nth(39).unwrap()).collect() };
    let (rows, _) = drawn(&mut view, &sessions, 40, 8);
    assert_eq!(edge(&rows), vec!['│'; 4], "live: the plain frame\n{}", rows.join("\n"));
    view.mouse(mouse(MouseEventKind::ScrollUp, 10, 3));
    let (rows, _) = drawn(&mut view, &sessions, 40, 8);
    let near = edge(&rows);
    assert_eq!(near.iter().filter(|c| **c == '┃').count(), 1, "one row of thumb: {near:?}\n{}", rows.join("\n"));
    assert!(near[2] == '┃' || near[3] == '┃', "three rows back of a long history is near the bottom: {near:?}");
    for _ in 0..20 {
        view.mouse(mouse(MouseEventKind::ScrollUp, 10, 3));
    }
    let (rows, _) = drawn(&mut view, &sessions, 40, 8);
    assert_eq!(edge(&rows)[0], '┃', "all the way back is the top: {:?}", edge(&rows));
    assert!(rows[1].contains("● test-shell"), "the title says the state and the name: {}", rows[1]);
}

#[test]
fn a_pane_without_the_keys_keeps_its_childs_cursor_dimmed_and_the_focused_one_gets_the_real_cursor() {
    let sessions = vec![session("t1", "test-shell", true)];
    let host = FakeHost::start(sessions.clone(), &[("t1", b"ready")]);
    let mut view = drawn_view(&host, &sessions, "ready");
    let draw = |view: &mut Attached| {
        let mut terminal = Terminal::new(TestBackend::new(40, 8)).unwrap();
        terminal.draw(|frame| view.render(frame, Rect::new(0, 0, 40, 8), &sessions)).unwrap();
        (terminal.backend().buffer()[(6, 2)].bg, terminal.get_cursor_position().unwrap())
    };
    // «ready» ends at column 5 of the child's first row: cell (6, 2) of the frame.
    let (bg, cursor) = draw(&mut view);
    assert_eq!(cursor, ratatui::layout::Position::new(6, 2), "the focused pane places the terminal's cursor");
    assert_ne!(bg, theme::FAINT);
    view.focus_chat();
    let (bg, _) = draw(&mut view);
    assert_eq!(bg, theme::FAINT, "with the keys in the chat the cursor stays in view, dimmed");
}
