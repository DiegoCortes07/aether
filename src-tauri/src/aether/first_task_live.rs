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
    fn spawn(&self, program: &str, cwd: &str, title: &str) -> Result<String, TermError> { self.client.spawn(program, cwd, Some(title), 120, 30).map(|s| s.id) }
    fn spawn_launch(&self, program: &str, cwd: &str, title: &str, options: &LaunchOptions) -> Result<String, TermError> {
        self.client.spawn_launch(program, cwd, Some(title), None, options, 120, 30).map(|s| s.id)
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
