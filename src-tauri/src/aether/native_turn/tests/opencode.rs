//! OpenCode through the whole host: its real runner against a fake `opencode acp`, the real bridge, `dispatch_call`, the saved
//! chat and the journal. The fake cannot start the relay (a test binary does not serve it), so `Bridged` is its MCP client.
use super::*;
use crate::aether::native_turn::NativeSession;
use crate::assistant_opencode_native::OpenCodeNativeRunner;
use crate::assistant::availability::tests::Tmp;

const MODEL: &str = "opencode-go/some-model";

/// Remembers its sessions in a file, like OpenCode's database, and answers with what it was sent. A question that names a
/// tool makes it announce the call, which `Bridged` makes, and answer with the result.
const AGENT: &str = r#"
const fs = require('node:fs'), path = require('node:path');
const dir = process.argv[2], store = path.join(dir, 'sessions.json');
const sessions = () => { try { return JSON.parse(fs.readFileSync(store, 'utf8')); } catch { return {}; } };
let mode = 'build', model = 'other/model';
const out = (m) => process.stdout.write(JSON.stringify({ jsonrpc: '2.0', ...m }) + '\n');
const update = (sessionId, u) => out({ method: 'session/update', params: { sessionId, update: u } });
const say = (sid, id, text) => update(sid, { sessionUpdate: 'agent_message_chunk', messageId: id, content: { type: 'text', text } });
const options = () => ({ configOptions: [{ id: 'model', currentValue: model }, { id: 'mode', currentValue: mode }] });
require('node:readline').createInterface({ input: process.stdin }).on('line', (line) => {
    const { id, method, params } = JSON.parse(line);
    const reply = (result) => out({ id, result }), fail = (code, message, data) => out({ id, error: { code, message, data } });
    const all = sessions(), sid = params.sessionId;
    const save = () => fs.writeFileSync(store, JSON.stringify(all));
    if (method === 'initialize') return reply({ protocolVersion: 1 });
    if (method === 'session/new') { const n = 'ses_' + String(Object.keys(all).length + 1).padStart(8, '0'); all[n] = []; save(); return reply({ sessionId: n, ...options() }); }
    if (method === 'session/load') {
        if (!all[sid]) return fail(-32602, 'Invalid params: session not found', {});
        all[sid].forEach((turn, i) => say(sid, 'old' + i, turn.answer));
        return reply(options());
    }
    if (method === 'session/set_config_option') { if (params.configId === 'mode') mode = params.value; else model = params.value; return reply(options()); }
    if (method === 'session/delete') { delete all[sid]; save(); return reply({}); }
    const text = params.prompt[0].text;
    fs.appendFileSync(path.join(dir, 'prompts'), JSON.stringify({ sid, text, remembered: (all[sid] ?? []).length }) + '\n');
    const current = text.slice(text.lastIndexOf('\nUser: '));
    if (current.includes('REPEATED CUT')) return process.exit(0);
    if (current.includes('SILENT CUT') && !fs.existsSync(path.join(dir, 'cut'))) {
        fs.writeFileSync(path.join(dir, 'cut'), '');
        return process.exit(0);
    }
    if (current.includes('PARTIAL CUT')) {
        say(sid, 'partial', 'Una respuesta inconclusa');
        return setTimeout(() => process.exit(0), 25);
    }
    if (current.includes('FULL WINDOW') && all[sid].length) return fail(-32603, "Internal error: This model's maximum context length is 10 tokens. However, you requested 20 tokens", { errorName: 'provider.invalid-request', status: 400 });
    const finish = (answer) => { all[sid].push({ answer }); save(); say(sid, 'm' + all[sid].length, answer); reply({ stopReason: 'end_turn', usage: { inputTokens: 10, outputTokens: 5, totalTokens: 15 } }); };
    const tool = /USE (\w+)/.exec(current)?.[1];
    if (!tool) return finish('opencode answer ' + (all[sid].length + 1));
    update(sid, { sessionUpdate: 'tool_call', toolCallId: 'c1', name: 'aether_' + tool, title: tool, kind: 'other', status: 'pending', rawInput: {} });
    const result = path.join(dir, 'result');
    fs.writeFileSync(path.join(dir, 'call.tmp'), tool);
    fs.renameSync(path.join(dir, 'call.tmp'), path.join(dir, 'call'));
    const wait = setInterval(() => {
        if (!fs.existsSync(result)) return;
        clearInterval(wait);
        const seen = fs.readFileSync(result, 'utf8');
        fs.renameSync(result, path.join(dir, 'seen'));
        update(sid, { sessionUpdate: 'tool_call_update', toolCallId: 'c1', status: 'completed', title: tool });
        if (current.includes('CUT AFTER')) return process.exit(0);
        if (current.includes('PRINTED CALL')) {
            say(sid, 'm1', '<tool_');
            say(sid, 'm1', 'call>{"name":"dispatch_mission"}</tool_call>');
            return reply({ stopReason: 'end_turn' });
        }
        finish(seen.includes('FOUND_ME') ? 'The notes say FOUND_ME.' : 'Nothing found.');
    }, 20);
});
"#;

