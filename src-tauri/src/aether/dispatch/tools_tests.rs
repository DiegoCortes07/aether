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
use crate::assistant::actions::Terminals;
use crate::assistant::{Assistant, AssistantError, Limits, Provider, ProviderReply};
use crate::monitor::Monitor;
use crate::persistence::{AutonomySettings, Memory};
use crate::store::EventStore;
use crate::terminal::protocol::{ExpectedOwner, ProgramInfo, SessionInfo, TermError};

struct Script { replies: Mutex<VecDeque<String>> }
impl Provider for Script {
    fn name(&self) -> &'static str { "agy" }
    fn model(&self) -> String { "script".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, _: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> {
        let mut q = self.replies.lock().unwrap();
        let r = if q.len() > 1 { q.pop_front().unwrap() } else { q.front().cloned().unwrap_or_default() };
        Ok(ProviderReply { response: r, model: "script".into() })
    }
}

/// A host whose new terminals are quiet (ready for their first instruction) and alive until told otherwise.
struct Host {
    log: Mutex<Vec<String>>,
    spawned: Mutex<Vec<(String, String)>>,
    alive: AtomicBool,
    idle: AtomicU64,
    fail_spawn: AtomicBool,
    tail: Mutex<Vec<String>>,
}
impl Terminals for Host {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> {
        Ok(self.spawned.lock().unwrap().iter().map(|(id, cwd)| SessionInfo {
            id: id.clone(), program: "claude".into(), title: "t".into(), cwd: cwd.clone(), linked_session_id: Some(format!("radar-{id}")),
            started_ms: 2, alive: self.alive.load(Ordering::SeqCst), exit_code: (!self.alive.load(Ordering::SeqCst)).then_some(0),
            idle_ms: Some(self.idle.load(Ordering::SeqCst)), agents: vec![],
        }).collect())
    }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> {
        Ok(vec![
            ProgramInfo { id: "claude".into(), label: "Claude Code".into(), available: true, can_resume: true },
            ProgramInfo { id: "codex".into(), label: "Codex".into(), available: true, can_resume: true },
            ProgramInfo { id: "agy".into(), label: "Antigravity CLI".into(), available: false, can_resume: false },
            ProgramInfo { id: "shell".into(), label: "Consola".into(), available: true, can_resume: false },
        ])
    }
    fn write_guarded(&self, id: &str, bytes: &[u8], _: &ExpectedOwner) -> Result<(), TermError> {
        self.log.lock().unwrap().push(format!("{id}:{}", String::from_utf8_lossy(bytes)));
        Ok(())
    }
    fn kill(&self, id: &str) -> Result<(), TermError> { self.log.lock().unwrap().push(format!("kill {id}")); Ok(()) }
    fn tail(&self, _: &str, _: usize) -> Result<Vec<String>, TermError> { Ok(self.tail.lock().unwrap().clone()) }
    fn spawn(&self, program: &str, cwd: &str, _: &str) -> Result<String, TermError> {
        if self.fail_spawn.load(Ordering::SeqCst) { return Err(TermError::new("spawn_failed", "no")); }
        let id = format!("n{}", self.spawned.lock().unwrap().len() + 1);
        self.log.lock().unwrap().push(format!("spawn {program} {cwd}"));
        self.spawned.lock().unwrap().push((id.clone(), cwd.to_owned()));
        Ok(id)
    }
}

struct Rig { aether: Arc<Aether>, host: Arc<Host>, memory: Arc<Memory>, events: Arc<Mutex<Vec<AetherEvent>>>, script: Arc<Script>, t: TempRepo }
impl Rig {
    fn says(&self) -> Vec<String> {
        self.events.lock().unwrap().iter().filter_map(|e| if let AetherEvent::Say { text, .. } = e { Some(text.clone()) } else { None }).collect()
    }
    fn model(&self, replies: &[String]) { *self.script.replies.lock().unwrap() = replies.iter().cloned().collect(); }
    fn repo(&self) -> String { self.t.repo.to_string_lossy().into_owned() }
}

fn rig() -> Rig {
    let t = temp_repo();
    let script = Arc::new(Script { replies: Mutex::new(VecDeque::new()) });
    let assistant = Arc::new(Assistant::new(Arc::new(EventStore::new(100)), script.clone() as Arc<dyn Provider>, None, Limits::default()));
    let host = Arc::new(Host { log: Mutex::new(vec![]), spawned: Mutex::new(vec![]), alive: AtomicBool::new(true), idle: AtomicU64::new(5_000), fail_spawn: AtomicBool::new(false), tail: Mutex::new(vec!["ready".into()]) });
    assistant.set_terminals(host.clone());
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    memory.set_settings(&AutonomySettings::default(), 1).unwrap();
    memory.aether_add_root(&t.root.to_string_lossy(), 2).unwrap();
    assistant.set_memory(memory.clone());
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let monitor = Arc::new(Monitor::new(Arc::new(|_| {})));
    let aether = Aether::with(assistant, monitor, Arc::new(move |e: &AetherEvent| sink.lock().unwrap().push(e.clone())), Arc::new(workspace::SystemRunner), Duration::from_millis(3_000));
    *aether.settle.lock().unwrap() = Settle { active_ms: 40, idle_ms: 400, max_ms: 60_000 };
    Rig { aether, host, memory, events, script, t }
}

fn call(tool: &str, args: serde_json::Value) -> String {
    serde_json::json!({ "say": "", "calls": [{ "tool": tool, "args": args }] }).to_string()
}
const DONE: &str = r#"{"say":"Listo."}"#;

fn wait_for(cond: impl Fn() -> bool) -> bool {
    for _ in 0..600 { if cond() { return true; } std::thread::sleep(Duration::from_millis(15)); }
    false
}

fn result(outcome: ToolOutcome) -> String {
    match outcome { ToolOutcome::Result(text) => text, ToolOutcome::Ask(q) => panic!("unexpected question: {q}") }
}

#[test]
fn recommend_agent_suggests_among_the_programs_the_host_can_start() {
    let r = rig();
    let ui = result(r.aether.run_tool(&Call { tool: "recommend_agent".into(), args: serde_json::json!({"task": "arregla el CSS del menú"}) }, 4_000));
    let ui: serde_json::Value = serde_json::from_str(&ui).unwrap();
    assert_eq!(ui["program"], "claude");
    assert_eq!(ui["fallback"], false);
    let docs: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "recommend_agent".into(), args: serde_json::json!({"task": "documenta el README"}) }, 4_000))).unwrap();
    assert_eq!(docs["fallback"], true, "agy is unavailable on this host: {docs}");
    assert_ne!(docs["program"], "agy");
    assert!(docs["reason"].as_str().unwrap().contains("no está disponible"));
    assert!(result(r.aether.run_tool(&Call { tool: "recommend_agent".into(), args: serde_json::json!({}) }, 4_000)).starts_with("refused:"));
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
    for part in [worktree.to_string_lossy().as_ref(), "rama aether/menu-css-", "los cambios sin commitear de tu árbol no entran", "Claude Code", "interfaz", "«arregla el CSS del menú»"] {
        assert!(q.contains(part), "{part} missing from: {q}");
    }
    assert!(!worktree.exists() && r.host.log.lock().unwrap().is_empty(), "asking creates nothing");
    assert!(r.aether.say_with("sí", true).unwrap().reply.starts_with("Por seguridad"), "not by voice");
    assert!(!worktree.exists());

    let done = r.aether.say("sí").unwrap().reply;
    assert!(done.starts_with("Hecho. Creé el worktree ") && done.contains("tu árbol y tus terminales no se tocan"), "{done}");
    assert!(worktree.join("README.md").is_file());
    assert!(git(&worktree, &["branch", "--show-current"]).starts_with("aether/menu-css-"));
    assert!(wait_for(|| r.host.log.lock().unwrap().len() >= 3), "{:?}", r.host.log.lock().unwrap());
    assert_eq!(*r.host.log.lock().unwrap(), vec![format!("spawn claude {}", worktree.to_string_lossy()), "n1:arregla el CSS del menú".to_string(), "n1:\r".to_string()]);
    let audit = r.memory.audit_list(20);
    assert!(audit.iter().any(|e| e.action_kind == "aether_dispatch_mission" && e.approved_by_user && e.execution_status == "ok"));
    assert!(audit.iter().any(|e| e.action_kind == "term_spawn" && e.approved_by_user));
    assert!(audit.iter().any(|e| e.action_kind == "aether_task" && e.execution_status == "ok"));

    // The agent works, commits and leaves a file uncommitted; then its terminal ends.
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))));
    r.host.idle.store(0, Ordering::SeqCst);
    std::fs::write(worktree.join("menu.css"), "nav { color: red }\n").unwrap();
    git(&worktree, &["add", "menu.css"]);
    git(&worktree, &["commit", "-q", "-m", "menu"]);
    std::fs::write(worktree.join("notes.md"), "pendiente\n").unwrap();
    std::thread::sleep(Duration::from_millis(100));
    r.host.alive.store(false, Ordering::SeqCst);
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Misión «menu-css»"))), "{:?}", r.says());
    let report = r.says().into_iter().find(|s| s.starts_with("Misión «menu-css»")).unwrap();
    for part in ["el agente terminó", "menu.css añadido", "notes.md nuevo sin commitear", "nada se integró en tu árbol"] {
        assert!(report.contains(part), "{part} missing from: {report}");
    }
    assert_eq!(git(&r.t.repo, &["status", "--porcelain"]), user_status, "the user's tree never changed");
    assert_eq!(git(&r.t.repo, &["branch", "--show-current"]), user_branch);

    let status: serde_json::Value = serde_json::from_str(&result(r.aether.run_tool(&Call { tool: "mission_status".into(), args: serde_json::json!({"mission": "menu-css"}) }, 8_000))).unwrap();
    let row = &status["rows"][0];
    assert_eq!(row["slug"], "menu-css");
    assert!(row["state"].as_str().unwrap().contains("terminó"));
    assert!(row["diff"].as_str().unwrap().contains("menu.css"));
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
        (serde_json::json!({"repo": r.repo()}), "necesita una tarea"),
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
    for tool in ["recommend_agent", "dispatch_mission", "mission_status"] {
        assert!(crate::aether::RULES.contains(&format!("\"tool\":\"{tool}\"")), "{tool} missing from RULES");
    }
    assert!(crate::aether::RULES.contains("aislado en su rama"));
}

