//! A message to a running agent against the real thing: a terminal host of its own, a real agent program started in
//! it, and the production `term_write` run typing a message into it. Ignored by default: it starts an agent on this
//! machine and spends one short prompt of the user's own subscription.
//!
//! ```text
//! cargo build --bin aether-tui
//! AETHER_LIVE_AGENT=claude AETHER_LIVE_CWD=<a folder the agent already trusts> cargo test --lib -- --ignored --nocapture message_live
//! ```
//!
//! `AETHER_LIVE_AGENT` is `claude` (default), `codex`, `gentle-shell` or `agy`; `AETHER_LIVE_CWD` is the folder the
//! agent starts in (default: a new empty one, where most agents first ask whether the folder is trusted and the run
//! stops there); `AETHER_LIVE_ATTACHED=1` keeps a client attached to the terminal, as an open terminal screen does;
//! `AETHER_LIVE_HOST_EXE` is a build of Radar that understands `--terminal-host` (default:
//! `target/debug/aether-tui.exe`, then `target/release`).
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::{run, targets, Plan, Terminals};
use crate::terminal::client::{ClientConfig, TerminalClient};
use crate::terminal::protocol::{ExpectedOwner, ProgramInfo, SessionInfo, TermError};

/// The real host, as the run sees it; every write is kept with the moment it happened.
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
}

fn host_exe() -> PathBuf {
    if let Ok(exe) = std::env::var("AETHER_LIVE_HOST_EXE") { return PathBuf::from(exe); }
    let target = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target");
    ["debug", "release"].iter().map(|profile| target.join(profile).join("aether-tui.exe")).find(|exe| exe.is_file())
        .expect("build the terminal client first (cargo build --bin aether-tui) or set AETHER_LIVE_HOST_EXE")
}

/// The sum the agent is asked for: its digits are nowhere in the message, so they show only in an answer.
const ANSWER: &str = "8051";

#[test]
#[ignore = "starts a real agent in a terminal host of its own and sends it one short prompt"]
fn a_real_running_agent_takes_a_message_and_answers_it() {
    let program = std::env::var("AETHER_LIVE_AGENT").unwrap_or_else(|_| "claude".into());
    let attached = std::env::var("AETHER_LIVE_ATTACHED").is_ok_and(|v| v == "1");
    let scratch = std::env::temp_dir().join(format!("aether-message-live-{}", uuid::Uuid::new_v4()));
    let cwd = std::env::var("AETHER_LIVE_CWD").map(PathBuf::from).unwrap_or_else(|_| scratch.join("work"));
    std::fs::create_dir_all(scratch.join("host")).unwrap();
    std::fs::create_dir_all(&cwd).unwrap();

    let client = TerminalClient::new(ClientConfig { exe: host_exe(), base_dir: scratch.join("host"), host_env: vec![] }, Arc::new(|_| {}));
    let live = Live { client, writes: Mutex::new(vec![]), born: Instant::now() };
    let hosted = live.spawn(&program, &cwd.to_string_lossy(), "live").expect("the host starts the program");
    if attached { live.client.attach(&hosted).expect("a client attaches, as an open terminal screen does"); }

    // The agent is up once it drew something and then stayed quiet. Gentle Shell is quiet for seconds while it still
    // starts, and says in its own words when its input takes text.
    let idle = || live.list().ok().and_then(|list| list.into_iter().find(|s| s.id == hosted)).and_then(|s| s.idle_ms);
    let says_ready = program != crate::terminal::protocol::PROGRAM_GENTLE_SHELL;
    let drawn = || live.tail(&hosted, crate::terminal::protocol::MAX_TAIL_LINES).is_ok_and(|tail| tail.iter().any(|line| {
        if says_ready { !line.trim().is_empty() } else { super::echo::squeeze(line).contains("waitingforinput") }
    }));
    let ready_by = Instant::now() + Duration::from_secs(120);
    while Instant::now() < ready_by && !(drawn() && idle().is_some_and(|ms| ms >= 3_000)) { std::thread::sleep(Duration::from_millis(250)); }
    let before = live.tail(&hosted, 60).unwrap_or_default();
    // Enter answers a question: a screen that asks one (is this folder trusted, update now) gets no message at all.
    if let Some(question) = before.iter().find(|line| ["trust", "confía", "update now", "(y/n)", "press enter"].iter().any(|k| line.to_lowercase().contains(k))) {
        let _ = live.kill(&hosted);
        std::thread::sleep(Duration::from_millis(500));
        let _ = live.client.shutdown_host();
        panic!("the agent is asking something, so nothing was typed (start it in a folder it already trusts, AETHER_LIVE_CWD): {question}");
    }

    let owner = targets(&live.list().unwrap()).into_iter().find(|t| t.hosted_id == hosted).and_then(|t| t.owner).expect("the terminal has an owner to write to");
    let text = "Responde solo con el número que resulta de sumar siete mil con mil cincuenta y uno, en cifras. No uses herramientas ni modifiques nada.";
    let sent_at = live.born.elapsed();
    let result = run(&Plan::Write { hosted_id: hosted.clone(), owner, text: text.into() }, &live, &[], super::echo::Pace::MESSAGE).map(|done| done.message);

    let answer_by = Instant::now() + Duration::from_secs(60);
    let answered = || live.tail(&hosted, 60).is_ok_and(|tail| tail.iter().any(|line| line.contains(ANSWER)));
    while Instant::now() < answer_by && !answered() { std::thread::sleep(Duration::from_millis(500)); }
    let took = answered();
    let screen = live.tail(&hosted, 60).unwrap_or_default();
    let _ = live.kill(&hosted);
    std::thread::sleep(Duration::from_millis(500));
    let _ = live.client.shutdown_host();

    println!("--- {program} (attached: {attached}): screen before the message");
    for line in before.iter().filter(|line| !line.trim().is_empty()) { println!("  | {line}"); }
    println!("--- run at {} ms -> {result:?}\n--- writes", sent_at.as_millis());
    for (at, write) in live.writes.lock().unwrap().iter() { println!("[{:>6} ms] {write}", at.as_millis()); }
    println!("--- screen after");
    for line in screen.iter().filter(|line| !line.trim().is_empty()) { println!("  | {line}"); }
    // The host lets go of its folder a moment after it is told to stop.
    for _ in 0..50 {
        if std::fs::remove_dir_all(&scratch).is_ok() || !scratch.exists() { break; }
        std::thread::sleep(Duration::from_millis(100));
    }

    assert_eq!(result.as_deref(), Ok("Mensaje enviado."));
    assert!(took, "the agent answered {ANSWER}: the message was sent, not left typed in its input");
}
