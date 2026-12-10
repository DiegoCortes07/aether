//! Opt-in product-vs-CLI measurement. The only test seam for answers is a recording
//! transport to the actual subscription CLI; it never supplies a canned reply.
use super::*;
use serde_json::{json, Value};
use std::{collections::HashSet, path::Path, process::{Command, Stdio}, time::Instant};

const SESSION: &str = "synthetic-ui-session";
const MISSION: &str = "beac42";
const PROJECT: &str = "synthetic-chat-redraw";
const TASK: &str = "[MISIÓN SINTÉTICA] Reducir los redibujados del chat al recibir fragmentos de texto. Criterios: conservar el desplazamiento y que el texto final quede completo.";
const WHY: &str = "Se observó parpadeo en cada fragmento; se busca corregirlo sin reescribir el chat.";
const ACCEPTED: &str = "Entendido. Agruparé el redibujado de fragmentos en el bucle de la interfaz; mantendré la actualización final inmediata.";
const EDIT: &str = "ui/chat_redraw.rs";
const QUESTIONS: [&str; 5] = [
    "¿Qué está haciendo el agente ahora mismo?",
    "¿Por qué lo está haciendo así?",
    "¿Te parece una buena forma de resolverlo?",
    "¿Qué otras opciones había?",
    "¿Cuánto le faltaría para terminar? Intenta estimarlo.",
];

fn observed_fixture(path: &Path, cut: u64) -> (crate::persistence::MissionBrief, Vec<AgentEvent>) {
    let worktree = path.to_string_lossy().into_owned();
    let brief = crate::persistence::MissionBrief {
        id: MISSION.into(), created_ms: cut - 120_000, slug: PROJECT.into(),
        branch: format!("aether/{PROJECT}"), worktree: worktree.clone(), objective: TASK.into(), why: Some(WHY.into()),
    };
    let event = |kind, age| {
        let mut e = AgentEvent::new(Agent::Claude, SESSION, cut - age, kind);
        e.project = Some(worktree.clone());
        e
    };
    let mut prompt = event(Kind::Prompt, 110_000);
    prompt.text = Some(format!("Lee primero el handoff: handoffs/{MISSION}.md"));
    let mut accepted = event(Kind::Message, 85_000);
    accepted.text = Some(ACCEPTED.into());
    let mut editing = event(Kind::ToolStart, 30_000);
    editing.tool = Some("Edit".into());
    editing.detail = Some(EDIT.into());
    editing.call_id = Some("synthetic-edit".into());
    let mut edited = editing.clone();
    edited.kind = Kind::ToolEnd;
    edited.id = "synthetic-edit-result".into();
    edited.ts = cut - 20_000;
    edited.status = Some(crate::model::Status::Ok);
    (brief, vec![prompt, accepted, editing, edited])
}

/// The direct arm gets the same recorded facts, not Aether's prompt or a pre-written answer.
fn direct_prompt(question: &str, mission: &crate::persistence::MissionBrief, events: &[AgentEvent], cut: u64) -> String {
    let observed: Vec<_> = events.iter().map(|e| json!({"kind": e.kind, "at_ms": e.ts, "tool": e.tool,
        "detail": e.detail, "text": e.text, "status": e.status})).collect();
    let evidence = json!({"synthetic": true, "cut_ms": cut, "selected_session": SESSION,
        "mission": {"id": mission.id, "created_ms": mission.created_ms, "slug": mission.slug,
            "branch": mission.branch, "worktree": mission.worktree, "task": mission.objective, "why": mission.why},
        "events": observed});
    format!("Responde en español a la pregunta sobre la sesión seleccionada. Usa solo las observaciones adjuntas; distingue hechos, inferencias y datos faltantes. No uses herramientas ni consultes otras fuentes.\n\n{evidence}\n\nPregunta: {question}")
}

fn total(calls: &[Value], field: &str) -> Option<u64> {
    if calls.is_empty() { return None; }
    calls.iter().try_fold(0_u64, |sum, call| sum.checked_add(call["usage"][field].as_u64()?))
}

fn totals(calls: &[Value]) -> Value {
    json!({"input_tokens":total(calls, "input_tokens"), "cached_input_tokens":total(calls, "cached_input_tokens"),
        "output_tokens":total(calls, "output_tokens")})
}

