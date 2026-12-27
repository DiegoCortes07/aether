//! Measurements of the TUI's hot paths with 1 and 5 busy agents (tui-performance-five-agents S2): what one mirror tick,
//! one frame and the whole loop cost. The timing probes are ignored and assert nothing about time (a
//! loaded machine must not fail the build); they print what they measured:
//!
//! ```text
//! cargo test --lib tui::perf -- --ignored --nocapture --test-threads=1
//! ```
//!
//! For terminal interactions filter on `tui::perf::interaction_latency`; for typing and the
//! changes, model picker and handoff views use `tui::perf::scene_latency`. For wheel and keyboard
//! input during streaming use `tui::perf::chat_input_latency`. Set
//! `AETHER_TUI_LAYOUT_PROBE=1` for per-action layout work on that same executable and workload. Leave it unset for
//! latency-only samples; only the opt-in run times whole-transcript walks and prints the extra counters.
//!
//! The agents are simulated: an event store filled to its real capacity with sessions that keep working, a conversation
//! that keeps receiving text, and a fake terminal host whose attached terminal keeps printing. The frames go to a
//! `TestBackend`, so the cost of writing them to a real console is not in these numbers.
use super::chat::Panel;
use super::hud::hud_model;
use super::*;
use crate::aether::AetherEvent;
use crate::model::{Agent, AgentEvent, Kind, Status};
use crate::persistence::AetherTurn;
use crate::store::EventStore;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::backend::TestBackend;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::Instant;

/// The events the TUI's mirror keeps (`tui::observer`: «up to 5000 events»).
const STORE_CAP: usize = 5_000;
/// The screen the measurements draw: a maximized console.
const SCREEN: (u16, u16) = (200, 50);

mod mission_latency;
#[cfg(windows)]
pub(super) mod hosted_latency;

struct Quiet;

impl chat::Engine for Quiet {
    fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> {
        Ok(())
    }
    fn cancel(&self) {}

    fn sent_request(&self, _: Option<&str>, _: Option<&str>) -> Result<crate::aether::SentRequest, String> {
        Ok(crate::aether::SentRequest {
            title: "Handoff · fixture".into(),
            text: format!("# AETHER handoff\n\n## objective\nSCENE-HANDOFF\n\n## context\n{}", "- Check **the keyboard** and `src/tui.rs` before switching scenes.\n".repeat(200)),
        })
    }
}

/// One step of the work of `agent`'s session, `n` steps in, at `ts`: a prompt, tool calls of its own and of its two
/// sub-agents, and a message with text now and then, as a coding agent's hooks report them.
fn step(agent: usize, n: usize, ts: u64) -> AgentEvent {
    let kinds = [Agent::Claude, Agent::Codex, Agent::Claude, Agent::Agy, Agent::Claude];
    let id = format!("agent-{agent}");
    let mut event = match n % 8 {
        0 => AgentEvent::new(kinds[agent % kinds.len()], &id, ts, Kind::Prompt),
        7 => {
            let mut said = AgentEvent::new(kinds[agent % kinds.len()], &id, ts, Kind::Message);
            said.text = Some(format!("## Paso {n}\nRevisé **{n} archivos** y cambié `src/tui/chat.rs`.\n\n- un punto con `código`\n- otro punto\n\n```rust\nlet paso = {n};\n```\n{}", "Texto de relleno del mensaje. ".repeat(12)));
            said
        }
        k => {
            // Tool calls: odd steps start one, even steps end it; every third pair belongs to a sub-agent.
            let call = (n - k) + (k - 1) / 2;
            let mut tool = AgentEvent::new(kinds[agent % kinds.len()], &id, ts, if k % 2 == 1 { Kind::ToolStart } else { Kind::ToolEnd });
            tool.tool = Some(["Bash", "Read", "Edit"][call % 3].into());
            tool.detail = Some(format!("cargo test --lib tui::chat::panel -- paso {call}"));
            tool.call_id = Some(format!("call-{agent}-{call}"));
            tool.status = (k % 2 == 0).then_some(Status::Ok);
            if call % 3 == 2 {
                tool.actor = Some("Explore".into());
                tool.actor_id = Some(format!("sub-{agent}-{}", call % 2));
            }
            tool
        }
    };
    event.project = Some(format!("C:/work/proyecto-{agent}"));
    event.model = Some("claude-opus-5-5".into());
    event
}

/// `total` events of `agents` sessions that are all working now: the newest event of each is under a second old.
fn fleet(agents: usize, total: usize, now: u64) -> Vec<AgentEvent> {
    (0..total).map(|i| step(i % agents, i / agents, now - ((total - i) as u64) * 40)).collect()
}

/// A long conversation: `turns` questions and answers in Markdown.
fn conversation(turns: usize) -> Vec<AetherTurn> {
    (0..turns)
        .flat_map(|n| {
            let turn = |role: &str, text: String| AetherTurn { id: 0, ts: 0, role: role.into(), text };
            [
                turn("user", format!("¿qué hizo el agente {n} en su última tarea y qué falta?")),
                turn("aether", format!("# Estado {n}\nEstá **ejecutando los tests**. El último comando fue `cargo test --lib tui::`:\n\n```rust\nfn main() {{\n    let passed = {n};\n    println!(\"{{passed}} passed\");\n}}\n```\n\n## Qué hizo\n1. Leyó `chat.rs` y `hud.rs`\n2. Cambió **3 archivos**\n   - `theme.rs`\n   - `quota.rs`\n\n> No ha pedido ningún permiso todavía. {}", "Sigue trabajando en lo mismo. ".repeat(6))),
            ]
        })
        .collect()
}

fn hosted(id: &str) -> crate::terminal::protocol::SessionInfo {
    crate::terminal::protocol::SessionInfo {
        id: id.into(), program: "claude".into(), title: "agente".into(), cwd: r"C:\work".into(), linked_session_id: None,
        started_ms: 1, alive: true, exit_code: None, idle_ms: None, agents: vec![],
    }
}

/// What a batch of timings says: the median, the 95th percentile and the worst, in milliseconds.
fn summary(mut times: Vec<Duration>) -> String {
    times.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    let at = |q: f64| times[((times.len() - 1) as f64 * q) as usize];
    format!("mediana {:7.3} ms · p95 {:7.3} ms · máx {:7.3} ms · n={}", ms(at(0.5)), ms(at(0.95)), ms(at(1.0)), times.len())
}

fn timed(runs: usize, mut work: impl FnMut()) -> Vec<Duration> {
    (0..runs).map(|_| { let at = Instant::now(); work(); at.elapsed() }).collect()
}

