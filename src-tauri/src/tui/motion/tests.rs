use super::*;
use crate::model::{Agent, AgentEvent, Kind};
use crate::tui::chat::{Engine, Panel};
use crate::tui::{radar::Coverage, render_board_chat, run_loop_hosted, scripted_quit, sync_fit, theme, Board, FeedKey, Mirror, Picker, State, PANE_TICK, TICK};
use crossterm::event::Event;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::Terminal;
use std::collections::VecDeque;
use std::io;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;

#[test]
fn a_frame_is_a_tenth_of_a_second_never_faster_than_the_cap() {
    assert_eq!(FRAME, Duration::from_millis(100));
    assert_eq!(1000 / FRAME_MS, 10, "10 fps");
    assert!(1000 / FRAME_MS <= MAX_FPS && MAX_FPS == 15, "never above the 15 fps maximum");
}

#[test]
fn the_phase_is_the_frame_the_elapsed_time_falls_in() {
    let ms = Duration::from_millis;
    assert_eq!([0, 99, 100, 199, 250, 1_000].map(|t| phase(ms(t))), [0, 0, 1, 1, 2, 10]);
    // The next frame starts at the next multiple of a frame, never now.
    assert_eq!([0, 30, 99, 100, 250].map(|t| until_next(ms(t))), [ms(100), ms(70), ms(1), ms(100), ms(50)]);
    assert_eq!(until_next(Duration::from_micros(99_600)), Duration::from_micros(400));
    assert_eq!([0, 1, 2, 3, 4, 5].map(spinner), ["◐", "◓", "◑", "◒", "◐", "◓"]);
}

#[test]
fn a_still_clock_has_no_phase_and_a_fake_one_follows_its_time() {
    assert_eq!((Clock::Still.phase(), Clock::Still.until_next()), (None, None));
    let (clock, at) = Clock::fake();
    assert_eq!((clock.phase(), clock.until_next()), (Some(0), Some(FRAME)));
    at.store(340, Ordering::SeqCst);
    assert_eq!((clock.phase(), clock.until_next()), (Some(3), Some(Duration::from_millis(60))));
    assert!(Clock::live().phase().is_some_and(|p| p < 10), "a live clock starts at its first frames");
}

const NOW: u64 = 10_000_000_000;

fn session(id: &str, kind: Kind, project: &str, now: u64) -> AgentEvent {
    let mut e = AgentEvent::new(Agent::Claude, id, now - 1_000, kind);
    e.project = Some(project.to_owned());
    e
}

/// Two working sessions, one resting and one running a tool, in one project (all on a short radar).
fn fleet(now: u64) -> Vec<AgentEvent> {
    let mut tool = session("t", Kind::ToolStart, "p", now);
    tool.tool = Some("Bash".into());
    tool.call_id = Some("c".into());
    vec![session("w1", Kind::Prompt, "p", now), session("w2", Kind::Prompt, "p", now), session("i", Kind::TurnEnd, "p", now), tool]
}

fn board_of(events: Vec<AgentEvent>, now: u64, motion: Clock) -> Board {
    let mut board = Board { motion, ..Board::default() };
    board.sync(Some(Mirror { key: [1, 0, 0], coverage: Coverage::Live, offset_min: 0, events: Some(events) }), now);
    board
}

/// `board` (and `panel`) drawn on a `w`×`h` screen as the loop draws them.
fn frame(terminal: &mut Terminal<TestBackend>, board: &Board, panel: Option<&Panel>) -> Buffer {
    let size = terminal.size().unwrap();
    let mut state = State::default();
    sync_fit(&mut state, Rect::new(0, 0, size.width, size.height), board.content(), None);
    terminal.draw(|f| render_board_chat(f, &state, None, board.content(), &Picker::default(), panel)).unwrap();
    terminal.backend().buffer().clone()
}

fn cells_with(buf: &Buffer, symbols: &[&str]) -> Vec<(u16, u16, ratatui::style::Color)> {
    let area = buf.area;
    (area.y..area.y + area.height).flat_map(|y| (area.x..area.x + area.width).map(move |x| (x, y))).filter(|&(x, y)| symbols.contains(&buf[(x, y)].symbol())).map(|(x, y)| (x, y, buf[(x, y)].fg)).collect()
}

