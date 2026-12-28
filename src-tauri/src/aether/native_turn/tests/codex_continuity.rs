//! Native Codex chat continuity with a synthetic runner, plus an opt-in real cursor probe.
use super::*;
use crate::aether::native_turn::NativeSession;
use crate::assistant_codex::{DEFAULT_MODEL, DISABLED_FEATURES, SCRUBBED_ENV};
use crate::assistant_codex_native::{Event, Stream};

fn rejected_codex_item() -> AssistantError {
    // Exercise the actual fail-closed parser. The rejected item is never a candidate bridge call.
    let mut stream = Stream::new(NATIVE_MAX_TURNS, "gpt-6.3-astra");
    match stream.feed(br#"{"type":"item.started","item":{"id":"untrusted-id","type":"command_execution","command":"DISCARDED_COMMAND"}}"#) {
        Event::Fail(e) => {
            assert_eq!((e.code, e.message.as_str()), ("tool_use", crate::assistant_codex::TOOL_USE));
            e
        }
        _ => panic!("a Codex command must not pass as an Aether tool"),
    }
}

struct Astra;
impl Provider for Astra {
    fn name(&self) -> &'static str { "openai" }
    fn model(&self) -> String { "gpt-6.3-astra".into() }
    fn effort(&self) -> Option<String> { Some("high".into()) }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, _: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> {
        panic!("a rejected native attempt must not fall through to the envelope")
    }
}

#[derive(Default)]
struct RecoverCodex {
    attempts: AtomicUsize,
    rejected_bridge: Mutex<Option<Value>>,
}