/// What the loop pays on a tick where the agents moved: the store's snapshot and the board built from it.
#[test]
#[ignore = "measurement: prints timings, asserts nothing about them"]
fn mirror_tick() {
    for agents in [1, 5] {
        let now = crate::collector::now_ms();
        let events = fleet(agents, STORE_CAP, now);
        let store = EventStore::new(STORE_CAP);
        events.iter().cloned().for_each(|e| store.push(e));
        println!("[mirror_tick] agentes={agents} eventos={STORE_CAP} snapshot : {}", summary(timed(50, || { std::hint::black_box(store.snapshot()); })));
        let mut board = Board::default();
        let mut key = 0;
        let sync = timed(50, || {
            key += 1;
            board.sync(Some(Mirror { key: [key, 0, 0], coverage: Coverage::Live, offset_min: 0, events: Some(store.snapshot()) }), now);
        });
        println!("[mirror_tick] agentes={agents} eventos={STORE_CAP} snapshot+rebuild: {}", summary(sync));
        assert!(board.content().is_some_and(|c| c.stats.sessions == agents), "the radar lists every agent");

        // Terminal metadata changes even while the observer's event snapshot stays the same.
        let mut sessions: Vec<_> = (0..agents).map(|i| hosted(&format!("host-{i}"))).collect();
        let host = timed(50, || {
            for session in &mut sessions {
                session.idle_ms = Some(session.idle_ms.unwrap_or_default() + 250);
            }
            board.sync_hosted(sessions.clone(), now);
        });
        println!("[mirror_tick] agentes={agents} eventos={STORE_CAP} host-only: {}", summary(host));
    }
}

/// Where a board rebuild spends its time: each derivation it makes from the events, on its own.
#[test]
#[ignore = "measurement: prints timings, asserts nothing about them"]
fn rebuild_parts() {
    for agents in [1, 5] {
        let now = crate::collector::now_ms();
        let events = fleet(agents, STORE_CAP, now);
        let rows = crate::assistant::session_rows(&events);
        let say = |what: &str, times: Vec<Duration>| println!("[rebuild_parts] agentes={agents} {what:<22}: {}", summary(times));
        say("session_rows", timed(20, || { std::hint::black_box(crate::assistant::session_rows(&events)); }));
        say("radar_rows", timed(20, || { std::hint::black_box(radar::radar_rows(&rows, now, Coverage::Live)); }));
        say("radar::detail", timed(20, || { std::hint::black_box(radar::detail(&rows, "agent-0", now, Coverage::Live, 0)); }));
        say("detail::Model::build", timed(20, || { std::hint::black_box(detail::Model::build(&events, &rows, "agent-0", now, Coverage::Live, 0)); }));
        say("  agents::observed", timed(20, || { std::hint::black_box(crate::aether::agents::observed(&events, &rows, "agent-0", now)); }));
        say("  last::modified", timed(20, || { std::hint::black_box(last::modified(&events, "agent-0")); }));
        say("  last::find", timed(20, || { std::hint::black_box(last::find(&events, "agent-0")); }));
        say("  last::find_prompt", timed(20, || { std::hint::black_box(last::find_prompt(&events, "agent-0")); }));
        say("finished::pending", timed(20, || { std::hint::black_box(finished::pending(&events, "agent-0", now)); }));
    }
}

/// What one frame of the board costs with a long conversation: at rest, and while an answer is being written (every
/// frame follows a chat event).
#[test]
#[ignore = "measurement: prints timings, asserts nothing about them"]
fn frame() {
    for agents in [1, 5] {
        let now = crate::collector::now_ms();
        let mut board = Board::default();
        board.sync(Some(Mirror { key: [1, 0, 0], coverage: Coverage::Live, offset_min: 0, events: Some(fleet(agents, STORE_CAP, now)) }), now);
        let (tx, rx) = channel();
        let mut panel = Panel::new(Arc::new(Quiet), rx).seeded(&conversation(100));
        let hud = hud_model("observador conectado", &[], None, now);
        let (state, picker) = (State::default(), Picker::default());
        let mut terminal = Terminal::new(TestBackend::new(SCREEN.0, SCREEN.1)).unwrap();
        let mut draw = |panel: &Panel| {
            terminal.draw(|f| {
                render_board_chat(f, &state, Some(&hud), board.content(), &picker, Some(panel));
                theme::repaint(f.buffer_mut(), Rect::default());
            }).unwrap();
        };
        draw(&panel);
        println!("[frame] agentes={agents} en reposo        : {}", summary(timed(200, || draw(&panel))));
        let writing = timed(200, || {
            tx.send(AetherEvent::SayDelta { text: "otra frase de la respuesta ".into() }).unwrap();
            panel.poll();
            draw(&panel);
        });
        println!("[frame] agentes={agents} escribiendo (poll+frame): {}", summary(writing));
    }
}

/// What the loop measured from outside: how long it stays away from its input.
struct LoopStats {
    /// Every stretch between two reads of the input: while it lasts no key is taken.
    busy: Vec<Duration>,
    frames: usize,
    wall: Duration,
}

