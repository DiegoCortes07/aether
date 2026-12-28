//! The chat tools that hide and delete agents (odd/tasks/aether-agent-control.md, S5 and S4): a scripted model, a fake
//! terminal host and an in-memory database. Nothing here touches a file or a process.
use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::aether::dispatch::tools::{Mission, MissionRequest};
use crate::aether::dispatch::worktree::Plan;
use crate::aether::protocol::Call;
use crate::aether::{workspace, Aether, AetherEvent, ToolOutcome};
use crate::assistant::actions::Terminals;
use crate::assistant::{Assistant, AssistantError, Limits, Provider, ProviderReply};
use crate::model::{Agent, AgentEvent, Kind};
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
        Ok(ProviderReply { response: r, model: "script".into(), usage: None })
    }
}

/// A host with the terminals the test puts in it; it only records what it was asked to do.
struct Host { sessions: Mutex<Vec<SessionInfo>>, log: Mutex<Vec<String>> }
impl Terminals for Host {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> { Ok(self.sessions.lock().unwrap().clone()) }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> { Ok(vec![]) }
    fn write_guarded(&self, id: &str, bytes: &[u8], _: &ExpectedOwner) -> Result<(), TermError> {
        self.log.lock().unwrap().push(format!("write {id}:{}", String::from_utf8_lossy(bytes)));
        Ok(())
    }
    fn kill(&self, id: &str) -> Result<(), TermError> { self.log.lock().unwrap().push(format!("kill {id}")); Ok(()) }
    fn tail(&self, _: &str, _: usize) -> Result<Vec<String>, TermError> { Ok(vec![]) }
    fn spawn(&self, _: &str, _: &str, _: &str) -> Result<String, TermError> { Err(TermError::new("no", "no")) }
}

fn terminal(id: &str, linked: Option<&str>, alive: bool) -> SessionInfo {
    SessionInfo {
        id: id.into(), program: "claude".into(), title: "t".into(), cwd: "C:\\work\\proj".into(), linked_session_id: linked.map(str::to_owned),
        started_ms: 2, alive, exit_code: (!alive).then_some(0), idle_ms: Some(0), agents: vec![],
    }
}

struct Rig { aether: Arc<Aether>, host: Arc<Host>, memory: Arc<Memory>, store: Arc<EventStore>, script: Arc<Script>, events: Arc<Mutex<Vec<AetherEvent>>> }

fn rig() -> Rig {
    let script = Arc::new(Script { replies: Mutex::new(VecDeque::new()) });
    let store = Arc::new(EventStore::new(100));
    let assistant = Arc::new(Assistant::new(store.clone(), script.clone() as Arc<dyn Provider>, None, Limits::default()));
    let host = Arc::new(Host { sessions: Mutex::new(vec![]), log: Mutex::new(vec![]) });
    assistant.set_terminals(host.clone());
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    memory.set_settings(&AutonomySettings::default(), 1).unwrap();
    memory.attach_hidden(&store.hidden());
    assistant.set_memory(memory.clone());
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let aether = Aether::with(assistant, Arc::new(Monitor::new(Arc::new(|_| {}))), Arc::new(move |e: &AetherEvent| sink.lock().unwrap().push(e.clone())), Arc::new(workspace::SystemRunner), Duration::from_millis(100));
    Rig { aether, host, memory, store, script, events }
}

impl Rig {
    /// A session the observers know: in the store (what every listing reads) and in the database (what delete forgets).
    fn session(&self, id: &str, project: &str) {
        for (n, kind) in [Kind::SessionStart, Kind::Prompt, Kind::SessionEnd].into_iter().enumerate() {
            let mut e = AgentEvent::new(Agent::Claude, id, 1_000 + n as u64, kind);
            e.project = Some(project.to_owned());
            self.memory.observe(&e);
            self.store.push(e);
        }
    }
    fn run(&self, tool: &str, args: serde_json::Value) -> ToolOutcome { self.aether.run_tool(&Call { tool: tool.into(), args }, 8_000) }
    fn text(&self, tool: &str, args: serde_json::Value) -> String {
        match self.run(tool, args) { ToolOutcome::Result(t) => t, ToolOutcome::Ask(q) => panic!("unexpected question: {q}") }
    }
    /// The model calls `tool`; the answer is the question AETHER puts to the user.
    fn ask(&self, tool: &str, args: serde_json::Value) -> String {
        *self.script.replies.lock().unwrap() = [serde_json::json!({ "say": "", "calls": [{ "tool": tool, "args": args }] }).to_string()].into_iter().collect();
        self.aether.say("hazlo").unwrap().reply
    }
    fn tree(&self) -> String { self.text("agent_tree", serde_json::json!({})) }
    fn killed(&self) -> Vec<String> { self.host.log.lock().unwrap().clone() }
    fn audit(&self, kind: &str) -> Vec<String> { self.memory.audit_list(50).into_iter().filter(|e| e.action_kind == kind).map(|e| e.execution_status).collect() }
}

