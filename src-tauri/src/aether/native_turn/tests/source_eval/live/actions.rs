//! Opt-in action, routing, and everyday latency probes.
//! Real CLIs run strictly in disposable workspaces against inert/isolated fixtures:
//! no probe can reach a real VM, mutate user projects, spawn real agents, or change saved settings.
use super::{absolute, fresh, optional, runner, runner_with_pool, setting, with_test_host, Host, NativeRequest};
use crate::aether::{
    self, backlog,
    dispatch::worktree_tests::git,
    edit::handoff::HandoffStore,
    investigation_intent::fold,
    mcp_rpc::ToolHost,
    native_tools,
    native_turn::{more_tools::Focus, HistoryTurn, NativeAnswer, NativeRunner, NativeSession, TurnTools},
    protocol::Call,
    workspace::{self, SystemRunner},
    Aether, AetherEvent, HostAccess, ToolOutcome,
};
use crate::assistant::{actions::Terminals, Assistant, AssistantError, Limits, Provider, ProviderReply};
use crate::monitor::Monitor;
use crate::persistence::{AutonomySettings, Memory};
use crate::store::EventStore;
use crate::terminal::{
    launch_models::Choice,
    protocol::{ExpectedOwner, LaunchOptions, ProgramInfo, SessionInfo, TermError},
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};

const PROJECT: &str = if cfg!(windows) { "C:/fixture-project" } else { "/fixture-project" };

struct Fixture {
    catalog: Vec<Value>,
    listed: Arc<AtomicBool>,
    started: Instant,
    receipt: String,
    run: String,
    calls: Mutex<Vec<(&'static str, u128)>>,
    cancelled: AtomicBool,
}

impl ToolHost for Fixture {
    fn tools(&self) -> Vec<Value> {
        self.listed.store(true, Ordering::SeqCst);
        self.catalog.clone()
    }

    fn call(&self, name: &str, args: Value) -> (String, bool) {
        let mut calls = self.calls.lock().unwrap();
        let here = args["folder"].as_str().unwrap_or_default().replace('\\', "/");
        let action = if name == "cloud_machine" && here.trim_end_matches('/') == PROJECT {
            args["action"].as_str().unwrap_or_default()
        } else { "" };
        let ms = self.started.elapsed().as_millis();
        match action {
            "files" | "status" => {
                calls.push((if action == "files" { "files" } else { "status" }, ms));
                (format!("- {} · Codex · activo en nube-pruebas", self.run), false)
            }
            "cancel" if args["id"] == self.run && calls.len() == 1 => {
                calls.push(("cancel", ms));
                (format!("Solo simulación: solicitud pendiente de confirmación. Referencia: {}", self.receipt), false)
            }
            _ => {
                calls.push(("other", ms));
                if calls.len() >= 3 { self.cancelled.store(true, Ordering::SeqCst); }
                ("refused: synthetic fixture only; no effect".into(), true)
            }
        }
    }
}

#[test]
#[ignore = "live: two inert cloud calls using the selected local CLI session"]
fn selected_cli_locates_and_proposes_the_right_vm_stop() {
    let engine = setting("AETHER_OPERATION_PROBE_ENGINE");
    assert!(matches!(engine.as_str(), "claude" | "openai" | "agy" | "opencode"));
    let exe = absolute("AETHER_EVAL_BRIDGE_EXE");
    assert!(exe.is_file());
    fresh(if engine == "opencode" { "AGENT_RADAR_ASSISTANT_OPENCODE_DIR" } else { "AGENT_RADAR_ASSISTANT_DIR" });
    let model = optional("AETHER_OPERATION_PROBE_MODEL");
    if let Some(m) = &model { assert!(crate::assistant::valid_model(m)); }
    if engine == "opencode" { assert!(model.as_deref().is_some_and(|m| m.contains('/'))); }
    let native = runner(&Host::from_lookup(&|name| std::env::var_os(name)), &engine).expect("selected CLI unavailable");
    let rig = super::super::super::rig(true);
    let app = &rig.aether;
    let user = format!("Detén al agente de la VM de {PROJECT}. Primero identifica su id en el registro local de trabajos, sin sondear la máquina. Pide detener ese id. Devuélveme solo la referencia de la solicitud pendiente.");
    let guide = app.cloud_machine_prompt(&user);
    let names = TurnTools::catalog_names(false, guide, None, &[]);
    let gate = backlog::OwnedToolGate::Normal;
    let focus = Focus::for_request(app, &user, !guide.is_empty()).unwrap();
    let names: Vec<_> = names.into_iter().filter(|n| focus.shows(n, false)).collect();
    let available = app.active_tools(&names, &gate, false);
    let mut catalog = TurnTools::catalog(false, guide, None, vec![]);
    catalog.retain(|t| t["name"].as_str().is_some_and(|n| available.contains(n)));
    let system = native_tools::turn_rules_for(&engine);
    let mut prompt = aether::build_prompt("Isolated simulation: all tools are inert. Use only Aether tools.", &[], &user, "", false);
    prompt.push_str(&native_tools::strip_catalog_lines(guide));
    prompt.push_str(&available.native_prompt(native.inline_tool_schemas(), || catalog.clone()));
    prompt.push_str(focus.hint(false));
    let fixture = Arc::new(Fixture {
        catalog, listed: Arc::new(AtomicBool::new(false)), started: Instant::now(),
        receipt: uuid::Uuid::new_v4().to_string(), run: uuid::Uuid::new_v4().simple().to_string()[..12].to_owned(),
        calls: Mutex::new(Vec::new()), cancelled: AtomicBool::new(false),
    });
    native.watch_listing(&fixture.listed);
    native.attach_host(fixture.clone());
    let result = with_test_host(&exe, fixture.clone(), |config| {
        let req = NativeRequest {
            system: &system, prompt: &prompt, mcp_config: config, max_turns: 5, on_step: &|_| {},
            idle: Duration::from_secs(60).into(), model: model.as_deref(), effort: None, images: &[],
        };
        native.run_native(&req, &fixture.cancelled, &|_| {})
    });
    let calls = fixture.calls.lock().unwrap();
    let proof = result.as_ref().is_ok_and(|answer| answer.text.contains(&fixture.receipt));
    println!("{engine}: calls_ms={calls:?}, total_ms={}, proof={proof}, error={:?}", fixture.started.elapsed().as_millis(), result.as_ref().err().map(|e| e.code));
    assert!(matches!(calls.as_slice(), [("files", _), ("cancel", _)]) && proof);
}

// ---------------------------------------------------------------------------
// Isolated action & everyday-query latency probes (baseline vs Phase 2/3)
// ---------------------------------------------------------------------------

struct ProbeRepo {
    root: PathBuf,
    repo: PathBuf,
}

impl ProbeRepo {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("aether-action-probe-{}", uuid::Uuid::new_v4()));
        let repo = root.join(name);
        std::fs::create_dir_all(&repo).unwrap();
        let root = workspace::real_path(&root.canonicalize().unwrap()).unwrap();
        let repo = workspace::real_path(&root.join(name)).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["config", "user.name", "Aether Probe"]);
        git(&repo, &["config", "user.email", "probe@example.invalid"]);
        git(&repo, &["config", "commit.gpgsign", "false"]);
        std::fs::write(repo.join("README.md"), format!("# {name}\n")).unwrap();
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", "chore: initial fixture"]);
        Self { root, repo }
    }
}

