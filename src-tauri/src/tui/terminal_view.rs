//! Hosted terminals inside the TUI (terminal-manager S9), with no process lifecycle ownership: a view attaches and
//! detaches, it never kills, forgets or spawns.
//!
//! `o` attaches the selected terminal into a pane of the normal screen (`attached`, `pane`): its output goes through a
//! `vt100` screen model, so the chat, the HUD and the radar keep running while it is open. `O` keeps the exclusive
//! native passthrough below (`run_raw`): ratatui is suspended and the child's bytes go straight to the terminal.
use crate::terminal::{base64, client::{ClientConfig, TermEvent, TerminalClient}};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEvent, MouseEventKind, MouseButton};
use std::{io::{self, Write}, sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc::{self, Receiver, SyncSender}}, time::{Duration, Instant}};

mod attached;
mod pane;
pub(super) use attached::{is_prefix, Attached, Focus, Outcome, Pointer, ECHO_TICK, TOO_SMALL};
#[cfg(test)]
pub(super) use pane::tests::{session as test_session, FakeHost};
#[cfg(test)]
pub(super) use pane::{paint, Term};

#[cfg(test)]
mod tests;

const CAPACITY: usize = 8;
const LIMIT: usize = 64 * 1024;
/// What the chat says when a view detaches: the terminal goes on.
pub(super) const DETACHED: &str = "Terminal separada; sigue alojada en el host.";
#[derive(Debug, PartialEq, Eq)]
enum Command { Input(Vec<u8>), Resize(u16, u16) }
enum Update { Event(TermEvent), Status(String), Notice(&'static str) }

const RECONNECTING: &str = "Reconectando con la terminal… La entrada no se reenviará.";
const RECONNECTED: &str = "Terminal reconectada. Revisa la última entrada.";

/// A live listing can prove a session is gone. Failure to reach the host cannot.
fn watched_session(client: &TerminalClient, id: &str) -> Result<Option<crate::terminal::protocol::SessionInfo>, crate::terminal::protocol::TermError> {
    match client.list() {
        Ok(list) => list.into_iter().find(|s| s.id == id).map(Some).ok_or_else(crate::terminal::protocol::TermError::not_found),
        Err(e) if e.link_interrupted() => Ok(None),
        Err(e) => Err(e),
    }
}

/// Ctrl+], the views' way out, as a letter key or as the control character itself (never a release). No typing uses
/// it, so it detaches from AETHER's input too while a terminal is attached.
pub(super) fn is_detach(key: KeyEvent) -> bool {
    key.kind != KeyEventKind::Release && key.modifiers.contains(KeyModifiers::CONTROL) && matches!(key.code, KeyCode::Char(']' | '\u{1d}'))
}

/// None means detach. Normal Ctrl+C is a byte for the child, never Aether's Quit.
fn input(event: Event) -> Option<Vec<u8>> {
    let key = match event {
        Event::Paste(text) => return Some(text.into_bytes()),
        Event::Key(key) if key.kind != KeyEventKind::Release => key,
        _ => return Some(Vec::new()),
    };
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    if is_detach(key) { return None; }
    let modifier = 1 + u8::from(key.modifiers.contains(KeyModifiers::SHIFT))
        + 2 * u8::from(key.modifiers.contains(KeyModifiers::ALT)) + 4 * u8::from(ctrl);
    let navigation = match key.code {
        KeyCode::Up => Some((1, 'A')), KeyCode::Down => Some((1, 'B')),
        KeyCode::Right => Some((1, 'C')), KeyCode::Left => Some((1, 'D')),
        KeyCode::Home => Some((1, 'H')), KeyCode::End => Some((1, 'F')),
        KeyCode::Insert => Some((2, '~')), KeyCode::Delete => Some((3, '~')),
        KeyCode::PageUp => Some((5, '~')), KeyCode::PageDown => Some((6, '~')),
        _ => None,
    };
    if let Some((number, suffix)) = navigation {
        return Some(if modifier != 1 { format!("\x1b[{number};{modifier}{suffix}").into_bytes() }
            else if suffix == '~' { format!("\x1b[{number}~").into_bytes() }
            else { format!("\x1b[{suffix}").into_bytes() });
    }
    let mut bytes = match key.code {
        KeyCode::Char(c) if ctrl && !key.modifiers.contains(KeyModifiers::ALT) => match c {
            'a'..='z' => vec![c as u8 - b'a' + 1],
            'A'..='Z' => vec![c as u8 - b'A' + 1],
            ' ' | '@' => vec![0], '[' => vec![27], '\\' => vec![28], '^' => vec![30], '_' => vec![31],
            _ => Vec::new(),
        },
        KeyCode::Char(c) => c.to_string().into_bytes(),
        KeyCode::Enter => vec![b'\r'], KeyCode::Backspace => vec![127],
        KeyCode::Tab => vec![b'\t'], KeyCode::Esc => vec![27],
        KeyCode::BackTab => b"\x1b[Z".to_vec(),
        _ => Vec::new(),
    };
    if key.modifiers.contains(KeyModifiers::ALT) && !ctrl { bytes.insert(0, 27); }
    Some(bytes)
}

// All stdout and input encoding cross this boundary; tests use an in-memory writer.
#[derive(Default)]
struct NativeView {
    mouse: u16,
    sgr: bool,
    application_cursor: bool,
    parser: u8, // ground, escape, CSI, control string, string escape, oversized CSI
    csi: Vec<u8>, // at most 64 bytes, including across output frames
}
impl NativeView {
    fn begin(&mut self, out: &mut impl Write) -> io::Result<()> {
        // Leave Aether's alternate buffer, but never clear the user's main screen/scrollback.
        out.write_all(b"\x1b[?1049l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?1l\x1b[0m\x1b[?25h")
    }
    fn output(&mut self, out: &mut impl Write, bytes: &[u8], _snapshot: bool) -> io::Result<()> {
        // Snapshot is retained raw output, not a screen model. Replaying must not add a clear.
        for chunk in bytes.chunks(LIMIT) {
            for &byte in chunk { self.observe(byte); }
            out.write_all(chunk)?;
        }
        Ok(())
    }
    fn observe(&mut self, byte: u8) {
        match self.parser {
            0 if byte == 27 => self.parser = 1,
            1 => match byte {
                b'[' => { self.csi.clear(); self.parser = 2; },
                b']' | b'P' | b'X' | b'^' | b'_' => self.parser = 3,
                b'c' => { self.mouse = 0; self.sgr = false; self.application_cursor = false; self.parser = 0; },
                27 => {},
                _ => self.parser = 0,
            },
            2 => {
                if (0x40..=0x7e).contains(&byte) {
                    if matches!(byte, b'h' | b'l') && self.csi.first() == Some(&b'?') {
                        let enabled = byte == b'h';
                        for part in self.csi[1..].split(|b| *b == b';') {
                            let mode = std::str::from_utf8(part).ok().and_then(|s| s.parse::<u16>().ok());
                            match mode {
                                Some(mode @ (1000 | 1002 | 1003)) => {
                                    if enabled { self.mouse = mode; } else if self.mouse == mode { self.mouse = 0; }
                                },
                                Some(1006) => self.sgr = enabled,
                                Some(1) => self.application_cursor = enabled,
                                _ => {},
                            }
                        }
                    }
                    self.csi.clear(); self.parser = 0;
                } else if byte == 27 { self.csi.clear(); self.parser = 1; }
                else if self.csi.len() < 64 { self.csi.push(byte); }
                else { self.csi.clear(); self.parser = 5; }
            },
            3 => { if byte == 7 { self.parser = 0; } else if byte == 27 { self.parser = 4; } },
            4 => self.parser = if byte == b'\\' || byte == 7 { 0 } else if byte == 27 { 4 } else { 3 },
            5 => { if byte == 27 { self.parser = 1; } else if (0x40..=0x7e).contains(&byte) { self.parser = 0; } },
            _ => {},
        }
    }
    fn input(&self, event: Event) -> Option<Vec<u8>> {
        if let Event::Mouse(event) = event { return Some(self.mouse_input(event)); }
        if self.application_cursor {
            if let Event::Key(key) = &event {
                if key.kind != KeyEventKind::Release && key.modifiers.is_empty() {
                    let suffix = match key.code {
                        KeyCode::Up => Some('A'), KeyCode::Down => Some('B'), KeyCode::Right => Some('C'),
                        KeyCode::Left => Some('D'), KeyCode::Home => Some('H'), KeyCode::End => Some('F'), _ => None,
                    };
                    if let Some(suffix) = suffix { return Some(format!("\x1bO{suffix}").into_bytes()); }
                }
            }
        }
        input(event)
    }
    fn mouse_input(&self, event: MouseEvent) -> Vec<u8> {
        if self.mouse == 0 { return vec![]; }
        let button = |b| match b { MouseButton::Left => 0, MouseButton::Middle => 1, MouseButton::Right => 2 };
        let (mut code, release) = match event.kind {
            MouseEventKind::Down(b) => (button(b), false),
            MouseEventKind::Up(b) => (if self.sgr { button(b) } else { 3 }, true),
            MouseEventKind::Drag(b) if self.mouse >= 1002 => (32 + button(b), false),
            MouseEventKind::Moved if self.mouse == 1003 => (35, false),
            MouseEventKind::ScrollUp => (64, false), MouseEventKind::ScrollDown => (65, false),
            MouseEventKind::ScrollLeft => (66, false), MouseEventKind::ScrollRight => (67, false),
            _ => return vec![],
        };
        code += 4 * u8::from(event.modifiers.contains(KeyModifiers::SHIFT))
            + 8 * u8::from(event.modifiers.contains(KeyModifiers::ALT))
            + 16 * u8::from(event.modifiers.contains(KeyModifiers::CONTROL));
        let x = u32::from(event.column) + 1;
        let y = u32::from(event.row) + 1;
        if self.sgr { format!("\x1b[<{code};{x};{y}{}", if release { 'm' } else { 'M' }).into_bytes() }
        else if x <= 223 && y <= 223 { vec![27, b'[', b'M', code + 32, x as u8 + 32, y as u8 + 32] }
        else { vec![] } // Legacy X10 coordinates cannot represent larger cells without wrapping.
    }
    fn restore(&self, out: &mut impl Write) -> io::Result<()> {
        out.write_all(b"\x1b[?1049l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?1l\x1b[?2004l\x1b[0m")?;
        out.write_all(b"\x1b[?1049h\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h\x1b[?25l")
    }
}

fn send(tx: &SyncSender<Update>, update: Update, overflow: &AtomicBool) {
    if tx.try_send(update).is_err() { overflow.store(true, Ordering::SeqCst); }
}

/// Whether a view of terminal `id` takes `event`. Exit is broadcast by the host, not restricted to attached sessions, and
/// output of another session must never paint here: both are refused by exact id (a prefix collision is another id).
/// Shared by the raw passthrough (`view_events`) and the attached panes (`pane`).
fn admits(id: &str, event: &TermEvent) -> bool {
    !matches!(event, TermEvent::Output { id: target, .. } | TermEvent::Exit { id: target, .. } if target != id)
}

/// The production protocol-to-view admission boundary, shared with synthetic host tests.
fn view_events(id: String, events: SyncSender<Update>, failed: Arc<AtomicBool>) -> crate::terminal::client::EventSink {
    Arc::new(move |event| {
        // Filter before queuing so foreign output cannot paint or exhaust this view either.
        if admits(&id, &event) { send(&events, Update::Event(event), &failed); }
    })
}

fn worker(client: TerminalClient, id: String, size: (u16, u16), commands: Receiver<Command>, updates: SyncSender<Update>, overflow: Arc<AtomicBool>, stop: Arc<AtomicBool>) {
    let result = (|| {
        let session = client.list()?.into_iter().find(|s| s.id == id)
            .ok_or_else(crate::terminal::protocol::TermError::not_found)?;
        client.resize(&id, size.0, size.1)?;
        client.attach(&id)?;
        let mut check = Instant::now();
        let mut reconnecting = false;
        let mut latest = size;
        while !stop.load(Ordering::SeqCst) && !overflow.load(Ordering::SeqCst) {
            let sent = match commands.recv_timeout(Duration::from_millis(50)) {
                Ok(Command::Input(bytes)) if session.alive && !reconnecting => client.write_bytes(&id, &bytes),
                Ok(Command::Input(_)) => Ok(()),
                Ok(Command::Resize(cols, rows)) => {
                    latest = (cols, rows);
                    if reconnecting { Ok(()) } else { client.resize(&id, cols, rows) }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => Ok(()),
            };
            if let Err(error) = sent {
                if !error.link_interrupted() { return Err(error); }
                send(&updates, Update::Notice(RECONNECTING), &overflow);
                reconnecting = true;
            }
            if check.elapsed() >= Duration::from_secs(1) {
                let Some(current) = watched_session(&client, &id)? else {
                    if !reconnecting { send(&updates, Update::Notice(RECONNECTING), &overflow); }
                    reconnecting = true;
                    check = Instant::now();
                    continue;
                };
                if !current.alive {
                    send(&updates, Update::Status(format!("Terminal finalizada ({:?}).", current.exit_code)), &overflow);
                    break;
                }
                if reconnecting {
                    if let Err(error) = client.resize(&id, latest.0, latest.1) {
                        if !error.link_interrupted() { return Err(error); }
                        check = Instant::now();
                        continue;
                    }
                    send(&updates, Update::Notice(RECONNECTED), &overflow);
                    reconnecting = false;
                }
                check = Instant::now();
            }
        }
        Ok::<_, crate::terminal::protocol::TermError>(())
    })();
    // Detach/close only: never kill, forget, shutdown, spawn, or chat's guarded message path.
    let _ = client.detach(&id);
    client.close();
    if let Err(error) = result { send(&updates, Update::Status(format!("Terminal: {}", error.message)), &overflow); }
}

/// The raw fallback (`O`): the exclusive native passthrough. Runs on the input thread while ratatui is suspended; the
/// worker alone performs host I/O.
/// What the raw view does with an event it read (`raw_step`).
#[derive(Debug, PartialEq, Eq)]
enum Raw {
    /// The command for the host, when there are bytes or a size, and the event read behind it that did not join it.
    Send(Option<Command>, Option<Event>),
    /// The view ends with this note (Ctrl+], an input too large).
    End(String),
}

/// The raw view's command for `first` and every event already queued behind it (`queued`, a zero-wait read): their
/// bytes in one write. Windows Terminal types a paste as keys, and one command a key overflowed the view's queue of
/// `CAPACITY` and separated the terminal. A resize goes alone; the first event that cannot join (a resize, Ctrl+], one
/// past `LIMIT`) is handed back to be handled next, so the bytes before it are sent first. Nothing is waited for.
fn raw_step(view: &NativeView, first: Event, mut queued: impl FnMut() -> io::Result<Option<Event>>) -> io::Result<Raw> {
    let mut bytes = match first {
        Event::Resize(cols, rows) => return Ok(Raw::Send(Some(Command::Resize(cols, rows)), None)),
        event => match view.input(event) {
            None => return Ok(Raw::End(DETACHED.into())),
            Some(bytes) if bytes.len() > LIMIT => return Ok(Raw::End("Entrada demasiado grande; terminal separada sin enviar.".into())),
            Some(bytes) => bytes,
        },
    };
    let mut next = None;
    while let Some(event) = queued()? {
        let more = if matches!(event, Event::Resize(..)) { None } else { view.input(event.clone()) };
        match more {
            Some(more) if bytes.len() + more.len() <= LIMIT => bytes.extend(more),
            _ => {
                next = Some(event);
                break;
            }
        }
    }
    Ok(Raw::Send((!bytes.is_empty()).then_some(Command::Input(bytes)), next))
}

pub(super) fn run_raw(id: &str) -> io::Result<String> {
    let (updates, rx) = mpsc::sync_channel(CAPACITY);
    let (commands, command_rx) = mpsc::sync_channel(CAPACITY);
    let overflow = Arc::new(AtomicBool::new(false));
    let client = TerminalClient::existing(ClientConfig::for_app(), view_events(id.to_string(), updates.clone(), overflow.clone()));
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
    let worker_overflow = overflow.clone();
    let id = id.to_string();
    let size = crossterm::terminal::size()?;
    let thread = std::thread::spawn(move || worker(client, id, size, command_rx, updates, worker_overflow, worker_stop));
    let mut out = io::stdout();
    let mut view = NativeView::default();
    // An event read behind a batch that could not join it (`raw_step`): it is handled before anything new is read.
    let mut pending: Option<Event> = None;
    let result = (|| {
        // Keep the platform event backend active (notably ENABLE_MOUSE_INPUT on Windows).
        // Immediately reset output reporting; from here only the child chooses capture modes.
        crossterm::execute!(out, crossterm::event::EnableMouseCapture)?;
        view.begin(&mut out)?;
        out.flush()?;
        loop {
            super::guard::keep_capture();
            if overflow.load(Ordering::SeqCst) { return Ok("Terminal desconectada: cola llena; vuelve a abrir para recuperar la salida.".into()); }
            // Bounded work per tick keeps detach responsive even with continuous output.
            for _ in 0..CAPACITY {
                match rx.try_recv() {
                    Ok(Update::Event(TermEvent::Output { data, snapshot, .. })) => {
                        let bytes = base64::decode(&data).ok_or_else(|| io::Error::other("invalid terminal output"))?;
                        view.output(&mut out, &bytes, snapshot)?;
                    }
                    Ok(Update::Event(TermEvent::Exit { code, .. })) => return Ok(format!("Terminal finalizada ({code:?}).")),
                    Ok(Update::Status(status)) => return Ok(status),
                    Ok(Update::Notice(text)) => write!(out, "\r\n[Aether: {text}]\r\n")?,
                    Ok(_) => {},
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => return Ok("Terminal desconectada.".into()),
                }
            }
            out.flush()?;
            let event = match pending.take() {
                Some(event) => Some(event),
                None if crossterm::event::poll(Duration::from_millis(25))? => Some(crossterm::event::read()?),
                None => None,
            };
            if let Some(event) = event {
                let queued = || -> io::Result<Option<Event>> { Ok(if crossterm::event::poll(Duration::ZERO)? { Some(crossterm::event::read()?) } else { None }) };
                let command = match raw_step(&view, event, queued)? {
                    Raw::End(note) => return Ok(note),
                    Raw::Send(command, next) => {
                        pending = next;
                        command
                    }
                };
                if command.is_some_and(|command| commands.try_send(command).is_err()) { return Ok("Entrada no enviada: cola llena; terminal separada.".into()); }
            }
        }
    })();
    stop.store(true, Ordering::SeqCst);
    drop(commands);
    // Closing the socket interrupts pending I/O in TerminalClient; never touches the hosted process.
    // Worker requests are deadline bounded. No worker writes stdout.
    let _ = thread.join();
    // Child programs may have changed modes. Reassert Aether's terminal contract before ratatui redraws.
    crossterm::terminal::enable_raw_mode()?;
    view.restore(&mut out)?;
    crossterm::execute!(out, crossterm::event::EnableMouseCapture)?;
    result
}
