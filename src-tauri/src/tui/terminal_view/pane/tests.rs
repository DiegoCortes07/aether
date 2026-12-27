use super::*;
use crate::terminal::protocol::{self, HostInfo, PROTOCOL_VERSION};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;

/// A synthetic terminal host for the attached view's tests: it answers `hello`, `list`, `resize`, `attach` (with the
/// session's snapshot), `write` (echoing what was written, control bytes shown as `^X`, or refusing it while
/// `refuse_writes` is on) and `detach`, records every operation, and lets a test push events to every connection. Any
/// other operation (kill, forget, spawn...) is recorded too, so a test can prove the view never sends one.
pub(in crate::tui) struct FakeHost {
    dir: PathBuf,
    ops: Arc<Mutex<Vec<String>>>,
    writes: Arc<Mutex<Vec<Vec<u8>>>>,
    /// Writes are answered with the host's `io` error and not recorded.
    refuse: Arc<AtomicBool>,
    /// A live host can be unreachable for several consecutive list/attach attempts.
    interrupted: Arc<AtomicBool>,
    /// Writers of handshaken connections, behind one lock each: a pushed event never interleaves with a reply.
    streams: Arc<Mutex<Vec<Arc<Mutex<TcpStream>>>>>,
    stop: Arc<AtomicBool>,
    accept: Option<JoinHandle<()>>,
}

pub(in crate::tui) fn session(id: &str, program: &str, alive: bool) -> SessionInfo {
    SessionInfo {
        id: id.into(), program: program.into(), title: "fixture".into(), cwd: "C:\\fixture".into(), linked_session_id: None,
        started_ms: 1, alive, exit_code: (!alive).then_some(3), idle_ms: None, agents: vec![],
    }
}

fn visible(bytes: &[u8]) -> Vec<u8> {
    bytes.iter().flat_map(|&b| if b < 0x20 { vec![b'^', b + 64] } else { vec![b] }).collect()
}