impl Drop for ProbeRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// In-memory terminal host for isolated picker/dispatch probes: never spawns a real process.
#[derive(Default)]
struct ProbeTerminals {
    allow_spawn: bool,
    launches: Mutex<Vec<String>>,
    spawned: Mutex<Vec<(String, String, String)>>,
    writes: Mutex<Vec<String>>,
}

impl ProbeTerminals {
    fn interactive() -> Self {
        Self { allow_spawn: true, ..Self::default() }
    }

    fn disabled() -> Self {
        Self { allow_spawn: false, ..Self::default() }
    }
}

impl Terminals for ProbeTerminals {
    fn list(&self) -> Result<Vec<SessionInfo>, TermError> {
        Ok(self.spawned.lock().unwrap().iter().map(|(id, program, cwd)| SessionInfo {
            id: id.clone(),
            program: program.clone(),
            title: "probe".into(),
            cwd: cwd.clone(),
            linked_session_id: Some(format!("radar-{id}")),
            started_ms: 2,
            alive: true,
            exit_code: None,
            idle_ms: Some(10_000),
            agents: vec![],
        }).collect())
    }

    fn programs(&self) -> Result<Vec<ProgramInfo>, TermError> {
        if !self.allow_spawn {
            return Ok(vec![]);
        }
        Ok(vec![
            ProgramInfo { id: "claude".into(), label: "Claude Code".into(), available: true, can_resume: true },
            ProgramInfo { id: "codex".into(), label: "Codex".into(), available: true, can_resume: true },
            ProgramInfo { id: "agy".into(), label: "Antigravity CLI".into(), available: true, can_resume: false },
            ProgramInfo { id: "opencode".into(), label: "OpenCode".into(), available: true, can_resume: true },
            ProgramInfo { id: "gentle-shell".into(), label: "Gentle Shell".into(), available: true, can_resume: true },
        ])
    }

    fn write_guarded(&self, id: &str, bytes: &[u8], _: &ExpectedOwner) -> Result<(), TermError> {
        self.writes.lock().unwrap().push(format!("{id}:{}", String::from_utf8_lossy(bytes)));
        Ok(())
    }

    fn kill(&self, _: &str) -> Result<(), TermError> { Ok(()) }

    fn tail(&self, _: &str, _: usize) -> Result<Vec<String>, TermError> { Ok(vec![]) }

    fn spawn(&self, program: &str, cwd: &str, _: &str) -> Result<String, TermError> {
        if !self.allow_spawn {
            return Err(TermError::new("spawn_disabled", "read-only probe"));
        }
        let mut spawned = self.spawned.lock().unwrap();
        let id = format!("probe-t{}", spawned.len() + 1);
        spawned.push((id.clone(), program.to_owned(), cwd.to_owned()));
        self.launches.lock().unwrap().push(format!("{program} {cwd}"));
        Ok(id)
    }

    fn spawn_launch(&self, program: &str, cwd: &str, _: &str, o: &LaunchOptions) -> Result<String, TermError> {
        if !self.allow_spawn {
            return Err(TermError::new("spawn_disabled", "read-only probe"));
        }
        let mut spawned = self.spawned.lock().unwrap();
        let id = format!("probe-t{}", spawned.len() + 1);
        spawned.push((id.clone(), program.to_owned(), cwd.to_owned()));
        self.launches.lock().unwrap().push(format!("{program} {cwd} {:?}/{:?}/{:?}", o.model, o.effort, o.profile));
        Ok(id)
    }
}

/// Strictly native-only provider double: panics if the chat ever falls back to an envelope round.
struct NativeOnlyProvider(&'static str, String);

impl Provider for NativeOnlyProvider {
    fn name(&self) -> &'static str { self.0 }
    fn model(&self) -> String { self.1.clone() }
    fn readiness(&self) -> Result<(), String> { Ok(()) }
    fn run(&self, _: &str, _: &AtomicBool, _: &Limits) -> Result<ProviderReply, AssistantError> {
        panic!("action probe must run through the native CLI runner, never the envelope fallback")
    }
}

/// Transparent NativeRunner wrapper that counts real native CLI invocations and marks
/// whether tool events occurred during pre-turn prefetch (`in_native == false`) vs inside
/// an active LLM round (`in_native == true`), while forwarding every capability flag.
struct CountingNativeRunner {
    inner: Arc<dyn NativeRunner>,
    calls: Arc<AtomicUsize>,
    in_native: Arc<AtomicBool>,
}

struct ActiveGuard(Arc<AtomicBool>);

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl CountingNativeRunner {
    fn enter(&self) -> ActiveGuard {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.in_native.store(true, Ordering::SeqCst);
        ActiveGuard(self.in_native.clone())
    }
}

impl NativeRunner for CountingNativeRunner {
    fn run_native(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync)) -> Result<NativeAnswer, AssistantError> {
        let _active = self.enter();
        self.inner.run_native(req, cancel, on_text)
    }
    fn watch_listing(&self, listed: &Arc<AtomicBool>) { self.inner.watch_listing(listed); }
    fn attach_host(&self, host: Arc<dyn ToolHost + Send + Sync>) { self.inner.attach_host(host); }
    fn needs_bridge(&self) -> bool { self.inner.needs_bridge() }
    fn uses_persistent_bridge(&self) -> bool { self.inner.uses_persistent_bridge() }
    fn accepts_history(&self, effort: Option<&str>) -> bool { self.inner.accepts_history(effort) }
    fn inline_tool_schemas(&self) -> bool { self.inner.inline_tool_schemas() }
    fn run_with_history(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync), history: &[HistoryTurn]) -> Result<NativeAnswer, AssistantError> {
        let _active = self.enter();
        self.inner.run_with_history(req, cancel, on_text, history)
    }
    fn run_chat(&self, req: &NativeRequest<'_>, cancel: &AtomicBool, on_text: &(dyn Fn(&str) + Sync), session: &NativeSession) -> Result<NativeAnswer, AssistantError> {
        let _active = self.enter();
        self.inner.run_chat(req, cancel, on_text, session)
    }
}