#[test]
fn only_the_rows_of_working_sessions_turn_their_dot() {
    let mut board = board_of(fleet(NOW), NOW, Clock::Still);
    assert!(board.moving(), "a working session is on the radar");
    let mut terminal = Terminal::new(TestBackend::new(200, 40)).unwrap();
    // Still: the dot of a working session is the plain one of the legend.
    let still = frame(&mut terminal, &board, None);
    assert!(cells_with(&still, &SPINNER).is_empty());
    let dots = cells_with(&still, &["●"]);
    let text: String = (0..40).map(|y| (0..200).map(|x| still[(x, y)].symbol()).collect::<String>() + "\n").collect();
    assert_eq!(dots.len(), 2, "{dots:?}\n{text}");
    // Moving: the same two cells turn, in the colour of the working state; the tool and the resting rows keep theirs.
    assert!(board.set_phase(Some(1)));
    let moving = frame(&mut terminal, &board, None);
    let turning = cells_with(&moving, &SPINNER);
    assert_eq!(turning, dots.iter().map(|&(x, y, _)| (x, y, theme::EMERALD)).collect::<Vec<_>>());
    assert!(turning.iter().all(|&(x, y, _)| moving[(x, y)].symbol() == "◓"));
    assert_eq!(cells_with(&moving, &["⚙"]), cells_with(&still, &["⚙"]), "the row running a tool does not move");
    assert_eq!(cells_with(&moving, &["○"]), cells_with(&still, &["○"]), "the resting row does not move");
    assert!(!board.set_phase(Some(1)), "the same phase is no change");
    // A radar with no working session has nothing that moves.
    let idle = board_of(vec![session("i", Kind::TurnEnd, "p-idle", NOW)], NOW, Clock::Still);
    assert!(!idle.moving());
}

/// An engine whose turn runs until it is cancelled.
struct Held {
    gate: Mutex<Receiver<()>>,
    open: Sender<()>,
}

impl Engine for Held {
    fn say(&self, _: &str, _: Option<&str>) -> Result<(), String> {
        let _ = self.gate.lock().unwrap().recv();
        Ok(())
    }
    fn cancel(&self) {
        let _ = self.open.send(());
    }
}

fn running_panel() -> (Panel, Sender<crate::aether::AetherEvent>) {
    let (open, gate) = channel();
    let (tx, rx) = channel();
    let mut panel = Panel::new(std::sync::Arc::new(Held { gate: Mutex::new(gate), open }), rx);
    panel.submit("hola");
    assert!(panel.moving() && panel.activity().is_some(), "a running turn has a live row");
    (panel, tx)
}

#[test]
fn between_two_phases_only_the_animated_glyphs_are_redrawn() {
    // Two working sessions on the radar and a running turn in the chat: three glyphs move, nothing else.
    let mut board = board_of(fleet(NOW), NOW, Clock::Still);
    let (mut panel, _tx) = running_panel();
    let mut terminal = Terminal::new(TestBackend::new(200, 40)).unwrap();
    board.set_phase(Some(0));
    panel.set_frame(0);
    let before = frame(&mut terminal, &board, Some(&panel));
    board.set_phase(Some(1));
    panel.set_frame(1);
    let after = frame(&mut terminal, &board, Some(&panel));
    // What ratatui writes to the console for the second frame: the cells that differ from the first.
    let written = before.diff(&after);
    assert_eq!(written.len(), 3, "{:?}", written.iter().map(|(x, y, c)| (x, y, c.symbol())).collect::<Vec<_>>());
    let turned = written.iter().filter(|(x, y, cell)| cell.symbol() == "◓" && before[(*x, *y)].symbol() == "◐");
    assert_eq!(turned.count(), 2, "only the radar spinners turn");
    let &(x, y, star) = written.iter().find(|(_, _, cell)| cell.symbol() == "✦").expect("the live star");
    assert_eq!(before[(x, y)].symbol(), "✦");
    assert_eq!(before[(x, y)].fg, crate::tui::chat::ink(theme::LAVENDER));
    assert_ne!(star.fg, before[(x, y)].fg, "the star changes colour in place");
    panel.shutdown(Duration::from_secs(2));
}