/// The loop for `run` with `agents` agents working: their events reach the store, the chat receives an answer in
/// pieces, the user types a key every 120 ms and, when `attach`, the terminal of the first agent is open in a pane and
/// keeps printing.
fn loop_run(agents: usize, attach: bool, run: Duration) -> LoopStats {
    let now = crate::collector::now_ms();
    let store = Arc::new(EventStore::new(STORE_CAP));
    fleet(agents, STORE_CAP, now).into_iter().for_each(|e| store.push(e));
    let applied = Arc::new(AtomicU64::new(1));
    let stop = Arc::new(AtomicBool::new(false));
    // With a terminal to attach, the agents' terminals are on the radar; without one the radar lists the sessions alone,
    // and the first agent's is selected, so every rebuild also builds its detail panel.
    let sessions: Vec<_> = (0..if attach { agents } else { 0 }).map(|n| hosted(&format!("host-{n}"))).collect();
    let host = terminal_view::FakeHost::start(sessions.clone(), &[("host-0", b"listo\r\n")]);
    let mut board = Board::default();
    if attach {
        board.sync_hosted(sessions, now);
    } else {
        board.sync(Some(Mirror { key: [0, 0, 0], coverage: Coverage::Live, offset_min: 0, events: Some(store.snapshot()) }), now);
        board.reveal("agent-0");
        board.rebuild(now);
    }
    let (tx, rx): (Sender<AetherEvent>, _) = channel();
    let panel = Panel::new(Arc::new(Quiet), rx).seeded(&conversation(100));
    let hud = hud_model("observador conectado", &[], None, now);
    let mut terminal = Terminal::new(TestBackend::new(SCREEN.0, SCREEN.1)).unwrap();
    let started = Instant::now();
    let mut frames = 0;
    let mut busy = Vec::new();
    std::thread::scope(|scope| {
        // The agents: every one reports an event each 100 ms, and the first one's terminal prints a coloured block of
        // rows each 15 ms.
        scope.spawn(|| {
            let mut n = STORE_CAP;
            while !stop.load(Ordering::SeqCst) {
                for agent in 0..agents {
                    store.push(step(agent, n, crate::collector::now_ms()));
                    applied.fetch_add(1, Ordering::SeqCst);
                }
                n += 1;
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        scope.spawn(|| {
            let mut n = 0;
            while !stop.load(Ordering::SeqCst) {
                if attach {
                    let rows: String = (0..6).map(|row| format!("\x1b[3{}m● paso {n} fila {row} {}\x1b[0m\r\n", 1 + (n + row) % 6, "salida del agente ".repeat(6))).collect();
                    host.output("host-0", rows.as_bytes());
                }
                let _ = tx.send(AetherEvent::SayDelta { text: format!("frase {n} de la respuesta ") });
                n += 1;
                std::thread::sleep(Duration::from_millis(15));
            }
        });
        let ctrl_1 = Event::Key(KeyEvent::new_with_kind(KeyCode::Char('1'), KeyModifiers::CONTROL, KeyEventKind::Press));
        let typed = |c| Event::Key(KeyEvent::new_with_kind(KeyCode::Char(c), KeyModifiers::NONE, KeyEventKind::Press));
        // Taken from the end: the terminal is revealed and opened, or the chat's input takes the keys.
        let mut opening = if attach { vec![typed('o'), ctrl_1] } else { vec![typed('i')] };
        let (mut left, mut next_key) = (None::<Instant>, Instant::now());
        let source = |wait: Duration| -> io::Result<Option<Event>> {
            if let Some(left) = left.take() {
                busy.push(left.elapsed());
            }
            let event = if started.elapsed() >= run {
                Some(scripted_quit())
            } else if wait.is_zero() {
                None
            } else {
                // `event::poll(wait)`: back as soon as a key is there, else after `wait`.
                let key_in = next_key.saturating_duration_since(Instant::now());
                std::thread::sleep(wait.min(key_in));
                (Instant::now() >= next_key).then(|| {
                    next_key = Instant::now() + Duration::from_millis(120);
                    opening.pop().unwrap_or_else(|| typed('x'))
                })
            };
            left = Some(Instant::now());
            Ok(event)
        };
        let mirror = |last: Option<&FeedKey>| {
            let key = [applied.load(Ordering::SeqCst), 0, 0];
            Some(Mirror { key, coverage: Coverage::Live, offset_min: 0, events: (last != Some(&key)).then(|| store.snapshot()) })
        };
        run_loop_hosted(&mut terminal, source, || Some(hud.clone()), mirror, Some(panel), || {}, || frames += 1, board, host.config()).unwrap();
        stop.store(true, Ordering::SeqCst);
    });
    if !attach {
        let buffer = terminal.backend().buffer();
        let frame: String = (0..SCREEN.1).map(|y| (0..SCREEN.0).map(|x| buffer[(x, y)].symbol()).collect::<String>() + "\n").collect();
        assert!(frame.contains("Actividad") && frame.contains("Archivos"), "a session is selected: its detail windows are drawn\n{frame}");
    }
    LoopStats { busy, frames, wall: started.elapsed() }
}

/// The whole loop with 1 and 5 agents, on the board and with a terminal attached: the longest time it did not read its
/// input is the freeze a user would feel.
#[test]
#[ignore = "measurement: prints timings, asserts nothing about them"]
fn event_loop() {
    for (agents, attach) in [(1, false), (5, false), (1, true), (5, true)] {
        let stats = loop_run(agents, attach, Duration::from_secs(4));
        let total: Duration = stats.busy.iter().sum();
        // The three longest stretches, in the order they happened: the first one is the first frame of the run.
        let mut worst: Vec<(usize, Duration)> = stats.busy.iter().copied().enumerate().collect();
        worst.sort_by_key(|(_, gap)| std::cmp::Reverse(*gap));
        worst.truncate(3);
        worst.sort();
        let worst: Vec<String> = worst.iter().map(|(n, gap)| format!("#{n} {:.1} ms", gap.as_secs_f64() * 1e3)).collect();
        println!("[event_loop]   las tres esperas más largas (de {}): {}", stats.busy.len(), worst.join(" · "));
        println!(
            "[event_loop] agentes={agents} terminal={} · sin leer la entrada: {} · ocupado {:4.1} % · {} frames en {:.1} s",
            if attach { "abierta" } else { "no    " },
            summary(stats.busy),
            100.0 * total.as_secs_f64() / stats.wall.as_secs_f64(),
            stats.frames,
            stats.wall.as_secs_f64(),
        );
    }
}

/// What one frame of «Riel · Órbita» costs (bandeja-riel-orbita S12) with 1 and 5 busy agents: at rest, and at each
/// animation frame while they work (`Board::set_phase`, which moves the moons of the orbit and nothing else).
/// What one piece of a streamed answer costs (chat-design-proposals, proposal 3): the piece applied and the conversation
/// laid out again, for an answer that is already `kb` long.
#[test]
#[ignore = "measurement: prints timings, asserts nothing about them"]
fn streamed_piece() {
    let paragraph = "## Paso\nRevisé **tres archivos** y cambié `src/tui/chat.rs`. Sigue una frase larga para que la línea envuelva varias veces en el panel.\n\n- un punto con `código`\n- otro punto\n\n```rust\nlet paso = \"uno\"; // nota\n```\n";
    for kb in [1, 4, 16, 32] {
        let mut log = chat::Log::from_history(&conversation(20));
        while_len(&mut log, paragraph, kb * 1024);
        let times = timed(60, || {
            log.apply(&AetherEvent::SayDelta { text: "palabra ".into() });
            std::hint::black_box(chat::drawn(&log, 120));
        });
        println!("streamed piece, answer of {kb} KB: {}", summary(times));
    }
}

/// Streams whole copies of `text` into `log` until the answer is at least `len` bytes.
fn while_len(log: &mut chat::Log, text: &str, len: usize) {
    for _ in 0..len.div_ceil(text.len()) {
        log.apply(&AetherEvent::SayDelta { text: text.into() });
    }
}

#[test]
#[ignore = "measurement: prints timings, asserts nothing about them"]
fn rail_frame() {
    super::interface::set(super::interface::Interface::Rail);
    for agents in [1, 5] {
        let now = crate::collector::now_ms();
        let mut board = Board::default();
        board.sync(Some(Mirror { key: [1, 0, 0], coverage: Coverage::Live, offset_min: 0, events: Some(fleet(agents, STORE_CAP, now)) }), now);
        assert!(board.moving(), "the agents work");
        let (_tx, rx) = channel::<AetherEvent>();
        let panel = Panel::new(Arc::new(Quiet), rx).seeded(&conversation(100));
        let hud = hud_model("observador conectado", &[], None, now);
        let (state, picker) = (State::default(), Picker::default());
        let mut terminal = Terminal::new(TestBackend::new(SCREEN.0, SCREEN.1)).unwrap();
        let mut phase = 0;
        let mut draw = |board: &Board| {
            terminal.draw(|f| {
                render_board_chat(f, &state, Some(&hud), board.content(), &picker, Some(&panel));
                theme::repaint(f.buffer_mut(), Rect::default());
            }).unwrap();
        };
        draw(&board);
        println!("[rail_frame] agentes={agents} en reposo              : {}", summary(timed(200, || draw(&board))));
        let animated = timed(200, || {
            phase += 1;
            board.set_phase(Some(phase));
            draw(&board);
        });
        println!("[rail_frame] agentes={agents} cuadro de animación    : {}", summary(animated));
    }
    super::interface::set(super::interface::Interface::Classic);
}

// ---- a hosted terminal attached in a pane (mejorar-rendimiento-latencia-al-escribir) ---------------------------------

/// The character the typing measurement types into the attached terminal: nothing else on screen draws it, so the frame
/// that first shows it once more is the frame of that key's echo.
const MARK: char = 'Ж';

/// A `TestBackend` that lets measurements inspect the screen after applying the frame's changed cells.
struct Spy<F> {
    inner: TestBackend,
    observe: F,
}

impl<F: FnMut(&ratatui::buffer::Buffer)> Backend for Spy<F> {
    type Error = <TestBackend as Backend>::Error;
    fn draw<'a, I>(&mut self, content: I) -> Result<(), Self::Error>
    where
        I: Iterator<Item = (u16, u16, &'a ratatui::buffer::Cell)>,
    {
        self.inner.draw(content)?;
        (self.observe)(self.inner.buffer());
        Ok(())
    }
    fn hide_cursor(&mut self) -> Result<(), Self::Error> { self.inner.hide_cursor() }
    fn show_cursor(&mut self) -> Result<(), Self::Error> { self.inner.show_cursor() }
    fn get_cursor_position(&mut self) -> Result<Position, Self::Error> { self.inner.get_cursor_position() }
    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> Result<(), Self::Error> { self.inner.set_cursor_position(position) }
    fn clear(&mut self) -> Result<(), Self::Error> { self.inner.clear() }
    fn clear_region(&mut self, clear_type: ratatui::backend::ClearType) -> Result<(), Self::Error> { self.inner.clear_region(clear_type) }
    fn size(&self) -> Result<ratatui::layout::Size, Self::Error> { self.inner.size() }
    fn window_size(&mut self) -> Result<ratatui::backend::WindowSize, Self::Error> { self.inner.window_size() }
    fn flush(&mut self) -> Result<(), Self::Error> { self.inner.flush() }
}

impl<F> Ring for Spy<F> {
    fn ring(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// What the loop did while a hosted terminal was attached in a pane: when each measured key was read, when each frame
/// was drawn and when each typed `MARK` was first on screen.
struct PaneRun {
    keys: Vec<Instant>,
    frames: Vec<Instant>,
    shown: Vec<Instant>,
}

impl PaneRun {
    /// For every measured key, how long until the first frame drawn after it.
    fn to_frame(&self) -> Vec<Duration> {
        self.keys.iter().filter_map(|key| self.frames.iter().find(|frame| *frame > key).map(|frame| *frame - *key)).collect()
    }

    /// For every typed mark, how long until its echo was on screen.
    fn to_echo(&self) -> Vec<Duration> {
        self.keys.iter().zip(&self.shown).map(|(key, shown)| shown.saturating_duration_since(*key)).collect()
    }
}

/// The loop for `run` with terminal `host-0` of a fake host (whose attach replays `snapshot` and which echoes every
/// write at once) attached in a pane: `opening` reveals and opens it (and whatever else comes before the measurement),
/// then `key(n)` is read every `every`, each one measured. The chat keeps a long conversation beside the pane.
fn pane_run(snapshot: &[u8], opening: Vec<Event>, key: impl Fn(usize) -> Event, every: Duration, run: Duration) -> PaneRun {
    let now = crate::collector::now_ms();
    let session = hosted("host-0");
    let host = terminal_view::FakeHost::start(vec![session.clone()], &[("host-0", snapshot)]);
    let mut board = Board::default();
    board.sync_hosted(vec![session], now);
    let (_tx, rx) = channel::<AetherEvent>();
    let panel = Panel::new(Arc::new(Quiet), rx).seeded(&conversation(100));
    let hud = hud_model("observador conectado", &[], None, now);
    let shown = std::cell::RefCell::new(Vec::new());
    let observe = |buffer: &ratatui::buffer::Buffer| {
        let marks = buffer.content().iter().filter(|cell| cell.symbol().starts_with(MARK)).count();
        let mut shown = shown.borrow_mut();
        while shown.len() < marks {
            shown.push(Instant::now());
        }
    };
    let mut terminal = Terminal::new(Spy { inner: TestBackend::new(SCREEN.0, SCREEN.1), observe }).unwrap();
    let frames = std::cell::RefCell::new(Vec::new());
    let mut keys = Vec::new();
    let started = Instant::now();
    let mut opening: VecDeque<Event> = opening.into();
    // The pane attaches on its worker: the measured keys start once it had time to.
    let (mut n, mut next_key) = (0, Instant::now());
    let measured_from = started + Duration::from_millis(150 * opening.len() as u64 + 600);
    let source = |wait: Duration| -> io::Result<Option<Event>> {
        if started.elapsed() >= run {
            return Ok(Some(scripted_quit()));
        }
        if wait.is_zero() {
            return Ok(None);
        }
        let key_in = next_key.saturating_duration_since(Instant::now());
        std::thread::sleep(wait.min(key_in));
        if Instant::now() < next_key {
            return Ok(None);
        }
        Ok(Some(match opening.pop_front() {
            Some(event) => {
                next_key = if opening.is_empty() { measured_from } else { Instant::now() + Duration::from_millis(150) };
                event
            }
            None => {
                next_key = Instant::now() + every;
                keys.push(Instant::now());
                n += 1;
                key(n - 1)
            }
        }))
    };
    run_loop_hosted(&mut terminal, source, || Some(hud.clone()), |_: Option<&FeedKey>| None, Some(panel), || {}, || frames.borrow_mut().push(Instant::now()), board, host.config()).unwrap();
    let keys_read = keys;
    let shown = shown.borrow().clone();
    PaneRun { keys: keys_read, frames: frames.into_inner(), shown }
}

fn press(code: KeyCode, modifiers: KeyModifiers) -> Event {
    Event::Key(KeyEvent::new_with_kind(code, modifiers, KeyEventKind::Press))
}

/// The keys that reveal terminal 1 on the radar and attach it in a pane.
fn open_pane() -> Vec<Event> {
    vec![press(KeyCode::Char('1'), KeyModifiers::CONTROL), press(KeyCode::Char('o'), KeyModifiers::NONE)]
}

/// Visible outcomes, not just the first draw callback after a key. Each typed character is unique to its sample.
#[derive(Clone, Copy, Debug)]
enum Interaction {
    Open,
    Chat,
    TypeAttached(char),
    Terminal,
    Detach,
    TypeBoard(char),
    Changes,
    Models,
    Handoff,
    Scrolled(bool),
}

impl Interaction {
    fn visible(self, buffer: &ratatui::buffer::Buffer) -> bool {
        let rows = || buffer.content().chunks_exact(usize::from(SCREEN.0));
        let row_has = |row: &[ratatui::buffer::Cell], text: &str| {
            row.windows(text.chars().count()).any(|cells| {
                cells.iter().zip(text.chars()).all(|(cell, ch)| cell.symbol().starts_with(ch))
            })
        };
        let contains = |text| rows().any(|row| row_has(row, text));
        let terminal = || rows().next().is_some_and(|row| row_has(row, "1:") && row_has(row, AETHER_TITLE));
        let screen = Rect::new(0, 0, SCREEN.0, SCREEN.1);
        // The short draft fits on one line. Check the composer, not an arbitrary row elsewhere in the frame.
        let typed = |input: Rect, ch| (input.x..input.right()).any(|x| buffer[(x, input.y)].symbol().starts_with(ch));
        match self {
            Self::Open => terminal() && contains("HOST-OUTPUT"),
            Self::Chat => contains("foco: chat"),
            Self::TypeAttached(ch) => typed(layout::attached(screen, 1, false).unwrap().input, ch),
            Self::TypeBoard(ch) => typed(layout::rail(screen, 1).unwrap().input, ch),
            Self::Terminal => terminal(),
            Self::Detach => !terminal() && !contains("HOST-OUTPUT") && contains("Terminal separada"),
            Self::Changes => contains("± cambios"),
            Self::Models => contains("Selección actual: no disponible en la terminal"),
            Self::Handoff => contains("SCENE-HANDOFF"),
            Self::Scrolled(up) => contains("↑ historial") == up,
        }
    }

    fn bucket(self) -> usize {
        match self {
            Self::Open => 0,
            Self::Chat => 1,
            Self::TypeAttached(_) => 2,
            Self::Terminal => 3,
            Self::Detach => 4,
            Self::TypeBoard(_) => 5,
            Self::Changes => 6,
            Self::Models => 7,
            Self::Handoff => 8,
            Self::Scrolled(true) => 9,
            Self::Scrolled(false) => 10,
        }
    }
}

#[derive(Debug, Default)]
struct EntryWork {
    misses: usize,
    rows: usize,
    final_md: usize,
    nonfinal_md: usize,
}

#[derive(Debug, Default)]
struct LayoutSample {
    user_layouts: usize,
    // Most recently rendered transcript width (including before the key); a zoomed frame does not set a width.
    start_width: Option<usize>,
    last_width: Option<usize>,
    chat_frames: usize,
    width_changes: usize,
    panel_empty: usize,
    panel_stale_width: usize,
    dirty_polls: usize,
    poll_evictions: usize,
    stream_deltas: usize,
    // Retain the baseline columns for comparison: width changes no longer reset the whole cache.
    slot_width_resets: usize,
    slots_lost_to_width: usize,
    slot_capacity_resets: usize,
    full_calls: usize,
    full_time: Duration,
    full: EntryWork,
    bounded: EntryWork,
    in_full: bool,
}

thread_local! {
    // The loop and its backend observer are on the same thread. The producers never touch these counters.
    static LAYOUT_SAMPLE: RefCell<Option<LayoutSample>> = const { RefCell::new(None) };
}

fn measure_layout(f: impl FnOnce(&mut LayoutSample)) {
    LAYOUT_SAMPLE.with_borrow_mut(|sample| {
        if let Some(sample) = sample { f(sample); }
    });
}

fn take_layout_sample() -> Option<LayoutSample> {
    LAYOUT_SAMPLE.with_borrow_mut(|sample| {
        let prior = sample.take()?;
        *sample = Some(LayoutSample { start_width: prior.last_width, last_width: prior.last_width, ..Default::default() });
        Some(prior)
    })
}

/// Opt in around one transcript draw; return its (final, nonfinal) full-walk Markdown misses.
pub(super) fn count_full_markdown<T>(draw: impl FnOnce() -> T) -> (T, (usize, usize)) {
    let (result, sample) = sample_layout(draw);
    (result, (sample.full.final_md, sample.full.nonfinal_md))
}

pub(super) fn layout_user() {
    measure_layout(|sample| sample.user_layouts += 1);
}

pub(super) fn count_user_layouts<T>(draw: impl FnOnce() -> T) -> (T, usize) {
    let (result, sample) = sample_layout(draw);
    (result, sample.user_layouts)
}

fn sample_layout<T>(draw: impl FnOnce() -> T) -> (T, LayoutSample) {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            LAYOUT_SAMPLE.with_borrow_mut(|sample| *sample = None);
        }
    }

    LAYOUT_SAMPLE.with_borrow_mut(|sample| {
        assert!(sample.is_none(), "layout probe already active");
        *sample = Some(LayoutSample::default());
    });
    let _reset = Reset;
    let result = draw();
    let sample = take_layout_sample().expect("layout probe active");
    assert_eq!(sample.full_calls, 1, "expected one full walk");
    (result, sample)
}

pub(super) fn layout_chat_frame(width: usize) {
    measure_layout(|s| {
        s.chat_frames += 1;
        s.width_changes += usize::from(s.last_width.replace(width).is_some_and(|last| last != width));
    });
}

pub(super) fn layout_panel_miss(stale_width: bool) {
    measure_layout(|s| if stale_width { s.panel_stale_width += 1; } else { s.panel_empty += 1; });
}

pub(super) fn layout_dirty_poll(evicted: bool) {
    measure_layout(|s| {
        s.dirty_polls += 1;
        s.poll_evictions += usize::from(evicted);
    });
}

pub(super) fn layout_stream_delta() {
    measure_layout(|s| s.stream_deltas += 1);
}

pub(super) fn layout_capacity_reset() {
    measure_layout(|s| s.slot_capacity_resets += 1);
}

pub(super) fn layout_entry_miss(entry: &chat::Entry, rows: usize) {
    measure_layout(|s| {
        let work = if s.in_full { &mut s.full } else { &mut s.bounded };
        work.misses += 1;
        work.rows += rows;
        // Each Aether entry_lines miss invokes Markdown once, whether final or streamed.
        if let chat::Entry::Aether { is_final, .. } = entry {
            if *is_final { work.final_md += 1; } else { work.nonfinal_md += 1; }
        }
    });
}

pub(super) struct FullLayout(Instant);

impl FullLayout {
    pub(super) fn start() -> Option<Self> {
        LAYOUT_SAMPLE.with_borrow_mut(|sample| {
            let sample = sample.as_mut()?;
            sample.in_full = true;
            sample.full_calls += 1;
            Some(Self(Instant::now()))
        })
    }
}

impl Drop for FullLayout {
    fn drop(&mut self) {
        let elapsed = self.0.elapsed();
        measure_layout(|s| {
            s.in_full = false;
            s.full_time += elapsed;
        });
    }
}

/// Five busy agents, the real hosted run loop, and one outstanding action at a time. Input gaps leave room for the
/// normal poll/idle work. Open includes the host's async attach; focus switches measure an already attached pane.
#[test]
#[ignore = "measurement: checks visible outcomes, not latency thresholds"]
fn interaction_latency() {
    measure_interactions(Workload::Terminal);
}

/// Time the first visible scene, not completion of the Git scan. Use the same local synthetic
/// workload as the terminal probe, without reading a real mission, credentials or providers.
#[test]
#[ignore = "measurement: checks visible outcomes, not latency thresholds"]
fn scene_latency() {
    measure_interactions(Workload::Scenes);
}

/// Check an actual wheel transition, a unique composer character and the return to live chat.
#[test]
#[ignore = "measurement: checks visible outcomes, not latency thresholds"]
fn chat_input_latency() {
    measure_interactions(Workload::Chat);
}

/// Selection and pointer-motion hot paths on a full observer snapshot. Run with `tui::perf::navigation_mouse`.
#[test]
#[ignore = "measurement: prints timings, asserts nothing about them"]
fn navigation_mouse() {
    use crossterm::event::{KeyModifiers, MouseEvent, MouseEventKind};
    let now = crate::collector::now_ms();
    let mut board = Board::default();
    board.sync(Some(Mirror { key: [1, 0, 0], coverage: Coverage::Live, offset_min: 0, events: Some(fleet(5, STORE_CAP, now)) }), now);
    let moves = timed(500, || {
        std::hint::black_box(board.act(&keys::Action::Move(keys::Dir::Down), now));
        std::hint::black_box(board.act(&keys::Action::Move(keys::Dir::Up), now));
    });
    println!("[navigation_mouse] {STORE_CAP} events, 500 Down/Up pairs: {}", summary(moves));

    let area = ratatui::layout::Rect::new(0, 0, SCREEN.0, SCREEN.1);
    let screen = match layout::layout(area) { layout::Screen::Panels(p) => layout::Screen::Panels(p), other => other };
    let picker = provider::Picker::default();
    let view = mouse::View { area, content: board.content(), modal: false, help: false, chat: false, picker: &picker,
        preview: None, input_rows: 1, typing: false };
    let moved = MouseEvent { kind: MouseEventKind::Moved, column: SCREEN.0 - 1, row: SCREEN.1 - 1, modifiers: KeyModifiers::NONE };
    let motion = timed(5_000, || { std::hint::black_box(mouse::act_choosing(&view, screen, moved, &[])); });
    println!("[navigation_mouse] 5000 MouseEventKind::Moved hit tests: {}", summary(motion));

    let (_tx, rx) = channel();
    let mut panel = Panel::new(Arc::new(Quiet), rx).seeded(&conversation(100));
    panel.set_view(SCREEN.0 as usize, SCREEN.1 as usize);
    let answer_row = panel.rendered_rows().len().saturating_sub(1);
    let active = timed(5_000, || { std::hint::black_box(panel.hover_answer(Some(answer_row))); });
    println!("[navigation_mouse] active-panel answer hover: {}", summary(active));
    let idle = timed(5_000, || { std::hint::black_box(panel.hover_answer(None)); });
    println!("[navigation_mouse] idle-panel hover clear: {}", summary(idle));
}

fn chat_wheel() -> Event {
    Event::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::ScrollUp, column: SCREEN.0 / 2, row: SCREEN.1 / 2, modifiers: KeyModifiers::NONE,
    })
}

#[test]
fn local_input_paints_before_queued_chat_layout_and_the_next_tick_shows_the_reply() {
    interface::set(interface::Interface::Rail);
    let (tx, rx) = channel();
    let panel = Panel::new(Arc::new(Quiet), rx).seeded(&conversation(8));
    // Continue the same answer: starting a new entry replaces the history label with an unread badge.
    tx.send(AetherEvent::SayDelta { text: "Reply: ".into() }).unwrap();
    let mut inputs = [
        (chat_wheel(), Interaction::Scrolled(true), "first"),
        (press(KeyCode::Char(MARK), KeyModifiers::NONE), Interaction::TypeBoard(MARK), "second"),
        (press(KeyCode::End, KeyModifiers::CONTROL), Interaction::Scrolled(false), "third"),
    ].into_iter();
    let pending = std::cell::Cell::new(None::<Interaction>);
    let mut frames = Vec::new();
    let observe = |buffer: &ratatui::buffer::Buffer| {
        if let Some(action) = pending.take() {
            assert!(action.visible(buffer), "{action:?} should be visible in its first frame");
            frames.push(take_layout_sample().unwrap().full_calls);
        }
    };
    let mut terminal = Terminal::new(Spy { inner: TestBackend::new(SCREEN.0, SCREEN.1), observe }).unwrap();
    let (mut enter, mut idle) = (true, true);
    let source = one_at_a_time(|| {
        if std::mem::take(&mut enter) { return Ok(Some(press(KeyCode::Char('i'), KeyModifiers::NONE))); }
        if let Some((event, action, text)) = inputs.next() {
            tx.send(AetherEvent::SayDelta { text: text.into() }).unwrap();
            pending.set(Some(action));
            LAYOUT_SAMPLE.set(Some(LayoutSample::default()));
            return Ok(Some(event));
        }
        Ok((!std::mem::take(&mut idle)).then(scripted_quit))
    });
    run_loop_chat(&mut terminal, source, || None, |_| None, Some(panel), || {}, || {}).unwrap();
    LAYOUT_SAMPLE.set(None);
    let screen: String = terminal.backend().inner.buffer().content().iter().map(|cell| cell.symbol()).collect();
    drop(terminal);
    assert!(screen.contains("firstsecondthird") && screen.contains(MARK), "both the reply and the draft must survive");
    assert_eq!(frames, [0, 0, 0], "no full transcript walk ahead of the wheel or the keyboard");
}

#[derive(Clone, Copy, PartialEq)]
enum Workload { Terminal, Scenes, Chat }

fn measure_interactions(workload: Workload) {
    use std::cell::Cell;

    const AGENTS: usize = 5;
    let (rounds, gap, buckets): (_, _, &[usize]) = match workload {
        Workload::Terminal => (8, Duration::from_millis(120), &[0, 1, 2, 3, 4, 5]),
        Workload::Scenes => (24, Duration::from_millis(53), &[5, 6, 7, 8]),
        Workload::Chat => (40, Duration::from_millis(37), &[9, 5, 10]),
    };
    interface::set(interface::Interface::Rail); // The shipped default; test threads otherwise start in Classic.
    let now = crate::collector::now_ms();
    let store = EventStore::new(STORE_CAP);
    fleet(AGENTS, STORE_CAP, now).into_iter().for_each(|event| store.push(event));
    let generation = AtomicU64::new(1);
    let stop = AtomicBool::new(false);
    let sessions: Vec<_> = (0..AGENTS).map(|n| hosted(&format!("host-{n}"))).collect();
    let host = terminal_view::FakeHost::start(sessions.clone(), &[("host-0", b"HOST-OUTPUT\r\n")]);
    let mut board = Board::default();
    board.sync_hosted(sessions, now);
    let (tx, rx) = channel();
    let panel = Panel::new(Arc::new(Quiet), rx).seeded(&conversation(100));
    let hud = hud_model("observador conectado", &[], None, now);

    let probe = matches!(std::env::var("AETHER_TUI_LAYOUT_PROBE").as_deref(), Ok("1"));
    if probe {
        LAYOUT_SAMPLE.with_borrow_mut(|sample| *sample = Some(LayoutSample::default()));
    }

    // Count real calls at the loop's input seams, without instrumenting product code. A mirror probe is not necessarily
    // a 5,000-event copy; refreshes of the unchanged HUD fixture are counted, not timed as real HUD acquisition.
    let hud_reads = Cell::new(0usize);
    let mirror_probes = Cell::new(0usize);
    let snapshots = Cell::new(0usize);
    let work = || [hud_reads.get(), mirror_probes.get(), snapshots.get()];
    let pending = Cell::new(None::<(Interaction, Instant, Instant, [usize; 3])>);
    let samples = RefCell::new(Vec::new());
    let observe = |buffer: &ratatui::buffer::Buffer| {
        let shown = Instant::now(); // Stop the clock before inspecting the backend cells.
        if let Some((action, ready, delivered, before)) = pending.get() {
            if action.visible(buffer) {
                let after = work();
                let layout = if probe { take_layout_sample() } else { None };
                samples.borrow_mut().push((action.bucket(), shown - ready, shown - delivered, std::array::from_fn::<_, 3, _>(|i| after[i] - before[i]), layout));
                pending.set(None);
            }
        }
    };
    let mut terminal = Terminal::new(Spy { inner: TestBackend::new(SCREEN.0, SCREEN.1), observe }).unwrap();
    let plain = |ch| press(KeyCode::Char(ch), KeyModifiers::NONE);
    let ctrl = |ch| press(KeyCode::Char(ch), KeyModifiers::CONTROL);
    let mut script = VecDeque::new();
    for round in 0..rounds {
        let mark = |offset: u32| char::from_u32('Ж' as u32 + 2 * round as u32 + offset).unwrap();
        if workload == Workload::Chat {
            if round == 0 { script.push_back((plain('i'), None)); }
            script.extend([
                (chat_wheel(), Some(Interaction::Scrolled(true))),
                (plain(mark(0)), Some(Interaction::TypeBoard(mark(0)))),
                (press(KeyCode::End, KeyModifiers::CONTROL), Some(Interaction::Scrolled(false))),
            ]);
            continue;
        }
        if workload == Workload::Scenes {
            let esc = || (press(KeyCode::Esc, KeyModifiers::NONE), None);
            if round == 0 {
                script.push_back((ctrl('1'), None));
            }
            script.extend([
                (plain('c'), Some(Interaction::Changes)), esc(),
                (plain('/'), None), (Event::Paste("models".into()), None),
                (press(KeyCode::Enter, KeyModifiers::NONE), Some(Interaction::Models)),
                esc(), esc(), // Close the picker, then leave the composer for navigation.
                (plain('h'), Some(Interaction::Handoff)), esc(),
                (plain('i'), None), (plain(mark(1)), Some(Interaction::TypeBoard(mark(1)))), esc(),
            ]);
            continue;
        }
        script.extend([
            (ctrl('1'), None),
            (press(KeyCode::Enter, KeyModifiers::NONE), Some(Interaction::Open)),
            (ctrl('b'), None),
            (plain('c'), Some(Interaction::Chat)),
            (plain(mark(0)), Some(Interaction::TypeAttached(mark(0)))),
            (ctrl('b'), Some(Interaction::Terminal)),
            (ctrl(']'), Some(Interaction::Detach)),
            (plain('i'), None),
            (plain(mark(1)), Some(Interaction::TypeBoard(mark(1)))),
            (press(KeyCode::Esc, KeyModifiers::NONE), None),
        ]);
    }
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut next_key = Instant::now() + Duration::from_millis(350);
    let source = |wait: Duration| -> io::Result<Option<Event>> {
        if Instant::now() >= deadline || (script.is_empty() && pending.get().is_none()) {
            return Ok(Some(scripted_quit()));
        }
        // Neither drain polling nor the typing key's paste lookahead can deliver the next scripted action early.
        if pending.get().is_some() {
            std::thread::sleep(wait);
            return Ok(None);
        }
        std::thread::sleep(wait.min(next_key.saturating_duration_since(Instant::now())));
        let delivered = Instant::now();
        if delivered < next_key {
            return Ok(None);
        }
        let (event, action) = script.pop_front().unwrap();
        if probe && action.is_some() {
            // Drop work between actions, but keep the most recent width for comparison with the next chat draw.
            let _ = take_layout_sample();
        }
        pending.set(action.map(|action| (action, next_key, delivered, work())));
        next_key = delivered + gap;
        Ok(Some(event))
    };
    let result = std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut n = STORE_CAP / AGENTS;
            while !stop.load(Ordering::Relaxed) && Instant::now() < deadline {
                for agent in 0..AGENTS {
                    store.push(step(agent, n, crate::collector::now_ms()));
                }
                generation.fetch_add(1, Ordering::SeqCst);
                n += 1;
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        scope.spawn(|| {
            let mut n = 0;
            while !stop.load(Ordering::Relaxed) && Instant::now() < deadline {
                host.output("host-0", format!("\x1b[32mHOST-OUTPUT paso {n}\x1b[0m\r\n").as_bytes());
                let _ = tx.send(AetherEvent::SayDelta { text: format!("frase {n} de la respuesta ") });
                n += 1;
                std::thread::sleep(Duration::from_millis(15));
            }
        });
        let read_hud = || {
            hud_reads.set(hud_reads.get() + 1);
            Some(hud.clone())
        };
        let mirror = |last: Option<&FeedKey>| {
            mirror_probes.set(mirror_probes.get() + 1);
            let key = [generation.load(Ordering::SeqCst), 0, 0];
            let events = (last != Some(&key)).then(|| {
                snapshots.set(snapshots.get() + 1);
                store.snapshot()
            });
            Some(Mirror { key, coverage: Coverage::Live, offset_min: 0, events })
        };
        let result = run_loop_hosted(&mut terminal, source, read_hud, mirror, Some(panel), || {}, || {}, board, host.config());
        stop.store(true, Ordering::Relaxed);
        result
    });
    if probe {
        LAYOUT_SAMPLE.with_borrow_mut(|sample| *sample = None);
    }
    result.unwrap();
    let samples = samples.borrow();
    if let Some((action, ..)) = pending.get() {
        // Quit leaves the backend's last frame intact. Inspect it only here, not in the measured observer.
        let round = 1 + samples.iter().filter(|sample| sample.0 == action.bucket()).count();
        let text = terminal.backend().inner.buffer().content().chunks_exact(usize::from(SCREEN.0))
            .enumerate().filter_map(|(y, cells)| {
                let row: String = cells.iter().map(|cell| cell.symbol()).collect();
                let row = row.trim_end();
                (!row.is_empty()).then(|| format!("{y:02}: {row}"))
            }).collect::<Vec<_>>().join("\n");
        panic!("no visible frame for {:?} (round {round}/{rounds}, fake host attach requests: {})\nlast synthetic frame:\n{text}", Some(action), host.count("attach"));
    }
    assert!(host.writes().is_empty(), "chat typing must not reach the terminal");
    let labels = ["abrir terminal con salida", "terminal→foco chat", "teclear en chat con terminal", "chat→foco terminal", "separar terminal", "teclear en chat sin terminal", "c → cambios", "Enter → proveedor", "h → handoff", "wheel → history", "Ctrl+End → live"];
    for &bucket in buckets {
        let label = labels[bucket];
        let rows: Vec<_> = samples.iter().filter(|s| s.0 == bucket).collect();
        assert_eq!(rows.len(), rounds, "missing visible outcomes: {label}");
        let [hud, probes, copies] = rows.iter().fold([0; 3], |total, row| std::array::from_fn(|i| total[i] + row.3[i]));
        println!("[interaction_latency] agentes={AGENTS} {label}: listo→visible {} · leído→visible {} · HUD={hud} consultas espejo={probes} copias={copies}",
            summary(rows.iter().map(|row| row.1).collect()), summary(rows.iter().map(|row| row.2).collect()));
        if probe {
            for (i, row) in rows.iter().enumerate() {
                let s = row.4.as_ref().unwrap();
                println!("[interaction_layout] {label} #{}: chat_frames={} width={:?}→{:?} changes={} panel_miss(empty/stale_width)={}/{} poll(dirty/evicted/deltas)={}/{}/{} slot_reset(width/lost_slots/capacity)={}/{}/{} full_calls={} full_us={} full={:?} bounded={:?}",
                    i + 1, s.chat_frames, s.start_width, s.last_width, s.width_changes, s.panel_empty, s.panel_stale_width,
                    s.dirty_polls, s.poll_evictions, s.stream_deltas, s.slot_width_resets, s.slots_lost_to_width,
                    s.slot_capacity_resets, s.full_calls, s.full_time.as_micros(), s.full, s.bounded);
            }
        }
    }
}

/// Typing into an attached terminal: from the key read to the frame that shows the child's echo of it. The fake host
/// echoes at once, so this is the TUI's own share (the loop's wait for the pane's output and the frame); the real
/// host adds its output interval (`OUTPUT_INTERVAL_MS`) and the child's own time.
#[test]
#[ignore = "measurement: prints timings, asserts nothing about them"]
fn pane_echo() {
    for every in [Duration::from_millis(40), Duration::from_millis(120)] {
        let run = pane_run(b"listo\r\n", open_pane(), |_| press(KeyCode::Char(MARK), KeyModifiers::NONE), every, Duration::from_secs(4));
        assert!(!run.shown.is_empty(), "the echo of the typed keys reaches the pane");
        println!("[pane_echo] una tecla cada {:3} ms · tecla→eco en pantalla: {}", every.as_millis(), summary(run.to_echo()));
    }
}

/// A history of `rows` coloured rows, as an agent's long output leaves it.
fn long_output(rows: usize) -> Vec<u8> {
    (0..rows).map(|row| format!("\x1b[3{}m● fila {row} \x1b[0m{}\r\n", 1 + row % 6, "salida del agente ".repeat(8))).collect::<String>().into_bytes()
}

/// Scrolling an attached terminal's own history: from the key read (`Ctrl+B [`, then ↑ and PageUp/PageDown) to the frame
/// that shows the rows it moved to.
#[test]
#[ignore = "measurement: prints timings, asserts nothing about them"]
fn pane_scroll() {
    let mut opening = open_pane();
    opening.extend([press(KeyCode::Char('b'), KeyModifiers::CONTROL), press(KeyCode::Char('['), KeyModifiers::NONE)]);
    let keys = [KeyCode::PageUp, KeyCode::Up, KeyCode::Up, KeyCode::PageUp, KeyCode::PageDown, KeyCode::Up];
    let run = pane_run(&long_output(6_000), opening, |n| press(keys[n % keys.len()], KeyModifiers::NONE), Duration::from_millis(30), Duration::from_secs(4));
    println!("[pane_scroll] tecla de historial→cuadro: {} · {} cuadros", summary(run.to_frame()), run.frames.len());
}

/// What painting an attached terminal costs: its screen (196×44, a maximized console's pane) with a full history, live
/// and read back at several depths.
#[test]
#[ignore = "measurement: prints timings, asserts nothing about them"]
fn pane_paint() {
    let area = Rect::new(2, 2, 196, 44);
    let mut term = terminal_view::Term::new(area.width, area.height);
    term.feed(&long_output(6_000), false);
    let mut buffer = ratatui::buffer::Buffer::empty(Rect::new(0, 0, SCREEN.0, SCREEN.1));
    for back in [0, 40, 2_500, 4_950] {
        let times = timed(200, || { std::hint::black_box(terminal_view::paint(&mut term, back, &mut buffer, area)); });
        println!("[pane_paint] historial −{back:<5}: {}", summary(times));
    }
    // Where a paint spends its time: reading the screen's cells alone.
    let screen = term.parser.screen();
    let read = timed(200, || {
        for row in 0..area.height {
            for col in 0..area.width {
                std::hint::black_box(screen.cell(row, col));
            }
        }
    });
    println!("[pane_paint] solo leer las celdas   : {}", summary(read));
}