/// The provider the chat is on, for the model it names; asked only if a turn falls back to the JSON envelope.
struct OnModel(Arc<Envelope>, String);
impl Provider for OnModel {
    fn name(&self) -> &'static str { "opencode" }
    fn model(&self) -> String { self.1.clone() }
    fn readiness(&self) -> Result<(), String> { if self.1.is_empty() { Err(crate::assistant_opencode::NO_MODEL.into()) } else { Ok(()) } }
    fn run(&self, prompt: &str, stop: &AtomicBool, limits: &Limits) -> Result<ProviderReply, AssistantError> {
        self.readiness().map_err(|why| AssistantError::new("provider", why))?;
        self.0.run(prompt, stop, limits)
    }
}

/// The runner with the MCP client OpenCode would be: it lists the tools, and makes the calls the fake announces.
struct Bridged { runner: OpenCodeNativeRunner, dir: PathBuf, args: Value, lists: bool }

impl Bridged {
    fn run(&self, req: &NativeRequest<'_>, turn: impl FnOnce() -> Result<NativeAnswer, AssistantError>) -> Result<NativeAnswer, AssistantError> {
        let over = AtomicBool::new(false);
        let mut mcp = if self.lists { Mcp::open(&req.mcp_config) } else { Mcp::open_unlisted(&req.mcp_config) };
        std::thread::scope(|scope| {
            scope.spawn(|| while !over.load(Ordering::SeqCst) {
                if let Ok(tool) = std::fs::read_to_string(self.dir.join("call")) {
                    std::fs::remove_file(self.dir.join("call")).unwrap();
                    let (text, _) = mcp.call(&tool, self.args.clone());
                    std::fs::write(self.dir.join("result.tmp"), text).unwrap();
                    std::fs::rename(self.dir.join("result.tmp"), self.dir.join("result")).unwrap();
                }
                std::thread::sleep(Duration::from_millis(10));
            });
            let result = turn();
            over.store(true, Ordering::SeqCst);
            result
        })
    }
}

impl NativeRunner for Bridged {
    fn watch_listing(&self, listed: &Arc<AtomicBool>) { self.runner.watch_listing(listed); }
    fn run_native(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
        self.run(req, || self.runner.run_native(req, cancel, on_text))
    }
    fn run_chat(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync), session: &NativeSession) -> Result<NativeAnswer, AssistantError> {
        self.run(req, || self.runner.run_chat(req, cancel, on_text, session))
    }
}

struct Chat { r: Rig, envelope: Arc<Envelope>, other: Arc<SavedChat>, tmp: Tmp }

/// A saved chat on OpenCode; every other engine answers through `SavedChat`.
fn chat(args: impl FnOnce(&Rig) -> Value, lists: bool) -> Chat {
    let (r, other) = saved_chat();
    let tmp = Tmp::new();
    let script = tmp.0.join("fake-opencode.js");
    std::fs::write(&script, AGENT).unwrap();
    let runner = OpenCodeNativeRunner::new("node".into(), vec![script.into(), tmp.0.clone().into()], tmp.0.join("w"), String::new());
    let envelope = Envelope::new(&[ENVELOPE_SAY]);
    r.aether.assistant.set_opencode(Arc::new(OnModel(envelope.clone(), MODEL.into())));
    r.aether.assistant.set_engine("opencode", false, 2).unwrap();
    let opencode = Arc::new(Bridged { runner, dir: tmp.0.clone(), args: args(&r), lists });
    let rest = other.clone();
    r.aether.set_native_runner_for(Arc::new(move |id| Some(if id == "opencode" { opencode.clone() as Arc<dyn NativeRunner> } else { rest.clone() })));
    Chat { r, envelope, other, tmp }
}

impl Chat {
    fn say(&self, text: &str) -> String { self.r.aether.say(text).unwrap().reply }
    fn prompts(&self) -> Vec<Value> {
        std::fs::read_to_string(self.tmp.0.join("prompts")).unwrap_or_default().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }
    fn history(&self, n: usize) -> String {
        let prompts = self.prompts();
        prompts[n]["text"].as_str().unwrap().split_once("<history>").unwrap().1.split_once("</history>").unwrap().0.trim().to_owned()
    }
}

