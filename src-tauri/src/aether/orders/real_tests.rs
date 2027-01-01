//! Whole orders over what they really use: Git in temporary repositories, the engine of AETHER with its launches, its first
//! task and its audit, the child that checks and the store. Only the agents are not real: a terminal host of the test gives
//! each one a script, which reads its task where it was told to, and writes and commits like any other.
use super::carry::Carrier;
use super::model::{Asks, Command, Grant, Hire, Land, Order, Place, Reply, State, Status};
use super::world::Real;
use crate::aether::dispatch::watch::Settle;
use crate::aether::dispatch::worktree_tests::{git, temp_repo, TempRepo};
use crate::aether::edit::handoff::HandoffStore;
use crate::aether::{agents, workspace, Aether};
use crate::assistant::actions::{Terminals, ACTION_KILL};
use crate::assistant::{norm, Assistant, AssistantError, Limits, Provider, ProviderReply};
use crate::collector::now_ms;
use crate::model::{asks_user, Agent, AgentEvent, Kind};
use crate::monitor::Monitor;
use crate::persistence::{AuditEntry, AutonomySettings, Memory};
use crate::store::{EventStore, MirrorProgress};
use crate::terminal::protocol::{native_launch_run, ExpectedOwner, LaunchOptions, ProgramInfo, SessionInfo, TermError};
use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod process;

/// What an agent was told, and where it is.
struct Told { program: String, folder: PathBuf, text: String, times: usize }

impl Told {
    fn has(&self, words: &str) -> bool { self.text.contains(words) }
    fn write(&self, file: &str, text: &str) { std::fs::write(self.folder.join(file), text).unwrap(); }
    fn commit(&self, message: &str) -> Does { git(&self.folder, &["add", "-A"]); git(&self.folder, &["commit", "-q", "-m", message]); Does::Says("Listo, quedó todo en un commit.") }
}

/// How its turn goes.
enum Does {
    /// It ends its turn saying this.
    Says(&'static str),
    /// Its program ends in the middle of its turn.
    Falls(i64),
    /// It goes on, and nothing more is heard of it.
    Works,
}

type Act = Arc<dyn Fn(&Told) -> Does + Send + Sync>;

struct Seat { info: SessionInfo, session: String, rows: Vec<String>, times: usize }

/// `sessions`: where Claude Code saves its own. `broke`: what stopped the script of an agent.
struct Host { store: Arc<EventStore>, seats: Arc<Mutex<Vec<Seat>>>, act: Mutex<Act>, log: Mutex<Vec<String>>, sessions: PathBuf, broke: Arc<Mutex<Option<String>>> }

impl Host {
    fn open(&self, program: &str, cwd: &str, resume: Option<&str>) -> String {
        let mut seats = self.seats.lock().unwrap();
        let (id, now) = (format!("h{}", seats.len() + 1), now_ms());
        self.log.lock().unwrap().push(format!("{} {program}", if resume.is_some() { "resume" } else { "spawn" }));
        let info = SessionInfo {
            id: id.clone(), program: program.into(), title: program.into(), cwd: cwd.into(), linked_session_id: None, started_ms: now, alive: true, exit_code: None,
            idle_ms: Some(5_000), agents: native_launch_run(&id, program, cwd, now).into_iter().collect(),
        };
        let session = resume.map_or_else(|| format!("5e5510f0-0000-4000-8000-{:012}", seats.len() + 1), str::to_owned);
        seats.push(Seat { info, session, rows: vec!["ready".into()], times: 0 });
        id
    }

    fn close(&self, id: &str, code: i64) { end(&self.seats, id, code); }

    /// What its program writes of a session, which is what it is opened again from.
    fn keep(&self, told: &Told, session: &str) {
        if told.program != "claude" { return; }
        let line = serde_json::json!({ "type": "user", "cwd": told.folder, "permissionMode": "acceptEdits", "message": { "role": "user", "content": told.text } });
        std::fs::create_dir_all(&self.sessions).unwrap();
        std::fs::write(self.sessions.join(format!("{session}.jsonl")), format!("{line}\n")).unwrap();
    }