#[test]
fn the_chat_spinner_turns_with_the_frames_of_the_clock() {
    let (mut panel, tx) = running_panel();
    // The spinner belongs to the current tool, one phase ahead of the radar.
    tx.send(crate::aether::AetherEvent::ToolStart { tool: "read_file".into(), summary: "notes.md".into() }).unwrap();
    assert!(panel.poll());
    let mut terminal = Terminal::new(TestBackend::new(200, 40)).unwrap();
    let board = Board::default();
    for (at, glyph) in [(0, "◓"), (1, "◑"), (2, "◒"), (3, "◐"), (4, "◓")] {
        panel.set_frame(at);
        let buf = frame(&mut terminal, &board, Some(&panel));
        let shown: Vec<String> = cells_with(&buf, &SPINNER).iter().map(|&(x, y, _)| buf[(x, y)].symbol().to_owned()).collect();
        assert_eq!(shown, [glyph], "frame {at}");
    }
    // A frame is one tenth of a second of the turn: its seconds follow (`Activity::secs`).
    panel.set_frame(653);
    assert_eq!(panel.activity().map(|a| a.secs), Some(65));
    panel.shutdown(Duration::from_secs(2));
}

/// One step of a loop test: where the clock is when the loop's wait ends, and what the wait returns.
type Step = (Option<u64>, Option<Event>);

/// Runs the loop over `board` and `panel`, one step per wait for input: the waits the loop asked for and how many
/// frames it drew.
fn run(board: Board, panel: Option<Panel>, at: Option<Arc<AtomicU64>>, steps: Vec<Step>) -> (Vec<Duration>, usize) {
    let mut terminal = Terminal::new(TestBackend::new(200, 40)).unwrap();
    let mut steps: VecDeque<Step> = steps.into();
    let mut waits = Vec::new();
    let mut draws = 0;
    let next_event = |wait: Duration| -> io::Result<Option<Event>> {
        waits.push(wait);
        let (clock, event) = steps.pop_front().unwrap_or((None, Some(scripted_quit())));
        if let (Some(ms), Some(at)) = (clock, at.as_ref()) {
            at.store(ms, Ordering::SeqCst);
        }
        Ok(event)
    };
    let mirror = |_: Option<&FeedKey>| -> Option<Mirror> { None };
    run_loop_hosted(&mut terminal, next_event, || None, mirror, panel, || {}, || draws += 1, board, crate::terminal::client::ClientConfig::for_app()).unwrap();
    (waits, draws)
}

#[test]
fn with_nothing_that_moves_the_loop_waits_for_its_tick_as_before() {
    let now = crate::collector::now_ms();
    let quit = (None, Some(scripted_quit()));
    // A resting radar on a moving clock: the wait is the tick's, and the clock's frames draw nothing.
    let (clock, at) = Clock::fake();
    let resting = board_of(vec![session("i", Kind::TurnEnd, "p-idle", now)], now, clock);
    let (waits, draws) = run(resting, None, Some(at), vec![(Some(500), None), quit.clone()]);
    assert!(waits[0] > FRAME && waits[0] <= TICK, "{waits:?}");
    assert_eq!(draws, 1, "the first frame only");
    // A working session with a still clock (what the other loop tests run with): the tick's wait too.
    let still = board_of(fleet(now), now, Clock::Still);
    let (waits, draws) = run(still, None, None, vec![(None, None), quit]);
    assert!(waits[0] > FRAME && waits[0] <= TICK, "{waits:?}");
    assert_eq!(draws, 1);
    assert!(PANE_TICK < FRAME, "an attached pane already wakes the loop more often than a frame");
}

#[test]
fn a_working_session_wakes_the_loop_at_each_frame_and_draws_only_a_new_phase() {
    let now = crate::collector::now_ms();
    let (clock, at) = Clock::fake();
    at.store(30, Ordering::SeqCst);
    let board = board_of(fleet(now), now, clock);
    let (waits, draws) = run(
        board,
        None,
        Some(at),
        vec![
            // The wait ends with the clock still in frame 0: nothing to draw.
            (None, None),
            // The next one ends in frame 1: one frame.
            (Some(100), None),
            // The clock jumps two frames meanwhile: one frame, not two.
            (Some(310), None),
            (None, Some(scripted_quit())),
        ],
    );
    assert!(waits[0] <= Duration::from_millis(70) && waits[1] <= Duration::from_millis(70), "capped at the start of frame 1: {waits:?}");
    assert!(waits[2] <= FRAME && waits[3] <= Duration::from_millis(90), "{waits:?}");
    assert_eq!(draws, 1 + 2, "the first frame, then frames 1 and 3");
}