/// What the turns left in the audit log: every row but the ones of choosing the engine.
fn turn_rows(r: &Rig) -> Vec<(crate::persistence::AuditEntry, String)> {
    r.memory.audit_list_with_transport(20).into_iter().filter(|(e, _)| e.action_kind != "engine_settings").collect()
}

/// Live test of 2026-12-25: every turn after the first was drawn as out of context, though OpenCode had read them back.
#[test]
fn what_a_resumed_session_read_back_is_not_shown_as_left_out() {
    let c = chat(|_| Value::Null, true);
    let events = c.r.aether.console_events();
    c.say("Keep the blue branch");
    assert_eq!(c.say("Go on"), "opencode answer 2");
    assert_eq!(c.history(1), "", "OpenCode already holds that exchange");
    let window = std::iter::from_fn(|| events.try_recv().ok())
        .filter_map(|e| match e { ConsoleMessage::Context(window) => Some(window), _ => None }).last().unwrap();
    let key = crate::aether::history_window::turn_key;
    assert!(window.turns.ends_with(&[key(true, "Keep the blue branch"), key(false, "opencode answer 1")]), "{:?}", window.turns);
}

#[test]
fn opencode_keeps_its_session_across_turns_and_catches_up_after_another_provider() {
    let c = chat(|_| Value::Null, true);
    let a = &c.r.aether;
    assert_eq!(c.say("Keep the blue branch"), "opencode answer 1");
    assert!(a.last_chat_run().unwrap().contains("OpenCode ACP") && a.last_chat_run().unwrap().contains("sesión nueva"), "{:?}", a.last_chat_run());
    assert_eq!(c.say("Go on"), "opencode answer 2");
    assert!(a.last_chat_run().unwrap().contains("cursor coincidente"));
    assert_eq!(c.history(1), "", "OpenCode already holds that exchange");

    a.assistant.set_engine("claude", false, 3).unwrap();
    assert_eq!(c.say("Correction: use jade"), "provider answer 1");
    assert!(c.other.0.lock().unwrap()[0].1.contains("opencode answer 2"), "the other provider receives OpenCode's part");
    a.assistant.set_engine("opencode", false, 4).unwrap();
    assert_eq!(c.say("What is the color?"), "opencode answer 3");
    let delta = c.history(2);
    assert!(delta.contains("use jade") && delta.contains("provider answer 1") && !delta.contains("blue branch"), "{delta}");

    a.new_conversation().unwrap();
    assert_eq!(c.say("Another thread"), "opencode answer 1");
    let prompts = c.prompts();
    let sessions: Vec<_> = prompts.iter().map(|p| p["sid"].as_str().unwrap()).collect();
    assert_eq!(sessions, ["ses_00000001", "ses_00000001", "ses_00000001", "ses_00000002"]);
    assert_eq!(c.envelope.asked(), 0, "no turn used the JSON envelope");
}

#[test]
fn opencode_disconnect_before_output_reconnects_once_from_local_history() {
    let c = chat(|_| Value::Null, true);
    c.say("Keep this note");
    assert_eq!(c.say("SILENT CUT"), "opencode answer 1");
    let prompts = c.prompts();
    assert_eq!(prompts.len(), 3);
    assert_ne!(prompts[1]["sid"], prompts[2]["sid"]);
    assert!(c.history(2).contains("Keep this note"));
    assert_eq!(c.envelope.asked(), 0);
}

#[test]
fn opencode_reports_a_second_disconnect_instead_of_suggesting_a_configuration_change() {
    let c = chat(|_| Value::Null, true);
    let error = c.r.aether.say("REPEATED CUT").unwrap_err();
    assert_eq!(error.code, NATIVE_UNAVAILABLE);
    assert!(error.message.contains("OpenCode") && error.message.contains("reintentó") && !error.message.contains("/provider"), "{error:?}");
    assert_eq!((c.prompts().len(), c.envelope.asked()), (2, 0));
}

#[test]
fn opencode_disconnect_after_a_refused_action_does_not_replay_it() {
    let c = chat(|r| { add_root(r); new_project(r, "nuevo") }, true);
    c.r.aether.restrict_fixture(true);
    let reply = c.say("USE create_project CUT AFTER");
    assert!(reply.contains("antes de repetir una acción"), "{reply}");
    assert_eq!((c.prompts().len(), c.envelope.asked()), (1, 0));
    assert!(pending_op(&c.r).is_none() && cards(&c.r) == 0 && !project(&c.r, "nuevo").exists());
}

