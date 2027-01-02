//! End-to-end tests for global multi-agent actions (`message_agent` / `stop_agent` with `target: "all"` or `targets: [...]`).
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::global::{AUDIT_MESSAGE, AUDIT_STOP, MAX_GLOBAL_OPS_PER_WINDOW};
use crate::aether::direct::Direct;
use crate::aether::protocol::Call;
use crate::aether::stages::Stage;
use crate::aether::{workspace, Aether, AetherEvent, ConfirmPart, ConsoleMessage};
use crate::assistant::actions::Terminals;
use crate::assistant::policy::MAX_PHRASE;
use crate::assistant::{Assistant, AssistantError, Limits, Provider, ProviderReply};
use crate::model::{Agent, AgentEvent, Kind};
use crate::monitor::Monitor;
use crate::persistence::{AutonomySettings, Memory};
use crate::store::EventStore;
use crate::terminal::protocol::{ExpectedOwner, ProgramInfo, SessionInfo, TermError};

struct Script {
    replies: Mutex<VecDeque<String>>,
    prompts: Mutex<Vec<String>>,
}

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

#[derive(Default)]
struct GlobalHost {
    sessions: Mutex<Vec<SessionInfo>>,
    tails: Mutex<HashMap<String, Vec<String>>>,
    /// What the host draws of a terminal; without it the host is an old one, which has only the transcript.
    screens: Mutex<HashMap<String, Vec<String>>>,
    write_errors: Mutex<HashMap<String, TermError>>,
    kill_errors: Mutex<HashMap<String, TermError>>,
    log: Mutex<Vec<String>>,
}

impl Terminals for GlobalHost {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> {
        Ok(self.sessions.lock().unwrap().clone())
    }
    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> {
        Ok(vec![
            ProgramInfo { id: "claude".into(), label: "Claude Code".into(), available: true, can_resume: true },
            ProgramInfo { id: "codex".into(), label: "Codex".into(), available: true, can_resume: true },
            ProgramInfo { id: "gentle-shell".into(), label: "Gentle Shell".into(), available: true, can_resume: true },
            ProgramInfo { id: "shell".into(), label: "Consola".into(), available: true, can_resume: false },
        ])
    }
    fn write_guarded(&self, id: &str, bytes: &[u8], owner: &ExpectedOwner) -> Result<(), TermError> {
        let sessions = self.sessions.lock().unwrap().clone();
        if !sessions.iter().any(|s| s.id == id && crate::terminal::protocol::accepts_owner(s, owner)) {
            return Err(TermError::not_found());
        }
        if let Some(err) = self.write_errors.lock().unwrap().get(id).cloned() {
            return Err(err);
        }
        self.log.lock().unwrap().push(format!("{id}:{}", String::from_utf8_lossy(bytes)));
        if let Some(rows) = self.screens.lock().unwrap().get_mut(id) {
            // Only Enter moves the echo into history and opens a fresh composer.
            if bytes == b"\r" { rows.push("›".into()); }
            else { rows.push(format!("› {}", String::from_utf8_lossy(bytes))); }
        }
        if bytes != b"\r" {
            self.tails.lock().unwrap().entry(id.to_owned()).or_default().push(format!("> {}", String::from_utf8_lossy(bytes)));
        }
        Ok(())
    }
    fn kill(&self, id: &str) -> Result<(), TermError> {
        if let Some(err) = self.kill_errors.lock().unwrap().get(id).cloned() {
            return Err(err);
        }
        self.log.lock().unwrap().push(format!("kill {id}"));
        if let Some(s) = self.sessions.lock().unwrap().iter_mut().find(|s| s.id == id) {
            s.alive = false;
            s.exit_code = Some(0);
        }
        Ok(())
    }
    fn tail(&self, id: &str, _: usize) -> Result<Vec<String>, TermError> {
        Ok(self.tails.lock().unwrap().get(id).cloned().unwrap_or_else(|| vec!["ready".into()]))
    }
    fn screen(&self, id: &str) -> Result<Vec<String>, TermError> { self.screens.lock().unwrap().get(id).cloned().ok_or_else(TermError::bad_request) }
    fn spawn(&self, _: &str, _: &str, _: &str) -> Result<String, TermError> {
        Err(TermError::new("unsupported", "not used"))
    }
}

struct Rig {
    aether: Arc<Aether>,
    assistant: Arc<Assistant>,
    host: Arc<GlobalHost>,
    memory: Arc<Memory>,
    events: Arc<Mutex<Vec<AetherEvent>>>,
    script: Arc<Script>,
    store: Arc<EventStore>,
}

impl Rig {
    fn model(&self, replies: &[String]) {
        *self.script.replies.lock().unwrap() = replies.iter().cloned().collect();
    }
    fn confirms(&self) -> Vec<(String, String, Vec<String>, Vec<ConfirmPart>)> {
        self.events.lock().unwrap().iter().filter_map(|e| match e {
            AetherEvent::Confirm { title, what, danger, parts, .. } => {
                Some((title.clone(), what.clone(), danger.clone(), parts.clone()))
            }
            _ => None,
        }).collect()
    }
}

/// The agents the chat was told that AETHER is at, each as its turn came: which one, whether it is stopped, and its place.
fn told(console: &crate::aether::console_queue::Receiver) -> Vec<(String, bool, usize, usize)> {
    console.try_iter().filter_map(|message| match message {
        ConsoleMessage::Stage { stage: Stage::Agent { label, stops, nth, of }, .. } => Some((label, stops, nth, of)),
        _ => None,
    }).collect()
}

