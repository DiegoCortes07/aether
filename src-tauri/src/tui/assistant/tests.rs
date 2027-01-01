use super::*;
use crate::assistant::{AssistantError, ProviderReply};
use crate::model::{Agent, AgentEvent, Kind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::collections::VecDeque;

/// Answers with the next canned reply (the last one repeats) and remembers every prompt.
struct Seq { replies: Mutex<VecDeque<String>>, prompts: Arc<Mutex<Vec<String>>> }
impl Provider for Seq {
    fn name(&self) -> &'static str { "agy" }
    fn model(&self) -> String { "seq".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, prompt: &str, _: &AtomicBool, _: &assistant::Limits) -> Result<ProviderReply, AssistantError> {
        self.prompts.lock().unwrap().push(prompt.to_owned());
        let mut q = self.replies.lock().unwrap();
        let r = if q.len() > 1 { q.pop_front().unwrap() } else { q.front().cloned().unwrap_or_default() };
        Ok(ProviderReply { response: r, model: "seq".into(), usage: None })
    }
}

struct Fixture {
    dir: std::path::PathBuf,
    prompts: Arc<Mutex<Vec<String>>>,
    key_reads: Arc<AtomicUsize>,
}
impl Drop for Fixture { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.dir); } }

fn fixture(tag: &str) -> Fixture {
    let dir = std::env::temp_dir().join(format!("agent-radar-tui-assistant-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    Fixture { dir, prompts: Arc::default(), key_reads: Arc::default() }
}

impl Fixture {
    fn db(&self) -> std::path::PathBuf { self.dir.join(crate::persistence::DB_FILE) }
    fn create_db(&self) { drop(Memory::open(&self.db()).unwrap()); }
    fn providers(&self, replies: &[&str]) -> Providers {
        let reads = self.key_reads.clone();
        Providers {
            primary: Arc::new(Seq { replies: Mutex::new(replies.iter().map(|s| s.to_string()).collect()), prompts: self.prompts.clone() }),
            fallback: None, limits: assistant::Limits::default(),
            key_reader: Arc::new(move || { reads.fetch_add(1, Ordering::SeqCst); None }),
        }
    }
}

fn parts() -> Parts {
    let store = Arc::new(EventStore::new(8));
    let mut e = AgentEvent::new(Agent::Claude, "s1", crate::collector::now_ms(), Kind::Prompt);
    e.project = Some(if cfg!(windows) { "C:/w/Alpha" } else { "/w/Alpha" }.into());
    store.push(e);
    Parts { store, usage: Arc::new(Vec::new), claude: Arc::new(ClaudeUsageStatus::default) }
}

#[test]
fn an_existing_database_builds_a_chat_bound_to_its_own_conversation() {
    let f = fixture("builds");
    f.create_db();
    let legacy = Memory::open(&f.db()).unwrap();
    legacy.aether_add_turn("user", "de la conversación antigua", 1).unwrap();
    let chat = assemble(&f.db(), parts(), || f.providers(&[r#"{"say":"Hola desde la TUI."}"#])).ok().expect("builds over an existing database");

    assert_eq!(f.key_reads.load(Ordering::SeqCst), 0, "assembling never reads the DeepSeek key");
    assert_eq!(chat.backend.aether.say("hola").unwrap().reply, "Hola desde la TUI.");
    assert!(f.key_reads.load(Ordering::SeqCst) > 0, "a turn reads it through the injected reader, on the request");
    let memory = chat.backend.assistant.memory().unwrap();
    let rows: Vec<(String, String)> = memory.conversation_turns(CONVERSATION, 10).into_iter().map(|t| (t.role, t.text)).collect();
    assert_eq!(rows, [("user", "hola"), ("aether", "Hola desde la TUI.")].map(|(a, b)| (a.to_owned(), b.to_owned())));
    assert_eq!(legacy.aether_turns(10).len(), 1, "the legacy conversation, read by another connection, is untouched");

    let events: Vec<AetherEvent> = chat.events.try_iter().collect();
    assert!(events.iter().any(|e| matches!(e, AetherEvent::Say { text, is_final: true } if text == "Hola desde la TUI.")), "{events:?}");
    chat.backend.aether.forget();
    assert!(memory.conversation_turns(CONVERSATION, 10).is_empty());
    assert_eq!(legacy.aether_turns(10).len(), 1, "forget from the TUI clears only its conversation");
    assert!(chat.events.try_iter().any(|e| e == AetherEvent::Cleared));
}

#[test]
fn without_a_database_the_chat_is_unavailable_and_nothing_is_created() {
    let f = fixture("absent");
    let mut built = false;
    let out = assemble(&f.db(), parts(), || { built = true; f.providers(&[]) });
    assert_eq!(out.err(), Some(UNAVAILABLE));
    assert!(!built, "no provider is even constructed");
    assert!(!f.db().exists(), "the database file was not created");
    assert_eq!(std::fs::read_dir(&f.dir).unwrap().count(), 0, "nothing else was created next to it");

    // A missing folder stays missing too.
    let absent_dir = f.dir.join("never-made");
    let root = DataRoot::new(absent_dir.clone()).unwrap();
    assert_eq!(open(&root, parts()).err(), Some(UNAVAILABLE));
    assert!(!absent_dir.exists());
    assert!(UNAVAILABLE.starts_with("Chat no disponible"));
}

#[test]
fn an_action_the_model_asks_for_is_refused_because_this_client_hosts_no_terminal() {
    let f = fixture("refusal");
    f.create_db();
    let on = crate::persistence::AutonomySettings { enabled: true, auto_message: true, ..Default::default() };
    Memory::open(&f.db()).unwrap().set_settings(&on, 1).unwrap();
    let call = r#"{"say":"","calls":[{"tool":"message_agent","args":{"target":"t-gs1","text":"ls"}}]}"#;
    let chat = assemble_with(&f.db(), parts(), || f.providers(&[call, r#"{"say":"No pude."}"#]), Arc::new(offline(|_| None))).ok().unwrap();
    chat.backend.aether.say("escribe ls en la terminal").unwrap();
    let refused: Vec<String> = chat.events.try_iter().filter_map(|e| match e {
        AetherEvent::Tool { ok: false, summary, .. } => Some(summary),
        _ => None,
    }).collect();
    assert!(!refused.is_empty(), "the action did not run: {refused:?}");
    let terminals = chat.backend.assistant.terminals().expect("the assembly wires the program detection");
    assert!(terminals.list().unwrap().is_empty(), "this client hosts no terminal, so there is no target to write to");
}

/// A `PATH` of one folder holding empty files named like the executables (runnable ones, where that matters).
fn path_with(files: &[&str]) -> (Fixture, HostTerminals) {
    let f = fixture("path");
    for name in files { make_runnable(&f.dir.join(name)); }
    let path = f.dir.to_string_lossy().into_owned();
    let terminals = offline(move |key| (key == "PATH").then(|| path.clone()));
    (f, terminals)
}

/// An empty file at `path` the host would start.
fn make_runnable(path: &std::path::Path) {
    std::fs::write(path, b"").unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
}

/// The file a program has on this platform's `PATH`: `claude.exe` and `agy.exe`, an npm `.cmd` shim for `codex` and
/// `opencode` on Windows, the bare name elsewhere.
fn shims(programs: &[&str]) -> Vec<String> {
    programs.iter().map(|p| match (cfg!(windows), *p) {
        (true, "claude" | "agy") => format!("{p}.exe"),
        (true, "codex" | "opencode") => format!("{p}.cmd"),
        _ => p.to_string(),
    }).collect()
}

/// `path_with` over the programs themselves.
fn path_with_programs(programs: &[&str]) -> (Fixture, HostTerminals) {
    path_with(&shims(programs).iter().map(String::as_str).collect::<Vec<_>>())
}

fn availability(terminals: &HostTerminals) -> Vec<(String, bool)> {
    terminals.programs().unwrap().into_iter().filter(|p| p.id != "shell").map(|p| (p.id, p.available)).collect()
}

#[test]
fn the_programs_found_on_the_path_are_the_ones_reported_available() {
    let (_none, empty) = path_with(&[]);
    assert!(availability(&empty).iter().all(|(_, available)| !available), "nothing installed, nothing available");
    let (_all, some) = path_with_programs(&["claude", "codex", "agy", "opencode"]);
    let found = availability(&some);
    for id in ["claude", "codex", "agy", "opencode"] {
        assert!(found.contains(&(id.to_owned(), true)), "{id} is on the PATH: {found:?}");
    }
    assert!(found.contains(&("gentle-shell".to_owned(), false)), "gentle-shell lives under LOCALAPPDATA (the user's home, on Linux), which this env does not have: {found:?}");
    let (_wrong, odd) = path_with(&["claude.cmd", "codex.ps1", "claude-code.exe"]);
    assert!(availability(&odd).iter().all(|(_, available)| !available), "only the fixed executable names count");
}

#[test]
fn gentle_shell_is_available_when_its_launcher_is_installed() {
    let f = fixture("gentle");
    #[cfg(windows)]
    let (variable, launcher) = ("LOCALAPPDATA", f.dir.join("gentle-shell").join("bin").join("gentle-shell.cmd"));
    #[cfg(unix)]
    let (variable, launcher) = ("HOME", f.dir.join(".local").join("bin").join("gentle-shell"));
    std::fs::create_dir_all(launcher.parent().unwrap()).unwrap();
    make_runnable(&launcher);
    let local = f.dir.to_string_lossy().into_owned();
    let terminals = offline(move |key| (key == variable).then(|| local.clone()));
    assert!(availability(&terminals).contains(&("gentle-shell".to_owned(), true)));
}

/// A host link that records what it is asked and answers from a script; no process is ever started.
#[derive(Default)]
struct FakeLink {
    running: bool,
    probe_failed: Arc<AtomicBool>,
    spawn_fails: bool,
    list_fails: Arc<AtomicBool>,
    calls: Arc<Mutex<Vec<String>>>,
    sessions: Arc<Mutex<Vec<SessionInfo>>>,
}

impl FakeLink {
    fn note(&self, what: String) { self.calls.lock().unwrap().push(what); }
}

#[test]
fn observation_links_unique_native_origin_off_ui_thread() {
    let store = Arc::new(EventStore::new(10));
    let mut event = crate::model::AgentEvent::new(crate::model::Agent::Codex, "feed", 1100, crate::model::Kind::SessionStart);
    event.project = Some("C:/work/project".into());
    store.push(event);
    let mut session: SessionInfo = serde_json::from_value(serde_json::json!({
        "id":"native", "program":"codex", "title":"Codex", "cwd":"C:/work/project",
        "startedMs":1000, "alive":true
    })).unwrap();
    session.agents = vec![protocol::native_launch_run("native", "codex", &session.cwd, 1000).unwrap()];
    let (terminals, calls) = with_link(FakeLink { running: true, sessions: Arc::new(Mutex::new(vec![session])), ..Default::default() });
    let terminals = terminals.with_store(store);
    let list = terminals.list().unwrap();
    let owner = crate::assistant::actions::targets(&list)[0].owner.clone().unwrap();
    let actual = terminals.link.list().unwrap();
    assert!(protocol::accepts_owner(&actual[0], &owner), "returned owner must match the state changed by link");
    calls.lock().unwrap().clear();
    let observation = HostObservation::start(Arc::new(terminals), crate::persistence::Hidden::default());
    observation.rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
    assert_eq!(*calls.lock().unwrap(), ["list"]);
}

impl HostLink for FakeLink {
    fn link(&self, host: &str, session: &str) -> Result<(), TermError> {
        self.note(format!("link {host} {session}"));
        let mut sessions = self.sessions.lock().unwrap();
        let s = sessions.iter_mut().find(|s| s.id == host).ok_or_else(TermError::not_found)?;
        s.linked_session_id = Some(session.into());
        s.agents.clear();
        Ok(())
    }
    fn running(&self) -> bool { self.running && !self.probe_failed.load(Ordering::SeqCst) }
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> {
        self.note("list".into());
        if self.list_fails.load(Ordering::SeqCst) { return Err(TermError::unavailable()); }
        Ok(self.sessions.lock().unwrap().clone())
    }
    fn write_guarded(&self, id: &str, bytes: &[u8], owner: &ExpectedOwner) -> Result<(), TermError> {
        self.note(format!("write {id} {} {}", String::from_utf8_lossy(bytes), owner.session_id)); Ok(())
    }
    fn kill(&self, id: &str) -> Result<(), TermError> { self.note(format!("kill {id}")); Ok(()) }
    fn forget(&self, id: &str) -> Result<(), TermError> { self.note(format!("forget {id}")); Ok(()) }
    fn tail(&self, id: &str, lines: usize) -> Result<Vec<String>, TermError> { self.note(format!("tail {id} {lines}")); Ok(vec!["ok".into()]) }
    fn spawn_launch(&self, program: &str, cwd: &str, title: &str, options: &LaunchOptions) -> Result<String, TermError> {
        self.note(format!("spawn {program} {cwd} {title} {options:?}"));
        if self.spawn_fails { Err(TermError::unavailable()) } else { Ok("t-new".into()) }
    }
}

fn with_link(link: FakeLink) -> (HostTerminals, Arc<Mutex<Vec<String>>>) {
    let calls = link.calls.clone();
    (HostTerminals::with_link(Box::new(link), |_| None), calls)
}

#[test]
fn background_host_snapshot_reaches_board_without_feed_and_respects_hidden_choices() {
    let session = |id: &str, program: &str, linked: Option<&str>| SessionInfo {
        id: id.into(), program: program.into(), title: id.into(), cwd: "C:/work/repo".into(),
        linked_session_id: linked.map(str::to_owned), started_ms: 10,
        alive: true, exit_code: None, idle_ms: None, agents: vec![],
    };
    // The host list is shared: no mission/launch-route filter may exclude a row.
    let fake = FakeLink { running: true, sessions: Arc::new(Mutex::new(vec![
        session("chat", "claude", None), session("action", "codex", None),
        session("other-client", "gentle-shell", None), session("hidden", "codex", Some("hidden-feed")),
        session("deleted", "claude", Some("deleted-feed")),
    ])), ..Default::default() };
    let sessions = fake.sessions.clone();
    let fails = fake.list_fails.clone();
    let (terminals, calls) = with_link(fake);
    let hidden = crate::persistence::Hidden::default();
    hidden.replace_ids(["hidden-feed".into(), "deleted-feed".into()].into());
    let observation = HostObservation::start(Arc::new(terminals), hidden.clone());
    let mut board = crate::tui::Board::default();
    board.sync_hosted(observation.rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap().1.unwrap(), 100);
    assert_eq!(board.rows.len(), 3);
    assert_eq!(board.content().unwrap().tree.iter().filter(|l| l.is_header()).count(), 1);
    assert!(board.rows.iter().all(|r| r.state == "host-alive" && r.open_tools == 0));
    assert!(calls.lock().unwrap().iter().all(|s| s == "list"), "observation must not write or spawn");
    hidden.replace_ids(["hidden-feed".into(), "deleted-feed".into(), "t-chat".into()].into());
    // Also observe a new terminal launched elsewhere after the Board was created.
    sessions.lock().unwrap().push(session("external", "opencode", None));
    for _ in 0..3 {
        board.sync_hosted(observation.rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap().1.unwrap(), 100);
        if board.rows.iter().any(|r| r.id == "t-external") { break; }
    }
    assert_eq!(board.rows.len(), 3);
    assert!(board.rows.iter().any(|r| r.id == "t-external"));
    assert!(!board.rows.iter().any(|r| r.id == "t-chat"));
    fails.store(true, Ordering::SeqCst);
    let mut unavailable = false;
    for _ in 0..3 {
        if observation.rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap().1.is_err() {
            unavailable = true;
            break;
        }
    }
    assert!(unavailable, "failed observations must reach the UI, not silently retain current status");
}

#[test]
fn integrator_is_outside_the_radar_and_session_totals_even_with_a_host_and_feed_row() {
    let store = crate::store::EventStore::new(10);
    let memory = crate::persistence::Memory::open_in_memory().unwrap();
    let hidden = store.hidden();
    memory.attach_hidden(&hidden);
    memory.mark_integrator_folder("C:/work/resolve-internal", 1).unwrap();
    let session = |id: &str, cwd: &str| SessionInfo {
        id: id.into(), program: "claude".into(), title: id.into(), cwd: cwd.into(), linked_session_id: Some(id.into()),
        started_ms: 10, alive: true, exit_code: None, idle_ms: None, agents: vec![],
    };
    let visible = session("normal", "C:/work/repo");
    let internal = session("internal", "C:/work/resolve-internal");
    for s in [&visible, &internal] {
        let mut event = crate::model::AgentEvent::new(crate::model::Agent::Claude, &s.id, 20, crate::model::Kind::Prompt);
        event.project = Some(s.cwd.clone());
        store.push(event);
    }
    let (terminals, _) = with_link(FakeLink { running: true, sessions: Arc::new(Mutex::new(vec![visible, internal])), ..Default::default() });
    let observation = HostObservation::start(Arc::new(terminals), hidden);
    let mut board = crate::tui::Board { events: store.snapshot().into(), coverage: Some(crate::tui::Coverage::Live), ..Default::default() };
    board.sync_hosted(observation.rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap().1.unwrap(), 100);
    assert_eq!(board.radar_ids(), ["normal"]);
    assert_eq!(board.content().unwrap().stats.sessions, 1);
    assert_eq!(board.content().unwrap().stats.working, 1);
    assert!(memory.hidden_agents().is_empty(), "internal is not a user visibility flag");
}

#[test]
fn listing_with_no_host_running_is_empty_and_never_asks_the_host() {
    let (terminals, calls) = with_link(FakeLink::default());
    assert!(terminals.list().unwrap().is_empty());
    assert!(calls.lock().unwrap().is_empty(), "proposing an action must not reach (or start) a host");
}

#[test]
fn listing_with_a_host_running_asks_it() {
    let (terminals, calls) = with_link(FakeLink { running: true, ..Default::default() });
    terminals.list().unwrap();
    assert_eq!(*calls.lock().unwrap(), vec!["list".to_owned()]);
}

#[test]
fn connected_says_what_the_last_listing_found_and_asks_nothing() {
    // S12 `/status`: an empty list cannot tell «no host» from «no terminals»; the listing remembers which it was.
    let (down, calls) = with_link(FakeLink::default());
    assert_eq!(down.connected(), None, "before any listing nobody knows");
    down.list().unwrap();
    assert_eq!(down.connected(), Some(false));
    let (up, up_calls) = with_link(FakeLink { running: true, ..Default::default() });
    up.list().unwrap();
    assert_eq!(up.connected(), Some(true));
    assert!(calls.lock().unwrap().is_empty() && *up_calls.lock().unwrap() == ["list"], "connected itself asks the host nothing");
}

#[test]
fn a_listing_has_its_own_probe_even_when_another_caller_has_already_reconnected() {
    let fake = FakeLink { running: true, ..Default::default() };
    let down = fake.probe_failed.clone();
    let (terminals, calls) = with_link(fake);
    down.store(true, Ordering::SeqCst);
    let missed = terminals.list_observed().unwrap();
    down.store(false, Ordering::SeqCst);
    let empty = terminals.list_observed().unwrap();
    assert_eq!(terminals.connected(), Some(true));
    assert_eq!(missed, (Vec::new(), Some(false)));
    assert_eq!(empty, (Vec::new(), Some(true)));
    assert_eq!(*calls.lock().unwrap(), ["list"]);
}

#[test]
fn a_missed_probe_does_not_publish_an_empty_roster_after_an_observed_agent() {
    let session = SessionInfo { id: "a".into(), program: "codex".into(), title: "agent".into(),
        cwd: "C:/w".into(), linked_session_id: None, started_ms: 1, alive: true, exit_code: None,
        idle_ms: None, agents: vec![] };
    let fake = FakeLink { running: true, sessions: Arc::new(Mutex::new(vec![session.clone()])), ..Default::default() };
    let down = fake.probe_failed.clone();
    let sessions = fake.sessions.clone();
    let (terminals, _) = with_link(fake);
    let observed = HostObservation::start(Arc::new(terminals), crate::persistence::Hidden::default());
    let next = || observed.rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap().1;
    assert_eq!(next().unwrap(), [session.clone()]);
    down.store(true, Ordering::SeqCst);
    assert!((0..3).any(|_| next().is_err()), "show the last roster as stale");
    assert_eq!(observed.latest_sessions(), [session]);
    sessions.lock().unwrap().clear();
    down.store(false, Ordering::SeqCst);
    assert!((0..3).any(|_| next().is_ok_and(|list| list.is_empty())), "a confirmed empty listing still clears the roster");
}

#[test]
fn the_observation_keeps_what_it_last_saw_for_status() {
    let session = |id: &str, alive: bool| SessionInfo {
        id: id.into(), program: "codex".into(), title: id.into(), cwd: "C:/work/repo".into(), linked_session_id: None,
        started_ms: 1, alive, exit_code: (!alive).then_some(1), idle_ms: None, agents: vec![],
    };
    let fake = FakeLink { running: true, sessions: Arc::new(Mutex::new(vec![session("a", true), session("b", true), session("c", false)])), ..Default::default() };
    let (terminals, _) = with_link(fake);
    let observation = HostObservation::start(Arc::new(terminals), crate::persistence::Hidden::default());
    let _ = observation.rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
    assert_eq!(observation.seen(), Some(HostSeen { connected: Some(true), alive: 2, ended: 1 }));
    assert!(observation.take().is_none() || observation.seen().is_some(), "taking the snapshot does not forget what was seen");
}

#[test]
fn spawn_goes_to_the_host_and_returns_the_new_terminal_id() {
    let (terminals, calls) = with_link(FakeLink::default());
    assert_eq!(terminals.spawn("claude", "/w", "x").unwrap(), "t-new");
    assert_eq!(*calls.lock().unwrap(), vec![format!("spawn claude /w x {:?}", LaunchOptions::default())]);
}

#[test]
fn spawn_launch_forwards_the_model_and_effort_to_the_host() {
    let (terminals, calls) = with_link(FakeLink::default());
    let options = LaunchOptions { model: Some("claude-opus-5-5".into()), effort: Some("high".into()), ..Default::default() };
    assert_eq!(terminals.spawn_launch("claude", "/w", "x", &options).unwrap(), "t-new");
    assert_eq!(*calls.lock().unwrap(), vec![format!("spawn claude /w x {options:?}")]);
}

/// A link that can also continue a session (`/restart`).
struct ResumingLink(FakeLink);
impl HostLink for ResumingLink {
    fn running(&self) -> bool { self.0.running() }
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> { self.0.list() }
    fn write_guarded(&self, id: &str, bytes: &[u8], owner: &ExpectedOwner) -> Result<(), TermError> { self.0.write_guarded(id, bytes, owner) }
    fn kill(&self, id: &str) -> Result<(), TermError> { self.0.kill(id) }
    fn tail(&self, id: &str, lines: usize) -> Result<Vec<String>, TermError> { self.0.tail(id, lines) }
    fn spawn_launch(&self, program: &str, cwd: &str, title: &str, options: &LaunchOptions) -> Result<String, TermError> { self.0.spawn_launch(program, cwd, title, options) }
    fn spawn_resume(&self, program: &str, cwd: &str, title: &str, resume: &str, options: &LaunchOptions) -> Result<String, TermError> {
        self.0.note(format!("resume {program} {cwd} {title} {resume} {options:?}"));
        Ok("t-resumed".into())
    }
    fn resumes(&self) -> bool { true }
}

#[test]
fn a_resume_reaches_the_host_only_over_a_link_that_can_continue_sessions() {
    let (plain, calls) = with_link(FakeLink::default());
    assert!(!plain.resumes(), "a link that cannot resume says so before a restart is offered");
    assert_eq!(plain.spawn_resume("claude", "/w", "x", "0123456789abcdef", &LaunchOptions::default()).unwrap_err().code, "resume_unsupported");
    assert!(calls.lock().unwrap().is_empty(), "and never starts a new session in its place");
    let link = FakeLink::default();
    let calls = link.calls.clone();
    let resuming = HostTerminals::with_link(Box::new(ResumingLink(link)), |_| None);
    assert!(resuming.resumes());
    assert_eq!(resuming.spawn_resume("claude", "/w", "x", "0123456789abcdef", &LaunchOptions::default()).unwrap(), "t-resumed");
    assert_eq!(*calls.lock().unwrap(), vec![format!("resume claude /w x 0123456789abcdef {:?}", LaunchOptions::default())]);
}

#[test]
fn a_host_that_cannot_start_is_refused_with_its_own_message_and_no_refusal_is_announced_up_front() {
    let (terminals, _) = with_link(FakeLink { spawn_fails: true, ..Default::default() });
    let err = terminals.spawn("claude", "/w", "x").unwrap_err();
    assert_eq!((err.code.as_str(), err.message.as_str()), ("unavailable", "No se pudo iniciar el host de terminales"));
    assert_eq!(terminals.spawn_refusal(), None, "the old «no aloja agentes» refusal is gone");
}

#[test]
fn write_kill_and_tail_reach_the_host() {
    let (terminals, calls) = with_link(FakeLink { running: true, ..Default::default() });
    let owner = ExpectedOwner { session_id: "s".into(), run_id: None };
    terminals.write_guarded("t", b"ls", &owner).unwrap();
    terminals.kill("t").unwrap();
    assert_eq!(terminals.tail("t", 5).unwrap(), vec!["ok".to_owned()]);
    assert_eq!(*calls.lock().unwrap(), vec!["write t ls s".to_owned(), "kill t".into(), "tail t 5".into()]);
}

#[test]
fn programs_come_from_the_environment_even_with_no_host() {
    let (_f, terminals) = path_with_programs(&["claude"]);
    assert!(availability(&terminals).contains(&("claude".to_owned(), true)));
}

#[test]
fn the_world_of_the_chat_lists_the_programs_it_can_start_instead_of_none_available() {
    let (_f, some) = path_with_programs(&["claude", "codex"]);
    let f = fixture("world");
    f.create_db();
    let chat = assemble_with(&f.db(), parts(), || f.providers(&[r#"{"say":"Hola."}"#]), Arc::new(some)).ok().unwrap();
    assert!(chat.backend.aether.wait_for_host_snapshot_for_test(std::time::Duration::from_secs(10)), "controlled PATH discovery did not publish");
    chat.backend.aether.say("¿qué agentes puedes iniciar?").unwrap();
    let prompt = f.prompts.lock().unwrap()[0].clone();
    assert!(prompt.contains("## Programs you can start\nclaude (Claude Code), codex (Codex)"), "{prompt}");
    assert!(!prompt.contains("(none available)"), "{prompt}");
    let (_none, empty) = path_with(&[]);
    let g = fixture("world-empty");
    g.create_db();
    let bare = assemble_with(&g.db(), parts(), || g.providers(&[r#"{"say":"Hola."}"#]), Arc::new(empty)).ok().unwrap();
    assert!(bare.backend.aether.wait_for_host_snapshot_for_test(std::time::Duration::from_secs(10)), "controlled empty PATH discovery did not publish");
    bare.backend.aether.say("hola").unwrap();
    assert!(g.prompts.lock().unwrap()[0].contains("## Programs you can start\n(none available)"), "an empty PATH still says so honestly");
}

#[test]
fn the_quota_section_says_sin_datos_for_what_the_client_does_not_have() {
    let f = fixture("quota");
    f.create_db();
    let chat = assemble(&f.db(), parts(), || f.providers(&[r#"{"say":"Hola."}"#])).ok().unwrap();
    chat.backend.aether.say("hola").unwrap();
    let prompt = f.prompts.lock().unwrap()[0].clone();
    assert!(prompt.contains("## Quota"), "{prompt}");
    assert!(prompt.contains("Claude Code: sin datos"), "{prompt}");
    assert!(prompt.contains("OpenCode: sin cuota del proveedor"), "{prompt}");
    assert!(!prompt.contains("este proceso no recibe informes de cuota"), "the TUI wires the quota source");
}

#[test]
fn the_prompt_for_the_tui_is_the_one_the_engine_builds_for_any_conversation() {
    // S12: the instructions are the engine's own; the TUI adds only its own data to the world.
    let f = fixture("prompt");
    f.create_db();
    let chat = assemble(&f.db(), parts(), || f.providers(&[r#"{"say":"Hola."}"#])).ok().unwrap();
    chat.backend.aether.say("hola").unwrap();
    let prompt = f.prompts.lock().unwrap()[0].clone();
    assert!(prompt.starts_with(assistant::INFERENCE_MARKER), "{prompt}");
    assert!(prompt.contains("You are AETHER, the user's staff engineer"), "{prompt}");
    assert!(prompt.contains("<history>\n</history>"), "a fresh conversation has no history: {prompt}");
}

// Designed by the independent verifier.
#[test]
fn an_unusable_database_path_is_reported_without_building_providers_or_touching_the_file() {
    let d = fixture("dir");
    std::fs::create_dir_all(d.db()).unwrap();
    assert_eq!(assemble(&d.db(), parts(), || d.providers(&[])).err(), Some(UNAVAILABLE));
    let g = fixture("garbage");
    std::fs::write(g.db(), b"not a database, just words that are long enough to be a header? no.").unwrap();
    let before = std::fs::read(g.db()).unwrap();
    let mut built = false;
    assert_eq!(assemble(&g.db(), parts(), || { built = true; g.providers(&[]) }).err(), Some(UNREADABLE));
    assert!(!built);
    assert_eq!(std::fs::read(g.db()).unwrap(), before);
}

// ---------- T20g (S27): AETHER reads what the agents do, through the terminal's own assembly ----------

/// One digest row, as the headless observer's agent feed writes it into the database the terminal opens.
fn seed_digest(db: &std::path::Path, session: &str, command: &str, exit_code: i64, errors: &[&str], file: &str) {
    use crate::agent_digest::extract::{Confidence, Record, Source};
    use crate::persistence::agent_digest::{AgentDigestInput, AgentDigestPolicy, SourcePointer};
    let now = crate::collector::now_ms();
    let call_id = Some(format!("call-{session}"));
    let row = AgentDigestInput {
        pointer: SourcePointer { source: Source::Claude, session_id: session.into(), actor_id: None, call_id: call_id.clone(), sequence: 0 },
        timestamp_ms: now - 1_000,
        record: Record {
            source: Source::Claude, session_id: session.into(), call_id, command: Some(command.into()), exit_code: Some(exit_code),
            errors: errors.iter().map(|s| s.to_string()).collect(), traces: vec![], files_modified: vec![file.into()], confidence: Confidence::Structured,
        },
    };
    Memory::open(db).unwrap().agent_store_insert(&row, now, AgentDigestPolicy::default()).unwrap();
}

fn tools(chat: &Chat) -> Vec<(String, bool)> {
    chat.events.try_iter().filter_map(|e| if let AetherEvent::Tool { tool, ok, .. } = e { Some((tool, ok)) } else { None }).collect()
}

#[test]
fn the_sessions_the_terminal_mirrors_reach_the_model_on_every_turn() {
    // The world AETHER describes to the model is built from the mirrored event store: the session, its agent and its
    // project are in the very first prompt, with no tool call.
    let f = fixture("world");
    f.create_db();
    let chat = assemble(&f.db(), parts(), || f.providers(&[r#"{"say":"veo una sesión."}"#])).ok().expect("builds");
    assert_eq!(chat.backend.aether.say("¿qué agentes hay?").unwrap().reply, "veo una sesión.");
    let prompts = f.prompts.lock().unwrap();
    assert_eq!(prompts.len(), 1);
    // The rules mention the tag too: the section itself is the last one.
    let world = prompts[0].rsplit("<world>").next().and_then(|w| w.split("</world>").next()).expect("a world section");
    let session = world.lines().find(|l| l.starts_with("- s1 ")).unwrap_or_else(|| panic!("the mirrored session is in the world:\n{world}"));
    // Windows folds the case of a path into one project key; Linux keeps it.
    let project = if cfg!(windows) { "alpha" } else { "Alpha" };
    assert!(session.contains("claude") && session.contains(project) && session.contains("working"), "its agent, its project and its state: {session}");
    assert!(world.contains("1 live of 1 seen"), "{world}");
}

#[test]
fn aether_reads_what_an_agent_did_and_the_files_it_modified_from_the_digest() {
    // `agent_status` reads the digest rows of the database the terminal opened: the command, how it ended and the
    // files it modified come back to the model as the result of the tool.
    let f = fixture("status");
    f.create_db();
    let chat = assemble(&f.db(), parts(), || f.providers(&[r#"{"say":"miro lo que hizo","calls":[{"tool":"agent_status","args":{}}]}"#, r#"{"say":"corrió los tests y tocó quota.rs"}"#])).ok().expect("builds");
    // The world of the first turn carries whatever the background snapshot has read by then, and on a fast machine that is the
    // digest too. Let it finish its pass first and write the digest after it: only the tool, which reads the database live, sees it.
    assert!(chat.backend.aether.freeze_snapshot_for_test(std::time::Duration::from_secs(10)), "the snapshot never finished a pass");
    seed_digest(&f.db(), "s1", "cargo test --lib tui", 0, &[], "src/tui/quota.rs");
    let reply = chat.backend.aether.say("¿qué hizo claude?").unwrap().reply;
    let (body, sources) = reply.split_once("\n\n### Fuentes consultadas (este turno)\n").expect("shared engine evidence footer");
    assert_eq!(body, "corrió los tests y tocó quota.rs");
    assert!(sources.contains("Actividad registrada de agentes (disponible): evidencia derivada local"));
    assert!(!sources.contains("agent_status") && !sources.contains("Aether · World"));
    assert_eq!(tools(&chat), [("agent_status".to_owned(), true)]);
    let prompts = f.prompts.lock().unwrap();
    assert_eq!(prompts.len(), 2, "the question, then the tool's answer");
    let answer = &prompts[1];
    assert!(answer.contains("cargo test --lib tui"), "the command the agent ran:\n{answer}");
    assert!(answer.contains("src/tui/quota.rs"), "the file it modified:\n{answer}");
    assert!(!prompts[0].contains("cargo test --lib tui"), "it was read by the tool, not known beforehand:\n{}", prompts[0]);
}

#[test]
fn aether_reads_the_last_failure_of_an_agent() {
    let f = fixture("failure");
    f.create_db();
    seed_digest(&f.db(), "s1", "cargo build", 101, &["error[E0308]: mismatched types"], "src/lib.rs");
    let chat = assemble(&f.db(), parts(), || f.providers(&[r#"{"say":"busco el fallo","calls":[{"tool":"last_failure","args":{}}]}"#, r#"{"say":"falló la compilación"}"#])).ok().expect("builds");
    chat.backend.aether.say("¿qué falló?").unwrap();
    assert_eq!(tools(&chat), [("last_failure".to_owned(), true)]);
    let prompts = f.prompts.lock().unwrap();
    assert!(prompts[1].contains("cargo build") && prompts[1].contains("mismatched types"), "{}", prompts[1]);
}

#[test]
fn with_no_digest_yet_the_tool_says_so_instead_of_inventing_activity() {
    // The feed's first pass comes 30 s after the observer starts: until then there are no rows, and the answer is an
    // honest empty one.
    let f = fixture("empty-digest");
    f.create_db();
    let chat = assemble(&f.db(), parts(), || f.providers(&[r#"{"say":"miro","calls":[{"tool":"agent_status","args":{}}]}"#, r#"{"say":"todavía no hay registro"}"#])).ok().expect("builds");
    chat.backend.aether.say("¿qué hizo claude?").unwrap();
    assert_eq!(tools(&chat), [("agent_status".to_owned(), true)]);
    let prompts = f.prompts.lock().unwrap();
    let results = prompts[1].split("<tool_results>").last().unwrap_or(&prompts[1]);
    assert!(!results.contains("cargo test") && !results.contains("cargo build") && !results.contains("\"exitCode\":0"), "no invented command or exit code row:
{}", prompts[1]);
    assert!(prompts[1].contains("\"rows\":[]") || prompts[1].contains("rows"), "an empty page, stated:\n{}", prompts[1]);
}

#[test]
fn start_agent_is_now_offered_from_the_tui_chat_instead_of_refused_for_hosting_no_terminals() {
    let (_path, terminals) = path_with_programs(&["claude"]);
    let f = fixture("start");
    f.create_db();
    let on = crate::persistence::AutonomySettings { enabled: true, auto_spawn: true, auto_message: true, ..Default::default() };
    Memory::open(&f.db()).unwrap().set_settings(&on, 1).unwrap();
    Memory::open(&f.db()).unwrap().aether_add_root(&f.dir.to_string_lossy(), 1).unwrap();
    let work = f.dir.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let call = format!(r#"{{"say":"","calls":[{{"tool":"start_agent","args":{{"program":"claude","folder":{},"task":"hola"}}}}]}}"#, serde_json::json!(work.to_string_lossy()));
    let chat = assemble_with(&f.db(), parts(), || f.providers(&[&call, r#"{"say":"No pude."}"#]), Arc::new(terminals)).ok().unwrap();
    chat.backend.aether.say("inicia claude en esa carpeta").unwrap();
    let events: Vec<_> = chat.events.try_iter().collect();
    let tools: Vec<(bool, String)> = events.iter().filter_map(|e| match e { AetherEvent::Tool { ok, summary, .. } => Some((*ok, summary.clone())), _ => None }).collect();
    assert!(!tools.iter().any(|(_, why)| why.contains("no aloja agentes")), "{tools:?}");
    assert!(tools.iter().any(|(ok, what)| *ok && what == "Iniciar un agente"), "the requested start runs without an extra approval: {tools:?}");
    assert!(!events.iter().any(|event| matches!(event, AetherEvent::Confirm { .. })), "a permitted start does not ask for another yes: {events:?}");
}

/// T10 (S10, S11): `/provider <name>` saves the choice through the assistant, audited in the same step, says so in the panel's
/// note, and a refused or unknown name changes neither the setting nor the audit log.
#[test]
fn a_provider_chosen_in_the_chat_is_saved_audited_and_reported_and_a_refusal_changes_nothing() {
    let f = fixture("provider");
    f.create_db();
    let chat = assemble(&f.db(), parts(), || f.providers(&["ok"])).unwrap();
    let mut panel = crate::tui::chat::Panel::open(chat);
    let db = Memory::open(&f.db()).unwrap();
    let audited = |db: &Memory| db.audit_list(50).iter().filter(|e| e.action_kind == "engine_settings").count();
    assert_eq!(db.engine_settings().engine, "auto");

    panel.set_provider("deepseek");
    assert_eq!(db.engine_settings().engine, "deepseek");
    assert_eq!(audited(&db), 1, "one audit row, written with the setting");
    let note = panel.note().unwrap().to_owned();
    assert!(note.contains("deepseek"), "the note reports the saved choice: {note}");

    for refused in ["nope", "", "gpt"] {
        panel.set_provider(refused);
        assert_eq!(db.engine_settings().engine, "deepseek", "{refused:?} changes nothing");
        assert_eq!(audited(&db), 1, "{refused:?} writes no audit row");
        assert!(panel.note().is_some_and(|n| n != note), "{refused:?} is answered, never shown as applied");
    }
    assert!(panel.note().unwrap().contains("auto | deepseek | agy | claude | openai | opencode | anthropic-api | openai-api"), "usage names every valid choice");
    for chosen in ["openai", "CLAUDE"] {
        let before = audited(&db);
        panel.set_provider(chosen);
        assert_eq!(db.engine_settings().engine, chosen.to_ascii_lowercase(), "claude and openai are valid choices now");
        assert_eq!(audited(&db), before + 1, "one audit row each");
    }
    panel.set_provider("AUTO");
    assert_eq!(db.engine_settings().engine, "auto");
    panel.set_provider("agy");
    assert_eq!(db.engine_settings().engine, "agy", "agy is a valid choice now");
    assert_eq!(audited(&db), 5, "deepseek, openai, claude, auto and agy: one audit row each");
}

// ---- T10b: `/key deepseek` through the panel ----------------------------------------------------

use crate::tui::secret::tests::{FakeStore, MARKER};
use crate::tui::secret::Secret;

fn secret_of(text: &str) -> Secret {
    let mut secret = Secret::default();
    secret.push_str(text);
    secret
}

/// A panel over a fresh database whose credential store is the fake one.
fn key_panel(f: &Fixture, store: &Arc<FakeStore>) -> crate::tui::chat::Panel {
    f.create_db();
    let chat = assemble(&f.db(), parts(), || f.providers(&["ok"])).unwrap();
    crate::tui::chat::Panel::open_with_keys(chat, Box::new(store.clone()))
}

fn key_rows(db: &Memory) -> Vec<crate::persistence::AuditEntry> {
    db.audit_list(50).into_iter().filter(|e| e.action_kind == "deepseek_key").collect()
}

fn assert_key_free(panel: &crate::tui::chat::Panel, db: &Memory) {
    let everything = format!("{:?} {:?} {:?}", panel.note(), db.audit_list(50), panel.log());
    assert!(!everything.contains(MARKER) && !everything.contains("syntheticMarker"), "the key leaked: {everything}");
}

#[test]
fn a_valid_key_is_stored_audited_without_the_key_and_reported_in_the_note() {
    let f = fixture("key-ok");
    let store = Arc::new(FakeStore::default());
    let mut panel = key_panel(&f, &store);
    let db = Memory::open(&f.db()).unwrap();
    assert!(panel.can_set_key());

    panel.set_deepseek_key(secret_of(MARKER));

    assert_eq!(store.saved().as_deref(), Some(MARKER), "written through the injected store");
    let rows = key_rows(&db);
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].payload.as_str(), rows[0].execution_status.as_str()), ("set", "ok"));
    assert!(panel.note().unwrap().contains("guardada"), "{:?}", panel.note());
    assert_key_free(&panel, &db);
}

#[test]
fn a_rejected_key_stores_nothing_audits_the_error_and_never_shows_success() {
    for bad in ["short", "sk-conÑandú-123456789", ""] {
        let f = fixture("key-bad");
        let store = Arc::new(FakeStore::default());
        let mut panel = key_panel(&f, &store);
        let db = Memory::open(&f.db()).unwrap();

        panel.set_deepseek_key(secret_of(bad));

        assert_eq!(store.saved(), None, "{bad:?}: the store is unchanged");
        let rows = key_rows(&db);
        assert_eq!(rows.len(), 1, "{bad:?}: one audit row");
        assert_eq!((rows[0].payload.as_str(), rows[0].execution_status.as_str()), ("set", "error"));
        let note = panel.note().unwrap();
        assert!(note.contains("no se guardó") && !note.contains("guardada"), "{note}");
        assert_key_free(&panel, &db);
    }
}

#[test]
fn a_failed_write_audits_the_error_and_never_shows_success() {
    let f = fixture("key-fail");
    let store = FakeStore::failing();
    let mut panel = key_panel(&f, &store);
    let db = Memory::open(&f.db()).unwrap();

    panel.set_deepseek_key(secret_of(MARKER));

    assert_eq!(store.saved(), None);
    let rows = key_rows(&db);
    assert_eq!((rows.len(), rows[0].execution_status.as_str()), (1, "error"));
    let note = panel.note().unwrap();
    assert!(note.contains("no se guardó") && !note.contains("guardada"), "{note}");
    assert_key_free(&panel, &db);
}

#[test]
fn without_a_chat_the_key_is_refused_and_nothing_is_written() {
    let mut panel = crate::tui::chat::Panel::no_session();
    assert!(!panel.can_set_key());
    panel.set_deepseek_key(secret_of(MARKER));
    assert!(panel.note().is_some_and(|n| n.contains("Sin chat") && !n.contains(MARKER)), "{:?}", panel.note());
}

#[test]
fn other_key_names_get_a_fixed_refusal_and_change_nothing() {
    let f = fixture("key-refused");
    let store = Arc::new(FakeStore::default());
    let mut panel = key_panel(&f, &store);
    let db = Memory::open(&f.db()).unwrap();
    panel.key_refused();
    assert!(panel.note().unwrap().contains("/key deepseek"));
    assert!(store.saved().is_none() && key_rows(&db).is_empty());
}

/// A store whose write succeeds and then removes the audit table through another connection, so the row cannot be closed.
struct Sabotage { inner: Arc<FakeStore>, db: std::path::PathBuf }
impl crate::deepseek_balance::KeyStore for Sabotage {
    fn get(&self) -> Result<Option<String>, String> { Ok(self.inner.saved()) }
    fn set(&self, key: &str) -> Result<(), String> {
        *self.inner.value.lock().unwrap() = Some(key.to_owned());
        rusqlite::Connection::open(&self.db).unwrap().execute("DELETE FROM action_audit_log", []).unwrap();
        Ok(())
    }
    fn clear(&self) -> Result<(), String> { Ok(()) }
}

#[test]
fn a_saved_key_whose_audit_row_cannot_be_closed_says_so_and_still_leaks_nothing() {
    let f = fixture("key-audit");
    f.create_db();
    let inner = Arc::new(FakeStore::default());
    let chat = assemble(&f.db(), parts(), || f.providers(&["ok"])).unwrap();
    let mut panel = crate::tui::chat::Panel::open_with_keys(chat, Box::new(Sabotage { inner: inner.clone(), db: f.db() }));
    let db = Memory::open(&f.db()).unwrap();

    assert!(panel.set_deepseek_key(secret_of(MARKER)), "the key is stored, so the balance is worth re-reading");

    assert_eq!(inner.saved().as_deref(), Some(MARKER));
    let note = panel.note().unwrap();
    assert!(note.contains("guardada, pero"), "{note}");
    assert_key_free(&panel, &db);
}

/// A canned Engram: the TUI test never opens a socket.
struct FakeMemory(Result<crate::engram::Page, crate::engram::Failure>);
impl crate::engram::MemoryClient for FakeMemory {
    fn search(&self, _: &str, _: &str, _: usize) -> Result<crate::engram::Page, crate::engram::Failure> { self.0.clone() }
    fn context(&self, _: &str) -> Result<crate::engram::Context, crate::engram::Failure> { Err(crate::engram::Failure::Unavailable) }
}

#[test]
fn the_memory_tool_reaches_the_tui_through_the_shared_engine() {
    // The core `Aether::run_tool`: a recollection comes back labelled as memory, and no memory is stored.
    let f = fixture("memory");
    f.create_db();
    let found = crate::engram::Page { items: vec![crate::engram::Observation { id: 3, title: "Puerto".into(), kind: "decision".into(), project: "alpha".into(), topic_key: "k".into(), content: "usar 7437".into(), created_at: "2026-11-01".into() }], omitted: 0, malformed: 0 };
    let chat = assemble(&f.db(), parts(), || f.providers(&[r#"{"say":"","calls":[{"tool":"memory_search","args":{"project":"alpha","query":"puerto"}}]}"#, r#"{"say":"Recuerdo algo."}"#])).ok().expect("builds");
    chat.backend.aether.set_memory_client(Arc::new(FakeMemory(Ok(found))));
    let reply = chat.backend.aether.say("¿qué recuerdas?").unwrap().reply;
    let (body, sources) = reply.split_once("\n\n### Fuentes consultadas (este turno)\n").expect("shared engine evidence footer");
    assert_eq!(body, "Recuerdo algo.");
    assert!(sources.contains("Memoria Engram · búsqueda en proyecto `alpha` (disponible)"));
    assert!(!sources.contains("memory_search") && !sources.contains("IDs 3") && !sources.contains("Aether · World"));
    assert_eq!(tools(&chat), [("memory_search".to_owned(), true)]);
    let answer = f.prompts.lock().unwrap()[1].clone();
    assert!(answer.contains("engram:memory") && answer.contains("usar 7437") && answer.contains("\"kind\":\"memory\""), "{answer}");
}

#[test]
fn without_an_engram_client_the_tui_tool_is_unavailable_and_the_turn_continues() {
    let f = fixture("memory-none");
    f.create_db();
    let chat = assemble(&f.db(), parts(), || f.providers(&[r#"{"say":"","calls":[{"tool":"memory_context","args":{"project":"alpha"}}]}"#, r#"{"say":"Sin memoria."}"#])).ok().expect("builds");
    let reply = chat.backend.aether.say("¿recuerdas?").unwrap().reply;
    let (body, sources) = reply.split_once("\n\n### Fuentes consultadas (este turno)\n").expect("shared engine evidence footer");
    assert_eq!(body, "Sin memoria.");
    assert!(sources.contains("Memoria Engram · contexto en proyecto `alpha` (no disponible)"));
    assert!(!sources.contains("memory_context") && !sources.contains("Aether · World"));
    assert_eq!(tools(&chat), [("memory_context".to_owned(), false)]);
    assert!(f.prompts.lock().unwrap()[1].contains("\"state\":\"unavailable\""));
}

fn coverage_prompt(feed: Option<crate::agent_feed::worker::CoverageSnapshot>) -> String {
    let f = fixture("feed-coverage");
    f.create_db();
    let chat = assemble_feed(&f.db(), parts(), || f.providers(&[r#"{"say":"miro","calls":[{"tool":"agent_status","args":{}}]}"#, r#"{"say":"listo"}"#]), Arc::new(offline(|_| None)), feed).ok().expect("builds");
    chat.backend.aether.say("¿cómo va la cobertura?").unwrap();
    assert_eq!(tools(&chat), [("agent_status".to_owned(), true)]);
    let prompt = f.prompts.lock().unwrap()[1].clone();
    prompt
}

#[test]
fn the_mirrored_feed_coverage_is_what_aether_reports_in_the_terminal() {
    use crate::agent_feed::{schedule::{Source, StreamKey}, Coverage};
    let feed: crate::agent_feed::worker::CoverageSnapshot = Arc::new(Mutex::new(vec![
        (StreamKey { source: Source::Claude, session_id: "s1".into(), actor_id: None }, Coverage::Complete),
        (StreamKey { source: Source::Claude, session_id: "s2".into(), actor_id: None }, Coverage::Stalled),
    ]));
    let prompt = coverage_prompt(Some(feed.clone()));
    assert!(prompt.contains(r#""observedStreams":2,"source":"claude","stalledStreams":1,"status":"stalled""#), "the worst of the observed claude streams:\n{prompt}");
    assert!(prompt.contains(r#""observedStreams":0,"source":"codex","stalledStreams":0,"status":null"#), "what was not observed stays unknown:\n{prompt}");
}

#[test]
fn without_a_mirrored_feed_coverage_reads_unknown_never_zero() {
    for prompt in [coverage_prompt(None), coverage_prompt(Some(Arc::default()))] {
        assert!(prompt.contains(r#""source":"claude","stalledStreams":0,"status":null"#), "{prompt}");
        assert!(!prompt.contains(r#""status":"complete""#), "{prompt}");
    }
}

/// Terminals over a host that is not running, with `env` as the environment the program list reads.
fn offline(env: impl Fn(&str) -> Option<String> + Send + Sync + 'static) -> HostTerminals {
    HostTerminals::with_link(Box::new(FakeLink::default()), env)
}

#[test]
fn hiding_an_agent_from_the_chat_leaves_the_observer_mirror_store_at_once() {
    let f = fixture("hide");
    f.create_db();
    let shared = parts();
    let store = shared.store.clone();
    let chat = assemble(&f.db(), shared, || f.providers(&[r#"{"say":"","calls":[{"tool":"hide_agent","args":{"session":"s1"}}]}"#, r#"{"say":"Oculto."}"#])).ok().expect("builds");
    assert!(store.snapshot().iter().any(|e| e.session_id == "s1"), "listed before");
    assert_eq!(chat.backend.aether.say("oculta el agente Alpha").unwrap().reply, "Oculto.");
    assert!(!store.snapshot().iter().any(|e| e.session_id == "s1"), "the mirror's own store drops it with no wait for the database re-read");
    assert!(chat.backend.assistant.memory().unwrap().is_agent_hidden("s1"));
}

/// terminal-manager S8 `/forget`: the host's own `forget`, through the link; a link without it refuses, never pretends.
#[test]
fn forget_goes_to_the_host_and_a_link_that_cannot_forget_refuses() {
    let (terminals, calls) = with_link(FakeLink::default());
    terminals.forget("t9").unwrap();
    assert_eq!(*calls.lock().unwrap(), ["forget t9"]);
    let resuming = HostTerminals::with_link(Box::new(ResumingLink(FakeLink::default())), |_| None);
    assert_eq!(resuming.forget("t9").unwrap_err().code, "forget_unsupported");
}