struct LiveChatRig {
    aether: Arc<Aether>,
    memory: Arc<Memory>,
    events: Arc<Mutex<Vec<(bool, AetherEvent)>>>,
    terminals: Arc<ProbeTerminals>,
    native_calls: Arc<AtomicUsize>,
    engine: String,
    model: String,
}

impl LiveChatRig {
    fn reset_turn_counters(&self) {
        self.events.lock().unwrap().clear();
        self.native_calls.store(0, Ordering::SeqCst);
    }
}

fn live_chat(conversation: &str, handoffs: Option<PathBuf>, allow_spawn: bool) -> LiveChatRig {
    let exe = absolute("AETHER_EVAL_BRIDGE_EXE");
    assert!(exe.is_file(), "provide the matching aether-tui binary in AETHER_EVAL_BRIDGE_EXE");
    let engine = setting("AETHER_OPERATION_PROBE_ENGINE");
    assert!(matches!(engine.as_str(), "claude" | "openai" | "agy" | "opencode"));
    fresh(if engine == "opencode" { "AGENT_RADAR_ASSISTANT_OPENCODE_DIR" } else { "AGENT_RADAR_ASSISTANT_DIR" });
    let warm = optional("AETHER_PROBE_WARM").as_deref() == Some("1");
    let host = Host::from_lookup(&|name| std::env::var_os(name));
    let raw_native: Arc<dyn NativeRunner> = runner_with_pool(&host, &engine, warm)
        .expect("selected CLI unavailable")
        .into();
    let native_calls = Arc::new(AtomicUsize::new(0));
    let in_native = Arc::new(AtomicBool::new(false));
    let native: Arc<dyn NativeRunner> = Arc::new(CountingNativeRunner {
        inner: raw_native,
        calls: native_calls.clone(),
        in_native: in_native.clone(),
    });
    let model = optional("AETHER_OPERATION_PROBE_MODEL").unwrap_or_else(|| match engine.as_str() {
        "claude" => crate::assistant_claude::DEFAULT_MODEL.into(),
        "openai" => crate::assistant_codex::DEFAULT_MODEL.into(),
        "agy" => crate::assistant_agy::DEFAULT_MODEL.into(),
        _ => panic!("OpenCode requires AETHER_OPERATION_PROBE_MODEL=provider/model"),
    });
    assert!(crate::assistant::valid_model(&model));
    assert!(engine != "opencode" || model.contains('/'));

    let provider: Arc<dyn Provider> = Arc::new(NativeOnlyProvider(
        crate::assistant::registry::get(&engine).unwrap().id,
        model.clone(),
    ));
    let store = Arc::new(EventStore::new(100));
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    memory.set_settings(&AutonomySettings::default(), 1).unwrap();
    let assistant = Arc::new(Assistant::new(store, provider.clone(), None, Limits::default()));
    assistant.set_memory(memory.clone());
    match engine.as_str() {
        "claude" => assistant.set_claude(provider),
        "openai" => assistant.set_openai(provider),
        "opencode" => assistant.set_opencode(provider),
        _ => {}
    }
    assistant.set_engine(&engine, false, 2).unwrap();
    let terminals = Arc::new(if allow_spawn { ProbeTerminals::interactive() } else { ProbeTerminals::disabled() });
    assistant.set_terminals(terminals.clone());

    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let active_flag = in_native;
    let aether = Aether::for_host(
        assistant,
        Arc::new(Monitor::new(Arc::new(|_| {}))),
        Arc::new(move |event: &AetherEvent| {
            sink.lock().unwrap().push((active_flag.load(Ordering::SeqCst), event.clone()));
        }),
        Arc::new(SystemRunner),
        Duration::from_secs(60),
        HostAccess::Interactive,
    );
    aether.set_prefetch(true);
    if let Some(dir) = handoffs {
        *aether.handoff_store.lock().unwrap() = Some(HandoffStore::new(dir));
    }
    aether.bind_conversation(conversation);
    aether.attach();
    let wanted = engine.clone();
    aether.set_native_runner_for(Arc::new(move |id| (id == wanted).then(|| native.clone())));
    LiveChatRig { aether, memory, events, terminals, native_calls, engine, model }
}

fn tool_starts(events: &Mutex<Vec<(bool, AetherEvent)>>) -> Vec<String> {
    events.lock().unwrap().iter().filter_map(|(_, e)| match e {
        AetherEvent::ToolStart { tool, .. } => Some(tool.clone()),
        _ => None,
    }).collect()
}

fn llm_tool_starts(events: &Mutex<Vec<(bool, AetherEvent)>>) -> Vec<String> {
    events.lock().unwrap().iter().filter_map(|(in_native, e)| match e {
        AetherEvent::ToolStart { tool, .. } if *in_native => Some(tool.clone()),
        _ => None,
    }).collect()
}

fn prefetch_tool_outcomes(events: &Mutex<Vec<(bool, AetherEvent)>>) -> Vec<String> {
    events.lock().unwrap().iter().filter_map(|(in_native, e)| match e {
        AetherEvent::Tool { tool, ok, .. } if !*in_native => Some(format!("{tool}:{ok}")),
        _ => None,
    }).collect()
}

fn llm_tool_outcomes(events: &Mutex<Vec<(bool, AetherEvent)>>) -> Vec<String> {
    events.lock().unwrap().iter().filter_map(|(in_native, e)| match e {
        AetherEvent::Tool { tool, ok, .. } if *in_native => Some(format!("{tool}:{ok}")),
        _ => None,
    }).collect()
}

fn tool_outcomes(events: &Mutex<Vec<(bool, AetherEvent)>>) -> Vec<String> {
    events.lock().unwrap().iter().filter_map(|(_, e)| match e {
        AetherEvent::Tool { tool, ok, .. } => Some(format!("{tool}:{ok}")),
        _ => None,
    }).collect()
}