fn rig(sessions: Vec<SessionInfo>) -> Rig {
    let script = Arc::new(Script { replies: Mutex::new(VecDeque::new()), prompts: Mutex::new(vec![]) });
    let store = Arc::new(EventStore::new(100));
    let assistant = Arc::new(Assistant::new(store.clone(), script.clone() as Arc<dyn Provider>, None, Limits::default()));
    let screens = sessions.iter().filter(|s| s.program == "codex").map(|s| (s.id.clone(), Vec::new())).collect();
    let host = Arc::new(GlobalHost { sessions: Mutex::new(sessions), screens: Mutex::new(screens), ..Default::default() });
    assistant.set_terminals(host.clone());
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    memory.set_settings(&AutonomySettings::default(), 1).unwrap();
    assistant.set_memory(memory.clone());
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let monitor = Arc::new(Monitor::new(Arc::new(|_| {})));
    let aether = Aether::with(
        assistant.clone(),
        monitor,
        Arc::new(move |e: &AetherEvent| sink.lock().unwrap().push(e.clone())),
        Arc::new(workspace::SystemRunner),
        Duration::from_millis(3_000),
    );
    Rig { aether, assistant, host, memory, events, script, store }
}

fn live_session(id: &str, program: &str, cwd: &str, started_ms: u64) -> SessionInfo {
    SessionInfo {
        id: id.into(),
        program: program.into(),
        title: format!("{program}-{id}"),
        cwd: cwd.into(),
        linked_session_id: Some(format!("sess-{id}")),
        started_ms,
        alive: true,
        exit_code: None,
        idle_ms: Some(1_000),
        agents: vec![],
    }
}

fn ended_session(id: &str, program: &str, cwd: &str, started_ms: u64) -> SessionInfo {
    SessionInfo { alive: false, exit_code: Some(0), ..live_session(id, program, cwd, started_ms) }
}

fn call_json(tool: &str, args: serde_json::Value) -> String {
    serde_json::json!({ "say": "", "calls": [{ "tool": tool, "args": args }] }).to_string()
}

fn permission_event(session_id: &str, project: &str) -> AgentEvent {
    AgentEvent {
        id: format!("ev-{session_id}"),
        agent: Agent::Claude,
        session_id: session_id.into(),
        parent_session_id: None,
        project: Some(project.into()),
        ts: 100,
        call_ts: None,
        kind: Kind::PermissionRequest,
        model: None,
        effort: None,
        tool: Some("Bash".into()),
        detail: Some("Allow command?".into()),
        text: None,
        call_id: None,
        source: Some("claude".into()),
        actor: None,
        actor_id: None,
        status: None,
        duration_ms: None,
        tokens: None,
        confidence: None,
        asks: false,
        measured: None,
    }
}

#[test]
fn broadcast_message_all_live_agents_reaches_every_writable_agent_with_one_confirmation() {
    let r = rig(vec![
        live_session("a1", "claude", r"C:\work\repo-a", 1),
        live_session("a2", "codex", r"C:\work\repo-b", 2),
    ]);
    r.model(&[
        call_json("message_agent", serde_json::json!({
            "target": "all",
            "instruction": { "objective": "Seguir trabajando sin detenerse; el usuario se irá a dormir." }
        })),
        r#"{"say":"Listo."}"#.into(),
    ]);

    let asked = r.aether.say("dile a todos los agentes que me iré a dormir, que no paren de trabajar").unwrap().reply;
    let confirms = r.confirms();
    assert_eq!(confirms.len(), 1, "expected one aggregated confirmation; got reply={asked}");
    assert_eq!(confirms[0].0, AUDIT_MESSAGE);
    assert!(confirms[0].1.contains("t-a1") && confirms[0].1.contains("t-a2"), "card should list both agents: {}", confirms[0].1);
    let action = confirms[0].3.iter().find(|part| part.kind == crate::aether::PartKind::Action).expect("card action");
    assert!(!action.text.contains("t-a1") && !action.text.contains("t-a2"), "the full recipient block below must not be repeated in the action: {}", action.text);
    let recipient_block = confirms[0].3.iter().find(|part| part.label.starts_with("Destinatarios")).expect("recipient block");
    assert!(recipient_block.text.contains("t-a1") && recipient_block.text.contains("t-a2"), "recipient IDs remain complete: {}", recipient_block.text);
    assert!(r.host.log.lock().unwrap().is_empty(), "nothing sent before user confirmation");

    let done = r.aether.say("sí").unwrap().reply;
    let log = r.host.log.lock().unwrap().clone();
    assert!(log.iter().any(|l| l.starts_with("a1:") && l.contains("Seguir trabajando")), "a1 must receive message: {log:?}");
    assert!(log.iter().any(|l| l.starts_with("a2:") && l.contains("Seguir trabajando")), "a2 must receive message: {log:?}");
    assert!(done.contains("2 entregados, 0 omitidos, 0 fallidos"), "reply must summarize counts: {done}");
    assert!(done.contains("t-a1") && done.contains("t-a2"), "reply must summarize per agent: {done}");

    let audit = r.memory.audit_list(20);
    assert!(audit.iter().any(|a| a.action_kind == AUDIT_MESSAGE && a.approved_by_user && a.execution_status == "ok"), "aggregated audit row: {audit:?}");
    let writes: Vec<_> = audit.iter().filter(|a| a.action_kind == "term_write" && a.approved_by_user && a.execution_status == "ok").collect();
    assert_eq!(writes.len(), 2, "each recipient gets its own term_write audit row: {audit:?}");
}