#[test]
fn hiding_an_agent_runs_at_once_audited_and_takes_it_out_of_aethers_listing() {
    let r = rig();
    r.session("s-ext", "proyecto-visible");
    r.session("s-other", "otro-proyecto");
    assert!(r.tree().contains("proyecto-visible"));
    let said = r.text("hide_agent", serde_json::json!({"session": "s-ext"}));
    assert!(said.starts_with("Oculté ") && said.contains("proyecto-visible") && said.contains("no borré nada"), "{said}");
    assert!(r.memory.is_agent_hidden("s-ext"));
    assert!(!r.tree().contains("proyecto-visible"), "AETHER's own listing no longer shows it");
    assert!(r.tree().contains("otro-proyecto"), "the others stay");
    assert!(!r.aether.assistant.events().iter().any(|e| e.session_id == "s-ext"));
    assert_eq!(r.audit("aether_hide_agent"), vec!["auto_ok"]);
    assert!(r.killed().is_empty(), "hide never stops anything");
    assert_eq!(r.memory.hidden_agents().len(), 1);
    assert!(r.memory.hidden_agents()[0].session_id == "s-ext" && !r.memory.hidden_agents()[0].deleted);
}

#[test]
fn hide_all_flags_every_radar_row_audited_reversible_and_stops_nothing() {
    use crate::aether::visibility::{hide_all, HideAll};
    let r = rig();
    r.session("s-a", "uno");
    r.session("s-b", "dos");
    r.memory.hide_agent("s-b", 3).unwrap();
    *r.host.sessions.lock().unwrap() = vec![terminal("h1", None, true)];
    let ids: Vec<String> = ["s-a", "s-b", "t-h1", "s-a", " ", ""].into_iter().map(str::to_owned).collect();
    let done = hide_all(&r.memory, &ids, 7);
    assert_eq!(done, HideAll { hidden: 2, already: 1, failed: 0, why: None }, "repeats and blanks skipped, the hidden one kept");
    assert!(r.memory.is_agent_hidden("s-a") && r.memory.is_agent_hidden("t-h1"));
    assert!(r.memory.hidden_agents().iter().all(|h| !h.deleted), "only hidden, nothing deleted");
    assert_eq!(r.audit("aether_hide_agent"), vec!["auto_ok", "auto_ok"], "one audit row per flag, as hide_agent writes");
    assert!(r.killed().is_empty(), "clearing the radar never stops a terminal");
    assert!(!r.aether.assistant.events().iter().any(|e| e.session_id == "s-a"));
    // Reversible: `/unhide` takes an unlinked terminal's flag back by its exact `t-` id.
    let said = r.text("unhide_agent", serde_json::json!({"session": "t-h1"}));
    assert!(said.starts_with("Volví a mostrar") && !r.memory.is_agent_hidden("t-h1"), "{said}");
    let invalid = hide_all(&r.memory, &["x\u{7}".to_owned()], 8);
    assert_eq!((invalid.hidden, invalid.failed), (0, 1));
    assert!(invalid.why.is_some());
}