impl NativeRunner for RecoverCodex {
    fn run_chat(&self, req: &NativeRequest<'_>, _: &AtomicBool, emit: &(dyn Fn(&str) + Sync), session: &NativeSession)
        -> Result<NativeAnswer, AssistantError>
    {
        let _client = Mcp::open(&req.mcp_config);
        let cursor = uuid::Uuid::from_u128(73).to_string();
        match self.attempts.fetch_add(1, Ordering::SeqCst) {
            0 => {
                session.observe(&cursor);
                answer("Remembered.")
            }
            1 => {
                assert_eq!(session.resume.as_deref(), Some(cursor.as_str()));
                assert_eq!((req.model, req.effort), (Some("gpt-6.3-astra"), Some("high")));
                *self.rejected_bridge.lock().unwrap() = Some(req.mcp_config.clone());
                emit("DISCARDED_DRAFT");
                Err(rejected_codex_item())
            }
            _ => panic!("must not resume the rejected cursor"),
        }
    }

    fn run_native(&self, req: &NativeRequest<'_>, _: &AtomicBool, _: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
        assert_eq!(self.attempts.fetch_add(1, Ordering::SeqCst), 2);
        assert_eq!((req.model, req.effort), (Some("gpt-6.3-astra"), Some("high")));
        let old = self.rejected_bridge.lock().unwrap().take().unwrap();
        let args = |cfg: &Value| cfg["mcpServers"]["aether"]["args"].clone();
        assert!(args(&old)[2] != args(&req.mcp_config)[2] && args(&old)[4] != args(&req.mcp_config)[4]);
        assert!(req.prompt.contains("project label: test-project") && req.prompt.contains("Show my workspaces."));
        assert!(req.prompt.contains("only the tools on the `aether` MCP server"));
        assert!(!req.prompt.contains("DISCARDED_") && !req.prompt.contains("untrusted-id"));
        let mut client = Mcp::open(&req.mcp_config);
        assert!(!client.call("list_workspaces", json!({})).1);
        answer("Recovered on the same model.")
    }
}

#[test]
fn codex_discard_before_a_call_rebuilds_the_turn_once_with_the_same_model_and_a_new_bridge() {
    let (r, _) = saved_chat();
    r.aether.assistant.set_openai(Arc::new(Astra));
    r.aether.assistant.set_engine("openai", false, 2).unwrap();
    let runner = Arc::new(RecoverCodex::default());
    let hook = runner.clone();
    r.aether.set_native_runner_for(Arc::new(move |id| (id == "openai").then(|| hook.clone() as Arc<dyn NativeRunner>)));
    r.aether.say("Remember the project label: test-project").unwrap();
    let response = r.aether.say("Show my workspaces.").unwrap().reply;
    assert!(response.contains("Recovered on the same model.") && !response.contains("DISCARDED_"));
    assert_eq!(runner.attempts.load(Ordering::SeqCst), 3);
    assert_eq!(tool_starts(&r), 1);
    assert_eq!(r.final_says(), ["Remembered.".to_owned(), response.clone()]);
    let history = r.memory.conversation_turns("tui", 10);
    assert_eq!(history.len(), 4);
    assert_eq!(history.iter().filter(|t| t.text == "Show my workspaces.").count(), 1);
    assert!(history.iter().all(|t| !t.text.contains("DISCARDED_")));
}

#[test]
fn codex_discard_retry_keeps_the_normal_confirmation_instead_of_running_an_action() {
    let (r, _) = saved_chat();
    r.aether.assistant.set_engine("openai", false, 2).unwrap();
    add_root(&r);
    let args = new_project(&r, "pending");
    let attempts = AtomicUsize::new(0);
    let fake = Arc::new(Fake::new(move |mcp, cancel, _| {
        if attempts.fetch_add(1, Ordering::SeqCst) == 0 { return Err(rejected_codex_item()); }
        mcp.call("create_project", args.clone());
        Err(wait_for_cancel(cancel))
    }));
    r.aether.set_native_runner_for(every_id(&fake));
    let reply = r.aether.say("Crea el proyecto pending").unwrap().reply;
    assert_eq!(reply, card_question(&r));
    assert_eq!((fake.runs.load(Ordering::SeqCst), tool_starts(&r)), (2, 1));
    assert_eq!(pending_op(&r), Some("aether_create_project"));
    assert!(!project(&r, "pending").exists());
}

#[test]
fn stopping_codex_wins_over_discard_recovery() {
    let (r, _) = saved_chat();
    r.aether.assistant.set_engine("openai", false, 2).unwrap();
    let stop = r.aether.stop.clone();
    let fake = Arc::new(Fake::new(move |_, _, emit| {
        emit("DISCARDED_DRAFT");
        stop.store(true, Ordering::SeqCst);
        Err(rejected_codex_item())
    }));
    r.aether.set_native_runner_for(every_id(&fake));
    let reply = r.aether.say("Show my workspaces.").unwrap().reply;
    assert!(!reply.contains("DISCARDED_"));
    assert_eq!((fake.runs.load(Ordering::SeqCst), tool_starts(&r)), (1, 0));
    assert!(r.memory.conversation_turns("tui", 10).iter().all(|t| !t.text.contains("DISCARDED_")));
}

#[test]
fn a_revoked_chat_lease_cannot_be_turned_into_an_unbound_codex_retry() {
    let (r, _) = saved_chat();
    r.aether.assistant.set_engine("openai", false, 2).unwrap();
    let leases = r.aether.thread.leases.clone();
    let fake = Arc::new(Fake::new(move |_, _, _| {
        leases.invalidate();
        Err(rejected_codex_item())
    }));
    r.aether.set_native_runner_for(every_id(&fake));
    assert_eq!(r.aether.say("Show my workspaces.").unwrap_err().code, NATIVE_UNAVAILABLE);
    assert_eq!((fake.runs.load(Ordering::SeqCst), tool_starts(&r)), (1, 0));
}

#[test]
fn codex_discard_does_not_loop_cross_engines_or_replay_even_a_refused_bridge_call() {
    for (id, called, expected) in [("openai", false, 2), ("openai", true, 1), ("openai-api", false, 1)] {
        let fake = Arc::new(Fake::new(move |mcp, _, _| {
            if called { let _ = mcp.call("offer_options", json!({"options":["a"]})); }
            Err(rejected_codex_item())
        }));
        let (r, envelope) = engine_rig(id, every_id(&fake));
        let result = r.aether.say("Review the project.");
        if !called {
            let error = result.unwrap_err();
            assert_eq!(error.code, NATIVE_UNAVAILABLE);
            if id == "openai" { assert!(error.message.contains("reintento") && !error.message.contains("DISCARDED_")); }
        }
        assert_eq!((fake.runs.load(Ordering::SeqCst), envelope.asked()), (expected, 0), "{id}, called={called}");
    }
}

struct AgyTestModel;
impl Provider for AgyTestModel {
    fn name(&self) -> &'static str { "agy" }
    fn model(&self) -> String { "agy-test-model".into() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, _: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> {
        panic!("a rejected native AGY attempt must not fall through to the envelope")
    }
}

#[derive(Default)]
struct RecoverAgy {
    attempts: AtomicUsize,
    rejected_bridge: Mutex<Option<Value>>,
}

impl NativeRunner for RecoverAgy {
    fn run_chat(&self, req: &NativeRequest<'_>, _: &AtomicBool, emit: &(dyn Fn(&str) + Sync), session: &NativeSession)
        -> Result<NativeAnswer, AssistantError>
    {
        let _client = Mcp::open(&req.mcp_config);
        let cursor = uuid::Uuid::from_u128(74).to_string();
        match self.attempts.fetch_add(1, Ordering::SeqCst) {
            0 => {
                session.observe(&cursor);
                answer("Remembered.")
            }
            1 => {
                assert_eq!(session.resume.as_deref(), Some(cursor.as_str()));
                assert_eq!(req.model, Some("agy-test-model"));
                *self.rejected_bridge.lock().unwrap() = Some(req.mcp_config.clone());
                emit("DISCARDED_AGY_DRAFT");
                Err(AssistantError::tool_use("AGY intentó llamar a una herramienta integrada: read_file", "read_file", "builtin"))
            }
            _ => panic!("must not resume the rejected AGY cursor"),
        }
    }

    fn run_native(&self, req: &NativeRequest<'_>, _: &AtomicBool, _: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
        assert_eq!(self.attempts.fetch_add(1, Ordering::SeqCst), 2);
        assert_eq!(req.model, Some("agy-test-model"));
        let old = self.rejected_bridge.lock().unwrap().take().unwrap();
        let args = |cfg: &Value| cfg["mcpServers"]["aether"]["args"].clone();
        assert!(args(&old)[2] != args(&req.mcp_config)[2] && args(&old)[4] != args(&req.mcp_config)[4]);
        assert!(req.prompt.contains("project label: agy-project") && req.prompt.contains("Show my workspaces."));
        assert!(req.prompt.contains("call_mcp_tool") && req.prompt.contains("ServerName: \"aether\""));
        assert!(!req.prompt.contains("DISCARDED_AGY_DRAFT"));
        let mut client = Mcp::open(&req.mcp_config);
        assert!(!client.call("list_workspaces", json!({})).1);
        answer("Recovered on AGY.")
    }
}

#[test]
fn agy_tool_use_before_a_call_recovers_once_with_new_bridge_and_rolls_back_draft() {
    let r = rig_with(true, Arc::new(AgyTestModel));
    r.aether.bind_conversation("tui");
    r.aether.assistant.set_engine("agy", false, 2).unwrap();
    let runner = Arc::new(RecoverAgy::default());
    let hook = runner.clone();
    r.aether.set_native_runner_for(Arc::new(move |id| (id == "agy").then(|| hook.clone() as Arc<dyn NativeRunner>)));
    r.aether.say("Remember the project label: agy-project").unwrap();
    let response = r.aether.say("Show my workspaces.").unwrap().reply;
    assert!(response.contains("Recovered on AGY.") && !response.contains("DISCARDED_AGY_DRAFT"));
    assert!(r.events().iter().any(|e| matches!(e, AetherEvent::Say { text, is_final: false } if text.contains("Descarté el borrador de Antigravity"))));
    assert_eq!(runner.attempts.load(Ordering::SeqCst), 3);
    assert_eq!(tool_starts(&r), 1);
    assert_eq!(r.final_says(), ["Remembered.".to_owned(), response.clone()]);
    let history = r.memory.conversation_turns("tui", 10);
    assert_eq!(history.len(), 4);
    assert!(history.iter().all(|t| !t.text.contains("DISCARDED_AGY_DRAFT")));
}

#[test]
fn agy_tool_use_does_not_loop_replay_after_call_or_retry_with_revoked_lease() {
    for (called, expected) in [(false, 2), (true, 1)] {
        let fake = Arc::new(Fake::new(move |mcp, _, _| {
            if called { let _ = mcp.call("offer_options", json!({"options":["a"]})); }
            Err(AssistantError::tool_use("AGY intentó llamar a un servidor MCP fuera de aether", "call_mcp_tool", "mcp"))
        }));
        let (r, envelope) = engine_rig("agy", every_id(&fake));
        let result = r.aether.say("Review the project.");
        if !called {
            let error = result.unwrap_err();
            assert_eq!(error.code, NATIVE_UNAVAILABLE);
            assert!(error.message.contains("Antigravity") && error.message.contains("reintento"), "{error:?}");
        }
        assert_eq!((fake.runs.load(Ordering::SeqCst), envelope.asked()), (expected, 0), "called={called}");
    }

    let (r, _) = saved_chat();
    r.aether.assistant.set_engine("agy", false, 2).unwrap();
    let leases = r.aether.thread.leases.clone();
    let fake = Arc::new(Fake::new(move |_, _, _| {
        leases.invalidate();
        Err(AssistantError::tool_use("AGY intentó llamar a una herramienta integrada: read_file", "read_file", "builtin"))
    }));
    r.aether.set_native_runner_for(every_id(&fake));
    assert_eq!(r.aether.say("Show my workspaces.").unwrap_err().code, NATIVE_UNAVAILABLE);
    assert_eq!((fake.runs.load(Ordering::SeqCst), tool_starts(&r)), (1, 0));
}

#[test]
fn agy_pre_call_native_markup_recovers_once_and_never_loops_or_replays_after_call() {
    let attempts = AtomicUsize::new(0);
    let fake = Arc::new(Fake::new(move |mcp, _, emit| {
        if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
            emit("DISCARDED_MARKUP_DRAFT");
            return Err(AssistantError::new(crate::aether::NATIVE_MARKUP, "AGY escribió una llamada de herramienta en vez de una respuesta"));
        }
        assert!(!mcp.call("list_workspaces", json!({})).1);
        answer("Recovered from markup.")
    }));
    let (r, envelope) = engine_rig("agy", every_id(&fake));
    let reply = r.aether.say("Show my workspaces.").unwrap().reply;
    assert!(reply.contains("Recovered from markup.") && !reply.contains("DISCARDED_MARKUP_DRAFT"));
    assert!(r.events().iter().any(|e| matches!(e, AetherEvent::Say { text, is_final: false } if text.contains("marcado interno de herramientas"))));
    assert!(fake.seen().prompt.contains("raw tool-call markup") && !fake.seen().prompt.contains("DISCARDED_MARKUP_DRAFT"));
    assert_eq!((fake.runs.load(Ordering::SeqCst), envelope.asked(), tool_starts(&r)), (2, 0, 1));