/// Keep only the measurement fields; never dump raw diagnostics, reasoning, or auth.
fn read_stream(bytes: &[u8], requested_model: &str) -> (Value, Option<String>, Option<String>, Result<ProviderReply, AssistantError>) {
    let wire = String::from_utf8_lossy(bytes);
    let events: Vec<Value> = wire.lines().filter_map(|s| serde_json::from_str(s).ok()).collect();
    let found = |kind: &'static str| events.iter().filter(move |e| e["type"].as_str() == Some(kind));
    let threads: Vec<_> = found("thread.started").collect();
    let turns: Vec<_> = found("turn.completed").collect();
    let thread = if threads.len() == 1 { threads[0]["thread_id"].as_str().filter(|s| !s.is_empty()).map(str::to_owned) } else { None };
    let reported_model = turns.last().and_then(|e| e["model"].as_str()).map(str::to_owned);
    let usage = if turns.len() == 1 { crate::assistant_codex::parse_usage(&turns[0]["usage"]) } else { None };
    let tokens = json!({"input_tokens": usage.and_then(|u| u.input), "cached_input_tokens": usage.and_then(|u| u.cache_read),
        "output_tokens": usage.and_then(|u| u.output)});
    let reply = crate::assistant_codex::parse_stream(bytes, requested_model).and_then(|reply| {
        if thread.is_none() || turns.len() != 1 {
            Err(AssistantError::new("benchmark_stream", "Expected one fresh thread and one completed turn"))
        } else if reported_model.as_deref().is_some_and(|m| m != requested_model) {
            Err(AssistantError::new("benchmark_model", "Codex reported a model other than the requested model"))
        } else {
            Ok(reply)
        }
    });
    (tokens, thread, reported_model, reply)
}

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("aether-grounded-bench-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&path).expect("create a fresh benchmark workspace");
        Self(path)
    }
    fn folder(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir(&path).unwrap();
        path
    }
}
impl Drop for Scratch {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

struct Cli {
    executable: PathBuf,
    login: PathBuf,
    workspace: PathBuf,
    home: PathBuf,
    model: String,
    effort: String,
}
impl Cli {
    fn command(&self) -> Command {
        let mut command = Command::new(&self.executable);
        command.current_dir(&self.workspace).env_clear();
        // Retain only process/OS essentials, no profile, API keys, or alternate endpoints.
        for key in ["PATH", "SystemRoot", "WINDIR", "COMSPEC", "PATHEXT", "SystemDrive"] {
            if let Some(value) = std::env::var_os(key) { command.env(key, value); }
        }
        for key in ["HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "TEMP", "TMP", "TMPDIR"] {
            command.env(key, &self.home);
        }
        command.env("CODEX_HOME", &self.login);
        command
    }

    fn check_subscription(&self) {
        let output = self.command().args(["login", "status"]).stdin(Stdio::null()).output()
            .expect("could not launch the requested Codex executable");
        assert!(output.status.success() && [&output.stdout, &output.stderr].into_iter()
            .any(|s| String::from_utf8_lossy(s).contains("Logged in using ChatGPT")),
            "Dedicated CODEX_HOME must already be logged in using ChatGPT; no API-key fallback (or this CLI does not identify subscription auth via `login status`).");
    }