#[test]
fn hidden_agents_lists_what_is_hidden_and_deleted_with_when() {
    let r = rig();
    assert!(r.text("hidden_agents", serde_json::json!({})).contains("\"rows\":[]"));
    r.session("s1", "uno");
    r.session("s2", "dos");
    r.text("hide_agent", serde_json::json!({"session": "s1"}));
    r.memory.delete_agent("s2", 9_000).unwrap();
    let v: serde_json::Value = serde_json::from_str(&r.text("hidden_agents", serde_json::json!({}))).unwrap();
    assert_eq!(v["state"], "hidden_agents");
    let rows = v["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{v}");
    let s1 = rows.iter().find(|x| x["sessionId"] == "s1").unwrap();
    let s2 = rows.iter().find(|x| x["sessionId"] == "s2").unwrap();
    assert_eq!(s1["deleted"], false);
    assert_eq!(s2["deleted"], true);
    assert_eq!(s2["hiddenAt"], 9_000);
    assert!(s1["hiddenAt"].as_u64().unwrap() > 0);
}

#[test]
fn what_is_hidden_is_named_by_its_terminal_its_events_or_its_record_and_what_runs_goes_first() {
    let r = rig();
    r.session("s-seen", "C:/work/visto");
    r.memory.observe(&{ let mut e = AgentEvent::new(Agent::Codex, "s-old", 500, Kind::SessionStart); e.project = Some("C:/work/viejo".into()); e });
    r.memory.observe(&AgentEvent::new(Agent::Codex, "s-old", 501, Kind::SessionEnd));
    let list = vec![terminal("h1", Some("s-link"), true), terminal("h2", None, false)];
    *r.host.sessions.lock().unwrap() = list.clone();
    for (id, at) in [("s-link", 10), ("t-h1", 11), ("t-h2", 20), ("s-seen", 30), ("s-old", 40), ("s-nobody", 50)] { r.memory.hide_agent(id, at).unwrap(); }
    r.memory.delete_agent("s-gone", 60).unwrap();
    let rows = r.aether.hidden_rows(&list);
    let said: Vec<_> = rows.iter().map(|h| (h.session.as_str(), h.terminal.as_deref(), h.agent.as_str(), h.project.as_deref(), h.hidden_at, h.deleted, h.alive)).collect();
    assert_eq!(said.len(), 6, "one row per agent, whatever flags it: {said:?}");
    assert_eq!((said[0].1, said[0].2, said[0].3, said[0].4, said[0].6), (Some("h1"), "claude", Some("C:\\work\\proj"), 11, true));
    // A record keeps its folder normalised: in lower case on Windows, as written elsewhere.
    let old = crate::assistant::norm("C:/work/viejo");
    assert_eq!(said[1], ("s-old", None, "codex", Some(old.as_str()), 40, false, false), "only its record knows it");
    assert_eq!(said[2], ("s-seen", None, "claude", Some("C:/work/visto"), 30, false, false));
    assert_eq!((said[3].1, said[3].6), (Some("h2"), false));
    assert_eq!(said[4], ("s-nobody", None, "", None, 50, false, false), "nothing names it: it is still listed");
    assert_eq!(said[5], ("s-gone", None, "", None, 60, true, false), "a deleted one says nothing but its id");
    let v: serde_json::Value = serde_json::from_str(&r.text("hidden_agents", serde_json::json!({}))).unwrap();
    assert_eq!((v["total"].as_u64(), v["rows"][0]["terminal"].as_str(), v["rows"][0]["alive"].as_bool()), (Some(6), Some("t-h1"), Some(true)), "{v}");
    assert_eq!((v["rows"][2]["agent"].as_str(), v["rows"][2]["project"].as_str()), (Some("claude"), Some("C:/work/visto")), "{v}");
    assert!(v["rows"][4].get("agent").is_none(), "{v}");
}

#[test]
fn unhiding_a_terminal_takes_back_every_flag_that_hides_it() {
    for named in ["t-h1", "s-link"] {
        let r = rig();
        *r.host.sessions.lock().unwrap() = vec![terminal("h1", Some("s-link"), true)];
        for id in ["t-h1", "s-link", "s-other"] { r.memory.hide_agent(id, 5).unwrap(); }
        let said = r.text("unhide_agent", serde_json::json!({ "session": named }));
        assert!(said.starts_with("Volví a mostrar") && !said.contains("actividad reciente"), "{said}");
        assert!(!r.memory.is_agent_hidden("t-h1") && !r.memory.is_agent_hidden("s-link"), "{named}");
        assert!(r.memory.is_agent_hidden("s-other"), "nothing else comes back");
    }
}