#[test]
fn mission_latency_shows_turn_progress_between_animation_frames_without_redrawing_empty_polls() {
    let (clock, at) = Clock::fake();
    let board = Board { motion: clock, ..Board::default() };
    let (panel, tx) = running_panel();
    tx.send(crate::aether::AetherEvent::ToolStart {
        tool: "dispatch_mission".into(), summary: "Preparing worktree".into(),
    }).unwrap();
    let (waits, draws) = run(board, Some(panel), Some(at), vec![(Some(25), None), (Some(50), None)]);
    assert!(waits.iter().all(|wait| *wait <= Duration::from_millis(25)), "{waits:?}");
    assert_eq!(draws, 2, "initial frame and the tool update, but no empty redraw");
}

#[test]
fn a_running_turn_wakes_the_loop_for_its_frames() {
    let (clock, at) = Clock::fake();
    at.store(40, Ordering::SeqCst);
    let board = Board { motion: clock, ..Board::default() };
    let (panel, _tx) = running_panel();
    let (waits, draws) = run(board, Some(panel), Some(at), vec![(Some(100), None), (None, Some(scripted_quit()))]);
    assert!(waits[0] <= Duration::from_millis(60), "{waits:?}");
    assert!(draws >= 2, "the frame of phase 1 was drawn: {draws}");
}

// ---- the moons of «Riel · Órbita» keep their way ----------------------------------------------------------------------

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

/// The session `s` of project `p` doing `kind` at `ts`.
fn step_of(kind: Kind, ts: u64) -> AgentEvent {
    let mut event = AgentEvent::new(Agent::Claude, "s", ts, kind);
    event.project = Some("p".to_owned());
    if kind == Kind::ToolStart {
        event.tool = Some("Bash".into());
        event.call_id = Some("c".into());
    }
    event
}

/// The orbit of the right column as `board` draws it now.
fn orbit_of(board: &Board) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(28, 14)).unwrap();
    terminal.draw(|f| crate::tui::render_right(f, f.area(), &crate::tui::quota::Quota::empty(), board.content().unwrap(), None)).unwrap();
    terminal.backend().buffer().clone()
}

/// A session that runs a tool is at work: with the rail its moon goes round, so the loop keeps waking for the frames.
/// The classic screen draws no orbit and has nothing that moves for it.
#[test]
fn with_the_rail_a_session_running_a_tool_keeps_the_frames_coming_for_its_moon() {
    let events = || vec![step_of(Kind::Prompt, NOW - 2_000), step_of(Kind::ToolStart, NOW - 1_000)];
    assert!(!board_of(events(), NOW, Clock::Still).moving(), "classic: the row of a tool does not move");
    let _rail = Rail::on();
    assert!(board_of(events(), NOW, Clock::Still).moving(), "rail: its moon goes round");
}

/// The moon of a session never goes back to a starting place: when its agent starts a tool it is where it was, and
/// when its agent stops it rests where it stopped, and stays there.
#[test]
fn the_moon_of_a_session_keeps_its_place_when_it_starts_a_tool_and_rests_where_it_stopped() {
    let _rail = Rail::on();
    let mirror = |key: u64, events: Vec<AgentEvent>| Some(Mirror { key: [key, 0, 0], coverage: Coverage::Live, offset_min: 0, events: Some(events) });
    let (prompt, tool, end) = (step_of(Kind::Prompt, NOW - 3_000), step_of(Kind::ToolStart, NOW - 2_000), step_of(Kind::TurnEnd, NOW - 1_000));
    let (clock, at) = Clock::fake();
    let mut board = board_of(vec![prompt.clone()], NOW, clock);
    // It works for 20 s.
    at.store(20_000, Ordering::SeqCst);
    board.set_phase(board.motion.phase());
    let working = orbit_of(&board);
    board.sync(mirror(2, vec![prompt.clone(), tool.clone()]), NOW);
    assert_eq!(orbit_of(&board), working, "it starts a tool: its moon is where it was");
    // It stops: the moon rests there, not at the place of a session that never worked, and time does not move it.
    board.sync(mirror(3, vec![prompt, tool, end.clone()]), NOW);
    let stopped = orbit_of(&board);
    let (clock, _at) = Clock::fake();
    assert_ne!(stopped, orbit_of(&board_of(vec![end], NOW, clock)), "it rests where it stopped");
    at.store(60_000, Ordering::SeqCst);
    board.set_phase(board.motion.phase());
    assert_eq!(orbit_of(&board), stopped, "a resting moon is still");
}
