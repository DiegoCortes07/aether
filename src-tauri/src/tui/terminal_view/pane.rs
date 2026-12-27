//! One hosted terminal drawn inside the TUI (terminal-manager S9). The host's output goes through a `vt100` screen
//! model that the loop paints into its ratatui buffer, so the chat, the HUD and the radar keep running while it is open.
//!
//! Threads: the client's reader feeds the screen (`sink`) behind the `Term` lock, every frame as it comes (nothing is
//! queued, so a burst can never be dropped), and raises `dirty` so the loop redraws without waiting for its tick. The
//! worker owns every host request: list, resize, attach, write, the one-second alive check and the final detach. The
//! loop only locks `Term` to paint, so it never waits on host I/O. Nothing here kills, forgets or spawns a terminal.

use super::{admits, Command, NativeView, LIMIT};
use crate::terminal::{base64, client::{ClientConfig, EventSink, TermEvent, TerminalClient}, protocol::{SessionInfo, TermError}};
use crossterm::event::Event;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};
use std::num::NonZeroU16;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[cfg(test)]
pub(super) mod tests;

/// Rows of history a pane keeps above its screen: its own scrollback (S9).
pub(crate) const SCROLLBACK: usize = 5_000;
/// Input and resizes waiting for the worker. A full queue is said in the status bar, never dropped silently.
const QUEUE: usize = 64;
/// The sides the host accepts for a terminal (its `resize` refuses anything outside them).
const MIN_SIDE: u16 = 2;
const MAX_SIDE: u16 = 1_000;
/// What the status bar says when the attachment cannot take what the user did.
pub(crate) const QUEUE_FULL: &str = "Entrada no enviada: la cola hacia la terminal está llena; prueba de nuevo.";
pub(crate) const TOO_BIG: &str = "Entrada demasiado grande (más de 64 KiB); no se envió.";
pub(crate) const GONE: &str = "Terminal desconectada; Ctrl+] para volver.";
const INVALID: &str = "El host envió salida ilegible; vuelve a abrir la terminal.";
/// What a write the host refused says, before the host's own reason.
const WRITE_FAILED: &str = "No se pudo escribir en la terminal: ";
/// How long a notice stays in the status bar: then the way out is back in its place.
const NOTICE_FOR: Duration = Duration::from_secs(3);
/// How often the worker asks the host whether the terminal is still alive.
const ALIVE_EVERY: Duration = Duration::from_secs(1);
/// The screen of a pane attached on a screen too small for it, until a frame gives it its size (`Pane::unfitted`).
const UNFITTED: (u16, u16) = (80, 24);
/// How long after input reaches the child its answer is expected (`Pane::awaiting_echo`): a shell's echo comes in a few
/// milliseconds, an agent's input box redraws in tens of them.
pub(crate) const ECHO_WINDOW: Duration = Duration::from_millis(500);

/// Answers the child expects from a terminal, and the title it sets, collected while its output is parsed.
#[derive(Default)]
pub(crate) struct Replies {
    /// Bytes for the child: the cursor position it asked for (`ESC [ 6 n`), which nobody else answers while a view is
    /// attached (the host answers it only for unattached sessions).
    answers: Vec<u8>,
    /// The title the child set (OSC 0/2), control characters removed.
    pub(crate) title: Option<String>,
}

impl vt100::Callbacks for Replies {
    fn unhandled_csi(&mut self, screen: &mut vt100::Screen, i1: Option<u8>, _: Option<u8>, params: &[&[u16]], c: char) {
        if c == 'n' && i1.is_none() && params == [&[6u16][..]] {
            let (row, col) = screen.cursor_position();
            self.answers.extend_from_slice(format!("\x1b[{};{}R", row + 1, col + 1).as_bytes());
        }
    }
    fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
        let title: String = String::from_utf8_lossy(title).chars().filter(|c| !c.is_control()).take(120).collect();
        self.title = Some(title).filter(|t| !t.trim().is_empty());
    }
}