#[test]
fn opening_a_hidden_terminal_shows_it_again_and_a_visible_or_deleted_one_changes_nothing() {
    let r = rig();
    *r.host.sessions.lock().unwrap() = vec![terminal("h1", Some("s-link"), true), terminal("h2", None, true), terminal("h3", None, true)];
    for id in ["t-h1", "s-link"] { r.memory.hide_agent(id, 5).unwrap(); }
    r.memory.delete_agent("t-h3", 6).unwrap();
    assert_eq!(r.aether.show_terminal("h1").unwrap().map(|s| s.id), Some("h1".to_owned()));
    assert!(!r.memory.is_agent_hidden("t-h1") && !r.memory.is_agent_hidden("s-link"));
    assert_eq!(r.audit("aether_unhide_agent"), vec!["auto_ok", "auto_ok"], "audited as /unhide is");
    assert!(r.aether.show_terminal("h2").unwrap().is_none(), "it was not hidden");
    assert!(r.aether.show_terminal("h3").unwrap().is_none() && r.memory.is_agent_hidden("t-h3"), "a deleted one stays deleted");
    assert!(r.aether.show_terminal("h9").unwrap().is_none());
    assert!(r.killed().is_empty(), "nothing was written to the host");
}

#[test]
fn unhide_agent_shows_it_again_and_refuses_what_was_not_hidden() {
    let r = rig();
    r.session("s1", "uno");
    r.text("hide_agent", serde_json::json!({"session": "s1"}));
    let said = r.text("unhide_agent", serde_json::json!({"session": "s1"}));
    assert!(said.starts_with("Volví a mostrar") && !r.memory.is_agent_hidden("s1"), "{said}");
    assert!(r.tree().contains("uno"));
    assert_eq!(r.audit("aether_unhide_agent"), vec!["auto_ok"]);
    let again = r.text("unhide_agent", serde_json::json!({"session": "s1"}));
    assert!(again.starts_with("refused:") && again.contains("no está entre los agentes ocultos") && again.contains("hidden_agents"), "{again}");
}

#[test]
fn an_agent_nobody_holds_is_refused_in_spanish_and_nothing_changes() {
    let r = rig();
    r.session("real", "uno");
    for (tool, args, why) in [
        ("hide_agent", serde_json::json!({"session": "inventado"}), "no encuentro ningún agente «inventado»"),
        ("hide_agent", serde_json::json!({}), "falta decir a qué agente"),
        ("hide_agent", serde_json::json!({"target": "t-ghost"}), "no encuentro la terminal «t-ghost»"),
        ("delete_agent", serde_json::json!({"session": "inventado"}), "no encuentro ningún agente «inventado»"),
        ("delete_agent", serde_json::json!({"target": "t-ghost"}), "terminal_agents"),
        ("delete_agent", serde_json::json!({}), "falta decir a qué agente"),
    ] {
        let out = r.text(tool, args.clone());
        assert!(out.starts_with("refused:") && out.contains(why), "{tool} {args} -> {out}");
    }
    assert!(r.memory.hidden_agents().is_empty(), "no refusal flagged anything");
    assert!(r.killed().is_empty());
    assert!(r.aether.pending.lock().unwrap().is_none(), "no question was opened");
}

#[test]
fn deleting_an_external_agent_asks_naming_it_then_forgets_only_what_radar_stored() {
    let r = rig();
    r.session("s-ext", "proyecto-ext");
    let q = r.ask("delete_agent", serde_json::json!({"session": "s-ext"}));
    assert!(q.starts_with("Para esto necesito tu OK: voy a borrar "), "{q}");
    for part in ["proyecto-ext", "olvidar lo que Radar guardó", "registros", "resúmenes de herramientas", "recibos de verificación", "NO borro archivos de otras herramientas", "transcripciones", "ni toco procesos que Radar no inició"] {
        assert!(q.contains(part), "{part} missing from: {q}");
    }
    assert!(!q.contains("detener su terminal"), "an external agent has no terminal to stop: {q}");
    assert!(r.memory.hidden_agents().is_empty(), "asking deletes nothing");
    assert!(r.aether.say_with("sí", true).unwrap().reply.starts_with("Por seguridad"), "not by voice");
    assert!(r.memory.hidden_agents().is_empty());

    let done = r.aether.say("sí").unwrap().reply;
    assert!(done.starts_with("Hecho. ") && done.contains("1 registros") && done.contains("no toqué transcripciones ni configuración"), "{done}");
    assert!(r.killed().is_empty(), "an external agent's process is never touched");
    let flagged = r.memory.hidden_agents();
    assert_eq!(flagged.len(), 1);
    assert!(flagged[0].session_id == "s-ext" && flagged[0].deleted);
    assert!(!r.tree().contains("proyecto-ext"));
    let audit = r.memory.audit_list(50);
    assert!(audit.iter().any(|e| e.action_kind == "aether_delete_agent" && e.approved_by_user && e.execution_status == "ok"));
}

