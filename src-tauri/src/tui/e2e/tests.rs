use super::super::observer::{start, Session};
use super::super::guard::Guard;
use super::super::*;
use crate::model::{Agent, Kind};
use crate::observer::api::{HostFacts, HostStatus};
use crate::observer::cli::label;
use crate::observer::data_root::DataRoot;
use crate::observer::mirror::Status;
use crate::observer::server::serve;
use crate::observer::startup::LaunchResult;
use crate::store::EventStore;
use crate::usage::{ClaudeUsageState, ClaudeUsageStatus, PlanUsage, UsageStore, UsageWindow};
use ratatui::backend::TestBackend;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

struct Temp(std::path::PathBuf);
impl Drop for Temp {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

/// A failed assertion must not leave `serve` running: `thread::scope` would wait for it forever.
struct StopOnDrop<'a>(&'a AtomicBool);
impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) { self.0.store(true, Ordering::SeqCst); }
}

fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let started = Instant::now();
    while !ready() {
        assert!(started.elapsed() < Duration::from_secs(10), "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn ev(session: &str, kind: Kind, ts: u64) -> AgentEvent {
    AgentEvent::new(Agent::Claude, session, ts, kind)
}

/// Two sessions (one finishes a turn with a tool, one fails) and a sub-agent of the first.
fn seed(store: &EventStore, now: u64) {
    let mut prompt = ev("main", Kind::Prompt, now - 60_000);
    prompt.model = Some("claude-sonnet-4".into());
    prompt.project = Some(r"C:\work\alpha".into());
    let mut start = ev("main", Kind::ToolStart, now - 50_000);
    (start.tool, start.detail, start.call_id) = (Some("Bash".into()), Some("cargo test".into()), Some("c1".into()));
    let mut end = ev("main", Kind::ToolEnd, now - 40_000);
    (end.tool, end.call_id) = (Some("Bash".into()), Some("c1".into()));
    let mut said = ev("main", Kind::Message, now - 35_000);
    said.text = Some("Las pruebas pasan [31mtodas[0m.".into());
    let done = ev("main", Kind::TurnEnd, now - 30_000);
    let mut broken = ev("broken", Kind::Prompt, now - 120_000);
    broken.project = Some(r"C:\work\beta".into());
    let mut error = ev("broken", Kind::Error, now - 110_000);
    error.detail = Some("fallo de compilación".into());
    let mut sub = ev("helper", Kind::Prompt, now - 20_000);
    sub.project = Some(r"C:\work\alpha".into());
    sub.parent_session_id = Some("main".into());
    for e in [broken, error, prompt, start, end, said, done, sub] {
        store.push(e);
    }
}

fn window(label: &str, mins: u64, percent: f64, now: u64) -> UsageWindow {
    UsageWindow { label: label.into(), used_percent: percent, window_mins: Some(mins), resets_at: Some(now + 90 * 60_000) }
}

/// The screen as the loop draws it: HUD from the session, panels from the board, the radar and the quota panel as tall
/// as what they show (the loop measures them right before each frame, `sync_fit`).
fn draw(session: &Session, board: &mut Board, w: u16, h: u16) -> String {
    board.sync(Some(session.mirror(board.key())), crate::collector::now_ms());
    let hud = session.hud();
    let mut state = State::default();
    crate::tui::sync_fit(&mut state, ratatui::layout::Rect::new(0, 0, w, h), board.content(), Some(&hud.quota));
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|f| render_board_with(f, &state, Some(&hud), board.content(), &Picker::default())).unwrap();
    let buf = terminal.backend().buffer();
    (0..h).map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>()).collect::<Vec<_>>().join("\n")
}