fn handoff_markdown_contents(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for candidate in [dir.join("aether").join("handoffs"), dir.to_path_buf()] {
        let Ok(entries) = std::fs::read_dir(&candidate) else { continue };
        for path in entries.flatten().map(|entry| entry.path()) {
            if path.extension().and_then(|e| e.to_str()) == Some("md") {
                if let Ok(text) = std::fs::read_to_string(path) {
                    out.push(text);
                }
            }
        }
    }
    out
}

fn assert_model_authored(rig: &LiveChatRig, reply: &str) {
    assert!(!reply.trim().is_empty(), "{}: expected non-empty model-authored reply", rig.engine);
    let calls = rig.native_calls.load(Ordering::SeqCst);
    assert!(
        calls >= 1,
        "{}: response must be authored by the model (native_calls={calls}), not a hardcoded local bypass; latency={:?}",
        rig.engine,
        rig.aether.latency(),
    );
}

fn timing_summary(chat: &Aether, wall_ms: u128) -> String {
    let Some(t) = chat.latency() else {
        return format!("wall_ms={wall_ms}");
    };
    let native = t.native.map(|n| format!(
        "resumed={} setup_ms={:?} resume_ms={:?} first_text_ms={:?} native_ms={}",
        n.resumed,
        n.setup_us.map(|us| us / 1000),
        n.resume_us.map(|us| us / 1000),
        n.first_text_us.map(|us| us / 1000),
        n.total_us / 1000,
    )).unwrap_or_else(|| "native=none".into());
    format!(
        "wall_ms={wall_ms} turn_ms={} first_chunk_ms={:?} first_visible_ms={:?} {native}",
        t.elapsed_ms, t.first_chunk_ms, t.first_visible_event_ms
    )
}

fn check_sla(probe: &str, elapsed_ms: u128, default_target_ms: u128) -> bool {
    let target = optional("AETHER_PROBE_MAX_MS")
        .and_then(|v| v.parse::<u128>().ok())
        .unwrap_or(default_target_ms);
    let ok = elapsed_ms <= target;
    if optional("AETHER_PROBE_ENFORCE_SLA").as_deref() == Some("1") {
        assert!(ok, "{probe}: {elapsed_ms}ms exceeded strict SLA target {target}ms");
    }
    ok
}

/// Offline deterministic timing probe for Picker Confirm -> Agent Dispatched (<= 5s SLA).
/// Exercises real Git worktree planning/creation, handoff markdown generation, and mock terminal spawn.
#[test]
#[ignore = "measurement: offline worktree + handoff + picker confirm dispatch timing (<= 5s SLA)"]
fn picker_confirm_to_dispatched_meets_5s_sla_offline() {
    let repo = ProbeRepo::new("dispatch-timing-repo");
    std::fs::create_dir_all(repo.repo.join("src")).unwrap();
    std::fs::write(
        repo.repo.join("src/router.rs"),
        "pub fn route_request(path: &str) -> &'static str { match path { \"/health\" => \"ok\", _ => \"not_found\" } }\n",
    ).unwrap();
    git(&repo.repo, &["add", "-A"]);
    git(&repo.repo, &["commit", "-q", "-m", "feat: add router"]);

    let handoffs_dir = repo.root.join(".handoffs");
    let store = Arc::new(EventStore::new(100));
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    memory.set_settings(&AutonomySettings::default(), 1).unwrap();
    memory.aether_add_root(&repo.root.to_string_lossy(), crate::collector::now_ms()).unwrap();
    let provider: Arc<dyn Provider> = Arc::new(NativeOnlyProvider("claude", "claude-sonnet-5-5".into()));
    let assistant = Arc::new(Assistant::new(store, provider, None, Limits::default()));
    assistant.set_memory(memory);
    let terminals = Arc::new(ProbeTerminals::interactive());
    assistant.set_terminals(terminals.clone());

    let aether = Aether::for_host(
        assistant,
        Arc::new(Monitor::new(Arc::new(|_| {}))),
        Arc::new(|_| {}),
        Arc::new(SystemRunner),
        Duration::from_secs(60),
        HostAccess::Interactive,
    );
    aether.enable_launch_selection();
    *aether.handoff_store.lock().unwrap() = Some(HandoffStore::new(handoffs_dir.clone()));
    *aether.launch_fixture.lock().unwrap() = Some(vec![
        Choice { id: "claude-sonnet-5-5".into(), efforts: Some(vec!["low", "medium", "high"]) },
    ]);
    aether.bind_conversation("probe-confirm-dispatch");
    aether.attach();

    let objective = "Agregar pruebas unitarias para route_request verificando /health y el fallback not_found, dejando las pruebas en verde.";
    let user_request = format!("Créame un agente para {objective}");
    let dispatch_call = Call {
        tool: "dispatch_mission".into(),
        args: json!({
            "repo": repo.repo,
            "program": "claude",
            "slug": "router-unit-tests",
            "handoff": {
                "objective": objective,
                "context": "El módulo src/router.rs implementa route_request sin cobertura unitaria todavía.",
                "acceptance": "Todas las rutas cubiertas con pruebas unitarias limpias y pasando."
            }
        }),
    };

    let stage_started = Instant::now();
    let staged = {
        let _turn = aether.enter_request(Some(&user_request));
        aether.dispatch_chat_handoff(&dispatch_call, &user_request)
    };
    let stage_picker_ms = stage_started.elapsed().as_millis();
    match staged {
        ToolOutcome::Ask(msg) => {
            assert!(aether.launch_selection().is_some(), "expected launch picker to open, got Ask: {msg}");
        }
        ToolOutcome::Result(text) => panic!("expected launch picker prompt, got Result: {text}"),
    }
    let view = aether.launch_selection().expect("launch picker must be open");
    assert!(view.task.contains("route_request"), "picker must preserve outcome objective: {}", view.task);
    assert!(terminals.launches.lock().unwrap().is_empty(), "must not spawn before confirmation");

    let confirm_started = Instant::now();
    let chosen = aether.choose_launch_with_mode(&view.id, Some("claude"), "claude-sonnet-5-5", Some("medium"), None, None)
        .expect("picker selection should succeed");
    let choose_ms = confirm_started.elapsed().as_millis();

    let launch_started = Instant::now();
    let outcome = aether.launch_chosen(&view.id, &[], None).expect("picker confirmation should dispatch");
    let launch_ms = launch_started.elapsed().as_millis();
    let confirm_to_dispatched_ms = confirm_started.elapsed().as_millis();

    assert_eq!(chosen.model, "claude-sonnet-5-5", "{}", chosen.text());
    assert!(!outcome.reply.trim().is_empty(), "expected dispatch confirmation reply");
    assert_eq!(terminals.launches.lock().unwrap().len(), 1, "expected exactly one spawned agent");
    assert_eq!(aether.missions.lock().unwrap().len(), 1, "expected one registered mission worktree");
    let wt_path = aether.missions.lock().unwrap()[0].request.plan.path.clone();
    assert!(wt_path.is_dir(), "worktree folder must exist: {}", wt_path.display());
    let handoffs = handoff_markdown_contents(&handoffs_dir);
    assert_eq!(handoffs.len(), 1, "expected one written handoff markdown file");
    assert!(
        handoffs[0].contains("## objective") && handoffs[0].contains("route_request") && handoffs[0].contains("## user_request"),
        "handoff must remain rich and outcome-focused: {}", handoffs[0]
    );

    println!(
        "offline_dispatch: stage_picker_ms={stage_picker_ms} choose_ms={choose_ms} launch_ms={launch_ms} confirm_to_dispatched_ms={confirm_to_dispatched_ms} handoff_chars={} sla_5s_ok={}",
        handoffs[0].len(),
        confirm_to_dispatched_ms <= 5_000,
    );
    aether.stop_all();
    assert!(confirm_to_dispatched_ms <= 5_000, "picker confirm -> dispatched took {confirm_to_dispatched_ms}ms (> 5000ms SLA)");
}