#[test]
fn a_no_to_the_delete_question_leaves_everything_as_it_was() {
    let r = rig();
    r.session("s-ext", "proyecto-ext");
    r.ask("delete_agent", serde_json::json!({"session": "s-ext"}));
    let answer = r.aether.say("no").unwrap().reply;
    assert!(!answer.starts_with("Hecho"), "{answer}");
    assert!(r.memory.hidden_agents().is_empty() && !r.memory.is_agent_hidden("s-ext"));
    assert!(r.killed().is_empty());
    assert!(r.tree().contains("proyecto-ext"));
}

#[test]
fn deleting_an_internal_agent_stops_its_terminal_then_forgets_it() {
    let r = rig();
    r.session("s-int", "proyecto-int");
    r.host.sessions.lock().unwrap().push(terminal("h1", Some("s-int"), true));
    // The same agent by terminal ref, terminal id or its session id is one agent.
    for name in ["t-h1", "h1", "s-int"] {
        let q = r.ask("delete_agent", serde_json::json!({"target": name}));
        assert!(q.contains("detener su terminal (y todo lo que inició)") && q.contains("t-h1") && q.contains("proyecto-int"), "{name}: {q}");
        assert!(r.killed().is_empty() && r.memory.hidden_agents().is_empty(), "{name}: nothing before the yes");
        r.aether.say("no").unwrap();
    }
    r.ask("delete_agent", serde_json::json!({"target": "t-h1"}));
    let done = r.aether.say("sí").unwrap().reply;
    assert!(done.contains("etuve la terminal t-h1") && done.contains("sigue listada como terminada"), "{done}");
    assert_eq!(r.killed(), vec!["kill h1"]);
    assert!(r.memory.hidden_agents().iter().any(|h| h.session_id == "s-int" && h.deleted));
}

#[test]
fn deleting_an_internal_agent_that_already_ended_does_not_stop_anything() {
    let r = rig();
    r.session("s-int", "proyecto-int");
    r.host.sessions.lock().unwrap().push(terminal("h1", Some("s-int"), false));
    r.ask("delete_agent", serde_json::json!({"session": "s-int"}));
    let done = r.aether.say("sí").unwrap().reply;
    assert!(done.contains("ya había terminado"), "{done}");
    assert!(r.killed().is_empty(), "an exited terminal is not killed again");
    assert!(r.memory.hidden_agents().iter().any(|h| h.deleted));
}

