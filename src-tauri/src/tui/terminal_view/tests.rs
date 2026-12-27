use super::*;
use crate::terminal::protocol::{self, HostInfo, PROTOCOL_VERSION};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::sync::Mutex;

#[test]
fn a_missing_list_reply_does_not_detach_the_raw_view_or_delay_keys_until_recovery() {
    use super::pane::tests::{session, FakeHost};
    let host = FakeHost::start(vec![session("same", "codex", true)], &[("same", b"screen")]);
    let (tx, rx) = mpsc::sync_channel(CAPACITY);
    let (commands, command_rx) = mpsc::sync_channel(CAPACITY);
    let overflow = Arc::new(AtomicBool::new(false));
    let client = TerminalClient::existing(host.config(), view_events("same".into(), tx.clone(), overflow.clone()));
    let handle = std::thread::spawn(move || worker(client, "same".into(), (80, 24), command_rx, tx, overflow, Arc::new(AtomicBool::new(false))));
    assert!(matches!(rx.recv_timeout(ARRIVES), Ok(Update::Event(TermEvent::Output { snapshot: true, .. }))));
    host.interrupt_observation(true);
    assert!(matches!(rx.recv_timeout(ARRIVES), Ok(Update::Notice(RECONNECTING))));
    commands.send(Command::Input(b"stale".to_vec())).unwrap();
    commands.send(Command::Resize(78, 22)).unwrap();
    let lists = host.count("list");
    assert!(host.wait(|host| host.count("list") > lists));
    host.interrupt_observation(false);
    assert!(matches!(rx.recv_timeout(ARRIVES), Ok(Update::Notice(RECONNECTED))));
    commands.send(Command::Input(b"fresh".to_vec())).unwrap();
    assert!(host.wait(|host| host.writes() == [b"fresh".to_vec()]));
    drop(commands);
    handle.join().unwrap();
    assert_eq!(host.writes(), [b"fresh".to_vec()]);
    assert_eq!(host.count("resize"), 2);
    assert!(host.only_views());
}

/// How long a test waits for something that must arrive. Longer than the client's own `REQUEST_TIMEOUT`: on a slow
/// machine the client's error is what the test reports, never this wait. A passing test does not spend it.
const ARRIVES: Duration = Duration::from_secs(20);

fn mouse(kind: crossterm::event::MouseEventKind, modifiers: KeyModifiers) -> Event {
    Event::Mouse(crossterm::event::MouseEvent { kind, column: 9, row: 4, modifiers })
}

#[test]
fn native_boundary_preserves_navigation_modifiers() {
    use crossterm::event::{KeyEvent, KeyModifiers as M};
    let view = NativeView::default();
    for (code, mods, expected) in [
        (KeyCode::PageUp, M::SHIFT, "\x1b[5;2~"),
        (KeyCode::PageDown, M::CONTROL, "\x1b[6;5~"),
        (KeyCode::Up, M::CONTROL | M::SHIFT, "\x1b[1;6A"),
        (KeyCode::Left, M::ALT, "\x1b[1;3D"),
        (KeyCode::Home, M::SHIFT, "\x1b[1;2H"),
        (KeyCode::Delete, M::ALT | M::CONTROL, "\x1b[3;7~"),
    ] { assert_eq!(view.input(Event::Key(KeyEvent::new(code, mods))), Some(expected.as_bytes().to_vec()), "{code:?} {mods:?}"); }
    for (code, number) in [(KeyCode::PageUp, 5), (KeyCode::PageDown, 6)] {
        for (mods, parameter) in [(M::NONE, 1), (M::SHIFT, 2), (M::ALT, 3),
            (M::ALT | M::SHIFT, 4), (M::CONTROL, 5), (M::CONTROL | M::SHIFT, 6),
            (M::CONTROL | M::ALT, 7), (M::CONTROL | M::ALT | M::SHIFT, 8)] {
            let expected = if parameter == 1 { format!("\x1b[{number}~") } else { format!("\x1b[{number};{parameter}~") };
            assert_eq!(view.input(Event::Key(KeyEvent::new(code, mods))), Some(expected.into_bytes()));
        }
    }
}

