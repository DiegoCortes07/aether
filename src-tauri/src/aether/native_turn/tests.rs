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

fn answer(text: &str) -> Result<NativeAnswer, AssistantError> { Ok(NativeAnswer { text: text.into() }) }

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
fn a_plan_toggle_during_the_turn_notifies_once_refreshes_the_list_and_acting_calls_are_refused_without_dispatch() {
    let r = rig(true);
    let aether = r.aether.clone();
    let memory = r.memory.clone();
    let events = r.events.clone();
    let fake = Fake::new(move |mcp, _, _| {
        assert!(!mcp.names().is_empty());
        // Plan off: an acting call is refused in this unit and is not dispatched (no row, no tool in flight).
        let (text, is_error) = mcp.call("message_agent", json!({"target": "t-1", "text": "hola"}));
        assert!(is_error && text.starts_with("refused: ") && text.contains("unidad de confirmaciones"), "{text}");
        assert!(memory.audit_list(50).iter().all(|e| e.action_kind == "mcp_bridge_session"), "nothing was dispatched");
        assert!(!events.lock().unwrap().iter().any(|e| matches!(e, AetherEvent::ToolStart { .. })));
        // Plan on: the next response is preceded by exactly one notification.
        aether.set_plan_mode(true);
        let out = mcp.list();
        assert_eq!(out.len(), 2, "{out:?}");
        assert_eq!(out[0], json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"}));
        assert!(out[1]["result"]["tools"].as_array().unwrap().iter().all(|t| !is_mutating(t["name"].as_str().unwrap())));
        assert_eq!(mcp.list().len(), 1, "once");
        let (text, is_error) = mcp.call("message_agent", json!({"target": "t-1", "text": "hola"}));
        assert!(is_error && text == format!("refused: {PLAN_REFUSAL}"), "{text}");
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