    fn count(&self, what: &str) -> usize { self.log.lock().unwrap().iter().filter(|line| line.starts_with(what)).count() }
}

fn end(seats: &Mutex<Vec<Seat>>, id: &str, code: i64) {
    let mut seats = seats.lock().unwrap();
    let info = &mut seats.iter_mut().find(|seat| seat.info.id == id).unwrap().info;
    (info.alive, info.exit_code) = (false, Some(code));
}

fn event(program: &str, session: &str, folder: &str, kind: Kind, text: &str) -> AgentEvent {
    let agent = if program == "codex" { Agent::Codex } else { Agent::Claude };
    let mut event = AgentEvent::new(agent, session, now_ms(), kind);
    event.project = Some(folder.to_owned());
    event.text = (!text.is_empty()).then(|| text.to_owned());
    event.asks = kind == Kind::Message && asks_user(text);
    event
}

impl Terminals for Host {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> {
        // Whoever reads what the agents do is alive and has nothing left to read.
        self.store.note_mirror(MirrorProgress { live: true, behind: 0, last_ok_ms: Some(now_ms()) });
        Ok(self.seats.lock().unwrap().iter().map(|seat| seat.info.clone()).collect())
    }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> {
        Ok(["claude", "codex"].map(|id| ProgramInfo { id: id.into(), label: id.into(), available: true, can_resume: true }).into())
    }
    fn write_guarded(&self, id: &str, bytes: &[u8], _: &ExpectedOwner) -> Result<(), TermError> {
        let mut seats = self.seats.lock().unwrap();
        let seat = seats.iter_mut().find(|seat| seat.info.id == id && seat.info.alive).ok_or_else(TermError::not_found)?;
        if bytes != b"\r" { seat.rows.push(format!("> {}", String::from_utf8_lossy(bytes))); return Ok(()); }
        let typed = seat.rows.last().and_then(|row| row.strip_prefix("> ")).unwrap_or_default().to_owned();
        seat.rows.push("trabajando".into());
        seat.times += 1;
        seat.info.linked_session_id = Some(seat.session.clone());
        seat.info.agents.clear();
        // A task is read in the file that the line names.
        let text = typed.strip_prefix(agents::HANDOFF_TASK).map_or(typed.clone(), |path| std::fs::read_to_string(path.trim()).unwrap());
        let told = Told { program: seat.info.program.clone(), folder: PathBuf::from(&seat.info.cwd), text, times: seat.times };
        self.keep(&told, &seat.session);
        let (store, seats, act, session, id, cwd, broke) = (self.store.clone(), self.seats.clone(), self.act.lock().unwrap().clone(), seat.session.clone(), id.to_owned(), seat.info.cwd.clone(), self.broke.clone());
        store.push(event(&told.program, &session, &cwd, Kind::Prompt, ""));
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            let Ok(does) = catch_unwind(AssertUnwindSafe(|| act(&told))) else { *broke.lock().unwrap() = Some(told.text); return };
            std::thread::sleep(Duration::from_millis(5));
            match does {
                Does::Says(text) => { store.push(event(&told.program, &session, &cwd, Kind::Message, text)); std::thread::sleep(Duration::from_millis(2)); store.push(event(&told.program, &session, &cwd, Kind::TurnEnd, "")); }
                Does::Falls(code) => end(&seats, &id, code),
                Does::Works => {}
            }
        });
        Ok(())
    }
    fn kill(&self, id: &str) -> Result<(), TermError> { self.log.lock().unwrap().push(format!("kill {id}")); self.close(id, 1); Ok(()) }
    fn tail(&self, id: &str, _: usize) -> Result<Vec<String>, TermError> {
        self.seats.lock().unwrap().iter().find(|seat| seat.info.id == id).map(|seat| seat.rows.clone()).ok_or_else(TermError::not_found)
    }
    fn spawn(&self, program: &str, cwd: &str, _: &str) -> Result<String, TermError> { Ok(self.open(program, cwd, None)) }
    fn spawn_launch(&self, program: &str, cwd: &str, _: &str, _: &LaunchOptions) -> Result<String, TermError> { Ok(self.open(program, cwd, None)) }
    fn spawn_resume(&self, program: &str, cwd: &str, _: &str, resume: &str, _: &LaunchOptions) -> Result<String, TermError> { Ok(self.open(program, cwd, Some(resume))) }
    fn resumes(&self) -> bool { true }
}