#[test]
fn native_boundary_obeys_streamed_mouse_modes_and_forwards_wheel_not_arrows() {
    use crossterm::event::{MouseEventKind as K, MouseButton as B, KeyModifiers as M};
    let mut view = NativeView::default();
    let mut out = Vec::new();
    assert_eq!(view.input(mouse(K::ScrollUp, M::NONE)), Some(vec![]));
    for bytes in [b"\x1b[?10".as_slice(), b"00;1006h"] { view.output(&mut out, bytes, false).unwrap(); }
    assert_eq!(out, b"\x1b[?1000;1006h");
    assert_eq!(view.input(mouse(K::ScrollUp, M::NONE)), Some(b"\x1b[<64;10;5M".to_vec()));
    assert_eq!(view.input(mouse(K::ScrollDown, M::CONTROL)), Some(b"\x1b[<81;10;5M".to_vec()));
    assert_eq!(view.input(mouse(K::Down(B::Left), M::SHIFT)), Some(b"\x1b[<4;10;5M".to_vec()));
    assert_eq!(view.input(mouse(K::Up(B::Left), M::NONE)), Some(b"\x1b[<0;10;5m".to_vec()));
    assert_eq!(view.input(mouse(K::Drag(B::Left), M::NONE)), Some(vec![]));
    view.output(&mut out, b"\x1b[?1002h", false).unwrap();
    assert_eq!(view.input(mouse(K::Drag(B::Left), M::NONE)), Some(b"\x1b[<32;10;5M".to_vec()));
    view.output(&mut out, b"\x1b[?1003h", false).unwrap();
    assert_eq!(view.input(mouse(K::Moved, M::NONE)), Some(b"\x1b[<35;10;5M".to_vec()));
    view.output(&mut out, b"\x1b[?1006l", false).unwrap();
    assert_eq!(view.input(mouse(K::ScrollDown, M::NONE)), Some(b"\x1b[Ma*%".to_vec()));
    assert_eq!(view.input(mouse(K::Up(B::Left), M::NONE)), Some(b"\x1b[M#*%".to_vec()));
    view.output(&mut out, b"\x1b[?1000;1002;1003l", false).unwrap();
    assert_eq!(view.input(mouse(K::ScrollDown, M::NONE)), Some(vec![]));
}

#[test]
fn native_boundary_leaves_aether_screen_without_clearing_main_and_restores_modes() {
    let mut view = NativeView::default();
    let mut out = Vec::new();
    view.begin(&mut out).unwrap();
    assert!(out.windows(8).any(|s| s == b"\x1b[?1049l"), "must leave Aether alternate buffer");
    for clear in [b"\x1b[2J".as_slice(), b"\x1b[3J"] { assert!(!out.windows(clear.len()).any(|s| s == clear)); }
    out.clear();
    view.output(&mut out, b"retained\r\n", true).unwrap();
    assert_eq!(out, b"retained\r\n", "snapshot must not wipe the user's native screen/history");
    view.output(&mut out, b"\x1b[?1049h\x1b[?1003;1006h", false).unwrap();
    out.clear();
    view.restore(&mut out).unwrap();
    let restored = String::from_utf8(out).unwrap();
    assert!(restored.starts_with("\x1b[?1049l"));
    assert!(restored.contains("\x1b[?1003l"));
    assert!(restored.contains("\x1b[?1006l"));
    assert!(restored.contains("\x1b[?1049h"));
    assert!(!restored.contains("\x1b[3J"));
}