/// The screen model of one attached terminal and what happened to its attachment.
pub(crate) struct Term {
    pub(crate) parser: vt100::Parser<Replies>,
    /// The child ended: its exit code when the host knows it.
    pub(crate) exit: Option<Option<i64>>,
    /// Why the attachment stopped (the worker's error): the terminal reads «desconectada» from then on.
    pub(crate) problem: Option<String>,
    /// Something the attachment could not do while it goes on (an unreadable frame, an unanswered cursor query, a write
    /// the host refused): said in the status bar for `NOTICE_FOR`, the terminal still live.
    pub(crate) notice: Option<Notice>,
}

/// A notice of the attachment and until when the status bar says it.
pub(crate) struct Notice {
    pub(crate) text: String,
    until: Instant,
}

impl Notice {
    fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), until: Instant::now() + NOTICE_FOR }
    }

    /// It has been said long enough.
    fn passed(&self) -> bool {
        Instant::now() >= self.until
    }
}

fn side(cells: u16) -> NonZeroU16 {
    NonZeroU16::new(cells.clamp(MIN_SIDE, MAX_SIDE)).unwrap_or(NonZeroU16::MIN)
}

impl Term {
    pub(crate) fn new(cols: u16, rows: u16) -> Self {
        Self { parser: vt100::Parser::new_with_callbacks(side(rows), side(cols), SCROLLBACK, Replies::default()), exit: None, problem: None, notice: None }
    }

    /// The host's snapshot is its retained output from the start: it replays into a fresh screen of the same size, the
    /// child's modes (mouse, cursor keys, bracketed paste) and its title starting over with it.
    pub(crate) fn feed(&mut self, bytes: &[u8], snapshot: bool) {
        if snapshot {
            let (rows, cols) = self.parser.screen().size();
            self.parser = vt100::Parser::new_with_callbacks(rows, cols, SCROLLBACK, Replies::default());
        }
        self.parser.process(bytes);
    }

    /// The answers the child is waiting for, taken once.
    fn answers(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.parser.callbacks_mut().answers)
    }

    /// The child's input modes as the native passthrough encodes them: the same key and mouse bytes either way.
    pub(super) fn modes(&self) -> NativeView {
        let screen = self.parser.screen();
        let mouse = match screen.mouse_protocol_mode() {
            vt100::MouseProtocolMode::PressRelease => 1000,
            vt100::MouseProtocolMode::ButtonMotion => 1002,
            vt100::MouseProtocolMode::AnyMotion => 1003,
            // X10 press-only reporting (?9) is not encoded by the passthrough either.
            vt100::MouseProtocolMode::Press | vt100::MouseProtocolMode::None => 0,
        };
        NativeView {
            mouse,
            sgr: screen.mouse_protocol_encoding() == vt100::MouseProtocolEncoding::Sgr,
            application_cursor: screen.application_cursor(),
            ..NativeView::default()
        }
    }

    /// Rows the history holds above the screen.
    pub(crate) fn history(&self) -> usize {
        self.parser.screen().scrollback_len()
    }

    /// Rows back (more than `from`) at which the view's top row is the nearest older row holding `query`, ignoring
    /// case; `None` when no older row holds it. The parser is left on the live screen.
    pub(crate) fn find(&mut self, from: usize, query: &str) -> Option<usize> {
        let query = query.to_lowercase();
        let screen = self.parser.screen_mut();
        let cols = screen.size().1.get();
        let found = (from + 1..=screen.scrollback_len()).find(|&back| {
            screen.set_scrollback(back);
            screen.rows(0, cols).next().is_some_and(|row| row.to_lowercase().contains(&query))
        });
        screen.set_scrollback(0);
        found
    }

    /// The text the view shows `scroll` rows back in the history (0 is the live screen), for `Ctrl+B y`
    /// (terminal-manager S5): each row's blank end dropped, rows joined by a line break, blank rows above and below the
    /// text dropped. The parser is left on the live screen.
    pub(crate) fn text(&mut self, scroll: usize) -> String {
        let screen = self.parser.screen_mut();
        screen.set_scrollback(scroll);
        let cols = screen.size().1.get();
        let rows: Vec<String> = screen.rows(0, cols).map(|row| row.trim_end().to_owned()).collect();
        screen.set_scrollback(0);
        let first = rows.iter().position(|row| !row.is_empty()).unwrap_or(rows.len());
        let end = rows.iter().rposition(|row| !row.is_empty()).map_or(first, |last| last + 1);
        rows[first..end].join("\n")
    }

    /// The bytes of a paste: bracketed when the child asked for it (`?2004`), as a terminal does, and each line break the
    /// Enter a terminal sends for it (`\r`), whatever the clipboard had (`\r\n`, `\n`).
    pub(super) fn paste(&self, text: &str) -> Vec<u8> {
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        let bytes = super::input(Event::Paste(text)).unwrap_or_default();
        if self.parser.screen().bracketed_paste() { [b"\x1b[200~".as_slice(), &bytes, b"\x1b[201~"].concat() } else { bytes }
    }

    /// The notice the status bar says now: none once it has been said for `NOTICE_FOR`.
    pub(crate) fn notice(&self) -> Option<&str> {
        self.notice.as_ref().filter(|notice| !notice.passed()).map(|notice| notice.text.as_str())
    }
}