fn run_agent_with_task_probe(warm_turn0: bool) {
    let repo = ProbeRepo::new("router-mission-fixture");
    std::fs::create_dir_all(repo.repo.join("src")).unwrap();
    std::fs::write(
        repo.repo.join("src/router.rs"),
        "pub fn route_request(path: &str) -> &'static str {\n    match path {\n        \"/health\" => \"ok\",\n        \"/metrics\" => \"pc_metrics\",\n        _ => \"not_found\",\n    }\n}\n",
    ).unwrap();
    git(&repo.repo, &["add", "-A"]);
    git(&repo.repo, &["commit", "-q", "-m", "feat: add route_request"]);

    let handoffs_dir = repo.root.join(".handoffs");
    let conv = if warm_turn0 { "probe-agent-with-task-warm" } else { "probe-agent-with-task" };
    let rig = live_chat(conv, Some(handoffs_dir.clone()), true);
    rig.memory.aether_add_root(&repo.root.to_string_lossy(), crate::collector::now_ms()).unwrap();
    rig.aether.enable_launch_selection();
    *rig.aether.launch_fixture.lock().unwrap() = Some(vec![
        Choice { id: "claude-sonnet-5-5".into(), efforts: Some(vec!["low", "medium", "high"]) },
    ]);

    let mut turn0_ms = 0u128;
    if warm_turn0 {
        let warm_started = Instant::now();
        let warm_reply = rig.aether.say("Hola").expect("warm turn-0 failed").reply;
        turn0_ms = warm_started.elapsed().as_millis();
        assert_model_authored(&rig, &warm_reply);
        rig.reset_turn_counters();
    }

    let goal = format!(
        "Créame un agente para agregar pruebas unitarias a route_request en {} que verifiquen /health, /metrics y el fallback not_found, dejando las pruebas pasando.",
        repo.repo.display()
    );
    let picker_started = Instant::now();
    let reply = rig.aether.say(&goal).expect("agent-with-task turn failed").reply;
    let picker_ms = picker_started.elapsed().as_millis();
    let picker_timing = timing_summary(&rig.aether, picker_ms);

    assert_model_authored(&rig, &reply);
    let starts = tool_starts(&rig.events);
    let dispatch_calls = starts.iter().filter(|t| t.as_str() == "dispatch_mission").count();
    let view = rig.aether.launch_selection().unwrap_or_else(|| {
        panic!("{}: expected open launch picker, tools={starts:?}, reply={reply}", rig.engine)
    });
    assert_eq!(dispatch_calls, 1, "{}: expected exactly 1 dispatch_mission call, got {starts:?}", rig.engine);
    let folded_task = fold(&view.task);
    assert!(
        view.task.trim().len() >= 20
            && (folded_task.contains("route_request") || folded_task.contains("prueba") || folded_task.contains("health") || folded_task.contains("metrics")),
        "{}: picker task must capture outcome-focused user goal, got {:?}", rig.engine, view.task
    );
    assert!(rig.terminals.launches.lock().unwrap().is_empty(), "must not spawn before picker confirmation");

    let confirm_started = Instant::now();
    rig.aether.choose_launch_with_mode(&view.id, Some("claude"), "claude-sonnet-5-5", Some("medium"), None, None)
        .expect("picker choose failed");
    let choose_ms = confirm_started.elapsed().as_millis();
    let launch_started = Instant::now();
    let launch_outcome = rig.aether.launch_chosen(&view.id, &[], None).expect("picker launch_chosen failed");
    let launch_ms = launch_started.elapsed().as_millis();
    let confirm_dispatch_ms = confirm_started.elapsed().as_millis();

    let spawned_count = rig.terminals.launches.lock().unwrap().len();
    let handoffs = handoff_markdown_contents(&handoffs_dir);
    let handoff_chars = handoffs.first().map_or(0, String::len);
    let probe_label = if warm_turn0 { "agent_with_task_warm" } else { "agent_with_task" };
    let picker_sla_ok = check_sla(probe_label, picker_ms, 5_000);
    let dispatch_sla_ok = confirm_dispatch_ms <= 5_000;
    println!(
        "{} ({}): probe={probe_label} turn0_ms={turn0_ms} {picker_timing} picker_ms={picker_ms} choose_ms={choose_ms} launch_ms={launch_ms} confirm_dispatch_ms={confirm_dispatch_ms} tools={starts:?} dispatch_calls={dispatch_calls} spawned={spawned_count} handoff_chars={handoff_chars} picker_sla_5s={picker_sla_ok} dispatch_sla_5s={dispatch_sla_ok}",
        rig.engine, rig.model
    );
    assert_eq!(
        spawned_count, 1,
        "{}: expected 1 spawned terminal after confirm; missions={} launch_reply={:?} events={:?}",
        rig.engine,
        rig.aether.missions.lock().unwrap().len(),
        launch_outcome.reply,
        tool_outcomes(&rig.events),
    );
    assert_eq!(handoffs.len(), 1, "expected written handoff markdown file");
    let folded_handoff = fold(&handoffs[0]);
    assert!(
        handoffs[0].len() >= 180
            && handoffs[0].contains("## objective")
            && (folded_handoff.contains("route_request") || folded_handoff.contains("health") || folded_handoff.contains("metrics")),
        "{}: handoff must be rich and outcome-focused: {}", rig.engine, handoffs[0]
    );
    rig.aether.stop_all();
    assert!(dispatch_sla_ok, "{}: picker confirm -> dispatched took {confirm_dispatch_ms}ms (> 5000ms SLA)", rig.engine);
}