#[test]
fn native_boundary_parser_is_bounded_ignores_control_strings_and_recovers() {
    use crossterm::event::{MouseEventKind as K, KeyModifiers as M, KeyEvent};
    let mut view = NativeView::default();
    let mut out = Vec::new();
    for bytes in [b"\x1b]title\x1b[?1000h\x07".as_slice(), b"\x1bP\x1b[?1003h\x1b\\"] {
        view.output(&mut out, bytes, false).unwrap();
        assert_eq!(view.input(mouse(K::ScrollUp, M::NONE)), Some(vec![]));
    }
    let oversized = [b"\x1b[?".as_slice(), &vec![b'0'; LIMIT], b"1000h"].concat();
    view.output(&mut out, &oversized, false).unwrap();
    assert!(view.csi.len() <= 64);
    assert_eq!(view.input(mouse(K::ScrollUp, M::NONE)), Some(vec![]));
    view.output(&mut out, b"\x1b[?1000h\x1b[?1h", false).unwrap();
    assert_eq!(view.input(mouse(K::ScrollUp, M::NONE)), Some(b"\x1b[M`*%".to_vec()));
    assert_eq!(view.input(Event::Key(KeyEvent::new(KeyCode::Up, M::NONE))), Some(b"\x1bOA".to_vec()));
    assert_eq!(view.input(Event::Key(KeyEvent::new(KeyCode::Up, M::SHIFT))), Some(b"\x1b[1;2A".to_vec()));
    let large = Event::Mouse(crossterm::event::MouseEvent { kind: K::ScrollUp, column: 300, row: 4, modifiers: M::NONE });
    assert_eq!(view.input(large.clone()), Some(vec![]), "legacy coordinates must not wrap");
    view.output(&mut out, b"\x1b[?1006h", false).unwrap();
    assert_eq!(view.input(large), Some(b"\x1b[<64;301;5M".to_vec()));
    view.output(&mut out, b"\x1bc", false).unwrap();
    assert_eq!(view.input(mouse(K::ScrollUp, M::NONE)), Some(vec![]));
    assert_eq!(view.input(Event::Key(KeyEvent::new(KeyCode::Up, M::NONE))), Some(b"\x1b[A".to_vec()));
}

#[test]
fn native_boundary_normal_screen_restore_and_output_chunk_limit() {
    #[derive(Default)]
    struct Bounded(Vec<u8>);
    impl Write for Bounded {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            assert!(bytes.len() <= LIMIT);
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> { Ok(()) }
    }
    let mut view = NativeView::default();
    let bytes = vec![b'x'; LIMIT * 2 + 1];
    let mut out = Bounded::default();
    view.output(&mut out, &bytes, true).unwrap();
    assert_eq!(out.0, bytes);
    out.0.clear();
    view.restore(&mut out).unwrap();
    assert!(out.0.starts_with(b"\x1b[?1049l"));
    assert!(out.0.windows(8).any(|s| s == b"\x1b[?1049h"));
    assert!(!out.0.windows(4).any(|s| s == b"\x1b[2J" || s == b"\x1b[3J"));
}

#[test]
fn the_raw_view_sends_a_paste_typed_as_keys_in_one_write_and_stops_at_what_cannot_join_it() {
    use crossterm::event::{KeyEvent, KeyModifiers as M};
    let press = |code| Event::Key(KeyEvent::new(code, M::NONE));
    let release = |code| Event::Key(KeyEvent::new_with_kind(code, M::NONE, KeyEventKind::Release));
    let view = NativeView::default();
    let step = |first: Event, rest: Vec<Event>| {
        let mut rest = std::collections::VecDeque::from(rest);
        let step = raw_step(&view, first, || Ok(rest.pop_front())).unwrap();
        (step, rest.len())
    };
    // One key at a time a paste overflowed the view's queue (8) and separated the terminal.
    let paste = vec![release(KeyCode::Char('a')), press(KeyCode::Char('b')), press(KeyCode::Enter), press(KeyCode::Char('c')), Event::Resize(80, 24), press(KeyCode::Char('d'))];
    assert_eq!(step(press(KeyCode::Char('a')), paste), (Raw::Send(Some(Command::Input(b"ab\rc".to_vec())), Some(Event::Resize(80, 24))), 1), "the resize waits its turn, the `d` is not read");
    assert_eq!(step(Event::Resize(80, 24), vec![press(KeyCode::Char('d'))]), (Raw::Send(Some(Command::Resize(80, 24)), None), 1));
    // Ctrl+] ends the batch: the keys before it are sent, then it separates the view.
    let detach = Event::Key(KeyEvent::new(KeyCode::Char(']'), M::CONTROL));
    assert_eq!(step(press(KeyCode::Char('x')), vec![detach.clone()]), (Raw::Send(Some(Command::Input(b"x".to_vec())), Some(detach.clone())), 0));
    assert_eq!(step(detach, vec![]), (Raw::End(DETACHED.into()), 0));
    // A release alone sends nothing; past `LIMIT` the batch stops and the rest goes next.
    assert_eq!(step(release(KeyCode::Char('a')), vec![]), (Raw::Send(None, None), 0));
    let big = Event::Paste("x".repeat(LIMIT));
    assert_eq!(step(press(KeyCode::Char('y')), vec![big.clone()]), (Raw::Send(Some(Command::Input(b"y".to_vec())), Some(big)), 0));
}