/// Dispatches one mission with `slug` and approves it.
fn dispatch(r: &Rig, slug: &str) -> String {
    r.model(&[call("dispatch_mission", serde_json::json!({"repo": r.repo(), "task": "arregla el CSS", "slug": slug}))]);
    let q = r.aether.say("lanza una misión").unwrap().reply;
    if q.starts_with("refused") || !q.starts_with("Para esto necesito tu OK") { return q; }
    r.aether.say("sí").unwrap().reply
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
    assert!(dispatch(&r, "pregunta").starts_with("Hecho."));
    assert!(wait_for(|| r.says().iter().any(|s| s.starts_with("Ya le pasé la tarea"))));
    // It works, then stops at a permission prompt.
    r.host.idle.store(0, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(150));
    *r.host.tail.lock().unwrap() = vec!["Allow edit to menu.css? (y/n)".into()];
    r.host.idle.store(5_000, Ordering::SeqCst);
    assert!(wait_for(|| r.says().iter().any(|s| s.contains("parece esperar una respuesta tuya"))), "{:?}", r.says());
    assert!(!r.says().iter().any(|s| s.starts_with("Misión «pregunta»")), "waiting is not done");
    // The user answers; it works again and then goes quiet for real.
    *r.host.tail.lock().unwrap() = vec!["done".into()];
    r.host.idle.store(0, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(150));
    r.host.idle.store(5_000, Ordering::SeqCst);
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
