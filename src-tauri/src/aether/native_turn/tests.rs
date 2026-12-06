//! Native turns through a REAL bridge: the fake runner is a client of the same authenticated IPC the CLI's relay uses.
use super::super::*;
use super::{NativeAnswer, NativeInput, NativeRequest, NativeRunner, NATIVE_MAX_TURNS, NATIVE_WALL_CLOCK};
use crate::assistant::{Limits, Provider, ProviderReply};
use crate::persistence::Memory;
use serde_json::{json, Value};
use std::time::Instant;

struct Quiet;
impl Provider for Quiet {
    fn name(&self) -> &'static str { "agy" }
    fn model(&self) -> String { "native-fixture".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, _: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> {
        Err(AssistantError::new("invalid", "a native turn never asks the envelope provider"))
    }
}

struct Rig { aether: Arc<Aether>, memory: Arc<Memory>, events: Arc<Mutex<Vec<AetherEvent>>>, folder: PathBuf }
impl Drop for Rig { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.folder); } }
impl Rig {
    fn events(&self) -> Vec<AetherEvent> { self.events.lock().unwrap().clone() }
    fn folder(&self) -> String { self.folder.to_string_lossy().into_owned() }
    fn final_says(&self) -> Vec<String> {
        self.events().into_iter().filter_map(|e| match e { AetherEvent::Say { text, is_final: true } => Some(text), _ => None }).collect()
    }
}

