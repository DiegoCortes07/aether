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
    assert_eq!(view.key(press(KeyCode::Char('c'), KeyModifiers::CONTROL)), Outcome::None);
    assert_eq!(view.key(KeyEvent::new_with_kind(KeyCode::Char('c'), KeyModifiers::CONTROL, KeyEventKind::Release)), Outcome::None);
    assert_eq!(view.key(press(KeyCode::Char('q'), KeyModifiers::NONE)), Outcome::None);
    assert_eq!(view.key(press(KeyCode::Up, KeyModifiers::NONE)), Outcome::None);
    assert_eq!(view.paste("hola"), Outcome::Redraw);
    assert!(host.wait(|h| h.writes() == vec![vec![3], b"q".to_vec(), b"\x1b[A".to_vec(), b"hola".to_vec()]), "{:?}", host.writes());
    assert_eq!(view.key(press(KeyCode::Char(']'), KeyModifiers::CONTROL)), Outcome::Detach(DETACHED.into()));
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
    assert_eq!(view.key(press(KeyCode::Char('x'), KeyModifiers::NONE)), Outcome::Redraw);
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
    for part in ["claude · mi tarea", "t-abcdef01", "vivo", "foco: terminal", "Ctrl+] volver"] {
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
