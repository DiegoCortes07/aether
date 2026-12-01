//! The first instruction against the real thing: a terminal host of its own, a real agent program started in it, and
//! the production delivery typing a task into it. Ignored by default: it starts an agent on this machine and spends
//! one short prompt of the user's own subscription.
//!
//! ```text
//! cargo build --bin aether-tui
//! AETHER_LIVE_AGENT=gentle-shell cargo test --lib -- --ignored --nocapture first_task_live
//! ```
//!
//! `AETHER_LIVE_AGENT` is `gentle-shell` (default), `claude` or `codex`; `AETHER_LIVE_CWD` is the folder the agent
//! starts in (default: a new empty one); `AETHER_LIVE_TASK` is the prompt (default: a one-word answer); `AETHER_LIVE_HOST_EXE` is a build of Radar that understands
//! `--terminal-host` (default: `target/debug/aether-tui.exe`, then `target/release`).
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::aether::{workspace, Aether, AetherEvent};
use crate::assistant::actions::Terminals;
use crate::assistant::{Assistant, AssistantError, Limits, Provider, ProviderReply};
use crate::monitor::Monitor;
use crate::persistence::{AutonomySettings, Memory};
use crate::store::EventStore;
use crate::terminal::client::{ClientConfig, TerminalClient};
use crate::terminal::protocol::{ExpectedOwner, LaunchOptions, ProgramInfo, SessionInfo, TermError};