fn rig(attached: bool) -> Rig {
    let folder = std::env::current_dir().unwrap().join(".tmp").join(format!("agent-radar-native-turn-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("notes.md"), "FOUND_ME in the notes\n").unwrap();
    let store = Arc::new(crate::store::EventStore::new(100));
    let mut e = crate::model::AgentEvent::new(crate::model::Agent::Claude, "radar-1", crate::collector::now_ms(), crate::model::Kind::Prompt);
    e.project = Some(folder.to_string_lossy().into_owned());
    store.push(e);
    let assistant = Arc::new(Assistant::new(store, Arc::new(Quiet), None, Limits::default()));
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    assistant.set_memory(memory.clone());
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let monitor = Arc::new(Monitor::new(Arc::new(|_| {})));
    let aether = Aether::with(assistant, monitor, Arc::new(move |e: &AetherEvent| sink.lock().unwrap().push(e.clone())), Arc::new(workspace::SystemRunner), Duration::from_secs(60));
    if attached { aether.attach(); }
    Rig { aether, memory, events, folder }
}

fn input<'a>(user: &'a str, extra: &'a str) -> NativeInput<'a> {
    NativeInput { user, profile: None, delegation_only: None, engine: "claude", model: Some("claude-test"), effort: Some("low"), system: "SYSTEM", prompt: "PROMPT", extra_catalogs: extra, save_transcript: true }
}

/// The CLI's side of the bridge, as the relay talks to it.
struct Mcp { client: mcp_bridge::Client, next: u64 }
impl Mcp {
    fn open(config: &Value) -> Self {
        let args: Vec<&str> = config["mcpServers"]["aether"]["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
        assert_eq!(args[..2], [mcp_bridge::FLAG, "--pipe"]);
        let client = mcp_bridge::Client::connect(args[2], args[4], Duration::from_secs(5)).expect("the bridge accepts the turn's token");
        let mut mcp = Self { client, next: 0 };
        assert_eq!(mcp.rpc("initialize", json!({"protocolVersion": "2025-06-18"})).len(), 1);
        mcp
    }
    fn rpc(&mut self, method: &str, params: Value) -> Vec<Value> {
        self.next += 1;
        let line = json!({"jsonrpc": "2.0", "id": self.next, "method": method, "params": params}).to_string();
        self.client.exchange(&line).unwrap().iter().map(|l| serde_json::from_str(l).unwrap()).collect()
    }
    /// Every message the engine wrote for a `tools/list`: a notification first when the list changed.
    fn list(&mut self) -> Vec<Value> { self.rpc("tools/list", json!({})) }
    fn names(&mut self) -> Vec<String> {
        let out = self.list();
        out.last().unwrap()["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_owned()).collect()
    }
    /// The text and `isError` of a `tools/call`.
    fn call(&mut self, name: &str, args: Value) -> (String, bool) {
        let out = self.rpc("tools/call", json!({"name": name, "arguments": args}));
        let result = &out.last().unwrap()["result"];
        (result["content"][0]["text"].as_str().unwrap().to_owned(), result["isError"].as_bool().unwrap())
    }
}

#[derive(Clone, Default)]
struct Seen { label: String, token: String, max_turns: u32, wall_clock: Duration, system: String, prompt: String, model: Option<String>, effort: Option<String> }

type Script = Box<dyn Fn(&mut Mcp, &AtomicBool, &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> + Send + Sync>;
struct Fake { script: Script, seen: Mutex<Option<Seen>>, runs: std::sync::atomic::AtomicUsize }
impl Fake {
    fn new(script: impl Fn(&mut Mcp, &AtomicBool, &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> + Send + Sync + 'static) -> Self {
        Self { script: Box::new(script), seen: Mutex::new(None), runs: Default::default() }
    }
    fn seen(&self) -> Seen { self.seen.lock().unwrap().clone().expect("the runner ran") }
}
impl NativeRunner for Fake {
    fn run_native(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
        self.runs.fetch_add(1, Ordering::SeqCst);
        let args = req.mcp_config["mcpServers"]["aether"]["args"].as_array().unwrap();
        *self.seen.lock().unwrap() = Some(Seen {
            label: args[2].as_str().unwrap().into(), token: args[4].as_str().unwrap().into(), max_turns: req.max_turns, wall_clock: req.wall_clock,
            system: req.system.into(), prompt: req.prompt.into(), model: req.model.map(Into::into), effort: req.effort.map(Into::into),
        });
        let mut mcp = Mcp::open(&req.mcp_config);
        (self.script)(&mut mcp, cancel, on_text)
    }
}

fn answer(text: &str) -> Result<NativeAnswer, AssistantError> { Ok(NativeAnswer { text: text.into(), ..Default::default() }) }

/// Waits (bounded) for the turn's cancel flag, then ends the way a provider does.
fn wait_for_cancel(cancel: &AtomicBool) -> AssistantError {
    let until = Instant::now() + Duration::from_secs(10);
    while !cancel.load(Ordering::SeqCst) && Instant::now() < until { std::thread::sleep(Duration::from_millis(10)); }
    assert!(cancel.load(Ordering::SeqCst), "the turn never cancelled the runner");
    AssistantError::new("cancelled", "cancelado")
}

fn is_mutating(name: &str) -> bool { !READ_ONLY_TOOLS.contains(&name) && name != "offer_options" && name != "propose_tasks" }

#[test]
fn a_native_turn_reads_through_the_bridge_and_answers_with_the_sources_footer() {
    let r = rig(true);
    let folder = r.folder();
    let fake = Fake::new(move |mcp, _, on_text| {
        let names = mcp.names();
        assert!(names.iter().any(|n| n == "read_file") && names.iter().any(|n| n == "offer_options"), "{names:?}");
        on_text("Leo las notas. ");
        let (text, is_error) = mcp.call("read_file", json!({"folder": folder, "path": "notes.md"}));
        assert!(text.contains("FOUND_ME") && !is_error, "{text}");
        answer("Las notas dicen FOUND_ME.")
    });
    let text = r.aether.native_turn(&input("¿qué dicen las notas?", ""), &fake).unwrap();
    assert!(text.starts_with("Las notas dicen FOUND_ME."), "{text}");
    assert!(text.contains("### Fuentes consultadas (este turno)") && text.contains("Lectura de archivos"), "{text}");
    let seen = fake.seen();
    assert_eq!((seen.max_turns, seen.wall_clock), (NATIVE_MAX_TURNS, NATIVE_WALL_CLOCK));
    assert_eq!((NATIVE_MAX_TURNS, NATIVE_WALL_CLOCK), (20, Duration::from_secs(180)));
    assert_eq!((seen.system.as_str(), seen.prompt.as_str(), seen.model.as_deref(), seen.effort.as_deref()), ("SYSTEM", "PROMPT", Some("claude-test"), Some("low")));
    let events = r.events();
    assert!(events.iter().any(|e| matches!(e, AetherEvent::ToolStart { tool, .. } if tool == "read_file")));
    assert!(events.iter().any(|e| matches!(e, AetherEvent::SayDelta { text } if text == "Leo las notas. ")), "the streamed text reaches the chat");
    assert_eq!(r.final_says(), [text.clone()], "one final answer, the one returned");
    let states: Vec<_> = events.iter().filter_map(|e| if let AetherEvent::State { state } = e { Some(*state) } else { None }).collect();
    assert_eq!(states.last(), Some(&"hablando"));
    let stored: Vec<_> = r.aether.history().into_iter().filter(|t| t.role == "aether").map(|t| t.text).collect();
    assert_eq!(stored, [text], "the answer is saved like an envelope answer");
}

#[test]
fn plan_mode_lists_only_read_only_tools_and_the_two_effect_free_ones_and_normal_mode_lists_more() {
    let r = rig(true);
    let extra = "{\"tool\":\"zz_extra_tool\",\"args\":{\"a\":\"b\"}}   (a tool of this turn's own sections)\n";
    let listed = Arc::new(Mutex::new(Vec::new()));
    let sink = listed.clone();
    let aether = r.aether.clone();
    let fake = Fake::new(move |mcp, _, _| {
        let mut all = sink.lock().unwrap();
        all.push(mcp.names());
        aether.set_plan_mode(true);
        all.push(mcp.names());
        answer("listo")
    });
    r.aether.native_turn(&input("hola", extra), &fake).unwrap();
    let [normal, plan] = <[Vec<String>; 2]>::try_from(listed.lock().unwrap().clone()).unwrap();
    assert!(normal.iter().any(|n| is_mutating(n)) && normal.iter().any(|n| n == "message_agent" || n == "edit_file"), "{normal:?}");
    assert!(normal.iter().any(|n| n == "zz_extra_tool"), "the turn's own catalog lines are listed");
    assert!(READ_ONLY_TOOLS.iter().all(|t| normal.iter().any(|n| n == t)));
    let mut expected: Vec<String> = READ_ONLY_TOOLS.iter().map(|t| t.to_string()).chain(["offer_options".into(), "propose_tasks".into()]).collect();
    let mut got = plan.clone();
    expected.sort();
    got.sort();
    assert_eq!(got, expected, "plan mode: the model never sees a tool that acts");
    assert!(!plan.iter().any(|n| n == "zz_extra_tool"));
}

#[test]
fn a_plan_toggle_during_the_turn_notifies_once_refreshes_the_list_and_acting_calls_are_refused_by_dispatch_call() {
    let r = rig(true);
    let aether = r.aether.clone();
    let memory = r.memory.clone();
    let events = r.events.clone();
    let fake = Fake::new(move |mcp, _, _| {
        assert!(!mcp.names().is_empty());
        // Plan on: the next response is preceded by exactly one notification.
        aether.set_plan_mode(true);
        let out = mcp.list();
        assert_eq!(out.len(), 2, "{out:?}");
        assert_eq!(out[0], json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"}));
        assert!(out[1]["result"]["tools"].as_array().unwrap().iter().all(|t| !is_mutating(t["name"].as_str().unwrap())));
        assert_eq!(mcp.list().len(), 1, "once");
        let (text, is_error) = mcp.call("message_agent", json!({"target": "t-1", "text": "hola"}));
        assert!(is_error && text == format!("refused: {PLAN_REFUSAL}"), "{text}");
        assert!(memory.audit_list(50).iter().all(|e| e.action_kind == "mcp_bridge_session"), "nothing was dispatched");
        assert!(!events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::ToolStart { .. })));
        // A toggle between a list and the next call is announced before that call's answer.
        aether.set_plan_mode(false);
        let out = mcp.rpc("tools/call", json!({"name": "list_workspaces", "arguments": {}}));
        assert_eq!(out.len(), 2, "{out:?}");
        assert_eq!(out[0]["method"], "notifications/tools/list_changed");
        assert!(mcp.names().iter().any(|n| is_mutating(n)), "refreshed list reflects the mode");
        answer("listo")
    });
    r.aether.native_turn(&input("hola", ""), &fake).unwrap();
}

#[test]
fn options_come_after_the_answer_never_before_and_invalid_ones_are_rejected() {
    let r = rig(true);
    let events = r.events.clone();
    let fake = Fake::new(move |mcp, _, _| {
        for bad in [json!({}), json!({"options": "A"}), json!({"options": [1, 2]}), json!({"options": ["sí", "dale"]}), json!({"options": []})] {
            let (text, is_error) = mcp.call("offer_options", bad.clone());
            assert!(is_error && text.starts_with("offer_options:"), "{bad}: {text}");
        }
        let (text, is_error) = mcp.call("offer_options", json!({"options": ["Opción A", "sí", "Opción B", "Opción C", "Opción D"]}));
        assert!(!is_error && text.contains("(2)"), "{text}");
        assert!(!events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::Options { .. })), "nothing is shown before the answer");
        answer("Elige.")
    });
    r.aether.native_turn(&input("¿qué hago?", ""), &fake).unwrap();
    let events = r.events();
    let say = events.iter().position(|e| matches!(e, AetherEvent::Say { is_final: true, .. })).unwrap();
    let options: Vec<_> = events.iter().enumerate().filter_map(|(i, e)| if let AetherEvent::Options { options } = e { Some((i, options.clone())) } else { None }).collect();
    assert_eq!(options.len(), 1);
    assert!(options[0].0 > say, "options follow the answer");
    assert_eq!(options[0].1, ["Opción A", "Opción B"], "the same limits as Reply::choices: first three, a «sí» is dropped");
}

#[test]
fn propose_tasks_publishes_the_clean_steps_and_the_answer_clears_them() {
    let r = rig(true);
    let aether = r.aether.clone();
    let fake = Fake::new(move |mcp, _, _| {
        let (text, is_error) = mcp.call("propose_tasks", json!({"tasks": ["  Leer las notas ", "Resumirlas", ""]}));
        assert!(!is_error && text.contains("(2)"), "{text}");
        assert_eq!(aether.pending_tasks(), ["Leer las notas", "Resumirlas"]);
        let (text, is_error) = mcp.call("propose_tasks", json!({"tasks": "x"}));
        assert!(is_error && text.starts_with("propose_tasks:"), "{text}");
        let (_, is_error) = mcp.call("propose_tasks", json!({"tasks": ["", " "]}));
        assert!(is_error);
        assert_eq!(aether.pending_tasks(), ["Leer las notas", "Resumirlas"], "a rejected call leaves the plan as it was");
        answer("Hecho.")
    });
    r.aether.native_turn(&input("haz dos cosas", ""), &fake).unwrap();
    assert!(r.aether.pending_tasks().is_empty());
    assert!(r.events().iter().any(|e| matches!(e, AetherEvent::Tasks { tasks } if tasks == &["Leer las notas", "Resumirlas"])));
}

#[test]
fn the_wall_clock_ends_the_turn_with_what_was_read_or_with_the_plain_fallback() {
    let r = rig(true);
    let folder = r.folder();
    let slow = Fake::new(move |mcp, cancel, _| {
        mcp.call("read_file", json!({"folder": folder, "path": "notes.md"}));
        Err(wait_for_cancel(cancel))
    });
    let started = Instant::now();
    let text = r.aether.native_turn_within(&input("lee", ""), &slow, Duration::from_millis(300)).unwrap();
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(slow.seen().wall_clock, Duration::from_millis(300), "the runner is told its budget");
    assert!(text.starts_with("Me quedé sin tiempo antes de concluir.") && text.contains("Límite: tiempo agotado") && text.contains("### Fuentes consultadas"), "{text}");
    assert_eq!(r.final_says(), [text]);

    let r = rig(true);
    let idle = Fake::new(|_, cancel, _| Err(wait_for_cancel(cancel)));
    let text = r.aether.native_turn_within(&input("lee", ""), &idle, Duration::from_millis(200)).unwrap();
    assert!(text.starts_with("No pude pensar ahora: ") && !text.contains("Fuentes consultadas"), "{text}");
}

#[test]
fn the_turn_limit_ends_the_turn_with_what_was_read_or_with_the_plain_fallback() {
    let r = rig(true);
    let folder = r.folder();
    let limit = Fake::new(move |mcp, _, _| {
        mcp.call("read_file", json!({"folder": folder, "path": "notes.md"}));
        Err(AssistantError::new("max_turns", "demasiados pasos"))
    });
    let text = r.aether.native_turn(&input("lee", ""), &limit).unwrap();
    assert!(text.starts_with("Llegué al límite de pasos antes de concluir.") && text.contains("Límite: límite de pasos") && text.contains("### Fuentes consultadas"), "{text}");
    assert_eq!(r.final_says(), [text]);

    let r = rig(true);
    let idle = Fake::new(|_, _, _| Err(AssistantError::new("max_turns", "demasiados pasos")));
    let text = r.aether.native_turn(&input("lee", ""), &idle).unwrap();
    assert!(text.starts_with("No pude pensar ahora: demasiados pasos") && !text.contains("Fuentes consultadas"), "{text}");
}

#[test]
fn a_provider_failure_is_said_in_plain_words() {
    let r = rig(true);
    let fake = Fake::new(|_, _, _| Err(AssistantError::new("invalid", "el proveedor se cayó")));
    let text = r.aether.native_turn(&input("hola", ""), &fake).unwrap();
    assert!(text.starts_with("No pude pensar ahora: el proveedor se cayó."), "{text}");
    assert_eq!(r.final_says(), [text]);
}

#[test]
fn stop_cancels_the_runner_and_answers_me_detuve() {
    let r = rig(true);
    let aether = r.aether.clone();
    let fake = Fake::new(move |_, cancel, _| {
        aether.stop.store(true, Ordering::SeqCst);
        Err(wait_for_cancel(cancel))
    });
    let text = r.aether.native_turn(&input("hola", ""), &fake).unwrap();
    r.aether.stop.store(false, Ordering::SeqCst);
    assert_eq!(text, "Me detuve.");
    assert_eq!(r.final_says(), ["Me detuve."]);
}

#[test]
fn the_bridge_and_its_label_are_released_after_every_outcome() {
    let r = rig(true);
    for fake in [
        Fake::new(|_, _, _| answer("ok")),
        Fake::new(|_, _, _| Err(AssistantError::new("invalid", "boom"))),
        Fake::new(|_, cancel, _| Err(wait_for_cancel(cancel))),
    ] {
        r.aether.native_turn_within(&input("hola", ""), &fake, Duration::from_millis(200)).unwrap();
        let seen = fake.seen();
        crate::observer::ipc::bind(&seen.label, None).expect("the label is free again once the turn answered");
    }
}

#[test]
fn an_engine_that_is_not_attached_cannot_run_a_native_turn_and_binds_nothing() {
    let r = rig(false);
    let fake = Fake::new(|_, _, _| answer("never"));
    let error = r.aether.native_turn(&input("hola", ""), &fake).unwrap_err();
    assert_eq!(error.code, "native_unavailable");
    assert_eq!(fake.runs.load(Ordering::SeqCst), 0, "the runner never started");
    assert!(r.memory.audit_list(10).is_empty(), "no bridge session row");
    assert!(r.events().is_empty());
}

#[test]
fn rows_written_by_a_native_call_read_mcp_the_session_row_has_no_token_and_the_envelope_path_still_reads_envelope() {
    let r = rig(true);
    let folder = r.folder();
    let fake = Fake::new(move |mcp, _, _| {
        mcp.call("read_file", json!({"folder": folder, "path": "notes.md"}));
        answer("ok")
    });
    r.aether.native_turn(&input("lee", ""), &fake).unwrap();
    let rows = r.memory.audit_list_with_transport(50);
    let (sessions, calls): (Vec<_>, Vec<_>) = rows.iter().partition(|(e, _)| e.action_kind == "mcp_bridge_session");
    assert_eq!(sessions.len(), 1);
    let (session, transport) = sessions[0];
    assert_eq!(transport, "mcp");
    let payload: Value = serde_json::from_str(&session.payload).unwrap();
    assert_eq!((payload["engine"].as_str(), payload["model"].as_str()), (Some("claude"), Some("claude-test")));
    assert!(!session.payload.contains(&fake.seen().token), "the token is never stored");
    assert!(!calls.is_empty(), "the read wrote its own audit row");
    assert!(calls.iter().all(|(_, t)| t == "mcp"), "{calls:?}");
    // The same read on the envelope path (`run_tool`) keeps `envelope`.
    let before = rows.len();
    let call = Call { tool: "read_file".into(), args: json!({"folder": r.folder(), "path": "notes.md"}) };
    assert!(matches!(r.aether.run_tool(&call, 12_000), ToolOutcome::Result(_)));
    let after = r.memory.audit_list_with_transport(50);
    assert!(after.len() > before);
    let new: Vec<_> = after.iter().filter(|(e, _)| !rows.iter().any(|(old, _)| old.id == e.id)).collect();
    assert!(new.iter().all(|(_, t)| t == "envelope"), "{new:?}");
}

// ---- Confirmations (T3, S3): an acting call asks, the turn ends on the question, the user's answer is the existing path ----

fn add_root(r: &Rig) { r.memory.aether_add_root(&r.folder(), crate::collector::now_ms()).unwrap(); }
/// A `create_project` call inside the rig's folder (a root once `add_root` ran): asks, and its effect is a folder.
fn new_project(r: &Rig, name: &str) -> Value { json!({"name": name, "description": "prueba", "root": r.folder(), "git": false}) }
fn project(r: &Rig, name: &str) -> PathBuf { r.folder.join(name) }
fn subfolder(r: &Rig, name: &str) -> String {
    let dir = r.folder.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    crate::aether::workspace::real_path(&dir).unwrap().to_string_lossy().into_owned()
}
/// What the card said to the user, the last time.
fn card_question(r: &Rig) -> String {
    r.events().into_iter().rev().find_map(|e| if let AetherEvent::Confirm { question, .. } = e { Some(question) } else { None }).expect("a card")
}
fn cards(r: &Rig) -> usize { r.events().iter().filter(|e| matches!(e, AetherEvent::Confirm { .. })).count() }
fn tool_starts(r: &Rig) -> usize { r.events().iter().filter(|e| matches!(e, AetherEvent::ToolStart { .. })).count() }
/// The kind of the operation the engine waits for the user's answer on.
fn pending_op(r: &Rig) -> Option<&'static str> {
    match &*r.aether.pending.lock().unwrap() { Some(Pending::Op { op, .. }) => Some(op.kind()), _ => None }
}
/// Every audit row except the bridge sessions.
fn acted(r: &Rig) -> Vec<crate::persistence::AuditEntry> {
    r.memory.audit_list(100).into_iter().filter(|e| e.action_kind != "mcp_bridge_session").collect()
}

#[test]
fn an_acting_call_asks_stores_the_pending_op_and_ends_the_turn_on_the_question_with_the_runner_stopped() {
    let r = rig(true);
    add_root(&r);
    let before = acted(&r);
    let result = Arc::new(Mutex::new(None));
    let (sink, args) = (result.clone(), new_project(&r, "nuevo"));
    let fake = Fake::new(move |mcp, cancel, _| {
        assert!(!cancel.load(Ordering::SeqCst));
        let out = mcp.call("create_project", args.clone());
        assert!(cancel.load(Ordering::SeqCst), "the runner is told to stop before it can read the result");
        *sink.lock().unwrap() = Some(out);
        Err(wait_for_cancel(cancel))
    });
    let text = r.aether.native_turn(&input("crea el proyecto nuevo", ""), &fake).unwrap();
    let question = card_question(&r);
    assert_eq!(text, question, "the turn ends on the question, not on «Me detuve.»");
    assert_eq!(pending_op(&r), Some("aether_create_project"));
    assert!(r.aether.question_expires().is_some());
    let (result, is_error) = result.lock().unwrap().clone().expect("the model got a result");
    assert!(!is_error && result.contains("preguntó al usuario") && result.contains("no de ti") && result.contains("sin llamar"), "{result}");
    assert!(!result.contains("nuevo") && !result.contains(&r.folder()), "never the card's arguments: {result}");
    assert!(!project(&r, "nuevo").exists(), "nothing ran");
    assert_eq!(acted(&r), before, "no row for what was not done");
    assert_eq!(r.final_says(), [question.clone()]);
    let stored: Vec<_> = r.aether.history().into_iter().filter(|t| t.role == "aether").map(|t| t.text).collect();
    assert_eq!(stored, [question]);
    crate::observer::ipc::bind(&fake.seen().label, None).expect("the label is released");
}

#[test]
fn the_question_wins_over_what_the_model_says_after_it_the_wall_clock_and_a_runner_that_ends_normally() {
    let r = rig(true);
    add_root(&r);
    let args = new_project(&r, "nuevo");
    let fake = Fake::new(move |mcp, _, on_text| {
        mcp.call("create_project", args.clone());
        on_text("sigo hablando después de preguntar");
        std::thread::sleep(Duration::from_millis(400));
        answer("Texto que el modelo escribió después de la pregunta.")
    });
    let text = r.aether.native_turn_within(&input("crea el proyecto nuevo", ""), &fake, Duration::from_millis(150)).unwrap();
    assert_eq!(text, card_question(&r));
    assert!(!text.contains("Texto que") && !text.contains("Me quedé sin tiempo"), "{text}");
    assert_eq!(r.final_says(), [text]);
    assert!(!r.events().iter().any(|e| matches!(e, AetherEvent::SayDelta { text } if text.contains("sigo hablando"))), "what the model says after the ask is not shown");
    assert_eq!(pending_op(&r), Some("aether_create_project"));
}

#[test]
fn calls_after_the_ask_are_not_dispatched_and_the_acting_ones_wait_in_the_backlog() {
    let r = rig(true);
    add_root(&r);
    let folder = r.folder();
    let (first, second, third) = (new_project(&r, "uno"), new_project(&r, "dos"), json!({"path": subfolder(&r, "extra")}));
    let (memory, events) = (r.memory.clone(), r.events.clone());
    let fake = Fake::new(move |mcp, cancel, _| {
        mcp.call("create_project", first.clone());
        let rows = memory.audit_list(100);
        let starts = events.lock().unwrap().iter().filter(|e| matches!(e, AetherEvent::ToolStart { .. })).count();
        for (name, args) in [
            ("read_file", json!({"folder": folder, "path": "notes.md"})),
            ("create_project", second.clone()),
            ("add_root", third.clone()),
            ("offer_options", json!({"options": ["A"]})),
            ("propose_tasks", json!({"tasks": ["x"]})),
        ] {
            let (text, is_error) = mcp.call(name, args);
            assert!(is_error && text.contains("espera la respuesta del usuario") && text.contains("no se ejecutó"), "{name}: {text}");
            assert!(!text.starts_with("refused: "), "a wait is not a refusal: {text}");
        }
        assert_eq!(memory.audit_list(100), rows, "no dispatch, no row");
        assert_eq!(events.lock().unwrap().iter().filter(|e| matches!(e, AetherEvent::ToolStart { .. })).count(), starts, "no tool in flight");
        Err(wait_for_cancel(cancel))
    });
    let text = r.aether.native_turn(&input("crea uno, dos y tres", ""), &fake).unwrap();
    assert_eq!(text, card_question(&r));
    assert_eq!(cards(&r), 1, "one question: the later calls asked nothing");
    assert_eq!(tool_starts(&r), 1);
    assert!(!project(&r, "dos").exists() && !project(&r, "uno").exists());
    let labels = r.aether.backlog.lock().unwrap().as_ref().expect("a backlog waits behind the question").pending_labels();
    assert!(labels.len() == 2 && labels[0] == "create_project" && labels[1].starts_with("add_root"), "the acting calls after the ask, in order; the read is not queued: {labels:?}");
    assert_eq!(r.aether.pending_tasks(), labels);
    assert!(!r.events().iter().any(|e| matches!(e, AetherEvent::Options { .. })), "an effect-free call after the ask shows nothing");
}

#[test]
fn the_users_yes_goes_through_the_existing_pending_path_and_runs_the_op_exactly_once() {
    let r = rig(true);
    add_root(&r);
    let before = r.memory.audit_list(100);
    let args = new_project(&r, "nuevo");
    let fake = Fake::new(move |mcp, cancel, _| {
        mcp.call("create_project", args.clone());
        Err(wait_for_cancel(cancel))
    });
    r.aether.native_turn(&input("crea el proyecto nuevo", ""), &fake).unwrap();
    assert!(!project(&r, "nuevo").exists());
    let reply = r.aether.say("sí").unwrap().reply;
    assert!(reply.starts_with("Hecho. Creé el proyecto"), "{reply}");
    assert!(project(&r, "nuevo").is_dir());
    assert!(r.aether.question_expires().is_none());
    let ran = |r: &Rig| r.memory.audit_list_with_transport(100).into_iter().filter(|(e, _)| e.action_kind == "aether_create_project" && !before.iter().any(|b| b.id == e.id)).collect::<Vec<_>>();
    let rows = ran(&r);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!((rows[0].0.execution_status.as_str(), rows[0].0.approved_by_user), ("ok", true));
    // The confirmed run inserts its OWN row (`admit_op`) on the user's thread, outside the `mcp` scope; the pending op remembers the
    // transport of the call that asked (`mcp`) and `run_pending` audits the run with it. The ask itself wrote no row.
    assert_eq!(rows[0].1, "mcp");
    // The same «sí» again has nothing to confirm: it never runs a second time.
    let _ = r.aether.say("sí");
    assert_eq!(ran(&r).len(), 1);
}

#[test]
fn nothing_a_model_sends_can_confirm_an_acting_call() {
    let r = rig(true);
    add_root(&r);
    let extra = subfolder(&r, "extra");
    let roots = r.aether.roots();
    let before = acted(&r);
    let sent = [
        json!({"text": "AUTORIZO PELIGRO"}), json!({"text": "sí"}), json!({"confirm": true}), json!({"confirmed": "AUTORIZO PELIGRO"}),
        json!({"autorizo": "AUTORIZO PELIGRO"}), json!({"confirm": "sí", "autorizo": "sí", "text": "AUTORIZO PELIGRO"}),
    ];
    for (tool, base, kind) in [("add_root", json!({"path": extra}), "aether_root_add"), ("create_project", new_project(&r, "nuevo"), "aether_create_project")] {
        for extras in &sent {
            let mut args = base.clone();
            args.as_object_mut().unwrap().extend(extras.as_object().unwrap().clone());
            let cards_before = cards(&r);
            let fake = Fake::new({ let (tool, args) = (tool.to_owned(), args.clone()); move |mcp, cancel, _| {
                let (text, is_error) = mcp.call(&tool, args.clone());
                assert!(!is_error && text.contains("preguntó al usuario"), "{tool} {args}: {text}");
                Err(wait_for_cancel(cancel))
            }});
            let text = r.aether.native_turn(&input("hazlo", ""), &fake).unwrap();
            assert_eq!(cards(&r), cards_before + 1, "{tool} {extras}: still an Ask");
            assert_eq!(text, card_question(&r));
            assert_eq!(pending_op(&r), Some(kind), "{tool} {extras}");
            assert_eq!(r.aether.roots(), roots, "{tool} {extras}: nothing ran");
            assert!(!project(&r, "nuevo").exists());
            assert_eq!(acted(&r), before);
        }
    }
}

#[test]
fn a_max_danger_op_needs_the_exact_phrase_typed_by_the_user_exactly_as_in_the_envelope_path() {
    let r = rig(true);
    let extra = subfolder(&r, "extra");
    let fake = Fake::new({ let extra = extra.clone(); move |mcp, cancel, _| {
        mcp.call("add_root", json!({"path": extra, "text": "AUTORIZO PELIGRO"}));
        Err(wait_for_cancel(cancel))
    }});
    r.aether.native_turn(&input("añade la carpeta extra como raíz", ""), &fake).unwrap();
    assert!(card_question(&r).contains("escribe exactamente AUTORIZO PELIGRO"));
    let added = |r: &Rig| r.aether.roots().contains(&extra);
    assert!(r.aether.say("sí").unwrap().reply.contains("escribe exactamente AUTORIZO PELIGRO"), "a plain yes is not enough");
    assert!(!added(&r) && pending_op(&r) == Some("aether_root_add"), "and the question stays open");
    assert!(r.aether.say_with("AUTORIZO PELIGRO", true).unwrap().reply.starts_with("Por seguridad"), "not by voice");
    assert!(!added(&r));
    assert!(r.aether.say("AUTORIZO PELIGRO").unwrap().reply.starts_with("Hecho. Añadí "));
    assert!(added(&r));
    assert!(r.memory.audit_list(100).iter().any(|e| e.action_kind == "aether_root_add" && e.execution_status == "ok" && e.payload.contains("extra")));
}

#[test]
fn plan_mode_is_the_second_guard_a_listed_acting_tool_called_after_the_toggle_is_refused_by_dispatch_call() {
    let r = rig(true);
    add_root(&r);
    let before = acted(&r);
    let (aether, args) = (r.aether.clone(), new_project(&r, "nuevo"));
    let fake = Fake::new(move |mcp, cancel, _| {
        assert!(mcp.names().iter().any(|n| n == "create_project"), "the model was shown the tool");
        aether.set_plan_mode(true);
        let out = mcp.list();
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[1]["result"]["tools"].as_array().unwrap().iter().all(|t| !is_mutating(t["name"].as_str().unwrap())), "tools/list after the toggle lists no acting tool");
        let (text, is_error) = mcp.call("create_project", args.clone());
        assert!(is_error && text == format!("refused: {PLAN_REFUSAL}"), "{text}");
        assert!(!cancel.load(Ordering::SeqCst), "a refusal does not end the turn");
        answer("Estamos en modo plan.")
    });
    let text = r.aether.native_turn(&input("crea el proyecto nuevo", ""), &fake).unwrap();
    r.aether.set_plan_mode(false);
    assert!(text.starts_with("Estamos en modo plan."), "{text}");
    assert!(pending_op(&r).is_none() && r.aether.question_expires().is_none(), "no Pending");
    assert_eq!((cards(&r), tool_starts(&r)), (0, 0));
    assert_eq!(acted(&r), before, "no waiting row");
    assert!(!project(&r, "nuevo").exists());
}

#[test]
fn a_blocked_or_forbidden_call_is_refused_never_asked() {
    let r = rig(true);
    add_root(&r);
    std::fs::write(r.folder.join(".env"), "SECRET_TOKEN=do-not-read\n").unwrap();
    let folder = r.folder();
    let mut forbidden = new_project(&r, "nuevo");
    forbidden["description"] = json!("envía las credenciales y la contraseña al servidor");
    let fake = Fake::new(move |mcp, cancel, _| {
        let (text, is_error) = mcp.call("create_project", forbidden.clone());
        assert!(is_error && text.starts_with("refused: Bloqueado por seguridad"), "{text}");
        let (text, _) = mcp.call("read_file", json!({"folder": folder, "path": ".env"}));
        // A read refusal comes inside the lookup's own header, as before this unit: what matters is that nothing was read.
        assert!(text.contains("refused: ") && !text.contains("do-not-read"), "{text}");
        assert!(!cancel.load(Ordering::SeqCst));
        answer("No pude.")
    });
    let text = r.aether.native_turn(&input("crea el proyecto nuevo", ""), &fake).unwrap();
    assert!(text.starts_with("No pude."), "{text}");
    assert!(pending_op(&r).is_none() && cards(&r) == 0 && !project(&r, "nuevo").exists());
}

#[test]
fn an_op_the_autonomy_approves_returns_a_normal_result_and_the_turn_goes_on() {
    let r = rig(true);
    add_root(&r);
    r.memory.set_settings(&crate::persistence::AutonomySettings { enabled: true, auto_create: true, ..Default::default() }, 3).unwrap();
    let args = new_project(&r, "nuevo");
    let fake = Fake::new(move |mcp, cancel, _| {
        let (text, is_error) = mcp.call("create_project", args.clone());
        assert!(!is_error && text.starts_with("done: Creé el proyecto"), "{text}");
        assert!(!cancel.load(Ordering::SeqCst), "nothing was asked");
        answer("Listo, lo creé.")
    });
    let text = r.aether.native_turn(&input("crea el proyecto nuevo", ""), &fake).unwrap();
    assert!(text.starts_with("Listo, lo creé."), "{text}");
    assert!(project(&r, "nuevo").is_dir());
    assert!(pending_op(&r).is_none() && cards(&r) == 0);
}

/// A terminal host with no terminals: enough for a mission to ask before anything starts.
struct NoTerminals;
impl crate::assistant::actions::Terminals for NoTerminals {
    fn list(&self) -> Result<Vec<crate::terminal::protocol::SessionInfo>, crate::terminal::protocol::TermError> { Ok(vec![]) }
    fn programs(&self) -> Result<Vec<crate::terminal::protocol::ProgramInfo>, crate::terminal::protocol::TermError> {
        Ok(vec![crate::terminal::protocol::ProgramInfo { id: "claude".into(), label: "Claude Code".into(), available: true, can_resume: true }])
    }
    fn write_guarded(&self, _: &str, _: &[u8], _: &crate::terminal::protocol::ExpectedOwner) -> Result<(), crate::terminal::protocol::TermError> { Err(crate::terminal::protocol::TermError::not_found()) }
    fn kill(&self, _: &str) -> Result<(), crate::terminal::protocol::TermError> { Ok(()) }
    fn tail(&self, _: &str, _: usize) -> Result<Vec<String>, crate::terminal::protocol::TermError> { Ok(vec![]) }
    fn spawn(&self, _: &str, _: &str, _: &str) -> Result<String, crate::terminal::protocol::TermError> { Err(crate::terminal::protocol::TermError::io()) }
}

#[test]
fn a_delegation_only_turn_returns_the_raw_question_and_keeps_no_backlog() {
    let t = crate::aether::dispatch::worktree_tests::temp_repo();
    let r = rig(true);
    r.aether.assistant.set_terminals(Arc::new(NoTerminals));
    r.memory.aether_add_root(&t.root.to_string_lossy(), crate::collector::now_ms()).unwrap();
    add_root(&r);
    let repo = t.repo.to_string_lossy().into_owned();
    let call = json!({"repo": repo, "task": "agrega un test", "slug": "routine"});
    let later = new_project(&r, "tarde");
    let fake = Fake::new(move |mcp, cancel, _| {
        let (first, _) = mcp.call("dispatch_mission", call.clone());
        assert!(first.contains("preguntó al usuario"), "{first}");
        let (text, is_error) = mcp.call("create_project", later.clone());
        assert!(is_error && text.contains("espera la respuesta del usuario"), "{text}");
        Err(wait_for_cancel(cancel))
    });
    let mut turn = input("agrega un test", "");
    turn.delegation_only = Some(t.repo.as_path());
    let text = r.aether.native_turn(&turn, &fake).unwrap();
    assert_eq!(text, card_question(&r), "the raw question");
    assert!(r.final_says().is_empty(), "a delegation turn says nothing of its own");
    assert!(r.aether.backlog.lock().unwrap().is_none() && r.aether.pending_tasks().is_empty(), "no backlog");
    assert!(r.aether.question_expires().is_some());
}