#[test]
fn the_terminal_shows_a_live_observer_then_says_so_when_it_goes_away() {
    let timings = Instant::now();
    let temp = Temp(std::env::temp_dir().join(format!("aether-tui-e2e-{}", uuid::Uuid::new_v4())));
    std::fs::create_dir_all(&temp.0).unwrap();
    let root = DataRoot::new(temp.0.clone()).unwrap();
    let now = crate::collector::now_ms();
    let (remote, usage, stop) = (EventStore::new(64), UsageStore::new(), AtomicBool::new(false));
    seed(&remote, now);
    usage.set(PlanUsage {
        agent: Agent::Claude,
        plan: None,
        windows: vec![window("5 hours", 300, 42.0, now), window("Weekly", 10_080, 17.0, now)],
        updated_ms: now,
        source: "test".into(),
    });
    let claude = ClaudeUsageStatus { state: ClaudeUsageState::Available, last_received_ms: Some(now), oauth: None };
    std::thread::scope(|s| {
        let server = s.spawn(|| serve(&label(&root), Duration::from_secs(3), &remote, &usage, || HostFacts { status: HostStatus { capture_enabled: true }, claude: Some(claude.clone()), write_failures: None, feed: None, away: None, agy: None }, &stop));
        let _guard = StopOnDrop(&stop);
        // The first usage query is immediate and the next is 10 s away: start the session only once the server listens.
        let slot: std::sync::Arc<std::sync::Mutex<Option<crate::observer::mirror::Report>>> = Default::default();
        let gate = crate::observer::startup::start_mirror(&root, crate::observer::event_sink(Arc::new(EventStore::new(8)), Arc::new(|_| {})), Arc::new(EventStore::new(8)), slot.clone(), Arc::new(|| {}), Arc::new(|| {}));
        wait_until("the server to answer", || slot.lock().unwrap().is_some_and(|r| matches!(r.status, Status::Live { .. })));
        gate.join().unwrap();

        let mut session = start(&root, |_| LaunchResult::AlreadyRunning);
        let mut board = Board::default();
        wait_until("events and usage", || {
            board.sync(Some(session.mirror(board.key())), crate::collector::now_ms());
            board.content().is_some_and(|c| c.radar.len() == 5) && session.hud().segments.len() > 1 && session.hud().segments[0].contains("58%")
        });
        let live = timings.elapsed();

        for (w, h) in [(120, 40), (80, 40)] {
            let text = draw(&session, &mut board, w, h);
            let rows: Vec<&str> = text.lines().collect();
            // A live observer is not named: the bar counts the two sessions, flags the one with an error and reads «en línea».
            assert!(rows[0].starts_with(" ✦ AETHER │ 2 sesiones   1 aviso ") && rows[0].contains("● en línea") && !rows[0].contains("Observador"), "{text}");
            // The quota panel (S23): Claude's two windows are batteries with what is left (42 % and 17 % used); Codex and
            // Antigravity have no reading and say so on one shared row. With the empty AETHER panel that is two «sin lectura» on screen.
            assert!(text.contains("Cuotas") && text.contains("✻ Claude") && text.contains("✦ AETHER") && !text.contains("Hilo"), "{text}");
            assert!(text.contains("5h") && text.contains("58%") && text.contains("Sem") && text.contains("83%"), "{text}");
            if w >= 100 {
                assert!(text.contains("58% restante") && text.contains("83% restante"), "the wide panel has a row per window\n{text}");
            }
            assert!(text.contains('█'), "{text}");
            assert_eq!(text.matches(SIN_LECTURA).count(), 2, "{text}");
            // Radar: the list. Both projects by name; the selected session of alpha rests and lists its sub-agent under it; the
            // session of beta ended in an error and says so on its row. States are still session_rows'.
            for line in ["alpha", "❯ ○ ✻ claude ", "└ subagente", "beta", "  ✕ ✻ claude", "con error"] {
                assert!(text.contains(line), "{line}\n{text}");
            }
            assert!(!text.contains("datos posiblemente incompletos"), "{text}");
            // The detail panel of the selected session: its header, its sub-agent counted, the command it ran and its last
            // message (S22), cleaned of the escape sequence it carried; no thread. The wide layout draws the four windows
            // (the message wraps inside its own); the stacked 80-column one (9 inner rows) draws one row per window.
            let windows: &[&str] = if w >= 100 {
                &["1  Subagentes", "1 corriendo", "2  Actividad", "ninguna abierta ahora", "3  Archivos", "sin archivos", "4  Mensaje", "hace <1 min", "Las pruebas pasan", "todas."]
            } else {
                &[" 1  Subagentes  1 corriendo", " 2  Actividad   cargo test", " 3  Archivos    sin archivos", " 4  Mensaje     hace <1 min · Las pruebas pasan todas."]
            };
            for line in ["✻ claude · claude-sonnet-4", "en reposo · hace <1 min"].iter().chain(windows) {
                assert!(text.contains(line), "{line}\n{text}");
            }
            // The facts are still the model's, for the «Sesión» sheet.
            let facts = ["agente: claude", "proyecto: alpha", "modelo: claude-sonnet-4", "estado: en reposo", "terminada: no", "herramientas abiertas: 0", "observación: en vivo", "motivo: turno completado"];
            let detail = &board.content().unwrap().detail;
            for fact in facts {
                assert!(detail.iter().any(|line| line.starts_with(fact)), "{fact}\n{detail:?}");
            }
        }

        // Moving the selection to the sub-agent follows the session: its own state and no message of its own.
        board.act(&Action::Move(keys::Dir::Down), crate::collector::now_ms());
        board.act(&Action::Move(keys::Dir::Up), crate::collector::now_ms());
        board.act(&Action::Move(keys::Dir::Down), crate::collector::now_ms());
        let text = draw(&session, &mut board, 120, 40);
        assert!(text.contains("❯   └ subagente ") && text.contains("  ○ ✻ claude "), "its session stays open and gives up the cursor\n{text}");
        assert!(text.contains("trabajando · hace <1 min") && !text.contains("Las pruebas pasan"), "{text}");
        assert!(text.contains("sin mensajes del agente") && text.contains("todavía") && !text.contains("Hilo"), "{text}");
        board.act(&Action::Move(keys::Dir::Up), crate::collector::now_ms());

        // The observer goes away: the terminal says so honestly and keeps what it had, flagged as possibly incomplete.
        let gone = Instant::now();
        stop.store(true, Ordering::SeqCst);
        assert!(server.join().unwrap().is_ok());
        // Two honest words, depending on who reached the stopped server first: when the mirror's own poll did, its
        // connection breaks («Conexión perdida»); when another client's connection was still being served as the stop was set (a
        // loaded machine), the server leaves before that poll and the poll finds nobody listening («Sin observador»). Either is
        // reported at once; «Conexión perdida» then lasts only until the next attempt (500 ms), so the frames are drawn inside
        // the wait, the moment the badge first stops claiming a live observer, and the words are checked as a sequence.
        let mut frames = Vec::new();
        wait_until("the HUD to stop claiming a live observer", || {
            board.sync(Some(session.mirror(board.key())), crate::collector::now_ms());
            if session.hud().word == "Observador conectado" || !board.content().is_some_and(|c| c.header.is_some()) {
                return false;
            }
            // 80×44: the stacked radar takes at most a quarter of what the quota band leaves of the body, and with the
            // incomplete-data row its list needs seven rows (at 80×40 the cap is six and the last row, beta's error, scrolls out).
            frames = [(120, 40), (80, 44)].map(|(w, h)| draw(&session, &mut board, w, h)).to_vec();
            true
        });
        let down = gone.elapsed();
        let words: Vec<&str> = frames.iter().map(|text| {
            let row = text.lines().next().unwrap();
            ["Conexión perdida", "Sin observador"].into_iter().find(|word| row.starts_with(&format!(" ✦ AETHER │  Observador  ✕ desconectado  {word}"))).unwrap_or_else(|| panic!("a lost observer is reported as such\n{text}"))
        }).collect();
        // The state only moves on (lost, then nobody listening), never back.
        assert!(words[0] == "Conexión perdida" || words[1] == "Sin observador", "{words:?}");
        for text in &frames {
            let rows: Vec<&str> = text.lines().collect();
            assert!(rows[2].contains("datos posiblemente incompletos"), "{text}");
            // Both projects fit the stacked 80-column radar too.
            let kept: &[&str] = &["alpha", "❯ ○ ✻ claude", "beta", "con error"];
            assert!(kept.iter().all(|line| text.contains(line)), "the last known rows stay\n{text}");
            assert!(text.contains("Cuotas") && text.contains("58%"), "the last quota stays\n{text}");
        }
        eprintln!("e2e timings: live after {live:?}, honest after the observer left {down:?}, total {:?}", timings.elapsed());

        // Shutdown: the real session is stopped (bounded, cleanly) BEFORE the terminal is restored.
        let log: Log = Default::default();
        let guard = Guard::enter_unhooked(Console(log.clone())).unwrap();
        let started = Instant::now();
        let exit = shutdown(Probe(session, log.clone()), guard, |_| Ok(()));
        assert!(matches!(exit, Exit::Quit));
        assert_eq!(log.lock().unwrap().as_slice(), ["stop:true", "restore"]);
        assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    });
    assert!(!root.memory_path().exists(), "the terminal never opens Memory");
    assert!(!root.as_path().join("observer.lock").exists(), "the terminal never takes the observer lock");
    drop(temp);
}

