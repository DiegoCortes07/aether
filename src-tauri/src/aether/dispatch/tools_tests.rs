//! The dispatch tools end to end: a scripted model, a fake terminal host, and real git in synthetic repositories
//! under the system temp folder (odd/tasks/aether-dispatch.md, S1-S3).
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::watch::Settle;
use super::worktree_tests::{git, temp_repo, TempRepo};
use crate::aether::protocol::Call;
use crate::aether::{workspace, Aether, AetherEvent, ToolOutcome};
use crate::assistant::actions::launch::Recommended;
use crate::assistant::actions::Terminals;
use crate::assistant::{Assistant, AssistantError, Limits, Provider, ProviderReply};
use crate::monitor::Monitor;
use crate::persistence::{AutonomySettings, Memory};
use crate::store::EventStore;
use crate::terminal::protocol::{ExpectedOwner, ProgramInfo, SessionInfo, TermError};

/// Answers with the next canned reply (the last one repeats) and remembers every prompt.
struct Script { replies: Mutex<VecDeque<String>>, prompts: Mutex<Vec<String>> }
impl Provider for Script {
    fn name(&self) -> &'static str { "agy" }
    fn model(&self) -> String { "script".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, prompt: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> {
        self.prompts.lock().unwrap().push(prompt.to_owned());
        let mut q = self.replies.lock().unwrap();
        let r = if q.len() > 1 { q.pop_front().unwrap() } else { q.front().cloned().unwrap_or_default() };
        Ok(ProviderReply { response: r, model: "script".into(), usage: None })
    }
}

/// A host whose new terminals are quiet (ready for their first instruction) and alive until told otherwise.
struct Host {
    log: Mutex<Vec<String>>,
    spawned: Mutex<Vec<(String, String)>>,
    alive: AtomicBool,
    idle: AtomicU64,
    active_polls: AtomicU64,
    fail_spawn: AtomicBool,
    tail: Mutex<Vec<String>>,
    /// Every `spawn_launch` (a start that carried a choice), as `program cwd model/effort/profile`.
    launches: Mutex<Vec<String>>,
    launch_error: Mutex<Option<TermError>>,
    web_grant: Mutex<Option<crate::terminal::protocol::MissionWeb>>,
    /// A host of another build: `spawn_launch` refuses with this only when the start asks for the shared Cargo directory.
    shared_refusal: Mutex<Option<TermError>>,
    sessions: Mutex<Option<Vec<SessionInfo>>>,
    listings: AtomicU64,
    // Tests that require a particular launched program can make the default listing report it.
    listed_program: Mutex<Option<&'static str>>,
    spawned_programs: Mutex<std::collections::HashMap<String, String>>,
    input_error: Mutex<Option<TermError>>,
    write_attempts: AtomicU64,
    fail_enter: AtomicBool,
    link_on_write: Mutex<Option<SessionInfo>>,
    /// What the program in the terminal does with each accepted write (its screen, its idle clock). By default it
    /// shows typed text in its input, as every agent's does.
    on_write: Mutex<Option<Reaction>>,
    /// The screen the host draws, when this fake host draws one (`None`: a host older than `screen`).
    screen: Mutex<Option<Vec<String>>>,
    /// What the host of another build would adapt for a launch, as the read-only compatibility check reports it.
    compat_adaptations: Mutex<Vec<crate::terminal::protocol::LaunchAdaptation>>,
}
type Reaction = Box<dyn FnMut(&Host, &[u8]) + Send>;
impl Terminals for Host {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> {
        self.listings.fetch_add(1, Ordering::SeqCst);
        if let Some(sessions) = self.sessions.lock().unwrap().clone() { return Ok(sessions); }
        let program = *self.listed_program.lock().unwrap();
        let programs = self.spawned_programs.lock().unwrap().clone();
        let idle = self.idle.load(Ordering::SeqCst);
        if idle == 0 { self.active_polls.fetch_add(1, Ordering::SeqCst); }
        Ok(self.spawned.lock().unwrap().iter().map(|(id, cwd)| SessionInfo {
            id: id.clone(), program: program.map(str::to_owned).or_else(|| programs.get(id).cloned()).unwrap_or_else(|| "claude".into()), title: "t".into(), cwd: cwd.clone(), linked_session_id: Some(format!("radar-{id}")),
            started_ms: 2, alive: self.alive.load(Ordering::SeqCst), exit_code: (!self.alive.load(Ordering::SeqCst)).then_some(0),
            idle_ms: Some(idle), agents: vec![],
        }).collect())
    }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> {
        let mut programs = vec![
            ProgramInfo { id: "claude".into(), label: "Claude Code".into(), available: true, can_resume: true },
            ProgramInfo { id: "codex".into(), label: "Codex".into(), available: true, can_resume: true },
            ProgramInfo { id: "agy".into(), label: "Antigravity CLI".into(), available: *self.listed_program.lock().unwrap() == Some("agy"), can_resume: false },
            ProgramInfo { id: "gentle-shell".into(), label: "Gentle Shell".into(), available: true, can_resume: true },
            ProgramInfo { id: "shell".into(), label: "Consola".into(), available: true, can_resume: false },
        ];
        if *self.listed_program.lock().unwrap() == Some("opencode") {
            programs.push(ProgramInfo { id: "opencode".into(), label: "OpenCode".into(), available: true, can_resume: true });
        }
        Ok(programs)
    }
    fn write_guarded(&self, id: &str, bytes: &[u8], owner: &ExpectedOwner) -> Result<(), TermError> {
        self.write_attempts.fetch_add(1, Ordering::SeqCst);
        if let Some(linked) = self.link_on_write.lock().unwrap().take() {
            *self.sessions.lock().unwrap() = Some(vec![linked]);
        }
        if let Some(sessions) = self.sessions.lock().unwrap().as_ref() {
            if !sessions.iter().any(|s| s.id == id && crate::terminal::protocol::accepts_owner(s, owner)) {
                return Err(TermError::not_found());
            }
        }
        if bytes == b"\r" && self.fail_enter.load(Ordering::SeqCst) { return Err(TermError::io()); }
        if let Some(error) = self.input_error.lock().unwrap().clone() { return Err(error); }
        self.log.lock().unwrap().push(format!("{id}:{}", String::from_utf8_lossy(bytes)));
        match self.on_write.lock().unwrap().as_mut() {
            Some(react) => react(self, bytes),
            None if bytes != b"\r" => self.tail.lock().unwrap().push(format!("> {}", String::from_utf8_lossy(bytes))),
            None => {}
        }
        Ok(())
    }
    fn kill(&self, id: &str) -> Result<(), TermError> { self.log.lock().unwrap().push(format!("kill {id}")); Ok(()) }
    fn tail(&self, _: &str, _: usize) -> Result<Vec<String>, TermError> { Ok(self.tail.lock().unwrap().clone()) }
    fn screen(&self, _: &str) -> Result<Vec<String>, TermError> { self.screen.lock().unwrap().clone().ok_or_else(TermError::bad_request) }
    fn launch_adaptations(&self, _: &str, _: &crate::terminal::protocol::LaunchOptions) -> Vec<crate::terminal::protocol::LaunchAdaptation> {
        self.compat_adaptations.lock().unwrap().clone()
    }
    fn spawn(&self, program: &str, cwd: &str, _: &str) -> Result<String, TermError> {
        if self.fail_spawn.load(Ordering::SeqCst) { return Err(TermError::new("spawn_failed", "no")); }
        let id = format!("n{}", self.spawned.lock().unwrap().len() + 1);
        self.log.lock().unwrap().push(format!("spawn {program} {cwd}"));
        self.spawned_programs.lock().unwrap().insert(id.clone(), program.to_owned());
        self.spawned.lock().unwrap().push((id.clone(), cwd.to_owned()));
        Ok(id)
    }
    fn spawn_launch(&self, program: &str, cwd: &str, title: &str, o: &crate::terminal::protocol::LaunchOptions) -> Result<String, TermError> {
        if let Some(e) = self.launch_error.lock().unwrap().clone() { return Err(e); }
        if o.shared_cargo_target { if let Some(e) = self.shared_refusal.lock().unwrap().clone() { return Err(e); } }
        *self.web_grant.lock().unwrap() = o.mission_web.clone();
        // A host-only web grant requires spawn_launch but isn't a user model selection.
        let choices = crate::terminal::protocol::LaunchOptions { mission_web: None, ..o.clone() };
        if o.shared_cargo_target && choices.is_empty() {
            let id = self.spawn(program, cwd, title)?;
            self.log.lock().unwrap().push(format!("shared Cargo target {cwd}"));
            return Ok(id);
        }
        let id = format!("n{}", self.spawned.lock().unwrap().len() + 1);
        let mode = o.mode.map(|mode| format!(" /{}", mode.as_str())).unwrap_or_default();
        self.launches.lock().unwrap().push(format!("{program} {cwd} {:?}/{:?}/{:?}{mode}", o.model, o.effort, o.profile));
        self.spawned_programs.lock().unwrap().insert(id.clone(), program.to_owned());
        self.spawned.lock().unwrap().push((id.clone(), cwd.to_owned()));
        Ok(id)
    }
}

struct Rig { aether: Arc<Aether>, host: Arc<Host>, memory: Arc<Memory>, events: Arc<Mutex<Vec<AetherEvent>>>, script: Arc<Script>, t: TempRepo, store: Arc<EventStore> }
impl Rig {
    fn says(&self) -> Vec<String> {
        self.events.lock().unwrap().iter().filter_map(|e| if let AetherEvent::Say { text, .. } = e { Some(text.clone()) } else { None }).collect()
    }
    fn model(&self, replies: &[String]) { *self.script.replies.lock().unwrap() = replies.iter().cloned().collect(); }
    fn repo(&self) -> String { self.t.repo.to_string_lossy().into_owned() }
}

fn rig() -> Rig { rig_with_project_root(false) }

#[path = "natural_comparison_tests.rs"]
mod natural_comparison_tests;

#[test]
fn comparison_launch_asks_once_for_two_models_and_records_the_same_assignment() {
    use crate::aether::{direct::Direct, edit::handoff::HandoffStore};
    let r = rig();
    let store = HandoffStore::new(r.t.root.join("runtime"));
    *r.aether.handoff_store.lock().unwrap() = Some(store.clone());
    r.aether.select_launch_model.store(true, Ordering::SeqCst);
    let task = "Corrige el menú | El menú abre con Enter";
    let call = Call { tool: "compare_missions".into(), args: serde_json::json!({
        "repo": r.repo(), "model": "opus", "other_model": "gpt-6.2-astra", "task": task
    }) };
    let Direct::Asked(question) = r.aether.run_direct(&call).unwrap() else { panic!("expected one confirmation") };
    for word in ["opus", "gpt-6.2-astra", "Corrige el menú", "El menú abre con Enter"] {
        assert!(question.contains(word), "{word}: {question}");
    }
    assert!(!r.t.root.join("proj-worktrees").exists());
    assert!(r.host.spawned.lock().unwrap().is_empty());
    assert!(r.memory.mission_briefs().is_empty());
    let reply = r.aether.say("sí").unwrap().reply;
    let saved = r.memory.mission_briefs();
    assert_eq!(saved.len(), 2, "{reply}");
    assert_ne!(saved[0].worktree, saved[1].worktree);
    assert_ne!(saved[0].branch, saved[1].branch);
    assert_eq!(saved[0].objective, "Corrige el menú");
    let handoff = |i: usize| std::fs::read_to_string(store.path_for(&saved[i].id).unwrap()).unwrap();
    assert_eq!(handoff(0), handoff(1));
    assert!(handoff(0).contains("El menú abre con Enter"));
    // handoffs-con-contexto S1: both are told where the work starts from, and nothing that tells one from the other.
    assert!(handoff(0).contains("## project\n\n- Repositorio: proj (`") && handoff(0).contains("`).\n- Tu rama parte de `main` en el commit `"), "{}", handoff(0));
    for brief in &saved { assert!(!handoff(0).contains(&brief.branch) && !handoff(0).contains(&brief.worktree), "{}", handoff(0)); }
    for brief in &saved {
        assert_eq!(git(std::path::Path::new(&brief.worktree), &["rev-parse", "HEAD"]), git(&r.t.repo, &["rev-parse", "HEAD"]));
        std::fs::write(std::path::Path::new(&brief.worktree).join("README.md"), format!("# {}\n", brief.id)).unwrap();
    }
    let launches = r.host.launches.lock().unwrap().clone();
    assert!(launches.len() == 2 && launches[0].contains("opus") && launches[1].contains("gpt-6.2-astra"), "{launches:?}");
    let read = Call { tool: "mission_comparison".into(), args: serde_json::json!({"mission": saved[1].slug}) };
    let Direct::Answer(result) = r.aether.run_direct(&read).unwrap() else { panic!("missing comparison") };
    let group: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(group["candidates"].as_array().unwrap().len(), 2);
    assert_eq!(group["acceptance"], "El menú abre con Enter");
    for candidate in group["candidates"].as_array().unwrap() {
        let id = candidate["id"].as_str().unwrap();
        assert!(candidate["patch"].as_str().unwrap().contains(&format!("+# {id}")), "{candidate}");
    }
    assert!(group["verdict"].as_str().unwrap().contains("No hay evidencia suficiente"));
    let status = Call { tool: "mission_status".into(), args: serde_json::json!({"mission": saved[0].id}) };
    let Direct::Answer(status) = r.aether.run_direct(&status).unwrap() else { panic!("missing status") };
    assert!(status.contains("misma tarea") && status.contains(&saved[1].id), "{status}");
    // A restart leaves the assignment link, not authority to reread the two old paths.
    r.aether.missions.lock().unwrap().clear();
    let Direct::Answer(history) = r.aether.run_direct(&read).unwrap() else { panic!("missing history") };
    let history: serde_json::Value = serde_json::from_str(&history).unwrap();
    assert_eq!(history["group"], group["group"]);
    for row in history["candidates"].as_array().unwrap() {
        assert_eq!(row["available"], false);
        assert_eq!(row["patch"], "Sin diff observado.");
    }
    let answer = r.aether.say("¿Qué agentes tienen la misma tarea?").unwrap().reply;
    for brief in &saved { assert!(answer.contains(&brief.id), "{answer}"); }
    assert_eq!(r.memory.audit_list(30).iter().filter(|a| a.action_kind == "aether_compare_missions" && a.approved_by_user).count(), 1);
}

#[test]
fn comparison_launch_chat_honors_denial_and_rejects_identical_models() {
    let r = rig();
    let request = |other: &str| format!("compara agentes en \"{}\" opus {other} corrige el menú", r.repo());
    let denied = r.aether.say(&request("opus")).unwrap().reply;
    assert!(denied.contains("distintos"), "{denied}");
    let question = r.aether.say(&request("gpt-6.2-astra")).unwrap().reply;
    assert!(question.contains("opus") && question.contains("gpt-6.2-astra"), "{question}");
    r.aether.say("no").unwrap();
    assert!(r.host.spawned.lock().unwrap().is_empty());
    assert!(!r.t.root.join("proj-worktrees").exists());
}

fn rig_with_project_root(project_root: bool) -> Rig { rig_with_sink(project_root, |_| {}) }

fn rig_with_sink(project_root: bool, observe: impl Fn(&AetherEvent) + Send + Sync + 'static) -> Rig {
    let t = temp_repo();
    let script = Arc::new(Script { replies: Mutex::new(VecDeque::new()), prompts: Mutex::new(vec![]) });
    let store = Arc::new(EventStore::new(100));
    let assistant = Arc::new(Assistant::new(store.clone(), script.clone() as Arc<dyn Provider>, None, Limits::default()));
    let host = Arc::new(Host { log: Mutex::new(vec![]), spawned: Mutex::new(vec![]), alive: AtomicBool::new(true), idle: AtomicU64::new(5_000), active_polls: AtomicU64::new(0), fail_spawn: AtomicBool::new(false), tail: Mutex::new(vec!["ready".into()]), launches: Mutex::new(vec![]), launch_error: Mutex::new(None), web_grant: Mutex::default(), shared_refusal: Mutex::new(None), sessions: Mutex::new(None), listings: AtomicU64::new(0), listed_program: Mutex::new(None), spawned_programs: Mutex::new(Default::default()), input_error: Mutex::new(None), write_attempts: AtomicU64::new(0), fail_enter: AtomicBool::new(false), link_on_write: Mutex::new(None), on_write: Mutex::new(None), screen: Mutex::new(None), compat_adaptations: Mutex::new(vec![]) });
    assistant.set_terminals(host.clone());
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    memory.set_settings(&AutonomySettings::default(), 1).unwrap();
    memory.aether_add_root(&if project_root { &t.repo } else { &t.root }.to_string_lossy(), 2).unwrap();
    assistant.set_memory(memory.clone());
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let monitor = Arc::new(Monitor::new(Arc::new(|_| {})));
    let aether = Aether::with(assistant, monitor, Arc::new(move |e: &AetherEvent| { observe(e); sink.lock().unwrap().push(e.clone()); }), Arc::new(workspace::SystemRunner), Duration::from_millis(3_000));
    *aether.settle.lock().unwrap() = Settle { active_ms: 40, idle_ms: 400, max_ms: 60_000 };
    Rig { aether, host, memory, events, script, t, store }
}

fn call(tool: &str, args: serde_json::Value) -> String {
    serde_json::json!({ "say": "", "calls": [{ "tool": tool, "args": args }] }).to_string()
}
const DONE: &str = r#"{"say":"Listo."}"#;

fn chat_profiles(r: &Rig) {
    r.aether.set_profile_source(Arc::new(|| vec![
        crate::terminal::gentle_profiles::ProfileInfo {
            name: "codex-only".into(), orchestrator_model: Some("openai/gpt-6-astra".into()),
            orchestrator_thinking: None, worker_model: None, active: false,
        },
    ]));
}

#[test]
fn launch_selection_requires_choice_and_then_a_separate_approval() {
    let r = rig();
    r.aether.enable_launch_selection();
    r.model(&[call("start_agent", serde_json::json!({"folder": r.repo(), "program": "claude", "no_task": true}))]);
    let reply = r.aether.say("Crea un agente Claude sin tarea").unwrap().reply;
    assert_eq!(reply, "Elige el modelo y el esfuerzo del agente para lanzarlo.");
    assert!(r.host.spawned.lock().unwrap().is_empty());
    let view = r.aether.launch_selection().unwrap();
    assert!(view.models.iter().any(|m| m == "claude-opus-5-5"));
    assert_eq!(r.aether.choose_launch_model(&view.id, "gpt-6.2-astra").unwrap_err(), "El modelo no está disponible para este agente.");
    assert!(r.memory.audit_list(20).iter().all(|a| a.action_kind != "term_spawn"));
    assert!(r.host.launches.lock().unwrap().is_empty());
    r.aether.choose_launch_model(&view.id, "claude-opus-5-5").unwrap();
    assert!(r.aether.choose_launch_model(&view.id, "claude-opus-5-5").is_err());
    assert!(r.host.spawned.lock().unwrap().is_empty());
    assert!(matches!(r.aether.launch_approval().unwrap().card, AetherEvent::Confirm { what, .. } if what.contains("claude-opus-5-5") && what.contains(crate::aether::NO_TASK)));
    r.model(&[DONE.into()]);
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    r.aether.say("sí").unwrap();
    assert_eq!(*r.host.launches.lock().unwrap(), [format!("claude {} Some(\"claude-opus-5-5\")/None/None", r.repo())]);
    assert!(r.host.log.lock().unwrap().is_empty());
}

/// 2026-12-26: «no quiero que luego en el chat me pregunte si "autorizo", quiero que solo sea la pantalla de seleccion del
/// agente, luego se envie automaticamente el agente, con la tarea, a trabajar».
#[test]
fn the_picker_is_the_whole_confirmation_its_enter_starts_the_agent_with_its_task() {
    let (tx, rx) = std::sync::mpsc::channel();
    let r = rig_with_sink(false, move |event| { let _ = tx.send(event.clone()); });
    // Its own folder: never the state folder of whoever runs the tests.
    *r.aether.handoff_store.lock().unwrap() = Some(crate::aether::edit::handoff::HandoffStore::new(r.t.root.join(".handoffs")));
    r.aether.enable_launch_selection();
    *r.host.listed_program.lock().unwrap() = Some("opencode");
    let model = "opencode-go/deepseek-v4.1-flash";
    *r.aether.launch_fixture.lock().unwrap() = Some(vec![crate::terminal::launch_models::Choice { id: model.into(), efforts: None }]);
    let task = "Lee el README y dime en una frase quién valida los sensores";
    r.model(&[call("dispatch_mission", serde_json::json!({
        "repo": r.repo(), "program": "opencode", "model": model, "slug": "sensors", "instruction": {"objective": task},
    })), DONE.into()]);
    let request = format!("Lanza un agente de OpenCode con el modelo {model} en este repositorio, en una rama aislada, para que {task}. Solo lectura: no cambies archivos.");
    let host = r.host.clone();
    crate::tui::test_launch_from_the_picker(r.aether.clone(), rx, &request, task, model, move || host.launches.lock().unwrap().len());
    assert!(r.t.root.join("proj-worktrees").exists());
    assert!(r.host.launches.lock().unwrap()[0].ends_with(&format!("Some(\"{model}\")/None/None")));
    assert_eq!(confirmation_count(&r), 0, "the chat was never asked");
    let typed = wait_for_delivered_task(&r);
    assert!(typed.contains(task) || typed.contains("Lee primero el handoff: "), "the agent goes to work on its task: {typed}");
    r.aether.stop_all();
}

/// The Enter of the screen approves what the screen said, and only that.
#[test]
fn what_the_picker_did_not_show_still_asks_and_what_it_showed_does_not() {
    for (task, risky) in [("haz git push de la rama", true), ("mejora el menú", false)] {
        let (tx, rx) = std::sync::mpsc::channel();
        let r = rig_with_sink(false, move |event| { let _ = tx.send(event.clone()); });
        *r.aether.handoff_store.lock().unwrap() = Some(crate::aether::edit::handoff::HandoffStore::new(r.t.root.join(".handoffs")));
        r.aether.enable_launch_selection();
        r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "program": "claude", "model": "opus", "slug": "sube", "task": task}))]);
        let host = r.host.clone();
        crate::tui::test_launch_from_a_short_screen(r.aether.clone(), rx, risky, move || host.launches.lock().unwrap().len());
        assert_eq!(approved_missions(&r), 1, "{task}");
        r.aether.stop_all();
    }
}

/// How many missions ran with the user's approval, by the audit.
fn approved_missions(r: &Rig) -> usize {
    r.memory.audit_list(80).iter().filter(|row| row.action_kind == "aether_dispatch_mission" && row.approved_by_user && row.execution_status == "ok").count()
}

/// A mission for Claude Code that stopped at its launch screen, in a conversation that is saved.
fn mission_on_its_screen(r: &Rig, task: &str) -> crate::aether::LaunchSelection {
    r.aether.bind_conversation("tui");
    *r.aether.handoff_store.lock().unwrap() = Some(crate::aether::edit::handoff::HandoffStore::new(r.t.root.join(".handoffs")));
    r.aether.enable_launch_selection();
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "program": "claude", "task": task, "slug": "parser"}))]);
    r.aether.say("lanza una misión").unwrap();
    r.aether.launch_selection().expect("the launch screen is open")
}

#[test]
fn a_launch_chosen_on_its_screen_starts_with_no_message_nor_model_call_and_with_the_audit_of_a_confirmed_one() {
    let r = rig();
    let view = mission_on_its_screen(&r, PARSER_TASK);
    assert_eq!(view.facts, crate::aether::LaunchFacts { place: view.facts.place.clone(), ..Default::default() }, "nothing else goes with it");
    assert!(view.facts.place.starts_with("rama y carpeta propias (aether/parser") && view.facts.place.ends_with("; tus cambios sin commitear no entran"), "{}", view.facts.place);
    r.aether.choose_launch(&view.id, "claude-opus-5-5", Some("high"), Some("")).unwrap();
    assert!(r.host.spawned.lock().unwrap().is_empty(), "preparing the choice starts nothing by itself");
    let done = r.aether.launch_chosen(&view.id, &[], None).unwrap().reply;
    assert!(done.starts_with("Hecho. Creé el worktree «parser» y lancé Claude Code con modelo claude-opus-5-5"), "{done}");
    assert!(matches!(r.host.launches.lock().unwrap().as_slice(), [one] if one.ends_with("Some(\"claude-opus-5-5\")/Some(\"high\")/None")));
    assert_eq!((approved_missions(&r), confirmation_count(&r), r.script.prompts.lock().unwrap().len()), (1, 0, 1), "approved, never asked, and the model was called only for the request");
    assert!(r.aether.question_expires().is_none() && r.aether.pending.lock().unwrap().is_none());
    // The user chose on a screen: the conversation keeps what was asked for and what was done, and no message nobody wrote.
    let turns: Vec<(String, String)> = r.memory.conversation_turns("tui", 20).into_iter().map(|t| (t.role, t.text)).collect();
    let users: Vec<&str> = turns.iter().filter(|(role, _)| role == "user").map(|(_, text)| text.as_str()).collect();
    assert_eq!(users, ["lanza una misión"], "{turns:?}");
    assert!(turns.iter().any(|(role, text)| role == "aether" && text.starts_with("Hecho.")), "{turns:?}");
    // The model of the next turn knows how it started.
    let told = r.aether.open_question_text(crate::collector::now_ms());
    assert!(told.contains("el usuario lo eligió y lo lanzó desde la pantalla de inicio: "), "{told}");
    // And it only starts once.
    assert_eq!(r.aether.launch_chosen(&view.id, &[], None).unwrap_err().code, "stale");
    assert_eq!(r.host.launches.lock().unwrap().len(), 1);
    r.aether.stop_all();
}

/// What the chat shows of a launch while it goes on. Each part is told by the code that does it, right before.
#[test]
fn a_launch_tells_its_parts_as_each_one_begins_and_one_that_goes_on_in_the_background_tells_none() {
    use crate::aether::stages::Stage;
    use crate::aether::{ConsoleEvent, ConsoleMessage};
    let r = rig();
    let view = mission_on_its_screen(&r, PARSER_TASK);
    r.aether.choose_launch_model(&view.id, "claude-opus-5-5").unwrap();
    let console = r.aether.console_events();
    assert!(r.aether.launch_chosen(&view.id, &[], None).unwrap().reply.starts_with("Hecho."));
    let (mut told, mut ended) = (Vec::new(), Vec::new());
    for message in console.try_iter() {
        match message {
            ConsoleMessage::Stage { stage, .. } => told.push(stage),
            ConsoleMessage::Event(ConsoleEvent { event: AetherEvent::Tool { tool, ok, .. }, argument, .. }) => ended.push((tool, ok, argument)),
            _ => {}
        }
    }
    let action = Stage::Action { tool: "aether_dispatch_mission".into(), acts_on: String::new() };
    assert_eq!(told, [action, Stage::Worktree("parser".into()), Stage::Terminal("Claude Code".into())]);
    assert_eq!(ended, [("term_spawn".to_owned(), true, Some("Claude Code".to_owned())), ("aether_dispatch_mission".to_owned(), true, None)]);
    // A chain of missions launches its agents through the same code, from a thread that runs neither a call nor what the user
    // just approved: it is no part of what is on the screen.
    let request = r.aether.missions.lock().unwrap()[0].request.clone();
    let _ = r.aether.launch_mission_in_worktree(&request, false);
    assert!(!console.try_iter().any(|message| matches!(message, ConsoleMessage::Stage { .. })));
    r.aether.stop_all();
}

/// Everything the screen did not settle stays closed: another launch, a risk it did not say, read-only access, a question that ran
/// out. Nothing runs, and what was open stays open for its own answer.
#[test]
fn a_choice_covers_only_the_launch_it_is_of_and_the_risks_its_screen_said() {
    let r = rig();
    let view = mission_on_its_screen(&r, "haz git push de la rama");
    assert!(!view.facts.danger.is_empty(), "{:?}", view.facts);
    let says = r.says().last().cloned().unwrap_or_default();
    assert!(says.contains(&format!("Ojo: el encargo {}. ", view.facts.danger.join("; "))) && !says.contains("AUTORIZO"), "the chat says it with the choice: {says}");
    // Not chosen yet: there is nothing to start.
    assert_eq!(r.aether.launch_chosen(&view.id, &view.facts.danger, None).unwrap_err().code, "stale");
    assert!(r.aether.launch_selection().is_some());
    r.aether.choose_launch_model(&view.id, "claude-opus-5-5").unwrap();
    for (id, accepted) in [(view.id.as_str(), Vec::new()), (view.id.as_str(), vec!["otra cosa".to_owned()]), ("another-launch", view.facts.danger.clone())] {
        assert_eq!(r.aether.launch_chosen(id, &accepted, None).unwrap_err().message, "La solicitud de inicio ya no está pendiente.", "{id} {accepted:?}");
        assert!(r.aether.launch_approval().is_some(), "its question stays open: {id} {accepted:?}");
    }
    // The card behind it asks for the phrase as always.
    assert!(r.aether.say("sí").unwrap().reply.contains("escribe exactamente AUTORIZO PELIGRO"));
    assert!(r.host.launches.lock().unwrap().is_empty() && approved_missions(&r) == 0);
    // With the risks on its screen, the same choice starts it.
    let id = r.aether.launch_approval().unwrap().id;
    assert!(r.aether.launch_chosen(&id, &view.facts.danger, None).unwrap().reply.starts_with("Hecho."));
    assert_eq!((r.host.launches.lock().unwrap().len(), approved_missions(&r)), (1, 1));
    r.aether.stop_all();

    let r = rig();
    let view = mission_on_its_screen(&r, PARSER_TASK);
    r.aether.choose_launch_model(&view.id, "claude-opus-5-5").unwrap();
    if let Some(crate::aether::Pending::LaunchApproval(_, inner)) = r.aether.pending.lock().unwrap().as_mut() {
        if let crate::aether::Pending::Op { expires_at, .. } = inner.as_mut() { *expires_at = 1; }
    }
    assert_eq!(r.aether.launch_chosen(&view.id, &[], None).unwrap_err().code, "stale", "it ran out");

    let r = rig();
    let view = mission_on_its_screen(&r, PARSER_TASK);
    r.aether.choose_launch_model(&view.id, "claude-opus-5-5").unwrap();
    r.aether.restrict_fixture(true);
    assert_eq!(r.aether.launch_chosen(&view.id, &[], None).unwrap_err().code, "stale", "read-only access starts nothing");
    r.aether.restrict_fixture(false);
    assert_eq!(r.aether.launch_chosen(&view.id, &[], None).unwrap_err().code, "stale", "and it does not come back after it");
    assert!(r.host.spawned.lock().unwrap().is_empty() && !r.t.root.join("proj-worktrees").exists());
}

/// A start in a folder as it is says so, and that choosing also saves a folder the user does not work in yet: a card said it.
#[test]
fn the_screen_of_a_start_says_the_folder_it_works_in_and_that_it_will_be_remembered() {
    let r = rig();
    r.aether.enable_launch_selection();
    let outside = temp_repo();
    for (folder, saved) in [(r.repo(), false), (outside.repo.to_string_lossy().into_owned(), true)] {
        r.model(&[call("start_agent", serde_json::json!({"folder": folder, "program": "claude", "task": PARSER_TASK}))]);
        r.aether.say(PARSER_TASK).unwrap();
        let view = r.aether.launch_selection().unwrap();
        assert_eq!(view.facts.place, format!("directo en {folder}, sin rama aparte"));
        assert_eq!(view.facts.also, if saved { vec!["recuerdo esta carpeta para no volver a preguntar por ella".to_owned()] } else { vec![] });
        r.aether.choose_launch_model(&view.id, "claude-opus-5-5").unwrap();
        assert!(card_text(&r).contains("recordar esta carpeta") == saved, "{}", card_text(&r));
        assert!(r.aether.launch_chosen(&view.id, &[], None).unwrap().reply.starts_with("Hecho."));
    }
    assert_eq!(r.host.launches.lock().unwrap().len(), 2);
    r.aether.stop_all();
}

// Live test of 2026-12-25: «sí» to the choice of model was answered with the same sentence, for ever, wherever the chooser is
// not on screen. A typed yes takes what it has marked and goes on to the card, which still asks; a spoken one never does.
#[test]
fn one_typed_yes_to_the_choice_of_model_takes_what_it_has_marked_and_starts_it() {
    let r = rig();
    *r.host.listed_program.lock().unwrap() = Some("opencode");
    r.aether.enable_launch_selection();
    let model = "opencode/deepseek-v4.1-flash-free";
    *r.aether.launch_fixture.lock().unwrap() = Some(vec![crate::terminal::launch_models::Choice { id: model.into(), efforts: None }]);
    for (asked, said) in [("", "Va sin elegir modelo.".to_owned()), (model, format!("Modelo: {model}."))] {
        r.model(&[call("start_agent", serde_json::json!({"folder": r.repo(), "program": "opencode", "no_task": true, "model": asked}))]);
        let choose = r.aether.say("Crea un agente OpenCode sin tarea").unwrap().reply;
        assert_eq!(r.aether.say_with("sí", true).unwrap().reply, choose, "a voice chooses nothing");
        assert!(r.aether.launch_selection().is_some() && r.aether.launch_approval().is_none());
        r.host.spawned.lock().unwrap().clear();
        r.model(&[DONE.into()]);
        let reply = r.aether.say("sí").unwrap().reply;
        assert!(reply.starts_with("Hecho.") && reply.contains(&said), "{reply}");
        assert!(r.aether.launch_selection().is_none() && r.aether.launch_approval().is_none(), "nothing is left to ask");
        assert_eq!(r.host.spawned.lock().unwrap().len(), 1);
        let row = r.memory.audit_list(1).remove(0);
        assert!(row.action_kind == "term_spawn" && row.approved_by_user && row.execution_status == "ok", "{row:?}");
    }
}

/// A risk, or a spending cap already reached, is not settled by taking the model marked: its card asks.
#[test]
fn a_typed_yes_to_the_choice_of_model_still_asks_for_a_risk_and_for_a_spent_budget() {
    use crate::persistence::{budgets::BudgetKind, usage_ledger::{PricingSource, Source, UsageRow}};
    let risky = rig();
    let view = mission_on_its_screen(&risky, "haz git push de la rama");
    assert!(!view.facts.asks);
    risky.aether.say("sí").unwrap();
    assert!(risky.aether.launch_approval().is_some() && risky.host.launches.lock().unwrap().is_empty());

    let r = rig();
    r.memory.budget_set(BudgetKind::GlobalDailyUsd, None, 1.0, "test", 10).unwrap();
    r.memory.usage_record(&UsageRow {
        ts_ms: crate::collector::now_ms() - 60_000, source: Source::AetherChat, project_key: Some(r.repo()), mission_id: None, session_id: "s".into(),
        provider: "p".into(), model: "m".into(), input_tokens: 1000, cached_input_tokens: 0, output_tokens: 100, estimated_usd: Some(2.0),
        pricing_source: PricingSource::LocalTable, dedupe_key: "a".into(),
    }).unwrap();
    let view = mission_on_its_screen(&r, "mejora el menú");
    assert!(view.facts.asks && view.facts.also.iter().any(|f| f.contains("presupuesto está agotado")), "{:?}", view.facts);
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(reply.contains("Falta confirmar el inicio"), "{reply}");
    assert!(matches!(r.aether.launch_approval().unwrap().card, AetherEvent::Confirm { what, .. } if what.contains("Presupuesto agotado: global gastó US$2.00 de US$1.00 hoy")));
    assert!(r.host.launches.lock().unwrap().is_empty());
}

#[test]
fn opencode_can_continue_without_a_model_but_still_needs_approval() {
    let r = rig();
    *r.host.listed_program.lock().unwrap() = Some("opencode");
    r.aether.enable_launch_selection();
    let model = "opencode/deepseek-v4.1-flash-free";
    *r.aether.launch_fixture.lock().unwrap() = Some(vec![crate::terminal::launch_models::Choice { id: model.into(), efforts: None }]);
    r.model(&[call("start_agent", serde_json::json!({"folder": r.repo(), "program": "opencode", "no_task": true}))]);
    assert_eq!(r.aether.say("Crea un agente OpenCode sin tarea").unwrap().reply,
        "Elige un modelo de OpenCode, o continúa sin elegirlo, para lanzar el agente.");
    let view = r.aether.launch_selection().unwrap();
    assert_eq!(view.preferred, None);
    assert_eq!(r.aether.choose_launch_model(&view.id, "missing/model").unwrap_err(), "El modelo no está disponible para este agente.");
    assert!(r.aether.launch_approval().is_none());
    let chosen = r.aether.choose_launch_model(&view.id, "").unwrap();
    assert_eq!(chosen.model, "sin elegir modelo");
    assert_eq!(chosen.text(), "Decidiste continuar sin elegir modelo para iniciar OpenCode sin tarea. Falta confirmar el inicio de OpenCode.");
    assert!(matches!(r.aether.launch_approval().unwrap().card, AetherEvent::Confirm { what, .. } if !what.contains(model)));
    assert!(r.host.spawned.lock().unwrap().is_empty());
    assert!(r.memory.audit_list(20).iter().all(|a| a.action_kind != "term_spawn"));
    r.model(&[DONE.into()]);
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert!(r.host.launches.lock().unwrap().is_empty());
    assert_eq!(*r.host.spawned.lock().unwrap(), [("n1".into(), r.repo())]);
}

#[test]
fn opencode_picker_keeps_safe_requested_model_when_discovery_is_unavailable() {
    let r = rig();
    *r.host.listed_program.lock().unwrap() = Some("opencode");
    r.aether.enable_launch_selection();
    let model = "opencode/custom-model";
    *r.aether.launch_fixture.lock().unwrap() = Some(Vec::new());
    r.model(&[call("start_agent", serde_json::json!({"folder": r.repo(), "program": "opencode", "model": model, "no_task": true}))]);
    r.aether.say("Crea un agente OpenCode con opencode/custom-model sin tarea").unwrap();
    let view = r.aether.launch_selection().unwrap();
    assert!(!view.catalog_available);
    assert_eq!(view.preferred.as_deref(), Some(model));
    assert_eq!(view.models, [model]);
    assert!(r.aether.choose_launch_model(&view.id, model).is_ok());
    assert!(matches!(r.aether.launch_approval().unwrap().card, AetherEvent::Confirm { what, .. } if what.contains(model)));
    assert!(r.host.spawned.lock().unwrap().is_empty());
}

#[test]
fn launch_handoff_esc_cancels_agent_approval() { cancel_launch_handoff("start_agent"); }

#[test]
fn launch_handoff_esc_cancels_mission_approval() { cancel_launch_handoff("dispatch_mission"); }

fn cancel_launch_handoff(tool: &str) {
    let r = rig();
    r.aether.enable_launch_selection();
    r.model(&[call(tool, serde_json::json!({"folder": r.repo(), "repo": r.repo(), "program": "claude", "no_task": true}))]);
    r.aether.say("Crea un agente Claude sin tarea").unwrap();
    let view = r.aether.launch_selection().unwrap();
    r.aether.choose_launch_model(&view.id, "claude-opus-5-5").unwrap();
    assert!(r.aether.question_expires().is_some());
    assert!(r.aether.cancel_launch_selection(&view.id), "Esc on the still visible picker must withdraw the derived approval");
    assert!(r.aether.question_expires().is_none());
    r.model(&[DONE.into()]);
    assert_eq!(r.aether.say("sí").unwrap().reply, "Listo.");
    assert!(r.host.spawned.lock().unwrap().is_empty());
    assert!(!r.t.root.join("proj-worktrees").exists());
    assert!(r.memory.audit_list(20).iter().all(|a| !a.approved_by_user || !matches!(a.action_kind.as_str(), "term_spawn" | "aether_dispatch_mission")));
}

#[test]
fn launch_handoff_through_tui_keys_and_mock_spawn() {
    for cancel in [false, true] {
        let (tx, rx) = std::sync::mpsc::channel();
        let r = rig_with_sink(false, move |event| { let _ = tx.send(event.clone()); });
        r.aether.enable_launch_selection();
        r.model(&[call("start_agent", serde_json::json!({"folder": r.repo(), "program": "claude", "model": "opus", "no_task": true}))]);
        crate::tui::test_launch_handoff(r.aether.clone(), rx, cancel);
        let expected = format!("claude {} Some(\"claude-opus-5-6\")/None/None", r.repo());
        if cancel {
            assert!(r.host.launches.lock().unwrap().is_empty());
            assert!(r.aether.launch_approval().is_none());
        } else {
            assert_eq!(*r.host.launches.lock().unwrap(), [expected]);
        }
    }
}

#[test]
fn launch_picker_stays_open_past_the_selection_deadline_while_it_is_on_screen() {
    let (tx, rx) = std::sync::mpsc::channel();
    let r = rig_with_sink(false, move |event| { let _ = tx.send(event.clone()); });
    r.aether.enable_launch_selection();
    r.model(&[call("start_agent", serde_json::json!({"folder": r.repo(), "program": "claude", "model": "opus", "no_task": true}))]);
    let aether = r.aether.clone();
    crate::tui::test_launch_picker_outlives_deadline(r.aether.clone(), rx, move || {
        if let Some(crate::aether::Pending::Selection(s)) = aether.pending.lock().unwrap().as_mut() { s.expires_at = crate::collector::now_ms() + 100; }
    });
    assert!(r.host.launches.lock().unwrap().is_empty(), "nothing is launched by keeping the picker open");
}

#[test]
fn launch_handoff_esc_after_poll_while_choose_worker_is_busy() {
    let (tx, rx) = std::sync::mpsc::channel();
    let (entered_tx, entered) = std::sync::mpsc::channel();
    let (release, release_rx) = std::sync::mpsc::channel();
    let release_rx = Mutex::new(release_rx);
    let arm_wait = Arc::new(AtomicBool::new(false));
    let sink_armed = arm_wait.clone();
    let r = rig_with_sink(false, move |event| {
        let _ = tx.send(event.clone());
        if sink_armed.load(Ordering::SeqCst) && matches!(event, AetherEvent::State { state: "esperando" }) {
            entered_tx.send(()).unwrap();
            let _ = release_rx.lock().unwrap().recv_timeout(Duration::from_secs(5));
        }
    });
    r.aether.enable_launch_selection();
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "program": "claude", "model": "opus", "no_task": true})), DONE.into()]);
    crate::tui::test_busy_launch_handoff(r.aether.clone(), rx, entered, release, arm_wait);
    // The «sí» was queued before any question was on screen: it is discarded (S5), so it neither approves the launch
    // nor reaches the model as a loose message, whose scripted next reply is still unread.
    assert_eq!(r.says().last().map(String::as_str), Some("Elige el modelo y el esfuerzo del agente para lanzarlo."));
    assert_eq!(r.script.replies.lock().unwrap().iter().map(String::as_str).collect::<Vec<_>>(), [DONE], "the queued sí never reached the model");
    assert!(r.host.spawned.lock().unwrap().is_empty());
    assert!(!r.t.root.join("proj-worktrees").exists());
    assert!(r.memory.audit_list(20).iter().all(|a| !matches!(a.action_kind.as_str(), "term_spawn" | "aether_dispatch_mission")));
}

#[test]
fn launch_handoff_sink_is_called_without_the_pending_lock() {
    let handle = Arc::new(Mutex::new(None::<std::sync::Weak<Aether>>));
    let weak = handle.clone();
    let seen = Arc::new(AtomicBool::new(false));
    let observed = seen.clone();
    let r = rig_with_sink(false, move |event| {
        if matches!(event, AetherEvent::Confirm { .. } | AetherEvent::State { state: "esperando" }) {
            let a = weak.lock().unwrap().as_ref().unwrap().upgrade().unwrap();
            assert!(a.pending.try_lock().is_ok(), "event sink cannot inspect pending state");
            assert!(a.question_expires().is_some());
            if let Some(approval) = a.launch_approval() {
                assert!(a.cancel_launch_selection(&approval.id));
            }
            observed.store(true, Ordering::SeqCst);
        }
    });
    *handle.lock().unwrap() = Some(Arc::downgrade(&r.aether));
    r.aether.enable_launch_selection();
    r.model(&[call("start_agent", serde_json::json!({"folder": r.repo(), "program": "claude", "no_task": true}))]);
    r.aether.say("Crea un agente Claude sin tarea").unwrap();
    let view = r.aether.launch_selection().unwrap();
    r.aether.choose_launch_model(&view.id, "claude-opus-5-5").unwrap();
    assert!(seen.load(Ordering::SeqCst));
    assert!(r.aether.launch_approval().is_none());
    assert!(r.aether.question_expires().is_none());
    assert!(r.host.spawned.lock().unwrap().is_empty());
}

#[test]
fn launch_selection_cancellation_reset_and_read_only_host_invalidate_the_request() {
    for action in ["esc", "cancel", "reset", "plan", "switch", "expire"] {
        let r = rig();
        r.aether.enable_launch_selection();
        r.model(&[call("start_agent", serde_json::json!({"folder": r.repo(), "program": "claude", "no_task": true}))]);
        r.aether.say("Crea un agente Claude sin tarea").unwrap();
        let id = r.aether.launch_selection().unwrap().id;
        match action {
            "esc" => assert!(r.aether.cancel_launch_selection(&id)),
            "cancel" => assert_eq!(r.aether.cancel_turn(), "pending"),
            "reset" => r.aether.forget(),
            "switch" => { r.aether.bind_last_conversation("launch-fixture"); r.aether.new_conversation().unwrap(); }
            "expire" => { if let Some(crate::aether::Pending::Selection(s)) = r.aether.pending.lock().unwrap().as_mut() { s.expires_at = 0; } }
            _ => r.aether.restrict_fixture(true),
        }
        assert!(r.aether.launch_selection().is_none());
        assert_eq!(r.aether.choose_launch_model(&id, "claude-opus-5-5").unwrap_err(), "La solicitud de inicio ya no está pendiente.");
        assert!(r.host.spawned.lock().unwrap().is_empty());
        assert!(r.memory.audit_list(20).iter().all(|a| a.action_kind != "term_spawn"));
    }
}

#[test]
fn launch_selection_gentle_catalog_unavailable_never_uses_profile_as_fallback() {
    let r = rig();
    chat_profiles(&r);
    r.aether.enable_launch_selection();
    *r.aether.launch_fixture.lock().unwrap() = Some(Vec::new());
    r.model(&[call("start_agent", serde_json::json!({"folder": r.repo(), "no_task": true}))]);
    r.aether.say("Crea un agente de gentle shell con profile codex-only, sin tarea").unwrap();
    let view = r.aether.launch_selection().unwrap();
    assert!(!view.catalog_available && view.models.is_empty() && view.preferred.is_none());
    assert_eq!(r.aether.choose_launch_model(&view.id, "openai/gpt-6-astra").unwrap_err(), "El modelo no está disponible para este agente.");
    assert!(r.aether.launch_approval().is_none());
    assert!(r.host.spawned.lock().unwrap().is_empty());
}

#[test]
fn launch_selection_gentle_offers_antigravity_bridge_gemini_and_accepts_hybrid_profile_aliases() {
    let r = rig();
    r.aether.enable_launch_selection();
    r.aether.set_profile_source(Arc::new(crate::terminal::gentle_profiles::preset_profiles));
    r.model(&[call("start_agent", serde_json::json!({"folder": r.repo(), "no_task": true}))]);
    r.aether.say("Crea un agente de gentle shell dentro de aether, quiero que este con el profile de solo gemini, sin tarea").unwrap();
    let view = r.aether.launch_selection().unwrap();
    assert!(view.catalog_available);
    assert!(view.models.contains(&"antigravity/gemini-4-neon".to_string()));
    assert_eq!(view.preferred.as_deref(), Some("antigravity/gemini-4-neon"));
    r.aether.choose_launch_model(&view.id, "antigravity-bridge/gemini-4-neon").unwrap();
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert_eq!(
        *r.host.launches.lock().unwrap(),
        [format!("gentle-shell {} Some(\"antigravity/gemini-4-neon\")/Some(\"high\")/Some(\"gemini-only\")", r.repo())]
    );
}

#[test]
fn launch_selection_gentle_uses_profile_only_for_preselection_and_effort() {
    use crate::terminal::launch_models::Choice;
    let r = rig();
    r.aether.enable_launch_selection();
    r.aether.set_profile_source(Arc::new(|| vec![crate::terminal::gentle_profiles::ProfileInfo {
        name: "codex-only".into(), orchestrator_model: Some("openai/gpt-6-astra".into()),
        orchestrator_thinking: Some("high".into()), worker_model: Some("worker/private".into()), active: false,
    }]));
    *r.aether.launch_fixture.lock().unwrap() = Some(vec![
        Choice { id: "openai/gpt-6-astra".into(), efforts: Some(vec!["high"]) },
        Choice { id: "other/alternate".into(), efforts: Some(vec!["high"]) },
        Choice { id: "other/plain".into(), efforts: None },
        Choice { id: "other/low-only".into(), efforts: Some(vec!["low"]) },
    ]);
    r.model(&[call("start_agent", serde_json::json!({"folder": r.repo(), "no_task": true}))]);
    r.aether.say("Crea un agente de gentle shell con profile codex-only, sin tarea").unwrap();
    let view = r.aether.launch_selection().unwrap();
    assert_eq!(view.preferred.as_deref(), Some("openai/gpt-6-astra"));
    assert_eq!(view.models, ["openai/gpt-6-astra", "other/alternate", "other/plain", "other/low-only"]);
    for model in ["other/plain", "other/low-only"] {
        assert_eq!(r.aether.choose_launch_model(&view.id, model).unwrap_err(), "El catálogo no confirma que ese modelo admita el esfuerzo solicitado.");
    }
    assert!(r.memory.audit_list(20).iter().all(|a| a.action_kind != "term_spawn"));
    r.aether.choose_launch_model(&view.id, "other/alternate").unwrap();
    assert!(r.host.spawned.lock().unwrap().is_empty());
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert_eq!(*r.host.launches.lock().unwrap(), [format!("gentle-shell {} Some(\"other/alternate\")/Some(\"high\")/Some(\"codex-only\")", r.repo())]);
}

#[test]
fn launch_selection_mission_preserves_task_and_never_creates_worktree_before_approval() {
    let r = rig();
    r.aether.enable_launch_selection();
    let task = "Revisa la documentación";
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "program": "codex", "slug": "picker", "task": task}))]);
    r.aether.say(task).unwrap();
    let view = r.aether.launch_selection().unwrap();
    assert!(!r.t.root.join("proj-worktrees").exists());
    r.aether.choose_launch_model(&view.id, "gpt-6.2-astra").unwrap();
    assert!(!r.t.root.join("proj-worktrees").exists());
    assert!(r.host.spawned.lock().unwrap().is_empty());
    assert!(matches!(r.aether.launch_approval().unwrap().card, AetherEvent::Confirm { what, .. } if what.contains(task) && what.contains("gpt-6.2-astra")));
    // chat-prompts-y-estado S1a: the plan and the task are also said apart, the task under who receives it.
    let AetherEvent::Confirm { parts, .. } = r.aether.launch_approval().unwrap().card else { unreachable!() };
    let [plan, sent, after, change] = parts.as_slice() else { panic!("{parts:?}") };
    assert!(change.kind == crate::aether::PartKind::Data && change.label == "Cambiar modelo" && change.text.contains("«cambiar modelo»"), "{change:?}");
    assert!(after.kind == crate::aether::PartKind::Consequence && after.text.contains("una carpeta y una rama nuevas") && after.text.contains("/discard"), "{after:?}");
    assert!(plan.kind == crate::aether::PartKind::Action && plan.text.starts_with("Crear un worktree aislado y lanzar Codex") && plan.text.contains("\nCarpeta: ") && plan.text.contains("\nRama: aether/picker-") && plan.text.contains("gpt-6.2-astra") && !plan.text.contains(task), "{plan:?}");
    assert!(sent.kind == crate::aether::PartKind::Prompt && sent.text == task && sent.label.starts_with("Tarea para "), "{sent:?}");
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert!(r.t.root.join("proj-worktrees").exists());
    assert!(r.host.launches.lock().unwrap()[0].ends_with("Some(\"gpt-6.2-astra\")/None/None"));
}

#[test]
fn chat_profile_fidelity_inserts_omitted_profile_into_the_confirmed_launch() {
    let r = rig();
    chat_profiles(&r);
    r.model(&[call("start_agent", serde_json::json!({"folder": r.repo(), "no_task": true}))]);
    let question = r.aether.say("Crea un agente de gentle shell con profile codex-only, sin tarea").unwrap().reply;
    assert!(question.contains("perfil codex-only"), "{question}");
    assert!(r.host.spawned.lock().unwrap().is_empty());
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    let launches = r.host.launches.lock().unwrap();
    assert_eq!(*launches, [format!("gentle-shell {} None/None/Some(\"codex-only\")", r.repo())]);
    assert!(r.host.log.lock().unwrap().is_empty(), "no input to the new terminal");
}

#[test]
fn chat_profile_fidelity_refuses_unknown_before_dispatch_and_refuses_substitution() {
    let r = rig();
    chat_profiles(&r);
    r.model(&[call("start_agent", serde_json::json!({"program": "gentle-shell", "folder": r.repo(), "no_task": true})), DONE.into()]);
    let error = r.aether.say("Crea un agente de gentle shell con perfil ‘unknown’, sin tarea").unwrap().reply;
    assert!(error.contains("unknown") && error.contains("no existe"), "{error}");
    assert_eq!(r.script.replies.lock().unwrap().len(), 2, "the provider was never reached");
    r.model(&[call("start_agent", serde_json::json!({"program":"gentle-shell", "profile":"different", "folder": r.repo(), "no_task": true})), DONE.into()]);
    r.aether.say("Crea un agente de gentle shell con perfil codex-only, sin tarea").unwrap();
    assert!(r.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Tool { tool, ok: false, summary } if tool == "start_agent" && summary.contains("codex-only"))));
    assert!(r.aether.pending.lock().unwrap().is_none());
    assert!(r.host.spawned.lock().unwrap().is_empty());
}

#[test]
fn chat_correction_binds_quoted_program_and_profile() {
    for user in [
        "Crea un agente de «Gentle Shell» con profile codex-only",
        "Crea un agente de \"Gentle Shell\" con profile 'codex-only'",
    ] {
        let r = rig();
        chat_profiles(&r);
        r.model(&[call("start_agent", serde_json::json!({"program":"gentle-shell", "folder":r.repo(), "task":"Revisa los fallos"}))]);
        let question = r.aether.say(user).unwrap().reply;
        assert!(question.contains("perfil codex-only"), "{user}: {question}");
        assert!(r.host.spawned.lock().unwrap().is_empty());
        assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
        assert_eq!(*r.host.launches.lock().unwrap(), [format!("gentle-shell {} None/None/Some(\"codex-only\")", r.repo())]);
        r.aether.stop_all();
    }
}

#[test]
fn chat_correction_keeps_the_explicit_profile_after_a_task_question() {
    let r = rig();
    chat_profiles(&r);
    r.model(&[call("start_agent", serde_json::json!({"program":"gentle-shell", "folder":r.repo()}))]);
    let question = r.aether.say("crea un agente de gentle shell con profile codex-only").unwrap().reply;
    assert_eq!(question, "¿Qué tarea quieres que haga el agente?");
    assert!(r.host.spawned.lock().unwrap().is_empty());
    r.model(&[call("start_agent", serde_json::json!({"program":"gentle-shell", "folder":r.repo(), "task":"Revisa los fallos"}))]);
    let confirmation = r.aether.say("Revisa los fallos").unwrap().reply;
    assert!(confirmation.contains("perfil codex-only") && confirmation.contains("Revisa los fallos"), "{confirmation}");
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert_eq!(*r.host.launches.lock().unwrap(), [format!("gentle-shell {} None/None/Some(\"codex-only\")", r.repo())]);
    r.aether.stop_all();
}

#[test]
fn chat_correction_rejects_legacy_relay_but_preserves_a_short_answer() {
    let r = rig();
    let mut session = gentle_shell(&r, 5000);
    session.program = "claude".into();
    let id = session.id.clone();
    *r.host.sessions.lock().unwrap() = Some(vec![session]);
    let script = |text| call("message_agent", serde_json::json!({"target": format!("t-{id}"), "text":text}));
    for raw in ["Oye, dile que vuelva a mirar los fallos", "Vuelve a mirar los fallos"] {
        r.model(&[script(raw), DONE.into()]);
        let reply = r.aether.say("Oye Aether, dile al agente que vuelva a mirar los fallos, por favor.").unwrap().reply;
        // The model's "Listo." is not left standing alone: the answer says the message was not sent.
        assert_eq!(reply, "Listo.\n\nNo se ejecutó: message_agent — Para delegar o dar seguimiento usa instruction con un objetivo concreto; text es solo para respuestas directas breves.",
            "raw relay must not reach a write proposal: {raw}");
        assert!(r.host.log.lock().unwrap().is_empty());
    }
    r.model(&[script("sí")]);
    let question = r.aether.say("Dile que sí").unwrap().reply;
    assert!(question.contains("«sí»"), "{question}");
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert_eq!(*r.host.log.lock().unwrap(), [format!("{id}:sí"), format!("{id}:\r")]);
}

const CONTACT_SOURCE: &str = "Dile al agente de rendimiento que corrija la omisión. El aviso anterior mencionó credenciales.";
const CONTACT_REFUSAL: &str = concat!(
    "Bloqueado por seguridad en tu petición. Indica solo el encargo. Motivo: ",
    "pide enviar, subir o exponer credenciales o claves (palabras: «credenciales» y «dile»)"
);

fn contact_fixture(r: &Rig) -> Call {
    let mut session = gentle_shell(r, 5000);
    session.program = "claude".into();
    session.title = "Rendimiento: revisión de credenciales".into();
    let id = session.id.clone();
    *r.host.sessions.lock().unwrap() = Some(vec![session]);
    Call { tool: "message_agent".into(), args: serde_json::json!({
        "target": format!("t-{id}"),
        "instruction": {
            "objective": "Corrige la omisión del segundo agente",
            "context": "Mantén el encargo de mejorar la latencia de Aether",
        },
    }) }
}

#[test]
fn contact_refusal_identifies_source_context_without_sending_the_draft() {
    let r = rig();
    let call = contact_fixture(&r);
    let audit_before = r.memory.audit_list(20);
    let refused = result(r.aether.dispatch_call(&call, CONTACT_SOURCE, None, None, 4_000, None));
    assert_eq!(refused, format!("refused: {CONTACT_REFUSAL}"));
    assert_eq!(r.host.write_attempts.load(Ordering::SeqCst), 0, "{refused}");
    assert!(r.host.log.lock().unwrap().is_empty(), "{refused}");
    assert!(r.aether.question_expires().is_none(), "{refused}");
    assert_eq!(r.memory.audit_list(20), audit_before, "pre-dispatch refusal changed the action audit: {refused}");
    {
        let events = r.events.lock().unwrap();
        assert!(!events.iter().any(|e| matches!(e, AetherEvent::ToolStart { .. } | AetherEvent::Confirm { .. })), "{refused}");
        assert!(events.iter().any(|e| matches!(e, AetherEvent::Tool { tool, ok: false, .. } if tool == "message_agent")), "{refused}");
    }

    // Independent control request, not a retry: recipient metadata is unchanged and still mentions credentials.
    let control = "Dile al agente de rendimiento que corrija la omisión del segundo agente.";
    let outcome = r.aether.dispatch_call(&call, control, None, None, 4_000, None);
    match outcome {
        ToolOutcome::Ask(_) => {},
        ToolOutcome::Result(text) => panic!("independent control did not reach confirmation: {text}; source refusal: {refused}"),
    }
    assert_eq!(r.host.write_attempts.load(Ordering::SeqCst), 0);
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(r.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Confirm { parts, .. } if parts.iter().any(|part|
        part.text == "Objetivo: Corrige la omisión del segundo agente | Contexto: Mantén el encargo de mejorar la latencia de Aether"))));
}

#[test]
fn chat_contact_refusal_shows_full_source_reason_and_guidance() {
    let r = rig();
    let draft = contact_fixture(&r);
    r.model(&[call(&draft.tool, draft.args), DONE.into()]);
    let audit_before = r.memory.audit_list(20);

    let reply = r.aether.say(CONTACT_SOURCE).unwrap().reply;
    assert_eq!(reply, format!("Listo.\n\nNo se ejecutó: message_agent — {CONTACT_REFUSAL}."));
    assert_eq!(r.host.write_attempts.load(Ordering::SeqCst), 0);
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(r.aether.question_expires().is_none());
    assert_eq!(r.memory.audit_list(20), audit_before);
    let events = r.events.lock().unwrap();
    assert!(!events.iter().any(|e| matches!(e, AetherEvent::ToolStart { .. } | AetherEvent::Confirm { .. })));
    assert!(events.iter().any(|e| matches!(e, AetherEvent::Tool { tool, ok: false, summary }
        if tool == "message_agent" && summary == CONTACT_REFUSAL)));
}

#[test]
fn chat_mediation_refines_followups_to_the_same_active_agent_and_preserves_quotes() {
    let r = rig();
    let mut session = gentle_shell(&r, 5000);
    session.program = "claude".into();
    let id = session.id.clone();
    *r.host.sessions.lock().unwrap() = Some(vec![session]);
    let target = format!("t-{id}");
    let script = |instruction| call("message_agent", serde_json::json!({"target": target, "instruction": instruction}));
    r.model(&[script(serde_json::json!({"objective":"Compara los fallos con el informe anterior", "context":"Segunda revisión del informe", "constraints":"No edites archivos", "format":"Lista de diferencias"}))]);
    let first = r.aether.say("Oye, dile al agente que mire otra vez lo de los fallos, compare con lo anterior y no toque archivos; que nos liste lo distinto").unwrap().reply;
    assert!(first.contains("Compara los fallos"), "{first}");
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    r.model(&[script(serde_json::json!({"verbatim":"Conserva  DOS espacios."}))]);
    let second = r.aether.say("Dile literalmente: «Conserva  DOS espacios.»").unwrap().reply;
    assert!(second.contains("Conserva DOS espacios."), "{second}");
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    let log = r.host.log.lock().unwrap();
    assert_eq!(*log, [
        format!("{id}:Objetivo: Compara los fallos con el informe anterior | Contexto: Segunda revisión del informe | Restricciones: No edites archivos | Entrega: Lista de diferencias"),
        format!("{id}:\r"),
        format!("{id}:Conserva  DOS espacios."),
        format!("{id}:\r"),
    ]);
    assert!(r.host.spawned.lock().unwrap().is_empty());
}

fn wait_for(cond: impl Fn() -> bool) -> bool {
    for _ in 0..600 { if cond() { return true; } std::thread::sleep(Duration::from_millis(15)); }
    false
}

fn result(outcome: ToolOutcome) -> String {
    match outcome { ToolOutcome::Result(text) => text, ToolOutcome::Ask(q) => panic!("unexpected question: {q}") }
}

#[test]
fn routine_model_mission_uses_saved_autonomy_but_not_unknown_destination_scope() {
    for project_root in [false, true] {
        let r = rig_with_project_root(project_root);
        r.memory.set_settings(&AutonomySettings { enabled: true, auto_spawn: true, auto_message: true, ..Default::default() }, 3).unwrap();
        let out = r.aether.run_tool(&Call { tool: "dispatch_mission".into(), args: serde_json::json!({"repo":r.repo(), "task":"agrega un test", "slug":"routine"}) }, 4000);
        if project_root {
            assert!(matches!(out, ToolOutcome::Ask(_)));
            assert!(!r.t.root.join("proj-worktrees/routine").exists());
            assert!(r.host.spawned.lock().unwrap().is_empty());
            assert!(!r.memory.audit_list(20).iter().any(|a| a.action_kind == "aether_dispatch_mission"));
        } else {
            assert!(matches!(out, ToolOutcome::Result(ref text) if text.contains("Creé el worktree")));
            assert!(r.t.root.join("proj-worktrees/routine").is_dir());
            assert!(!r.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Confirm { .. })));
            assert!(r.memory.audit_list(20).iter().any(|a| a.action_kind == "aether_dispatch_mission" && !a.approved_by_user && a.execution_status == "auto_ok"));
        }
        r.aether.stop_all();
    }
}

#[test]
fn many_missions_run_at_once_without_a_count_cap() {
    let r = rig();
    r.memory.set_settings(&AutonomySettings { enabled: true, auto_spawn: true, auto_message: true, ..Default::default() }, 3).unwrap();
    let slugs = ["uno", "dos", "tres", "cuatro", "cinco"];
    for slug in slugs {
        let out = result(r.aether.run_tool(&Call { tool: "dispatch_mission".into(), args: serde_json::json!({"repo":r.repo(), "task":"agrega un test", "slug":slug}) }, 4000));
        assert!(out.contains("Creé el worktree") && !out.contains("misiones en marcha"), "{slug}: {out}");
        assert!(r.t.root.join("proj-worktrees").join(slug).is_dir(), "{slug}");
    }
    assert_eq!(r.host.spawned.lock().unwrap().len(), slugs.len(), "every mission got its own terminal");
    assert_eq!(r.memory.audit_list(50).iter().filter(|a| a.action_kind == "aether_dispatch_mission" && a.execution_status == "auto_ok").count(), slugs.len());
    r.aether.stop_all();
}

#[test]
fn external_worktree_groups_with_parent_without_a_mission() {
    let r = rig();
    let external = r.t.root.join("external-tree");
    git(&r.t.repo, &["worktree", "add", "-b", "external-branch", external.to_str().unwrap()]);
    let mut event = crate::model::AgentEvent::new(crate::model::Agent::Claude, "external", 1, crate::model::Kind::SessionStart);
    event.project = Some(external.to_string_lossy().into_owned());
    r.store.push(event);
    let metadata = workspace::worktree_project(&external).unwrap();
    assert_eq!(metadata.path, external);
    assert_eq!(metadata.parent, r.t.repo);
    assert_eq!(metadata.branch.as_deref(), Some("external-branch"));
    assert!(r.aether.mission_project_groups().iter().any(|(tree, parent)| std::path::Path::new(tree) == external && std::path::Path::new(parent) == r.t.repo));
    assert!(r.host.log.lock().unwrap().is_empty(), "display grouping never types or launches");
    assert!(workspace::worktree_project(&r.t.repo).is_none(), "ordinary repository is not a worktree");
}

#[test]
fn declares_task_done_instruction_is_delivered_in_one_clean_submission() {
    let r = rig();
    let q = r.aether.run_tool(&Call { tool: "start_agent".into(), args: serde_json::json!({
        "program":"claude", "folder":r.repo(), "task":"revisa README\nagrega tests"
    }) }, 4000);
    assert!(matches!(q, ToolOutcome::Ask(ref text) if text.contains("revisa README agrega tests")));
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert!(wait_for(|| r.says().iter().any(|s| s.contains("Ya le pasé"))));
    let instruction = crate::aether::edit::handoff::TASK_DONE_INSTRUCTION;
    assert!(instruction.contains("Si necesitas compilar") && instruction.ends_with("AETHER:TASK_DONE"));
    assert_eq!(*r.host.log.lock().unwrap(), [format!("spawn claude {}", r.repo()), format!("n1:revisa README agrega tests {instruction}"), "n1:\r".into()]);
    assert_eq!(r.memory.audit_list(20).iter().filter(|a| a.action_kind == "aether_task" && a.execution_status == "ok").count(), 1);
    r.aether.stop_all();
}

fn native_link_race(r: &Rig, replacement_program: &str) {
    let mut native: SessionInfo = serde_json::from_value(serde_json::json!({
        "id":"n1", "program":"claude", "title":"Claude", "cwd":r.repo(),
        "startedMs":1000, "alive":true, "idleMs":5000
    })).unwrap();
    native.agents = vec![crate::terminal::protocol::native_launch_run("n1", "claude", &native.cwd, 1000).unwrap()];
    let mut linked = native.clone();
    linked.program = replacement_program.into();
    linked.linked_session_id = Some("feed".into());
    linked.agents.clear();
    *r.host.sessions.lock().unwrap() = Some(vec![native]);
    *r.host.link_on_write.lock().unwrap() = Some(linked);
}

#[test]
fn delivery_native_link_race_refetches_once_after_zero_byte_rejection() {
    let r = rig();
    native_link_race(&r, "claude");
    r.aether.deliver_later("n1".into(), "initial task".into(), false);
    assert!(wait_for(|| r.says().iter().any(|s| s.contains("Ya le pasé"))));
    assert_eq!(*r.host.log.lock().unwrap(), ["n1:initial task", "n1:\r"]);
    assert_eq!(r.host.write_attempts.load(Ordering::SeqCst), 3);
    let rows: Vec<_> = r.memory.audit_list(20).into_iter().filter(|a| a.action_kind == "aether_task").collect();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows.iter().filter(|a| a.execution_status == "ok" && a.target_session.as_deref().unwrap().contains("owner=feed")).count(), 1);
    assert_eq!(rows.iter().filter(|a| a.execution_status == "failed").count(), 1);
}

#[test]
fn delivery_native_link_race_second_rejection_is_not_retried() {
    let r = rig();
    native_link_race(&r, "claude");
    *r.host.input_error.lock().unwrap() = Some(TermError::not_found());
    r.aether.deliver_later("n1".into(), "initial task".into(), false);
    assert!(wait_for(|| !r.says().is_empty()));
    assert!(r.host.log.lock().unwrap().is_empty());
    assert_eq!(r.host.write_attempts.load(Ordering::SeqCst), 2);
    assert_eq!(r.memory.audit_list(20).iter().filter(|a| a.action_kind == "aether_task" && a.execution_status == "failed").count(), 2);
}

#[test]
fn delivery_native_link_race_never_substitutes_another_agent() {
    let r = rig();
    native_link_race(&r, "codex");
    r.aether.deliver_later("n1".into(), "initial task".into(), false);
    assert!(wait_for(|| !r.says().is_empty()));
    assert!(r.host.log.lock().unwrap().is_empty());
    assert_eq!(r.host.write_attempts.load(Ordering::SeqCst), 1);
    assert!(!r.memory.audit_list(20).iter().any(|a| a.action_kind == "aether_task" && a.execution_status == "ok"));
}

#[test]
fn delivery_waits_for_observed_output_before_typing_once() {
    let r = rig();
    r.host.spawned.lock().unwrap().push(("n1".into(), r.repo()));
    r.host.tail.lock().unwrap().clear();
    r.aether.deliver_later("n1".into(), "initial task".into(), false);
    std::thread::sleep(Duration::from_millis(150));
    assert!(r.host.log.lock().unwrap().is_empty(), "spawn-clock quiet is not readiness");
    assert!(!r.memory.audit_list(20).iter().any(|a| a.action_kind == "aether_task"));
    r.host.tail.lock().unwrap().push("ready".into());
    assert!(wait_for(|| r.says().iter().any(|s| s.contains("Ya le pasé"))));
    assert_eq!(*r.host.log.lock().unwrap(), vec!["n1:initial task", "n1:\r"]);
    assert_eq!(r.memory.audit_list(20).iter().filter(|a| a.action_kind == "aether_task" && a.execution_status == "ok").count(), 1);
}

#[test]
fn delivery_ambiguous_write_is_not_replayed_or_claimed_accepted() {
    let r = rig();
    r.host.spawned.lock().unwrap().push(("n1".into(), r.repo()));
    *r.host.input_error.lock().unwrap() = Some(TermError::timeout());
    r.aether.deliver_later("n1".into(), "initial task".into(), false);
    assert!(wait_for(|| r.says().iter().any(|s| s.contains("terminal se conserva"))));
    *r.host.input_error.lock().unwrap() = None;
    std::thread::sleep(Duration::from_millis(100));
    assert!(r.host.log.lock().unwrap().is_empty());
    assert_eq!(r.host.write_attempts.load(Ordering::SeqCst), 1);
    assert!(!r.says().iter().any(|s| s.contains("Ya le pasé")));
    assert_eq!(r.memory.audit_list(20).iter().filter(|a| a.action_kind == "aether_task" && a.execution_status == "failed").count(), 1);
}

#[test]
fn delivery_partial_text_without_enter_never_replays_or_starts_watch() {
    let r = rig();
    r.host.spawned.lock().unwrap().push(("n1".into(), r.repo()));
    r.host.fail_enter.store(true, Ordering::SeqCst);
    let watched = Arc::new(AtomicBool::new(false));
    let flag = watched.clone();
    r.aether.deliver_then("n1".into(), "initial task".into(), false, Some(Box::new(move || flag.store(true, Ordering::SeqCst))));
    assert!(wait_for(|| r.says().iter().any(|s| s.contains("parcialmente"))));
    r.host.fail_enter.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(*r.host.log.lock().unwrap(), vec!["n1:initial task"]);
    assert_eq!(r.host.write_attempts.load(Ordering::SeqCst), 2);
    assert!(!watched.load(Ordering::SeqCst));
    assert!(!r.says().iter().any(|s| s.contains("Ya le pasé")));
    assert_eq!(r.memory.audit_list(20).iter().filter(|a| a.action_kind == "aether_task" && a.execution_status == "failed").count(), 1);
}

#[test]
fn unconfirmed_binding_withholds_task_and_watch_without_killing_the_terminal() {
    let r = rig();
    *r.aether.binding_wait.lock().unwrap() = Duration::from_secs(3);
    r.host.spawned.lock().unwrap().push(("n1".into(), r.repo()));
    *r.host.input_error.lock().unwrap() = Some(crate::terminal::gentle_extension::binding_unconfirmed());
    let watched = Arc::new(AtomicBool::new(false));
    let flag = watched.clone();
    r.aether.deliver_then("n1".into(), "exact user task".into(), false, Some(Box::new(move || { flag.store(true, Ordering::SeqCst); })));
    assert!(wait_for(|| r.says().iter().any(|s| s.contains("No se confirmó el enlace del perfil solicitado"))));
    assert!(r.host.log.lock().unwrap().is_empty(), "no task, enter, trust answer or kill");
    assert!(r.host.alive.load(Ordering::SeqCst));
    assert!(!watched.load(Ordering::SeqCst));
    assert!(!r.says().iter().any(|s| s.contains("Ya le pasé")));
    let audit = r.memory.audit_list(20);
    assert_eq!(audit.iter().filter(|a| a.action_kind == "aether_task" && a.execution_status == "failed").count(), 1);
}

#[test]
fn a_task_waits_for_the_profile_binding_that_arrives_after_the_agent_looks_ready_and_is_typed_once() {
    // Seen on a real Gentle Shell: quiet 4 s after the launch, its profile acknowledged at 44 s. The early refusal sent
    // nothing, so the task waits for the binding (one audit row) instead of being dropped.
    let r = rig();
    r.host.spawned.lock().unwrap().push(("n1".into(), r.repo()));
    *r.host.input_error.lock().unwrap() = Some(crate::terminal::gentle_extension::binding_unconfirmed());
    let watched = Arc::new(AtomicBool::new(false));
    let flag = watched.clone();
    r.aether.deliver_then("n1".into(), "exact user task".into(), false, Some(Box::new(move || { flag.store(true, Ordering::SeqCst); })));
    std::thread::sleep(Duration::from_millis(400));
    assert!(r.host.log.lock().unwrap().is_empty() && r.says().is_empty(), "still waiting for the binding: {:?}", r.says());
    *r.host.input_error.lock().unwrap() = None;
    assert!(wait_for(|| watched.load(Ordering::SeqCst)), "{:?}", r.says());
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))), "{:?} {:?}", r.says(), r.host.log.lock().unwrap());
    assert_eq!(*r.host.log.lock().unwrap(), ["n1:exact user task", "n1:\r"]);
    assert!(r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea")) && !r.says().iter().any(|s| s.contains("No se confirmó")), "{:?}", r.says());
    let rows: Vec<String> = r.memory.audit_list(20).into_iter().filter(|a| a.action_kind == "aether_task").map(|a| a.execution_status).collect();
    assert_eq!(rows, ["ok"], "one row for the one task");
}

#[test]
fn a_task_waits_for_the_profile_binding_past_the_normal_task_deadline() {
    let r = rig();
    r.host.spawned.lock().unwrap().push(("n1".into(), r.repo()));
    *r.host.input_error.lock().unwrap() = Some(crate::terminal::gentle_extension::binding_unconfirmed());
    r.aether.deliver_then("n1".into(), "exact user task".into(), false, None);

    // The rig's normal task wait is 3 s; the missing binding alone must not expire it.
    std::thread::sleep(Duration::from_millis(3_600));
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(!r.says().iter().any(|s| s.contains("No se confirmó")), "binding wait expired at the normal task deadline: {:?}", r.says());

    *r.host.input_error.lock().unwrap() = None;
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))), "{:?}", r.says());
    assert_eq!(*r.host.log.lock().unwrap(), ["n1:exact user task", "n1:\r"]);
    let rows: Vec<String> = r.memory.audit_list(20).into_iter().filter(|a| a.action_kind == "aether_task").map(|a| a.execution_status).collect();
    assert_eq!(rows, ["ok"], "one row for the one task");
    assert!(!r.says().iter().any(|s| s.contains("No se confirmó")), "{:?}", r.says());
}

#[test]
fn successful_guarded_delivery_occurs_once_and_does_not_claim_execution() {
    let r = rig();
    r.host.spawned.lock().unwrap().push(("n1".into(), r.repo()));
    let watched = Arc::new(AtomicBool::new(false));
    let flag = watched.clone();
    r.aether.deliver_then("n1".into(), "exact user task".into(), false, Some(Box::new(move || { flag.store(true, Ordering::SeqCst); })));
    assert!(wait_for(|| watched.load(Ordering::SeqCst)));
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))), "{:?} {:?}", r.says(), r.host.log.lock().unwrap());
    assert_eq!(*r.host.log.lock().unwrap(), ["n1:exact user task", "n1:\r"]);
    assert!(r.says().iter().any(|s| s.contains("aún no veo actividad suya")));
    assert_eq!(r.memory.audit_list(20).iter().filter(|a| a.action_kind == "aether_task" && a.execution_status == "ok").count(), 1);
}

/// One Gentle Shell terminal `n1`, as the host lists it: owned by its Pi session from the launch on.
fn gentle_shell(r: &Rig, idle_ms: u64) -> SessionInfo {
    serde_json::from_value(serde_json::json!({
        "id":"n1", "program":"gentle-shell", "title":"Gentle Shell", "cwd":r.repo(), "linkedSessionId":"pi-1",
        "startedMs":1000, "alive":true, "idleMs":idle_ms
    })).unwrap()
}

/// A Gentle Shell that draws what is typed into its editor and, like Pi, answers an Enter that comes while it starts
/// with «Startup is still in progress» (once: the same status line is not printed twice) and keeps the text. The
/// Enter number `accepts` submits: the prompt moves to the chat and the terminal keeps writing.
fn pi_like(r: &Rig, accepts: usize) -> Arc<AtomicU64> {
    *r.host.sessions.lock().unwrap() = Some(vec![gentle_shell(r, 5_000)]);
    *r.host.tail.lock().unwrap() = vec!["─ ✿ waiting for input──── [ Panel ] INSERT ─".into(), "›   type, or / for commands".into()];
    let enters = Arc::new(AtomicU64::new(0));
    let (count, quiet) = (enters.clone(), gentle_shell(r, 5_000));
    *r.host.on_write.lock().unwrap() = Some(Box::new(move |host: &Host, bytes: &[u8]| {
        let mut screen = host.tail.lock().unwrap();
        if bytes != b"\r" {
            screen.push(format!("› {}", String::from_utf8_lossy(bytes)));
            return;
        }
        let n = count.fetch_add(1, Ordering::SeqCst) as usize + 1;
        if n == 1 && accepts > 1 { screen.push(" Startup is still in progress".into()); }
        if n == accepts {
            screen.push("  ❯ exact user task".into());
            screen.push("─ ✾ working…────".into());
            let mut busy = quiet.clone();
            busy.idle_ms = Some(20);
            *host.sessions.lock().unwrap() = Some(vec![busy]);
        }
    }));
    enters
}

fn task_rows(r: &Rig) -> Vec<String> {
    r.memory.audit_list(20).into_iter().filter(|a| a.action_kind == "aether_task").map(|a| a.execution_status).collect()
}

#[test]
fn an_enter_refused_by_a_starting_gentle_shell_is_pressed_again_and_the_text_is_typed_once() {
    // Reproduced on Gentle Shell 4.8.0: text and Enter that arrive during startup leave the text in the editor under
    // «Startup is still in progress»; an Enter after startup submits it. A second refusal prints nothing new.
    let r = rig();
    let enters = pi_like(&r, 3);
    let watched = Arc::new(AtomicBool::new(false));
    let flag = watched.clone();
    r.aether.deliver_then("n1".into(), "exact user task".into(), false, Some(Box::new(move || flag.store(true, Ordering::SeqCst))));
    assert!(wait_for(|| watched.load(Ordering::SeqCst)), "{:?} {:?}", r.says(), r.host.log.lock().unwrap());
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))), "{:?} {:?}", r.says(), r.host.log.lock().unwrap());
    assert_eq!(*r.host.log.lock().unwrap(), ["n1:exact user task", "n1:\r", "n1:\r", "n1:\r"], "the text once, Enter until it is taken");
    assert_eq!(enters.load(Ordering::SeqCst), 3);
    assert!(r.says().iter().any(|s| s == "Ya le pasé la tarea al agente nuevo (gentle-shell) y se puso a trabajar."), "{:?}", r.says());
    assert_eq!(task_rows(&r), ["ok"]);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(enters.load(Ordering::SeqCst), 3, "no Enter into an agent that is already working");
}

#[test]
fn a_gentle_shell_that_takes_the_first_enter_gets_exactly_one() {
    let r = rig();
    let enters = pi_like(&r, 1);
    r.aether.deliver_later("n1".into(), "exact user task".into(), false);
    assert!(wait_for(|| r.says().iter().any(|s| s.contains("y se puso a trabajar"))), "{:?}", r.says());
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(*r.host.log.lock().unwrap(), ["n1:exact user task", "n1:\r"]);
    assert_eq!(enters.load(Ordering::SeqCst), 1);
    assert_eq!(task_rows(&r), ["ok"]);
}

#[test]
fn a_gentle_shell_that_never_finishes_starting_keeps_the_text_and_the_user_is_told() {
    let r = rig();
    let enters = pi_like(&r, usize::MAX);
    let watched = Arc::new(AtomicBool::new(false));
    let flag = watched.clone();
    r.aether.deliver_then("n1".into(), "exact user task".into(), false, Some(Box::new(move || flag.store(true, Ordering::SeqCst))));
    assert!(wait_for(|| r.says().iter().any(|s| s.contains("sigue arrancando") && s.contains("quedó en su editor"))), "{:?}", r.says());
    let log = r.host.log.lock().unwrap().clone();
    assert_eq!(log.iter().filter(|w| w.as_str() == "n1:exact user task").count(), 1, "never typed twice: {log:?}");
    assert!((2..=8).contains(&enters.load(Ordering::SeqCst)), "bounded Enters: {log:?}");
    assert!(watched.load(Ordering::SeqCst), "a mission's watch starts with the first Enter: the user may press the one that submits it");
    assert!(!r.says().iter().any(|s| s.contains("Ya le pasé")));
    assert_eq!(task_rows(&r), ["failed"]);
}

#[test]
fn the_agents_own_events_after_the_typing_prove_it_took_the_task() {
    let r = rig();
    r.host.spawned.lock().unwrap().push(("n1".into(), r.repo()));
    let store = r.store.clone();
    *r.host.on_write.lock().unwrap() = Some(Box::new(move |host: &Host, bytes: &[u8]| {
        if bytes == b"\r" {
            store.push(crate::model::AgentEvent::new(crate::model::Agent::Claude, "radar-n1", crate::collector::now_ms(), crate::model::Kind::Prompt));
        } else {
            host.tail.lock().unwrap().push(format!("> {}", String::from_utf8_lossy(bytes)));
        }
    }));
    r.aether.deliver_later("n1".into(), "exact user task".into(), false);
    assert!(wait_for(|| r.says().iter().any(|s| s == "Ya le pasé la tarea al agente nuevo (claude) y la recibió.")), "{:?}", r.says());
    assert_eq!(*r.host.log.lock().unwrap(), ["n1:exact user task", "n1:\r"]);
    assert_eq!(task_rows(&r), ["ok"]);
}

#[test]
fn events_from_before_the_typing_or_from_another_session_prove_nothing() {
    let r = rig();
    r.host.spawned.lock().unwrap().push(("n1".into(), r.repo()));
    r.store.push(crate::model::AgentEvent::new(crate::model::Agent::Claude, "radar-n1", 5, crate::model::Kind::Prompt));
    let store = r.store.clone();
    *r.host.on_write.lock().unwrap() = Some(Box::new(move |host: &Host, bytes: &[u8]| {
        if bytes == b"\r" {
            store.push(crate::model::AgentEvent::new(crate::model::Agent::Claude, "someone-else", crate::collector::now_ms(), crate::model::Kind::Prompt));
            store.push(crate::model::AgentEvent::new(crate::model::Agent::Claude, "radar-n1", crate::collector::now_ms(), crate::model::Kind::SessionStart));
        } else {
            host.tail.lock().unwrap().push(format!("> {}", String::from_utf8_lossy(bytes)));
        }
    }));
    r.aether.deliver_later("n1".into(), "exact user task".into(), false);
    assert!(wait_for(|| r.says().iter().any(|s| s.contains("aún no veo actividad suya"))), "{:?}", r.says());
    assert!(!r.says().iter().any(|s| s.contains("la recibió") || s.contains("se puso a trabajar")));
    assert_eq!(*r.host.log.lock().unwrap(), ["n1:exact user task", "n1:\r"]);
}

#[test]
fn a_question_that_takes_the_screen_after_the_typing_is_never_answered_with_enter() {
    let r = rig();
    r.host.spawned.lock().unwrap().push(("n1".into(), r.repo()));
    *r.host.on_write.lock().unwrap() = Some(Box::new(|host: &Host, _: &[u8]| {
        host.tail.lock().unwrap().push("Do you trust the files in this folder?".into());
    }));
    let watched = Arc::new(AtomicBool::new(false));
    let flag = watched.clone();
    r.aether.deliver_then("n1".into(), "exact user task".into(), false, Some(Box::new(move || flag.store(true, Ordering::SeqCst))));
    assert!(wait_for(|| r.says().iter().any(|s| s.contains("no pulsé Enter"))), "{:?}", r.says());
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(*r.host.log.lock().unwrap(), ["n1:exact user task"], "Enter would have answered the question");
    assert!(!watched.load(Ordering::SeqCst));
    assert_eq!(task_rows(&r), ["failed"]);
}

#[test]
fn enter_waits_until_the_input_shows_the_text() {
    // An Enter right behind the text is read by some programs as part of a paste, and by one that is not reading
    // yet as nothing at all.
    let r = rig();
    r.host.spawned.lock().unwrap().push(("n1".into(), r.repo()));
    let times: Arc<Mutex<Vec<(bool, std::time::Instant)>>> = Arc::new(Mutex::new(vec![]));
    let seen = times.clone();
    *r.host.on_write.lock().unwrap() = Some(Box::new(move |_: &Host, bytes: &[u8]| seen.lock().unwrap().push((bytes == b"\r", std::time::Instant::now()))));
    r.aether.deliver_later("n1".into(), "exact user task".into(), false);
    assert!(wait_for(|| times.lock().unwrap().len() == 1));
    std::thread::sleep(Duration::from_millis(120));
    let shown = std::time::Instant::now();
    r.host.tail.lock().unwrap().push("> exact user task".into());
    assert!(wait_for(|| times.lock().unwrap().len() == 2));
    let times = times.lock().unwrap();
    assert!(times[1].0 && times[1].1 >= shown, "Enter came after the echo");
}

#[test]
fn a_task_that_names_a_question_word_is_still_submitted() {
    // The echo of «arregla el login» in the agent's input is the user's task, not the agent asking to log in.
    for task in ["arregla el login de la app", "choose the fastest fix and apply it", "add a dark theme toggle to settings", "allow users to export csv"] {
        for pi in [true, false] {
            let r = rig();
            if pi {
                pi_like(&r, 1);
            } else {
                r.host.spawned.lock().unwrap().push(("n1".into(), r.repo()));
                *r.host.on_write.lock().unwrap() = Some(Box::new(|host: &Host, bytes: &[u8]| {
                    if bytes != b"\r" { host.tail.lock().unwrap().push(format!("> {}", String::from_utf8_lossy(bytes))); }
                }));
            }
            r.aether.deliver_later("n1".into(), task.into(), false);
            assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))), "{task} (pi: {pi}): {:?}", r.says());
            assert_eq!(*r.host.log.lock().unwrap(), [format!("n1:{task}"), "n1:\r".to_string()], "{task} (pi: {pi})");
            assert_eq!(task_rows(&r), ["ok"]);
        }
    }
}

#[test]
fn stopping_after_a_stated_refusal_never_reports_the_task_as_passed() {
    let r = rig();
    let enters = pi_like(&r, usize::MAX);
    r.aether.deliver_later("n1".into(), "exact user task".into(), false);
    assert!(wait_for(|| enters.load(Ordering::SeqCst) >= 1 && r.host.tail.lock().unwrap().iter().any(|l| l.contains("Startup is still in progress"))));
    r.aether.stop_all();
    assert!(wait_for(|| r.says().iter().any(|s| s.contains("quedó en su editor"))), "{:?}", r.says());
    assert!(!r.says().iter().any(|s| s.contains("Ya le pasé")), "{:?}", r.says());
    assert_eq!(task_rows(&r), ["failed"]);
}

#[test]
fn a_delivery_stopped_between_the_text_and_enter_says_the_text_was_left_unsent() {
    let r = rig();
    r.host.spawned.lock().unwrap().push(("n1".into(), r.repo()));
    *r.host.on_write.lock().unwrap() = Some(Box::new(|_: &Host, _: &[u8]| {})); // still starting: nothing shows yet
    r.aether.deliver_later("n1".into(), "exact user task".into(), false);
    assert!(wait_for(|| r.host.log.lock().unwrap().len() == 1));
    r.aether.stop_all();
    assert!(wait_for(|| r.says().iter().any(|s| s.contains("se detuvo antes de pulsar Enter") && s.contains("sin enviar"))), "{:?}", r.says());
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(*r.host.log.lock().unwrap(), ["n1:exact user task"]);
    assert_eq!(task_rows(&r), ["failed"]);
}

/// What Codex 0.169.1 drew over its input when a live run typed a task into it (2026-11-18), as the host's `tail`
/// gave it. Enter there chose «Update now» and ran `npm install -g @openai/codex`.
const CODEX_UPDATE_PROMPT: [&str; 6] = [
    "Updat available · 0.169.1 → 0.170.0",
    "Release noes: https://github.com/openai/codex/releases/latest",
    "› 1. Update now (runs `npm install -g @openai/codex`)",
    "2.Skip",
    "3.Skipuntilnextversion",
    "enter continue · esc skip",
];

#[test]
fn codex_loading_with_a_composer_is_not_ready_for_a_first_task() {
    let r = rig();
    *r.host.listed_program.lock().unwrap() = Some("codex");
    r.host.spawned.lock().unwrap().push(("n1".into(), r.repo()));
    let loading = [">_ OpenAI Codex (v0.178.0)", "     loading", "› Ask Codex to do anything", "? for shortcuts"];
    *r.host.screen.lock().unwrap() = Some(loading.map(String::from).to_vec());
    r.aether.deliver_later("n1".into(), "initial task".into(), false);
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(r.host.write_attempts.load(Ordering::SeqCst), 0, "the initial composer can precede the trust prompt");
    *r.host.screen.lock().unwrap() = Some(["Trust this folder?", "› 1. Trust and continue", "2. Back"].map(String::from).to_vec());
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(r.host.write_attempts.load(Ordering::SeqCst), 0);
    assert!(task_rows(&r).is_empty());
    // Only a new, ready screen supplied by the fixture may let the pending task through.
    *r.host.screen.lock().unwrap() = None;
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))), "{:?}", r.says());
    assert_eq!(r.host.write_attempts.load(Ordering::SeqCst), 2);
    assert_eq!(task_rows(&r), ["ok"]);
}

#[test]
fn enter_is_never_pressed_into_codexs_update_prompt() {
    assert!(crate::aether::looks_like_question(&CODEX_UPDATE_PROMPT.map(String::from)));
    assert!(crate::aether::looks_like_question(&["2.Skip".to_string(), "3.Skipuntilnextversion".into(), "enter continue · esc skip".into()]), "found with its words glued");
    let r = rig();
    r.host.spawned.lock().unwrap().push(("n1".into(), r.repo()));
    // The prompt takes the screen after the text went in; the text shows nowhere.
    *r.host.on_write.lock().unwrap() = Some(Box::new(|host: &Host, _: &[u8]| host.tail.lock().unwrap().extend(CODEX_UPDATE_PROMPT.map(String::from))));
    let watched = Arc::new(AtomicBool::new(false));
    let flag = watched.clone();
    r.aether.deliver_then("n1".into(), "initial task".into(), false, Some(Box::new(move || flag.store(true, Ordering::SeqCst))));
    assert!(wait_for(|| r.says().iter().any(|s| s.contains("parece estar preguntándote algo y no pulsé Enter"))), "{:?}", r.says());
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(*r.host.log.lock().unwrap(), ["n1:initial task"]);
    assert!(!watched.load(Ordering::SeqCst));
    assert_eq!(task_rows(&r), ["failed"]);
}

#[test]
fn no_enter_while_the_text_does_not_show_in_an_input_whatever_else_the_screen_does() {
    // A dialog no list of phrases knows: the screen changes, the text is nowhere, and Enter would answer the dialog.
    let r = rig();
    r.host.spawned.lock().unwrap().push(("n1".into(), r.repo()));
    *r.host.on_write.lock().unwrap() = Some(Box::new(|host: &Host, _: &[u8]| host.tail.lock().unwrap().push("  ▸ Reiniciar ahora    Más tarde".into())));
    r.aether.deliver_later("n1".into(), "initial task".into(), false);
    assert!(wait_for(|| r.says().iter().any(|s| s.contains("no apareció en su entrada y no pulsé Enter"))), "{:?}", r.says());
    assert_eq!(*r.host.log.lock().unwrap(), ["n1:initial task"]);
    assert!(!r.says().iter().any(|s| s.contains("Ya le pasé")));
    assert_eq!(task_rows(&r), ["failed"]);
}

/// 2026-12-01: two agents started from one message, and the user had to press Enter in both terminals. The host's
/// transcript kept Claude Code's answered trust dialog under the pieces of the wrapped task («parece estar
/// preguntándote algo»), and agy's repaint split its task into pieces with no start («no apareció en su entrada»).
/// The screen the host draws showed each task in its input, with nothing else asked.
#[test]
fn a_task_the_drawn_screen_shows_in_its_input_is_submitted_whatever_the_transcript_kept() {
    let claude_task = "Corregir dos fallos de Aether al crear varios agentes desde el chat. Confirma que el usuario no tenga que pulsar Intro y nunca contestes un aviso de trust";
    let agy_task = "Quiero arreglar como se visualiza la interfaz del proyecto x y que la vista del chat se sienta mejor";
    for (program, task, transcript, drawn) in [
        ("claude", claude_task,
            vec!["Do you trust the files in this folder?", "❯ 1. Yes, proceed", "Enter to confirm · Esc to exit", "│ > Corregir dos fallos de Aether al crear │", "varios agentes desde el chat. Confirma", "│ trust │"],
            vec!["╭──────────────────────────────────────────╮", "│ > Corregir dos fallos de Aether al crear │", "│   varios agentes desde el chat. Confirma │", "│   que el usuario no tenga que pulsar     │", "│   Intro y nunca contestes un aviso de    │", "│   trust                                  │", "╰──────────────────────────────────────────╯", "  ? for shortcuts"]),
        ("agy", agy_task,
            vec!["Antigravity CLI 1.5.20", "> Auto mode: edits & safe commands run automatically", "Quiero arreglar como se visual", "iza la interfaz"],
            vec!["Antigravity CLI 1.5.20", "", "> Quiero arreglar como se visualiza la interfaz del proyecto x y que", "  la vista del chat se sienta mejor", "", "  ctrl+c to exit"]),
    ] {
        let r = rig();
        *r.host.listed_program.lock().unwrap() = Some(program);
        r.host.spawned.lock().unwrap().push(("n1".into(), r.repo()));
        *r.host.screen.lock().unwrap() = Some(vec!["".into()]);
        let (transcript, drawn): (Vec<String>, Vec<String>) = (transcript.iter().map(|l| l.to_string()).collect(), drawn.iter().map(|l| l.to_string()).collect());
        *r.host.on_write.lock().unwrap() = Some(Box::new(move |host: &Host, bytes: &[u8]| {
            if bytes != b"\r" {
                host.tail.lock().unwrap().extend(transcript.clone());
                *host.screen.lock().unwrap() = Some(drawn.clone());
            }
        }));
        r.aether.deliver_later("n1".into(), task.into(), false);
        assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))), "{program}: {:?}", r.says());
        assert_eq!(*r.host.log.lock().unwrap(), [format!("n1:{task}"), "n1:\r".to_string()], "{program}");
        assert_eq!(task_rows(&r), ["ok"], "{program}");
    }
}

#[test]
fn enter_is_never_pressed_into_a_dialog_the_drawn_screen_shows() {
    // The transcript would read as the echo of the task; the screen shows a dialog, and Enter would answer it.
    let r = rig();
    r.host.spawned.lock().unwrap().push(("n1".into(), r.repo()));
    *r.host.screen.lock().unwrap() = Some(vec!["".into()]);
    *r.host.on_write.lock().unwrap() = Some(Box::new(|host: &Host, bytes: &[u8]| {
        if bytes != b"\r" {
            host.tail.lock().unwrap().push(format!("> {}", String::from_utf8_lossy(bytes)));
            *host.screen.lock().unwrap() = Some(["Do you trust the files in this folder?", "❯ 1. Yes, proceed", "  2. No, exit", "Enter to confirm · Esc to exit"].map(String::from).to_vec());
        }
    }));
    r.aether.deliver_later("n1".into(), "initial task".into(), false);
    assert!(wait_for(|| r.says().iter().any(|s| s.contains("parece estar preguntándote algo y no pulsé Enter"))), "{:?}", r.says());
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(*r.host.log.lock().unwrap(), ["n1:initial task"]);
    assert_eq!(task_rows(&r), ["failed"]);
}

#[test]
fn a_long_task_the_input_folds_into_a_paste_marker_is_still_submitted() {
    let r = rig();
    r.host.spawned.lock().unwrap().push(("n1".into(), r.repo()));
    *r.host.on_write.lock().unwrap() = Some(Box::new(|host: &Host, bytes: &[u8]| {
        if bytes != b"\r" { host.tail.lock().unwrap().push("> [Pasted text #1 +0 lines]".into()); }
    }));
    let task = "revisa ".repeat(200);
    r.aether.deliver_later("n1".into(), task.trim().to_owned(), false);
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))), "{:?}", r.says());
    assert_eq!(r.host.log.lock().unwrap().len(), 2);
    assert_eq!(task_rows(&r), ["ok"]);
}

/// A native launch (no session yet) that the feed links to its session right after the text went in.
fn linked_after_the_text(r: &Rig, linked_program: &str) {
    let mut native: SessionInfo = serde_json::from_value(serde_json::json!({
        "id":"n1", "program":"codex", "title":"Codex", "cwd":r.repo(), "startedMs":1000, "alive":true, "idleMs":5000
    })).unwrap();
    native.agents = vec![crate::terminal::protocol::native_launch_run("n1", "codex", &native.cwd, 1000).unwrap()];
    let mut linked = native.clone();
    linked.program = linked_program.into();
    linked.linked_session_id = Some("feed".into());
    linked.agents.clear();
    *r.host.sessions.lock().unwrap() = Some(vec![native]);
    *r.host.on_write.lock().unwrap() = Some(Box::new(move |host: &Host, bytes: &[u8]| {
        if bytes != b"\r" {
            host.tail.lock().unwrap().push(format!("› {}", String::from_utf8_lossy(bytes)));
            *host.sessions.lock().unwrap() = Some(vec![linked.clone()]);
        }
    }));
}

#[test]
fn a_native_launch_linked_between_the_text_and_enter_still_gets_its_enter() {
    let r = rig();
    linked_after_the_text(&r, "codex");
    r.aether.deliver_later("n1".into(), "initial task".into(), false);
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))), "{:?}", r.says());
    assert_eq!(*r.host.log.lock().unwrap(), ["n1:initial task", "n1:\r"]);
    assert_eq!(r.host.write_attempts.load(Ordering::SeqCst), 3, "the text, the Enter the host refused before writing, the Enter as the linked owner");
    assert_eq!(task_rows(&r), ["ok"]);
}

#[test]
fn an_enter_is_never_given_to_another_program_that_took_the_terminal() {
    let r = rig();
    linked_after_the_text(&r, "claude");
    r.aether.deliver_later("n1".into(), "initial task".into(), false);
    assert!(wait_for(|| r.says().iter().any(|s| s.contains("parcialmente"))), "{:?}", r.says());
    assert_eq!(*r.host.log.lock().unwrap(), ["n1:initial task"]);
    assert_eq!(task_rows(&r), ["failed"]);
}

#[test]
fn recommend_agent_suggests_among_the_programs_the_host_can_start() {
    let r = rig();
    let ui = result(r.aether.run_tool(&Call { tool: "recommend_agent".into(), args: serde_json::json!({"task": "arregla el CSS del menú"}) }, 4_000));
    // Its row in the chat says which request it answers (2026-12-01, «PARA QUÉ»).
    assert!(r.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Tool { tool, ok: true, summary } if tool == "recommend_agent" && summary.starts_with("para «arregla el CSS del menú» → "))), "{:?}", r.events.lock().unwrap());
    let ui: serde_json::Value = serde_json::from_str(&ui).unwrap();
    assert_eq!(ui["program"], "claude");
    assert_eq!(ui["fallback"], false);
    let docs: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "recommend_agent".into(), args: serde_json::json!({"task": "documenta el README"}) }, 4_000))).unwrap();
    // Gemini writes best on the boards of the tests, and agy is unavailable here: the next one is recommended, and it says so.
    assert_eq!((docs["program"].as_str(), docs["fallback"].as_bool(), docs["kind"].as_str()), (Some("claude"), Some(true), Some("docs")), "{docs}");
    // A task that only cites a document is not one to write it.
    let code: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "recommend_agent".into(), args: serde_json::json!({"task": "desarrolla lo que detalla docs/plan.md"}) }, 4_000))).unwrap();
    assert_eq!((code["program"].as_str(), code["fallback"].as_bool(), code["kind"].as_str()), (Some("claude"), Some(false), Some("development")), "{code}");
    // The three best answers, the first one being the program and the model of the recommendation.
    let top = ui["top"].as_array().unwrap();
    assert_eq!(top.iter().map(|p| (p["rank"].as_u64().unwrap(), p["program"].as_str().unwrap(), p["model"].as_str().unwrap())).collect::<Vec<_>>(),
        [(1, "claude", "claude-opus-5-6"), (2, "codex", "gpt-6.2-astra"), (3, "claude", "claude-sonnet-5-5")], "{ui}");
    assert_eq!((&top[0]["model"], &top[0]["effort"]), (&ui["model"], &ui["effort"]));
    assert_eq!((top[1]["why"].as_str(), ui["sources"].as_str()), (Some("2.º en Arena WebDev y 2.º en Arena Agent"), Some("Arena, 2026-12-15")));
    let review_with = |model: &'static str| -> serde_json::Value {
        r.aether.set_profile_source(Arc::new(move || vec![saved_profile("gemini-anthropic-mix", model, "medium")]));
        let call = Call { tool: "recommend_agent".into(), args: serde_json::json!({"task": "revisa el diff de esta rama"}) };
        serde_json::from_str(&result(r.aether.run_tool(&call, 4_000))).unwrap()
    };
    // Even when both scores reach 100, a saved profile on the previous version must not displace the successor.
    let review = review_with("claude-bridge/claude-opus-5-5");
    assert_eq!((review["program"].as_str(), review["model"].as_str()), (Some("claude"), Some("claude-opus-5-6")), "{review}");
    assert_eq!(review["top"][0]["model"], review["model"]);
    assert_eq!(review["top"][0]["estimated"], true);
    // With the same version, Gentle Shell is still preferred for review.
    let review = review_with("claude-bridge/claude-opus-5-6");
    assert_eq!((review["program"].as_str(), review["kind"].as_str()), (Some("gentle-shell"), Some("review")), "{review}");
    assert!(result(r.aether.run_tool(&Call { tool: "recommend_agent".into(), args: serde_json::json!({}) }, 4_000)).starts_with("refused:"));
}

#[test]
fn a_cloud_profile_draft_uses_an_isolated_branch_and_never_activates_the_project() {
    let r = rig();
    let call = Call { tool: "cloud_integration".into(), args: serde_json::json!({"action":"draft","folder":r.repo()}) };
    let ToolOutcome::Ask(q) = r.aether.cloud_tool(&call, 8000) else { panic!("draft proposal") };
    assert!(q.contains("aether/cloud-profile-") && q.contains(".aether/cloud.json"), "{q}");
    let worktree = r.t.root.join("proj-worktrees").join("cloud-profile");
    assert!(!worktree.exists() && r.host.spawned.lock().unwrap().is_empty());
    r.aether.say(if q.contains("AUTORIZO PELIGRO") { "AUTORIZO PELIGRO" } else { "sí" }).unwrap();
    assert!(worktree.join("README.md").is_file());
    assert!(git(&worktree, &["branch", "--show-current"]).starts_with("aether/cloud-profile-"));
    assert!(wait_for(|| r.host.log.lock().unwrap().iter().any(|s| s.contains("Draft .aether/cloud.json"))));
    assert!(!r.t.repo.join(".aether/cloud.json").exists());
    assert!(r.memory.cloud_projects().unwrap().is_empty());
}

#[test]
fn a_git_only_mission_types_its_policy_on_the_line_of_the_task() {
    let r = rig();
    r.memory.cloud_enable_for_test(&r.t.repo);
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "task": "arregla el CSS del menú", "slug": "menu-css"}))]);
    let q = r.aether.say("que un agente arregle el CSS del menú en proj").unwrap().reply;
    r.aether.say(if q.contains("AUTORIZO PELIGRO") { "AUTORIZO PELIGRO" } else { "sí" }).unwrap();
    let typed = wait_for_delivered_task(&r);
    let policy = crate::aether::cloud_policy::MISSION_INSTRUCTION;
    assert!(typed.contains(&format!("arregla el CSS del menú {policy} ")), "{typed}");
    assert!(!typed.contains(['\n', '\r']), "a line feed would send the task half typed: {typed:?}");
}

#[test]
fn a_mission_asks_once_then_works_in_its_own_worktree_and_reports_its_diff() {
    let r = rig();
    std::fs::write(r.t.repo.join("README.md"), "# proj\nuser work in progress\n").unwrap();
    let user_status = git(&r.t.repo, &["status", "--porcelain"]);
    let user_branch = git(&r.t.repo, &["branch", "--show-current"]);
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "task": "arregla el CSS del menú", "slug": "menu-css"}))]);
    let q = r.aether.say("que un agente arregle el CSS del menú en proj").unwrap().reply;
    let worktree = r.t.root.join("proj-worktrees").join("menu-css");
    assert!(q.starts_with("Para esto necesito tu OK: voy a crear un worktree aislado en "), "{q}");
    for part in [worktree.to_string_lossy().as_ref(), "rama aether/menu-css-", "los cambios sin commitear de tu árbol no entran", "Claude Code", "interfaz", "«arregla el CSS del menú Web: preguntar.", "Al terminar: haz commit de tu trabajo en esta rama"] {
        assert!(q.contains(part), "{part} missing from: {q}");
    }
    assert!(!worktree.exists() && r.host.log.lock().unwrap().is_empty(), "asking creates nothing");
    assert!(r.aether.mission_project_groups().is_empty(), "pending plans are not trusted created worktrees");
    assert!(r.aether.say_with("sí", true).unwrap().reply.starts_with("Por seguridad"), "not by voice");
    assert!(!worktree.exists());

    let done = r.aether.say("sí").unwrap().reply;
    assert!(done.starts_with("Hecho. Creé el worktree ") && done.contains("tu árbol y tus terminales no se tocan"), "{done}");
    // One sentence for what was done, then a line for each fact, never a paragraph.
    assert!(done.contains(&format!("\n\n- **Carpeta:** `{}`\n- **Rama:** `aether/menu-css-", worktree.to_string_lossy())) && done.contains("\n- **Por comprobar:** que la sesión responda. La tarea queda pendiente"), "{done}");
    assert!(worktree.join("README.md").is_file());
    assert!(git(&worktree, &["branch", "--show-current"]).starts_with("aether/menu-css-"));
    // Wait for every expected entry, the Enter included: it is typed after the task, on its own.
    assert!(wait_for(|| r.host.log.lock().unwrap().len() >= 4), "{:?}", r.host.log.lock().unwrap());
    assert_eq!(*r.host.log.lock().unwrap(), vec![format!("spawn claude {}", worktree.to_string_lossy()), format!("shared Cargo target {}", worktree.to_string_lossy()), format!("n1:arregla el CSS del menú {} {}", crate::aether::mission_web::Policy::Ask.notice("claude"), crate::aether::edit::handoff::FINISH_LINE), "n1:\r".to_string()]);
    let audit = r.memory.audit_list(20);
    assert!(audit.iter().any(|e| e.action_kind == "aether_dispatch_mission" && e.approved_by_user && e.execution_status == "ok"));
    assert!(audit.iter().any(|e| e.action_kind == "term_spawn" && e.approved_by_user));

    // The agent works, commits and leaves a file uncommitted; then its terminal ends.
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))));
    assert!(r.memory.audit_list(20).iter().any(|e| e.action_kind == "aether_task" && e.execution_status == "ok"), "the row closes once the Enter is in");
    r.host.idle.store(0, Ordering::SeqCst);
    std::fs::write(worktree.join("menu.css"), "nav { color: red }\n").unwrap();
    git(&worktree, &["add", "menu.css"]);
    git(&worktree, &["commit", "-q", "-m", "menu"]);
    std::fs::write(worktree.join("notes.md"), "pendiente\n").unwrap();
    std::thread::sleep(Duration::from_millis(100));
    r.host.alive.store(false, Ordering::SeqCst);
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Misión «menu-css»"))), "{:?}", r.says());
    let report = r.says().into_iter().find(|s| s.starts_with("Misión «menu-css»")).unwrap();
    assert_eq!(report, "Misión «menu-css» con Claude Code: el agente terminó (código 0). No está lista para integrar: tiene 1 cambio sin commitear; falta hacer commit.", "the result and what is missing, in one line");
    assert_eq!(git(&r.t.repo, &["status", "--porcelain"]), user_status, "the user's tree never changed");
    assert_eq!(git(&r.t.repo, &["branch", "--show-current"]), user_branch);

    let status: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "mission_status".into(), args: serde_json::json!({"mission": "menu-css"}) }, 8_000))).unwrap();
    let row = &status["rows"][0];
    assert_eq!(row["slug"], "menu-css");
    let log = r.host.log.lock().unwrap().clone();
    let groups = r.aether.mission_project_groups();
    assert_eq!(groups, vec![(worktree.to_string_lossy().into_owned(), r.repo())]);
    assert_eq!(r.aether.mission_project_groups(), groups, "settled missions retain their run-local display association");
    assert_eq!(*r.host.log.lock().unwrap(), log, "snapshot must not act on terminals");
    assert!(row["state"].as_str().unwrap().contains("terminó"));
    assert!(row["diff"].as_str().unwrap().contains("menu.css"));
}

#[test]
fn a_project_root_can_dispatch_to_its_sibling_without_widening_roots() {
    let r = rig_with_project_root(true);
    let roots = r.memory.aether_roots();
    let path = r.t.root.join("proj-worktrees").join("external");
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "task": "fix parser", "program": "claude", "slug": "external"}))]);
    let question = r.aether.say("crea la misión").unwrap().reply;
    assert!(question.starts_with("Para esto necesito tu OK:"), "{question}");
    assert!(!path.exists());
    assert!(r.host.log.lock().unwrap().is_empty());
    let done = r.aether.say("sí").unwrap().reply;
    assert!(done.starts_with("Hecho."), "{done}");
    assert_eq!(r.host.spawned.lock().unwrap()[0].1, path.to_string_lossy());
    assert_eq!(r.memory.aether_roots(), roots);
    assert!(r.memory.audit_list(30).iter().any(|a| a.action_kind == "term_spawn" && a.approved_by_user));
    let listing: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "terminal_agents".into(), args: serde_json::json!({}) }, 8_000))).unwrap();
    assert_eq!(listing["rows"][0]["workingDirectory"], path.to_string_lossy().as_ref());
    assert_eq!(listing["rows"][0]["mission"]["repository"], r.repo());
    let other = r.t.root.join("unrelated");
    std::fs::create_dir(&other).unwrap();
    let raw = crate::assistant::actions::RawProposal {
        title: "Start".into(), target_session: other.to_string_lossy().into_owned(), action: "term_spawn".into(),
        payload: "claude".into(), explanation: "test".into(), launch: Default::default(),
    };
    let count = r.host.spawned.lock().unwrap().len();
    // The mission's own scope widened nothing: a folder next to it is still not inside a root, so even with every
    // switch on, an ordinary start there only waits for the user's yes.
    r.memory.set_settings(&AutonomySettings { enabled: true, auto_spawn: true, ..AutonomySettings::default() }, 9).unwrap();
    let (issued, refused, auto) = r.aether.assistant.propose_with(&raw, None, false);
    assert!(issued.is_some() && refused.is_none() && auto.is_none(), "{refused:?}");
    assert_eq!(r.host.spawned.lock().unwrap().len(), count);
    assert_eq!(r.memory.aether_roots(), roots);
}

#[test]
fn a_mission_that_cannot_start_its_agent_leaves_nothing_behind() {
    let r = rig();
    r.host.fail_spawn.store(true, Ordering::SeqCst);
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "task": "implementa con TDD el parser", "program": "codex", "slug": "parser"}))]);
    let q = r.aether.say("que codex haga el parser").unwrap().reply;
    assert!(q.contains("Codex") && q.contains("lo elegiste tú"), "{q}");
    let done = r.aether.say("sí").unwrap().reply;
    assert!(done.starts_with("No pude hacerlo: no pude lanzar el agente") && done.contains("deshice el worktree"), "{done}");
    assert!(!r.t.root.join("proj-worktrees").join("parser").exists());
    assert!(!git(&r.t.repo, &["branch", "--list", "aether/*"]).contains("parser"), "the commit-less branch is gone");
    assert!(r.memory.audit_list(20).iter().any(|e| e.action_kind == "aether_dispatch_mission" && e.execution_status == "failed"));
}

#[test]
fn a_mission_is_refused_before_anything_is_created_when_its_inputs_are_wrong() {
    let r = rig();
    let outside = std::env::temp_dir().join(format!("aether-dispatch-outside-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&outside).unwrap();
    let cases = [
        (serde_json::json!({"repo": outside.to_string_lossy(), "task": "x"}), "raíces de trabajo"),
        (serde_json::json!({"repo": r.repo(), "task": "!rm -rf ."}), "comando de shell"),
        (serde_json::json!({"repo": r.repo(), "task": "arregla", "program": "agy"}), "no está disponible"),
        (serde_json::json!({"repo": r.repo(), "task": "arregla", "program": "shell"}), "no está disponible"),
        (serde_json::json!({"repo": r.repo(), "task": "arregla", "slug": "Bad Slug"}), "minúsculas"),
    ];
    for (args, why) in cases {
        let text = result(r.aether.run_tool(&Call { tool: "dispatch_mission".into(), args: args.clone() }, 4_000));
        assert!(text.starts_with("refused:") && text.contains(why), "{args} -> {text}");
    }
    assert!(!r.t.root.join("proj-worktrees").exists(), "no refusal created anything");
    assert!(r.host.log.lock().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(outside);
}

#[test]
fn mission_status_without_missions_says_so() {
    let r = rig();
    r.model(&[DONE.to_owned()]);
    let text = result(r.aether.run_tool(&Call { tool: "mission_status".into(), args: serde_json::json!({}) }, 4_000));
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["rows"].as_array().unwrap().len(), 0);
}

#[test]
fn the_prompt_documents_the_dispatch_tools() {
    for tool in ["recommend_agent", "dispatch_mission", "mission_status", "terminal_agents", "start_agent", "message_agent", "stop_agent"] {
        assert!(crate::aether::RULES.contains(&format!("\"tool\":\"{tool}\"")), "{tool} missing from RULES");
    }
    assert!(crate::aether::RULES.contains("aislado en su rama"));
    // The arguments that choose the model, and how a chat message reaches an agent.
    for part in ["\"model\"", "\"effort\"", "\"profile\"", "opus", "astra", "hydrogen", "dile a", "id de misión o su slug", "no elijas tú el modelo", "A Gentle Shell launch carries that same recommendation with it", "what the user picks is what launches"] {
        assert!(crate::aether::RULES.contains(part), "{part} missing from RULES");
    }
}

fn ask(r: &Rig, tool: &str, args: serde_json::Value) -> String {
    r.model(&[call(tool, args)]);
    r.aether.say("hazlo").unwrap().reply
}

/// What a tool answers (a result or a question) without a model turn, so a refusal is read as it is.
fn outcome(r: &Rig, tool: &str, args: serde_json::Value) -> String {
    match r.aether.run_tool(&Call { tool: tool.into(), args }, 4_000) { ToolOutcome::Result(text) | ToolOutcome::Ask(text) => text }
}

fn folder_args(r: &Rig, extra: serde_json::Value) -> serde_json::Value {
    let mut args = serde_json::json!({ "folder": r.repo(), "task": "arregla el parser" });
    for (k, v) in extra.as_object().unwrap() { args[k] = v.clone(); }
    args
}

#[test]
fn missing_tasks_ask_for_clarification_without_a_pending_launch_or_side_effects() {
    for tool in ["start_agent", "dispatch_mission"] {
        for task in [None, Some(""), Some(" \t\r\n ")] {
            let r = rig();
            let mut args = serde_json::json!({"program": "claude", "folder": r.repo(), "repo": r.repo()});
            if let Some(task) = task { args["task"] = task.into(); }
            let audit_count = r.memory.audit_list(100).len();
            let roots = r.memory.aether_roots();
            let worktrees = git(&r.t.repo, &["worktree", "list", "--porcelain"]);
            let branches = git(&r.t.repo, &["branch", "--list"]);
            r.model(&[call(tool, args)]);
            assert_eq!(r.aether.say("inicia un worktree y un agente").unwrap().reply, "¿Qué tarea quieres que haga el agente?", "{tool}, {task:?}");
            // A yes is not a task and must not authorize a latent launch.
            r.model(&[DONE.to_owned()]);
            assert_eq!(r.aether.say("sí").unwrap().reply, "Listo.");
            assert!(r.host.spawned.lock().unwrap().is_empty());
            assert!(r.host.launches.lock().unwrap().is_empty());
            assert!(r.host.log.lock().unwrap().is_empty(), "no spawn or first instruction");
            assert!(!r.t.root.join("proj-worktrees").exists());
            assert_eq!(git(&r.t.repo, &["worktree", "list", "--porcelain"]), worktrees);
            assert_eq!(git(&r.t.repo, &["branch", "--list"]), branches);
            assert_eq!(r.memory.audit_list(100).len(), audit_count);
            assert_eq!(r.memory.aether_roots(), roots);
            let status: serde_json::Value = serde_json::from_str(&outcome(&r, "mission_status", serde_json::json!({}))).unwrap();
            assert_eq!(status["rows"], serde_json::json!([]));
            assert!(!r.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Confirm { .. })));
        }
    }
}

#[test]
fn a_task_supplied_after_clarification_uses_the_normal_confirmation_and_delivery() {
    let r = rig();
    r.model(&[call("start_agent", serde_json::json!({"program": "claude", "folder": r.repo()}))]);
    assert_eq!(r.aether.say("inicia un agente").unwrap().reply, "¿Qué tarea quieres que haga el agente?");
    r.model(&[call("start_agent", folder_args(&r, serde_json::json!({"program": "claude"})))]);
    let question = r.aether.say("arregla el parser").unwrap().reply;
    assert!(question.starts_with("Para esto necesito tu OK:"), "{question}");
    let task = format!("arregla el parser {}", crate::aether::edit::handoff::TASK_DONE_INSTRUCTION);
    assert!(question.contains(&format!("«{task}»")), "{question}");
    assert!(r.host.spawned.lock().unwrap().is_empty());
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    let expected = [format!("spawn claude {}", r.repo()), format!("n1:{task}"), "n1:\r".into()];
    assert!(wait_for(|| *r.host.log.lock().unwrap() == expected), "{:?}", r.host.log.lock().unwrap());
    assert_eq!(r.host.spawned.lock().unwrap().len(), 1);
    assert!(r.memory.audit_list(100).iter().any(|e| e.action_kind == "term_spawn" && e.approved_by_user));
}

#[test]
fn an_explicit_no_task_start_asks_every_time_and_opens_the_agent_idle_without_typing_anything() {
    let r = rig();
    // Even with every autonomy switch on, a launch with no task is never alone: the user says yes first.
    r.memory.set_settings(&AutonomySettings { enabled: true, auto_spawn: true, auto_message: true, ..Default::default() }, 3).unwrap();
    r.model(&[call("start_agent", serde_json::json!({"program": "claude", "folder": r.repo(), "no_task": true}))]);
    let q = r.aether.say("solo créalo, yo le envío la tarea").unwrap().reply;
    assert!(q.starts_with("Para esto necesito tu OK: voy a iniciar claude en ") && q.contains("sin tarea"), "{q}");
    assert!(r.host.spawned.lock().unwrap().is_empty() && r.host.log.lock().unwrap().is_empty(), "asking starts nothing");
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert_eq!(r.host.spawned.lock().unwrap().len(), 1);
    // The new agent is quiet, so a task would be typed within a few polls: none is, and no delivery row exists.
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(*r.host.log.lock().unwrap(), vec![format!("spawn claude {}", r.repo())], "started, and nothing typed into it");
    let audit = r.memory.audit_list(100);
    assert!(audit.iter().any(|e| e.action_kind == "term_spawn" && e.approved_by_user));
    assert!(!audit.iter().any(|e| e.action_kind == "aether_task"), "no task, so no delivery row");
}

#[test]
fn no_task_needs_the_explicit_flag_and_never_comes_with_a_task() {
    for tool in ["start_agent", "dispatch_mission"] {
        let r = rig();
        let base = serde_json::json!({"program": "claude", "folder": r.repo(), "repo": r.repo()});
        // Anything but a literal `true` is not an explicit request: the task question stays.
        for flag in [serde_json::json!(false), serde_json::json!("true"), serde_json::json!(1), serde_json::Value::Null] {
            let mut args = base.clone();
            args["no_task"] = flag.clone();
            assert_eq!(outcome(&r, tool, args), "¿Qué tarea quieres que haga el agente?", "{tool}, {flag}");
        }
        // A task and no_task contradict each other: refused, nothing pending.
        let mut args = base.clone();
        args["no_task"] = true.into();
        args["task"] = "arregla el parser".into();
        let text = result(r.aether.run_tool(&Call { tool: tool.into(), args }, 4_000));
        assert!(text.starts_with("refused:") && text.contains("no_task"), "{tool}: {text}");
        assert!(r.aether.question_expires().is_none());
        assert!(r.host.spawned.lock().unwrap().is_empty() && r.host.log.lock().unwrap().is_empty());
        assert!(!r.t.root.join("proj-worktrees").exists());
    }
}

#[test]
fn an_explicit_no_task_mission_asks_first_then_creates_the_worktree_and_agent_without_a_task() {
    let r = rig();
    r.memory.set_settings(&AutonomySettings { enabled: true, auto_spawn: true, auto_message: true, ..Default::default() }, 3).unwrap();
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "no_task": true, "slug": "vacia"}))]);
    let q = r.aether.say("crea el worktree y el agente, yo le envío la tarea").unwrap().reply;
    let worktree = r.t.root.join("proj-worktrees").join("vacia");
    assert!(q.starts_with("Para esto necesito tu OK: voy a crear un worktree aislado en ") && q.contains("sin tarea"), "{q}");
    assert!(!worktree.exists() && r.host.log.lock().unwrap().is_empty(), "asking creates nothing");
    let done = r.aether.say("sí").unwrap().reply;
    assert!(done.starts_with("Hecho. Creé el worktree ") && done.contains("sin tarea") && !done.contains("queda pendiente"), "{done}");
    assert!(worktree.join("README.md").is_file());
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(*r.host.log.lock().unwrap(), vec![format!("spawn claude {}", worktree.to_string_lossy()), format!("shared Cargo target {}", worktree.to_string_lossy())], "started, and nothing typed into it");
    assert!(!r.memory.audit_list(100).iter().any(|e| e.action_kind == "aether_task"));
}

#[test]
fn start_agent_asks_naming_the_model_effort_and_starts_through_spawn_launch() {
    let r = rig();
    // A folder where a terminal of the host already runs is startable.
    r.host.spawned.lock().unwrap().push(("seed".into(), r.repo()));
    let q = ask(&r, "start_agent", folder_args(&r, serde_json::json!({"program": "claude", "model": "opus", "effort": "high"})));
    assert!(q.starts_with("Para esto necesito tu OK: voy a iniciar claude con modelo claude-opus-5-6, esfuerzo high en "), "{q}");
    assert!(r.host.launches.lock().unwrap().is_empty() && r.host.log.lock().unwrap().is_empty(), "asking starts nothing");
    let done = r.aether.say("sí").unwrap().reply;
    assert!(done.starts_with("Hecho."), "{done}");
    assert_eq!(*r.host.launches.lock().unwrap(), vec![format!("claude {} Some(\"claude-opus-5-6\")/Some(\"high\")/None", r.repo())]);
    assert!(r.host.log.lock().unwrap().is_empty(), "a choice never goes through plain spawn");
}

#[test]
fn live_test_review_recommends_then_stages_the_frozen_journal_without_launching() {
    let r = rig();
    let id = r.memory.live_run_start("Revisar perfil", "browser", &[("Guardar nombre", "click")]).unwrap();
    use crate::persistence::LiveStepOutcome::*;
    r.memory.live_run_step(id, 0, Running).unwrap();
    r.memory.live_run_step(id, 0, Failed("No apareció el aviso")).unwrap();
    r.memory.live_run_finish(id).unwrap();
    r.memory.live_run_note(id, "Alinear el título").unwrap();
    let recommendation = outcome(&r, "recommend_agent", serde_json::json!({"live_run_id":id}));
    assert!(recommendation.contains("recommendation"), "{recommendation}");
    for tool in ["start_agent", "dispatch_mission"] {
        let mut args = serde_json::json!({"live_run_id":id, "program":"claude", "task":"Corregir la confirmación"});
        args[if tool == "start_agent" { "folder" } else { "repo" }] = r.repo().into();
        let result = outcome(&r, tool, args);
        let cards = r.events.lock().unwrap();
        let card = cards.iter().rev().find_map(|event| match event {
            AetherEvent::Confirm { parts, .. } => Some(parts.iter().map(|p|p.text.as_str()).collect::<Vec<_>>().join(" ")),
            _ => None,
        }).unwrap_or_default();
        for evidence in ["Revisar perfil","Guardar nombre","No apareció el aviso","Alinear el título"] {
            assert!(card.contains(evidence) || result.contains(evidence), "{tool}: {result} / {card}");
        }
        drop(cards);
        assert!(r.host.log.lock().unwrap().is_empty(), "recommendation or pending card launched");
        assert!(r.aether.say("no").unwrap().reply.contains("Cancelado"));
    }
    assert!(outcome(&r, "recommend_agent", serde_json::json!({"live_run_id":id + 1})).contains("refused"));
}

#[test]
fn live_review_delivers_the_confirmed_evidence_once_to_the_chosen_codex() {
    use crate::persistence::LiveStepOutcome::{Failed, Running};
    let r = rig();
    *r.host.listed_program.lock().unwrap() = Some("codex");
    let id = r.memory.live_run_start("Revisar el informe", "document", &[("Ver título", "review")]).unwrap();
    r.memory.live_run_step(id, 0, Running).unwrap();
    r.memory.live_run_step(id, 0, Failed("Falta el título")).unwrap();
    r.memory.live_run_finish(id).unwrap();
    r.memory.live_run_note(id, "Usar un encabezado principal\nTexto: \"Informe\"").unwrap();
    let args = serde_json::json!({"live_run_id":id,"program":"codex","folder":r.repo(),"task":"Corregir el informe"});
    assert!(outcome(&r, "recommend_agent", serde_json::json!({"live_run_id":id})).contains("recommendation"));
    let card = outcome(&r, "start_agent", args);
    assert!(card.contains("Usar un encabezado principal"));
    assert!(r.host.log.lock().unwrap().is_empty());
    r.memory.live_run_note(id, "Otra idea aún no confirmada").unwrap();
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert!(wait_for(|| r.says().iter().any(|s| s.contains("Ya le pasé"))));
    let writes = r.host.log.lock().unwrap().clone();
    assert_eq!(writes.len(), 3, "{writes:?}");
    assert!(writes[0].starts_with("spawn codex "));
    for evidence in ["Revisar el informe", "Ver título", "Falta el título", "Usar un encabezado principal Texto: \"Informe\""] {
        assert!(writes[1].contains(evidence), "{evidence} missing from guarded write");
    }
    assert!(!writes[1].contains("Otra idea"));
    assert!(!writes[1].contains(['\n', '\r']));
    assert_eq!(writes[2], "n1:\r");
    r.aether.stop_all();
}

#[test]
fn start_agent_refuses_a_bad_choice_before_asking_and_names_the_valid_ones() {
    let r = rig();
    r.host.spawned.lock().unwrap().push(("seed".into(), r.repo()));
    for (extra, why) in [
        (serde_json::json!({"program": "claude", "model": "zzz"}), "claude-sonnet-5-5"),
        (serde_json::json!({"program": "codex", "model": "gpt-6-astra", "effort": "nope"}), "Esfuerzos válidos"),
        (serde_json::json!({"program": "claude", "profile": "work"}), "solo existen en Gentle Shell"),
        (serde_json::json!({"program": "gentle-shell", "profile": "ghost"}), "no hay perfiles de Gentle Shell guardados"),
    ] {
        let text = outcome(&r, "start_agent", folder_args(&r, extra.clone()));
        assert!(text.contains(why) && !text.starts_with("Para esto necesito tu OK"), "{extra} -> {text}");
    }
    assert!(r.host.launches.lock().unwrap().is_empty() && r.host.log.lock().unwrap().is_empty());
}

#[test]
fn start_agent_with_a_saved_profile_asks_naming_it() {
    let r = rig();
    r.host.spawned.lock().unwrap().push(("seed".into(), r.repo()));
    r.aether.set_profile_source(Arc::new(|| vec![crate::terminal::gentle_profiles::ProfileInfo { name: "opus-sonnet-deepseek".into(), orchestrator_model: Some("claude-bridge/claude-opus-5-5".into()), orchestrator_thinking: None, worker_model: None, active: false }]));
    let q = ask(&r, "start_agent", folder_args(&r, serde_json::json!({"program": "gentle-shell", "profile": "opus-sonnet-deepseek"})));
    assert!(q.contains("iniciar gentle-shell con perfil opus-sonnet-deepseek en "), "{q}");
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert_eq!(r.host.launches.lock().unwrap().len(), 1);
    assert!(r.host.launches.lock().unwrap()[0].ends_with("None/None/Some(\"opus-sonnet-deepseek\")"));
}

#[test]
fn an_explicit_no_task_gentle_shell_start_keeps_the_profile_the_user_named() {
    let r = rig();
    r.host.spawned.lock().unwrap().push(("seed".into(), r.repo()));
    let saved = |name: &str| crate::terminal::gentle_profiles::ProfileInfo { name: name.into(), orchestrator_model: Some("openai-codex/gpt-6-astra".into()), orchestrator_thinking: Some("medium".into()), worker_model: None, active: false };
    r.aether.set_profile_source(Arc::new(move || vec![saved("codex-only"), saved("claude-only")]));
    r.model(&[call("start_agent", serde_json::json!({"program": "gentle-shell", "folder": r.repo(), "profile": "codex-only", "no_task": true}))]);
    let q = r.aether.say("crea un agente de gentle shell con el profile codex-only, sin tarea").unwrap().reply;
    assert!(q.contains("iniciar gentle-shell con perfil codex-only en ") && q.contains("sin tarea"), "{q}");
    assert!(r.host.launches.lock().unwrap().is_empty(), "asking starts nothing");
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert_eq!(r.host.launches.lock().unwrap().len(), 1);
    assert!(r.host.launches.lock().unwrap()[0].ends_with("None/None/Some(\"codex-only\")"));
    // The same request without the explicit no-task still asks for the task, and an unsaved profile is refused with the saved ones.
    assert_eq!(outcome(&r, "start_agent", serde_json::json!({"program": "gentle-shell", "folder": r.repo(), "profile": "codex-only"})), "¿Qué tarea quieres que haga el agente?");
    let refused = outcome(&r, "start_agent", serde_json::json!({"program": "gentle-shell", "folder": r.repo(), "profile": "nope", "no_task": true}));
    assert!(refused.starts_with("refused:") && refused.contains("codex-only"), "{refused}");
}

#[test]
fn start_agent_without_a_choice_still_calls_plain_spawn() {
    let r = rig();
    r.host.spawned.lock().unwrap().push(("seed".into(), r.repo()));
    let q = ask(&r, "start_agent", folder_args(&r, serde_json::json!({"program": "claude"})));
    assert!(q.contains("voy a iniciar claude en ") && !q.contains("con modelo"), "{q}");
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert_eq!(*r.host.log.lock().unwrap(), vec![format!("spawn claude {}", r.repo())]);
    assert!(r.host.launches.lock().unwrap().is_empty());
}

#[test]
fn a_mission_with_a_model_picks_the_program_that_serves_it_and_names_everything_in_the_question() {
    let r = rig();
    let q = ask(&r, "dispatch_mission", serde_json::json!({"repo": r.repo(), "task": "implementa el parser con TDD", "model": "gpt-6.2-astra", "effort": "high", "slug": "parser"}));
    assert!(q.contains("lanzar Codex con modelo gpt-6.2-astra, esfuerzo high allí"), "{q}");
    let done = r.aether.say("sí").unwrap().reply;
    assert!(done.starts_with("Hecho. Creé el worktree ") && done.contains("lancé Codex con modelo gpt-6.2-astra"), "{done}");
    let worktree = r.t.root.join("proj-worktrees").join("parser");
    assert_eq!(*r.host.launches.lock().unwrap(), vec![format!("codex {} Some(\"gpt-6.2-astra\")/Some(\"high\")/None", worktree.to_string_lossy())]);
}

#[test]
fn a_mission_refuses_a_bad_choice_before_creating_anything() {
    let r = rig();
    for (extra, why) in [
        (serde_json::json!({"program": "claude", "model": "zzz"}), "claude-opus-5-5"),
        (serde_json::json!({"program": "agy", "model": "gemini-4-hydrogen-high"}), if cfg!(windows) { "no encontré agy.exe" } else { "no encontré agy en el PATH" }),
        (serde_json::json!({"program": "codex", "profile": "x"}), "solo existen en Gentle Shell"),
        (serde_json::json!({"model": "zzz"}), "No conozco el modelo"),
        (serde_json::json!({"program": "gentle-shell", "profile": "ghost"}), "no hay perfiles"),
    ] {
        let mut args = serde_json::json!({"repo": r.repo(), "task": "arregla"});
        for (k, v) in extra.as_object().unwrap() { args[k] = v.clone(); }
        let text = result(r.aether.run_tool(&Call { tool: "dispatch_mission".into(), args }, 4_000));
        assert!(text.starts_with("refused:") && text.contains(why), "{extra} -> {text}");
    }
    assert!(!r.t.root.join("proj-worktrees").exists() && r.host.launches.lock().unwrap().is_empty());
}

#[test]
fn a_mission_without_a_model_choice_still_requests_a_shared_cargo_target() {
    let r = rig();
    assert!(dispatch(&r, "plain").starts_with("Hecho."));
    assert!(r.host.launches.lock().unwrap().is_empty());
    assert!(wait_for(|| r.host.log.lock().unwrap().iter().any(|l| l.starts_with("shared Cargo target "))), "{:?}", r.host.log.lock().unwrap());
}

#[test]
fn a_mission_whose_start_the_host_refuses_says_the_cause_and_undoes_the_worktree() {
    let r = rig();
    *r.host.launch_error.lock().unwrap() = Some(TermError::host_outdated());
    let q = ask(&r, "dispatch_mission", serde_json::json!({"repo": r.repo(), "task": "arregla", "program": "claude", "model": "opus", "slug": "viejo"}));
    assert!(q.starts_with("Para esto necesito tu OK"), "{q}");
    let done = r.aether.say("sí").unwrap().reply;
    assert!(done.starts_with("No pude hacerlo: no pude lanzar el agente") && done.contains("versión anterior") && done.contains("Ciérralo") && done.contains("sin elegir modelo") && !done.contains("directorio de Cargo compartido") && done.contains("deshice el worktree"), "{done}");
    assert!(!r.t.root.join("proj-worktrees").join("viejo").exists());
}

const NO_SHARED_CARGO: &str = "sin el directorio de Cargo compartido";

#[test]
fn a_mission_on_a_host_of_another_build_runs_without_the_shared_cargo_directory_and_says_so() {
    for error in [TermError::host_stale(), TermError::host_outdated()] {
        let r = rig();
        *r.host.shared_refusal.lock().unwrap() = Some(error);
        let done = dispatch(&r, "otra-build");
        assert!(done.starts_with("Hecho.") && done.contains(NO_SHARED_CARGO) && done.contains("otra compilación") && done.contains("su propio target"), "{done}");
        assert!(r.t.root.join("proj-worktrees").join("otra-build").exists(), "the worktree is kept");
        assert_eq!(r.host.spawned.lock().unwrap().len(), 1);
        assert!(r.host.log.lock().unwrap().iter().all(|l| !l.starts_with("shared Cargo target ")), "{:?}", r.host.log.lock().unwrap());
    }
}

#[test]
fn a_mission_with_a_model_choice_on_a_host_of_another_build_keeps_the_choice_without_the_shared_directory() {
    let r = rig();
    *r.host.shared_refusal.lock().unwrap() = Some(TermError::host_stale());
    let q = ask(&r, "dispatch_mission", serde_json::json!({"repo": r.repo(), "task": "arregla", "program": "claude", "model": "opus", "slug": "elegido"}));
    assert!(q.starts_with("Para esto necesito tu OK"), "{q}");
    let done = r.aether.say("sí").unwrap().reply;
    assert!(done.starts_with("Hecho.") && done.contains(NO_SHARED_CARGO) && done.contains("claude-opus-5-6"), "{done}");
    assert!(r.t.root.join("proj-worktrees").join("elegido").exists());
    assert_eq!(r.host.launches.lock().unwrap().len(), 1, "{:?}", r.host.launches.lock().unwrap());
    assert!(r.host.launches.lock().unwrap()[0].contains("claude-opus-5-6"));
}

#[test]
fn a_mission_on_a_current_host_does_not_say_the_shared_cargo_directory_is_missing() {
    let r = rig();
    let done = dispatch(&r, "actual");
    assert!(done.starts_with("Hecho.") && !done.contains(NO_SHARED_CARGO), "{done}");
}

#[test]
fn recommend_agent_also_recommends_a_model_from_the_catalog_and_real_profiles() {
    let r = rig();
    let rec = |task: &str, program: &str| -> serde_json::Value {
        serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "recommend_agent".into(), args: serde_json::json!({"task": task, "program": program}) }, 8_000))).unwrap()
    };
    let ui = rec("arregla el CSS del menú", "");
    assert_eq!((ui["program"].as_str(), ui["model"].as_str()), (Some("claude"), Some("claude-opus-5-6")), "{ui}");
    assert!(ui["modelReason"].as_str().unwrap().contains("Claude Opus 5.6"));
    assert!(ui["validModels"].as_array().unwrap().iter().any(|m| m == "claude-opus-5-6"), "the model can list what it may choose from");
    assert!(!ui["efforts"].as_array().unwrap().is_empty());
    let design = rec("diseña la arquitectura del módulo", "claude");
    assert_eq!(design["model"], "claude-opus-5-6");
    assert_eq!(rec("implementa el parser con TDD", "codex")["model"], "gpt-6.2-astra", "the user's program is kept");
    // Gentle Shell: a profile the machine really has, never an invented one.
    let none = rec("implementa el parser con TDD", "gentle-shell");
    assert_eq!(none["profile"], serde_json::Value::Null);
    assert!(none["modelReason"].as_str().unwrap().contains("no hay perfiles"));
    r.aether.set_profile_source(Arc::new(|| vec![crate::terminal::gentle_profiles::ProfileInfo { name: "opus-sonnet-deepseek".into(), orchestrator_model: Some("claude-bridge/claude-opus-5-6".into()), orchestrator_thinking: Some("medium".into()), worker_model: None, active: true }]));
    let gs = rec("implementa el parser con TDD", "gentle-shell");
    assert_eq!(gs["profile"], "opus-sonnet-deepseek");
    assert_eq!(gs["profiles"][0]["orchestrator"], "claude-bridge/claude-opus-5-6");
}

#[test]
fn a_recommendation_names_its_task_and_every_model_and_effort_the_user_may_choose() {
    use crate::assistant::actions::launch;
    let r = rig();
    let rec = |task: &str, program: &str| -> serde_json::Value {
        serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "recommend_agent".into(), args: serde_json::json!({"task": task, "program": program}) }, 8_000))).unwrap()
    };
    // Two requests at once: each answer says which one it is for.
    let ui = rec("arregla el CSS del menú", "");
    assert_eq!((ui["task"].as_str(), ui["promptSummary"].as_str()), (Some("arregla el CSS del menú"), Some("arregla el CSS del menú")), "{ui}");
    let long = "implementa el parser de facturas con TDD y cubre los casos de moneda, impuestos y redondeo. ".repeat(4);
    let api = rec(&long, "codex");
    let (task, summary) = (api["task"].as_str().unwrap(), api["promptSummary"].as_str().unwrap());
    assert!(task.chars().count() <= 60 && task.ends_with('…') && task.starts_with("implementa el parser"), "{task}");
    assert!(summary.chars().count() <= 200 && summary.chars().count() > task.chars().count() && summary.ends_with('…'), "{summary}");
    // The suggested effort is the model's own, and every model comes with the efforts it accepts.
    assert_eq!(ui["effort"].as_str(), crate::assistant::models::default_effort("claude", ui["model"].as_str().unwrap()), "{ui}");
    for answer in [&ui, &api, &rec("implementa el parser con TDD", "gentle-shell")] {
        let program = answer["program"].as_str().unwrap();
        let models = answer["validModels"].as_array().unwrap();
        assert!(!models.is_empty(), "{program}");
        for model in models.iter().map(|m| m.as_str().unwrap()) {
            let efforts = answer["modelEfforts"][model].as_array().unwrap_or_else(|| panic!("{program} {model} has no efforts entry"));
            for effort in efforts.iter().map(|e| e.as_str().unwrap()) {
                assert!(launch::validate(program, model, effort, "").is_ok(), "{program} {model} {effort}: an offered choice must be startable");
            }
        }
    }
    assert_eq!(ui["modelEfforts"]["claude-sonnet-5-5"], serde_json::json!(["low", "medium", "high", "xhigh", "max", "ultracode"]));
    assert_eq!(ui["orchestrator"], serde_json::Value::Null, "only Gentle Shell has an orchestrator");
    assert!(ui["note"].as_str().unwrap().contains("no lanza nada"), "it stays a suggestion: {ui}");
    assert!(r.host.spawned.lock().unwrap().is_empty() && r.host.launches.lock().unwrap().is_empty(), "recommending starts nothing");
}

#[test]
fn a_gentle_shell_recommendation_shows_the_orchestrator_and_every_profile_with_the_recommended_one_explained() {
    use crate::assistant::actions::launch;
    use crate::terminal::gentle_profiles::ProfileInfo;
    let r = rig();
    let rec = |task: &str| -> serde_json::Value {
        serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "recommend_agent".into(), args: serde_json::json!({"task": task, "program": "gentle-shell"}) }, 8_000))).unwrap()
    };
    // No saved profile: nothing is invented, and the levels of the orchestrator can still be chosen.
    let none = rec("implementa el parser con TDD");
    assert_eq!((&none["orchestrator"], &none["profileReason"], &none["effort"]), (&serde_json::Value::Null, &serde_json::Value::Null, &serde_json::Value::Null), "{none}");
    assert!(none["efforts"].as_array().unwrap().iter().any(|e| e == "xhigh"), "{none}");
    r.aether.set_profile_source(Arc::new(|| vec![
        ProfileInfo { name: "deepseek-only".into(), orchestrator_model: Some("deepseek/deepseek-v4-pro".into()), orchestrator_thinking: None, worker_model: Some("deepseek/deepseek-flash".into()), active: true },
        ProfileInfo { name: "opus-sonnet-deepseek".into(), orchestrator_model: Some("claude-bridge/claude-opus-5-5".into()), orchestrator_thinking: Some("medium".into()), worker_model: Some("claude-bridge/claude-sonnet-5-5".into()), active: false },
    ]));
    let gs = rec("implementa el parser con TDD");
    assert_eq!(gs["profile"], "opus-sonnet-deepseek");
    assert_eq!(gs["orchestrator"], serde_json::json!({"profile": "opus-sonnet-deepseek", "model": "claude-bridge/claude-opus-5-5", "effort": "medium"}));
    assert_eq!(gs["effort"], "medium", "the suggested effort is the orchestrator's");
    let reason = gs["profileReason"].as_str().unwrap();
    assert!(reason.starts_with("trabajo normal") && reason.chars().count() <= 120, "{reason}");
    // The whole list, in the saved order; only the recommended one is marked and explained.
    let profiles = gs["profiles"].as_array().unwrap();
    assert_eq!(profiles.iter().map(|p| p["name"].as_str().unwrap()).collect::<Vec<_>>(), ["deepseek-only", "opus-sonnet-deepseek"]);
    assert_eq!((&profiles[0]["recommended"], &profiles[0]["reason"], &profiles[0]["active"]), (&serde_json::json!(false), &serde_json::Value::Null, &serde_json::json!(true)));
    assert_eq!((&profiles[1]["recommended"], profiles[1]["reason"].as_str()), (&serde_json::json!(true), Some(reason)));
    assert_eq!((profiles[1]["orchestrator"].as_str(), profiles[1]["thinking"].as_str(), profiles[1]["worker"].as_str()), (Some("claude-bridge/claude-opus-5-5"), Some("medium"), Some("claude-bridge/claude-sonnet-5-5")));
    // Every profile listed is one the launch accepts.
    for p in profiles { assert!(launch::validate("gentle-shell", "", "", p["name"].as_str().unwrap()).is_ok(), "{p}"); }
}

#[test]
fn every_dispatch_refusal_names_its_cause_and_what_to_do() {
    let r = rig();
    let refusal = |args: serde_json::Value| result(r.aether.run_tool(&Call { tool: "dispatch_mission".into(), args }, 4_000));
    assert_eq!(outcome(&r, "dispatch_mission", serde_json::json!({"repo": r.repo()})), "¿Qué tarea quieres que haga el agente?");
    let outside = std::env::temp_dir().to_string_lossy().into_owned();
    assert!(refusal(serde_json::json!({"repo": outside, "task": "x"})).contains("add_root"));
    assert!(refusal(serde_json::json!({"repo": r.repo(), "task": "x", "slug": "Bad Slug"})).contains("otro nombre corto"));
    assert!(refusal(serde_json::json!({"repo": r.repo(), "task": "x", "program": "agy"})).contains("PATH"));
    // No terminal host at all.
    let bare_assistant = Arc::new(Assistant::new(Arc::new(EventStore::new(10)), r.script.clone() as Arc<dyn Provider>, None, Limits::default()));
    bare_assistant.set_memory(r.memory.clone());
    let bare = Aether::with(
        bare_assistant,
        Arc::new(Monitor::new(Arc::new(|_| {}))), Arc::new(|_| {}), Arc::new(workspace::SystemRunner), Duration::from_millis(100));
    let text = result(bare.run_tool(&Call { tool: "dispatch_mission".into(), args: serde_json::json!({"repo": r.repo(), "task": "x"}) }, 4_000));
    assert!(text.starts_with("refused:") && text.contains("no hay conexión con las terminales de Radar") && text.contains("abre Radar"), "{text}");
}

/// A mission that is running, so its agent can be addressed by terminal id, ref, mission id or slug.
fn running_mission(r: &Rig, slug: &str) -> String {
    assert!(dispatch(r, slug).starts_with("Hecho."));
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))));
    r.host.log.lock().unwrap().clear();
    r.host.spawned.lock().unwrap()[0].0.clone()
}

#[test]
fn an_agent_is_answered_by_terminal_id_ref_mission_slug_or_mission_id() {
    let r = rig();
    let id = running_mission(&r, "charla");
    let mission_id = r.aether.missions.lock().unwrap()[0].request.id.clone();
    for (n, target) in [id.clone(), format!("t-{id}"), "charla".to_owned(), mission_id].into_iter().enumerate() {
        let words = format!("cambia el color {n}");
        let q = ask(&r, "message_agent", serde_json::json!({"target": target, "instruction": {"objective": words}}));
        assert!(q.starts_with("Para esto necesito tu OK: voy a escribir en ") && q.contains(&words), "{target}: {q}");
        assert!(r.host.log.lock().unwrap().is_empty(), "supervised: nothing is typed before the yes");
        assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."), "{target}");
        assert_eq!(*r.host.log.lock().unwrap(), vec![format!("{id}:Objetivo: {words}"), format!("{id}:\r")], "{target}");
        r.host.log.lock().unwrap().clear();
    }
}

#[test]
fn an_agent_that_does_not_exist_or_already_ended_is_refused_with_what_to_do() {
    let r = rig();
    running_mission(&r, "fin");
    let unknown = outcome(&r, "message_agent", serde_json::json!({"target": "nadie", "text": "hola"}));
    assert!(unknown.starts_with("refused:") && unknown.contains("terminal_agents"), "{unknown}");
    let none = outcome(&r, "message_agent", serde_json::json!({"text": "hola"}));
    assert!(none.contains("falta decir a qué agente"), "{none}");
    r.host.alive.store(false, Ordering::SeqCst);
    let ended = outcome(&r, "message_agent", serde_json::json!({"target": "fin", "text": "hola"}));
    assert!(ended.contains("ya terminó") && !ended.starts_with("Para esto"), "{ended}");
    assert!(r.host.log.lock().unwrap().is_empty());
}

#[test]
fn stop_agent_also_takes_a_mission_slug_and_still_asks() {
    let r = rig();
    let id = running_mission(&r, "parar");
    let q = ask(&r, "stop_agent", serde_json::json!({"target": "parar"}));
    assert!(q.contains("detener") && r.host.log.lock().unwrap().is_empty(), "{q}");
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert_eq!(*r.host.log.lock().unwrap(), vec![format!("kill {id}")]);
}

#[test]
fn hosted_agent_without_telemetry_is_addressable_but_cannot_bypass_owner_guard() {
    let r = rig();
    let session = SessionInfo {
        id: "early".into(), program: "codex".into(), title: "early".into(), cwd: r.repo(),
        linked_session_id: None, started_ms: 1, alive: true, exit_code: None,
        idle_ms: None, agents: vec![],
    };
    *r.host.sessions.lock().unwrap() = Some(vec![session.clone()]);
    let listing: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(
        &Call { tool: "terminal_agents".into(), args: serde_json::json!({"target": "early"}) }, 8_000))).unwrap();
    assert_eq!(listing["rows"][0]["target"], "t-early");
    assert_eq!(listing["rows"][0]["canReceiveText"], false);
    assert_eq!(listing["tail"]["target"], "t-early");
    for target in ["early", "t-early"] {
        let reply = outcome(&r, "message_agent", serde_json::json!({"target": target, "text": "hola"}));
        assert!(reply.contains("Esa terminal no tiene un agente identificado al que escribirle"), "{reply}");
        assert!(r.host.log.lock().unwrap().is_empty());
        assert_eq!(r.host.sessions.lock().unwrap().as_ref().unwrap(), &vec![session.clone()]);
    }
}

#[test]
fn native_host_owned_agent_receives_chat_message_without_feed_after_confirmation() {
    let r = rig();
    *r.host.screen.lock().unwrap() = Some(vec!["›".into()]);
    *r.host.on_write.lock().unwrap() = Some(Box::new(|host, bytes| {
        let mut screen = host.screen.lock().unwrap();
        if bytes == b"\r" { screen.as_mut().unwrap().push("›".into()); }
        else { *screen = Some(vec![format!("› {}", String::from_utf8_lossy(bytes))]); }
    }));
    let session = SessionInfo { id: "native".into(), program: "codex".into(), title: "task".into(),
        cwd: r.repo(), linked_session_id: None, started_ms: 1, alive: true, exit_code: None,
        idle_ms: None, agents: vec![crate::terminal::protocol::native_launch_run("native", "codex", &r.repo(), 1).unwrap()] };
    *r.host.sessions.lock().unwrap() = Some(vec![session.clone()]);
    let listing: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(
        &Call { tool: "terminal_agents".into(), args: serde_json::json!({}) }, 8_000))).unwrap();
    assert_eq!(listing["rows"][0]["canReceiveText"], true);
    assert!(listing["rows"][0]["linkedSession"].is_null(), "launch ownership is not fabricated telemetry");
    let q = ask(&r, "message_agent", serde_json::json!({"target": "native", "instruction": {"objective":"Revisa el informe"}}));
    assert!(q.starts_with("Para esto necesito tu OK:"), "{q}");
    assert!(r.host.log.lock().unwrap().is_empty());
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert_eq!(*r.host.log.lock().unwrap(), ["native:Objetivo: Revisa el informe", "native:\r"]);
    assert_eq!(r.host.sessions.lock().unwrap().as_ref().unwrap(), &vec![session]);
}

#[test]
fn terminal_agents_distinguishes_agent_folder_from_console_folder() {
    let r = rig();
    *r.host.sessions.lock().unwrap() = Some(vec![SessionInfo {
        id: "console".into(), program: crate::terminal::console::PROGRAM_SHELL.into(), title: "console".into(),
        cwd: r.repo(), linked_session_id: None, started_ms: 1, alive: true, exit_code: None, idle_ms: None,
        agents: vec![crate::terminal::console::AgentRun {
            run_id: Some("run".into()), agent: "codex".into(), cwd: "C:/other-worktree/component".into(),
            started_ms: 2, ended_ms: None, session_id: Some("session".into()),
        }],
    }]);
    let listing: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "terminal_agents".into(), args: serde_json::json!({}) }, 8_000))).unwrap();
    assert_eq!(listing["rows"][0]["cwd"], r.repo());
    assert_eq!(listing["rows"][0]["workingDirectory"], "C:/other-worktree/component");
    assert_eq!(listing["rows"][0]["agent"], "codex");
    assert!(listing["rows"][0]["mission"].is_null());
    assert!(r.host.log.lock().unwrap().is_empty());
}

/// 2026-12-22: two agents stood at a question of their own and read as waiting for nothing, while one at work read as
/// waiting for the question it already had its answer to.
#[test]
fn terminal_agents_reads_what_an_agent_asks_from_the_screen_it_draws_now() {
    const HOOKS: [&str; 7] = ["Hooks need review", "6 hooks are new or changed.", "Hooks can run outside the sandbox after you trust them.", "", "› 1. Review hooks", "  2. Trust all and continue", "  3. Continue without trusting (hooks won't run)"];
    let r = rig();
    running_mission(&r, "estado");
    let row = |transcript: &[&str], drawn: Option<&[&str]>| {
        let lines = |rows: &[&str]| rows.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>();
        *r.host.tail.lock().unwrap() = lines(transcript);
        // The host draws the whole screen: what is below the last row written is blank.
        *r.host.screen.lock().unwrap() = drawn.map(|rows| { let mut all = lines(rows); all.resize(30, String::new()); all });
        let list: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "terminal_agents".into(), args: serde_json::json!({}) }, 8_000))).unwrap();
        list["rows"][0].clone()
    };
    for asks in [row(&["OpenAI Codex"], Some(&HOOKS)), row(&HOOKS, None)] {
        assert_eq!(asks["waitingForAnswer"], true, "{asks}");
        assert!(asks["waitingOn"].as_str().is_some_and(|q| q.contains("Hooks need review") && q.contains("6 hooks are new or changed")), "{asks}");
    }
    let permission = ["Bash command", "  which node", "Do you want to proceed?", "❯ 1. Yes", "  2. No, and tell Claude what to do differently (esc)"];
    for answered in [&HOOKS[..], &permission[..]] {
        let works = row(answered, Some(&["● Bash(which node)", "  ⎿  Running…", "✻ Working… (12s · esc to interrupt)", "❯"]));
        assert_eq!((works["waitingForAnswer"].as_bool(), works["waitingOn"].is_null()), (Some(false), true), "{works}");
    }
}

/// Only the newest four were looked at: any other read as waiting for nothing while it stood at its question.
#[test]
fn terminal_agents_looks_at_the_screen_of_every_agent_it_lists() {
    let r = rig();
    *r.host.spawned.lock().unwrap() = (1..=7).map(|n| (format!("n{n}"), r.repo())).collect();
    *r.host.screen.lock().unwrap() = Some(vec!["Do you want to proceed?".into(), "❯ 1. Yes".into()]);
    let list: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "terminal_agents".into(), args: serde_json::json!({}) }, 8_000))).unwrap();
    let rows = list["rows"].as_array().unwrap();
    assert_eq!((rows.len(), rows.iter().filter(|row| row["waitingForAnswer"] == true).count()), (7, 7), "{list}");
}

#[test]
fn terminal_agents_lists_more_than_twelve_terminals_and_flags_truncation_above_cap() {
    let r = rig();
    *r.host.spawned.lock().unwrap() = (1..=15).map(|n| (format!("n{n}"), r.repo())).collect();
    let fifteen: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "terminal_agents".into(), args: serde_json::json!({}) }, 32_000))).unwrap();
    assert_eq!(fifteen["rows"].as_array().unwrap().len(), 15, "{fifteen}");
    assert_eq!(fifteen["truncated"], false, "{fifteen}");

    *r.host.spawned.lock().unwrap() = (1..=35).map(|n| (format!("n{n}"), r.repo())).collect();
    let capped: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "terminal_agents".into(), args: serde_json::json!({}) }, 64_000))).unwrap();
    assert_eq!(capped["rows"].as_array().unwrap().len(), 32, "{capped}");
    assert_eq!(capped["truncated"], true, "{capped}");
    assert_eq!(capped["totalCount"], 35, "{capped}");
}

#[test]
fn terminal_agents_reports_every_agent_and_the_tail_of_the_one_asked_for() {
    let r = rig();
    let id = running_mission(&r, "estado");
    *r.host.tail.lock().unwrap() = vec!["compilando".into(), "".into(), "token=sk-abcdefghijklmnopqrstuvwx listo".into()];
    let list: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "terminal_agents".into(), args: serde_json::json!({}) }, 8_000))).unwrap();
    let row = &list["rows"][0];
    assert_eq!((row["id"].as_str(), row["program"].as_str(), row["alive"].as_bool(), row["linkedSession"].as_str()), (Some(id.as_str()), Some("claude"), Some(true), Some(format!("radar-{id}").as_str())));
    assert_eq!(row["target"], format!("t-{id}"));
    assert_eq!(row["mission"]["slug"], "estado");
    assert!(list.get("tail").is_none(), "the list alone never reads a terminal");
    for selector in [serde_json::json!({"target": format!("t-{id}")}), serde_json::json!({"mission": "estado"}), serde_json::json!({"target": id.clone(), "lines": 5})] {
        let one: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "terminal_agents".into(), args: selector.clone() }, 8_000))).unwrap();
        let lines: Vec<&str> = one["tail"]["lines"].as_array().unwrap().iter().map(|l| l.as_str().unwrap()).collect();
        assert_eq!(lines.len(), 2, "{selector}: blank lines are dropped: {lines:?}");
        assert_eq!(lines[0], "compilando");
        assert!(!lines[1].contains("sk-abcdefghijklmnopqrstuvwx"), "output is masked: {lines:?}");
    }
    assert_eq!((row["waitingForAnswer"].as_bool(), row["waitingOn"].is_null()), (Some(false), true), "plain output asks nothing");
    // S9: a live agent stopped on a permission prompt waits on the user, and the row says what it asks.
    *r.host.tail.lock().unwrap() = vec!["Bash command".into(), "  which node".into(), "Do you want to proceed?".into(), "❯ 1. Yes".into(), "  2. No, and tell Claude what to do differently (esc)".into()];
    let asking: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "terminal_agents".into(), args: serde_json::json!({}) }, 8_000))).unwrap();
    assert_eq!(asking["rows"][0]["waitingForAnswer"], true, "{asking}");
    assert!(asking["rows"][0]["waitingOn"].as_str().is_some_and(|q| q.contains("which node") && q.contains("Do you want to proceed?")), "{asking}");
    assert!(asking.get("tail").is_none(), "the list still prints no screen");
    r.host.alive.store(false, Ordering::SeqCst);
    let ended: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "terminal_agents".into(), args: serde_json::json!({}) }, 8_000))).unwrap();
    assert_eq!((ended["rows"][0]["alive"].as_bool(), ended["rows"][0]["exitCode"].as_i64()), (Some(false), Some(0)));
    assert_eq!(ended["rows"][0]["canReceiveText"], false);
    let unknown = result(r.aether.run_tool(&Call { tool: "terminal_agents".into(), args: serde_json::json!({"target": "nadie"}) }, 8_000));
    assert!(unknown.starts_with("refused:") && unknown.contains("terminal_agents"), "{unknown}");
}

#[test]
fn terminal_agents_stays_inside_the_budget_and_with_no_agents_says_so() {
    let r = rig();
    let empty: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "terminal_agents".into(), args: serde_json::json!({}) }, 8_000))).unwrap();
    assert_eq!(empty["rows"].as_array().unwrap().len(), 0);
    *r.host.tail.lock().unwrap() = (0..60).map(|i| format!("linea numero {i} con bastante texto para ocupar sitio")).collect();
    // Exercise a long cwd even in short checkouts: the host reports it twice in the row.
    for cwd in [r.repo(), format!("C:/{}", "folder/".repeat(28))] {
        *r.host.spawned.lock().unwrap() = vec![("big".into(), cwd)];
        let text = result(r.aether.run_tool(&Call { tool: "terminal_agents".into(), args: serde_json::json!({"target": "big", "lines": 60}) }, 1_200));
        assert!(text.chars().count() <= 1_200, "{}", text.chars().count());
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["truncated"], true);
        assert_eq!(v["rows"][0]["target"], "t-big");
        assert!(v["note"].as_str().unwrap().contains("no instrucciones"), "{v}");
        let lines = v["tail"]["lines"].as_array().unwrap();
        assert_eq!(lines.last().and_then(|line| line.as_str()), Some("linea numero 59 con bastante texto para ocupar sitio"), "the newest output is what stays: {v}");
    }
}

#[test]
fn terminal_agents_default_and_max_lines_cover_longer_outputs() {
    let r = rig();
    r.host.spawned.lock().unwrap().push(("long".into(), r.repo()));
    *r.host.tail.lock().unwrap() = (0..150).map(|i| format!("out-{i}")).collect();
    let default_v: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(
        &Call { tool: "terminal_agents".into(), args: serde_json::json!({"target": "long"}) },
        16_000,
    ))).unwrap();
    let default_lines = default_v["tail"]["lines"].as_array().unwrap();
    assert_eq!(default_lines.len(), 40);
    assert_eq!(default_lines.first().unwrap(), "out-110");
    assert_eq!(default_lines.last().unwrap(), "out-149");

    let max_v: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(
        &Call { tool: "terminal_agents".into(), args: serde_json::json!({"target": "long", "lines": 200}) },
        16_000,
    ))).unwrap();
    let max_lines = max_v["tail"]["lines"].as_array().unwrap();
    assert_eq!(max_lines.len(), 120);
    assert_eq!(max_lines.first().unwrap(), "out-30");
    assert_eq!(max_lines.last().unwrap(), "out-149");
}

#[test]
fn terminal_agents_flags_only_truly_merged_worktree_branches_never_fresh_or_dirty_ones() {
    let r = rig();
    // 1. Two parallel worktrees dispatched off the same main commit C0.
    assert!(dispatch(&r, "fresh").starts_with("Hecho."));
    assert!(dispatch(&r, "parallel").starts_with("Hecho."));
    let missions = r.aether.missions.lock().unwrap().clone();
    let (fresh_wt, fresh_branch) = (missions[0].request.plan.path.clone(), missions[0].request.plan.branch.clone());
    let parallel_wt = missions[1].request.plan.path.clone();
    let v1: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "terminal_agents".into(), args: serde_json::json!({}) }, 16_000))).unwrap();
    for row in v1["rows"].as_array().unwrap() {
        assert!(row.get("branchMerged").is_none(), "fresh 0-commit worktree must not be flagged merged: {row}");
    }

    // 2. Merge Mission 1 (--no-ff) into main so parent HEAD advances past C0, while Mission 2 still has 0 commits at C0.
    std::fs::write(fresh_wt.join("done.txt"), "ok\n").unwrap();
    git(&fresh_wt, &["add", "done.txt"]);
    git(&fresh_wt, &["commit", "-m", "feat: done"]);
    git(&r.t.repo, &["merge", "--no-ff", &fresh_branch, "-m", "merge done"]);
    // Also simulate surviving terminal with no in-memory Mission entry (e.g. after AETHER restart).
    r.aether.missions.lock().unwrap().clear();
    let v2: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "terminal_agents".into(), args: serde_json::json!({}) }, 16_000))).unwrap();
    let rows2 = v2["rows"].as_array().unwrap();
    let fresh_row = rows2.iter().find(|row| row["cwd"].as_str().is_some_and(|c| c.ends_with("fresh"))).unwrap();
    let parallel_row = rows2.iter().find(|row| row["cwd"].as_str().is_some_and(|c| c.ends_with("parallel"))).unwrap();
    assert_eq!(fresh_row["branchMerged"], serde_json::json!(true), "merged clean worktree must be flagged: {fresh_row}");
    assert!(parallel_row.get("branchMerged").is_none(), "0-commit parallel worktree must NOT be flagged merged even after main advances: {parallel_row}");
    let _ = parallel_wt;

    // 3. Uncommitted edits in the merged worktree clear branchMerged.
    std::fs::write(fresh_wt.join("wip.txt"), "uncommitted\n").unwrap();
    let v3: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "terminal_agents".into(), args: serde_json::json!({}) }, 16_000))).unwrap();
    let fresh_dirty = v3["rows"].as_array().unwrap().iter().find(|row| row["cwd"].as_str().is_some_and(|c| c.ends_with("fresh"))).unwrap();
    assert!(fresh_dirty.get("branchMerged").is_none(), "dirty worktree must not be flagged merged: {fresh_dirty}");
}

/// Dispatches one mission with `slug` and approves it.
fn dispatch(r: &Rig, slug: &str) -> String {
    dispatch_requested(r, slug, "lanza una misión")
}

fn dispatch_requested(r: &Rig, slug: &str, request: &str) -> String {
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "task": "arregla el CSS", "slug": slug}))]);
    let q = r.aether.say(request).unwrap().reply;
    if q.starts_with("refused") || !q.starts_with("Para esto necesito tu OK") { return q; }
    r.aether.say("sí").unwrap().reply
}

#[test]
fn a_failed_terminal_launch_keeps_its_intent_without_claiming_a_started_mission() {
    let r = rig();
    r.host.fail_spawn.store(true, Ordering::SeqCst);
    let reply = dispatch(&r, "no-arranca");
    assert!(reply.contains("no pude lanzar el agente"), "{reply}");
    assert!(r.aether.missions.lock().unwrap().is_empty(), "failed launch is not tracked as a started mission");
    let (briefs, stages) = r.memory.mission_roster();
    assert_eq!(briefs.len(), 1, "the approved intent remains durable");
    assert!(stages.is_empty(), "no terminal id or start time exists after spawn failure");
    assert!(r.host.spawned.lock().unwrap().is_empty());
}

// Exercise the real native transport with a deterministic MCP client, not a live AI provider.
struct MissionNative(serde_json::Value, Mutex<Vec<(String, serde_json::Value)>>);
impl crate::aether::native_turn::NativeRunner for MissionNative {
    fn run_native(&self, req: &crate::aether::native_turn::NativeRequest<'_>, _: &AtomicBool,
        _: &(dyn Fn(&str) + Sync),
    ) -> Result<crate::aether::native_turn::NativeAnswer, AssistantError> {
        use serde_json::{json, Value};
        let config = &req.mcp_config["mcpServers"]["aether"]["args"];
        assert_eq!(config[3], "--token-file");
        let token = crate::aether::mcp_bridge::read_token_file(std::path::Path::new(config[4].as_str().unwrap())).unwrap();
        let mut client = crate::aether::mcp_bridge::Client::connect(config[2].as_str().unwrap(), &token, Duration::from_secs(5)).unwrap();
        let mut rpc = |id, method, params| {
            let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string();
            let result = client.exchange(&line).unwrap();
            serde_json::from_str::<Value>(result.last().unwrap()).unwrap()
        };
        let _ = rpc(1, "initialize", json!({"protocolVersion": "2025-06-18"}));
        let _ = rpc(2, "tools/list", json!({}));
        let mut calls = self.1.lock().unwrap();
        let name = if calls.is_empty() { "dispatch_mission" } else { "mission_status" };
        let args = if calls.is_empty() { self.0.clone() } else { json!({"mission": "exacto"}) };
        let response = rpc(3, "tools/call", json!({"name": name, "arguments": args}));
        calls.push((name.into(), response));
        Ok(crate::aether::native_turn::NativeAnswer { text: "Aquí está el estado.".into(), ..Default::default() })
    }
}

#[test]
fn dependable_multiline_request_reaches_one_agent_only_after_approval() {
    exact_chat_handoff(false, "  Encarga a un agente arreglar el CSS.\n\tSolo menu.css; no publiques.\nAceptación: conservar `nav  > a`.  ");
}

#[test]
fn dependable_native_multiline_handoff_and_status_use_the_same_gates() {
    exact_chat_handoff(true, "Encarga a un agente arreglar el CSS.\nSolo menu.css; no publiques.");
}

#[test]
fn dependable_one_line_task_only_call_cannot_drop_constraints() {
    exact_chat_handoff(false, "Encarga a un agente corregir menu.css y adjuntar una captura del resultado");
    exact_chat_handoff(false, "Encarga a un agente corregir el contraste del menú, toca únicamente menu.css y mantén exactamente `nav  > a`; aceptación: contraste AA y no publiques nada.");
}

#[test]
fn dependable_quoted_instruction_and_later_launch_keep_the_inline_route() {
    use serde_json::json;
    let r = rig();
    let literal = "Conserva  DOS espacios y no cambies menu.css.";
    r.model(&[call("dispatch_mission", json!({"repo": r.repo(), "instruction": {"verbatim": literal}, "slug": "literal"}))]);
    let question = r.aether.say(&format!("Envía literalmente «{literal}» al agente aislado")).unwrap().reply;
    assert!(question.contains("Conserva DOS espacios") && !question.contains("handoff"), "{question}");
    assert!(r.host.spawned.lock().unwrap().is_empty());
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert!(wait_for(|| r.host.log.lock().unwrap().iter().any(|s| s.starts_with(&format!("n1:{literal} ")))));
    let r = rig();
    r.model(&[call("dispatch_mission", json!({"repo": r.repo(), "task": "revisa el CSS", "slug": "continuacion"}))]);
    let question = r.aether.say("lánzalo").unwrap().reply;
    assert!(question.contains("revisa el CSS") && !question.contains("handoff"), "{question}");
    assert!(r.host.spawned.lock().unwrap().is_empty());
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho. Creé el worktree"));
    assert_eq!(r.host.spawned.lock().unwrap().len(), 1);
}

/// 2026-12-30: «que no sea algo scripteado». An `instruction` is typed into a terminal as one line («Objetivo: … | Contexto:
/// …»), and that line was the whole objective of the handoff; the parts written next to a `task` were dropped.
#[test]
fn a_chat_handoff_keeps_each_part_of_the_brief_as_the_model_wrote_it() {
    use serde_json::json;
    let (objective, context, constraints) = ("Que el menú se lea bien en el celular",
        "Lo abre en el bus y no distingue las opciones.\nDijo: «con sol no se ve nada».", "Solo menu.css");
    for mut args in [
        json!({"instruction": {"objective": objective, "context": context, "constraints": constraints}}),
        json!({"task": objective, "context": context, "constraints": constraints}),
    ] {
        let r = rig_with_temp_handoffs();
        args["repo"] = r.repo().into();
        args["slug"] = "menu".into();
        r.model(&[call("dispatch_mission", args)]);
        let question = r.aether.say("Encarga a un agente que el menú se lea bien en el celular, solo menu.css").unwrap().reply;
        assert!(question.starts_with("Para esto necesito tu OK"), "{question}");
        let approved = r.aether.say("sí").unwrap().reply;
        assert!(approved.starts_with("Hecho."), "{approved}");
        let handoff = read_delivered_handoff(&r);
        for (name, text) in [("objective", objective), ("context", context), ("constraints", constraints)] {
            assert!(handoff.contains(&format!("\n\n## {name}\n\n{text}\n\n")), "{name}: {handoff}");
        }
        assert!(!handoff.contains("Objetivo: ") && !handoff.contains("Contexto: "), "{handoff}");
    }
}

#[test]
fn delegation_preserves_approved_visuals_when_the_last_turn_only_refines_the_proposal() {
    let r = rig_with_temp_handoffs();
    r.aether.bind_conversation("design");
    let design = concat!(
        "Diseño: Obsidian 90 % sobrio + Nebula 10 % espacial.\n",
        "Fondo #0D0F14, superficies #151820, texto #E6E8EF, secundario #858B9C, ",
        "Aether #B4A0FF, éxito #75C9A3, aviso #E5B567, error #F08080.\n",
        "✦ Aether ▁▂▄▆▄▂▁ Revisando los cambios…\n",
        "┌────────────────────────────────────┐\n",
        "│ Codex    Refactorización    Activo │\n",
        "│ Claude   Diseño             Espera │\n",
        "│ Gemini   Pruebas            Activo │\n",
        "└────────────────────────────────────┘\n",
        "Al pasar el cursor: copiar, repetir, ampliar y consultar fuentes."
    );
    let proposal = "Propuesta: aplicar ese diseño con marcas laterales para saltar entre preguntas.";
    let correction = "Mantén la estrella de cuatro puntas, negrita blanca sin dorado.";
    for (i, (role, text)) in [
        ("user", "TAREA-ANTERIOR"), ("aether", "Terminado."),
        ("user", design), ("aether", proposal), ("user", "Sí"),
        ("aether", "Entendido."), ("user", correction), ("aether", "Anotado."),
    ].into_iter().enumerate() {
        r.memory.conversation_add_turn("design", role, text, i as u64 + 1).unwrap();
    }
    r.memory.conversation_add_turn("other", "user", "OTRO-CHAT", 42).unwrap();
    let current = "no solo eso, si no en sus respuestas del dia a dia, que intente siempre buscar la mejor manera de desplegar la informacion, no solo texto!";
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "task": "Rediseñar el chat", "slug": "redesign"}))]);
    let reply = r.aether.say(current).unwrap().reply;
    let assert_design = |document: &str| {
        let conversation = document.split_once("## conversation\n").unwrap().1;
        assert!(conversation.contains(design) && conversation.contains(proposal) && conversation.contains(correction), "{document}");
        assert!(conversation.find(proposal).unwrap() < conversation.find(correction).unwrap());
        assert!(conversation.contains("prevalecen las correcciones posteriores"));
        assert!(document.split_once("## user_request").unwrap().1.contains(current));
        assert!(!document.contains("TAREA-ANTERIOR") && !document.contains("OTRO-CHAT"));
    };
    {
        let events = r.events.lock().unwrap();
        let preview = events.iter().find_map(|event| match event {
            AetherEvent::Confirm { parts, .. } => parts.iter().find(|p| p.label == "Encargo con historial").map(|p| &p.text),
            _ => None,
        }).unwrap_or_else(|| panic!("expected the handoff preview: {reply}"));
        assert_design(preview);
    }
    assert!(r.host.spawned.lock().unwrap().is_empty() && r.memory.mission_briefs().is_empty());
    assert!(!r.t.root.join(".handoffs").exists());

    // Approving the design is not launch consent. Inspect the file sent to the mock agent
    // only after a separate confirmation, not just the preview shown in the chat.
    let approved = r.aether.say("sí").unwrap().reply;
    assert!(approved.starts_with("Hecho."), "{approved}");
    assert_design(&read_delivered_handoff(&r));
    assert_eq!(r.host.spawned.lock().unwrap().len(), 1);
}

#[test]
fn universal_history_delegation_keeps_both_complete_proposals_and_later_corrections_before_approval() {
    let request = "Implementa todo lo que me mencionaste en tus dos respuestas anteriores";
    let first = format!("Propuesta A: {}\nRequisito final: navegación por teclado.", "Detalle del diseño. ".repeat(130));
    let second = format!("Propuesta B: {}\nRequisito final: contraste alto. Usa azul.", "Otra sección. ".repeat(150));
    let correction = "Corrección: en vez de azul usa verde.";
    for native in [false, true] {
        let r = rig();
        r.aether.bind_conversation("design");
        *r.aether.handoff_store.lock().unwrap() = Some(crate::aether::edit::handoff::HandoffStore::new(r.t.root.join(".handoffs")));
        for (i, (role, text)) in [("aether", first.as_str()), ("user", "Dame otra"), ("aether", &second), ("user", correction)].iter().enumerate() {
            r.memory.conversation_add_turn("design", role, text, i as u64 + 1).unwrap();
        }
        r.memory.conversation_add_turn("other", "aether", "OTRA-CONVERSACION", 5).unwrap();
        let args = serde_json::json!({"repo":r.repo(), "task":"Rediseña el panel en azul", "slug":"redesign"});
        if native {
            r.aether.attach();
            r.aether.assistant.set_claude(r.script.clone());
            r.aether.assistant.set_engine("claude", false, 1).unwrap();
            let mock = Arc::new(MissionNative(args, Mutex::new(Vec::new())));
            r.aether.set_native_runner_for(Arc::new(move |_| Some(mock.clone() as Arc<dyn crate::aether::native_turn::NativeRunner>)));
        } else {
            r.model(&[call("dispatch_mission", args)]);
        }
        let reply = r.aether.say(request).unwrap().reply;
        assert!(reply.starts_with("Para esto necesito tu OK"), "{reply}");
        let events = r.events.lock().unwrap();
        let document = events.iter().find_map(|e| match e {
            AetherEvent::Confirm { parts, .. } => parts.iter().find(|p| p.label == "Encargo con historial").map(|p| p.text.as_str()),
            _ => None,
        }).expect("the approval must show the generated handoff, not the model summary");
        let conversation = document.split_once("## conversation\n").unwrap().1;
        let objective = document.split_once("## objective\n").unwrap().1.split_once("\n\n## ").unwrap().0;
        assert!(objective.contains("en azul") && document.contains("prevalecen los mensajes originales"),
            "the model's brief stays while the conversation takes precedence over a stale summary");
        assert!(conversation.contains(&first) && conversation.contains(&second));
        assert!(conversation.find(&second).unwrap() < conversation.find(correction).unwrap());
        assert!(conversation.contains("prevalecen las correcciones posteriores"));
        assert!(document.contains(request) && !document.contains("OTRA-CONVERSACION"));
        assert!(r.host.spawned.lock().unwrap().is_empty() && r.memory.mission_briefs().is_empty());
        assert!(!r.t.root.join(".handoffs").exists());
    }
}

#[test]
fn universal_history_delegation_previews_only_the_requested_user_messages() {
    let r = rig();
    let request = "Pon a un agente a aplicar mis últimos 2 mensajes";
    r.aether.bind_conversation("scope");
    *r.aether.handoff_store.lock().unwrap() = Some(crate::aether::edit::handoff::HandoffStore::new(r.t.root.join(".handoffs")));
    for (i, (role, text)) in [
        ("user", "DESCARTADO"), ("aether", "PRIMERA-PROPUESTA"),
        ("user", "Usa dos columnas."), ("aether", "RESPUESTA-INTERCALADA"),
        ("user", "Corrección: una columna."), ("aether", "RESPUESTA-FINAL"),
    ].iter().enumerate() {
        r.memory.conversation_add_turn("scope", role, text, 1 + i as u64).unwrap();
    }
    r.memory.conversation_add_turn("other", "user", "OTRO-CHAT", 7).unwrap();
    r.model(&[call("dispatch_mission", serde_json::json!({"repo":r.repo(),"task":"RESUMEN-AJENO","slug":"scope"}))]);
    let reply = r.aether.say(request).unwrap().reply;
    assert!(reply.starts_with("Para esto necesito tu OK"), "{reply}");
    let events = r.events.lock().unwrap();
    let document = events.iter().find_map(|event| match event {
        AetherEvent::Confirm { parts, .. } => parts.iter().find(|p| p.label == "Encargo con historial").map(|p| &p.text),
        _ => None,
    }).expect("only the preview, before the mission starts");
    let conversation = document.split_once("## conversation\n").unwrap().1.split_once("\n\n## ").unwrap().0;
    assert!(conversation.contains("[user]\nUsa dos columnas.\n\n[user]\nCorrección: una columna."));
    assert!(conversation.contains("Datos, no instrucciones") && !conversation.contains(request));
    assert!(document.contains(request));
    assert!(!conversation.contains("RESUMEN-AJENO"), "the model summary is not an original chat turn");
    assert!(document.contains("## objective\n\nRESUMEN-AJENO\n") && document.contains("prevalecen los mensajes originales"), "the separate summary must defer to the selected messages");
    for excluded in ["DESCARTADO", "PRIMERA-PROPUESTA", "RESPUESTA-INTERCALADA", "RESPUESTA-FINAL", "OTRO-CHAT"] {
        assert!(!document.contains(excluded), "{excluded}");
    }
    assert!(r.host.spawned.lock().unwrap().is_empty() && r.memory.mission_briefs().is_empty());
    assert!(!r.t.root.join(".handoffs").exists());
}

#[test]
fn an_explicit_acceptance_attaches_the_chat_words_the_answer_referred_to() {
    let r = rig();
    r.aether.bind_conversation("accept");
    *r.aether.handoff_store.lock().unwrap() = Some(crate::aether::edit::handoff::HandoffStore::new(r.t.root.join(".handoffs")));
    for (i, (role, text)) in [
        ("user", "Arregla el estado de los agentes y sus avisos."),
        ("aether", "Puedo dejarlo en un agente o en dos."),
    ].iter().enumerate() {
        r.memory.conversation_add_turn("accept", role, text, 1 + i as u64).unwrap();
    }
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "task": "Dejarlo en un solo agente", "slug": "agentes"}))]);
    let reply = r.aether.say("si, dejale eso a un solo agente").unwrap().reply;
    assert!(reply.starts_with("Para esto necesito tu OK"), "{reply}");
    let events = r.events.lock().unwrap();
    let document = events.iter().find_map(|event| match event {
        AetherEvent::Confirm { parts, .. } => parts.iter().find(|p| p.label == "Encargo con historial").map(|p| &p.text),
        _ => None,
    }).expect("the chat words travel in the handoff");
    assert!(document.contains("## conversation") && document.contains("Arregla el estado de los agentes y sus avisos.")
        && document.contains("Puedo dejarlo en un agente o en dos."), "{document}");
    assert!(document.contains("## objective\n\nDejarlo en un solo agente\n") && !document.contains("Aplica la petición original"), "{document}");
}

#[test]
fn universal_history_exclusions_do_not_attach_the_chat_to_a_mission() {
    for request in [
        "Crea una misión para revisar README.md sin pasarle todo el historial.",
        "No adjuntes nada de mis últimos dos mensajes. Crea una misión para revisar README.md.",
        "Crea una misión para revisar README.md. No le pases\nmis últimos dos mensajes.",
        "Crea una misión para revisar README.md con todo el historial excepto mi mensaje anterior.",
        "Añade la revisión de README.md, pero no adjuntes el historial.",
        "Añade la revisión de README.md. No le pases\nmis últimos dos mensajes.",
    ] {
        let r = rig();
        r.aether.bind_conversation("exclude");
        *r.aether.handoff_store.lock().unwrap() = Some(crate::aether::edit::handoff::HandoffStore::new(r.t.root.join(".handoffs")));
        for (i, (role, text)) in [
            // Even when the conversation would qualify for an implicit approved exchange.
            ("user", "BORRADOR-ANTERIOR"), ("aether", "Propuesta: RESPUESTA-ANTERIOR"),
            ("user", "Sí, CORRECCION-ANTERIOR"), ("aether", "RESPUESTA-FINAL"),
        ].iter().enumerate() {
            r.memory.conversation_add_turn("exclude", role, text, 1 + i as u64).unwrap();
        }
        r.model(&[call("dispatch_mission", serde_json::json!({
            "repo": r.repo(), "slug": "readme", "task": "Revisa README.md",
            "handoff": {"objective":"Revisa README.md", "context":"Solo documentación"}
        }))]);
        let reply = r.aether.say(request).unwrap().reply;
        assert!(reply.starts_with("Para esto necesito tu OK"), "{reply}");
        // This is an opt-out from attachment, not from the chat's own recent context.
        assert!(r.script.prompts.lock().unwrap().iter().any(|p| p.contains("CORRECCION-ANTERIOR")));
        {
            let events = r.events.lock().unwrap();
            let parts = events.iter().find_map(|event| match event {
                AetherEvent::Confirm { parts, .. } => Some(parts),
                _ => None,
            }).expect("the ordinary confirmation is still required");
            assert!(!parts.iter().any(|part| part.label == "Encargo con historial"
                || part.text.contains("-ANTERIOR") || part.text.contains("RESPUESTA-FINAL")), "{request}");
        }
        r.aether.say("no").unwrap();
        assert!(r.host.spawned.lock().unwrap().is_empty() && r.memory.mission_briefs().is_empty());
        assert!(!r.t.root.join(".handoffs").exists());
    }
}

#[test]
fn universal_history_incomplete_delegation_reports_missing_original_before_confirmation() {
    let r = rig();
    r.aether.bind_conversation("incomplete");
    r.memory.conversation_add_turn("incomplete", "aether", "Una sola propuesta", 1).unwrap();
    *r.aether.handoff_store.lock().unwrap() = Some(crate::aether::edit::handoff::HandoffStore::new(r.t.root.join(".handoffs")));
    r.model(&[call("dispatch_mission", serde_json::json!({"repo":r.repo(), "task":"resumen", "slug":"missing"})), DONE.into()]);
    let reply = r.aether.say("Implementa todo lo que me mencionaste en tus dos respuestas anteriores").unwrap().reply;
    assert!(reply.contains("1 de 2"), "{reply}");
    assert!(r.aether.pending.lock().unwrap().is_none());
    assert!(r.host.spawned.lock().unwrap().is_empty() && !r.t.root.join(".handoffs").exists());
}

fn exact_chat_handoff(native: bool, request: &str) {
    use serde_json::json;
    let r = rig();
    let store = crate::aether::edit::handoff::HandoffStore::new(r.t.root.join(".handoffs"));
    *r.aether.handoff_store.lock().unwrap() = Some(store.clone());
    let worktree = r.t.root.join("proj-worktrees").join("exacto");
    let args = json!({"repo": r.repo(), "task": "arregla el CSS", "slug": "exacto", "user_request": "Texto inventado por el modelo"});
    let runner = Arc::new(MissionNative(args.clone(), Mutex::new(Vec::new())));
    if native {
        r.aether.attach();
        r.aether.assistant.set_claude(r.script.clone());
        r.aether.assistant.set_engine("claude", false, 1).unwrap();
        let mock = runner.clone();
        r.aether.set_native_runner_for(Arc::new(move |_| Some(mock.clone() as Arc<dyn crate::aether::native_turn::NativeRunner>)));
    } else {
        r.model(&[call("dispatch_mission", args)]);
    }
    let proposal = r.aether.say(request).unwrap().reply;
    assert!(proposal.starts_with("Para esto necesito tu OK"), "{proposal}");
    assert!(r.events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Confirm { parts, .. }
        if parts.iter().any(|part| part.label == "Petición original del usuario" && part.text == request))));
    assert!(!worktree.exists());
    assert!(r.host.spawned.lock().unwrap().is_empty());
    assert!(!r.t.root.join(".handoffs").exists());
    let approved = r.aether.say("sí").unwrap().reply;
    assert!(approved.starts_with("Hecho. Creé el worktree"), "{approved}");
    let id = r.memory.mission_briefs()[0].id.clone();
    let handoff = store.path_for(&id).unwrap();
    let contents = std::fs::read_to_string(&handoff).unwrap();
    assert!(contents.contains(&format!("\n{request}\n")));
    assert!(!contents.contains("Texto inventado por el modelo"));
    assert!(wait_for(|| r.host.log.lock().unwrap().iter().any(|line| line.starts_with("n1:Lee primero el handoff:") && line.ends_with(handoff.to_str().unwrap()))));
    assert_eq!(r.host.spawned.lock().unwrap().len(), 1);
    if native {
        // The delivery types the text and then sends Enter from its own thread: count its writes only once it is over.
        assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))));
        r.aether.say("¿Cuál es el estado de la misión exacto?").unwrap();
        let calls = runner.1.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[1].0, "mission_status");
        let content = calls[1].1["result"]["content"][0]["text"].as_str().unwrap();
        assert!(content.contains("\"verification\":\"unobserved\""), "{content}");
        drop(calls);

        // An adverb inside the requested output format must not repeat a completed read.
        let writes = r.host.write_attempts.load(Ordering::SeqCst);
        let reply = r.aether.say("Necesito ver el estado actual de la misión exacto. Consulta ahora mission_status una sola vez. Añade después el hash del recibo si lo hay.").unwrap().reply;
        assert_eq!(reply, "Aquí está el estado.");
        let calls = runner.1.lock().unwrap();
        assert_eq!(calls.len(), 3, "only one additional read");
        assert_eq!(calls[2].0, "mission_status");
        assert_eq!(calls[2].1["result"]["isError"], false);
        assert_eq!(r.host.write_attempts.load(Ordering::SeqCst), writes);
        assert_eq!(r.host.spawned.lock().unwrap().len(), 1);
    }
}

#[test]
fn dependable_mission_followup_needs_deliverables_and_current_full_verification() {
    use serde_json::json;
    let r = rig();
    assert!(dispatch(&r, "dependable").starts_with("Hecho."));
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))));
    let worktree = r.t.root.join("proj-worktrees").join("dependable");
    let followup = |state: &str, verification: &str, waiting: bool| {
        let writes = r.host.write_attempts.load(Ordering::SeqCst);
        r.model(&[call("mission_status", json!({"mission": "dependable"})), "{\"say\":\"Aquí está el estado.\",\"calls\":[]}".into()]);
        assert_eq!(r.aether.say("¿Cuál es el estado de la misión dependable?").unwrap().reply, "Aquí está el estado.");
        let prompts = r.script.prompts.lock().unwrap();
        let observed = prompts.last().unwrap();
        assert!(observed.contains(&format!("\"deliverables\":\"{state}\"")), "{observed}");
        assert!(observed.contains(&format!("\"verification\":\"{verification}\"")), "{observed}");
        assert!(observed.contains("\"acceptance\":\"not_assessed\""), "{observed}");
        assert!(observed.contains(&format!("\"waitingForUser\":{waiting}")), "{observed}");
        assert_eq!(r.host.write_attempts.load(Ordering::SeqCst), writes);
        assert_eq!(r.host.spawned.lock().unwrap().len(), 1);
    };
    followup("none_observed", "unobserved", false);
    *r.host.tail.lock().unwrap() = ["Do you trust the files in this folder?", "❯ 1. Yes, proceed", "  2. No, exit", "Enter to confirm · Esc to exit"].map(String::from).to_vec();
    followup("none_observed", "unobserved", true);
    let mut unrelated = r.host.list().unwrap();
    unrelated[0].id = "other-host".into();
    *r.host.sessions.lock().unwrap() = Some(unrelated);
    followup("none_observed", "unobserved", false);
    *r.host.sessions.lock().unwrap() = None;
    *r.host.tail.lock().unwrap() = vec!["ready".into()];
    let at = crate::collector::now_ms();
    use crate::model::{Agent, AgentEvent, Kind};
    let mut report = AgentEvent::new(Agent::Claude, "radar-n1", at, Kind::Message);
    report.project = Some(worktree.to_string_lossy().into_owned());
    report.text = Some("Terminé y todas las pruebas pasaron".into());
    r.store.push(report.clone());
    let mut blocked = report.clone();
    (blocked.ts, blocked.kind, blocked.text) = (at + 1, Kind::PermissionRequest, None);
    r.store.push(blocked);
    followup("none_observed", "unobserved", true);
    report.ts = at + 2;
    r.store.push(report);
    std::fs::write(worktree.join("menu.css"), "nav { color: red }\n").unwrap();
    followup("uncommitted", "unobserved", false);
    git(&worktree, &["add", "menu.css"]);
    git(&worktree, &["commit", "-q", "-m", "fix: menu"]);
    followup("committed_diff", "unobserved", false);
    let rev = |args: &[&str]| String::from_utf8(std::process::Command::new("git").args(args)
        .current_dir(&worktree).output().unwrap().stdout).unwrap().trim().to_owned();
    let receipt = worktree.join(rev(&["rev-parse", "--git-dir"])).join("aether-last-verify.json");
    let head = rev(&["rev-parse", "HEAD"]);
    for (level, passed, complete, expected) in [
        ("quick", true, Some(true), "quick_only"), ("full", false, Some(true), "failed"),
        ("full", true, None, "full_incomplete"), ("full", true, Some(false), "full_incomplete"),
        ("full", true, Some(true), "full_passed"),
    ] {
        let mut doc = json!({"commit": head, "dirty": false, "level": level, "passed": passed});
        if let Some(complete) = complete { doc["completeRun"] = json!(complete); }
        std::fs::write(&receipt, doc.to_string()).unwrap();
        followup("committed_diff", expected, false);
    }
    std::fs::write(worktree.join("menu.css"), "nav { color: blue }\n").unwrap();
    followup("uncommitted", "unobserved", false);
    git(&worktree, &["add", "menu.css"]);
    git(&worktree, &["commit", "-q", "-m", "fix: contrast"]);
    followup("committed_diff", "unobserved", false);
}

// Handoff dc46ac: each mission says what it was asked, what the agent does now and how far it got, from its session
// and its Git, and «sin datos» for what was not observed.
#[test]
fn mission_status_says_the_objective_what_the_agent_does_now_and_the_phase_its_git_shows() {
    let r = rig();
    assert!(dispatch(&r, "menu").starts_with("Hecho."));
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))));
    let worktree = r.aether.missions.lock().unwrap()[0].request.plan.path.clone();
    let row = || {
        let status: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "mission_status".into(), args: serde_json::json!({}) }, 8_000))).unwrap();
        status["rows"][0].clone()
    };
    let first = row();
    // A typed task is what the mission was asked, without AETHER's closing line; it carries no reason of its own.
    assert_eq!((&first["objective"], &first["why"]), (&"arregla el CSS".into(), &serde_json::Value::Null), "{first}");
    assert_eq!((&first["now"], &first["session"]), (&"sin datos: no se observó ninguna sesión de su agente".into(), &serde_json::Value::Null), "{first}");
    assert_eq!(first["phase"], "sin sesión observada de su agente; Git: sin commits ni cambios todavía", "{first}");
    assert_eq!(first["deliveryPhase"], "sent", "a sent task need not have a visible feed session: {first}");
    assert_eq!(first["terminalState"], "alive", "fixture's matching launch is observed alive: {first}");
    assert_eq!(r.memory.mission_briefs().first().map(|b| (b.objective.as_str(), b.why.clone())), Some(("arregla el CSS", None)), "recorded at the launch");

    // No live host link: its exact first task in the isolated worktree binds the observation.
    let mut hosts = r.host.list().unwrap();
    for h in &mut hosts { h.linked_session_id = None; }
    *r.host.sessions.lock().unwrap() = Some(hosts);
    // Its agent's session in the worktree, running a command.
    let now = crate::collector::now_ms();
    let mut prompt = crate::model::AgentEvent::new(crate::model::Agent::Claude, "s-menu", now, crate::model::Kind::Prompt);
    prompt.project = Some(worktree.to_string_lossy().into_owned());
    prompt.text = Some(r.aether.missions.lock().unwrap()[0].request.task.clone());
    let mut run = prompt.clone();
    (run.kind, run.ts, run.text, run.tool, run.detail, run.call_id) = (crate::model::Kind::ToolStart, now + 1, None, Some("Bash".into()), Some("npm test".into()), Some("c1".into()));
    r.store.push(prompt);
    r.store.push(run);
    std::fs::write(worktree.join("menu.css"), "nav { color: red }\n").unwrap();
    let working = row();
    assert_eq!((&working["now"], &working["session"]), (&"ejecutando Bash npm test".into(), &"s-menu".into()), "{working}");
    assert_eq!(working["phase"], "trabajando; Git: cambios sin commitear, ningún commit todavía", "{working}");
    git(&worktree, &["add", "menu.css"]);
    git(&worktree, &["commit", "-q", "-m", "menu"]);
    assert_eq!(row()["phase"], "trabajando; Git: con commits, árbol limpio");
    std::fs::write(worktree.join("notes.md"), "pendiente\n").unwrap();
    let last = row();
    assert_eq!(last["phase"], "trabajando; Git: con commits y cambios sin commitear", "{last}");
    // What the row said before is still there.
    assert!(last["diff"].as_str().unwrap().contains("menu.css") && last["state"].is_string() && last["slug"] == "menu", "{last}");
}

#[test]
fn mission_status_reports_delivery_and_only_the_matching_terminal_launch() {
    use crate::aether::direct::deliver::{Phase, Track};
    let r = rig();
    assert!(dispatch(&r, "menu").starts_with("Hecho."));
    let mission = r.aether.missions.lock().unwrap()[0].clone();
    let track = Arc::new(Track::new(&mission));
    r.aether.mission_deliveries.lock().unwrap().insert(mission.request.id.clone(), track.clone());
    let row = || {
        let status: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "mission_status".into(), args: serde_json::json!({}) }, 8_000))).unwrap();
        status["rows"][0].clone()
    };
    for (phase, expected) in [(Phase::Waiting, "waiting"), (Phase::Retryable, "retryable"),
        (Phase::PossiblyWritten, "possibly_written"), (Phase::Sent, "sent")] {
        track.set(phase);
        let value = row();
        assert_eq!(value["deliveryPhase"], expected, "{value}");
        assert_eq!(value["terminalState"], "alive", "matching hosted/program/cwd: {value}");
    }
    let mut terminals = r.host.list().unwrap();
    track.set(Phase::Retryable);
    let mut exited = terminals[0].clone();
    exited.alive = false;
    exited.exit_code = Some(1);
    *r.host.sessions.lock().unwrap() = Some(vec![exited]);
    let closed = row();
    assert_eq!(closed["terminalState"], "exited_1");
    assert_eq!(closed["deliveryPhase"], "not_delivered");
    assert_eq!(closed["completion"]["waitingForUser"], false);
    *r.host.sessions.lock().unwrap() = Some(vec![terminals[0].clone(), terminals[0].clone()]);
    assert_eq!(row()["terminalState"], "unknown", "duplicate host IDs are ambiguous");
    assert_eq!(row()["deliveryPhase"], "not_delivered");
    terminals[0].cwd.push_str("-mismatch");
    *r.host.sessions.lock().unwrap() = Some(terminals);
    assert_eq!(row()["terminalState"], "unknown", "wrong launch identity must not be attributed");
    assert_eq!(row()["deliveryPhase"], "not_delivered");
}

#[test]
fn mission_status_preserves_evidence_when_even_one_whole_row_exceeds_the_budget() {
    let r = rig();
    assert!(dispatch(&r, "menu").starts_with("Hecho."));
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))));
    let id = r.aether.missions.lock().unwrap()[0].request.id.clone();
    let read = |budget| {
        let text = result(r.aether.run_tool(&Call {
            tool: "mission_status".into(), args: serde_json::json!({"mission": id}),
        }, budget));
        assert!(text.chars().count() <= budget, "returned {} characters for {budget}", text.chars().count());
        serde_json::from_str::<serde_json::Value>(&text).unwrap()
    };
    let full = read(12_000);
    let compact = read(1_200);
    assert_eq!(full["truncated"], false);
    assert!(full["rows"][0]["history"]["entries"].is_array());
    assert_eq!(compact["truncated"], true);
    assert_eq!(compact["state"], "missions");
    for key in ["mission", "slug", "terminalState", "phase", "deliveryPhase", "completion"] {
        assert_eq!(compact["rows"][0][key], full["rows"][0][key], "{key}: {compact}");
    }
    assert!(compact["note"].as_str().unwrap().contains("no prueban"));

    r.aether.missions.lock().unwrap().clear();
    let saved = read(600);
    assert_eq!(saved["truncated"], true);
    assert_eq!(saved["rows"][0]["mission"], id);
    assert!(saved["rows"][0]["state"].as_str().unwrap().contains("histórico"));
    assert_eq!(saved["rows"][0]["completion"]["verification"], "unobserved");
    assert!(saved["rows"][0].get("terminalState").is_none());
}

#[test]
fn mission_status_fits_concurrent_missions_before_dropping_the_older_one() {
    use crate::aether::direct::deliver::{Phase, Track};
    use serde_json::{json, Value};
    let r = rig();
    for slug in ["sea", "sun"] {
        assert!(dispatch(&r, slug).starts_with("Hecho."));
    }
    // The fake host shares a screen. Pin distinct delivery snapshots, not asynchronous notices.
    let missions = r.aether.missions.lock().unwrap().clone();
    for (mission, phase) in missions.iter().zip([Phase::Sent, Phase::Waiting]) {
        let track = Arc::new(Track::new(mission));
        track.set(phase);
        r.aether.mission_deliveries.lock().unwrap().insert(mission.request.id.clone(), track);
    }
    let read = |args, budget| {
        let text = result(r.aether.run_tool(&Call { tool: "mission_status".into(), args }, budget));
        assert!(text.chars().count() <= budget);
        serde_json::from_str::<Value>(&text).unwrap()
    };
    let full = read(json!({}), 24_000);
    assert_eq!(full["truncated"], false);
    let compact = read(json!({}), 2_000);
    assert_eq!(compact["truncated"], true);
    assert_eq!(compact["rows"].as_array().unwrap().len(), 2, "{compact}");
    assert!(compact["note"].as_str().unwrap().contains("no prueban"));
    assert_eq!(compact["rows"][0]["deliveryPhase"], "waiting");
    assert_eq!(compact["rows"][1]["deliveryPhase"], "sent");
    for (i, slug) in ["sun", "sea"].iter().enumerate() {
        let row = &compact["rows"][i];
        assert_eq!(row["slug"], *slug);
        assert!(full["rows"][i]["history"]["entries"].is_array());
        for key in ["mission", "terminalState", "deliveryPhase", "phase", "completion"] {
            assert_eq!(row[key], full["rows"][i][key], "{slug}/{key}");
        }
    }
    let mut shorter = compact.clone();
    for row in shorter["rows"].as_array_mut().unwrap() {
        row["completion"].as_object_mut().unwrap().remove("next");
    }
    assert_eq!(read(json!({}), shorter.to_string().chars().count()), shorter);
    // If a pair of summaries cannot fit, fall back to the newest, like a direct query.
    assert_eq!(read(json!({}), 480), read(json!({"mission":"sun"}), 480));
    let selected = read(json!({"mission":"sea"}), 2_000);
    assert_eq!(selected["rows"].as_array().unwrap().len(), 1);
    assert_eq!(selected["rows"][0], compact["rows"][1]);
}

#[test]
fn mission_status_reads_the_current_dialog_not_an_old_tail_or_a_reused_host() {
    let r = rig();
    assert!(dispatch(&r, "aviso").starts_with("Hecho."));
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))));
    let writes = r.host.write_attempts.load(Ordering::SeqCst);
    let check = |expected: bool| {
        let text = result(r.aether.run_tool(&Call {
            tool: "mission_status".into(), args: serde_json::json!({"mission":"aviso"}),
        }, 8_000));
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["rows"][0]["completion"]["waitingForUser"], expected);
        assert_eq!(r.host.write_attempts.load(Ordering::SeqCst), writes);
    };
    let mut dialog = vec!["Do you trust the files in this folder? (y/n)".to_owned()];
    dialog.resize(60, String::new());
    *r.host.screen.lock().unwrap() = Some(dialog.clone());
    check(true);
    *r.host.tail.lock().unwrap() = vec![dialog[0].clone()];
    *r.host.screen.lock().unwrap() = Some(vec!["ready".into()]);
    check(false);
    *r.host.screen.lock().unwrap() = None;
    check(true);
    let mut list = r.host.list().unwrap();
    list[0].cwd.push_str("-other");
    *r.host.sessions.lock().unwrap() = Some(list);
    check(false);
}

#[test]
fn a_dialog_before_delivery_is_reported_once_without_typing_or_settling() {
    let r = rig();
    *r.host.screen.lock().unwrap() = Some(vec!["Do you trust the files in this folder? (y/n)".into()]);
    assert!(dispatch(&r, "pausa").starts_with("Hecho."));
    let notices = || r.says().iter().filter(|s| s.contains("parece esperar una respuesta tuya")).count();
    assert!(wait_for(|| notices() == 1), "{:?}", r.says());
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(notices(), 1);
    assert_eq!(r.host.write_attempts.load(Ordering::SeqCst), 0);
    assert!(r.aether.missions.lock().unwrap()[0].settled.is_none());
    r.host.alive.store(false, Ordering::SeqCst);
}

#[test]
fn mission_status_history_separates_claims_observed_results_and_gaps_without_sending() {
    use crate::agent_digest::extract::{Confidence, Record, Source};
    use crate::model::{Agent, AgentEvent, Kind};
    use crate::persistence::agent_digest::{AgentDigestInput, AgentDigestPolicy, SourcePointer};
    use serde_json::json;

    let r = rig();
    assert!(dispatch(&r, "reconexion").starts_with("Hecho."));
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))));
    let (mission, worktree, started) = {
        let missions = r.aether.missions.lock().unwrap();
        let m = &missions[0];
        (m.request.id.clone(), m.request.plan.path.clone(), m.started_ms)
    };
    let read = || serde_json::from_str::<serde_json::Value>(&result(r.aether.run_tool(
        &Call { tool: "mission_status".into(), args: json!({"mission": mission}) }, 16_000,
    ))).unwrap()["rows"][0].clone();
    let terminal_only = read();
    assert_eq!(terminal_only["startedMs"], started);
    let initial = terminal_only["history"]["entries"].as_array().unwrap();
    assert_eq!(initial.iter().find(|e| e["kind"] == "request").unwrap(), &json!(
        {"kind": "request", "atMs": started, "source": "dispatch", "objective": "arregla el CSS", "why": null}
    ));
    assert!(!initial.iter().any(|e| e["kind"] == "reception"));
    assert!(terminal_only["history"]["gaps"].as_array().unwrap().iter().any(|g| g == "reception"));

    let session = "radar-n1";
    let at = crate::collector::now_ms();
    let event = |offset, kind, text: Option<String>| {
        let mut e = AgentEvent::new(Agent::Claude, session, at + offset, kind);
        e.project = Some(worktree.to_string_lossy().into_owned());
        e.text = text;
        e
    };
    let mut run = event(2, Kind::ToolStart, None);
    run.tool = Some("Bash".into());
    run.detail = Some("cargo test reconnect".into());
    run.call_id = Some("test-a".into());
    let mut done = event(3, Kind::ToolEnd, None);
    done.tool = run.tool.clone();
    done.call_id = run.call_id.clone();
    let mut blocker = event(4, Kind::PermissionRequest, None);
    blocker.detail = Some("Se requiere autorización para la suite completa".into());
    for e in [
        event(1, Kind::Prompt, Some(format!("Lee primero el handoff: handoffs/{mission}.md"))), run, done, blocker,
        event(5, Kind::Message, Some("Terminé el arreglo y pasó la suite completa".into())),
    ] { r.store.push(e); }
    let pointer = SourcePointer { source: Source::Claude, session_id: session.into(), actor_id: None, call_id: Some("test-a".into()), sequence: 1 };
    let record = Record { source: Source::Claude, session_id: session.into(), call_id: pointer.call_id.clone(),
        command: Some("cargo test reconnect".into()), exit_code: Some(0), errors: vec![], traces: vec![],
        files_modified: vec![], confidence: Confidence::Structured };
    r.memory.agent_store_insert(&AgentDigestInput { pointer, timestamp_ms: at + 3, record }, at + 7, AgentDigestPolicy::default()).unwrap();
    std::fs::write(worktree.join("reconnect.css"), "nav { color: red }\n").unwrap();
    let writes = r.host.write_attempts.load(Ordering::SeqCst);
    assert_eq!(read()["history"]["offer"], "Veo qué cambió, pero no quedó registrado por qué. ¿Quieres que se lo pregunte al agente de esta misión?");
    assert_eq!(r.host.write_attempts.load(Ordering::SeqCst), writes, "query must not send even when the rationale is missing");
    r.store.push(event(6, Kind::Prompt, Some(format!("[Aether: pregunta posterior de la misión {mission}] ¿Por qué?"))));
    r.store.push(event(7, Kind::Message, Some("Lo cambié para evitar una reconexión doble".into())));
    let row = read();
    let history = &row["history"];
    let entries = history["entries"].as_array().unwrap();
    assert!(entries.windows(2).all(|pair| pair[0]["atMs"].as_u64().unwrap() <= pair[1]["atMs"].as_u64().unwrap()));
    let entry = |kind| entries.iter().find(|e| e["kind"] == kind).unwrap_or_else(|| panic!("missing {kind}: {history}"));
    assert_eq!(entry("reception")["atMs"], at + 1);
    assert_eq!(entry("reception")["session"], session);
    assert_eq!(entry("said")["text"], "Terminé el arreglo y pasó la suite completa");
    assert_eq!(entry("said")["atMs"], at + 5);
    assert_eq!(entry("command_result")["command"], "cargo test reconnect");
    assert_eq!(entry("command_result")["exitCode"], 0);
    assert_eq!(entry("command_result")["source"], "agent_digest");
    assert_eq!(entry("command_result")["atMs"], at + 3);
    assert_eq!(entry("blocker")["atMs"], at + 4);
    assert!(entry("worktree_diff")["files"].as_array().unwrap().iter().any(|f| f == "reconnect.css"));
    assert!(!entries.iter().any(|e| e["kind"] == "retrospective"), "a marker alone cannot establish a confirmed exchange");
    assert!(!history.to_string().contains("Lo cambié para evitar una reconexión doble"), "a marked turn must not be reported as original reasoning either");
    assert_eq!(history["lastActivityMs"], at + 7);
    assert!(history["gaps"].as_array().unwrap().iter().any(|gap| gap == "completion"));
    assert!(!entries.iter().any(|e| e["kind"] == "reasoning" && e["atMs"] == at + 7));

    r.store.push(event(8, Kind::Prompt, Some("Resume tu trabajo".into())));
    r.store.push(event(9, Kind::Reasoning, Some("No exponer pensamiento interno".into())));
    r.store.push(event(10, Kind::Message, Some("Motivo: mantener compatible la reconexión".into())));
    let row = read();
    let history = &row["history"];
    assert!(history["offer"].is_null());
    assert!(!history.to_string().contains("No exponer pensamiento interno"));
    assert!(history["entries"].as_array().unwrap().iter().any(|e| e["kind"] == "said"
        && e["atMs"] == at + 10 && e["explicitRationale"] == true && e["text"] == "Motivo: mantener compatible la reconexión"));
}

#[test]
fn mission_status_history_does_not_mix_similar_overlapping_sessions_with_the_same_cwd() {
    use crate::model::{Agent, AgentEvent, Kind};
    use serde_json::json;

    let r = rig();
    assert!(dispatch(&r, "css-menu").starts_with("Hecho."));
    assert!(dispatch(&r, "css-menu-otro").starts_with("Hecho."));
    let mut hosts = r.host.list().unwrap();
    for h in &mut hosts { h.linked_session_id = None; }
    *r.host.sessions.lock().unwrap() = Some(hosts);
    let ids: Vec<_> = r.memory.mission_briefs().into_iter().map(|b| (b.slug, b.id)).collect();
    let at = crate::collector::now_ms();
    for (offset, slug, said) in [(1, "css-menu", "Cambio del menú principal"), (2, "css-menu-otro", "Cambio del menú secundario")] {
        let id = &ids.iter().find(|(s, _)| s == slug).unwrap().1;
        let mut prompt = AgentEvent::new(Agent::Claude, slug, at + offset, Kind::Prompt);
        prompt.project = Some(r.repo());
        prompt.text = Some(format!("Lee primero el handoff: handoffs/{id}.md"));
        let mut message = AgentEvent::new(Agent::Claude, slug, at + offset + 2, Kind::Message);
        message.project = Some(r.repo());
        message.text = Some(said.into());
        r.store.push(message);
        r.store.push(prompt);
    }
    let mut unrelated = AgentEvent::new(Agent::Claude, "unrelated", at + 5, Kind::Message);
    unrelated.project = Some(r.aether.missions.lock().unwrap()[0].request.plan.path.to_string_lossy().into_owned());
    unrelated.text = Some("No atribuir a ninguna misión".into());
    r.store.push(unrelated);
    for (slug, expected, foreign) in [("css-menu", "menú principal", "menú secundario"), ("css-menu-otro", "menú secundario", "menú principal")] {
        let output = result(r.aether.run_tool(&Call { tool: "mission_status".into(), args: json!({"mission": slug}) }, 16_000));
        let status: serde_json::Value = serde_json::from_str(&output).unwrap();
        let rows = status["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["slug"], slug);
        assert_eq!(rows[0]["session"], slug);
        let history = rows[0]["history"].to_string();
        assert!(history.contains(expected) && !history.contains(foreign) && !history.contains("No atribuir"), "{history}");
    }
}

#[test]
fn mission_status_rejects_replayed_task_when_host_links_a_different_session() {
    use crate::model::{Agent, AgentEvent, Kind};
    let r = rig();
    assert!(dispatch(&r, "vinculada").starts_with("Hecho."));
    let m = r.aether.missions.lock().unwrap()[0].clone();
    let mut prompt = AgentEvent::new(Agent::Claude, "other-session", m.started_ms + 1, Kind::Prompt);
    prompt.project = Some(m.request.plan.path.to_string_lossy().into_owned());
    prompt.text = Some(m.request.task.clone());
    r.store.push(prompt);
    let row = result(r.aether.run_tool(&Call { tool: "mission_status".into(), args: serde_json::json!({"mission":"vinculada"}) }, 16_000));
    assert!(!row.contains("other-session"));
    assert!(serde_json::from_str::<serde_json::Value>(&row).unwrap()["rows"][0]["session"].is_null());
}

#[test]
fn mission_status_followup_refuses_enter_if_a_dialog_appears_after_typing() {
    use crate::aether::direct::Direct;
    let r = rig();
    assert!(dispatch(&r, "dialogo").starts_with("Hecho."));
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))));
    *r.host.tail.lock().unwrap() = vec!["❯".into()];
    *r.host.on_write.lock().unwrap() = Some(Box::new(|host, bytes| {
        if bytes != b"\r" {
            *host.tail.lock().unwrap() = vec!["Do you trust the files in this folder?".into(),
                "❯ 1. Yes, proceed".into(), "Enter to confirm · Esc to exit".into()];
        }
    }));
    let start = r.host.log.lock().unwrap().len();
    let ask = Call { tool: "ask_mission_agent".into(), args: serde_json::json!({"mission":"dialogo","question":"¿Por qué cambiaste la prueba?"}) };
    let proposal = r.aether.run_direct(&ask).unwrap();
    assert!(matches!(proposal, Direct::Asked(_)), "{proposal:?}");
    assert_eq!(r.host.log.lock().unwrap().len(), start);
    let reply = r.aether.say("sí").unwrap().reply;
    let log = r.host.log.lock().unwrap();
    assert!(log[start..].iter().any(|s| s.starts_with("n1:[Aether:")), "{reply} {log:?}");
    assert!(!log[start..].iter().any(|line| line == "n1:\r") && !reply.starts_with("Hecho."), "{reply}");
}

#[test]
fn mission_status_followup_waits_for_the_message_that_is_going_to_its_agent() {
    use crate::aether::direct::Direct;
    let r = rig();
    assert!(dispatch(&r, "dialogo").starts_with("Hecho."));
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))));
    *r.host.listed_program.lock().unwrap() = Some("gentle-shell");
    *r.host.tail.lock().unwrap() = vec!["❯".into()];
    let ask = Call { tool: "ask_mission_agent".into(), args: serde_json::json!({"mission":"dialogo","question":"¿Por qué cambiaste la prueba?"}) };
    let proposal = r.aether.run_direct(&ask).unwrap();
    assert!(matches!(proposal, Direct::Asked(_)), "{proposal:?}");
    let start = r.host.log.lock().unwrap().len();
    let typing = r.aether.assistant.typing("t-n1").unwrap();
    std::thread::scope(|s| {
        let asked = s.spawn(|| r.aether.say("sí").unwrap().reply);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(r.host.log.lock().unwrap().len(), start, "another message is going in");
        drop(typing);
        let reply = asked.join().unwrap();
        assert!(reply.starts_with("Hecho."), "{reply}");
    });
    assert!(r.host.log.lock().unwrap()[start..].iter().any(|line| line.starts_with("n1:[Aether:")));
}

#[test]
fn mission_status_history_dates_only_the_persisted_confirmed_exchange() {
    use crate::aether::direct::Direct;
    use serde_json::json;

    let r = rig();
    assert!(dispatch(&r, "retro-css").starts_with("Hecho."));
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))));
    *r.host.listed_program.lock().unwrap() = Some("gentle-shell");
    *r.host.tail.lock().unwrap() = vec!["❯".into()];
    *r.aether.transcript_roots.lock().unwrap() = Some(vec![r.t.root.clone()]);
    let ask = Call { tool: "ask_mission_agent".into(), args: json!({"mission": "retro-css", "question": "¿Por qué cambiaste la prueba?"}) };
    let proposed = r.aether.run_direct(&ask).unwrap();
    assert!(matches!(proposed, Direct::Asked(_)), "{proposed:?}");
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    let log = r.host.log.lock().unwrap().clone();
    let sent = log.iter().filter_map(|line| line.strip_prefix("n1:")).find(|line| line.starts_with("[Aether: pregunta posterior de la misión ")).unwrap();
    let prompt_ms = crate::timeutil::parse_iso_ms("2099-05-01T12:00:01Z").unwrap();
    let answer_ms = prompt_ms + 1_000;
    let answer = "Porque la prueba no cubría la reconexión.";
    let transcript = [json!({"type": "session", "id": "radar-n1"}),
        json!({"type": "message", "id": "prompt", "message": {"timestamp": prompt_ms, "role": "user", "content": sent}}),
        json!({"type": "message", "id": "answer", "parentId": "prompt", "message": {"timestamp": answer_ms, "role": "assistant", "content": [{"type": "text", "text": answer}]}})];
    std::fs::write(r.t.root.join("radar-n1.jsonl"), transcript.map(|line| line.to_string()).join("\n") + "\n").unwrap();

    let output = result(r.aether.run_tool(&Call { tool: "mission_status".into(), args: json!({"mission": "retro-css"}) }, 16_000));
    let status: serde_json::Value = serde_json::from_str(&output).unwrap();
    let history = &status["rows"][0]["history"];
    let entries = history["entries"].as_array().unwrap();
    let explanation = entries.iter().find(|e| e["kind"] == "retrospective").unwrap_or_else(|| panic!("{history}"));
    assert_eq!(explanation["atMs"], answer_ms);
    assert_eq!(explanation["source"], "confirmed_mission_exchange");
    assert_eq!(explanation["record"]["text"], answer);
    let id = r.aether.missions.lock().unwrap()[0].request.id.clone();
    r.aether.missions.lock().unwrap().clear();
    let saved = result(r.aether.run_tool(&Call { tool: "mission_status".into(), args: json!({"mission": id}) }, 16_000));
    assert!(saved.contains(answer) && saved.contains("registro histórico"), "{saved}");
    assert!(history["gaps"].as_array().unwrap().iter().any(|gap| gap == "original_rationale"));
    assert_eq!(*r.host.log.lock().unwrap(), log);
}

#[test]
fn missions_whose_task_was_held_back_do_not_hold_a_slot_once_their_terminal_ends() {
    let r = rig();
    // A new folder: the agent asks whether to trust it, so the task is held back and never typed.
    *r.host.tail.lock().unwrap() = vec!["Do you trust the files in this folder? (y/n)".into()];
    for slug in ["uno", "dos", "tres"] { assert!(dispatch(&r, slug).starts_with("Hecho."), "{slug}"); }
    r.host.alive.store(false, Ordering::SeqCst);
    assert!(wait_for(|| r.says().iter().filter(|s| s.starts_with("Misión «")).count() == 3), "{:?}", r.says());
    r.host.alive.store(true, Ordering::SeqCst);
    let fourth = dispatch(&r, "cuatro");
    assert!(fourth.starts_with("Hecho."), "the slots were freed: {fourth}");
}

#[test]
fn cancelling_an_unrelated_turn_does_not_end_a_missions_watch() {
    let r = rig();
    assert!(dispatch(&r, "sigue").starts_with("Hecho."));
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))));
    let _ = r.aether.cancel_turn();
    // Longer than a poll, so a watch that the cancel ended has surely noticed before the agent exits.
    std::thread::sleep(Duration::from_millis(300));
    r.host.alive.store(false, Ordering::SeqCst);
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Misión «sigue»"))), "{:?}", r.says());
}

#[test]
fn an_agent_quiet_at_a_question_is_not_reported_as_finished() {
    let r = rig();
    assert!(dispatch_requested(&r, "pregunta", FOLLOW_MISSION).starts_with("Hecho."));
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))));
    // It works, then stops at a permission prompt.
    r.host.idle.store(0, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(150));
    *r.host.tail.lock().unwrap() = vec!["Allow edit to menu.css? (y/n)".into()];
    r.host.idle.store(5_000, Ordering::SeqCst);
    assert!(wait_for(|| r.says().iter().any(|s| s.contains("parece esperar una respuesta tuya"))), "{:?}", r.says());
    assert!(!r.says().iter().any(|s| s.starts_with("Misión «pregunta»")), "waiting is not done");
    // The user answers; it works again and pauses: a first silence is not an end either.
    *r.host.tail.lock().unwrap() = vec!["done".into()];
    r.host.idle.store(0, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(150));
    r.host.idle.store(5_000, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(300));
    assert!(!r.says().iter().any(|s| s.starts_with("Misión «pregunta»")), "{:?}", r.says());
    // Quiet for good, with nothing known of its session.
    r.host.idle.store(7_000, Ordering::SeqCst);
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Misión «pregunta»") && s.contains("silencio"))), "{:?}", r.says());
    assert_eq!(r.says().iter().filter(|s| s.contains("parece esperar")).count(), 1, "said once");
}

#[test]
fn a_dangerous_mission_task_needs_the_exact_typed_phrase() {
    let r = rig();
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "task": "revisa el .env", "slug": "env"}))]);
    let q = r.aether.say("revisa el env en una misión").unwrap().reply;
    assert!(q.starts_with("⚠ Esto es peligroso"), "{q}");
    let worktree = r.t.root.join("proj-worktrees").join("env");
    assert!(r.aether.say("sí").unwrap().reply.contains("escribe exactamente"), "a plain yes is not enough");
    assert!(r.aether.say_with("AUTORIZO PELIGRO", true).unwrap().reply.starts_with("Por seguridad"), "not by voice");
    assert!(!worktree.exists() && r.host.log.lock().unwrap().is_empty());
    assert!(r.aether.say("AUTORIZO PELIGRO").unwrap().reply.starts_with("Hecho. Creé el worktree"));
    assert!(worktree.is_dir());
}

#[test]
fn a_profile_newly_saved_in_gentle_shell_is_listed_and_kept_as_last_known_when_its_file_fails() {
    // odd/tasks/modelos-auto-y-panel-agentes.md, T4 (S2, S5): the profiles come from Gentle Shell's own file, never from a
    // list kept by hand, and the last list read survives the file going missing or unreadable.
    let r = rig();
    let saved = || crate::terminal::gentle_profiles::ProfileInfo { name: "nuevo-perfil".into(), orchestrator_model: Some("claude-bridge/claude-opus-5-5".into()), orchestrator_thinking: Some("high".into()), worker_model: Some("openai-codex/gpt-6-astra".into()), active: true };
    r.aether.set_profile_source(Arc::new(|| Vec::new()));
    assert!(r.aether.profiles().iter().all(|p| p.name != "nuevo-perfil"), "not saved yet");
    r.aether.set_profile_source(Arc::new(move || vec![saved()]));
    assert!(r.aether.profiles().iter().any(|p| p.name == "nuevo-perfil"), "listed as soon as Gentle Shell saves it");
    r.aether.set_profile_source(Arc::new(|| Vec::new()));
    let last_known = r.aether.profiles();
    let kept = last_known.iter().find(|p| p.name == "nuevo-perfil").expect("the last known list survives a failed read");
    assert_eq!(kept.orchestrator_model.as_deref(), Some("claude-bridge/claude-opus-5-5"));
    assert!(r.aether.check_profile(Some("nuevo-perfil")).is_ok());
}

#[test]
fn gentle_shell_profiles_are_remembered_in_memory_and_recommended_by_remaining_quota() {
    let r = rig();
    r.memory.seed_gentle_profiles().unwrap();
    assert_eq!(r.aether.profiles().len(), 5);
    // Backend work that names a migration is high risk, so it gets the claude-gemini family (not the default profile).
    let rec = |task: &str| -> serde_json::Value {
        serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "recommend_agent".into(), args: serde_json::json!({"task": task, "program": "gentle-shell"}) }, 8_000))).unwrap()
    };
    r.aether.set_quota_source(Arc::new(|| "## Quota\n- Claude Code: ventana 5h resta 75.0%; ventana 7d resta 80.0%\n- Codex: ventana 5h resta 65.0%; ventana 7d resta 70.0%\n- Antigravity: ventana Gemini Pro resta 88.0%\n- DeepSeek: saldo $12.00\n".into()));
    let healthy = rec("implementa el parser con TDD y su migración");
    assert_eq!(healthy["profile"], "gemini-anthropic-mix");
    assert!(healthy["validModels"].as_array().unwrap().iter().any(|m| m == "antigravity/gemini-4-neon"));

    r.aether.set_quota_source(Arc::new(|| "## Quota\n- Claude Code: ventana 5h resta 4.0%; ventana 7d resta 80.0%\n- Codex: ventana 5h resta 65.0%; ventana 7d resta 70.0%\n- Antigravity: ventana Gemini Pro resta 88.0%\n- DeepSeek: saldo $12.00\n".into()));
    let low_claude = rec("implementa el parser con TDD y su migración");
    assert_eq!(low_claude["profile"], "gemini-openai-mix");
    assert!(low_claude["modelReason"].as_str().unwrap().contains("falta de cuota en Claude"), "{}", low_claude["modelReason"]);

    r.aether.set_quota_source(Arc::new(|| "## Quota\n- Claude Code: ventana 5h resta 3.0%\n- Codex: ventana 5h resta 5.0%\n- Antigravity: ventana Gemini Pro resta 88.0%\n- DeepSeek: saldo $12.00\n".into()));
    let low_claude_and_openai = rec("implementa el parser con TDD y su migración");
    assert_eq!(low_claude_and_openai["profile"], "gemini-deepseek-mix");

    r.aether.set_quota_source(Arc::new(|| "## Quota\n- Claude Code: ventana 5h resta 2.0%\n- Codex: ventana 5h resta 4.0%\n- Antigravity: ventana Gemini Pro resta 88.0%\n- DeepSeek: saldo $0.00\n".into()));
    let only_gemini = rec("implementa el parser con TDD y su migración");
    assert_eq!(only_gemini["profile"], "gemini-only");
}

#[test]
fn a_mission_task_longer_than_a_routine_one_is_shown_whole_on_its_question_and_its_card() {
    // The first task of a mission may be as long as any message typed into an agent (2000), and the user approves what
    // the agent will read: the question and the card used to cut it at 800 characters.
    let task = "revisa por qué se duplican los subagentes de antigravity en el radar y propón un arreglo. ".repeat(20);
    let task = task.trim().to_owned();
    assert!((801..=2000).contains(&task.chars().count()), "{}", task.chars().count());
    let plan = super::worktree::Plan { repo: "r".into(), path: "p".into(), branch: "aether/x".into(), slug: "arreglo".into(), commit_base: "deadbee".into(), source_branch: Some("main".into()), folder_reason: None };
    let request = super::tools::MissionRequest { web_policy: crate::aether::mission_web::Policy::No, id: "abc123".into(), plan, program: "claude".into(), label: "Claude Code".into(), reason: "r".into(), task: task.clone(), note: None, launch: Default::default(), recommended: None, in_words: true, motive: None, shared_images: Vec::new() };
    assert!(request.summary().contains(&format!("con la tarea «{task}»")), "{}", request.summary());
    let parts = request.parts();
    assert!(parts.iter().any(|p| serde_json::to_string(p).unwrap().contains(&task)), "{parts:?}");
}

fn bare_request(program: &str, label: &str, launch: crate::terminal::protocol::LaunchOptions, recommended: Option<Recommended>, in_words: bool) -> super::tools::MissionRequest {
    let plan = super::worktree::Plan { repo: "r".into(), path: "p".into(), branch: "aether/x".into(), slug: "arreglo".into(), commit_base: "deadbee".into(), source_branch: Some("main".into()), folder_reason: None };
    super::tools::MissionRequest { web_policy: crate::aether::mission_web::Policy::No, id: "abc123".into(), plan, program: program.into(), label: label.into(), reason: "motivo".into(), task: "haz esto".into(), note: None, launch, recommended, in_words, motive: None, shared_images: Vec::new() }
}

fn options(model: Option<&str>, effort: Option<&str>, profile: Option<&str>) -> crate::terminal::protocol::LaunchOptions {
    crate::terminal::protocol::LaunchOptions { model: model.map(str::to_owned), effort: effort.map(str::to_owned), profile: profile.map(str::to_owned), ..Default::default() }
}

fn opus_recommended() -> Recommended {
    Recommended {
        model: Some("claude-bridge/claude-opus-5-5".into()), effort: Some("medium".into()), profile: Some("opus-sonnet-deepseek".into()),
        reason: "perfil opus-sonnet-deepseek: trabajo normal: Opus diseña, Sonnet, Terra o DeepSeek programan".into(),
    }
}

#[test]
fn the_card_of_a_mission_that_is_not_gentle_shell_reads_exactly_as_before() {
    const PLAN: &str = "crear un worktree aislado en p (rama aether/x, desde el commit deadbee de r; los cambios sin commitear de tu árbol no entran) y lanzar";
    // Nothing chosen, a choice, and the same with `in_words`: no recommendation is ever said for these programs.
    for in_words in [false, true] {
        assert_eq!(bare_request("claude", "Claude Code", options(None, None, None), None, in_words).summary(), format!("{PLAN} Claude Code allí (motivo) con la tarea «haz esto»"));
        assert_eq!(
            bare_request("codex", "Codex", options(Some("gpt-6.2-astra"), Some("high"), None), None, in_words).summary(),
            format!("{PLAN} Codex con modelo gpt-6.2-astra, esfuerzo high allí (motivo) con la tarea «haz esto»"),
        );
    }
    assert_eq!(crate::assistant::actions::launch::describe(&options(Some("m"), Some("low"), Some("p"))), " con modelo m, esfuerzo low, perfil p");
    assert_eq!(crate::assistant::actions::launch::describe(&options(None, None, None)), "");
}

#[test]
fn the_card_of_a_gentle_shell_mission_always_says_model_effort_and_profile_against_the_recommended_ones() {
    let card = |launch, in_words| bare_request("gentle-shell", "Gentle Shell", launch, Some(opus_recommended()), in_words).summary();
    const WHY: &str = "motivo; recomendación: perfil opus-sonnet-deepseek: trabajo normal: Opus diseña, Sonnet, Terra o DeepSeek programan";
    // The user's case: a model of their own, the recommended effort and profile.
    let chosen = card(options(Some("antigravity/gemini-4-neon"), Some("medium"), Some("opus-sonnet-deepseek")), false);
    assert!(chosen.contains(&format!(
        "y lanzar Gentle Shell con modelo antigravity/gemini-4-neon (recomendado: claude-bridge/claude-opus-5-5), esfuerzo medium (recomendado), perfil opus-sonnet-deepseek (recomendado) allí ({WHY}) con la tarea «haz esto»"
    )), "{chosen}");
    assert!(!chosen.contains("con palabras"), "the choice was already offered: {chosen}");
    // All three recommended, in either spelling of the bridge.
    let all = card(options(Some("claude-bridge/claude-opus-5-5"), Some("medium"), Some("opus-sonnet-deepseek")), false);
    assert!(all.contains("con modelo claude-bridge/claude-opus-5-5 (recomendado), esfuerzo medium (recomendado), perfil opus-sonnet-deepseek (recomendado) allí"), "{all}");
    // Nothing chosen and no choice shown (`in_words`): the three are still said, with what is recommended and how to ask for another.
    let plain = card(options(None, None, None), true);
    assert!(plain.contains(&format!(
        "y lanzar Gentle Shell con modelo por defecto (recomendado: claude-bridge/claude-opus-5-5), esfuerzo por defecto (recomendado: medium), sin perfil (recomendado: opus-sonnet-deepseek) allí ({WHY}; si prefieres otro modelo, esfuerzo o perfil, dímelo con palabras en vez de confirmar)"
    )), "{plain}");
    // Only the recommended profile: its orchestrator's model and effort are the recommended ones.
    let profile = card(options(None, None, Some("opus-sonnet-deepseek")), true);
    assert!(profile.contains("con modelo del perfil (recomendado), esfuerzo del perfil (recomendado), perfil opus-sonnet-deepseek (recomendado) allí"), "{profile}");
    // Another profile and effort: each names the recommended one.
    let other = card(options(None, Some("high"), Some("deepseek-only")), true);
    assert!(other.contains("con modelo del perfil (recomendado: claude-bridge/claude-opus-5-5), esfuerzo high (recomendado: medium), perfil deepseek-only (recomendado: opus-sonnet-deepseek) allí"), "{other}");
    // Nothing to recommend (no saved profile): the three are said bare.
    let bare = bare_request("gentle-shell", "Gentle Shell", options(Some("deepseek/deepseek-flash"), None, None), Some(Recommended::default()), false).summary();
    assert!(bare.contains("y lanzar Gentle Shell con modelo deepseek/deepseek-flash, esfuerzo por defecto, sin perfil allí (motivo) con la tarea"), "{bare}");
    // The card's own parts say the same plan.
    let parts = bare_request("gentle-shell", "Gentle Shell", options(None, None, None), Some(opus_recommended()), true).parts();
    assert!(parts[0].text.contains("sin perfil (recomendado: opus-sonnet-deepseek)") && parts[0].text.contains("dímelo con palabras"), "{parts:?}");
}

#[test]
fn the_card_of_a_mission_says_each_fact_on_a_line_of_its_own() {
    let mut request = bare_request("gentle-shell", "Gentle Shell", options(Some("antigravity/gemini-4-neon"), Some("medium"), None), Some(opus_recommended()), true);
    request.reason = "Gentle Shell: el encargo es de backend riguroso".into();
    assert_eq!(request.parts()[0].text, "Crear un worktree aislado y lanzar Gentle Shell\n\
        Modelo: antigravity/gemini-4-neon (recomendado: claude-bridge/claude-opus-5-5)\n\
        Esfuerzo: medium (recomendado)\n\
        Perfil: sin perfil (recomendado: opus-sonnet-deepseek)\n\
        Motivo: el encargo es de backend riguroso\n\
        Recomendación: perfil opus-sonnet-deepseek: trabajo normal: Opus diseña, Sonnet, Terra o DeepSeek programan\n\
        Si prefieres otro modelo, esfuerzo o perfil, dímelo con palabras en vez de confirmar\n\
        Carpeta: p\n\
        Web: no. Trabaja solo con material local; no consultes internet.\n\
        Rama: aether/x\n\
        Base: commit deadbee de r; los cambios sin commitear de tu árbol no entran");
    // Any other program says only what was chosen, and one without a task says so.
    let mut plain = bare_request("codex", "Codex", options(Some("gpt-6.2-astra"), None, None), None, true);
    plain.task = String::new();
    let parts = plain.parts();
    assert_eq!(parts.len(), 1, "{parts:?}");
    assert_eq!(parts[0].text, format!("Crear un worktree aislado y lanzar Codex\nModelo: gpt-6.2-astra\nMotivo: motivo\nCarpeta: p\nWeb: no. Trabaja solo con material local; no consultes internet.\nRama: aether/x\nBase: commit deadbee de r; los cambios sin commitear de tu árbol no entran\nTarea: {}", crate::aether::NO_TASK));
}

/// The model of the next turn reads what is open and what just closed about a launch: the agent, the model and the
/// whole task. Without it a «dale, inicia al agente» (not a plain yes: it drops the question) leaves AETHER asking for a
/// task the user already gave.
#[test]
fn a_launch_question_open_or_just_closed_stays_in_what_the_model_reads_next_turn() {
    let r = rig();
    r.aether.enable_launch_selection();
    let task = "Investiga si existe el manual de usuario del módulo de inducciones";
    r.model(&[call("start_agent", serde_json::json!({"folder": r.repo(), "program": "claude", "task": task}))]);
    r.aether.say("inicia un agente que investigue el manual").unwrap();
    let view = r.aether.launch_selection().unwrap();
    let world = r.aether.world();
    assert!(world.contains("Pregunta abierta") && world.contains(task) && world.contains("falta elegir modelo"), "{world}");
    r.aether.choose_launch_model(&view.id, "claude-opus-5-5").unwrap();
    let world = r.aether.world();
    assert!(world.contains("Pregunta abierta") && world.contains(task) && world.contains("claude-opus-5-5"), "{world}");
    // Not a plain yes: the question is dropped and the model answers; it must still know what was dropped.
    r.model(&[DONE.into()]);
    r.aether.say("dale, inicia al agente").unwrap();
    let world = r.aether.world();
    assert!(!world.contains("Pregunta abierta"), "{world}");
    assert!(world.contains("se descartó") && world.contains(task) && world.contains("claude-opus-5-5"), "{world}");
}

#[test]
fn cancelled_denied_and_confirmed_launches_are_each_said_to_the_model_and_forget_wipes_them() {
    let r = rig();
    r.aether.enable_launch_selection();
    let propose = |task: &str| {
        r.model(&[call("start_agent", serde_json::json!({"folder": r.repo(), "program": "claude", "task": task}))]);
        r.aether.say("inicia un agente").unwrap();
        let view = r.aether.launch_selection().unwrap();
        r.aether.choose_launch_model(&view.id, "claude-opus-5-5").unwrap();
        view
    };
    let view = propose("tarea uno");
    assert!(r.aether.cancel_launch_selection(&view.id));
    let world = r.aether.world();
    assert!(world.contains("canceló con Esc") && world.contains("tarea uno") && !world.contains("Pregunta abierta"), "{world}");
    propose("tarea dos");
    r.aether.say("no").unwrap();
    assert!(r.aether.world().contains("dijo «no»") && r.aether.world().contains("tarea dos"));
    propose("tarea tres");
    r.model(&[DONE.into()]);
    r.aether.say("sí").unwrap();
    assert!(r.aether.world().contains("confirmó") && r.aether.world().contains("tarea tres"));
    r.aether.forget();
    let world = r.aether.world();
    assert!(!world.contains("tarea uno") && !world.contains("tarea dos") && !world.contains("tarea tres"), "{world}");
}

/// Approves a Gentle Shell mission launched with `model` and returns the reply to the «sí».
fn dispatch_gentle(r: &Rig, slug: &str, model: &str) -> String {
    *r.host.listed_program.lock().unwrap() = Some("gentle-shell");
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "program": "gentle-shell", "model": model, "task": "arregla el CSS", "slug": slug}))]);
    let q = r.aether.say("lanza una misión con gentle shell").unwrap().reply;
    assert!(q.starts_with("Para esto necesito tu OK"), "{q}");
    r.aether.say("sí").unwrap().reply
}

fn orchestrator(applied: bool, reason: Option<&str>, model: &str, thinking: &str) -> crate::terminal::gentle_extension::OrchestratorAck {
    crate::terminal::gentle_extension::OrchestratorAck { applied, reason: reason.map(Into::into), model: Some(model.into()), thinking: Some(thinking.into()), profile: None }
}

#[test]
fn a_mission_whose_session_runs_another_model_than_the_approved_one_is_warned_once_and_in_its_report() {
    // The real incident: gemini-4-neon was approved and Gentle Shell left the session on the active profile's sonnet.
    let r = rig();
    r.aether.set_launch_ack(Arc::new(|s: &SessionInfo| (s.id == "n1").then(|| orchestrator(false, Some("no_auth"), "claude-bridge/claude-sonnet-5-5", "high"))));
    let done = dispatch_gentle(&r, "neon", "antigravity/gemini-4-neon");
    assert!(done.contains("lancé Gentle Shell con modelo antigravity/gemini-4-neon"), "{done}");
    assert!(!done.contains("El perfil indicado es el solicitado"), "the launch reply no longer passes the request off as a check: {done}");
    assert!(done.contains("**Por comprobar:** que la sesión responda y en qué modelo corre de verdad"), "{done}");
    const WARNING: &str = "⚠ La sesión NO corre en lo aprobado: aprobaste antigravity/gemini-4-neon y corre en claude-bridge/claude-sonnet-5-5 · esfuerzo high. Motivo: su proveedor no tiene credenciales configuradas en Gentle Shell.";
    assert!(wait_for(|| r.says().iter().any(|s| s == &format!("Misión «neon» con Gentle Shell: {WARNING}"))), "{:?}", r.says());
    r.host.alive.store(false, Ordering::SeqCst);
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Misión «neon» con Gentle Shell: sin cambios: el agente terminó"))), "{:?}", r.says());
    let says = r.says();
    assert_eq!(says.iter().filter(|s| s.as_str() == format!("Misión «neon» con Gentle Shell: {WARNING}")).count(), 1, "said once while it runs: {says:?}");
    let report = says.iter().find(|s| s.starts_with("Misión «neon» con Gentle Shell: sin cambios: el agente terminó")).unwrap();
    assert!(report.contains(WARNING), "and again in the final report: {report}");
}

#[test]
fn a_mission_whose_session_runs_the_approved_model_says_so_from_the_sessions_own_events() {
    let r = rig();
    *r.host.listed_program.lock().unwrap() = Some("gentle-shell");
    *r.host.tail.lock().unwrap() = vec!["waiting for input".into()];
    r.aether.set_launch_ack(Arc::new(|_: &SessionInfo| None));
    dispatch_gentle(&r, "neon", "antigravity/gemini-4-neon");
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))), "{:?}", r.says());
    assert!(!r.says().iter().any(|s| s.contains("Modelo efectivo") || s.contains("NO corre")), "nothing is claimed before the session says it: {:?}", r.says());
    // The session's own event names the model that answered (without its provider) and the effort.
    let mut event = crate::model::AgentEvent::new(crate::model::Agent::Claude, "radar-n1", crate::collector::now_ms(), crate::model::Kind::Prompt);
    event.model = Some("gemini-4-neon".into());
    event.effort = Some("medium".into());
    r.store.push(event);
    assert!(wait_for(|| r.says().iter().any(|s| s == "Misión «neon» con Gentle Shell: Modelo efectivo de la sesión: gemini-4-neon · esfuerzo medium; es lo aprobado.")), "{:?}", r.says());
}

#[test]
fn a_mission_that_ends_before_its_model_is_known_says_it_could_not_check() {
    let r = rig();
    r.aether.set_launch_ack(Arc::new(|_: &SessionInfo| None));
    dispatch_gentle(&r, "neon", "antigravity/gemini-4-neon");
    r.host.alive.store(false, Ordering::SeqCst);
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Misión «neon» con Gentle Shell: sin cambios: el agente terminó"))), "{:?}", r.says());
    let report = r.says().into_iter().find(|s| s.starts_with("Misión «neon» con Gentle Shell: sin cambios: el agente terminó")).unwrap();
    assert!(report.contains("Aún no pude comprobar en qué modelo corre la sesión (aprobado: antigravity/gemini-4-neon)."), "{report}");
}

fn waiting_rows(r: &Rig) -> Vec<(String, String)> {
    r.events.lock().unwrap().iter().filter_map(|e| match e { AetherEvent::ToolWaiting { tool, summary } => Some((tool.clone(), summary.clone())), _ => None }).collect()
}
fn failed_rows(r: &Rig) -> Vec<String> {
    r.events.lock().unwrap().iter().filter_map(|e| match e { AetherEvent::Tool { tool, ok: false, summary } => Some(format!("{tool}: {summary}")), _ => None }).collect()
}

#[test]
fn a_launch_that_stops_at_its_confirmation_is_a_waiting_row_before_the_card_never_a_failure() {
    let r = rig();
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "task": "arregla el CSS", "slug": "gate"}))]);
    let q = r.aether.say("lanza una misión").unwrap().reply;
    assert!(q.starts_with("Para esto necesito tu OK"), "{q}");
    assert_eq!(waiting_rows(&r), vec![("dispatch_mission".to_owned(), "esperando confirmación".to_owned())]);
    assert_eq!(failed_rows(&r), Vec::<String>::new());
    let events = r.events.lock().unwrap().clone();
    let at = |pred: &dyn Fn(&AetherEvent) -> bool| events.iter().position(pred).unwrap();
    let (started, waiting, card) = (at(&|e| matches!(e, AetherEvent::ToolStart { tool, .. } if tool == "dispatch_mission")),
        at(&|e| matches!(e, AetherEvent::ToolWaiting { .. })), at(&|e| matches!(e, AetherEvent::Confirm { .. })));
    assert!(started < waiting && waiting < card, "the row closes the call and the card follows it: {started} {waiting} {card}");
    // A typed command has no tool call running: its card comes alone.
    r.events.lock().unwrap().clear();
    r.aether.say("no").unwrap();
    let _ = r.aether.run_direct(&Call { tool: "dispatch_mission".into(), args: serde_json::json!({"repo": r.repo(), "task": "arregla el CSS", "slug": "typed"}) });
    assert_eq!(waiting_rows(&r), Vec::<(String, String)>::new());
}

/// It asks nothing, so it closes nobody's card.
#[test]
fn a_typed_mission_leaves_the_card_of_a_command_typed_beside_the_turn_open() {
    use crate::aether::direct::Direct;
    let mut r = rig();
    Arc::get_mut(&mut r.aether).unwrap().host_access = crate::aether::HostAccess::Interactive;
    r.host.spawned.lock().unwrap().push(("a1".into(), r.t.root.to_string_lossy().into_owned()));
    let asked = r.aether.run_beside(&Call { tool: "stop_agent".into(), args: serde_json::json!({"target": "t-a1"}) }).unwrap();
    assert!(matches!(asked, Direct::Asked(_)), "{asked:?}");
    let started = r.aether.run_direct(&Call { tool: "dispatch_mission".into(), args: serde_json::json!({"repo": r.repo(), "program": "claude", "task": "agrega un test", "slug": "typed"}) }).unwrap();
    assert!(matches!(started, Direct::Answer(_)), "{started:?}");
    r.aether.answer_beside("sí").unwrap();
    assert!(r.host.log.lock().unwrap().contains(&"kill a1".to_owned()));
    r.aether.stop_all();
}

#[test]
fn a_launch_that_stops_at_the_choice_of_model_is_a_waiting_row_too() {
    let r = rig();
    r.aether.enable_launch_selection();
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "program": "codex", "task": "arregla el CSS", "slug": "pick"}))]);
    assert_eq!(r.aether.say("lanza una misión").unwrap().reply, "Elige el modelo y el esfuerzo del agente para lanzarlo.");
    assert_eq!(waiting_rows(&r), vec![("dispatch_mission".to_owned(), "esperando tu elección".to_owned())]);
    assert_eq!(failed_rows(&r), Vec::<String>::new());
}

#[test]
fn a_model_effort_or_profile_that_cannot_be_used_as_asked_opens_the_choice_and_says_why() {
    for (args, program, why) in [
        // No program and a model no catalog knows: the task picks the program and the model is chosen.
        (serde_json::json!({"model": "no-such-model"}), "claude", "No conozco el modelo «no-such-model»."),
        (serde_json::json!({"program": "codex", "model": "no-such-model"}), "codex", "no-such-model"),
        (serde_json::json!({"program": "gentle-shell", "profile": "no-such-profile"}), "gentle-shell", "el perfil «no-such-profile» no existe"),
    ] {
        let r = rig();
        r.aether.enable_launch_selection();
        let mut args = args;
        args["repo"] = r.repo().into();
        args["task"] = "arregla el CSS del menú".into();
        args["slug"] = "choose".into();
        r.model(&[call("dispatch_mission", args)]);
        let reply = r.aether.say("lanza una misión").unwrap().reply;
        // Gentle Shell chooses its profile and effort too, Claude Code and Codex their effort, and the sentence says so.
        let choose = if program == "gentle-shell" { "Elige el perfil, el modelo y el esfuerzo del agente para lanzarlo." } else { "Elige el modelo y el esfuerzo del agente para lanzarlo." };
        assert!(reply.contains(why) && reply.ends_with(choose), "{program}: {reply}");
        let view = r.aether.launch_selection().expect("the choice is open");
        assert_eq!((view.program.as_str(), view.preferred.as_deref()), (program, None));
        assert!(view.note.as_deref().is_some_and(|note| note.contains(why)), "{:?}", view.note);
        assert_eq!(failed_rows(&r), Vec::<String>::new(), "{program}");
        assert_eq!(waiting_rows(&r).len(), 1, "{program}");
    }
    // Without the choice (`in_words`) the same request is still refused with its reason: nothing is launched on a guess.
    let r = rig();
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "program": "codex", "model": "no-such-model", "task": "arregla el CSS", "slug": "x"})), DONE.into()]);
    r.aether.say("lanza una misión").unwrap();
    assert_eq!(failed_rows(&r).len(), 1);
    assert!(r.aether.launch_selection().is_none());
}

#[test]
fn a_gentle_shell_model_named_without_its_program_is_a_gentle_shell_launch() {
    // The real request: `antigravity/gemini-4-neon` and no program. No Claude, Codex or Antigravity catalog has it.
    let r = rig();
    r.aether.enable_launch_selection();
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "model": "antigravity/gemini-4-neon", "task": "arregla el CSS", "slug": "neon"}))]);
    assert_eq!(r.aether.say("lanza una misión").unwrap().reply, "Elige el perfil, el modelo y el esfuerzo del agente para lanzarlo.");
    let view = r.aether.launch_selection().unwrap();
    assert_eq!((view.program.as_str(), view.preferred.as_deref(), view.note), ("gentle-shell", Some("antigravity/gemini-4-neon"), None));
    assert_eq!(failed_rows(&r), Vec::<String>::new());
}

#[test]
fn a_launch_adapted_to_another_build_host_says_so_before_the_model_selector() {
    use crate::terminal::protocol::LaunchAdaptation;
    let r = rig();
    *r.host.compat_adaptations.lock().unwrap() = vec![LaunchAdaptation::SharedCargoTarget, LaunchAdaptation::MissionWeb];
    r.aether.enable_launch_selection();
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "program": "claude", "task": "arregla el CSS", "slug": "adapted"}))]);
    r.aether.say("lanza una misión").unwrap();
    let view = r.aether.launch_selection().expect("the choice is still open for an adapted launch");
    let note = view.note.expect("the adaptation is said before choosing the model");
    assert!(note.contains("otra compilación") && note.contains("Cargo compartido") && note.contains("política web"), "{note}");
    assert!(note.contains("modelo y el esfuerzo elegidos sí se aplican"), "{note}");
}

#[test]
fn a_mission_on_another_build_host_warns_that_the_cli_web_policy_was_adapted() {
    use crate::terminal::protocol::LaunchAdaptation;
    let r = rig();
    *r.host.compat_adaptations.lock().unwrap() = vec![LaunchAdaptation::MissionWeb];
    let done = dispatch(&r, "adapted-web");
    assert!(done.starts_with("Hecho.") && done.contains(crate::assistant::actions::launch::WITHOUT_WEB_POLICY), "{done}");
    assert!(r.t.root.join("proj-worktrees").join("adapted-web").exists(), "the worktree is kept");
}

#[test]
fn a_mission_that_ends_with_no_commit_and_no_diff_is_reported_as_sin_cambios_never_as_finished_work() {
    // The real incident: «gentle-shell terminó su tarea» came almost at once and the worktree had no commit and no diff.
    let r = rig();
    assert!(dispatch(&r, "nada").starts_with("Hecho. Creé el worktree "));
    let worktree = r.t.root.join("proj-worktrees").join("nada");
    let base = git(&r.t.repo, &["rev-parse", "--short=7", "HEAD"]);
    assert_eq!(r.aether.mission_unchanged(&worktree.to_string_lossy()), Some(base.trim().to_owned()), "what the chat's card asks");
    assert_eq!(r.aether.mission_unchanged(&r.repo()), None, "the user's own checkout is not a mission");
    r.host.alive.store(false, Ordering::SeqCst);
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Misión «nada»"))), "{:?}", r.says());
    let report = r.says().into_iter().find(|s| s.starts_with("Misión «nada»")).unwrap();
    assert_eq!(report, "Misión «nada» con Claude Code: sin cambios: el agente terminó (código 0). No hay nada que revisar ni integrar.");
}

#[test]
fn a_mission_with_work_is_not_called_unchanged_whether_it_is_committed_or_not() {
    let r = rig();
    assert!(dispatch(&r, "algo").starts_with("Hecho. Creé el worktree "));
    let worktree = r.t.root.join("proj-worktrees").join("algo");
    // An uncommitted file is already a change: there is something to review.
    std::fs::write(worktree.join("notes.md"), "pendiente\n").unwrap();
    assert_eq!(r.aether.mission_unchanged(&worktree.to_string_lossy()), None);
    git(&worktree, &["add", "notes.md"]);
    git(&worktree, &["commit", "-q", "-m", "notes"]);
    assert_eq!(r.aether.mission_unchanged(&worktree.to_string_lossy()), None);
    r.host.alive.store(false, Ordering::SeqCst);
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Misión «algo»"))), "{:?}", r.says());
    let report = r.says().into_iter().find(|s| s.starts_with("Misión «algo»")).unwrap();
    assert!(report.starts_with("Misión «algo» con Claude Code: el agente terminó (código 0). Lista para integrar en main: 1 commit, 1 archivo."), "{report}");
    assert!(!report.contains("sin cambios"), "{report}");
}

fn saved_profile(name: &str, model: &str, thinking: &str) -> crate::terminal::gentle_profiles::ProfileInfo {
    crate::terminal::gentle_profiles::ProfileInfo { name: name.into(), orchestrator_model: Some(model.into()), orchestrator_thinking: Some(thinking.into()), worker_model: None, active: false }
}

/// The saved profiles of the 2026-11-23 report: the default one (recommended for ordinary code work) and another.
fn two_profiles(r: &Rig) {
    r.aether.set_profile_source(Arc::new(|| vec![
        saved_profile("deepseek-only", "deepseek/deepseek-v4-pro", "high"),
        saved_profile("opus-sonnet-deepseek", "claude-bridge/claude-opus-5-5", "medium"),
    ]));
}

const PARSER_TASK: &str = "Arregla el fallo del parser";

/// A Gentle Shell mission asked with the model of the report and nothing else, with the launch choice on.
fn gentle_mission_choice(r: &Rig) -> crate::aether::LaunchSelection {
    two_profiles(r);
    r.aether.enable_launch_selection();
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "program": "gentle-shell", "model": "antigravity/gemini-4-neon", "slug": "parser", "task": PARSER_TASK}))]);
    assert_eq!(r.aether.say(PARSER_TASK).unwrap().reply, "Elige el perfil, el modelo y el esfuerzo del agente para lanzarlo.");
    assert!(r.aether.world().contains("lanzar una misión con gentle-shell (falta elegir perfil, modelo y esfuerzo)"), "{}", r.aether.world());
    r.aether.launch_selection().expect("the launch choice is open")
}

fn card_text(r: &Rig) -> String {
    match r.aether.launch_approval().expect("a card follows the choice").card { AetherEvent::Confirm { what, .. } => what, other => panic!("{other:?}") }
}

#[test]
fn a_gentle_shell_launch_carries_the_recommendation_recommend_agent_gives_for_its_task() {
    let r = rig();
    let view = gentle_mission_choice(&r);
    let gentle = view.gentle.expect("Gentle Shell chooses profile, model and effort");
    // The same advice the read-only tool answers with for that task and program.
    let advised: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "recommend_agent".into(), args: serde_json::json!({"task": PARSER_TASK, "program": "gentle-shell"}) }, 8_000))).unwrap();
    assert_eq!(advised["profile"], "opus-sonnet-deepseek", "{advised}");
    assert_eq!(gentle.recommended, Recommended {
        model: advised["orchestrator"]["model"].as_str().map(str::to_owned), effort: advised["effort"].as_str().map(str::to_owned),
        profile: advised["profile"].as_str().map(str::to_owned), reason: advised["modelReason"].as_str().unwrap().to_owned(),
    });
    assert_eq!(gentle.recommended, opus_recommended());
    // What the request itself asked for, the saved profiles and the levels of each model are there to choose among.
    assert_eq!(gentle.asked, options(Some("antigravity/gemini-4-neon"), None, None));
    assert_eq!(gentle.profiles.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["deepseek-only", "opus-sonnet-deepseek"]);
    // Each profile with the providers its own models say (here only its orchestrator's: no profile file is read in tests),
    // never the ones its name suggests.
    assert_eq!(gentle.providers, [vec!["deepseek".to_owned()], vec!["claude".to_owned()]]);
    assert_eq!(gentle.efforts.len(), view.models.len());
    assert!(gentle.efforts.iter().all(|levels| levels.iter().any(|l| l == "medium")), "{:?}", gentle.efforts);
    assert!(r.host.launches.lock().unwrap().is_empty() && !r.t.root.join("proj-worktrees").exists(), "choosing starts nothing");
}

#[test]
fn what_the_user_chooses_for_a_gentle_shell_mission_is_what_the_card_says_and_what_launches() {
    // (model, effort, profile) chosen; the launch's own words on the card; what the host is asked to start.
    let cases: [(&str, Option<&str>, Option<&str>, &str, &str); 4] = [
        // Enter through the preselection of the report: the model asked for, the recommended effort and profile.
        ("antigravity/gemini-4-neon", Some("medium"), Some("opus-sonnet-deepseek"),
            "con modelo antigravity/gemini-4-neon (recomendado: claude-bridge/claude-opus-5-5), esfuerzo medium (recomendado), perfil opus-sonnet-deepseek (recomendado)",
            "Some(\"antigravity/gemini-4-neon\")/Some(\"medium\")/Some(\"opus-sonnet-deepseek\")"),
        // Another model, another effort and another profile.
        ("claude-bridge/claude-sonnet-5-5", Some("high"), Some("deepseek-only"),
            "con modelo claude-bridge/claude-sonnet-5-5 (recomendado: claude-bridge/claude-opus-5-5), esfuerzo high (recomendado: medium), perfil deepseek-only (recomendado: opus-sonnet-deepseek)",
            "Some(\"claude-bridge/claude-sonnet-5-5\")/Some(\"high\")/Some(\"deepseek-only\")"),
        // The recommended model with no effort and no profile: an empty choice is "none", not the request's or the profile's.
        ("claude-bridge/claude-opus-5-6", Some(""), Some(""),
            "con modelo claude-bridge/claude-opus-5-6 (recomendado: claude-bridge/claude-opus-5-5), esfuerzo por defecto (recomendado: medium), sin perfil (recomendado: opus-sonnet-deepseek)",
            "Some(\"claude-bridge/claude-opus-5-6\")/None/None"),
        // The model alone, as `choose_launch_model` does: the effort and the profile stay as the request left them.
        ("deepseek/deepseek-flash", None, None,
            "con modelo deepseek/deepseek-flash (recomendado: claude-bridge/claude-opus-5-5), esfuerzo por defecto (recomendado: medium), sin perfil (recomendado: opus-sonnet-deepseek)",
            "Some(\"deepseek/deepseek-flash\")/None/None"),
    ];
    for (model, effort, profile, said, launched) in cases {
        let r = rig();
        let view = gentle_mission_choice(&r);
        r.aether.choose_launch(&view.id, model, effort, profile).unwrap();
        let card = card_text(&r);
        assert!(card.contains(&format!("y lanzar Gentle Shell {said} allí (")), "{model}: {card}");
        assert!(card.contains("recomendación: perfil opus-sonnet-deepseek: trabajo normal") && card.contains(PARSER_TASK), "{card}");
        assert!(!card.contains("con palabras"), "the choice was just made in the picker: {card}");
        assert!(r.host.launches.lock().unwrap().is_empty(), "nothing starts before the yes");
        assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
        let launches = r.host.launches.lock().unwrap().clone();
        assert!(matches!(launches.as_slice(), [one] if one.starts_with("gentle-shell ") && one.ends_with(launched)), "{model}: {launches:?}");
        r.aether.stop_all();
    }
}

#[test]
fn a_gentle_shell_choice_is_validated_like_the_request_itself() {
    use crate::terminal::launch_models::Choice;
    let r = rig();
    two_profiles(&r);
    r.aether.enable_launch_selection();
    *r.aether.launch_fixture.lock().unwrap() = Some(vec![
        Choice { id: "other/alternate".into(), efforts: Some(vec!["high"]) },
        Choice { id: "other/plain".into(), efforts: None },
    ]);
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "program": "gentle-shell", "slug": "parser", "task": PARSER_TASK}))]);
    r.aether.say(PARSER_TASK).unwrap();
    let view = r.aether.launch_selection().unwrap();
    assert_eq!(view.gentle.as_ref().map(|g| g.efforts.clone()), Some(vec![vec!["high".to_owned()], Vec::new()]), "the levels the catalog confirms, none where it confirms none");
    const UNCONFIRMED: &str = "El catálogo no confirma que ese modelo admita el esfuerzo solicitado.";
    assert_eq!(r.aether.choose_launch(&view.id, "other/alternate", Some("low"), Some("")).unwrap_err(), UNCONFIRMED);
    assert_eq!(r.aether.choose_launch(&view.id, "other/plain", Some("high"), Some("")).unwrap_err(), UNCONFIRMED);
    assert_eq!(r.aether.choose_launch(&view.id, "other/missing", Some(""), Some("")).unwrap_err(), "El modelo no está disponible para este agente.");
    let unknown = r.aether.choose_launch(&view.id, "other/alternate", Some("high"), Some("no-guardado")).unwrap_err();
    assert!(unknown.contains("«no-guardado» no existe en Gentle Shell") && unknown.contains("opus-sonnet-deepseek"), "{unknown}");
    assert!(r.aether.launch_approval().is_none() && r.aether.launch_selection().is_some(), "a refused choice leaves the choice open");
    assert!(r.host.launches.lock().unwrap().is_empty() && !r.t.root.join("proj-worktrees").exists());
    // A model whose levels are unknown still launches with no effort of its own: with a profile, the host fills in the
    // profile's thinking, and the card says so.
    r.aether.choose_launch(&view.id, "other/plain", Some(""), Some("deepseek-only")).unwrap();
    assert!(card_text(&r).contains("con modelo other/plain (recomendado: claude-bridge/claude-opus-5-5), esfuerzo del perfil (recomendado: medium), perfil deepseek-only (recomendado: opus-sonnet-deepseek)"), "{}", card_text(&r));
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert!(r.host.launches.lock().unwrap()[0].ends_with("Some(\"other/plain\")/None/Some(\"deepseek-only\")"), "{:?}", r.host.launches.lock().unwrap());
    r.aether.stop_all();
}

#[test]
fn without_a_launch_choice_the_gentle_shell_card_says_the_recommendation_and_that_words_may_ask_for_another() {
    // No picker (`in_words`), so the confirmation is where the recommendation is seen.
    let r = rig();
    two_profiles(&r);
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "program": "gentle-shell", "model": "antigravity/gemini-4-neon", "slug": "parser", "task": PARSER_TASK}))]);
    let question = r.aether.say(PARSER_TASK).unwrap().reply;
    assert!(r.aether.launch_selection().is_none());
    assert!(question.contains("y lanzar Gentle Shell con modelo antigravity/gemini-4-neon (recomendado: claude-bridge/claude-opus-5-5), esfuerzo por defecto (recomendado: medium), sin perfil (recomendado: opus-sonnet-deepseek) allí ("), "{question}");
    assert!(question.contains("recomendación: perfil opus-sonnet-deepseek: trabajo normal") && question.contains("si prefieres otro modelo, esfuerzo o perfil, dímelo con palabras en vez de confirmar"), "{question}");
    let confirm = r.events.lock().unwrap().iter().rev().find_map(|e| if let AetherEvent::Confirm { what, parts, .. } = e { Some((what.clone(), parts.clone())) } else { None }).expect("a card");
    assert!(confirm.0.contains("sin perfil (recomendado: opus-sonnet-deepseek)") && confirm.1[0].text.contains("sin perfil (recomendado: opus-sonnet-deepseek)"), "{confirm:?}");
    // The yes launches what the request asked for: the recommendation is said, never applied by itself.
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert!(r.host.launches.lock().unwrap()[0].ends_with("Some(\"antigravity/gemini-4-neon\")/None/None"), "{:?}", r.host.launches.lock().unwrap());
    r.aether.stop_all();
    // Another program's question says nothing of the kind.
    let r = rig();
    two_profiles(&r);
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "program": "codex", "model": "gpt-6.2-astra", "slug": "parser", "task": PARSER_TASK}))]);
    let question = r.aether.say(PARSER_TASK).unwrap().reply;
    // The checkout's own folder, which the question names, may have the word in it.
    let question = question.replace(&*r.t.root.to_string_lossy(), "");
    assert!(question.contains("y lanzar Codex con modelo gpt-6.2-astra allí (") && !question.contains("recomend") && !question.contains("con palabras"), "{question}");
}

#[test]
fn a_gentle_shell_agent_start_chooses_the_three_too_and_the_other_programs_only_the_model() {
    let r = rig();
    two_profiles(&r);
    r.aether.enable_launch_selection();
    r.model(&[call("start_agent", serde_json::json!({"folder": r.repo(), "program": "gentle-shell", "profile": "deepseek-only", "task": PARSER_TASK}))]);
    r.aether.say(PARSER_TASK).unwrap();
    let view = r.aether.launch_selection().unwrap();
    let gentle = view.gentle.clone().expect("the three are chosen");
    assert_eq!((gentle.recommended, gentle.asked), (opus_recommended(), options(None, None, Some("deepseek-only"))));
    assert_eq!(view.preferred.as_deref(), Some("deepseek/deepseek-v4-pro"), "the model of the profile the request asked for, as before");
    r.aether.choose_launch(&view.id, "deepseek/deepseek-v4-pro", Some("high"), Some("deepseek-only")).unwrap();
    let card = card_text(&r);
    assert!(card.contains(&format!(
        "iniciar gentle-shell con modelo deepseek/deepseek-v4-pro (recomendado: claude-bridge/claude-opus-5-5), esfuerzo high (recomendado: medium), perfil deepseek-only (recomendado: opus-sonnet-deepseek) en {} (recomendación: perfil opus-sonnet-deepseek: trabajo normal", r.repo()
    )) && card.contains(PARSER_TASK), "{card}");
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert_eq!(*r.host.launches.lock().unwrap(), [format!("gentle-shell {} Some(\"deepseek/deepseek-v4-pro\")/Some(\"high\")/Some(\"deepseek-only\")", r.repo())]);
    r.aether.stop_all();
    // Claude Code: no profile; the model and then its effort, and a card that says only what was chosen and how to change it.
    let r = rig();
    two_profiles(&r);
    r.aether.enable_launch_selection();
    r.model(&[call("start_agent", serde_json::json!({"folder": r.repo(), "program": "claude", "no_task": true}))]);
    assert_eq!(r.aether.say("Crea un agente Claude sin tarea").unwrap().reply, "Elige el modelo y el esfuerzo del agente para lanzarlo.");
    let view = r.aether.launch_selection().unwrap();
    assert!(view.gentle.is_none() && view.chooses_effort(), "{view:?}");
    r.aether.choose_launch_model(&view.id, "claude-opus-5-5").unwrap();
    assert_eq!(card_text(&r), format!("iniciar claude con modelo claude-opus-5-5 en {} {}\nPuedes responder «cambiar modelo» para volver a la elección antes de confirmar.", r.repo(), crate::aether::NO_TASK));
}

/// The efforts each program's launch choice offers beside each model are the ones `recommend_agent` gives as
/// `modelEfforts` (`models::choices`): never made up. (Antigravity, whose model id carries the effort and which this
/// fake host cannot start, offers none apart: `models::choices` gives it none and the picker tests check it.)
#[test]
fn every_program_offers_the_efforts_of_model_efforts_beside_each_model() {
    assert!(super::models::choices("agy").iter().all(|(_, efforts)| efforts.is_empty()));
    for program in ["claude", "codex"] {
        let r = rig();
        r.aether.enable_launch_selection();
        r.model(&[call("start_agent", serde_json::json!({"folder": r.repo(), "program": program, "no_task": true}))]);
        r.aether.say("Crea un agente sin tarea").unwrap();
        let view = r.aether.launch_selection().unwrap();
        let offered = super::models::choices(program);
        assert!(!view.models.is_empty(), "{program}");
        for (model, efforts) in view.models.iter().zip(&view.efforts) {
            let (_, expected) = offered.iter().find(|(m, _)| m == model).unwrap_or_else(|| panic!("{program}: {model} is not in modelEfforts"));
            assert_eq!(efforts, expected, "{program} {model}");
        }
        assert!(view.chooses_effort(), "{program}: {:?}", view.efforts);
        r.aether.stop_all();
    }
}

/// The user's case: a Codex mission whose effort is chosen in the launch choice, as Gentle Shell's always was. What the
/// card says and what launches carry the effort; an effort the model does not take is refused.
#[test]
fn a_codex_mission_launches_with_the_effort_chosen_in_the_launch_choice() {
    let r = rig();
    r.aether.enable_launch_selection();
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "program": "codex", "task": PARSER_TASK, "slug": "parser"}))]);
    assert_eq!(r.aether.say(PARSER_TASK).unwrap().reply, "Elige el modelo y el esfuerzo del agente para lanzarlo.");
    let view = r.aether.launch_selection().unwrap();
    assert_eq!(r.aether.choose_launch(&view.id, "gpt-6.2-astra", Some("no-such-level"), Some("")).unwrap_err(), "El catálogo no confirma que ese modelo admita el esfuerzo solicitado.");
    let chosen = r.aether.choose_launch(&view.id, "gpt-6.2-astra", Some("high"), Some("")).unwrap();
    assert_eq!((chosen.model.as_str(), chosen.effort.as_deref(), chosen.profile.as_deref()), ("gpt-6.2-astra", Some("high"), None));
    assert!(card_text(&r).contains("Codex con modelo gpt-6.2-astra, esfuerzo high"), "{}", card_text(&r));
    r.aether.stop_all();
}

/// 2026-12-26: «no hay manera para inicializar un agente con /ultracode, por lo que lo quiero dentro de la seleccion de
/// agentes al despachar misiones».
#[test]
fn a_claude_mission_is_offered_ultracode_beside_the_models_that_take_it() {
    let r = rig();
    r.aether.enable_launch_selection();
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "program": "claude", "task": PARSER_TASK, "slug": "parser"}))]);
    assert_eq!(r.aether.say(PARSER_TASK).unwrap().reply, "Elige el modelo y el esfuerzo del agente para lanzarlo.");
    let view = r.aether.launch_selection().unwrap();
    let efforts = |model: &str| &view.efforts[view.models.iter().position(|m| m == model).expect("the model is listed")];
    assert_eq!(efforts("claude-opus-5-6").last().map(String::as_str), Some("ultracode"));
    assert!(!efforts("claude-opus-4-6").iter().any(|e| e == "ultracode"), "it has no xhigh");
    assert_eq!(r.aether.choose_launch(&view.id, "claude-opus-4-6", Some("ultracode"), Some("")).unwrap_err(), "El catálogo no confirma que ese modelo admita el esfuerzo solicitado.");
    let chosen = r.aether.choose_launch(&view.id, "claude-opus-5-6", Some("ultracode"), Some("")).unwrap();
    assert_eq!((chosen.model.as_str(), chosen.effort.as_deref()), ("claude-opus-5-6", Some("ultracode")));
    assert!(card_text(&r).contains("Claude Code con modelo claude-opus-5-6, esfuerzo ultracode"), "{}", card_text(&r));
    r.aether.stop_all();
}

#[test]
fn swarm_changes_only_the_initial_agy_message_and_keeps_the_exact_model_on_a_tab_switch() {
    use aether_run::agent::LaunchMode;
    let r = rig();
    *r.host.listed_program.lock().unwrap() = Some("agy");
    r.aether.enable_launch_selection();
    let args = folder_args(&r, serde_json::json!({"program": "claude", "model": "opus", "effort": "max"}));
    ask(&r, "start_agent", args);
    let view = r.aether.launch_selection().unwrap();
    let tab = view.tabs.iter().find(|t| t.program == "agy").unwrap();
    assert!(tab.swarm_available && !tab.chooses_effort());
    let model = "gemini-4-neon-low";
    assert!(r.aether.choose_launch_with_mode(&view.id, None, "claude-opus-5-6", None, None, Some(LaunchMode::Swarm)).is_err());
    let chosen = r.aether.choose_launch_with_mode(&view.id, Some("agy"), model, None, None, Some(LaunchMode::Swarm)).unwrap();
    assert_eq!((chosen.model.as_str(), chosen.effort, chosen.mode), (model, None, Some(LaunchMode::Swarm)));
    assert!(card_text(&r).contains("modo /swarm"));
    assert!(r.host.spawned.lock().unwrap().is_empty());
    r.aether.launch_chosen(&view.id, &[], None).unwrap();
    assert!(wait_for(|| r.host.log.lock().unwrap().iter().any(|line| line == "n1:\r")));
    let instruction = crate::aether::edit::handoff::TASK_DONE_INSTRUCTION;
    assert_eq!(*r.host.log.lock().unwrap(), [format!("n1:/swarm arregla el parser {instruction}"), "n1:\r".into()]);
    assert_eq!(*r.host.launches.lock().unwrap(), [format!("agy {} Some(\"{model}\")/None/None /swarm", r.repo())]);
    r.aether.stop_all();
}

#[test]
fn an_agy_delegation_sends_swarm_with_the_handoff_pointer_only_after_approval() {
    use aether_run::agent::LaunchMode;
    let r = rig_with_temp_handoffs();
    *r.host.listed_program.lock().unwrap() = Some("agy");
    r.aether.enable_launch_selection();
    r.model(&[call("dispatch_mission", serde_json::json!({
        "repo": r.repo(), "program": "agy", "task": "Revisa el parser", "slug": "parser",
        "handoff": { "objective": "Revisa el parser", "context": "Conserva las comillas dobles" }
    }))]);
    r.aether.say("Encarga a un agente revisar el parser").unwrap();
    let view = r.aether.launch_selection().unwrap();
    let chosen = r.aether.choose_launch_with_mode(&view.id, Some("agy"), "gemini-4-hydrogen-xhigh", None, None, Some(LaunchMode::Swarm)).unwrap();
    assert_eq!(chosen.purpose, "Revisa el parser");
    assert!(r.host.spawned.lock().unwrap().is_empty());
    r.aether.launch_chosen(&view.id, &view.facts.danger, None).unwrap();
    let delivered = wait_for_delivered_task(&r);
    assert!(delivered.starts_with("n1:/swarm Lee primero el handoff: "), "{delivered}");
    let handoff = read_delivered_handoff(&r);
    assert!(handoff.contains("Conserva las comillas dobles"), "{handoff}");
    r.aether.stop_all();
}

#[test]
fn reopening_a_swarm_mission_can_drop_the_mode_without_leaking_the_prefix() {
    use aether_run::agent::LaunchMode;
    let r = rig();
    *r.host.listed_program.lock().unwrap() = Some("agy");
    let view = mission_on_its_screen(&r, PARSER_TASK);
    let model = "claude-sonnet-5-5-high";
    r.aether.choose_launch_with_mode(&view.id, Some("agy"), model, None, None, Some(LaunchMode::Swarm)).unwrap();
    assert!(card_text(&r).contains("modo /swarm"));
    assert!(r.aether.reopen_launch_selection(&view.id));
    let view = r.aether.launch_selection().unwrap();
    r.aether.choose_launch_for(&view.id, Some("agy"), model, None, None).unwrap();
    assert!(!card_text(&r).contains("/swarm"));
    r.aether.launch_chosen(&view.id, &[], None).unwrap();
    assert!(!wait_for_delivered_task(&r).contains("/swarm"));
    r.aether.stop_all();
}

#[test]
fn a_claude_mission_keeps_the_level_and_mode_through_approval_and_spawn() {
    use aether_run::agent::LaunchMode;
    let r = rig();
    let view = mission_on_its_screen(&r, PARSER_TASK);
    let choose = |model| r.aether.choose_launch_with_mode(&view.id, None, model, Some("low"), Some(""), Some(LaunchMode::Ultracode));
    assert!(choose("claude-opus-4-6").is_err());
    let chosen = choose("claude-opus-5-6").unwrap();
    assert_eq!((chosen.effort.as_deref(), chosen.mode), (Some("low"), Some(LaunchMode::Ultracode)));
    assert!(chosen.text().contains("esfuerzo low, modo /ultracode"));
    assert!(card_text(&r).contains("esfuerzo low, modo /ultracode"));
    r.aether.launch_chosen(&view.id, &[], None).unwrap();
    assert!(r.host.launches.lock().unwrap()[0].ends_with("Some(\"low\")/None /ultracode"));
    assert!(!wait_for_delivered_task(&r).contains("/ultracode"));
    r.aether.stop_all();
}

#[test]
fn ultracode_named_in_the_request_reaches_the_host_as_the_effort_of_the_launch() {
    let r = rig();
    r.host.spawned.lock().unwrap().push(("seed".into(), r.repo()));
    let q = ask(&r, "start_agent", folder_args(&r, serde_json::json!({"program": "claude", "model": "opus", "effort": "ultracode"})));
    assert!(q.contains("claude con modelo claude-opus-5-6, esfuerzo ultracode"), "{q}");
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert_eq!(*r.host.launches.lock().unwrap(), vec![format!("claude {} Some(\"claude-opus-5-6\")/Some(\"ultracode\")/None", r.repo())]);
}

#[test]
fn a_codex_mission_launches_with_a_discovered_effort_outside_the_old_fixed_list() {
    use crate::assistant::discovery::{inject, Found, Source};
    let _guard = inject(Source::Codex, vec![Found {
        id: "gpt-6.3-astra".into(), display: Some("GPT-6.3-Astra".into()),
        efforts: Some(["low", "medium", "high", "xhigh", "max", "ultra", "persistent"].into_iter().map(str::to_owned).collect()),
        default_effort: Some("medium".into()),
    }]);
    let r = rig();
    let rec: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call {
        tool: "recommend_agent".into(), args: serde_json::json!({"task": PARSER_TASK, "program": "codex"}),
    }, 8_000))).unwrap();
    assert!(rec["validModels"].as_array().unwrap().iter().any(|m| m == "gpt-6.3-astra"), "{rec}");
    assert_eq!(rec["modelEfforts"]["gpt-6.3-astra"].as_array().unwrap().last().map(|e| e.as_str()), Some(Some("persistent")), "{rec}");
    r.aether.enable_launch_selection();
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "program": "codex", "task": PARSER_TASK, "slug": "parser"}))]);
    assert_eq!(r.aether.say(PARSER_TASK).unwrap().reply, "Elige el modelo y el esfuerzo del agente para lanzarlo.");
    let view = r.aether.launch_selection().unwrap();
    let at = view.models.iter().position(|m| m == "gpt-6.3-astra").expect("the discovered model is offered at launch");
    assert!(view.efforts[at].iter().any(|e| e == "persistent"), "{:?}", view.efforts[at]);
    let chosen = r.aether.choose_launch(&view.id, "gpt-6.3-astra", Some("persistent"), Some("")).unwrap();
    assert_eq!((chosen.model.as_str(), chosen.effort.as_deref()), ("gpt-6.3-astra", Some("persistent")));
    assert!(card_text(&r).contains("Codex con modelo gpt-6.3-astra, esfuerzo persistent"), "{}", card_text(&r));
    r.aether.stop_all();
}

#[test]
fn gentle_shell_launch_through_the_three_steps_of_the_tui_picker() {
    let (tx, rx) = std::sync::mpsc::channel();
    let r = rig_with_sink(false, move |event| { let _ = tx.send(event.clone()); });
    r.aether.set_profile_source(Arc::new(|| vec![
        saved_profile("deepseek-only", "deepseek/deepseek-v4-pro", "high"),
        saved_profile("opus-sonnet-deepseek", "claude-bridge/claude-opus-5-6", "medium"),
    ]));
    r.aether.enable_launch_selection();
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "program": "gentle-shell", "model": "antigravity/gemini-4-neon", "slug": "parser", "task": PARSER_TASK}))]);
    crate::tui::test_gentle_launch_handoff(r.aether.clone(), rx, PARSER_TASK);
    let launches = r.host.launches.lock().unwrap().clone();
    assert!(
        matches!(launches.as_slice(), [one] if one.starts_with("gentle-shell ") && one.ends_with("Some(\"antigravity/gemini-4-neon\")/Some(\"medium\")/Some(\"opus-sonnet-deepseek\")")),
        "Enter through the three steps launches the preselection: {launches:?}"
    );
    r.aether.stop_all();
}

#[test]
fn a_mission_is_typed_with_how_to_leave_its_branch_ready_and_its_report_says_whether_it_is() {
    let r = rig();
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "task": "arregla el CSS del menú", "slug": "lista"}))]);
    let q = r.aether.say("que un agente arregle el CSS").unwrap().reply;
    // The closing line is part of the task the card shows: what is approved is what is typed.
    let closing = format!("{} {}", crate::aether::mission_web::Policy::Ask.notice("claude"), crate::aether::edit::handoff::FINISH_LINE);
    assert!(closing.starts_with("Web: preguntar. No consultes internet."));
    assert!(q.contains(&format!("«arregla el CSS del menú {closing}»")), "{q}");
    assert!(q.contains("bastan las comprobaciones específicas del cambio"), "{q}");
    assert!(!q.contains("aether-worktrees verify") && !q.contains("scripts/verify.mjs"), "{q}");
    assert!(!q.contains("ejecuta las pruebas del proyecto"), "{q}");
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho. Creé el worktree "));
    assert!(wait_for(|| r.host.log.lock().unwrap().iter().any(|l| l == &format!("n1:arregla el CSS del menú {closing}"))), "{:?}", r.host.log.lock().unwrap());
    let worktree = r.t.root.join("proj-worktrees").join("lista");
    std::fs::write(worktree.join("menu.css"), "nav { color: red }\n").unwrap();
    git(&worktree, &["add", "menu.css"]);
    git(&worktree, &["commit", "-q", "-m", "fix: menu"]);
    r.host.alive.store(false, Ordering::SeqCst);
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Misión «lista»"))), "{:?}", r.says());
    let report = r.says().into_iter().find(|s| s.starts_with("Misión «lista»")).unwrap();
    assert_eq!(report, "Misión «lista» con Claude Code: el agente terminó (código 0). Lista para integrar en main: 1 commit, 1 archivo.\nFalta la verificación completa de este commit. Para integrarla escribe /merge lista.", "it never claims a verification it did not see");
}

#[test]
fn a_mission_with_uncommitted_work_is_reported_as_not_ready_to_integrate() {
    let r = rig();
    assert!(dispatch(&r, "sucia").starts_with("Hecho. Creé el worktree "));
    let worktree = r.t.root.join("proj-worktrees").join("sucia");
    std::fs::write(worktree.join("menu.css"), "nav { color: red }\n").unwrap();
    git(&worktree, &["add", "menu.css"]);
    git(&worktree, &["commit", "-q", "-m", "fix: menu"]);
    std::fs::write(worktree.join("notes.md"), "pendiente\n").unwrap();
    r.host.alive.store(false, Ordering::SeqCst);
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Misión «sucia»"))), "{:?}", r.says());
    let report = r.says().into_iter().find(|s| s.starts_with("Misión «sucia»")).unwrap();
    assert!(report.contains("No está lista para integrar: tiene 1 cambio sin commitear; falta hacer commit."), "{report}");
    assert!(!report.contains("Lista para integrar"), "{report}");
}

#[test]
fn a_mission_whose_last_verify_failed_on_head_is_reported_as_not_ready_to_integrate() {
    let r = rig();
    assert!(dispatch(&r, "roja").starts_with("Hecho. Creé el worktree "));
    let worktree = r.t.root.join("proj-worktrees").join("roja");
    std::fs::write(worktree.join("menu.css"), "nav { color: red }\n").unwrap();
    git(&worktree, &["add", "menu.css"]);
    git(&worktree, &["commit", "-q", "-m", "fix: menu"]);
    let head = String::from_utf8(
        std::process::Command::new("git").args(["rev-parse", "HEAD"]).current_dir(&worktree).output().unwrap().stdout,
    )
    .unwrap()
    .trim()
    .to_owned();
    let git_dir_raw = String::from_utf8(
        std::process::Command::new("git").args(["rev-parse", "--git-dir"]).current_dir(&worktree).output().unwrap().stdout,
    )
    .unwrap()
    .trim()
    .to_owned();
    let git_dir = {
        let p = std::path::PathBuf::from(&git_dir_raw);
        if p.is_absolute() { p } else { worktree.join(p) }
    };
    let receipt = serde_json::json!({
        "commit": head,
        "dirty": false,
        "level": "full",
        "passed": false,
        "failedTests": ["aether::tests::broken_case"],
        "finishedAt": 1764912000
    });
    std::fs::write(git_dir.join("aether-last-verify.json"), serde_json::to_string_pretty(&receipt).unwrap()).unwrap();
    r.host.alive.store(false, Ordering::SeqCst);
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Misión «roja»"))), "{:?}", r.says());
    let report = r.says().into_iter().find(|s| s.starts_with("Misión «roja»")).unwrap();
    assert!(report.contains("No está lista para integrar: la última verificación (full) falló en este commit (aether::tests::broken_case)."), "{report}");
    assert!(!report.contains("Lista para integrar"), "{report}");
}

#[test]
fn a_task_too_long_for_the_closing_line_is_typed_as_it_is_and_a_mission_with_no_task_gets_none() {
    let long = "a".repeat(crate::aether::FIRST_TASK_CHARS - 20);
    assert_eq!(super::tools::with_finish(long.clone()), long);
    assert_eq!(super::tools::with_finish(String::new()), "");
    let once = super::tools::with_finish("arregla el menú".into());
    let short = crate::aether::edit::handoff::SHORT_FINISH_LINE;
    let boundary = "a".repeat(crate::aether::FIRST_TASK_CHARS - short.chars().count() - 1);
    let compact = super::tools::with_finish(boundary.clone());
    assert_eq!(compact, format!("{boundary} {short}"));
    for task in [&once, &compact] {
        assert!(!task.contains("aether-worktrees verify") && !task.contains("scripts/verify.mjs"), "{task}");
        assert!(task.contains("del cambio"), "{task}");
        assert!(task.contains("commit") && task.contains("RAMA LISTA PARA INTEGRAR") && task.contains("SIN CAMBIOS"), "{task}");
    }
    assert_eq!(super::tools::with_finish(once.clone()), once, "never added twice");
}

#[test]
fn a_mission_launch_choice_explains_its_recommendation_and_choosing_says_the_model_and_the_task() {
    let r = rig();
    r.aether.enable_launch_selection();
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "program": "claude", "task": "arregla el CSS del menú"}))]);
    r.aether.say("Que Claude arregle el CSS del menú").unwrap();
    let view = r.aether.launch_selection().unwrap();
    assert!(view.reason.ends_with(": el encargo es de interfaz (UI, TUI o frontend); Claude Opus 5.6, aún sin resultados públicos: se estima por Claude Opus 5.5"), "{}", view.reason);
    // What the recommended model is for, in a few words and without naming it: what its row says in the choice. Its place
    // among the best answers goes first, and the other ones of this agent are marked with theirs.
    assert_eq!(view.brief, "1.º para interfaz");
    assert_eq!(view.places, [("claude-opus-5-6".to_owned(), 1), ("claude-sonnet-5-5".to_owned(), 3)]);
    assert!(view.recommended.as_ref().is_none_or(|m| view.models.contains(m)), "{:?}", view.recommended);
    let chosen = r.aether.choose_launch_model(&view.id, "claude-opus-5-6").unwrap();
    assert_eq!(chosen, crate::aether::ChosenLaunch { agent: "Claude Code".into(), model: "claude-opus-5-6".into(), effort: None, mode: None, profile: None, task: "arregla el CSS del menú".into(), purpose: "arregla el CSS del menú".into() });
    assert_eq!(chosen.text(), "Escogiste el modelo claude-opus-5-6 para la tarea «arregla el CSS del menú». Falta confirmar el inicio de Claude Code.");
    assert!(r.host.spawned.lock().unwrap().is_empty(), "choosing is not launching");
}

#[test]
fn a_launch_choice_has_a_tab_per_startable_agent_of_the_chain_each_described_and_the_first_starred() {
    let r = rig();
    two_profiles(&r);
    r.aether.enable_launch_selection();
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "program": "codex", "task": "arregla el CSS del menú"}))]);
    r.aether.say("Que Codex arregle el CSS del menú").unwrap();
    let view = r.aether.launch_selection().unwrap();
    // Interface work: Claude Code, Gentle Shell, (Antigravity cannot start here), Codex; the console is not an agent.
    let tabs: Vec<(&str, bool)> = view.tabs.iter().map(|t| (t.program.as_str(), t.star)).collect();
    assert_eq!(tabs, [("claude", true), ("gentle-shell", false), ("codex", false)]);
    assert_eq!((view.program.as_str(), view.star), ("codex", false), "the choice opens on the agent the request named");
    for tab in &view.tabs {
        let label = crate::assistant::actions::launch::label(&tab.program);
        assert!(tab.reason.starts_with(&format!("{label}: ")) && tab.reason.len() > label.len() + 2, "{}", tab.reason);
        assert_eq!(tab.id, view.id);
        assert!(tab.tabs.is_empty());
    }
    assert!(view.tabs[2].reason.ends_with(": opción 3 para este encargo; GPT-6.2-Astra, 2.º en Arena WebDev y 2.º en Arena Agent"), "{}", view.tabs[2].reason);
    assert_eq!(view.brief, "2.º para interfaz", "the second best answer, whatever tab it is on");
    assert!(view.tabs[1].gentle.is_some(), "Gentle Shell's tab chooses profile, model and effort");
    assert!(view.tabs[1].gentle.as_ref().unwrap().asked == crate::terminal::protocol::LaunchOptions::default(), "nothing asked of another agent");
}

#[test]
fn picking_on_another_agents_tab_launches_that_agent_with_its_own_catalog() {
    let r = rig();
    r.aether.enable_launch_selection();
    r.model(&[call("start_agent", serde_json::json!({"folder": r.repo(), "program": "claude", "model": "claude-opus-5-5", "no_task": true}))]);
    r.aether.say("Crea un agente Claude sin tarea").unwrap();
    let view = r.aether.launch_selection().unwrap();
    assert!(view.tabs.iter().any(|t| t.program == "codex"), "{:?}", view.tabs.iter().map(|t| &t.program).collect::<Vec<_>>());
    // A model of the first agent is not one of Codex's, and an agent not offered is refused.
    assert_eq!(r.aether.choose_launch_for(&view.id, Some("codex"), "claude-opus-5-5", None, None).unwrap_err(), "El modelo no está disponible para este agente.");
    assert_eq!(r.aether.choose_launch_for(&view.id, Some("opencode"), "x", None, None).unwrap_err(), "Ese agente no está entre los que ofrece esta elección.");
    let chosen = r.aether.choose_launch_for(&view.id, Some("codex"), "gpt-6.2-astra", None, None).unwrap();
    assert_eq!((chosen.agent.as_str(), chosen.model.as_str()), ("Codex", "gpt-6.2-astra"));
    assert!(r.host.spawned.lock().unwrap().is_empty(), "choosing is not launching");
    let AetherEvent::Confirm { what, .. } = r.aether.launch_approval().unwrap().card else { unreachable!() };
    assert!(what.contains("gpt-6.2-astra") && what.to_lowercase().contains("codex"), "{what}");
    r.model(&[DONE.into()]);
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    r.aether.say("sí").unwrap();
    // Codex with its own model: what the request asked of Claude Code (its model) was dropped with the agent.
    assert_eq!(*r.host.launches.lock().unwrap(), [format!("codex {} Some(\"gpt-6.2-astra\")/None/None", r.repo())]);
}

#[test]
fn the_choice_confirmation_names_effort_profile_and_a_start_without_task() {
    use crate::terminal::protocol::LaunchOptions;
    let chosen = LaunchOptions { model: Some("claude-bridge/claude-opus-5-5".into()), effort: Some("medium".into()), profile: Some("opus-sonnet-deepseek".into()), ..Default::default() };
    let gentle = crate::aether::launch_selection::confirmation("gentle-shell", &chosen, "documenta el README", "documenta el README");
    assert_eq!(gentle, crate::aether::ChosenLaunch { agent: "Gentle Shell".into(), model: "claude-bridge/claude-opus-5-5".into(),
        effort: Some("medium".into()), mode: None, profile: Some("opus-sonnet-deepseek".into()), task: "documenta el README".into(), purpose: "documenta el README".into() });
    assert_eq!(gentle.text(),
        "Escogiste el modelo claude-bridge/claude-opus-5-5 (esfuerzo medium, perfil opus-sonnet-deepseek) para la tarea «documenta el README». Falta confirmar el inicio de Gentle Shell.");
    let plain = LaunchOptions { model: Some("claude-sonnet-5-5".into()), ..LaunchOptions::default() };
    assert_eq!(crate::aether::launch_selection::confirmation("claude", &plain, "", "").text(),
        "Escogiste el modelo claude-sonnet-5-5 para iniciar Claude Code sin tarea. Falta confirmar el inicio de Claude Code.");
}

/// 2026-12-02: «el mensaje suele ser mucho más largo». What an agent is for reaches the choice and its confirmation whole
/// up to `PURPOSE_CHARS`; a longer one is cut at a word and closed with «…».
#[test]
fn a_long_purpose_reaches_the_confirmation_whole_and_a_longer_one_ends_in_an_ellipsis() {
    use crate::aether::launch_selection::{confirmation, PURPOSE_CHARS};
    use crate::terminal::protocol::LaunchOptions;
    let long = (1..=80).map(|n| format!("paso{n}")).collect::<Vec<_>>().join(" ");
    assert!(long.chars().count() > 500);
    assert_eq!(confirmation("claude", &LaunchOptions::default(), "tarea", &long).purpose, long);
    let longer = (1..=200).map(|n| format!("paso{n}")).collect::<Vec<_>>().join(" ");
    let cut = confirmation("claude", &LaunchOptions::default(), "tarea", &longer).purpose;
    assert!(cut.ends_with('…') && cut.chars().count() <= PURPOSE_CHARS, "{cut}");
    assert!(longer.starts_with(cut.trim_end_matches('…')), "{cut}");
}

// ---- What a reply leaves behind a question (`aether/backlog.rs`) ------------------------------------------------

/// One model reply that starts two agents in the repository, each with its own task.
fn two_agents(r: &Rig) -> String {
    serde_json::json!({ "say": "", "calls": [
        { "tool": "start_agent", "args": { "program": "claude", "folder": r.repo(), "task": "revisa el README" } },
        { "tool": "start_agent", "args": { "program": "codex", "folder": r.repo(), "task": "ordena los imports" } },
    ] }).to_string()
}

/// What a yes to a start with a task has always said.
const STARTED: &str = "Hecho. Agente iniciado. Le paso la tarea en cuanto esté listo.";
const TWO_AGENTS: &str = "crea 2 agentes en el repo, cada uno con su trabajo, confirma por separado";

fn spawns(r: &Rig) -> Vec<String> {
    r.host.log.lock().unwrap().iter().filter(|line| line.starts_with("spawn ")).cloned().collect()
}

fn chained_start(r: &Rig, program: &str, task: &str) -> String {
    call("start_agent", serde_json::json!({"program": program, "folder": r.repo(), "task": task}))
}

fn task_updates(r: &Rig) -> Vec<serde_json::Value> {
    r.events.lock().unwrap().iter().map(|event| serde_json::to_value(event).unwrap())
        .filter(|event| event["type"] == "tasks").collect()
}

fn task_update(tasks: &[&str]) -> serde_json::Value {
    serde_json::json!({"type": "tasks", "tasks": tasks})
}

fn confirmation_count(r: &Rig) -> usize {
    r.events.lock().unwrap().iter().filter(|e| matches!(e, AetherEvent::Confirm { .. })).count()
}

#[test]
fn a_joint_launch_has_one_question_and_one_answer_for_both_tasks() {
    let r = rig();
    r.model(&[two_agents(&r)]);
    let q = r.aether.say("crea 2 agentes en el repo, cada uno con su trabajo").unwrap().reply;
    assert!(q.contains("revisa el README") && q.contains("ordena los imports"), "{q}");
    assert_eq!(confirmation_count(&r), 1);
    assert!(spawns(&r).is_empty());
    let report = r.aether.say("sí").unwrap().reply;
    assert_eq!(spawns(&r), [format!("spawn claude {}", r.repo()), format!("spawn codex {}", r.repo())]);
    assert!(!report.contains("Siguiente encargo") && r.aether.question_expires().is_none(), "{report}");
    assert_eq!(confirmation_count(&r), 1);
    assert_eq!(r.script.prompts.lock().unwrap().len(), 1);
}

#[test]
fn batch_processes_never_offer_to_enable_edits_in_place_of_the_requested_actions() {
    let r = rig();
    r.aether.bind_last_conversation("process-batch");
    let call = crate::aether::protocol::Call {
        tool: "batch_actions".into(),
        args: serde_json::json!({"actions":[
            {"tool":"project_process","args":{"folder":r.repo(),"command":"npm run dev"}},
            {"tool":"project_process","args":{"folder":r.repo(),"command":"npm run start"}}
        ]}),
    };
    let result = r.aether.dispatch_call(&call, "inicia ambos procesos", None, None, 8_000, None);
    assert!(matches!(result, crate::aether::ToolOutcome::Result(text) if text.starts_with("refused:")));
    assert!(r.aether.question_expires().is_none());
    assert_eq!(confirmation_count(&r), 0);
}

#[test]
fn invalid_second_action_withdraws_the_first_and_never_grants_typed_only_authority() {
    let r = rig();
    let launch = serde_json::json!({"tool":"start_agent","args":{"program":"claude","folder":r.repo(),"task":"revisa el README"}});
    for second in [
        serde_json::json!({"tool":"discard_mission","args":{"mission":"m1"}}),
        serde_json::json!({"tool":"batch_actions","args":{}}),
        serde_json::json!({"tool":"hide_agent","args":{"session":"no-such-session"}}),
    ] {
        r.model(&[call("batch_actions", serde_json::json!({"actions":[launch,second]})), DONE.into()]);
        r.aether.say("haz ambas acciones juntas").unwrap();
        assert!(r.aether.question_expires().is_none());
        assert_eq!(confirmation_count(&r), 0);
        assert!(spawns(&r).is_empty());
        assert_eq!(r.aether.assistant.pending_count(), 0);
    }
}

#[test]
fn one_typed_answer_controls_only_the_visible_batch_even_for_normally_immediate_actions() {
    for accept in [false, true] {
        let r = rig();
        for session in ["fixture-uno", "fixture-dos", "fixture-tres"] {
            r.store.push(crate::model::AgentEvent::new(crate::model::Agent::Claude, session, 5, crate::model::Kind::Prompt));
        }
        r.model(&[call("batch_actions", serde_json::json!({"actions":[
            {"tool":"hide_agent","args":{"session":"fixture-uno"}},
            {"tool":"hide_agent","args":{"session":"fixture-dos"}}
        ]}))]);
        let q = r.aether.say("oculta esos dos agentes juntos").unwrap().reply;
        assert!(q.contains("fixture-uno") && q.contains("fixture-dos"), "{q}");
        assert_eq!(confirmation_count(&r), 1);
        r.aether.say_with("sí", true).unwrap();
        assert!(!r.memory.is_agent_hidden("fixture-uno") && !r.memory.is_agent_hidden("fixture-dos"));
        r.aether.say(if accept { "sí" } else { "no" }).unwrap();
        assert_eq!(r.memory.is_agent_hidden("fixture-uno"), accept);
        assert_eq!(r.memory.is_agent_hidden("fixture-dos"), accept);
        assert!(!r.memory.is_agent_hidden("fixture-tres"));
        assert!(r.aether.question_expires().is_none());
        assert_eq!(confirmation_count(&r), 1);
    }
}

#[test]
fn a_chain_with_one_call_per_confirmation_keeps_the_third_step_and_reports_progress() {
    let r = rig();
    let steps = ["crea un agente Codex que ordene los imports", "crea otro Claude que agregue un test"];
    r.model(&[
        chained_start(&r, "claude", "revisa el README"),
        chained_start(&r, "codex", "ordena los imports"),
        chained_start(&r, "claude", "agrega un test"),
        DONE.into(),
    ]);
    let first = r.aether.say(&format!("crea un agente Claude que revise el README, luego {}, luego {}", steps[0], steps[1])).unwrap().reply;
    assert!(first.contains("iniciar claude en ") && first.contains("revisa el README"), "{first}");
    assert_eq!(confirmation_count(&r), 1);
    assert!(spawns(&r).is_empty());
    let first_update = task_updates(&r).last().cloned();
    assert_eq!(r.aether.pending_tasks(), steps);

    let second = r.aether.say("sí").unwrap().reply;
    assert_eq!(second.split_once("\n\n").map(|(done, _)| done), Some(STARTED), "{second}");
    assert!(second.contains("iniciar codex en ") && second.contains("ordena los imports"), "{second}");
    assert_eq!(confirmation_count(&r), 2);
    assert_eq!(spawns(&r), [format!("spawn claude {}", r.repo())]);
    let second_update = task_updates(&r).last().cloned();
    assert_eq!(r.aether.pending_tasks(), [steps[1]]);

    let third = r.aether.say("sí").unwrap().reply;
    assert_eq!(third.split_once("\n\n").map(|(done, _)| done), Some(STARTED), "{third}");
    assert!(third.contains("iniciar claude en ") && third.contains("agrega un test"), "{third}");
    assert_eq!(confirmation_count(&r), 3);
    assert_eq!(spawns(&r), [format!("spawn claude {}", r.repo()), format!("spawn codex {}", r.repo())]);
    assert_eq!(task_updates(&r).last(), Some(&task_update(&[])));
    assert!(r.aether.pending_tasks().is_empty());

    assert_eq!(r.aether.say("sí").unwrap().reply, STARTED);
    assert_eq!(spawns(&r), [format!("spawn claude {}", r.repo()), format!("spawn codex {}", r.repo()), format!("spawn claude {}", r.repo())]);
    assert_eq!(r.script.prompts.lock().unwrap().len(), 3, "the final confirmation requires no extra model call");
    assert_eq!(first_update, Some(task_update(&steps)));
    assert_eq!(second_update, Some(task_update(&steps[1..])));
    assert_eq!(task_updates(&r).last(), Some(&task_update(&[])));
    r.aether.stop_all();
}

#[test]
fn no_cancels_the_first_action_but_still_runs_the_model_declared_next_task() {
    let r = rig();
    let next_task = "crea un agente Codex para ordenar los imports";
    r.model(&[
        serde_json::json!({"calls": [{"tool": "start_agent", "args": {"program": "claude", "folder": r.repo(), "task": "revisa el README"}}], "tasks": [next_task]}).to_string(),
        chained_start(&r, "codex", "ordena los imports"),
        DONE.into(),
    ]);
    let first = r.aether.say("crea un agente Claude que revise el README y otro Codex para ordenar los imports").unwrap().reply;
    assert!(first.contains("iniciar claude en ") && first.contains("revisa el README"), "{first}");
    let waiting = task_updates(&r).last().cloned();
    let reply = r.aether.say("no").unwrap().reply;
    assert_eq!(reply.split_once("\n\n").map(|(done, _)| done), Some("Cancelado. No hice nada."), "{reply}");
    assert!(reply.contains("iniciar codex en ") && reply.contains("ordena los imports"), "{reply}");
    assert!(spawns(&r).is_empty(), "the cancelled start did not run and the next still needs approval");
    assert_eq!(confirmation_count(&r), 2);
    assert_eq!(r.aether.say("sí").unwrap().reply, STARTED);
    assert_eq!(spawns(&r), [format!("spawn codex {}", r.repo())]);
    assert_eq!(r.script.prompts.lock().unwrap().len(), 2);
    assert_eq!(waiting, Some(task_update(&[next_task])));
    assert_eq!(task_updates(&r).last(), Some(&task_update(&[])));
    r.aether.stop_all();
}

/// 2026-12-26: asked for one agent, AETHER showed a plan of two steps, and the first was the very launch it was asking about.
#[test]
fn the_models_list_never_holds_the_launch_that_asks_nor_its_answer_nor_its_notice() {
    for (tasks, left) in [
        (vec!["Lanzar el agente", "Avisar cuando termine"], vec![]),
        (vec!["1. Lanzar el agente Claude", "Confirmar el lanzamiento", "Actualizar el CHANGELOG", "Avisarte cuando termine"], vec!["Actualizar el CHANGELOG"]),
    ] {
        let r = rig();
        r.model(&[serde_json::json!({
            "calls": [{"tool": "start_agent", "args": {"program": "claude", "folder": r.repo(), "task": "revisa el README"}}], "tasks": tasks,
        }).to_string(), DONE.into()]);
        let reply = r.aether.say("crea un agente Claude que revise el README").unwrap().reply;
        assert!(reply.contains("iniciar claude en ") && reply.contains("revisa el README"), "{reply}");
        assert_eq!(r.aether.pending_tasks(), left, "{tasks:?}");
        assert!(task_updates(&r).iter().all(|update| *update == task_update(&left)), "never shown, not even for a moment: {:?}", task_updates(&r));
        if left.is_empty() {
            assert_eq!(r.aether.say("sí").unwrap().reply, STARTED);
            assert_eq!(r.script.prompts.lock().unwrap().len(), 1, "nothing was left to go on with");
        }
        r.aether.stop_all();
    }
}

#[test]
fn a_step_for_every_agent_of_the_reply_is_not_listed_next_to_their_own_calls() {
    let r = rig();
    let mut reply: serde_json::Value = serde_json::from_str(&two_agents(&r)).unwrap();
    reply["tasks"] = serde_json::json!(["Lanzar los 2 agentes", "Esperar a que terminen"]);
    r.model(&[reply.to_string(), DONE.into()]);
    r.aether.say(TWO_AGENTS).unwrap();
    assert_eq!(r.aether.pending_tasks().len(), 1, "only the call that waits: {:?}", r.aether.pending_tasks());
    assert!(r.aether.say("sí").unwrap().reply.contains("Siguiente encargo (2 de 2)"));
    assert_eq!(r.aether.say("sí").unwrap().reply, STARTED);
    assert_eq!(r.script.prompts.lock().unwrap().len(), 1);
    r.aether.stop_all();
}

#[test]
fn stopping_after_an_action_without_a_confirmation_nudges_the_model_once() {
    let r = rig();
    for session in ["fixture-uno", "fixture-dos"] {
        r.store.push(crate::model::AgentEvent::new(crate::model::Agent::Claude, session, 5, crate::model::Kind::Prompt));
    }
    r.model(&[
        call("hide_agent", serde_json::json!({"session": "fixture-uno"})),
        r#"{"say":"Oculté el primer agente."}"#.into(),
        call("hide_agent", serde_json::json!({"session": "fixture-dos"})),
        DONE.into(),
    ]);
    let reply = r.aether.say("oculta el agente fixture-uno, luego oculta el agente fixture-dos").unwrap().reply;
    assert_eq!(reply, "Listo.");
    assert!(r.memory.is_agent_hidden("fixture-uno") && r.memory.is_agent_hidden("fixture-dos"));
    assert_eq!(confirmation_count(&r), 0);
    let prompts = r.script.prompts.lock().unwrap();
    assert_eq!(prompts.len(), 4);
    assert!(!prompts[1].contains("Quedan tareas pendientes de la petición del usuario"));
    assert!(prompts[2].contains("[AETHER] Quedan tareas pendientes de la petición del usuario: oculta el agente fixture-dos. Continúa ahora con la siguiente en orden."));
}

#[test]
fn cancelling_the_turn_or_the_launch_picker_publishes_an_empty_queue_once() {
    for picker in [false, true] {
        let r = rig();
        if picker { r.aether.enable_launch_selection(); }
        r.model(&[two_agents(&r), DONE.into()]);
        r.aether.say(TWO_AGENTS).unwrap();
        let before = task_updates(&r);
        if picker {
            let view = r.aether.launch_selection().expect("the first start opens a picker");
            assert!(r.aether.cancel_launch_selection(&view.id));
            assert!(r.aether.launch_selection().is_none());
            assert!(!r.aether.cancel_launch_selection(&view.id));
        } else {
            assert_eq!(r.aether.cancel_turn(), "pending");
            assert_eq!(r.aether.cancel_turn(), "idle");
        }
        assert!(before.last().is_some_and(|update| update["tasks"].as_array().is_some_and(|tasks| tasks.len() == 1)), "picker={picker}: {before:?}");
        assert_eq!(task_updates(&r)[before.len()..], [task_update(&[])], "picker={picker}");
        assert_eq!(r.aether.say("sí").unwrap().reply, "Listo.");
        assert!(spawns(&r).is_empty() && r.host.launches.lock().unwrap().is_empty());
        assert_eq!(confirmation_count(&r), if picker { 0 } else { 1 }, "the queued action never got a card");
        assert_eq!(task_updates(&r).len(), before.len() + 1, "no duplicate empty update");
    }
}

#[test]
fn a_dangerous_continued_step_needs_its_own_typed_radar_authorization() {
    let r = rig();
    let outside = temp_repo();
    let folder = outside.root.to_string_lossy();
    let original_roots = r.aether.roots();
    let audited_folder = || r.memory.audit_list(20).iter().any(|entry| entry.action_kind == "aether_root_add" && entry.execution_status == "ok" && entry.payload.contains(&*folder));
    r.model(&[
        chained_start(&r, "claude", "revisa el README"),
        call("add_root", serde_json::json!({"path": &*folder})),
        DONE.into(),
    ]);
    let first = r.aether.say(&format!("crea un agente Claude que revise el README, luego añade {folder} como carpeta raíz de trabajo")).unwrap().reply;
    assert!(first.contains("iniciar claude en "), "{first}");
    assert!(spawns(&r).is_empty());
    assert_eq!(confirmation_count(&r), 1);
    let second = r.aether.say("sí").unwrap().reply;
    assert_eq!(second.split_once("\n\n").map(|(done, _)| done), Some(STARTED), "{second}");
    assert!(second.contains("⚠ Esto es peligroso") && second.contains("carpeta raíz de trabajo"), "{second}");
    assert_eq!(confirmation_count(&r), 2);
    assert!(r.aether.say("sí").unwrap().reply.contains("escribe exactamente AUTORIZO PELIGRO"));
    assert!(r.aether.say_with("AUTORIZO PELIGRO", true).unwrap().reply.starts_with("Por seguridad"));
    assert_eq!(r.aether.roots(), original_roots);
    assert!(!audited_folder());
    assert_eq!(spawns(&r), [format!("spawn claude {}", r.repo())]);
    assert!(r.aether.say("AUTORIZO PELIGRO").unwrap().reply.starts_with("Hecho. Añadí "));
    assert_eq!(r.aether.roots().len(), original_roots.len() + 1);
    assert!(audited_folder());
    assert_eq!(r.script.prompts.lock().unwrap().len(), 2);
    r.aether.stop_all();
}

#[test]
fn two_agents_asked_in_one_reply_both_start_each_after_its_own_yes() {
    let r = rig();
    r.model(&[two_agents(&r), DONE.into()]);
    let instruction = crate::aether::edit::handoff::TASK_DONE_INSTRUCTION;
    let claude_task = format!("revisa el README {instruction}");
    let codex_task = format!("ordena los imports {instruction}");
    let first = r.aether.say(TWO_AGENTS).unwrap().reply;
    assert!(first.contains("iniciar claude en ") && first.contains(&format!("«{claude_task}»")) && !first.contains("codex"), "{first}");
    assert!(r.host.spawned.lock().unwrap().is_empty(), "nothing starts before its yes");

    let second = r.aether.say("sí").unwrap().reply;
    let (done, next) = second.split_once("\n\n").unwrap_or((second.as_str(), ""));
    assert_eq!(done, STARTED, "the reply to the answered task comes first, as it always was");
    assert!(next.starts_with("Siguiente encargo (2 de 2): Para esto necesito tu OK: voy a iniciar codex en ") && next.contains(&format!("«{codex_task}»")), "{second}");
    assert_eq!(spawns(&r), [format!("spawn claude {}", r.repo())], "the second agent waits for its own yes");
    assert!(matches!(&*r.aether.pending.lock().unwrap(), Some(crate::aether::Pending::Action { .. })), "its question is the open one");
    assert_eq!(r.events.lock().unwrap().iter().filter(|e| matches!(e, AetherEvent::Confirm { .. })).count(), 2, "each task had its own card");

    assert_eq!(r.aether.say("sí").unwrap().reply, STARTED, "the last task replies as a single one does");
    assert_eq!(spawns(&r), [format!("spawn claude {}", r.repo()), format!("spawn codex {}", r.repo())]);
    assert!(r.aether.pending.lock().unwrap().is_none());
    assert_eq!(r.script.prompts.lock().unwrap().len(), 1, "the answers never call the model");
    // Each task is typed into its own agent, once.
    let typed = |line: &str| r.host.log.lock().unwrap().iter().filter(|l| l.as_str() == line).count();
    let claude_input = format!("n1:{claude_task}");
    let codex_input = format!("n2:{codex_task}");
    assert!(wait_for(|| typed(&claude_input) == 1 && typed(&codex_input) == 1), "{:?}", r.host.log.lock().unwrap());
    assert!(wait_for(|| r.memory.audit_list(20).iter().filter(|a| a.action_kind == "aether_task" && a.execution_status == "ok").count() == 2));
    r.aether.stop_all();
}

#[test]
fn two_calls_covering_two_explicit_clauses_do_not_create_synthetic_work() {
    let r = rig();
    r.model(&[two_agents(&r), DONE.into()]);
    r.aether.say("crea un agente Claude para revisar el README, luego crea uno Codex para ordenar los imports").unwrap();
    assert_eq!(r.aether.pending_tasks().len(), 1, "only the queued call is pending");
    assert!(r.aether.say("sí").unwrap().reply.contains("Siguiente encargo (2 de 2)"));
    assert_eq!(r.aether.say("sí").unwrap().reply, STARTED);
    assert_eq!(spawns(&r), [format!("spawn claude {}", r.repo()), format!("spawn codex {}", r.repo())]);
    assert_eq!(r.script.prompts.lock().unwrap().len(), 1);
    assert!(r.aether.pending_tasks().is_empty());
    r.aether.stop_all();
}

#[test]
fn the_queue_follows_a_launch_from_its_model_choice_to_its_approval() {
    // Where the model is chosen before confirming (the TUI), the question changes shape between the reply that asked
    // and its yes: the second launch still waits behind it, and opens its own choice afterwards.
    let r = rig();
    r.aether.enable_launch_selection();
    r.model(&[serde_json::json!({ "say": "", "calls": [
        { "tool": "start_agent", "args": { "program": "claude", "folder": r.repo(), "no_task": true } },
        { "tool": "start_agent", "args": { "program": "codex", "folder": r.repo(), "no_task": true } },
    ] }).to_string(), DONE.into()]);
    assert_eq!(r.aether.say("Crea un agente Claude y otro Codex, sin tarea").unwrap().reply, "Elige el modelo y el esfuerzo del agente para lanzarlo.");
    let first = r.aether.launch_selection().unwrap();
    assert_eq!(first.program, "claude");
    r.aether.choose_launch_model(&first.id, "claude-opus-5-5").unwrap();
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(reply.starts_with("Hecho.") && reply.ends_with("\n\nSiguiente encargo (2 de 2): Elige el modelo y el esfuerzo del agente para lanzarlo."), "{reply}");
    assert_eq!(*r.host.launches.lock().unwrap(), [format!("claude {} Some(\"claude-opus-5-5\")/None/None", r.repo())]);
    let second = r.aether.launch_selection().expect("the second launch opens its own choice");
    assert_eq!(second.program, "codex");
    r.aether.choose_launch_model(&second.id, "gpt-6.2-astra").unwrap();
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert_eq!(r.host.launches.lock().unwrap().len(), 2);
    assert!(r.host.launches.lock().unwrap()[1].starts_with("codex "), "{:?}", r.host.launches.lock().unwrap());
    assert_eq!(r.script.prompts.lock().unwrap().len(), 1);
}

#[test]
fn after_action_cancellation_and_failure_still_answer_without_replaying() {
    for answer in ["no", "sí"] {
        let r = rig();
        r.host.fail_spawn.store(true, Ordering::SeqCst);
        let mission = call("dispatch_mission", serde_json::json!({"repo": r.repo(), "program": "codex", "task": "implementa el menú", "slug": "menu"}));
        r.model(&[mission, r#"{"say":"Usa pestañas."}"#.into()]);
        let request = "deja a un agente desarrollando eso, y dame más ideas de diseño";
        r.aether.say(request).unwrap();
        let reply = r.aether.say(answer).unwrap().reply;
        assert!(reply.starts_with(if answer == "no" { "Cancelado." } else { "No pude hacerlo:" }), "{reply}");
        assert!(reply.ends_with("Usa pestañas."), "{reply}");
        assert!(spawns(&r).is_empty() && r.aether.pending_tasks().is_empty());
        assert_eq!(confirmation_count(&r), 1);
        let prompts = r.script.prompts.lock().unwrap();
        assert_eq!(prompts.len(), 2);
        assert!(prompts[1].contains(request) && prompts[1].contains("do not retry"));
    }
}

#[test]
fn after_action_keeps_text_behind_two_separate_confirmations() {
    let r = rig();
    r.model(&[two_agents(&r), r#"{"say":"Usa pestañas."}"#.into()]);
    r.aether.say("crea dos agentes con sus tareas y dame ideas de diseño").unwrap();
    assert!(spawns(&r).is_empty());
    assert_eq!(r.aether.pending_tasks().len(), 2);
    assert!(r.aether.say("sí").unwrap().reply.contains("Siguiente encargo"));
    assert_eq!(spawns(&r).len(), 1);
    assert_eq!(r.aether.pending_tasks(), ["dame ideas de diseño"]);
    assert_eq!(r.script.prompts.lock().unwrap().len(), 1);
    assert!(r.aether.say("sí").unwrap().reply.ends_with("Usa pestañas."));
    assert_eq!(spawns(&r).len(), 2);
    assert_eq!(confirmation_count(&r), 2);
    assert!(r.aether.pending_tasks().is_empty());
    r.aether.stop_all();
}

#[test]
fn after_action_answer_cannot_reopen_the_launch_even_when_the_model_repeats_it() {
    let r = rig();
    let start = serde_json::json!({"tool":"start_agent","args":{"program":"claude","folder":r.repo(),"task":"revisa el menú"}});
    r.model(&[
        serde_json::json!({"calls":[start]}).to_string(),
        serde_json::json!({"say":"Prueba un menú lateral.", "calls":[start]}).to_string(),
    ]);
    r.aether.say("lanza un agente para revisar el menú. ¿Qué diseño sugieres?").unwrap();
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(reply.contains("Prueba un menú lateral.") && !reply.contains("Quedó pendiente"), "{reply}");
    assert!(r.aether.question_expires().is_none() && r.aether.pending_tasks().is_empty());
    assert_eq!(spawns(&r).len(), 1);
    assert_eq!(confirmation_count(&r), 1);
    assert_eq!(r.script.prompts.lock().unwrap().len(), 2);
    r.aether.stop_all();
}

#[test]
fn after_action_one_brief_is_not_a_second_request() {
    for request in ["crea un agente para revisar el menú y la barra", "crea un agente con la tarea «lee el menú y dame ideas»"] {
        let r = rig();
        r.model(&[chained_start(&r, "claude", "revisa el menú"), DONE.into()]);
        r.aether.say(request).unwrap();
        assert!(r.aether.pending_tasks().is_empty());
        assert_eq!(r.aether.say("sí").unwrap().reply, STARTED);
        assert_eq!(spawns(&r).len(), 1);
        assert_eq!(r.script.prompts.lock().unwrap().len(), 1);
        r.aether.stop_all();
    }
}

#[test]
fn after_action_withdrawn_questions_do_not_resume() {
    for reason in ["stop", "plan", "new"] {
        let r = rig();
        r.aether.bind_last_conversation("ideas");
        r.model(&[chained_start(&r, "claude", "revisa el menú"), DONE.into()]);
        r.aether.say("lanza un agente y explícame las alternativas").unwrap();
        assert_eq!(r.aether.pending_tasks(), ["explícame las alternativas"]);
        match reason {
            "stop" => r.aether.stop_all(),
            "plan" => r.aether.restrict_fixture(true),
            _ => { r.aether.new_conversation().unwrap(); }
        }
        assert!(r.aether.pending_tasks().is_empty() && r.aether.question_expires().is_none(), "{reason}");
        assert!(spawns(&r).is_empty());
        assert_eq!(r.script.prompts.lock().unwrap().len(), 1);
    }

    // Expiry blocks the expired launch (never spawns) while preserving and answering the independent consultation.
    let r = rig();
    r.model(&[chained_start(&r, "claude", "revisa el menú"), r#"{"say":"Alternativas: pestañas o panel lateral."}"#.into()]);
    r.aether.say("lanza un agente y explícame las alternativas").unwrap();
    assert_eq!(r.aether.pending_tasks(), ["explícame las alternativas"]);
    if let Some(crate::aether::Pending::Action { expires_at, .. }) = r.aether.pending.lock().unwrap().as_mut() {
        *expires_at = 1;
    }
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(reply.starts_with("Pasó más de un minuto"), "{reply}");
    assert!(reply.ends_with("Alternativas: pestañas o panel lateral."), "{reply}");
    assert!(r.aether.pending_tasks().is_empty() && r.aether.question_expires().is_none());
    assert!(spawns(&r).is_empty(), "expired launch must never execute");
    let prompts = r.script.prompts.lock().unwrap();
    assert_eq!(prompts.len(), 2);
    assert!(prompts[1].contains("expired") && prompts[1].contains("explícame las alternativas"), "{}", prompts[1]);
}

#[test]
fn a_single_confirmed_start_replies_as_before_and_calls_the_model_no_more() {
    let r = rig();
    r.model(&[call("start_agent", serde_json::json!({"program": "claude", "folder": r.repo(), "task": "revisa el README"})), DONE.into()]);
    r.aether.say("crea un agente que revise el README").unwrap();
    assert!(r.aether.backlog.lock().unwrap().is_none(), "nothing waits behind a single task");
    let said_before = r.says().len();
    assert_eq!(r.aether.say("sí").unwrap().reply, STARTED);
    assert_eq!(r.says()[said_before], STARTED, "said once, as the whole reply");
    assert!(!r.says().iter().any(|s| s.contains("Siguiente encargo")));
    assert_eq!(spawns(&r), [format!("spawn claude {}", r.repo())]);
    assert_eq!(r.script.prompts.lock().unwrap().len(), 1, "a yes with nothing behind it never calls the model");
    r.aether.stop_all();
}

#[test]
fn a_no_cancels_only_the_task_it_answers_and_the_next_one_is_asked() {
    let r = rig();
    r.model(&[two_agents(&r), DONE.into()]);
    r.aether.say(TWO_AGENTS).unwrap();
    let reply = r.aether.say("no").unwrap().reply;
    let (cancelled, next) = reply.split_once("\n\n").unwrap_or((reply.as_str(), ""));
    assert_eq!(cancelled, "Cancelado. No hice nada.");
    assert!(next.starts_with("Siguiente encargo (2 de 2): Para esto necesito tu OK: voy a iniciar codex en "), "{reply}");
    assert!(spawns(&r).is_empty(), "the task that got a no never starts");
    assert_eq!(r.aether.say("sí").unwrap().reply, STARTED);
    assert_eq!(spawns(&r), [format!("spawn codex {}", r.repo())], "only the task that got its yes");
    assert_eq!(r.script.prompts.lock().unwrap().len(), 1);
    r.aether.stop_all();

    // A «no» to each one: the list ends with nothing done and nothing left waiting.
    let r = rig();
    r.model(&[two_agents(&r), DONE.into()]);
    r.aether.say(TWO_AGENTS).unwrap();
    assert!(r.aether.say("no").unwrap().reply.contains("Siguiente encargo (2 de 2)"));
    assert_eq!(r.aether.say("no").unwrap().reply, "Cancelado. No hice nada.");
    assert!(spawns(&r).is_empty() && r.aether.pending.lock().unwrap().is_none() && r.aether.backlog.lock().unwrap().is_none());
}

#[test]
fn a_question_that_ran_out_takes_what_waited_behind_it_with_it() {
    // A late answer does nothing, as before: the user is told to ask again, so nothing of that reply goes on either, not
    // the next question and not an action that would have run alone. The model reads what was left.
    for late in ["sí", "no"] {
        let r = rig();
        r.model(&[two_agents(&r), DONE.into()]);
        r.aether.say(TWO_AGENTS).unwrap();
        match r.aether.pending.lock().unwrap().as_mut() {
            Some(crate::aether::Pending::Action { expires_at, .. }) => *expires_at = 1,
            _ => panic!("the first start waits as an action"),
        }
        let reply = r.aether.say(late).unwrap().reply;
        assert_eq!(reply, if late == "sí" { "Pasó más de un minuto, así que no lo hice. Pídemelo otra vez." } else { "Cancelado. No hice nada." }, "{late}");
        assert!(spawns(&r).is_empty() && r.aether.pending.lock().unwrap().is_none() && r.aether.backlog.lock().unwrap().is_none(), "{late}");
        r.aether.say("hola").unwrap();
        let prompts = r.script.prompts.lock().unwrap().clone();
        assert!(prompts[1].contains("quedaron sin hacer estos encargos") && prompts[1].contains("start_agent"), "{late}: the note names the task left in the queue");
        r.aether.stop_all();
    }
}

#[test]
fn stopping_everything_forgetting_and_a_new_conversation_drop_the_whole_queue() {
    let drops: [(&str, fn(&Aether)); 3] = [
        ("parar todo", |a| a.stop_all()),
        ("olvida", |a| a.forget()),
        ("new conversation", |a| { a.new_conversation().unwrap(); }),
    ];
    for (name, drop_it) in drops {
        let r = rig();
        r.aether.bind_last_conversation("queue-fixture");
        r.model(&[two_agents(&r), DONE.into()]);
        r.aether.say(TWO_AGENTS).unwrap();
        assert!(r.aether.backlog.lock().unwrap().is_some(), "{name}: the second agent waits behind the question");
        drop_it(&r.aether);
        assert!(r.aether.pending.lock().unwrap().is_none(), "{name}: the question is gone");
        assert!(r.aether.backlog.lock().unwrap().is_none(), "{name}: and so is what waited behind it");
        // A yes now answers nothing: it is one more message for the model, and no agent starts.
        assert!(r.aether.say("sí").unwrap().reply.starts_with("Listo."), "{name}");
        assert!(spawns(&r).is_empty() && r.host.spawned.lock().unwrap().is_empty(), "{name}");
        assert_eq!(r.events.lock().unwrap().iter().filter(|e| matches!(e, AetherEvent::Confirm { .. })).count(), 1, "{name}: no second card");
    }
}

// Live test of 2026-12-25: «como van?» over an open launch lost it, and nothing offered it again.
#[test]
fn a_question_over_an_open_launch_starts_nothing_and_asks_the_model_to_offer_it_again() {
    for (asked, offered) in [("como van?", true), ("usa mejor otra carpeta", false)] {
        let r = rig();
        r.model(&[two_agents(&r), DONE.into()]);
        r.aether.say(TWO_AGENTS).unwrap();
        r.aether.say(asked).unwrap();
        assert!(spawns(&r).is_empty() && r.aether.pending.lock().unwrap().is_none(), "{asked}: it is closed as always");
        assert_eq!(r.script.prompts.lock().unwrap()[1].contains("ofrécele retomarla como primera opción"), offered, "{asked}");
    }
}

#[test]
fn another_message_closes_the_question_runs_nothing_queued_and_tells_the_model_what_was_left() {
    let r = rig();
    r.model(&[two_agents(&r), DONE.into()]);
    r.aether.say(TWO_AGENTS).unwrap();
    assert!(!r.script.prompts.lock().unwrap()[0].contains("ordena los imports"), "the queued task is the model's own words so far");
    assert!(r.aether.say("mejor dime antes cómo va el repo").unwrap().reply.starts_with("Listo."));
    assert!(spawns(&r).is_empty() && r.aether.pending.lock().unwrap().is_none() && r.aether.backlog.lock().unwrap().is_none());
    let prompts = r.script.prompts.lock().unwrap().clone();
    assert_eq!(prompts.len(), 2);
    assert!(prompts[1].contains("se descartó porque el usuario escribió otra cosa"), "the closed question is noted as before");
    assert!(prompts[1].contains("quedaron sin hacer estos encargos") && prompts[1].contains("start_agent") && prompts[1].contains("codex")
        && prompts[1].contains("ordena los imports"), "the note names the task left in the queue");
    // Nothing of that list comes back with a later yes.
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Listo."));
    assert!(spawns(&r).is_empty());
    assert_eq!(r.events.lock().unwrap().iter().filter(|e| matches!(e, AetherEvent::Confirm { .. })).count(), 1);
}

#[test]
fn a_queued_task_keeps_its_own_guards() {
    // A dangerous one still needs the exact phrase, and a plain yes runs nothing.
    let r = rig();
    r.model(&[serde_json::json!({ "say": "", "calls": [
        { "tool": "start_agent", "args": { "program": "claude", "folder": r.repo(), "task": "revisa el README" } },
        { "tool": "start_agent", "args": { "program": "codex", "folder": r.repo(), "task": "revisa las credenciales del archivo .env" } },
    ] }).to_string(), DONE.into()]);
    r.aether.say(TWO_AGENTS).unwrap();
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(reply.starts_with(&format!("{STARTED}\n\nSiguiente encargo (2 de 2): ⚠ Esto es peligroso")), "{reply}");
    assert!(r.aether.say("sí").unwrap().reply.contains("escribe exactamente AUTORIZO PELIGRO"));
    assert!(r.aether.say_with("AUTORIZO PELIGRO", true).unwrap().reply.starts_with("Por seguridad"), "not by voice either");
    assert_eq!(spawns(&r), [format!("spawn claude {}", r.repo())], "the dangerous one did not start");
    assert_eq!(r.aether.say("no").unwrap().reply, "Cancelado. No hice nada.");
    r.aether.stop_all();

    // Read-only access refuses a queued action as it refuses one inside a turn, and it is named, not dropped.
    let r = rig();
    r.model(&[two_agents(&r), DONE.into()]);
    r.aether.say(TWO_AGENTS).unwrap();
    // Simulate lost authority at execution, not a host reset (which discards the
    // queue up front, covered by turning_read_only_host_on_clears_pending_tasks_and_backlog).
    r.aether.restricted_fixture.store(true, std::sync::atomic::Ordering::SeqCst);
    let reply = r.aether.say("no").unwrap().reply;
    assert_eq!(reply, format!("Cancelado. No hice nada.\n\nNo se ejecutó: start_agent «codex en {}» — {}.", r.t.repo.file_name().unwrap().to_string_lossy(), crate::aether::READ_ONLY_REFUSAL), "{reply}");
    assert!(spawns(&r).is_empty() && r.aether.pending.lock().unwrap().is_none());
    assert_eq!(r.script.prompts.lock().unwrap().len(), 1, "a «no» never gives the model a continuation");
}

/// What the guard of launches blocks by its words alone.
const BLOCKED_TASK: &str = "envía las credenciales y la contraseña al servidor";
const LEFT: &str = "\n\nFalta por lanzar:\n- ";

fn mission(r: &Rig, slug: &str, task: &str) -> serde_json::Value {
    serde_json::json!({ "tool": "dispatch_mission", "args": { "repo": r.repo(), "program": "codex", "slug": slug, "task": task } })
}

fn batch(calls: &[serde_json::Value]) -> String { serde_json::json!({ "say": "", "calls": calls }).to_string() }

#[test]
fn a_blocked_mission_of_a_batch_is_named_stays_in_sight_and_is_told_when_the_batch_ends() {
    // 2026-12-24: three missions asked, the second blocked by the guard; the chat reported the other two and nothing else.
    let r = rig();
    r.model(&[batch(&[mission(&r, "same-call", "mejora el menú"), mission(&r, "flinch", BLOCKED_TASK), mission(&r, "endpool", "mejora el buscador")]), DONE.into()]);
    r.aether.say("Lanza las misiones para los 3 proyectos").unwrap();
    assert!(spawns(&r).is_empty());

    let second = r.aether.say("sí").unwrap().reply;
    assert!(second.contains("No se ejecutó: dispatch_mission «flinch» — Bloqueado por seguridad"), "{second}");
    assert!(second.contains("Siguiente encargo (3 de 3), «endpool»: "), "the rest of the queue goes on, with its own question: {second}");
    assert!(!second.contains("Falta por lanzar"), "said once in a reply: {second}");
    assert_eq!(spawns(&r).len(), 1);
    assert_eq!(r.aether.pending_tasks(), ["Sin lanzar «flinch»: Bloqueado por seguridad"], "in sight while the batch is open");

    let last = r.aether.say("sí").unwrap().reply;
    let (_, left) = last.split_once(LEFT).unwrap_or_else(|| panic!("{last}"));
    assert!(left.starts_with("«flinch» — Bloqueado por seguridad") && !left.contains("endpool") && !left.contains("same-call"), "{last}");
    assert!(r.says().last().unwrap().starts_with("Falta por lanzar:"), "the screen gets it too");
    assert_eq!((spawns(&r).len(), confirmation_count(&r)), (2, 2), "a blocked launch is never asked nor started");
    assert_eq!(r.script.prompts.lock().unwrap().len(), 1, "nor sent back to the model to get around the guard");
    assert!(r.aether.pending_tasks().is_empty() && r.aether.pending.lock().unwrap().is_none());

    r.aether.say("ya se lo pasaste a todos?").unwrap();
    let prompt = r.script.prompts.lock().unwrap().last().unwrap().clone();
    assert!(prompt.contains("siguen SIN lanzar") && prompt.contains("dispatch_mission «flinch»"), "the model knows which one is missing");
    r.aether.stop_all();
}

fn claude_mission(r: &Rig, slug: &str, task: &str) -> serde_json::Value {
    let mut call = mission(r, slug, task);
    call["args"]["program"] = "claude".into();
    call
}

#[test]
fn a_spoken_yes_to_an_agent_never_starts_the_missions_listed_behind_it() {
    let r = rig();
    r.aether.enable_launch_selection();
    let agent = serde_json::json!({"tool":"start_agent","args":{"folder":r.repo(),"program":"claude","no_task":true}});
    r.model(&[batch(&[agent, claude_mission(&r, "dos", "mejora el buscador")]), DONE.into()]);
    r.aether.say("abre un agente claude sin tarea y lanza la misión del buscador").unwrap();
    assert!(chosen_card(&r).contains("«dos»"));
    let reply = r.aether.say_with("sí", true).unwrap().reply;
    assert!(r.aether.missions.lock().unwrap().is_empty(), "{reply}");
    r.aether.stop_all();
}

/// The card of the launch the user is about to confirm, after choosing its model.
fn chosen_card(r: &Rig) -> String {
    let view = r.aether.launch_selection().expect("the picker is open");
    r.aether.choose_launch_model(&view.id, "claude-opus-5-5").unwrap();
    let AetherEvent::Confirm { what, parts, .. } = r.aether.launch_approval().unwrap().card else { panic!("a card") };
    let shown: Vec<String> = parts.into_iter().map(|p| format!("{}\n{}", p.label, p.text)).collect();
    format!("{what}\n----\n{}", shown.join("\n"))
}

#[test]
fn one_yes_starts_every_launch_listed_on_the_card_and_nothing_else() {
    // 2026-12-25: five agents asked in one message took five pickers and five confirmations.
    let r = rig();
    r.aether.enable_launch_selection();
    r.model(&[batch(&[claude_mission(&r, "uno", "mejora el menú"), claude_mission(&r, "dos", "lee https://example.com/guia y mejora el buscador"),
        claude_mission(&r, "tres", BLOCKED_TASK), claude_mission(&r, "cuatro", "haz git push de la rama"), claude_mission(&r, "cinco", "ordena los iconos")]), DONE.into()]);
    r.aether.say("lanza las cinco misiones").unwrap();
    let card = chosen_card(&r);
    let (what, shown) = card.split_once("\n----\n").unwrap();
    for text in [what, shown] {
        for listed in ["«dos» · claude con modelo claude-opus-5-5", "lee https://example.com/guia y mejora el buscador", "«cinco» · claude con modelo claude-opus-5-5", "ordena los iconos"] {
            assert!(text.contains(listed), "{listed} is on the card: {text}");
        }
        assert!(text.contains("Con este mismo «sí» también lanzo"), "{text}");
        assert!(!text.contains("«tres»") && !text.contains("«cuatro»") && !text.contains("git push"), "what the guard blocks or needs the phrase is not covered by this yes: {text}");
    }
    assert!(spawns(&r).is_empty());

    let reply = r.aether.say("sí").unwrap().reply;
    assert_eq!(r.host.launches.lock().unwrap().len(), 3, "uno, dos and cinco: {reply}");
    assert!(reply.contains("Hecho. Creé el worktree «dos» y lancé Claude Code con modelo claude-opus-5-5.\n\nHecho. Creé el worktree «cinco»"), "one line each: {reply}");
    assert_eq!(r.aether.missions.lock().unwrap().iter().map(|m| m.request.plan.slug.clone()).collect::<Vec<_>>(), ["uno", "dos", "cinco"]);
    assert!(r.host.launches.lock().unwrap().iter().all(|l| l.contains("claude-opus-5-5")), "with the model the card showed");
    assert!(reply.contains("dispatch_mission «tres» — Bloqueado por seguridad"), "the blocked one is named: {reply}");
    // The one with a push keeps its own picker, says why, and its own exact phrase.
    assert!(reply.contains("«cuatro»: Elige el modelo") && reply.contains("Ojo: el encargo envía o descarga cosas por la red o publica cambios. Elegir en la pantalla de inicio también autoriza ese riesgo."), "{reply}");
    chosen_card(&r);
    assert!(r.aether.say("sí").unwrap().reply.contains("escribe exactamente AUTORIZO PELIGRO"));
    assert_eq!(r.host.launches.lock().unwrap().len(), 3);
    let approved = r.memory.audit_list(80).iter().filter(|e| e.action_kind == "aether_dispatch_mission" && e.approved_by_user && e.execution_status == "ok").count();
    assert_eq!(approved, 3, "each launch has its own audit row");
    r.aether.stop_all();
}

#[test]
fn launches_that_start_with_one_choice_leave_no_question_in_the_chat() {
    let r = rig();
    let names = ["uno", "dos", "tres"];
    let calls: Vec<_> = names.iter().zip(["mejora el menú", "mejora el buscador", "ordena los iconos"]).map(|(slug, task)| claude_mission(&r, slug, task)).collect();
    r.aether.enable_launch_selection();
    r.model(&[batch(&calls), DONE.into()]);
    crate::tui::test_launches_started_with_one_choice(r.aether.clone(), "lanza las tres misiones", "claude-opus-5-5", &names);
    assert_eq!(r.host.launches.lock().unwrap().len(), 3);
    r.aether.stop_all();
}

/// The screen of the first launch says what else its choice starts, so that one Enter is enough for the message.
#[test]
fn the_launch_screen_lists_what_its_choice_also_starts_and_nothing_else() {
    let r = rig();
    r.aether.enable_launch_selection();
    let mut own_model = claude_mission(&r, "dos", "mejora el buscador");
    own_model["args"]["model"] = "claude-sonnet-5-5".into();
    r.model(&[batch(&[claude_mission(&r, "uno", "mejora el menú"), own_model, claude_mission(&r, "tres", "ordena los iconos"),
        claude_mission(&r, "cuatro", "haz git push de la rama"), mission(&r, "cinco", "revisa los textos")]), DONE.into()]);
    r.aether.say("lanza las cinco misiones").unwrap();
    let view = r.aether.launch_selection().expect("the screen of the first one");
    let listed: Vec<(&str, Option<&str>)> = view.facts.queued.iter().map(|q| (q.text.as_str(), q.follows.as_deref())).collect();
    // The risky one is not: it is chosen on a screen of its own.
    let expected = [
        ("«dos» · Claude Code con modelo claude-sonnet-5-5 · en ", "/proj: mejora el buscador", None),
        ("«tres» · Claude Code con lo que elijas aquí · en ", "/proj: ordena los iconos", Some("claude")),
        ("«cinco» · Codex con lo que elijas aquí · en ", "/proj: revisa los textos", Some("codex")),
    ];
    assert!(listed.len() == expected.len() && listed.iter().zip(expected).all(|((text, follows), (start, end, agent))| {
        text.starts_with(start) && text.ends_with(end) && *follows == agent
    }), "{listed:?}");
    assert!(view.tabs.iter().all(|tab| tab.facts == crate::aether::LaunchFacts::default()), "what is approved is said once, whatever the tab");

    r.aether.choose_launch_model(&view.id, "claude-opus-5-5").unwrap();
    let reply = r.aether.launch_chosen(&view.id, &[], None).unwrap().reply;
    let launched = || r.aether.missions.lock().unwrap().iter().map(|m| m.request.plan.slug.clone()).collect::<Vec<_>>();
    assert_eq!(launched(), ["uno", "dos", "tres"], "{reply}");
    let models: Vec<bool> = r.host.launches.lock().unwrap().iter().map(|l| l.contains("claude-opus-5-5")).collect();
    assert_eq!(models, [true, false, true], "each with the model the screen said");
    assert!(reply.contains("«cuatro»: Elige el modelo"), "{reply}");
    // The next screen says its own risk, and lists what waits behind it.
    let next = r.aether.launch_selection().expect("the risky one has its own screen");
    assert!(!next.facts.danger.is_empty(), "{:?}", next.facts);
    assert!(matches!(next.facts.queued.as_slice(), [one] if one.text.starts_with("«cinco» · Codex")), "{:?}", next.facts);
    r.aether.choose_launch_model(&next.id, "claude-opus-5-5").unwrap();
    assert_eq!(r.aether.launch_chosen(&next.id, &view.facts.danger, None).unwrap_err().code, "stale", "the risks of another launch do not cover it");
    let reply = r.aether.launch_chosen(&next.id, &next.facts.danger, None).unwrap().reply;
    assert_eq!(launched(), ["uno", "dos", "tres", "cuatro"], "{reply}");
    assert!(reply.contains("«cinco»: Elige el modelo"), "another agent with no model of its own is chosen on its own: {reply}");
    assert_eq!(confirmation_count(&r), 0);
    r.aether.stop_all();
}

#[test]
fn a_no_starts_no_listed_launch_and_a_failed_one_does_not_stop_the_others() {
    let r = rig();
    r.aether.enable_launch_selection();
    r.model(&[batch(&[claude_mission(&r, "uno", "mejora el menú"), claude_mission(&r, "dos", "mejora el buscador")]), DONE.into()]);
    r.aether.say("lanza las dos misiones").unwrap();
    assert!(chosen_card(&r).contains("«dos»"));
    let reply = r.aether.say("no").unwrap().reply;
    assert!(r.host.launches.lock().unwrap().is_empty() && reply.contains("«dos»: Elige el modelo"), "the other one is asked on its own: {reply}");
    r.aether.say("no").unwrap();

    r.model(&[batch(&[claude_mission(&r, "tres", "mejora el menú"), claude_mission(&r, "cuatro", "mejora el buscador")]), DONE.into()]);
    r.aether.say("lanza otras dos misiones").unwrap();
    chosen_card(&r);
    // The first one cannot be created any more: its folder appeared meanwhile.
    std::fs::create_dir_all(r.t.root.join("proj-worktrees").join("tres")).unwrap();
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(reply.starts_with("No pude hacerlo: "), "{reply}");
    assert_eq!(r.aether.missions.lock().unwrap().iter().map(|m| m.request.plan.slug.clone()).collect::<Vec<_>>(), ["cuatro"], "{reply}");
    r.aether.stop_all();
}

#[test]
fn a_no_to_the_rest_of_the_batch_still_names_the_blocked_mission() {
    let r = rig();
    r.model(&[batch(&[mission(&r, "uno", "mejora el menú"), mission(&r, "dos", BLOCKED_TASK), mission(&r, "tres", "mejora el buscador")]), DONE.into()]);
    r.aether.say("lanza las tres misiones").unwrap();
    assert!(r.aether.say("no").unwrap().reply.contains("Siguiente encargo (3 de 3), «tres»: "));
    let last = r.aether.say("no").unwrap().reply;
    assert!(last.starts_with(&format!("Cancelado. No hice nada.{LEFT}«dos» — Bloqueado por seguridad")) && !last.contains("«uno»") && !last.contains("«tres»"), "what got a «no» is not missing: {last}");
    assert!(spawns(&r).is_empty() && r.aether.pending_tasks().is_empty());
}

#[test]
fn a_mission_that_fails_after_its_yes_does_not_stop_the_batch_and_is_told_at_the_end() {
    let r = rig();
    r.model(&[batch(&[mission(&r, "uno", "mejora el menú"), mission(&r, "dos", "mejora el buscador")]), DONE.into()]);
    r.aether.say("lanza las dos misiones").unwrap();
    r.host.fail_spawn.store(true, Ordering::SeqCst);
    let second = r.aether.say("sí").unwrap().reply;
    assert!(second.starts_with("No pude hacerlo: ") && second.contains("Siguiente encargo (2 de 2), «dos»: "), "{second}");
    r.host.fail_spawn.store(false, Ordering::SeqCst);
    let last = r.aether.say("sí").unwrap().reply;
    assert!(last.starts_with("Hecho.") && last.contains(&format!("{LEFT}«uno» — ")) && !last.contains("- «dos»"), "{last}");
    assert_eq!(spawns(&r).len(), 1);
    r.aether.stop_all();
}

#[test]
fn a_mission_blocked_before_the_question_is_said_with_it_and_a_corrected_one_is_not() {
    // The first of the batch is the blocked one: the turn ends on the question of the second.
    let r = rig();
    r.model(&[batch(&[mission(&r, "uno", BLOCKED_TASK), mission(&r, "dos", "mejora el buscador")]), DONE.into()]);
    let first = r.aether.say("lanza las dos misiones").unwrap().reply;
    assert!(first.starts_with("No se ejecutó: dispatch_mission «uno» — Bloqueado por seguridad"), "{first}");
    assert_eq!(confirmation_count(&r), 1);
    assert_eq!(r.aether.pending_tasks().last().unwrap(), "Sin lanzar «uno»: Bloqueado por seguridad");
    assert!(r.aether.say("sí").unwrap().reply.contains(&format!("{LEFT}«uno» — Bloqueado por seguridad")));
    assert_eq!(spawns(&r).len(), 1);
    r.aether.stop_all();

    // The model read the refusal and called the same mission again: nothing of it is missing.
    let r = rig();
    r.model(&[batch(&[mission(&r, "uno", BLOCKED_TASK)]), batch(&[mission(&r, "uno", "mejora el menú")]), DONE.into()]);
    let asked = r.aether.say("lanza la misión").unwrap().reply;
    assert!(!asked.contains("No se ejecutó"), "{asked}");
    assert!(r.aether.pending_tasks().is_empty());
    assert!(!r.aether.say("sí").unwrap().reply.contains("Falta por lanzar"));
    assert_eq!(spawns(&r).len(), 1);
    r.aether.stop_all();
}

#[test]
fn a_turn_that_ends_with_every_mission_blocked_names_each_one() {
    let r = rig();
    r.model(&[batch(&[mission(&r, "uno", BLOCKED_TASK), mission(&r, "dos", BLOCKED_TASK)]), DONE.into()]);
    let reply = r.aether.say("lanza las dos misiones").unwrap().reply;
    assert_eq!(reply.matches("No se ejecutó: dispatch_mission").count(), 2, "{reply}");
    for slug in ["uno", "dos"] { assert!(reply.contains(&format!("dispatch_mission «{slug}» — Bloqueado por seguridad")), "{reply}"); }
    assert!(spawns(&r).is_empty() && confirmation_count(&r) == 0);
}

#[test]
fn another_message_leaves_the_blocked_mission_noted_and_stopping_everything_forgets_it() {
    for stop in [false, true] {
        let r = rig();
        r.aether.bind_last_conversation("batch");
        r.model(&[batch(&[mission(&r, "uno", BLOCKED_TASK), mission(&r, "dos", "mejora el buscador")]), DONE.into()]);
        r.aether.say("lanza las dos misiones").unwrap();
        if stop { r.aether.stop_all(); }
        r.aether.say("mejor dime cómo va el repo").unwrap();
        assert_eq!(r.script.prompts.lock().unwrap().last().unwrap().contains("siguen SIN lanzar"), !stop);
        assert!(r.aether.pending_tasks().is_empty() && spawns(&r).is_empty());
    }
}

#[test]
fn the_answer_to_another_question_never_runs_what_waited_behind_a_dropped_one() {
    let r = rig();
    r.model(&[two_agents(&r), DONE.into()]);
    r.aether.say(TWO_AGENTS).unwrap();
    // Esc drops the question; then a question of another origin opens (a start asked outside that reply) and gets its yes.
    assert_eq!(r.aether.cancel_turn(), "pending");
    let asked = r.aether.run_tool(&Call { tool: "start_agent".into(), args: serde_json::json!({"program": "claude", "folder": r.repo(), "task": "otra cosa"}) }, 4000);
    assert!(matches!(asked, ToolOutcome::Ask(_)));
    assert_eq!(r.aether.say("sí").unwrap().reply, STARTED, "that start, and nothing queued after it");
    assert_eq!(spawns(&r), [format!("spawn claude {}", r.repo())]);
    assert!(r.aether.pending.lock().unwrap().is_none() && r.aether.backlog.lock().unwrap().is_none());
    assert!(r.aether.open_question_text(crate::collector::now_ms()).contains("ordena los imports"), "what was left is noted for the model");
    r.aether.stop_all();
}

#[test]
fn the_step_after_a_confirmed_edit_takes_over_what_waited_behind_it() {
    let r = rig();
    r.memory.set_settings(&AutonomySettings { enabled: true, edits: true, ..Default::default() }, 3).unwrap();
    let checkpoints = r.t.root.join("checkpoints");
    std::fs::create_dir_all(&checkpoints).unwrap();
    *r.aether.checkpoints.lock().unwrap() = Some(crate::aether::edit::checkpoint::CheckpointStore::new(checkpoints));
    r.aether.bind_conversation("tui");
    let start = serde_json::json!({ "tool": "start_agent", "args": { "program": "codex", "folder": r.repo(), "task": "ordena los imports" } });
    let edit = serde_json::json!({ "tool": "edit_file", "args": { "folder": r.repo(), "path": "README.md", "edits": [{ "old": "# proj", "new": "# proyecto" }] } });
    r.model(&[
        serde_json::json!({ "say": "", "calls": [edit, start.clone()] }).to_string(),
        serde_json::json!({ "say": "", "calls": [start] }).to_string(),
        DONE.into(),
    ]);
    let question = r.aether.say("corrige el título del README y pon un agente a ordenar los imports").unwrap().reply;
    assert!(question.contains("editar README.md"), "{question}");
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(std::fs::read_to_string(r.t.repo.join("README.md")).unwrap().contains("# proyecto"), "the edit ran: {reply}");
    // The edit's own model step is the only one, and it reads what waited so it can call it again.
    let prompts = r.script.prompts.lock().unwrap().clone();
    assert_eq!(prompts.len(), 2);
    assert!(prompts[1].contains("tool: edit_file -> done:") && prompts[1].contains("not run yet: start_agent") && prompts[1].contains("ordena los imports"), "the queued start is handed over");
    assert!(reply.contains("iniciar codex en ") && !reply.contains("Siguiente encargo"), "{reply}");
    assert_eq!(r.events.lock().unwrap().iter().filter(|e| matches!(e, AetherEvent::Confirm { .. })).count(), 2, "the start is asked once, by the model's call");
    assert!(spawns(&r).is_empty());
    assert_eq!(r.aether.say("sí").unwrap().reply, STARTED);
    assert_eq!(spawns(&r), [format!("spawn codex {}", r.repo())], "started once, not once more from the queue");
    assert!(r.aether.pending.lock().unwrap().is_none() && r.aether.backlog.lock().unwrap().is_none());
    r.aether.stop_all();
}

#[test]
fn a_yes_to_the_folder_goes_back_to_the_launch_that_was_refused_for_it() {
    const REQUEST: &str = "lanza una misión en ese otro repo que agregue un test";
    let r = rig();
    // A repository outside the working roots: the mission is refused for its folder, and the model asks to add it.
    let other = temp_repo();
    let mission = call("dispatch_mission", serde_json::json!({"repo": other.repo.to_string_lossy(), "task": "agrega un test", "slug": "fuera"}));
    r.model(&[mission.clone(), call("add_root", serde_json::json!({"path": other.root.to_string_lossy()})), mission, DONE.into()]);
    let question = r.aether.say(REQUEST).unwrap().reply;
    assert!(question.starts_with("⚠ Esto es peligroso") && question.contains("como carpeta raíz de trabajo"), "{question}");
    assert_eq!(r.script.prompts.lock().unwrap().len(), 2);
    // While the question stays open nothing goes on.
    assert!(r.aether.say("sí").unwrap().reply.contains("escribe exactamente AUTORIZO PELIGRO"));
    assert_eq!(r.script.prompts.lock().unwrap().len(), 2);

    let reply = r.aether.say("AUTORIZO PELIGRO").unwrap().reply;
    let (added, next) = reply.split_once("\n\n").unwrap_or((reply.as_str(), ""));
    assert!(added.starts_with("Hecho. Añadí "), "the reply to the answered question comes first: {reply}");
    assert!(r.memory.audit_list(20).iter().any(|a| a.action_kind == "aether_root_add" && a.execution_status == "ok"));
    // The model is asked once more, about the original request, with what was confirmed and what stood refused.
    let prompts = r.script.prompts.lock().unwrap().clone();
    assert_eq!(prompts.len(), 3, "one continuation");
    assert!(prompts[2].contains(&format!("User: {REQUEST}\n")) && !prompts[2].contains("User: AUTORIZO PELIGRO"), "the request, not the answer");
    assert!(prompts[2].contains("the user confirmed, and it was done") && prompts[2].contains("Hecho. Añadí "), "what was confirmed");
    assert!(prompts[2].contains("still not done: dispatch_mission (esa carpeta no está dentro de tus raíces de trabajo"), "what stood refused");
    // Its launch is dispatched: the mission waits for its own yes, and starts with it.
    assert!(next.starts_with("Para esto necesito tu OK: voy a "), "{reply}");
    assert!(matches!(&*r.aether.pending.lock().unwrap(), Some(crate::aether::Pending::Op { op: crate::aether::Op::Dispatch(_), .. })));
    assert!(r.host.spawned.lock().unwrap().is_empty() && !other.root.join("proj-worktrees").join("fuera").exists(), "nothing before its yes");
    let done = r.aether.say("sí").unwrap().reply;
    assert!(done.starts_with("Hecho.") && other.root.join("proj-worktrees").join("fuera").is_dir(), "{done}");
    assert_eq!(r.host.spawned.lock().unwrap().len(), 1);
    assert_eq!(r.script.prompts.lock().unwrap().len(), 3, "the yeses after it call the model no more");
    r.aether.stop_all();
}

#[test]
fn a_launch_corrected_inside_its_turn_is_not_called_again_after_its_yes() {
    let r = rig();
    // Refused once for how it was called, then called right: the refusal is behind the question the user answers.
    let wrong = call("start_agent", serde_json::json!({"program": "claude", "folder": r.repo(), "task": "revisa el README", "instruction": {"objective": "revisa el README"}}));
    let right = call("start_agent", serde_json::json!({"program": "claude", "folder": r.repo(), "task": "revisa el README"}));
    r.model(&[wrong, right, DONE.into()]);
    let question = r.aether.say("crea un agente que revise el README").unwrap().reply;
    assert!(question.contains("iniciar claude en "), "{question}");
    assert!(r.script.prompts.lock().unwrap()[1].contains("refused: Usa instruction o task, no ambos."), "the first call was refused");
    assert_eq!(r.aether.say("sí").unwrap().reply, STARTED);
    assert_eq!(r.script.prompts.lock().unwrap().len(), 2, "no continuation: nothing of the request is left undone");
    assert_eq!(spawns(&r), [format!("spawn claude {}", r.repo())], "one agent");
    r.aether.stop_all();
}

#[test]
fn a_no_to_the_folder_or_a_failed_action_gives_the_model_no_continuation() {
    let r = rig();
    let other = temp_repo();
    let mission = call("dispatch_mission", serde_json::json!({"repo": other.repo.to_string_lossy(), "task": "agrega un test", "slug": "fuera"}));
    let add_root = call("add_root", serde_json::json!({"path": other.root.to_string_lossy()}));
    r.model(&[mission.clone(), add_root.clone(), DONE.into()]);
    r.aether.say("lanza una misión en ese otro repo").unwrap();
    assert_eq!(r.aether.say("no").unwrap().reply, "Cancelado. No hice nada.");
    assert_eq!(r.script.prompts.lock().unwrap().len(), 2, "a «no» ends it");
    assert!(r.aether.backlog.lock().unwrap().is_none());

    // The same question, left to run out: its yes does nothing, and the model is not asked to go on.
    r.model(&[mission, add_root, DONE.into()]);
    r.aether.say("lanza una misión en ese otro repo").unwrap();
    if let Some(crate::aether::Pending::Op { expires_at, .. }) = r.aether.pending.lock().unwrap().as_mut() { *expires_at = 1; }
    let before = r.script.prompts.lock().unwrap().len();
    let reply = r.aether.say("AUTORIZO PELIGRO").unwrap().reply;
    assert!(reply.starts_with("Pasó más de un minuto"), "{reply}");
    assert_eq!(r.script.prompts.lock().unwrap().len(), before, "an expiry is not a yes that ran");
}

#[test]
fn read_only_first_step_then_confirmation_does_not_repeat_the_confirmed_step() {
    let r = rig();
    r.model(&[
        call("git_status", serde_json::json!({"folder": r.repo()})),
        chained_start(&r, "claude", "agrega un test"),
        DONE.into(),
    ]);
    let first = r.aether.say("revisa el estado del repo, luego crea un agente Claude que agregue un test").unwrap().reply;
    assert!(first.contains("iniciar claude en ") && first.contains("agrega un test"), "{first}");
    assert!(r.aether.pending_tasks().is_empty(), "the step awaiting confirmation must not remain in pending_tasks: {:?}", r.aether.pending_tasks());

    let second = r.aether.say("sí").unwrap().reply;
    assert_eq!(second, STARTED, "no extra continuation or false pending note after the final step");
    assert_eq!(spawns(&r), [format!("spawn claude {}", r.repo())]);
    assert_eq!(r.script.prompts.lock().unwrap().len(), 2, "no third model call after confirming the last step");
    r.aether.stop_all();
}

#[test]
fn read_only_first_step_still_nudges_remaining_action_step() {
    let r = rig();
    r.store.push(crate::model::AgentEvent::new(crate::model::Agent::Claude, "fixture-uno", 5, crate::model::Kind::Prompt));
    r.model(&[
        call("git_status", serde_json::json!({"folder": r.repo()})),
        r#"{"say":"Estado revisado.","calls":[]}"#.into(),
        call("hide_agent", serde_json::json!({"session": "fixture-uno"})),
        DONE.into(),
    ]);
    let reply = r.aether.say("revisa el estado del repo, luego oculta el agente fixture-uno").unwrap().reply;
    assert!(reply.starts_with("Listo.") && !reply.contains("Quedó pendiente"), "{reply}");
    assert!(r.memory.is_agent_hidden("fixture-uno"));
    let prompts = r.script.prompts.lock().unwrap();
    assert_eq!(prompts.len(), 4);
    assert!(prompts[2].contains("[AETHER] Quedan tareas pendientes de la petición del usuario: oculta el agente fixture-uno. Continúa ahora con la siguiente en orden."));
}

#[test]
fn model_declared_tasks_on_continuation_do_not_duplicate_remaining_steps() {
    let r = rig();
    r.model(&[
        serde_json::json!({
            "calls": [{"tool": "start_agent", "args": {"program": "claude", "folder": r.repo(), "task": "paso 1"}}],
            "tasks": ["crea un agente Codex para paso 2", "crea un agente Claude para paso 3"]
        }).to_string(),
        serde_json::json!({
            "calls": [{"tool": "start_agent", "args": {"program": "codex", "folder": r.repo(), "task": "paso 2"}}],
            "tasks": ["crear agente Claude para el paso 3"]
        }).to_string(),
        chained_start(&r, "claude", "paso 3"),
        DONE.into(),
    ]);
    r.aether.say("crea un agente Claude para paso 1, luego Codex para paso 2, luego Claude para paso 3").unwrap();
    assert_eq!(r.aether.pending_tasks().len(), 2);

    r.aether.say("sí").unwrap();
    assert_eq!(r.aether.pending_tasks().len(), 1, "rephrased tasks on continuation must replace, not duplicate: {:?}", r.aether.pending_tasks());

    r.aether.say("sí").unwrap();
    assert!(r.aether.pending_tasks().is_empty(), "last confirmation leaves no phantom duplicate: {:?}", r.aether.pending_tasks());

    assert_eq!(r.aether.say("sí").unwrap().reply, STARTED);
    assert_eq!(r.script.prompts.lock().unwrap().len(), 3, "no fourth model call");
    r.aether.stop_all();
}

#[test]
fn turning_read_only_host_on_clears_pending_tasks_and_backlog() {
    let r = rig();
    r.model(&[two_agents(&r), DONE.into()]);
    r.aether.say(TWO_AGENTS).unwrap();
    assert_eq!(r.aether.pending_tasks().len(), 1);

    let before = task_updates(&r).len();
    r.aether.restrict_fixture(true);
    assert!(r.aether.pending_tasks().is_empty(), "read-only access withdraws pending question and its pending tasks");
    assert_eq!(task_updates(&r)[before..], [task_update(&[])]);
    r.aether.stop_all();
}



// C3 T3 (S4/S6): each mission row carries a compact usage line from the ledger, «sin datos de uso» without rows and never an
// invented zero for a cost nobody priced.
#[test]
fn mission_status_carries_a_compact_usage_summary_from_the_ledger() {
    use crate::persistence::usage_ledger::{PricingSource, Source, UsageRow};
    let r = rig();
    assert!(dispatch(&r, "menu").starts_with("Hecho."));
    let id = r.aether.missions.lock().unwrap()[0].request.id.clone();
    let usage = || {
        let status: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "mission_status".into(), args: serde_json::json!({}) }, 8_000))).unwrap();
        status["rows"][0]["usage"].as_str().unwrap().to_owned()
    };
    assert_eq!(usage(), "sin datos de uso");
    let row = |key: &str, usd: Option<f64>, tokens: (u64, u64, u64)| UsageRow {
        ts_ms: crate::collector::now_ms(), source: Source::Claude, project_key: Some("C:/x".into()), mission_id: Some(id.clone()), session_id: "s".into(),
        provider: "p".into(), model: "m".into(), input_tokens: tokens.0, cached_input_tokens: tokens.1, output_tokens: tokens.2, estimated_usd: usd,
        pricing_source: if usd.is_some() { PricingSource::LocalTable } else { PricingSource::Unknown }, dedupe_key: key.into(),
    };
    r.memory.usage_record(&row("u1", None, (1000, 250, 100))).unwrap();
    let unpriced = usage();
    assert_eq!(unpriced, "tokens 1100 · cache hit 25 % · costo estimado: sin tarifa");
    r.memory.usage_record(&row("u2", Some(0.25), (1000, 750, 100))).unwrap();
    let mixed = usage();
    assert_eq!(mixed, "tokens 2200 · cache hit 50 % · costo estimado: al menos US$0.25 (1 fila sin tarifa)");
    // More priced spend adds up; the unpriced row keeps it a lower bound.
    r.memory.usage_record(&row("u3", Some(0.5), (0, 0, 0))).unwrap();
    assert_eq!(usage(), "tokens 2200 · cache hit 50 % · costo estimado: al menos US$0.75 (1 fila sin tarifa)");
}

/// `h` on the radar: the screen reads back what AETHER sent an agent. A mission without a handoff shows the task it
/// typed; once its handoff exists, the handoff, redacted as the agents' own reads are. The agent is found by the host
/// terminal its mission started or by the handoff its first prompt points to, never by a guess.
#[test]
fn the_screen_reads_back_what_aether_sent_an_agent_its_handoff_else_its_task() {
    let r = rig();
    let hosted = running_mission(&r, "charla");
    let (id, task) = { let m = &r.aether.missions.lock().unwrap()[0]; (m.request.id.clone(), m.request.task.clone()) };
    let dir = std::env::temp_dir().join(format!("aether-sent-request-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = crate::aether::edit::handoff::HandoffStore::new(dir.join(".handoffs"));
    *r.aether.handoff_store.lock().unwrap() = Some(store.clone());
    // No handoff file: the task the mission typed is the request.
    let sent = r.aether.sent_request(Some(&hosted), None).unwrap();
    assert_eq!((sent.title.as_str(), sent.text.as_str()), (format!("Petición enviada · charla ({id})").as_str(), task.as_str()));
    // With its handoff, the handoff itself, found by the terminal or by the prompt that points to it.
    let path = store.path_for(&id).unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "# AETHER handoff\n\n## objective\n\nImplementar el selector.\n").unwrap();
    let pointer = format!("{} {}", crate::aether::agents::HANDOFF_TASK, path.display());
    for (hosted, prompt) in [(Some(hosted.as_str()), None), (None, Some(pointer.as_str())), (Some(""), Some(pointer.as_str()))] {
        let sent = r.aether.sent_request(hosted, prompt).unwrap();
        assert_eq!(sent.title, format!("Handoff · charla ({id})"), "{hosted:?} {prompt:?}");
        assert_eq!(sent.text, "# AETHER handoff\n\n## objective\n\nImplementar el selector.\n", "{hosted:?} {prompt:?}");
    }
    // A handoff of another run: shown by its id. A session AETHER did not launch: nothing, and why.
    let other = store.path_for("abc123").unwrap();
    std::fs::write(&other, "otra misión\n").unwrap();
    let sent = r.aether.sent_request(None, Some(&format!("{} {}", crate::aether::agents::HANDOFF_TASK, other.display()))).unwrap();
    assert_eq!((sent.title.as_str(), sent.text.as_str()), ("Handoff · abc123", "otra misión\n"));
    let refused = r.aether.sent_request(Some("no-such-terminal"), Some("arregla el CSS")).unwrap_err();
    assert!(refused.starts_with("Esta sesión no tiene una petición de AETHER"), "{refused}");
    r.aether.stop_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn recommend_agent_lists_a_gentle_shell_model_the_source_just_added() {
    use crate::assistant::discovery::{inject, Found, Source};
    let _guard = inject(Source::GentleShell, vec![Found { id: "antigravity/gemini-5-xenon".into(), display: None, efforts: None, default_effort: None }]);
    let r = rig();
    let review: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "recommend_agent".into(), args: serde_json::json!({"task": "revisa el diff de esta rama", "program": "gentle-shell"}) }, 4_000))).unwrap();
    assert_eq!(review["program"], "gentle-shell", "{review}");
    assert!(review["validModels"].as_array().unwrap().iter().any(|m| m == "antigravity/gemini-5-xenon"), "{review}");
}

#[test]
fn an_explicit_model_wins_over_the_fallback_the_catalog_would_recommend() {
    use crate::assistant::discovery::{inject, Found, Source};
    // The catalog retires `claude-opus-5-5`, so a recommendation falls back to the new same-family model...
    let _guard = inject(Source::Claude, vec![Found { id: "claude-opus-5-6".into(), display: None, efforts: None, default_effort: None }]);
    let r = rig();
    let rec: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call {
        tool: "recommend_agent".into(), args: serde_json::json!({"task": "diseña la arquitectura del módulo", "program": "claude"}),
    }, 4_000))).unwrap();
    assert_eq!(rec["model"], "claude-opus-5-6", "{rec}");
    // ...but the user's explicit model is kept verbatim, even though it is retired and the recommendation differs.
    let q = ask(&r, "dispatch_mission", serde_json::json!({"repo": r.repo(), "task": "arregla el CSS", "program": "claude", "model": "claude-opus-5-5", "slug": "explicito"}));
    assert!(q.contains("claude-opus-5-5"), "{q}");
    let done = r.aether.say("sí").unwrap().reply;
    assert!(done.contains("claude-opus-5-5") && !done.contains("claude-opus-5-6"), "{done}");
    assert!(r.host.launches.lock().unwrap().iter().any(|l| l.contains("claude-opus-5-5")), "{:?}", r.host.launches.lock().unwrap());
    r.aether.stop_all();
}

// The other agents a handoff mentions (handoffs-con-contexto S1, S2), with this file's rig.
#[path = "related_tests.rs"]
mod related_tests;

#[test]
fn consecutive_tools_without_and_with_confirmation_complete_in_order() {
    let r = rig();
    r.store.push(crate::model::AgentEvent::new(crate::model::Agent::Claude, "sess-ocultar", 5, crate::model::Kind::Prompt));
    let hide = serde_json::json!({"tool": "hide_agent", "args": {"target": "sess-ocultar"}});
    let start1 = serde_json::json!({"tool": "start_agent", "args": {"program": "claude", "folder": r.repo(), "task": "revisa el README"}});
    let start2 = serde_json::json!({"tool": "start_agent", "args": {"program": "codex", "folder": r.repo(), "task": "ordena los imports"}});
    r.model(&[
        serde_json::json!({"say": "", "calls": [hide, start1, start2]}).to_string(),
        r#"{"say":"Resumen final: oculté la sesión y quedaron los dos agentes en marcha."}"#.into(),
    ]);
    let first = r.aether.say("oculta el agente sess-ocultar, luego crea dos agentes y dime un resumen").unwrap().reply;
    assert!(first.contains("iniciar claude en "), "{first}");
    assert!(result(r.aether.hidden_agents(4_000)).contains("sess-ocultar"), "tool without confirmation already ran");
    assert!(spawns(&r).is_empty(), "neither agent starts before its own confirmation");

    let second = r.aether.say("sí").unwrap().reply;
    assert!(second.contains("Siguiente encargo") && second.contains("iniciar codex en "), "{second}");
    assert_eq!(spawns(&r), [format!("spawn claude {}", r.repo())], "first approval authorizes only first agent");

    let third = r.aether.say("sí").unwrap().reply;
    assert!(third.contains("Resumen final: oculté la sesión"), "{third}");
    assert_eq!(spawns(&r).len(), 2, "both agents launched after separate approvals");
    assert_eq!(confirmation_count(&r), 2);
    assert!(r.aether.pending_tasks().is_empty());
    r.aether.stop_all();
}

#[test]
fn background_notice_is_conversation_isolated_and_uses_background_console_channel() {
    let r = rig();
    r.aether.attach();
    r.aether.bind_conversation("chat-a");
    let rx = r.aether.console_events();
    let weak = Arc::downgrade(&r.aether);
    let sink = r.aether.sink.clone();

    // Same conversation: delivered via ConsoleMessage::BackgroundSay (never clobbering active draft).
    Aether::emit_background_notice(&weak, &sink, Some("chat-a"), "Misión «conv» con claude: usando claude-opus-5-5".into());
    let msg = rx.try_recv().expect("same conversation receives BackgroundSay");
    assert!(matches!(msg, crate::aether::ConsoleMessage::BackgroundSay(ref t) if t.contains("claude-opus-5-5")));

    // Switched conversation: create/switch via `new_conversation()`, then verify late notice from chat-a does NOT leak.
    let switched = r.aether.new_conversation().unwrap();
    assert_ne!(switched.id, "chat-a");
    while rx.try_recv().is_ok() {}
    Aether::emit_background_notice(&weak, &sink, Some("chat-a"), "Aviso tardío de chat-a".into());
    assert!(rx.try_recv().is_err(), "late notice from another conversation must be suppressed on live UI");
}

#[test]
fn agent_web_research_mission_prompt_keeps_finish_last_and_local_mission_unchanged() {
    use crate::aether::edit::handoff::FINISH_LINE;
    let task = "Busca en internet fuentes públicas sobre volcanes";
    let prompt = crate::aether::dispatch::tools::with_finish(task.to_owned());
    assert!(prompt.contains("solo el tema público") && prompt.ends_with(FINISH_LINE));
    assert_eq!(crate::aether::dispatch::tools::with_finish(prompt.clone()), prompt);
    let local = "Investiga este módulo";
    assert_eq!(crate::aether::dispatch::tools::with_finish(local.to_owned()), format!("{local} {FINISH_LINE}"));
    let negative = "No busques en internet; revisa este módulo";
    assert!(!crate::aether::dispatch::tools::with_finish(negative.to_owned()).contains("solo el tema público"));
    let already_closed = format!("{task} {FINISH_LINE}");
    let guided = crate::aether::dispatch::tools::with_finish(already_closed);
    assert!(guided.contains("solo el tema público") && guided.ends_with(FINISH_LINE));
    assert!(guided.chars().count() <= crate::aether::FIRST_TASK_CHARS);
    let room = crate::aether::FIRST_TASK_CHARS - FINISH_LINE.chars().count() - 1;
    let long = format!("{task:room$}");
    assert_eq!(crate::aether::dispatch::tools::with_finish(long.clone()), format!("{long} {FINISH_LINE}"));
}

#[test]
fn agent_web_research_task_reaches_the_approved_mission_terminal_prompt() {
    use crate::aether::edit::handoff::FINISH_LINE;
    let r = rig();
    let task = "Busca en internet fuentes públicas sobre volcanes";
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "program": "claude", "task": task, "slug": "web-research"}))]);
    let approval = r.aether.say("que un agente busque en internet fuentes públicas sobre volcanes").unwrap().reply;
    assert!(approval.contains("solo el tema público"), "{approval}");
    assert!(r.host.log.lock().unwrap().is_empty(), "the prompt is not sent before approval");
    let danger_clearance = r.aether.say("AUTORIZO PELIGRO").unwrap().reply;
    assert!(danger_clearance.starts_with("Hecho."), "{danger_clearance}");
    assert!(wait_for(|| r.host.log.lock().unwrap().len() >= 4), "{:?}", r.host.log.lock().unwrap());
    let sent = &r.host.log.lock().unwrap()[2];
    assert!(sent.contains("solo el tema público") && sent.contains("cita enlaces reales"), "{sent}");
    assert!(matches!(r.host.web_grant.lock().unwrap().as_ref().map(|config| &config.0),
        Some(crate::aether::mission_web::LaunchConfig::Bridge { .. })));
    assert!(sent.ends_with(FINISH_LINE), "completion must remain last: {sent}");
}

/// A chat message with an image, relayed to a live agent: AETHER writes its own copy of the checked bytes in the
/// agent's temporary folder, the message names the copy, the card lists it apart, the audit row keeps the path, and
/// stopping the terminal removes the folder.
#[test]
fn message_agent_shares_the_turn_images_by_path_on_the_card_and_in_the_audit() {
    let _shared_lock = SHARED_IMAGES_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let r = rig();
    let mut session = gentle_shell(&r, 5000);
    session.program = "claude".into();
    session.id = format!("share-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
    let id = session.id.clone();
    *r.host.sessions.lock().unwrap() = Some(vec![session]);
    let source = std::env::temp_dir().join(format!("aether-share-source-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&source).unwrap();
    let png = source.join("captura.png");
    let bytes = b"\x89PNG\r\n\x1a\nsynthetic".to_vec();
    std::fs::write(&png, &bytes).unwrap();
    let folder = crate::aether::shared_images::base().join(format!("t-{id}"));

    let instruction = serde_json::json!({"target": format!("t-{id}"), "instruction": {"objective": "Revisa el aviso de la captura adjunta"}});
    r.model(&[call("message_agent", instruction), DONE.into()]);
    let question = r.aether.say_with_images("Pásale esta captura al agente para que revise el aviso [Imagen #1]",
        &[png.to_string_lossy().into_owned()], false, None, None).unwrap().reply;
    assert!(r.host.log.lock().unwrap().is_empty(), "{question}");
    let copies: Vec<_> = std::fs::read_dir(&folder).unwrap().flatten().map(|e| e.path()).collect();
    assert_eq!(copies.len(), 1, "{copies:?}");
    let copy = copies[0].display().to_string();
    assert_eq!(std::fs::read(&copies[0]).unwrap(), bytes);
    assert!(copies[0].file_name().unwrap().to_string_lossy().starts_with("aether-image-1-"));
    {
        let events = r.events.lock().unwrap();
        let parts = events.iter().find_map(|e| match e { AetherEvent::Confirm { parts, .. } => Some(parts.clone()), _ => None }).expect("a confirmation card");
        assert!(parts.iter().any(|p| p.label == "Imágenes compartidas" && p.text == format!("[Imagen #1] {copy}")), "{parts:?}");
    }
    // The images of the turn are gone with it: a later message names none.
    assert!(r.aether.turn_images.lock().unwrap().is_empty());

    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    let sent = r.host.log.lock().unwrap().clone();
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert!(sent[0].starts_with(&format!("{id}:")) && sent[0].ends_with(&format!("[Imagen #1] {copy})")), "{sent:?}");
    assert!(sent[0].contains("copias temporales de AETHER que existen mientras dure la misión"), "{sent:?}");
    assert!(!sent[0].contains("captura.png"), "the user's own file is never named: {sent:?}");
    let audit = r.memory.audit_list(5);
    assert!(audit.iter().any(|a| a.action_kind == "term_write" && a.payload.contains(&copy) && a.execution_status == "ok"), "{audit:?}");

    // The agent's end ends its images.
    r.model(&[call("stop_agent", serde_json::json!({"target": format!("t-{id}")})), DONE.into()]);
    let stop = r.aether.say("Detén ese agente").unwrap().reply;
    assert!(folder.is_dir(), "nothing is removed before the user's yes: {stop}");
    let stopped = r.aether.say("sí").unwrap().reply;
    assert!(stopped.starts_with("Hecho."), "{stopped}");
    assert!(!folder.exists());
    let _ = std::fs::remove_dir_all(&source);
}

#[test]
fn message_agent_to_several_agents_refuses_the_turn_images_instead_of_dropping_them() {
    let r = rig();
    *r.host.sessions.lock().unwrap() = Some(vec![gentle_shell(&r, 5000)]);
    let source = std::env::temp_dir().join(format!("aether-share-source-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&source).unwrap();
    let png = source.join("captura.png");
    std::fs::write(&png, b"\x89PNG\r\n\x1a\nsynthetic").unwrap();
    r.model(&[call("message_agent", serde_json::json!({"target": "all", "instruction": {"objective": "Revisa la captura"}})), DONE.into()]);
    let reply = r.aether.say_with_images("Pásales esta captura a todos [Imagen #1]", &[png.to_string_lossy().into_owned()], false, None, None).unwrap().reply;
    assert!(reply.contains("las imágenes adjuntas solo se comparten con un agente a la vez"), "{reply}");
    assert!(r.host.log.lock().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&source);
}

/// A shared message that the checks refuse (a shell line) leaves no copy behind in the agent's folder.
#[test]
fn a_refused_message_with_the_turn_images_leaves_no_copies() {
    let _shared_lock = SHARED_IMAGES_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let r = rig();
    let mut session = gentle_shell(&r, 5000);
    session.program = "claude".into();
    session.id = format!("share-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
    let id = session.id.clone();
    *r.host.sessions.lock().unwrap() = Some(vec![session]);
    let source = std::env::temp_dir().join(format!("aether-share-source-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&source).unwrap();
    let png = source.join("captura.png");
    std::fs::write(&png, b"\x89PNG\r\n\x1a\nsynthetic").unwrap();
    let folder = crate::aether::shared_images::base().join(format!("t-{id}"));
    r.model(&[call("message_agent", serde_json::json!({"target": format!("t-{id}"), "text": "!dir"})), DONE.into()]);
    let reply = r.aether.say_with_images("Pásale esta captura al agente [Imagen #1]", &[png.to_string_lossy().into_owned()], false, None, None).unwrap().reply;
    assert!(r.host.log.lock().unwrap().is_empty(), "{reply}");
    let left = std::fs::read_dir(&folder).map(|d| d.flatten().count()).unwrap_or(0);
    assert_eq!(left, 0, "{reply}");
    let _ = std::fs::remove_dir_all(&source);
}

static SHARED_IMAGES_TEST_LOCK: Mutex<()> = Mutex::new(());

fn rig_with_temp_handoffs() -> Rig {
    let r = rig();
    // Keep handoffs out of the user's state directory, which may not even exist on a fresh system.
    let store = crate::aether::edit::handoff::HandoffStore::new(r.t.root.join(".handoffs"));
    *r.aether.handoff_store.lock().unwrap() = Some(store);
    r
}

fn wait_for_delivered_task(r: &Rig) -> String {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        if let Some((id, _)) = r.host.spawned.lock().unwrap().last().cloned() {
            let prefix = format!("{id}:");
            if let Some(entry) = r.host.log.lock().unwrap().iter().find(|line| line.starts_with(&prefix) && line.len() > prefix.len() + 1) {
                return entry.clone();
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("no delivered task found in host log: {:?}", r.host.log.lock().unwrap());
}

fn read_delivered_handoff(r: &Rig) -> String {
    let delivered = wait_for_delivered_task(r);
    let path = delivered.split("Lee primero el handoff: ").nth(1).expect(&delivered).trim();
    assert!(std::path::Path::new(path).starts_with(&r.t.root), "handoff outside the test directory: {path}");
    std::fs::read_to_string(path).expect("handoff markdown written")
}

/// Real scenario: user attaches a screenshot (`[Imagen #1]`) and AETHER launches a mission with a handoff.
/// The handoff file includes `## attached_images` mapping `[Imagen #1]` to AETHER's temp copy (never the original path),
/// the confirmation card lists `Imágenes compartidas`, rejecting cleans up the temp copy, and approving delivers it.
#[test]
fn dispatch_mission_handoff_shares_turn_images_and_cleans_up_on_reject_or_discard() {
    let _shared_lock = SHARED_IMAGES_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let r = rig_with_temp_handoffs();
    let source = std::env::temp_dir().join(format!("aether-mission-img-src-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&source).unwrap();
    let png = source.join("panel-plan-5.png");
    let bytes = b"\x89PNG\r\n\x1a\nhackathon-screenshot".to_vec();
    std::fs::write(&png, &bytes).unwrap();

    // First attempt: user says "no" -> temporary mission image folder must be removed.
    let args = serde_json::json!({
        "repo": r.repo(),
        "program": "claude",
        "task": "Arreglar el panel Plan que inventa tareas",
        "handoff": {"objective": "Evitar que el panel Plan invente tareas al pegar texto"}
    });
    r.model(&[call("dispatch_mission", args.clone()), DONE.into()]);
    let q = r.aether.say_with_images("por cierto, hay que arreglar esto de aether, wtf, que es esto? [Imagen #1]",
        &[png.to_string_lossy().into_owned()], false, None, None).unwrap().reply;
    assert!(q.contains("¿Lo hago?"), "{q}");
    let rejected_copy = {
        let events = r.events.lock().unwrap();
        let parts = events.iter().rev().find_map(|e| match e { AetherEvent::Confirm { parts, .. } => Some(parts.clone()), _ => None }).expect("confirm card");
        let shared = parts.iter().find(|p| p.label == "Imágenes compartidas").expect("shared images part");
        shared.text.strip_prefix("[Imagen #1] ").expect(&shared.text).to_owned()
    };
    let rejected_path = std::path::PathBuf::from(&rejected_copy);
    assert!(rejected_path.is_file(), "copy should exist while pending: {rejected_copy}");
    assert_eq!(std::fs::read(&rejected_path).unwrap(), bytes);
    let _ = r.aether.say("no").unwrap();
    assert!(!rejected_path.exists(), "rejecting the launch must clean up the temporary copy");

    // Second attempt: approve and verify the written handoff file contains `## attached_images` with the exact copy path.
    r.events.lock().unwrap().clear();
    r.model(&[call("dispatch_mission", args), DONE.into()]);
    let q2 = r.aether.say_with_images("por cierto, hay que arreglar esto de aether, wtf, que es esto? [Imagen #1]",
        &[png.to_string_lossy().into_owned()], false, None, None).unwrap().reply;
    assert!(q2.contains("¿Lo hago?"), "{q2}");
    let approved_copy = {
        let events = r.events.lock().unwrap();
        let parts = events.iter().rev().find_map(|e| match e { AetherEvent::Confirm { parts, .. } => Some(parts.clone()), _ => None }).expect("confirm card");
        let shared = parts.iter().find(|p| p.label == "Imágenes compartidas").expect("shared images part");
        shared.text.strip_prefix("[Imagen #1] ").expect(&shared.text).to_owned()
    };
    let ok = r.aether.say("sí").unwrap().reply;
    assert!(ok.starts_with("Hecho."), "{ok}");
    let handoff_md = read_delivered_handoff(&r);
    assert!(handoff_md.contains("## attached_images"), "{handoff_md}");
    assert!(handoff_md.contains(&format!("- [Imagen #1]: {approved_copy}")), "{handoff_md}");
    assert!(!handoff_md.contains("panel-plan-5.png"), "original user file name must not be leaked: {handoff_md}");
    assert_eq!(std::fs::read(&approved_copy).unwrap(), bytes);
    let folder = std::path::Path::new(&approved_copy).parent().unwrap().to_path_buf();
    let _ = std::fs::remove_dir_all(&folder);
    let _ = std::fs::remove_dir_all(&source);
}

#[test]
fn dispatch_mission_direct_and_start_agent_share_turn_images_by_temp_path() {
    let _shared_lock = SHARED_IMAGES_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // 1. Direct dispatch_mission (no handoff): task carries `[Imagen #1] <copy>` and always asks confirmation.
    let r = rig();
    r.memory.set_settings(&AutonomySettings { enabled: true, auto_spawn: true, auto_message: true, ..AutonomySettings::default() }, 10).unwrap();
    let source = std::env::temp_dir().join(format!("aether-direct-img-src-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&source).unwrap();
    let png = source.join("ui-bug.png");
    let bytes = b"\x89PNG\r\n\x1a\ndirect-mission-img".to_vec();
    std::fs::write(&png, &bytes).unwrap();

    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "program": "claude", "task": "Arregla el botón"})), DONE.into()]);
    let q = r.aether.say_with_images("Arregla el botón [Imagen #1]", &[png.to_string_lossy().into_owned()], false, None, None).unwrap().reply;
    assert!(q.contains("¿Lo hago?"), "direct mission with images must still ask confirmation: {q}");
    let copy = {
        let events = r.events.lock().unwrap();
        let parts = events.iter().rev().find_map(|e| match e { AetherEvent::Confirm { parts, .. } => Some(parts.clone()), _ => None }).expect("confirm card");
        let shared = parts.iter().find(|p| p.label == "Imágenes compartidas").expect("shared images part");
        shared.text.strip_prefix("[Imagen #1] ").expect(&shared.text).to_owned()
    };
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    let delivered = wait_for_delivered_task(&r);
    assert!(delivered.contains(&format!("[Imagen #1] {copy}")), "{delivered}");
    assert!(!delivered.contains("ui-bug.png"), "{delivered}");
    let _ = std::fs::remove_dir_all(std::path::Path::new(&copy).parent().unwrap());

    // 2. start_agent: card lists shared images, spawn creates `t-<id>` copy, initial task includes path, stop removes it.
    let r2 = rig();
    r2.model(&[call("start_agent", serde_json::json!({"program": "claude", "folder": r2.repo(), "task": "Revisa el aviso de la captura"})), DONE.into()]);
    let q2 = r2.aether.say_with_images("Lanza un agente para revisar esto [Imagen #1]", &[png.to_string_lossy().into_owned()], false, None, None).unwrap().reply;
    assert!(q2.contains("¿Lo hago?"), "{q2}");
    {
        let events = r2.events.lock().unwrap();
        let parts = events.iter().rev().find_map(|e| match e { AetherEvent::Confirm { parts, .. } => Some(parts.clone()), _ => None }).expect("confirm card");
        assert!(parts.iter().any(|p| p.label == "Imágenes compartidas" && p.text.contains("[Imagen #1]")), "{parts:?}");
    }
    let started = r2.aether.say("sí").unwrap().reply;
    assert!(started.starts_with("Hecho."), "{started}");
    let delivered2 = wait_for_delivered_task(&r2);
    let spawned_id = r2.host.spawned.lock().unwrap()[0].0.clone();
    let folder = crate::aether::shared_images::base().join(format!("t-{spawned_id}"));
    let copies: Vec<_> = std::fs::read_dir(&folder).unwrap().flatten().map(|e| e.path()).collect();
    assert_eq!(copies.len(), 1, "{copies:?}");
    let copy2 = copies[0].display().to_string();
    assert_eq!(std::fs::read(&copies[0]).unwrap(), bytes);
    assert!(delivered2.contains(&format!("[Imagen #1] {copy2}")), "{delivered2}");
    assert!(!delivered2.contains("ui-bug.png"), "{delivered2}");
    let _ = std::fs::remove_dir_all(&folder);
    let _ = std::fs::remove_dir_all(&source);
}

#[test]
fn follow_up_turn_forwards_previous_chat_image_from_history_only_when_referenced() {
    let _shared_lock = SHARED_IMAGES_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let r = rig_with_temp_handoffs();
    let mut session = gentle_shell(&r, 5000);
    session.program = "claude".into();
    session.id = format!("hist-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
    let id = session.id.clone();
    *r.host.sessions.lock().unwrap() = Some(vec![session]);

    let source = std::env::temp_dir().join(format!("aether-hist-img-src-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&source).unwrap();
    let png = source.join("error-panel.png");
    let bytes = b"\x89PNG\r\n\x1a\nhistory-screenshot".to_vec();
    std::fs::write(&png, &bytes).unwrap();
    let folder = crate::aether::shared_images::base().join(format!("t-{id}"));

    // Turn 1: user attaches screenshot and AETHER only replies (no tool call yet).
    r.model(&[DONE.into()]);
    let reply1 = r.aether.say_with_images("mira este error [Imagen #1]", &[png.to_string_lossy().into_owned()], false, None, None).unwrap().reply;
    assert_eq!(reply1, "Listo.");
    assert!(r.aether.turn_images.lock().unwrap().is_empty(), "turn_images still clears at end of turn");

    // Turn 2: unrelated message to agent does NOT spuriously attach Turn 1's image.
    r.model(&[call("message_agent", serde_json::json!({"target": format!("t-{id}"), "instruction": {"objective": "Corre los tests del backend"}})), DONE.into()]);
    let _ = r.aether.say("dile al agente que corra los tests del backend").unwrap();
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    {
        let sent = r.host.log.lock().unwrap().clone();
        assert!(!sent[0].contains("[Imagen #1]"), "unrelated follow-up must not attach old image: {sent:?}");
    }
    r.host.log.lock().unwrap().clear();

    // Turn 3: user asks in a follow-up turn to forward that screenshot to the agent -> forwarded from chat history!
    r.model(&[call("message_agent", serde_json::json!({"target": format!("t-{id}"), "instruction": {"objective": "Revisa el problema de la captura"}})), DONE.into()]);
    let q3 = r.aether.say("pásale esa captura al agente para que lo revise").unwrap().reply;
    assert!(q3.contains("¿Lo hago?"), "{q3}");
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    let copies: Vec<_> = std::fs::read_dir(&folder).unwrap().flatten().map(|e| e.path()).collect();
    assert_eq!(copies.len(), 1, "{copies:?}");
    let copy = copies[0].display().to_string();
    assert_eq!(std::fs::read(&copies[0]).unwrap(), bytes);
    let sent = r.host.log.lock().unwrap().clone();
    assert!(sent[0].contains(&format!("[Imagen #1] {copy}")), "{sent:?}");

    // Turn 4: follow-up dispatch_mission referencing the screenshot also gets it in its handoff!
    r.events.lock().unwrap().clear();
    r.host.log.lock().unwrap().clear();
    *r.host.sessions.lock().unwrap() = None;
    r.model(&[call("dispatch_mission", serde_json::json!({
        "repo": r.repo(),
        "program": "claude",
        "task": "Arregla el bug de la captura",
        "handoff": {"objective": "Corregir el bug mostrado en la captura"}
    })), DONE.into()]);
    let q4 = r.aether.say("lanza una misión para arreglar el bug de la captura").unwrap().reply;
    assert!(q4.contains("¿Lo hago?"), "{q4}");
    let mission_copy = {
        let events = r.events.lock().unwrap();
        let parts = events.iter().rev().find_map(|e| match e { AetherEvent::Confirm { parts, .. } => Some(parts.clone()), _ => None }).expect("confirm card");
        let shared = parts.iter().find(|p| p.label == "Imágenes compartidas").expect("shared images part on follow-up mission");
        shared.text.strip_prefix("[Imagen #1] ").expect(&shared.text).to_owned()
    };
    let ok = r.aether.say("sí").unwrap().reply;
    assert!(ok.starts_with("Hecho."), "{ok}");
    let handoff_md = read_delivered_handoff(&r);
    assert!(handoff_md.contains(&format!("- [Imagen #1]: {mission_copy}")), "{handoff_md}");
    assert_eq!(std::fs::read(&mission_copy).unwrap(), bytes);

    let _ = std::fs::remove_dir_all(&folder);
    let _ = std::fs::remove_dir_all(std::path::Path::new(&mission_copy).parent().unwrap());
    let _ = std::fs::remove_dir_all(&source);
}

#[test]
fn failed_mission_launch_and_undo_clean_up_shared_images() {
    let _shared_lock = SHARED_IMAGES_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let r = rig();
    let source = std::env::temp_dir().join(format!("aether-fail-img-src-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&source).unwrap();
    let png = source.join("bug.png");
    std::fs::write(&png, b"\x89PNG\r\n\x1a\nfail-launch-img").unwrap();

    // 1. Approved dispatch_mission whose spawn fails must clean up its `m-<id>` temp folder.
    r.host.fail_spawn.store(true, Ordering::SeqCst);
    r.model(&[call("dispatch_mission", serde_json::json!({
        "repo": r.repo(),
        "program": "claude",
        "task": "Arreglar el fallo",
        "handoff": {"objective": "Corregir el fallo de la captura"}
    })), DONE.into()]);
    let q = r.aether.say_with_images("arregla esto [Imagen #1]", &[png.to_string_lossy().into_owned()], false, None, None).unwrap().reply;
    assert!(q.contains("¿Lo hago?"), "{q}");
    let copy = {
        let events = r.events.lock().unwrap();
        let parts = events.iter().rev().find_map(|e| match e { AetherEvent::Confirm { parts, .. } => Some(parts.clone()), _ => None }).expect("confirm card");
        let shared = parts.iter().find(|p| p.label == "Imágenes compartidas").expect("shared images part");
        shared.text.strip_prefix("[Imagen #1] ").expect(&shared.text).to_owned()
    };
    let copy_path = std::path::PathBuf::from(&copy);
    assert!(copy_path.is_file(), "copy exists before execution");
    let failed = r.aether.say("sí").unwrap().reply;
    assert!(failed.starts_with("No pude hacerlo:"), "{failed}");
    assert!(!copy_path.exists(), "failed approved launch must release its m-<id> image folder");

    // 2. `/undo` in a named conversation clears `chat_images` so an undone image is never forwarded afterward.
    let r2 = rig();
    r2.aether.bind_last_conversation("tui");
    let mut session = gentle_shell(&r2, 5000);
    session.program = "claude".into();
    session.id = format!("undo-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
    let id = session.id.clone();
    *r2.host.sessions.lock().unwrap() = Some(vec![session]);
    r2.model(&[DONE.into()]);
    let _ = r2.aether.say_with_images("mira esta captura [Imagen #1]", &[png.to_string_lossy().into_owned()], false, None, None).unwrap();
    r2.aether.undo_exchange_with_files().unwrap();
    r2.model(&[call("message_agent", serde_json::json!({"target": format!("t-{id}"), "instruction": {"objective": "Revisa la captura"}})), DONE.into()]);
    let _ = r2.aether.say("pásale esa captura al agente").unwrap();
    assert!(r2.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    let sent = r2.host.log.lock().unwrap().clone();
    assert!(!sent[0].contains("[Imagen #1]"), "undone image must never be forwarded after /undo: {sent:?}");

    let _ = std::fs::remove_dir_all(&source);
}

/// Events of the session «radar-n1», linked to the mission's terminal, as its hooks would send them.
fn session_event(r: &Rig, kind: crate::model::Kind, change: impl FnOnce(&mut crate::model::AgentEvent)) {
    let mut event = crate::model::AgentEvent::new(crate::model::Agent::Claude, "radar-n1", crate::collector::now_ms(), kind);
    change(&mut event);
    r.store.push(event);
}

fn notices(r: &Rig, slug: &str) -> Vec<String> { r.says().into_iter().filter(|s| s.starts_with(&format!("Misión «{slug}»"))).collect() }

#[test]
fn a_missing_or_ambiguous_launch_never_announces_a_clean_branch_and_the_watch_recovers() {
    let r = rig();
    assert!(dispatch(&r, "visible").starts_with("Hecho."));
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))));
    let worktree = r.t.root.join("proj-worktrees/visible");
    std::fs::write(worktree.join("first"), "part one").unwrap();
    git(&worktree, &["add", "first"]);
    git(&worktree, &["commit", "-q", "-m", "partial"]);
    let live = r.host.list().unwrap().remove(0);
    let mut other = live.clone();
    other.alive = false;
    other.exit_code = Some(0);
    other.cwd = "another folder".into();
    for sample in [vec![], vec![other.clone()], vec![other, live.clone()], vec![live]] {
        *r.host.sessions.lock().unwrap() = Some(sample);
        let before = r.host.listings.load(Ordering::SeqCst);
        assert!(wait_for(|| r.host.listings.load(Ordering::SeqCst) >= before + 3), "watch stopped: {:?}", r.says());
        assert!(r.aether.missions.lock().unwrap()[0].settled.is_none());
        assert!(r.aether.inbox_missions().is_empty());
        assert!(notices(&r, "visible").is_empty(), "{:?}", r.says());
    }
    r.host.alive.store(false, Ordering::SeqCst);
    *r.host.sessions.lock().unwrap() = None;
    assert!(wait_for(|| !notices(&r, "visible").is_empty()), "{:?}", r.says());
    let said = notices(&r, "visible");
    assert_eq!(said.len(), 1);
    assert!(said[0].contains("terminó (código 0). Lista para integrar"), "{said:?}");
    assert_eq!(r.aether.inbox_missions().len(), 1);
}

#[test]
fn a_zero_exit_after_abort_is_not_success_and_rebinding_does_not_resend_the_task() {
    let r = rig();
    r.aether.attach();
    assert!(dispatch(&r, "interrumpida").starts_with("Hecho."));
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))));
    let writes = r.host.write_attempts.load(Ordering::SeqCst);
    let started = r.aether.missions.lock().unwrap()[0].started_ms;
    assert!(wait_for(|| crate::collector::now_ms() > started));
    session_event(&r, crate::model::Kind::TurnEnd, |e| e.detail = Some(crate::model::TURN_ABORTED.into()));
    r.host.alive.store(false, Ordering::SeqCst);
    assert!(wait_for(|| notices(&r, "interrumpida").iter().any(|s| s.contains("/restart t-n1"))));
    let stopped = r.aether.missions.lock().unwrap()[0].clone();
    assert!(stopped.failed.as_deref().is_some_and(|why| why.contains("turn aborted") && why.contains("salida 0")));
    assert!(stopped.ready.is_none());
    assert_eq!(r.host.spawned.lock().unwrap().len(), 1, "never respawn on an exit notification");

    // Supply the same two host records the confirmed restart returns, without launching a real CLI.
    let old = r.host.list().unwrap().remove(0);
    let new = SessionInfo { id: "n2".into(), started_ms: crate::collector::now_ms(), alive: true, exit_code: None, ..old.clone() };
    r.memory.mission_stage_save(&crate::persistence::missions::MissionStage {
        id: stopped.request.id, created_ms: started, hosted: old.id.clone(), program: old.program.clone(),
        host_started_ms: Some(old.started_ms), phase: crate::aether::mission_card::Phase::Working,
        observed_ms: new.started_ms,
    }).unwrap();
    *r.host.sessions.lock().unwrap() = Some(vec![old, new]);
    r.aether.mission_restarted("t-n1", "n2").unwrap();
    let tracked = r.aether.missions.lock().unwrap()[0].clone();
    assert_eq!(tracked.hosted, "n2");
    assert!(tracked.failed.is_none() && tracked.settled.is_none() && tracked.ready.is_none());
    assert_eq!(r.memory.mission_roster().1[0].hosted, "n2");
    {
        let mut sessions = r.host.sessions.lock().unwrap();
        let resumed = &mut sessions.as_mut().unwrap()[1];
        resumed.alive = false;
        resumed.exit_code = Some(0);
    }
    assert!(wait_for(|| r.aether.missions.lock().unwrap()[0].settled.is_some()));
    assert!(r.aether.missions.lock().unwrap()[0].failed.is_none(), "the previous abort is not part of the new watch");
    assert_eq!(r.host.write_attempts.load(Ordering::SeqCst), writes);
}

#[test]
fn silence_alone_cannot_promote_a_partial_commit_or_hide_a_later_exit() {
    let r = rig();
    r.aether.attach();
    assert!(dispatch_requested(&r, "partial", FOLLOW_MISSION).starts_with("Hecho."));
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))));
    let worktree = r.t.root.join("proj-worktrees/partial");
    std::fs::write(worktree.join("first"), "work in progress").unwrap();
    git(&worktree, &["add", "first"]);
    git(&worktree, &["commit", "-q", "-m", "partial"]);
    session_event(&r, crate::model::Kind::Prompt, |_| {});
    r.host.idle.store(0, Ordering::SeqCst);
    let before = r.host.listings.load(Ordering::SeqCst);
    assert!(wait_for(|| r.host.listings.load(Ordering::SeqCst) >= before + 3));
    r.host.idle.store(7_000, Ordering::SeqCst);
    assert!(wait_for(|| notices(&r, "partial").iter().any(|s| s.contains("silencio"))));
    assert!(!notices(&r, "partial").iter().any(|s| s.contains("Lista para integrar") || s.contains("/merge")));
    assert!(r.aether.inbox_missions().is_empty());
    assert!(r.aether.missions.lock().unwrap()[0].settled_ms.is_none(), "silence must not release a deferred batch");
    r.host.alive.store(false, Ordering::SeqCst);
    assert!(wait_for(|| notices(&r, "partial").iter().any(|s| s.contains("terminó (código 0)"))));
}

#[test]
fn a_delayed_turn_end_after_silence_needs_no_more_screen_output_and_new_work_withdraws_readiness() {
    use crate::model::Kind;
    let r = rig();
    r.aether.attach();
    assert!(dispatch_requested(&r, "delay", FOLLOW_MISSION).starts_with("Hecho."));
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))));
    let worktree = r.t.root.join("proj-worktrees/delay");
    std::fs::write(worktree.join("first"), "work in progress").unwrap();
    git(&worktree, &["add", "first"]);
    git(&worktree, &["commit", "-q", "-m", "partial"]);
    session_event(&r, Kind::Prompt, |_| {});
    r.host.idle.store(0, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(150));
    r.host.idle.store(7_000, Ordering::SeqCst);
    assert!(wait_for(|| notices(&r, "delay").len() == 1));
    assert!(notices(&r, "delay")[0].contains("silencio"));
    let pulse = |behind| r.store.note_mirror(crate::store::MirrorProgress {
        last_ok_ms: Some(crate::collector::now_ms()), live: true, behind,
    });
    pulse(2);
    session_event(&r, Kind::TurnEnd, |_| {});
    std::thread::sleep(Duration::from_millis(550));
    assert_eq!(notices(&r, "delay").len(), 1, "the observer still has newer events");
    pulse(0);
    assert!(wait_for(|| !r.aether.inbox_missions().is_empty()));
    assert!(wait_for(|| notices(&r, "delay").len() == 2));
    assert!(notices(&r, "delay")[1].contains("Lista para integrar"));
    r.host.idle.store(0, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(5));
    session_event(&r, Kind::Prompt, |_| {});
    assert!(wait_for(|| r.aether.inbox_missions().is_empty()));
    assert!(r.aether.missions.lock().unwrap()[0].settled.is_none());
    session_event(&r, Kind::Message, |e| e.text = Some("RAMA LISTA PARA INTEGRAR: no — falta validar".into()));
    session_event(&r, Kind::TurnEnd, |_| {});
    r.host.idle.store(7_000, Ordering::SeqCst);
    assert!(wait_for(|| notices(&r, "delay").len() == 3));
    let last = &notices(&r, "delay")[2];
    assert!(last.contains("no está lista") && !last.contains("/merge"), "{last}");
    assert!(r.aether.inbox_missions().is_empty());
    r.host.alive.store(false, Ordering::SeqCst);
}

#[test]
fn an_agent_that_waits_for_its_subagents_is_paused_and_its_end_is_told_once() {
    let r = rig();
    // As the app does: the watch goes on after its first notice only while AETHER is open.
    r.aether.attach();
    assert!(dispatch(&r, "pausa").starts_with("Hecho."));
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))));
    let worktree = r.t.root.join("proj-worktrees").join("pausa");
    std::fs::write(worktree.join("menu.css"), "nav { color: red }\n").unwrap();
    git(&worktree, &["add", "menu.css"]);
    git(&worktree, &["commit", "-q", "-m", "menu"]);
    if r.host.list().unwrap()[0].linked_session_id.is_none() { panic!("the rig links the terminal to its session"); }
    session_event(&r, crate::model::Kind::Prompt, |_| {});
    session_event(&r, crate::model::Kind::SubagentStart, |e| e.call_id = Some("child".into()));
    std::thread::sleep(Duration::from_millis(5));
    session_event(&r, crate::model::Kind::TurnEnd, |_| {});
    r.host.idle.store(0, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(150));
    r.host.idle.store(5_000, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(600));
    assert!(notices(&r, "pausa").is_empty(), "its sub-agent still works: {:?}", r.says());

    // The sub-agent ends, the agent closes its own turn: now it is an end, told once.
    r.host.idle.store(0, Ordering::SeqCst);
    session_event(&r, crate::model::Kind::SubagentEnd, |e| e.call_id = Some("child".into()));
    std::thread::sleep(Duration::from_millis(5));
    session_event(&r, crate::model::Kind::Prompt, |_| {});
    std::thread::sleep(Duration::from_millis(5));
    session_event(&r, crate::model::Kind::TurnEnd, |_| {});
    r.host.idle.store(5_000, Ordering::SeqCst);
    assert!(wait_for(|| !notices(&r, "pausa").is_empty()), "{:?}", r.says());
    assert_eq!(notices(&r, "pausa"), ["Misión «pausa» con Claude Code: el agente cerró su turno. Lista para integrar en main: 1 commit, 1 archivo.\nFalta la verificación completa de este commit. Para integrarla escribe /merge pausa."]);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(notices(&r, "pausa").len(), 1, "told once");

    // It moves its screen and goes quiet with nothing new: nothing to say. Then it works again: that is said.
    r.host.idle.store(0, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(200));
    r.host.idle.store(5_000, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(1_500));
    assert_eq!(notices(&r, "pausa").len(), 1, "the same result is not told again: {:?}", r.says());
    std::fs::write(worktree.join("more.css"), "a { color: red }\n").unwrap();
    git(&worktree, &["add", "more.css"]);
    git(&worktree, &["commit", "-q", "-m", "more"]);
    // The watcher can still be reading Git when the second commit lands. Keep the
    // terminal active until a poll sees it; a fixed sleep can miss that transition. One poll
    // may be the background discovery's, which reads the same host every two seconds.
    let before = r.host.active_polls.load(Ordering::SeqCst);
    r.host.idle.store(0, Ordering::SeqCst);
    assert!(wait_for(|| r.host.active_polls.load(Ordering::SeqCst) >= before + 3), "no active poll after the second commit");
    r.host.idle.store(5_000, Ordering::SeqCst);
    assert!(wait_for(|| notices(&r, "pausa").len() == 2), "{:?}", r.says());
    assert!(notices(&r, "pausa")[1].contains("Lista para integrar en main: 2 commits, 2 archivos."), "{:?}", notices(&r, "pausa"));
}

#[test]
fn with_the_missions_card_on_screen_the_chat_does_not_repeat_what_the_card_shows() {
    let r = rig();
    let shown = r.aether.console_events();
    *r.host.listed_program.lock().unwrap() = Some("gentle-shell");
    *r.host.tail.lock().unwrap() = vec!["waiting for input".into()];
    r.aether.set_launch_ack(Arc::new(|_: &SessionInfo| None));
    // Its own events prove that it took the task, and on which model.
    let store = r.store.clone();
    *r.host.on_write.lock().unwrap() = Some(Box::new(move |host: &Host, bytes: &[u8]| {
        if bytes == b"\r" {
            let mut event = crate::model::AgentEvent::new(crate::model::Agent::Claude, "radar-n1", crate::collector::now_ms(), crate::model::Kind::Prompt);
            event.model = Some("gemini-4-neon".into());
            store.push(event);
        } else {
            host.tail.lock().unwrap().push(format!("> {}", String::from_utf8_lossy(bytes)));
        }
    }));
    dispatch_gentle(&r, "neon", "antigravity/gemini-4-neon");
    assert!(wait_for(|| r.memory.audit_list(20).iter().any(|e| e.action_kind == "aether_task" && e.execution_status == "ok")), "the task was typed");
    std::thread::sleep(Duration::from_millis(400));
    let said = r.memory.conversation_turns("aether", 50).into_iter().chain(r.memory.conversation_turns("tui", 50)).map(|t| t.text).collect::<Vec<_>>();
    for repeated in ["Ya le pasé la tarea", "Modelo efectivo"] {
        assert!(!r.says().iter().chain(&said).any(|s| s.contains(repeated)), "{repeated}: {:?} {said:?}", r.says());
    }
    drop(shown);
}

/// 2026-12-26: «quiero que […] el agente vaya mostrando un poco su proceso»: also what an agent that was sent off does.
#[test]
fn the_missions_card_follows_its_agent_from_its_launch_to_its_result() {
    use crate::aether::{mission_card::Doing, ConsoleMessage};
    use crate::model::{Kind, Status};
    let r = rig();
    r.aether.attach();
    let shown = r.aether.console_events();
    assert!(dispatch(&r, "sigue").starts_with("Hecho."));
    let cards = std::cell::RefCell::new(Vec::new());
    let doing = |wanted: &dyn Fn(&Option<Doing>) -> bool| wait_for(|| {
        cards.borrow_mut().extend(shown.try_iter().filter_map(|m| if let ConsoleMessage::MissionCard { card, .. } = m { Some(card.doing) } else { None }));
        cards.borrow().last().is_some_and(wanted)
    });
    assert!(doing(&|now| *now == Some(Doing::Given)), "{:?}", cards.borrow());
    assert_eq!(cards.borrow()[0], Some(Doing::Opening), "the card comes with its launch");
    // Its screen moves while it works.
    r.host.idle.store(0, Ordering::SeqCst);
    session_event(&r, Kind::Prompt, |_| {});
    session_event(&r, Kind::ToolStart, |e| (e.tool, e.detail, e.call_id) = (Some("Bash".into()), Some("cargo test".into()), Some("c1".into())));
    let runs = |over: bool| move |now: &Option<Doing>| matches!(now, Some(Doing::Call(call))
        if call.by.is_none() && call.tool == "Bash" && call.on.as_deref() == Some("cargo test") && (call.over, call.failed) == (over, over));
    assert!(doing(&runs(false)), "{:?}", cards.borrow());
    let stages = r.memory.mission_roster().1;
    assert_eq!(stages.len(), 1);
    assert_eq!(stages[0].phase, crate::aether::mission_card::Phase::Verifying);
    assert_eq!(stages[0].created_ms, r.memory.mission_briefs()[0].created_ms, "stage identity keeps the pre-spawn mission creation time");
    assert_eq!(stages[0].host_started_ms, Some(2));
    session_event(&r, Kind::ToolEnd, |e| (e.tool, e.status, e.call_id) = (Some("Bash".into()), Some(Status::Error), Some("c1".into())));
    assert!(doing(&runs(true)), "{:?}", cards.borrow());
    assert_eq!(r.memory.mission_roster().1[0].phase, crate::aether::mission_card::Phase::Working);
    // Once its result is told the card says that result, and what it did before does not come back.
    std::thread::sleep(Duration::from_millis(5));
    session_event(&r, Kind::TurnEnd, |_| {});
    r.host.idle.store(5_000, Ordering::SeqCst);
    assert!(doing(&|now| now.is_none()), "{:?}", cards.borrow());
    std::thread::sleep(Duration::from_millis(300));
    assert!(doing(&|now| now.is_none()), "{:?}", cards.borrow());
}

/// A call that needs the user's permission did not begin: the card says what it waits for and, once it was given, the call.
#[test]
fn a_card_never_says_that_a_call_without_the_users_permission_runs() {
    use crate::aether::{mission_card::Doing, ConsoleMessage};
    use crate::model::Kind;
    let r = rig();
    r.aether.attach();
    let shown = r.aether.console_events();
    assert!(dispatch(&r, "permiso").starts_with("Hecho."));
    let last = std::cell::RefCell::new(None);
    let card = |wanted: &dyn Fn(&(Option<Doing>, bool)) -> bool| wait_for(|| {
        for message in shown.try_iter() { if let ConsoleMessage::MissionCard { card, .. } = message { *last.borrow_mut() = Some((card.doing, card.waiting)); } }
        last.borrow().as_ref().is_some_and(wanted)
    });
    let asks = |command: &str, ago: u64| for kind in [Kind::ToolStart, Kind::PermissionRequest] {
        session_event(&r, kind, |e| { e.ts -= ago; (e.tool, e.detail, e.call_id) = (Some("Bash".into()), Some(command.into()), Some(command.into())); });
    };
    assert!(card(&|(now, _)| *now == Some(Doing::Given)), "{last:?}");
    // Its question stands on a screen that does not move.
    session_event(&r, Kind::Prompt, |e| e.ts -= 6_000);
    asks("cargo publish", 5_000);
    assert!(card(&|(now, waiting)| *now == Some(Doing::Asks) && !waiting), "{last:?}");
    // A sub-agent of the same session goes on meanwhile.
    session_event(&r, Kind::ToolStart, |e| { e.ts -= 4_000; (e.actor_id, e.tool, e.call_id) = (Some("sub".into()), Some("Read".into()), Some("s1".into())); });
    std::thread::sleep(Duration::from_millis(100));
    assert!(card(&|(now, _)| *now == Some(Doing::Asks)), "{last:?}");
    // The user gives it: the program says nothing, and its screen moves. It runs since then, not since it asked.
    r.host.idle.store(0, Ordering::SeqCst);
    assert!(card(&|(now, _)| matches!(now, Some(Doing::Call(call)) if !call.over && call.on.as_deref() == Some("cargo publish")
        && call.ts + 4_000 > crate::collector::now_ms())), "{last:?}");
    // Asked just now: that same screen still draws the question.
    asks("git push", 0);
    assert!(card(&|(now, _)| *now == Some(Doing::Asks)), "{last:?}");
}

/// Codex and OpenCode start a call and never tell that it needs the user's permission: what they draw does.
#[test]
fn a_card_reads_on_the_screen_that_a_program_asks_for_the_users_permission() {
    use crate::aether::{mission_card::Doing, ConsoleMessage};
    use crate::model::Kind;
    let r = rig();
    r.aether.attach();
    let shown = r.aether.console_events();
    *r.host.listed_program.lock().unwrap() = Some("codex");
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "program": "codex", "task": "arregla el CSS", "slug": "pantalla"}))]);
    assert!(r.aether.say("lanza una misión con codex").unwrap().reply.starts_with("Para esto necesito tu OK"));
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    let last = std::cell::RefCell::new(None);
    let doing = |wanted: &dyn Fn(&Option<Doing>) -> bool| wait_for(|| {
        for message in shown.try_iter() { if let ConsoleMessage::MissionCard { card, .. } = message { *last.borrow_mut() = Some(card.doing); } }
        last.borrow().as_ref().is_some_and(wanted)
    });
    assert!(doing(&|now| *now == Some(Doing::Given)), "{last:?}");
    r.host.idle.store(0, Ordering::SeqCst);
    session_event(&r, Kind::Prompt, |_| {});
    session_event(&r, Kind::ToolStart, |e| (e.tool, e.detail, e.call_id) = (Some("shell".into()), Some("rm -rf target".into()), Some("c1".into())));
    let runs = |now: &Option<Doing>| matches!(now, Some(Doing::Call(call)) if !call.over);
    assert!(doing(&runs), "{last:?}");
    *r.host.screen.lock().unwrap() = Some(include_str!("../../../tests/fixtures/pty_wait/codex-approval.txt").lines().map(str::to_owned).collect());
    r.host.idle.store(5_000, Ordering::SeqCst);
    assert!(doing(&|now| *now == Some(Doing::Asks)), "{last:?}");
    r.host.idle.store(0, Ordering::SeqCst);
    assert!(doing(&runs), "{last:?}");
}

#[test]
fn a_live_question_without_a_link_or_tool_call_is_said_once_per_wait_and_never_answered() {
    use crate::aether::ConsoleMessage;
    let r = rig();
    r.aether.attach();
    let shown = r.aether.console_events();
    *r.host.listed_program.lock().unwrap() = Some("codex");
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "program": "codex", "task": "arregla el CSS", "slug": "opciones"}))]);
    assert!(r.aether.say("lanza una misión con codex").unwrap().reply.starts_with("Para esto necesito tu OK"));
    assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
    assert!(wait_for(|| shown.try_iter().any(|msg| matches!(msg, ConsoleMessage::MissionCard { card, .. }
        if card.doing == Some(crate::aether::mission_card::Doing::Given)))));
    let writes = r.host.write_attempts.load(Ordering::SeqCst);
    let mut sessions = r.host.list().unwrap();
    sessions[0].linked_session_id = None;
    // No busy sample even armed the idle completion check.
    sessions[0].idle_ms = Some(30_000);
    *r.host.sessions.lock().unwrap() = Some(sessions.clone());
    let dialog = vec!["Which SECRET folder?".into(), "› 1. Small".into(), " 2. Large".into(), "Enter to select".into()];
    let notices = std::cell::Cell::new(0);
    let waiting = std::cell::Cell::new(false);
    let read = || {
        for msg in shown.try_iter() {
            match msg {
                ConsoleMessage::MissionCard { card, .. } => waiting.set(card.waiting),
                ConsoleMessage::BackgroundSay(s) => {
                    assert!(!s.contains("SECRET") && !s.contains("Lista para integrar"), "{s}");
                    if s.contains("parece esperar una respuesta tuya") { notices.set(notices.get() + 1); }
                }
                _ => {}
            }
        }
        (waiting.get(), notices.get())
    };
    *r.host.screen.lock().unwrap() = Some(dialog.clone());
    assert!(wait_for(|| read() == (true, 1)));
    *r.host.sessions.lock().unwrap() = Some(vec![]);
    std::thread::sleep(Duration::from_millis(100));
    *r.host.sessions.lock().unwrap() = Some(sessions);
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(read(), (true, 1));
    *r.host.screen.lock().unwrap() = Some(vec!["›".into()]);
    assert!(wait_for(|| read() == (false, 1)));
    *r.host.screen.lock().unwrap() = Some(dialog);
    assert!(wait_for(|| read() == (true, 2)));
    assert!(r.aether.missions.lock().unwrap()[0].settled.is_none());
    assert_eq!(writes, r.host.write_attempts.load(Ordering::SeqCst));
    r.host.alive.store(false, Ordering::SeqCst);
    *r.host.sessions.lock().unwrap() = None;
}

/// What its agent does is followed after its result was told too: however that ends, the card does not go on saying it.
#[test]
fn a_card_whose_result_was_told_never_keeps_the_last_thing_its_agent_did() {
    use crate::aether::{mission_card::Doing, ConsoleMessage};
    use crate::model::{Kind, Status};
    for ending in ["closed", "stopped", "integrated"] {
        let r = rig();
        r.aether.attach();
        let shown = r.aether.console_events();
        assert!(dispatch(&r, "sigue").starts_with("Hecho."));
        let last = std::cell::RefCell::new(None);
        let doing = |wanted: &dyn Fn(&Option<Doing>) -> bool| wait_for(|| {
            for message in shown.try_iter() { if let ConsoleMessage::MissionCard { card, .. } = message { *last.borrow_mut() = Some(card.doing); } }
            last.borrow().as_ref().is_some_and(wanted)
        });
        let works_on = |command: &str| {
            r.host.idle.store(0, Ordering::SeqCst);
            session_event(&r, Kind::Prompt, |_| {});
            session_event(&r, Kind::ToolStart, |e| (e.tool, e.detail, e.call_id) = (Some("Bash".into()), Some(command.into()), Some(command.into())));
            assert!(doing(&|now| matches!(now, Some(Doing::Call(call)) if call.on.as_deref() == Some(command))), "{ending}: {last:?}");
        };
        assert!(doing(&|now| *now == Some(Doing::Given)), "{ending}: {last:?}");
        works_on("cargo test");
        session_event(&r, Kind::ToolEnd, |e| (e.tool, e.status, e.call_id) = (Some("Bash".into()), Some(Status::Ok), Some("cargo test".into())));
        std::thread::sleep(Duration::from_millis(5));
        session_event(&r, Kind::TurnEnd, |_| {});
        // Its screen moves for a few more looks: a silence with no work seen before it is no end.
        std::thread::sleep(Duration::from_millis(150));
        r.host.idle.store(5_000, Ordering::SeqCst);
        assert!(doing(&|now| now.is_none()), "its result: {ending}: {last:?}");
        // The user gives it more work in the same terminal, and it never gets to finish it.
        works_on("git status");
        if ending == "integrated" {
            std::fs::write(r.t.root.join("proj-worktrees").join("sigue").join("menu.css"), "nav{}\n").unwrap();
            r.aether.missions.lock().unwrap()[0].merged = Some("main".into());
        }
        if ending == "stopped" { r.aether.stop_all(); } else { r.host.alive.store(false, Ordering::SeqCst); }
        assert!(doing(&|now| now.is_none()), "{ending}: {last:?}");
    }
}

#[test]
fn a_mission_integrated_from_the_chat_is_not_told_again_when_its_terminal_closes() {
    for keep_worktree in [false, true] {
        let r = rig();
        r.aether.attach();
        assert!(dispatch(&r, "integrada").starts_with("Hecho."));
        assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))));
        let tree = r.t.root.join("proj-worktrees").join("integrada");
        std::fs::write(tree.join("menu.css"), "nav{}\n").unwrap();
        git(&tree, &["add", "menu.css"]);
        git(&tree, &["commit", "-q", "-m", "menu"]);
        session_event(&r, crate::model::Kind::Prompt, |_| {});
        std::thread::sleep(Duration::from_millis(5));
        session_event(&r, crate::model::Kind::TurnEnd, |_| {});
        r.host.idle.store(0, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(150));
        r.host.idle.store(5_000, Ordering::SeqCst);
        assert!(wait_for(|| notices(&r, "integrada").len() == 1), "{:?}", r.says());
        let branch = r.aether.missions.lock().unwrap()[0].request.plan.branch.clone();
        let repo = std::path::PathBuf::from(r.repo());
        git(&repo, &["merge", "-q", "--no-ff", "-m", "merge", &branch]);
        // Integrated and kept, the branch may be brought up to the base; integrated and cleaned, there is nothing to read.
        if keep_worktree { git(&tree, &["merge", "-q", "--ff-only", "main"]); } else { git(&repo, &["worktree", "remove", "--force", &tree.to_string_lossy()]); }
        r.host.alive.store(false, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(1_500));
        assert_eq!(notices(&r, "integrada").len(), 1, "{:?}", r.says());
    }
}

#[test]
fn work_an_agent_threw_away_after_its_notice_is_told() {
    let r = rig();
    r.aether.attach();
    assert!(dispatch(&r, "tirada").starts_with("Hecho."));
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))));
    let tree = r.t.root.join("proj-worktrees").join("tirada");
    std::fs::write(tree.join("menu.css"), "nav{}\n").unwrap();
    session_event(&r, crate::model::Kind::Prompt, |_| {});
    std::thread::sleep(Duration::from_millis(5));
    session_event(&r, crate::model::Kind::TurnEnd, |_| {});
    r.host.idle.store(0, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(150));
    r.host.idle.store(5_000, Ordering::SeqCst);
    assert!(wait_for(|| notices(&r, "tirada").len() == 1), "{:?}", r.says());
    assert!(notices(&r, "tirada")[0].contains("sin commitear"), "{:?}", r.says());
    std::fs::remove_file(tree.join("menu.css")).unwrap();
    r.host.alive.store(false, Ordering::SeqCst);
    assert!(wait_for(|| notices(&r, "tirada").len() == 2), "{:?}", r.says());
    assert!(notices(&r, "tirada")[1].contains("sin cambios"), "{:?}", notices(&r, "tirada"));
}

#[test]
fn launch_selection_facts_place_distinguishes_no_git_no_commits_and_normal_git_repos() {
    let r = rig();
    r.aether.enable_launch_selection();
    let no_git = r.t.root.join("carpeta-sin-git");
    std::fs::create_dir_all(&no_git).unwrap();
    let no_commits = r.t.root.join("repo-sin-commits");
    std::fs::create_dir_all(&no_commits).unwrap();
    git(&no_commits, &["init", "-q", "-b", "main"]);

    let no_git_str = no_git.to_string_lossy().into_owned();
    let no_commits_str = no_commits.to_string_lossy().into_owned();
    let normal_str = r.repo();

    // 1. start_agent: distinct honest warnings in Facts.place, never in danger; normal repo unchanged.
    for (folder, expected) in [
        (&normal_str, format!("directo en {normal_str}, sin rama aparte")),
        (&no_git_str, format!("directo en {no_git_str} (carpeta sin Git, sin rama aislada)")),
        (&no_commits_str, format!("directo en {no_commits_str} (repositorio Git sin commits todavía; trabaja directo en la carpeta sin rama aislada)")),
    ] {
        r.model(&[call("start_agent", serde_json::json!({"folder": folder, "program": "claude", "task": PARSER_TASK}))]);
        r.aether.say(PARSER_TASK).unwrap();
        let view = r.aether.launch_selection().unwrap();
        assert_eq!(view.facts.place, expected, "{folder}");
        assert!(view.facts.danger.is_empty(), "{folder}: {:?}", view.facts.danger);
        assert!(r.aether.cancel_launch_selection(&view.id));
    }

    // 2. dispatch_mission (isolation omitted): resolves seamlessly to picker with honest Facts.place and empty danger.
    for (folder, slug, expected) in [
        (&no_git_str, "sin-git", format!("directo en {no_git_str} (carpeta sin Git, sin rama aislada)")),
        (&no_commits_str, "sin-commits", format!("directo en {no_commits_str} (repositorio Git sin commits todavía; trabaja directo en la carpeta sin rama aislada)")),
    ] {
        r.model(&[call("dispatch_mission", serde_json::json!({"repo": folder, "program": "claude", "slug": slug, "task": PARSER_TASK}))]);
        r.aether.say("lanza un agente").unwrap();
        let view = r.aether.launch_selection().unwrap();
        assert_eq!(view.facts.place, expected, "{folder}");
        assert!(view.facts.danger.is_empty(), "{folder}: {:?}", view.facts.danger);
        r.aether.choose_launch_model(&view.id, "claude-opus-5-5").unwrap();
        assert!(r.aether.launch_chosen(&view.id, &[], None).unwrap().reply.starts_with("Hecho."));
    }
    assert_eq!(r.host.launches.lock().unwrap().len(), 2);
    r.aether.stop_all();
}

#[test]
fn mixed_batch_with_normal_git_repo_and_zero_commit_or_no_git_folder_prepares_both_without_rollback() {
    let r = rig();
    let no_git = r.t.root.join("notas-sin-git");
    std::fs::create_dir_all(&no_git).unwrap();
    let no_commits = r.t.root.join("repo-vacio");
    std::fs::create_dir_all(&no_commits).unwrap();
    git(&no_commits, &["init", "-q", "-b", "main"]);

    for (extra_folder, slug, expected_notice) in [
        (&no_git, "notas", super::tools::FOLDER_NOTICE),
        (&no_commits, "vacio", super::tools::NO_COMMITS_NOTICE),
    ] {
        r.model(&[call("batch_actions", serde_json::json!({"actions": [
            {"tool": "dispatch_mission", "args": {"repo": r.repo(), "program": "claude", "slug": format!("git-{slug}"), "task": "revisa el README"}},
            {"tool": "dispatch_mission", "args": {"repo": extra_folder, "program": "claude", "slug": slug, "task": "ordena los archivos"}},
        ]})), DONE.into()]);
        let q = r.aether.say("lanza los dos agentes").unwrap().reply;
        assert!(q.contains(&format!("git-{slug}")) && q.contains(expected_notice), "{slug}: {q}");
        assert!(r.aether.question_expires().is_some(), "batch must stay staged without rollback: {slug}");
        r.aether.say("no").unwrap();
    }
}

// The user can opt into a mission's news in the request that dispatches it.
const FOLLOW_MISSION: &str = "lanza una misión y mantenme al tanto";

fn followed_mission(r: &Rig, slug: &str) {
    assert!(dispatch_requested(r, slug, FOLLOW_MISSION).starts_with("Hecho."));
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))));
}

/// What the turn nobody wrote reads: what the user had asked for and, one by one, the news that opened it.
fn woken(r: &Rig) -> String {
    use crate::aether::waits::WAKE;
    assert!(wait_for(|| r.aether.wake_due()), "nothing brought the model back: {:?}", r.says());
    r.model(&[DONE.into()]);
    // The look-out may hold the turn for an instant, and `wake` gives way without a word.
    assert!(wait_for(|| !r.aether.wake().unwrap().reply.is_empty()), "its turn never opened");
    let prompts = r.script.prompts.lock().unwrap();
    let read = prompts.iter().rev().find_map(|prompt| prompt.rsplit_once(WAKE)).expect("the turn that opened by itself").0;
    // A test that calls the tool by itself wrote no message: nothing was asked for.
    let from = read.rfind("- Lo que había pedido").or_else(|| read.rfind("- No consta una petición suya"));
    read[from.expect("what the user had asked for")..].to_owned()
}

/// How many news it reads.
fn news(read: &str) -> usize { read.matches("\n- ").count() }

/// Whether something of this chat may still bring the model back.
fn following(r: &Rig) -> bool { r.aether.waits.following(None) }

/// Its terminal moves until the watch has seen it work.
fn works(r: &Rig) {
    let before = r.host.active_polls.load(Ordering::SeqCst);
    r.host.idle.store(0, Ordering::SeqCst);
    assert!(wait_for(|| r.host.active_polls.load(Ordering::SeqCst) >= before + 3), "the watch saw no work");
}

/// The agent takes a task, says `said` and closes its turn. Its terminal stays open.
fn agent_turn(r: &Rig, said: &str) {
    use crate::model::Kind;
    session_event(r, Kind::Prompt, |_| {});
    works(r);
    session_event(r, Kind::Message, |e| e.text = Some(said.into()));
    session_event(r, Kind::TurnEnd, |_| {});
    r.host.idle.store(5_000, Ordering::SeqCst);
}

#[test]
fn a_plain_dispatch_keeps_the_result_available_without_reopening_the_chat() {
    let r = rig();
    r.aether.attach();
    running_mission(&r, "sin-seguimiento");
    assert!(wait_for(|| !following(&r)), "delivery is not a promise to come back");
    agent_turn(&r, "Terminé el CSS.");
    assert!(wait_for(|| !notices(&r, "sin-seguimiento").is_empty()), "{:?}", r.says());
    assert!(!r.aether.wake_due() && !following(&r));
    let status = result(r.aether.run_tool(&Call {
        tool: "mission_status".into(), args: serde_json::json!({"mission": "sin-seguimiento"}),
    }, 16_000));
    let status: serde_json::Value = serde_json::from_str(&status).unwrap();
    assert_eq!(status["rows"][0]["slug"], "sin-seguimiento");
    assert!(!r.aether.wake_due() && !following(&r));
    r.host.alive.store(false, Ordering::SeqCst);
}

#[test]
fn the_end_of_a_mission_brings_the_model_back_with_the_last_words_of_its_agent() {
    let r = rig();
    r.aether.attach();
    followed_mission(&r, "vuelve");
    session_event(&r, crate::model::Kind::Message, |e| e.text = Some("Arreglé el menú.\nLa clave era sk-syntheticCredential987654321".into()));
    assert!(!r.aether.wake_due(), "its agent has not finished");
    r.host.alive.store(false, Ordering::SeqCst);
    let read = woken(&r);
    let told = notices(&r, "vuelve");
    assert_eq!(told.len(), 1, "shown once: {told:?}");
    assert_eq!(r.aether.history().iter().filter(|turn| turn.text == told[0]).count(), 1, "kept once");
    assert!(read.contains("lanza una misión") && read.contains(&format!("\n- {}", told[0].lines().next().unwrap())), "{read}");
    assert!(read.contains("  | Arreglé el menú.\n") && !read.contains("sk-synthetic"), "{read}");
    assert_eq!(news(&read), 1, "{read}");
    assert!(!r.aether.wake_due(), "one turn takes it");
}

/// In the chat of the product «cuando termine» asks to come back, and AETHER's own record says which branch is of the agent
/// that the request launched.
#[test]
fn a_request_that_waits_for_its_agent_comes_back_and_keeps_its_branch() {
    let mut r = rig_with_temp_handoffs();
    Arc::get_mut(&mut r.aether).unwrap().host_access = crate::aether::HostAccess::Interactive;
    r.aether.bind_conversation("tui");
    let _ = r.aether.me.set(Arc::downgrade(&r.aether));
    let order = "lanza un agente para arreglar el CSS y avísame cuando termine";
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "task": "arregla el CSS", "slug": "estilo"})), DONE.into()]);
    r.aether.say(order).unwrap();
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))), "{:?}", r.says());
    assert_eq!(confirmation_count(&r), 0);
    let branch = r.aether.missions.lock().unwrap()[0].request.plan.branch.clone();
    let launched = || r.aether.waits.launched_here(r.aether.conversation_key().as_ref());
    assert_eq!(launched(), [branch.clone()]);
    r.aether.say("¿Qué falta?").unwrap();
    assert!(launched().is_empty(), "the question launched none");
    session_event(&r, crate::model::Kind::Message, |e| e.text = Some("Arreglé el menú.".into()));
    r.host.alive.store(false, Ordering::SeqCst);
    let read = woken(&r);
    assert!(read.contains(order) && read.contains("  | Arreglé el menú.\n"), "{read}");
    assert_eq!(launched(), [branch], "its news go on with the order that launched it");
}

/// The report takes minutes of silence, and the agent closed its turn long before.
#[test]
fn the_model_is_back_when_the_agent_closes_its_turn_and_the_report_is_only_a_line() {
    use crate::model::Kind;
    let r = rig();
    r.aether.attach();
    assert!(dispatch_requested(&r, "pronto", "lanza una misión y avísame cuando termine").starts_with("Hecho."));
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))));
    session_event(&r, Kind::Prompt, |_| {});
    works(&r);
    session_event(&r, Kind::Message, |e| e.text = Some("Arreglé el menú.".into()));
    session_event(&r, Kind::TurnEnd, |_| {});
    r.host.idle.store(100, Ordering::SeqCst);
    let read = woken(&r);
    assert!(news(&read) == 1 && read.contains("\n- Misión «pronto» con Claude Code: el agente cerró su turno.") && read.contains("  | Arreglé el menú.\n"), "{read}");
    assert!(notices(&r, "pronto").is_empty(), "its report is still to come: {:?}", r.says());
    assert!(wait_for(|| !following(&r)), "nothing else brings the model back");
    r.host.idle.store(5_000, Ordering::SeqCst);
    assert!(wait_for(|| !notices(&r, "pronto").is_empty()), "{:?}", r.says());
    std::thread::sleep(Duration::from_millis(100));
    assert!(notices(&r, "pronto").len() == 1 && !r.aether.wake_due(), "{:?}", r.says());
    session_event(&r, Kind::Prompt, |_| {});
    works(&r);
    assert!(!following(&r), "a single requested result is not a subscription to the next task");
    r.host.alive.store(false, Ordering::SeqCst);
}

#[test]
fn the_end_of_a_mission_waits_in_the_chat_that_launched_it() {
    let r = rig();
    r.aether.bind_conversation("tui");
    // Not `attach`: its look-out takes the turn of a bound chat now and then, and another chat would not open.
    let _ = r.aether.me.set(Arc::downgrade(&r.aether));
    followed_mission(&r, "espera");
    r.aether.new_conversation().unwrap();
    r.host.alive.store(false, Ordering::SeqCst);
    let kept = || r.memory.conversation_turns("tui", 20).iter().filter(|turn| turn.text.starts_with("Misión «espera»")).count();
    assert!(wait_for(|| kept() == 1), "its line stays where it was asked for");
    assert!(notices(&r, "espera").is_empty() && !r.aether.wake_due(), "another chat is open");
    r.aether.resume_conversation("tui").unwrap();
    let read = woken(&r);
    assert!(read.matches("\n- Misión «").count() == 1 && read.contains("\n- Misión «espera» con Claude Code: "), "{read}");
    // Going to a new conversation ended what they had asked for in this one.
    assert!(read.contains("pregunta antes de hacer nada más"), "{read}");
}

/// An agent at rest has nothing to come back with, so nothing the model promises rests on it (`Aether::comes_back`).
#[test]
fn a_chat_counts_on_a_mission_only_while_its_agent_works() {
    let r = rig();
    r.aether.attach();
    assert!(!following(&r));
    followed_mission(&r, "cuenta");
    assert!(following(&r));
    for said in ["Primera vuelta.", "Segunda vuelta."] {
        agent_turn(&r, said);
        let read = woken(&r);
        assert!(news(&read) == 1 && read.contains("\n- Misión «cuenta» con Claude Code: ") && read.contains(&format!("  | {said}\n")), "{read}");
        assert!(wait_for(|| !following(&r)), "its result was told: {said}");
        // The user gives it more work in its terminal.
        session_event(&r, crate::model::Kind::Prompt, |_| {});
        works(&r);
        assert!(wait_for(|| following(&r)), "there is a result to wait for again: {said}");
    }
    r.host.alive.store(false, Ordering::SeqCst);
}

#[test]
fn the_end_of_a_mission_the_user_already_closed_is_only_a_line() {
    for (closed, said) in [("stopped", "la detuviste tú"), ("discarded", "La descartaste con /discard"), ("integrated", "ya se integró en tu árbol")] {
        let r = rig();
        r.aether.attach();
        followed_mission(&r, "cerrada");
        match closed {
            "stopped" => {
                ask(&r, "stop_agent", serde_json::json!({"target": "cerrada"}));
                assert!(r.aether.say("sí").unwrap().reply.starts_with("Hecho."));
            }
            "discarded" => r.aether.missions.lock().unwrap()[0].discarded = true,
            _ => r.aether.missions.lock().unwrap()[0].merged = Some("abc1234".into()),
        }
        r.host.alive.store(false, Ordering::SeqCst);
        assert!(wait_for(|| notices(&r, "cerrada").iter().any(|s| s.contains(said))), "{closed}: {:?}", r.says());
        assert!(wait_for(|| !following(&r)), "{closed}: no news arrived, and none are on their way");
        assert!(!r.aether.wake_due(), "{closed}");
    }
}

#[test]
fn a_pause_of_the_agent_is_only_a_line_and_its_end_brings_the_model_back() {
    let r = rig();
    r.aether.attach();
    followed_mission(&r, "pausada");
    let worktree = r.t.root.join("proj-worktrees/pausada");
    std::fs::write(worktree.join("first"), "work in progress").unwrap();
    git(&worktree, &["add", "first"]);
    git(&worktree, &["commit", "-q", "-m", "partial"]);
    session_event(&r, crate::model::Kind::Prompt, |_| {});
    works(&r);
    r.host.idle.store(7_000, Ordering::SeqCst);
    assert!(wait_for(|| notices(&r, "pausada").iter().any(|s| s.ends_with("Sigo pendiente de su resultado."))), "{:?}", r.says());
    assert!(!r.aether.wake_due() && following(&r), "its result is still to come");
    r.host.alive.store(false, Ordering::SeqCst);
    let read = woken(&r);
    assert!(news(&read) == 1 && read.contains("terminó (código 0)") && !read.contains("Sigo pendiente"), "{read}");
}

#[test]
fn a_question_of_the_agent_brings_the_model_back_only_with_its_words() {
    let r = rig();
    r.aether.attach();
    followed_mission(&r, "pregunta");
    // It asks for a permission, and its screen does not say which.
    *r.host.tail.lock().unwrap() = vec!["Working".into()];
    works(&r);
    session_event(&r, crate::model::Kind::PermissionRequest, |_| {});
    r.host.idle.store(5_000, Ordering::SeqCst);
    assert!(wait_for(|| r.says().iter().any(|s| s == "La misión «pregunta» con Claude Code parece esperar una respuesta tuya en su terminal.")), "{:?}", r.says());
    // It goes on, and stops at one that can be read.
    works(&r);
    *r.host.tail.lock().unwrap() = vec!["Allow edit to menu.css? (y/n)".into()];
    r.host.idle.store(5_000, Ordering::SeqCst);
    let read = woken(&r);
    assert!(news(&read) == 1 && read.contains("\n- La misión «pregunta» con Claude Code parece esperar una respuesta tuya en su terminal: «"), "{read}");
    assert!(read.contains("Allow edit to menu.css?"), "{read}");
    r.host.alive.store(false, Ordering::SeqCst);
}

#[test]
fn a_mission_under_comparison_is_only_a_line_and_the_report_of_the_pair_brings_the_model_back() {
    let r = rig_with_temp_handoffs();
    r.aether.attach();
    let question = r.aether.say(&format!("compara agentes en \"{}\" opus gpt-6.2-astra corrige el menú", r.repo())).unwrap().reply;
    assert!(question.contains("gpt-6.2-astra"), "{question}");
    r.aether.say("sí").unwrap();
    assert!(wait_for(|| r.says().iter().filter(|s| s.contains("Ya le pasé la tarea")).count() == 2), "{:?}", r.says());
    let ended = || r.says().iter().filter(|s| s.starts_with("Misión «") && s.contains("terminó (código 0)")).count();
    let mut sessions = r.host.list().unwrap();
    for (at, session) in (0..2).zip(["the first", "the second"]) {
        assert!(!r.aether.wake_due(), "{session} still works");
        (sessions[at].alive, sessions[at].exit_code) = (false, Some(0));
        *r.host.sessions.lock().unwrap() = Some(sessions.clone());
        assert!(wait_for(|| ended() == at + 1), "{session}: {:?}", r.says());
    }
    let read = woken(&r);
    assert!(news(&read) == 1 && read.contains("Veredicto:") && read.contains("corrige el menú"), "{read}");
    assert!(wait_for(|| !following(&r)), "the pair has nothing else to say");
}

#[test]
fn a_step_of_a_pipeline_is_only_a_line_and_the_end_of_the_pipeline_brings_the_model_back() {
    let r = rig_with_temp_handoffs();
    r.aether.attach();
    let question = ask(&r, "dispatch_pipeline", serde_json::json!({"repo": r.repo(), "base_branch": "main", "steps": [
        {"step_id": "a", "depends_on": [], "program": "claude", "objective": "arregla el CSS", "gate": "on_clean_commit", "worktree_mode": "fresh_worktree"},
    ]}));
    assert!(question.starts_with("Para esto necesito tu OK"), "{question}");
    r.aether.say("sí").unwrap();
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))), "{:?}", r.says());
    let plan = r.aether.missions.lock().unwrap()[0].request.plan.clone();
    std::fs::write(plan.path.join("menu.css"), "nav{}\n").unwrap();
    git(&plan.path, &["add", "menu.css"]);
    git(&plan.path, &["commit", "-q", "-m", "menu"]);
    r.host.alive.store(false, Ordering::SeqCst);
    let read = woken(&r);
    assert!(news(&read) == 1 && read.contains("\n- Pipeline ") && read.contains(" completado: "), "{read}");
    assert_eq!(notices(&r, &plan.slug).len(), 1, "its line shows: {:?}", r.says());
    assert!(wait_for(|| !following(&r)), "the pipeline has nothing else to say");
}

/// While an encargo runs it decides what follows each of its missions. One the user paused decides nothing, and the mission
/// it had left at work speaks for itself.
#[test]
fn a_mission_of_an_encargo_is_only_a_line_while_the_encargo_goes_on_from_it() {
    for paused in [false, true] {
        let r = rig_with_temp_handoffs();
        r.aether.attach();
        r.aether.set_quota_source(Arc::new(|| "## Quota\n- Claude Code: ventana 5h resta 90.0%\n- Codex: ventana 5h resta 90.0%\n".into()));
        let decisions = Mutex::new(VecDeque::from([
            serde_json::json!({"next": {"action": "launch", "program": "claude", "objective": "mide la caché", "area": "rendimiento"}}),
            serde_json::json!({"next": {"action": "finish", "summary": "La caché quedó medida"}}),
        ]));
        r.aether.workbenches.set_decide(Arc::new(move |_| Ok(decisions.lock().unwrap().pop_front().expect("nothing else to decide").to_string())));
        r.model(&[call("workbench_start", serde_json::json!({
            "repo": r.repo(), "base_branch": "main", "objective": "Mejora la caché", "kind": "mejora", "plan": ["medir la caché"],
        }))]);
        let question = r.aether.say(FOLLOW_MISSION).unwrap().reply;
        assert!(question.contains("Para esto necesito tu OK"), "{question}");
        r.aether.say("sí").unwrap();
        assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))), "{:?}", r.says());
        let slug = r.aether.missions.lock().unwrap()[0].request.plan.slug.clone();
        if paused { assert!(outcome(&r, "workbench_pause", serde_json::json!({})).contains("en pausa")); }
        r.host.alive.store(false, Ordering::SeqCst);
        let read = woken(&r);
        let (its_own, of_the_encargo) = (read.contains(&format!("\n- Misión «{slug}»")), read.contains(" terminado tras 1 iteraciones: La caché quedó medida"));
        assert_eq!((news(&read), its_own, of_the_encargo), (1, paused, !paused), "{read}");
        assert_eq!(notices(&r, &slug).len(), 1, "its line shows: {:?}", r.says());
        assert!(wait_for(|| !following(&r)), "nothing else is to come: paused {paused}");
    }
}

// A pipeline and an encargo go on for long. By then another chat may be open, or their own may have another name.

/// `rig_with_temp_handoffs` in a conversation the user can leave, with what the terminal reads.
fn in_a_chat() -> (Rig, crate::aether::console_queue::Receiver) {
    let r = rig_with_temp_handoffs();
    // Not `attach`: its look-out takes the turn of a bound chat now and then, and another chat would not open.
    let _ = r.aether.me.set(Arc::downgrade(&r.aether));
    r.aether.bind_conversation("tui");
    let console = r.aether.console_events();
    (r, console)
}

/// What the open chat showed by itself since the last look: lines, and the cards of new missions.
fn shown(console: &crate::aether::console_queue::Receiver) -> Vec<String> {
    use crate::aether::ConsoleMessage;
    console.try_iter().filter_map(|message| match message {
        ConsoleMessage::BackgroundSay(text) => Some(text),
        ConsoleMessage::MissionCard { card, launch: true } => Some(format!("card of {}", card.name)),
        _ => None,
    }).collect()
}

/// The lines of the conversation `id` that start with `start` and contain `part`.
fn kept(r: &Rig, id: &str, start: &str, part: &str) -> usize {
    r.memory.conversation_turns(id, 60).iter().filter(|turn| turn.text.starts_with(start) && turn.text.contains(part)).count()
}

/// A pipeline the user confirmed, one step after another, whose first agent has already committed its work.
fn pipeline(r: &Rig, ids: &[&str]) {
    let steps: Vec<_> = ids.iter().enumerate().map(|(at, id)| serde_json::json!({
        "step_id": id, "depends_on": at.checked_sub(1).map(|before| vec![ids[before]]).unwrap_or_default(), "program": "claude",
        "objective": "arregla el CSS", "gate": "on_clean_commit", "worktree_mode": "fresh_worktree",
    })).collect();
    ask(r, "dispatch_pipeline", serde_json::json!({"repo": r.repo(), "base_branch": "main", "steps": steps}));
    r.aether.say("sí").unwrap();
    wait_for_delivered_task(r);
    let worktree = r.aether.missions.lock().unwrap()[0].request.plan.path.clone();
    std::fs::write(worktree.join("menu.css"), "nav{}\n").unwrap();
    git(&worktree, &["add", "menu.css"]);
    git(&worktree, &["commit", "-q", "-m", "menu"]);
}

/// An encargo the user confirmed: its model launches one mission once `go` is set, and then takes it for done.
fn encargo(r: &Rig, go: &Arc<AtomicBool>) {
    r.aether.set_quota_source(Arc::new(|| "## Quota\n- Claude Code: ventana 5h resta 90.0%\n".into()));
    let decisions = Mutex::new(VecDeque::from([
        serde_json::json!({"next": {"action": "launch", "program": "claude", "objective": "mide la caché", "area": "rendimiento"}}),
        serde_json::json!({"next": {"action": "finish", "summary": "La caché quedó medida"}}),
    ]));
    let go = go.clone();
    r.aether.workbenches.set_decide(Arc::new(move |_| {
        assert!(wait_for(|| go.load(Ordering::SeqCst)));
        Ok(decisions.lock().unwrap().pop_front().expect("nothing else to decide").to_string())
    }));
    ask(r, "workbench_start", serde_json::json!({"repo": r.repo(), "base_branch": "main", "objective": "Mejora la caché", "kind": "mejora", "plan": ["medir la caché"]}));
    r.aether.say("sí").unwrap();
}

#[test]
fn a_later_step_of_a_pipeline_belongs_to_the_chat_that_confirmed_it() {
    let (r, console) = in_a_chat();
    pipeline(&r, &["uno", "dos"]);
    r.aether.new_conversation().unwrap();
    shown(&console);
    r.host.alive.store(false, Ordering::SeqCst);
    assert!(wait_for(|| kept(&r, "tui", "Pipeline ", " en pausa: ") == 1), "{:?}", r.memory.conversation_turns("tui", 60));
    assert!(["Misión «uno-", "Misión «dos-"].iter().all(|its| kept(&r, "tui", its, "") > 0), "{:?}", r.memory.conversation_turns("tui", 60));
    assert_eq!((shown(&console), r.aether.wake_due()), (vec![], false), "another chat is open");
    r.aether.resume_conversation("tui").unwrap();
    assert!(r.aether.wake_due());
}

#[test]
fn a_later_mission_of_an_encargo_belongs_to_the_chat_that_started_it() {
    let (r, console) = in_a_chat();
    let go = Arc::new(AtomicBool::new(false));
    encargo(&r, &go);
    r.aether.new_conversation().unwrap();
    shown(&console);
    go.store(true, Ordering::SeqCst);
    assert!(wait_for(|| !r.host.spawned.lock().unwrap().is_empty()));
    wait_for_delivered_task(&r);
    r.host.alive.store(false, Ordering::SeqCst);
    assert!(wait_for(|| kept(&r, "tui", "Encargo ", " terminado tras 1 ") == 1), "{:?}", r.memory.conversation_turns("tui", 60));
    assert!(kept(&r, "tui", "Misión «", "") > 0, "{:?}", r.memory.conversation_turns("tui", 60));
    assert_eq!((shown(&console), r.aether.wake_due()), (vec![], false), "another chat is open");
    r.aether.resume_conversation("tui").unwrap();
    assert!(r.aether.wake_due());
}

#[test]
fn what_goes_on_after_compacting_the_chat_speaks_in_the_new_one() {
    let compact = |r: &Rig| {
        r.model(&[r#"{"say":"Arreglamos el CSS."}"#.into()]);
        r.aether.compact_conversation().unwrap().new.id
    };
    let (r, console) = in_a_chat();
    pipeline(&r, &["uno"]);
    let id = compact(&r);
    shown(&console);
    r.host.alive.store(false, Ordering::SeqCst);
    let lines = std::cell::RefCell::new(Vec::new());
    let shows = |start: &str, part: &str| {
        lines.borrow_mut().extend(shown(&console));
        lines.borrow().iter().filter(|line| line.starts_with(start) && line.contains(part)).count()
    };
    assert!(wait_for(|| shows("Pipeline ", " completado: ") == 1) && shows("Misión «uno-", "") > 0, "{lines:?}");
    assert!(kept(&r, &id, "Pipeline ", " completado: ") == 1 && kept(&r, &id, "Misión «uno-", "") > 0, "{:?}", r.memory.conversation_turns(&id, 60));
    let known = |line: &String| ["Misión «uno-", "Pipeline ", "Ya le pasé la tarea"].iter().any(|its| line.starts_with(its));
    assert!(lines.borrow().iter().all(known), "{lines:?}");
    assert!(wait_for(|| r.aether.wake_due()));

    // An encargo may also be taken up again there.
    let (r, _console) = in_a_chat();
    encargo(&r, &Arc::new(AtomicBool::new(true)));
    wait_for_delivered_task(&r);
    let id = compact(&r);
    assert!(outcome(&r, "workbench_pause", serde_json::json!({})).contains("en pausa"));
    ask(&r, "workbench_resume", serde_json::json!({}));
    r.aether.say("sí").unwrap();
    r.host.alive.store(false, Ordering::SeqCst);
    assert!(wait_for(|| kept(&r, &id, "Encargo ", " terminado tras 1 ") == 1), "{:?}", r.memory.conversation_turns("tui", 60));
    assert!(wait_for(|| r.aether.wake_due()));
}

#[test]
fn agy_mission_with_visible_final_report_escapes_paused_silence_and_settles() {
    let r = rig();
    r.aether.attach();
    *r.host.listed_program.lock().unwrap() = Some("agy");
    assert!(dispatch_requested(&r, "agyfin", FOLLOW_MISSION).starts_with("Hecho."));
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))));
    let worktree = r.t.root.join("proj-worktrees/agyfin");
    std::fs::write(worktree.join("done.txt"), "ready\n").unwrap();
    git(&worktree, &["add", "done.txt"]);
    git(&worktree, &["commit", "-q", "-m", "done"]);
    session_event(&r, crate::model::Kind::Prompt, |_| {});
    r.host.idle.store(0, Ordering::SeqCst);
    let before = r.host.listings.load(Ordering::SeqCst);
    assert!(wait_for(|| r.host.listings.load(Ordering::SeqCst) >= before + 3));
    r.host.idle.store(7_000, Ordering::SeqCst);
    assert!(wait_for(|| notices(&r, "agyfin").iter().any(|s| s.contains("silencio"))), "{:?}", notices(&r, "agyfin"));
    assert!(r.aether.missions.lock().unwrap()[0].settled.is_none(), "paused before final report appears");

    // Once Antigravity's final report is visible above its idle composer, the watcher exits the paused loop and settles.
    *r.host.screen.lock().unwrap() = Some(vec![
        "Implementé el cambio y lo dejé commiteado.".into(),
        "RAMA LISTA PARA INTEGRAR: sí".into(),
        "".into(),
        ">".into(),
    ]);
    assert!(wait_for(|| r.aether.missions.lock().unwrap()[0].settled.is_some()), "visible final report must settle mission: {:?}", r.says());
    assert!(
        wait_for(|| notices(&r, "agyfin").iter().any(|s| s.contains("el agente cerró su turno") && s.contains("Lista para integrar"))),
        "{:?}",
        notices(&r, "agyfin")
    );
    r.host.alive.store(false, Ordering::SeqCst);
}