impl FakeHost {
    /// A host listing `sessions`, each attach replaying `snapshots[id]` (nothing when absent).
    pub(in crate::tui) fn start(sessions: Vec<SessionInfo>, snapshots: &[(&str, &[u8])]) -> Self {
        let dir = std::env::temp_dir().join(format!("aether-pane-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        protocol::write_host_info(&crate::terminal::host_file(&dir), &HostInfo {
            pid: 42, port: listener.local_addr().unwrap().port(), token: "fixture".into(), version: PROTOCOL_VERSION,
        }).unwrap();
        listener.set_nonblocking(true).unwrap();
        let snapshots: HashMap<String, Vec<u8>> = snapshots.iter().map(|(id, bytes)| (id.to_string(), bytes.to_vec())).collect();
        let ops: Arc<Mutex<Vec<String>>> = Arc::default();
        let writes: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
        let streams: Arc<Mutex<Vec<Arc<Mutex<TcpStream>>>>> = Arc::default();
        let refuse = Arc::new(AtomicBool::new(false));
        let interrupted = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let accept = {
            let interrupted = interrupted.clone();
            let (ops, writes, streams, refuse, stop) = (Arc::clone(&ops), Arc::clone(&writes), Arc::clone(&streams), refuse.clone(), stop.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    let Ok((stream, _)) = listener.accept() else {
                        std::thread::sleep(Duration::from_millis(5));
                        continue;
                    };
                    stream.set_nonblocking(false).unwrap();
                    // As the real host does: with Nagle's delay a reply and the event behind it wait for the client's delayed ACK (40 ms on Linux).
                    let _ = stream.set_nodelay(true);
                    let (ops, writes, streams, refuse, sessions, snapshots) = (Arc::clone(&ops), Arc::clone(&writes), Arc::clone(&streams), refuse.clone(), sessions.clone(), snapshots.clone());
                    let interrupted = interrupted.clone();
                    std::thread::spawn(move || serve(stream, &streams, &sessions, &snapshots, &ops, &writes, &refuse, &interrupted));
                }
            })
        };
        Self { dir, ops, writes, refuse, interrupted, streams, stop, accept: Some(accept) }
    }

    /// From now on every write is refused (`true`), as a host that cannot write to the child does, or accepted again.
    pub(in crate::tui) fn refuse_writes(&self, refuse: bool) {
        self.refuse.store(refuse, Ordering::SeqCst);
    }

    pub(in crate::tui::terminal_view) fn interrupt_observation(&self, interrupted: bool) {
        self.interrupted.store(interrupted, Ordering::SeqCst);
    }

    pub(in crate::tui) fn config(&self) -> ClientConfig {
        ClientConfig { exe: self.dir.join("not-an-executable"), base_dir: self.dir.clone(), host_env: vec![] }
    }

    /// Sends `event` to every handshaken connection, as the real host broadcasts.
    pub(in crate::tui) fn push(&self, event: Value) {
        for stream in self.streams.lock().unwrap().iter() {
            let _ = writeln!(stream.lock().unwrap(), "{event}");
        }
    }

    pub(in crate::tui) fn output(&self, id: &str, bytes: &[u8]) {
        self.push(json!({"ev":"output", "id":id, "data":base64::encode(bytes)}));
    }

    pub(in crate::tui) fn ops(&self) -> Vec<String> {
        self.ops.lock().unwrap().clone()
    }

    pub(in crate::tui) fn count(&self, op: &str) -> usize {
        self.ops().iter().filter(|o| o.as_str() == op).count()
    }

    pub(in crate::tui) fn writes(&self) -> Vec<Vec<u8>> {
        self.writes.lock().unwrap().clone()
    }

    /// Waits up to fifteen seconds for `done` to hold: it returns as soon as it holds, and the whole suite on a loaded machine can take seconds.
    pub(in crate::tui) fn wait(&self, mut done: impl FnMut(&Self) -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            if done(self) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        done(self)
    }

    /// Every operation was a view's: nothing that starts, stops or removes a terminal.
    pub(in crate::tui) fn only_views(&self) -> bool {
        self.ops().iter().all(|op| matches!(op.as_str(), "hello" | "list" | "resize" | "attach" | "write" | "detach"))
    }
}