#[test]
fn agy_recent_transcript_reaches_the_rendered_tui() {
    let _port = crate::collector::port_lock();
    use crate::observer::headless::{Config, Headless};
    let temp = Temp(std::env::temp_dir().join(format!("aether-agy-e2e-{}", uuid::Uuid::new_v4())));
    std::fs::create_dir_all(&temp.0).unwrap();
    let root = DataRoot::new(temp.0.clone()).unwrap();
    let config: Config = crate::observer::headless::tests::config(&temp.0, true);
    let agy = &config.roots.agy[0];
    std::fs::write(agy.join("history.jsonl"), "{\"conversationId\":\"recent\",\"workspace\":\"C:\\\\synthetic\\\\alpha\"}\n").unwrap();
    let ts = (crate::collector::now_ms() - 30_000) / 1000 * 1000;
    let created = crate::assistant::fmt_utc(ts).replace(' ', "T");
    let transcript = agy.join("recent/.system_generated/logs/transcript.jsonl");
    std::fs::create_dir_all(transcript.parent().unwrap()).unwrap();
    std::fs::write(transcript, format!("{}\n", serde_json::json!({"step_index":0,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":created,"content":"synthetic response"}))).unwrap();
    let headless = Headless::start(&root, config).unwrap();
    let captured = headless.events().snapshot();
    assert_eq!(captured.len(), 3);
    assert!(captured.iter().all(|e| e.session_id == "agy:recent" && e.ts == ts));
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        let server = s.spawn(|| serve(&label(&root), Duration::from_secs(3), headless.events(), headless.usage(),
            || headless.status(), &stop));
        let _guard = StopOnDrop(&stop);
        let mut session = start(&root, |_| LaunchResult::AlreadyRunning);
        let mut board = Board::default();
        wait_until("captured AGY event to reach the terminal", || draw(&session, &mut board, 120, 40).contains("✦ agy"));
        let text = draw(&session, &mut board, 120, 40);
        assert!(text.contains("alpha") && text.contains("en reposo") && text.contains("synthetic response"), "{text}");
        assert!(session.stop());
        stop.store(true, Ordering::SeqCst);
        assert!(server.join().unwrap().is_ok());
    });
    headless.stop();
}

type Log = Arc<std::sync::Mutex<Vec<String>>>;

struct Console(Log);
impl guard::Term for Console {
    fn raw_on(&mut self) -> io::Result<()> { Ok(()) }
    fn alt_on(&mut self) -> io::Result<()> { Ok(()) }
    fn hide_cursor(&mut self) -> io::Result<()> { Ok(()) }
    fn mouse_on(&mut self) -> io::Result<()> { Ok(()) }
    fn mouse_off(&mut self) -> io::Result<()> { Ok(()) }
    fn show_cursor(&mut self) -> io::Result<()> { Ok(()) }
    fn alt_off(&mut self) -> io::Result<()> { Ok(()) }
    fn raw_off(&mut self) -> io::Result<()> { self.0.lock().unwrap().push("restore".into()); Ok(()) }
}

/// The real session, with its stop and the terminal restore logged in the order they happen.
struct Probe(Session, Log);
impl Stop for Probe {
    fn stop(&mut self) -> bool {
        let clean = self.0.stop();
        self.1.lock().unwrap().push(format!("stop:{clean}"));
        clean
    }
    fn hud(&self) -> Option<HudModel> { Some(self.0.hud()) }
}