#[test]
fn attached_input_owns_ctrl_c_detach_and_normal_terminal_keys() {
    use crossterm::event::{KeyEvent, KeyModifiers as M};
    let key = |code, mods| Event::Key(KeyEvent::new(code, mods));
    assert_eq!(input(key(KeyCode::Char('c'), M::CONTROL)), Some(vec![3]));
    assert_eq!(input(key(KeyCode::Char(']'), M::CONTROL)), None);
    assert_eq!(input(key(KeyCode::Char('q'), M::NONE)), Some(b"q".to_vec()));
    assert_eq!(input(key(KeyCode::Up, M::NONE)), Some(b"\x1b[A".to_vec()));
    assert_eq!(input(Event::Paste("hello\nworld".into())), Some(b"hello\nworld".to_vec()));
    let mut state = super::super::keys::State::default();
    // Outside the attached view Ctrl+C keeps Aether's rule (S7): the first press arms the quit, the second quits.
    assert_eq!(state.handle(KeyEvent::new(KeyCode::Char('c'), M::CONTROL)), super::super::keys::Action::QuitArmed);
    assert_eq!(state.handle(KeyEvent::new(KeyCode::Char('c'), M::CONTROL)), super::super::keys::Action::Quit);
    state.handle(KeyEvent::new(KeyCode::Char('i'), M::NONE));
    state.paste("message after detach");
    assert_eq!(state.handle(KeyEvent::new(KeyCode::Enter, M::NONE)), super::super::keys::Action::Submit("message after detach".into()));
}