struct NoModel;
impl Provider for NoModel {
    fn name(&self) -> &'static str { "agy" }
    fn model(&self) -> String { "none".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, _: &str, _: &std::sync::atomic::AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> { panic!("a delivery never calls the model") }
}

/// The real host, as the delivery sees it; every write is kept with the moment it happened.
struct Live { client: TerminalClient, writes: Mutex<Vec<(Duration, String)>>, born: Instant }
impl Terminals for Live {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> { self.client.list() }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> { self.client.programs() }
    fn write_guarded(&self, id: &str, bytes: &[u8], owner: &ExpectedOwner) -> Result<(), TermError> {
        let result = self.client.write_guarded(id, &crate::terminal::base64::encode(bytes), owner);
        self.writes.lock().unwrap().push((self.born.elapsed(), format!("{:?} -> {}", String::from_utf8_lossy(bytes), if result.is_ok() { "ok" } else { "refused" })));
        result
    }
    fn kill(&self, id: &str) -> Result<(), TermError> { self.client.kill(id) }
    fn tail(&self, id: &str, lines: usize) -> Result<Vec<String>, TermError> { self.client.tail(id, lines) }
    fn screen(&self, id: &str) -> Result<Vec<String>, TermError> { self.client.screen(id) }
    fn spawn(&self, program: &str, cwd: &str, title: &str) -> Result<String, TermError> { self.client.spawn(program, cwd, Some(title), 120, 30).map(|s| s.id) }
    fn spawn_launch(&self, program: &str, cwd: &str, title: &str, options: &LaunchOptions) -> Result<String, TermError> {
        self.client.spawn_launch(program, cwd, Some(title), None, options, 120, 30).map(|s| s.id)
    }
}

/// A deterministic delivery rig: the old screen is the lab's startup pane; following tails are the same
/// visible input sent either as one row or in two cursor-addressed writes. ConPTY's host tail is a transcript,
/// not the rendered pane in the report. The second form models the loss of row coordinates in `tail_lines`.
struct AgyRepaint {
    launch: SessionInfo,
    tails: Mutex<std::collections::VecDeque<Vec<String>>>,
    writes: Mutex<Vec<Vec<u8>>>,
}
impl Terminals for AgyRepaint {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> { Ok(vec![self.launch.clone()]) }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> { panic!("no discovery during delivery") }
    fn write_guarded(&self, id: &str, bytes: &[u8], owner: &ExpectedOwner) -> Result<(), TermError> {
        assert_eq!(id, self.launch.id);
        assert_eq!(Some(owner), crate::terminal::protocol::native_launch_owner(&self.launch).as_ref());
        self.writes.lock().unwrap().push(bytes.to_vec());
        Ok(())
    }
    fn kill(&self, _: &str) -> Result<(), TermError> { panic!("leave the agent running") }
    fn tail(&self, _: &str, _: usize) -> Result<Vec<String>, TermError> {
        let mut tails = self.tails.lock().unwrap();
        Ok(if tails.len() > 1 { tails.pop_front().unwrap() } else { tails[0].clone() })
    }
    fn spawn(&self, _: &str, _: &str, _: &str) -> Result<String, TermError> { panic!("the agent is already running") }
}

#[test]
fn agy_first_task_echo_survives_a_split_prompt_repaint_but_enter_never_answers_a_dialog() {
    use crate::terminal::protocol::{native_launch_owner, native_launch_run, tail_lines, PROGRAM_AGY};
    use super::first_task::{self, Delivery, Pace};

    // The E1 pane from Antigravity CLI 1.5.20, without the account line. Use a fixture-only path in the handoff.
    let task = r"Lee primero el handoff: C:\Users\lab\AppData\Local\agent-radar\aether/handoffs\35f11a.md";
    let banner = "      ▄▀▀▄        Antigravity CLI 1.5.20\n    ▀▀▀▀▀▀▀▀      Gemini 4 Hydrogen (Medium)\n   ▄▀▀    ▀▀▄     ~/Aether-dispatch-lab/repos/calc-worktrees/lab-e-nochange\n\n ┃ Introducing Gemini 4 Neon\n ┃ Our best balance of intelligence, cost, and latency. Get building today with Neon.\n ┃ esc to dismiss\n──────────────────────────────────────────────────────────────────────────────";
    let footer = "──────────────────────────────────────────────────────────────────────────────\n? for shortcuts                                    auto · Gemini 4 Hydrogen · medium";
    let tail = |input: &str| tail_lines(format!("{banner}\n{input}\n{footer}").as_bytes(), first_task::SCREEN_LINES);
    let before = tail("> Auto mode: edits & safe commands auto-approved (shift+tab to cycle)");
    let split = tail(&format!("> {}\x1b[9;15H{}", &task[..12], &task[12..]));
    let mut dialog = split.clone();
    dialog.extend(["Do you trust the files in this folder?".into(), "Press Enter to continue".into()]);
    let launch = SessionInfo {
        id: "lab-agy".into(), program: PROGRAM_AGY.into(), title: "E1".into(), cwd: "C:/lab".into(),
        linked_session_id: None, started_ms: 1, alive: true, exit_code: None, idle_ms: Some(5_000),
        agents: native_launch_run("lab-agy", PROGRAM_AGY, "C:/lab", 1).into_iter().collect(),
    };
    let assistant = Assistant::new(Arc::new(EventStore::new(10)), Arc::new(NoModel), None, Limits::default());
    let run = |tails| {
        let host = AgyRepaint { launch: launch.clone(), tails: Mutex::new(tails), writes: Mutex::default() };
        let owner = native_launch_owner(&launch).unwrap();
        let mut entered = 0;
        host.write_guarded(&launch.id, task.as_bytes(), &owner).unwrap();
        let result = first_task::submit(&host, &assistant, &launch.id, &launch, owner, task, &before, None, 1,
            Pace::of(Duration::from_millis(120)), &super::looks_like_question, &|| false, &mut || entered += 1);
        (result, entered, host.writes.into_inner().unwrap())
    };
    for (screen, after_settling, expected, report) in [
        (tail(&format!("> {task}")), None, Delivery::Sent, "Ya le pasé la tarea al agente nuevo (agy). Texto enviado a la terminal; aún no hay prueba de ejecución o trabajo completado."),
        (split.clone(), None, Delivery::Sent, "Ya le pasé la tarea al agente nuevo (agy). Texto enviado a la terminal; aún no hay prueba de ejecución o trabajo completado."),
        (split, Some(dialog), Delivery::Question, "Escribí la tarea en la terminal del agente nuevo (agy), pero ahora parece estar preguntándote algo y no pulsé Enter para no responderle por ti. Respóndele en su terminal y pulsa Enter para enviarla."),
    ] {
        let (result, entered, writes) = run(std::iter::once(screen.clone()).chain(after_settling).chain(std::iter::once(screen)).collect());
        assert_eq!(result, expected, "{}", result.report("agy"));
        assert_eq!(result.report("agy"), report);
        let sent = usize::from(expected == Delivery::Sent);
        assert_eq!(entered, sent);
        assert_eq!(writes, std::iter::once(task.as_bytes().to_vec()).chain((sent == 1).then(|| b"\r".to_vec())).collect::<Vec<_>>());
    }
}

fn host_exe() -> PathBuf {
    if let Ok(exe) = std::env::var("AETHER_LIVE_HOST_EXE") { return PathBuf::from(exe); }
    let target = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target");
    ["debug", "release"].iter().map(|profile| target.join(profile).join("aether-tui.exe")).find(|exe| exe.is_file())
        .expect("build the terminal client first (cargo build --bin aether-tui) or set AETHER_LIVE_HOST_EXE")
}

#[test]
#[ignore = "starts a real agent in a terminal host of its own and sends it one short prompt"]
fn a_real_agent_started_in_the_host_takes_its_first_task() {
    let program = std::env::var("AETHER_LIVE_AGENT").unwrap_or_else(|_| "gentle-shell".into());
    let scratch = std::env::temp_dir().join(format!("aether-first-task-live-{}", uuid::Uuid::new_v4()));
    let cwd = std::env::var("AETHER_LIVE_CWD").map(PathBuf::from).unwrap_or_else(|_| scratch.join("work"));
    std::fs::create_dir_all(scratch.join("host")).unwrap();
    std::fs::create_dir_all(&cwd).unwrap();

    let client = TerminalClient::new(ClientConfig { exe: host_exe(), base_dir: scratch.join("host"), host_env: vec![] }, Arc::new(|_| {}));
    let live = Arc::new(Live { client, writes: Mutex::new(vec![]), born: Instant::now() });
    let assistant = Arc::new(Assistant::new(Arc::new(EventStore::new(100)), Arc::new(NoModel) as Arc<dyn Provider>, None, Limits::default()));
    assistant.set_terminals(live.clone());
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    memory.set_settings(&AutonomySettings::default(), 1).unwrap();
    assistant.set_memory(memory.clone());
    let says: Arc<Mutex<Vec<(Duration, String)>>> = Arc::new(Mutex::new(vec![]));
    let (sink, born) = (says.clone(), live.born);
    let aether = Aether::with(assistant, Arc::new(Monitor::new(Arc::new(|_| {}))), Arc::new(move |e: &AetherEvent| {
        if let AetherEvent::Say { text, .. } = e { sink.lock().unwrap().push((born.elapsed(), text.clone())); }
    }), Arc::new(workspace::SystemRunner), Duration::from_secs(60));

    let hosted = live.spawn(&program, &cwd.to_string_lossy(), "live").expect("the host starts the program");
    // «login» is on the list of words a question to the user carries: the task's own echo must not hold Enter back.
    let task = std::env::var("AETHER_LIVE_TASK").unwrap_or_else(|_| "Responde solo con la palabra: login. No uses herramientas ni modifiques nada.".into());
    aether.deliver_later(hosted.clone(), task.clone(), false);

    let deadline = Instant::now() + Duration::from_secs(150);
    while says.lock().unwrap().is_empty() && Instant::now() < deadline { std::thread::sleep(Duration::from_millis(200)); }
    // Let the agent answer before the screen is read back.
    std::thread::sleep(Duration::from_secs(8));
    let screen = live.tail(&hosted, 60).unwrap_or_default();
    let rows: Vec<String> = memory.audit_list(20).into_iter().filter(|a| a.action_kind == "aether_task").map(|a| a.execution_status).collect();
    let _ = live.kill(&hosted);
    std::thread::sleep(Duration::from_millis(500));
    let _ = live.client.shutdown_host();

    println!("--- {program}: writes");
    for (at, write) in live.writes.lock().unwrap().iter() { println!("[{:>6} ms] {write}", at.as_millis()); }
    println!("--- says");
    for (at, text) in says.lock().unwrap().iter() { println!("[{:>6} ms] {text}", at.as_millis()); }
    println!("--- audit {rows:?}\n--- screen");
    for line in &screen { println!("  | {line}"); }
    // The host lets go of its folder a moment after it is told to stop.
    for _ in 0..50 {
        if std::fs::remove_dir_all(&scratch).is_ok() || !scratch.exists() { break; }
        std::thread::sleep(Duration::from_millis(100));
    }

    let says = says.lock().unwrap();
    let writes = live.writes.lock().unwrap();
    assert_eq!(writes.iter().filter(|(_, w)| w.contains("Responde solo") && w.ends_with("ok")).count(), 1, "the task is typed exactly once");
    assert!(says.iter().any(|(_, text)| text.starts_with("Ya le pasé la tarea")), "text and Enter went in: {says:?}");
    // A one-word answer can be over before the screen counts as working; Gentle Shell, the reported case, never is.
    if program == "gentle-shell" {
        assert!(says.iter().any(|(_, text)| text.contains("se puso a trabajar tras el envío")), "the agent took the task: {says:?}");
    }
    assert_eq!(rows, ["ok"]);
}