    // Repeated NATIVE_MARKUP stops after the single retry with an actionable message; post-call never retries.
    for (called, expected) in [(false, 2), (true, 1)] {
        let fake = Arc::new(Fake::new(move |mcp, _, _| {
            if called { let _ = mcp.call("offer_options", json!({"options":["a"]})); }
            Err(AssistantError::new(crate::aether::NATIVE_MARKUP, "AGY escribió una llamada de herramienta en vez de una respuesta"))
        }));
        let (r, envelope) = engine_rig("agy", every_id(&fake));
        let result = r.aether.say("Review the project.");
        if !called {
            let error = result.unwrap_err();
            assert_eq!(error.code, NATIVE_UNAVAILABLE);
            assert!(error.message.contains("marcado interno de herramientas en el reintento"), "{error:?}");
        }
        assert_eq!((fake.runs.load(Ordering::SeqCst), envelope.asked()), (expected, 0), "called={called}");
    }

    // Revoked lease never retries NATIVE_MARKUP.
    let (r, _) = saved_chat();
    r.aether.assistant.set_engine("agy", false, 2).unwrap();
    let leases = r.aether.thread.leases.clone();
    let fake = Arc::new(Fake::new(move |_, _, _| {
        leases.invalidate();
        Err(AssistantError::new(crate::aether::NATIVE_MARKUP, "AGY escribió una llamada de herramienta en vez de una respuesta"))
    }));
    r.aether.set_native_runner_for(every_id(&fake));
    assert_eq!(r.aether.say("Show my workspaces.").unwrap_err().code, NATIVE_UNAVAILABLE);
    assert_eq!((fake.runs.load(Ordering::SeqCst), tool_starts(&r)), (1, 0));
}

// Optional real cursor probe: use the authenticated local harness for bridge
// registration only; never send the server config, project context or tools.
const SEED: &str = "The synthetic sample label is 785316. Answer only NOTED.";
const CHANGE: &str = "Replace the active sample label with 259473. Answer only UPDATED.";
const ASK: &str = "What is the latest sample label? Reply only with six digits or MISSING if unknown.";

struct CursorProbe {
    count: AtomicUsize,
    first: Mutex<Option<String>>,
}

impl NativeRunner for CursorProbe {
    fn run_native(&self, _: &NativeRequest<'_>, _: &AtomicBool, _: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
        panic!("local cursor binding was lost");
    }