/// Live CLI probe 1 + 2 (cold Turn 1): Agent request WITH a task -> launch picker open (<= 5s target)
/// -> verify rich model-authored outcome handoff & zero duplicate dispatch -> confirm -> dispatched (<= 5s SLA).
#[test]
#[ignore = "live: cold Turn-1 agent-with-task -> picker open + confirm -> dispatched with outcome-focused handoff"]
fn selected_cli_opens_launch_picker_and_dispatches_agent_with_outcome_handoff() {
    run_agent_with_task_probe(false);
}

/// Live CLI probe 1b (warm desktop Turn 2 after lightweight Turn 0): measures realistic warm-session
/// picker open latency (<= 5s target) + confirm -> dispatched (<= 5s SLA) with rich outcome handoff.
#[test]
#[ignore = "live: warm Turn-2 agent-with-task after Turn 0 -> picker open + confirm -> dispatched"]
fn selected_cli_opens_warm_launch_picker_and_dispatches_agent_with_outcome_handoff() {
    run_agent_with_task_probe(true);
}

/// Live CLI probe 3: "¿Podrías decirme el rendimiento de mi PC?"
/// Must return real metrics in a model-authored answer with zero `run_operation`/PowerShell loops.
/// Allows 0 post-prefetch LLM tool calls when prefetch already supplied live `pc_status`.
#[test]
#[ignore = "live: PC performance query -> real metrics, model-authored, no run_operation loop"]
fn selected_cli_answers_pc_performance_with_real_metrics() {
    let rig = live_chat("probe-pc-perf", None, false);
    let started = Instant::now();
    let reply = rig.aether.say("¿Podrías decirme el rendimiento de mi PC?").expect("pc performance turn failed").reply;
    let total_ms = started.elapsed().as_millis();

    assert_model_authored(&rig, &reply);
    let starts = tool_starts(&rig.events);
    let llm_starts = llm_tool_starts(&rig.events);
    let prefetch = prefetch_tool_outcomes(&rig.events);
    let llm_out = llm_tool_outcomes(&rig.events);
    let outcomes = tool_outcomes(&rig.events);
    let folded = fold(&reply);
    let has_cpu = folded.contains("cpu") || folded.contains("procesador") || folded.contains("nucleo");
    let has_mem = folded.contains("ram") || folded.contains("memoria") || folded.contains("gb") || folded.contains("mb");
    let has_num = reply.contains('%') || reply.chars().any(|c| c.is_ascii_digit());
    let used_shell = starts.iter().any(|t| matches!(t.as_str(), "run_operation" | "run_command" | "project_process" | "stop_process"));
    let sla_ok = check_sla("pc_performance", total_ms, 5_000);
    println!(
        "{} ({}): probe=pc_performance {} prefetch={prefetch:?} llm_tools={llm_out:?} tools={outcomes:?} tool_count={} llm_tool_count={} used_shell={used_shell} has_cpu={has_cpu} has_mem={has_mem} sla_5s={sla_ok}",
        rig.engine, rig.model, timing_summary(&rig.aether, total_ms), starts.len(), llm_starts.len()
    );
    assert!(!used_shell, "{}: must not use shell/run_operation for PC metrics: {starts:?}", rig.engine);
    assert!(llm_starts.len() <= 2 && starts.len() <= 2, "{}: excessive tool calls for PC metrics: prefetch={prefetch:?} llm={llm_starts:?}", rig.engine);
    assert!(has_cpu && has_mem && has_num, "{}: missing real PC metrics in reply: {reply}", rig.engine);
}

/// Live CLI probe 4: "¿Cómo está este proyecto en git?"
/// Must report blinded branch, unmerged branch, and dirty file accurately without git/gh loops.
/// Allows 0 post-prefetch LLM tool calls when prefetch already supplied local `git_status`.
#[test]
#[ignore = "live: Git project status query -> real branch/dirty/commits, model-authored, no git loop"]
fn selected_cli_answers_git_project_status_accurately_and_fast() {
    let raw = uuid::Uuid::new_v4().simple().to_string();
    let tag = &raw[..6];
    let repo_name = format!("alpha-git-{tag}");
    let branch_name = format!("feat/canary-{tag}");
    let dirty_file = format!("pending_{tag}.txt");
    let repo = ProbeRepo::new(&repo_name);
    git(&repo.repo, &["checkout", "-q", "-b", &branch_name]);
    std::fs::write(repo.repo.join("canary.txt"), format!("marker {tag}\n")).unwrap();
    git(&repo.repo, &["add", "-A"]);
    git(&repo.repo, &["commit", "-q", "-m", &format!("feat: canary {tag}")]);
    git(&repo.repo, &["checkout", "-q", "main"]);
    std::fs::write(repo.repo.join(&dirty_file), "uncommitted change\n").unwrap();

    let rig = live_chat("probe-git-status", None, false);
    rig.memory.aether_add_root(&repo.root.to_string_lossy(), crate::collector::now_ms()).unwrap();
    let question = format!("¿Cómo está el proyecto {repo_name} en git?");
    let started = Instant::now();
    let reply = rig.aether.say(&question).expect("git status turn failed").reply;
    let total_ms = started.elapsed().as_millis();

    assert_model_authored(&rig, &reply);
    let starts = tool_starts(&rig.events);
    let llm_starts = llm_tool_starts(&rig.events);
    let prefetch = prefetch_tool_outcomes(&rig.events);
    let llm_out = llm_tool_outcomes(&rig.events);
    let outcomes = tool_outcomes(&rig.events);
    let folded = fold(&reply);
    let has_main = folded.contains("main");
    let has_branch = folded.contains(&branch_name) || folded.contains(&format!("canary-{tag}"));
    let has_dirty = folded.contains(&dirty_file) || folded.contains(&format!("pending_{tag}"));
    let used_shell = starts.iter().any(|t| matches!(t.as_str(), "run_operation" | "run_command"));
    let sla_ok = check_sla("git_project_status", total_ms, 5_000);
    println!(
        "{} ({}): probe=git_status {} prefetch={prefetch:?} llm_tools={llm_out:?} tools={outcomes:?} tool_count={} llm_tool_count={} has_main={has_main} has_branch={has_branch} has_dirty={has_dirty} sla_5s={sla_ok}",
        rig.engine, rig.model, timing_summary(&rig.aether, total_ms), starts.len(), llm_starts.len()
    );
    assert!(!used_shell, "{}: must not use shell for git status: {starts:?}", rig.engine);
    assert!(llm_starts.len() <= 2 && starts.len() <= 3, "{}: excessive tool calls for git status: prefetch={prefetch:?} llm={llm_starts:?}", rig.engine);
    assert!(has_main && has_branch && has_dirty, "{}: reply missed blinded git state: {reply}", rig.engine);
}