/// bandeja S2: the Bandeja lists a mission that settled and waits for the user (failed, or with a branch ready to
/// integrate), newest first; a running one, a merged one, a discarded one and one settled with nothing to integrate stay out.
#[test]
fn the_bandeja_lists_settled_missions_that_failed_or_left_a_ready_branch_and_nothing_else() {
    use crate::aether::dispatch::tools::{MissionOutcome, Ready};
    let r = rig();
    let mission = |id: &str, settled_ms: Option<u64>| Mission {
        request: MissionRequest {
            web_policy: crate::aether::mission_web::Policy::No,
            id: id.into(), plan: Plan { repo: "r".into(), path: format!("p-{id}").into(), branch: format!("aether/{id}"), slug: id.into(), commit_base: "deadbee".into(), source_branch: Some("main".into()), folder_reason: None },
            program: "claude".into(), label: "Claude Code".into(), reason: "r".into(), task: "t".into(), note: None, launch: Default::default(), recommended: None, in_words: false, motive: None, shared_images: Vec::new(),
        },
        hosted: format!("h-{id}"), started_ms: 1, settled: settled_ms.map(|_| "terminó".into()), failed: None, merged: None, discarded: false, settled_ms, ready: None,
    };
    let ready = Ready { base: "main".into(), ahead: 2, behind: 1, files: vec!["a.rs".into()] };
    let mut failed = mission("fallida", Some(10));
    failed.failed = Some("429 · sin cuota".into());
    let mut lista = mission("lista", Some(20));
    lista.ready = Some(ready.clone());
    let mut merged = mission("integrada", Some(30));
    merged.ready = Some(ready.clone());
    merged.merged = Some("cafe123".into());
    let mut discarded = mission("descartada", Some(40));
    discarded.failed = Some("timeout".into());
    discarded.discarded = true;
    let running = mission("corriendo", None);
    let quiet = mission("sin-nada", Some(50));
    r.aether.missions.lock().unwrap().extend([failed, lista, merged, discarded, running, quiet]);
    let notes = r.aether.inbox_missions();
    let listed: Vec<(&str, &MissionOutcome)> = notes.iter().map(|n| (n.slug.as_str(), &n.outcome)).collect();
    assert_eq!(listed, [("lista", &MissionOutcome::Ready(ready)), ("fallida", &MissionOutcome::Failed("429 · sin cuota".into()))]);
    assert_eq!((notes[0].branch.as_str(), notes[0].hosted.as_str(), notes[0].settled_ms), ("aether/lista", "h-lista", 20));
}

#[test]
fn an_agent_is_also_found_by_mission_slug_and_a_gone_mission_terminal_is_refused() {
    let r = rig();
    r.session("s-mis", "mision-proj");
    r.host.sessions.lock().unwrap().push(terminal("h9", Some("s-mis"), true));
    r.aether.missions.lock().unwrap().push(Mission {
        request: MissionRequest {
            web_policy: crate::aether::mission_web::Policy::No,
            id: "abc123".into(), plan: Plan { repo: "r".into(), path: "p".into(), branch: "aether/x".into(), slug: "arreglo".into(), commit_base: "deadbee".into(), source_branch: Some("main".into()), folder_reason: None },
            program: "claude".into(), label: "Claude Code".into(), reason: "r".into(), task: "t".into(), note: None, launch: Default::default(), recommended: None, in_words: false, motive: None, shared_images: Vec::new(),
        },
        hosted: "h9".into(), started_ms: 1, settled: None, failed: None, merged: None, discarded: false, settled_ms: None, ready: None,
    });
    assert!(r.text("hide_agent", serde_json::json!({"mission": "arreglo"})).starts_with("Oculté "));
    assert!(r.memory.is_agent_hidden("s-mis"));
    r.host.sessions.lock().unwrap().clear();
    let gone = r.text("delete_agent", serde_json::json!({"target": "abc123"}));
    assert!(gone.starts_with("refused:") && gone.contains("ya no está en el host"), "{gone}");
}

#[test]
fn a_terminal_without_a_linked_session_cannot_be_hidden_but_can_be_stopped_by_delete() {
    let r = rig();
    r.host.sessions.lock().unwrap().push(terminal("h2", None, true));
    let hide = r.text("hide_agent", serde_json::json!({"target": "t-h2"}));
    assert!(hide.starts_with("refused:") && hide.contains("todavía no tiene una sesión observada"), "{hide}");
    let q = r.ask("delete_agent", serde_json::json!({"target": "t-h2"}));
    assert!(q.contains("no hay nada guardado que olvidar") && q.contains("detener su terminal"), "{q}");
    let done = r.aether.say("sí").unwrap().reply;
    assert!(done.contains("etuve la terminal t-h2") && done.contains("no tenía sesión observada"), "{done}");
    assert_eq!(r.killed(), vec!["kill h2"]);
    assert!(r.memory.hidden_agents().is_empty());
}

#[test]
fn the_prompt_documents_the_visibility_tools_and_how_the_user_asks() {
    for tool in ["hide_agent", "unhide_agent", "hidden_agents", "delete_agent"] {
        assert!(crate::aether::RULES.contains(&format!("\"tool\":\"{tool}\"")), "{tool} missing from RULES");
    }
    for part in ["oculta el agente", "ya no quiero ver", "borra", "qué tengo oculto", "no borra archivos de otras herramientas", "sin confirmación"] {
        assert!(crate::aether::RULES.contains(part), "{part} missing from RULES");
    }
}
