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
    assert!(host.wait(|h| h.count("attach") >= 1), "{:?}", h_ops(host));
    view
}

fn h_ops(host: &FakeHost) -> Vec<String> {
    host.ops()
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
fn n_and_p_move_the_pane_to_the_next_or_previous_hosted_terminal_detaching_the_one_it_showed() {
    let sessions = vec![session("t1", "test-shell", true), session("t2", "codex", true), session("t3", "claude", true)];
    let host = FakeHost::start(sessions.clone(), &[]);
    let mut view = attached(&host, "t1", &sessions);
    assert_eq!(prefixed(&mut view, key_of('n'), &sessions), Outcome::Redraw);
    assert_eq!(ids(&view), ["t2"]);
    assert_eq!(prefixed(&mut view, key_of('p'), &sessions), Outcome::Redraw);
    assert_eq!(prefixed(&mut view, key_of('p'), &sessions), Outcome::Redraw);
    assert_eq!(ids(&view), ["t3"], "previous from the first wraps to the last");
    assert!(host.wait(|h| h.count("attach") == 4 && h.count("detach") == 3), "{:?}", host.ops());
    let (rows, _) = drawn(&mut view, &sessions, 60, 8);
    assert!(rows[0].contains("1:test-shell") && rows[0].contains("3:claude"), "{}", rows[0]);
    let alone = vec![session("t3", "claude", true)];
    assert_eq!(prefixed(&mut view, key_of('n'), &alone), Outcome::Redraw);
    assert_eq!(ids(&view), ["t3"]);
    assert!(text(&view.status()).contains("No hay otra terminal alojada"), "{}", text(&view.status()));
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