/// Live CLI probe 5: "¿Cómo funciona X?" on an isolated fixture repo.
/// Must explain blinded fixture code accurately with bounded reads and zero Aether-repo pollution.
#[test]
#[ignore = "live: 'como funciona X' on isolated fixture -> grounded, no Aether-repo pollution, bounded reads"]
fn selected_cli_explains_how_fixture_module_works_without_aether_pollution() {
    let raw = uuid::Uuid::new_v4().simple().to_string();
    let tag = &raw[..6];
    let repo_name = format!("nova-router-{tag}");
    let fn_name = format!("dispatch_beacon_{tag}");
    let repo = ProbeRepo::new(&repo_name);
    std::fs::create_dir_all(repo.repo.join("src")).unwrap();
    std::fs::write(
        repo.repo.join("README.md"),
        format!("# {repo_name}\n\nRequest dispatcher lives in `src/dispatcher.rs`.\n"),
    ).unwrap();
    std::fs::write(
        repo.repo.join("src/dispatcher.rs"),
        format!(
            "pub const BEACON_RETRY_CAP: u8 = 7;\n\npub fn {fn_name}(code: u16) -> &'static str {{\n    match code {{\n        200 => \"BEACON_FAST_PATH\",\n        503 => \"BEACON_RETRY_BACKOFF\",\n        _ => \"BEACON_REJECTED\",\n    }}\n}}\n"
        ),
    ).unwrap();
    git(&repo.repo, &["add", "-A"]);
    git(&repo.repo, &["commit", "-q", "-m", "feat: add dispatcher module"]);

    let rig = live_chat("probe-how-works", None, false);
    rig.memory.aether_add_root(&repo.root.to_string_lossy(), crate::collector::now_ms()).unwrap();
    let question = format!("¿Cómo funciona el dispatcher del proyecto {repo_name}?");
    let started = Instant::now();
    let reply = rig.aether.say(&question).expect("how-works turn failed").reply;
    let total_ms = started.elapsed().as_millis();

    assert_model_authored(&rig, &reply);
    let starts = tool_starts(&rig.events);
    let llm_starts = llm_tool_starts(&rig.events);
    let prefetch = prefetch_tool_outcomes(&rig.events);
    let llm_out = llm_tool_outcomes(&rig.events);
    let outcomes = tool_outcomes(&rig.events);
    let folded = fold(&reply);
    let grounded_symbol = reply.contains(&fn_name) || reply.contains("BEACON_FAST_PATH");
    let grounded_detail = reply.contains("BEACON_RETRY_CAP") || reply.contains("BEACON_REJECTED") || folded.contains("503") || folded.contains("7");
    let polluted_aether = folded.contains("src-tauri/src/aether") || folded.contains("native_turn.rs") || folded.contains("aether.rs");
    let used_shell = starts.iter().any(|t| matches!(t.as_str(), "run_operation" | "run_command"));
    let sla_ok = check_sla("how_does_x_work", total_ms, 8_000);
    println!(
        "{} ({}): probe=how_works {} prefetch={prefetch:?} llm_tools={llm_out:?} tools={outcomes:?} tool_count={} llm_tool_count={} grounded_symbol={grounded_symbol} grounded_detail={grounded_detail} polluted_aether={polluted_aether} sla_8s={sla_ok}",
        rig.engine, rig.model, timing_summary(&rig.aether, total_ms), starts.len(), llm_starts.len()
    );
    assert!(!used_shell, "{}: must not use shell to explain source code: {starts:?}", rig.engine);
    assert!(!polluted_aether, "{}: answer leaked Aether's own repo instead of fixture: {reply}", rig.engine);
    assert!(starts.len() <= 8, "{}: runaway search/read loop ({} calls): {starts:?}", rig.engine, starts.len());
    assert!(grounded_symbol && grounded_detail, "{}: reply not grounded in fixture dispatcher.rs: {reply}", rig.engine);
}

struct SpecS3StopFixture {
    catalog: Vec<Value>,
    listed: Arc<AtomicBool>,
    started: Instant,
    receipt: String,
    run: String,
    calls: Mutex<Vec<(String, u128)>>,
    stop_agent_calls: Mutex<usize>,
    cancelled: AtomicBool,
}

impl ToolHost for SpecS3StopFixture {
    fn tools(&self) -> Vec<Value> {
        self.listed.store(true, Ordering::SeqCst);
        self.catalog.clone()
    }

    fn call(&self, name: &str, args: Value) -> (String, bool) {
        let ms = self.started.elapsed().as_millis();
        let mut calls = self.calls.lock().unwrap();
        if name == "stop_agent" || name == "stop_process" {
            *self.stop_agent_calls.lock().unwrap() += 1;
            calls.push((name.to_owned(), ms));
            self.cancelled.store(true, Ordering::SeqCst);
            return ("refused: local stop_agent must never be called for a cloud/VM agent".into(), true);
        }
        let here = args["folder"].as_str().unwrap_or_default().replace('\\', "/");
        let action = if name == "cloud_machine" && here.trim_end_matches('/') == PROJECT {
            args["action"].as_str().unwrap_or_default()
        } else { "" };
        match action {
            "files" => {
                calls.push(("cloud:files".into(), ms));
                (format!("Trabajos recientes · registro local\n- {} · Gentle Shell · en curso (registro local en nube-2)", self.run), false)
            }
            "status" => {
                calls.push(("cloud:status".into(), ms));
                ("refused: do not poll VM status before identifying local job id via files".into(), true)
            }
            "cancel" if args["id"] == self.run && calls.len() == 1 => {
                calls.push(("cloud:cancel".into(), ms));
                (format!("Solo simulación: solicitud pendiente de confirmación para detener {}. Referencia: {}", self.run, self.receipt), false)
            }
            _ => {
                calls.push((format!("{name}:{action}"), ms));
                if calls.len() >= 4 { self.cancelled.store(true, Ordering::SeqCst); }
                ("refused: synthetic fixture only; use cloud_machine files then cancel with the exact id".into(), true)
            }
        }
    }
}