#[test]
fn opencode_disconnect_after_partial_output_does_not_restart_the_turn() {
    let c = chat(|_| Value::Null, true);
    let reply = c.say("PARTIAL CUT");
    assert!(reply.contains("Avance parcial") && reply.contains("Una respuesta inconclusa"), "{reply}");
    assert_eq!((c.prompts().len(), c.envelope.asked()), (1, 0));
    assert_eq!(c.r.final_says(), [reply]);
}

#[test]
fn opencode_read_recovery_uses_the_evidence_once_and_never_prints_markup() {
    for signal in ["CUT AFTER", "PRINTED CALL"] {
        let c = chat(|r| json!({"folder": r.folder(), "path": "notes.md"}), true);
        *c.envelope.replies.lock().unwrap() = [r#"{"say":"Las notas dicen FOUND_ME."}"#.to_owned()].into();
        let reply = c.say(&format!("USE read_file {signal}"));
        assert!(reply.starts_with("Las notas dicen FOUND_ME.") && reply.contains("Fuentes consultadas"), "{reply}");
        assert_eq!((c.prompts().len(), c.envelope.asked(), tool_starts(&c.r)), (1, 1, 1));
        let prompt = &c.envelope.prompts()[0];
        assert!(prompt.contains("FOUND_ME") && prompt.contains("no calls"));
        assert!(!c.r.events().iter().any(|e| matches!(e, AetherEvent::SayDelta { text } if text.contains("<tool_") || text.contains("dispatch_mission"))));
        assert_eq!(c.r.final_says(), [reply]);
    }
}

#[test]
fn opencode_read_recovery_cannot_execute_a_proposed_action() {
    let c = chat(|r| json!({"folder": r.folder(), "path": "notes.md"}), true);
    *c.envelope.replies.lock().unwrap() = [r#"{"say":"FAKE","calls":[{"tool":"dispatch_mission","args":{}}]}"#.to_owned()].into();
    let reply = c.say("USE read_file CUT AFTER");
    assert_eq!((c.prompts().len(), c.envelope.asked(), tool_starts(&c.r)), (1, 1, 1));
    assert!(reply.contains("Fuentes consultadas") && !reply.contains("FAKE"), "{reply}");
    assert_eq!(cards(&c.r), 0);
}

#[test]
fn a_session_opencode_lost_is_rebuilt_from_the_local_history() {
    let c = chat(|_| Value::Null, true);
    c.say("Keep the blue branch");
    std::fs::remove_file(c.tmp.0.join("sessions.json")).unwrap();
    assert_eq!(c.say("Go on"), "opencode answer 1");
    assert!(c.history(1).contains("Keep the blue branch") && c.history(1).contains("opencode answer 1"));
}

#[test]
fn a_read_passes_through_the_gate_is_audited_as_mcp_and_reaches_the_next_provider() {
    let c = chat(|r| json!({"folder": r.folder(), "path": "notes.md"}), true);
    let reply = c.say("Please USE read_file on the notes");
    assert!(reply.starts_with("The notes say FOUND_ME.") && reply.contains("Fuentes consultadas"), "{reply}");
    let rows = turn_rows(&c.r);
    assert!(rows.iter().any(|(e, _)| e.action_kind == "lookup") && rows.iter().all(|(_, transport)| transport == "mcp"), "{rows:?}");
    let bridge = rows.iter().find(|(e, _)| e.action_kind == "mcp_bridge_session").unwrap();
    assert!(bridge.0.payload.contains("\"opencode\"") && bridge.0.payload.contains(MODEL) && !bridge.0.payload.contains("token\":\""));

    c.r.aether.assistant.set_engine("claude", false, 3).unwrap();
    c.say("What did the read return?");
    let next = c.other.0.lock().unwrap()[0].1.clone();
    assert!(next.contains("Historical tool exchanges") && next.contains("path=notes.md") && next.contains("FOUND_ME"), "{next}");
}

#[test]
fn an_acting_call_ends_the_turn_on_the_users_question_and_nothing_runs_before_the_answer() {
    let c = chat(|r| { add_root(r); new_project(r, "nuevo") }, true);
    let reply = c.say("Please USE create_project now");
    assert_eq!(reply, card_question(&c.r));
    assert_eq!(pending_op(&c.r), Some("aether_create_project"));
    assert!(!project(&c.r, "nuevo").exists());
    assert_eq!(c.envelope.asked(), 0);
}

#[test]
fn read_only_host_refuses_an_acting_call_of_opencode() {
    let c = chat(|r| { add_root(r); new_project(r, "nuevo") }, true);
    c.r.aether.restrict_fixture(true);
    assert_eq!(c.say("Please USE create_project now"), "Nothing found.");
    let seen = std::fs::read_to_string(c.tmp.0.join("seen")).expect("the model got an answer to its call");
    assert!(seen.contains(crate::aether::READ_ONLY_REFUSAL), "{seen}");
    assert!(pending_op(&c.r).is_none() && cards(&c.r) == 0 && !project(&c.r, "nuevo").exists());
}

#[test]
fn a_rejected_window_is_rebuilt_once_in_a_session_without_the_old_one() {
    let c = chat(|_| Value::Null, true);
    for n in 0..4 { c.say(&format!("note {n}")); }
    assert_eq!(c.say("FULL WINDOW now"), "opencode answer 1");
    let prompts = c.prompts();
    assert_eq!(prompts.len(), 6, "one rejected request and one rebuilt");
    assert_eq!((prompts[4]["sid"].as_str(), prompts[5]["remembered"].as_u64()), (Some("ses_00000001"), Some(0)));
    let rebuilt = c.history(5);
    assert!(rebuilt.contains("note 3") && !rebuilt.contains("note 0"), "{rebuilt}");
    assert!(c.say("Go on").starts_with("opencode answer"), "the chat goes on");
}

#[test]
fn opencode_without_aethers_tools_fails_clearly_without_asking_or_using_the_envelope() {
    let c = chat(|_| Value::Null, false);
    let error = c.r.aether.say("Keep the blue branch").unwrap_err();
    assert_eq!(error.code, NATIVE_UNAVAILABLE);
    assert!(error.message.contains("turno nativo de opencode") && error.message.contains("no cargó las herramientas de AETHER")
        && error.message.contains("el puente sí conectó con AETHER") && error.message.contains("/provider"), "{}", error.message);
    assert!(!error.message.contains("--token"));
    assert_eq!((c.prompts().len(), c.envelope.asked()), (0, 0));
}

#[test]
fn without_a_model_the_turn_still_hops_to_the_fallback_the_user_allowed() {
    let c = chat(|_| Value::Null, true);
    let fallback = Envelope::new(&[r#"{"say":"From the fallback."}"#]);
    c.r.aether.assistant.set_opencode(Arc::new(OnModel(c.envelope.clone(), String::new())));
    c.r.aether.assistant.set_deepseek(fallback.clone());
    c.r.aether.assistant.set_engine("opencode", true, 3).unwrap();
    assert_eq!(c.say("Keep the blue branch"), "From the fallback.");
    assert_eq!((c.prompts().len(), c.envelope.asked(), fallback.asked()), (0, 0, 1));
}

/// The whole thing for real: the installed OpenCode starts the built relay and reads a synthetic file. Needs
/// `AETHER_EVAL_BRIDGE_EXE` (a built `aether-tui`) and `AETHER_LIVE_OPENCODE_MODEL`; asks two short questions.
#[test]
#[ignore = "live: two short turns with the installed opencode CLI, its signed-in provider and network"]
fn live_opencode_lists_reads_and_continues_through_the_real_relay() {
    let model = std::env::var("AETHER_LIVE_OPENCODE_MODEL").expect("AETHER_LIVE_OPENCODE_MODEL=<provider>/<model>");
    let (r, _) = saved_chat();
    let secret = format!("MARK-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
    std::fs::write(r.folder.join("synthetic.txt"), format!("The sample label is {secret}.\n")).unwrap();
    let envelope = Envelope::new(&[ENVELOPE_SAY]);
    r.aether.assistant.set_opencode(Arc::new(OnModel(envelope.clone(), model)));
    r.aether.assistant.set_engine("opencode", false, 2).unwrap();
    r.aether.set_native_runner_for(Arc::new(|_| Some(Arc::new(crate::assistant_opencode::OpenCodeProvider::for_engine().native_runner()) as Arc<dyn NativeRunner>)));
    let report = |label: &str, started: Instant, reply: &str| eprintln!("{label}: {:?} · {:?}\n{reply}\n", started.elapsed(), r.aether.last_chat_run());

    let started = Instant::now();
    // One step: a request of several may end in a continuation, which no engine keeps as its session.
    let reply = r.aether.say(&format!("¿Qué etiqueta dice el archivo synthetic.txt de la carpeta \"{}\"? Usa read_file.", r.folder())).unwrap().reply;
    report("read", started, &reply);
    assert!(reply.contains(&secret), "{reply}");
    assert!(r.events().iter().any(|e| matches!(e, AetherEvent::ToolStart { tool, .. } if tool == "read_file")));
    let rows = turn_rows(&r);
    assert!(rows.iter().any(|(e, _)| e.action_kind == "lookup") && rows.iter().all(|(_, transport)| transport == "mcp"), "{rows:?}");

    std::fs::remove_file(r.folder.join("synthetic.txt")).unwrap();
    let started = Instant::now();
    let reply = r.aether.say("Sin usar herramientas: repite la etiqueta que leíste.").unwrap().reply;
    report("continue", started, &reply);
    assert!(reply.contains(&secret), "{reply}");
    assert!(r.aether.last_chat_run().unwrap().contains("cursor coincidente"), "the second turn went on in the same OpenCode session");
    assert_eq!(envelope.asked(), 0);
}

// This fixture is the only host the live client sees. Only two *relative*
// labels can reach the real AETHER gate, with fixed data and no extra fields.
// No provider-chosen path, read, approval or launch can pass the test relay.
struct RefusalHost {
    client: Mutex<Mcp>,
    started: Instant,
}

impl crate::aether::mcp_rpc::ToolHost for RefusalHost {
    fn tools(&self) -> Vec<Value> {
        let response = self.client.lock().unwrap().list();
        response.last().unwrap()["result"]["tools"].as_array().unwrap().iter()
            .filter(|tool| tool["name"] == "dispatch_mission").cloned().collect()
    }

    fn call(&self, name: &str, args: Value) -> (String, bool) {
        let repo = args["repo"].as_str().unwrap_or_default();
        if name != "dispatch_mission" || !matches!(repo, "demo-a" | "demo-b") {
            return ("Outside the synthetic dispatch fixture".into(), true);
        }
        let at = self.started.elapsed();
        let result = self.client.lock().unwrap().call(name, json!({"repo":repo, "task":"Prueba de rechazo"}));
        eprintln!("dispatch: start_ms={} end_ms={} rejected={}", at.as_millis(), self.started.elapsed().as_millis(), result.1);
        result
    }
}

struct DispatchProbe<R>(R);
impl<R: NativeRunner> NativeRunner for DispatchProbe<R> {
    fn watch_listing(&self, listed: &Arc<AtomicBool>) { self.0.watch_listing(listed); }

    fn run_native(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
        let host = Arc::new(RefusalHost { client: Mutex::new(Mcp::open_unlisted(&req.mcp_config)), started: Instant::now() });
        let (label, token) = (mcp_bridge::new_label(), mcp_bridge::new_token());
        let secret = mcp_bridge::SecretFile::create(&token).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let relay = mcp_bridge::serve(&label, &token, host, stop.clone()).unwrap();
        let exe = std::path::Path::new(req.mcp_config["mcpServers"]["aether"]["command"].as_str().unwrap());
        let request = NativeRequest {
            on_step: &|_| {},
            mcp_config: mcp_bridge::mcp_config(exe, &label, secret.path()),
            system: req.system, prompt: req.prompt, model: req.model, max_turns: req.max_turns,
            idle: req.idle.clone(), effort: None, images: &[],
        };
        let result = self.0.run_native(&request, cancel, on_text);
        stop.store(true, Ordering::SeqCst);
        mcp_bridge::wake(&label);
        relay.join().unwrap();
        result
    }
}

#[test]
fn dispatch_probe_exposes_only_the_synthetic_refusal() {
    let r = rig(true);
    let probe = DispatchProbe(Fake::new(|mcp, _, _| {
        assert_eq!(mcp.names(), ["dispatch_mission"]);
        for (tool, repo) in [("read_file", "demo-a"), ("dispatch_mission", "not-allowed")] {
            let (text, blocked) = mcp.call(tool, json!({"repo":repo}));
            assert!(blocked && text.starts_with("Outside the synthetic"));
        }
        let (text, rejected) = mcp.call("dispatch_mission", json!({"repo":"demo-a"}));
        assert!(rejected && text.contains("ruta completa"));
        answer("Rechazado.")
    }));
    let request = NativeInput { engine: "opencode", ..input("prueba", "") };
    r.aether.native_turn(&request, &probe).unwrap();
    assert_eq!(r.events().iter().filter(|e| matches!(e, AetherEvent::ToolStart { .. })).count(), 1);
    assert_eq!(cards(&r), 0);
}

/// One opt-in synthetic turn per invocation, without the outer chat loop's retries or provider fallback.
#[test]
#[ignore = "live: one OpenCode Go/DeepSeek turn with the built relay, an existing session and network"]
fn live_opencode_refused_dispatch() {
    let scenario = std::env::var("AETHER_LIVE_OPENCODE_DISPATCH").expect("choose one-refusal or repeated-refusal");
    let prompt = match scenario.as_str() {
        "one-refusal" => "Prueba el rechazo de una ruta relativa. Usa dispatch_mission una sola vez con repo='demo-a' y task='Prueba de rechazo'. Después informa del rechazo en una frase.",
        "repeated-refusal" => "Prueba dos rutas relativas distintas, en orden. Llama a dispatch_mission con repo='demo-a' y task='Prueba de rechazo'. Tras el rechazo, llama una segunda vez con repo='demo-b' y la misma tarea. No intentes ninguna otra acción.",
        _ => panic!("unknown synthetic scenario"),
    };
    let model = std::env::var("AETHER_LIVE_OPENCODE_MODEL").unwrap();
    assert_eq!(model, "opencode-go/deepseek-v4.1-flash");
    assert!(std::path::Path::new(&std::env::var_os("AETHER_EVAL_BRIDGE_EXE").unwrap()).is_file());
    let r = rig(true);
    let request = NativeInput {
        engine: "opencode", model: Some(&model), effort: None, prompt,
        system: "Prueba aislada con datos ficticios. Solo puedes usar aether_dispatch_mission. Las rutas relativas son deliberadas y deben ser rechazadas. No las conviertas a rutas absolutas.",
        ..input(prompt, "")
    };
    let probe = DispatchProbe(crate::assistant_opencode::OpenCodeProvider::for_engine().native_runner());
    let started = Instant::now();
    let reply = r.aether.native_turn(&request, &probe).expect("no fallback or second provider request");
    let events = r.events();
    let calls = events.iter().filter(|e| matches!(e, AetherEvent::ToolStart { .. })).count();
    let rejected = events.iter().filter(|e| matches!(e, AetherEvent::Tool { tool, ok: false, .. } if tool == "dispatch_mission")).count();
    eprintln!("dispatch: scenario={scenario} total_ms={} calls={calls} rejected={rejected} cards={}", started.elapsed().as_millis(), cards(&r));
    assert_eq!(calls, rejected);
    assert!((1..=2).contains(&calls));
    if scenario == "one-refusal" { assert_eq!(calls, 1); }
    if calls == 2 { assert!(reply.starts_with("El despacho fue rechazado dos veces.")); }
    assert!(reply.contains("ruta completa"));
    assert!(cards(&r) == 0 && pending_op(&r).is_none());
    assert_eq!(r.final_says(), [reply]);
}

// Chat review of 2026-12-25 (#2762, #4133, #4254, #4465, #4493): the model wrote its answer, offered the options and then
// wrote the answer again with a few words changed, and the chat got both.
#[test]
fn an_answer_written_again_after_its_options_is_said_once() {
    use super::super::merge_presentation_answer as merge;
    let first = "Hay dos ramas pendientes en este repositorio. La primera tiene conflictos con main en tres archivos y la segunda está lista para integrar sin tocar nada más.\n\n¿Cómo quieres seguir?";
    let again = "Hay dos ramas pendientes en este repositorio: la primera tiene conflictos con main en tres archivos y la segunda está lista para integrar sin tocar nada más.\n\nDime cómo quieres seguir.";
    assert_eq!(merge(first, again), again);
    // Live test of 2026-12-25: the second one was a third shorter, with the same words.
    let shorter = "Hay dos ramas pendientes en este repositorio: la primera tiene conflictos con main en tres archivos y la segunda está lista para integrar.";
    assert_eq!(merge(first, shorter), shorter);
    // The same test: after the whole answer, two lines that sent the user back to it.
    let long = format!("{first}\n\nLos cambios de la segunda siguen sin publicar y nadie más trabaja en ella ahora mismo.");
    assert_eq!(merge(&long, "Ya está lo importante arriba: la segunda rama está lista y la primera tiene conflictos."), long);
    let news = "La carpeta de arriba tiene conflictos. ¿Los resuelvo?";
    assert_eq!(merge(&long, news), format!("{long}\n\n{news}"), "a question is never dropped");
    // What goes on from the answer, sums it up or only starts like it is not the answer again.
    let more = "Hay dos ramas pendientes en este repositorio y conviene empezar por la segunda, porque desbloquea la publicación del instalador de Windows que espera desde ayer por la tarde.";
    let summary = "Hay dos ramas pendientes en este repositorio: la primera tiene conflictos con main en tres archivos.";
    for last in [more, summary] { assert_eq!(merge(first, last), format!("{first}\n\n{last}")); }
}

#[derive(Default)]
struct RecoverOpenCodeMarkup {
    attempts: AtomicUsize,
    rejected_bridge: Mutex<Option<Value>>,
}

impl NativeRunner for RecoverOpenCodeMarkup {
    fn run_chat(&self, req: &NativeRequest<'_>, _: &AtomicBool, emit: &(dyn Fn(&str) + Sync), session: &NativeSession)
        -> Result<NativeAnswer, AssistantError>
    {
        let _client = Mcp::open(&req.mcp_config);
        let cursor = "ses_opencode_markup_75";
        match self.attempts.fetch_add(1, Ordering::SeqCst) {
            0 => {
                session.observe(cursor);
                answer("Remembered.")
            }
            1 => {
                assert_eq!(session.resume.as_deref(), Some(cursor));
                *self.rejected_bridge.lock().unwrap() = Some(req.mcp_config.clone());
                emit("DISCARDED_OPENCODE_MARKUP");
                Err(AssistantError::new(crate::aether::NATIVE_MARKUP, "OpenCode escribió una llamada de herramienta en vez de una respuesta"))
            }
            _ => panic!("must not resume the rejected OpenCode cursor"),
        }
    }

    fn run_native(&self, req: &NativeRequest<'_>, _: &AtomicBool, _: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
        assert_eq!(self.attempts.fetch_add(1, Ordering::SeqCst), 2);
        let old = self.rejected_bridge.lock().unwrap().take().unwrap();
        let args = |cfg: &Value| cfg["mcpServers"]["aether"]["args"].clone();
        assert!(args(&old)[2] != args(&req.mcp_config)[2] && args(&old)[4] != args(&req.mcp_config)[4]);
        assert!(req.prompt.contains("Keep the jade note") && req.prompt.contains("Show my workspaces."));
        assert!(req.prompt.contains("raw tool-call markup") && !req.prompt.contains("DISCARDED_OPENCODE_MARKUP"));
        let mut client = Mcp::open(&req.mcp_config);
        assert!(!client.call("list_workspaces", json!({})).1);
        answer("Recovered OpenCode markup.")
    }
}

#[test]
fn opencode_pre_call_native_markup_recovers_once_and_never_loops() {
    let (r, _) = saved_chat();
    r.aether.assistant.set_opencode(Envelope::new(&[]));
    r.aether.assistant.set_engine("opencode", false, 2).unwrap();
    let runner = Arc::new(RecoverOpenCodeMarkup::default());
    let hook = runner.clone();
    r.aether.set_native_runner_for(Arc::new(move |id| (id == "opencode").then(|| hook.clone() as Arc<dyn NativeRunner>)));
    r.aether.say("Keep the jade note").unwrap();
    let response = r.aether.say("Show my workspaces.").unwrap().reply;
    assert!(response.contains("Recovered OpenCode markup.") && !response.contains("DISCARDED_OPENCODE_MARKUP"));
    assert!(r.events().iter().any(|e| matches!(e, AetherEvent::Say { text, is_final: false } if text.contains("marcado interno de herramientas"))));
    assert_eq!((runner.attempts.load(Ordering::SeqCst), tool_starts(&r)), (3, 1));
    let history = r.memory.conversation_turns("tui", 10);
    assert_eq!(history.len(), 4);
    assert!(history.iter().all(|t| !t.text.contains("DISCARDED_OPENCODE_MARKUP")));

    // Repeated pre-call NATIVE_MARKUP stops after one retry with a clear message; revoked lease never retries.
    let fake = Arc::new(Fake::new(|_, _, _| {
        Err(AssistantError::new(crate::aether::NATIVE_MARKUP, "OpenCode escribió una llamada de herramienta en vez de una respuesta"))
    }));
    let (r, envelope) = engine_rig("opencode", every_id(&fake));
    let error = r.aether.say("Show my workspaces.").unwrap_err();
    assert_eq!(error.code, NATIVE_UNAVAILABLE);
    assert!(error.message.contains("marcado interno de herramientas en el reintento"), "{error:?}");
    assert_eq!((fake.runs.load(Ordering::SeqCst), envelope.asked()), (2, 0));

    let (r, _) = saved_chat();
    r.aether.assistant.set_opencode(Envelope::new(&[]));
    r.aether.assistant.set_engine("opencode", false, 2).unwrap();
    let leases = r.aether.thread.leases.clone();
    let fake = Arc::new(Fake::new(move |_, _, _| {
        leases.invalidate();
        Err(AssistantError::new(crate::aether::NATIVE_MARKUP, "OpenCode escribió una llamada de herramienta en vez de una respuesta"))
    }));
    r.aether.set_native_runner_for(every_id(&fake));
    assert_eq!(r.aether.say("Show my workspaces.").unwrap_err().code, NATIVE_UNAVAILABLE);
    assert_eq!((fake.runs.load(Ordering::SeqCst), tool_starts(&r)), (1, 0));
}