#[test]
fn existing_id_streams_input_detaches_reopens_snapshot_and_observes_exit_without_spawn_or_kill() {
    let dir = std::env::temp_dir().join(format!("aether-view-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&dir).unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    protocol::write_host_info(&crate::terminal::host_file(&dir), &HostInfo {
        pid: 42, port: listener.local_addr().unwrap().port(), token: "fixture".into(), version: PROTOCOL_VERSION,
    }).unwrap();
    let operations = Arc::new(Mutex::new(Vec::new()));
    let seen = operations.clone();
    const INITIAL: &[u8] = b"before-open\r\n\x1b[?1000;1006h";
    const FORWARDED: &[u8] = b"typed\r\x1b[<64;10;5M\x1b[6;5~\x03paste\n";
    let server = std::thread::spawn(move || {
        let mut history = INITIAL.to_vec();
        for round in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            let reader = BufReader::new(stream.try_clone().unwrap());
            for line in reader.lines() {
                let Ok(line) = line else { break };
                let request: Value = serde_json::from_str(&line).unwrap();
                let op = request["op"].as_str().unwrap();
                seen.lock().unwrap().push(op.to_string());
                if op != "hello" && op != "list" { assert_eq!(request["id"], "exact-host-id"); }
                let result = match op {
                    "hello" => json!({"pid":42, "version": PROTOCOL_VERSION}),
                    "list" => json!([{"id":"exact-host-id", "program":"test-shell", "title":"fixture", "cwd":"C:\\fixture", "linkedSessionId":null, "startedMs":1, "alive":true, "exitCode":null}]),
                    "attach" => {
                        writeln!(stream, "{}", json!({"ev":"snapshot", "id":"exact-host-id", "data":base64::encode(&history)})).unwrap();
                        Value::Null
                    }
                    "write" => {
                        let bytes = base64::decode(request["data"].as_str().unwrap()).unwrap();
                        assert_eq!(bytes, FORWARDED);
                        history.extend_from_slice(&bytes);
                        writeln!(stream, "{}", json!({"ev":"output", "id":"exact-host-id", "data":base64::encode(&bytes)})).unwrap();
                        Value::Null
                    }
                    "resize" | "detach" => Value::Null,
                    other => panic!("unexpected lifecycle operation {other}"),
                };
                if writeln!(stream, "{}", json!({"rid":request["rid"], "ok":true, "result":result})).is_err() { break; }
                if round == 1 && op == "attach" {
                    writeln!(stream, "{}", json!({"ev":"exit", "id":"exact-host-id", "code":7})).unwrap();
                }
            }
        }
    });
    for round in 0..2 {
        let (tx, rx) = mpsc::sync_channel(CAPACITY);
        let overflow = Arc::new(AtomicBool::new(false));
        let client = TerminalClient::existing(ClientConfig { exe: dir.join("not-an-executable"), base_dir: dir.clone(), host_env: vec![] }, view_events("exact-host-id".into(), tx.clone(), overflow.clone()));
        let (commands, command_rx) = mpsc::sync_channel(CAPACITY);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let handle = std::thread::spawn(move || worker(client, "exact-host-id".into(), (80,24), command_rx, tx, overflow, stopped));
        let mut view = NativeView::default();
        match rx.recv_timeout(ARRIVES).unwrap() {
            Update::Event(TermEvent::Output { data, snapshot: true, .. }) => {
                let bytes = base64::decode(&data).unwrap();
                assert_eq!(bytes, if round == 0 { INITIAL.to_vec() } else { [INITIAL, FORWARDED].concat() });
                let mut rendered = Vec::new();
                view.output(&mut rendered, &bytes, true).unwrap();
                assert_eq!(rendered, bytes);
            },
            Update::Status(why) => panic!("expected full snapshot, not: {why}"),
            _ => panic!("expected full snapshot"),
        }
        if round == 0 {
            use crossterm::event::{KeyEvent, MouseEventKind as K, KeyModifiers as M};
            let forwarded: Vec<u8> = [Event::Paste("typed\r".into()), mouse(K::ScrollUp, M::NONE),
                Event::Key(KeyEvent::new(KeyCode::PageDown, M::CONTROL)),
                Event::Key(KeyEvent::new(KeyCode::Char('c'), M::CONTROL)), Event::Paste("paste\n".into())]
                .into_iter().flat_map(|event| view.input(event).unwrap()).collect();
            assert_eq!(forwarded, FORWARDED);
            commands.send(Command::Input(forwarded)).unwrap();
            match rx.recv_timeout(ARRIVES).unwrap() {
                Update::Event(TermEvent::Output { data, snapshot: false, .. }) => assert_eq!(base64::decode(&data).unwrap(), FORWARDED),
                _ => panic!("expected live output"),
            }
        } else {
            assert!(matches!(rx.recv_timeout(ARRIVES).unwrap(), Update::Event(TermEvent::Exit { code: Some(7), .. })));
        }
        assert_eq!(view.input(Event::Key(crossterm::event::KeyEvent::new(KeyCode::Char(']'), KeyModifiers::CONTROL))), None);
        stop.store(true, Ordering::SeqCst);
        drop(commands);
        handle.join().unwrap();
    }
    server.join().unwrap();
    let operations = operations.lock().unwrap();
    assert_eq!(operations.iter().filter(|op| *op == "attach").count(), 2);
    assert_eq!(operations.iter().filter(|op| *op == "detach").count(), 2);
    assert_eq!(operations.iter().filter(|op| *op == "write").count(), 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn protocol_view_admission_ignores_foreign_output_and_exit_but_keeps_own_events_and_disconnect() {
    let dir = std::env::temp_dir().join(format!("aether-view-routing-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&dir).unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    protocol::write_host_info(&crate::terminal::host_file(&dir), &HostInfo {
        pid: 42, port: listener.local_addr().unwrap().port(), token: "fixture".into(), version: PROTOCOL_VERSION,
    }).unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let hello: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(hello["op"], "hello");
        writeln!(stream, "{}", json!({"rid":hello["rid"],"ok":true,"result":{"pid":42,"version":PROTOCOL_VERSION}})).unwrap();
        line.clear();
        reader.read_line(&mut line).unwrap();
        let request: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(request["op"], "attach");
        assert_eq!(request["id"], "selected");
        // Broadcast traffic from another hosted session must neither paint nor close this view.
        // A prefix collision also must not count as the exact selected ID.
        for id in ["selected-other", "selected"] {
            for ev in ["snapshot", "output"] {
                writeln!(stream, "{}", json!({"ev":ev,"id":id,"data":base64::encode(id.as_bytes())})).unwrap();
            }
            writeln!(stream, "{}", json!({"ev":"exit","id":id,"code":7})).unwrap();
        }
        writeln!(stream, "{}", json!({"ev":"sessions","sessions":[]})).unwrap();
        // Reply after all events: attach returning proves the production reader admitted them.
        writeln!(stream, "{}", json!({"rid":request["rid"],"ok":true,"result":null})).unwrap();
        line.clear();
        reader.read_line(&mut line).unwrap(); // wait for client.close(), preserving disconnect semantics
    });
    let (tx, rx) = mpsc::sync_channel(CAPACITY);
    let overflow = Arc::new(AtomicBool::new(false));
    let client = TerminalClient::existing(
        ClientConfig { exe: dir.join("not-an-executable"), base_dir: dir.clone(), host_env: vec![] },
        view_events("selected".into(), tx, overflow.clone()),
    );
    client.attach("selected").unwrap();
    client.close();
    drop(client);
    server.join().unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    let mut admitted = Vec::new();
    loop {
        match rx.recv_timeout(Duration::from_secs(3)) {
            Ok(Update::Event(event)) => admitted.push(event),
            Ok(Update::Status(_) | Update::Notice(_)) => panic!("unexpected worker status"),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => panic!("connection-level disconnect was lost"),
        }
    }
    assert!(!overflow.load(Ordering::SeqCst));
    assert_eq!(admitted, vec![
        TermEvent::Output { id: "selected".into(), data: base64::encode(b"selected"), snapshot: true },
        TermEvent::Output { id: "selected".into(), data: base64::encode(b"selected"), snapshot: false },
        TermEvent::Exit { id: "selected".into(), code: Some(7) },
        TermEvent::List(vec![]),
    ], "only selected-session output/exit may reach the painting/exit queue");
}

#[test]
fn foreign_session_flood_does_not_consume_the_bounded_view_queue() {
    let (tx, rx) = mpsc::sync_channel(1);
    let overflow = Arc::new(AtomicBool::new(false));
    let sink = view_events("selected".into(), tx, overflow.clone());
    for _ in 0..CAPACITY * 2 {
        sink(TermEvent::Output { id: "other".into(), data: base64::encode(b"foreign"), snapshot: false });
        sink(TermEvent::Exit { id: "other".into(), code: Some(9) });
    }
    let own = TermEvent::Exit { id: "selected".into(), code: Some(0) };
    sink(own.clone());
    assert!(!overflow.load(Ordering::SeqCst), "foreign traffic must be filtered before queue admission");
    assert!(matches!(rx.try_recv(), Ok(Update::Event(event)) if event == own));
    assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)));
}

#[test]
fn bounded_output_never_silently_discards_a_frame() {
    let (tx, _rx) = mpsc::sync_channel(1);
    let overflow = AtomicBool::new(false);
    send(&tx, Update::Status("one".into()), &overflow);
    assert!(!overflow.load(Ordering::SeqCst));
    send(&tx, Update::Status("two".into()), &overflow);
    assert!(overflow.load(Ordering::SeqCst));
}