pub(crate) fn lock(term: &Mutex<Term>) -> MutexGuard<'_, Term> {
    #[cfg(all(test, windows))]
    let _wait = crate::tui::perf::hosted_latency::timer("lock");
    term.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The client's reader feeds the screen of terminal `id`: only its own output and exit (`admits`), every frame
/// processed as it arrives. The cursor position the child asks for goes back through the worker's queue.
fn sink(id: String, term: Arc<Mutex<Term>>, dirty: Arc<AtomicBool>, commands: SyncSender<Command>) -> EventSink {
    Arc::new(move |event| {
        if !admits(&id, &event) {
            return;
        }
        let mut term = lock(&term);
        match event {
            TermEvent::Output { data, snapshot, .. } => match {
                #[cfg(all(test, windows))]
                let _decode = snapshot.then(|| crate::tui::perf::hosted_latency::timer("decode"));
                base64::decode(&data)
            } {
                Some(bytes) => {
                    #[cfg(all(test, windows))]
                    let _feed = snapshot.then(|| crate::tui::perf::hosted_latency::timer("replay"));
                    term.feed(&bytes, snapshot);
                    let answers = term.answers();
                    if !answers.is_empty() && commands.try_send(Command::Input(answers)).is_err() {
                        term.notice = Some(Notice::new("No se pudo responder la posición del cursor: cola llena."));
                    }
                }
                None => term.notice = Some(Notice::new(INVALID)),
            },
            TermEvent::Exit { code, .. } => term.exit = Some(code),
            _ => return,
        }
        dirty.store(true, Ordering::SeqCst);
    })
}

fn ended(term: &Mutex<Term>, dirty: &AtomicBool, code: Option<i64>) {
    lock(term).exit.get_or_insert(code);
    dirty.store(true, Ordering::SeqCst);
}