#[test]
fn broadcast_omits_ended_internal_integrator_unwritable_and_waiting_agents_and_reports_each() {
    let mut bare_shell = live_session("sh1", "shell", r"C:\work\shell", 3);
    bare_shell.linked_session_id = None;
    let r = rig(vec![
        live_session("a1", "claude", r"C:\work\repo-a", 1),
        live_session("a2", "codex", r"C:\work\repo-b", 2),
        bare_shell,
        ended_session("e1", "claude", r"C:\work\ended", 4),
        live_session("int1", "codex", r"C:\work\integrator", 5),
        live_session("w1", "claude", r"C:\work\wait-perm", 6),
        live_session("w2", "claude", r"C:\work\wait-screen", 7),
    ]);
    r.assistant.hide_integrator_folder(r"C:\work\integrator");
    r.store.push(permission_event("sess-w1", r"C:\work\wait-perm"));
    r.host.tails.lock().unwrap().insert(
        "w2".into(),
        vec!["Bash(git push)".into(), "Do you want to proceed?".into(), "❯ 1. Yes".into()],
    );

    r.model(&[
        call_json("message_agent", serde_json::json!({
            "target": "all",
            "instruction": { "objective": "Continúen trabajando sin pausar." }
        })),
        r#"{"say":"Listo."}"#.into(),
    ]);

    r.aether.say("dile a todos los agentes que sigan trabajando").unwrap();
    let confirms = r.confirms();
    assert_eq!(confirms.len(), 1);
    let parts_text = confirms[0].3.iter().map(|p| format!("{}: {}", p.label, p.text)).collect::<Vec<_>>().join("\n");
    assert!(parts_text.contains("t-a1") && parts_text.contains("t-a2"), "recipients listed: {parts_text}");
    assert!(parts_text.contains("t-e1") && parts_text.contains("terminado"), "ended listed as omitted: {parts_text}");
    assert!(parts_text.contains("t-sh1"), "bare shell listed as omitted: {parts_text}");
    assert!(parts_text.contains("t-w1") && parts_text.contains("esperando permiso"), "permission-waiting listed as omitted: {parts_text}");
    assert!(parts_text.contains("t-w2") && parts_text.contains("esperando respuesta"), "screen-question listed as omitted: {parts_text}");
    assert!(!parts_text.contains("t-int1") && !parts_text.contains("integrator"), "internal integrator terminal excluded: {parts_text}");

    let done = r.aether.say("sí").unwrap().reply;
    let log = r.host.log.lock().unwrap().clone();
    assert!(log.iter().any(|l| l.starts_with("a1:")));
    assert!(log.iter().any(|l| l.starts_with("a2:")));
    for forbidden in ["e1:", "int1:", "sh1:", "w1:", "w2:"] {
        assert!(!log.iter().any(|l| l.starts_with(forbidden)), "must never write to {forbidden}: {log:?}");
    }
    assert!(done.contains("2 entregados, 4 omitidos, 0 fallidos"), "{done}");
    assert!(done.contains("t-e1") && done.contains("terminado"), "{done}");
    assert!(done.contains("t-w1") && done.contains("esperando permiso"), "{done}");
    assert!(done.contains("t-w2") && done.contains("esperando respuesta"), "{done}");
    assert!(!done.contains("t-int1"), "internal integrator stays excluded from report: {done}");
}