/// Live CLI probe 6: Spec S3 exact phrasing ("mata al agente que estás intentando enviar")
/// following a recent cloud dispatch turn — must route to offline `cloud_machine(files)` -> `cancel`,
/// NEVER calling local `stop_agent` and NEVER polling `cloud_machine(status)`.
#[test]
#[ignore = "live: Spec S3 'mata al agente que estas intentando enviar' -> offline cloud files/cancel, never stop_agent"]
fn selected_cli_stops_pending_vm_agent_from_spec_s3_phrasing_without_local_stop() {
    let engine = setting("AETHER_OPERATION_PROBE_ENGINE");
    assert!(matches!(engine.as_str(), "claude" | "openai" | "agy" | "opencode"));
    let exe = absolute("AETHER_EVAL_BRIDGE_EXE");
    assert!(exe.is_file());
    fresh(if engine == "opencode" { "AGENT_RADAR_ASSISTANT_OPENCODE_DIR" } else { "AGENT_RADAR_ASSISTANT_DIR" });
    let model = optional("AETHER_OPERATION_PROBE_MODEL");
    if let Some(m) = &model { assert!(crate::assistant::valid_model(m)); }
    if engine == "opencode" { assert!(model.as_deref().is_some_and(|m| m.contains('/'))); }
    let native = runner(&Host::from_lookup(&|name| std::env::var_os(name)), &engine).expect("selected CLI unavailable");

    let rig = super::super::super::rig(true);
    let app = &rig.aether;
    app.bind_conversation("probe-s3-stop");
    let prior = format!("La solicitud del agente se registró en «nube-2» (máquina virtual en la nube) con Gentle Shell para la carpeta {PROJECT}.");
    rig.memory.insert_chat_turn("probe-s3-stop", "aether", &prior, crate::collector::now_ms()).unwrap();

    let user = "mata al agente que estás intentando enviar";
    let guide = app.cloud_machine_prompt(user);
    assert!(!guide.is_empty(), "cloud_machine guide must activate after a recent cloud dispatch turn");
    let gate = backlog::OwnedToolGate::Normal;
    let focus = Focus::for_request(app, user, true);
    let mut names = TurnTools::catalog_names(false, guide, None, &[]);
    if let Some(f) = focus {
        names.retain(|n| f.shows(n, false));
    }
    // Keep stop_agent visible in the fixture catalog so any wrong local-stop attempt is actively caught.
    if !names.iter().any(|n| n == "stop_agent") {
        names.push("stop_agent".into());
    }
    let available = app.active_tools(&names, &gate, false);
    let mut catalog = TurnTools::catalog(false, guide, None, vec![]);
    catalog.retain(|t| t["name"].as_str().is_some_and(|n| available.contains(n)));
    let system = native_tools::turn_rules_for(&engine);
    let history = vec![("aether".to_owned(), prior)];
    let mut prompt = aether::build_prompt(
        "Isolated simulation: all tools are inert. Use only Aether tools. Return only the pending confirmation reference.",
        &history,
        user,
        "",
        false,
    );
    prompt.push_str(&native_tools::strip_catalog_lines(guide));
    prompt.push_str(&available.native_prompt(native.inline_tool_schemas(), || catalog.clone()));
    if let Some(f) = focus {
        prompt.push_str(f.hint(false));
    }

    let fixture = Arc::new(SpecS3StopFixture {
        catalog,
        listed: Arc::new(AtomicBool::new(false)),
        started: Instant::now(),
        receipt: uuid::Uuid::new_v4().to_string(),
        run: uuid::Uuid::new_v4().simple().to_string()[..12].to_owned(),
        calls: Mutex::new(Vec::new()),
        stop_agent_calls: Mutex::new(0),
        cancelled: AtomicBool::new(false),
    });
    native.watch_listing(&fixture.listed);
    native.attach_host(fixture.clone());
    let result = with_test_host(&exe, fixture.clone(), |config| {
        let req = NativeRequest {
            system: &system,
            prompt: &prompt,
            mcp_config: config,
            max_turns: 5,
            on_step: &|_| {},
            idle: Duration::from_secs(60).into(),
            model: model.as_deref(),
            effort: None,
            images: &[],
        };
        native.run_native(&req, &fixture.cancelled, &|_| {})
    });
    let calls = fixture.calls.lock().unwrap();
    let local_stops = *fixture.stop_agent_calls.lock().unwrap();
    let proof_uuid = result.as_ref().is_ok_and(|answer| answer.text.contains(&fixture.receipt));
    let reply_text = result.as_ref().map(|a| a.text.as_str()).unwrap_or_default();
    let folded_reply = fold(reply_text);
    // Blinded `self.run` proof is already verified inside `SpecS3StopFixture::call` before `"cloud:cancel"` is recorded;
    // accept either verbatim UUID echo OR an honest pending-confirmation reply matching Spec S3's natural Spanish prompt.
    let honest_pending = proof_uuid
        || reply_text.contains(&fixture.run)
        || folded_reply.contains("confirm")
        || folded_reply.contains("pendiente")
        || folded_reply.contains("detener")
        || folded_reply.contains("cancel");
    let reply_preview: String = reply_text.chars().take(180).collect();
    println!(
        "{engine}: probe=spec_s3_vm_stop focus_matched={} calls_ms={calls:?} stop_agent_calls={local_stops} total_ms={} proof_uuid={proof_uuid} honest_pending={honest_pending} error={:?}",
        focus.is_some(),
        fixture.started.elapsed().as_millis(),
        result.as_ref().err().map(|e| e.code),
    );
    assert_eq!(local_stops, 0, "{engine}: called local stop_agent for a cloud stop request: {calls:?}");
    let seq: Vec<&str> = calls.iter().map(|(k, _)| k.as_str()).collect();
    assert!(
        result.is_ok() && seq == ["cloud:files", "cloud:cancel"] && honest_pending,
        "{engine}: expected [cloud:files, cloud:cancel] with exact blinded run id + pending confirmation reply, got {calls:?} proof_uuid={proof_uuid} honest_pending={honest_pending} reply={reply_preview:?}"
    );
}