/// Every host request of one pane. Ends on `stop` (the view detached) and then only detaches and closes its own
/// connection: never kill, forget, shutdown, spawn, or the chat's guarded message path. `size` is what the host terminal
/// is given first; `None` (a screen too small for the pane) leaves it the size it has.
fn worker(client: TerminalClient, id: String, size: Option<(u16, u16)>, commands: Receiver<Command>, term: Arc<Mutex<Term>>, dirty: Arc<AtomicBool>, stop: Arc<AtomicBool>) {
    let result = (|| {
        let session = client.list()?.into_iter().find(|s| s.id == id).ok_or_else(TermError::not_found)?;
        let mut alive = session.alive;
        if !alive {
            ended(&term, &dirty, session.exit_code);
        } else if let Some((cols, rows)) = size {
            client.resize(&id, cols, rows)?;
        }
        // An ended terminal still attaches: its snapshot is what it left on screen.
        client.attach(&id)?;
        let mut check = Instant::now() + ALIVE_EVERY;
        let mut reconnecting = false;
        let mut latest = size;
        // A switch can retire this view just after it accepted a paste. Finish the FIFO already
        // admitted, without waiting for new input or letting cursor replies prolong shutdown.
        let mut remaining = QUEUE;
        loop {
            let command = if stop.load(Ordering::SeqCst) {
                if remaining == 0 { break; }
                remaining -= 1;
                let Ok(command) = commands.try_recv() else { break };
                Ok(command)
            } else {
                commands.recv_timeout(Duration::from_millis(50))
            };
            match command {
                // Never replay a possibly delivered key or queue a new one across a lost link.
                Ok(Command::Input(_)) if reconnecting => {
                    lock(&term).notice = Some(Notice::new(super::RECONNECTING));
                    dirty.store(true, Ordering::SeqCst);
                }
                Ok(Command::Input(bytes)) if alive => {
                    if let Err(error) = client.write_bytes(&id, &bytes) {
                        reconnecting = error.link_interrupted();
                        lock(&term).notice = Some(Notice::new(format!("{WRITE_FAILED}{}", error.message)));
                        dirty.store(true, Ordering::SeqCst);
                        check = Instant::now();
                    }
                }
                // A resize the host refuses changes nothing on screen; the alive check reports a gone terminal.
                Ok(Command::Resize(cols, rows)) if alive => {
                    latest = Some((cols, rows));
                    if !reconnecting && client.resize(&id, cols, rows).is_err_and(|e| e.link_interrupted()) {
                        reconnecting = true;
                        lock(&term).notice = Some(Notice::new(super::RECONNECTING));
                        dirty.store(true, Ordering::SeqCst);
                    }
                }
                // The view refuses input for an ended terminal before it is queued (`Attached::deliver`).
                Ok(_) => {},
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {},
            }
            if alive && Instant::now() >= check {
                let Some(current) = super::watched_session(&client, &id)? else {
                    reconnecting = true;
                    lock(&term).notice = Some(Notice::new(super::RECONNECTING));
                    dirty.store(true, Ordering::SeqCst);
                    check = Instant::now() + ALIVE_EVERY;
                    continue;
                };
                if !current.alive {
                    alive = false;
                    ended(&term, &dirty, current.exit_code);
                } else if reconnecting {
                    if let Some((cols, rows)) = latest {
                        if client.resize(&id, cols, rows).is_err_and(|e| e.link_interrupted()) {
                            check = Instant::now() + ALIVE_EVERY;
                            continue;
                        }
                    }
                    lock(&term).notice = Some(Notice::new(super::RECONNECTED));
                    dirty.store(true, Ordering::SeqCst);
                    reconnecting = false;
                }
                check = Instant::now() + ALIVE_EVERY;
            }
        }
        Ok::<_, TermError>(())
    })();
    let _ = client.detach(&id);
    client.close();
    if let Err(error) = result {
        if !stop.load(Ordering::SeqCst) {
            lock(&term).problem = Some(format!("Terminal: {}", error.message));
            dirty.store(true, Ordering::SeqCst);
        }
    }
}

/// One attached terminal, as the loop holds it: its screen, its worker and where the user is in its history.
pub(crate) struct Pane {
    pub(crate) id: String,
    started_ms: u64,
    pub(crate) program: String,
    pub(crate) title: String,
    term: Arc<Mutex<Term>>,
    dirty: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    commands: Option<SyncSender<Command>>,
    worker: Option<JoinHandle<()>>,
    /// Columns and rows of the screen: `fit` changes them only when the pane changes size.
    pub(crate) size: (u16, u16),
    /// The size last queued for the host; it differs from `size` while a resize waits for room in the queue, and is
    /// `None` until the first one for a pane attached without a size (`unfitted`).
    hosted: Option<(u16, u16)>,
    /// Rows back in the history (0 is the live screen), clamped to what the history holds when painted.
    pub(crate) scroll: usize,
    /// Rows the history held at the last frame: output that grows it while the user reads back keeps the same rows in
    /// view instead of moving them (only a key or scrolling down returns to the live screen).
    pub(crate) seen: usize,
    /// When input was last queued for the child: its answer is due (`awaiting_echo`).
    sent: std::cell::Cell<Option<Instant>>,
}