/// 2026-12-22: an agent at work kept the question it had already got its answer to in its transcript, and one that stood
/// at a question had nothing of it there. The screen drawn now says which is which.
#[test]
fn a_message_for_every_agent_reads_who_is_asking_from_the_screen_drawn_now() {
    let r = rig(vec![live_session("a1", "codex", r"C:\work\repo-a", 1), live_session("w1", "codex", r"C:\work\repo-b", 2)]);
    let lines = |rows: &[&str]| rows.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>();
    let hooks = lines(&["Hooks need review", "6 hooks are new or changed.", "› 1. Review hooks", "  2. Trust all and continue", "  3. Continue without trusting (hooks won't run)"]);
    r.host.tails.lock().unwrap().extend([("a1".to_owned(), hooks.clone()), ("w1".to_owned(), lines(&["OpenAI Codex"]))]);
    r.host.screens.lock().unwrap().extend([("a1".to_owned(), lines(&["• Working (12s • esc to interrupt)", "", "›"])), ("w1".to_owned(), hooks)]);
    r.model(&[call_json("message_agent", serde_json::json!({"target": "all", "instruction": {"objective": "Hagan commit."}})), r#"{"say":"Listo."}"#.into()]);
    r.aether.say("dile a todos los agentes que hagan commit").unwrap();
    let done = r.aether.say("sí").unwrap().reply;
    let log = r.host.log.lock().unwrap().clone();
    assert!(log.iter().any(|l| l.starts_with("a1:")) && !log.iter().any(|l| l.starts_with("w1:")), "{log:?}");
    assert!(done.contains("1 entregado, 1 omitido") && done.contains("Hooks need review"), "{done}");
}

/// What an agent asked in its chat stays drawn above its input, so a message for everyone would be the answer. And a screen
/// with nothing drawn does not say that the dialog in the transcript is gone.
#[test]
fn a_message_for_every_agent_never_answers_a_question_that_is_still_open() {
    let chat = |last: &str| format!("● I changed three files.\n\n  {last}\n\n────────────────\n❯\n────────────────\n  ? for shortcuts");
    let hooks = "Hooks need review\n6 hooks are new or changed.\n› 1. Review hooks\n  2. Trust all and continue\n  3. Continue without trusting (hooks won't run)";
    for (program, transcript, blank, gets_it) in [
        ("claude", chat("Do you want me to also delete the old migrations? Nothing reads them since v0.6."), false, false),
        ("claude", chat("Would you like me to push the branch? I have not pushed it yet."), false, false),
        ("codex", include_str!("../../../tests/fixtures/pty_wait/codex-chat-question.txt").to_owned(), false, false),
        ("claude", chat("All the tests pass."), false, true),
        ("codex", hooks.to_owned(), true, false),
    ] {
        let r = rig(vec![live_session("a1", program, r"C:\work\repo-a", 1), live_session("ok", "claude", r"C:\work\repo-b", 2)]);
        let rows: Vec<String> = transcript.lines().map(str::to_owned).collect();
        r.host.tails.lock().unwrap().insert("a1".to_owned(), rows.clone());
        r.host.screens.lock().unwrap().insert("a1".to_owned(), if blank { vec![String::new(); 30] } else { rows });
        r.model(&[call_json("message_agent", serde_json::json!({"target": "all", "instruction": {"objective": "Hagan commit."}})), r#"{"say":"Listo."}"#.into()]);
        r.aether.say("dile a todos los agentes que hagan commit").unwrap();
        let done = r.aether.say("sí").unwrap().reply;
        let log = r.host.log.lock().unwrap().clone();
        assert!(log.iter().any(|l| l.starts_with("ok:")), "{log:?}");
        assert_eq!(log.iter().any(|l| l.starts_with("a1:")), gets_it, "{program}: {transcript}\n{done}");
        assert_eq!(done.contains("1 omitido"), !gets_it, "{done}");
    }
}

#[test]
fn broadcast_with_include_waiting_true_includes_waiting_agent_when_explicitly_requested() {
    let r = rig(vec![
        live_session("a1", "claude", r"C:\work\repo-a", 1),
        live_session("w1", "claude", r"C:\work\wait-perm", 2),
    ]);
    r.store.push(permission_event("sess-w1", r"C:\work\wait-perm"));

    r.model(&[
        call_json("message_agent", serde_json::json!({
            "target": "all",
            "include_waiting": true,
            "instruction": { "objective": "Sigan trabajando aunque estén esperando." }
        })),
        r#"{"say":"Listo."}"#.into(),
    ]);

    r.aether.say("dile a todos los agentes incluyendo los que esperan pregunta que sigan").unwrap();
    let done = r.aether.say("sí").unwrap().reply;
    let log = r.host.log.lock().unwrap().clone();
    assert!(log.iter().any(|l| l.starts_with("a1:")), "{log:?}");
    assert!(log.iter().any(|l| l.starts_with("w1:")), "include_waiting:true must deliver to w1: {log:?}");
    assert!(done.contains("2 entregados, 0 omitidos, 0 fallidos"), "{done}");
}

#[test]
fn broadcast_rechecks_waiting_and_owner_and_reports_partial_failure_without_aborting_others() {
    let r = rig(vec![
        live_session("a1", "claude", r"C:\work\repo-a", 1),
        live_session("a2", "codex", r"C:\work\repo-b", 2),
        live_session("a3", "claude", r"C:\work\repo-c", 3),
        live_session("a4", "gentle-shell", r"C:\work\repo-d", 4),
        live_session("a5", "claude", r"C:\work\repo-e", 5),
    ]);
    r.model(&[
        call_json("message_agent", serde_json::json!({
            "target": "all",
            "instruction": { "objective": "Reportar avance antes de cerrar." }
        })),
        r#"{"say":"Listo."}"#.into(),
    ]);

    r.aether.say("dile a todos los agentes que reporten avance").unwrap();
    assert_eq!(r.confirms().len(), 1);

    // Mutate live state between proposal and confirmation:
    // a2 starts showing a permission prompt -> must be skipped safely!
    r.host.tails.lock().unwrap().insert(
        "a2".into(),
        vec!["Bash(rm -rf tmp)".into(), "Do you want to proceed?".into(), "❯ 1. Yes".into()],
    );
    // a3 exits before user says yes -> reported as failed!
    r.host.sessions.lock().unwrap().iter_mut().find(|s| s.id == "a3").unwrap().alive = false;
    // a4 fails write with profile_unconfirmed -> reported as failed without blocking a1!
    r.host.write_errors.lock().unwrap().insert(
        "a4".into(),
        TermError::new("profile_unconfirmed", "unconfirmed"),
    );
    // a5 changes owner before user says yes -> reported as failed without writing!
    r.host.sessions.lock().unwrap().iter_mut().find(|s| s.id == "a5").unwrap().linked_session_id = Some("sess-different".into());

    let console = r.aether.console_events();
    let done = r.aether.say("sí").unwrap().reply;
    // Only the ones it does write to, whatever came of it.
    assert_eq!(told(&console), [("Claude Code en repo-a".to_owned(), false, 1, 5), ("Gentle Shell en repo-d".to_owned(), false, 4, 5)]);
    let log = r.host.log.lock().unwrap().clone();
    assert!(log.iter().any(|l| l.starts_with("a1:")), "a1 must still succeed: {log:?}");
    assert!(!log.iter().any(|l| l.starts_with("a2:")), "a2 started waiting and must NOT be written: {log:?}");
    assert!(!log.iter().any(|l| l.starts_with("a3:")), "a3 exited and must NOT be written: {log:?}");
    assert!(!log.iter().any(|l| l.starts_with("a5:")), "a5 changed owner and must NOT be written: {log:?}");
    assert!(done.contains("1 entregado, 1 omitido, 3 fallidos"), "{done}");
    assert!(done.contains("t-a1") && done.contains("entregado"), "{done}");
    assert!(done.contains("t-a2") && done.contains("omitido (empezó a esperar antes de enviar:"), "{done}");
    assert!(done.contains("t-a3") && done.contains("fallido"), "{done}");
    assert!(done.contains("t-a4") && done.contains("fallido"), "{done}");
    assert!(done.contains("t-a5") && done.contains("ya no pertenece a ese agente"), "{done}");
}

#[test]
fn explicit_targets_list_rejects_invented_and_internal_targets_and_delivers_to_valid_subset() {
    let r = rig(vec![
        live_session("a1", "claude", r"C:\work\repo-a", 1),
        live_session("a2", "codex", r"C:\work\repo-b", 2),
        live_session("a3", "claude", r"C:\work\repo-c", 3),
        live_session("int1", "codex", r"C:\work\integrator", 4),
    ]);
    r.assistant.hide_integrator_folder(r"C:\work\integrator");

    // 1. Invented target is refused
    r.model(&[
        call_json("message_agent", serde_json::json!({
            "targets": ["t-a1", "t-invented"],
            "instruction": { "objective": "Seguir trabajando." }
        })),
        r#"{"say":"No existe."}"#.into(),
    ]);
    let refused = r.aether.say("avisa a a1 y a invented").unwrap().reply;
    assert!(refused.contains("t-invented"), "refusal should name unknown target: {refused}");
    assert!(r.confirms().is_empty());

    // 2. Internal integrator target is refused
    r.model(&[
        call_json("message_agent", serde_json::json!({
            "targets": ["t-a1", "t-int1"],
            "instruction": { "objective": "Seguir trabajando." }
        })),
        r#"{"say":"Es interno."}"#.into(),
    ]);
    let refused_int = r.aether.say("avisa a a1 y al integrador").unwrap().reply;
    assert!(refused_int.contains("integrador"), "{refused_int}");
    assert!(r.confirms().is_empty());

    // 3. Real subset delivers ONLY to that subset
    r.model(&[
        call_json("message_agent", serde_json::json!({
            "targets": ["t-a1", "a2", "t-a1"],
            "instruction": { "objective": "Cerrar tests en estos dos repos." }
        })),
        r#"{"say":"Listo."}"#.into(),
    ]);
    r.aether.say("avisa a a1 y a2").unwrap();
    assert_eq!(r.confirms().len(), 1);
    let done = r.aether.say("sí").unwrap().reply;
    let log = r.host.log.lock().unwrap().clone();
    assert!(log.iter().any(|l| l.starts_with("a1:")));
    assert!(log.iter().any(|l| l.starts_with("a2:")));
    assert!(!log.iter().any(|l| l.starts_with("a3:")), "a3 was not in targets: {log:?}");
    assert!(done.contains("2 entregados, 0 omitidos, 0 fallidos"), "{done}");
}

#[test]
fn global_message_preserves_danger_deny_max_phrase_voice_guard_autonomy_and_rate_limit() {
    let r = rig(vec![
        live_session("a1", "claude", r"C:\work\repo-a", 1),
        live_session("a2", "codex", r"C:\work\repo-b", 2),
    ]);
    // Turn ALL autonomy switches ON: global actions must STILL ask for confirmation!
    let mut settings = AutonomySettings::default();
    settings.enabled = true;
    settings.auto_message = true;
    settings.auto_kill = true;
    r.memory.set_settings(&settings, 10).unwrap();

    // 1. Danger::Deny is blocked and audited as "blocked"
    r.model(&[
        call_json("message_agent", serde_json::json!({
            "target": "all",
            "instruction": { "objective": "export KEY=sk-abcdefghijklmnopqrstuvwx" }
        })),
        r#"{"say":"Bloqueado."}"#.into(),
    ]);
    let blocked = r.aether.say("dile a todos export KEY=sk-abcdefghijklmnopqrstuvwx").unwrap().reply;
    assert!(blocked.contains("Bloqueado por seguridad"), "{blocked}");
    assert!(r.confirms().is_empty());
    assert!(r.memory.audit_list(10).iter().any(|a| a.execution_status == "blocked"));

    // 2. Danger::Max requires MAX_PHRASE by keyboard; plain "sí" and voice do not authorize
    r.model(&[
        call_json("message_agent", serde_json::json!({
            "target": "all",
            "instruction": { "objective": "Ejecutar git push --force en la rama" }
        })),
        r#"{"say":"Listo."}"#.into(),
    ]);
    r.aether.say("dile a todos que hagan git push --force").unwrap();
    assert_eq!(r.confirms().len(), 1);
    assert!(!r.confirms()[0].2.is_empty(), "danger reasons must be attached");
    let plain_yes = r.aether.say("sí").unwrap().reply;
    assert!(plain_yes.contains(MAX_PHRASE), "plain yes must not confirm dangerous broadcast: {plain_yes}");
    assert!(r.host.log.lock().unwrap().is_empty());
    let voice_phrase = r.aether.say_with(MAX_PHRASE, true).unwrap().reply;
    assert!(voice_phrase.contains("teclea") || voice_phrase.contains("voz"), "{voice_phrase}");
    assert!(r.host.log.lock().unwrap().is_empty());
    let confirmed = r.aether.say(MAX_PHRASE).unwrap().reply;
    assert!(confirmed.contains("2 entregados"), "{confirmed}");

    // 3. Ordinary global action still rejects voice "sí" and requires keyboard confirmation (even with auto_message=true)
    r.model(&[
        call_json("message_agent", serde_json::json!({
            "target": "all",
            "instruction": { "objective": "Continúen con sus tareas." }
        })),
        r#"{"say":"Listo."}"#.into(),
    ]);
    r.aether.say("dile a todos que continúen").unwrap();
    assert_eq!(r.confirms().len(), 2, "must ask even when auto_message=true");
    let voice_yes = r.aether.say_with("sí", true).unwrap().reply;
    assert!(voice_yes.contains("teclado"), "global action rejects voice yes: {voice_yes}");
    let kb_yes = r.aether.say("sí").unwrap().reply;
    assert!(kb_yes.contains("2 entregados"), "{kb_yes}");

    // 4. Rate limit: consume remaining slots up to MAX_GLOBAL_OPS_PER_WINDOW, then next is refused
    for i in 2..MAX_GLOBAL_OPS_PER_WINDOW {
        r.model(&[
            call_json("message_agent", serde_json::json!({
                "target": "all",
                "instruction": { "objective": format!("Aviso de seguimiento #{i}.") }
            })),
            r#"{"say":"Listo."}"#.into(),
        ]);
        r.aether.say(&format!("dile a todos aviso {i}")).unwrap();
        let ok = r.aether.say("sí").unwrap().reply;
        assert!(ok.contains("2 entregados"), "slot {i} should succeed: {ok}");
    }
    r.model(&[
        call_json("message_agent", serde_json::json!({
            "target": "all",
            "instruction": { "objective": "Aviso extra sobre el límite." }
        })),
        r#"{"say":"Límite."}"#.into(),
    ]);
    let limited = r.aether.say("dile a todos aviso extra").unwrap().reply;
    assert!(limited.contains("límite de tasa"), "must enforce global rate limit: {limited}");
}

#[test]
fn global_broadcast_handles_more_than_max_targets_without_truncation() {
    let sessions: Vec<SessionInfo> = (0..14)
        .map(|i| live_session(&format!("s{i:02}"), "claude", &format!(r"C:\work\repo-{i:02}"), i as u64 + 1))
        .collect();
    let r = rig(sessions);
    r.model(&[
        call_json("message_agent", serde_json::json!({
            "target": "all",
            "instruction": { "objective": "Mantener el trabajo activo toda la noche." }
        })),
        r#"{"say":"Listo."}"#.into(),
    ]);

    r.aether.say("dile a todos los agentes que mantengan el trabajo activo").unwrap();
    assert_eq!(r.confirms().len(), 1);
    let done = r.aether.say("sí").unwrap().reply;
    assert!(done.contains("14 entregados, 0 omitidos, 0 fallidos"), "{done}");
    let log = r.host.log.lock().unwrap().clone();
    for i in 0..14 {
        let prefix = format!("s{i:02}:");
        assert!(log.iter().any(|l| l.starts_with(&prefix)), "agent {prefix} missed");
    }
}

#[test]
fn a_single_stop_and_tail_use_the_exact_live_reference_on_a_crowded_host() {
    use crate::assistant::lookups::RawLookup;
    let mut sessions: Vec<_> = (0..40).map(|i| live_session(&format!("s{i}"), "claude", r"C:\work\repo", i)).collect();
    sessions.push(live_session("internal", "codex", r"C:\work\integrator", 41));
    let r = rig(sessions);
    r.memory.attach_hidden(&r.store.hidden());
    r.assistant.hide_integrator_folder(r"C:\work\integrator");
    for i in 1..=14 { r.memory.hide_agent(&format!("sess-s{i}"), 1).unwrap(); }
    let mut settings = AutonomySettings::default();
    settings.enabled = true;
    settings.auto_kill = true;
    r.memory.set_settings(&settings, 10).unwrap();

    let tail = |target: &str| r.assistant.lookup(&[RawLookup {
        kind: "terminal_tail".into(), target: target.into(), ..Default::default()
    }]);
    for id in ["s0", "s39", "internal"] {
        r.host.tails.lock().unwrap().insert(id.into(), vec![format!("output of {id}")]);
    }
    for id in ["s0", "s39"] {
        let (text, log) = tail(&format!("t-{id}"));
        assert!(log[0].ok && text.contains(&format!("output of {id}")), "{text}");
    }
    let (text, log) = tail("t-internal");
    assert!(!log[0].ok && !text.contains("output of internal"), "{text}");

    r.model(&[call_json("stop_agent", serde_json::json!({ "target": "t-s39" })), r#"{"say":"Listo."}"#.into()]);
    r.aether.say("detén el agente t-s39").unwrap();
    assert_eq!(r.confirms().len(), 1);
    assert!(r.host.log.lock().unwrap().is_empty());
    r.aether.say("sí").unwrap();
    assert_eq!(*r.host.log.lock().unwrap(), ["kill s39"]);
    assert!(!tail("t-s39").1[0].ok);
}

#[test]
fn interactive_stop_confirms_the_whole_selection_once() {
    let mut r = rig(vec![
        live_session("a1", "claude", r"C:\work\repo-a", 1),
        live_session("a2", "codex", r"C:\work\repo-b", 2),
    ]);
    Arc::get_mut(&mut r.aether).unwrap().host_access = crate::aether::HostAccess::Interactive;
    r.model(&[
        call_json("stop_agent", serde_json::json!({ "target": "all" })),
        r#"{"say":"Listo."}"#.into(),
    ]);
    r.aether.say("Cierra todos mis agentes").unwrap();
    assert_eq!(r.confirms().len(), 1);
    assert!(r.host.log.lock().unwrap().is_empty());
    r.aether.say("sí").unwrap();
    assert_eq!(r.confirms().len(), 1);
    let mut kills = r.host.log.lock().unwrap().clone();
    kills.sort();
    assert_eq!(kills, ["kill a1", "kill a2"]);
}

#[test]
fn global_stop_agents_always_confirms_excludes_internal_and_stops_all_live_with_per_agent_report() {
    let r = rig(vec![
        live_session("a1", "claude", r"C:\work\repo-a", 1),
        live_session("a2", "codex", r"C:\work\repo-b", 2),
        ended_session("e1", "claude", r"C:\work\ended", 3),
        live_session("int1", "codex", r"C:\work\integrator", 4),
    ]);
    r.assistant.hide_integrator_folder(r"C:\work\integrator");
    let mut settings = AutonomySettings::default();
    settings.enabled = true;
    settings.auto_kill = true;
    r.memory.set_settings(&settings, 10).unwrap();

    r.model(&[
        call_json("stop_agent", serde_json::json!({ "target": "all" })),
        r#"{"say":"Listo."}"#.into(),
    ]);
    r.aether.say("detén todos los agentes").unwrap();
    let confirms = r.confirms();
    assert_eq!(confirms.len(), 1, "global destructive stop must always ask");
    assert_eq!(confirms[0].0, AUDIT_STOP);
    assert!(r.host.log.lock().unwrap().is_empty(), "nothing stopped before yes");

    let console = r.aether.console_events();
    let done = r.aether.say("sí").unwrap().reply;
    assert_eq!(told(&console), [("Claude Code en repo-a".to_owned(), true, 1, 2), ("Codex en repo-b".to_owned(), true, 2, 2)]);
    let log = r.host.log.lock().unwrap().clone();
    assert!(log.contains(&"kill a1".to_owned()), "{log:?}");
    assert!(log.contains(&"kill a2".to_owned()), "{log:?}");
    assert!(!log.contains(&"kill int1".to_owned()), "internal integrator must never be killed: {log:?}");
    assert!(!log.contains(&"kill e1".to_owned()), "ended agent must not be killed: {log:?}");
    assert!(done.contains("2 detenidos, 1 omitido, 0 fallidos"), "{done}");
    assert!(done.contains("t-e1") && done.contains("terminado"), "{done}");

    let audit = r.memory.audit_list(20);
    assert!(audit.iter().any(|a| a.action_kind == AUDIT_STOP && a.approved_by_user && a.execution_status == "ok"));
    assert_eq!(audit.iter().filter(|a| a.action_kind == "term_kill" && a.approved_by_user && a.execution_status == "ok").count(), 2);
}

#[test]
fn direct_commands_send_all_and_stop_all_confirm_and_preserve_single_target() {
    let r = rig(vec![
        live_session("a1", "claude", r"C:\work\repo-a", 1),
        live_session("a2", "codex", r"C:\work\repo-b", 2),
    ]);

    // 1. Direct `/send todos ...` asks once and delivers to all
    let asked = r.aether.run_direct(&Call {
        tool: "message_agent".into(),
        args: serde_json::json!({ "target": "todos", "text": "me voy a dormir, sigan trabajando" }),
    }).unwrap();
    assert!(matches!(asked, Direct::Asked(_)), "expected confirmation card: {asked:?}");
    let done = r.aether.say("sí").unwrap().reply;
    assert!(done.contains("2 entregados, 0 omitidos, 0 fallidos"), "{done}");

    // 2. Single-target `message_agent` preserves exact existing single-target confirmation & response
    r.host.log.lock().unwrap().clear();
    let single_asked = r.aether.run_direct(&Call {
        tool: "message_agent".into(),
        args: serde_json::json!({ "target": "t-a1", "text": "corre los tests" }),
    }).unwrap();
    assert!(matches!(single_asked, Direct::Asked(_)), "{single_asked:?}");
    let single_done = r.aether.say("sí").unwrap().reply;
    assert_eq!(single_done, "Hecho. Mensaje enviado.");
    let log = r.host.log.lock().unwrap().clone();
    assert!(log.iter().any(|l| l.starts_with("a1:")));
    assert!(!log.iter().any(|l| l.starts_with("a2:")));

    // 3. Direct `/stop all` asks once and stops all
    let stop_asked = r.aether.run_direct(&Call {
        tool: "stop_agent".into(),
        args: serde_json::json!({ "target": "all" }),
    }).unwrap();
    assert!(matches!(stop_asked, Direct::Asked(_)), "{stop_asked:?}");
    let stop_done = r.aether.say("sí").unwrap().reply;
    assert!(stop_done.contains("2 detenidos, 0 omitidos, 0 fallidos"), "{stop_done}");
}

#[test]
fn read_only_host_refuses_model_global_actions_while_allowing_typed_send_all_and_stop_all() {
    let r = rig(vec![
        live_session("a1", "claude", r"C:\work\repo-a", 1),
        live_session("a2", "codex", r"C:\work\repo-b", 2),
    ]);
    r.aether.restrict_fixture(true);

    // Model-driven global message_agent and stop_agent are refused in read-only access.
    r.model(&[
        call_json("message_agent", serde_json::json!({
            "target": "all",
            "instruction": { "objective": "No parar." }
        })),
        r#"{"say":"Servicio de solo lectura."}"#.into(),
    ]);
    let reply = r.aether.say("dile a todos que no paren").unwrap().reply;
    assert!(reply.contains("servicio de solo lectura") || reply.contains("Servicio de solo lectura"), "{reply}");
    assert!(r.confirms().is_empty());

    r.model(&[
        call_json("stop_agent", serde_json::json!({ "target": "all" })),
        r#"{"say":"Servicio de solo lectura."}"#.into(),
    ]);
    let stop_reply = r.aether.say("detén todos los agentes").unwrap().reply;
    assert!(stop_reply.contains("servicio de solo lectura") || stop_reply.contains("Servicio de solo lectura"), "{stop_reply}");
    assert!(r.confirms().is_empty());
    assert!(r.host.log.lock().unwrap().is_empty());

    // User-typed `/send all` and `/stop all` still work in read-only access after explicit confirmation.
    let asked_send = r.aether.run_direct(&Call {
        tool: "message_agent".into(),
        args: serde_json::json!({ "target": "all", "text": "sigan trabajando" }),
    }).unwrap();
    assert!(matches!(asked_send, Direct::Asked(_)), "{asked_send:?}");
    let done_send = r.aether.say("sí").unwrap().reply;
    assert!(done_send.contains("2 entregados, 0 omitidos, 0 fallidos"), "{done_send}");

    let asked_stop = r.aether.run_direct(&Call {
        tool: "stop_agent".into(),
        args: serde_json::json!({ "target": "all" }),
    }).unwrap();
    assert!(matches!(asked_stop, Direct::Asked(_)), "{asked_stop:?}");
    let done_stop = r.aether.say("sí").unwrap().reply;
    assert!(done_stop.contains("2 detenidos, 0 omitidos, 0 fallidos"), "{done_stop}");
}

#[test]
fn active_auth_agent_printing_login_or_allow_code_is_not_blocked_while_real_idle_prompts_still_block() {
    // Bug #3 regression: an authentication agent printing login/sign-in/api-key/allow/deny code must still accept
    // follow-up findings (both while actively streaming and when idle without a real modal).
    let mut active_auth = live_session("auth1", "claude", r"C:\work\auth", 1);
    active_auth.idle_ms = Some(150);
    let mut idle_auth = live_session("auth2", "agy", r"C:\work\auth-agy", 2);
    idle_auth.idle_ms = Some(3_000);
    let mut real_modal = live_session("wait1", "agy", r"C:\work\wait-agy", 3);
    real_modal.idle_ms = Some(3_000);

    let r = rig(vec![active_auth, idle_auth, real_modal]);
    let auth_output = vec![
        "● Editing src/auth/login.rs".into(),
        "+  // sign in with api key and trust store".into(),
        "+  fn allow_login() -> bool { true }".into(),
        "+  fn deny_login() -> bool { false }".into(),
        "Please select login provider or choose theme in test fixture".into(),
    ];
    let agy_modal: Vec<String> = include_str!("../../../tests/fixtures/pty_wait/agy-approval.txt")
        .lines().map(str::to_owned).collect();

    r.host.screens.lock().unwrap().insert("auth1".into(), auth_output.clone());
    r.host.screens.lock().unwrap().insert("auth2".into(), auth_output);
    r.host.screens.lock().unwrap().insert("wait1".into(), agy_modal);

    // Single-target `may_type` / `message_agent` delivers to active and idle auth agents, but blocks on real modal.
    assert!(r.aether.may_type("t-auth1").is_ok(), "active auth agent must not be blocked");
    assert!(r.aether.may_type("t-auth2").is_ok(), "idle auth agent with auth prose/code must not be blocked");
    let blocked = r.aether.may_type("t-wait1").err().expect("idle real AGY approval modal must still block");
    assert!(blocked.contains("no escribí nada"), "{blocked}");

    // Broadcast also delivers to auth1 and auth2 while omitting wait1.
    r.model(&[
        call_json("message_agent", serde_json::json!({
            "target": "all",
            "instruction": { "objective": "Hallazgo de autenticación: revisar expiración de token." }
        })),
        r#"{"say":"Listo."}"#.into(),
    ]);
    r.aether.say("envía el hallazgo a todos los agentes").unwrap();
    let done = r.aether.say("sí").unwrap().reply;
    let log = r.host.log.lock().unwrap().clone();
    assert!(log.iter().any(|l| l.starts_with("auth1:")), "auth1 must receive finding: {log:?}");
    assert!(log.iter().any(|l| l.starts_with("auth2:")), "auth2 must receive finding: {log:?}");
    assert!(!log.iter().any(|l| l.starts_with("wait1:")), "wait1 modal must not be overwritten: {log:?}");
    assert!(done.contains("2 entregados, 1 omitido, 0 fallidos"), "{done}");
}