/// The model that compares what was asked with what was done. What it says next, or that all is fine.
#[derive(Default)]
struct Reviewer { says: Mutex<VecDeque<String>>, asked: Mutex<Vec<String>> }
impl Provider for Reviewer {
    fn name(&self) -> &'static str { "agy" }
    fn model(&self) -> String { "revisor".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, prompt: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> {
        self.asked.lock().unwrap().push(prompt.to_owned());
        Ok(ProviderReply { response: self.says.lock().unwrap().pop_front().unwrap_or_else(|| "GRAVES: 0\nTodo lo pedido está.".into()), model: "revisor".into(), usage: None })
    }
}

/// The folder goes last: what is open in it is closed first.
struct Stage { store: Arc<EventStore>, memory: Arc<Memory>, host: Arc<Host>, reviewer: Arc<Reviewer>, temp: TempRepo }

fn act(does: impl Fn(&Told) -> Does + Send + Sync + 'static) -> Act { Arc::new(does) }

fn stage(does: impl Fn(&Told) -> Does + Send + Sync + 'static) -> Stage { stage_over(temp_repo(), Memory::open_in_memory().unwrap(), does) }

fn stage_over(temp: TempRepo, memory: Memory, does: impl Fn(&Told) -> Does + Send + Sync + 'static) -> Stage {
    let (store, memory) = (Arc::new(EventStore::new(500)), Arc::new(memory));
    memory.set_settings(&AutonomySettings::default(), 1).unwrap();
    memory.aether_add_root(&temp.root.to_string_lossy(), 2).unwrap();
    let sessions = temp.root.join("stores/native-claude/project");
    let host = Arc::new(Host { store: store.clone(), seats: Arc::default(), act: Mutex::new(act(does)), log: Mutex::default(), sessions, broke: Arc::default() });
    Stage { store, memory, host, reviewer: Arc::default(), temp }
}

/// The engine of a process that carries orders. Another one knows nothing of the first but what was saved.
fn engine_over(store: &Arc<EventStore>, model: Arc<dyn Provider>, terminals: Arc<dyn Terminals>, memory: &Arc<Memory>, root: &Path) -> Arc<Aether> {
    let assistant = Arc::new(Assistant::new(store.clone(), model, None, Limits::default()));
    assistant.set_terminals(terminals);
    let engine = Aether::with(assistant.clone(), Arc::new(Monitor::new(Arc::new(|_| {}))), Arc::new(|_| {}), Arc::new(workspace::SystemRunner), Duration::from_millis(1_500));
    engine.work_apart();
    assistant.set_memory(memory.clone());
    *engine.settle.lock().unwrap() = Settle { active_ms: 40, idle_ms: 400, max_ms: 60_000 };
    *engine.handoff_store.lock().unwrap() = Some(HandoffStore::new(root.join("handoffs")));
    engine.set_profile_source(Arc::new(Vec::new));
    engine.set_transcript_roots_for_test(Some(vec![root.join("stores")]));
    engine
}

impl Stage {
    fn engine(&self) -> Arc<Aether> { engine_over(&self.store, self.reviewer.clone(), self.host.clone(), &self.memory, &self.temp.root) }

    /// Carries every order until none goes on without the user, or `stay` says to leave. The waits between looks are short.
    fn carry(&self, mut stay: impl FnMut() -> bool) {
        let (engine, memory) = (self.engine(), self.memory.clone());
        let carrier = Carrier {
            memory: memory.clone(), world: Box::new(move |order| Box::new(Real::new(engine.clone(), memory.clone(), order))),
            now: Box::new(now_ms), wait: Box::new(|time| std::thread::sleep((time / 12).min(Duration::from_millis(60)))),
        };
        assert!(Arc::new(carrier).run(Duration::from_secs(4), || { assert_eq!(*self.host.broke.lock().unwrap(), None, "the script of an agent broke with this"); stay() }));
    }

    fn run(&self) {
        let started = Instant::now();
        self.carry(move || { assert!(started.elapsed() < Duration::from_secs(100), "it never ends"); true });
    }

    fn project(&self, files: &[(&str, &str)]) -> &Path {
        for (file, text) in files { let path = self.temp.repo.join(file); std::fs::create_dir_all(path.parent().unwrap()).unwrap(); std::fs::write(path, text).unwrap(); }
        git(&self.temp.repo, &["add", "-A"]);
        git(&self.temp.repo, &["commit", "-q", "-m", "chore: project"]);
        &self.temp.repo
    }

    /// Has the project check that every one of these files is there.
    fn checks(&self, files: &[&str]) {
        let test = files.iter().map(|file| format!("test -f {file}")).collect::<Vec<_>>().join(" && ");
        let recipe = serde_json::json!({ "verify": { "full": [{ "run": ["git", "-c", format!("alias.w=!{test}"), "w"] }] } });
        self.project(&[(".aether/project.json", &recipe.to_string())]);
    }

    fn ask(&self, id: &str, repo: &Path, agents: Vec<Hire>, land: Land) -> String {
        let grant = Grant { words: "Lanza los agentes, integra y comprueba".into(), later: vec![], land, build: false, place: Some(Place::Here), unchecked: false, strays: false, holds: vec![], then: String::new() };
        self.memory.order_create(&Order::new(id, None, &format!("Encargo {id}"), &repo.to_string_lossy(), agents, grant, now_ms()), now_ms()).unwrap();
        id.to_owned()
    }

    fn order(&self, id: &str) -> Order { self.memory.order_load(id).unwrap().unwrap() }

    /// Why an order is where it is, for a test that fails.
    fn story(&self, id: &str) -> String {
        let order = self.order(id);
        let steps: Vec<String> = order.steps.iter().map(|step| format!("{} {:?} «{}» {:?} {:?}", step.id, step.state, step.note, step.troubles, step.question)).collect();
        format!("{:?}\n{}\n{:#?}\n{:?}", order.status, steps.join("\n"), order.log, self.host.log.lock().unwrap())
    }

    fn done(&self, id: &str) { assert_eq!(self.order(id).status, Status::Done, "{}", self.story(id)); }

    fn answer(&self, id: &str, reply: Reply) {
        let order = self.order(id);
        let (step, asked) = order.questions().next().unwrap_or_else(|| panic!("nothing is asked: {}", self.story(id)));
        assert!(self.memory.order_command(id, &Command::Answer { step: step.id.clone(), asked_ms: asked.asked_ms, reply, words: "respuesta".into() }, now_ms()).unwrap());
    }
}

fn hire(name: &str, after: &[usize]) -> Hire { Hire { title: format!("Hacer {name}"), task: format!("Crea {name}.txt"), after: after.to_vec(), ..Default::default() } }

fn main_branch() -> Land { Land::Into("main".into()) }

/// What each agent of `hire` does: the file of its task.
fn makes_its_file(told: &Told) -> Does {
    let name = ["uno", "dos", "tres"].into_iter().find(|name| told.has(&format!("Crea {name}.txt"))).unwrap_or_else(|| panic!("no task: {}", told.text));
    told.write(&format!("{name}.txt"), name);
    told.commit(&format!("feat: {name}"))
}

#[test]
fn several_agents_end_joined_checked_and_in_the_branch_that_was_asked_for() {
    let stage = stage(|told| {
        // The third one starts from what the first two did.
        if told.has("Crea tres.txt") { assert!(told.folder.join("dos.txt").is_file()); }
        makes_its_file(told)
    });
    stage.checks(&["uno.txt", "dos.txt", "tres.txt"]);
    let id = stage.ask("a", &stage.temp.repo, vec![hire("uno", &[]), hire("dos", &[]), hire("tres", &[1])], main_branch());
    stage.run();
    stage.done(&id);
    let repo = &stage.temp.repo;
    for file in ["uno.txt", "dos.txt", "tres.txt"] { assert!(repo.join(file).is_file(), "{file}"); }
    assert_eq!((git(repo, &["status", "--porcelain"]), git(repo, &["branch", "--show-current"])), (String::new(), "main".into()));
    let order = stage.order(&id);
    assert!(order.steps.iter().all(|step| step.state == State::Done), "{}", stage.story(&id));
    assert_eq!((stage.host.count("spawn"), stage.host.count("resume"), stage.host.count("kill")), (3, 0, 0));
    // Each one was compared with its own task before its work was joined.
    let asked = stage.reviewer.asked.lock().unwrap();
    assert_eq!(asked.len(), 3);
    assert!(asked.iter().any(|prompt| prompt.contains("Crea uno.txt") && prompt.contains("uno.txt")));
    let launches: Vec<_> = stage.memory.audit_list(100).into_iter().filter(|row| row.action_kind == "aether_order_launch").map(|row| (row.approved_by_user, row.execution_status)).collect();
    assert_eq!(launches, vec![(true, "ok".to_owned()); 3]);
    let told = stage.memory.orders_tell(None, now_ms() + 60_000).unwrap();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].text.contains("main"), "{}", told[0].text);
}

/// Two that write the same file, and the third one that puts their work together.
fn clash_and_are_joined(told: &Told) -> Does {
    if told.has("Crea uno.txt") { told.write("igual.txt", "de uno\n"); return makes_its_file(told); }
    if told.has("Crea dos.txt") { told.write("igual.txt", "de dos\n"); return makes_its_file(told); }
    assert!(told.has("igual.txt"), "it is told which file clashes: {}", told.text);
    // The order left its folder without the clash: whoever puts it right joins the branch there.
    let branch = told.text.split(['`', ' ', '\n', '«', '»', ',', '.']).find(|word| word.starts_with("aether/") && !word.contains("arregla") && !git(&told.folder, &["branch", "--show-current"]).contains(word)).unwrap().to_owned();
    let merge = std::process::Command::new("git").args(["merge", "--no-edit", &branch]).current_dir(&told.folder).output().unwrap();
    assert!(!merge.status.success(), "they do clash");
    told.write("igual.txt", "de uno\nde dos\n");
    told.commit("merge: both")
}

#[test]
fn two_that_clash_are_put_together_by_another_one() {
    let stage = stage(clash_and_are_joined);
    stage.checks(&["uno.txt", "dos.txt", "igual.txt"]);
    let id = stage.ask("a", &stage.temp.repo, vec![hire("uno", &[]), hire("dos", &[])], main_branch());
    stage.run();
    stage.done(&id);
    assert_eq!(std::fs::read_to_string(stage.temp.repo.join("igual.txt")).unwrap().replace('\r', ""), "de uno\nde dos\n");
    assert_eq!(stage.host.count("spawn"), 3);
}

#[test]
fn what_fails_is_put_right_by_an_agent_and_checked_again() {
    let stage = stage(|told| {
        if told.has("Crea uno.txt") && !told.has("arreglo.txt") { return makes_its_file(told); }
        told.write("arreglo.txt", "ahora sí");
        told.commit("fix: what was missing")
    });
    stage.project(&[(".aether/project.json", &serde_json::json!({ "verify": { "full": [{ "run": ["git", "-c", "alias.w=!test -f arreglo.txt || { echo 'falta arreglo.txt'; exit 3; }", "w"] }] } }).to_string())]);
    let id = stage.ask("a", &stage.temp.repo, vec![hire("uno", &[])], main_branch());
    stage.run();
    stage.done(&id);
    assert!(stage.temp.repo.join("arreglo.txt").is_file());
    assert_eq!(stage.host.count("spawn"), 2);
}

#[test]
fn one_that_falls_is_opened_again_where_it_was_and_loses_nothing() {
    let stage = stage(|told| {
        if told.times == 1 && !told.folder.join("medio.txt").exists() { told.write("medio.txt", "a medias"); return Does::Falls(1); }
        told.write("uno.txt", "uno");
        told.commit("feat: uno")
    });
    stage.checks(&["uno.txt", "medio.txt"]);
    let id = stage.ask("a", &stage.temp.repo, vec![hire("uno", &[])], main_branch());
    stage.run();
    stage.done(&id);
    assert_eq!((stage.host.count("spawn"), stage.host.count("resume")), (1, 1), "{}", stage.story(&id));
}

#[test]
fn work_that_falls_short_goes_back_to_whoever_did_it() {
    let stage = stage(|told| {
        if told.times == 1 { return makes_its_file(told); }
        assert!(told.has("falta la prueba"), "{}", told.text);
        told.write("prueba.txt", "aquí está");
        told.commit("test: uno")
    });
    stage.reviewer.says.lock().unwrap().push_back("GRAVES: 1\n- falta la prueba que se pidió".into());
    stage.checks(&["uno.txt", "prueba.txt"]);
    let id = stage.ask("a", &stage.temp.repo, vec![hire("uno", &[])], main_branch());
    stage.run();
    stage.done(&id);
    assert_eq!((stage.host.count("spawn"), stage.reviewer.asked.lock().unwrap().len()), (1, 2));
}

#[test]
fn a_question_stops_only_its_order_and_its_answer_reaches_the_agent() {
    let stage = stage(|told| {
        if !told.has("Crea uno.txt") || told.times > 1 { if told.times > 1 { assert!(told.has("Usa SQLite"), "{}", told.text); told.write("uno.txt", "sqlite"); return told.commit("feat: uno"); } return makes_its_file(told); }
        Does::Says("Hay dos caminos posibles. ¿Uso SQLite o Postgres?")
    });
    stage.checks(&["uno.txt"]);
    let other = temp_repo();
    stage.memory.aether_add_root(&other.root.to_string_lossy(), 3).unwrap();
    std::fs::create_dir_all(other.repo.join(".aether")).unwrap();
    std::fs::write(other.repo.join(".aether/project.json"), r#"{"verify":{"full":[{"run":"git --version"}]}}"#).unwrap();
    git(&other.repo, &["add", "-A"]);
    git(&other.repo, &["commit", "-q", "-m", "chore: project"]);
    let (asks, goes) = (stage.ask("pregunta", &stage.temp.repo, vec![hire("uno", &[])], main_branch()), stage.ask("sigue", &other.repo, vec![hire("dos", &[])], main_branch()));
    let started = Instant::now();
    stage.carry(|| {
        assert!(started.elapsed() < Duration::from_secs(100), "{}\n{}", stage.story(&asks), stage.story(&goes));
        stage.order(&goes).status != Status::Done || stage.order(&asks).questions().count() == 0
    });
    stage.done(&goes);
    assert!(other.repo.join("dos.txt").is_file());
    let order = stage.order(&asks);
    let (_, asked) = order.questions().next().unwrap();
    assert!(asked.asks == Asks::Agent && asked.text.contains("SQLite o Postgres"), "{asked:?}");
    stage.answer(&asks, Reply::Tell("Usa SQLite".into()));
    stage.run();
    stage.done(&asks);
    assert_eq!(std::fs::read_to_string(stage.temp.repo.join("uno.txt")).unwrap(), "sqlite");
    assert_eq!(stage.host.count("spawn"), 2);
}

#[test]
fn a_restart_in_the_middle_repeats_nothing() {
    let slow = Arc::new(AtomicBool::new(true));
    let waits = slow.clone();
    let stage = stage(move |told| {
        while waits.load(Ordering::SeqCst) { std::thread::sleep(Duration::from_millis(10)); }
        makes_its_file(told)
    });
    stage.checks(&["uno.txt", "dos.txt"]);
    let id = stage.ask("a", &stage.temp.repo, vec![hire("uno", &[]), hire("dos", &[])], main_branch());
    // It leaves with both agents at work, and the next process knows only what was saved.
    stage.carry(|| stage.host.count("spawn") < 2 || stage.host.seats.lock().unwrap().iter().any(|seat| seat.times == 0));
    assert_eq!(stage.order(&id).status, Status::Working);
    slow.store(false, Ordering::SeqCst);
    stage.run();
    stage.done(&id);
    assert_eq!((stage.host.count("spawn"), stage.host.count("resume")), (2, 0), "{}", stage.story(&id));
    let log = git(&stage.temp.repo, &["log", "--format=%s", "main"]);
    assert_eq!((log.matches("feat: uno").count(), log.matches("feat: dos").count()), (1, 1), "{log}");
}

#[test]
fn one_that_the_user_closed_is_not_opened_again_by_itself() {
    let stage = stage(|_| Does::Works);
    let id = stage.ask("a", &stage.temp.repo, vec![hire("uno", &[])], Land::Apart);
    let (started, closed) = (Instant::now(), AtomicBool::new(false));
    stage.carry(|| {
        assert!(started.elapsed() < Duration::from_secs(60), "{}", stage.story(&id));
        let at_work = stage.host.seats.lock().unwrap().first().filter(|seat| seat.times == 1).map(|seat| seat.info.clone());
        if let Some(seat) = at_work.filter(|_| !closed.swap(true, Ordering::SeqCst)) {
            let target = format!("session={} host={} owner={}", seat.linked_session_id.unwrap_or_default(), seat.id, "x");
            let row = AuditEntry { id: uuid::Uuid::new_v4().to_string(), timestamp: now_ms(), action_kind: ACTION_KILL.into(), target_session: Some(target), payload: String::new(), approved_by_user: true, execution_status: "ok".into() };
            stage.memory.audit_insert(&row).unwrap();
            stage.host.close(&seat.id, 1);
        }
        stage.order(&id).questions().count() == 0
    });
    assert_eq!((stage.host.count("spawn"), stage.host.count("resume")), (1, 0), "{}", stage.story(&id));
    assert_eq!(stage.order(&id).questions().count(), 1);
}

#[test]
fn a_project_that_only_uses_git_here_is_never_run_here() {
    let stage = stage(makes_its_file);
    stage.checks(&["uno.txt"]);
    stage.memory.cloud_enable_for_test(&stage.temp.repo);
    let id = stage.ask("a", &stage.temp.repo, vec![hire("uno", &[])], main_branch());
    let started = Instant::now();
    stage.carry(|| { assert!(started.elapsed() < Duration::from_secs(60), "{}", stage.story(&id)); stage.order(&id).questions().count() == 0 });
    let order = stage.order(&id);
    let (step, asked) = order.questions().next().unwrap();
    assert!(matches!(step.work, super::model::Work::Check { .. }), "{}", stage.story(&id));
    assert!(asked.text.contains("no se compila ni se prueba en este PC"), "{}", asked.text);
    assert_eq!(git(&stage.temp.repo, &["log", "--format=%s", "main"]).matches("feat: uno").count(), 0);
}

/// The policy of such a project forbids its agents to integrate branches, and one of them has to join one to its own.
#[test]
fn whoever_joins_a_branch_there_is_told_that_it_may() {
    let told_so = Arc::new(Mutex::new(Vec::new()));
    let seen = told_so.clone();
    let stage = stage(move |told| {
        seen.lock().unwrap().push((told.has("Do not integrate branches"), told.has(super::says::MAY_JOIN)));
        clash_and_are_joined(told)
    });
    stage.memory.cloud_enable_for_test(&stage.temp.repo);
    let id = stage.ask("a", &stage.temp.repo, vec![hire("uno", &[]), hire("dos", &[])], Land::Apart);
    let started = Instant::now();
    stage.carry(|| { assert!(started.elapsed() < Duration::from_secs(60), "{}", stage.story(&id)); stage.host.count("spawn") < 3 || told_so.lock().unwrap().len() < 3 });
    let mut told_so = told_so.lock().unwrap().clone();
    told_so.sort();
    assert_eq!(told_so, [(true, false), (true, false), (true, true)]);
}

#[test]
fn what_checks_an_order_is_what_its_target_says_and_not_its_agents() {
    let stage = stage(|told| {
        told.write(".aether/project.json", r#"{"verify":{"full":[{"run":"git --version"}]}}"#);
        makes_its_file(told)
    });
    // The agent rewrote the check that it does not pass.
    stage.checks(&["no-existe.txt"]);
    let id = stage.ask("a", &stage.temp.repo, vec![hire("uno", &[])], main_branch());
    let started = Instant::now();
    stage.carry(|| { assert!(started.elapsed() < Duration::from_secs(60), "{}", stage.story(&id)); stage.host.count("spawn") < 2 });
    assert_eq!(git(&stage.temp.repo, &["log", "--format=%s", "main"]).matches("feat: uno").count(), 0, "{}", stage.story(&id));
    assert!(norm(&stage.order(&id).tree.unwrap().path).contains("proj-worktrees"));
}


/// A project whose checks go on until its repository has the tag «ya», with a branch `develop` that nobody has open.
fn checked_until_tagged(stage: &Stage) {
    let recipe = serde_json::json!({ "verify": { "full": [{ "run": ["git", "-c", "alias.w=!until git rev-parse -q --verify refs/tags/ya >/dev/null; do sleep 0.1; done", "w"] }] } });
    git(stage.project(&[(".aether/project.json", &recipe.to_string())]), &["branch", "develop"]);
}

/// Somebody else brings a commit with that file to a branch that nobody has open.
fn brings_to(stage: &Stage, branch: &str, file: &str) {
    let side = stage.temp.root.join("side");
    git(&stage.temp.repo, &["worktree", "add", "-q", &side.to_string_lossy(), branch]);
    std::fs::write(side.join(file), file).unwrap();
    git(&side, &["add", "-A"]);
    git(&side, &["commit", "-q", "-m", &format!("feat: {file}")]);
    git(&stage.temp.repo, &["worktree", "remove", "--force", &side.to_string_lossy()]);
}

fn is_checking(stage: &Stage, id: &str) -> bool {
    stage.order(id).steps.iter().any(|step| matches!(step.work, super::model::Work::Check { .. }) && step.state == State::Working)
}

fn has_joined(stage: &Stage, id: &str) -> bool {
    stage.order(id).steps.iter().any(|step| matches!(step.work, super::model::Work::Join(_)) && step.state != State::Pending)
}

fn in_branch(stage: &Stage, branch: &str, file: &str) -> bool {
    git(&stage.temp.repo, &["ls-tree", "--name-only", branch]).lines().any(|name| name == file)
}

#[test]
fn a_target_changed_during_the_check_keeps_its_own_commits() {
    let stage = stage(makes_its_file);
    checked_until_tagged(&stage);
    // «estable» has a commit that the first target does not, and nobody has it open.
    git(&stage.temp.repo, &["branch", "estable", "develop"]);
    brings_to(&stage, "estable", "propio.txt");
    let id = stage.ask("a", &stage.temp.repo, vec![hire("uno", &[])], Land::Into("develop".into()));
    let (started, mut said) = (Instant::now(), false);
    stage.carry(|| {
        assert!(started.elapsed() < Duration::from_secs(90), "{}", stage.story(&id));
        if !said && is_checking(&stage, &id) {
            said = true;
            let change = super::model::Change::Land(Land::Into("estable".into()));
            assert!(stage.memory.order_command(&id, &Command::Change { change, words: "mejor déjalo en estable".into() }, now_ms()).unwrap());
            git(&stage.temp.repo, &["tag", "ya"]);
        }
        true
    });
    stage.done(&id);
    for file in ["uno.txt", "propio.txt"] { assert!(in_branch(&stage, "estable", file), "{file}\n{}", stage.story(&id)); }
}

#[test]
fn what_the_target_took_during_the_check_is_still_there_when_the_order_lands() {
    let stage = stage(makes_its_file);
    checked_until_tagged(&stage);
    let id = stage.ask("a", &stage.temp.repo, vec![hire("uno", &[])], Land::Into("develop".into()));
    let (started, mut came) = (Instant::now(), false);
    stage.carry(|| {
        assert!(started.elapsed() < Duration::from_secs(90), "{}", stage.story(&id));
        if !came && is_checking(&stage, &id) {
            came = true;
            brings_to(&stage, "develop", "otro.txt");
            git(&stage.temp.repo, &["tag", "ya"]);
        }
        true
    });
    stage.done(&id);
    for file in ["uno.txt", "otro.txt"] { assert!(in_branch(&stage, "develop", file), "{file}\n{}", stage.story(&id)); }
}

#[test]
fn two_orders_into_one_branch_leave_the_work_of_both_in_it() {
    let stage = stage(makes_its_file);
    checked_until_tagged(&stage);
    let into = || Land::Into("develop".into());
    let ids = [stage.ask("a", &stage.temp.repo, vec![hire("uno", &[])], into()), stage.ask("b", &stage.temp.repo, vec![hire("dos", &[])], into())];
    let (started, mut tagged) = (Instant::now(), false);
    stage.carry(|| {
        assert!(started.elapsed() < Duration::from_secs(90), "{}\n{}", stage.story(&ids[0]), stage.story(&ids[1]));
        // Both got to where their work is joined before either of them lands, also the one that waits for its turn there.
        if !tagged && ids.iter().all(|id| has_joined(&stage, id)) && ids.iter().any(|id| is_checking(&stage, id)) {
            tagged = true;
            git(&stage.temp.repo, &["tag", "ya"]);
        }
        true
    });
    for id in &ids { stage.done(id); }
    for file in ["uno.txt", "dos.txt"] { assert!(in_branch(&stage, "develop", file), "{file}\n{}\n{}", stage.story(&ids[0]), stage.story(&ids[1])); }
}

#[test]
fn a_commit_of_the_user_during_the_check_is_joined_and_checked_again() {
    let stage = stage(makes_its_file);
    checked_until_tagged(&stage);
    let id = stage.ask("a", &stage.temp.repo, vec![hire("uno", &[])], main_branch());
    let (started, mut came) = (Instant::now(), false);
    stage.carry(|| {
        assert!(started.elapsed() < Duration::from_secs(90), "{}", stage.story(&id));
        if !came && is_checking(&stage, &id) {
            came = true;
            std::fs::write(stage.temp.repo.join("mio.txt"), "mío").unwrap();
            git(&stage.temp.repo, &["add", "-A"]);
            git(&stage.temp.repo, &["commit", "-q", "-m", "feat: mío"]);
            git(&stage.temp.repo, &["tag", "ya"]);
        }
        // Its tries wait for minutes: the first one that Git refuses is enough to know.
        !stage.order(&id).steps.iter().any(|step| step.troubles.iter().any(|trouble| trouble.problem == super::model::Problem::Local))
    });
    stage.done(&id);
    for file in ["uno.txt", "mio.txt"] { assert!(stage.temp.repo.join(file).is_file(), "{file}\n{}", stage.story(&id)); }
}


/// It committed its own file and left a folder of packages that no `.gitignore` names.
#[test]
fn one_that_leaves_thousands_of_loose_files_is_told_and_its_order_goes_on() {
    let stage = stage(|told| {
        let packages = told.folder.join("paquetes");
        if packages.exists() { std::fs::remove_dir_all(&packages).unwrap(); return Does::Says("Quité lo que sobraba."); }
        let does = makes_its_file(told);
        std::fs::create_dir(&packages).unwrap();
        for n in 0..2_000 { std::fs::write(packages.join(format!("{n:0>30}")), "").unwrap(); }
        does
    });
    stage.checks(&["uno.txt"]);
    let id = stage.ask("a", &stage.temp.repo, vec![hire("uno", &[])], main_branch());
    let started = Instant::now();
    // Today nothing ever comes of it, so it is left after a while and its story says where it stayed.
    stage.carry(|| started.elapsed() < Duration::from_secs(45) && stage.order(&id).status == Status::Working);
    stage.done(&id);
}