impl Pane {
    /// Attaches terminal `session` with a screen of `size` (columns, rows). The worker lists, resizes and attaches.
    pub(crate) fn open(session: &SessionInfo, size: (u16, u16), config: ClientConfig) -> Self {
        Self::start(session, Some((side(size.0).get(), side(size.1).get())), config)
    }

    /// Attaches terminal `session` without resizing it: on a screen too small for a pane the host terminal keeps the
    /// size it has, and the first `fit` gives it the pane's. Its screen is `UNFITTED` meanwhile.
    pub(crate) fn unfitted(session: &SessionInfo, config: ClientConfig) -> Self {
        Self::start(session, None, config)
    }

    fn start(session: &SessionInfo, hosted: Option<(u16, u16)>, config: ClientConfig) -> Self {
        let size = hosted.unwrap_or(UNFITTED);
        let term = Arc::new(Mutex::new(Term::new(size.0, size.1)));
        let dirty = Arc::new(AtomicBool::new(true));
        let stop = Arc::new(AtomicBool::new(false));
        let (commands, receiver) = mpsc::sync_channel(QUEUE);
        let events = sink(session.id.clone(), term.clone(), dirty.clone(), commands.clone());
        let worker = {
            let (id, term, dirty, stop) = (session.id.clone(), term.clone(), dirty.clone(), stop.clone());
            std::thread::spawn(move || worker(TerminalClient::existing(config, events), id, hosted, receiver, term, dirty, stop))
        };
        Self {
            id: session.id.clone(), started_ms: session.started_ms, program: session.program.clone(), title: session.title.clone(),
            term, dirty, stop, commands: Some(commands), worker: Some(worker), size, hosted, scroll: 0, seen: 0, sent: std::cell::Cell::new(None),
        }
    }

    pub(crate) fn term(&self) -> MutexGuard<'_, Term> {
        lock(&self.term)
    }

    /// Never reuse a dead connection or an id that now belongs to another process.
    pub(super) fn matches_live(&self, session: &SessionInfo) -> bool {
        self.id == session.id && self.started_ms == session.started_ms && session.alive
            && self.worker.as_ref().is_some_and(|worker| !worker.is_finished())
    }

    /// Rows its history holds above the screen.
    pub(crate) fn history(&self) -> usize {
        self.term().history()
    }

    /// New output, an exit or a problem arrived since the last call, or a notice has been said long enough: it goes,
    /// and the frame without it brings the way out back to the status bar.
    pub(crate) fn take_dirty(&self) -> bool {
        let dirty = self.dirty.swap(false, Ordering::SeqCst);
        let mut term = self.term();
        let passed = term.notice.as_ref().is_some_and(Notice::passed);
        if passed {
            term.notice = None;
        }
        dirty || passed
    }

    /// Input was queued for the child less than `ECHO_WINDOW` ago: what it answers (the echo of a key, the page a wheel
    /// notch asked for) is due, and the loop looks for it more often than at rest (`Attached::awaiting_echo`).
    pub(crate) fn awaiting_echo(&self) -> bool {
        self.sent_within(ECHO_WINDOW)
    }

    pub(crate) fn sent_within(&self, window: Duration) -> bool {
        self.sent.get().is_some_and(|sent| sent.elapsed() < window)
    }

    /// Queues `bytes` for the child; what cannot be queued is said, never dropped silently.
    pub(crate) fn send(&self, bytes: Vec<u8>) -> Result<(), &'static str> {
        if bytes.len() > LIMIT {
            return Err(TOO_BIG);
        }
        match self.commands.as_ref().map(|commands| commands.try_send(Command::Input(bytes))) {
            Some(Ok(())) => {
                self.sent.set(Some(Instant::now()));
                Ok(())
            }
            Some(Err(TrySendError::Full(_))) => Err(QUEUE_FULL),
            _ => Err(GONE),
        }
    }

    /// Gives the screen and the host terminal `cols`×`rows` when that is a new size. A resize that cannot be queued is
    /// tried again on the next frame; the screen keeps the new size meanwhile.
    pub(crate) fn fit(&mut self, cols: u16, rows: u16) {
        let size = (side(cols).get(), side(rows).get());
        if size != self.size {
            self.term().parser.set_size(side(size.1), side(size.0));
            self.size = size;
        }
        if self.hosted != Some(self.size) && self.commands.as_ref().is_some_and(|commands| commands.try_send(Command::Resize(size.0, size.1)).is_ok()) {
            self.hosted = Some(self.size);
        }
    }

    /// Ends the attachment: the worker detaches and closes its connection. Returns the worker so the caller can wait for
    /// it when Aether quits; the loop never waits on it.
    pub(crate) fn detach(mut self) -> Option<JoinHandle<()>> {
        self.stop.store(true, Ordering::SeqCst);
        self.commands = None;
        self.worker.take()
    }
}