impl Drop for FakeHost {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(accept) = self.accept.take() {
            let _ = accept.join();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn serve(stream: TcpStream, streams: &Mutex<Vec<Arc<Mutex<TcpStream>>>>, sessions: &[SessionInfo], snapshots: &HashMap<String, Vec<u8>>, ops: &Mutex<Vec<String>>, writes: &Mutex<Vec<Vec<u8>>>, refuse: &AtomicBool, interrupted: &AtomicBool) {
    let out = Arc::new(Mutex::new(stream.try_clone().unwrap()));
    let reader = BufReader::new(stream);
    let send = |line: Value| writeln!(out.lock().unwrap(), "{line}").is_ok();
    let mut registered = false;
    for line in reader.lines() {
        let Ok(line) = line else { break };
        let request: Value = serde_json::from_str(&line).unwrap();
        let op = request["op"].as_str().unwrap_or_default().to_owned();
        ops.lock().unwrap().push(op.clone());
        if matches!(op.as_str(), "list" | "attach") && interrupted.load(Ordering::SeqCst) {
            if !send(json!({"rid":request["rid"], "ok":false, "error":TermError::timeout()})) { break; }
            continue;
        }
        if op == "write" && refuse.load(Ordering::SeqCst) {
            let error = json!({"code":"io", "message":"La terminal no aceptó la solicitud"});
            if !send(json!({"rid":request["rid"], "ok":false, "error":error})) {
                break;
            }
            continue;
        }
        let id = request["id"].as_str().unwrap_or_default().to_owned();
        let result = match op.as_str() {
            "hello" => json!({"pid":42, "version": PROTOCOL_VERSION}),
            "list" => serde_json::to_value(sessions).unwrap(),
            "attach" => {
                let snapshot = snapshots.get(&id).cloned().unwrap_or_default();
                send(json!({"ev":"snapshot", "id":id, "data":base64::encode(&snapshot)}));
                Value::Null
            }
            "screen" => {
                let mut mirror = crate::terminal::mirror::Mirror::new(120, 30, 16_384);
                if let Some(snapshot) = snapshots.get(&id) {
                    mirror.feed(snapshot);
                }
                json!({"lines": mirror.rows()})
            }
            "write" => {
                let bytes = base64::decode(request["data"].as_str().unwrap()).unwrap();
                writes.lock().unwrap().push(bytes.clone());
                send(json!({"ev":"output", "id":id, "data":base64::encode(&visible(&bytes))}));
                Value::Null
            }
            _ => Value::Null,
        };
        let reply = json!({"rid":request["rid"], "ok":true, "result":result});
        if op == "hello" && !registered {
            // Match push's lock order and keep broadcasts out until both the reply and registration complete.
            let mut streams = streams.lock().unwrap();
            if !send(reply) {
                break;
            }
            streams.push(Arc::clone(&out));
            registered = true;
        } else if !send(reply) {
            break;
        }
    }
}

#[test]
fn fake_host_broadcasts_only_after_hello_and_registers_each_connection_once() {
    let host = FakeHost::start(vec![session("one", "test-shell", true)], &[]);
    let info = protocol::read_host_info(&crate::terminal::host_file(&host.dir)).unwrap();
    let mut client = TcpStream::connect(("127.0.0.1", info.port)).unwrap();
    client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut reader = BufReader::new(client.try_clone().unwrap());
    let mut receive = || -> Value {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    };
    let listed = json!([session("one", "test-shell", true)]);
    let hello = json!({"pid":42, "version":PROTOCOL_VERSION});

    // A list reply proves accept and serve ran, but the fixture has not received hello yet.
    writeln!(client, "{}", json!({"rid":1, "op":"list"})).unwrap();
    assert_eq!(receive(), json!({"rid":1, "ok":true, "result":listed}));
    host.output("one", b"before hello");
    writeln!(client, "{}", json!({"rid":2, "op":"hello", "token":info.token})).unwrap();
    assert_eq!(receive(), json!({"rid":2, "ok":true, "result":hello}));
    host.output("one", b"after hello");
    assert_eq!(receive(), json!({"ev":"output", "id":"one", "data":base64::encode(b"after hello")}));

    writeln!(client, "{}", json!({"rid":3, "op":"hello", "token":info.token})).unwrap();
    assert_eq!(receive(), json!({"rid":3, "ok":true, "result":hello}));
    host.output("one", b"after repeated hello");
    writeln!(client, "{}", json!({"rid":4, "op":"list"})).unwrap();
    assert_eq!(receive(), json!({"ev":"output", "id":"one", "data":base64::encode(b"after repeated hello")}));
    assert_eq!(receive(), json!({"rid":4, "ok":true, "result":listed}));
}

fn buffer(width: u16, height: u16) -> Buffer {
    Buffer::empty(Rect::new(0, 0, width, height))
}

fn row(buf: &Buffer, y: u16) -> String {
    (buf.area.left()..buf.area.right()).map(|x| buf[(x, y)].symbol()).collect()
}

#[test]
fn paint_draws_the_cells_their_colours_and_attributes_and_the_cursor_inside_the_area() {
    let mut term = Term::new(8, 2);
    term.feed(b"\x1b[1;31mA\x1b[0m\x1b[7mB\x1b[0m\x1b[3;4mC\x1b[2mE\x1b[0m\r\n\x1b[38;2;1;2;3m\x1b[48;5;17mD", false);
    let mut buf = buffer(12, 4);
    let (shown, cursor) = paint(&mut term, 0, &mut buf, Rect::new(2, 1, 8, 2));
    assert_eq!(shown, 0);
    assert_eq!(row(&buf, 1), "  ABCE      ");
    assert_eq!(row(&buf, 2), "  D         ");
    let a = &buf[(2, 1)];
    assert_eq!((a.fg, a.bg), (Color::Indexed(1), crate::tui::theme::CANVAS));
    assert!(a.modifier.contains(Modifier::BOLD));
    assert!(buf[(3, 1)].modifier.contains(Modifier::REVERSED));
    assert!(buf[(4, 1)].modifier.contains(Modifier::ITALIC | Modifier::UNDERLINED));
    assert!(buf[(5, 1)].modifier.contains(Modifier::DIM));
    assert_eq!((buf[(2, 2)].fg, buf[(2, 2)].bg), (Color::Rgb(1, 2, 3), Color::Indexed(17)));
    assert_eq!((buf[(6, 1)].fg, buf[(6, 1)].bg), (crate::tui::theme::TEXT, crate::tui::theme::CANVAS), "the default colours are the app's");
    assert_eq!(buf[(0, 1)].symbol(), " ", "nothing is painted outside the area");
    assert_eq!(cursor, Some((3, 2)), "the cursor follows D, in screen cells");
    term.feed(b"\x1b[?25l", false);
    assert_eq!(paint(&mut term, 0, &mut buf, Rect::new(2, 1, 8, 2)).1, None, "a hidden cursor is not shown");
}

#[test]
fn clipped_paint_replaces_stale_symbols_and_styles_including_coloured_blanks() {
    let mut term = Term::new(8, 3);
    term.feed(b"skip\r\n12\x1b[44m\x1b[K\x1b[1;4mA\x1b[0mB\r\n34cd", false);
    let mut buf = Buffer::empty(Rect::new(4, 3, 5, 2));
    for cell in &mut buf.content {
        cell.set_symbol("X").set_style(ratatui::style::Style::new().add_modifier(Modifier::ITALIC));
    }
    paint(&mut term, 0, &mut buf, Rect::new(2, 2, 6, 3));
    assert_eq!(row(&buf, 3), "AB  X");
    assert_eq!(row(&buf, 4), "cd  X");
    assert_eq!(buf[(4, 3)].modifier, Modifier::BOLD | Modifier::UNDERLINED);
    assert_eq!(buf[(6, 3)].bg, Color::Indexed(4));
    assert_eq!(buf[(6, 3)].modifier, Modifier::empty());
    assert_eq!(buf[(8, 3)].modifier, Modifier::ITALIC);
}

#[test]
fn a_wide_character_takes_two_cells_and_the_second_draws_nothing() {
    let mut term = Term::new(6, 1);
    term.feed("日x".as_bytes(), false);
    let mut buf = buffer(6, 1);
    paint(&mut term, 0, &mut buf, Rect::new(0, 0, 6, 1));
    assert_eq!((buf[(0, 0)].symbol(), buf[(1, 0)].symbol(), buf[(2, 0)].symbol()), ("日", " ", "x"));
}

#[test]
fn a_snapshot_replays_into_a_fresh_screen_and_resets_the_child_modes() {
    let mut term = Term::new(10, 2);
    term.feed(b"old\x1b[?1000;1006h\x1b[?1h\x1b[?2004h\x1b]2;title\x07", false);
    let modes = term.modes();
    assert_eq!((modes.mouse, modes.sgr, modes.application_cursor), (1000, true, true));
    assert_eq!(term.paste("x"), b"\x1b[200~x\x1b[201~");
    assert_eq!(term.parser.callbacks().title.as_deref(), Some("title"));
    term.feed(b"new", true);
    assert_eq!(term.parser.screen().contents(), "new");
    let modes = term.modes();
    assert_eq!((modes.mouse, modes.sgr, modes.application_cursor), (0, false, false));
    assert_eq!(term.paste("x"), b"x");
    // Its line breaks are the Enter a terminal sends for them, whatever the clipboard had.
    assert_eq!(term.paste("a\r\nb\nc\r"), b"a\rb\rc\r");
    assert_eq!(term.parser.callbacks().title, None);
    assert_eq!(term.parser.screen().size(), (NonZeroU16::new(2).unwrap(), NonZeroU16::new(10).unwrap()), "the size is kept");
}

#[test]
fn the_history_is_painted_rows_back_and_clamped_to_what_it_holds() {
    let mut term = Term::new(4, 2);
    for line in 0..10 {
        term.feed(format!("l{line}\r\n").as_bytes(), false);
    }
    let mut buf = buffer(4, 2);
    let area = Rect::new(0, 0, 4, 2);
    // The live screen: the last line and the empty row the final newline opened.
    let (shown, cursor) = paint(&mut term, 0, &mut buf, area);
    assert_eq!((shown, row(&buf, 0).trim_end(), row(&buf, 1).trim_end()), (0, "l9", ""));
    assert!(cursor.is_some());
    let (shown, cursor) = paint(&mut term, 3, &mut buf, area);
    assert_eq!((shown, row(&buf, 0).trim_end(), row(&buf, 1).trim_end()), (3, "l6", "l7"));
    assert_eq!(cursor, None, "no cursor while the history is shown");
    let (shown, _) = paint(&mut term, usize::MAX, &mut buf, area);
    assert_eq!((shown, row(&buf, 0).trim_end()), (9, "l0"), "clamped to the oldest row");
    assert_eq!(term.parser.screen().scrollback(), 0, "the parser stays on the live screen between frames");
}

#[test]
fn the_text_of_the_view_is_its_rows_rows_back_without_blank_ends_and_leaves_the_live_screen() {
    // terminal-manager S5, `Ctrl+B y`.
    let mut term = Term::new(6, 3);
    term.feed(b"\r\n ab  \r\ncd", false);
    assert_eq!(term.text(0), " ab\ncd", "the blank row above and the blank ends go; the indent stays");
    for line in 0..10 {
        term.feed(format!("\r\nl{line}").as_bytes(), false);
    }
    assert_eq!(term.text(0), "l7\nl8\nl9");
    assert_eq!(term.text(4), "l3\nl4\nl5", "four rows back, as `paint` shows them");
    assert_eq!(term.text(usize::MAX).lines().next(), Some(" ab"), "clamped to the oldest row (the blank one above it dropped)");
    assert_eq!(term.parser.screen().scrollback(), 0, "the parser stays on the live screen");
    assert_eq!(Term::new(4, 2).text(0), "", "a blank screen has no text");
}

#[test]
fn the_cursor_position_the_child_asks_for_is_answered_from_its_screen() {
    let mut term = Term::new(10, 3);
    term.feed(b"\r\nab\x1b[6n", false);
    assert_eq!(term.answers(), b"\x1b[2;3R");
    assert!(term.answers().is_empty(), "each answer is taken once");
}

#[test]
fn every_output_frame_reaches_the_screen_and_input_goes_through_the_worker_without_kill_or_spawn() {
    let host = FakeHost::start(vec![session("exact-host-id", "test-shell", true), session("exact-host-id-other", "other", true)], &[("exact-host-id", b"snap ")]);
    let mut pane = Pane::open(&session("exact-host-id", "test-shell", true), (600, 3), host.config());
    assert!(host.wait(|h| h.count("attach") == 1), "{:?}", host.ops());
    assert!(host.wait(|_| pane.term().parser.screen().contents().starts_with("snap")), "the snapshot is replayed");
    // Far more frames than any queue the passthrough had (8): none is dropped, each one is on screen. A foreign
    // session's output and exit, prefix collision included, never reach this pane.
    for _ in 0..300 {
        host.output("exact-host-id", b"x");
        host.output("exact-host-id-other", b"FOREIGN");
    }
    host.push(json!({"ev":"exit", "id":"exact-host-id-other", "code":9}));
    let xs = |pane: &Pane| pane.term().parser.screen().contents().matches('x').count();
    assert!(host.wait(|_| xs(&pane) == 300), "{} frames reached the screen", xs(&pane));
    let screen = pane.term().parser.screen().contents();
    assert!(!screen.contains("FOREIGN"), "{screen}");
    assert_eq!(pane.term().exit, None, "a foreign exit is not this terminal's");
    assert!(pane.take_dirty() && !pane.take_dirty(), "new output asks for one frame");
    // Ctrl+C is a byte for the child, sent by the worker.
    pane.send(vec![3]).unwrap();
    assert!(host.wait(|h| h.writes() == vec![vec![3]]), "{:?}", host.writes());
    assert!(host.wait(|_| pane.term().parser.screen().contents().contains("^C")), "the echo is drawn");
    assert_eq!(pane.send(vec![b'x'; LIMIT + 1]), Err(TOO_BIG), "too much input is refused, and said");
    pane.fit(80, 2);
    assert!(host.wait(|h| h.count("resize") == 2), "a new size reaches the host: {:?}", host.ops());
    pane.fit(80, 2);
    host.push(json!({"ev":"exit", "id":"exact-host-id", "code":7}));
    assert!(host.wait(|_| pane.term().exit == Some(Some(7))));
    pane.detach().unwrap().join().unwrap();
    assert_eq!((host.count("attach"), host.count("detach"), host.count("resize")), (1, 1, 2), "{:?}", host.ops());
    assert!(host.only_views(), "{:?}", host.ops());
}

#[test]
fn a_socket_loss_and_repeated_attach_timeouts_do_not_end_the_pane_or_replay_input() {
    let live = session("same", "codex", true);
    let host = FakeHost::start(vec![live.clone()], &[("same", b"snapshot")]);
    let mut pane = Pane::open(&live, (80, 4), host.config());
    assert!(host.wait(|_| pane.term().parser.screen().contents().contains("snapshot")));
    pane.send(b"once".to_vec()).unwrap();
    assert!(host.wait(|_| pane.term().parser.screen().contents().contains("once")));
    host.interrupt_observation(true);
    for stream in host.streams.lock().unwrap().iter() {
        let _ = stream.lock().unwrap().shutdown(std::net::Shutdown::Both);
    }
    assert!(host.wait(|h| h.count("attach") >= 3 && pane.term().notice.is_some()), "{:?}", host.ops());
    assert!(pane.term().exit.is_none());
    assert!(pane.term().problem.is_none());
    host.interrupt_observation(false);
    assert!(host.wait(|_| pane.term().parser.screen().contents() == "snapshot"), "the next snapshot replaces the stale view");
    host.output("same", b" back");
    assert!(host.wait(|_| pane.term().parser.screen().contents().contains("snapshot back")));
    pane.detach().unwrap().join().unwrap();
    assert_eq!(host.writes(), [b"once".to_vec()]);
    assert!(host.only_views(), "{:?}", host.ops());
}

#[test]
fn an_ended_terminal_attaches_for_its_snapshot_without_resizing_and_a_gone_one_says_so() {
    let host = FakeHost::start(vec![session("done", "test-shell", false)], &[("done", b"last words")]);
    let pane = Pane::open(&session("done", "test-shell", false), (20, 3), host.config());
    assert!(host.wait(|_| pane.term().parser.screen().contents().contains("last words")));
    assert_eq!(pane.term().exit, Some(Some(3)));
    assert_eq!(host.count("resize"), 0, "an ended terminal is not resized");
    let missing = Pane::open(&session("missing", "test-shell", true), (20, 3), host.config());
    assert!(host.wait(|_| missing.term().problem.is_some()));
    assert!(missing.term().problem.as_deref().unwrap().starts_with("Terminal: "), "{:?}", missing.term().problem);
    assert!(host.wait(|_| missing.send(vec![b'x']) == Err(GONE)), "input after the worker ended is refused, and said");
    let mut missing = missing;
    missing.fit(30, 5);
    assert_eq!(missing.size, (30, 5), "a resize that cannot be queued keeps the screen's size, never a 2×2 one");
    drop((pane, missing));
    assert!(host.wait(|h| h.count("detach") == 2), "a dropped pane still detaches: {:?}", host.ops());
    assert!(host.only_views(), "{:?}", host.ops());
}
