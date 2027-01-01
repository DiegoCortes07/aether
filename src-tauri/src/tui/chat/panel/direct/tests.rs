//! The agent commands through the chat panel (aether-tui-terminal-manager S11, S12 `/help` `/status`): typed, run on the
//! turn thread, answered in the log. The real engine over a temporary database, a fake terminal host and a model that
//! counts its calls, so a test proves the model is never reached.
use super::super::*;
use crate::assistant::actions::Terminals;
use crate::assistant::{AssistantError, Provider, ProviderReply};
use crate::persistence::Memory;
use crate::store::EventStore;
use crate::terminal::protocol::{native_launch_run, ExpectedOwner, ProgramInfo, SessionInfo, TermError};
use crate::tui::chat::Entry;
use crate::tui::commands::direct::{refusal, usage_note};
use crate::tui::keys::Action;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

/// The work-control commands of S13 through the panel, over this same rig.
mod work;
/// `/roots` through the panel (S3 of aether-install-setup), with and without a provider.
mod roots;
mod setup;

/// The flag says whether the provider is ready; an unready one is a machine with no provider configured yet.
struct Counting(Arc<AtomicUsize>, bool);
impl Provider for Counting {
    fn name(&self) -> &'static str { "agy" }
    fn model(&self) -> String { "counting".into() }
    fn readiness(&self) -> Result<(), String> { if self.1 { Ok(()) } else { Err("sin proveedor configurado".into()) } }
    fn run(&self, _: &str, _: &AtomicBool, _: &crate::assistant::Limits) -> Result<ProviderReply, AssistantError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(ProviderReply { response: r#"{"say":"respuesta del modelo"}"#.into(), model: "counting".into(), usage: None })
    }
}

/// Two agents that own their terminals in a real folder; writes and kills are logged, never run.
struct Host { sessions: Mutex<Vec<SessionInfo>>, log: Mutex<Vec<String>> }
impl Terminals for Host {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> { Ok(self.sessions.lock().unwrap().clone()) }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> {
        Ok(vec![
            ProgramInfo { id: "codex".into(), label: "Codex".into(), available: true, can_resume: true },
            ProgramInfo { id: "gentle-shell".into(), label: "Gentle Shell".into(), available: true, can_resume: true },
        ])
    }
    fn write_guarded(&self, id: &str, bytes: &[u8], _: &ExpectedOwner) -> Result<(), TermError> {
        self.log.lock().unwrap().push(format!("{id}:{}", String::from_utf8_lossy(bytes)));
        Ok(())
    }
    fn kill(&self, id: &str) -> Result<(), TermError> { self.log.lock().unwrap().push(format!("kill {id}")); Ok(()) }
    fn tail(&self, _: &str, _: usize) -> Result<Vec<String>, TermError> { Ok(vec!["compilando".into(), "listo".into()]) }
    fn screen(&self, id: &str) -> Result<Vec<String>, TermError> {
        // Render the targeted Codex input. Only a submitted message is above the composer.
        let mut rows = vec!["›".to_owned()];
        let prefix = format!("{id}:");
        for input in self.log.lock().unwrap().iter().filter_map(|line| line.strip_prefix(&prefix)) {
            if input == "\r" { rows.push("›".into()); }
            else { rows.last_mut().unwrap().push_str(&format!(" {input}")); }
        }
        Ok(rows)
    }
    fn spawn(&self, program: &str, cwd: &str, _: &str) -> Result<String, TermError> {
        self.log.lock().unwrap().push(format!("spawn {program} {cwd}"));
        Ok("n1".into())
    }
    fn spawn_launch(&self, program: &str, cwd: &str, title: &str, options: &crate::terminal::protocol::LaunchOptions) -> Result<String, TermError> {
        if options.is_empty() { return self.spawn(program, cwd, title); }
        self.log.lock().unwrap().push(format!("spawn {program} {cwd} profile={:?}", options.profile));
        Ok("n1".into())
    }
}

struct Rig { panel: Panel, host: Arc<Host>, model: Arc<AtomicUsize>, db: std::path::PathBuf, dir: std::path::PathBuf, store: Arc<EventStore> }
impl Drop for Rig {
    fn drop(&mut self) {
        self.panel.shutdown(Duration::from_secs(2));
        // The panel holds the database open; Windows removes no open file, so it goes first.
        drop(std::mem::replace(&mut self.panel, Panel::no_session()));
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
impl Rig {
    fn folder(&self) -> String { self.dir.join("proj").to_string_lossy().into_owned() }
    fn writes(&self) -> Vec<String> { self.host.log.lock().unwrap().clone() }
    fn calls(&self) -> usize { self.model.load(Ordering::SeqCst) }
    fn audit(&self, kind: &str) -> Vec<String> {
        Memory::open(&self.db).unwrap().audit_list(50).into_iter().filter(|a| a.action_kind == kind).map(|a| a.execution_status).collect()
    }
    fn run(&mut self, line: &str) { self.run_scoped(line, None) }
    fn run_scoped(&mut self, line: &str, session: Option<&str>) {
        self.panel.run_command_scoped(line, session);
        settle(&mut self.panel);
    }
    fn say(&mut self, text: &str) {
        assert_eq!(self.panel.submit(text), Submit::Sent);
        settle(&mut self.panel);
    }
    fn entries(&self) -> Vec<Entry> { self.panel.log().entries().cloned().collect() }
    fn last(&self) -> Entry { self.panel.log().entries().last().cloned().expect("an entry") }
}

/// Waits for the job (or turn) to end and drains what it said.
fn settle(panel: &mut Panel) {
    let start = Instant::now();
    while panel.busy() {
        panel.poll();
        assert!(start.elapsed() < Duration::from_secs(5), "the job never ended");
        std::thread::sleep(Duration::from_millis(5));
    }
    panel.poll();
}

fn agent(id: &str, title: &str, cwd: &str) -> SessionInfo {
    SessionInfo {
        id: id.into(), program: "codex".into(), title: title.into(), cwd: cwd.into(), linked_session_id: None, started_ms: 1,
        alive: true, exit_code: None, idle_ms: Some(5_000), agents: native_launch_run(id, "codex", cwd, 1).into_iter().collect(),
    }
}

fn rig() -> Rig { rig_with(true) }

/// A model that answers only once its turn is cancelled.
struct Holding(Arc<AtomicUsize>);
impl Provider for Holding {
    fn name(&self) -> &'static str { "agy" }
    fn model(&self) -> String { "holding".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, _: &str, cancel: &AtomicBool, _: &crate::assistant::Limits) -> Result<ProviderReply, AssistantError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        let start = Instant::now();
        while !cancel.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(20) { std::thread::sleep(Duration::from_millis(5)); }
        Err(AssistantError::new("cancelled", "cancelado"))
    }
}

fn rig_held() -> Rig { rig_of(|calls| Arc::new(Holding(calls))) }

/// A model that answers once the test writes what it says.
struct Dictated(Arc<AtomicUsize>, Arc<Mutex<Option<String>>>);
impl Provider for Dictated {
    fn name(&self) -> &'static str { "agy" }
    fn model(&self) -> String { "dictated".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, _: &str, cancel: &AtomicBool, _: &crate::assistant::Limits) -> Result<ProviderReply, AssistantError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        let start = Instant::now();
        while !cancel.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(20) {
            if let Some(response) = self.1.lock().unwrap().take() { return Ok(ProviderReply { response, model: "dictated".into(), usage: None }); }
            std::thread::sleep(Duration::from_millis(5));
        }
        Err(AssistantError::new("cancelled", "cancelado"))
    }
}

fn until(r: &mut Rig, what: &str, done: impl Fn(&Rig) -> bool) {
    let start = Instant::now();
    while !done(r) {
        r.panel.poll();
        assert!(start.elapsed() < Duration::from_secs(5), "{what}: {:?}", r.entries());
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn rig_with(provider_ready: bool) -> Rig { rig_of(move |calls| Arc::new(Counting(calls, provider_ready))) }

fn rig_of(provider: impl Fn(Arc<AtomicUsize>) -> Arc<dyn Provider> + Send + Sync + 'static) -> Rig {
    let dir = crate::tui::tests::work_root_fixture("aether-tui-commands");
    std::fs::create_dir_all(dir.join("proj")).unwrap();
    let folder = dir.join("proj").to_string_lossy().into_owned();
    let db = dir.join(crate::persistence::DB_FILE);
    // The temp folder is a working root, so an agent may start in `proj` (the gate of every start).
    Memory::open(&db).unwrap().aether_add_root(&dir.to_string_lossy(), 1).unwrap();
    let host = Arc::new(Host { sessions: Mutex::new(vec![agent("a1", "build", &folder), agent("a2", "review", &folder)]), log: Mutex::new(vec![]) });
    let model = Arc::new(AtomicUsize::new(0));
    let counting = model.clone();
    let store = Arc::new(EventStore::new(32));
    let parts = assistant::Parts { store: store.clone(), usage: Arc::new(Vec::new), claude: Arc::new(crate::usage::ClaudeUsageStatus::default) };
    let chat = assistant::assemble_with(&db, parts, move || assistant::Providers {
        primary: provider(counting.clone()), fallback: None, limits: crate::assistant::Limits::default(), key_reader: Arc::new(|| None),
    }, host.clone()).ok().expect("assembles over an existing database");
    let panel = Panel::open(chat).observe_host_with(host.clone(), crate::persistence::Hidden::default());
    Rig { panel, host, model, db, dir, store }
}

fn output(entry: &Entry) -> (String, String) {
    match entry {
        Entry::Output { title, body } => (title.clone(), body.clone()),
        other => panic!("not an output: {other:?}"),
    }
}

#[test]
fn agents_and_tail_run_off_the_ui_thread_and_print_what_the_tool_answers() {
    let mut r = rig();
    r.panel.run_command("agents");
    assert!(r.panel.busy(), "the host is asked on the turn thread, never on the UI thread");
    settle(&mut r.panel);
    let (title, body) = output(&r.last());
    assert_eq!(title, "Agentes (2)");
    assert!(body.contains("t-a1 · codex · «build» · activa") && body.contains("t-a2 · codex · «review» · activa"), "{body}");
    r.run("tail rev 2");
    let (title, body) = output(&r.last());
    assert_eq!(title, "Últimas 2 líneas de t-a2", "a title prefix named the agent");
    assert!(body.ends_with("compilando\nlisto"), "{body}");
    assert!(r.writes().is_empty() && r.calls() == 0, "a read writes nothing and never reaches the model");
    assert_eq!(r.panel.state_word(), "reposo");
}

#[test]
fn send_runs_directly_without_an_extra_confirmation_or_model_call() {
    let mut r = rig();
    r.run("send build corre los tests");
    let entries = r.entries();
    assert!(!entries.iter().any(|e| matches!(e, Entry::Confirm { .. })), "{entries:?}");
    assert!(!r.panel.asking(), "a direct command does not open an approval question");
    assert_eq!(r.writes(), ["a1:corre los tests", "a1:\r"]);
    assert_eq!(r.audit("term_write"), ["ok"]);
    assert!(matches!(r.last(), Entry::Output { title, body } if title == "/send" && body == "Hecho. Mensaje enviado."), "{:?}", r.last());
    assert_eq!(r.calls(), 0, "the command did not reach the model");
}

#[test]
fn no_cancels_a_stop_and_nothing_is_stopped() {
    let mut r = rig();
    r.run("stop review");
    assert!(r.entries().iter().any(|e| matches!(e, Entry::Confirm { what, .. } if what.contains("detener"))));
    r.say("no");
    assert!(matches!(r.last(), Entry::Aether { text, .. } if text == "Cancelado. No hice nada."));
    assert!(r.writes().is_empty());
    assert_eq!(r.audit("term_kill"), ["rejected"]);
    assert_eq!(r.calls(), 0);
}

#[test]
fn open_resolves_the_agent_and_leaves_one_request_for_the_loop() {
    let mut r = rig();
    r.run("open build");
    assert_eq!(r.panel.take_requests(), [Request::OpenTerminal("a1".into())]);
    assert!(r.panel.take_requests().is_empty(), "taken once");
    assert_eq!(r.panel.note(), Some("Abriendo la terminal t-a1."));
    r.run("open nadie");
    assert!(r.panel.take_requests().is_empty());
    assert!(matches!(r.last(), Entry::Error(why) if why.ends_with("Uso: /open <agente>") && why.contains("«nadie»")), "{:?}", r.last());
    assert!(r.writes().is_empty() && r.calls() == 0, "opening writes nothing to the terminal");
}

#[test]
fn an_ambiguous_agent_lists_its_candidates_with_the_usage() {
    let mut r = rig();
    r.run("send codex hola");
    let Entry::Error(why) = r.last() else { panic!("{:?}", r.last()) };
    assert!(why.contains("t-a1") && why.contains("t-a2") && why.ends_with("Uso: /send <agente> <texto>"), "{why}");
    assert!(!r.panel.asking() && r.writes().is_empty());
}

#[test]
fn new_starts_in_the_folder_typed_or_the_radar_row_and_otherwise_refuses_with_the_usage() {
    let mut r = rig();
    r.panel.run_command("new codex revisa el README");
    assert!(!r.panel.busy(), "refused at once");
    assert_eq!(r.panel.note(), Some(refusal(super::NO_FOLDER, "new").as_str()));
    r.run_scoped("new codex revisa el README", Some("t-a1"));
    assert!(!r.panel.asking());
    assert_eq!(r.writes(), [format!("spawn codex {}", r.folder())]);
    assert_eq!(r.audit("term_spawn"), ["ok"]);
    let typed = format!("new codex @\"{}\" otra tarea", r.folder());
    r.run(&typed);
    assert!(!r.panel.asking());
    assert_eq!(r.writes(), [format!("spawn codex {}", r.folder()), format!("spawn codex {}", r.folder())]);
    assert_eq!(r.audit("term_spawn"), ["ok", "ok"]);
    r.run_scoped("new codex tarea", Some("s-nadie"));
    assert!(matches!(r.last(), Entry::Error(why) if why.ends_with("Uso: /new <programa> [carpeta] [tarea]")), "{:?}", r.last());
    assert_eq!(r.calls(), 0);
}

/// The `what` of the last confirmation card in the log.
fn card(r: &Rig) -> String {
    r.entries().iter().rev().find_map(|e| if let Entry::Confirm { what, .. } = e { Some(what.clone()) } else { None }).expect("a card")
}

#[test]
fn new_takes_an_existing_folder_without_the_at_and_opens_the_agent_without_a_task_when_none_is_typed() {
    let mut r = rig();
    // An absolute folder needs neither the @ nor a radar row; nothing after it: the agent opens without a task.
    let typed = format!("new codex \"{}\"", r.folder());
    r.run(&typed);
    assert!(!r.panel.asking());
    assert!(matches!(r.last(), Entry::Output { body, .. } if body.starts_with("done:") && body.contains("sin tarea")));
    // A folder inside the radar row's project, then the task.
    let web = r.dir.join("proj").join("web");
    std::fs::create_dir_all(&web).unwrap();
    r.run_scoped("new codex web revisa el README", Some("t-a1"));
    assert!(!r.panel.asking());
    assert_eq!(r.writes().last(), Some(&format!("spawn codex {}", web.display())));
    // Only the program: the radar row's folder and no task.
    r.run_scoped("new codex", Some("t-a1"));
    assert!(!r.panel.asking());
    assert!(matches!(r.last(), Entry::Output { body, .. } if body.starts_with("done:") && body.contains("sin tarea")), "{:?}", r.last());
    assert_eq!(r.writes(), [format!("spawn codex {}", r.folder()), format!("spawn codex {}", web.display()), format!("spawn codex {}", r.folder())]);
    let mut audit = r.audit("term_spawn");
    audit.sort();
    assert_eq!(audit, ["ok", "ok", "ok"]);
    assert_eq!(r.calls(), 0);
}

#[test]
fn a_typed_write_waits_for_the_pending_answer_while_a_read_still_runs() {
    let mut r = rig();
    r.run("stop build");
    assert!(r.panel.asking());
    r.panel.run_command("restart review");
    assert!(!r.panel.busy(), "refused at once");
    assert_eq!(r.panel.note(), Some("Hay una pregunta pendiente: responde sí o no primero."));
    r.run("agents");
    assert!(matches!(r.last(), Entry::Output { title, .. } if title == "Agentes (2)"), "{:?}", r.last());
    assert!(r.panel.asking(), "the question still waits");
    r.say("no");
    assert!(r.writes().is_empty(), "the declined stop did not affect a terminal");
    assert_eq!(r.audit("term_kill"), ["rejected"]);
    assert_eq!(r.calls(), 0);
}

#[test]
fn retry_resends_the_last_message_the_user_wrote_never_the_answer_to_a_question() {
    let mut r = rig();
    r.say("¿cómo va el build?");
    r.run("stop review");
    r.say("sí");
    assert_eq!(r.writes(), ["kill a2"]);
    let calls = r.calls();
    r.panel.run_command("retry");
    assert_eq!(r.panel.note(), Some("Reenviado: «¿cómo va el build?»."), "the «sí» answered the question; it is not a message");
    settle(&mut r.panel);
    assert_eq!(r.calls(), calls + 1, "the message went to the model again");
    assert_eq!(r.writes(), ["kill a2"], "nothing was typed again");
    // Words that are no answer, typed while a terminal stop waits, are a message: the model gets them, and so does /retry.
    r.run("stop build");
    r.say("mejor dime qué hace review");
    r.panel.run_command("retry");
    assert_eq!(r.panel.note(), Some("Reenviado: «mejor dime qué hace review»."));
    settle(&mut r.panel);
    assert_eq!(r.writes(), ["kill a2"]);
}

#[test]
fn help_prints_the_table_and_status_prints_what_is_known_without_asking_the_host() {
    let mut r = rig();
    let start = Instant::now();
    while r.panel.host.as_ref().and_then(assistant::HostObservation::seen).is_none() {
        assert!(start.elapsed() < Duration::from_secs(2), "the observation never ran");
        std::thread::sleep(Duration::from_millis(5));
    }
    r.panel.run_command("help");
    assert!(!r.panel.busy(), "/help prints at once");
    let (title, body) = output(&r.last());
    assert_eq!(title, "Comandos");
    for c in &crate::tui::commands::COMMANDS {
        assert!(body.contains(c.usage), "{} missing", c.usage);
    }
    assert!(body.contains("pulsa ? en el radar"));
    r.panel.run_command("status");
    assert!(!r.panel.busy(), "/status prints at once");
    let (title, body) = output(&r.last());
    assert_eq!(title, "Estado");
    let lines: Vec<&str> = body.lines().collect();
    assert!(lines[0].starts_with("Proveedor: ") && lines[0].contains(" · modelo: ") && lines[0].contains(" · esfuerzo: "), "{body}");
    assert_eq!(lines[1], "Host de terminales: 2 terminales (2 activas, 0 terminadas)", "a host that cannot tell whether it is up is not called connected");
    assert_eq!(lines[2], "Misiones de esta sesión: 0");
    assert_eq!(lines[3], "Pregunta pendiente: no");
    assert_eq!(lines[4], "Turno: ninguno");
    r.run("stop build");
    r.panel.run_command("status");
    let (_, body) = output(&r.last());
    assert_eq!(body.lines().nth(3), Some("Pregunta pendiente: sí, responde «sí» o «no»"), "{body}");
    assert!(!body.contains("caduca en"), "an open chat confirmation has no countdown: {body}");
    r.panel.run_command("help de más");
    assert_eq!(r.panel.note(), Some(usage_note("help").as_str()));
    assert_eq!(r.calls(), 0);
}

#[test]
fn without_a_chat_or_during_a_turn_a_command_is_refused_with_a_note_and_never_sent() {
    let mut bare = Panel::no_session();
    for (line, name) in [("agents", "agents"), ("tail x", "tail"), ("send x hola", "send"), ("mission C:/r t", "mission"), ("open x", "open")] {
        bare.run_command(line);
        assert_eq!(bare.note(), Some(format!("Sin chat no hay AETHER que ejecute /{name}.").as_str()), "{line}");
        assert!(!bare.busy());
    }
    bare.run_command("help");
    assert!(matches!(bare.log().entries().last(), Some(Entry::Output { title, .. }) if title == "Comandos"), "/help needs no chat");
    bare.run_command("status");
    assert!(matches!(bare.log().entries().last(), Some(Entry::Output { body, .. }) if body.starts_with("Proveedor: sin chat")));
    bare.run_command("send");
    assert_eq!(bare.note(), Some(usage_note("send").as_str()), "a bad line gets its usage first");

    let mut r = rig();
    assert_eq!(r.panel.submit("hola"), Submit::Sent);
    r.panel.run_command("missions");
    assert_eq!(r.panel.note(), Some(BUSY_NOTE), "one job at a time, like messages");
    settle(&mut r.panel);
    assert!(!r.entries().iter().any(|e| matches!(e, Entry::Output { .. })));
}

#[test]
fn seeing_writing_to_interrupting_and_stopping_an_agent_do_not_wait_for_the_turn() {
    let shown = |r: &Rig, title: &str| r.entries().iter().any(|e| matches!(e, Entry::Output { title: t, .. } if t.contains(title)));
    let mut r = rig_held();
    assert_eq!(r.panel.submit("hola"), Submit::Sent);
    until(&mut r, "the turn reached the model", |r| r.calls() == 1);
    r.panel.run_command("agents");
    until(&mut r, "the list", |r| shown(r, "gentes"));
    r.panel.run_command("send build corre los tests");
    until(&mut r, "the message", |r| shown(r, "/send"));
    assert_eq!(r.writes(), ["a1:corre los tests", "a1:\r"]);
    r.panel.run_command("interrupt build");
    until(&mut r, "the key", |r| shown(r, "/interrupt"));
    assert!(r.panel.busy() && !r.panel.cancelling, "the turn goes on untouched");
    // Closing a terminal still asks, and its card is answered while the turn runs.
    r.panel.run_command("stop review");
    // The card is announced just before the question is stored.
    until(&mut r, "the card", |r| r.panel.asking() && r.panel.engine.as_ref().unwrap().asks_beside());
    assert!(!r.writes().iter().any(|w| w.starts_with("kill")), "nothing before the yes: {:?}", r.writes());
    assert_eq!(r.panel.submit("sí"), Submit::Sent);
    until(&mut r, "the stop", |r| r.writes().iter().any(|w| w == "kill a2"));
    until(&mut r, "its outcome", |r| shown(r, "Confirmación"));
    assert!(r.panel.busy() && !r.panel.asking(), "the turn goes on, and no card is left open");
    assert_eq!(r.calls(), 1, "none of it reached the model");
    r.panel.escape();
    settle(&mut r.panel);
}

/// What is typed while the desktop is open is for it, but «para» is Ctrl+X, which stops both.
#[test]
fn a_typed_stop_cuts_the_turn_while_the_desktop_is_open() {
    let mut r = rig_held();
    let aether = r.panel._backend.as_ref().unwrap().aether.clone();
    assert_eq!(r.panel.submit("hola"), Submit::Sent);
    until(&mut r, "the turn reached the model", |r| r.calls() == 1);
    aether::pilot::at_work(&aether, "ordena mis notas", &[]);
    assert_eq!(r.panel.submit("para"), Submit::Sent);
    settle(&mut r.panel);
    until(&mut r, "the desktop stops too", |_| !aether.pilot_working());

    // Open to talk to it, and with nothing of its own to stop.
    assert_eq!(r.panel.submit("hola otra vez"), Submit::Sent);
    until(&mut r, "the next turn reached the model", |r| r.calls() == 2);
    assert!(aether.pilot_command("on").unwrap().contains("es para el escritorio"));
    // What it asks comes first: there «para» is the «no».
    let asked = aether::pilot::asks(&aether);
    assert_eq!(r.panel.submit("para"), Submit::Sent);
    assert!(!asked.join().unwrap() && r.panel.busy() && !r.panel.cancelling);
    assert_eq!(r.panel.submit("para"), Submit::Sent);
    settle(&mut r.panel);
    aether.pilot_command("off");
}

#[test]
fn the_choice_of_a_launch_closes_the_card_of_a_command_typed_beside_the_turn() {
    use crate::tui::{chat::Card, keys::Question};
    let answer = Arc::new(Mutex::new(None));
    let dictated = answer.clone();
    let mut r = rig_of(move |calls| Arc::new(Dictated(calls, dictated.clone())));
    assert_eq!(r.panel.submit("hazlo"), Submit::Sent);
    until(&mut r, "the turn reached the model", |r| r.calls() == 1);
    r.panel.run_command("stop review");
    until(&mut r, "the card", |r| r.panel.asking() && r.panel.engine.as_ref().unwrap().asks_beside());
    let start = serde_json::json!({"tool": "start_agent", "args": {"program": "codex", "folder": r.folder(), "task": "mejora el menú"}});
    *answer.lock().unwrap() = Some(serde_json::json!({"calls": [start]}).to_string());
    settle(&mut r.panel);
    assert!(r.panel.launch_selection().is_some(), "{:?}", r.entries());
    assert_eq!((r.panel.question_keys(), r.panel.log().card(), r.panel.asking()), (Question::None, Card::Closed, false), "its «sí» would launch instead of closing");
    assert!(r.writes().is_empty());
}

#[test]
fn mission_and_missions_are_two_commands_from_the_key_machine_to_the_panel() {
    let key = |c: KeyCode| KeyEvent::new_with_kind(c, KeyModifiers::NONE, KeyEventKind::Press);
    let enter = |line: &str| {
        let mut s = crate::tui::keys::State::default();
        s.handle(key(KeyCode::Char('i')));
        for c in line.chars() {
            s.handle(key(KeyCode::Char(c)));
        }
        s.handle(key(KeyCode::Enter))
    };
    let (Action::OpenChoice(mission), Action::Command(missions)) = (enter("/mission"), enter("/missions")) else { panic!("one lists the folders, the other the missions") };
    let mut r = rig();
    r.panel.run_command(&mission);
    assert_eq!(r.panel.note(), Some(usage_note("mission").as_str()), "/mission alone needs its repository and task");
    r.run(&missions);
    let (title, body) = output(&r.last());
    assert_eq!(title, "Misiones");
    assert!(body.contains("No hay misiones despachadas"), "{body}");
    r.run("diff nada");
    assert!(matches!(r.last(), Entry::Error(why) if why.ends_with("Uso: /diff <misión>")), "{:?}", r.last());
    let typed = format!("mission \"{}\" agrega un test", r.folder());
    r.run(&typed);
    assert!(matches!(r.last(), Entry::Error(why) if why.ends_with("Uso: /mission <repo> <tarea>")), "a folder that is not a git repository is refused: {:?}", r.last());
    assert!(!r.panel.asking() && r.writes().is_empty(), "nothing was asked or started");
    assert_eq!(r.calls(), 0);
}

#[test]
fn the_existing_commands_answer_as_before() {
    let mut r = rig();
    r.panel.run_command("login openai");
    assert!(r.panel.note().unwrap().contains("codex login"));
    r.panel.run_command("zzz");
    assert_eq!(r.panel.note(), Some(crate::tui::commands::unknown_note("zzz").as_str()));
    r.panel.run_command("clear");
    assert!(r.panel.note().unwrap().contains("limpiada"));
    assert!(!r.panel.busy() && r.calls() == 0);
}

// ---------- terminal-manager S14: the card of a real question ----------

#[test]
fn the_card_of_a_real_question_offers_its_keys_and_y_answers_it_exactly_as_typing_si() {
    use crate::tui::chat::Card;
    use crate::tui::keys::{Question, State};
    let key = |c: KeyCode| KeyEvent::new_with_kind(c, KeyModifiers::NONE, KeyEventKind::Press);
    let mut r = rig();
    r.run("stop build");
    assert_eq!(r.panel.question_keys(), Question::Plain, "the engine holds the question and no turn runs");
    assert_eq!(r.panel.log().card(), Card::Keys);
    assert!(r.writes().is_empty(), "the terminal is untouched before the user answers");
    // The key machine, told what the loop tells it, turns `y` on the empty input into the typed answer.
    let mut s = State::default();
    s.handle(key(KeyCode::Char('i')));
    s.question = r.panel.question_keys();
    let Action::Submit(answer) = s.handle(key(KeyCode::Char('y'))) else { panic!("an answer") };
    assert_eq!(answer, "sí");
    r.say(&answer);
    assert!(matches!(r.last(), Entry::Aether { text, .. } if text.starts_with("Hecho.")), "{:?}", r.last());
    assert_eq!(r.writes(), ["kill a1"]);
    assert_eq!(r.audit("term_kill"), ["ok"]);
    assert_eq!((r.panel.question_keys(), r.panel.log().card(), r.panel.asking()), (Question::None, Card::Closed, false));
    assert_eq!(r.calls(), 0, "neither the command nor its key reached the model");
    // `n` answers «no» the same way.
    r.run("stop review");
    s.question = r.panel.question_keys();
    let Action::Submit(answer) = s.handle(key(KeyCode::Char('n'))) else { panic!("an answer") };
    r.say(&answer);
    assert!(matches!(r.last(), Entry::Aether { text, .. } if text == "Cancelado. No hice nada."));
    assert_eq!(r.audit("term_kill"), ["rejected", "ok"], "newest first");
}

#[test]
fn prs_without_a_selected_project_says_so_and_with_a_plain_folder_answers_without_the_model() {
    let mut r = rig();
    r.run("prs");
    assert!(matches!(r.last(), Entry::Error(why) if why.starts_with("Sin proyecto seleccionado") && why.ends_with("Uso: /prs")), "{:?}", r.last());
    assert_eq!(r.calls(), 0);
    // A project that is no repository with a GitHub origin: answered by the client itself, gh never runs, no model call.
    r.run_scoped("prs", Some("t-a1"));
    let (title, body) = output(&r.last());
    assert_eq!(title, "Pull requests");
    assert!(body == "offline: consulta no disponible" || body.contains("no tiene un remoto de GitHub"), "{body}");
    assert_eq!(r.calls(), 0);
}