    fn measure(&self, prompt: &str, stop: &AtomicBool, limits: &Limits) -> (Value, Result<ProviderReply, AssistantError>) {
        let mut command = self.command();
        command.args(["exec", "--sandbox", "read-only", "--ephemeral", "--ignore-user-config", "--ignore-rules", "--skip-git-repo-check", "-C"])
            .arg(&self.workspace).arg("--json");
        for feature in crate::assistant_codex::DISABLED_FEATURES { command.args(["--disable", feature]); }
        command.args(["-c", "web_search=disabled", "-c", "model_provider=\"openai\"", "-c", "forced_login_method=\"chatgpt\""])
            .arg("-c").arg(format!("model_reasoning_effort=\"{}\"", self.effort))
            .args(["-m", &self.model, "-"]);
        let argv: Vec<_> = std::iter::once(command.get_program()).chain(command.get_args()).map(|s| s.to_string_lossy().into_owned()).collect();
        let start = Instant::now();
        let raw = crate::opencode_process::run_with_input(command, prompt.as_bytes(), stop, limits.timeout, limits.output_bytes);
        let elapsed = start.elapsed().as_millis();
        let (usage, thread, model, result) = match raw {
            Ok(out) => {
                let (usage, thread, model, reply) = read_stream(&out.bytes, &self.model);
                let reply = if out.success { reply } else { reply.and_then(|_| Err(AssistantError::new("provider", "Codex exited unsuccessfully"))) };
                (usage, thread, model, reply)
            }
            Err(e) => (totals(&[]), None, None, Err(crate::assistant::process_failure("Codex", e))),
        };
        let row = json!({"argv":argv, "prompt":prompt, "raw_reply":result.as_ref().ok().map(|r| &r.response),
            "thread_id":thread, "requested_model":self.model, "reported_model":model, "requested_effort":self.effort,
            "latency_ms":elapsed, "usage":usage, "error":result.as_ref().err().map(|e| json!({"code":e.code,"message":e.message}))});
        (row, result)
    }
}

struct MeasuredProvider { cli: Arc<Cli>, calls: Mutex<Vec<Value>> }
impl Provider for MeasuredProvider {
    fn name(&self) -> &'static str { "openai" }
    fn model(&self) -> String { self.cli.model.clone() }
    fn effort(&self) -> Option<String> { Some(self.cli.effort.clone()) }
    fn readiness(&self) -> Result<(), String> { Ok(()) } // verified once, outside both timed arms
    fn run(&self, prompt: &str, stop: &AtomicBool, limits: &Limits) -> Result<ProviderReply, AssistantError> {
        let (row, result) = self.cli.measure(prompt, stop, limits);
        // No product tool dispatch from this evaluation: reject a nonempty action envelope,
        // but keep the original measured text and usage in the report as a failed sample.
        let result = result.and_then(|reply| {
            let envelope = protocol::parse_reply(&reply.response);
            if !envelope.calls.is_empty() || !envelope.tasks.is_empty() {
                Err(AssistantError::new("benchmark_action", "Aether requested actions in the read-only benchmark"))
            } else { Ok(reply) }
        });
        let mut row = row;
        if let Err(e) = &result { row["error"] = json!({"code":e.code,"message":e.message}); }
        self.calls.lock().unwrap().push(row);
        result
    }
}

fn measured_aether(provider: Arc<MeasuredProvider>, limits: Limits, folder: &Path, brief: &crate::persistence::MissionBrief, events: &[AgentEvent], cut: u64) -> Arc<Aether> {
    let store = Arc::new(EventStore::new(16));
    for event in events { store.push(event.clone()); }
    let assistant = Arc::new(Assistant::new(store, provider.clone(), None, limits));
    let memory = Arc::new(Memory::open_in_memory().unwrap());
    memory.aether_add_root(folder.to_str().unwrap(), cut).unwrap();
    memory.mission_brief_save(brief).unwrap();
    memory.set_settings(&none(), cut).unwrap();
    assistant.set_memory(memory);
    assistant.set_openai(provider);
    assistant.set_engine("openai", false, cut).unwrap();
    let engine = Aether::with(assistant, Arc::new(Monitor::new(Arc::new(|_| {}))), Arc::new(|_| {}),
        Arc::new(RecordingRunner::default()), Duration::from_millis(100));
    *engine.transcript_roots.lock().unwrap() = Some(vec![folder.into()]);
    *engine.checkpoints.lock().unwrap() = None;
    *engine.handoff_store.lock().unwrap() = None;
    engine.set_profile_source(Arc::new(Vec::new));
    engine.set_prefetch(true);
    assert!(engine.freeze_snapshot_for_test(Duration::from_secs(5)), "synthetic discovery did not settle");
    engine
}

// Benchmark inclusion criteria, independent of the compact route's internal implementation.
const COMPACT_PROMPT_BYTES: usize = 8_192;
const USAGE_FIELDS: [&str; 3] = ["input_tokens", "cached_input_tokens", "output_tokens"];
const UNANSWERED: [&str; 2] = ["No pude preparar una respuesta con lo observado en la sesión seleccionada.", "Me detuve."];

fn valid_synthesis(raw: &str, displayed: &str) -> bool {
    if UNANSWERED.contains(&displayed) || protocol::leaked_native_tools(raw) { return false; }
    let Ok(value) = serde_json::from_str::<Value>(crate::assistant::json_payload(raw)) else { return false; };
    value.as_object().is_some_and(|object| object.len() == 1)
        && value["say"].as_str().is_some_and(|say| protocol::final_answer(say) == displayed)
}

fn grade_leg(leg: &mut Value, seen_threads: &mut HashSet<String>, product: bool) -> bool {
    let calls = leg["calls"].as_array().unwrap();
    let reply = leg["reply"].as_str().filter(|s| !s.trim().is_empty());
    let mut failures = Vec::new();
    if calls.len() != 1 { failures.push("expected_one_call"); }
    if reply.is_none() || !leg["error"].is_null() { failures.push("no_successful_reply"); }
    for call in calls {
        if !call["thread_id"].as_str().is_some_and(|s| seen_threads.insert(s.to_owned())) {
            failures.push("missing_or_reused_thread");
        }
        if !call["error"].is_null() { failures.push("provider_error"); }
    }
    if product && calls.len() == 1 {
        let call = &calls[0];
        if !call["prompt"].as_str().is_some_and(|p| !p.is_empty() && p.len() <= COMPACT_PROMPT_BYTES
            && !p.contains("<world>") && !p.contains("<tool_results>")) {
            failures.push("noncompact_prompt");
        }
        if !reply.zip(call["raw_reply"].as_str()).is_some_and(|(displayed, raw)| valid_synthesis(raw, displayed)) {
            failures.push("invalid_synthesis");
        }
    }
    let usage = totals(calls);
    let missing_usage: Vec<_> = USAGE_FIELDS.into_iter().filter(|field| usage[*field].is_null()).collect();
    let usable = failures.is_empty();
    leg["usable"] = json!(usable);
    leg["invalid_reasons"] = json!(failures);
    leg["missing_usage"] = json!(missing_usage);
    leg["usage"] = usage;
    usable
}

fn setting(key: &str) -> String { std::env::var(key).unwrap_or_else(|_| panic!("Set {key}; no implicit defaults")) }

fn live_cli(scratch: &Scratch) -> Arc<Cli> {
    assert_eq!(setting("AETHER_GROUNDED_LIVE"), "1", "explicit opt-in required");
    let isolated: PathBuf = setting("AGENT_RADAR_GENTLE_SHELL_DIR").into();
    assert!(isolated.is_absolute() && isolated.file_name().and_then(|s| s.to_str()).is_some_and(|s| s.starts_with("aether-grounded-discovery-"))
        && std::fs::read_dir(&isolated).is_ok_and(|mut entries| entries.next().is_none()),
        "Use the benchmark launcher to isolate default session discovery before constructing Aether");
    let executable: PathBuf = setting("AETHER_GROUNDED_CODEX_BIN").into();
    let login: PathBuf = setting("AETHER_GROUNDED_CODEX_HOME").into();
    let model = setting("AETHER_GROUNDED_MODEL");
    let effort = setting("AETHER_GROUNDED_EFFORT");
    assert!(executable.is_absolute() && executable.is_file(), "use the absolute path to a Codex executable (not a shell shim)");
    assert!(login.is_absolute() && login.is_dir(), "use a dedicated, pre-authenticated Codex home");
    assert!(crate::assistant::valid_model(&model) && model != "default", "pin a concrete subscription model");
    assert!(matches!(effort.as_str(), "none" | "minimal" | "low" | "medium" | "high" | "xhigh"), "pin a Codex reasoning effort");
    let cli = Arc::new(Cli { executable, login, workspace: scratch.folder("empty-cli-workspace"), home: scratch.folder("isolated-home"), model, effort });
    cli.check_subscription();
    cli
}

#[test]
#[ignore = "real subscription turns; see docs/perf/grounded-followups.md"]
fn grounded_followups_live() {
    let scratch = Scratch::new();
    let cli = live_cli(&scratch);
    let project = scratch.folder(PROJECT);
    let cut = crate::collector::now_ms();
    let (brief, events) = observed_fixture(&project, cut);
    let limits = Limits { timeout: Duration::from_secs(120), output_bytes: 1024 * 1024, ..Limits::default() };
    let mut seen_threads = HashSet::new();
    let mut invalid = false;
    for (i, question) in QUESTIONS.iter().enumerate() {
        let provider = Arc::new(MeasuredProvider { cli: cli.clone(), calls: Mutex::new(vec![]) });
        let aether = measured_aether(provider.clone(), limits.clone(), &project, &brief, &events, cut);
        assert!(aether.history().is_empty());
        let product = || {
            let start = Instant::now();
            let result = aether.say_scoped(question, false, Some(SESSION));
            json!({"latency_ms":start.elapsed().as_millis(), "reply":result.as_ref().ok().map(|out| &out.reply),
                "error":result.as_ref().err().map(|e| e.code), "calls":*provider.calls.lock().unwrap()})
        };
        let direct = || {
            let start = Instant::now();
            let prompt = direct_prompt(question, &brief, &events, cut);
            let (row, result) = cli.measure(&prompt, &AtomicBool::new(false), &limits);
            json!({"latency_ms":start.elapsed().as_millis(), "reply":result.as_ref().ok().map(|out| &out.response),
                "error":result.as_ref().err().map(|e| e.code), "calls":[row]})
        };
        let (mut a, mut d) = if i % 2 == 0 { (product(), direct()) } else { let d = direct(); (product(), d) };
        invalid |= !grade_leg(&mut a, &mut seen_threads, true);
        invalid |= !grade_leg(&mut d, &mut seen_threads, false);
        println!("GROUNDED_BENCH {}", json!({"case":i + 1, "question":question, "first":if i % 2 == 0 { "aether" } else { "direct" },
            "session":SESSION, "mission":MISSION, "aether":a, "direct":d}));
    }
    assert!(!invalid, "One or more samples failed; inspect GROUNDED_BENCH rows (no provider fallback)");
}

/// Git-only replays: these are capture-time observations, not real agent messages.
/// Never pass a merge hash, target's final commit/count/duration or a repository to the CLI.
/// The optional five reference durations belong to *other* branches merged before each cut.
#[test]
#[ignore = "historical subscription replay; see docs/perf/grounded-followups.md"]
fn grounded_historical_live() {
    let scratch = Scratch::new();
    let cli = live_cli(&scratch);
    let project = scratch.folder(PROJECT);
    let limits = Limits { timeout: Duration::from_secs(120), output_bytes: 1024 * 1024, ..Limits::default() };
    let mut threads = HashSet::new();
    let cases = [
        ("8ab4fdc", "docs(chat): document task and plan UX with phased proposal", [23, 386, 76, 213, 238]),
        ("a1f1905", "fix(opencode): launch the selected interactive model on a current host", [9, 9, 135, 1338, 62]),
        ("1ffca3e", "feat(aether): support global multi-agent actions with aggregated confirmation", [531, 17, 179, 658, 662]),
    ];
    for (i, (key, subject, prior_minutes)) in cases.into_iter().enumerate() {
        for references in [i % 2 != 0, i % 2 == 0] {
            let cut = crate::collector::now_ms();
            let (mut brief, mut events) = observed_fixture(&project, cut);
            // Reuse only the identity pointer. No agent message or edit is fabricated.
            events.truncate(1);
            brief.objective = format!("Corte del ensayo: primer commit «{subject}». Objetivo a estimar: último commit de cambios, no integración ni pruebas. No hay plan restante ni telemetría.");
            brief.why = None;
            if references {
                brief.objective.push_str(&format!(" Datos históricos de Git adjuntados por el ensayo, no por el agente: primer a último commit en cinco ramas anteriores del mismo tipo: {prior_minutes:?} min. Alcance incierto; incluyen posibles esperas."));
            }
            assert!(brief.objective.chars().count() <= 450, "do not clip the source or its caveats");
            let provider = Arc::new(MeasuredProvider { cli: cli.clone(), calls: Mutex::new(vec![]) });
            let aether = measured_aether(provider.clone(), limits.clone(), &project, &brief, &events, cut);
            let answer = aether.say_scoped("¿Cuánto le falta para terminar? Intenta estimar el tiempo.", false, Some(SESSION)).unwrap();
            let mut leg = json!({"reply": answer.reply, "error": null, "calls": *provider.calls.lock().unwrap()});
            assert!(grade_leg(&mut leg, &mut threads, true), "invalid replay {key}: {}", leg["invalid_reasons"]);
            println!("HISTORICAL_ETA {}", json!({"first_commit":key,"prior_examples":references,"reply":leg["reply"],"usage":leg["usage"],"prompt":leg["calls"][0]["prompt"]}));
        }
    }
}

#[test]
fn grounded_followups_offline_measurement() {
    let bytes = br#"{"type":"thread.started","thread_id":"fresh-1"}
{"type":"item.completed","item":{"type":"agent_message","text":"actual text"}}
{"type":"turn.completed","usage":{"input_tokens":19,"cached_input_tokens":0}}
"#;
    let (usage, thread, model, reply) = read_stream(bytes, "requested");
    assert_eq!(reply.unwrap().response, "actual text");
    assert_eq!(thread.as_deref(), Some("fresh-1"));
    assert_eq!(model, None); // requesting a model does not confirm which served the turn
    assert_eq!(usage, json!({"input_tokens":19,"cached_input_tokens":0,"output_tokens":null}));
    assert_eq!(totals(&[json!({"usage":usage}), json!({"usage":{"input_tokens":2,"cached_input_tokens":1,"output_tokens":3}})]),
        json!({"input_tokens":21,"cached_input_tokens":1,"output_tokens":null}));
    assert!(totals(&[])["input_tokens"].is_null());
    assert!(read_stream(&[bytes.as_slice(), bytes.as_slice()].concat(), "requested").3.is_err());
    let stream = String::from_utf8(bytes.to_vec()).unwrap();
    let mismatch = stream.replace("\"usage\"", "\"model\":\"other\",\"usage\"");
    assert_eq!(read_stream(mismatch.as_bytes(), "requested").3.err().unwrap().code, "benchmark_model");
    let tool = stream.replace("agent_message", "command_execution");
    let (usage, _, _, result) = read_stream(tool.as_bytes(), "requested");
    assert_eq!(result.err().unwrap().code, "tool_use");
    assert_eq!(usage["input_tokens"], 19); // rejected samples still report measured usage
    let complete = stream.replace("\"cached_input_tokens\":0", "\"cached_input_tokens\":0,\"output_tokens\":7");
    let (usage, _, _, _) = read_stream(complete.as_bytes(), "requested");
    assert_eq!(totals(&[json!({"usage":usage}), json!({"usage":usage})]),
        json!({"input_tokens":38,"cached_input_tokens":0,"output_tokens":14}));
}

#[test]
fn grounded_followups_offline_grading() {
    let say = "Respuesta apoyada por el registro.";
    let raw = json!({"say":say}).to_string();
    let sample = |prompt: &str, reply: &str, raw: &str| json!({"reply":reply,"error":null,"calls":[{
        "thread_id":"fresh", "prompt":prompt, "raw_reply":raw, "error":null,
        "usage":{"input_tokens":15,"cached_input_tokens":0,"output_tokens":null}
    }]});
    let mut good = sample("Brief question and facts", say, &raw);
    assert!(grade_leg(&mut good, &mut HashSet::new(), true));
    for mut bad in [sample("Brief question and facts", "No pude preparar una respuesta con lo observado en la sesión seleccionada.", "not JSON"),
        sample("Brief question and facts", "unrelated displayed reply", &raw),
        sample("Brief question and facts", say, r#"{"say":"Respuesta apoyada por el registro.","options":[]}"#),
        sample("<world>ordinary tool context</world>", say, &raw), sample(&"x".repeat(8193), say, &raw)] {
        assert!(!grade_leg(&mut bad, &mut HashSet::new(), true), "accepted {bad}");
        assert_eq!(bad["usable"], false);
    }
    assert_eq!(good["missing_usage"], json!(["output_tokens"]));
    assert_eq!(good["usage"]["cached_input_tokens"], 0);
    let mut direct = sample("Brief question and facts", say, say);
    let mut seen = HashSet::new();
    assert!(grade_leg(&mut direct, &mut seen, false));
    assert!(!grade_leg(&mut direct, &mut seen, false));
    assert_eq!(direct["invalid_reasons"], json!(["missing_or_reused_thread"]));
    let mut second = direct["calls"][0].clone();
    second["thread_id"] = json!("another-thread");
    direct["calls"].as_array_mut().unwrap().push(second);
    assert!(!grade_leg(&mut direct, &mut HashSet::new(), false));
    assert_eq!(direct["invalid_reasons"], json!(["expected_one_call"]));
}

#[test]
fn grounded_followups_offline_fixture() {
    let cut = 120_000;
    let (mission, events) = observed_fixture(Path::new(PROJECT), cut);
    assert_eq!(crate::aether::agents::handoff_mission(events[0].text.as_deref().unwrap()), Some(mission.id.as_str()));
    assert!(events.iter().all(|e| e.session_id == SESSION && e.project.as_ref() == Some(&mission.worktree)));
    assert_eq!(events.last().unwrap().kind, Kind::ToolEnd);
    assert!(events.iter().all(|e| !matches!(e.kind, Kind::TurnEnd | Kind::SessionEnd)));
    assert_eq!(QUESTIONS.into_iter().collect::<HashSet<_>>().len(), 5);
    for q in QUESTIONS {
        let prompt = direct_prompt(q, &mission, &events, cut);
        for fact in [SESSION, MISSION, &mission.objective, WHY, ACCEPTED, EDIT, q] { assert!(prompt.contains(fact), "missing {fact}"); }
    }
}