impl Drop for Pane {
    /// A pane dropped any way (an error, a quit) still detaches: its worker sees `stop` within one of its waits.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn colour(colour: vt100::Color, default: Color) -> Color {
    match colour {
        vt100::Color::Default => default,
        vt100::Color::Idx(i) => Color::Indexed(i),
        vt100::Color::Rgb(r, g, b) => Color::Rgb(r, g, b),
    }
}

/// Paints the screen of `term` into `area` of `buf`, `scroll` rows back in its history (0 is the live screen). Returns
/// the scroll it showed (clamped to the history it holds) and, on the live screen, the child's cursor when it shows it.
pub(crate) fn paint(term: &mut Term, scroll: usize, buf: &mut Buffer, area: Rect) -> (usize, Option<(u16, u16)>) {
    term.parser.screen_mut().set_scrollback(scroll);
    let screen = term.parser.screen();
    let shown = screen.scrollback();
    // Clip once per pane instead of doing a coordinate lookup and patching a general-purpose
    // Style for every cell. The source offsets still refer to the original, unclipped screen.
    let clipped = area.intersection(buf.area);
    if !clipped.is_empty() {
        let stride = usize::from(buf.area.width);
        let left = usize::from(clipped.x - buf.area.x);
        for y in clipped.y..clipped.bottom() {
            let start = usize::from(y - buf.area.y) * stride + left;
            let targets = &mut buf.content[start..start + usize::from(clipped.width)];
            for (x, target) in (clipped.x..clipped.right()).zip(targets) {
                target.reset();
                let Some(cell) = screen.cell(y - area.y, x - area.x) else {
                    target.fg = super::super::theme::TEXT;
                    target.bg = super::super::theme::CANVAS;
                    continue;
                };
                target.fg = colour(cell.fgcolor(), super::super::theme::TEXT);
                target.bg = colour(cell.bgcolor(), super::super::theme::CANVAS);
                if cell.bold() { target.modifier.insert(Modifier::BOLD); }
                if cell.dim() { target.modifier.insert(Modifier::DIM); }
                if cell.italic() { target.modifier.insert(Modifier::ITALIC); }
                if cell.underline() { target.modifier.insert(Modifier::UNDERLINED); }
                if cell.inverse() { target.modifier.insert(Modifier::REVERSED); }
                // The first cell paints a wide character. The continuation keeps only its style.
                if cell.has_contents() && !cell.is_wide_continuation() {
                    target.set_symbol(cell.contents());
                }
            }
        }
    }
    let cursor = (shown == 0 && !screen.hide_cursor())
        .then(|| screen.cursor_position())
        .filter(|(row, col)| *row < area.height && *col < area.width)
        .map(|(row, col)| (area.x + col, area.y + row));
    // The parser keeps the live screen between frames; the history position is the pane's.
    term.parser.screen_mut().set_scrollback(0);
    (shown, cursor)
}