    fn run_chat(&self, req: &NativeRequest<'_>, stop: &AtomicBool, _: &(dyn Fn(&str) + Sync), session: &NativeSession)
        -> Result<NativeAnswer, AssistantError>
    {
        use crate::assistant::availability::{locate, Host};
        let _local = Mcp::open(&req.mcp_config);
        let n = self.count.fetch_add(1, Ordering::SeqCst);
        let earlier = req.prompt.rsplit_once("<history>\n").unwrap().1.split_once("</history>").unwrap().0;
        let current = req.prompt.rsplit_once("\nUser: ").unwrap().1.lines().next().unwrap();
        let (delta, message, expected) = match n {
            0 => (String::new(), SEED, "NOTED"),
            1 => (String::new(), ASK, "785316"),
            2 => (format!("user: {CHANGE}\naether: UPDATED\n"), ASK, "259473"),
            _ => panic!("no additional requests"),
        };
        assert_eq!(earlier, delta);
        assert_eq!(current, message);
        assert!(session.resume.as_deref() == self.first.lock().unwrap().as_deref(), "unexpected cursor");
        assert_eq!(session.resume.is_some(), n > 0);
        let cwd = std::env::current_dir().unwrap();
        let host = Host::from_lookup(&|k| std::env::var_os(k));
        let mut command = std::process::Command::new(locate("codex", &host).unwrap());
        command.args(["exec", "--sandbox", "read-only", "--ignore-user-config", "--ignore-rules", "--skip-git-repo-check", "-C"])
            .arg(&cwd).arg("--json");
        for feature in DISABLED_FEATURES { command.args(["--disable", feature]); }
        command.args(["-c", "features.memories=false", "-c", "web_search=disabled", "-c", "project_doc_max_bytes=0"]);
        for key in SCRUBBED_ENV { command.env_remove(key); }
        // Only a UUID reported by this test's own initial response is eligible.
        if let Some(id) = &session.resume { command.args(["resume", id]); }
        command.arg("-").current_dir(&cwd);
        let text = format!("Synthetic chat. Do not use tools.\n{delta}user: {message}");
        let response = crate::opencode_process::run_with_input(command, text.as_bytes(), stop,
            Duration::from_secs(120), Limits::default().output_bytes).unwrap_or_else(|_| panic!("Codex transport failed"));
        let checked = crate::assistant_codex::parse_stream(&response.bytes, DEFAULT_MODEL)?;
        assert!(response.success && checked.response.trim() == expected, "unexpected live answer");
        let mut stream = Stream::new(1, DEFAULT_MODEL);
        for line in response.bytes.split(|c| *c == b'\n') {
            match stream.feed(line) {
                Event::Thread(id) => session.observe(&id),
                Event::Done(answer) => {
                    let id = session.observed().expect("Codex did not acknowledge a unique thread");
                    let mut first = self.first.lock().unwrap();
                    if n == 0 { *first = Some(id.clone()); }
                    assert!(first.as_ref() == Some(&id), "Codex silently changed threads");
                    assert!(answer.text.trim() == expected);
                    eprintln!("cursor turn={} resumed={} missing_lines={} matched=true", n + 1, n > 0, earlier.lines().count());
                    return Ok(answer);
                }
                Event::Fail(e) => return Err(e),
                _ => {}
            }
        }
        panic!("no terminal event")
    }
}

#[test]
#[ignore = "manual: three isolated Codex requests; keeps a synthetic native thread"]
fn live_codex_resumes_its_own_cursor_and_receives_only_missing_turns() {
    assert!(std::env::var("AETHER_LIVE_CONSENT").is_ok_and(|s| s == "three-isolated-codex-turns"));
    let root = std::env::current_dir().unwrap();
    assert!(root.starts_with(std::env::temp_dir()) && root.file_name().unwrap() == "aether-synthetic-only");
    assert!(root.read_dir().unwrap().next().is_none());
    let (r, _) = saved_chat();
    let a = &r.aether;
    let runner = Arc::new(CursorProbe { count: AtomicUsize::new(0), first: Mutex::new(None) });
    a.set_native_runner_for(Arc::new(move |id| (id == "openai").then(|| runner.clone() as Arc<dyn NativeRunner>)));
    a.assistant.set_engine("openai", false, 2).unwrap();
    assert_eq!(a.say(SEED).unwrap().reply, "NOTED");
    assert_eq!(a.say(ASK).unwrap().reply, "785316");
    a.assistant.set_opencode(Envelope::new(&[r#"{"say":"UPDATED"}"#]));
    a.assistant.set_engine("opencode", false, 3).unwrap();
    assert_eq!(a.say(CHANGE).unwrap().reply, "UPDATED");
    a.assistant.set_engine("openai", false, 4).unwrap();
    assert_eq!(a.say(ASK).unwrap().reply, "259473");
}
